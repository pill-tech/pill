//! Terminals — PTY sessions owned by this device (feature-inventory §3.4; port of
//! zeron's `terminals.ts` over `portable-pty`).
//!
//! - `open` spawns the user's login shell in the chat's cwd; `subscribe` replays a
//!   bounded 1MB window (resumable via `afterSeq`) then tails live output — sent
//!   as soon as it is read, paced at [`TERMINAL_OUTPUT_BATCH_MS`] only while it
//!   streams; data rides base64 (PTY bytes ≠ UTF-8).
//! - Live shells survive subscriber detach — a detached session is the user's
//!   running process, kept until its tab is explicitly closed or the engine exits.
//!   Only EXITED sessions expire (30min TTL on their inert replay buffers), and
//!   [`MAX_TERMINALS`] bounds leakage from renderers that lost their tab state.
//! - Ownership: M5 is single-user local — every IPC/relay caller is the device
//!   owner, so the per-user owner re-checks from zeron's Router land with real
//!   multi-account auth in M6.

use std::collections::{HashMap, VecDeque};
use std::io::{Read, Write};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use portable_pty::PtySize;
#[cfg(not(windows))]
use portable_pty::{CommandBuilder, native_pty_system};
#[cfg(not(windows))]
mod unix;
#[cfg(windows)]
mod windows;
use tokio::sync::{mpsc, watch};

use zeron_doc::TERMINAL_OUTPUT_BATCH_MS;
use zeron_proto::{TerminalActivity, TerminalEvent, TerminalSession, TerminalStatus};

pub mod link;
mod program_status;
mod replies;
use program_status::{ProgramTracker, SUPPORT_REPLY};

use crate::{EngineError, new_id};

const MAX_TERMINALS: usize = 32;
const MAX_INPUT_BYTES: usize = 64 * 1024;
const MAX_REPLAY_BYTES: usize = 1024 * 1024;
/// The most bytes of output one `Data` event carries: a burst read at once
/// is split into events of at most this many, each its own `seq`, so no one
/// event (live or replayed) is ever larger than a frame a viewer's line
/// takes whole.
pub const MAX_EVENT_BYTES: usize = 64 * 1024;
/// Writes waiting for one terminal's writer thread ([`PtyInput`]). A
/// viewer's write waits for room; the host's own answers are let go past
/// it (a program that reads no input has no use for them).
const INPUT_QUEUE: usize = 64;
const EXITED_TTL: Duration = Duration::from_secs(30 * 60);
const REAPER_INTERVAL: Duration = Duration::from_secs(60);

struct LiveTerminal {
    chat_id: Option<String>,
    seen_at: Option<chrono::DateTime<chrono::Utc>>,
    programs: ProgramTracker,
    // Keep the private action script alive until the shell exits or the tab is closed.
    initial_script: Option<tempfile::NamedTempFile>,
    /// The `ZDOTDIR` a zsh with no startup files starts from
    /// ([`zsh_quiet_start`]), kept as long as the action script.
    zsh_startup: Option<tempfile::TempDir>,
    #[cfg(all(test, windows))]
    process_id: u32,
    /// The shell's process id: something else in the PTY's foreground is a
    /// program running ([`Terminals::status`]).
    #[cfg(unix)]
    shell_pid: Option<u32>,
    master: Option<Box<dyn portable_pty::MasterPty + Send>>,
    /// The PTY's input, written by a thread of its own ([`PtyInput`]):
    /// nothing that holds this terminal's lock ever waits on a write, so a
    /// program that reads no input (its PTY's input buffer full) never
    /// holds up a resize, a status, a subscribe or a close.
    writer: Option<PtyInput>,
    /// Kills the shell. Under a lock of its own, never held across anything
    /// else: a close kills a shell whose input is wedged at once.
    killer: Arc<Mutex<Box<dyn portable_pty::ChildKiller + Send + Sync>>>,
    /// Ends the thread that reads the PTY as the terminal is closed, so
    /// what outlives its shell never keeps the PTY (see [`unix`]). Never on
    /// the shell's own exit: what it said last is still read.
    #[cfg(not(windows))]
    reading: Arc<unix::Cancel>,
    #[cfg(windows)]
    reader_thread: Option<std::thread::JoinHandle<()>>,
    #[cfg(windows)]
    cleanup: Option<Arc<windows::Cleanup>>,
    /// Live streams, each flagged when its viewer answers terminal queries
    /// itself (an app from before host replies).
    subscribers: Vec<(mpsc::UnboundedSender<TerminalEvent>, bool)>,
    /// Answers terminal queries from beside the PTY ([`replies`]).
    replies: replies::HostReplies,
    replay: VecDeque<TerminalEvent>,
    replay_bytes: usize,
    seq: u64,
    last_active_at: std::time::Instant,
    exited: bool,
    /// Program-detection replies in the current window (rate-limited: see
    /// `pump_output`).
    support_replies: u32,
    support_window: std::time::Instant,
    applied_inputs: AppliedInputs,
}

/// How a terminal names itself ([`Terminals::described`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Described {
    /// Its shell's process, while it runs. None on Windows.
    pub shell: Option<u32>,
    /// The title its programs last set (OSC 0 or 2), as they said it.
    pub title: Option<String>,
    /// The folder a program last said it is in (OSC 7), of this machine's.
    /// Anything printed can say so: the shell's process knows better.
    pub folder: Option<String>,
}

/// Remote viewers whose input seqs one terminal remembers.
const MAX_INPUT_CLIENTS: usize = 16;

/// Highest input seq applied per remote viewer, so input replayed after a
/// path change (direct link ↔ relay) is applied exactly once. The
/// [`MAX_INPUT_CLIENTS`] that typed last are remembered, oldest first: the
/// one let go for a new one is never one still typing, whose replay would
/// then be written twice.
#[derive(Default)]
struct AppliedInputs(VecDeque<(String, u64)>);

impl AppliedInputs {
    /// Where `client` stands, and the last seq applied from it, if it is
    /// remembered.
    fn last(&self, client: &str) -> Option<(usize, u64)> {
        let at = self.0.iter().position(|(of, _)| of == client)?;
        Some((at, self.0[at].1))
    }

    /// `seq` is applied from the client that stands at `at`, who typed last
    /// now.
    fn record_at(&mut self, at: usize, seq: u64) {
        if let Some((client, _)) = self.0.remove(at) {
            self.0.push_back((client, seq));
        }
    }

    /// `seq` is applied from `client`, remembered or not.
    fn record(&mut self, client: &str, seq: u64) {
        if let Some((at, _)) = self.last(client) {
            return self.record_at(at, seq);
        }
        if self.0.len() >= MAX_INPUT_CLIENTS {
            self.0.pop_front();
        }
        self.0.push_back((client.to_owned(), seq));
    }
}

/// Program-detection replies one terminal writes per [`SUPPORT_WINDOW`].
/// Detection needs one per program launch; output that keeps asking faster
/// is answered no further until the window turns over.
const MAX_SUPPORT_REPLIES: u32 = 8;
const SUPPORT_WINDOW: Duration = Duration::from_secs(10);

/// Told of a viewer's input that was taken at once
/// ([`Terminals::try_write_sequenced`]) and then could not be written: its
/// viewer, its number there, and why. Called on the terminal's writer thread.
pub type InputFailed = Arc<dyn Fn(String, u64, String) + Send + Sync>;

/// Who hears how a write went.
enum WriteDone {
    /// A caller that waits on it ([`PtyInput::write`]).
    Waited(std::sync::mpsc::SyncSender<std::io::Result<()>>),
    /// Nobody waits: input taken at once, whose failure alone is said.
    Told {
        failed: InputFailed,
        client: String,
        seq: u64,
    },
    /// The host's own answers.
    Nobody,
}

/// One write for a terminal's writer thread.
struct WriteJob {
    bytes: Vec<u8>,
    done: WriteDone,
}

/// A terminal's input: writes queued, in order, to a thread that alone holds
/// the PTY's writer and waits on it. Dropping the last handle lets the
/// thread write what waits, then end (and the writer with it).
///
/// Once the terminal is closed (or its shell has exited) nobody waits on a
/// write any longer, the writer thread included: on Unix a write the PTY
/// takes no more of (a program that never read its input) waits for room or
/// for the close, whichever is first ([`unix::PtyEnd`]), so it ends with an
/// error, as does each still queued, and the thread and its hold of the PTY
/// with them. On Windows a caller is let go all the same, and the thread
/// once the console closes.
#[derive(Clone)]
struct PtyInput {
    jobs: std::sync::mpsc::SyncSender<WriteJob>,
    closed: Arc<std::sync::atomic::AtomicBool>,
    #[cfg(not(windows))]
    cancel: Arc<unix::Cancel>,
}

/// How often a caller waiting on a write looks whether its terminal closed.
const INPUT_CLOSED_LOOK: Duration = Duration::from_millis(100);

impl PtyInput {
    /// `cancel` calls off a write of `writer`'s that waits.
    fn start(
        id: &str,
        mut writer: Box<dyn Write + Send>,
        #[cfg(not(windows))] cancel: Arc<unix::Cancel>,
    ) -> std::io::Result<PtyInput> {
        let (jobs, queued) = std::sync::mpsc::sync_channel::<WriteJob>(INPUT_QUEUE);
        std::thread::Builder::new()
            .name(format!("pty-write-{id}"))
            .spawn(move || {
                while let Ok(WriteJob { bytes, done }) = queued.recv() {
                    let written = writer.write_all(&bytes).and_then(|_| writer.flush());
                    match (done, written) {
                        (WriteDone::Waited(done), written) => {
                            let _ = done.send(written);
                        }
                        (WriteDone::Told { failed, client, seq }, Err(error)) => {
                            failed(client, seq, format!("Terminal write failed: {error}"));
                        }
                        (WriteDone::Nobody, Err(error)) => {
                            tracing::debug!(%error, "terminal host answer not written");
                        }
                        (WriteDone::Told { .. } | WriteDone::Nobody, Ok(())) => {}
                    }
                }
            })?;
        Ok(PtyInput {
            jobs,
            closed: Arc::default(),
            #[cfg(not(windows))]
            cancel,
        })
    }

    fn is_closed(&self) -> bool {
        self.closed.load(std::sync::atomic::Ordering::Acquire)
    }

    /// The terminal is closed: whoever waits on a write is let go.
    fn close(&self) {
        self.closed.store(true, std::sync::atomic::Ordering::Release);
        #[cfg(not(windows))]
        self.cancel.cancel();
    }

    fn closed_error() -> std::io::Error {
        std::io::Error::new(std::io::ErrorKind::BrokenPipe, "terminal input closed")
    }

    /// Writes `bytes`, waiting for room and for the write: called off the
    /// terminal's lock.
    fn write(&self, bytes: Vec<u8>) -> std::io::Result<()> {
        use std::sync::mpsc::{RecvTimeoutError, TrySendError};
        let (done, written) = std::sync::mpsc::sync_channel(1);
        let mut job = WriteJob { bytes, done: WriteDone::Waited(done) };
        // Room in the queue, unless the terminal closes meanwhile.
        loop {
            if self.is_closed() {
                return Err(Self::closed_error());
            }
            match self.jobs.try_send(job) {
                Ok(()) => break,
                Err(TrySendError::Full(again)) => {
                    job = again;
                    std::thread::sleep(INPUT_CLOSED_LOOK);
                }
                Err(TrySendError::Disconnected(_)) => return Err(Self::closed_error()),
            }
        }
        // The write, unless the terminal closes meanwhile.
        loop {
            match written.recv_timeout(INPUT_CLOSED_LOOK) {
                Ok(result) => return result,
                Err(RecvTimeoutError::Timeout) if self.is_closed() => return Err(Self::closed_error()),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Err(Self::closed_error()),
            }
        }
    }

    /// Queues a viewer's input where there is room for it now, never waiting
    /// and nothing allocated for it: the bytes and its viewer given back
    /// where there is none (or the terminal's input is closed).
    fn try_write(
        &self,
        client: String,
        seq: u64,
        bytes: Vec<u8>,
        failed: &InputFailed,
    ) -> Result<(), (String, Vec<u8>)> {
        use std::sync::mpsc::TrySendError;
        if self.is_closed() {
            return Err((client, bytes));
        }
        let done = WriteDone::Told {
            failed: failed.clone(),
            client,
            seq,
        };
        match self.jobs.try_send(WriteJob { bytes, done }) {
            Ok(()) => Ok(()),
            Err(TrySendError::Full(job) | TrySendError::Disconnected(job)) => match job.done {
                WriteDone::Told { client, .. } => Err((client, job.bytes)),
                WriteDone::Waited(_) | WriteDone::Nobody => Err((String::new(), job.bytes)),
            },
        }
    }

    /// Queues the host's own answer, never waiting: let go when the queue is
    /// full (its program reads no input) or the terminal's input is closed.
    fn answer(&self, bytes: Vec<u8>) {
        if self.jobs.try_send(WriteJob { bytes, done: WriteDone::Nobody }).is_err() {
            tracing::debug!("terminal host answer let go: its input is full");
        }
    }
}

impl LiveTerminal {
    /// Stamp a seq, append to the bounded replay window, and fan out to live
    /// subscribers. On `Exit` the subscriber senders are dropped so every
    /// attached stream ends after delivering the event.
    fn emit(&mut self, event: TerminalEvent) {
        self.last_active_at = std::time::Instant::now();
        let bytes = match &event {
            TerminalEvent::Data { data, .. } => data.len(),
            TerminalEvent::Exit { .. } => 16,
        };
        self.replay.push_back(event.clone());
        self.replay_bytes += bytes;
        while self.replay_bytes > MAX_REPLAY_BYTES && self.replay.len() > 1 {
            if let Some(dropped) = self.replay.pop_front() {
                self.replay_bytes -= match &dropped {
                    TerminalEvent::Data { data, .. } => data.len(),
                    TerminalEvent::Exit { .. } => 16,
                };
            }
        }
        self.subscribers
            .retain(|(tx, _)| tx.send(event.clone()).is_ok());
        if matches!(event, TerminalEvent::Exit { .. }) {
            self.initial_script.take();
            self.zsh_startup.take();
            self.exited = true;
            self.subscribers.clear();
        }
    }

    /// The host answers queries unless a viewer that answers them itself is
    /// attached (two answers would read as typed input).
    fn host_answers(&self) -> bool {
        !self
            .subscribers
            .iter()
            .any(|(_, answers_itself)| *answers_itself)
    }

    fn next_seq(&mut self) -> u64 {
        self.seq += 1;
        self.seq
    }
}

struct TerminalsInner {
    sessions: Mutex<HashMap<String, Arc<Mutex<LiveTerminal>>>>,
    activity_tx: watch::Sender<Vec<(String, TerminalActivity)>>,
    /// Bumped as each terminal opens ([`Terminals::watch_opened`]).
    opened_tx: watch::Sender<u64>,
    /// Each terminal's chat, kept past the terminal's close: a server it
    /// backgrounded outlives it and still belongs to that chat's previews.
    chats: Mutex<VecDeque<(String, String)>>,
}

/// Terminals whose chat [`Terminals::chats`] still remembers.
const REMEMBERED_TERMINAL_CHATS: usize = 4096;

impl TerminalsInner {
    /// Every terminal, the map's lock let go once they are taken: a terminal's
    /// own lock is never taken under the map's.
    fn snapshot(&self) -> Vec<(String, Arc<Mutex<LiveTerminal>>)> {
        lock(&self.sessions)
            .iter()
            .map(|(id, session)| (id.clone(), session.clone()))
            .collect()
    }

    /// Called without a LiveTerminal lock, and takes each terminal's lock
    /// with the map's let go ([`Self::snapshot`]). Only status transitions, never ordinary output,
    /// rebuild this bounded projection.
    fn publish_activity(&self) {
        let mut chats = std::collections::BTreeMap::<String, TerminalActivity>::new();
        // Each terminal is looked at with the map let go: no terminal's lock
        // is ever waited on while holding every terminal's.
        for (id, session) in self.snapshot() {
            let session = lock(&session);
            let Some(chat) = &session.chat_id else {
                continue;
            };
            let Some((report, updated_at)) = session.programs.summary(session.seen_at) else {
                continue;
            };
            let activity = TerminalActivity {
                terminal_id: id,
                report,
                updated_at,
            };
            let replace = chats.get(chat).is_none_or(|old| {
                activity.report.state.attention_rank() < old.report.state.attention_rank()
                    || (activity.report.state.attention_rank() == old.report.state.attention_rank()
                        && (activity.updated_at, &activity.terminal_id)
                            > (old.updated_at, &old.terminal_id))
            });
            if replace {
                chats.insert(chat.clone(), activity);
            }
        }
        let snapshot: Vec<_> = chats.into_iter().collect();
        self.activity_tx.send_if_modified(|current| {
            if *current == snapshot {
                false
            } else {
                *current = snapshot;
                true
            }
        });
    }
}

impl Drop for TerminalsInner {
    fn drop(&mut self) {
        let sessions = self
            .sessions
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
            .drain()
            .map(|(_, session)| session)
            .collect::<Vec<_>>();
        for session in sessions {
            dispose(&session, true);
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Clone)]
pub struct Terminals {
    inner: Arc<TerminalsInner>,
}

impl Default for Terminals {
    fn default() -> Self {
        Self::new()
    }
}

fn clamp_size(cols: u16, rows: u16) -> PtySize {
    PtySize {
        cols: cols.clamp(2, 500),
        rows: rows.clamp(1, 300),
        pixel_width: 0,
        pixel_height: 0,
    }
}

/// The user's interactive shell: `$SHELL`, else the platform default.
fn selected_shell() -> String {
    if cfg!(windows) {
        return windows_shell(|name| std::env::var_os(name), |path| path.is_file());
    }
    std::env::var("SHELL")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| {
            if cfg!(target_os = "macos") {
                "/bin/zsh".into()
            } else {
                "/bin/bash".into()
            }
        })
}

/// zsh's own startup files: with none of them in its `ZDOTDIR` (else
/// `HOME`), an interactive zsh runs `zsh-newuser-install` on most Linux
/// systems, whose menu reads the first line typed.
#[cfg(not(windows))]
const ZSH_STARTUP_FILES: [&str; 4] = [".zshenv", ".zprofile", ".zshrc", ".zlogin"];

/// Whether a zsh started in `cwd` with this `ZDOTDIR` and `HOME` may run
/// its new-user wizard: none of [`ZSH_STARTUP_FILES`] is where it looks.
/// With neither known (no `ZDOTDIR`, `HOME` unset or empty), zsh finds its
/// home itself, and it may.
///
/// Only the environment the shell is given is read. A global zshenv
/// (`/etc/zsh/zshenv`, `/etc/zshenv`) runs before zsh looks, and what it
/// does there is not seen: one that sets `ZDOTDIR` outright is fine (zsh
/// then never reads the stand-in), but see [`zsh_quiet_start`] for the
/// two that aren't.
#[cfg(not(windows))]
fn zsh_wizard_may_run(
    cwd: &std::path::Path,
    zdotdir: Option<&std::ffi::OsStr>,
    home: Option<&std::ffi::OsStr>,
) -> bool {
    let Some(dir) = zdotdir.or(home.filter(|home| !home.is_empty())) else {
        return true;
    };
    // zsh joins them as `$dir/$file`, an empty `ZDOTDIR` reading as `/`
    // (so it is never taken as relative), and a relative one from the
    // shell's own folder, not the engine's.
    let dir = if !dir.is_empty() && std::path::Path::new(dir).is_relative() {
        cwd.join(dir).into_os_string()
    } else {
        dir.to_os_string()
    };
    !ZSH_STARTUP_FILES.iter().any(|file| {
        let mut path = dir.clone();
        path.push("/");
        path.push(file);
        std::path::Path::new(&path).exists()
    })
}

/// `value` as one single-quoted shell word.
#[cfg(not(windows))]
fn shell_quoted(value: &[u8]) -> Vec<u8> {
    let mut quoted = vec![b'\''];
    for &byte in value {
        if byte == b'\'' {
            quoted.extend_from_slice(b"'\\''");
        } else {
            quoted.push(byte);
        }
    }
    quoted.push(b'\'');
    quoted
}

/// What the stand-in `.zshenv` says: `ZDOTDIR` back as it was (`zdotdir`,
/// or unset), then the user's own `.zshenv` if there is one by now, so
/// every later startup file is zsh's usual.
#[cfg(not(windows))]
fn zsh_quiet_zshenv(zdotdir: Option<&std::ffi::OsStr>) -> Vec<u8> {
    use std::os::unix::ffi::OsStrExt;
    let mut script = b"# Zeron: stands in for the startup files this zsh has none of, so its\n\
# new-user wizard doesn't take the action's first line.\n"
        .to_vec();
    match zdotdir {
        Some(dir) => {
            script.extend_from_slice(b"ZDOTDIR=");
            script.extend(shell_quoted(dir.as_bytes()));
            script.push(b'\n');
        }
        None => script.extend_from_slice(b"unset ZDOTDIR\n"),
    }
    script.extend_from_slice(
        b"if [[ -r \"${ZDOTDIR-$HOME}/.zshenv\" ]]; then builtin source \"${ZDOTDIR-$HOME}/.zshenv\"; fi\n",
    );
    script
}

/// A `ZDOTDIR` of Zeron's own for a zsh that would otherwise run its
/// new-user wizard ([`zsh_wizard_may_run`]): its `.zshenv` is there, so
/// zsh skips the wizard, and puts back the user's `ZDOTDIR` before any
/// other startup file is read. None when the user has startup files, or
/// when the folder can't be made (the shell then starts as it would, and
/// the wizard may take the action: logged as a warning).
///
/// What it can't see: a global zshenv runs first, with the stand-in as
/// `ZDOTDIR`.
/// - One that gives `ZDOTDIR` a default only when it is unset
///   (`ZDOTDIR=${ZDOTDIR:-$HOME/.config/zsh}`) keeps the stand-in; the
///   stand-in then puts back the `ZDOTDIR` the engine saw (none), and the
///   files in that default folder are not read for the action.
/// - One that turns off `RCS` (`unsetopt RCS`) skips the stand-in, so
///   `ZDOTDIR` stays the stand-in for the whole session, and for whatever
///   the action leaves running after the terminal closes and the folder
///   is gone.
#[cfg(not(windows))]
fn zsh_quiet_start(
    cwd: &std::path::Path,
    zdotdir: Option<&std::ffi::OsStr>,
    home: Option<&std::ffi::OsStr>,
) -> Option<tempfile::TempDir> {
    if !zsh_wizard_may_run(cwd, zdotdir, home) {
        return None;
    }
    let made = tempfile::Builder::new()
        .prefix("zeron-zdotdir-")
        .tempdir()
        .and_then(|dir| {
            std::fs::write(dir.path().join(".zshenv"), zsh_quiet_zshenv(zdotdir))?;
            Ok(dir)
        });
    match made {
        Ok(dir) => Some(dir),
        Err(err) => {
            tracing::warn!(error = %err, "could not make a ZDOTDIR to skip zsh's new-user wizard");
            None
        }
    }
}

/// Windows' interactive shell, chosen as `pill-node`'s jobs choose theirs
/// (its `jobs::windows_shell_for`): PowerShell 7 (`pwsh.exe` in an
/// absolute folder on `PATH`), else the Windows PowerShell every Windows
/// has (under an absolute `%SystemRoot%`: `System32\WindowsPowerShell\v1.0`),
/// else `cmd.exe`: the one under an absolute `%SystemRoot%`
/// (`System32\cmd.exe`) where it is there, else an absolute `%COMSPEC%`,
/// else plain `cmd.exe`. Only absolute folders: an empty or relative one
/// (`;;`, `.`, a relative `%SystemRoot%` or `%COMSPEC%`) would be looked up
/// from the node's own folder, where a planted `pwsh.exe` or `cmd.exe`
/// would then be every terminal's shell. PowerShell, not cmd: its prompt
/// ends in a space and PSReadLine colours what's typed, as a terminal on
/// macOS or Linux does. `var` reads the environment and `exists` the disk,
/// so it is tested on every system.
fn windows_shell(
    var: impl Fn(&str) -> Option<std::ffi::OsString>,
    exists: impl Fn(&std::path::Path) -> bool,
) -> String {
    let pwsh = var("PATH")
        .into_iter()
        .flat_map(|path| std::env::split_paths(&path).collect::<Vec<_>>())
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join("pwsh.exe"))
        .find(|path| exists(path));
    let system32 = var("SystemRoot")
        .map(std::path::PathBuf::from)
        .filter(|root| root.is_absolute())
        .map(|root| root.join("System32"));
    let windows_powershell = system32
        .as_ref()
        .map(|dir| {
            dir.join("WindowsPowerShell")
                .join("v1.0")
                .join("powershell.exe")
        })
        .filter(|path| exists(path));
    let cmd = || {
        system32
            .as_ref()
            .map(|dir| dir.join("cmd.exe"))
            .filter(|path| exists(path))
            .map(std::path::PathBuf::into_os_string)
            .or_else(|| {
                var("COMSPEC").filter(|comspec| {
                    !comspec.is_empty() && std::path::Path::new(comspec).is_absolute()
                })
            })
    };
    pwsh.or(windows_powershell)
        .map(std::path::PathBuf::into_os_string)
        .or_else(cmd)
        .map(|shell| shell.to_string_lossy().into_owned())
        .unwrap_or_else(|| "cmd.exe".into())
}

/// Whether `shell` is PowerShell (7's `pwsh` or Windows PowerShell), which
/// prints a banner as it starts unless told `-NoLogo`. Its last part, split
/// at either slash: a Windows path reads the same wherever it's asked
/// (`std::path` splits at `\` only on Windows, and the tests run on all).
#[cfg(any(windows, test))]
fn is_powershell(shell: &str) -> bool {
    let file = shell.rsplit(['/', '\\']).next().unwrap_or(shell);
    let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
    matches!(stem.to_ascii_lowercase().as_str(), "pwsh" | "powershell")
}

impl Terminals {
    /// Requires a tokio runtime (spawns the exited-session reaper).
    pub fn new() -> Self {
        let (activity_tx, _) = watch::channel(Vec::new());
        let terminals = Self {
            inner: Arc::new(TerminalsInner {
                sessions: Mutex::new(HashMap::new()),
                activity_tx,
                opened_tx: watch::Sender::new(0),
                chats: Mutex::new(VecDeque::new()),
            }),
        };
        tokio::spawn(reaper_task(Arc::downgrade(&terminals.inner)));
        terminals
    }

    pub(crate) fn watch_activity(&self) -> watch::Receiver<Vec<(String, TerminalActivity)>> {
        self.inner.activity_tx.subscribe()
    }

    /// Changes as each terminal opens (preview discovery wakes on it).
    pub(crate) fn watch_opened(&self) -> watch::Receiver<u64> {
        self.inner.opened_tx.subscribe()
    }

    /// Seen results no longer compete with new results in other program
    /// records or terminals. Keep the records themselves for app inheritance.
    pub(crate) fn refresh_seen(&self, chats: &[Arc<zeron_proto::Chat>]) {
        let mut changed = false;
        for (_, session) in self.inner.snapshot() {
            let mut session = lock(&session);
            let seen = session.chat_id.as_deref().and_then(|id| {
                chats
                    .iter()
                    .find(|chat| chat.id == id)
                    .and_then(|chat| chat.last_seen_at)
            });
            if session.seen_at != seen {
                session.seen_at = seen;
                changed = true;
            }
        }
        if changed {
            self.inner.publish_activity();
        }
    }

    /// Attach an engine-owned terminal to its chat after opening. Reports may
    /// arrive before this call; publish the current projection immediately.
    pub fn associate_chat(&self, terminal_id: &str, chat_id: &str) -> Result<(), EngineError> {
        let session = self.session(terminal_id)?;
        lock(&session).chat_id = Some(chat_id.to_owned());
        {
            let mut chats = lock(&self.inner.chats);
            chats.retain(|(terminal, _)| terminal != terminal_id);
            chats.push_back((terminal_id.to_owned(), chat_id.to_owned()));
            while chats.len() > REMEMBERED_TERMINAL_CHATS {
                chats.pop_front();
            }
        }
        self.inner.publish_activity();
        Ok(())
    }

    /// Terminal id → chat for every terminal opened for a chat, open or
    /// since closed (the newest [`REMEMBERED_TERMINAL_CHATS`]). Everything a
    /// terminal starts carries its id (see [`zeron_proto::ORIGIN_ENV`]).
    pub fn chats(&self) -> HashMap<String, String> {
        lock(&self.inner.chats).iter().cloned().collect()
    }

    /// Open a login shell in `cwd`. The PTY outlives every subscriber; it dies on
    /// [`Self::close`], shell exit + TTL, or engine shutdown.
    pub fn open(&self, cwd: &str, cols: u16, rows: u16) -> Result<TerminalSession, EngineError> {
        self.open_with_environment(cwd, cols, rows, &HashMap::new())
    }

    /// Open a login shell with host-resolved environment overrides.
    pub fn open_with_environment(
        &self,
        cwd: &str,
        cols: u16,
        rows: u16,
        environment: &HashMap<String, String>,
    ) -> Result<TerminalSession, EngineError> {
        self.open_with_shell_and_environment(cwd, cols, rows, None, environment)
    }

    /// Explicit shell override (tests use `/bin/sh`).
    pub fn open_with_shell(
        &self,
        cwd: &str,
        cols: u16,
        rows: u16,
        shell: Option<&str>,
    ) -> Result<TerminalSession, EngineError> {
        self.open_with_shell_and_environment(cwd, cols, rows, shell, &HashMap::new())
    }

    /// Explicit shell and environment override for focused integration tests.
    pub fn open_with_shell_and_environment(
        &self,
        cwd: &str,
        cols: u16,
        rows: u16,
        shell: Option<&str>,
        environment: &HashMap<String, String>,
    ) -> Result<TerminalSession, EngineError> {
        self.open_session(cwd, cols, rows, shell, environment, None)
    }

    /// Run an exact command in a fresh interactive login shell. On Unix, only a
    /// short bootstrap crosses the PTY's limited initial canonical line buffer.
    pub fn open_with_command(
        &self,
        cwd: &str,
        cols: u16,
        rows: u16,
        environment: &HashMap<String, String>,
        command: &str,
    ) -> Result<TerminalSession, EngineError> {
        self.open_session(cwd, cols, rows, None, environment, Some(command))
    }

    #[allow(clippy::too_many_arguments)]
    fn open_session(
        &self,
        cwd: &str,
        cols: u16,
        rows: u16,
        shell: Option<&str>,
        environment: &HashMap<String, String>,
        command: Option<&str>,
    ) -> Result<TerminalSession, EngineError> {
        if lock(&self.inner.sessions).len() >= MAX_TERMINALS {
            return Err(EngineError::Other(format!(
                "Too many open terminals (maximum {MAX_TERMINALS})"
            )));
        }
        if !std::fs::metadata(cwd).map(|m| m.is_dir()).unwrap_or(false) {
            return Err(EngineError::Other(
                "Session working directory is unavailable".into(),
            ));
        }

        let shell = shell.map(str::to_string).unwrap_or_else(selected_shell);
        let shell_name = std::path::Path::new(&shell)
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| shell.clone());

        // Named before the shell starts, so everything it runs carries it.
        let id = new_id();
        let mut environment = environment.clone();
        environment.insert(
            zeron_proto::ORIGIN_ENV.to_owned(),
            zeron_proto::terminal_origin(&id),
        );
        let environment = &environment;

        #[cfg(windows)]
        let (initial_script, bootstrap) = (None, command.map(|command| format!("{command}\r")));
        #[cfg(not(windows))]
        let (initial_script, bootstrap) = if let Some(command) = command {
            let (suffix, source) = match shell_name.as_str() {
                "fish" => (".fish", "source \"$ZERON_ACTION_SCRIPT\"\r"),
                _ => (".sh", ". \"$ZERON_ACTION_SCRIPT\"\r"),
            };
            let mut script = tempfile::Builder::new()
                .prefix("zeron-action-")
                .suffix(suffix)
                .tempfile()?;
            script.write_all(command.as_bytes())?;
            script.flush()?;
            (Some(script), Some(source.to_string()))
        } else {
            (None, None)
        };

        #[cfg(windows)]
        let (master, mut child) =
            windows::open(&shell, cwd, clamp_size(cols, rows), environment)
                .map_err(|e| EngineError::Other(format!("could not open Windows terminal: {e}")))?;
        #[cfg(windows)]
        let zsh_startup: Option<tempfile::TempDir> = None;
        #[cfg(not(windows))]
        let (master, mut child, zsh_startup) = {
            let pty = native_pty_system();
            let pair = pty
                .openpty(clamp_size(cols, rows))
                .map_err(|e| EngineError::Other(format!("could not open a pty: {e}")))?;
            let mut cmd = CommandBuilder::new(&shell);
            if !cfg!(windows) {
                cmd.arg("-l"); // login shell — the user's real PATH/profile
            }
            cmd.cwd(cwd);
            cmd.env("TERM", "xterm-256color");
            cmd.env("COLORTERM", "truecolor");
            cmd.env("TERM_PROGRAM", "Zeron");
            for (name, value) in environment {
                cmd.env(name, value);
            }
            if let Some(script) = initial_script.as_ref() {
                cmd.env("ZERON_ACTION_SCRIPT", script.path());
            }
            // zsh's new-user wizard would read the bootstrap below as its
            // answer, and the action would never run.
            let zsh_startup = if initial_script.is_some() && shell_name == "zsh" {
                zsh_quiet_start(
                    std::path::Path::new(cwd),
                    cmd.get_env("ZDOTDIR"),
                    cmd.get_env("HOME"),
                )
            } else {
                None
            };
            if let Some(dir) = zsh_startup.as_ref() {
                cmd.env("ZDOTDIR", dir.path());
            }
            let child = pair
                .slave
                .spawn_command(cmd)
                .map_err(|e| EngineError::Other(format!("could not spawn {shell_name}: {e}")))?;
            drop(pair.slave);
            (pair.master, child, zsh_startup)
        };
        let killer = Arc::new(Mutex::new(child.clone_killer()));
        #[cfg(windows)]
        let reader = master
            .try_clone_reader()
            .map_err(|e| EngineError::Other(format!("pty reader: {e}")))?;
        #[cfg(windows)]
        let writer = master
            .take_writer()
            .map_err(|e| EngineError::Other(format!("pty writer: {e}")))?;
        #[cfg(windows)]
        let writer = PtyInput::start(&id, writer);
        // Ends of Zeron's own, not `portable-pty`'s, whose reads and writes
        // can't be called off (its writer writes once more as it is dropped).
        #[cfg(not(windows))]
        let (reading, reader, writer) = {
            let ends = || {
                let (reading, writing) = (unix::Cancel::new()?, unix::Cancel::new()?);
                let reader = unix::PtyEnd::of(&*master, reading.clone())?;
                let writer = unix::PtyEnd::of(&*master, writing.clone())?;
                std::io::Result::Ok((reading, writing, reader, writer))
            };
            let (reading, writing, reader, writer) = ends().map_err(|e| {
                let _ = lock(&killer).kill();
                EngineError::Other(format!("pty reader and writer: {e}"))
            })?;
            let writer = PtyInput::start(&id, Box::new(writer), writing);
            (reading, Box::new(reader) as Box<dyn Read + Send>, writer)
        };
        let writer = writer.map_err(|e| {
            let _ = lock(&killer).kill();
            EngineError::Other(format!("pty writer thread: {e}"))
        })?;

        let session = Arc::new(Mutex::new(LiveTerminal {
            chat_id: None,
            seen_at: None,
            programs: ProgramTracker::default(),
            initial_script,
            zsh_startup,
            #[cfg(all(test, windows))]
            process_id: child.process_id().expect("ConPTY child has a process id"),
            #[cfg(unix)]
            shell_pid: child.process_id(),
            master: Some(master),
            writer: Some(writer),
            killer,
            #[cfg(not(windows))]
            reading,
            #[cfg(windows)]
            reader_thread: None,
            #[cfg(windows)]
            cleanup: None,
            subscribers: Vec::new(),
            replies: replies::HostReplies::new(
                clamp_size(cols, rows).cols,
                clamp_size(cols, rows).rows,
            ),
            replay: VecDeque::new(),
            replay_bytes: 0,
            seq: 0,
            last_active_at: std::time::Instant::now(),
            exited: false,
            support_replies: 0,
            support_window: std::time::Instant::now(),
            applied_inputs: AppliedInputs::default(),
        }));
        lock(&self.inner.sessions).insert(id.clone(), session.clone());
        self.inner.opened_tx.send_modify(|n| *n = n.wrapping_add(1));

        // Raw PTY bytes: blocking reader thread → batcher task.
        let (raw_tx, raw_rx) = mpsc::unbounded_channel::<Vec<u8>>();
        let reader_thread = std::thread::Builder::new()
            .name(format!("pty-read-{id}"))
            .spawn(move || read_pty(reader, raw_tx))
            .map_err(|e| {
                #[cfg(windows)]
                {
                    lock(&self.inner.sessions).remove(&id);
                    dispose(&session, true);
                }
                EngineError::Other(format!("pty reader thread: {e}"))
            })?;
        #[cfg(windows)]
        {
            lock(&session).reader_thread = Some(reader_thread);
        }
        #[cfg(not(windows))]
        drop(reader_thread);
        #[cfg(not(windows))]
        let wait = {
            let pid = child.process_id();
            tokio::task::spawn_blocking(move || {
                let signal = pid.and_then(unix::ended_by);
                child.wait().map(|status| (status, signal))
            })
        };
        #[cfg(windows)]
        let wait = {
            // Shell lifetime must not consume workers needed by other Windows
            // process pipes, nor delay resuming a new terminal behind them.
            let (tx, rx) = tokio::sync::oneshot::channel();
            std::thread::Builder::new()
                .name(format!("pty-wait-{id}"))
                .spawn(move || {
                    let _ = tx.send(child.wait().map(|status| (status, None)));
                })
                .map_err(|e| {
                    lock(&self.inner.sessions).remove(&id);
                    dispose(&session, true);
                    EngineError::Other(format!("pty wait thread: {e}"))
                })?;
            tokio::spawn(async move { rx.await.map_err(std::io::Error::other)? })
        };
        tokio::spawn(pump_output(
            Arc::downgrade(&session),
            Arc::downgrade(&self.inner),
            raw_rx,
            wait,
        ));

        if let Some(bootstrap) = bootstrap
            && let Err(err) = self.write_bytes(&id, bootstrap.as_bytes())
        {
            let _ = self.close(&id);
            return Err(err);
        }

        Ok(TerminalSession {
            id,
            cwd: cwd.to_string(),
            shell: shell_name,
            host_replies: true,
        })
    }

    fn session(&self, terminal_id: &str) -> Result<Arc<Mutex<LiveTerminal>>, EngineError> {
        lock(&self.inner.sessions)
            .get(terminal_id)
            .cloned()
            .ok_or_else(|| EngineError::Other("Terminal not found".into()))
    }

    /// Replay (from `after_seq`, bounded 1MB window) then live tail. The stream
    /// ends after `Exit`; detaching (dropping the stream) leaves the PTY running.
    pub fn subscribe(
        &self,
        terminal_id: &str,
        after_seq: Option<u64>,
    ) -> Result<mpsc::UnboundedReceiver<TerminalEvent>, EngineError> {
        self.subscribe_viewer(terminal_id, after_seq, false)
    }

    /// [`Self::subscribe`] for a viewer; `answers_itself` marks an app from
    /// before host replies, which answers terminal queries from its own
    /// emulator — while one is attached the host stays silent.
    pub fn subscribe_viewer(
        &self,
        terminal_id: &str,
        after_seq: Option<u64>,
        answers_itself: bool,
    ) -> Result<mpsc::UnboundedReceiver<TerminalEvent>, EngineError> {
        let session = self.session(terminal_id)?;
        let mut session = lock(&session);
        session.last_active_at = std::time::Instant::now();
        let (tx, rx) = mpsc::unbounded_channel();
        let after = after_seq.unwrap_or(0);
        for event in &session.replay {
            let seq = match event {
                TerminalEvent::Data { seq, .. } | TerminalEvent::Exit { seq, .. } => *seq,
            };
            if seq > after {
                let _ = tx.send(event.clone());
            }
        }
        if !session.exited {
            session.subscribers.push((tx, answers_itself));
        }
        // On an exited session `tx` drops here: the stream ends after the replay.
        Ok(rx)
    }

    /// Write input bytes; `data` is base64 (matching `Data` events), with a plain
    /// UTF-8 fallback for lenient callers.
    pub fn write(&self, terminal_id: &str, data: &str) -> Result<(), EngineError> {
        let bytes = BASE64
            .decode(data)
            .unwrap_or_else(|_| data.as_bytes().to_vec());
        self.write_bytes(terminal_id, &bytes)
    }

    /// Write trusted host-side bytes without applying the RPC base64 decoder.
    pub fn write_bytes(&self, terminal_id: &str, bytes: &[u8]) -> Result<(), EngineError> {
        if bytes.len() > MAX_INPUT_BYTES {
            return Err(EngineError::Other("Terminal input is too large".into()));
        }
        let session = self.session(terminal_id)?;
        let writer = {
            let mut session = lock(&session);
            if session.exited {
                return Err(EngineError::Other("Terminal has exited".into()));
            }
            session.last_active_at = std::time::Instant::now();
            session
                .writer
                .clone()
                .ok_or_else(|| EngineError::Other("Terminal has exited".into()))?
        };
        // Written with the terminal's lock let go: a write the PTY takes no
        // more of waits here alone.
        writer
            .write(bytes.to_vec())
            .map_err(|e| EngineError::Other(format!("Terminal write failed: {e}")))
    }

    /// Write input a remote viewer numbered: applied only if `seq` is newer
    /// than the last one applied from `client`. Returns whether it was
    /// applied (a replay of already-applied input is acknowledged, not
    /// written twice).
    pub fn write_sequenced(
        &self,
        terminal_id: &str,
        client: &str,
        seq: u64,
        bytes: &[u8],
    ) -> Result<bool, EngineError> {
        {
            let session = self.session(terminal_id)?;
            let mut session = lock(&session);
            if seq <= session.applied_inputs.last(client).map_or(0, |(_, applied)| applied) {
                return Ok(false);
            }
            session.applied_inputs.record(client, seq);
        }
        self.write_bytes(terminal_id, bytes)?;
        Ok(true)
    }

    /// [`Self::write_sequenced`] where nothing has to be waited for: the
    /// input is queued for the terminal's writer thread, in its order, and
    /// this returns at once (`Ok`, as for input already applied). Safe on an
    /// async worker: it never waits on the PTY, on the queue, or on the
    /// terminal's lock. What it can't take now (the queue full, the lock
    /// held, the terminal gone or exited, too many bytes) is given back
    /// whole, nothing of it recorded, for [`Self::write_sequenced`] to write
    /// or refuse. A write the PTY then refuses is told to `failed`.
    pub fn try_write_sequenced(
        &self,
        terminal_id: &str,
        client: String,
        seq: u64,
        bytes: Vec<u8>,
        failed: &InputFailed,
    ) -> Result<(), (String, Vec<u8>)> {
        if bytes.len() > MAX_INPUT_BYTES {
            return Err((client, bytes));
        }
        let Ok(session) = self.session(terminal_id) else {
            return Err((client, bytes));
        };
        let Ok(mut live) = session.try_lock() else {
            return Err((client, bytes));
        };
        let live = &mut *live;
        // A viewer's first input makes its place among those remembered: the
        // slow way's.
        let Some((at, applied)) = live.applied_inputs.last(&client) else {
            return Err((client, bytes));
        };
        if seq <= applied {
            return Ok(());
        }
        let Some(writer) = live.writer.as_ref().filter(|_| !live.exited) else {
            return Err((client, bytes));
        };
        // Queued and recorded under the lock (neither waits), so input
        // numbered later is never recorded, or queued, ahead of it.
        writer.try_write(client, seq, bytes, failed)?;
        live.applied_inputs.record_at(at, seq);
        live.last_active_at = std::time::Instant::now();
        Ok(())
    }

    pub fn resize(&self, terminal_id: &str, cols: u16, rows: u16) -> Result<(), EngineError> {
        let session = self.session(terminal_id)?;
        let mut session = lock(&session);
        session.last_active_at = std::time::Instant::now();
        if session.exited {
            return Ok(());
        }
        let size = clamp_size(cols, rows);
        session.replies.resize(size.cols, size.rows);
        let Some(master) = session.master.as_ref() else {
            return Ok(());
        };
        master
            .resize(size)
            .map_err(|e| EngineError::Other(format!("Terminal resize failed: {e}")))
    }

    /// Whether closing it would end a program (something other than the
    /// shell in its foreground), and whether its shell has exited: what a
    /// viewer asks before closing a terminal's tab.
    pub fn status(&self, terminal_id: &str) -> Result<TerminalStatus, EngineError> {
        let session = self.session(terminal_id)?;
        let live = lock(&session);
        if live.exited {
            return Ok(TerminalStatus { busy: false, exited: true });
        }
        #[cfg(unix)]
        let busy = match (
            live.master.as_ref().and_then(|m| m.process_group_leader()),
            live.shell_pid,
        ) {
            (Some(leader), Some(shell)) => leader > 0 && leader as u32 != shell,
            _ => false,
        };
        #[cfg(not(unix))]
        let busy = false;
        Ok(TerminalStatus { busy, exited: false })
    }

    /// The process leading the terminal's foreground when it is not its
    /// shell (a program running, as [`Self::status`]'s `busy`): what a
    /// viewer names in its tab. None on Windows.
    pub fn foreground_process(&self, terminal_id: &str) -> Result<Option<u32>, EngineError> {
        let session = self.session(terminal_id)?;
        let live = lock(&session);
        if live.exited {
            return Ok(None);
        }
        #[cfg(unix)]
        let leader = match (
            live.master.as_ref().and_then(|m| m.process_group_leader()),
            live.shell_pid,
        ) {
            (Some(leader), Some(shell)) if leader > 0 && leader as u32 != shell => Some(leader as u32),
            _ => None,
        };
        #[cfg(not(unix))]
        let leader = None;
        Ok(leader)
    }

    /// What a viewer names a terminal by beside its program: its shell's
    /// process (while it runs; Unix only), and what was said in it of its
    /// title and its folder.
    pub fn described(&self, terminal_id: &str) -> Result<Described, EngineError> {
        let session = self.session(terminal_id)?;
        let live = lock(&session);
        // The master goes as the shell is waited for: its process id may be
        // another's from then on.
        #[cfg(unix)]
        let shell = live.shell_pid.filter(|_| live.master.is_some() && !live.exited);
        #[cfg(not(unix))]
        let shell = None;
        Ok(Described {
            shell,
            title: live.replies.title(),
            folder: live.programs.folder().map(str::to_owned),
        })
    }

    /// Kill the shell (if still running) and drop the session + replay buffer.
    pub fn close(&self, terminal_id: &str) -> Result<(), EngineError> {
        let session = lock(&self.inner.sessions)
            .remove(terminal_id)
            .ok_or_else(|| EngineError::Other("Terminal not found".into()))?;
        self.inner.publish_activity();
        if dispose(&session, true) {
            Ok(())
        } else {
            Err(EngineError::Other(
                "Windows terminal reader did not finish cleanup".into(),
            ))
        }
    }

    /// Any live PTY (the reaper prunes exited ones) — restarts kill shells, so
    /// the auto-updater waits for none.
    pub fn any_open(&self) -> bool {
        !lock(&self.inner.sessions).is_empty()
    }

    /// Engine shutdown: kill every live shell.
    pub fn shutdown(&self) {
        let sessions: Vec<_> = lock(&self.inner.sessions).drain().map(|(_, s)| s).collect();
        self.inner.publish_activity();
        for session in sessions {
            dispose(&session, true);
        }
    }
}

fn dispose(session: &Arc<Mutex<LiveTerminal>>, kill: bool) -> bool {
    let (killer, exited) = {
        let mut session = lock(session);
        session.subscribers.clear();
        // Nobody waits on its input any longer.
        if let Some(writer) = session.writer.as_ref() {
            writer.close();
        }
        (session.killer.clone(), session.exited)
    };
    // Killed under the killer's own lock alone: a write wedged on the PTY's
    // input never stands in the way.
    if kill
        && !exited
        && let Err(err) = lock(&killer).kill()
    {
        tracing::debug!(error = %err, "terminal kill failed (already exited?)");
    }
    let mut session = lock(session);
    // The PTY goes now, whatever still holds its other side: its threads end
    // and every descriptor of its master closes, which hangs it up.
    #[cfg(not(windows))]
    {
        session.reading.cancel();
        session.writer.take();
        session.master.take();
    }
    session.initial_script.take();
    session.zsh_startup.take();
    #[cfg(windows)]
    {
        let cleanup = windows::Cleanup::start(&mut session);
        drop(session);
        if !cleanup.wait(Duration::from_secs(5)) {
            tracing::warn!("Windows terminal cleanup did not acknowledge completion");
            return false;
        }
    }
    true
}

/// Blocking PTY reader: forwards raw chunks until EOF. A closed PTY reads as an
/// error on some platforms (EIO on Linux once the shell exits) — both end the loop.
fn read_pty(mut reader: Box<dyn Read + Send>, tx: mpsc::UnboundedSender<Vec<u8>>) {
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        match reader.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if tx.send(buf[..n].to_vec()).is_err() {
                    // ConPTY must finish writing even when the output pump is
                    // gone; stopping this reader can deadlock ClosePseudoConsole.
                    #[cfg(not(windows))]
                    break;
                }
            }
        }
    }
}

/// How a shell ended: its status, and the signal that ended it (Unix).
type Ended = (portable_pty::ExitStatus, Option<String>);

/// Turns raw chunks into `Data` events: immediately after a quiet spell, at
/// most once per [`TERMINAL_OUTPUT_BATCH_MS`] while output keeps coming.
/// ConPTY keeps its output pipe open while the pseudoconsole handle is alive, even after
/// the child exits, so child wait and output reads must be driven concurrently. Once the
/// child is gone we close the PTY handles, drain its final buffered output, then emit `Exit`.
/// Holds only a weak session handle so a closed terminal tears this task down.
async fn pump_output(
    session: Weak<Mutex<LiveTerminal>>,
    terminals: Weak<TerminalsInner>,
    mut raw_rx: mpsc::UnboundedReceiver<Vec<u8>>,
    mut wait: tokio::task::JoinHandle<Result<Ended, std::io::Error>>,
) {
    let batch = Duration::from_millis(TERMINAL_OUTPUT_BATCH_MS);
    let emit = |buffer: Vec<u8>| -> bool {
        let Some(session) = session.upgrade() else {
            return false;
        };
        let mut session = lock(&session);
        let update = session.programs.feed(&buffer);
        // Answer terminal queries now, beside the PTY: a viewer's answer
        // could arrive after the program stopped waiting. Queued for the
        // terminal's writer thread, never written here: this runs under the
        // session lock, and a program that never reads stdin fills the
        // PTY's input.
        let answers = session.replies.feed(&buffer);
        if !answers.is_empty()
            && session.host_answers()
            && let Some(writer) = session.writer.as_ref()
        {
            writer.answer(answers);
        }
        // Answer from the PTY owner, not a viewport: detection must work while
        // detached and must not be replayed when another viewer attaches.
        // At most one per batch and a few per window.
        if update.queries > 0 && session.support_window.elapsed() >= SUPPORT_WINDOW {
            session.support_window = std::time::Instant::now();
            session.support_replies = 0;
        }
        if update.queries > 0 && session.support_replies < MAX_SUPPORT_REPLIES {
            session.support_replies += 1;
            if let Some(writer) = session.writer.as_ref() {
                writer.answer(SUPPORT_REPLY.to_vec());
            }
        }
        // A burst is split at [`MAX_EVENT_BYTES`], each piece its own seq.
        for piece in buffer.chunks(MAX_EVENT_BYTES) {
            let seq = session.next_seq();
            session.emit(TerminalEvent::Data {
                seq,
                data: BASE64.encode(piece),
            });
        }
        drop(session);
        if update.changed
            && let Some(terminals) = terminals.upgrade()
        {
            terminals.publish_activity();
        }
        true
    };

    // Output that follows a quiet spell (a keystroke's echo) goes out the
    // moment it is read; only a continuous stream waits out the pacing
    // interval. Idle terminals need no timer.
    let flush = tokio::time::sleep(batch);
    tokio::pin!(flush);
    let mut buffer = Vec::new();
    let mut raw_open = true;
    let mut exit_code = None;
    let mut signal = None;
    let mut last_emit = tokio::time::Instant::now() - batch;

    while raw_open || exit_code.is_none() {
        tokio::select! {
            chunk = raw_rx.recv(), if raw_open => match chunk {
                Some(chunk) => {
                    let was_empty = buffer.is_empty();
                    buffer.extend_from_slice(&chunk);
                    // Whatever the reader already has queued rides along.
                    while let Ok(more) = raw_rx.try_recv() {
                        buffer.extend_from_slice(&more);
                    }
                    let now = tokio::time::Instant::now();
                    if now >= last_emit + batch {
                        last_emit = now;
                        if !emit(std::mem::take(&mut buffer)) {
                            return;
                        }
                    } else if was_empty {
                        flush.as_mut().reset(last_emit + batch);
                    }
                },
                None => raw_open = false,
            },
            result = &mut wait, if exit_code.is_none() => {
                exit_code = Some(match result {
                    Ok(Ok((status, by))) => {
                        signal = by;
                        status.exit_code() as i32
                    }
                    Ok(Err(err)) => {
                        tracing::debug!(error = %err, "terminal wait failed");
                        -1
                    }
                    Err(err) => {
                        tracing::debug!(error = %err, "terminal wait task failed");
                        -1
                    }
                });

                let Some(session) = session.upgrade() else {
                    return;
                };
                #[cfg(windows)]
                {
                    let cleanup = windows::Cleanup::start(&mut lock(&session));
                    if !cleanup.wait_async().await {
                        tracing::warn!("Windows terminal cleanup failed");
                    }
                }
                #[cfg(not(windows))]
                {
                    let (master, writer) = {
                        let mut session = lock(&session);
                        (session.master.take(), session.writer.take())
                    };
                    if let Some(writer) = writer.as_ref() {
                        writer.close();
                    }
                    let _ = tokio::task::spawn_blocking(move || {
                        drop(writer);
                        drop(master);
                    }).await;
                }
            }
            _ = &mut flush, if !buffer.is_empty() => {
                last_emit = tokio::time::Instant::now();
                if !emit(std::mem::take(&mut buffer)) {
                    return;
                }
            }
        }
    }

    if !buffer.is_empty() && !emit(buffer) {
        return;
    }
    if let Some(session) = session.upgrade() {
        let mut session = lock(&session);
        session.programs.end_command();
        let seq = session.next_seq();
        session.emit(TerminalEvent::Exit {
            seq,
            exit_code: exit_code.unwrap_or(-1),
            signal,
        });
        drop(session);
        if let Some(terminals) = terminals.upgrade() {
            terminals.publish_activity();
        }
    }
}

/// Live shells never expire on idleness — a detached session is the user's running
/// process. Only EXITED sessions are swept after [`EXITED_TTL`]: they're inert
/// replay buffers held so a returning viewer can show the tail + exit status.
async fn reaper_task(inner: Weak<TerminalsInner>) {
    let mut tick = tokio::time::interval(REAPER_INTERVAL);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    tick.tick().await; // consume the immediate first tick
    loop {
        tick.tick().await;
        let Some(inner) = inner.upgrade() else { break };
        // Each terminal is looked at with the map let go, then the expired
        // ones taken out of it (each only if it is still the one looked at).
        let expired: Vec<(String, Arc<Mutex<LiveTerminal>>)> = inner
            .snapshot()
            .into_iter()
            .filter(|(_, session)| {
                let session = lock(session);
                session.exited && session.last_active_at.elapsed() > EXITED_TTL
            })
            .collect();
        if !expired.is_empty() {
            let mut sessions = lock(&inner.sessions);
            for (id, session) in expired {
                if sessions.get(&id).is_some_and(|held| Arc::ptr_eq(held, &session)) {
                    sessions.remove(&id);
                }
            }
        }
        inner.publish_activity();
    }
}

#[cfg(all(test, windows))]
mod windows_tests {
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD as BASE64;
    use zeron_proto::TerminalEvent;

    use super::Terminals;

    const EVENT_TIMEOUT: Duration = Duration::from_secs(15);
    const PROCESS_TIMEOUT: Duration = Duration::from_secs(10);

    #[test]
    fn conpty_close_joins_natural_cleanup_without_blocking_pool_capacity() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .max_blocking_threads(1)
            .build()
            .unwrap();
        runtime.block_on(async {
            // Hold the entire blocking pool before launch. Windows shell launch,
            // exit observation, console close and reader join must still progress.
            let (release_pool, pool_gate) = std::sync::mpsc::channel();
            let (started, pool_started) = tokio::sync::oneshot::channel();
            let blocker = tokio::task::spawn_blocking(move || {
                let _ = started.send(());
                let _ = pool_gate.recv_timeout(Duration::from_secs(20));
            });
            pool_started.await.unwrap();
            let tmp = tempfile::tempdir().unwrap();
            let terminals = Terminals::new();
            let terminal = terminals
                .open_with_shell(
                    tmp.path().to_str().unwrap(),
                    80,
                    24,
                    Some(powershell().to_str().unwrap()),
                )
                .unwrap();
            let session = terminals.session(&terminal.id).unwrap();
            let (release_reader, reader_gate) = std::sync::mpsc::channel();
            let (drained, reader_drained) = tokio::sync::oneshot::channel();
            {
                let mut live = super::lock(&session);
                let reader = live.reader_thread.take().unwrap();
                // Keep reader completion pending after real ConPTY EOF. This
                // exposes the resource-transferred-but-not-finished interval.
                live.reader_thread = Some(std::thread::spawn(move || {
                    reader.join().unwrap();
                    let _ = drained.send(());
                    let _ = reader_gate.recv_timeout(Duration::from_secs(20));
                }));
            }
            wait_for_shell_prompt(&terminals, &terminal.id).await;
            write_line(&terminals, &terminal.id, "exit 0");
            tokio::time::timeout(EVENT_TIMEOUT, reader_drained)
                .await
                .unwrap()
                .unwrap();
            {
                let live = super::lock(&session);
                assert!(
                    live.master.is_none() && live.writer.is_none() && live.reader_thread.is_none()
                );
                assert!(!live.cleanup.as_ref().unwrap().wait(Duration::ZERO));
            }
            let (close_started, close_start) = tokio::sync::oneshot::channel();
            let (done, mut closed) = tokio::sync::oneshot::channel();
            let close_thread = std::thread::spawn(move || {
                let _ = close_started.send(());
                let _ = done.send(terminals.close(&terminal.id));
            });
            close_start.await.unwrap();
            let premature = tokio::time::timeout(Duration::from_millis(250), &mut closed).await;
            // Release gates before asserting, including on the regression path.
            release_reader.send(()).unwrap();
            release_pool.send(()).unwrap();
            blocker.await.unwrap();
            assert!(
                premature.is_err(),
                "close acknowledged an unfinished reader join"
            );
            tokio::time::timeout(Duration::from_secs(5), closed)
                .await
                .unwrap()
                .unwrap()
                .unwrap();
            close_thread.join().unwrap();
        });
    }

    /// An engine the app started ignores Ctrl+C (its own process group), as
    /// this test makes itself: Ctrl+C in its terminal still interrupts what
    /// the shell runs.
    #[test]
    fn ctrl_c_interrupts_a_program_though_the_engine_ignores_it() {
        use windows_sys::Win32::System::Console::SetConsoleCtrlHandler;
        // SAFETY: a null handler with TRUE sets this process's ignore flag,
        // as CREATE_NEW_PROCESS_GROUP does for a detached engine.
        unsafe { SetConsoleCtrlHandler(None, 1) };
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let tmp = tempfile::tempdir().unwrap();
            let terminals = Terminals::new();
            let terminal = terminals
                .open_with_shell(
                    tmp.path().to_str().unwrap(),
                    80,
                    24,
                    Some(powershell().to_str().unwrap()),
                )
                .unwrap();
            wait_for_shell_prompt(&terminals, &terminal.id).await;
            let mut rx = terminals.subscribe(&terminal.id, None).unwrap();
            let mut events = Vec::new();
            write_line(&terminals, &terminal.id, "ping -t localhost");
            collect_until(&mut rx, &mut events, |events| {
                decoded(events).contains("Reply from")
            })
            .await;
            terminals
                .write(&terminal.id, &BASE64.encode("\u{3}"))
                .unwrap();
            // Interrupted, ping sums up what it sent; left running, it never does.
            collect_until(&mut rx, &mut events, |events| {
                decoded(events).contains("Ping statistics")
            })
            .await;
            terminals.close(&terminal.id).unwrap();
        });
    }

    fn powershell() -> PathBuf {
        let path = PathBuf::from(std::env::var_os("SystemRoot").expect("SystemRoot is set"))
            .join("System32")
            .join("WindowsPowerShell")
            .join("v1.0")
            .join("powershell.exe");
        assert!(
            path.is_file(),
            "PowerShell fixture missing: {}",
            path.display()
        );
        path
    }

    fn decoded(events: &[TerminalEvent]) -> String {
        let mut output = Vec::new();
        for event in events {
            if let TerminalEvent::Data { data, .. } = event {
                output.extend(BASE64.decode(data).expect("terminal data is base64"));
            }
        }
        String::from_utf8_lossy(&output).into_owned()
    }

    async fn collect_until(
        rx: &mut tokio::sync::mpsc::UnboundedReceiver<TerminalEvent>,
        events: &mut Vec<TerminalEvent>,
        predicate: impl Fn(&[TerminalEvent]) -> bool,
    ) {
        let deadline = tokio::time::Instant::now() + EVENT_TIMEOUT;
        while !predicate(events) {
            let event = match tokio::time::timeout_at(deadline, rx.recv()).await {
                Ok(Some(event)) => event,
                Ok(None) => panic!(
                    "terminal stream closed before predicate; transcript: {:?}",
                    decoded(events)
                ),
                Err(_) => panic!(
                    "terminal event timed out; transcript: {:?}",
                    decoded(events)
                ),
            };
            events.push(event);
        }
    }

    async fn wait_for_shell_prompt(terminals: &Terminals, terminal_id: &str) {
        let mut rx = terminals
            .subscribe(terminal_id, None)
            .expect("subscribe to startup");
        let mut events = Vec::new();
        collect_until(&mut rx, &mut events, |events| {
            let output = decoded(events);
            output.contains("PS ") && output.contains("> ")
        })
        .await;
    }

    fn write_line(terminals: &Terminals, terminal_id: &str, command: &str) {
        terminals
            .write(terminal_id, &BASE64.encode(format!("{command}\r")))
            .expect("write PowerShell command");
    }

    fn event_seq(event: &TerminalEvent) -> u64 {
        match event {
            TerminalEvent::Data { seq, .. } | TerminalEvent::Exit { seq, .. } => *seq,
        }
    }

    async fn process_exists(pid: u32) -> bool {
        use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
        use windows_sys::Win32::Foundation::{ERROR_INVALID_PARAMETER, STILL_ACTIVE};
        use windows_sys::Win32::System::Threading::{
            GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
        };

        // Launching another PowerShell for each poll measures shell startup,
        // not cleanup. Query the OS directly and never treat access errors as exit.
        let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if raw.is_null() {
            let error = std::io::Error::last_os_error();
            assert_eq!(
                error.raw_os_error(),
                Some(ERROR_INVALID_PARAMETER as i32),
                "could not inspect process {pid}: {error}"
            );
            return false;
        }
        let handle = unsafe { OwnedHandle::from_raw_handle(raw) };
        let mut code = 0;
        assert_ne!(
            unsafe { GetExitCodeProcess(handle.as_raw_handle(), &mut code) },
            0,
            "could not read process {pid} exit status: {}",
            std::io::Error::last_os_error()
        );
        code == STILL_ACTIVE as u32
    }

    async fn wait_for_process_exit(pid: u32) {
        let deadline = tokio::time::Instant::now() + PROCESS_TIMEOUT;
        while process_exists(pid).await {
            assert!(
                tokio::time::Instant::now() < deadline,
                "PowerShell child {pid} survived terminal cleanup"
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    async fn open_pid_fixture(cwd: &Path) -> (Terminals, String, u32) {
        let terminals = Terminals::new();
        let shell = powershell();
        let session = terminals
            .open_with_shell(
                &cwd.to_string_lossy(),
                80,
                24,
                Some(&shell.to_string_lossy()),
            )
            .expect("open PowerShell in ConPTY");
        // Lifecycle tests identify the process through the launcher, not a
        // command typed into PSReadLine while PowerShell is still starting.
        let pid = super::lock(&terminals.session(&session.id).unwrap()).process_id;
        assert!(process_exists(pid).await, "PowerShell child is running");
        wait_for_shell_prompt(&terminals, &session.id).await;
        (terminals, session.id, pid)
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn conpty_unicode_cwd_resize_replay_and_exit() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let cwd = tmp.path().join("conpty-cwd-雪");
        std::fs::create_dir(&cwd).expect("Unicode cwd");
        let terminals = Terminals::new();
        let shell = powershell();
        let session = terminals
            .open_with_shell(
                &cwd.to_string_lossy(),
                80,
                24,
                Some(&shell.to_string_lossy()),
            )
            .expect("open PowerShell in ConPTY");
        assert_eq!(session.cwd, cwd.to_string_lossy());
        assert_eq!(session.shell.to_ascii_lowercase(), "powershell.exe");

        let mut live = terminals.subscribe(&session.id, None).expect("subscribe");
        wait_for_shell_prompt(&terminals, &session.id).await;
        write_line(
            &terminals,
            &session.id,
            "[Console]::OutputEncoding = [Text.UTF8Encoding]::new(); [Console]::WriteLine(('UNICODE:{0}{1}' -f [char]0x96EA,[char]0x2603)); [Console]::WriteLine(('CWD:{0}' -f (Split-Path -Leaf (Get-Location))))",
        );
        let mut first_events = Vec::new();
        collect_until(&mut live, &mut first_events, |events| {
            let output = decoded(events);
            output.contains("UNICODE:雪☃") && output.contains("CWD:conpty-cwd-雪")
        })
        .await;

        terminals
            .resize(&session.id, 111, 37)
            .expect("resize ConPTY");
        write_line(
            &terminals,
            &session.id,
            "[Console]::WriteLine(('SIZE:{0}x{1}' -f [Console]::WindowWidth,[Console]::WindowHeight))",
        );
        collect_until(&mut live, &mut first_events, |events| {
            decoded(events).contains("SIZE:111x37")
        })
        .await;
        let last_seen = first_events
            .iter()
            .map(event_seq)
            .max()
            .expect("at least one terminal event");

        drop(live);
        let mut replay = terminals
            .subscribe(&session.id, None)
            .expect("full replay subscribe");
        let mut replayed = Vec::new();
        collect_until(&mut replay, &mut replayed, |events| {
            let output = decoded(events);
            output.contains("UNICODE:雪☃")
                && output.contains("CWD:conpty-cwd-雪")
                && output.contains("SIZE:111x37")
        })
        .await;
        assert_eq!(event_seq(replayed.first().expect("replayed event")), 1);
        drop(replay);

        let mut resumed = terminals
            .subscribe(&session.id, Some(last_seen))
            .expect("resume subscribe");
        write_line(
            &terminals,
            &session.id,
            "[Console]::WriteLine(('AFTER:{0}' -f (6 * 7)))",
        );
        let mut resumed_events = Vec::new();
        collect_until(&mut resumed, &mut resumed_events, |events| {
            decoded(events).contains("AFTER:42")
        })
        .await;
        assert!(
            resumed_events
                .iter()
                .all(|event| event_seq(event) > last_seen)
        );
        assert!(!decoded(&resumed_events).contains("UNICODE:雪☃"));

        write_line(&terminals, &session.id, "exit 7");
        collect_until(&mut resumed, &mut resumed_events, |events| {
            events
                .iter()
                .any(|event| matches!(event, TerminalEvent::Exit { .. }))
        })
        .await;
        assert!(matches!(
            resumed_events.last(),
            Some(TerminalEvent::Exit { exit_code: 7, .. })
        ));
        assert!(
            tokio::time::timeout(EVENT_TIMEOUT, resumed.recv())
                .await
                .expect("stream closure before deadline")
                .is_none(),
            "stream closes after Exit"
        );
        terminals
            .close(&session.id)
            .expect("remove exited terminal");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn close_and_final_owner_drop_kill_conpty_children() {
        let tmp = tempfile::tempdir().expect("tempdir");

        let (terminals, terminal_id, close_pid) = open_pid_fixture(tmp.path()).await;
        terminals.close(&terminal_id).expect("close live terminal");
        wait_for_process_exit(close_pid).await;

        let (terminals, _terminal_id, drop_pid) = open_pid_fixture(tmp.path()).await;
        drop(terminals);
        wait_for_process_exit(drop_pid).await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn conpty_cleanup_kills_descendants_on_close_shutdown_and_drop() {
        for operation in ["close", "shutdown", "drop"] {
            let tmp = tempfile::tempdir().unwrap();
            let (terminals, id, root) = open_pid_fixture(tmp.path()).await;
            let path = tmp.path().join("descendants.txt");
            let script = format!(
                "$leaf = Start-Process -FilePath (Join-Path $PSHOME 'powershell.exe') -ArgumentList '-NoProfile','-NonInteractive','-Command','Start-Sleep -Seconds 20' -WindowStyle Hidden -PassThru; [IO.File]::WriteAllText('{}', ('{{0}},{{1}}' -f $PID,$leaf.Id)); Start-Sleep -Seconds 20",
                path.to_string_lossy().replace('\'', "''")
            );
            let encoded = BASE64.encode(
                script
                    .encode_utf16()
                    .flat_map(u16::to_le_bytes)
                    .collect::<Vec<_>>(),
            );
            write_line(
                &terminals,
                &id,
                &format!(
                    "Start-Process -FilePath (Join-Path $PSHOME 'powershell.exe') -ArgumentList '-NoProfile','-NonInteractive','-EncodedCommand','{encoded}' -WindowStyle Hidden | Out-Null"
                ),
            );
            let descendants = tokio::time::timeout(EVENT_TIMEOUT, async {
                loop {
                    if let Ok(text) = std::fs::read_to_string(&path)
                        && let Ok(pids) = text
                            .split(',')
                            .map(str::parse::<u32>)
                            .collect::<Result<Vec<_>, _>>()
                        && pids.len() == 2
                    {
                        break pids;
                    }
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
            })
            .await
            .expect("terminal descendant startup");
            for &pid in &descendants {
                assert!(process_exists(pid).await);
            }
            // Keep another session alive to prove cleanup targets only this job.
            let (unrelated, other_id, other_pid) = open_pid_fixture(tmp.path()).await;
            match operation {
                "close" => terminals.close(&id).unwrap(),
                "shutdown" => terminals.shutdown(),
                _ => drop(terminals),
            }
            wait_for_process_exit(root).await;
            for pid in descendants {
                wait_for_process_exit(pid).await;
            }
            assert!(
                process_exists(other_pid).await,
                "cleanup killed an unrelated terminal"
            );
            unrelated.close(&other_id).unwrap();
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn conpty_final_output_is_drained_before_exit() {
        let tmp = tempfile::tempdir().unwrap();
        let (terminals, id, _) = open_pid_fixture(tmp.path()).await;
        let mut rx = terminals.subscribe(&id, None).unwrap();
        write_line(
            &terminals,
            &id,
            "[Console]::Write(('Z' * 131072)); [Console]::WriteLine(('FINAL' + '-TAIL')); exit 9",
        );
        let mut events = Vec::new();
        collect_until(&mut rx, &mut events, |events| {
            events
                .iter()
                .any(|e| matches!(e, TerminalEvent::Exit { .. }))
        })
        .await;
        let output = decoded(&events);
        assert!(
            output.matches('Z').count() >= 131072,
            "buffered terminal output was lost"
        );
        assert!(output.contains("FINAL-TAIL"));
        assert!(matches!(
            events.last(),
            Some(TerminalEvent::Exit { exit_code: 9, .. })
        ));
        assert!(rx.recv().await.is_none());
        terminals.close(&id).unwrap();
    }
}

#[cfg(test)]
mod windows_shell_tests {
    use super::{is_powershell, windows_shell};
    use std::ffi::OsString;
    use std::path::{Path, PathBuf};

    /// A folder by an absolute path on every system (nothing is made).
    fn folder(name: &str) -> PathBuf {
        std::env::temp_dir().join("zeron-shell-for").join(name)
    }

    /// The environment [`windows_shell`] is shown: `PATH` (folders by
    /// [`folder`]), an absolute `%SystemRoot%`, and `COMSPEC` if given.
    fn env(path: &[&str], comspec: Option<&str>) -> impl Fn(&str) -> Option<OsString> {
        let path = std::env::join_paths(path.iter().map(|dir| folder(dir))).unwrap();
        let comspec = comspec.map(OsString::from);
        move |name| match name {
            "PATH" => Some(path.clone()),
            "SystemRoot" => Some(folder("root").into_os_string()),
            "COMSPEC" => comspec.clone(),
            _ => None,
        }
    }

    fn windows_powershell() -> PathBuf {
        folder("root")
            .join("System32")
            .join("WindowsPowerShell")
            .join("v1.0")
            .join("powershell.exe")
    }

    fn system_cmd() -> PathBuf {
        folder("root").join("System32").join("cmd.exe")
    }

    fn lossy(path: &Path) -> String {
        path.to_string_lossy().into_owned()
    }

    #[test]
    fn powershell_7_on_path_comes_first() {
        let pwsh = folder("pwsh7").join("pwsh.exe");
        let shell = windows_shell(env(&["other", "pwsh7"], Some("cmd.exe")), |p| {
            p == pwsh || p == windows_powershell() || p == system_cmd()
        });
        assert_eq!(shell, lossy(&pwsh));
    }

    #[test]
    fn windows_powershell_without_powershell_7() {
        let shell = windows_shell(env(&["other"], Some("cmd.exe")), |p| {
            p == windows_powershell() || p == system_cmd()
        });
        assert_eq!(shell, lossy(&windows_powershell()));
    }

    /// An empty or relative `PATH` entry, or a relative `%SystemRoot%`, is
    /// never looked in: a `pwsh.exe`, `powershell.exe` or `cmd.exe` there
    /// would be found from the node's own folder.
    #[test]
    fn a_shell_is_never_taken_from_a_relative_folder() {
        let path = std::env::join_paths([
            PathBuf::from("."),
            PathBuf::from("bin"),
            PathBuf::new(),
            folder("other"),
        ])
        .unwrap();
        let env = move |name: &str| match name {
            "PATH" => Some(path.clone()),
            "SystemRoot" => Some("Windows".into()),
            "COMSPEC" => Some("cmd.exe".into()),
            _ => None,
        };
        assert_eq!(windows_shell(env, |p| p.is_relative()), "cmd.exe");
    }

    /// With no PowerShell, the `cmd.exe` under an absolute `%SystemRoot%`
    /// where it is there, ahead of any `%COMSPEC%`.
    #[test]
    fn the_systems_cmd_comes_before_comspec() {
        let comspec = lossy(&folder("elsewhere").join("cmd.exe"));
        let system = system_cmd();
        let shell = windows_shell(env(&["other"], Some(&comspec)), |p| p == system);
        assert_eq!(shell, lossy(&system));
    }

    /// Else `%COMSPEC%`, only where it is absolute; a relative (to the
    /// current folder, a drive's, or the current drive's root), empty or
    /// missing one gives plain `cmd.exe`.
    #[test]
    fn comspec_only_where_it_is_absolute() {
        let comspec = folder("elsewhere").join("cmd.exe");
        assert_eq!(
            windows_shell(env(&["other"], Some(&lossy(&comspec))), |_| false),
            lossy(&comspec)
        );
        for relative in [r"tools\cmd.exe", "cmd.exe", "C:cmd.exe", r"\cmd.exe", ""] {
            assert_eq!(
                windows_shell(env(&["other"], Some(relative)), |_| false),
                "cmd.exe",
                "COMSPEC={relative:?}"
            );
        }
        assert_eq!(windows_shell(env(&["other"], None), |_| false), "cmd.exe");
        assert_eq!(windows_shell(env(&[], None), |_| false), "cmd.exe");
        // A relative `%SystemRoot%` is no more looked in for `cmd.exe`
        // than for PowerShell; an absolute `%COMSPEC%` still is taken.
        let env = |name: &str| match name {
            "SystemRoot" => Some("Windows".into()),
            "COMSPEC" => Some(comspec.clone().into_os_string()),
            _ => None,
        };
        assert_eq!(windows_shell(env, |p| p.is_relative()), lossy(&comspec));
    }

    #[test]
    fn powershell_is_told_no_logo() {
        assert!(is_powershell(r"C:\Program Files\PowerShell\7\pwsh.exe"));
        assert!(is_powershell("powershell.exe"));
        assert!(is_powershell("PWSH"));
        assert!(!is_powershell(r"C:\WINDOWS\system32\cmd.exe"));
        assert!(!is_powershell("/bin/zsh"));
    }
}

#[cfg(all(test, unix))]
mod initial_command_tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    /// The most a shell is given to start and run what it is sent: a safety
    /// net for a loaded machine, never a measure. The wait ends on the file.
    const AT_MOST: Duration = Duration::from_secs(60);

    /// A home of the test's own, its startup files there and empty: a login
    /// shell otherwise reads the machine's own (`~/.zshrc`, `~/.bash_profile`,
    /// ...), whose time to run, and whose prompts (zsh's new-user wizard
    /// with no `~/.zshrc`), are the machine's and not what is tested.
    fn home_of_its_own(root: &std::path::Path) -> HashMap<String, String> {
        let home = root.join("home");
        std::fs::create_dir_all(&home).unwrap();
        for file in [
            ".profile",
            ".bash_profile",
            ".bash_login",
            ".bashrc",
            ".zshenv",
            ".zprofile",
            ".zshrc",
            ".zlogin",
        ] {
            std::fs::write(home.join(file), "").unwrap();
        }
        let home = home.to_str().unwrap().to_owned();
        HashMap::from([
            ("HOME".to_owned(), home.clone()),
            ("ZDOTDIR".to_owned(), home),
        ])
    }

    /// What the terminal has printed so far, for a failure to say.
    fn said(terminals: &Terminals, id: &str) -> String {
        let Ok(mut rx) = terminals.subscribe(id, None) else {
            return "(gone)".into();
        };
        let mut text = Vec::new();
        while let Ok(event) = rx.try_recv() {
            if let TerminalEvent::Data { data, .. } = event {
                text.extend(BASE64.decode(data).unwrap_or_default());
            }
        }
        String::from_utf8_lossy(&text).into_owned()
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn status_says_whether_a_program_is_running() {
        let root = tempfile::tempdir().unwrap();
        let terminals = Terminals::new();
        let session = terminals
            .open_with_shell_and_environment(
                root.path().to_str().unwrap(),
                80,
                24,
                Some("/bin/sh"),
                &home_of_its_own(root.path()),
            )
            .unwrap();
        let idle = || async {
            tokio::time::timeout(AT_MOST, async {
                while terminals.status(&session.id).unwrap().busy {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
            })
            .await
            .is_ok()
        };
        assert!(idle().await, "an idle shell isn't busy");
        terminals.write(&session.id, "sleep 30\n").unwrap();
        // Busy alone may be a program of the machine's `/etc/profile`, which
        // a login shell runs first: the wait is for the `sleep` itself.
        let is_the_sleep = |pid: u32| {
            let ps = std::process::Command::new("ps").args(["-o", "args=", "-p", &pid.to_string()]).output().expect("ps runs");
            String::from_utf8_lossy(&ps.stdout).trim() == "sleep 30"
        };
        tokio::time::timeout(AT_MOST, async {
            while !terminals.foreground_process(&session.id).unwrap().is_some_and(is_the_sleep) {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        })
        .await
        .expect("sleep never ran");
        assert!(terminals.status(&session.id).unwrap().busy, "a program in the foreground is");
        terminals.write(&session.id, "\u{3}").unwrap();
        assert!(idle().await, "and isn't once it's interrupted");
        assert!(!terminals.status(&session.id).unwrap().exited);
        terminals.close(&session.id).unwrap();
        assert!(terminals.status(&session.id).is_err());
    }

    /// Fork patch (Pill, standalone terminals): a program that reads no
    /// input, typed into past what its PTY takes, wedges that terminal's
    /// writer thread alone. Its status, size, foreground and replay still
    /// answer at once, another terminal's input and output go on, and a
    /// close kills it at once (which ends the wedged write too).
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_wedged_input_holds_up_nothing_and_a_close_still_kills() {
        const PROMPTLY: Duration = Duration::from_secs(3);
        let root = tempfile::tempdir().unwrap();
        let terminals = Terminals::new();
        // Every shell is killed however the test ends: a failed assertion
        // never leaves one whose wait holds the runtime's end for ever.
        let _shut = ShutOnDrop(terminals.clone());
        let home = home_of_its_own(root.path());
        let cwd = root.path().to_str().unwrap();
        let stuck = terminals.open_with_shell_and_environment(cwd, 80, 24, Some("/bin/sh"), &home).unwrap();
        let busy = |want: bool| {
            let terminals = terminals.clone();
            let id = stuck.id.clone();
            async move {
                tokio::time::timeout(AT_MOST, async {
                    while terminals.status(&id).unwrap().busy != want {
                        tokio::time::sleep(Duration::from_millis(50)).await;
                    }
                })
                .await
                .is_ok()
            }
        };
        assert!(busy(false).await);
        terminals.write(&stuck.id, "sleep 600\n").unwrap();
        assert!(busy(true).await, "sleep never ran");

        // Lines of input nobody reads, far past what a PTY holds.
        let wedging = {
            let terminals = terminals.clone();
            let id = stuck.id.clone();
            std::thread::spawn(move || {
                let lines = vec![b'\n'; 60 * 1024];
                for _ in 0..40 {
                    if terminals.write_bytes(&id, &lines).is_err() {
                        return;
                    }
                }
            })
        };
        tokio::time::sleep(Duration::from_millis(1_500)).await;
        assert!(!wedging.is_finished(), "the PTY took 2.4 MB of input nobody reads: nothing was wedged");

        // Everything else of it answers at once.
        let at_once = |what: &'static str, call: Box<dyn FnOnce() -> bool + Send>| async move {
            let began = std::time::Instant::now();
            let answered = tokio::time::timeout(PROMPTLY, tokio::task::spawn_blocking(call)).await;
            assert!(matches!(answered, Ok(Ok(true))), "{what} did not answer in {:?}", began.elapsed());
        };
        let (t, id) = (terminals.clone(), stuck.id.clone());
        at_once("status", Box::new(move || t.status(&id).is_ok_and(|status| status.busy))).await;
        let (t, id) = (terminals.clone(), stuck.id.clone());
        at_once("resize", Box::new(move || t.resize(&id, 100, 30).is_ok())).await;
        let (t, id) = (terminals.clone(), stuck.id.clone());
        at_once("foreground", Box::new(move || t.foreground_process(&id).is_ok_and(|pid| pid.is_some()))).await;
        let (t, id) = (terminals.clone(), stuck.id.clone());
        at_once("subscribe", Box::new(move || t.subscribe(&id, None).is_ok())).await;
        let t = terminals.clone();
        at_once("activity", Box::new(move || {
            t.inner.publish_activity();
            true
        }))
        .await;

        // Another terminal types and reads as ever.
        let other = terminals.open_with_shell_and_environment(cwd, 80, 24, Some("/bin/sh"), &home).unwrap();
        let mut rx = terminals.subscribe(&other.id, None).unwrap();
        let (t, id) = (terminals.clone(), other.id.clone());
        at_once("another's input", Box::new(move || t.write(&id, "echo other-$((6*7))\n").is_ok())).await;
        let seen = collect_text_until(&mut rx, "other-42").await;
        assert!(seen.contains("other-42"), "{seen}");

        // A close kills the wedged one at once, and nobody waits on its
        // write any longer.
        let (t, id) = (terminals.clone(), stuck.id.clone());
        at_once("close", Box::new(move || t.close(&id).is_ok())).await;
        assert!(terminals.status(&stuck.id).is_err());
        let began = std::time::Instant::now();
        while !wedging.is_finished() && began.elapsed() < Duration::from_secs(10) {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(wedging.is_finished(), "a caller still waits on the wedged write of a closed terminal");
        terminals.close(&other.id).unwrap();
    }

    /// Fork patch (Pill, standalone terminals): a terminal closed while its
    /// program reads no input, and which outlives the close (it ignores the
    /// hangup, and holds the PTY's other side), is let go of whole: its two
    /// threads end and every descriptor of its PTY's master closes, at once,
    /// not once that program or the node ends.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_wedged_terminal_closed_lets_go_of_its_threads_and_its_pty() {
        /// Ends what outlived its terminal, however the test ends (the
        /// shell's wait would hold the runtime's end otherwise).
        struct Ended(Vec<u32>);
        impl Drop for Ended {
            fn drop(&mut self) {
                for pid in &self.0 {
                    // SAFETY: a signal to a process this test started.
                    unsafe { libc::kill(*pid as i32, libc::SIGKILL) };
                }
            }
        }
        /// This process's descriptors of the master of `/dev/pts/{n}`.
        fn masters_of(n: u32) -> usize {
            std::fs::read_dir("/proc/self/fd")
                .unwrap()
                .filter_map(|entry| entry.ok()?.file_name().to_str()?.parse::<i32>().ok())
                .filter(|fd| {
                    let mut of: libc::c_uint = 0;
                    // SAFETY: the call writes one `c_uint`; a descriptor
                    // closed meanwhile, or no PTY's, answers an error.
                    (unsafe { libc::ioctl(*fd, libc::TIOCGPTN as _, &mut of) }) == 0 && of == n
                })
                .count()
        }
        /// The threads that read and write terminal `id` (a thread's name
        /// is cut at 15 bytes).
        fn threads_of(id: &str) -> usize {
            let names = [format!("pty-write-{id}"), format!("pty-read-{id}")].map(|name| name[..15].to_owned());
            std::fs::read_dir("/proc/self/task")
                .unwrap()
                .filter_map(|task| std::fs::read_to_string(task.ok()?.path().join("comm")).ok())
                .filter(|comm| names.iter().any(|name| name == comm.trim_end()))
                .count()
        }
        /// Whether `pid` is the `sleep 600` typed below. A login shell
        /// first runs the programs of the machine's `/etc/profile`, each in
        /// the foreground for a moment; and a program is its shell's copy
        /// until its exec.
        fn is_the_sleep(pid: u32) -> bool {
            std::fs::read(format!("/proc/{pid}/cmdline")).is_ok_and(|line| line == b"sleep\x00600\x00")
        }

        let root = tempfile::tempdir().unwrap();
        let terminals = Terminals::new();
        let _shut = ShutOnDrop(terminals.clone());
        let home = home_of_its_own(root.path());
        let stuck = terminals.open_with_shell_and_environment(root.path().to_str().unwrap(), 80, 24, Some("/bin/sh"), &home).unwrap();
        terminals.write(&stuck.id, "trap '' HUP; sleep 600\n").unwrap();
        let program = tokio::time::timeout(AT_MOST, async {
            loop {
                if let Some(pid) = terminals.foreground_process(&stuck.id).unwrap().filter(|pid| is_the_sleep(*pid)) {
                    return pid;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        })
        .await
        .expect("sleep never ran");
        let shell = terminals.described(&stuck.id).unwrap().shell.unwrap();
        let _ended = Ended(vec![program, shell]);
        let slave = std::fs::read_link(format!("/proc/{shell}/fd/0")).unwrap();
        let n: u32 = slave.to_str().unwrap().strip_prefix("/dev/pts/").unwrap().parse().unwrap();

        let wedged = {
            let (terminals, id) = (terminals.clone(), stuck.id.clone());
            std::thread::spawn(move || while terminals.write_bytes(&id, &[b'\n'; 60 * 1024]).is_ok() {})
        };
        tokio::time::sleep(Duration::from_millis(1_000)).await;
        assert!(!wedged.is_finished(), "nothing was wedged");
        assert_eq!((threads_of(&stuck.id), masters_of(n)), (2, 3), "its threads, and its master's descriptors: its own, the reader's, the writer's");

        terminals.close(&stuck.id).unwrap();
        let began = std::time::Instant::now();
        while (threads_of(&stuck.id), masters_of(n), wedged.is_finished()) != (0, 0, true) {
            assert!(
                began.elapsed() < Duration::from_secs(2),
                "still held: {} threads, {} descriptors, its writer let go: {}",
                threads_of(&stuck.id),
                masters_of(n),
                wedged.is_finished()
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        // What held it outlived the close: nothing above waited on its end.
        // (A killed program nobody has reaped keeps its `/proc` folder, but
        // no command line.)
        assert!(is_the_sleep(program), "the program ended with its terminal: the test shows nothing");
    }

    /// A shell a signal ended says which; one that exits says none.
    #[cfg(unix)]
    #[tokio::test]
    async fn an_exit_names_the_signal_that_ended_the_shell() {
        let root = tempfile::tempdir().unwrap();
        let terminals = Terminals::new();
        let _shut = ShutOnDrop(terminals.clone());
        for (typed, code, by) in [("kill -9 $$\n", 1, Some("SIGKILL")), ("exit 5\n", 5, None)] {
            let shell = terminals.open_with_shell_and_environment(root.path().to_str().unwrap(), 80, 24, Some("/bin/sh"), &home_of_its_own(root.path())).unwrap();
            let mut rx = terminals.subscribe(&shell.id, None).unwrap();
            terminals.write(&shell.id, typed).unwrap();
            let exit = tokio::time::timeout(AT_MOST, async {
                loop {
                    if let Some(TerminalEvent::Exit { exit_code, signal, .. }) = rx.recv().await {
                        return (exit_code, signal);
                    }
                }
            })
            .await
            .expect("its exit");
            assert_eq!((exit.0, exit.1.as_deref()), (code, by), "{typed}");
            assert_eq!(terminals.described(&shell.id).unwrap().shell, None, "an ended shell's process may be another's");
        }
    }

    /// The viewer let go for a new one is the one that typed longest ago.
    #[test]
    fn a_viewer_still_typing_is_never_the_one_forgotten() {
        let mut applied = AppliedInputs::default();
        for n in 0..MAX_INPUT_CLIENTS {
            applied.record(&format!("v{n}"), 1);
        }
        applied.record("v0", 2);
        for n in 0..MAX_INPUT_CLIENTS - 1 {
            applied.record(&format!("new{n}"), 1);
            applied.record("v0", 3 + n as u64);
        }
        assert_eq!(applied.last("v0").map(|(_, seq)| seq), Some(1 + MAX_INPUT_CLIENTS as u64), "the one typing was forgotten");
        assert!(applied.last("v1").is_none());
        assert_eq!(applied.0.len(), MAX_INPUT_CLIENTS);
    }

    /// Fork patch (Pill, standalone terminals): input taken at once is
    /// written once, in its order with input that waited; what can't be
    /// taken now (a viewer's first, a full queue, a terminal gone) is given
    /// back whole and unrecorded, so writing it the slow way writes it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn input_taken_at_once_is_written_once_in_order_and_given_back_when_full() {
        let root = tempfile::tempdir().unwrap();
        let terminals = Terminals::new();
        let _shut = ShutOnDrop(terminals.clone());
        let home = home_of_its_own(root.path());
        let cwd = root.path().to_str().unwrap();
        let said: Arc<Mutex<Vec<(String, u64, String)>>> = Arc::default();
        let failed: InputFailed = {
            let said = said.clone();
            Arc::new(move |client, seq, why| lock(&said).push((client, seq, why)))
        };
        let shell = terminals.open_with_shell_and_environment(cwd, 80, 24, Some("/bin/sh"), &home).unwrap();
        let mut rx = terminals.subscribe(&shell.id, None).unwrap();
        let once = |seq: u64, text: &str| terminals.try_write_sequenced(&shell.id, "a".into(), seq, text.into(), &failed);

        // A viewer's first is the slow way's; from its second it is taken.
        assert_eq!(once(1, "x").unwrap_err(), ("a".to_owned(), b"x".to_vec()));
        assert!(terminals.write_sequenced(&shell.id, "a", 1, b"echo or").unwrap());
        let until_taken = |seq: u64, text: &'static str| {
            let once = &once;
            async move {
                // The shell's own output may hold the terminal's lock now.
                while once(seq, text).is_err() {
                    tokio::time::sleep(Duration::from_millis(2)).await;
                }
            }
        };
        until_taken(2, "der-$((").await;
        assert!(terminals.write_sequenced(&shell.id, "a", 3, b"40+").unwrap());
        until_taken(4, "2))\n").await;
        // Sent again under numbers already written: taken, and not written.
        until_taken(2, "echo again\n").await;
        until_taken(4, "echo again\n").await;
        assert!(!terminals.write_sequenced(&shell.id, "a", 4, b"echo again\n").unwrap());
        let seen = collect_text_until(&mut rx, "order-42").await;
        assert!(!seen.contains("again"), "{seen}");

        // A program that reads nothing: once the queue is full it is given
        // back at once, and never recorded as written.
        let sleeping = || terminals.status(&shell.id).unwrap().busy;
        assert!(terminals.write_sequenced(&shell.id, "a", 5, b"sleep 600\n").unwrap());
        tokio::time::timeout(AT_MOST, async {
            while !sleeping() {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        })
        .await
        .expect("sleep never ran");
        let lines = "\n".repeat(60 * 1024);
        let mut seq = 6;
        let began = std::time::Instant::now();
        let mut given_back = 0;
        while given_back < 50 {
            assert!(began.elapsed() < AT_MOST, "a full queue never gave input back");
            match once(seq, &lines) {
                Ok(()) => (seq, given_back) = (seq + 1, 0),
                Err((client, bytes)) => {
                    assert_eq!((client.as_str(), bytes.len()), ("a", lines.len()));
                    given_back += 1;
                    std::thread::sleep(Duration::from_millis(2));
                }
            }
        }
        assert!(seq as usize <= 6 + INPUT_QUEUE + 64, "{seq} inputs taken by a program that reads none");
        let recorded = {
            let session = terminals.session(&shell.id).unwrap();
            let live = lock(&session);
            live.applied_inputs.last("a").map(|(_, seq)| seq)
        };
        assert_eq!(recorded, Some(seq - 1), "input given back was recorded as written");
        terminals.close(&shell.id).unwrap();
        assert!(once(seq, "x").is_err(), "a closed terminal takes nothing");
        assert!(lock(&said).iter().all(|(client, _, _)| client == "a"));
    }

    /// Fork patch (Pill, standalone terminals): no `Data` event is larger
    /// than [`MAX_EVENT_BYTES`], however much is read at once, and the
    /// pieces of a burst are numbered one after another.
    #[tokio::test]
    async fn a_burst_is_split_into_events_of_at_most_64_kib() {
        let root = tempfile::tempdir().unwrap();
        let terminals = Terminals::new();
        let _shut = ShutOnDrop(terminals.clone());
        let session = terminals
            .open_with_shell_and_environment(root.path().to_str().unwrap(), 80, 24, Some("/bin/sh"), &home_of_its_own(root.path()))
            .unwrap();
        let mut rx = terminals.subscribe(&session.id, None).unwrap();
        terminals
            .write(&session.id, "head -c 600000 /dev/zero | tr '\\000' x; echo; echo BURST-$((5*5))\n")
            .unwrap();
        let mut sizes = Vec::new();
        let mut seqs = Vec::new();
        let mut text = Vec::new();
        tokio::time::timeout(AT_MOST, async {
            while let Some(event) = rx.recv().await {
                if let TerminalEvent::Data { seq, data } = event {
                    let bytes = BASE64.decode(data).unwrap();
                    sizes.push(bytes.len());
                    seqs.push(seq);
                    text.extend(bytes);
                    if String::from_utf8_lossy(&text).contains("BURST-25") {
                        break;
                    }
                }
            }
        })
        .await
        .expect("the burst's end");
        assert!(sizes.iter().all(|size| *size <= MAX_EVENT_BYTES), "{sizes:?}");
        assert!(seqs.windows(2).all(|pair| pair[1] == pair[0] + 1), "{seqs:?}");
        assert!(text.iter().filter(|byte| **byte == b'x').count() >= 600_000);
        terminals.close(&session.id).unwrap();
    }

    /// Kills every shell of `0` when dropped (a test's end, passed or not).
    struct ShutOnDrop(Terminals);

    impl Drop for ShutOnDrop {
        fn drop(&mut self) {
            self.0.shutdown();
        }
    }

    /// What a terminal prints, until `needle` (or [`AT_MOST`]).
    async fn collect_text_until(rx: &mut mpsc::UnboundedReceiver<TerminalEvent>, needle: &str) -> String {
        let mut text = Vec::new();
        let _ = tokio::time::timeout(AT_MOST, async {
            while let Some(event) = rx.recv().await {
                if let TerminalEvent::Data { data, .. } = event {
                    text.extend(BASE64.decode(data).unwrap_or_default());
                    if String::from_utf8_lossy(&text).contains(needle) {
                        return;
                    }
                }
            }
        })
        .await;
        String::from_utf8_lossy(&text).into_owned()
    }

    #[tokio::test]
    async fn long_command_survives_delayed_shell_startup_and_script_is_cleaned_up() {
        let root = tempfile::tempdir().unwrap();
        let terminals = Terminals::new();
        for shell in ["/bin/sh", "/bin/bash", "/bin/zsh"] {
            if !std::path::Path::new(shell).exists() {
                continue;
            }
            // Deliberately leave the PTY in canonical mode while the bootstrap
            // is written, instead of relying on a scheduler-dependent race.
            let wrapper = root.path().join("slow-shell");
            std::fs::write(
                &wrapper,
                format!("#!/bin/sh\nsleep 0.2\nexec {shell} \"$@\"\n"),
            )
            .unwrap();
            std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o700)).unwrap();
            let output = root.path().join("result");
            let payload = "a".repeat(6000);
            let command = format!("printf '%s' '{payload}' > result");
            let session = terminals
                .open_session(
                    root.path().to_str().unwrap(),
                    80,
                    24,
                    wrapper.to_str(),
                    &home_of_its_own(root.path()),
                    Some(&command),
                )
                .unwrap();
            let script = lock(&terminals.session(&session.id).unwrap())
                .initial_script
                .as_ref()
                .unwrap()
                .path()
                .to_path_buf();
            assert_eq!(std::fs::read_to_string(&script).unwrap(), command);
            assert_eq!(
                std::fs::metadata(&script).unwrap().permissions().mode() & 0o077,
                0
            );
            tokio::time::timeout(AT_MOST, async {
                loop {
                    if std::fs::read(&output).ok().as_deref() == Some(payload.as_bytes()) {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
            })
            .await
            .unwrap_or_else(|_| {
                panic!(
                    "long command did not execute in {shell}; the terminal said: {:?}",
                    said(&terminals, &session.id)
                )
            });
            terminals.close(&session.id).unwrap();
            assert!(
                !script.exists(),
                "closing the terminal must remove the script"
            );
            std::fs::remove_file(output).unwrap();
        }
        assert!(!terminals.any_open());
    }

    #[tokio::test]
    async fn initial_script_is_removed_on_shell_exit_and_spawn_failure() {
        let root = tempfile::tempdir().unwrap();
        let terminals = Terminals::new();
        let session = terminals
            .open_session(
                root.path().to_str().unwrap(),
                80,
                24,
                Some("/bin/sh"),
                &home_of_its_own(root.path()),
                Some("sleep 0.1; exit 7"),
            )
            .unwrap();
        let script = lock(&terminals.session(&session.id).unwrap())
            .initial_script
            .as_ref()
            .unwrap()
            .path()
            .to_path_buf();
        let mut rx = terminals.subscribe(&session.id, None).unwrap();
        tokio::time::timeout(AT_MOST, async {
            while let Some(event) = rx.recv().await {
                if matches!(event, TerminalEvent::Exit { .. }) {
                    break;
                }
            }
        })
        .await
        .unwrap();
        assert!(!script.exists());
        terminals.close(&session.id).unwrap();
        assert!(
            terminals
                .open_session(
                    root.path().to_str().unwrap(),
                    80,
                    24,
                    Some("/nonexistent/zeron-test-shell"),
                    &HashMap::new(),
                    Some("echo test"),
                )
                .is_err()
        );
        assert!(!terminals.any_open());
    }

    const ZSH: &str = "/bin/zsh";

    /// Runs `command` in a fresh `zsh -l` with `environment`, as an action
    /// does, and returns what it wrote to `result` in `cwd`, with the
    /// stand-in `ZDOTDIR` the terminal started zsh with (if any) and
    /// whether it's gone once the terminal closes.
    async fn zsh_action(
        cwd: &std::path::Path,
        environment: &HashMap<String, String>,
        command: &str,
    ) -> (String, Option<std::path::PathBuf>) {
        let terminals = Terminals::new();
        let output = cwd.join("result");
        let _ = std::fs::remove_file(&output);
        let session = terminals
            .open_session(
                cwd.to_str().unwrap(),
                80,
                24,
                Some(ZSH),
                environment,
                Some(&format!("{command} > result.tmp && mv result.tmp result")),
            )
            .unwrap();
        let stand_in = lock(&terminals.session(&session.id).unwrap())
            .zsh_startup
            .as_ref()
            .map(|dir| dir.path().to_path_buf());
        let wrote = tokio::time::timeout(AT_MOST, async {
            loop {
                if let Ok(wrote) = std::fs::read_to_string(&output) {
                    break wrote;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .unwrap_or_else(|_| {
            panic!(
                "the action did not run in zsh; the terminal said: {:?}",
                said(&terminals, &session.id)
            )
        });
        terminals.close(&session.id).unwrap();
        if let Some(dir) = &stand_in {
            assert!(!dir.exists(), "closing the terminal removes {dir:?}");
        }
        assert!(!terminals.any_open());
        (wrote, stand_in)
    }

    /// A home with startup files that each say they were read.
    fn dotfiles(dir: &std::path::Path) {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join(".zshenv"), "export ZT_ENV=env\n").unwrap();
        std::fs::write(dir.join(".zprofile"), "export ZT_PROFILE=profile\n").unwrap();
        std::fs::write(dir.join(".zshrc"), "ZT_RC=rc\n").unwrap();
        std::fs::write(dir.join(".zlogin"), "ZT_LOGIN=login\n").unwrap();
    }

    const SAYS_WHAT_LOADED: &str = r#"printf '%s:%s:%s:%s:%s' "$ZT_ENV" "$ZT_PROFILE" "$ZT_RC" "$ZT_LOGIN" "${ZDOTDIR-unset}""#;

    /// On Linux a zsh with no startup files runs `zsh-newuser-install`,
    /// whose menu took the action's bootstrap as its answer: the action
    /// never ran. It runs every time, with `ZDOTDIR` back as it was and no
    /// file written to the home.
    #[tokio::test]
    async fn zsh_without_startup_files_runs_the_action_every_time() {
        if !std::path::Path::new(ZSH).exists() {
            eprintln!("no {ZSH} here: skipped");
            return;
        }
        let inherited = std::env::var("ZDOTDIR").ok();
        for run in 0..20 {
            let root = tempfile::tempdir().unwrap();
            let home = root.path().join("home");
            std::fs::create_dir_all(&home).unwrap();
            let mut environment =
                HashMap::from([("HOME".to_owned(), home.to_str().unwrap().to_owned())]);
            // Every other run says `ZDOTDIR` too, as the home.
            if run % 2 == 1 {
                environment.insert("ZDOTDIR".into(), home.to_str().unwrap().to_owned());
            }
            let zdotdir = environment
                .get("ZDOTDIR")
                .cloned()
                .or_else(|| inherited.clone())
                .unwrap_or_else(|| "unset".into());
            let (said, stand_in) = zsh_action(root.path(), &environment, SAYS_WHAT_LOADED).await;
            assert_eq!(said, format!("::::{zdotdir}"), "run {run}");
            if inherited.is_none() || run % 2 == 1 {
                assert!(stand_in.is_some(), "run {run}: zsh starts from a stand-in");
            }
            for file in ZSH_STARTUP_FILES {
                assert!(!home.join(file).exists(), "run {run}: {file} was written");
            }
        }
    }

    /// The user's own startup files load as ever: from `HOME`, or from
    /// `ZDOTDIR` when it's said, with no stand-in.
    #[tokio::test]
    async fn zsh_startup_files_still_load() {
        if !std::path::Path::new(ZSH).exists() {
            eprintln!("no {ZSH} here: skipped");
            return;
        }
        let root = tempfile::tempdir().unwrap();
        let home = root.path().join("home");
        dotfiles(&home);
        let home_s = home.to_str().unwrap().to_owned();
        let environment = HashMap::from([
            ("HOME".to_owned(), home_s.clone()),
            ("ZDOTDIR".to_owned(), home_s.clone()),
        ]);
        let (said, stand_in) = zsh_action(root.path(), &environment, SAYS_WHAT_LOADED).await;
        assert_eq!(said, format!("env:profile:rc:login:{home_s}"));
        assert_eq!(stand_in, None);

        if std::env::var_os("ZDOTDIR").is_none() {
            let environment = HashMap::from([("HOME".to_owned(), home_s.clone())]);
            let (said, stand_in) = zsh_action(root.path(), &environment, SAYS_WHAT_LOADED).await;
            assert_eq!(said, "env:profile:rc:login:unset");
            assert_eq!(stand_in, None);
        }

        // An empty home, its startup files in `ZDOTDIR`.
        let bare = root.path().join("bare");
        std::fs::create_dir_all(&bare).unwrap();
        let zdot = root.path().join("zdot");
        dotfiles(&zdot);
        let environment = HashMap::from([
            ("HOME".to_owned(), bare.to_str().unwrap().to_owned()),
            ("ZDOTDIR".to_owned(), zdot.to_str().unwrap().to_owned()),
        ]);
        let (said, stand_in) = zsh_action(root.path(), &environment, SAYS_WHAT_LOADED).await;
        assert_eq!(said, format!("env:profile:rc:login:{}", zdot.display()));
        assert_eq!(stand_in, None);

        // `ZDOTDIR` empty of them, the home not: zsh reads `ZDOTDIR` only,
        // so the stand-in is used, and `ZDOTDIR` (quotes and all) is put
        // back before anything else is read.
        let odd = root.path().join("z dot's $HOME");
        std::fs::create_dir_all(&odd).unwrap();
        let environment = HashMap::from([
            ("HOME".to_owned(), home_s.clone()),
            ("ZDOTDIR".to_owned(), odd.to_str().unwrap().to_owned()),
        ]);
        let (said, stand_in) = zsh_action(root.path(), &environment, SAYS_WHAT_LOADED).await;
        assert_eq!(said, format!("::::{}", odd.display()));
        assert!(stand_in.is_some());
    }

    /// The stand-in hands over to the user's own files: run as zsh runs
    /// it, with `ZDOTDIR` unknown to the engine, the user's `.zshenv` is
    /// read from it and every later file from the home.
    #[test]
    fn zsh_stand_in_hands_over_to_the_users_files() {
        if !std::path::Path::new(ZSH).exists() {
            eprintln!("no {ZSH} here: skipped");
            return;
        }
        let root = tempfile::tempdir().unwrap();
        let home = root.path().join("home");
        dotfiles(&home);
        // What `zsh -l -c` (not interactive: no `.zshrc`) loads, started
        // from `stand_in` with `home` as its home.
        let loads = |stand_in: &tempfile::TempDir| {
            let said = std::process::Command::new(ZSH)
                .args(["-l", "-c", SAYS_WHAT_LOADED])
                .env("HOME", &home)
                .env("ZDOTDIR", stand_in.path())
                .output()
                .unwrap()
                .stdout;
            String::from_utf8(said).unwrap()
        };
        let stand_in = zsh_quiet_start(root.path(), None, None).expect("unknown home: a stand-in");
        assert_eq!(loads(&stand_in), "env:profile::login:unset");
        let back = root.path().join("its own");
        dotfiles(&back);
        assert!(
            zsh_quiet_start(root.path(), Some(back.as_os_str()), None).is_none(),
            "files in ZDOTDIR: no stand-in"
        );
        let empty = root.path().join("empty");
        std::fs::create_dir_all(&empty).unwrap();
        let stand_in =
            zsh_quiet_start(root.path(), Some(empty.as_os_str()), Some(home.as_os_str())).unwrap();
        assert_eq!(loads(&stand_in), format!("::::{}", empty.display()));
        let dir = stand_in.path().to_path_buf();
        drop(stand_in);
        assert!(!dir.exists(), "the stand-in goes when dropped");
    }

    #[test]
    fn zsh_wizard_is_expected_only_without_startup_files() {
        use std::ffi::OsStr;
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().as_os_str();
        let elsewhere = tempfile::tempdir().unwrap();
        let cwd = elsewhere.path();
        assert!(zsh_wizard_may_run(cwd, None, Some(dir)));
        assert!(zsh_wizard_may_run(cwd, Some(dir), None));
        for file in ZSH_STARTUP_FILES {
            std::fs::write(root.path().join(file), "").unwrap();
            assert!(!zsh_wizard_may_run(cwd, None, Some(dir)), "{file} in HOME");
            assert!(
                !zsh_wizard_may_run(cwd, Some(dir), None),
                "{file} in ZDOTDIR"
            );
            // `ZDOTDIR`, when said, is where zsh looks, not `HOME`.
            let other = tempfile::tempdir().unwrap();
            assert!(zsh_wizard_may_run(
                cwd,
                Some(other.path().as_os_str()),
                Some(dir)
            ));
            assert!(!zsh_wizard_may_run(
                cwd,
                Some(dir),
                Some(other.path().as_os_str())
            ));
            std::fs::remove_file(root.path().join(file)).unwrap();
        }
        // A link to nothing is no file, as zsh sees it.
        std::os::unix::fs::symlink(root.path().join("nowhere"), root.path().join(".zshrc"))
            .unwrap();
        assert!(zsh_wizard_may_run(cwd, None, Some(dir)));
        // No home it can know: zsh finds its own, and may run it.
        assert!(zsh_wizard_may_run(cwd, None, None));
        assert!(zsh_wizard_may_run(cwd, None, Some(OsStr::new(""))));

        // An empty `ZDOTDIR` is `/` to zsh, never the shell's folder.
        let at_root = !ZSH_STARTUP_FILES
            .iter()
            .any(|file| std::path::Path::new("/").join(file).exists());
        for file in ZSH_STARTUP_FILES {
            std::fs::write(cwd.join(file), "").unwrap();
        }
        assert_eq!(zsh_wizard_may_run(cwd, Some(OsStr::new("")), None), at_root);
        assert_eq!(
            zsh_wizard_may_run(cwd, Some(OsStr::new("")), Some(dir)),
            at_root
        );
        // A relative `ZDOTDIR` or `HOME` is read from the shell's folder.
        let shell_cwd = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(shell_cwd.path().join("rel")).unwrap();
        assert!(zsh_wizard_may_run(
            shell_cwd.path(),
            Some(OsStr::new("rel")),
            None
        ));
        assert!(zsh_wizard_may_run(
            shell_cwd.path(),
            None,
            Some(OsStr::new("rel"))
        ));
        std::fs::write(shell_cwd.path().join("rel/.zprofile"), "").unwrap();
        assert!(!zsh_wizard_may_run(
            shell_cwd.path(),
            Some(OsStr::new("rel")),
            None
        ));
        assert!(!zsh_wizard_may_run(
            shell_cwd.path(),
            None,
            Some(OsStr::new("rel"))
        ));
        assert!(!zsh_wizard_may_run(
            shell_cwd.path(),
            Some(OsStr::new("./rel")),
            None
        ));
        // ...and not from elsewhere: the same name under another folder.
        assert!(zsh_wizard_may_run(cwd, Some(OsStr::new("rel")), None));

        assert_eq!(shell_quoted(b"plain"), b"'plain'");
        assert_eq!(shell_quoted(b"it's $x"), b"'it'\\''s $x'");
        let unset = String::from_utf8(zsh_quiet_zshenv(None)).unwrap();
        assert!(unset.contains("\nunset ZDOTDIR\n"), "{unset}");
        let set = String::from_utf8(zsh_quiet_zshenv(Some(OsStr::new("/a b/c'd")))).unwrap();
        assert!(set.contains("\nZDOTDIR='/a b/c'\\''d'\n"), "{set}");
        assert!(
            set.contains(r#"builtin source "${ZDOTDIR-$HOME}/.zshenv""#),
            "{set}"
        );
        // An empty one goes back empty, and `-`, not `:-`, keeps it `/`.
        let empty = String::from_utf8(zsh_quiet_zshenv(Some(OsStr::new("")))).unwrap();
        assert!(empty.contains("\nZDOTDIR=''\n"), "{empty}");
        assert!(
            empty.contains(r#"[[ -r "${ZDOTDIR-$HOME}/.zshenv" ]]"#),
            "{empty}"
        );
    }

    /// Only an action's zsh gets a stand-in: other shells, and a zsh
    /// opened to type in, start as they always have.
    #[tokio::test]
    async fn only_an_actions_zsh_gets_a_stand_in() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path().join("home");
        std::fs::create_dir_all(&home).unwrap();
        let environment = HashMap::from([("HOME".to_owned(), home.to_str().unwrap().to_owned())]);
        let terminals = Terminals::new();
        let mut opened = vec![(
            terminals
                .open_session(
                    root.path().to_str().unwrap(),
                    80,
                    24,
                    Some("/bin/sh"),
                    &environment,
                    Some("true"),
                )
                .unwrap(),
            "sh with an action",
        )];
        if std::path::Path::new(ZSH).exists() {
            opened.push((
                terminals
                    .open_session(
                        root.path().to_str().unwrap(),
                        80,
                        24,
                        Some(ZSH),
                        &environment,
                        None,
                    )
                    .unwrap(),
                "zsh to type in",
            ));
        }
        for (session, what) in opened {
            assert!(
                lock(&terminals.session(&session.id).unwrap())
                    .zsh_startup
                    .is_none(),
                "{what}"
            );
            terminals.close(&session.id).unwrap();
        }
    }
}
