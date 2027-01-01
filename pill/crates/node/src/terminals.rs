//! Standalone terminals: real login shells on PTYs this machine (or this
//! cloud sandbox) holds for the member, opened, typed in and watched from
//! any client through the hub ([`pill_proto::terminal`]).
//!
//! - The PTYs are the engine's, reached only through its seam
//!   ([`crate::engine::Engine::open_terminal`] and the rest). The engine
//!   answers a terminal's own queries (device attributes, cursor position)
//!   once, beside the PTY: no viewer ever does.
//! - What the hub is told of each (its shell's folder now, its title, its
//!   shell, size, foreground program, exit) is kept here beside the engine's
//!   id, and let go once the engine has let go of the terminal.
//! - One task per terminal reads its output for as long as it lives. While
//!   the hub has a viewer of it (`Subscribe`, until `Unsubscribe` or the
//!   line to the hub drops) that output goes to the hub on the line's
//!   terminal lane ([`crate::link::Link::terminal`]); otherwise it stays in
//!   the engine's replay window. A shell never ends because nobody watches.
//! - Input is written in the order it came, one terminal at a time, off the
//!   async workers: a program that reads none never holds up the line.
//!   Input that is not written (remote commands off, a terminal gone, its
//!   program reading none of what waits, a failed write) is said to its
//!   viewers ([`TerminalEventKind::InputRefused`]); input sent again under a
//!   number already written is passed over in silence.
//! - No order ever waits on a PTY on the line's reader: each that asks the
//!   engine anything is answered from the blocking pool, and given
//!   [`TERMINAL_ORDER_WAIT_MS`] at most ([`TERMINAL_DID_NOT_ANSWER`]). A
//!   list never waits on one terminal; a resize and a close never wait on
//!   a terminal's input. Input does wait for a resize asked before it: what
//!   it starts reads the new size.
//! - A subscribe's replay goes on the terminal lane as bounded pieces
//!   ([`NodeTerminalFrame::Replay`]), then its answer: never one frame of
//!   it all, never on the line's lane for anything else. What of it still
//!   waits as the hub lets go of the terminal is never sent.
//! - A node that is stopping takes no order, and says so at once.
//! - On a paired machine a terminal is opened, typed in or resized only
//!   while the member has remote commands on; a cloud sandbox is the
//!   member's own and always may. Listing, looking at, watching and closing
//!   one always may: they run nothing on the machine, and a member who
//!   turns remote commands off can still see and end what runs.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use pill_proto::terminal::{
    clamp_cols, clamp_rows, decode_input, ClipboardText, HubTerminalFrame, NodeTerminalFrame, TerminalEventKind, TerminalReply, TerminalSessionInfo, TERMINAL_CLIPBOARD_UNAVAILABLE, TERMINAL_DID_NOT_ANSWER, TERMINAL_INPUT_FULL, TERMINAL_INPUT_SEQ_ZERO, TERMINAL_MACHINE_OFFLINE, TERMINAL_NOT_FOUND,
    TERMINAL_ORDER_WAIT_MS, TERMINAL_REMOTE_OFF,
};
use tokio::sync::mpsc;

use crate::engine::PtyEvent;
use crate::node::{now_ms, Node};

/// How often it is looked at how a watched terminal stands ([`look`]).
const STATUS_EVERY: Duration = Duration::from_secs(1);

/// The most inputs of one terminal that wait to be written: past it, more
/// input is let go (a program that reads none, typed into for long).
const INPUT_WAITING_MOST: usize = 1024;

/// The most characters of a terminal's title the hub is told.
const TITLE_MOST: usize = 256;

/// Where a terminal starts in a cloud sandbox when none is named.
pub const SANDBOX_HOME: &str = "/workspace";

/// How long one order may wait on the engine ([`TERMINAL_ORDER_WAIT_MS`]).
const ORDER_WAIT: Duration = Duration::from_millis(TERMINAL_ORDER_WAIT_MS);

/// How long a list waits on any one terminal before listing it as it last
/// stood: well inside the hub's own wait for a machine's list
/// ([`pill_proto::terminal::TERMINAL_LIST_WAIT_MS`], 3 s), so one slow
/// terminal never makes the whole machine's list time out.
pub const LIST_LOOK_WAIT: Duration = Duration::from_millis(1_500);

fn locked<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The node's standalone terminals.
#[derive(Default)]
pub struct Terminals {
    sessions: Mutex<HashMap<String, Arc<Session>>>,
}

struct Session {
    id: String,
    /// The folder it opened in, as it was asked for and as the system names
    /// it (links followed): a shell still there is said to be in the first.
    opened_in: (String, Option<String>),
    meta: Mutex<Meta>,
    /// How it stood when the hub was last told in a `Status` event: the
    /// watched tick says it again only when that changes, whatever a list
    /// or a look ([`refresh`]) has written to `meta` meanwhile. None until a
    /// first one, and again from each subscribe's answer
    /// ([`Self::say_again`]): the next tick then says it whatever it is.
    last_sent: Mutex<Option<Said>>,
    /// The hub has a viewer of it: its live events go to the hub.
    forwarding: AtomicBool,
    /// How often the hub has let go of it: a replay asked for before the
    /// last time is no one's.
    let_go: AtomicU64,
    /// Its input, in order, to the task that writes it.
    input: mpsc::Sender<Input>,
    /// The size last asked for and not yet applied, and whether a task is
    /// applying sizes now: only the newest is applied, off the line, and
    /// never behind its input.
    size_wanted: Mutex<Option<(u16, u16)>>,
    resizing: AtomicBool,
    /// A size asked for is not applied yet: written with
    /// [`Self::size_wanted`] held, so input that finds it false has none to
    /// wait for, and takes no lock to know it.
    size_pending: AtomicBool,
    /// Held from taking [`Self::size_wanted`] until it is applied
    /// ([`apply_size`]).
    applying_size: Mutex<()>,
    /// The task that reads its output.
    reader: Mutex<Option<tokio::task::AbortHandle>>,
}

/// What a `Status` event says of a terminal.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Said {
    busy: bool,
    exited: bool,
    program: Option<String>,
    cwd: Option<String>,
    title: Option<String>,
}

struct Input {
    viewer: String,
    seq: u64,
    bytes: Vec<u8>,
}

/// What the hub is told of a terminal.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Meta {
    cwd: String,
    title: Option<String>,
    shell: String,
    cols: u16,
    rows: u16,
    created_at: i64,
    host_replies: bool,
    clipboard_read: bool,
    busy: bool,
    program: Option<String>,
    exited: bool,
    exit_code: Option<i32>,
}

impl Session {
    fn info(&self, node: &pill_proto::NodeId) -> TerminalSessionInfo {
        let meta = locked(&self.meta);
        TerminalSessionInfo {
            id: self.id.clone(),
            node: node.clone(),
            cwd: meta.cwd.clone(),
            shell: meta.shell.clone(),
            cols: meta.cols,
            rows: meta.rows,
            title: meta.title.clone(),
            program: meta.program.clone(),
            busy: meta.busy,
            exited: meta.exited,
            exit_code: meta.exit_code,
            created_at: meta.created_at,
            host_replies: meta.host_replies,
            clipboard_read: meta.clipboard_read,
        }
    }

    /// A subscribe was answered with how it stood then, which may differ
    /// from the last `Status` event and be over before the next tick: that
    /// tick says how it stands, even if that is what the last event said.
    /// Called once the answer is on the terminal's lane, so a status said
    /// ahead of the answer is said again behind it.
    fn say_again(&self) {
        *locked(&self.last_sent) = None;
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Some(reader) = locked(&self.reader).take() {
            reader.abort();
        }
    }
}

impl Terminals {
    fn get(&self, id: &str) -> Option<Arc<Session>> {
        locked(&self.sessions).get(id).cloned()
    }

    fn remove(&self, id: &str) -> Option<Arc<Session>> {
        locked(&self.sessions).remove(id)
    }

    /// The hub's line was welcomed anew: the hub had no viewer on this one,
    /// so no output goes until one subscribes again.
    pub fn welcomed(&self) {
        for session in locked(&self.sessions).values() {
            session.forwarding.store(false, Ordering::Release);
        }
    }

    /// How many the node holds: for tests.
    pub fn len(&self) -> usize {
        locked(&self.sessions).len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Whether a terminal may be opened or typed in here: always in a cloud
/// sandbox, on a paired machine only while its member has remote commands
/// on (as the hub last said).
fn may_command(node: &Node) -> bool {
    node.shared.in_sandbox() || node.shared.settings.read().unwrap_or_else(std::sync::PoisonError::into_inner).remote_commands
}

/// The machine's home folder: `HOME`, else `USERPROFILE` (Windows), else
/// the system's own word for the user's home (a service with neither set).
fn home() -> Option<PathBuf> {
    let set = |name: &str| std::env::var_os(name).filter(|home| !home.is_empty()).map(PathBuf::from);
    #[allow(deprecated)] // undeprecated since Rust 1.87; allowed for older toolchains
    let system = || std::env::home_dir().filter(|home| !home.as_os_str().is_empty());
    set("HOME").or_else(|| set("USERPROFILE")).or_else(system)
}

/// The folder a terminal opens in: `asked` (absolute, `~` or under `~/`),
/// or with none the home folder, `/workspace` first in a cloud sandbox,
/// else the folder the node runs in. Refused when it is not a folder here.
pub fn terminal_folder(asked: Option<&str>, sandbox: bool, home: Option<&Path>) -> Result<PathBuf, String> {
    let no_home = || "This machine has no home folder to open a terminal in".to_owned();
    let path = match asked.map(str::trim).filter(|asked| !asked.is_empty()) {
        None => {
            let workspace = Path::new(SANDBOX_HOME);
            if sandbox && workspace.is_dir() {
                workspace.to_path_buf()
            } else if let Some(home) = home.filter(|home| home.is_dir()) {
                home.to_path_buf()
            } else {
                std::env::current_dir().map_err(|_| no_home())?
            }
        }
        Some(folder) if folder.contains('\0') => return Err("A terminal's folder can't hold a NUL character".into()),
        Some("~") => home.ok_or_else(no_home)?.to_path_buf(),
        Some(folder) => match folder.strip_prefix("~/") {
            Some(under) => home.ok_or_else(no_home)?.join(under),
            None if Path::new(folder).is_absolute() => PathBuf::from(folder),
            None => return Err(format!("A terminal's folder is absolute or under ~, not `{folder}`")),
        },
    };
    if !path.is_dir() {
        return Err(format!("Folder not found on this machine: {}", path.display()));
    }
    Ok(path)
}

/// A shell the member named: an absolute path to a file here.
fn named_shell(shell: Option<&str>) -> Result<Option<String>, String> {
    let Some(shell) = shell.map(str::trim).filter(|shell| !shell.is_empty()) else {
        return Ok(None);
    };
    if shell.contains('\0') || !Path::new(shell).is_absolute() {
        return Err(format!("A terminal's shell is named by its absolute path, not `{shell}`"));
    }
    if !Path::new(shell).is_file() {
        return Err(format!("No shell at {shell} on this machine"));
    }
    Ok(Some(shell.to_owned()))
}

/// The name of a running process, as the system says it.
fn process_name(pid: u32) -> Option<String> {
    #[cfg(target_os = "linux")]
    {
        let name = std::fs::read_to_string(format!("/proc/{pid}/comm")).ok()?;
        let name = name.trim();
        (!name.is_empty()).then(|| name.to_owned())
    }
    #[cfg(not(target_os = "linux"))]
    {
        use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};
        fn lossy<T: AsRef<std::ffi::OsStr> + ?Sized>(name: &T) -> String {
            name.as_ref().to_string_lossy().into_owned()
        }
        let pids = [sysinfo::Pid::from_u32(pid)];
        let mut system = System::new();
        system.refresh_processes_specifics(ProcessesToUpdate::Some(&pids), ProcessRefreshKind::new());
        let name = lossy(system.process(pids[0])?.name());
        (!name.is_empty()).then_some(name)
    }
}

/// The folder a running process is in, as the system says it. None where it
/// won't (another user's process, a folder since deleted, Windows).
fn process_folder(pid: u32) -> Option<String> {
    #[cfg(target_os = "linux")]
    let folder = std::fs::read_link(format!("/proc/{pid}/cwd")).ok().filter(|at| !at.as_os_str().to_string_lossy().ends_with(" (deleted)") || at.is_dir());
    #[cfg(target_os = "macos")]
    let folder = {
        use std::os::unix::ffi::OsStrExt;
        // SAFETY: plain data, which the call fills in, at most `size` of it.
        let mut info: libc::proc_vnodepathinfo = unsafe { std::mem::zeroed() };
        let size = std::mem::size_of::<libc::proc_vnodepathinfo>() as libc::c_int;
        // SAFETY: `info` is `size` bytes and outlives the call.
        let read = unsafe { libc::proc_pidinfo(pid as libc::c_int, libc::PROC_PIDVNODEPATHINFO, 0, (&mut info as *mut libc::proc_vnodepathinfo).cast(), size) };
        let path = &info.pvi_cdir.vip_path;
        // SAFETY: the array's own bytes, for as long as it is borrowed.
        let path: &[u8] = unsafe { std::slice::from_raw_parts(path.as_ptr().cast(), std::mem::size_of_val(path)) };
        let path = path.split(|byte| *byte == 0).next().unwrap_or_default();
        (read == size && !path.is_empty()).then(|| PathBuf::from(std::ffi::OsStr::from_bytes(path)))
    };
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    let folder: Option<PathBuf> = {
        let _ = pid;
        None
    };
    folder?.into_os_string().into_string().ok()
}

/// What a title is told without: controls, line separators, the marks that
/// turn a line's direction round, and what takes no width (the set
/// `client/app/src/deliverables/archive/paths.ts` drops from a name).
fn unseen(c: char) -> bool {
    c.is_control() || matches!(c, '\u{61c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
}

/// A title as it is told: a line of text of at most [`TITLE_MOST`]
/// characters, or none.
fn title_told(said: &str) -> Option<String> {
    let title: String = said.chars().filter(|c| !unseen(*c)).take(TITLE_MOST).collect();
    let title = title.trim();
    (!title.is_empty()).then(|| title.to_owned())
}

/// Takes one of the hub's terminal orders as it arrives, on the line's
/// reader: never waits on a PTY there. Each that asks the engine anything
/// is answered from the blocking pool within [`ORDER_WAIT`]; input and an
/// unsubscribe are taken at once, in the order they came. A node that is
/// stopping takes none ([`turned_away`]).
pub fn take(node: &Arc<Node>, order: HubTerminalFrame) {
    if node.closing.load(Ordering::Acquire) {
        return turned_away(node, order);
    }
    match order {
        HubTerminalFrame::Open { req, cwd, cols, rows, shell } => {
            let node = node.clone();
            tokio::spawn(async move {
                let opening = node.clone();
                let opened = off_the_line(move || open(&opening, cwd.as_deref(), cols, rows, shell.as_deref())).await;
                reply(&node, req, "", opened.map(|session| TerminalReply::Session { session }));
            });
        }
        HubTerminalFrame::List { req } => {
            let node = node.clone();
            tokio::spawn(async move {
                let sessions = list(&node).await;
                reply(&node, req, "", Ok(TerminalReply::Sessions { sessions }));
            });
        }
        HubTerminalFrame::Subscribe { req, terminal_id, after_seq } => {
            let Some(session) = node.terminals.get(&terminal_id) else {
                reply(node, req, &terminal_id, Err(TERMINAL_NOT_FOUND.to_owned()));
                return;
            };
            // Live from here on, in the order the hub said it (an
            // unsubscribe right after turns it off again), before the window
            // is read: what comes between is in both, and the hub sends each
            // viewer each `seq` once.
            session.forwarding.store(true, Ordering::Release);
            node.link.terminal_resumed(&terminal_id);
            let node = node.clone();
            let let_go = session.let_go.load(Ordering::Acquire);
            tokio::spawn(async move {
                let (reading, of) = (node.clone(), session.clone());
                let subscribed = off_the_line(move || subscribe(&reading, &of, after_seq)).await;
                match subscribed {
                    Ok((info, replay, gap)) => {
                        // The window in bounded pieces on the terminal's own
                        // lane, then the answer behind them. The hub let go
                        // of it since it asked: none of them, and it is told
                        // that they lack.
                        let wanted = session.let_go.load(Ordering::Acquire) == let_go;
                        if wanted {
                            for event in replay {
                                node.link.terminal_kept(&terminal_id, NodeTerminalFrame::Replay { req, terminal_id: terminal_id.clone(), event });
                            }
                        }
                        reply(&node, req, &terminal_id, Ok(TerminalReply::Subscribed { session: info, replay: Vec::new(), gap: gap || !wanted }));
                        session.say_again();
                    }
                    Err(why) => reply(&node, req, &terminal_id, Err(why)),
                }
            });
        }
        HubTerminalFrame::Unsubscribe { terminal_id } => {
            if let Some(session) = node.terminals.get(&terminal_id) {
                session.forwarding.store(false, Ordering::Release);
                session.let_go.fetch_add(1, Ordering::AcqRel);
            }
            // It has no viewer: what waits of its output and of its replays,
            // whichever subscribe asked for them, is no one's.
            node.link.terminal_let_go(&terminal_id);
        }
        HubTerminalFrame::Input { terminal_id, viewer_id, seq, data_b64 } => input(node, &terminal_id, viewer_id, seq, &data_b64),
        HubTerminalFrame::Resize { terminal_id, cols, rows } => resize(node, &terminal_id, cols, rows),
        HubTerminalFrame::Close { req, terminal_id } => {
            let node = node.clone();
            tokio::spawn(async move {
                let (closing, id) = (node.clone(), terminal_id.clone());
                let closed = off_the_line(move || close(&closing, &id)).await;
                reply(&node, req, &terminal_id, closed.map(|session| TerminalReply::Session { session }));
            });
        }
        HubTerminalFrame::Status { req, terminal_id } => {
            let node = node.clone();
            tokio::spawn(async move {
                let (looking, id) = (node.clone(), terminal_id.clone());
                let status = off_the_line(move || status(&looking, &id)).await;
                reply(&node, req, &terminal_id, status.map(|session| TerminalReply::Session { session }));
            });
        }
        HubTerminalFrame::ClipboardRead { req } => {
            // Asked here, on the line, as the hub's settings stand now: a
            // machine that is only watched is never read.
            if !may_command(node) {
                return reply(node, req, "", Err(TERMINAL_REMOTE_OFF.to_owned()));
            }
            if node.shared.in_sandbox() {
                return reply(node, req, "", Err(TERMINAL_CLIPBOARD_UNAVAILABLE.to_owned()));
            }
            let node = node.clone();
            tokio::spawn(async move {
                let read = crate::clipboard::read().await;
                reply(&node, req, "", read.map(|text| TerminalReply::Clipboard { text: ClipboardText(text) }));
            });
        }
        HubTerminalFrame::Unknown => {}
    }
}

/// An order that came as the node stops: refused at once, for the machine is
/// about to be away, never left for the hub to wait out. What is never
/// answered (a resize, an unsubscribe) is passed over.
fn turned_away(node: &Node, order: HubTerminalFrame) {
    let (req, terminal_id) = match order {
        HubTerminalFrame::Open { req, .. } | HubTerminalFrame::List { req } | HubTerminalFrame::ClipboardRead { req } => (req, String::new()),
        HubTerminalFrame::Subscribe { req, terminal_id, .. } | HubTerminalFrame::Close { req, terminal_id } | HubTerminalFrame::Status { req, terminal_id } => (req, terminal_id),
        HubTerminalFrame::Input { terminal_id, viewer_id, seq, .. } => return refused(node, &terminal_id, &viewer_id, seq, TERMINAL_MACHINE_OFFLINE),
        HubTerminalFrame::Unsubscribe { .. } | HubTerminalFrame::Resize { .. } | HubTerminalFrame::Unknown => return,
    };
    reply(node, req, &terminal_id, Err(TERMINAL_MACHINE_OFFLINE.to_owned()));
}

/// `work` on the blocking pool, [`ORDER_WAIT`] at most: a terminal that
/// does not answer is said not to (its work goes on, and is let go).
async fn off_the_line<T: Send + 'static>(work: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    off_the_line_within(ORDER_WAIT, work).await
}

/// [`off_the_line`], `wait` at most.
async fn off_the_line_within<T: Send + 'static>(wait: Duration, work: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    match tokio::time::timeout(wait, tokio::task::spawn_blocking(work)).await {
        Ok(Ok(done)) => done,
        Ok(Err(_)) => Err("The terminal's order failed on this machine".into()),
        Err(_) => Err(TERMINAL_DID_NOT_ANSWER.into()),
    }
}

/// The answer to an order under `req`, on the terminal lane behind what
/// went before of `terminal_id` (its replay's pieces).
fn reply(node: &Node, req: u64, terminal_id: &str, answer: Result<TerminalReply, String>) {
    let reply = answer.unwrap_or_else(|error| TerminalReply::Failed { error });
    node.link.terminal_kept(terminal_id, NodeTerminalFrame::Reply { req, reply });
}

/// Input of `viewer` under `seq` was not written: said to the terminal's
/// viewers, who show it.
fn refused(node: &Node, id: &str, viewer: &str, seq: u64, reason: &str) {
    tracing::debug!(terminal = id, viewer, seq, reason, "terminal input refused");
    node.link.terminal(id, TerminalEventKind::InputRefused { viewer_id: viewer.to_owned(), seq, reason: reason.to_owned() });
}

/// Opens a terminal: a login shell in its folder, read from now on.
pub fn open(node: &Arc<Node>, cwd: Option<&str>, cols: u16, rows: u16, shell: Option<&str>) -> Result<TerminalSessionInfo, String> {
    if !may_command(node) {
        return Err(TERMINAL_REMOTE_OFF.into());
    }
    let folder = terminal_folder(cwd, node.shared.in_sandbox(), home().as_deref())?;
    let shell = named_shell(shell)?;
    let (cols, rows) = (clamp_cols(cols), clamp_rows(rows));
    let folder = folder.to_string_lossy().into_owned();
    let opened = node.engine.open_terminal(&folder, cols, rows, shell.as_deref())?;
    // Its whole output from the start, read for as long as it lives.
    let stream = match node.engine.subscribe_terminal(&opened.id, None) {
        Ok(stream) => stream,
        Err(why) => {
            let _ = node.engine.close_terminal(&opened.id);
            return Err(why);
        }
    };
    let (input_tx, input_rx) = mpsc::channel(INPUT_WAITING_MOST);
    let real = std::fs::canonicalize(&opened.cwd).ok().and_then(|at| at.into_os_string().into_string().ok());
    let session = Arc::new(Session {
        id: opened.id.clone(),
        opened_in: (opened.cwd.clone(), real),
        last_sent: Mutex::new(None),
        meta: Mutex::new(Meta {
            cwd: opened.cwd,
            shell: opened.shell,
            cols,
            rows,
            created_at: now_ms(),
            host_replies: opened.host_replies,
            // A cloud sandbox has no desktop, and so no clipboard of its own.
            clipboard_read: !node.shared.in_sandbox(),
            ..Meta::default()
        }),
        forwarding: AtomicBool::new(false),
        let_go: AtomicU64::new(0),
        input: input_tx,
        size_wanted: Mutex::new(None),
        size_pending: AtomicBool::new(false),
        resizing: AtomicBool::new(false),
        applying_size: Mutex::new(()),
        reader: Mutex::new(None),
    });
    locked(&node.terminals.sessions).insert(opened.id.clone(), session.clone());
    let reader = tokio::spawn(read(Arc::downgrade(node), Arc::downgrade(&session), stream));
    *locked(&session.reader) = Some(reader.abort_handle());
    tokio::spawn(write(Arc::downgrade(node), Arc::downgrade(&session), opened.id.clone(), input_rx));
    Ok(session.info(&node.shared.node))
}

/// Every terminal the node holds, as it stands: each looked at on its own,
/// [`LIST_LOOK_WAIT`] at most, so one that does not answer is listed as it
/// stood and never holds up the rest. One the engine has let go of
/// (closed, or its exit long past) is let go here too.
pub async fn list(node: &Arc<Node>) -> Vec<TerminalSessionInfo> {
    let sessions: Vec<Arc<Session>> = locked(&node.terminals.sessions).values().cloned().collect();
    let looked = sessions.into_iter().map(|session| {
        let node = node.clone();
        async move {
            let (looking, of) = (node.clone(), session.clone());
            match off_the_line_within(LIST_LOOK_WAIT, move || refresh(&looking, &of)).await {
                Err(why) if why == TERMINAL_NOT_FOUND => None,
                // Looked at, or not in time (listed as it last stood).
                _ => Some(session.info(&node.shared.node)),
            }
        }
    });
    let mut infos: Vec<TerminalSessionInfo> = futures::future::join_all(looked).await.into_iter().flatten().collect();
    infos.sort_by(|a, b| a.created_at.cmp(&b.created_at).then_with(|| a.id.cmp(&b.id)));
    infos
}

/// A terminal as it stands now.
pub fn status(node: &Node, id: &str) -> Result<TerminalSessionInfo, String> {
    let session = node.terminals.get(id).ok_or_else(|| TERMINAL_NOT_FOUND.to_owned())?;
    refresh(node, &session)?;
    Ok(session.info(&node.shared.node))
}

/// How a terminal stands as the engine and the system say it, off the async
/// workers.
struct Look {
    busy: bool,
    exited: bool,
    program: Option<String>,
    /// Its shell's folder: as its process says, else as was last said in the
    /// terminal (anything it prints can say one); none when neither does.
    cwd: Option<String>,
    title: Option<String>,
}

fn look(node: &Node, id: &str) -> Result<Look, String> {
    let status = node.engine.terminal_status(id)?;
    Ok(Look {
        busy: status.busy,
        exited: status.exited,
        program: status.foreground.and_then(process_name),
        cwd: match status.shell {
            Some(shell) => process_folder(shell).or(status.folder),
            // Ended: it is in the folder it was last seen in.
            None if cfg!(unix) => None,
            None => status.folder,
        },
        title: status.title.as_deref().and_then(title_told),
    })
}

/// Writes how a terminal was seen to stand to `meta`: how it stands then.
fn seen(session: &Session, look: Look) -> Said {
    let Look { busy, exited, program, cwd, title } = look;
    let mut meta = locked(&session.meta);
    meta.exited |= exited;
    meta.busy = busy && !meta.exited;
    meta.program = program.filter(|_| meta.busy);
    if let Some(cwd) = cwd {
        let (asked, real) = &session.opened_in;
        meta.cwd = if real.as_ref() == Some(&cwd) { asked.clone() } else { cwd };
    }
    meta.title = title;
    Said { busy: meta.busy, exited: meta.exited, program: meta.program.clone(), cwd: Some(meta.cwd.clone()), title: meta.title.clone() }
}

/// Looks again at how a terminal stands (its program, folder, title, exit):
/// refused (and it is let go here) when the engine no longer has it. Writes
/// `meta` alone: what the hub was last told is the watched tick's
/// ([`Session::last_sent`]).
fn refresh(node: &Node, session: &Session) -> Result<(), String> {
    match look(node, &session.id) {
        Ok(look) => {
            seen(session, look);
            Ok(())
        }
        Err(why) => {
            node.terminals.remove(&session.id);
            Err(if why.contains("not found") { TERMINAL_NOT_FOUND.to_owned() } else { why })
        }
    }
}

/// What a viewer that subscribes lacks after `after_seq`: the terminal, its
/// window's output joined into pieces of at most [`REPLAY_CHUNK`], and
/// whether the window no longer holds all it lacks (`gap`). Forwarding was
/// turned on before this ([`take`]).
fn subscribe(node: &Node, session: &Session, after_seq: Option<u64>) -> Result<(TerminalSessionInfo, Vec<TerminalEventKind>, bool), String> {
    refresh(node, session)?;
    let mut stream = node.engine.subscribe_terminal(&session.id, after_seq)?;
    let events = stream.drain();
    drop(stream);
    // The window no longer holds what follows `after_seq`: the viewer
    // starts over with the whole window.
    let gap = match (after_seq, events.first()) {
        (Some(after), Some(first)) => first.seq() > after.saturating_add(1),
        _ => false,
    };
    let replay = if gap { Vec::new() } else { merged(events) };
    Ok((session.info(&node.shared.node), replay, gap))
}

/// The most bytes of output one event of a replay carries
/// ([`merged`]).
pub const REPLAY_CHUNK: usize = 64 * 1024;

/// A replay as few events as it can be: output that follows on, joined up to
/// [`REPLAY_CHUNK`] bytes an event, each numbered by the last `seq` it holds
/// (so a viewer that has that `seq` has all of it). A window of a long
/// interactive session (a key's echo an event) is a handful of frames, never
/// thousands, on a line whose queue is bounded in frames.
pub fn merged(events: Vec<PtyEvent>) -> Vec<TerminalEventKind> {
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD as BASE64;
    let mut out = Vec::new();
    let mut held: Option<(u64, Vec<u8>)> = None;
    let flush = |held: &mut Option<(u64, Vec<u8>)>, out: &mut Vec<TerminalEventKind>| {
        if let Some((seq, bytes)) = held.take() {
            out.push(TerminalEventKind::Data { seq, data_b64: BASE64.encode(bytes) });
        }
    };
    for event in events {
        match event {
            PtyEvent::Data { seq, data_b64 } => {
                let Ok(bytes) = BASE64.decode(&data_b64) else {
                    flush(&mut held, &mut out);
                    out.push(TerminalEventKind::Data { seq, data_b64 });
                    continue;
                };
                if held.as_ref().is_some_and(|(_, kept)| kept.len() + bytes.len() > REPLAY_CHUNK) {
                    flush(&mut held, &mut out);
                }
                match held.as_mut() {
                    Some((last, kept)) => {
                        *last = seq;
                        kept.extend_from_slice(&bytes);
                    }
                    None => held = Some((seq, bytes)),
                }
            }
            exit @ PtyEvent::Exit { .. } => {
                flush(&mut held, &mut out);
                out.push(event_kind(exit));
            }
        }
    }
    flush(&mut held, &mut out);
    out
}

fn event_kind(event: PtyEvent) -> TerminalEventKind {
    match event {
        PtyEvent::Data { seq, data_b64 } => TerminalEventKind::Data { seq, data_b64 },
        PtyEvent::Exit { seq, exit_code, signal } => TerminalEventKind::Exit { seq, exit_code, signal },
    }
}

/// Input a viewer typed: in its terminal's order, written once. Never
/// waits: what is not written is said ([`refused`]).
pub fn input(node: &Node, id: &str, viewer: String, seq: u64, data_b64: &str) {
    if seq == 0 {
        return refused(node, id, &viewer, seq, TERMINAL_INPUT_SEQ_ZERO);
    }
    if !may_command(node) {
        return refused(node, id, &viewer, seq, TERMINAL_REMOTE_OFF);
    }
    let Some(session) = node.terminals.get(id) else {
        return refused(node, id, &viewer, seq, TERMINAL_NOT_FOUND);
    };
    let bytes = match decode_input(data_b64) {
        Ok(bytes) => bytes,
        Err(why) => return refused(node, id, &viewer, seq, &why),
    };
    match session.input.try_send(Input { viewer, seq, bytes }) {
        Ok(()) => {}
        Err(mpsc::error::TrySendError::Full(Input { viewer, seq, .. })) => refused(node, id, &viewer, seq, TERMINAL_INPUT_FULL),
        Err(mpsc::error::TrySendError::Closed(Input { viewer, seq, .. })) => refused(node, id, &viewer, seq, TERMINAL_NOT_FOUND),
    }
}

/// Writes a terminal's input in order until the terminal is let go. A write
/// that fails is said; one already written (sent again) is not.
///
/// A key goes straight to the terminal's own writer thread, which has room
/// for it unless its program reads nothing: no thread of the pool, no lock
/// of a resize's. What would have to wait (a size asked before it, a full
/// queue, a viewer's first input) goes by the blocking pool, and what comes
/// after waits for it, so the order is the order typed.
async fn write(node: Weak<Node>, session: Weak<Session>, id: String, mut input: mpsc::Receiver<Input>) {
    let failed: crate::engine::TerminalInputFailed = {
        let (node, id) = (node.clone(), id.clone());
        Arc::new(move |viewer, seq, why| {
            if let Some(node) = node.upgrade() {
                refused(&node, &id, &viewer, seq, &why);
            }
        })
    };
    while let Some(Input { viewer, seq, bytes }) = input.recv().await {
        let Some(node) = node.upgrade() else { return };
        let sized = session.upgrade().is_some_and(|session| !session.size_pending.load(Ordering::Acquire));
        let (viewer, bytes) = if sized {
            match node.engine.try_write_terminal_sequenced(&id, viewer, seq, bytes, &failed) {
                Ok(()) => continue,
                Err(given_back) => given_back,
            }
        } else {
            (viewer, bytes)
        };
        let (writing, terminal, by) = (node.clone(), id.clone(), viewer.clone());
        let written = tokio::task::spawn_blocking(move || {
            // A resize asked before this input reaches the PTY before it.
            if let Some(session) = writing.terminals.get(&terminal) {
                apply_size(&writing, &session);
            }
            writing.engine.write_terminal_sequenced(&terminal, &by, seq, &bytes)
        })
        .await;
        match written {
            Ok(Ok(_)) => {}
            Ok(Err(why)) => {
                let why = if why.contains("not found") { TERMINAL_NOT_FOUND.to_owned() } else { why };
                refused(&node, &id, &viewer, seq, &why);
            }
            Err(_) => return,
        }
    }
}

/// A terminal resized: only the newest size asked is applied, off the line,
/// by one task at a time (never waiting behind the terminal's input).
pub fn resize(node: &Arc<Node>, id: &str, cols: u16, rows: u16) {
    if !may_command(node) {
        return;
    }
    let Some(session) = node.terminals.get(id) else { return };
    {
        let mut wanted = locked(&session.size_wanted);
        *wanted = Some((clamp_cols(cols), clamp_rows(rows)));
        session.size_pending.store(true, Ordering::Release);
    }
    if session.resizing.swap(true, Ordering::AcqRel) {
        // The task applying sizes takes this one next.
        return;
    }
    let node = node.clone();
    tokio::task::spawn_blocking(move || loop {
        if apply_size(&node, &session) {
            continue;
        }
        session.resizing.store(false, Ordering::Release);
        // One asked between the look and the store: taken here unless
        // another task has it already.
        if locked(&session.size_wanted).is_none() || session.resizing.swap(true, Ordering::AcqRel) {
            return;
        }
    });
}

/// Applies the size last asked for, if one waits: false when none did.
/// Returns only once a size another task took is applied too. Off the async
/// workers.
fn apply_size(node: &Node, session: &Session) -> bool {
    let _applying = locked(&session.applying_size);
    let wanted = locked(&session.size_wanted).take();
    let Some((cols, rows)) = wanted else { return false };
    match node.engine.resize_terminal(&session.id, cols, rows) {
        Ok(()) => {
            let mut meta = locked(&session.meta);
            meta.cols = cols;
            meta.rows = rows;
        }
        Err(why) => tracing::debug!(terminal = %session.id, %why, "terminal not resized"),
    }
    // Applied: input waits for a size no longer, unless another was asked
    // meanwhile.
    let wanted = locked(&session.size_wanted);
    if wanted.is_none() {
        session.size_pending.store(false, Ordering::Release);
    }
    true
}

/// Ends a terminal's shell and lets go of it: how it stood, exited.
pub fn close(node: &Node, id: &str) -> Result<TerminalSessionInfo, String> {
    let session = node.terminals.remove(id).ok_or_else(|| TERMINAL_NOT_FOUND.to_owned())?;
    session.forwarding.store(false, Ordering::Release);
    let closed = node.engine.close_terminal(id);
    {
        let mut meta = locked(&session.meta);
        meta.exited = true;
        meta.busy = false;
        meta.program = None;
    }
    let info = session.info(&node.shared.node);
    match closed {
        Ok(()) => Ok(info),
        // Gone already: it is closed all the same.
        Err(why) if why.contains("not found") => Ok(info),
        Err(why) => Err(why),
    }
}

/// Reads a terminal's output for as long as it lives: to the hub while it
/// has a viewer, and how it stands looked at meanwhile.
async fn read(node: Weak<Node>, session: Weak<Session>, mut stream: crate::engine::TerminalStream) {
    let mut tick = tokio::time::interval(STATUS_EVERY);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            event = stream.next() => {
                let Some(event) = event else { return };
                let (Some(node), Some(session)) = (node.upgrade(), session.upgrade()) else { return };
                let exit = matches!(event, PtyEvent::Exit { .. });
                if let PtyEvent::Exit { exit_code, .. } = &event {
                    let mut meta = locked(&session.meta);
                    meta.exited = true;
                    meta.exit_code = Some(*exit_code);
                    meta.busy = false;
                    meta.program = None;
                }
                if session.forwarding.load(Ordering::Acquire) {
                    node.link.terminal(&session.id, event_kind(event));
                }
                if exit {
                    return;
                }
            }
            _ = tick.tick() => {
                let (Some(node), Some(session)) = (node.upgrade(), session.upgrade()) else { return };
                if !session.forwarding.load(Ordering::Acquire) {
                    continue;
                }
                let node_for = node.clone();
                let id = session.id.clone();
                // A look at the system's processes, off the async workers.
                let looked = tokio::time::timeout(ORDER_WAIT, tokio::task::spawn_blocking(move || look(&node_for, &id))).await;
                let Ok(Ok(Ok(look))) = looked else { continue };
                if let Some(status) = status_to_tell(&session, look) {
                    node.link.terminal(&session.id, status);
                }
            }
        }
    }
}

/// What the watched tick tells the hub of how a terminal was seen to stand
/// (`look`): none when that is what it was last told, or when its viewer
/// went while it was looked at (the line went down and is up anew, say). It
/// is then not kept as told, so the next viewer is.
fn status_to_tell(session: &Session, look: Look) -> Option<TerminalEventKind> {
    let said = seen(session, look);
    if !session.forwarding.load(Ordering::Acquire) || !said_anew(&session.last_sent, &said) {
        return None;
    }
    let Said { busy, exited, program, cwd, title } = said;
    Some(TerminalEventKind::Status { busy, exited, program, cwd, title })
}

/// Whether `now` differs from what the hub was last told (`last`; none:
/// nothing it can go by), which it then becomes.
fn said_anew(last: &Mutex<Option<Said>>, now: &Said) -> bool {
    let mut last = locked(last);
    if last.as_ref() == Some(now) {
        return false;
    }
    *last = Some(now.clone());
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of the test's own, gone when dropped.
    struct Dir(PathBuf);

    impl Dir {
        fn new(name: &str) -> Dir {
            static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let n = N.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!("pill-terminals-{name}-{}-{n}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Dir(dir.canonicalize().unwrap())
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// What a terminal says between `from` and the `:` after it, once it has.
    #[cfg(unix)]
    async fn said_after(stream: &mut crate::engine::TerminalStream, from: &str) -> String {
        use base64::Engine as _;
        let mut bytes = Vec::new();
        let look = async {
            loop {
                let Some(event) = stream.next().await else { panic!("the terminal ended before it said `{from}`") };
                let PtyEvent::Data { data_b64, .. } = event else { continue };
                bytes.extend(base64::engine::general_purpose::STANDARD.decode(data_b64).unwrap());
                let text = String::from_utf8_lossy(&bytes);
                if let Some((said, _)) = text.split_once(from).and_then(|(_, rest)| rest.split_once(':')) {
                    return said.to_owned();
                }
            }
        };
        tokio::time::timeout(Duration::from_secs(60), look).await.unwrap_or_else(|_| panic!("the terminal never said `{from}`"))
    }

    /// Closes its terminal when dropped, a failed test's too: the runtime
    /// waits for the shell's end before it lets go.
    #[cfg(unix)]
    struct Closed(Arc<Node>, String);

    #[cfg(unix)]
    impl Drop for Closed {
        fn drop(&mut self) {
            let _ = close(&self.0, &self.1);
        }
    }

    /// Input behind a resize waits for it, however late the task applying
    /// sizes gets to it: the program it starts reads the new size.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn input_waits_for_the_resize_asked_before_it() {
        use base64::Engine as _;
        let dir = Dir::new("resize-order");
        let node = node_in(&dir).await;

        let id = open(&node, dir.path().to_str(), 80, 24, Some("/bin/sh")).unwrap().id;
        let _closed = Closed(node.clone(), id.clone());
        let mut stream = node.engine.subscribe_terminal(&id, None).unwrap();
        let type_in = |seq: u64, text: &str| input(&node, &id, "viewer".into(), seq, &base64::engine::general_purpose::STANDARD.encode(text));
        type_in(1, "echo \"before-$((1+1)):$(stty size):\"\r");
        assert_eq!(said_after(&mut stream, "before-2:").await, "24 80");

        // The size is asked, then input; the size is held up a while, time
        // enough for the shell to have answered input that did not wait.
        let session = node.terminals.get(&id).unwrap();
        {
            let _held_up = locked(&session.applying_size);
            resize(&node, &id, 120, 40);
            type_in(2, "echo \"after-$((1+1)):$(stty size):\"\r");
            std::thread::sleep(Duration::from_secs(2));
        }
        assert_eq!(said_after(&mut stream, "after-2:").await, "40 120", "input was written before the resize asked ahead of it");
    }

    /// A real node with remote commands on, and its engine.
    #[cfg(unix)]
    async fn node_in(dir: &Dir) -> Arc<Node> {
        let config = crate::node::Config {
            data: dir.path().to_path_buf(),
            hub: "ws://127.0.0.1:9".into(),
            key: "a-key".into(),
            node: None,
            engine_port: Some(0),
            engine_feed: "http://127.0.0.1:9".into(),
            heartbeat_ms: 15_000,
            key_file: None,
            stop_grace: Duration::from_secs(1),
            run_taken: Duration::from_secs(5),
            join: None,
        };
        let store = crate::store::Store::open(&dir.path().join("node.sqlite3")).unwrap();
        let settings = pill_proto::wire::Settings { remote_commands: true, ..Default::default() };
        let shared = Arc::new(crate::node::Shared::open(config, store, settings).unwrap());
        let options = crate::engine::Options { data_dir: dir.path().join("engine"), port: Some(0), feed: "http://127.0.0.1:9".into(), forget: Vec::new() };
        let engine = crate::engine::Engine::start(options, shared.clone(), shared.clone()).await.unwrap();
        Arc::new(Node::new(shared, engine, crate::sessions::Sessions::open(dir.path()).unwrap()))
    }

    /// How long a key takes from the hub's order to its program's answer: 200
    /// keys one after another into a program that sends each back
    /// (`stty raw -echo; cat`), each waited for. Printed, never judged:
    /// `cargo test -p pill-node --release --lib key_latency -- --ignored --nocapture`.
    #[cfg(unix)]
    #[ignore = "a measurement"]
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn key_latency() {
        use base64::Engine as _;
        use base64::engine::general_purpose::STANDARD as BASE64;
        let dir = Dir::new("latency");
        let node = node_in(&dir).await;
        let id = open(&node, dir.path().to_str(), 80, 24, Some("/bin/sh")).unwrap().id;
        let _closed = Closed(node.clone(), id.clone());
        let mut stream = node.engine.subscribe_terminal(&id, None).unwrap();
        let type_in = |seq: u64, text: &str| input(&node, &id, "viewer".into(), seq, &BASE64.encode(text));
        type_in(1, "stty raw -echo; echo go-$((1+1)):; exec cat\r");
        said_after(&mut stream, "go-2").await;
        tokio::time::sleep(Duration::from_millis(500)).await;
        while tokio::time::timeout(Duration::from_millis(200), stream.next()).await.is_ok() {}
        let mut took = Vec::new();
        for n in 0..200u64 {
            let began = std::time::Instant::now();
            type_in(2 + n, "k");
            loop {
                let event = tokio::time::timeout(Duration::from_secs(10), stream.next()).await.expect("no answer").expect("ended");
                if matches!(event, PtyEvent::Data { .. }) {
                    break;
                }
            }
            took.push(began.elapsed());
            // Typed, not pasted: the next key finds everything at rest.
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        took.sort();
        println!("key_latency p50={:?} p95={:?} max={:?}", took[100], took[190], took[199]);
    }

    /// The fast way is taken once nothing waits, and left for a size asked
    /// before the input: told by the flag alone.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_size_is_pending_from_the_ask_until_it_is_applied() {
        let dir = Dir::new("pending");
        let node = node_in(&dir).await;
        let id = open(&node, dir.path().to_str(), 80, 24, Some("/bin/sh")).unwrap().id;
        let _closed = Closed(node.clone(), id.clone());
        let session = node.terminals.get(&id).unwrap();
        let pending = || session.size_pending.load(Ordering::Acquire);
        assert!(!pending());
        {
            let _held_up = locked(&session.applying_size);
            resize(&node, &id, 100, 30);
            assert!(pending(), "a size asked is not pending");
            resize(&node, &id, 120, 40);
            std::thread::sleep(Duration::from_millis(100));
            assert!(pending(), "a size not applied is pending no longer");
        }
        let began = std::time::Instant::now();
        while pending() {
            assert!(began.elapsed() < Duration::from_secs(10), "a size applied is pending for ever");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let meta = locked(&session.meta).clone();
        assert_eq!((meta.cols, meta.rows), (120, 40));
    }

    #[test]
    fn a_terminals_folder_is_absolute_or_under_home_and_is_a_folder_here() {
        let home = Dir::new("folder");
        let sub = home.path().join("src");
        std::fs::create_dir(&sub).unwrap();
        let h = Some(home.path());
        assert_eq!(terminal_folder(None, false, h).unwrap(), home.path());
        assert_eq!(terminal_folder(Some("  "), false, h).unwrap(), home.path());
        assert_eq!(terminal_folder(Some("~"), false, h).unwrap(), home.path());
        assert_eq!(terminal_folder(Some("~/src"), false, h).unwrap(), sub);
        assert_eq!(terminal_folder(Some(sub.to_str().unwrap()), false, h).unwrap(), sub);
        assert!(terminal_folder(Some("src"), false, h).unwrap_err().contains("absolute or under ~"));
        assert!(terminal_folder(Some("~/nope"), false, h).unwrap_err().starts_with("Folder not found on this machine"));
        assert!(terminal_folder(Some("/a\0b"), false, h).unwrap_err().contains("NUL"));
        assert!(terminal_folder(Some("~/x"), false, None).unwrap_err().contains("no home folder"));
        let file = home.path().join("notes.txt");
        std::fs::write(&file, "x").unwrap();
        assert!(terminal_folder(Some(file.to_str().unwrap()), false, h).unwrap_err().starts_with("Folder not found"));
    }

    #[test]
    fn a_sandbox_opens_in_workspace_when_it_has_one_else_home() {
        let home = Dir::new("sandbox");
        let opened = terminal_folder(None, true, Some(home.path())).unwrap();
        if Path::new(SANDBOX_HOME).is_dir() {
            assert_eq!(opened, Path::new(SANDBOX_HOME));
        } else {
            assert_eq!(opened, home.path());
        }
        // A paired machine opens in its home, a /workspace there or not.
        assert_eq!(terminal_folder(None, false, Some(home.path())).unwrap(), home.path());
    }

    #[test]
    fn a_named_shell_is_an_absolute_path_to_a_file() {
        assert_eq!(named_shell(None).unwrap(), None);
        assert_eq!(named_shell(Some(" ")).unwrap(), None);
        assert!(named_shell(Some("zsh")).unwrap_err().contains("absolute path"));
        assert!(named_shell(Some("/no/such/shell")).unwrap_err().contains("No shell at"));
        #[cfg(unix)]
        assert_eq!(named_shell(Some("/bin/sh")).unwrap().as_deref(), Some("/bin/sh"));
    }

    #[test]
    fn a_replay_is_joined_into_few_events_each_numbered_by_its_last() {
        use base64::Engine as _;
        use base64::engine::general_purpose::STANDARD as BASE64;
        let data = |seq: u64, text: &str| PtyEvent::Data { seq, data_b64: BASE64.encode(text) };
        let keys: Vec<PtyEvent> = (1..=3000).map(|seq| data(seq, "k")).collect();
        let joined = merged(keys);
        assert_eq!(joined.len(), 1, "3000 keys' echoes are one event");
        let TerminalEventKind::Data { seq, data_b64 } = &joined[0] else { panic!() };
        assert_eq!((*seq, BASE64.decode(data_b64).unwrap().len()), (3000, 3000));

        let big = "x".repeat(40 * 1024);
        let joined = merged(vec![data(1, &big), data(2, &big), data(3, "tail"), PtyEvent::Exit { seq: 4, exit_code: 2, signal: None }, data(5, "after")]);
        let seqs: Vec<u64> = joined.iter().filter_map(TerminalEventKind::seq).collect();
        assert_eq!(seqs, [1, 3, 4, 5], "at most {REPLAY_CHUNK} bytes an event, an exit kept as it is");
        let bytes: usize = joined.iter().map(|event| if let TerminalEventKind::Data { data_b64, .. } = event { BASE64.decode(data_b64).unwrap().len() } else { 0 }).sum();
        assert_eq!(bytes, 2 * big.len() + "tail".len() + "after".len());
        assert!(merged(Vec::new()).is_empty());
    }

    /// Review 1 P2-8: what the hub was last told is kept apart from what a
    /// look (a list, a status, a subscribe) writes: a change a look saw
    /// first is still said by the watched tick, once.
    #[test]
    fn a_status_change_a_look_saw_first_is_still_said_once() {
        let last = Mutex::new(Some(Said::default()));
        // A look sees `vim` start and writes it to `meta` alone.
        let meta = Meta { busy: true, program: Some("vim".into()), ..Meta::default() };
        let now = Said { busy: meta.busy, exited: meta.exited, program: meta.program.clone(), ..Said::default() };
        assert!(said_anew(&last, &now), "the tick did not say what a look saw first");
        assert!(!said_anew(&last, &now), "said twice");
        assert!(said_anew(&last, &Said::default()), "its end was not said");
    }

    /// A terminal in `/w` with a viewer, last said to be idle.
    fn watched_idle() -> Session {
        Session {
            id: "t1".into(),
            opened_in: ("/w".into(), None),
            meta: Mutex::new(Meta { cwd: "/w".into(), ..Meta::default() }),
            last_sent: Mutex::new(Some(Said { cwd: Some("/w".into()), ..Said::default() })),
            forwarding: AtomicBool::new(true),
            let_go: AtomicU64::new(0),
            input: mpsc::channel(1).0,
            size_wanted: Mutex::new(None),
            resizing: AtomicBool::new(false),
            size_pending: AtomicBool::new(false),
            applying_size: Mutex::new(()),
            reader: Mutex::new(None),
        }
    }

    /// A tick's look that a reconnect or an unsubscribe overtook says
    /// nothing to a line that has no viewer, and the next viewer is told.
    #[test]
    fn a_look_its_viewer_went_during_is_not_told() {
        let session = watched_idle();
        let look = || Look { busy: true, exited: false, program: Some("vim".into()), cwd: None, title: None };
        let terminals = Terminals::default();
        let session = Arc::new(session);
        locked(&terminals.sessions).insert(session.id.clone(), session.clone());

        // Looked at with a viewer; the line is welcomed anew before it is told.
        let looked = look();
        terminals.welcomed();
        assert_eq!(status_to_tell(&session, looked), None, "told to a line that has no viewer");
        assert!(locked(&session.meta).busy, "what was seen is kept for a list");

        session.forwarding.store(true, Ordering::Release);
        let told = TerminalEventKind::Status { busy: true, exited: false, program: Some("vim".into()), cwd: Some("/w".into()), title: None };
        assert_eq!(status_to_tell(&session, look()), Some(told), "the next viewer was not told");
        assert_eq!(status_to_tell(&session, look()), None, "told twice");
    }

    /// Review 1 N1 (#96204): a viewer told in its subscribe's answer that a
    /// program runs is told it ended, though it began and ended between two
    /// ticks and the last event said idle too.
    #[test]
    fn a_program_over_right_after_a_subscribe_is_said_to_be() {
        let session = watched_idle();
        // The subscribe's own look sees `vim`; its answer says so.
        let answered = seen(&session, Look { busy: true, exited: false, program: Some("vim".into()), cwd: None, title: None });
        assert!(answered.busy);
        session.say_again();

        let idle = || Look { busy: false, exited: false, program: None, cwd: None, title: None };
        let told = TerminalEventKind::Status { busy: false, exited: false, program: None, cwd: Some("/w".into()), title: None };
        assert_eq!(status_to_tell(&session, idle()), Some(told), "the viewer was left with busy");
        assert_eq!(status_to_tell(&session, idle()), None, "told twice");
    }

    /// Review 2 M-d: a list's look at one terminal gives up well inside the
    /// hub's wait for the whole machine's list.
    #[test]
    fn a_lists_look_at_one_terminal_is_well_inside_the_hubs_wait() {
        let hubs = Duration::from_millis(pill_proto::terminal::TERMINAL_LIST_WAIT_MS);
        assert!(LIST_LOOK_WAIT * 3 / 2 <= hubs, "{LIST_LOOK_WAIT:?} against the hub's {hubs:?}");
        assert!(LIST_LOOK_WAIT < ORDER_WAIT);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_running_process_is_named() {
        let name = process_name(std::process::id()).unwrap();
        assert!(!name.is_empty());
        assert_eq!(process_name(u32::MAX), None);
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn a_running_processs_folder_is_told_until_it_is_deleted() {
        let dir = Dir::new("process-folder");
        let at = dir.path().join("deep er");
        std::fs::create_dir(&at).unwrap();
        let mut child = std::process::Command::new("/bin/sleep").arg("600").current_dir(&at).spawn().unwrap();
        let there = process_folder(child.id());
        std::fs::remove_dir(&at).unwrap();
        let deleted = process_folder(child.id());
        let _ = child.kill();
        let _ = child.wait();
        assert_eq!(there.as_deref(), at.to_str());
        #[cfg(target_os = "linux")]
        assert_eq!(deleted, None);
        #[cfg(not(target_os = "linux"))]
        let _ = deleted;
        assert_eq!(process_folder(u32::MAX >> 1), None);
    }

    #[test]
    fn a_title_is_told_as_one_line_of_text() {
        assert_eq!(title_told("  vim notes.md ").as_deref(), Some("vim notes.md"));
        assert_eq!(title_told("a\u{1b}[31m\nb").as_deref(), Some("a[31mb"));
        assert_eq!(title_told(" \t"), None);
        assert_eq!(title_told("\u{202e}exe.\u{2066}gpj\u{2069}\u{200b} \u{feff}a\u{2028}b\u{61c}").as_deref(), Some("exe.gpj ab"));
        assert_eq!(title_told("\u{200b}\u{200f}"), None);
        assert_eq!(title_told(&"é".repeat(1000)).unwrap().chars().count(), TITLE_MOST);
    }

    /// A shell is followed from folder to folder, and is in the folder it
    /// was opened in under the name that was asked for, a link's too.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_shells_folder_is_followed_and_its_first_keeps_the_name_asked_for() {
        use base64::Engine as _;
        let dir = Dir::new("followed");
        let (real, link) = (dir.path().join("real"), dir.path().join("link"));
        std::fs::create_dir_all(real.join("sub")).unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let node = node_in(&dir).await;
        let opened = open(&node, link.to_str(), 80, 24, Some("/bin/sh")).unwrap();
        let _closed = Closed(node.clone(), opened.id.clone());
        let mut seq = 0;
        for (typed, at) in [("\r", &link), ("cd sub\r", &real.join("sub")), ("cd ..\r", &link)] {
            seq += 1;
            input(&node, &opened.id, "viewer".into(), seq, &base64::engine::general_purpose::STANDARD.encode(typed));
            let began = std::time::Instant::now();
            loop {
                let cwd = status(&node, &opened.id).unwrap().cwd;
                if Some(cwd.as_str()) == at.to_str() {
                    break;
                }
                assert!(began.elapsed() < Duration::from_secs(30), "{typed:?}: in {cwd}, not {}", at.display());
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        }
    }
}
