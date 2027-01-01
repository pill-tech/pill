//! `pill-node mcp-escaped <command> [args...]`: an MCP server over stdio,
//! started as it is, with the errors it answers written for a harness that
//! reads them through a format string (`crate::tools::escape_error_percents`).
//!
//! The node's own tool servers write them so themselves, told by
//! [`crate::tools::HARNESS_VAR`]. A project's server is a program of the
//! member's that knows nothing of it, and a harness starts it directly: for
//! Antigravity on `agy_acp_server` alone, it is given as this command
//! instead ([`crate::tools::mark_error_percents_escaped`]).
//!
//! It stands between the two for the server's stdout alone. The server has
//! the harness's own stdin and stderr, its folder and its environment, so it
//! reads the end of its input as it would without this. It ends with what
//! the harness does to this process: on Unix it is in the same process group,
//! a signal that asks to end is passed on, and on Linux it is asked to end
//! when this process is killed outright; on Windows it is in a Job that ends
//! with this process. This ends as the server does, with its exit code.

use std::ffi::OsString;
use std::future::Future;
use std::io;
use std::time::Duration;

use crate::engine::ToolServer;
use crate::process::ExitStatus;

/// The node's argument for this: `pill-node mcp-escaped <command> [args...]`.
pub const ARG: &str = "mcp-escaped";

/// How long what the server wrote is still read once it has ended: a process
/// it left running may hold its stdout open without end.
const DRAIN: Duration = Duration::from_secs(2);

/// Has `server`, a command, started through this, by `own`, the node's own
/// executable. Its environment is as it was, and reaches the server.
pub fn wrap(server: &mut ToolServer, own: &str) {
    let command = std::mem::replace(&mut server.command, own.to_owned());
    server.args.splice(0..0, [ARG.to_owned(), command]);
}

/// Runs the server whose command `words` are until it ends. The exit code.
pub fn main(words: Vec<OsString>) -> i32 {
    let mut words = words.into_iter();
    let Some(program) = words.next() else {
        eprintln!("pill-node {ARG}: takes the MCP server's command and its arguments");
        return 2;
    };
    // One thread, this one: on Linux a child started from another would be
    // asked to end with that thread (`PR_SET_PDEATHSIG`).
    let runtime = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
        Ok(runtime) => runtime,
        Err(err) => {
            eprintln!("pill-node {ARG}: {err}");
            return 1;
        }
    };
    let ended = runtime.block_on(run(program, words.collect()));
    runtime.shutdown_timeout(Duration::from_millis(200));
    match ended {
        Ok(ExitStatus::Code(code)) => code,
        Ok(ExitStatus::Signal(signal)) => 128 + signal,
        Ok(ExitStatus::Unknown) => 1,
        Err(err) => {
            eprintln!("pill-node {ARG}: the MCP server's command did not run: {err}");
            // As a shell says it of a command there is none of.
            if err.kind() == io::ErrorKind::NotFound { 127 } else { 126 }
        }
    }
}

/// Passes what a server writes on to this process's stdout until it has
/// `ended`, and then what is left of it.
async fn pass_on<R>(stdout: R, ended: impl Future<Output = io::Result<ExitStatus>>) -> io::Result<ExitStatus>
where
    R: tokio::io::AsyncRead + Unpin,
{
    // The server's pipe goes with this as it ends: with no harness to read
    // what it writes, its next write fails, as it would without this.
    let mut passing = std::pin::pin!(crate::tools::escaping_error_percents(stdout, tokio::io::stdout()));
    let mut ended = std::pin::pin!(ended);
    tokio::select! {
        status = &mut ended => {
            let _ = tokio::time::timeout(DRAIN, passing).await;
            status
        }
        _ = &mut passing => ended.await,
    }
}

#[cfg(unix)]
async fn run(program: OsString, args: Vec<OsString>) -> io::Result<ExitStatus> {
    use tokio::signal::unix::{SignalKind, signal};
    // Listened for before there is a server, so none is lost.
    let (mut term, mut int, mut hup) = (signal(SignalKind::terminate())?, signal(SignalKind::interrupt())?, signal(SignalKind::hangup())?);
    let mut command = tokio::process::Command::new(program);
    command.args(args).stdout(std::process::Stdio::piped());
    #[cfg(target_os = "linux")]
    {
        let parent = std::process::id() as libc::pid_t;
        // SAFETY: prctl and getppid are async-signal-safe; nothing here
        // allocates.
        unsafe {
            command.pre_exec(move || {
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM) == -1 {
                    return Err(io::Error::last_os_error());
                }
                if libc::getppid() != parent {
                    return Err(io::Error::from_raw_os_error(libc::ESRCH));
                }
                Ok(())
            });
        }
    }
    let mut child = command.spawn()?;
    let stdout = child.stdout.take().ok_or_else(|| io::Error::other("it has no stdout"))?;
    let pid = child.id().and_then(|pid| libc::pid_t::try_from(pid).ok());
    let ended = async {
        loop {
            let asked = tokio::select! {
                status = child.wait() => return status.map(ExitStatus::from),
                _ = term.recv() => libc::SIGTERM,
                _ = int.recv() => libc::SIGINT,
                _ = hup.recv() => libc::SIGHUP,
            };
            // Not waited for yet, so the pid is still the server's.
            if let Some(pid) = pid {
                // SAFETY: kill takes no memory of ours.
                unsafe { libc::kill(pid, asked) };
            }
        }
    };
    pass_on(stdout, ended).await
}

#[cfg(windows)]
async fn run(program: OsString, args: Vec<OsString>) -> io::Result<ExitStatus> {
    use crate::process::{AsyncProcessTree, LaunchSpec, StdioSpec};
    // Finds an `npx.cmd` as the harness would, and ends all of it with this.
    let mut tree = crate::process::spawn_tree(LaunchSpec::new(program).args(args).stdin(StdioSpec::Inherit).stdout(StdioSpec::Piped).stderr(StdioSpec::Inherit))?;
    let stdout = tree.take_async_stdout()?.ok_or_else(|| io::Error::other("it has no stdout"))?;
    pass_on(stdout, tree.exited()).await
}
