//! Jobs: a command run for a thread, in the thread's folder, with `sh -c`,
//! as the member's Play on a command block or his terminal asks. Its output
//! streams back to the hub as it comes; a stop ends it and everything it
//! started (its own process group).
//!
//! It inherits the node's mark and carries its own
//! ([`crate::process::JOB`]). On Unix each job is recorded from its start to
//! its end in the node's folder ([`LEDGER_DIR`]): what a crash (or a stop
//! that ran out of time) leaves of one that had not ended, its shell, its
//! process group, what else of it is still in its session (`timeout` leads a
//! group of its own there) and what descends from them, is stopped at the
//! node's next start ([`recorded_orphans`], through
//! [`crate::process::stop_orphans`]). A stop ends the same.
//! What a job left running on purpose, in a session of its own (`setsid`) or
//! still there once the job had ended (`nohup ... &`), is no part of that,
//! and outlives the node's restarts. A systemd service's (Linux) does too:
//! a stop, restart or crash of its unit has systemd end all that is left in
//! the unit's cgroup (`KillMode=mixed`), so each job starts in a scope of its
//! own, out of it ([`crate::systemd_scope::start_job`]). Where no scope
//! starts, only an update's `exec` in place spares it.
//!
//! The pack of a folder for a sandbox, which the hub runs in the background,
//! gives way to what the machine's threads run: on Linux it leads a session
//! of its own, whose share of the processors is lowered ([`lower_session`]).
//!
//! What a job detached may still hold the job's output open. A job no one
//! stopped runs until that is closed too; one stopped ends once all that is
//! its own is gone ([`LAST_OUTPUT`]), and what is printed there after it is
//! read and let go, so whatever prints it is not ended by a closed pipe
//! while the node runs.
//!
//! A thread that runs in an Isolated VM never runs a job here: its
//! commands run only inside its VM, never on the machine instead.
//!
//! On Windows the command runs in the user's shell (`windows_shell_for`:
//! PowerShell, else `cmd.exe`), as the leader of a Job Object of its own
//! (`crate::process::spawn_tree`): a stop terminates the Job, and with it
//! everything the command started, at once, as Windows has no gentler ask.
//! PowerShell is given the command between a prelude and an epilogue of the
//! node's (`powershell_script`; Windows PowerShell 5.1, as a function of its
//! own between them, but for the few it says: `windows_powershell_script`),
//! so a command cannot open with what only a script's first lines may hold
//! (`param()`, `using`), except as that function, and one whose last
//! line is left dangling (`$x =`, a trailing `|`) is refused whole:
//! PowerShell says where on stderr, runs none of it, and the job ends
//! with 1.
//!
//! What the node runs and what the hub records stay one: a stop that comes
//! while a job is still starting, or before its order, ends it the moment
//! it exists; a clean stop of the node ends every job's whole group; and
//! each hello names the jobs that run, so the hub ends what it thinks runs
//! and does not, and stops what runs that it thinks ended.

use std::collections::{HashMap, HashSet, VecDeque};
#[cfg(unix)]
use std::process::Stdio;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use pill_proto::wire::{JobOut, JobOutKind, JobStream, RunJob, StopJob};
use pill_proto::JobId;
use tokio::io::{AsyncRead, AsyncReadExt};

use crate::node::Node;

/// Output is sent in pieces of at most this many bytes, gathered for at
/// most `GATHER`.
const PIECE: usize = 16 * 1024;
const GATHER: Duration = Duration::from_millis(60);
/// How long a stopped job has after its SIGTERM before its SIGKILL: enough
/// for its shell's own clean-up (a `trap` that ends what it started on
/// another machine). The node's own stop waits less ([`stop_these`]).
const GRACE: Duration = Duration::from_secs(10);
/// The same once the node itself stops ([`stop_these`]).
const SHUTDOWN_GRACE: Duration = Duration::from_millis(1500);

#[cfg(test)]
thread_local! {
    /// In tests: a shorter [`GRACE`] for the jobs of this thread's runtime.
    static TEST_GRACE: std::cell::Cell<Option<Duration>> = const { std::cell::Cell::new(None) };
}

/// [`GRACE`], or what a test set in its stead.
fn grace() -> Duration {
    #[cfg(test)]
    if let Some(grace) = TEST_GRACE.get() {
        return grace;
    }
    GRACE
}
/// How often a stopped job's group is looked at while it outlives its
/// shell, and how long the kernel has to clear it once it is killed.
#[cfg(unix)]
const GROUP_POLL: Duration = Duration::from_millis(25);
const GROUP_CLEAR: Duration = Duration::from_millis(500);
/// How often the group of a job no one stopped is looked at once its shell is
/// gone, for as long as something still holds its output.
#[cfg(unix)]
const GROUP_WATCH: Duration = Duration::from_secs(1);
/// The least time what a stopped job left in its session has between its
/// SIGTERM and its SIGKILL, however late its shell went ([`reap_session`]):
/// short, as the node's stop has little left by then ([`CUT_FLUSH`]).
#[cfg(unix)]
const SESSION_ASK: Duration = Duration::from_millis(250);
/// How long a stopped job's output is still read once all that was the job's
/// is gone, for what it printed last: less where nothing more comes for
/// [`GATHER`], or it is closed. What still holds it open then is what the job
/// detached (`setsid`), which is no part of it.
#[cfg(unix)]
const LAST_OUTPUT: Duration = Duration::from_millis(250);
/// How nice the session of a job that gives way is to the others on its
/// machine: as `nice -n 10` is to a process beside it, about a tenth of what
/// each of them has while they want it, and all they leave.
#[cfg(unix)]
const LOW_SESSION_NICE: &str = "10";
/// How many times that is asked, and how far apart, where the kernel says to
/// ask again: from any but root it takes one in a tenth of a second in all.
#[cfg(unix)]
const LOWER_TRIES: usize = 20;
#[cfg(unix)]
const LOWER_AGAIN: Duration = Duration::from_millis(110);
/// How much of what a stream first gave is kept: enough for `systemd-run` to
/// say why it started no scope.
const FIRST: usize = 1024;
/// How many stops of jobs not (yet) here are remembered.
const EARLY_MOST: usize = 1024;

/// The signals a job's group is sent. Windows has none: either one ends
/// the job's Job Object ([`signal_group`]).
#[cfg(unix)]
use libc::{SIGKILL, SIGTERM};
#[cfg(windows)]
const SIGTERM: i32 = 15;
#[cfg(windows)]
const SIGKILL: i32 = 9;

/// Where a job is. `shutdown` is why the node stopped, as it said it, where
/// its own stop cut the job ([`stop_all_because`]), never set for one a member
/// stopped first: such a job fails for it, in the words of where the job is as
/// it ends ([`stopped_end`]), its output up to the cut kept, where one a
/// member stopped ends as stopped. The node's stop is noted for either
/// (`node_stop`, `node_stop_at`): it leaves both the same short time.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Run {
    /// Taken, its process not made yet.
    Starting { stopped: bool, shutdown: Option<String>, node_stop: bool },
    /// Its process group while any process is in it: none once it is empty
    /// ([`group_left`]), as its id may be another's from then. When its
    /// SIGTERM was sent once stopped, and when the node itself began to stop.
    Running { group: Option<i32>, stopped_at: Option<tokio::time::Instant>, shutdown: Option<String>, node_stop_at: Option<tokio::time::Instant> },
}

impl Run {
    fn stopped(&self) -> bool {
        matches!(self, Run::Starting { stopped: true, .. } | Run::Running { stopped_at: Some(_), .. })
    }

    fn shutdown(&self) -> Option<&str> {
        match self {
            Run::Starting { shutdown, .. } | Run::Running { shutdown, .. } => shutdown.as_deref(),
        }
    }

    /// It runs now, in `group`: as stopped as it was while it started, its
    /// time from now. Whether it was.
    fn start(&mut self, group: i32) -> bool {
        let now = tokio::time::Instant::now();
        let stopped = self.stopped();
        let node_stop = matches!(self, Run::Starting { node_stop: true, .. });
        let shutdown = self.shutdown().map(str::to_owned);
        *self = Run::Running { group: Some(group), stopped_at: stopped.then_some(now), shutdown, node_stop_at: node_stop.then_some(now) };
        stopped
    }

    /// How it was stopped, once it runs.
    fn stop(&self) -> Option<Stop> {
        match self {
            Run::Running { stopped_at: Some(at), node_stop_at, .. } => Some(Stop { at: *at, node_at: *node_stop_at }),
            _ => None,
        }
    }
}

/// When a running job was stopped, and when the node's own stop came, first
/// or after a member's.
#[derive(Clone, Copy, Debug)]
struct Stop {
    at: tokio::time::Instant,
    node_at: Option<tokio::time::Instant>,
}

impl Stop {
    /// When what is left of the job is killed: its grace after its stop, or
    /// the node's shorter one after the node's, whichever is up first.
    fn kill_at(self) -> tokio::time::Instant {
        let own = self.at + grace();
        self.node_at.map_or(own, |at| own.min(at + SHUTDOWN_GRACE.min(grace())))
    }
}

/// [`Stop::kill_at`] of a stopped job in the table, as it stands: the node's
/// stop may bring it forward while it is waited for, so whoever waits asks
/// again. Now, for one not there or not stopped.
fn kill_at(job: &JobId) -> tokio::time::Instant {
    table().running.get(job).and_then(Run::stop).map_or_else(tokio::time::Instant::now, Stop::kill_at)
}

/// Whether a job in the table still has `group`: false once that is empty, or
/// the job is gone or running anew. Asked, and acted on, under the table's
/// lock, so no group is signalled once it was let go ([`group_left`] says
/// when that is).
fn holds(t: &Table, job: &JobId, group: i32) -> bool {
    matches!(t.running.get(job), Some(Run::Running { group: Some(held), .. }) if *held == group)
}

/// Whether any process is still in a job's group. Once none is seen there,
/// the job lets it go: the group's id may be given to another's then, so it
/// is never looked at nor signalled for this job again.
///
/// It is let go when seen empty, not as it empties. The group of a job no one
/// stopped, its shell gone, is looked at only every [`GROUP_WATCH`]: were it
/// to empty and its id be another group's by the next look, the job would
/// hold on to that one, and a later stop would signal it. For that the pids
/// must wrap around within that second.
#[cfg(unix)]
fn group_left(job: &JobId, group: i32) -> bool {
    let mut t = table();
    if !holds(&t, job, group) {
        return false;
    }
    if group_alive(group) {
        return true;
    }
    if let Some(Run::Running { group, .. }) = t.running.get_mut(job) {
        *group = None;
    }
    false
}

/// How a job that was stopped ends: failed for why the node's stop cut it,
/// if it did ([`Run::shutdown`]), else ended as stopped. One whose process
/// was never made never ran ([`pill_proto::wire::job_stopping_reason`]); one
/// whose was did ([`pill_proto::wire::job_stopped_reason`]), though the stop
/// came while it was being made.
fn stopped_end(run: Option<&Run>, exit_code: Option<i32>) -> JobOutKind {
    match run {
        Some(Run::Starting { shutdown: Some(why), .. }) => JobOutKind::Failed { reason: pill_proto::wire::job_stopping_reason(why) },
        Some(Run::Running { shutdown: Some(why), .. }) => JobOutKind::Failed { reason: pill_proto::wire::job_stopped_reason(why) },
        _ => JobOutKind::Ended { exit_code, stopped: true },
    }
}

#[derive(Default)]
struct Table {
    running: HashMap<JobId, Run>,
    /// Stops of jobs that were not here when they came: a job that comes
    /// after its own stop never runs.
    early: HashSet<JobId>,
    early_order: VecDeque<JobId>,
}

fn table() -> std::sync::MutexGuard<'static, Table> {
    static TABLE: OnceLock<Mutex<Table>> = OnceLock::new();
    TABLE.get_or_init(Mutex::default).lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The folder in the node's own where each run of the node keeps its ledger
/// of the jobs it runs (`<node pid>-<node start>.json`).
pub const LEDGER_DIR: &str = "job-processes";

/// What the ledgers in a node's folder say an earlier run left of its jobs
/// ([`recorded_orphans`]).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct RecordedJobs {
    /// The shells of jobs that had not ended, provably still the ones
    /// recorded: same pid and start time.
    pub pids: Vec<i32>,
    /// Those jobs' process groups (more than 1, never this process's own):
    /// one whose shell is gone only when no process holds the group's pid,
    /// so its members can only be what that group was (a pid is never given
    /// out again while a group holds it).
    pub pgids: Vec<i32>,
    /// Those jobs, each with the session its shell ran in, whatever became
    /// of the shell: the node's own as a rule, so only what also carries the
    /// job's mark there is the job's ([`crate::process::JOB`]).
    pub sessions: Vec<(String, i32)>,
}

/// A process as the ledger names it: its start time tells it apart from an
/// unrelated one that later gets the same pid.
#[cfg(unix)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct LedgerNode {
    pid: i32,
    start: u64,
}

/// One job as recorded at its start.
#[cfg(unix)]
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct LedgerJob {
    job: JobId,
    /// Its shell.
    pid: i32,
    start: u64,
    pgid: i32,
    /// The session it runs in, where that can be told.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sid: Option<i32>,
}

#[cfg(unix)]
#[derive(Debug, serde::Serialize, serde::Deserialize)]
struct LedgerFile {
    node: LedgerNode,
    /// The boot it was written in (Linux): start times count from boot, so
    /// one from an earlier boot names no process running now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    boot_id: Option<String>,
    jobs: Vec<LedgerJob>,
}

/// The folders this process's jobs are recorded in ([`attach_ledger`]), and
/// its jobs that have not ended.
#[cfg(unix)]
#[derive(Default)]
struct LedgerState {
    dirs: Vec<std::path::PathBuf>,
    jobs: Vec<LedgerJob>,
}

/// A lock of its own, held across the ledger's writes so they land in order:
/// never taken with the table's held, nor the table's under it.
#[cfg(unix)]
fn ledger() -> std::sync::MutexGuard<'static, LedgerState> {
    static LEDGER: OnceLock<Mutex<LedgerState>> = OnceLock::new();
    LEDGER.get_or_init(Mutex::default).lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// [`pill_platform::process::os::start_time`], for a pid as the ledger
/// keeps it.
#[cfg(unix)]
pub(crate) fn start_time(pid: i32) -> Option<u64> {
    u32::try_from(pid).ok().and_then(pill_platform::process::os::start_time)
}

/// This boot, as Linux names it; none elsewhere, or unreadable.
#[cfg(unix)]
fn this_boot() -> Option<&'static str> {
    static BOOT: OnceLock<Option<String>> = OnceLock::new();
    BOOT.get_or_init(|| {
        if !cfg!(target_os = "linux") {
            return None;
        }
        std::fs::read_to_string("/proc/sys/kernel/random/boot_id").ok().map(|id| id.trim().to_owned()).filter(|id| !id.is_empty())
    })
    .as_deref()
}

/// This process, as its ledger names it. An `exec` in place (an update)
/// keeps both its pid and its start time.
#[cfg(unix)]
fn this_node() -> Option<LedgerNode> {
    static NODE: OnceLock<Option<LedgerNode>> = OnceLock::new();
    *NODE.get_or_init(|| {
        let pid = std::process::id() as i32;
        start_time(pid).map(|start| LedgerNode { pid, start })
    })
}

#[cfg(unix)]
impl LedgerNode {
    fn file(self) -> String {
        format!("{}-{}.json", self.pid, self.start)
    }

    /// The node a ledger's file (or its half-written `.tmp`) is named for.
    fn of_file(name: &str) -> Option<LedgerNode> {
        let (pid, start) = name.split('.').next()?.split_once('-')?;
        Some(LedgerNode { pid: pid.parse().ok()?, start: start.parse().ok()? })
    }

    /// Whether it is another process than this one, and still runs: its
    /// ledger is its own. One that has ended and only waits for its parent
    /// to take note of it runs no more.
    fn runs_elsewhere(self) -> bool {
        self.pid != std::process::id() as i32 && start_time(self.pid) == Some(self.start) && crate::process::alive(self.pid)
    }
}

#[cfg(unix)]
impl LedgerFile {
    fn of_another_boot(&self) -> bool {
        matches!((self.boot_id.as_deref(), this_boot()), (Some(theirs), Some(ours)) if theirs != ours)
    }
}

/// Writes this process's ledger in each folder it is recorded in, or, with
/// no job left, removes it.
#[cfg(unix)]
fn write_ledger(state: &LedgerState) {
    if state.dirs.is_empty() {
        return;
    }
    let Some(node) = this_node() else {
        tracing::warn!("the node's own start time can't be read, so its jobs are not recorded");
        return;
    };
    let file = LedgerFile { node, boot_id: this_boot().map(str::to_owned), jobs: state.jobs.clone() };
    for (at, dir) in state.dirs.iter().enumerate() {
        if state.dirs[..at].contains(dir) {
            continue;
        }
        let path = dir.join(LEDGER_DIR).join(node.file());
        if let Err(err) = write_ledger_file(&path, &file) {
            tracing::warn!(path = %path.display(), error = %err, "the node's jobs could not be recorded");
        }
    }
}

/// In one step, so never read half written. Not synced: a power loss ends
/// every job anyway.
#[cfg(unix)]
fn write_ledger_file(path: &std::path::Path, file: &LedgerFile) -> std::io::Result<()> {
    if file.jobs.is_empty() {
        return match std::fs::remove_file(path) {
            Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(err),
            _ => Ok(()),
        };
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut temp = path.as_os_str().to_owned();
    temp.push(".tmp");
    let temp = std::path::PathBuf::from(temp);
    let written = std::fs::write(&temp, serde_json::to_vec(file)?).and_then(|()| std::fs::rename(&temp, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    written
}

/// Records a job whose shell, `pid`, leads its group in the session `sid`,
/// before the shell is waited for.
#[cfg(unix)]
fn record_job(job: &JobId, pid: i32, sid: Option<i32>) {
    let Some(start) = start_time(pid).filter(|_| pid > 1) else {
        tracing::warn!(job = %job, pid, "a job's start time can't be read, so it is not recorded");
        return;
    };
    let mut state = ledger();
    state.jobs.retain(|recorded| recorded.pid != pid);
    state.jobs.push(LedgerJob { job: job.clone(), pid, start, pgid: pid, sid });
    write_ledger(&state);
}

/// Takes a job that has ended out of the ledger: only from [`end_job_with`],
/// never as its shell exits (what it started may still be in its group) nor
/// as its task is dropped (the node's next start stops what is left of it).
/// By its shell's `pid` too: the same job may be running anew by now.
#[cfg(unix)]
fn forget_job(job: &JobId, pid: i32) {
    let mut state = ledger();
    let before = state.jobs.len();
    state.jobs.retain(|recorded| recorded.job != *job || recorded.pid != pid);
    if state.jobs.len() != before {
        write_ledger(&state);
    }
}

/// Windows: a job ends with its Job Object, whatever becomes of the node.
#[cfg(not(unix))]
fn forget_job(_job: &JobId, _pid: i32) {}

/// The ledgers in a node's folder, each with its path; one that cannot be
/// read whole has none.
#[cfg(unix)]
fn ledgers_in(data_dir: &std::path::Path) -> Vec<(std::path::PathBuf, Option<LedgerFile>)> {
    let Ok(entries) = std::fs::read_dir(data_dir.join(LEDGER_DIR)) else { return Vec::new() };
    let paths = entries.flatten().map(|entry| entry.path()).filter(|path| path.extension().is_some_and(|ext| ext == "json"));
    paths
        .map(|path| {
            let file = std::fs::read(&path).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok());
            (path, file)
        })
        .collect()
}

/// What earlier runs of the node on `data_dir` left of jobs that had not
/// ended. Read only: no ledger is changed, nothing is signalled.
///
/// For the node's start, before it takes any job: a ledger of this very
/// process is then an earlier run's too, since an update's `exec` in place
/// keeps the pid and start time. One of a node that still runs is left to
/// it, and one from an earlier boot names nothing.
#[cfg(unix)]
pub fn recorded_orphans(data_dir: &std::path::Path) -> RecordedJobs {
    // SAFETY: getpgid(0) only reads this process's own group.
    let ours = unsafe { libc::getpgid(0) };
    let mut found = RecordedJobs::default();
    for file in ledgers_in(data_dir).into_iter().filter_map(|(_, file)| file) {
        if file.of_another_boot() || file.node.runs_elsewhere() {
            continue;
        }
        for job in file.jobs.iter().filter(|job| job.pid > 1) {
            if let Some(sid) = job.sid.filter(|sid| *sid > 0) {
                found.sessions.push((job.job.as_str().to_owned(), sid));
            }
            let now = start_time(job.pid);
            let live = now == Some(job.start);
            if live {
                found.pids.push(job.pid);
            }
            // With another process at its pid, neither: the group is that
            // one's by now.
            let leader_gone = if job.pgid == job.pid { now.is_none() } else { start_time(job.pgid).is_none() };
            if job.pgid > 1 && job.pgid != ours && (live || leader_gone) {
                found.pgids.push(job.pgid);
            }
        }
    }
    for pids in [&mut found.pids, &mut found.pgids] {
        pids.sort_unstable();
        pids.dedup();
    }
    found.sessions.sort_unstable();
    found.sessions.dedup();
    found
}

/// Windows keeps no ledger: a job ends with its Job Object, whatever becomes
/// of the node.
#[cfg(not(unix))]
pub fn recorded_orphans(_data_dir: &std::path::Path) -> RecordedJobs {
    RecordedJobs::default()
}

/// While held, this process's jobs are recorded in the node's folder.
#[must_use]
pub struct LedgerAttachment {
    #[cfg(unix)]
    dir: std::path::PathBuf,
}

/// Records this process's jobs in `data_dir` from now on, and removes the
/// ledgers earlier runs left there: call it once what they name is stopped
/// ([`crate::process::stop_orphans`]). That of a node that still runs is
/// left alone.
#[cfg(unix)]
pub fn attach_ledger(data_dir: &std::path::Path) -> LedgerAttachment {
    let me = std::process::id() as i32;
    let mut state = ledger();
    for (path, file) in ledgers_in(data_dir) {
        let stale = match &file {
            None => true,
            Some(file) if file.of_another_boot() => true,
            // This very process's, before its `exec`: written anew below if
            // it has jobs by now.
            Some(file) if file.node.pid == me => state.jobs.is_empty() || Some(file.node) != this_node(),
            Some(file) => !file.node.runs_elsewhere(),
        };
        if stale {
            remove_stale(&path);
        }
    }
    // What a node that ended while writing one left of it.
    for entry in std::fs::read_dir(data_dir.join(LEDGER_DIR)).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.ends_with(".tmp") && !LedgerNode::of_file(&name).is_some_and(LedgerNode::runs_elsewhere) {
            remove_stale(&entry.path());
        }
    }
    let dir = data_dir.to_path_buf();
    state.dirs.push(dir.clone());
    if !state.jobs.is_empty() {
        write_ledger(&state);
    }
    LedgerAttachment { dir }
}

#[cfg(unix)]
fn remove_stale(path: &std::path::Path) {
    if let Err(err) = std::fs::remove_file(path) {
        tracing::warn!(path = %path.display(), error = %err, "an earlier run's record of its jobs could not be removed");
    }
}

/// Windows keeps no ledger ([`recorded_orphans`]).
#[cfg(not(unix))]
pub fn attach_ledger(_data_dir: &std::path::Path) -> LedgerAttachment {
    LedgerAttachment {}
}

/// Its ledger stays while any job in it has not ended, for the node's next
/// start to stop what is left.
#[cfg(unix)]
impl Drop for LedgerAttachment {
    fn drop(&mut self) {
        let mut state = ledger();
        if let Some(at) = state.dirs.iter().position(|dir| *dir == self.dir) {
            state.dirs.remove(at);
        }
        if state.jobs.is_empty()
            && !state.dirs.contains(&self.dir)
            && let Some(node) = this_node()
        {
            let _ = std::fs::remove_file(self.dir.join(LEDGER_DIR).join(node.file()));
        }
    }
}

/// How many jobs are taken and not ended: an update's drain waits for
/// them as it waits for turns ([`crate::update::drain_counting`]).
pub fn running_count() -> usize {
    table().running.len()
}

/// The jobs taken and not ended.
pub fn running_ids() -> Vec<JobId> {
    let mut ids: Vec<JobId> = table().running.keys().cloned().collect();
    ids.sort();
    ids
}

/// The jobs a hello names: those taken and not ended, and those whose
/// frames (how one ended, most of all) still wait for the line. A job
/// that ended while the hub was away is not lost to it: its end follows
/// the welcome. The table is read first: a job leaves it only once its
/// end is in `waiting`, so none falls between the two.
pub fn hello_ids(waiting: impl FnOnce() -> Vec<JobId>) -> Vec<JobId> {
    let mut ids = running_ids();
    ids.extend(waiting());
    ids.sort();
    ids.dedup();
    ids
}

/// Where a job's output goes: the hub, through the node's link.
pub trait Sink: Send + Sync + 'static {
    fn send(&self, out: JobOut);
}

impl Sink for Arc<Node> {
    fn send(&self, out: JobOut) {
        self.link.job(out);
    }
}

fn failed(job: JobId, reason: &str) -> JobOut {
    JobOut { job, out: JobOutKind::Failed { reason: reason.to_owned() } }
}

/// Why a job the hub sends now is refused before it is taken, if it is,
/// in words the hub knows to send it again by once the node is back
/// ([`pill_proto::wire::is_node_shutdown_job_failure`]): any job while the
/// node is stopping (`closing`, for `stop_why`), as it never ran; and while
/// it drains for an update, a remote command (`remote`: a job on another
/// machine than its thread's own), which would hold the drain up or be cut
/// by the restart, saying how the drain stands (`drain`,
/// [`crate::update::draining_detail`]; empty: nothing more to say). Any other
/// job still runs while it drains: the hub's own (bringing back or packing a
/// sandbox's files, a clean-up), a member's (Play, a terminal's) and a
/// thread's `job_start` on its own machine, named or not. The drain waits for
/// those that come before it ends ([`running_count`]); one that comes after, as the
/// binary is swapped, is taken and cut by the restart.
pub fn arrival_refusal(closing: bool, draining: bool, remote: bool, stop_why: impl FnOnce() -> String, drain: impl FnOnce() -> String) -> Option<String> {
    if closing {
        Some(pill_proto::wire::job_stopping_reason(&stop_why()))
    } else if draining && remote {
        Some(pill_proto::wire::job_draining_reason(&drain()))
    } else {
        None
    }
}

/// Why a job for a thread in an Isolated VM is refused.
pub const ISOLATED: &str = "Commands for this thread run only in its Isolated VM";

/// Why a job for a thread under one in an Isolated VM is refused, or where
/// whether it is cannot be told.
pub const UNDER_ISOLATED: &str = "This thread is under one in an Isolated VM, or this machine can't tell, so its commands never run on the machine";

/// Why a job is refused before it runs, if it is: never on the machine
/// for a thread whose commands run in its VM. The hub says so, and so does
/// the VM the thread has here, or, for a job of its own, that it is kept in
/// one though it has none now; any is enough. A remote command's thread is on
/// another machine: that it was kept in here says how it last ran here, not
/// how it runs now, which the hub knows. The threads above a job's own thread
/// are looked at once it is taken ([`Folders::kept_off`]).
pub fn refusal(order: &RunJob, vm: &crate::vm::VmManager) -> Option<&'static str> {
    let thread = order.thread.as_str();
    (order.isolated || (!order.remote && vm.is_kept_in(thread)) || vm.id_for(thread).is_some()).then_some(ISOLATED)
}

/// Why a remote command is refused while the member has remote commands
/// off on this machine, as the hub last said (`Settings::remote_commands`).
pub const REMOTE_OFF: &str = "Remote commands are off on this machine, so it never ran";

/// Why a remote command, or one naming a folder, may not run: its folder is
/// not one on this machine.
pub fn folder_missing(path: &std::path::Path) -> String {
    format!("Folder not found on this machine: {}", path.display())
}

/// The folder a job names (`RunJob::folder`), or for a remote command naming
/// none the machine's `home`, as a path, without looking at the disk: `~`
/// and `~/...` under `home` (one `~/` taken off, no more), an absolute path
/// as it is. None for a thread's own job naming none (it runs in the
/// thread's folder). A relative path, one holding a NUL, or `~` with no
/// home known, is refused in plain words.
pub fn job_folder_path(folder: Option<&str>, remote: bool, home: Option<&std::path::Path>) -> Result<Option<std::path::PathBuf>, String> {
    let no_home = || "This machine has no home folder to run it in".to_owned();
    let path = match folder.map(str::trim) {
        None if !remote => return Ok(None),
        None => home.ok_or_else(no_home)?.to_path_buf(),
        Some(f) if f.contains('\0') => return Err("A job's folder can't hold a NUL character".into()),
        Some("~") => home.ok_or_else(no_home)?.to_path_buf(),
        Some(f) => match f.strip_prefix("~/") {
            Some(under) => home.ok_or_else(no_home)?.join(under),
            None if f.starts_with('/') => std::path::PathBuf::from(f),
            None => return Err(format!("A job's folder is absolute or under ~, not `{f}`")),
        },
    };
    Ok(Some(path))
}

/// [`job_folder_path`], and the folder there on this machine: one that is
/// not a folder here is refused ([`folder_missing`]). It looks at the disk,
/// so it is called off the runtime's threads.
pub fn job_folder(folder: Option<&str>, remote: bool, home: Option<&std::path::Path>) -> Result<Option<std::path::PathBuf>, String> {
    let path = job_folder_path(folder, remote, home)?;
    if let Some(path) = &path
        && !path.is_dir()
    {
        return Err(folder_missing(path));
    }
    Ok(path)
}

/// The machine's home folder, as the node runs.
fn home() -> Option<std::path::PathBuf> {
    std::env::var_os("HOME").filter(|home| !home.is_empty()).map(std::path::PathBuf::from)
}

/// Where a job finds the folder its thread works in: the node's store.
pub trait Folders: Send + Sync + Clone + 'static {
    fn store(&self) -> &crate::store::Store;

    /// Whether nothing of `thread` runs on this machine: it, or a thread
    /// above it, runs in an Isolated VM, or that cannot be told. Reads the
    /// store: never on the runtime's own threads.
    fn kept_off(&self, thread: &pill_proto::ThreadId) -> bool;

    /// [`Folders::kept_off`] with the threads above it read from memory, never
    /// from the store, so never a wait on it. Each one's VM is still looked at
    /// now, as [`refusal`] looks: those here, and the mark of one kept in
    /// ([`crate::vm::VmManager::is_kept_in`]), a synchronous `lstat` for each
    /// thread in the line. `None` where memory does not know the thread or one
    /// above it, which says nothing of whether it may run here.
    fn kept_off_cached(&self, thread: &pill_proto::ThreadId) -> Option<bool>;
}

impl Folders for Arc<Node> {
    fn store(&self) -> &crate::store::Store {
        Node::store(self)
    }

    fn kept_off(&self, thread: &pill_proto::ThreadId) -> bool {
        self.shared.isolated_or_under_isolated(thread).unwrap_or(true)
    }

    fn kept_off_cached(&self, thread: &pill_proto::ThreadId) -> Option<bool> {
        self.shared.isolated_or_under_isolated_cached(thread)
    }
}

/// [`Folders::kept_off`]: from memory where it knows, so a job never waits on
/// a busy store, else from the store, off the runtime's own threads; a look
/// that stopped tells nothing, and the thread is kept off.
async fn kept_off<F: Folders>(folders: &F, thread: &pill_proto::ThreadId) -> bool {
    if let Some(kept) = folders.kept_off_cached(thread) {
        return kept;
    }
    let (folders, thread) = (folders.clone(), thread.clone());
    tokio::task::spawn_blocking(move || folders.kept_off(&thread)).await.unwrap_or(true)
}

/// Runs a job for one of the node's threads. Never waits on the store: the
/// job is taken here, at once, so a stop right behind it finds it; the
/// folder its thread works in is looked up after, beside the line.
pub fn run(node: &Arc<Node>, order: RunJob) {
    if let Some(why) = refusal(&order, &node.shared.vm) {
        return node.send(failed(order.job, why));
    }
    // A remote command runs only while the member has them on here, as the
    // hub last said: one sent before word that they are off never runs.
    if order.remote && !node.shared.raw_settings().remote_commands {
        return node.send(failed(order.job, REMOTE_OFF));
    }
    // A remote command's thread is not on this machine: none of its
    // folders in the node's state are given it.
    let mut env = if order.remote { Vec::new() } else { state_env(&node.shared.config.data, &order.thread) };
    match given_env(order.env) {
        Ok(given) => env.extend(given),
        Err(why) => return node.send(failed(order.job, why)),
    }
    match job_folder_path(order.folder.as_deref(), order.remote, home().as_deref()) {
        // A thread's own job given a folder runs only for a thread that is
        // on this machine (as one in its own folder does); a remote one is
        // for a thread elsewhere.
        Ok(Some(folder)) => {
            let own = (!order.remote).then_some(order.thread);
            run_in_folder(node.clone(), node.clone(), order.job, own, order.command, folder, env);
        }
        Ok(None) => run_in_thread(node.clone(), node.clone(), order.job, order.thread, order.command, env),
        Err(why) => node.send(failed(order.job, &why)),
    }
}

/// What the node itself gives each job it runs for `thread`, from its
/// folder `data`: the thread's own folder in its state
/// ([`pill_proto::sandbox_jobs::THREAD_STATE_VAR`]), and its own folder for
/// the archives packed for its sandboxes, beside the node's `threads`
/// rather than in it ([`pill_proto::sandbox_jobs::SANDBOX_PACKS_VAR`],
/// `<data>/sandbox-packs/<thread>`): never inside the folder the thread
/// works in, nor one a Git working tree kept in its own folder could take
/// up, and read back for that thread alone (`crate::files`); and, but on
/// Windows, the node's own program, which packs them
/// ([`pill_proto::sandbox_jobs::SANDBOX_PACKER_VAR`]).
pub fn state_env(data: &std::path::Path, thread: &pill_proto::ThreadId) -> Vec<(String, String)> {
    use pill_proto::sandbox_jobs::{SANDBOX_PACKS_DIR, SANDBOX_PACKS_VAR, THREAD_STATE_VAR};
    let data = std::path::absolute(data).unwrap_or_else(|_| data.to_path_buf());
    let own = data.join("threads").join(thread.as_str());
    let packs = data.join(SANDBOX_PACKS_DIR).join(thread.as_str());
    vec![
        (THREAD_STATE_VAR.to_owned(), own.to_string_lossy().into_owned()),
        (SANDBOX_PACKS_VAR.to_owned(), packs.to_string_lossy().into_owned()),
        #[cfg(unix)]
        (pill_proto::sandbox_jobs::SANDBOX_PACKER_VAR.to_owned(), crate::sandbox_pack::program().to_string_lossy().into_owned()),
    ]
}

/// Why a job is refused an environment the hub gave it that no program may
/// have (a name a shell or loader reads, one of pill.dev's own, a NUL).
pub const ENV_REFUSED: &str = "The hub gave this job an environment no program may have, so it never ran";

/// The kept secrets the hub gave a job (`RunJob::env`), each under its
/// variable's name, added to the command's environment and nowhere else:
/// never written to disk or a log. Their names are checked again as the
/// record checks them (`PILL_` among those refused, so none takes the
/// place of what the node sets itself), and no value holds a NUL.
pub fn given_env(env: std::collections::BTreeMap<String, String>) -> Result<Vec<(String, String)>, &'static str> {
    if env.is_empty() {
        return Ok(Vec::new());
    }
    let names: Vec<String> = env.keys().cloned().collect();
    if pill_proto::validate_env_keys(&names).is_err() || env.values().any(|value| value.contains('\0')) {
        return Err(ENV_REFUSED);
    }
    Ok(env.into_iter().collect())
}

/// As [`run`], once refused or not: taken now, and run in the folder
/// `thread` works in once it is looked up, from memory when it can be,
/// else from the file, off the runtime's own threads; as the threads above
/// it are ([`Folders::kept_off_cached`], [`Folders::kept_off`]).
pub fn run_in_thread<S: Sink + Clone, F: Folders>(sink: S, folders: F, job: JobId, thread: pill_proto::ThreadId, command: String, env: Vec<(String, String)>) {
    if !claim(&sink, &job) {
        return;
    }
    tokio::spawn(async move {
        if kept_off(&folders, &thread).await {
            return give_up(&sink, &job, UNDER_ISOLATED);
        }
        let folder = match folders.store().thread_folder_cached(&thread) {
            Some(folder) => Ok(Some(folder)),
            None => {
                let (folders, thread) = (folders.clone(), thread.clone());
                tokio::task::spawn_blocking(move || folders.store().thread_folder(&thread)).await.unwrap_or_else(|err| Err(anyhow::anyhow!("the look stopped: {err}")))
            }
        };
        let folder = match folder {
            Ok(Some(folder)) => folder,
            Ok(None) => return give_up(&sink, &job, "This thread isn't on that machine"),
            Err(err) => {
                tracing::warn!(job = %job, error = %err, "a job's thread could not be read");
                return give_up(&sink, &job, "The machine couldn't read this thread");
            }
        };
        run_claimed(sink, job, command, folder.into(), env).await;
    });
}

/// Runs a job in the folder it names (`folder`, made a path by
/// [`job_folder_path`]): taken at once, as [`run_in_thread`] takes one; then,
/// off the runtime's threads, the folder looked for on this machine (one
/// not here gives up, [`folder_missing`]) and, for a thread's own job
/// (`own`), the thread looked for here too (one not on this machine gives
/// up as [`run_in_thread`] does).
pub fn run_in_folder<S: Sink + Clone, F: Folders>(sink: S, folders: F, job: JobId, own: Option<pill_proto::ThreadId>, command: String, folder: std::path::PathBuf, env: Vec<(String, String)>) {
    if !claim(&sink, &job) {
        return;
    }
    tokio::spawn(async move {
        if let Some(thread) = own {
            if kept_off(&folders, &thread).await {
                return give_up(&sink, &job, UNDER_ISOLATED);
            }
            let here = match folders.store().thread_folder_cached(&thread) {
                Some(_) => Ok(true),
                None => {
                    let folders = folders.clone();
                    tokio::task::spawn_blocking(move || folders.store().thread_folder(&thread).map(|f| f.is_some())).await.unwrap_or_else(|err| Err(anyhow::anyhow!("the look stopped: {err}")))
                }
            };
            match here {
                Ok(true) => {}
                Ok(false) => return give_up(&sink, &job, "This thread isn't on that machine"),
                Err(err) => {
                    tracing::warn!(job = %job, error = %err, "a job's thread could not be read");
                    return give_up(&sink, &job, "The machine couldn't read this thread");
                }
            }
        }
        let look = folder.clone();
        let is_dir = tokio::task::spawn_blocking(move || look.is_dir()).await.unwrap_or(false);
        if !is_dir {
            return give_up(&sink, &job, &folder_missing(&folder));
        }
        run_claimed(sink, job, command, folder, env).await;
    });
}

/// Runs `command` in `folder`, telling `sink` how it goes.
pub fn spawn<S: Sink + Clone>(sink: S, job: JobId, command: String, folder: std::path::PathBuf) {
    spawn_with(sink, job, command, folder, Vec::new());
}

/// As [`spawn`], with `env` added to the command's environment.
pub fn spawn_with<S: Sink + Clone>(sink: S, job: JobId, command: String, folder: std::path::PathBuf, env: Vec<(String, String)>) {
    if !claim(&sink, &job) {
        return;
    }
    tokio::spawn(run_claimed(sink, job, command, folder, env));
}

/// Takes a job into the table, unless it was stopped before it came (then
/// its end is said and it never runs) or is here already (one run of a
/// job, however often it is asked: taken under the same lock as the look).
/// Whether it was taken.
fn claim<S: Sink>(sink: &S, job: &JobId) -> bool {
    let mut t = table();
    if t.early.remove(job) {
        t.early_order.retain(|j| j != job);
        drop(t);
        sink.send(JobOut { job: job.clone(), out: JobOutKind::Ended { exit_code: None, stopped: true } });
        return false;
    }
    if t.running.contains_key(job) {
        return false;
    }
    t.running.insert(job.clone(), Run::Starting { stopped: false, shutdown: None, node_stop: false });
    true
}

/// A job taken that does not run: ended as stopped if a stop came for it
/// (failed for why, if the node's stop cut it), else failed for `why`.
/// Handed to the line before it leaves the table, under the table's lock,
/// so a hello made at any moment names it.
fn give_up<S: Sink>(sink: &S, job: &JobId, why: &str) {
    let mut t = table();
    let run = t.running.get(job);
    let out = if run.is_some_and(Run::stopped) { stopped_end(run, None) } else { JobOutKind::Failed { reason: why.into() } };
    sink.send(JobOut { job: job.clone(), out });
    t.running.remove(job);
}

/// Runs a job taken into the table ([`claim`]) to its end.
async fn run_claimed<S: Sink + Clone>(sink: S, job: JobId, command: String, folder: std::path::PathBuf, env: Vec<(String, String)>) {
    if !folder.is_dir() {
        return give_up(&sink, &job, "This thread's folder isn't on its machine any more");
    }
    // Stopped while it was taken and looked up: its process is never made.
    {
        let mut t = table();
        let run = t.running.get(&job);
        if run.is_some_and(Run::stopped) {
            sink.send(JobOut { job: job.clone(), out: stopped_end(run, None) });
            t.running.remove(&job);
            return;
        }
    }
    run_spawned(sink, job, command, folder, env).await;
}

/// Lowers the share of the processors the session `sid` has, one of a job of
/// ours not yet waited for (so its id is no other's). Linux may share them
/// out by session first, then within each (`sched_autogroup_enabled`), where
/// a `nice` inside one takes nothing from it for another. Without that file,
/// or refused, the session is left as it is. Where the `cpu` controller is
/// enabled for the node's cgroup (as it may be for a systemd service), the
/// kernel goes by cgroups and this is unused; in any other cgroup it counts.
#[cfg(unix)]
async fn lower_session(sid: i32) {
    let file = format!("/proc/{sid}/autogroup");
    for _ in 0..LOWER_TRIES {
        match std::fs::write(&file, LOW_SESSION_NICE) {
            Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => tokio::time::sleep(LOWER_AGAIN).await,
            Err(err) => return tracing::debug!(error = %err, "a job's session keeps its share of the processors"),
            Ok(()) => return,
        }
    }
    tracing::debug!(tries = LOWER_TRIES, "a job's session keeps its share of the processors: the kernel said to ask again each time");
}

/// Unix: `sh -c` as the leader of a process group of its own, run to its
/// end, and its group with it once stopped. One that gives way
/// ([`pill_proto::sandbox_jobs::gives_way`]) leads a session of its own too
/// on Linux, lowered as a whole ([`lower_session`]).
#[cfg(unix)]
async fn run_spawned<S: Sink + Clone>(sink: S, job: JobId, command: String, folder: std::path::PathBuf, env: Vec<(String, String)>) {
    let low = cfg!(target_os = "linux") && pill_proto::sandbox_jobs::gives_way(&command);
    // Out of the node's own unit where it is a systemd service's, in place:
    // the same pid, group, streams and environment either way.
    let (spawned, scope) = crate::systemd_scope::start_job(&env, |scope| {
        const SHELL: &str = "/bin/sh";
        let mut cmd = match scope {
            Some(scope) => scope.command(job.as_str(), SHELL),
            None => tokio::process::Command::new(SHELL),
        };
        cmd.arg("-c").arg(&command).current_dir(&folder).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
        // No colour is forced, by the node or by what it was started with:
        // every command in the job has these, and one that prints into a
        // pipe (`gh ... | jq`) must stay readable there. `env`, set last,
        // would still win, but is no way for a caller to ask for colour:
        // `RunJob::env` carries only the job's secrets, and `job_start` takes
        // no other variables. A command that wants colour exports it itself.
        // Nothing waits for a person to type.
        cmd.env_remove("CLICOLOR_FORCE").env_remove("FORCE_COLOR").env("GIT_TERMINAL_PROMPT", "0").env(crate::process::JOB, job.as_str());
        // The shell's own libraries are looked for before the command's first
        // word: never in the folder, whose writer may have put some there.
        for (var, kept) in pill_git_confine::loader_vars() {
            match kept {
                Some(kept) => cmd.env(var, kept),
                None => cmd.env_remove(var),
            };
        }
        cmd.envs(env.iter().map(|(name, value)| (name, value)));
        if low {
            // Its pid is its group's id too then, as with a group alone, and
            // its session's: a stop, the ledger and the next start's sweep
            // look for what is left of it there.
            // SAFETY: `setsid` is async-signal-safe, and touches no memory.
            unsafe { cmd.pre_exec(|| if libc::setsid() < 0 { Err(std::io::Error::last_os_error()) } else { Ok(()) }) };
        } else {
            cmd.process_group(0);
        }
        cmd.spawn()
    });
    let mut child = match spawned {
        Ok(child) => child,
        Err(err) => {
            tracing::warn!(job = %job, error = %err, "a job could not be started");
            return give_up(&sink, &job, "The command couldn't be started");
        }
    };
    let began = std::time::Instant::now();
    let group = child.id().map(|p| p as i32).unwrap_or(0);
    // Before it is waited for, so even one that has ended already still has
    // its session and its start time to be told by. On macOS `getsid` says
    // ESRCH of a child that exited and is not waited for yet, so then the
    // node's own: there the shell begins none, and always inherits it. One
    // that gives way began its own, named as its group is.
    let sid = child.id().and_then(crate::process::sid_of).or_else(|| if low { (group > 0).then_some(group) } else { crate::process::sid_of(std::process::id()) });
    record_job(&job, group, sid);
    // A stop that came while it started ends it now.
    let stopped = {
        let mut t = table();
        match t.running.get_mut(&job) {
            Some(run) => run.start(group),
            None => {
                t.running.insert(job.clone(), Run::Running { group: Some(group), stopped_at: Some(tokio::time::Instant::now()), shutdown: None, node_stop_at: None });
                true
            }
        }
    };
    if stopped {
        end_group(job.clone(), group);
    } else {
        sink.send(JobOut { job: job.clone(), out: JobOutKind::Started });
    }
    let (let_go, letting_go) = tokio::sync::watch::channel(None);
    let out = child.stdout.take().map(|o| read_out(sink.clone(), job.clone(), JobStream::Stdout, o, letting_go.clone()));
    let err = child.stderr.take().map(|e| read_out(sink.clone(), job.clone(), JobStream::Stderr, e, letting_go));
    let lowered = async {
        if low {
            lower_session(group).await;
        }
        std::future::pending().await
    };
    let status = tokio::select! {
        biased;
        never = lowered => never,
        status = child.wait() => status,
    };
    let ran = began.elapsed();
    // What it first said on stderr, once all it printed is handed over.
    let pumps = async {
        if let Some(out) = out {
            let _ = out.await;
        }
        match err {
            Some(err) => err.await.unwrap_or_default(),
            None => String::new(),
        }
    };
    tokio::pin!(pumps);
    // From the moment its shell is gone, its group may empty, and is let go
    // at the next look ([`GROUP_WATCH`]) that finds it so, though what the
    // job detached holds its output for hours.
    let emptied = async {
        while group_left(&job, group) {
            tokio::time::sleep(GROUP_WATCH).await;
        }
        std::future::pending().await
    };
    // Stopped, its shell may be gone while what it started lives on, in its
    // group or in one of its own in its session (`timeout`): with the job's
    // output held open, so it is reaped before that is read to its end, or
    // with its output elsewhere (a pack's `tar` writing to a pipe of its own
    // and to a file). The job stays in the table (and the ledger) either way
    // until what is left has been reaped. Then only what it detached can
    // still hold its output, which it does not wait for.
    let said = tokio::select! {
        biased;
        never = emptied => never,
        said = &mut pumps => Some(said),
        () = until_stopped(&job) => {
            reap(&job, group, sid).await;
            let_go.send_replace(Some(tokio::time::Instant::now() + LAST_OUTPUT));
            pumps.await;
            None
        }
    };
    if !end_job(&sink, &job, group, &status, said.is_some()) {
        reap(&job, group, sid).await;
        end_job(&sink, &job, group, &status, false);
    } else if let (Some(said), Some(scope), Ok(status)) = (said, scope, &status) {
        // It ended by itself. How one that was stopped ended says nothing of
        // the scope, so jobs all stopped before `systemd-run` gives up on a
        // manager that does not answer leave scopes on (a known limit:
        // `crate::systemd_scope`).
        scope.ended(status.code(), ran, &said);
    }
}

/// Told of every stop, for [`until_stopped`].
#[cfg(unix)]
static STOPS: tokio::sync::Notify = tokio::sync::Notify::const_new();

/// Waits for a running job to be stopped; for ever if it never is.
#[cfg(unix)]
async fn until_stopped(job: &JobId) {
    loop {
        // Before the look: a stop right after it is still told of.
        let told = STOPS.notified();
        let stopped = table().running.get(job).and_then(Run::stop).is_some();
        if stopped {
            return;
        }
        told.await;
    }
}

/// Windows: the user's shell ([`windows_shell_for`]) as the leader of a Job
/// Object of its own, joined at creation, kill-on-close
/// (`crate::process::spawn_tree`), so nothing it starts escapes. Its group
/// is its leader's process id, kept from reuse while the tree is held
/// here. A stop ([`signal_group`], through [`stop`], [`end_group`] or
/// [`stop_these`]) cuts it: the whole Job is terminated at once and
/// reaped, and the output printed up to the cut is read to its end and
/// handed over before how it ended, as on Unix. A Job ends with its
/// leader, so nothing outlives the shell ([`group_alive`] is never true).
#[cfg(windows)]
async fn run_spawned<S: Sink + Clone>(sink: S, job: JobId, command: String, folder: std::path::PathBuf, env: Vec<(String, String)>) {
    use crate::process::{AsyncProcessTree, LaunchSpec, ProcessTree, StdioSpec};
    let (program, args) = windows_shell_for(&command, |name| std::env::var_os(name), |path| path.is_file());
    // No colour is forced, by the node or by what it was started with, so
    // what a command prints into a pipe stays readable there. `env`, set
    // last, would still win, but is no way for a caller to ask for colour:
    // `RunJob::env` carries only the job's secrets, and `job_start` takes no
    // other variables. A command that wants colour sets it itself. Nothing
    // waits for a person to type.
    let spec = LaunchSpec::new(program)
        .args(args)
        .current_dir(&folder)
        .stdin(StdioSpec::Null)
        .stdout(StdioSpec::Piped)
        .stderr(StdioSpec::Piped)
        .env_remove("CLICOLOR_FORCE")
        .env_remove("FORCE_COLOR")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env(crate::process::JOB, job.as_str())
        .envs(env);
    let mut tree = match crate::process::spawn_tree(spec) {
        Ok(tree) => tree,
        Err(err) => {
            tracing::warn!(job = %job, error = %err, "a job could not be started");
            return give_up(&sink, &job, "The command couldn't be started");
        }
    };
    let group = i32::try_from(tree.id()).unwrap_or(0);
    let (cut, mut cut_seen) = tokio::sync::watch::channel(false);
    // Its cut leaves `cuts` however this ends (a panic, an abort), and
    // before the tree, which keeps its process id from reuse, is dropped.
    let cut_entry = CutEntry(group);
    // A stop that came while it started ends it now. Its cut is there
    // before it is in the table as running, so no stop misses it.
    let stopped = {
        let mut t = table();
        cuts().insert(group, cut);
        match t.running.get_mut(&job) {
            Some(run) => run.start(group),
            None => {
                t.running.insert(job.clone(), Run::Running { group: Some(group), stopped_at: Some(tokio::time::Instant::now()), shutdown: None, node_stop_at: None });
                true
            }
        }
    };
    if stopped {
        end_group(job.clone(), group);
    } else {
        sink.send(JobOut { job: job.clone(), out: JobOutKind::Started });
    }
    // Never let go of early: nothing outlives the Job to hold them.
    let (_let_go, letting_go) = tokio::sync::watch::channel(None);
    let out = tree.take_async_stdout().ok().flatten().map(|o| read_out(sink.clone(), job.clone(), JobStream::Stdout, o, letting_go.clone()));
    let err = tree.take_async_stderr().ok().flatten().map(|e| read_out(sink.clone(), job.clone(), JobStream::Stderr, e, letting_go));
    // The cut is seen as nothing more (its value's guard is never held
    // across the termination's wait, which would keep the task off other
    // threads). One whose sender went never comes.
    let cut_now = async move {
        if cut_seen.wait_for(|cut| *cut).await.is_err() {
            std::future::pending::<()>().await;
        }
    };
    let (status, cut) = tokio::select! {
        status = tree.exited() => (status, false),
        () = cut_now => (tree.terminate_within(Duration::ZERO, GROUP_CLEAR).await, true),
    };
    // Every process that held its pipes is gone with its Job: they end.
    for pump in [out, err].into_iter().flatten() {
        let _ = pump.await;
    }
    // Its exit code's bits, as Windows gave them; none for one cut, as on
    // Unix for one its SIGTERM ended (the code is the terminator's, not the
    // command's).
    let code = match &status {
        Ok(_) if cut => Ok(None),
        Ok(status) => Ok(Some(status.code().unwrap_or(1))),
        Err(err) => Err(err),
    };
    end_job_with(&sink, &job, group, code, true);
    drop(cut_entry);
}

/// Windows: a running job's entry in [`cuts`], removed when dropped.
#[cfg(windows)]
struct CutEntry(i32);

#[cfg(windows)]
impl Drop for CutEntry {
    fn drop(&mut self) {
        cuts().remove(&self.0);
    }
}

/// Windows: each running job's cut, by its group (its leader's process id).
/// Locked after the table where both are, never before.
#[cfg(windows)]
fn cuts() -> std::sync::MutexGuard<'static, HashMap<i32, tokio::sync::watch::Sender<bool>>> {
    static CUTS: OnceLock<Mutex<HashMap<i32, tokio::sync::watch::Sender<bool>>>> = OnceLock::new();
    CUTS.get_or_init(Mutex::default).lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The shell a job's command runs in on Windows, and its arguments: chosen
/// as the node's terminals choose theirs (`zeron_engine`'s
/// `terminals::windows_shell`, from the same absolute folders in the same
/// order; keep the two alike): PowerShell 7 (`pwsh.exe` in an absolute
/// folder on `PATH`), else the Windows PowerShell every Windows has
/// (under an absolute `%SystemRoot%`: `System32\WindowsPowerShell\v1.0`),
/// both with no banner, profile or prompt (`-NoLogo -NoProfile
/// -NonInteractive -Command`), the command wrapped as
/// [`powershell_script`] says for the first and
/// [`windows_powershell_script`] for the second; else `cmd.exe` with `/C`:
/// the one under an absolute `%SystemRoot%` (`System32\cmd.exe`) where it is
/// there, else an absolute `%COMSPEC%`, else plain `cmd.exe`. `var` reads
/// the environment and `exists` the disk, so it is tested on every system.
#[cfg(any(windows, test))]
fn windows_shell_for(command: &str, var: impl Fn(&str) -> Option<std::ffi::OsString>, exists: impl Fn(&std::path::Path) -> bool) -> (std::ffi::OsString, Vec<std::ffi::OsString>) {
    // Only absolute folders: an empty or relative one (`;;`, `.`) would be
    // looked up from the node's own folder, where a planted `pwsh.exe`
    // would then run every job.
    let pwsh = var("PATH").into_iter().flat_map(|path| std::env::split_paths(&path).collect::<Vec<_>>()).filter(|dir| dir.is_absolute()).map(|dir| dir.join("pwsh.exe")).find(|path| exists(path));
    let system32 = var("SystemRoot").map(std::path::PathBuf::from).filter(|root| root.is_absolute()).map(|root| root.join("System32"));
    let windows_powershell = system32.as_ref().map(|dir| dir.join("WindowsPowerShell").join("v1.0").join("powershell.exe")).filter(|path| exists(path));
    let powershell = pwsh.map(|path| (path, powershell_script(command))).or_else(|| windows_powershell.map(|path| (path, windows_powershell_script(command))));
    if let Some((powershell, script)) = powershell {
        let args = ["-NoLogo", "-NoProfile", "-NonInteractive", "-Command", &script].map(std::ffi::OsString::from).to_vec();
        return (powershell.into_os_string(), args);
    }
    // The same for `cmd.exe`: a relative `%COMSPEC%` would be looked up
    // as the harness looks up a bare name, not where Windows keeps it.
    let cmd = system32
        .map(|dir| dir.join("cmd.exe"))
        .filter(|path| exists(path))
        .map(std::path::PathBuf::into_os_string)
        .or_else(|| var("COMSPEC").filter(|comspec| !comspec.is_empty() && std::path::Path::new(comspec).is_absolute()))
        .unwrap_or_else(|| "cmd.exe".into());
    (cmd, vec!["/C".into(), command.into()])
}

/// A job's command as PowerShell is given it: between a prelude and an
/// epilogue of the node's, each on lines of its own, so a command's last
/// line (a `# comment`, a trailing backtick) can never swallow them.
///
/// - **Output in UTF-8**, as on every other system, whatever the machine's
///   code page (Windows PowerShell 5.1 writes in the console's, 950 on a
///   Traditional Chinese Windows): `[Console]::OutputEncoding` (what it
///   prints, and how it reads what a program prints) and `$OutputEncoding`
///   (what it pipes into a program), both with no byte order mark, each
///   tried on its own: a process with no console cannot set the first, and
///   still sets the second; where neither may be set (Constrained Language
///   Mode under AppLocker or WDAC, a PowerShell older than 5.0 with no
///   `::new`), the command runs as it would, with nothing on stderr.
///   Nothing is printed.
/// - **How it ended, as it would say in a script**: an `exit N` ends it
///   with `N` there and then; otherwise a last statement that failed ends
///   it with the failed program's exit code (`$LASTEXITCODE`, reset to 0
///   first, so `cmd /c exit 7` ends with 7, where `-Command` alone gives
///   1), or 1 for a failed cmdlet; one that succeeded with 0, even after a
///   program that failed before it. A program's failure followed later by
///   a cmdlet's ends with the program's code: non-zero either way.
///
/// Passed with `-Command`, CRT-quoted by the harness, so quotes,
/// backticks, any Unicode and many lines arrive as written, within
/// Windows' 32,767-character command line (`-EncodedCommand` would take
/// 8/3 of that per character). As the prelude comes first, a command
/// cannot open with what only a script's first lines may hold (`param()`,
/// `using`).
///
/// The epilogue opens with a `;`, for a command whose last line is left
/// dangling (`$x =`, `$x +=`, a trailing `|`, `&&`, `||`, or `,` in a
/// program's arguments): PowerShell skips newlines to look for the rest of
/// it, and would take the epilogue's `if` as that, and the job could end
/// with 0. A `;` cannot be the rest of anything, so the script does not
/// parse: PowerShell points at the command's own line on stderr and ends
/// with 1, with nothing run, the lines before it included. After a whole
/// command the `;` is an empty statement, and leaves `$?` as it was.
///
/// As the script is parsed whole before any of it runs, PowerShell counts a
/// command's lines from the prelude's first, three more than its own, and
/// says why one does not parse in the console's code page, not in UTF-8.
#[cfg(any(windows, test))]
fn powershell_script(command: &str) -> String {
    format!("{PRELUDE}{command}{EPILOGUE}")
}

/// What [`powershell_script`] puts before a command.
#[cfg(any(windows, test))]
const PRELUDE: &str = "try { [Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false) } catch {}\ntry { $OutputEncoding = [System.Text.UTF8Encoding]::new($false) } catch {}\n$global:LASTEXITCODE = 0\n";

/// What [`powershell_script`] puts after one. `$?` first: any statement
/// before it would be the last one instead (the `;` is none, and keeps a
/// dangling last line from taking the `if`).
#[cfg(any(windows, test))]
const EPILOGUE: &str = "\n\n;if (-not $?) { if ($LASTEXITCODE) { exit $LASTEXITCODE }; exit 1 }\nexit 0\n";

/// [`powershell_script`] for Windows PowerShell 5.1, which says what went
/// wrong less well: a `Write-Error` there quotes the whole script it is in,
/// the node's lines too. So the command and the epilogue are made a function
/// (`pill-job`) from a quoted text once the prelude has run, and run in the
/// same scope (`.`):
///
/// - a `Write-Error` names the function, and quotes nothing;
/// - a command that does not parse is refused whole with 1 as before, but
///   says why in UTF-8, the prelude having run;
/// - lines are counted from the command's own first;
/// - it may open with `param()` or `using`.
///
/// The epilogue always ends the script, so what follows `. pill-job` is
/// reached only when an error ended the function before it: a `param()` that
/// could not be bound (nothing of the command ran), or a
/// `$PSCmdlet.ThrowTerminatingError`. PowerShell says so and goes on, `$?`
/// false: the job ends as the epilogue would end it, never with 0.
///
/// Set as a variable (`${function:...}`), as Constrained Language Mode
/// refuses `[ScriptBlock]::Create`; it refuses `[Console]` too, and there a
/// `throw` says why a command does not parse (a `Write-Error` outside the
/// function would quote the whole script).
///
/// Not for PowerShell 7, whose `Write-Error` quotes nothing, and which shows
/// the line an error is on only for a script's own, not a function's made so.
/// Nor for a command that may leave `pill-job` past the epilogue, where
/// `$?` would be lost and a program that failed right before would end the
/// job with 0, or that asks how it was called
/// ([`tells_it_is_in_a_function`]). Nor for one this makes too long for a
/// command line ([`fits_a_command_line`]), its quotes written twice and more
/// of the node's lines around it: it may fit as it was. Each of these is
/// given as [`powershell_script`] says, and so has none of the above: it
/// cannot open with `param()` or `using` either.
#[cfg(any(windows, test))]
fn windows_powershell_script(command: &str) -> String {
    if tells_it_is_in_a_function(command) {
        return powershell_script(command);
    }
    let mut quoted = String::with_capacity(command.len() + EPILOGUE.len());
    for c in command.chars().chain(EPILOGUE.chars()) {
        // All that PowerShell takes for a single quote: a typographic one
        // ends a quoted text as well.
        if matches!(c, '\'' | '\u{2018}'..='\u{201b}') {
            quoted.push(c);
        }
        quoted.push(c);
    }
    let script = format!(
        "{PRELUDE}try {{ ${{function:pill-job}} = '{quoted}' }} catch {{ \
         $e = $_.Exception; while ($e.InnerException) {{ $e = $e.InnerException }}; \
         try {{ [Console]::Error.WriteLine($e.Message) }} catch {{ throw $e.Message }}; exit 1 }}\n\
         . pill-job\nif (-not $?) {{ if ($LASTEXITCODE) {{ exit $LASTEXITCODE }}; exit 1 }}\nexit 0\n"
    );
    if fits_a_command_line(&script) { script } else { powershell_script(command) }
}

/// Whether a PowerShell script surely fits Windows' 32,767-character command
/// line, the shell's path and its other arguments before it: at most 32,000
/// UTF-16 units, each `"` and `\` counted twice, as an argument's quoting may
/// write them.
#[cfg(any(windows, test))]
fn fits_a_command_line(script: &str) -> bool {
    script.chars().map(|c| if matches!(c, '"' | '\\') { 2 } else { c.len_utf16() }).sum::<usize>() <= 32_000
}

/// Whether a PowerShell command may run otherwise as a function than as a
/// script's own lines: it has in it, as a word of its own
/// (`SilentlyContinue` is none),
///
/// - `return`, `break` or `continue`: outside a function or a loop of the
///   command's, each leaves the one the command is made;
/// - `MyInvocation`: its `InvocationName` is `.` in a function run with `.`,
///   so a command that runs its main part only where it is not dot-sourced
///   (`if ($MyInvocation.InvocationName -ne '.') { ... }`) would run nothing.
///
/// Where it stands is not looked at, so one in a loop, a text or a comment
/// counts too.
#[cfg(any(windows, test))]
fn tells_it_is_in_a_function(command: &str) -> bool {
    command.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).any(|word| ["return", "break", "continue", "MyInvocation"].iter().any(|tells| word.eq_ignore_ascii_case(tells)))
}

/// [`end_job_with`] for a shell's exit status.
#[cfg(unix)]
fn end_job<S: Sink>(sink: &S, job: &JobId, group: i32, status: &std::io::Result<std::process::ExitStatus>, reap_first: bool) -> bool {
    end_job_with(sink, job, group, status.as_ref().map(std::process::ExitStatus::code), reap_first)
}

/// Says how a job whose shell ended ended, and lets it leave the table;
/// whether it did. Not if `reap_first` and it was stopped: then nothing is
/// said and it stays, for what it left to be reaped ([`reap`]) before this
/// is asked again. That is looked at under the table's lock, so a stop that
/// comes as its shell ends is never missed. (Not on Windows, where all of a
/// job is gone with its Job Object by now.)
/// Its end is handed to the line before it leaves the table, under the
/// same lock: a hello made at any moment names the job, as running or as
/// waiting to say how it ended. Only then is it taken out of the ledger
/// ([`forget_job`]), the table's lock let go. `code` is none for a shell a
/// signal ended, or one cut on Windows.
fn end_job_with<S: Sink>(sink: &S, job: &JobId, group: i32, code: Result<Option<i32>, &std::io::Error>, reap_first: bool) -> bool {
    let mut t = table();
    if cfg!(unix) && reap_first && t.running.get(job).is_some_and(Run::stopped) {
        return false;
    }
    // Its output is all handed over by now (its pumps ended first): one
    // the node's stop cut fails for why after it, never as stopped.
    let run = t.running.get(job);
    let stopped = run.is_some_and(Run::stopped);
    let end = match code {
        Ok(code) if stopped => stopped_end(run, code),
        Ok(code) => JobOutKind::Ended { exit_code: code, stopped },
        Err(err) => {
            tracing::warn!(job = %job, error = %err, "a job's end could not be read");
            if stopped { stopped_end(run, None) } else { JobOutKind::Failed { reason: "The machine lost track of the command".into() } }
        }
    };
    sink.send(JobOut { job: job.clone(), out: end });
    t.running.remove(job);
    drop(t);
    forget_job(job, group);
    true
}

/// Reads one stream of a job's as [`pump`] does, on a task of its own; told
/// once all of it is handed over, with what it first gave ([`FIRST`]). One
/// let go of while something the job detached still holds it is read on, to
/// nowhere, until that closes it: its next word there would otherwise end it
/// (SIGPIPE).
fn read_out<S: Sink, R: AsyncRead + Unpin + Send + 'static>(sink: S, job: JobId, stream: JobStream, mut from: R, let_go: LetGo) -> tokio::sync::oneshot::Receiver<String> {
    let (done, told) = tokio::sync::oneshot::channel();
    tokio::spawn(async move {
        let (first, closed) = pump(sink, job, stream, &mut from, let_go).await;
        let _ = done.send(first);
        if !closed {
            let _ = tokio::io::copy(&mut from, &mut tokio::io::sink()).await;
        }
    });
    told
}

/// By when a job's output is read no more, once it is let go of
/// ([`LAST_OUTPUT`]).
type LetGo = tokio::sync::watch::Receiver<Option<tokio::time::Instant>>;

/// Reads one stream, sending what it gives in pieces: to its end, or, let go
/// of, until nothing more is there or its time is up. What it first gave
/// ([`FIRST`]), and whether it came to its end.
async fn pump<S: Sink, R: AsyncRead + Unpin>(sink: S, job: JobId, stream: JobStream, from: &mut R, let_go: LetGo) -> (String, bool) {
    let mut buf = vec![0u8; PIECE];
    let mut held: Vec<u8> = Vec::new();
    let mut first: Vec<u8> = Vec::new();
    let closed = loop {
        let read = tokio::time::timeout(GATHER, from.read(&mut buf)).await;
        let let_go = *let_go.borrow();
        let up = let_go.is_some_and(|by| tokio::time::Instant::now() >= by);
        match read {
            Ok(Ok(0)) | Ok(Err(_)) => break true,
            Ok(Ok(n)) => {
                first.extend_from_slice(&buf[..n.min(FIRST - first.len())]);
                held.extend_from_slice(&buf[..n]);
                if held.len() < PIECE && !up {
                    continue;
                }
            }
            Err(_) if let_go.is_some() => break false,
            Err(_) => {}
        }
        if up {
            break false;
        }
        send_held(&sink, &job, stream, &mut held, false);
    };
    send_held(&sink, &job, stream, &mut held, true);
    (String::from_utf8_lossy(&first).into_owned(), closed)
}

/// Sends what is held, keeping back the end of a character cut in two.
fn send_held<S: Sink>(sink: &S, job: &JobId, stream: JobStream, held: &mut Vec<u8>, last: bool) {
    if held.is_empty() {
        return;
    }
    let upto = if last { held.len() } else { whole(held) };
    if upto == 0 {
        return;
    }
    let rest = held.split_off(upto);
    let text = String::from_utf8_lossy(held).into_owned();
    *held = rest;
    sink.send(JobOut { job: job.clone(), out: JobOutKind::Printed { stream, text } });
}

/// How many bytes of `bytes` end on a whole character.
fn whole(bytes: &[u8]) -> usize {
    match std::str::from_utf8(bytes) {
        Ok(_) => bytes.len(),
        Err(err) if err.error_len().is_none() => err.valid_up_to(),
        Err(_) => bytes.len(),
    }
}

/// Sends `signal` to a process group this node started.
#[cfg(unix)]
fn signal_group(group: i32, signal: i32) {
    if group <= 0 {
        return;
    }
    #[cfg(unix)]
    // SAFETY: a signal to a process group this node started.
    unsafe {
        libc::killpg(group, signal);
    }
}

/// Windows has no signals: any one sent to a job's group cuts it, ending
/// its whole Job Object at once ([`run_spawned`]), as nothing gentler
/// reaches a process with no console of the node's.
#[cfg(windows)]
fn signal_group(group: i32, _signal: i32) {
    if group <= 0 {
        return;
    }
    if let Some(cut) = cuts().get(&group) {
        cut.send_replace(true);
    }
}

/// Whether any process is still in a process group this node started
/// (one it may not signal counts: it is there).
fn group_alive(group: i32) -> bool {
    #[cfg(unix)]
    {
        // SAFETY: signal 0 only asks whether the group has any process.
        group > 0 && (unsafe { libc::killpg(group, 0) } == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM))
    }
    #[cfg(not(unix))]
    {
        let _ = group;
        false
    }
}

/// Ends what a stopped job, its shell already gone, left running: its group
/// ([`reap_group`]), then what else of it is in its session
/// ([`reap_session`]), both by when its grace is up ([`kill_at`]). Its job
/// stays in the table and the ledger throughout.
#[cfg(unix)]
async fn reap(job: &JobId, group: i32, sid: Option<i32>) {
    reap_group(job, group).await;
    if let Some(sid) = sid {
        reap_session(job, sid).await;
    }
}

/// Ends what a stopped job started that is still in its session `sid`
/// ([`crate::process::Look::in_jobs_session`]), its group gone: what moved
/// to a group of its own, where the stop's SIGTERM never reached it. SIGTERM,
/// then once its grace is up ([`kill_at`], no sooner than [`SESSION_ASK`])
/// SIGKILL for what is there then, begun meanwhile or not, with a moment for
/// the kernel to clear it. What began a session (`setsid`) is not looked at.
#[cfg(unix)]
async fn reap_session(job: &JobId, sid: i32) {
    use crate::process::alive;
    use pill_platform::process::os::Signal;
    static LOOKS: Looks = Looks::new();
    let asked = LOOKS.signal(job, sid, Signal::Terminate).await;
    if asked.is_empty() {
        return;
    }
    let least = tokio::time::Instant::now() + SESSION_ASK;
    while asked.iter().any(|pid| alive(*pid)) && tokio::time::Instant::now() < kill_at(job).max(least) {
        tokio::time::sleep(GROUP_POLL).await;
    }
    let clear = tokio::time::Instant::now() + GROUP_CLEAR;
    while !LOOKS.signal(job, sid, Signal::Kill).await.is_empty() && tokio::time::Instant::now() < clear {
        tokio::time::sleep(GROUP_POLL).await;
    }
}

/// The looks for what stopped jobs left in their sessions. Each reads every
/// process's environment, so jobs stopped at once (the node's stop) share
/// them: one look at a time, for all who asked before it began, so what it
/// finds is never older than the asking.
#[cfg(unix)]
struct Looks {
    asked: Mutex<Asked>,
    /// How many were taken.
    #[cfg(test)]
    taken: std::sync::atomic::AtomicUsize,
}

#[cfg(unix)]
struct Asked {
    waiting: Vec<Ask>,
    /// Whether a [`Looker`] is at it: it takes what is asked meanwhile too.
    looking: bool,
}

/// One job's: what is found is signalled, and named to `found`.
#[cfg(unix)]
struct Ask {
    job: JobId,
    sid: i32,
    signal: pill_platform::process::os::Signal,
    found: tokio::sync::oneshot::Sender<Vec<i32>>,
}

#[cfg(unix)]
impl Looks {
    const fn new() -> Self {
        Looks {
            asked: Mutex::new(Asked { waiting: Vec::new(), looking: false }),
            #[cfg(test)]
            taken: std::sync::atomic::AtomicUsize::new(0),
        }
    }

    fn asked(&self) -> std::sync::MutexGuard<'_, Asked> {
        self.asked.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Sends `signal` to what `job` left in its session `sid`; which that
    /// was. None if the look stopped short.
    async fn signal(&'static self, job: &JobId, sid: i32, signal: pill_platform::process::os::Signal) -> Vec<i32> {
        let (found, told) = tokio::sync::oneshot::channel();
        let looking = {
            let mut asked = self.asked();
            asked.waiting.push(Ask { job: job.clone(), sid, signal, found });
            std::mem::replace(&mut asked.looking, true)
        };
        if !looking {
            // Off the runtime's threads. Made here: a look the runtime's end
            // never lets begin is given up as one that stopped is.
            let looker = Looker { looks: self, done: false };
            tokio::task::spawn_blocking(move || looker.look());
        }
        told.await.unwrap_or_default()
    }
}

/// Looks for as long as any ask waits. Dropped before that (a panic, the
/// runtime's end), it answers those that wait with nothing, and the next to
/// ask begins again.
#[cfg(unix)]
struct Looker {
    looks: &'static Looks,
    done: bool,
}

#[cfg(unix)]
impl Looker {
    fn look(mut self) {
        loop {
            let asks = {
                let mut asked = self.looks.asked();
                if asked.waiting.is_empty() {
                    asked.looking = false;
                    self.done = true;
                    return;
                }
                std::mem::take(&mut asked.waiting)
            };
            #[cfg(test)]
            self.looks.taken.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let look = crate::process::Look::now();
            for ask in asks {
                // Each looked at again as it is found, and signalled right
                // after, so its pid is still its own.
                let found = look.in_jobs_session(ask.job.as_str(), ask.sid);
                for pid in &found {
                    crate::process::signal_pid(*pid, ask.signal);
                }
                let _ = ask.found.send(found);
            }
        }
    }
}

#[cfg(unix)]
impl Drop for Looker {
    fn drop(&mut self) {
        if !self.done {
            let mut asked = self.looks.asked();
            asked.looking = false;
            let unanswered = std::mem::take(&mut asked.waiting);
            drop(asked);
            drop(unanswered);
        }
    }
}

/// Waits for a stopped job's group, its shell already gone, to leave by
/// itself until its grace is up ([`kill_at`]); then kills what is left
/// and gives the kernel a moment to clear it. Its job stays in the table
/// throughout, its group only until that is seen empty ([`group_left`]).
/// While any process (running, or a zombie not yet read by its parent) is
/// in the group, POSIX keeps the group's id from being reused, so the group
/// signalled is still the job's own; once it is seen empty, it is never
/// signalled again.
#[cfg(unix)]
async fn reap_group(job: &JobId, group: i32) {
    while group_left(job, group) && tokio::time::Instant::now() < kill_at(job) {
        tokio::time::sleep(GROUP_POLL).await;
    }
    if !group_left(job, group) {
        return;
    }
    kill_group(&table(), job, group);
    let by = tokio::time::Instant::now() + GROUP_CLEAR;
    while group_left(job, group) && tokio::time::Instant::now() < by {
        tokio::time::sleep(GROUP_POLL).await;
    }
}

/// SIGKILL for a job's group, if the job still has it and any process is in
/// it. The table is the caller's, locked, so it is not let go meanwhile.
fn kill_group(t: &Table, job: &JobId, group: i32) {
    if holds(t, job, group) && group_alive(group) {
        signal_group(group, SIGKILL);
    }
}

/// Ends a job's group: SIGTERM, then SIGKILL if it is still there. A shell
/// that holds on past its SIGTERM is killed here; what outlives a shell
/// that ended is killed as its job ends ([`reap_group`]). Either goes only
/// while the job is still in the table with that group ([`holds`], under the
/// table's lock): one it let go of may be another's by now. (The node's
/// stop, should it come meanwhile, kills it sooner itself: [`stop_these`].)
fn end_group(job: JobId, group: i32) {
    {
        let t = table();
        if holds(&t, &job, group) {
            signal_group(group, SIGTERM);
        }
    }
    let by = kill_at(&job);
    tokio::spawn(async move {
        tokio::time::sleep_until(by).await;
        kill_group(&table(), &job, group);
    });
}

/// Stops a job and everything it started, or, for one still starting or
/// not here yet, makes sure it never runs.
pub fn stop(order: &StopJob) {
    let mut t = table();
    match t.running.get_mut(&order.job) {
        Some(Run::Starting { stopped, .. }) => *stopped = true,
        Some(Run::Running { group, stopped_at, .. }) => {
            if stopped_at.is_some() {
                return;
            }
            *stopped_at = Some(tokio::time::Instant::now());
            let group = *group;
            drop(t);
            #[cfg(unix)]
            STOPS.notify_waiters();
            // None left: its shell is gone, and all that was in its group.
            if let Some(group) = group {
                end_group(order.job.clone(), group);
            }
        }
        None => {
            if t.early.insert(order.job.clone()) {
                t.early_order.push_back(order.job.clone());
                while t.early_order.len() > EARLY_MOST {
                    if let Some(old) = t.early_order.pop_front() {
                        t.early.remove(&old);
                    }
                }
            }
        }
    }
}

/// The node is stopping, for `why` ([`crate::node::Node::stop_why`]): every
/// job's whole group ends, SIGTERM and then, after a short wait, SIGKILL for
/// what is left. Each job it cuts that no member stopped first fails saying
/// so: one still starting as never run, one running once the output it
/// printed up to the cut is handed to the line ([`Run`]); one a member
/// stopped still ends as stopped. Returns once every job cut has left the
/// table, its last frames handed to the line, or a short while after its
/// SIGKILL ([`CUT_FLUSH`]).
pub async fn stop_all_because(why: &str) {
    stop_these(|_| true, Some(why)).await;
}

/// How long the node's stop waits, after the SIGKILL of what outlived its
/// SIGTERM, for the jobs it cut to hand their last output and their end to
/// the line, and how often it looks.
const CUT_FLUSH: Duration = Duration::from_secs(1);
const CUT_POLL: Duration = Duration::from_millis(20);

/// Stops the jobs `which` picks, as [`stop`] does, but with the short grace
/// of the node's stop, one a member stopped before too; each that no member
/// stopped first cut for why the node stops (`cut`, said as [`Run`] says)
/// if given; then waits, bounded, for every one of them (started or still
/// starting) to leave the table.
async fn stop_these(which: impl Fn(&JobId) -> bool, cut: Option<&str>) {
    // Those that run are told apart: only they are waited for and killed.
    let (ids, running): (Vec<JobId>, Vec<(JobId, Option<i32>)>) = {
        let mut t = table();
        let mut ids = Vec::new();
        let mut running = Vec::new();
        for (job, run) in t.running.iter_mut().filter(|(job, _)| which(job)) {
            if !run.stopped()
                && let Some(why) = cut
            {
                let (Run::Starting { shutdown, .. } | Run::Running { shutdown, .. }) = run;
                *shutdown = Some(why.to_owned());
            }
            ids.push(job.clone());
            match run {
                Run::Running { group, stopped_at, node_stop_at, .. } => {
                    let now = tokio::time::Instant::now();
                    stopped_at.get_or_insert(now);
                    node_stop_at.get_or_insert(now);
                    // Under the table's lock, as every signal to a job's
                    // group is: one the job let go of gets none.
                    if let Some(group) = group {
                        signal_group(*group, SIGTERM);
                    }
                    running.push((job.clone(), *group));
                }
                Run::Starting { stopped, node_stop, .. } => (*stopped, *node_stop) = (true, true),
            }
        }
        (ids, running)
    };
    if ids.is_empty() {
        return;
    }
    #[cfg(unix)]
    STOPS.notify_waiters();
    // Until every job has ended: a stopped job stays in the table until all
    // that is its own is gone, its group and what else is in its session,
    // even once its shell is ([`reap`]). A group is killed only while its job
    // still has it ([`kill_group`]).
    if !running.is_empty() {
        let by = tokio::time::Instant::now() + SHUTDOWN_GRACE;
        loop {
            let waiting = {
                let t = table();
                running.iter().any(|(job, _)| t.running.contains_key(job))
            };
            if !waiting || tokio::time::Instant::now() >= by {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let t = table();
        for (job, group) in &running {
            if let Some(group) = group {
                kill_group(&t, job, *group);
            }
        }
    }
    // Each job's task reads its output to the end and hands that, then how
    // it ended, to the line before it leaves the table ([`end_job_with`]): the
    // stop returns once all of them have, or within [`CUT_FLUSH`].
    let by = tokio::time::Instant::now() + CUT_FLUSH;
    loop {
        let left = {
            let t = table();
            ids.iter().filter(|id| t.running.contains_key(*id)).count()
        };
        if left == 0 {
            return;
        }
        if tokio::time::Instant::now() >= by {
            tracing::warn!(jobs = left, "node stop: jobs cut had not handed over their end in time");
            return;
        }
        tokio::time::sleep(CUT_POLL).await;
    }
}

#[cfg(test)]
mod given_env_tests {
    use super::*;

    /// Track 3: the secrets the hub gives a job are added as they came,
    /// never one a shell, a loader or pill.dev itself reads, nor a NUL.
    #[test]
    fn a_jobs_given_env_is_taken_only_as_a_program_may_have_it() {
        let env = |pairs: &[(&str, &str)]| pairs.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect::<std::collections::BTreeMap<String, String>>();
        assert_eq!(given_env(env(&[])), Ok(Vec::new()));
        assert_eq!(given_env(env(&[("GH_TOKEN", "ghp_x"), ("NPM_TOKEN", "npm\nmore\n")])), Ok(vec![("GH_TOKEN".into(), "ghp_x".into()), ("NPM_TOKEN".into(), "npm\nmore\n".into())]));
        for bad in [env(&[("PILL_JOB", "x")]), env(&[(pill_proto::sandbox_jobs::THREAD_STATE_VAR, "/tmp")]), env(&[(pill_proto::sandbox_jobs::SANDBOX_PACKS_VAR, "/tmp")]), env(&[(pill_proto::sandbox_jobs::SANDBOX_PACKER_VAR, "/tmp/x")]), env(&[("PATH", "/tmp")]), env(&[("Path", "/tmp")]), env(&[("pill_job", "x")]), env(&[("LD_PRELOAD", "x")]), env(&[("GH_TOKEN", "a\0b")])] {
            assert_eq!(given_env(bad.clone()), Err(ENV_REFUSED), "{:?}", bad.keys().collect::<Vec<_>>());
        }
    }

    /// A thread's jobs are given its own folder in the node's state and,
    /// beside the node's `threads` (never inside it, nor in the folder the
    /// thread works in), its own folder for the archives packed for its
    /// sandboxes, both named for the same thread, as a pack checks.
    #[test]
    fn a_jobs_folder_for_archives_is_its_threads_own_outside_threads() {
        use pill_proto::sandbox_jobs::{SANDBOX_PACKS_VAR, THREAD_STATE_VAR};
        use std::path::Path;
        let thread = pill_proto::ThreadId::parse("thr_01JD0000000000000000000001").unwrap();
        // A node's folder written whole, as each system writes one.
        let data = if cfg!(windows) { Path::new(r"C:\srv\pill-node") } else { Path::new("/srv/pill-node") };
        let env: std::collections::HashMap<String, String> = state_env(data, &thread).into_iter().collect();
        let own = data.join("threads").join("thr_01JD0000000000000000000001");
        let packs = data.join("sandbox-packs").join("thr_01JD0000000000000000000001");
        assert_eq!(env.get(THREAD_STATE_VAR).map(String::as_str), Some(own.to_string_lossy().as_ref()));
        assert_eq!(env.get(SANDBOX_PACKS_VAR).map(String::as_str), Some(packs.to_string_lossy().as_ref()));
        // A node's folder named from where it runs is made whole.
        let env: std::collections::HashMap<String, String> = state_env(Path::new("node-data"), &thread).into_iter().collect();
        let packs = Path::new(&env[SANDBOX_PACKS_VAR]);
        assert!(packs.is_absolute() && packs.ends_with(Path::new("node-data").join("sandbox-packs").join("thr_01JD0000000000000000000001")), "{env:?}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Default)]
    struct Seen(Arc<Mutex<Vec<JobOut>>>);

    impl Sink for Seen {
        fn send(&self, out: JobOut) {
            self.0.lock().unwrap().push(out);
        }
    }

    impl Seen {
        async fn until_ended(&self) -> Vec<JobOut> {
            for _ in 0..400 {
                let got = self.0.lock().unwrap().clone();
                if got.iter().any(|o| matches!(o.out, JobOutKind::Ended { .. } | JobOutKind::Failed { .. })) {
                    return got;
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
            panic!("the job never ended");
        }
    }

    fn text(seen: &[JobOut], want: JobStream) -> String {
        seen.iter()
            .filter_map(|o| match &o.out {
                JobOutKind::Printed { stream, text } if *stream == want => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }

    fn id(n: u8) -> JobId {
        format!("job_01JD00000000000000000000{n:02}").parse().unwrap()
    }

    /// An id no other test has: under `cargo test` they share one table.
    #[cfg(target_os = "linux")]
    fn id_of_its_own() -> JobId {
        pill_proto::IdGen::new().id(1_700_000_000_000)
    }

    #[cfg(unix)]
    fn alive(pid: i32) -> bool {
        // SAFETY: signal 0 only asks whether the process is there.
        let there = unsafe { libc::kill(pid, 0) == 0 };
        // One that ended and waits for its parent to read it (a zombie,
        // where whoever took it in is slow to) runs no more.
        there && proc_state(pid) != Some('Z')
    }

    #[cfg(unix)]
    /// A process's state as Linux says it (`R`, `S`, `Z`...).
    fn proc_state(pid: i32) -> Option<char> {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        stat.rsplit_once(')')?.1.trim_start().chars().next()
    }

    #[cfg(unix)]
    /// The processes still running in a process group: on Linux, every one
    /// in it that is not a zombie; elsewhere, the group as long as any
    /// process is in it.
    fn live_in_group(group: i32) -> Vec<i32> {
        let Ok(procs) = std::fs::read_dir("/proc") else {
            return if group_alive(group) { vec![group] } else { Vec::new() };
        };
        procs
            .filter_map(|e| e.ok()?.file_name().to_str()?.parse::<i32>().ok())
            .filter(|pid| {
                let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else { return false };
                let Some((_, rest)) = stat.rsplit_once(')') else { return false };
                let fields: Vec<&str> = rest.split_whitespace().collect();
                // After the name: state, parent, group.
                fields.first() != Some(&"Z") && fields.get(2).and_then(|g| g.parse::<i32>().ok()) == Some(group)
            })
            .collect()
    }

    /// The pid a job's process wrote to `file`, once it did.
    #[cfg(unix)]
    async fn pid_in(file: &std::path::Path) -> i32 {
        for _ in 0..400 {
            if let Some(pid) = std::fs::read_to_string(file).ok().and_then(|s| s.trim().parse::<i32>().ok()) {
                return pid;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("no pid was written to {}", file.display());
    }

    /// A job's process group, once it runs.
    async fn group_of(job: &JobId) -> i32 {
        for _ in 0..400 {
            if let Some(Run::Running { group: Some(group), .. }) = table().running.get(job).cloned() {
                return group;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("{job} never ran");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_job_runs_in_its_folder_and_says_what_it_printed_and_how_it_ended() {
        let dir = std::env::temp_dir().join(format!("pill-job-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let seen = Seen::default();
        spawn(seen.clone(), id(1), "pwd; echo oops >&2; printf 'caf\\303\\251'; exit 3".into(), dir.clone());
        let got = seen.until_ended().await;
        assert!(matches!(got[0].out, JobOutKind::Started));
        let canon = std::fs::canonicalize(&dir).unwrap();
        assert!(text(&got, JobStream::Stdout).starts_with(&format!("{}\n", canon.display())), "{:?}", text(&got, JobStream::Stdout));
        assert!(text(&got, JobStream::Stdout).ends_with("café"));
        assert_eq!(text(&got, JobStream::Stderr), "oops\n");
        assert_eq!(got.last().unwrap().out, JobOutKind::Ended { exit_code: Some(3), stopped: false });
        assert!(!running_ids().contains(&id(1)));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Whatever the node's own loader variables have of the folder a job is
    /// in, `sh` loads nothing from it; their absolute entries it is given. The
    /// test is run again for each, in a process of its own that has them; each
    /// is first shown to have a plain `sh` there load the planted library.
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    #[tokio::test]
    async fn a_job_loads_no_library_planted_in_its_folder() {
        const AGAIN: &str = "PILL_TEST_PLANTED_LIBRARY";
        const NAME: &str = "jobs::tests::a_job_loads_no_library_planted_in_its_folder";
        if let Some(dir) = std::env::var_os(AGAIN).map(std::path::PathBuf::from) {
            let line = "echo \"[${LD_LIBRARY_PATH-none}] [${LD_PRELOAD-none}]\"";
            let plain = std::process::Command::new("/bin/sh").args(["-c", line]).current_dir(&dir).output().unwrap();
            assert!(String::from_utf8_lossy(&plain.stderr).contains("libc.so.6"), "the planted library is not looked at as it is: {plain:?}");
            let seen = Seen::default();
            spawn(seen.clone(), id(40), line.into(), dir);
            let got = seen.until_ended().await;
            assert_eq!(text(&got, JobStream::Stderr), "");
            assert_eq!(text(&got, JobStream::Stdout), format!("{}\n", std::env::var("PILL_TEST_LEFT").unwrap()));
            assert_eq!(got.last().unwrap().out, JobOutKind::Ended { exit_code: Some(0), stopped: false });
            return;
        }
        let dir = std::env::temp_dir().join(format!("pill-job-planted-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("lib")).unwrap();
        for at in ["libc.so.6", "lib/libc.so.6"] {
            std::fs::write(dir.join(at), "junk").unwrap();
        }
        for (var, value, left) in [
            ("LD_LIBRARY_PATH", "/none:", "[/none] [none]"),
            ("LD_LIBRARY_PATH", ":/none", "[/none] [none]"),
            ("LD_LIBRARY_PATH", "/none::/other", "[/none:/other] [none]"),
            ("LD_LIBRARY_PATH", "/none;", "[/none] [none]"),
            ("LD_LIBRARY_PATH", "lib:/none", "[/none] [none]"),
            ("LD_LIBRARY_PATH", ".", "[none] [none]"),
            ("LD_LIBRARY_PATH", ":", "[none] [none]"),
            ("LD_PRELOAD", "./libc.so.6", "[none] [none]"),
        ] {
            let mut again = std::process::Command::new(std::env::current_exe().unwrap());
            again.args([NAME, "--exact", "--nocapture"]).env_remove("LD_LIBRARY_PATH").env_remove("LD_PRELOAD");
            let out = again.env(AGAIN, &dir).env("PILL_TEST_LEFT", left).env(var, value).output().unwrap();
            let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
            assert!(out.status.success() && said.contains("1 passed"), "{var}={value:?}: {said}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A job's commands are told to force colour only by the job's own
    /// environment: not by the node, nor by what the node was started with.
    /// The test is run again in a process of its own that has both variables.
    #[tokio::test]
    async fn a_job_forces_colour_only_where_its_own_environment_says() {
        const AGAIN: &str = "PILL_TEST_FORCED_COLOUR";
        const NAME: &str = "jobs::tests::a_job_forces_colour_only_where_its_own_environment_says";
        if std::env::var_os(AGAIN).is_none() {
            let mut again = std::process::Command::new(std::env::current_exe().unwrap());
            again.args([NAME, "--exact", "--nocapture"]).env(AGAIN, "1").env("CLICOLOR_FORCE", "node").env("FORCE_COLOR", "node").env_remove("GIT_TERMINAL_PROMPT").env_remove(crate::process::JOB);
            let out = again.output().unwrap();
            let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
            assert!(out.status.success() && said.contains("1 passed"), "{said}");
            return;
        }
        #[cfg(unix)]
        let line = "printf '%s' \"${CLICOLOR_FORCE-none} ${FORCE_COLOR-none} ${GIT_TERMINAL_PROMPT-none} ${PILL_JOB-none}\"";
        #[cfg(windows)]
        let line = "[Console]::Out.Write((('CLICOLOR_FORCE', 'FORCE_COLOR', 'GIT_TERMINAL_PROMPT', 'PILL_JOB' | ForEach-Object { $v = [Environment]::GetEnvironmentVariable($_); if ($null -eq $v) { 'none' } else { $v } }) -join ' '))";
        let own = |pairs: &[(&str, &str)]| pairs.iter().map(|(name, value)| ((*name).to_owned(), (*value).to_owned())).collect::<Vec<_>>();
        for (job, env, colours) in [
            (id(41), own(&[]), "none none"),
            (id(42), own(&[("CLICOLOR_FORCE", "1"), ("FORCE_COLOR", "3")]), "1 3"),
            (id(43), own(&[("FORCE_COLOR", "0")]), "none 0"),
        ] {
            let seen = Seen::default();
            spawn_with(seen.clone(), job.clone(), line.into(), std::env::temp_dir(), env);
            #[cfg(unix)]
            let got = seen.until_ended().await;
            #[cfg(windows)]
            let got = ended(&seen).await;
            assert_eq!(text(&got, JobStream::Stdout), format!("{colours} 0 {job}"), "{got:?}");
            assert_eq!(got.last().unwrap().out, JobOutKind::Ended { exit_code: Some(0), stopped: false });
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_stopped_job_ends_with_everything_it_started() {
        let seen = Seen::default();
        spawn(seen.clone(), id(2), "sleep 30 & sleep 30; echo never".into(), std::env::temp_dir());
        for _ in 0..100 {
            if matches!(table().running.get(&id(2)), Some(Run::Running { .. })) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(running_ids().contains(&id(2)), "a hello names a job that runs");
        stop(&StopJob { job: id(2) });
        let got = seen.until_ended().await;
        assert!(matches!(got.last().unwrap().out, JobOutKind::Ended { stopped: true, .. }), "{:?}", got.last());
        assert!(!text(&got, JobStream::Stdout).contains("never"));
    }

    #[tokio::test]
    async fn a_stop_while_it_starts_ends_it_the_moment_it_exists() {
        let seen = Seen::default();
        let marker = std::env::temp_dir().join(format!("pill-job-race-{}", std::process::id()));
        let _ = std::fs::remove_file(&marker);
        // Taken, and stopped before its process is made.
        spawn(seen.clone(), id(4), format!("sleep 1; touch '{}'", marker.display()), std::env::temp_dir());
        assert_eq!(table().running.get(&id(4)).cloned(), Some(Run::Starting { stopped: false, shutdown: None, node_stop: false }));
        stop(&StopJob { job: id(4) });
        let got = seen.until_ended().await;
        assert!(!got.iter().any(|o| matches!(o.out, JobOutKind::Started)), "a stopped job is never said to start: {got:?}");
        assert!(matches!(got.last().unwrap().out, JobOutKind::Ended { stopped: true, .. }), "{:?}", got.last());
        tokio::time::sleep(Duration::from_millis(1500)).await;
        assert!(!marker.exists(), "a job stopped while it started ran on");
    }

    #[tokio::test]
    async fn a_job_that_comes_after_its_own_stop_never_runs() {
        let seen = Seen::default();
        stop(&StopJob { job: id(5) });
        let marker = std::env::temp_dir().join(format!("pill-job-late-{}", std::process::id()));
        let _ = std::fs::remove_file(&marker);
        spawn(seen.clone(), id(5), format!("touch '{}'", marker.display()), std::env::temp_dir());
        let got = seen.until_ended().await;
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].out, JobOutKind::Ended { exit_code: None, stopped: true });
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(!marker.exists());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_job_asked_twice_runs_once() {
        let seen = Seen::default();
        spawn(seen.clone(), id(6), "echo once".into(), std::env::temp_dir());
        spawn(seen.clone(), id(6), "echo twice".into(), std::env::temp_dir());
        seen.until_ended().await;
        tokio::time::sleep(Duration::from_millis(200)).await;
        let got = seen.0.lock().unwrap().clone();
        assert_eq!(got.iter().filter(|o| matches!(o.out, JobOutKind::Started)).count(), 1);
        assert_eq!(text(&got, JobStream::Stdout), "once\n");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_clean_stop_of_the_node_ends_every_jobs_whole_group() {
        let seen = Seen::default();
        let pids = std::env::temp_dir().join(format!("pill-job-group-{}", std::process::id()));
        let _ = std::fs::remove_file(&pids);
        spawn(seen.clone(), id(7), format!("sleep 30 & echo $! > '{}'; sleep 30", pids.display()), std::env::temp_dir());
        let mut child = None;
        for _ in 0..200 {
            if let Some(pid) = std::fs::read_to_string(&pids).ok().and_then(|s| s.trim().parse::<i32>().ok()) {
                child = Some(pid);
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let child = child.expect("the job's own child");
        assert!(alive(child));
        stop_these(|j| *j == id(7), None).await;
        let got = seen.until_ended().await;
        assert!(matches!(got.last().unwrap().out, JobOutKind::Ended { stopped: true, .. }), "{:?}", got.last());
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(!alive(child), "a process the job started outlived the node's stop");
        let _ = std::fs::remove_file(pids);
    }

    /// A pack's shell traps SIGTERM and exits at once (`trap 'exit 143'
    /// TERM`), while what it started may hold on, its output never the
    /// job's (`tar ... 2> "$t.err" | head`): stopped, such a job still has
    /// what outlives its shell killed once its grace is up, and says it
    /// ended only once that is gone.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_stopped_job_kills_what_outlives_its_shell_before_it_ends() {
        TEST_GRACE.set(Some(Duration::from_secs(1)));
        let seen = Seen::default();
        let pidfile = std::env::temp_dir().join(format!("pill-job-linger-{}", std::process::id()));
        let _ = std::fs::remove_file(&pidfile);
        let command = format!("trap 'exit 143' TERM; {{ sh -c 'trap \"\" TERM; echo $$ > \"$1\"; exec sleep 30' _ '{}' 2> /dev/null; }} | head -c 1 > /dev/null 2>&1 & wait", pidfile.display());
        spawn(seen.clone(), id(12), command, std::env::temp_dir());
        let group = group_of(&id(12)).await;
        let child = pid_in(&pidfile).await;
        assert!(alive(child));
        let began = std::time::Instant::now();
        stop(&StopJob { job: id(12) });
        let got = seen.until_ended().await;
        assert!(!alive(child), "what ignored SIGTERM outlived its job's end");
        assert!(live_in_group(group).is_empty(), "its group outlived its job's end: {:?}", live_in_group(group));
        // Its shell ended at its SIGTERM, by its trap, not by a SIGKILL.
        assert_eq!(got.last().unwrap().out, JobOutKind::Ended { exit_code: Some(143), stopped: true });
        assert!(began.elapsed() < grace() + Duration::from_secs(2), "it took {:?}", began.elapsed());
        assert!(!running_ids().contains(&id(12)));
        let _ = std::fs::remove_file(pidfile);
    }

    /// A stopped job's shell runs its clean-up to the end and exits by it,
    /// though it takes longer than a moment (what it runs in front is ended
    /// by the same SIGTERM, so the trap runs at once): with the grace jobs
    /// have, not a test's.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_stopped_job_runs_its_shells_clean_up_before_it_is_killed() {
        let seen = Seen::default();
        let dir = std::env::temp_dir().join(format!("pill-job-trap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (ready, marker) = (dir.join("ready"), dir.join("marker"));
        let command = format!("trap 'sleep 4; echo cleaned > \"{}\"; exit 0' TERM; echo 1 > '{}'; sleep 30; echo never", marker.display(), ready.display());
        spawn(seen.clone(), id(19), command, std::env::temp_dir());
        pid_in(&ready).await;
        stop(&StopJob { job: id(19) });
        let got = seen.until_ended().await;
        assert_eq!(got.last().unwrap().out, JobOutKind::Ended { exit_code: Some(0), stopped: true }, "by its trap, not a SIGKILL");
        assert_eq!(std::fs::read_to_string(&marker).unwrap_or_default(), "cleaned\n");
        assert!(!text(&got, JobStream::Stdout).contains("never"));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A stopped pipeline ends with every process of its group gone, one
    /// that ignores SIGTERM with its output elsewhere too.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_stopped_pipeline_ends_with_its_whole_group_gone() {
        TEST_GRACE.set(Some(Duration::from_secs(1)));
        let seen = Seen::default();
        let pidfile = std::env::temp_dir().join(format!("pill-job-pipeline-{}", std::process::id()));
        let _ = std::fs::remove_file(&pidfile);
        let command = format!("sh -c 'trap \"\" TERM; echo $$ > \"$1\"; exec sleep 30' _ '{}' 2> /dev/null | sleep 30 | cat > /dev/null", pidfile.display());
        spawn(seen.clone(), id(13), command, std::env::temp_dir());
        let group = group_of(&id(13)).await;
        let first = pid_in(&pidfile).await;
        for _ in 0..200 {
            if live_in_group(group).len() >= 4 || proc_state(group).is_none() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        stop(&StopJob { job: id(13) });
        let got = seen.until_ended().await;
        assert!(matches!(got.last().unwrap().out, JobOutKind::Ended { stopped: true, .. }), "{:?}", got.last());
        assert!(!alive(first), "a stage of the pipeline outlived its job's end");
        assert!(live_in_group(group).is_empty(), "its group outlived its job's end: {:?}", live_in_group(group));
        assert!(!running_ids().contains(&id(13)));
        let _ = std::fs::remove_file(pidfile);
    }

    use pill_proto::wire::{JOB_DRAINING_REFUSED, job_stopped_reason, job_stopping_reason};

    /// The words of the node's stop: the jobs it cuts fail saying why.
    const RESTART: &str = "the node is restarting on version 0.1.1-redpill.40";

    /// What was seen so far, unwaited: for a stop that returns only once
    /// its jobs' ends are handed over.
    fn seen_now(seen: &Seen) -> Vec<JobOut> {
        seen.0.lock().unwrap().clone()
    }

    /// Runs the test `name` again in a process of its own, where no other
    /// test's jobs are in the ledger, and in a session of its own, as a
    /// service runs the node; false there, where the test is to run. Without
    /// the marks of a node's job this run may itself be in.
    #[cfg(unix)]
    fn ran_on_its_own(name: &str) -> bool {
        const AGAIN: &str = "PILL_TEST_JOB_LEDGER";
        if std::env::var_os(AGAIN).is_some() {
            return false;
        }
        let mut again = std::process::Command::new(std::env::current_exe().unwrap());
        again.args([&format!("jobs::tests::{name}"), "--exact", "--nocapture"]).env(AGAIN, "1").env_remove(crate::process::MARK).env_remove(crate::process::JOB);
        // SAFETY: `setsid` is async-signal-safe, and touches no memory.
        unsafe {
            use std::os::unix::process::CommandExt;
            again.pre_exec(|| if libc::setsid() < 0 { Err(std::io::Error::last_os_error()) } else { Ok(()) });
        }
        let out = again.output().unwrap();
        let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        assert!(out.status.success() && said.contains("1 passed"), "{said}");
        true
    }

    /// A node's folder of a test's own; gone with it, as are the processes
    /// the test names.
    #[cfg(unix)]
    struct Ground {
        dir: std::path::PathBuf,
        mark: String,
        ends: Vec<i32>,
    }

    #[cfg(unix)]
    impl Ground {
        fn new() -> Self {
            let name = format!("pill-job-ledger-{}", uuid::Uuid::new_v4());
            let dir = std::env::temp_dir().join(&name);
            std::fs::create_dir_all(&dir).unwrap();
            Self { dir, mark: name, ends: Vec::new() }
        }

        fn at(&self, name: &str) -> std::path::PathBuf {
            self.dir.join(name)
        }

        /// Runs `command` as a job with this node's own mark.
        fn job(&self, job: JobId, command: String) -> Seen {
            let seen = Seen::default();
            spawn_with(seen.clone(), job, command, self.dir.clone(), vec![(crate::process::MARK.to_owned(), self.mark.clone())]);
            seen
        }

        /// The pid written to `name`, ended with the test.
        async fn pid(&mut self, name: &str) -> i32 {
            let pid = pid_in(&self.at(name)).await;
            self.ends.push(pid);
            pid
        }

        /// This process's own ledger here.
        fn ledger(&self) -> std::path::PathBuf {
            self.at(LEDGER_DIR).join(this_node().unwrap().file())
        }

        /// The shell and group this process's ledger here records `job` with.
        fn recorded(&self, job: &JobId) -> Option<(i32, i32)> {
            let file: LedgerFile = serde_json::from_slice(&std::fs::read(self.ledger()).ok()?).unwrap();
            file.jobs.iter().find(|recorded| recorded.job == *job).map(|recorded| (recorded.pid, recorded.pgid))
        }

        /// A job's end is said before it leaves the ledger.
        async fn until_forgotten(&self, job: &JobId) {
            for _ in 0..400 {
                if self.recorded(job).is_none() {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            panic!("{job} ended and is still recorded");
        }

        /// What the node's next start stops.
        fn stopped(&self) -> Vec<i32> {
            crate::process::stop_orphans(&self.mark, None, Some(&self.dir)).iter().map(|orphan| orphan.pid).collect()
        }
    }

    #[cfg(unix)]
    impl Drop for Ground {
        fn drop(&mut self) {
            for pid in &self.ends {
                // SAFETY: a signal to a process this test started.
                unsafe { libc::kill(*pid, libc::SIGKILL) };
            }
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// Runs what follows in a session of its own.
    #[cfg(target_os = "linux")]
    const SETSID: &str = "setsid";
    #[cfg(all(unix, not(target_os = "linux")))]
    const SETSID: &str = "perl -MPOSIX -e 'POSIX::setsid(); exec @ARGV'";

    /// Shell that leaves a `sleep` in a session of its own, its parent gone,
    /// its pid in the file `detached`.
    #[cfg(target_os = "linux")]
    const DETACH: &str = "(setsid sleep 120 >/dev/null 2>&1 </dev/null & echo $! > detached)";
    #[cfg(all(unix, not(target_os = "linux")))]
    const DETACH: &str = "(perl -MPOSIX -e 'POSIX::setsid(); exec @ARGV' sleep 120 >/dev/null 2>&1 </dev/null & echo $! > detached)";

    /// Shell that runs a `sleep` in a process group of its own but in the
    /// job's session, as `timeout` does, its pid in the file `moved`.
    #[cfg(target_os = "linux")]
    const MOVED: &str = "timeout 120 sh -c 'echo $$ > moved; exec sleep 120'";
    #[cfg(all(unix, not(target_os = "linux")))]
    const MOVED: &str = "perl -MPOSIX -e 'POSIX::setpgid(0, 0); exec @ARGV' sh -c 'echo $$ > moved; exec sleep 120'";

    /// That `pid` left the job's `group`, yet not its session.
    #[cfg(unix)]
    fn assert_moved(pid: i32, group: i32) {
        // SAFETY: a read-only syscall.
        let its_own = unsafe { libc::getpgid(pid) };
        assert!(its_own > 0 && its_own != group, "{pid} is in {its_own}, its job in {group}");
        assert_eq!(crate::process::sid_of(pid as u32), our_session());
    }

    /// This process's session, which its jobs run in.
    #[cfg(unix)]
    fn our_session() -> Option<i32> {
        let ours = crate::process::sid_of(std::process::id());
        assert!(ours.is_some(), "this test is in no session it can name");
        ours
    }

    /// Waits for a detached process to lead a group of its own.
    #[cfg(unix)]
    async fn until_detached(pid: i32) {
        for _ in 0..400 {
            // SAFETY: a read-only syscall.
            if unsafe { libc::getpgid(pid) } == pid {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("{pid} never left its job's group");
    }

    /// A job is in the ledger from its start to its end, and what it
    /// detached (`setsid`) or left behind (`nohup`) outlives the node's next
    /// start.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_job_is_recorded_until_it_ends_and_what_it_left_running_survives_a_restart() {
        if ran_on_its_own("a_job_is_recorded_until_it_ends_and_what_it_left_running_survives_a_restart") {
            return;
        }
        let mut ground = Ground::new();
        let _attached = attach_ledger(&ground.dir);
        let command = format!("{DETACH}; nohup sleep 120 >/dev/null 2>&1 </dev/null & echo $! > left; until [ -e go ]; do sleep 0.05; done");
        let seen = ground.job(id(95), command);
        let (detached, left) = (ground.pid("detached").await, ground.pid("left").await);
        until_detached(detached).await;
        let group = group_of(&id(95)).await;
        assert_eq!(ground.recorded(&id(95)), Some((group, group)));
        assert_eq!(recorded_orphans(&ground.dir), RecordedJobs { pids: vec![group], pgids: vec![group], sessions: vec![(id(95).to_string(), our_session().unwrap())] });

        std::fs::write(ground.at("go"), "").unwrap();
        assert_eq!(seen.until_ended().await.last().unwrap().out, JobOutKind::Ended { exit_code: Some(0), stopped: false });
        ground.until_forgotten(&id(95)).await;
        assert!(!ground.ledger().exists(), "a ledger of no job is removed");
        for _ in 0..2 {
            assert_eq!(ground.stopped(), Vec::<i32>::new());
            assert!(alive(detached) && alive(left), "what the job left running was stopped");
        }
    }

    /// The node's own stop ends a job's whole group and takes it out of the
    /// ledger; what the job had detached before is spared by it and by the
    /// next start.
    #[cfg(unix)]
    #[tokio::test]
    async fn the_nodes_stop_ends_a_recorded_job_and_spares_what_it_detached() {
        if ran_on_its_own("the_nodes_stop_ends_a_recorded_job_and_spares_what_it_detached") {
            return;
        }
        let mut ground = Ground::new();
        let _attached = attach_ledger(&ground.dir);
        let seen = ground.job(id(96), format!("{DETACH}; sleep 120 & echo $! > grouped; wait"));
        let (detached, grouped) = (ground.pid("detached").await, ground.pid("grouped").await);
        until_detached(detached).await;
        assert!(ground.recorded(&id(96)).is_some());
        stop_all_because(RESTART).await;
        assert!(matches!(seen_now(&seen).last().unwrap().out, JobOutKind::Failed { .. }));
        ground.until_forgotten(&id(96)).await;
        assert!(!ground.ledger().exists());
        assert!(!alive(grouped), "a process of the job's group outlived the node's stop");
        assert!(alive(detached), "the node's stop ended what the job had detached");
        assert_eq!(ground.stopped(), Vec::<i32>::new());
        assert!(alive(detached), "the node's next start ended what the job had detached");
    }

    /// A stopped job whose shell is gone stays recorded while what it
    /// started is still in its group.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_stopped_job_stays_recorded_until_its_group_is_gone() {
        if ran_on_its_own("a_stopped_job_stays_recorded_until_its_group_is_gone") {
            return;
        }
        TEST_GRACE.set(Some(Duration::from_secs(2)));
        let mut ground = Ground::new();
        let _attached = attach_ledger(&ground.dir);
        let command = "trap 'exit 143' TERM; sh -c 'trap \"\" TERM; echo $$ > holds; exec sleep 120' >/dev/null 2>&1 & wait";
        let seen = ground.job(id(97), command.into());
        ground.pid("holds").await;
        let group = group_of(&id(97)).await;
        stop(&StopJob { job: id(97) });
        for _ in 0..100 {
            if start_time(group).is_none() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(start_time(group), None, "its shell ends at its SIGTERM");
        assert_eq!(ground.recorded(&id(97)), Some((group, group)));
        let recorded = recorded_orphans(&ground.dir);
        assert!(!recorded.pids.contains(&group) && recorded.pgids.contains(&group), "{recorded:?}");
        seen.until_ended().await;
        ground.until_forgotten(&id(97)).await;
    }

    /// A job whose task the runtime's end drops is still recorded, though
    /// the node lets go of its ledger: the next start stops what is left.
    #[cfg(unix)]
    #[test]
    fn a_job_cut_with_the_runtime_stays_recorded_for_the_next_start() {
        if ran_on_its_own("a_job_cut_with_the_runtime_stays_recorded_for_the_next_start") {
            return;
        }
        let mut ground = Ground::new();
        let attached = attach_ledger(&ground.dir);
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let (detached, grouped) = runtime.block_on(async {
            ground.job(id(98), format!("{DETACH}; sleep 120 & echo $! > grouped; wait"));
            let pids = (ground.pid("detached").await, ground.pid("grouped").await);
            until_detached(pids.0).await;
            pids
        });
        runtime.shutdown_timeout(Duration::from_secs(2));
        assert!(ground.recorded(&id(98)).is_some());
        drop(attached);
        assert!(ground.recorded(&id(98)).is_some(), "an unfinished job's record is never erased");
        assert!(alive(grouped));
        assert!(ground.stopped().contains(&grouped));
        for _ in 0..100 {
            if !alive(grouped) {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!alive(grouped), "what the cut job left in its group outlived the next start");
        assert!(alive(detached), "the next start ended what the job had detached");
    }

    /// What a cut job runs in a group of its own but in the job's session
    /// (`timeout`) is stopped by the node's next start, by the ledger, its
    /// shell gone; what began a session of its own is spared.
    #[cfg(unix)]
    #[test]
    fn what_a_cut_job_left_in_its_session_is_stopped_by_the_next_start() {
        if ran_on_its_own("what_a_cut_job_left_in_its_session_is_stopped_by_the_next_start") {
            return;
        }
        let mut ground = Ground::new();
        let attached = attach_ledger(&ground.dir);
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let (detached, moved, group) = runtime.block_on(async {
            ground.job(id(92), format!("{DETACH}; {MOVED}; :"));
            let (detached, moved) = (ground.pid("detached").await, ground.pid("moved").await);
            until_detached(detached).await;
            (detached, moved, group_of(&id(92)).await)
        });
        assert_moved(moved, group);
        // The shell goes with the runtime, its task dropped.
        runtime.shutdown_timeout(Duration::from_secs(2));
        drop(attached);
        assert!(alive(moved), "the cut itself ended it: nothing is shown");
        assert_eq!(recorded_orphans(&ground.dir).sessions, [(id(92).to_string(), our_session().unwrap())]);
        assert!(ground.stopped().contains(&moved));
        for _ in 0..100 {
            if !alive(moved) {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!alive(moved), "what the cut job left in its session outlived the next start");
        assert!(alive(detached), "the next start ended what the job had detached");
    }

    /// A stop ends what a job runs in a group of its own but in the job's
    /// session (`timeout`), before the job is said to have ended: with its
    /// output elsewhere, so nothing but the look finds it once the shell and
    /// its group are gone, or held open, which would hold the job up. By a
    /// member's stop and the node's, the latter in the time it has, and one
    /// that ignores SIGTERM too. What began a session of its own is spared.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_stop_ends_what_a_job_left_in_its_session_and_spares_what_it_detached() {
        if ran_on_its_own("a_stop_ends_what_a_job_left_in_its_session_and_spares_what_it_detached") {
            return;
        }
        for (out, by_node, holds_on) in [(" >log 2>&1", false, false), ("", false, false), (" >log 2>&1", true, false), ("", true, false), (" >log 2>&1", false, true), (" >log 2>&1", true, true)] {
            let case = format!("output{out:?}, by the node's stop: {by_node}, ignoring SIGTERM: {holds_on}");
            // By the node's own bound where it is the one that stops.
            TEST_GRACE.set((!by_node).then_some(Duration::from_secs(1)));
            let mut ground = Ground::new();
            let _attached = attach_ledger(&ground.dir);
            let moved = if holds_on { MOVED.replace("echo $$", "trap \"\" TERM; echo $$") } else { MOVED.to_owned() };
            let seen = ground.job(id(93), format!("{DETACH}; {moved}{out}; :"));
            let (detached, moved) = (ground.pid("detached").await, ground.pid("moved").await);
            until_detached(detached).await;
            assert_moved(moved, group_of(&id(93)).await);
            let began = std::time::Instant::now();
            if by_node {
                stop_all_because(RESTART).await;
                assert!(began.elapsed() < Duration::from_millis(2500), "{case}: it took {:?}", began.elapsed());
                assert!(matches!(seen_now(&seen).last().unwrap().out, JobOutKind::Failed { .. }), "{case}: {:?}", seen_now(&seen));
            } else {
                stop(&StopJob { job: id(93) });
                let got = seen.until_ended().await;
                assert!(matches!(got.last().unwrap().out, JobOutKind::Ended { stopped: true, .. }), "{case}: {got:?}");
            }
            assert!(!alive(moved), "{case}: it outlived its job's end");
            if holds_on {
                assert!(began.elapsed() >= if by_node { SHUTDOWN_GRACE } else { grace() }, "{case}: killed with no grace, after {:?}", began.elapsed());
            }
            ground.until_forgotten(&id(93)).await;
            assert!(alive(detached), "{case}: the stop ended what the job had detached");
            assert_eq!(ground.stopped(), Vec::<i32>::new(), "{case}");
            assert!(alive(detached), "{case}: the next start ended what the job had detached");
        }
    }

    /// The node's stop cuts short the grace of a job a member stopped just
    /// before: what of it is still in its session, its shell gone, is killed
    /// in the node's time, and the stop returns once it is. The job still
    /// ends as stopped.
    #[cfg(unix)]
    #[tokio::test]
    async fn the_nodes_stop_shortens_the_grace_of_a_job_a_member_stopped() {
        if ran_on_its_own("the_nodes_stop_shortens_the_grace_of_a_job_a_member_stopped") {
            return;
        }
        let mut ground = Ground::new();
        let _attached = attach_ledger(&ground.dir);
        let seen = ground.job(id(80), format!("{} >log 2>&1; :", MOVED.replace("echo $$", "trap \"\" TERM; echo $$")));
        let moved = ground.pid("moved").await;
        let group = group_of(&id(80)).await;
        assert_moved(moved, group);
        stop(&StopJob { job: id(80) });
        for _ in 0..200 {
            if !group_alive(group) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        // Well into its wait for the grace a member's stop gives.
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(!group_alive(group) && alive(moved) && running_ids().contains(&id(80)));
        let began = std::time::Instant::now();
        stop_all_because(RESTART).await;
        let took = began.elapsed();
        assert!(!running_ids().contains(&id(80)), "the stop returned before the job ended, after {took:?}");
        assert!(took >= SHUTDOWN_GRACE && took < Duration::from_millis(2500), "it took {took:?}");
        assert!(matches!(seen_now(&seen).last().unwrap().out, JobOutKind::Ended { stopped: true, .. }), "{:?}", seen_now(&seen));
        assert!(!alive(moved), "it outlived the node's stop");
    }

    /// However a job was stopped as it started, it has its time from when it
    /// runs: a member's, or the node's shorter one.
    #[test]
    fn a_job_stopped_as_it_started_has_its_grace_from_its_start() {
        for (stopped, node_stop, grace) in [(false, false, None), (true, false, Some(GRACE)), (true, true, Some(SHUTDOWN_GRACE))] {
            let mut run = Run::Starting { stopped, shutdown: None, node_stop };
            let before = tokio::time::Instant::now();
            assert_eq!(run.start(7), stopped);
            let after = tokio::time::Instant::now();
            assert_eq!(run.stopped(), stopped);
            match (run.stop().map(Stop::kill_at), grace) {
                (None, None) => {}
                (Some(at), Some(grace)) => assert!(at >= before + grace && at <= after + grace, "{run:?}"),
                other => panic!("{other:?}"),
            }
        }
    }

    /// Starts the pack of a folder as job `job`, `packs` (a shell script) run
    /// in the place of the node's own program. The folder is beside the node's
    /// state, never in it: a pack refuses one that is.
    #[cfg(target_os = "linux")]
    fn start_pack(ground: &Ground, job: JobId, packs: &str) -> Seen {
        use pill_proto::sandbox_jobs::{SANDBOX_PACKER_VAR, SANDBOX_PACKS_VAR, THREAD_STATE_VAR, pack_line};
        const THREAD: &str = "thr_01JD0000000000000000000001";
        std::fs::create_dir_all(ground.at("work")).unwrap();
        std::fs::write(ground.at("work/a.txt"), "a").unwrap();
        // Written by a program of its own, so no other test's child holds it
        // open to write as it is run.
        let script = format!("#!/bin/sh\ncd '{}' || exit 2\n{packs}\n", ground.dir.display());
        let wrote = std::process::Command::new("sh").args(["-c", "printf '%s' \"$1\" > \"$2\" && chmod 755 \"$2\"", "sh", &script]).arg(ground.at("packer")).status().unwrap();
        assert!(wrote.success());
        let at = |name: &str| ground.at(name).to_string_lossy().into_owned();
        let env = [(crate::process::MARK, ground.mark.clone()), (SANDBOX_PACKER_VAR, at("packer")), (SANDBOX_PACKS_VAR, at(&format!("state/packs/{THREAD}"))), (THREAD_STATE_VAR, at(&format!("state/threads/{THREAD}")))];
        let seen = Seen::default();
        spawn_with(seen.clone(), job, pack_line(Some(&at("work")), THREAD, "sandbox-test.tgz"), ground.dir.clone(), env.map(|(name, value)| (name.to_owned(), value)).to_vec());
        seen
    }

    /// The niceness of the session `pid` is in, as the kernel shares the
    /// processors out between sessions; none where it has no such thing.
    #[cfg(target_os = "linux")]
    fn session_nice(pid: i32) -> Option<i32> {
        std::fs::read_to_string(format!("/proc/{pid}/autogroup")).ok()?.trim().rsplit_once("nice ")?.1.parse().ok()
    }

    /// A pack leads a session of its own, lowered as a whole; any other job
    /// stays in the node's, which keeps its share. A stop, and the next start
    /// after a crash, still find all that is the pack's: its group, and what
    /// moved to another in its session.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_pack_leads_a_lowered_session_of_its_own_and_ends_whole() {
        if ran_on_its_own("a_pack_leads_a_lowered_session_of_its_own_and_ends_whole") {
            return;
        }
        let ours = our_session().unwrap();
        let our_nice = session_nice(ours);
        let (pack, other) = (id_of_its_own(), id_of_its_own());
        for by_next_start in [false, true] {
            let mut ground = Ground::new();
            let _attached = attach_ledger(&ground.dir);
            let seen = start_pack(&ground, pack.clone(), MOVED);
            let moved = tokio::select! {
                moved = ground.pid("moved") => moved,
                got = seen.until_ended() => panic!("the pack ended first: {got:?}"),
            };
            let group = group_of(&pack).await;
            // SAFETY: a read-only syscall.
            assert_ne!(unsafe { libc::getpgid(moved) }, group);
            assert_eq!((crate::process::sid_of(group as u32), crate::process::sid_of(moved as u32)), (Some(group), Some(group)));
            assert_ne!(group, ours);
            assert_eq!(ground.recorded(&pack), Some((group, group)));
            for _ in 0..400 {
                if our_nice.is_none() || session_nice(moved) == Some(10) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            assert_eq!((session_nice(moved), session_nice(ours)), (our_nice.map(|_| 10), our_nice));
            if by_next_start {
                assert_eq!(recorded_orphans(&ground.dir).sessions, [(pack.to_string(), group)]);
                let stopped = ground.stopped();
                assert!(stopped.contains(&group) && stopped.contains(&moved), "{group} and {moved}: {stopped:?}");
            } else {
                stop(&StopJob { job: pack.clone() });
            }
            seen.until_ended().await;
            // The sweep's signals reach the last of the group a moment later.
            for _ in 0..200 {
                if !group_alive(group) && !alive(moved) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            assert!(!group_alive(group) && !alive(moved), "by the next start: {by_next_start}");
            ground.until_forgotten(&pack).await;
        }
        let ground = Ground::new();
        let seen = ground.job(other.clone(), "sleep 120".into());
        let group = group_of(&other).await;
        assert_eq!((crate::process::sid_of(group as u32), session_nice(group)), (Some(ours), our_nice));
        stop(&StopJob { job: other });
        seen.until_ended().await;
    }

    /// On one processor, a pack that would use all of it leaves most to a
    /// command in a session of its own, as a harness runs a thread's. Only
    /// where the kernel shares it out by session.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_pack_leaves_the_processor_to_a_command_in_another_session() {
        let read = |path: &str| std::fs::read_to_string(path).unwrap_or_default();
        if read("/proc/sys/kernel/sched_autogroup_enabled").trim() != "1" || !read("/proc/self/cgroup").lines().any(|line| line == "0::/") {
            return eprintln!("the processors are not shared out by session here: skipped");
        }
        // SAFETY: a set of processors is plain bits; each call is given its size.
        let on_one = |pid: i32| unsafe {
            let (mut may, mut one): (libc::cpu_set_t, libc::cpu_set_t) = (std::mem::zeroed(), std::mem::zeroed());
            assert_eq!(libc::sched_getaffinity(0, size_of_val(&may), &mut may), 0);
            let first = (0..libc::CPU_SETSIZE as usize).find(|cpu| libc::CPU_ISSET(*cpu, &may)).unwrap();
            libc::CPU_SET(first, &mut one);
            assert_eq!(libc::sched_setaffinity(pid, size_of_val(&one), &one), 0);
        };
        // The ticks it ran: the 14th and 15th fields, the name in brackets 2nd.
        let ran = |pid: i32| read(&format!("/proc/{pid}/stat")).rsplit_once(") ").unwrap().1.split(' ').skip(11).take(2).map(|ticks| ticks.parse::<u64>().unwrap()).sum::<u64>();
        let mut ground = Ground::new();
        let job = id_of_its_own();
        let seen = start_pack(&ground, job.clone(), "echo $$ > packing; while :; do :; done");
        let pack = ground.pid("packing").await;
        let mut beside = std::process::Command::new("sh");
        beside.args(["-c", "while :; do :; done"]);
        // SAFETY: `setsid` is async-signal-safe, and touches no memory.
        unsafe {
            std::os::unix::process::CommandExt::pre_exec(&mut beside, || if libc::setsid() < 0 { Err(std::io::Error::last_os_error()) } else { Ok(()) });
        }
        let mut beside = beside.spawn().unwrap();
        let command = beside.id() as i32;
        ground.ends.push(command);
        on_one(pack);
        on_one(command);
        for _ in 0..400 {
            if session_nice(pack) == Some(10) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let before = (ran(pack), ran(command));
        tokio::time::sleep(Duration::from_secs(3)).await;
        let (packed, worked) = (ran(pack) - before.0, ran(command) - before.1);
        eprintln!("ticks on one processor: the pack {packed}, the command {worked}");
        stop(&StopJob { job });
        seen.until_ended().await;
        let _ = beside.kill();
        let _ = beside.wait();
        assert!(worked > 3 * packed, "the pack ran {packed} ticks, the command {worked}");
    }

    /// A stopped job ends once all that is its own is gone, though what it
    /// detached holds its output open, silent or never still; and that runs
    /// on, what it prints from then read and let go, never ended by a closed
    /// pipe. What was printed up to the cut is kept, a line cut short too.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_stopped_job_never_waits_for_what_it_detached_to_let_go_of_its_output() {
        if ran_on_its_own("a_stopped_job_never_waits_for_what_it_detached_to_let_go_of_its_output") {
            return;
        }
        for (prints, by_node) in [("exec sleep 120", false), ("exec sleep 120", true), ("while :; do echo tick; echo tock >&2; sleep 0.02; done", false), ("while :; do echo tick; echo tock >&2; sleep 0.02; done", true)] {
            let case = format!("{prints:?}, by the node's stop: {by_node}");
            let mut ground = Ground::new();
            let _attached = attach_ledger(&ground.dir);
            let seen = ground.job(id(81), format!("printf partial; ({SETSID} sh -c 'echo $$ > detached; {prints}' </dev/null &); sleep 120"));
            let detached = ground.pid("detached").await;
            until_detached(detached).await;
            let began = std::time::Instant::now();
            if by_node {
                stop_all_because(RESTART).await;
            } else {
                stop(&StopJob { job: id(81) });
            }
            let got = seen.until_ended().await;
            assert!(began.elapsed() < Duration::from_secs(2), "{case}: it took {:?}", began.elapsed());
            assert!(text(&got, JobStream::Stdout).starts_with("partial"), "{case}: {got:?}");
            // It prints on, past what a pipe holds unread and what ends it.
            tokio::time::sleep(Duration::from_millis(500)).await;
            assert!(alive(detached), "{case}: what the job detached ended with its output");
            assert_eq!(seen_now(&seen).len(), got.len(), "{case}: nothing is said of a job after its end");
            ground.until_forgotten(&id(81)).await;
        }
    }

    /// A job lets its group go once it is seen empty, and it is never
    /// signalled again: its id may be another's by then. Such another stands
    /// in at the end: every path to a signal is given its group for a job that
    /// has let its own go.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_group_let_go_is_never_signalled_again() {
        if ran_on_its_own("a_group_let_go_is_never_signalled_again") {
            return;
        }
        let held = |job: &JobId| match table().running.get(job) {
            Some(Run::Running { group, .. }) => *group,
            other => panic!("{other:?}"),
        };
        let let_go = async |job: &JobId| {
            for _ in 0..400 {
                if held(job).is_none() {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            panic!("{job} never let its group go");
        };
        // Its shell gone, what it detached holds its output open: it runs on
        // with no group, whether that emptied with the shell or only later.
        for (n, left) in [(60, ""), (61, "sleep 1.5 & ")] {
            for by_node in [false, true] {
                let mut ground = Ground::new();
                let _attached = attach_ledger(&ground.dir);
                let seen = ground.job(id(n), format!("{left}({SETSID} sh -c 'echo $$ > detached; exec sleep 120' </dev/null &); until [ -s detached ] && [ -e looked ]; do sleep 0.02; done"));
                // The shell ends only once its group was seen here.
                let group = group_of(&id(n)).await;
                std::fs::write(ground.at("looked"), "").unwrap();
                let detached = ground.pid("detached").await;
                let_go(&id(n)).await;
                assert!(!group_alive(group) && running_ids().contains(&id(n)));
                if by_node {
                    stop_all_because(RESTART).await;
                } else {
                    stop(&StopJob { job: id(n) });
                }
                seen.until_ended().await;
                assert!(alive(detached), "{left:?}, by the node's stop: {by_node}");
                ground.until_forgotten(&id(n)).await;
            }
        }
        // Whoever still names a group its job let go of ends no one's: every
        // path to a signal asks the table.
        let mut other = std::process::Command::new("sleep");
        std::os::unix::process::CommandExt::process_group(&mut other, 0);
        let mut other = other.arg("120").spawn().unwrap();
        let theirs = other.id() as i32;
        TEST_GRACE.set(Some(Duration::from_millis(100)));
        let now = tokio::time::Instant::now();
        table().running.insert(id(62), Run::Running { group: None, stopped_at: Some(now), shutdown: None, node_stop_at: None });
        end_group(id(62), theirs);
        reap_group(&id(62), theirs).await;
        stop_these(|job| *job == id(62), None).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        table().running.remove(&id(62));
        let ended = other.try_wait().unwrap();
        let _ = other.kill();
        let _ = other.wait();
        assert_eq!(ended, None, "a process in no job's group was signalled");
    }

    /// The SIGKILL a stop set for later goes to no group its job let go of
    /// meanwhile, though the job itself still waits for more of its own.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_stopped_job_waiting_for_its_session_has_let_its_group_go() {
        if ran_on_its_own("a_stopped_job_waiting_for_its_session_has_let_its_group_go") {
            return;
        }
        let mut ground = Ground::new();
        let _attached = attach_ledger(&ground.dir);
        let seen = ground.job(id(63), format!("{} >log 2>&1; :", MOVED.replace("echo $$", "trap \"\" TERM; echo $$")));
        let moved = ground.pid("moved").await;
        let group = group_of(&id(63)).await;
        assert_moved(moved, group);
        stop(&StopJob { job: id(63) });
        for _ in 0..200 {
            if !group_alive(group) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(alive(moved));
        assert!(matches!(table().running.get(&id(63)), Some(Run::Running { group: None, stopped_at: Some(_), .. })), "{:?}", table().running.get(&id(63)));
        // The node's stop still waits for the job, though it has no group.
        stop_all_because(RESTART).await;
        assert!(matches!(seen_now(&seen).last().unwrap().out, JobOutKind::Ended { stopped: true, .. }), "{:?}", seen_now(&seen));
        assert!(!alive(moved));
    }

    /// A stream says whether it came to its end, which leaves nothing to read
    /// on, and what it first gave, no more than [`FIRST`] of it.
    #[tokio::test]
    async fn a_stream_says_whether_it_ended_and_what_it_first_gave() {
        let (let_go, letting_go) = tokio::sync::watch::channel(None);
        let long = "x".repeat(FIRST * 3);
        let seen = Seen::default();
        let mut whole = long.as_bytes();
        assert_eq!(pump(seen.clone(), id(36), JobStream::Stderr, &mut whole, letting_go.clone()).await, (long[..FIRST].to_owned(), true));
        assert_eq!(text(&seen_now(&seen), JobStream::Stderr), long);
        let (mut held, mut from) = tokio::io::duplex(64);
        tokio::io::AsyncWriteExt::write_all(&mut held, b"some").await.unwrap();
        let_go.send_replace(Some(tokio::time::Instant::now() + Duration::from_secs(5)));
        assert_eq!(pump(Seen::default(), id(36), JobStream::Stderr, &mut from, letting_go).await, ("some".to_owned(), false));
    }

    /// Jobs stopped at once share the looks through every process, each
    /// still finding its own and no other's.
    #[cfg(unix)]
    #[tokio::test]
    async fn jobs_stopped_at_once_share_their_looks() {
        if ran_on_its_own("jobs_stopped_at_once_share_their_looks") {
            return;
        }
        use pill_platform::process::os::Signal;
        static LOOKS: Looks = Looks::new();
        let mut ground = Ground::new();
        let jobs: Vec<JobId> = (60..80).map(id).collect();
        let mut moved = Vec::new();
        for (at, job) in jobs.iter().enumerate() {
            ground.job(job.clone(), MOVED.replace("moved", &format!("moved{at}")));
            moved.push(ground.pid(&format!("moved{at}")).await);
        }
        let sid = our_session().unwrap();
        let mut asks = tokio::task::JoinSet::new();
        for (at, job) in jobs.iter().cloned().enumerate() {
            asks.spawn(async move { (at, LOOKS.signal(&job, sid, Signal::Kill).await) });
        }
        while let Some(told) = asks.join_next().await {
            let (at, found) = told.unwrap();
            // `timeout` leads the group, what it runs beside it.
            assert!(found.contains(&moved[at]), "{at}: {found:?}");
            assert!(!moved.iter().enumerate().any(|(other, pid)| other != at && found.contains(pid)), "{at}: {found:?}");
        }
        let taken = LOOKS.taken.load(std::sync::atomic::Ordering::Relaxed);
        assert!(taken <= 3, "{taken} looks for {} jobs", jobs.len());
        // Nothing waits: the next to ask begins a look of its own.
        assert!(LOOKS.signal(&id(59), sid, Signal::Kill).await.is_empty());
        assert_eq!(LOOKS.taken.load(std::sync::atomic::Ordering::Relaxed), taken + 1);
        // It answers before it sees that no more is asked.
        for _ in 0..400 {
            if !LOOKS.asked().looking {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(!LOOKS.asked().looking);
        stop_all_because(RESTART).await;
    }

    /// A look that never began or stopped short answers those that wait, and
    /// the next to ask begins another.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_look_that_stops_short_holds_up_no_job() {
        static LOOKS: Looks = Looks::new();
        let (found, told) = tokio::sync::oneshot::channel();
        *LOOKS.asked() = Asked { waiting: vec![Ask { job: id(58), sid: 1, signal: pill_platform::process::os::Signal::Kill, found }], looking: true };
        drop(Looker { looks: &LOOKS, done: false });
        assert!(told.await.is_err());
        assert!(LOOKS.signal(&id(58), i32::MAX, pill_platform::process::os::Signal::Kill).await.is_empty());
        assert_eq!(LOOKS.taken.load(std::sync::atomic::Ordering::Relaxed), 1);
    }

    /// Where the node starts scopes, a job's shell starts in one of its own,
    /// in place: the pid its group and ledger go by, in its folder, with its
    /// environment, its command as it was written; and a stop ends it as it
    /// ends any, sparing what it detached.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_job_starts_in_a_scope_of_its_own_and_is_stopped_as_any() {
        if ran_on_its_own("a_job_starts_in_a_scope_of_its_own_and_is_stopped_as_any") {
            return;
        }
        use crate::systemd_scope::{Manager, Scope, set_test_jobs, tests::linux::fake_run};
        let mut ground = Ground::new();
        let _attached = attach_ledger(&ground.dir);
        set_test_jobs(Some(Scope { run: fake_run(&ground.dir, false), manager: Manager::User, bus: vec![("PILL_TEST_BUS".into(), "here".into())], literal: true, before: None }));
        let seen = ground.job(id(82), format!("echo \"$$ $PILL_JOB $PILL_TEST_BUS $PWD\"; {DETACH}; {MOVED}; :"));
        let (detached, moved) = (ground.pid("detached").await, ground.pid("moved").await);
        until_detached(detached).await;
        let group = group_of(&id(82)).await;
        assert_moved(moved, group);
        assert_eq!(ground.recorded(&id(82)), Some((group, group)));
        let said = std::fs::read_to_string(ground.at("said")).unwrap();
        assert_eq!(said.lines().take(9).collect::<Vec<_>>(), ["--user", "--scope", "--quiet", "--collect", "--expand-environment=no", &format!("--description=Pill job {}", id(82)), "--", "/bin/sh", "-c"]);
        stop(&StopJob { job: id(82) });
        let got = seen.until_ended().await;
        assert_eq!(text(&got, JobStream::Stdout), format!("{group} {} here {}\n", id(82), ground.dir.canonicalize().unwrap().display()));
        assert!(matches!(got.last().unwrap().out, JobOutKind::Ended { stopped: true, .. }), "{got:?}");
        assert!(!alive(moved) && alive(detached));
        ground.until_forgotten(&id(82)).await;
        set_test_jobs(None);
    }

    /// A job runs though no scope does: directly at once where `systemd-run`
    /// is gone; where it says it started none, that job says so, and those
    /// after it run directly. One that fails for its own reasons keeps the
    /// scope for the next.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_job_runs_directly_where_no_scope_starts() {
        use crate::systemd_scope::{Manager, Scope, set_test_jobs, tests::linux::fake_run};
        let ground = Ground::new();
        let scope = |run| Some(Scope { run, manager: Manager::System, bus: Vec::new(), literal: false, before: None });
        let ran = async |n: u8, command: &str| {
            let got = ground.job(id(n), command.into()).until_ended().await;
            (text(&got, JobStream::Stdout), got.last().unwrap().out.clone())
        };
        let ended = |code| JobOutKind::Ended { exit_code: Some(code), stopped: false };
        set_test_jobs(scope(ground.at("gone")));
        assert_eq!(ran(83, "echo ran").await, ("ran\n".into(), ended(0)));

        set_test_jobs(scope(fake_run(&ground.dir, false)));
        assert_eq!(ran(84, "echo own; exit 1").await, ("own\n".into(), ended(1)));
        tokio::time::sleep(Duration::from_millis(500)).await;
        std::fs::remove_file(ground.at("said")).unwrap();
        assert_eq!(ran(85, "echo ran").await, ("ran\n".into(), ended(0)));
        assert!(ground.at("said").exists(), "the next job still through systemd-run");
        // One told of another bus never asks that for a scope.
        std::fs::remove_file(ground.at("said")).unwrap();
        let seen = Seen::default();
        spawn_with(seen.clone(), id(88), "echo $XDG_RUNTIME_DIR".into(), ground.dir.clone(), vec![("XDG_RUNTIME_DIR".into(), "/elsewhere".into())]);
        assert_eq!(text(&seen.until_ended().await, JobStream::Stdout), "/elsewhere\n");
        assert!(!ground.at("said").exists(), "systemd-run was run with the job's own bus");

        set_test_jobs(scope(fake_run(&ground.dir, true)));
        assert_eq!(ran(86, "echo ran").await, (String::new(), ended(1)));
        for _ in 0..400 {
            if crate::systemd_scope::for_jobs().is_none() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(ran(87, "echo ran").await, ("ran\n".into(), ended(0)));
        set_test_jobs(None);
    }

    /// A `systemd-run` that gives up only long after it was started, as with a
    /// manager that does not answer: that job says so, and those after it run
    /// directly.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_scope_that_fails_late_turns_later_jobs_direct() {
        use crate::systemd_scope::{Manager, Scope, for_jobs, set_test_jobs, tests::linux::script_run};
        let ground = Ground::new();
        // A check (`true` alone, no `-c`) is told at once.
        let run = script_run(&ground.dir, "case \"$*\" in *' -c '*) sleep 5.3;; esac\necho 'Failed to start transient scope unit: Connection timed out' >&2\nexit 1\n");
        set_test_jobs(Some(Scope { run, manager: Manager::System, bus: Vec::new(), literal: false, before: None }));
        let got = ground.job(id(25), "echo ran".into()).until_ended().await;
        assert_eq!(got.last().unwrap().out, JobOutKind::Ended { exit_code: Some(1), stopped: false });
        for _ in 0..400 {
            if for_jobs().is_none() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(for_jobs().is_none(), "the scope was never checked again");
        let got = ground.job(id(26), "echo ran".into()).until_ended().await;
        assert_eq!(text(&got, JobStream::Stdout), "ran\n");
        set_test_jobs(None);
    }

    /// Jobs that end with 1 for their own reasons have the scope checked
    /// once, however many end so while that goes on or soon after; one that
    /// was stopped never has it checked, whatever it ends with, and whether
    /// its output closed with it or what it detached still holds that open.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn failing_jobs_share_one_check_and_a_stopped_one_asks_for_none() {
        use crate::systemd_scope::{Manager, Scope, for_jobs, set_test_jobs, tests::linux::script_run};
        let mut ground = Ground::new();
        let dir = ground.dir.clone();
        let checks = move || std::fs::read_to_string(dir.join("checks")).unwrap_or_default().lines().count();
        let body = format!("case \"$*\" in *' -c '*) ;; *) echo check >> '{}'; sleep 1;; esac\nwhile [ \"$1\" != -- ]; do shift; done\nshift\nexec \"$@\"\n", ground.at("checks").display());
        set_test_jobs(Some(Scope { run: script_run(&ground.dir, &body), manager: Manager::System, bus: Vec::new(), literal: false, before: None }));
        for (n, by_node, held) in [(27, false, false), (28, true, false), (17, false, true), (18, true, true)] {
            for file in ["up", "detached"] {
                let _ = std::fs::remove_file(ground.at(file));
            }
            let holds = if held { format!("({SETSID} sh -c 'echo $$ > detached; exec sleep 120' </dev/null &); ") } else { String::new() };
            let seen = ground.job(id(n), format!("trap 'exit 1' TERM; {holds}echo > up; while :; do sleep 0.02; done"));
            for _ in 0..400 {
                if ground.at("up").exists() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            let holder = if held { Some(ground.pid("detached").await) } else { None };
            if let Some(holder) = holder {
                until_detached(holder).await;
            }
            if by_node {
                stop_these(|job| *job == id(n), Some(RESTART)).await;
            } else {
                stop(&StopJob { job: id(n) });
            }
            let got = seen.until_ended().await;
            let end = &got.last().unwrap().out;
            assert!(if by_node { matches!(end, JobOutKind::Failed { .. }) } else { *end == JobOutKind::Ended { exit_code: Some(1), stopped: true } }, "{got:?}");
            assert!(holder.is_none_or(alive), "what holds the output ended with the job: {got:?}");
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert_eq!(checks(), 0, "a stopped job had the scope checked");
        let jobs: Vec<Seen> = (29..35).map(|n| ground.job(id(n), "exit 1".into())).collect();
        for seen in &jobs {
            seen.until_ended().await;
        }
        tokio::time::sleep(Duration::from_millis(1500)).await;
        assert_eq!(checks(), 1, "one check at a time");
        ground.job(id(35), "exit 1".into()).until_ended().await;
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert_eq!(checks(), 1, "one that went well stands for a while");
        assert!(for_jobs().is_some());
        set_test_jobs(None);
    }

    /// The node's part in [`a_units_restart_spares_what_a_job_detached`]: run
    /// by systemd as a service, it starts as the node does (what an earlier
    /// run left is swept, then the ledger, then the scopes) and runs one job,
    /// in a folder named for how many times it has started, until its SIGTERM;
    /// then how that job ended is in `ended` there.
    #[cfg(target_os = "linux")]
    fn serve_as_a_unit(dir: &std::path::Path) {
        let mark = std::env::var(crate::process::MARK).unwrap();
        crate::process::stop_orphans(&mark, None, Some(dir));
        let _attached = attach_ledger(dir);
        let scopes = crate::systemd_scope::start(dir, false);
        let n = (1..).find(|n: &u8| !dir.join(n.to_string()).exists()).unwrap();
        let folder = dir.join(n.to_string());
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(folder.join("active"), scopes.is_active().to_string()).unwrap();
        tokio::runtime::Runtime::new().unwrap().block_on(async {
            let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).unwrap();
            let seen = Seen::default();
            spawn(seen.clone(), id(n), format!("{DETACH}; ({MOVED} >/dev/null 2>&1 &); sleep 120 & echo $! > grouped; wait"), folder.clone());
            term.recv().await;
            stop_all_because(RESTART).await;
            std::fs::write(folder.join("ended"), format!("{:?}", seen_now(&seen).last().map(|last| &last.out))).unwrap();
        });
        scopes.shutdown();
    }

    /// A node systemd runs as a service with `KillMode=mixed`, as the
    /// installer writes it: what its job detached outlives a restart of the
    /// unit and a crash of the node, where all else of the job ends, and no
    /// scope is left once it is gone. With scopes off it ends with the unit.
    /// Ignored: it needs systemd (`systemd-run`, as root or a lingering user).
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore]
    fn a_units_restart_spares_what_a_job_detached() {
        const NAME: &str = "jobs::tests::a_units_restart_spares_what_a_job_detached";
        const DIR: &str = "PILL_TEST_UNIT_DIR";
        if let Some(dir) = std::env::var_os(DIR) {
            return serve_as_a_unit(std::path::Path::new(&dir));
        }
        tokio::runtime::Runtime::new().unwrap().block_on(restart_a_unit(NAME, DIR));
    }

    #[cfg(target_os = "linux")]
    async fn restart_a_unit(name: &str, dir: &str) {
        // SAFETY: geteuid only reads this process's id.
        let manager: &[&str] = if unsafe { libc::geteuid() } == 0 { &[] } else { &["--user"] };
        let run = |program: &str, args: &[&str]| {
            let out = std::process::Command::new(program).args(manager).args(args).output().unwrap();
            assert!(out.status.success(), "{program} {args:?}: {}", String::from_utf8_lossy(&out.stderr));
            String::from_utf8(out.stdout).unwrap()
        };
        let gone = async |pid: i32| {
            for _ in 0..500 {
                if !alive(pid) {
                    return true;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            false
        };
        for scoped in [true, false] {
            let mut ground = Ground::new();
            let unit = format!("{}.service", ground.mark);
            let exe = std::env::current_exe().unwrap();
            let set = |name: &str, value: &str| format!("--setenv={name}={value}");
            run(
                "systemd-run",
                &[
                    "--quiet", "--collect", &format!("--unit={unit}"), "-p", "KillMode=mixed", "-p", "Restart=on-failure", "-p", "RestartSec=1",
                    &set(dir, ground.dir.to_str().unwrap()), &set(crate::process::MARK, &ground.mark), &set(crate::systemd_scope::OFF_VAR, if scoped { "1" } else { "0" }),
                    "--", exe.to_str().unwrap(), "--ignored", "--exact", name, "--nocapture",
                ],
            );
            for (n, by) in [(1, "restart"), (2, "crash"), (3, "stop")] {
                let case = format!("scopes: {scoped}, by a {by}");
                let (detached, moved, grouped) = (ground.pid(&format!("{n}/detached")).await, ground.pid(&format!("{n}/moved")).await, ground.pid(&format!("{n}/grouped")).await);
                until_detached(detached).await;
                assert_eq!(std::fs::read_to_string(ground.at(&format!("{n}/active"))).unwrap(), scoped.to_string(), "{case}");
                let cgroup = |pid: i32| std::fs::read_to_string(format!("/proc/{pid}/cgroup")).unwrap();
                for pid in [detached, moved, grouped] {
                    assert_eq!(cgroup(pid).trim_end().ends_with(".scope"), scoped, "{case}: {}", cgroup(pid));
                }
                if scoped {
                    // systemd stops the node's unit first where both are to stop.
                    let scope = cgroup(grouped);
                    let scope = scope.trim_end().rsplit('/').next().unwrap();
                    let order = run("systemctl", &["show", "--property=Before", "--value", scope]);
                    assert!(order.split_whitespace().any(|before| before == unit), "{case}: {scope} is before {order}");
                }
                match by {
                    "restart" => drop(run("systemctl", &["restart", &unit])),
                    "crash" => drop(run("systemctl", &["kill", "--signal=KILL", "--kill-whom=main", &unit])),
                    _ => drop(run("systemctl", &["stop", &unit])),
                }
                assert!(gone(moved).await && gone(grouped).await, "{case}: what was the job's own outlived it");
                if by != "stop" {
                    // Past the next start's sweep.
                    ground.pid(&format!("{}/grouped", n + 1)).await;
                }
                assert_eq!(alive(detached), scoped, "{case}: what the job detached");
                let scopes = || run("systemctl", &["list-units", "--all", "--no-legend", "--type=scope"]).matches(&format!("Pill job {}", id(n))).count();
                assert_eq!(scopes(), usize::from(scoped), "{case}");
                // SAFETY: a signal to a process this test had started.
                unsafe { libc::kill(detached, libc::SIGKILL) };
                for _ in 0..500 {
                    if scopes() == 0 {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
                assert_eq!(scopes(), 0, "{case}: a scope is left with nothing in it");
            }
        }
    }

    /// The ledgers of dead nodes, of an earlier boot, of this process before
    /// an `exec`, and those that cannot be read go as the node attaches its
    /// own; another node's that still runs stays.
    #[cfg(unix)]
    #[test]
    fn attaching_the_ledger_removes_stale_ones_and_no_live_nodes() {
        if ran_on_its_own("attaching_the_ledger_removes_stale_ones_and_no_live_nodes") {
            return;
        }
        let mut ground = Ground::new();
        let dir = ground.at(LEDGER_DIR);
        std::fs::create_dir_all(&dir).unwrap();
        let mut other = std::process::Command::new("sleep").arg("120").spawn().unwrap();
        let mut ended = std::process::Command::new("sleep").arg("120").spawn().unwrap();
        ground.ends.extend([other.id() as i32, ended.id() as i32]);
        let node = |pid: u32| LedgerNode { pid: pid as i32, start: start_time(pid as i32).unwrap() };
        let (live, unreaped, me) = (node(other.id()), node(ended.id()), this_node().unwrap());
        ended.kill().unwrap();
        for _ in 0..200 {
            if !crate::process::alive(unreaped.pid) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let gone = LedgerNode { pid: i32::MAX, start: 1 };
        let earlier = LedgerNode { pid: me.pid, start: me.start.wrapping_add(1) };
        let write = |name: String, node: LedgerNode, boot_id: Option<&str>| {
            // A job that is there: itself, so each ledger would name it.
            let jobs = vec![LedgerJob { job: id(99), pid: live.pid, start: live.start, pgid: live.pid, sid: Some(live.pid) }];
            std::fs::write(dir.join(name), serde_json::to_vec(&LedgerFile { node, boot_id: boot_id.map(str::to_owned), jobs }).unwrap()).unwrap();
        };
        write(live.file(), live, None);
        assert_eq!(recorded_orphans(&ground.dir), RecordedJobs::default(), "a live node's jobs are its own");
        for node in [gone, unreaped, earlier, me] {
            write(node.file(), node, None);
        }
        for node in [gone, me, live] {
            write(format!("{}.tmp", node.file()), node, None);
        }
        std::fs::write(dir.join("5-5.json"), "{\"node\":").unwrap();
        let mut kept = vec![live.file(), format!("{}.tmp", live.file())];
        if cfg!(target_os = "linux") {
            write("7-7.json".into(), LedgerNode { pid: live.pid, start: live.start }, Some("an-earlier-boot"));
        }
        let before = std::fs::read_dir(&dir).unwrap().count();
        assert_eq!(recorded_orphans(&ground.dir), RecordedJobs { pids: vec![live.pid], pgids: vec![live.pid], sessions: vec![(id(99).to_string(), live.pid)] }, "each job once");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), before, "reading them changes nothing");

        let attached = attach_ledger(&ground.dir);
        let left = || {
            let mut names: Vec<String> = std::fs::read_dir(&dir).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect();
            names.sort();
            names
        };
        kept.sort();
        assert_eq!(left(), kept);
        drop(attached);
        assert_eq!(left(), kept);
        for child in [&mut other, &mut ended] {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    /// [#44028] A stopping node refuses every job, saying it never ran and
    /// why; a draining one refuses a remote command alone, and runs every
    /// other job: the hub's own, a member's, a thread's on its own machine,
    /// named or not.
    #[test]
    fn a_job_is_refused_on_arrival_only_while_the_node_stops_or_for_a_remote_command_while_it_drains() {
        for remote in [false, true] {
            for draining in [false, true] {
                assert_eq!(arrival_refusal(true, draining, remote, || RESTART.into(), || unreachable!()), Some(job_stopping_reason(RESTART)), "stopping: remote {remote}, draining {draining}");
            }
            assert_eq!(arrival_refusal(false, false, remote, || unreachable!(), || unreachable!()), None, "neither: remote {remote}");
        }
        let drain = "draining for 0.1.1-redpill.40 (waiting on 2 active turns, 1 job; up to ~6m left; check record_rows nodes)";
        let refused = arrival_refusal(false, true, true, || unreachable!(), || drain.into()).unwrap();
        assert_eq!(refused, format!("{JOB_DRAINING_REFUSED}: {drain}"));
        assert!(pill_proto::wire::is_node_shutdown_job_failure(&refused), "the hub knows to send it again");
        assert_eq!(arrival_refusal(false, true, true, || unreachable!(), String::new).as_deref(), Some(JOB_DRAINING_REFUSED), "nothing more to say");
        assert_eq!(arrival_refusal(false, true, false, || unreachable!(), || unreachable!()), None, "any job but a remote command runs while it drains");
        assert!(pill_proto::wire::is_node_shutdown_job_failure(&job_stopping_reason(RESTART)));
    }

    /// [#44028] A job the node's stop cuts (a restart onto an update) keeps
    /// the output it printed up to the cut and fails saying why, never as a
    /// member's stop; the stop returns only once both are handed over.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_job_the_nodes_stop_cuts_keeps_its_output_and_fails_saying_why() {
        let seen = Seen::default();
        spawn(seen.clone(), id(14), "printf 'partial\\n'; echo half >&2; exec sleep 30".into(), std::env::temp_dir());
        group_of(&id(14)).await;
        for _ in 0..400 {
            if text(&seen_now(&seen), JobStream::Stdout) == "partial\n" && text(&seen_now(&seen), JobStream::Stderr) == "half\n" {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let began = std::time::Instant::now();
        stop_these(|j| *j == id(14), Some(RESTART)).await;
        assert!(began.elapsed() < Duration::from_millis(2500), "it took {:?}", began.elapsed());
        // Handed over by the time the stop returns, unwaited.
        let got = seen_now(&seen);
        assert!(!running_ids().contains(&id(14)), "the stop returned before the job ended");
        assert_eq!(text(&got, JobStream::Stdout), "partial\n");
        assert_eq!(text(&got, JobStream::Stderr), "half\n");
        assert_eq!(got.last().unwrap().out, JobOutKind::Failed { reason: job_stopped_reason(RESTART) }, "cut while it ran: {got:?}");
        assert_eq!(got.iter().filter(|o| matches!(o.out, JobOutKind::Ended { .. } | JobOutKind::Failed { .. })).count(), 1, "one end: {got:?}");
    }

    /// [#44028] A job a member stopped before the node's stop came still
    /// ends as stopped: the node's stop never says it was cut.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_job_a_member_stopped_before_the_nodes_stop_still_ends_as_stopped() {
        let seen = Seen::default();
        spawn(seen.clone(), id(15), "exec sleep 30".into(), std::env::temp_dir());
        group_of(&id(15)).await;
        stop(&StopJob { job: id(15) });
        stop_these(|j| *j == id(15), Some(RESTART)).await;
        let got = seen.until_ended().await;
        assert!(matches!(got.last().unwrap().out, JobOutKind::Ended { stopped: true, .. }), "{got:?}");
        assert!(!got.iter().any(|o| matches!(o.out, JobOutKind::Failed { .. })), "{got:?}");
        assert!(!running_ids().contains(&id(15)));
    }

    /// [#44028] A job still starting when the node's stop cuts it never
    /// runs, and fails saying it never ran, and why.
    #[tokio::test]
    async fn a_job_still_starting_when_the_nodes_stop_cuts_it_fails_saying_why() {
        let seen = Seen::default();
        let marker = std::env::temp_dir().join(format!("pill-job-cut-start-{}", std::process::id()));
        let _ = std::fs::remove_file(&marker);
        spawn(seen.clone(), id(16), format!("touch '{}'", marker.display()), std::env::temp_dir());
        assert_eq!(table().running.get(&id(16)).cloned(), Some(Run::Starting { stopped: false, shutdown: None, node_stop: false }));
        stop_these(|j| *j == id(16), Some(RESTART)).await;
        let got = seen_now(&seen);
        assert!(!running_ids().contains(&id(16)), "the stop returned before the job ended");
        assert_eq!(got, vec![JobOut { job: id(16), out: JobOutKind::Failed { reason: job_stopping_reason(RESTART) } }], "it never ran");
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(!marker.exists(), "a job cut while it started ran");
    }

    /// A job the node's stop cuts after its last look for a stop, as its
    /// process is being made: that process was there, so it fails as cut
    /// while it ran, never as one that never ran.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_job_the_nodes_stop_cuts_as_its_process_is_made_fails_as_cut_while_it_ran() {
        let seen = Seen::default();
        // Past the look [`run_claimed`] makes, its process not made yet.
        assert!(claim(&seen, &id(31)));
        let stopping = tokio::spawn(stop_these(|j| *j == id(31), Some(RESTART)));
        while !table().running.get(&id(31)).is_some_and(Run::stopped) {
            tokio::task::yield_now().await;
        }
        assert_eq!(table().running.get(&id(31)).cloned(), Some(Run::Starting { stopped: true, shutdown: Some(RESTART.into()), node_stop: true }));
        run_spawned(seen.clone(), id(31), "exec sleep 30".into(), std::env::temp_dir(), Vec::new()).await;
        stopping.await.unwrap();
        let got = seen_now(&seen);
        assert_eq!(got, vec![JobOut { job: id(31), out: JobOutKind::Failed { reason: job_stopped_reason(RESTART) } }]);
        assert!(!running_ids().contains(&id(31)));
    }

    #[tokio::test]
    async fn a_folder_that_is_not_there_fails_the_job_in_plain_words() {
        let seen = Seen::default();
        spawn(seen.clone(), id(3), "true".into(), "/nowhere/at/all".into());
        let got = seen.until_ended().await;
        let JobOutKind::Failed { reason } = &got[0].out else { panic!("{got:?}") };
        assert_eq!(reason, "This thread's folder isn't on its machine any more");
        assert!(!reason.contains('/'), "no path on screen");
        assert!(!running_ids().contains(&id(3)));
    }

    /// The node's line, as a job's sink.
    #[cfg(unix)]
    #[derive(Clone)]
    struct Line(Arc<crate::link::Link>);

    #[cfg(unix)]
    impl Sink for Line {
        fn send(&self, out: JobOut) {
            self.0.job(out);
        }
    }

    /// A job that ends while the hub is away is named by every hello made
    /// before its end has gone out: running, then waiting for the line.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_hello_names_a_job_until_its_end_has_gone_out() {
        let link = Arc::new(crate::link::Link::new());
        spawn(Line(link.clone()), id(8), "sleep 0.2; exit 0".into(), std::env::temp_dir());
        let mut seen_waiting = false;
        for _ in 0..400 {
            let named = hello_ids(|| link.jobs_waiting());
            assert!(named.contains(&id(8)), "a hello made now would not name the job");
            if !running_ids().contains(&id(8)) {
                seen_waiting = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert!(seen_waiting, "the job never ended");
        // Its end waits on the line, and a hello still names it.
        assert!(link.jobs_waiting().contains(&id(8)));
        assert_eq!(hello_ids(|| link.jobs_waiting()).iter().filter(|j| **j == id(8)).count(), 1, "named once");
    }

    impl Folders for Arc<crate::store::Store> {
        fn store(&self) -> &crate::store::Store {
            self
        }

        fn kept_off(&self, _thread: &pill_proto::ThreadId) -> bool {
            false
        }

        fn kept_off_cached(&self, _thread: &pill_proto::ThreadId) -> Option<bool> {
            Some(false)
        }
    }

    /// No command of a thread kept in an Isolated VM, with one now or not, or
    /// of a bare helper under it, runs on the machine, in its own folder or
    /// one the job names; nor of one whose line does not read. A thread
    /// beside runs its own.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn no_job_runs_on_the_machine_under_an_isolated_thread() {
        let place = crate::node::test_node::Place::new("jobs-vm");
        let node = place.node().await;
        let parent = place.thread(node.store(), "parent", None);
        let helper = place.thread(node.store(), "helper", Some(&parent));
        let deeper = place.thread(node.store(), "deeper", Some(&helper));
        let unread = place.thread(node.store(), "unread", None);
        let beside = place.thread(node.store(), "beside", None);
        node.store().hold_db_for_test().execute("UPDATE threads SET parent = 'no thread' WHERE thread = ?1", [unread.thread.as_str()]).unwrap();
        // Written past the store, which noted no parent as it made the row:
        // out of memory, as after a restart, so the row itself is read.
        node.store().uncache_parent_for_test(&unread.thread);
        let order = |row: &crate::store::ThreadRow| RunJob { job: id(40), thread: row.thread.clone(), command: "true".into(), isolated: false, env: Default::default(), folder: None, remote: false };
        assert_eq!(refusal(&order(&parent), &node.shared.vm), None);
        node.shared.vm.keep_in(parent.thread.as_str()).unwrap();
        assert_eq!(node.shared.vm.id_for(parent.thread.as_str()), None);
        assert_eq!(refusal(&order(&parent), &node.shared.vm), Some(ISOLATED), "kept in, with no VM now");
        assert_eq!(refusal(&order(&beside), &node.shared.vm), None);

        let mut n = 40;
        for (row, runs) in [(&parent, false), (&helper, false), (&deeper, false), (&unread, false), (&beside, true)] {
            for named in [false, true] {
                n += 1;
                let marker = place.data().join(format!("ran-{n}"));
                let command = format!("touch '{}'", marker.display());
                let seen = Seen::default();
                if named {
                    run_in_folder(seen.clone(), node.clone(), id(n), Some(row.thread.clone()), command, place.work(), Vec::new());
                } else {
                    run_in_thread(seen.clone(), node.clone(), id(n), row.thread.clone(), command, Vec::new());
                }
                let got = seen.until_ended().await;
                let end = if runs { JobOutKind::Ended { exit_code: Some(0), stopped: false } } else { JobOutKind::Failed { reason: UNDER_ISOLATED.into() } };
                assert_eq!(got.last().unwrap().out, end, "{}, a folder named: {named}", row.title);
                assert_eq!(marker.exists(), runs, "{}, a folder named: {named}", row.title);
                assert!(!running_ids().contains(&id(n)));
            }
        }
        node.engine.shutdown().await;
    }

    /// A job of `thread` that makes a file, in a folder it names or in
    /// the thread's own: how it ended, and whether the file was made.
    #[cfg(unix)]
    async fn ran(place: &crate::node::test_node::Place, node: &Arc<Node>, job: JobId, thread: &pill_proto::ThreadId, named: bool) -> (JobOutKind, bool) {
        let marker = place.data().join(format!("ran-{job}"));
        let command = format!("touch '{}'", marker.display());
        let seen = Seen::default();
        if named {
            run_in_folder(seen.clone(), node.clone(), job, Some(thread.clone()), command, place.work(), Vec::new());
        } else {
            run_in_thread(seen.clone(), node.clone(), job, thread.clone(), command, Vec::new());
        }
        let end = seen.until_ended().await.pop().unwrap().out;
        (end, marker.exists())
    }

    /// While the node's store is held by someone else throughout, a job of a
    /// thread in memory runs to its end, and one of a bare helper under a
    /// thread kept in an Isolated VM is still refused.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_busy_store_holds_up_no_job_and_lets_none_out_of_its_vm() {
        let place = crate::node::test_node::Place::new("jobs-busy");
        let node = place.node().await;
        let parent = place.thread(node.store(), "parent", None);
        let helper = place.thread(node.store(), "helper", Some(&parent));
        let beside = place.thread(node.store(), "beside", None);
        let under = place.thread(node.store(), "under", Some(&beside));
        node.shared.vm.keep_in(parent.thread.as_str()).unwrap();

        let (held_tx, held_rx) = std::sync::mpsc::channel();
        let (go_tx, go_rx) = std::sync::mpsc::channel::<()>();
        let holding = node.clone();
        let holder = std::thread::spawn(move || {
            let _db = holding.store().hold_db_for_test();
            held_tx.send(()).unwrap();
            let _ = go_rx.recv();
        });
        held_rx.recv().unwrap();

        let mut n = 70;
        for (row, runs) in [(&beside, true), (&under, true), (&parent, false), (&helper, false)] {
            for named in [false, true] {
                n += 1;
                let what = format!("{}, a folder named: {named}", row.title);
                let end = if runs { JobOutKind::Ended { exit_code: Some(0), stopped: false } } else { JobOutKind::Failed { reason: UNDER_ISOLATED.into() } };
                let got = tokio::time::timeout(Duration::from_secs(5), ran(&place, &node, id(n), &row.thread, named)).await.unwrap_or_else(|_| panic!("{what}: it waited on the store"));
                assert_eq!(got, (end, runs), "{what}");
            }
        }
        assert!(!holder.is_finished(), "the store was held throughout");
        go_tx.send(()).unwrap();
        holder.join().unwrap();
        node.engine.shutdown().await;
    }

    /// A thread memory does not know, as after a restart, is looked for in the
    /// store, and never runs on the machine where that finds a thread above it
    /// kept in an Isolated VM, a parent that does not read, or no thread at
    /// all; one with none above it runs.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_thread_not_in_memory_runs_only_where_the_store_says_it_may() {
        let place = crate::node::test_node::Place::new("jobs-cold");
        let node = place.node().await;
        let parent = place.thread(node.store(), "parent", None);
        let helper = place.thread(node.store(), "helper", Some(&parent));
        let deeper = place.thread(node.store(), "deeper", Some(&helper));
        let unread = place.thread(node.store(), "unread", None);
        let beside = place.thread(node.store(), "beside", None);
        node.shared.vm.keep_in(parent.thread.as_str()).unwrap();
        node.store().hold_db_for_test().execute("UPDATE threads SET parent = 'no thread' WHERE thread = ?1", [unread.thread.as_str()]).unwrap();
        let absent: pill_proto::ThreadId = pill_proto::IdGen::new().id(1_700_000_000_000);

        let kept = || JobOutKind::Failed { reason: UNDER_ISOLATED.into() };
        let not_here = JobOutKind::Failed { reason: "This thread isn't on that machine".into() };
        let ended = JobOutKind::Ended { exit_code: Some(0), stopped: false };
        let mut n = 80;
        for (what, thread, end) in [
            ("under one kept in", &helper.thread, kept()),
            ("further under it", &deeper.thread, kept()),
            ("a parent that does not read", &unread.thread, kept()),
            ("never here", &absent, not_here),
            ("none above it", &beside.thread, ended),
        ] {
            for named in [false, true] {
                n += 1;
                for row in [&parent, &helper, &deeper, &unread, &beside] {
                    node.store().uncache_parent_for_test(&row.thread);
                }
                assert_eq!(node.kept_off_cached(thread), None, "{what}: memory knows it");
                let runs = matches!(end, JobOutKind::Ended { .. });
                assert_eq!(ran(&place, &node, id(n), thread, named).await, (end.clone(), runs), "{what}, a folder named: {named}");
            }
        }
        // Only the thread above it is out of memory.
        assert!(node.kept_off(&deeper.thread));
        node.store().uncache_parent_for_test(&helper.thread);
        assert_eq!(node.kept_off_cached(&deeper.thread), None);
        assert_eq!(ran(&place, &node, id(91), &deeper.thread, false).await, (kept(), false));
        node.engine.shutdown().await;
    }

    /// A job of a helper whose own parent, or one further above, has no row
    /// here any more never runs on the machine, kept in a VM above that or not,
    /// and whether memory knew the line before or knows nothing of it. A
    /// thread with no row itself is still said not to be here.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn no_job_runs_on_the_machine_where_a_thread_above_it_is_gone() {
        let place = crate::node::test_node::Place::new("jobs-gone");
        let node = place.node().await;
        for isolated in [true, false] {
            let parent = place.thread(node.store(), "parent", None);
            let middle = place.thread(node.store(), "middle", Some(&parent));
            let helper = place.thread(node.store(), "helper", Some(&middle));
            let deeper = place.thread(node.store(), "deeper", Some(&helper));
            if isolated {
                node.shared.vm.keep_in(parent.thread.as_str()).unwrap();
            }
            assert_eq!(node.kept_off_cached(&deeper.thread), Some(isolated), "the line is in memory");
            node.store().forget_thread(&middle.thread).unwrap();
            let kept = JobOutKind::Failed { reason: UNDER_ISOLATED.into() };
            let not_here = JobOutKind::Failed { reason: "This thread isn't on that machine".into() };
            for cold in [false, true] {
                for (what, thread, end) in [("its parent gone", &helper.thread, &kept), ("one further above gone", &deeper.thread, &kept), ("gone itself", &middle.thread, &not_here)] {
                    for named in [false, true] {
                        if cold {
                            for row in [&parent, &middle, &helper, &deeper] {
                                node.store().uncache_parent_for_test(&row.thread);
                            }
                        }
                        let what = format!("{what}, isolated: {isolated}, cold: {cold}, a folder named: {named}");
                        assert_eq!(node.kept_off_cached(thread), None, "{what}: memory tells of it");
                        assert_eq!(ran(&place, &node, pill_proto::IdGen::new().id(1_700_000_000_000), thread, named).await, (end.clone(), false), "{what}");
                    }
                }
            }
        }
        node.engine.shutdown().await;
    }

    /// A remote command of a thread that was kept in an Isolated VM here, has
    /// none now and has gone to another machine runs; a job of its own does
    /// not. With a VM of its still here, or where the hub says it is isolated,
    /// neither does.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_remote_command_runs_though_its_thread_was_once_kept_in_a_vm_here() {
        let place = crate::node::test_node::Place::new("jobs-remote-vm");
        let with_vm: pill_proto::ThreadId = pill_proto::IdGen::new().id(1_700_000_000_000);
        place.vm_left_for(&with_vm, "vm-1");
        let node = place.node().await;
        node.shared.settings.write().unwrap().remote_commands = true;
        let gone = place.thread(node.store(), "gone", None).thread;
        node.shared.vm.keep_in(gone.as_str()).unwrap();
        assert!(node.shared.vm.is_kept_in(gone.as_str()) && node.shared.vm.id_for(gone.as_str()).is_none());
        // The VM alone is enough: its thread is not marked as kept in.
        node.shared.vm.let_out(with_vm.as_str()).unwrap();
        assert!(!node.shared.vm.is_kept_in(with_vm.as_str()) && node.shared.vm.id_for(with_vm.as_str()).is_some());

        let mut n = 60;
        for (thread, remote, isolated, runs) in [(&gone, true, false, true), (&gone, false, false, false), (&gone, true, true, false), (&with_vm, true, false, false), (&with_vm, false, false, false)] {
            n += 1;
            let what = format!("{thread}, remote: {remote}, isolated: {isolated}");
            let marker = place.data().join(format!("ran-{n}"));
            let folder = Some(place.work().to_string_lossy().into_owned());
            let order = RunJob { job: id(n), thread: thread.clone(), command: format!("touch '{}'", marker.display()), isolated, env: Default::default(), folder, remote };
            assert_eq!(refusal(&order, &node.shared.vm), (!runs).then_some(ISOLATED), "{what}");
            run(&node, order);
            if !runs {
                assert!(!running_ids().contains(&id(n)), "{what}: it was taken");
            }
            for _ in 0..400 {
                if !running_ids().contains(&id(n)) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
            assert_eq!(marker.exists(), runs, "{what}");
        }
        node.engine.shutdown().await;
    }

    fn a_store_with(folder: &std::path::Path) -> (Arc<crate::store::Store>, pill_proto::ThreadId, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("pill-job-store-{}", uuid::Uuid::new_v4()));
        let store = Arc::new(crate::store::Store::open(&dir.join("node.sqlite3")).unwrap());
        let thread: pill_proto::ThreadId = pill_proto::IdGen::new().id(1_700_000_000_000);
        store
            .add_thread(&crate::store::ThreadRow {
                thread: thread.clone(),
                chat: format!("chat-{thread}"),
                title: "t".into(),
                harness: "mock".into(),
                model: None,
                folder: folder.to_string_lossy().into_owned(),
                parent: None,
                token: None,
                merge: "{}".into(),
                quiet_after_ms: None,
                created_at: 1,
                ask_before: pill_proto::wire::AskBefore::default(),
                effort: None,
                run_auth: None,
            })
            .unwrap();
        (store, thread, dir)
    }

    /// Holds the store's file on a thread of its own until told to let go.
    fn hold(store: &Arc<crate::store::Store>) -> (std::sync::mpsc::Sender<()>, std::thread::JoinHandle<()>) {
        let (held_tx, held_rx) = std::sync::mpsc::channel();
        let (go_tx, go_rx) = std::sync::mpsc::channel::<()>();
        let store = store.clone();
        let holder = std::thread::spawn(move || {
            let _db = store.hold_db_for_test();
            held_tx.send(()).unwrap();
            let _ = go_rx.recv();
        });
        held_rx.recv().unwrap();
        (go_tx, holder)
    }

    /// A job for a thread whose folder is noted is taken and runs to its
    /// end while the store's file is held by someone else throughout.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_job_runs_while_the_store_is_busy() {
        let folder = std::env::temp_dir();
        let (store, thread, dir) = a_store_with(&folder);
        let (go, holder) = hold(&store);
        let seen = Seen::default();
        let began = std::time::Instant::now();
        run_in_thread(seen.clone(), store.clone(), id(9), thread, "echo busy".into(), Vec::new());
        assert!(began.elapsed() < Duration::from_millis(100), "taking a job waited: {:?}", began.elapsed());
        assert!(running_ids().contains(&id(9)), "taken at once");
        let got = seen.until_ended().await;
        assert!(matches!(got[0].out, JobOutKind::Started), "{got:?}");
        assert_eq!(text(&got, JobStream::Stdout), "busy\n");
        assert_eq!(got.last().unwrap().out, JobOutKind::Ended { exit_code: Some(0), stopped: false });
        go.send(()).unwrap();
        holder.join().unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A stop right behind its job, while the job's folder is still being
    /// looked up in a busy file, ends it without it ever running, and
    /// leaves nothing in the table.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_stop_while_its_folder_is_looked_up_ends_it_unrun() {
        let marker = std::env::temp_dir().join(format!("pill-job-lookup-{}", std::process::id()));
        let _ = std::fs::remove_file(&marker);
        let (store, thread, dir) = a_store_with(&std::env::temp_dir());
        drop(store);
        // A new run of the node: the folder is not noted, and the file is busy.
        let store = Arc::new(crate::store::Store::open(&dir.join("node.sqlite3")).unwrap());
        assert_eq!(store.thread_folder_cached(&thread), None);
        let (go, holder) = hold(&store);
        let seen = Seen::default();
        run_in_thread(seen.clone(), store.clone(), id(10), thread, format!("touch '{}'", marker.display()), Vec::new());
        stop(&StopJob { job: id(10) });
        assert_eq!(table().running.get(&id(10)).cloned(), Some(Run::Starting { stopped: true, shutdown: None, node_stop: false }));
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(seen.0.lock().unwrap().is_empty(), "nothing is said while the look waits");
        go.send(()).unwrap();
        holder.join().unwrap();
        let got = seen.until_ended().await;
        assert_eq!(got.len(), 1, "{got:?}");
        assert_eq!(got[0].out, JobOutKind::Ended { exit_code: None, stopped: true });
        assert!(!running_ids().contains(&id(10)));
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(!marker.exists(), "a job stopped before it ran ran");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_job_for_a_thread_not_here_fails_and_leaves_the_table() {
        let (store, _, dir) = a_store_with(&std::env::temp_dir());
        let seen = Seen::default();
        let stranger: pill_proto::ThreadId = pill_proto::IdGen::new().id(1_700_000_000_000);
        run_in_thread(seen.clone(), store, id(11), stranger, "true".into(), Vec::new());
        let got = seen.until_ended().await;
        assert_eq!(got.len(), 1, "{got:?}");
        assert_eq!(got[0].out, JobOutKind::Failed { reason: "This thread isn't on that machine".into() });
        assert!(!running_ids().contains(&id(11)));
        assert!(!hello_ids(Vec::new).contains(&id(11)));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_character_cut_in_two_waits_for_its_end() {
        assert_eq!(whole("café".as_bytes()), 5);
        assert_eq!(whole(&"café".as_bytes()[..4]), 3);
        assert_eq!(whole(&[0xff, b'a']), 2);
    }

    /// The environment [`windows_shell_for`] is shown: `PATH`, the root
    /// Windows is in, and `COMSPEC` if given.
    fn shell_env(path: &[&str], comspec: Option<&str>) -> impl Fn(&str) -> Option<std::ffi::OsString> {
        let path = std::env::join_paths(path.iter().map(|dir| folder(dir))).unwrap();
        let comspec = comspec.map(std::ffi::OsString::from);
        move |name| match name {
            "PATH" => Some(path.clone()),
            "SystemRoot" => Some(folder("root").into_os_string()),
            "COMSPEC" => comspec.clone(),
            _ => None,
        }
    }

    /// A folder by an absolute path on every system (nothing is made).
    fn folder(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join("pill-shell-for").join(name)
    }

    fn windows_powershell() -> std::path::PathBuf {
        folder("root").join("System32").join("WindowsPowerShell").join("v1.0").join("powershell.exe")
    }

    fn powershell_args(script: &str) -> Vec<std::ffi::OsString> {
        ["-NoLogo", "-NoProfile", "-NonInteractive", "-Command", script].map(std::ffi::OsString::from).to_vec()
    }

    /// W1e-b: a job on Windows runs in PowerShell 7 where it is on `PATH`,
    /// else in the Windows PowerShell every Windows has, both told to show
    /// no banner, read no profile and ask nothing.
    #[test]
    fn a_windows_job_runs_in_powershell_7_else_windows_powershell() {
        let pwsh = folder("pwsh7").join("pwsh.exe");
        let (program, args) = windows_shell_for("echo hi", shell_env(&["other", "pwsh7"], Some("cmd.exe")), |p| p == pwsh || p == windows_powershell());
        assert_eq!((std::path::PathBuf::from(program), args), (pwsh.clone(), powershell_args(&powershell_script("echo hi"))));
        let (program, args) = windows_shell_for("echo hi", shell_env(&["other"], Some("cmd.exe")), |p| p == windows_powershell());
        assert_eq!((std::path::PathBuf::from(program), args), (windows_powershell(), powershell_args(&windows_powershell_script("echo hi"))));
    }

    /// W1e-b-Live (M1): a `PATH` entry or a `SystemRoot` that is empty or
    /// relative is never looked in: a `pwsh.exe` or `powershell.exe` there
    /// would be found from the node's own folder.
    #[test]
    fn a_windows_job_never_runs_a_shell_from_a_relative_folder() {
        let path = std::env::join_paths([std::path::PathBuf::from("."), std::path::PathBuf::from("bin"), folder("other")]).unwrap();
        let env = move |name: &str| match name {
            "PATH" => Some(path.clone()),
            "SystemRoot" => Some("Windows".into()),
            "COMSPEC" => Some("cmd.exe".into()),
            _ => None,
        };
        let planted = |p: &std::path::Path| p.is_relative();
        assert_eq!(windows_shell_for("dir", env, planted), ("cmd.exe".into(), vec!["/C".into(), "dir".into()]));
    }

    /// W1g (#50669): with no PowerShell, the `cmd.exe` under an absolute
    /// `%SystemRoot%` where it is there, else `%COMSPEC%` only where it is
    /// absolute, else `cmd.exe`, each with `/C`: a relative `%COMSPEC%`
    /// is never looked up.
    #[test]
    fn a_windows_job_without_powershell_runs_in_the_systems_cmd_else_an_absolute_comspec() {
        let cmd = |command: &str| vec![std::ffi::OsString::from("/C"), command.into()];
        let system_cmd = folder("root").join("System32").join("cmd.exe");
        let comspec = folder("elsewhere").join("cmd.exe");
        let comspec_str = comspec.to_str().unwrap();
        assert_eq!(windows_shell_for("dir", shell_env(&["other"], Some(comspec_str)), |p| p == system_cmd), (system_cmd.clone().into_os_string(), cmd("dir")));
        assert_eq!(windows_shell_for("dir", shell_env(&["other"], Some(comspec_str)), |_| false), (comspec.clone().into_os_string(), cmd("dir")));
        // Relative to the current folder, a drive's, or the current drive's
        // root; or empty.
        for relative in [r"tools\cmd.exe", "cmd.exe", "C:cmd.exe", r"\cmd.exe", ""] {
            assert_eq!(windows_shell_for("dir", shell_env(&["other"], Some(relative)), |_| false), ("cmd.exe".into(), cmd("dir")), "COMSPEC={relative:?}");
        }
        assert_eq!(windows_shell_for("dir", shell_env(&[], None), |_| false), ("cmd.exe".into(), cmd("dir")));
        // A relative `%SystemRoot%` is no more looked in for `cmd.exe`
        // than for PowerShell.
        let env = |name: &str| match name {
            "SystemRoot" => Some("Windows".into()),
            "COMSPEC" => Some(comspec.clone().into_os_string()),
            _ => None,
        };
        assert_eq!(windows_shell_for("dir", env, |p| p.is_relative()), (comspec.clone().into_os_string(), cmd("dir")));
    }

    /// W1g: PowerShell is given the command as written, on lines of its own
    /// between the node's prelude (UTF-8 out, `$LASTEXITCODE` reset,
    /// nothing printed) and its epilogue (the exit code), so a trailing
    /// `# comment` or backtick cannot swallow the epilogue.
    #[test]
    fn a_windows_jobs_powershell_command_sits_on_lines_of_its_own_between_the_nodes_prelude_and_epilogue() {
        let command = "Write-Output \"a `\"b`\" 'h\u{e9}llo \u{2713} \u{4e2d}'\"\nWrite-Output 'two' `\ncmd /c exit 7 # last";
        let script = powershell_script(command);
        let (prelude, rest) = script.split_once(command).expect("the command as written");
        let prelude: Vec<&str> = prelude.lines().collect();
        assert_eq!(
            prelude,
            [
                "try { [Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false) } catch {}",
                "try { $OutputEncoding = [System.Text.UTF8Encoding]::new($false) } catch {}",
                "$global:LASTEXITCODE = 0",
            ]
        );
        assert!(script.starts_with(&format!("{}\n", prelude.join("\n"))), "the command starts a line: {script:?}");
        // A blank line after it ends even a trailing backtick's statement;
        // `$?` is the first thing the epilogue reads.
        assert_eq!(rest, "\n\n;if (-not $?) { if ($LASTEXITCODE) { exit $LASTEXITCODE }; exit 1 }\nexit 0\n");
        assert!(!script.contains("chcp"), "nothing that prints a code page");
        assert!(!script.contains("UTF8Encoding]::new($true)") && !script.contains("[Text.Encoding]::UTF8"), "no byte order mark");
        // Nothing to run still ends as the epilogue says.
        assert!(powershell_script("").ends_with("$global:LASTEXITCODE = 0\n\n\n;if (-not $?) { if ($LASTEXITCODE) { exit $LASTEXITCODE }; exit 1 }\nexit 0\n"));
        let (_, args) = windows_shell_for(command, shell_env(&["pwsh7"], None), |p| p == folder("pwsh7").join("pwsh.exe"));
        assert_eq!(args.last().unwrap(), &std::ffi::OsString::from(script));
    }

    /// Windows PowerShell 5.1 is given the command and the epilogue as a
    /// function's text, every quote PowerShell knows written twice, made
    /// after the prelude has run and then run in the same scope.
    #[test]
    fn a_windows_powershell_job_is_a_function_made_once_the_prelude_has_run() {
        let script = windows_powershell_script("Write-Error 'it''s' # \u{2018}a\u{2019} \u{201a}b\u{201b} \"c\" \u{4e2d}");
        let made = script.strip_prefix(PRELUDE).expect("the prelude first");
        let quoted = "Write-Error ''it''''s'' # \u{2018}\u{2018}a\u{2019}\u{2019} \u{201a}\u{201a}b\u{201b}\u{201b} \"c\" \u{4e2d}";
        let rest = made.strip_prefix(&format!("try {{ ${{function:pill-job}} = '{quoted}{EPILOGUE}' }} catch {{ ")).expect("the command from the text's first line, the epilogue after it");
        // `. pill-job` on a line of its own, as a `Write-Error` shows that
        // line; then how a function that never met its epilogue ended.
        assert!(rest.ends_with("; exit 1 }\n. pill-job\nif (-not $?) { if ($LASTEXITCODE) { exit $LASTEXITCODE }; exit 1 }\nexit 0\n"), "{rest:?}");
        assert!(!EPILOGUE.contains('\''), "nothing in it to write twice");
    }

    /// A `return`, `break` or `continue` would leave the function past the
    /// epilogue, and with it how the job ended, and `$MyInvocation` would
    /// say the command was dot-sourced: such a command is given as
    /// PowerShell 7 is given it. A word that only holds one is none.
    #[test]
    fn a_windows_powershell_job_that_tells_it_is_in_a_function_is_none() {
        for command in ["if ($MyInvocation.InvocationName -ne '.') { Write-Output main; exit 7 }", "${myinvocation}", "$script:MYINVOCATION.Line", "cmd /c exit 7; return", "if ($x) { RETURN 5 }", "cmd /c exit 7;break", "cmd /c exit 7\nContinue", "return$x", "foreach ($i in 1..3) { break }"] {
            assert_eq!(windows_powershell_script(command), powershell_script(command), "{command:?}");
        }
        for command in ["Get-Item x -ErrorAction SilentlyContinue", "$returned = 1", "$MyInvocations", "$PSCmdlet", "Write-Output line_break", "breaks"] {
            assert_ne!(windows_powershell_script(command), powershell_script(command), "{command:?}");
        }
    }

    /// A command that fits Windows' command line between the prelude and the
    /// epilogue still does on Windows PowerShell 5.1, however many of its
    /// characters are written twice: one the function would make too long is
    /// given without it.
    #[test]
    fn a_windows_powershell_job_is_never_made_too_long_for_a_command_line() {
        // As the standard library writes the arguments: a `"` and the
        // backslashes right before it (or the end) are escaped.
        fn line(script: &str) -> usize {
            let (mut units, mut backslashes) = (0, 0);
            for c in script.chars() {
                units += c.len_utf16() + if c == '"' { backslashes + 1 } else { 0 };
                backslashes = if c == '\\' { backslashes + 1 } else { 0 };
            }
            // The quotes around it, the null, the shell and its arguments.
            units + backslashes + 3 + r#""C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe" -NoLogo -NoProfile -NonInteractive -Command "#.len()
        }
        for unit in ["a", "'", "''b", "\u{2019}", "\"", "\\", "\\\"", "\u{4e2d}", "\u{1f600}", "'\"\\"] {
            let (mut as_function, mut as_it_was, mut longest) = (false, false, 0);
            for times in 0.. {
                let command = format!("Write-Output {}", unit.repeat(times * 197));
                let (was, is) = (powershell_script(&command), windows_powershell_script(&command));
                if line(&was) > 32_767 {
                    break;
                }
                longest = longest.max(line(&is));
                as_function |= is != was;
                as_it_was |= is == was;
                // Once too long for the function, never in it again.
                assert!(is == was || !as_it_was, "{unit:?} {times}");
            }
            assert!(longest <= 32_767, "{unit:?}: {longest}");
            assert!(as_function && as_it_was, "{unit:?}: both are met");
        }
    }

    /// The whole script, pinned: the first thing PowerShell meets after a
    /// command whose last line is left dangling is the epilogue's `;`, which
    /// cannot be the rest of it, never its `if`, which could
    /// (`powershell_script`), with nothing of the node's on the command's
    /// lines. `a_windows_job_left_dangling_is_refused_whole` runs it.
    #[test]
    fn a_windows_jobs_powershell_script_has_the_shape_a_dangling_last_line_meets() {
        let prelude = "try { [Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false) } catch {}\n\
                       try { $OutputEncoding = [System.Text.UTF8Encoding]::new($false) } catch {}\n\
                       $global:LASTEXITCODE = 0\n";
        let epilogue = "\n\n;if (-not $?) { if ($LASTEXITCODE) { exit $LASTEXITCODE }; exit 1 }\nexit 0\n";
        for command in ["$x =", "$x +=", "Write-Output 'a'\n$total +=", "Write-Output 'a' |", "cmd /c exit 7 &&", "cmd /c exit 7 ||", "cmd /c echo a,"] {
            assert_eq!(powershell_script(command), format!("{prelude}{command}{epilogue}"));
        }
        // Each of the prelude's settings is tried on its own line, in a
        // `try` of its own: one that fails (no console; Constrained Language
        // Mode; a PowerShell older than 5.0) neither skips the other nor
        // prints.
        let lines: Vec<&str> = prelude.lines().collect();
        assert!(lines[..2].iter().all(|line| line.starts_with("try { ") && line.ends_with(" } catch {}")), "{lines:?}");
    }

    /// Waits for `holds`, a while: PowerShell may take seconds to start on
    /// a busy machine.
    #[cfg(windows)]
    async fn eventually(what: &str, holds: impl Fn() -> bool) {
        for _ in 0..600 {
            if holds() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("never: {what}");
    }

    /// As [`Seen::until_ended`], with PowerShell's time to start.
    #[cfg(windows)]
    async fn ended(seen: &Seen) -> Vec<JobOut> {
        eventually("the job ended", || seen_now(seen).iter().any(|o| matches!(o.out, JobOutKind::Ended { .. } | JobOutKind::Failed { .. }))).await;
        seen_now(seen)
    }

    /// W1e-b: on Windows a job streams what it prints, each stream apart,
    /// and says how it ended.
    #[cfg(windows)]
    #[tokio::test]
    async fn a_windows_job_says_what_it_printed_and_how_it_ended() {
        let seen = Seen::default();
        spawn(seen.clone(), id(21), "[Console]::Out.Write('out'); [Console]::Error.Write('err'); exit 3".into(), std::env::temp_dir());
        let got = ended(&seen).await;
        assert!(matches!(got[0].out, JobOutKind::Started), "{got:?}");
        assert_eq!(text(&got, JobStream::Stdout), "out");
        assert_eq!(text(&got, JobStream::Stderr), "err");
        assert_eq!(got.last().unwrap().out, JobOutKind::Ended { exit_code: Some(3), stopped: false });
        assert!(!running_ids().contains(&id(21)));
    }

    /// W1e-b: a stopped Windows job ends with everything it started: its
    /// Job Object takes the process its shell started with it.
    #[cfg(windows)]
    #[tokio::test]
    async fn a_stopped_windows_job_ends_with_what_it_started() {
        let seen = Seen::default();
        let pidfile = std::env::temp_dir().join(format!("pill-job-win-tree-{}", std::process::id()));
        let _ = std::fs::remove_file(&pidfile);
        let command = format!(
            "$exe = (Get-Process -Id $PID).Path; $c = Start-Process -FilePath $exe -ArgumentList '-NoProfile','-NonInteractive','-Command','Start-Sleep -Seconds 60' -WindowStyle Hidden -PassThru; [IO.File]::WriteAllText('{}', [string]$c.Id); Start-Sleep -Seconds 60; 'never'",
            pidfile.display()
        );
        spawn(seen.clone(), id(22), command, std::env::temp_dir());
        eventually("its child's pid is written", || std::fs::read_to_string(&pidfile).ok().and_then(|s| s.trim().parse::<i32>().ok()).is_some()).await;
        let child: i32 = std::fs::read_to_string(&pidfile).unwrap().trim().parse().unwrap();
        assert!(crate::process::alive(child));
        assert!(running_ids().contains(&id(22)), "a hello names a job that runs");
        stop(&StopJob { job: id(22) });
        let got = ended(&seen).await;
        // No exit code, as on Unix for a job its SIGTERM ended: the 1 its
        // Job was terminated with is the node's, not the command's.
        assert_eq!(got.last().unwrap().out, JobOutKind::Ended { exit_code: None, stopped: true });
        assert!(!text(&got, JobStream::Stdout).contains("never"));
        eventually("its child is gone", || !crate::process::alive(child)).await;
        assert!(!running_ids().contains(&id(22)));
        let _ = std::fs::remove_file(pidfile);
    }

    /// W1e-b: a Windows job taken and stopped before its process is made
    /// never runs.
    #[cfg(windows)]
    #[tokio::test]
    async fn a_windows_job_stopped_while_it_starts_never_runs() {
        let seen = Seen::default();
        let marker = std::env::temp_dir().join(format!("pill-job-win-race-{}", std::process::id()));
        let _ = std::fs::remove_file(&marker);
        spawn(seen.clone(), id(23), format!("New-Item -ItemType File -Path '{}' | Out-Null", marker.display()), std::env::temp_dir());
        assert_eq!(table().running.get(&id(23)).cloned(), Some(Run::Starting { stopped: false, shutdown: None, node_stop: false }));
        stop(&StopJob { job: id(23) });
        let got = ended(&seen).await;
        assert!(!got.iter().any(|o| matches!(o.out, JobOutKind::Started)), "{got:?}");
        assert_eq!(got.last().unwrap().out, JobOutKind::Ended { exit_code: None, stopped: true });
        tokio::time::sleep(Duration::from_millis(1500)).await;
        assert!(!marker.exists(), "a job stopped while it started ran on");
    }

    /// W1e-b: a Windows job the node's stop cuts (`stop_all_because`, here
    /// for this job alone, as it picks every one) keeps the output it
    /// printed up to the cut and fails saying why.
    #[cfg(windows)]
    #[tokio::test]
    async fn a_windows_job_the_nodes_stop_cuts_keeps_its_output_and_fails_saying_why() {
        let seen = Seen::default();
        spawn(seen.clone(), id(24), "[Console]::Out.Write(\"partial`n\"); [Console]::Error.Write(\"half`n\"); Start-Sleep -Seconds 60".into(), std::env::temp_dir());
        group_of(&id(24)).await;
        eventually("its output came", || text(&seen_now(&seen), JobStream::Stdout) == "partial\n" && text(&seen_now(&seen), JobStream::Stderr) == "half\n").await;
        let began = std::time::Instant::now();
        stop_these(|j| *j == id(24), Some("restarting")).await;
        assert!(began.elapsed() < Duration::from_millis(2500), "it took {:?}", began.elapsed());
        let got = seen_now(&seen);
        assert!(!running_ids().contains(&id(24)), "the stop returned before the job ended");
        assert_eq!(text(&got, JobStream::Stdout), "partial\n");
        assert_eq!(text(&got, JobStream::Stderr), "half\n");
        assert_eq!(got.last().unwrap().out, JobOutKind::Failed { reason: job_stopped_reason("restarting") }, "{got:?}");
        assert_eq!(got.iter().filter(|o| matches!(o.out, JobOutKind::Ended { .. } | JobOutKind::Failed { .. })).count(), 1, "one end: {got:?}");
    }

    /// A Windows job's command run to its end, and what it said.
    #[cfg(windows)]
    async fn ran(n: u8, command: &str) -> Vec<JobOut> {
        let seen = Seen::default();
        spawn(seen.clone(), id(n), command.into(), std::env::temp_dir());
        ended(&seen).await
    }

    #[cfg(windows)]
    fn exit_code(got: &[JobOut]) -> Option<i32> {
        match &got.last().unwrap().out {
            JobOutKind::Ended { exit_code, stopped: false } => *exit_code,
            other => panic!("not a plain end: {other:?} in {got:?}"),
        }
    }

    /// W1g: a Windows job ends with the code a script would: an `exit N`
    /// as given, a program that failed last with its own code (Windows
    /// PowerShell 5.1's `-Command` alone says 1), a cmdlet that failed
    /// last with 1, and one that succeeded last with 0.
    #[cfg(windows)]
    #[tokio::test]
    async fn a_windows_job_ends_with_the_code_a_script_would() {
        let missing = std::env::temp_dir().join(format!("pill-job-win-missing-{}", std::process::id()));
        let cases: [(u8, String, i32); 12] = [
            (25, "cmd /c exit 7".into(), 7),
            (26, "exit 7".into(), 7),
            (27, "exit 0".into(), 0),
            (28, "cmd /c exit 7; Write-Output after".into(), 0),
            (29, format!("Get-Item '{}'", missing.display()), 1),
            (30, "Write-Error 'boom'".into(), 1),
            (31, "throw 'boom'".into(), 1),
            (32, "cmd /c exit 7 # a last comment".into(), 7),
            (33, String::new(), 0),
            (34, "  \r\n  \n".into(), 0),
            (35, "Write-Output one\ncmd /c exit 5\n# a comment on a line of its own".into(), 5),
            (36, "cmd /c exit 7\nWrite-Output fine".into(), 0),
        ];
        for (n, command, want) in cases {
            let got = ran(n, &command).await;
            assert_eq!(exit_code(&got), Some(want), "{command:?}: {got:?}");
        }
        let got = ran(37, "cmd /c exit 7; Write-Output after").await;
        assert_eq!(text(&got, JobStream::Stdout), "after\r\n");
    }

    /// A Windows job whose command's last line is left dangling does not
    /// parse with the epilogue's `;` after it, in Windows PowerShell 5.1 and
    /// PowerShell 7 alike: it ends with 1 and says why on stderr, and not
    /// even the lines before run.
    #[cfg(windows)]
    #[tokio::test]
    async fn a_windows_job_left_dangling_is_refused_whole() {
        for (n, last) in [(40, "$x ="), (41, "$x +="), (42, "Write-Output two |"), (43, "cmd /c exit 7 &&"), (44, "cmd /c exit 0 ||"), (45, "cmd /c echo two,")] {
            let got = ran(n, &format!("Write-Output one\n{last}")).await;
            assert_eq!(exit_code(&got), Some(1), "{last:?}: {got:?}");
            assert_eq!(text(&got, JobStream::Stdout), "", "{last:?}: {got:?}");
            // Its own line is shown; PowerShell 7 may colour the operator.
            let shown = last.trim_end_matches(['&', '|', ' ']);
            assert!(text(&got, JobStream::Stderr).contains(shown), "{last:?}: {got:?}");
        }
        // A whole last line is no less whole for the `;` after it.
        for (n, command, want) in [(46, "cmd /c exit 7;", 7), (47, "cmd /c exit 7 `", 7), (48, "if ($true) { cmd /c exit 7 }", 7), (49, "$x = 1", 0)] {
            let got = ran(n, command).await;
            assert_eq!(exit_code(&got), Some(want), "{command:?}: {got:?}");
        }
    }

    /// W1g: a Windows job prints in UTF-8 on both streams, whatever the
    /// machine's code page, with nothing of the node's in its output.
    #[cfg(windows)]
    #[tokio::test]
    async fn a_windows_job_prints_in_utf8() {
        let got = ran(38, "Write-Output 'h\u{e9}llo \u{2713} \u{4e2d}'\n[Console]::Error.Write('h\u{e9}llo \u{2713} \u{4e2d}')").await;
        assert_eq!(exit_code(&got), Some(0));
        let utf8: &[u8] = &[0x68, 0xc3, 0xa9, 0x6c, 0x6c, 0x6f, 0x20, 0xe2, 0x9c, 0x93, 0x20, 0xe4, 0xb8, 0xad];
        assert_eq!(text(&got, JobStream::Stdout).as_bytes(), [utf8, b"\r\n"].concat().as_slice(), "{got:?}");
        assert_eq!(text(&got, JobStream::Stderr).as_bytes(), utf8, "{got:?}");
    }

    /// Whether this machine's jobs run in Windows PowerShell 5.1.
    #[cfg(windows)]
    fn in_windows_powershell() -> bool {
        let (program, _) = windows_shell_for("", |name| std::env::var_os(name), |path| path.is_file());
        std::path::Path::new(&program).file_name().is_some_and(|name| name == "powershell.exe")
    }

    /// What goes wrong in a Windows job is said about the command alone: a
    /// `Write-Error` quotes none of the node's lines, and in Windows
    /// PowerShell 5.1 one that does not parse says so in UTF-8, whatever the
    /// machine's code page, its lines counted from its own first.
    #[cfg(windows)]
    #[tokio::test]
    async fn a_windows_jobs_errors_are_about_its_command_alone() {
        let got = ran(50, "Write-Output one\nWrite-Error 'h\u{e9}llo \u{4e2d}'").await;
        let said = text(&got, JobStream::Stderr);
        assert_eq!(exit_code(&got), Some(1), "{got:?}");
        assert!(said.contains("h\u{e9}llo \u{4e2d}"), "{said}");
        for ours in ["OutputEncoding", "LASTEXITCODE", "exit 0", "ScriptBlock"] {
            assert!(!said.contains(ours), "{ours:?} is the node's: {said}");
        }
        if !in_windows_powershell() {
            return;
        }
        let got = ran(51, "Write-Output one\nWrite-Output 'h\u{e9} \u{4e2d}' |").await;
        let said = text(&got, JobStream::Stderr);
        assert_eq!((exit_code(&got), text(&got, JobStream::Stdout).as_str()), (Some(1), ""), "{got:?}");
        assert!(said.contains(":2 ") && said.contains("+ Write-Output 'h\u{e9} \u{4e2d}' |"), "{said}");
        let got = ran(52, "Write-Output one\nGet-Item \"pill-none-\u{2018}here\u{2019}\"").await;
        let said = text(&got, JobStream::Stderr);
        assert_eq!(exit_code(&got), Some(1), "{got:?}");
        assert!(said.contains(":2 ") && said.contains("pill-none-\u{2018}here\u{2019}"), "{said}");
        // What only a script's first lines may hold.
        let got = ran(53, "param($a = 3)\nWrite-Output $a").await;
        assert_eq!((exit_code(&got), text(&got, JobStream::Stdout).as_str()), (Some(0), "3\r\n"), "{got:?}");
        // What leaves the command early keeps how the job ended.
        for (n, leaves) in [(54, "return"), (55, "break"), (56, "continue")] {
            let got = ran(n, &format!("cmd /c exit 7; {leaves}")).await;
            assert_eq!(exit_code(&got), Some(1), "{leaves}: {got:?}");
        }
        // Where `[Console]` is refused, a command runs and ends as it would,
        // and why one does not parse is still said without the node's lines.
        let constrained = |command: &str| {
            let script = format!("$ExecutionContext.SessionState.LanguageMode = 'ConstrainedLanguage'\n{}", windows_powershell_script(command));
            let (program, mut args) = windows_shell_for("", |name| std::env::var_os(name), |path| path.is_file());
            *args.last_mut().unwrap() = script.into();
            let got = std::process::Command::new(program).args(args).stdin(std::process::Stdio::null()).output().unwrap();
            (got.status.code(), String::from_utf8_lossy(&got.stdout).into_owned(), String::from_utf8_lossy(&got.stderr).into_owned())
        };
        let mode = "Write-Output \"it's $($ExecutionContext.SessionState.LanguageMode)\"";
        for (command, want) in [(mode.to_owned(), 0), (format!("{mode}\ncmd /c exit 7"), 7), (format!("{mode}\nexit 5"), 5), (format!("{mode}\nGet-Item pill-none"), 1)] {
            let (code, out, said) = constrained(&command);
            assert_eq!((code, out.as_str()), (Some(want), "it's ConstrainedLanguage\r\n"), "{command:?}: {said}");
            assert_eq!(said.is_empty(), want != 1, "{command:?}: {said}");
        }
        let (code, out, said) = constrained("Write-Output one\nWrite-Output two |");
        assert_eq!((code, out.as_str()), (Some(1), ""), "{said}");
        assert!(said.contains(":2 ") && said.contains("+ Write-Output two |"), "{said}");
        for ours in ["OutputEncoding", "LASTEXITCODE", "exit 0"] {
            assert!(!said.contains(ours), "{ours:?} is the node's: {said}");
        }
    }

    /// A Windows PowerShell 5.1 job whose function an error ends before its
    /// epilogue fails, with why on stderr: a `param()` that cannot be bound,
    /// with nothing of the command run, or a `ThrowTerminatingError`.
    #[cfg(windows)]
    #[tokio::test]
    async fn a_windows_powershell_job_ended_before_its_epilogue_fails() {
        if !in_windows_powershell() {
            return;
        }
        let throws = "$PSCmdlet.ThrowTerminatingError([System.Management.Automation.ErrorRecord]::new([Exception]::new('boom'), 'e', 'NotSpecified', $null))";
        let cases: [(u8, String, i32, &str, &str); 5] = [
            (64, "param([Parameter(Mandatory=$true)][string]$Name)\nWrite-Output ran\ncmd /c exit 7".into(), 1, "", "Name"),
            (65, "[CmdletBinding()]param([Parameter(Mandatory)]$Name)\nWrite-Output ran".into(), 1, "", "Name"),
            (66, "param([int]$n = 'abc')\nWrite-Output \"ran $n\"".into(), 1, "", "abc"),
            (67, format!("[CmdletBinding()]param()\nWrite-Output ran\n{throws}\nWrite-Output never"), 1, "ran\r\n", "boom"),
            (68, format!("[CmdletBinding()]param()\ncmd /c exit 7\n{throws}"), 7, "", "boom"),
        ];
        for (n, command, want, out, why) in cases {
            let got = ran(n, &command).await;
            let said = text(&got, JobStream::Stderr);
            assert_eq!((exit_code(&got), text(&got, JobStream::Stdout).as_str()), (Some(want), out), "{command:?}: {got:?}");
            assert!(said.contains(why), "{command:?}: {said}");
            assert!(!said.contains("LASTEXITCODE"), "the node's: {said}");
        }
    }

    /// A Windows job's command is not dot-sourced, as far as it can tell: one
    /// that runs its main part only then runs it, and ends as it does.
    #[cfg(windows)]
    #[tokio::test]
    async fn a_windows_job_that_asks_whether_it_is_dot_sourced_runs() {
        for (n, last, want) in [(69, "exit 7", 7), (70, "cmd /c exit 7", 7), (71, "$x = 1", 0)] {
            let got = ran(n, &format!("if ($MyInvocation.InvocationName -ne '.') {{ Write-Output main; {last} }}")).await;
            assert_eq!((exit_code(&got), text(&got, JobStream::Stdout).as_str()), (Some(want), "main\r\n"), "{last}: {got:?}");
        }
    }

    /// W1g: quotes, backticks and many lines reach PowerShell as written.
    #[cfg(windows)]
    #[tokio::test]
    async fn a_windows_job_runs_its_command_as_written() {
        let got = ran(39, "$a = \"x`ty\"\nWrite-Output \"[$a] `\"q`\" 'single'\"\nWrite-Output 'two' `\n  'three'").await;
        assert_eq!(exit_code(&got), Some(0));
        assert_eq!(text(&got, JobStream::Stdout), "[x\ty] \"q\" 'single'\r\ntwo\r\nthree\r\n", "{got:?}");
        assert_eq!(text(&got, JobStream::Stderr), "", "{got:?}");
    }
}
