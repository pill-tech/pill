//! The hosted pipeline: one deterministic Standard scan through
//! `codex-security scan --host [--diff REF]`, newline-delimited JSON-RPC v2
//! on its stdin/stdout (upstream `docs/hosted-scans.md`, 0.13.0).
//!
//! The driver is the host: it sends `run` (`params.version = 2`: frozen
//! repository and revision, scope, output and state folders outside the
//! repository, model, identity); the CLI registers the scan with its
//! workbench and calls back with `execution.run`, which the driver executes
//! as a Codex thread with the plugin's MCP server ([`ScanExecutor`]); the CLI
//! then finalizes, seals and answers `run` with a `HostedScanResult`
//! (`completed | failed | canceled | acceptance_unknown`) naming each sealed
//! artifact (`{path, sha256, bytes}`). `scan.progress` notifications
//! (`progress` phases and `activity`) become thread activity steps; the
//! sealed artifacts (`report.md`, `findings.json`, `coverage.json`,
//! `scan-manifest.json`, `artifacts/01_context/threat_model.md`, an optional
//! SARIF) are checked against their receipts and named, as absolute paths,
//! in the reply. Stopping sends `cancel`; the CLI asks the executor to stop
//! (`execution.cancel`) and answers with a canceled receipt.
//!
//! Upstream's hosted API runs Standard scans of a committed revision alone:
//! Deep, working-tree, resume and post-scan work are not part of it (they
//! run in an interactive thread through the plugin's skills).

use std::collections::{BTreeMap, HashMap};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use futures::StreamExt;
use futures::stream::BoxStream;
use serde_json::{Value, json};
use sha2::Digest;
use tokio::io::AsyncWriteExt;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use zeron_proto::{AgentEvent, DoneStatus, HarnessId, ReasoningLevel, ToolCall};

use crate::HarnessError;

/// The model option choosing how a run goes ([`MODE_HOSTED`] or
/// [`MODE_INTERACTIVE`], the default).
pub const MODE_OPTION: &str = "codexSecurityMode";
pub const MODE_INTERACTIVE: &str = "interactive";
pub const MODE_HOSTED: &str = "hosted_scan";
/// The run request's id on the wire.
const RUN_ID: &str = "run";
/// How long a stopped scan may take to answer its `cancel` before its CLI
/// is ended.
const CANCEL_GRACE: Duration = Duration::from_secs(60);
/// The MCP "server" thread activity steps are shown under.
const STEP_SERVER: &str = "codex_security";

type Events = mpsc::Sender<Result<AgentEvent, HarnessError>>;

/// The scan's diff base ([`ScanArgs::diff`]), as a model option.
pub const DIFF_OPTION: &str = "codexSecurityDiff";
/// Repository-relative paths the scan covers: a list, or one a line.
pub const PATHS_OPTION: &str = "codexSecurityPaths";
/// Repository-relative paths left out: a list, or one a line.
pub const EXCLUDE_OPTION: &str = "codexSecurityExcludePaths";
/// Owner suggestions on a committed scan: `true` (or `"true"`).
pub const OWNER_SUGGESTIONS_OPTION: &str = "codexSecurityOwnerSuggestions";
/// Every model option this harness reads, none of which reaches Codex.
pub const OPTIONS: [&str; 5] = [MODE_OPTION, DIFF_OPTION, PATHS_OPTION, EXCLUDE_OPTION, OWNER_SUGGESTIONS_OPTION];

/// How a run goes ([`MODE_OPTION`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Interactive,
    Hosted,
}

/// The run's mode: interactive unless it names the pipeline. A mode the
/// hosted protocol cannot run (Deep, working-tree, validation, patching)
/// is refused, never run as something else.
pub fn mode(request: &zeron_proto::RunRequest) -> Result<Mode, String> {
    match request.model_options.get(MODE_OPTION) {
        None | Some(Value::Null) => Ok(Mode::Interactive),
        Some(Value::String(mode)) => match mode.trim() {
            "" | MODE_INTERACTIVE => Ok(Mode::Interactive),
            MODE_HOSTED => Ok(Mode::Hosted),
            other => Err(format!(
                "Codex Security's pipeline runs Standard scans of a committed revision alone, not `{other}`: \
                 run it in an interactive Codex Security thread (the `deep-security-scan`, `security-diff-scan`, \
                 `validation`, `fix-finding` and `verify-fix` skills)"
            )),
        },
        Some(other) => Err(format!("{MODE_OPTION} must be a word, not {other}")),
    }
}

/// Whether `request` asks for a hosted scan ([`MODE_OPTION`]).
pub fn is_hosted(request: &zeron_proto::RunRequest) -> bool {
    mode(request) == Ok(Mode::Hosted)
}

/// The run mode as a model option, offered on every model.
pub fn mode_option() -> zeron_proto::ModelOption {
    zeron_proto::ModelOption {
        id: MODE_OPTION.into(),
        label: "Run as".into(),
        choices: vec![
            zeron_proto::ModelOptionChoice { id: MODE_INTERACTIVE.into(), label: "Interactive thread".into() },
            zeron_proto::ModelOptionChoice { id: MODE_HOSTED.into(), label: "Standard scan (pipeline)".into() },
        ],
        default_choice: MODE_INTERACTIVE.into(),
    }
}

/// What a hosted scan covers, from the run's structured options alone
/// ([`OPTIONS`]): never from its prompt, which carries the host's own
/// opening (rules and CLI examples whose `--flags` are not the scan's).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScanArgs {
    pub diff: Option<String>,
    pub paths: Vec<String>,
    pub exclude: Vec<String>,
    pub owner_suggestions: bool,
}

/// A Git ref the CLI may be given as `--diff=<ref>`: not an option
/// (`-…`), no whitespace or control character, no `..` range.
fn valid_ref(diff: &str) -> bool {
    !diff.is_empty() && !diff.starts_with('-') && !diff.contains("..") && !diff.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// Whether `path` stays inside the repository it names a part of: not
/// absolute (`/x`, `\\x`, a Windows drive `C:\x` or `C:x`, a UNC
/// `\\server\share` or `//server/share`), and no `..` part (with either
/// separator), whatever the host's own path rules are.
fn repository_relative(path: &str) -> bool {
    let path = path.trim();
    let bytes = path.as_bytes();
    let drive = bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':';
    !(Path::new(path).is_absolute()
        || path.starts_with(['/', '\\'])
        || drive
        || Path::new(path).components().any(|c| matches!(c, Component::ParentDir | Component::RootDir | Component::Prefix(_)))
        || path.split(['/', '\\']).any(|part| part.trim() == ".."))
}

/// A list option: a JSON list of strings, or one string with one a line.
fn list_option(options: &serde_json::Map<String, Value>, key: &str) -> Result<Vec<String>, String> {
    let raw: Vec<String> = match options.get(key) {
        None | Some(Value::Null) => return Ok(Vec::new()),
        Some(Value::String(text)) => text.lines().map(str::to_owned).collect(),
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| item.as_str().map(str::to_owned).ok_or_else(|| format!("{key} holds a non-string: {item}")))
            .collect::<Result<_, _>>()?,
        Some(other) => return Err(format!("{key} must be a list of paths, not {other}")),
    };
    let mut out = Vec::new();
    for path in raw.into_iter().filter(|p| !p.trim().is_empty()) {
        if path.chars().any(char::is_control) || path.starts_with('-') || !repository_relative(&path) {
            return Err(format!("{key}: `{}` is not a repository-relative path", path.escape_debug()));
        }
        if !out.contains(&path) {
            out.push(path);
        }
    }
    Ok(out)
}

/// [`ScanArgs`] from the run's model options, refusing what the hosted
/// protocol cannot run.
pub fn scan_args(options: &serde_json::Map<String, Value>) -> Result<ScanArgs, String> {
    let diff = match options.get(DIFF_OPTION) {
        None | Some(Value::Null) => None,
        Some(Value::String(diff)) if diff.trim().is_empty() => None,
        Some(Value::String(diff)) if valid_ref(diff.trim()) => Some(diff.trim().to_owned()),
        Some(other) => return Err(format!("{DIFF_OPTION} must be a Git ref (not an option or a range), not {other}")),
    };
    let owner_suggestions = match options.get(OWNER_SUGGESTIONS_OPTION) {
        None | Some(Value::Null) => false,
        Some(Value::Bool(on)) => *on,
        Some(Value::String(on)) if on == "true" || on == "false" => on == "true",
        Some(other) => return Err(format!("{OWNER_SUGGESTIONS_OPTION} must be true or false, not {other}")),
    };
    let args = ScanArgs { diff, paths: list_option(options, PATHS_OPTION)?, exclude: list_option(options, EXCLUDE_OPTION)?, owner_suggestions };
    if args.diff.is_some() && !args.paths.is_empty() {
        return Err("a diff scan covers the whole diff: leave out its paths".into());
    }
    Ok(args)
}

/// The CLI's arguments for `args`: `scan --host`, and `--diff=<ref>` (one
/// argument: a ref can never be read as an option).
pub fn cli_args(args: &ScanArgs) -> Vec<String> {
    let mut out = vec!["scan".to_owned(), "--host".to_owned()];
    if let Some(diff) = &args.diff {
        out.push(format!("--diff={diff}"));
    }
    out
}

/// The frozen identity of one hosted attempt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identity {
    pub run_id: String,
    pub attempt_id: String,
    pub build_id: String,
}

/// `run`'s params (`version: 2`).
#[allow(clippy::too_many_arguments)]
pub fn run_params(args: &ScanArgs, repository: &str, revision: &str, output: &Path, state: &Path, model: &str, effort: &str, identity: &Identity) -> Value {
    let mut params = json!({
        "version": 2,
        "repository": repository,
        "revision": revision,
        "outputDirectory": output,
        "stateDirectory": state,
        "model": model,
        "reasoningEffort": effort,
        "identity": { "runId": identity.run_id, "attemptId": identity.attempt_id, "buildId": identity.build_id },
    });
    if !args.paths.is_empty() || !args.exclude.is_empty() {
        let mut scope = serde_json::Map::new();
        if !args.paths.is_empty() {
            scope.insert("paths".into(), json!(args.paths));
        }
        if !args.exclude.is_empty() {
            scope.insert("excludePaths".into(), json!(args.exclude));
        }
        params["scope"] = Value::Object(scope);
    }
    if args.owner_suggestions {
        params["ownerSuggestions"] = true.into();
    }
    params
}

/// `reasoningEffort` for a request's level: Codex's wire word, `high` when
/// none is chosen (a security review's default).
pub fn effort(reasoning: Option<ReasoningLevel>) -> &'static str {
    crate::codex::catalog::to_effort(reasoning).unwrap_or("high")
}

/// The commit `repository` is checked out at (off the async runtime).
pub async fn head_revision(repository: &Path) -> Result<String, String> {
    // Without the repository's own config: a partial clone's may name the
    // program that fetches a missing commit.
    let dir = repository.to_path_buf();
    let git = pill_git_confine::program();
    let mut command = tokio::process::Command::new(&git);
    let held = tokio::task::spawn_blocking(move || pill_git_confine::hold(&git, &dir, &["rev-parse", "--verify", "HEAD^{commit}"]))
        .await
        .map_err(|e| format!("git could not run: {e}"))?
        .map_err(|e| format!("git could not run: {e}"))?;
    held.apply(command.as_std_mut());
    let out = command
        .current_dir(repository)
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true)
        .output()
        .await
        .map_err(|e| format!("git could not run: {e}"))?;
    let revision = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    if !out.status.success() || revision.len() < 40 || !revision.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(format!(
            "a hosted Codex Security scan runs on a committed Git revision, and {} has none: {}",
            repository.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(revision)
}

// ---------------------------------------------------------------------------
// Progress → thread activity steps
// ---------------------------------------------------------------------------

/// `scan.progress` events as thread activity steps: one step a phase (a
/// new phase ends the last), one a tool or command activity, and an
/// activity that failed (`runtime.cleanup`) said as a note.
#[derive(Default)]
pub struct Steps {
    phase: Option<(String, String)>,
    count: usize,
    open: HashMap<String, String>,
}

impl Steps {
    pub fn on_event(&mut self, event: &Value) -> Vec<AgentEvent> {
        match event.get("type").and_then(Value::as_str) {
            Some("progress") => event.get("progress").map(|p| self.on_progress(p)).unwrap_or_default(),
            Some("activity") => event.get("activity").map(|a| self.on_activity(a)).unwrap_or_default(),
            _ => Vec::new(),
        }
    }

    fn on_progress(&mut self, progress: &Value) -> Vec<AgentEvent> {
        let Some(phase) = progress.get("phase").and_then(Value::as_str).filter(|p| !p.is_empty()) else {
            return Vec::new();
        };
        if self.phase.as_ref().is_some_and(|(_, open)| open == phase) {
            return Vec::new();
        }
        let mut events = self.close_phase(false);
        self.count += 1;
        let id = format!("codex-security-phase-{}-{phase}", self.count);
        events.push(AgentEvent::ToolCall {
            id: id.clone(),
            call: ToolCall::Mcp { server: STEP_SERVER.into(), tool: format!("scan: {}", phase.replace('_', " ")), input: Some(progress.clone()) },
        });
        self.phase = Some((id, phase.to_owned()));
        events
    }

    fn on_activity(&mut self, activity: &Value) -> Vec<AgentEvent> {
        let text = |key: &str| activity.get(key).and_then(Value::as_str).unwrap_or_default();
        let (id, kind, status, description) = (text("id"), text("kind"), text("status"), text("description"));
        if id.is_empty() {
            return Vec::new();
        }
        let step = format!("codex-security-activity-{id}");
        let mut events = Vec::new();
        if matches!(kind, "tool" | "command") && !self.open.contains_key(id) && !status.is_empty() {
            let call = if kind == "command" {
                ToolCall::Exec { command: description.to_owned(), description: None }
            } else {
                ToolCall::Mcp { server: STEP_SERVER.into(), tool: description.to_owned(), input: activity.get("paths").cloned() }
            };
            events.push(AgentEvent::ToolCall { id: step.clone(), call });
            self.open.insert(id.to_owned(), step.clone());
        }
        if matches!(status, "completed" | "failed") {
            if let Some(step) = self.open.remove(id) {
                events.push(result(step, status == "failed", None));
            }
            if status == "failed" {
                events.push(AgentEvent::Error { message: format!("Codex Security: {}", if description.is_empty() { id } else { description }) });
            }
        }
        events
    }

    fn close_phase(&mut self, failed: bool) -> Vec<AgentEvent> {
        self.phase.take().map(|(id, _)| vec![result(id, failed, None)]).unwrap_or_default()
    }

    /// Every step still open, ended.
    pub fn finish(&mut self, ok: bool) -> Vec<AgentEvent> {
        let mut events = self.close_phase(!ok);
        let mut open: Vec<String> = self.open.drain().map(|(_, step)| step).collect();
        open.sort();
        events.extend(open.into_iter().map(|step| result(step, !ok, None)));
        events
    }
}

fn result(id: String, is_error: bool, output: Option<String>) -> AgentEvent {
    AgentEvent::ToolResult { id, is_error, output, diff: None, preview_paths: Vec::new(), image_payloads: Vec::new(), exit_code: None }
}

// ---------------------------------------------------------------------------
// The terminal receipt
// ---------------------------------------------------------------------------

/// A sealed artifact, checked against its receipt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sealed {
    pub name: String,
    pub path: PathBuf,
}

/// What a finished scan comes to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub status: DoneStatus,
    pub summary: String,
    pub error: Option<String>,
    pub sealed: Vec<Sealed>,
}

/// `relative` under `root`, never out of it.
fn under(root: &Path, relative: &str) -> Option<PathBuf> {
    let mut out = root.to_path_buf();
    for part in Path::new(relative).components() {
        match part {
            Component::Normal(name) => out.push(name),
            Component::CurDir => {}
            _ => return None,
        }
    }
    (out != root).then_some(out)
}

/// The most sealed artifacts a scan names, the most one holds, and the most they
/// all do. The receipts are the scan's to write, and in a VM the guest's.
const RECEIPTS_MOST: usize = 1024;
const ARTIFACT_MOST: u64 = 64 << 20;
const ARTIFACTS_MOST: u64 = 256 << 20;

/// A scan's output folder, held open. A guest may write it, and the folder it is
/// in, while this reads: everything is reached from the folder it is in, one name
/// at a time, and no name that is a link is followed, the output folder's own
/// included.
struct Output {
    /// Its real path, to name what is in it by.
    real: PathBuf,
    #[cfg(unix)]
    held: std::fs::File,
}

impl Output {
    fn open(output: &Path) -> std::io::Result<Self> {
        let (Some(within), Some(name)) = (output.parent(), output.file_name()) else { return Err(std::io::ErrorKind::InvalidInput.into()) };
        let real = std::fs::canonicalize(within)?.join(name);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            // The folder it is in is the machine's own choice, by whatever way.
            let within = std::fs::File::options().read(true).custom_flags(libc::O_DIRECTORY).open(within)?;
            Ok(Self { held: open_in(&within, name, true)?, real })
        }
        #[cfg(not(unix))]
        {
            if std::fs::symlink_metadata(&real)?.file_type().is_symlink() {
                return Err(std::io::Error::other("it is a link"));
            }
            Ok(Self { real })
        }
    }

    /// The regular file at `relative`, open to be read, and its path. `None`: it
    /// leaves the folder, is reached through a link or is no regular file.
    fn file(&self, relative: &str) -> Option<(std::fs::File, PathBuf)> {
        let path = under(&self.real, relative)?;
        let names: Vec<_> = path.strip_prefix(&self.real).ok()?.components().map(|part| part.as_os_str()).collect();
        #[cfg(unix)]
        let file = {
            let (name, folders) = names.split_last()?;
            let mut within = None;
            for folder in folders {
                within = Some(open_in(within.as_ref().unwrap_or(&self.held), folder, true).ok()?);
            }
            open_in(within.as_ref().unwrap_or(&self.held), name, false).ok()?
        };
        // (No guest writes a scan's output there: a scan runs in no VM on Windows.)
        #[cfg(not(unix))]
        let file = {
            let mut walked = self.real.clone();
            for name in names {
                walked.push(name);
                if std::fs::symlink_metadata(&walked).ok()?.file_type().is_symlink() {
                    return None;
                }
            }
            std::fs::File::open(&path).ok()?
        };
        file.metadata().ok()?.is_file().then_some((file, path))
    }
}

/// `name` in the open folder `within`, never through a link and never waited on
/// (a pipe).
#[cfg(unix)]
fn open_in(within: &std::fs::File, name: &std::ffi::OsStr, folder: bool) -> std::io::Result<std::fs::File> {
    use std::os::fd::{AsRawFd, FromRawFd};
    use std::os::unix::ffi::OsStrExt;
    let name = std::ffi::CString::new(name.as_bytes())?;
    let flags = libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC | if folder { libc::O_DIRECTORY } else { 0 };
    // SAFETY: openat(2) on a descriptor held here, with a valid C string.
    let fd = unsafe { libc::openat(within.as_raw_fd(), name.as_ptr(), flags) };
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: a descriptor just opened, owned by nothing else.
    Ok(unsafe { std::fs::File::from_raw_fd(fd) })
}

/// Each `{path, sha256, bytes}` receipt resolved inside the output folder
/// ([`Output`]) and matched against the file there, until `stop`.
fn verify_artifacts(receipts: &[Value], output: &Output, stop: &CancellationToken) -> Result<Vec<Sealed>, String> {
    if receipts.len() > RECEIPTS_MOST {
        return Err(format!("it names more than {RECEIPTS_MOST} sealed artifacts"));
    }
    // All of what they ask for first, before any of it is read.
    let (mut seen, mut whole, mut asked) = (std::collections::HashSet::new(), 0u64, Vec::new());
    for receipt in receipts {
        let name = receipt.get("path").and_then(Value::as_str).ok_or("a sealed artifact names no path")?;
        let place = under(&output.real, name).ok_or_else(|| format!("sealed artifact {name} is outside the scan's output folder"))?;
        if !seen.insert(place) {
            return Err(format!("sealed artifact {name} is named twice"));
        }
        let sha = receipt.get("sha256").and_then(Value::as_str).unwrap_or_default();
        let len = receipt.get("bytes").and_then(Value::as_u64).ok_or_else(|| format!("sealed artifact {name} has a receipt with no size"))?;
        whole = whole.saturating_add(len);
        if len > ARTIFACT_MOST || whole > ARTIFACTS_MOST {
            return Err(format!("sealed artifact {name} is larger than a scan's may be ({} MiB each, {} MiB in all)", ARTIFACT_MOST >> 20, ARTIFACTS_MOST >> 20));
        }
        asked.push((name, sha, len));
    }
    asked
        .into_iter()
        .map(|(name, want_sha, want_len)| {
            let (file, path) = output.file(name).ok_or_else(|| format!("sealed artifact {name} is outside the scan's output folder, a link, or no file"))?;
            let (sha, len) = summed(file, want_len, stop).map_err(|e| format!("sealed artifact {name} cannot be read: {e}"))?;
            if !want_sha.eq_ignore_ascii_case(&sha) || want_len != len {
                return Err(format!("sealed artifact {name} does not match its receipt (changed after sealing)"));
            }
            Ok(Sealed { name: name.to_owned(), path })
        })
        .collect()
}

/// The SHA-256 of `file`, and how much of it was read: no more than one byte past
/// `most`, and no more once `stop` is said.
fn summed(file: std::fs::File, most: u64, stop: &CancellationToken) -> std::io::Result<(String, u64)> {
    use std::io::Read;
    let (mut file, mut sum, mut len, mut part) = (file.take(most.saturating_add(1)), sha2::Sha256::new(), 0, vec![0u8; 64 * 1024]);
    loop {
        if stop.is_cancelled() {
            return Err(std::io::Error::other("the scan was stopped"));
        }
        match file.read(&mut part)? {
            0 => return Ok((hex(&sum.finalize()), len)),
            read => {
                sum.update(&part[..read]);
                len += read as u64;
            }
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The canonical artifacts in the order a person reads them, with labels.
const CANONICAL: [(&str, &str); 5] = [
    ("report.md", "Report"),
    ("findings.json", "Findings"),
    ("coverage.json", "Coverage"),
    ("scan-manifest.json", "Scan manifest"),
    ("artifacts/01_context/threat_model.md", "Threat model"),
];

/// The `run` result as the scan's outcome: its status, the reply naming
/// each artifact by absolute path, and why it failed where it did. It reads the
/// artifacts whole, until `stop`: not for a thread others wait on.
pub fn conclude(result: &Value, output: &Path, stop: &CancellationToken) -> Outcome {
    let status = result.get("status").and_then(Value::as_str).unwrap_or("failed");
    let scan = result.get("scanId").and_then(Value::as_str).map(|id| format!(" (scan {id})")).unwrap_or_default();
    let why = || {
        let execution = result.get("execution");
        [
            result.pointer("/error/message"),
            execution.and_then(|e| e.pointer("/error/message")),
            execution.and_then(|e| e.get("message")),
            result.get("message"),
        ]
        .into_iter()
        .flatten()
        .find_map(Value::as_str)
        .map(crate::redact_secrets)
    };
    match status {
        "completed" => {
            let receipts = result.get("artifacts").and_then(Value::as_array).cloned().unwrap_or_default();
            let held = Output::open(output).map_err(|e| format!("the scan's output folder {} cannot be read: {e}", output.display()));
            match held.and_then(|held| Ok((verify_artifacts(&receipts, &held, stop)?, held))) {
                Ok((sealed, held)) => {
                    let mut lines = vec![format!("Codex Security scan completed{scan}.\n")];
                    for (name, label) in CANONICAL {
                        if let Some(s) = sealed.iter().find(|s| s.name == name) {
                            lines.push(format!("- **{label}:** `{}`", s.path.display()));
                        } else if name.starts_with("artifacts/") {
                            // Part of the output, not always sealed: named as
                            // such, never among the sealed artifacts.
                            if let Some((_, path)) = held.file(name) {
                                lines.push(format!("- **{label}** (not sealed): `{}`", path.display()));
                            }
                        }
                    }
                    let mut sarif: Vec<&Sealed> = sealed.iter().filter(|s| s.name.ends_with(".sarif") || s.name.ends_with(".sarif.json")).collect();
                    sarif.sort_by(|a, b| a.name.cmp(&b.name));
                    for s in sarif {
                        lines.push(format!("- **SARIF:** `{}`", s.path.display()));
                    }
                    lines.push(format!("\nOutput folder: `{}`", output.display()));
                    Outcome { status: DoneStatus::Completed, summary: lines.join("\n"), error: None, sealed }
                }
                Err(e) => Outcome { status: DoneStatus::Errored, summary: format!("Codex Security scan{scan} finished, but its output was not accepted: {e}"), error: Some(e), sealed: Vec::new() },
            }
        }
        "canceled" => Outcome { status: DoneStatus::Interrupted, summary: format!("Codex Security scan{scan} was stopped."), error: None, sealed: Vec::new() },
        "acceptance_unknown" => {
            let e = format!(
                "whether Codex Security's executor accepted the scan{scan} is unknown; it was not run again, and its state and output stay in `{}` to reconcile",
                output.display()
            );
            Outcome { status: DoneStatus::Errored, summary: e.clone(), error: Some(e), sealed: Vec::new() }
        }
        _ => {
            let e = format!("Codex Security scan{scan} failed: {}", why().unwrap_or_else(|| "no reason was given".into()));
            Outcome { status: DoneStatus::Errored, summary: e.clone(), error: Some(e), sealed: Vec::new() }
        }
    }
}

// ---------------------------------------------------------------------------
// Executor
// ---------------------------------------------------------------------------

/// Runs one `execution.run`: the scan's prompt in a Codex thread with the
/// plugin's MCP server and the runtime environment the CLI gives. Its
/// agent's events go to `events` (the thread); the answer is the execution
/// result (`requestId`, `status`, `sessionId`, …).
#[async_trait]
pub trait ScanExecutor: Send + Sync {
    async fn execute(&self, params: Value, cancel: CancellationToken, events: Events) -> Value;
}

/// The execution result for `params`' request.
pub fn execution_result(params: &Value, status: &str, session: Option<&str>, final_response: Option<&str>, error: Option<&str>, usage: Option<Value>) -> Value {
    let mut out = json!({ "requestId": params.get("requestId").cloned().unwrap_or(Value::Null), "status": status });
    if let Some(session) = session {
        out["sessionId"] = session.into();
    }
    if let Some(text) = final_response.filter(|t| !t.is_empty()) {
        out["finalResponse"] = text.into();
    }
    if let Some(message) = error {
        out["message"] = message.into();
        out["error"] = json!({ "code": -32000, "message": message });
    }
    if let Some(usage) = usage {
        out["usage"] = usage;
    }
    out
}

// ---------------------------------------------------------------------------
// The CLI's wire
// ---------------------------------------------------------------------------

/// One hosted scan to run.
pub struct HostedSpec {
    /// The `codex-security` launcher.
    pub cli: PathBuf,
    /// The run's prepared environment (marks included: they are applied as
    /// any driver applies them, [`crate::apply_run_env`]).
    pub env: BTreeMap<String, String>,
    pub repository: PathBuf,
    pub args: ScanArgs,
    pub params: Value,
    pub output: PathBuf,
    /// It runs in an Isolated VM, whose guest writes the output's folder: `cli`
    /// makes that itself, and what is there is read as a guest's.
    pub in_vm: bool,
    pub model: String,
    pub kill_grace: Duration,
}

/// Run `spec` with `executor`: its events, ending with `Done`.
/// Stopping goes as `cancel` to the CLI, asked by the run's teardown
/// (`interrupt`) or by its turn stop (`turn`, [`crate::TurnControl::stop_turn`]):
/// a scan is its one turn.
pub fn run(spec: HostedSpec, executor: Arc<dyn ScanExecutor>, interrupt: CancellationToken, turn: crate::TurnControl) -> BoxStream<'static, Result<AgentEvent, HarnessError>> {
    let (tx, rx) = mpsc::channel(256);
    tokio::spawn(drive(spec, executor, interrupt, turn, tx));
    futures::stream::unfold(rx, |mut rx| async move { rx.recv().await.map(|ev| (ev, rx)) }).boxed()
}

async fn send(tx: &Events, event: AgentEvent) -> bool {
    tx.send(Ok(event)).await.is_ok()
}

async fn done(tx: &Events, status: DoneStatus, result: Option<String>, error: Option<String>, session: &str) {
    let _ = send(tx, AgentEvent::Done { status, result, error, session_id: Some(session.to_owned()) }).await;
}

/// An execution's `requestId`: a non-empty string, or a safe integer as
/// its digits. None: missing or empty.
fn request_id(params: &Value) -> Option<String> {
    match params.get("requestId")? {
        Value::String(id) if !id.trim().is_empty() => Some(id.clone()),
        Value::Number(n) if n.is_i64() || n.is_u64() => Some(n.to_string()),
        _ => None,
    }
}

fn line(value: &Value) -> String {
    let mut text = value.to_string();
    text.push('\n');
    text
}

async fn drive(spec: HostedSpec, executor: Arc<dyn ScanExecutor>, interrupt: CancellationToken, turn: crate::TurnControl, tx: Events) {
    let run_id = spec.params.pointer("/identity/runId").and_then(Value::as_str).unwrap_or("scan").to_owned();
    let session = format!("codex-security-scan-{run_id}");
    if !send(
        &tx,
        AgentEvent::SessionStarted {
            harness: HarnessId::CodexSecurity,
            model: spec.model.clone(),
            tools: Vec::new(),
            cwd: spec.repository.to_string_lossy().into_owned(),
            session_id: session.clone(),
            assistant_message_id: uuid::Uuid::new_v4().to_string(),
        },
    )
    .await
    {
        return;
    }
    if !spec.in_vm
        && let Err(e) = super::home::private_dir(&spec.output)
    {
        let error = format!("Codex Security could not make its output folder {}: {e}", spec.output.display());
        return done(&tx, DoneStatus::Errored, None, Some(error), &session).await;
    }
    let mut cmd = crate::process::Command::new(&spec.cli);
    cmd.args(cli_args(&spec.args));
    cmd.current_dir(&spec.repository);
    crate::compose_child_path_ahead(&mut cmd, &spec.cli, &crate::path_ahead(&spec.env));
    crate::apply_run_env(&mut cmd, &spec.env);
    cmd.stdin(crate::process::Stdio::piped()).stdout(crate::process::Stdio::piped()).stderr(crate::process::Stdio::piped()).kill_on_drop(true);
    crate::process::owned::configure(&mut cmd);
    let child = match crate::process::spawn_agent(&mut cmd) {
        Ok(child) => child,
        Err(e) => {
            let error = crate::executable::spawn_error(e, Some(spec.repository.as_path()), || crate::executable::binary_hint(&spec.cli)).to_string();
            return done(&tx, DoneStatus::Errored, None, Some(error), &session).await;
        }
    };
    let mut child = crate::process::owned::Child::new(child);
    let (Some(mut stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        child.shutdown(spec.kill_grace).await;
        return done(&tx, DoneStatus::Errored, None, Some("codex-security has no stdio".into()), &session).await;
    };
    let stderr_tail = Arc::new(std::sync::Mutex::new(std::collections::VecDeque::<String>::new()));
    if let Some(stderr) = child.stderr.take() {
        let tail = stderr_tail.clone();
        tokio::spawn(async move {
            let mut lines = crate::lossy_lines::lossy_lines(stderr);
            while let Ok(Some(line)) = lines.next_line().await {
                tracing::debug!(target: "zeron_harness::codex_security", "stderr: {line}");
                let mut tail = tail.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if tail.len() == 20 {
                    tail.pop_front();
                }
                tail.push_back(line);
            }
        });
    }
    // One writer: lines go out whole, in order.
    let (write_tx, mut write_rx) = mpsc::unbounded_channel::<String>();
    tokio::spawn(async move {
        while let Some(text) = write_rx.recv().await {
            if stdin.write_all(text.as_bytes()).await.is_err() || stdin.flush().await.is_err() {
                break;
            }
        }
    });
    let _ = write_tx.send(line(&json!({ "jsonrpc": "2.0", "id": RUN_ID, "method": "run", "params": spec.params })));

    let (answer_tx, mut answer_rx) = mpsc::unbounded_channel::<(String, Value, Value)>();
    let executions = CancellationToken::new();
    let mut running: HashMap<String, CancellationToken> = HashMap::new();
    let mut steps = Steps::default();
    let mut lines = crate::lossy_lines::lossy_lines(stdout);
    let mut canceling: Option<tokio::time::Instant> = None;
    let cancel = || line(&json!({ "jsonrpc": "2.0", "method": "cancel", "params": { "id": RUN_ID } }));
    let terminal: Result<Value, String> = loop {
        let deadline = canceling.map(|at| at + CANCEL_GRACE);
        tokio::select! {
            _ = interrupt.cancelled(), if canceling.is_none() => {
                canceling = Some(tokio::time::Instant::now());
                let _ = write_tx.send(cancel());
            }
            _ = turn.stop_requested(), if canceling.is_none() => {
                canceling = Some(tokio::time::Instant::now());
                let _ = write_tx.send(cancel());
            }
            _ = async { tokio::time::sleep_until(deadline.unwrap()).await }, if deadline.is_some() => {
                break Err("Codex Security did not answer the stop within a minute: it was ended".into());
            }
            Some((request, id, result)) = answer_rx.recv() => {
                running.remove(&request);
                let _ = write_tx.send(line(&json!({ "jsonrpc": "2.0", "id": id, "result": result })));
            }
            next = lines.next_line() => {
                let text = match next {
                    Ok(Some(text)) => text,
                    Ok(None) | Err(_) => {
                        let tail = stderr_tail.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter().cloned().collect::<Vec<_>>().join("\n");
                        break Err(format!("codex-security exited before answering the scan{}", if tail.is_empty() { String::new() } else { format!(": {}", crate::redact_secrets(&tail)) }));
                    }
                };
                let Ok(message) = serde_json::from_str::<Value>(&text) else {
                    tracing::debug!(target: "zeron_harness::codex_security", "not JSON-RPC on stdout: {text}");
                    continue;
                };
                match message.get("method").and_then(Value::as_str) {
                    Some("scan.progress") => {
                        for event in message.pointer("/params/event").map(|e| steps.on_event(e)).unwrap_or_default() {
                            if !send(&tx, event).await {
                                executions.cancel();
                            }
                        }
                    }
                    Some("execution.run") => {
                        let id = message.get("id").cloned().unwrap_or(Value::Null);
                        let params = message.get("params").cloned().unwrap_or(Value::Null);
                        let Some(request) = request_id(&params) else {
                            let _ = write_tx.send(line(&json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32602, "message": "execution.run names no requestId" } })));
                            continue;
                        };
                        if running.contains_key(&request) {
                            let _ = write_tx.send(line(&json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32602, "message": format!("execution {request} is already running") } })));
                            continue;
                        }
                        let token = executions.child_token();
                        running.insert(request.clone(), token.clone());
                        let (executor, events, answers) = (executor.clone(), tx.clone(), answer_tx.clone());
                        tokio::spawn(async move {
                            let result = executor.execute(params, token, events).await;
                            let _ = answers.send((request, id, result));
                        });
                    }
                    Some("execution.cancel") => {
                        if let Some(token) = message.get("params").and_then(request_id).and_then(|request| running.get(&request)) {
                            token.cancel();
                        }
                    }
                    Some(other) => {
                        if let Some(id) = message.get("id").cloned() {
                            let _ = write_tx.send(line(&json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": format!("{other} is not supported by this host") } })));
                        }
                    }
                    None if message.get("id").and_then(Value::as_str) == Some(RUN_ID) => {
                        if let Some(result) = message.get("result") {
                            break Ok(result.clone());
                        }
                        let error = message.pointer("/error/message").and_then(Value::as_str).unwrap_or("the scan was refused").to_owned();
                        break Err(crate::redact_secrets(&format!("Codex Security refused the scan: {error}")));
                    }
                    None => {}
                }
            }
        }
    };
    executions.cancel();
    drop(write_tx);
    child.shutdown(spec.kill_grace).await;
    match terminal {
        Ok(result) => {
            // Its artifacts are read whole, on a thread for that, and a stop is
            // heard while they are.
            let stop = CancellationToken::new();
            let _stops = stop.clone().drop_guard();
            let mut concluding = tokio::task::spawn_blocking({
                let (output, stop) = (spec.output.clone(), stop.clone());
                move || conclude(&result, &output, &stop)
            });
            let stopped = || Outcome { status: DoneStatus::Interrupted, summary: "Codex Security scan was stopped before its output was checked.".into(), error: None, sealed: Vec::new() };
            let outcome = tokio::select! {
                biased;
                ended = &mut concluding => ended.unwrap_or_else(|e| {
                    let e = format!("Codex Security's output could not be checked: {e}");
                    Outcome { status: DoneStatus::Errored, summary: e.clone(), error: Some(e), sealed: Vec::new() }
                }),
                _ = interrupt.cancelled(), if canceling.is_none() => stopped(),
                _ = turn.stop_requested(), if canceling.is_none() => stopped(),
                _ = tx.closed() => return,
            };
            for event in steps.finish(outcome.status == DoneStatus::Completed) {
                let _ = send(&tx, event).await;
            }
            let _ = send(&tx, AgentEvent::TextDelta { text: outcome.summary.clone() }).await;
            done(&tx, outcome.status, Some(outcome.summary), outcome.error, &session).await;
        }
        Err(error) if canceling.is_some() => {
            for event in steps.finish(false) {
                let _ = send(&tx, event).await;
            }
            done(&tx, DoneStatus::Interrupted, None, Some(error), &session).await;
        }
        Err(error) => {
            for event in steps.finish(false) {
                let _ = send(&tx, event).await;
            }
            done(&tx, DoneStatus::Errored, None, Some(error), &session).await;
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn options(pairs: Value) -> serde_json::Map<String, Value> {
        pairs.as_object().unwrap().clone()
    }

    /// The commit is said, and nothing the repository's config names is run
    /// to find it, one that is missing from a partial clone included.
    #[cfg(unix)]
    #[tokio::test]
    async fn the_revision_is_read_without_the_repositorys_config() {
        let tmp = tempfile::tempdir().unwrap();
        let hostile = pill_git_confine::testing::Hostile::make(tmp.path(), false);
        assert_eq!(head_revision(&hostile.root).await.unwrap(), hostile.commit);
        hostile.lose_head();
        hostile.plain(&["rev-parse", "--verify", "HEAD^{commit}"]);
        assert!(hostile.ran().contains("ssh"), "plain git fetches it: {:?}", hostile.ran());
        hostile.forget();
        assert!(head_revision(&hostile.root).await.unwrap_err().contains("has none"));
        assert!(hostile.ran().is_empty(), "ran {:?}", hostile.ran());
        assert!(head_revision(tmp.path()).await.is_err(), "in no repository");
    }

    /// Review 1 P2-1 / Minor (d): what a scan covers comes from structured
    /// options alone, every value checked; a ref never reads as an option.
    #[test]
    fn scan_options_say_what_the_scan_covers_and_refuse_what_hosting_cannot_run() {
        assert_eq!(scan_args(&options(json!({}))).unwrap(), ScanArgs::default());
        assert_eq!(
            scan_args(&options(json!({PATHS_OPTION: ["services/api", "web", "web"], EXCLUDE_OPTION: "services/api/generated\n\n", OWNER_SUGGESTIONS_OPTION: "true"}))).unwrap(),
            ScanArgs { diff: None, paths: vec!["services/api".into(), "web".into()], exclude: vec!["services/api/generated".into()], owner_suggestions: true }
        );
        let diff = scan_args(&options(json!({DIFF_OPTION: " origin/main "}))).unwrap();
        assert_eq!(diff.diff.as_deref(), Some("origin/main"));
        assert_eq!(cli_args(&diff), ["scan", "--host", "--diff=origin/main"]);
        assert_eq!(cli_args(&ScanArgs::default()), ["scan", "--host"]);
        for bad in [json!("--output=/etc/x"), json!("-x"), json!("a b"), json!("main..evil"), json!(3)] {
            assert!(scan_args(&options(json!({DIFF_OPTION: bad.clone()}))).is_err(), "{bad}");
        }
        assert!(scan_args(&options(json!({PATHS_OPTION: ["--json"]}))).is_err());
        assert!(scan_args(&options(json!({PATHS_OPTION: [1]}))).is_err());
        assert!(scan_args(&options(json!({OWNER_SUGGESTIONS_OPTION: "yes"}))).is_err());
        assert!(scan_args(&options(json!({DIFF_OPTION: "main", PATHS_OPTION: ["a"]}))).is_err());
        let mut request = crate::codex_security::test_request();
        assert_eq!(mode(&request), Ok(Mode::Interactive));
        request.model_options.insert(MODE_OPTION.into(), MODE_HOSTED.into());
        assert_eq!(mode(&request), Ok(Mode::Hosted));
        assert!(is_hosted(&request));
        for refused in ["deep", "working_tree", "validate", "patch"] {
            request.model_options.insert(MODE_OPTION.into(), refused.into());
            assert!(mode(&request).unwrap_err().contains("interactive"), "{refused}");
            assert!(!is_hosted(&request));
        }
    }

    #[test]
    fn run_params_are_protocol_v2_with_folders_outside_the_repository() {
        let identity = Identity { run_id: "r1".into(), attempt_id: "1".into(), build_id: "b".into() };
        let whole = run_params(&ScanArgs::default(), "/repo", &"a".repeat(40), Path::new("/data/threads/t/codex-security-out/r1"), Path::new("/data/homes/codex-security/state"), "gpt-6-sol", "high", &identity);
        assert_eq!(whole["version"], 2);
        assert_eq!(whole["outputDirectory"], "/data/threads/t/codex-security-out/r1");
        assert_eq!(whole["stateDirectory"], "/data/homes/codex-security/state");
        assert_eq!(whole["identity"], json!({"runId": "r1", "attemptId": "1", "buildId": "b"}));
        assert!(whole.get("scope").is_none(), "no scope: the whole repository");
        let scoped = run_params(&ScanArgs { paths: vec!["a".into()], exclude: vec!["a/gen".into()], ..ScanArgs::default() }, "/repo", "x", Path::new("/o"), Path::new("/s"), "m", "low", &identity);
        assert_eq!(scoped["scope"], json!({"paths": ["a"], "excludePaths": ["a/gen"]}));
        assert_eq!(effort(None), "high");
        assert_eq!(effort(Some(ReasoningLevel::Minimal)), "low");
    }

    /// The fixture upstream ships (`schemas/hosted-scan-v2.fixture.json`):
    /// its progress notification as a step, then the scan's end.
    #[test]
    fn scan_progress_becomes_thread_activity_steps() {
        let mut steps = Steps::default();
        let progress = |phase: &str| json!({"type": "progress", "progress": {"phase": phase, "filesCompleted": 1, "filesTotal": 2}});
        let first = steps.on_event(&progress("discovery"));
        assert!(matches!(&first[..], [AgentEvent::ToolCall { call: ToolCall::Mcp { server, tool, .. }, .. }] if server == "codex_security" && tool == "scan: discovery"), "{first:?}");
        assert!(steps.on_event(&progress("discovery")).is_empty(), "a count within a phase is no new step");
        let next = steps.on_event(&progress("threat_model"));
        assert!(matches!(&next[..], [AgentEvent::ToolResult { is_error: false, .. }, AgentEvent::ToolCall { call: ToolCall::Mcp { tool, .. }, .. }] if tool == "scan: threat model"), "{next:?}");
        let started = steps.on_event(&json!({"type": "activity", "activity": {"id": "a1", "kind": "command", "status": "running", "description": "rg -n auth", "paths": []}}));
        assert!(matches!(&started[..], [AgentEvent::ToolCall { call: ToolCall::Exec { command, .. }, .. }] if command == "rg -n auth"));
        let ended = steps.on_event(&json!({"type": "activity", "activity": {"id": "a1", "kind": "command", "status": "completed", "description": "rg -n auth", "paths": []}}));
        assert!(matches!(&ended[..], [AgentEvent::ToolResult { is_error: false, .. }]));
        let cleanup = steps.on_event(&json!({"type": "activity", "activity": {"id": "runtime.cleanup", "kind": "message", "status": "failed", "description": "temporary files were left", "paths": []}}));
        assert!(matches!(&cleanup[..], [AgentEvent::Error { message }] if message.contains("temporary files")));
        assert!(steps.on_event(&json!({"type": "unknown"})).is_empty());
        let end = steps.finish(true);
        assert!(matches!(&end[..], [AgentEvent::ToolResult { is_error: false, .. }]));
    }

    fn concluded(result: &Value, output: &Path) -> Outcome {
        conclude(result, output, &CancellationToken::new())
    }

    fn verified(receipts: &[Value], output: &Path) -> Result<Vec<Sealed>, String> {
        verify_artifacts(receipts, &Output::open(output).map_err(|e| e.to_string())?, &CancellationToken::new())
    }

    fn seal(dir: &Path, name: &str, body: &str) -> Value {
        let path = dir.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, body).unwrap();
        json!({"path": name, "sha256": hex(&sha2::Sha256::digest(body.as_bytes())), "bytes": body.len()})
    }

    #[test]
    fn a_completed_scan_names_its_sealed_artifacts_once_they_match_their_receipts() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path();
        let real = std::fs::canonicalize(out).unwrap();
        let receipts: Vec<Value> = [("scan-manifest.json", "{}"), ("findings.json", "[]"), ("coverage.json", "{}"), ("report.md", "# Report\n"), ("results.sarif", "{}")]
            .iter()
            .map(|(n, b)| seal(out, n, b))
            .collect();
        std::fs::create_dir_all(out.join("artifacts/01_context")).unwrap();
        std::fs::write(out.join("artifacts/01_context/threat_model.md"), "# Threat model\n").unwrap();
        let result = json!({"version": 2, "status": "completed", "scanId": "scan-1", "artifacts": receipts});
        let outcome = concluded(&result, out);
        assert_eq!(outcome.status, DoneStatus::Completed, "{outcome:?}");
        for name in ["report.md", "findings.json", "coverage.json", "scan-manifest.json", "results.sarif"] {
            assert!(outcome.summary.contains(&real.join(name).display().to_string()), "{name}: {}", outcome.summary);
            assert!(outcome.sealed.iter().any(|s| s.name == name), "{name}");
        }
        // Review 1 P2-4: an unsealed threat model is named as such, never
        // among the sealed artifacts.
        assert!(outcome.summary.contains("(not sealed)") && outcome.summary.contains("threat_model.md"), "{}", outcome.summary);
        assert!(!outcome.sealed.iter().any(|s| s.name.contains("threat_model")), "{:?}", outcome.sealed);
        assert!(outcome.summary.find("Report").unwrap() < outcome.summary.find("Findings").unwrap(), "the report first");
        // A file changed after sealing, or a receipt outside the folder.
        std::fs::write(out.join("findings.json"), "[{}]").unwrap();
        let changed = concluded(&result, out);
        assert_eq!(changed.status, DoneStatus::Errored);
        assert!(changed.error.unwrap().contains("findings.json does not match"));
        let escaping = json!({"status": "completed", "artifacts": [{"path": "../etc/passwd", "sha256": "", "bytes": 0}]});
        assert!(concluded(&escaping, out).error.unwrap().contains("outside"));
    }

    /// Review 1 P2-4: a link inside the output folder never seals a file
    /// outside it, even one whose bytes match the receipt; nor does an
    /// unsealed threat model reached through a link get named.
    #[test]
    #[cfg(unix)]
    fn a_link_out_of_the_output_folder_never_counts_as_sealed() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("out");
        let elsewhere = dir.path().join("elsewhere");
        std::fs::create_dir_all(&out).unwrap();
        std::fs::create_dir_all(elsewhere.join("01_context")).unwrap();
        let receipt = seal(&elsewhere, "report.md", "# Not the scan's\n");
        std::os::unix::fs::symlink(elsewhere.join("report.md"), out.join("report.md")).unwrap();
        let outcome = concluded(&json!({"status": "completed", "artifacts": [receipt]}), &out);
        assert_eq!(outcome.status, DoneStatus::Errored, "{outcome:?}");
        assert!(outcome.error.unwrap().contains("link"));
        // A linked folder on the way is refused too.
        std::fs::create_dir_all(out.join("real")).unwrap();
        let receipt = seal(&elsewhere, "01_context/findings.json", "[]");
        std::os::unix::fs::symlink(elsewhere.join("01_context"), out.join("artifacts")).unwrap();
        let receipt = json!({"path": "artifacts/findings.json", "sha256": receipt["sha256"], "bytes": receipt["bytes"]});
        assert_eq!(concluded(&json!({"status": "completed", "artifacts": [receipt]}), &out).status, DoneStatus::Errored);
        // `artifacts/01_context/threat_model.md` exists, through the link.
        std::fs::create_dir_all(elsewhere.join("01_context/01_context")).unwrap();
        std::fs::write(elsewhere.join("01_context/01_context/threat_model.md"), "x").unwrap();
        assert!(out.join("artifacts/01_context/threat_model.md").is_file());
        let empty = concluded(&json!({"status": "completed", "artifacts": []}), &out);
        assert_eq!(empty.status, DoneStatus::Completed);
        assert!(!empty.summary.contains("threat_model"), "a linked threat model is never named: {}", empty.summary);
    }

    /// A folder a guest writes: a pipe in an artifact's place is not waited on,
    /// and no more is read than its receipt says there is.
    #[cfg(unix)]
    #[test]
    fn a_pipe_or_an_endless_file_in_an_artifacts_place_is_no_artifact() {
        let dir = tempfile::tempdir().unwrap();
        let receipt = seal(dir.path(), "report.md", "# Report");
        assert_eq!(verified(std::slice::from_ref(&receipt), dir.path()).unwrap().len(), 1);
        let at = dir.path().join("report.md");
        std::fs::File::options().write(true).open(&at).unwrap().set_len(1 << 40).unwrap();
        assert!(verified(std::slice::from_ref(&receipt), dir.path()).is_err());
        std::fs::remove_file(&at).unwrap();
        assert!(std::process::Command::new("mkfifo").arg(&at).status().unwrap().success());
        assert!(verified(&[receipt], dir.path()).is_err());
    }

    /// The output folder is a guest's to make: a link in its place leads nowhere,
    /// though what is there is what the receipt says, and neither does one in the
    /// place of a folder in it.
    #[cfg(unix)]
    #[test]
    fn a_link_in_the_output_folders_own_place_is_not_followed() {
        let dir = tempfile::tempdir().unwrap();
        let private = dir.path().join("private");
        let receipts = [seal(&private, "report.md", "# Of this machine\n"), seal(&private, "deep/er/findings.json", "[]")];
        std::fs::create_dir_all(private.join("artifacts/01_context")).unwrap();
        std::fs::write(private.join("artifacts/01_context/threat_model.md"), "x").unwrap();
        assert_eq!(verified(&receipts, &private).unwrap().len(), 2, "as they are where they are");
        let out = dir.path().join("out");
        std::os::unix::fs::symlink(&private, &out).unwrap();
        for receipts in [&receipts[..], &[]] {
            let outcome = concluded(&json!({"status": "completed", "artifacts": receipts}), &out);
            assert_eq!(outcome.status, DoneStatus::Errored, "{outcome:?}");
            assert!(!outcome.summary.contains("threat_model") && outcome.sealed.is_empty(), "{outcome:?}");
        }
        // Nor one between it and the file, at any depth.
        for (link, to) in [("deep", private.join("deep")), ("deep/er", private.join("deep/er"))] {
            let out = dir.path().join(format!("out-{}", link.len()));
            std::fs::create_dir_all(out.join(link).parent().unwrap()).unwrap();
            std::os::unix::fs::symlink(to, out.join(link)).unwrap();
            assert!(out.join("deep/er/findings.json").is_file(), "there through the link");
            assert!(verified(&receipts[1..], &out).unwrap_err().contains("a link"), "{link}");
        }
    }

    /// A folder swapped for a link once it was looked at: what is read is what was
    /// opened, not what its name has come to lead to.
    #[cfg(unix)]
    #[test]
    fn an_output_folder_swapped_for_a_link_is_read_as_it_was_opened() {
        let dir = tempfile::tempdir().unwrap();
        let (out, private) = (dir.path().join("out"), dir.path().join("private"));
        let receipt = seal(&out, "report.md", "# The scan's\n");
        let others = seal(&private, "report.md", "# Of this machine\n");
        let held = Output::open(&out).unwrap();
        std::fs::rename(&out, dir.path().join("moved")).unwrap();
        std::os::unix::fs::symlink(&private, &out).unwrap();
        let stop = CancellationToken::new();
        assert!(verify_artifacts(&[others], &held, &stop).is_err());
        assert_eq!(verify_artifacts(&[receipt], &held, &stop).unwrap().len(), 1);
    }

    /// What a receipt says is a guest's word: no more is read for it than a scan
    /// has, however much is there, and nothing is read twice or once stopped.
    #[test]
    fn receipts_past_what_a_scan_has_are_refused_before_they_are_read() {
        let dir = tempfile::tempdir().unwrap();
        let sparse = |name: &str, bytes: u64| {
            std::fs::File::create(dir.path().join(name)).unwrap().set_len(bytes).unwrap();
            json!({"path": name, "sha256": "", "bytes": bytes})
        };
        let started = std::time::Instant::now();
        assert!(verified(&[sparse("huge", 1 << 40)], dir.path()).unwrap_err().contains("larger"));
        assert!(verified(&[json!({"path": "huge", "sha256": "", "bytes": u64::MAX})], dir.path()).unwrap_err().contains("larger"));
        assert!(started.elapsed() < Duration::from_secs(5), "none of it was read");
        // Each small enough, and too much together.
        let zeros = hex(&sha2::Sha256::digest(vec![0u8; 1024]));
        let small = |n: usize| json!({"path": format!("s{n}"), "sha256": zeros, "bytes": 1024});
        std::fs::write(dir.path().join("s0"), vec![0u8; 1024]).unwrap();
        let most = |n: u64| json!({"path": format!("none-{n}"), "sha256": "", "bytes": ARTIFACT_MOST});
        let many: Vec<Value> = (0..=ARTIFACTS_MOST / ARTIFACT_MOST).map(most).collect();
        assert!(verified(&many, dir.path()).unwrap_err().contains("larger"));
        assert!(verified(&many[1..], dir.path()).unwrap_err().contains("no file"), "as much as a scan may hold is looked for");
        let output = Output::open(dir.path()).unwrap();
        // The same file by either name of it, and more names than there are files.
        for again in ["s0", "./s0"] {
            let again = json!({"path": again, "sha256": zeros, "bytes": 1024});
            assert!(verified(&[small(0), again], dir.path()).unwrap_err().contains("twice"));
        }
        assert!(verified(&vec![small(0); RECEIPTS_MOST + 1], dir.path()).unwrap_err().contains("more than"));
        let stop = CancellationToken::new();
        assert_eq!(verify_artifacts(&[small(0)], &output, &stop).unwrap().len(), 1);
        stop.cancel();
        assert!(verify_artifacts(&[small(0)], &output, &stop).unwrap_err().contains("stopped"));
    }

    #[test]
    fn failed_canceled_and_unknown_receipts_say_so() {
        let out = Path::new("/o");
        let failed = concluded(&json!({"status": "failed", "execution": {"status": "failed", "message": "model quota with sk-abcdefghijklmnopqrstuvwxyz0123456789"}}), out);
        assert_eq!(failed.status, DoneStatus::Errored);
        assert!(failed.error.as_deref().unwrap().contains("model quota"));
        assert!(!failed.error.as_deref().unwrap().contains("sk-abcdefghijklmnopqrstuvwxyz0123456789"), "secrets are redacted");
        assert_eq!(concluded(&json!({"status": "canceled"}), out).status, DoneStatus::Interrupted);
        let unknown = concluded(&json!({"status": "acceptance_unknown", "scanId": "s"}), out);
        assert_eq!(unknown.status, DoneStatus::Errored);
        assert!(unknown.summary.contains("not run again"));
    }

    #[test]
    fn an_execution_result_carries_the_request_id_and_what_happened() {
        let params = json!({"requestId": "request-1"});
        assert_eq!(
            execution_result(&params, "completed", Some("th-1"), Some("done"), None, Some(json!({"input_tokens": 12}))),
            json!({"requestId": "request-1", "status": "completed", "sessionId": "th-1", "finalResponse": "done", "usage": {"input_tokens": 12}})
        );
        let failed = execution_result(&params, "failed", None, None, Some("boom"), None);
        assert_eq!(failed["error"], json!({"code": -32000, "message": "boom"}));
    }

    /// Never asked: the stand-in CLI below calls back no execution.
    struct NoExecutor;

    #[async_trait]
    impl ScanExecutor for NoExecutor {
        async fn execute(&self, params: Value, _cancel: CancellationToken, _events: Events) -> Value {
            panic!("no execution was expected: {params}");
        }
    }

    /// A stand-in `codex-security scan --host`: it notes its arguments and
    /// the `run` request, then answers at once (a progress event, then a
    /// completed receipt naming no artifact), or with `FAKE_MODE=wait`
    /// waits for `cancel` and answers it with a canceled receipt.
    #[cfg(unix)]
    pub(crate) fn fake_cli(dir: &Path) -> PathBuf {
        let cli = dir.join("codex-security");
        crate::test_exec::exec_ready_source(
            &cli,
            r#"#!/bin/sh
printf '%s\n' "$@" > "$FAKE_OUT/args"
IFS= read -r run
printf '%s\n' "$run" > "$FAKE_OUT/run"
echo '{"jsonrpc":"2.0","method":"scan.progress","params":{"id":"run","event":{"type":"progress","progress":{"phase":"discovery","filesCompleted":0,"filesTotal":1}}}}'
if [ "$FAKE_MODE" = wait ]; then
  while IFS= read -r msg; do
    case "$msg" in *'"method":"cancel"'*) echo cancel > "$FAKE_OUT/canceled"; echo '{"jsonrpc":"2.0","id":"run","result":{"version":2,"status":"canceled","scanId":"scan-1"}}'; exit 0;; esac
  done
  exit 0
fi
echo '{"jsonrpc":"2.0","id":"run","result":{"version":2,"status":"completed","scanId":"scan-1","artifacts":[]}}'
"#,
        );
        cli
    }

    #[cfg(unix)]
    fn spec(dir: &Path, args: ScanArgs, wait: bool) -> HostedSpec {
        let identity = Identity { run_id: "r1".into(), attempt_id: "1".into(), build_id: "b".into() };
        let output = dir.join("out/r1");
        let params = run_params(&args, &dir.to_string_lossy(), &"a".repeat(40), &output, &dir.join("state"), "gpt-6-sol", "high", &identity);
        let mut env = BTreeMap::new();
        env.insert("FAKE_OUT".to_owned(), dir.to_string_lossy().into_owned());
        if wait {
            env.insert("FAKE_MODE".to_owned(), "wait".to_owned());
        }
        HostedSpec { cli: fake_cli(dir), env, repository: dir.to_owned(), args, params, output, in_vm: false, model: "gpt-6-sol".into(), kill_grace: Duration::from_millis(200) }
    }

    /// The CLI is given `scan --host --diff=<ref>` and the `run` request;
    /// its progress becomes a step and its receipt the run's end.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_hosted_scan_drives_the_cli_and_ends_with_its_receipt() {
        let dir = tempfile::tempdir().unwrap();
        let args = scan_args(&options(json!({DIFF_OPTION: "origin/main"}))).unwrap();
        let events: Vec<AgentEvent> = run(spec(dir.path(), args, false), Arc::new(NoExecutor), CancellationToken::new(), crate::TurnControl::default())
            .map(|e| e.unwrap())
            .collect()
            .await;
        assert_eq!(std::fs::read_to_string(dir.path().join("args")).unwrap(), "scan\n--host\n--diff=origin/main\n");
        let sent: Value = serde_json::from_str(&std::fs::read_to_string(dir.path().join("run")).unwrap()).unwrap();
        assert_eq!((sent["id"].as_str(), sent["method"].as_str(), sent["params"]["version"].as_u64()), (Some("run"), Some("run"), Some(2)));
        assert!(matches!(&events[0], AgentEvent::SessionStarted { harness: HarnessId::CodexSecurity, .. }), "{events:?}");
        assert!(events.iter().any(|e| matches!(e, AgentEvent::ToolCall { call: ToolCall::Mcp { tool, .. }, .. } if tool == "scan: discovery")));
        assert!(matches!(events.last(), Some(AgentEvent::Done { status: DoneStatus::Completed, .. })), "{events:?}");
    }

    /// Review 1 P2-3: the turn's stop (the member's Stop) sends `cancel` at
    /// once, and the canceled receipt ends the turn stopped.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_turn_stop_cancels_the_scan_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let turn = crate::TurnControl::default();
        let interrupt = CancellationToken::new();
        let mut stream = run(spec(dir.path(), ScanArgs::default(), true), Arc::new(NoExecutor), interrupt.clone(), turn.clone());
        let ended = tokio::time::timeout(Duration::from_secs(20), async {
            while let Some(event) = stream.next().await {
                match event.unwrap() {
                    AgentEvent::ToolCall { .. } => turn.stop_turn(),
                    AgentEvent::Done { status, .. } => return status,
                    _ => {}
                }
            }
            panic!("the stream ended with no Done");
        })
        .await
        .expect("stopped well before the minute's grace");
        assert_eq!(ended, DoneStatus::Interrupted);
        assert!(dir.path().join("canceled").is_file(), "the CLI was sent cancel");
        assert!(!interrupt.is_cancelled(), "the turn stop alone did it");
    }

    /// Review 2 Minor (CS-2 P3): a list option is repository-relative: an
    /// absolute path, a Windows drive or UNC root, or a `..` part (either
    /// separator) is refused, never handed to the CLI.
    #[test]
    fn list_options_refuse_paths_that_leave_the_repository() {
        for bad in [
            "/etc/passwd",
            "\\abs",
            "C:\\Windows",
            "c:/x",
            "C:relative",
            "\\\\server\\share",
            "//server/share",
            "..",
            "../x",
            "src/../../x",
            "src\\..\\..\\x",
            "src/ .. /x",
        ] {
            let err = scan_args(&options(json!({PATHS_OPTION: [bad]}))).unwrap_err();
            assert!(err.contains("is not a repository-relative path"), "{bad}: {err}");
            assert!(scan_args(&options(json!({EXCLUDE_OPTION: bad}))).is_err(), "{bad}");
        }
        let ok = scan_args(&options(json!({PATHS_OPTION: ["src/auth", "lib/a..b.rs", "./docs"], EXCLUDE_OPTION: "vendor\ntests/fixtures"}))).unwrap();
        assert_eq!(ok.paths, ["src/auth", "lib/a..b.rs", "./docs"]);
        assert_eq!(ok.exclude, ["vendor", "tests/fixtures"]);
    }

    /// Answers each execution in turn, completed then failed, counting them.
    #[cfg(unix)]
    struct Alternating(std::sync::atomic::AtomicUsize);

    #[cfg(unix)]
    #[async_trait]
    impl ScanExecutor for Alternating {
        async fn execute(&self, params: Value, _cancel: CancellationToken, _events: Events) -> Value {
            let n = self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let status = if n.is_multiple_of(2) { "completed" } else { "failed" };
            execution_result(&params, status, Some("th-1"), None, (status == "failed").then_some("boom"), None)
        }
    }

    /// Review 2 Minor (h): a malformed `execution.run` (no `requestId`) is
    /// answered with JSON-RPC `-32602`, and an execution that completed or
    /// failed leaves the running set, so the CLI may run the same request
    /// again (never refused as "already running").
    #[cfg(unix)]
    #[tokio::test]
    async fn malformed_executions_are_refused_and_finished_ones_are_pruned() {
        let dir = tempfile::tempdir().unwrap();
        let cli = dir.path().join("codex-security-executions");
        crate::test_exec::exec_ready_source(
            &cli,
            r#"#!/bin/sh
IFS= read -r run
echo '{"jsonrpc":"2.0","id":10,"method":"execution.run","params":{"scanId":"scan-1"}}'
IFS= read -r reply; printf '%s\n' "$reply" >> "$FAKE_OUT/replies"
for n in 11 12 13; do
  echo '{"jsonrpc":"2.0","id":'$n',"method":"execution.run","params":{"requestId":"req-1","scanId":"scan-1"}}'
  IFS= read -r reply; printf '%s\n' "$reply" >> "$FAKE_OUT/replies"
done
echo '{"jsonrpc":"2.0","id":"run","result":{"version":2,"status":"completed","scanId":"scan-1","artifacts":[]}}'
"#,
        );
        let mut hosted = spec(dir.path(), ScanArgs::default(), false);
        hosted.cli = cli;
        let executor = Arc::new(Alternating(std::sync::atomic::AtomicUsize::new(0)));
        let events: Vec<AgentEvent> = tokio::time::timeout(
            Duration::from_secs(20),
            run(hosted, executor.clone(), CancellationToken::new(), crate::TurnControl::default()).map(|e| e.unwrap()).collect::<Vec<AgentEvent>>(),
        )
        .await
        .expect("the scan ended");
        assert!(matches!(events.last(), Some(AgentEvent::Done { status: DoneStatus::Completed, .. })), "{events:?}");
        let replies: Vec<Value> = std::fs::read_to_string(dir.path().join("replies"))
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(replies.len(), 4, "{replies:?}");
        assert_eq!((replies[0]["id"].as_u64(), replies[0]["error"]["code"].as_i64()), (Some(10), Some(-32602)), "{replies:?}");
        assert!(replies[0].get("result").is_none());
        for (reply, (id, status)) in replies[1..].iter().zip([(11, "completed"), (12, "failed"), (13, "completed")]) {
            assert!(reply.get("error").is_none(), "a finished execution was still running: {reply}");
            assert_eq!(reply["id"].as_u64(), Some(id), "{reply}");
            assert_eq!(reply["result"]["requestId"], "req-1", "{reply}");
            assert_eq!(reply["result"]["status"], status, "{reply}");
        }
        assert_eq!(executor.0.load(std::sync::atomic::Ordering::SeqCst), 3);
    }

    /// `PATH` may name the folder git is started in ahead of the system's.
    #[cfg(unix)]
    #[test]
    fn a_git_planted_in_the_checkout_is_never_run() {
        let test = "a_git_planted_in_the_checkout_is_never_run";
        pill_git_confine::testing::with_a_planted_git(module_path!(), test, |planted| {
            let run = tokio::runtime::Runtime::new().unwrap();
            assert_eq!(run.block_on(head_revision(&planted.root)).unwrap(), planted.commit);
        });
    }
}
