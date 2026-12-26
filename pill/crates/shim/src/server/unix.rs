//! The shim on Unix: a socket in an owner-only folder, its peer's uid
//! checked; the child on pipes in a process group of its own, or in a
//! terminal (`openpty`, `setsid`, `TIOCSCTTY`) it leads a session in.

use std::fs::File;
use std::io::{self, Write};
use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd, RawFd};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use super::{other, read_into, record_exit, Conn, Options, Prepared, Shared, State};
use crate::proto::{metadata_path, now_ms, EventKind, Message, Metadata};
use crate::ring::Ring;

pub(super) type Listener = UnixListener;

/// What only Unix has: the PTY's master, for its size.
pub(super) struct Sys {
    master: Option<RawFd>,
}

impl Conn for UnixStream {
    fn try_clone(&self) -> io::Result<Self> {
        UnixStream::try_clone(self)
    }

    fn shutdown(&self) {
        let _ = UnixStream::shutdown(self, std::net::Shutdown::Both);
    }

    fn admit(&self) -> Result<(), String> {
        let _ = self.set_nonblocking(false);
        // SAFETY: takes nothing and cannot fail.
        let me = unsafe { libc::geteuid() };
        match peer_uid(self) {
            Ok(uid) if uid == me => Ok(()),
            _ => Err("refused: this shim answers its own user only".into()),
        }
    }
}

/// The socket's folder must be this user's alone: made 0700 when it is not
/// there, refused when it is open to anyone else. Made with that mode, not
/// given it after: another shim starting beside this one finds the folder
/// private or not there, never open for a moment.
pub fn ensure_private_dir(dir: &Path) -> io::Result<()> {
    if std::fs::symlink_metadata(dir).is_err() {
        if let Some(parent) = dir.parent() {
            std::fs::create_dir_all(parent)?;
        }
        match std::fs::DirBuilder::new().mode(0o700).create(dir) {
            // Another shim made it first: checked below, as any found.
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
            made => made?,
        }
    }
    let meta = std::fs::symlink_metadata(dir)?;
    // SAFETY: takes nothing and cannot fail.
    let me = unsafe { libc::geteuid() };
    if !meta.is_dir() || meta.uid() != me || meta.mode() & 0o077 != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("{}: the socket's folder must be a directory of this user's alone (mode 700)", dir.display()),
        ));
    }
    Ok(())
}

/// The uid of whoever is at the other end of a Unix socket.
#[cfg(any(target_os = "linux", target_os = "android"))]
pub fn peer_uid(stream: &UnixStream) -> io::Result<u32> {
    let mut cred = libc::ucred { pid: 0, uid: 0, gid: 0 };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: `cred` and `len` are valid for the call and sized for it.
    let r = unsafe { libc::getsockopt(stream.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, &mut cred as *mut _ as *mut libc::c_void, &mut len) };
    if r != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(cred.uid)
}

#[cfg(not(any(target_os = "linux", target_os = "android")))]
pub fn peer_uid(stream: &UnixStream) -> io::Result<u32> {
    let (mut uid, mut gid) = (0, 0);
    // SAFETY: plain out-parameters for the call.
    if unsafe { libc::getpeereid(stream.as_raw_fd(), &mut uid, &mut gid) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(uid)
}

fn set_cloexec(fd: RawFd) {
    // SAFETY: flags of a descriptor this process holds.
    unsafe {
        let flags = libc::fcntl(fd, libc::F_GETFD);
        if flags >= 0 {
            libc::fcntl(fd, libc::F_SETFD, flags | libc::FD_CLOEXEC);
        }
    }
}

fn set_winsize(fd: RawFd, cols: u16, rows: u16) -> io::Result<()> {
    let ws = libc::winsize { ws_row: rows, ws_col: cols, ws_xpixel: 0, ws_ypixel: 0 };
    // SAFETY: TIOCSWINSZ reads one winsize.
    if unsafe { libc::ioctl(fd, libc::TIOCSWINSZ as _, &ws) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// A terminal: its master and its slave, the master close-on-exec.
fn open_pty(cols: u16, rows: u16) -> io::Result<(File, File)> {
    // SAFETY: plain calls on a descriptor this function owns.
    unsafe {
        let m = libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY);
        if m < 0 {
            return Err(io::Error::last_os_error());
        }
        let master = File::from_raw_fd(m);
        set_cloexec(m);
        if libc::grantpt(m) != 0 || libc::unlockpt(m) != 0 {
            return Err(io::Error::last_os_error());
        }
        let name = pts_name(m)?;
        let slave = std::fs::OpenOptions::new().read(true).write(true).custom_flags(libc::O_NOCTTY).open(&name)?;
        set_winsize(m, cols, rows)?;
        Ok((master, slave))
    }
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn pts_name(m: RawFd) -> io::Result<PathBuf> {
    let mut buf = vec![0 as libc::c_char; 128];
    // SAFETY: the buffer is as long as said.
    if unsafe { libc::ptsname_r(m, buf.as_mut_ptr(), buf.len()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: ptsname_r wrote a NUL-terminated name.
    let name = unsafe { std::ffi::CStr::from_ptr(buf.as_ptr()) };
    Ok(PathBuf::from(name.to_string_lossy().into_owned()))
}

#[cfg(not(any(target_os = "linux", target_os = "android")))]
fn pts_name(m: RawFd) -> io::Result<PathBuf> {
    // SAFETY: the shim has one thread when it opens its terminal, so the
    // static buffer ptsname returns is not shared.
    let name = unsafe { libc::ptsname(m) };
    if name.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: a NUL-terminated name.
    let name = unsafe { std::ffi::CStr::from_ptr(name) };
    Ok(PathBuf::from(name.to_string_lossy().into_owned()))
}

/// Bind the socket (at `socket`, absolute), start the child, write the
/// metadata.
pub(super) fn prepare(opts: Options, socket: PathBuf) -> io::Result<Prepared> {
    let dir = socket.parent().ok_or_else(|| other("the socket has no folder"))?;
    ensure_private_dir(dir)?;
    if std::fs::symlink_metadata(&socket).is_ok() {
        if UnixStream::connect(&socket).is_ok() {
            return Err(io::Error::new(io::ErrorKind::AddrInUse, format!("a shim already listens at {}", socket.display())));
        }
        std::fs::remove_file(&socket)?;
    }
    // A tight mask for the bind, so the socket is never open to anyone else,
    // not even for a moment; the child gets the mask the shim was given.
    // SAFETY: umask only swaps the process's mask.
    let old = unsafe { libc::umask(0o077) };
    let bound = UnixListener::bind(&socket);
    // SAFETY: as above.
    unsafe { libc::umask(old) };
    let listener = bound?;
    std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o600))?;
    listener.set_nonblocking(true)?;

    let started = spawn_child(&opts);
    let (child, input, outputs, master) = match started {
        Ok(started) => started,
        Err(err) => {
            let _ = std::fs::remove_file(&socket);
            return Err(err);
        }
    };
    let pid = child.id() as i32;
    let cmd: Vec<String> = opts.cmd.iter().map(|w| w.to_string_lossy().into_owned()).collect();
    let started_at_ms = now_ms();
    let shim_pid = std::process::id() as i32;
    let meta = Metadata { cmd: cmd.clone(), started_at_ms, pid, shim_pid, tag: opts.tag.clone(), pty: opts.pty.is_some() };
    write_private(&metadata_path(&socket), serde_json::to_vec_pretty(&meta).map_err(|e| other(e.to_string()))?.as_slice())?;

    let shared = Arc::new(Shared {
        state: Mutex::new(State { ring: Ring::new(opts.ring_bytes), exit: None, readers_open: outputs.len(), attached: 0, answering: 0, quiet_since: Instant::now() }),
        changed: Condvar::new(),
        input: Mutex::new(Some(input)),
        sys: Sys { master },
        pid,
        shim_pid,
        cmd,
        tag: opts.tag.clone(),
        pty: opts.pty.is_some(),
        started_at_ms,
        socket,
    });
    for (kind, file) in outputs {
        let shared = shared.clone();
        std::thread::spawn(move || read_into(shared, file, kind));
    }
    {
        let shared = shared.clone();
        std::thread::spawn(move || wait_child(shared, child));
    }
    Ok(Prepared { listener, shared, linger: opts.linger })
}

type Started = (Child, File, Vec<(EventKind, File)>, Option<RawFd>);

fn spawn_child(opts: &Options) -> io::Result<Started> {
    let mut command = Command::new(&opts.cmd[0]);
    command.args(&opts.cmd[1..]);
    match opts.pty {
        Some((cols, rows)) => {
            let (master, slave) = open_pty(cols, rows)?;
            command.stdin(Stdio::from(slave.try_clone()?)).stdout(Stdio::from(slave.try_clone()?)).stderr(Stdio::from(slave.try_clone()?));
            // SAFETY: setsid and ioctl are async-signal-safe. The child leads
            // a session of its own with the terminal as its controlling one.
            unsafe {
                command.pre_exec(|| {
                    if libc::setsid() < 0 {
                        return Err(io::Error::last_os_error());
                    }
                    if libc::ioctl(0, libc::TIOCSCTTY as _, 0) != 0 {
                        return Err(io::Error::last_os_error());
                    }
                    Ok(())
                });
            }
            let child = command.spawn()?;
            drop(slave);
            let input = master.try_clone()?;
            let reader = master.try_clone()?;
            let fd = master.into_raw_fd();
            Ok((child, input, vec![(EventKind::Out, reader)], Some(fd)))
        }
        None => {
            command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).process_group(0);
            let mut child = command.spawn()?;
            let to_file = |fd: RawFd| unsafe { File::from_raw_fd(fd) };
            let input = to_file(child.stdin.take().ok_or_else(|| other("no stdin"))?.into_raw_fd());
            let out = to_file(child.stdout.take().ok_or_else(|| other("no stdout"))?.into_raw_fd());
            let err = to_file(child.stderr.take().ok_or_else(|| other("no stderr"))?.into_raw_fd());
            Ok((child, input, vec![(EventKind::Out, out), (EventKind::Err, err)], None))
        }
    }
}

/// `bytes` at `path`, only this user's to read: written whole beside it in a
/// file made anew, of a name no one can tell beforehand (never through a link
/// or into a file put there first), then moved into place.
fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let (tmp, mut file) = create_aside(path, unguessed)?;
    let written = file.write_all(bytes).and_then(|()| std::fs::rename(&tmp, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written
}

/// A new file beside `path`, `<path's name>.tmp.<what `name` gives>`: another
/// name where one is taken, a few times.
fn create_aside(path: &Path, mut name: impl FnMut() -> String) -> io::Result<(PathBuf, File)> {
    let mut taken = io::Error::from(io::ErrorKind::AlreadyExists);
    for _ in 0..8 {
        let tmp = path.with_extension(format!("tmp.{}", name()));
        match std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC).open(&tmp) {
            Ok(file) => return Ok((tmp, file)),
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => taken = err,
            Err(err) => return Err(err),
        }
    }
    Err(taken)
}

/// A name no one else can tell beforehand: each `RandomState` is keyed from
/// the system's own randomness.
fn unguessed() -> String {
    use std::hash::{BuildHasher, Hasher};
    let word = || std::collections::hash_map::RandomState::new().build_hasher().finish();
    format!("{:016x}{:016x}", word(), word())
}

fn wait_child(shared: Arc<Shared>, mut child: Child) {
    let (code, signal) = loop {
        match child.wait() {
            Ok(status) => break (status.code(), status.signal()),
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => break (None, None),
        }
    };
    record_exit(&shared, code, signal);
}

/// The clients waiting now, after up to `wait` for the first.
pub(super) fn accept(listener: &UnixListener, wait: Duration) -> Vec<UnixStream> {
    let mut pfd = libc::pollfd { fd: listener.as_raw_fd(), events: libc::POLLIN, revents: 0 };
    let millis = i32::try_from(wait.as_millis()).unwrap_or(i32::MAX);
    // SAFETY: one pollfd, valid for the call.
    let ready = unsafe { libc::poll(&mut pfd, 1, millis) };
    let mut streams = Vec::new();
    if ready > 0 {
        while let Ok((stream, _)) = listener.accept() {
            streams.push(stream);
        }
    }
    streams
}

pub(super) fn resize(shared: &Shared, cols: u16, rows: u16) -> Message {
    match shared.sys.master {
        Some(fd) => match set_winsize(fd, cols, rows) {
            Ok(()) => Message::Ok,
            Err(err) => Message::Error { error: format!("resize: {err}") },
        },
        None => Message::Error { error: "not a terminal: started without --pty".into() },
    }
}

pub(super) fn signal(shared: &Shared, sig: i32) -> Message {
    // SAFETY: plain signals to the child this shim started, and to the
    // group it leads.
    let sent = unsafe { libc::kill(-shared.pid, sig) == 0 || libc::kill(shared.pid, sig) == 0 };
    if sent {
        Message::Ok
    } else {
        Message::Error { error: format!("signal {sig}: {}", io::Error::last_os_error()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The metadata is written in a file made anew: a link or a file put in
    /// the way first is neither followed, cut nor kept.
    #[test]
    fn what_is_written_goes_through_no_link_put_there_first() {
        let dir = std::env::temp_dir().join(format!("pill-shim-aside-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (path, victim) = (dir.join("s.json"), dir.join("victim"));
        std::fs::write(&victim, "kept").unwrap();
        // The name it had once, told by its process alone.
        std::os::unix::fs::symlink(&victim, path.with_extension(format!("tmp.{}", std::process::id()))).unwrap();
        write_private(&path, b"{}").unwrap();
        assert_eq!((std::fs::read(&path).unwrap(), std::fs::read_to_string(&victim).unwrap()), (b"{}".to_vec(), "kept".to_owned()));
        assert_eq!(std::fs::metadata(&path).unwrap().mode() & 0o777, 0o600);
        // Even where its name is told: another is taken, or none.
        std::os::unix::fs::symlink(&victim, path.with_extension("tmp.a")).unwrap();
        let mut names = ["a", "b"].into_iter();
        let (made, _) = create_aside(&path, || names.next().unwrap().to_owned()).unwrap();
        assert_eq!(made, path.with_extension("tmp.b"));
        assert_eq!(create_aside(&path, || "a".to_owned()).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read_to_string(&victim).unwrap(), "kept");
        std::fs::remove_file(made).unwrap();
        // Nothing is left beside it but what was put there.
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 4);
        assert_ne!(unguessed(), unguessed());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
