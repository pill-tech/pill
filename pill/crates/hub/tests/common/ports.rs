// The loopback ports tests are given, and how a port is seen to be free:
// one rule for the hub's `gateway` unit tests (`src/gateway.rs`, by
// `include!`), the hub's integration tests (`mod.rs` here), the node's
// (`pill/crates/node/tests/common/mod.rs`, by `#[path]`) and its
// `oauth_capture` unit tests (`pill/crates/node/src/oauth_capture.rs`, by
// `include!`).
//
// The standard library, `libc` on Unix and `socket2` on Windows, which the
// hub and the node both depend on; no inner attributes or inner doc comments:
// `include!` takes items only.

use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// The most one connection to a loopback port is given to be answered, on
/// this system ([`probe_timeout`]).
pub const PROBE_TIMEOUT: Duration = probe_timeout(cfg!(windows));

/// The most a connection to a loopback port is given to be answered, on
/// Windows or elsewhere. Elsewhere a closed port refuses at once. Windows
/// tries a refused connection again before it says so, about 2 s in all:
/// given less, every closed port looks timed out, and [`TimedOutInARow`]
/// takes that for a firewall. [`probe`] turns those tries off where it can
/// (seen on Windows 11, 10 ports in under 0.3 s), but not before Windows 10
/// version 2004, nor where Windows refuses to: for those, this and
/// [`MANY_PORTS`] leave room for a refusal that takes 2 s.
pub const fn probe_timeout(windows: bool) -> Duration {
    Duration::from_secs(if windows { 5 } else { 1 })
}

/// How many ports a test that asks for many of them asks for: fewer on
/// Windows, where each can take about 4 s to be seen free (a refusal on
/// IPv4, then one on IPv6, as [`probe_timeout`] says), and 200 would
/// outlast the 10 minutes nextest gives a test.
pub const MANY_PORTS: usize = if cfg!(windows) { 10 } else { 200 };

/// How many connections in a row to the same loopback address may time out
/// in one look for a free port before the look stops: past it, the address
/// is taken to be firewalled, not busy.
pub const TIMED_OUT_IN_A_ROW_AT_MOST: u32 = 3;

/// The lowest an ephemeral range may start for the half below it to be
/// safe from it: under this, the system picks `:0` ports and outgoing
/// connections' ports from (nearly) every port a test could be given.
pub const EPHEMERAL_LOW_AT_LEAST: u16 = 4096;

/// The half below an ephemeral range, from its first number in `range` (as
/// `/proc/sys/net/ipv4/ip_local_port_range` writes it). Unread, it is the
/// system's own default: 32768 on Linux, 49152 elsewhere (as on macOS), so
/// the half is never inside it.
///
/// Panics when the range starts under [`EPHEMERAL_LOW_AT_LEAST`] (`1024
/// 65535`, say): every port under it is the system's to hand out too, and
/// tests given one would race for it again, failing far from the cause.
pub fn ports_below(range: Option<&str>, linux: bool) -> std::ops::Range<u16> {
    let low = range
        .and_then(|range| range.split_whitespace().next()?.parse::<u16>().ok())
        .unwrap_or(if linux { 32768 } else { 49152 });
    assert!(
        low >= EPHEMERAL_LOW_AT_LEAST,
        "the system's ephemeral ports start at {low}, under {EPHEMERAL_LOW_AT_LEAST}: no port below them is safe for a \
         test to be given; raise net.ipv4.ip_local_port_range (32768 60999, say)"
    );
    low / 2..low
}

/// The ports tests are given: the half below the system's ephemeral range,
/// as [`ports_below`] reads it from what Linux says of that range.
pub fn fixed_ports() -> std::ops::Range<u16> {
    let range = std::fs::read_to_string("/proc/sys/net/ipv4/ip_local_port_range").ok();
    ports_below(range.as_deref(), cfg!(target_os = "linux"))
}

/// Whether a connection to `at` that ended as `connected` says something
/// listens there. Only a refusal says nothing does, or, where the machine
/// has no IPv6 loopback (`ipv6_loopback` false), any error on an IPv6
/// address: nothing can listen there, and connecting fails with
/// `AddrNotAvailable` or `NetworkUnreachable` (or no IPv6 socket at all).
/// Any other error, a timeout above all (a listener whose accept backlog is
/// full lets connections time out, except on Windows, which refuses them at
/// once), says it is taken.
pub fn taken(at: SocketAddr, connected: &std::io::Result<()>, ipv6_loopback: bool) -> bool {
    match connected {
        Ok(()) => true,
        Err(err) if err.kind() == std::io::ErrorKind::ConnectionRefused => false,
        Err(_) if at.is_ipv6() && !ipv6_loopback => false,
        Err(_) => true,
    }
}

/// Whether this machine has IPv6 loopback, found once by binding a UDP
/// socket there (no TCP listener a forked child could keep).
pub fn has_ipv6_loopback() -> bool {
    static HAS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *HAS.get_or_init(|| std::net::UdpSocket::bind("[::1]:0").is_ok())
}

/// Connects to `at` and lets go at once, waiting at most [`PROBE_TIMEOUT`]:
/// never binds, since a socket bound to look and let go is still held,
/// listening, by any child another test's thread forks meanwhile, until
/// that child execs, and the test given the port would fail to bind it
/// (wiki `engineering/test-fixture-exec-safety`). It sends nothing.
///
/// On Windows, where it can ([`windows::refuses_at_once`]), the first
/// refusal is the answer, not the last of about 2 s of tries. Windows
/// refuses for a listener whose accept backlog is full as well, so there
/// such a listener looks gone.
pub fn probe(at: SocketAddr) -> std::io::Result<()> {
    #[cfg(windows)]
    if windows::refuses_at_once() {
        return windows::connect_once(at, PROBE_TIMEOUT);
    }
    std::net::TcpStream::connect_timeout(&at, PROBE_TIMEOUT).map(drop)
}

/// Connecting on Windows without its tries after a refusal. The two calls
/// `std` and `socket2` do not offer are declared here, not taken from
/// `windows-sys`, which the node does not depend on.
#[cfg(windows)]
pub mod windows {
    use std::ffi::c_void;
    use std::net::SocketAddr;
    use std::os::windows::io::{AsRawSocket, RawSocket};
    use std::time::Duration;

    /// Windows 10 version 2004. Turning the tries off needs 1709 (build
    /// 16299), but `socket2` waits for a connection by `WSAPoll`, which
    /// never tells of a failed one before 2004: every closed port would
    /// look timed out. Older systems keep `std`'s own connect.
    const BUILD_AT_LEAST: u32 = 19041;

    /// `SIO_TCP_INITIAL_RTO`, `_WSAIOW(IOC_VENDOR, 17)` in `mstcpip.h`.
    const SIO_TCP_INITIAL_RTO: u32 = 0x9800_0011;

    /// `TCP_INITIAL_RTO_PARAMETERS`.
    #[repr(C)]
    struct InitialRto {
        /// 0xFFFF (`TCP_INITIAL_RTO_UNSPECIFIED_RTT`): left as it is.
        rtt: u16,
        /// 0xFE (`TCP_INITIAL_RTO_NO_SYN_RETRANSMISSIONS`): none.
        max_syn_retransmissions: u8,
    }

    /// `OSVERSIONINFOW`.
    #[repr(C)]
    struct OsVersion {
        size: u32,
        major: u32,
        minor: u32,
        build: u32,
        platform: u32,
        service_pack: [u16; 128],
    }

    #[link(name = "ws2_32")]
    unsafe extern "system" {
        fn WSAIoctl(
            socket: RawSocket,
            code: u32,
            given: *const c_void,
            given_len: u32,
            answer: *mut c_void,
            answer_len: u32,
            answered: *mut u32,
            overlapped: *mut c_void,
            completion: *const c_void,
        ) -> i32;
    }

    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn RtlGetVersion(version: *mut OsVersion) -> i32;
    }

    /// Whether this Windows is new enough for [`connect_once`], asked once.
    /// `RtlGetVersion` says the real version, whatever the manifest.
    pub fn refuses_at_once() -> bool {
        static NEW_ENOUGH: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *NEW_ENOUGH.get_or_init(|| {
            let mut version = OsVersion { size: size_of::<OsVersion>() as u32, major: 0, minor: 0, build: 0, platform: 0, service_pack: [0; 128] };
            // SAFETY: `version` is an `OSVERSIONINFOW` that says its own size.
            let status = unsafe { RtlGetVersion(&mut version) };
            status == 0 && version.build >= BUILD_AT_LEAST
        })
    }

    /// Connects to `at` with no second try, waiting at most `timeout`, and
    /// lets go at once.
    pub fn connect_once(at: SocketAddr, timeout: Duration) -> std::io::Result<()> {
        let socket = socket2::Socket::new(socket2::Domain::for_address(at), socket2::Type::STREAM, None)?;
        // Should it fail, a refusal is only slower, and `timeout` leaves
        // room for that.
        let _ = no_second_try(&socket).or_else(|_| syn_retransmissions(&socket, 1));
        socket.connect_timeout(&at.into(), timeout)
    }

    /// Turns off `socket`'s tries after a connection is refused or not
    /// answered, as the gateway (`pill/crates/gateway/src/connect.rs`) and
    /// libuv do for loopback.
    pub fn no_second_try(socket: &socket2::Socket) -> std::io::Result<()> {
        syn_retransmissions(socket, 0xFE)
    }

    /// Has `socket`, not yet connected, try again `most` times (0xFE: never).
    fn syn_retransmissions(socket: &socket2::Socket, most: u8) -> std::io::Result<()> {
        let rto = InitialRto { rtt: u16::MAX, max_syn_retransmissions: most };
        let mut answered = 0;
        // SAFETY: the socket is open for as long as it is borrowed; `rto`
        // and `answered` outlive the call, which is not overlapped and has
        // no answer to write but `answered`.
        let failed = unsafe {
            WSAIoctl(
                socket.as_raw_socket(),
                SIO_TCP_INITIAL_RTO,
                (&raw const rto).cast(),
                size_of::<InitialRto>() as u32,
                std::ptr::null_mut(),
                0,
                &mut answered,
                std::ptr::null_mut(),
                std::ptr::null(),
            )
        };
        if failed == 0 { Ok(()) } else { Err(std::io::Error::last_os_error()) }
    }
}

/// Whether something listens on `at`, by one [`probe`]. A timeout says it
/// does and is never taken for a firewall here: a caller waiting for a
/// port to be let go of has a deadline of its own.
pub fn listened_on(at: SocketAddr) -> bool {
    taken(at, &probe(at), has_ipv6_loopback())
}

/// The two loopback addresses of `port`: IPv4's, then IPv6's.
pub fn loopback(port: u16) -> [SocketAddr; 2] {
    [SocketAddr::from((Ipv4Addr::LOCALHOST, port)), SocketAddr::from((Ipv6Addr::LOCALHOST, port))]
}

/// The connections in a row that timed out in one look for a free port, on
/// IPv4 and on IPv6 loopback apart: a firewall may drop one and not the
/// other (`ip6tables` with no `-i lo -j ACCEPT`, say), and the other's
/// refusals in between must not hide it.
#[derive(Debug, Default)]
pub struct TimedOutInARow {
    v4: u32,
    v6: u32,
}

impl TimedOutInARow {
    /// Counts the connection to `at` that ended as `connected`: a timeout
    /// adds one to its address's count, anything else sets it back to
    /// none. Panics, naming the address, at [`TIMED_OUT_IN_A_ROW_AT_MOST`]:
    /// each look would wait [`PROBE_TIMEOUT`] on every port of thousands
    /// before saying none is free.
    pub fn after(&mut self, at: SocketAddr, connected: &std::io::Result<()>) {
        let count = if at.is_ipv6() { &mut self.v6 } else { &mut self.v4 };
        match connected {
            Err(err) if err.kind() == std::io::ErrorKind::TimedOut => *count += 1,
            _ => *count = 0,
        }
        let host = match at {
            SocketAddr::V4(v4) => v4.ip().to_string(),
            SocketAddr::V6(v6) => format!("[{}]", v6.ip()),
        };
        assert!(
            *count < TIMED_OUT_IN_A_ROW_AT_MOST,
            "{count} connections in a row to loopback {host} timed out (the last to {at}): loopback traffic is likely \
             dropped by a firewall (an iptables/ip6tables DROP on `lo` with no `-i lo -j ACCEPT` before it), so no free \
             port can be told from a taken one; let loopback through"
        );
    }

    /// How many in a row timed out on IPv4 and on IPv6 loopback.
    pub fn counts(&self) -> (u32, u32) {
        (self.v4, self.v6)
    }
}

/// A port in `ports` nothing listens on now on IPv4 or IPv6 loopback, for a
/// test to bind: the first free from `from` on, at the next place `given`
/// counts (so never one given before by the same `given`), each looked at
/// by [`probe`], and this process's alone until it ends ([`claimed`]).
/// Seen free is not enough: another test process looking before this one
/// binds it, or while this one has let go of it, would see it free too, and
/// the two would meet on it. Panics when none is free, or, by
/// [`TimedOutInARow`], when loopback connections keep timing out.
pub fn free_in(ports: std::ops::Range<u16>, from: u64, given: &AtomicU64) -> u16 {
    for _ in ports.clone() {
        let port = free_in_by(ports.clone(), from, given, has_ipv6_loopback(), probe);
        if claimed(port) {
            return port;
        }
    }
    panic!("every port in {ports:?} is claimed by another test process");
}

/// Claims `port` for this process among the user's test processes: false
/// when another has it. The system lets go of it when this process ends,
/// however it ends; a child never has it.
///
/// On Unix, by a lock on the byte at `port` of a file they share, opened
/// once and never closed: closing any handle on it would let go of every
/// claim. The lock is the whole process's, so it never keeps two tests of
/// one process apart: a port this process already holds is claimed again,
/// and answers true. What keeps them apart is the count [`free_in`] is
/// given, which gives each port once until it wraps.
#[cfg(unix)]
pub fn claimed(port: u16) -> bool {
    use std::os::fd::AsRawFd;
    static CLAIMS: std::sync::OnceLock<std::fs::File> = std::sync::OnceLock::new();
    let claims = CLAIMS.get_or_init(|| {
        // SAFETY: only reads this process's user id.
        let user = unsafe { libc::getuid() };
        let path = std::env::temp_dir().join(format!("pill-hub-test-ports-{user}"));
        std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(&path).unwrap_or_else(|err| panic!("the ports' claims, {}: {err}", path.display()))
    });
    // SAFETY: a `flock` is plain numbers, for which zero is a value.
    let mut lock: libc::flock = unsafe { std::mem::zeroed() };
    lock.l_type = libc::F_WRLCK as _;
    lock.l_whence = libc::SEEK_SET as _;
    lock.l_start = libc::off_t::from(port);
    lock.l_len = 1;
    // SAFETY: an open file, and a `flock` that outlives the call.
    if unsafe { libc::fcntl(claims.as_raw_fd(), libc::F_SETLK, &lock) } == 0 {
        return true;
    }
    let err = std::io::Error::last_os_error();
    assert!(matches!(err.raw_os_error(), Some(libc::EAGAIN | libc::EACCES)), "port {port} could not be claimed: {err}");
    false
}

/// The same claim on Windows, by a file of the port's own in the user's
/// temporary folder, held open with no sharing: another process's open of
/// it is refused while this one has it. The handle is kept until this
/// process ends, and is not one a child inherits (no file opened this way
/// is). The empty file stays behind: only an open handle on it is a claim.
/// Unlike on Unix, the claim is the handle's, not the process's: a port this
/// process already holds is refused to it too, and answers false.
#[cfg(windows)]
pub fn claimed(port: u16) -> bool {
    use std::os::windows::fs::OpenOptionsExt;
    use std::sync::{Mutex, PoisonError};
    /// Another handle on the file is open: another claim's, or any other
    /// program's (a virus scanner's, say), whatever it shares, since this
    /// open shares nothing. Either way the port is passed over.
    const ERROR_SHARING_VIOLATION: i32 = 32;
    static CLAIMS: Mutex<Vec<std::fs::File>> = Mutex::new(Vec::new());
    let path = std::env::temp_dir().join(format!("pill-hub-test-port-{port}"));
    match std::fs::OpenOptions::new().create(true).truncate(false).write(true).share_mode(0).open(&path) {
        Ok(claim) => {
            CLAIMS.lock().unwrap_or_else(PoisonError::into_inner).push(claim);
            true
        }
        Err(err) => {
            assert!(err.raw_os_error() == Some(ERROR_SHARING_VIOLATION), "port {port} could not be claimed, {}: {err}", path.display());
            false
        }
    }
}

/// [`free_in`], connecting by `connect`, where the machine has IPv6
/// loopback or not as `ipv6_loopback` says, and claiming none.
pub fn free_in_by(
    ports: std::ops::Range<u16>,
    from: u64,
    given: &AtomicU64,
    ipv6_loopback: bool,
    mut connect: impl FnMut(SocketAddr) -> std::io::Result<()>,
) -> u16 {
    let span = u64::from(ports.end - ports.start);
    let mut timed_out = TimedOutInARow::default();
    for _ in 0..span {
        let port = ports.start + (from.wrapping_add(given.fetch_add(1, Ordering::Relaxed)) % span) as u16;
        let free = loopback(port).into_iter().all(|at| {
            let connected = connect(at);
            timed_out.after(at, &connected);
            !taken(at, &connected, ipv6_loopback)
        });
        if free {
            return port;
        }
    }
    panic!("no free port in {ports:?}");
}
