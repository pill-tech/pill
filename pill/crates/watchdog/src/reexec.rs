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
//! **What first.** The file on disk is another than the one this process
//! runs (by size, inode and time), and says on `--self-check`, with this
//! process's own arguments and within [`Options::self_check`], that it reads
//! them and takes a hand-off of this form ([`HANDOFF`]). One that fails, says
//! nothing in time, or is too old to know the option is said and never run:
//! this process runs on, and asks again once another hub start is through.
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
//! run again by what comes of it, whatever file that finds it runs; and a
//! process that took a hub over looks for another program only once a hub it
//! started itself is through.
//!
//! **When the new program cannot take over** (a descriptor is not what it
//! was said to be), it stops the hub it cannot hear, keeps what it was
//! handed that is sound (the address stays held), and starts as it ever
//! does.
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
    /// The file this process last ran, or tried to, in place of another.
    tried: Mutex<Option<Value>>,
    execs: u32,
    /// The version of the hub running, as [`Watchdog::run`] knows it.
    hub_version: Mutex<String>,
    /// The hub to take over, until the run does.
    taken: Mutex<Option<(Hub, StatusPipe)>>,
    took_over: Option<TookOver>,
}

/// What a start begins with: what the program before handed on, where one
/// did ([`HANDOFF_ENV`]).
pub(crate) fn begin(options: &Options) -> (Own, Option<fs::File>, Option<TcpListener>) {
    let handoff = std::env::var_os(HANDOFF_ENV).and_then(|raw| {
        // Nothing it starts is handed it on.
        std::env::remove_var(HANDOFF_ENV);
        let handoff: Option<Handoff> = raw.to_str().and_then(|raw| serde_json::from_str(raw).ok());
        handoff.filter(|handoff| handoff.form == HANDOFF && handoff.pid == std::process::id())
    });
    let Some(handoff) = handoff else {
        return (Own::new(own_program(options, None), None, 0), None, None);
    };
    let program = own_program(options, Some(Path::new(&handoff.path)));
    let taken = take_over(&handoff, options);
    let mut own = Own::new(program, Some(handoff.program), handoff.execs);
    if let Some(hub) = taken.hub {
        own.taken = Mutex::new(Some(hub));
        own.took_over = Some((handoff.hub_version, handoff.hub_file));
    }
    (own, taken.lock, taken.listener)
}

/// Where the next program is put, and the file this process runs: only where
/// it runs from the folder it swaps, and no app started it.
fn own_program(options: &Options, path: Option<&Path>) -> Option<(PathBuf, Value)> {
    if options.parent.is_some() {
        return None;
    }
    let path = match path {
        Some(path) => path.to_path_buf(),
        // Read as it starts: once a release moved the file aside, the system
        // names where it was moved to.
        None => std::env::current_exe().ok()?.canonicalize().ok()?,
    };
    if path.file_name()? != "pill-watchdog" || path.parent()?.canonicalize().ok()? != options.install.canonicalize().ok()? {
        return None;
    }
    // The file run, even where another is at its path by now.
    let running = if cfg!(target_os = "linux") { program_id(Path::new("/proc/self/exe")) } else { None };
    let running = running.or_else(|| program_id(&path))?;
    Some((path, running))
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
    let [clients, lock, status] = [handoff.clients_fd, handoff.lock_fd, handoff.status_fd].map(inherited);
    let listener = clients.map(TcpListener::from).filter(|listener| listener.local_addr().is_ok() && listener.set_nonblocking(true).is_ok());
    // The lock of this hub's folder, and held: locking what is locked by the
    // same open file changes nothing.
    let lock = lock.map(fs::File::from).filter(|file| {
        let there = info_of_path(&options.data.join("watchdog.lock"), false);
        matches!((info_of_file(file), there), (Ok(held), Ok(there)) if same_file(&held, &there)) && file.try_lock().is_ok()
    });
    let mut hub = Hub::TakenOver { pid: handoff.hub, ended: None };
    // An error says it is no child of ours: never signalled.
    let ours = handoff.hub > 1 && hub.try_wait().is_ok();
    let pipe = status.map(fs::File::from).and_then(|read| std::io::pipe().ok().map(|wake| StatusPipe::new(read, wake)));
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

/// A descriptor kept across the exec, closed on the next. None when it is
/// not open, or is one of the standard ones.
fn inherited(fd: RawFd) -> Option<OwnedFd> {
    // SAFETY: fcntl on any number only says whether it is open. One that is
    // was kept open for this process alone, and nothing else here owns it.
    unsafe {
        if fd <= libc::STDERR_FILENO || libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) != 0 {
            return None;
        }
        Some(OwnedFd::from_raw_fd(fd))
    }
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
    fn start(program: &Path, within: Duration) -> Result<SelfCheck, String> {
        let child = Command::new(program)
            .arg("--self-check")
            .args(std::env::args_os().skip(1))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|err| format!("its self-check did not start: {err}"))?;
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

/// How far the watchdog is with a new program of its own, in one run of the
/// hub, from when the hub is through.
pub(crate) enum Successor {
    /// To be looked for.
    Look,
    /// The file `id` is asked whether it can take over.
    Check { id: Value, check: SelfCheck },
    /// It can: run as soon as nothing is under way.
    Ready { id: Value },
    /// Nothing more in this run of the hub.
    Done,
}

impl Own {
    fn new(program: Option<(PathBuf, Value)>, tried: Option<Value>, execs: u32) -> Own {
        Own { program, tried: Mutex::new(tried), execs, hub_version: Mutex::default(), taken: Mutex::new(None), took_over: None }
    }

    /// The file this process runs and how many it ran before, for
    /// `watchdog.json`.
    pub(crate) fn said(&self) -> (Option<&Value>, u32) {
        (self.program.as_ref().map(|(_, running)| running), self.execs)
    }

    /// The process id of the hub to take over.
    pub(crate) fn hub(&self) -> Option<u32> {
        self.taken.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref().map(|(hub, _)| hub.id())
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
}

impl Watchdog {
    /// One look, while the hub is through and nothing is asked of it: takes
    /// up a new `pill-watchdog` a step at a time, and never waits. Does not
    /// come back where the new program runs.
    pub(crate) fn succeed(&self, at: &mut Successor, said: &Said, hub: &mut Hub, reader: &mut Option<StatusReader>, hub_file: &Option<Value>) {
        match at {
            Successor::Done => {}
            Successor::Look => {
                if said.healthy_since.is_none_or(|since| since.elapsed() < SETTLE) {
                    return;
                }
                *at = match self.own.replaced() {
                    None => Successor::Done,
                    Some((path, id)) => match SelfCheck::start(path, self.options.self_check) {
                        Ok(check) => Successor::Check { id, check },
                        Err(why) => not_taken_up(&why),
                    },
                };
            }
            Successor::Check { id, check } => {
                *at = match check.poll() {
                    None => return,
                    Some(Ok(())) => Successor::Ready { id: id.take() },
                    Some(Err(why)) => not_taken_up(&why),
                };
            }
            Successor::Ready { id } => {
                // Old backups being deleted are not left half gone, nor a
                // swap half made.
                if prunes_running() || said.phase != "healthy" || self.pending_path().exists() || self.intent_path().exists() {
                    return;
                }
                // Only the file that was asked.
                let Some((path, _)) = self.own.replaced().filter(|(_, now)| now == id) else {
                    *at = Successor::Look;
                    return;
                };
                if let Some(why) = self.take_up(path, id, hub, reader, hub_file) {
                    *at = not_taken_up(&why);
                }
            }
        }
    }

    /// Runs `path` in this process's place. Comes back with why not, or with
    /// None when it is not the moment (a signal came, or the hub is ending).
    fn take_up(&self, path: &Path, id: &Value, hub: &mut Hub, reader: &mut Option<StatusReader>, hub_file: &Option<Value>) -> Option<String> {
        // The new program notes the files its output goes to as it finds
        // them: not one the hub has moved aside.
        self.follow_stdio();
        // For listening to the hub again where it is not run.
        let wake = match std::io::pipe() {
            Ok(wake) => wake,
            Err(err) => return Some(err.to_string()),
        };
        let _quiet = Quiet::hold();
        if stopping() || RELOAD.load(Ordering::SeqCst) {
            return None;
        }
        // What the hub has said is heard, none of it left in a buffer.
        let pipe = reader.take()?.pause();
        let well = self.said.lock().unwrap_or_else(std::sync::PoisonError::into_inner).phase == "healthy" && matches!(hub.try_wait(), Ok(None));
        let why = well.then(|| match self.exec(path, id, hub, &pipe, hub_file) {
            Err(why) => why,
        });
        *reader = Some(StatusReader::start(StatusPipe::new(pipe, wake), self.said.clone()));
        why
    }

    fn exec(&self, path: &Path, id: &Value, hub: &Hub, status: &fs::File, hub_file: &Option<Value>) -> Result<Infallible, String> {
        *self.own.tried.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(id.clone());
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
            path: path.to_str().ok_or("its path is not UTF-8")?.to_owned(),
            execs: self.own.execs + 1,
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
        // SAFETY: fcntl on descriptors open here; execve on strings that end
        // in NUL and lists that end in null, all alive for the call.
        let err = unsafe {
            for fd in kept {
                libc::fcntl(fd, libc::F_SETFD, 0);
            }
            libc::execve(program.as_ptr(), argv.as_ptr(), envp.as_ptr());
            let err = std::io::Error::last_os_error();
            for fd in kept {
                libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC);
            }
            err
        };
        Err(format!("it could not be run: {err}"))
    }
}

fn c_string(of: OsString) -> Result<CString, String> {
    CString::new(of.into_vec()).map_err(|err| format!("{}: {err}", String::from_utf8_lossy(OsString::from_vec(err.clone().into_vec()).as_bytes())))
}

fn not_taken_up(why: &str) -> Successor {
    eprintln!("pill-watchdog: the new pill-watchdog in place is not taken up: {why}; this one runs on");
    Successor::Done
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
        assert!(own_program(&options, Some(&path)).is_some());
        options.parent = Some(77);
        assert!(own_program(&options, Some(&path)).is_none(), "the app's");
        options.parent = None;
        options.install = std::env::temp_dir();
        assert!(own_program(&options, Some(&path)).is_none(), "another folder's");
        let _ = fs::remove_dir_all(&dir);
    }
}
