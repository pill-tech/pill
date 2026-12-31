//! Thread runs and jobs out of the node's own systemd unit (Linux).
//!
//! A node systemd runs as a service shares one cgroup with everything it
//! starts, and the unit's stop (`systemctl restart`, `systemctl stop`, the
//! restart after a crash) ends that whole cgroup (`KillMode=control-group`,
//! systemd's default, or `mixed`, the installer's). A server a thread's agent
//! left running on purpose (`nohup`, `setsid`, a dev server; it carries the
//! thread's mark, [`crate::process::THREAD`]), or a job's
//! ([`crate::process::JOB`]), ended with it, where on macOS (agents started
//! by launchd workers, [`crate::coalition`]) and across an update's `exec`
//! in place it keeps running. So where the node runs in a service's cgroup
//! and `systemd-run --scope` works there, a thread's agent is started
//! through the engine's spawn hook (`zeron_harness::process`) by
//! `systemd-run --scope`, in a transient scope of its own under the same
//! manager (the user's for a user unit, the system's for a root one; for a
//! system unit run as another user, `User=pill`, that user's own, under
//! `user@<uid>.service`, where that user lingers, and none where they do
//! not): what it leaves running stays in that scope, never in the node's
//! unit.
//!
//! - `systemd-run --scope` registers itself in the scope and `exec`s the
//!   agent in place: the same pid, process group, pipes and environment,
//!   and still this node's child, which reaps it.
//! - The agent still ends with the node (`PR_SET_PDEATHSIG`, as every
//!   agent the engine starts on Linux), so every spawn the hook takes is
//!   made on a thread of its own that lives as long as the process (never
//!   ended with the hook, which would signal every child it started). What
//!   the agent leaves behind is stopped by the next start's sweep
//!   ([`crate::process::stop_orphans`]) unless the thread left it running on
//!   purpose, as on macOS.
//! - Of what the hook takes, only a thread's run is scoped (its environment
//!   carries [`crate::process::THREAD`]); every other spawn (a system job's
//!   run, a probe) is started directly, with the same death signal.
//! - A job (`crate::jobs`) is no spawn of the engine's: it asks for its
//!   scope itself ([`start_job`]), one for each job, by the same
//!   `systemd-run`, and turned direct with the threads' runs. It has no death
//!   signal: what a crash leaves of one is stopped by the next start's sweep,
//!   by the jobs' ledger, wherever its cgroup is. The ledger is all there is
//!   for that: a job it does not name (the node crashed before it was
//!   written, or the shell's start time could not be read) runs on, where the
//!   unit's stop would have ended it in the node's own cgroup. A stop ends
//!   what is the job's own, never the scope: what the job detached runs on in
//!   it, and systemd unloads the scope once it is empty (one whose job was
//!   stopped while the scope was still being made may stay listed, empty,
//!   until systemd next reloads).
//! - On a host's shutdown systemd stops every unit, the scopes too, and would
//!   signal the node and its jobs at once: a job could end by that signal
//!   before the node knows it is stopping, and be told of as ended by itself.
//!   So a scope is ordered before the node's own unit ([`Scope::before`]),
//!   which stops first then. Only where one manager runs both: a system unit
//!   run as another user has its scopes under that user's manager, which the
//!   system's orders nothing in, so there a job may still end first.
//! - The unit's own limits (`MemoryMax=`, `CPUQuota=`, `TasksMax=`) are its
//!   cgroup's, and hold nothing that runs in a scope.
//! - Fails open: no service cgroup, no `systemd-run` (at [`SYSTEMD_RUN`],
//!   never found on the `PATH`), no bus to its manager, or a first scope
//!   that does not start, and no hook is installed. A scoped run that ends
//!   as one whose scope never started may (at once, or only once
//!   `systemd-run` gave up on a manager that does not answer, some 90 s on)
//!   has the scope checked again, one check at a time; one that no longer
//!   starts turns every later run direct, as does a `systemd-run` gone
//!   since (a run that does not start for its own reasons, a folder gone
//!   or the system out of processes or files, leaves the scope as it was).
//!   The run itself is never started a second time: it may have run.
//! - A known limit of that: a job that was stopped has nothing checked, as
//!   how it ended says nothing of its scope. So where the manager does not
//!   answer and every job is stopped before `systemd-run` gives up (some
//!   90 s), none has the scope checked: scopes stay on, and each new job
//!   waits for the manager too, until one is left to fail by itself (or a
//!   thread's run fails).
//! - Off with `PILL_THREAD_SCOPES=0` ([`OFF_VAR`]); off for a throwaway node
//!   (its folder or binary in a temp folder: a test, bench or E2E run under
//!   a CI runner's service) unless `PILL_THREAD_SCOPES` is `1`, `true` or
//!   `on` ([`skip_for_temp_run`]).

#![cfg_attr(not(target_os = "linux"), allow(dead_code))]

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

/// `systemd-run` is looked for here alone, never on the `PATH`.
pub(crate) const SYSTEMD_RUN: &[&str] = &["/usr/bin/systemd-run", "/bin/systemd-run"];

/// `0` keeps every thread's run, and every job, in the node's own unit.
pub const OFF_VAR: &str = "PILL_THREAD_SCOPES";

/// The systemd manager that runs a unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Manager {
    /// The user's own (`systemctl --user`), under `user@<uid>.service`.
    User,
    /// The system's (`systemctl`).
    System,
}

/// The service whose cgroup `cgroup` (this process's `/proc/self/cgroup`)
/// puts it in, and the manager that runs it: none when it is in no service at all
/// (a login session's scope, a container, no systemd). The unified
/// hierarchy's line (`0::`) is read first, then the systemd one of a
/// legacy layout (`name=systemd`). The service is the innermost part named
/// `*.service` that is not a user's manager (`user@<uid>.service`), so a
/// cgroup the unit delegated below itself still counts; the user's manager
/// above it makes it a user unit. (systemd puts a `_` before a unit's name
/// in its cgroup's where that would read as one of the kernel's own files.)
pub fn service_of(cgroup: &str) -> Option<(Manager, String)> {
    let unified = cgroup.lines().find_map(|line| line.strip_prefix("0::")).map(str::trim).filter(|path| !path.is_empty() && *path != "/");
    let legacy = || {
        cgroup.lines().find_map(|line| {
            let mut fields = line.splitn(3, ':');
            let (_, controllers, path) = (fields.next()?, fields.next()?, fields.next()?);
            controllers.split(',').any(|controller| controller == "name=systemd").then(|| path.trim())
        })
    };
    let path = unified.or_else(legacy)?;
    let parts: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    let user_manager = |part: &str| part.starts_with("user@") && part.ends_with(".service");
    let service = parts.iter().rposition(|part| part.ends_with(".service") && !user_manager(part))?;
    let manager = if parts[..service].iter().any(|part| user_manager(part)) { Manager::User } else { Manager::System };
    let name = parts[service];
    Some((manager, name.strip_prefix('_').unwrap_or(name).to_owned()))
}

/// `systemd-run` and how it reaches its manager.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scope {
    pub(crate) run: PathBuf,
    pub(crate) manager: Manager,
    /// Variables `systemd-run --user` finds the user's bus by, given to a
    /// run whose own environment lacks them.
    pub(crate) bus: Vec<(String, String)>,
    /// Whether this `systemd-run` can be told to leave a `$` in the
    /// program's words alone ([`LITERAL`]).
    pub(crate) literal: bool,
    /// The node's own unit, where `manager` runs that too: a scope is
    /// ordered before it, so a host's shutdown stops the node first.
    pub(crate) before: Option<String>,
}

/// Has `systemd-run` (254 and later) pass the program's words on as they
/// are. Unsaid it does so too for a scope, but says it will one day replace
/// `$NAME` in them itself: a job's command is full of those.
const LITERAL: &str = "--expand-environment=no";

/// Whom a scope is for, as its description names them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum For<'a> {
    Thread(&'a str),
    Job(&'a str),
}

impl Scope {
    /// `systemd-run` for a node in `service`, a unit of `unit`'s, where it
    /// can reach a manager: root for
    /// [`Manager::System`]; the user's manager ([`user_bus`]) for
    /// [`Manager::User`], and for a system unit run as a lingering user
    /// (anyone else would be asked to authenticate by the system's); none
    /// for a system unit run as a user who does not linger, see
    /// [`manager_for`].
    #[cfg(target_os = "linux")]
    pub fn find(unit: Manager, service: &str) -> Option<Scope> {
        let run = SYSTEMD_RUN.iter().map(PathBuf::from).find(|path| crate::setup::runnable(path))?;
        // SAFETY: geteuid only reads this process's id.
        let uid = unsafe { libc::geteuid() };
        let root = uid == 0;
        // Looked up only where it decides: a system unit run as a user.
        let lingering = unit == Manager::System && !root && user_lingers(uid);
        let manager = manager_for(unit, root, lingering)?;
        let bus = match manager {
            Manager::System => Vec::new(),
            Manager::User => {
                let runtime = std::env::var("XDG_RUNTIME_DIR").ok().filter(|dir| !dir.is_empty()).unwrap_or_else(|| format!("/run/user/{uid}"));
                user_bus(runtime, std::env::var("DBUS_SESSION_BUS_ADDRESS").ok())?
            }
        };
        let literal = linux::takes(&run, LITERAL);
        Some(Scope { run, manager, bus, literal, before: before_for(unit, service, manager) })
    }

    /// `systemd-run`'s own words before the program: a scope of its own
    /// (run in place), under the node's manager, unloaded once it is empty,
    /// stopped after the node's own unit where both are, named for the thread
    /// or job it is for, if any.
    pub fn words(&self, whose: Option<For<'_>>) -> Vec<String> {
        let mut words = Vec::new();
        if self.manager == Manager::User {
            words.push("--user".to_owned());
        }
        words.extend(["--scope", "--quiet", "--collect"].map(str::to_owned));
        if self.literal {
            words.push(LITERAL.to_owned());
        }
        if let Some(unit) = &self.before {
            // `systemd-run` reads the value as quoted words, a `\` in a
            // unit's name (`a\x2db.service`) as an escape.
            words.push(format!("--property=Before={}", unit.replace('\\', r"\\")));
        }
        let whose = whose.map(|whose| match whose {
            For::Thread(thread) => ("thread", description_of(thread)),
            For::Job(job) => ("job", description_of(job)),
        });
        if let Some((kind, id)) = whose.filter(|(_, id)| !id.is_empty()) {
            words.push(format!("--description=Pill {kind} {id}"));
        }
        words.push("--".to_owned());
        words
    }
}

/// An id as a scope's description shows it: its letters, digits, `-` and
/// `_` alone, at most 64 of them.
fn description_of(id: &str) -> String {
    id.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').take(64).collect()
}

/// The manager a scope is asked of, for a node in a unit of `unit`'s:
/// the system's for root alone (anyone else would be asked to
/// authenticate), else the user's own. A system unit run as another user
/// (`User=pill`) gets a scope under `user@<uid>.service`, out of the
/// system unit's cgroup all the same, but only where that user lingers:
/// else their manager lives only while they are logged in, and logind
/// ends it, and every agent in its scopes, soon after they log out. None
/// then: the node's own unit is the safer place.
pub fn manager_for(unit: Manager, root: bool, lingering: bool) -> Option<Manager> {
    match (unit, root, lingering) {
        (Manager::System, true, _) => Some(Manager::System),
        (Manager::System, false, true) => Some(Manager::User),
        (Manager::System, false, false) => None,
        (Manager::User, _, _) => Some(Manager::User),
    }
}

/// The unit a scope under `manager` is ordered before, for a node in
/// `service`, a unit of `unit`'s: that one, where one manager runs both. None
/// elsewhere: a manager orders its own units alone.
fn before_for(unit: Manager, service: &str, manager: Manager) -> Option<String> {
    (unit == manager).then(|| service.to_owned())
}

/// Where logind marks a user who lingers (`loginctl enable-linger`).
pub const LINGER_DIR: &str = "/var/lib/systemd/linger";

/// Whether `user` lingers, by its mark in `linger_dir`: a file named for
/// the user. A name empty, `.`, `..` or with a `/` never does.
pub fn linger_file(linger_dir: &Path, user: &str) -> bool {
    !user.is_empty() && user != "." && user != ".." && !user.contains('/') && linger_dir.join(user).is_file()
}

/// Whether the user `uid` lingers: false on any doubt.
#[cfg(target_os = "linux")]
fn user_lingers(uid: libc::uid_t) -> bool {
    user_name(uid).is_some_and(|user| linger_file(Path::new(LINGER_DIR), &user))
}

/// The name of the user `uid` (`getpwuid_r`): none when it has none or
/// cannot be read.
#[cfg(target_os = "linux")]
fn user_name(uid: libc::uid_t) -> Option<String> {
    let mut size = 1024usize;
    while size <= 1 << 20 {
        let mut buffer = vec![0 as libc::c_char; size];
        // SAFETY: an all-zero passwd is valid (null pointers, zero ids); it
        // is read only once getpwuid_r filled it.
        let mut entry: libc::passwd = unsafe { std::mem::zeroed() };
        let mut found: *mut libc::passwd = std::ptr::null_mut();
        // SAFETY: every pointer is to a live local, the buffer's length its own.
        let code = unsafe { libc::getpwuid_r(uid, &mut entry, buffer.as_mut_ptr(), buffer.len(), &mut found) };
        if code == libc::ERANGE {
            size *= 2;
            continue;
        }
        if code != 0 || found.is_null() || entry.pw_name.is_null() {
            return None;
        }
        // SAFETY: pw_name points into `buffer`, a NUL-ended string, alive here.
        return unsafe { std::ffi::CStr::from_ptr(entry.pw_name) }.to_str().ok().map(str::to_owned);
    }
    None
}

/// What `systemd-run --user` finds the user's manager by, given its
/// runtime folder (`$XDG_RUNTIME_DIR`, else `/run/user/<uid>`) and
/// `DBUS_SESSION_BUS_ADDRESS`: none when it has neither that address, the
/// user's D-Bus (`bus`), nor the manager's own socket (`systemd/private`,
/// all a headless host lingering without a user D-Bus has).
pub fn user_bus(runtime: String, address: Option<String>) -> Option<Vec<(String, String)>> {
    let address = address.filter(|address| !address.is_empty());
    let dir = Path::new(&runtime);
    if address.is_none() && !dir.join("bus").exists() && !dir.join("systemd/private").exists() {
        return None;
    }
    Some(std::iter::once(("XDG_RUNTIME_DIR".to_owned(), runtime)).chain(address.map(|address| ("DBUS_SESSION_BUS_ADDRESS".to_owned(), address))).collect())
}

/// Whether a throwaway node (its folder, `data_in_temp`, or its binary,
/// `exe_in_temp`, in a temp folder: a test, bench or E2E run, maybe under a
/// CI runner's service) starts no scopes, each a transient unit on the
/// host's manager. `asked`: [`OFF_VAR`]'s value; only `1`, `true` or `on`
/// asks for scopes anyway.
pub fn skip_for_temp_run(asked: Option<&str>, data_in_temp: bool, exe_in_temp: bool) -> bool {
    let asked = asked.is_some_and(|value| matches!(value.trim().to_ascii_lowercase().as_str(), "1" | "true" | "on"));
    !asked && (data_in_temp || exe_in_temp)
}

/// Whether a variable of `value` is as good as not set: an empty one is, as
/// [`Scope::find`] reads them.
fn unset(value: Option<&OsStr>) -> bool {
    value.is_none_or(OsStr::is_empty)
}

/// The thread a run is for: its environment's [`crate::process::THREAD`].
fn thread_of(env: &[(OsString, OsString)]) -> Option<&str> {
    env.iter().find(|(key, _)| key == crate::process::THREAD).and_then(|(_, value)| value.to_str()).filter(|thread| !thread.trim().is_empty())
}

/// Whether `program` is one a run can start, as `exec` looks for it: a
/// path (with a `/`) as it is, from `cwd` when relative; a bare name on the
/// run's own `PATH`. One that is not is started directly, so its start
/// fails as it would have, never as a scope's exit.
fn startable(program: &OsStr, cwd: Option<&Path>, env: &[(OsString, OsString)]) -> bool {
    let path = Path::new(program);
    if program.as_encoded_bytes().contains(&b'/') {
        let path = match cwd {
            Some(cwd) if path.is_relative() => cwd.join(path),
            _ => path.to_path_buf(),
        };
        return crate::setup::runnable(&path);
    }
    if program.is_empty() {
        return false;
    }
    let Some((_, search)) = env.iter().find(|(key, _)| key == "PATH") else { return false };
    std::env::split_paths(search).any(|dir| dir.is_absolute() && crate::setup::runnable(&dir.join(path)))
}

/// Starts a job's shell by `start`: in the scope given it, where one starts
/// on this machine, else (none given) directly. A scope whose `systemd-run`
/// does not start is no reason for a job not to run: it is started directly
/// then. The scope it runs in is given back with it. One whose own
/// environment, `given`, has what `systemd-run` finds its manager by is
/// started directly too: it would look for it where the job was told to.
pub fn start_job<T>(given: &[(String, String)], start: impl Fn(Option<&JobScope>) -> std::io::Result<T>) -> (std::io::Result<T>, Option<JobScope>) {
    let misleads = given.iter().any(|(name, _)| name == "XDG_RUNTIME_DIR" || name.starts_with("DBUS_") || name.starts_with("SYSTEMD_"));
    let Some(scope) = for_jobs().filter(|_| !misleads) else { return (start(None), None) };
    match start(Some(&scope)) {
        Ok(child) => (Ok(child), Some(scope)),
        Err(error) => {
            let direct = start(None);
            scope.did_not_start(&error, direct.is_ok());
            (direct, None)
        }
    }
}

#[cfg(target_os = "linux")]
pub use linux::{JobScope, ScopesHandle, start};
#[cfg(target_os = "linux")]
pub(crate) use linux::for_jobs;
#[cfg(all(test, target_os = "linux"))]
pub(crate) use linux::set_test_jobs;

/// Off Linux, no job has a scope.
#[cfg(not(target_os = "linux"))]
#[derive(Debug)]
pub enum JobScope {}

#[cfg(not(target_os = "linux"))]
fn for_jobs() -> Option<JobScope> {
    None
}

#[cfg(not(target_os = "linux"))]
impl JobScope {
    pub fn command(&self, _job: &str, _program: &str) -> tokio::process::Command {
        match *self {}
    }
    fn did_not_start(&self, _error: &std::io::Error, _direct: bool) {
        match *self {}
    }
    pub fn ended(&self, _code: Option<i32>, _ran: std::time::Duration, _said: &str) {
        match *self {}
    }
}

#[cfg(not(target_os = "linux"))]
/// No scopes off Linux: nothing to stop.
#[derive(Debug, Default)]
pub struct ScopesHandle;

#[cfg(not(target_os = "linux"))]
impl ScopesHandle {
    /// A handle with no hook installed.
    pub fn inactive() -> Self {
        ScopesHandle
    }
    pub fn is_active(&self) -> bool {
        false
    }
    pub fn shutdown(self) {}
}

/// Off Linux, every run stays as it is started.
#[cfg(not(target_os = "linux"))]
pub fn start(_data_dir: &Path, _sandbox: bool) -> ScopesHandle {
    ScopesHandle
}

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use std::io::Write;
    use std::os::fd::OwnedFd;
    use std::os::unix::net::UnixStream;
    use std::os::unix::process::{CommandExt, ExitStatusExt};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex, RwLock, mpsc};
    use std::time::{Duration, Instant};
    use zeron_harness::process::{HookStdio, PooledSpawn, SpawnHook, SpawnHookOutcome, SpawnHookRequest};

    /// How long a scope's check may take.
    const CHECK_WAIT: Duration = Duration::from_secs(10);
    /// A scoped run that ends not well within this has the scope checked
    /// again. (One that ends later may, too: [`JobScope::ended`].)
    const EARLY: Duration = Duration::from_secs(5);
    /// How long a check that found a scope to start stands for the runs that
    /// end not well after it: many a job does, for its own reasons (`grep`,
    /// `test`, `diff`).
    const STANDS: Duration = Duration::from_secs(30);
    /// A program that does nothing, run in a scope to check one starts.
    const TRUE: &[&str] = &["/usr/bin/true", "/bin/true"];

    /// A scope, and whether one still starts: shared by the threads' runs and
    /// the jobs, so both turn direct at once.
    #[derive(Debug)]
    pub(super) struct Shared {
        scope: Scope,
        /// False once a scope stops starting: every run direct from then.
        healthy: AtomicBool,
        /// Whether a [`Check`] is at it.
        checking: AtomicBool,
        /// When a check last found a scope to start.
        checked: Mutex<Option<Instant>>,
    }

    /// A check of a scope, the only one at a time: made ([`Shared::due`])
    /// before the thread it blocks is taken, so runs that end while it goes
    /// on take none. Dropped, checked or not, the next may be made.
    pub(super) struct Check(Arc<Shared>);

    impl Check {
        /// Whether a scope still starts; every later run direct if not.
        /// Blocks, [`CHECK_WAIT`] at most. While the node stops, one that did
        /// not says little: a scope ordered before the node's own unit
        /// ([`Scope::before`]) waits for that unit's stop.
        pub(super) fn run(self) {
            let shared = &self.0;
            if scope_starts(&shared.scope) {
                *shared.checked.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Instant::now());
            } else {
                shared.healthy.store(false, Ordering::Release);
                if crate::stop_watchdog::armed() {
                    tracing::info!(run = %shared.scope.run.display(), "a scope did not start while the node was stopping");
                } else {
                    tracing::warn!(run = %shared.scope.run.display(), "a scope no longer starts: thread runs and jobs start in the node's own unit from now on");
                }
            }
        }
    }

    impl Drop for Check {
        fn drop(&mut self) {
            self.0.checking.store(false, Ordering::Release);
        }
    }

    impl Shared {
        pub(super) fn new(scope: Scope) -> Arc<Shared> {
            Arc::new(Shared { scope, healthy: AtomicBool::new(true), checking: AtomicBool::new(false), checked: Mutex::new(None) })
        }

        pub(super) fn healthy(&self) -> bool {
            self.healthy.load(Ordering::Acquire)
        }

        /// A scoped start failed with `error`, and was tried again directly
        /// (`direct`: that one started). Turned direct for good only when
        /// `systemd-run` itself is what failed: gone (removed since, or no
        /// longer runnable), or the run started without it for no passing
        /// reason. A run that fails for its own (its folder gone) or the
        /// system's (out of processes, files or memory), or that has room for
        /// its own words but not for `systemd-run`'s before them, leaves the
        /// scope as it was.
        pub(super) fn did_not_start(&self, error: &std::io::Error, direct: bool) {
            let passing = matches!(error.raw_os_error(), Some(libc::EAGAIN | libc::EMFILE | libc::ENFILE | libc::ENOMEM | libc::E2BIG));
            if !crate::setup::runnable(&self.scope.run) || (direct && !passing) {
                self.healthy.store(false, Ordering::Release);
                tracing::warn!(run = %self.scope.run.display(), %error, "systemd-run did not start: thread runs and jobs start in the node's own unit from now on");
            }
        }

        /// The check to make after a run in a scope that ended as one whose
        /// scope never started may: none while another is at it, once scopes
        /// are off, or, unless `systemd-run` itself said it failed (`said`),
        /// so soon after one that went well ([`STANDS`]).
        pub(super) fn due(self: &Arc<Self>, said: bool) -> Option<Check> {
            let stands = || self.checked.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some_and(|at| at.elapsed() < STANDS);
            if !self.healthy() || (!said && stands()) || self.checking.swap(true, Ordering::AcqRel) {
                return None;
            }
            Some(Check(self.clone()))
        }
    }

    /// The jobs' scope while [`ScopesHandle`] is held.
    static JOBS: RwLock<Option<Arc<Shared>>> = RwLock::new(None);

    fn set_for_jobs(scope: Option<Arc<Shared>>) {
        *JOBS.write().unwrap_or_else(std::sync::PoisonError::into_inner) = scope;
    }

    #[cfg(test)]
    thread_local! {
        /// In tests: the scope of the jobs of this thread's runtime.
        static TEST_JOBS: std::cell::RefCell<Option<Arc<Shared>>> = const { std::cell::RefCell::new(None) };
    }

    /// Gives this thread's jobs `scope`, or none.
    #[cfg(test)]
    pub(crate) fn set_test_jobs(scope: Option<Scope>) {
        TEST_JOBS.set(scope.map(Shared::new));
    }

    /// The scope a job is to start in: none where this node starts none, or
    /// one no longer starts.
    pub(crate) fn for_jobs() -> Option<JobScope> {
        #[cfg(test)]
        if let Some(scope) = TEST_JOBS.with_borrow(Clone::clone) {
            return scope.healthy().then_some(JobScope(scope));
        }
        JOBS.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone().filter(|scope| scope.healthy()).map(JobScope)
    }

    /// The scope one job runs in.
    #[derive(Debug)]
    pub struct JobScope(Arc<Shared>);

    impl JobScope {
        /// `program`, in a scope of its own named for `job`: `systemd-run`
        /// becomes it in place, so the arguments, environment, streams and
        /// process group given the command are the program's, and so is its
        /// pid. The user's bus is in its environment only where the node's
        /// own has none.
        pub fn command(&self, job: &str, program: &str) -> tokio::process::Command {
            let scope = &self.0.scope;
            let mut command = tokio::process::Command::new(&scope.run);
            command.args(scope.words(Some(For::Job(job)))).arg(program);
            for (name, value) in scope.bus.iter().filter(|(name, _)| unset(std::env::var_os(name).as_deref())) {
                command.env(name, value);
            }
            command
        }

        pub(super) fn did_not_start(&self, error: &std::io::Error, direct: bool) {
            self.0.did_not_start(error, direct);
        }

        /// The job's shell ended with `code`, no one having stopped it, once
        /// it `ran` so long, `said` what it first printed on stderr. Where
        /// that may be `systemd-run` saying it started no scope (it ends with
        /// 1, the job never run), the scope is checked again, off the
        /// runtime's threads: whatever was said if it ended early; later,
        /// `systemd-run` may have waited all along for a manager that never
        /// answered, which only its own words tell from a job that ran. A job
        /// may print those too, so they are reason to look, no more.
        pub fn ended(&self, code: Option<i32>, ran: Duration, said: &str) {
            if code != Some(1) {
                return;
            }
            let failed = crate::integrations::scope_failed(said);
            if (failed || ran < EARLY)
                && let Some(check) = self.0.due(failed)
            {
                tokio::task::spawn_blocking(move || check.run());
            }
        }
    }

    /// The hook, and the jobs' scope, while the node runs: dropped (or shut
    /// down), every spawn is direct again; what was started keeps running
    /// (and an agent still ends with the node: its spawner thread lives as
    /// long as the process).
    #[derive(Debug, Default)]
    pub struct ScopesHandle {
        installed: bool,
    }

    impl ScopesHandle {
        /// A handle with no hook installed.
        pub fn inactive() -> Self {
            Self::default()
        }

        /// Whether a thread's run, and a job, starts in a scope of its own.
        pub fn is_active(&self) -> bool {
            self.installed
        }

        pub fn shutdown(self) {
            drop(self);
        }
    }

    impl Drop for ScopesHandle {
        fn drop(&mut self) {
            if std::mem::take(&mut self.installed) {
                zeron_harness::process::clear_spawn_hook();
                set_for_jobs(None);
                tracing::info!("thread scopes stopped: runs and jobs start in the node's own unit");
            }
        }
    }

    /// Install the hook where this node runs in a systemd service and a
    /// scope starts there. Never fails: anything else leaves every spawn as
    /// it was. `data_dir`: the node's folder, for a throwaway node's
    /// ([`skip_for_temp_run`]); `sandbox`: a cloud sandbox's node, said in
    /// the log alone.
    pub fn start(data_dir: &Path, sandbox: bool) -> ScopesHandle {
        let asked = std::env::var(OFF_VAR).ok();
        if asked.as_deref().is_some_and(|value| value.trim() == "0") {
            tracing::info!(env = OFF_VAR, "thread scopes turned off: runs and jobs start in the node's own unit");
            return ScopesHandle::default();
        }
        let Some((unit, service)) = std::fs::read_to_string("/proc/self/cgroup").ok().as_deref().and_then(service_of) else {
            return ScopesHandle::default();
        };
        let exe = std::env::current_exe().ok();
        let exe_in_temp = exe.as_deref().is_some_and(crate::coalition::in_temp_dir);
        if skip_for_temp_run(asked.as_deref(), crate::coalition::in_temp_dir(data_dir), exe_in_temp) {
            tracing::info!(
                data = %data_dir.display(),
                exe = ?exe,
                env = OFF_VAR,
                "thread scopes not started for a throwaway node in a temp folder (no transient units on the host's manager): runs and jobs start in the node's own unit"
            );
            return ScopesHandle::default();
        }
        let Some(mut scope) = Scope::find(unit, &service) else {
            tracing::warn!(
                ?unit,
                "this node runs as a systemd service but systemd-run cannot reach a manager to start scopes under: what a thread or a job leaves running ends when the unit stops or restarts (KillMode=control-group); set KillMode=process on the unit, turn lingering on for the user it runs as (loginctl enable-linger <user>), or run the node as a user unit (systemctl --user) with lingering on"
            );
            return ScopesHandle::default();
        };
        let manager = scope.manager;
        let asked = Instant::now();
        let mut starts = scope_starts(&scope);
        // A `systemd-run` too old to order a scope still starts one. Not
        // asked again where it was the manager that gave no answer.
        if !starts && scope.before.is_some() && asked.elapsed() < CHECK_WAIT {
            scope.before = None;
            starts = scope_starts(&scope);
            if starts {
                tracing::warn!(?unit, %service, "a scope cannot be ordered before this node's unit here: on a host's shutdown a job may be ended before the node is");
            }
        }
        if !starts {
            tracing::warn!(?unit, ?manager, run = %scope.run.display(), "this node runs as a systemd service but a scope of its own did not start: what a thread or a job leaves running ends when the unit stops or restarts (KillMode=control-group); set KillMode=process on the unit, turn lingering on for the user it runs as (loginctl enable-linger <user>), or run the node as a user unit (systemctl --user) with lingering on");
            return ScopesHandle::default();
        }
        let shared = Shared::new(scope);
        let Some(hook) = ScopeHook::sharing(shared.clone()) else {
            tracing::warn!("no spawner thread for thread scopes: runs and jobs start in the node's own unit");
            return ScopesHandle::default();
        };
        zeron_harness::process::install_spawn_hook(Arc::new(hook));
        set_for_jobs(Some(shared));
        tracing::info!(?unit, ?manager, sandbox, "thread scopes started: each thread's run and each job starts in a systemd scope of its own, so what it leaves running outlives a restart of the node's unit");
        ScopesHandle { installed: true }
    }

    /// Whether a scope starts: `true` run in one, within [`CHECK_WAIT`].
    pub(super) fn scope_starts(scope: &Scope) -> bool {
        let Some(program) = TRUE.iter().map(Path::new).find(|path| crate::setup::runnable(path)) else { return false };
        let mut command = std::process::Command::new(&scope.run);
        command.args(scope.words(None)).arg(program);
        for (name, value) in &scope.bus {
            if unset(std::env::var_os(name).as_deref()) {
                command.env(name, value);
            }
        }
        ends_well(command)
    }

    /// Whether this `systemd-run` knows `option`: one it does not know ends it
    /// before it says its version, and no manager is asked for either.
    pub(super) fn takes(run: &Path, option: &str) -> bool {
        let mut command = std::process::Command::new(run);
        command.args([option, "--version"]);
        ends_well(command)
    }

    /// Whether `command`, run with no streams, ends well within
    /// [`CHECK_WAIT`].
    fn ends_well(mut command: std::process::Command) -> bool {
        command.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        let Ok(mut child) = command.spawn() else { return false };
        let deadline = Instant::now() + CHECK_WAIT;
        loop {
            match child.try_wait() {
                Ok(Some(status)) => return status.success(),
                Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return false;
                }
            }
        }
    }

    /// The command a request becomes: in `scope` (`systemd-run`'s words,
    /// then the program), or the program itself; the request's whole
    /// environment, its folder, group and streams either way.
    pub(super) fn command_for(request: &SpawnHookRequest<'_>, scope: Option<&Scope>) -> std::process::Command {
        let mut command = match scope {
            Some(scope) => {
                let mut command = std::process::Command::new(&scope.run);
                command.args(scope.words(thread_of(&request.env).map(For::Thread))).arg(request.program);
                command
            }
            None => std::process::Command::new(request.program),
        };
        command.args(&request.args).env_clear().envs(request.env.iter().map(|(key, value)| (key, value)));
        if let Some(scope) = scope {
            for (name, value) in &scope.bus {
                if unset(request.env.iter().find(|(key, _)| key == name.as_str()).map(|(_, value)| value.as_os_str())) {
                    command.env(name, value);
                }
            }
        }
        if let Some(cwd) = request.cwd {
            command.current_dir(cwd);
        }
        if let Some(group) = request.process_group {
            command.process_group(group);
        }
        command.stdin(stdio(request.stdin)).stdout(stdio(request.stdout)).stderr(stdio(request.stderr));
        command
    }

    fn stdio(mode: HookStdio) -> std::process::Stdio {
        match mode {
            HookStdio::Inherit => std::process::Stdio::inherit(),
            HookStdio::Null => std::process::Stdio::null(),
            HookStdio::Piped => std::process::Stdio::piped(),
        }
    }

    struct Job {
        command: std::process::Command,
        reply: mpsc::SyncSender<std::io::Result<std::process::Child>>,
    }

    /// The thread every hooked spawn is made on, started once and never
    /// ended (its sender lives in a static): a thread that ended would end
    /// every child it started with it (`PR_SET_PDEATHSIG` follows the thread
    /// that forked), so neither the hook's drop nor its clearing does. None
    /// when it could not start.
    fn spawner() -> Option<&'static mpsc::Sender<Job>> {
        static SPAWNER: std::sync::OnceLock<Option<mpsc::Sender<Job>>> = std::sync::OnceLock::new();
        SPAWNER
            .get_or_init(|| {
                let (sender, jobs) = mpsc::channel::<Job>();
                std::thread::Builder::new()
                    .name("pill-scope-spawner".into())
                    .spawn(move || {
                        // Never returns: the sender lives in a static.
                        for mut job in jobs {
                            let _ = job.reply.send(spawn_dying_with_us(&mut job.command));
                        }
                    })
                    .map_err(|error| tracing::warn!(%error, "no spawner thread for thread scopes"))
                    .ok()
                    .map(|_| sender)
            })
            .as_ref()
    }

    /// The engine's spawn hook: a thread's run in a scope, the rest direct.
    pub(super) struct ScopeHook {
        shared: Arc<Shared>,
        spawner: &'static mpsc::Sender<Job>,
    }

    impl ScopeHook {
        /// The hook, spawning on the process's [`spawner`]: none without one.
        fn sharing(shared: Arc<Shared>) -> Option<ScopeHook> {
            Some(ScopeHook { shared, spawner: spawner()? })
        }

        #[cfg(test)]
        pub(super) fn new(scope: Scope) -> Option<ScopeHook> {
            Self::sharing(Shared::new(scope))
        }

        #[cfg(test)]
        pub(super) fn healthy(&self) -> bool {
            self.shared.healthy()
        }

        fn spawn_on_spawner(&self, command: std::process::Command) -> Option<std::io::Result<std::process::Child>> {
            let (reply, answer) = mpsc::sync_channel(1);
            self.spawner.send(Job { command, reply }).ok()?;
            answer.recv().ok()
        }
    }

    /// Spawn `command` so it ends with this process: its death signal
    /// armed, and refused when this process already ended.
    fn spawn_dying_with_us(command: &mut std::process::Command) -> std::io::Result<std::process::Child> {
        let parent = std::process::id() as libc::pid_t;
        // SAFETY: prctl and getppid are async-signal-safe; nothing here
        // allocates.
        unsafe {
            command.pre_exec(move || {
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM) == -1 {
                    return Err(std::io::Error::last_os_error());
                }
                if libc::getppid() != parent {
                    return Err(std::io::Error::from_raw_os_error(libc::ESRCH));
                }
                Ok(())
            });
        }
        command.spawn()
    }

    impl SpawnHook for ScopeHook {
        /// A scope groups processes of this machine; it is no container.
        fn is_on_this_machine(&self) -> bool {
            true
        }

        fn spawn(&self, request: &SpawnHookRequest<'_>) -> SpawnHookOutcome {
            let scoped = thread_of(&request.env).is_some() && self.shared.healthy() && startable(request.program, request.cwd, &request.env);
            let mut spawned = self.spawn_on_spawner(command_for(request, scoped.then_some(&self.shared.scope)));
            let mut in_scope = scoped;
            if scoped && let Some(Err(scoped_error)) = &spawned {
                // Tried again directly.
                let direct = self.spawn_on_spawner(command_for(request, None));
                self.shared.did_not_start(scoped_error, matches!(direct, Some(Ok(_))));
                spawned = direct;
                in_scope = false;
            }
            let mut child = match spawned {
                // No spawner: nothing started, so the engine starts it.
                None => return SpawnHookOutcome::Fallback,
                Some(Err(error)) => return SpawnHookOutcome::Error(error),
                Some(Ok(child)) => child,
            };
            let (watch, mut said) = match UnixStream::pair() {
                Ok(pair) => pair,
                Err(error) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return SpawnHookOutcome::Error(error);
                }
            };
            let spawned = PooledSpawn {
                pid: child.id(),
                stdin: child.stdin.take().map(OwnedFd::from),
                stdout: child.stdout.take().map(OwnedFd::from),
                stderr: child.stderr.take().map(OwnedFd::from),
                exit_watch: Box::new(watch),
            };
            let started = Instant::now();
            let shared = self.shared.clone();
            let reaped = std::thread::Builder::new().name("pill-scope-reaper".into()).spawn(move || {
                let status = match child.wait() {
                    Ok(status) => status,
                    // Never so for a child of ours; EOF tells its waiter.
                    Err(_) => return,
                };
                let _ = said.write_all(&status.into_raw().to_ne_bytes());
                drop(said);
                // What it said is the engine's to read, so late, an exit
                // with 1 (`systemd-run`'s own) is all there is to go by.
                let suspect = status.code() == Some(1) || (!status.success() && started.elapsed() < EARLY);
                if in_scope
                    && suspect
                    && let Some(check) = shared.due(false)
                {
                    check.run();
                }
            });
            if let Err(error) = reaped {
                // Nobody would ever reap it or say how it ended: end it.
                // SAFETY: a signal to the child just started.
                unsafe { libc::kill(spawned.pid as i32, libc::SIGKILL) };
                return SpawnHookOutcome::Error(error);
            }
            SpawnHookOutcome::Spawned(spawned)
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A folder of a test's own, never shared with another run.
    fn scratch() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pill-node-scope-{}-{}", std::process::id(), uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    const USER_SERVICE: &str = "0::/user.slice/user-1000.slice/user@1000.service/app.slice/pill-node.service\n";
    const SYSTEM_SERVICE: &str = "0::/system.slice/pill-node.service\n";

    #[test]
    fn a_service_and_its_manager_are_read_from_the_cgroup() {
        let of = |manager, service: &str| Some((manager, service.to_owned()));
        assert_eq!(service_of(USER_SERVICE), of(Manager::User, "pill-node.service"));
        assert_eq!(service_of(SYSTEM_SERVICE), of(Manager::System, "pill-node.service"));
        // A cgroup the unit delegated below itself is still the unit's.
        assert_eq!(service_of("0::/system.slice/pill-node.service/payload\n"), of(Manager::System, "pill-node.service"));
        // A legacy (v1) layout: the systemd hierarchy's line, the others passed over.
        assert_eq!(service_of("12:pids:/system.slice/x.service\n1:name=systemd:/user.slice/user-1000.slice/user@1000.service/pill.service\n0::/\n"), of(Manager::User, "pill.service"));
    }

    #[test]
    fn a_services_name_is_its_units_own() {
        let name = |cgroup: &str| service_of(cgroup).unwrap().1;
        assert_eq!(name("0::/system.slice/system-pill.slice/pill@one.service\n"), "pill@one.service");
        // What systemd escaped in the name stays so; what it did for the cgroup alone does not.
        assert_eq!(name("0::/system.slice/pill\\x2dnode.service\n"), "pill\\x2dnode.service");
        assert_eq!(name("0::/system.slice/_cpu.service\n"), "cpu.service");
    }

    #[test]
    fn no_service_means_no_scope() {
        for cgroup in [
            "",
            "0::/\n",
            "0::/user.slice/user-1000.slice/session-3.scope\n",
            // The user's manager itself, not a unit under it.
            "0::/user.slice/user-1000.slice/user@1000.service\n",
            "0::/user.slice/user-1000.slice/user@1000.service/app.slice/app-term.scope\n",
            "0::/docker/4f1c0de\n",
            "0::/system.slice/docker-4f1c0de.scope\n",
        ] {
            assert_eq!(service_of(cgroup), None, "{cgroup:?}");
        }
    }

    #[test]
    fn a_scope_is_run_in_place_under_the_nodes_manager() {
        let user = Scope { run: "/usr/bin/systemd-run".into(), manager: Manager::User, bus: Vec::new(), literal: false, before: None };
        assert_eq!(user.words(Some(For::Thread("thr_01ABC"))), ["--user", "--scope", "--quiet", "--collect", "--description=Pill thread thr_01ABC", "--"]);
        let system = Scope { manager: Manager::System, ..user };
        assert_eq!(system.words(None), ["--scope", "--quiet", "--collect", "--"]);
        // Nothing but letters, digits, `-` and `_` of a thread's id reaches systemd.
        assert_eq!(system.words(Some(For::Thread("a b;$(x)\n"))), ["--scope", "--quiet", "--collect", "--description=Pill thread abx", "--"]);
        assert_eq!(system.words(Some(For::Thread(" ;"))), ["--scope", "--quiet", "--collect", "--"]);
        assert_eq!(system.words(Some(For::Job("job_01ABC"))), ["--scope", "--quiet", "--collect", "--description=Pill job job_01ABC", "--"]);
        // One that can be told to leave a `$` alone is.
        let literal = Scope { literal: true, ..system };
        assert_eq!(literal.words(None), ["--scope", "--quiet", "--collect", "--expand-environment=no", "--"]);
        // Stopped after the node's own unit, whatever that is named.
        let ordered = Scope { before: Some("pill-node.service".into()), ..literal };
        assert_eq!(ordered.words(Some(For::Job("job_1"))), ["--scope", "--quiet", "--collect", "--expand-environment=no", "--property=Before=pill-node.service", "--description=Pill job job_1", "--"]);
        let escaped = Scope { before: Some(r"my\x2dnode.service".into()), ..ordered };
        assert_eq!(escaped.words(None)[4], r"--property=Before=my\\x2dnode.service");
    }

    #[test]
    fn a_scope_is_ordered_before_the_nodes_unit_under_one_manager_alone() {
        for manager in [Manager::System, Manager::User] {
            assert_eq!(before_for(manager, "pill-node.service", manager).as_deref(), Some("pill-node.service"));
        }
        assert_eq!(before_for(Manager::System, "pill-node.service", Manager::User), None, "`User=pill` in a system unit: its scopes are the user manager's");
    }

    #[test]
    fn an_empty_variable_is_as_good_as_none() {
        assert!(unset(None) && unset(Some(OsStr::new(""))));
        assert!(!unset(Some(OsStr::new("/run/user/7"))));
    }

    #[test]
    fn a_system_unit_not_run_as_root_asks_the_users_manager_only_where_they_linger() {
        assert_eq!(manager_for(Manager::System, true, false), Some(Manager::System));
        assert_eq!(manager_for(Manager::System, true, true), Some(Manager::System));
        // `User=pill` in a system unit: a scope under user@<uid>.service is out of its cgroup too,
        assert_eq!(manager_for(Manager::System, false, true), Some(Manager::User));
        // but without lingering logind ends that manager, and its scopes, once they log out.
        assert_eq!(manager_for(Manager::System, false, false), None);
        assert_eq!(manager_for(Manager::User, false, false), Some(Manager::User));
        assert_eq!(manager_for(Manager::User, true, true), Some(Manager::User));
    }

    #[test]
    fn a_user_lingers_by_a_file_named_for_them() {
        let dir = scratch();
        std::fs::write(dir.as_path().join("alice"), "").unwrap();
        std::fs::create_dir_all(dir.as_path().join("bob")).unwrap();
        assert!(linger_file(dir.as_path(), "alice"));
        assert!(!linger_file(dir.as_path(), "carol"), "no mark");
        assert!(!linger_file(dir.as_path(), "bob"), "a folder is no mark");
        for odd in ["", ".", "..", "../alice", "x/alice"] {
            assert!(!linger_file(dir.as_path(), odd), "{odd:?}");
        }
        assert!(!linger_file(&dir.as_path().join("missing"), "alice"));
    }

    #[test]
    fn the_users_manager_is_reached_by_its_bus_or_its_own_socket() {
        let dir = scratch();
        let runtime = dir.as_path().display().to_string();
        let runtime_only = vec![("XDG_RUNTIME_DIR".to_owned(), runtime.clone())];
        assert_eq!(user_bus(runtime.clone(), None), None, "neither a bus nor the manager's socket");
        assert_eq!(user_bus(runtime.clone(), Some(String::new())), None, "an empty address is none");
        // A headless host lingering without a user D-Bus: the manager's private socket alone.
        std::fs::create_dir_all(dir.as_path().join("systemd")).unwrap();
        std::fs::write(dir.as_path().join("systemd/private"), "").unwrap();
        assert_eq!(user_bus(runtime.clone(), None), Some(runtime_only.clone()));
        let bus_only = scratch();
        std::fs::write(bus_only.as_path().join("bus"), "").unwrap();
        let bus_runtime = bus_only.as_path().display().to_string();
        assert_eq!(user_bus(bus_runtime.clone(), None), Some(vec![("XDG_RUNTIME_DIR".to_owned(), bus_runtime)]));
        let nothing = scratch().as_path().display().to_string();
        assert_eq!(
            user_bus(nothing.clone(), Some("unix:path=/run/user/7/bus".into())),
            Some(vec![("XDG_RUNTIME_DIR".to_owned(), nothing), ("DBUS_SESSION_BUS_ADDRESS".to_owned(), "unix:path=/run/user/7/bus".to_owned())])
        );
    }

    #[test]
    fn a_throwaway_node_starts_no_scopes_unless_asked() {
        // Off by default for a node whose folder or binary is in a temp folder.
        assert!(skip_for_temp_run(None, true, false));
        assert!(skip_for_temp_run(None, false, true));
        assert!(skip_for_temp_run(Some(""), true, true));
        // On when asked for outright.
        for asked in ["1", "true", "on", " ON ", "True"] {
            assert!(!skip_for_temp_run(Some(asked), true, true), "{asked:?}");
        }
        // `0`, or any other word, asks for nothing.
        for asked in ["0", "yes", "2"] {
            assert!(skip_for_temp_run(Some(asked), true, false), "{asked:?}");
        }
        // An installed node is not throwaway, whatever is asked (`0` turns scopes off before this).
        for asked in [None, Some("0"), Some("1")] {
            assert!(!skip_for_temp_run(asked, false, false), "{asked:?}");
        }
    }

    #[test]
    fn only_a_threads_run_names_its_thread() {
        let env = |pairs: &[(&str, &str)]| pairs.iter().map(|(key, value)| (OsString::from(key), OsString::from(value))).collect::<Vec<_>>();
        assert_eq!(thread_of(&env(&[("PATH", "/bin"), (crate::process::THREAD, "thr_1")])), Some("thr_1"));
        assert_eq!(thread_of(&env(&[("PATH", "/bin")])), None);
        assert_eq!(thread_of(&env(&[(crate::process::THREAD, " ")])), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_program_is_looked_for_as_exec_would() {
        let dir = scratch();
        let program = dir.as_path().join("tool");
        std::fs::write(&program, "#!/bin/sh\n").unwrap();
        let env = vec![(OsString::from("PATH"), OsString::from(format!("relative:{}", dir.as_path().display())))];
        // Not runnable until it may be run.
        assert!(!startable(program.as_os_str(), None, &[]));
        assert!(!startable(OsStr::new("tool"), None, &env));
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(startable(program.as_os_str(), None, &[]));
        assert!(startable(OsStr::new("tool"), None, &env));
        assert!(startable(OsStr::new("./tool"), Some(dir.as_path()), &[]));
        assert!(!startable(OsStr::new("missing"), None, &env));
        assert!(!startable(OsStr::new("tool"), None, &[]), "no PATH: not found");
        assert!(!startable(OsStr::new(""), None, &env));
    }

    #[cfg(target_os = "linux")]
    pub(crate) mod linux {
        use super::super::linux::*;
        use super::super::*;
        use super::scratch;
        use std::io::Read;
        use std::os::unix::process::ExitStatusExt;
        use std::time::{Duration, Instant};
        use zeron_harness::process::{HookStdio, SpawnHook, SpawnHookOutcome, SpawnHookRequest};

        /// A stand-in for `systemd-run`: it notes its words in `said`, then
        /// runs the program in place, as `--scope` does; or, `failing`,
        /// says what `systemd-run` says when no scope starts.
        pub(crate) fn fake_run(dir: &Path, failing: bool) -> PathBuf {
            let said = dir.join("said");
            let body = if failing {
                "echo 'Failed to start transient scope unit: Connection refused' >&2\nexit 1\n".to_owned()
            } else {
                format!("printf '%s\\n' \"$@\" >> '{}'\nwhile [ \"$1\" != -- ]; do shift; done\nshift\nexec \"$@\"\n", said.display())
            };
            script_run(dir, &body)
        }

        /// A stand-in for `systemd-run` that does as `body` says.
        pub(crate) fn script_run(dir: &Path, body: &str) -> PathBuf {
            let run = dir.join("systemd-run");
            crate::test_files::write_executable(&run, format!("#!/bin/sh\n{body}"));
            run
        }

        fn request<'a>(args: &'a [&'a OsStr], env: Vec<(OsString, OsString)>) -> SpawnHookRequest<'a> {
            SpawnHookRequest {
                program: OsStr::new("/bin/sh"),
                args: args.to_vec(),
                cwd: Some(Path::new("/")),
                env,
                env_clear: true,
                process_group: Some(0),
                stdin: HookStdio::Null,
                stdout: HookStdio::Piped,
                stderr: HookStdio::Null,
            }
        }

        fn thread_env(thread: Option<&str>) -> Vec<(OsString, OsString)> {
            let mut env = vec![(OsString::from("PATH"), OsString::from("/usr/bin:/bin"))];
            env.extend(thread.map(|thread| (OsString::from(crate::process::THREAD), OsString::from(thread))));
            env
        }

        /// What a hooked child wrote, and its raw wait status.
        fn ended(outcome: SpawnHookOutcome) -> (u32, String, i32) {
            let SpawnHookOutcome::Spawned(spawned) = outcome else { panic!("not spawned: {outcome:?}") };
            let mut out = String::new();
            std::fs::File::from(spawned.stdout.unwrap()).read_to_string(&mut out).unwrap();
            let mut status = [0u8; 4];
            // SAFETY: a borrowed read of the hook's exit pipe, kept open by `spawned`.
            let watch = unsafe { std::os::fd::BorrowedFd::borrow_raw(spawned.exit_watch.as_raw_fd()) };
            std::fs::File::from(watch.try_clone_to_owned().unwrap()).read_exact(&mut status).unwrap();
            (spawned.pid, out, i32::from_ne_bytes(status))
        }

        #[test]
        fn a_threads_run_starts_in_a_scope_in_place() {
            let dir = scratch();
            let scope = Scope { run: fake_run(dir.as_path(), false), manager: Manager::User, bus: vec![("XDG_RUNTIME_DIR".into(), "/run/user/7".into())], literal: false, before: None };
            let hook = ScopeHook::new(scope).unwrap();
            let args = [OsStr::new("-c"), OsStr::new("echo \"$$ $PILL_THREAD $XDG_RUNTIME_DIR $(cut -d' ' -f5 /proc/$$/stat)\"; exit 3")];
            let (pid, out, status) = ended(hook.spawn(&request(&args, thread_env(Some("thr_1")))));
            assert_eq!(out.trim(), format!("{pid} thr_1 /run/user/7 {pid}"), "the same pid, leading its own group, with its thread and the bus");
            assert_eq!(std::process::ExitStatus::from_raw(status).code(), Some(3));
            let said = std::fs::read_to_string(dir.as_path().join("said")).unwrap();
            assert_eq!(said.lines().take(6).collect::<Vec<_>>(), ["--user", "--scope", "--quiet", "--collect", "--description=Pill thread thr_1", "--"]);
            assert!(said.lines().any(|line| line == "/bin/sh"), "then the program itself: {said}");
        }

        #[test]
        fn a_run_for_no_thread_starts_directly() {
            let dir = scratch();
            let hook = ScopeHook::new(Scope { run: fake_run(dir.as_path(), false), manager: Manager::System, bus: Vec::new(), literal: false, before: None }).unwrap();
            let args = [OsStr::new("-c"), OsStr::new("echo direct")];
            let (_, out, status) = ended(hook.spawn(&request(&args, thread_env(None))));
            assert_eq!((out.trim(), status), ("direct", 0));
            assert!(!dir.as_path().join("said").exists(), "systemd-run never ran");
        }

        #[test]
        fn a_program_that_cannot_start_fails_as_it_would_have() {
            let dir = scratch();
            let hook = ScopeHook::new(Scope { run: fake_run(dir.as_path(), false), manager: Manager::System, bus: Vec::new(), literal: false, before: None }).unwrap();
            let mut asked = request(&[], thread_env(Some("thr_1")));
            asked.program = OsStr::new("/nonexistent/agent");
            match hook.spawn(&asked) {
                SpawnHookOutcome::Error(error) => assert_eq!(error.kind(), std::io::ErrorKind::NotFound),
                other => panic!("{other:?}"),
            }
            assert!(!dir.as_path().join("said").exists(), "never through systemd-run");
        }

        #[test]
        fn a_scope_that_stops_starting_turns_runs_direct() {
            let dir = scratch();
            let run = fake_run(dir.as_path(), true);
            let scope = Scope { run, manager: Manager::User, bus: Vec::new(), literal: false, before: None };
            assert!(!scope_starts(&scope));
            let hook = ScopeHook::new(scope).unwrap();
            let args = [OsStr::new("-c"), OsStr::new("echo ran")];
            let (_, out, status) = ended(hook.spawn(&request(&args, thread_env(Some("thr_1")))));
            assert_eq!((out.as_str(), std::process::ExitStatus::from_raw(status).code()), ("", Some(1)), "this run said the scope's failure");
            let deadline = Instant::now() + Duration::from_secs(20);
            while hook.healthy() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(20));
            }
            assert!(!hook.healthy(), "the scope checked again, and found not to start");
            let (_, out, status) = ended(hook.spawn(&request(&args, thread_env(Some("thr_1")))));
            assert_eq!((out.trim(), status), ("ran", 0), "then direct");
        }

        /// A thread's run whose `systemd-run` gave up only late has the scope
        /// checked again too, by its exit alone.
        #[test]
        fn a_scope_that_fails_late_turns_runs_direct() {
            let dir = scratch();
            let run = script_run(dir.as_path(), "case \"$*\" in *' -c '*) sleep 5.3;; esac\nexit 1\n");
            let hook = ScopeHook::new(Scope { run, manager: Manager::User, bus: Vec::new(), literal: false, before: None }).unwrap();
            let args = [OsStr::new("-c"), OsStr::new("echo ran")];
            ended(hook.spawn(&request(&args, thread_env(Some("thr_1")))));
            let deadline = Instant::now() + Duration::from_secs(20);
            while hook.healthy() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(20));
            }
            assert!(!hook.healthy());
        }

        /// A run with room for its own words but not `systemd-run`'s before
        /// them says nothing of the scope.
        #[test]
        fn a_run_too_long_for_a_scope_keeps_it() {
            let dir = scratch();
            let shared = Shared::new(Scope { run: fake_run(dir.as_path(), false), manager: Manager::User, bus: Vec::new(), literal: false, before: None });
            for (code, keeps) in [(libc::E2BIG, true), (libc::ENOMEM, true), (libc::EACCES, false)] {
                shared.did_not_start(&std::io::Error::from_raw_os_error(code), true);
                assert_eq!(shared.healthy(), keeps, "{code}");
            }
        }

        /// One check at a time, and one that went well stands a while, but
        /// for a run whose `systemd-run` says it failed; a check given up
        /// before it began holds up none.
        #[test]
        fn a_check_is_made_one_at_a_time() {
            let dir = scratch();
            let shared = Shared::new(Scope { run: fake_run(dir.as_path(), false), manager: Manager::User, bus: Vec::new(), literal: false, before: None });
            let first = shared.due(false).unwrap();
            assert!(shared.due(false).is_none() && shared.due(true).is_none());
            drop(first);
            shared.due(false).expect("one never made stands for nothing").run();
            assert!(shared.healthy() && shared.due(false).is_none());
            std::fs::remove_file(dir.as_path().join("systemd-run")).unwrap();
            shared.due(true).expect("`systemd-run` said so itself").run();
            assert!(!shared.healthy() && shared.due(true).is_none(), "off: nothing left to check");
        }

        #[test]
        fn a_run_that_fails_for_its_own_reasons_keeps_the_scope() {
            let dir = scratch();
            let hook = ScopeHook::new(Scope { run: fake_run(dir.as_path(), false), manager: Manager::User, bus: Vec::new(), literal: false, before: None }).unwrap();
            let args = [OsStr::new("-c"), OsStr::new("echo ran")];
            let gone = dir.as_path().join("gone");
            let mut asked = request(&args, thread_env(Some("thr_1")));
            asked.cwd = Some(gone.as_path());
            match hook.spawn(&asked) {
                SpawnHookOutcome::Error(error) => assert_eq!(error.kind(), std::io::ErrorKind::NotFound),
                other => panic!("{other:?}"),
            }
            assert!(hook.healthy(), "a folder gone is the run's, never systemd-run's");
            let (_, out, status) = ended(hook.spawn(&request(&args, thread_env(Some("thr_1")))));
            assert_eq!((out.trim(), status), ("ran", 0));
            assert!(dir.as_path().join("said").exists(), "the next run still through systemd-run");
        }

        /// Set for this test binary run as a hooked child: it says its own
        /// death signal and exits before `main` ([`PROBE_INIT`]).
        const PROBE: &std::ffi::CStr = c"PILL_SCOPE_TEST_PDEATHSIG_PROBE";

        /// Run before `main`, on the main thread (the one a death signal
        /// was armed on: a thread started later has none): with [`PROBE`]
        /// set, write `pdeathsig=<signal>` and exit.
        extern "C" fn probe_pdeathsig() {
            // SAFETY: getenv reads the environment before any thread
            // starts; prctl writes one int; write and _exit are plain calls.
            unsafe {
                if libc::getenv(PROBE.as_ptr()).is_null() {
                    return;
                }
                let mut signal: libc::c_int = 0;
                let said = if libc::prctl(libc::PR_GET_PDEATHSIG, &mut signal as *mut libc::c_int) == 0 { format!("pdeathsig={signal}\n") } else { "pdeathsig=error\n".to_owned() };
                libc::write(1, said.as_ptr().cast(), said.len());
                libc::_exit(0);
            }
        }

        #[used]
        #[unsafe(link_section = ".init_array")]
        static PROBE_INIT: extern "C" fn() = probe_pdeathsig;

        #[test]
        fn a_hooked_child_ends_with_the_node() {
            let dir = scratch();
            let hook = ScopeHook::new(Scope { run: fake_run(dir.as_path(), false), manager: Manager::User, bus: Vec::new(), literal: false, before: None }).unwrap();
            let exe = std::env::current_exe().unwrap();
            // A filter matching no test: were the probe ever gone, the child
            // would end at once, never run this whole suite again.
            let filter = [OsStr::new("--exact"), OsStr::new("__no_such_test__")];
            for thread in [Some("thr_1"), None] {
                let mut env = thread_env(thread);
                env.push((OsString::from(PROBE.to_str().unwrap()), OsString::from("1")));
                let mut asked = request(&filter, env);
                asked.program = exe.as_os_str();
                let (_, out, status) = ended(hook.spawn(&asked));
                assert_eq!((out.trim(), status), (format!("pdeathsig={}", libc::SIGTERM).as_str(), 0), "{thread:?}");
            }
            let said = std::fs::read_to_string(dir.as_path().join("said")).unwrap();
            assert!(said.lines().any(|line| Path::new(line) == exe), "the thread's run went through systemd-run: {said}");
        }

        #[test]
        fn a_hooked_child_outlives_its_hook() {
            let dir = scratch();
            let hook = ScopeHook::new(Scope { run: fake_run(dir.as_path(), false), manager: Manager::User, bus: Vec::new(), literal: false, before: None }).unwrap();
            let args = [OsStr::new("-c"), OsStr::new("exec sleep 30")];
            let outcome = hook.spawn(&request(&args, thread_env(Some("thr_1"))));
            let SpawnHookOutcome::Spawned(spawned) = &outcome else { panic!("not spawned: {outcome:?}") };
            let pid = spawned.pid as libc::pid_t;
            drop(hook);
            std::thread::sleep(Duration::from_millis(300));
            // SAFETY: signals to the child just started, still ours to reap.
            assert_eq!(unsafe { libc::kill(pid, 0) }, 0, "still running once its hook is gone");
            unsafe { libc::kill(pid, libc::SIGKILL) };
            let (_, _, status) = ended(outcome);
            assert_eq!(std::process::ExitStatus::from_raw(status).signal(), Some(libc::SIGKILL), "ended by us, never by a death signal");
        }

        #[test]
        fn a_users_name_is_read_by_their_id() {
            assert_eq!(user_name(0).as_deref(), Some("root"));
        }

        #[test]
        fn a_scope_that_starts_is_found_to() {
            let dir = scratch();
            assert!(scope_starts(&Scope { run: fake_run(dir.as_path(), false), manager: Manager::User, bus: Vec::new(), literal: false, before: None }));
        }

        #[test]
        fn a_missing_systemd_run_turns_runs_direct() {
            let dir = scratch();
            let hook = ScopeHook::new(Scope { run: dir.as_path().join("gone"), manager: Manager::User, bus: Vec::new(), literal: false, before: None }).unwrap();
            let args = [OsStr::new("-c"), OsStr::new("echo ran")];
            let (_, out, status) = ended(hook.spawn(&request(&args, thread_env(Some("thr_1")))));
            assert_eq!((out.trim(), status), ("ran", 0));
            assert!(!hook.healthy());
        }

        /// A real manager (the system's for root, else the user's), where
        /// the test runs under one: a scoped run lands in a `.scope` of its
        /// own, out of this process's cgroup. Ignored: it needs systemd.
        #[test]
        #[ignore]
        fn a_real_scope_leaves_the_units_cgroup() {
            // SAFETY: geteuid only reads this process's id.
            let manager = if unsafe { libc::geteuid() } == 0 { Manager::System } else { Manager::User };
            let Some(scope) = Scope::find(manager, "pill-node-test.service").filter(scope_starts) else { return eprintln!("no {manager:?} manager a scope starts under: skipped") };
            let hook = ScopeHook::new(scope).unwrap();
            let args = [OsStr::new("-c"), OsStr::new("cat /proc/self/cgroup")];
            let (_, out, status) = ended(hook.spawn(&request(&args, thread_env(Some("thr_1")))));
            assert_eq!(status, 0);
            assert!(out.trim_end().ends_with(".scope"), "{out}");
            assert_ne!(out, std::fs::read_to_string("/proc/self/cgroup").unwrap());
        }
    }
}
