//! Jobs: a command run for a thread, in the thread's folder, with `sh -c`,
//! as the member's Play on a command block or his terminal asks. Its output
//! streams back to the hub as it comes; a stop ends it and everything it
//! started (its own process group). It inherits the node's mark, so what a
//! crash leaves of it is stopped at the node's next start.
//!
//! A thread that runs in an Isolated VM never runs a job here: its
//! commands run only inside its VM, never on the machine instead.
//!
//! On Windows the command runs in the user's shell (`windows_shell_for`:
//! PowerShell, else `cmd.exe`), as the leader of a Job Object of its own
//! (`crate::process::spawn_tree`): a stop terminates the Job, and with it
//! everything the command started, at once, as Windows has no gentler ask.
//! PowerShell is given the command between a prelude and an epilogue of the
//! node's (`powershell_script`), so a command cannot open with what only a
//! script's first lines may hold (`param()`, `using`), and one whose last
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

/// Where a job is. `shutdown` is why the node's own stop cut it
/// ([`stop_all_because`]: [`pill_proto::wire::job_stopping_reason`] for one
/// still starting, which never ran, [`pill_proto::wire::job_stopped_reason`]
/// for one running), never set for one a member stopped first: such a job
/// fails for that reason, its output up to the cut kept, where one a member
/// stopped ends as stopped.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Run {
    /// Taken, its process not made yet.
    Starting { stopped: bool, shutdown: Option<String> },
    /// Its process group, and when its SIGTERM was sent once stopped.
    Running { group: i32, stopped_at: Option<tokio::time::Instant>, shutdown: Option<String> },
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
}

/// How a job that was stopped ends: failed for why the node's stop cut it,
/// if it did ([`Run::shutdown`]), else ended as stopped.
fn stopped_end(run: Option<&Run>, exit_code: Option<i32>) -> JobOutKind {
    match run.and_then(Run::shutdown) {
        Some(reason) => JobOutKind::Failed { reason: reason.to_owned() },
        None => JobOutKind::Ended { exit_code, stopped: true },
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
/// it drains for an update, a remote command (`remote`, for a thread on
/// another machine), which would hold the drain up or be cut by the
/// restart, saying how the drain stands (`drain`,
/// [`crate::update::draining_detail`]; empty: nothing more to say). A job of the hub's own for a thread here (bringing back or
/// packing a sandbox's files, a clean-up) still runs while it drains: the
/// drain waits for it ([`running_count`]).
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

/// Why a job is refused before it runs, if it is: never on the machine
/// for a thread whose commands run in its VM. The hub says so, and so does
/// the VM the thread has here; either is enough.
pub fn refusal(order: &RunJob, vm: &crate::vm::VmManager) -> Option<&'static str> {
    (order.isolated || vm.id_for(order.thread.as_str()).is_some()).then_some(ISOLATED)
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
}

impl Folders for Arc<Node> {
    fn store(&self) -> &crate::store::Store {
        Node::store(self)
    }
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
/// else from the file, off the runtime's own threads.
pub fn run_in_thread<S: Sink + Clone, F: Folders>(sink: S, folders: F, job: JobId, thread: pill_proto::ThreadId, command: String, env: Vec<(String, String)>) {
    if !claim(&sink, &job) {
        return;
    }
    tokio::spawn(async move {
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
    t.running.insert(job.clone(), Run::Starting { stopped: false, shutdown: None });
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

/// Unix: `sh -c` as the leader of a process group of its own, run to its
/// end, and its group with it once stopped.
#[cfg(unix)]
async fn run_spawned<S: Sink + Clone>(sink: S, job: JobId, command: String, folder: std::path::PathBuf, env: Vec<(String, String)>) {
    let mut cmd = tokio::process::Command::new("/bin/sh");
    cmd.arg("-c").arg(&command).current_dir(&folder).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    // Colours stay on for tools that check, and nothing waits for a
    // person to type.
    cmd.env("CLICOLOR_FORCE", "1").env("FORCE_COLOR", "1").env("GIT_TERMINAL_PROMPT", "0").env("PILL_JOB", job.as_str()).envs(env);
    #[cfg(unix)]
    cmd.process_group(0);
    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(err) => {
            tracing::warn!(job = %job, error = %err, "a job could not be started");
            return give_up(&sink, &job, "The command couldn't be started");
        }
    };
    let group = child.id().map(|p| p as i32).unwrap_or(0);
    // A stop that came while it started ends it now.
    let stopped = {
        let mut t = table();
        let now = tokio::time::Instant::now();
        match t.running.get_mut(&job) {
            Some(run) => {
                let stopped = run.stopped();
                let shutdown = run.shutdown().map(str::to_owned);
                *run = Run::Running { group, stopped_at: stopped.then_some(now), shutdown };
                stopped
            }
            None => {
                t.running.insert(job.clone(), Run::Running { group, stopped_at: Some(now), shutdown: None });
                true
            }
        }
    };
    if stopped {
        end_group(job.clone(), group);
    } else {
        sink.send(JobOut { job: job.clone(), out: JobOutKind::Started });
    }
    let out = child.stdout.take().map(|o| tokio::spawn(pump(sink.clone(), job.clone(), JobStream::Stdout, o)));
    let err = child.stderr.take().map(|e| tokio::spawn(pump(sink.clone(), job.clone(), JobStream::Stderr, e)));
    let status = child.wait().await;
    for pump in [out, err].into_iter().flatten() {
        let _ = pump.await;
    }
    // Stopped, its shell may be gone while what it started lives on in its
    // group with its output elsewhere (a pack's `tar` writing to a pipe of
    // its own and to a file): the job stays in the table, so the group is
    // still killed once its grace is up, and ends only once the group is
    // gone. A group already empty ends it at once, nothing signalled.
    if let Some(stopped_at) = end_job(&sink, &job, group, &status, true) {
        reap_group(group, stopped_at).await;
        end_job(&sink, &job, group, &status, false);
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
    // Colours stay on for tools that check, and nothing waits for a
    // person to type.
    let spec = LaunchSpec::new(program)
        .args(args)
        .current_dir(&folder)
        .stdin(StdioSpec::Null)
        .stdout(StdioSpec::Piped)
        .stderr(StdioSpec::Piped)
        .env("CLICOLOR_FORCE", "1")
        .env("FORCE_COLOR", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("PILL_JOB", job.as_str())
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
        let now = tokio::time::Instant::now();
        match t.running.get_mut(&job) {
            Some(run) => {
                let stopped = run.stopped();
                let shutdown = run.shutdown().map(str::to_owned);
                *run = Run::Running { group, stopped_at: stopped.then_some(now), shutdown };
                stopped
            }
            None => {
                t.running.insert(job.clone(), Run::Running { group, stopped_at: Some(now), shutdown: None });
                true
            }
        }
    };
    if stopped {
        end_group(job.clone(), group);
    } else {
        sink.send(JobOut { job: job.clone(), out: JobOutKind::Started });
    }
    let out = tree.take_async_stdout().ok().flatten().map(|o| tokio::spawn(pump(sink.clone(), job.clone(), JobStream::Stdout, o)));
    let err = tree.take_async_stderr().ok().flatten().map(|e| tokio::spawn(pump(sink.clone(), job.clone(), JobStream::Stderr, e)));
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
/// [`powershell_script`] says; else `cmd.exe` with `/C`: the one
/// under an absolute `%SystemRoot%` (`System32\cmd.exe`) where it is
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
    if let Some(powershell) = pwsh.or(windows_powershell) {
        let args = ["-NoLogo", "-NoProfile", "-NonInteractive", "-Command", &powershell_script(command)].map(std::ffi::OsString::from).to_vec();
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
#[cfg(any(windows, test))]
fn powershell_script(command: &str) -> String {
    const PRELUDE: &str = "try { [Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false) } catch {}\ntry { $OutputEncoding = [System.Text.UTF8Encoding]::new($false) } catch {}\n$global:LASTEXITCODE = 0\n";
    // `$?` first: any statement before it would be the last one instead (the
    // `;` is none, and keeps a dangling last line from taking the `if`).
    const EPILOGUE: &str = "\n\n;if (-not $?) { if ($LASTEXITCODE) { exit $LASTEXITCODE }; exit 1 }\nexit 0\n";
    format!("{PRELUDE}{command}{EPILOGUE}")
}

/// [`end_job_with`] for a shell's exit status.
#[cfg(unix)]
fn end_job<S: Sink>(sink: &S, job: &JobId, group: i32, status: &std::io::Result<std::process::ExitStatus>, wait_for_group: bool) -> Option<tokio::time::Instant> {
    end_job_with(sink, job, group, status.as_ref().map(std::process::ExitStatus::code), wait_for_group)
}

/// Says how a job whose shell ended ended, and lets it leave the table,
/// unless `wait_for_group` and it was stopped while what it started is
/// still in its group: then nothing is said, it stays, and when its
/// SIGTERM was sent is given back. The group is looked at under the
/// table's lock, so a stop that comes as its shell ends is never missed.
/// Its end is handed to the line before it leaves the table, under the
/// same lock: a hello made at any moment names the job, as running or as
/// waiting to say how it ended. `code` is none for a shell a signal
/// ended, or one cut on Windows.
fn end_job_with<S: Sink>(sink: &S, job: &JobId, group: i32, code: Result<Option<i32>, &std::io::Error>, wait_for_group: bool) -> Option<tokio::time::Instant> {
    let mut t = table();
    let lingering = match t.running.get(job) {
        Some(Run::Running { stopped_at: Some(at), .. }) if wait_for_group && group_alive(group) => Some(*at),
        _ => None,
    };
    if lingering.is_some() {
        return lingering;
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
    None
}

/// Reads one stream, sending what it gives in pieces.
async fn pump<S: Sink, R: AsyncRead + Unpin>(sink: S, job: JobId, stream: JobStream, mut from: R) {
    let mut buf = vec![0u8; PIECE];
    let mut held: Vec<u8> = Vec::new();
    loop {
        let read = tokio::time::timeout(GATHER, from.read(&mut buf)).await;
        match read {
            Ok(Ok(0)) | Ok(Err(_)) => break,
            Ok(Ok(n)) => {
                held.extend_from_slice(&buf[..n]);
                if held.len() < PIECE {
                    continue;
                }
            }
            Err(_) => {}
        }
        send_held(&sink, &job, stream, &mut held, false);
    }
    send_held(&sink, &job, stream, &mut held, true);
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

/// Waits for a stopped job's group, its shell already gone, to leave by
/// itself until its grace from `stopped_at` is up; then kills what is left
/// and gives the kernel a moment to clear it. Its job stays in the table
/// throughout. Each signal is sent only right after [`group_alive`] said a
/// process (running, or a zombie not yet read by its parent) is still in
/// the group: while any is, POSIX keeps the group's id from being reused,
/// so the group signalled is still the job's own. Once it is empty, the
/// group is never signalled again.
#[cfg(unix)]
async fn reap_group(group: i32, stopped_at: tokio::time::Instant) {
    let deadline = stopped_at + grace();
    while group_alive(group) && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(GROUP_POLL).await;
    }
    if !group_alive(group) {
        return;
    }
    signal_group(group, SIGKILL);
    let by = tokio::time::Instant::now() + GROUP_CLEAR;
    while group_alive(group) && tokio::time::Instant::now() < by {
        tokio::time::sleep(GROUP_POLL).await;
    }
}

/// Ends a job's group: SIGTERM, then SIGKILL if it is still there. A shell
/// that holds on past its SIGTERM is killed here; what outlives a shell
/// that ended is killed as its job ends ([`reap_group`]). The SIGKILL goes
/// only while the job is still in the table under that group (checked under
/// the table's lock) and [`group_alive`] says a process still occupies the
/// group, so its id cannot have been reused (POSIX) by another's.
fn end_group(job: JobId, group: i32) {
    signal_group(group, SIGTERM);
    let grace = grace();
    tokio::spawn(async move {
        tokio::time::sleep(grace).await;
        // Under the table's lock: its job still holds the group, and a
        // process still in it keeps its id from being reused.
        let t = table();
        if matches!(t.running.get(&job), Some(Run::Running { group: g, .. }) if *g == group) && group_alive(group) {
            signal_group(group, SIGKILL);
        }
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
            end_group(order.job.clone(), group);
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

/// Stops the jobs `which` picks, as [`stop`] does, each that no member
/// stopped first cut for why the node stops (`cut`, said as [`Run`] says)
/// if given; then waits, bounded, for every one of them (started or still
/// starting) to leave the table.
async fn stop_these(which: impl Fn(&JobId) -> bool, cut: Option<&str>) {
    let (ids, groups): (Vec<JobId>, Vec<i32>) = {
        let mut t = table();
        let mut ids = Vec::new();
        let mut groups = Vec::new();
        for (job, run) in t.running.iter_mut().filter(|(job, _)| which(job)) {
            if !run.stopped()
                && let Some(why) = cut
            {
                match run {
                    Run::Starting { shutdown, .. } => *shutdown = Some(pill_proto::wire::job_stopping_reason(why)),
                    Run::Running { shutdown, .. } => *shutdown = Some(pill_proto::wire::job_stopped_reason(why)),
                }
            }
            ids.push(job.clone());
            match run {
                Run::Running { group, stopped_at, .. } => {
                    if stopped_at.is_none() {
                        *stopped_at = Some(tokio::time::Instant::now());
                    }
                    groups.push(*group);
                }
                Run::Starting { stopped, .. } => *stopped = true,
            }
        }
        (ids, groups)
    };
    if ids.is_empty() {
        return;
    }
    for group in &groups {
        signal_group(*group, SIGTERM);
    }
    // Until every job has ended: a stopped job stays in the table until
    // its whole group is gone, even once its shell is ([`reap_group`]). A
    // group is killed only while its job still holds it in the table
    // (under the table's lock) and [`group_alive`] says a process still
    // occupies it, which keeps its id from being reused (POSIX); one let go
    // is never signalled again, as its id may be another's by then.
    let held = |t: &Table, g: i32| t.running.values().any(|r| matches!(r, Run::Running { group, .. } if *group == g));
    if !groups.is_empty() {
        let by = tokio::time::Instant::now() + Duration::from_millis(1500);
        loop {
            let waiting = {
                let t = table();
                groups.iter().any(|g| held(&t, *g))
            };
            if !waiting || tokio::time::Instant::now() >= by {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let t = table();
        for group in &groups {
            if held(&t, *group) && group_alive(*group) {
                signal_group(*group, SIGKILL);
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
        for bad in [env(&[("PILL_JOB", "x")]), env(&[(pill_proto::sandbox_jobs::THREAD_STATE_VAR, "/tmp")]), env(&[(pill_proto::sandbox_jobs::SANDBOX_PACKS_VAR, "/tmp")]), env(&[(pill_proto::sandbox_jobs::SANDBOX_PACKER_VAR, "/tmp/x")]), env(&[("PATH", "/tmp")]), env(&[("LD_PRELOAD", "x")]), env(&[("GH_TOKEN", "a\0b")])] {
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
            if let Some(Run::Running { group, .. }) = table().running.get(job).cloned() {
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
        assert_eq!(table().running.get(&id(4)).cloned(), Some(Run::Starting { stopped: false, shutdown: None }));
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

    /// [#44028] A stopping node refuses every job, saying it never ran and
    /// why; a draining one refuses a remote command alone, and runs the
    /// hub's own jobs for its threads (the drain waits for them).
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
        assert_eq!(arrival_refusal(false, true, false, || unreachable!(), || unreachable!()), None, "the hub's own job for a thread here runs while it drains");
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
        assert_eq!(table().running.get(&id(16)).cloned(), Some(Run::Starting { stopped: false, shutdown: None }));
        stop_these(|j| *j == id(16), Some(RESTART)).await;
        let got = seen_now(&seen);
        assert!(!running_ids().contains(&id(16)), "the stop returned before the job ended");
        assert_eq!(got, vec![JobOut { job: id(16), out: JobOutKind::Failed { reason: job_stopping_reason(RESTART) } }], "it never ran");
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(!marker.exists(), "a job cut while it started ran");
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
        assert_eq!(table().running.get(&id(10)).cloned(), Some(Run::Starting { stopped: true, shutdown: None }));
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

    fn powershell_args(command: &str) -> Vec<std::ffi::OsString> {
        ["-NoLogo", "-NoProfile", "-NonInteractive", "-Command", &powershell_script(command)].map(std::ffi::OsString::from).to_vec()
    }

    /// W1e-b: a job on Windows runs in PowerShell 7 where it is on `PATH`,
    /// else in the Windows PowerShell every Windows has, both told to show
    /// no banner, read no profile and ask nothing.
    #[test]
    fn a_windows_job_runs_in_powershell_7_else_windows_powershell() {
        let pwsh = folder("pwsh7").join("pwsh.exe");
        let (program, args) = windows_shell_for("echo hi", shell_env(&["other", "pwsh7"], Some("cmd.exe")), |p| p == pwsh || p == windows_powershell());
        assert_eq!((std::path::PathBuf::from(program), args), (pwsh.clone(), powershell_args("echo hi")));
        let (program, args) = windows_shell_for("echo hi", shell_env(&["other"], Some("cmd.exe")), |p| p == windows_powershell());
        assert_eq!((std::path::PathBuf::from(program), args), (windows_powershell(), powershell_args("echo hi")));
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
        let (_, args) = windows_shell_for(command, shell_env(&["other"], None), |p| p == windows_powershell());
        assert_eq!(args.last().unwrap(), &std::ffi::OsString::from(script));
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
        assert_eq!(table().running.get(&id(23)).cloned(), Some(Run::Starting { stopped: false, shutdown: None }));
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
