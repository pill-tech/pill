//! The watchdog taking up its own new program without stopping.
//!
//! A release replaces `pill-watchdog` too, but a process runs the file it
//! was started from until it ends, and a service manager starts the
//! watchdog once. So the watchdog runs the new file itself: `execve` in
//! place, the same process to systemd (`MainPID`) and launchd, and the same
//! parent to the hub.
//!
//! **When.** Only once a hub is through: healthy, its probation (and its
//! gateway's) passed, `pending.json` and `swap.json` gone, and healthy for
//! [`SETTLE`]. The watchdog that made a swap is the one that watches it and
//! rolls it back, never one that came with the release on trial; and a
//! release rolled back has put the old `pill-watchdog` back (a rename: the
//! very file this process runs), so there is nothing to take up. The hub
//! runs on all the while and is taken over, not started again.
//!
//! The `pill-hub` in place is the one that runs, too. `install.sh` renames a
//! release's `pill-hub` in, then its `pill-watchdog`, and asks for the reload
//! only later: a new `pill-watchdog` seen with a `pill-hub` no one started yet
//! waits until that one runs and is through. An install that is not asked to
//! set the hub up asks for no reload at all: both wait then until the hub is
//! next started, however long that is, which is said once for each new
//! `pill-watchdog`.
//!
//! **What first.** The file on disk is another than the one this process
//! runs (by size, inode and time), and says on `--self-check`, with this
//! process's own arguments and within [`Options::self_check`], that it reads
//! them and takes a hand-off of this form ([`HANDOFF`]). One that fails, says
//! nothing in time, or is too old to know the option is said and never run:
//! this process runs on, and asks that file again only once another hub start
//! is through. While the hub runs on, the file is looked at again every
//! [`Options::recheck`]: one put in place later is taken up too (with a new
//! `pill-hub` beside it, only once that hub is through), and one that
//! could not be run for a reason that passes (still open for writing) is
//! tried again.
//!
//! **What is handed on**, as [`HANDOFF_ENV`] (taken out of the environment
//! as it is read, and no one's but the process it names): the clients'
//! listening socket, the open `watchdog.lock` (its lock goes with it: no
//! moment in which a second watchdog could take it), the hub's status pipe,
//! and the hub's process id. Those three descriptors alone are kept across
//! the exec, and closed on exec again as the new program reads them. SIGTERM,
//! SIGINT and SIGHUP are held back from before the exec until the new
//! program has its handlers, and are then delivered: none is lost, and none
//! ends the process with its hub left behind.
//!
//! **Never in a loop.** The file run is named in the hand-off and is never
//! run again by what comes of it, whatever file that finds it runs: only yet
//! another one is.
//!
//! **When the new program cannot take over** (a descriptor is not what it
//! was said to be, or is named twice), it stops the hub it cannot hear, keeps
//! what it was handed that is sound (the address stays held), and starts as
//! it ever does. A hand-off it cannot read, or that is not for it, is let go
//! whole: the descriptors it names are closed and the hub, where it is this
//! process's child, stopped, so neither the lock nor the hub is left behind.
//! A hub that ended meanwhile is taken over as one that did: how it ended
//! says what is next, as ever, and its process id is never signalled.
//!
//! A watchdog the desktop app started (`--parent-pid`) is left to the app,
//! which starts the new one as it starts again itself after an update; so is
//! one not run from the folder it swaps, which a release does not replace.
//! On Windows there is no exec, and a running program's file is moved aside:
//! nothing is done there, and the new one runs from the next start of the
//! app or the service.

use std::convert::Infallible;
use std::ffi::{CString, OsString};
use std::os::fd::{AsFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::FileTypeExt;
use std::os::unix::process::ExitStatusExt;
use std::process::ExitStatus;

use serde::{Deserialize, Serialize};

use super::*;

/// The hand-off, in the environment of the program run in this one's place.
const HANDOFF_ENV: &str = "PILL_WATCHDOG_HANDOFF";

/// The form of the hand-off: a program that takes another is not run.
/// Raised when [`Handoff`] changes in a way the one before cannot be read as.
const HANDOFF: u32 = 1;

/// How long a hub has been healthy before the watchdog takes up its new
/// program: as long as an answer of the holding page may take to be asked
/// for, so none is cut off.
const SETTLE: Duration = Duration::from_secs(3);

/// What `pill-watchdog --self-check` says, its arguments read.
pub fn self_check_answer() -> Value {
    json!({ "ok": true, "version": env!("CARGO_PKG_VERSION"), "handoff": HANDOFF })
}

/// The signals the watchdog handles.
fn handled() -> libc::sigset_t {
    // SAFETY: a set made empty before it is read, and three valid signals.
    unsafe {
        let mut set = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        for signal in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
            libc::sigaddset(&mut set, signal);
        }
        set
    }
}

/// Holds the signals the watchdog handles back from this thread, as it was
/// again once dropped. Every other thread of the watchdog is started with
/// them held back ([`spawn_quiet`]), so they then wait for the process.
struct Quiet(libc::sigset_t);

impl Quiet {
    fn hold() -> Quiet {
        // SAFETY: both sets are valid for the call, and the old one written.
        unsafe {
            let mut old = std::mem::zeroed();
            libc::pthread_sigmask(libc::SIG_BLOCK, &handled(), &mut old);
            Quiet(old)
        }
    }
}

impl Drop for Quiet {
    fn drop(&mut self) {
        // SAFETY: the set `hold` was given.
        unsafe {
            libc::pthread_sigmask(libc::SIG_SETMASK, &self.0, std::ptr::null_mut());
        }
    }
}

/// Lets the signals the watchdog handles through, once it has its handlers:
/// those held back across an exec come now.
pub(crate) fn hear_signals() {
    // SAFETY: a valid set; the old one is not asked for.
    unsafe {
        libc::pthread_sigmask(libc::SIG_UNBLOCK, &handled(), std::ptr::null_mut());
    }
}

/// A thread the watchdog's signals never go to: they are the main thread's,
/// so holding them back there holds them for the process.
pub(crate) fn spawn_quiet<T: Send + 'static>(run: impl FnOnce() -> T + Send + 'static) -> std::thread::JoinHandle<T> {
    let _quiet = Quiet::hold();
    std::thread::spawn(run)
}

/// The hub running: started by this program, or by the one this process ran
/// before. It is this process's child either way.
pub(crate) enum Hub {
    Started(Child),
    TakenOver { pid: libc::pid_t, ended: Option<ExitStatus> },
}

impl Hub {
    pub(crate) fn id(&self) -> u32 {
        match self {
            Hub::Started(child) => child.id(),
            Hub::TakenOver { pid, .. } => *pid as u32,
        }
    }

    /// Whether one taken over was seen to have ended: its process id may be
    /// another's by now.
    pub(crate) fn is_ended(&self) -> bool {
        matches!(self, Hub::TakenOver { ended: Some(_), .. })
    }

    pub(crate) fn try_wait(&mut self) -> std::io::Result<Option<ExitStatus>> {
        match self {
            Hub::Started(child) => child.try_wait(),
            Hub::TakenOver { pid, ended } => {
                if ended.is_none() {
                    *ended = reap(*pid, libc::WNOHANG)?;
                }
                Ok(*ended)
            }
        }
    }

    pub(crate) fn wait(&mut self) -> std::io::Result<ExitStatus> {
        match self {
            Hub::Started(child) => child.wait(),
            Hub::TakenOver { pid, ended } => loop {
                if let Some(status) = *ended {
                    return Ok(status);
                }
                *ended = reap(*pid, 0)?;
            },
        }
    }

    /// Kills it, unless its end was seen: its process id may then be
    /// another's.
    pub(crate) fn kill(&mut self) -> std::io::Result<()> {
        match self {
            Hub::Started(child) => child.kill(),
            Hub::TakenOver { ended: Some(_), .. } => Ok(()),
            Hub::TakenOver { pid, ended: None } => {
                // SAFETY: a signal to our own child, not reaped yet.
                match unsafe { libc::kill(*pid, libc::SIGKILL) } {
                    0 => Ok(()),
                    _ => Err(std::io::Error::last_os_error()),
                }
            }
        }
    }
}

/// How the child `pid` ended, or None while it runs (`WNOHANG`).
fn reap(pid: libc::pid_t, flags: libc::c_int) -> std::io::Result<Option<ExitStatus>> {
    loop {
        let mut status = 0;
        // SAFETY: `status` is written for the length of the call.
        match unsafe { libc::waitpid(pid, &mut status, flags) } {
            0 => return Ok(None),
            done if done == pid => return Ok(Some(ExitStatus::from_raw(status))),
            _ => {
                let err = std::io::Error::last_os_error();
                if err.kind() != std::io::ErrorKind::Interrupted {
                    return Err(err);
                }
            }
        }
    }
}

/// What the program run in this one's place is told.
#[derive(Debug, Serialize, Deserialize)]
struct Handoff {
    form: u32,
    /// The process it is for: an exec keeps it.
    pid: u32,
    clients_fd: RawFd,
    lock_fd: RawFd,
    status_fd: RawFd,
    hub: libc::pid_t,
    /// The version of the hub running, and its file as it was started.
    hub_version: String,
    hub_file: Option<Value>,
    /// The file run ([`program_id`]), and where it is.
    program: Value,
    path: String,
    /// How many times this process has run a new program, this one counted.
    execs: u32,
}

/// The hub a new program took over: its version, and its file.
pub(crate) type TookOver = (String, Option<Value>);

/// What the watchdog knows of its own program.
pub(crate) struct Own {
    /// Where a release puts the next one, and the file this process runs.
    /// None where a release does not replace it, or it is the app's to start.
    program: Option<(PathBuf, Value)>,
    /// The file this process last ran in place of another, or could not run
    /// for good.
    tried: Mutex<Option<Value>>,
    /// The file last said to wait for the `pill-hub` beside it.
    waits: Mutex<Option<Value>>,
    execs: u32,
    /// The version of the hub running, as [`Watchdog::run`] knows it.
    hub_version: Mutex<String>,
    /// The hub to take over, until the run does.
    taken: Mutex<Option<(Hub, StatusPipe)>>,
    took_over: Option<TookOver>,
}

/// What a start begins with: what the program before handed on, where one
/// did ([`HANDOFF_ENV`]).
pub(crate) fn begin(options: &Options) -> Begun {
    let handed = std::env::var_os(HANDOFF_ENV);
    if handed.is_some() {
        // Nothing it starts is handed it on.
        std::env::remove_var(HANDOFF_ENV);
    }
    begin_with(options, handed)
}

/// [`begin`], with what [`HANDOFF_ENV`] said.
fn begin_with(options: &Options, handed: Option<OsString>) -> Begun {
    let Some(handed) = handed else {
        return Begun { own: Own::new(own_program_said(options, None), None, 0), lock: None, listener: None };
    };
    let handed = handed.to_string_lossy();
    let handoff = serde_json::from_str::<Handoff>(&handed).ok().filter(|handoff| handoff.form == HANDOFF && handoff.pid == std::process::id());
    let Some(handoff) = handoff else {
        eprintln!("pill-watchdog: what the pill-watchdog before this one handed on cannot be read, or is not for this process; it is let go, and the hub is started again");
        let_go(&handed, options.stop_grace);
        let program = own_program_said(options, None);
        // What is in place may be what came to this: not run again.
        let tried = program.as_ref().and_then(|(path, _)| program_id(path));
        return Begun { own: Own::new(program, tried, 0), lock: None, listener: None };
    };
    let program = own_program_said(options, Some(Path::new(&handoff.path)));
    let taken = take_over(&handoff, options);
    let mut own = Own::new(program, Some(handoff.program), handoff.execs);
    if let Some(hub) = taken.hub {
        own.taken = Mutex::new(Some(hub));
        own.took_over = Some((handoff.hub_version, handoff.hub_file));
    }
    Begun { own, lock: taken.lock, listener: taken.listener }
}

/// Lets go of what a hand-off that is not taken names, as far as it can be
/// made out: the hub is stopped, where it is this process's child, and the
/// descriptors are closed, the lock's with them.
fn let_go(handed: &str, grace: Duration) {
    let fds = inherited(["clients_fd", "lock_fd", "status_fd"].map(|name| number(handed, name).unwrap_or(-1)));
    let mut hub = Hub::TakenOver { pid: number(handed, "hub").unwrap_or(-1), ended: None };
    if ours(&mut hub) {
        stop(&mut hub, grace);
    }
    // Only now: the hub may still have said something as it stopped.
    drop(fds);
}

/// The number `name` has in `handed`, JSON that may be cut short or of
/// another form. One it is cut short after may not be whole, and is none.
fn number(handed: &str, name: &str) -> Option<libc::c_int> {
    let (_, after) = handed.split_once(&format!("\"{name}\""))?;
    let after = after.trim_start().strip_prefix(':')?.trim_start();
    let end = after.find(|c: char| !c.is_ascii_digit())?;
    after[..end].parse().ok()
}

/// [`own_program`], said where there is none.
fn own_program_said(options: &Options, path: Option<&Path>) -> Option<(PathBuf, Value)> {
    own_program(options, path).map_err(|why| eprintln!("pill-watchdog: a new pill-watchdog put in place is not taken up while this one runs: {why}")).ok()
}

/// Where the next program is put, and the file this process runs: only where
/// it runs from the folder it swaps, and no app started it. Else why not.
fn own_program(options: &Options, path: Option<&Path>) -> Result<(PathBuf, Value), String> {
    if options.parent.is_some() {
        return Err("the app that started it starts the new one".into());
    }
    let path = match path {
        Some(path) => path.to_path_buf(),
        // Read as it starts: once a release moved the file aside, the system
        // names where it was moved to.
        None => std::env::current_exe().and_then(|path| path.canonicalize()).map_err(|err| format!("where it runs from is not known: {err}"))?,
    };
    let folder = path.parent().and_then(|folder| folder.canonicalize().ok());
    if path.file_name().is_none_or(|name| name != "pill-watchdog") || folder.is_none() || folder != options.install.canonicalize().ok() {
        return Err(format!("it runs as {}, not as the pill-watchdog in {}", path.display(), options.install.display()));
    }
    // The file run, even where another is at its path by now.
    let running = running_file().and_then(|file| program_id(&file)).or_else(|| program_id(&path));
    let running = running.ok_or_else(|| format!("{} cannot be read", path.display()))?;
    Ok((path, running))
}

/// The file this process runs, wherever it is by now.
#[cfg(target_os = "linux")]
fn running_file() -> Option<PathBuf> {
    Some("/proc/self/exe".into())
}

/// The file this process runs, wherever it was moved to: the kernel names it
/// by the file, where `current_exe` names the path it was run by.
#[cfg(target_os = "macos")]
fn running_file() -> Option<PathBuf> {
    // PROC_PIDPATHINFO_MAXSIZE: a longer one is refused.
    let mut path = vec![0u8; 4096];
    // SAFETY: the buffer is as long as said, and written for the call.
    let len = unsafe { libc::proc_pidpath(libc::getpid(), path.as_mut_ptr().cast(), path.len() as u32) };
    path.truncate(usize::try_from(len).ok().filter(|len| *len > 0)?);
    Some(OsString::from_vec(path).into())
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn running_file() -> Option<PathBuf> {
    std::env::current_exe().ok()
}

/// What of a hand-off is sound.
struct Taken {
    listener: Option<TcpListener>,
    lock: Option<fs::File>,
    hub: Option<(Hub, StatusPipe)>,
}

/// Takes what `handoff` names, each descriptor closed on exec again. Unless
/// all of it is sound, the hub is stopped: it could not be watched.
fn take_over(handoff: &Handoff, options: &Options) -> Taken {
    // All three first: none is left open to what is started next.
    let [clients, lock, status] = inherited([handoff.clients_fd, handoff.lock_fd, handoff.status_fd]);
    let listener = clients.filter(listens).map(TcpListener::from).filter(|listener| listener.local_addr().is_ok() && listener.set_nonblocking(true).is_ok());
    // The lock of this hub's folder, and held: locking what is locked by the
    // same open file changes nothing.
    let lock = lock.map(fs::File::from).filter(|file| {
        let there = info_of_path(&options.data.join("watchdog.lock"), false);
        matches!((info_of_file(file), there), (Ok(held), Ok(there)) if same_file(&held, &there)) && file.try_lock().is_ok()
    });
    let mut hub = Hub::TakenOver { pid: handoff.hub, ended: None };
    let ours = ours(&mut hub);
    let status = status.map(fs::File::from).filter(|file| file.metadata().is_ok_and(|meta| meta.file_type().is_fifo()));
    let pipe = status.and_then(|read| std::io::pipe().ok().map(|wake| StatusPipe::new(read, wake)));
    match pipe {
        Some(pipe) if ours && listener.is_some() && lock.is_some() => Taken { listener, lock, hub: Some((hub, pipe)) },
        _ => {
            eprintln!("pill-watchdog: what the pill-watchdog before this one handed on is not whole; the hub is started again");
            if ours {
                stop(&mut hub, options.stop_grace);
            }
            Taken { listener, lock, hub: None }
        }
    }
}

/// Whether a hub handed on is this process's child: one that is not is never
/// signalled. One that has ended is reaped.
fn ours(hub: &mut Hub) -> bool {
    hub.id() as libc::pid_t > 1 && hub.try_wait().is_ok()
}

/// Descriptors kept across the exec, closed on the next. None for one that is
/// not open, is one of the standard ones, or was named before: it has one
/// owner, and is closed once.
fn inherited(fds: [RawFd; 3]) -> [Option<OwnedFd>; 3] {
    std::array::from_fn(|n| {
        let fd = fds[n];
        // SAFETY: fcntl on any number only says whether it is open. One that
        // is was kept open for this process alone, and nothing else here owns
        // it: not the ones before it either.
        unsafe {
            if fd <= libc::STDERR_FILENO || fds[..n].contains(&fd) || libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) != 0 {
                return None;
            }
            Some(OwnedFd::from_raw_fd(fd))
        }
    })
}

/// Whether `fd` is a stream socket that listens.
fn listens(fd: &OwnedFd) -> bool {
    socket_option::<libc::c_int>(fd, libc::SOL_SOCKET, libc::SO_TYPE) == Some(libc::SOCK_STREAM) && in_listen_state(fd)
}

/// Whether `listen` was called on the stream socket `fd`.
#[cfg(not(target_os = "macos"))]
fn in_listen_state(fd: &OwnedFd) -> bool {
    socket_option::<libc::c_int>(fd, libc::SOL_SOCKET, libc::SO_ACCEPTCONN).is_some_and(|listens| listens != 0)
}

/// Whether `listen` was called on the stream socket `fd`. macOS has
/// `SO_ACCEPTCONN`'s name and never answers it (`ENOPROTOOPT`): TCP says the
/// state the socket is in.
#[cfg(target_os = "macos")]
fn in_listen_state(fd: &OwnedFd) -> bool {
    /// As in `<netinet/tcp_fsm.h>`: `libc` does not have it.
    const TCPS_LISTEN: u8 = 1;
    socket_option::<libc::tcp_connection_info>(fd, libc::IPPROTO_TCP, libc::TCP_CONNECTION_INFO).is_some_and(|tcp| tcp.tcpi_state == TCPS_LISTEN)
}

/// What the socket `fd` says of the option `name` of `level`, None where it
/// says nothing. `T` is what C has for it: an int, or a struct of integers.
fn socket_option<T: Copy>(fd: &OwnedFd, level: libc::c_int, name: libc::c_int) -> Option<T> {
    // SAFETY: integers alone, for which zero is a value.
    let mut value: T = unsafe { std::mem::zeroed() };
    let mut len = std::mem::size_of::<T>() as libc::socklen_t;
    // SAFETY: a value to fill and its length, both valid for the call.
    (unsafe { libc::getsockopt(fd.as_raw_fd(), level, name, (&raw mut value).cast(), &mut len) } == 0).then_some(value)
}

/// Stops a hub: asked first, killed after `grace`.
fn stop(hub: &mut Hub, grace: Duration) {
    let until = Instant::now() + grace;
    if matches!(hub.try_wait(), Ok(None)) {
        // SAFETY: a signal to our own child, not reaped yet.
        unsafe {
            libc::kill(hub.id() as libc::pid_t, libc::SIGTERM);
        }
    }
    while matches!(hub.try_wait(), Ok(None)) {
        if Instant::now() >= until {
            let _ = hub.kill();
            let _ = hub.wait();
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The new program asked whether it can take over, while the hub is watched
/// on. Killed when it is let go before it has answered.
pub(crate) struct SelfCheck {
    child: Child,
    until: Instant,
    within: Duration,
}

impl SelfCheck {
    fn start(program: &Path, within: Duration) -> Result<SelfCheck, Refusal> {
        let child = Command::new(program)
            .arg("--self-check")
            .args(std::env::args_os().skip(1))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|err| Refusal::of("its self-check did not start", &err))?;
        Ok(SelfCheck { child, until: Instant::now() + within, within })
    }

    /// What came of it, or None while it is not done.
    fn poll(&mut self) -> Option<Result<(), String>> {
        let status = match self.child.try_wait() {
            Ok(None) if Instant::now() < self.until => return None,
            Ok(None) => return Some(Err(format!("its self-check did not answer in {:?}", self.within))),
            Ok(Some(status)) => status,
            Err(err) => return Some(Err(format!("its self-check: {err}"))),
        };
        if !status.success() {
            return Some(Err(format!("its self-check failed ({status})")));
        }
        let said = self.child.stdout.take().and_then(self_check_said).and_then(|line| serde_json::from_slice::<Value>(&line).ok()).unwrap_or_default();
        Some(if said["ok"] != true {
            Err("its self-check did not say it is fit to run".into())
        } else if said["handoff"] != HANDOFF {
            Err(format!("it takes a hand-off of form {}, not {HANDOFF}", said["handoff"]))
        } else {
            Ok(())
        })
    }
}

impl Drop for SelfCheck {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Why a new program is not taken up.
#[derive(Debug)]
struct Refusal {
    why: String,
    /// Not the file's doing, or not for long: it is tried again.
    passes: bool,
}

impl Refusal {
    fn of(what: &str, err: &std::io::Error) -> Refusal {
        // A file still open for writing, or the machine short of something.
        let passes = matches!(err.raw_os_error(), Some(libc::ETXTBSY | libc::EAGAIN | libc::ENOMEM | libc::EMFILE | libc::ENFILE | libc::EINTR));
        Refusal { why: format!("{what}: {err}"), passes }
    }
}

impl From<String> for Refusal {
    fn from(why: String) -> Refusal {
        Refusal { why, passes: false }
    }
}

/// How far the watchdog is with a new program of its own, in one run of the
/// hub, from when the hub is through.
pub(crate) enum Successor {
    /// To be looked for, `wait` after `since`. The file `refused` was found
    /// unfit in this run of the hub, and is not asked again in it.
    Look { since: Instant, wait: Duration, refused: Option<Value> },
    /// The file `id` is asked whether it can take over.
    Check { id: Value, check: SelfCheck },
    /// It can: run as soon as nothing is under way.
    Ready { id: Value },
    /// Nothing more in this run of the hub.
    Done,
}

impl Successor {
    pub(crate) fn look(wait: Duration) -> Successor {
        Successor::Look { since: Instant::now(), wait, refused: None }
    }
}

impl Own {
    fn new(program: Option<(PathBuf, Value)>, tried: Option<Value>, execs: u32) -> Own {
        Own { program, tried: Mutex::new(tried), waits: Mutex::default(), execs, hub_version: Mutex::default(), taken: Mutex::new(None), took_over: None }
    }

    /// The file this process runs and how many it ran before, for
    /// `watchdog.json`.
    pub(crate) fn said(&self) -> (Option<&Value>, u32) {
        (self.program.as_ref().map(|(_, running)| running), self.execs)
    }

    /// The process id of the hub to take over. None for one that has ended
    /// already: nothing may be sent to it.
    pub(crate) fn hub(&self) -> Option<u32> {
        self.taken.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref().filter(|(hub, _)| !hub.is_ended()).map(|(hub, _)| hub.id())
    }

    pub(crate) fn take_hub(&self) -> Option<(Hub, StatusPipe)> {
        self.taken.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take()
    }

    pub(crate) fn took_over(&self) -> Option<TookOver> {
        self.took_over.clone()
    }

    pub(crate) fn hub_is(&self, version: &str) {
        *self.hub_version.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = version.to_owned();
    }

    /// The program on disk, where it is one to take up: not the file this
    /// process runs, nor the one it ran last.
    fn replaced(&self) -> Option<(&Path, Value)> {
        let (path, running) = self.program.as_ref()?;
        let on_disk = program_id(path)?;
        let tried = self.tried.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        (on_disk != *running && tried.as_ref() != Some(&on_disk)).then_some((path, on_disk))
    }

    /// Says that the new program `id` waits for the `pill-hub` in place, once
    /// for each file: it is looked at again all the while.
    fn say_it_waits(&self, id: Value) {
        let mut waits = self.waits.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if waits.as_ref() != Some(&id) {
            eprintln!("pill-watchdog: a new pill-watchdog is in place; it waits for the pill-hub beside it to run");
            *waits = Some(id);
        }
    }
}

impl Watchdog {
    /// The program on disk, where it is one to take up now ([`Own::replaced`]):
    /// not while the `pill-hub` in place is another than the one that runs,
    /// started from `hub_file`. A release is on its way in then, and this
    /// process is the one to watch its hub's probation. That it waits is said.
    fn successor(&self, hub_file: &Option<Value>) -> Option<(&Path, Value)> {
        // In this order: a release's `pill-hub` is put in place ahead of its
        // `pill-watchdog`, so behind the new one of these the other is seen.
        let replaced = self.own.replaced()?;
        if hub_file.is_some() && program_id(&self.hub_program()) == *hub_file {
            return Some(replaced);
        }
        self.own.say_it_waits(replaced.1);
        None
    }

    /// One look, while the hub is through and nothing is asked of it: takes
    /// up a new `pill-watchdog` a step at a time, and never waits. Does not
    /// come back where the new program runs.
    pub(crate) fn succeed(&self, at: &mut Successor, said: &Said, hub: &mut Hub, reader: &mut Option<StatusReader>, hub_file: &Option<Value>) {
        match at {
            Successor::Done => {}
            Successor::Look { since, wait, refused } => {
                if since.elapsed() < *wait || said.healthy_since.is_none_or(|since| since.elapsed() < SETTLE) {
                    return;
                }
                let refused = refused.take();
                *at = match self.successor(hub_file).filter(|(_, id)| refused.as_ref() != Some(id)) {
                    None => Successor::Look { since: Instant::now(), wait: self.options.recheck, refused },
                    Some((path, id)) => match SelfCheck::start(path, self.options.self_check) {
                        Ok(check) => Successor::Check { id, check },
                        Err(why) => self.not_taken_up(id, why),
                    },
                };
            }
            Successor::Check { id, check } => {
                *at = match check.poll() {
                    None => return,
                    Some(Ok(())) => Successor::Ready { id: id.take() },
                    Some(Err(why)) => self.not_taken_up(id.take(), why.into()),
                };
            }
            Successor::Ready { id } => {
                // Old backups being deleted are not left half gone, nor a
                // swap half made.
                if prunes_running() || said.phase != "healthy" || self.pending_path().exists() || self.intent_path().exists() {
                    return;
                }
                // Only the file that was asked, and the hub's still the one
                // that runs.
                let Some((path, _)) = self.successor(hub_file).filter(|(_, now)| now == id) else {
                    *at = Successor::look(Duration::ZERO);
                    return;
                };
                if let Some(why) = self.take_up(path, id, hub, reader, hub_file) {
                    *at = self.not_taken_up(id.take(), why);
                }
            }
        }
    }

    /// Says why the file `id` in place is not taken up, and when one is looked
    /// for again.
    fn not_taken_up(&self, id: Value, Refusal { why, passes }: Refusal) -> Successor {
        let wait = self.options.recheck;
        let again = if passes { format!(" and tries again in {wait:?}") } else { String::new() };
        eprintln!("pill-watchdog: the new pill-watchdog in place is not taken up: {why}; this one runs on{again}");
        Successor::Look { since: Instant::now(), wait, refused: (!passes).then_some(id) }
    }

    /// Runs `path` in this process's place. Comes back with why not, or with
    /// None when it is not the moment (a signal came, or the hub is ending).
    fn take_up(&self, path: &Path, id: &Value, hub: &mut Hub, reader: &mut Option<StatusReader>, hub_file: &Option<Value>) -> Option<Refusal> {
        // The new program notes the files its output goes to as it finds
        // them: not one the hub has moved aside.
        self.follow_stdio();
        // For listening to the hub again where it is not run.
        let wake = match std::io::pipe() {
            Ok(wake) => wake,
            Err(err) => return Some(Refusal::of("no pipe to hear the hub by", &err)),
        };
        let _quiet = Quiet::hold();
        if stopping() || RELOAD.load(Ordering::SeqCst) {
            return None;
        }
        // What the hub has said is heard, none of it left in a buffer.
        let pipe = reader.take()?.pause();
        let well = self.said.lock().unwrap_or_else(std::sync::PoisonError::into_inner).phase == "healthy" && matches!(hub.try_wait(), Ok(None));
        let why = well.then(|| match self.exec(path, id, hub, &pipe, hub_file) {
            Err(why) => {
                if !why.passes {
                    *self.own.tried.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(id.clone());
                }
                why
            }
        });
        *reader = Some(StatusReader::start(StatusPipe::new(pipe, wake), self.said.clone()));
        why
    }

    fn exec(&self, path: &Path, id: &Value, hub: &Hub, status: &fs::File, hub_file: &Option<Value>) -> Result<Infallible, Refusal> {
        let handoff = Handoff {
            form: HANDOFF,
            pid: std::process::id(),
            clients_fd: self.listener.as_raw_fd(),
            lock_fd: self._lock.as_raw_fd(),
            status_fd: status.as_raw_fd(),
            hub: hub.id() as libc::pid_t,
            hub_version: self.own.hub_version.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone(),
            hub_file: hub_file.clone(),
            program: id.clone(),
            path: path.to_str().ok_or_else(|| "its path is not UTF-8".to_owned())?.to_owned(),
            execs: self.own.execs.saturating_add(1),
        };
        let handoff = serde_json::to_string(&handoff).map_err(|err| err.to_string())?;
        let program = c_string(path.as_os_str().to_owned())?;
        let args = std::env::args_os().map(c_string).collect::<Result<Vec<_>, _>>()?;
        let env = std::env::vars_os()
            .filter(|(name, _)| name != HANDOFF_ENV)
            .chain([(HANDOFF_ENV.into(), handoff.into())])
            .map(|(mut name, value)| {
                name.push("=");
                name.push(value);
                c_string(name)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let pointers = |strings: &[CString]| strings.iter().map(|s| s.as_ptr()).chain([std::ptr::null()]).collect::<Vec<_>>();
        let (argv, envp) = (pointers(&args), pointers(&env));
        eprintln!("pill-watchdog: a new pill-watchdog is in place; running it as this process ({}), the hub ({}) left running", std::process::id(), hub.id());
        let kept = [self.listener.as_fd(), self._lock.as_fd(), status.as_fd()].map(|fd| fd.as_raw_fd());
        let err = kept_across(kept, || {
            // SAFETY: strings that end in NUL and lists that end in null, all
            // alive for the call.
            unsafe { libc::execve(program.as_ptr(), argv.as_ptr(), envp.as_ptr()) };
            std::io::Error::last_os_error()
        });
        Err(match err {
            Ok(err) => Refusal::of("it could not be run", &err),
            // Not the file's doing.
            Err(err) => Refusal { why: format!("what it needs could not be kept open for it: {err}"), passes: true },
        })
    }
}

/// Runs `exec` with `kept` not closed on exec, and has them closed on it
/// again where it comes back. Not run at all unless each of them is kept: the
/// new program would be without one.
fn kept_across<T>(kept: [RawFd; 3], exec: impl FnOnce() -> T) -> std::io::Result<T> {
    // SAFETY: only the flag of a descriptor is set, whatever the number.
    let set = |fd: RawFd, flags: libc::c_int| match unsafe { libc::fcntl(fd, libc::F_SETFD, flags) } {
        -1 => Err(std::io::Error::last_os_error()),
        _ => Ok(()),
    };
    let done = kept.into_iter().try_for_each(|fd| set(fd, 0)).map(|()| exec());
    for fd in kept {
        let _ = set(fd, libc::FD_CLOEXEC);
    }
    done
}

fn c_string(of: OsString) -> Result<CString, String> {
    CString::new(of.into_vec()).map_err(|err| format!("{}: {err}", String::from_utf8_lossy(OsString::from_vec(err.clone().into_vec()).as_bytes())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::fd::IntoRawFd;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pill-watchdog-reexec-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn open(fd: RawFd) -> libc::c_int {
        // SAFETY: only asks.
        unsafe { libc::fcntl(fd, libc::F_GETFD) }
    }

    /// A child left running, as a hub is across the exec: what reaps it is
    /// what is tested.
    #[allow(clippy::zombie_processes)]
    fn left_running() -> libc::pid_t {
        Command::new("sleep").arg("60").spawn().unwrap().id() as libc::pid_t
    }

    /// A hand-off of a listener, the folder's lock, a pipe and a child.
    fn handed(data: &Path, hub: libc::pid_t) -> (Handoff, std::net::SocketAddr, std::io::PipeWriter) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let (read, write) = std::io::pipe().unwrap();
        let handoff = Handoff {
            form: HANDOFF,
            pid: std::process::id(),
            clients_fd: listener.into_raw_fd(),
            lock_fd: lock(data).unwrap().into_raw_fd(),
            status_fd: read.into_raw_fd(),
            hub,
            hub_version: "1".into(),
            hub_file: None,
            program: json!(1),
            path: "pill-watchdog".into(),
            execs: 1,
        };
        (handoff, address, write)
    }

    #[test]
    fn a_whole_hand_off_is_taken_with_its_lock_held_and_its_hub_running() {
        let data = folder("whole");
        let child = left_running();
        let (handoff, address, _write) = handed(&data, child);
        let options = Options::from_vars(data.clone(), address.to_string(), |_| None);
        let taken = take_over(&handoff, &options);
        assert_eq!(taken.listener.as_ref().unwrap().local_addr().unwrap(), address);
        for fd in [handoff.clients_fd, handoff.lock_fd, handoff.status_fd] {
            assert_eq!(open(fd), libc::FD_CLOEXEC, "closed on exec again");
        }
        assert!(lock(&data).is_err(), "no second watchdog");
        let (mut hub, _pipe) = taken.hub.unwrap();
        assert_eq!(hub.id() as libc::pid_t, child);
        assert!(hub.try_wait().unwrap().is_none());
        hub.kill().unwrap();
        assert_eq!(hub.wait().unwrap().signal(), Some(libc::SIGKILL));
        assert_eq!(hub.try_wait().unwrap().and_then(|status| status.signal()), Some(libc::SIGKILL), "its end is kept");
        hub.kill().unwrap();
        let _ = fs::remove_dir_all(&data);
    }

    #[test]
    fn a_hub_that_cannot_be_heard_is_stopped_and_the_address_and_lock_kept() {
        let data = folder("deaf");
        let child = left_running();
        let (mut handoff, address, _write) = handed(&data, child);
        // SAFETY: the pipe's read end, this test's.
        drop(unsafe { OwnedFd::from_raw_fd(handoff.status_fd) });
        handoff.status_fd = -1;
        let options = Options::from_vars(data.clone(), address.to_string(), |_| None);
        let taken = take_over(&handoff, &options);
        assert!(taken.hub.is_none());
        assert!(reap(handoff.hub, libc::WNOHANG).is_err(), "stopped, and reaped");
        assert!(TcpStream::connect(address).is_ok(), "the address is still held");
        assert!(taken.lock.is_some() && lock(&data).is_err());
        let _ = fs::remove_dir_all(&data);
    }

    #[test]
    fn a_lock_of_another_folder_is_not_taken_and_a_process_not_ours_is_left_alone() {
        let (data, other) = (folder("here"), folder("there"));
        drop(lock(&data).unwrap());
        let child = left_running();
        let (mut handoff, address, _write) = handed(&other, child);
        // Alive for sure, and no child of this process.
        // SAFETY: getppid has no preconditions.
        handoff.hub = unsafe { libc::getppid() };
        let taken = take_over(&handoff, &Options::from_vars(data.clone(), address.to_string(), |_| None));
        assert!(taken.lock.is_none() && taken.hub.is_none() && taken.listener.is_some());
        // SAFETY: signal 0 only asks.
        assert_eq!(unsafe { libc::kill(handoff.hub, 0) }, 0);
        stop(&mut Hub::TakenOver { pid: child, ended: None }, Duration::from_secs(5));
        for dir in [data, other] {
            let _ = fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn only_another_file_than_the_one_run_and_the_one_tried_is_taken_up() {
        let dir = folder("tried");
        let path = dir.join("pill-watchdog");
        fs::write(&path, "one").unwrap();
        let first = program_id(&path).unwrap();
        let own = Own::new(Some((path.clone(), first)), None, 0);
        assert!(own.replaced().is_none(), "the one it runs");
        fs::write(dir.join("next"), "another").unwrap();
        fs::rename(dir.join("next"), &path).unwrap();
        let (_, second) = own.replaced().unwrap();
        *own.tried.lock().unwrap() = Some(second);
        assert!(own.replaced().is_none(), "the one it tried");
        fs::write(dir.join("next"), "a third one").unwrap();
        fs::rename(dir.join("next"), &path).unwrap();
        assert!(own.replaced().is_some(), "a later one");
        fs::remove_file(&path).unwrap();
        assert!(own.replaced().is_none(), "none there");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_watchdog_of_an_app_or_of_another_folder_is_not_replaced() {
        let dir = folder("whose");
        let path = dir.join("pill-watchdog");
        fs::write(&path, "one").unwrap();
        let mut options = Options::from_vars(dir.clone(), String::new(), |_| None);
        options.install = dir.clone();
        assert!(own_program(&options, Some(&path)).is_ok());
        options.parent = Some(77);
        assert!(own_program(&options, Some(&path)).is_err(), "the app's");
        options.parent = None;
        options.install = std::env::temp_dir();
        assert!(own_program(&options, Some(&path)).is_err(), "another folder's");
        let _ = fs::remove_dir_all(&dir);
    }

    /// Tries again for a while: a program another test starts holds a copy of
    /// every descriptor for a moment.
    fn soon<T>(what: &str, mut get: impl FnMut() -> std::io::Result<T>) -> T {
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            match get() {
                Ok(got) => return got,
                Err(err) => assert!(Instant::now() < until, "{what}: {err}"),
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn close(fd: RawFd) {
        // SAFETY: a descriptor of this test's own, used no more.
        drop(unsafe { OwnedFd::from_raw_fd(fd) });
    }

    /// Put in place by a rename, as a release does.
    fn put(path: &Path, text: &str, mode: u32) -> Value {
        use std::os::unix::fs::PermissionsExt;
        let next = path.with_extension("next");
        fs::write(&next, text).unwrap();
        fs::set_permissions(&next, fs::Permissions::from_mode(mode)).unwrap();
        fs::rename(&next, path).unwrap();
        program_id(path).unwrap()
    }

    #[test]
    fn a_descriptor_named_twice_has_one_owner() {
        let (read, write) = std::io::pipe().unwrap();
        let (read, write) = (read.into_raw_fd(), write.into_raw_fd());
        let taken = inherited([read, read, write]);
        assert_eq!(taken.each_ref().map(|fd| fd.as_ref().map(|fd| fd.as_raw_fd())), [Some(read), None, Some(write)]);
        assert_eq!([read, write].map(open), [libc::FD_CLOEXEC; 2]);
        std::mem::forget(taken);
        let taken = inherited([read, write, read]);
        assert!(taken[0].is_some() && taken[1].is_some() && taken[2].is_none());
        std::mem::forget(taken);
        let taken = inherited([read; 3]);
        assert!(taken[0].is_some() && taken[1].is_none() && taken[2].is_none());
        close(write);
        assert!(inherited([-1, libc::STDERR_FILENO, libc::STDERR_FILENO]).iter().all(Option::is_none), "never a standard one");
    }

    /// A hand-off changed by `change` is not whole: its hub is stopped, and
    /// what is left of it answered.
    fn not_whole(name: &str, change: impl FnOnce(&mut Handoff)) -> Taken {
        let data = folder(name);
        let (mut handoff, address, _write) = handed(&data, left_running());
        change(&mut handoff);
        let taken = take_over(&handoff, &Options::from_vars(data.clone(), address.to_string(), |_| None));
        assert!(taken.hub.is_none(), "{name}");
        assert!(reap(handoff.hub, libc::WNOHANG).is_err(), "{name}: stopped, and reaped");
        let _ = fs::remove_dir_all(&data);
        taken
    }

    #[test]
    fn a_hand_off_that_names_a_descriptor_twice_is_not_whole() {
        // A descriptor closed twice ends a test built with debug assertions.
        let taken = not_whole("clients-lock", |handoff| {
            close(handoff.lock_fd);
            handoff.lock_fd = handoff.clients_fd;
        });
        assert!(taken.listener.is_some() && taken.lock.is_none());
        let taken = not_whole("clients-status", |handoff| {
            close(handoff.status_fd);
            handoff.status_fd = handoff.clients_fd;
        });
        assert!(taken.listener.is_some() && taken.lock.is_some());
        let taken = not_whole("lock-status", |handoff| {
            close(handoff.status_fd);
            handoff.status_fd = handoff.lock_fd;
        });
        assert!(taken.listener.is_some() && taken.lock.is_some());
        let taken = not_whole("all-one", |handoff| {
            close(handoff.lock_fd);
            close(handoff.status_fd);
            (handoff.lock_fd, handoff.status_fd) = (handoff.clients_fd, handoff.clients_fd);
        });
        assert!(taken.listener.is_some() && taken.lock.is_none());
    }

    #[test]
    fn a_descriptor_of_another_kind_is_not_taken() {
        let clients = |name: &str, fd: RawFd| {
            let taken = not_whole(name, |handoff| {
                close(handoff.clients_fd);
                handoff.clients_fd = fd;
            });
            assert!(taken.listener.is_none() && taken.lock.is_some(), "{name}");
        };
        clients("datagram", std::net::UdpSocket::bind("127.0.0.1:0").unwrap().into_raw_fd());
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        clients("connected", TcpStream::connect(listener.local_addr().unwrap()).unwrap().into_raw_fd());
        // Never connected, as a listener is not either. Closed on exec as the
        // hand-off is read.
        // SAFETY: a new socket, or -1.
        let fd = unsafe { libc::socket(libc::AF_INET, libc::SOCK_STREAM, 0) };
        assert!(fd > 2);
        clients("no-listener", fd);
        for (name, file) in [("status-file", "a file"), ("status-folder", "")] {
            let path = std::env::temp_dir().join(format!("pill-watchdog-reexec-{name}-{}.txt", std::process::id()));
            let file = if file.is_empty() { fs::File::open(std::env::temp_dir()) } else { fs::write(&path, file).and_then(|()| fs::File::open(&path)) };
            let taken = not_whole(name, |handoff| {
                close(handoff.status_fd);
                handoff.status_fd = file.unwrap().into_raw_fd();
            });
            assert!(taken.listener.is_some() && taken.lock.is_some(), "{name}");
            let _ = fs::remove_file(&path);
        }
    }

    #[test]
    fn a_hub_that_ended_meanwhile_is_taken_over_as_ended_and_never_signalled() {
        let data = folder("ended");
        // Ends once its input does: it asked for an update.
        #[allow(clippy::zombie_processes)]
        let mut child = Command::new("sh").args(["-c", "read _; exit 76"]).stdin(Stdio::piped()).spawn().unwrap();
        let (handoff, address, mut write) = handed(&data, child.id() as libc::pid_t);
        write.write_all(b"{\"phase\":\"updating\"}\n").unwrap();
        drop(child.stdin.take());
        let mut options = Options::from_vars(data.clone(), address.to_string(), |_| None);
        options.install = data.join("bin");
        // Ended, and not reaped: a zombie answers signal 0.
        std::thread::sleep(Duration::from_millis(500));
        // SAFETY: signal 0 only asks.
        assert_eq!(unsafe { libc::kill(handoff.hub, 0) }, 0);

        let begun = begin_with(&options, Some(serde_json::to_string(&handoff).unwrap().into()));
        assert!(begun.own.taken.lock().unwrap().as_ref().is_some_and(|(hub, _)| hub.is_ended()));
        assert_eq!(begun.own.hub(), None, "no process id to signal");
        let watchdog = Watchdog::bind_with(options, begun).unwrap();
        assert_eq!(CHILD.load(Ordering::SeqCst), 0);
        assert!(watchdog.serving.load(Ordering::SeqCst), "the address is the watchdog's to answer");
        assert!(watchdog.own.took_over().is_some());
        // How it ended is what the run comes to, its last words heard.
        let ended = watchdog.run_once_for(false, &None, || false, |_| {});
        assert_eq!(ended, Ended::Exited { code: Some(EXIT_SWAP), signal: None, healthy: true, during_gateway: false });
        assert_eq!(CHILD.load(Ordering::SeqCst), 0);
        assert!(watchdog.last_exit.lock().unwrap().is_some_and(|(_, updating)| updating.is_some()));
        drop(watchdog);
        let _ = fs::remove_dir_all(&data);
    }

    #[test]
    fn a_hand_off_that_is_not_taken_is_let_go_whole() {
        type Change = Box<dyn Fn(String) -> String>;
        let cut = |text: String| text[..text.find("hub_version").unwrap()].to_owned();
        let other = |name: &'static str, value: Value| {
            move |text: String| {
                let mut handoff: Value = serde_json::from_str(&text).unwrap();
                handoff[name] = value;
                serde_json::to_string_pretty(&handoff).unwrap()
            }
        };
        let changes: [(&str, Change); 4] = [
            ("cut-short", Box::new(cut)),
            ("another-form", Box::new(move |text| other("form", json!(99))(text))),
            ("another-process", Box::new(move |text| other("pid", json!(1))(text))),
            ("another-type", Box::new(move |text| other("hub_version", json!(3))(text))),
        ];
        for (name, change) in changes {
            let data = folder(name);
            let child = left_running();
            let (handoff, address, _write) = handed(&data, child);
            let options = Options::from_vars(data.clone(), address.to_string(), |_| None);
            let begun = begin_with(&options, Some(change(serde_json::to_string(&handoff).unwrap()).into()));
            assert!(begun.lock.is_none() && begun.listener.is_none() && begun.own.hub().is_none() && begun.own.took_over().is_none(), "{name}");
            assert!(reap(child, libc::WNOHANG).is_err(), "{name}: stopped, and reaped");
            // Both are free again: a start as ever.
            drop(soon(name, || lock(&data)));
            drop(soon(name, || TcpListener::bind(address)));
            let _ = fs::remove_dir_all(&data);
        }
    }

    #[test]
    fn a_hand_off_let_go_leaves_a_process_that_is_not_ours_alone() {
        // SAFETY: getppid has no preconditions.
        let parent = unsafe { libc::getppid() };
        let started = Instant::now();
        for hub in [parent, 1, 0] {
            let_go(&format!("{{\"hub\":{hub},\"status_fd\":1}}"), Duration::from_secs(60));
        }
        assert!(started.elapsed() < Duration::from_secs(5), "nothing was waited for");
        // SAFETY: signal 0 only asks.
        assert_eq!(unsafe { libc::kill(parent, 0) }, 0);
    }

    #[test]
    fn a_number_is_read_from_what_is_left_of_a_hand_off() {
        let text = "{\"hub_version\":\"\\\"hub\\\":9\",\"clients_fd\": 12,\"lock_fd\" :13,\"status_fd\":-1,\"hub\":45";
        assert_eq!(number(text, "clients_fd"), Some(12));
        assert_eq!(number(text, "lock_fd"), Some(13));
        assert_eq!(number(text, "status_fd"), None);
        assert_eq!(number(text, "hub"), None, "it may be cut short");
        assert_eq!(number(&format!("{text},"), "hub"), Some(45));
        assert_eq!(number("{\"hub\":99999999999999}", "hub"), None);
        assert_eq!(number("", "hub"), None);
    }

    #[test]
    fn the_file_run_is_known_by_itself_not_by_the_path_a_new_one_is_at() {
        let dir = folder("running");
        let path = dir.join("pill-watchdog");
        let there = put(&path, "a new one", 0o644);
        let mut options = Options::from_vars(dir.clone(), String::new(), |_| None);
        options.install = dir.clone();
        let (_, running) = own_program(&options, Some(&path)).unwrap();
        assert_ne!(running, there);
        assert_eq!(Some(running), program_id(&std::env::current_exe().unwrap()));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn nothing_is_run_unless_all_it_needs_is_kept() {
        let (read, write) = std::io::pipe().unwrap();
        let (read_fd, write_fd) = (read.as_raw_fd(), write.as_raw_fd());
        let err = kept_across::<()>([read_fd, write_fd, -1], || unreachable!("run with one closed")).unwrap_err();
        assert_eq!(err.raw_os_error(), Some(libc::EBADF));
        assert_eq!([read_fd, write_fd].map(open), [libc::FD_CLOEXEC; 2], "closed on exec again");
        assert_eq!(kept_across([read_fd, write_fd, write_fd], || [read_fd, write_fd].map(open)).unwrap(), [0; 2]);
        assert_eq!([read_fd, write_fd].map(open), [libc::FD_CLOEXEC; 2]);
    }

    /// A watchdog whose hub runs, its program replaced by `text`.
    struct Replaced {
        dir: PathBuf,
        watchdog: Watchdog,
        path: PathBuf,
        id: Value,
        hub: Hub,
        reader: Option<StatusReader>,
        write: std::io::PipeWriter,
    }

    impl Replaced {
        fn new(name: &str, text: &str, mode: u32) -> Replaced {
            let dir = folder(name);
            let path = dir.join("pill-watchdog");
            let running = put(&path, "the one it runs", 0o644);
            let mut options = Options::from_vars(dir.join("data"), "127.0.0.1:0".into(), |_| None);
            options.install = dir.clone();
            let begun = Begun { own: Own::new(Some((path.clone(), running)), None, u32::MAX), lock: None, listener: None };
            let watchdog = Watchdog::bind_with(options, begun).unwrap();
            watchdog.said.lock().unwrap().hear(&json!({ "phase": "healthy" }), Instant::now());
            let (read, write) = std::io::pipe().unwrap();
            let pipe = StatusPipe::new(fs::File::from(OwnedFd::from(read)), std::io::pipe().unwrap());
            let reader = Some(StatusReader::start(pipe, watchdog.said.clone()));
            let id = put(&path, text, mode);
            Replaced { dir, watchdog, path, id, hub: Hub::TakenOver { pid: left_running(), ended: None }, reader, write }
        }

        /// Runs the new one, which fails: this one goes on as before.
        fn fails(&mut self) -> Refusal {
            let refusal = self.watchdog.take_up(&self.path, &self.id, &mut self.hub, &mut self.reader, &None).unwrap();
            for fd in [self.watchdog.listener.as_raw_fd(), self.watchdog._lock.as_raw_fd()] {
                assert_eq!(open(fd), libc::FD_CLOEXEC, "closed on exec again");
            }
            let heard = || self.watchdog.said.lock().unwrap().lines;
            let before = heard();
            self.write.write_all(b"{\"phase\":\"healthy\",\"kind\":\"beat\"}\n").unwrap();
            soon("the hub is heard on", || if heard() > before { Ok(()) } else { Err(std::io::ErrorKind::WouldBlock.into()) });
            assert!(self.hub.try_wait().unwrap().is_none(), "the hub runs on");
            refusal
        }

        fn end(mut self) {
            stop(&mut self.hub, Duration::from_secs(5));
            self.reader.take().unwrap().finish();
            drop(self.watchdog);
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn a_program_that_cannot_be_run_leaves_this_one_as_it_was_and_is_not_tried_again() {
        let mut replaced = Replaced::new("no-exec", "not to be run", 0o644);
        let refusal = replaced.fails();
        assert!(!refusal.passes && refusal.why.starts_with("it could not be run: "), "{refusal:?}");
        assert!(replaced.watchdog.own.replaced().is_none(), "not tried again");
        let next = replaced.watchdog.not_taken_up(replaced.id.clone(), refusal);
        assert!(matches!(next, Successor::Look { refused: Some(id), .. } if id == replaced.id));
        replaced.end();
    }

    /// One step of the look for a new program, the hub healthy for long enough
    /// and started from `hub_file`.
    fn step(replaced: &mut Replaced, at: &mut Successor, hub_file: &Option<Value>) {
        let mut said = replaced.watchdog.said.lock().unwrap().clone();
        said.healthy_since = Instant::now().checked_sub(SETTLE);
        assert!(said.healthy_since.is_some());
        replaced.watchdog.succeed(at, &said, &mut replaced.hub, &mut replaced.reader, hub_file);
    }

    /// `install.sh` puts a release's `pill-hub` in place, then its
    /// `pill-watchdog`, and asks for the reload later: a look in between must
    /// not have the new watchdog judge the hub it came with.
    #[test]
    fn a_new_program_is_not_asked_while_another_hub_than_the_one_that_runs_is_in_place() {
        let mut replaced = Replaced::new("hub-first", "#!/bin/sh\necho '{\"ok\":true,\"handoff\":1}'\n", 0o755);
        let hub = replaced.dir.join(hub_file_name());
        let running = Some(put(&hub, "the hub that runs", 0o644));
        let next = Some(put(&hub, "the release's hub", 0o644));
        assert!(replaced.watchdog.own.replaced().is_some(), "the new watchdog is there");
        for (started_from, why) in [(&running, "the release's hub is not started yet"), (&None, "not known which hub runs")] {
            let mut at = Successor::look(Duration::ZERO);
            step(&mut replaced, &mut at, started_from);
            assert!(matches!(&at, Successor::Look { wait, refused: None, .. } if *wait == replaced.watchdog.options.recheck), "{why}");
            assert_eq!(*replaced.watchdog.own.waits.lock().unwrap(), Some(replaced.id.clone()), "said to wait: {why}");
        }
        let another = put(&replaced.path, "#!/bin/sh\necho '{\"ok\":true,\"handoff\":1}' # another\n", 0o755);
        step(&mut replaced, &mut Successor::look(Duration::ZERO), &running);
        assert_eq!(*replaced.watchdog.own.waits.lock().unwrap(), Some(another.clone()), "another file is said too");
        replaced.id = another;
        // The reload's hub runs, and is through.
        let at = soon("the new watchdog is asked", || {
            let mut at = Successor::look(Duration::ZERO);
            step(&mut replaced, &mut at, &next);
            if matches!(at, Successor::Check { .. }) { Ok(at) } else { Err(std::io::ErrorKind::WouldBlock.into()) }
        });
        assert!(matches!(&at, Successor::Check { id, .. } if *id == replaced.id));
        drop(at);
        replaced.end();
    }

    #[test]
    fn a_new_program_that_was_asked_is_not_run_once_another_hub_is_in_place() {
        // One that cannot be run: were it tried, it would be refused.
        let mut replaced = Replaced::new("hub-since", "not to be run", 0o644);
        let hub = replaced.dir.join(hub_file_name());
        let running = Some(put(&hub, "the hub that runs", 0o644));
        put(&hub, "the release's hub", 0o644);
        let mut at = Successor::Ready { id: replaced.id.clone() };
        // Not looked at while another test's old backups are deleted.
        soon("looked at", || {
            step(&mut replaced, &mut at, &running);
            if matches!(at, Successor::Ready { .. }) { Err(std::io::ErrorKind::WouldBlock.into()) } else { Ok(()) }
        });
        assert!(matches!(&at, Successor::Look { wait: Duration::ZERO, refused: None, .. }), "looked for again, not tried");
        assert!(replaced.watchdog.own.replaced().is_some());
        replaced.end();
    }

    /// Linux alone refuses to run a file open for writing.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_program_still_open_for_writing_is_tried_again() {
        // Were it run after all, this names nothing that could be.
        let mut replaced = Replaced::new("busy", "#!/nonexistent/pill-watchdog-test\n", 0o755);
        let writing = fs::OpenOptions::new().append(true).open(&replaced.path).unwrap();
        let refusal = replaced.fails();
        assert!(refusal.passes, "{refusal:?}");
        assert!(replaced.watchdog.own.replaced().is_some_and(|(_, id)| id == replaced.id), "tried again");
        let next = replaced.watchdog.not_taken_up(replaced.id.clone(), refusal);
        assert!(matches!(next, Successor::Look { refused: None, .. }));
        drop(writing);
        replaced.end();
    }
}
