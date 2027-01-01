//! Linux's confinement, as system calls alone: Landlock for files, programs
//! and TCP ports, seccomp for sockets and what could leave the sandbox, and a
//! user and network namespace where the kernel allows one. Made ready in the
//! parent ([`Plan`], [`ChildPlan`], [`Held`]), applied in the child between
//! fork and exec ([`enter`], [`enter_held`]) on data made before the fork.
//!
//! What holds an integration's run, a reader or a probe (the node's) and a
//! channel plugin (the hub's `pill-plugin`): one filter and one ruleset
//! builder for all of them.

use std::ffi::{CStr, CString};
use std::os::fd::{AsRawFd, BorrowedFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use super::ConfinementPolicy;

const CREATE_RULESET_VERSION: u32 = 1;
const RULE_PATH_BENEATH: u32 = 1;
const RULE_NET_PORT: u32 = 2;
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
/// What a rule on a file (not a folder) may hold.
const FILE_RIGHTS: u64 = EXECUTE | WRITE_FILE | READ_FILE | TRUNCATE | IOCTL_DEV;
/// Read, never run.
const READ_DATA: u64 = READ_FILE | READ_DIR;
/// Everything a folder's owner does in it but running programs and
/// making device nodes.
const WRITE_NO_EXEC: u64 = READ_DATA | WRITE_FILE | REMOVE_DIR | REMOVE_FILE | MAKE_DIR | MAKE_REG | MAKE_SOCK | MAKE_FIFO | MAKE_SYM | REFER | TRUNCATE;

/// The system's own folders, read and never run from (no shared `bin`:
/// a loader given `/usr/bin/ssh` cannot read it), and the few files of
/// `/proc` a runtime reads to count its processors. Homebrew on Linux
/// by its parts, never its `bin`: its `lib` links into its `Cellar`,
/// which is read whole (Landlock cannot take a keg's `bin` back out).
pub const SYSTEM: &[&str] = &[
    "/usr/lib", "/usr/lib32", "/usr/lib64", "/usr/libx32", "/usr/share", "/usr/local/lib", "/usr/local/share", "/lib", "/lib32", "/lib64", "/libx32", "/etc", "/opt", "/nix/store", "/snap", "/home/linuxbrew/.linuxbrew/lib", "/home/linuxbrew/.linuxbrew/share", "/home/linuxbrew/.linuxbrew/etc", "/home/linuxbrew/.linuxbrew/Cellar", "/run/systemd/resolve",
    "/sys/devices/system/cpu", "/sys/fs/cgroup", "/proc/cpuinfo", "/proc/stat",
];
/// The system's folders, whole, read and run from, and the few files of
/// `/proc` and `/sys` a runtime sizes itself by: what a program that may run
/// any other of the system's needs. Never another process's `/proc` entry,
/// nor any home.
pub const SYSTEM_RUN: &[&str] = &[
    "/usr", "/bin", "/sbin", "/lib", "/lib32", "/lib64", "/libx32", "/etc", "/opt", "/nix/store", "/run/current-system", "/snap", "/home/linuxbrew/.linuxbrew",
    "/proc/cpuinfo", "/proc/stat", "/proc/meminfo", "/proc/filesystems", "/proc/loadavg", "/proc/uptime", "/proc/version", "/proc/sys/kernel/ngroups_max", "/proc/sys/kernel/osrelease", "/proc/sys/kernel/random",
    "/proc/sys/net/core/somaxconn", "/proc/sys/vm/overcommit_memory", "/sys/devices/system/cpu", "/sys/fs/cgroup",
];
/// The devices a program reads and writes: never the rest of `/dev`.
pub const DEVICES: &[&str] = &["/dev/null", "/dev/zero", "/dev/full", "/dev/tty", "/dev/random", "/dev/urandom"];
/// The devices a VMM reads and writes ([`held_vmm`]), as the VM helper's: never
/// the terminal the node may have been started from.
const VMM_DEVICES: &[&str] = &["/dev/null", "/dev/zero", "/dev/urandom"];
/// What a reader is given of its own process's `/proc` entry ([`reader_plan`]):
/// what a C library or a language's runtime asks as it starts. Never what it was
/// started with (`environ`, where a key may be, or `cmdline`), its memory, or
/// what it has open: a link to one of those is read as any file is, and a
/// program tells of a file it cannot make out.
const OWN_PROC: &[&CStr] = &[c"/proc/self/maps", c"/proc/self/status", c"/proc/self/stat", c"/proc/self/mountinfo", c"/proc/self/cgroup", c"/proc/self/limits", c"/proc/self/auxv"];
/// What a VMM never does in a folder it writes: run what is there, or put a link,
/// a folder, a pipe or a device where the node or a file server of the VM's looks
/// next, or move one of theirs away. It makes, writes and removes plain files, and
/// makes sockets.
const VMM_NEVER: u64 = EXECUTE | MAKE_SYM | MAKE_DIR | REMOVE_DIR | REFER | MAKE_FIFO | MAKE_CHAR | MAKE_BLOCK;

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

#[repr(C)]
struct NetPort {
    allowed_access: u64,
    port: u64,
}

/// One rule: what the child may do at `at`.
pub struct Rule {
    at: At,
    access: u64,
}

/// Where a rule holds.
enum At {
    /// A path, opened in the child.
    Path(CString),
    /// A folder this keeps open itself, until the plan goes: its number is
    /// never another file's by the time the child is started.
    Held(OwnedFd),
}

/// A Landlock ruleset, made ready before the fork.
pub struct Plan {
    fs: u64,
    net: u64,
    scoped: u64,
    size: usize,
    rules: Vec<Rule>,
    /// The ports it may connect to (the proxy's alone).
    connect: Vec<u64>,
}

/// The Landlock ABI this kernel speaks, 0 when it has none.
pub fn abi() -> i64 {
    // SAFETY: the version query takes no attribute.
    let abi = unsafe { libc::syscall(libc::SYS_landlock_create_ruleset, std::ptr::null::<RulesetAttr>(), 0usize, CREATE_RULESET_VERSION) };
    abi.max(0)
}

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

fn rule(path: &Path, access: u64, handled: u64) -> Result<Rule, String> {
    let is_dir = std::fs::metadata(path).map(|meta| meta.is_dir()).unwrap_or(false);
    let access = access & handled & if is_dir { u64::MAX } else { FILE_RIGHTS };
    let path = CString::new(path.as_os_str().as_bytes()).map_err(|_| format!("{} has a NUL in it", path.display()))?;
    Ok(Rule { at: At::Path(path), access })
}

/// The ruleset for `policy`: the system's folders ([`SYSTEM`]) and the
/// program's read, never run; its own folders written, never run from; only
/// `exec_files` and `exec_dirs` run; its own process's `/proc` entry read;
/// TCP connections to `policy.proxy_port` alone (ABI 4: none at all without
/// one, nothing bound); no abstract socket or signal outside it (ABI 6). On
/// a kernel that speaks `abi` ([`abi`]), at least 1.
pub fn run_plan(policy: &ConfinementPolicy, abi: i64) -> Result<Plan, String> {
    let fs = handled_fs(abi);
    let net_rights = if abi >= 4 { NET_BIND_TCP | NET_CONNECT_TCP } else { 0 };
    let scoped = if abi >= 6 { SCOPE_ABSTRACT_UNIX | SCOPE_SIGNAL } else { 0 };
    let size = match abi {
        1..=3 => 8,
        4 | 5 => 16,
        _ => std::mem::size_of::<RulesetAttr>(),
    };
    let mut rules = Vec::new();
    // Read, never under (or above) a shared `bin`.
    let read = policy.read.iter().filter(|dir| !policy.no_read.iter().any(|bin| bin.starts_with(dir))).cloned();
    for path in SYSTEM.iter().map(PathBuf::from).chain(read).filter(|path| path.exists()) {
        rules.push(rule(&path, READ_DATA, fs)?);
    }
    for path in DEVICES.iter().map(Path::new).filter(|path| path.exists()) {
        rules.push(rule(path, READ_FILE | WRITE_FILE, fs)?);
    }
    for path in policy.write.iter().filter(|path| path.exists()) {
        rules.push(rule(path, WRITE_NO_EXEC, fs)?);
    }
    for path in policy.exec_files.iter().filter(|path| path.exists()) {
        rules.push(rule(path, READ_FILE | EXECUTE, fs)?);
    }
    for path in policy.exec_dirs.iter().filter(|path| path.exists()) {
        rules.push(rule(path, READ_DATA | EXECUTE, fs)?);
    }
    // Opened in the child, so it is the child's own.
    rules.push(Rule { at: At::Path(c"/proc/self".into()), access: READ_DATA & fs });
    let connect = if net_rights != 0 { policy.proxy_port.map(u64::from).into_iter().collect() } else { Vec::new() };
    Ok(Plan { fs, net: net_rights, scoped, size, rules, connect })
}

/// Applies `plan` to the calling process, for good: only system calls,
/// so it may run between fork and exec. A path gone since the plan was
/// made is left out (fewer rights, never more).
pub fn apply(plan: &Plan) -> std::io::Result<()> {
    let attr = RulesetAttr { handled_access_fs: plan.fs, handled_access_net: plan.net, scoped: plan.scoped };
    // SAFETY: the attribute is read by the kernel during the call, `size` bytes of it.
    let ruleset = unsafe { libc::syscall(libc::SYS_landlock_create_ruleset, &attr as *const RulesetAttr, plan.size, 0u32) };
    if ruleset < 0 {
        return Err(std::io::Error::last_os_error());
    }
    let ruleset = ruleset as i32;
    let close = |fd: i32| {
        // SAFETY: closing a descriptor this function opened.
        unsafe { libc::close(fd) };
    };
    for rule in &plan.rules {
        let (fd, ours) = match &rule.at {
            At::Held(folder) => (folder.as_raw_fd(), false),
            // SAFETY: open(2) of a NUL-terminated path made before the fork.
            At::Path(path) => (unsafe { libc::open(path.as_ptr(), libc::O_PATH | libc::O_CLOEXEC) }, true),
        };
        if fd < 0 {
            continue;
        }
        let beneath = PathBeneath { allowed_access: rule.access, parent_fd: fd };
        // SAFETY: a path-beneath rule read by the kernel during the call.
        let rc = unsafe { libc::syscall(libc::SYS_landlock_add_rule, ruleset, RULE_PATH_BENEATH, &beneath as *const PathBeneath, 0u32) };
        let err = std::io::Error::last_os_error();
        if ours {
            close(fd);
        }
        if rc != 0 {
            close(ruleset);
            return Err(err);
        }
    }
    for port in &plan.connect {
        let rule = NetPort { allowed_access: NET_CONNECT_TCP, port: *port };
        // SAFETY: a net-port rule read by the kernel during the call.
        let rc = unsafe { libc::syscall(libc::SYS_landlock_add_rule, ruleset, RULE_NET_PORT, &rule as *const NetPort, 0u32) };
        if rc != 0 {
            let err = std::io::Error::last_os_error();
            close(ruleset);
            return Err(err);
        }
    }
    // SAFETY: prctl and landlock_restrict_self on this process, with the
    // ruleset made above.
    let restricted = unsafe {
        if libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0 || libc::syscall(libc::SYS_landlock_restrict_self, ruleset, 0u32) != 0 {
            Err(std::io::Error::last_os_error())
        } else {
            Ok(())
        }
    };
    close(ruleset);
    restricted
}

// seccomp (linux/seccomp.h, linux/filter.h, linux/audit.h), as the VM
// helper's (`vm/krun/src/confine.rs`).
const SECCOMP_SET_MODE_FILTER: u32 = 1;
pub const RET_KILL_PROCESS: u32 = 0x8000_0000;
pub const RET_ERRNO: u32 = 0x0005_0000;
pub const RET_ALLOW: u32 = 0x7fff_0000;
const LD_W_ABS: u16 = 0x20;
const ALU_AND_K: u16 = 0x54;
const JEQ_K: u16 = 0x15;
const JSET_K: u16 = 0x45;
const RET_K: u16 = 0x06;
#[cfg(target_arch = "x86_64")]
pub const ARCH: u32 = 0xc000_003e;
#[cfg(target_arch = "aarch64")]
pub const ARCH: u32 = 0xc000_00b7;
/// seccomp_data: nr at 0, arch at 4, each argument's low half at 16 + 8n.
const NR: u32 = 0;
const ARCH_AT: u32 = 4;
const ARG0: u32 = 16;
const ARG1: u32 = 24;
const ARG2: u32 = 32;
const ARG3: u32 = 40;
const CLONE_NEW: u32 = 0x7e02_0080;
const CLONE_THREAD: u32 = libc::CLONE_THREAD as u32;
/// `SOCK_TYPE_MASK`: a socket's type without `SOCK_NONBLOCK`/`SOCK_CLOEXEC`.
const SOCK_TYPE_MASK: u32 = 0xf;
/// `TCP_ULP`: attaches an upper-layer protocol to a TCP socket (kTLS,
/// espintcp), or a ULP that changes a socket's protocol after `socket()`
/// (such as SMC's fallback via `kernel_connect()` without an LSM hook).
pub const TCP_ULP: u32 = libc::TCP_ULP as u32;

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

/// System calls a proxied run never makes: refused with EPERM.
///
/// `listen`/`accept`/`accept4`: a proxied CLI only ever connects out (to
/// its proxy); it serves nothing. A `listen()` without `bind()` autobinds
/// an ephemeral port, which Landlock's `BIND_TCP` never sees; in a
/// namespace of its own before Landlock ABI 4 a bind is not held at all.
/// The proxy's own listener in a namespace is made before the filter
/// ([`enter`]) and accepted by its parent, outside it.
#[cfg(all(target_arch = "aarch64", target_env = "musl"))]
const SYS_KEXEC_FILE_LOAD: libc::c_long = 294;
#[cfg(not(all(target_arch = "aarch64", target_env = "musl")))]
const SYS_KEXEC_FILE_LOAD: libc::c_long = libc::SYS_kexec_file_load;

fn refused() -> Vec<libc::c_long> {
    #[cfg_attr(not(target_arch = "x86_64"), allow(unused_mut))]
    let mut nrs = vec![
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
        libc::SYS_listen,
        libc::SYS_accept,
        libc::SYS_accept4,
    ];
    #[cfg(target_arch = "x86_64")]
    nrs.extend([libc::SYS_iopl, libc::SYS_ioperm, libc::SYS_modify_ldt, libc::SYS_uselib]);
    nrs
}

/// A filter written with labels; every jump forward, resolved at the end.
struct Asm {
    code: Vec<Insn>,
    jumps: Vec<(usize, &'static str, bool)>,
    labels: Vec<(&'static str, usize)>,
}

impl Asm {
    fn op(&mut self, code: u16, k: u32) {
        self.code.push(Insn { code, jt: 0, jf: 0, k });
    }
    /// A conditional jump to `to` when it holds (`when_true`), else on.
    fn jump(&mut self, code: u16, k: u32, to: &'static str, when_true: bool) {
        self.jumps.push((self.code.len(), to, when_true));
        self.code.push(Insn { code, jt: 0, jf: 0, k });
    }
    fn label(&mut self, name: &'static str) {
        self.labels.push((name, self.code.len()));
    }
    fn done(mut self) -> Vec<Insn> {
        for (at, to, when_true) in self.jumps {
            let target = self.labels.iter().find(|(name, _)| *name == to).map(|(_, at)| *at).expect("a label jumped to");
            let offset = u8::try_from(target - at - 1).expect("a jump of at most 255");
            if when_true {
                self.code[at].jt = offset;
            } else {
                self.code[at].jf = offset;
            }
        }
        self.code
    }
}

/// The filter. In order:
///   not this architecture (or x32)          -> kill
///   a refused call                           -> EPERM (listen/accept/accept4 among them)
///   clone3                                   -> ENOSYS (glibc then uses clone)
///   clone with a CLONE_NEW* flag             -> EPERM (a VMM's: any but a thread's, [`vmm_filter`])
///   socket: AF_INET/AF_INET6 TCP stream      -> allowed
///           AF_INET/AF_INET6 anything else   -> EPERM (UDP, raw, SCTP, MPTCP)
///           any other family                 -> EAFNOSUPPORT (AF_UNIX, netlink, packet, vsock)
///   socketpair not AF_UNIX                   -> EAFNOSUPPORT
///   socketpair AF_UNIX not stream/seqpacket  -> EPERM (a datagram pair)
///   sendto/sendmsg/sendmmsg with MSG_FASTOPEN -> EOPNOTSUPP (implicit connect bypasses Landlock on unpatched kernels)
///   setsockopt(SOL_TCP, TCP_ULP)             -> EPERM (no kTLS/ULP attached to a socket)
///   anything else                            -> allowed
pub fn filter() -> Vec<Insn> {
    assemble(&refused(), Sockets::Proxied)
}

/// A reader's filter ([`held_reader`]): the calls a proxied run never
/// makes refused too, but a server of its own (`listen`); and of sockets
/// the internet's and netlink's (a resolver lists its addresses through
/// it) alone, so none to a path (`hub.sock`).
pub fn reader_filter() -> Vec<Insn> {
    let calls: Vec<libc::c_long> = refused().into_iter().filter(|nr| ![libc::SYS_listen, libc::SYS_accept, libc::SYS_accept4].contains(nr)).collect();
    assemble(&calls, Sockets::Internet)
}

/// A confined browser's filter ([`enter_browser`]), and no other run's: the
/// calls a proxied run never makes refused too, but a server of its own
/// (`listen`, `accept`), which its service and its debugging port are. Its
/// sockets are TCP's and, for its service and its own processes, `AF_UNIX`
/// stream and seqpacket ones; every other kind as [`filter`] says.
///
/// Neither seccomp (it sees no address) nor Landlock (it holds no connection
/// to a socket by its path before ABI 9, Linux 7.1) keeps such a socket from
/// one of the machine's (`hub.sock`, Docker's, an SSH agent's). What does is
/// [`View`]: none of them is in what the run sees. So this filter is only
/// ever applied with one, and in a network namespace of its own
/// ([`enter_browser`] alone applies it).
///
/// Nor does it act on a process that is not its own. A signal to one is held
/// by Landlock ([`BROWSER_ABI`]); a limit put on one (`prlimit64`, which ends
/// it as surely), its priority and its place among the processors are held by
/// nothing but the user, who is the same. So each is let through for the
/// caller alone, by the `0` that names it.
pub fn browser_filter() -> Vec<Insn> {
    let mut calls: Vec<libc::c_long> = refused().into_iter().filter(|nr| ![libc::SYS_listen, libc::SYS_accept, libc::SYS_accept4].contains(nr)).collect();
    calls.extend([libc::SYS_pidfd_open, libc::SYS_pidfd_send_signal, SYS_PROCESS_MRELEASE, libc::SYS_kcmp, libc::SYS_migrate_pages, libc::SYS_move_pages]);
    assemble(&calls, Sockets::Browser)
}

/// A VMM's filter ([`held_vmm`]) on a kernel that speaks Landlock `abi`, under
/// the one it puts on itself: the calls a proxied run never makes refused too, but
/// a server of its own (`listen`, `accept`), which its API and vsock sockets are.
/// Its sockets are `AF_UNIX` stream and seqpacket ones, so it reaches no network,
/// whatever Landlock holds of TCP and though it holds nothing of UDP; `io_uring`,
/// which makes sockets no filter sees, is refused with the rest (cloud-hypervisor
/// then does its disk I/O by `aio`). Before ABI 3 `truncate(2)` by a path is
/// refused, which Landlock does not hold then.
///
/// It makes threads and no other process, by any call there is: whoever ends it
/// ends one process, and waits for that one alone, so a child would go on
/// writing the VM's disk and folder after. It may still run another program in
/// its own place, as a wrapper that sets it up does; one that starts a program
/// beside itself does not work.
fn vmm_filter(abi: i64) -> Vec<Insn> {
    let mut calls: Vec<libc::c_long> = refused().into_iter().filter(|nr| ![libc::SYS_listen, libc::SYS_accept, libc::SYS_accept4].contains(nr)).collect();
    if abi < HELD_ABI {
        calls.push(libc::SYS_truncate);
    }
    // Calls of their own there; elsewhere there is `clone` alone, which
    // `assemble` holds to threads.
    #[cfg(target_arch = "x86_64")]
    calls.extend([libc::SYS_fork, libc::SYS_vfork]);
    assemble(&calls, Sockets::Unix)
}

/// `process_mrelease` (Linux 5.15): one number on every architecture, not
/// named by every C library's bindings.
const SYS_PROCESS_MRELEASE: libc::c_long = 448;
/// `PRIO_PROCESS` (sys/resource.h), of another type in each C library.
const PRIO_PROCESS: u32 = 0;
/// `IOPRIO_WHO_PROCESS` (linux/ioprio.h).
const IOPRIO_WHO_PROCESS: u32 = 1;

/// The sockets a filter lets a run make.
#[derive(Clone, Copy, PartialEq)]
enum Sockets {
    /// TCP alone, to its proxy ([`filter`]).
    Proxied,
    /// Any of the internet's, and netlink's ([`reader_filter`]).
    Internet,
    /// TCP, and `AF_UNIX` stream and seqpacket ones ([`browser_filter`]).
    Browser,
    /// `AF_UNIX` stream and seqpacket ones alone ([`vmm_filter`]).
    Unix,
}

fn assemble(refused: &[libc::c_long], sockets: Sockets) -> Vec<Insn> {
    let mut a = Asm { code: Vec::new(), jumps: Vec::new(), labels: Vec::new() };
    a.op(LD_W_ABS, ARCH_AT);
    a.jump(JEQ_K, ARCH, "kill", false);
    a.op(LD_W_ABS, NR);
    #[cfg(target_arch = "x86_64")]
    a.jump(JSET_K, 0x4000_0000, "kill", true);
    for nr in refused {
        a.jump(JEQ_K, *nr as u32, "eperm", true);
    }
    a.jump(JEQ_K, libc::SYS_clone3 as u32, "enosys", true);
    a.jump(JEQ_K, libc::SYS_clone as u32, "clone", true);
    a.jump(JEQ_K, libc::SYS_socket as u32, "socket", true);
    a.jump(JEQ_K, libc::SYS_socketpair as u32, "socketpair", true);
    if matches!(sockets, Sockets::Proxied | Sockets::Browser) {
        a.jump(JEQ_K, libc::SYS_sendto as u32, "fastopen_arg3", true);
        a.jump(JEQ_K, libc::SYS_sendmmsg as u32, "fastopen_arg3", true);
        a.jump(JEQ_K, libc::SYS_sendmsg as u32, "fastopen_arg2", true);
        a.jump(JEQ_K, libc::SYS_setsockopt as u32, "setsockopt", true);
    }
    if sockets == Sockets::Browser {
        for nr in [libc::SYS_prlimit64, libc::SYS_sched_setaffinity, libc::SYS_sched_setscheduler, libc::SYS_sched_setparam, libc::SYS_sched_setattr] {
            a.jump(JEQ_K, nr as u32, "itself_arg0", true);
        }
        a.jump(JEQ_K, libc::SYS_setpriority as u32, "setpriority", true);
        a.jump(JEQ_K, libc::SYS_ioprio_set as u32, "ioprio_set", true);
    }
    a.op(RET_K, RET_ALLOW);
    if sockets == Sockets::Browser {
        // Whose it is first (a process, never a group's or a user's), then
        // which: `0` is the caller. Each an `int`, so its low half alone.
        a.label("setpriority");
        a.op(LD_W_ABS, ARG0);
        a.jump(JEQ_K, PRIO_PROCESS, "itself_arg1", true);
        a.op(RET_K, RET_ERRNO | libc::EPERM as u32);
        a.label("ioprio_set");
        a.op(LD_W_ABS, ARG0);
        a.jump(JEQ_K, IOPRIO_WHO_PROCESS, "itself_arg1", true);
        a.op(RET_K, RET_ERRNO | libc::EPERM as u32);
        a.label("itself_arg1");
        a.op(LD_W_ABS, ARG1);
        a.jump(JEQ_K, 0, "allow", true);
        a.op(RET_K, RET_ERRNO | libc::EPERM as u32);
        a.label("itself_arg0");
        a.op(LD_W_ABS, ARG0);
        a.jump(JEQ_K, 0, "allow", true);
        a.op(RET_K, RET_ERRNO | libc::EPERM as u32);
    }
    a.label("clone");
    a.op(LD_W_ABS, ARG0);
    a.jump(JSET_K, CLONE_NEW, "eperm", true);
    if sockets == Sockets::Unix {
        a.jump(JSET_K, CLONE_THREAD, "eperm", false);
    }
    a.op(RET_K, RET_ALLOW);
    a.label("socket");
    a.op(LD_W_ABS, ARG0);
    let inet = if sockets == Sockets::Internet { "allow" } else { "inet" };
    if sockets != Sockets::Unix {
        a.jump(JEQ_K, libc::AF_INET as u32, inet, true);
        a.jump(JEQ_K, libc::AF_INET6 as u32, inet, true);
    }
    if sockets == Sockets::Internet {
        a.jump(JEQ_K, libc::AF_NETLINK as u32, "allow", true);
    }
    // Held to the kinds a pair of them is: never a datagram one.
    if matches!(sockets, Sockets::Browser | Sockets::Unix) {
        a.jump(JEQ_K, libc::AF_UNIX as u32, "unixpair", true);
    }
    a.op(RET_K, RET_ERRNO | libc::EAFNOSUPPORT as u32);
    a.label("inet");
    a.op(LD_W_ABS, ARG1);
    a.op(ALU_AND_K, SOCK_TYPE_MASK);
    a.jump(JEQ_K, libc::SOCK_STREAM as u32, "eperm", false);
    a.op(LD_W_ABS, ARG2);
    a.jump(JEQ_K, 0, "allow", true);
    a.jump(JEQ_K, libc::IPPROTO_TCP as u32, "allow", true);
    a.op(RET_K, RET_ERRNO | libc::EPERM as u32);
    a.label("socketpair");
    a.op(LD_W_ABS, ARG0);
    a.jump(JEQ_K, libc::AF_UNIX as u32, "unixpair", true);
    a.op(RET_K, RET_ERRNO | libc::EAFNOSUPPORT as u32);
    // A datagram pair could `sendto()` any pathname socket on the host
    // (Landlock mediates no UNIX send): stream and seqpacket alone,
    // which answer an addressed send with EISCONN or drop its address.
    a.label("unixpair");
    a.op(LD_W_ABS, ARG1);
    a.op(ALU_AND_K, SOCK_TYPE_MASK);
    a.jump(JEQ_K, libc::SOCK_STREAM as u32, "allow", true);
    a.jump(JEQ_K, libc::SOCK_SEQPACKET as u32, "allow", true);
    a.op(RET_K, RET_ERRNO | libc::EPERM as u32);
    // Linux kernels prior to the Landlock TFO fix (7.2-rc4 / 6.18.54 / 6.12.112)
    // perform an implicit connect inside `tcp_sendmsg_fastopen()` without
    // invoking `security_socket_connect()`, bypassing `Net::LandlockTcp`.
    // Rejecting `MSG_FASTOPEN` with EOPNOTSUPP closes the bypass on all kernels
    // and lets clients fall back to `connect(2)`, which Landlock mediates.
    a.label("fastopen_arg3");
    a.op(LD_W_ABS, ARG3);
    a.jump(JSET_K, libc::MSG_FASTOPEN as u32, "eopnotsupp", true);
    a.op(RET_K, RET_ALLOW);
    a.label("fastopen_arg2");
    a.op(LD_W_ABS, ARG2);
    a.jump(JSET_K, libc::MSG_FASTOPEN as u32, "eopnotsupp", true);
    a.op(RET_K, RET_ALLOW);
    // Defense in depth: a ULP (kTLS, espintcp) moves a socket's sends and
    // receives into other kernel code, and one may change a socket's
    // protocol after `socket()` (such as SMC's fallback via
    // `kernel_connect()` without an LSM hook); a proxied run needs none. `level`
    // and `optname` are `int`s, so their arguments' low halves alone.
    a.label("setsockopt");
    a.op(LD_W_ABS, ARG1);
    a.jump(JEQ_K, libc::IPPROTO_TCP as u32, "allow", false);
    a.op(LD_W_ABS, ARG2);
    a.jump(JEQ_K, TCP_ULP, "eperm", true);
    a.op(RET_K, RET_ALLOW);
    a.label("allow");
    a.op(RET_K, RET_ALLOW);
    a.label("enosys");
    a.op(RET_K, RET_ERRNO | libc::ENOSYS as u32);
    a.label("eopnotsupp");
    a.op(RET_K, RET_ERRNO | libc::EOPNOTSUPP as u32);
    a.label("eperm");
    a.op(RET_K, RET_ERRNO | libc::EPERM as u32);
    a.label("kill");
    a.op(RET_K, RET_KILL_PROCESS);
    a.done()
}

fn seccomp(filter: &[Insn]) -> std::io::Result<()> {
    let prog = Prog { len: filter.len() as u16, filter: filter.as_ptr() };
    // SAFETY: the program is read by the kernel during the call; no_new_privs
    // is set by Landlock's apply already, and again here in case.
    unsafe {
        libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0);
        if libc::syscall(libc::SYS_seccomp, SECCOMP_SET_MODE_FILTER, 0u32, &prog as *const Prog) != 0 {
            return Err(std::io::Error::last_os_error());
        }
    }
    Ok(())
}

#[doc(hidden)]
pub fn run_filter(filter: &[Insn], arch: u32, nr: u32, args: [u32; 4]) -> u32 {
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
                    ARG2 => args[2],
                    ARG3 => args[3],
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

/// A user and network namespace of the run's own, as made in the child.
pub struct UserNs {
    uid_map: Vec<u8>,
    gid_map: Vec<u8>,
    /// The proxy's port on its own loopback, and the socket its
    /// listening socket goes back to the parent on.
    listen: Option<(u16, RawFd)>,
}

impl UserNs {
    /// One with the caller's own ids mapped in it. `listen`: the port on its
    /// loopback a proxy listens on, and the descriptor that listening socket
    /// is sent back on ([`received_listener`]), open until the child ran.
    pub fn new(listen: Option<(u16, RawFd)>) -> UserNs {
        let (uid_map, gid_map) = maps();
        UserNs { uid_map, gid_map, listen }
    }
}

/// Everything the child applies to itself before it runs its program.
pub struct ChildPlan {
    pub landlock: Plan,
    pub filter: Vec<Insn>,
    pub userns: Option<UserNs>,
}

fn maps() -> (Vec<u8>, Vec<u8>) {
    // SAFETY: getuid and getgid cannot fail.
    let (uid, gid) = unsafe { (libc::getuid(), libc::getgid()) };
    (format!("{uid} {uid} 1\n").into_bytes(), format!("{gid} {gid} 1\n").into_bytes())
}

fn check(rc: libc::c_int) -> std::io::Result<()> {
    if rc < 0 { Err(std::io::Error::last_os_error()) } else { Ok(()) }
}

/// Writes `bytes` to the file at `path` (NUL-terminated): system calls alone.
fn write_file(path: &std::ffi::CStr, bytes: &[u8]) -> std::io::Result<()> {
    // SAFETY: open(2), write(2) and close(2) of a static path and bytes made before the fork.
    unsafe {
        let fd = libc::open(path.as_ptr(), libc::O_WRONLY | libc::O_CLOEXEC);
        check(fd)?;
        let wrote = libc::write(fd, bytes.as_ptr().cast(), bytes.len());
        let err = std::io::Error::last_os_error();
        libc::close(fd);
        if wrote != bytes.len() as isize {
            return Err(err);
        }
    }
    Ok(())
}

/// `ifreq` as `SIOCGIFFLAGS` reads it: a name and its flags.
#[repr(C)]
struct IfFlags {
    name: [u8; 16],
    flags: libc::c_short,
    _rest: [u8; 22],
}

/// The namespace's own loopback, up.
fn loopback_up() -> std::io::Result<()> {
    // SAFETY: a socket, two ioctls on a struct on the stack, and close.
    unsafe {
        let fd = libc::socket(libc::AF_INET, libc::SOCK_DGRAM | libc::SOCK_CLOEXEC, 0);
        check(fd)?;
        let mut ifr = IfFlags { name: [0; 16], flags: 0, _rest: [0; 22] };
        ifr.name[..2].copy_from_slice(b"lo");
        let mut rc = libc::ioctl(fd, libc::SIOCGIFFLAGS as _, &mut ifr as *mut IfFlags);
        if rc == 0 {
            ifr.flags |= libc::IFF_UP as libc::c_short;
            rc = libc::ioctl(fd, libc::SIOCSIFFLAGS as _, &mut ifr as *mut IfFlags);
        }
        let err = std::io::Error::last_os_error();
        libc::close(fd);
        if rc != 0 {
            return Err(err);
        }
    }
    Ok(())
}

/// A user and network namespace, the caller's own ids mapped in it.
fn unshare_net(uid_map: &[u8], gid_map: &[u8]) -> std::io::Result<()> {
    // SAFETY: unshare(2) of this (single-threaded, forked) process.
    check(unsafe { libc::unshare(libc::CLONE_NEWUSER | libc::CLONE_NEWNET) })?;
    map_ids(uid_map, gid_map)
}

/// The caller's own ids, mapped in the user namespace it has just been given.
fn map_ids(uid_map: &[u8], gid_map: &[u8]) -> std::io::Result<()> {
    write_file(c"/proc/self/setgroups", b"deny")?;
    write_file(c"/proc/self/uid_map", uid_map)?;
    write_file(c"/proc/self/gid_map", gid_map)
}

/// The proxy's listening socket on `127.0.0.1:port` in this namespace,
/// sent to the parent on `sock` without waiting (the kernel holds any
/// early connection in its backlog until the parent accepts), then closed
/// here with `sock`.
fn listen_and_send(port: u16, sock: RawFd) -> std::io::Result<()> {
    // SAFETY: socket, bind, listen, sendmsg and close on data on the stack.
    unsafe {
        let ln = libc::socket(libc::AF_INET, libc::SOCK_STREAM | libc::SOCK_CLOEXEC, 0);
        check(ln)?;
        let addr = libc::sockaddr_in { sin_family: libc::AF_INET as libc::sa_family_t, sin_port: port.to_be(), sin_addr: libc::in_addr { s_addr: u32::from_be_bytes([127, 0, 0, 1]).to_be() }, sin_zero: [0; 8] };
        let mut rc = libc::bind(ln, (&addr as *const libc::sockaddr_in).cast(), std::mem::size_of::<libc::sockaddr_in>() as libc::socklen_t);
        if rc == 0 {
            rc = libc::listen(ln, 64);
        }
        if rc == 0 {
            let mut byte = [0u8; 1];
            let mut iov = libc::iovec { iov_base: byte.as_mut_ptr().cast(), iov_len: 1 };
            let mut space = [0u64; 4];
            let mut msg: libc::msghdr = std::mem::zeroed();
            msg.msg_iov = &mut iov;
            msg.msg_iovlen = 1;
            msg.msg_control = space.as_mut_ptr().cast();
            msg.msg_controllen = libc::CMSG_SPACE(std::mem::size_of::<libc::c_int>() as u32) as _;
            let cmsg = libc::CMSG_FIRSTHDR(&msg);
            (*cmsg).cmsg_level = libc::SOL_SOCKET;
            (*cmsg).cmsg_type = libc::SCM_RIGHTS;
            (*cmsg).cmsg_len = libc::CMSG_LEN(std::mem::size_of::<libc::c_int>() as u32) as _;
            std::ptr::write_unaligned(libc::CMSG_DATA(cmsg).cast::<libc::c_int>(), ln);
            rc = if libc::sendmsg(sock, &msg, libc::MSG_DONTWAIT | libc::MSG_NOSIGNAL) == 1 { 0 } else { -1 };
        }
        let err = std::io::Error::last_os_error();
        libc::close(ln);
        libc::close(sock);
        if rc != 0 {
            return Err(err);
        }
    }
    Ok(())
}

/// No capability left to gain on exec (a run as root keeps none), as far as this
/// process may say so: one with no `CAP_SETPCAP`, as root in a container may be, takes
/// nothing out of its bounding set. What it is refused here [`hold_none`] sees to.
fn drop_capabilities() {
    // SAFETY: prctl on this process; a capability it cannot drop (not
    // root, none to drop) is left as it is.
    unsafe {
        for cap in 0..64 {
            libc::prctl(libc::PR_CAPBSET_DROP, cap, 0, 0, 0);
        }
        libc::prctl(libc::PR_CAP_AMBIENT, libc::PR_CAP_AMBIENT_CLEAR_ALL, 0, 0, 0);
    }
}

/// `_LINUX_CAPABILITY_VERSION_3` (linux/capability.h).
const CAPABILITY_VERSION: u32 = 0x2008_0522;

/// Gives up every capability this thread has: none effective, permitted or
/// inheritable. It needs none to do so.
fn give_up_capabilities() -> std::io::Result<()> {
    // The version and the caller; then the three sets, in two halves.
    let (head, none) = ([CAPABILITY_VERSION, 0], [0u32; 6]);
    // SAFETY: capset(2) of this thread alone, reading the two.
    if unsafe { libc::syscall(libc::SYS_capset, head.as_ptr(), none.as_ptr()) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

/// The last of [`drop_capabilities`], once nothing before the program needs one: this
/// process has no capability, and nor has the program, root's though it be. With
/// `no_new_privs`, which is set here if it is not yet, an exec gives nothing that the
/// process did not have, whatever its bounding set still holds. An error where either
/// is refused, and the program never runs.
fn hold_none() -> std::io::Result<()> {
    // SAFETY: prctl(2) on this process.
    check(unsafe { libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) })?;
    give_up_capabilities()
}

/// Applies `plan` to this process between fork and exec: its namespace
/// (its loopback up and the proxy's socket sent to the parent), its
/// capabilities dropped, Landlock, then the seccomp filter. System
/// calls alone, on data made before the fork; any failure and the
/// program never runs.
pub fn enter(plan: &ChildPlan) -> std::io::Result<()> {
    if let Some(ns) = &plan.userns {
        unshare_net(&ns.uid_map, &ns.gid_map)?;
        if let Some((port, sock)) = ns.listen {
            loopback_up()?;
            listen_and_send(port, sock)?;
        }
    }
    drop_capabilities();
    apply(&plan.landlock)?;
    close_inherited()?;
    hold_none()?;
    seccomp(&plan.filter)
}

/// Every descriptor but stdio closed on exec: one the parent inherited
/// without `O_CLOEXEC` (an `AF_UNIX` one above all, or a file no path
/// rule holds once it is open) never reaches the program. Where the call
/// is refused (a container's own filter), each is marked by itself; when
/// that cannot be done either, an error, and the program never runs.
fn close_inherited() -> std::io::Result<()> {
    const CLOSE_RANGE_CLOEXEC: libc::c_uint = 1 << 2;
    // SAFETY: close_range(2) on this process's own descriptor table.
    if unsafe { libc::syscall(libc::SYS_close_range, 3 as libc::c_uint, libc::c_uint::MAX, CLOSE_RANGE_CLOEXEC) } == 0 {
        return Ok(());
    }
    cloexec_each()
}

/// The most descriptors [`cloexec_each`] goes through.
const DESCRIPTORS_MOST: libc::rlim_t = 1 << 20;

/// Every descriptor but stdio this process may have open marked to close
/// on exec, one at a time: system calls alone, so it may run between
/// fork and exec. An error where the limit on them is not known, or too
/// high to go through.
pub fn cloexec_each() -> std::io::Result<()> {
    // SAFETY: getrlimit into a struct on the stack; fcntl on this
    // process's own descriptors, one not open answered with EBADF.
    unsafe {
        let mut limit: libc::rlimit = std::mem::zeroed();
        check(libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit))?;
        if limit.rlim_cur > DESCRIPTORS_MOST {
            return Err(std::io::Error::from_raw_os_error(libc::EMFILE));
        }
        for fd in 3..limit.rlim_cur as libc::c_int {
            if libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) < 0 {
                let err = std::io::Error::last_os_error();
                if err.raw_os_error() != Some(libc::EBADF) {
                    return Err(err);
                }
            }
        }
    }
    Ok(())
}

/// The listening socket a child made in its own namespace, as it sent
/// it on `sock` before it ran its program.
pub fn received_listener(sock: &OwnedFd) -> std::io::Result<std::net::TcpListener> {
    let mut byte = [0u8; 1];
    let mut iov = libc::iovec { iov_base: byte.as_mut_ptr().cast(), iov_len: 1 };
    let mut space = [0u64; 4];
    // SAFETY: recvmsg into buffers on the stack; a descriptor received
    // is owned below.
    unsafe {
        let mut msg: libc::msghdr = std::mem::zeroed();
        msg.msg_iov = &mut iov;
        msg.msg_iovlen = 1;
        msg.msg_control = space.as_mut_ptr().cast();
        msg.msg_controllen = std::mem::size_of_val(&space) as _;
        if libc::recvmsg(sock.as_raw_fd(), &mut msg, libc::MSG_DONTWAIT | libc::MSG_CMSG_CLOEXEC) < 1 {
            return Err(std::io::Error::other("the run sent no listening socket"));
        }
        let cmsg = libc::CMSG_FIRSTHDR(&msg);
        if cmsg.is_null() || (*cmsg).cmsg_level != libc::SOL_SOCKET || (*cmsg).cmsg_type != libc::SCM_RIGHTS {
            return Err(std::io::Error::other("the run sent no listening socket"));
        }
        let fd = std::ptr::read_unaligned(libc::CMSG_DATA(cmsg).cast::<libc::c_int>());
        if fd < 0 {
            return Err(std::io::Error::other("the run sent no listening socket"));
        }
        Ok(std::net::TcpListener::from(OwnedFd::from_raw_fd(fd)))
    }
}

/// Whether this kernel gives an unprivileged process a user and
/// network namespace whose loopback it can bring up: tried once, in a
/// child forked for it alone.
pub fn userns_works() -> bool {
    static WORKS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *WORKS.get_or_init(|| {
        let (uid_map, gid_map) = maps();
        // SAFETY: the child makes system calls alone and leaves with
        // _exit; the parent waits for it by its pid.
        unsafe {
            match libc::fork() {
                -1 => false,
                0 => {
                    let ok = unshare_net(&uid_map, &gid_map).and_then(|()| loopback_up()).is_ok();
                    libc::_exit(if ok { 0 } else { 1 });
                }
                pid => {
                    let mut status = 0;
                    loop {
                        if libc::waitpid(pid, &mut status, 0) == pid {
                            break libc::WIFEXITED(status) && libc::WEXITSTATUS(status) == 0;
                        }
                        if std::io::Error::last_os_error().raw_os_error() != Some(libc::EINTR) {
                            break false;
                        }
                    }
                }
            }
        }
    })
}

// ------------------------------------------------- a browser's confinement
//
// A browser and the service that drives it outlive the call that started
// them, serve each other over sockets, and are driven by the calls after it.
// So they are held in namespaces kept between calls ([`Namespaces`]), and see
// a file system of their own ([`View`]).

/// `mount_setattr(2)`'s attributes and flag (linux/mount.h, fcntl.h).
const MOUNT_ATTR_RDONLY: u64 = 0x1;
const MOUNT_ATTR_NOSUID: u64 = 0x2;
const MOUNT_ATTR_NODEV: u64 = 0x4;
const MOUNT_ATTR_NOEXEC: u64 = 0x8;
const AT_RECURSIVE: libc::c_uint = 0x8000;

#[repr(C)]
struct MountAttr {
    attr_set: u64,
    attr_clr: u64,
    propagation: u64,
    userns_fd: u64,
}

/// The system's folders and files a confined browser sees, read and never
/// run from or written: its libraries, fonts, time zones and public roots.
/// Not `/etc` whole (`file:///etc/passwd`), nor `/run` (sockets), `/opt`,
/// `/var`, `/home`, `/root` or any shared `bin`.
pub const BROWSER_SYSTEM: &[&str] = &[
    "/usr/lib", "/usr/lib32", "/usr/lib64", "/usr/share", "/usr/local/lib", "/usr/local/share/fonts", "/usr/local/share/ca-certificates", "/lib", "/lib32", "/lib64", "/etc/ld.so.cache", "/etc/ld.so.conf", "/etc/ld.so.conf.d", "/etc/fonts",
    "/etc/ssl/certs", "/etc/ssl/openssl.cnf", "/etc/pki/tls/certs", "/etc/pki/ca-trust/extracted", "/etc/ca-certificates/extracted", "/etc/localtime",
];
/// The devices it sees: no terminal, and no `/dev/shm`, which every program
/// of the user's shares (its shared memory is in its own temporary folder).
pub const BROWSER_DEVICES: &[&str] = &["/dev/null", "/dev/zero", "/dev/full", "/dev/random", "/dev/urandom"];
/// The few files of `/proc` and `/sys` it sizes itself by. Of the rest of
/// `/proc`, its own process's entry alone is read, and folders are listed.
pub const BROWSER_PROC: &[&str] = &["/proc/cpuinfo", "/proc/meminfo", "/proc/stat", "/proc/filesystems", "/proc/sys/kernel/osrelease", "/proc/sys/kernel/random", "/proc/sys/vm/overcommit_memory", "/proc/sys/fs/inotify", "/sys/devices/system/cpu"];

/// One mount of a [`View`].
struct Bind {
    /// Where it is, from the old root, links followed.
    from: CString,
    /// Where it is seen: the same path.
    at: CString,
    attrs: u64,
}

/// The file system a confined browser sees: an empty one, and in it only
/// what its [`ConfinementPolicy`] names, each at its own path. What is not
/// there cannot be opened, looked up or connected to. Made ready in the
/// parent ([`View::of`]), made in the child ([`View::enter`]).
struct View {
    /// An empty folder of the run's own its new root is made on.
    stage: CString,
    stage_old: CString,
    dirs: Vec<CString>,
    files: Vec<CString>,
    links: Vec<(CString, CString)>,
    binds: Vec<Bind>,
    cwd: CString,
}

fn c_path(path: &Path) -> Result<CString, String> {
    CString::new(path.as_os_str().as_bytes()).map_err(|_| format!("{} has a NUL in it", path.display()))
}

impl View {
    /// What `policy` names and the few parts of the system a browser needs.
    /// A path is refused where it is not a full, plain one: nothing seen is
    /// ever somewhere else than its name says.
    fn of(policy: &ConfinementPolicy, stage: &Path, cwd: &Path) -> Result<View, String> {
        let read = MOUNT_ATTR_RDONLY | MOUNT_ATTR_NOSUID | MOUNT_ATTR_NODEV;
        let written = MOUNT_ATTR_NOSUID | MOUNT_ATTR_NODEV | MOUNT_ATTR_NOEXEC;
        let device = MOUNT_ATTR_NOSUID | MOUNT_ATTR_NOEXEC;
        let mut wanted: Vec<(PathBuf, u64)> = Vec::new();
        let mut linked: Vec<(PathBuf, PathBuf)> = Vec::new();
        for path in BROWSER_SYSTEM.iter().map(PathBuf::from) {
            match std::fs::read_link(&path) {
                // `/lib` is a link into `/usr` on a merged system: seen as one.
                Ok(to) if path.parent() == Some(Path::new("/")) => linked.push((to, path)),
                _ => wanted.push((path, read)),
            }
        }
        wanted.extend(policy.read.iter().chain(&policy.exec_dirs).chain(&policy.exec_files).map(|path| (path.clone(), read)));
        wanted.extend(policy.write.iter().map(|path| (path.clone(), written)));
        wanted.extend(BROWSER_DEVICES.iter().map(|path| (PathBuf::from(path), device)));
        // Read through Landlock's rules alone ([`browser_plan`]).
        wanted.push((PathBuf::from("/proc"), read | MOUNT_ATTR_NOEXEC));
        wanted.push((PathBuf::from("/sys/devices/system/cpu"), read | MOUNT_ATTR_NOEXEC));
        wanted.retain(|(path, _)| path.exists());
        // A loader named under such a link (`/lib64/ld-linux-x86-64.so.2`)
        // is where the link leads.
        for (path, _) in &mut wanted {
            if linked.iter().any(|(_, at)| path.starts_with(at)) {
                *path = std::fs::canonicalize(&*path).map_err(|err| format!("{}: {err}", path.display()))?;
            }
        }
        wanted.sort();
        let (mut dirs, mut files): (Vec<PathBuf>, Vec<PathBuf>) = Default::default();
        // Each: where it is, where it is seen, and how it is held.
        let mut binds: Vec<(PathBuf, PathBuf, u64)> = Vec::new();
        for (path, attrs) in wanted {
            if !path.is_absolute() || path.parent().is_none() || path.components().any(|part| matches!(part, std::path::Component::ParentDir | std::path::Component::CurDir)) {
                return Err(format!("{} is not a path a browser's sandbox can hold", path.display()));
            }
            let from = std::fs::canonicalize(&path).map_err(|err| format!("{}: {err}", path.display()))?;
            if from.parent().is_none() {
                return Err(format!("{} is the whole file system: a browser's sandbox never holds it", path.display()));
            }
            // Beneath one bound already: there as it is, unless it is held
            // another way. Nothing is ever made in what is bound.
            if let Some((_, _, over)) = binds.iter().rev().find(|(_, at, _)| path.starts_with(at)) {
                if *over != attrs {
                    if from != path {
                        return Err(format!("{} leads elsewhere: a browser's sandbox cannot hold it", path.display()));
                    }
                    binds.push((from, path, attrs));
                }
                continue;
            }
            let folder = from.is_dir();
            for above in path.ancestors().skip(1).filter(|above| above.parent().is_some()).collect::<Vec<_>>().into_iter().rev() {
                if !dirs.iter().any(|made| made == above) {
                    dirs.push(above.to_path_buf());
                }
            }
            let made = if folder { &mut dirs } else { &mut files };
            if !made.contains(&path) {
                made.push(path.clone());
            }
            binds.push((from, path, attrs));
        }
        let old = |path: &Path| c_path(&Path::new("/.old").join(path.strip_prefix("/").unwrap_or(path)));
        Ok(View {
            stage: c_path(stage)?,
            stage_old: c_path(&stage.join(".old"))?,
            dirs: dirs.iter().map(|path| c_path(path)).collect::<Result<_, _>>()?,
            files: files.iter().map(|path| c_path(path)).collect::<Result<_, _>>()?,
            links: linked.iter().map(|(to, at)| Ok((c_path(to)?, c_path(at)?))).collect::<Result<_, String>>()?,
            binds: binds.iter().map(|(from, at, attrs)| Ok(Bind { from: old(from)?, at: c_path(at)?, attrs: *attrs })).collect::<Result<_, String>>()?,
            cwd: c_path(cwd)?,
        })
    }

    /// Makes it this process's root, for good, in the mount namespace it has
    /// of its own: system calls alone. Any failure and the program never runs.
    fn enter(&self) -> std::io::Result<()> {
        let none = std::ptr::null::<libc::c_char>();
        let attrs = |at: &std::ffi::CStr, flags: libc::c_uint, set: u64| {
            let attr = MountAttr { attr_set: set, attr_clr: 0, propagation: 0, userns_fd: 0 };
            // SAFETY: mount_setattr(2) of a NUL-terminated path, reading a struct on the stack of the size said.
            check(unsafe { libc::syscall(libc::SYS_mount_setattr, libc::AT_FDCWD, at.as_ptr(), flags, &attr as *const MountAttr, std::mem::size_of::<MountAttr>()) } as libc::c_int)
        };
        // SAFETY: mount(2), mkdir(2), pivot_root(2), chdir(2), umount2(2),
        // open(2) and symlink(2) of NUL-terminated paths made before the fork.
        unsafe {
            // Nothing done here is seen outside.
            check(libc::mount(none, c"/".as_ptr(), none, libc::MS_REC | libc::MS_PRIVATE, std::ptr::null()))?;
            check(libc::mount(c"tmpfs".as_ptr(), self.stage.as_ptr(), c"tmpfs".as_ptr(), libc::MS_NOSUID | libc::MS_NODEV, c"mode=0755,size=1m".as_ptr().cast()))?;
            check(libc::mkdir(self.stage_old.as_ptr(), 0o700))?;
            check(libc::syscall(libc::SYS_pivot_root, self.stage.as_ptr(), self.stage_old.as_ptr()) as libc::c_int)?;
            check(libc::chdir(c"/".as_ptr()))?;
            for dir in &self.dirs {
                check(libc::mkdir(dir.as_ptr(), 0o755))?;
            }
            for file in &self.files {
                let fd = libc::open(file.as_ptr(), libc::O_CREAT | libc::O_EXCL | libc::O_WRONLY | libc::O_CLOEXEC, 0o644);
                check(fd)?;
                libc::close(fd);
            }
            for (to, at) in &self.links {
                check(libc::symlink(to.as_ptr(), at.as_ptr()))?;
            }
            for bind in &self.binds {
                check(libc::mount(bind.from.as_ptr(), bind.at.as_ptr(), none, libc::MS_BIND | libc::MS_REC, std::ptr::null()))?;
                attrs(&bind.at, AT_RECURSIVE, bind.attrs)?;
            }
            // The machine's own file system, gone from here.
            check(libc::umount2(c"/.old".as_ptr(), libc::MNT_DETACH))?;
            check(libc::rmdir(c"/.old".as_ptr()))?;
            attrs(c"/", 0, MOUNT_ATTR_RDONLY)?;
            check(libc::chdir(self.cwd.as_ptr()))
        }
    }
}

/// The rules on files of a confined browser, over its [`View`]: what
/// [`run_plan`] says, of a browser's own few system folders. No rule on TCP
/// ports: its debugging port is any one free, in a network namespace that
/// holds nothing but its own loopback and leads nowhere.
fn browser_plan(policy: &ConfinementPolicy, abi: i64) -> Result<Plan, String> {
    if abi < BROWSER_ABI {
        return Err("this machine's kernel cannot keep a browser's signals to itself (Linux 6.12 or later, with landlock among its security modules): a browser is never run there for another machine or a sandbox".into());
    }
    let fs = handled_fs(abi);
    let mut rules = Vec::new();
    for path in BROWSER_SYSTEM.iter().chain(BROWSER_PROC).map(PathBuf::from).chain(policy.read.iter().cloned()).filter(|path| path.exists()) {
        rules.push(rule(&path, READ_DATA, fs)?);
    }
    for path in BROWSER_DEVICES.iter().map(Path::new).filter(|path| path.exists()) {
        rules.push(rule(path, READ_FILE | WRITE_FILE, fs)?);
    }
    for path in policy.write.iter().filter(|path| path.exists()) {
        rules.push(rule(path, WRITE_NO_EXEC, fs)?);
    }
    for path in policy.exec_files.iter().filter(|path| path.exists()) {
        rules.push(rule(path, READ_FILE | EXECUTE, fs)?);
    }
    for path in policy.exec_dirs.iter().filter(|path| path.exists()) {
        rules.push(rule(path, READ_DATA | EXECUTE, fs)?);
    }
    // Chrome opens `/proc` itself as it starts the first process of its pages,
    // and ends where it may not. Landlock allows a folder with all below it, so
    // its folders are listed, then, and no file in them is read: the numbers of
    // this machine's processes, of their threads and of what each has open, and
    // never a command line, an environment or what any number leads to.
    rules.push(rule(Path::new("/proc"), READ_DIR, fs)?);
    // Opened in the child, so it is the child's own.
    rules.push(Rule { at: At::Path(c"/proc/self".into()), access: READ_DATA & fs });
    Ok(Plan { fs, net: 0, scoped: SCOPE_ABSTRACT_UNIX | SCOPE_SIGNAL, size: std::mem::size_of::<RulesetAttr>(), rules, connect: Vec::new() })
}

/// The least Landlock ABI a browser is held with: from 6 (Linux 6.12) a signal
/// goes no further than its own sandbox. Before it, a page that took the
/// browser over could end any process of this user's, Pill's own among them.
pub const BROWSER_ABI: i64 = 6;

/// The user, network and process namespaces a confined browser, its service and
/// every call that drives them share, kept while this is: its loopback up, and
/// nothing on it but what they serve and the proxy listening for them.
///
/// **They end together.** The first process of a process namespace is its init:
/// once that one is ended, the kernel ends every other there itself, lets none
/// be started, and only then lets the first be waited for. So what is in there
/// is never looked for to be ended: a process that starts another and is gone
/// before it is asked about ends with the rest ([`Namespaces::end_all`]). That
/// first process is the node's own ([`stay`]), it runs no program, and it ends
/// too, with all of them, once the node is gone, however it went.
#[derive(Debug)]
pub struct Namespaces {
    user: OwnedFd,
    net: OwnedFd,
    pid: OwnedFd,
    /// The network's own number (device and inode), as every process in it
    /// has it.
    id: (u64, u64),
    /// The first process, a child of this one's waited for here alone.
    first: libc::pid_t,
    /// Whether it has been waited for: its number is another's from then on.
    ended: std::sync::Mutex<bool>,
    /// What the first process waits on: it ends when this does.
    _held: OwnedFd,
}

/// fork(2), into new namespaces where `flags` says so (`CLONE_NEW*`), by the
/// system call alone: nothing a C library does around it.
///
/// # Safety
/// The child makes system calls alone, on data made before.
unsafe fn split(flags: libc::c_int) -> std::io::Result<libc::pid_t> {
    let none = 0 as libc::c_ulong;
    // SAFETY: with no stack and none of the flags that share memory this is
    // fork(2); the rest of its arguments are not read, in either order an
    // architecture has them.
    let pid = unsafe { libc::syscall(libc::SYS_clone, (flags | libc::SIGCHLD) as libc::c_ulong, none, none, none, none) } as libc::pid_t;
    check(pid)?;
    Ok(pid)
}

/// Every signal kept from this process: one it is sent to end does.
fn hold_signals() {
    // SAFETY: a set on the stack, filled before it is read.
    unsafe {
        let mut all: libc::sigset_t = std::mem::zeroed();
        libc::sigfillset(&mut all);
        libc::sigprocmask(libc::SIG_SETMASK, &all, std::ptr::null_mut());
    }
}

/// The first process of a browser's namespaces, from here on: it holds nothing
/// of the node's but `held`, which ends when the node lets go of it or is gone,
/// and then it ends. What is left without a parent in there is its child, and
/// is not waited for.
fn stay(held: RawFd) -> ! {
    // SAFETY: system calls on this process and its own descriptors alone, the
    // read one byte into the stack.
    unsafe {
        libc::setsid();
        libc::signal(libc::SIGCHLD, libc::SIG_IGN);
        if libc::chdir(c"/".as_ptr()) == 0 && libc::dup2(held, 0) == 0 && libc::syscall(libc::SYS_close_range, 1 as libc::c_uint, libc::c_uint::MAX, 0 as libc::c_uint) == 0 {
            forget_memory();
            let mut byte = 0u8;
            // Nothing is ever written there: it answers at its end.
            while libc::syscall(libc::SYS_read, 0 as libc::c_int, &mut byte as *mut u8, 1 as libc::size_t) > 0 {}
        }
        libc::_exit(0)
    }
}

/// This process from here on, one between the node and `child`, which is in a
/// process namespace this one is not: it ends as that one does. Only a child
/// made after setns(2) is in the namespace, and the node waits for its own
/// child alone. It holds none of the node's descriptors, so what reads
/// `child`'s output, or waits for its program to start, does not wait for this.
fn stand_for(child: libc::pid_t) -> ! {
    hold_signals();
    // SAFETY: system calls on this process and its one child, unwaited for
    // until here, on data on the stack.
    unsafe {
        if libc::syscall(libc::SYS_close_range, 0 as libc::c_uint, libc::c_uint::MAX, 0 as libc::c_uint) != 0 {
            libc::kill(child, libc::SIGKILL);
        }
        forget_memory();
        let mut status: libc::c_int = 0;
        let none = std::ptr::null_mut::<libc::rusage>();
        while libc::syscall(libc::SYS_wait4, child, &mut status as *mut libc::c_int, 0 as libc::c_int, none) != child as libc::c_long {}
        if libc::WIFEXITED(status) {
            libc::_exit(libc::WEXITSTATUS(status));
        }
        // By the same signal, leaving no core of its own.
        let signal = libc::WTERMSIG(status);
        let no_core = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
        libc::setrlimit(libc::RLIMIT_CORE, &no_core);
        libc::signal(signal, libc::SIG_DFL);
        let mut none: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut none);
        libc::sigprocmask(libc::SIG_SETMASK, &none, std::ptr::null_mut());
        libc::kill(libc::getpid(), signal);
        libc::_exit(128 + signal)
    }
}

/// Lets go of the node's memory in a process forked off it that runs no program
/// of its own: a copy of what the node knows is kept by nobody, and none of it
/// is held twice as the node's own changes. All but where this thread's stack
/// and `errno` are. System calls alone, on the stack.
fn forget_memory() {
    let mut piece = [0u8; 1024];
    let mut regions = Regions::default();
    // SAFETY: open(2), read(2) into the stack and close(2). Each region given
    // back is this process's own anonymous memory, which reads as zeros after:
    // nothing from here on reads any but the stack and `errno`, both kept.
    unsafe {
        let kept = [piece.as_ptr() as usize, libc::__errno_location() as usize];
        let maps = libc::open(c"/proc/self/maps".as_ptr(), libc::O_RDONLY | libc::O_CLOEXEC);
        if maps < 0 {
            return;
        }
        loop {
            let read = libc::syscall(libc::SYS_read, maps, piece.as_mut_ptr(), piece.len());
            if read <= 0 {
                break;
            }
            for byte in &piece[..read as usize] {
                if let Some((from, to)) = regions.next(*byte).filter(|(from, to)| !kept.iter().any(|at| (*from..*to).contains(at))) {
                    libc::syscall(libc::SYS_madvise, from, to - from, libc::MADV_DONTNEED);
                }
            }
        }
        libc::close(maps);
    }
}

/// `/proc/<pid>/maps`, read a byte at a time and nothing kept but numbers:
/// where each region is that is memory of the process's own, written and of no
/// file.
#[doc(hidden)]
#[derive(Default)]
pub struct Regions {
    word: u8,
    from: usize,
    to: usize,
    past_dash: bool,
    written: bool,
    private: bool,
    of_file: bool,
}

impl Regions {
    /// The region whose line `byte` ends, where it is such a one.
    pub fn next(&mut self, byte: u8) -> Option<(usize, usize)> {
        let digit = |byte: u8| (byte as char).to_digit(16).unwrap_or(0) as usize;
        match (self.word, byte) {
            (_, b'\n') => {
                let line = std::mem::take(self);
                return (line.written && line.private && !line.of_file && line.from < line.to).then_some((line.from, line.to));
            }
            // From the sixth on it is a name, with spaces of its own.
            (0..=4, b' ') => self.word += 1,
            (0, b'-') => self.past_dash = true,
            (0, _) if self.past_dash => self.to = self.to << 4 | digit(byte),
            (0, _) => self.from = self.from << 4 | digit(byte),
            (1, b'w') => self.written = true,
            (1, b'p') => self.private = true,
            (4, b'1'..=b'9') => self.of_file = true,
            _ => {}
        }
        None
    }
}

/// The number of the network namespace the file at `ns` is of.
fn net_id(meta: &std::fs::Metadata) -> (u64, u64) {
    use std::os::unix::fs::MetadataExt;
    (meta.dev(), meta.ino())
}

impl Namespaces {
    /// New ones, and the socket listening on `127.0.0.1:port` there.
    pub fn new(port: u16) -> std::io::Result<(Namespaces, std::net::TcpListener)> {
        let (uid_map, gid_map) = maps();
        let mut fds = [0i32; 2];
        // SAFETY: socketpair(2) fills two descriptors, owned below.
        check(unsafe { libc::socketpair(libc::AF_UNIX, libc::SOCK_SEQPACKET | libc::SOCK_CLOEXEC, 0, fds.as_mut_ptr()) })?;
        // SAFETY: both were just made, and are owned here alone.
        let (ours, theirs) = unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) };
        let ours_raw = ours.as_raw_fd();
        // SAFETY: the child makes system calls alone, on data made before the
        // fork, and never returns.
        let first = unsafe { split(libc::CLONE_NEWUSER | libc::CLONE_NEWNET | libc::CLONE_NEWPID) }?;
        if first == 0 {
            hold_signals();
            let made = map_ids(&uid_map, &gid_map).and_then(|()| loopback_up()).and_then(|()| {
                // SAFETY: a second descriptor of this process's own.
                listen_and_send(port, unsafe { libc::dup(ours_raw) })
            });
            if made.is_ok() {
                stay(ours_raw);
            }
            // SAFETY: ends this process.
            unsafe { libc::_exit(1) }
        }
        drop(ours);
        let made = (|| {
            let mut ready = libc::pollfd { fd: theirs.as_raw_fd(), events: libc::POLLIN, revents: 0 };
            // SAFETY: poll(2) of one descriptor on the stack.
            if unsafe { libc::poll(&mut ready, 1, 5_000) } != 1 {
                return Err(std::io::Error::other("a network of the browser's own could not be made in time"));
            }
            let listener = received_listener(&theirs)?;
            // Still there: it waits for this end to close.
            let open = |name: &str| std::fs::File::open(format!("/proc/{first}/ns/{name}")).map(OwnedFd::from);
            let net = std::fs::File::from(open("net")?);
            Ok((listener, open("user")?, net_id(&net.metadata()?), net.into(), open("pid")?))
        })();
        match made {
            Ok((listener, user, id, net, pid)) => Ok((Namespaces { user, net, pid, id, first, ended: false.into(), _held: theirs }, listener)),
            Err(err) => {
                // SAFETY: kill(2) and waitpid(2) of the child made above, not
                // waited for by anything else.
                unsafe {
                    libc::kill(first, libc::SIGKILL);
                    let mut status = 0;
                    while libc::waitpid(first, &mut status, 0) < 0 && std::io::Error::last_os_error().raw_os_error() == Some(libc::EINTR) {}
                }
                Err(err)
            }
        }
    }

    /// Whether process `pid` is in this network: by the kernel's word, never
    /// by a file one of them wrote.
    pub fn holds(&self, pid: libc::pid_t) -> bool {
        of_process(pid, |at| std::fs::metadata(at.join("ns/net")).map(|meta| net_id(&meta))) == Some(self.id)
    }

    /// Whether any process is in this network.
    pub fn holds_any(&self) -> bool {
        std::fs::read_dir("/proc").is_ok_and(|entries| entries.flatten().filter_map(|entry| entry.file_name().to_str()?.parse().ok()).any(|pid| self.holds(pid)))
    }

    /// Ends every process in them, and lets none be started there again:
    /// whether all have ended. By the kernel, all at once, and not until the
    /// last is gone does it let the first be waited for.
    pub fn end_all(&self) -> bool {
        self.over(true, std::time::Duration::from_secs(3))
    }

    /// Whether they are over, ended by [`Namespaces::end_all`] or by themselves
    /// (their first process killed, as where the machine ran out of memory).
    pub fn ended(&self) -> bool {
        self.over(false, std::time::Duration::ZERO)
    }

    fn over(&self, end: bool, most: std::time::Duration) -> bool {
        let mut ended = self.ended.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let since = std::time::Instant::now();
        while !*ended {
            let mut status = 0;
            // SAFETY: kill(2) and waitpid(2) of a child of this process's own,
            // waited for here alone and not yet: its number is still its own.
            unsafe {
                if end {
                    libc::kill(self.first, libc::SIGKILL);
                }
                let gone = libc::waitpid(self.first, &mut status, libc::WNOHANG);
                *ended = gone == self.first || (gone < 0 && std::io::Error::last_os_error().raw_os_error() == Some(libc::ECHILD));
            }
            if *ended || since.elapsed() >= most {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        *ended
    }
}

impl Drop for Namespaces {
    fn drop(&mut self) {
        if !self.end_all() {
            let first = self.first;
            // SAFETY: as in [`Namespaces::over`]; one stuck in the kernel is
            // waited for by itself, killed already.
            let _ = std::thread::Builder::new().name("browser-room-reap".into()).spawn(move || unsafe { libc::waitpid(first, std::ptr::null_mut(), 0) });
        }
    }
}

/// What `look` reads of process `pid`, in its folder of `/proc`: of its first
/// thread, or, where that one has ended and others of it run on (a process may
/// end its first alone, and its folder then says nothing of it), of another.
fn of_process<T>(pid: libc::pid_t, look: impl Fn(&Path) -> std::io::Result<T>) -> Option<T> {
    let of = PathBuf::from(format!("/proc/{pid}"));
    look(&of).ok().or_else(|| std::fs::read_dir(of.join("task")).ok()?.flatten().find_map(|thread| look(&thread.path()).ok()))
}

/// Whether process `pid` is in a [`View`] that holds `folder` or what is in it, by the mounts
/// the kernel says it has: it can neither make, move nor leave one
/// ([`browser_filter`]), so nothing it does changes the answer. A process that
/// shares this one's own mounts is in none.
fn sees(pid: libc::pid_t, folder: &Path) -> bool {
    let mounts = |pid: libc::pid_t| of_process(pid, |at| std::fs::metadata(at.join("ns/mnt")).map(|meta| net_id(&meta)));
    let said = of_process(pid, |at| std::fs::read(at.join("mountinfo")));
    said.is_some_and(|said| mounted_at(&said, folder)) && mounts(pid).is_some_and(|theirs| mounts(std::process::id() as libc::pid_t).is_some_and(|ours| ours != theirs))
}

/// Whether a `mountinfo` names a mount at `folder` or below it: its fifth word,
/// a space, a tab, a line's end and a backslash in it written as three octal
/// digits.
#[doc(hidden)]
pub fn mounted_at(mountinfo: &[u8], folder: &Path) -> bool {
    let plain = |word: &[u8]| {
        let mut out = Vec::with_capacity(word.len());
        let mut at = 0;
        while let Some(byte) = word.get(at) {
            let escaped = (*byte == b'\\').then(|| word.get(at + 1..at + 4)).flatten().filter(|digits| digits.iter().all(|digit| (b'0'..=b'7').contains(digit)));
            match escaped {
                Some(digits) => {
                    out.push(digits.iter().fold(0u8, |value, digit| value.wrapping_mul(8).wrapping_add(digit - b'0')));
                    at += 4;
                }
                None => {
                    out.push(*byte);
                    at += 1;
                }
            }
        }
        out
    };
    // (Every mount is below the whole file system, and below no name at all.)
    folder.is_absolute()
        && folder.parent().is_some()
        && mountinfo.split(|byte| *byte == b'\n').filter_map(|line| line.split(|byte| *byte == b' ').nth(4)).any(|at| Path::new(std::ffi::OsStr::from_bytes(&plain(at))).starts_with(folder))
}

/// Ends every browser and service held in a [`View`] that holds `folder` or
/// what is in it, whoever started them: whether none is left. For what an
/// earlier node left, whose own namespaces ended with it ([`stay`]): a node's
/// own are ended by [`Namespaces::end_all`].
pub fn end_seeing(folder: &Path) -> bool {
    end_processes(|pid| sees(pid, folder))
}

/// Whether any process is in a [`View`] that holds `folder` or what is in it.
pub fn any_seeing(folder: &Path) -> bool {
    std::fs::read_dir("/proc").is_ok_and(|entries| entries.flatten().filter_map(|entry| entry.file_name().to_str()?.parse().ok()).any(|pid| sees(pid, folder)))
}

/// Ends every process `is` says, looking again until there is none (one may
/// have started another meanwhile): whether none is left.
pub fn end_processes(is: impl Fn(libc::pid_t) -> bool) -> bool {
    // None where they cannot be listed: not known is not ended.
    let found = || -> Option<Vec<libc::pid_t>> { Some(std::fs::read_dir("/proc").ok()?.flatten().filter_map(|entry| entry.file_name().to_str()?.parse().ok()).filter(|pid| is(*pid)).collect()) };
    for _ in 0..100 {
        let Some(left) = found() else { return false };
        if left.is_empty() {
            return true;
        }
        for pid in left {
            // SAFETY: pidfd_open(2) gives a new descriptor, owned here. The
            // process is looked at again once it is held, so its number is
            // never another's by then.
            unsafe {
                let fd = libc::syscall(libc::SYS_pidfd_open, pid, 0u32) as RawFd;
                if fd >= 0 {
                    let held = OwnedFd::from_raw_fd(fd);
                    if is(pid) {
                        libc::syscall(libc::SYS_pidfd_send_signal, held.as_raw_fd(), libc::SIGKILL, std::ptr::null::<libc::siginfo_t>(), 0u32);
                    }
                }
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    found().is_some_and(|left| left.is_empty())
}

/// Everything the child of a call that drives a confined browser applies to
/// itself before it runs its program ([`enter_browser`]).
pub struct BrowserPlan {
    user: OwnedFd,
    net: OwnedFd,
    pid: OwnedFd,
    view: View,
    landlock: Plan,
    filter: Vec<Insn>,
}

impl BrowserPlan {
    /// A program held to `policy` in `namespaces`, starting in `cwd` (one of
    /// the folders `policy` names). `stage`: a folder of the run's own, which
    /// its new root is made on; what is in it is neither seen nor changed.
    pub fn new(policy: &ConfinementPolicy, namespaces: &Namespaces, stage: &Path, cwd: &Path) -> Result<BrowserPlan, String> {
        BrowserPlan::at(policy, namespaces, stage, cwd, abi())
    }

    /// The same, on a kernel that speaks `abi`.
    fn at(policy: &ConfinementPolicy, namespaces: &Namespaces, stage: &Path, cwd: &Path, abi: i64) -> Result<BrowserPlan, String> {
        let held = |fd: &OwnedFd| fd.try_clone().map_err(|err| format!("the browser's network could not be held: {err}"));
        Ok(BrowserPlan { user: held(&namespaces.user)?, net: held(&namespaces.net)?, pid: held(&namespaces.pid)?, view: View::of(policy, stage, cwd)?, landlock: browser_plan(policy, abi)?, filter: browser_filter() })
    }
}

/// Applies `plan` between fork and exec: into the browser's user, network and
/// process namespaces, a mount and an IPC namespace of its own with its
/// [`View`] for a root, its capabilities dropped, Landlock, then
/// [`browser_filter`]. System calls alone, on data made before the fork; any
/// failure and the program never runs.
///
/// It returns in a child of the process that called it, which alone is in the
/// process namespace; the caller stands for that child until it ends
/// ([`stand_for`]), and the child ends should it be killed.
pub fn enter_browser(plan: &BrowserPlan) -> std::io::Result<()> {
    // SAFETY: setns(2) with descriptors the plan holds open, and unshare(2),
    // of this (single-threaded, forked) process.
    unsafe {
        check(libc::setns(plan.user.as_raw_fd(), libc::CLONE_NEWUSER))?;
        check(libc::setns(plan.net.as_raw_fd(), libc::CLONE_NEWNET))?;
        // Of the children made from here on. Refused, as making one is, once
        // the namespace's first process has ended.
        check(libc::setns(plan.pid.as_raw_fd(), libc::CLONE_NEWPID))?;
        let child = split(0)?;
        if child != 0 {
            stand_for(child);
        }
        check(libc::unshare(libc::CLONE_NEWNS | libc::CLONE_NEWIPC))?;
    }
    plan.view.enter()?;
    drop_capabilities();
    // SAFETY: prctl(2) on this process: it ends as the one that stands for it
    // does.
    check(unsafe { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL, 0, 0, 0) })?;
    apply(&plan.landlock)?;
    close_inherited()?;
    hold_none()?;
    seccomp(&plan.filter)
}

/// Whether this machine holds a browser so, whole: namespaces made, and all
/// of [`enter_browser`] gone through in a child forked for it alone, once.
/// Where any part of it is refused (no user namespaces, a container that
/// lets nothing be mounted), it holds none.
pub fn browser_works() -> bool {
    static WORKS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *WORKS.get_or_init(|| browser_works_at(abi()))
}

/// [`browser_works`], tried now, were this kernel's Landlock `abi`.
#[doc(hidden)]
pub fn browser_works_at(abi: i64) -> bool {
    let stage = std::env::temp_dir().join(format!("pill-view-{}-{:x}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |at| at.as_nanos())));
    if std::fs::create_dir(&stage).is_err() {
        return false;
    }
    let works = (|| {
        let (namespaces, _listener) = Namespaces::new(49152).ok()?;
        let plan = BrowserPlan::at(&ConfinementPolicy::default(), &namespaces, &stage, Path::new("/"), abi).ok()?;
        // SAFETY: the child makes system calls alone and leaves with
        // _exit; the parent waits for it by its pid.
        unsafe {
            match libc::fork() {
                -1 => None,
                0 => libc::_exit(if enter_browser(&plan).is_ok() { 0 } else { 1 }),
                pid => {
                    let mut status = 0;
                    while libc::waitpid(pid, &mut status, 0) < 0 {
                        if std::io::Error::last_os_error().raw_os_error() != Some(libc::EINTR) {
                            return None;
                        }
                    }
                    (libc::WIFEXITED(status) && libc::WEXITSTATUS(status) == 0).then_some(())
                }
            }
        }
    })();
    let _ = std::fs::remove_dir(&stage);
    works.is_some()
}

/// What a child held by [`held_reader`], [`held_probe`] or [`held_vmm`] may do with a
/// path and all below it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Access {
    /// Listed alone: the names in it and below it, no file's text.
    List,
    /// Read, never run from.
    Read,
    /// Read, and run from.
    ReadRun,
    /// Read, written and run from; no device made.
    Write,
    /// Everything its user may do there.
    All,
}

/// One path a child may reach. `dir` says whether it is a folder: known
/// already, so it is never asked of a mount that may not answer.
#[derive(Clone, Debug)]
pub struct Grant {
    pub path: PathBuf,
    pub dir: bool,
    pub access: Access,
}

/// What a reader or a probe is held to (the node's `data_walls`), or a VMM
/// ([`held_vmm`]), made ready before the fork: its files, and but for a probe its system calls.
pub struct Held {
    landlock: Plan,
    filter: Option<Vec<Insn>>,
}

/// The least Landlock ABI a reader or a probe is held with: before 3
/// (Linux 6.2) a file is still cut short, by path or by opening it so,
/// whatever the rules say.
pub const HELD_ABI: i64 = 3;

/// A ruleset of files alone (its network left as it is) on a kernel that
/// speaks `abi`: `grants`, and the few devices every program reads and
/// writes. `own_proc`: its own process's `/proc` entry too.
pub fn files_plan(grants: &[Grant], scoped: u64, own_proc: bool, abi: i64) -> Result<Plan, String> {
    if abi < HELD_ABI {
        return Err("this machine's kernel cannot keep Pill's data from it (Linux 6.2 or later, with landlock among its security modules): it is never run unconfined".into());
    }
    grants_plan(grants, (DEVICES, READ_FILE | WRITE_FILE | IOCTL_DEV), scoped, own_proc, abi)
}

/// [`files_plan`] on any kernel with Landlock (`abi` at least 1), with `devices`
/// and what may be done with each.
fn grants_plan(grants: &[Grant], devices: (&[&str], u64), scoped: u64, own_proc: bool, abi: i64) -> Result<Plan, String> {
    let fs = handled_fs(abi);
    let size = match abi {
        ..=3 => 8,
        4 | 5 => 16,
        _ => std::mem::size_of::<RulesetAttr>(),
    };
    let mut rules = Vec::new();
    let (devices, access) = devices;
    for path in devices.iter().map(Path::new).filter(|path| path.exists()) {
        rules.push(rule(path, access, fs)?);
    }
    for grant in grants {
        let access = match grant.access {
            Access::List => READ_DIR,
            Access::Read => READ_DATA,
            Access::ReadRun => READ_DATA | EXECUTE,
            Access::Write => WRITE_NO_EXEC | EXECUTE,
            Access::All => u64::MAX,
        };
        let access = access & fs & if grant.dir { u64::MAX } else { FILE_RIGHTS };
        let path = CString::new(grant.path.as_os_str().as_bytes()).map_err(|_| format!("{} has a NUL in it", grant.path.display()))?;
        rules.push(Rule { at: At::Path(path), access });
    }
    if own_proc {
        // Opened in the child, so it is the child's own.
        rules.push(Rule { at: At::Path(c"/proc/self".into()), access: READ_DATA & fs });
    }
    Ok(Plan { fs, net: 0, scoped: if abi >= 6 { scoped } else { 0 }, size, rules, connect: Vec::new() })
}

/// A ruleset of what is written alone: nothing but beneath `folders`, each
/// the folder its descriptor holds, wherever a link put in its place leads,
/// and to the few devices every program writes. What it reads, runs and
/// connects to is as it was. (A link's or a file's own mode and times are
/// none of Landlock's.) On a kernel that speaks `abi` ([`abi`]), at least 1.
///
/// The plan holds each folder open by a descriptor of its own: `folders` may
/// be closed as soon as it is made.
pub fn writer_plan(folders: &[BorrowedFd<'_>], abi: i64) -> Result<Plan, String> {
    if abi < 1 {
        return Err("this machine's kernel cannot hold what a program writes (Linux 5.13 or later, with landlock among its security modules)".into());
    }
    let fs = handled_fs(abi) & !(EXECUTE | READ_DATA | IOCTL_DEV);
    let mut rules = Vec::new();
    for path in DEVICES.iter().map(Path::new).filter(|path| path.exists()) {
        rules.push(rule(path, WRITE_FILE, fs)?);
    }
    for folder in folders {
        let folder = folder.try_clone_to_owned().map_err(|e| format!("a folder could not be held open: {e}"))?;
        rules.push(Rule { at: At::Held(folder), access: WRITE_NO_EXEC & fs });
    }
    // (The first field alone: every ABI takes it so.)
    Ok(Plan { fs, net: 0, scoped: 0, size: 8, rules, connect: Vec::new() })
}

/// [`writer_plan`] for a program that is kept in what it reads too: nothing
/// but beneath `reads` and `writes`, each the folder its descriptor holds;
/// `paths`, those that are there; the few files of its own process's `/proc`
/// entry any program may need ([`OWN_PROC`]), and no other there; and the few
/// devices every program uses. What is there and how large it is it may
/// still ask of any path (Landlock holds no `stat`), and it runs any program
/// it may read.
pub fn reader_plan(reads: &[BorrowedFd<'_>], paths: &[PathBuf], writes: &[BorrowedFd<'_>], abi: i64) -> Result<Plan, String> {
    if abi < 1 {
        return Err("this machine's kernel cannot hold what a program reads (Linux 5.13 or later, with landlock among its security modules)".into());
    }
    let fs = handled_fs(abi) & !(EXECUTE | IOCTL_DEV);
    let mut rules = Vec::new();
    for path in DEVICES.iter().map(Path::new).filter(|path| path.exists()) {
        rules.push(rule(path, READ_FILE | WRITE_FILE, fs)?);
    }
    for path in paths.iter().filter(|path| path.exists()) {
        rules.push(rule(path, READ_DATA, fs)?);
    }
    for (folder, access) in reads.iter().map(|folder| (folder, READ_DATA)).chain(writes.iter().map(|folder| (folder, WRITE_NO_EXEC))) {
        let folder = folder.try_clone_to_owned().map_err(|e| format!("a folder could not be held open: {e}"))?;
        rules.push(Rule { at: At::Held(folder), access: access & fs });
    }
    // Opened in the child, so they are the child's own. (Each a file: a right
    // that is a folder's alone would be refused.)
    rules.extend(OWN_PROC.iter().map(|&path| Rule { at: At::Path(path.into()), access: READ_FILE & fs }));
    // (The first field alone: every ABI takes it so.)
    Ok(Plan { fs, net: 0, scoped: 0, size: 8, rules, connect: Vec::new() })
}

/// A program held to `grants` for its files and to one TCP port for its
/// network, its proxy's (`port`), on a kernel that speaks `abi` (at least 1):
/// nothing bound, no abstract socket or signal outside it (ABI 6), and
/// [`filter`]. Before ABI 4 Landlock holds no port: only for a child in a
/// namespace of its own (`userns`), whose loopback is all there is. Before
/// ABI 3 it does not hold `truncate(2)` by a path, which is refused then.
/// It stays in the process group and session it is started in, with all it
/// starts, so that ending the group ends them all.
pub fn proxied_plan(grants: &[Grant], port: u16, userns: Option<UserNs>, abi: i64) -> Result<ChildPlan, String> {
    if abi < 1 || (userns.is_none() && abi < 4) {
        return Err("this machine's kernel cannot hold a program's files and network (Landlock, with TCP rules from Linux 6.7 or unprivileged user namespaces)".into());
    }
    let mut landlock = grants_plan(grants, (DEVICES, READ_FILE | WRITE_FILE | IOCTL_DEV), SCOPE_ABSTRACT_UNIX | SCOPE_SIGNAL, true, abi)?;
    if abi >= 4 {
        landlock.net = NET_BIND_TCP | NET_CONNECT_TCP;
        landlock.connect = vec![u64::from(port)];
    }
    let mut calls = refused();
    calls.extend([libc::SYS_setsid, libc::SYS_setpgid]);
    if abi < HELD_ABI {
        calls.push(libc::SYS_truncate);
    }
    Ok(ChildPlan { landlock, filter: assemble(&calls, Sockets::Proxied), userns })
}

/// A reader held to `grants`: no abstract socket or signal outside it
/// (ABI 6), its own process's `/proc` entry, and [`reader_filter`].
/// Refused where the kernel cannot hold it ([`HELD_ABI`]).
pub fn held_reader(grants: &[Grant]) -> Result<Held, String> {
    Ok(Held { landlock: files_plan(grants, SCOPE_ABSTRACT_UNIX | SCOPE_SIGNAL, true, abi())?, filter: Some(reader_filter()) })
}

/// A probe held to `grants`, its system calls as they are.
pub fn held_probe(grants: &[Grant]) -> Result<Held, String> {
    Ok(Held { landlock: files_plan(grants, 0, false, abi())?, filter: None })
}

/// A VMM the node starts itself, held to `grants` for its files, on a kernel
/// that speaks `abi`: where it writes, it makes plain files and sockets and nothing
/// else, and runs none of it ([`VMM_NEVER`]); no network ([`vmm_filter`], and TCP by
/// Landlock too from ABI 4), no abstract socket or signal outside it (ABI 6), its
/// own process's `/proc` entry, no terminal, no capability and no process but its
/// own. It may still run what it may in its own place, and put a filter of its own
/// on itself. A socket it connects to
/// by its path is not held (no ruleset here holds one).
pub fn held_vmm(grants: &[Grant], abi: i64) -> Result<Held, String> {
    if abi < 1 {
        return Err("this machine's kernel has no Landlock (Linux 5.13 or later, with landlock among its security modules): a VM is never run unconfined".into());
    }
    let mut landlock = grants_plan(grants, (VMM_DEVICES, READ_FILE | WRITE_FILE), SCOPE_ABSTRACT_UNIX | SCOPE_SIGNAL, true, abi)?;
    for rule in landlock.rules.iter_mut().filter(|rule| rule.access & WRITE_FILE != 0) {
        rule.access &= !VMM_NEVER;
    }
    if abi >= 4 {
        landlock.net = NET_BIND_TCP | NET_CONNECT_TCP;
    }
    Ok(Held { landlock, filter: Some(vmm_filter(abi)) })
}

/// Applies `held` to this process between fork and exec, as [`enter`]
/// does a proxied run's: system calls alone, and any failure and the
/// program never runs. None keeps a descriptor of its parent's; a reader
/// and a VMM, which have a filter, keep no capability either.
pub fn enter_held(held: &Held) -> std::io::Result<()> {
    if held.filter.is_some() {
        drop_capabilities();
    }
    apply(&held.landlock)?;
    close_inherited()?;
    if let Some(filter) = &held.filter {
        hold_none()?;
        seccomp(filter)?;
    }
    Ok(())
}

/// Whether a program [`enter_held`] holds with no capability may open the file at
/// `path` to read and write, by its owner, its modes and its access list alone: root's
/// own right to any file is a capability, and such a program has none. It is opened,
/// as whom the program would (`access(2)` asks for the real user, not that one).
///
/// Done on a thread of its own, which gives its capabilities up first (they are
/// each thread's) and ends.
pub fn read_write_held(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    let path = path.to_owned();
    let asks = move || {
        give_up_capabilities()?;
        // Never waiting, should it be a pipe.
        std::fs::OpenOptions::new().read(true).write(true).custom_flags(libc::O_NONBLOCK).open(path).map(drop)
    };
    std::thread::Builder::new().name("access".into()).spawn(asks)?.join().map_err(|_| std::io::Error::other("the thread that asked ended"))?
}

/// The rules `plan` holds, for a test: each path and what it may do.
#[doc(hidden)]
pub fn rules_of(plan: &Plan) -> Vec<(PathBuf, u64)> {
    let at = |rule: &Rule| match &rule.at {
        At::Path(path) => PathBuf::from(std::ffi::OsStr::from_bytes(path.as_bytes())),
        At::Held(folder) => PathBuf::from(format!("/proc/self/fd/{}", folder.as_raw_fd())),
    };
    plan.rules.iter().map(|rule| (at(rule), rule.access)).collect()
}

#[doc(hidden)]
pub const RIGHTS: (u64, u64, u64) = (EXECUTE, READ_FILE, WRITE_FILE);

/// The ports `plan` lets it connect to, and whether TCP is held at all.
#[doc(hidden)]
pub fn ports_of(plan: &Plan) -> (Vec<u64>, bool) {
    (plan.connect.clone(), plan.net != 0)
}

#[cfg(test)]
mod tests {
    use std::os::fd::AsFd;
    use std::os::unix::process::CommandExt;

    use super::*;

    /// A child held to a folder writes there alone, by whatever way it goes:
    /// a link out of it, or one put in its place once it was opened, leads
    /// nowhere it may write. What it reads is as it was.
    #[test]
    fn a_writer_writes_beneath_the_folder_held_open_and_nowhere_else() {
        if abi() < 1 {
            eprintln!("SKIPPED: no Landlock in this kernel");
            return;
        }
        let root = std::env::temp_dir().join(format!("pill-writer-plan-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for name in ["own/sub", "out/sub"] {
            std::fs::create_dir_all(root.join(name)).unwrap();
        }
        std::fs::write(root.join("out/kept"), "kept\n").unwrap();
        let held = std::fs::File::open(root.join("own")).unwrap();
        // Swapped for a link once held.
        std::fs::rename(root.join("own"), root.join("aside")).unwrap();
        std::os::unix::fs::symlink(root.join("out"), root.join("own")).unwrap();
        std::os::unix::fs::symlink(root.join("out"), root.join("aside/link")).unwrap();
        let run = |script: &str| {
            // Closed once the plan is made, and its number another folder's
            // by the time the child is started.
            let given = held.try_clone().unwrap();
            let number = given.as_raw_fd();
            let plan = writer_plan(&[given.as_fd()], abi()).unwrap();
            drop(given);
            let out = std::fs::File::open(root.join("out")).unwrap();
            // SAFETY: a copy of a descriptor held open, owned by nothing else.
            let reused = unsafe { OwnedFd::from_raw_fd(libc::fcntl(out.as_raw_fd(), libc::F_DUPFD_CLOEXEC, number)) };
            assert!(reused.as_raw_fd() >= number);
            let mut command = std::process::Command::new("/bin/sh");
            command.arg("-c").arg(script).current_dir(&root).stderr(std::process::Stdio::null());
            // SAFETY: `apply` makes system calls alone, on data made before.
            unsafe { command.pre_exec(move || apply(&plan)) };
            command.status().unwrap().success()
        };
        assert!(run("echo x > aside/file && mkdir aside/sub/deep && mv aside/file aside/sub/file && rm aside/sub/file && rmdir aside/sub/deep && echo x > /dev/null"), "the folder held open is written");
        assert!(run("test \"$(cat out/kept)\" = kept && ls out > /dev/null"), "all else is read");
        for out in ["echo x > own/file", "echo x > aside/link/file", "echo x > out/file", "echo x > out/kept", "mkdir own/sub/deep", "rm own/kept", "rmdir out/sub", "mv out/kept aside/kept", "ln -s x own/link", "echo x > file"] {
            assert!(!run(out), "{out}");
        }
        assert_eq!(std::fs::read_to_string(root.join("out/kept")).unwrap(), "kept\n");
        assert_eq!(std::fs::read_dir(root.join("out")).unwrap().count(), 2);
        let _ = std::fs::remove_dir_all(root);
    }

    /// A VMM writes plain files in its folder and runs nothing it wrote there; it
    /// puts no link, folder or pipe there and moves no folder away; what it is not
    /// given it neither reads nor writes; it starts no process that would outlive it;
    /// and no kernel without Landlock runs one.
    #[test]
    fn a_vmm_is_held_to_what_it_is_given_or_not_run() {
        assert!(held_vmm(&[], 0).is_err());
        let root = std::env::temp_dir().join(format!("pill-vmm-plan-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for name in ["own/sub", "own/empty"] {
            std::fs::create_dir_all(root.join(name)).unwrap();
        }
        for name in ["image", "secret", "own/kept"] {
            std::fs::write(root.join(name), "kept").unwrap();
        }
        let grant = |path: PathBuf, access: Access| Grant { dir: path.is_dir(), path, access };
        let mut grants: Vec<Grant> = SYSTEM_RUN.iter().map(|path| grant(path.into(), Access::ReadRun)).collect();
        grants.extend([grant(root.join("image"), Access::Read), grant(root.join("own"), Access::Write), grant("/dev/null".into(), Access::All)]);
        // Whatever the kernel: written is never run, nor more than plain files and
        // sockets made there, and TCP held where it can be.
        for abi in 1..=7 {
            let held = held_vmm(&grants, abi).unwrap();
            let rules = rules_of(&held.landlock);
            assert!(rules.iter().all(|(_, access)| access & WRITE_FILE == 0 || access & VMM_NEVER == 0), "ABI {abi}");
            assert_eq!(ports_of(&held.landlock), (Vec::new(), abi >= 4), "ABI {abi}");
            assert!(rules.iter().all(|(path, _)| path != Path::new("/dev/tty")), "ABI {abi}: no terminal");
            for device in ["/dev/zero", "/dev/urandom"] {
                let given: Vec<u64> = rules.iter().filter(|(path, _)| path == Path::new(device)).map(|(_, access)| *access).collect();
                assert_eq!(given, [READ_FILE | WRITE_FILE], "ABI {abi}: {device}");
            }
        }
        if abi() < 1 {
            eprintln!("SKIPPED: no Landlock in this kernel");
            return;
        }
        // As this kernel holds it, and as the first with Landlock would.
        for abi in [1, abi()] {
            let run = |script: &str| {
                let held = held_vmm(&grants, abi).unwrap();
                let mut command = std::process::Command::new("/bin/sh");
                command.arg("-c").arg(script).current_dir(&root).stderr(std::process::Stdio::null());
                // SAFETY: `enter_held` makes system calls alone, on data made before.
                unsafe { command.pre_exec(move || enter_held(&held)) };
                command.status().unwrap().success()
            };
            // Each program in the shell's own place: it starts none beside it.
            for own in ["exec cat image > own/copy", "exec mv own/copy own/moved", "exec cat own/moved > own/sub/copy", "exec rm own/moved own/sub/copy", "printf '#!/bin/sh\n' > own/run", "exec chmod 700 own/run"] {
                assert!(run(own), "ABI {abi}: {own}");
            }
            for out in ["exec cat secret", "echo x > secret", "echo x > image", "echo x > new", "exec ln secret own/linked", "exec own/run"] {
                assert!(!run(out), "ABI {abi}: {out}");
            }
            for swap in ["exec ln -s /etc own/link", "exec mkdir own/new", "exec mkfifo own/pipe", "exec mv own/sub own/aside", "exec rmdir own/empty", "exec ln own/kept own/sub/kept"] {
                assert!(!run(swap), "ABI {abi}: {swap}");
            }
            assert!(run("exec cat image") && !run("cat image; exit 0"), "ABI {abi}: a program beside it");
            // SAFETY: takes nothing and cannot fail.
            if unsafe { libc::geteuid() } == 0 {
                assert!(run("while read -r name value; do [ \"$name\" = CapEff: ] && [ \"$value\" = 0000000000000000 ] && exit 0; done < /proc/self/status; exit 1"), "ABI {abi}: root keeps no capability");
            }
        }
        assert_eq!(std::fs::read_to_string(root.join("secret")).unwrap(), "kept");
        let _ = std::fs::remove_dir_all(root);
    }

    /// A held VMM makes no process, by the C library's `fork` or by any call
    /// under it: what each gives is an error, and there is no child.
    #[test]
    fn a_vmm_makes_no_process_that_would_outlive_it() {
        if abi() < 1 {
            eprintln!("SKIPPED: no Landlock in this kernel");
            return;
        }
        let held = held_vmm(&[Grant { path: "/".into(), dir: true, access: Access::ReadRun }], abi()).unwrap();
        // SAFETY: takes nothing; the child makes system calls alone, and exits.
        let pid = unsafe { libc::fork() };
        assert!(pid >= 0);
        if pid == 0 {
            // SAFETY: as above. A child any of these makes exits at once.
            unsafe {
                if enter_held(&held).is_err() {
                    libc::_exit(100);
                }
                // As `fork`, `vfork` (its memory not shared, for a test that
                // fails to end well) and `posix_spawn` ask it, and with a flag
                // no thread is without.
                for (n, flags) in [libc::SIGCHLD, libc::CLONE_VFORK | libc::SIGCHLD, libc::CLONE_PARENT | libc::SIGCHLD, 0].into_iter().enumerate() {
                    match libc::syscall(libc::SYS_clone, flags as libc::c_ulong, 0usize, 0usize, 0usize, 0usize) {
                        0 => libc::_exit(0),
                        -1 if *libc::__errno_location() == libc::EPERM => {}
                        _ => libc::_exit(1 + n as libc::c_int),
                    }
                }
                #[cfg(target_arch = "x86_64")]
                match libc::syscall(libc::SYS_fork) {
                    0 => libc::_exit(0),
                    -1 if *libc::__errno_location() == libc::EPERM => {}
                    _ => libc::_exit(11),
                }
                match libc::fork() {
                    0 => libc::_exit(0),
                    -1 => {}
                    _ => libc::_exit(12),
                }
                libc::_exit(0)
            }
        }
        assert_eq!(exit_of(pid), 0, "a process was made");
    }

    /// Root's VMM opens what its owner and mode let it, not what root could.
    #[test]
    fn what_a_held_program_may_open_is_asked_without_roots_rights() {
        use std::os::unix::fs::{PermissionsExt, chown};
        let at = std::env::temp_dir().join(format!("pill-held-access-{}", std::process::id()));
        std::fs::write(&at, "").unwrap();
        let mode = |mode: u32| std::fs::set_permissions(&at, std::fs::Permissions::from_mode(mode)).unwrap();
        mode(0o600);
        read_write_held(&at).expect("its own");
        mode(0o400);
        assert_eq!(read_write_held(&at).unwrap_err().raw_os_error(), Some(libc::EACCES), "its own, to read alone");
        assert_eq!(read_write_held(&at.join("none")).unwrap_err().raw_os_error(), Some(libc::ENOTDIR));
        // SAFETY: takes nothing and cannot fail.
        if unsafe { libc::geteuid() } == 0 {
            chown(&at, Some(65534), Some(65534)).unwrap();
            mode(0o660);
            assert_eq!(read_write_held(&at).unwrap_err().raw_os_error(), Some(libc::EACCES), "another's");
            // This thread kept what it had.
            std::fs::OpenOptions::new().read(true).write(true).open(&at).unwrap();
            mode(0o666);
            read_write_held(&at).expect("anyone's");
        } else {
            eprintln!("SKIPPED in part: another user's file takes root to make");
        }
        let _ = std::fs::remove_file(&at);
    }

    /// Root in a container that kept `CAP_DAC_OVERRIDE` and not `CAP_SETPCAP` may take
    /// nothing out of its bounding set: what it starts held has no capability all the
    /// same, and opens what [`read_write_held`] says it may, and no more.
    #[test]
    fn a_held_program_of_roots_has_no_capability_though_none_may_be_dropped() {
        use std::os::unix::fs::{PermissionsExt, chown};
        use std::os::unix::process::CommandExt;
        // SAFETY: takes nothing and cannot fail.
        if abi() < 1 || unsafe { libc::geteuid() } != 0 {
            eprintln!("SKIPPED: it takes root, and Landlock");
            return;
        }
        const DAC_OVERRIDE: u32 = 1 << 1;
        let dir = std::env::temp_dir().join(format!("pill-held-caps-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let at = dir.join("anothers");
        std::fs::write(&at, "read").unwrap();
        chown(&at, Some(65534), Some(65534)).unwrap();
        std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o600)).unwrap();
        let run = |held: Option<Held>| {
            let mut command = std::process::Command::new("/bin/sh");
            command.arg("-c").arg("grep -E '^Cap(Inh|Prm|Eff|Amb)' /proc/self/status; cat \"$1\"").arg("sh").arg(&at);
            // SAFETY: system calls alone, on data made before the fork.
            unsafe {
                command.pre_exec(move || {
                    let (head, only) = ([CAPABILITY_VERSION, 0], [DAC_OVERRIDE, DAC_OVERRIDE, 0, 0, 0, 0]);
                    check(libc::syscall(libc::SYS_capset, head.as_ptr(), only.as_ptr()) as libc::c_int)?;
                    held.as_ref().map_or(Ok(()), enter_held)
                });
            }
            let ran = command.output().unwrap();
            assert!(!ran.stdout.is_empty(), "it did not run: {ran:?}");
            String::from_utf8(ran.stdout).unwrap()
        };
        let free = run(None);
        assert!(free.ends_with("read") && !free.contains("CapEff:\t0000000000000000"), "the premise, that root is given its bounding set again: {free}");
        let system = ["/usr", "/bin", "/lib", "/lib64", "/etc", "/proc"].into_iter().filter(|path| Path::new(path).exists());
        let grants: Vec<Grant> = system.map(PathBuf::from).chain([dir.clone()]).map(|path| Grant { dir: path.is_dir(), path, access: Access::ReadRun }).collect();
        // (A VMM starts no process of its own, so the shell could run nothing: a reader.)
        let held = run(Some(Held { landlock: grants_plan(&grants, (DEVICES, READ_FILE | WRITE_FILE), 0, true, abi()).unwrap(), filter: Some(reader_filter()) }));
        assert_eq!(held, ["Inh", "Prm", "Eff", "Amb"].map(|set| format!("Cap{set}:\t0000000000000000\n")).concat());
        assert_eq!(read_write_held(&at).unwrap_err().raw_os_error(), Some(libc::EACCES), "and that is what was said of it");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A VMM makes `AF_UNIX` streams and no other socket, by no other way; it
    /// still runs a program in its place, starts threads and puts its own filter
    /// on; and a file is not cut short by its path where Landlock would not see it.
    #[test]
    fn a_vmms_filter_leaves_it_its_own_sockets_and_no_network() {
        let errno = |code: libc::c_int| RET_ERRNO | code as u32;
        for abi in 1..=7 {
            let filter = held_vmm(&[], abi).unwrap().filter.expect("a VMM's calls are always held");
            let call = |nr: libc::c_long, args: [u32; 4]| run_filter(&filter, ARCH, nr as u32, args);
            let (stream, datagram, seqpacket) = (libc::SOCK_STREAM as u32, libc::SOCK_DGRAM as u32, libc::SOCK_SEQPACKET as u32);
            for nr in [libc::SYS_socket, libc::SYS_socketpair] {
                for kind in [stream, seqpacket] {
                    assert_eq!(call(nr, [libc::AF_UNIX as u32, kind | libc::SOCK_CLOEXEC as u32, 0, 0]), RET_ALLOW, "ABI {abi}");
                }
                assert_eq!(call(nr, [libc::AF_UNIX as u32, datagram, 0, 0]), errno(libc::EPERM), "ABI {abi}");
                for family in [libc::AF_INET, libc::AF_INET6, libc::AF_NETLINK, libc::AF_PACKET, libc::AF_VSOCK] {
                    for kind in [stream, datagram, libc::SOCK_RAW as u32] {
                        assert_eq!(call(nr, [family as u32, kind, 0, 0]), errno(libc::EAFNOSUPPORT), "ABI {abi}: family {family}");
                    }
                }
            }
            for nr in [libc::SYS_execve, libc::SYS_seccomp, libc::SYS_prctl, libc::SYS_listen, libc::SYS_accept4, libc::SYS_connect, libc::SYS_sendmsg, libc::SYS_ioctl, libc::SYS_ftruncate, libc::SYS_io_setup] {
                assert_eq!(call(nr, [0; 4]), RET_ALLOW, "ABI {abi}: call {nr}");
            }
            // A thread as glibc makes one, and as musl does.
            const THREADS: [u32; 2] = [0x003d_0f00, 0x007d_0f00];
            for thread in THREADS {
                assert_eq!(call(libc::SYS_clone, [thread, 0, 0, 0]), RET_ALLOW, "ABI {abi}");
                for not in [thread & !CLONE_THREAD, thread | libc::CLONE_NEWUSER as u32, thread | libc::CLONE_NEWPID as u32] {
                    assert_eq!(call(libc::SYS_clone, [not, 0, 0, 0]), errno(libc::EPERM), "ABI {abi}: {not:#x}");
                }
            }
            #[cfg(target_arch = "x86_64")]
            for nr in [libc::SYS_fork, libc::SYS_vfork] {
                assert_eq!(call(nr, [0; 4]), errno(libc::EPERM), "ABI {abi}: call {nr}");
            }
            // A program that is no VMM starts others as before.
            for other in [super::filter(), reader_filter(), browser_filter()] {
                assert_eq!(run_filter(&other, ARCH, libc::SYS_clone as u32, [libc::SIGCHLD as u32, 0, 0, 0]), RET_ALLOW);
            }
            for nr in [libc::SYS_io_uring_setup, libc::SYS_ptrace, libc::SYS_mount, libc::SYS_unshare, libc::SYS_bpf] {
                assert_eq!(call(nr, [0; 4]), errno(libc::EPERM), "ABI {abi}: call {nr}");
            }
            assert_eq!(call(libc::SYS_clone3, [0; 4]), errno(libc::ENOSYS), "ABI {abi}");
            assert_eq!(call(libc::SYS_truncate, [0; 4]), if abi < 3 { errno(libc::EPERM) } else { RET_ALLOW }, "ABI {abi}");
            assert_eq!(run_filter(&filter, ARCH ^ 1, 0, [0; 4]), RET_KILL_PROCESS, "ABI {abi}");
        }
    }

    /// A child kept in what it reads: the folders held open and the paths
    /// named, whatever a link leads to; and it writes where it is to alone.
    #[test]
    fn a_reader_reads_beneath_the_folders_held_open_and_nowhere_else() {
        if abi() < 1 {
            eprintln!("SKIPPED: no Landlock in this kernel");
            return;
        }
        let root = std::env::temp_dir().join(format!("pill-reader-plan-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for name in ["own", "room", "out"] {
            std::fs::create_dir_all(root.join(name)).unwrap();
            std::fs::write(root.join(name).join("kept"), "kept\n").unwrap();
        }
        std::fs::write(root.join("named"), "kept\n").unwrap();
        let (own, room) = (std::fs::File::open(root.join("own")).unwrap(), std::fs::File::open(root.join("room")).unwrap());
        std::fs::rename(root.join("own"), root.join("aside")).unwrap();
        std::os::unix::fs::symlink(root.join("out"), root.join("own")).unwrap();
        std::os::unix::fs::symlink(root.join("out/kept"), root.join("aside/link")).unwrap();
        let paths: Vec<PathBuf> = ["/bin", "/usr/bin", "/lib", "/lib64", "/usr/lib", "/usr/lib64", "/etc/ld.so.cache", "/nowhere"].iter().map(PathBuf::from).chain([root.join("named")]).collect();
        let run = |script: &str| {
            let plan = reader_plan(&[own.as_fd()], &paths, &[room.as_fd()], abi()).unwrap();
            let mut command = std::process::Command::new("/bin/sh");
            command.arg("-c").arg(script).current_dir(&root).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
            // SAFETY: `apply` makes system calls alone, on data made before.
            unsafe { command.pre_exec(move || apply(&plan)) };
            command.status().unwrap().success()
        };
        assert!(run("cat aside/kept room/kept named && ls aside && head -c 1 /dev/zero"), "what it is given is read");
        assert!(run("echo x > room/file && cat room/file"), "and written, where it is to write");
        for read in ["cat own/kept", "cat out/kept", "cat aside/link", "ls out", "ls own/"] {
            assert!(!run(read), "{read}");
        }
        for written in ["echo x > aside/file", "echo x > out/file", "echo x > named", "rm aside/kept"] {
            assert!(!run(written), "{written}");
        }
        // Of itself (`exec`: the process the plan was applied to, as another it
        // starts is given none of this), what it needs and no more.
        for own in OWN_PROC.iter().map(|own| own.to_str().unwrap()).filter(|own| Path::new(own).exists()) {
            assert!(run(&format!("exec cat {own}")), "{own}");
        }
        for never in ["cat /proc/self/environ", "cat /proc/self/cmdline", "cat /proc/thread-self/environ", "cat /proc/self/task/$$/environ", "cat /proc/self/cwd/out/kept", "ls /proc/self", "ls /proc/self/fd"] {
            assert!(!run(&format!("exec {never}")), "{never}");
        }
        let _ = std::fs::remove_dir_all(root);
    }

    /// Whether this machine holds a browser; one that was to must.
    fn holds_browsers() -> bool {
        if !browser_works() {
            assert!(std::env::var_os("PILL_REMOTE_BROWSER_REQUIRED").is_none(), "this machine was to hold a browser, and cannot");
            eprintln!("SKIPPED: this machine cannot hold a browser");
        }
        browser_works()
    }

    /// Runs `body` in `namespaces`, as a call that drives a browser runs its
    /// program there: the process that stands for it.
    fn held_in(namespaces: &Namespaces, stage: &Path, body: impl Fn()) -> libc::pid_t {
        let plan = BrowserPlan::new(&ConfinementPolicy::default(), namespaces, stage, Path::new("/")).unwrap();
        // SAFETY: the child makes system calls alone and leaves with _exit.
        unsafe {
            match libc::fork() {
                0 => {
                    // (Running a program closes what is closed on exec.)
                    if enter_browser(&plan).is_err() || libc::syscall(libc::SYS_close_range, 3 as libc::c_uint, libc::c_uint::MAX, 0 as libc::c_uint) != 0 {
                        libc::_exit(1);
                    }
                    body();
                    libc::_exit(0)
                }
                pid => pid,
            }
        }
    }

    fn exit_of(pid: libc::pid_t) -> libc::c_int {
        let mut status = 0;
        // SAFETY: waits for a child of this test's own.
        assert_eq!(unsafe { libc::waitpid(pid, &mut status, 0) }, pid);
        status
    }

    /// A count every process forked from here shares.
    fn shared_count() -> &'static std::sync::atomic::AtomicU64 {
        // SAFETY: a page of its own, zeroed, never given back.
        unsafe {
            let page = libc::mmap(std::ptr::null_mut(), 4096, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED | libc::MAP_ANONYMOUS, -1, 0);
            assert_ne!(page, libc::MAP_FAILED);
            &*page.cast()
        }
    }

    fn until(what: &str, so: impl Fn() -> bool) {
        let since = std::time::Instant::now();
        while !so() {
            assert!(since.elapsed() < std::time::Duration::from_secs(10), "{what}");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }

    /// Nothing outlives a browser's namespaces: not a process that starts
    /// another and is gone, over and over, which no list of processes ever
    /// catches. Each counts as it starts, in memory they share: said to have
    /// ended, not one counts again. And nothing is started there after.
    #[test]
    fn what_forks_and_exits_without_end_ends_with_its_namespaces() {
        use std::sync::atomic::Ordering::SeqCst;
        if !holds_browsers() {
            return;
        }
        let stage = tempdir();
        let count = shared_count();
        for round in 0..100 {
            let (namespaces, _listener) = Namespaces::new(49152).unwrap();
            count.store(0, SeqCst);
            let first = held_in(&namespaces, &stage, || loop {
                count.fetch_add(1, SeqCst);
                // SAFETY: fork(2), then _exit(2) of the one that did.
                unsafe {
                    if split(0).is_ok_and(|child| child != 0) {
                        libc::_exit(0);
                    }
                }
            });
            exit_of(first);
            until("it runs on", || count.load(SeqCst) > 20);
            assert!(!namespaces.ended(), "round {round}");
            assert!(namespaces.end_all(), "round {round}");
            let at = count.load(SeqCst);
            std::thread::sleep(std::time::Duration::from_millis(10));
            assert_eq!(count.load(SeqCst), at, "round {round}: something runs on");
            assert!(namespaces.ended() && !namespaces.holds_any(), "round {round}");
            let late = exit_of(held_in(&namespaces, &stage, || {
                count.fetch_add(1, SeqCst);
            }));
            assert!(libc::WIFEXITED(late) && libc::WEXITSTATUS(late) == 1 && count.load(SeqCst) == at, "nothing is started in them after");
        }
        let _ = std::fs::remove_dir(stage);
    }

    /// They end by themselves with the node that made them, however it went:
    /// the kernel closes what their first process waits on.
    #[test]
    fn a_browsers_namespaces_end_with_the_node() {
        use std::sync::atomic::Ordering::SeqCst;
        if !holds_browsers() {
            return;
        }
        let stage = tempdir();
        let count = shared_count();
        let (namespaces, _listener) = Namespaces::new(49152).unwrap();
        let call = held_in(&namespaces, &stage, || loop {
            count.fetch_add(1, SeqCst);
            // SAFETY: waits a moment.
            unsafe { libc::usleep(1000) };
        });
        until("it runs", || count.load(SeqCst) > 5);
        let nothing = std::fs::File::open("/dev/null").unwrap();
        // SAFETY: another file in the place of the one held, which is closed.
        assert!(unsafe { libc::dup3(nothing.as_raw_fd(), namespaces._held.as_raw_fd(), libc::O_CLOEXEC) } >= 0);
        until("they end", || namespaces.ended());
        let at = count.load(SeqCst);
        std::thread::sleep(std::time::Duration::from_millis(20));
        assert_eq!(count.load(SeqCst), at);
        assert!(libc::WIFSIGNALED(exit_of(call)));
        let _ = std::fs::remove_dir(stage);
    }

    /// A call's program ends as it does by itself, by its exit or a signal, and
    /// ends should the process that stands for it be killed.
    #[test]
    fn a_held_program_ends_as_the_process_that_stands_for_it_does() {
        use std::sync::atomic::Ordering::SeqCst;
        if !holds_browsers() {
            return;
        }
        let stage = tempdir();
        let (namespaces, _listener) = Namespaces::new(49152).unwrap();
        // SAFETY: each ends itself.
        let exits = exit_of(held_in(&namespaces, &stage, || unsafe { libc::_exit(7) }));
        assert!(libc::WIFEXITED(exits) && libc::WEXITSTATUS(exits) == 7);
        // SAFETY: as above.
        let killed = exit_of(held_in(&namespaces, &stage, || unsafe {
            libc::kill(libc::getpid(), libc::SIGKILL);
        }));
        assert!(libc::WIFSIGNALED(killed) && libc::WTERMSIG(killed) == libc::SIGKILL);
        let count = shared_count();
        let runs = held_in(&namespaces, &stage, || loop {
            count.fetch_add(1, SeqCst);
            // SAFETY: waits a moment.
            unsafe { libc::usleep(1000) };
        });
        until("it runs", || count.load(SeqCst) > 5);
        // SAFETY: kill(2) of this test's own child.
        unsafe { libc::kill(runs, libc::SIGKILL) };
        exit_of(runs);
        std::thread::sleep(std::time::Duration::from_millis(50));
        let at = count.load(SeqCst);
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert_eq!(count.load(SeqCst), at, "it ended too");
        assert!(!namespaces.ended(), "and they go on");
        let _ = std::fs::remove_dir(stage);
    }

    /// The first process in a browser's namespaces, which what is in there may
    /// name, keeps nothing the node knew, and holds one descriptor.
    #[test]
    fn the_first_process_of_a_browsers_namespaces_knows_nothing_of_the_nodes() {
        use std::io::{Read, Seek};
        if !holds_browsers() {
            return;
        }
        // More than any stack's own region holds beside it.
        let known = b"what the node knows".repeat(200_000);
        let (namespaces, _listener) = Namespaces::new(49152).unwrap();
        until("it is forgotten", || {
            let mut said = vec![1u8; known.len()];
            let mut memory = std::fs::File::open(format!("/proc/{}/mem", namespaces.first)).unwrap();
            memory.seek(std::io::SeekFrom::Start(known.as_ptr() as u64)).unwrap();
            memory.read_exact(&mut said).unwrap();
            said.iter().all(|byte| *byte == 0)
        });
        assert_eq!(std::fs::read_dir(format!("/proc/{}/fd", namespaces.first)).unwrap().count(), 1);
        assert!(known.starts_with(b"what the node knows"), "and the node knows it still");
    }

    #[test]
    fn only_a_process_own_written_memory_is_read_of_its_maps() {
        let said = "00400000-00452000 r-xp 00000000 08:02 173521 /usr/bin/x\n00651000-00652000 rw-p 00051000 08:02 173521 /usr/bin/x\n00e03000-00e24000 rw-p 00000000 00:00 0 [heap]\n7f0000000000-7f0000021000 rw-p 00000000 00:00 0 \n7f0000021000-7f0004000000 ---p 00000000 00:00 0 \n7f1000000000-7f1000001000 rw-s 00000000 00:01 1027 /dev/zero (deleted)\n7f2000000000-7f2000001000 rw-p 00000000 00:00 0 [anon: a 1 name]\n7ffff0000000-7ffff0021000 rw-p 00000000 00:00 0 [stack]\n";
        let mut regions = Regions::default();
        let found: Vec<(usize, usize)> = said.bytes().filter_map(|byte| regions.next(byte)).collect();
        assert_eq!(found, [(0xe03000, 0xe24000), (0x7f0000000000, 0x7f0000021000), (0x7f2000000000, 0x7f2000001000), (0x7ffff0000000, 0x7ffff0021000)]);
    }

    fn tempdir() -> PathBuf {
        static NTH: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!("pill-namespaces-{}-{}", std::process::id(), NTH.fetch_add(1, std::sync::atomic::Ordering::SeqCst)));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }
}
