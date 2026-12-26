//! One plugin process and the JSON-RPC line to it: calls with an answer,
//! notifications from it, and its standard error kept as its log.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use pill_platform::process::{LaunchSpec, StdioSpec};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::{mpsc, oneshot};

use crate::protocol::RpcError;

/// The most lines of a plugin's log kept.
const LOG_LINES: usize = 200;
/// The longest line read from a plugin.
const LINE_MOST: usize = 32 << 20;

/// A notification the plugin sent.
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub method: String,
    pub params: Value,
}

type Waiting = Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value, RpcError>>>>>;

fn locked<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// How a program is started that nothing holds: a test's. The host starts a
/// plugin held to its walls ([`crate::confine`]).
pub struct Spawn<'a> {
    pub program: &'a std::path::Path,
    pub args: &'a [String],
    /// Its working folder.
    pub cwd: &'a std::path::Path,
    /// Its whole environment: nothing of the host's is passed but these.
    pub env: Vec<(String, String)>,
}

pub struct Process {
    /// It and all it started, ended as one.
    tree: Mutex<Option<Tree>>,
    /// Its exit status once it was waited for.
    status: Mutex<Option<i32>>,
    stdin: tokio::sync::Mutex<Option<tree::Stdin>>,
    waiting: Waiting,
    next: AtomicU64,
    log: Arc<Mutex<VecDeque<String>>>,
    /// Set when its output closed: the process is gone or going.
    gone: Arc<tokio::sync::watch::Sender<bool>>,
}

impl Process {
    /// Starts it, in a process tree of its own. Its notifications arrive on
    /// the receiver, in order.
    pub fn start(spawn: Spawn<'_>) -> Result<(Arc<Process>, mpsc::UnboundedReceiver<Note>), String> {
        Process::launch(LaunchSpec::new(spawn.program).args(spawn.args).current_dir(spawn.cwd).env_clear().envs(spawn.env))
    }

    /// [`Process::start`] for what `spec` says, its walls among it; its
    /// streams are piped.
    pub(crate) fn launch(spec: LaunchSpec) -> Result<(Arc<Process>, mpsc::UnboundedReceiver<Note>), String> {
        let spec = spec.stdin(StdioSpec::Piped).stdout(StdioSpec::Piped).stderr(StdioSpec::Piped);
        let program = std::path::PathBuf::from(&spec.program);
        let (tree, stdin, stdout, stderr) = Tree::spawn(spec).map_err(|err| format!("{} could not start: {err}", program.display()))?;
        let (notes, notified) = mpsc::unbounded_channel();
        let (gone, _) = tokio::sync::watch::channel(false);
        let process = Arc::new(Process {
            tree: Mutex::new(Some(tree)),
            status: Mutex::new(None),
            stdin: tokio::sync::Mutex::new(Some(stdin)),
            waiting: Arc::default(),
            next: AtomicU64::new(1),
            log: Arc::default(),
            gone: Arc::new(gone),
        });
        let (waiting, log, gone) = (process.waiting.clone(), process.log.clone(), process.gone.clone());
        tokio::spawn(async move {
            let mut lines = BufReader::with_capacity(64 << 10, stdout);
            let mut line = Vec::new();
            loop {
                line.clear();
                match read_line(&mut lines, &mut line).await {
                    Ok(true) => {}
                    _ => break,
                }
                let Ok(message) = serde_json::from_slice::<Value>(&line) else {
                    push(&log, format!("(not JSON on its output) {}", String::from_utf8_lossy(&line).chars().take(200).collect::<String>()));
                    continue;
                };
                if let Some(method) = message.get("method").and_then(Value::as_str) {
                    if message.get("id").is_none() {
                        let _ = notes.send(Note { method: method.to_owned(), params: message.get("params").cloned().unwrap_or(Value::Null) });
                    } else {
                        push(&log, format!("(it called the host's `{method}`, which takes no calls)"));
                    }
                    continue;
                }
                let Some(id) = message.get("id").and_then(Value::as_u64) else { continue };
                let answer = match message.get("error") {
                    Some(error) => Err(serde_json::from_value::<RpcError>(error.clone()).unwrap_or_else(|_| RpcError::new(-32603, error.to_string()))),
                    None => Ok(message.get("result").cloned().unwrap_or(Value::Null)),
                };
                if let Some(waiter) = locked(&waiting).remove(&id) {
                    let _ = waiter.send(answer);
                }
            }
            // Gone: every call still waiting is answered.
            for (_, waiter) in locked(&waiting).drain() {
                let _ = waiter.send(Err(RpcError::new(-32000, "the plugin's process ended")));
            }
            gone.send_replace(true);
        });
        let log = process.log.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                push(&log, line);
            }
        });
        Ok((process, notified))
    }

    /// A call and its answer, or an error when it takes longer than `within`.
    pub async fn call(&self, method: &str, params: Value, within: Duration) -> Result<Value, RpcError> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (done, wait) = oneshot::channel();
        locked(&self.waiting).insert(id, done);
        let line = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        if let Err(err) = self.write(&line).await {
            locked(&self.waiting).remove(&id);
            return Err(RpcError::new(-32000, err));
        }
        match tokio::time::timeout(within, wait).await {
            Ok(Ok(answer)) => answer,
            Ok(Err(_)) => Err(RpcError::new(-32000, "the plugin's process ended")),
            Err(_) => {
                locked(&self.waiting).remove(&id);
                Err(RpcError::new(-32001, format!("`{method}` had no answer within {} s", within.as_secs())))
            }
        }
    }

    async fn write(&self, message: &Value) -> Result<(), String> {
        // U+2028 and U+2029 escaped: a plugin made from the old template
        // splits its input with node:readline, which ends a line at each.
        let text = pill_proto::json_line::line(message).map_err(|err| err.to_string())?;
        let mut stdin = self.stdin.lock().await;
        let Some(pipe) = stdin.as_mut() else { return Err("the plugin's input is closed".into()) };
        pipe.write_all(&text).await.map_err(|err| format!("the plugin's input: {err}"))?;
        pipe.flush().await.map_err(|err| format!("the plugin's input: {err}"))
    }

    /// Whether its output has closed.
    pub fn is_gone(&self) -> bool {
        *self.gone.borrow()
    }

    /// Waits until its output closes.
    pub async fn gone(&self) {
        let mut watch = self.gone.subscribe();
        while !*watch.borrow_and_update() {
            if watch.changed().await.is_err() {
                return;
            }
        }
    }

    /// Asks it to stop, then ends it if it has not within `within`, and
    /// whatever it started with it either way. Whether it ended by itself.
    pub async fn stop(&self, within: Duration) -> bool {
        let _ = tokio::time::timeout(within, self.call(crate::protocol::method::STOP, json!({}), within)).await;
        *self.stdin.lock().await = None;
        let tree = locked(&self.tree).take();
        let Some(mut tree) = tree else { return true };
        let by_itself = tokio::time::timeout(within, tree.ended()).await.is_ok();
        *locked(&self.status) = Some(tree.end(within).await);
        by_itself
    }

    /// Ends it and all it started, at once.
    pub fn kill(&self) {
        // Dropped, the tree is killed whole, and its leader reaped later.
        if let Some(mut tree) = locked(&self.tree).take() {
            *locked(&self.status) = Some(tree.status().unwrap_or(-1));
        }
    }

    /// Its exit status, once it has one.
    pub fn exited(&self) -> Option<i32> {
        if let Some(status) = *locked(&self.status) {
            return Some(status);
        }
        locked(&self.tree).as_mut().and_then(Tree::status)
    }

    /// The last lines of its log.
    pub fn log(&self) -> Vec<String> {
        locked(&self.log).iter().cloned().collect()
    }
}

use tree::Tree;

#[cfg(unix)]
mod tree {
    use std::time::Duration;

    use pill_platform::process::{AsyncProcessTree, ExitStatus, LaunchSpec, ProcessSupervisor, ProcessTree, UnixSupervisor, UnixTree};

    pub type Stdin = <UnixTree as AsyncProcessTree>::AsyncStdin;
    type Stdout = <UnixTree as AsyncProcessTree>::AsyncStdout;
    type Stderr = <UnixTree as AsyncProcessTree>::AsyncStderr;

    /// A process group: killed whole when dropped.
    pub struct Tree(UnixTree);

    fn code(status: ExitStatus) -> i32 {
        status.code().unwrap_or(-1)
    }

    impl Tree {
        pub fn spawn(spec: LaunchSpec) -> std::io::Result<(Tree, Stdin, Stdout, Stderr)> {
            let mut tree = UnixSupervisor.spawn(spec)?;
            let none = || std::io::Error::other("it has no such stream");
            let (stdin, stdout, stderr) = (tree.take_async_stdin()?.ok_or_else(none)?, tree.take_async_stdout()?.ok_or_else(none)?, tree.take_async_stderr()?.ok_or_else(none)?);
            Ok((Tree(tree), stdin, stdout, stderr))
        }

        /// Waits until the process itself has ended.
        pub async fn ended(&mut self) {
            let _ = self.0.exited().await;
        }

        /// Ends what is left of it, waiting up to `within` for the process:
        /// its exit status, -1 for a signal's.
        pub async fn end(&mut self, within: Duration) -> i32 {
            self.0.terminate_within(Duration::ZERO, within).await.map_or(-1, code)
        }

        pub fn status(&mut self) -> Option<i32> {
            self.0.try_exit_status().ok().flatten().map(code)
        }
    }
}

#[cfg(windows)]
mod tree {
    use std::time::Duration;

    use pill_platform::process::{windows, LaunchSpec};
    use tokio::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command};

    pub type Stdin = ChildStdin;

    /// A Job that ends all in it as it closes.
    pub struct Tree {
        child: Child,
        job: windows::Job,
    }

    impl Tree {
        pub fn spawn(spec: LaunchSpec) -> std::io::Result<(Tree, Stdin, ChildStdout, ChildStderr)> {
            let mut command = Command::from(spec.to_std());
            command.kill_on_drop(true);
            let (mut child, job) = windows::spawn_in_job(&mut command, 0)?;
            let none = || std::io::Error::other("it has no such stream");
            let (stdin, stdout, stderr) = (child.stdin.take().ok_or_else(none)?, child.stdout.take().ok_or_else(none)?, child.stderr.take().ok_or_else(none)?);
            Ok((Tree { child, job }, stdin, stdout, stderr))
        }

        pub async fn ended(&mut self) {
            let _ = self.child.wait().await;
        }

        pub async fn end(&mut self, within: Duration) -> i32 {
            let before = self.status();
            let _ = self.job.terminate(1);
            let ended = tokio::time::timeout(within, self.child.wait()).await;
            before.or_else(|| ended.ok()?.ok()?.code()).unwrap_or(-1)
        }

        pub fn status(&mut self) -> Option<i32> {
            self.child.try_wait().ok().flatten().map(|status| status.code().unwrap_or(-1))
        }
    }
}

fn push(log: &Mutex<VecDeque<String>>, line: String) {
    let mut log = locked(log);
    if log.len() >= LOG_LINES {
        log.pop_front();
    }
    log.push_back(line);
}

/// One line, without its end; false at the end of the output. A line
/// longer than the most is cut.
async fn read_line<R: tokio::io::AsyncBufRead + Unpin>(reader: &mut R, line: &mut Vec<u8>) -> std::io::Result<bool> {
    loop {
        let buffer = reader.fill_buf().await?;
        if buffer.is_empty() {
            return Ok(!line.is_empty());
        }
        match buffer.iter().position(|byte| *byte == b'\n') {
            Some(at) => {
                if line.len() < LINE_MOST {
                    line.extend_from_slice(&buffer[..at]);
                }
                reader.consume(at + 1);
                if line.last() == Some(&b'\r') {
                    line.pop();
                }
                return Ok(true);
            }
            None => {
                let n = buffer.len();
                if line.len() < LINE_MOST {
                    line.extend_from_slice(buffer);
                }
                reader.consume(n);
            }
        }
    }
}
