//! The node's own process: its open-file limit, and the processes a crash
//! or a restart left behind.
//!
//! The engine runs inside the node, so a crash of either ends both and leaves
//! the agent processes of every running turn alive with no parent. Nothing in
//! the engine stops them. The node marks its own environment at start
//! ([`MARK`]), every process the engine starts inherits the mark, and at its
//! next start the node stops what still carries it ([`stop_orphans`]).
//!
//! Not all of it: what a thread started also carries the thread's mark
//! ([`THREAD`]), and what a job started the job's ([`JOB`]). A server a
//! thread left running on its own (a dev server, a `nohup` command whose
//! shell has gone), or a process a job left (`setsid`, `nohup`), outlives the
//! node's restart, clean or a crash. Of what a thread or a job started, the
//! node stops only a harness agent the engine recorded, the shell of a job
//! that had not ended ([`crate::jobs::recorded_orphans`]) and what of that
//! job is still in its session, what descends from anything stopped, and
//! what shares a recorded agent's or job's process group ([`find_orphans`]).
//! Ending the thread is what ends the rest of the thread's (`stop::sweep`, by
//! [`of_thread`]).
//!
//! That is what the node itself spares. Where it runs as a systemd service
//! (Linux, `KillMode=mixed`), systemd ends all that is left in the unit's
//! cgroup as the unit stops, restarts or crashes: what a thread or a job
//! starts is out of it, in a scope of its own ([`crate::systemd_scope`]),
//! but where no scope starts, and there what it detached lives through an
//! update's `exec` in place only. launchd (macOS) ends no more than the
//! node's own process group.

use std::path::Path;
use std::time::Duration;

use pill_platform::process::os::{self, Signal};
pub use pill_platform::process::{AsyncProcessTree, ExitStatus, LaunchSpec, ProcessSupervisor, ProcessTree, StdioSpec};

/// The variable every process started under this node inherits. Its value
/// names the node's folder, so two nodes on one machine never touch each
/// other's processes.
pub const MARK: &str = "PILL_NODE_RUN";

/// The variable every process a job started inherits: the job's id
/// ([`crate::jobs`]).
pub const JOB: &str = "PILL_JOB";

/// The mark for a node whose folder is `data`.
pub fn mark_for(data: &Path) -> String {
    let path = std::fs::canonicalize(data).unwrap_or_else(|_| data.to_path_buf());
    path.to_string_lossy().into_owned()
}

/// Has Windows end a program it cannot load (`0xC0000135`: a library it
/// needs is not here) as it starts, for this process and every one it starts
/// from here on. Unasked, it shows a "DLL was not found" box first and the
/// program ends only once someone answers it: whatever waits on the program
/// runs out of time and never says why.
#[cfg(windows)]
pub fn no_load_error_boxes() {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetErrorMode() -> u32;
        fn SetErrorMode(mode: u32) -> u32;
    }
    /// `SEM_FAILCRITICALERRORS`.
    const FAIL_CRITICAL_ERRORS: u32 = 1;
    // SAFETY: both take and give plain numbers, and cannot fail.
    unsafe { SetErrorMode(GetErrorMode() | FAIL_CRITICAL_ERRORS) };
}

/// The user this process runs as.
#[cfg(unix)]
pub fn user() -> u32 {
    // SAFETY: takes nothing and cannot fail.
    unsafe { libc::geteuid() }
}

/// The node's hold on its folder, for as long as the node runs.
pub struct Held {
    _file: std::fs::File,
}

/// Take the node's folder for this process. `Err` when another node holds
/// it, with that node's process id when it can be read. A node that is
/// started twice on one folder must find this out before it touches
/// anything: the processes of the node that is running carry the folder's
/// mark, and to a second node they would look like what a crash left.
pub fn hold_folder(data: &std::path::Path) -> Result<Held, String> {
    use std::io::{Read, Seek, Write};
    let path = data.join("node.lock");
    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .map_err(|err| format!("{}: {err}", path.display()))?;
    // The system's own lock on a file this process has open (`flock` on
    // Unix, `LockFileEx` on Windows): it goes when the process does,
    // however it ends. On Windows it is mandatory, so the holder's pid
    // cannot be read past it: the message says only that one runs.
    match file.try_lock() {
        Ok(()) => {}
        Err(std::fs::TryLockError::WouldBlock) => {
            let mut holder = String::new();
            let _ = file.read_to_string(&mut holder);
            let holder = holder.trim();
            return Err(match holder.is_empty() {
                true => format!("another node already runs on {}", data.display()),
                false => format!("another node (process {holder}) already runs on {}", data.display()),
            });
        }
        Err(std::fs::TryLockError::Error(err)) => return Err(format!("{}: {err}", path.display())),
    }
    let _ = file.set_len(0);
    let _ = file.rewind();
    let _ = write!(file, "{}", std::process::id());
    let _ = file.flush();
    Ok(Held { _file: file })
}

/// Put the mark in this process's environment.
pub fn mark_self(mark: &str) {
    // SAFETY: called first thing in `main`, before any other thread exists.
    unsafe { std::env::set_var(MARK, mark) };
}

/// Raise the limit on open files as far as the system allows. Each live
/// thread costs the engine about six, and each agent process more. `(0, 0)`
/// where there is no such limit (Windows) or it cannot be read.
pub fn raise_open_files() -> (u64, u64) {
    os::raise_open_files().unwrap_or((0, 0))
}

/// A process left by an earlier run of this node.
#[derive(Debug, Clone)]
pub struct Orphan {
    pub pid: i32,
    pub name: String,
}

/// Whether a process runs one of the node's own helpers: the node's own
/// executable (its tool and MCP servers, its coalition worker, its sandbox
/// exec), the computer-use driver, or a sandbox VM's. Each is the node's
/// whatever thread it was started for, and never outlives it.
fn is_node_helper(name: &str, exe: Option<&Path>, own: Option<&Path>) -> bool {
    let file = |path: &Path| path.file_name().map(|name| name.to_string_lossy().into_owned());
    // A replaced executable reads as `<path> (deleted)` on Linux.
    let exe_name = exe.and_then(file).map(|name| name.trim_end_matches(" (deleted)").to_owned());
    let own_name = own.and_then(file);
    let names = [Some(name.to_owned()), exe_name];
    names.iter().flatten().any(|name| {
        name == "pill-node" || name == "cua-driver" || name.starts_with("pill-vm-") || own_name.as_deref() == Some(name.as_str())
    }) || (exe.is_some() && exe == own)
}

/// One marked process, as the sweep sees it.
struct Marked {
    pid: u32,
    name: String,
    /// It carries a thread's mark ([`THREAD`]): a thread started it.
    of_thread: bool,
    /// The job whose mark it carries ([`JOB`]): that job started it.
    job_id: Option<String>,
    helper: bool,
    /// Its parent, its parent's parent, and on up (marked or not).
    ancestors: Vec<u32>,
    /// Its process group (Unix); none on Windows, or once it is gone.
    pgid: Option<u32>,
    /// Its session ([`sid_of`]).
    sid: Option<i32>,
}

/// The session a process is in (Unix); none on Windows, once it is gone, or
/// for one begun outside this process's pid namespace (0, which names none).
pub(crate) fn sid_of(pid: u32) -> Option<i32> {
    #[cfg(unix)]
    {
        let pid = i32::try_from(pid).ok().filter(|pid| *pid > 0)?;
        // SAFETY: a read-only syscall; a pid gone since gives -1.
        Some(unsafe { libc::getsid(pid) }).filter(|sid| *sid > 0)
    }
    #[cfg(not(unix))]
    {
        let _ = pid;
        None
    }
}

/// Every process there is, with its environment and executable.
fn all_processes() -> sysinfo::System {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
    let mut system = System::new();
    system.refresh_processes_specifics(
        ProcessesToUpdate::All,
        ProcessRefreshKind::new().with_environ(UpdateKind::Always).with_exe(UpdateKind::Always),
    );
    system
}

/// This process and all it descends from: never stopped, as a node started
/// from inside a marked process must not stop what started it.
fn spared(system: &sysinfo::System) -> Vec<u32> {
    let me = std::process::id();
    let mut spared = vec![me];
    let mut at = sysinfo::Pid::from_u32(me);
    while let Some(parent) = system.process(at).and_then(|process| process.parent()) {
        if spared.contains(&parent.as_u32()) {
            break;
        }
        spared.push(parent.as_u32());
        at = parent;
    }
    spared
}

/// The job whose mark an environment carries: none for an empty one, nor for
/// `inherited`, the one this very process was started with. A node started
/// from inside a job (a test run, a throwaway node) carries that job's mark,
/// and so does all it starts: not a job of its.
fn job_in(environ: &[std::ffi::OsString], inherited: Option<&str>) -> Option<String> {
    let job = environ.iter().find_map(|var| var.to_string_lossy().strip_prefix(JOB)?.strip_prefix('=').map(str::to_owned))?;
    (!job.is_empty() && inherited != Some(job.as_str())).then_some(job)
}

/// Every process there was at one moment, for what jobs left in their
/// sessions: taken once for as many jobs as ask.
#[cfg(unix)]
pub(crate) struct Look {
    system: sysinfo::System,
    spared: Vec<u32>,
}

#[cfg(unix)]
impl Look {
    pub(crate) fn now() -> Look {
        let system = all_processes();
        Look { spared: spared(&system), system }
    }

    /// What a job of this node's started that still runs in the session
    /// `sid`, the job's own: what left its process group (`timeout` leads one
    /// of its own) but began no session, as what is detached on purpose does
    /// (`setsid`). By the job's mark, and this node's where it has one. Its
    /// session, and that it runs, are looked at as this is asked.
    pub(crate) fn in_jobs_session(&self, job: &str, sid: i32) -> Vec<i32> {
        self.in_jobs_session_with_mark(job, sid, std::env::var(MARK).ok().as_deref())
    }

    /// [`Look::in_jobs_session`] of the node whose mark is `mark`; any node's
    /// without one.
    fn in_jobs_session_with_mark(&self, job: &str, sid: i32, mark: Option<&str>) -> Vec<i32> {
        let ours = mark.map(|mark| format!("{MARK}={mark}"));
        let inherited = std::env::var(JOB).ok();
        let mut found: Vec<i32> = self
            .system
            .processes()
            .iter()
            .filter(|(pid, process)| process.thread_kind().is_none() && !self.spared.contains(&pid.as_u32()))
            .filter(|(_, process)| job_in(process.environ(), inherited.as_deref()).as_deref() == Some(job))
            .filter(|(_, process)| ours.as_ref().is_none_or(|ours| process.environ().iter().any(|var| var.to_string_lossy() == *ours)))
            .filter(|(pid, _)| sid_of(pid.as_u32()) == Some(sid))
            .map(|(pid, _)| pid.as_u32() as i32)
            .filter(|pid| alive(*pid))
            .collect();
        found.sort_unstable();
        found
    }
}

/// The processes carrying `mark` that an earlier run of this node left
/// behind and the node is to stop, never this one nor what it runs under.
///
/// Everything marked that neither a thread nor a job started (the node's
/// workers, routines) and every node helper ([`is_node_helper`]). Of what a
/// thread or a job started, only a harness agent the engine recorded in
/// `engine_dir` (`zeron_harness::process::registry::recorded_orphans`), the
/// shell of a job recorded in `data_dir` that had not ended
/// ([`crate::jobs::recorded_orphans`]) and what that job started that is
/// still in its session (`timeout` leads a group of its own there), what
/// descends from anything stopped, and what shares a recorded agent's or
/// job's process group. A server a
/// thread started and left running on its own (a dev server, `nohup`) is the
/// thread's, and outlives the node's restart: ending the thread ends it
/// (`stop::sweep`). So does what a job left running once it had ended, or
/// moved to a session of its own (`setsid`) with its parent gone. Without
/// `engine_dir` or `data_dir`, what a thread or a job started is stopped only
/// when it descends from something stopped.
pub fn find_orphans(mark: &str, engine_dir: Option<&Path>, data_dir: Option<&Path>) -> Vec<Orphan> {
    let recorded = engine_dir.map(zeron_harness::process::registry::recorded_orphans).unwrap_or_default();
    let recorded_jobs = data_dir.map(crate::jobs::recorded_orphans).unwrap_or_default();
    select_orphans(mark, &recorded, &recorded_jobs, &[])
}

/// [`find_orphans`] with the ledgers already read, and `stopped`: what an
/// earlier look stopped, so whatever still descends from it goes too.
fn select_orphans(mark: &str, recorded: &zeron_harness::process::registry::RecordedOrphans, recorded_jobs: &crate::jobs::RecordedJobs, stopped: &[i32]) -> Vec<Orphan> {
    let wanted = format!("{MARK}={mark}");
    let thread_var = format!("{THREAD}=");
    // A node started from inside a thread (an agent running one) carries
    // that thread's mark, and so does all it starts: not a thread of its.
    let inherited = std::env::var(THREAD).ok().map(|thread| format!("{THREAD}={thread}"));
    let inherited_job = std::env::var(JOB).ok();
    let own = std::env::current_exe().ok();
    let system = all_processes();
    let spared = spared(&system);
    let our_group = os::own_group();
    let mut marked = Vec::new();
    for (pid, process) in system.processes() {
        if spared.contains(&pid.as_u32()) {
            continue;
        }
        // Where the system lists a process's threads beside it, one entry
        // for the process is enough: a signal to it reaches them all.
        if process.thread_kind().is_some() {
            continue;
        }
        let environ = process.environ();
        if !environ.iter().any(|var| var.to_string_lossy() == wanted) {
            continue;
        }
        let name = process.name().to_string_lossy().into_owned();
        let mut ancestors = Vec::new();
        let mut at = *pid;
        while let Some(parent) = system.process(at).and_then(|process| process.parent()) {
            if parent.as_u32() == pid.as_u32() || ancestors.contains(&parent.as_u32()) || ancestors.len() >= 256 {
                break;
            }
            ancestors.push(parent.as_u32());
            at = parent;
        }
        marked.push(Marked {
            pid: pid.as_u32(),
            of_thread: environ.iter().any(|var| {
                let var = var.to_string_lossy();
                var.starts_with(&thread_var) && inherited.as_deref() != Some(&*var)
            }),
            job_id: job_in(environ, inherited_job.as_deref()),
            helper: is_node_helper(&name, process.exe(), own.as_deref()),
            name,
            ancestors,
            pgid: os::group_of(pid.as_u32()),
            sid: sid_of(pid.as_u32()),
        });
    }
    let groups: Vec<u32> =
        recorded.pgids.iter().chain(&recorded_jobs.pgids).filter_map(|group| u32::try_from(*group).ok()).filter(|group| *group > 1 && Some(*group) != our_group).collect();
    let is_recorded = |pid: u32| recorded.pids.contains(&(pid as i32)) || recorded_jobs.pids.contains(&(pid as i32));
    // Still in the session of a job that had not ended, by that job's mark.
    let in_jobs_session =
        |process: &Marked| recorded_jobs.sessions.iter().any(|(job, sid)| process.job_id.as_ref() == Some(job) && process.sid == Some(*sid));
    let mut chosen: std::collections::HashSet<u32> = stopped.iter().map(|pid| *pid as u32).collect();
    chosen.extend(marked.iter().filter(|process| (!process.of_thread && process.job_id.is_none()) || process.helper || is_recorded(process.pid) || in_jobs_session(process)).map(|process| process.pid));
    // Then what descends from any of them, or shares a recorded agent's
    // or job's group.
    loop {
        let more: Vec<u32> = marked
            .iter()
            .filter(|process| !chosen.contains(&process.pid))
            .filter(|process| process.pgid.is_some_and(|pgid| groups.contains(&pgid)) || process.ancestors.iter().any(|ancestor| chosen.contains(ancestor)))
            .map(|process| process.pid)
            .collect();
        if more.is_empty() {
            break;
        }
        chosen.extend(more);
    }
    let mut found: Vec<Orphan> = marked
        .into_iter()
        .filter(|process| chosen.contains(&process.pid))
        .map(|process| Orphan { pid: process.pid as i32, name: process.name })
        .collect();
    found.sort_by_key(|orphan| orphan.pid);
    found
}

pub fn alive(pid: i32) -> bool {
    // One that has ended and only waits for its parent to take note of it is
    // gone: no signal reaches it, and it holds nothing.
    #[cfg(target_os = "linux")]
    if let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) {
        // The state is the first field after the name, which is in brackets.
        return stat.rsplit_once(") ").is_some_and(|(_, rest)| !rest.starts_with('Z') && !rest.starts_with('X'));
    }
    let exists = u32::try_from(pid).is_ok_and(os::exists);
    // Elsewhere the system's own process table says whether it has ended.
    #[cfg(not(target_os = "linux"))]
    if exists && ended_unreaped(pid) {
        return false;
    }
    exists
}

/// Whether a process has ended and only waits to be reaped, as the system's
/// process table tells it (macOS and the other systems without `/proc`).
#[cfg(not(target_os = "linux"))]
fn ended_unreaped(pid: i32) -> bool {
    use sysinfo::{ProcessRefreshKind, ProcessStatus, ProcessesToUpdate, System};
    let pids = [sysinfo::Pid::from_u32(pid as u32)];
    let mut system = System::new();
    system.refresh_processes_specifics(ProcessesToUpdate::Some(&pids), ProcessRefreshKind::new());
    system.process(pids[0]).is_some_and(|process| process.status() == ProcessStatus::Zombie)
}

/// Signal a process, and with it the group it leads. The engine starts each
/// agent as the leader of a group of its own, so the commands an agent
/// started go with it even when they no longer carry the mark. (Windows has
/// no groups: the process alone, which its own Job takes down with it.)
pub(crate) fn signal_pid(pid: i32, signal: Signal) {
    let Ok(pid) = u32::try_from(pid) else { return };
    // A group is only signalled when the process leads it and it is not this
    // node's own.
    let leads_a_group = os::group_of(pid) == Some(pid) && os::own_group() != Some(pid);
    if leads_a_group {
        let _ = os::signal_group(pid, signal);
    }
    let _ = os::signal(pid, signal);
}

/// Stop the processes an earlier run left behind ([`find_orphans`]): ask
/// first, then insist. Returns the ones found. Called before the engine
/// starts, so nothing the node itself starts can be among them; `engine_dir`
/// is the engine's data dir, whose agent ledgers tell its agents apart from
/// what a thread left running on purpose, and `data_dir` the node's, whose
/// job ledgers tell the jobs a crash cut from what a job left running.
///
/// While a Claude login refresh is in flight in a recorded agent's config
/// dir (its own, or one a Claude left in its group took), nothing is
/// signalled: Claude waits only about two seconds on a SIGTERM before it
/// exits, and a SIGKILL mid-refresh loses the rotated token and logs the
/// user out. One wait of at most [`SETTLE_MAX`] covers both signals.
///
/// [`SETTLE_MAX`]: zeron_harness::claude::refresh_lock::SETTLE_MAX
pub fn stop_orphans(mark: &str, engine_dir: Option<&Path>, data_dir: Option<&Path>) -> Vec<Orphan> {
    let recorded = engine_dir.map(zeron_harness::process::registry::recorded_orphans).unwrap_or_default();
    let recorded_jobs = data_dir.map(crate::jobs::recorded_orphans).unwrap_or_default();
    let orphans = select_orphans(mark, &recorded, &recorded_jobs, &[]);
    if orphans.is_empty() {
        return orphans;
    }
    let refresh_deadline = std::time::Instant::now() + zeron_harness::claude::refresh_lock::SETTLE_MAX;
    let refresh_settles = || {
        while std::time::Instant::now() < refresh_deadline && recorded.login_refreshing() && orphans.iter().any(|orphan| alive(orphan.pid)) {
            std::thread::sleep(Duration::from_millis(100));
        }
    };
    refresh_settles();
    for orphan in &orphans {
        signal_pid(orphan.pid, Signal::Terminate);
    }
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    while std::time::Instant::now() < deadline && orphans.iter().any(|orphan| alive(orphan.pid)) {
        std::thread::sleep(Duration::from_millis(50));
    }
    // A refresh begun since (or still held), with what is left of the wait.
    refresh_settles();
    for orphan in orphans.iter().filter(|orphan| alive(orphan.pid)) {
        signal_pid(orphan.pid, Signal::Kill);
    }
    // A second look, by the same rules and with what was stopped as seeds:
    // whatever it finds that the first did not (started meanwhile, or so
    // early in its start that it showed no environment yet) is made to end
    // at once. One whose parent was stopped and that init has taken over
    // since is found only by the rules themselves: no thread's or job's
    // mark, a node helper, a recorded agent's or job's group, or a recorded
    // job's session.
    let stopped: Vec<i32> = orphans.iter().map(|orphan| orphan.pid).collect();
    for late in select_orphans(mark, &recorded, &recorded_jobs, &stopped) {
        if !stopped.contains(&late.pid) {
            signal_pid(late.pid, Signal::Kill);
        }
    }
    orphans
}

/// The variable every process started under one thread inherits: the
/// thread's id. The node puts it in the environment of each run, so what a
/// thread's harness starts can be found whatever became of its parent.
pub const THREAD: &str = "PILL_THREAD";

/// The variable the node puts in the environment of every tool server it
/// gives a harness to start: with a run ([`crate::engine`]) or in a file the
/// harness reads ([`crate::harness_tools`]). The harness has none itself, so
/// what it starts for a turn has none either, while what a launcher (`npx`,
/// `uvx`) starts for a server has it from the launcher.
pub const TOOL_SERVER: &str = "PILL_TOOL_SERVER";

/// A process started under a thread.
#[derive(Debug, Clone, PartialEq)]
pub struct Started {
    pub pid: i32,
    /// What started it. This node, for one that a coalition worker started
    /// for it ([`is_worker_of`]).
    pub parent: Option<i32>,
    /// When it started, in seconds since 1970.
    pub started_s: u64,
    /// Its command line.
    pub command: String,
    /// The words of it, each as it was given: one may hold a space.
    pub words: Vec<String>,
    pub exe: Option<std::path::PathBuf>,
    /// It carries [`TOOL_SERVER`], or is a bridge ([`with_bridges`]) to one
    /// that does.
    pub tool_server: bool,
}

/// Whether a command line is that of a coalition worker of the node `node`
/// ([`crate::coalition`]): on macOS the node has one start each harness, so
/// the harness is the worker's child, and the worker is launchd's.
fn is_worker_of(words: &[std::ffi::OsString], node: u32) -> bool {
    words.get(1).is_some_and(|word| word == crate::coalition::WORKER_ARG)
        && words.windows(2).any(|pair| pair[0] == "--parent-pid" && pair[1].to_str().and_then(|pid| pid.parse().ok()) == Some(node))
}

/// Every process that carries a thread's mark, and those between two of them
/// ([`with_bridges`]).
pub fn of_thread(thread: &str) -> Vec<Started> {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
    let any_thread = format!("{THREAD}=");
    let wanted = format!("{any_thread}{thread}");
    let tool_server = format!("{TOOL_SERVER}=");
    let mut system = System::new();
    system.refresh_processes_specifics(
        ProcessesToUpdate::All,
        ProcessRefreshKind::new().with_environ(UpdateKind::Always).with_cmd(UpdateKind::Always).with_exe(UpdateKind::Always),
    );
    let node = std::process::id();
    let started_by = |parent: sysinfo::Pid| if system.process(parent).is_some_and(|parent| is_worker_of(parent.cmd(), node)) { node } else { parent.as_u32() };
    let has = |process: &sysinfo::Process, start: &str| process.environ().iter().any(|var| var.to_string_lossy().starts_with(start));
    let read = |process: &sysinfo::Process| {
        let words: Vec<String> = process.cmd().iter().map(|word| word.to_string_lossy().into_owned()).collect();
        let command = if words.is_empty() { process.name().to_string_lossy().into_owned() } else { words.join(" ") };
        Started {
            pid: process.pid().as_u32() as i32,
            parent: process.parent().map(|parent| started_by(parent) as i32),
            started_s: process.start_time(),
            command,
            words,
            exe: process.exe().map(std::path::Path::to_path_buf),
            tool_server: has(process, &tool_server),
        }
    };
    let found = system
        .processes()
        .values()
        .filter(|process| process.thread_kind().is_none() && process.environ().iter().any(|var| var.to_string_lossy() == wanted))
        .map(read)
        .collect();
    let running = |pid: i32| {
        let process = system.process(sysinfo::Pid::from_u32(u32::try_from(pid).ok()?))?;
        Some((read(process), has(process, &any_thread)))
    };
    let mut found = with_bridges(found, node as i32, running);
    found.sort_by_key(|started| started.pid);
    found
}

/// A thread's processes (`found`, by its mark) with the bridges between
/// them: each that shows no thread's mark, but was started, itself or through
/// others like it, by one of the thread's and started another. `running`
/// gives a process by its pid, and whether it shows any thread's mark. macOS
/// shows nobody the environment of Apple's own programs, `/bin/sh`,
/// `/bin/bash` and `/bin/zsh` among them, though they pass it on. One with
/// nothing of the thread's above it or below it is not told from any other
/// process, and is left out. Never the node (`node`), nor another thread's
/// process, nor what lies beyond either.
///
/// What started a process is never younger than it. One that is has only the
/// pid of what did: Windows keeps naming a parent that has ended, and gives
/// its pid to another.
///
/// A bridge is a tool server's where what it leads to is: that one has
/// [`TOOL_SERVER`] from it.
fn with_bridges(mut found: Vec<Started>, node: i32, running: impl Fn(i32) -> Option<(Started, bool)>) -> Vec<Started> {
    let own: std::collections::HashMap<i32, u64> = found.iter().map(|process| (process.pid, process.started_s)).collect();
    let mut bridges: std::collections::BTreeMap<i32, Started> = std::collections::BTreeMap::new();
    for process in &found {
        let mut between: Vec<Started> = Vec::new();
        let (mut above, mut child_started_s) = (process.parent, process.started_s);
        let joined = loop {
            let Some(pid) = above else { break false };
            if let Some(started_s) = own.get(&pid) {
                break *started_s <= child_started_s;
            }
            if pid == node || between.iter().any(|seen| seen.pid == pid) {
                break false;
            }
            let Some((bridge, false)) = running(pid) else { break false };
            if bridge.started_s > child_started_s {
                break false;
            }
            (above, child_started_s) = (bridge.parent, bridge.started_s);
            between.push(bridge);
        };
        if joined {
            for bridge in between {
                bridges.entry(bridge.pid).or_insert(bridge).tool_server |= process.tool_server;
            }
        }
    }
    found.extend(bridges.into_values());
    found
}

/// The programs a harness runs its sessions in, as processes of its own:
/// Antigravity's `agy_acp_server` starts one beside it.
const INNER_RUNTIMES: &[&str] = &["localharness_external"];

/// Whether a process runs one of [`INNER_RUNTIMES`]: by its executable, or by
/// its command line where the system does not say which that is.
fn is_inner_runtime(process: &Started) -> bool {
    let named = |name: &str| INNER_RUNTIMES.contains(&name.strip_suffix(".exe").unwrap_or(name));
    match process.exe.as_deref().and_then(std::path::Path::file_name) {
        // Linux says so of one replaced since it started, by an update.
        Some(exe) => named(exe.to_string_lossy().trim_end_matches(" (deleted)")),
        None => process.command.split_whitespace().next().is_some_and(|program| named(program.rsplit(['/', '\\']).next().unwrap_or(program))),
    }
}

/// The subcommands of the node's own executable that serve tools over stdio:
/// the relay (`pill`, computer use and the hub's MCP servers), the engine's
/// bridge, the one to a server at an address, and the one a server of the
/// member's is started through (which only starts it: [`is_launcher`]).
const NODE_TOOL_SERVERS: &[&str] = &["tools", "mcp", crate::mcp_http::ARG, crate::mcp_escaped::ARG];

/// Programs that only start another: a tool server given as one of these is
/// what it starts. (`env` and the like become the other program instead.)
/// Those that do so only as some of their uses are in [`is_launcher`].
const LAUNCHERS: &[&str] = &[
    "npx", "npx-cli", "npm", "npm-cli", "pnpm", "pnpx", "yarn", "yarnpkg", "yarn-berry", "bunx", "corepack", "tsx", "uv", "uvx", "pipx", "sh", "bash", "dash", "zsh", "ash", "ksh", "fish", "cmd",
    "powershell", "pwsh",
];

/// Whether a program's name is that of a Yarn release kept in a project
/// (`.yarn/releases/yarn-4.5.0.cjs`).
fn is_yarn_release(name: &str) -> bool {
    let Some((major, rest)) = name.strip_prefix("yarn-").and_then(|version| version.split_once('.')) else { return false };
    !major.is_empty() && major.bytes().all(|byte| byte.is_ascii_digit()) && rest.starts_with(|first: char| first.is_ascii_digit())
}

/// Whether a program runs JavaScript: a script is its first argument past its
/// own options ([`script_of`]).
fn runs_scripts(program: &str) -> bool {
    matches!(program_name(program).as_str(), "node" | "nodejs" | "bun")
}

/// Options of `node` and `bun` that take no word after them. `--no-...` and
/// `--name=value` never do either ([`is_script_option`]).
const SCRIPT_OPTIONS: &[&str] = &[
    "--enable-source-maps",
    "--experimental-strip-types",
    "--experimental-transform-types",
    "--experimental-vm-modules",
    "--expose-gc",
    "--inspect",
    "--pending-deprecation",
    "--preserve-symlinks",
    "--preserve-symlinks-main",
    "--throw-deprecation",
    "--trace-deprecation",
    "--trace-uncaught",
    "--trace-warnings",
    "--use-openssl-ca",
    "--use-system-ca",
    "-b",
    "--bun",
    "--silent",
    "--smol",
];

/// Whether a word is an option of `node` or `bun` that stands alone before
/// the script. One that is not known to is not skipped, as the word after it
/// may be its value (`--import tsx`); nor is one that gives the code itself.
fn is_script_option(word: &str) -> bool {
    match word.split_once('=') {
        Some((name, _)) => name.starts_with("--") && !["--eval", "--print", "--run"].contains(&name),
        None => word.starts_with("--no-") || SCRIPT_OPTIONS.contains(&word),
    }
}

/// Whether a word is one or more of Python's own options, none of which
/// takes a value (`-u`, `-Iu`).
fn is_python_option(word: &str) -> bool {
    word.strip_prefix('-').is_some_and(|letters| !letters.is_empty() && letters.bytes().all(|letter| b"bBdEiIOPqsSuvx".contains(&letter)))
}

/// What of `args` follows the options they begin with.
fn past_options(args: &[String], is_option: fn(&str) -> bool) -> &[String] {
    &args[args.iter().take_while(|word| is_option(word)).count()..]
}

/// The script a command line has `node` or `bun` run (`bun run` too), and the
/// arguments it gives it.
fn script_of(words: &[String]) -> Option<(&str, &[String])> {
    let (program, args) = words.split_first().filter(|(program, _)| runs_scripts(program))?;
    let args = match past_options(args, is_script_option) {
        [run, rest @ ..] if run == "run" && program_name(program) == "bun" => past_options(rest, is_script_option),
        args => args,
    };
    args.split_first().filter(|(script, _)| !script.starts_with('-')).map(|(script, args)| (script.as_str(), args))
}

/// Whether `bun run <name>` names one of a project's own scripts, a command
/// `bun` starts, rather than a file it runs itself.
fn is_project_script(name: &str) -> bool {
    !name.contains(['/', '\\']) && ![".js", ".cjs", ".mjs", ".jsx", ".ts", ".cts", ".mts", ".tsx"].iter().any(|end| name.ends_with(end))
}

/// A program's name: the last part of its path, in lower case, without what
/// Windows or a script's language ends it with.
fn program_name(program: &str) -> String {
    let name = program.rsplit(['/', '\\']).next().unwrap_or(program).to_ascii_lowercase();
    [".exe", ".cmd", ".bat", ".js", ".cjs", ".mjs"].iter().find_map(|end| name.strip_suffix(end)).unwrap_or(&name).to_owned()
}

/// Whether a process only starts another: one of [`LAUNCHERS`], itself or
/// run by its language's interpreter (`node /usr/bin/npx ...`), or another
/// program used as one (`go run`, `op run -- ...`, `bun run <name>`, the
/// node's own `mcp-escaped`).
fn is_launcher(process: &Started) -> bool {
    let launches = |program: &str| {
        let name = program_name(program);
        LAUNCHERS.contains(&name.as_str()) || is_yarn_release(&name)
    };
    let Some((first, args)) = process.words.split_first() else { return false };
    // npm calls itself `npm exec <package>`, all in its first word.
    if launches(first) || first.split_whitespace().next().is_some_and(launches) {
        return true;
    }
    if args.first().is_some_and(|word| word == crate::mcp_escaped::ARG) {
        return true;
    }
    let name = program_name(first);
    match name.as_str() {
        "go" => args.first().is_some_and(|word| word == "run"),
        // Its own options may come before `run`; what it starts, after `--`.
        "op" => args.iter().position(|word| word == "--").is_some_and(|end| args[..end].iter().any(|word| word == "run")),
        // `node --import tsx server.ts` is the server itself: only a script.
        _ if runs_scripts(first) => {
            let command = past_options(args, is_script_option).first().filter(|_| name == "bun").map(String::as_str);
            command == Some("x")
                || script_of(&process.words).is_some_and(|(script, _)| {
                    launches(script) || script.replace('\\', "/").ends_with("/tsx/dist/cli.mjs") || (command == Some("run") && is_project_script(script))
                })
        }
        _ if name.starts_with("python") => match past_options(args, is_python_option) {
            [flag, module, ..] if flag == "-m" => matches!(module.as_str(), "pipx" | "uv"),
            [script, ..] => launches(script),
            [] => false,
        },
        _ => false,
    }
}

/// Whether `child` is the program an npm package is built around, started by
/// the script (`parent`) the package gives as its command: a program in
/// `node_modules`, given the script's arguments as they are. Another that a
/// server runs (`rg` in a package of its own) is given arguments of its own.
/// Where there are none to tell by, it is the one named for it
/// ([`is_named_for`]).
fn is_packaged_program(parent: &Started, child: &Started) -> bool {
    let Some((script, args)) = script_of(&parent.words) else { return false };
    let Some((program, given)) = child.words.split_first() else { return false };
    let program = child.exe.as_deref().map_or_else(|| program.clone().into(), std::path::Path::to_string_lossy);
    given == args && program.split(['/', '\\']).any(|folder| folder == "node_modules") && (!args.is_empty() || is_named_for(&program, script))
}

/// Whether a program in `node_modules` is named for a script or for the npm
/// package the script is in (`docs-mcp` for `@acme/docs-mcp/dist/cli.js`), or
/// is either's build for one system, by its own name
/// (`docs-mcp/bin/docs-mcp-linux-x64`) or by that of the package it is in
/// (`docs-mcp-linux-x64/bin/server`).
fn is_named_for(program: &str, script: &str) -> bool {
    // Linux says so of one replaced since it started, by an update.
    let program = program.trim_end_matches(" (deleted)");
    let (name, built_in) = (program_name(program), npm_package(program));
    let is_build_of = |built: &str, wanted: &str| built.strip_prefix(wanted).and_then(|rest| rest.strip_prefix(['-', '_'])).is_some_and(names_system);
    [Some(program_name(script)), npm_package(script)]
        .into_iter()
        .flatten()
        .any(|wanted| name == wanted || is_build_of(&name, &wanted) || built_in.as_deref().is_some_and(|package| is_build_of(package, &wanted)))
}

/// What may come before the system in the name of a build for it: the
/// processor (`x86_64` is two words here) and, in a target triple, the vendor.
const BEFORE_SYSTEM: &[&str] = &[
    "x86", "64", "x64", "amd64", "i386", "i686", "ia32", "arm", "armv6", "armv7", "armv7l", "armhf", "arm64", "aarch64", "riscv64", "riscv64gc", "ppc64le", "powerpc64le", "s390x", "universal",
    "universal2", "unknown", "pc", "apple",
];

/// Whether what ends a build's name, in lower case, says which system it is
/// for: `linux-x64`, `win`, `linux_amd64`, `x86_64-unknown-linux-musl`. A
/// processor alone does not.
fn names_system(suffix: &str) -> bool {
    let system = suffix.split(['-', '_']).find(|word| !BEFORE_SYSTEM.contains(word));
    // `win` only as the whole word: others begin with it (`window`).
    system.is_some_and(|system| system == "win" || ["linux", "darwin", "macos", "win32", "win64", "windows"].iter().any(|os| system.starts_with(os)))
}

/// The npm package a file is in, without its scope, in lower case.
fn npm_package(path: &str) -> Option<String> {
    let folders: Vec<&str> = path.split(['/', '\\']).collect();
    let at = folders.iter().rposition(|folder| *folder == "node_modules")?;
    match folders[at + 1..] {
        [scope, package, _, ..] if scope.starts_with('@') => Some(package.to_ascii_lowercase()),
        [package, _, ..] => Some(package.to_ascii_lowercase()),
        _ => None,
    }
}

/// Whether a process's whole command line is `server`'s, whose program may be
/// named there by its path and here by its name alone.
fn runs_command(process: &Started, server: &[String]) -> bool {
    let (Some((program, args)), Some((wanted, wanted_args))) = (process.words.split_first(), server.split_first()) else { return false };
    args == wanted_args && !wanted.is_empty() && (program == wanted || (!wanted.contains(['/', '\\']) && program_name(program) == program_name(wanted)))
}

/// What a turn started, among a thread's processes, as far as the node can
/// tell it from the harness itself.
///
/// The harness is what the engine started (a child of this node), the runtime
/// it runs its session in ([`INNER_RUNTIMES`], a child of the harness: ended,
/// the harness is left without its session) and the tool servers either
/// started (ended, the harness is left without its tools).
/// What else that runtime starts, the turn's commands, is no part of it.
///
/// A tool server is a child of the harness or of that runtime that carries
/// [`TOOL_SERVER`]. One without it (given by a node from before it, or by a
/// harness that does not pass it on) is told by its command line: the node's
/// own executable serving tools ([`NODE_TOOL_SERVERS`]), or the whole of one
/// in `servers`, each the words of one the node has. Never by its program
/// alone: a shell that runs one command becomes it, so a command of the
/// turn's (`node build.js`) is such a child too. Where the server is a
/// launcher ([`is_launcher`]), what it starts is the server as well, and so
/// on down, and so is the program its npm package is built around
/// ([`is_packaged_program`]). What the server itself starts is work it does
/// for the turn.
///
/// Whatever else carries the thread's mark and began no
/// earlier than the turn was started in the turn. A harness already warm
/// when the turn began is older than the turn, and so is all it had running.
pub fn left_by_turn(all: &[Started], node: i32, turn_started_s: u64, own_exe: Option<&std::path::Path>, servers: &[Vec<String>]) -> Vec<Started> {
    // Each harness, and then each runtime, with whether [`TOOL_SERVER`] tells
    // what it started apart. In a harness that has it itself (its node was
    // started from inside a tool server) all it starts has it: there it says
    // nothing.
    let mut hosts: std::collections::HashMap<i32, bool> = all.iter().filter(|process| process.parent == Some(node)).map(|process| (process.pid, !process.tool_server)).collect();
    let runtimes: Vec<(i32, bool)> = all.iter().filter(|process| is_inner_runtime(process)).filter_map(|process| Some((process.pid, *hosts.get(&process.parent?)?))).collect();
    hosts.extend(runtimes);
    let serves_tools = |process: &Started| {
        process.parent.and_then(|parent| hosts.get(&parent)).is_some_and(|told| {
            (*told && process.tool_server)
                || (own_exe.is_some_and(|own| process.exe.as_deref() == Some(own)) && process.words.get(1).is_some_and(|word| NODE_TOOL_SERVERS.contains(&word.as_str())))
                || servers.iter().any(|server| runs_command(process, server))
        })
    };
    let mut follow: Vec<&Started> = all.iter().filter(|process| serves_tools(process)).collect();
    let mut serving: std::collections::HashSet<i32> = follow.iter().map(|process| process.pid).collect();
    while let Some(server) = follow.pop() {
        let launcher = is_launcher(server);
        for process in all.iter().filter(|process| process.parent == Some(server.pid) && (launcher || is_packaged_program(server, process))) {
            if serving.insert(process.pid) {
                follow.push(process);
            }
        }
    }
    all.iter().filter(|process| process.started_s >= turn_started_s && !hosts.contains_key(&process.pid) && !serving.contains(&process.pid)).cloned().collect()
}

/// What this node says when a thread's Isolated VM cannot run its harness
/// until someone sets the machine up otherwise, lowercase, anywhere in the
/// error: `vm-exec` says it and exits, which reads as a harness that `exited
/// unexpectedly`, and no harness ever ran. The hub reads by the same words
/// (`pill-hub`'s `runner::recovery::VM_REFUSED`).
const VM_REFUSED: &[&str] = &[
    "its guest image is older",
    "update the guest image on this machine",
    "isolated vm's network is off",
    "not installed in the thread's isolated vm",
    "cannot run an isolated vm",
    "holds no model credential",
    "the vm's proxy cannot carry",
];

/// Whether a turn's error says its harness's process ended under it
/// unplanned (HC-R2 C4): it exited unexpectedly, was killed by a signal, or
/// ran out of memory. What it left running is reaped before the thread is
/// taken up again ([`crash_orphans`]). Never an Isolated VM that could not
/// run it at all ([`VM_REFUSED`]).
pub fn is_crash(error: &str) -> bool {
    let error = error.to_lowercase();
    if VM_REFUSED.iter().any(|said| error.contains(said)) {
        return false;
    }
    let first = error.lines().next().unwrap_or_default();
    ["exited unexpectedly", "killed by signal", "stream ended without done"].iter().any(|said| error.contains(said))
        || ["exit code 137", "exit status 137", "sigkill", "sigsegv", "sigabrt", "sigbus", "out of memory", "process exited"].iter().any(|said| first.contains(said))
        || kill_of(first).is_some()
}

/// How a crashed harness ([`is_crash`]) was killed, when its error says it
/// was killed outright: idle warm sessions are let go before the thread is
/// taken up again either way, since a plain `SIGKILL` may well be the
/// kernel's out-of-memory killer; only words that say so blame memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kill {
    /// Out of memory, said in words: `out of memory`, `oom-kill`, `oom`.
    OutOfMemory,
    /// A plain `SIGKILL` (signal 9, exit 137), with nothing saying why.
    Sigkill,
}

/// How a crash ([`is_crash`]) was killed ([`Kill`]), if its error says.
pub fn kill_of(error: &str) -> Option<Kill> {
    let error = error.to_lowercase();
    if is_oom(&error) {
        return Some(Kill::OutOfMemory);
    }
    ["signal 9", "exit code 137", "exit status 137", "sigkill"].iter().any(|said| error.contains(said)).then_some(Kill::Sigkill)
}

/// Whether an error says, in words, that the machine ran out of memory:
/// `out of memory`, `oom-kill`, `oomkill`, or `oom` as a word of its own
/// (never in `room`). A bare `SIGKILL` or exit 137 is no such word.
pub fn is_oom(error: &str) -> bool {
    let error = error.to_lowercase();
    let word = |c: char| c.is_ascii_alphanumeric();
    let oom = error.match_indices("oom").any(|(at, _)| !error[..at].chars().next_back().is_some_and(word) && !error[at + 3..].chars().next().is_some_and(word));
    oom || ["out of memory", "oom-kill", "oomkill"].iter().any(|said| error.contains(said))
}

/// What a crashed harness left running among a thread's processes (`all`,
/// [`of_thread`]): every one whose parent is gone (ended, or it was taken
/// over by the system or another reaper, none of the thread's own and not
/// the node), with all it started. Never the node (`node`) or what it runs
/// under (`spared`), never a process the node itself started (its parent
/// is the node, alive: a harness or a job), and only one started from
/// `since_s` (the crashed turn's start, as [`left_by_turn`] reads it: a
/// command an earlier turn left running on purpose stays) to `cutoff_s`
/// (never a fresh harness the thread was taken up again on).
pub fn crash_orphans(all: &[Started], node: i32, spared: &[i32], since_s: u64, cutoff_s: u64, alive: impl Fn(i32) -> bool) -> Vec<Started> {
    let ours: std::collections::HashSet<i32> = all.iter().map(|process| process.pid).collect();
    let kept = |process: &Started| process.pid != node && !spared.contains(&process.pid) && process.started_s >= since_s && process.started_s <= cutoff_s;
    let mut orphans: std::collections::HashSet<i32> = all
        .iter()
        .filter(|process| kept(process))
        .filter(|process| match process.parent {
            None => true,
            Some(parent) if parent == node => !alive(parent),
            Some(parent) => !ours.contains(&parent) || !alive(parent),
        })
        .map(|process| process.pid)
        .collect();
    // With all they started, however deep.
    loop {
        let more: Vec<i32> = all
            .iter()
            .filter(|process| kept(process) && !orphans.contains(&process.pid) && process.parent.is_some_and(|parent| orphans.contains(&parent)))
            .map(|process| process.pid)
            .collect();
        if more.is_empty() {
            break;
        }
        orphans.extend(more);
    }
    let mut found: Vec<Started> = all.iter().filter(|process| orphans.contains(&process.pid)).cloned().collect();
    found.sort_by_key(|process| process.pid);
    found
}

/// This process and every process it runs under, up to the first.
pub fn lineage() -> Vec<i32> {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};
    let mut system = System::new();
    system.refresh_processes_specifics(ProcessesToUpdate::All, ProcessRefreshKind::new());
    let mut chain = vec![std::process::id() as i32];
    let mut at = sysinfo::Pid::from_u32(std::process::id());
    while let Some(parent) = system.process(at).and_then(|process| process.parent()) {
        if chain.contains(&(parent.as_u32() as i32)) {
            break;
        }
        chain.push(parent.as_u32() as i32);
        at = parent;
    }
    chain
}

/// Reaps what a crashed harness of `thread` left running
/// ([`crash_orphans`]), started from `since_s` to `cutoff_s`: asked to end,
/// given `grace`, then made to. Blocking; returns the ones that were alive.
pub fn reap_crash_orphans(thread: &str, since_s: u64, cutoff_s: u64, grace: Duration) -> Vec<i32> {
    let chain = lineage();
    let node = chain[0];
    let orphans = crash_orphans(&of_thread(thread), node, &chain[1..], since_s, cutoff_s, alive);
    let pids: Vec<i32> = orphans.iter().map(|process| process.pid).collect();
    end(&pids, grace)
}

/// End processes: ask each, give them `grace`, then insist. Returns the ones
/// that were alive when asked.
pub fn end(pids: &[i32], grace: Duration) -> Vec<i32> {
    let found: Vec<i32> = pids.iter().copied().filter(|pid| alive(*pid)).collect();
    for pid in &found {
        signal_pid(*pid, Signal::Terminate);
    }
    let deadline = std::time::Instant::now() + grace;
    while std::time::Instant::now() < deadline && found.iter().any(|pid| alive(*pid)) {
        std::thread::sleep(Duration::from_millis(50));
    }
    for pid in found.iter().filter(|pid| alive(**pid)) {
        signal_pid(*pid, Signal::Kill);
    }
    found
}

// ------------------------------------------------------------ process trees

/// This OS's process trees (`pill_platform::process`): a program and all it
/// starts, cancelled and reaped as one. Unix: the platform's process-group
/// tree. Windows: [`windows_tree::WindowsTree`], the harness's Job-owned
/// child.
#[cfg(unix)]
pub type Supervisor = pill_platform::process::UnixSupervisor;
#[cfg(unix)]
pub type Tree = pill_platform::process::UnixTree;
#[cfg(windows)]
pub type Supervisor = windows_tree::WindowsSupervisor;
#[cfg(windows)]
pub type Tree = windows_tree::WindowsTree;

/// The process-wide Windows spawn lock (`pill_platform::process`): held
/// from a child's first inheritable handle to its last one closed, so no
/// spawn on another thread inherits another child's streams. A no-op off
/// Windows. `appcontainer`'s confined spawns and the terminal's pipe spawns
/// take it in the platform.
///
/// `windows_tree::WindowsSupervisor` does not need it: the harness's
/// Windows `Command` keeps every handle of this process non-inheritable,
/// copies the child's streams into an escrow process started with
/// `bInheritHandles = 0`, and starts the child from that escrow
/// (`PARENT_PROCESS` + `HANDLE_LIST`), so it neither leaks nor inherits
/// another child's streams; holding the lock through its retry backoff
/// would only stall confined and terminal spawns.
///
/// Phase 3B: before `appcontainer::spawn` is turned on for integration
/// runs, every remaining Windows spawn of the node through
/// `std::process::Command` or `tokio::process::Command` (both inherit every
/// inheritable handle of this process) must go through [`spawn_std`] or
/// [`with_spawn_lock`], or a confined child's stream may leak into it.
pub use pill_platform::process::{spawn_lock, spawn_std, with_spawn_lock, SpawnLockGuard};

/// Starts `spec` as the leader of a tree of its own ([`Supervisor`]).
#[cfg(any(unix, windows))]
pub fn spawn_tree(spec: LaunchSpec) -> std::io::Result<Tree> {
    Supervisor::default().spawn(spec)
}

/// The Windows backend of `pill_platform::process`: the harness's own
/// `process::{Command, Child}` (a Job Object with kill-on-close, joined at
/// creation, so nothing the leader starts escapes it), reused as it is.
/// Here, not in `pill-platform`, because the harness is this workspace's.
///
/// Windows has no gentler ask than termination for a child that is not on
/// a console of the node's, and the harness ends the whole Job the moment
/// its leader ends: so `cancel` terminates the Job, a teardown's grace is
/// never waited out, and what a leader leaves never outlives it (an
/// [`AsyncProcessTree::exited`] is already the teardown).
#[cfg(windows)]
pub mod windows_tree {
    use std::io;
    use std::time::Duration;

    use pill_platform::process::{AsyncProcessTree, ExitStatus, LaunchSpec, ProcessSupervisor, ProcessTree, StdioSpec};
    use pill_platform::PlatformCapability;
    use zeron_harness::process::{Child, ChildStdin, Command, Stdio};

    /// Starts [`WindowsTree`]s.
    #[derive(Clone, Copy, Debug, Default)]
    pub struct WindowsSupervisor;

    fn stdio(spec: StdioSpec) -> Stdio {
        match spec {
            StdioSpec::Null => Stdio::null(),
            StdioSpec::Inherit => Stdio::inherit(),
            StdioSpec::Piped => Stdio::piped(),
        }
    }

    impl ProcessSupervisor for WindowsSupervisor {
        type Tree = WindowsTree;

        fn capability(&self) -> PlatformCapability {
            pill_platform::process::capability()
        }

        fn spawn(&self, spec: LaunchSpec) -> io::Result<WindowsTree> {
            // No child setup exists on Windows; were one ever added, this
            // backend could not run it, and refuses rather than drop it.
            spec.refuse_child_setup("the Windows process supervisor")?;
            let mut command = Command::new(&spec.program);
            command.args(&spec.args);
            if spec.clear_env {
                command.env_clear();
            }
            // The harness's command compares names as Windows does.
            for (name, value) in &spec.env {
                match value {
                    Some(value) => command.env(name, value),
                    None => command.env_remove(name),
                };
            }
            if let Some(cwd) = &spec.cwd {
                command.current_dir(cwd);
            }
            command.stdin(stdio(spec.stdin)).stdout(stdio(spec.stdout)).stderr(stdio(spec.stderr));
            // Not under the spawn lock: the harness spawns through an
            // escrow process started with `bInheritHandles = 0` (see
            // `spawn_lock`'s note above).
            let child = command.spawn()?;
            let pid = child.id().unwrap_or_default();
            Ok(WindowsTree { child, pid, finished: None })
        }
    }

    /// A Job-owned child and all it starts. Dropping it closes the Job,
    /// which kills the lot.
    #[derive(Debug)]
    pub struct WindowsTree {
        child: Child,
        pid: u32,
        /// How the leader ended; the Job ended with it.
        finished: Option<ExitStatus>,
    }

    impl WindowsTree {
        fn ended(&mut self, status: std::process::ExitStatus) -> ExitStatus {
            let status = ExitStatus::from(status);
            self.finished = Some(status);
            status
        }
    }

    impl ProcessTree for WindowsTree {
        /// The harness's own stdin (async): it tells the child's monitor
        /// when it closes.
        type Stdin = ChildStdin;
        /// Plain files, read synchronously ([`AsyncProcessTree`] has the
        /// async forms).
        type Stdout = std::fs::File;
        type Stderr = std::fs::File;

        fn id(&self) -> u32 {
            self.pid
        }

        fn take_stdin(&mut self) -> Option<Self::Stdin> {
            self.child.stdin.take()
        }

        // Never read through Tokio yet, so nothing is in flight and the
        // file is handed back whole.
        fn take_stdout(&mut self) -> Option<Self::Stdout> {
            self.child.stdout.take().and_then(|pipe| pipe.try_into_std().ok())
        }

        fn take_stderr(&mut self) -> Option<Self::Stderr> {
            self.child.stderr.take().and_then(|pipe| pipe.try_into_std().ok())
        }

        fn cancel(&mut self) -> io::Result<()> {
            if self.finished.is_some() {
                return Ok(());
            }
            self.child.start_kill()
        }

        fn terminate_after(&mut self, _grace: Duration) -> io::Result<ExitStatus> {
            self.cancel()?;
            self.wait()
        }

        fn wait(&mut self) -> io::Result<ExitStatus> {
            loop {
                if let Some(status) = self.try_exit_status()? {
                    return Ok(status);
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }

        fn try_exit_status(&mut self) -> io::Result<Option<ExitStatus>> {
            if let Some(status) = self.finished {
                return Ok(Some(status));
            }
            Ok(self.child.try_wait()?.map(|status| self.ended(status)))
        }
    }

    impl AsyncProcessTree for WindowsTree {
        type AsyncStdin = ChildStdin;
        type AsyncStdout = tokio::fs::File;
        type AsyncStderr = tokio::fs::File;

        fn take_async_stdin(&mut self) -> io::Result<Option<Self::AsyncStdin>> {
            Ok(self.child.stdin.take())
        }

        fn take_async_stdout(&mut self) -> io::Result<Option<Self::AsyncStdout>> {
            Ok(self.child.stdout.take())
        }

        fn take_async_stderr(&mut self) -> io::Result<Option<Self::AsyncStderr>> {
            Ok(self.child.stderr.take())
        }

        async fn exited(&mut self) -> io::Result<ExitStatus> {
            if let Some(status) = self.finished {
                return Ok(status);
            }
            let status = self.child.wait().await?;
            Ok(self.ended(status))
        }

        async fn finish(&mut self, _grace: Duration) -> io::Result<ExitStatus> {
            self.exited().await
        }

        async fn terminate_within(&mut self, _grace: Duration, reap: Duration) -> io::Result<ExitStatus> {
            if let Some(status) = self.finished {
                return Ok(status);
            }
            self.child.start_kill()?;
            match tokio::time::timeout(reap, self.child.wait()).await {
                Ok(status) => Ok(self.ended(status?)),
                Err(_) => Err(io::Error::new(io::ErrorKind::TimedOut, format!("process {} did not end within {} ms of its Job's end", self.pid, reap.as_millis()))),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(command: &str) -> Vec<String> {
        command.split(' ').map(str::to_owned).collect()
    }

    fn started(pid: i32, parent: i32, started_s: u64, command: &str, exe: &str) -> Started {
        Started { pid, parent: Some(parent), started_s, command: command.to_owned(), words: words(command), exe: Some(exe.into()), tool_server: false }
    }

    /// HC-R2: what a crashed harness left running is told by its parent
    /// being gone; the node, what it runs under, what the node runs (a live
    /// child of it) and anything started after the crash are spared.
    #[test]
    fn a_crashed_harness_leaves_orphans_reaped_and_spares_the_rest() {
        let all = [
            // The node's own job for the thread: its parent, the node, lives.
            started(20, 1000, 50, "job", "/bin/job"),
            // Left by the dead harness (pid 30): taken over by init.
            started(31, 1, 60, "sh -c build", "/bin/sh"),
            started(32, 31, 60, "cargo build", "/bin/cargo"),
            // Its parent, the harness, is gone without being reaped yet.
            started(33, 30, 61, "rg needle", "/bin/rg"),
            // Taken over by a subreaper that is not the thread's.
            started(34, 777, 62, "tail -f log", "/bin/tail"),
            // A fresh harness the thread was taken up again on, after the crash.
            started(40, 1, 200, "harness --serve", "/opt/harness"),
            // The node itself, and what it runs under, never.
            started(1000, 900, 10, "pill-node", "/opt/node"),
            started(900, 1, 5, "supervisor", "/bin/supervisor"),
        ];
        let alive = |pid: i32| pid != 30;
        let reaped: Vec<i32> = crash_orphans(&all, 1000, &[900, 1], 55, 100, alive).iter().map(|process| process.pid).collect();
        assert_eq!(reaped, [31, 32, 33, 34]);
        // A command an earlier turn left running on purpose (`nohup`, a dev
        // server), its parent long gone: spared, as begun before the turn.
        let earlier = [started(70, 1, 20, "nohup dev-server", "/bin/dev-server"), started(71, 1, 60, "sh -c build", "/bin/sh")];
        let reaped: Vec<i32> = crash_orphans(&earlier, 1000, &[900, 1], 55, 100, alive).iter().map(|process| process.pid).collect();
        assert_eq!(reaped, [71], "only what the crashed turn started");
        // A node that is the first process: its children are its own, not orphans.
        let under_init = [started(50, 1, 60, "job", "/bin/job"), started(51, 50, 60, "child", "/bin/child")];
        assert!(crash_orphans(&under_init, 1, &[], 0, 100, |_| true).is_empty());
    }

    /// The two errors `itm_01MAKVHWNCY2BW8B2R8DGWTWSC` reported, verbatim, and
    /// every other refusal of an Isolated VM's: `vm-exec` exits on each, and
    /// none is a harness that crashed.
    #[test]
    fn an_isolated_vm_that_cannot_run_the_harness_is_no_crash() {
        let no_network = [crate::vm::exec::NO_NETWORK_DRIVER, crate::vm::exec::NO_NETWORK_PROGRAM]
            .map(|why| format!("Claude exited unexpectedly (exit code 127)\nstderr: pill: claude does not run: {why}, and an isolated thread's harness never runs on this machine itself"));
        for refused in [
            "harness protocol error: initialize: app-server exited before responding; stderr: pill: the Isolated VM: its guest image is older than this harness needs. Update the guest image on this machine, then send your message again",
            "harness protocol error: initialize: app-server exited before responding; Antigravity exited unexpectedly (exit code 126): pill: the Isolated VM: its guest image is older than this harness needs. Update the guest image on this machine, then …",
            "Antigravity exited unexpectedly (exit code 126): starting\npill: agy cannot run: its Isolated VM's network is off, and it reaches its models through that alone",
            "Codex exited unexpectedly (exit code 127): codex is not installed in the thread's Isolated VM",
            "Codex exited unexpectedly (exit code 126)\nstderr: this machine cannot run an Isolated VM: no KVM",
            &no_network[0],
            &no_network[1],
            "harness protocol error: initialize: app-server exited before responding; Antigravity exited unexpectedly (exit code 127): pill: agy does not run: the run holds no model credential the VM's proxy can carry (a sign-in stays on the machine), and an isolated thread's harness never runs on this machine itself. Provide an API key, or run it in a thread that is not isolated",
            "Claude exited unexpectedly (exit code 127)\nstderr: pill: claude does not run: the VM's proxy cannot carry ANTHROPIC_API_KEY (anthropic: the value cannot be a header), and an isolated thread's harness never runs on this machine itself",
        ] {
            assert!(!is_crash(refused), "{refused}");
        }
        assert!(is_crash("Antigravity exited unexpectedly (exit code 126): boom"), "that exit alone still is");
        assert!(is_crash("Codex exited unexpectedly (exit code 127): pill: codex does not run: the VM's egress proxy did not start (another run holds it), and an isolated thread's harness never runs on this machine itself"), "a proxy that did not start may the next time, though its refusal ends in the same words");
        assert!(is_crash("Codex exited unexpectedly (exit code 1): pill: the Isolated VM ended the harness without its exit"), "a VM that went away under it is a crash");
    }

    #[test]
    fn a_crash_and_an_out_of_memory_kill_are_told_from_other_failures() {
        for crash in ["Claude exited unexpectedly (killed by signal 9)", "Codex exited unexpectedly (exit code 137): out of memory", "harness stream ended without Done", "OOM-killed"] {
            assert!(is_crash(crash), "{crash}");
        }
        for other in ["429 Too Many Requests", "the model said no", "Interrupted by user", "a room is booked"] {
            assert!(!is_crash(other), "{other}");
        }
        assert!(is_crash("process killed: signal 9") && is_crash("Exit status 137"), "a bare SIGKILL is still a crash");
        for oom in ["Codex exited unexpectedly (exit code 137): out of memory", "oom-kill", "OOMKilled", "OOM-killed", "killed (oom)"] {
            assert!(is_oom(oom), "{oom}");
            assert_eq!(kill_of(oom), Some(Kill::OutOfMemory), "{oom}");
        }
        for sigkill in ["Claude exited unexpectedly (killed by signal 9)", "exit code 137", "exit status 137", "killed by SIGKILL"] {
            assert!(!is_oom(sigkill), "a bare SIGKILL never blames memory: {sigkill}");
            assert_eq!(kill_of(sigkill), Some(Kill::Sigkill), "{sigkill}");
        }
        for other in ["Claude exited unexpectedly (exit code 1): boom", "zoom room", "harness stream ended without Done"] {
            assert!(!is_oom(other) && kill_of(other).is_none(), "{other}");
        }
    }

    #[test]
    fn what_a_turn_started_is_told_from_the_harness_and_its_tool_servers() {
        let own = std::path::Path::new("/opt/node");
        let servers = [words("/opt/carried-server --stdio")];
        // A harness that started with the turn: all of it is as new as the turn.
        let cold = [
            started(10, 1, 100, "harness --serve", "/opt/harness"),
            started(11, 10, 100, "/opt/node tools", "/opt/node"),
            started(12, 10, 100, "/opt/carried-server --stdio", "/opt/carried-server"),
            started(13, 10, 105, "sh -c long", "/bin/sh"),
            started(14, 13, 105, "long", "/bin/long"),
            // Left with no parent of its own, by a command that has gone.
            started(15, 999, 106, "left-behind", "/bin/left-behind"),
            // Antigravity's own runtime, and a command of the turn's it ran.
            started(16, 10, 100, "/opt/agy/localharness_external --port 0", "/opt/agy/localharness_external"),
            started(17, 16, 104, "sh -c build", "/bin/sh"),
            started(18, 17, 104, "build", "/bin/build"),
            // The tool servers that runtime started for the node, and the
            // node's own executable run by a command of the turn's.
            started(19, 16, 100, "/opt/node tools", "/opt/node"),
            started(20, 16, 100, "/opt/carried-server --stdio", "/opt/carried-server"),
            started(21, 17, 104, "/opt/node tools", "/opt/node"),
        ];
        let left: Vec<i32> = left_by_turn(&cold, 1, 100, Some(own), &servers).iter().map(|process| process.pid).collect();
        assert_eq!(left, [13, 14, 15, 17, 18, 21]);

        // It is told by its program, wherever the system says it: never by
        // words of a command, nor where a command of the turn's started it.
        let runtime = |exe: Option<&str>, command: &str, parent| Started { exe: exe.map(Into::into), ..started(16, parent, 100, command, "/x") };
        for (process, kept) in [
            (runtime(Some("/opt/agy/localharness_external (deleted)"), "x", 10), true),
            (runtime(Some("/opt/agy/localharness_external.exe"), "x", 10), true),
            (runtime(None, "/opt/agy/localharness_external --port 0", 10), true),
            (runtime(None, "cat /opt/agy/localharness_external", 10), false),
            (runtime(Some("/bin/cat"), "/opt/agy/localharness_external", 10), false),
            (runtime(Some("/opt/agy/localharness_external"), "x", 13), false),
        ] {
            let all = [cold[0].clone(), cold[3].clone(), process];
            let left = left_by_turn(&all, 1, 100, Some(own), &servers);
            assert_eq!(!left.iter().any(|left| left.pid == 16), kept, "{:?}", all[2]);
        }

        // A harness warm from before: only what began with this turn.
        let warm = [
            started(10, 1, 50, "harness --serve", "/opt/harness"),
            started(11, 10, 50, "/opt/node tools", "/opt/node"),
            started(20, 10, 60, "kept-from-an-earlier-turn", "/bin/kept"),
            started(21, 10, 100, "sh -c long", "/bin/sh"),
        ];
        let left: Vec<i32> = left_by_turn(&warm, 1, 100, Some(own), &servers).iter().map(|process| process.pid).collect();
        assert_eq!(left, [21]);

        // The node's own executable run by a command is not a tool server.
        let nested = [started(10, 1, 100, "harness", "/opt/harness"), started(30, 10, 101, "sh", "/bin/sh"), started(31, 30, 101, "/opt/node tools", "/opt/node")];
        let left: Vec<i32> = left_by_turn(&nested, 1, 100, Some(own), &servers).iter().map(|process| process.pid).collect();
        assert_eq!(left, [30, 31]);
    }

    /// A cold harness (10), its inner runtime (11), and one more process the
    /// harness or that runtime started.
    fn cold_with(under: i32, process: Started) -> Vec<Started> {
        vec![
            started(10, 1, 100, "harness --serve", "/opt/harness"),
            started(11, 10, 100, "/opt/agy/localharness_external", "/opt/agy/localharness_external"),
            Started { parent: Some(under), ..process },
        ]
    }

    /// Whether a Stop spares the process `pid`.
    fn spares(all: &[Started], servers: &[Vec<String>], pid: i32) -> bool {
        !left_by_turn(all, 1, 100, Some(std::path::Path::new("/opt/node")), servers).iter().any(|left| left.pid == pid)
    }

    /// The node's own executable is a tool server only where it serves tools.
    #[test]
    fn the_nodes_own_executable_is_spared_only_as_a_tool_server() {
        for under in [10, 11] {
            for (command, kept) in [
                ("/opt/node tools", true),
                ("/opt/node mcp", true),
                ("/opt/node mcp-http", true),
                ("/opt/node", false),
                ("/opt/node gc --dry-run", false),
                ("/opt/node install-harness tools", false),
                ("/opt/node toolsmith", false),
            ] {
                assert_eq!(spares(&cold_with(under, started(20, 0, 101, command, "/opt/node")), &[], 20), kept, "{command} under {under}");
            }
        }
    }

    /// A server with no mark is told by its whole command line, never by its
    /// program alone.
    #[test]
    fn a_turns_command_by_a_servers_program_is_no_server() {
        let servers = [words("node /srv/docs.js --stdio"), words("/usr/bin/python3 -m tracker"), Vec::new(), vec![String::new()]];
        for under in [10, 11] {
            for (command, kept) in [
                ("node /srv/docs.js --stdio", true),
                ("/usr/local/bin/node /srv/docs.js --stdio", true),
                ("/usr/bin/python3 -m tracker", true),
                ("node build.js", false),
                ("node /srv/docs.js", false),
                ("node /srv/docs.js --stdio --more", false),
                ("python3 script.py", false),
                ("/home/me/bin/python3 -m tracker", false),
                ("bash -c node /srv/docs.js --stdio", false),
            ] {
                assert_eq!(spares(&cold_with(under, started(20, 0, 101, command, "/usr/bin/x")), &servers, 20), kept, "{command} under {under}");
            }
        }
    }

    /// A server the node gave is told by its mark, and so is what a launcher
    /// starts for it, however deep; what the server itself starts is the
    /// turn's.
    #[test]
    fn a_marked_tool_server_is_spared_through_its_launcher() {
        let marked = |pid, parent, command: &str, exe: &str| Started { tool_server: true, ..started(pid, parent, 101, command, exe) };
        // npm writes its own title over its words, as one.
        let npm = Started { words: vec!["npm exec @acme/docs-mcp --stdio".to_owned()], ..marked(20, 0, "npm exec @acme/docs-mcp --stdio", "/usr/bin/node") };
        for under in [10, 11] {
            let mut all = cold_with(under, npm.clone());
            all.extend([
                marked(21, 20, "sh -c docs-mcp --stdio", "/bin/sh"),
                marked(22, 21, "node /cache/docs-mcp --stdio", "/usr/bin/node"),
                // Work the server does for the turn, through a shell of its own.
                marked(23, 22, "sh -c make", "/bin/sh"),
                marked(24, 23, "make", "/usr/bin/make"),
                marked(30, under, "uv tool uvx tracker-mcp", "/usr/bin/uv"),
                marked(31, 30, "/cache/bin/python /cache/bin/tracker-mcp", "/usr/bin/python3.12"),
                // One with no launcher, and a turn's command by its program.
                marked(40, under, "node /srv/notes.js", "/usr/bin/node"),
                started(50, under, 101, "node build.js", "/usr/bin/node"),
                started(51, under, 101, "npx jest", "/usr/bin/node"),
                started(52, 51, 101, "node jest", "/usr/bin/node"),
            ]);
            let left: Vec<i32> = left_by_turn(&all, 1, 100, None, &[]).iter().map(|process| process.pid).collect();
            assert_eq!(left, [23, 24, 50, 51, 52], "under {under}");
        }

        // A launcher told by its command line alone is followed too.
        let all = [started(10, 1, 100, "harness", "/opt/harness"), started(20, 10, 100, "uvx tracker-mcp", "/usr/bin/uvx"), started(21, 20, 100, "python tracker-mcp", "/usr/bin/python3")];
        assert!(left_by_turn(&all, 1, 100, None, &[words("uvx tracker-mcp")]).is_empty());

        // A command of the turn's that has the mark of a server it ran under
        // is no child of the harness: ended.
        let all = [started(10, 1, 100, "harness", "/opt/harness"), started(20, 10, 101, "sh -c x", "/bin/sh"), marked(21, 20, "x", "/bin/x")];
        assert_eq!(left_by_turn(&all, 1, 100, None, &[]).len(), 2);

        // A node that itself runs under a tool server: all it starts has the
        // mark, which then tells nothing apart.
        let all = [marked(10, 1, "harness", "/opt/harness"), marked(20, 10, "make", "/usr/bin/make"), marked(21, 10, "/opt/node tools", "/opt/node")];
        let left: Vec<i32> = left_by_turn(&all, 1, 100, Some(std::path::Path::new("/opt/node")), &[]).iter().map(|process| process.pid).collect();
        assert_eq!(left, [20]);

        // Only there, and in the runtime it runs its session in: beside it,
        // another harness's mark still tells its server apart.
        let all = [
            marked(10, 1, "harness", "/opt/harness"),
            marked(11, 10, "/opt/agy/localharness_external", "/opt/agy/localharness_external"),
            marked(20, 10, "make", "/usr/bin/make"),
            marked(21, 11, "make", "/usr/bin/make"),
            started(30, 1, 101, "harness", "/opt/harness"),
            started(31, 30, 101, "/opt/agy/localharness_external", "/opt/agy/localharness_external"),
            marked(40, 30, "docs-mcp", "/opt/docs-mcp"),
            marked(41, 31, "docs-mcp", "/opt/docs-mcp"),
            started(42, 30, 101, "make", "/usr/bin/make"),
        ];
        let left: Vec<i32> = left_by_turn(&all, 1, 100, None, &[]).iter().map(|process| process.pid).collect();
        assert_eq!(left, [20, 21, 42]);
    }

    /// A process that shows no mark is a thread's only between two of its
    /// own, and a tool server's only where it leads to one.
    #[test]
    fn a_process_with_a_hidden_environment_is_found_between_a_threads_own() {
        let marked = |pid, parent, command: &str| Started { tool_server: true, ..started(pid, parent, 101, command, "/usr/bin/node") };
        let hidden = [
            // The node (1) was started from a shell too.
            started(2, 0, 1, "zsh", "/bin/zsh"),
            // A server's shell, and one more under it.
            started(20, 10, 101, "bash -c cd x && sh start.sh", "/bin/bash"),
            started(21, 20, 101, "sh start.sh", "/bin/sh"),
            // A turn's.
            started(30, 10, 101, "zsh -c cd x && npx jest", "/bin/zsh"),
            // Nothing of the thread's below it, and nothing above it.
            started(40, 10, 101, "sh -c true", "/bin/sh"),
            started(50, 2, 101, "sh -c other", "/bin/sh"),
            // Two that name each other, as no system should say.
            started(60, 61, 101, "sh", "/bin/sh"),
            started(61, 60, 101, "sh", "/bin/sh"),
        ];
        let found = vec![
            started(10, 1, 100, "harness", "/opt/harness"),
            marked(22, 21, "npm exec docs-mcp"),
            marked(23, 22, "node /cache/docs-mcp"),
            // Work of the server's, through a shell that stays.
            marked(25, 24, "make"),
            started(31, 30, 101, "npx jest", "/usr/bin/node"),
            started(51, 50, 101, "left-behind", "/bin/left-behind"),
            started(62, 61, 101, "x", "/bin/x"),
        ];
        let hidden: Vec<Started> = hidden.into_iter().chain([started(24, 23, 101, "sh -c make; true", "/bin/sh")]).collect();
        let all = with_bridges(found, 1, |pid| hidden.iter().find(|process| process.pid == pid).map(|process| (process.clone(), false)));
        let bridges: Vec<(i32, bool)> = all[7..].iter().map(|process| (process.pid, process.tool_server)).collect();
        assert_eq!(bridges, [(20, true), (21, true), (24, true), (30, false)]);

        let mut left: Vec<i32> = left_by_turn(&all, 1, 100, None, &[]).iter().map(|process| process.pid).collect();
        left.sort_unstable();
        assert_eq!(left, [24, 25, 30, 31, 51, 62], "the server, its shells and its launcher are spared");
    }

    /// The bridges of a thread's processes (`found`) among others that run
    /// (`others`, each with whether it shows a thread's mark), under the node 1.
    fn bridges(found: &[Started], others: &[(Started, bool)]) -> Vec<i32> {
        let all = with_bridges(found.to_vec(), 1, |pid| others.iter().find(|(process, _)| process.pid == pid).cloned());
        all[found.len()..].iter().map(|process| process.pid).collect()
    }

    /// Another thread's process between two of a thread's own is not the
    /// thread's, and neither is a hidden one on either side of it.
    #[test]
    fn another_threads_process_is_no_bridge() {
        let found = [started(10, 1, 100, "harness", "/opt/harness"), started(23, 22, 101, "make", "/usr/bin/make")];
        let between = |marked: bool| {
            [
                (started(20, 10, 101, "sh -c pill", "/bin/sh"), false),
                (started(21, 20, 101, "harness", "/opt/harness"), marked),
                (started(22, 21, 101, "sh -c make", "/bin/sh"), false),
            ]
        };
        assert_eq!(bridges(&found, &between(false)), [20, 21, 22], "all hidden");
        assert!(bridges(&found, &between(true)).is_empty(), "one is another thread's");
    }

    /// The node is not a thread's, though one of the thread's started it and
    /// it started another.
    #[test]
    fn the_node_is_no_bridge() {
        let found = [started(5, 0, 90, "a-command-of-the-threads", "/bin/x"), started(10, 2, 100, "harness", "/opt/harness")];
        let others = |node: i32| [(started(node, 5, 95, "/opt/node", "/opt/node"), false), (started(2, node, 99, "sh -c harness", "/bin/sh"), false)];
        assert_eq!(bridges(&found, &others(3)), [2, 3], "another program there");
        assert!(bridges(&found, &others(1)).is_empty());
    }

    /// A parent younger than its child only has the pid of the one that
    /// started it, at each step up to the thread's own.
    #[test]
    fn a_process_younger_than_its_child_is_no_bridge() {
        for (harness_s, upper_s, lower_s, kept) in [
            (100, 100, 100, true),
            (100, 101, 102, true),
            (100, 101, 104, false),
            (100, 103, 102, false),
            (102, 101, 101, false),
        ] {
            let found = [started(10, 1, harness_s, "harness", "/opt/harness"), started(22, 21, 103, "make", "/usr/bin/make")];
            let others = [(started(20, 10, upper_s, "sh -c a", "/bin/sh"), false), (started(21, 20, lower_s, "sh -c b", "/bin/sh"), false)];
            let wanted: &[i32] = if kept { &[20, 21] } else { &[] };
            assert_eq!(bridges(&found, &others), wanted, "{harness_s} {upper_s} {lower_s}");
        }
    }

    /// What runs under a live harness's hidden shell was not left by a crash.
    /// Once the harness has ended, the shell goes with what it started.
    #[test]
    fn a_hidden_shell_of_a_live_harness_leaves_no_orphan() {
        let found = [started(10, 1, 100, "harness", "/opt/harness"), started(21, 20, 101, "make", "/usr/bin/make")];
        let orphans = |all: &[Started], gone: i32| -> Vec<i32> { crash_orphans(all, 1, &[], 100, 200, |pid| pid != gone).iter().map(|process| process.pid).collect() };
        assert_eq!(orphans(&found, 0), [21], "without its shell, it has no parent of the thread's");

        let shell = started(20, 10, 101, "zsh -c make", "/bin/zsh");
        let all = with_bridges(found.to_vec(), 1, |pid| (pid == 20).then(|| (shell.clone(), false)));
        assert_eq!(all.len(), 3);
        assert!(orphans(&all, 0).is_empty());
        assert_eq!(orphans(&all, 10), [20, 21], "its harness has ended");
    }

    /// What a server starts through each launcher is the server; the same
    /// command as the turn's own is ended with all it started.
    #[test]
    fn more_launchers_are_followed_only_for_a_server() {
        for (launcher, server) in [
            ("node /x/node_modules/.bin/tsx server.ts", "node --import file:///x/tsx/dist/loader.mjs server.ts"),
            ("go run ./cmd/server", "/tmp/go-build1/b001/exe/server"),
            ("op run --env-file=.env -- notes-mcp --stdio", "notes-mcp --stdio"),
            ("python3 -m pipx run tracker-mcp", "/cache/bin/python /cache/bin/tracker-mcp"),
            ("node /x/.yarn/releases/yarn-4.5.0.cjs dlx docs-mcp", "node /tmp/dlx/docs-mcp"),
            ("node --no-warnings /x/npx-cli.js docs-mcp", "node /cache/docs-mcp"),
            ("python3 -u -m pipx run tracker-mcp", "/cache/bin/python /cache/bin/tracker-mcp"),
            ("bun run start", "node server.js"),
            ("/opt/pill-node mcp-escaped notes-mcp --stdio", "notes-mcp --stdio"),
        ] {
            for under in [10, 11] {
                for of_server in [true, false] {
                    let mut all = cold_with(under, Started { tool_server: of_server, ..started(20, 0, 101, launcher, "/usr/bin/x") });
                    all.push(Started { tool_server: of_server, ..started(21, 20, 101, server, "/usr/bin/y") });
                    all.push(Started { tool_server: of_server, ..started(22, 21, 101, "make", "/usr/bin/make") });
                    let left: Vec<i32> = left_by_turn(&all, 1, 100, None, &[]).iter().map(|process| process.pid).collect();
                    assert_eq!(left, if of_server { vec![22] } else { vec![20, 21, 22] }, "{launcher} under {under}");
                }
            }
        }
    }

    /// The program an npm package is built around is told from others its
    /// script starts.
    #[test]
    fn an_npm_packages_own_program_is_the_server() {
        let marked = |pid, parent, command: &str, exe: &str| Started { tool_server: true, ..started(pid, parent, 101, command, exe) };
        let script = "node /x/node_modules/.bin/docs-mcp --stdio";
        let native = "/x/node_modules/@acme/docs-mcp-linux-x64/bin/docs-mcp";
        for (script, command, exe, kept) in [
            (script, "docs-mcp --stdio", native, true),
            (script, "docs-mcp.exe --stdio", "C:\\x\\node_modules\\@acme\\docs-mcp-win32-x64\\docs-mcp.exe", true),
            ("node /usr/bin/docs-mcp", "docs-mcp", native, true),
            (script, "rg --json needle", "/x/node_modules/@vscode/ripgrep/bin/rg", false),
            (script, "docs-mcp", native, false),
            // With no arguments, only the one named for the script or its package.
            ("node /x/node_modules/@acme/docs-mcp/dist/cli.js", "docs-mcp", native, true),
            ("node /x/node_modules/docs-mcp/dist/cli.js", "docs-mcp", native, true),
            ("node C:\\x\\node_modules\\docs-mcp\\cli.js", "docs-mcp.exe", "C:\\x\\node_modules\\docs-mcp-win32-x64\\docs-mcp.exe", true),
            ("node /x/node_modules/.bin/docs-mcp", "server", "/x/node_modules/@acme/docs-mcp-linux-x64/bin/server", true),
            ("node /x/node_modules/.bin/docs-mcp", "server", "/x/node_modules/@acme/docs-mcp-watcher/bin/server", false),
            ("node /usr/bin/docs-mcp", "watcher", "/x/node_modules/@acme/watcher/bin/watcher", false),
            ("node /x/node_modules/@acme/docs-mcp/dist/cli.js", "watcher", "/x/node_modules/@acme/watcher/bin/watcher", false),
            ("node /x/node_modules/.bin/docs-mcp", "acme", "/x/node_modules/@acme/docs-mcp/bin/acme", false),
            // Its build for one system, kept in the package itself.
            ("node /x/node_modules/.bin/docs-mcp", "docs-mcp-linux-x64", "/x/node_modules/docs-mcp/bin/docs-mcp-linux-x64", true),
            ("node /x/node_modules/docs-mcp/bin/docs-mcp.js", "docs-mcp-darwin-arm64", "/x/node_modules/docs-mcp/bin/docs-mcp-darwin-arm64", true),
            ("node C:\\x\\node_modules\\docs-mcp\\bin\\docs-mcp.js", "docs-mcp-win32-x64.exe", "C:\\x\\node_modules\\docs-mcp\\bin\\docs-mcp-win32-x64.exe", true),
            ("node /x/node_modules/@acme/docs-mcp/dist/cli.js", "docs-mcp-linux-x64", "/x/node_modules/@acme/docs-mcp/bin/docs-mcp-linux-x64", true),
            ("node /x/node_modules/.bin/docs-mcp", "server", "/x/node_modules/@acme/docs-mcp-macos-arm64/bin/server", true),
            ("node /x/node_modules/.bin/docs-mcp", "rg-linux-x64", "/x/node_modules/docs-mcp/vendor/rg-linux-x64", false),
            ("node /x/node_modules/.bin/docs-mcp", "docs-mcp-watcher", "/x/node_modules/docs-mcp/bin/docs-mcp-watcher", false),
            // Other ways to name that system: `win`, a target triple, underscores.
            ("node C:\\x\\node_modules\\docs-mcp\\bin\\docs-mcp.js", "docs-mcp-win.exe", "C:\\x\\node_modules\\docs-mcp\\bin\\docs-mcp-win.exe", true),
            ("node C:\\x\\node_modules\\docs-mcp\\bin\\docs-mcp.js", "docs-mcp-win-x64.exe", "C:\\x\\node_modules\\docs-mcp\\bin\\docs-mcp-win-x64.exe", true),
            ("node C:\\x\\node_modules\\docs-mcp\\bin\\docs-mcp.js", "docs-mcp-x86_64-pc-windows-msvc.exe", "C:\\x\\node_modules\\docs-mcp\\bin\\docs-mcp-x86_64-pc-windows-msvc.exe", true),
            ("node /x/node_modules/.bin/docs-mcp", "docs-mcp-x86_64-unknown-linux-musl", "/x/node_modules/docs-mcp/bin/docs-mcp-x86_64-unknown-linux-musl", true),
            ("node /x/node_modules/.bin/docs-mcp", "docs-mcp-aarch64-apple-darwin", "/x/node_modules/docs-mcp/bin/docs-mcp-aarch64-apple-darwin", true),
            ("node /x/node_modules/.bin/docs-mcp", "docs-mcp_linux_amd64", "/x/node_modules/docs-mcp/bin/docs-mcp_linux_amd64", true),
            ("node /x/node_modules/@acme/docs-mcp/dist/cli.js", "docs-mcp_linux_amd64", "/x/node_modules/@acme/docs-mcp/bin/docs-mcp_linux_amd64", true),
            ("node /x/node_modules/@acme/docs-mcp/dist/cli.js", "server", "/x/node_modules/@acme/docs-mcp-x86_64-unknown-linux-musl/bin/server", true),
            ("node /x/node_modules/@acme/docs-mcp/dist/cli.js", "server.exe", "C:\\x\\node_modules\\@acme\\docs-mcp-win-x64\\server.exe", true),
            // Another program of the package, or of another, whatever it is built for.
            ("node /x/node_modules/.bin/docs-mcp", "docs-mcp-watcher-linux-x64", "/x/node_modules/docs-mcp/bin/docs-mcp-watcher-linux-x64", false),
            ("node /x/node_modules/.bin/docs-mcp", "docs-mcp-watcher-x86_64-unknown-linux-musl", "/x/node_modules/docs-mcp/bin/docs-mcp-watcher-x86_64-unknown-linux-musl", false),
            ("node /x/node_modules/.bin/docs-mcp", "docs-mcp_watcher_amd64", "/x/node_modules/docs-mcp/bin/docs-mcp_watcher_amd64", false),
            ("node /x/node_modules/.bin/docs-mcp", "docs-mcp-x64-watcher", "/x/node_modules/docs-mcp/bin/docs-mcp-x64-watcher", false),
            ("node /x/node_modules/.bin/docs-mcp", "docs-mcp-winner", "/x/node_modules/docs-mcp/bin/docs-mcp-winner", false),
            ("node /x/node_modules/.bin/docs-mcp", "rg_linux_amd64", "/x/node_modules/docs-mcp/bin/rg_linux_amd64", false),
            ("node /x/node_modules/.bin/docs-mcp", "rg-x86_64-unknown-linux-musl", "/x/node_modules/docs-mcp/bin/rg-x86_64-unknown-linux-musl", false),
            ("node /x/node_modules/.bin/docs-mcp", "rg-win.exe", "C:\\x\\node_modules\\docs-mcp\\bin\\rg-win.exe", false),
            ("node /x/node_modules/@acme/docs-mcp/dist/cli.js", "server", "/x/node_modules/@acme/watcher-x86_64-unknown-linux-musl/bin/server", false),
            // Replaced since it started.
            ("node /x/node_modules/.bin/docs-mcp", "docs-mcp", "/x/node_modules/docs-mcp/bin/docs-mcp (deleted)", true),
            ("node /x/node_modules/.bin/docs-mcp", "docs-mcp-linux-x64", "/x/node_modules/docs-mcp/bin/docs-mcp-linux-x64 (deleted)", true),
            ("node /x/node_modules/.bin/docs-mcp", "rg", "/x/node_modules/docs-mcp/vendor/rg (deleted)", false),
            // Past the interpreter's own options.
            ("node --no-warnings --max-old-space-size=512 /x/docs-mcp --stdio", "docs-mcp --stdio", native, true),
            ("bun run /x/docs-mcp --stdio", "docs-mcp --stdio", native, true),
            ("node --require /x/hook.js /x/docs-mcp --stdio", "docs-mcp --stdio", native, false),
            (script, "docs-mcp --stdio", "/usr/bin/docs-mcp", false),
            ("node -e --stdio", "docs-mcp --stdio", native, false),
            ("server /x/node_modules/.bin/docs-mcp --stdio", "docs-mcp --stdio", native, false),
        ] {
            let mut all = cold_with(10, marked(20, 0, script, "/usr/bin/node"));
            all.extend([marked(21, 20, command, exe), marked(22, 21, "git status", "/usr/bin/git")]);
            assert!(spares(&all, &[], 20), "{script}");
            assert_eq!(spares(&all, &[], 21), kept, "{command} ({exe}) under {script}");
            assert!(!spares(&all, &[], 22), "what the program itself starts");

            // The same as a command of the turn's.
            for process in &mut all {
                process.tool_server = false;
            }
            assert_eq!(left_by_turn(&all, 1, 100, None, &[]).len(), 3, "{script}");
        }
    }

    #[test]
    fn a_launcher_is_told_by_its_name() {
        let is = |words: &[&str]| is_launcher(&Started { words: words.iter().map(|word| (*word).to_owned()).collect(), ..started(1, 0, 0, "x", "/x") });
        for launcher in [
            &["npx", "-y", "x"][..],
            &["node", "/usr/bin/npx", "x"],
            &["/usr/bin/node", "/usr/lib/node_modules/npm/bin/npx-cli.js", "x"],
            &["npm exec @acme/server"],
            &["C:\\Program Files\\nodejs\\npx.cmd", "x"],
            &["uvx", "x"],
            &["/root/.local/bin/uv", "tool", "uvx", "x"],
            &["python3", "/usr/bin/pipx", "run", "x"],
            &["bun", "x", "server"],
            &["/bin/sh", "/srv/start.sh"],
            &["tsx", "server.ts"],
            &["node", "/x/node_modules/.bin/tsx", "server.ts"],
            &["node", "/x/node_modules/tsx/dist/cli.mjs", "server.ts"],
            &["node", "C:\\x\\node_modules\\tsx\\dist\\cli.mjs", "server.ts"],
            &["/usr/local/go/bin/go", "run", "./cmd/server"],
            &["op", "run", "--", "server"],
            &["/opt/homebrew/bin/op", "--account", "acme", "run", "--env-file=.env", "--", "server"],
            &["python3", "-m", "pipx", "run", "server"],
            &["node", "/x/.yarn/releases/yarn-4.5.0.cjs", "dlx", "server"],
            &["node", ".yarn/releases/yarn-1.22.19.js", "server"],
            &["node", ".yarn/releases/yarn-berry.cjs", "server"],
            &["node", "--no-warnings", "/x/npx-cli.js", "server"],
            &["node", "--enable-source-maps", "--max-old-space-size=512", "/x/node_modules/tsx/dist/cli.mjs", "server.ts"],
            &["python3", "-u", "-m", "pipx", "run", "server"],
            &["python3", "-Iu", "-B", "/usr/bin/pipx", "run", "server"],
            &["bun", "--bun", "x", "server"],
            &["bun", "run", "start"],
            &["bun", "--silent", "run", "--bun", "start:mcp", "--stdio"],
            &["bun", "run", "/x/npx-cli.js", "server"],
        ] {
            assert!(is(launcher), "{launcher:?}");
        }
        for not in [
            &["node", "server.js"][..],
            &["python3", "-m", "server"],
            &["bun", "server.ts"],
            &["/opt/node", "tools"],
            &["server", "npx"],
            &[],
            &["node", "--import", "tsx", "server.ts"],
            &["node", "/x/dist/cli.mjs"],
            &["go", "build", "./..."],
            &["go"],
            &["op", "read", "op://vault/item"],
            &["op", "item", "list", "--", "run"],
            &["op", "run"],
            &["python3", "-m", "server", "pipx"],
            &["python3", "server.py", "-m", "pipx"],
            &["node", "yarn-plugin.js"],
            &["node", "yarn-3d.server.js"],
            &["node", "yarn-4.x.js"],
            // An option that is not known to stand alone, or gives the code.
            &["node", "--require", "npx", "server.js"],
            &["node", "-e", "npx"],
            &["node", "--eval=1", "npx"],
            &["node", "--no-warnings", "server.js", "npx"],
            &["node", "--no-warnings"],
            &["node", "run", "start"],
            &["python3", "-c", "pipx"],
            &["python3", "-W", "ignore", "-m", "pipx"],
            &["python3", "-u", "-m", "server"],
            &["python3", "-u"],
            // A file `bun` runs itself.
            &["bun", "run", "server.ts"],
            &["bun", "run", "./server"],
            &["bun", "run", "--filter", "start"],
            &["bun", "run"],
            &["bun", "start"],
        ] {
            assert!(!is(not), "{not:?}");
        }
    }

    /// As the system says it: a server behind a shell that stays, its mark
    /// read from its environment, beside a command of the turn's.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_running_servers_mark_is_read_from_its_environment() {
        let thread = format!("a-thread-{}", uuid::Uuid::new_v4());
        let script = format!("{TOOL_SERVER}=1 sh -c 'sleep 120; :' & sleep 121; :");
        let mut harness = std::process::Command::new("sh").args(["-c", &script]).env(THREAD, &thread).env_remove(TOOL_SERVER).spawn().unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        let mut found = Vec::new();
        // The harness, the launcher, the server and the command, each past
        // its `exec`.
        let ready = |found: &[Started]| ["sleep 120", "sleep 121"].iter().all(|command| found.iter().any(|process| process.command == *command));
        while !ready(&found) && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
            found = of_thread(&thread);
        }
        let left: Vec<String> = left_by_turn(&found, std::process::id() as i32, 0, None, &[]).into_iter().map(|process| process.command).collect();
        end(&found.iter().map(|process| process.pid).collect::<Vec<_>>(), Duration::from_secs(2));
        let _ = harness.wait();
        assert_eq!(left, ["sleep 121"], "{found:?}");
    }

    /// As the system says it: shells started with no environment stand for
    /// Apple's, whose environment macOS hides. The one before a server is
    /// spared with it, the one before a command of the turn's is ended. One
    /// that shows another thread's mark is no part of this thread.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_running_server_behind_a_hidden_shell_is_spared() {
        let thread = format!("a-thread-{}", uuid::Uuid::new_v4());
        let behind = |mark: &str, sleep: u32| format!("env -i /bin/sh -c '{THREAD}={thread} {mark} /bin/sleep {sleep}; :'");
        let another = behind("", 124).replacen("env -i", &format!("env -i {THREAD}=another-{thread}"), 1);
        let script = format!("{} & {} & {another} & wait", behind(&format!("{TOOL_SERVER}=1"), 122), behind("", 123));
        let mut harness = std::process::Command::new("sh").args(["-c", &script]).env(THREAD, &thread).env_remove(TOOL_SERVER).spawn().unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        let mut found = Vec::new();
        let sleeps = ["/bin/sleep 122", "/bin/sleep 123", "/bin/sleep 124"];
        while !sleeps.iter().all(|sleep| found.iter().any(|process: &Started| process.command == *sleep)) && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
            found = of_thread(&thread);
        }
        let mut left: Vec<String> = left_by_turn(&found, std::process::id() as i32, 0, None, &[]).into_iter().map(|process| process.command).collect();
        left.sort_unstable();
        end(&found.iter().map(|process| process.pid).collect::<Vec<_>>(), Duration::from_secs(2));
        let _ = harness.wait();
        assert_eq!(found.len(), 6, "the harness, both hidden shells and the sleeps: {found:?}");
        assert_eq!(left, [format!("/bin/sh -c {THREAD}={thread}  /bin/sleep 123; :"), sleeps[1].to_owned(), sleeps[2].to_owned()], "{found:?}");
    }

    /// A worker is told by its subcommand and the node it says it works for.
    #[test]
    fn a_coalition_worker_is_told_by_its_command_line() {
        let is = |line: &str| is_worker_of(&line.split(' ').map(Into::into).collect::<Vec<_>>(), 54);
        assert!(is("/opt/pill-node coalition-worker --socket /d/w0.sock --token-file /d/w0.token --parent-pid 54 --nofile 10240"));
        assert!(!is("/opt/pill-node coalition-worker --socket /d/w0.sock --token-file /d/w0.token --parent-pid 541"), "another node's");
        assert!(!is("/opt/pill-node coalition-worker --socket /d/w0.sock --token-file /d/w0.token"), "no node named");
        assert!(!is("/bin/echo pill-node coalition-worker --parent-pid 54"), "only words of a command");
        assert!(!is("/opt/pill-node tools") && !is_worker_of(&[], 54));
    }

    /// HC-R2 C4: a harness killed mid-turn leaves a command it started
    /// running, its parent gone: reaped by the thread's mark, while a
    /// process the node itself runs for the thread (its live child) and
    /// another thread's are left alone.
    #[test]
    fn what_a_killed_harness_left_running_is_reaped() {
        let thread = format!("a-thread-{}", uuid::Uuid::new_v4());
        // The harness: starts a long command in the background and dies.
        // The command keeps none of its output open, so the harness's end
        // is read at once.
        let mut harness = std::process::Command::new("sh").arg("-c").arg("sleep 120 >/dev/null 2>&1 & echo $!").env(THREAD, &thread).stdout(std::process::Stdio::piped()).spawn().unwrap();
        let mut said = String::new();
        std::io::Read::read_to_string(harness.stdout.as_mut().unwrap(), &mut said).unwrap();
        let _ = harness.wait();
        let left: i32 = said.trim().parse().unwrap();
        let mut kept = std::process::Command::new("sleep").arg("120").env(THREAD, &thread).spawn().unwrap();
        let mut other = std::process::Command::new("sleep").arg("120").env(THREAD, "another-thread").spawn().unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        let mut found = Vec::new();
        while found.len() < 2 && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
            found = of_thread(&thread);
        }
        assert!(found.iter().any(|process| process.pid == left), "what the harness left carries the thread's mark: {found:?}");
        let chain = lineage();
        // As the node reads it, with a second's margin on start times.
        let now_s = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() + 1;
        let orphans: Vec<i32> = crash_orphans(&found, chain[0], &chain[1..], 0, now_s, alive).iter().map(|process| process.pid).collect();
        assert_eq!(orphans, [left], "found {found:?} under {chain:?}");
        let reaped = reap_crash_orphans(&thread, 0, now_s, Duration::from_secs(2));
        assert_eq!(reaped, [left], "only what the dead harness left running");
        assert!(!alive(left));
        assert!(alive(kept.id() as i32), "the node's own live child of the thread is left alone");
        assert!(alive(other.id() as i32), "another thread's is left alone");
        // Nothing started after the crash is reaped either.
        assert!(reap_crash_orphans(&thread, 0, 0, Duration::from_millis(100)).is_empty());
        assert!(reap_crash_orphans(&thread, now_s + 5, now_s + 10, Duration::from_millis(100)).is_empty(), "nothing begun before the turn");
        let _ = kept.kill();
        let _ = other.kill();
        let _ = kept.wait();
        let _ = other.wait();
    }

    #[test]
    fn a_threads_processes_are_found_by_its_mark_and_ended() {
        let thread = format!("a-thread-{}", uuid::Uuid::new_v4());
        let mut marked = std::process::Command::new("sleep").arg("120").env(THREAD, &thread).spawn().unwrap();
        let mut other = std::process::Command::new("sleep").arg("120").env(THREAD, "another-thread").spawn().unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        let mut found = Vec::new();
        while found.is_empty() && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
            found = of_thread(&thread);
        }
        assert_eq!(found.iter().map(|process| process.pid).collect::<Vec<_>>(), [marked.id() as i32]);
        assert_eq!(found[0].parent, Some(std::process::id() as i32));
        assert!(found[0].command.contains("sleep") && found[0].started_s > 0, "{found:?}");

        assert_eq!(end(&[marked.id() as i32], Duration::from_secs(2)), [marked.id() as i32]);
        // It has ended and its parent has not yet taken note of it. It
        // counts as gone, and is not said to be ended a second time.
        if cfg!(target_os = "linux") {
            assert!(!alive(marked.id() as i32));
            assert!(end(&[marked.id() as i32], Duration::from_millis(100)).is_empty());
        }
        // Reaped, so it is gone from the system's list as well.
        let _ = marked.wait();
        assert!(of_thread(&thread).is_empty());
        assert!(alive(other.id() as i32), "a process of another thread was left alone");
        let _ = other.kill();
        let _ = other.wait();
    }

    /// A folder of a test's own, removed after.
    struct Scratch(std::path::PathBuf);

    impl Scratch {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!("pill-node-process-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// The pids among `pids` that show `mark` yet: a process shows no
    /// environment until its program has taken over.
    fn shown(mark: &str, pids: &[i32]) -> bool {
        use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
        let wanted = format!("{MARK}={mark}");
        let mut system = System::new();
        system.refresh_processes_specifics(ProcessesToUpdate::All, ProcessRefreshKind::new().with_environ(UpdateKind::Always));
        pids.iter().all(|pid| system.process(sysinfo::Pid::from_u32(*pid as u32)).is_some_and(|process| process.environ().iter().any(|var| var.to_string_lossy() == wanted)))
    }

    fn wait_shown(mark: &str, pids: &[i32]) {
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while !shown(mark, pids) {
            assert!(std::time::Instant::now() < deadline, "{pids:?} never showed the mark");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    #[cfg(unix)]
    fn read_pid(path: &Path) -> i32 {
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(pid) = std::fs::read_to_string(path).ok().and_then(|said| said.trim().parse().ok()) {
                return pid;
            }
            assert!(std::time::Instant::now() < deadline, "no pid in {}", path.display());
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// A server a thread started and left running on its own (both marks,
    /// in a group of its own, no agent's) outlives the node's restart; what
    /// no thread started is stopped as ever, and with no ledger at all the
    /// thread's server is spared just the same.
    #[cfg(unix)]
    #[test]
    fn a_threads_detached_server_survives_and_unthreaded_processes_do_not() {
        use std::os::unix::process::CommandExt;
        let mark = format!("a-mark-detached-{}", uuid::Uuid::new_v4());
        let thread = format!("thr-detached-{}", uuid::Uuid::new_v4());
        let engine = Scratch::new();
        let mut server = std::process::Command::new("sleep").arg("120").env(MARK, &mark).env(THREAD, &thread).process_group(0).spawn().unwrap();
        let mut worker = std::process::Command::new("sleep").arg("120").env(MARK, &mark).env_remove(THREAD).spawn().unwrap();
        let (server_pid, worker_pid) = (server.id() as i32, worker.id() as i32);
        wait_shown(&mark, &[server_pid, worker_pid]);
        for ledger in [Some(engine.path()), None] {
            let found: Vec<i32> = find_orphans(&mark, ledger, None).iter().map(|orphan| orphan.pid).collect();
            assert_eq!(found, [worker_pid], "only what no thread started");
        }
        let stopped: Vec<i32> = stop_orphans(&mark, Some(engine.path()), None).iter().map(|orphan| orphan.pid).collect();
        assert_eq!(stopped, [worker_pid]);
        let _ = worker.wait();
        assert!(alive(server_pid), "the thread's detached server was stopped");
        // A second restart spares it again.
        assert!(stop_orphans(&mark, Some(engine.path()), None).is_empty());
        assert!(alive(server_pid));
        // Ending the thread ends it: its mark is what that goes by.
        assert_eq!(of_thread(&thread).iter().map(|process| process.pid).collect::<Vec<_>>(), [server_pid]);
        assert_eq!(end(&[server_pid], Duration::from_secs(2)), [server_pid]);
        let _ = server.wait();
    }

    /// A harness agent its engine recorded (in this very process's ledger,
    /// as an `execve` in place leaves it), what it started under it, and
    /// what was left in its process group are all stopped; a stale record
    /// whose pid another process has since taken (another start time)
    /// spares that process, and so does its group.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_recorded_agent_and_what_it_started_are_stopped_and_a_stale_record_spares() {
        use std::os::unix::process::CommandExt;
        let mark = format!("a-mark-recorded-{}", uuid::Uuid::new_v4());
        let thread = format!("thr-recorded-{}", uuid::Uuid::new_v4());
        let engine = Scratch::new();
        let pids = Scratch::new();
        let (grouped_file, child_file) = (pids.path().join("grouped"), pids.path().join("child"));
        let attached = zeron_harness::process::registry::attach(engine.path());
        // The agent: leaves one process in its group whose parent is gone,
        // and keeps another running under it.
        let script = format!(
            "(sleep 120 & echo $! > {grouped}); sleep 120 & echo $! > {child}; wait; :",
            grouped = grouped_file.display(),
            child = child_file.display(),
        );
        let mut command = zeron_harness::process::Command::new("sh");
        command.arg("-c").arg(&script).env(MARK, &mark).env(THREAD, &thread).process_group(0).kill_on_drop(false);
        let agent = zeron_harness::process::registry::spawn(&mut command).unwrap();
        let agent_pid = agent.id().unwrap() as i32;
        let (grouped, child) = (read_pid(&grouped_file), read_pid(&child_file));
        // A server the thread left running on its own, with a stale record
        // naming its pid as an agent that started at another time.
        let mut server = std::process::Command::new("sleep").arg("120").env(MARK, &mark).env(THREAD, &thread).process_group(0).spawn().unwrap();
        let server_pid = server.id() as i32;
        wait_shown(&mark, &[agent_pid, grouped, child, server_pid]);
        let stale = engine.path().join(zeron_harness::process::registry::LEDGER_DIR).join("2147483647-1.json");
        let exe = std::fs::read_link(format!("/proc/{server_pid}/exe")).unwrap();
        std::fs::write(
            &stale,
            serde_json::json!({
                "engine": {"pid": i32::MAX, "start": 1},
                "agents": [{"pid": server_pid, "start": 1, "exe": exe, "program": "sleep", "pgid": server_pid, "claude_config": engine.path()}],
            })
            .to_string(),
        )
        .unwrap();
        let recorded = zeron_harness::process::registry::recorded_orphans(engine.path());
        // (The ledger is the whole process's: other tests' agents may be in it.)
        assert!(recorded.pids.contains(&agent_pid) && !recorded.pids.contains(&server_pid), "{recorded:?}");
        assert!(recorded.pgids.contains(&agent_pid) && !recorded.pgids.contains(&server_pid), "{recorded:?}");

        let mut expected = vec![agent_pid, grouped, child];
        expected.sort_unstable();
        let found: Vec<i32> = find_orphans(&mark, Some(engine.path()), None).iter().map(|orphan| orphan.pid).collect();
        assert_eq!(found, expected, "the agent, its child, and what was left in its group");
        let stopped: Vec<i32> = stop_orphans(&mark, Some(engine.path()), None).iter().map(|orphan| orphan.pid).collect();
        assert_eq!(stopped, expected);
        for pid in &expected {
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            while alive(*pid) {
                assert!(std::time::Instant::now() < deadline, "{pid} outlived the sweep");
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        assert!(alive(server_pid), "a stale record stopped another process");
        drop(attached);
        drop(agent);
        let _ = server.kill();
        let _ = server.wait();
    }

    /// A Claude login refresh in flight in a recorded agent's config dir
    /// holds every signal, SIGTERM included, even for what is left in the
    /// agent's group once the agent itself is gone; once it settles, what
    /// was held is stopped at once.
    #[cfg(unix)]
    #[test]
    fn a_login_refresh_in_flight_holds_the_stop_of_a_recorded_group_until_it_settles() {
        use std::os::unix::process::CommandExt;
        let mark = format!("a-mark-refresh-{}", uuid::Uuid::new_v4());
        let thread = format!("thr-refresh-{}", uuid::Uuid::new_v4());
        let engine = Scratch::new();
        let config = Scratch::new();
        // The agent: leads a group of its own, leaves a command in it and
        // exits (reaped here, so its pid, the group's, is free).
        let said = std::process::Command::new("sh")
            .arg("-c")
            .arg("sleep 120 >/dev/null 2>&1 </dev/null & echo $!")
            .env(MARK, &mark)
            .env(THREAD, &thread)
            .process_group(0)
            .output()
            .unwrap();
        let left: i32 = String::from_utf8_lossy(&said.stdout).trim().parse().unwrap();
        // SAFETY: a read-only syscall.
        let group = unsafe { libc::getpgid(left) };
        assert!(group > 1 && group != left, "left in the agent's group: {group}");
        wait_shown(&mark, &[left]);
        let ledgers = engine.path().join(zeron_harness::process::registry::LEDGER_DIR);
        std::fs::create_dir_all(&ledgers).unwrap();
        std::fs::write(
            ledgers.join("2147483647-1.json"),
            serde_json::json!({
                "engine": {"pid": i32::MAX, "start": 1},
                "agents": [{"pid": group, "start": 1, "exe": "/bin/sh", "program": "sh", "pgid": group, "claude_config": config.path()}],
            })
            .to_string(),
        )
        .unwrap();
        let lock = config.path().join(".oauth_refresh.lock");
        std::fs::write(&lock, b"").unwrap();
        let recorded = zeron_harness::process::registry::recorded_orphans(engine.path());
        assert!(recorded.pgids.contains(&group) && recorded.login_refreshing(), "{recorded:?}");

        let dir = engine.path().to_path_buf();
        let stop = {
            let mark = mark.clone();
            std::thread::spawn(move || {
                let began = std::time::Instant::now();
                let stopped: Vec<i32> = stop_orphans(&mark, Some(&dir), None).iter().map(|orphan| orphan.pid).collect();
                (stopped, began.elapsed())
            })
        };
        std::thread::sleep(Duration::from_millis(1500));
        assert!(alive(left), "signalled while a login refresh was in flight");
        assert!(!stop.is_finished());
        std::fs::remove_file(&lock).unwrap();
        let (stopped, took) = stop.join().unwrap();
        assert_eq!(stopped, [left]);
        assert!(took < Duration::from_secs(10), "not stopped promptly once the refresh settled: {took:?}");
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while alive(left) {
            assert!(std::time::Instant::now() < deadline, "{left} outlived the stop");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// One of the node's own helpers (its own executable here) is stopped
    /// even when it carries a thread's mark.
    #[test]
    fn a_node_helper_with_a_threads_mark_is_stopped() {
        let mark = format!("a-mark-helper-{}", uuid::Uuid::new_v4());
        let mut helper = std::process::Command::new(std::env::current_exe().expect("this test's own program"))
            .args(["--ignored", "--exact", "process::tests::hold_a_few_threads_open", "--test-threads=1"])
            .env(MARK, &mark)
            .env(THREAD, format!("thr-helper-{}", uuid::Uuid::new_v4()))
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("a process of this test's own");
        let pid = helper.id() as i32;
        wait_shown(&mark, &[pid]);
        let engine = Scratch::new();
        let stopped: Vec<i32> = stop_orphans(&mark, Some(engine.path()), None).iter().map(|orphan| orphan.pid).collect();
        assert_eq!(stopped, [pid]);
        let _ = helper.wait();
        assert!(is_node_helper("pill-node", None, None) && is_node_helper("cua-driver", None, None) && is_node_helper("pill-vm-agent", None, None));
        assert!(is_node_helper("x", Some(Path::new("/opt/pill/bin/pill-node (deleted)")), None));
        assert!(!is_node_helper("sleep", Some(Path::new("/usr/bin/sleep")), Some(Path::new("/opt/pill/bin/pill-node"))));
    }

    /// Ends processes a test left running, however the test ends.
    #[cfg(unix)]
    struct Ends(Vec<i32>);

    #[cfg(unix)]
    impl Drop for Ends {
        fn drop(&mut self) {
            for pid in &self.0 {
                // SAFETY: a signal to a process this test started.
                unsafe { libc::kill(*pid, libc::SIGKILL) };
            }
        }
    }

    /// A `sleep` of its own process group, marked, as a job's.
    #[cfg(unix)]
    fn sleep_of_job(mark: &str, job: &str) -> std::process::Child {
        use std::os::unix::process::CommandExt;
        std::process::Command::new("sleep").arg("120").env(MARK, mark).env_remove(THREAD).env(JOB, job).process_group(0).spawn().unwrap()
    }

    /// Writes a ledger of jobs, each its shell's pid, start time and group.
    #[cfg(unix)]
    fn write_job_ledger(data: &Path, node: (i32, u64), boot_id: Option<&str>, jobs: &[(i32, u64, i32)]) {
        let dir = data.join(crate::jobs::LEDGER_DIR);
        std::fs::create_dir_all(&dir).unwrap();
        let jobs: Vec<serde_json::Value> =
            jobs.iter().map(|(pid, start, pgid)| serde_json::json!({"job": "job_01JD0000000000000000000001", "pid": pid, "start": start, "pgid": pgid})).collect();
        let mut ledger = serde_json::json!({"node": {"pid": node.0, "start": node.1}, "jobs": jobs});
        if let Some(boot_id) = boot_id {
            ledger["boot_id"] = boot_id.into();
        }
        std::fs::write(dir.join(format!("{}-{}.json", node.0, node.1)), ledger.to_string()).unwrap();
    }

    #[cfg(unix)]
    fn pids(orphans: &[Orphan]) -> Vec<i32> {
        orphans.iter().map(|orphan| orphan.pid).collect()
    }

    #[cfg(unix)]
    fn wait_gone(pids: &[i32]) {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while let Some(pid) = pids.iter().find(|pid| alive(**pid)) {
            assert!(std::time::Instant::now() < deadline, "{pid} outlived the stop");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// What a job left running on its own outlives the node's restarts, with
    /// a folder for its ledgers or none; what neither a thread nor a job
    /// started, or carries a job's mark with no job in it, is stopped.
    #[cfg(unix)]
    #[test]
    fn a_jobs_detached_process_survives_restarts_and_a_worker_does_not() {
        let mark = format!("a-mark-job-detached-{}", uuid::Uuid::new_v4());
        let data = Scratch::new();
        let mut detached = sleep_of_job(&mark, "job_detached");
        let mut unnamed = sleep_of_job(&mark, "");
        let mut worker = std::process::Command::new("sleep").arg("120").env(MARK, &mark).env_remove(THREAD).env_remove(JOB).spawn().unwrap();
        let (detached_pid, worker_pid, unnamed_pid) = (detached.id() as i32, worker.id() as i32, unnamed.id() as i32);
        let _ends = Ends(vec![detached_pid, worker_pid, unnamed_pid]);
        wait_shown(&mark, &[detached_pid, worker_pid, unnamed_pid]);
        let mut expected = vec![worker_pid, unnamed_pid];
        expected.sort_unstable();
        for folder in [Some(data.path()), None] {
            assert_eq!(pids(&find_orphans(&mark, None, folder)), expected, "only what no job started");
        }
        assert_eq!(pids(&stop_orphans(&mark, None, Some(data.path()))), expected);
        let _ = (worker.wait(), unnamed.wait());
        for folder in [Some(data.path()), None, Some(data.path())] {
            assert!(stop_orphans(&mark, None, folder).is_empty());
            assert!(alive(detached_pid), "a job's detached process was stopped");
        }
        let _ = detached.kill();
        let _ = detached.wait();
    }

    /// A node run from inside a job (a test run, a throwaway one) carries
    /// that job's mark, and so does all it starts: its workers are no job's
    /// of its own, and are stopped, where what its own jobs left is spared.
    /// Run again in a process of its own that has an outer job's mark.
    #[cfg(unix)]
    #[test]
    fn a_job_the_node_itself_runs_in_is_no_job_of_its_own() {
        const AGAIN: &str = "PILL_TEST_INSIDE_A_JOB";
        const NAME: &str = "process::tests::a_job_the_node_itself_runs_in_is_no_job_of_its_own";
        if std::env::var_os(AGAIN).is_none() {
            let out = std::process::Command::new(std::env::current_exe().unwrap()).args([NAME, "--exact", "--nocapture"]).env(AGAIN, "1").env(JOB, "job_outer").env_remove(THREAD).output().unwrap();
            let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
            assert!(out.status.success() && said.contains("1 passed"), "{said}");
            return;
        }
        let mark = format!("a-mark-inside-a-job-{}", uuid::Uuid::new_v4());
        let mut worker = std::process::Command::new("sleep").arg("120").env(MARK, &mark).spawn().unwrap();
        let mut detached = sleep_of_job(&mark, "job_inner");
        let (worker_pid, detached_pid) = (worker.id() as i32, detached.id() as i32);
        let _ends = Ends(vec![worker_pid, detached_pid]);
        wait_shown(&mark, &[worker_pid, detached_pid]);
        assert_eq!(pids(&find_orphans(&mark, None, None)), [worker_pid]);
        assert_eq!(pids(&stop_orphans(&mark, None, None)), [worker_pid]);
        assert!(alive(detached_pid), "a job's detached process was stopped");
        let _ = worker.wait();
        let _ = detached.kill();
        let _ = detached.wait();
    }

    /// The jobs a crash cut (a dead node's), and those left unfinished before
    /// an `exec` in place (this very process's ledger), are stopped whole:
    /// the shell, what descends from it, and what is left in its group, even
    /// once the shell is gone. What is in neither its group nor its tree is
    /// spared, as is a process that took a recorded pid since, and its group.
    #[cfg(unix)]
    #[test]
    fn the_jobs_a_crash_cut_are_stopped_whole_and_what_they_detached_is_spared() {
        use std::os::unix::process::CommandExt;
        let me = std::process::id() as i32;
        let this_run = (me, crate::jobs::start_time(me).expect("this process's own start time"));
        for node in [(i32::MAX, 1), this_run] {
            let mark = format!("a-mark-job-cut-{}", uuid::Uuid::new_v4());
            let (data, files) = (Scratch::new(), Scratch::new());
            let (grouped_file, child_file) = (files.path().join("grouped"), files.path().join("child"));
            // Leaves one process in its group whose parent is gone, and keeps
            // another running under it.
            let script = format!("(sleep 120 & echo $! > '{}'); sleep 120 & echo $! > '{}'; wait; :", grouped_file.display(), child_file.display());
            let mut shell = std::process::Command::new("sh").arg("-c").arg(&script).env(MARK, &mark).env_remove(THREAD).env(JOB, "job_cut").process_group(0).spawn().unwrap();
            let shell_pid = shell.id() as i32;
            let _shell_ends = Ends(vec![shell_pid]);
            let (grouped, child) = (read_pid(&grouped_file), read_pid(&child_file));
            // A job whose shell is gone (and waited for): one process left in its group.
            let said = std::process::Command::new("sh")
                .args(["-c", "sleep 120 >/dev/null 2>&1 </dev/null & echo $!"])
                .env(MARK, &mark)
                .env_remove(THREAD)
                .env(JOB, "job_shell_gone")
                .process_group(0)
                .output()
                .unwrap();
            let left: i32 = String::from_utf8_lossy(&said.stdout).trim().parse().unwrap();
            let left_group = os::group_of(left as u32).unwrap() as i32;
            assert_ne!(left_group, left);
            let (mut detached, mut reused) = (sleep_of_job(&mark, "job_cut"), sleep_of_job(&mark, "job_other"));
            let (detached_pid, reused_pid) = (detached.id() as i32, reused.id() as i32);
            let _ends = Ends(vec![grouped, child, left, detached_pid, reused_pid]);
            wait_shown(&mark, &[shell_pid, grouped, child, left, detached_pid, reused_pid]);
            let shell_start = crate::jobs::start_time(shell_pid).unwrap();
            write_job_ledger(data.path(), node, None, &[(shell_pid, shell_start, shell_pid), (left_group, 1, left_group), (reused_pid, 1, reused_pid)]);

            let recorded = crate::jobs::recorded_orphans(data.path());
            let mut groups = vec![shell_pid, left_group];
            groups.sort_unstable();
            assert_eq!((recorded.pids, recorded.pgids), (vec![shell_pid], groups));
            let mut expected = vec![shell_pid, grouped, child, left];
            expected.sort_unstable();
            assert_eq!(pids(&find_orphans(&mark, None, Some(data.path()))), expected);
            assert!(find_orphans(&mark, None, None).is_empty(), "without the ledger, a job's processes are told from nothing");
            assert_eq!(pids(&stop_orphans(&mark, None, Some(data.path()))), expected);
            let _ = shell.wait();
            wait_gone(&expected);
            assert!(alive(detached_pid), "what a job detached was stopped");
            assert!(alive(reused_pid), "a stale record stopped another process");
            for child in [&mut detached, &mut reused] {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }

    /// Of what is in a session a cut job ran in, only what carries that very
    /// job's mark is that job's, its shell long gone or not: never another
    /// job's or a thread's there, nor what is in another session.
    #[cfg(unix)]
    #[test]
    fn only_the_cut_jobs_own_processes_in_its_session_are_stopped() {
        use std::os::unix::process::CommandExt;
        let mark = format!("a-mark-job-session-{}", uuid::Uuid::new_v4());
        let data = Scratch::new();
        // Each a session of its own, told by its leader's pid.
        let in_a_session = |job: &str| {
            let mut command = std::process::Command::new("sleep");
            command.arg("120").env(MARK, &mark).env_remove(THREAD).env(JOB, job);
            // SAFETY: `setsid` is async-signal-safe, and touches no memory.
            unsafe { command.pre_exec(|| if libc::setsid() < 0 { Err(std::io::Error::last_os_error()) } else { Ok(()) }) };
            command.spawn().unwrap()
        };
        let mut children = [in_a_session("job_cut"), in_a_session("job_cut"), in_a_session("job_other")];
        let [cut, elsewhere, other] = [0, 1, 2].map(|at| children[at].id() as i32);
        let _ends = Ends(vec![cut, elsewhere, other]);
        wait_shown(&mark, &[cut, elsewhere, other]);
        assert_eq!(sid_of(cut as u32), Some(cut));
        let write = |jobs: &[(&str, i32)]| {
            let dir = data.path().join(crate::jobs::LEDGER_DIR);
            std::fs::create_dir_all(&dir).unwrap();
            // Shells long gone, whose groups are too.
            let jobs: Vec<serde_json::Value> = jobs.iter().map(|(job, sid)| serde_json::json!({"job": job, "pid": i32::MAX, "start": 1, "pgid": i32::MAX, "sid": sid})).collect();
            std::fs::write(dir.join("2147483647-1.json"), serde_json::json!({"node": {"pid": i32::MAX, "start": 1}, "jobs": jobs}).to_string()).unwrap();
        };
        let job = "job_01JD0000000000000000000001";
        write(&[(job, cut), (job, other), (job, 0)]);
        assert_eq!(crate::jobs::recorded_orphans(data.path()).sessions, { let mut both = [(job.to_owned(), cut), (job.to_owned(), other)]; both.sort(); both });
        assert!(find_orphans(&mark, None, Some(data.path())).is_empty(), "another job's there is not that job's");
        let recorded = crate::jobs::RecordedJobs { sessions: vec![("job_cut".into(), cut), ("job_cut".into(), other)], ..Default::default() };
        assert_eq!(pids(&select_orphans(&mark, &Default::default(), &recorded, &[])), [cut]);
        // By this test's own mark: the run itself may be in a node's job,
        // and carry that node's.
        let look = Look::now();
        assert_eq!(look.in_jobs_session_with_mark("job_cut", cut, Some(&mark)), [cut]);
        assert_eq!(look.in_jobs_session_with_mark("job_cut", other, Some(&mark)), Vec::<i32>::new());
        assert!(look.in_jobs_session_with_mark("job_cut", cut, Some("other-mark")).is_empty(), "another node's job is not this one's");
        for child in &mut children {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    /// A ledger from an earlier boot names no process of this one, whatever
    /// its pids and start times match.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_job_ledger_from_an_earlier_boot_names_nothing() {
        let mark = format!("a-mark-job-boot-{}", uuid::Uuid::new_v4());
        let data = Scratch::new();
        let mut other = sleep_of_job(&mark, "job_other");
        let pid = other.id() as i32;
        let _ends = Ends(vec![pid]);
        wait_shown(&mark, &[pid]);
        let start = crate::jobs::start_time(pid).unwrap();
        write_job_ledger(data.path(), (i32::MAX, 1), Some("an-earlier-boot"), &[(pid, start, pid)]);
        assert_eq!(crate::jobs::recorded_orphans(data.path()), crate::jobs::RecordedJobs::default());
        assert!(stop_orphans(&mark, None, Some(data.path())).is_empty());
        assert!(alive(pid));
        // The same one from this boot does.
        write_job_ledger(data.path(), (i32::MAX, 1), None, &[(pid, start, pid)]);
        assert_eq!(pids(&stop_orphans(&mark, None, Some(data.path()))), [pid]);
        let _ = other.wait();
    }

    /// One of the node's own helpers is stopped even when it carries a job's
    /// mark.
    #[test]
    fn a_node_helper_with_a_jobs_mark_is_stopped() {
        let mark = format!("a-mark-job-helper-{}", uuid::Uuid::new_v4());
        let mut helper = std::process::Command::new(std::env::current_exe().expect("this test's own program"))
            .args(["--ignored", "--exact", "process::tests::hold_a_few_threads_open", "--test-threads=1"])
            .env(MARK, &mark)
            .env_remove(THREAD)
            .env(JOB, "job_helper")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("a process of this test's own");
        let pid = helper.id() as i32;
        wait_shown(&mark, &[pid]);
        let stopped: Vec<i32> = stop_orphans(&mark, None, None).iter().map(|orphan| orphan.pid).collect();
        let _ = helper.kill();
        let _ = helper.wait();
        assert_eq!(stopped, [pid]);
    }

    /// What the process started by the test below does: it holds a few
    /// threads open until it is stopped. It tests nothing by itself.
    #[test]
    #[ignore = "run by the test below, as a process of its own"]
    fn hold_a_few_threads_open() {
        if std::env::var_os(MARK).is_none() {
            return;
        }
        for _ in 0..4 {
            std::thread::spawn(|| std::thread::sleep(Duration::from_secs(120)));
        }
        std::thread::sleep(Duration::from_secs(120));
    }

    #[test]
    fn a_process_with_many_threads_is_found_once() {
        let mark = format!("a-mark-for-this-test-{}", std::process::id());
        let mut child = std::process::Command::new(std::env::current_exe().expect("this test's own program"))
            .args(["--ignored", "--exact", "process::tests::hold_a_few_threads_open", "--test-threads=1"])
            .env(MARK, &mark)
            .env_remove(THREAD)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("a process of this test's own");
        // A process shows no environment until its program has taken over,
        // and its threads a moment after that.
        let tasks = format!("/proc/{}/task", child.id());
        let threads = || std::fs::read_dir(&tasks).map(|dir| dir.count()).unwrap_or(0);
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while std::time::Instant::now() < deadline {
            let ready = if std::path::Path::new("/proc/self/task").exists() { threads() >= 5 } else { !find_orphans(&mark, None, None).is_empty() };
            if ready {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let had = threads();
        let found: Vec<i32> = find_orphans(&mark, None, None).iter().map(|orphan| orphan.pid).collect();
        let _ = child.kill();
        let _ = child.wait();
        assert_eq!(found, [child.id() as i32], "one entry for the process and none for its {had} threads");
    }
}
