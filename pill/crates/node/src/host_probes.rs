//! The short commands the node runs to ask a harness something on this
//! machine: its version, whether it is signed in, the list of its sessions,
//! one session's export. None of them outlives what asked it.
//!
//! Each runs in a process tree of its own ([`crate::process::spawn_tree`]:
//! a process group on Unix, a Job Object that closes with the node on
//! Windows), so what a launcher started ends with it: when it ends, when it
//! is late, and when the node stops. A node that stops calls
//! [`Probes::stop_all`]: no probe starts from then on, and each one running
//! is asked to end, then killed. Left alone, such a command becomes an
//! orphan with no one to read it; one that keeps asking macOS for a
//! permission then holds up every other program's asks.
//!
//! A node that was killed stops nothing: its probes carry its mark
//! ([`crate::process::MARK`]) and neither a thread's nor a job's, so the next
//! start on the same folder ends them ([`crate::process::stop_orphans`]).
//!
//! [`SKIP_VAR`] turns the looks the node takes on its own off, for a node
//! started to be tested beside the person's own.

use std::path::Path;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use crate::process::{ExitStatus, LaunchSpec, ProcessTree, StdioSpec};

/// On (`1`, `true`, `yes` or `on`): the node does not look on its own for
/// the harnesses on this machine, nor list, count or follow the sessions
/// they keep through their commands. What a person asks for (a sign-in, a
/// turn, an install) still runs. Unset: every look is taken. Inherited from
/// the app by its hub, and by the hub's own node.
pub const SKIP_VAR: &str = "PILL_SKIP_HOST_PROBES";

/// How long a probe asked to end has before it is killed with all it
/// started.
pub const STOP_GRACE: Duration = Duration::from_secs(2);

/// How often a probe is looked at while it is waited for.
const LOOK: Duration = Duration::from_millis(20);

/// The probes of one node: how many run, and whether it is stopping.
pub struct Probes {
    state: tokio::sync::watch::Sender<State>,
    skipped: bool,
}

#[derive(Default)]
struct State {
    stopping: bool,
    running: usize,
}

/// The node is stopping: the probe was ended, or not started. It says
/// nothing of what was asked, so nothing is to be noted from it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stopped;

impl std::fmt::Display for Stopped {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the node is stopping")
    }
}

impl std::error::Error for Stopped {}

/// A probe that runs, until dropped: [`Probes::stop_all`] waits for it. Made
/// before the probe's tree, so let go only once the tree is.
pub struct Running<'a>(&'a Probes);

impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.0.state.send_modify(|state| state.running -= 1);
    }
}

/// What a command that reads a harness's own store is run with.
pub struct Asked<'a> {
    pub program: &'a Path,
    pub args: &'a [String],
    /// On top of the node's own; none takes a variable away.
    pub env: &'a [(String, Option<String>)],
    pub dir: &'a Path,
    /// The command as its failures name it.
    pub named: &'a str,
    pub wait: Duration,
    /// How much of the end of what it wrote to its error stream is told of
    /// one that failed, in bytes.
    pub last_words: usize,
}

/// This process's probes: what [`crate::sessions::Sessions`] and setup run
/// under, and what the node's stop ends.
pub fn global() -> &'static Arc<Probes> {
    static GLOBAL: OnceLock<Arc<Probes>> = OnceLock::new();
    GLOBAL.get_or_init(|| Arc::new(Probes::new(skipped_by(|name| std::env::var(name).ok()))))
}

/// Whether [`SKIP_VAR`], read through `get`, is on.
fn skipped_by(get: impl Fn(&str) -> Option<String>) -> bool {
    get(SKIP_VAR).is_some_and(|value| matches!(value.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on"))
}

impl Probes {
    pub fn new(skipped: bool) -> Self {
        Self { state: tokio::sync::watch::Sender::new(State::default()), skipped }
    }

    /// Whether the node takes no look at the machine on its own
    /// ([`SKIP_VAR`]).
    pub fn skipped(&self) -> bool {
        self.skipped
    }

    pub fn stopping(&self) -> bool {
        self.state.borrow().stopping
    }

    /// Once the node is stopping.
    pub async fn stopped(&self) {
        // Never closed: `self` holds the sender.
        let _ = self.state.subscribe().wait_for(|state| state.stopping).await;
    }

    /// A probe begins: refused once the node is stopping. Asked and counted
    /// at once, so none starts unseen beside a stop.
    pub fn begin(&self) -> Result<Running<'_>, Stopped> {
        let begun = self.state.send_if_modified(|state| {
            if !state.stopping {
                state.running += 1;
            }
            !state.stopping
        });
        // Made only once counted: dropping one counts it off.
        if begun { Ok(Running(self)) } else { Err(Stopped) }
    }

    /// The node stops: no probe starts from now on, each one running is
    /// ended with all it started, and this returns once none is left. An
    /// orderly end takes at most [`STOP_GRACE`] and the kill after it; the
    /// caller bounds the wait for one stuck in the kernel.
    pub async fn stop_all(&self) {
        self.state.send_modify(|state| state.stopping = true);
        let _ = self.state.subscribe().wait_for(|state| state.running == 0).await;
    }

    /// Runs a command, waited for here (from async code, off its workers),
    /// and gives what it printed. It and all it started are gone when this
    /// returns, whichever way: it ended, it did not within its wait, or the
    /// node stops ([`Stopped`]).
    pub fn output(&self, asked: &Asked<'_>) -> anyhow::Result<Vec<u8>> {
        let _running = self.begin()?;
        let mut spec = LaunchSpec::new(asked.program).args(asked.args).current_dir(asked.dir).stdin(StdioSpec::Null).stdout(StdioSpec::Piped).stderr(StdioSpec::Piped);
        for (name, value) in asked.env {
            spec = match value {
                Some(value) => spec.env(name, value),
                None => spec.env_remove(name),
            };
        }
        let mut tree = crate::process::spawn_tree(spec).map_err(|err| anyhow::anyhow!("{} could not be run: {err}", asked.program.display()))?;
        let printed = read_whole(tree.take_stdout().map(pipe_file));
        let said = read_whole(tree.take_stderr().map(pipe_file));
        let until = Instant::now() + asked.wait;
        let mut ended: Option<ExitStatus> = None;
        let status = loop {
            if ended.is_none() && tree.try_exit_status()?.is_some() {
                // What it left running goes too, so its pipes close.
                ended = Some(tree.wait()?);
            }
            // Its pipes are read to their end, unless something that left
            // the tree holds them: then as late as if it had not ended.
            if let Some(status) = ended.filter(|_| printed.is_finished() && said.is_finished()) {
                break status;
            }
            let stopping = self.stopping();
            if stopping || Instant::now() >= until {
                let _ = tree.terminate_after(STOP_GRACE);
                if stopping {
                    return Err(Stopped.into());
                }
                anyhow::bail!("{} did not finish in {} s", asked.named, asked.wait.as_secs());
            }
            std::thread::sleep(LOOK);
        };
        let printed = printed.join().unwrap_or_default();
        if !status.success() {
            // Cut by the same stop as the node, it did not fail of itself.
            if self.stopping() {
                return Err(Stopped.into());
            }
            let said = said.join().unwrap_or_default();
            let said = String::from_utf8_lossy(&said);
            let said = said.trim();
            let start = said.len().saturating_sub(asked.last_words);
            let start = (start..said.len()).find(|n| said.is_char_boundary(*n)).unwrap_or(said.len());
            anyhow::bail!("{} failed ({status}): {}", asked.named, &said[start..]);
        }
        Ok(printed)
    }
}

/// All a pipe gives, read on a thread of its own.
fn read_whole(pipe: Option<std::fs::File>) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut pipe) = pipe {
            let _ = std::io::Read::read_to_end(&mut pipe, &mut bytes);
        }
        bytes
    })
}

/// A tree's pipe as a plain file, read synchronously.
#[cfg(unix)]
pub(crate) fn pipe_file(pipe: impl Into<std::os::fd::OwnedFd>) -> std::fs::File {
    std::fs::File::from(pipe.into())
}

#[cfg(windows)]
pub(crate) fn pipe_file(pipe: std::fs::File) -> std::fs::File {
    pipe
}

/// A command that never ends by itself, with a child of its own that does
/// not either, for the tests of everything that runs one.
#[cfg(all(test, unix))]
pub(crate) mod test_hang {
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};

    /// Long enough for the command to have started its child, even on a
    /// loaded runner.
    pub(crate) const STARTS_WITHIN: Duration = Duration::from_secs(3);

    /// Well under every wait a probe has: what a stop may take.
    pub(crate) const STOPS_WITHIN: Duration = Duration::from_secs(10);

    pub(crate) fn dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pill-host-probes-{name}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// The command, in `dir`. It notes its own pid and its child's in
    /// `started`; `first` is run before anything else.
    pub(crate) fn hangs(dir: &Path, first: &str) -> PathBuf {
        let tool = dir.join("hangs");
        crate::test_files::write_executable(&tool, format!("#!/bin/sh\n{first}\nsleep 300 &\necho \"$$ $!\" > '{at}.part'\nmv '{at}.part' '{at}'\nwait\nsleep 300\n", at = dir.join("started").display()));
        tool
    }

    /// The pids of the command and its child, once it has started.
    pub(crate) fn started(dir: &Path) -> [i32; 2] {
        let until = Instant::now() + Duration::from_secs(30);
        loop {
            if let Ok(text) = std::fs::read_to_string(dir.join("started")) {
                let pids: Vec<i32> = text.split_whitespace().map(|pid| pid.parse().unwrap()).collect();
                return pids.try_into().unwrap();
            }
            assert!(Instant::now() < until, "the command never started");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// That the command and its child both ended.
    pub(crate) fn all_ended(dir: &Path) {
        let [tool, child] = started(dir);
        assert!(crate::test_files::ends(tool), "the command is still running");
        assert!(crate::test_files::ends(child), "the command's child is still running");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_looks_are_skipped_only_when_asked() {
        let set = |value: &'static str| skipped_by(move |name| (name == SKIP_VAR).then(|| value.to_owned()));
        assert!(!skipped_by(|_| None), "unset: every look is taken");
        for on in ["1", "true", " YES ", "on"] {
            assert!(set(on), "{on:?}");
        }
        for off in ["", "0", "false", "no", "off"] {
            assert!(!set(off), "{off:?}");
        }
    }

    #[tokio::test]
    async fn a_stop_waits_for_what_runs_and_refuses_what_comes_after() {
        let probes = Arc::new(Probes::new(false));
        let running = probes.begin().unwrap();
        let stop = tokio::spawn({
            let probes = probes.clone();
            async move { probes.stop_all().await }
        });
        probes.stopped().await;
        assert_eq!(probes.begin().err(), Some(Stopped));
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(!stop.is_finished(), "one still runs");
        drop(running);
        tokio::time::timeout(Duration::from_secs(5), stop).await.expect("none runs").unwrap();
        // Nothing runs: a stop asked again is over at once.
        tokio::time::timeout(Duration::from_secs(5), probes.stop_all()).await.expect("none runs");
    }

    #[cfg(unix)]
    fn asked<'a>(program: &'a Path, dir: &'a Path, wait: Duration) -> Asked<'a> {
        Asked { program, args: &[], env: &[], dir, named: "hangs", wait, last_words: 500 }
    }

    /// A command, and a child of it, that will not end when asked are
    /// killed once their grace is over.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_stop_kills_what_will_not_end_when_asked() {
        let dir = test_hang::dir("stubborn");
        let tool = test_hang::hangs(&dir, "trap '' TERM");
        let probes = Arc::new(Probes::new(false));
        let run = tokio::task::spawn_blocking({
            let (probes, tool, dir) = (probes.clone(), tool.clone(), dir.clone());
            move || probes.output(&asked(&tool, &dir, Duration::from_secs(120)))
        });
        test_hang::started(&dir);
        let began = Instant::now();
        tokio::time::timeout(test_hang::STOPS_WITHIN, probes.stop_all()).await.expect("the stop ends");
        assert!(began.elapsed() >= STOP_GRACE, "killed without its grace");
        test_hang::all_ended(&dir);
        assert!(run.await.unwrap().unwrap_err().is::<Stopped>());
        // None starts after it.
        std::fs::remove_file(dir.join("started")).unwrap();
        assert!(probes.output(&asked(&tool, &dir, Duration::from_secs(120))).unwrap_err().is::<Stopped>());
        assert!(!dir.join("started").exists(), "run while the node stops");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A command that ends and leaves a child holding its output is heard
    /// at once, and the child ends.
    #[cfg(unix)]
    #[test]
    fn a_child_left_behind_holds_nothing_up() {
        let dir = test_hang::dir("left");
        let tool = dir.join("leaves");
        crate::test_files::write_executable(&tool, format!("#!/bin/sh\nsleep 300 &\necho $! > '{}'\necho said\n", dir.join("child").display()));
        let began = Instant::now();
        let printed = Probes::new(false).output(&asked(&tool, &dir, Duration::from_secs(120))).unwrap();
        assert_eq!(printed, b"said\n");
        assert!(began.elapsed() < Duration::from_secs(60), "{:?}", began.elapsed());
        let child = std::fs::read_to_string(dir.join("child")).unwrap().trim().parse().unwrap();
        assert!(crate::test_files::ends(child), "the command's child is still running");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
