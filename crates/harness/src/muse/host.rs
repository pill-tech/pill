//! One owned `muse serve` host: spawn, the `initialize` handshake, calls,
//! and the host's own requests.
use super::rpc::{Client, Failure, Inbound, Transport};
use crate::{
    HarnessError,
    process::{Command, Stdio, owned::Child},
};
use serde_json::{Value, json};
use std::{path::Path, time::Duration};

/// The protocol envelope this driver speaks.
const SCHEMA_VERSION: u64 = 1;

/// How long a host that is gone may take to flush its last stderr lines
/// into the tail before the run's error is said without them (Zed's
/// `EXIT_DRAIN_TIMEOUT`, shared by every harness as
/// [`crate::EXIT_DRAIN_TIMEOUT`]). [`Host::drain_stderr`] joins the stderr
/// reader for at most this long; a grandchild that inherited stderr can
/// hold the pipe open for as long as it lives.
pub(super) const STDERR_DRAIN: Duration = crate::EXIT_DRAIN_TIMEOUT;

/// How the host is launched.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    /// A coding session, sandboxed unless the run auto-approves everything.
    ///
    /// `trusted`: the workspace's rules and skills load, and Muse has its
    /// subagents; the commands in its `.muse/hooks.json` run, outside the
    /// sandbox and unasked; the MCP servers it names are kept out
    /// ([`super::own_servers`]). Never said for a run in an Isolated VM, whose
    /// folder is not trusted: `pill-node vm-exec` gives the trust there itself,
    /// where a policy in the VM keeps those hooks from running, and where it is
    /// not there Muse goes without all four, also in a session a trusted one
    /// stored. Live-probed on 1.5.1, 1.5.4 and 1.5.5.
    Session { sandbox: bool, trusted: bool },
    /// Model discovery and title generation: no shell, no writes, no log.
    ReadOnly,
}

impl Mode {
    fn args(self) -> Vec<&'static str> {
        match self {
            Mode::Session { sandbox, trusted } => {
                let mut args = vec!["serve"];
                if trusted {
                    args.push("--trust-workspace");
                }
                if !sandbox {
                    args.push("--disable-sandbox");
                }
                args
            }
            Mode::ReadOnly => vec![
                "serve",
                "--disable-shell",
                "--disable-write",
                "--no-session-log",
            ],
        }
    }
}

pub(super) struct Host {
    pub child: Child,
    pub transport: Transport,
    pub tail: crate::StderrTail,
    stderr_task: tokio::task::JoinHandle<()>,
    exit_deadline: Option<tokio::time::Instant>,
    /// Capabilities the host granted at `initialize` (`sessionMcp`, …).
    pub granted: Vec<String>,
    /// The host's `serverInfo.version`, for the log.
    pub version: Option<String>,
}

impl Drop for Host {
    fn drop(&mut self) {
        self.stderr_task.abort();
    }
}

impl Host {
    pub fn spawn(
        exe: &Path,
        cwd: &Path,
        mode: Mode,
        run_env: &std::collections::BTreeMap<String, String>,
    ) -> Result<Self, HarnessError> {
        let mut cmd = Command::new(exe);
        crate::process::owned::configure(&mut cmd);
        crate::compose_child_path(&mut cmd, exe);
        // An inherited API key would silently replace the user's own Muse
        // login; a run's explicit one (a Cloud device's) still wins below.
        // Zeron updates Muse itself: no background self-update mid-session.
        cmd.env_remove("META_API_KEY")
            .env("MUSE_NO_AUTO_UPDATE", "1");
        crate::apply_run_env(&mut cmd, run_env);
        // After the run's own: nothing it sets turns this off.
        if matches!(mode, Mode::Session { .. }) {
            cmd.env(super::own_servers::ADMISSION_ENV, "1");
        }
        cmd.args(mode.args())
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let mut child = Child::new(crate::process::spawn_agent(&mut cmd).map_err(|e| {
            crate::executable::spawn_error(e, Some(cwd), || crate::executable::binary_hint(exe))
        })?);
        let tail = crate::StderrTail::default();
        let mut lines = crate::lossy_lines::LossyLines::new(child.stderr.take().expect("piped stderr"));
        let stderr = tail.clone();
        let stderr_task = tokio::spawn(async move {
            while let Ok(Some(line)) = lines.next_line().await {
                stderr.push(&line);
            }
            stderr.close();
        });
        let transport = Transport::new(
            child.stdin.take().expect("piped stdin"),
            child.stdout.take().expect("piped stdout"),
        );
        Ok(Self {
            child,
            transport,
            tail,
            stderr_task,
            exit_deadline: None,
            granted: Vec::new(),
            version: None,
        })
    }

    pub fn client(&self) -> Client {
        self.transport.client.clone()
    }

    /// The SS1.4 handshake: `initialize`, the envelope check, `initialized`.
    pub async fn initialize(&mut self, read_only: bool) -> Result<(), HarnessError> {
        self.initialize_with(read_only, false).await
    }

    /// [`Self::initialize`], opting into Muse's experimental surface when
    /// `experimental`. As of Muse Code 1.4.28 only the account surface
    /// (`account/read`, `account/loginStart`, `account/loginCancel`,
    /// `account/logout` and the `account/loginCompleted` / `account/changed`
    /// notifications) is still experimental-only, so the account host
    /// ([`super::account`]) opts in; a coding session does for
    /// `admitSessionMcpServers` ([`super::own_servers`]). `usage/read`, `usage/changed`,
    /// `session/setReasoningEffort`, `turn/steer`, `turn/modelAttemptStarted`,
    /// `turn/retryScheduled`, `turn/modelRetryScheduled`,
    /// `turn/foregroundCompleted`, `session/closed`,
    /// `session/viewHealthChanged` and `session/modelRouteUnserved` are all
    /// stable v1.
    pub async fn initialize_with(
        &mut self,
        read_only: bool,
        experimental: bool,
    ) -> Result<(), HarnessError> {
        let result = self
            .call(
                "initialize",
                json!({
                    "clientInfo": {
                        "name": "pill",
                        "title": "pill.dev",
                        "version": env!("CARGO_PKG_VERSION"),
                    },
                    "capabilities": {
                        "requestedCapabilities": if read_only { json!([]) } else { json!(["sessionMcp"]) },
                        "experimentalApi": experimental,
                    },
                }),
                &mut Vec::new(),
            )
            .await?
            .map_err(|failure| failed("initialize", &failure))?;
        if result["schema"]["version"].as_u64() != Some(SCHEMA_VERSION) {
            return Err(HarnessError::Protocol(
                "Muse speaks an unsupported protocol version; update Pill or Muse Code".into(),
            ));
        }
        self.version = result["serverInfo"]["version"].as_str().map(str::to_owned);
        tracing::debug!(
            target: "zeron_harness::muse",
            version = ?self.version,
            experimental,
            "Muse host initialized"
        );
        self.granted = result["grantedCapabilities"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|c| c.as_str().map(str::to_owned))
            .collect();
        self.transport.client.notify("initialized")
    }

    /// Whether a frame is already read off the wire, waiting for
    /// [`Self::next`]: the run takes it before any watchdog fires.
    pub fn ready(&self) -> bool {
        !self.transport.incoming.is_empty()
    }

    /// The next frame the run must see. Host requests are answered here:
    /// the approval/question they carry also arrives as a notification,
    /// which is where the run acts on it.
    pub async fn next(&mut self) -> Result<Inbound, HarnessError> {
        loop {
            let frame = tokio::select! {
                // Drain buffered output before reporting death: a descendant
                // may keep stdout open, so EOF alone cannot govern liveness.
                biased;
                _ = async {
                    match self.exit_deadline {
                        Some(deadline) => tokio::time::sleep_until(deadline).await,
                        None => std::future::pending().await,
                    }
                } => return Err(HarnessError::Protocol("Muse exited".into())),
                status = self.child.wait(), if self.exit_deadline.is_none() => {
                    status?;
                    self.exit_deadline = Some(tokio::time::Instant::now() + crate::EXIT_DRAIN_TIMEOUT);
                    continue;
                }
                frame = self.transport.incoming.recv() => frame.unwrap_or_else(|| {
                    Err(HarnessError::Protocol("Muse disconnected".into()))
                })?,
            };
            match frame {
                Inbound::Request { id, method, .. } => {
                    let client = &self.transport.client;
                    // The SS5.3.3 presentation receipt (`RequestReceipt`, an
                    // empty object in 1.4.28): it changes no state; the
                    // decision rides `approval/decide` / `userInput/answer`.
                    if matches!(method.as_str(), "approval/request" | "userInput/request") {
                        client.reply(id, json!({}))?;
                    } else {
                        client.reply_error(
                            id,
                            -32601,
                            &format!("method not found: {method}"),
                            "methodNotFound",
                        )?;
                    }
                }
                frame => return Ok(frame),
            }
        }
    }

    /// Send `method` and wait for its answer; notifications that arrive
    /// meanwhile are kept, in order, in `backlog`. The outer error is the
    /// transport; the inner one Muse's refusal.
    pub async fn call(
        &mut self,
        method: &str,
        params: Value,
        backlog: &mut Vec<Inbound>,
    ) -> Result<Result<Value, Failure>, HarnessError> {
        let id = self.transport.client.request(method, params)?;
        loop {
            match self.next().await? {
                Inbound::Response {
                    id: answered,
                    result,
                } if answered == id => return Ok(result),
                frame => backlog.push(frame),
            }
        }
    }

    pub async fn shutdown(&mut self, grace: Duration) {
        self.child.shutdown(grace).await;
    }

    /// Wait at most [`STDERR_DRAIN`] for the host's stderr reader to reach
    /// EOF, so the tail holds the host's last words; `true` when it did. A
    /// pipe a surviving grandchild still holds is left to the reader (which
    /// [`Drop`] aborts) instead of wedging the run's end.
    pub async fn drain_stderr(&mut self) -> bool {
        if self.stderr_task.is_finished() {
            return true;
        }
        tokio::time::timeout(STDERR_DRAIN, &mut self.stderr_task)
            .await
            .is_ok()
    }
}

/// A refusal as the run's error.
pub(super) fn failed(method: &str, failure: &Failure) -> HarnessError {
    HarnessError::Protocol(format!("Muse {method} failed: {}", failure.message))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spawn_failure(exe: &Path, cwd: &Path) -> HarnessError {
        let mode = Mode::Session { sandbox: true, trusted: true };
        match Host::spawn(exe, cwd, mode, &Default::default()) {
            Ok(_) => panic!("{} started in {}", exe.display(), cwd.display()),
            Err(error) => error,
        }
    }

    /// A thread's deleted folder fails the spawn with `NotFound` on Unix, as
    /// a missing binary does: it is said as the folder's, never as Muse not
    /// being installed.
    #[tokio::test]
    async fn a_missing_working_directory_is_not_a_missing_muse() {
        let tmp = tempfile::tempdir().unwrap();
        let gone = tmp.path().join("deleted-worktree");
        // A binary that is there: only the folder is missing.
        let exe = std::env::current_exe().unwrap();
        match spawn_failure(&exe, &gone) {
            HarnessError::Io(error) => {
                assert_eq!(error.kind(), std::io::ErrorKind::NotADirectory);
                assert_eq!(
                    error.to_string(),
                    format!("working directory {} does not exist", gone.display())
                );
            }
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test]
    async fn a_missing_muse_in_a_folder_that_is_there_is_not_installed() {
        let tmp = tempfile::tempdir().unwrap();
        let exe = tmp.path().join("no-such-muse");
        match spawn_failure(&exe, tmp.path()) {
            HarnessError::NotInstalled(hint) => {
                assert!(hint.contains(&exe.display().to_string()), "{hint}");
            }
            other => panic!("{other:?}"),
        }
    }
}
