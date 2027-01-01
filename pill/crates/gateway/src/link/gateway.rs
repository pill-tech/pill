//! The gateway's end of the link.
//!
//! It is the six traits of [`crate::hub`], and answers them from memory
//! wherever it can:
//!
//! - A token it has seen, the accounts, and which account a thread is on,
//!   are answered from what it holds. The hub keeps those fresh by pushing:
//!   a thread ended, the accounts changed, a binding the hub made.
//! - A token it has not seen costs one question, whose answer also says
//!   which account the thread is on. An account's credential costs one
//!   question the first time it is used, and one each time it is renewed.
//! - What the gateway tells the hub (a binding, what an answer showed about
//!   an account, records, reports) is applied here at once, numbered, and
//!   held in a queue until the hub says it has it.
//!
//! One thread owns the socket. Nothing a request does waits for that
//! thread except a question, and a question has an end: the hub's answer or
//! the time set for it, whichever is first.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use pill_proto::{Millis, ThreadId};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncWrite};
#[cfg(unix)]
use tokio::net::UnixStream;
use tokio::sync::{mpsc, oneshot};

use super::{
    kind_of, line_of, read_lines, write_line, Bound, Hidden, Note, ToGateway, ToHub, Told, Who,
    WireCredential, WireError, BoundListeners, FEATURES, LISTENING, MIN_VERSION, VERSION, WAKE,
};
use crate::hub::{
    AccountView, Accounts, Arriving, Away, Binding, Credential, CredentialError, Credentials, Fut,
    Hub, Learned, ModelState, OnCopy, Reports, RequestRecord, Seat, Secret, Secrets, Threads, Usage, Whose,
    WAKE_WAIT,
};

/// How the gateway's end of the link is set up.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LinkSettings {
    /// The path of the hub's socket. On Windows, of the file that names
    /// the hub's pipe.
    pub path: PathBuf,
    /// How long an answer from the hub is waited for. A request that needs
    /// one and does not get it in this time is told to try again.
    pub ask_ms: u64,
    /// How long an account's credential is waited for. The hub may be
    /// renewing it at its provider, which takes longer than a plain answer:
    /// a renewal under way is not taken for a hub that is not there. Never
    /// less than `ask_ms`.
    pub credential_ms: u64,
    /// How often the hub is asked whether it is there, when nothing else
    /// is being said.
    pub ping_ms: u64,
    /// The hub having said nothing for this long, the link is taken to be
    /// down, and is made again.
    pub silent_ms: u64,
    /// How many records and reports are held while the hub has not taken
    /// them. More are dropped, and counted.
    pub queue: usize,
    /// How long the start waits for the hub to welcome the gateway.
    pub start_ms: u64,
    /// A token the hub said it does not know is not asked about again for
    /// this long.
    pub unknown_ms: u64,
    /// A file in which the records the hub has not yet taken are kept as
    /// well as in memory, with the count of those dropped. With it, a
    /// gateway that is killed with records queued sends each when it is
    /// back, and says how many it lost. The file is empty whenever the hub
    /// has everything. None: they are kept in memory only, and a gateway
    /// that is killed loses what it had queued without a count.
    pub spool: Option<PathBuf>,
    /// The spool is emptied whenever the hub has everything. While the hub
    /// stays behind without ever having everything, the file is written
    /// again without what the hub has taken, once it is this many bytes
    /// and more than half of it is that: so it is never much more than
    /// twice what is queued.
    pub spool_tidy_bytes: u64,
}

impl Default for LinkSettings {
    fn default() -> Self {
        Self {
            path: PathBuf::new(),
            ask_ms: 2_000,
            credential_ms: 20_000,
            ping_ms: 1_000,
            silent_ms: 3_000,
            queue: 65_536,
            start_ms: 10_000,
            unknown_ms: 1_000,
            spool: None,
            spool_tidy_bytes: 1 << 20,
        }
    }
}

/// What the gateway's end of the link says about itself. Counters only.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct LinkView {
    /// The hub has welcomed this connection, and it has not ended.
    pub up: bool,
    /// How many times a connection was made and welcomed.
    pub welcomed: u64,
    /// Questions put to the hub since the start.
    pub asked: u64,
    /// Records and reports held now: not yet taken by the hub.
    pub held: usize,
    /// Records and reports dropped because the queue was full.
    pub dropped: u64,
    /// Tokens held.
    pub tokens: usize,
    /// Frames of a kind this end did not know.
    pub not_known: u64,
    /// Why the hub last refused this gateway's hello (no version of the
    /// link in common), if it has.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refused: Option<String>,
}

/// The first wait before a connection is tried again, and the longest.
const RETRY_FIRST: Duration = Duration::from_millis(20);
const RETRY_MOST: Duration = Duration::from_secs(1);
/// The ping sent right after the word that the gateway listens nowhere
/// ([`GatewayLink::withdraw_listeners`]). The others count up from 1.
const WITHDRAWN: u64 = u64::MAX;
/// How many frames are kept that come before the hub's welcome.
const EARLY_MOST: usize = 4096;
/// How many tokens the hub does not know are remembered at once.
const UNKNOWN_MOST: usize = 1024;
/// An ended thread's token is forgotten after this long: asked about
/// again, the hub says the same.
const ENDED_FOR: Duration = Duration::from_secs(600);

enum Known {
    Thread(Seat),
    Ended(ThreadId, Instant),
}

/// The hub's answer to a question.
enum Answer {
    Told(Told),
    Credential(Result<WireCredential, WireError>),
    Secret(Option<Hidden>),
}

/// Whoever is waiting for an answer.
enum Waiter {
    /// A request, on a worker's loop.
    Loop(oneshot::Sender<Answer>),
    /// A plain thread: the start of the program.
    Thread(std::sync::mpsc::Sender<Answer>),
}

impl Waiter {
    fn give(self, answer: Answer) {
        match self {
            Waiter::Loop(waiting) => drop(waiting.send(answer)),
            Waiter::Thread(waiting) => drop(waiting.send(answer)),
        }
    }
}

/// What is handed to the thread that owns the socket.
enum Out {
    Frame(ToHub),
    /// There are notes to send.
    Notes,
    Stop,
}

/// A note held until the hub has it.
struct Held {
    seq: u64,
    weight: usize,
    /// The note as it is sent, made before any lock was taken.
    body: Arc<[u8]>,
    /// The spool may not be emptied until the hub has this one.
    spooled: bool,
}

/// The file that keeps what the hub has not yet taken. A line is a note as
/// it is sent: a batch of records, or a count of records dropped.
///
/// Its lock is taken before the lock on the link's state, never after, and
/// is held while a line is added and its note put on the queue, and while
/// the file is emptied or written again: so no line goes from the file
/// before the hub has its note. The thread that writes records adds lines,
/// and it and the link's own thread tidy the file. No request touches it.
struct Spool {
    file: Mutex<SpoolFile>,
    /// See [`LinkSettings::spool_tidy_bytes`].
    tidy_over: u64,
}

struct SpoolFile {
    path: PathBuf,
    file: std::fs::File,
    /// How much is in it.
    bytes: u64,
    /// Writing it again failed: not tried again until it is this big.
    again_at: u64,
}

/// Opens a spool's file, or makes it, for its owner alone, and takes it
/// for this gateway. None: another gateway has it.
#[cfg(unix)]
fn spool_file(path: &std::path::Path) -> std::io::Result<Option<std::fs::File>> {
    use std::os::unix::fs::OpenOptionsExt;
    let file = std::fs::OpenOptions::new()
        .create(true)
        .read(true)
        .append(true)
        .mode(0o600)
        .open(path)?;
    let fd = std::os::fd::AsRawFd::as_raw_fd(&file);
    // SAFETY: the descriptor is this file's, open for as long as the call.
    let taken = unsafe { libc::flock(fd, libc::LOCK_EX | libc::LOCK_NB) } == 0;
    Ok(taken.then_some(file))
}

/// Opens a spool's file, or makes it with an owner-only DACL, and takes it
/// for this gateway. None: another gateway has it.
///
/// On NTFS the lock is `LockFileEx`'s, exclusive over the whole file
/// ([`std::fs::File::try_lock`]), held by this handle until it is closed:
/// no `.lock` file beside it. It is mandatory: no other handle, even this
/// process's own, may read or write the file while it is held, so the
/// spool is only ever read and written through this one. It does not stop
/// the file being renamed, or renamed over: the handle is opened sharing
/// delete, as std opens files, so [`SpoolFile::rewrite`] puts a new,
/// already taken file in its place while this one is still open.
///
/// The handle is not opened to append, which would leave it unable to be
/// cut short ([`SpoolFile::empty`]); it writes where it last wrote, the
/// end, as long as it is the only handle that writes.
#[cfg(windows)]
fn spool_file(path: &std::path::Path) -> std::io::Result<Option<std::fs::File>> {
    let file = super::windows::open_or_make_private(path)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(std::fs::TryLockError::WouldBlock) => Ok(None),
        Err(std::fs::TryLockError::Error(e)) => Err(e),
    }
}

/// Whether `file` is the file at `path` now.
#[cfg(unix)]
fn is_at(file: &std::fs::File, path: &std::path::Path) -> std::io::Result<bool> {
    use std::os::unix::fs::MetadataExt;
    let mine = file.metadata()?;
    let there = std::fs::metadata(path);
    Ok(there.is_ok_and(|there| there.ino() == mine.ino() && there.dev() == mine.dev()))
}

/// Whether `file` is the file at `path` now: the same volume and index.
#[cfg(windows)]
fn is_at(file: &std::fs::File, path: &std::path::Path) -> std::io::Result<bool> {
    let mine = super::windows::file_id(file)?;
    Ok(super::windows::path_id(path).is_ok_and(|there| there == mine))
}

/// Where a spool is written again, before it is put in the spool's place.
fn beside(path: &std::path::Path) -> PathBuf {
    let mut beside = path.to_path_buf().into_os_string();
    beside.push(".new");
    PathBuf::from(beside)
}

impl Spool {
    /// Opens the file, and gives back the lines left in it by a gateway
    /// that ended with the hub not having taken them.
    fn open(path: &std::path::Path, tidy_over: u64) -> Result<(Spool, Vec<Vec<u8>>), String> {
        use std::io::{Read, Write};
        let cannot = |e: std::io::Error| format!("cannot open the spool {}: {e}", path.display());
        // One gateway to a spool. A second would send what the first is
        // still sending, and empty the file under it.
        let mut file = loop {
            let Some(file) = spool_file(path).map_err(cannot)? else {
                return Err(format!(
                    "the spool {} is in use by another gateway",
                    path.display()
                ));
            };
            // A gateway that writes its spool again puts a new file in
            // its place. If that happened between the opening and the
            // taking, this is no longer the spool: open what is.
            if is_at(&file, path).map_err(cannot)? {
                break file;
            }
        };
        // What a gateway killed while writing its spool again left.
        let _ = std::fs::remove_file(beside(path));
        let mut left = Vec::new();
        file.read_to_end(&mut left).map_err(cannot)?;
        let mut bytes = left.len() as u64;
        // A gateway killed in the middle of a line leaves a part of one.
        // It is closed off, so the next line is not joined to it.
        if left.last().is_some_and(|last| *last != b'\n') {
            file.write_all(b"\n").map_err(cannot)?;
            bytes += 1;
        }
        let lines = left
            .split(|byte| *byte == b'\n')
            .filter(|line| !line.is_empty())
            .map(<[u8]>::to_vec)
            .collect();
        let spool = Spool {
            file: Mutex::new(SpoolFile {
                path: path.to_path_buf(),
                file,
                bytes,
                again_at: 0,
            }),
            tidy_over,
        };
        Ok((spool, lines))
    }

    fn lock(&self) -> MutexGuard<'_, SpoolFile> {
        self.file.lock().unwrap_or_else(|p| p.into_inner())
    }
}

impl SpoolFile {
    /// Adds a line. It is in the system's hands when this returns, which
    /// is what outlives the process; it is not forced onto the disk.
    fn add(&mut self, line: &[u8]) {
        use std::io::Write;
        let mut whole = Vec::with_capacity(line.len() + 1);
        whole.extend_from_slice(line);
        whole.push(b'\n');
        if self.file.write_all(&whole).is_ok() {
            self.bytes += whole.len() as u64;
        }
    }

    fn empty(&mut self) {
        if self.bytes > 0 && self.file.set_len(0).is_ok() {
            // Not opened to append on Windows (see `spool_file`): the next
            // line is written from the start again.
            #[cfg(windows)]
            {
                use std::io::Seek;
                let _ = self.file.seek(std::io::SeekFrom::Start(0));
            }
            self.bytes = 0;
            self.again_at = 0;
        }
    }

    /// Writes the file again with these lines only: a new file beside it,
    /// put in its place when it is whole. A gateway killed in the middle
    /// of this leaves the old file as it was.
    ///
    /// On Windows this needs NTFS's POSIX rename semantics (Windows 10
    /// 1709 or later), which `std::fs::rename` asks for first: the new file
    /// is renamed over the old one while the old one is still open (and
    /// locked) here. A volume without them (FAT, exFAT) will not replace an
    /// open file: the rename fails, the old file stays the spool with
    /// everything in it, and writing it again is not tried until it has
    /// doubled. So a spool belongs on NTFS, as the node's own folders are.
    fn rewrite(&mut self, keep: &[Arc<[u8]>], untold: u64) {
        use std::io::Write;
        let beside = beside(&self.path);
        let made = (|| -> std::io::Result<(std::fs::File, u64)> {
            let Some(file) = spool_file(&beside)? else {
                return Err(std::io::ErrorKind::WouldBlock.into());
            };
            // Whatever a gateway killed in the middle of this left there.
            file.set_len(0)?;
            let mut bytes = 0;
            let mut out = std::io::BufWriter::with_capacity(64 * 1024, &file);
            let lost = (untold > 0).then(|| body_of(&Note::Lost { count: untold }));
            let lines = keep.iter().map(|line| &line[..]).chain(lost.as_deref());
            for line in lines {
                out.write_all(line)?;
                out.write_all(b"\n")?;
                bytes += line.len() as u64 + 1;
            }
            out.flush()?;
            drop(out);
            std::fs::rename(&beside, &self.path)?;
            Ok((file, bytes))
        })();
        match made {
            Ok((file, bytes)) => {
                self.file = file;
                self.bytes = bytes;
                self.again_at = 0;
            }
            // The old file is still the spool, with everything in it.
            Err(_) => {
                let _ = std::fs::remove_file(&beside);
                self.again_at = self.bytes.saturating_mul(2);
            }
        }
    }
}

/// What a note changes here until the hub has taken it.
enum Track {
    Nothing,
    Learned(String, Learned, Millis),
    Bind(ThreadId),
    /// The spool is kept for it.
    Kept,
}

/// Records as they are sent, without a copy of them being made first. It
/// is read back as [`Note::Usage`].
#[derive(Serialize)]
#[serde(tag = "note", rename_all = "snake_case")]
enum Lent<'a> {
    Usage { records: &'a [RequestRecord] },
}

fn body_of<T: Serialize>(note: &T) -> Vec<u8> {
    serde_json::to_vec(note).unwrap_or_else(|_| b"{}".to_vec())
}

/// A held note as the line it is sent as.
fn note_line(seq: u64, body: &[u8]) -> Vec<u8> {
    let mut line = format!("{{\"t\":\"note\",\"seq\":{seq},\"note\":").into_bytes();
    line.extend_from_slice(body);
    line.extend_from_slice(b"}\n");
    line
}

struct State {
    tokens: HashMap<String, Known>,
    /// Tokens the hub said it does not know, and until when that is taken
    /// to hold.
    unknown: HashMap<String, Instant>,
    accounts: Arc<[AccountView]>,
    bound: HashMap<ThreadId, String>,
    /// Notes the hub has not said it has, oldest first.
    held: VecDeque<Held>,
    held_weight: usize,
    next_seq: u64,
    /// The last note written on the connection there is now.
    sent: u64,
    dropped: u64,
    /// Of those dropped, how many the hub has not been told of.
    untold: u64,
    /// What answers showed about accounts, not yet taken by the hub: put
    /// back onto every copy of the accounts the hub pushes meanwhile.
    learned: Vec<(u64, String, Learned, Millis)>,
    /// Bindings made here that the hub has not yet taken, by thread: its
    /// word on those threads is older.
    binding: HashMap<ThreadId, u64>,
    waiting: HashMap<u64, Waiter>,
    next_id: u64,
    purged: Instant,
    /// How many held notes the spool is kept for, and how many bytes
    /// they are in it.
    spooled: usize,
    spooled_bytes: u64,
    /// Where the gateway listens, and the optional addresses it could not
    /// have: told to the hub after every welcome. None until it listens.
    listeners: Option<BoundListeners>,
    /// The hub connected now said [`LISTENING`] in its welcome.
    supports_listening: bool,
    /// The hub connected now said [`WAKE`] in its welcome.
    supports_wake: bool,
    /// Whoever waits in [`GatewayLink::withdraw_listeners`]: told once the
    /// hub answers [`WITHDRAWN`], let go of when the connection ends.
    withdrawing: Option<std::sync::mpsc::Sender<()>>,
}

struct Shared {
    settings: LinkSettings,
    spool: Option<Spool>,
    /// One life of this process.
    instance: String,
    state: Mutex<State>,
    out: mpsc::UnboundedSender<Out>,
    up: AtomicBool,
    stop: AtomicBool,
    welcomed: AtomicU64,
    asked: AtomicU64,
    not_known: AtomicU64,
    /// Why the hub last refused the hello.
    refusal: Mutex<Option<String>>,
    /// Told when the hub's first welcome has come.
    first: (Mutex<bool>, Condvar),
    /// Told of each copy of the accounts as it is taken
    /// ([`Accounts::on_copy`]), with the state locked, so in their order.
    on_copy: OnceLock<OnCopy>,
}

/// The gateway's end of the link. Dropping it ends the link.
pub struct GatewayLink {
    shared: Arc<Shared>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl GatewayLink {
    /// Makes the link and waits for the hub's welcome: the gateway starts
    /// with everything it needs, or does not start.
    pub fn connect(settings: LinkSettings) -> Result<GatewayLink, String> {
        if settings.path.as_os_str().is_empty() {
            return Err("the link has no path: name the hub's socket".into());
        }
        if settings.ask_ms == 0 || settings.ping_ms == 0 || settings.silent_ms <= settings.ping_ms {
            return Err(
                "the link's waits are out of order: `ask_ms` and `ping_ms` must be more than 0, and `silent_ms` more than `ping_ms`"
                    .into(),
            );
        }
        // What a gateway before this one had queued and the hub had not
        // taken, if it was given a file to keep it in.
        let (spool, left) = match &settings.spool {
            Some(path) => {
                let (spool, left) = Spool::open(path, settings.spool_tidy_bytes)?;
                (Some(spool), left)
            }
            None => (None, Vec::new()),
        };
        let (out, handed) = mpsc::unbounded_channel();
        let now = Instant::now();
        let since = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let shared = Arc::new(Shared {
            instance: format!("{}-{since:x}", std::process::id()),
            state: Mutex::new(State {
                tokens: HashMap::new(),
                unknown: HashMap::new(),
                accounts: Arc::from(Vec::new()),
                bound: HashMap::new(),
                held: VecDeque::new(),
                held_weight: 0,
                next_seq: 1,
                sent: 0,
                dropped: 0,
                untold: 0,
                learned: Vec::new(),
                binding: HashMap::new(),
                waiting: HashMap::new(),
                next_id: 1,
                purged: now,
                spooled: 0,
                spooled_bytes: 0,
                listeners: None,
                supports_listening: false,
                supports_wake: false,
                withdrawing: None,
            }),
            spool,
            out,
            up: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            welcomed: AtomicU64::new(0),
            asked: AtomicU64::new(0),
            not_known: AtomicU64::new(0),
            refusal: Mutex::new(None),
            first: (Mutex::new(false), Condvar::new()),
            on_copy: OnceLock::new(),
            settings,
        });
        shared.take_back(left);
        let for_thread = shared.clone();
        let thread = std::thread::Builder::new()
            .name("pill-gw-link".into())
            .spawn(move || run(for_thread, handed))
            .map_err(|e| format!("the link's thread did not start: {e}"))?;
        let link = GatewayLink {
            shared,
            thread: Mutex::new(Some(thread)),
        };

        let within = Duration::from_millis(link.shared.settings.start_ms);
        let (welcomed, told) = &link.shared.first;
        let guard = welcomed.lock().unwrap_or_else(|p| p.into_inner());
        let (guard, _) = told
            .wait_timeout_while(guard, within, |welcomed| !*welcomed)
            .unwrap_or_else(|p| p.into_inner());
        if !*guard {
            drop(guard);
            let path = link.shared.settings.path.display().to_string();
            link.stop();
            return Err(format!(
                "the hub did not welcome the gateway at {path} within {} ms",
                within.as_millis()
            ));
        }
        drop(guard);
        Ok(link)
    }

    /// The six things the gateway asks of a hub, asked over this link.
    pub fn hub(&self) -> Hub {
        Hub {
            threads: Arc::new(Asked(self.shared.clone())),
            accounts: Arc::new(Asked(self.shared.clone())),
            credentials: Arc::new(Asked(self.shared.clone())),
            secrets: Arc::new(Asked(self.shared.clone())),
            reports: Arc::new(Asked(self.shared.clone())),
            usage: Arc::new(Asked(self.shared.clone())),
        }
    }

    /// What the link says about itself.
    pub fn view(&self) -> LinkView {
        self.shared.view()
    }

    /// Something that gives the link's view, for whoever shows it.
    pub fn viewer(&self) -> Arc<dyn Fn() -> LinkView + Send + Sync> {
        let shared = self.shared.clone();
        Arc::new(move || shared.view())
    }

    /// Where the gateway listens now, and the optional addresses it could
    /// not have: told to the hub now, where the link is up and the hub
    /// says [`LISTENING`], and again after every welcome from here on, so
    /// a hub that started again since learns it at once.
    pub fn set_listeners(
        &self,
        addrs: Vec<std::net::SocketAddr>,
        failed_optional: Vec<crate::server::FailedListener>,
    ) {
        let bound = BoundListeners {
            addrs,
            failed_optional,
        };
        let mut state = self.shared.lock();
        state.listeners = Some(bound.clone());
        // Sent with the state held: a welcome that comes meanwhile sends it
        // itself, after this, never before with the old word.
        if self.shared.is_up() && state.supports_listening {
            let _ = self.shared.out.send(Out::Frame(ToHub::Listening {
                addrs: bound.addrs,
                failed_optional: bound.failed_optional,
            }));
        }
    }

    /// Says that the gateway listens nowhere any more, to the hub now and
    /// to any that welcomes it later, and waits until the hub has heard it,
    /// for at most this long. Called before a listener is let go of: once
    /// its port is free another program may take it, and a hub that has not
    /// heard would still send requests there. True when there is nobody
    /// left to tell: the hub heard, it is one that is never told where the
    /// gateway listens, or no hub is connected.
    ///
    /// The hub takes the frames of a connection in order, and closes what
    /// it must as it takes this one: so its answer to a ping sent right
    /// after says that it has. It answers whatever else it is behind with
    /// (records it has not taken yet, say).
    pub fn withdraw_listeners(&self, within: Duration) -> bool {
        let (heard, hears) = std::sync::mpsc::channel();
        {
            let mut state = self.shared.lock();
            state.listeners = Some(BoundListeners::default());
            if !self.shared.is_up() || !state.supports_listening {
                return true;
            }
            state.withdrawing = Some(heard);
            let _ = self.shared.out.send(Out::Frame(ToHub::Listening {
                addrs: Vec::new(),
                failed_optional: Vec::new(),
            }));
            let _ = self.shared.out.send(Out::Frame(ToHub::Ping { id: WITHDRAWN }));
        }
        // Let go of without an answer, the connection ended: the hub takes
        // a gateway whose connection ended to listen nowhere.
        !matches!(
            hears.recv_timeout(within),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout)
        )
    }

    /// Waits until the hub has taken everything held, for at most this
    /// long. Says whether it has.
    pub fn settle(&self, within: Duration) -> bool {
        let until = Instant::now() + within;
        loop {
            if self.shared.lock().held.is_empty() {
                return true;
            }
            if Instant::now() >= until || !self.shared.up.load(Ordering::Relaxed) {
                return false;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Ends the link.
    pub fn stop(&self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        let _ = self.shared.out.send(Out::Stop);
        let thread = self.thread.lock().unwrap_or_else(|p| p.into_inner()).take();
        if let Some(thread) = thread {
            let _ = thread.join();
        }
        // Whatever the hub took last is not left in the file.
        self.shared.clear_spool();
    }
}

impl Drop for GatewayLink {
    fn drop(&mut self) {
        self.stop();
    }
}

// ------------------------------------------------------------------- shared

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn is_up(&self) -> bool {
        self.up.load(Ordering::Relaxed)
    }

    fn view(&self) -> LinkView {
        let state = self.lock();
        LinkView {
            up: self.is_up(),
            welcomed: self.welcomed.load(Ordering::Relaxed),
            asked: self.asked.load(Ordering::Relaxed),
            held: state.held_weight,
            dropped: state.dropped,
            tokens: state.tokens.len(),
            not_known: self.not_known.load(Ordering::Relaxed),
            refused: self.refusal.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone(),
        }
    }

    /// The hub would not welcome this gateway: said once in the log each
    /// time it changes, and kept for the view. The link tries again later.
    fn refused(&self, reason: String) {
        let mut refusal = self.refusal.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if refusal.as_deref() != Some(reason.as_str()) {
            eprintln!("pill-gateway: the hub refused the link: {reason}");
        }
        *refusal = Some(reason);
    }

    fn ask_within(&self) -> Duration {
        Duration::from_millis(self.settings.ask_ms)
    }

    /// [`Shared::ask_within_of`], waiting as long as a credential may take.
    async fn ask_credential(&self, question: impl FnOnce(u64) -> ToHub) -> Option<Answer> {
        let within = Duration::from_millis(self.settings.credential_ms.max(self.settings.ask_ms));
        self.ask_within_of(question, within).await
    }

    /// Puts a question to the hub from a worker's loop. None: the link is
    /// down, or no answer came `within` that time.
    async fn ask_within_of(&self, question: impl FnOnce(u64) -> ToHub, within: Duration) -> Option<Answer> {
        if !self.is_up() {
            return None;
        }
        let (waiting, answered) = oneshot::channel();
        let id = self.wait_for(Waiter::Loop(waiting));
        self.asked.fetch_add(1, Ordering::Relaxed);
        let _ = self.out.send(Out::Frame(question(id)));
        match tokio::time::timeout(within, answered).await {
            Ok(Ok(answer)) => Some(answer),
            _ => {
                self.lock().waiting.remove(&id);
                None
            }
        }
    }

    /// The same from a plain thread, which waits where it stands.
    fn ask_from_a_thread(&self, question: impl FnOnce(u64) -> ToHub) -> Option<Answer> {
        if !self.is_up() {
            return None;
        }
        let (waiting, answered) = std::sync::mpsc::channel();
        let id = self.wait_for(Waiter::Thread(waiting));
        self.asked.fetch_add(1, Ordering::Relaxed);
        let _ = self.out.send(Out::Frame(question(id)));
        let answer = answered.recv_timeout(self.ask_within()).ok();
        if answer.is_none() {
            self.lock().waiting.remove(&id);
        }
        answer
    }

    fn wait_for(&self, waiter: Waiter) -> u64 {
        let mut state = self.lock();
        let id = state.next_id;
        state.next_id += 1;
        state.waiting.insert(id, waiter);
        id
    }

    fn answer(&self, id: u64, answer: Answer) {
        let waiter = self.lock().waiting.remove(&id);
        if let Some(waiter) = waiter {
            waiter.give(answer);
        }
    }

    /// Holds a note for the hub and has it sent. False: the queue is full,
    /// and the note was dropped and counted.
    fn note(&self, note: Note) -> bool {
        let (weight, body) = (note.weight(), body_of(&note));
        let track = match note {
            Note::Learned { account, what, at } => Track::Learned(account, what, at),
            _ => Track::Nothing,
        };
        self.note_made(weight, body, track)
    }

    /// The same, for a note already made into what is sent.
    fn note_made(&self, weight: usize, body: Vec<u8>, track: Track) -> bool {
        let held = {
            let mut state = self.lock();
            self.hold(&mut state, weight, body, track, false)
        };
        if held && self.is_up() {
            let _ = self.out.send(Out::Notes);
        }
        held
    }

    /// Holds records, or a count of records that are not coming, for the
    /// hub. With a spool they are put in the file first, so that they are
    /// still there if the gateway is killed before the hub has them. Called
    /// from the thread that writes records, never from a request.
    fn note_kept(&self, weight: usize, body: Vec<u8>) {
        let Some(spool) = &self.spool else {
            self.note_made(weight, body, Track::Nothing);
            return;
        };
        let mut file = spool.lock();
        let room = {
            let mut state = self.lock();
            let room = state.held_weight + weight <= self.settings.queue;
            if !room {
                state.dropped += weight as u64;
                state.untold += weight as u64;
            }
            room
        };
        if !room {
            // Dropped. The count is kept, so that it is still told if the
            // gateway is killed before the hub is back.
            file.add(&body_of(&Note::Lost {
                count: weight as u64,
            }));
            self.tidy(&mut file, spool.tidy_over);
            return;
        }
        file.add(&body);
        {
            let mut state = self.lock();
            self.hold(&mut state, weight, body, Track::Kept, true);
        }
        self.tidy(&mut file, spool.tidy_over);
        drop(file);
        if self.is_up() {
            let _ = self.out.send(Out::Notes);
        }
    }

    /// Takes back what an earlier gateway left in the spool: the records
    /// go on the queue for the hub, and the counts of what it dropped are
    /// added up to be told.
    fn take_back(&self, left: Vec<Vec<u8>>) {
        let mut state = self.lock();
        for line in left {
            match serde_json::from_slice::<Note>(&line) {
                Ok(Note::Usage { records }) => {
                    let weight = records.len().max(1);
                    self.hold(&mut state, weight, line, Track::Kept, true);
                }
                Ok(Note::Lost { count }) => {
                    state.dropped += count;
                    state.untold += count;
                }
                // A line cut short by the kill, or nothing this gateway
                // puts there.
                _ => {}
            }
        }
    }

    /// Tidies the spool. Called by the link's thread when it holds no
    /// lock: when the hub has said what it has, and at the end.
    fn clear_spool(&self) {
        if let Some(spool) = &self.spool {
            self.tidy(&mut spool.lock(), spool.tidy_over);
        }
    }

    /// Empties the spool if the hub has everything it was kept for. If it
    /// has not, and the file has grown big and is mostly what the hub has
    /// taken, writes it again with only what the hub has not. The file's
    /// lock is held by whoever calls: nothing is added meanwhile.
    fn tidy(&self, file: &mut SpoolFile, over: u64) {
        let state = self.lock();
        if state.spooled == 0 && state.untold == 0 {
            drop(state);
            file.empty();
            return;
        }
        // What has to stay: the notes held, and a line for the count of
        // what was dropped.
        let needed = state.spooled_bytes + 64;
        if file.bytes < over.max(file.again_at) || file.bytes < 2 * needed {
            return;
        }
        let keep: Vec<Arc<[u8]>> = state
            .held
            .iter()
            .filter(|held| held.spooled)
            .map(|held| held.body.clone())
            .collect();
        let untold = state.untold;
        drop(state);
        file.rewrite(&keep, untold);
    }

    /// Numbers a note and puts it on the queue. The note was made into its
    /// bytes before the lock was taken: nothing long is done here.
    fn hold(
        &self,
        state: &mut State,
        weight: usize,
        body: Vec<u8>,
        track: Track,
        whatever: bool,
    ) -> bool {
        if !whatever && state.held_weight + weight > self.settings.queue {
            state.dropped += weight as u64;
            state.untold += weight as u64;
            return false;
        }
        let seq = state.next_seq;
        state.next_seq += 1;
        let mut spooled = false;
        match track {
            Track::Learned(account, what, at) => state.learned.push((seq, account, what, at)),
            Track::Bind(thread) => drop(state.binding.insert(thread, seq)),
            Track::Kept => {
                spooled = true;
                state.spooled += 1;
                state.spooled_bytes += body.len() as u64 + 1;
            }
            Track::Nothing => {}
        }
        state.held.push_back(Held {
            seq,
            weight,
            body: body.into(),
            spooled,
        });
        state.held_weight += weight;
        true
    }

    /// Holds the count of what was dropped, for the hub to be told. The
    /// spool, which has the same count in it, is kept until the hub has it.
    fn hold_lost(&self, state: &mut State) {
        if state.untold > 0 {
            let count = std::mem::take(&mut state.untold);
            let body = body_of(&Note::Lost { count });
            self.hold(state, 1, body, Track::Kept, true);
        }
    }

    /// The next note not yet written on this connection.
    fn next_note(&self) -> Option<(u64, Arc<[u8]>)> {
        let mut state = self.lock();
        let sent = state.sent;
        let next = state.held.iter().find(|held| held.seq > sent)?;
        let (seq, body) = (next.seq, next.body.clone());
        state.sent = seq;
        Some((seq, body))
    }

    /// The hub has every note up to this one.
    fn acked(&self, state: &mut State, seq: u64) {
        while state.held.front().is_some_and(|held| held.seq <= seq) {
            if let Some(held) = state.held.pop_front() {
                state.held_weight -= held.weight;
                if held.spooled {
                    state.spooled = state.spooled.saturating_sub(1);
                    let bytes = held.body.len() as u64 + 1;
                    state.spooled_bytes = state.spooled_bytes.saturating_sub(bytes);
                }
            }
        }
        state.learned.retain(|(noted, ..)| *noted > seq);
        state.binding.retain(|_, noted| *noted > seq);
        // With room again, the hub is told what was dropped.
        if self.is_up() {
            self.hold_lost(state);
        }
    }

    /// Takes a copy of the accounts from the hub, with what was learned
    /// here since put back onto it: the hub's copy may be older than that.
    fn take_accounts(&self, state: &mut State, mut accounts: Vec<AccountView>) {
        for (_, name, what, at) in &state.learned {
            if let Some(account) = accounts.iter_mut().find(|a| &a.name == name) {
                crate::hub::learn(account, what, *at);
            }
        }
        state.accounts = accounts.into();
        if let Some(told) = self.on_copy.get() {
            told(&state.accounts);
        }
    }

    /// Takes the hub's word on one token. Gives what it now is.
    fn take_told(&self, state: &mut State, token: &str, told: Told) -> Whose {
        match &told.whose {
            Who::Thread { thread, .. } => {
                let seat = told.whose.seat().expect("it is a thread");
                state.unknown.remove(token);
                state
                    .tokens
                    .insert(token.to_owned(), Known::Thread(seat.clone()));
                // A binding made here that the hub has not taken yet is
                // newer than what the hub says.
                if !state.binding.contains_key(thread) {
                    match told.bound {
                        Some(account) => state.bound.insert(thread.clone(), account),
                        None => state.bound.remove(thread),
                    };
                }
                Whose::Thread(seat)
            }
            Who::Ended { thread } => {
                state.bound.remove(thread);
                state.tokens.insert(
                    token.to_owned(),
                    Known::Ended(thread.clone(), Instant::now()),
                );
                Whose::Ended(thread.clone())
            }
            // Just after a clean turn end: served a side request alone, and
            // never held, so the grace ends when the hub says it has.
            Who::SideGrace { thread, .. } => {
                let seat = told.whose.seat().expect("it is a thread's");
                state.tokens.remove(token);
                state.unknown.remove(token);
                if !state.binding.contains_key(thread) {
                    match told.bound {
                        Some(account) => state.bound.insert(thread.clone(), account),
                        None => state.bound.remove(thread),
                    };
                }
                Whose::SideGrace(seat)
            }
            // A thread between turns: refused now, and asked about again
            // next time. Never held as a refusal, so the request sent as
            // its turn opens, a moment later, is not refused for this one.
            Who::Closed { thread } => {
                state.tokens.remove(token);
                state.unknown.remove(token);
                Whose::Closed(thread.clone())
            }
            Who::Unknown => {
                state.tokens.remove(token);
                if state.unknown.len() >= UNKNOWN_MOST {
                    state.unknown.clear();
                }
                let until = Instant::now() + Duration::from_millis(self.settings.unknown_ms);
                state.unknown.insert(token.to_owned(), until);
                Whose::Unknown
            }
        }
    }

    /// A thread ended: its token stops working from now on.
    fn ended(&self, state: &mut State, thread: &ThreadId) {
        let now = Instant::now();
        for known in state.tokens.values_mut() {
            if matches!(known, Known::Thread(seat) if &seat.thread == thread) {
                *known = Known::Ended(thread.clone(), now);
            }
        }
        state.bound.remove(thread);
        state.binding.remove(thread);
        // Tokens of threads long ended are let go now and then.
        if now.duration_since(state.purged) > Duration::from_secs(60) {
            state.purged = now;
            state.tokens.retain(
                |_, known| !matches!(known, Known::Ended(_, at) if now.duration_since(*at) > ENDED_FOR),
            );
        }
    }

    /// What the hub says of a thread's token has changed. What was held of
    /// it is let go: the token is asked about when it is next seen. So is
    /// every token the hub did not know a moment ago, since one of them
    /// may be this thread's. The account the thread is on stays: that is
    /// the thread's, not the token's. An answer under way is not cut.
    fn again(&self, state: &mut State, thread: &ThreadId) {
        state.tokens.retain(|_, known| match known {
            Known::Thread(seat) => &seat.thread != thread,
            Known::Ended(ended, _) => ended != thread,
        });
        state.unknown.clear();
    }

    /// Puts a thread on an account: here at once, and told to the hub.
    fn bind(&self, binding: Binding) -> Result<(), Away> {
        // No binding is made that the hub would not hear of.
        if !self.is_up() {
            return Err(Away);
        }
        let thread = binding.thread.clone();
        let (account, body) = (binding.account.clone(), body_of(&Note::Bind { binding }));
        let mut guard = self.lock();
        let state = &mut *guard;
        if state.held_weight + 1 > self.settings.queue {
            return Err(Away);
        }
        let old = state.bound.insert(thread.clone(), account.clone());
        // Counted here at once, so that two new threads are not both sent
        // to an account for having none.
        let mut accounts = state.accounts.to_vec();
        for row in &mut accounts {
            if old.as_ref() == Some(&row.name) {
                row.threads = row.threads.saturating_sub(1);
            }
            if row.name == account {
                row.threads += 1;
            }
        }
        state.accounts = accounts.into();
        self.hold(state, 1, body, Track::Bind(thread), true);
        Ok(())
    }

    /// The first frame of a connection, and the tokens it names, in order.
    fn hello(&self) -> (ToHub, Vec<String>) {
        let state = self.lock();
        let tokens: Vec<String> = state
            .tokens
            .iter()
            .filter(|(_, known)| matches!(known, Known::Thread(_)))
            .map(|(token, _)| token.clone())
            .collect();
        let hello = ToHub::Hello {
            v: VERSION,
            min_version: Some(MIN_VERSION),
            max_version: Some(VERSION),
            features: FEATURES.iter().map(|feature| (*feature).to_owned()).collect(),
            instance: self.instance.clone(),
            tokens: tokens.iter().map(|token| Hidden::new(token)).collect(),
            bindings: state
                .bound
                .iter()
                .map(|(thread, account)| Bound {
                    thread: thread.clone(),
                    account: account.clone(),
                })
                .collect(),
        };
        (hello, tokens)
    }

    /// The hub's welcome: the link is up from here.
    fn welcome(
        &self,
        named: Vec<String>,
        accounts: Vec<AccountView>,
        tokens: Vec<Told>,
        acked: u64,
        features: &[String],
    ) -> Option<ToHub> {
        let mut guard = self.lock();
        let state = &mut *guard;
        state.supports_listening = features.iter().any(|feature| feature == LISTENING);
        state.supports_wake = features.iter().any(|feature| feature == WAKE);
        // Where it listens, told again to every hub that welcomes it: a hub
        // that started again since knows nothing of it.
        let listening = match state.supports_listening {
            true => state.listeners.clone().map(|bound| ToHub::Listening {
                addrs: bound.addrs,
                failed_optional: bound.failed_optional,
            }),
            false => None,
        };
        // What the hub took before the connection ended is not sent again,
        // and everything after it is.
        self.acked(state, acked);
        state.sent = acked;
        // Its word on every token held: a thread that ended meanwhile is
        // refused from now on. A hub that answers for fewer than it was
        // asked about has said nothing of the rest.
        for (token, told) in named.iter().zip(tokens) {
            self.take_told(state, token, told);
        }
        self.take_accounts(state, accounts);
        self.up.store(true, Ordering::Relaxed);
        self.welcomed.fetch_add(1, Ordering::Relaxed);
        self.hold_lost(state);
        drop(guard);
        let (welcomed, told) = &self.first;
        *welcomed.lock().unwrap_or_else(|p| p.into_inner()) = true;
        told.notify_all();
        listening
    }

    /// The connection ended. Whoever waits for an answer is told there is
    /// none.
    fn down(&self) {
        self.up.store(false, Ordering::Relaxed);
        let mut state = self.lock();
        state.supports_listening = false;
        state.supports_wake = false;
        state.withdrawing = None;
        let waiting: Vec<Waiter> = state.waiting.drain().map(|(_, w)| w).collect();
        drop(state);
        drop(waiting);
    }
}

// --------------------------------------------------------------- the thread

fn run(shared: Arc<Shared>, mut handed: mpsc::UnboundedReceiver<Out>) {
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return;
    };
    runtime.block_on(async {
        let mut wait = RETRY_FIRST;
        while !shared.stop.load(Ordering::Relaxed) {
            #[cfg(unix)]
            let connecting = async {
                UnixStream::connect(&shared.settings.path)
                    .await
                    .map(UnixStream::into_split)
            };
            #[cfg(windows)]
            let connecting = async {
                open_pipe(&shared.settings.path, shared.ask_within())
                    .await
                    .map(tokio::io::split)
            };
            if let Ok(Ok((read, write))) =
                tokio::time::timeout(shared.ask_within(), connecting).await
            {
                if connection(&shared, read, write, &mut handed).await {
                    wait = RETRY_FIRST;
                }
                shared.down();
            }
            // What was asked while there was no connection is not kept:
            // whoever asked has been told the hub is away.
            let mut stop = false;
            while let Ok(out) = handed.try_recv() {
                stop |= matches!(out, Out::Stop);
            }
            // A moment before the next try, cut short only by being told
            // to stop.
            let again = tokio::time::sleep(wait);
            tokio::pin!(again);
            while !stop {
                tokio::select! {
                    _ = &mut again => break,
                    out = handed.recv() => stop = matches!(out, None | Some(Out::Stop)),
                }
            }
            if stop || shared.stop.load(Ordering::Relaxed) {
                break;
            }
            wait = (wait * 2).min(RETRY_MOST);
        }
    });
}

/// Opens the hub's pipe, named in the file at `path`. A pipe whose every
/// instance is taken is tried again a moment later, until the time given
/// ends (the caller's timeout cuts it short).
#[cfg(windows)]
async fn open_pipe(
    path: &std::path::Path,
    within: Duration,
) -> std::io::Result<tokio::net::windows::named_pipe::NamedPipeClient> {
    use windows_sys::Win32::Foundation::ERROR_PIPE_BUSY;
    let name = super::windows::read_pipe_name(path)?;
    let until = Instant::now() + within;
    let pipe = loop {
        match tokio::net::windows::named_pipe::ClientOptions::new().open(&name) {
            Err(e)
                if e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) && Instant::now() < until =>
            {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            opened => break opened?,
        }
    };
    // Nothing is written (the hello carries every token held) to a pipe
    // that is not this user's alone: a hub that ended leaves its name
    // free, and the file naming it, for another account to take.
    if let Err(why) = super::windows::check_server(&pipe) {
        eprintln!("pill-gateway: refused the pipe {name}: {why}");
        return Err(why);
    }
    Ok(pipe)
}

/// One connection, from its first frame to its end. Says whether the hub
/// welcomed it.
async fn connection<R, W>(
    shared: &Arc<Shared>,
    read: R,
    mut write: W,
    handed: &mut mpsc::UnboundedReceiver<Out>,
) -> bool
where
    R: AsyncRead + Unpin + Send + 'static,
    W: AsyncWrite + Unpin,
{
    let within = shared.ask_within();
    let (line_tx, mut lines) = mpsc::channel(64);
    let reader = tokio::spawn(read_lines(read, line_tx));
    let _reader = AbortOnDrop(reader);

    // Says what it holds, and waits for the hub's word on it.
    let (hello, named) = shared.hello();
    if !write_line(&mut write, &line_of(&hello), within).await {
        return false;
    }
    // What the hub tells before its welcome (a thread ended, a binding it
    // made) happened after it looked at what this end holds: it is taken
    // after the welcome, in the order it came. But for the accounts: a copy
    // sent before the welcome is older than the one in it.
    let welcome_by = tokio::time::Instant::now() + within;
    let mut early: Vec<Vec<u8>> = Vec::new();
    let listening;
    loop {
        let Ok(Some(line)) = tokio::time::timeout_at(welcome_by, lines.recv()).await else {
            return false;
        };
        match serde_json::from_slice(&line) {
            Ok(ToGateway::Welcome {
                v,
                features,
                accounts,
                tokens,
                acked,
            }) => {
                // The hub picks from the range the hello gave; one outside
                // it is a hub this gateway cannot follow.
                if !(MIN_VERSION..=VERSION).contains(&v) {
                    shared.refused(format!(
                        "the hub chose version {v} of the link; this gateway speaks {MIN_VERSION}-{VERSION}"
                    ));
                    return false;
                }
                listening = shared.welcome(named, accounts, tokens, acked, &features);
                shared.clear_spool();
                break;
            }
            Ok(ToGateway::Accounts { .. }) => {}
            Ok(ToGateway::Refused { reason }) => {
                shared.refused(reason);
                return false;
            }
            _ if early.len() < EARLY_MOST => early.push(line),
            _ => return false,
        }
    }
    if let Some(frame) = listening {
        if !write_line(&mut write, &line_of(&frame), within).await {
            return true;
        }
    }
    for line in early {
        if let Some(frame) = take(shared, &line) {
            if !write_line(&mut write, &line_of(&frame), within).await {
                return true;
            }
        }
    }

    let ping_every = Duration::from_millis(shared.settings.ping_ms);
    let silent = Duration::from_millis(shared.settings.silent_ms);
    let mut heard = Instant::now();
    let mut ping_at = tokio::time::Instant::now() + ping_every;
    let mut pings = 0u64;
    loop {
        // What is held and not yet written on this connection goes first.
        while let Some((seq, body)) = shared.next_note() {
            if !write_line(&mut write, &note_line(seq, &body), within).await {
                return true;
            }
        }
        let reply = tokio::select! {
            line = lines.recv() => match line {
                None => return true,
                Some(line) => {
                    heard = Instant::now();
                    take(shared, &line)
                }
            },
            out = handed.recv() => match out {
                None | Some(Out::Stop) => return true,
                Some(Out::Frame(frame)) => Some(frame),
                Some(Out::Notes) => None,
            },
            _ = tokio::time::sleep_until(ping_at) => {
                if heard.elapsed() >= silent {
                    return true;
                }
                ping_at += ping_every;
                pings += 1;
                Some(ToHub::Ping { id: pings })
            }
        };
        if let Some(frame) = reply {
            if !write_line(&mut write, &line_of(&frame), within).await {
                return true;
            }
        }
    }
}

struct AbortOnDrop(tokio::task::JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Takes one frame from the hub. Gives what is to be said back, if
/// anything.
fn take(shared: &Arc<Shared>, line: &[u8]) -> Option<ToHub> {
    let frame = match serde_json::from_slice::<ToGateway>(line) {
        Ok(frame) => frame,
        Err(_) => ToGateway::Other,
    };
    match frame {
        ToGateway::Told { id, told } => shared.answer(id, Answer::Told(told)),
        ToGateway::Credential {
            id,
            credential,
            error,
        } => {
            let answer = credential.ok_or_else(|| {
                error.unwrap_or(WireError {
                    sign_in: false,
                    why: "the hub gave no credential and no reason".into(),
                })
            });
            shared.answer(id, Answer::Credential(answer));
        }
        ToGateway::Secret { id, value } => shared.answer(id, Answer::Secret(value)),
        ToGateway::Ack { seq } => {
            // Telling what was dropped may make a note of its own: the
            // loop sends whatever is held when it comes round.
            {
                let mut state = shared.lock();
                shared.acked(&mut state, seq);
            }
            shared.clear_spool();
        }
        ToGateway::Accounts { accounts } => {
            let mut state = shared.lock();
            shared.take_accounts(&mut state, accounts);
        }
        ToGateway::Ended { thread } => {
            let mut state = shared.lock();
            shared.ended(&mut state, &thread);
        }
        ToGateway::Bound { thread, account } => {
            let mut state = shared.lock();
            // Unless a binding made here is on its way to the hub: that
            // one is the newer.
            if !state.binding.contains_key(&thread) {
                state.bound.insert(thread, account);
            }
        }
        ToGateway::Again { thread } => {
            let mut state = shared.lock();
            shared.again(&mut state, &thread);
        }
        ToGateway::Ping { id } => return Some(ToHub::Pong { id }),
        ToGateway::Pong { id: WITHDRAWN } => {
            if let Some(waiting) = shared.lock().withdrawing.take() {
                let _ = waiting.send(());
            }
        }
        ToGateway::Pong { .. } | ToGateway::Welcome { .. } | ToGateway::Refused { .. } => {}
        ToGateway::NotKnown { .. } => {}
        ToGateway::Other => {
            // A frame of a kind not known here: said so, and on it goes.
            shared.not_known.fetch_add(1, Ordering::Relaxed);
            let (kind, id) = kind_of(line);
            return Some(ToHub::NotKnown { kind, id });
        }
    }
    None
}

// ---------------------------------------------------------------- the six

/// The six traits, asked over the link.
struct Asked(Arc<Shared>);

impl Threads for Asked {
    fn whose<'a>(&'a self, token: &'a str) -> Fut<'a, Whose> {
        let shared = &self.0;
        // From memory, where the token has been seen.
        let known = {
            let state = shared.lock();
            match state.tokens.get(token) {
                Some(Known::Thread(seat)) => Some(Whose::Thread(seat.clone())),
                Some(Known::Ended(thread, _)) => Some(Whose::Ended(thread.clone())),
                None => match state.unknown.get(token) {
                    Some(until) if Instant::now() < *until => Some(Whose::Unknown),
                    _ => None,
                },
            }
        };
        if let Some(known) = known {
            return Box::pin(std::future::ready(known));
        }
        // The first sight of it: one question, whose answer says the
        // thread's account too.
        Box::pin(self.asked(token, false, shared.ask_within()))
    }

    fn woken<'a>(&'a self, token: &'a str, said: Whose) -> Fut<'a, Whose> {
        // A hub from before it would only say the same again.
        if !self.0.lock().supports_wake {
            return Box::pin(std::future::ready(said));
        }
        // The hub waits first, and has its usual time to answer after.
        Box::pin(self.asked(token, true, self.0.ask_within() + WAKE_WAIT))
    }
}

impl Asked {
    /// The hub's word on a token, taken into what is held here.
    async fn asked(&self, token: &str, wake: bool, within: Duration) -> Whose {
        let shared = &self.0;
        let question = |id| ToHub::Whose {
            id,
            token: Hidden::new(token),
            wake,
        };
        match shared.ask_within_of(question, within).await {
            Some(Answer::Told(told)) => {
                let mut state = shared.lock();
                shared.take_told(&mut state, token, told)
            }
            _ => Whose::Away,
        }
    }
}

impl Accounts for Asked {
    fn copy<'a>(&'a self) -> Fut<'a, Arc<[AccountView]>> {
        let copy = self.0.lock().accounts.clone();
        Box::pin(std::future::ready(copy))
    }

    fn bound<'a>(&'a self, thread: &'a ThreadId) -> Fut<'a, Option<String>> {
        let bound = self.0.lock().bound.get(thread).cloned();
        Box::pin(std::future::ready(bound))
    }

    fn bind<'a>(&'a self, binding: Binding) -> Fut<'a, Result<(), Away>> {
        let done = self.0.bind(binding);
        if done.is_ok() {
            let _ = self.0.out.send(Out::Notes);
        }
        Box::pin(std::future::ready(done))
    }

    fn learned<'a>(&'a self, account: &'a str, what: Learned, at: Millis) -> Fut<'a, ()> {
        let shared = &self.0;
        {
            // Here at once: the next request must see it.
            let mut state = shared.lock();
            let mut accounts = state.accounts.to_vec();
            if let Some(row) = accounts.iter_mut().find(|a| a.name == account) {
                crate::hub::learn(row, &what, at);
            }
            state.accounts = accounts.into();
        }
        shared.note(Note::Learned {
            account: account.to_owned(),
            what,
            at,
        });
        Box::pin(std::future::ready(()))
    }

    fn on_copy(&self, told: OnCopy) {
        // One gateway to a link, which says so once, as it starts.
        let _ = self.0.on_copy.set(told);
    }
}

const AWAY: &str = "the hub cannot be asked for it now";

impl Credentials for Asked {
    fn current<'a>(
        &'a self,
        account: &'a AccountView,
    ) -> Fut<'a, Result<Credential, CredentialError>> {
        Box::pin(self.credential(account, None))
    }

    fn refresh<'a>(
        &'a self,
        account: &'a AccountView,
        stale: &'a Credential,
    ) -> Fut<'a, Result<Credential, CredentialError>> {
        Box::pin(self.credential(account, Some(stale.version)))
    }
}

impl Asked {
    async fn credential(
        &self,
        account: &AccountView,
        stale: Option<u64>,
    ) -> Result<Credential, CredentialError> {
        let question = |id| ToHub::Credential {
            id,
            account: account.name.clone(),
            stale,
            address: Some(account.address.clone()),
        };
        match self.0.ask_credential(question).await {
            Some(Answer::Credential(Ok(credential))) => Ok(credential.credential()),
            Some(Answer::Credential(Err(error))) => Err(error.error()),
            _ => Err(CredentialError::Later(AWAY.into())),
        }
    }
}

impl Secrets for Asked {
    /// Asked from the thread that calls, which waits for the answer: for
    /// the start of the program, not for a request.
    fn get(&self, name: &str) -> Option<Secret> {
        let question = |id| ToHub::Secret {
            id,
            name: name.to_owned(),
        };
        match self.0.ask_from_a_thread(question) {
            Some(Answer::Secret(Some(value))) => Some(Secret::new(value.expose())),
            _ => None,
        }
    }
}

impl Reports for Asked {
    fn model_state(&self, model: &str, state: &ModelState) {
        self.0.note(Note::State {
            model: model.to_owned(),
            state: state.clone(),
        });
    }

    fn arriving(&self, so_far: &Arriving) {
        // Said only while the hub is there to hear it: by the time it is
        // back, a later one says more.
        if self.0.is_up() {
            let so_far = so_far.clone();
            let _ = self.0.out.send(Out::Frame(ToHub::Arriving { so_far }));
        }
    }

    fn worker_replaced(&self, worker: usize, stuck_for_ms: u64) {
        self.0.note(Note::Replaced {
            worker,
            stuck_for_ms,
        });
    }

    fn quota_stale(&self, account: &str) {
        // Not worth holding while the hub is away: it reads every account
        // again on its own clock.
        if self.0.is_up() {
            self.0.note(Note::QuotaStale {
                account: account.to_owned(),
            });
        }
    }
}

impl Usage for Asked {
    fn write(&self, batch: &[RequestRecord]) {
        let body = body_of(&Lent::Usage { records: batch });
        self.0.note_kept(batch.len().max(1), body);
    }

    fn lost(&self, count: u64) {
        // In the file first, as the records are. It is told to the hub
        // with whatever else was dropped.
        let spool = self.0.spool.as_ref();
        let mut file = spool.map(Spool::lock);
        if let Some(file) = &mut file {
            file.add(&body_of(&Note::Lost { count }));
        }
        {
            let mut state = self.0.lock();
            state.untold += count;
            if self.0.is_up() {
                self.0.hold_lost(&mut state);
                let _ = self.0.out.send(Out::Notes);
            }
        }
        if let (Some(spool), Some(file)) = (spool, &mut file) {
            self.0.tidy(file, spool.tidy_over);
        }
    }
}

#[cfg(all(test, windows))]
mod windows_spool_tests {
    use super::*;

    /// NTFS: the spool's lock is held through a rewrite (the new file is
    /// taken before it is put in place), nothing is left beside it, and a
    /// spool emptied is written from its start again.
    #[test]
    fn a_rewritten_spool_stays_taken_and_leaves_nothing_beside_it() {
        let dir = std::env::temp_dir().join(format!("pill-gw-spool-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("spool");
        let _ = std::fs::remove_file(&path);
        let (spool, left) = Spool::open(&path, 1 << 20).unwrap();
        assert!(left.is_empty());
        assert!(
            Spool::open(&path, 1 << 20).is_err(),
            "a second gateway is refused"
        );
        {
            let mut file = spool.lock();
            file.add(b"one");
            file.add(b"two");
            let keep: Vec<Arc<[u8]>> = vec![Arc::from(&b"two"[..])];
            file.rewrite(&keep, 0);
            assert_eq!(file.bytes, 4, "the rewrite took the spool's place");
            file.add(b"three");
        }
        assert!(!beside(&path).exists(), "nothing is left beside the spool");
        assert!(
            Spool::open(&path, 1 << 20).is_err(),
            "still taken after the rewrite"
        );
        {
            let mut file = spool.lock();
            file.empty();
            file.add(b"four");
        }
        drop(spool);
        let (again, left) = Spool::open(&path, 1 << 20).unwrap();
        assert_eq!(left, vec![b"four".to_vec()]);
        drop(again);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Review 1 P2-1: the gateway writes nothing to a pipe at the link's
    /// name that is not this user's alone. One made with the default DACL
    /// (which lets SYSTEM and the Administrators in) is refused before the
    /// hello; one made as the hub makes it is opened.
    #[test]
    fn a_pipe_at_the_links_name_that_is_not_this_users_alone_is_refused() {
        use crate::link::windows::{pipe_name, write_private, OwnerOnly};
        use tokio::net::windows::named_pipe::ServerOptions;
        use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
        let dir = std::env::temp_dir().join(format!("pill-gw-pipe-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("hub.link");
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let name = pipe_name().unwrap();
            let _theirs = ServerOptions::new()
                .first_pipe_instance(true)
                .create(&name)
                .unwrap();
            write_private(&path, &name).unwrap();
            let refused = open_pipe(&path, Duration::from_secs(1)).await.unwrap_err();
            assert_eq!(
                refused.kind(),
                std::io::ErrorKind::PermissionDenied,
                "{refused}"
            );

            let name = pipe_name().unwrap();
            let owner_only = OwnerOnly::new().unwrap();
            let mut attributes = owner_only.attributes();
            // SAFETY: the attributes and their descriptor live for the call.
            let _hubs = unsafe {
                ServerOptions::new()
                    .first_pipe_instance(true)
                    .reject_remote_clients(true)
                    .create_with_security_attributes_raw(
                        &name,
                        (&mut attributes as *mut SECURITY_ATTRIBUTES).cast(),
                    )
            }
            .unwrap();
            write_private(&path, &name).unwrap();
            open_pipe(&path, Duration::from_secs(1)).await.unwrap();
        });
        let _ = std::fs::remove_dir_all(&dir);
    }
}
