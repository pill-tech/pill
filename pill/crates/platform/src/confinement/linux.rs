//! Linux's confinement, as system calls alone: Landlock for files, programs
//! and TCP ports, seccomp for sockets and what could leave the sandbox, and a
//! user and network namespace where the kernel allows one. Made ready in the
//! parent ([`Plan`], [`ChildPlan`], [`Held`]), applied in the child between
//! fork and exec ([`enter`], [`enter_held`]) on data made before the fork.
//!
//! What holds an integration's run, a reader or a probe (the node's) and a
//! channel plugin (the hub's `pill-plugin`): one filter and one ruleset
//! builder for all of them.

use std::ffi::CString;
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
///   clone with a CLONE_NEW* flag             -> EPERM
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

/// The sockets a filter lets a run make.
#[derive(Clone, Copy, PartialEq)]
enum Sockets {
    /// TCP alone, to its proxy ([`filter`]).
    Proxied,
    /// Any of the internet's, and netlink's ([`reader_filter`]).
    Internet,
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
    if sockets == Sockets::Proxied {
        a.jump(JEQ_K, libc::SYS_sendto as u32, "fastopen_arg3", true);
        a.jump(JEQ_K, libc::SYS_sendmmsg as u32, "fastopen_arg3", true);
        a.jump(JEQ_K, libc::SYS_sendmsg as u32, "fastopen_arg2", true);
        a.jump(JEQ_K, libc::SYS_setsockopt as u32, "setsockopt", true);
    }
    a.op(RET_K, RET_ALLOW);
    a.label("clone");
    a.op(LD_W_ABS, ARG0);
    a.jump(JSET_K, CLONE_NEW, "eperm", true);
    a.op(RET_K, RET_ALLOW);
    a.label("socket");
    a.op(LD_W_ABS, ARG0);
    let inet = if sockets == Sockets::Proxied { "inet" } else { "allow" };
    a.jump(JEQ_K, libc::AF_INET as u32, inet, true);
    a.jump(JEQ_K, libc::AF_INET6 as u32, inet, true);
    if sockets == Sockets::Internet {
        a.jump(JEQ_K, libc::AF_NETLINK as u32, "allow", true);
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

/// No capability left to gain on exec (a run as root keeps none).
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

/// What a child held by [`held_reader`] or [`held_probe`] may do with a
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

/// What a reader or a probe is held to (the node's `data_walls`), made
/// ready before the fork: its files, and for a reader its system calls.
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
    grants_plan(grants, scoped, own_proc, abi)
}

/// [`files_plan`] on any kernel with Landlock (`abi` at least 1).
fn grants_plan(grants: &[Grant], scoped: u64, own_proc: bool, abi: i64) -> Result<Plan, String> {
    let fs = handled_fs(abi);
    let size = match abi {
        ..=3 => 8,
        4 | 5 => 16,
        _ => std::mem::size_of::<RulesetAttr>(),
    };
    let mut rules = Vec::new();
    for path in DEVICES.iter().map(Path::new).filter(|path| path.exists()) {
        rules.push(rule(path, READ_FILE | WRITE_FILE | IOCTL_DEV, fs)?);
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
/// `paths`, those that are there; its own process's `/proc` entry; and the
/// few devices every program uses. What is there and how large it is it may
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
    // Opened in the child, so it is the child's own.
    rules.push(Rule { at: At::Path(c"/proc/self".into()), access: READ_DATA & fs });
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
    let mut landlock = grants_plan(grants, SCOPE_ABSTRACT_UNIX | SCOPE_SIGNAL, true, abi)?;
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

/// Applies `held` to this process between fork and exec, as [`enter`]
/// does a proxied run's: system calls alone, and any failure and the
/// program never runs. Neither keeps a descriptor of its parent's; a reader
/// keeps no capability either.
pub fn enter_held(held: &Held) -> std::io::Result<()> {
    if held.filter.is_some() {
        drop_capabilities();
    }
    apply(&held.landlock)?;
    close_inherited()?;
    if let Some(filter) = &held.filter {
        seccomp(filter)?;
    }
    Ok(())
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
        let _ = std::fs::remove_dir_all(root);
    }
}
