//! pill-vm-krun: runs one Linux microVM with libkrun for pill-node.
//!
//!   pill-vm-krun probe   prints {"available":bool,"reason":string|null,"code":string|null}
//!   pill-vm-krun serve   framed JSON on stdin/stdout, one VM per process
//!
//! The frames and messages are `pill-vm-darwin`'s (`pill/docs/microvm.md`):
//! four bytes of big-endian length, then a JSON object. `boot` configures
//! libkrun and enters the VM on the main thread (`krun_start_enter` never
//! returns while the VM runs); a second thread answers `boot` once the VM's
//! exec socket is up, then `balloon`, `save` and `stop`. libkrun cannot save
//! a VM's state, so `save` is refused and pill-node stops the VM instead.
//!
//! The vsock device is made with no TSI: the guest's sockets reach nothing
//! through it but the exec port. Nothing from this process's environment
//! enters the guest.
//!
//! With `network` in `boot`'s params the VM gets a virtio-net device whose
//! frames go over a datagram socketpair to `pill-vm-net` (`../net`), which
//! the helper starts for it before confining itself: the network process
//! decides what the guest reaches (no host loopback, no cloud metadata, the
//! tailnet and the LAN as told). It ends when the helper does.
//!
//! Before the VM starts the helper confines itself (`confine.rs`): the VMM,
//! which does the guest's I/O with this process's rights, then reaches only
//! the image, the instance folder and the shares, and runs no program.
//!
//! Linux and macOS link libkrun 1.19 (`ffi.rs`, `libkrun.sh`). Windows
//! (internal pre-release, `windows.rs`) links libkrun 2.0 on the Windows
//! Hypervisor Platform (`ffi_windows.rs`, `build-windows.sh`), boots the
//! image's kernel through pill-krunfw (`krunfw/`), and adds
//! `pill-vm-krun probe --whp-only`, the hypervisor alone. There a
//! confinement is given to a process only when it is made, so `serve` is a
//! supervisor and the VM runs in the confined worker it makes,
//! `pill-vm-krun vmm` (not for pill-node to call).

mod confine;
#[cfg(unix)]
mod ffi;
#[cfg(windows)]
#[path = "ffi_windows.rs"]
mod ffi;
#[cfg(any(windows, test))]
#[cfg_attr(not(windows), allow(dead_code))]
mod net;
#[cfg(windows)]
mod windows;

#[cfg(unix)]
use std::ffi::CString;
use std::fs::File;
use std::io::{Read, Write};
#[cfg(unix)]
use std::os::fd::FromRawFd;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use serde_json::{Value, json};

#[cfg(windows)]
use windows::{exit_now, hypervisor, input_closed, socket_exists};

fn log(message: &str) {
    eprintln!("pill-vm-krun: {message}");
}

// MARK: framing

/// The protocol's output: what stdout was when the helper started. Stdout
/// itself is pointed at stderr before libkrun runs, so nothing libkrun prints
/// lands in a frame.
static OUT: OnceLock<Mutex<File>> = OnceLock::new();
/// The `boot` request's id, while it waits for its answer (0: none waits).
static BOOT_ID: AtomicU64 = AtomicU64::new(0);
/// The VM is up and `boot` was answered.
static BOOTED: AtomicBool = AtomicBool::new(false);
/// The helper is ending the VM itself: its end is not news.
static STOPPING: AtomicBool = AtomicBool::new(false);

fn write_frame(object: &Value) {
    let Some(out) = OUT.get() else { return };
    let body = object.to_string().into_bytes();
    let mut frame = Vec::with_capacity(4 + body.len());
    frame.extend_from_slice(&(body.len() as u32).to_be_bytes());
    frame.extend_from_slice(&body);
    let mut out = out.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if out.write_all(&frame).and_then(|()| out.flush()).is_err() {
        // pill-node is gone: so is the VM.
        exit_now(1);
    }
}

/// Ends the process now: no exit handlers, no destructors.
#[cfg(unix)]
fn exit_now(code: i32) -> ! {
    // SAFETY: ending the process; nothing is left to clean up.
    unsafe { libc::_exit(code) }
}

/// Whether the socket libkrun makes is there yet.
#[cfg(unix)]
fn socket_exists(path: &str) -> bool {
    Path::new(path).exists()
}

fn reply(id: &Value, result: Value) {
    write_frame(&json!({ "id": id, "result": result }));
}

fn fail(id: &Value, message: &str) {
    write_frame(&json!({ "id": id, "error": message }));
}

const MOST: usize = 16 << 20;

/// One frame, or `None` at the end of input.
fn read_frame(from: &mut File) -> Option<Value> {
    loop {
        let mut head = [0u8; 4];
        from.read_exact(&mut head).ok()?;
        let len = u32::from_be_bytes(head) as usize;
        if len > MOST {
            log(&format!("a frame of {len} bytes is too large"));
            return None;
        }
        let mut body = vec![0u8; len];
        from.read_exact(&mut body).ok()?;
        match serde_json::from_slice::<Value>(&body) {
            Ok(value) if value.is_object() && value.get("id").is_some() => return Some(value),
            _ => log("ignoring a frame that is not a request"),
        }
    }
}

// MARK: probe

struct Unavailable {
    code: &'static str,
    reason: String,
}

fn no(code: &'static str, reason: impl Into<String>) -> Unavailable {
    Unavailable { code, reason: reason.into() }
}

#[cfg(target_os = "linux")]
fn hypervisor() -> Result<(), Unavailable> {
    const KVM_GET_API_VERSION: libc::c_ulong = 0xAE00;
    // SAFETY: open(2) of a NUL-terminated path; the descriptor is closed below.
    let fd = unsafe { libc::open(c"/dev/kvm".as_ptr(), libc::O_RDWR | libc::O_CLOEXEC) };
    if fd < 0 {
        let err = std::io::Error::last_os_error();
        return Err(match err.raw_os_error() {
            Some(libc::EACCES | libc::EPERM) => no("not_allowed", format!("/dev/kvm: {err} (add this user to the kvm group, or give it access with a udev rule)")),
            _ => no("no_hardware", format!("/dev/kvm: {err} (a VM inside a VM needs nested virtualisation)")),
        });
    }
    // SAFETY: a KVM ioctl with no argument on the descriptor just opened.
    let version = unsafe { libc::ioctl(fd, KVM_GET_API_VERSION as _) };
    // SAFETY: closing the descriptor opened above.
    unsafe { libc::close(fd) };
    if version != 12 {
        return Err(no("no_hardware", format!("KVM answers API version {version}, not 12")));
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn hypervisor() -> Result<(), Unavailable> {
    if !cfg!(target_arch = "aarch64") {
        return Err(no("unsupported_cpu", "libkrun runs on Apple silicon only; Intel Macs use Virtualization.framework"));
    }
    let mut supported: libc::c_int = 0;
    let mut size = std::mem::size_of::<libc::c_int>();
    // SAFETY: sysctlbyname reading an int into a buffer of its size.
    let read = unsafe { libc::sysctlbyname(c"kern.hv_support".as_ptr(), (&mut supported as *mut libc::c_int).cast(), &mut size, std::ptr::null_mut(), 0) };
    if read != 0 || supported != 1 {
        return Err(no("no_hardware", "kern.hv_support is not 1"));
    }
    // A VM made and let go at once: the hypervisor entitlement is there.
    // SAFETY: Hypervisor.framework calls with a NULL configuration.
    let made = unsafe { ffi::hv_vm_create(std::ptr::null_mut()) };
    if made != 0 {
        const HV_DENIED: i32 = 0xfae9_4007_u32 as i32;
        return Err(if made == HV_DENIED {
            no("not_allowed", "hv_vm_create was denied: the helper is not signed with com.apple.security.hypervisor")
        } else {
            no("no_hardware", format!("hv_vm_create failed ({made:#x})"))
        });
    }
    // SAFETY: the VM made just above.
    unsafe { ffi::hv_vm_destroy() };
    Ok(())
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn hypervisor() -> Result<(), Unavailable> {
    Err(no("unsupported_os", "pill-vm-krun runs on Linux, macOS and Windows"))
}

fn unavailable() -> Option<Unavailable> {
    if let Err(why) = hypervisor() {
        return Some(why);
    }
    if let Err(why) = confine::available() {
        return Some(no("no_confinement", why));
    }
    // libkrun 2.0 (Windows) is built with block devices by build-windows.sh
    // and has no feature query.
    #[cfg(unix)]
    // SAFETY: a plain query of the linked library.
    if unsafe { ffi::krun_has_feature(ffi::KRUN_FEATURE_BLK) } != 1 {
        return Some(no("no_blk", "libkrun was built without block devices (BLK=1)"));
    }
    None
}

fn probe() -> ! {
    let found = unavailable();
    let said = match &found {
        None => json!({ "available": true, "reason": null, "code": null }),
        Some(why) => json!({ "available": false, "reason": why.reason, "code": why.code }),
    };
    println!("{said}");
    std::process::exit(0)
}

// MARK: boot

fn text<'a>(params: &'a Value, key: &str) -> Result<&'a str, String> {
    params[key].as_str().filter(|s| !s.is_empty()).ok_or_else(|| format!("missing parameter \"{key}\""))
}

#[cfg(unix)]
fn c(text: &str) -> Result<CString, String> {
    CString::new(text).map_err(|_| format!("{text:?} has a NUL in it"))
}

#[cfg(unix)]
fn file(params: &Value, key: &str) -> Result<CString, String> {
    let path = text(params, key)?;
    if !Path::new(path).is_absolute() || !Path::new(path).is_file() {
        return Err(format!("{key} not found: {path}"));
    }
    c(path)
}

fn number(params: &Value, key: &str) -> Result<u64, String> {
    params[key].as_u64().ok_or_else(|| format!("missing or negative number \"{key}\""))
}

#[cfg(unix)]
fn check(what: &str, rc: i32) -> Result<(), String> {
    if rc < 0 {
        return Err(format!("{what}: {}", std::io::Error::from_raw_os_error(-rc)));
    }
    Ok(())
}

/// The kernel's format: what the image says, else what the machine's
/// kernels are (an arm64 `Image`, an x86_64 ELF `vmlinux`).
fn kernel_format(params: &Value) -> Result<u32, String> {
    match params["kernel_format"].as_str() {
        None | Some("") => Ok(if cfg!(target_arch = "aarch64") { ffi::KRUN_KERNEL_FORMAT_RAW } else { ffi::KRUN_KERNEL_FORMAT_ELF }),
        Some("raw") => Ok(ffi::KRUN_KERNEL_FORMAT_RAW),
        Some("elf") => Ok(ffi::KRUN_KERNEL_FORMAT_ELF),
        Some("image_gz") => Ok(ffi::KRUN_KERNEL_FORMAT_IMAGE_GZ),
        Some("image_zstd") => Ok(ffi::KRUN_KERNEL_FORMAT_IMAGE_ZSTD),
        Some(other) => Err(format!("kernel_format {other:?} is not one libkrun boots")),
    }
}

fn valid_tag(tag: &str) -> bool {
    !tag.is_empty() && tag.len() <= 36 && tag.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// `cmdline` with every tag of `ro_tags` in its `pill.shares.ro=`, by which
/// the image's `init` mounts those shares read only: libkrun refuses the
/// guest's writes to them, but virtio-fs does not tell the guest. Tags it
/// names already stay, first and once each, in one argument. Unchanged with
/// no read-only share, or without the `pill.shares=` that has `init` mount any
/// (not Pill's image).
pub(crate) fn with_ro_shares_cmdline(cmdline: &str, ro_tags: &[&str]) -> String {
    const RO: &str = "pill.shares.ro=";
    if ro_tags.is_empty() || !cmdline.split_whitespace().any(|word| word.starts_with("pill.shares=")) {
        return cmdline.to_owned();
    }
    let (named, mut words): (Vec<&str>, Vec<&str>) = cmdline.split_whitespace().partition(|word| word.starts_with(RO));
    let mut tags: Vec<&str> = Vec::new();
    for tag in named.iter().flat_map(|word| word[RO.len()..].split(',')).chain(ro_tags.iter().copied()) {
        if !tag.is_empty() && !tags.contains(&tag) {
            tags.push(tag);
        }
    }
    let arg = format!("{RO}{}", tags.join(","));
    if named == [arg.as_str()] {
        return cmdline.to_owned();
    }
    words.push(&arg);
    words.join(" ")
}

/// Parses "aa:bb:cc:dd:ee:ff".
fn mac(text: &str) -> Result<[u8; 6], String> {
    let parts: Vec<u8> = text.split(':').filter_map(|p| (p.len() == 2).then(|| u8::from_str_radix(p, 16).ok()).flatten()).collect();
    <[u8; 6]>::try_from(parts.as_slice()).map_err(|_| format!("{text:?} is not a MAC address"))
}

/// The Seatbelt profile pill-vm-net runs in on macOS: its own program, the
/// system's libraries, the files a resolver reads, its log, and the network
/// (it is the VM's way out; its policy is its own).
#[cfg(target_os = "macos")]
fn net_profile(program: &Path, log: &Path) -> String {
    let q = |p: &Path| format!("\"{}\"", p.to_string_lossy().replace('\\', "\\\\").replace('"', "\\\""));
    // Seatbelt matches the real path: /tmp and /var are links into
    // /private, and the log does not exist yet (its folder does).
    let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_owned());
    let real_log = log.parent().map_or_else(|| log.to_owned(), |dir| real(dir).join(log.file_name().unwrap_or_default()));
    let programs = [program.to_owned(), real(program)];
    let logs = [log.to_owned(), real_log];
    let mut above = Vec::new();
    for path in programs.iter().chain(&logs) {
        for dir in path.ancestors().skip(1) {
            above.push(format!("(literal {})", q(dir)));
        }
    }
    let any = |paths: &[std::path::PathBuf]| paths.iter().map(|p| format!("(literal {})", q(p))).collect::<Vec<_>>().join(" ");
    // libSystem reads the root folder itself before main: its names only.
    format!(
        "(version 1)\n(deny default)\n\
         (allow process-exec {program})\n\
         (allow file-read-data (literal \"/\"))\n\
         (allow process-info* (target self))\n(allow signal (target self))\n(allow sysctl-read)\n\
         (allow file-read* {program} (subpath \"/usr/lib\") (subpath \"/System/Library\") (subpath \"/private/var/db/dyld\") (subpath \"/System/Cryptexes\") \
           (literal \"/dev/null\") (literal \"/dev/urandom\") (literal \"/dev/random\") \
           (literal \"/etc/resolv.conf\") (literal \"/private/etc/resolv.conf\") (literal \"/var/run/resolv.conf\") (literal \"/private/var/run/resolv.conf\") \
           (literal \"/etc/hosts\") (literal \"/private/etc/hosts\") (literal \"/etc/services\") (literal \"/private/etc/services\") (literal \"/etc/protocols\") (literal \"/private/etc/protocols\"))\n\
         (allow file-read-metadata (literal \"/\") (literal \"/etc\") (literal \"/private\") (literal \"/private/etc\") (literal \"/var\") (literal \"/private/var\") (literal \"/var/run\") (literal \"/private/var/run\") {above})\n\
         (allow file-read* file-write* {log})\n\
         (allow network* system-socket)\n\
         (allow mach-lookup (global-name \"com.apple.system.logger\") (global-name \"com.apple.SystemConfiguration.configd\") (global-name \"com.apple.dnssd.service\") (global-name \"com.apple.mDNSResponder\"))\n",
        program = any(&programs),
        log = any(&logs),
        above = above.join(" "),
    )
}

/// Starts pill-vm-net for the VM's network device: a datagram socketpair,
/// its end as fd 3. Returns the VM's end, for libkrun. On macOS it runs in a
/// Seatbelt profile of its own; on Linux it confines itself (Landlock) and
/// dies with this process (PR_SET_PDEATHSIG, from this thread, which runs
/// the VM for as long as it lives).
#[cfg(unix)]
fn start_network(net: &Value) -> Result<i32, String> {
    let program = text(net, "program")?;
    if !Path::new(program).is_absolute() || !Path::new(program).is_file() {
        return Err(format!("the network program was not found: {program}"));
    }
    let log = text(net, "log")?;
    let mac = text(net, "mac")?;
    let mut fds = [0i32; 2];
    // SAFETY: socketpair into a two-int array.
    if unsafe { libc::socketpair(libc::AF_UNIX, libc::SOCK_DGRAM, 0, fds.as_mut_ptr()) } != 0 {
        return Err(format!("socketpair: {}", std::io::Error::last_os_error()));
    }
    let (vm_end, net_end) = (fds[0], fds[1]);
    for fd in fds {
        // SAFETY: plain fcntl on descriptors made just above.
        unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) };
    }
    // Room for bursts of frames both ways.
    for fd in fds {
        let size: libc::c_int = 4 << 20;
        // SAFETY: setsockopt with an int of its size.
        unsafe {
            libc::setsockopt(fd, libc::SOL_SOCKET, libc::SO_SNDBUF, (&size as *const libc::c_int).cast(), std::mem::size_of::<libc::c_int>() as libc::socklen_t);
            libc::setsockopt(fd, libc::SOL_SOCKET, libc::SO_RCVBUF, (&size as *const libc::c_int).cast(), std::mem::size_of::<libc::c_int>() as libc::socklen_t);
        }
    }
    let args = [
        "--fd".to_owned(),
        "3".to_owned(),
        "--mac".to_owned(),
        mac.to_owned(),
        format!("--lan={}", net["lan"].as_bool().unwrap_or(true)),
        format!("--tailnet={}", net["tailnet"].as_bool().unwrap_or(false)),
        "--log".to_owned(),
        log.to_owned(),
    ];
    #[cfg(target_os = "macos")]
    let mut command = {
        let mut command = std::process::Command::new("/usr/bin/sandbox-exec");
        command.arg("-p").arg(net_profile(Path::new(program), Path::new(log))).arg(program);
        command
    };
    #[cfg(not(target_os = "macos"))]
    let mut command = std::process::Command::new(program);
    command.args(args).env_clear().stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null());
    use std::os::unix::process::CommandExt;
    // SAFETY: async-signal-safe calls only, in the child before exec.
    unsafe {
        command.pre_exec(move || {
            if libc::dup2(net_end, 3) < 0 {
                return Err(std::io::Error::last_os_error());
            }
            #[cfg(target_os = "linux")]
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
            Ok(())
        });
    }
    let spawned = command.spawn();
    // Only pill-vm-net keeps its end: the VM's end closing is its sign to go.
    // SAFETY: closing this process's copy.
    unsafe { libc::close(net_end) };
    match spawned {
        Ok(_child) => Ok(vm_end),
        Err(err) => {
            // SAFETY: closing the unused end.
            unsafe { libc::close(vm_end) };
            Err(format!("the network process did not start: {err}"))
        }
    }
}

/// Takes the overlay for this VM alone: a second helper given the same
/// overlay (a node started twice, a stale helper) is refused instead of two
/// guests writing one disk. Held until the process ends.
#[cfg(unix)]
fn lock_overlay(overlay: &CString) -> Result<(), String> {
    // SAFETY: open(2) of a NUL-terminated path; kept open on purpose.
    let fd = unsafe { libc::open(overlay.as_ptr(), libc::O_RDONLY | libc::O_CLOEXEC) };
    if fd < 0 {
        return Err(format!("the overlay: {}", std::io::Error::last_os_error()));
    }
    // SAFETY: flock on the descriptor just opened.
    if unsafe { libc::flock(fd, libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        let err = std::io::Error::last_os_error();
        // SAFETY: closing it again.
        unsafe { libc::close(fd) };
        return Err(if err.raw_os_error() == Some(libc::EWOULDBLOCK) { "the VM's overlay is in use by another VM".into() } else { format!("locking the overlay: {err}") });
    }
    Ok(())
}

/// Whether pill-node closed its end of the frames (it ended): readable with
/// nothing to read. A request waiting there is left for later.
#[cfg(unix)]
fn input_closed(input: &File) -> bool {
    use std::os::fd::AsRawFd;
    let mut poll = libc::pollfd { fd: input.as_raw_fd(), events: libc::POLLIN, revents: 0 };
    // SAFETY: poll on one descriptor this process owns, not waiting.
    if unsafe { libc::poll(&mut poll, 1, 0) } <= 0 {
        return false;
    }
    if poll.revents & (libc::POLLHUP | libc::POLLERR) != 0 {
        let mut waiting: libc::c_int = 0;
        // SAFETY: FIONREAD into an int.
        return unsafe { libc::ioctl(input.as_raw_fd(), libc::FIONREAD, &mut waiting) } != 0 || waiting == 0;
    }
    let mut waiting: libc::c_int = 0;
    // SAFETY: as above.
    poll.revents & libc::POLLIN != 0 && unsafe { libc::ioctl(input.as_raw_fd(), libc::FIONREAD, &mut waiting) } == 0 && waiting == 0
}

/// Sets up a libkrun context for `params`: its id, and the exec socket.
#[cfg(unix)]
fn configure(params: &Value) -> Result<(u32, String), String> {
    let kernel = file(params, "kernel")?;
    let initrd = match params["initrd"].as_str().filter(|s| !s.is_empty()) {
        Some(_) => Some(file(params, "initrd")?),
        None => None,
    };
    let rootfs = file(params, "rootfs")?;
    let overlay = file(params, "overlay")?;
    lock_overlay(&overlay)?;
    let format = kernel_format(params)?;
    let exec_socket = text(params, "exec_socket")?.to_owned();
    let port = number(params, "guest_port")?;
    let port = u32::try_from(port).ok().filter(|p| *p > 0).ok_or("guest_port is out of range")?;
    // SAFETY: plain queries and context calls; every pointer below is a
    // CString that outlives the call.
    let most = unsafe { ffi::krun_get_max_vcpus() }.clamp(1, 255) as u64;
    let cpus = number(params, "cpus")?.clamp(1, most) as u8;
    let memory = number(params, "memory_mb")?.clamp(256, u64::from(u32::MAX)) as u32;
    unsafe {
        check("krun_set_log_level", ffi::krun_set_log_level(ffi::KRUN_LOG_LEVEL_WARN))?;
        let ctx = ffi::krun_create_ctx();
        check("krun_create_ctx", ctx)?;
        let ctx = ctx as u32;
        check("krun_set_vm_config", ffi::krun_set_vm_config(ctx, cpus, memory))?;
        // The root (vda) read only and shared by every VM, the VM's own
        // overlay (vdb) read-write: the image's init expects them so.
        check("the root disk", ffi::krun_add_disk(ctx, c"root".as_ptr(), rootfs.as_ptr(), true))?;
        check("the overlay disk", ffi::krun_add_disk(ctx, c"overlay".as_ptr(), overlay.as_ptr(), false))?;
        let mut ro_tags = Vec::new();
        for (n, share) in params["shares"].as_array().map(Vec::as_slice).unwrap_or_default().iter().enumerate() {
            let tag = share["tag"].as_str().unwrap_or_default();
            if !valid_tag(tag) {
                return Err(format!("share {n}'s tag {tag:?} is not valid"));
            }
            let path = share["path"].as_str().unwrap_or_default();
            if !Path::new(path).is_absolute() || !Path::new(path).is_dir() {
                return Err(format!("shared folder not found: {path}"));
            }
            let read_only = share["read_only"].as_bool().unwrap_or(false);
            if read_only {
                ro_tags.push(tag);
            }
            // No DAX window (0): the guest's page cache stays the guest's.
            check(&format!("share {tag}"), ffi::krun_add_virtiofs3(ctx, c(tag)?.as_ptr(), c(path)?.as_ptr(), 0, read_only))?;
        }
        let cmdline = c(&with_ro_shares_cmdline(params["cmdline"].as_str().unwrap_or_default(), &ro_tags))?;
        // The network device, through pill-vm-net; none without `network`.
        if let Some(net) = params.get("network").filter(|n| n.is_object()) {
            if ffi::krun_has_feature(ffi::KRUN_FEATURE_NET) != 1 {
                return Err("libkrun was built without network devices (NET=1)".into());
            }
            let address = mac(text(net, "mac")?)?;
            let fd = start_network(net)?;
            check("the network device", ffi::krun_add_net_unixgram(ctx, std::ptr::null(), fd, address.as_ptr(), ffi::COMPAT_NET_FEATURES, 0))?;
        }
        // One vsock device, with no TSI: the guest's sockets reach nothing
        // outside it (its network device is its only way out). Connections
        // to the exec socket go to the guest's port.
        check("krun_disable_implicit_vsock", ffi::krun_disable_implicit_vsock(ctx))?;
        check("krun_add_vsock", ffi::krun_add_vsock(ctx, 0))?;
        // libkrun makes the socket and refuses one that is there already.
        let _ = std::fs::remove_file(&exec_socket);
        check("the exec socket", ffi::krun_add_vsock_port2(ctx, port, c(&exec_socket)?.as_ptr(), true))?;
        if let Some(console) = params["console_log"].as_str().filter(|s| !s.is_empty()) {
            check("the console log", ffi::krun_set_console_output(ctx, c(console)?.as_ptr()))?;
        }
        // Free memory the guest reports goes back to the machine (on macOS
        // this is what actually releases it). Not every build has it.
        let _ = ffi::krun_set_balloon_free_page_reporting_mode(ctx, ffi::KRUN_FREE_PAGE_REPORTING_MODE_REPLACE);
        let initrd = initrd.as_ref().map_or(std::ptr::null(), |i| i.as_ptr());
        check("the kernel", ffi::krun_set_kernel(ctx, kernel.as_ptr(), format, initrd, cmdline.as_ptr()))?;
        Ok((ctx, exec_socket))
    }
}

/// What the VM's helper may reach once confined: the image's files, the
/// overlay, the folders its exec socket and console log are in (the
/// instance folder, but on Windows the socket may have one of its own) and the
/// shares, each as it was given. No other socket `params` names is among them.
fn reach(params: &Value) -> confine::Reach {
    let path = |key: &str| params[key].as_str().filter(|s| !s.is_empty()).map(std::path::PathBuf::from);
    let mut reach = confine::Reach::default();
    reach.read_files.extend(["kernel", "initrd", "rootfs"].into_iter().filter_map(path));
    reach.write_files.extend(path("overlay"));
    reach.instance = path("overlay").as_deref().and_then(Path::parent).map(Path::to_owned);
    for key in ["exec_socket", "console_log"] {
        if let Some(dir) = path(key).as_deref().and_then(Path::parent)
            && !reach.write_dirs.iter().any(|d| d == dir)
        {
            reach.write_dirs.push(dir.to_owned());
        }
    }
    for share in params["shares"].as_array().map(Vec::as_slice).unwrap_or_default() {
        let Some(dir) = share["path"].as_str().map(std::path::PathBuf::from) else { continue };
        reach.shares.push(dir.clone());
        if share["read_only"].as_bool().unwrap_or(false) {
            reach.read_dirs.push(dir);
        } else {
            reach.write_dirs.push(dir);
        }
    }
    reach
}

/// When libkrun ends the process because the guest stopped (it calls
/// `exit`), pill-node hears why. Unix only: libkrun 2.0 on Windows ends with
/// `_exit` (`windows::serve` says how pill-node learns of it there).
#[cfg(unix)]
extern "C" fn on_exit() {
    if STOPPING.load(Ordering::SeqCst) {
        return;
    }
    let waiting = BOOT_ID.swap(0, Ordering::SeqCst);
    if waiting != 0 {
        fail(&json!(waiting), "the VM ended while it booted (see its console log)");
    } else if BOOTED.load(Ordering::SeqCst) {
        write_frame(&json!({ "event": "stopped", "reason": "the guest stopped" }));
    }
}

/// Answers `boot` once libkrun listens on the exec socket, then every
/// request after it. Whether the guest agent answers there is pill-node's to
/// find out (it runs a command): the helper, confined, makes no connection.
fn control(mut input: File, boot: Value, socket: String) {
    let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while !socket_exists(&socket) {
        if input_closed(&input) {
            // pill-node is gone: so is the VM, before it is up.
            log("stdin closed while the VM booted, stopping");
            STOPPING.store(true, Ordering::SeqCst);
            // Ending the process, and the VM with it.
            exit_now(0);
        }
        if std::time::Instant::now() >= until || BOOT_ID.load(Ordering::SeqCst) == 0 {
            if BOOT_ID.swap(0, Ordering::SeqCst) != 0 {
                fail(&boot, "the VM did not make its exec socket in 30 seconds (see its console log)");
            }
            STOPPING.store(true, Ordering::SeqCst);
            // Ending the process, and the VM with it.
            exit_now(1);
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    if BOOT_ID.swap(0, Ordering::SeqCst) == 0 {
        return;
    }
    BOOTED.store(true, Ordering::SeqCst);
    reply(&boot, json!({ "restored": false }));
    serve_requests(&mut input);
}

fn serve_requests(input: &mut File) -> ! {
    while let Some(request) = read_frame(input) {
        let id = &request["id"];
        match request["method"].as_str().unwrap_or_default() {
            // Memory the guest frees goes back through free page reporting:
            // there is no target to set.
            "balloon" => reply(id, json!({})),
            "save" => fail(id, "libkrun cannot save a VM's state"),
            "boot" => fail(id, "the VM is already booted"),
            "stop" => {
                STOPPING.store(true, Ordering::SeqCst);
                reply(id, json!({}));
                // The VM lives in this process; ending it ends the VM.
                exit_now(0);
            }
            other => fail(id, &format!("unknown method \"{other}\"")),
        }
    }
    log("stdin closed, stopping");
    STOPPING.store(true, Ordering::SeqCst);
    exit_now(0)
}

#[cfg(windows)]
use windows::serve;

#[cfg(unix)]
fn serve() -> ! {
    // SAFETY: plain descriptor calls on this process's own standard streams.
    let (input, output) = unsafe {
        let input = libc::fcntl(0, libc::F_DUPFD_CLOEXEC, 3);
        let output = libc::fcntl(1, libc::F_DUPFD_CLOEXEC, 3);
        if input < 0 || output < 0 {
            log("could not take over stdin and stdout");
            libc::_exit(1);
        }
        // libkrun's own use of the standard streams reaches neither frame
        // stream: input is /dev/null, output goes where errors go.
        let null = libc::open(c"/dev/null".as_ptr(), libc::O_RDONLY | libc::O_CLOEXEC);
        if null >= 0 {
            libc::dup2(null, 0);
            libc::close(null);
        }
        libc::dup2(2, 1);
        (File::from_raw_fd(input), File::from_raw_fd(output))
    };
    let _ = OUT.set(Mutex::new(output));
    let mut input = input;
    // SAFETY: registering a plain extern "C" function.
    unsafe { libc::atexit(on_exit) };
    // The sockets libkrun makes are the owner's alone.
    // SAFETY: umask(2) has no failure.
    unsafe { libc::umask(0o077) };
    loop {
        let Some(request) = read_frame(&mut input) else {
            // SAFETY: nothing runs yet.
            unsafe { libc::_exit(0) }
        };
        let id = request["id"].clone();
        match request["method"].as_str().unwrap_or_default() {
            "boot" => {
                let params = request["params"].clone();
                if params["restore_from"].as_str().is_some_and(|s| !s.is_empty()) {
                    log("restore_from is ignored: libkrun boots cold");
                }
                let (ctx, socket) = match configure(&params) {
                    Ok(done) => done,
                    Err(why) => {
                        fail(&id, &why);
                        STOPPING.store(true, Ordering::SeqCst);
                        // SAFETY: nothing was started.
                        unsafe { libc::_exit(1) };
                    }
                };
                // Still one thread: Landlock binds the calling thread only.
                if let Err(why) = confine::apply(&reach(&params)) {
                    fail(&id, &format!("the VM was not started: its helper could not be confined ({why})"));
                    STOPPING.store(true, Ordering::SeqCst);
                    // SAFETY: nothing was started.
                    unsafe { libc::_exit(1) };
                }
                BOOT_ID.store(id.as_u64().unwrap_or(u64::MAX).max(1), Ordering::SeqCst);
                let boot = id.clone();
                std::thread::Builder::new().name("control".into()).spawn(move || control(input, boot, socket)).expect("a thread");
                // SAFETY: the context made above. Returns only on an error.
                let rc = unsafe { ffi::krun_start_enter(ctx) };
                if BOOT_ID.swap(0, Ordering::SeqCst) != 0 {
                    fail(&id, &format!("the VM did not start: {}", std::io::Error::from_raw_os_error(-rc)));
                }
                STOPPING.store(true, Ordering::SeqCst);
                // SAFETY: ending the process.
                unsafe { libc::_exit(1) };
            }
            "stop" => {
                reply(&id, json!({}));
                // SAFETY: nothing runs yet.
                unsafe { libc::_exit(0) };
            }
            "balloon" | "save" => fail(&id, "the VM is not running"),
            other => fail(&id, &format!("unknown method \"{other}\"")),
        }
    }
}

/// `pill-vm-krun try-confined`: confines itself as `boot` would for the
/// paths in its JSON input (`{"params": <boot params>, "read": [paths],
/// "write": [paths], "exec": path or [paths], "connect": "ip:port", "shape":
/// [[how, path]]}`: `symlink`, `mkdir`, `rmdir`, `fifo`, `socket`, `remove`,
/// or `move` and `link`, to a third or the path with `to` for its extension;
/// `"processes": true`, Linux: another process, and a thread), then tries each and prints what happened. The confinement's own test
/// (tests/confine.rs).
#[cfg(unix)]
fn try_confined() -> ! {
    let mut input = String::new();
    let _ = std::io::stdin().read_to_string(&mut input);
    let ask: Value = serde_json::from_str(&input).unwrap_or_default();
    if let Err(why) = confine::apply(&reach(&ask["params"])) {
        println!("{}", json!({ "confined": false, "why": why }));
        std::process::exit(1);
    }
    let mut said = try_reach(&ask);
    let shape: Vec<Value> = ask["shape"].as_array().into_iter().flatten().map(|asked| json!(try_shape(asked).map_or_else(|err| format!("denied: {err}"), |()| "ok".into()))).collect();
    said.insert("shape".into(), json!(shape));
    #[cfg(target_os = "linux")]
    if ask["processes"] == true {
        said.insert("processes".into(), try_processes());
    }
    println!("{}", Value::Object(said));
    std::process::exit(0)
}

/// Another process made by each call that makes one, and a thread: what each says. A
/// process that is made ends at once.
#[cfg(target_os = "linux")]
fn try_processes() -> Value {
    let made = |nr: libc::c_long, flags: libc::c_int| {
        // SAFETY: with no stack of its own a child goes on with a copy of this one's, as
        // `fork`'s does, and does nothing but end. The memory is not shared.
        match unsafe { libc::syscall(nr, flags as libc::c_ulong, 0usize, 0usize, 0usize, 0usize) } {
            0 => unsafe { libc::_exit(0) },
            pid if pid < 0 => format!("denied: {}", std::io::Error::last_os_error()),
            _ => "ok".into(),
        }
    };
    let mut said = json!({
        "clone": made(libc::SYS_clone, libc::SIGCHLD),
        "clone_parent": made(libc::SYS_clone, libc::CLONE_PARENT | libc::SIGCHLD),
        "thread": std::thread::Builder::new().spawn(|| ()).map_or_else(|err| format!("denied: {err}"), |_| "ok".into()),
    });
    #[cfg(target_arch = "x86_64")]
    {
        said["fork"] = json!(made(libc::SYS_fork, 0));
    }
    said
}

/// One change to what is in a folder, `[how, path]` or `[how, path, to]`.
#[cfg(unix)]
fn try_shape(asked: &Value) -> std::io::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let at = Path::new(asked[1].as_str().unwrap_or_default());
    let to = asked[2].as_str().map_or_else(|| at.with_extension("to"), std::path::PathBuf::from);
    match asked[0].as_str().unwrap_or_default() {
        "symlink" => std::os::unix::fs::symlink("/etc", at),
        "mkdir" => std::fs::create_dir(at),
        "rmdir" => std::fs::remove_dir(at),
        "remove" => std::fs::remove_file(at),
        "move" => std::fs::rename(at, to),
        "link" => std::fs::hard_link(at, to),
        "socket" => std::os::unix::net::UnixListener::bind(at).map(drop),
        "fifo" => {
            let path = std::ffi::CString::new(at.as_os_str().as_bytes())?;
            // SAFETY: mkfifo(3) of a NUL-terminated path.
            if unsafe { libc::mkfifo(path.as_ptr(), 0o600) } == 0 { Ok(()) } else { Err(std::io::Error::last_os_error()) }
        }
        how => Err(std::io::Error::other(format!("no such change: {how}"))),
    }
}

/// `try-confined` on Windows: the supervisor's side. The worker is made by
/// the same `confine::spawn` as `serve`'s (`"mode"`: `appcontainer`, the
/// default, or `restricted`; `"lpac"`: whether an AppContainer worker is a
/// less-privileged one, `confine::WORKER_LPAC` when not said), runs
/// `try-confined-worker` with the same input (with this process's id added
/// to `"open_process"` when that is asked) and its answer is printed, with
/// how it ended, what cleaning up left and the SID its ACEs named (`"sid"`).
/// `"af_unix_listen"`: a socket this side listens on, which the worker is
/// given (as pill-vm-net's) and connects to.
///
/// `"unconfined": true` makes no worker: this process tries it all itself,
/// so that what fails only in the confinement is told from what fails here
/// for anyone (the test's baseline).
#[cfg(windows)]
fn try_confined() -> ! {
    let mut input = String::new();
    let _ = std::io::stdin().read_to_string(&mut input);
    let ask: Value = serde_json::from_str(&input).unwrap_or_default();
    fn answer(said: Value, code: i32) -> ! {
        println!("{said}");
        std::process::exit(code)
    }
    if ask["unconfined"] == true {
        let mut said = try_vectors(&ask);
        said.insert("confined".into(), json!(false));
        answer(Value::Object(said), 0)
    }
    let mode = confine::Mode::parse(ask["mode"].as_str()).unwrap_or_else(|why| answer(json!({ "confined": false, "why": why }), 1));
    let lpac = ask["lpac"].as_bool().unwrap_or(confine::WORKER_LPAC);
    // The worker also tries this process, its supervisor (3A's N13).
    let mut for_worker = ask.clone();
    if let Some(pids) = for_worker.get_mut("open_process").and_then(Value::as_array_mut) {
        pids.push(json!(std::process::id()));
    }
    let mut reach = reach(&ask["params"]);
    let listening = match ask["af_unix_listen"].as_str() {
        Some(path) => {
            let socket = windows::af_unix_listen(path).unwrap_or_else(|why| answer(json!({ "confined": false, "why": format!("the test socket: {why}") }), 1));
            reach.sockets.push(path.into());
            Some(socket)
        }
        None => None,
    };
    let mut worker = confine::spawn(&reach, &["try-confined-worker"], mode, lpac).unwrap_or_else(|why| answer(json!({ "confined": false, "why": why, "lpac": lpac }), 1));
    if let Some(mut to) = worker.take_stdin() {
        let _ = to.write_all(for_worker.to_string().as_bytes());
    }
    let mut out = String::new();
    if let Some(mut from) = worker.take_stdout() {
        let _ = from.read_to_string(&mut out);
    }
    let code = worker.wait();
    let sid = worker.ace_sid();
    let cleanup = worker.end();
    if let Some(socket) = listening {
        windows::af_unix_close(socket);
    }
    let said = serde_json::from_str::<Value>(out.trim()).ok().filter(Value::is_object);
    let Some(mut said) = said else {
        answer(json!({ "confined": false, "why": format!("the confined process ended (exit {code:#x}{}) and said {out:?}", windows::exit_meaning(code)), "exit": code, "mode": mode.name(), "lpac": lpac, "cleanup": cleanup }), 1)
    };
    said["exit"] = json!(code);
    said["mode"] = json!(mode.name());
    said["lpac"] = json!(lpac);
    said["sid"] = json!(sid);
    said["cleanup"] = json!(cleanup);
    answer(said, 0)
}

/// `try-confined-worker`: the confined side of `try-confined` on Windows.
/// It tries all of `try_vectors` in the confinement.
#[cfg(windows)]
fn try_confined_worker() -> ! {
    let mode = match confine::check_confined() {
        Ok(mode) => mode,
        Err(why) => {
            println!("{}", json!({ "confined": false, "why": why }));
            std::process::exit(2);
        }
    };
    let mut input = String::new();
    let _ = std::io::stdin().read_to_string(&mut input);
    let ask: Value = serde_json::from_str(&input).unwrap_or_default();
    let mut said = try_vectors(&ask);
    said.insert("confined_as".into(), json!(mode.name()));
    println!("{}", Value::Object(said));
    std::process::exit(0)
}

/// What `ask` names, tried from this process. Whatever fails is `denied:`
/// and Windows' own words for it, which end with the error's number
/// (`(os error 5)`): the test reads it, as only some errors are a refusal.
/// Besides the files, programs and connection, `"whp": true` makes a WHP
/// partition and runs it (the probe), `"libkrun": true` loads krun.dll and
/// libkrunfw.dll, `"af_unix_bind"` binds a socket at a path (as libkrun's
/// exec socket) and `"af_unix_listen"` connects to the supervisor's. The
/// Phase 3A bypass vectors under this worker's token: `"pipes"` opens each
/// named pipe (N9), `"open_process"` opens each process id (N13),
/// `"desktop": true` opens the interactive window station and input desktop
/// (N14, through a user32 loaded only then), `"resolve"` looks a name up
/// (N3); files over UNC (N6) and the person's files (N11) are `"read"` and
/// `"write"` paths. `"links"` names a share's folder to make, move, replace and
/// remove folders and symlinks in, as the guest's `ln -s`, `mv`, `ln -sfn` and
/// `rm -rf` have the VMM do (`share_links`).
#[cfg(windows)]
fn try_vectors(ask: &Value) -> serde_json::Map<String, Value> {
    let mut said = try_reach(ask);
    said.insert("strict_handles".into(), windows::strict_handle_checks().map_or_else(|why| json!(why), |on| json!(on)));
    let outcome = |done: Result<(), String>| match done {
        Ok(()) => "ok".to_owned(),
        Err(why) => format!("denied: {why}"),
    };
    if ask["whp"] == true {
        let started = std::time::Instant::now();
        said.insert("whp".into(), json!(outcome(hypervisor().map_err(|why| format!("{} ({})", why.reason, why.code)))));
        said.insert("whp_ms".into(), json!(started.elapsed().as_millis() as u64));
    }
    if ask["libkrun"] == true {
        said.insert("libkrun".into(), json!(outcome(windows::load_libkrun())));
    }
    if let Some(path) = ask["af_unix_bind"].as_str() {
        said.insert("af_unix_bind".into(), json!(outcome(windows::af_unix_bind(path))));
    }
    if let Some(path) = ask["af_unix_listen"].as_str() {
        said.insert("af_unix_connect".into(), json!(outcome(windows::af_unix_connect(path))));
    }
    if let Some(pipes) = ask["pipes"].as_array() {
        // ERROR_PIPE_BUSY comes after the access check: kept, not tried again
        // for reading alone.
        const PIPE_BUSY: i32 = 231;
        let opened = |pipe: &str| {
            let rw = std::fs::OpenOptions::new().read(true).write(true).open(pipe);
            rw.or_else(|e| if e.raw_os_error() == Some(PIPE_BUSY) { Err(e) } else { std::fs::OpenOptions::new().read(true).open(pipe) }).map(drop).map_err(|e| e.to_string())
        };
        said.insert("pipes".into(), Value::Object(pipes.iter().filter_map(Value::as_str).map(|p| (p.to_owned(), json!(outcome(opened(p))))).collect()));
    }
    if let Some(pids) = ask["open_process"].as_array() {
        said.insert("open_process".into(), Value::Object(pids.iter().filter_map(Value::as_u64).map(|pid| (pid.to_string(), json!(windows::open_process_rights(pid as u32)))).collect()));
    }
    if ask["desktop"] == true {
        said.insert("desktop".into(), windows::desktop_reach());
    }
    if let Some(dir) = ask["links"].as_str() {
        said.insert("links".into(), share_links(std::path::Path::new(dir)));
    }
    if let Some(host) = ask["resolve"].as_str() {
        use std::net::ToSocketAddrs;
        said.insert("resolve".into(), json!(outcome((host, 443).to_socket_addrs().map(drop).map_err(|e| e.to_string()))));
    }
    said
}

/// In a new folder of the share `dir`, what the VMM does there for a guest that
/// works with links: `mv` of a file and of a folder that holds some, `ln -s` of
/// a folder (`link`), another link put in its place (`replace`: `ln -sfn`; to
/// Windows a link to a folder is a directory, moved aside and then removed) and
/// `rm -rf` of it all, which must take the links and leave what they name. Each
/// is `ok`, `denied: ...`, or `no link` when none could be made.
#[cfg(windows)]
fn share_links(dir: &std::path::Path) -> Value {
    use std::os::windows::fs::symlink_dir;
    let at = dir.join("links");
    let outcome = |done: std::io::Result<()>| match done {
        Ok(()) => "ok".to_owned(),
        Err(err) => format!("denied: {err}"),
    };
    let moved = (|| {
        std::fs::create_dir_all(at.join("one").join("deep"))?;
        std::fs::create_dir_all(at.join("two"))?;
        std::fs::write(at.join("one").join("deep").join("in"), "one")?;
        std::fs::rename(at.join("one").join("deep").join("in"), at.join("in"))?;
        std::fs::rename(at.join("in"), at.join("one").join("in"))?;
        std::fs::rename(at.join("one"), at.join("two").join("one"))?;
        std::fs::rename(at.join("two").join("one"), at.join("one"))
    })();
    let link = symlink_dir("one", at.join("l"));
    let replaced = match &link {
        Err(_) => "no link".to_owned(),
        Ok(()) => outcome((|| {
            symlink_dir("two", at.join("new"))?;
            std::fs::rename(at.join("l"), at.join("aside"))?;
            std::fs::rename(at.join("new"), at.join("l"))?;
            std::fs::remove_dir(at.join("aside"))?;
            let names = std::fs::read_link(at.join("l"))?;
            if names != std::path::Path::new("two") || !at.join("one").join("in").is_file() {
                return Err(std::io::Error::other(format!("the link names {}", names.display())));
            }
            // One that leads out of the folder removed below.
            symlink_dir("..", at.join("up"))
        })()),
    };
    let removed = std::fs::remove_dir_all(&at);
    let left = std::fs::symlink_metadata(&at).is_ok();
    json!({ "mv": outcome(moved), "link": outcome(link), "replace": replaced, "rm": outcome(removed), "left": left })
}

/// Tries what `ask` names from inside the confinement: each `read` path
/// read, each `write` path opened to append (made if missing), each `exec`
/// program run, the `connect` address (or each of a list) connected to.
fn try_reach(ask: &Value) -> serde_json::Map<String, Value> {
    let paths = |key: &str| ask[key].as_array().cloned().unwrap_or_default().into_iter().filter_map(|v| v.as_str().map(str::to_owned)).collect::<Vec<_>>();
    let outcome = |done: std::io::Result<()>| match done {
        Ok(()) => "ok".to_owned(),
        Err(err) => format!("denied: {err}"),
    };
    let mut read = serde_json::Map::new();
    for path in paths("read") {
        read.insert(path.clone(), json!(outcome(std::fs::read(&path).map(|_| ()))));
    }
    let mut write = serde_json::Map::new();
    for path in paths("write") {
        write.insert(path.clone(), json!(outcome(std::fs::OpenOptions::new().create(true).append(true).open(&path).map(|_| ()))));
    }
    let run = |program: &str| outcome(std::process::Command::new(program).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status().map(|_| ()));
    let exec = match &ask["exec"] {
        Value::String(program) => json!(run(program)),
        Value::Array(programs) => Value::Object(programs.iter().filter_map(Value::as_str).map(|p| (p.to_owned(), json!(run(p)))).collect()),
        _ => Value::Null,
    };
    let tcp = |to: &str| outcome(std::net::TcpStream::connect_timeout(&to.parse().expect("an address"), std::time::Duration::from_secs(3)).map(|_| ()));
    let connect = match &ask["connect"] {
        Value::String(to) => json!(tcp(to)),
        Value::Array(all) => Value::Object(all.iter().filter_map(Value::as_str).map(|to| (to.to_owned(), json!(tcp(to)))).collect()),
        _ => Value::Null,
    };
    let mut said = serde_json::Map::new();
    said.insert("confined".into(), json!(true));
    said.insert("read".into(), Value::Object(read));
    said.insert("write".into(), Value::Object(write));
    said.insert("exec".into(), exec);
    said.insert("connect".into(), json!(connect));
    said
}

fn main() {
    #[cfg(windows)]
    windows::dll_search_order();
    match std::env::args().nth(1).as_deref() {
        #[cfg(windows)]
        Some("probe") if std::env::args().nth(2).as_deref() == Some("--whp-only") => windows::probe_whp_only(),
        Some("probe") => probe(),
        Some("serve") => serve(),
        // The confined worker `serve` makes on Windows; it refuses to run
        // unless it was made confined.
        #[cfg(windows)]
        Some("vmm") => windows::vmm(),
        #[cfg(windows)]
        Some("sweep") => windows::sweep(),
        Some("try-confined") => try_confined(),
        #[cfg(windows)]
        Some("try-confined-worker") => try_confined_worker(),
        Some("--version") => println!("pill-vm-krun {}", env!("CARGO_PKG_VERSION")),
        _ => {
            eprintln!("pill-vm-krun takes `probe` or `serve`");
            std::process::exit(2);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CString;
    #[cfg(windows)]
    use windows::lock_overlay;

    #[test]
    fn an_overlay_is_one_vms_alone() {
        let path = std::env::temp_dir().join(format!("pill-krun-overlay-{}", std::process::id()));
        std::fs::write(&path, b"").unwrap();
        let c = CString::new(path.to_string_lossy().as_bytes()).unwrap();
        lock_overlay(&c).unwrap();
        let second = lock_overlay(&c).unwrap_err();
        assert!(second.contains("in use by another VM"), "{second}");
        let _ = std::fs::remove_file(&path);
    }

    #[cfg(unix)]
    #[test]
    fn a_closed_input_is_told_from_one_with_a_request_waiting() {
        let mut fds = [0i32; 2];
        assert_eq!(unsafe { libc::pipe(fds.as_mut_ptr()) }, 0);
        let (read, write) = unsafe { (File::from_raw_fd(fds[0]), File::from_raw_fd(fds[1])) };
        assert!(!input_closed(&read), "open, nothing sent");
        (&write).write_all(b"x").unwrap();
        assert!(!input_closed(&read), "a request waits");
        drop(write);
        assert!(!input_closed(&read), "closed, but a request still waits");
        let mut one = [0u8; 1];
        (&read).read_exact(&mut one).unwrap();
        assert!(input_closed(&read), "closed, and nothing left");
    }

    /// The network process's own profile names its log by the path Seatbelt
    /// sees (/tmp is /private/tmp), not only the one it was given; started
    /// in it, the real pill-vm-net runs (`PILL_VM_NET`, when set).
    #[cfg(target_os = "macos")]
    #[test]
    fn the_network_process_profile_names_real_paths_and_lets_it_start() {
        let dir = std::path::PathBuf::from("/tmp").join(format!("pill-net-profile-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join("net.log");
        let program = std::env::var_os("PILL_VM_NET").map(std::path::PathBuf::from).unwrap_or_else(|| "/usr/bin/true".into());
        let profile = net_profile(&program, &log);
        assert!(profile.contains(&format!("(literal \"/private{}\")", log.display())), "{profile}");
        assert!(profile.contains(&format!("(literal \"{}\")", log.display())), "{profile}");
        if std::env::var_os("PILL_VM_NET").is_some() {
            let out = std::process::Command::new("/usr/bin/sandbox-exec")
                .arg("-p")
                .arg(&profile)
                .arg(&program)
                .args(["--fd", "99", "--mac", "02:00:00:00:00:01", "--log"])
                .arg(&log)
                .output()
                .unwrap();
            // fd 99 is no socket: it starts, writes its log, says so there.
            assert_eq!(out.status.code(), Some(2), "it did not start in its profile: {out:?}");
            let written = std::fs::read_to_string(&log).unwrap_or_default();
            assert!(written.contains("--fd 99"), "its log: {written:?}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_mac_is_six_hex_pairs() {
        assert_eq!(mac("02:ab:00:10:ff:01"), Ok([2, 0xab, 0, 0x10, 0xff, 1]));
        for bad in ["", "02:ab:00:10:ff", "02:ab:00:10:ff:01:02", "2:ab:00:10:ff:01", "zz:ab:00:10:ff:01"] {
            assert!(mac(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn tags_are_plain_names() {
        assert!(valid_tag("work0"));
        assert!(!valid_tag(""));
        assert!(!valid_tag("a/b"));
        assert!(!valid_tag(&"x".repeat(37)));
    }

    #[test]
    fn read_only_shares_are_named_once_on_pills_own_cmdline() {
        let pill = "console=hvc0 ro pill.vm=vm-1 pill.shares=work0:2f61,work1:2f62";
        // Nothing to name, or no shares `init` would mount: as it was given.
        for (cmdline, tags) in [(pill, &[][..]), ("console=hvc0  ro ", &["work0"][..]), ("", &["work0"][..]), ("pill.shares.ro=a xpill.shares=b", &["work0"][..])] {
            assert_eq!(with_ro_shares_cmdline(cmdline, tags), cmdline);
        }
        // A caller that names none (an older pill-node, or not pill-node).
        assert_eq!(with_ro_shares_cmdline(pill, &["work1"]), format!("{pill} pill.shares.ro=work1"));
        assert_eq!(with_ro_shares_cmdline(pill, &["work1", "work0", "work1"]), format!("{pill} pill.shares.ro=work1,work0"));
        // One that names them all already: unchanged, wherever it is.
        for whole in [format!("{pill} pill.shares.ro=work0,work1 pill.net=1"), format!("pill.shares.ro=work1,work0  {pill}")] {
            assert_eq!(with_ro_shares_cmdline(&whole, &["work0", "work1"]), whole);
        }
        // Some, more than once, or emptily: one argument, its own first.
        assert_eq!(with_ro_shares_cmdline(&format!("{pill} pill.shares.ro=work1 pill.net=1"), &["work0", "work1"]), format!("{pill} pill.net=1 pill.shares.ro=work1,work0"));
        assert_eq!(with_ro_shares_cmdline(&format!("pill.shares.ro=work1 {pill} pill.shares.ro=,work1,,x"), &["work0"]), format!("{pill} pill.shares.ro=work1,x,work0"));
        assert_eq!(with_ro_shares_cmdline(&format!("{pill} pill.shares.ro="), &["work0"]), format!("{pill} pill.shares.ro=work0"));
        // A tag that only starts one named is not that one.
        assert_eq!(with_ro_shares_cmdline(&format!("{pill} pill.shares.ro=work10"), &["work1"]), format!("{pill} pill.shares.ro=work10,work1"));
    }

    #[test]
    fn a_kernel_format_is_named_or_follows_the_machine() {
        assert_eq!(kernel_format(&json!({ "kernel_format": "elf" })), Ok(ffi::KRUN_KERNEL_FORMAT_ELF));
        assert_eq!(kernel_format(&json!({ "kernel_format": "raw" })), Ok(ffi::KRUN_KERNEL_FORMAT_RAW));
        assert!(kernel_format(&json!({ "kernel_format": "bzimage" })).is_err());
        assert!(kernel_format(&json!({})).is_ok());
    }

    #[cfg(windows)]
    #[test]
    fn a_closed_input_is_told_from_one_with_a_request_waiting() {
        use std::os::windows::io::FromRawHandle;
        use windows_sys::Win32::System::Pipes::CreatePipe;
        let (mut read, mut write) = (std::ptr::null_mut(), std::ptr::null_mut());
        // SAFETY: an anonymous pipe into two handle slots.
        assert_ne!(unsafe { CreatePipe(&mut read, &mut write, std::ptr::null(), 0) }, 0);
        // SAFETY: the handles just made, each owned by one File.
        let (read, write) = unsafe { (File::from_raw_handle(read.cast()), File::from_raw_handle(write.cast())) };
        assert!(!input_closed(&read), "open, nothing sent");
        (&write).write_all(b"x").unwrap();
        assert!(!input_closed(&read), "a request waits");
        drop(write);
        assert!(!input_closed(&read), "closed, but a request still waits");
        let mut one = [0u8; 1];
        (&read).read_exact(&mut one).unwrap();
        assert!(input_closed(&read), "closed, and nothing left");
    }

    /// The overlay's lock is one byte past any disk: libkrun's own handle on
    /// the overlay still reads and writes it, and a second VM is refused.
    #[cfg(windows)]
    #[test]
    fn the_overlay_lock_leaves_the_disk_to_libkrun_and_refuses_a_second_vm() {
        use std::os::windows::fs::FileExt;
        let path = std::env::temp_dir().join(format!("pill-krun-overlay-io-{}", std::process::id()));
        std::fs::write(&path, vec![0u8; 4096]).unwrap();
        let c = CString::new(path.to_string_lossy().as_bytes()).unwrap();
        lock_overlay(&c).unwrap();
        let disk = std::fs::OpenOptions::new().read(true).write(true).open(&path).unwrap();
        assert_eq!(disk.seek_write(b"vdb", 0).expect("libkrun writes the overlay while it is locked"), 3);
        let mut back = [0u8; 3];
        disk.seek_read(&mut back, 0).expect("libkrun reads the overlay while it is locked");
        assert_eq!(&back, b"vdb");
        let second = lock_overlay(&c).unwrap_err();
        assert!(second.contains("in use by another VM"), "{second}");
        drop(disk);
        // The lock's handle stays in OVERLAYS until the test process ends;
        // it shares delete, so the file goes now (or when that handle closes).
        std::fs::remove_file(&path).expect("the locked overlay can still be deleted");
    }

    /// A lock let go a moment after (a helper that just ended) is waited
    /// for; one that stays held is refused once the wait is over, promptly.
    #[cfg(windows)]
    #[test]
    fn the_overlay_lock_waits_briefly_for_a_lock_let_go_and_refuses_one_held() {
        let path = std::env::temp_dir().join(format!("pill-krun-overlay-retry-{}", std::process::id()));
        std::fs::write(&path, b"").unwrap();
        let wait = windows::OVERLAY_LOCK_WAIT;
        // Held for good: refused, after about the wait and not much more.
        let held = windows::lock_overlay_file(&path, std::time::Duration::ZERO).unwrap();
        let started = std::time::Instant::now();
        let err = windows::lock_overlay_file(&path, wait).unwrap_err();
        let took = started.elapsed();
        assert!(err.contains("in use by another VM"), "{err}");
        assert!(took >= wait && took < wait * 3, "refused after {took:?}");
        // Let go 150 ms in: taken.
        let letting_go = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(150));
            drop(held);
        });
        let started = std::time::Instant::now();
        let taken = windows::lock_overlay_file(&path, wait).expect("the lock let go is taken");
        assert!(started.elapsed() < wait, "taken after {:?}", started.elapsed());
        letting_go.join().unwrap();
        drop(taken);
        let _ = std::fs::remove_file(&path);
    }

    /// A guest that took the VMM over says it is cleaning up, or has: heard
    /// by no one. Its answers are passed on as they came.
    #[cfg(windows)]
    #[test]
    fn what_the_confined_vmm_says_unasked_is_not_passed_on() {
        let answer = windows::frame_of(&json!({ "id": 1, "result": {} }));
        let later = windows::frame_of(&json!({ "id": 2, "error": "no" }));
        let forged = [
            json!({ "event": "cleaning" }),
            json!({ "event": "cleaned", "left": 0 }),
            json!({ "event": "stopped", "reason": "x" }),
            // No number for an id: pill-node takes these for events too.
            json!({ "id": null, "event": "cleaning" }),
            json!({ "id": "1", "event": "cleaning" }),
            json!({ "id": -1, "event": "cleaning" }),
            json!({ "id": 1.5, "event": "cleaning" }),
            json!([1]),
        ];
        let mut said: Vec<u8> = forged.iter().flat_map(windows::frame_of).collect();
        // The last of two ids is the one both read.
        let twice = br#"{"id":1,"event":"cleaning","id":null}"#;
        said.extend((twice.len() as u32).to_be_bytes());
        said.extend(twice);
        said.extend([answer.as_slice(), later.as_slice()].concat());
        let mut passed = Vec::new();
        let ended = windows::relay(&mut said.as_slice(), &json!(1), |frame| {
            passed.push(frame.to_vec());
            true
        });
        assert_eq!(ended, windows::Relayed { answered: true, broke: None, heard: true });
        assert_eq!(passed, [answer.clone(), later]);
        // No one listens any more; a frame cut short.
        let ended = windows::relay(&mut answer.as_slice(), &json!(1), |_| false);
        assert!(!ended.heard);
        let ended = windows::relay(&mut &answer[..answer.len() - 1], &json!(1), |_| true);
        assert!(ended.broke.is_some() && !ended.answered);
    }

    /// A krun.dll that is not there fails to load as an error, not as the
    /// delay-load's SEH exception.
    #[cfg(windows)]
    #[test]
    fn a_missing_libkrun_is_a_clean_error() {
        let gone = std::env::temp_dir().join(format!("pill-krun-missing-{}", std::process::id())).join("krun.dll");
        let err = windows::load_libkrun_from(&gone).unwrap_err();
        assert!(err.contains("libkrun did not load") && err.contains("krun.dll"), "{err}");
    }

    /// A DLL that loads but lacks libkrun's functions is refused by name.
    #[cfg(windows)]
    #[test]
    fn a_dll_without_libkrun_v2s_functions_is_refused() {
        let system = std::env::var_os("SystemRoot").map_or_else(|| std::path::PathBuf::from(r"C:\Windows"), std::path::PathBuf::from);
        let err = windows::load_libkrun_from(&system.join("System32").join("kernel32.dll")).unwrap_err();
        assert!(err.contains("is not the libkrun v2.0.0") && err.contains("krun_vmm_builder_new"), "{err}");
    }

    /// `ffi_windows::IMPORTS`, what load_libkrun checks krun.dll for, names
    /// every function the Windows FFI block declares, and nothing else.
    #[test]
    fn the_windows_import_check_lists_every_declared_libkrun_function() {
        // A checkout with CRLF line ends (Windows, core.autocrlf) reads as one with LF.
        let source = include_str!("ffi_windows.rs").replace("\r\n", "\n");
        let block = &source[source.find("unsafe extern \"C\" {").unwrap()..];
        let block = &block[..block.find("\n}\n").unwrap()];
        let mut declared: Vec<&str> = block.split("pub fn ").skip(1).map(|rest| rest.split('(').next().unwrap()).collect();
        let list = &source[source.find("pub const IMPORTS").unwrap()..];
        let list = &list[..list.find("];").unwrap()];
        let mut checked: Vec<&str> = list.split("c\"").skip(1).map(|rest| rest.split('"').next().unwrap()).collect();
        declared.sort_unstable();
        checked.sort_unstable();
        assert!(!declared.is_empty());
        assert_eq!(declared, checked);
    }

    #[cfg(windows)]
    #[test]
    fn an_af_unix_path_is_absolute_and_fits_winsock() {
        let fits = format!(r"C:\{}", "a".repeat(net::SOCKET_PATH_MOST - 3));
        assert_eq!(fits.len(), net::SOCKET_PATH_MOST);
        assert!(net::socket_path_fits("s", &fits).is_ok());
        let over = format!("{fits}a");
        assert!(net::socket_path_fits("s", &over).unwrap_err().contains("over the 107"));
        assert!(net::socket_path_fits("s", r"relative\exec.sock").unwrap_err().contains("not a full path"));
    }

    #[cfg(windows)]
    #[test]
    fn pills_cmdline_is_appended_without_its_console() {
        let pill = "console=hvc0 root=/dev/vda ro rootfstype=ext4 init=/init quiet panic=-1 lockdown=confidentiality";
        assert_eq!(windows::appended_cmdline(pill), "root=/dev/vda ro rootfstype=ext4 init=/init quiet panic=-1 lockdown=confidentiality");
        assert_eq!(windows::appended_cmdline(""), "");
        let shared = windows::appended_cmdline("console=hvc0 ro pill.shares=work0:2f61 pill.net=1");
        assert_eq!(with_ro_shares_cmdline(&shared, &["work0"]), "ro pill.shares=work0:2f61 pill.net=1 pill.shares.ro=work0");
    }

    #[cfg(windows)]
    #[test]
    fn the_network_process_keeps_only_what_winsock_needs() {
        assert_eq!(windows::NET_ENV, ["SystemRoot", "WINDIR"]);
    }
}
