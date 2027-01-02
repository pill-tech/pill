//! A password manager's CLI, run for an adapter (VS-1R): what to run
//! ([`CliSpec`]), what it said ([`CliOutput`]), and who runs it
//! ([`CommandRunner`]): the system ([`SystemCommandRunner`]) or a test's
//! script ([`MockCommandRunner`]).
//!
//! What every adapter keeps to:
//! - **Secrets never on the argument list**: a credential goes in the
//!   environment ([`CliSpec::env`]) or on standard input
//!   ([`CliSpec::stdin`]), both wiped when they go; `Debug` prints neither.
//! - **Bounded**: each run within its [`CliSpec::timeout`] (killed past it,
//!   and when its future is dropped; on Windows with everything it started,
//!   the `node` under an npm `.cmd` too), its standard output held to
//!   [`STDOUT_MOST`] and its standard error to [`STDERR_MOST`] (the rest
//!   drained, `truncated`). On Windows a run that ends or times out returns
//!   once all it started is gone, two seconds later at most.
//! - **Found where a service runs**: `pill-node` under launchd or systemd
//!   has a short `PATH`, so [`SystemCommandRunner::which`] also looks in
//!   `/opt/homebrew/bin`, `/usr/local/bin` and `~/.local/bin` (on Windows,
//!   npm's `%APPDATA%\npm` alone).
//! - **Only what Windows can start**: there a program is found by its
//!   `PATHEXT` names (`bw.exe`, npm's `bw.cmd`), never as the bare `bw` npm
//!   puts beside them, a POSIX `sh` script.
//! - **Never from the working folder**: not by `which` (a bare name, looked
//!   for in absolute folders alone, or an absolute path, on Windows one on a
//!   drive, a share's mapped to a letter too, with no `..` in it), nor on Windows by
//!   the `cmd.exe` an npm `.cmd` runs under ([`NO_CWD_SEARCH_ENV`]). Nor does
//!   a CLI start in this process's own working folder, but in one nobody else
//!   plants a program in.

use std::collections::VecDeque;
use std::fmt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Mutex;
use std::time::Duration;

use async_trait::async_trait;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use zeroize::Zeroizing;

use crate::SyncError;

/// A run's standard output at most, in bytes (16 MiB).
pub const STDOUT_MOST: usize = 16 * 1024 * 1024;
/// A run's standard error at most, in bytes (256 KiB).
pub const STDERR_MOST: usize = 256 * 1024;
/// A run's time when its spec names none.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(120);
/// What a program a hub or node starts never inherits: the hub's master
/// key and the file it is read from (the hub's own `keys::kek::SECRET_ENV`,
/// held equal by its test). Every [`SystemCommandRunner`] takes them out.
pub const PILL_SECRET_ENV: [&str; 2] = ["PILL_MASTER_KEY_HEX", "PILL_KEY_FILE"];

/// Set (to anything) in a Windows child's environment, it keeps `cmd.exe`
/// from looking for a bare name in the working folder before `PATH`. npm's
/// `.cmd` shims start a bare `node`: with it unset, a `node.cmd` in the
/// checkout this process happens to run in would be started in its place,
/// a manager's credential in its environment.
pub const NO_CWD_SEARCH_ENV: &str = "NoDefaultCurrentDirectoryInExePath";

/// How long a run on Windows waits, once it is over, for all it started to be
/// gone: they are told to end, and end within milliseconds.
#[cfg(windows)]
const TREE_GONE_WITHIN: Duration = Duration::from_secs(2);

/// What to say when a run's Job did not end clean ([`TREE_GONE_WITHIN`]):
/// nothing when it did. `program` alone, never its arguments.
#[cfg(any(windows, test))]
fn left_running(program: &str, ended: &std::io::Result<bool>) -> Option<String> {
    match ended {
        Ok(true) => None,
        Ok(false) => Some(format!("pill: something `{program}` started was still ending as its run returned")),
        Err(err) => Some(format!("pill: what `{program}` started could not be waited for: {err}")),
    }
}

/// The folder a CLI starts in, never this process's own (a checkout, where
/// anyone's `node.cmd` may be): where a service starts, the root or Windows'
/// system folder. Not the program's own: npm's may be a network share, which
/// `cmd.exe` cannot start in.
#[cfg(windows)]
fn start_folder() -> std::io::Result<PathBuf> {
    pill_platform::process::windows::system_folder()
}

#[cfg(not(windows))]
fn start_folder() -> std::io::Result<PathBuf> {
    Ok(PathBuf::from("/"))
}

/// One run of a program: its name (found on the path) or path, its
/// arguments (never a secret), what is set in and taken out of its
/// environment, what goes to its standard input, and how long it may take.
#[derive(Clone)]
pub struct CliSpec {
    pub program: String,
    pub args: Vec<String>,
    /// Set for it, values wiped when it goes (a token, a password).
    pub env: Vec<(String, Zeroizing<String>)>,
    /// Taken out of the environment it inherits.
    pub env_remove: Vec<String>,
    /// Written to its standard input, then closed; none: no input.
    pub stdin: Option<Zeroizing<Vec<u8>>>,
    pub timeout: Duration,
}

impl CliSpec {
    /// `program` with `args`, nothing set, no input, [`DEFAULT_TIMEOUT`].
    pub fn new(program: impl Into<String>, args: impl IntoIterator<Item = impl Into<String>>) -> CliSpec {
        CliSpec { program: program.into(), args: args.into_iter().map(Into::into).collect(), env: Vec::new(), env_remove: Vec::new(), stdin: None, timeout: DEFAULT_TIMEOUT }
    }

    /// With `key` set to `value` in its environment.
    pub fn env(mut self, key: impl Into<String>, value: Zeroizing<String>) -> CliSpec {
        self.env.push((key.into(), value));
        self
    }

    /// With `key` taken out of the environment it inherits.
    pub fn env_remove(mut self, key: impl Into<String>) -> CliSpec {
        self.env_remove.push(key.into());
        self
    }

    /// With `input` written to its standard input.
    pub fn stdin(mut self, input: Zeroizing<Vec<u8>>) -> CliSpec {
        self.stdin = Some(input);
        self
    }

    pub fn timeout(mut self, timeout: Duration) -> CliSpec {
        self.timeout = timeout;
        self
    }
}

/// Never an environment value or the input: a spec printed is a spec logged.
impl fmt::Debug for CliSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CliSpec")
            .field("program", &self.program)
            .field("args", &self.args)
            .field("env", &self.env.iter().map(|(key, _)| format!("{key}=..")).collect::<Vec<_>>())
            .field("env_remove", &self.env_remove)
            .field("stdin", &self.stdin.as_ref().map(|input| format!("{} bytes", input.len())))
            .field("timeout", &self.timeout)
            .finish()
    }
}

/// What a run said: its exit status (-1 when a signal ended it), its
/// output and errors (wiped when they go), and whether either was cut.
#[derive(Clone, Default)]
pub struct CliOutput {
    pub status: i32,
    pub stdout: Zeroizing<Vec<u8>>,
    pub stderr: Zeroizing<Vec<u8>>,
    pub truncated: bool,
}

impl CliOutput {
    /// One that exited `status`, having printed `stdout`.
    pub fn new(status: i32, stdout: impl Into<Vec<u8>>) -> CliOutput {
        CliOutput { status, stdout: Zeroizing::new(stdout.into()), stderr: Zeroizing::new(Vec::new()), truncated: false }
    }

    pub fn success(&self) -> bool {
        self.status == 0
    }

    /// Its standard output as text, if it is.
    pub fn stdout_str(&self) -> Option<&str> {
        std::str::from_utf8(&self.stdout).ok()
    }

    /// Its standard output read as JSON.
    pub fn stdout_json<T: serde::de::DeserializeOwned>(&self) -> Result<T, SyncError> {
        serde_json::from_slice(&self.stdout).map_err(|_| SyncError::Provider("unreadable_output".into()))
    }
}

/// Never the bytes it printed: they may be a vault.
impl fmt::Debug for CliOutput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CliOutput").field("status", &self.status).field("stdout", &format!("{} bytes", self.stdout.len())).field("stderr", &format!("{} bytes", self.stderr.len())).field("truncated", &self.truncated).finish()
    }
}

/// Why a run did not happen or end: a fixed code ([`CliError::code`]).
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum CliError {
    #[error("`{0}` is not installed here")]
    NotFound(String),
    #[error("it could not be started: {0}")]
    Spawn(String),
    #[error("it did not finish in time")]
    TimedOut,
    #[error("its output could not be read: {0}")]
    Io(String),
}

impl CliError {
    pub fn code(&self) -> &'static str {
        match self {
            CliError::NotFound(_) => "cli_missing",
            CliError::Spawn(_) => "cli_spawn_failed",
            CliError::TimedOut => "timed_out",
            CliError::Io(_) => "cli_io",
        }
    }
}

impl From<CliError> for SyncError {
    fn from(err: CliError) -> SyncError {
        match err {
            CliError::NotFound(program) => SyncError::Unavailable(format!("{program} is not installed")),
            CliError::TimedOut => SyncError::TimedOut,
            other => SyncError::Provider(other.code().into()),
        }
    }
}

/// Who runs a CLI: the system, or a test's script.
#[async_trait]
pub trait CommandRunner: Send + Sync {
    async fn run(&self, spec: &CliSpec) -> Result<CliOutput, CliError>;

    /// Where `bin` is, if it is installed.
    fn which(&self, bin: &str) -> Option<PathBuf>;
}

/// Runs a CLI on this machine.
#[derive(Clone, Debug)]
pub struct SystemCommandRunner {
    /// Looked in after `$PATH`.
    pub extra_paths: Vec<PathBuf>,
    pub stdout_most: usize,
    pub stderr_most: usize,
    /// Taken out of every run's environment, beside the spec's own
    /// ([`PILL_SECRET_ENV`] by default).
    pub env_remove: Vec<String>,
}

/// Where a CLI is often installed that a service's `PATH` leaves out.
#[cfg(unix)]
fn default_extra_paths() -> Vec<PathBuf> {
    let mut extra_paths = vec![PathBuf::from("/opt/homebrew/bin"), PathBuf::from("/usr/local/bin")];
    if let Some(home) = std::env::var_os("HOME") {
        extra_paths.push(PathBuf::from(home).join(".local/bin"));
    }
    extra_paths
}

/// Where npm puts this user's own CLIs. None of the Unix folders: with no
/// drive they are the current drive's (`C:\usr\local\bin`), which any local
/// user may make and plant a program in.
#[cfg(not(unix))]
fn default_extra_paths() -> Vec<PathBuf> {
    std::env::var_os("APPDATA").map(PathBuf::from).filter(|dir| dir.is_absolute()).map(|dir| dir.join("npm")).into_iter().collect()
}

impl Default for SystemCommandRunner {
    fn default() -> SystemCommandRunner {
        SystemCommandRunner { extra_paths: default_extra_paths(), stdout_most: STDOUT_MOST, stderr_most: STDERR_MOST, env_remove: PILL_SECRET_ENV.iter().map(|name| (*name).to_owned()).collect() }
    }
}

/// What Windows can start by its extension: an image, or a batch file (which
/// the standard library runs through `cmd.exe`, its arguments escaped). In
/// the order Windows' own `PATHEXT` has them.
const WINDOWS_LAUNCHABLE: [&str; 4] = ["com", "exe", "bat", "cmd"];

/// Whether `path`'s extension is one Windows can start.
fn windows_launchable(path: &Path) -> bool {
    path.extension().is_some_and(|ext| WINDOWS_LAUNCHABLE.iter().any(|known| ext.eq_ignore_ascii_case(known)))
}

/// The files `bin` (a name or a path) may be on Windows, first choice first:
/// itself when it already ends in a launchable extension, else with each one
/// `pathext` names, in its order (all of them when it names none). Never
/// `bin` bare: that is a POSIX script, npm's `bw` beside its `bw.cmd`.
fn windows_names(bin: &str, pathext: Option<&str>) -> Vec<String> {
    if windows_launchable(Path::new(bin)) {
        return vec![bin.to_owned()];
    }
    let mut extensions: Vec<&str> = Vec::new();
    for entry in pathext.unwrap_or_default().split(';') {
        let entry = entry.trim().trim_start_matches('.');
        if let Some(known) = WINDOWS_LAUNCHABLE.iter().find(|known| entry.eq_ignore_ascii_case(known)) {
            if !extensions.contains(known) {
                extensions.push(known);
            }
        }
    }
    if extensions.is_empty() {
        extensions.extend(WINDOWS_LAUNCHABLE);
    }
    extensions.iter().map(|ext| format!("{bin}.{ext}")).collect()
}

/// Whether `bin` starts with a Windows drive and no root (`D:foo.exe`,
/// `D:tools\foo.exe`): found in that drive's own working folder, whatever
/// folder it is joined to.
fn windows_drive_relative(bin: &str) -> bool {
    let bin = bin.as_bytes();
    matches!(bin, [drive, b':', ..] if drive.is_ascii_alphabetic()) && !matches!(bin.get(2), Some(b'/' | b'\\'))
}

/// Whether `bin` is a Windows path that leads off this machine or back out of
/// the folders it names. Looking at a file on a share (`\\server\share`)
/// signs in to whatever server that is, as this user; `\\.\` and `\\?\`
/// name devices, and shares too, save a whole path on a drive
/// (`\\?\C:\…`, in backslashes alone: with a `/` in its start, `//?/C:/…`, it
/// is a device's as `\\.\C:\…` is). A `..`, however dots and spaces spell it, makes what runs
/// another program than the one a path seems to name.
fn windows_elsewhere(bin: &str) -> bool {
    let on_drive = match bin.strip_prefix(r"\\?\") {
        Some(rest) if matches!(rest.as_bytes(), [drive, b':', b'\\', ..] if drive.is_ascii_alphabetic()) => rest,
        _ if matches!(bin.as_bytes(), [b'/' | b'\\', b'/' | b'\\', ..]) => return true,
        _ => bin,
    };
    // Windows drops the dots and spaces a name ends in.
    on_drive.split(['/', '\\']).any(|name| name.starts_with("..") && name.bytes().all(|b| matches!(b, b'.' | b' ')))
}

/// The files `bin` (a name or a path) may be on this machine.
fn program_names(bin: &str) -> Vec<String> {
    if cfg!(windows) {
        let pathext = std::env::var_os("PATHEXT");
        windows_names(bin, pathext.as_ref().and_then(|value| value.to_str()))
    } else {
        vec![bin.to_owned()]
    }
}

/// Whether `path` is a file this process may run.
fn runnable(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else { return false };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.is_file() && meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        meta.is_file() && windows_launchable(path)
    }
}

/// Reads all of `from`, keeping at most `most` bytes (the rest drained
/// and let go): what was kept, and whether any was let go. Its buffer grows
/// by hand, each old one wiped before it is freed, so no copy of what a
/// manager printed is left behind; a read that fails is an error, never a
/// short output taken for a whole one.
async fn read_capped(mut from: impl AsyncRead + Unpin, most: usize) -> Result<(Zeroizing<Vec<u8>>, bool), CliError> {
    let mut kept = Zeroizing::new(Vec::new());
    let mut chunk = Zeroizing::new([0u8; 8192]);
    let mut cut = false;
    loop {
        let n = match from.read(&mut chunk[..]).await {
            Ok(0) => break,
            Ok(n) => n,
            Err(err) => return Err(CliError::Io(format!("{:?}", err.kind()))),
        };
        let room = most.saturating_sub(kept.len());
        if room < n {
            cut = true;
        }
        let take = n.min(room);
        if take == 0 {
            continue;
        }
        if kept.len() + take > kept.capacity() {
            let wanted = (kept.capacity() * 2).max(kept.len() + take).max(8192).min(most.max(kept.len() + take));
            let mut grown = Zeroizing::new(Vec::with_capacity(wanted));
            grown.extend_from_slice(&kept);
            // The old buffer is wiped as it is dropped (`Zeroizing`).
            kept = grown;
        }
        kept.extend_from_slice(&chunk[..take]);
    }
    Ok((kept, cut))
}

#[async_trait]
impl CommandRunner for SystemCommandRunner {
    async fn run(&self, spec: &CliSpec) -> Result<CliOutput, CliError> {
        let failed = |err: std::io::Error| CliError::Spawn(format!("{:?}", err.kind()));
        let program = self.which(&spec.program).ok_or_else(|| CliError::NotFound(spec.program.clone()))?;
        // Whole, as it starts in another folder than this process's.
        let mut command = tokio::process::Command::new(std::path::absolute(&program).map_err(failed)?);
        command.current_dir(start_folder().map_err(failed)?);
        command.args(&spec.args).kill_on_drop(true).stdout(Stdio::piped()).stderr(Stdio::piped());
        command.stdin(if spec.stdin.is_some() { Stdio::piped() } else { Stdio::null() });
        for key in self.env_remove.iter().chain(&spec.env_remove) {
            command.env_remove(key);
        }
        for (key, value) in &spec.env {
            command.env(key, value.as_str());
        }
        if cfg!(windows) {
            command.env(NO_CWD_SEARCH_ENV, "1");
        }
        #[cfg(not(windows))]
        let mut child = command.spawn().map_err(failed)?;
        // The Job ends all the CLI started: once it is done or past its time
        // (`end`, below), or as it drops with this future.
        #[cfg(windows)]
        let (mut child, job) = {
            use pill_platform::process::windows::{spawn_in_job, CREATE_NO_WINDOW};
            spawn_in_job(&mut command, CREATE_NO_WINDOW).map_err(failed)?
        };
        // The input is written beside the reads, so a program that prints
        // before it reads all its input never deadlocks against it. In a set,
        // which ends it when this future is dropped: a program left holding
        // the input open would else keep it, a secret, in memory.
        let mut writing = tokio::task::JoinSet::new();
        if let (Some(mut to), Some(input)) = (child.stdin.take(), spec.stdin.clone()) {
            writing.spawn(async move {
                let _ = to.write_all(&input).await;
                let _ = to.shutdown().await;
                drop(input);
            });
        }
        let stdout = child.stdout.take().ok_or_else(|| CliError::Io("no stdout".into()))?;
        let stderr = child.stderr.take().ok_or_else(|| CliError::Io("no stderr".into()))?;
        let (stdout_most, stderr_most) = (self.stdout_most, self.stderr_most);
        let ran = tokio::time::timeout(spec.timeout, async {
            let (out, err, status) = tokio::join!(read_capped(stdout, stdout_most), read_capped(stderr, stderr_most), child.wait());
            (out, err, status)
        })
        .await;
        // Before anything else is waited for: what the CLI left running may
        // hold its input open, or a file its caller is about to delete.
        #[cfg(windows)]
        {
            let ended = job.end(TREE_GONE_WITHIN).await;
            drop(job);
            if let Some(said) = left_running(&spec.program, &ended) {
                eprintln!("{said}");
            }
        }
        // Whatever of the input is unread now, nobody is left to read.
        writing.shutdown().await;
        let Ok((stdout, stderr, status)) = ran else {
            let _ = child.kill().await;
            return Err(CliError::TimedOut);
        };
        let status = status.map_err(|err| CliError::Io(format!("{:?}", err.kind())))?;
        let ((stdout, out_cut), (stderr, err_cut)) = (stdout?, stderr?);
        Ok(CliOutput { status: status.code().unwrap_or(-1), stdout, stderr, truncated: out_cut || err_cut })
    }

    fn which(&self, bin: &str) -> Option<PathBuf> {
        let bin = bin.trim();
        if bin.is_empty() || (cfg!(windows) && (windows_drive_relative(bin) || windows_elsewhere(bin))) {
            return None;
        }
        if bin.contains('/') || bin.contains(std::path::MAIN_SEPARATOR) {
            // `tools/bw`, or `\tools\bw.exe` on whichever drive is the
            // working folder's: found from there.
            if !Path::new(bin).is_absolute() {
                return None;
            }
            return program_names(bin).into_iter().map(PathBuf::from).find(|path| runnable(path));
        }
        let from_env: Vec<PathBuf> = std::env::var_os("PATH").map(|path| std::env::split_paths(&path).collect()).unwrap_or_default();
        let names = program_names(bin);
        // One that is not absolute (empty, `.`, `C:tools`) would resolve
        // against the working folder: skipped.
        from_env.iter().chain(&self.extra_paths).filter(|dir| dir.is_absolute()).flat_map(|dir| names.iter().map(move |name| dir.join(name))).find(|path| runnable(path))
    }
}

/// One run a [`MockCommandRunner`] was asked for: never an environment
/// value or the input, only their names and size.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordedRun {
    pub program: String,
    pub args: Vec<String>,
    pub env_keys: Vec<String>,
    pub stdin_bytes: Option<usize>,
}

/// A scripted CLI for adapters' tests: each run takes the next answer
/// queued ([`MockCommandRunner::push`]) and is recorded
/// ([`MockCommandRunner::runs`]); one with none queued is `NotFound`.
#[derive(Default)]
pub struct MockCommandRunner {
    answers: Mutex<VecDeque<Result<CliOutput, CliError>>>,
    runs: Mutex<Vec<RecordedRun>>,
    /// Programs [`CommandRunner::which`] finds.
    installed: Mutex<Vec<String>>,
    /// Every input seen, kept to check what went where (wiped when it goes).
    inputs: Mutex<Vec<Zeroizing<Vec<u8>>>>,
}

impl MockCommandRunner {
    pub fn new() -> MockCommandRunner {
        MockCommandRunner::default()
    }

    /// With `program` installed.
    pub fn installed(self, program: impl Into<String>) -> MockCommandRunner {
        self.installed.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(program.into());
        self
    }

    /// Queues the next run's answer.
    pub fn push(&self, answer: Result<CliOutput, CliError>) {
        self.answers.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push_back(answer);
    }

    /// Queues a run that exits 0, having printed `stdout`.
    pub fn push_ok(&self, stdout: impl Into<Vec<u8>>) {
        self.push(Ok(CliOutput::new(0, stdout)));
    }

    /// The runs asked for so far.
    pub fn runs(&self) -> Vec<RecordedRun> {
        self.runs.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    /// Fails the test if `secret` was on any run's argument list or named
    /// as an environment key (only values and input may carry it).
    pub fn assert_never_in_args(&self, secret: &str) {
        for run in self.runs() {
            assert!(!run.args.iter().any(|arg| arg.contains(secret)), "a secret on `{}`'s argument list", run.program);
            assert!(!run.env_keys.iter().any(|key| key.contains(secret)), "a secret as an environment key of `{}`", run.program);
            assert!(!run.program.contains(secret));
        }
    }

    /// Whether any run's input held `needle` (for an adapter's test that a
    /// credential went on standard input).
    pub fn any_input_contains(&self, needle: &[u8]) -> bool {
        self.inputs.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter().any(|input| !needle.is_empty() && input.windows(needle.len()).any(|w| w == needle))
    }
}

#[async_trait]
impl CommandRunner for MockCommandRunner {
    async fn run(&self, spec: &CliSpec) -> Result<CliOutput, CliError> {
        self.runs.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(RecordedRun {
            program: spec.program.clone(),
            args: spec.args.clone(),
            env_keys: spec.env.iter().map(|(key, _)| key.clone()).collect(),
            stdin_bytes: spec.stdin.as_ref().map(|input| input.len()),
        });
        if let Some(input) = &spec.stdin {
            self.inputs.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(input.clone());
        }
        self.answers.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pop_front().unwrap_or_else(|| Err(CliError::NotFound(spec.program.clone())))
    }

    fn which(&self, bin: &str) -> Option<PathBuf> {
        self.installed.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter().any(|installed| installed == bin).then(|| PathBuf::from(format!("/mock/bin/{bin}")))
    }
}

/// Held by a test that changes this process's working folder, or that
/// depends on it: `cargo test` runs them all in one process.
#[cfg(test)]
pub(crate) static WORKING_FOLDER: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: &str = "s3cret-token-value";

    #[test]
    fn a_spec_and_an_output_never_print_their_values() {
        let spec = CliSpec::new("op", ["item", "list"]).env("OP_SERVICE_ACCOUNT_TOKEN", Zeroizing::new(SECRET.into())).stdin(Zeroizing::new(SECRET.as_bytes().to_vec()));
        let shown = format!("{spec:?}");
        assert!(!shown.contains(SECRET) && shown.contains("OP_SERVICE_ACCOUNT_TOKEN=..") && shown.contains("18 bytes"), "{shown}");
        let out = CliOutput::new(0, format!("{{\"password\":\"{SECRET}\"}}"));
        let shown = format!("{out:?}");
        assert!(!shown.contains(SECRET), "{shown}");
        assert_eq!(SyncError::from(CliError::NotFound("bw".into())).code(), "provider_unavailable");
        assert_eq!(SyncError::from(CliError::TimedOut), SyncError::TimedOut);
        assert_eq!(SyncError::from(CliError::TimedOut).code(), "timed_out");
    }

    #[tokio::test]
    async fn a_mock_runs_its_script_and_records_no_value() {
        let mock = MockCommandRunner::new().installed("bw");
        assert!(mock.which("bw").is_some() && mock.which("op").is_none());
        mock.push_ok(br#"[{"id":"1"}]"#.to_vec());
        let spec = CliSpec::new("bw", ["list", "items"]).env("BW_SESSION", Zeroizing::new(SECRET.into())).stdin(Zeroizing::new(b"master".to_vec()));
        let out = mock.run(&spec).await.unwrap();
        assert!(out.success());
        let items: Vec<serde_json::Value> = out.stdout_json().unwrap();
        assert_eq!(items.len(), 1);
        assert!(matches!(mock.run(&spec).await, Err(CliError::NotFound(_))), "none queued");
        let runs = mock.runs();
        assert_eq!(runs.len(), 2);
        assert_eq!(runs[0].env_keys, vec!["BW_SESSION".to_owned()]);
        assert_eq!(runs[0].stdin_bytes, Some(6));
        assert!(!format!("{runs:?}").contains(SECRET));
        mock.assert_never_in_args(SECRET);
        assert!(mock.any_input_contains(b"master"));
    }

    #[test]
    fn windows_names_follow_pathext_and_are_never_bare() {
        let defaults = ["bw.com", "bw.exe", "bw.bat", "bw.cmd"];
        assert_eq!(windows_names("bw", None), defaults);
        assert_eq!(windows_names("bw", Some(".COM;.EXE;.BAT;.CMD;.VBS;.JS;.MSC")), defaults, "what cannot be started is passed over");
        assert_eq!(windows_names("bw", Some(".CMD; .exe ;;.CMD")), ["bw.cmd", "bw.exe"], "its order, each once");
        assert_eq!(windows_names("bw", Some("")), defaults);
        assert_eq!(windows_names("bw", Some(".JS;.PY")), defaults, "one that names nothing launchable");
        assert_eq!(windows_names("bw.CMD", Some(".EXE")), ["bw.CMD"], "a launchable extension given is kept");
        assert_eq!(windows_names("tool-1.2", Some(".EXE")), ["tool-1.2.exe"], "a dot is not an extension");
        assert_eq!(windows_names("bw.ps1", Some(".EXE")), ["bw.ps1.exe"], "PowerShell scripts are not started");
        assert_eq!(windows_names(r"C:\Users\first.last\npm\bw", Some(".CMD")), [r"C:\Users\first.last\npm\bw.cmd"]);
    }

    #[test]
    fn a_drive_with_no_root_is_told_from_a_name_and_a_whole_path() {
        for bin in ["D:foo.exe", "d:foo", r"C:tools\bw.exe", "C:..\\bw", "C:"] {
            assert!(windows_drive_relative(bin), "{bin}");
        }
        for bin in ["bw", "bw.exe", r"C:\tools\bw.exe", "C:/tools/bw.exe", r"\\server\share\bw.exe", r"\\?\C:\bw.exe", "/usr/bin/bw", "", ":", "1:bw"] {
            assert!(!windows_drive_relative(bin), "{bin}");
        }
    }

    #[test]
    fn a_path_off_this_machine_or_back_out_of_its_folders_is_told_from_a_whole_one() {
        for bin in [
            r"\\server\share\bw.exe", "//server/share/bw.exe", r"\/server\share\bw.exe", r"/\server\share\bw.exe", r"\\?\UNC\server\share\bw.exe", "//?/UNC/server/share/bw.exe", r"\\.\UNC\server\share\bw.exe", r"\\.\C:\bw.exe", r"\\.\pipe\bw",
            r"\\?\GLOBALROOT\Device\Mup\server\share\bw.exe", r"\\?\C:bw.exe", "//?/C:/tools/bw.exe", r"//?/C:\tools\bw.exe", r"\\?/C:\tools\bw.exe", r"\/?\C:\tools\bw.exe", r"\\?\C:/tools/bw.exe", r"\\?\C:\tools/../bw.exe", r"\\", r"C:\tools\..\bw.exe", "C:/tools/../bw.exe", r"C:\..", r"C:\tools\.. \bw.exe", r"C:\tools\...\bw.exe", r"\\?\C:\tools\..\bw.exe", r"..\bw.exe", "..",
        ] {
            assert!(windows_elsewhere(bin), "{bin}");
        }
        for bin in ["bw", "bw.exe", r"C:\tools\bw.exe", "C:/tools/bw.exe", r"C:\.tools\bw..cmd", r"C:\..tools\bw.exe", r"C:\tools\.\bw.exe", r"C:\tools\\bw.exe", r"\\?\C:\tools\bw.exe", r"Z:\tools\bw.exe", "", "."] {
            assert!(!windows_elsewhere(bin), "{bin}");
        }
    }

    /// `D:foo.exe` names no folder on `PATH`, and is never looked for in its
    /// drive's working folder, where this one is; nor is a path with no drive,
    /// from the working folder (`tools\foo.exe`) or its drive's root
    /// (`\tools\foo.exe`).
    #[cfg(windows)]
    #[test]
    fn a_program_named_by_less_than_its_whole_path_is_never_found() {
        let _alone = WORKING_FOLDER.blocking_lock();
        let dir = std::env::temp_dir().join(format!("pill cli drive {}", std::process::id()));
        std::fs::create_dir_all(dir.join("tools")).unwrap();
        for file in [dir.join("pill-drive.exe"), dir.join("tools").join("pill-drive.exe")] {
            std::fs::write(file, b"").unwrap();
        }
        let drive = dir.to_str().unwrap()[..2].to_owned();
        assert!(drive.ends_with(':'), "{dir:?}");
        let runner = SystemCommandRunner { extra_paths: vec![dir.clone()], ..SystemCommandRunner::default() };
        let here = std::env::current_dir().unwrap();
        std::env::set_current_dir(&dir).unwrap();
        let from_root = dir.join("tools").join("pill-drive.exe").to_str().unwrap()[2..].to_owned();
        assert!(from_root.starts_with('\\'), "{from_root}");
        let partial = [
            format!("{drive}pill-drive.exe"),
            format!(r"{drive}tools\pill-drive.exe"),
            r"tools\pill-drive.exe".into(),
            "tools/pill-drive.exe".into(),
            r".\pill-drive.exe".into(),
            from_root.replace('\\', "/"),
            from_root,
        ];
        let found = partial.map(|bin| (Path::new(&bin).is_file(), runner.which(&bin), runner.which(bin.trim_end_matches(".exe")), bin));
        std::env::set_current_dir(here).unwrap();
        for (there, named, bare, bin) in found {
            // Wine takes a leading `/` for a Unix path, not the drive's root.
            assert!(there || bin.starts_with('/'), "{bin} is where Windows would look");
            assert_eq!((named, bare), (None, None), "{bin}");
        }
        assert_eq!(runner.which("pill-drive"), Some(dir.join("pill-drive.exe")), "by its name it is");
        let whole = dir.join("tools").join("pill-drive.exe");
        assert_eq!(runner.which(whole.to_str().unwrap()), Some(whole.clone()), "by its whole path too");
        let verbatim = format!(r"\\?\{}", whole.display());
        assert_eq!(runner.which(&verbatim), Some(PathBuf::from(&verbatim)));
        // A file there, by a path that goes back out of a folder it names, or
        // by a share's name or a device's.
        let back = format!(r"{}\tools\..\tools\pill-drive.exe", dir.display());
        assert!(Path::new(&back).is_file(), "{back}");
        let share = format!(r"\\localhost\{}$\{}", &drive[..1], &whole.to_str().unwrap()[3..]);
        for bin in [back.replace('\\', "/"), back, share, format!(r"\\.\{}", whole.display())] {
            assert_eq!(runner.which(&bin), None, "{bin}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_run_that_leaves_something_says_so_by_its_program_alone() {
        assert_eq!(left_running("bw", &Ok(true)), None);
        let late = left_running("bw", &Ok(false)).unwrap();
        let failed = left_running("bw", &Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied))).unwrap();
        assert!(late.contains("`bw`") && failed.contains("`bw`") && late != failed, "{late} / {failed}");
    }

    /// npm's folder on Windows holds `bw` (a `sh` script), `bw.cmd` and
    /// `bw.ps1`: the `.cmd` is found and run, by name or by path, with its
    /// environment, its input and its arguments whole.
    #[cfg(windows)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_npm_shim_is_found_and_run_as_its_cmd() {
        let dir = std::env::temp_dir().join(format!("pill cli npm {}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("pill-npm-shim"), "#!/bin/sh\nexit 9\n").unwrap();
        std::fs::write(dir.join("pill-npm-shim.ps1"), "exit 9\r\n").unwrap();
        std::fs::write(dir.join("pill-sh-only"), "#!/bin/sh\nexit 9\n").unwrap();
        let runner = SystemCommandRunner { extra_paths: vec![dir.clone()], ..SystemCommandRunner::default() };
        assert!(runner.which("pill-npm-shim").is_none(), "neither the sh script nor the PowerShell one");
        std::fs::write(dir.join("pill-npm-shim.cmd"), "@echo off\r\necho %PILL_TEST_VALUE%/%1\r\nset /p LINE=\r\necho %LINE%\r\n").unwrap();
        let by_path = dir.join("pill-npm-shim").to_str().unwrap().to_owned();
        for bin in ["pill-npm-shim", "pill-npm-shim.cmd", by_path.as_str()] {
            assert_eq!(runner.which(bin), Some(dir.join("pill-npm-shim.cmd")), "{bin}");
            let spec = CliSpec::new(bin, ["a & b"]).env("PILL_TEST_VALUE", Zeroizing::new("from-env".into())).stdin(Zeroizing::new(b"through stdin\r\n".to_vec()));
            let out = runner.run(&spec).await.unwrap();
            assert_eq!((out.status, out.stdout_str()), (0, Some("from-env/\"a & b\"\r\nthrough stdin\r\n")), "{bin}");
        }
        let sh_only = dir.join("pill-sh-only").to_str().unwrap().to_owned();
        for bin in ["pill-sh-only", sh_only.as_str()] {
            assert!(matches!(runner.run(&CliSpec::new(bin, ["x"])).await, Err(CliError::NotFound(_))), "{bin}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The default folders beside `PATH` are this user's own on Windows,
    /// never a Unix one taken on the current drive.
    #[cfg(windows)]
    #[test]
    fn windows_looks_beside_path_only_in_the_users_own_npm_folder() {
        let npm = PathBuf::from(std::env::var_os("APPDATA").expect("APPDATA is set")).join("npm");
        assert!(npm.is_absolute(), "{npm:?}");
        assert_eq!(SystemCommandRunner::default().extra_paths, [npm]);
    }

    /// A shim's `cmd.exe` is told not to search its working folder, and a spec
    /// cannot take that back out.
    #[cfg(windows)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_shim_is_told_never_to_search_its_working_folder() {
        let dir = std::env::temp_dir().join(format!("pill cli told {}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("pill-told.cmd"), format!("@echo [%{NO_CWD_SEARCH_ENV}%]\r\n")).unwrap();
        let runner = SystemCommandRunner { extra_paths: vec![dir.clone()], ..SystemCommandRunner::default() };
        let out = runner.run(&CliSpec::new("pill-told", Vec::<String>::new()).env_remove(NO_CWD_SEARCH_ENV)).await.unwrap();
        assert_eq!(out.stdout_str(), Some("[1]\r\n"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// And so a shim that starts a bare name, as npm's start `node`, gets the
    /// one on `PATH`, never the one planted in its working folder. Only on
    /// Windows itself: Wine 9's `cmd.exe` searches there whatever it is told.
    #[cfg(windows)]
    #[ignore = "needs Windows' own cmd.exe (Wine 9's ignores the setting): run with --ignored there"]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_shim_never_starts_a_program_planted_in_the_working_folder() {
        let dir = std::env::temp_dir().join(format!("pill cli cwd {}", std::process::id()));
        let (checkout, bin) = (dir.join("checkout"), dir.join("bin"));
        for (folder, says) in [(&checkout, "planted"), (&bin, "genuine")] {
            std::fs::create_dir_all(folder).unwrap();
            std::fs::write(folder.join("pill-bare-node.cmd"), format!("@echo {says}\r\n")).unwrap();
        }
        std::fs::write(dir.join("pill-shim.cmd"), format!("@echo off\r\ncd /d \"{}\"\r\npill-bare-node\r\n", checkout.display())).unwrap();
        let runner = SystemCommandRunner { extra_paths: vec![dir.clone()], ..SystemCommandRunner::default() };
        let path = format!("{};{}", bin.display(), std::env::var("PATH").unwrap());
        let out = runner.run(&CliSpec::new("pill-shim", Vec::<String>::new()).env("PATH", Zeroizing::new(path))).await.unwrap();
        assert_eq!(out.stdout_str(), Some("genuine\r\n"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Whatever a shim is told, one that starts a bare name gets none planted
    /// in the folder this process runs in: it does not start there. The shim
    /// takes the setting back out, so nothing else keeps it away, on Windows
    /// as under Wine.
    #[cfg(windows)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_shim_starts_in_the_system_folder_never_in_this_processs() {
        let _alone = WORKING_FOLDER.lock().await;
        let dir = std::env::temp_dir().join(format!("pill cli start {}", std::process::id()));
        let (checkout, bin) = (dir.join("checkout"), dir.join("bin"));
        for (folder, says) in [(&checkout, "planted"), (&bin, "genuine")] {
            std::fs::create_dir_all(folder).unwrap();
            std::fs::write(folder.join("pill-start-node.cmd"), format!("@echo {says}\r\n")).unwrap();
        }
        std::fs::write(dir.join("pill-start.cmd"), format!("@echo off\r\nset {NO_CWD_SEARCH_ENV}=\r\necho [%{NO_CWD_SEARCH_ENV}%]\r\ncd\r\npill-start-node\r\n")).unwrap();
        let runner = SystemCommandRunner { extra_paths: vec![dir.clone()], ..SystemCommandRunner::default() };
        let path = format!("{};{}", bin.display(), std::env::var("PATH").unwrap());
        let here = std::env::current_dir().unwrap();
        std::env::set_current_dir(&checkout).unwrap();
        let ran = runner.run(&CliSpec::new("pill-start", Vec::<String>::new()).env("PATH", Zeroizing::new(path))).await;
        std::env::set_current_dir(here).unwrap();
        let system = pill_platform::process::windows::system_folder().unwrap();
        let expected = format!("[]\r\n{}\r\ngenuine\r\n", system.display());
        assert!(ran.as_ref().unwrap().stdout_str().unwrap().eq_ignore_ascii_case(&expected), "{:?}, not {expected:?}", ran.unwrap().stdout_str());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// This test program run again as `name` alone, one of the functions
    /// below that are no tests of their own.
    #[cfg(windows)]
    fn again_as(name: &str) -> CliSpec {
        let this = std::env::current_exe().unwrap();
        CliSpec::new(this.to_str().unwrap(), ["--exact", &format!("cli::tests::{name}"), "--nocapture"])
    }

    /// Not a test of its own: says whether its console has a window.
    #[cfg(windows)]
    #[test]
    fn console_child() {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetConsoleWindow() -> *mut std::ffi::c_void;
        }
        // SAFETY: takes nothing, and only reads.
        println!("console window: {}", !unsafe { GetConsoleWindow() }.is_null());
    }

    /// A CLI's console has no window, so none flashes from a service.
    #[cfg(windows)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_run_opens_no_console_window() {
        let out = SystemCommandRunner::default().run(&again_as("console_child")).await.unwrap();
        assert!(out.stdout_str().unwrap().contains("console window: false"), "{:?}", out.stdout_str());
    }

    /// Not a test of its own: a CLI that ends at once, leaving a program
    /// (`heartbeat_child`) that holds its input open and nothing else.
    #[cfg(windows)]
    #[test]
    fn leaves_one_holding_its_input() {
        use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
        if std::env::var_os("PILL_TEST_LEAVES").is_none() {
            return;
        }
        // Closed here, so the one left inherits neither.
        for handle in [std::io::stdout().as_raw_handle(), std::io::stderr().as_raw_handle()] {
            // SAFETY: this process's own, used by nothing before it exits.
            drop(unsafe { OwnedHandle::from_raw_handle(handle) });
        }
        let left = std::process::Command::new(std::env::current_exe().unwrap()).args(["--exact", "cli::tests::heartbeat_child", "--nocapture"]).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
        // Not before it runs.
        let file = std::env::var_os("PILL_TEST_HEARTBEAT").unwrap();
        while left.is_ok() && !Path::new(&file).exists() {
            std::thread::sleep(Duration::from_millis(20));
        }
        std::process::exit(if left.is_ok() { 0 } else { 7 });
    }

    /// A CLI that ends with its input unread, and leaves a program holding
    /// it, is done: neither the input's writing nor that program outlives
    /// the run.
    #[cfg(windows)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_program_left_holding_the_input_ends_with_the_run() {
        let file = std::env::temp_dir().join(format!("pill-cli-left-{}", std::process::id()));
        let spec = again_as("leaves_one_holding_its_input")
            .env("PILL_TEST_LEAVES", Zeroizing::new("1".into()))
            .env("PILL_TEST_HEARTBEAT", Zeroizing::new(file.to_str().unwrap().to_owned()))
            .stdin(Zeroizing::new(vec![b'x'; 4 * 1024 * 1024]))
            .timeout(Duration::from_secs(20));
        let began = std::time::Instant::now();
        let out = SystemCommandRunner::default().run(&spec).await.unwrap();
        assert_eq!(out.status, 0, "{:?}", out.stdout_str());
        assert!(began.elapsed() < Duration::from_secs(15), "never waited for: {:?}", began.elapsed());
        let beats = || std::fs::metadata(&file).unwrap().len();
        let before = beats();
        assert!(before > 0, "it ran");
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(beats(), before, "gone when the run returned");
        std::fs::remove_file(&file).unwrap();
    }

    /// Not a test of its own: what [`a_shims_whole_tree_ends_with_its_run`]
    /// has a shim start, standing for the `node` under npm's. It adds a byte
    /// to the file it is given every 50 ms, for 30 s.
    #[cfg(windows)]
    #[test]
    fn heartbeat_child() {
        use std::io::Write;
        let Some(file) = std::env::var_os("PILL_TEST_HEARTBEAT") else { return };
        for _ in 0..600 {
            std::fs::OpenOptions::new().create(true).append(true).open(&file).unwrap().write_all(b".").unwrap();
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// What a run waits on: a Job counts what runs in it, and once `end` says
    /// none is left, none is.
    #[cfg(windows)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_job_counts_what_runs_in_it_until_none_does() {
        use pill_platform::process::windows::{spawn_in_job, CREATE_NO_WINDOW};
        let file = std::env::temp_dir().join(format!("pill-cli-job-{}", std::process::id()));
        let mut command = tokio::process::Command::new(std::env::current_exe().unwrap());
        command.args(["--exact", "cli::tests::heartbeat_child", "--nocapture"]).env("PILL_TEST_HEARTBEAT", &file).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        let (_child, job) = spawn_in_job(&mut command, CREATE_NO_WINDOW).unwrap();
        while !file.exists() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(job.active().unwrap() >= 1, "it runs");
        assert!(!job.end(Duration::ZERO).await.unwrap() || job.active().unwrap() == 0, "never said gone while one is left");
        assert!(job.end(TREE_GONE_WITHIN).await.unwrap(), "gone in time");
        assert_eq!(job.active().unwrap(), 0);
        // Its file is nobody's: written to no more, and deleted at once.
        std::fs::remove_file(&file).unwrap();
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(!file.exists(), "none made it again");
    }

    /// Past its time, or with its future dropped, a `.cmd` ends with the
    /// program it started, not `cmd.exe` alone.
    #[cfg(windows)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_shims_whole_tree_ends_with_its_run() {
        let dir = std::env::temp_dir().join(format!("pill cli tree {}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let this = std::env::current_exe().unwrap();
        std::fs::write(dir.join("pill-tree.cmd"), format!("@echo off\r\n\"{}\" --exact cli::tests::heartbeat_child --nocapture\r\n", this.display())).unwrap();
        let runner = SystemCommandRunner { extra_paths: vec![dir.clone()], ..SystemCommandRunner::default() };
        let beats = |file: &Path| std::fs::metadata(file).map_or(0, |meta| meta.len());
        let spec = |file: &Path, timeout| CliSpec::new("pill-tree", Vec::<String>::new()).env("PILL_TEST_HEARTBEAT", Zeroizing::new(file.to_str().unwrap().to_owned())).timeout(timeout);
        let timed_out = dir.join("timed-out");
        assert_eq!(runner.run(&spec(&timed_out, Duration::from_secs(5))).await.unwrap_err(), CliError::TimedOut);
        // Gone as the run returns, its file with nobody holding it.
        let at_return = beats(&timed_out);
        let dropped = dir.join("dropped");
        let long = spec(&dropped, Duration::from_secs(60));
        tokio::select! {
            ran = runner.run(&long) => panic!("it ended on its own: {ran:?}"),
            () = async { while beats(&dropped) == 0 { tokio::time::sleep(Duration::from_millis(20)).await } } => {}
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
        let before = (beats(&timed_out), beats(&dropped));
        assert!(before.0 > 0 && before.1 > 0, "both started: {before:?}");
        assert_eq!(before.0, at_return, "none ran on past its run's return");
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!((beats(&timed_out), beats(&dropped)), before, "neither still runs");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_system_runner_injects_env_pipes_input_and_finds_programs() {
        let runner = SystemCommandRunner::default();
        assert!(runner.which("sh").is_some(), "sh is on the path");
        assert!(runner.which("no-such-program-pill-xyz").is_none());
        assert!(runner.which("/bin/sh").is_some());
        let out = runner.run(&CliSpec::new("sh", ["-c", "printf %s \"$PILL_TEST_VALUE\""]).env("PILL_TEST_VALUE", Zeroizing::new("from-env".into()))).await.unwrap();
        assert_eq!((out.status, out.stdout_str()), (0, Some("from-env")));
        let out = runner.run(&CliSpec::new("cat", Vec::<String>::new()).stdin(Zeroizing::new(b"through stdin".to_vec()))).await.unwrap();
        assert_eq!(out.stdout_str(), Some("through stdin"));
        std::env::set_var("PILL_TEST_REMOVED", "still here");
        let out = runner.run(&CliSpec::new("sh", ["-c", "printf %s \"${PILL_TEST_REMOVED:-gone}\""]).env_remove("PILL_TEST_REMOVED")).await.unwrap();
        assert_eq!(out.stdout_str(), Some("gone"));
        let out = runner.run(&CliSpec::new("sh", ["-c", "echo oops >&2; exit 3"])).await.unwrap();
        assert_eq!((out.status, out.stderr.as_slice()), (3, &b"oops\n"[..]));
        assert!(matches!(runner.run(&CliSpec::new("no-such-program-pill-xyz", Vec::<String>::new())).await, Err(CliError::NotFound(_))));
    }

    /// A child never inherits the hub's master key or its file, whatever
    /// the process holds.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_child_never_inherits_the_hubs_master_key() {
        std::env::set_var("PILL_MASTER_KEY_HEX", "aa".repeat(32));
        std::env::set_var("PILL_KEY_FILE", "/tmp/pill-test-key");
        let runner = SystemCommandRunner::default();
        let out = runner.run(&CliSpec::new("sh", ["-c", "printf '%s|%s' \"${PILL_MASTER_KEY_HEX:-none}\" \"${PILL_KEY_FILE:-none}\""])).await.unwrap();
        assert_eq!(out.stdout_str(), Some("none|none"));
        std::env::remove_var("PILL_MASTER_KEY_HEX");
        std::env::remove_var("PILL_KEY_FILE");
    }

    /// A CLI starts in the root, never in the folder this process runs in.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_run_starts_in_the_root() {
        let out = SystemCommandRunner::default().run(&CliSpec::new("sh", ["-c", "pwd -P"])).await.unwrap();
        assert_eq!(out.stdout_str(), Some("/\n"));
    }

    /// A CLI that ends with its input unread, and leaves a program holding
    /// it, is done: the input's writing never outlives the run.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_program_left_holding_the_input_never_holds_up_the_run() {
        let spec = CliSpec::new("sh", ["-c", "exec 3<&0; sleep 10 <&3 >/dev/null 2>&1 & exit 0"]).stdin(Zeroizing::new(vec![b'x'; 1024 * 1024])).timeout(Duration::from_secs(5));
        let began = std::time::Instant::now();
        assert!(SystemCommandRunner::default().run(&spec).await.unwrap().success());
        assert!(began.elapsed() < Duration::from_secs(4), "{:?}", began.elapsed());
    }

    /// A run whose future is dropped lets go of its input at once, whatever
    /// it left running: a program still holding it reads what the pipe had
    /// taken by then and its end, never the rest.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_dropped_run_lets_go_of_its_input() {
        const INPUT: usize = 4 * 1024 * 1024;
        let dir = std::env::temp_dir().join(format!("pill-cli-dropped-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = "exec 3<&0; (: >\"$0/up\"; sleep 1; wc -c <&3 >\"$0/part\"; mv \"$0/part\" \"$0/read\") >/dev/null 2>&1 & wait";
        let spec = CliSpec::new("sh", ["-c", script, dir.to_str().unwrap()]).stdin(Zeroizing::new(vec![b'x'; INPUT]));
        let runner = SystemCommandRunner::default();
        tokio::select! {
            ran = runner.run(&spec) => panic!("it ended on its own: {ran:?}"),
            () = async { while !dir.join("up").exists() { tokio::time::sleep(Duration::from_millis(5)).await } } => {}
        }
        let began = std::time::Instant::now();
        while !dir.join("read").exists() {
            assert!(began.elapsed() < Duration::from_secs(20), "its input never ended");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let read: usize = std::fs::read_to_string(dir.join("read")).unwrap().trim().parse().unwrap();
        assert!(read < INPUT, "{read} bytes: the input was still written after the run was dropped");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A path is taken only whole: one from the working folder, where a file
    /// is, finds nothing.
    #[cfg(unix)]
    #[test]
    fn a_relative_path_never_finds_a_program() {
        use std::os::unix::fs::PermissionsExt;
        let _alone = WORKING_FOLDER.blocking_lock();
        let dir = std::env::temp_dir().join(format!("pill-cli-relative-{}", std::process::id()));
        let file = dir.join("tools/pill-relative");
        std::fs::create_dir_all(dir.join("tools")).unwrap();
        std::fs::write(&file, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
        let runner = SystemCommandRunner::default();
        let here = std::env::current_dir().unwrap();
        std::env::set_current_dir(&dir).unwrap();
        let found = ["tools/pill-relative", "./tools/pill-relative", "tools/../tools/pill-relative"].map(|bin| (runnable(Path::new(bin)), runner.which(bin), bin));
        std::env::set_current_dir(here).unwrap();
        for (there, found, bin) in found {
            assert!(there && found.is_none(), "{bin}: {there}, {found:?}");
        }
        assert_eq!(runner.which(file.to_str().unwrap()), Some(file), "by its whole path it is");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Output read in many chunks comes back whole (the buffer grown by
    /// hand), and `which` skips every `PATH` entry that is not absolute.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn output_grows_whole_and_relative_path_entries_are_skipped() {
        let _alone = WORKING_FOLDER.lock().await;
        let runner = SystemCommandRunner::default();
        let out = runner.run(&CliSpec::new("sh", ["-c", "head -c 300000 /dev/zero"])).await.unwrap();
        assert_eq!((out.stdout.len(), out.truncated), (300_000, false));
        let (kept, cut) = read_capped(&b"abcdef"[..], 4).await.unwrap();
        assert_eq!((kept.as_slice(), cut), (&b"abcd"[..], true));
        let dir = std::env::temp_dir().join(format!("pill-cli-which-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("tools")).unwrap();
        let here = std::env::current_dir().unwrap();
        std::env::set_current_dir(&dir).unwrap();
        for file in [dir.join("pill-only-here"), dir.join("tools/pill-only-here")] {
            use std::os::unix::fs::PermissionsExt;
            std::fs::write(&file, "#!/bin/sh\n").unwrap();
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let saved = std::env::var_os("PATH");
        std::env::set_var("PATH", format!(":.:tools:./tools:{}", saved.as_ref().and_then(|p| p.to_str()).unwrap_or("/bin")));
        let found = SystemCommandRunner { extra_paths: vec!["tools".into()], ..runner.clone() }.which("pill-only-here");
        let whole = SystemCommandRunner { extra_paths: vec![dir.join("tools")], ..runner }.which("pill-only-here");
        if let Some(path) = saved {
            std::env::set_var("PATH", path);
        }
        std::env::set_current_dir(here).unwrap();
        assert_eq!(found, None, "no relative entry finds a program from the working folder");
        assert_eq!(whole, Some(dir.join("tools/pill-only-here")), "an absolute one does");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_system_runner_kills_past_its_time_and_caps_its_output() {
        let runner = SystemCommandRunner { stdout_most: 1024, ..SystemCommandRunner::default() };
        let began = std::time::Instant::now();
        let slow = runner.run(&CliSpec::new("sleep", ["5"]).timeout(Duration::from_millis(200))).await;
        assert_eq!(slow.unwrap_err(), CliError::TimedOut);
        assert!(began.elapsed() < Duration::from_secs(3), "killed, not waited for");
        let out = runner.run(&CliSpec::new("sh", ["-c", "head -c 100000 /dev/zero"])).await.unwrap();
        assert!(out.truncated && out.stdout.len() == 1024 && out.success(), "{out:?}");
    }
}
