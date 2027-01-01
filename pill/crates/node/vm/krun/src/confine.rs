//! Confines the helper before the VM starts. libkrun does the guest's file
//! I/O itself, with this process's rights: once confined, the process reaches
//! only the image, its instance folder and the folders the VM was given,
//! runs no other program and makes no network connection of its own.
//!
//! Linux: Landlock (files, and TCP from ABI 4) plus a seccomp filter (no
//! exec, no other process, no namespaces, no mounts, no ptrace, no sockets
//! but AF_UNIX, ...).
//! macOS: a Seatbelt profile. Seatbelt judges the `/.vol/<dev>/<ino>` paths
//! libkrun's macOS passthrough opens by the file they name, so a path rule
//! holds for them too.
//!
//! Windows: a confinement is given to a process when it is made, so the VMM
//! runs in a worker process `spawn` makes confined (an AppContainer whose
//! one capability is Windows' own `hypervisorPlatform`, a job, child
//! processes refused; `imp` below), beside a supervisor that confines
//! nothing of its own (not LPAC: `WORKER_LPAC`) and with no console. `spawn` first checks that this Windows still grants that
//! capability the hypervisor's device (`whp_allowance`), and fails closed if
//! not; `available` is that same check (`probe`: `no_confinement` where it
//! fails). There is no other way to run a VM: a process not made confined
//! boots none (`check_confined`), whatever its environment says.
//!
//! Confinement is all or nothing: when it cannot be applied the helper does
//! not boot the VM, and `probe` reports the machine cannot run one.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// What the VM's helper may reach once confined.
#[derive(Debug, Default)]
pub struct Reach {
    /// Files read only: the kernel, the initrd, the shared root disk.
    pub read_files: Vec<PathBuf>,
    /// Files read and written: the VM's overlay disk.
    pub write_files: Vec<PathBuf>,
    /// Folders read only: read-only shares.
    pub read_dirs: Vec<PathBuf>,
    /// Folders read and written, with what is in them: the instance folder
    /// (its console log and exec socket), the writable shares.
    pub write_dirs: Vec<PathBuf>,
    /// The paths as they were given, before `resolved`: libkrun opens them
    /// so, through whatever symlinks they hold (/tmp is /private/tmp).
    /// Seatbelt checks the walk; Landlock does not.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub given: Vec<PathBuf>,
    /// AF_UNIX sockets another process made, which the helper connects to
    /// (Windows: pill-vm-net's `net.sock`): reached for reading and writing,
    /// as given (a socket is a reparse point no path resolves through).
    #[cfg_attr(not(windows), allow(dead_code))]
    pub sockets: Vec<PathBuf>,
    /// The shares among them. Each was looked at and resolved by pill-node: it
    /// must still be where it is named, or no VM is made (another VM's guest,
    /// which may write around it, can put a link in its place meanwhile).
    /// `resolved`: as the other folders here are named then.
    pub shares: Vec<PathBuf>,
    /// The instance folder: pill-node's own, named as it was given. What is
    /// shared of it is held to be below wherever it is.
    pub instance: Option<PathBuf>,
}

/// `path` without Windows' verbatim prefix.
fn plain(path: &Path) -> &Path {
    path.to_str().and_then(|text| text.strip_prefix(r"\\?\")).map_or(path, Path::new)
}

impl Reach {
    /// Every path as the system names it (symlinks resolved): what the
    /// rules below match.
    ///
    /// Each is looked up once: a share is held to where it was named by the
    /// same answer it is then given by.
    fn resolved(&self) -> Result<Reach, String> {
        let look = |path: &Path| std::fs::canonicalize(path).map_err(|e| format!("{}: {e}", path.display()));
        let instance = self.instance.as_deref().map(|named| look(named).map(|real| (named, real))).transpose()?;
        let one = |path: &PathBuf| -> Result<PathBuf, String> {
            let now = look(path)?;
            if self.shares.contains(path) {
                let below = instance.as_ref().and_then(|(named, real)| Some(real.join(path.strip_prefix(named).ok()?)));
                if plain(&now) != plain(below.as_deref().unwrap_or(path)) {
                    return Err(format!("the shared folder {} leads elsewhere, to {}", path.display(), now.display()));
                }
            }
            Ok(now)
        };
        let real = |paths: &[PathBuf]| -> Result<Vec<PathBuf>, String> { paths.iter().map(one).collect() };
        let given = self.read_files.iter().chain(&self.write_files).chain(&self.read_dirs).chain(&self.write_dirs).cloned().collect();
        let (read_dirs, write_dirs) = (real(&self.read_dirs)?, real(&self.write_dirs)?);
        // By the same answer, too: never looked up again.
        let shares = self.read_dirs.iter().zip(&read_dirs).chain(self.write_dirs.iter().zip(&write_dirs)).filter(|(given, _)| self.shares.contains(given)).map(|(_, real)| real.clone()).collect();
        Ok(Reach { read_files: real(&self.read_files)?, write_files: real(&self.write_files)?, read_dirs, write_dirs, given, sockets: self.sockets.clone(), shares, instance: self.instance.clone() })
    }
}

#[cfg(all(test, unix))]
mod share_tests {
    use super::*;

    /// A share swapped for a link since pill-node looked at it, or reached
    /// through one, is not given; the instance folder may itself be reached
    /// through a link, but nothing shared of it may be one.
    #[test]
    fn a_share_that_leads_elsewhere_is_refused() {
        let root = std::fs::canonicalize(std::env::temp_dir()).unwrap().join(format!("pill-confine-shares-{}", std::process::id()));
        let link = |to: &Path, at: &Path| std::os::unix::fs::symlink(to, at).unwrap();
        for dir in ["work/deep", "outside/deep", "vm/tmp"] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
        }
        link(&root.join("vm"), &root.join("vm-link"));
        let held = |share: &str, instance: &str| {
            let share = root.join(share);
            Reach { write_dirs: vec![share.clone()], shares: vec![share], instance: Some(root.join(instance)), ..Reach::default() }.resolved().map(|reach| reach.write_dirs)
        };
        assert_eq!(held("work/deep", "vm"), Ok(vec![root.join("work/deep")]));
        assert_eq!(held("vm/tmp", "vm"), Ok(vec![root.join("vm/tmp")]));
        assert_eq!(held("vm-link/tmp", "vm-link"), Ok(vec![root.join("vm/tmp")]));
        // The folder itself, then one above it.
        std::fs::remove_dir(root.join("work/deep")).unwrap();
        link(&root.join("outside"), &root.join("work/deep"));
        assert!(held("work/deep", "vm").unwrap_err().contains("leads elsewhere"));
        std::fs::remove_dir_all(root.join("work")).unwrap();
        link(&root.join("outside"), &root.join("work"));
        assert!(held("work/deep", "vm").unwrap_err().contains("leads elsewhere"));
        std::fs::remove_dir(root.join("vm/tmp")).unwrap();
        link(&root.join("outside"), &root.join("vm/tmp"));
        assert!(held("vm-link/tmp", "vm-link").unwrap_err().contains("leads elsewhere"));
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// One swapped after it was resolved, as its rule is made: the rule is for
    /// that folder or there is none.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_rule_is_never_for_where_a_link_leads() {
        let root = std::fs::canonicalize(std::env::temp_dir()).unwrap().join(format!("pill-confine-rule-{}", std::process::id()));
        for dir in ["work/deep", "outside/deep"] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
        }
        let opened = |path: &str| {
            imp::open_resolved(&root.join(path)).map(|fd| {
                // SAFETY: the descriptor just opened.
                unsafe { libc::close(fd) };
            })
        };
        opened("work/deep").unwrap();
        let link = |at: &str| std::os::unix::fs::symlink(root.join("outside"), root.join(at)).unwrap();
        std::fs::remove_dir(root.join("work/deep")).unwrap();
        link("work/deep");
        assert_eq!(opened("work/deep").unwrap_err().raw_os_error(), Some(libc::ELOOP));
        std::fs::remove_dir_all(root.join("work")).unwrap();
        link("work");
        assert_eq!(opened("work/deep").unwrap_err().raw_os_error(), Some(libc::ELOOP));
        std::fs::remove_dir_all(&root).unwrap();
    }
}

/// Whether this machine can confine the helper; why not otherwise.
pub fn available() -> Result<(), String> {
    imp::available()
}

/// Confines this process, for good. Call it while it has one thread. Not on
/// Windows, where a confinement is given to a process only when it is made
/// (`spawn`).
#[cfg(not(windows))]
pub fn apply(reach: &Reach) -> Result<(), String> {
    imp::apply(&reach.resolved()?)
}

#[cfg(target_os = "linux")]
mod imp {
    use super::Reach;
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;

    // Landlock (linux/landlock.h).
    const CREATE_RULESET_VERSION: u32 = 1;
    const RULE_PATH_BENEATH: u32 = 1;
    const EXECUTE: u64 = 1 << 0;
    const WRITE_FILE: u64 = 1 << 1;
    const READ_FILE: u64 = 1 << 2;
    const READ_DIR: u64 = 1 << 3;
    const REMOVE_DIR: u64 = 1 << 4;
    const REMOVE_FILE: u64 = 1 << 5;
    const MAKE_CHAR: u64 = 1 << 6;
    const MAKE_DIR: u64 = 1 << 7;
    const MAKE_REG: u64 = 1 << 8;
    const MAKE_SOCK: u64 = 1 << 9;
    const MAKE_FIFO: u64 = 1 << 10;
    const MAKE_BLOCK: u64 = 1 << 11;
    const MAKE_SYM: u64 = 1 << 12;
    const REFER: u64 = 1 << 13; // ABI 2
    const TRUNCATE: u64 = 1 << 14; // ABI 3
    const IOCTL_DEV: u64 = 1 << 15; // ABI 5
    const NET_BIND_TCP: u64 = 1 << 0; // ABI 4
    const NET_CONNECT_TCP: u64 = 1 << 1;
    const SCOPE_ABSTRACT_UNIX: u64 = 1 << 0; // ABI 6
    const SCOPE_SIGNAL: u64 = 1 << 1;

    #[repr(C)]
    struct RulesetAttr {
        handled_access_fs: u64,
        handled_access_net: u64,
        scoped: u64,
    }

    #[repr(C, packed)]
    struct PathBeneath {
        allowed_access: u64,
        parent_fd: i32,
    }

    /// The Landlock ABI this kernel speaks, 0 when it has none.
    fn abi() -> i64 {
        // SAFETY: the version query takes no attribute.
        let abi = unsafe { libc::syscall(libc::SYS_landlock_create_ruleset, std::ptr::null::<RulesetAttr>(), 0usize, CREATE_RULESET_VERSION) };
        abi.max(0)
    }

    pub fn available() -> Result<(), String> {
        match abi() {
            0 => Err("Landlock is not enabled in this kernel (it needs Linux 5.13 or later with landlock in the lsm= list)".into()),
            _ => Ok(()),
        }
    }

    /// What Landlock handles at `abi`: everything it knows of.
    fn handled_fs(abi: i64) -> u64 {
        let mut fs = EXECUTE | WRITE_FILE | READ_FILE | READ_DIR | REMOVE_DIR | REMOVE_FILE | MAKE_CHAR | MAKE_DIR | MAKE_REG | MAKE_SOCK | MAKE_FIFO | MAKE_BLOCK | MAKE_SYM;
        if abi >= 2 {
            fs |= REFER;
        }
        if abi >= 3 {
            fs |= TRUNCATE;
        }
        if abi >= 5 {
            fs |= IOCTL_DEV;
        }
        fs
    }

    /// What it never does in the VM's own folder, as pill-node's `VMM_NEVER` for
    /// cloud-hypervisor: put a link, a folder or a pipe where pill-node looks next,
    /// or move or take away a folder there. It makes, writes and removes plain
    /// files, and makes sockets.
    const NEVER_IN_ITS_OWN: u64 = MAKE_SYM | MAKE_DIR | REMOVE_DIR | REFER | MAKE_FIFO;

    const FILE_RIGHTS: u64 = EXECUTE | WRITE_FILE | READ_FILE | TRUNCATE | IOCTL_DEV;

    /// openat2(2) (linux/openat2.h): how to open a path no part of which is a
    /// link. In every kernel with Landlock (5.6; Landlock is 5.13).
    #[repr(C)]
    struct OpenHow {
        flags: u64,
        mode: u64,
        resolve: u64,
    }
    const RESOLVE_NO_SYMLINKS: u64 = 0x04;

    /// Opens `path`, resolved already, to name it in a rule. It is refused if
    /// any part of it has become a link since: the rule would be for wherever
    /// that leads.
    pub(super) fn open_resolved(path: &Path) -> std::io::Result<i32> {
        let c = CString::new(path.as_os_str().as_bytes())?;
        let how = OpenHow { flags: (libc::O_PATH | libc::O_CLOEXEC) as u64, mode: 0, resolve: RESOLVE_NO_SYMLINKS };
        // SAFETY: a NUL-terminated path and an `open_how` of the size said,
        // read by the kernel during the call.
        let fd = unsafe { libc::syscall(libc::SYS_openat2, libc::AT_FDCWD, c.as_ptr(), &how as *const OpenHow, std::mem::size_of::<OpenHow>()) };
        if fd < 0 { Err(std::io::Error::last_os_error()) } else { Ok(fd as i32) }
    }

    /// Lets the ruleset's process reach what `reach` names, and nothing else
    /// of it if it moved.
    fn add_resolved(ruleset: i32, path: &Path, access: u64, handled: u64) -> Result<(), String> {
        let fd = open_resolved(path).map_err(|err| format!("{}: {err}", path.display()))?;
        rule(ruleset, path, fd, access, handled)
    }

    fn add(ruleset: i32, path: &Path, access: u64, handled: u64) -> Result<(), String> {
        let c = CString::new(path.as_os_str().as_bytes()).map_err(|_| format!("{} has a NUL in it", path.display()))?;
        // SAFETY: open(2) of a NUL-terminated path; closed below.
        let fd = unsafe { libc::open(c.as_ptr(), libc::O_PATH | libc::O_CLOEXEC) };
        if fd < 0 {
            return Err(format!("{}: {}", path.display(), std::io::Error::last_os_error()));
        }
        rule(ruleset, path, fd, access, handled)
    }

    /// The rule for what is open as `fd`, which is closed.
    fn rule(ruleset: i32, path: &Path, fd: i32, access: u64, handled: u64) -> Result<(), String> {
        // SAFETY: fstat(2) of an open descriptor into a zeroed struct.
        let is_dir = unsafe {
            let mut stat: libc::stat = std::mem::zeroed();
            libc::fstat(fd, &mut stat) == 0 && stat.st_mode & libc::S_IFMT == libc::S_IFDIR
        };
        let access = access & handled & if is_dir { u64::MAX } else { FILE_RIGHTS };
        let rule = PathBeneath { allowed_access: access, parent_fd: fd };
        // SAFETY: a path-beneath rule read by the kernel during the call.
        let rc = unsafe { libc::syscall(libc::SYS_landlock_add_rule, ruleset, RULE_PATH_BENEATH, &rule as *const PathBeneath, 0u32) };
        let err = std::io::Error::last_os_error();
        // SAFETY: closing the descriptor opened above.
        unsafe { libc::close(fd) };
        if rc != 0 {
            return Err(format!("a Landlock rule for {}: {err}", path.display()));
        }
        Ok(())
    }

    fn landlock(reach: &Reach) -> Result<(), String> {
        let abi = abi();
        if abi == 0 {
            return available();
        }
        let fs = handled_fs(abi);
        let attr = RulesetAttr {
            handled_access_fs: fs,
            // No TCP at all: the helper's only sockets are AF_UNIX.
            handled_access_net: if abi >= 4 { NET_BIND_TCP | NET_CONNECT_TCP } else { 0 },
            // Nor abstract sockets or signals outside this process.
            scoped: if abi >= 6 { SCOPE_ABSTRACT_UNIX | SCOPE_SIGNAL } else { 0 },
        };
        let size = match abi {
            1..=3 => 8,
            4 | 5 => 16,
            _ => std::mem::size_of::<RulesetAttr>(),
        };
        // SAFETY: the attribute is read by the kernel during the call, `size` bytes of it.
        let ruleset = unsafe { libc::syscall(libc::SYS_landlock_create_ruleset, &attr as *const RulesetAttr, size, 0u32) };
        if ruleset < 0 {
            return Err(format!("landlock_create_ruleset: {}", std::io::Error::last_os_error()));
        }
        let ruleset = ruleset as i32;
        let read = READ_FILE | READ_DIR;
        // Everything a folder's owner does in it but running programs and
        // making device nodes: a share's, which libkrun writes for the guest.
        let write = read | WRITE_FILE | REMOVE_DIR | REMOVE_FILE | MAKE_DIR | MAKE_REG | MAKE_SOCK | MAKE_FIFO | MAKE_SYM | REFER | TRUNCATE;
        let ruled = (|| {
            for path in &reach.read_files {
                add_resolved(ruleset, path, READ_FILE, fs)?;
            }
            for path in &reach.write_files {
                add_resolved(ruleset, path, READ_FILE | WRITE_FILE, fs)?;
            }
            for path in &reach.read_dirs {
                add_resolved(ruleset, path, read, fs)?;
            }
            for path in &reach.write_dirs {
                // A share in the VM's own folder (`tmp`) has a rule of its own.
                let own = !reach.shares.contains(path);
                add_resolved(ruleset, path, if own { write & !NEVER_IN_ITS_OWN } else { write }, fs)?;
            }
            // The VMM's own: KVM, and what libkrun reads at start.
            add(ruleset, Path::new("/dev/kvm"), READ_FILE | WRITE_FILE | IOCTL_DEV, fs)?;
            for path in ["/dev/null", "/dev/zero", "/dev/urandom"] {
                add(ruleset, Path::new(path), READ_FILE | WRITE_FILE, fs)?;
            }
            for path in ["/sys/module/kvm_intel/parameters", "/sys/module/kvm_amd/parameters", "/sys/devices/system/cpu"] {
                if Path::new(path).exists() {
                    add(ruleset, Path::new(path), read, fs)?;
                }
            }
            Ok::<(), String>(())
        })();
        let restricted = ruled.and_then(|()| {
            // SAFETY: prctl and landlock_restrict_self on this thread; the
            // ruleset descriptor is the one made above.
            unsafe {
                if libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0 {
                    return Err(format!("no_new_privs: {}", std::io::Error::last_os_error()));
                }
                if libc::syscall(libc::SYS_landlock_restrict_self, ruleset, 0u32) != 0 {
                    return Err(format!("landlock_restrict_self: {}", std::io::Error::last_os_error()));
                }
            }
            Ok(())
        });
        // SAFETY: closing the ruleset descriptor.
        unsafe { libc::close(ruleset) };
        restricted
    }

    // seccomp (linux/seccomp.h, linux/filter.h, linux/audit.h).
    const SECCOMP_SET_MODE_FILTER: u32 = 1;
    const SECCOMP_FILTER_FLAG_TSYNC: u32 = 1;
    pub(crate) const RET_KILL_PROCESS: u32 = 0x8000_0000;
    pub(crate) const RET_ERRNO: u32 = 0x0005_0000;
    pub(crate) const RET_ALLOW: u32 = 0x7fff_0000;
    const LD_W_ABS: u16 = 0x20;
    const ALU_AND_K: u16 = 0x54;
    const JEQ_K: u16 = 0x15;
    const JSET_K: u16 = 0x45;
    const RET_K: u16 = 0x06;
    #[cfg(target_arch = "x86_64")]
    pub(crate) const ARCH: u32 = 0xc000_003e;
    #[cfg(target_arch = "aarch64")]
    pub(crate) const ARCH: u32 = 0xc000_00b7;
    /// seccomp_data: nr at 0, arch at 4, each argument's low half at 16 + 8n.
    const NR: u32 = 0;
    const ARCH_AT: u32 = 4;
    const ARG0: u32 = 16;
    const ARG1: u32 = 24;
    const CLONE_NEW: u32 = 0x7e02_0080;
    /// `SOCK_TYPE_MASK`: a socket's type without `SOCK_NONBLOCK`/`SOCK_CLOEXEC`.
    const SOCK_TYPE_MASK: u32 = 0xf;

    #[repr(C)]
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Insn {
        code: u16,
        jt: u8,
        jf: u8,
        k: u32,
    }

    #[repr(C)]
    struct Prog {
        len: u16,
        filter: *const Insn,
    }

    fn op(code: u16, k: u32) -> Insn {
        Insn { code, jt: 0, jf: 0, k }
    }

    fn jump(code: u16, k: u32, jt: u8, jf: u8) -> Insn {
        Insn { code, jt, jf, k }
    }

    /// System calls the helper never makes: refused with EPERM.
    #[cfg(all(target_arch = "aarch64", target_env = "musl"))]
    const SYS_KEXEC_FILE_LOAD: libc::c_long = 294;
    #[cfg(not(all(target_arch = "aarch64", target_env = "musl")))]
    const SYS_KEXEC_FILE_LOAD: libc::c_long = libc::SYS_kexec_file_load;

    fn refused() -> Vec<libc::c_long> {
        #[cfg_attr(not(target_arch = "x86_64"), allow(unused_mut))]
        let mut nrs = vec![
            libc::SYS_execve,
            libc::SYS_execveat,
            libc::SYS_ptrace,
            libc::SYS_process_vm_readv,
            libc::SYS_process_vm_writev,
            libc::SYS_process_madvise,
            libc::SYS_pidfd_getfd,
            libc::SYS_kexec_load,
            SYS_KEXEC_FILE_LOAD,
            libc::SYS_reboot,
            libc::SYS_mount,
            libc::SYS_umount2,
            libc::SYS_pivot_root,
            libc::SYS_chroot,
            libc::SYS_open_tree,
            libc::SYS_move_mount,
            libc::SYS_fsopen,
            libc::SYS_fsconfig,
            libc::SYS_fsmount,
            libc::SYS_fspick,
            libc::SYS_mount_setattr,
            libc::SYS_unshare,
            libc::SYS_setns,
            libc::SYS_bpf,
            libc::SYS_perf_event_open,
            libc::SYS_userfaultfd,
            libc::SYS_keyctl,
            libc::SYS_add_key,
            libc::SYS_request_key,
            libc::SYS_init_module,
            libc::SYS_finit_module,
            libc::SYS_delete_module,
            libc::SYS_open_by_handle_at,
            libc::SYS_name_to_handle_at,
            libc::SYS_swapon,
            libc::SYS_swapoff,
            libc::SYS_acct,
            libc::SYS_quotactl,
            libc::SYS_fanotify_init,
            libc::SYS_io_uring_setup,
            libc::SYS_io_uring_enter,
            libc::SYS_io_uring_register,
            libc::SYS_settimeofday,
            libc::SYS_clock_settime,
            libc::SYS_clock_adjtime,
            libc::SYS_adjtimex,
            libc::SYS_sethostname,
            libc::SYS_setdomainname,
            libc::SYS_personality,
        ];
        #[cfg(target_arch = "x86_64")]
        nrs.extend([libc::SYS_iopl, libc::SYS_ioperm, libc::SYS_modify_ldt, libc::SYS_uselib]);
        // Calls of their own there; elsewhere there is `clone` alone, held below.
        #[cfg(target_arch = "x86_64")]
        nrs.extend([libc::SYS_fork, libc::SYS_vfork]);
        nrs
    }

    /// The filter. The helper makes threads and no other process, by any call there is:
    /// who ends it ends one process, and waits for that one alone, so a child would go on
    /// writing the VM's disk and folders after. (Its network process is started before.)
    /// Its layout, with every jump forward:
    ///   not this architecture (or x32)  -> kill
    ///   a refused call                  -> EPERM
    ///   clone3                          -> ENOSYS (glibc then uses clone)
    ///   fork, vfork                     -> EPERM (among the refused)
    ///   clone with a CLONE_NEW* flag, or not of a thread -> EPERM
    ///   socket/socketpair not AF_UNIX   -> EAFNOSUPPORT
    ///   either, not stream or seqpacket -> EPERM (as pill-node's `vmm_filter` for
    ///                                      cloud-hypervisor; the network device's
    ///                                      datagram pair is made before)
    ///   anything else                   -> allowed
    pub fn filter() -> Vec<Insn> {
        let refused = refused();
        let mut p = vec![op(LD_W_ABS, ARCH_AT), jump(JEQ_K, ARCH, 1, 0), op(RET_K, RET_KILL_PROCESS), op(LD_W_ABS, NR)];
        #[cfg(target_arch = "x86_64")]
        {
            // x32 calls have bit 30 set.
            p.push(jump(JSET_K, 0x4000_0000, 0, 1));
            p.push(op(RET_K, RET_KILL_PROCESS));
        }
        // After the refused list: clone3 (2), clone (5), the sockets (10), allow,
        // then the EPERM every refused call jumps to.
        let tail = 2 + 5 + 10 + 1;
        for (i, nr) in refused.iter().enumerate() {
            let left = refused.len() - i - 1;
            p.push(jump(JEQ_K, *nr as u32, (left + tail) as u8, 0));
        }
        // clone3: its flags are in memory a filter cannot read.
        p.push(jump(JEQ_K, libc::SYS_clone3 as u32, 0, 1));
        p.push(op(RET_K, RET_ERRNO | libc::ENOSYS as u32));
        // clone: flags are its first argument on x86_64 and arm64.
        p.push(jump(JEQ_K, libc::SYS_clone as u32, 0, 4));
        p.push(op(LD_W_ABS, ARG0));
        p.push(jump(JSET_K, CLONE_NEW, 1, 0)); // to the refusal
        p.push(jump(JSET_K, libc::CLONE_THREAD as u32, 11, 0)); // to allow
        p.push(op(RET_K, RET_ERRNO | libc::EPERM as u32));
        // socket and socketpair: the family first, then the type.
        p.push(jump(JEQ_K, libc::SYS_socket as u32, 1, 0));
        p.push(jump(JEQ_K, libc::SYS_socketpair as u32, 0, 8)); // any other call: to allow
        p.push(op(LD_W_ABS, ARG0));
        p.push(jump(JEQ_K, libc::AF_UNIX as u32, 1, 0));
        p.push(op(RET_K, RET_ERRNO | libc::EAFNOSUPPORT as u32));
        p.push(op(LD_W_ABS, ARG1));
        p.push(op(ALU_AND_K, SOCK_TYPE_MASK));
        p.push(jump(JEQ_K, libc::SOCK_STREAM as u32, 2, 0)); // to allow
        p.push(jump(JEQ_K, libc::SOCK_SEQPACKET as u32, 1, 0)); // to allow
        p.push(op(RET_K, RET_ERRNO | libc::EPERM as u32));
        p.push(op(RET_K, RET_ALLOW));
        p.push(op(RET_K, RET_ERRNO | libc::EPERM as u32));
        p
    }

    fn seccomp() -> Result<(), String> {
        let filter = filter();
        let prog = Prog { len: filter.len() as u16, filter: filter.as_ptr() };
        // SAFETY: the program is read by the kernel during the call. no_new_privs
        // was set by landlock() already; set again in case.
        unsafe {
            libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0);
            if libc::syscall(libc::SYS_seccomp, SECCOMP_SET_MODE_FILTER, SECCOMP_FILTER_FLAG_TSYNC, &prog as *const Prog) != 0 {
                return Err(format!("seccomp: {}", std::io::Error::last_os_error()));
            }
        }
        Ok(())
    }

    pub fn apply(reach: &Reach) -> Result<(), String> {
        landlock(reach)?;
        seccomp()
    }

    #[cfg(test)]
    pub(super) fn run_filter(filter: &[Insn], arch: u32, nr: u32, args: [u32; 2]) -> u32 {
        let mut pc = 0usize;
        let mut acc = 0u32;
        loop {
            let i = filter[pc];
            match i.code {
                LD_W_ABS => {
                    acc = match i.k {
                        NR => nr,
                        ARCH_AT => arch,
                        ARG0 => args[0],
                        ARG1 => args[1],
                        k => panic!("loads {k}"),
                    };
                    pc += 1;
                }
                ALU_AND_K => {
                    acc &= i.k;
                    pc += 1;
                }
                JEQ_K => pc += 1 + if acc == i.k { i.jt } else { i.jf } as usize,
                JSET_K => pc += 1 + if acc & i.k != 0 { i.jt } else { i.jf } as usize,
                RET_K => return i.k,
                code => panic!("op {code:#x}"),
            }
        }
    }

}

/// The macOS confinement's text, apart from applying it, so that its tests run on
/// every Unix.
#[cfg(any(target_os = "macos", all(test, unix)))]
mod seatbelt {
    use super::Reach;
    use std::path::Path;

    fn quoted(path: &Path) -> String {
        let text = path.to_string_lossy();
        format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
    }

    /// The profile: nothing but what `reach` names, the system's own
    /// libraries (libkrun and Hypervisor.framework load lazily) and the
    /// VMM's needs. No other program, no network but its exec socket.
    pub fn profile(reach: &Reach) -> String {
        let list = |paths: &[std::path::PathBuf], kind: &str| paths.iter().map(|p| format!("({kind} {})", quoted(p))).collect::<Vec<_>>().join(" ");
        let mut p = String::from(
            "(version 1)\n\
             (deny default)\n\
             (allow process-info* (target self))\n\
             (allow signal (target self))\n\
             (allow sysctl-read)\n\
             (allow file-read* (subpath \"/usr/lib\") (subpath \"/System/Library\") (subpath \"/Library/Apple/System/Library\") (subpath \"/private/var/db/dyld\") (subpath \"/System/Cryptexes\"))\n\
             (allow file-read* file-write-data (literal \"/dev/null\") (literal \"/dev/zero\") (literal \"/dev/urandom\") (literal \"/dev/random\"))\n\
             (allow file-read-metadata (literal \"/\") (literal \"/.vol\") (literal \"/private\") (literal \"/private/var\") (literal \"/var\") (literal \"/Volumes\"))\n\
             (allow mach-lookup (global-name \"com.apple.system.logger\"))\n",
        );
        // Each folder above what it reaches, and each path as given, by its
        // metadata only: walking to a file reads the folders (and symlinks)
        // on the way.
        let mut above: Vec<std::path::PathBuf> = reach.given.clone();
        for path in reach.read_files.iter().chain(&reach.write_files).chain(&reach.read_dirs).chain(&reach.write_dirs).chain(&reach.given) {
            for dir in path.ancestors().skip(1) {
                if !above.iter().any(|a| a == dir) {
                    above.push(dir.to_owned());
                }
            }
        }
        if !above.is_empty() {
            p.push_str(&format!("(allow file-read-metadata {})\n", list(&above, "literal")));
        }
        if !reach.read_files.is_empty() {
            p.push_str(&format!("(allow file-read* file-ioctl {})\n", list(&reach.read_files, "literal")));
        }
        if !reach.write_files.is_empty() {
            p.push_str(&format!("(allow file-read* file-write* file-ioctl {})\n", list(&reach.write_files, "literal")));
        }
        if !reach.read_dirs.is_empty() {
            p.push_str(&format!("(allow file-read* {})\n", list(&reach.read_dirs, "subpath")));
        }
        if !reach.write_dirs.is_empty() {
            let dirs = list(&reach.write_dirs, "subpath");
            p.push_str(&format!("(allow file-read* file-write* file-ioctl {dirs})\n"));
            // The exec socket libkrun listens on, in the instance folder.
            let sockets = reach.write_dirs.iter().map(|d| format!("(local unix-socket (subpath {}))", quoted(d))).collect::<Vec<_>>().join(" ");
            p.push_str(&format!("(allow network-bind network-inbound {sockets})\n"));
            for own in reach.write_dirs.iter().filter(|dir| !reach.shares.contains(dir)) {
                p.push_str(&held_to_files(own, &reach.shares));
            }
        }
        p
    }

    /// What it never does in a folder of the VM's own, `own`, as `NEVER_IN_ITS_OWN`
    /// on Linux: put anything there but a plain file or a socket (no link, folder or
    /// pipe, made, moved or cloned there), or move or take away a folder, itself among
    /// them. A share in it (`tmp`) is the guest's to change, but not to move away.
    ///
    /// The shares are left out of what is refused: a later rule that allows
    /// `file-write*` does not undo one that refuses `file-write-create`.
    /// A plain file it may still move, or link to, from one folder in there to another,
    /// which Landlock refuses: it may write either.
    ///
    /// What that leaves (tried on macOS 27.0): two names exchanged in one step
    /// (`renamex_np` with `RENAME_SWAP`) are judged by what each held, so a link in the
    /// share can still take the place of a plain file here, though not of a folder.
    /// The call cannot be refused, for it is how the guest exchanges two of its own.
    /// So pill-node believes no name in here, on any system (`driver::nothing_swapped`,
    /// and what it opens it opens through no link).
    fn held_to_files(own: &Path, shares: &[std::path::PathBuf]) -> String {
        let shares: Vec<String> = shares.iter().filter(|share| share.starts_with(own)).map(|share| quoted(share)).collect();
        let own = quoted(own);
        let beside: String = shares.iter().map(|share| format!(" (require-not (subpath {share}))")).collect();
        let mut p = format!("(deny file-write-create (require-all (subpath {own}){beside} (require-not (require-any (vnode-type REGULAR-FILE) (vnode-type SOCKET)))))\n");
        p.push_str(&format!("(deny file-write-unlink (require-all (subpath {own}){beside} (vnode-type DIRECTORY)))\n"));
        for share in shares {
            p.push_str(&format!("(deny file-write-unlink (literal {share}))\n"));
        }
        p
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use super::Reach;
    use std::ffi::{CStr, CString};
    use std::os::raw::c_char;

    unsafe extern "C" {
        // <sandbox.h>: with flags 0, `profile` is the profile's text.
        fn sandbox_init(profile: *const c_char, flags: u64, errorbuf: *mut *mut c_char) -> i32;
        fn sandbox_free_error(errorbuf: *mut c_char);
    }

    pub fn available() -> Result<(), String> {
        Ok(())
    }

    pub fn apply(reach: &Reach) -> Result<(), String> {
        let text = CString::new(super::seatbelt::profile(reach)).map_err(|_| "the sandbox profile has a NUL in it".to_owned())?;
        let mut error: *mut c_char = std::ptr::null_mut();
        // SAFETY: a NUL-terminated profile; the error, when set, is freed below.
        let rc = unsafe { sandbox_init(text.as_ptr(), 0, &mut error) };
        if rc != 0 {
            let why = if error.is_null() {
                "sandbox_init failed".to_owned()
            } else {
                // SAFETY: sandbox_init set a NUL-terminated message.
                let why = unsafe { CStr::from_ptr(error) }.to_string_lossy().into_owned();
                // SAFETY: freeing what sandbox_init allocated.
                unsafe { sandbox_free_error(error) };
                why
            };
            return Err(format!("the sandbox: {why}"));
        }
        Ok(())
    }
}

#[cfg(windows)]
pub use imp::{Confined, Mode, WORKER_LPAC, check_confined, spawn, sweep_orphans, windows_folder};

/// What `whp_allowance` says where the hypervisor platform's device is not
/// there at all (`STATUS_OBJECT_NAME_NOT_FOUND` / `_PATH_NOT_FOUND`).
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) const WHP_MISSING: &str = "Windows Hypervisor Platform is not installed (\\Device\\VidExo missing)";

/// Why the hypervisor device's grant could not be told: the device is not
/// there (`WHP_MISSING`), or it could not be read (why).
#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum DeviceError {
    Missing,
    Unreadable(String),
}

/// One entry of the hypervisor device's access list, as far as the check
/// reads it: a plain allow entry (its mask, and whether its SID is the
/// `hypervisorPlatform` capability's), a plain deny entry (its mask, and
/// whether its SID is one every worker's token has: that capability's,
/// Everyone's or an all-application-packages one), a deny entry of another
/// kind (object, callback: its SID is not read), or anything else (skipped).
#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DeviceAce {
    Allow { mask: u32, names_capability: bool },
    Deny { mask: u32, names_worker: bool },
    OtherDeny(u8),
    Skipped,
}

/// `mask` with its generic rights as a file's specific ones, for the two
/// that matter here: `GENERIC_ALL` is read and write, `GENERIC_READ`
/// `FILE_READ_DATA`, `GENERIC_WRITE` `FILE_WRITE_DATA`.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn file_rights(mask: u32) -> u32 {
    const GENERIC_ALL: u32 = 0x1000_0000;
    const GENERIC_READ: u32 = 0x8000_0000;
    const GENERIC_WRITE: u32 = 0x4000_0000;
    let mut specific = mask & 0x0FFF_FFFF;
    if mask & GENERIC_ALL != 0 {
        specific |= WHP_DEVICE_NEEDS;
    }
    if mask & GENERIC_READ != 0 {
        specific |= 0x1;
    }
    if mask & GENERIC_WRITE != 0 {
        specific |= 0x2;
    }
    specific
}

/// What the entries allow the capability (its rights, mapped), or why the
/// list holds it back: a plain deny entry naming it, or a group every
/// worker is in, that takes read or write, or any deny entry this check
/// cannot read (fail closed).
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn device_grant(aces: &[DeviceAce]) -> Result<u32, String> {
    let mut granted = 0u32;
    for ace in aces {
        match *ace {
            DeviceAce::Allow { mask, names_capability: true } => granted |= file_rights(mask),
            DeviceAce::Deny { mask, names_worker: true } if file_rights(mask) & WHP_DEVICE_NEEDS != 0 => {
                return Err(format!("\\Device\\VidExo denies the confined VMM (its hypervisorPlatform capability, or everyone) {:#x}", file_rights(mask)));
            }
            DeviceAce::OtherDeny(kind) => return Err(format!("\\Device\\VidExo has a deny entry of type {kind} this check cannot read: refused")),
            _ => {}
        }
    }
    Ok(granted)
}

/// What the hypervisor platform's device must grant the confined VMM's
/// capability: `FILE_READ_DATA | FILE_WRITE_DATA`, the rights its handles
/// are opened with (Windows 11 26H2 grants `0x1201bf`).
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) const WHP_DEVICE_NEEDS: u32 = 0x1 | 0x2;

/// Whether the access the hypervisor platform's device (`\Device\VidExo`)
/// gives the `hypervisorPlatform` capability lets the confined VMM run a
/// VM: `granted` is the mask its access list allows that capability (0
/// when no entry names it), or why the list could not be read. Fails closed
/// with a reason `probe` and `boot` can show.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn whp_allowance_verdict(granted: Result<u32, DeviceError>) -> Result<(), String> {
    match granted {
        Err(DeviceError::Missing) => Err(WHP_MISSING.into()),
        Err(DeviceError::Unreadable(why)) => Err(format!("this Windows' hypervisor device could not be checked for the VMM's confinement ({why})")),
        Ok(0) => Err("this Windows does not let an AppContainer with the hypervisorPlatform capability use the hypervisor (\\Device\\VidExo grants it nothing): the VMM cannot run confined".into()),
        Ok(mask) if mask & WHP_DEVICE_NEEDS != WHP_DEVICE_NEEDS => Err(format!("this Windows lets the hypervisorPlatform capability only {mask:#x} of the hypervisor device, not read and write: the VMM cannot run confined")),
        Ok(_) => Ok(()),
    }
}

/// How long one that waits for a lock another holds goes on waiting: `stall`
/// from when that one last got further, and `most` in all. One that holds the
/// DACLs' lock says beside it that it got further (`imp::Beats`): a hung one
/// says nothing, and one that died holds no lock.
#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Debug)]
pub(crate) struct Patience {
    began: Instant,
    moved: Instant,
    stall: Duration,
    most: Duration,
    /// What was last read beside the lock.
    said: Option<String>,
    looked: Instant,
    /// How long, since the holder got further, this process did not run.
    paused: Duration,
}

#[cfg_attr(not(windows), allow(dead_code))]
impl Patience {
    /// The most that one look after another counts for. Who waits looks every
    /// half second: one that could not for longer did not run, and nor then, as
    /// a rule, did the holder (a virtual machine whose host stopped it, a laptop
    /// that slept). It would else be given up on as all go on again, before it
    /// could get any further.
    const AWAY: Duration = Duration::from_secs(2);

    /// `said`: what is beside the lock already, which may be of long ago.
    pub(crate) fn new(stall: Duration, most: Duration, now: Instant, said: Option<String>) -> Self {
        Self { began: now, moved: now, stall, most, said, looked: now, paused: Duration::ZERO }
    }

    /// Takes in what is `said` beside the lock `now`: whether who holds it got
    /// further. Nothing there to read says nothing.
    pub(crate) fn heard(&mut self, now: Instant, said: Option<String>) -> bool {
        self.paused += now.saturating_duration_since(self.looked).saturating_sub(Self::AWAY);
        self.looked = now;
        let Some(said) = said.filter(|said| !said.is_empty() && self.said.as_ref() != Some(said)) else { return false };
        self.said = Some(said);
        self.moved = now;
        self.paused = Duration::ZERO;
        true
    }

    /// How much longer it waits. `most` is by the clock, paused or not: so is
    /// pill-node's.
    pub(crate) fn left(&self, now: Instant) -> Duration {
        (self.moved + self.stall + self.paused).min(self.began + self.most).saturating_duration_since(now)
    }

    /// Why it waits no longer: `what` holds the lock. The time is all it
    /// waited, whichever lock that was spent on.
    pub(crate) fn why(&self, now: Instant, what: &str) -> String {
        let (waited, still) = (now.saturating_duration_since(self.began).as_secs(), now.saturating_duration_since(self.moved).saturating_sub(self.paused));
        if waited == 0 {
            return format!("another {what} holds its lock");
        }
        // Its process, for who looks for one that hangs.
        let who = self.said.as_ref().filter(|_| self.moved > self.began).and_then(|said| said.split(' ').next()).map_or(String::new(), |pid| format!(" (last process {pid}'s)"));
        if still < self.stall {
            return format!("another {what}{who} held its lock for over {waited} s and still goes on: a very large folder is being given to a VM, or taken back");
        }
        let paused = if self.paused.as_secs() > 0 { format!(", not counting {} s in which this process did not run", self.paused.as_secs()) } else { String::new() };
        format!("another {what}{who} held its lock for over {waited} s, the last {} s without getting any further{paused}", still.as_secs())
    }
}

/// Whether `tail`, what a ledger holds after its last line end, is the
/// beginning of a line `ledger_line` was writing as its process was killed.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn a_line_cut_short(tail: &str) -> bool {
    match tail.strip_prefix("u16:") {
        Some(hex) => hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')),
        None => "u16:".starts_with(tail),
    }
}

/// Windows: the VMM runs in a process of its own, confined when it is made.
///
/// An AppContainer, or a restricted token, is given to a process as it is
/// created, never to one that runs; so on Windows `pill-vm-krun serve` stays
/// a small supervisor that confines nothing of its own: it starts
/// pill-vm-net (outside the confinement, in its own kill-on-close job), then
/// `spawn`s the VMM worker (`pill-vm-krun vmm`):
///
/// - in an AppContainer whose one capability is `hypervisorPlatform` (what
///   Windows' own access list on the hypervisor's device grants; no network
///   capability: no TCP or UDP, loopback included), checked first
///   (`whp_allowance`, fail closed), and whose SID is granted, by an ACE of
///   its own on each path, only what `Reach` names (and the helper's own
///   binaries);
///   or, in `try-confined` alone (`Mode::Restricted`), a restricted token whose
///   restricting SIDs are a per-VM SID of its own (`restricted_sid`; the ACEs
///   then name it), Everyone and RESTRICTED;
/// - in a job: kill on close, one active process, no UI (desktop, clipboard,
///   global atoms, handles of other processes, system settings, exit);
/// - with child processes refused by the kernel
///   (`PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY`), extension points off,
///   no image from a remote share or with a low label;
/// - inheriting its three standard handles alone (`HANDLE_LIST`), with no
///   console (`DETACHED_PROCESS`) and an environment of SystemRoot, WINDIR,
///   USERPROFILE and LOCALAPPDATA only. It loads no user32: Phase 0C's
///   0xC0000142 was a user32-loading child on the SSH logon's service
///   desktop, which grants the package SID nothing.
///
/// Every path whose DACL is changed is written to a ledger first; `end`
/// takes each ACE away again (the per-VM SID's alone: inherited and other
/// ACEs stay as they were) and deletes the profile. A supervisor that dies
/// before that leaves its ledger, which `sweep_orphans` (`pill-vm-krun sweep`,
/// run by pill-node) finishes once the process that wrote it (pid and start
/// time) is gone.
#[cfg(windows)]
mod imp {
    use super::{Patience, Reach, a_line_cut_short};
    use std::ffi::{OsStr, OsString, c_void};
    use std::fs::{File, TryLockError};
    use std::io::Write;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::{AsRawHandle, FromRawHandle};
    use std::path::{Path, PathBuf};
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    use windows_sys::Win32::Foundation::{
        CloseHandle, DUPLICATE_SAME_ACCESS, DuplicateHandle, ERROR_ACCESS_DENIED, ERROR_INVALID_PARAMETER, ERROR_SHARING_VIOLATION, WAIT_ABANDONED, WAIT_OBJECT_0, WAIT_TIMEOUT, ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, FILETIME, GetLastError, HANDLE, HANDLE_FLAG_INHERIT, INVALID_HANDLE_VALUE, LocalFree, SetHandleInformation,
    };
    use windows_sys::Win32::Security::Authorization::{
        ConvertSidToStringSidW, ConvertStringSidToSidW, EXPLICIT_ACCESS_W, GRANT_ACCESS, GetNamedSecurityInfoW, NO_MULTIPLE_TRUSTEE, REVOKE_ACCESS, SE_FILE_OBJECT, SetEntriesInAclW, SetNamedSecurityInfoW, TRUSTEE_IS_SID, TRUSTEE_IS_UNKNOWN, TRUSTEE_W,
    };
    use windows_sys::Win32::Security::Isolation::{CreateAppContainerProfile, DeleteAppContainerProfile, DeriveAppContainerSidFromAppContainerName};
    use windows_sys::Win32::Security::{
        ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, CONTAINER_INHERIT_ACE, CreateRestrictedToken, DACL_SECURITY_INFORMATION, DISABLE_MAX_PRIVILEGE, DeriveCapabilitySidsFromName, EqualSid, FreeSid, GetAce, IsValidSid, GetSecurityDescriptorControl, GetSecurityDescriptorDacl, GetTokenInformation, NO_INHERITANCE, OBJECT_INHERIT_ACE, PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SE_DACL_PROTECTED,
        SECURITY_CAPABILITIES, SID_AND_ATTRIBUTES, TOKEN_ADJUST_DEFAULT, TOKEN_ADJUST_SESSIONID, TOKEN_ASSIGN_PRIMARY, TOKEN_DUPLICATE, TOKEN_QUERY, TokenIsAppContainer, TokenIsRestricted, UNPROTECTED_DACL_SECURITY_INFORMATION,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        DELETE, FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_TAG_INFO, FILE_DELETE_CHILD, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_GENERIC_EXECUTE, FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_READ_ATTRIBUTES, FILE_READ_DATA, FILE_SHARE_READ, FILE_SHARE_WRITE, FileAttributeTagInfo,
        GetFileInformationByHandleEx, GetFinalPathNameByHandleW, READ_CONTROL,
    };
    use windows_sys::Win32::System::Console::{GetStdHandle, STD_ERROR_HANDLE};
    use windows_sys::Win32::System::Environment::{CreateEnvironmentBlock, DestroyEnvironmentBlock};
    use windows_sys::Win32::System::JobObjects::{
        CreateJobObjectW, JOB_OBJECT_LIMIT_ACTIVE_PROCESS, JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOB_OBJECT_UILIMIT_DESKTOP, JOB_OBJECT_UILIMIT_DISPLAYSETTINGS, JOB_OBJECT_UILIMIT_EXITWINDOWS, JOB_OBJECT_UILIMIT_GLOBALATOMS, JOB_OBJECT_UILIMIT_HANDLES,
        JOB_OBJECT_UILIMIT_READCLIPBOARD, JOB_OBJECT_UILIMIT_SYSTEMPARAMETERS, JOB_OBJECT_UILIMIT_WRITECLIPBOARD, JOBOBJECT_BASIC_UI_RESTRICTIONS, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectBasicUIRestrictions, JobObjectExtendedLimitInformation, SetInformationJobObject, TerminateJobObject,
    };
    use windows_sys::Win32::System::Pipes::CreatePipe;
    use windows_sys::Win32::System::Registry::{HKEY, HKEY_CURRENT_USER, KEY_READ, RRF_RT_REG_SZ, RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW};
    use windows_sys::Win32::System::SystemInformation::GetSystemWindowsDirectoryW;
    use windows_sys::Win32::System::Threading::{
        CREATE_UNICODE_ENVIRONMENT, CreateMutexW, ReleaseMutex, CreateProcessAsUserW, CreateProcessW, DETACHED_PROCESS, DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT, GetCurrentProcess, GetCurrentProcessId, GetExitCodeProcess, GetProcessIoCounters, GetProcessTimes, INFINITE, IO_COUNTERS, InitializeProcThreadAttributeList, OpenProcess,
        OpenProcessToken, PROC_THREAD_ATTRIBUTE_ALL_APPLICATION_PACKAGES_POLICY, PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY, PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROC_THREAD_ATTRIBUTE_JOB_LIST, PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY, PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, PROCESS_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION, STARTF_USESTDHANDLES, STARTUPINFOEXW,
        UpdateProcThreadAttribute, WaitForSingleObject,
    };

    /// Whether this machine confines the VMM: its Windows grants the
    /// `hypervisorPlatform` capability the hypervisor's device
    /// (`whp_allowance`), so the worker `spawn` makes can run the VM. Fails
    /// closed with the reason wherever the device is missing, unreadable,
    /// denies the worker, or grants it less than read and write; and where the
    /// folders the worker's start needs cannot be told. Nothing asks for a VM
    /// that is not confined: no variable, and no argument.
    pub fn available() -> Result<(), String> {
        whp_allowance()?;
        folders().map(|_| ())
    }

    // MARK: folders

    /// The folders the worker's environment and the ledgers need.
    struct Folders {
        /// `%SystemRoot%`.
        windows: PathBuf,
        /// `%USERPROFILE%`.
        profile: PathBuf,
        /// `%LOCALAPPDATA%`.
        local: PathBuf,
    }

    /// Windows' own folder, from Windows: pill-node starts this helper with
    /// an empty environment.
    pub fn windows_folder() -> Result<PathBuf, String> {
        let mut path = [0u16; 512];
        // SAFETY: a buffer of the length given.
        let len = unsafe { GetSystemWindowsDirectoryW(path.as_mut_ptr(), path.len() as u32) } as usize;
        if len == 0 || len >= path.len() {
            return Err(last_error("GetSystemWindowsDirectoryW"));
        }
        Ok(PathBuf::from(OsString::from_wide(&path[..len])))
    }

    /// The variables Windows gives this process's user at logon, from its
    /// token (the registry), whatever this process was started with.
    fn user_variables() -> Result<Vec<(String, OsString)>, String> {
        let mut token: HANDLE = std::ptr::null_mut();
        // SAFETY: this process's token, closed below.
        if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY | TOKEN_DUPLICATE, &mut token) } == 0 {
            return Err(last_error("OpenProcessToken"));
        }
        let mut block: *mut c_void = std::ptr::null_mut();
        // SAFETY: the token above; none of this process's variables taken in.
        let made = unsafe { CreateEnvironmentBlock(&mut block, token, 0) } != 0;
        let why = last_error("CreateEnvironmentBlock");
        // SAFETY: closing the token handle.
        unsafe { CloseHandle(token) };
        if !made || block.is_null() {
            return Err(why);
        }
        let mut variables = Vec::new();
        let mut at = block as *const u16;
        loop {
            // SAFETY: the block is NUL-terminated strings, an empty one last;
            // `at` is the start of one of them.
            let entry = unsafe {
                let len = (0..).take_while(|&i| *at.add(i) != 0).count();
                std::slice::from_raw_parts(at, len)
            };
            if entry.is_empty() {
                break;
            }
            // A name may start with `=` (`=C:`): never at the first unit.
            if let Some(eq) = entry.iter().skip(1).position(|&c| c == b'=' as u16).map(|i| i + 1) {
                variables.push((String::from_utf16_lossy(&entry[..eq]), OsString::from_wide(&entry[eq + 1..])));
            }
            // SAFETY: past this string's NUL, still in the block.
            at = unsafe { at.add(entry.len() + 1) };
        }
        // SAFETY: the block made above, not used after.
        unsafe { DestroyEnvironmentBlock(block) };
        Ok(variables)
    }

    /// This user's and Windows' folders, asked once.
    fn folders() -> Result<&'static Folders, String> {
        static FOLDERS: OnceLock<Folders> = OnceLock::new();
        if let Some(folders) = FOLDERS.get() {
            return Ok(folders);
        }
        let variables = user_variables()?;
        let folder = |name: &str| {
            let value = variables.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| PathBuf::from(v));
            value.filter(|path| path.is_absolute()).ok_or_else(|| format!("Windows names no {name} for this user"))
        };
        let found = Folders { windows: windows_folder()?, profile: folder("USERPROFILE")?, local: folder("LOCALAPPDATA")? };
        Ok(FOLDERS.get_or_init(|| found))
    }

    // MARK: the hypervisor capability (Phase 5C-3)

    /// The one capability the worker's token carries: Windows' own name for
    /// using the hypervisor platform. `\Device\VidExo` (vid.sys, behind
    /// WinHvPlatform.dll) grants its SID read and write, and nothing else
    /// grants it anything: no network, no files, no programs (measured live
    /// on Windows 11 26H2 b26300, Phase 5C-2). Derived from its name every
    /// time, never written down.
    const HYPERVISOR_CAPABILITY: &str = "hypervisorPlatform";

    /// The capability SID `name` derives to (not its group SID).
    fn capability_sid(name: &str) -> Result<Sid, String> {
        let (mut groups, mut group_count, mut caps, mut cap_count): (*mut PSID, u32, *mut PSID, u32) = (std::ptr::null_mut(), 0, std::ptr::null_mut(), 0);
        // SAFETY: a NUL-terminated name and plain out-parameters. Every SID
        // and both arrays are LocalAlloc'd by the call: the first capability
        // SID is kept (LocalFree'd by Sid), all else is freed here once.
        unsafe {
            if DeriveCapabilitySidsFromName(wide(OsStr::new(name)).as_ptr(), &mut groups, &mut group_count, &mut caps, &mut cap_count) == 0 {
                return Err(last_error("DeriveCapabilitySidsFromName"));
            }
            let mut kept: Option<PSID> = None;
            for (array, count, keep_first) in [(groups, group_count, false), (caps, cap_count, true)] {
                if array.is_null() {
                    continue;
                }
                for i in 0..count as usize {
                    let sid = *array.add(i);
                    if keep_first && i == 0 {
                        kept = Some(sid);
                    } else {
                        LocalFree(sid);
                    }
                }
                LocalFree(array.cast());
            }
            kept.map(|sid| Sid { sid, local: true }).ok_or_else(|| format!("no capability SID was derived from {name:?}"))
        }
    }

    #[repr(C)]
    struct UnicodeString {
        length: u16,
        maximum: u16,
        buffer: *mut u16,
    }

    #[repr(C)]
    struct ObjectAttributes {
        length: u32,
        root: HANDLE,
        name: *const UnicodeString,
        attributes: u32,
        descriptor: *mut c_void,
        quality: *mut c_void,
    }

    #[repr(C)]
    struct IoStatusBlock {
        status: usize,
        information: usize,
    }

    #[link(name = "ntdll", kind = "raw-dylib")]
    unsafe extern "system" {
        fn NtOpenFile(handle: *mut HANDLE, access: u32, attributes: *const ObjectAttributes, io: *mut IoStatusBlock, share: u32, options: u32) -> i32;
        fn NtQuerySecurityObject(handle: HANDLE, information: u32, descriptor: *mut c_void, length: u32, needed: *mut u32) -> i32;
        fn NtClose(handle: HANDLE) -> i32;
    }

    /// The hypervisor platform's device: WinHvPlatform.dll opens it for every
    /// partition, so its access list says who may run a VM.
    const WHP_DEVICE: &str = r"\Device\VidExo";

    /// The access mask `\Device\VidExo`'s access list allows `sid` (0 when
    /// no entry names it; an error when a deny entry names it or a group every
    /// worker is in, or the list cannot be read). Opened for `READ_CONTROL` alone, which Authenticated Users
    /// have: nothing on the device is changed.
    fn whp_device_grant(sid: &Sid) -> Result<u32, super::DeviceError> {
        const READ_CONTROL: u32 = 0x0002_0000;
        const SYNCHRONIZE: u32 = 0x0010_0000;
        const OBJ_CASE_INSENSITIVE: u32 = 0x40;
        const SHARE_ALL: u32 = 0x7;
        const ACCESS_ALLOWED_ACE_TYPE: u8 = 0;
        const ACCESS_DENIED_ACE_TYPE: u8 = 1;
        /// ACCESS_DENIED_OBJECT, _CALLBACK and _CALLBACK_OBJECT: deny entries
        /// whose SID sits elsewhere; never read, always refused.
        const OTHER_DENY_ACE_TYPES: [u8; 3] = [6, 10, 12];
        const INHERIT_ONLY_ACE: u8 = 0x08;
        /// Where the SID starts in a plain allow or deny entry: after its
        /// header (4 bytes) and mask (4 bytes).
        const SID_AT: usize = 8;
        const NAME_NOT_FOUND: u32 = 0xC000_0034;
        const PATH_NOT_FOUND: u32 = 0xC000_003A;
        let mut name: Vec<u16> = OsStr::new(WHP_DEVICE).encode_wide().collect();
        let text = UnicodeString { length: (name.len() * 2) as u16, maximum: (name.len() * 2) as u16, buffer: name.as_mut_ptr() };
        let attributes = ObjectAttributes { length: std::mem::size_of::<ObjectAttributes>() as u32, root: std::ptr::null_mut(), name: &text, attributes: OBJ_CASE_INSENSITIVE, descriptor: std::ptr::null_mut(), quality: std::ptr::null_mut() };
        let mut device: HANDLE = std::ptr::null_mut();
        let mut io = IoStatusBlock { status: 0, information: 0 };
        // SAFETY: the name and attributes outlive the call; the handle is
        // closed below.
        let status = unsafe { NtOpenFile(&mut device, READ_CONTROL | SYNCHRONIZE, &attributes, &mut io, SHARE_ALL, 0) };
        if status < 0 {
            if [NAME_NOT_FOUND, PATH_NOT_FOUND].contains(&(status as u32)) {
                return Err(super::DeviceError::Missing);
            }
            return Err(super::DeviceError::Unreadable(format!("{WHP_DEVICE} could not be opened to read its access list (NTSTATUS {:#010x})", status as u32)));
        }
        let mut buffer = vec![0u64; 1024];
        let mut needed = 0u32;
        // SAFETY: the device handle above; a buffer as long as said.
        let status = unsafe { NtQuerySecurityObject(device, DACL_SECURITY_INFORMATION, buffer.as_mut_ptr().cast(), (buffer.len() * 8) as u32, &mut needed) };
        // SAFETY: the handle opened above, closed once.
        unsafe { NtClose(device) };
        if status < 0 {
            return Err(super::DeviceError::Unreadable(format!("{WHP_DEVICE}'s access list could not be read (NTSTATUS {:#010x})", status as u32)));
        }
        let descriptor: PSECURITY_DESCRIPTOR = buffer.as_mut_ptr().cast();
        let (mut present, mut defaulted) = (0i32, 0i32);
        let mut dacl: *mut ACL = std::ptr::null_mut();
        // SAFETY: the self-relative descriptor the call wrote; the list it
        // gives points into `buffer`, alive below.
        if unsafe { GetSecurityDescriptorDacl(descriptor, &mut present, &mut dacl, &mut defaulted) } == 0 {
            return Err(super::DeviceError::Unreadable(last_error("GetSecurityDescriptorDacl")));
        }
        if present == 0 || dacl.is_null() {
            return Err(super::DeviceError::Unreadable(format!("{WHP_DEVICE} has no access list")));
        }
        // Everyone, ALL APPLICATION PACKAGES and ALL RESTRICTED APPLICATION
        // PACKAGES: a deny of any of them denies the worker too.
        let everyone = ["S-1-1-0", "S-1-15-2-1", "S-1-15-2-2"].into_iter().map(well_known).collect::<Result<Vec<_>, _>>().map_err(super::DeviceError::Unreadable)?;
        let mut aces = Vec::new();
        // SAFETY: a valid list. Each entry is read by its header's type
        // first, and its SID only when the entry's size holds the whole SID.
        unsafe {
            for i in 0..u32::from((*dacl).AceCount) {
                let mut ace: *mut c_void = std::ptr::null_mut();
                if GetAce(dacl, i, &mut ace) == 0 {
                    return Err(super::DeviceError::Unreadable(last_error("GetAce")));
                }
                let header = &*(ace as *const ACE_HEADER);
                if header.AceFlags & INHERIT_ONLY_ACE != 0 {
                    aces.push(super::DeviceAce::Skipped);
                    continue;
                }
                let kind = header.AceType;
                if kind != ACCESS_ALLOWED_ACE_TYPE && kind != ACCESS_DENIED_ACE_TYPE {
                    aces.push(if OTHER_DENY_ACE_TYPES.contains(&kind) { super::DeviceAce::OtherDeny(kind) } else { super::DeviceAce::Skipped });
                    continue;
                }
                // ACCESS_ALLOWED_ACE and ACCESS_DENIED_ACE share a layout:
                // header, mask, then the SID from `SidStart`. The SID's fixed
                // part (8 bytes) must fit before its length is read, and the
                // whole SID after.
                let size = usize::from(header.AceSize);
                if size < SID_AT + 8 {
                    return Err(super::DeviceError::Unreadable(format!("{WHP_DEVICE}'s access list has an entry too short for its SID")));
                }
                let entry = &*(ace as *const ACCESS_ALLOWED_ACE);
                let entry_sid: PSID = (&raw const entry.SidStart).cast_mut().cast();
                let sid_len = 8 + 4 * usize::from(*(entry_sid as *const u8).add(1));
                if SID_AT + sid_len > size || IsValidSid(entry_sid) == 0 {
                    return Err(super::DeviceError::Unreadable(format!("{WHP_DEVICE}'s access list has an entry whose SID does not fit it")));
                }
                let names_capability = EqualSid(entry_sid, sid.sid) != 0;
                aces.push(if kind == ACCESS_ALLOWED_ACE_TYPE { super::DeviceAce::Allow { mask: entry.Mask, names_capability } } else { super::DeviceAce::Deny { mask: entry.Mask, names_worker: names_capability || everyone.iter().any(|group| EqualSid(entry_sid, group.sid) != 0) } });
            }
        }
        super::device_grant(&aces).map_err(super::DeviceError::Unreadable)
    }

    /// Whether this Windows lets an AppContainer with only the
    /// `hypervisorPlatform` capability run a VM: its device grants that
    /// capability's SID read and write. `spawn` asks before it makes the
    /// worker, so a Windows (or policy) that took the entry away fails closed
    /// with this reason rather than as E_ACCESSDENIED in the worker.
    pub fn whp_allowance() -> Result<(), String> {
        let sid = capability_sid(HYPERVISOR_CAPABILITY)?;
        super::whp_allowance_verdict(whp_device_grant(&sid))
    }

    /// How the worker is confined.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Mode {
        /// An AppContainer whose one capability is `hypervisorPlatform`: no
        /// network, no files but those granted to its own SID.
        AppContainer,
        /// A restricted token, for `try-confined` alone: `serve` never makes one,
        /// and no VM runs under it. It opens few of Windows' own DLLs, so
        /// neither Winsock (`WSAStartup` 10107) nor libkrun (WinHvPlatform.dll,
        /// 126) starts. That is why nothing connects over TCP: the token itself
        /// has no rule about the network, as an AppContainer has.
        Restricted,
    }

    impl Mode {
        pub fn parse(text: Option<&str>) -> Result<Mode, String> {
            match text {
                None | Some("appcontainer") => Ok(Mode::AppContainer),
                Some("restricted") => Ok(Mode::Restricted),
                Some(other) => Err(format!("no confinement mode {other:?}")),
            }
        }

        pub fn name(self) -> &'static str {
            match self {
                Mode::AppContainer => "appcontainer",
                Mode::Restricted => "restricted",
            }
        }
    }

    fn wide(text: &OsStr) -> Vec<u16> {
        text.encode_wide().chain(std::iter::once(0)).collect()
    }

    fn os_error(what: &str, code: u32) -> String {
        format!("{what}: {}", std::io::Error::from_raw_os_error(code as i32))
    }

    fn last_error(what: &str) -> String {
        format!("{what}: {}", std::io::Error::last_os_error())
    }

    fn hresult(what: &str, hr: i32) -> String {
        format!("{what} failed (HRESULT {:#010x}: {})", hr as u32, std::io::Error::from_raw_os_error(hr & 0xffff))
    }

    // MARK: profiles and their owners

    const PREFIX: &str = "pill.vm.";

    /// A profile's name: its owner's pid and start time (a FILETIME, in hex),
    /// and a count, so a dead owner's profiles are told from a live one's
    /// even when Windows gives its pid to another process.
    pub(crate) fn profile_name(pid: u32, started: u64, n: u32) -> String {
        format!("{PREFIX}{pid}.{started:x}.{n}")
    }

    /// What a profile's name says: (pid, start time, count).
    fn profile_parts(name: &str) -> Option<(u32, u64, u32)> {
        let mut parts = name.strip_prefix(PREFIX)?.split('.');
        let pid = parts.next()?.parse().ok()?;
        let started = u64::from_str_radix(parts.next()?, 16).ok()?;
        let n = parts.next()?.parse::<u32>().ok()?;
        parts.next().is_none().then_some((pid, started, n))
    }

    /// The owner a profile's name says: (pid, start time).
    pub(crate) fn profile_owner(name: &str) -> Option<(u32, u64)> {
        profile_parts(name).map(|(pid, started, _)| (pid, started))
    }

    /// The SID a restricted token's second access check is made against for
    /// the VM of profile `name` (its ACEs name it): Windows refuses an
    /// AppContainer SID there (ERROR_INVALID_PARAMETER), so it is one of its
    /// own, `S-1-9-1551-<pid>-<start high>-<start low>-<count>`, made from
    /// the name again by the sweep.
    pub(crate) fn restricted_sid_text(name: &str) -> Option<String> {
        let (pid, started, n) = profile_parts(name)?;
        Some(format!("S-1-9-1551-{pid}-{}-{}-{n}", started >> 32, started & 0xffff_ffff))
    }

    fn restricted_sid(name: &str) -> Result<Sid, String> {
        well_known(&restricted_sid_text(name).ok_or_else(|| format!("{name} is not a pill.vm profile"))?)
    }

    fn started(process: HANDLE) -> Option<u64> {
        let zero = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
        let (mut created, mut exited, mut kernel, mut user) = (zero, zero, zero, zero);
        // SAFETY: four FILETIMEs for a process handle the caller holds.
        if unsafe { GetProcessTimes(process, &mut created, &mut exited, &mut kernel, &mut user) } == 0 {
            return None;
        }
        Some((u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime))
    }

    /// The process that wrote a profile's name.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) enum Owner {
        Runs,
        Gone,
        /// Windows does not say: it may be the one, or another that has its
        /// pid since.
        Unknown,
    }

    /// What a process that runs, started at `started` where Windows says, is to
    /// a name that says it started `at`.
    pub(crate) fn owner_that_runs(started: Option<u64>, at: u64) -> Owner {
        match started {
            None => Owner::Unknown,
            Some(started) if started == at => Owner::Runs,
            Some(_) => Owner::Gone,
        }
    }

    fn owner(pid: u32, at: u64) -> Owner {
        // SAFETY: a query-only handle, closed below.
        let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if process.is_null() {
            // No process has that pid. Any other error (access denied) says
            // nothing of whose it is.
            // SAFETY: the calling thread's last error, read at once.
            return if unsafe { GetLastError() } == ERROR_INVALID_PARAMETER { Owner::Gone } else { Owner::Unknown };
        }
        let mut code = 0u32;
        // SAFETY: the handle just opened.
        let told = unsafe { GetExitCodeProcess(process, &mut code) } != 0;
        let found = match (told, code) {
            (false, _) => Owner::Unknown,
            // STILL_ACTIVE.
            (true, 259) => owner_that_runs(started(process), at),
            (true, _) => Owner::Gone,
        };
        // SAFETY: closing it.
        unsafe { CloseHandle(process) };
        found
    }

    fn ledger_dir() -> Result<PathBuf, String> {
        let dir = folders()?.local.join("pill-vm-krun").join("confine");
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        Ok(dir)
    }

    /// A SID from userenv (FreeSid) or advapi32's string parser (LocalFree).
    struct Sid {
        sid: PSID,
        local: bool,
    }

    impl Drop for Sid {
        fn drop(&mut self) {
            if !self.sid.is_null() {
                // SAFETY: freeing the SID as its maker says.
                unsafe {
                    if self.local {
                        LocalFree(self.sid);
                    } else {
                        FreeSid(self.sid);
                    }
                }
            }
        }
    }

    fn well_known(text: &str) -> Result<Sid, String> {
        let mut sid: PSID = std::ptr::null_mut();
        // SAFETY: a NUL-terminated string SID; LocalFree'd by Sid.
        if unsafe { ConvertStringSidToSidW(wide(OsStr::new(text)).as_ptr(), &mut sid) } == 0 {
            return Err(last_error(text));
        }
        Ok(Sid { sid, local: true })
    }

    /// A SID as text (`S-1-...`).
    fn sid_string(sid: PSID) -> Result<String, String> {
        let mut text: *mut u16 = std::ptr::null_mut();
        // SAFETY: a valid SID; the string made is NUL-terminated, and LocalFree'd
        // once read.
        unsafe {
            if ConvertSidToStringSidW(sid, &mut text) == 0 {
                return Err(last_error("ConvertSidToStringSidW"));
            }
            let len = (0..).take_while(|&i| *text.add(i) != 0).count();
            let said = String::from_utf16_lossy(std::slice::from_raw_parts(text, len));
            LocalFree(text.cast());
            Ok(said)
        }
    }

    fn derived_sid(name: &str) -> Result<Sid, String> {
        let mut sid: PSID = std::ptr::null_mut();
        // SAFETY: a NUL-terminated profile name; FreeSid'd by Sid.
        let hr = unsafe { DeriveAppContainerSidFromAppContainerName(wide(OsStr::new(name)).as_ptr(), &mut sid) };
        if hr < 0 {
            return Err(hresult("DeriveAppContainerSidFromAppContainerName", hr));
        }
        Ok(Sid { sid, local: false })
    }

    /// Deletes the profile `name`: an error only where it is still there.
    fn delete_profile(name: &str) -> Result<(), String> {
        // SAFETY: a NUL-terminated profile name.
        let hr = unsafe { DeleteAppContainerProfile(wide(OsStr::new(name)).as_ptr()) };
        if hr < 0 && monikers().iter().any(|there| there == name) { Err(hresult("DeleteAppContainerProfile", hr)) } else { Ok(()) }
    }

    /// One VM's AppContainer profile, its SID and its ledger.
    struct Profile {
        name: String,
        sid: Sid,
        ledger: PathBuf,
    }

    impl Profile {
        /// A new profile and its ledger, open for appending.
        fn create() -> Result<(Profile, File), String> {
            static COUNT: AtomicU32 = AtomicU32::new(0);
            // SAFETY: plain queries of this process.
            let (pid, at) = unsafe { (GetCurrentProcessId(), started(GetCurrentProcess()).unwrap_or(0)) };
            let name = profile_name(pid, at, COUNT.fetch_add(1, Ordering::Relaxed));
            let ledger = ledger_dir()?.join(format!("{name}.paths"));
            // The ledger first: a profile is never made without one.
            let file = File::create(&ledger).map_err(|e| format!("{}: {e}", ledger.display()))?;
            let w = wide(OsStr::new(&name));
            let mut sid: PSID = std::ptr::null_mut();
            // SAFETY: NUL-terminated names, no capabilities; FreeSid'd by Sid.
            let mut hr = unsafe { CreateAppContainerProfile(w.as_ptr(), w.as_ptr(), w.as_ptr(), std::ptr::null(), 0, &mut sid) };
            if hr == 0x8007_00b7_u32 as i32 {
                // ERROR_ALREADY_EXISTS: a stale one of this very name. Where it
                // stays, the next line says so.
                let _ = delete_profile(&name);
                // SAFETY: as above.
                hr = unsafe { CreateAppContainerProfile(w.as_ptr(), w.as_ptr(), w.as_ptr(), std::ptr::null(), 0, &mut sid) };
            }
            if hr < 0 {
                let _ = std::fs::remove_file(&ledger);
                return Err(hresult("CreateAppContainerProfile", hr));
            }
            Ok((Profile { name, sid: Sid { sid, local: false }, ledger }, file))
        }
    }

    // MARK: the ledger

    /// A path as one ledger line, losslessly: `u16:` and its UTF-16 code
    /// units in hex (a Windows path need not be valid UTF-16).
    pub(crate) fn ledger_line(path: &Path) -> String {
        let mut line = String::from("u16:");
        for unit in path.as_os_str().encode_wide() {
            line.push_str(&format!("{unit:04x}"));
        }
        line
    }

    /// The path a ledger line names (`ledger_line`'s, or an older plain one).
    pub(crate) fn ledger_path(line: &str) -> Option<PathBuf> {
        let Some(hex) = line.strip_prefix("u16:") else {
            return (!line.is_empty()).then(|| PathBuf::from(line));
        };
        if hex.is_empty() || hex.len() % 4 != 0 {
            return None;
        }
        let units: Option<Vec<u16>> = (0..hex.len()).step_by(4).map(|i| u16::from_str_radix(&hex[i..i + 4], 16).ok()).collect();
        Some(PathBuf::from(OsString::from_wide(&units?)))
    }

    /// The paths a ledger lists, and how many of its lines name none (it was
    /// damaged). A last line with no line end is no path either, but nothing is
    /// lost with it: each line is on the disk, whole, before what it names is
    /// changed. Nor is it read: cut short, it may name a folder above. What
    /// stands there and is no line cut short is damage: a ledger with no line
    /// end at all is empty, killed as its first line was written, or that.
    pub(crate) fn ledger_paths(text: &str) -> (Vec<PathBuf>, usize) {
        let (whole, tail) = text.rsplit_once('\n').unwrap_or(("", text));
        let mut damaged = usize::from(!a_line_cut_short(tail));
        let mut paths = Vec::new();
        for line in whole.lines().filter(|line| !line.is_empty()) {
            match ledger_path(line).filter(|path| path.is_absolute()) {
                Some(path) => paths.push(path),
                None => damaged += 1,
            }
        }
        (paths, damaged)
    }

    // MARK: locks

    /// The lock every DACL read-modify-write holds: VMs share the helper's
    /// binaries and usually the image, and a grant or revoke interleaved with
    /// another (or with a sweep) would write back a DACL without the other's
    /// change, for good where that one's ledger is gone already.
    ///
    /// An owner that died holding it may have left a folder's inherited ACEs
    /// only partly spread down its tree (SetNamedSecurityInfoW writes each
    /// object's DACL in one call, but a tree one object at a time); it is taken
    /// all the same, as the next write of that DACL spreads it again. A holder
    /// that gets no further for `wait`, or does not let go within
    /// `DACL_LOCK_MOST`, fails the change instead of blocking its caller (a
    /// VM's finish) for ever: what it leaves is the sweep's.
    fn dacl_lock(wait: Duration) -> Result<DaclLock, (u32, String)> {
        let mut patience = Patience::new(wait, DACL_LOCK_MOST, Instant::now(), said_beside_the_lock());
        let older = OlderLock::take(&mut patience)?;
        let file = FileLock::take("dacl.lock", "DACL change", &mut patience)?;
        Ok(DaclLock { _file: file, _older: older })
    }

    /// Looks whether who holds the DACLs' lock got further, and tells
    /// pill-node so, which waits for this one meanwhile. Returns when it
    /// looked, which is when to ask whether to wait on (`Patience::left`): by a
    /// later time, a pause of this process since would count against the holder.
    fn look(patience: &mut Patience) -> Instant {
        let said = said_beside_the_lock();
        // Read first: what that took is this process's time as well.
        let now = Instant::now();
        if patience.heard(now, said) {
            tell_progress();
        }
        now
    }

    /// Let go of in this order, the other way round than taken.
    struct DaclLock {
        _file: FileLock,
        _older: OlderLock,
    }

    /// The mutex that alone was the DACLs' lock before `dacl.lock`, of one
    /// logon session: a helper from before an update may still run beside this
    /// one, and holds no other. Taken first, always.
    struct OlderLock(HANDLE);

    impl OlderLock {
        fn take(patience: &mut Patience) -> Result<OlderLock, (u32, String)> {
            let name = wide(OsStr::new("Local\\pill-vm-krun-dacl"));
            // SAFETY: a named mutex, not owned at creation, closed by Drop.
            let mutex = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
            if mutex.is_null() {
                // SAFETY: the calling thread's last error, read at once.
                let code = unsafe { GetLastError() };
                return Err((code, os_error("the DACL mutex", code)));
            }
            let mut within = Duration::ZERO;
            let why = loop {
                // SAFETY: waiting (at most LOOK) on the mutex just opened; the
                // calling thread's last error, read at once.
                let (waited, code) = unsafe { (WaitForSingleObject(mutex, within.as_millis() as u32), GetLastError()) };
                match waited {
                    WAIT_OBJECT_0 | WAIT_ABANDONED => return Ok(OlderLock(mutex)),
                    WAIT_TIMEOUT => {}
                    _ => break (code, os_error("waiting for the DACL mutex", code)),
                }
                let now = look(patience);
                within = patience.left(now).min(LOOK);
                if within.is_zero() {
                    break (WAIT_TIMEOUT, patience.why(now, "DACL change"));
                }
            };
            // SAFETY: closing the handle opened above.
            unsafe { CloseHandle(mutex) };
            Err(why)
        }
    }

    impl Drop for OlderLock {
        fn drop(&mut self) {
            // SAFETY: the mutex this value owns, and this thread holds: a
            // HANDLE is not Send, nor is what holds one.
            unsafe {
                ReleaseMutex(self.0);
                CloseHandle(self.0);
            }
        }
    }

    /// How long a DACL change waits for another that gets no further.
    const DACL_LOCK_WAIT: Duration = Duration::from_secs(30);
    /// How long it waits for one, or one after another, that do: a folder of
    /// 100,000 files was measured to take 26 s. Less than pill-node gives a
    /// boot in all (`helper.rs`, `BOOT_MOST`), which so hears why.
    const DACL_LOCK_MOST: Duration = Duration::from_secs(480);
    /// How often one that waits looks whether the other got further.
    const LOOK: Duration = Duration::from_millis(500);

    /// A lock on a file beside the ledgers, held until dropped; Windows lets
    /// go of it for a process that dies. A file, not a `Local\` mutex: the
    /// ledgers and the profiles are the user's in every session (one an SSH
    /// logon started beside the console's), and so is this. A `Global\` one
    /// could be made first by anyone.
    ///
    /// Two are never held but the sweep's, then the DACLs'.
    struct FileLock {
        _held: File,
    }

    impl FileLock {
        /// How often one that is held is tried again.
        const STEP: Duration = Duration::from_millis(10);

        /// Takes the lock `name`, which one `what` at a time holds.
        fn take(name: &str, what: &str, patience: &mut Patience) -> Result<FileLock, (u32, String)> {
            let failed = |e: std::io::Error| (e.raw_os_error().unwrap_or(0) as u32, format!("the {what} lock: {e}"));
            let path = ledger_dir().map_err(|why| (0, why))?.join(name);
            let file = File::options().read(true).write(true).create(true).truncate(false).open(&path).map_err(failed)?;
            let mut looked = Instant::now();
            loop {
                match file.try_lock() {
                    Ok(()) => return Ok(FileLock { _held: file }),
                    Err(TryLockError::Error(e)) => return Err(failed(e)),
                    Err(TryLockError::WouldBlock) => {}
                }
                if looked.elapsed() >= LOOK || patience.left(Instant::now()).is_zero() {
                    looked = look(patience);
                    if patience.left(looked).is_zero() {
                        return Err((WAIT_TIMEOUT, patience.why(looked, what)));
                    }
                }
                std::thread::sleep(Self::STEP);
            }
        }
    }

    // MARK: getting further

    /// Beside `dacl.lock`: who last held it, and a count that changes as they
    /// get further. A file of its own: what is locked cannot be read.
    fn beside_the_lock() -> Option<PathBuf> {
        Some(ledger_dir().ok()?.join("dacl.progress"))
    }

    fn said_beside_the_lock() -> Option<String> {
        std::fs::read_to_string(beside_the_lock()?).ok()
    }

    /// How often this process said so.
    static SAID: AtomicU64 = AtomicU64::new(0);

    /// Says beside the lock that its holder got further. One that cannot be
    /// said leaves the others to wait as for one that hangs.
    fn say_beside_the_lock() {
        if let Some(path) = beside_the_lock() {
            let _ = std::fs::write(path, format!("{} {}", std::process::id(), SAID.fetch_add(1, Ordering::Relaxed)));
        }
    }

    /// Tells pill-node that what it waits for goes on (`helper.rs`, `boot`).
    /// Nothing where this process speaks no frames to one (`sweep`,
    /// `try-confined`); one that is gone ends nothing here: `supervise` finds
    /// that out, and takes back what was given.
    fn tell_progress() {
        if let Some(out) = crate::OUT.get() {
            let mut out = out.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let _ = out.write_all(&crate::windows::frame_of(&serde_json::json!({ "event": "progress" }))).and_then(|()| out.flush());
        }
    }

    /// How many file operations but reads and writes this process has made
    /// (opening one and setting its DACL are such).
    fn file_operations() -> Option<u64> {
        // SAFETY: plain integers, for which zero is a value.
        let mut counters: IO_COUNTERS = unsafe { std::mem::zeroed() };
        // SAFETY: a structure of its type, for this process.
        (unsafe { GetProcessIoCounters(GetCurrentProcess(), &mut counters) } != 0).then_some(counters.OtherOperationCount)
    }

    /// How often a DACL change that goes on says so.
    const BEAT: Duration = Duration::from_secs(1);

    /// Says that a DACL change gets further, for as long as it does, to those
    /// that wait for the lock and to pill-node, until dropped. Windows spreads
    /// a folder's ACE file by file in one call that says nothing meanwhile, so
    /// it is told by the file operations this process makes: one that hangs in
    /// that call makes none, and is waited for no longer than before.
    ///
    /// Only for who holds the lock, while nothing else here does file work.
    struct Beats {
        stop: Option<mpsc::Sender<()>>,
        thread: Option<std::thread::JoinHandle<()>>,
    }

    impl Beats {
        fn start(every: Duration) -> Beats {
            // Another holds the lock now: that is further too.
            say_beside_the_lock();
            let (stop, stopped) = mpsc::channel::<()>();
            let beat = move || {
                let mut last = file_operations();
                while stopped.recv_timeout(every) == Err(mpsc::RecvTimeoutError::Timeout) {
                    if let (Some(last), Some(now)) = (last, file_operations())
                        && now != last
                    {
                        say_beside_the_lock();
                        tell_progress();
                    }
                    // Read again: what saying so took is not counted.
                    last = file_operations();
                }
            };
            Beats { stop: Some(stop), thread: std::thread::Builder::new().name("beats".into()).spawn(beat).ok() }
        }
    }

    impl Drop for Beats {
        fn drop(&mut self) {
            drop(self.stop.take());
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }

    // MARK: where a path leads

    /// `path`, opened as what is there now and held there: while it is held,
    /// neither it nor a folder above it can be moved or replaced, so what is
    /// done by its name is done to it (`FILE_READ_DATA` is asked for because
    /// Windows holds an opener to its share mode only with a right to data).
    ///
    /// Refused where it leads elsewhere than its name says: it is a link (a
    /// symlink or a junction, `is_link`), or a folder above it has become one. A
    /// share is the VM's to write, and a sweep comes long after: with a link in
    /// its place the change would be made to wherever that leads, and all
    /// that is in it.
    fn hold(path: &Path) -> Result<File, (u32, String)> {
        let failed = |e: std::io::Error| {
            let code = e.raw_os_error().unwrap_or(0) as u32;
            (code, os_error(&format!("opening {}", path.display()), code))
        };
        let until = Instant::now() + HOLD_WAIT;
        let file = loop {
            let opened = File::options().access_mode(READ_CONTROL | FILE_READ_ATTRIBUTES | FILE_READ_DATA).share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE).custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT).open(path);
            match opened {
                Ok(file) => break file,
                // Being renamed or deleted by another, most often for a moment.
                Err(e) if e.raw_os_error() == Some(ERROR_SHARING_VIOLATION as i32) && Instant::now() < until => std::thread::sleep(Duration::from_millis(20)),
                Err(e) => return Err(failed(e)),
            }
        };
        let mut info = FILE_ATTRIBUTE_TAG_INFO { FileAttributes: 0, ReparseTag: 0 };
        // SAFETY: the handle just opened and a structure of the size given.
        if unsafe { GetFileInformationByHandleEx(file.as_raw_handle() as HANDLE, FileAttributeTagInfo, (&raw mut info).cast(), std::mem::size_of_val(&info) as u32) } == 0 {
            return Err(failed(std::io::Error::last_os_error()));
        }
        if info.FileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 && is_link(info.ReparseTag) {
            return Err((ERROR_ACCESS_DENIED, format!("{} is a link now: its access is left as it is", path.display())));
        }
        let leads = leads_to(&file).map_err(failed)?;
        if !super::plain(&leads).as_os_str().eq_ignore_ascii_case(super::plain(path)) {
            return Err((ERROR_ACCESS_DENIED, format!("{} leads elsewhere now, to {}: its access is left as it is", path.display(), leads.display())));
        }
        Ok(file)
    }

    /// How long what another is renaming or deleting is waited for.
    const HOLD_WAIT: Duration = Duration::from_secs(2);

    /// Whether a reparse point of `tag` stands for another name (Windows'
    /// `IsReparseTagNameSurrogate`): symlinks and junctions do. An AF_UNIX
    /// socket is itself, and so is a folder OneDrive keeps, which may be shared.
    pub(crate) fn is_link(tag: u32) -> bool {
        tag & 0x2000_0000 != 0
    }

    /// The path the system gives an open file, as `canonicalize` says it.
    fn leads_to(file: &File) -> std::io::Result<PathBuf> {
        let mut path = vec![0u16; 512];
        loop {
            // SAFETY: a buffer of the length given, for an open handle.
            let len = unsafe { GetFinalPathNameByHandleW(file.as_raw_handle() as HANDLE, path.as_mut_ptr(), path.len() as u32, 0) } as usize;
            if len == 0 {
                return Err(std::io::Error::last_os_error());
            }
            if len < path.len() {
                return Ok(PathBuf::from(OsString::from_wide(&path[..len])));
            }
            path.resize(len + 1, 0);
        }
    }

    // MARK: DACLs

    const READ: u32 = FILE_GENERIC_READ;
    const READ_EXECUTE: u32 = FILE_GENERIC_READ | FILE_GENERIC_EXECUTE;
    const READ_WRITE: u32 = FILE_GENERIC_READ | FILE_GENERIC_WRITE;
    /// A folder the VM writes: everything in it but WRITE_DAC and WRITE_OWNER.
    const FOLDER_WRITE: u32 = FILE_GENERIC_READ | FILE_GENERIC_WRITE | FILE_GENERIC_EXECUTE | DELETE | FILE_DELETE_CHILD;
    const INHERITED: u32 = OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE;

    /// `set_aces` for one, waiting as a VM's own does.
    #[cfg(test)]
    fn set_ace(path: &Path, sid: PSID, grant: bool, access: u32, inheritance: u32) -> Result<(), (u32, String)> {
        set_aces(path, &[sid], grant, access, inheritance, DACL_LOCK_WAIT)
    }

    /// Grants `access` to each of `sids` on `path` (`GRANT_ACCESS`), or takes
    /// every ACE of theirs away (`REVOKE_ACCESS`), leaving all others and the
    /// DACL's protection as they were, in one write: a folder's inheritable
    /// ACE reaches what is in it (SetNamedSecurityInfoW propagates it), and
    /// leaves it again, which takes as long as there is much in it. Another
    /// change that gets no further is waited for as long as `wait`. To what is
    /// at `path` and nowhere a link there leads (`hold`), so `path` is one the
    /// system gave (`canonicalize`d).
    ///
    /// By name, with the file held in place: SetNamedSecurityInfoW is what was
    /// measured to take an ACE from all that is in a folder again after a
    /// write cut short, which the sweep relies on.
    fn set_aces(path: &Path, sids: &[PSID], grant: bool, access: u32, inheritance: u32, wait: Duration) -> Result<(), (u32, String)> {
        set_aces_locked(&dacl_lock(wait)?, path, sids, grant, access, inheritance)
    }

    /// `set_aces`, for who holds the DACLs' lock.
    fn set_aces_locked(_locked: &DaclLock, path: &Path, sids: &[PSID], grant: bool, access: u32, inheritance: u32) -> Result<(), (u32, String)> {
        // Dropped before the lock is.
        let _beats = Beats::start(BEAT);
        let _there = hold(path)?;
        let w = wide(path.as_os_str());
        let mut dacl: *mut ACL = std::ptr::null_mut();
        let mut descriptor: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
        // SAFETY: a NUL-terminated path; the descriptor is LocalFree'd below
        // and `dacl` points into it.
        let rc = unsafe { GetNamedSecurityInfoW(w.as_ptr(), SE_FILE_OBJECT, DACL_SECURITY_INFORMATION, std::ptr::null_mut(), std::ptr::null_mut(), &mut dacl, std::ptr::null_mut(), &mut descriptor) };
        if rc != 0 {
            return Err((rc, os_error(&format!("the DACL of {}", path.display()), rc)));
        }
        let mut control = 0u16;
        let mut revision = 0u32;
        // SAFETY: the descriptor just read.
        unsafe { GetSecurityDescriptorControl(descriptor, &mut control, &mut revision) };
        if dacl.is_null() {
            // A NULL DACL lets everyone in; one made here would shut all out.
            // SAFETY: freeing the descriptor.
            unsafe { LocalFree(descriptor) };
            return Ok(());
        }
        let entries: Vec<EXPLICIT_ACCESS_W> = sids
            .iter()
            .map(|sid| EXPLICIT_ACCESS_W {
                grfAccessPermissions: access,
                grfAccessMode: if grant { GRANT_ACCESS } else { REVOKE_ACCESS },
                grfInheritance: inheritance,
                Trustee: TRUSTEE_W { pMultipleTrustee: std::ptr::null_mut(), MultipleTrusteeOperation: NO_MULTIPLE_TRUSTEE, TrusteeForm: TRUSTEE_IS_SID, TrusteeType: TRUSTEE_IS_UNKNOWN, ptstrName: sid.cast() },
            })
            .collect();
        let mut new: *mut ACL = std::ptr::null_mut();
        // SAFETY: the entries merged into the DACL read above; `new` is LocalFree'd.
        let rc = unsafe { SetEntriesInAclW(entries.len() as u32, entries.as_ptr(), dacl, &mut new) };
        // SAFETY: freeing the descriptor (and the DACL in it), no longer read.
        unsafe { LocalFree(descriptor) };
        if rc != 0 {
            return Err((rc, os_error(&format!("a new DACL for {}", path.display()), rc)));
        }
        let protection = if control & SE_DACL_PROTECTED != 0 { PROTECTED_DACL_SECURITY_INFORMATION } else { UNPROTECTED_DACL_SECURITY_INFORMATION };
        // SAFETY: the path and the DACL just made, freed after.
        let rc = unsafe { SetNamedSecurityInfoW(w.as_ptr(), SE_FILE_OBJECT, DACL_SECURITY_INFORMATION | protection, std::ptr::null_mut(), std::ptr::null_mut(), new, std::ptr::null()) };
        // SAFETY: freeing the DACL SetEntriesInAclW made.
        unsafe { LocalFree(new.cast()) };
        if rc != 0 {
            return Err((rc, os_error(&format!("setting the DACL of {}", path.display()), rc)));
        }
        Ok(())
    }

    /// The paths whose DACL names the VM's SID, each written to the ledger
    /// before it is changed.
    struct Grants {
        ledger: File,
        done: Vec<PathBuf>,
        /// How long each waits for another change that gets no further:
        /// `DACL_LOCK_WAIT`, until one waited in vain. What is to be undone
        /// then is not waited for again: pill-node would give up on the
        /// answer before it heard why, and what is left is the sweep's.
        wait: Duration,
    }

    impl Grants {
        /// Writes `path` to the ledger, then grants. It counts as granted from
        /// when the DACLs' lock is had: a grant that fails partway down a tree
        /// may have changed some DACLs, and a revoke of none is harmless. One
        /// that never had the lock changed nothing: with nothing to undo for
        /// it, the ledger of a VM that got no further is not left to the sweep.
        fn grant(&mut self, sid: PSID, path: &Path, access: u32, inheritance: u32) -> Result<(), String> {
            writeln!(self.ledger, "{}", ledger_line(path)).and_then(|()| self.ledger.sync_data()).map_err(|e| format!("the confinement ledger: {e}"))?;
            let locked = dacl_lock(self.wait).map_err(|(code, why)| {
                if code == WAIT_TIMEOUT {
                    self.wait = Duration::ZERO;
                }
                why
            })?;
            self.done.push(path.to_owned());
            set_aces_locked(&locked, path, &[sid], true, access, inheritance).map_err(|(_, why)| why)
        }

        /// Takes every ACE of `sid` away again. A path gone since holds
        /// none: not an error. Once the lock is not to be had the rest is left
        /// too, rather than waited for path by path.
        fn revoke(&mut self, sid: PSID) -> Vec<String> {
            let mut errors = Vec::new();
            for path in self.done.drain(..).rev() {
                match set_aces(&path, &[sid], false, 0, NO_INHERITANCE, self.wait) {
                    Ok(()) | Err((ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND, _)) => {}
                    Err((code, why)) => {
                        errors.push(why);
                        if code == WAIT_TIMEOUT {
                            break;
                        }
                    }
                }
            }
            errors
        }
    }

    // MARK: the worker

    /// PROCESS_CREATION_MITIGATION_POLICY_*_ALWAYS_ON (winbase.h): no
    /// extension point DLLs (AppInit, shims, IMEs), no image from a remote
    /// share, none with a low mandatory label.
    const MITIGATIONS: u64 = (1 << 32) | (1 << 52) | (1 << 56);
    /// PROCESS_CREATION_CHILD_PROCESS_RESTRICTED (winbase.h).
    const CHILD_PROCESS_RESTRICTED: u32 = 0x01;

    /// A VMM worker, confined, and what it was given.
    pub struct Confined {
        process: HANDLE,
        job: HANDLE,
        profile: Option<Profile>,
        /// The SID the ACEs name in `Mode::Restricted` (else the profile's).
        restricted: Option<Sid>,
        grants: Grants,
        stdin: Option<File>,
        stdout: Option<File>,
        ended: bool,
    }

    // SAFETY: the handles are kernel objects any thread may use.
    unsafe impl Send for Confined {}

    impl Confined {
        /// Where the worker's standard input comes from.
        pub fn take_stdin(&mut self) -> Option<File> {
            self.stdin.take()
        }

        /// Where the worker's standard output goes.
        pub fn take_stdout(&mut self) -> Option<File> {
            self.stdout.take()
        }

        /// The SID its ACEs name, as text: what `try-confined` says, for the
        /// test to tell this VM's ACEs from another's. None once ended.
        pub fn ace_sid(&self) -> Option<String> {
            let profile = self.profile.as_ref()?;
            sid_string(self.restricted.as_ref().unwrap_or(&profile.sid).sid).ok()
        }

        /// Waits for the worker to end: its exit code.
        pub fn wait(&self) -> u32 {
            let mut code = 1u32;
            // SAFETY: the worker's own process handle.
            unsafe {
                WaitForSingleObject(self.process, INFINITE);
                GetExitCodeProcess(self.process, &mut code);
            }
            code
        }

        /// The worker's exit code, if it ends within `ms` milliseconds.
        pub fn wait_for(&self, ms: u32) -> Option<u32> {
            if self.process.is_null() {
                return None;
            }
            let mut code = 1u32;
            // SAFETY: the worker's own process handle.
            unsafe {
                if WaitForSingleObject(self.process, ms) != WAIT_OBJECT_0 {
                    return None;
                }
                GetExitCodeProcess(self.process, &mut code);
            }
            Some(code)
        }

        /// Ends the worker, if it runs: the VM is over, whatever is still to
        /// be taken back. Whether it has ended.
        pub fn end_process(&mut self) -> bool {
            let mut over = true;
            self.stdin = None;
            self.stdout = None;
            // SAFETY: the job and process this value owns (when spawn got
            // that far), closed once.
            unsafe {
                if !self.job.is_null() {
                    TerminateJobObject(self.job, 1);
                }
                if !self.process.is_null() {
                    over = WaitForSingleObject(self.process, 5000) == WAIT_OBJECT_0;
                    CloseHandle(self.process);
                }
                if !self.job.is_null() {
                    CloseHandle(self.job);
                }
            }
            self.process = std::ptr::null_mut();
            self.job = std::ptr::null_mut();
            over
        }

        /// Ends the worker (if it runs), takes its ACEs away and deletes its
        /// profile. What could not be undone is returned (and left in the
        /// ledger for `sweep_orphans`). A folder's ACE leaves each file in it
        /// one by one: on a large repository this takes a while.
        pub fn end(&mut self) -> Vec<String> {
            if self.ended {
                return Vec::new();
            }
            self.ended = true;
            self.end_process();
            let Some(profile) = self.profile.take() else { return Vec::new() };
            let mut errors = self.grants.revoke(self.restricted.as_ref().map_or(profile.sid.sid, |sid| sid.sid));
            errors.extend(delete_profile(&profile.name).err());
            if errors.is_empty() {
                let _ = std::fs::remove_file(&profile.ledger);
            }
            errors
        }
    }

    impl Drop for Confined {
        fn drop(&mut self) {
            for why in self.end() {
                eprintln!("pill-vm-krun: confinement cleanup: {why}");
            }
        }
    }

    /// The worker's job: ends with the last handle to it, holds one process
    /// at most, takes no UI.
    fn worker_job() -> Result<HANDLE, String> {
        // SAFETY: an unnamed job with default security.
        let job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if job.is_null() {
            return Err(last_error("CreateJobObject"));
        }
        // SAFETY: zeroed limit structures are valid; the flags are set below.
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_ACTIVE_PROCESS | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION;
        limits.BasicLimitInformation.ActiveProcessLimit = 1;
        let ui = JOBOBJECT_BASIC_UI_RESTRICTIONS {
            UIRestrictionsClass: JOB_OBJECT_UILIMIT_DESKTOP
                | JOB_OBJECT_UILIMIT_DISPLAYSETTINGS
                | JOB_OBJECT_UILIMIT_EXITWINDOWS
                | JOB_OBJECT_UILIMIT_GLOBALATOMS
                | JOB_OBJECT_UILIMIT_HANDLES
                | JOB_OBJECT_UILIMIT_READCLIPBOARD
                | JOB_OBJECT_UILIMIT_SYSTEMPARAMETERS
                | JOB_OBJECT_UILIMIT_WRITECLIPBOARD,
        };
        // SAFETY: the job just made and structures of the sizes given.
        let ok = unsafe {
            SetInformationJobObject(job, JobObjectExtendedLimitInformation, (&raw const limits).cast(), std::mem::size_of_val(&limits) as u32) != 0
                && SetInformationJobObject(job, JobObjectBasicUIRestrictions, (&raw const ui).cast(), std::mem::size_of_val(&ui) as u32) != 0
        };
        if !ok {
            let why = last_error("SetInformationJobObject");
            // SAFETY: the job made above.
            unsafe { CloseHandle(job) };
            return Err(why);
        }
        Ok(job)
    }

    /// An anonymous pipe: (read, write), neither inheritable.
    fn pipe() -> Result<(HANDLE, HANDLE), String> {
        let (mut read, mut write) = (std::ptr::null_mut(), std::ptr::null_mut());
        // SAFETY: two handle slots.
        if unsafe { CreatePipe(&mut read, &mut write, std::ptr::null(), 0) } == 0 {
            return Err(last_error("CreatePipe"));
        }
        Ok((read, write))
    }

    fn inheritable(handle: HANDLE) -> Result<(), String> {
        // SAFETY: a handle this process owns.
        if unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) } == 0 {
            return Err(last_error("SetHandleInformation"));
        }
        Ok(())
    }

    /// The worker's stderr: a duplicate of this process's, or NUL.
    fn error_handle() -> Result<HANDLE, String> {
        // SAFETY: this process's own standard handle, duplicated.
        unsafe {
            let ours = GetStdHandle(STD_ERROR_HANDLE);
            let mut copy: HANDLE = std::ptr::null_mut();
            if !ours.is_null() && ours != INVALID_HANDLE_VALUE && DuplicateHandle(GetCurrentProcess(), ours, GetCurrentProcess(), &mut copy, 0, 0, DUPLICATE_SAME_ACCESS) != 0 {
                return Ok(copy);
            }
        }
        use std::os::windows::io::IntoRawHandle;
        Ok(std::fs::OpenOptions::new().write(true).open("NUL").map_err(|e| format!("NUL: {e}"))?.into_raw_handle().cast())
    }

    /// The variables the worker keeps: SystemRoot and WINDIR (Winsock and the
    /// loader need them), USERPROFILE and LOCALAPPDATA (CreateProcessW refuses
    /// an AppContainer process without them, ERROR_ENVVAR_NOT_FOUND; Windows
    /// points LOCALAPPDATA and TEMP at the profile's own AC folder).
    pub(crate) const WORKER_ENV: [&str; 4] = ["SystemRoot", "WINDIR", "USERPROFILE", "LOCALAPPDATA"];

    /// The environment block: WORKER_ENV with `extra`, sorted as Windows
    /// keeps them. The values come from Windows (`folders`), not from this
    /// process's own environment, which pill-node leaves empty.
    pub(crate) fn environment(extra: &[(&str, &OsStr)]) -> Result<Vec<u16>, String> {
        let folders = folders()?;
        let values = [&folders.windows, &folders.windows, &folders.profile, &folders.local];
        let mut vars: Vec<(String, OsString)> = WORKER_ENV.iter().zip(values).map(|(name, value)| ((*name).to_owned(), value.clone().into_os_string())).collect();
        vars.extend(extra.iter().map(|(name, value)| ((*name).to_owned(), (*value).to_owned())));
        vars.sort_by_key(|(name, _)| name.to_uppercase());
        let mut block = Vec::new();
        for (name, value) in vars {
            block.extend(OsStr::new(&format!("{name}=")).encode_wide());
            block.extend(value.encode_wide());
            block.push(0);
        }
        block.push(0);
        Ok(block)
    }

    /// `"<program>" args...`; the arguments are fixed words of this helper's.
    pub(crate) fn command_line(program: &Path, args: &[&str]) -> Vec<u16> {
        let mut line = OsString::from("\"");
        line.push(program.as_os_str());
        line.push("\"");
        for arg in args {
            assert!(!arg.is_empty() && !arg.contains([' ', '"', '\t']), "a plain argument");
            line.push(" ");
            line.push(arg);
        }
        wide(&line)
    }

    /// A restricted version of this process's token: every privilege but
    /// SeChangeNotifyPrivilege dropped, and a second access check against
    /// the VM's SID, Everyone and RESTRICTED alone.
    fn restricted_token(sid: PSID) -> Result<HANDLE, String> {
        let everyone = well_known("S-1-1-0")?;
        let restricted = well_known("S-1-5-12")?;
        let mut ours: HANDLE = std::ptr::null_mut();
        // SAFETY: this process's token, closed below.
        if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_DUPLICATE | TOKEN_ASSIGN_PRIMARY | TOKEN_QUERY | TOKEN_ADJUST_DEFAULT | TOKEN_ADJUST_SESSIONID, &mut ours) } == 0 {
            return Err(last_error("OpenProcessToken"));
        }
        let restricting = [SID_AND_ATTRIBUTES { Sid: sid, Attributes: 0 }, SID_AND_ATTRIBUTES { Sid: everyone.sid, Attributes: 0 }, SID_AND_ATTRIBUTES { Sid: restricted.sid, Attributes: 0 }];
        let mut token: HANDLE = std::ptr::null_mut();
        // SAFETY: the token above and SIDs that outlive the call.
        let ok = unsafe { CreateRestrictedToken(ours, DISABLE_MAX_PRIVILEGE, 0, std::ptr::null(), 0, std::ptr::null(), restricting.len() as u32, restricting.as_ptr(), &mut token) } != 0;
        let why = last_error("CreateRestrictedToken");
        // SAFETY: closing this process's token handle.
        unsafe { CloseHandle(ours) };
        if !ok {
            return Err(why);
        }
        Ok(token)
    }

    /// Whether the VMM's worker is a less-privileged AppContainer (LPAC:
    /// `ALL APPLICATION PACKAGES` grants it nothing; only what names its own
    /// SID or its capability). Not: measured live on Windows 11 26H2 b26300
    /// (Phase 5C-Final), Winsock does not start in an LPAC worker
    /// (`WSAStartup` 10107, WSASYSCALLFAILURE), and the VMM needs it (libkrun's
    /// event manager, the AF_UNIX sockets): every boot failed "cannot create
    /// the event manager". The plain worker holds against Phase 3A's bypass
    /// vectors but `\\.\pipe\epmapper` (the accepted residual).
    /// `try-confined` can still ask for either.
    pub const WORKER_LPAC: bool = false;

    struct AttributeList(Vec<u64>);

    impl Drop for AttributeList {
        fn drop(&mut self) {
            // SAFETY: the list initialized in `spawn`.
            unsafe { DeleteProcThreadAttributeList(self.0.as_mut_ptr().cast()) };
        }
    }

    /// Makes the confined worker: `pill-vm-krun <args>` (this program), able
    /// to reach what `reach` names and nothing else. Its stdin and stdout are
    /// pipes (`take_stdin`, `take_stdout`); its stderr is this process's.
    ///
    /// With no console at all (`DETACHED_PROCESS`): a console would be made
    /// by conhost.exe, a child the worker may not have (0xC0000142). `lpac`
    /// opts an AppContainer worker out of `ALL APPLICATION PACKAGES`.
    pub fn spawn(reach: &Reach, args: &[&str], mode: Mode, lpac: bool) -> Result<Confined, String> {
        let reach = reach.resolved()?;
        let program = std::env::current_exe().map_err(|e| format!("where pill-vm-krun.exe is: {e}"))?;
        // The worker's one capability, and whether this Windows still grants
        // it the hypervisor (else nothing is made: fail closed).
        let capability = match mode {
            Mode::AppContainer => {
                whp_allowance()?;
                Some(capability_sid(HYPERVISOR_CAPABILITY)?)
            }
            Mode::Restricted => None,
        };
        let (profile, ledger) = Profile::create()?;
        let name = profile.name.clone();
        let profile_sid = profile.sid.sid;
        // Owned at once: from here on, `confined`'s drop undoes whatever was
        // done (the profile included) however `spawn` ends.
        let mut confined = Confined { process: std::ptr::null_mut(), job: std::ptr::null_mut(), profile: Some(profile), restricted: None, grants: Grants { ledger, done: Vec::new(), wait: DACL_LOCK_WAIT }, stdin: None, stdout: None, ended: false };
        if mode == Mode::Restricted {
            confined.restricted = Some(restricted_sid(&name)?);
        }
        // The SID the ACEs name: the AppContainer's, or the restricted token's own.
        let sid = confined.restricted.as_ref().map_or(profile_sid, |sid| sid.sid);
        let grants = &mut confined.grants;
        // Every path as the system names it (`set_aces`): `resolved` did the
        // rest; these may be reached through a link of the person's own.
        let real = |path: &Path| std::fs::canonicalize(path).map_err(|e| format!("{}: {e}", path.display()));
        // The helper's own binaries, what loading them needs: read and run.
        grants.grant(sid, &real(&program)?, READ_EXECUTE, NO_INHERITANCE)?;
        for name in ["krun.dll", "libkrunfw.dll"] {
            let path = program.with_file_name(name);
            if path.is_file() {
                grants.grant(sid, &real(&path)?, READ_EXECUTE, NO_INHERITANCE)?;
            }
        }
        // No path resolves through a socket: its folder's does.
        let sockets = reach.sockets.iter().map(|socket| match (socket.parent(), socket.file_name()) {
            (Some(folder), Some(name)) => Ok(real(folder)?.join(name)),
            _ => Err(format!("{} is no socket's path", socket.display())),
        });
        let sockets = sockets.collect::<Result<Vec<PathBuf>, String>>()?;
        for path in &reach.read_files {
            grants.grant(sid, path, READ, NO_INHERITANCE)?;
        }
        for path in &reach.read_dirs {
            grants.grant(sid, path, READ_EXECUTE, INHERITED)?;
        }
        for path in reach.write_files.iter().chain(&sockets) {
            grants.grant(sid, path, READ_WRITE, NO_INHERITANCE)?;
        }
        for path in &reach.write_dirs {
            grants.grant(sid, path, FOLDER_WRITE, INHERITED)?;
        }
        confined.job = worker_job()?;
        let (in_read, in_write) = pipe()?;
        let (out_read, out_write) = pipe()?;
        // SAFETY: each handle made above, owned by one File (closed with it).
        unsafe {
            confined.stdin = Some(File::from_raw_handle(in_write.cast()));
            confined.stdout = Some(File::from_raw_handle(out_read.cast()));
        }
        let error = error_handle()?;
        // The worker's ends, closed here once it has them.
        let ends = [in_read, out_write, error];
        let made = (|| {
            for handle in ends {
                inheritable(handle)?;
            }
            make_process(&program, args, mode, lpac, sid, capability.as_ref().map(|c| c.sid), confined.job, ends)
        })();
        for handle in ends {
            // SAFETY: this process's copies of the worker's ends.
            unsafe { CloseHandle(handle) };
        }
        confined.process = made?;
        Ok(confined)
    }

    /// `capability`: the AppContainer's one capability SID (none for a
    /// restricted token).
    #[allow(clippy::too_many_arguments)]
    fn make_process(program: &Path, args: &[&str], mode: Mode, lpac: bool, sid: PSID, capability: Option<PSID>, job: HANDLE, handles: [HANDLE; 3]) -> Result<HANDLE, String> {
        let lpac = lpac && mode == Mode::AppContainer;
        let count = if mode == Mode::AppContainer { 5 } else { 4 } + u32::from(lpac);
        let mut size = 0usize;
        // SAFETY: the size query (it fails with ERROR_INSUFFICIENT_BUFFER).
        unsafe { InitializeProcThreadAttributeList(std::ptr::null_mut(), count, 0, &mut size) };
        let mut list = vec![0u64; size.div_ceil(8)];
        // SAFETY: a buffer of the size asked for.
        if unsafe { InitializeProcThreadAttributeList(list.as_mut_ptr().cast(), count, 0, &mut size) } == 0 {
            return Err(last_error("InitializeProcThreadAttributeList"));
        }
        let mut list = AttributeList(list);
        // SE_GROUP_ENABLED: the capability counts in the worker's access checks.
        let mut granted: Vec<SID_AND_ATTRIBUTES> = capability.into_iter().map(|sid| SID_AND_ATTRIBUTES { Sid: sid, Attributes: 0x4 }).collect();
        let mut capabilities = SECURITY_CAPABILITIES {
            AppContainerSid: sid,
            Capabilities: if granted.is_empty() { std::ptr::null_mut() } else { granted.as_mut_ptr() },
            CapabilityCount: granted.len() as u32,
            Reserved: 0,
        };
        let jobs = [job];
        // PROCESS_CREATION_ALL_APPLICATION_PACKAGES_OPT_OUT.
        let opt_out: u32 = 1;
        let child = CHILD_PROCESS_RESTRICTED;
        let mitigations = MITIGATIONS;
        let attribute = |list: &mut AttributeList, which: u32, value: *const c_void, len: usize, what: &str| -> Result<(), String> {
            // SAFETY: the list above; each value outlives CreateProcess below.
            if unsafe { UpdateProcThreadAttribute(list.0.as_mut_ptr().cast(), 0, which as usize, value, len, std::ptr::null_mut(), std::ptr::null()) } == 0 {
                return Err(last_error(what));
            }
            Ok(())
        };
        if mode == Mode::AppContainer {
            attribute(&mut list, PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, (&raw mut capabilities).cast(), std::mem::size_of_val(&capabilities), "the AppContainer")?;
        }
        if lpac {
            attribute(&mut list, PROC_THREAD_ATTRIBUTE_ALL_APPLICATION_PACKAGES_POLICY, (&raw const opt_out).cast(), std::mem::size_of_val(&opt_out), "the LPAC policy")?;
        }
        attribute(&mut list, PROC_THREAD_ATTRIBUTE_JOB_LIST, jobs.as_ptr().cast(), std::mem::size_of_val(&jobs), "the job")?;
        attribute(&mut list, PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY, (&raw const child).cast(), std::mem::size_of_val(&child), "the child process policy")?;
        attribute(&mut list, PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY, (&raw const mitigations).cast(), std::mem::size_of_val(&mitigations), "the mitigation policy")?;
        attribute(&mut list, PROC_THREAD_ATTRIBUTE_HANDLE_LIST, handles.as_ptr().cast(), std::mem::size_of_val(&handles), "the handle list")?;
        // SAFETY: a zeroed STARTUPINFOEXW is valid; its fields are set below.
        let mut startup: STARTUPINFOEXW = unsafe { std::mem::zeroed() };
        startup.StartupInfo.cb = std::mem::size_of::<STARTUPINFOEXW>() as u32;
        startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        startup.StartupInfo.hStdInput = handles[0];
        startup.StartupInfo.hStdOutput = handles[1];
        startup.StartupInfo.hStdError = handles[2];
        startup.lpAttributeList = list.0.as_mut_ptr().cast();
        let flags = EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT | DETACHED_PROCESS;
        let environment = environment(&[])?;
        let program_w = wide(program.as_os_str());
        let mut line = command_line(program, args);
        // A folder every AppContainer may read: System32.
        let system = folders()?.windows.join("System32");
        let folder = wide(system.as_os_str());
        // SAFETY: a zeroed PROCESS_INFORMATION is valid.
        let mut info: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: every buffer and the attribute list outlive the call.
        let ok = unsafe {
            match mode {
                Mode::AppContainer => CreateProcessW(program_w.as_ptr(), line.as_mut_ptr(), std::ptr::null(), std::ptr::null(), 1, flags, environment.as_ptr().cast(), folder.as_ptr(), &startup.StartupInfo, &mut info),
                Mode::Restricted => {
                    let token = restricted_token(sid)?;
                    let ok = CreateProcessAsUserW(token, program_w.as_ptr(), line.as_mut_ptr(), std::ptr::null(), std::ptr::null(), 1, flags, environment.as_ptr().cast(), folder.as_ptr(), &startup.StartupInfo, &mut info);
                    let err = GetLastError();
                    CloseHandle(token);
                    windows_sys::Win32::Foundation::SetLastError(err);
                    ok
                }
            }
        };
        if ok == 0 {
            return Err(last_error(&format!("starting the confined VMM ({})", mode.name())));
        }
        // SAFETY: the thread handle is not needed.
        unsafe { CloseHandle(info.hThread) };
        Ok(info.hProcess)
    }

    /// How this process is confined: the worker checks before it touches
    /// anything (it must have been made by `spawn`).
    pub fn check_confined() -> Result<Mode, String> {
        // GetCurrentProcessToken() of the Windows SDK's headers, which
        // windows-sys does not have: it stands for this process's token, to
        // query alone, and is not closed. Nothing is opened, as
        // OpenProcessToken would: the DACL of a restricted token names none of
        // the SIDs that restrict it, so its own process may not open it.
        let token = -4isize as HANDLE;
        // One that cannot be told is no confinement: the worker ends.
        let query = |class| {
            let mut value = 0u32;
            let mut len = 0u32;
            // SAFETY: a 4-byte answer, of this process's own token.
            let ok = unsafe { GetTokenInformation(token, class, (&raw mut value).cast(), 4, &mut len) } != 0;
            if ok { Ok(value != 0) } else { Err(last_error("GetTokenInformation")) }
        };
        let mode = if query(TokenIsAppContainer)? {
            Some(Mode::AppContainer)
        } else if query(TokenIsRestricted)? {
            Some(Mode::Restricted)
        } else {
            None
        };
        mode.ok_or_else(|| "this process is neither in an AppContainer nor restricted: the VMM runs only as `serve` makes it".into())
    }

    // MARK: orphans

    const MAPPINGS: &str = r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppContainer\Mappings";

    /// The monikers (profile names) of this user's AppContainer profiles.
    fn monikers() -> Vec<String> {
        let mut key: HKEY = std::ptr::null_mut();
        // SAFETY: opening a key of this user's, closed below.
        if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, wide(OsStr::new(MAPPINGS)).as_ptr(), 0, KEY_READ, &mut key) } != 0 {
            return Vec::new();
        }
        let mut found = Vec::new();
        for index in 0.. {
            let mut name = [0u16; 256];
            let mut len = name.len() as u32;
            // SAFETY: a name buffer of `len` characters.
            if unsafe { RegEnumKeyExW(key, index, name.as_mut_ptr(), &mut len, std::ptr::null(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut()) } != 0 {
                break;
            }
            let mut value = [0u16; 256];
            let mut bytes = (value.len() * 2) as u32;
            let sub = &name[..=len as usize];
            // SAFETY: a NUL-terminated subkey and value name, into a buffer of `bytes`.
            if unsafe { RegGetValueW(key, sub.as_ptr(), wide(OsStr::new("Moniker")).as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), value.as_mut_ptr().cast(), &mut bytes) } == 0 {
                let chars = (bytes as usize / 2).saturating_sub(1);
                found.push(OsString::from_wide(&value[..chars]).to_string_lossy().into_owned());
            }
        }
        // SAFETY: the key opened above.
        unsafe { RegCloseKey(key) };
        found
    }

    /// What `sweep_orphans` did.
    #[derive(Debug, Default)]
    pub struct Swept {
        /// VMs of which nothing is left now.
        pub swept: usize,
        /// Those (or the whole sweep) to be tried again.
        pub left: usize,
        /// Those left alone: their supervisor runs, or may (`Owner::Unknown`).
        pub skipped: usize,
        /// Why some are left, for the log.
        pub notes: Vec<String>,
    }

    impl Swept {
        fn not(&mut self, why: String) {
            self.left += 1;
            self.notes.push(why);
        }
    }

    /// Finishes what supervisors that died left: for each ledger whose
    /// writer is gone, every ACE of its SID on the paths it lists, then its
    /// profile; then any `pill.vm.*` profile of a dead owner with no ledger.
    /// Live VMs' are left alone. One sweep runs at a time.
    ///
    /// An ACE only partly gone (its supervisor was killed as it took it away,
    /// the folder's own first) is taken from everything in the folder all the
    /// same: writing the folder's DACL spreads it down again.
    pub fn sweep_orphans() -> Swept {
        let mut swept = Swept::default();
        let started = FileLock::take("sweep.lock", "sweep", &mut Patience::new(Duration::ZERO, Duration::ZERO, Instant::now(), None)).map_err(|(_, why)| why).and_then(|lock| {
            let dir = ledger_dir()?;
            let entries = std::fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            Ok((lock, entries))
        });
        let (_one, entries) = match started {
            Ok(started) => started,
            Err(why) => {
                swept.not(why);
                return swept;
            }
        };
        let mut ledgered = Vec::new();
        // Whether every ledger was looked at.
        let mut all_read = true;
        for entry in entries {
            let path = match entry {
                Ok(entry) => entry.path(),
                Err(e) => {
                    all_read = false;
                    swept.not(format!("reading the ledgers' folder: {e}"));
                    continue;
                }
            };
            let Some(name) = path.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_suffix(".paths")).map(str::to_owned) else { continue };
            let Some((pid, at)) = profile_owner(&name) else { continue };
            ledgered.push(name.clone());
            if owner(pid, at) != Owner::Gone {
                swept.skipped += 1;
                continue;
            }
            // The ACEs name the AppContainer's SID, or a restricted run's own.
            // Without both, or the ledger, what is on which path is not known:
            // the ledger stays for the next sweep.
            let known = derived_sid(&name).and_then(|own| Ok([own, restricted_sid(&name)?])).and_then(|sids| Ok((sids, std::fs::read_to_string(&path).map_err(|e| format!("its ledger: {e}"))?)));
            let (sids, ledger) = match known {
                Ok(known) => known,
                Err(why) => {
                    swept.not(format!("orphan {name}: {why}"));
                    continue;
                }
            };
            let sids = sids.each_ref().map(|sid| sid.sid);
            // What a damaged line named is not known: the ledger stays.
            let (paths, damaged) = ledger_paths(&ledger);
            let mut left = damaged;
            let mut busy = false;
            if damaged > 0 {
                swept.notes.push(format!("orphan {name}: {damaged} damaged lines in its ledger"));
            }
            for path in paths {
                match set_aces(&path, &sids, false, 0, NO_INHERITANCE, DACL_LOCK_WAIT) {
                    // Gone since: nothing of the VM's is left on it.
                    Ok(()) | Err((ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND, _)) => {}
                    Err((code, why)) => {
                        left += 1;
                        swept.notes.push(format!("orphan {name}: {why}"));
                        if code == WAIT_TIMEOUT {
                            busy = true;
                            break;
                        }
                    }
                }
            }
            if let Err(why) = delete_profile(&name) {
                left += 1;
                swept.notes.push(format!("orphan {name}: {why}"));
            }
            if left == 0
                && let Err(why) = std::fs::remove_file(&path)
            {
                left = 1;
                swept.notes.push(format!("orphan {name}: its ledger: {why}"));
            }
            if left == 0 { swept.swept += 1 } else { swept.left += 1 }
            if busy {
                // The lock is not to be had: nor would it be for the others.
                all_read = false;
                break;
            }
        }
        for name in monikers() {
            // One whose ledger may be there, not looked at, is the next sweep's.
            if ledgered.contains(&name) || !all_read {
                continue;
            }
            match profile_owner(&name).map(|(pid, at)| owner(pid, at)) {
                Some(Owner::Gone) => match delete_profile(&name) {
                    Ok(()) => swept.swept += 1,
                    Err(why) => swept.not(format!("orphan {name}: {why}")),
                },
                Some(_) => swept.skipped += 1,
                None => {}
            }
        }
        swept
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// The capability SID is derived from its name (never written in
        /// the code); this is the SID Windows 11 26H2's `\Device\VidExo`
        /// grants (Phase 5C-2).
        #[test]
        fn the_hypervisor_capability_derives_to_the_sid_windows_grants() {
            let said = sid_string(capability_sid(HYPERVISOR_CAPABILITY).expect("the capability SID").sid).unwrap();
            assert_eq!(said, "S-1-15-3-1024-1350733694-1533467442-3402045280-1710179238-1008639688-2282869650-3611451526-669908847");
            // Not a group SID, and not the network capabilities.
            assert!(!said.starts_with("S-1-5-32-") && said != "S-1-15-3-1" && said != "S-1-15-3-3");
        }

        /// The folders come from Windows and are the ones this user's own
        /// environment names (this test is started with one).
        #[test]
        fn the_folders_are_this_users_own() {
            let found = folders().unwrap();
            for (path, name) in [(&found.windows, "SystemRoot"), (&found.profile, "USERPROFILE"), (&found.local, "LOCALAPPDATA")] {
                let said = std::env::var_os(name).unwrap_or_else(|| panic!("{name} is not set for this test"));
                assert!(path.as_os_str().eq_ignore_ascii_case(&said), "{name}: {} and {}", path.display(), said.display());
            }
        }

        #[test]
        fn a_profile_name_says_its_owner_and_nothing_else_is_taken_for_one() {
            let name = profile_name(4242, 0x01db_1234_5678_9abc, 3);
            assert!(name.len() <= 64, "{name}");
            assert_eq!(profile_owner(&name), Some((4242, 0x01db_1234_5678_9abc)));
            assert_eq!(restricted_sid_text(&name).as_deref(), Some("S-1-9-1551-4242-31134260-1450744508-3"));
            assert!(restricted_sid(&name).is_ok(), "a SID Windows takes");
            for other in ["pill.vm.", "pill.vm.12", "pill.vm.12.zz.0", "pill.vm.12.ff", "pill.vm.12.ff.0.1", "other.12.ff.0", "pill.vm.x.ff.0"] {
                assert_eq!(profile_owner(other), None, "{other}");
            }
        }

        #[test]
        fn a_ledger_line_gives_back_any_windows_path() {
            // A lone surrogate: a valid Windows name that is not valid UTF-16.
            let odd = PathBuf::from(OsString::from_wide(&[b'C' as u16, b':' as u16, b'\\' as u16, 0xd800, b'x' as u16]));
            for path in [PathBuf::from(r"C:\Users\me\vm\overlay.img"), PathBuf::from("\\\\?\\C:\\a b\\\u{65e5}\u{672c}"), odd] {
                let line = ledger_line(&path);
                assert!(line.is_ascii() && !line.contains('\n'), "{line}");
                assert_eq!(ledger_path(&line), Some(path));
            }
            assert_eq!(ledger_path(r"C:\old\plain"), Some(PathBuf::from(r"C:\old\plain")), "a line from before");
            assert_eq!(ledger_path("u16:12"), None);
            assert_eq!(ledger_path(""), None);
        }

        #[test]
        fn a_ledger_is_read_line_by_line_and_a_damaged_one_is_said_to_be() {
            let (one, two) = (PathBuf::from(r"\\?\C:\work\share"), PathBuf::from(r"C:\Users\me\img"));
            let whole = format!("{}\n{}\n", ledger_line(&one), ledger_line(&two));
            assert_eq!(ledger_paths(&whole), (vec![one.clone(), two.clone()], 0));
            assert_eq!(ledger_paths(""), (vec![], 0));
            // A last line cut short as it was written: what it names was not
            // changed yet, and what is there of it may name a folder above.
            for cut in 1..=ledger_line(&two).len() {
                assert_eq!(ledger_paths(&whole[..whole.len() - cut]), (vec![one.clone()], 0), "{cut}");
            }
            // Of the first line alone: nothing was given yet.
            for cut in 1..=ledger_line(&one).len() {
                assert_eq!(ledger_paths(&ledger_line(&one)[..cut]), (vec![], 0), "{cut}");
            }
            // What is no line cut short is damage, with no line end at all too.
            for bad in ["\0\0\0\0", "share", "u16:zz", "u16:00\0\0", r"C:\old\plain"] {
                assert_eq!(ledger_paths(bad), (vec![], 1), "{bad:?}");
                assert_eq!(ledger_paths(&format!("{whole}{bad}")), (vec![one.clone(), two.clone()], 1), "{bad:?}");
            }
            // Any other line that names no path is damage.
            for bad in ["u16:12", "u16:zzzz", "u16:", "\0\0\0\0", "share", "u16:0043"] {
                assert_eq!(ledger_paths(&format!("{bad}\n{whole}")), (vec![one.clone(), two.clone()], 1), "{bad:?}");
            }
        }

        #[test]
        fn a_supervisor_windows_says_nothing_of_is_not_taken_for_gone() {
            assert_eq!(owner_that_runs(Some(7), 7), Owner::Runs);
            assert_eq!(owner_that_runs(Some(8), 7), Owner::Gone, "another with its pid");
            assert_eq!(owner_that_runs(None, 7), Owner::Unknown);
            // SAFETY: plain queries of this process.
            let (pid, at) = unsafe { (GetCurrentProcessId(), started(GetCurrentProcess()).unwrap()) };
            assert_eq!((owner(pid, at), owner(pid, at + 1)), (Owner::Runs, Owner::Gone));
        }

        /// Windows' own process (pid 4) may not be asked about by a user: a
        /// ledger that names it is left, and counted.
        #[test]
        fn a_ledger_whose_supervisor_may_run_is_left_and_counted() {
            if owner(4, 1) != Owner::Unknown {
                eprintln!("not tried: this user may ask about pid 4");
                return;
            }
            let ledger = ledger_dir().unwrap().join(format!("{}.paths", profile_name(4, 1, 0)));
            let _gone = Litter(vec![ledger.clone()], temp("pid-4"));
            std::fs::write(&ledger, "").unwrap();
            let swept = sweep_orphans();
            let there = ledger.exists();
            assert!(there && swept.skipped > 0, "{swept:?}");
            eprintln!("a ledger of pid 4: left, and counted");
        }

        #[test]
        fn links_are_told_from_other_reparse_points() {
            // IO_REPARSE_TAG_SYMLINK, _MOUNT_POINT.
            assert!(is_link(0xA000_000C) && is_link(0xA000_0003));
            // _AF_UNIX, _CLOUD_1, _DEDUP.
            assert!(!is_link(0x8000_0023) && !is_link(0x9000_101A) && !is_link(0x8000_0013));
        }

        fn dacl_lock_now() -> Result<DaclLock, String> {
            dacl_lock(Duration::from_secs(30)).map_err(|(_, why)| why)
        }

        #[test]
        fn the_dacl_lock_is_taken_again_once_let_go() {
            drop(dacl_lock_now().unwrap());
            let second = std::thread::spawn(|| dacl_lock_now().map(drop)).join().unwrap();
            assert!(second.is_ok(), "{second:?}");
        }

        #[test]
        fn a_dacl_lock_held_elsewhere_is_waited_for_a_bounded_time() {
            let (held, release) = (std::sync::mpsc::channel(), std::sync::mpsc::channel::<()>());
            let holder = std::thread::spawn(move || {
                let lock = dacl_lock_now().unwrap();
                held.0.send(()).unwrap();
                release.1.recv().unwrap();
                drop(lock);
            });
            held.1.recv().unwrap();
            let began = Instant::now();
            let waited = dacl_lock(Duration::from_millis(200)).map(drop);
            assert!(matches!(waited, Err((WAIT_TIMEOUT, _))), "{waited:?}");
            assert!(began.elapsed() < Duration::from_secs(5), "waited {:?}", began.elapsed());
            release.0.send(()).unwrap();
            holder.join().unwrap();
            assert!(dacl_lock_now().is_ok(), "taken once let go");
        }

        /// Run by the test below, which kills it.
        #[test]
        #[ignore = "a part of a_dacl_lock_is_let_go_of_for_a_process_that_dies"]
        fn part_holds_the_dacl_lock() {
            let Some(dir) = test_dir() else { return };
            let _held = dacl_lock_now().unwrap();
            std::fs::write(dir.join("held"), b"").unwrap();
            std::thread::sleep(Duration::from_secs(120));
        }

        /// Across processes, by the user's own folder: no session's names are
        /// in it.
        #[test]
        fn a_dacl_lock_is_let_go_of_for_a_process_that_dies() {
            let dir = temp("lock");
            let mut holder = again("part_holds_the_dacl_lock", &dir);
            until_there(&dir.join("held"));
            assert!(matches!(dacl_lock(Duration::from_millis(100)).map(drop), Err((WAIT_TIMEOUT, _))));
            holder.kill().unwrap();
            holder.wait().unwrap();
            assert!(dacl_lock_now().is_ok());
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// Each of the two is held to: the mutex, by a helper from before the
        /// file (it takes no other), and the file, by one in another session.
        #[test]
        fn a_dacl_change_waits_for_a_helper_that_holds_either_lock() {
            let blocked = || std::thread::spawn(|| matches!(dacl_lock(Duration::from_millis(100)).map(drop), Err((WAIT_TIMEOUT, _)))).join().unwrap();
            let patience = || Patience::new(Duration::from_secs(10), Duration::from_secs(10), Instant::now(), None);
            let older = OlderLock::take(&mut patience()).map_err(|(_, why)| why).unwrap();
            assert!(blocked(), "the mutex");
            drop(older);
            let file = FileLock::take("dacl.lock", "test", &mut patience()).map_err(|(_, why)| why).unwrap();
            assert!(blocked(), "the file");
            drop(file);
            // Another test may hold it a while.
            assert!(dacl_lock_now().is_ok());
        }

        /// Holds the DACLs' lock on a thread of its own until dropped.
        struct Holder(Option<mpsc::Sender<()>>, Option<std::thread::JoinHandle<()>>);

        impl Holder {
            /// `says`: how often it says it gets further, if it does.
            fn new(says: Option<Duration>) -> Holder {
                let (held, holds) = mpsc::channel();
                let (stop, stopped) = mpsc::channel::<()>();
                let thread = std::thread::spawn(move || {
                    let _lock = dacl_lock_now().unwrap();
                    held.send(()).unwrap();
                    while stopped.recv_timeout(says.unwrap_or(Duration::from_secs(120))) == Err(mpsc::RecvTimeoutError::Timeout) {
                        say_beside_the_lock();
                    }
                });
                holds.recv().unwrap();
                Holder(Some(stop), Some(thread))
            }
        }

        impl Drop for Holder {
            fn drop(&mut self) {
                drop(self.0.take());
                let _ = self.1.take().unwrap().join();
            }
        }

        /// A VM given nothing, as another's change held the lock, has nothing
        /// to take back: nothing is left for the sweep. What was given before
        /// that is, as it cannot be taken back then, and is not waited for
        /// again: the VM's boot is answered with why while pill-node listens.
        #[test]
        fn a_grant_that_never_had_the_lock_leaves_nothing_to_undo() {
            let dir = temp("waited");
            let sid = restricted_sid("pill.vm.1.2.3").unwrap();
            let ledger = || File::options().create(true).append(true).open(dir.join("ledger")).unwrap();
            let mut none = Grants { ledger: ledger(), done: Vec::new(), wait: Duration::from_millis(200) };
            let mut one = Grants { ledger: ledger(), done: Vec::new(), wait: DACL_LOCK_WAIT };
            one.grant(sid.sid, &dir, READ, NO_INHERITANCE).unwrap();
            one.wait = Duration::from_millis(200);
            let holder = Holder::new(None);
            for grants in [&mut none, &mut one] {
                let why = grants.grant(sid.sid, &dir, READ, NO_INHERITANCE).unwrap_err();
                assert!(why.contains("another DACL change"), "{why}");
                assert_eq!(grants.wait, Duration::ZERO, "what is undone then waits no more");
            }
            assert_eq!(none.revoke(sid.sid), Vec::<String>::new());
            let began = Instant::now();
            let left = one.revoke(sid.sid);
            assert!(left.len() == 1 && left[0].contains("another DACL change") && began.elapsed() < Duration::from_secs(1), "{left:?} after {:?}", began.elapsed());
            drop(holder);
            set_ace(&dir, sid.sid, false, 0, NO_INHERITANCE).map_err(|(_, why)| why).unwrap();
            let _ = std::fs::remove_dir_all(&dir);
        }

        #[test]
        fn a_dacl_change_that_gets_further_is_waited_for_past_the_time_one_that_hangs_is() {
            let holder = Holder::new(Some(Duration::from_millis(200)));
            let waiting = std::thread::spawn(|| {
                let began = Instant::now();
                dacl_lock(Duration::from_millis(1500)).map(|_| began.elapsed()).map_err(|(_, why)| why)
            });
            std::thread::sleep(Duration::from_secs(4));
            drop(holder);
            let waited = waiting.join().unwrap().unwrap();
            assert!(waited > Duration::from_secs(3), "{waited:?}");
            // One that says nothing is not.
            let _holder = Holder::new(None);
            let (code, why) = dacl_lock(Duration::from_millis(1500)).map(drop).unwrap_err();
            assert!(code == WAIT_TIMEOUT && why.contains("without getting any further"), "{why}");
        }

        /// Run by the test below, alone in its process: no other test's file
        /// work is counted.
        #[test]
        #[ignore = "a part of a_dacl_change_says_it_gets_further_only_while_it_does"]
        fn part_gets_further_then_hangs() {
            let Some(dir) = test_dir() else { return };
            let share = dir.join("share");
            for n in 0..200 {
                std::fs::create_dir_all(share.join(format!("d{}", n / 20))).unwrap();
                std::fs::write(share.join(format!("d{}", n / 20)).join(format!("f{n}")), b"x").unwrap();
            }
            let sid = derived_sid(MEASURED).unwrap();
            // Each file is counted, given or taken away.
            for grant in [true, false] {
                let before = file_operations().unwrap();
                set_aces(&share, &[sid.sid], grant, FOLDER_WRITE, if grant { INHERITED } else { NO_INHERITANCE }, DACL_LOCK_WAIT).map_err(|(_, why)| why).unwrap();
                let made = file_operations().unwrap() - before;
                assert!(made >= 200, "{made} file operations for 200 files");
                std::fs::write(dir.join(format!("made-{grant}")), made.to_string()).unwrap();
            }
            let _locked = dacl_lock_now().unwrap();
            let _beats = Beats::start(Duration::from_millis(50));
            // It hangs: no file work, and so nothing said, nor for its own
            // saying so. (Asked of SAID: reading the file is file work.)
            let said = || SAID.load(Ordering::Relaxed);
            std::thread::sleep(Duration::from_millis(500));
            let at_first = said();
            std::thread::sleep(Duration::from_secs(1));
            assert_eq!(said(), at_first, "it hangs, and says it does not");
            // Then it gets further.
            let until = Instant::now() + Duration::from_secs(10);
            while said() == at_first {
                assert!(Instant::now() < until, "never said");
                sddl(&share);
                std::thread::sleep(Duration::from_millis(10));
            }
            std::fs::write(dir.join("done"), b"").unwrap();
        }

        #[test]
        fn a_dacl_change_says_it_gets_further_only_while_it_does() {
            let dir = temp("beats");
            let _gone = Litter(vec![], dir.clone());
            assert!(again("part_gets_further_then_hangs", &dir).wait().unwrap().success());
            assert!(dir.join("done").exists(), "it ran");
            let made = |grant: bool| std::fs::read_to_string(dir.join(format!("made-{grant}"))).unwrap();
            eprintln!("200 files: {} file operations to give, {} to take away", made(true), made(false));
        }

        /// A junction inside a share, as pnpm makes: what it leads to is not
        /// given with the share, nor changed as that is taken away.
        #[test]
        fn an_ace_does_not_reach_through_a_junction_inside() {
            if guarded("inner") {
                return;
            }
            let dir = temp("inner");
            let _gone = Litter(vec![], dir.clone());
            let (share, outside) = (dir.join("share"), dir.join("outside"));
            for folder in [&share, &outside] {
                std::fs::create_dir_all(folder).unwrap();
                std::fs::write(folder.join("f"), b"x").unwrap();
            }
            junction(&share.join("link"), &outside);
            let (sid, text) = (derived_sid(MEASURED).unwrap(), sid_text(MEASURED));
            let of_outside = || (sddl(&outside), sddl(&outside.join("f")));
            let before = of_outside();
            set_ace(&share, sid.sid, true, FOLDER_WRITE, INHERITED).map_err(|(_, why)| why).unwrap();
            assert!(sddl(&share.join("f")).contains(&text));
            assert_eq!(of_outside(), before, "given through the junction");
            // One it has of its own stays as the share's goes.
            set_ace(&outside, sid.sid, true, FOLDER_WRITE, INHERITED).map_err(|(_, why)| why).unwrap();
            let own = of_outside();
            set_ace(&share, sid.sid, false, 0, NO_INHERITANCE).map_err(|(_, why)| why).unwrap();
            assert!(!sddl(&share.join("f")).contains(&text));
            assert_eq!(of_outside(), own, "taken away through the junction");
            eprintln!("a junction inside a share: nothing done through it");
        }

        /// The network process's socket, as it listens: it can be held, is
        /// found where it is, and is given and taken away like any path.
        #[test]
        #[ignore = "needs pill-vm-net.exe, which PILL_TEST_VM_NET names"]
        fn a_socket_the_network_process_listens_on_is_held_and_given() {
            let program = std::env::var_os("PILL_TEST_VM_NET").expect("PILL_TEST_VM_NET names pill-vm-net.exe");
            let dir = temp("net");
            let _gone = Litter(vec![], dir.clone());
            let socket = dir.join("net.sock");
            let named = |path: &Path| super::super::plain(path).to_str().unwrap().to_owned();
            let args = crate::net::net_args(&named(&socket), None, "02:00:00:00:00:01", false, false, &named(&dir.join("net.log")));
            let mut command = std::process::Command::new(program);
            command.args(args).env_clear().stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null());
            for name in crate::windows::NET_ENV {
                command.env(name, windows_folder().unwrap());
            }
            let mut network = command.spawn().unwrap();
            let until = Instant::now() + Duration::from_secs(20);
            while !crate::windows::socket_exists(&named(&socket)) {
                assert!(Instant::now() < until, "it never listened");
                std::thread::sleep(Duration::from_millis(20));
            }
            let done = std::panic::catch_unwind(|| {
                let (sid, text) = (derived_sid(MEASURED).unwrap(), sid_text(MEASURED));
                hold(&socket).map(drop).map_err(|(_, why)| why).unwrap();
                set_ace(&socket, sid.sid, true, READ_WRITE, NO_INHERITANCE).map_err(|(_, why)| why).unwrap();
                assert!(sddl(&socket).contains(&text));
                set_ace(&socket, sid.sid, false, 0, NO_INHERITANCE).map_err(|(_, why)| why).unwrap();
                assert!(!sddl(&socket).contains(&text));
            });
            let listened = network.try_wait().unwrap().is_none();
            let _ = network.kill();
            network.wait().unwrap();
            assert!(done.is_ok() && listened, "listening all along: {listened}");
            eprintln!("net.sock: held, given and taken away as pill-vm-net listened on it");
        }

        /// Files a test leaves outside its own folder, and that folder: gone
        /// when it ends, however it ends (a ledger left behind is swept, and
        /// kept, for ever by a sweep that will not follow its links).
        struct Litter(Vec<PathBuf>, PathBuf);

        impl Drop for Litter {
            fn drop(&mut self) {
                for file in &self.0 {
                    let _ = std::fs::remove_file(file);
                }
                // What a junction in it leads to stays.
                let _ = std::fs::remove_dir_all(&self.1);
            }
        }

        /// Whether this process follows no junction an ordinary user made
        /// (ERROR_UNTRUSTED_MOUNT_POINT): Windows' redirection guard, which
        /// `sshd` turns on for all it starts. A test of what is done through
        /// one proves nothing then.
        fn guarded(test: &str) -> bool {
            let dir = temp(&format!("guard-{test}"));
            let _gone = Litter(vec![], dir.clone());
            std::fs::create_dir_all(dir.join("to")).unwrap();
            junction(&dir.join("link"), &dir.join("to"));
            match std::fs::metadata(dir.join("link")) {
                Ok(_) => false,
                Err(e) if e.raw_os_error() == Some(448) => {
                    eprintln!("SKIPPED {test}: this process follows no junction (error 448): run it from the desktop or a scheduled task, not over SSH");
                    true
                }
                Err(e) => panic!("a junction could not be followed: {e}"),
            }
        }

        fn junction(at: &Path, to: &Path) {
            let plainly = |path: &Path| super::super::plain(path).to_owned();
            let made = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(plainly(at)).arg(plainly(to)).output().unwrap();
            assert!(made.status.success(), "mklink /J: {made:?}");
        }

        /// A share, then a folder above it, swapped for a junction since the
        /// VM was given it: what the junction leads to keeps the very ACE the
        /// sweep would take, and the ledger stays; put back, all is swept. Nor
        /// is anything granted through one.
        #[test]
        fn a_sweep_does_not_follow_a_share_swapped_for_a_junction() {
            if guarded("swapped") {
                return;
            }
            for (n, swapped) in ["work/share", "work"].into_iter().enumerate() {
                let dir = temp(&format!("swap-{n}"));
                let (work, away) = (dir.join("work"), dir.join("away"));
                let elsewhere = dir.join("elsewhere");
                for share in [work.join("share"), elsewhere.join("share")] {
                    std::fs::create_dir_all(&share).unwrap();
                    std::fs::write(share.join("f"), b"x").unwrap();
                }
                // Of this very process, but one that started at another time: gone.
                let name = profile_name(std::process::id(), 1, 900 + n as u32);
                let (sid, text) = (derived_sid(&name).unwrap(), sid_text(&name));
                let granted = |path: &Path| set_ace(path, sid.sid, true, FOLDER_WRITE, INHERITED).map_err(|(_, why)| why);
                for share in [work.join("share"), elsewhere.join("share")] {
                    granted(&share).unwrap();
                }
                let ledger = ledger_dir().unwrap().join(format!("{name}.paths"));
                let _gone = Litter(vec![ledger.clone()], dir.clone());
                std::fs::write(&ledger, format!("{}\n", ledger_line(&work.join("share")))).unwrap();

                let at = dir.join(swapped);
                std::fs::rename(&at, &away).unwrap();
                junction(&at, &if n == 0 { elsewhere.join("share") } else { elsewhere.clone() });
                assert!(work.join("share").join("f").exists(), "it leads elsewhere");
                let swept = sweep_orphans();
                let kept = ledger.exists();
                let holding = |path: &Path| sddl(path).contains(&text);
                let untouched = holding(&elsewhere.join("share")) && holding(&elsewhere.join("share").join("f"));
                let given = granted(&work.join("share"));

                // The junction alone goes, not what it leads to.
                std::fs::remove_dir(&at).unwrap();
                std::fs::rename(&away, &at).unwrap();
                let after = sweep_orphans();
                let gone = !ledger.exists() && !holding(&work.join("share")) && !holding(&work.join("share").join("f"));
                assert!(untouched, "{swapped}: the sweep changed what the junction leads to");
                assert!(kept && swept.left > 0, "{swapped}: {swept:?}");
                assert!(given.is_err(), "{swapped}: granted through a junction");
                assert!(gone, "{swapped}, put back: {after:?}");
                eprintln!("{swapped}: not followed ({:?}), swept once put back", swept.notes);
            }
        }

        /// What is held cannot be moved, nor can a folder above it.
        #[test]
        fn a_path_held_stays_where_it_is() {
            let dir = temp("hold");
            let share = dir.join("work").join("share");
            std::fs::create_dir_all(&share).unwrap();
            let held = hold(&share).map_err(|(_, why)| why).unwrap();
            assert!(std::fs::rename(&share, dir.join("a")).is_err());
            assert!(std::fs::rename(dir.join("work"), dir.join("b")).is_err());
            // Two may hold one: VMs share the image, and folders.
            assert!(hold(&share).is_ok());
            drop(held);
            std::fs::rename(dir.join("work"), dir.join("b")).unwrap();
            assert!(matches!(hold(&share), Err((ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND, _))));
            let _ = std::fs::remove_dir_all(&dir);
        }

        #[test]
        fn the_environment_has_only_what_the_loader_needs_sorted() {
            let block = environment(&[("PILL_KRUNFW_KERNEL", OsStr::new(r"C:\img\vmlinux"))]).unwrap();
            let text = String::from_utf16(&block).unwrap();
            let vars: Vec<&str> = text.split('\0').filter(|v| !v.is_empty()).collect();
            let names: Vec<&str> = vars.iter().map(|v| v.split('=').next().unwrap()).collect();
            assert!(names.iter().all(|n| *n == "PILL_KRUNFW_KERNEL" || WORKER_ENV.contains(n)), "{names:?}");
            assert!(names.contains(&"PILL_KRUNFW_KERNEL"));
            // Each of them, a folder that is there.
            for name in WORKER_ENV {
                let value = vars.iter().find_map(|v| v.strip_prefix(&format!("{name}="))).unwrap_or_else(|| panic!("{name} is missing: {vars:?}"));
                assert!(Path::new(value).is_dir(), "{name}={value}");
            }
            let upper: Vec<String> = names.iter().map(|n| n.to_uppercase()).collect();
            assert!(upper.windows(2).all(|w| w[0] <= w[1]), "sorted: {names:?}");
            assert!(block.ends_with(&[0, 0]));
        }

        #[test]
        fn the_command_line_quotes_the_program() {
            let line = command_line(Path::new(r"C:\Program Files\Pill\pill-vm-krun.exe"), &["vmm"]);
            assert_eq!(String::from_utf16(&line[..line.len() - 1]).unwrap(), r#""C:\Program Files\Pill\pill-vm-krun.exe" vmm"#);
        }

        #[test]
        fn this_process_is_not_confined() {
            assert!(check_confined().is_err());
        }

        #[test]
        fn modes_are_named() {
            assert_eq!(Mode::parse(None), Ok(Mode::AppContainer));
            assert_eq!(Mode::parse(Some("restricted")), Ok(Mode::Restricted));
            assert!(Mode::parse(Some("none")).is_err());
        }

        /// A granted ACE reaches a file in a folder, and taking it away
        /// leaves the DACL as it was.
        #[test]
        fn an_ace_granted_is_taken_away_again_without_touching_the_rest() {
            let dir = temp("ace");
            std::fs::write(dir.join("f"), b"x").unwrap();
            let sid = derived_sid("pill.vm.1.1.0").unwrap();
            let before = sddl(&dir.join("f"));
            set_ace(&dir, sid.sid, true, FOLDER_WRITE, INHERITED).map_err(|(_, why)| why).unwrap();
            let granted = sddl(&dir.join("f"));
            assert_ne!(before, granted, "the folder's ACE reached the file");
            set_ace(&dir, sid.sid, false, 0, NO_INHERITANCE).map_err(|(_, why)| why).unwrap();
            // The same ACEs as before; Windows may mark the DACL auto-inherited (`D:AI`).
            let aces = |sddl: &str| sddl[sddl.find('(').unwrap_or(sddl.len())..].to_owned();
            assert_eq!(aces(&sddl(&dir.join("f"))), aces(&before));
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// A new folder, named as the system names it: `set_aces` takes no
        /// other name (the temporary folder's may be a short one).
        fn temp(name: &str) -> PathBuf {
            let dir = std::env::temp_dir().join(format!("pill-confine-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::canonicalize(&dir).unwrap()
        }

        fn until_there(path: &Path) {
            let until = Instant::now() + Duration::from_secs(60);
            while !path.exists() {
                assert!(Instant::now() < until, "{} never came", path.display());
                std::thread::sleep(Duration::from_millis(20));
            }
        }

        /// This test program again, running the ignored test `name` alone.
        fn again(name: &str, dir: &Path) -> std::process::Child {
            std::process::Command::new(std::env::current_exe().unwrap()).args(["--ignored", "--exact", &format!("confine::imp::tests::{name}")]).env("PILL_CONFINE_TEST_DIR", dir).stdout(std::process::Stdio::null()).spawn().unwrap()
        }

        fn test_dir() -> Option<PathBuf> {
            std::env::var_os("PILL_CONFINE_TEST_DIR").map(PathBuf::from)
        }

        fn sid_text(name: &str) -> String {
            sid_string(derived_sid(name).unwrap().sid).unwrap()
        }

        /// Run by the test below: a supervisor that dies with its VM's grants
        /// in place.
        #[test]
        #[ignore = "a part of a_dead_supervisors_grants_profile_and_ledger_are_swept"]
        fn part_grants_and_dies() {
            let Some(dir) = test_dir() else { return };
            let (profile, ledger) = Profile::create().unwrap();
            let mut grants = Grants { ledger, done: Vec::new(), wait: DACL_LOCK_WAIT };
            grants.grant(profile.sid.sid, &dir.join("share"), FOLDER_WRITE, INHERITED).unwrap();
            std::fs::write(dir.join("name.part"), &profile.name).unwrap();
            std::fs::rename(dir.join("name.part"), dir.join("name")).unwrap();
            // Until the test ends it.
            std::thread::sleep(Duration::from_secs(120));
        }

        #[test]
        fn a_dead_supervisors_grants_profile_and_ledger_are_swept() {
            let dir = temp("sweep");
            let file = dir.join("share").join("deep").join("f");
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(&file, b"x").unwrap();
            let mut supervisor = again("part_grants_and_dies", &dir);
            let until = std::time::Instant::now() + Duration::from_secs(60);
            until_there(&dir.join("name"));
            let name = std::fs::read_to_string(dir.join("name")).unwrap();
            let (sid, ledger) = (sid_text(&name), ledger_dir().unwrap().join(format!("{name}.paths")));
            // It lives: all of it stays.
            let swept = sweep_orphans();
            assert!(swept.skipped > 0, "{swept:?}");
            assert!(sddl(&file).contains(&sid) && ledger.exists() && monikers().contains(&name));
            supervisor.kill().unwrap();
            supervisor.wait().unwrap();
            // It is dead: none of it does. (Another test's sweep may hold the
            // lock, or do it first.)
            while ledger.exists() && std::time::Instant::now() < until {
                sweep_orphans();
                std::thread::sleep(Duration::from_millis(20));
            }
            assert!(!ledger.exists(), "the ledger");
            assert!(!sddl(&file).contains(&sid), "the ACE on what is in the share");
            assert!(!monikers().contains(&name), "the profile");
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// The name the measurement's ACEs are for: no process's.
        const MEASURED: &str = "pill.vm.1.1.7";

        /// Run by the test below, which kills it part way.
        #[test]
        #[ignore = "a part of a_folders_ace_cut_short_as_it_goes_is_gone_after_the_next_write"]
        fn part_takes_the_ace_away() {
            let Some(dir) = test_dir() else { return };
            std::fs::write(dir.join("started"), b"").unwrap();
            set_ace(&dir.join("share"), derived_sid(MEASURED).unwrap().sid, false, 0, NO_INHERITANCE).map_err(|(_, why)| why).unwrap();
        }

        /// How long the ACE of a share takes to come and go on a tree of
        /// `PILL_CONFINE_FILES` files (20,000 when not said), and that one cut
        /// short as it goes is taken from every file by the next write: what
        /// `sweep_orphans` relies on.
        #[test]
        #[ignore = "slow: makes and walks a large tree"]
        fn a_folders_ace_cut_short_as_it_goes_is_gone_after_the_next_write() {
            let files: usize = std::env::var("PILL_CONFINE_FILES").ok().and_then(|n| n.parse().ok()).unwrap_or(20_000);
            let dir = temp("large");
            let share = dir.join("share");
            // 20 files a folder, 20 folders a folder: a repository's shape.
            let all: Vec<PathBuf> = (0..files).map(|n| share.join(format!("a{}", n / 400)).join(format!("b{}", n / 20 % 20)).join(format!("f{n}"))).collect();
            for file in &all {
                std::fs::create_dir_all(file.parent().unwrap()).unwrap();
                std::fs::write(file, b"x").unwrap();
            }
            let (sid, text) = (derived_sid(MEASURED).unwrap(), sid_text(MEASURED));
            let holding = || all.iter().filter(|file| sddl(file).contains(&text)).count();
            let grant = || {
                let began = std::time::Instant::now();
                set_ace(&share, sid.sid, true, FOLDER_WRITE, INHERITED).map_err(|(_, why)| why).unwrap();
                began.elapsed()
            };
            let revoke = || {
                let began = std::time::Instant::now();
                set_ace(&share, sid.sid, false, 0, NO_INHERITANCE).map_err(|(_, why)| why).unwrap();
                began.elapsed()
            };
            let granted = grant();
            assert_eq!(holding(), files);
            let revoked = revoke();
            assert_eq!(holding(), 0);
            eprintln!("{files} files: granted in {} ms, taken away in {} ms", granted.as_millis(), revoked.as_millis());
            let mut cut = false;
            for part in [2, 3, 4, 6, 8] {
                grant();
                let _ = std::fs::remove_file(dir.join("started"));
                let mut child = again("part_takes_the_ace_away", &dir);
                while !dir.join("started").exists() {
                    std::thread::sleep(Duration::from_millis(1));
                }
                std::thread::sleep(revoked / part);
                let _ = child.kill();
                child.wait().unwrap();
                let left = holding();
                let folders_own = sddl(&share).contains(&text);
                let swept = revoke();
                eprintln!("killed after 1/{part}: {left} of {files} files still held it (the folder itself: {folders_own}); the next write took {} ms", swept.as_millis());
                assert_eq!(holding(), 0, "the next write took it from every file");
                cut |= left > 0 && left < files;
            }
            assert!(cut, "it was never cut short part way: more files are needed");
            let _ = std::fs::remove_dir_all(&dir);
        }

        fn sddl(path: &Path) -> String {
            use windows_sys::Win32::Security::Authorization::{ConvertSecurityDescriptorToStringSecurityDescriptorW, SDDL_REVISION_1};
            let mut descriptor: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
            let mut dacl: *mut ACL = std::ptr::null_mut();
            let w = wide(path.as_os_str());
            // SAFETY: as in set_ace.
            assert_eq!(unsafe { GetNamedSecurityInfoW(w.as_ptr(), SE_FILE_OBJECT, DACL_SECURITY_INFORMATION, std::ptr::null_mut(), std::ptr::null_mut(), &mut dacl, std::ptr::null_mut(), &mut descriptor) }, 0);
            let mut text: windows_sys::core::PWSTR = std::ptr::null_mut();
            let mut len = 0u32;
            // SAFETY: the descriptor just read; both freed below.
            unsafe {
                ConvertSecurityDescriptorToStringSecurityDescriptorW(descriptor, SDDL_REVISION_1, DACL_SECURITY_INFORMATION, &mut text, &mut len);
                let s = String::from_utf16_lossy(std::slice::from_raw_parts(text, len as usize));
                LocalFree(text.cast());
                LocalFree(descriptor);
                s.trim_end_matches('\0').to_owned()
            }
        }
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
mod imp {
    use super::Reach;
    pub fn available() -> Result<(), String> {
        Err("the helper cannot be confined on this system".into())
    }
    pub fn apply(_: &Reach) -> Result<(), String> {
        available()
    }
}

#[cfg(test)]
mod tests {
    use super::{DeviceAce, DeviceError, Duration, Instant, Patience, WHP_DEVICE_NEEDS, WHP_MISSING, a_line_cut_short, device_grant, file_rights, whp_allowance_verdict};

    /// Review m1: generic rights count as the file rights they map to, and
    /// a deny entry is honoured, or refused when it cannot be read.
    #[test]
    fn the_device_list_is_read_as_windows_would_and_fails_closed_on_denials() {
        assert_eq!(file_rights(0x1000_0000), 0x3, "GENERIC_ALL");
        assert_eq!(file_rights(0x8000_0000), 0x1, "GENERIC_READ");
        assert_eq!(file_rights(0x4000_0000), 0x2, "GENERIC_WRITE");
        assert_eq!(file_rights(0x1201bf), 0x1201bf, "specific rights stay");
        let allow = |mask, names_capability| DeviceAce::Allow { mask, names_capability };
        // `true`: names the capability, Everyone or all application packages.
        let deny = |mask, names_worker| DeviceAce::Deny { mask, names_worker };
        // Windows 11 26H2's list: SYSTEM, Administrators, AU, the capability.
        assert_eq!(device_grant(&[allow(0x1f01ff, false), allow(0x1f01ff, false), allow(0x1201bf, false), allow(0x1201bf, true)]), Ok(0x1201bf));
        assert_eq!(device_grant(&[allow(0x8000_0000, true), allow(0x4000_0000, true)]).map(|m| m & WHP_DEVICE_NEEDS), Ok(0x3));
        assert_eq!(device_grant(&[allow(0x1f01ff, false)]), Ok(0));
        assert!(device_grant(&[deny(0x4000_0000, true), allow(0x1201bf, true)]).is_err(), "a generic-write deny");
        assert_eq!(device_grant(&[deny(0x2_0000, true), allow(0x3, true)]), Ok(0x3), "a deny of other rights only");
        assert_eq!(device_grant(&[deny(0x3, false), allow(0x3, true)]), Ok(0x3), "a deny naming someone else");
        for kind in [6u8, 10, 12] {
            assert!(device_grant(&[DeviceAce::OtherDeny(kind), allow(0x3, true)]).is_err(), "deny type {kind}");
        }
        assert_eq!(device_grant(&[DeviceAce::Skipped, allow(0x3, true)]), Ok(0x3));
    }

    /// Review m2: a machine without the hypervisor platform says so.
    #[test]
    fn who_waits_for_a_lock_waits_while_its_holder_gets_further_and_never_for_ever() {
        let (at, s) = (Instant::now(), Duration::from_secs);
        let said = |said: &str| Some(said.to_owned());
        let mut waits = Patience::new(s(30), s(480), at, said("7 41"));
        // What was there before says nothing, nor does nothing there.
        for n in 1..=19 {
            assert!(!waits.heard(at + s(n), [said("7 41"), None, said("")][n as usize % 3].clone()));
        }
        assert_eq!((waits.left(at + s(10)), waits.left(at + s(30))), (s(20), s(0)));
        assert_eq!(waits.why(at + s(30), "DACL change"), "another DACL change held its lock for over 30 s, the last 30 s without getting any further");
        // It gets further, then hangs.
        assert!(waits.heard(at + s(20), said("7 42")) && !waits.heard(at + s(21), said("7 42")));
        assert_eq!((waits.left(at + s(20)), waits.left(at + s(51))), (s(30), s(0)));
        assert_eq!(waits.why(at + s(50), "DACL change"), "another DACL change (last process 7's) held its lock for over 50 s, the last 30 s without getting any further");
        // It gets further for ever.
        for n in 22..=480 {
            assert!(waits.heard(at + s(n), said(&format!("7 {}", 22 + n))));
        }
        assert_eq!((waits.left(at + s(470)), waits.left(at + s(480))), (s(10), s(0)));
        assert_eq!(waits.why(at + s(480), "DACL change"), "another DACL change (last process 7's) held its lock for over 480 s and still goes on: a very large folder is being given to a VM, or taken back");
        // One that does not wait at all.
        let once = Patience::new(s(0), s(0), at, None);
        assert_eq!((once.left(at), once.why(at, "sweep").as_str()), (s(0), "another sweep holds its lock"));
    }

    /// A machine that stands still for longer than one waits for a holder that
    /// hangs: the holder had no chance to get further.
    #[test]
    fn a_pause_of_all_that_runs_is_not_held_against_who_holds_the_lock() {
        let (at, s) = (Instant::now(), Duration::from_secs);
        let said = |said: &str| Some(said.to_owned());
        let mut waits = Patience::new(s(30), s(480), at, None);
        assert!(waits.heard(at + s(1), said("7 1")));
        // Nothing ran for 42 s: two of them count.
        assert!(!waits.heard(at + s(43), said("7 1")));
        assert_eq!(waits.left(at + s(43)), s(28));
        // It hangs all the same: given up on once that long was looked at.
        for n in 44..=71 {
            assert!(!waits.left(at + s(n - 1)).is_zero() && !waits.heard(at + s(n), said("7 1")));
        }
        assert!(waits.left(at + s(71)).is_zero());
        assert_eq!(waits.why(at + s(71), "DACL change"), "another DACL change (last process 7's) held its lock for over 71 s, the last 30 s without getting any further, not counting 40 s in which this process did not run");
        // It gets further: what was before counts no more.
        assert!(waits.heard(at + s(72), said("7 2")));
        assert_eq!((waits.left(at + s(72)), waits.left(at + s(102))), (s(30), s(0)));
        // Nor does it wait past the most there is, however long that was.
        assert!(!waits.heard(at + s(479), said("7 2")));
        assert_eq!((waits.left(at + s(479)), waits.left(at + s(480))), (s(1), s(0)));
    }

    #[test]
    fn a_line_cut_short_is_told_from_damage() {
        for cut in ["", "u", "u16", "u16:", "u16:0", "u16:0043003a005c"] {
            assert!(a_line_cut_short(cut), "{cut:?}");
        }
        for damage in ["\0", "u16:\0\0", "u16:00G0", "u17", "C:\\old", "U16:"] {
            assert!(!a_line_cut_short(damage), "{damage:?}");
        }
    }

    #[test]
    fn a_missing_hypervisor_device_says_whp_is_not_installed() {
        assert_eq!(whp_allowance_verdict(Err(DeviceError::Missing)), Err(WHP_MISSING.into()));
        assert!(WHP_MISSING.contains("not installed") && WHP_MISSING.contains("VidExo"));
    }

    /// Phase 5C-3: the hypervisor device's grant to the capability decides,
    /// and every way it can fall short fails closed with a reason.
    #[test]
    fn the_hypervisor_allowance_fails_closed_unless_read_and_write_are_granted() {
        // What Windows 11 26H2 b26300 grants (Phase 5C-2, measured live).
        assert_eq!(whp_allowance_verdict(Ok(0x1201bf)), Ok(()));
        assert_eq!(whp_allowance_verdict(Ok(WHP_DEVICE_NEEDS)), Ok(()));
        let none = whp_allowance_verdict(Ok(0)).unwrap_err();
        assert!(none.contains("grants it nothing") && none.contains("cannot run confined"), "{none}");
        let read_only = whp_allowance_verdict(Ok(0x1 | 0x2_0000)).unwrap_err();
        assert!(read_only.contains("0x20001") && read_only.contains("not read and write"), "{read_only}");
        let unread = whp_allowance_verdict(Err(DeviceError::Unreadable("NTSTATUS 0xc0000022".into()))).unwrap_err();
        assert!(unread.contains("could not be checked") && unread.contains("0xc0000022"), "{unread}");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_filter_kills_other_architectures_and_refuses_what_the_helper_never_does() {
        use super::imp::{ARCH, RET_ALLOW, RET_ERRNO, RET_KILL_PROCESS, filter, run_filter};
        let f = filter();
        assert!(f.len() < 255, "jumps are a byte");
        let eperm = RET_ERRNO | libc::EPERM as u32;
        let run = |nr: libc::c_long, arg0: u32| run_filter(&f, ARCH, nr as u32, [arg0, libc::SOCK_STREAM as u32]);
        assert_eq!(run_filter(&f, 0x4000_0003, libc::SYS_read as u32, [0, 0]), RET_KILL_PROCESS);
        for nr in [libc::SYS_execve, libc::SYS_execveat, libc::SYS_ptrace, libc::SYS_mount, libc::SYS_unshare, libc::SYS_setns, libc::SYS_bpf, libc::SYS_io_uring_setup, libc::SYS_personality] {
            assert_eq!(run(nr, 0), eperm, "syscall {nr}");
        }
        for nr in [libc::SYS_read, libc::SYS_write, libc::SYS_openat, libc::SYS_ioctl, libc::SYS_mmap, libc::SYS_futex, libc::SYS_connect, libc::SYS_accept4, libc::SYS_exit_group] {
            assert_eq!(run(nr, 0), RET_ALLOW, "syscall {nr}");
        }
        assert_eq!(run(libc::SYS_clone3, 0), RET_ERRNO | libc::ENOSYS as u32);
        // A thread (CLONE_VM|CLONE_FS|CLONE_FILES|CLONE_SIGHAND|CLONE_THREAD|...)
        assert_eq!(run(libc::SYS_clone, 0x003d_0f00), RET_ALLOW);
        assert_eq!(run(libc::SYS_clone, 0x003d_0f00 | libc::CLONE_NEWUSER as u32), eperm);
        assert_eq!(run(libc::SYS_clone, libc::CLONE_NEWNS as u32), eperm);
        // Another process: as `fork` makes one, as `vfork` does, and one that shares all
        // but being a thread.
        for flags in [libc::SIGCHLD, libc::CLONE_VM | libc::CLONE_VFORK | libc::SIGCHLD, 0x003d_0f00 & !libc::CLONE_THREAD] {
            assert_eq!(run(libc::SYS_clone, flags as u32), eperm, "{flags:#x}");
        }
        #[cfg(target_arch = "x86_64")]
        for nr in [libc::SYS_fork, libc::SYS_vfork] {
            assert_eq!(run(nr, 0), eperm, "syscall {nr}");
        }
        // What tells a call apart from the next jumps over what is between: the calls
        // nearest a refusal, and one of the refused at each end of their list.
        for nr in [libc::SYS_bind, libc::SYS_listen, libc::SYS_sendmsg, libc::SYS_getpid] {
            assert_eq!(run(nr, libc::AF_INET as u32), RET_ALLOW, "syscall {nr}");
        }
        for nr in [libc::SYS_socket, libc::SYS_socketpair] {
            let made = |kind: libc::c_int| run_filter(&f, ARCH, nr as u32, [libc::AF_UNIX as u32, kind as u32]);
            for flags in [0, libc::SOCK_CLOEXEC, libc::SOCK_NONBLOCK, libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK] {
                for kind in [libc::SOCK_STREAM, libc::SOCK_SEQPACKET] {
                    assert_eq!(made(kind | flags), RET_ALLOW, "{nr}: {kind} {flags:#x}");
                }
                // (`SOCK_RAW` is a datagram one of `AF_UNIX`.)
                for kind in [libc::SOCK_DGRAM, libc::SOCK_RAW, 0] {
                    assert_eq!(made(kind | flags), eperm, "{nr}: {kind} {flags:#x}");
                }
            }
        }
        for family in [libc::AF_INET, libc::AF_INET6, libc::AF_NETLINK, libc::AF_PACKET, libc::AF_VSOCK] {
            assert_eq!(run(libc::SYS_socket, family as u32), RET_ERRNO | libc::EAFNOSUPPORT as u32);
            assert_eq!(run(libc::SYS_socketpair, family as u32), RET_ERRNO | libc::EAFNOSUPPORT as u32);
        }
        #[cfg(target_arch = "x86_64")]
        assert_eq!(run(libc::SYS_read | 0x4000_0000, 0), RET_KILL_PROCESS);
    }

    #[cfg(unix)]
    #[test]
    fn the_profile_names_only_what_it_is_given_and_quotes_it() {
        let reach = super::Reach { read_files: vec!["/a/k\"ernel".into()], write_dirs: vec!["/i n\\st".into()], ..super::Reach::default() };
        let p = super::seatbelt::profile(&reach);
        assert!(p.contains("(deny default)"));
        assert!(p.contains(r#"(literal "/a/k\"ernel")"#), "{p}");
        assert!(p.contains(r#"(subpath "/i n\\st")"#), "{p}");
        assert!(!p.contains("process-exec"));
        assert!(!p.contains("network-outbound"));
    }

    /// The VM's own folder is held to plain files and sockets, but for the share in it,
    /// which is not to be moved away; a share elsewhere, and one only named alike, are
    /// left as they are. No rule follows that allows a write again.
    #[cfg(unix)]
    #[test]
    fn the_profile_holds_the_vms_own_folder_to_plain_files() {
        let reach = super::Reach {
            write_dirs: ["/vm", "/vm/tmp", "/work", "/vm2"].map(Into::into).to_vec(),
            read_dirs: vec!["/read".into()],
            shares: ["/vm/tmp", "/work", "/vm2", "/read"].map(Into::into).to_vec(),
            ..super::Reach::default()
        };
        let p = super::seatbelt::profile(&reach);
        let refused: Vec<&str> = p.lines().skip_while(|line| !line.starts_with("(deny file-write")).collect();
        assert_eq!(
            refused,
            [
                r#"(deny file-write-create (require-all (subpath "/vm") (require-not (subpath "/vm/tmp")) (require-not (require-any (vnode-type REGULAR-FILE) (vnode-type SOCKET)))))"#,
                r#"(deny file-write-unlink (require-all (subpath "/vm") (require-not (subpath "/vm/tmp")) (vnode-type DIRECTORY)))"#,
                r#"(deny file-write-unlink (literal "/vm/tmp"))"#,
            ],
            "{p}"
        );
        // For a look at what the system makes of it, on a Mac.
        if let Some(at) = std::env::var_os("PILL_SEATBELT_OUT") {
            std::fs::write(at, &p).unwrap();
        }
    }
}
