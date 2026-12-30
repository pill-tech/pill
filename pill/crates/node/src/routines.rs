//! Routines' scripts on this node: supervised watchers and one-shot gates
//! and script actions, as the hub asks ([`HubFrame::RoutineWatchSync`],
//! [`HubFrame::RoutineScriptRun`], [`HubFrame::RoutineScriptCancel`]).
//!
//! Nothing here listens: a watcher is a long-running program the node
//! starts and supervises, and each line it prints is said to the hub over
//! the node's own connection.
//!
//! What it holds to:
//! - A program runs as itself, never through a shell: `argv` is the program
//!   and its arguments as given; an inline script is written to a folder of
//!   its own and run by its interpreter, by path.
//! - An inline script's folder is `<data>/routines/watch/<routine>/` for a
//!   watcher and `<data>/routines/runs/<run>/` for a one-shot run (mode
//!   0700, the script 0600), never a symbolic link anywhere below
//!   `<data>/routines/`. Its SHA-256 is checked against the hub's before it
//!   is written and the file on disk is read back and checked again before
//!   every start, a watcher's restarts included. The folder goes when the
//!   watcher stops or the run ends.
//! - The environment the hub resolves for a script is checked again here
//!   ([`pill_proto::validate_env_keys`]), never written to disk, and every
//!   value in it is scrubbed (`[REDACTED]`) from all a script says back.
//! - None of the node's own `PILL_*` variables (its hub's data, its key's
//!   file) reach a script. The OS does not keep Pill's data from one, on
//!   purpose: a script is the person's own program, and either OS's sandbox
//!   would break ones that work ([`crate::data_walls`] says which).
//! - Each script runs in a process group of its own. Stopped, timed out,
//!   cancelled, or ended by itself, its whole group is ended (SIGTERM, then
//!   SIGKILL after a grace), so nothing it started runs on. The node's link
//!   dropping, or the node stopping, ends them all.
//!
//! A one-shot run's trigger payload (`given`) is on its standard input,
//! which is then closed. When it is at most 16 KiB with no NUL it is also in
//! `PILL_TRIGGER_PAYLOAD`; otherwise `PILL_TRIGGER_PAYLOAD_STDIN_ONLY=1` says
//! to read standard input, so a large payload never makes the start fail
//! (`E2BIG`). Every script is also given `PILL_ROUTINE_ID`,
//! `PILL_ROUTINE_STAGE` (`watch`, `gate` or `script`) and, for a one-shot
//! run, `PILL_RUN_ID`.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use pill_proto::wire::{
    NodeFrame, RoutineScriptResultFrame, RoutineScriptRun, RoutineScriptStage, RoutineWatchEventFrame, RoutineWatchSpec, RoutineWatchStateFrame,
};
use pill_proto::{
    GateEvaluation, NodeId, RoutineId, RoutineScript, RoutineWatchReport, RunId, DEBOUNCE_MAX_MS, DEBOUNCE_MIN_MS, ROUTINE_ERROR_MAX, ROUTINE_PAYLOAD_MAX,
    WATCH_CRASH_FAILURES, WATCH_CRASH_WINDOW_MS,
};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::Child;
use tokio::sync::{Semaphore, watch};
use tokio::time::Instant;

use crate::node::now_ms;
use crate::process::{AsyncProcessTree, LaunchSpec, ProcessTree, StdioSpec, Tree};
use crate::tasks::AbortOnDrop;
use pill_platform::process::os::{self, Signal};
use pill_trigger_engine::Batch;

/// Integrations' triggers for routines, run in place of a watcher's script
/// (`integration_triggers.rs`): a stream or a cursor poll, and the store of
/// their cursors and seen items.
#[path = "integration_triggers.rs"]
pub mod integration_triggers;

/// Where a frame for the hub goes.
pub type Emit = Arc<dyn Fn(NodeFrame) + Send + Sync>;

/// What a scrubbed secret reads as.
pub const REDACTED: &str = "[REDACTED]";
/// Values shorter than this are not scrubbed: they would cut up ordinary
/// text (and JSON) everywhere they happen to appear.
pub const REDACT_MIN: usize = 4;
/// The most watchers a node runs at once.
pub const MAX_WATCHERS: usize = 64;
/// The longest [`RoutineSupervisor::stop_all`] waits for runs to end unless
/// told otherwise (`RoutineConfig::stop_wait`).
pub const STOP_ALL_WAIT_MAX: Duration = Duration::from_secs(3);
/// The most one-shot runs a node runs at once; more wait their turn.
pub const MAX_RUNS: usize = 16;
/// A one-shot run's timeout is held to this range.
pub const RUN_TIMEOUT_MIN_MS: u64 = 1_000;
pub const RUN_TIMEOUT_MAX_MS: u64 = 600_000;
/// The largest payload also put in `PILL_TRIGGER_PAYLOAD`.
pub const PAYLOAD_ENV_MAX: usize = 16_384;
/// How much of a watcher's stderr is kept for its error: the last bytes.
pub const STDERR_TAIL: usize = ROUTINE_ERROR_MAX;

pub const ENV_ROUTINE_ID: &str = "PILL_ROUTINE_ID";
pub const ENV_ROUTINE_STAGE: &str = "PILL_ROUTINE_STAGE";
pub const ENV_RUN_ID: &str = "PILL_RUN_ID";
pub const ENV_TRIGGER_PAYLOAD: &str = "PILL_TRIGGER_PAYLOAD";
pub const ENV_TRIGGER_PAYLOAD_STDIN_ONLY: &str = "PILL_TRIGGER_PAYLOAD_STDIN_ONLY";
/// For a gate that filters an integration's call (`integration_poll`):
/// the integration and the profile its `given` came from.
pub const ENV_INTEGRATION_ID: &str = "PILL_INTEGRATION_ID";
pub const ENV_INTEGRATION_PROFILE_ID: &str = "PILL_INTEGRATION_PROFILE_ID";

/// The folders under `<data>/routines/`.
const WATCH_DIR: &str = "watch";
const RUNS_DIR: &str = "runs";

// ------------------------------------------------------------------ config

/// How the supervisor times things; the defaults are the product's, tests
/// make them short.
#[derive(Clone)]
pub struct RoutineConfig {
    /// How long a group has after its SIGTERM before its SIGKILL.
    pub grace: Duration,
    /// A watcher that ran this long before it failed starts its count of
    /// failures (and its backoff) again from nothing.
    pub stable_after: Duration,
    /// This many failures within `crash_window` and a watcher is not
    /// started again until its routine changes.
    pub crash_failures: u32,
    pub crash_window: Duration,
    /// The wait before a failed watcher's `attempt`th restart (from 1).
    pub backoff: Arc<dyn Fn(u32) -> Duration + Send + Sync>,
    /// The least a debounce may be; the most is [`DEBOUNCE_MAX_MS`].
    pub debounce_min: Duration,
    /// The least a one-shot run's timeout may be.
    pub timeout_min: Duration,
    pub max_watchers: usize,
    pub max_runs: usize,
    /// How long, after a script's leader has ended, its output is still
    /// read while something else holds its pipes open.
    pub pipe_grace: Duration,
    /// How long a script killed with SIGKILL is waited on to be reaped
    /// before it is let go to the runtime's reaper.
    pub reap_wait: Duration,
    /// How long [`RoutineSupervisor::stop_all`] waits for runs to end
    /// before it sweeps; none: twice `grace` and two seconds, at most
    /// [`STOP_ALL_WAIT_MAX`].
    pub stop_wait: Option<Duration>,
    /// The least an integration trigger's poll waits between runs, whatever
    /// it is sent ([`pill_proto::TRIGGER_POLL_LEAST_SECS`]).
    pub poll_least: Duration,
}

impl Default for RoutineConfig {
    fn default() -> Self {
        Self {
            grace: Duration::from_secs(2),
            stable_after: Duration::from_secs(60),
            crash_failures: WATCH_CRASH_FAILURES,
            crash_window: Duration::from_millis(WATCH_CRASH_WINDOW_MS as u64),
            backoff: Arc::new(|attempt| Duration::from_millis(pill_proto::watch_backoff(attempt) as u64)),
            debounce_min: Duration::from_millis(DEBOUNCE_MIN_MS),
            timeout_min: Duration::from_millis(RUN_TIMEOUT_MIN_MS),
            max_watchers: MAX_WATCHERS,
            max_runs: MAX_RUNS,
            pipe_grace: Duration::from_secs(1),
            reap_wait: Duration::from_secs(2),
            stop_wait: None,
            poll_least: Duration::from_secs(pill_proto::TRIGGER_POLL_LEAST_SECS),
        }
    }
}

impl std::fmt::Debug for RoutineConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RoutineConfig")
            .field("grace", &self.grace)
            .field("stable_after", &self.stable_after)
            .field("crash_failures", &self.crash_failures)
            .field("crash_window", &self.crash_window)
            .field("debounce_min", &self.debounce_min)
            .field("timeout_min", &self.timeout_min)
            .field("max_watchers", &self.max_watchers)
            .field("max_runs", &self.max_runs)
            .field("pipe_grace", &self.pipe_grace)
            .field("reap_wait", &self.reap_wait)
            .field("stop_wait", &self.stop_wait)
            .field("poll_least", &self.poll_least)
            .finish_non_exhaustive()
    }
}

// --------------------------------------------------------------- redaction

/// Scrubs every secret a script was given from what it says.
#[derive(Clone, Debug, Default)]
pub struct Redactor {
    /// Longest first, so a secret that holds another is scrubbed whole.
    needles: Vec<String>,
    longest: usize,
}

impl Redactor {
    /// From an environment's values: each as it is, as it reads inside a
    /// JSON string when that differs, and each line of one that has
    /// several. None shorter than [`REDACT_MIN`].
    pub fn from_env(env: &BTreeMap<String, String>) -> Self {
        Self::new(env.values().map(String::as_str))
    }

    pub fn new<'a>(values: impl IntoIterator<Item = &'a str>) -> Self {
        let mut needles: Vec<String> = Vec::new();
        for value in values {
            needles.push(value.to_owned());
            if let Ok(quoted) = serde_json::to_string(value) {
                let inner = &quoted[1..quoted.len() - 1];
                if inner != value {
                    needles.push(inner.to_owned());
                }
            }
            if value.contains('\n') {
                needles.extend(value.lines().map(str::to_owned));
            }
        }
        needles.retain(|n| n.len() >= REDACT_MIN);
        needles.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
        needles.dedup();
        let longest = needles.first().map_or(0, String::len);
        Self { needles, longest }
    }

    /// Whether it scrubs nothing.
    pub fn is_empty(&self) -> bool {
        self.needles.is_empty()
    }

    /// Every text it scrubs, the longest first.
    pub(crate) fn needles(&self) -> &[String] {
        &self.needles
    }

    /// How many bytes beyond a cut to keep before scrubbing, so a secret
    /// that straddles the cut is still found whole.
    pub fn slack(&self) -> usize {
        self.longest + 8
    }

    /// `text` with every secret in it replaced by [`REDACTED`], in one pass
    /// from the start: what was put in is never read again.
    pub fn redact(&self, text: &str) -> String {
        self.redact_cut(text, false, false)
    }

    /// As [`Redactor::redact`], for text cut out of something longer: at a
    /// `front` cut it may begin with the end of a secret, at a `back` cut
    /// end with the start of one. Those pieces are scrubbed too.
    pub fn redact_cut(&self, text: &str, front: bool, back: bool) -> String {
        if self.needles.is_empty() {
            return text.to_owned();
        }
        let bytes = text.as_bytes();
        let mut out = String::with_capacity(text.len());
        let mut at = 0;
        if front {
            // The longest end of a secret the text begins with.
            let mut piece = 0;
            for needle in &self.needles {
                if let Some(end) = needle.char_indices().skip(1).map(|(i, _)| &needle[i..]).find(|end| text.starts_with(end)) {
                    piece = piece.max(end.len());
                }
            }
            if piece > 0 {
                out.push_str(REDACTED);
                at = piece;
            }
        }
        'outer: while at < text.len() {
            for needle in &self.needles {
                if bytes[at..].starts_with(needle.as_bytes()) {
                    out.push_str(REDACTED);
                    at += needle.len();
                    continue 'outer;
                }
            }
            if back {
                let rest = &text[at..];
                if rest.len() < self.longest && self.needles.iter().any(|needle| needle.len() > rest.len() && needle.starts_with(rest)) {
                    out.push_str(REDACTED);
                    break;
                }
            }
            let c = text[at..].chars().next().expect("a character at a boundary");
            out.push(c);
            at += c.len_utf8();
        }
        out
    }

    /// Bytes as text, scrubbed, then cut to `max` at a character boundary.
    /// `back`: the bytes were cut from a longer stream.
    pub fn bounded(&self, bytes: &[u8], max: usize, back: bool) -> String {
        let text = decode_cut(bytes, false, back);
        let scrubbed = self.redact_cut(&text, false, back);
        pill_proto::truncate_utf8(&scrubbed, max).0.to_owned()
    }
}

// ------------------------------------------------------------- the folders

/// Bytes as text, a character cut in two at a cut left out rather than
/// read as a stand-in: so what remains of a secret is matched as itself.
pub(crate) fn decode_cut(bytes: &[u8], front: bool, back: bool) -> String {
    let mut bytes = bytes;
    if front {
        let skip = bytes.iter().take(3).take_while(|b| (**b & 0b1100_0000) == 0b1000_0000).count();
        bytes = &bytes[skip..];
    }
    if back {
        bytes = &bytes[..bytes.len() - incomplete_tail(bytes)];
    }
    String::from_utf8_lossy(bytes).into_owned()
}

/// How many bytes at the end of `bytes` are the start of a character cut
/// off before its end, whatever comes before them.
fn incomplete_tail(bytes: &[u8]) -> usize {
    for back in 1..=bytes.len().min(4) {
        let byte = bytes[bytes.len() - back];
        if byte & 0b1100_0000 == 0b1000_0000 {
            continue;
        }
        let needs = match byte {
            0b1100_0000..=0b1101_1111 => 2,
            0b1110_0000..=0b1110_1111 => 3,
            0b1111_0000..=0b1111_0111 => 4,
            _ => 1,
        };
        return if needs > back { back } else { 0 };
    }
    0
}

#[cfg(unix)]
fn user() -> u32 {
    crate::process::user()
}

/// What a check of a folder or file as this user's alone says off Unix:
/// refused, for now. Until the Windows owner-only checks land (Phase 1
/// PrivateStorage), a script is never written or run on a check that
/// could not be made (fail closed).
#[cfg(not(unix))]
pub(crate) fn not_private_here(path: &Path) -> String {
    format!("{} cannot be checked as this user's alone on this system yet, so it is not used", path.display())
}

/// One folder below `<data>/routines/` that only this user may enter:
/// made 0700 if it is not there; refused if it is a symbolic link, not a
/// folder, or someone else's.
#[cfg(not(unix))]
fn private_dir(path: &Path) -> Result<(), String> {
    Err(not_private_here(path))
}

#[cfg(unix)]
fn private_dir(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
    let meta = match std::fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            match std::fs::DirBuilder::new().mode(0o700).create(path) {
                Ok(()) => {}
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(err) => return Err(format!("could not make {}: {err}", path.display())),
            }
            std::fs::symlink_metadata(path).map_err(|err| format!("{}: {err}", path.display()))?
        }
        Err(err) => return Err(format!("{}: {err}", path.display())),
    };
    if meta.file_type().is_symlink() {
        return Err(format!("{} is a symbolic link: a routine's script is never run through one", path.display()));
    }
    if !meta.is_dir() {
        return Err(format!("{} is not a folder", path.display()));
    }
    if meta.uid() != user() {
        return Err(format!("{} belongs to another user", path.display()));
    }
    if meta.mode() & 0o777 != 0o700 {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).map_err(|err| format!("{}: {err}", path.display()))?;
    }
    Ok(())
}

/// A routine's or a run's own folder, `<root>/<kind>/<id>/`, with every
/// folder on the way checked ([`private_dir`]).
pub fn entity_dir(root: &Path, kind: &str, id: &str) -> Result<PathBuf, String> {
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err(format!("`{id}` cannot name a folder"));
    }
    private_dir(root)?;
    let kind_dir = root.join(kind);
    private_dir(&kind_dir)?;
    let dir = kind_dir.join(id);
    private_dir(&dir)?;
    Ok(dir)
}

/// The name an inline script is written under: `script.` and the
/// extension its interpreter expects.
pub fn script_file_name(interpreter: &str) -> String {
    let name = interpreter.rsplit('/').next().unwrap_or(interpreter);
    let ext = match name {
        "bash" | "sh" | "zsh" | "dash" | "ksh" => "sh",
        "python" | "python3" => "py",
        "node" => "js",
        // Both run TypeScript and JavaScript alike from a `.ts` file.
        "bun" | "deno" => "ts",
        "ruby" => "rb",
        "perl" => "pl",
        _ if name.starts_with("python") => "py",
        _ => "txt",
    };
    format!("script.{ext}")
}

#[cfg_attr(not(unix), allow(dead_code))]
fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// Writes an inline script into `dir`, once its text is known to be what
/// the hub hashed: a new file (0600, synced) renamed into place. Returns
/// its path and SHA-256.
#[cfg(not(unix))]
pub fn materialize_inline(dir: &Path, _script: &RoutineScript, _expected: Option<&str>) -> Result<(PathBuf, String), String> {
    Err(not_private_here(dir))
}

/// Writes an inline script (see the other OS's form above).
#[cfg(unix)]
pub fn materialize_inline(dir: &Path, script: &RoutineScript, expected: Option<&str>) -> Result<(PathBuf, String), String> {
    use std::io::Write;
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let RoutineScript::Inline { interpreter, content } = script else {
        return Err("only an inline script is written".into());
    };
    let sha = sha256_hex(content.as_bytes());
    if let Some(expected) = expected
        && !expected.eq_ignore_ascii_case(&sha)
    {
        return Err("the script's text does not match its SHA-256: it is not run".into());
    }
    let path = dir.join(script_file_name(interpreter));
    match std::fs::symlink_metadata(&path) {
        Ok(meta) if meta.file_type().is_symlink() => return Err(format!("{} is a symbolic link: refused", path.display())),
        Ok(meta) if !meta.is_file() => return Err(format!("{} is not a file", path.display())),
        _ => {}
    }
    let temp = dir.join(format!(".script.{}.tmp", uuid::Uuid::new_v4().simple()));
    let written = (|| -> std::io::Result<()> {
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).custom_flags(libc::O_NOFOLLOW).open(&temp)?;
        file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        file.write_all(content.as_bytes())?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&temp, &path)?;
        if let Ok(folder) = std::fs::File::open(dir) {
            let _ = folder.sync_all();
        }
        Ok(())
    })();
    if let Err(err) = written {
        let _ = std::fs::remove_file(&temp);
        return Err(format!("the script could not be written: {err}"));
    }
    Ok((path, sha))
}

/// Reads a written script back and checks it before it is run: no folder
/// from `root` down to it a symbolic link, the file this user's, 0600, a
/// plain file, and its SHA-256 still `expected`.
#[cfg(not(unix))]
pub fn verify_on_disk(_root: &Path, path: &Path, _expected: &str) -> Result<(), String> {
    Err(not_private_here(path))
}

/// Reads a written script back and checks it (see the other OS's form).
#[cfg(unix)]
pub fn verify_on_disk(root: &Path, path: &Path, expected: &str) -> Result<(), String> {
    use std::io::Read;
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
    let below = path.strip_prefix(root).map_err(|_| format!("{} is not in the routines' folder", path.display()))?;
    let mut at = root.to_path_buf();
    let check_dir = |dir: &Path| -> Result<(), String> {
        let meta = std::fs::symlink_metadata(dir).map_err(|err| format!("{}: {err}", dir.display()))?;
        if meta.file_type().is_symlink() || !meta.is_dir() || meta.uid() != user() {
            return Err(format!("{} is not this node's own folder: the script is not run", dir.display()));
        }
        Ok(())
    };
    check_dir(&at)?;
    let parts: Vec<_> = below.components().collect();
    for part in &parts[..parts.len().saturating_sub(1)] {
        at.push(part);
        check_dir(&at)?;
    }
    let meta = std::fs::symlink_metadata(path).map_err(|err| format!("the script is gone: {err}"))?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err("the script is not a plain file: it is not run".into());
    }
    if meta.uid() != user() || meta.mode() & 0o077 != 0 {
        return Err("the script's file was changed (owner or mode): it is not run".into());
    }
    let mut file = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(path).map_err(|err| format!("the script could not be read: {err}"))?;
    let mut bytes = Vec::new();
    file.by_ref().take(pill_proto::ROUTINE_SCRIPT_MAX as u64 + 1).read_to_end(&mut bytes).map_err(|err| format!("the script could not be read: {err}"))?;
    if !expected.eq_ignore_ascii_case(&sha256_hex(&bytes)) {
        return Err("the script on disk no longer matches its SHA-256: it is not run".into());
    }
    Ok(())
}

/// Removes a folder of the node's own below `root`, never through a link.
pub(crate) fn remove_dir(root: &Path, dir: &Path) {
    let Ok(below) = dir.strip_prefix(root) else {
        return;
    };
    let mut at = root.to_path_buf();
    for part in below.components() {
        match std::fs::symlink_metadata(&at) {
            Ok(meta) if meta.file_type().is_symlink() => {
                tracing::warn!(path = %at.display(), "a routine's folder is under a symbolic link: left as it is");
                return;
            }
            Ok(_) => {}
            Err(_) => return,
        }
        at.push(part);
    }
    match std::fs::symlink_metadata(dir) {
        Ok(meta) if meta.file_type().is_symlink() => {
            let _ = std::fs::remove_file(dir);
        }
        Ok(_) => {
            if let Err(err) = std::fs::remove_dir_all(dir) {
                tracing::warn!(path = %dir.display(), error = %err, "a routine's folder could not be removed");
            }
        }
        Err(_) => {}
    }
}

// ------------------------------------------------------------- the program

/// How a script is started, once its folder is ready.
#[derive(Clone, Debug)]
enum Launch {
    Argv { program: String, args: Vec<String>, cwd: PathBuf },
    Inline { interpreter: String, path: PathBuf, sha: String },
}

/// The working folder an `argv` script names: `~/` is the person's home;
/// anything else must be an absolute path.
fn resolve_cwd(cwd: &str) -> Result<PathBuf, String> {
    let path = crate::sessions::expand(cwd);
    if !path.is_absolute() {
        return Err(format!("a script's folder is an absolute path or starts with ~/, not `{cwd}`"));
    }
    Ok(path)
}

/// The environment a script is given beside the node's own: the hub's
/// values (their names checked), then the routine's own variables.
fn script_env(routine: &RoutineId, stage: &str, run: Option<&RunId>, env: &BTreeMap<String, String>, given: Option<&str>) -> Result<Vec<(String, String)>, String> {
    let keys: Vec<String> = env.keys().cloned().collect();
    // The same names the record refuses (`PILL_` among them, which the
    // node sets below), refused again here.
    pill_proto::validate_env_keys(&keys)?;
    if env.values().any(|value| value.contains('\0')) {
        return Err("an environment value holds a NUL".into());
    }
    let mut all: Vec<(String, String)> = env.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    all.push((ENV_ROUTINE_ID.into(), routine.to_string()));
    all.push((ENV_ROUTINE_STAGE.into(), stage.into()));
    if let Some(run) = run {
        all.push((ENV_RUN_ID.into(), run.to_string()));
    }
    if let Some(given) = given {
        if given.len() <= PAYLOAD_ENV_MAX && !given.contains('\0') {
            all.push((ENV_TRIGGER_PAYLOAD.into(), given.to_owned()));
        } else {
            all.push((ENV_TRIGGER_PAYLOAD_STDIN_ONLY.into(), "1".into()));
        }
    }
    Ok(all)
}

fn stage_name(stage: &RoutineScriptStage) -> &'static str {
    match stage {
        RoutineScriptStage::Gate { .. } => "gate",
        RoutineScriptStage::Script => "script",
    }
}

/// Makes a script's folder and, for an inline one, writes it.
fn stage_files(root: &Path, kind: &str, id: &str, script: &RoutineScript, expected: Option<&str>) -> Result<(PathBuf, Launch), String> {
    script.validate()?;
    let dir = entity_dir(root, kind, id)?;
    let launch = match script {
        RoutineScript::Argv { program, args, cwd } => {
            cwd.as_deref().map(resolve_cwd).transpose().map(|cwd| Launch::Argv { program: program.clone(), args: args.clone(), cwd: cwd.unwrap_or_else(|| dir.clone()) })
        }
        RoutineScript::Inline { interpreter, .. } => {
            materialize_inline(&dir, script, expected).map(|(path, sha)| Launch::Inline { interpreter: interpreter.clone(), path, sha })
        }
    };
    match launch {
        Ok(launch) => Ok((dir, launch)),
        Err(err) => {
            remove_dir(root, &dir);
            Err(err)
        }
    }
}

/// What one start of a script launches: an inline script's file checked
/// again first. Started ([`crate::process::spawn_tree`]) as a tree of its
/// own, its group (Unix) or Job (Windows) ended with it, and if it is ever
/// dropped.
fn command(root: &Path, launch: &Launch, dir: &Path, env: &[(String, String)], stdin: StdioSpec) -> Result<LaunchSpec, String> {
    let spec = match launch {
        Launch::Argv { program, args, cwd } => {
            if !cwd.is_dir() {
                return Err(format!("the script's folder {} is not there", cwd.display()));
            }
            LaunchSpec::new(program).args(args).current_dir(cwd)
        }
        Launch::Inline { interpreter, path, sha } => {
            verify_on_disk(root, path, sha)?;
            LaunchSpec::new(interpreter).arg(path).current_dir(dir)
        }
    };
    // The node's own variables taken out first: what the script is given is
    // set after.
    let spec = crate::data_walls::own_env().into_iter().fold(spec, LaunchSpec::env_remove);
    Ok(spec.envs(env.iter().map(|(k, v)| (k, v))).stdin(stdin).stdout(StdioSpec::Piped).stderr(StdioSpec::Piped))
}

/// Starts one script's [`command`].
fn start(root: &Path, launch: &Launch, dir: &Path, env: &[(String, String)], stdin: StdioSpec) -> Result<Tree, String> {
    let spec = command(root, launch, dir, env, stdin)?;
    crate::process::spawn_tree(spec).map_err(|err| format!("could not start {}: {err}", program_of(launch)))
}

fn program_of(launch: &Launch) -> &str {
    match launch {
        Launch::Argv { program, .. } => program,
        Launch::Inline { interpreter, .. } => interpreter,
    }
}

// ---------------------------------------------------------- process groups

fn signal_group(group: i32, signal: Signal) {
    // A group this node started.
    if let Ok(group) = u32::try_from(group)
        && group > 1
    {
        let _ = os::signal_group(group, signal);
    }
}

/// Whether anything is left in a process group (Unix; never on Windows,
/// which has none).
pub fn group_alive(group: i32) -> bool {
    u32::try_from(group).is_ok_and(os::group_exists)
}

/// Ends what is left of a group whose leader has ended and been reaped:
/// SIGTERM, a grace, then SIGKILL. For a caller still holding a tokio
/// child and its group (a gate's stream, a grant's run); a [`Tree`] does
/// this itself ([`AsyncProcessTree::finish`]), with no pid-reuse window.
/// Unix only: off Unix there are no groups ([`group_alive`] is `false`),
/// so this does nothing.
pub(crate) async fn end_leftovers(group: i32, grace: Duration) {
    if !group_alive(group) {
        return;
    }
    signal_group(group, Signal::Terminate);
    let by = Instant::now() + grace;
    while group_alive(group) && Instant::now() < by {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    if group_alive(group) {
        signal_group(group, Signal::Kill);
    }
}

/// Ends a script and its whole tree: asked to end (SIGTERM to its group),
/// up to `grace` for it and everything it started to end, then what is left
/// killed; the script is always reaped.
pub async fn terminate_process_group(tree: &mut Tree, grace: Duration) {
    terminate_tree_within(tree, grace, Duration::from_secs(2)).await;
}

/// As [`terminate_process_group`]: after the kill the script is waited on
/// for `reap` at most. One stuck in the kernel is then let go (reaped once
/// it ends, after the tree is dropped), so no stop ever hangs on it.
pub async fn terminate_tree_within(tree: &mut Tree, grace: Duration, reap: Duration) {
    if let Err(err) = tree.terminate_within(grace, reap).await {
        tracing::warn!(pid = tree.id(), %err, "a routine's script did not end after it was killed: let go to the reaper");
    }
}

/// [`terminate_tree_within`] for a caller still holding a tokio child and
/// the group it leads (a gate's stream, a grant's run, wacli).
///
/// Off Unix there are no process groups, so `group` is passed over and the
/// child itself is ended (`start_kill`), never left running on a signal
/// that cannot be sent.
pub async fn terminate_process_group_within(child: &mut Child, group: Option<i32>, grace: Duration, reap: Duration) {
    #[cfg(unix)]
    let group = group.filter(|g| *g > 0);
    #[cfg(not(unix))]
    let group: Option<i32> = {
        let _ = group;
        None
    };
    match group {
        Some(group) => signal_group(group, Signal::Terminate),
        None => {
            let _ = child.start_kill();
        }
    }
    let by = Instant::now() + grace;
    let exited = tokio::time::timeout_at(by, child.wait()).await.is_ok();
    if let Some(group) = group {
        while group_alive(group) && Instant::now() < by {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        // Only a group that is still there: once it is gone its id may be
        // another's.
        if group_alive(group) {
            signal_group(group, Signal::Kill);
        }
    } else if !exited {
        let _ = child.start_kill();
    }
    if !exited && tokio::time::timeout(reap, child.wait()).await.is_err() {
        tracing::warn!(pid = ?child.id(), "a routine's script did not end after SIGKILL: let go to the reaper");
    }
}

// ----------------------------------------------------------------- reading

/// Reads lines of at most `cap` bytes from a stream, whatever their length:
/// the rest of a longer line is read and let go up to its newline, so
/// memory stays bounded. Safe to cancel between calls (what it has read of
/// a line is kept in it).
pub struct LineReader<R> {
    reader: BufReader<R>,
    line: Vec<u8>,
    cut: bool,
    cap: usize,
    done: bool,
}

impl<R: AsyncRead + Unpin> LineReader<R> {
    pub fn new(reader: R, cap: usize) -> Self {
        Self { reader: BufReader::with_capacity(16 * 1024, reader), line: Vec::new(), cut: false, cap, done: false }
    }

    /// The next line without its newline, and whether it was cut; None at
    /// the end.
    pub async fn next_line(&mut self) -> std::io::Result<Option<(Vec<u8>, bool)>> {
        loop {
            if self.done {
                return Ok(None);
            }
            let buf = self.reader.fill_buf().await?;
            if buf.is_empty() {
                self.done = true;
                if self.line.is_empty() && !self.cut {
                    return Ok(None);
                }
                return Ok(Some(self.take()));
            }
            let (upto, newline) = match memchr::memchr(b'\n', buf) {
                Some(at) => (at, true),
                None => (buf.len(), false),
            };
            let room = self.cap.saturating_sub(self.line.len());
            self.line.extend_from_slice(&buf[..upto.min(room)]);
            self.cut |= upto > room;
            self.reader.consume(upto + usize::from(newline));
            if newline {
                return Ok(Some(self.take()));
            }
        }
    }

    fn take(&mut self) -> (Vec<u8>, bool) {
        let cut = std::mem::take(&mut self.cut);
        (std::mem::take(&mut self.line), cut)
    }
}

/// The start of a stream: its first bytes, and whether there was more.
#[derive(Default)]
struct Head {
    bytes: Vec<u8>,
    more: bool,
}

/// Reads a stream to its end, keeping its first `keep` bytes in `into` as
/// they come: what was read stays there even if the reading is given up.
async fn capture<R: AsyncRead + Unpin>(mut from: R, keep: usize, into: Arc<Mutex<Head>>) {
    let mut buf = vec![0u8; 16 * 1024];
    loop {
        match from.read(&mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                let mut held = into.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let room = keep.saturating_sub(held.bytes.len());
                held.bytes.extend_from_slice(&buf[..n.min(room)]);
                held.more |= n > room;
            }
        }
    }
}

/// The end of a stream: its last bytes, and whether its start was let go.
#[derive(Default)]
struct Tail {
    bytes: Vec<u8>,
    cut: bool,
}

/// Reads a stream to its end, keeping its last `keep` bytes in `into`.
async fn tail<R: AsyncRead + Unpin>(mut from: R, keep: usize, into: Arc<Mutex<Tail>>) {
    let mut buf = vec![0u8; 8 * 1024];
    loop {
        match from.read(&mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                let mut held = into.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                held.bytes.extend_from_slice(&buf[..n]);
                if held.bytes.len() > keep * 2 {
                    let cut = held.bytes.len() - keep;
                    held.bytes.drain(..cut);
                    held.cut = true;
                }
            }
        }
    }
}

/// The last `max` bytes of scrubbed text, at a character boundary.
fn last_bytes(text: &str, max: usize) -> &str {
    if text.len() <= max {
        return text;
    }
    let mut at = text.len() - max;
    while !text.is_char_boundary(at) {
        at += 1;
    }
    &text[at..]
}

// --------------------------------------------------------------- supervisor

/// How a watcher or a run is told to stop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct StopHow {
    /// Say it stopped (the link is up and the hub asked).
    report: bool,
}

async fn wait_stop(stop: &mut watch::Receiver<Option<StopHow>>) -> StopHow {
    loop {
        if let Some(how) = *stop.borrow_and_update() {
            return how;
        }
        if stop.changed().await.is_err() {
            // Nobody can stop it any more: it runs until it ends.
            std::future::pending::<()>().await;
        }
    }
}

struct Watcher {
    key: String,
    stop: watch::Sender<Option<StopHow>>,
    task: tokio::task::JoinHandle<()>,
    pid: Arc<AtomicU32>,
}

enum Slot {
    Running(Watcher),
    /// Not started: its spec was refused (said once, not again while it is
    /// the same) or the node ran as many watchers as it may (tried again at
    /// the next sync).
    Refused { key: String, limit: bool },
}

impl Slot {
    fn key(&self) -> &str {
        match self {
            Slot::Running(watcher) => &watcher.key,
            Slot::Refused { key, .. } => key,
        }
    }
}

#[derive(Default)]
struct Watchers {
    /// The newest sync or stop applied: one issued before it is stale.
    applied: u64,
    by_routine: HashMap<RoutineId, Slot>,
}

/// The node's triggers' state, and what is still to be taken over in it.
#[derive(Default)]
struct TriggersKept {
    store: Option<Arc<integration_triggers::TriggerStore>>,
    /// The triggers that go on from another's
    /// ([`integration_triggers::adopt`]), for as long as no store opened:
    /// taken over as it does, before anything reads it.
    owed: Vec<(RoutineId, pill_proto::wire::IntegrationTriggerRun)>,
}

struct Inner {
    root: PathBuf,
    /// The node's data folder: where integrations and their triggers'
    /// state are kept.
    data: PathBuf,
    /// The triggers' state, opened when a trigger first runs.
    trigger_store: Mutex<TriggersKept>,
    /// Where integrations' MCP servers are hosted, for triggers that call
    /// one's tool ([`RoutineSupervisor::set_mcp_host`]).
    mcp_host: OnceLock<Arc<crate::mcp_host::McpHost>>,
    node: NodeId,
    config: RoutineConfig,
    issued: AtomicU64,
    /// Hub sessions, numbered from 1; the one open now (0: none); the
    /// newest that has sent a sync.
    sessions: AtomicU64,
    open_session: AtomicU64,
    newest_sync_session: AtomicU64,
    /// The last watcher instance given out ([`RoutineSupervisor::next_instance`]).
    last_instance: AtomicU64,
    watchers: tokio::sync::Mutex<Watchers>,
    runs: Mutex<HashMap<RunId, watch::Sender<Option<StopHow>>>>,
    slots: Arc<Semaphore>,
}

/// Runs routines' scripts on this node: see the module's words.
#[derive(Clone)]
pub struct RoutineSupervisor {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for RoutineSupervisor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RoutineSupervisor").field("root", &self.inner.root).finish_non_exhaustive()
    }
}

/// A watcher's restart key: changes when anything it runs with changes. A
/// hash, so no secret is held in it.
fn restart_key(spec: &RoutineWatchSpec) -> String {
    let mut hasher = Sha256::new();
    let parts = [
        spec.fingerprint.as_str(),
        &spec.script.fingerprint(),
        spec.content_sha256.as_deref().unwrap_or("-"),
        &spec.debounce_ms.to_string(),
        if spec.coalesce { "1" } else { "0" },
        &spec.restart_nonce.to_string(),
        &spec.integration.as_ref().map(pill_proto::wire::IntegrationTriggerRun::restarts_on).unwrap_or_default(),
    ];
    for part in parts {
        hasher.update((part.len() as u64).to_le_bytes());
        hasher.update(part.as_bytes());
    }
    for (key, value) in &spec.env {
        hasher.update((key.len() as u64).to_le_bytes());
        hasher.update(key.as_bytes());
        hasher.update((value.len() as u64).to_le_bytes());
        hasher.update(value.as_bytes());
    }
    hasher.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// What one instance of a routine's watcher says to the hub.
#[derive(Clone)]
struct Says {
    emit: Emit,
    routine: RoutineId,
    fingerprint: String,
    instance: u64,
}

impl Says {
    fn state(&self, report: RoutineWatchReport, pid: Option<u32>, parked: bool) {
        self.state_of(report, pid, parked, false);
    }

    /// As [`Says::state`], saying whether it was refused for want of room
    /// on this node (`capacity_limit`): no failure of the watcher's own.
    fn state_of(&self, report: RoutineWatchReport, pid: Option<u32>, parked: bool, capacity_limit: bool) {
        (self.emit)(NodeFrame::RoutineWatchState(RoutineWatchStateFrame {
            routine: self.routine.clone(),
            fingerprint: self.fingerprint.clone(),
            instance: self.instance,
            report,
            parked,
            capacity_limit,
            pid,
            at: now_ms(),
        }));
    }

    fn event(&self, seq: u64, payloads: Vec<String>, dropped: u32) {
        (self.emit)(NodeFrame::RoutineWatchEvent(RoutineWatchEventFrame {
            routine: self.routine.clone(),
            fingerprint: self.fingerprint.clone(),
            instance: self.instance,
            seq,
            at: now_ms(),
            payloads,
            dropped,
        }));
    }
}

/// The words of a watcher parked after repeated crashes: the notice first,
/// so cutting the error to its bound never cuts it off.
pub use pill_trigger_engine::PARKED_NOTICE;

fn error_text(text: &str) -> String {
    pill_proto::truncate_utf8(text, ROUTINE_ERROR_MAX).0.to_owned()
}

impl RoutineSupervisor {
    /// The supervisor of a node whose folder is `data`, as the product runs.
    pub fn new(data: &Path, node: NodeId) -> Self {
        Self::with_config(data, node, RoutineConfig::default())
    }

    /// As [`RoutineSupervisor::new`], timed as `config` says. What an
    /// earlier run of the node left in `<data>/routines/` is removed: none
    /// of it runs now.
    pub fn with_config(data: &Path, node: NodeId, config: RoutineConfig) -> Self {
        let data = std::path::absolute(data).unwrap_or_else(|_| data.to_path_buf());
        let root = data.join("routines");
        for kind in [RUNS_DIR, WATCH_DIR] {
            remove_dir(&root, &root.join(kind));
        }
        let slots = Arc::new(Semaphore::new(config.max_runs.max(1)));
        Self {
            inner: Arc::new(Inner {
                root,
                data,
                trigger_store: Mutex::default(),
                mcp_host: OnceLock::new(),
                node,
                config,
                issued: AtomicU64::new(0),
                sessions: AtomicU64::new(0),
                open_session: AtomicU64::new(0),
                newest_sync_session: AtomicU64::new(0),
                last_instance: AtomicU64::new(0),
                watchers: tokio::sync::Mutex::new(Watchers::default()),
                runs: Mutex::new(HashMap::new()),
                slots,
            }),
        }
    }

    /// Forgets, now and every hour, what triggers keep past what their
    /// integration's retention gives it
    /// ([`integration_triggers::TriggerStore::forget_stale`]): one whose
    /// routine was stopped keeps nothing past it either. Ends with the node.
    pub fn spawn_trigger_retention(&self) {
        // Outside a runtime nothing runs, triggers neither.
        let Ok(runtime) = tokio::runtime::Handle::try_current() else { return };
        let inner = Arc::downgrade(&self.inner);
        runtime.spawn(async move {
            let mut every = tokio::time::interval(Duration::from_secs(60 * 60));
            every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                every.tick().await;
                let Some(inner) = inner.upgrade() else { return };
                let done = tokio::task::spawn_blocking(move || {
                    // Nothing was ever kept: no store is made for it.
                    if !integration_triggers::TriggerStore::path(&inner.data).exists() {
                        return Ok(0);
                    }
                    inner.trigger_store()?.forget_stale(now_ms())
                });
                if let Err(why) = done.await.map_err(|err| err.to_string()).and_then(|done| done) {
                    tracing::warn!("what triggers keep past its time was not forgotten: {why}");
                }
            }
        });
    }

    /// The host of this node's MCP servers, whose sessions triggers that call
    /// a tool share: the first set stays.
    pub fn set_mcp_host(&self, host: Arc<crate::mcp_host::McpHost>) {
        let _ = self.inner.mcp_host.set(host);
    }

    /// `<data>/routines`.
    pub fn root(&self) -> &Path {
        &self.inner.root
    }

    fn issue(&self) -> u64 {
        self.inner.issued.fetch_add(1, Ordering::AcqRel) + 1
    }

    /// A new watcher instance: larger than any before it on this node,
    /// across the node's restarts too (it starts from the clock).
    fn next_instance(&self) -> u64 {
        let now = u64::try_from(now_ms()).unwrap_or(0);
        let prev = self.inner.last_instance.try_update(Ordering::AcqRel, Ordering::Acquire, |prev| Some(prev.max(now).saturating_add(1))).unwrap_or(0);
        prev.max(now).saturating_add(1)
    }

    /// A hub session begins; its number, for [`RoutineSupervisor::sync_in`]
    /// and [`RoutineSupervisor::disconnected`].
    pub fn begin_session(&self) -> u64 {
        let session = self.inner.sessions.fetch_add(1, Ordering::AcqRel) + 1;
        self.inner.open_session.store(session, Ordering::Release);
        session
    }

    /// The hub session open now; 0 when none is.
    pub fn current_session(&self) -> u64 {
        self.inner.open_session.load(Ordering::Acquire)
    }

    /// The watchers to run, all of them. Taken in the order syncs are
    /// called; one overtaken by a later sync or stop is passed over.
    pub async fn sync(&self, watches: Vec<RoutineWatchSpec>, emit: Emit) {
        let generation = self.issue();
        self.apply_sync(generation, None, watches, emit).await;
    }

    /// As [`RoutineSupervisor::sync`], for a sync that came on hub session
    /// `session`: passed over unless that session is still open when it is
    /// taken, so a session's last order never outlives its end.
    pub async fn sync_in(&self, session: u64, watches: Vec<RoutineWatchSpec>, emit: Emit) {
        let generation = self.issue();
        self.inner.newest_sync_session.fetch_max(session, Ordering::AcqRel);
        self.apply_sync(generation, Some(session), watches, emit).await;
    }

    /// As [`RoutineSupervisor::sync_in`], in a task of its own: its place
    /// in the order is taken now.
    pub fn spawn_sync_in(&self, session: u64, watches: Vec<RoutineWatchSpec>, emit: Emit) {
        let generation = self.issue();
        self.inner.newest_sync_session.fetch_max(session, Ordering::AcqRel);
        let me = self.clone();
        tokio::spawn(async move { me.apply_sync(generation, Some(session), watches, emit).await });
    }

    async fn apply_sync(&self, generation: u64, session: Option<u64>, watches: Vec<RoutineWatchSpec>, emit: Emit) {
        let mut held = self.inner.watchers.lock().await;
        if generation <= held.applied {
            tracing::debug!(generation, "a routine watch sync overtaken by a later one is passed over");
            return;
        }
        if let Some(session) = session
            && self.current_session() != session
        {
            tracing::debug!(session, "a routine watch sync from a hub session that has ended is passed over");
            return;
        }
        held.applied = generation;
        let mut wanted: BTreeMap<RoutineId, RoutineWatchSpec> = BTreeMap::new();
        for spec in watches {
            wanted.insert(spec.routine.clone(), spec);
        }
        // Stopped: what is no longer wanted, what changed, and what waited
        // for room (tried again below).
        let going: Vec<RoutineId> = held
            .by_routine
            .iter()
            .filter(|(routine, slot)| match wanted.get(*routine) {
                None => true,
                Some(spec) => slot.key() != restart_key(spec) || matches!(slot, Slot::Refused { limit: true, .. }),
            })
            .map(|(routine, _)| routine.clone())
            .collect();
        let mut stopping = Vec::new();
        for routine in going {
            if let Some(Slot::Running(watcher)) = held.by_routine.remove(&routine) {
                watcher.stop.send_replace(Some(StopHow { report: true }));
                stopping.push(watcher.task);
            }
        }
        // Every one stopped has ended, its group and folder gone, before
        // anything starts in its place.
        futures::future::join_all(stopping).await;
        // What a trigger goes on from is taken over before any starts: the
        // watcher it was kept for may start again on another trigger here.
        let adopting = wanted
            .iter()
            .filter(|(routine, _)| !held.by_routine.contains_key(*routine))
            .filter_map(|(routine, spec)| spec.integration.as_ref().filter(|run| !run.adopt.is_empty()).map(|run| (routine.clone(), run.clone())))
            .collect();
        self.inner.take_over(adopting, |routine| held.by_routine.contains_key(routine));
        for (routine, spec) in wanted {
            if held.by_routine.contains_key(&routine) {
                continue;
            }
            let key = restart_key(&spec);
            let says = Says { emit: emit.clone(), routine: routine.clone(), fingerprint: spec.fingerprint.clone(), instance: self.next_instance() };
            let running = held.by_routine.values().filter(|slot| matches!(slot, Slot::Running(_))).count();
            if running >= self.inner.config.max_watchers {
                let error = format!("this node runs at most {} watchers at once", self.inner.config.max_watchers);
                says.state_of(RoutineWatchReport::Failed { node: self.inner.node.clone(), error, parked: false }, None, false, true);
                held.by_routine.insert(routine, Slot::Refused { key, limit: true });
                continue;
            }
            let slot = match self.start_watcher(spec.clone(), key.clone(), says.clone()) {
                Ok(watcher) => Slot::Running(watcher),
                Err(error) => {
                    let error = error_text(&Redactor::from_env(&spec.env).redact(&error));
                    tracing::info!(routine = %routine, error = %error, "a routine's watcher was not started");
                    says.state(RoutineWatchReport::Failed { node: self.inner.node.clone(), error, parked: false }, None, false);
                    Slot::Refused { key, limit: false }
                }
            };
            held.by_routine.insert(routine, slot);
        }
    }

    fn start_watcher(&self, spec: RoutineWatchSpec, key: String, says: Says) -> Result<Watcher, String> {
        // An integration's trigger: its stream or poll, never the
        // placeholder script it carries.
        if spec.integration.is_some() {
            let (stop, stopped) = watch::channel(None);
            let pid = Arc::new(AtomicU32::new(0));
            let task = integration_triggers::spawn(self.inner.clone(), spec, says, stopped, pid.clone())?;
            return Ok(Watcher { key, stop, task, pid });
        }
        spec.script.validate()?;
        let env = script_env(&spec.routine, "watch", None, &spec.env, None)?;
        let (dir, launch) = stage_files(&self.inner.root, WATCH_DIR, spec.routine.as_str(), &spec.script, spec.content_sha256.as_deref())?;
        let (stop, stopped) = watch::channel(None);
        let pid = Arc::new(AtomicU32::new(0));
        let task = tokio::spawn(watch_loop(self.inner.clone(), spec, launch, dir, env, says, stopped, pid.clone()));
        Ok(Watcher { key, stop, task, pid })
    }

    /// The process id of a routine's watcher while it runs.
    pub async fn watcher_pid(&self, routine: &RoutineId) -> Option<u32> {
        match self.inner.watchers.lock().await.by_routine.get(routine) {
            Some(Slot::Running(watcher)) => Some(watcher.pid.load(Ordering::Acquire)).filter(|pid| *pid != 0),
            _ => None,
        }
    }

    /// The routines whose watchers run (or wait to restart) now.
    pub async fn watching(&self) -> Vec<RoutineId> {
        let held = self.inner.watchers.lock().await;
        let mut ids: Vec<RoutineId> = held.by_routine.iter().filter(|(_, slot)| matches!(slot, Slot::Running(_))).map(|(id, _)| id.clone()).collect();
        ids.sort();
        ids
    }

    /// How many one-shot runs are in flight.
    pub fn runs_in_flight(&self) -> usize {
        self.inner.runs.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len()
    }

    /// Runs a gate or script action once, in a task of its own; its result
    /// goes to `emit`. A run already in flight under the same id is not run
    /// again.
    pub fn run(&self, order: RoutineScriptRun, emit: Emit) {
        let (cancel, cancelled) = watch::channel(None);
        {
            let mut runs = self.inner.runs.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if runs.contains_key(&order.run) {
                tracing::debug!(run = %order.run, "a routine's run already in flight was asked again");
                return;
            }
            runs.insert(order.run.clone(), cancel);
        }
        let inner = self.inner.clone();
        tokio::spawn(async move {
            let result = inner.run_once(&order, cancelled).await;
            emit(NodeFrame::RoutineScriptResult(result));
            inner.runs.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&order.run);
        });
    }

    /// Ends a run in flight at once, its whole group; it says it was
    /// cancelled. A run not here is let be.
    pub fn cancel(&self, run: &RunId) {
        match self.inner.runs.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(run) {
            Some(cancel) => {
                cancel.send_replace(Some(StopHow { report: true }));
            }
            None => tracing::debug!(run = %run, "a cancel of a routine's run that is not in flight"),
        }
    }

    fn cancel_all_runs(&self) {
        for cancel in self.inner.runs.lock().unwrap_or_else(std::sync::PoisonError::into_inner).values() {
            cancel.send_replace(Some(StopHow { report: true }));
        }
    }

    async fn stop_watchers(&self, generation: u64, after_session: Option<u64>) {
        let mut held = self.inner.watchers.lock().await;
        if let Some(session) = after_session
            && self.inner.newest_sync_session.load(Ordering::Acquire) > session
        {
            // A newer session has said what to run: its sync decides.
            return;
        }
        held.applied = held.applied.max(generation);
        let mut stopping = Vec::new();
        for (_, slot) in held.by_routine.drain() {
            if let Slot::Running(watcher) = slot {
                watcher.stop.send_replace(Some(StopHow { report: false }));
                stopping.push(watcher.task);
            }
        }
        futures::future::join_all(stopping).await;
    }

    /// Everything stops: every watcher (no word said of it) and every run
    /// in flight (each says it was cancelled), and what they left in
    /// `<data>/routines/runs/` is removed. A sync called before this is
    /// passed over.
    pub async fn stop_all(&self) {
        let generation = self.issue();
        self.cancel_all_runs();
        self.stop_watchers(generation, None).await;
        // Held to STOP_ALL_WAIT_MAX by default, so the sweep below runs well
        // inside the 5 s the node's shutdown gives all of this.
        let wait = self.inner.config.stop_wait.unwrap_or((self.inner.config.grace * 2 + Duration::from_secs(2)).min(STOP_ALL_WAIT_MAX));
        let by = Instant::now() + wait;
        while self.runs_in_flight() > 0 && Instant::now() < by {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        self.sweep_runs();
    }

    /// Hub session `session` ended: no sync of it is taken from now on,
    /// runs in flight are cancelled at once, and every watcher stops unless
    /// a newer session has already said what to run.
    pub fn disconnected(&self, session: u64) {
        let _ = self.inner.open_session.compare_exchange(session, 0, Ordering::AcqRel, Ordering::Acquire);
        let generation = self.issue();
        self.cancel_all_runs();
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let me = self.clone();
        runtime.spawn(async move {
            me.stop_watchers(generation, Some(session)).await;
        });
    }

    /// Removes what is in `<data>/routines/runs/` that no run in flight
    /// holds.
    fn sweep_runs(&self) {
        let root = &self.inner.root;
        let runs = root.join(RUNS_DIR);
        for dir in [root.as_path(), runs.as_path()] {
            match std::fs::symlink_metadata(dir) {
                Ok(meta) if meta.file_type().is_symlink() => {
                    tracing::warn!(path = %dir.display(), "a routine's folder is a symbolic link: not swept");
                    return;
                }
                Ok(_) => {}
                Err(_) => return,
            }
        }
        let live: Vec<String> = self.inner.runs.lock().unwrap_or_else(std::sync::PoisonError::into_inner).keys().map(|run| run.to_string()).collect();
        let Ok(entries) = std::fs::read_dir(&runs) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !live.contains(&name) {
                remove_dir(root, &entry.path());
            }
        }
    }
}

// ----------------------------------------------------------------- watching

enum ChildEnd {
    Stopped(StopHow),
    Failed(String),
}

#[allow(clippy::too_many_arguments)]
async fn watch_loop(
    inner: Arc<Inner>,
    spec: RoutineWatchSpec,
    launch: Launch,
    dir: PathBuf,
    env: Vec<(String, String)>,
    says: Says,
    mut stop: watch::Receiver<Option<StopHow>>,
    pid_cell: Arc<AtomicU32>,
) {
    let redactor = Redactor::from_env(&spec.env);
    let node = inner.node.clone();
    let debounce_ms = spec.debounce_ms.clamp(inner.config.debounce_min.as_millis() as u64, DEBOUNCE_MAX_MS);
    let debounce = Duration::from_millis(debounce_ms);
    let mut seq = 0u64;
    let mut failures: VecDeque<Instant> = VecDeque::new();
    let mut attempt = 0u32;
    let how = loop {
        if let Some(how) = *stop.borrow() {
            break how;
        }
        says.state(RoutineWatchReport::Starting { node: node.clone() }, None, false);
        let started = Instant::now();
        let spawned = start(&inner.root, &launch, &dir, &env, StdioSpec::Null);
        let error = match spawned {
            Err(error) => error,
            Ok(mut tree) => {
                let pid = Some(tree.id());
                pid_cell.store(tree.id(), Ordering::Release);
                says.state(RoutineWatchReport::Running { node: node.clone(), started_at: now_ms() }, pid, false);
                let end = run_watcher_child(&inner, &spec, &mut tree, &redactor, &says, &mut stop, &mut seq, debounce).await;
                pid_cell.store(0, Ordering::Release);
                match end {
                    ChildEnd::Stopped(how) => {
                        terminate_tree_within(&mut tree, inner.config.grace, inner.config.reap_wait).await;
                        break how;
                    }
                    ChildEnd::Failed(error) => error,
                }
            }
        };
        let now = Instant::now();
        if now.duration_since(started) >= inner.config.stable_after {
            failures.clear();
            attempt = 0;
        }
        failures.push_back(now);
        while failures.front().is_some_and(|at| now.duration_since(*at) > inner.config.crash_window) {
            failures.pop_front();
        }
        attempt += 1;
        let crashed = failures.len() as u32 >= inner.config.crash_failures;
        let error = redactor.redact(&error);
        let error = if crashed {
            format!("{PARKED_NOTICE} ({} failures within {} s): {error}", failures.len(), inner.config.crash_window.as_secs())
        } else {
            error
        };
        tracing::info!(routine = %spec.routine, attempt, crashed, error = %error, "a routine's watcher failed");
        says.state(RoutineWatchReport::Failed { node: node.clone(), error: error_text(&error), parked: crashed }, None, crashed);
        if crashed {
            break wait_stop(&mut stop).await;
        }
        let wait = (inner.config.backoff)(attempt);
        tokio::select! {
            how = wait_stop(&mut stop) => break how,
            _ = tokio::time::sleep(wait) => {}
        }
    };
    remove_dir(&inner.root, &dir);
    if how.report {
        says.state(RoutineWatchReport::Stopped { reason: None }, None, false);
    }
}

/// One start of a watcher, from its first line to its end or its stop.
#[allow(clippy::too_many_arguments)]
async fn run_watcher_child(
    inner: &Inner,
    spec: &RoutineWatchSpec,
    tree: &mut Tree,
    redactor: &Redactor,
    says: &Says,
    stop: &mut watch::Receiver<Option<StopHow>>,
    seq: &mut u64,
    debounce: Duration,
) -> ChildEnd {
    let grace = inner.config.grace;
    let reap = inner.config.reap_wait;
    let held_err = Arc::new(Mutex::new(Tail::default()));
    let keep_err = STDERR_TAIL + redactor.slack();
    let stderr = tree.take_async_stderr().ok().flatten().map(|err| AbortOnDrop::new(tokio::spawn(tail(err, keep_err, held_err.clone()))));
    let Ok(Some(stdout)) = tree.take_async_stdout() else {
        return ChildEnd::Failed("the watcher's output could not be read".into());
    };
    let mut lines = LineReader::new(stdout, ROUTINE_PAYLOAD_MAX + redactor.slack());
    let mut batch = Batch::new(debounce, spec.coalesce);
    let send = |seq: &mut u64, (payloads, dropped): (Vec<String>, u32)| {
        *seq += 1;
        says.event(*seq, payloads, dropped);
    };
    // How the leader ended, once it has; its output is then read for
    // `pipe_grace` more at most, whatever still holds it open.
    let mut exited: Option<std::io::Result<crate::process::ExitStatus>> = None;
    let mut drain_by: Option<Instant> = None;
    loop {
        let deadline = batch.deadline;
        tokio::select! {
            biased;
            how = wait_stop(stop) => return ChildEnd::Stopped(how),
            _ = tokio::time::sleep_until(deadline.unwrap_or_else(Instant::now)), if deadline.is_some() => {
                if let Some(out) = batch.flush(Instant::now()) {
                    send(&mut *seq, out);
                }
            }
            status = tree.exited(), if exited.is_none() => {
                exited = Some(status);
                drain_by = Some(Instant::now() + inner.config.pipe_grace);
            }
            _ = tokio::time::sleep_until(drain_by.unwrap_or_else(Instant::now)), if drain_by.is_some() => break,
            line = lines.next_line() => match line {
                Ok(Some((bytes, cut))) => {
                    let text = redactor.bounded(&bytes, ROUTINE_PAYLOAD_MAX, cut);
                    let text = text.trim_end_matches('\r');
                    if text.trim().is_empty() {
                        continue;
                    }
                    if let Some(out) = batch.push(text.to_owned(), Instant::now()) {
                        send(&mut *seq, out);
                    }
                    // A watcher that prints without pause still lets the
                    // rest of the node run.
                    tokio::task::consume_budget().await;
                }
                Ok(None) | Err(_) => break,
            },
        }
    }
    // Its output ended: what gathered goes, then it has a grace to end.
    if let Some(out) = batch.flush(Instant::now()) {
        send(&mut *seq, out);
    }
    let ended = match exited {
        Some(status) => Ok(status),
        None => tokio::select! {
            biased;
            how = wait_stop(stop) => return ChildEnd::Stopped(how),
            status = tokio::time::timeout(grace, tree.exited()) => status,
        },
    };
    let what = match ended {
        Ok(Ok(status)) => {
            // Its end was seen: what it left running goes too (SIGTERM, its
            // grace, then SIGKILL), bounded by the grace.
            let _ = tree.finish(grace).await;
            match (status.code(), status.signal()) {
                (Some(code), _) => format!("the watcher exited with code {code}"),
                (None, Some(signal)) => format!("the watcher was ended by signal {signal}"),
                (None, None) => "the watcher ended".to_owned(),
            }
        }
        // Never an unbounded wait on a leader whose end was not seen: the
        // whole tree is ended within `grace` + `reap`, and one stuck in the
        // kernel even then is let go to the reaper when the tree is dropped.
        Ok(Err(err)) => {
            terminate_tree_within(tree, grace, reap).await;
            format!("the node lost track of the watcher: {err}")
        }
        Err(_) => {
            terminate_tree_within(tree, grace, reap).await;
            "the watcher closed its output and was ended".to_owned()
        }
    };
    if let Some(task) = stderr {
        task.finish(Duration::from_millis(500)).await;
    }
    let said = {
        let held = held_err.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        redactor.redact_cut(&decode_cut(&held.bytes, held.cut, false), held.cut, false)
    };
    let said = last_bytes(said.trim(), STDERR_TAIL).trim();
    ChildEnd::Failed(if said.is_empty() { what } else { format!("{what}: {said}") })
}

// ---------------------------------------------------------------- one-shot

/// How a one-shot run's program ended.
#[derive(Default)]
struct Ended {
    exit_code: Option<i32>,
    timed_out: bool,
    cancelled: bool,
    stdout: String,
    stderr: String,
    error: Option<String>,
}

async fn wait_cancel(cancel: &mut watch::Receiver<Option<StopHow>>) {
    wait_stop(cancel).await;
}

impl Inner {
    /// The node's triggers' state, opened once (state unused for long
    /// forgotten as it is); tried again after a failure.
    fn trigger_store(&self) -> Result<Arc<integration_triggers::TriggerStore>, String> {
        self.trigger_store_in(&mut self.trigger_store.lock().unwrap_or_else(std::sync::PoisonError::into_inner))
    }

    fn trigger_store_in(&self, held: &mut TriggersKept) -> Result<Arc<integration_triggers::TriggerStore>, String> {
        let store = match &held.store {
            Some(store) => store.clone(),
            None => {
                let store = Arc::new(integration_triggers::TriggerStore::open(&self.data)?);
                if let Err(why) = store.prune_unused(now_ms()) {
                    tracing::warn!("triggers' state unused for long was not forgotten: {why}");
                }
                held.store = Some(store.clone());
                store
            }
        };
        for (routine, run) in held.owed.drain(..) {
            if let Err(why) = integration_triggers::adopt(&store, routine.as_str(), &run, now_ms()) {
                tracing::warn!(routine = %routine, "what a trigger kept could not be taken over; it starts afresh: {why}");
            }
        }
        Ok(store)
    }

    /// What the triggers about to start (`starting`) go on from is taken
    /// over, now or as the store opens; one owed since before only where it
    /// still `runs`.
    fn take_over(&self, starting: Vec<(RoutineId, pill_proto::wire::IntegrationTriggerRun)>, runs: impl Fn(&RoutineId) -> bool) {
        let mut held = self.trigger_store.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        held.owed.retain(|(routine, _)| runs(routine));
        if starting.is_empty() {
            return;
        }
        held.owed.extend(starting);
        if let Err(why) = self.trigger_store_in(&mut held) {
            tracing::warn!("what a trigger kept is taken over once its store opens: {why}");
        }
    }

    fn mcp_host(&self) -> Option<Arc<crate::mcp_host::McpHost>> {
        self.mcp_host.get().cloned()
    }

    async fn run_once(&self, order: &RoutineScriptRun, mut cancel: watch::Receiver<Option<StopHow>>) -> RoutineScriptResultFrame {
        let redactor = Redactor::from_env(&order.env);
        let mut result = RoutineScriptResultFrame {
            run: order.run.clone(),
            routine: order.routine.clone(),
            stage: order.stage,
            duration_ms: 0,
            exit_code: None,
            timed_out: false,
            cancelled: false,
            stdout: String::new(),
            stderr: String::new(),
            gate: None,
            error: None,
        };
        let permit = tokio::select! {
            biased;
            _ = wait_cancel(&mut cancel) => None,
            permit = self.slots.clone().acquire_owned() => permit.ok(),
        };
        if permit.is_none() {
            result.cancelled = true;
            return result;
        }
        let began = Instant::now();
        let dir = self.root.join(RUNS_DIR).join(order.run.as_str());
        let ended = self.execute(order, &redactor, &mut cancel).await;
        remove_dir(&self.root, &dir);
        drop(permit);
        result.duration_ms = began.elapsed().as_millis() as u64;
        result.exit_code = ended.exit_code;
        result.timed_out = ended.timed_out;
        result.cancelled = ended.cancelled;
        result.stdout = ended.stdout;
        result.stderr = ended.stderr;
        result.error = ended.error.map(|error| error_text(&redactor.redact(&error)));
        if let RoutineScriptStage::Gate { mode } = order.stage
            && !result.cancelled
        {
            result.gate = Some(match &result.error {
                Some(message) => GateEvaluation::Error { message: message.clone() },
                None => pill_proto::evaluate_gate_result(mode, result.exit_code, result.timed_out, &result.stdout, &result.stderr),
            });
        }
        result
    }

    async fn execute(&self, order: &RoutineScriptRun, redactor: &Redactor, cancel: &mut watch::Receiver<Option<StopHow>>) -> Ended {
        let refused = |error: String| Ended { error: Some(error), ..Ended::default() };
        let given = order.given.as_deref().map(|given| pill_proto::truncate_utf8(given, ROUTINE_PAYLOAD_MAX).0);
        let mut env = match script_env(&order.routine, stage_name(&order.stage), Some(&order.run), &order.env, given) {
            Ok(env) => env,
            Err(error) => return refused(error),
        };
        // A gate filtering an integration's call: whose call `given` is.
        if let Some(integration) = &order.integration {
            env.push((ENV_INTEGRATION_ID.into(), integration.integration_id.clone()));
            env.push((ENV_INTEGRATION_PROFILE_ID.into(), integration.profile_id.clone()));
        }
        let (dir, launch) = match stage_files(&self.root, RUNS_DIR, order.run.as_str(), &order.script, order.content_sha256.as_deref()) {
            Ok(staged) => staged,
            Err(error) => return refused(error),
        };
        let stdin = if given.is_some() { StdioSpec::Piped } else { StdioSpec::Null };
        let mut child = match start(&self.root, &launch, &dir, &env, stdin) {
            Ok(child) => child,
            Err(error) => return refused(error),
        };
        // What set it off goes on its input, which is then closed: a script
        // that reads it to the end never waits.
        let _feed = match (given, child.take_async_stdin().ok().flatten()) {
            (Some(given), Some(mut input)) => {
                let given = given.to_owned();
                Some(AbortOnDrop::new(tokio::spawn(async move {
                    let _ = input.write_all(given.as_bytes()).await;
                    let _ = input.shutdown().await;
                })))
            }
            _ => None,
        };
        let keep = ROUTINE_PAYLOAD_MAX + redactor.slack();
        let (out_held, err_held) = (Arc::new(Mutex::new(Head::default())), Arc::new(Mutex::new(Head::default())));
        let out = child.take_async_stdout().ok().flatten().map(|out| AbortOnDrop::new(tokio::spawn(capture(out, keep, out_held.clone()))));
        let err = child.take_async_stderr().ok().flatten().map(|err| AbortOnDrop::new(tokio::spawn(capture(err, keep, err_held.clone()))));
        let timeout = Duration::from_millis(order.timeout_ms.clamp(self.config.timeout_min.as_millis() as u64, RUN_TIMEOUT_MAX_MS));
        enum End {
            Exited(Option<crate::process::ExitStatus>),
            TimedOut,
            Cancelled,
        }
        let end = tokio::select! {
            biased;
            _ = wait_cancel(cancel) => End::Cancelled,
            status = child.exited() => End::Exited(status.ok()),
            _ = tokio::time::sleep(timeout) => End::TimedOut,
        };
        let mut ended = Ended::default();
        match end {
            End::Exited(status) => {
                ended.exit_code = status.and_then(|status| status.code());
                if status.is_none() {
                    ended.error = Some("the node lost track of the script".into());
                }
                // Whatever it left running in its group ends with it.
                let _ = child.finish(self.config.grace).await;
            }
            End::TimedOut => {
                ended.timed_out = true;
                terminate_tree_within(&mut child, self.config.grace, self.config.reap_wait).await;
            }
            End::Cancelled => {
                ended.cancelled = true;
                terminate_tree_within(&mut child, self.config.grace, self.config.reap_wait).await;
            }
        }
        // Its group is gone, so its pipes close; one that a process outside
        // the group still holds is let go after a grace.
        // What was read is kept whether or not the reading ended by itself.
        let pipe_grace = self.config.pipe_grace;
        let read = |task: Option<AbortOnDrop<()>>, held: Arc<Mutex<Head>>| async move {
            let whole = match task {
                Some(task) => task.finish(pipe_grace).await.is_some(),
                None => true,
            };
            let held = held.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (held.bytes.clone(), held.more || !whole)
        };
        let ((out, out_cut), (err, err_cut)) = tokio::join!(read(out, out_held), read(err, err_held));
        ended.stdout = redactor.bounded(&out, ROUTINE_PAYLOAD_MAX, out_cut);
        ended.stderr = redactor.bounded(&err, ROUTINE_PAYLOAD_MAX, err_cut);
        ended
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pill_proto::wire::ROUTINE_WATCH_EVENT_PAYLOADS_MAX;

    /// A forge's profile found good or not at its last check starts no watcher
    /// of it afresh; its server changed does.
    #[test]
    fn a_profiles_health_restarts_no_watcher_of_it() {
        let key = |forge: serde_json::Value| {
            let run = serde_json::json!({ "run": { "integration_id": "forgejo", "profile": "work", "program": "tea", "forge_token": forge }, "integration_id": "forgejo", "profile_id": "work", "trigger_id": "issues.new", "kind": "poll" });
            restart_key(&RoutineWatchSpec {
                routine: "rtn_01J00000000000000000000001".parse().unwrap(),
                script: RoutineWatchSpec::trigger_placeholder(),
                fingerprint: "as planned".into(),
                content_sha256: None,
                debounce_ms: 1_000,
                coalesce: true,
                env: BTreeMap::new(),
                restart_nonce: 0,
                integration: Some(serde_json::from_value(run).unwrap()),
            })
        };
        let good = key(serde_json::json!({ "host": "codeberg.org", "checked": true }));
        assert_eq!(good, key(serde_json::json!({ "host": "codeberg.org", "checked": false })));
        assert_ne!(good, key(serde_json::json!({ "host": "git.example.org", "checked": true })));
    }

    #[test]
    fn a_redactor_scrubs_longest_first_and_in_one_pass() {
        let env = BTreeMap::from([
            ("A".to_owned(), "abcdef".to_owned()),
            ("B".to_owned(), "abcdefgh".to_owned()),
            ("C".to_owned(), "xy".to_owned()),
            ("D".to_owned(), "line1-long\nline2-long".to_owned()),
            ("E".to_owned(), "q\"uote".to_owned()),
        ]);
        let r = Redactor::from_env(&env);
        assert_eq!(r.redact("1abcdefgh2abcdef3xy"), "1[REDACTED]2[REDACTED]3xy");
        assert_eq!(r.redact("got line2-long here"), "got [REDACTED] here");
        assert_eq!(r.redact(r#"{"v":"q\"uote"}"#), r#"{"v":"[REDACTED]"}"#);
        assert_eq!(r.redact("héllo wörld"), "héllo wörld");
        assert!(Redactor::new(["abc"]).is_empty());
    }

    #[test]
    fn a_secret_cut_in_two_is_scrubbed_at_either_cut() {
        let r = Redactor::new(["topsecret-value", "abcd"]);
        // At the back: what is left of its start.
        assert_eq!(r.redact_cut("log topsecr", false, true), "log [REDACTED]");
        assert_eq!(r.redact_cut("log topsecr", false, false), "log topsecr");
        // At the front: what is left of its end.
        assert_eq!(r.redact_cut("ret-value tail", true, false), "[REDACTED] tail");
        // Earlier secrets shrinking the text never pull a piece into view.
        let raw = format!("{}topsecret-va", "topsecret-value".repeat(10));
        let scrubbed = r.redact_cut(&raw, false, true);
        assert!(!scrubbed.contains("topsecret"), "{scrubbed}");
        // A character cut in two at the back is left out, not read as a stand-in.
        let s = Redactor::new(["pässword1"]);
        let bytes = "x pä".as_bytes();
        assert_eq!(s.bounded(&bytes[..bytes.len() - 1], 100, true), "x [REDACTED]");
        // ...even after an invalid byte earlier in the same bytes.
        let mut bad = vec![0xff, b'y', b' '];
        bad.extend_from_slice(&bytes[..bytes.len() - 1]);
        assert_eq!(s.bounded(&bad, 100, true), "\u{fffd}y x [REDACTED]");
        assert_eq!(incomplete_tail("aé".as_bytes()), 0);
        assert_eq!(incomplete_tail(&"a€".as_bytes()[..3]), 2);
        assert_eq!(incomplete_tail(&[b'a', 0x80]), 0);
    }

    #[test]
    fn a_batch_sends_the_first_line_at_once_and_gathers_the_rest() {
        let start = Instant::now();
        let mut batch = Batch::new(Duration::from_secs(1), true);
        assert_eq!(batch.push("a".into(), start), Some((vec!["a".to_owned()], 0)));
        assert_eq!(batch.push("b".into(), start + Duration::from_millis(10)), None);
        assert_eq!(batch.deadline, Some(start + Duration::from_secs(1)));
        for i in 0..70 {
            batch.push(format!("c{i}"), start + Duration::from_millis(20));
        }
        let (payloads, dropped) = batch.flush(start + Duration::from_secs(1)).unwrap();
        assert_eq!(payloads.len(), ROUTINE_WATCH_EVENT_PAYLOADS_MAX);
        assert_eq!(payloads[0], "b");
        assert_eq!(dropped, 71 - ROUTINE_WATCH_EVENT_PAYLOADS_MAX as u32);
        assert_eq!(batch.flush(start + Duration::from_secs(2)), None);
        // Without coalescing: the first goes, the rest of the window is
        // dropped and counted in the next one sent; nothing waits.
        // One several listen to leaves nothing out: full, it goes at once.
        let mut whole = Batch::whole(Duration::from_millis(100));
        assert_eq!(whole.push("a".into(), start), Some((vec!["a".to_owned()], 0)));
        let mut sent = Vec::new();
        for i in 0..(2 * ROUTINE_WATCH_EVENT_PAYLOADS_MAX + 6) {
            if let Some((lines, dropped)) = whole.push(format!("w{i}"), start + Duration::from_millis(1)) {
                assert_eq!((lines.len(), dropped), (ROUTINE_WATCH_EVENT_PAYLOADS_MAX, 0));
                sent.extend(lines);
            }
        }
        let big = "x".repeat(ROUTINE_PAYLOAD_MAX - 10);
        let (lines, _) = whole.push(big.clone(), start + Duration::from_millis(2)).expect("no room beside it");
        assert_eq!(lines.len(), 6);
        sent.extend(lines);
        sent.extend(whole.flush(start + Duration::from_millis(200)).unwrap().0);
        assert_eq!(sent, (0..2 * ROUTINE_WATCH_EVENT_PAYLOADS_MAX + 6).map(|i| format!("w{i}")).chain([big]).collect::<Vec<_>>(), "each once, in order");

        let mut each = Batch::new(Duration::from_secs(1), false);
        assert_eq!(each.push("a".into(), start), Some((vec!["a".to_owned()], 0)));
        for i in 0..1000 {
            assert_eq!(each.push(format!("x{i}"), start + Duration::from_millis(500)), None);
        }
        assert_eq!(each.deadline, None);
        assert_eq!(each.flush(start + Duration::from_millis(900)), None);
        assert_eq!(each.push("b".into(), start + Duration::from_secs(1)), Some((vec!["b".to_owned()], 1000)));
    }

    #[test]
    fn a_script_is_named_for_its_interpreter() {
        assert_eq!(script_file_name("bash"), "script.sh");
        assert_eq!(script_file_name("/usr/bin/python3"), "script.py");
        assert_eq!(script_file_name("deno"), "script.ts");
        assert_eq!(script_file_name("bun"), "script.ts");
        assert_eq!(script_file_name("node"), "script.js");
        assert_eq!(script_file_name("/opt/x/weird"), "script.txt");
    }
}
