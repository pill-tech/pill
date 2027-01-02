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
//! reads the end of its input as it would without this. The end of its
//! output is the harness's too, as the server closes it, not as it ends.
//!
//! It ends with what the harness does to this process. On Unix it leads a
//! process group of its own, and a signal that asks to end is passed on to
//! that group: one sent to this process alone reaches the server and what it
//! started, and one sent to this process's whole group reaches them once, not
//! twice. What the server leaves running in its group is asked to end as this
//! does. On Linux the server is asked to end when this process is killed
//! outright; elsewhere on Unix it then ends with its input, as the harness
//! closes that. On Windows it is in a Job that ends with this process. This
//! ends as the server does, with its exit code.
//!
//! A command that does not start is said to the harness in answer to its
//! `initialize`, in the words it would have for it itself: a server that only
//! ends reads as a connection cut, which the engine tries again.

use std::cell::Cell;
use std::ffi::{OsStr, OsString};
use std::future::Future;
use std::io;
use std::pin::{Pin, pin};
use std::rc::Rc;
use std::task::{Context, Poll, ready};
use std::time::Duration;

use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWriteExt, BufReader, ReadBuf};

use crate::engine::ToolServer;
use crate::process::ExitStatus;

/// The node's argument for this: `pill-node mcp-escaped <command> [args...]`.
pub const ARG: &str = "mcp-escaped";

/// How long the server's stdout may say nothing once it has ended, before it
/// is taken to be over: a process it left running may hold it open without
/// end. Time the harness takes to read what was said does not count.
const QUIET: Duration = Duration::from_secs(2);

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

/// This process's stdout, taken: it closes as the file does, and no process
/// started from here on has it.
#[cfg(unix)]
fn own_stdout() -> io::Result<tokio::fs::File> {
    use std::os::fd::{AsFd, AsRawFd};
    // Closed on exec, as every copy std makes.
    let own = io::stdout().as_fd().try_clone_to_owned()?;
    // In its place, so the number is never another file's.
    let null = std::fs::File::options().write(true).open("/dev/null")?;
    // SAFETY: both are open; dup2 takes no memory of ours.
    if unsafe { libc::dup2(null.as_raw_fd(), libc::STDOUT_FILENO) } == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(std::fs::File::from(own).into())
}

/// This process's stdout, taken: it closes as the file does, and no process
/// started from here on has it.
#[cfg(windows)]
fn own_stdout() -> io::Result<tokio::fs::File> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    // SAFETY: this process's own, and nothing here writes to it otherwise.
    let given = unsafe { OwnedHandle::from_raw_handle(io::stdout().as_raw_handle()) };
    // The one given is inherited by what this starts; a copy is not.
    Ok(std::fs::File::from(given.try_clone()?).into())
}

/// A server's stdout, over at its end or, once the server has `ended`, when
/// it has said nothing for [`QUIET`].
struct Draining<R> {
    from: R,
    ended: Rc<Cell<bool>>,
    /// Since it last said something, once the server has ended.
    quiet: Option<Pin<Box<tokio::time::Sleep>>>,
}

impl<R: AsyncRead + Unpin> AsyncRead for Draining<R> {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        let this = &mut *self;
        if let Poll::Ready(read) = Pin::new(&mut this.from).poll_read(cx, buf) {
            this.quiet = None;
            return Poll::Ready(read);
        }
        if !this.ended.get() {
            return Poll::Pending;
        }
        ready!(this.quiet.get_or_insert_with(|| Box::pin(tokio::time::sleep(QUIET))).as_mut().poll(cx));
        Poll::Ready(Ok(()))
    }
}

/// Passes what a server writes on to `out` until it has `ended`, and then
/// what is left of it, unless what `ended` gives with its status is over
/// first. `out` closes as the server's stdout does, if it still runs or not.
async fn pass_on<R, S>(stdout: R, out: tokio::fs::File, ended: impl Future<Output = (io::Result<ExitStatus>, S)>) -> io::Result<ExitStatus>
where
    R: AsyncRead + Unpin,
    S: Future<Output = ()>,
{
    let over = Rc::new(Cell::new(false));
    // The server's pipe goes with this as it ends: with no harness to read
    // what it writes, its next write fails, as it would without this.
    let mut passing = pin!(crate::tools::escaping_error_percents(Draining { from: stdout, ended: over.clone(), quiet: None }, out));
    let mut ended = pin!(ended);
    let (status, cut) = tokio::select! {
        done = &mut ended => done,
        _ = &mut passing => return ended.await.0,
    };
    over.set(true);
    tokio::select! {
        _ = passing => {}
        () = cut => {}
    }
    status
}

/// Answers the harness that `program` did not start, for `err`, until it has
/// asked to `initialize` or its input ends.
///
/// In Go's words for a command there is none of, and the system's for any
/// other: the engine reads in them whether another try may go better
/// (`zeron_proto::MCP_INIT_PERMANENT`), as it does where a harness starts the
/// command itself. Never the arguments: one may be a secret.
async fn refuse(program: &OsStr, err: &io::Error, mut out: tokio::fs::File) {
    let missing = if err.kind() == io::ErrorKind::NotFound { "executable file not found: " } else { "" };
    let why = format!("exec {:?}: {missing}{err}", program.to_string_lossy());
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let Ok(message) = serde_json::from_str::<Value>(&line) else { continue };
        for id in crate::mcp_http::request_ids(&message) {
            let answer = crate::mcp_http::error_line(id, crate::mcp_http::SERVER_ERROR, &why);
            if out.write_all(answer.as_bytes()).await.is_err() || out.flush().await.is_err() {
                return;
            }
        }
        let said = message.as_array().map_or(std::slice::from_ref(&message), Vec::as_slice);
        if said.iter().any(|message| message.get("method").and_then(Value::as_str) == Some("initialize")) {
            return;
        }
    }
}

/// The signals that ask this process to end.
#[cfg(unix)]
struct Asked {
    term: tokio::signal::unix::Signal,
    int: tokio::signal::unix::Signal,
    hup: tokio::signal::unix::Signal,
}

#[cfg(unix)]
impl Asked {
    fn listen() -> io::Result<Asked> {
        use tokio::signal::unix::{SignalKind, signal};
        Ok(Asked { term: signal(SignalKind::terminate())?, int: signal(SignalKind::interrupt())?, hup: signal(SignalKind::hangup())? })
    }

    /// The next one.
    async fn next(&mut self) -> libc::c_int {
        tokio::select! {
            _ = self.term.recv() => libc::SIGTERM,
            _ = self.int.recv() => libc::SIGINT,
            _ = self.hup.recv() => libc::SIGHUP,
        }
    }
}

#[cfg(unix)]
async fn run(program: OsString, args: Vec<OsString>) -> io::Result<ExitStatus> {
    // Listened for before there is a server, so none is lost.
    let mut asked = Asked::listen()?;
    let out = own_stdout()?;
    let mut command = tokio::process::Command::new(&program);
    // A group of its own: a signal to this one's is not its too, beside the
    // one passed on. That takes it out of the group the harness ends, so what
    // the harness asks of this is asked of the server's whole group, a
    // launcher's own children with it. A KILL cannot be passed on: a harness
    // that drops its agent without asking first ends this alone. On Linux the
    // server, not what it started, then gets the TERM below; elsewhere it has
    // the end of its input only. One that heeds neither runs on until the
    // thread's own sweep.
    command.args(args).stdout(std::process::Stdio::piped()).process_group(0);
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
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(err) => {
            tokio::select! {
                () = refuse(&program, &err, out) => {}
                _ = asked.next() => {}
            }
            return Err(err);
        }
    };
    let stdout = child.stdout.take().ok_or_else(|| io::Error::other("it has no stdout"))?;
    let pid = child.id().and_then(|pid| libc::pid_t::try_from(pid).ok());
    let ended = async move {
        let status = loop {
            let signal = tokio::select! {
                status = child.wait() => break status.map(ExitStatus::from),
                signal = asked.next() => signal,
            };
            signal_group(pid, signal);
        };
        // With no server to pass it on to, one ends this.
        (status, async move {
            asked.next().await;
        })
    };
    let status = pass_on(stdout, out, ended).await;
    // What a server that has ended left running would have ended with the
    // harness's group. With this gone, no signal of the harness's reaches it.
    signal_group(pid, libc::SIGTERM);
    status
}

/// Sends `signal` to all of the group `leader` leads. It may have been waited
/// for: its pid is no other process's while anything is left in its group, and
/// with nothing left there is no such group.
#[cfg(unix)]
fn signal_group(leader: Option<libc::pid_t>, signal: libc::c_int) {
    if let Some(leader) = leader {
        // SAFETY: kill takes no memory of ours.
        unsafe { libc::kill(-leader, signal) };
    }
}

#[cfg(windows)]
async fn run(program: OsString, args: Vec<OsString>) -> io::Result<ExitStatus> {
    use crate::process::{AsyncProcessTree, LaunchSpec, StdioSpec};
    let out = own_stdout()?;
    // Finds an `npx.cmd` as the harness would, and ends all of it with this.
    let started = crate::process::spawn_tree(LaunchSpec::new(&program).args(args).stdin(StdioSpec::Inherit).stdout(StdioSpec::Piped).stderr(StdioSpec::Inherit));
    let mut tree = match started {
        Ok(tree) => tree,
        Err(err) => {
            refuse(&program, &err, out).await;
            return Err(err);
        }
    };
    let stdout = tree.take_async_stdout()?.ok_or_else(|| io::Error::other("it has no stdout"))?;
    pass_on(stdout, out, async { (tree.exited().await, std::future::pending()) }).await
}
