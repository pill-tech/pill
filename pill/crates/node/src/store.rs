//! What the node keeps on disk.
//!
//! The engine is not the durable copy of anything: it writes about once a
//! second, and a crash inside that second loses the write. So everything the
//! node has given a sequence number is written here first and stays until the
//! hub acknowledges it. The node also keeps its own row for every thread, so
//! a thread the engine lost in a crash can be put back.
//!
//! One SQLite file in write-ahead mode. A commit survives the node being
//! killed. It is not flushed to the disk on every commit, so a power cut can
//! lose the last moment; the hub's copy is the one that counts.
//!
//! A thread's token for model requests is in its row while the thread has a
//! turn to run, so a turn can be put back after a crash. The file can be
//! read by the node's own user only, and the token is taken out of the row
//! once the turn is done.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::Mutex;

use pill_proto::{ThreadId, TurnId};
use pill_proto::wire::{AskBefore, TOOL_CATALOG_MISSING, ToolSpec, tool_catalog_hash};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};

/// What memory alone says of a thread's parent
/// ([`Store::thread_parent_cached`]). Three answers, so that nothing being
/// known of a thread is never taken for its having no parent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CachedParent {
    /// Nothing is noted of the thread: only its row can tell.
    Unknown,
    /// The thread's row names no parent.
    None,
    /// The parent the thread's row names.
    Some(ThreadId),
}

/// What a thread's row says of its parent ([`Store::thread_parent_lookup`]).
/// Three answers, so that a row not here is never taken for one that names no
/// parent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ThreadParent {
    /// No row of the thread is here.
    Missing,
    /// The thread's row names no parent.
    None,
    /// The parent the thread's row names.
    Some(ThreadId),
}

pub struct Store {
    /// A second connection to the same file, read-only, for the reads that
    /// walk every thread's row (or every session's): a reader of a file in
    /// write-ahead mode never waits on its writer, so a slow walk here never
    /// holds up a write, or a look at one thread, on `db`. None where it
    /// could not be opened, or the file is not in write-ahead mode (then
    /// `db` does them, as before).
    ///
    /// Declared before `db`, as fields are dropped in the order declared:
    /// this one closes first and lets go of the file, so `db`, closing last,
    /// folds the write-ahead log back into the file and removes it.
    scan_db: Option<Mutex<Connection>>,
    db: Mutex<Connection>,
    /// Who waits for `db` now.
    #[cfg(test)]
    pub(crate) waiting: crate::held_store::Waiting,
    /// Every list of tools this run kept, or named a thread's by: the
    /// tidying never lets one go, as the order that names it may not have
    /// come yet (a list arrives before the order that names it).
    touched: Mutex<HashSet<String>>,
    /// The folder each thread works in, as its row names it: written once
    /// when the row is made and never changed after, so a job's or a read's
    /// look at it never waits for `db` once it is here. Filled while `db`
    /// is held (a row made, or read whole), and emptied of a thread while
    /// `db` is held, after its row is gone: what is here is never a thread
    /// forgotten. Taken only while `db` is held or alone, never `db` while
    /// this is held.
    folders: std::sync::RwLock<HashMap<ThreadId, String>>,
    /// The parent each thread's row names (`None`: the row names none), so
    /// whether a thread is under an Isolated VM can be told without waiting
    /// for `db`. A thread not in here is one nothing is known of, never one
    /// with no parent ([`CachedParent::Unknown`]).
    ///
    /// Kept as `folders` is: written only while `db` is held, from a row just
    /// made or read there (never from `scan`, whose read may be older than
    /// the last write), and emptied of a thread forgotten, or that a look by
    /// its id ([`Store::thread_parent`], [`Store::thread`]) finds not here or
    /// not readable. A look by its chat ([`Store::thread_of_chat`]) only notes
    /// what it reads: finding nothing, it has no thread to name. A row's parent is written once, as the row is
    /// made: no statement changes it after. One that ever does must change or
    /// remove the thread's entry here too, before it lets go of `db`, or a
    /// job could run on the machine under a thread kept in a VM.
    parents: std::sync::RwLock<HashMap<ThreadId, Option<ThreadId>>>,
    /// Counts the writes of pieces to the spool: a writer that read it
    /// before its last read of the spool and sees it unchanged knows no
    /// piece was kept since, and need not read again. Starts at 1, so a
    /// writer starting from 0 reads once.
    spool_rev: std::sync::atomic::AtomicU64,
    /// The lists of tools held under a hash that this binary would hold
    /// the same under it, were the hub to send them again: each one it kept
    /// this run, and each one from before whose list, as this binary reads
    /// it, has that hash. Only these are named in the hello.
    verified: Mutex<HashSet<String>>,
    /// Whether a thread's row is left without its list, which is then read
    /// through the list it names ([`Store::allow_contract`]).
    contract: (Mutex<bool>, std::sync::Condvar),
    /// The threads, each with the hash it names, whose list could not be
    /// served ([`Store::tools`]): said once in the log, not on every read.
    unserved: Mutex<HashSet<(String, Option<String>)>>,
    /// The file's own path: the free space beside it is looked at before
    /// it is rewritten whole ([`Store::enable_incremental_vacuum`]).
    path: std::path::PathBuf,
    /// When (epoch ms) the change-over last failed this run; 0: it has not.
    /// Not tried again within [`VACUUM_RETRY_MS`] (and the same is kept in
    /// the file, for the next run).
    vacuum_failed_at: std::sync::atomic::AtomicI64,
    /// Whether a change-over put off (too much to rewrite, too little room)
    /// was said in the log this run: said once, then only at debug.
    warned_vacuum_skip: std::sync::atomic::AtomicBool,
    /// Whether the start's tidying of the file is through
    /// ([`Store::mark_tidy_done`]): the retention sweep changes the file
    /// over only then, never while the tidying writes.
    tidy_done: std::sync::atomic::AtomicBool,
    /// How many hub welcomes this run has taken ([`Store::welcome`]): an
    /// acknowledgement of an earlier session's, written after the welcome
    /// of a later one, is not written ([`Store::ack_since`]).
    welcomes: std::sync::atomic::AtomicU64,
    /// When (epoch ms) acknowledged pieces were last let go
    /// ([`Store::prune_acked`]); 0: not yet this run.
    acked_pruned_at: std::sync::atomic::AtomicI64,
    /// Since when (epoch ms) no hub has welcomed this node, until the next
    /// [`Store::welcome`]; 0 while one has. The keep of acknowledged pieces
    /// by age stands still over it ([`Store::prune_clock`]): a hub put back
    /// to an earlier copy of its record while it was away (`pill-watchdog`
    /// restoring one after a trial that failed, then holding without a hub)
    /// still finds what it lost kept here when it is back.
    ///
    /// The line's first loss ([`Store::line_lost`]) is written to `meta`
    /// ([`LINE_DOWN_AT_KEY`]) and taken out by the welcome's own write, so
    /// it outlives a restart of the node while no hub is there. At the
    /// open ([`line_down_seed`]): that time where it is written; else, a
    /// node that stopped without saying so (killed, or crashed, while it
    /// held the line) counts from the last acknowledgement it took, the
    /// latest the line is known to have stood; else from the open itself.
    /// What a node stopped with, between its last acknowledgement and its
    /// stop, is all it does not count; an outage longer than the keep that
    /// began with an unannounced stop and a clock put back can still let
    /// pieces go.
    line_down_at: std::sync::atomic::AtomicI64,
    /// Whether [`Store::line_down_at`] is written to `meta` already: the
    /// line's loss is written once per outage, not at every reconnect.
    line_down_kept: std::sync::atomic::AtomicBool,
    /// The tools keys each thread holds or held this run
    /// ([`Store::tools_key`]), to be kept out of what the node says of it.
    held_keys: crate::tool_keys::HeldKeys,
}

/// The `meta` key the time the node's line to the hub was lost is kept
/// under, until a hub welcomes it again ([`Store::line_lost`]).
const LINE_DOWN_AT_KEY: &str = "line_down_at";

/// Since when (epoch ms) no hub has welcomed a node whose store opens now
/// at `open_ms` ([`Store::line_down_at`]), and whether that is the time
/// written in `meta`.
fn line_down_seed(db: &Connection, open_ms: i64) -> rusqlite::Result<(i64, bool)> {
    let open_ms = open_ms.max(1);
    let kept: Option<String> = db.query_row("SELECT value FROM meta WHERE key = ?1", [LINE_DOWN_AT_KEY], |row| row.get(0)).optional()?;
    if let Some(at) = kept.and_then(|value| value.parse::<i64>().ok()).filter(|at| *at > 0) {
        return Ok((at, true));
    }
    let last_acked: Option<i64> = db.query_row("SELECT MAX(acked_at) FROM spool WHERE acked_at IS NOT NULL", [], |row| row.get(0))?;
    Ok((last_acked.filter(|at| *at > 0).map_or(open_ms, |at| at.min(open_ms)), false))
}

/// How long, and how many, pieces the hub acknowledged are kept for: a hub
/// put back to an earlier copy of its record within this is sent the pieces
/// it lost again ([`Store::welcome`]). Beyond any of them, the oldest
/// acknowledged go first; a piece still waiting is never let go here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpoolKeep {
    /// Acknowledged longer ago than this: let go.
    pub keep_ms: i64,
    /// At most this many acknowledged pieces, across every thread.
    pub max_rows: i64,
    /// At most this many bytes of acknowledged frames, across every thread.
    pub max_bytes: i64,
}

/// Ten minutes, 50,000 pieces, 50 MB: longer than a hub's probation after a
/// change, and a bounded part of the node's file whatever the traffic.
pub const SPOOL_ACKED_KEEP: SpoolKeep = SpoolKeep { keep_ms: 10 * 60 * 1000, max_rows: 50_000, max_bytes: 50 * 1024 * 1024 };

/// Acknowledged pieces are let go at most this often as acknowledgements
/// are written ([`Store::ack`]); the retention sweep and each welcome let
/// them go too.
const SPOOL_PRUNE_EVERY_MS: i64 = 30_000;

/// The most acknowledged pieces let go in one write: a burst past the
/// bounds goes a batch at a time, the store never held long for it.
const PRUNE_ACKED_BATCH: usize = 1_000;

/// The most of the acknowledged pieces' bytes let go in one write (at
/// least one piece, however large): a batch of large frames frees their
/// pages within it, the store held all the while (as [`BLANK_BYTES`]).
const PRUNE_ACKED_BYTES: i64 = 2 * 1024 * 1024;

/// What one write of [`Store::prune_acked_in`] let go.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Pruned {
    /// Pieces let go.
    rows: usize,
    /// It stopped at its batch's rows or bytes: more may be left to go.
    more: bool,
}

/// What a hub's welcome came to ([`Store::welcome`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Welcomed {
    /// This welcome's number: acknowledgements of the session it opens are
    /// written with it ([`Store::ack_since`]).
    pub epoch: u64,
    /// The threads the hub said it holds less of than it had acknowledged.
    pub rolled_back: Vec<RolledBack>,
}

/// A thread whose hub holds fewer of its pieces than it acknowledged: put
/// back to an earlier copy of its record. What it lost is sent again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RolledBack {
    pub thread: ThreadId,
    /// The last piece the hub now holds.
    pub hub_has: u64,
    /// The last piece it had acknowledged before.
    pub acked_was: u64,
    /// Pieces it acknowledged and lost, kept here and following on from
    /// `hub_has` with no gap: waiting again. None: nothing of the thread
    /// changed, its acknowledged mark included.
    pub replayed: u64,
    /// Pieces past `acked_was` not acknowledged yet: waiting behind those.
    pub pending: u64,
    /// The pieces it lost that are no longer kept here (let go past
    /// [`SPOOL_ACKED_KEEP`], or by a binary from before): first and last
    /// of each run, in order. The hub is left without them, and a kept
    /// piece past the first of them stays acknowledged.
    pub missing: Vec<(u64, u64)>,
}

/// What [`Store::tidy`] came to: each step on its own, `None` where it
/// failed (it is tried again at the next start).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tidied {
    /// Done frames blanked.
    pub blanked: Option<usize>,
    /// Lists of tools let go.
    pub forgotten: Option<usize>,
    /// Prompts of turns over and steers arrived blanked.
    pub prompts_blanked: Option<usize>,
}

/// The node's own row for a thread.
#[derive(Clone, Debug)]
pub struct ThreadRow {
    pub thread: ThreadId,
    /// The engine's id for it.
    pub chat: String,
    pub title: String,
    pub harness: String,
    pub model: Option<String>,
    pub folder: String,
    /// The thread that started it, when it is a helper.
    pub parent: Option<ThreadId>,
    /// The thread's token for model requests.
    pub token: Option<String>,
    /// Where the merge of the engine's two streams stands, as JSON.
    pub merge: String,
    pub quiet_after_ms: Option<u64>,
    pub created_at: i64,
    /// What its harness asks before doing.
    pub ask_before: AskBefore,
    /// The effort its last turn asked of the model (`StartTurn::effort`):
    /// what each run of its harness is told. None: the model's own default.
    pub effort: Option<String>,
    /// How its last turn was signed in (its harness's own account, or the
    /// gateway): what every run of its harness is prepared for, whoever
    /// starts it (B126). None: not known yet, which runs through the
    /// gateway.
    pub run_auth: Option<crate::grants::RunAuth>,
}

/// What the node walks of every thread as it starts, before it connects:
/// its id, engine chat and parent alone, all stored before its list of
/// tools ([`Store::startup_threads`]). A thread's whole row is read only on
/// demand: for a thread the engine lost ([`crate::drive::put_back`]), and
/// for one that is to be followed ([`crate::threads::ensure`]), which looks
/// only at whether the row is there as it is called (its primary key's
/// index alone, [`Store::thread_exists`]) and reads the whole row in the
/// follower's own task, off the runtime's workers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartupThread {
    pub thread: ThreadId,
    pub chat: String,
    pub parent: Option<ThreadId>,
}

/// Every thread's id, engine chat and parent, as [`Store::threads`] orders
/// them. Each column read (and `created_at`) is stored before `tools`.
pub(crate) const STARTUP_THREADS_SQL: &str = "SELECT thread, chat, parent FROM threads ORDER BY created_at, thread";

/// Every followed thread's id, as [`Store::live_threads`] orders them.
/// Each column read (`live`, `created_at`) is stored before `tools`.
pub(crate) const LIVE_THREAD_IDS_SQL: &str = "SELECT thread FROM threads WHERE live = 1 ORDER BY created_at, thread";

/// Whether a thread's row is present, by its primary-key index alone
/// (never reading the table's rows or their lists of tools).
pub(crate) const THREAD_EXISTS_SQL: &str = "SELECT 1 FROM threads WHERE thread = ?1";

/// The id of the thread an engine chat is, by `chat`'s own index; `thread`
/// is stored before `tools`, so no row's list of tools is read.
pub(crate) const THREAD_ID_OF_CHAT_SQL: &str = "SELECT thread FROM threads WHERE chat = ?1";

/// A thread's parent, by the primary key's index; `parent` is stored before
/// `tools`, so the row's list of tools is never read.
pub(crate) const THREAD_PARENT_SQL: &str = "SELECT parent FROM threads WHERE thread = ?1";

/// A folder a removed thread's checkpoints were left in
/// ([`Store::defer_sweeps`]).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DeferredSweep {
    pub folder: String,
    /// The threads whose removal left some there, each once: all are to be gone
    /// from here as it is swept, or what one still here left stays. One alone
    /// may be kept as `thread`.
    #[serde(alias = "thread", deserialize_with = "one_or_more")]
    pub threads: Vec<ThreadId>,
}

/// A list of threads, or one by itself.
fn one_or_more<'de, D: serde::Deserializer<'de>>(from: D) -> Result<Vec<ThreadId>, D::Error> {
    #[derive(serde::Deserialize)]
    #[serde(untagged)]
    enum Said {
        One(ThreadId),
        More(Vec<ThreadId>),
    }
    Ok(match <Said as serde::Deserialize>::deserialize(from)? {
        Said::One(thread) => vec![thread],
        Said::More(threads) => threads,
    })
}

/// Every thread's folder and parent, for [`Store::thread_folders_and_parents`].
/// Each column read is stored before `tools`.
pub(crate) const THREAD_LINES_SQL: &str = "SELECT thread, folder, parent FROM threads";

/// Where a thread works and which is above it
/// ([`Store::thread_folders_and_parents`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadLine {
    pub thread: ThreadId,
    pub folder: String,
    /// The thread above it, if any. An error, in words, where what is stored
    /// is no thread's id, as [`Store::thread_parent`]'s: of this thread alone,
    /// so one such row leaves the others told.
    pub parent: Result<Option<ThreadId>, String>,
}

/// What the retention sweep goes by for a thread's own folder: where it
/// works, when it was archived (none: open), whether it is followed, and
/// when it last had a turn (when it was made, if it never had one).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadLifecycle {
    pub thread: ThreadId,
    pub folder: String,
    pub archived_at: Option<i64>,
    pub live: bool,
    /// Its last turn in ms, as [`Store::last_active_at`] reads it.
    pub last_active_at: Option<i64>,
}

/// How long a read on the scan connection waits for the file before it
/// fails.
const SCAN_BUSY: std::time::Duration = std::time::Duration::from_millis(5_000);

/// The read-only connection for the walks over every row
/// ([`Store::scan`]), opened once the file is made and up to date. Refused
/// unless the file is in write-ahead mode: in a rollback journal a walk
/// holds the file shared for its whole run, and a write on `db` would wait
/// on it and fail; the walks then stay on `db`. And unless it is the node's
/// own file, with its threads.
fn open_scan(path: &Path) -> anyhow::Result<Connection> {
    let scan = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX | OpenFlags::SQLITE_OPEN_URI,
    )?;
    scan.busy_timeout(SCAN_BUSY)?;
    scan.pragma_update(None, "query_only", true)?;
    let mode: String = scan.pragma_query_value(None, "journal_mode", |row| row.get(0))?;
    if !mode.eq_ignore_ascii_case("wal") {
        anyhow::bail!("the file is in journal mode {mode}, not write-ahead");
    }
    // Read once now, so a file it cannot read shows here and not at the
    // first walk.
    let threads = scan
        .query_row("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'threads'", [], |row| row.get::<_, i64>(0))
        .optional()?;
    if threads.is_none() {
        anyhow::bail!("the file holds no threads");
    }
    Ok(scan)
}

/// A frame from the hub that asks for something, by its id.
pub enum Inbox {
    /// Not seen before.
    New,
    /// Seen, and not finished: the node stopped before it was done.
    Unfinished,
    /// Seen and finished, with what it came to. `rotated`: a turn's start
    /// that rotated its thread's session ([`Store::finish_with`]).
    Done { ok: bool, error: Option<String>, rotated: bool },
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS threads (
    thread TEXT PRIMARY KEY,
    chat TEXT NOT NULL UNIQUE,
    title TEXT NOT NULL,
    harness TEXT NOT NULL,
    model TEXT,
    folder TEXT NOT NULL,
    parent TEXT,
    token TEXT,
    acked INTEGER NOT NULL DEFAULT 0,
    merge TEXT NOT NULL DEFAULT '{}',
    quiet_after_ms INTEGER,
    created_at INTEGER NOT NULL,
    live INTEGER NOT NULL DEFAULT 0,
    ask_before TEXT NOT NULL DEFAULT 'nothing',
    tools TEXT NOT NULL DEFAULT '[]',
    tools_key TEXT,
    effort TEXT,
    tools_hash TEXT
);
-- Each list of tools the hub gave any thread, once, by its hash
-- (`tool_catalog_hash`), for the hub to name by hash: a thread's row says
-- which list it was last given (`threads.tools_hash`). Its harness is
-- served the row's own list (`threads.tools`) when the row holds one, and
-- else the list it names: once this binary is past its trial
-- ([`Store::allow_contract`]) it writes the row without the list, and
-- empties the rows of lists the threads name ([`Store::contract_tools`]).
-- A binary from before reads and writes only `threads.tools`, so a row it
-- wrote whole is served as it wrote it, whatever hash is left beside it.
CREATE TABLE IF NOT EXISTS tool_catalogs (
    hash TEXT PRIMARY KEY,
    tools TEXT NOT NULL
);
-- The last piece of each thread the hub said it holds, kept apart from the
-- thread's row: a thread the hub moves to this node after it ran elsewhere
-- (a cloud sandbox made again) is told what the hub holds of it before it
-- is made here, and its pieces go on numbering from there. Only added to:
-- a binary from before never reads it.
CREATE TABLE IF NOT EXISTS thread_bases (
    thread TEXT PRIMARY KEY,
    seq INTEGER NOT NULL
);
-- A thread put back over a gap past what was sent again
-- ([`Store::welcome`]): its pieces up to `resume` wait again, and once the
-- hub acknowledges that far its mark goes on to `upto` (what it had
-- acknowledged before) past the gap, as for a thread whose gap comes
-- first: a thread done with nothing waiting is not kept open by the gap.
-- Only added to: a binary from before never reads it.
CREATE TABLE IF NOT EXISTS thread_gaps (
    thread TEXT PRIMARY KEY,
    resume INTEGER NOT NULL,
    upto INTEGER NOT NULL
);
-- Pieces given a number, kept until the hub acknowledges them and for a
-- while after (`acked_at`, when): a hub put back to an earlier copy of its
-- record (`pill-watchdog` probation) says it holds less than it acknowledged,
-- and the pieces it lost are sent again from here ([`Store::welcome`]). Only
-- rows with no `acked_at` are sent; acknowledged ones are let go past
-- [`SPOOL_ACKED_KEEP`]. `bytes`: the frame's size, noted when acknowledged.
CREATE TABLE IF NOT EXISTS spool (
    n INTEGER PRIMARY KEY AUTOINCREMENT,
    thread TEXT NOT NULL,
    seq INTEGER NOT NULL,
    at INTEGER NOT NULL DEFAULT 0,
    frame TEXT NOT NULL,
    acked_at INTEGER,
    bytes INTEGER,
    UNIQUE (thread, seq)
);
CREATE TABLE IF NOT EXISTS seen (
    thread TEXT NOT NULL,
    entry TEXT NOT NULL,
    PRIMARY KEY (thread, entry)
);
CREATE TABLE IF NOT EXISTS inbox (
    id TEXT PRIMARY KEY,
    frame TEXT NOT NULL,
    done INTEGER NOT NULL DEFAULT 0,
    ok INTEGER NOT NULL DEFAULT 0,
    error TEXT,
    at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS messages (
    thread TEXT NOT NULL,
    id TEXT NOT NULL,
    sender TEXT NOT NULL,
    text TEXT NOT NULL,
    arrived INTEGER NOT NULL DEFAULT 0,
    answered INTEGER NOT NULL DEFAULT 0,
    prompt TEXT NOT NULL DEFAULT '',
    steer INTEGER NOT NULL DEFAULT 0,
    model TEXT,
    mentions TEXT NOT NULL DEFAULT '[]',
    files TEXT NOT NULL DEFAULT '[]',
    again INTEGER NOT NULL DEFAULT 0,
    ephemeral INTEGER,
    via TEXT,
    in_app INTEGER NOT NULL DEFAULT 0,
    attachments TEXT NOT NULL DEFAULT '[]',
    via_from TEXT,
    sender_name TEXT,
    silent INTEGER NOT NULL DEFAULT 0,
    attached INTEGER,
    turn_id TEXT,
    PRIMARY KEY (thread, id)
);
CREATE TABLE IF NOT EXISTS reads_only (thread TEXT PRIMARY KEY);
-- The threads made to edit the folder they were given itself, with no
-- worktree of their own: never run in an Isolated VM, which would share that
-- folder in to be written. Only added to: a binary from before never reads it.
CREATE TABLE IF NOT EXISTS edits_given_folder (thread TEXT PRIMARY KEY);
-- The threads whose own folders under this node's `threads/` a thread may
-- work in, as the hub last said (`CreateThread`'s `folder_threads` when it
-- made it, `StartTurn`'s `folder_threads` with each turn since; a helper
-- the engine starts, its own and its parent's line as the node holds it
-- when it is let run): its own and its line's. A thread with no row here
-- works in its own folder only. Only added to: a binary from before never
-- reads it.
CREATE TABLE IF NOT EXISTS thread_allowed_folders (
    thread TEXT NOT NULL,
    allowed TEXT NOT NULL,
    PRIMARY KEY (thread, allowed)
);
-- How each run of a harness was signed in when it started: through the
-- gateway, or on its own account (and which). A row only when that changed
-- for the harness and thread (none: a run with no thread).
CREATE TABLE IF NOT EXISTS run_modes (
    harness TEXT NOT NULL,
    thread TEXT NOT NULL DEFAULT '',
    at INTEGER NOT NULL,
    gateway INTEGER NOT NULL,
    account TEXT
);
CREATE INDEX IF NOT EXISTS run_modes_by_thread ON run_modes (harness, thread, at);
-- Every tool name the node's own tool server has listed to a thread's
-- harness since its session started. A harness that resumes a session
-- (Claude Code) compares the names it is listed now with the names its
-- transcript was listed, and says a server whose name went missing was
-- disconnected, all its tools with it. So a name listed once stays listed,
-- as a retired stub, until the thread's harness starts a session afresh.
CREATE TABLE IF NOT EXISTS tools_listed (
    thread TEXT NOT NULL,
    name TEXT NOT NULL,
    PRIMARY KEY (thread, name)
);
-- The sessions a thread's harness ran, by the harness's own id for them.
CREATE TABLE IF NOT EXISTS run_sessions (
    harness TEXT NOT NULL,
    session TEXT NOT NULL,
    thread TEXT NOT NULL,
    at INTEGER NOT NULL,
    PRIMARY KEY (harness, session)
);
-- Where an editing thread's own worktree (`threads/<id>/tree`) was made
-- from, kept apart from its row: the folder it was given, the repository's
-- root, and the branch its worktree was on when the retention sweep took
-- it, if that was not the thread's own. A turn that opens the thread again
-- makes its worktree anew from here. Only added to: a binary from before
-- never reads it.
CREATE TABLE IF NOT EXISTS thread_worktrees (
    thread TEXT PRIMARY KEY,
    source TEXT NOT NULL,
    repo_root TEXT NOT NULL,
    branch TEXT
);
-- When a thread whose harness shows its model no tool schema until it reads
-- one (Antigravity) was last told its most used tools: the thread's count
-- of compactions then (`compactions` in its merge state) and the message
-- whose turn it was told with, noted once that turn's prompt was handed to
-- the engine. A count that differs since (a compaction, or an older binary
-- that wrote the merge state without its count) has the next turn told
-- again, once. Kept apart from the merge state,
-- which the list's follower writes whole. Only added to: a binary from
-- before never reads it.
-- `resets`: the thread's count of fresh sessions that dropped a measured
-- context then (`session_resets`); `absorb_reset`: that turn began a session
-- of the node's own (a fork, a harness moved to) on a measured context, so
-- the one reset its run makes is the session it was told in; `owed`: a turn
-- told it was stopped, failed or refused before it was given, so the next
-- turn is told. All three added later (`ALTER TABLE` in `Store::open`), each
-- with a default a binary from before leaves as it is.
CREATE TABLE IF NOT EXISTS lazy_notes (
    thread TEXT PRIMARY KEY,
    compactions INTEGER NOT NULL,
    message TEXT NOT NULL,
    resets INTEGER NOT NULL DEFAULT 0,
    absorb_reset INTEGER NOT NULL DEFAULT 0,
    owed INTEGER NOT NULL DEFAULT 0
);
-- Each durable steer given a thread's running turn past an action in
-- progress (the member's message from a channel, and the durable ones held
-- ahead of it) that the agent has not yet said it took, with its prompt: the
-- engine writes such a steer to its transcript as it is given, so its
-- message row is noted arrived (its prompt blanked) long before the agent
-- takes it. A stop of the node before the agent took it finds it here, and
-- holds it again for the thread's next turn ([`crate::drive::put_back`]).
-- The row goes once the agent took it, it was given again, or it was
-- dropped. Only added to: a binary from before never reads it.
CREATE TABLE IF NOT EXISTS untaken_steers (
    thread TEXT NOT NULL,
    id TEXT NOT NULL,
    prompt TEXT NOT NULL,
    PRIMARY KEY (thread, id)
);
-- Each execution slot of a thread (one per harness it ran in, by
-- `wire::foreground_slot`; NH-3 adds draining slots): the engine chat it
-- runs in, the harness's own session there and where it ran, how far into
-- the thread's transcript that session saw, and the handoff generation it
-- was left at. One logical thread, one stream of pieces; a session of one
-- harness is never run in another. Only added to: a binary from before
-- never reads it.
CREATE TABLE IF NOT EXISTS thread_harness_sessions (
    thread_id TEXT NOT NULL,
    slot_id TEXT NOT NULL,
    harness TEXT NOT NULL,
    chat_id TEXT NOT NULL,
    session_id TEXT,
    cwd TEXT,
    last_seen_seq INTEGER NOT NULL DEFAULT 0,
    used_tokens INTEGER NOT NULL DEFAULT 0,
    generation INTEGER NOT NULL DEFAULT 0,
    state TEXT NOT NULL DEFAULT 'idle',
    updated_at INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (thread_id, slot_id)
);
-- Every engine chat a thread has run in, its slots' too, those it has left
-- since as well (a slot's row names only its chat now), until a purge has
-- taken what is kept of one it has left: what the pictures the engine stored
-- are found by as the thread is purged or removed.
-- `images_owed`: a purge could not take the chat's pictures (it was at
-- work, or a step failed), and they are to go yet; such a row outlives its
-- thread's removal. Only added to: a binary from before never reads it.
CREATE TABLE IF NOT EXISTS thread_chats (
    thread_id TEXT NOT NULL,
    chat_id TEXT NOT NULL,
    images_owed INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (thread_id, chat_id)
);
CREATE INDEX IF NOT EXISTS idx_thread_chats_chat ON thread_chats (chat_id);
CREATE INDEX IF NOT EXISTS idx_thread_chats_owed ON thread_chats (thread_id, chat_id) WHERE images_owed != 0;
-- The files the engine stored for a chat before their names had it (`kind`:
-- 'image' or 'visual'), kept as a sweep drops the doc that alone named them
-- (a sub-agent's too, under its chat), for the chat's purge or removal to
-- find. A chat of since has none. A binary from before never reads it.
CREATE TABLE IF NOT EXISTS chat_untagged_media (
    chat_id TEXT NOT NULL,
    kind TEXT NOT NULL,
    path TEXT NOT NULL,
    PRIMARY KEY (chat_id, kind, path)
);
";

/// A chat's thread, as the docs' retention pass reads it
/// ([`Store::doc_retention_chats`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocChatState {
    /// Every thread that runs in the chat (one, but for a chat two name).
    pub threads: Vec<ThreadId>,
    /// When the thread was archived; none while it is open.
    pub archived_at: Option<i64>,
    /// Its last turn, in ms (when it was made, if it never had one).
    pub last_active_at: i64,
    /// Followed by its task now.
    pub live: bool,
    /// One of its execution slots still drains background work (NH-3).
    pub draining: bool,
}

/// What a slot of a thread drained, kept until its foreground is told
/// (NH-3, [`Store::drain_reports`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DrainReport {
    pub slot_id: String,
    pub harness: String,
    pub text: String,
}

/// One execution slot of a thread ([`Store::harness_sessions`]): the
/// session its harness keeps there, as the node last left it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HarnessSlot {
    pub slot_id: String,
    pub harness: String,
    /// The engine chat the slot runs in. The foreground slot runs in the
    /// thread's own chat; a draining slot (NH-3) in one of its own.
    pub chat_id: String,
    /// The harness's own id for its session, when it named one.
    pub session_id: Option<String>,
    pub cwd: Option<String>,
    /// The last piece of the thread's transcript the session saw.
    pub last_seen_seq: u64,
    pub used_tokens: u64,
    /// The handoff generation the slot was left at: one older than the
    /// thread's newest is stale ([`pill_proto::wire::StartTurn::generation`]).
    pub generation: u64,
    pub state: HarnessSlotState,
    pub updated_at: i64,
    /// What a native resume of the slot is checked against (NH-3).
    pub checkpoint: SlotCheckpoint,
}

/// A slot's native session as it was left (NH-3,
/// `architecture/native-cross-harness-handoff` §4): resumed natively only
/// where all of it holds still, else started afresh from the hub's history.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SlotCheckpoint {
    /// The thread's version it was left at.
    pub thread_version: u32,
    /// The last piece of the transcript its session saw.
    pub covered_through_seq: u64,
    /// What it ran under ([`pill_proto::wire::execution_fingerprint`]).
    pub execution_fingerprint: Option<String>,
    /// Where it ran ([`crate::handoff::workspace_incarnation`]): its folder
    /// as the file system knows it, on this node.
    pub workspace_incarnation: Option<String>,
    /// It was left between turns, its last one ended well.
    pub clean_turn_boundary: bool,
    /// When it was left.
    pub left_at: i64,
}

/// A slot draining background work (NH-3, [`HarnessSlotState::Draining`]):
/// what it still ran when it was left, the tool key its process holds (no
/// longer the thread's), and the harness the thread moved to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SlotDrain {
    pub tasks: Vec<pill_proto::wire::DrainedTask>,
    pub tools_key: Option<String>,
    pub moved_to: String,
}

/// What a thread's slot is doing ([`HarnessSlot::state`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HarnessSlotState {
    /// The slot the thread's turns run in now.
    Foreground,
    /// Left by a handoff, its process ended, its session kept for a switch
    /// back (resumed only through the gate NH-3 adds).
    Idle,
    /// Left by a handoff while its harness still finished background work
    /// (NH-3).
    Draining,
}

impl HarnessSlotState {
    pub fn as_str(self) -> &'static str {
        match self {
            HarnessSlotState::Foreground => "foreground",
            HarnessSlotState::Idle => "idle",
            HarnessSlotState::Draining => "draining",
        }
    }

    /// A state the node does not know (a newer node's) reads as idle: never
    /// one it runs a turn in.
    pub fn parse(text: &str) -> HarnessSlotState {
        match text {
            "foreground" => HarnessSlotState::Foreground,
            "draining" => HarnessSlotState::Draining,
            _ => HarnessSlotState::Idle,
        }
    }
}

/// When a thread's lazy harness was last told its most used tools
/// ([`Store::lazy_note`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LazyNote {
    /// The thread's count of compactions when it was told.
    pub compactions: u64,
    /// The message whose turn it was told with.
    pub message: String,
    /// The thread's count of fresh sessions that dropped a measured context
    /// when it was told (`session_resets` in its merge state).
    pub resets: u64,
    /// The turn it was told with began a session of the node's own on a
    /// measured context: the one reset that session's start makes is not
    /// taken for a session that lost the note.
    pub absorb_reset: bool,
    /// A turn told it was never given (stopped, failed, refused): the next
    /// turn is told, whatever the counts say.
    pub owed: bool,
}

/// What the thread's merge state says the lazy harness's note goes by
/// ([`Store::lazy_note_state`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LazyNoteState {
    /// Compactions the list has marked, ever (`compactions`).
    pub compactions: u64,
    /// Fresh sessions that dropped a measured context, ever
    /// (`session_resets`).
    pub resets: u64,
    /// The thread holds a figure for the context in use (`context_used`).
    pub has_context: bool,
}

/// Where an editing thread's own worktree was made from
/// ([`Store::worktree`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadWorktree {
    /// The folder the thread was given, its worktree made from.
    pub source: String,
    /// The root of the repository the worktree is of (its main checkout).
    pub repo_root: String,
    /// The branch its worktree was on when the retention sweep took it,
    /// when that was not the thread's own (`pill/<thread>`): a turn that
    /// opens it again goes on on that branch if it is still there.
    pub branch: Option<String>,
}

/// The most rows of [`RunMode`] kept: the oldest go past it.
const RUN_MODES_MOST: i64 = 20_000;

/// How a run of a harness was signed in, from when it started.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunMode {
    pub harness: String,
    /// Empty for a run with no thread.
    pub thread: String,
    pub at: i64,
    /// Its model requests went through the gateway, which counts them.
    pub gateway: bool,
    /// The account it ran on, as the hub names it, where the node holds a
    /// grant of one.
    pub account: Option<String>,
}

/// Fills in, once, how the threads with none were signed in from the one
/// mode per harness an earlier node kept for every run
/// (`grants/modes.json`), by each thread's harness; then puts the file
/// aside, so a second open does nothing. A thread whose harness it names
/// not stays not known (through the gateway until its next turn).
fn retire_modes(db: &Connection, data: &Path) -> anyhow::Result<()> {
    let Some(modes) = crate::grants::retire_modes(data) else { return Ok(()) };
    let mut filled = 0;
    for (harness, account) in &modes {
        let mode = if *account { crate::grants::RunAuth::Account } else { crate::grants::RunAuth::Api };
        let id = pill_proto::api::harness_id(harness);
        let mut rows = db.prepare("SELECT thread, harness FROM threads WHERE run_auth IS NULL")?;
        let threads: Vec<String> = rows
            .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?
            .filter_map(Result::ok)
            .filter(|(_, of)| pill_proto::api::harness_id(of) == id)
            .map(|(thread, _)| thread)
            .collect();
        for thread in threads {
            filled += db.execute("UPDATE threads SET run_auth = ?2 WHERE thread = ?1 AND run_auth IS NULL", params![thread, mode.as_str()])?;
        }
    }
    crate::grants::modes_retired(data);
    tracing::info!(filled, "how each thread is signed in is its own now: the node-wide modes were taken for the threads that had none, and put aside");
    Ok(())
}

fn ask_before_name(ask_before: AskBefore) -> String {
    serde_json::to_value(ask_before).ok().and_then(|value| value.as_str().map(str::to_owned)).unwrap_or_else(|| "nothing".into())
}

/// A name this node does not know reads as the most careful.
fn ask_before_named(name: &str) -> AskBefore {
    serde_json::from_value(serde_json::Value::String(name.to_owned())).unwrap_or(AskBefore::Everything)
}

/// A message the hub sent a thread, as the node remembers it.
#[derive(Clone, Debug)]
pub struct MessageRow {
    pub id: String,
    /// Who it is from, as the hub said, in JSON.
    pub sender: String,
    /// The message itself, without the opening the node put before it.
    pub text: String,
    /// What was given to the engine: the opening and the message. Kept
    /// only while it may be given again (a turn not over, a steer not
    /// arrived): blank once its turn is over or its steer arrived
    /// ([`Store::append`]), and still blank for a turn asked for again
    /// (whose order brings its prompt anew). Never to be given to the
    /// engine from a row whose turn is over.
    pub prompt: String,
    /// The message's own words at the end of [`Self::prompt`], with its
    /// files named after them ([`crate::drive`]'s `own_words`): what goes to
    /// the engine apart from what Pill put before them. Never kept: a
    /// message read back is given as the one text its prompt is.
    pub words: Option<String>,
    pub steer: bool,
    pub model: Option<String>,
    /// The roles, models or projects it tags, as the hub sent them, in JSON.
    pub mentions: String,
    /// The files it carried that the hub keeps, as the hub sent them, in
    /// JSON (`[]` for none, or from an older hub).
    pub files: String,
    /// Whether a steer is only for the turn it was sent into, as the hub
    /// said; none when it did not say (a hub from before, or not a steer).
    pub ephemeral: Option<bool>,
    /// The channel it came in on, as the hub said; none from the app, from
    /// a thread, or from a hub before it said.
    pub via: Option<String>,
    /// The member wrote it in the app, as the hub said.
    pub in_app: bool,
    /// The files its turn's model takes natively, by their paths on this
    /// machine (the copies staging made): given to the engine with the
    /// prompt for a harness that inlines them. A file sent only as a
    /// descriptor is never one. Kept, so a message given again after a
    /// restart carries them too; none for a message kept before them.
    pub attachments: Vec<String>,
    /// Who wrote it on its channel ([`pill_proto::ChannelAddress`]), as the
    /// hub said, in JSON: on every channel message, 1:1 too (the app labels
    /// senders in groups alone). None from the app, from a thread, or for
    /// one kept before it was said.
    pub via_from: Option<String>,
    /// The name the channel showed for them, as the provider gave it (made
    /// safe; never a name the record resolved, which the app resolves
    /// live): none where it showed none.
    pub sender_name: Option<String>,
    /// A hub-initiated compaction's `/compact` ([`pill_proto::wire::StartTurn::compact`]):
    /// run and answered as any turn's message, never shown in the
    /// transcript. False for every message kept before it was said.
    pub silent: bool,
    /// Whether `thread.send_attached` wrote it, as the hub said
    /// ([`pill_proto::wire::TurnMessage::attached`]): `NULL` (None) from an
    /// older hub, or for one kept before it was said.
    pub attached: Option<bool>,
    /// The record's turn it starts, as the hub named it
    /// ([`pill_proto::wire::StartTurn::turn_id`]): said on that turn's marks.
    /// None for a steer, a compaction of no turn's, or one kept before.
    pub turn_id: Option<TurnId>,
}

impl Store {
    pub fn open(path: &Path) -> anyhow::Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        // The file holds threads' tokens: made for the node's user alone,
        // before anything is written to it. The files SQLite keeps beside it
        // take the same permissions.
        #[cfg(unix)]
        {
            use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
            std::fs::OpenOptions::new().create(true).append(true).mode(0o600).open(path)?;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
        }
        let db = Connection::open(path)?;
        // A file made now frees its pages as it goes: its freed pages are
        // given back to the disk a slice at a time ([`Store::incremental_vacuum`]).
        // Only before its first page: a file from before is changed over
        // once, past the trial ([`Store::enable_incremental_vacuum`]).
        let pages: i64 = db.pragma_query_value(None, "page_count", |row| row.get(0))?;
        if pages == 0 {
            db.pragma_update(None, "auto_vacuum", "INCREMENTAL")?;
        }
        db.pragma_update(None, "journal_mode", "WAL")?;
        db.pragma_update(None, "synchronous", "NORMAL")?;
        // What is deleted or written over (a frame blanked once done, a
        // thread's token taken out) is zeroed in the file's pages, never
        // left readable in its free space ([`Store::scrub_for_sleep`]).
        db.pragma_update(None, "secure_delete", "ON")?;
        // The write-ahead log, once folded back, is cut to this rather than
        // left at the most it ever grew to (a change-over writes the whole
        // file through it).
        db.pragma_update(None, "journal_size_limit", WAL_SIZE_LIMIT)?;
        db.execute_batch(SCHEMA)?;
        // A file made now zeroes what it deletes from its first page: it
        // never needs rewriting for what was freed before
        // ([`Store::scrub_for_sleep`]).
        if pages == 0 {
            db.execute("INSERT OR IGNORE INTO meta (key, value) VALUES (?1, '1')", [SECURE_DELETE_VACUUMED_KEY])?;
        }
        // A file made before a column existed gains it here.
        let has = |column: &str| -> rusqlite::Result<bool> {
            let mut statement = db.prepare("SELECT 1 FROM pragma_table_info('threads') WHERE name = ?1")?;
            statement.exists([column])
        };
        if !has("ask_before")? {
            db.execute_batch("ALTER TABLE threads ADD COLUMN ask_before TEXT NOT NULL DEFAULT 'nothing'")?;
        }
        if !has("tools")? {
            db.execute_batch("ALTER TABLE threads ADD COLUMN tools TEXT NOT NULL DEFAULT '[]'")?;
        }
        if !has("tools_key")? {
            db.execute_batch("ALTER TABLE threads ADD COLUMN tools_key TEXT")?;
        }
        if !has("effort")? {
            db.execute_batch("ALTER TABLE threads ADD COLUMN effort TEXT")?;
        }
        if !has("tools_hash")? {
            db.execute_batch("ALTER TABLE threads ADD COLUMN tools_hash TEXT")?;
        }
        // When the thread was archived (none: it is open), and when it last
        // had a turn: what the retention sweep goes by ([`crate::retention`]).
        // A binary from before reads and writes the table as it did.
        if !has("archived_at")? {
            db.execute_batch("ALTER TABLE threads ADD COLUMN archived_at INTEGER")?;
        }
        if !has("last_active_at")? {
            db.execute_batch("ALTER TABLE threads ADD COLUMN last_active_at INTEGER NOT NULL DEFAULT 0")?;
        }
        // How each thread's last turn was signed in (`account` or `api`;
        // none: not known). A binary from before never reads it.
        if !has("run_auth")? {
            db.execute_batch("ALTER TABLE threads ADD COLUMN run_auth TEXT")?;
        }
        if let Some(data) = path.parent() {
            retire_modes(&db, data)?;
        }
        // Each thread's sessions by harness, newest first: what the retention
        // sweep reads of them every pass ([`Store::current_sessions`]). Only
        // added to: a binary from before never reads it. Not needed to run,
        // as the index below: tried again at the next start if it fails.
        if let Err(err) = db.execute_batch("CREATE INDEX IF NOT EXISTS run_sessions_by_thread ON run_sessions (thread, harness, at DESC)") {
            eprintln!("pill-node: could not index run_sessions(thread, harness, at); tried again at the next start: {err}");
        }
        // A slot's checkpoint and what it drains (NH-3): only added to, so a
        // binary from before reads and writes the table as it did.
        let slots_has = |column: &str| -> rusqlite::Result<bool> {
            let mut statement = db.prepare("SELECT 1 FROM pragma_table_info('thread_harness_sessions') WHERE name = ?1")?;
            statement.exists([column])
        };
        for (column, kind) in [
            ("thread_version", "INTEGER NOT NULL DEFAULT 0"),
            ("covered_through_seq", "INTEGER NOT NULL DEFAULT 0"),
            ("execution_fingerprint", "TEXT"),
            ("workspace_incarnation", "TEXT"),
            ("clean_turn_boundary", "INTEGER NOT NULL DEFAULT 0"),
            ("left_at", "INTEGER NOT NULL DEFAULT 0"),
            ("drain_tasks", "TEXT"),
            ("drain_tools_key", "TEXT"),
            ("drain_to", "TEXT"),
            ("drain_report", "TEXT"),
        ] {
            if !slots_has(column)? {
                db.execute_batch(&format!("ALTER TABLE thread_harness_sessions ADD COLUMN {column} {kind}"))?;
            }
        }
        // The chats threads run in now, for a file from before the table (or
        // written since by a binary from before it). Not needed to run: a
        // purge looks at these rows too; tried again at the next start.
        if let Err(err) = db.execute_batch(
            "INSERT OR IGNORE INTO thread_chats (thread_id, chat_id)
             SELECT thread, chat FROM threads WHERE chat != ''
             UNION SELECT thread_id, chat_id FROM thread_harness_sessions WHERE chat_id != '';",
        ) {
            eprintln!("pill-node: could not note the chats threads run in; tried again at the next start: {err}");
        }
        let messages_has = |column: &str| -> rusqlite::Result<bool> {
            let mut statement = db.prepare("SELECT 1 FROM pragma_table_info('messages') WHERE name = ?1")?;
            statement.exists([column])
        };
        if !messages_has("mentions")? {
            db.execute_batch("ALTER TABLE messages ADD COLUMN mentions TEXT NOT NULL DEFAULT '[]'")?;
        }
        if !messages_has("files")? {
            db.execute_batch("ALTER TABLE messages ADD COLUMN files TEXT NOT NULL DEFAULT '[]'")?;
        }
        if !messages_has("again")? {
            db.execute_batch("ALTER TABLE messages ADD COLUMN again INTEGER NOT NULL DEFAULT 0")?;
        }
        if !messages_has("ephemeral")? {
            db.execute_batch("ALTER TABLE messages ADD COLUMN ephemeral INTEGER")?;
        }
        if !messages_has("via")? {
            db.execute_batch("ALTER TABLE messages ADD COLUMN via TEXT")?;
        }
        if !messages_has("in_app")? {
            db.execute_batch("ALTER TABLE messages ADD COLUMN in_app INTEGER NOT NULL DEFAULT 0")?;
        }
        if !messages_has("attachments")? {
            db.execute_batch("ALTER TABLE messages ADD COLUMN attachments TEXT NOT NULL DEFAULT '[]'")?;
        }
        // Who wrote a channel message and the name its line showed, as the
        // hub said: none for every message kept before, which reads as it
        // always did.
        if !messages_has("via_from")? {
            db.execute_batch("ALTER TABLE messages ADD COLUMN via_from TEXT")?;
        }
        if !messages_has("sender_name")? {
            db.execute_batch("ALTER TABLE messages ADD COLUMN sender_name TEXT")?;
        }
        // A hub-initiated compaction's message, never shown: none of those
        // kept before was one.
        if !messages_has("silent")? {
            db.execute_batch("ALTER TABLE messages ADD COLUMN silent INTEGER NOT NULL DEFAULT 0")?;
        }
        // Whether `thread.send_attached` wrote it, as the hub said: NULL
        // for every message kept before, which the app reads by its sender.
        if !messages_has("attached")? {
            db.execute_batch("ALTER TABLE messages ADD COLUMN attached INTEGER")?;
        }
        // The record's turn a message starts: NULL for every one kept before,
        // whose turn's marks name none, as they always did.
        if !messages_has("turn_id")? {
            db.execute_batch("ALTER TABLE messages ADD COLUMN turn_id TEXT")?;
        }
        // Pieces the hub acknowledged are kept a while ([`Store::ack`]): a
        // file from before gains the columns, every row in it still waiting
        // (none: not yet acknowledged). A binary from before reads every row
        // as waiting, and sends an acknowledged one again at worst: the hub
        // tells a repeat by its number.
        let spool_has = |column: &str| -> rusqlite::Result<bool> {
            let mut statement = db.prepare("SELECT 1 FROM pragma_table_info('spool') WHERE name = ?1")?;
            statement.exists([column])
        };
        // When a lazy harness was told its tools: what a fresh session the
        // engine started and a turn never given go by. A binary from before
        // reads and writes its three columns as it did, these left at their
        // defaults or as they were.
        let lazy_notes_has = |column: &str| -> rusqlite::Result<bool> {
            let mut statement = db.prepare("SELECT 1 FROM pragma_table_info('lazy_notes') WHERE name = ?1")?;
            statement.exists([column])
        };
        if !lazy_notes_has("resets")? {
            db.execute_batch("ALTER TABLE lazy_notes ADD COLUMN resets INTEGER NOT NULL DEFAULT 0")?;
        }
        if !lazy_notes_has("absorb_reset")? {
            db.execute_batch("ALTER TABLE lazy_notes ADD COLUMN absorb_reset INTEGER NOT NULL DEFAULT 0")?;
        }
        if !lazy_notes_has("owed")? {
            db.execute_batch("ALTER TABLE lazy_notes ADD COLUMN owed INTEGER NOT NULL DEFAULT 0")?;
        }
        if !spool_has("acked_at")? {
            db.execute_batch("ALTER TABLE spool ADD COLUMN acked_at INTEGER")?;
        }
        if !spool_has("bytes")? {
            db.execute_batch("ALTER TABLE spool ADD COLUMN bytes INTEGER")?;
        }
        // The pieces still waiting, read by the line's writer in order and
        // by thread (an acknowledgement, whether a thread has any waiting),
        // and those acknowledged, let go oldest first: each without walking
        // the others. Not needed to run: tried again at the next start.
        if let Err(err) = db.execute_batch(
            "CREATE INDEX IF NOT EXISTS spool_waiting ON spool (n) WHERE acked_at IS NULL;
             CREATE INDEX IF NOT EXISTS spool_waiting_thread ON spool (thread, seq) WHERE acked_at IS NULL;
             CREATE INDEX IF NOT EXISTS spool_acked ON spool (acked_at, n, bytes) WHERE acked_at IS NOT NULL;",
        ) {
            eprintln!("pill-node: could not index the spool's waiting and acknowledged pieces; tried again at the next start: {err}");
        }
        // A thread's tool server finds it by its key on every session it
        // starts. Made after the column, which an older file gains above;
        // a binary from before reads and writes the table as it did. Not
        // needed to run: a file it fails on (a full disk, a bad page in
        // the threads) opens without it, and it is tried at the next start.
        // The node's log is not up yet: this goes where the node says why
        // it did not start.
        if let Err(err) = db.execute_batch(
            "CREATE INDEX IF NOT EXISTS idx_threads_tools_key ON threads (tools_key)",
        ) {
            eprintln!(
                "pill-node: could not index threads(tools_key); tried again at the next start: {err}"
            );
        }
        // The orders not yet done, read at every start ([`Store::unfinished`]):
        // found without walking every order done before them. Not needed
        // to run, as the index above.
        // Whether a turn's start rotated its thread's session, said again
        // the same way when its frame comes again ([`Store::finish_with`]).
        // Defaults to 0 (not rotated): a binary from before reads and writes
        // the table as it did, and no schema version moves.
        let inbox_has = |column: &str| -> rusqlite::Result<bool> {
            let mut statement = db.prepare("SELECT 1 FROM pragma_table_info('inbox') WHERE name = ?1")?;
            statement.exists([column])
        };
        if !inbox_has("rotated")? {
            db.execute_batch("ALTER TABLE inbox ADD COLUMN rotated INTEGER NOT NULL DEFAULT 0")?;
        }
        if let Err(err) = db.execute_batch("CREATE INDEX IF NOT EXISTS idx_inbox_unfinished ON inbox (at, id) WHERE done = 0") {
            eprintln!("pill-node: could not index the unfinished orders; tried again at the next start: {err}");
        }
        // The messages whose turn has not ended, or that the engine has not
        // shown, by thread: a few among every message kept, read at every
        // start ([`name_turns_as_last_asked`]) and hello
        // ([`Store::turns_not_ended_anywhere`]) without walking the rest.
        // Only added to: a binary from before reads and writes the table as
        // it did. Not needed to run, as the index above.
        if let Err(err) = db.execute_batch("CREATE INDEX IF NOT EXISTS idx_messages_turns_open ON messages (thread) WHERE steer = 0 AND (answered = 0 OR arrived = 0)") {
            eprintln!("pill-node: could not index the messages whose turns are open; tried again at the next start: {err}");
        }
        // Not needed to run: a message left with the turn before names it
        // on its marks, which the hub passes over.
        if let Err(err) = name_turns_as_last_asked(&db) {
            eprintln!("pill-node: could not look for turns a binary from before asked for again; tried again at the next start: {err}");
        }
        // The walks over every row get their own connection, once the file
        // is in write-ahead mode and up to date. Not needed to run: where it
        // cannot be opened, `db` does them, as before.
        let scan_db = if path.as_os_str() == ":memory:" {
            None
        } else {
            match open_scan(path) {
                Ok(scan) => Some(Mutex::new(scan)),
                Err(err) => {
                    eprintln!("pill-node: could not open a second, read-only connection to {}; the walks over every thread share the one: {err}", path.display());
                    None
                }
            }
        };
        // Since when no hub has welcomed this node: as it was before a
        // restart while none was there, or else as near as is known.
        let (line_down_at, line_down_kept) = line_down_seed(&db, wall_ms())?;
        // Shrinking the file and letting go of lists no thread names is
        // not done here: it is [`Store::tidy`], after the node's log is up
        // and off the path to the hub's welcome.
        Ok(Self {
            scan_db,
            db: Mutex::new(db),
            #[cfg(test)]
            waiting: Default::default(),
            touched: Mutex::new(HashSet::new()),
            folders: std::sync::RwLock::new(HashMap::new()),
            parents: std::sync::RwLock::new(HashMap::new()),
            spool_rev: std::sync::atomic::AtomicU64::new(1),
            held_keys: Default::default(),
            verified: Mutex::new(HashSet::new()),
            contract: (Mutex::new(false), std::sync::Condvar::new()),
            unserved: Mutex::new(HashSet::new()),
            path: path.to_path_buf(),
            vacuum_failed_at: std::sync::atomic::AtomicI64::new(0),
            warned_vacuum_skip: std::sync::atomic::AtomicBool::new(false),
            tidy_done: std::sync::atomic::AtomicBool::new(false),
            welcomes: std::sync::atomic::AtomicU64::new(0),
            acked_pruned_at: std::sync::atomic::AtomicI64::new(0),
            line_down_at: std::sync::atomic::AtomicI64::new(line_down_at),
            line_down_kept: std::sync::atomic::AtomicBool::new(line_down_kept),
        })
    }

    /// The node's file opened to be looked at alone, beside a node that runs
    /// on it and holds it for writing (`pill-node gc --dry-run`): one
    /// read-only connection ([`open_scan`]: the file in write-ahead mode,
    /// with its threads), nothing made, changed over or tidied, every write
    /// refused (`query_only`). A reader of a file in write-ahead mode never
    /// waits on its writer, nor holds it up.
    pub fn open_read_only(path: &Path) -> anyhow::Result<Self> {
        let db = open_scan(path)?;
        let (line_down_at, line_down_kept) = line_down_seed(&db, wall_ms())?;
        Ok(Self {
            scan_db: None,
            db: Mutex::new(db),
            #[cfg(test)]
            waiting: Default::default(),
            touched: Mutex::new(HashSet::new()),
            folders: std::sync::RwLock::new(HashMap::new()),
            parents: std::sync::RwLock::new(HashMap::new()),
            spool_rev: std::sync::atomic::AtomicU64::new(1),
            held_keys: Default::default(),
            verified: Mutex::new(HashSet::new()),
            contract: (Mutex::new(false), std::sync::Condvar::new()),
            unserved: Mutex::new(HashSet::new()),
            path: path.to_path_buf(),
            vacuum_failed_at: std::sync::atomic::AtomicI64::new(0),
            warned_vacuum_skip: std::sync::atomic::AtomicBool::new(false),
            tidy_done: std::sync::atomic::AtomicBool::new(false),
            welcomes: std::sync::atomic::AtomicU64::new(0),
            acked_pruned_at: std::sync::atomic::AtomicI64::new(0),
            line_down_at: std::sync::atomic::AtomicI64::new(line_down_at),
            line_down_kept: std::sync::atomic::AtomicBool::new(line_down_kept),
        })
    }

    /// From now on a thread's row is written without its list, which it is
    /// served through the list it names. Not before this binary is past its
    /// trial: a binary from before reads the row alone, and one rolled back
    /// to would serve a thread no tools until its list changed.
    pub fn allow_contract(&self) {
        let (allowed, woken) = &self.contract;
        *allowed.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = true;
        woken.notify_all();
    }

    /// Whether rows are written without their lists ([`Store::allow_contract`]).
    pub fn contracting(&self) -> bool {
        *self.contract.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Waits until rows may be written without their lists.
    pub fn wait_contract(&self) {
        let (allowed, woken) = &self.contract;
        let mut allowed = allowed.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        while !*allowed {
            allowed = woken.wait(allowed).unwrap_or_else(std::sync::PoisonError::into_inner);
        }
    }

    /// Each thread's row that holds a list it names (or one this binary
    /// names it by now) is left without it: the list is kept once among the
    /// lists by hash and read from there. A row whose list reads otherwise
    /// than the one its hash names (a binary from before wrote it) is named
    /// by its own list first. A list that cannot be read is left in its
    /// row. A batch of rows at a time, each its own write, with the store
    /// free between them. Nothing before [`Store::allow_contract`]. Done at
    /// every start; a row already without its list is passed over. How many
    /// rows were left without theirs.
    pub fn contract_tools(&self) -> anyhow::Result<usize> {
        Ok(self.contract_tools_budget(NAMED_BATCH, CONTRACT_BYTES)?.0)
    }

    /// [`Store::contract_tools`], each write taking at most `max_rows` rows
    /// and, past the first, no more than `max_bytes` of their lists: on a
    /// busy node's file a row holds a list of some hundreds of KB, all read
    /// past (to reach its hash) and compared or rewritten with the store
    /// held. How many rows were left without their lists, and in how many
    /// writes.
    fn contract_tools_budget(&self, max_rows: i64, max_bytes: usize) -> anyhow::Result<(usize, usize)> {
        if !self.contracting() {
            return Ok((0, 0));
        }
        let mut emptied = 0usize;
        let mut writes = 0usize;
        let mut after = 0i64;
        loop {
            let started = std::time::Instant::now();
            {
                let mut db = self.db();
                // A row's size is read without reading the row's list.
                let sizes: Vec<(i64, i64)> = {
                    let mut statement = db.prepare_cached(
                        "SELECT rowid, octet_length(tools) FROM threads WHERE rowid > ?1 AND octet_length(tools) > 2 ORDER BY rowid LIMIT ?2",
                    )?;
                    statement
                        .query_map(params![after, max_rows], |row| Ok((row.get(0)?, row.get(1)?)))?
                        .collect::<Result<_, _>>()?
                };
                let Some((upto, _)) = upto_within(&sizes, max_bytes) else {
                    return Ok((emptied, writes));
                };
                let tx = db.transaction()?;
                for rowid in sizes.iter().map(|(rowid, _)| *rowid).take_while(|rowid| *rowid <= upto) {
                    // Its hash lies past its list: read in the write that
                    // empties it, so a row is read past once.
                    let hash: Option<String> = tx.query_row("SELECT tools_hash FROM threads WHERE rowid = ?1", [rowid], |row| row.get(0))?;
                    // Word for word the list it names.
                    if let Some(hash) = &hash {
                        self.touch(hash);
                        if tx.execute(
                            "UPDATE threads SET tools = '' WHERE rowid = ?1 AND tools = (SELECT tools FROM tool_catalogs WHERE hash = ?2)",
                            params![rowid, hash],
                        )? == 1
                        {
                            emptied += 1;
                            continue;
                        }
                    }
                    // Otherwise by its own list, as this binary reads it.
                    let text: String = tx.query_row("SELECT tools FROM threads WHERE rowid = ?1", [rowid], |row| row.get(0))?;
                    let Ok(list) = serde_json::from_str::<Vec<ToolSpec>>(&text) else {
                        continue;
                    };
                    let own = tool_catalog_hash(&list);
                    self.touch(&own);
                    let kept: Option<String> = tx
                        .query_row("SELECT tools FROM tool_catalogs WHERE hash = ?1", [&own], |row| row.get(0))
                        .optional()?;
                    match kept {
                        Some(kept) => {
                            if serde_json::from_str::<Vec<ToolSpec>>(&kept).ok().as_ref() != Some(&list) {
                                continue;
                            }
                        }
                        None => {
                            tx.execute("INSERT INTO tool_catalogs (hash, tools) VALUES (?1, ?2)", params![own, serde_json::to_string(&list)?])?;
                        }
                    }
                    tx.execute("UPDATE threads SET tools = '', tools_hash = ?2 WHERE rowid = ?1", params![rowid, own])?;
                    self.verified().insert(own);
                    emptied += 1;
                }
                tx.commit()?;
                writes += 1;
                after = upto;
            }
            std::thread::sleep(TIDY_PAUSE.max(started.elapsed()));
        }
    }

    /// Notes each list kept from before whose list, as this binary reads
    /// it, has the hash it is kept under: the hub's list under that hash is
    /// the one held, and the hello may name it. One at a time, the store
    /// free between them. How many were found so.
    pub fn verify_catalogs(&self) -> anyhow::Result<usize> {
        let hashes: Vec<String> = {
            let db = self.db();
            let mut statement = db.prepare("SELECT hash FROM tool_catalogs")?;
            statement.query_map([], |row| row.get(0))?.collect::<Result<_, _>>()?
        };
        let mut found = 0;
        for hash in hashes {
            if self.verified().contains(&hash) {
                continue;
            }
            let started = std::time::Instant::now();
            let text: Option<String> = self.db().query_row("SELECT tools FROM tool_catalogs WHERE hash = ?1", [&hash], |row| row.get(0)).optional()?;
            let Some(list) = text.and_then(|text| serde_json::from_str::<Vec<ToolSpec>>(&text).ok()) else {
                continue;
            };
            if tool_catalog_hash(&list) == hash {
                self.verified().insert(hash);
                found += 1;
            }
            std::thread::sleep(TIDY_PAUSE.max(started.elapsed()));
        }
        Ok(found)
    }

    /// The hashes of the lists the hello names, so the hub sends none of
    /// them again ([`pill_proto::wire::Hello::tool_catalogs`]): those held
    /// that this binary would hold the same, were they sent again
    /// ([`Store::verify_catalogs`]), at most `max`. Each is kept for the
    /// rest of this run, as the hub may name it without sending it.
    pub fn held_catalogs(&self, max: usize) -> anyhow::Result<Vec<String>> {
        let db = self.db();
        let mut statement = db.prepare_cached("SELECT hash FROM tool_catalogs ORDER BY hash")?;
        let held: Vec<String> = statement.query_map([], |row| row.get(0))?.collect::<Result<_, _>>()?;
        let verified = self.verified().clone();
        let named: Vec<String> = held.into_iter().filter(|hash| verified.contains(hash)).take(max).collect();
        // With the store held, so the tidying never lets one go after it
        // was named.
        for hash in &named {
            self.touch(hash);
        }
        Ok(named)
    }

    fn verified(&self) -> std::sync::MutexGuard<'_, HashSet<String>> {
        self.verified.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// What the file needs now and then, none of it to run: the frames of
    /// orders done long ago are blanked (once for each file), lists of
    /// tools no thread or unfinished order names are let go, and the
    /// prompts no one reads again are blanked (once for each file). Orders
    /// done long ago are let go, and freed pages given back, elsewhere: by
    /// the start's tidying thread after this and by the retention sweep
    /// ([`Store::prune_done_inbox`], [`Store::incremental_vacuum`]). Each step is
    /// on its own, so one that fails (a full disk, a bad page in an old
    /// frame) never keeps the other from running, and is tried again at the
    /// next start. Each goes in small batches, each its own write, with the
    /// store free between them, so a live turn waits a batch at most.
    pub fn tidy(&self) -> Tidied {
        let started = std::time::Instant::now();
        let blanked = match self.blank_once() {
            Ok(blanked) => Some(blanked),
            Err(err) => {
                tracing::warn!(error = %err, "the node's done frames were not blanked; tried again at the next start");
                None
            }
        };
        let blank_ms = started.elapsed().as_millis() as u64;
        let forgotten = match self.forget_unnamed_catalogs() {
            Ok(forgotten) => Some(forgotten),
            Err(err) => {
                tracing::warn!(error = %err, "lists of tools no thread names were kept; tried again at the next start");
                None
            }
        };
        let prompts_blanked = match self.blank_prompts_once() {
            Ok(blanked) => Some(blanked),
            Err(err) => {
                tracing::warn!(error = %err, "the prompts of turns over were not blanked; tried again at the next start");
                None
            }
        };
        tracing::info!(
            blanked = ?blanked,
            forgotten = ?forgotten,
            prompts = ?prompts_blanked,
            blank_ms,
            ms = started.elapsed().as_millis() as u64,
            "the node's file was tidied"
        );
        Tidied { blanked, forgotten, prompts_blanked }
    }

    /// The prompts of turns over and of steers arrived, blanked once for
    /// each file: from then on each is blanked as its message is
    /// ([`Store::append`], [`Store::message_arrived`], [`Store::run_refused`]).
    fn blank_prompts_once(&self) -> anyhow::Result<usize> {
        const DONE: &str = "messages_prompt_v1";
        if self.meta(DONE)?.is_some() {
            return Ok(0);
        }
        let blanked = self.blank_done_prompts()?;
        self.set_meta(DONE, "1")?;
        Ok(blanked)
    }

    /// The prompts no one reads again, blanked a batch at a time: a turn's
    /// once it is over, a steer's once it arrived (one not arrived is still
    /// given at the next start, whatever its turn came to).
    /// A prompt is read only to give its message to the engine: a turn not
    /// over ([`Store::turns_not_ended`]) or a steer not arrived
    /// ([`Store::steers_to_put_back`]); a turn asked for again is given the
    /// prompt its order brings. A steer given past an action that the agent
    /// has not taken arrives as it is given: the prompt a start gives it
    /// again with is kept apart, in `untaken_steers`
    /// ([`Store::note_untaken`]), never in its row. Every row stays, with all else in it: what
    /// says a message was had, answered or may run again. How many.
    pub fn blank_done_prompts(&self) -> anyhow::Result<usize> {
        Ok(self.blank_done_prompts_budget(PROMPT_BATCH, PROMPT_BYTES)?.0)
    }

    /// [`Store::blank_done_prompts`], each write taking at most `max_rows`
    /// rows and, past the first, no more than `max_bytes` of their prompts.
    /// How many were blanked, and in how many writes.
    fn blank_done_prompts_budget(&self, max_rows: i64, max_bytes: usize) -> anyhow::Result<(usize, usize)> {
        let mut blanked = 0usize;
        let mut writes = 0usize;
        let mut after = 0i64;
        loop {
            let started = std::time::Instant::now();
            {
                let db = self.db();
                let sizes: Vec<(i64, i64)> = {
                    let mut statement = db.prepare_cached(
                        "SELECT rowid, CASE WHEN (steer = 0 AND answered = 1) OR (steer = 1 AND arrived = 1)
                                THEN octet_length(prompt) ELSE 0 END
                         FROM messages WHERE rowid > ?1 ORDER BY rowid LIMIT ?2",
                    )?;
                    statement.query_map(params![after, max_rows], |row| Ok((row.get(0)?, row.get(1)?)))?.collect::<Result<_, _>>()?
                };
                let Some((upto, bytes)) = upto_within(&sizes, max_bytes) else {
                    return Ok((blanked, writes));
                };
                if bytes > 0 {
                    blanked += db.execute(
                        "UPDATE messages SET prompt = ''
                         WHERE rowid > ?1 AND rowid <= ?2
                           AND ((steer = 0 AND answered = 1) OR (steer = 1 AND arrived = 1))
                           AND octet_length(prompt) > 0",
                        params![after, upto],
                    )?;
                    writes += 1;
                }
                after = upto;
            }
            std::thread::sleep(TIDY_PAUSE.max(started.elapsed()));
        }
    }

    /// Orders done before [`INBOX_KEEP_MS`] ago are let go, a batch at a
    /// time: an order the hub sends again later than that is long past its
    /// own retries. An order not done is never let go, nor one done since.
    /// How many.
    pub fn prune_done_inbox(&self, now_ms: i64) -> anyhow::Result<usize> {
        Ok(self.prune_done_inbox_budget(now_ms, INBOX_KEEP_MS, PRUNE_INBOX_BATCH)?.0)
    }

    /// [`Store::prune_done_inbox`], keeping what was done within `keep_ms`,
    /// each write over at most `max_rows` rows. How many were let go, and in
    /// how many writes.
    fn prune_done_inbox_budget(&self, now_ms: i64, keep_ms: i64, max_rows: i64) -> anyhow::Result<(usize, usize)> {
        let cutoff = now_ms.saturating_sub(keep_ms);
        let mut pruned = 0usize;
        let mut writes = 0usize;
        let mut after = 0i64;
        loop {
            let started = std::time::Instant::now();
            {
                let db = self.db();
                let rows: Vec<(i64, bool)> = {
                    let mut statement = db.prepare_cached("SELECT rowid, done = 1 AND at < ?3 FROM inbox WHERE rowid > ?1 ORDER BY rowid LIMIT ?2")?;
                    statement.query_map(params![after, max_rows, cutoff], |row| Ok((row.get(0)?, row.get(1)?)))?.collect::<Result<_, _>>()?
                };
                let Some(upto) = rows.last().map(|(rowid, _)| *rowid) else {
                    return Ok((pruned, writes));
                };
                // A batch with nothing to let go is not written.
                if rows.iter().any(|(_, old)| *old) {
                    pruned += db.execute(
                        "DELETE FROM inbox WHERE rowid > ?1 AND rowid <= ?2 AND done = 1 AND at < ?3",
                        params![after, upto, cutoff],
                    )?;
                    writes += 1;
                }
                after = upto;
            }
            std::thread::sleep(TIDY_PAUSE.max(started.elapsed()));
        }
    }

    /// A file from before, which keeps its freed pages for good
    /// (`auto_vacuum` none), is changed over once to give them back a slice
    /// at a time ([`Store::incremental_vacuum`]): rewritten whole, the store
    /// held all the while. Only past the trial (a binary rolled back to
    /// reads it the same), and only while what it holds is at most
    /// [`VACUUM_MAX_LIVE_BYTES`], so the store is never held for minutes,
    /// and while the disk beside it and the temporary folder each have room
    /// for two copies of it and a margin. One that fails is not tried again
    /// for [`VACUUM_RETRY_MS`], in this run or the next. Whether it was
    /// changed over.
    pub fn enable_incremental_vacuum(&self) -> anyhow::Result<bool> {
        self.enable_incremental_vacuum_with(VACUUM_MAX_LIVE_BYTES, VACUUM_BUSY, crate::node::now_ms(), free_bytes)
    }

    /// The store's own wait on a busy file is put back as it was, the log
    /// folded back as far as it can be, and a failure noted, however the
    /// rewrite ends.
    fn enable_incremental_vacuum_with(
        &self,
        max_live_bytes: u64,
        busy: std::time::Duration,
        now_ms: i64,
        free_bytes: impl Fn(&Path) -> std::io::Result<u128>,
    ) -> anyhow::Result<bool> {
        use std::sync::atomic::Ordering;
        if !self.contracting() {
            return Ok(false);
        }
        let failed_at = self.vacuum_failed_at.load(Ordering::Acquire);
        if failed_at > 0 && (0..VACUUM_RETRY_MS).contains(&now_ms.saturating_sub(failed_at)) {
            tracing::debug!(failed_at, "the node's file's change-over failed within a day: not tried again yet");
            return Ok(false);
        }
        let started = std::time::Instant::now();
        let db = self.db();
        let mode: i64 = db.pragma_query_value(None, "auto_vacuum", |row| row.get(0))?;
        if mode == AUTO_VACUUM_INCREMENTAL {
            return Ok(false);
        }
        let tried_at: Option<i64> = db
            .query_row("SELECT value FROM meta WHERE key = ?1", [VACUUM_TRIED_KEY], |row| row.get::<_, String>(0))
            .optional()?
            .and_then(|value| value.parse().ok());
        if let Some(tried_at) = tried_at
            && (0..VACUUM_RETRY_MS).contains(&now_ms.saturating_sub(tried_at))
        {
            tracing::debug!(tried_at, "the node's file's change-over failed within a day: not tried again yet");
            return Ok(false);
        }
        let (pages, free, page_size) = page_counts(&db)?;
        let live_bytes = pages.saturating_sub(free).saturating_mul(page_size);
        if live_bytes > max_live_bytes {
            self.vacuum_put_off("the node's file holds too much to rewrite at once: its freed pages are kept", live_bytes, free, pages, None);
            return Ok(false);
        }
        // A copy of it is written in the temporary folder, then all of it
        // through the write-ahead log beside it: room for both, and more.
        let needed = u128::from(live_bytes) * 2 + u128::from(VACUUM_FREE_MARGIN);
        let beside = self.path.parent().filter(|dir| !dir.as_os_str().is_empty()).unwrap_or(Path::new("."));
        let temp = std::env::temp_dir();
        for dir in [beside, temp.as_path()] {
            match free_bytes(dir) {
                Ok(available) if available >= needed => {}
                Ok(available) => {
                    self.vacuum_put_off("too little room on the disk to rewrite the node's file: its freed pages are kept", live_bytes, free, pages, Some((dir, Ok(available))));
                    return Ok(false);
                }
                Err(err) => {
                    self.vacuum_put_off("the room on the disk could not be read: the node's file is not rewritten", live_bytes, free, pages, Some((dir, Err(err))));
                    return Ok(false);
                }
            }
        }
        let rewritten = {
            // In write-ahead mode the rewrite waits only on another writer
            // (a walk on the read-only connection reads on beside it).
            let _busy = BusyFor::set(&db, busy)?;
            db.pragma_update(None, "auto_vacuum", "INCREMENTAL").and_then(|()| db.execute_batch("VACUUM;"))
        };
        checkpoint_now(&db);
        if let Err(err) = rewritten {
            self.vacuum_failed_at.store(now_ms.max(1), Ordering::Release);
            // For the next run too; a full disk may refuse even this.
            if let Err(noted) = db.execute(
                "INSERT INTO meta (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = ?2",
                params![VACUUM_TRIED_KEY, now_ms.to_string()],
            ) {
                tracing::debug!(error = %noted, "the failed change-over could not be noted in the file");
            }
            return Err(err.into());
        }
        // Rewritten whole, with deleted content zeroed (`secure_delete`, set
        // at its open): nothing a binary from before freed is left in it, so
        // no sleep rewrites it again ([`Store::scrub_for_sleep`]). Not noted
        // (a full disk): the first sleep rewrites it, as before.
        if let Err(err) = db.execute("INSERT INTO meta (key, value) VALUES (?1, '1') ON CONFLICT (key) DO UPDATE SET value = '1'", [SECURE_DELETE_VACUUMED_KEY]) {
            tracing::warn!(error = %err, "the node's file was rewritten, but that could not be noted: its first sleep rewrites it again");
        }
        let after_pages = page_counts(&db).ok().map(|(pages, _, _)| pages);
        tracing::info!(
            before_pages = pages,
            after_pages = ?after_pages,
            freelist_before = free,
            live_bytes,
            ms = started.elapsed().as_millis() as u64,
            "the node's file now gives back its freed pages"
        );
        Ok(true)
    }

    /// A change-over put off: said once a run, then only at debug.
    fn vacuum_put_off(&self, why: &str, live_bytes: u64, freelist_count: u64, page_count: u64, disk: Option<(&Path, std::io::Result<u128>)>) {
        let (dir, available, error) = match &disk {
            Some((dir, Ok(available))) => (Some(dir.display().to_string()), Some(*available), None),
            Some((dir, Err(err))) => (Some(dir.display().to_string()), None, Some(err.to_string())),
            None => (None, None, None),
        };
        if self.warned_vacuum_skip.swap(true, std::sync::atomic::Ordering::AcqRel) {
            tracing::debug!(live_bytes, freelist_count, page_count, dir = ?dir, available = ?available, error = ?error, "{why}");
        } else {
            tracing::warn!(live_bytes, freelist_count, page_count, dir = ?dir, available = ?available, error = ?error, "{why}");
        }
    }

    /// The start's tidying of the file is through ([`Store::tidy_done`]).
    pub fn mark_tidy_done(&self) {
        self.tidy_done.store(true, std::sync::atomic::Ordering::Release);
    }

    /// Whether the start's tidying of the file is through: the retention
    /// sweep changes the file over ([`Store::enable_incremental_vacuum`])
    /// only then.
    pub fn tidy_done(&self) -> bool {
        self.tidy_done.load(std::sync::atomic::Ordering::Acquire)
    }

    /// The write-ahead log folded back into the file and cut, unless a walk
    /// is under way on the read-only connection: never waited on.
    pub fn checkpoint_wal(&self) {
        checkpoint_now(&self.db());
    }

    /// The file's freed pages given back to the disk, a slice at a time,
    /// the store free between slices. Nothing on a file that keeps them
    /// ([`Store::enable_incremental_vacuum`]) or has few. How many pages.
    pub fn incremental_vacuum(&self) -> anyhow::Result<u64> {
        self.incremental_vacuum_budget(VACUUM_SLICE_PAGES, VACUUM_MAX_SLICES_PER_PASS, VACUUM_MIN_FREELIST_PAGES)
    }

    /// [`Store::incremental_vacuum`], `slice_pages` a slice, at most
    /// `max_slices` of them, and none with fewer than `min_freelist_pages`
    /// free.
    fn incremental_vacuum_budget(&self, slice_pages: u64, max_slices: usize, min_freelist_pages: u64) -> anyhow::Result<u64> {
        // `incremental_vacuum(0)` gives back every freed page at once.
        debug_assert!(slice_pages > 0);
        if slice_pages == 0 {
            return Ok(0);
        }
        {
            let db = self.db();
            let mode: i64 = db.pragma_query_value(None, "auto_vacuum", |row| row.get(0))?;
            let free: i64 = db.pragma_query_value(None, "freelist_count", |row| row.get(0))?;
            if mode != AUTO_VACUUM_INCREMENTAL || (free.max(0) as u64) < min_freelist_pages {
                return Ok(0);
            }
        }
        let mut reclaimed = 0u64;
        for _ in 0..max_slices {
            let started = std::time::Instant::now();
            {
                let db = self.db();
                let before: i64 = db.pragma_query_value(None, "freelist_count", |row| row.get(0))?;
                if before <= 0 {
                    break;
                }
                // One row for each page it gives back, each given back as it
                // is stepped to: every row is stepped.
                let mut statement = db.prepare(&format!("PRAGMA incremental_vacuum({slice_pages})"))?;
                let mut rows = statement.query([])?;
                while rows.next()?.is_some() {}
                drop(rows);
                drop(statement);
                let after: i64 = db.pragma_query_value(None, "freelist_count", |row| row.get(0))?;
                let slice = before.saturating_sub(after).max(0) as u64;
                if slice == 0 {
                    break;
                }
                reclaimed += slice;
            }
            std::thread::sleep(TIDY_PAUSE.max(started.elapsed()));
        }
        if reclaimed > 0 {
            checkpoint_now(&self.db());
        }
        Ok(reclaimed)
    }

    /// The frames of orders done, blanked once for each file. The mark is
    /// the one Wave L4 left on a file it shrank at its start, so a file it
    /// shrank is not walked again.
    fn blank_once(&self) -> anyhow::Result<usize> {
        const DONE: &str = "tool_catalogs_v1";
        if self.meta(DONE)?.is_some() {
            return Ok(0);
        }
        let blanked = self.blank_done_frames()?;
        self.set_meta(DONE, "1")?;
        Ok(blanked)
    }

    /// The frames of orders done, blanked a batch at a time. How many were
    /// blanked.
    fn blank_done_frames(&self) -> anyhow::Result<usize> {
        Ok(self.blank_done_frames_budget(BLANK_BATCH, BLANK_BYTES)?.0)
    }

    /// The frames of orders done, blanked a batch at a time, each batch its
    /// own write: at most `max_rows` rows, and no more of the done frames'
    /// bytes than `max_bytes` (a single larger frame is a batch alone, so
    /// every batch goes on). A frame's size is read without reading the
    /// frame. After each batch the store is left free at least as long as
    /// the batch held it. How many were blanked, and in how many writes.
    fn blank_done_frames_budget(
        &self,
        max_rows: i64,
        max_bytes: usize,
    ) -> anyhow::Result<(usize, usize)> {
        let mut blanked = 0usize;
        let mut writes = 0usize;
        let mut after = 0i64;
        loop {
            let started = std::time::Instant::now();
            {
                let db = self.db();
                let sizes: Vec<(i64, i64)> = {
                    let mut statement = db.prepare_cached(
                        "SELECT rowid, CASE WHEN done = 1 THEN octet_length(frame) ELSE 0 END FROM inbox WHERE rowid > ?1 ORDER BY rowid LIMIT ?2",
                    )?;
                    statement
                        .query_map(params![after, max_rows], |row| {
                            Ok((row.get(0)?, row.get(1)?))
                        })?
                        .collect::<Result<_, _>>()?
                };
                let Some((upto, bytes)) = upto_within(&sizes, max_bytes) else {
                    return Ok((blanked, writes));
                };
                // A batch with no done frame left whole is not written.
                if bytes > 0 {
                    blanked += db.execute(
                        "UPDATE inbox SET frame = '' WHERE rowid > ?1 AND rowid <= ?2 AND done = 1 AND octet_length(frame) > 0",
                        params![after, upto],
                    )?;
                    writes += 1;
                }
                after = upto;
            }
            std::thread::sleep(TIDY_PAUSE.max(started.elapsed()));
        }
    }

    /// A list no thread names any longer (its thread is gone, or has
    /// another) is let go, unless an order not yet done names it (it is
    /// done again at start) or this run kept it or named a thread's by it.
    /// The threads' rows are read a batch at a time; the lists are let go
    /// in one write, with the unfinished orders read in the same. How many.
    fn forget_unnamed_catalogs(&self) -> anyhow::Result<usize> {
        let mut named: HashSet<String> = HashSet::new();
        let mut after = 0i64;
        loop {
            let started = std::time::Instant::now();
            let rows: Vec<(i64, Option<String>)> = {
                let db = self.db();
                let mut statement = db.prepare_cached("SELECT rowid, tools_hash FROM threads WHERE rowid > ?1 ORDER BY rowid LIMIT ?2")?;
                statement
                    .query_map(params![after, NAMED_BATCH], |row| {
                        Ok((row.get(0)?, row.get(1)?))
                    })?
                    .collect::<Result<_, _>>()?
            };
            let Some(last) = rows.last().map(|(rowid, _)| *rowid) else {
                break;
            };
            named.extend(rows.into_iter().filter_map(|(_, hash)| hash));
            after = last;
            std::thread::sleep(TIDY_PAUSE.max(started.elapsed()));
        }
        let db = self.db();
        // Read with the store held, so a list kept from here on is kept.
        named.extend(self.touched().iter().cloned());
        let keep = serde_json::to_string(&named)?;
        Ok(db.execute(
            "DELETE FROM tool_catalogs WHERE hash NOT IN (SELECT value FROM json_each(?1))
             AND hash NOT IN (SELECT json_extract(frame, '$.hash') FROM inbox WHERE done = 0 AND json_valid(frame)
                 AND json_extract(frame, '$.frame') = 'tools_ref' AND json_extract(frame, '$.hash') IS NOT NULL)",
            [keep],
        )?)
    }

    /// `db` if no one holds it now, else `None`, never waiting.
    fn try_db(&self) -> Option<std::sync::MutexGuard<'_, Connection>> {
        match self.db.try_lock() {
            Ok(db) => Some(db),
            Err(std::sync::TryLockError::Poisoned(poisoned)) => Some(poisoned.into_inner()),
            Err(std::sync::TryLockError::WouldBlock) => None,
        }
    }

    fn folders(&self) -> std::sync::RwLockReadGuard<'_, HashMap<ThreadId, String>> {
        self.folders.read().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Only while `db` is held (or with no look at `db` after it).
    fn folders_mut(&self) -> std::sync::RwLockWriteGuard<'_, HashMap<ThreadId, String>> {
        self.folders.write().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Notes the folder a thread's row names, unless it is noted: only
    /// while `db` is held, so a thread forgotten meanwhile is never noted.
    fn note_folder(&self, thread: &ThreadId, folder: &str) {
        if self.folders().contains_key(thread) {
            return;
        }
        self.folders_mut().entry(thread.clone()).or_insert_with(|| folder.to_owned());
    }

    fn parents(&self) -> std::sync::RwLockReadGuard<'_, HashMap<ThreadId, Option<ThreadId>>> {
        self.parents.read().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Only while `db` is held.
    fn parents_mut(&self) -> std::sync::RwLockWriteGuard<'_, HashMap<ThreadId, Option<ThreadId>>> {
        self.parents.write().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Notes the parent a thread's row names, over whatever was noted: only
    /// while `db` is held, so a thread forgotten meanwhile is never noted.
    fn note_parent(&self, thread: &ThreadId, parent: Option<&ThreadId>) {
        if self.parents().get(thread).is_some_and(|noted| noted.as_ref() == parent) {
            return;
        }
        self.parents_mut().insert(thread.clone(), parent.cloned());
    }

    /// Takes `thread`'s parent out of memory, as it is after a restart: for a
    /// test that starts cold, or that wrote the row's parent past the store.
    #[cfg(test)]
    pub(crate) fn uncache_parent_for_test(&self, thread: &ThreadId) {
        let _db = self.db();
        self.parents_mut().remove(thread);
    }

    /// `db` itself, held by a test for as long as it likes: what a busy
    /// file does to everyone else waiting for it.
    #[cfg(test)]
    pub(crate) fn hold_db_for_test(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.db()
    }

    /// Says a piece was kept, as [`Store::append`] does: for a test that
    /// keeps one with the connection it holds.
    #[cfg(test)]
    pub(crate) fn spool_written_for_test(&self) {
        self.spool_rev.fetch_add(1, std::sync::atomic::Ordering::Release);
    }

    fn touched(&self) -> std::sync::MutexGuard<'_, HashSet<String>> {
        self.touched
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Notes a list this run keeps or names a thread's by: before the write,
    /// so the tidying never sees the list without the note.
    fn touch(&self, hash: &str) {
        self.touched().insert(hash.to_owned());
    }

    fn db(&self) -> std::sync::MutexGuard<'_, Connection> {
        #[cfg(test)]
        let _waits = self.waiting.asked(&self.db);
        self.db.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The connection for reads that walk every row: the read-only one,
    /// apart from `db`, so a slow walk never holds up a write or a look at
    /// one thread; `db` where there is none. Never taken while `db` is
    /// held, nor `db` while this is.
    fn scan(&self) -> std::sync::MutexGuard<'_, Connection> {
        match &self.scan_db {
            Some(scan) => scan.lock().unwrap_or_else(std::sync::PoisonError::into_inner),
            None => self.db(),
        }
    }

    pub fn meta(&self, key: &str) -> anyhow::Result<Option<String>> {
        Ok(self
            .db()
            .query_row("SELECT value FROM meta WHERE key = ?1", [key], |row| row.get(0))
            .optional()?)
    }

    /// The folders kept by [`Store::defer_sweeps`], oldest first.
    pub fn deferred_sweeps(&self) -> anyhow::Result<Vec<DeferredSweep>> {
        Ok(self.meta(DEFERRED_SWEEPS_KEY)?.map(|kept| serde_json::from_str(&kept)).transpose()?.unwrap_or_default())
    }

    /// Keeps `folders`, where the checkpoints of `thread`, being removed, could
    /// not be let go ([`crate::checkpoints::forget_for_removal`]), for a later
    /// sweep: each once, as the newest, [`DEFERRED_SWEEPS_MOST`] in all. One
    /// kept already for other threads is kept for those too, but for those gone
    /// from here since: whichever sweep `thread` waits for takes theirs with it.
    pub fn defer_sweeps(&self, thread: &ThreadId, folders: &[String]) -> anyhow::Result<()> {
        self.change_deferred_sweeps(|tx, kept| {
            let mut is_here = tx.prepare(THREAD_EXISTS_SQL)?;
            for folder in folders {
                let before = match kept.iter().position(|other| other.folder == *folder) {
                    Some(at) => kept.remove(at).threads,
                    None => Vec::new(),
                };
                let mut waits = Vec::with_capacity(before.len() + 1);
                for other in before {
                    if other != *thread && is_here.exists([other.as_str()])? {
                        waits.push(other);
                    }
                }
                waits.push(thread.clone());
                kept.push(DeferredSweep { folder: folder.clone(), threads: waits });
            }
            let over = kept.len().saturating_sub(DEFERRED_SWEEPS_MOST);
            if over > 0 {
                tracing::warn!(folders = ?&kept[..over], "too many folders wait to be swept of removed threads' checkpoints: the oldest are left as they are");
                kept.drain(..over);
            }
            Ok(())
        })
    }

    /// `folder` was swept of what the threads `gone` left there: it waits for no
    /// sweep any more, but for the other threads it is kept for.
    pub fn settle_deferred_sweep(&self, folder: &str, gone: &[ThreadId]) -> anyhow::Result<()> {
        self.change_deferred_sweeps(|_, kept| {
            if let Some(at) = kept.iter().position(|other| other.folder == folder) {
                kept[at].threads.retain(|thread| !gone.contains(thread));
                if kept[at].threads.is_empty() {
                    kept.remove(at);
                }
            }
            Ok(())
        })
    }

    fn change_deferred_sweeps(&self, change: impl FnOnce(&Connection, &mut Vec<DeferredSweep>) -> anyhow::Result<()>) -> anyhow::Result<()> {
        self.change_kept(DEFERRED_SWEEPS_KEY, "the folders waiting to be swept of removed threads' checkpoints do not read: they are forgotten, and what was left there may stay", change)
    }

    /// The threads kept by [`Store::defer_worktree_removal`], oldest first.
    pub fn deferred_worktree_removals(&self) -> anyhow::Result<Vec<ThreadId>> {
        Ok(self.meta(DEFERRED_WORKTREE_REMOVALS_KEY)?.map(|kept| serde_json::from_str(&kept)).transpose()?.unwrap_or_default())
    }

    /// Keeps `thread`, being removed, whose worktree could not go with it, for a
    /// later sweep to take ([`crate::retention`]): once, as the newest,
    /// [`DEFERRED_WORKTREE_REMOVALS_MOST`] in all. That its member removed it is
    /// said here alone, never in its folder, which a VM may write.
    pub fn defer_worktree_removal(&self, thread: &ThreadId) -> anyhow::Result<()> {
        self.change_deferred_worktree_removals(|kept| {
            kept.retain(|other| other != thread);
            kept.push(thread.clone());
            let over = kept.len().saturating_sub(DEFERRED_WORKTREE_REMOVALS_MOST);
            if over > 0 {
                tracing::warn!(threads = ?&kept[..over], "too many removed threads' worktrees wait to go: the oldest go only where nothing in them is lost");
                kept.drain(..over);
            }
        })
    }

    /// The worktree of `thread`, removed, is gone: it waits for no sweep.
    pub fn settle_deferred_worktree_removal(&self, thread: &ThreadId) -> anyhow::Result<()> {
        self.change_deferred_worktree_removals(|kept| kept.retain(|other| other != thread))
    }

    fn change_deferred_worktree_removals(&self, change: impl FnOnce(&mut Vec<ThreadId>)) -> anyhow::Result<()> {
        self.change_kept(DEFERRED_WORKTREE_REMOVALS_KEY, "the removed threads whose worktrees wait to go do not read: they are forgotten, and their worktrees go only where nothing in them is lost", |_, kept| {
            change(kept);
            Ok(())
        })
    }

    /// Reads the list kept in `meta` under `key`, changes it and writes it back
    /// in one step. One that does not read is taken as empty, warned of with
    /// what is `lost` by that, and written over.
    fn change_kept<T: serde::Serialize + serde::de::DeserializeOwned>(&self, key: &str, lost: &str, change: impl FnOnce(&Connection, &mut Vec<T>) -> anyhow::Result<()>) -> anyhow::Result<()> {
        let mut db = self.db();
        let tx = db.transaction()?;
        let said: Option<String> = tx.query_row("SELECT value FROM meta WHERE key = ?1", [key], |row| row.get(0)).optional()?;
        let mut kept: Vec<T> = match said.as_deref().map(serde_json::from_str).transpose() {
            Ok(kept) => kept.unwrap_or_default(),
            Err(err) => {
                tracing::warn!(error = %err, "{lost}");
                Vec::new()
            }
        };
        change(&tx, &mut kept)?;
        if kept.is_empty() {
            tx.execute("DELETE FROM meta WHERE key = ?1", [key])?;
        } else {
            tx.execute(
                "INSERT INTO meta (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = ?2",
                [key, &serde_json::to_string(&kept)?],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn set_meta(&self, key: &str, value: &str) -> anyhow::Result<()> {
        self.db().execute(
            "INSERT INTO meta (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = ?2",
            [key, value],
        )?;
        Ok(())
    }

    /// Notes what the thread's next turn is told of background work that
    /// ended with its harness's process
    /// ([`crate::handoff::ended_work_note`], or
    /// [`crate::handoff::stopped_work_note`] where the node's stop ended it),
    /// after what it is owed already: kept until a turn told it shows output
    /// ([`Store::ended_work_shown`]), so one that never begins, whose harness
    /// fails to start, or that is told nothing (a compaction), leaves it to
    /// the next.
    pub fn note_ended_work(&self, thread: &ThreadId, note: &str) -> anyhow::Result<()> {
        self.db().execute(
            "INSERT INTO meta (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = value || char(10) || char(10) || ?2",
            params![format!("{ENDED_WORK_META}{}", thread.as_str()), note],
        )?;
        Ok(())
    }

    /// What the thread's next turn is owed of [`Store::note_ended_work`].
    pub fn ended_work(&self, thread: &ThreadId) -> anyhow::Result<Option<String>> {
        self.meta(&format!("{ENDED_WORK_META}{}", thread.as_str()))
    }

    /// The thread's turn `message` starts is about to be given `told` of what
    /// it is owed (none: it is told nothing of it, as a compaction): noted in
    /// place of the turn told before, still owed until this one shows output
    /// ([`Store::ended_work_shown`]). `again`: the message was noted before
    /// and its turn is not over. What it was told first stands then: the
    /// engine may have it with that prompt, and work that ended since is
    /// forgotten only once a turn was told of it.
    pub fn tell_ended_work(&self, thread: &ThreadId, message: &str, told: Option<&str>, again: bool) -> anyhow::Result<()> {
        let mut db = self.db();
        let tx = db.transaction()?;
        if again && told_ended_work(&tx, thread)?.is_some_and(|last| last.message == message && !last.shown) {
            return Ok(());
        }
        let told = told.map(|text| ToldEndedWork { message: message.to_owned(), text: text.to_owned(), shown: false });
        set_told_ended_work(&tx, thread, told.as_ref())?;
        tx.commit()?;
        Ok(())
    }

    /// The turn of `messages` showed output: its harness has the prompt. What
    /// one of them was told of ended work is forgotten, only as it was told
    /// (what was noted since stays owed), and kept aside in case its run is
    /// refused after all ([`Store::run_refused`]).
    pub fn ended_work_shown(&self, thread: &ThreadId, messages: &[String]) -> anyhow::Result<()> {
        let mut db = self.db();
        let tx = db.transaction()?;
        let Some(mut told) = told_ended_work(&tx, thread)?.filter(|told| !told.shown && messages.contains(&told.message)) else {
            return Ok(());
        };
        let owed = owed_ended_work(&tx, thread)?.unwrap_or_default();
        if let Some(rest) = owed.strip_prefix(told.text.as_str()) {
            set_owed_ended_work(&tx, thread, rest.strip_prefix("\n\n").unwrap_or(rest))?;
        }
        told.shown = true;
        set_told_ended_work(&tx, thread, Some(&told))?;
        tx.commit()?;
        Ok(())
    }

    /// Keep, for the node's next start, the threads whose background work
    /// this stop cuts ([`InterruptedBackground`]): in place of any kept
    /// before, none when `cut` is empty.
    pub fn keep_interrupted_background(&self, cut: &[InterruptedBackground]) -> anyhow::Result<()> {
        if cut.is_empty() {
            self.db().execute("DELETE FROM meta WHERE key = ?1", [INTERRUPTED_BACKGROUND_KEY])?;
            return Ok(());
        }
        self.set_meta(INTERRUPTED_BACKGROUND_KEY, &serde_json::to_string(cut)?)
    }

    /// What the last stop kept of the background work it cut
    /// ([`Store::keep_interrupted_background`]), as of `now` (milliseconds
    /// since 1970): read, never taken, so a start that dies before telling
    /// it tells it at the next (the note's key makes a second telling the
    /// same entry). It goes when the next stop keeps its own, or once all of
    /// it is older than [`INTERRUPTED_MAX_AGE_MS`] or unreadable.
    pub fn interrupted_background(&self, now: i64) -> anyhow::Result<Vec<InterruptedBackground>> {
        let Some(kept) = self.meta(INTERRUPTED_BACKGROUND_KEY)? else {
            return Ok(Vec::new());
        };
        let fresh: Vec<InterruptedBackground> = serde_json::from_str::<Vec<InterruptedBackground>>(&kept)
            .unwrap_or_default()
            .into_iter()
            .filter(|cut| cut.at <= 0 || now.saturating_sub(cut.at) <= INTERRUPTED_MAX_AGE_MS)
            .collect();
        if fresh.is_empty() {
            self.db().execute("DELETE FROM meta WHERE key = ?1", [INTERRUPTED_BACKGROUND_KEY])?;
        }
        Ok(fresh)
    }

    // --- threads -------------------------------------------------------------

    /// Adds a thread, unless it is here already. One the hub already holds
    /// pieces of (it ran elsewhere, [`Store::ack`] said how far) starts on
    /// from there: its first piece is numbered after the hub's last, and
    /// so is its first block, so nothing it says is taken for what came
    /// before.
    pub fn add_thread(&self, row: &ThreadRow) -> anyhow::Result<()> {
        let mut db = self.db();
        let tx = db.transaction()?;
        let base: u64 = tx
            .query_row("SELECT seq FROM thread_bases WHERE thread = ?1", [row.thread.as_str()], |r| r.get::<_, i64>(0))
            .optional()?
            .map(|seq| seq.max(0) as u64)
            .unwrap_or(0);
        let (acked, merge) = match base {
            0 => (0, row.merge.clone()),
            base => (base as i64, serde_json::to_string(&crate::entries::MergeState { seq: base, block: base, ..Default::default() })?),
        };
        let made = tx.execute(
            "INSERT OR IGNORE INTO threads (thread, chat, title, harness, model, folder, parent, token, quiet_after_ms, created_at, ask_before, effort, acked, merge, run_auth)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
            params![
                row.thread.as_str(),
                row.chat,
                row.title,
                row.harness,
                row.model,
                row.folder,
                row.parent.as_ref().map(|p| p.as_str().to_owned()),
                row.token,
                row.quiet_after_ms.map(|v| v as i64),
                row.created_at,
                ask_before_name(row.ask_before),
                row.effort,
                acked,
                merge,
                row.run_auth.map(crate::grants::RunAuth::as_str)
            ],
        )?;
        if made > 0 {
            Self::note_chat(&tx, &row.thread, &row.chat)?;
        }
        tx.commit()?;
        // Only a row made now: one already here keeps the folder and the
        // parent it has.
        if made > 0 {
            self.folders_mut().insert(row.thread.clone(), row.folder.clone());
            self.parents_mut().insert(row.thread.clone(), row.parent.clone());
        }
        drop(db);
        Ok(())
    }

    /// `thread` runs in `chat` from now ([`Store::chats_of_thread`]), in the
    /// same step as the row that says so. What is owed of it stays owed.
    fn note_chat(db: &Connection, thread: &ThreadId, chat: &str) -> rusqlite::Result<()> {
        if !chat.is_empty() {
            db.prepare_cached("INSERT OR IGNORE INTO thread_chats (thread_id, chat_id) VALUES (?1, ?2)")?.execute([thread.as_str(), chat])?;
        }
        Ok(())
    }

    fn read_thread(row: &rusqlite::Row<'_>) -> rusqlite::Result<ThreadRow> {
        let thread: String = row.get(0)?;
        let parent: Option<String> = row.get(6)?;
        let bad = |text: &str| {
            rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, format!("not a thread id: {text}").into())
        };
        Ok(ThreadRow {
            thread: ThreadId::parse(&thread).map_err(|_| bad(&thread))?,
            chat: row.get(1)?,
            title: row.get(2)?,
            harness: row.get(3)?,
            model: row.get(4)?,
            folder: row.get(5)?,
            parent: match parent {
                Some(text) => Some(ThreadId::parse(&text).map_err(|_| bad(&text))?),
                None => None,
            },
            token: row.get(7)?,
            merge: row.get(8)?,
            quiet_after_ms: row.get::<_, Option<i64>>(9)?.map(|v| v as u64),
            created_at: row.get(10)?,
            ask_before: ask_before_named(&row.get::<_, String>(11)?),
            effort: row.get(12)?,
            run_auth: row.get::<_, Option<String>>(13)?.as_deref().and_then(crate::grants::RunAuth::parse),
        })
    }

    /// A thread's whole row by `column`, its folder and parent noted while
    /// `db` is still held. Where there is no row or it does not read, the
    /// parent noted of `by_thread`, the thread looked for by its id, is
    /// dropped, as [`Store::thread_parent`] drops it.
    fn thread_where(&self, column: &str, value: &str, by_thread: Option<&ThreadId>) -> anyhow::Result<Option<ThreadRow>> {
        let sql = format!("SELECT {} FROM threads WHERE {column} = ?1", Self::THREAD_COLUMNS);
        let db = self.db();
        let read = db.query_row(&sql, [value], Self::read_thread).optional();
        match &read {
            Ok(Some(row)) => {
                self.note_folder(&row.thread, &row.folder);
                self.note_parent(&row.thread, row.parent.as_ref());
            }
            Ok(None) | Err(_) => {
                if let Some(thread) = by_thread {
                    self.parents_mut().remove(thread);
                }
            }
        }
        drop(db);
        Ok(read?)
    }

    /// The folder `thread` works in, from memory alone: `None` when it is
    /// not noted (yet), never a wait on `db`.
    pub fn thread_folder_cached(&self, thread: &ThreadId) -> Option<String> {
        self.folders().get(thread).cloned()
    }

    /// The folder `thread` works in, `None` when the thread is not here.
    /// From memory when noted; else its row's folder alone is read (stored
    /// before its list of tools, so the list is never walked), and noted.
    pub fn thread_folder(&self, thread: &ThreadId) -> anyhow::Result<Option<String>> {
        if let Some(folder) = self.thread_folder_cached(thread) {
            return Ok(Some(folder));
        }
        let db = self.db();
        let folder: Option<String> =
            db.query_row("SELECT folder FROM threads WHERE thread = ?1", [thread.as_str()], |row| row.get(0)).optional()?;
        if let Some(folder) = &folder {
            self.note_folder(thread, folder);
        }
        drop(db);
        Ok(folder)
    }

    const THREAD_COLUMNS: &'static str =
        "thread, chat, title, harness, model, folder, parent, token, merge, quiet_after_ms, created_at, ask_before, effort, run_auth";

    pub fn thread(&self, thread: &ThreadId) -> anyhow::Result<Option<ThreadRow>> {
        self.thread_where("thread", thread.as_str(), Some(thread))
    }

    /// Whether `thread`'s row is here, by the primary key's index alone: no
    /// row of the table is read, so never its list of tools. It finds the
    /// rows [`Store::thread`] looks for, by exactly the same id; a row found
    /// here may still fail to be read whole there (a value in it that does
    /// not read back, such as a parent that is no thread id). On `db`, as a
    /// look at one thread is, so a walk on the other connection never holds
    /// it up.
    pub fn thread_exists(&self, thread: &ThreadId) -> anyhow::Result<bool> {
        let found: Option<i64> = self.db().query_row(THREAD_EXISTS_SQL, [thread.as_str()], |row| row.get(0)).optional()?;
        Ok(found.is_some())
    }

    /// A thread's whole row, as [`Store::thread`] reads it, for the task
    /// that is to follow it ([`crate::threads::ensure`]): on the read-only
    /// connection the walks use (`scan`), so reading its list of
    /// tools (some hundreds of KB) never holds up a write or a look at one
    /// thread on `db`, nor waits on a write under way there. `db` where no
    /// such connection is open. Its folder is not noted: that is noted under
    /// `db` alone, so no write can be overtaken by a stale read.
    pub fn thread_for_follow(&self, thread: &ThreadId) -> anyhow::Result<Option<ThreadRow>> {
        let sql = format!("SELECT {} FROM threads WHERE thread = ?1", Self::THREAD_COLUMNS);
        let db = self.scan();
        let row = db.query_row(&sql, [thread.as_str()], Self::read_thread).optional()?;
        Ok(row)
    }

    pub fn thread_of_chat(&self, chat: &str) -> anyhow::Result<Option<ThreadRow>> {
        self.thread_where("chat", chat, None)
    }

    /// The id of the thread whose engine chat is `chat`, as
    /// [`Store::thread_of_chat`] finds it, without reading the rest of its
    /// row (nor its list of tools, some hundreds of KB): for the runtime's
    /// workers, which need the id alone. On `db`, as a look at one thread is,
    /// so a walk on the other connection never holds it up; its folder is
    /// not noted. An id stored that is no thread id is an error.
    pub fn thread_id_of_chat(&self, chat: &str) -> anyhow::Result<Option<ThreadId>> {
        let id = self.db().query_row(THREAD_ID_OF_CHAT_SQL, [chat], |row| Self::read_thread_id(row, 0)).optional()?;
        Ok(id)
    }

    /// The parent of `thread`, as [`Store::thread`] reads it, without reading
    /// the rest of its row (nor its list of tools): `None` for a thread not
    /// here and for one with no parent ([`Store::thread_parent_lookup`] tells
    /// them apart).
    pub fn thread_parent(&self, thread: &ThreadId) -> anyhow::Result<Option<ThreadId>> {
        Ok(match self.thread_parent_lookup(thread)? {
            ThreadParent::Missing | ThreadParent::None => None,
            ThreadParent::Some(parent) => Some(parent),
        })
    }

    /// What `thread`'s row says of its parent, or that there is no row. A
    /// parent stored that is no thread id is an error, as it is to
    /// [`Store::thread`]. Always the row itself, on `db`, as
    /// [`Store::thread_id_of_chat`], never what is noted; its folder is not
    /// noted. What the row says is noted for
    /// [`Store::thread_parent_cached`] while `db` is still held, and what was
    /// noted is dropped where there is no row or it does not read.
    pub fn thread_parent_lookup(&self, thread: &ThreadId) -> anyhow::Result<ThreadParent> {
        let db = self.db();
        let read = db
            .query_row(THREAD_PARENT_SQL, [thread.as_str()], |row| match row.get::<_, Option<String>>(0)? {
                Some(_) => Self::read_thread_id(row, 0).map(Some),
                None => Ok(None),
            })
            .optional();
        match &read {
            Ok(Some(parent)) => self.note_parent(thread, parent.as_ref()),
            Ok(None) | Err(_) => {
                self.parents_mut().remove(thread);
            }
        }
        drop(db);
        Ok(match read? {
            None => ThreadParent::Missing,
            Some(None) => ThreadParent::None,
            Some(Some(parent)) => ThreadParent::Some(parent),
        })
    }

    /// The parent of `thread`, from memory alone, never a wait on `db`. One
    /// not noted (yet) is [`CachedParent::Unknown`], which says nothing of
    /// whether it has a parent: [`Store::thread_parent`] does.
    pub fn thread_parent_cached(&self, thread: &ThreadId) -> CachedParent {
        match self.parents().get(thread) {
            None => CachedParent::Unknown,
            Some(None) => CachedParent::None,
            Some(Some(parent)) => CachedParent::Some(parent.clone()),
        }
    }

    /// Every thread's whole row. Reads `effort`, stored after each row's
    /// list of tools, so it walks every list (a few hundred KB a row, many
    /// seconds on a busy node's file): the node as it starts, and anything
    /// in the background, reads [`Store::startup_threads`],
    /// [`Store::live_thread_ids`], [`Store::thread_chats`] or
    /// [`Store::thread_folders`] instead.
    pub fn threads(&self) -> anyhow::Result<Vec<ThreadRow>> {
        let sql = format!("SELECT {} FROM threads ORDER BY created_at, thread", Self::THREAD_COLUMNS);
        let db = self.scan();
        let mut statement = db.prepare(&sql)?;
        let rows = statement.query_map([], Self::read_thread)?.collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Every thread's id, engine chat and parent, in the order of
    /// [`Store::threads`], without reading any row's list of tools: what the
    /// node reads of its threads as it starts, before it connects.
    pub fn startup_threads(&self) -> anyhow::Result<Vec<StartupThread>> {
        let db = self.scan();
        let mut statement = db.prepare(STARTUP_THREADS_SQL)?;
        let rows = statement
            .query_map([], |row| {
                let parent: Option<String> = row.get(2)?;
                Ok(StartupThread {
                    thread: Self::read_thread_id(row, 0)?,
                    chat: row.get(1)?,
                    parent: match parent {
                        Some(text) => Some(ThreadId::parse(&text).map_err(|_| {
                            rusqlite::Error::FromSqlConversionFailure(2, rusqlite::types::Type::Text, format!("not a thread id: {text}").into())
                        })?),
                        None => None,
                    },
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Every followed thread's id, in the order of [`Store::live_threads`],
    /// without reading any row's list of tools.
    pub fn live_thread_ids(&self) -> anyhow::Result<Vec<ThreadId>> {
        let db = self.scan();
        let mut statement = db.prepare(LIVE_THREAD_IDS_SQL)?;
        let rows = statement.query_map([], |row| Self::read_thread_id(row, 0))?.collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Every thread here with its engine chat, in no order. Only columns
    /// stored before a row's list of tools are read, so the walk never
    /// reads the lists themselves (a few hundred KB a row).
    pub fn thread_chats(&self) -> anyhow::Result<Vec<(ThreadId, String)>> {
        self.thread_pairs("SELECT thread, chat FROM threads")
    }

    /// Every thread here with the folder it works in, in no order: as
    /// [`Store::thread_chats`], without reading the lists of tools.
    pub fn thread_folders(&self) -> anyhow::Result<Vec<(ThreadId, String)>> {
        self.thread_pairs("SELECT thread, folder FROM threads")
    }

    /// Every thread here with the folder it works in and the thread above it,
    /// in no order, in one read: as [`Store::thread_folders`], without
    /// reading the lists of tools.
    pub fn thread_folders_and_parents(&self) -> anyhow::Result<Vec<ThreadLine>> {
        let db = self.scan();
        let mut statement = db.prepare(THREAD_LINES_SQL)?;
        let rows = statement
            .query_map([], |row| {
                let parent = match row.get::<_, Option<String>>(2) {
                    Ok(None) => Ok(None),
                    Ok(Some(_)) => Self::read_thread_id(row, 2).map(Some),
                    Err(err) => Err(err),
                };
                Ok(ThreadLine { thread: Self::read_thread_id(row, 0)?, folder: row.get(1)?, parent: parent.map_err(|err| err.to_string()) })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// A number that is another once anything was written to the file since it
    /// was last read: while it is the same, a walk over the threads finds
    /// what it did. None where the walks have no connection of their own
    /// ([`Store::scan`]): SQLite does not count a connection's own writes.
    pub fn walks_version(&self) -> anyhow::Result<Option<i64>> {
        let Some(scan) = &self.scan_db else { return Ok(None) };
        let scan = scan.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok(Some(scan.query_row("PRAGMA data_version", [], |row| row.get(0))?))
    }

    fn thread_pairs(&self, sql: &str) -> anyhow::Result<Vec<(ThreadId, String)>> {
        let db = self.scan();
        let mut statement = db.prepare(sql)?;
        let rows = statement
            .query_map([], |row| Ok((Self::read_thread_id(row, 0)?, row.get::<_, String>(1)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    fn read_thread_id(row: &rusqlite::Row<'_>, at: usize) -> rusqlite::Result<ThreadId> {
        let text: String = row.get(at)?;
        ThreadId::parse(&text).map_err(|_| {
            rusqlite::Error::FromSqlConversionFailure(at, rusqlite::types::Type::Text, format!("not a thread id: {text}").into())
        })
    }

    /// Every helper under `thread` on this node, at any depth: its helpers,
    /// theirs, and so on, each once, nearest first.
    pub fn helpers_under(&self, thread: &ThreadId) -> anyhow::Result<Vec<ThreadRow>> {
        let sql = format!("SELECT {} FROM threads WHERE parent = ?1 ORDER BY created_at, thread", Self::THREAD_COLUMNS);
        let mut found: Vec<ThreadRow> = Vec::new();
        let mut seen: HashSet<ThreadId> = HashSet::from([thread.clone()]);
        let mut next = 0;
        let mut at = thread.clone();
        loop {
            let rows = {
                let db = self.scan();
                let mut statement = db.prepare(&sql)?;
                statement.query_map([at.as_str()], Self::read_thread)?.collect::<Result<Vec<_>, _>>()?
            };
            found.extend(rows.into_iter().filter(|row| seen.insert(row.thread.clone())));
            let Some(row) = found.get(next) else { break };
            at = row.thread.clone();
            next += 1;
        }
        Ok(found)
    }

    /// Whether a thread is being followed. After a crash, the threads that
    /// were are followed again, so nothing in their journals is left unread.
    pub fn set_live(&self, thread: &ThreadId, live: bool) -> anyhow::Result<()> {
        self.db().execute("UPDATE threads SET live = ?2 WHERE thread = ?1", params![thread.as_str(), live as i64])?;
        Ok(())
    }

    /// The thread's follower has ended with nothing of a turn left in its
    /// list: it is no longer followed, so the node's next start neither
    /// follows it again nor drops its stale hub rows (#9912). Kept followed
    /// when its list shows a turn open, or cannot be read: the next start
    /// reads its journal on. Kept too while a steer given past an action is
    /// still untaken ([`Store::note_untaken`]): a thread not followed has
    /// those forgotten as the next start puts it back
    /// ([`crate::drive::put_back`]), and the steer, already in the
    /// transcript, would be taken as arrived and never given again. True
    /// when the mark went.
    pub fn release_live(&self, thread: &ThreadId) -> anyhow::Result<bool> {
        let changed = self.db().execute(
            "UPDATE threads SET live = 0 WHERE thread = ?1 AND live = 1 AND json_valid(merge) AND COALESCE(json_extract(merge, '$.turn_open'), 0) = 0 \
             AND NOT EXISTS (SELECT 1 FROM untaken_steers WHERE thread = ?1)",
            [thread.as_str()],
        )?;
        Ok(changed == 1)
    }

    /// Every followed thread's whole row. As [`Store::threads`], it walks
    /// every such row's list of tools to read `effort`: the node as it
    /// starts reads [`Store::live_thread_ids`] instead.
    pub fn live_threads(&self) -> anyhow::Result<Vec<ThreadRow>> {
        let sql = format!("SELECT {} FROM threads WHERE live = 1 ORDER BY created_at, thread", Self::THREAD_COLUMNS);
        let db = self.scan();
        let mut statement = db.prepare(&sql)?;
        let rows = statement.query_map([], Self::read_thread)?.collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    // --- lifecycle, for the retention sweep ----------------------------------

    /// The thread was archived at `at_ms`: the retention sweep may take
    /// what it left once that is old enough. Whether it is followed (`live`)
    /// is its follower's alone to say.
    pub fn mark_archived(&self, thread: &ThreadId, at_ms: i64) -> anyhow::Result<()> {
        self.db().execute("UPDATE threads SET archived_at = ?2 WHERE thread = ?1", params![thread.as_str(), at_ms])?;
        Ok(())
    }

    /// The thread has a turn at `at_ms`: it is open again if it was archived.
    pub fn touch_active(&self, thread: &ThreadId, at_ms: i64) -> anyhow::Result<()> {
        self.db().execute(
            "UPDATE threads SET last_active_at = MAX(last_active_at, ?2), archived_at = NULL WHERE thread = ?1",
            params![thread.as_str(), at_ms],
        )?;
        Ok(())
    }

    /// When the thread was archived, if it is; none for an open thread or
    /// one not here.
    pub fn archived_at(&self, thread: &ThreadId) -> anyhow::Result<Option<i64>> {
        Ok(self
            .db()
            .query_row("SELECT archived_at FROM threads WHERE thread = ?1", [thread.as_str()], |row| row.get::<_, Option<i64>>(0))
            .optional()?
            .flatten())
    }

    /// The thread's last turn in ms (when it was made, if it never had
    /// one), as [`Store::doc_retention_chats`] reads it; none for a thread
    /// not here. On the writer's connection, for a look under the retention
    /// [`gate`](crate::retention::gate) to see a turn's
    /// [`Store::touch_active`] made just before it.
    pub fn last_active_at(&self, thread: &ThreadId) -> anyhow::Result<Option<i64>> {
        Ok(self
            .db()
            .query_row("SELECT COALESCE(NULLIF(last_active_at, 0), created_at) FROM threads WHERE thread = ?1", [thread.as_str()], |row| row.get::<_, Option<i64>>(0))
            .optional()?
            .flatten())
    }

    /// Every session a thread's harness ran, as `(harness, session)`.
    pub fn sessions_of_thread(&self, thread: &ThreadId) -> anyhow::Result<Vec<(String, String)>> {
        let db = self.db();
        let mut statement = db.prepare("SELECT harness, session FROM run_sessions WHERE thread = ?1 ORDER BY at, rowid")?;
        let rows = statement.query_map([thread.as_str()], |row| Ok((row.get(0)?, row.get(1)?)))?.collect::<Result<_, _>>()?;
        Ok(rows)
    }

    /// The session each thread here last started of each harness it ran,
    /// as `(harness, session)`: the newest of the thread's sessions of that
    /// harness by when it was first noted. A thread that goes back to a
    /// harness it ran before resumes that harness's own last session, so
    /// every one of these is kept by the retention sweep. Sessions of a
    /// thread no longer here are not among them.
    pub fn current_sessions(&self) -> anyhow::Result<HashSet<(String, String)>> {
        Ok(self.current_sessions_by_thread()?.into_iter().map(|(_, harness, session)| (harness, session)).collect())
    }

    /// [`Store::current_sessions`], with the thread each is of, as
    /// `(thread, harness, session)`: the retention sweep lets a thread
    /// archived long ago keep none.
    pub fn current_sessions_by_thread(&self) -> anyhow::Result<Vec<(ThreadId, String, String)>> {
        let db = self.scan();
        let mut statement = db.prepare(
            // One pass, newest first within each thread and harness: a
            // correlated look per row rescans the harness's every session.
            "SELECT thread, harness, session FROM (
               SELECT r.thread, r.harness, r.session,
                      ROW_NUMBER() OVER (PARTITION BY r.thread, r.harness ORDER BY r.at DESC, r.rowid DESC) AS k
               FROM run_sessions r
               WHERE EXISTS (SELECT 1 FROM threads t WHERE t.thread = r.thread)
             ) WHERE k = 1",
        )?;
        let rows = statement
            .query_map([], |row| Ok((Self::read_thread_id(row, 0)?, row.get(1)?, row.get(2)?)))?
            .collect::<Result<_, _>>()?;
        Ok(rows)
    }

    /// Every engine chat a thread here runs in (its own, `threads.chat`, and
    /// each of its execution slots', `thread_harness_sessions.chat_id`),
    /// with what the docs' retention pass needs of its thread
    /// ([`DocChatState`]). A chat that two threads name keeps both, and the
    /// more guarded of their states. Read on the walks' own connection: `archived_at`
    /// and `last_active_at` are stored after a row's list of tools.
    pub fn doc_retention_chats(&self) -> anyhow::Result<HashMap<String, DocChatState>> {
        let db = self.scan();
        let mut statement = db.prepare(
            "WITH t AS (
               SELECT thread, chat, archived_at, COALESCE(NULLIF(last_active_at, 0), created_at) AS active, live,
                      EXISTS (SELECT 1 FROM thread_harness_sessions d WHERE d.thread_id = threads.thread AND d.state = 'draining') AS draining
               FROM threads
             )
             SELECT chat, thread, archived_at, active, live, draining FROM t
             UNION ALL
             SELECT s.chat_id, t.thread, t.archived_at, t.active, t.live, t.draining
             FROM thread_harness_sessions s JOIN t ON t.thread = s.thread_id",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                DocChatState {
                    threads: vec![Self::read_thread_id(row, 1)?],
                    archived_at: row.get(2)?,
                    last_active_at: row.get::<_, Option<i64>>(3)?.unwrap_or(0),
                    live: row.get::<_, i64>(4)? != 0,
                    draining: row.get::<_, i64>(5)? != 0,
                },
            ))
        })?;
        let mut chats: HashMap<String, DocChatState> = HashMap::new();
        for row in rows {
            let (chat, state) = row?;
            match chats.entry(chat) {
                std::collections::hash_map::Entry::Vacant(entry) => {
                    entry.insert(state);
                }
                std::collections::hash_map::Entry::Occupied(mut entry) => {
                    let kept = entry.get_mut();
                    for thread in state.threads {
                        if !kept.threads.contains(&thread) {
                            kept.threads.push(thread);
                        }
                    }
                    kept.live |= state.live;
                    kept.draining |= state.draining;
                    kept.last_active_at = kept.last_active_at.max(state.last_active_at);
                    kept.archived_at = match (kept.archived_at, state.archived_at) {
                        (Some(a), Some(b)) => Some(a.max(b)),
                        _ => None,
                    };
                }
            }
        }
        Ok(chats)
    }

    /// Whether a thread here runs in `chat`: as its own chat, or as one of
    /// its slots'. Read on the writer's connection, for a look under the
    /// retention [`gate`](crate::retention::gate) to see what was written
    /// just before it.
    pub fn has_thread_or_slot_chat(&self, chat: &str) -> anyhow::Result<bool> {
        Ok(self.db().query_row(
            "SELECT EXISTS(SELECT 1 FROM threads WHERE chat = ?1) OR EXISTS(SELECT 1 FROM thread_harness_sessions WHERE chat_id = ?1)",
            [chat],
            |row| row.get(0),
        )?)
    }

    /// Whether a thread here other than `thread` runs in `chat`
    /// ([`Store::has_thread_or_slot_chat`]) or ran in it: what is kept by
    /// the chat is then not `thread`'s alone to take. One that ran in it and
    /// only owes its pictures' removal has no claim to them.
    pub fn other_thread_uses_chat(&self, thread: &ThreadId, chat: &str) -> anyhow::Result<bool> {
        Ok(self.db().query_row(
            "SELECT EXISTS(SELECT 1 FROM threads WHERE chat = ?1 AND thread != ?2)
                 OR EXISTS(SELECT 1 FROM thread_harness_sessions WHERE chat_id = ?1 AND thread_id != ?2)
                 OR EXISTS(SELECT 1 FROM thread_chats WHERE chat_id = ?1 AND thread_id != ?2 AND images_owed = 0)",
            params![chat, thread.as_str()],
            |row| row.get(0),
        )?)
    }

    /// Whether a thread here runs in `chat`, or ran in it and still has a
    /// row for it: until it is purged after the thread left it
    /// ([`Store::images_purged`]) or left to another thread, and while
    /// anything of it is still to go.
    pub fn names_chat(&self, chat: &str) -> anyhow::Result<bool> {
        Ok(self.has_thread_or_slot_chat(chat)? || self.db().query_row("SELECT EXISTS(SELECT 1 FROM thread_chats WHERE chat_id = ?1)", [chat], |row| row.get(0))?)
    }

    /// Every engine chat `thread` has run in, those it has left included
    /// until they are purged ([`Store::images_purged`]) or left to another
    /// thread ([`Store::leave_images_to_others`]).
    pub fn chats_of_thread(&self, thread: &ThreadId) -> anyhow::Result<Vec<String>> {
        let db = self.db();
        let mut statement = db.prepare_cached("SELECT chat_id FROM thread_chats WHERE thread_id = ?1 ORDER BY chat_id")?;
        let chats = statement.query_map([thread.as_str()], |row| row.get(0))?.collect::<rusqlite::Result<_>>()?;
        Ok(chats)
    }

    /// What is still to go of a chat, as bits of its `images_owed`: its
    /// pictures and visuals. A binary from before knows this one alone, and
    /// reads any of them as it.
    pub(crate) const OWED_IMAGES: u8 = 1;
    /// The engine's copy of its conversation, with its run journal.
    pub(crate) const OWED_DOC: u8 = 2;
    pub(crate) const OWED_ALL: u8 = Self::OWED_IMAGES | Self::OWED_DOC;

    /// The pictures of `thread`'s chat `chat` are still to go
    /// (`crate::retention::retry_owed_images`), beside what else of it is.
    pub fn owe_images(&self, thread: &ThreadId, chat: &str) -> anyhow::Result<()> {
        self.owe(thread, chat, Self::OWED_IMAGES)
    }

    /// [`Store::owe_images`], and the chat's doc and journal are too.
    pub fn owe_chat_purge(&self, thread: &ThreadId, chat: &str) -> anyhow::Result<()> {
        self.owe(thread, chat, Self::OWED_ALL)
    }

    fn owe(&self, thread: &ThreadId, chat: &str, owed: u8) -> anyhow::Result<()> {
        self.db().execute(
            "INSERT INTO thread_chats (thread_id, chat_id, images_owed) VALUES (?1, ?2, ?3) ON CONFLICT (thread_id, chat_id) DO UPDATE SET images_owed = images_owed | excluded.images_owed",
            params![thread.as_str(), chat, owed],
        )?;
        Ok(())
    }

    /// [`Store::owe_chat_purge`] of every chat `thread` has run in; of
    /// `images_alone`, its pictures alone.
    pub fn owe_thread_purge(&self, thread: &ThreadId, images_alone: Option<&str>) -> anyhow::Result<()> {
        self.db().execute(
            "UPDATE thread_chats SET images_owed = images_owed | CASE WHEN chat_id IS ?2 THEN ?3 ELSE ?4 END WHERE thread_id = ?1",
            params![thread.as_str(), images_alone, Self::OWED_IMAGES, Self::OWED_ALL],
        )?;
        Ok(())
    }

    /// The doc and journal of `thread`'s chat `chat` are gone: its pictures
    /// alone are still owed, if they were ([`Store::clear_owed`]).
    pub fn clear_owed_doc(&self, thread: &ThreadId, chat: &str) -> anyhow::Result<()> {
        self.clear_owed(thread, chat, Self::OWED_DOC)
    }

    /// `what` of `thread`'s chat `chat` is gone, and owed no longer. Its row
    /// stays, left by the thread or not; with nothing owed and the thread
    /// gone, nothing more is kept of the chat.
    pub(crate) fn clear_owed(&self, thread: &ThreadId, chat: &str, what: u8) -> anyhow::Result<()> {
        let mut db = self.db();
        let tx = db.transaction()?;
        tx.execute(
            "UPDATE thread_chats SET images_owed = images_owed & ~?3 WHERE thread_id = ?1 AND chat_id = ?2 AND images_owed & ?3 != 0",
            params![thread.as_str(), chat, what],
        )?;
        tx.execute(
            "DELETE FROM thread_chats WHERE thread_id = ?1 AND chat_id = ?2 AND images_owed = 0 AND NOT EXISTS (SELECT 1 FROM threads WHERE thread = ?1)",
            [thread.as_str(), chat],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// All that was to go of `thread`'s chat `chat` is gone, its pictures
    /// last: owed no longer, and unless it runs there still (it may store
    /// more), nothing more is kept of the chat for it
    /// ([`Store::owe_nothing`]).
    pub fn images_purged(&self, thread: &ThreadId, chat: &str) -> anyhow::Result<()> {
        self.owe_nothing(thread, chat)
    }

    /// The pictures of `chat` are another thread's to take
    /// ([`Store::other_thread_uses_chat`]), not `thread`'s: it owes them no
    /// longer, nor its doc and journal, and unless it runs there still,
    /// nothing more is kept of the chat for it ([`Store::owe_nothing`]).
    pub fn leave_images_to_others(&self, thread: &ThreadId, chat: &str) -> anyhow::Result<()> {
        self.owe_nothing(thread, chat)
    }

    /// `thread` owes nothing of `chat` any more. Its row goes too unless it
    /// runs there still, in its own chat or a slot's: owed nothing, the row
    /// would be a claim of its own again, and keep the pictures from another
    /// thread's purge ([`Store::other_thread_uses_chat`]).
    fn owe_nothing(&self, thread: &ThreadId, chat: &str) -> anyhow::Result<()> {
        let mut db = self.db();
        let tx = db.transaction()?;
        tx.execute(
            "DELETE FROM thread_chats WHERE thread_id = ?1 AND chat_id = ?2
                AND NOT EXISTS (SELECT 1 FROM threads WHERE thread = ?1 AND chat = ?2)
                AND NOT EXISTS (SELECT 1 FROM thread_harness_sessions WHERE thread_id = ?1 AND chat_id = ?2)",
            [thread.as_str(), chat],
        )?;
        tx.execute("UPDATE thread_chats SET images_owed = 0 WHERE thread_id = ?1 AND chat_id = ?2 AND images_owed != 0", [thread.as_str(), chat])?;
        tx.commit()?;
        Ok(())
    }

    /// The chats something of which is still to go, with the thread each was
    /// purged for: `thread`'s, or every thread's, one removed since included.
    pub fn images_owed(&self, thread: Option<&ThreadId>) -> anyhow::Result<Vec<(ThreadId, String)>> {
        Ok(self.owed_chats(thread)?.into_iter().map(|(thread, chat, _)| (thread, chat)).collect())
    }

    /// [`Store::images_owed`], with what is ([`Store::OWED_IMAGES`],
    /// [`Store::OWED_DOC`]).
    pub fn owed_chats(&self, thread: Option<&ThreadId>) -> anyhow::Result<Vec<(ThreadId, String, u8)>> {
        let db = self.db();
        let mut statement = db.prepare_cached("SELECT thread_id, chat_id, images_owed FROM thread_chats WHERE images_owed != 0 AND (?1 IS NULL OR thread_id = ?1) ORDER BY thread_id, chat_id")?;
        let owed = statement.query_map([thread.map(ThreadId::as_str)], |row| Ok((Self::read_thread_id(row, 0)?, row.get(1)?, row.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
        Ok(owed)
    }

    /// Whether anything of `chat` is still to go, whichever thread owes it.
    pub(crate) fn chat_is_owed(&self, chat: &str) -> anyhow::Result<bool> {
        Ok(self.db().query_row("SELECT EXISTS(SELECT 1 FROM thread_chats WHERE chat_id = ?1 AND images_owed != 0)", [chat], |row| row.get(0))?)
    }

    /// Keep the files a doc of `chat`'s names that nothing else does, before
    /// the doc goes: all of them or, on an error, none.
    pub(crate) fn remember_untagged_media(&self, chat: &str, media: &zeron_doc::ChatMediaPaths) -> anyhow::Result<()> {
        if media.is_empty() {
            return Ok(());
        }
        let mut db = self.db();
        let tx = db.transaction()?;
        {
            let mut insert = tx.prepare_cached("INSERT OR IGNORE INTO chat_untagged_media (chat_id, kind, path) VALUES (?1, ?2, ?3)")?;
            for (kind, paths) in [(Self::UNTAGGED_IMAGE, &media.images), (Self::UNTAGGED_VISUAL, &media.visuals)] {
                for path in paths {
                    insert.execute([chat, kind, path])?;
                }
            }
        }
        tx.commit()?;
        Ok(())
    }

    const UNTAGGED_IMAGE: &str = "image";
    const UNTAGGED_VISUAL: &str = "visual";

    /// The files [`Store::remember_untagged_media`] kept of `chat`.
    pub(crate) fn untagged_media(&self, chat: &str) -> anyhow::Result<zeron_doc::ChatMediaPaths> {
        let db = self.db();
        let mut statement = db.prepare_cached("SELECT path FROM chat_untagged_media WHERE chat_id = ?1 AND kind = ?2 ORDER BY path")?;
        let mut of = |kind: &str| statement.query_map([chat, kind], |row| row.get(0))?.collect::<rusqlite::Result<Vec<String>>>();
        Ok(zeron_doc::ChatMediaPaths { images: of(Self::UNTAGGED_IMAGE)?, visuals: of(Self::UNTAGGED_VISUAL)? })
    }

    /// They are gone from the disk: nothing of them is kept.
    pub(crate) fn forget_untagged_media(&self, chat: &str) -> anyhow::Result<()> {
        self.db().execute("DELETE FROM chat_untagged_media WHERE chat_id = ?1", [chat])?;
        Ok(())
    }

    /// The threads archived before `before_ms` and not followed (`live`).
    /// `archived_at` is stored after a row's list of tools: as
    /// [`Store::lifecycle_dirs`], read on the walks' own connection.
    pub fn archived_before(&self, before_ms: i64) -> anyhow::Result<Vec<ThreadId>> {
        let db = self.scan();
        let mut statement = db.prepare("SELECT thread FROM threads WHERE archived_at IS NOT NULL AND archived_at < ?1 AND live = 0")?;
        let rows = statement.query_map([before_ms], |row| Self::read_thread_id(row, 0))?.collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Whether anything of the thread is still under way or not yet with
    /// the hub: it is followed (`live`), pieces of it wait for the hub's
    /// acknowledgement, a message to it has not had its turn end, or its
    /// list stands past what the hub acknowledged. A thread not here has
    /// nothing open.
    pub fn has_unacked_or_open(&self, thread: &ThreadId) -> anyhow::Result<bool> {
        let db = self.db();
        let row: Option<(i64, i64, String)> = db
            .query_row("SELECT live, acked, merge FROM threads WHERE thread = ?1", [thread.as_str()], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .optional()?;
        let Some((live, acked, merge)) = row else { return Ok(false) };
        if live != 0 {
            return Ok(true);
        }
        let waiting: i64 = db.query_row(
            "SELECT EXISTS (SELECT 1 FROM spool WHERE thread = ?1 AND acked_at IS NULL) OR EXISTS (SELECT 1 FROM messages WHERE thread = ?1 AND answered = 0)",
            [thread.as_str()],
            |row| row.get(0),
        )?;
        if waiting != 0 {
            return Ok(true);
        }
        // A list that cannot be read is taken as open: kept.
        let Ok(state) = serde_json::from_str::<crate::entries::MergeState>(&merge) else { return Ok(true) };
        Ok(state.seq > acked.max(0) as u64 || state.turn_open)
    }

    /// The retention sweep is about to remove the thread's journal: marked
    /// in its list first, so a follower that finds the journal shorter than
    /// the list read knows it was removed on purpose (and reads the next
    /// from its start) rather than cut short by a crash (and keeps where it
    /// was). False when the thread is not here or its list cannot be read.
    pub fn begin_journal_restart(&self, thread: &ThreadId) -> anyhow::Result<bool> {
        let changed = self.db().execute(
            "UPDATE threads SET merge = json_set(merge, '$.journal_restarting', json('true')) WHERE thread = ?1 AND json_valid(merge)",
            [thread.as_str()],
        )?;
        Ok(changed == 1)
    }

    /// The journal was not removed after all: the mark goes.
    pub fn cancel_journal_restart(&self, thread: &ThreadId) -> anyhow::Result<()> {
        self.db().execute(
            "UPDATE threads SET merge = json_remove(merge, '$.journal_restarting') WHERE thread = ?1 AND json_valid(merge)",
            [thread.as_str()],
        )?;
        Ok(())
    }

    /// The thread's journal was removed on purpose ([`Store::begin_journal_restart`],
    /// or found gone altogether by its follower): the list reads the next
    /// journal from its start, in a new era (`MergeState::journal_era`),
    /// whose events' usage keys are apart from the earlier journals', and
    /// the mark goes. In place, so whatever else the list keeps is kept as
    /// it is. False when the thread is not here or its list cannot be read.
    pub fn restart_journal(&self, thread: &ThreadId) -> anyhow::Result<bool> {
        let changed = self.db().execute(
            "UPDATE threads SET merge = json_remove(
                 json_set(merge, '$.journal', 0, '$.journal_era', COALESCE(json_extract(merge, '$.journal_era'), 0) + 1),
                 '$.journal_restarting')
             WHERE thread = ?1 AND json_valid(merge)",
            [thread.as_str()],
        )?;
        Ok(changed == 1)
    }

    /// Every thread's row with what the retention sweep goes by: when it
    /// was archived (none: open) and whether it is followed. The whole row
    /// of every thread is read, its effort with it, which is stored after
    /// its list of tools: on a busy node's file that walks every list, for
    /// seconds. What needs only a thread's folder, when it was archived and
    /// whether it is followed reads [`Store::lifecycle_dirs`] or
    /// [`Store::thread_folders`] instead.
    pub fn lifecycle(&self) -> anyhow::Result<Vec<(ThreadRow, Option<i64>, bool)>> {
        let sql = format!("SELECT {}, archived_at, live FROM threads ORDER BY created_at, thread", Self::THREAD_COLUMNS);
        let db = self.scan();
        let mut statement = db.prepare(&sql)?;
        let rows = statement
            .query_map([], |row| Ok((Self::read_thread(row)?, row.get::<_, Option<i64>>(14)?, row.get::<_, i64>(15)? != 0)))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// What the retention sweep goes by for every thread's own folder
    /// ([`ThreadLifecycle`]), in no order. Its effort and token are not
    /// read. Its list of tools is not read either, but `archived_at` was
    /// added to the table later (`ALTER TABLE`) and is stored after it: for
    /// an archived thread SQLite walks past the list to reach it. That walk
    /// is on the walks' own connection ([`Store::scan`]) and never holds up
    /// `db`. [`Store::thread_chats`] and [`Store::thread_folders`] read only
    /// columns stored before the list.
    pub fn lifecycle_dirs(&self) -> anyhow::Result<Vec<ThreadLifecycle>> {
        let db = self.scan();
        let mut statement = db.prepare("SELECT thread, folder, archived_at, live, COALESCE(NULLIF(last_active_at, 0), created_at) FROM threads")?;
        let rows = statement
            .query_map([], |row| {
                Ok(ThreadLifecycle {
                    thread: Self::read_thread_id(row, 0)?,
                    folder: row.get(1)?,
                    archived_at: row.get(2)?,
                    live: row.get::<_, i64>(3)? != 0,
                    last_active_at: row.get(4)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// The open threads (`archived_at` none), not followed (`live`), whose
    /// last turn (when they were made, if they never had one) was before
    /// `before_ms`: what the retention sweep lets go of the harnesses'
    /// sessions of once idle long enough ([`crate::retention`]). On the
    /// walks' own connection, as [`Store::archived_before`].
    pub fn open_idle_before(&self, before_ms: i64) -> anyhow::Result<Vec<ThreadId>> {
        let db = self.scan();
        let mut statement = db.prepare("SELECT thread FROM threads WHERE archived_at IS NULL AND live = 0 AND COALESCE(NULLIF(last_active_at, 0), created_at) < ?1")?;
        let rows = statement.query_map([before_ms], |row| Self::read_thread_id(row, 0))?.collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Forget a removed thread here: its row and everything kept of it, in
    /// one step. What its runs were signed in as stays, for usage read
    /// later.
    pub fn forget_thread(&self, thread: &ThreadId) -> anyhow::Result<()> {
        let mut db = self.db();
        let tx = db.transaction()?;
        for table in ["threads", "messages", "spool", "seen", "reads_only", "edits_given_folder", "thread_allowed_folders", "tools_listed", "thread_bases", "thread_gaps", "run_sessions", "thread_worktrees", "lazy_notes", "untaken_steers"] {
            tx.execute(&format!("DELETE FROM {table} WHERE thread = ?1"), [thread.as_str()])?;
        }
        tx.execute("DELETE FROM thread_harness_sessions WHERE thread_id = ?1", [thread.as_str()])?;
        // But for a chat whose pictures are still to go ([`Store::images_owed`]).
        tx.execute("DELETE FROM thread_chats WHERE thread_id = ?1 AND images_owed = 0", [thread.as_str()])?;
        // What is kept of the thread under its id beside the rows: its API
        // models ([`crate::node::Shared::api_models`]), and what ended of its
        // background work.
        tx.execute("DELETE FROM meta WHERE key = ?1", [format!("{API_MODELS_META}{}", thread.as_str())])?;
        set_owed_ended_work(&tx, thread, "")?;
        set_told_ended_work(&tx, thread, None)?;
        forget_interrupted_background(&tx, thread)?;
        tx.commit()?;
        // Still under `db`: no look at the row can put the folder or the
        // parent back.
        self.folders_mut().remove(thread);
        self.parents_mut().remove(thread);
        self.held_keys.forget(thread);
        drop(db);
        // Nor is it said again, should a thread of the same id come.
        self.unserved.lock().unwrap_or_else(std::sync::PoisonError::into_inner).retain(|(of, _)| of != thread.as_str());
        Ok(())
    }

    /// What this node keeps of `thread`'s words besides its harness
    /// sessions and run journal, let go for an integration's retention
    /// policy (`crate::retention::purge_sessions`): the pieces the hub has
    /// acknowledged and that are kept only to send again to a hub put back
    /// to an earlier copy of its record (their actions' input and output
    /// with them; the hub's own copy is redacted, and a hub put back finds
    /// a gap, as it does past [`SPOOL_ACKED_KEEP`]), the harness
    /// sessions its slots name (purged with their files), what its next
    /// turn was owed of ended background work ([`Store::note_ended_work`]:
    /// command lines, of a session now gone), and what the last stop kept of
    /// the work it cut ([`Store::keep_interrupted_background`]: the same
    /// lines, which the next start would tell again). Pieces the hub
    /// has not acknowledged stay: they are the hub's to have, and redact.
    /// How many pieces went.
    pub fn forget_retained(&self, thread: &ThreadId) -> anyhow::Result<usize> {
        let mut db = self.db();
        let tx = db.transaction()?;
        let pieces = tx.execute("DELETE FROM spool WHERE thread = ?1 AND acked_at IS NOT NULL", [thread.as_str()])?;
        tx.execute("UPDATE thread_harness_sessions SET session_id = NULL WHERE thread_id = ?1 AND session_id IS NOT NULL", [thread.as_str()])?;
        set_owed_ended_work(&tx, thread, "")?;
        set_told_ended_work(&tx, thread, None)?;
        forget_interrupted_background(&tx, thread)?;
        tx.commit()?;
        Ok(pieces)
    }

    /// Keeps how `thread`'s turn is signed in, as its turn begins: every run
    /// of its harness from now on is prepared for it, the engine's own runs
    /// of it (a turn brought back, a process started again) as well.
    pub fn set_run_auth(&self, thread: &ThreadId, mode: crate::grants::RunAuth) -> anyhow::Result<()> {
        self.db().execute("UPDATE threads SET run_auth = ?2 WHERE thread = ?1 AND run_auth IS NOT ?2", params![thread.as_str(), mode.as_str()])?;
        Ok(())
    }

    /// What a start of a turn changes on the thread's row. Its effort is
    /// the turn's, whatever the one before asked: none goes back to the
    /// model's own default. What its harness asks first is the turn's when
    /// the hub says it; an older hub's turn leaves it as it was. So is the
    /// harness it runs in, in the same write as its model: a row never holds
    /// the model of one harness beside another harness (B134a), and one
    /// left that way by an older node is put right by its next turn. A turn
    /// that moves the row to another harness and names no model clears the
    /// one it kept: the new harness runs its own default, never the last
    /// harness's model (which would wedge the row on a cross-provider pair).
    #[allow(clippy::too_many_arguments)]
    pub fn set_turn_settings(
        &self,
        thread: &ThreadId,
        token: &str,
        harness: Option<&str>,
        model: Option<&str>,
        quiet_after_ms: Option<u64>,
        effort: Option<&str>,
        ask_before: Option<AskBefore>,
    ) -> anyhow::Result<()> {
        let harness = harness.map(str::trim).filter(|harness| !harness.is_empty());
        let db = self.db();
        // Read and written under the one lock: whether this turn moves the
        // row to another harness (by id: `Claude Code` is `claude-code`).
        let moved = match harness {
            Some(harness) => db
                .query_row("SELECT harness FROM threads WHERE thread = ?1", [thread.as_str()], |row| row.get::<_, String>(0))
                .optional()?
                .is_some_and(|was| pill_proto::api::harness_id(&was) != pill_proto::api::harness_id(harness)),
            None => false,
        };
        db.execute(
            "UPDATE threads SET token = ?2, model = CASE WHEN ?3 IS NOT NULL THEN ?3 WHEN ?8 THEN NULL ELSE model END, quiet_after_ms = COALESCE(?4, quiet_after_ms), effort = ?5, ask_before = COALESCE(?6, ask_before), harness = COALESCE(?7, harness) WHERE thread = ?1",
            params![thread.as_str(), token, model, quiet_after_ms.map(|v| v as i64), effort, ask_before.map(ask_before_name), harness, moved],
        )?;
        Ok(())
    }

    /// What the hub's grant of a run gives a thread that already has a row:
    /// its effort is left as it is.
    pub fn set_grant(&self, thread: &ThreadId, token: &str, model: Option<&str>, quiet_after_ms: Option<u64>) -> anyhow::Result<()> {
        self.db().execute(
            "UPDATE threads SET token = ?2, model = COALESCE(?3, model), quiet_after_ms = COALESCE(?4, quiet_after_ms) WHERE thread = ?1",
            params![thread.as_str(), token, model, quiet_after_ms.map(|v| v as i64)],
        )?;
        Ok(())
    }

    /// The hub's tools the thread's harness may call: the list its row
    /// holds, when it holds one (whichever binary wrote it), else the list
    /// it names.
    pub fn tools(&self, thread: &ThreadId) -> anyhow::Result<Vec<ToolSpec>> {
        let found: Option<(Option<String>, Option<String>)> = self
            .db()
            .query_row(
                "SELECT CASE WHEN octet_length(t.tools) > 0 THEN t.tools ELSE c.tools END, t.tools_hash
                 FROM threads t LEFT JOIN tool_catalogs c ON c.hash = t.tools_hash WHERE t.thread = ?1",
                [thread.as_str()],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some((text, hash)) = found else {
            return Ok(Vec::new());
        };
        let served = match &text {
            None => Err("the list of tools a thread names is not held: it is served none until the hub sends one".to_owned()),
            Some(text) => serde_json::from_str(text).map_err(|err| format!("the list of tools a thread is served could not be read ({err}): it is served none until the hub sends one")),
        };
        match served {
            Ok(tools) => Ok(tools),
            Err(why) => {
                // Read on every `tools/list` and tool label: said once a
                // thread and hash.
                let first = self.unserved.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert((thread.as_str().to_owned(), hash.clone()));
                if first {
                    tracing::warn!(%thread, hash = ?hash, "{why}");
                }
                Ok(Vec::new())
            }
        }
    }

    /// Keeps a list of tools under its hash. The same hash is the same list
    /// to the hub, but a node from before a field of [`ToolSpec`] kept it
    /// without the field: a list that reads otherwise now replaces it.
    pub fn put_catalog(&self, hash: &str, tools: &[ToolSpec]) -> anyhow::Result<()> {
        let text = serde_json::to_string(tools)?;
        self.touch(hash);
        self.db().execute(UPSERT_CATALOG, params![hash, text])?;
        self.verified().insert(hash.to_owned());
        Ok(())
    }

    /// Whether a list of tools is kept under this hash.
    pub fn has_catalog(&self, hash: &str) -> anyhow::Result<bool> {
        Ok(self.db().query_row("SELECT 1 FROM tool_catalogs WHERE hash = ?1", [hash], |_| Ok(())).optional()?.is_some())
    }

    /// The key the thread's own tool server shows the node, made the first
    /// time it is wanted. It is kept like the thread's token, in this file
    /// and in memory to be looked for ([`Self::tools_key_scrub`]), and it
    /// stays the same from turn to turn, so a harness that is warm is not
    /// started anew for it. A turn that starts the thread's session afresh,
    /// or moves it to another harness, retires it
    /// ([`Self::retire_tools_key`]), and every start of the node forgets it
    /// ([`Self::clear_tools_keys`]): the next run makes another.
    pub fn tools_key(&self, thread: &ThreadId) -> anyhow::Result<String> {
        let db = self.db();
        let kept: Option<Option<String>> = db.query_row("SELECT tools_key FROM threads WHERE thread = ?1", [thread.as_str()], |row| row.get(0)).optional()?;
        let key = match kept {
            Some(Some(key)) => key,
            Some(None) => {
                let key = format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple());
                db.execute("UPDATE threads SET tools_key = ?2 WHERE thread = ?1", params![thread.as_str(), key])?;
                key
            }
            None => anyhow::bail!("this node has no thread {thread}"),
        };
        // Before anything is given it, so nothing can say it unscrubbed.
        self.held_keys.note(thread, &key);
        Ok(key)
    }

    /// What scrubs the tools keys `thread` holds or held this run out of
    /// what the node says of it; `None` when it never had one. Read from
    /// memory alone.
    pub fn tools_key_scrub(&self, thread: &ThreadId) -> Option<std::sync::Arc<crate::tool_keys::KeyScrub>> {
        self.held_keys.scrub_of(thread)
    }

    /// Every thread's tool server key forgotten, so each is made anew the
    /// next time it is wanted ([`Self::tools_key`]). Run on every start of
    /// the node, before any harness is given a key: a key lives no longer
    /// than one run of the node, so one read anywhere (a command line of a
    /// harness from before Claude Code read its MCP servers from a file, a
    /// leaked log) serves no longer either. No harness outlives the node's
    /// run, so none still holds a forgotten key. How many were forgotten.
    pub fn clear_tools_keys(&self) -> anyhow::Result<usize> {
        Ok(self.db().execute("UPDATE threads SET tools_key = NULL WHERE tools_key IS NOT NULL", [])?)
    }

    /// The thread whose tool server shows `key`.
    pub fn thread_of_tools_key(&self, key: &str) -> anyhow::Result<Option<ThreadId>> {
        let found: Option<String> = self.db().query_row("SELECT thread FROM threads WHERE tools_key = ?1", [key], |row| row.get(0)).optional()?;
        Ok(found.and_then(|thread| ThreadId::parse(&thread).ok()))
    }

    /// Where the thread's own worktree was made from, if it has one noted.
    pub fn worktree(&self, thread: &ThreadId) -> anyhow::Result<Option<ThreadWorktree>> {
        Ok(self
            .db()
            .query_row("SELECT source, repo_root, branch FROM thread_worktrees WHERE thread = ?1", [thread.as_str()], |row| {
                Ok(ThreadWorktree { source: row.get(0)?, repo_root: row.get(1)?, branch: row.get(2)? })
            })
            .optional()?)
    }

    /// Note where the thread's own worktree was made from, in place of
    /// whatever was noted before.
    pub fn set_worktree(&self, thread: &ThreadId, worktree: &ThreadWorktree) -> anyhow::Result<()> {
        self.db().execute(
            "INSERT INTO thread_worktrees (thread, source, repo_root, branch) VALUES (?1, ?2, ?3, ?4) \
             ON CONFLICT (thread) DO UPDATE SET source = excluded.source, repo_root = excluded.repo_root, branch = excluded.branch",
            params![thread.as_str(), worktree.source, worktree.repo_root, worktree.branch],
        )?;
        Ok(())
    }

    const SLOT_COLUMNS: &'static str = "slot_id, harness, chat_id, session_id, cwd, last_seen_seq, used_tokens, generation, state, updated_at, \
         thread_version, covered_through_seq, execution_fingerprint, workspace_incarnation, clean_turn_boundary, left_at";

    fn read_slot(row: &rusqlite::Row<'_>) -> rusqlite::Result<HarnessSlot> {
        Ok(HarnessSlot {
            slot_id: row.get(0)?,
            harness: row.get(1)?,
            chat_id: row.get(2)?,
            session_id: row.get(3)?,
            cwd: row.get(4)?,
            last_seen_seq: row.get::<_, i64>(5)?.max(0) as u64,
            used_tokens: row.get::<_, i64>(6)?.max(0) as u64,
            generation: row.get::<_, i64>(7)?.max(0) as u64,
            state: HarnessSlotState::parse(&row.get::<_, String>(8)?),
            updated_at: row.get(9)?,
            checkpoint: SlotCheckpoint {
                thread_version: row.get::<_, i64>(10)?.clamp(0, i64::from(u32::MAX)) as u32,
                covered_through_seq: row.get::<_, i64>(11)?.max(0) as u64,
                execution_fingerprint: row.get(12)?,
                workspace_incarnation: row.get(13)?,
                clean_turn_boundary: row.get::<_, i64>(14)? != 0,
                left_at: row.get(15)?,
            },
        })
    }

    /// Every execution slot the thread keeps, the newest first.
    pub fn harness_sessions(&self, thread: &ThreadId) -> anyhow::Result<Vec<HarnessSlot>> {
        let db = self.db();
        let mut statement = db.prepare(&format!("SELECT {} FROM thread_harness_sessions WHERE thread_id = ?1 ORDER BY updated_at DESC, slot_id", Self::SLOT_COLUMNS))?;
        let rows = statement.query_map([thread.as_str()], Self::read_slot)?.collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// The thread's slots draining background work now (NH-3).
    pub fn draining_slots(&self, thread: &ThreadId) -> anyhow::Result<Vec<HarnessSlot>> {
        Ok(self.harness_sessions(thread)?.into_iter().filter(|slot| slot.state == HarnessSlotState::Draining).collect())
    }

    /// Every thread's slot left draining, with what it drains: what a start
    /// of the node finds lost (no process outlives the node's run).
    pub fn all_draining(&self) -> anyhow::Result<Vec<(ThreadId, HarnessSlot, SlotDrain)>> {
        let db = self.db();
        let mut statement = db.prepare(&format!("SELECT {}, thread_id, drain_tasks, drain_tools_key, drain_to FROM thread_harness_sessions WHERE state = 'draining'", Self::SLOT_COLUMNS))?;
        let rows = statement
            .query_map([], |row| {
                let slot = Self::read_slot(row)?;
                let thread: String = row.get(16)?;
                let drain = SlotDrain {
                    tasks: row.get::<_, Option<String>>(17)?.and_then(|tasks| serde_json::from_str(&tasks).ok()).unwrap_or_default(),
                    tools_key: row.get(18)?,
                    moved_to: row.get::<_, Option<String>>(19)?.unwrap_or_default(),
                };
                Ok((thread, slot, drain))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows.into_iter().filter_map(|(thread, slot, drain)| ThreadId::parse(&thread).ok().map(|thread| (thread, slot, drain))).collect())
    }

    /// What the thread's slot `slot_id` drains, if it is draining.
    pub fn slot_drain(&self, thread: &ThreadId, slot_id: &str) -> anyhow::Result<Option<SlotDrain>> {
        Ok(self
            .db()
            .query_row(
                "SELECT drain_tasks, drain_tools_key, drain_to FROM thread_harness_sessions WHERE thread_id = ?1 AND slot_id = ?2 AND state = 'draining'",
                params![thread.as_str(), slot_id],
                |row| {
                    Ok(SlotDrain {
                        tasks: row.get::<_, Option<String>>(0)?.and_then(|tasks| serde_json::from_str(&tasks).ok()).unwrap_or_default(),
                        tools_key: row.get(1)?,
                        moved_to: row.get::<_, Option<String>>(2)?.unwrap_or_default(),
                    })
                },
            )
            .optional()?)
    }

    /// Notes what the thread's slot `slot_id` drains (NH-3): kept with it, so
    /// a start of the node can say what it lost.
    pub fn set_slot_drain(&self, thread: &ThreadId, slot_id: &str, drain: &SlotDrain) -> anyhow::Result<()> {
        self.db().execute(
            "UPDATE thread_harness_sessions SET drain_tasks = ?3, drain_tools_key = ?4, drain_to = ?5 WHERE thread_id = ?1 AND slot_id = ?2",
            params![thread.as_str(), slot_id, serde_json::to_string(&drain.tasks)?, drain.tools_key, drain.moved_to],
        )?;
        Ok(())
    }

    /// The thread's slot `slot_id` drained (NH-3): idle from now, what it
    /// drained forgotten, and `report` kept for the thread's foreground to
    /// be told at its next turn ([`Store::take_drain_reports`]).
    pub fn finish_drain(&self, thread: &ThreadId, slot_id: &str, report: Option<&str>, at: i64) -> anyhow::Result<bool> {
        let changed = self.db().execute(
            "UPDATE thread_harness_sessions SET state = 'idle', drain_tasks = NULL, drain_tools_key = NULL, drain_to = NULL, clean_turn_boundary = 0, \
             drain_report = CASE WHEN ?3 IS NULL THEN drain_report ELSE COALESCE(drain_report || char(10) || char(10), '') || ?3 END, updated_at = ?4 \
             WHERE thread_id = ?1 AND slot_id = ?2 AND state = 'draining'",
            params![thread.as_str(), slot_id, report, at],
        )?;
        Ok(changed > 0)
    }

    /// The thread's slot `slot_id` taken up again as its foreground while it
    /// drained (a switch back, NH-3): the tool key its process holds, which
    /// is the thread's again.
    pub fn promote_slot(&self, thread: &ThreadId, slot_id: &str, generation: u64, at: i64) -> anyhow::Result<Option<String>> {
        let mut db = self.db();
        let tx = db.transaction()?;
        let key: Option<Option<String>> = tx
            .query_row("SELECT drain_tools_key FROM thread_harness_sessions WHERE thread_id = ?1 AND slot_id = ?2 AND state = 'draining'", params![thread.as_str(), slot_id], |row| row.get(0))
            .optional()?;
        let Some(key) = key else { return Ok(None) };
        tx.execute(
            "UPDATE thread_harness_sessions SET state = 'foreground', generation = MAX(generation, ?3), drain_tasks = NULL, drain_tools_key = NULL, drain_to = NULL, updated_at = ?4 \
             WHERE thread_id = ?1 AND slot_id = ?2",
            params![thread.as_str(), slot_id, generation as i64, at],
        )?;
        if let Some(key) = &key {
            tx.execute("UPDATE threads SET tools_key = ?2 WHERE thread = ?1", params![thread.as_str(), key])?;
        }
        tx.commit()?;
        if let Some(key) = &key {
            self.held_keys.note(thread, key);
        }
        Ok(Some(key.unwrap_or_default()))
    }

    /// What the thread's slots drained since its foreground was last told
    /// (NH-3), each with its slot and harness, as kept: read, not taken
    /// ([`Store::clear_drain_reports`] once told).
    pub fn drain_reports(&self, thread: &ThreadId) -> anyhow::Result<Vec<DrainReport>> {
        let db = self.db();
        let mut statement = db.prepare("SELECT slot_id, harness, drain_report FROM thread_harness_sessions WHERE thread_id = ?1 AND drain_report IS NOT NULL ORDER BY updated_at, slot_id")?;
        let reports = statement.query_map([thread.as_str()], |row| Ok(DrainReport { slot_id: row.get(0)?, harness: row.get(1)?, text: row.get(2)? }))?.collect::<Result<Vec<_>, _>>()?;
        Ok(reports)
    }

    /// The reports [`Store::drain_reports`] read (`told`) were told:
    /// forgotten, each only as it was read (Review 2 M4), so one its slot
    /// kept meanwhile is told at the next turn.
    pub fn clear_drain_reports(&self, thread: &ThreadId, told: &[DrainReport]) -> anyhow::Result<()> {
        let mut db = self.db();
        let tx = db.transaction()?;
        {
            let mut clear = tx.prepare_cached("UPDATE thread_harness_sessions SET drain_report = NULL WHERE thread_id = ?1 AND slot_id = ?2 AND drain_report = ?3")?;
            for report in told {
                clear.execute(params![thread.as_str(), report.slot_id, report.text])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// The thread's own tool key retired: it reaches the thread no longer,
    /// and the next run is made another ([`Store::tools_key`]). Its session
    /// is started afresh or it moved to another harness, and what the key
    /// opened ends with it ([`crate::tools::Tools::revoke_key_of`]); or its
    /// slot is left draining (NH-3), which keeps the old one, its calls
    /// refused. The old key, if it had one.
    pub fn retire_tools_key(&self, thread: &ThreadId) -> anyhow::Result<Option<String>> {
        let mut db = self.db();
        let tx = db.transaction()?;
        let key: Option<String> = tx.query_row("SELECT tools_key FROM threads WHERE thread = ?1", [thread.as_str()], |row| row.get(0)).optional()?.flatten();
        tx.execute("UPDATE threads SET tools_key = NULL WHERE thread = ?1", [thread.as_str()])?;
        tx.commit()?;
        Ok(key)
    }

    /// The thread's draining slot whose process shows tool key `key`, with
    /// the harness the thread moved to (NH-3).
    pub fn draining_of_tools_key(&self, key: &str) -> anyhow::Result<Option<(ThreadId, String)>> {
        let found: Option<(String, Option<String>)> = self
            .db()
            .query_row("SELECT thread_id, drain_to FROM thread_harness_sessions WHERE drain_tools_key = ?1 AND state = 'draining'", [key], |row| Ok((row.get(0)?, row.get(1)?)))
            .optional()?;
        Ok(found.and_then(|(thread, to)| ThreadId::parse(&thread).ok().map(|thread| (thread, to.unwrap_or_default()))))
    }

    /// The thread's foreground moves to engine chat `chat` (NH-3: its last
    /// is left draining, or one left draining is taken up again), and its
    /// list reads that chat's journal from just past `at`, in a new era, in
    /// one step (Review 2 P1-1): a chat new to it from its start (`at` 0),
    /// one taken up again from its journal's tail as it was before the turn,
    /// so nothing that chat journaled before (its earlier turns, what it did
    /// while it drained) goes into the list twice, whether a follower of the
    /// old chat still runs ([`Store::append_following`] keeps this) or had
    /// already ended. False when the thread is not here or already there.
    pub fn set_thread_chat_at(&self, thread: &ThreadId, chat: &str, at: u64) -> anyhow::Result<bool> {
        let mut db = self.db();
        let tx = db.transaction()?;
        let changed = tx.execute(
            "UPDATE threads SET chat = ?2, merge = CASE WHEN json_valid(merge) \
                 THEN json_remove(json_set(merge, '$.journal', ?3, '$.journal_era', COALESCE(json_extract(merge, '$.journal_era'), 0) + 1), '$.journal_restarting') \
                 ELSE json_object('journal', ?3, 'journal_era', 1) END \
             WHERE thread = ?1 AND chat <> ?2",
            params![thread.as_str(), chat, at as i64],
        )?;
        if changed == 1 {
            Self::note_chat(&tx, thread, chat)?;
        }
        tx.commit()?;
        Ok(changed == 1)
    }

    /// Notes what the slot a turn starts in runs under (NH-3): the slot made
    /// the thread's foreground if the node kept none, its fingerprint and
    /// where it runs as they are now, at no older generation than it was.
    #[allow(clippy::too_many_arguments)]
    pub fn note_slot_turn(&self, thread: &ThreadId, slot_id: &str, harness: &str, chat: &str, cwd: &str, fingerprint: &str, incarnation: &str, at: i64) -> anyhow::Result<()> {
        let mut db = self.db();
        let tx = db.transaction()?;
        tx.execute(
            "INSERT INTO thread_harness_sessions (thread_id, slot_id, harness, chat_id, cwd, state, updated_at, execution_fingerprint, workspace_incarnation) \
             VALUES (?1, ?2, ?3, ?4, ?5, 'foreground', ?6, ?7, ?8) \
             ON CONFLICT (thread_id, slot_id) DO UPDATE SET harness = excluded.harness, chat_id = excluded.chat_id, cwd = excluded.cwd, state = 'foreground', \
             updated_at = excluded.updated_at, execution_fingerprint = excluded.execution_fingerprint, workspace_incarnation = excluded.workspace_incarnation",
            params![thread.as_str(), slot_id, harness, chat, cwd, at, fingerprint, incarnation],
        )?;
        Self::note_chat(&tx, thread, chat)?;
        tx.commit()?;
        Ok(())
    }

    /// The thread's slot `slot_id`, if it keeps one.
    pub fn harness_session(&self, thread: &ThreadId, slot_id: &str) -> anyhow::Result<Option<HarnessSlot>> {
        Ok(self.harness_sessions(thread)?.into_iter().find(|slot| slot.slot_id == slot_id))
    }

    /// The newest handoff generation any slot of the thread was left at.
    pub fn harness_generation(&self, thread: &ThreadId) -> anyhow::Result<u64> {
        let newest: Option<i64> = self.db().query_row("SELECT MAX(generation) FROM thread_harness_sessions WHERE thread_id = ?1", [thread.as_str()], |row| row.get(0))?;
        Ok(newest.unwrap_or(0).max(0) as u64)
    }

    /// Keep `slot` for the thread, in place of what was kept for it. A slot
    /// is never set back to an older generation than it was kept at: a late
    /// write of a handoff already superseded changes nothing (fenced), and
    /// says so with false.
    pub fn set_harness_session(&self, thread: &ThreadId, slot: &HarnessSlot) -> anyhow::Result<bool> {
        let point = &slot.checkpoint;
        let mut db = self.db();
        let tx = db.transaction()?;
        let changed = tx.execute(
            "INSERT INTO thread_harness_sessions (thread_id, slot_id, harness, chat_id, session_id, cwd, last_seen_seq, used_tokens, generation, state, updated_at, \
             thread_version, covered_through_seq, execution_fingerprint, workspace_incarnation, clean_turn_boundary, left_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17) \
             ON CONFLICT (thread_id, slot_id) DO UPDATE SET harness = excluded.harness, chat_id = excluded.chat_id, session_id = excluded.session_id, \
             cwd = excluded.cwd, last_seen_seq = excluded.last_seen_seq, used_tokens = excluded.used_tokens, generation = excluded.generation, \
             state = excluded.state, updated_at = excluded.updated_at, thread_version = excluded.thread_version, covered_through_seq = excluded.covered_through_seq, \
             execution_fingerprint = COALESCE(excluded.execution_fingerprint, thread_harness_sessions.execution_fingerprint), \
             workspace_incarnation = COALESCE(excluded.workspace_incarnation, thread_harness_sessions.workspace_incarnation), \
             clean_turn_boundary = excluded.clean_turn_boundary, left_at = excluded.left_at \
             WHERE excluded.generation >= thread_harness_sessions.generation",
            params![
                thread.as_str(),
                slot.slot_id,
                slot.harness,
                slot.chat_id,
                slot.session_id,
                slot.cwd,
                slot.last_seen_seq as i64,
                slot.used_tokens as i64,
                slot.generation as i64,
                slot.state.as_str(),
                slot.updated_at,
                i64::from(point.thread_version),
                point.covered_through_seq as i64,
                point.execution_fingerprint,
                point.workspace_incarnation,
                i64::from(point.clean_turn_boundary),
                point.left_at
            ],
        )?;
        if changed > 0 {
            Self::note_chat(&tx, thread, &slot.chat_id)?;
        }
        tx.commit()?;
        Ok(changed > 0)
    }

    /// Whether the thread's role only reads: its harness runs read-only.
    pub fn reads_only(&self, thread: &ThreadId) -> anyhow::Result<bool> {
        Ok(self.db().query_row("SELECT 1 FROM reads_only WHERE thread = ?1", [thread.as_str()], |_| Ok(())).optional()?.is_some())
    }

    /// Whether the thread only reads, from now on: its role switched to
    /// read-only or back off it reaches a thread already made. Kept apart
    /// from its row, so it is never lost to a row written again. Gives
    /// whether that changed what was held.
    pub fn set_reads_only(&self, thread: &ThreadId, reads_only: bool) -> anyhow::Result<bool> {
        let changed = if reads_only {
            self.db().execute("INSERT OR IGNORE INTO reads_only (thread) VALUES (?1)", [thread.as_str()])?
        } else {
            self.db().execute("DELETE FROM reads_only WHERE thread = ?1", [thread.as_str()])?
        };
        Ok(changed > 0)
    }

    /// Note that the thread was made to edit the folder it was given itself,
    /// with no worktree of its own. Kept as long as the thread is.
    pub fn set_edits_given_folder(&self, thread: &ThreadId) -> anyhow::Result<()> {
        self.db().execute("INSERT OR IGNORE INTO edits_given_folder (thread) VALUES (?1)", [thread.as_str()])?;
        Ok(())
    }

    /// Whether the thread was made to edit the folder it was given itself
    /// ([`Store::set_edits_given_folder`]), or is a helper, at any depth, of
    /// one that was: a helper works in its parent's folder.
    pub fn edits_given_folder(&self, thread: &ThreadId) -> anyhow::Result<bool> {
        // `UNION` takes each thread once, so a loop of parents ends.
        let sql = "WITH RECURSIVE up(thread) AS (SELECT ?1 UNION SELECT threads.parent FROM threads JOIN up ON threads.thread = up.thread WHERE threads.parent IS NOT NULL) \
                   SELECT 1 FROM edits_given_folder WHERE thread IN (SELECT thread FROM up) LIMIT 1";
        Ok(self.db().query_row(sql, [thread.as_str()], |_| Ok(())).optional()?.is_some())
    }

    /// The threads whose own folders under this node's `threads/` the
    /// thread may work in, as the hub last said ([`Store::set_allowed_threads`]):
    /// none kept, none but its own.
    pub fn allowed_threads(&self, thread: &ThreadId) -> anyhow::Result<Vec<ThreadId>> {
        let db = self.db();
        let mut statement = db.prepare("SELECT allowed FROM thread_allowed_folders WHERE thread = ?1 ORDER BY allowed")?;
        let said = statement.query_map([thread.as_str()], |row| row.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
        // One that does not read as a thread's id names no folder: left out.
        Ok(said.iter().filter_map(|id| ThreadId::parse(id).ok()).collect())
    }

    /// The threads whose own folders under this node's `threads/` the
    /// thread may work in, from now on: what the hub says (`CreateThread`'s
    /// and each `StartTurn`'s `folder_threads`), or a helper's line as it is
    /// let run, replaces what was kept, in one step. Kept apart
    /// from its row, so it is never lost to a row written again. The very
    /// threads kept already (a turn right after its thread was made, or
    /// whose line is as it was) write nothing: compared with what is on
    /// disk now, under the same hold of it as the write. Says whether
    /// anything was written.
    pub fn set_allowed_threads(&self, thread: &ThreadId, allowed: &[ThreadId]) -> anyhow::Result<bool> {
        let mut db = self.db();
        let kept = {
            let mut statement = db.prepare_cached("SELECT allowed FROM thread_allowed_folders WHERE thread = ?1")?;
            statement.query_map([thread.as_str()], |row| row.get::<_, String>(0))?.collect::<Result<std::collections::BTreeSet<_>, _>>()?
        };
        if kept.iter().map(String::as_str).eq(allowed.iter().map(ThreadId::as_str).collect::<std::collections::BTreeSet<_>>()) {
            return Ok(false);
        }
        let tx = db.transaction()?;
        tx.execute("DELETE FROM thread_allowed_folders WHERE thread = ?1", [thread.as_str()])?;
        for id in allowed {
            tx.execute("INSERT OR IGNORE INTO thread_allowed_folders (thread, allowed) VALUES (?1, ?2)", [thread.as_str(), id.as_str()])?;
        }
        tx.commit()?;
        Ok(true)
    }

    /// The thread's tools are this list from now on: kept once among the
    /// lists under its hash, which its row names; whole in its row too
    /// until [`Store::allow_contract`]. The names of the list it replaces
    /// are noted as listed ([`Store::note_listed`]) in the same
    /// transaction.
    pub fn set_tools(&self, thread: &ThreadId, tools: &[ToolSpec]) -> anyhow::Result<()> {
        let hash = tool_catalog_hash(tools);
        let text = serde_json::to_string(tools)?;
        let row = if self.contracting() { "" } else { text.as_str() };
        self.touch(&hash);
        let mut db = self.db();
        let tx = db.transaction()?;
        tx.execute(UPSERT_CATALOG, params![hash, text])?;
        note_replaced(&tx, thread)?;
        tx.execute("UPDATE threads SET tools_hash = ?2, tools = ?3 WHERE thread = ?1", params![thread.as_str(), hash, row])?;
        tx.commit()?;
        self.verified().insert(hash);
        Ok(())
    }

    /// The thread's tools are the list kept under `hash` from now on, which
    /// its row names; copied whole into its row too until
    /// [`Store::allow_contract`]. The names of the list it replaces are
    /// noted as listed in the same transaction, as [`Store::set_tools`]. An
    /// error that begins with [`TOOL_CATALOG_MISSING`] when there is none:
    /// nothing is then noted or changed.
    pub fn set_tools_ref(&self, thread: &ThreadId, hash: &str) -> anyhow::Result<()> {
        self.touch(hash);
        let sql = if self.contracting() {
            "UPDATE threads SET tools_hash = ?2, tools = '' WHERE thread = ?1"
        } else {
            "UPDATE threads SET tools_hash = ?2, tools = (SELECT tools FROM tool_catalogs WHERE hash = ?2) WHERE thread = ?1"
        };
        let mut db = self.db();
        let tx = db.transaction()?;
        if tx.query_row("SELECT 1 FROM tool_catalogs WHERE hash = ?1", [hash], |_| Ok(())).optional()?.is_none() {
            anyhow::bail!("{TOOL_CATALOG_MISSING}{hash}");
        }
        note_replaced(&tx, thread)?;
        tx.execute(sql, params![thread.as_str(), hash])?;
        tx.commit()?;
        Ok(())
    }

    /// Every tool name the thread's harness has been listed since its
    /// session started ([`Store::note_listed`]), whatever the hub offers
    /// it now.
    pub fn listed(&self, thread: &ThreadId) -> anyhow::Result<std::collections::BTreeSet<String>> {
        let db = self.db();
        let mut statement = db.prepare_cached("SELECT name FROM tools_listed WHERE thread = ?1")?;
        let names = statement.query_map([thread.as_str()], |row| row.get(0))?.collect::<Result<_, _>>()?;
        Ok(names)
    }

    /// The thread's harness has been listed these tool names: they stay
    /// listed to its session from now on, retired if the hub drops them.
    pub fn note_listed<'a>(&self, thread: &ThreadId, names: impl IntoIterator<Item = &'a str>) -> anyhow::Result<()> {
        let mut db = self.db();
        let tx = db.transaction()?;
        {
            let mut insert = tx.prepare_cached("INSERT OR IGNORE INTO tools_listed (thread, name) VALUES (?1, ?2)")?;
            for name in names {
                insert.execute(params![thread.as_str(), name])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// The thread's harness starts a session afresh: no name it was listed
    /// before is owed to it any longer, and it is listed the hub's tools
    /// alone.
    pub fn forget_listed(&self, thread: &ThreadId) -> anyhow::Result<()> {
        self.db().execute("DELETE FROM tools_listed WHERE thread = ?1", [thread.as_str()])?;
        Ok(())
    }

    /// The thread's turn is done: its token is kept no longer.
    pub fn clear_token(&self, thread: &ThreadId) -> anyhow::Result<()> {
        self.db().execute("UPDATE threads SET token = NULL WHERE thread = ?1", [thread.as_str()])?;
        Ok(())
    }

    /// Whether any message that was to start a turn in the thread has not
    /// had its turn end.
    pub fn has_turn_to_run(&self, thread: &ThreadId) -> anyhow::Result<bool> {
        Ok(self.db().query_row(
            "SELECT EXISTS (SELECT 1 FROM messages WHERE thread = ?1 AND steer = 0 AND answered = 0)",
            [thread.as_str()],
            |row| row.get::<_, i64>(0),
        )? != 0)
    }

    // --- the list ------------------------------------------------------------

    /// Keep new pieces of a thread's list, the ids of the messages now in it,
    /// of those the engine's transcript has now shown (they reached the
    /// engine) and of those a turn has now answered, and where the merge
    /// stands, in one step: after a crash either all of it is here or none of
    /// it. A steer the node put in the list before the engine showed it is
    /// seen and not yet arrived: a restart still gives it again.
    pub fn append(
        &self,
        thread: &ThreadId,
        pieces: &[(u64, i64, String)],
        seen: &[String],
        arrived: &[String],
        answered: &[String],
        merge: &str,
    ) -> anyhow::Result<()> {
        self.append_following(thread, None, pieces, seen, arrived, answered, merge)
    }

    /// [`Store::append`] by the follower of engine chat `chat`: if the
    /// thread's foreground has moved to another chat meanwhile (NH-3,
    /// [`Store::set_thread_chat_at`]), where its list reads the new chat's
    /// journal from, and in which era, stay as they were set, never put back
    /// to the old chat's.
    #[allow(clippy::too_many_arguments)]
    pub fn append_following(
        &self,
        thread: &ThreadId,
        chat: Option<&str>,
        pieces: &[(u64, i64, String)],
        seen: &[String],
        arrived: &[String],
        answered: &[String],
        merge: &str,
    ) -> anyhow::Result<()> {
        let mut db = self.db();
        let tx = db.transaction()?;
        {
            let mut insert = tx.prepare_cached("INSERT OR IGNORE INTO spool (thread, seq, at, frame) VALUES (?1, ?2, ?3, ?4)")?;
            for (seq, at, frame) in pieces {
                insert.execute(params![thread.as_str(), *seq as i64, at, frame])?;
            }
            let mut mark = tx.prepare_cached("INSERT OR IGNORE INTO seen (thread, entry) VALUES (?1, ?2)")?;
            for entry in seen {
                mark.execute(params![thread.as_str(), entry])?;
            }
            // A steer's prompt is read only until it arrives, a turn's until
            // its turn is over: then blanked, the row kept.
            let mut reached = tx.prepare_cached("UPDATE messages SET arrived = 1, prompt = CASE WHEN steer = 1 THEN '' ELSE prompt END WHERE thread = ?1 AND id = ?2")?;
            for entry in arrived {
                reached.execute(params![thread.as_str(), entry])?;
            }
            let mut done = tx.prepare_cached("UPDATE messages SET answered = 1, prompt = CASE WHEN steer = 0 OR arrived = 1 THEN '' ELSE prompt END WHERE thread = ?1 AND id = ?2")?;
            for entry in answered {
                done.execute(params![thread.as_str(), entry])?;
            }
            tx.execute(
                "UPDATE threads SET merge = CASE WHEN ?3 IS NULL OR chat = ?3 OR NOT json_valid(merge) OR NOT json_valid(?2) THEN ?2 \
                 ELSE json_set(json_remove(?2, '$.journal_restarting'), '$.journal', COALESCE(json_extract(merge, '$.journal'), 0), '$.journal_era', COALESCE(json_extract(merge, '$.journal_era'), 0)) END \
                 WHERE thread = ?1",
                params![thread.as_str(), merge, chat],
            )?;
        }
        tx.commit()?;
        if !pieces.is_empty() {
            self.spool_rev.fetch_add(1, std::sync::atomic::Ordering::Release);
        }
        Ok(())
    }

    /// The hub holds every piece of `thread` up to `seq`: they wait no
    /// longer, and are kept a while in case the hub is put back to an
    /// earlier copy of its record ([`Store::welcome`], [`SPOOL_ACKED_KEEP`]).
    pub fn ack(&self, thread: &ThreadId, seq: u64) -> anyhow::Result<()> {
        self.ack_at(thread, seq, wall_ms())
    }

    /// As [`Store::ack`], at `now_ms`.
    pub fn ack_at(&self, thread: &ThreadId, seq: u64, now_ms: i64) -> anyhow::Result<()> {
        let mut db = self.db();
        self.ack_locked(&mut db, thread, seq, now_ms)
    }

    /// As [`Store::ack`], for the session the welcome numbered `epoch`
    /// opened ([`Welcomed::epoch`]): not written, and false, once a later
    /// welcome was taken. That one said what the hub holds, which this
    /// acknowledgement may say more than (it came from before the hub was
    /// put back); a piece left waiting is sent again, and the hub tells a
    /// repeat by its number.
    pub fn ack_since(&self, thread: &ThreadId, seq: u64, epoch: u64) -> anyhow::Result<bool> {
        let mut db = self.db();
        if self.welcomes.load(std::sync::atomic::Ordering::Acquire) != epoch {
            return Ok(false);
        }
        self.ack_locked(&mut db, thread, seq, wall_ms())?;
        Ok(true)
    }

    fn ack_locked(&self, db: &mut Connection, thread: &ThreadId, seq: u64, now_ms: i64) -> anyhow::Result<()> {
        let tx = db.transaction()?;
        Self::ack_in(&tx, thread, seq, now_ms)?;
        // Now and then, those acknowledged long enough ago go, in the same
        // step, a batch at most: a burst left over goes with the next.
        let last = self.acked_pruned_at.load(std::sync::atomic::Ordering::Acquire);
        let prune = now_ms.saturating_sub(last) >= SPOOL_PRUNE_EVERY_MS || now_ms < last;
        let pruned = if prune { Self::prune_acked_in(&tx, self.prune_clock(now_ms), SPOOL_ACKED_KEEP, PRUNE_ACKED_BATCH, PRUNE_ACKED_BYTES)? } else { Pruned::default() };
        tx.commit()?;
        if prune && !pruned.more {
            self.acked_pruned_at.store(now_ms, std::sync::atomic::Ordering::Release);
        }
        Ok(())
    }

    fn ack_in(tx: &rusqlite::Transaction<'_>, thread: &ThreadId, seq: u64, now_ms: i64) -> anyhow::Result<()> {
        tx.execute(
            "UPDATE spool SET acked_at = ?3, bytes = length(CAST(frame AS BLOB)) WHERE thread = ?1 AND seq <= ?2 AND acked_at IS NULL",
            params![thread.as_str(), seq as i64, now_ms],
        )?;
        tx.execute(
            "UPDATE threads SET acked = MAX(acked, ?2) WHERE thread = ?1",
            params![thread.as_str(), seq as i64],
        )?;
        // Kept even for a thread not made here yet: it starts from there.
        tx.execute(
            "INSERT INTO thread_bases (thread, seq) VALUES (?1, ?2) ON CONFLICT (thread) DO UPDATE SET seq = MAX(seq, ?2)",
            params![thread.as_str(), seq as i64],
        )?;
        // Put back over a gap, and acknowledged again up to it: the mark
        // goes on past the gap, to what it had acknowledged before.
        let upto: Option<i64> = tx
            .prepare_cached("DELETE FROM thread_gaps WHERE thread = ?1 AND resume <= ?2 RETURNING upto")?
            .query_row(params![thread.as_str(), seq as i64], |row| row.get(0))
            .optional()?;
        if let Some(upto) = upto {
            tx.execute("UPDATE threads SET acked = MAX(acked, ?2) WHERE thread = ?1", params![thread.as_str(), upto])?;
            tx.execute("UPDATE thread_bases SET seq = MAX(seq, ?2) WHERE thread = ?1", params![thread.as_str(), upto])?;
        }
        Ok(())
    }

    /// Lets go of pieces the hub acknowledged past [`SPOOL_ACKED_KEEP`]:
    /// how many went. Never one still waiting.
    pub fn prune_acked(&self, now_ms: i64) -> anyhow::Result<usize> {
        self.prune_acked_with(now_ms, SPOOL_ACKED_KEEP)
    }

    /// As [`Store::prune_acked`], within `keep`: a batch
    /// ([`PRUNE_ACKED_BATCH`] pieces, [`PRUNE_ACKED_BYTES`]) per write, the
    /// store let go between them, so no other write waits on all of it at
    /// once.
    pub fn prune_acked_with(&self, now_ms: i64, keep: SpoolKeep) -> anyhow::Result<usize> {
        self.prune_acked_batched(now_ms, keep, PRUNE_ACKED_BATCH, PRUNE_ACKED_BYTES)
    }

    fn prune_acked_batched(&self, now_ms: i64, keep: SpoolKeep, batch: usize, batch_bytes: i64) -> anyhow::Result<usize> {
        let clock = self.prune_clock(now_ms);
        let mut total = 0;
        loop {
            let pruned = {
                let mut db = self.db();
                let tx = db.transaction()?;
                let pruned = Self::prune_acked_in(&tx, clock, keep, batch, batch_bytes)?;
                tx.commit()?;
                pruned
            };
            total += pruned.rows;
            if !pruned.more {
                break;
            }
        }
        self.acked_pruned_at.store(now_ms, std::sync::atomic::Ordering::Release);
        Ok(total)
    }

    /// The line to the hub was lost at `now_ms`: the keep of acknowledged
    /// pieces by age stands still from then until the next welcome
    /// ([`Store::line_down_at`]). A loss already standing keeps its time.
    /// Written to `meta` once per outage, so a restart before the next
    /// welcome keeps it too; a write that fails is tried at the next loss.
    pub fn line_lost(&self, now_ms: i64) {
        let _ = self.line_down_at.compare_exchange(0, now_ms.max(1), std::sync::atomic::Ordering::AcqRel, std::sync::atomic::Ordering::Acquire);
        if self.line_down_kept.swap(true, std::sync::atomic::Ordering::AcqRel) {
            return;
        }
        let db = self.db();
        // Read under `db`: a welcome's write, which takes the row out, is
        // either all before this or all after.
        let at = self.line_down_at.load(std::sync::atomic::Ordering::Acquire);
        if at <= 0 {
            self.line_down_kept.store(false, std::sync::atomic::Ordering::Release);
            return;
        }
        if let Err(err) = db.execute(
            // A row already there is one the open passed over (not a time,
            // or not after 0): this outage's loss takes its place.
            "INSERT INTO meta (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            rusqlite::params![LINE_DOWN_AT_KEY, at.to_string()],
        ) {
            self.line_down_kept.store(false, std::sync::atomic::Ordering::Release);
            tracing::warn!(error = %err, "when the line to the hub was lost was not written; a restart before the next welcome counts from its last acknowledgement");
        }
    }

    /// Since when no hub has welcomed this node; none while one has.
    pub fn line_down_since(&self) -> Option<i64> {
        Some(self.line_down_at.load(std::sync::atomic::Ordering::Acquire)).filter(|at| *at > 0)
    }

    /// The time the keep of acknowledged pieces by age goes by: `now_ms`,
    /// or while no hub has welcomed this node, when that began, whichever
    /// is earlier. Their count and bytes are kept bounded all the same.
    fn prune_clock(&self, now_ms: i64) -> i64 {
        self.line_down_since().map_or(now_ms, |down| now_ms.min(down))
    }

    /// Acknowledged pieces, newest first (by when acknowledged, then by
    /// their order in the spool): each beyond `keep`'s age, count or bytes
    /// goes, and with it every one older; at most `batch` of them, oldest
    /// first, and no more once those before it come to `batch_bytes` (the
    /// first goes whatever its size). Rows still waiting (`acked_at` none)
    /// are not read.
    fn prune_acked_in(tx: &rusqlite::Transaction<'_>, now_ms: i64, keep: SpoolKeep, batch: usize, batch_bytes: i64) -> anyhow::Result<Pruned> {
        let (batch, batch_bytes) = (batch.max(1), batch_bytes.max(1));
        let mut statement = tx.prepare_cached(
            "DELETE FROM spool WHERE n IN (
                 SELECT n FROM (
                     SELECT n, acked_at,
                         SUM(COALESCE(bytes, 0)) OVER oldest - COALESCE(bytes, 0) AS freed_before
                     FROM (
                         SELECT n, acked_at, bytes,
                             ROW_NUMBER() OVER newest AS place,
                             SUM(COALESCE(bytes, 0)) OVER newest AS kept_bytes
                         FROM spool WHERE acked_at IS NOT NULL
                         WINDOW newest AS (ORDER BY acked_at DESC, n DESC ROWS BETWEEN UNBOUNDED PRECEDING AND CURRENT ROW)
                     )
                     WHERE acked_at < ?1 OR place > ?2 OR kept_bytes > ?3
                     WINDOW oldest AS (ORDER BY acked_at, n ROWS BETWEEN UNBOUNDED PRECEDING AND CURRENT ROW)
                 )
                 WHERE freed_before < ?5
                 ORDER BY acked_at, n
                 LIMIT ?4
             ) RETURNING COALESCE(bytes, 0)",
        )?;
        let sizes = statement
            .query_map(params![now_ms.saturating_sub(keep.keep_ms), keep.max_rows, keep.max_bytes, batch as i64, batch_bytes], |row| row.get::<_, i64>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        let bytes: i64 = sizes.iter().sum();
        Ok(Pruned { rows: sizes.len(), more: sizes.len() >= batch || bytes >= batch_bytes })
    }

    /// What a hub's welcome says it holds of each thread ([`pill_proto::wire::Welcome::have`]),
    /// taken in one step. A thread it holds more of than was acknowledged
    /// is acknowledged so far ([`Store::ack`]). One it holds less of (it
    /// was put back to an earlier copy of its record, as `pill-watchdog`
    /// does on a probation that fails) has the pieces it lost waiting again
    /// (`Store::roll_back_in`): those it had acknowledged, kept here
    /// ([`SPOOL_ACKED_KEEP`]) and following on from what it holds with no
    /// gap, ahead of those it never had, so the line sends them in the
    /// order of their numbers; and its acknowledged mark is put back to
    /// what the hub holds. Pieces lost and no longer kept here are said in
    /// [`RolledBack::missing`]: the hub is left without them, and no kept
    /// piece past the first of them waits again. A thread the welcome does not name is
    /// left as it is: the hub names no thread it holds nothing of, nor one
    /// no longer this node's, and the two cannot be told apart here. Taken
    /// again, the same welcome changes nothing.
    ///
    /// Acknowledgements of an earlier session written after this are not
    /// written ([`Store::ack_since`] with [`Welcomed::epoch`]).
    pub fn welcome(&self, have: &[(ThreadId, u64)], now_ms: i64) -> anyhow::Result<Welcomed> {
        let mut db = self.db();
        let tx = db.transaction()?;
        let mut rolled_back = Vec::new();
        for (thread, hub_has) in have {
            let acked: Option<i64> = tx
                .query_row("SELECT acked FROM threads WHERE thread = ?1", [thread.as_str()], |row| row.get(0))
                .optional()?;
            let acked = acked.unwrap_or(0).max(0) as u64;
            if *hub_has < acked {
                rolled_back.push(Self::roll_back_in(&tx, thread, *hub_has, acked)?);
            }
            Self::ack_in(&tx, thread, *hub_has, now_ms)?;
        }
        let pruned = Self::prune_acked_in(&tx, now_ms, SPOOL_ACKED_KEEP, PRUNE_ACKED_BATCH, PRUNE_ACKED_BYTES)?;
        // A hub holds the line again: the loss kept for a restart goes with
        // this write, or stays with it undone.
        tx.execute("DELETE FROM meta WHERE key = ?1", [LINE_DOWN_AT_KEY])?;
        // Counted while `db` is held, before the commit: no acknowledgement
        // of an earlier session is written once this one is.
        let epoch = self.welcomes.fetch_add(1, std::sync::atomic::Ordering::AcqRel) + 1;
        if let Err(err) = tx.commit() {
            // Nothing changed: acknowledgements of the session before are
            // still that session's to write.
            self.welcomes.fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
            return Err(err.into());
        }
        // A hub holds the node's line again: the keep by age goes on. Set
        // while `db` is held, as the row went: a loss after this is
        // written again.
        self.line_down_at.store(0, std::sync::atomic::Ordering::Release);
        self.line_down_kept.store(false, std::sync::atomic::Ordering::Release);
        drop(db);
        if !pruned.more {
            self.acked_pruned_at.store(now_ms, std::sync::atomic::Ordering::Release);
        }
        if rolled_back.iter().any(|back| back.replayed > 0) {
            self.spool_rev.fetch_add(1, std::sync::atomic::Ordering::Release);
        }
        Ok(Welcomed { epoch, rolled_back })
    }

    /// What a thread whose hub holds `hub_has` of it, less than the
    /// `acked_was` it acknowledged, is sent again ([`Store::welcome`]).
    ///
    /// The pieces it lost that are kept here and follow on from `hub_has`
    /// with no gap wait again, and its acknowledged mark goes back to
    /// `hub_has`. A kept piece past the first one no longer here stays
    /// acknowledged, let go in its time ([`Store::prune_acked`]): sent, it
    /// would only meet the gap before it. With nothing to send again (the
    /// first piece lost is no longer here) nothing changes, its mark
    /// included, so a thread left with only a gap is not kept open for it.
    /// With a gap past those sent again, the mark goes back to `hub_has`
    /// until they are acknowledged again, then on past the gap to
    /// `acked_was` (`thread_gaps`): the same in the end.
    ///
    /// The rows keep their place in the spool where their places already
    /// follow their numbers (as they are made): their mark is cleared in
    /// place, no frame read. Else (a file written otherwise) those to send
    /// and every one of the thread's still waiting are written again, in
    /// the order of their numbers, after every row the spool holds.
    fn roll_back_in(tx: &rusqlite::Transaction<'_>, thread: &ThreadId, hub_has: u64, acked_was: u64) -> anyhow::Result<RolledBack> {
        // (place, number, acknowledged) of each of its rows after `hub_has`.
        let rows: Vec<(i64, u64, bool)> = {
            let mut statement = tx.prepare_cached("SELECT n, seq, acked_at IS NOT NULL FROM spool WHERE thread = ?1 AND seq > ?2 ORDER BY seq")?;
            statement
                .query_map(params![thread.as_str(), hub_has as i64], |row| Ok((row.get(0)?, row.get::<_, i64>(1)?.max(0) as u64, row.get(2)?)))?
                .collect::<Result<Vec<_>, _>>()?
        };
        // What the hub lost and is no longer here, in runs; and how far
        // what is here follows on from what it holds.
        let mut missing = Vec::new();
        let mut next = hub_has + 1;
        let mut contiguous_end = hub_has;
        for (_, seq, _) in &rows {
            let seq = *seq;
            if seq > acked_was {
                break;
            }
            if seq > next {
                missing.push((next, seq - 1));
            }
            if seq == contiguous_end + 1 && missing.is_empty() {
                contiguous_end = seq;
            }
            next = seq + 1;
        }
        if next <= acked_was {
            missing.push((next, acked_was));
        }
        let replayed = contiguous_end - hub_has;
        let pending = rows.iter().filter(|(_, seq, acked)| *seq > acked_was && !*acked).count() as u64;
        let back = RolledBack { thread: thread.clone(), hub_has, acked_was, replayed, pending, missing };
        if replayed == 0 {
            return Ok(back);
        }
        // Those sent again, then those still waiting, in the order of
        // their numbers: in place when their places already follow it.
        let goes: Vec<(i64, u64)> = rows
            .iter()
            .filter(|(_, seq, acked)| *seq <= contiguous_end || (*seq > acked_was && !*acked))
            .map(|(n, seq, _)| (*n, *seq))
            .collect();
        if goes.windows(2).all(|pair| pair[0].0 < pair[1].0) {
            tx.execute(
                "UPDATE spool SET acked_at = NULL, bytes = NULL WHERE thread = ?1 AND seq > ?2 AND seq <= ?3 AND acked_at IS NOT NULL",
                params![thread.as_str(), hub_has as i64, contiguous_end as i64],
            )?;
        } else {
            let mut kept = Vec::with_capacity(goes.len());
            {
                let mut read = tx.prepare_cached("SELECT at, frame FROM spool WHERE thread = ?1 AND seq = ?2")?;
                for (_, seq) in &goes {
                    let (at, frame): (i64, String) = read.query_row(params![thread.as_str(), *seq as i64], |row| Ok((row.get(0)?, row.get(1)?)))?;
                    kept.push((*seq, at, frame));
                }
            }
            let mut delete = tx.prepare_cached("DELETE FROM spool WHERE thread = ?1 AND seq = ?2")?;
            for (seq, ..) in &kept {
                delete.execute(params![thread.as_str(), *seq as i64])?;
            }
            let mut insert = tx.prepare_cached("INSERT INTO spool (thread, seq, at, frame) VALUES (?1, ?2, ?3, ?4)")?;
            for (seq, at, frame) in &kept {
                insert.execute(params![thread.as_str(), *seq as i64, at, frame])?;
            }
        }
        tx.execute("UPDATE threads SET acked = ?2 WHERE thread = ?1", params![thread.as_str(), hub_has as i64])?;
        tx.execute("UPDATE thread_bases SET seq = ?2 WHERE thread = ?1 AND seq > ?2", params![thread.as_str(), hub_has as i64])?;
        // A gap past those sent again: once they are acknowledged, the mark
        // goes on past it ([`Store::ack`]). A gap still waiting on an
        // earlier put-back (`resume` past `acked_was`) lies past all this
        // one looked at: it stays, and with a gap of this one's own the
        // mark goes on to the further of the two. Only one already passed
        // (left by an older node) is let go.
        if back.missing.is_empty() {
            tx.execute("DELETE FROM thread_gaps WHERE thread = ?1 AND resume <= ?2", params![thread.as_str(), acked_was as i64])?;
        } else {
            tx.execute(
                "INSERT INTO thread_gaps (thread, resume, upto) VALUES (?1, ?2, ?3) ON CONFLICT (thread) DO UPDATE SET resume = ?2, \
                 upto = CASE WHEN thread_gaps.resume > ?3 THEN MAX(thread_gaps.upto, ?3) ELSE ?3 END",
                params![thread.as_str(), contiguous_end as i64, acked_was as i64],
            )?;
        }
        Ok(back)
    }

    /// Pieces not yet acknowledged, in the order they were made, after the
    /// one numbered `after` in that order: that number, when the piece was
    /// made, and the frame.
    pub fn kept_after(&self, after: i64, limit: usize) -> anyhow::Result<Vec<(i64, i64, String)>> {
        Self::kept_after_in(&self.db(), after, limit)
    }

    pub fn kept(&self) -> anyhow::Result<u64> {
        Self::kept_in(&self.db())
    }

    fn kept_after_in(db: &Connection, after: i64, limit: usize) -> anyhow::Result<Vec<(i64, i64, String)>> {
        let mut statement = db.prepare_cached("SELECT n, at, frame FROM spool WHERE acked_at IS NULL AND n > ?1 ORDER BY n LIMIT ?2")?;
        let rows = statement
            .query_map(params![after, limit as i64], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    fn kept_in(db: &Connection) -> anyhow::Result<u64> {
        Ok(db.query_row("SELECT COUNT(*) FROM spool WHERE acked_at IS NULL", [], |row| row.get::<_, i64>(0))? as u64)
    }

    /// How many writes of pieces the spool has had ([`Store::append`]),
    /// counted from 1. Read before [`Store::try_kept_after`]: a piece kept
    /// after the read changes it, so it is never missed.
    pub fn spool_rev(&self) -> u64 {
        self.spool_rev.load(std::sync::atomic::Ordering::Acquire)
    }

    /// As [`Store::kept_after`], or `None` at once while `db` is busy: the
    /// line's writer never waits on the file to send what is not in it.
    pub fn try_kept_after(&self, after: i64, limit: usize) -> anyhow::Result<Option<Vec<(i64, i64, String)>>> {
        let Some(db) = self.try_db() else { return Ok(None) };
        Ok(Some(Self::kept_after_in(&db, after, limit)?))
    }

    /// As [`Store::kept`], or `None` at once while `db` is busy.
    pub fn try_kept(&self) -> anyhow::Result<Option<u64>> {
        let Some(db) = self.try_db() else { return Ok(None) };
        Ok(Some(Self::kept_in(&db)?))
    }

    /// The ids of the messages already in a thread's list.
    pub fn seen(&self, thread: &ThreadId) -> anyhow::Result<HashSet<String>> {
        let db = self.db();
        let mut statement = db.prepare_cached("SELECT entry FROM seen WHERE thread = ?1")?;
        let rows = statement
            .query_map([thread.as_str()], |row| row.get(0))?
            .collect::<Result<HashSet<String>, _>>()?;
        Ok(rows)
    }

    // --- what the hub asked for ------------------------------------------------

    /// Note a frame from the hub. A frame seen before is not applied again.
    pub fn take(&self, id: &str, frame: &str, now: i64) -> anyhow::Result<Inbox> {
        let db = self.db();
        let known: Option<(i64, i64, Option<String>, i64)> = db
            .query_row("SELECT done, ok, error, rotated FROM inbox WHERE id = ?1", [id], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })
            .optional()?;
        match known {
            Some((0, _, _, _)) => Ok(Inbox::Unfinished),
            Some((_, ok, error, rotated)) => Ok(Inbox::Done { ok: ok != 0, error, rotated: ok != 0 && rotated != 0 }),
            None => {
                db.execute("INSERT INTO inbox (id, frame, at) VALUES (?1, ?2, ?3)", params![id, frame, now])?;
                Ok(Inbox::New)
            }
        }
    }

    /// A frame done before is taken once more, as when it first came
    /// ([`Inbox::New`]): kept again to be finished at the next start, should
    /// the node stop meanwhile.
    pub fn take_again(&self, id: &str, frame: &str, now: i64) -> anyhow::Result<()> {
        self.db().execute("UPDATE inbox SET done = 0, ok = 0, error = NULL, rotated = 0, frame = ?2, at = ?3 WHERE id = ?1", params![id, frame, now])?;
        Ok(())
    }

    /// Before a sandbox sleeps: nothing a grant of the hub's wrote is left
    /// in the node's file or its write-ahead log. Every frame done is
    /// blanked (one kept by a binary from before, which blanked none); a
    /// turn's start not done that still holds its grant (kept before
    /// [`inbox_frame_without_grant`]) is kept without it, and one naming a
    /// grant that cannot be read is blanked; deleted content is zeroed
    /// (`secure_delete`); and the log is folded back and emptied, waiting a
    /// short while on a walk under way. A file from before deleted
    /// content was zeroed (one with no [`SECURE_DELETE_VACUUMED_KEY`]) is
    /// rewritten whole once first, as its free space may still hold what a
    /// binary from before freed ([`Store::vacuum_for_secure_delete`]). Fails where
    /// it could not be rewritten, or the log could not be folded back
    /// whole, so the sleep is never said scrubbed when it may not be.
    pub fn scrub_for_sleep(&self) -> anyhow::Result<()> {
        self.scrub_for_sleep_with(VACUUM_MAX_LIVE_BYTES, free_bytes)
    }

    /// [`Store::scrub_for_sleep`], with the most a file may hold to be
    /// rewritten and how the room on a disk is read.
    fn scrub_for_sleep_with(&self, max_live_bytes: u64, free_bytes: impl Fn(&Path) -> std::io::Result<u128>) -> anyhow::Result<()> {
        let db = self.db();
        db.pragma_update(None, "secure_delete", "ON")?;
        db.execute("UPDATE inbox SET frame = '' WHERE done = 1 AND frame != ''", [])?;
        let mut statement = db.prepare("SELECT id, frame FROM inbox WHERE done = 0 AND frame != '' AND instr(frame, '\"grant\"') > 0")?;
        let held: Vec<(String, String)> = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?.collect::<Result<_, _>>()?;
        drop(statement);
        for (id, frame) in held {
            let kept = match serde_json::from_str::<pill_proto::wire::HubFrame>(&frame) {
                Ok(read) => match inbox_frame_without_grant(&read) {
                    None => continue,
                    Some(Ok(kept)) => kept,
                    Some(Err(err)) => {
                        tracing::warn!(order = %id, error = %err, "a turn's start could not be kept without its grant: blanked");
                        String::new()
                    }
                },
                Err(_) => String::new(),
            };
            db.execute("UPDATE inbox SET frame = ?2 WHERE id = ?1 AND done = 0", params![id, kept])?;
        }
        let rewritten: Option<String> = db.query_row("SELECT value FROM meta WHERE key = ?1", [SECURE_DELETE_VACUUMED_KEY], |row| row.get(0)).optional()?;
        if rewritten.is_none() {
            self.vacuum_for_secure_delete(&db, max_live_bytes, &free_bytes, "before the sleep")?;
        }
        let _busy = BusyFor::set(&db, SCRUB_BUSY)?;
        let (busy, log, folded): (i64, i64, i64) = db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
        if busy != 0 || log != folded {
            anyhow::bail!("the write-ahead log was not folded back whole (busy {busy}, {folded} of {log} frames)");
        }
        Ok(())
    }

    /// On a sandbox server, at its start: a file from before deleted
    /// content was zeroed (one with no [`SECURE_DELETE_VACUUMED_KEY`]) is
    /// rewritten whole once now, as [`Store::scrub_for_sleep`] would before
    /// its first sleep, so a large one never has the sleep's barrier wait on
    /// it (the hub's `REVOKE_WITHIN`). Past the trial it is changed over to
    /// give back its freed pages in the same rewrite
    /// ([`Store::enable_incremental_vacuum`]), never rewritten twice. Never
    /// on any other node (`sandbox_server` false): a desktop's file is
    /// rewritten only as it ever was. Whether it was rewritten now. Fails
    /// where it could not be, never noting it was: its first sleep then
    /// rewrites it, failing closed as before.
    pub fn vacuum_at_sandbox_start(&self, sandbox_server: bool) -> anyhow::Result<bool> {
        self.vacuum_at_sandbox_start_with(sandbox_server, VACUUM_MAX_LIVE_BYTES, free_bytes)
    }

    /// [`Store::vacuum_at_sandbox_start`], with the most a file may hold to
    /// be rewritten and how the room on a disk is read.
    fn vacuum_at_sandbox_start_with(&self, sandbox_server: bool, max_live_bytes: u64, free_bytes: impl Fn(&Path) -> std::io::Result<u128>) -> anyhow::Result<bool> {
        if !sandbox_server {
            return Ok(false);
        }
        let db = self.db();
        let rewritten: Option<String> = db.query_row("SELECT value FROM meta WHERE key = ?1", [SECURE_DELETE_VACUUMED_KEY], |row| row.get(0)).optional()?;
        if rewritten.is_some() {
            return Ok(false);
        }
        db.pragma_update(None, "secure_delete", "ON")?;
        let mode: i64 = db.pragma_query_value(None, "auto_vacuum", |row| row.get(0))?;
        if self.contracting() && mode != AUTO_VACUUM_INCREMENTAL {
            // Takes effect with the rewrite below, or not at all.
            db.pragma_update(None, "auto_vacuum", "INCREMENTAL")?;
        }
        let done = self.vacuum_for_secure_delete(&db, max_live_bytes, &free_bytes, "at the sandbox's start");
        checkpoint_now(&db);
        done.map(|()| true)
    }

    /// A file from before deleted content was zeroed, rewritten whole once
    /// ([`Store::scrub_for_sleep`], [`Store::vacuum_at_sandbox_start`]):
    /// every page written anew, so nothing a binary from before freed is
    /// left in it. Guarded as the change-over is
    /// ([`Store::enable_incremental_vacuum`]): only while what it holds is
    /// at most `max_live_bytes`, and while the disk beside it and the
    /// temporary folder each have room for two copies of it and a margin.
    /// Fails where it is not rewritten, never noting it was; noted done
    /// once it is, so no later sleep rewrites it again. `when`: said in why
    /// it failed.
    fn vacuum_for_secure_delete(&self, db: &Connection, max_live_bytes: u64, free_bytes: &impl Fn(&Path) -> std::io::Result<u128>, when: &str) -> anyhow::Result<()> {
        let started = std::time::Instant::now();
        let (pages, free, page_size) = page_counts(db)?;
        let live_bytes = pages.saturating_sub(free).saturating_mul(page_size);
        if live_bytes > max_live_bytes {
            anyhow::bail!("the node's file holds too much ({live_bytes} bytes) to rewrite {when}: what it freed before deleted content was zeroed may still be in it");
        }
        let needed = u128::from(live_bytes) * 2 + u128::from(VACUUM_FREE_MARGIN);
        let beside = self.path.parent().filter(|dir| !dir.as_os_str().is_empty()).unwrap_or(Path::new("."));
        let temp = std::env::temp_dir();
        for dir in [beside, temp.as_path()] {
            let available = free_bytes(dir).map_err(|err| anyhow::anyhow!("the room on the disk at {} could not be read, so the node's file was not rewritten {when}: {err}", dir.display()))?;
            if available < needed {
                anyhow::bail!("too little room on the disk at {} ({available} of {needed} bytes) to rewrite the node's file {when}", dir.display());
            }
        }
        {
            let _busy = BusyFor::set(db, SCRUB_BUSY)?;
            db.execute_batch("VACUUM;")?;
        }
        db.execute("INSERT INTO meta (key, value) VALUES (?1, '1') ON CONFLICT (key) DO UPDATE SET value = '1'", [SECURE_DELETE_VACUUMED_KEY])?;
        tracing::info!(pages, freelist = free, live_bytes, ms = started.elapsed().as_millis() as u64, "the node's file was rewritten once {when}: nothing freed before deleted content was zeroed is left in it");
        Ok(())
    }

    /// What a frame from the hub came to, when it is done; nothing is noted.
    pub fn done(&self, id: &str) -> anyhow::Result<Option<(bool, Option<String>)>> {
        Ok(self
            .db()
            .query_row("SELECT ok, error FROM inbox WHERE id = ?1 AND done = 1", [id], |row| Ok((row.get::<_, i64>(0)? != 0, row.get(1)?)))
            .optional()?)
    }

    pub fn finish(&self, id: &str, ok: bool, error: Option<&str>) -> anyhow::Result<()> {
        self.finish_with(id, ok, error, false)
    }

    /// [`Store::finish`], noting too whether a turn's start rotated its
    /// thread's session (`rotated`), so the same frame sent again is
    /// answered the same way ([`Inbox::Done`]).
    pub fn finish_with(&self, id: &str, ok: bool, error: Option<&str>, rotated: bool) -> anyhow::Result<()> {
        self.db().execute(
            FINISH_FRAME,
            params![id, ok as i64, error, crate::node::now_ms(), (ok && rotated) as i64],
        )?;
        Ok(())
    }

    /// The prompt a message noted before is given with: a turn whose
    /// session rotated after its message was noted is given the brief too
    /// ([`crate::drive`]), and a later look at the message reads the same.
    pub fn set_message_prompt(&self, thread: &ThreadId, message: &str, prompt: &str) -> anyhow::Result<()> {
        self.db().execute("UPDATE messages SET prompt = ?3 WHERE thread = ?1 AND id = ?2", params![thread.as_str(), message, prompt])?;
        Ok(())
    }

    /// Frames from the hub that were taken and never finished.
    pub fn unfinished(&self) -> anyhow::Result<Vec<String>> {
        let db = self.db();
        let mut statement = db.prepare("SELECT frame FROM inbox WHERE done = 0 ORDER BY at, id")?;
        let rows = statement.query_map([], |row| row.get(0))?.collect::<Result<Vec<String>, _>>()?;
        Ok(rows)
    }

    // --- messages the hub sent ---------------------------------------------------

    pub fn add_message(&self, thread: &ThreadId, message: &MessageRow) -> anyhow::Result<()> {
        self.db().execute(
            "INSERT OR IGNORE INTO messages (thread, id, sender, text, prompt, steer, model, mentions, ephemeral, files, via, in_app, attachments, via_from, sender_name, silent, attached, turn_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)",
            params![
                thread.as_str(),
                message.id,
                message.sender,
                message.text,
                message.prompt,
                message.steer as i64,
                message.model,
                message.mentions,
                message.ephemeral,
                message.files,
                message.via,
                message.in_app as i64,
                serde_json::to_string(&message.attachments)?,
                message.via_from,
                message.sender_name,
                message.silent as i64,
                message.attached.map(i64::from),
                message.turn_id.as_ref().map(TurnId::as_str)
            ],
        )?;
        Ok(())
    }

    /// Whether the hub started a turn of the thread with any message but
    /// `message` before: none means the turn for `message` is the first of
    /// the thread's harness session. A message only steered into a running
    /// turn began none.
    pub fn turned_before(&self, thread: &ThreadId, message: &str) -> anyhow::Result<bool> {
        Ok(self.db().query_row(
            "SELECT EXISTS (SELECT 1 FROM messages WHERE thread = ?1 AND steer = 0 AND id != ?2)",
            params![thread.as_str(), message],
            |row| row.get(0),
        )?)
    }

    /// How many compactions the thread's list has marked, ever
    /// (`compactions` in its merge state): none for a thread this node does
    /// not hold, or whose merge state it cannot read.
    pub fn compactions(&self, thread: &ThreadId) -> anyhow::Result<u64> {
        let count: Option<i64> = self
            .db()
            .query_row(
                "SELECT COALESCE(json_extract(merge, '$.compactions'), 0) FROM threads WHERE thread = ?1 AND json_valid(merge)",
                [thread.as_str()],
                |row| row.get(0),
            )
            .optional()?;
        Ok(count.and_then(|count| u64::try_from(count).ok()).unwrap_or(0))
    }

    /// What the thread's lazy harness's note goes by, in one read of its
    /// merge state: its counts of compactions and of fresh sessions that
    /// dropped a measured context, and whether it holds a figure for the
    /// context now. Nothing (all nought) for a thread this node does not
    /// hold, or whose merge state it cannot read.
    pub fn lazy_note_state(&self, thread: &ThreadId) -> anyhow::Result<LazyNoteState> {
        let read: Option<(i64, i64, bool)> = self
            .db()
            .query_row(
                "SELECT COALESCE(json_extract(merge, '$.compactions'), 0), COALESCE(json_extract(merge, '$.session_resets'), 0), \
                 json_extract(merge, '$.context_used') IS NOT NULL FROM threads WHERE thread = ?1 AND json_valid(merge)",
                [thread.as_str()],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        let count = |n: i64| u64::try_from(n).unwrap_or(0);
        Ok(read.map_or_else(LazyNoteState::default, |(compactions, resets, has_context)| LazyNoteState { compactions: count(compactions), resets: count(resets), has_context }))
    }

    /// When the thread's lazy harness was last told its most used tools, if
    /// it was since this node kept it.
    pub fn lazy_note(&self, thread: &ThreadId) -> anyhow::Result<Option<LazyNote>> {
        Ok(self
            .db()
            .query_row("SELECT compactions, message, resets, absorb_reset, owed FROM lazy_notes WHERE thread = ?1", [thread.as_str()], |row| {
                Ok(LazyNote {
                    compactions: u64::try_from(row.get::<_, i64>(0)?).unwrap_or(0),
                    message: row.get(1)?,
                    resets: u64::try_from(row.get::<_, i64>(2)?).unwrap_or(0),
                    absorb_reset: row.get::<_, i64>(3)? != 0,
                    owed: row.get::<_, i64>(4)? != 0,
                })
            })
            .optional()?)
    }

    /// The thread's lazy harness was told its most used tools with
    /// `message`'s turn, at `compactions` and `resets` (`absorb_reset`: as
    /// [`LazyNote::absorb_reset`]), and the turn was given: kept in place
    /// of what was kept before, as it is, so a count an older binary set
    /// back to nought is one that differs, and the next turn is told again.
    /// Nothing is owed from here.
    pub fn note_lazy_note(&self, thread: &ThreadId, compactions: u64, resets: u64, absorb_reset: bool, message: &str) -> anyhow::Result<()> {
        let compactions = i64::try_from(compactions).unwrap_or(i64::MAX);
        let resets = i64::try_from(resets).unwrap_or(i64::MAX);
        self.db().execute(
            "INSERT INTO lazy_notes (thread, compactions, message, resets, absorb_reset, owed) VALUES (?1, ?2, ?3, ?4, ?5, 0) \
             ON CONFLICT (thread) DO UPDATE SET compactions = excluded.compactions, message = excluded.message, \
             resets = excluded.resets, absorb_reset = excluded.absorb_reset, owed = 0",
            params![thread.as_str(), compactions, message, resets, i64::from(absorb_reset)],
        )?;
        Ok(())
    }

    /// Follow-up 14B N2: a steer told the note at `compactions` and `resets`
    /// reached the agent: noted as [`Self::note_lazy_note`] does, unless the
    /// note kept is newer — kept at a higher count, or at the same with
    /// nothing owed — which stands. One statement, so a newer note written
    /// between a read and this write (a turn told on another task) is never
    /// overwritten with a steer's older counts. Whether it was written.
    pub fn note_lazy_note_if_newer(&self, thread: &ThreadId, compactions: u64, resets: u64, absorb_reset: bool, message: &str) -> anyhow::Result<bool> {
        let compactions = i64::try_from(compactions).unwrap_or(i64::MAX);
        let resets = i64::try_from(resets).unwrap_or(i64::MAX);
        let written = self.db().execute(
            "INSERT INTO lazy_notes (thread, compactions, message, resets, absorb_reset, owed) VALUES (?1, ?2, ?3, ?4, ?5, 0) \
             ON CONFLICT (thread) DO UPDATE SET compactions = excluded.compactions, message = excluded.message, \
             resets = excluded.resets, absorb_reset = excluded.absorb_reset, owed = 0 \
             WHERE lazy_notes.compactions <= excluded.compactions AND lazy_notes.resets <= excluded.resets \
             AND (lazy_notes.owed != 0 OR lazy_notes.compactions < excluded.compactions OR lazy_notes.resets < excluded.resets)",
            params![thread.as_str(), compactions, message, resets, i64::from(absorb_reset)],
        )?;
        Ok(written > 0)
    }

    /// Follow-up 14B M5: the turn `message` began, told the note, was
    /// refused or dropped by the engine after it was noted: the next turn
    /// is told. Only the note kept for that very message is marked owed —
    /// a newer turn's note, written since, stays as it is.
    pub fn mark_lazy_note_owed_for_message(&self, thread: &ThreadId, message: &str) -> anyhow::Result<bool> {
        let marked = self.db().execute(
            "UPDATE lazy_notes SET owed = 1 WHERE thread = ?1 AND message = ?2 AND owed = 0",
            params![thread.as_str(), message],
        )?;
        Ok(marked > 0)
    }

    /// A turn given after one told with an absorb spent it: the note is kept
    /// at `resets`, the count now, and absorbs nothing more, so a later
    /// reset is a session that lost the note (a switch back the engine
    /// resumed never swallows the next retirement). Only a given note that
    /// still absorbs is changed: one owed stays as it is.
    pub fn disarm_lazy_note_absorb(&self, thread: &ThreadId, resets: u64) -> anyhow::Result<()> {
        let resets = i64::try_from(resets).unwrap_or(i64::MAX);
        self.db().execute(
            "UPDATE lazy_notes SET resets = ?2, absorb_reset = 0 WHERE thread = ?1 AND absorb_reset != 0 AND owed = 0",
            params![thread.as_str(), resets],
        )?;
        Ok(())
    }

    /// Hill-Climb Wave 12A: fresh sessions a turn began told the thread's
    /// lazy harness its tools counted resets up to `resets`: the note is
    /// kept as told at that count, its absorb spent, so the next turn is
    /// not told again for them. A thread with nothing kept is kept at
    /// `compactions` (its count as the first was told), with no message's
    /// turn. One owed, or kept at as many resets or more, stays as it is.
    /// The merge state's own count (`session_resets`) is never changed.
    pub fn absorb_lazy_note_resets(&self, thread: &ThreadId, compactions: u64, resets: u64) -> anyhow::Result<()> {
        let compactions = i64::try_from(compactions).unwrap_or(i64::MAX);
        let resets = i64::try_from(resets).unwrap_or(i64::MAX);
        self.db().execute(
            "INSERT INTO lazy_notes (thread, compactions, message, resets, absorb_reset, owed) VALUES (?1, ?2, '', ?3, 0, 0) \
             ON CONFLICT (thread) DO UPDATE SET resets = excluded.resets, absorb_reset = 0 \
             WHERE lazy_notes.owed = 0 AND lazy_notes.resets < excluded.resets",
            params![thread.as_str(), compactions, resets],
        )?;
        Ok(())
    }

    /// A turn of `message` told the thread's lazy harness its tools and was
    /// never given (stopped, failed, refused): the next turn is told. What
    /// was kept of a turn that was given stays as it is, but for `owed` and
    /// `absorb_reset`: set when this turn absorbs (the session it began is
    /// still to start), kept while an earlier turn never given set it, and
    /// let go otherwise, so a reset a given turn already spent is never
    /// absorbed again. A thread with nothing kept is kept at what this turn
    /// would have been noted at.
    pub fn mark_lazy_note_owed(&self, thread: &ThreadId, compactions: u64, resets: u64, absorb_reset: bool, message: &str) -> anyhow::Result<()> {
        let compactions = i64::try_from(compactions).unwrap_or(i64::MAX);
        let resets = i64::try_from(resets).unwrap_or(i64::MAX);
        self.db().execute(
            "INSERT INTO lazy_notes (thread, compactions, message, resets, absorb_reset, owed) VALUES (?1, ?2, ?3, ?4, ?5, 1) \
             ON CONFLICT (thread) DO UPDATE SET owed = 1, \
             absorb_reset = CASE WHEN excluded.absorb_reset != 0 THEN 1 WHEN lazy_notes.owed != 0 THEN lazy_notes.absorb_reset ELSE 0 END",
            params![thread.as_str(), compactions, message, resets, i64::from(absorb_reset)],
        )?;
        Ok(())
    }

    fn read_message(row: &rusqlite::Row<'_>) -> rusqlite::Result<MessageRow> {
        Ok(MessageRow {
            id: row.get(0)?,
            sender: row.get(1)?,
            text: row.get(2)?,
            prompt: row.get(3)?,
            words: None,
            steer: row.get::<_, i64>(4)? != 0,
            model: row.get(5)?,
            mentions: row.get(6)?,
            ephemeral: row.get(7)?,
            files: row.get(8)?,
            via: row.get(9)?,
            in_app: row.get::<_, i64>(10)? != 0,
            // Unreadable: none, the paths still in its prompt's text.
            attachments: serde_json::from_str(&row.get::<_, String>(11)?).unwrap_or_default(),
            via_from: row.get(12)?,
            sender_name: row.get(13)?,
            silent: row.get::<_, i64>(14)? != 0,
            attached: row.get::<_, Option<i64>>(15)?.map(|attached| attached != 0),
            // Unreadable: none, as for one kept before.
            turn_id: row.get::<_, Option<String>>(16)?.and_then(|turn| TurnId::parse(&turn).ok()),
        })
    }

    pub fn message(&self, thread: &ThreadId, id: &str) -> anyhow::Result<Option<MessageRow>> {
        Ok(self
            .db()
            .query_row(
                "SELECT id, sender, text, prompt, steer, model, mentions, ephemeral, files, via, in_app, attachments, via_from, sender_name, silent, attached, turn_id FROM messages WHERE thread = ?1 AND id = ?2",
                params![thread.as_str(), id],
                Self::read_message,
            )
            .optional()?)
    }

    /// Every turn not ended, in every thread: its thread and the message
    /// that started it, in the order they came.
    pub fn turns_not_ended_anywhere(&self) -> anyhow::Result<Vec<(ThreadId, String)>> {
        let db = self.db();
        let mut statement = db.prepare(TURNS_NOT_ENDED_ANYWHERE)?;
        let rows = statement.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?.collect::<Result<Vec<_>, _>>()?;
        Ok(rows.into_iter().filter_map(|(thread, id)| Some((ThreadId::parse(&thread).ok()?, id))).collect())
    }

    /// Messages that were to start a turn, and whose turn has not ended.
    /// A turn asked for again after its turn was over is among them with
    /// its prompt blank ([`MessageRow::prompt`]): its order brings it anew,
    /// and the prompt here is never given to the engine again.
    pub fn turns_not_ended(&self, thread: &ThreadId) -> anyhow::Result<Vec<MessageRow>> {
        let db = self.db();
        let mut statement = db.prepare(
            "SELECT id, sender, text, prompt, steer, model, mentions, ephemeral, files, via, in_app, attachments, via_from, sender_name, silent, attached, turn_id FROM messages WHERE thread = ?1 AND steer = 0 AND answered = 0 ORDER BY rowid",
        )?;
        let rows = statement
            .query_map([thread.as_str()], Self::read_message)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn message_answered(&self, thread: &ThreadId, id: &str) -> anyhow::Result<bool> {
        Ok(self
            .db()
            .query_row(
                "SELECT answered FROM messages WHERE thread = ?1 AND id = ?2",
                params![thread.as_str(), id],
                |row| row.get::<_, i64>(0),
            )
            .optional()?
            .is_some_and(|answered| answered != 0))
    }

    /// Whether a turn this message was to start is still to end, as its row
    /// says: `false` of a steer, which starts none, and of one never noted.
    pub fn turn_to_end(&self, thread: &ThreadId, id: &str) -> anyhow::Result<bool> {
        Ok(self.db().query_row(
            "SELECT EXISTS (SELECT 1 FROM messages WHERE thread = ?1 AND id = ?2 AND steer = 0 AND answered = 0)",
            params![thread.as_str(), id],
            |row| row.get(0),
        )?)
    }

    /// Whether a message whose turn ended may be run again when the hub
    /// asks for it again: only one whose run was refused, or whose turn was
    /// cut or never began. One a turn ran to its end, or that was stopped,
    /// is never run twice.
    pub fn may_run_again(&self, thread: &ThreadId, id: &str) -> anyhow::Result<bool> {
        Ok(self
            .db()
            .query_row(
                "SELECT again FROM messages WHERE thread = ?1 AND id = ?2 AND steer = 0",
                params![thread.as_str(), id],
                |row| row.get::<_, i64>(0),
            )
            .optional()?
            .is_some_and(|again| again != 0))
    }

    /// The hub asks again for a turn that has ended: its message has a
    /// turn to run once more.
    /// `turn_id`: the record's turn it is asked for in now, in place of the
    /// one that ended.
    pub fn turn_asked_again(&self, thread: &ThreadId, id: &str, turn_id: Option<&TurnId>) -> anyhow::Result<()> {
        self.db().execute(
            "UPDATE messages SET answered = 0, again = 0, turn_id = ?3 WHERE thread = ?1 AND id = ?2 AND steer = 0",
            params![thread.as_str(), id, turn_id.map(TurnId::as_str)],
        )?;
        Ok(())
    }

    /// This message is given to the engine now, for the record's `turn_id`: a
    /// mark to run it again left by a run given before is spent
    /// ([`Store::turn_asked_again`]). Whether there was one.
    pub fn given_again(&self, thread: &ThreadId, id: &str, turn_id: Option<&TurnId>) -> anyhow::Result<bool> {
        let marked = self.db().execute(
            "UPDATE messages SET answered = 0, again = 0, turn_id = ?3 WHERE thread = ?1 AND id = ?2 AND steer = 0 AND again = 1",
            params![thread.as_str(), id, turn_id.map(TurnId::as_str)],
        )?;
        Ok(marked > 0)
    }

    /// The record's turn a message starts is `turn_id` now, whether its turn
    /// runs or not (none: the hub has ended it). Nothing else of it changes.
    pub fn set_message_turn(&self, thread: &ThreadId, id: &str, turn_id: Option<&TurnId>) -> anyhow::Result<()> {
        self.db().execute("UPDATE messages SET turn_id = ?3 WHERE thread = ?1 AND id = ?2 AND steer = 0", params![thread.as_str(), id, turn_id.map(TurnId::as_str)])?;
        Ok(())
    }

    /// The engine refused the run of this message, so its turn ended
    /// before it began: a frame that asks for it again runs it again,
    /// whatever the engine kept of it.
    pub fn run_refused(&self, thread: &ThreadId, id: &str) -> anyhow::Result<()> {
        let mut db = self.db();
        let tx = db.transaction()?;
        // Asked for again, it is given the prompt its order brings.
        tx.execute("UPDATE messages SET answered = 1, again = 1, prompt = '' WHERE thread = ?1 AND id = ?2 AND steer = 0", params![thread.as_str(), id])?;
        // A lazy harness told its tools with it never was: the next turn is
        // (a run refused after its turn was taken as begun, [`crate::drive`]'s
        // `watch_run`).
        tx.execute("UPDATE lazy_notes SET owed = 1 WHERE thread = ?1 AND message = ?2", params![thread.as_str(), id])?;
        // Nor was the agent told with it of its ended background work: owed
        // as before, ahead of what ended since.
        if let Some(told) = told_ended_work(&tx, thread)?.filter(|told| told.message == id) {
            if told.shown {
                let owed = match owed_ended_work(&tx, thread)? {
                    Some(since) => format!("{}\n\n{since}", told.text),
                    None => told.text,
                };
                set_owed_ended_work(&tx, thread, &owed)?;
            }
            set_told_ended_work(&tx, thread, None)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// This message's turn was cut (its harness, its engine or the node went
    /// down under it) or never began: a frame that asks for it again runs
    /// it again. That is how the hub runs a cut turn again.
    pub fn turn_cut(&self, thread: &ThreadId, id: &str) -> anyhow::Result<()> {
        self.db().execute(
            "UPDATE messages SET again = 1 WHERE thread = ?1 AND id = ?2 AND steer = 0",
            params![thread.as_str(), id],
        )?;
        Ok(())
    }

    /// The turn of this message, asked for in the record's `turn_id` (none:
    /// one that names none), never began before the node stopped: it is over,
    /// as cut, and its message runs again when asked for again. Whether it
    /// was: not one that ended since, nor one asked for since in another
    /// turn, and nothing of either is changed.
    pub fn cut_unbegun(&self, thread: &ThreadId, id: &str, turn_id: Option<&TurnId>) -> anyhow::Result<bool> {
        let cut = self.db().execute(
            "UPDATE messages SET answered = 1, again = 1, prompt = '' WHERE thread = ?1 AND id = ?2 AND steer = 0 AND answered = 0 AND turn_id IS ?3",
            params![thread.as_str(), id, turn_id.map(TurnId::as_str)],
        )?;
        Ok(cut > 0)
    }

    /// The engine has shown the message in the thread's transcript. A
    /// steer's prompt is not read again; a turn's is, until it is over.
    pub fn message_arrived(&self, thread: &ThreadId, id: &str) -> anyhow::Result<()> {
        self.db().execute(MESSAGE_ARRIVED, params![thread.as_str(), id])?;
        Ok(())
    }

    // --- how runs were signed in ---------------------------------------------

    /// Notes how a run of `harness` (for `thread`, or none) is signed in as
    /// it starts: a row only when that changed.
    pub fn note_run_mode(&self, harness: &str, thread: Option<&str>, at: i64, gateway: bool, account: Option<&str>) -> anyhow::Result<()> {
        let thread = thread.unwrap_or_default();
        let db = self.db();
        let last: Option<(bool, Option<String>)> = db
            .query_row(
                "SELECT gateway, account FROM run_modes WHERE harness = ?1 AND thread = ?2 ORDER BY at DESC, rowid DESC LIMIT 1",
                params![harness, thread],
                |row| Ok((row.get::<_, i64>(0)? != 0, row.get(1)?)),
            )
            .optional()?;
        if last.as_ref().is_some_and(|(was, named)| *was == gateway && named.as_deref() == account) {
            return Ok(());
        }
        db.execute(
            "INSERT INTO run_modes (harness, thread, at, gateway, account) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![harness, thread, at, gateway as i64, account],
        )?;
        db.execute("DELETE FROM run_modes WHERE rowid <= (SELECT MAX(rowid) FROM run_modes) - ?1", [RUN_MODES_MOST])?;
        Ok(())
    }

    /// Every change of how `harness`'s runs were signed in, oldest first.
    pub fn run_modes(&self, harness: &str) -> anyhow::Result<Vec<RunMode>> {
        let db = self.db();
        let mut statement = db.prepare("SELECT harness, thread, at, gateway, account FROM run_modes WHERE harness = ?1 ORDER BY at, rowid")?;
        let rows = statement
            .query_map([harness], |row| {
                Ok(RunMode { harness: row.get(0)?, thread: row.get(1)?, at: row.get(2)?, gateway: row.get::<_, i64>(3)? != 0, account: row.get(4)? })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// How `thread`'s run of `harness` was signed in as noted at `at`: the
    /// latest row of it at or before then, by `run_modes_by_thread`. None
    /// where nothing is noted for it by then.
    pub fn run_mode_at(&self, harness: &str, thread: &str, at: i64) -> anyhow::Result<Option<RunMode>> {
        let db = self.db();
        let mode = db
            .query_row(
                "SELECT harness, thread, at, gateway, account FROM run_modes WHERE harness = ?1 AND thread = ?2 AND at <= ?3 ORDER BY at DESC, rowid DESC LIMIT 1",
                params![harness, thread, at],
                |row| Ok(RunMode { harness: row.get(0)?, thread: row.get(1)?, at: row.get(2)?, gateway: row.get::<_, i64>(3)? != 0, account: row.get(4)? }),
            )
            .optional()?;
        Ok(mode)
    }

    /// Notes that `thread`'s harness ran its session `session`.
    pub fn note_run_session(&self, harness: &str, session: &str, thread: &str, at: i64) -> anyhow::Result<()> {
        if session.trim().is_empty() {
            return Ok(());
        }
        self.db().execute(
            "INSERT INTO run_sessions (harness, session, thread, at) VALUES (?1, ?2, ?3, ?4) ON CONFLICT (harness, session) DO UPDATE SET thread = excluded.thread",
            params![harness, session, thread, at],
        )?;
        Ok(())
    }

    /// The thread of each session `harness` ran for one, by session.
    pub fn run_sessions(&self, harness: &str) -> anyhow::Result<std::collections::HashMap<String, String>> {
        let db = self.db();
        let mut statement = db.prepare("SELECT session, thread FROM run_sessions WHERE harness = ?1")?;
        let rows = statement.query_map([harness], |row| Ok((row.get(0)?, row.get(1)?)))?.collect::<Result<_, _>>()?;
        Ok(rows)
    }

    /// The thread whose harness ran the session, if one did.
    pub fn thread_of_session(&self, harness: &str, session: &str) -> anyhow::Result<Option<String>> {
        Ok(self
            .db()
            .query_row("SELECT thread FROM run_sessions WHERE harness = ?1 AND session = ?2", params![harness, session], |row| row.get(0))
            .optional()?)
    }

    /// Messages sent into a running turn that the engine's transcript has
    /// not shown yet. A start reads [`Store::steers_to_put_back`].
    #[cfg(test)]
    pub fn steers_not_arrived(&self, thread: &ThreadId) -> anyhow::Result<Vec<MessageRow>> {
        let db = self.db();
        let mut statement = db.prepare(
            "SELECT id, sender, text, prompt, steer, model, mentions, ephemeral, files, via, in_app, attachments, via_from, sender_name, silent, attached, turn_id FROM messages WHERE thread = ?1 AND steer = 1 AND arrived = 0 ORDER BY rowid",
        )?;
        let rows = statement
            .query_map([thread.as_str()], Self::read_message)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// A durable steer was given the thread's running turn past an action
    /// in progress, and the agent has not said it took it: kept, with the
    /// prompt it was given with, so a restart of the node holds it again
    /// ([`Store::steers_to_put_back`]).
    pub fn note_untaken(&self, thread: &ThreadId, id: &str, prompt: &str) -> anyhow::Result<()> {
        self.db().execute(
            "INSERT INTO untaken_steers (thread, id, prompt) VALUES (?1, ?2, ?3) ON CONFLICT (thread, id) DO UPDATE SET prompt = excluded.prompt",
            params![thread.as_str(), id, prompt],
        )?;
        Ok(())
    }

    /// A steer [`Store::note_untaken`] kept is untaken no longer: the agent
    /// took it, it was given again, or it was dropped.
    pub fn forget_untaken(&self, thread: &ThreadId, id: &str) -> anyhow::Result<()> {
        self.db().execute(FORGET_UNTAKEN, params![thread.as_str(), id])?;
        Ok(())
    }

    /// Every steer of the thread's [`Store::note_untaken`] kept is untaken
    /// no longer: the version of the thread they were given was replaced.
    pub fn forget_all_untaken(&self, thread: &ThreadId) -> anyhow::Result<()> {
        self.db().execute("DELETE FROM untaken_steers WHERE thread = ?1", [thread.as_str()])?;
        Ok(())
    }

    /// A steer that missed its turn goes back to the hub: its frame `frame`
    /// is answered not done, with `why`, and the message is put back no
    /// more ([`Store::steers_to_put_back`]). All of it or none: a node
    /// that stops here either hands it back again at its next start, or has
    /// this answer to give the hub, never a message noted as arrived whose
    /// frame still waits, which would be answered done.
    pub fn hand_back_steer(&self, thread: &ThreadId, id: &str, frame: &str, why: &str) -> anyhow::Result<()> {
        let mut db = self.db();
        let tx = db.transaction()?;
        tx.execute(MESSAGE_ARRIVED, params![thread.as_str(), id])?;
        tx.execute(FORGET_UNTAKEN, params![thread.as_str(), id])?;
        tx.execute(FINISH_FRAME, params![frame, 0_i64, why, crate::node::now_ms(), 0_i64])?;
        tx.commit()?;
        Ok(())
    }

    /// The steers a start of the node puts back, in the order they came:
    /// those sent into a running turn the engine's transcript has not shown
    /// (`arrived` unset), and those given past an action that
    /// the agent never said it took ([`Store::note_untaken`]), each of those
    /// with the prompt it was given with and `true` beside it.
    pub fn steers_to_put_back(&self, thread: &ThreadId) -> anyhow::Result<Vec<(MessageRow, bool)>> {
        let db = self.db();
        let mut statement = db.prepare(
            "SELECT m.id, m.sender, m.text, CASE WHEN u.id IS NULL THEN m.prompt ELSE u.prompt END, m.steer, m.model, m.mentions, m.ephemeral, m.files, m.via, m.in_app, m.attachments, m.via_from, m.sender_name, m.silent, m.attached, m.turn_id, u.id IS NOT NULL \
             FROM messages m LEFT JOIN untaken_steers u ON u.thread = m.thread AND u.id = m.id \
             WHERE m.thread = ?1 AND m.steer = 1 AND (m.arrived = 0 OR u.id IS NOT NULL) ORDER BY m.rowid",
        )?;
        let rows = statement
            .query_map([thread.as_str()], |row| Ok((Self::read_message(row)?, row.get::<_, i64>(17)? != 0)))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }
}

/// A list of tools kept under its hash; one kept already under it is
/// replaced only by a list that reads otherwise (a field it lacked).
const UPSERT_CATALOG: &str = "INSERT INTO tool_catalogs (hash, tools) VALUES (?1, ?2) ON CONFLICT (hash) DO UPDATE SET tools = excluded.tools WHERE tools != excluded.tools";

/// [`Store::finish_with`]. The frame is read again only while it is not
/// done: once it is, its id alone says it was. Kept by its id from when it
/// was done ([`Store::prune_done_inbox`]): an order taken long ago and done
/// only now (the node was away between) is not let go at once.
const FINISH_FRAME: &str = "UPDATE inbox SET done = 1, ok = ?2, error = ?3, rotated = ?5, frame = '', at = MAX(at, ?4) WHERE id = ?1";

/// [`Store::message_arrived`].
const MESSAGE_ARRIVED: &str = "UPDATE messages SET arrived = 1, prompt = CASE WHEN steer = 1 THEN '' ELSE prompt END WHERE thread = ?1 AND id = ?2";

/// [`Store::forget_untaken`].
const FORGET_UNTAKEN: &str = "DELETE FROM untaken_steers WHERE thread = ?1 AND id = ?2";

/// Inbox rows looked at in one write when the done frames are blanked.
const BLANK_BATCH: i64 = 512;

/// The most of the done frames' bytes blanked in one write: a batch of
/// large frames frees their pages within it, the store held all the while.
const BLANK_BYTES: usize = 2 * 1024 * 1024;

/// The wall clock, in epoch milliseconds.
fn wall_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

/// The last row of a batch of inbox rows (each with the size of its frame
/// when done, else 0) whose frames fit `max_bytes`, and their bytes: at
/// least the first row, so a single larger frame still goes on. None when
/// there are no rows.
fn upto_within(sizes: &[(i64, i64)], max_bytes: usize) -> Option<(i64, usize)> {
    let mut bytes = 0usize;
    let mut upto = None;
    for (rowid, size) in sizes {
        let size = (*size).max(0) as usize;
        if upto.is_some() && bytes + size > max_bytes {
            break;
        }
        bytes += size;
        upto = Some(*rowid);
    }
    upto.map(|upto| (upto, bytes))
}

/// [`Store::turns_not_ended_anywhere`]. `+rowid`: the few there are, found by
/// their index and then sorted, rather than every message walked in order.
const TURNS_NOT_ENDED_ANYWHERE: &str = "SELECT thread, id FROM messages WHERE steer = 0 AND answered = 0 ORDER BY +rowid";

/// The messages [`name_turns_as_last_asked`] looks at.
const TURNS_NAMED_AND_OPEN: &str = "SELECT thread, id, turn_id FROM messages WHERE steer = 0 AND (answered = 0 OR arrived = 0) AND turn_id IS NOT NULL";

/// A message names the record's turn it was last asked for in, also where a
/// binary from before `messages.turn_id` was asked for it since (this one put
/// back after a downgrade): that one leaves the name of the turn before, with
/// or without a write to the row. Every binary keeps the orders it takes by
/// their ids, and a turn's says which turn and message it is of
/// ([`pill_proto::wire::StartTurn::turn_id`]): the newest of the message's,
/// but for one refused, is its turn. Only for rows whose name is read again:
/// a turn not ended, or a message its engine may yet show. One that names no
/// turn is left so. A thread's orders are read once for all its messages. How
/// many named another.
fn name_turns_as_last_asked(db: &Connection) -> rusqlite::Result<usize> {
    // By thread, each message with the turn it names and the newest known.
    let mut open: BTreeMap<String, HashMap<String, (String, Option<TurnId>)>> = BTreeMap::new();
    let mut rows = db.prepare(TURNS_NAMED_AND_OPEN)?;
    let mut rows = rows.query([])?;
    while let Some(row) = rows.next()? {
        let named: String = row.get(2)?;
        let newest = TurnId::parse(&named).ok();
        open.entry(row.get(0)?).or_default().insert(row.get(1)?, (named, newest));
    }
    // `;` comes right after `:`: every id that starts so, by the key's index.
    let mut orders = db.prepare("SELECT id FROM inbox WHERE id > 'turn:' || ?1 || ':' AND id < 'turn:' || ?1 || ';' AND (done = 0 OR ok = 1)")?;
    let mut changed = 0;
    for (thread, mut messages) in open {
        let prefix = format!("turn:{thread}:");
        let mut asked = orders.query([&thread])?;
        while let Some(order) = asked.next()? {
            let id: String = order.get(0)?;
            let Some((turn, of)) = id.strip_prefix(&prefix).and_then(|rest| rest.split_once(':')) else { continue };
            if let Some((_, newest)) = messages.get_mut(of) {
                *newest = newest.take().max(TurnId::parse(turn).ok());
            }
        }
        for (message, (named, newest)) in messages {
            if let Some(turn) = newest.filter(|turn| turn.as_str() != named) {
                changed += db.execute("UPDATE messages SET turn_id = ?3 WHERE thread = ?1 AND id = ?2", params![thread, message, turn.as_str()])?;
            }
        }
    }
    Ok(changed)
}

/// Messages looked at in one write when the prompts no one reads are blanked.
const PROMPT_BATCH: i64 = 512;

/// The most of those prompts' bytes blanked in one write (at least one row).
const PROMPT_BYTES: usize = 2 * 1024 * 1024;

/// How long an order done is kept by its id, so the hub sending it again
/// is told what it came to rather than it being done twice.
pub const INBOX_KEEP_MS: i64 = 7 * 24 * 60 * 60 * 1000;

/// Orders looked at in one write when those done long ago are let go.
const PRUNE_INBOX_BATCH: i64 = 512;

/// `PRAGMA auto_vacuum` of a file that gives back its freed pages on ask.
const AUTO_VACUUM_INCREMENTAL: i64 = 2;

/// The most a file from before may hold (its pages in use) to be
/// rewritten whole when it is changed over: about ten seconds of the store
/// held on a slow disk.
const VACUUM_MAX_LIVE_BYTES: u64 = 1024 * 1024 * 1024;

/// How long the change-over waits on another writer of the file before it
/// gives up (in write-ahead mode a walk on the read-only connection never
/// holds it up). One that gives up is tried again after [`VACUUM_RETRY_MS`].
const VACUUM_BUSY: std::time::Duration = std::time::Duration::from_secs(2);

/// How long after a failed change-over it is not tried again.
const VACUUM_RETRY_MS: i64 = 24 * 60 * 60 * 1000;

/// Where the time of a failed change-over is kept, for the next run.
const VACUUM_TRIED_KEY: &str = "incremental_vacuum_tried_at";

/// The `meta` key the background work a stop cut is kept under, for the
/// node's next start ([`Store::keep_interrupted_background`]).
const INTERRUPTED_BACKGROUND_KEY: &str = "interrupted_background_v1";

/// How long what a stop cut is still told at a start: a node down longer
/// than this says nothing of it any more.
pub const INTERRUPTED_MAX_AGE_MS: i64 = 24 * 60 * 60 * 1000;

/// A thread whose harness's background work (commands left running, agents
/// of its own, or a wake turn due) a stop of the node cut: kept for the next
/// start, which says so in the thread's transcript.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct InterruptedBackground {
    pub thread: ThreadId,
    /// What was running, as the harness listed it.
    #[serde(default)]
    pub tasks: Vec<pill_proto::wire::DrainedTask>,
    /// Why the node stopped.
    #[serde(default)]
    pub why: String,
    /// When it was cut, in milliseconds since 1970 (0: not known).
    #[serde(default)]
    pub at: i64,
}

/// Room kept free on the disk beyond two copies of the file's pages in use.
const VACUUM_FREE_MARGIN: u64 = 64 * 1024 * 1024;

/// The most the write-ahead log is left at once folded back (64 MiB).
const WAL_SIZE_LIMIT: i64 = 64 * 1024 * 1024;

/// The bytes free to the node's user on the disk holding `dir`.
#[cfg(unix)]
#[allow(clippy::unnecessary_cast, clippy::useless_conversion)]
pub(crate) fn free_bytes(dir: &Path) -> std::io::Result<u128> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(dir.as_os_str().as_bytes()).map_err(std::io::Error::other)?;
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: a NUL-ended path and a statvfs of our own to fill.
    if unsafe { libc::statvfs(path.as_ptr(), &mut stat) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(u128::from(stat.f_bavail as u64) * u128::from(stat.f_frsize as u64))
}

#[cfg(windows)]
pub(crate) fn free_bytes(dir: &Path) -> std::io::Result<u128> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetDiskFreeSpaceExW(dir: *const u16, available: *mut u64, total: *mut u64, free: *mut u64) -> i32;
    }
    let wide: Vec<u16> = dir.as_os_str().encode_wide().chain([0]).collect();
    let mut available = 0u64;
    // SAFETY: a NUL-ended path that outlives the call and a number of our
    // own to fill; the two left out may be null.
    if unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut available, std::ptr::null_mut(), std::ptr::null_mut()) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(u128::from(available))
}

/// Elsewhere the room is not read: as good as enough.
#[cfg(not(any(unix, windows)))]
pub(crate) fn free_bytes(_dir: &Path) -> std::io::Result<u128> {
    Ok(u128::MAX)
}

/// Freed pages given back in one slice (4 MiB at 4 KiB pages).
const VACUUM_SLICE_PAGES: u64 = 1_024;

/// The most slices in one pass (256 MiB at 4 KiB pages): the rest go at the
/// next.
const VACUUM_MAX_SLICES_PER_PASS: usize = 64;

/// Fewer freed pages than this (1 MiB at 4 KiB pages) are left as they are.
const VACUUM_MIN_FREELIST_PAGES: u64 = 256;

/// The file's pages, those free, and the size of one.
fn page_counts(db: &Connection) -> anyhow::Result<(u64, u64, u64)> {
    let read = |name: &str| -> rusqlite::Result<u64> { Ok(db.pragma_query_value(None, name, |row| row.get::<_, i64>(0))?.max(0) as u64) };
    Ok((read("page_count")?, read("freelist_count")?, read("page_size")?))
}

/// The `meta` key noting the node's file holds nothing freed before deleted
/// content was zeroed: made so, or rewritten once since
/// ([`Store::scrub_for_sleep`]). A binary from before never reads it.
pub const SECURE_DELETE_VACUUMED_KEY: &str = "secure_delete_vacuumed";

/// How long [`Store::scrub_for_sleep`] waits on a walk under way to fold
/// the write-ahead log back.
const SCRUB_BUSY: std::time::Duration = std::time::Duration::from_secs(2);

/// A turn's start signed in by a grant of the hub's, as the inbox keeps it:
/// without the grant, its mode kept (`Account` with none), so no token of
/// it is written to the node's file. None for any other frame, kept as it
/// came.
pub(crate) fn inbox_frame_without_grant(frame: &pill_proto::wire::HubFrame) -> Option<serde_json::Result<String>> {
    use pill_proto::wire::{HubFrame, TurnAuth};
    let HubFrame::StartTurn(order) = frame else { return None };
    if !matches!(order.auth, Some(TurnAuth::Account { grant: Some(_) })) {
        return None;
    }
    let mut scrubbed = order.clone();
    scrubbed.auth = Some(TurnAuth::Account { grant: None });
    Some(serde_json::to_string(&HubFrame::StartTurn(scrubbed)))
}

/// A connection's wait on a busy file, set for a while and put back as it
/// was (rusqlite's own five seconds, for `db`) however that while ends.
struct BusyFor<'a> {
    db: &'a Connection,
    was: std::time::Duration,
}

impl<'a> BusyFor<'a> {
    fn set(db: &'a Connection, wait: std::time::Duration) -> anyhow::Result<Self> {
        let was: i64 = db.pragma_query_value(None, "busy_timeout", |row| row.get(0))?;
        db.busy_timeout(wait)?;
        Ok(Self { db, was: std::time::Duration::from_millis(was.max(0) as u64) })
    }
}

impl Drop for BusyFor<'_> {
    fn drop(&mut self) {
        if let Err(err) = self.db.busy_timeout(self.was) {
            tracing::warn!(error = %err, "the store's wait on a busy file could not be put back");
        }
    }
}

/// The write-ahead log folded back into the file and emptied, unless a
/// walk on the read-only connection is under way: then left for the next
/// time, never waited on.
fn checkpoint_now(db: &Connection) {
    match checkpoint_truncate(db) {
        Ok((0, _, _)) => {}
        Ok((_, log, folded)) => tracing::debug!(log, folded, "the write-ahead log was busy: left for the next time"),
        Err(err) => tracing::debug!(error = %err, "the write-ahead log was not folded back"),
    }
}

/// The `meta` key a thread's API models are kept under, before its id
/// ([`crate::node::Shared::api_models`]): let go with the thread.
pub const API_MODELS_META: &str = "api_models:";

/// The `meta` key the folders still to be swept of removed threads'
/// checkpoints are kept under ([`Store::defer_sweeps`]).
const DEFERRED_SWEEPS_KEY: &str = "deferred_checkpoint_sweeps";

/// The most folders [`Store::defer_sweeps`] keeps: past it the oldest go.
pub const DEFERRED_SWEEPS_MOST: usize = 128;

/// The `meta` key the removed threads whose worktrees are still to go are kept
/// under ([`Store::defer_worktree_removal`]).
const DEFERRED_WORKTREE_REMOVALS_KEY: &str = "deferred_worktree_removals";

/// The most threads [`Store::defer_worktree_removal`] keeps: past it the oldest
/// go.
pub const DEFERRED_WORKTREE_REMOVALS_MOST: usize = 128;

/// Where the store keeps, by thread, what its next turn is owed of ended
/// background work ([`Store::note_ended_work`]).
const ENDED_WORK_META: &str = "ended_work:";

/// Where the store keeps, by thread, the turn last told of ended background
/// work ([`ToldEndedWork`], in JSON).
const ENDED_WORK_TOLD_META: &str = "ended_work_told:";

/// What the turn of `message` was told of ended background work.
#[derive(serde::Serialize, serde::Deserialize)]
struct ToldEndedWork {
    message: String,
    text: String,
    /// Its turn showed output: `text` is no longer owed.
    shown: bool,
}

/// What `thread`'s next turn is owed of ended background work.
fn owed_ended_work(db: &Connection, thread: &ThreadId) -> anyhow::Result<Option<String>> {
    Ok(db.query_row("SELECT value FROM meta WHERE key = ?1", [format!("{ENDED_WORK_META}{}", thread.as_str())], |row| row.get(0)).optional()?)
}

/// Owes `thread`'s next turn `owed` in place of what it was: nothing, if
/// empty.
fn set_owed_ended_work(db: &Connection, thread: &ThreadId, owed: &str) -> anyhow::Result<()> {
    put_or_drop_meta(db, &format!("{ENDED_WORK_META}{}", thread.as_str()), Some(owed).filter(|owed| !owed.is_empty()))
}

/// The turn of `thread` last told of ended work, if one still counts.
fn told_ended_work(db: &Connection, thread: &ThreadId) -> anyhow::Result<Option<ToldEndedWork>> {
    let told: Option<String> = db.query_row("SELECT value FROM meta WHERE key = ?1", [format!("{ENDED_WORK_TOLD_META}{}", thread.as_str())], |row| row.get(0)).optional()?;
    Ok(told.and_then(|told| serde_json::from_str(&told).ok()))
}

fn set_told_ended_work(db: &Connection, thread: &ThreadId, told: Option<&ToldEndedWork>) -> anyhow::Result<()> {
    let told = told.map(serde_json::to_string).transpose()?;
    put_or_drop_meta(db, &format!("{ENDED_WORK_TOLD_META}{}", thread.as_str()), told.as_deref())
}

/// Takes `thread`'s entries out of what the last stop kept of the background
/// work it cut ([`Store::keep_interrupted_background`]), the other threads'
/// kept as they are. One that can't be read goes whole, as
/// [`Store::interrupted_background`] lets it go: whose words it holds is
/// not known.
fn forget_interrupted_background(db: &Connection, thread: &ThreadId) -> anyhow::Result<()> {
    let kept: Option<String> = db.query_row("SELECT value FROM meta WHERE key = ?1", [INTERRUPTED_BACKGROUND_KEY], |row| row.get(0)).optional()?;
    let Some(kept) = kept else { return Ok(()) };
    let mut cut: Vec<InterruptedBackground> = serde_json::from_str(&kept).unwrap_or_default();
    let held = cut.len();
    cut.retain(|interrupted| interrupted.thread != *thread);
    if held > 0 && cut.len() == held {
        return Ok(());
    }
    let left = if cut.is_empty() { None } else { Some(serde_json::to_string(&cut)?) };
    put_or_drop_meta(db, INTERRUPTED_BACKGROUND_KEY, left.as_deref())
}

/// Keeps `value` under `key`, or nothing there.
fn put_or_drop_meta(db: &Connection, key: &str, value: Option<&str>) -> anyhow::Result<()> {
    match value {
        Some(value) => db.execute("INSERT INTO meta (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = ?2", [key, value])?,
        None => db.execute("DELETE FROM meta WHERE key = ?1", [key])?,
    };
    Ok(())
}

/// `PRAGMA wal_checkpoint(TRUNCATE)` with no wait on a busy file: whether
/// it was busy, the log's frames, and those folded back.
fn checkpoint_truncate(db: &Connection) -> anyhow::Result<(i64, i64, i64)> {
    let _busy = BusyFor::set(db, std::time::Duration::ZERO)?;
    Ok(db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?)
}

/// Threads' rows read at once when the lists they name are gathered: each
/// row can hold a list of some hundreds of KB, read past to reach its hash.
const NAMED_BATCH: i64 = 32;

/// The most of threads' lists the contract step reads past and rewrites in
/// one write ([`Store::contract_tools`]): at least one row, however large.
const CONTRACT_BYTES: usize = 2 * 1024 * 1024;

/// The least the tidying leaves the store free between two batches, so a
/// live turn waiting on it is let in first; a batch that held it longer is
/// followed by as long a pause.
const TIDY_PAUSE: std::time::Duration = std::time::Duration::from_millis(2);

/// The list a tools order replaces is what the thread's last turn was
/// served, whether or not its harness has listed since this node began to
/// note what it lists (a thread idle since before then, a node restarted
/// in between): its names are noted as listed, so a session that resumes
/// keeps any the order dropped as retired stubs ([`crate::tools`]) and never
/// reads its tool server as disconnected. A run that starts its session
/// afresh lets them go ([`crate::engine::RunHook::fresh_session`]): the hub
/// sends a turn's tools before the turn, so that is after this.
///
/// Read and noted in the transaction that replaces the list, so neither a
/// crash nor a `tools/list` between the two can see the new list without
/// the old names noted. The node's own tool,
/// [`crate::tools::WAIT_ON_BACKGROUND`], is never among them: the hub's
/// tool of that name is never listed.
fn note_replaced(tx: &rusqlite::Transaction<'_>, thread: &ThreadId) -> anyhow::Result<()> {
    // The list the thread is served ([`Store::tools`]): its row's own, or,
    // once rows are written without theirs, the one its row names.
    let text: Option<Option<String>> = tx
        .query_row(
            "SELECT CASE WHEN octet_length(t.tools) > 0 THEN t.tools ELSE c.tools END
             FROM threads t LEFT JOIN tool_catalogs c ON c.hash = t.tools_hash WHERE t.thread = ?1",
            [thread.as_str()],
            |row| row.get(0),
        )
        .optional()?;
    let Some(Some(text)) = text else {
        return Ok(());
    };
    let replaced: Vec<ToolSpec> = match serde_json::from_str(&text) {
        Ok(replaced) => replaced,
        Err(err) => {
            tracing::warn!(%thread, error = %err, "the list a tools order replaces could not be read: its names are not kept as listed");
            return Ok(());
        }
    };
    let mut insert = tx.prepare_cached("INSERT OR IGNORE INTO tools_listed (thread, name) VALUES (?1, ?2)")?;
    for tool in replaced.iter().filter(|tool| tool.name != crate::tools::WAIT_ON_BACKGROUND) {
        insert.execute(params![thread.as_str(), tool.name])?;
    }
    Ok(())
}

#[cfg(test)]
mod folder_and_spool_tests {
    use super::*;
    use std::sync::Arc;
    use std::time::Duration;

    fn store() -> (Arc<Store>, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("pill-node-store-folders-{}", uuid::Uuid::new_v4()));
        (Arc::new(Store::open(&dir.join("node.sqlite3")).unwrap()), dir)
    }

    fn row(thread: &ThreadId, chat: &str, folder: &str) -> ThreadRow {
        ThreadRow {
            thread: thread.clone(),
            chat: chat.into(),
            title: "t".into(),
            harness: "mock".into(),
            model: None,
            folder: folder.into(),
            parent: None,
            token: Some("tok".into()),
            merge: "{}".into(),
            quiet_after_ms: None,
            created_at: 1,
            ask_before: AskBefore::default(),
            effort: None,
            run_auth: None,
        }
    }

    fn thread() -> ThreadId {
        pill_proto::IdGen::new().id(1_700_000_000_000)
    }

    /// Holds `db` on a thread of its own until told to let go: returns once
    /// it is held.
    fn hold(store: &Arc<Store>) -> (std::sync::mpsc::Sender<()>, std::thread::JoinHandle<()>) {
        let (held_tx, held_rx) = std::sync::mpsc::channel();
        let (go_tx, go_rx) = std::sync::mpsc::channel::<()>();
        let store = store.clone();
        let holder = std::thread::spawn(move || {
            let _db = store.hold_db_for_test();
            held_tx.send(()).unwrap();
            let _ = go_rx.recv();
        });
        held_rx.recv().unwrap();
        (go_tx, holder)
    }

    /// Runs `f` on a thread of its own and gives what it returns, or
    /// panics if it does not return in `within` (it waits on `db`).
    fn within<T: Send + 'static>(within: Duration, what: &str, f: impl FnOnce() -> T + Send + 'static) -> T {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(f());
        });
        rx.recv_timeout(within).unwrap_or_else(|_| panic!("{what} waited on the store"))
    }

    #[test]
    fn a_threads_folder_is_read_from_memory_while_the_file_is_busy() {
        let (store, dir) = store();
        let a = thread();
        store.add_thread(&row(&a, "chat-a", "/w/a")).unwrap();
        let (go, holder) = hold(&store);
        let s = store.clone();
        let (cached, folder) = within(Duration::from_secs(2), "a noted folder", move || (s.thread_folder_cached(&a), s.thread_folder(&a).unwrap()));
        assert_eq!(cached.as_deref(), Some("/w/a"));
        assert_eq!(folder.as_deref(), Some("/w/a"));
        go.send(()).unwrap();
        holder.join().unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_thread_added_again_keeps_the_folder_it_has() {
        let (store, dir) = store();
        let a = thread();
        store.add_thread(&row(&a, "chat-a", "/w/first")).unwrap();
        store.add_thread(&row(&a, "chat-a", "/w/second")).unwrap();
        assert_eq!(store.thread_folder_cached(&a).as_deref(), Some("/w/first"));
        assert_eq!(store.thread(&a).unwrap().unwrap().folder, "/w/first");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_rows_read_notes_its_folder_and_a_forgotten_thread_is_let_go() {
        let (store, dir) = store();
        let (a, b) = (thread(), thread());
        store.add_thread(&row(&a, "chat-a", "/w/a")).unwrap();
        store.add_thread(&row(&b, "chat-b", "/w/b")).unwrap();
        drop(store);
        // A new run of the node: nothing noted until a row is read.
        let again = Store::open(&dir.join("node.sqlite3")).unwrap();
        assert_eq!(again.thread_folder_cached(&a), None);
        assert_eq!(again.thread(&a).unwrap().unwrap().folder, "/w/a");
        assert_eq!(again.thread_folder_cached(&a).as_deref(), Some("/w/a"));
        assert_eq!(again.thread_folder_cached(&b), None);
        assert_eq!(again.thread_of_chat("chat-b").unwrap().unwrap().thread, b);
        assert_eq!(again.thread_folder_cached(&b).as_deref(), Some("/w/b"));
        again.forget_thread(&a).unwrap();
        assert_eq!(again.thread_folder_cached(&a), None);
        assert_eq!(again.thread_folder(&a).unwrap(), None);
        assert_eq!(again.thread_folder(&b).unwrap().as_deref(), Some("/w/b"));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Not noted: its folder alone is read, even past a list of tools of a
    /// few MB, and noted for the next look.
    #[test]
    fn a_folder_not_noted_is_read_from_its_row_and_noted() {
        let (store, dir) = store();
        let a = thread();
        store.add_thread(&row(&a, "chat-a", "/w/big")).unwrap();
        let tools = format!("[{}]", vec![r#"{"name":"x","description":"padding"}"#; 40_000].join(","));
        store.hold_db_for_test().execute("UPDATE threads SET tools = ?2 WHERE thread = ?1", params![a.as_str(), tools]).unwrap();
        drop(store);
        let again = Store::open(&dir.join("node.sqlite3")).unwrap();
        assert_eq!(again.thread_folder_cached(&a), None);
        assert_eq!(again.thread_folder(&a).unwrap().as_deref(), Some("/w/big"));
        assert_eq!(again.thread_folder_cached(&a).as_deref(), Some("/w/big"));
        assert_eq!(again.thread_folder(&thread()).unwrap(), None, "a thread not here");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_spools_tries_give_none_while_the_file_is_busy_and_rows_after() {
        let (store, dir) = store();
        let a = thread();
        store.add_thread(&row(&a, "chat-a", "/w/a")).unwrap();
        store.append(&a, &[(1, 10, "one".into()), (2, 11, "two".into())], &[], &[], &[], "{}").unwrap();
        let (go, holder) = hold(&store);
        let s = store.clone();
        let (rows, count) = within(Duration::from_secs(2), "a try", move || (s.try_kept_after(0, 10).unwrap(), s.try_kept().unwrap()));
        assert_eq!(rows, None);
        assert_eq!(count, None);
        go.send(()).unwrap();
        holder.join().unwrap();
        let rows = store.try_kept_after(0, 10).unwrap().expect("the file is free");
        assert_eq!(rows.iter().map(|(_, at, frame)| (*at, frame.as_str())).collect::<Vec<_>>(), [(10, "one"), (11, "two")]);
        assert_eq!(store.try_kept().unwrap(), Some(2));
        assert_eq!(store.try_kept_after(rows[0].0, 10).unwrap().unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_spools_count_moves_only_when_pieces_are_kept() {
        let (store, dir) = store();
        let a = thread();
        store.add_thread(&row(&a, "chat-a", "/w/a")).unwrap();
        assert_eq!(store.spool_rev(), 1, "a writer starting from 0 reads once");
        store.append(&a, &[], &["seen-1".into()], &[], &[], "{}").unwrap();
        assert_eq!(store.spool_rev(), 1, "no piece, no change");
        store.append(&a, &[(1, 10, "one".into())], &[], &[], &[], "{}").unwrap();
        assert_eq!(store.spool_rev(), 2);
        store.ack(&a, 1).unwrap();
        assert_eq!(store.spool_rev(), 2, "a piece let go is nothing new to send");
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pill_proto::IdGen;

    fn store() -> (Store, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("pill-node-store-{}", uuid::Uuid::new_v4()));
        (Store::open(&dir.join("node.sqlite3")).unwrap(), dir)
    }

    /// The room on a folder's disk is read, and one that is not there is an
    /// error, never as good as enough.
    #[cfg(any(unix, windows))]
    #[test]
    fn free_bytes_reads_the_disk_a_folder_is_on() {
        let dir = std::env::temp_dir();
        assert!((1..u128::from(u64::MAX)).contains(&free_bytes(&dir).unwrap()));
        assert!(free_bytes(&dir.join(format!("pill-node-gone-{}", uuid::Uuid::new_v4()))).is_err());
    }

    /// The background work a stop cut is kept across the restart and read
    /// at each start until the next stop keeps its own (none: nothing), or
    /// it is all older than a day, or unreadable.
    #[test]
    fn interrupted_background_work_is_kept_across_a_restart_until_the_next_stop() {
        let (store, dir) = store();
        let mut ids = IdGen::new();
        let thread: ThreadId = ids.id(1);
        let now = 1_800_000_000_000;
        let cut = vec![InterruptedBackground {
            thread: thread.clone(),
            tasks: vec![pill_proto::wire::DrainedTask { id: "agent-1".into(), label: "Scout the repo".into() }],
            why: "updating to 0.1.1".into(),
            at: now,
        }];
        store.keep_interrupted_background(&cut).unwrap();
        drop(store);
        let store = Store::open(&dir.join("node.sqlite3")).unwrap();
        assert_eq!(store.interrupted_background(now + 1_000).unwrap(), cut);
        assert_eq!(store.interrupted_background(now + 2_000).unwrap(), cut, "read again, never taken");
        // The next stop keeps its own in its place, or nothing.
        let other = vec![InterruptedBackground { thread: ids.id(2), tasks: Vec::new(), why: "stopped".into(), at: now + 5_000 }];
        store.keep_interrupted_background(&other).unwrap();
        assert_eq!(store.interrupted_background(now + 6_000).unwrap(), other);
        store.keep_interrupted_background(&[]).unwrap();
        assert!(store.interrupted_background(now).unwrap().is_empty(), "a stop that cut nothing keeps nothing");
        // Older than a day: not told, and let go once none is fresh.
        let stale = InterruptedBackground { at: now - INTERRUPTED_MAX_AGE_MS - 1, ..cut[0].clone() };
        store.keep_interrupted_background(&[stale.clone(), cut[0].clone()]).unwrap();
        assert_eq!(store.interrupted_background(now).unwrap(), cut, "only the fresh one");
        store.keep_interrupted_background(std::slice::from_ref(&stale)).unwrap();
        assert!(store.interrupted_background(now).unwrap().is_empty());
        assert_eq!(store.meta(INTERRUPTED_BACKGROUND_KEY).unwrap(), None, "all stale: let go");
        // One with no time (from before it was kept) is told.
        let untimed = InterruptedBackground { at: 0, ..cut[0].clone() };
        store.keep_interrupted_background(std::slice::from_ref(&untimed)).unwrap();
        assert_eq!(store.interrupted_background(now).unwrap(), [untimed]);
        store.set_meta(INTERRUPTED_BACKGROUND_KEY, "not json").unwrap();
        assert!(store.interrupted_background(now).unwrap().is_empty());
        assert_eq!(store.meta(INTERRUPTED_BACKGROUND_KEY).unwrap(), None, "an unreadable one is let go");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A thread's words let go, or the thread itself, take its own entry of
    /// what the last stop cut, which the next start would tell again, and no
    /// other thread's. One that can't be read goes whole.
    #[test]
    fn a_thread_let_go_of_takes_its_interrupted_background_work_alone() {
        let (store, dir) = store();
        let mut ids = IdGen::new();
        let (thread, other): (ThreadId, ThreadId) = (ids.id(1), ids.id(2));
        let now = 1_800_000_000_000;
        let cut = |thread: &ThreadId| InterruptedBackground {
            thread: thread.clone(),
            tasks: vec![pill_proto::wire::DrainedTask { id: "b1".into(), label: "./deploy.sh dev".into() }],
            why: "updating to 0.1.1".into(),
            at: now,
        };
        for whole in [false, true] {
            let forget = |thread: &ThreadId| if whole { store.forget_thread(thread).unwrap() } else { store.forget_retained(thread).map(drop).unwrap() };
            store.keep_interrupted_background(&[cut(&thread), cut(&other)]).unwrap();
            forget(&thread);
            assert_eq!(store.interrupted_background(now).unwrap(), [cut(&other)], "the other thread's stays");
            forget(&thread);
            assert_eq!(store.interrupted_background(now).unwrap(), [cut(&other)], "again: nothing");
            forget(&other);
            assert_eq!(store.meta(INTERRUPTED_BACKGROUND_KEY).unwrap(), None, "the last one's takes the row");
            store.set_meta(INTERRUPTED_BACKGROUND_KEY, "not json: ./deploy.sh dev").unwrap();
            forget(&thread);
            assert_eq!(store.meta(INTERRUPTED_BACKGROUND_KEY).unwrap(), None, "an unreadable one goes");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Follow-up 14B N2: a steer's note is written in one statement only
    /// when nothing newer is kept: inserted when none is, written over an
    /// older or owed one, and never over one kept at a higher count or at
    /// the same with nothing owed — owed or not, a newer one stands.
    #[test]
    fn a_steers_note_is_written_only_over_an_older_or_owed_one() {
        let (store, dir) = store();
        let mut ids = IdGen::new();
        let thread: ThreadId = ids.id(1);
        let note = |c, m: &str, r, owed| LazyNote { compactions: c, message: m.into(), resets: r, absorb_reset: false, owed };
        assert!(store.note_lazy_note_if_newer(&thread, 1, 0, false, "m1").unwrap(), "none kept: inserted");
        assert_eq!(store.lazy_note(&thread).unwrap(), Some(note(1, "m1", 0, false)));
        assert!(!store.note_lazy_note_if_newer(&thread, 1, 0, false, "m2").unwrap(), "the same counts, nothing owed: it stands");
        assert_eq!(store.lazy_note(&thread).unwrap(), Some(note(1, "m1", 0, false)));
        assert!(store.note_lazy_note_if_newer(&thread, 2, 0, true, "m3").unwrap(), "a higher compaction count: written");
        assert_eq!(store.lazy_note(&thread).unwrap(), Some(LazyNote { absorb_reset: true, ..note(2, "m3", 0, false) }));
        assert!(store.note_lazy_note_if_newer(&thread, 2, 1, false, "m4").unwrap(), "a higher reset count: written");
        assert!(!store.note_lazy_note_if_newer(&thread, 1, 5, false, "m5").unwrap(), "an older compaction count never writes");
        assert!(!store.note_lazy_note_if_newer(&thread, 9, 0, false, "m6").unwrap(), "an older reset count never writes");
        assert_eq!(store.lazy_note(&thread).unwrap(), Some(note(2, "m4", 1, false)));
        // Owed at the same counts: the steer's word spends it.
        store.mark_lazy_note_owed(&thread, 2, 1, false, "m4").unwrap();
        assert!(store.note_lazy_note_if_newer(&thread, 2, 1, false, "m7").unwrap(), "owed at the same counts: written, nothing owed");
        assert_eq!(store.lazy_note(&thread).unwrap(), Some(note(2, "m7", 1, false)));
        // Owed but newer: still stands.
        store.note_lazy_note(&thread, 4, 1, false, "m8").unwrap();
        store.mark_lazy_note_owed(&thread, 4, 1, false, "m8").unwrap();
        assert!(!store.note_lazy_note_if_newer(&thread, 3, 1, false, "m9").unwrap(), "owed, but newer: it stands");
        assert_eq!(store.lazy_note(&thread).unwrap(), Some(note(4, "m8", 1, true)));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Follow-up 14B M5: a refused or dropped turn marks owed only the note
    /// kept for its own message, never a newer turn's written since, and
    /// nothing when none is kept.
    #[test]
    fn only_the_note_kept_for_the_refused_message_is_marked_owed() {
        let (store, dir) = store();
        let mut ids = IdGen::new();
        let thread: ThreadId = ids.id(1);
        assert!(!store.mark_lazy_note_owed_for_message(&thread, "m1").unwrap(), "nothing kept: nothing marked");
        assert_eq!(store.lazy_note(&thread).unwrap(), None, "and nothing inserted");
        store.note_lazy_note(&thread, 1, 0, false, "m1").unwrap();
        assert!(!store.mark_lazy_note_owed_for_message(&thread, "m0").unwrap(), "another message's note stays");
        assert!(!store.lazy_note(&thread).unwrap().unwrap().owed);
        assert!(store.mark_lazy_note_owed_for_message(&thread, "m1").unwrap());
        assert!(store.lazy_note(&thread).unwrap().unwrap().owed);
        assert!(!store.mark_lazy_note_owed_for_message(&thread, "m1").unwrap(), "owed already: nothing to mark");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A file from Wave 8A, its `lazy_notes` with three columns, gains the
    /// new ones at their defaults, what it kept read as it was; opened again
    /// nothing changes. A binary from before still writes and reads it.
    #[test]
    fn lazy_notes_from_before_gain_their_columns_and_stay_readable_to_it() {
        let dir = std::env::temp_dir().join(format!("pill-node-store-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("node.sqlite3");
        let mut ids = IdGen::new();
        let old: ThreadId = ids.id(1);
        {
            let db = Connection::open(&path).unwrap();
            db.execute_batch("CREATE TABLE lazy_notes (thread TEXT PRIMARY KEY, compactions INTEGER NOT NULL, message TEXT NOT NULL);").unwrap();
            db.execute("INSERT INTO lazy_notes (thread, compactions, message) VALUES (?1, 3, 'm1')", [old.as_str()]).unwrap();
        }
        let store = Store::open(&path).unwrap();
        assert_eq!(store.lazy_note(&old).unwrap(), Some(LazyNote { compactions: 3, message: "m1".into(), resets: 0, absorb_reset: false, owed: false }));
        drop(store);
        let store = Store::open(&path).unwrap();
        assert_eq!(store.lazy_note(&old).unwrap().map(|last| last.compactions), Some(3), "opened again: as it was");
        let thread: ThreadId = ids.id(7);
        store.mark_lazy_note_owed(&thread, 1, 2, true, "m2").unwrap();
        // As a binary from before writes and reads it: its three columns.
        {
            let db = store.db();
            db.execute(
                "INSERT INTO lazy_notes (thread, compactions, message) VALUES (?1, ?2, ?3) \
                 ON CONFLICT (thread) DO UPDATE SET compactions = excluded.compactions, message = excluded.message",
                params![thread.as_str(), 4_i64, "m3"],
            )
            .unwrap();
            let read: (i64, String) = db.query_row("SELECT compactions, message FROM lazy_notes WHERE thread = ?1", [thread.as_str()], |row| Ok((row.get(0)?, row.get(1)?))).unwrap();
            assert_eq!(read, (4, "m3".into()));
        }
        // What it left of the new columns stands, at worst one note more.
        assert_eq!(store.lazy_note(&thread).unwrap(), Some(LazyNote { compactions: 4, message: "m3".into(), resets: 2, absorb_reset: true, owed: true }));
        let other: ThreadId = ids.id(8);
        store.db().execute("INSERT INTO lazy_notes (thread, compactions, message) VALUES (?1, 0, 'n1')", [other.as_str()]).unwrap();
        assert_eq!(store.lazy_note(&other).unwrap(), Some(LazyNote { compactions: 0, message: "n1".into(), resets: 0, absorb_reset: false, owed: false }), "its row at the defaults");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// What the note goes by is read from the merge state in one look:
    /// nought for a thread not held, a state from before its counts, or
    /// one that cannot be read.
    #[test]
    fn a_lazy_note_state_is_read_from_the_merge_state() {
        let (store, dir) = store();
        let mut ids = IdGen::new();
        let a = row(&mut ids);
        assert_eq!(store.lazy_note_state(&a.thread).unwrap(), LazyNoteState::default(), "not held");
        store.add_thread(&a).unwrap();
        assert_eq!(store.lazy_note_state(&a.thread).unwrap(), LazyNoteState::default());
        store.append(&a.thread, &[], &[], &[], &[], r#"{"compactions":2,"session_resets":5,"context_used":1234}"#).unwrap();
        assert_eq!(store.lazy_note_state(&a.thread).unwrap(), LazyNoteState { compactions: 2, resets: 5, has_context: true });
        store.append(&a.thread, &[], &[], &[], &[], r#"{"compactions":2,"context_used":null}"#).unwrap();
        assert_eq!(store.lazy_note_state(&a.thread).unwrap(), LazyNoteState { compactions: 2, resets: 0, has_context: false });
        store.append(&a.thread, &[], &[], &[], &[], "not json").unwrap();
        assert_eq!(store.lazy_note_state(&a.thread).unwrap(), LazyNoteState::default());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A turn never given owes the note: kept at its own counts on a thread
    /// never noted; on one noted, what was given stays and only `owed`
    /// (and an absorb it sets, or one still owed) changes. Noting a turn
    /// given lets the debt go.
    #[test]
    fn a_lazy_note_is_marked_owed_and_paid_by_the_next_given() {
        let (store, dir) = store();
        let mut ids = IdGen::new();
        let thread: ThreadId = ids.id(1);
        store.mark_lazy_note_owed(&thread, 1, 2, false, "m1").unwrap();
        assert_eq!(store.lazy_note(&thread).unwrap(), Some(LazyNote { compactions: 1, message: "m1".into(), resets: 2, absorb_reset: false, owed: true }));
        store.note_lazy_note(&thread, 1, 2, true, "m2").unwrap();
        assert_eq!(store.lazy_note(&thread).unwrap(), Some(LazyNote { compactions: 1, message: "m2".into(), resets: 2, absorb_reset: true, owed: false }));
        // A plain turn never given: the spent absorb is let go.
        store.mark_lazy_note_owed(&thread, 5, 6, false, "m3").unwrap();
        assert_eq!(store.lazy_note(&thread).unwrap(), Some(LazyNote { compactions: 1, message: "m2".into(), resets: 2, absorb_reset: false, owed: true }));
        // A harness move never given sets it, and a plain retry never
        // given keeps it while owed.
        store.mark_lazy_note_owed(&thread, 5, 6, true, "m4").unwrap();
        store.mark_lazy_note_owed(&thread, 5, 6, false, "m4").unwrap();
        assert_eq!(store.lazy_note(&thread).unwrap(), Some(LazyNote { compactions: 1, message: "m2".into(), resets: 2, absorb_reset: true, owed: true }));
        store.note_lazy_note(&thread, 5, 6, true, "m4").unwrap();
        assert_eq!(store.lazy_note(&thread).unwrap().map(|last| last.owed), Some(false));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Spending an absorb keeps the note at the count now and clears it,
    /// only on a given note that still absorbs: one owed, one that absorbs
    /// nothing, and a thread with none are left as they are.
    #[test]
    fn a_lazy_note_absorb_is_disarmed_only_when_given_and_armed() {
        let (store, dir) = store();
        let mut ids = IdGen::new();
        let (armed, owed, plain, none): (ThreadId, ThreadId, ThreadId, ThreadId) = (ids.id(1), ids.id(2), ids.id(3), ids.id(4));
        store.note_lazy_note(&armed, 1, 2, true, "m1").unwrap();
        store.disarm_lazy_note_absorb(&armed, 3).unwrap();
        assert_eq!(store.lazy_note(&armed).unwrap(), Some(LazyNote { compactions: 1, message: "m1".into(), resets: 3, absorb_reset: false, owed: false }));
        store.disarm_lazy_note_absorb(&armed, 9).unwrap();
        assert_eq!(store.lazy_note(&armed).unwrap().map(|last| last.resets), Some(3), "spent once");
        store.mark_lazy_note_owed(&owed, 1, 2, true, "m1").unwrap();
        store.disarm_lazy_note_absorb(&owed, 3).unwrap();
        assert_eq!(store.lazy_note(&owed).unwrap(), Some(LazyNote { compactions: 1, message: "m1".into(), resets: 2, absorb_reset: true, owed: true }), "owed: untouched");
        store.note_lazy_note(&plain, 0, 0, false, "m1").unwrap();
        store.disarm_lazy_note_absorb(&plain, 5).unwrap();
        assert_eq!(store.lazy_note(&plain).unwrap().map(|last| last.resets), Some(0), "absorbs nothing: untouched");
        store.disarm_lazy_note_absorb(&none, 5).unwrap();
        assert_eq!(store.lazy_note(&none).unwrap(), None);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A run refused after its turn was taken as begun owes the note only
    /// when the note was noted with that message.
    #[test]
    fn a_run_refused_late_owes_the_note_told_with_it() {
        let (store, dir) = store();
        let mut ids = IdGen::new();
        let a = row(&mut ids);
        store.add_thread(&a).unwrap();
        store.note_lazy_note(&a.thread, 0, 0, false, "m1").unwrap();
        store.run_refused(&a.thread, "m0").unwrap();
        assert_eq!(store.lazy_note(&a.thread).unwrap().map(|last| last.owed), Some(false), "another message");
        store.run_refused(&a.thread, "m1").unwrap();
        assert_eq!(store.lazy_note(&a.thread).unwrap().map(|last| last.owed), Some(true));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// What a turn was told of ended work is owed until that turn shows
    /// output, and again if its run is refused after all: ahead of what ended
    /// since, which is never forgotten untold.
    #[test]
    fn ended_work_is_owed_until_the_turn_told_it_shows_output() {
        let (store, dir) = store();
        let mut ids = IdGen::new();
        let a = row(&mut ids);
        store.add_thread(&a).unwrap();
        let thread = &a.thread;
        let owed = || store.ended_work(thread).unwrap();
        let shown = |message: &str| store.ended_work_shown(thread, &[message.to_owned()]).unwrap();
        let tell = |message: &str, again: bool| store.tell_ended_work(thread, message, owed().as_deref(), again).unwrap();

        // Told, and refused before it showed anything: owed as it was, and
        // its output, were any seen late, forgets nothing.
        store.note_ended_work(thread, "one").unwrap();
        tell("m1", false);
        assert_eq!(owed().as_deref(), Some("one"), "told is not taken");
        store.run_refused(thread, "m1").unwrap();
        shown("m1");
        assert_eq!(owed().as_deref(), Some("one"));

        // Another turn's output, or another's refusal, is not this one's.
        tell("m2", false);
        shown("m1");
        store.run_refused(thread, "m1").unwrap();
        assert_eq!(owed().as_deref(), Some("one"));
        // More ends as it begins: that alone is owed once it shows output,
        // though its frame came again in between.
        store.note_ended_work(thread, "two").unwrap();
        tell("m2", true);
        shown("m2");
        assert_eq!(owed().as_deref(), Some("two"));
        shown("m2");
        assert_eq!(owed().as_deref(), Some("two"), "once");
        // Refused after all: both, in the order they ended, and only once.
        store.run_refused(thread, "m2").unwrap();
        store.run_refused(thread, "m2").unwrap();
        assert_eq!(owed().as_deref(), Some("one\n\ntwo"));

        // A turn told nothing of it (a compaction) takes up an earlier
        // message whose harness never started: its output forgets nothing.
        tell("m3", false);
        store.tell_ended_work(thread, "compacts", None, false).unwrap();
        store.ended_work_shown(thread, &["m3".into(), "compacts".into()]).unwrap();
        assert_eq!(owed().as_deref(), Some("one\n\ntwo"));
        tell("m4", false);
        shown("m4");
        assert_eq!(owed(), None);

        // Nothing of it is left with the thread's words let go, nor with the
        // thread.
        for whole in [false, true] {
            store.note_ended_work(thread, "three").unwrap();
            tell("m5", false);
            if whole {
                store.forget_thread(thread).unwrap();
            } else {
                store.forget_retained(thread).unwrap();
            }
            let left: i64 = store.hold_db_for_test().query_row("SELECT COUNT(*) FROM meta WHERE key LIKE 'ended_work%'", [], |row| row.get(0)).unwrap();
            assert_eq!(left, 0);
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Each harness a thread ran in keeps a slot of its own (its chat, its
    /// session, how far it saw), written over in place, never set back to
    /// an older handoff generation (fenced), and forgotten with the thread.
    #[test]
    fn a_threads_harness_slots_are_kept_apart_fenced_and_forgotten_with_it() {
        let (store, dir) = store();
        let mut ids = IdGen::new();
        let (thread, other): (ThreadId, ThreadId) = (ids.id(1), ids.id(2));
        assert!(store.harness_sessions(&thread).unwrap().is_empty());
        assert_eq!(store.harness_generation(&thread).unwrap(), 0);
        let claude = HarnessSlot {
            slot_id: pill_proto::wire::foreground_slot("claude-code"),
            harness: "claude-code".into(),
            chat_id: "chat-1".into(),
            session_id: Some("claude-session".into()),
            cwd: Some("/repo".into()),
            last_seen_seq: 40,
            used_tokens: 120_000,
            generation: 7,
            state: HarnessSlotState::Idle,
            updated_at: 10,
            checkpoint: SlotCheckpoint { thread_version: 2, covered_through_seq: 40, execution_fingerprint: Some("v1|claude-code".into()), workspace_incarnation: Some("inc".into()), clean_turn_boundary: true, left_at: 10 },
        };
        assert!(store.set_harness_session(&thread, &claude).unwrap());
        let pi = HarnessSlot { slot_id: pill_proto::wire::foreground_slot("pi"), harness: "pi".into(), session_id: None, state: HarnessSlotState::Foreground, updated_at: 11, ..claude.clone() };
        assert!(store.set_harness_session(&thread, &pi).unwrap());
        assert_eq!(store.harness_sessions(&thread).unwrap(), vec![pi.clone(), claude.clone()], "newest first, each its own");
        assert_eq!(store.harness_session(&thread, "fg:claude-code").unwrap(), Some(claude.clone()));
        assert_eq!(store.harness_generation(&thread).unwrap(), 7);
        // A late write of an older generation changes nothing.
        let stale = HarnessSlot { generation: 6, session_id: Some("stale".into()), ..claude.clone() };
        assert!(!store.set_harness_session(&thread, &stale).unwrap(), "fenced");
        assert_eq!(store.harness_session(&thread, "fg:claude-code").unwrap(), Some(claude.clone()));
        // A newer one is written over in place.
        let newer = HarnessSlot { generation: 9, last_seen_seq: 55, state: HarnessSlotState::Foreground, ..claude.clone() };
        assert!(store.set_harness_session(&thread, &newer).unwrap());
        assert_eq!(store.harness_session(&thread, "fg:claude-code").unwrap(), Some(newer));
        assert_eq!(store.harness_generation(&thread).unwrap(), 9);
        store.set_harness_session(&other, &claude).unwrap();
        store.forget_thread(&thread).unwrap();
        assert!(store.harness_sessions(&thread).unwrap().is_empty(), "forgotten with its thread");
        assert_eq!(store.harness_sessions(&other).unwrap(), vec![claude], "another thread's stays");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// NH-3, Review 2 P1-1: the thread's foreground moves chat and where its
    /// list reads that chat's journal from in one step, in a new era; a
    /// follower of the old chat still committing never puts either back,
    /// and one with nothing to follow left them as they were set.
    #[test]
    fn a_chat_move_sets_where_its_journal_is_read_and_an_old_follower_keeps_it() {
        let (store, dir) = store();
        let made = ThreadRow { chat: "chat-claude".into(), folder: "/w/a".into(), ..row(&mut IdGen::new()) };
        let thread = made.thread.clone();
        store.add_thread(&made).unwrap();
        let state = |store: &Store| serde_json::from_str::<crate::entries::MergeState>(&store.thread_for_follow(&thread).unwrap().unwrap().merge).unwrap_or_default();
        store.append(&thread, &[], &[], &[], &[], &serde_json::json!({ "seq": 12, "journal": 40, "journal_era": 2, "journal_restarting": true }).to_string()).unwrap();
        // Taken up again at its journal's tail (17): read on from just past.
        assert!(store.set_thread_chat_at(&thread, "chat-pi", 17).unwrap());
        let moved = state(&store);
        assert_eq!((moved.seq, moved.journal, moved.journal_era, moved.journal_restarting), (12, 17, 3, false));
        // The old chat's follower commits what it held as it lets go: its
        // list's own progress lands, its cursor and era for the old chat
        // never do.
        store.append_following(&thread, Some("chat-claude"), &[], &[], &[], &[], &serde_json::json!({ "seq": 14, "journal": 44, "journal_era": 2 }).to_string()).unwrap();
        let kept = state(&store);
        assert_eq!((kept.seq, kept.journal, kept.journal_era), (14, 17, 3));
        // The new chat's follower moves its own cursor on as ever.
        store.append_following(&thread, Some("chat-pi"), &[], &[], &[], &[], &serde_json::json!({ "seq": 15, "journal": 19, "journal_era": 3 }).to_string()).unwrap();
        assert_eq!(state(&store).journal, 19);
        // A fresh chat beside one left draining: from its start.
        assert!(store.set_thread_chat_at(&thread, "chat-fresh", 0).unwrap());
        let fresh = state(&store);
        assert_eq!((fresh.journal, fresh.journal_era), (0, 4));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Every chat a thread runs in is kept as one of its own, by each write
    /// that names one, and stays so once its slot has moved to another; a
    /// thread removed keeps only those whose pictures are still to go.
    #[test]
    fn a_thread_keeps_every_chat_it_has_run_in() {
        let (store, dir) = store();
        let mut ids = IdGen::new();
        let made = ThreadRow { chat: "c-1".into(), ..row(&mut ids) };
        let other = ThreadRow { chat: "o-1".into(), ..row(&mut ids) };
        store.add_thread(&made).unwrap();
        store.add_thread(&other).unwrap();
        // Here already: the chat of the row not written is not its.
        store.add_thread(&ThreadRow { chat: "never".into(), ..made.clone() }).unwrap();
        let thread = &made.thread;
        store.note_slot_turn(thread, "fg:claude-code", "claude-code", "c-1", "/w", "f", "i", 1).unwrap();
        assert!(store.set_thread_chat_at(thread, "c-2", 0).unwrap());
        assert!(!store.set_thread_chat_at(thread, "c-2", 0).unwrap());
        store.note_slot_turn(thread, "fg:claude-code", "claude-code", "c-2", "/w", "f", "i", 2).unwrap();
        let slot = store.harness_session(thread, "fg:claude-code").unwrap().unwrap();
        assert!(store.set_harness_session(thread, &HarnessSlot { slot_id: "fg:codex".into(), chat_id: "c-3".into(), generation: 5, ..slot.clone() }).unwrap());
        assert!(!store.set_harness_session(thread, &HarnessSlot { slot_id: "fg:codex".into(), chat_id: "stale".into(), generation: 4, ..slot.clone() }).unwrap());
        assert!(store.set_harness_session(thread, &HarnessSlot { slot_id: "fg:pi".into(), chat_id: String::new(), ..slot }).unwrap());
        assert_eq!(store.chats_of_thread(thread).unwrap(), ["c-1", "c-2", "c-3"]);
        assert_eq!(store.chats_of_thread(&other.thread).unwrap(), ["o-1"]);
        // One it has left is still its own, until all it owes is its end.
        assert!(store.names_chat("c-1").unwrap() && !store.names_chat("never").unwrap());
        assert!(!store.has_thread_or_slot_chat("c-1").unwrap());
        assert!(store.other_thread_uses_chat(&other.thread, "c-1").unwrap() && !store.other_thread_uses_chat(thread, "c-1").unwrap());
        store.owe_images(thread, "c-1").unwrap();
        assert!(!store.other_thread_uses_chat(&other.thread, "c-1").unwrap());
        store.note_slot_turn(thread, "fg:claude-code", "claude-code", "c-1", "/w", "f", "i", 3).unwrap();
        assert_eq!(store.images_owed(None).unwrap(), [(thread.clone(), "c-1".to_owned())], "run in again, it is owed still");
        store.images_purged(thread, "c-1").unwrap();
        assert!(store.images_owed(Some(thread)).unwrap().is_empty());
        assert_eq!(store.chats_of_thread(thread).unwrap().len(), 3, "purged, it is the thread's still");
        store.owe_images(thread, "c-3").unwrap();
        store.forget_thread(thread).unwrap();
        assert_eq!(store.chats_of_thread(thread).unwrap(), ["c-3"], "only what is owed outlives it");
        assert!(store.images_owed(Some(&other.thread)).unwrap().is_empty());
        store.images_purged(thread, "c-3").unwrap();
        assert!(store.chats_of_thread(thread).unwrap().is_empty() && !store.names_chat("c-3").unwrap());
        assert_eq!(store.chats_of_thread(&other.thread).unwrap(), ["o-1"]);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Leaving a chat's pictures to another thread forgets the chat for one
    /// that has left it, owing or not, and only its debt for one that runs
    /// there still, in its own chat or a slot's.
    #[test]
    fn pictures_left_to_others_leave_no_claim_of_a_thread_gone_from_the_chat() {
        let (store, dir) = store();
        let mut ids = IdGen::new();
        let made = ThreadRow { chat: "c-1".into(), ..row(&mut ids) };
        let other = ThreadRow { chat: "o-1".into(), ..row(&mut ids) };
        store.add_thread(&made).unwrap();
        store.add_thread(&other).unwrap();
        let thread = &made.thread;
        assert!(store.set_thread_chat_at(thread, "c-2", 0).unwrap());
        store.note_slot_turn(thread, "fg:codex", "codex", "c-3", "/w", "f", "i", 1).unwrap();
        for chat in ["c-1", "c-2", "c-3", "o-1"] {
            store.owe_images(thread, chat).unwrap();
        }
        store.owe_images(&other.thread, "o-1").unwrap();
        for chat in ["c-1", "c-2", "c-3", "o-1"] {
            store.leave_images_to_others(thread, chat).unwrap();
        }
        assert_eq!(store.chats_of_thread(thread).unwrap(), ["c-2", "c-3"]);
        assert_eq!(store.images_owed(None).unwrap(), [(other.thread.clone(), "o-1".to_owned())], "another's debt is its own");
        assert!(!store.other_thread_uses_chat(&other.thread, "o-1").unwrap());
        assert!(store.set_thread_chat_at(thread, "c-4", 0).unwrap());
        store.leave_images_to_others(thread, "c-2").unwrap();
        assert_eq!(store.chats_of_thread(thread).unwrap(), ["c-3", "c-4"], "owing nothing, it goes too");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// What is owed of a chat is added to, never taken back by owing less;
    /// its doc's end leaves its pictures owed, and its pictures' end nothing.
    #[test]
    fn what_is_owed_of_a_chat_is_kept_apart() {
        let (store, dir) = store();
        let mut ids = IdGen::new();
        let (made, other) = (ThreadRow { chat: "c-1".into(), ..row(&mut ids) }, ThreadRow { chat: "o-1".into(), ..row(&mut ids) });
        store.add_thread(&made).unwrap();
        store.add_thread(&other).unwrap();
        let thread = &made.thread;
        let owed = |chat: &str| store.owed_chats(Some(thread)).unwrap().into_iter().find(|(_, owed, _)| owed == chat).map(|(_, _, what)| what);
        assert_eq!((Store::OWED_IMAGES, Store::OWED_DOC, Store::OWED_ALL), (1, 2, 3));
        assert_eq!(owed("c-1"), None);
        store.owe_images(thread, "c-1").unwrap();
        assert_eq!(owed("c-1"), Some(Store::OWED_IMAGES));
        store.clear_owed_doc(thread, "c-1").unwrap();
        assert_eq!(owed("c-1"), Some(Store::OWED_IMAGES), "none was owed");
        store.owe_chat_purge(thread, "c-1").unwrap();
        store.owe_images(thread, "c-1").unwrap();
        assert_eq!(owed("c-1"), Some(Store::OWED_ALL), "its doc still");
        assert_eq!(store.images_owed(None).unwrap(), [(thread.clone(), "c-1".to_owned())]);
        assert!(!store.other_thread_uses_chat(&other.thread, "c-9").unwrap());
        store.clear_owed_doc(thread, "c-1").unwrap();
        assert_eq!(owed("c-1"), Some(Store::OWED_IMAGES));
        store.owe_chat_purge(thread, "c-1").unwrap();
        store.images_purged(thread, "c-1").unwrap();
        assert_eq!(owed("c-1"), None);
        assert_eq!(store.chats_of_thread(thread).unwrap(), ["c-1"], "the thread's still");
        store.owe_chat_purge(thread, "c-1").unwrap();
        store.leave_images_to_others(thread, "c-1").unwrap();
        assert_eq!(owed("c-1"), None, "left to another, its doc too");
        assert_eq!(store.chats_of_thread(thread).unwrap(), ["c-1"], "it runs there still");

        // Every chat it ran in, one of them its pictures alone; no other
        // thread's. A slot of its runs in the second, so its row stays once
        // purged.
        store.note_slot_turn(thread, "fg:codex", "codex", "c-2", "/w", "f", "i", 1).unwrap();
        store.owe_images(thread, "c-2").unwrap();
        store.images_purged(thread, "c-2").unwrap();
        store.owe_thread_purge(thread, Some("c-1")).unwrap();
        assert_eq!((owed("c-1"), owed("c-2")), (Some(Store::OWED_IMAGES), Some(Store::OWED_ALL)));
        store.owe_thread_purge(thread, None).unwrap();
        assert_eq!(owed("c-1"), Some(Store::OWED_ALL));
        assert!(store.owed_chats(Some(&other.thread)).unwrap().is_empty());

        // Any of it outlives the thread; the last of it gone, nothing does.
        store.forget_thread(thread).unwrap();
        store.clear_owed_doc(thread, "c-1").unwrap();
        assert_eq!(owed("c-1"), Some(Store::OWED_IMAGES));
        store.images_purged(thread, "c-1").unwrap();
        store.db().execute("UPDATE thread_chats SET images_owed = 2 WHERE chat_id = 'c-2'", []).unwrap();
        store.clear_owed_doc(thread, "c-2").unwrap();
        assert!(store.chats_of_thread(thread).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The files a dropped doc named are kept by chat and kind, each once,
    /// and let go of with their chat alone; a chat is owed whoever owes it.
    #[test]
    fn a_dropped_docs_files_are_kept_by_chat() {
        let (store, dir) = store();
        let media = |images: &[&str], visuals: &[&str]| {
            let owned = |paths: &[&str]| paths.iter().map(|path| path.to_string()).collect();
            zeron_doc::ChatMediaPaths { images: owned(images), visuals: owned(visuals) }
        };
        let rows = || store.db().query_row("SELECT count(*) FROM chat_untagged_media", [], |row| row.get::<_, i64>(0)).unwrap();
        store.remember_untagged_media("c-1", &media(&[], &[])).unwrap();
        assert_eq!((rows(), store.untagged_media("c-1").unwrap()), (0, media(&[], &[])));
        store.remember_untagged_media("c-1", &media(&["/u/b", "/u/a"], &["/u/v"])).unwrap();
        store.remember_untagged_media("c-1", &media(&["/u/a", "/u/v"], &[])).unwrap();
        store.remember_untagged_media("c-2", &media(&["/u/a"], &[])).unwrap();
        assert_eq!(store.untagged_media("c-1").unwrap(), media(&["/u/a", "/u/b", "/u/v"], &["/u/v"]));
        store.forget_untagged_media("c-1").unwrap();
        assert!(store.untagged_media("c-1").unwrap().is_empty());
        assert_eq!(store.untagged_media("c-2").unwrap(), media(&["/u/a"], &[]));
        // Part of it failing, none of it is.
        store.db().execute_batch("CREATE TRIGGER refuse BEFORE INSERT ON chat_untagged_media WHEN NEW.kind = 'visual' BEGIN SELECT RAISE(FAIL, 'no'); END").unwrap();
        assert!(store.remember_untagged_media("c-3", &media(&["/u/c"], &["/u/w"])).is_err());
        assert!(store.untagged_media("c-3").unwrap().is_empty());

        let made = ThreadRow { chat: "c-1".into(), ..row(&mut IdGen::new()) };
        store.add_thread(&made).unwrap();
        assert!(!store.chat_is_owed("c-1").unwrap() && !store.chat_is_owed("none").unwrap());
        store.owe_images(&made.thread, "c-1").unwrap();
        assert!(store.chat_is_owed("c-1").unwrap() && !store.chat_is_owed("c-2").unwrap());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Pictures purged forget the chat for a living thread that has left it,
    /// owing or not, so it is no claim against one that runs there later;
    /// one that runs there still, in its own chat or a slot's, keeps it.
    #[test]
    fn pictures_purged_leave_no_claim_of_a_thread_gone_from_the_chat() {
        let (store, dir) = store();
        let mut ids = IdGen::new();
        let made = ThreadRow { chat: "c-1".into(), ..row(&mut ids) };
        let other = ThreadRow { chat: "o-1".into(), ..row(&mut ids) };
        store.add_thread(&made).unwrap();
        store.add_thread(&other).unwrap();
        let thread = &made.thread;
        assert!(store.set_thread_chat_at(thread, "c-2", 0).unwrap());
        assert!(store.set_thread_chat_at(thread, "c-3", 0).unwrap());
        store.note_slot_turn(thread, "fg:codex", "codex", "c-4", "/w", "f", "i", 1).unwrap();
        for chat in ["c-1", "c-3", "c-4"] {
            store.owe_images(thread, chat).unwrap();
        }
        // Owed no longer is not purged: a chat it has left stays noted.
        store.owe_chat_purge(thread, "c-2").unwrap();
        store.clear_owed(thread, "c-2", Store::OWED_ALL).unwrap();
        assert_eq!(store.chats_of_thread(thread).unwrap(), ["c-1", "c-2", "c-3", "c-4"]);
        assert!(!store.images_owed(None).unwrap().iter().any(|(_, chat)| chat == "c-2"));
        for chat in ["c-1", "c-2", "c-3", "c-4"] {
            store.images_purged(thread, chat).unwrap();
        }
        assert_eq!(store.chats_of_thread(thread).unwrap(), ["c-3", "c-4"]);
        assert!(store.images_owed(None).unwrap().is_empty());
        for chat in ["c-1", "c-2"] {
            assert!(!store.names_chat(chat).unwrap() && !store.other_thread_uses_chat(&other.thread, chat).unwrap(), "{chat}");
        }
        for chat in ["c-3", "c-4"] {
            assert!(store.other_thread_uses_chat(&other.thread, chat).unwrap(), "{chat}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A file from before the table gains the chats its threads and slots
    /// name, once each, at its next open; what is owed is kept by each.
    #[test]
    fn a_file_from_before_gains_the_chats_its_threads_run_in() {
        let (store, dir) = store();
        let path = store.path.clone();
        let made = ThreadRow { chat: "c-1".into(), ..row(&mut IdGen::new()) };
        store.add_thread(&made).unwrap();
        for (slot, chat) in [("a", "c-1"), ("b", "c-2")] {
            store.note_slot_turn(&made.thread, slot, "claude-code", chat, "/w", "f", "i", 1).unwrap();
        }
        store.db().execute_batch("DROP TABLE thread_chats").unwrap();
        drop(store);
        let store = Store::open(&path).unwrap();
        assert_eq!(store.chats_of_thread(&made.thread).unwrap(), ["c-1", "c-2"]);
        store.owe_images(&made.thread, "c-2").unwrap();
        drop(store);
        let store = Store::open(&path).unwrap();
        assert_eq!(store.images_owed(None).unwrap(), [(made.thread.clone(), "c-2".to_owned())]);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// NH-3, Review 1 P2-3: a draining slot taken up again before its end is
    /// noted is never noted idle (nor its process ended) by that end.
    #[test]
    fn a_drain_ending_after_its_slot_was_taken_up_again_changes_nothing() {
        let (store, dir) = store();
        let made = ThreadRow { chat: "chat-claude".into(), folder: "/w/a".into(), ..row(&mut IdGen::new()) };
        let thread = made.thread.clone();
        store.add_thread(&made).unwrap();
        let slot = HarnessSlot {
            slot_id: pill_proto::wire::foreground_slot("claude-code"),
            harness: "claude-code".into(),
            chat_id: "chat-claude".into(),
            session_id: Some("s-1".into()),
            cwd: Some("/w/a".into()),
            last_seen_seq: 0,
            used_tokens: 0,
            generation: 3,
            state: HarnessSlotState::Draining,
            updated_at: 10,
            checkpoint: SlotCheckpoint::default(),
        };
        store.set_harness_session(&thread, &slot).unwrap();
        store.set_slot_drain(&thread, &slot.slot_id, &SlotDrain { tasks: Vec::new(), tools_key: None, moved_to: "pi".into() }).unwrap();
        // The switch back wins the race: promoted first.
        assert!(store.promote_slot(&thread, &slot.slot_id, 4, 20).unwrap().is_some());
        assert!(!store.finish_drain(&thread, &slot.slot_id, Some("Background work: done"), 21).unwrap(), "the end loses");
        let after = store.harness_session(&thread, &slot.slot_id).unwrap().unwrap();
        assert_eq!((after.state, after.generation), (HarnessSlotState::Foreground, 4));
        assert!(store.drain_reports(&thread).unwrap().is_empty(), "no report of a drain that never ended");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// NH-3: a slot left draining keeps what it drains and the tool key its
    /// process holds (no longer the thread's), and is found lost at the
    /// node's start; promoted back, the key is the thread's again; drained,
    /// it goes idle and leaves a report the foreground is told once. The
    /// thread's foreground moves chat in place.
    #[test]
    fn a_draining_slot_is_kept_promoted_or_drained_and_reported_once() {
        let (store, dir) = store();
        let made = ThreadRow { chat: "chat-claude".into(), folder: "/w/a".into(), ..row(&mut IdGen::new()) };
        let thread = made.thread.clone();
        store.add_thread(&made).unwrap();
        let old_key = store.tools_key(&thread).unwrap();
        let claude = HarnessSlot {
            slot_id: pill_proto::wire::foreground_slot("claude-code"),
            harness: "claude-code".into(),
            chat_id: "chat-claude".into(),
            session_id: Some("s-1".into()),
            cwd: Some("/w/a".into()),
            last_seen_seq: 0,
            used_tokens: 0,
            generation: 3,
            state: HarnessSlotState::Draining,
            updated_at: 10,
            checkpoint: SlotCheckpoint::default(),
        };
        store.set_harness_session(&thread, &claude).unwrap();
        assert_eq!(store.retire_tools_key(&thread).unwrap().as_deref(), Some(old_key.as_str()));
        assert_eq!(store.thread_of_tools_key(&old_key).unwrap(), None, "the old key reaches the thread no longer");
        let new_key = store.tools_key(&thread).unwrap();
        assert_ne!(new_key, old_key);
        let drain = SlotDrain { tasks: vec![pill_proto::wire::DrainedTask { id: "b1".into(), label: "cargo test".into() }], tools_key: Some(old_key.clone()), moved_to: "pi".into() };
        store.set_slot_drain(&thread, &claude.slot_id, &drain).unwrap();
        assert_eq!(store.draining_of_tools_key(&old_key).unwrap(), Some((thread.clone(), "pi".into())));
        assert_eq!(store.slot_drain(&thread, &claude.slot_id).unwrap(), Some(drain.clone()));
        assert_eq!(store.draining_slots(&thread).unwrap().len(), 1);
        let lost = store.all_draining().unwrap();
        assert_eq!(lost.len(), 1);
        assert_eq!((lost[0].0.clone(), lost[0].2.clone()), (thread.clone(), drain.clone()));
        // The foreground moves chat in place, once.
        assert!(store.set_thread_chat_at(&thread, "chat-pi", 0).unwrap());
        assert!(!store.set_thread_chat_at(&thread, "chat-pi", 0).unwrap());
        assert_eq!(store.thread(&thread).unwrap().unwrap().chat, "chat-pi");
        // Switched back while it drains: its key is the thread's again.
        assert_eq!(store.promote_slot(&thread, &claude.slot_id, 7, 20).unwrap().as_deref(), Some(old_key.as_str()));
        assert_eq!(store.thread_of_tools_key(&old_key).unwrap(), Some(thread.clone()));
        let promoted = store.harness_session(&thread, &claude.slot_id).unwrap().unwrap();
        assert_eq!((promoted.state, promoted.generation), (HarnessSlotState::Foreground, 7));
        assert_eq!(store.promote_slot(&thread, &claude.slot_id, 8, 21).unwrap(), None, "no longer draining");
        // Left draining again, then drained: idle, reported once.
        store.set_harness_session(&thread, &HarnessSlot { state: HarnessSlotState::Draining, generation: 9, ..claude.clone() }).unwrap();
        store.set_slot_drain(&thread, &claude.slot_id, &drain).unwrap();
        store.set_harness_session(&thread, &HarnessSlot { state: HarnessSlotState::Draining, generation: 9, checkpoint: SlotCheckpoint { clean_turn_boundary: true, ..SlotCheckpoint::default() }, ..claude.clone() }).unwrap();
        store.set_slot_drain(&thread, &claude.slot_id, &drain).unwrap();
        assert!(store.finish_drain(&thread, &claude.slot_id, Some("Background work: done"), 30).unwrap());
        assert!(!store.harness_session(&thread, &claude.slot_id).unwrap().unwrap().checkpoint.clean_turn_boundary, "a drained session moved on: never resumed natively");
        assert_eq!(store.drain_reports(&thread).unwrap().len(), 1, "read, not taken");
        assert!(!store.finish_drain(&thread, &claude.slot_id, Some("again"), 31).unwrap(), "only a draining slot");
        assert_eq!(store.harness_session(&thread, &claude.slot_id).unwrap().unwrap().state, HarnessSlotState::Idle);
        assert!(store.all_draining().unwrap().is_empty());
        let read = store.drain_reports(&thread).unwrap();
        assert_eq!(read, vec![DrainReport { slot_id: claude.slot_id.clone(), harness: "claude-code".to_owned(), text: "Background work: done".to_owned() }]);
        // Another report kept after it was read, before it was told: kept
        // for the next turn, never cleared with what was read (Review 2 M4).
        store.db().execute("UPDATE thread_harness_sessions SET drain_report = 'Background work: more' WHERE thread_id = ?1 AND slot_id = ?2", params![thread.as_str(), claude.slot_id]).unwrap();
        store.clear_drain_reports(&thread, &read).unwrap();
        assert_eq!(store.drain_reports(&thread).unwrap().len(), 1, "one kept since it was read stays");
        let again = store.drain_reports(&thread).unwrap();
        store.clear_drain_reports(&thread, &again).unwrap();
        assert!(store.drain_reports(&thread).unwrap().is_empty(), "told once");
        // A turn's slot is noted, made the foreground where none was kept.
        store.note_slot_turn(&thread, "fg:pi", "pi", "chat-pi", "/w/a", "v1|pi", "inc-1", 40).unwrap();
        let pi = store.harness_session(&thread, "fg:pi").unwrap().unwrap();
        assert_eq!((pi.state, pi.checkpoint.execution_fingerprint.as_deref(), pi.checkpoint.workspace_incarnation.as_deref()), (HarnessSlotState::Foreground, Some("v1|pi"), Some("inc-1")));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Where a thread's worktree was made from is kept apart from its row,
    /// written over in place, its own to each thread, and forgotten with the
    /// thread.
    #[test]
    fn a_threads_worktree_source_is_kept_and_forgotten_with_it() {
        let (store, dir) = store();
        let mut ids = IdGen::new();
        let (thread, other): (ThreadId, ThreadId) = (ids.id(1), ids.id(2));
        assert_eq!(store.worktree(&thread).unwrap(), None);
        let made = ThreadWorktree { source: "/repo/src".into(), repo_root: "/repo".into(), branch: None };
        store.set_worktree(&thread, &made).unwrap();
        assert_eq!(store.worktree(&thread).unwrap(), Some(made.clone()));
        let taken = ThreadWorktree { branch: Some("feature".into()), ..made.clone() };
        store.set_worktree(&thread, &taken).unwrap();
        assert_eq!(store.worktree(&thread).unwrap(), Some(taken.clone()), "written over in place");
        store.set_worktree(&other, &made).unwrap();
        store.forget_thread(&thread).unwrap();
        assert_eq!(store.worktree(&thread).unwrap(), None, "forgotten with its thread");
        assert_eq!(store.worktree(&other).unwrap(), Some(made), "another thread's stays");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The threads whose folders under the node's `threads/` a thread may
    /// work in: none kept at first (its own alone), replaced whole each
    /// time they are said, a thread's list its own, and forgotten with it.
    #[test]
    fn a_threads_allowed_folders_are_replaced_whole_and_forgotten_with_it() {
        let (store, _dir) = store();
        let thread = ThreadId::parse("thr_01JD0000000000000000000001").unwrap();
        let starter = ThreadId::parse("thr_01JD0000000000000000000002").unwrap();
        let other = ThreadId::parse("thr_01JD0000000000000000000003").unwrap();
        assert!(store.allowed_threads(&thread).unwrap().is_empty(), "nothing said: its own folder only");
        store.set_allowed_threads(&thread, &[thread.clone(), starter.clone()]).unwrap();
        assert_eq!(store.allowed_threads(&thread).unwrap(), vec![thread.clone(), starter.clone()]);
        assert!(store.allowed_threads(&other).unwrap().is_empty(), "another thread's list is its own");
        store.set_allowed_threads(&thread, std::slice::from_ref(&thread)).unwrap();
        assert_eq!(store.allowed_threads(&thread).unwrap(), vec![thread.clone()], "said again, replaced whole");
        store.set_allowed_threads(&thread, &[thread.clone(), starter.clone()]).unwrap();
        store.forget_thread(&thread).unwrap();
        assert!(store.allowed_threads(&thread).unwrap().is_empty(), "forgotten with the thread");
    }

    /// A thread's allowed folders said again as they are kept write nothing,
    /// in any order or said twice; one more, one fewer, another in its place
    /// or none is written at once, and what is kept is read from the disk
    /// each time, never remembered.
    #[test]
    fn a_threads_allowed_folders_are_written_only_when_they_change() {
        let (store, _dir) = store();
        let [thread, starter, other] = [1, 2, 3].map(|n| ThreadId::parse(&format!("thr_01JD000000000000000000000{n}")).unwrap());
        let writes = || store.db().query_row("SELECT total_changes()", [], |row| row.get::<_, i64>(0)).unwrap();
        assert!(!store.set_allowed_threads(&thread, &[]).unwrap(), "none kept, none said");
        assert!(store.set_allowed_threads(&thread, &[thread.clone(), starter.clone()]).unwrap());
        let before = writes();
        assert!(!store.set_allowed_threads(&thread, &[thread.clone(), starter.clone()]).unwrap());
        assert!(!store.set_allowed_threads(&thread, &[starter.clone(), thread.clone(), starter.clone()]).unwrap(), "the same threads");
        assert_eq!(writes(), before, "nothing written");
        // Another in its place, as many as before.
        assert!(store.set_allowed_threads(&thread, &[thread.clone(), other.clone()]).unwrap());
        assert_eq!(store.allowed_threads(&thread).unwrap(), vec![thread.clone(), other.clone()]);
        // A starter sealed away: gone at once.
        assert!(store.set_allowed_threads(&thread, std::slice::from_ref(&thread)).unwrap());
        assert_eq!(store.allowed_threads(&thread).unwrap(), vec![thread.clone()]);
        // Changed on the disk behind it: put right by the same words again.
        store.db().execute("INSERT INTO thread_allowed_folders (thread, allowed) VALUES (?1, ?2)", [thread.as_str(), other.as_str()]).unwrap();
        assert!(store.set_allowed_threads(&thread, std::slice::from_ref(&thread)).unwrap());
        assert_eq!(store.allowed_threads(&thread).unwrap(), vec![thread.clone()]);
        assert!(store.set_allowed_threads(&thread, &[]).unwrap());
        assert!(store.allowed_threads(&thread).unwrap().is_empty());
    }

    /// Whether a thread only reads is kept both ways: set, cleared and set
    /// again, each change said once, and a thread's flag is its own.
    #[test]
    fn a_threads_reads_only_is_set_and_cleared() {
        let (store, _dir) = store();
        let mut ids = IdGen::new();
        let (thread, other): (ThreadId, ThreadId) = (ids.id(1), ids.id(2));
        assert!(!store.reads_only(&thread).unwrap(), "nothing said: it may edit");
        assert!(!store.set_reads_only(&thread, false).unwrap(), "clearing what is not set changes nothing");
        assert!(store.set_reads_only(&thread, true).unwrap(), "true -> set");
        assert!(store.reads_only(&thread).unwrap());
        assert!(!store.set_reads_only(&thread, true).unwrap(), "set again: no change");
        assert!(store.set_reads_only(&other, true).unwrap());
        assert!(store.set_reads_only(&thread, false).unwrap(), "true -> false clears it");
        assert!(!store.reads_only(&thread).unwrap(), "cleared, it may edit again");
        assert!(store.reads_only(&other).unwrap(), "another thread's flag is its own");
        assert!(store.set_reads_only(&thread, true).unwrap(), "false -> true sets it again");
        assert!(store.reads_only(&thread).unwrap());
    }

    /// A thread made to edit the folder it was given is known by it, and so is
    /// every helper under it, until it is removed; no other thread is.
    #[test]
    fn a_thread_that_edits_its_given_folder_is_known_and_so_are_its_helpers() {
        let (store, _dir) = store();
        let mut ids = IdGen::new();
        let parent = row(&mut ids);
        let helper = ThreadRow { parent: Some(parent.thread.clone()), ..row(&mut ids) };
        let under = ThreadRow { parent: Some(helper.thread.clone()), ..row(&mut ids) };
        let other = row(&mut ids);
        for row in [&parent, &helper, &under, &other] {
            store.add_thread(row).unwrap();
            assert!(!store.edits_given_folder(&row.thread).unwrap(), "nothing noted");
        }
        for _ in 0..2 {
            store.set_edits_given_folder(&parent.thread).unwrap();
        }
        for row in [&parent, &helper, &under] {
            assert!(store.edits_given_folder(&row.thread).unwrap());
        }
        assert!(!store.edits_given_folder(&other.thread).unwrap(), "another thread's is its own");
        store.forget_thread(&parent.thread).unwrap();
        assert!(!store.edits_given_folder(&parent.thread).unwrap(), "gone with it");
    }

    /// The helpers under a thread are found at every depth, each once, and
    /// none of another thread's.
    #[test]
    fn a_threads_helpers_are_found_at_every_depth() {
        let (store, _dir) = store();
        let mut ids = IdGen::new();
        let parent = row(&mut ids);
        let under = |ids: &mut IdGen, of: &ThreadRow| ThreadRow { parent: Some(of.thread.clone()), ..row(ids) };
        let (a, b) = (under(&mut ids, &parent), under(&mut ids, &parent));
        let grand = under(&mut ids, &a);
        let other = row(&mut ids);
        let others = under(&mut ids, &other);
        for row in [&parent, &a, &b, &grand, &other, &others] {
            store.add_thread(row).unwrap();
        }
        let found: Vec<ThreadId> = store.helpers_under(&parent.thread).unwrap().into_iter().map(|row| row.thread).collect();
        assert_eq!(found, [a.thread.clone(), b.thread.clone(), grand.thread.clone()]);
        assert!(store.helpers_under(&grand.thread).unwrap().is_empty());
        assert_eq!(store.helpers_under(&other.thread).unwrap().len(), 1);
    }

    /// The last piece of a thread the hub has acknowledged.
    fn acked(store: &Store, thread: &ThreadId) -> i64 {
        store.db().query_row("SELECT acked FROM threads WHERE thread = ?1", [thread.as_str()], |row| row.get(0)).unwrap()
    }

    fn row(ids: &mut IdGen) -> ThreadRow {
        ThreadRow {
            thread: ids.id(1),
            chat: uuid::Uuid::new_v4().to_string(),
            title: "A thread".into(),
            harness: "p".into(),
            model: None,
            folder: "/tmp".into(),
            parent: None,
            token: None,
            merge: "{}".into(),
            quiet_after_ms: None,
            created_at: 1,
            ask_before: AskBefore::Nothing,
            effort: None,
            run_auth: None,
        }
    }

    /// B126: the one mode per harness an earlier node kept for every run
    /// (`grants/modes.json`) fills in, once, the threads that have none, by
    /// each thread's harness; the file is put aside, and a second open does
    /// nothing. A thread already known keeps its own; one of a harness the
    /// file names not stays not known.
    #[test]
    fn the_node_wide_modes_are_taken_for_threads_that_have_none_once() {
        use crate::grants::RunAuth;
        let dir = std::env::temp_dir().join(format!("pill-node-store-modes-{}", uuid::Uuid::new_v4()));
        let path = dir.join("node.sqlite3");
        let mut ids = IdGen::new();
        let on = |harness: &str, run_auth: Option<RunAuth>, ids: &mut IdGen| ThreadRow { harness: harness.into(), run_auth, ..row(ids) };
        let (agy, codex, claude, known) = (on("antigravity", None, &mut ids), on("codex", None, &mut ids), on("claude-code", None, &mut ids), on("Antigravity", Some(RunAuth::Api), &mut ids));
        {
            let store = Store::open(&path).unwrap();
            for row in [&agy, &codex, &claude, &known] {
                store.add_thread(row).unwrap();
            }
        }
        std::fs::create_dir_all(dir.join("grants")).unwrap();
        std::fs::write(dir.join("grants/modes.json"), "{\"antigravity\": true, \"codex\": false}\n").unwrap();
        let mode_of = |store: &Store, row: &ThreadRow| store.thread(&row.thread).unwrap().unwrap().run_auth;
        let store = Store::open(&path).unwrap();
        assert_eq!(mode_of(&store, &agy), Some(RunAuth::Account));
        assert_eq!(mode_of(&store, &codex), Some(RunAuth::Api));
        assert_eq!(mode_of(&store, &claude), None, "a harness it names not");
        assert_eq!(mode_of(&store, &known), Some(RunAuth::Api), "a thread's own mode is kept");
        assert!(!dir.join("grants/modes.json").exists());
        assert!(dir.join("grants/modes.json.retired").is_file());
        // A turn since moved it: a second open changes nothing.
        store.set_run_auth(&agy.thread, RunAuth::Api).unwrap();
        drop(store);
        let store = Store::open(&path).unwrap();
        assert_eq!(mode_of(&store, &agy), Some(RunAuth::Api));
        assert_eq!(mode_of(&store, &claude), None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_message_whose_run_was_refused_is_run_again_when_asked_again() {
        let (store, _dir) = store();
        let mut ids = IdGen::new();
        let a = row(&mut ids);
        store.add_thread(&a).unwrap();
        let message = MessageRow { id: "m1".into(), sender: "{}".into(), text: "hi".into(), prompt: "hi".into(), words: None, steer: false, model: None, mentions: "[]".into(), ephemeral: None, files: "[]".into(), via: None, in_app: false, attachments: Vec::new(), via_from: None, sender_name: None, silent: false, attached: None, turn_id: None };
        store.add_message(&a.thread, &message).unwrap();
        assert!(!store.message_answered(&a.thread, "m1").unwrap());
        store.run_refused(&a.thread, "m1").unwrap();
        // Its turn is over: the frame that asks for it again runs it again.
        assert!(store.message_answered(&a.thread, "m1").unwrap());
        assert!(store.may_run_again(&a.thread, "m1").unwrap());
        store.turn_asked_again(&a.thread, "m1", None).unwrap();
        assert!(!store.message_answered(&a.thread, "m1").unwrap());
        assert!(!store.may_run_again(&a.thread, "m1").unwrap());
    }

    /// A mark to run a message again is spent as it is given again, in the turn
    /// it is given for. One with no mark is left as it is.
    #[test]
    fn a_mark_to_run_again_is_spent_by_the_run_that_follows_it() {
        let (store, _dir) = store();
        let mut ids = IdGen::new();
        let a = row(&mut ids);
        store.add_thread(&a).unwrap();
        let [first, second]: [TurnId; 2] = [ids.id(1), ids.id(2)];
        let message = MessageRow { id: "m1".into(), sender: "{}".into(), text: "hi".into(), prompt: "hi".into(), words: None, steer: false, model: None, mentions: "[]".into(), ephemeral: None, files: "[]".into(), via: None, in_app: false, attachments: Vec::new(), via_from: None, sender_name: None, silent: false, attached: None, turn_id: Some(first.clone()) };
        store.add_message(&a.thread, &message).unwrap();
        let says = || (store.message_answered(&a.thread, "m1").unwrap(), store.may_run_again(&a.thread, "m1").unwrap(), store.message(&a.thread, "m1").unwrap().unwrap().turn_id);
        assert!(!store.given_again(&a.thread, "m1", Some(&second)).unwrap());
        assert_eq!(says(), (false, false, Some(first.clone())), "never marked");
        store.run_refused(&a.thread, "m1").unwrap();
        assert!(store.given_again(&a.thread, "m1", Some(&second)).unwrap());
        assert_eq!(says(), (false, false, Some(second.clone())));
    }

    /// A turn that never began is cut as the node starts only while its
    /// message still waits in the very turn it was found in, named or not:
    /// asked for since in another, or ended, nothing of it changes.
    #[test]
    fn a_turn_never_begun_is_cut_only_while_its_message_waits_in_it() {
        let (store, _dir) = store();
        let mut ids = IdGen::new();
        let a = row(&mut ids);
        store.add_thread(&a).unwrap();
        let [first, second]: [TurnId; 2] = [ids.id(1), ids.id(2)];
        let add = |id: &str, steer: bool, turn_id: Option<&TurnId>| {
            let message = MessageRow { id: id.into(), sender: "{}".into(), text: "hi".into(), prompt: "hi".into(), words: None, steer, model: None, mentions: "[]".into(), ephemeral: None, files: "[]".into(), via: None, in_app: false, attachments: Vec::new(), via_from: None, sender_name: None, silent: false, attached: None, turn_id: turn_id.cloned() };
            store.add_message(&a.thread, &message).unwrap();
        };
        let says = |id: &str| {
            let row = store.message(&a.thread, id).unwrap().unwrap();
            (store.message_answered(&a.thread, id).unwrap(), store.may_run_again(&a.thread, id).unwrap(), row.turn_id, row.prompt)
        };
        for (at, own) in [Some(&first), None].into_iter().enumerate() {
            let [waits, asked, ended] = ["waits", "asked", "ended"].map(|id| format!("{id}-{at}"));
            for id in [&waits, &asked, &ended] {
                add(id, false, own);
            }
            assert!(store.turn_to_end(&a.thread, &waits).unwrap());
            assert!(store.cut_unbegun(&a.thread, &waits, own).unwrap());
            assert!(!store.turn_to_end(&a.thread, &waits).unwrap());
            assert_eq!(says(&waits), (true, true, own.cloned(), String::new()));
            assert!(!store.cut_unbegun(&a.thread, &waits, own).unwrap(), "once");

            store.turn_asked_again(&a.thread, &asked, Some(&second)).unwrap();
            assert!(!store.cut_unbegun(&a.thread, &asked, own).unwrap(), "{own:?}: asked for since in another turn");
            assert!(store.turn_to_end(&a.thread, &asked).unwrap());
            assert_eq!(says(&asked), (false, false, Some(second.clone()), "hi".into()));

            store.append(&a.thread, &[], &[], &[], std::slice::from_ref(&ended), "{}").unwrap();
            assert!(!store.cut_unbegun(&a.thread, &ended, own).unwrap(), "{own:?}: its turn ran to its end");
            assert_eq!(says(&ended), (true, false, own.cloned(), String::new()));
        }
        add("steer", true, None);
        assert!(!store.cut_unbegun(&a.thread, "steer", None).unwrap(), "a steer starts none");
        assert!(!store.turn_to_end(&a.thread, "steer").unwrap() && !store.turn_to_end(&a.thread, "never noted").unwrap());
        let left: Vec<String> = store.turns_not_ended(&a.thread).unwrap().into_iter().map(|m| m.id).collect();
        assert_eq!(left, ["asked-0", "asked-1"]);
    }

    #[test]
    fn a_message_a_turn_answered_is_never_run_again_and_one_whose_turn_was_cut_is() {
        let (store, _dir) = store();
        let mut ids = IdGen::new();
        let a = row(&mut ids);
        store.add_thread(&a).unwrap();
        for id in ["ran", "cut"] {
            let message = MessageRow { id: id.into(), sender: "{}".into(), text: "hi".into(), prompt: "hi".into(), words: None, steer: false, model: None, mentions: "[]".into(), ephemeral: None, files: "[]".into(), via: None, in_app: false, attachments: Vec::new(), via_from: None, sender_name: None, silent: false, attached: None, turn_id: None };
            store.add_message(&a.thread, &message).unwrap();
        }
        // "cut"'s turn was cut; a turn answered both.
        store.turn_cut(&a.thread, "cut").unwrap();
        store.append(&a.thread, &[], &[], &[], &["ran".to_owned(), "cut".to_owned()], "{}").unwrap();
        assert!(store.message_answered(&a.thread, "ran").unwrap() && store.message_answered(&a.thread, "cut").unwrap());
        assert!(!store.may_run_again(&a.thread, "ran").unwrap(), "a message a turn ran is never run twice");
        assert!(store.may_run_again(&a.thread, "cut").unwrap());
        assert!(!store.may_run_again(&a.thread, "unknown").unwrap());
    }

    #[test]
    fn a_token_is_kept_for_a_turn_and_no_longer_and_the_file_is_the_users_alone() {
        let (store, dir) = store();
        let mut ids = IdGen::new();
        let mut a = row(&mut ids);
        a.ask_before = AskBefore::Commands;
        store.add_thread(&a).unwrap();
        store.set_turn_settings(&a.thread, "secret", None, None, None, None, None).unwrap();
        let kept = store.thread(&a.thread).unwrap().unwrap();
        assert_eq!(kept.token.as_deref(), Some("secret"));
        assert_eq!(kept.ask_before, AskBefore::Commands, "an older hub's turn leaves it as it was");
        store.set_turn_settings(&a.thread, "secret", None, None, None, None, Some(AskBefore::Nothing)).unwrap();
        assert_eq!(store.thread(&a.thread).unwrap().unwrap().ask_before, AskBefore::Nothing, "a turn that says it changes it");
        store.set_turn_settings(&a.thread, "secret", None, None, None, None, Some(AskBefore::Everything)).unwrap();
        assert_eq!(store.thread(&a.thread).unwrap().unwrap().ask_before, AskBefore::Everything);
        store.clear_token(&a.thread).unwrap();
        assert!(store.thread(&a.thread).unwrap().unwrap().token.is_none());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.join("node.sqlite3")).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "{mode:o}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A turn's effort is kept on the row for its runs, and the next turn's
    /// replaces it, none included; a helper's grant leaves it.
    #[test]
    fn a_turns_effort_is_kept_until_the_next_turn_says_another() {
        let (store, dir) = store();
        let mut ids = IdGen::new();
        let a = row(&mut ids);
        store.add_thread(&a).unwrap();
        assert_eq!(store.thread(&a.thread).unwrap().unwrap().effort, None);
        store.set_turn_settings(&a.thread, "t", None, Some("gpt-6-sol"), None, Some("xhigh"), None).unwrap();
        let kept = store.thread(&a.thread).unwrap().unwrap();
        assert_eq!((kept.model.as_deref(), kept.effort.as_deref()), (Some("gpt-6-sol"), Some("xhigh")));
        store.set_grant(&a.thread, "t2", None, None).unwrap();
        assert_eq!(store.thread(&a.thread).unwrap().unwrap().effort.as_deref(), Some("xhigh"));
        store.set_turn_settings(&a.thread, "t3", None, None, None, None, None).unwrap();
        assert_eq!(store.thread(&a.thread).unwrap().unwrap().effort, None);
        let mut b = row(&mut ids);
        b.effort = Some("low".into());
        store.add_thread(&b).unwrap();
        assert_eq!(store.thread_of_chat(&b.chat).unwrap().unwrap().effort.as_deref(), Some("low"));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// B134a: the harness a turn runs in is kept with its model, in the one
    /// write: a row an older node left with Gemini in Claude Code is put
    /// right by its next turn, and an older hub's turn (no harness said, or
    /// a blank one) leaves the harness as it was.
    #[test]
    fn a_turns_harness_is_kept_with_its_model_and_heals_a_mismatched_row() {
        let (store, dir) = store();
        let mut ids = IdGen::new();
        let mut a = row(&mut ids);
        // As the live wedge left it: made in Claude Code, then given
        // Antigravity's model by turns that never said their harness.
        a.harness = "claude-code".into();
        a.model = Some("gemini-4-neon-high".into());
        store.add_thread(&a).unwrap();
        store.set_turn_settings(&a.thread, "t", Some("antigravity"), Some("gemini-4-neon-high"), None, Some("high"), None).unwrap();
        let kept = store.thread(&a.thread).unwrap().unwrap();
        assert_eq!((kept.harness.as_str(), kept.model.as_deref(), kept.effort.as_deref()), ("antigravity", Some("gemini-4-neon-high"), Some("high")));
        // An older hub's turn: the harness stays.
        store.set_turn_settings(&a.thread, "t2", None, Some("gemini-4-neon"), None, None, None).unwrap();
        let kept = store.thread(&a.thread).unwrap().unwrap();
        assert_eq!((kept.harness.as_str(), kept.model.as_deref()), ("antigravity", Some("gemini-4-neon")));
        store.set_turn_settings(&a.thread, "t3", Some("  "), None, None, None, None).unwrap();
        assert_eq!(store.thread(&a.thread).unwrap().unwrap().harness, "antigravity", "a blank harness is none");
        // And back.
        store.set_turn_settings(&a.thread, "t4", Some("claude-code"), Some("claude-opus-5-5"), None, None, None).unwrap();
        let kept = store.thread(&a.thread).unwrap().unwrap();
        assert_eq!((kept.harness.as_str(), kept.model.as_deref()), ("claude-code", Some("claude-opus-5-5")));
        assert_eq!(store.thread_of_chat(&a.chat).unwrap().unwrap().harness, "claude-code");
        // The same harness by another name, no model said: the model stays.
        store.set_turn_settings(&a.thread, "t5", Some("Claude Code"), None, None, None, None).unwrap();
        assert_eq!(store.thread(&a.thread).unwrap().unwrap().model.as_deref(), Some("claude-opus-5-5"), "not a move");
        // Moved with no model said: the last harness's model is cleared, so
        // the row is never left with Opus in Antigravity.
        store.set_turn_settings(&a.thread, "t6", Some("antigravity"), None, None, None, None).unwrap();
        let kept = store.thread(&a.thread).unwrap().unwrap();
        assert_eq!((kept.harness.as_str(), kept.model.as_deref()), ("antigravity", None), "a move that names no model clears the last one's");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A file made before threads had an effort gains the column, with every
    /// thread and its settings kept.
    #[test]
    fn an_older_file_gains_the_effort_column_and_keeps_its_threads() {
        let dir = std::env::temp_dir().join(format!("pill-node-effort-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("node.sqlite3");
        let mut ids = IdGen::new();
        let a = row(&mut ids);
        {
            let store = Store::open(&path).unwrap();
            store.add_thread(&a).unwrap();
            store.set_turn_settings(&a.thread, "secret", None, Some("claude-opus-5-5"), Some(5_000), None, None).unwrap();
        }
        // As an older node left it: no effort column.
        {
            let db = Connection::open(&path).unwrap();
            db.execute_batch("ALTER TABLE threads DROP COLUMN effort").unwrap();
            let gone: bool = db.prepare("SELECT 1 FROM pragma_table_info('threads') WHERE name = 'effort'").unwrap().exists([]).unwrap();
            assert!(!gone);
        }
        let store = Store::open(&path).unwrap();
        let kept = store.thread(&a.thread).unwrap().unwrap();
        assert_eq!((kept.token.as_deref(), kept.model.as_deref(), kept.quiet_after_ms, kept.effort.as_deref()), (Some("secret"), Some("claude-opus-5-5"), Some(5_000), None));
        store.set_turn_settings(&a.thread, "secret", None, None, None, Some("max"), None).unwrap();
        assert_eq!(store.thread(&a.thread).unwrap().unwrap().effort.as_deref(), Some("max"));
        drop(store);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_thread_the_hub_already_holds_pieces_of_numbers_on_from_them() {
        let (store, dir) = store();
        let mut ids = IdGen::new();
        let a = row(&mut ids);
        // The hub's welcome says it holds 7 pieces of a thread not made here.
        store.ack(&a.thread, 7).unwrap();
        store.ack(&a.thread, 3).unwrap();
        store.add_thread(&a).unwrap();
        assert_eq!(acked(&store, &a.thread), 7);
        let kept = store.thread(&a.thread).unwrap().unwrap();
        let state: crate::entries::MergeState = serde_json::from_str(&kept.merge).unwrap();
        assert_eq!((state.seq, state.block), (7, 7));
        let mut merge = crate::entries::Merge::new(a.thread.clone(), None, state, HashSet::new());
        merge.external_entry("consult:c1", false, pill_proto::transcript::EntryBody::Text { text: "after".into() }, 10);
        let batch = merge.take().unwrap();
        let first = batch.pieces.first().unwrap();
        assert_eq!(first.seq, 8, "the first piece follows the hub's last");
        assert!(first.block > 7, "and so does its block");
        // Made again here, it is left as it is.
        store.ack(&a.thread, 9).unwrap();
        store.add_thread(&a).unwrap();
        assert_eq!(serde_json::from_str::<crate::entries::MergeState>(&store.thread(&a.thread).unwrap().unwrap().merge).unwrap().seq, 7);
        // A thread the hub holds nothing of starts at the start.
        let b = row(&mut ids);
        store.add_thread(&b).unwrap();
        assert_eq!((acked(&store, &b.thread), store.thread(&b.thread).unwrap().unwrap().merge.as_str()), (0, "{}"));
        drop(store);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn pieces_stay_until_acknowledged_and_keep_their_order() {
        let (store, dir) = store();
        let mut ids = IdGen::new();
        let (a, b) = (row(&mut ids), row(&mut ids));
        store.add_thread(&a).unwrap();
        store.add_thread(&b).unwrap();
        store.append(&a.thread, &[(1, 0, "a1".into()), (2, 0, "a2".into())], &[], &[], &[], "{}").unwrap();
        store.append(&b.thread, &[(1, 0, "b1".into())], &[], &[], &[], "{}").unwrap();
        store.append(&a.thread, &[(3, 7, "a3".into())], &["m".into()], &["m".into()], &[], r#"{"seq":3}"#).unwrap();

        let all: Vec<String> = store.kept_after(0, 100).unwrap().into_iter().map(|(_, _, f)| f).collect();
        assert_eq!(all, ["a1", "a2", "b1", "a3"]);

        store.ack(&a.thread, 2).unwrap();
        let left: Vec<String> = store.kept_after(0, 100).unwrap().into_iter().map(|(_, _, f)| f).collect();
        assert_eq!(left, ["b1", "a3"]);
        assert_eq!(store.kept().unwrap(), 2);
        assert_eq!(acked(&store, &a.thread), 2);
        assert_eq!(store.thread(&a.thread).unwrap().unwrap().merge, r#"{"seq":3}"#);
        assert!(store.seen(&a.thread).unwrap().contains("m"));

        // An acknowledgement that arrives twice, or late, changes nothing.
        store.ack(&a.thread, 1).unwrap();
        assert_eq!(acked(&store, &a.thread), 2);
        // A piece appended twice is kept once.
        store.append(&a.thread, &[(3, 0, "a3 again".into())], &[], &[], &[], "{}").unwrap();
        assert_eq!(store.kept().unwrap(), 2);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn everything_is_there_after_the_file_is_opened_again() {
        let (store, dir) = store();
        let mut ids = IdGen::new();
        let a = row(&mut ids);
        store.add_thread(&a).unwrap();
        store.append(&a.thread, &[(1, 0, "a1".into())], &["m1".into()], &["m1".into()], &[], r#"{"seq":1}"#).unwrap();
        assert!(matches!(store.take("f1", "{}", 1).unwrap(), Inbox::New));
        drop(store);

        let store = Store::open(&dir.join("node.sqlite3")).unwrap();
        assert_eq!(store.kept_after(0, 10).unwrap().len(), 1);
        assert_eq!(store.threads().unwrap().len(), 1);
        assert!(matches!(store.take("f1", "{}", 2).unwrap(), Inbox::Unfinished));
        store.finish("f1", false, Some("why")).unwrap();
        match store.take("f1", "{}", 3).unwrap() {
            Inbox::Done { ok, error, rotated } => assert!(!ok && !rotated && error.as_deref() == Some("why")),
            _ => panic!("not done"),
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// M1: an Antigravity order carried out before (`harness:antigravity:
    /// latest`, done) does not stand for the one the hub sends a node whose
    /// build is too old (its id names the version the node has): that one
    /// is new, and is carried out.
    #[test]
    fn a_harness_order_for_an_old_build_is_not_one_done_before() {
        let (store, dir) = store();
        assert!(matches!(store.take("harness:antigravity:latest", "{}", 1).unwrap(), Inbox::New));
        store.finish("harness:antigravity:latest", true, None).unwrap();
        assert!(matches!(store.take("harness:antigravity:latest", "{}", 2).unwrap(), Inbox::Done { ok: true, .. }));
        assert!(matches!(store.take("harness:antigravity:latest:from:1.2.1", "{}", 3).unwrap(), Inbox::New));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_messages_tags_are_kept_and_a_file_from_before_them_gains_the_column() {
        let dir = std::env::temp_dir().join(format!("pill-node-store-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("node.sqlite3");
        // A file from before tags: its messages have no column for them.
        {
            let db = Connection::open(&path).unwrap();
            db.execute_batch("CREATE TABLE messages (thread TEXT NOT NULL, id TEXT NOT NULL, sender TEXT NOT NULL, text TEXT NOT NULL, arrived INTEGER NOT NULL DEFAULT 0, answered INTEGER NOT NULL DEFAULT 0, prompt TEXT NOT NULL DEFAULT '', steer INTEGER NOT NULL DEFAULT 0, model TEXT, PRIMARY KEY (thread, id));").unwrap();
            db.execute("INSERT INTO messages (thread, id, sender, text) VALUES ('thr_01ARZ3NDEKTSV4RRFFQ69G5FAV', 'old', '{}', 'Before tags')", []).unwrap();
        }
        let store = Store::open(&path).unwrap();
        let thread: ThreadId = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap();
        assert_eq!(store.message(&thread, "old").unwrap().unwrap().mentions, "[]");
        let tags = r#"[{"kind":"model","model":"Opus","harness":"claude"}]"#;
        let message = MessageRow { id: "new".into(), sender: "{}".into(), text: "Ask @Opus".into(), prompt: "[Tagged in this message]\n\nAsk @Opus".into(), words: None, steer: false, model: None, mentions: tags.into(), ephemeral: None, files: "[]".into(), via: None, in_app: false, attachments: Vec::new(), via_from: None, sender_name: None, silent: false, attached: None, turn_id: None };
        store.add_message(&thread, &message).unwrap();
        let back = store.message(&thread, "new").unwrap().unwrap();
        assert_eq!((back.text.as_str(), back.mentions.as_str()), ("Ask @Opus", tags));
        assert!(back.prompt.starts_with("[Tagged in this message]"));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A file from before steers said whether they last gains the column;
    /// its steers read as not saying, and what a steer says is kept,
    /// through `steers_not_arrived` too.
    #[test]
    fn whether_a_steer_lasts_is_kept_and_a_file_from_before_gains_the_column() {
        let dir = std::env::temp_dir().join(format!("pill-node-store-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("node.sqlite3");
        // The messages table as a node from before B67 left it.
        {
            let db = Connection::open(&path).unwrap();
            db.execute_batch("CREATE TABLE messages (thread TEXT NOT NULL, id TEXT NOT NULL, sender TEXT NOT NULL, text TEXT NOT NULL, arrived INTEGER NOT NULL DEFAULT 0, answered INTEGER NOT NULL DEFAULT 0, prompt TEXT NOT NULL DEFAULT '', steer INTEGER NOT NULL DEFAULT 0, model TEXT, mentions TEXT NOT NULL DEFAULT '[]', again INTEGER NOT NULL DEFAULT 0, PRIMARY KEY (thread, id));").unwrap();
            db.execute("INSERT INTO messages (thread, id, sender, text, steer) VALUES ('thr_01ARZ3NDEKTSV4RRFFQ69G5FAV', 'old', '{}', 'Before', 1)", []).unwrap();
        }
        let store = Store::open(&path).unwrap();
        // Opened twice: the column is added once.
        drop(store);
        let store = Store::open(&path).unwrap();
        let thread: ThreadId = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap();
        assert_eq!(store.message(&thread, "old").unwrap().unwrap().ephemeral, None);
        for (id, ephemeral) in [("durable", Some(false)), ("reminder", Some(true))] {
            let message = MessageRow { id: id.into(), sender: "{}".into(), text: id.into(), prompt: id.into(), words: None, steer: true, model: None, mentions: "[]".into(), ephemeral, files: "[]".into(), via: None, in_app: false, attachments: Vec::new(), via_from: None, sender_name: None, silent: false, attached: None, turn_id: None };
            store.add_message(&thread, &message).unwrap();
            assert_eq!(store.message(&thread, id).unwrap().unwrap().ephemeral, ephemeral);
        }
        let waiting: Vec<(String, Option<bool>)> = store.steers_not_arrived(&thread).unwrap().into_iter().map(|m| (m.id, m.ephemeral)).collect();
        assert_eq!(waiting, [("old".into(), None), ("durable".into(), Some(false)), ("reminder".into(), Some(true))]);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Where a message came from (its channel, or the app) is kept as the
    /// hub said, and a file from before that was kept gains the columns: its
    /// messages read as from no channel and not from the app.
    #[test]
    fn where_a_message_came_from_is_kept_and_a_file_from_before_gains_the_columns() {
        let dir = std::env::temp_dir().join(format!("pill-node-store-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("node.sqlite3");
        {
            let db = Connection::open(&path).unwrap();
            db.execute_batch("CREATE TABLE messages (thread TEXT NOT NULL, id TEXT NOT NULL, sender TEXT NOT NULL, text TEXT NOT NULL, arrived INTEGER NOT NULL DEFAULT 0, answered INTEGER NOT NULL DEFAULT 0, prompt TEXT NOT NULL DEFAULT '', steer INTEGER NOT NULL DEFAULT 0, model TEXT, mentions TEXT NOT NULL DEFAULT '[]', again INTEGER NOT NULL DEFAULT 0, ephemeral INTEGER, PRIMARY KEY (thread, id));").unwrap();
            db.execute("INSERT INTO messages (thread, id, sender, text) VALUES ('thr_01ARZ3NDEKTSV4RRFFQ69G5FAV', 'old', '{}', 'Before')", []).unwrap();
        }
        drop(Store::open(&path).unwrap());
        let store = Store::open(&path).unwrap();
        let thread: ThreadId = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap();
        let old = store.message(&thread, "old").unwrap().unwrap();
        assert_eq!((old.via, old.in_app), (None, false));
        let row = |id: &str, via: Option<&str>, in_app: bool| MessageRow { id: id.into(), sender: "{}".into(), text: id.into(), prompt: id.into(), words: None, steer: false, model: None, mentions: "[]".into(), ephemeral: None, files: "[]".into(), via: via.map(str::to_owned), in_app, attachments: Vec::new(), via_from: None, sender_name: None, silent: false, attached: None, turn_id: None };
        store.add_message(&thread, &row("texted", Some("iMessage"), false)).unwrap();
        store.add_message(&thread, &row("typed", None, true)).unwrap();
        let texted = store.message(&thread, "texted").unwrap().unwrap();
        assert_eq!((texted.via.as_deref(), texted.in_app), (Some("iMessage"), false));
        let typed = store.message(&thread, "typed").unwrap().unwrap();
        assert_eq!((typed.via, typed.in_app), (None, true));
        let waiting: Vec<(String, Option<String>, bool)> = store.turns_not_ended(&thread).unwrap().into_iter().map(|m| (m.id, m.via, m.in_app)).collect();
        assert_eq!(waiting, [("old".into(), None, false), ("texted".into(), Some("iMessage".into()), false), ("typed".into(), None, true)]);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Who of a group wrote a message and the name its line showed for
    /// them are kept, read back by every read of the hub's messages; a file
    /// from before (no `via_from` or `sender_name`) gains both columns, its
    /// rows none, and opens again with nothing more to add.
    #[test]
    fn a_group_senders_address_and_name_are_kept_and_a_file_from_before_gains_the_columns() {
        let dir = std::env::temp_dir().join(format!("pill-node-store-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("node.sqlite3");
        {
            let db = Connection::open(&path).unwrap();
            db.execute_batch("CREATE TABLE messages (thread TEXT NOT NULL, id TEXT NOT NULL, sender TEXT NOT NULL, text TEXT NOT NULL, arrived INTEGER NOT NULL DEFAULT 0, answered INTEGER NOT NULL DEFAULT 0, prompt TEXT NOT NULL DEFAULT '', steer INTEGER NOT NULL DEFAULT 0, model TEXT, mentions TEXT NOT NULL DEFAULT '[]', files TEXT NOT NULL DEFAULT '[]', again INTEGER NOT NULL DEFAULT 0, ephemeral INTEGER, via TEXT, in_app INTEGER NOT NULL DEFAULT 0, attachments TEXT NOT NULL DEFAULT '[]', PRIMARY KEY (thread, id));").unwrap();
            db.execute("INSERT INTO messages (thread, id, sender, text, via) VALUES ('thr_01ARZ3NDEKTSV4RRFFQ69G5FAV', 'old', '{}', 'Before', 'iMessage')", []).unwrap();
        }
        drop(Store::open(&path).unwrap());
        let store = Store::open(&path).unwrap();
        let columns: Vec<String> = {
            let db = store.db();
            let mut statement = db.prepare("SELECT name FROM pragma_table_info('messages')").unwrap();
            statement.query_map([], |row| row.get(0)).unwrap().collect::<Result<_, _>>().unwrap()
        };
        assert_eq!(columns.iter().filter(|c| *c == "via_from" || *c == "sender_name").count(), 2, "{columns:?}");
        let thread: ThreadId = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap();
        let old = store.message(&thread, "old").unwrap().unwrap();
        assert_eq!((old.via.as_deref(), old.via_from, old.sender_name), (Some("iMessage"), None, None));
        let from = serde_json::to_string(&pill_proto::ChannelAddress { kind: "phone".into(), address: "+15550199".into() }).unwrap();
        let row = |id: &str, steer: bool, via_from: Option<String>, sender_name: Option<&str>| MessageRow { id: id.into(), sender: "{}".into(), text: id.into(), prompt: id.into(), words: None, steer, model: None, mentions: "[]".into(), ephemeral: None, files: "[]".into(), via: Some("iMessage".into()), in_app: false, attachments: Vec::new(), via_from, sender_name: sender_name.map(str::to_owned), silent: false, attached: None, turn_id: None };
        store.add_message(&thread, &row("named", false, Some(from.clone()), Some("~Maya"))).unwrap();
        store.add_message(&thread, &row("nameless", false, Some(from.clone()), None)).unwrap();
        store.add_message(&thread, &row("steered", true, Some(from.clone()), Some("Maya"))).unwrap();
        let named = store.message(&thread, "named").unwrap().unwrap();
        assert_eq!((named.via_from.as_deref(), named.sender_name.as_deref()), (Some(from.as_str()), Some("~Maya")));
        let nameless = store.message(&thread, "nameless").unwrap().unwrap();
        assert_eq!((nameless.via_from.as_deref(), nameless.sender_name), (Some(from.as_str()), None));
        let waiting: Vec<(String, Option<String>)> = store.turns_not_ended(&thread).unwrap().into_iter().map(|m| (m.id, m.sender_name)).collect();
        assert_eq!(waiting, [("old".into(), None), ("named".into(), Some("~Maya".into())), ("nameless".into(), None)]);
        let steers: Vec<(String, Option<String>, Option<String>)> = store.steers_not_arrived(&thread).unwrap().into_iter().map(|m| (m.id, m.via_from, m.sender_name)).collect();
        assert_eq!(steers, [("steered".into(), Some(from), Some("Maya".into()))]);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A hub-initiated compaction's message is kept silent, read back so by
    /// every read of the hub's messages; a file from before gains the column,
    /// its rows none silent.
    #[test]
    fn a_silent_message_is_kept_silent_and_a_file_from_before_gains_the_column() {
        let dir = std::env::temp_dir().join(format!("pill-node-store-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("node.sqlite3");
        {
            let db = Connection::open(&path).unwrap();
            db.execute_batch("CREATE TABLE messages (thread TEXT NOT NULL, id TEXT NOT NULL, sender TEXT NOT NULL, text TEXT NOT NULL, arrived INTEGER NOT NULL DEFAULT 0, answered INTEGER NOT NULL DEFAULT 0, prompt TEXT NOT NULL DEFAULT '', steer INTEGER NOT NULL DEFAULT 0, model TEXT, mentions TEXT NOT NULL DEFAULT '[]', files TEXT NOT NULL DEFAULT '[]', again INTEGER NOT NULL DEFAULT 0, ephemeral INTEGER, via TEXT, in_app INTEGER NOT NULL DEFAULT 0, attachments TEXT NOT NULL DEFAULT '[]', via_from TEXT, sender_name TEXT, PRIMARY KEY (thread, id));").unwrap();
            db.execute("INSERT INTO messages (thread, id, sender, text) VALUES ('thr_01ARZ3NDEKTSV4RRFFQ69G5FAV', 'old', '{}', 'Before')", []).unwrap();
        }
        drop(Store::open(&path).unwrap());
        let store = Store::open(&path).unwrap();
        let thread: ThreadId = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap();
        assert!(!store.message(&thread, "old").unwrap().unwrap().silent, "none kept before was silent");
        let row = |id: &str, silent: bool| MessageRow { id: id.into(), sender: "{}".into(), text: "/compact".into(), prompt: "/compact".into(), words: None, steer: false, model: None, mentions: "[]".into(), ephemeral: None, files: "[]".into(), via: None, in_app: false, attachments: Vec::new(), via_from: None, sender_name: None, silent, attached: None, turn_id: None };
        store.add_message(&thread, &row("compact", true)).unwrap();
        store.add_message(&thread, &row("said", false)).unwrap();
        assert!(store.message(&thread, "compact").unwrap().unwrap().silent);
        assert!(!store.message(&thread, "said").unwrap().unwrap().silent);
        let waiting: Vec<(String, bool)> = store.turns_not_ended(&thread).unwrap().into_iter().map(|m| (m.id, m.silent)).collect();
        assert_eq!(waiting, [("old".into(), false), ("compact".into(), true), ("said".into(), false)]);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Whether `thread.send_attached` wrote a message is kept three ways
    /// (`NULL`, `0`, `1`) through every read of the hub's messages, steers
    /// put back too; a file from before gains the column, its rows `NULL`:
    /// never `false`, so the app reads them by their sender, as before.
    #[test]
    fn whether_a_message_was_sent_attached_is_kept_three_ways_and_a_file_from_before_gains_the_column() {
        let dir = std::env::temp_dir().join(format!("pill-node-store-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("node.sqlite3");
        {
            let db = Connection::open(&path).unwrap();
            db.execute_batch("CREATE TABLE messages (thread TEXT NOT NULL, id TEXT NOT NULL, sender TEXT NOT NULL, text TEXT NOT NULL, arrived INTEGER NOT NULL DEFAULT 0, answered INTEGER NOT NULL DEFAULT 0, prompt TEXT NOT NULL DEFAULT '', steer INTEGER NOT NULL DEFAULT 0, model TEXT, mentions TEXT NOT NULL DEFAULT '[]', files TEXT NOT NULL DEFAULT '[]', again INTEGER NOT NULL DEFAULT 0, ephemeral INTEGER, via TEXT, in_app INTEGER NOT NULL DEFAULT 0, attachments TEXT NOT NULL DEFAULT '[]', via_from TEXT, sender_name TEXT, silent INTEGER NOT NULL DEFAULT 0, PRIMARY KEY (thread, id));").unwrap();
            db.execute("INSERT INTO messages (thread, id, sender, text) VALUES ('thr_01ARZ3NDEKTSV4RRFFQ69G5FAV', 'old', '{}', 'Before')", []).unwrap();
        }
        drop(Store::open(&path).unwrap());
        let store = Store::open(&path).unwrap();
        let thread: ThreadId = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap();
        assert_eq!(store.message(&thread, "old").unwrap().unwrap().attached, None, "one kept before says nothing");
        let row = |id: &str, steer: bool, attached: Option<bool>| MessageRow { id: id.into(), sender: "{}".into(), text: id.into(), prompt: id.into(), words: None, steer, model: None, mentions: "[]".into(), ephemeral: None, files: "[]".into(), via: None, in_app: false, attachments: Vec::new(), via_from: None, sender_name: None, silent: false, attached, turn_id: None };
        store.add_message(&thread, &row("yes", false, Some(true))).unwrap();
        store.add_message(&thread, &row("no", false, Some(false))).unwrap();
        store.add_message(&thread, &row("unsaid", false, None)).unwrap();
        store.add_message(&thread, &row("steer-yes", true, Some(true))).unwrap();
        store.add_message(&thread, &row("steer-no", true, Some(false))).unwrap();
        for (id, said) in [("yes", Some(true)), ("no", Some(false)), ("unsaid", None)] {
            assert_eq!(store.message(&thread, id).unwrap().unwrap().attached, said, "{id}");
        }
        let waiting: Vec<(String, Option<bool>)> = store.turns_not_ended(&thread).unwrap().into_iter().map(|m| (m.id, m.attached)).collect();
        assert_eq!(waiting, [("old".into(), None), ("yes".into(), Some(true)), ("no".into(), Some(false)), ("unsaid".into(), None)]);
        let steers: Vec<(String, Option<bool>)> = store.steers_not_arrived(&thread).unwrap().into_iter().map(|m| (m.id, m.attached)).collect();
        assert_eq!(steers, [("steer-yes".into(), Some(true)), ("steer-no".into(), Some(false))]);
        let back: Vec<(String, Option<bool>, bool)> = store.steers_to_put_back(&thread).unwrap().into_iter().map(|(m, untaken)| (m.id, m.attached, untaken)).collect();
        assert_eq!(back, [("steer-yes".into(), Some(true), false), ("steer-no".into(), Some(false), false)]);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A node from before the column ran on the file since, and the hub asked
    /// it for messages in newer turns: it leaves the name of the turn before,
    /// whether it writes the row (a turn that ended, run again) or not (one
    /// not ended yet). Opened again by this one, each names the turn it was
    /// last asked for in, never the one before.
    #[test]
    fn a_turn_an_older_node_was_asked_for_since_is_the_one_its_message_names() {
        let dir = std::env::temp_dir().join(format!("pill-node-store-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("node.sqlite3");
        let thread: ThreadId = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap();
        let mut ids = IdGen::new();
        let elsewhere: ThreadId = ids.id(1);
        let [first, second, third]: [TurnId; 3] = std::array::from_fn(|n| ids.id(1 + n as i64));
        let store = Store::open(&path).unwrap();
        let asked = |store: &Store, thread: &ThreadId, turn: &str, message: &str, ok: Option<bool>| {
            let id = format!("turn:{thread}:{turn}:{message}");
            assert!(matches!(store.take(&id, "{}", 1).unwrap(), Inbox::New));
            if let Some(ok) = ok {
                store.finish(&id, ok, None).unwrap();
            }
        };
        let messages = ["again", "running", "unfinished", "twice", "refused", "alone", "late", "unnamed"];
        for id in messages {
            let turn_id = (id != "unnamed").then(|| first.clone());
            store.add_message(&thread, &MessageRow { id: id.into(), sender: "{}".into(), text: id.into(), prompt: id.into(), words: None, steer: false, model: None, mentions: "[]".into(), ephemeral: None, files: "[]".into(), via: None, in_app: false, attachments: Vec::new(), via_from: None, sender_name: None, silent: false, attached: None, turn_id }).unwrap();
            asked(&store, &thread, first.as_str(), id, Some(true));
        }
        let answered = ["again".to_owned(), "late".to_owned()];
        store.append(&thread, &[], &answered, &answered[..1], &answered, "{}").unwrap();

        // As the older node does: its own words for a turn asked for again.
        store.db().execute("UPDATE messages SET answered = 0, again = 0 WHERE thread = ?1 AND id = 'again' AND steer = 0", [thread.as_str()]).unwrap();
        for (id, ok) in [("again", Some(true)), ("running", Some(true)), ("unfinished", None), ("refused", Some(false)), ("late", Some(true)), ("unnamed", Some(true))] {
            asked(&store, &thread, second.as_str(), id, ok);
        }
        // The newest it was asked for in, in whatever order they are read.
        asked(&store, &thread, third.as_str(), "twice", Some(true));
        asked(&store, &thread, second.as_str(), "twice", Some(true));
        // Another thread's, another message's, and one of no turn: not its.
        asked(&store, &elsewhere, third.as_str(), "alone", Some(true));
        asked(&store, &thread, third.as_str(), "alone:more", Some(true));
        asked(&store, &thread, "", "alone", Some(true));
        let of = |store: &Store| messages.map(|id| store.message(&thread, id).unwrap().unwrap().turn_id);
        assert_eq!(of(&store)[0], Some(first.clone()), "the premise: left with the turn before");
        drop(store);

        let store = Store::open(&path).unwrap();
        let named = |turn: &TurnId| Some(turn.clone());
        // A refused start asked for nothing that runs; one that names none
        // may be any turn's, as an older node's.
        let now = [named(&second), named(&second), named(&second), named(&third), named(&first), named(&first), named(&second), None];
        assert_eq!(of(&store), now);
        assert!(!store.turns_not_ended(&thread).unwrap().iter().any(|message| message.id == "again" && message.turn_id == Some(first.clone())));
        drop(store);
        assert_eq!(of(&Store::open(&path).unwrap()), now, "opened once more, nothing moves");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Several messages of one thread wait, asked for since in turns of their
    /// own, in whatever order: each is named by its own newest, never by
    /// another's of its thread or of another thread, and only those whose name
    /// is read again. A second start changes nothing.
    #[test]
    fn every_open_message_of_a_thread_is_named_by_its_own_newest_turn() {
        let (store, dir) = store();
        let mut ids = IdGen::new();
        let (a, b): (ThreadId, ThreadId) = (ids.id(1), ids.id(2));
        let turns: [TurnId; 5] = std::array::from_fn(|n| ids.id(10 + n as i64));
        for thread in [&a, &b] {
            for id in ["m1", "m2", "m3", "over"] {
                store.add_message(thread, &MessageRow { turn_id: Some(turns[0].clone()), ..message(id, false) }).unwrap();
            }
            let over = ["over".to_owned()];
            store.append(thread, &[], &over, &over, &over, "{}").unwrap();
        }
        for (thread, turn, id) in [(&a, 3, "m2"), (&a, 1, "m1"), (&a, 1, "m2"), (&a, 4, "over"), (&b, 2, "m1"), (&b, 4, "m3"), (&b, 3, "m3")] {
            let id = format!("turn:{thread}:{}:{id}", turns[turn]);
            assert!(matches!(store.take(&id, "{}", 1).unwrap(), Inbox::New));
            store.finish(&id, true, None).unwrap();
        }
        assert_eq!(name_turns_as_last_asked(&store.db()).unwrap(), 4);
        let named = |thread: &ThreadId| ["m1", "m2", "m3", "over"].map(|id| store.message(thread, id).unwrap().unwrap().turn_id.and_then(|turn| turns.iter().position(|known| *known == turn)));
        assert_eq!(named(&a), [Some(1), Some(3), Some(0), Some(0)]);
        assert_eq!(named(&b), [Some(2), Some(0), Some(4), Some(0)]);
        assert_eq!(name_turns_as_last_asked(&store.db()).unwrap(), 0, "nothing more to name");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The messages whose turns are open are found by their index at every
    /// start and hello, never by walking every message kept, and still in
    /// the order they came. A file from before gains it.
    #[test]
    fn open_turns_are_found_by_their_index() {
        let dir = std::env::temp_dir().join(format!("pill-node-store-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("node.sqlite3");
        drop(Store::open(&path).unwrap());
        Connection::open(&path).unwrap().execute_batch("DROP INDEX idx_messages_turns_open").unwrap();
        let store = Store::open(&path).unwrap();
        for sql in [TURNS_NAMED_AND_OPEN, TURNS_NOT_ENDED_ANYWHERE] {
            let db = store.db();
            let mut statement = db.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
            let plan: Vec<String> = statement.query_map([], |row| row.get::<_, String>(3)).unwrap().collect::<Result<_, _>>().unwrap();
            assert!(plan.iter().any(|step| step.contains("idx_messages_turns_open")), "{sql}: {plan:?}");
        }
        let mut ids = IdGen::new();
        let (a, b): (ThreadId, ThreadId) = (ids.id(1), ids.id(2));
        for (thread, id, steer) in [(&b, "m1", false), (&a, "m2", false), (&b, "s1", true), (&b, "over", false), (&b, "m3", false), (&a, "m4", false)] {
            store.add_message(thread, &message(id, steer)).unwrap();
        }
        store.append(&b, &[], &[], &[], &["over".to_owned()], "{}").unwrap();
        let open: Vec<(ThreadId, String)> = store.turns_not_ended_anywhere().unwrap();
        assert_eq!(open, [(b.clone(), "m1".to_owned()), (a.clone(), "m2".into()), (b, "m3".into()), (a, "m4".into())]);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The record's turn a message starts is kept with it through every read,
    /// is the one it was last asked for in, and is none for one from before.
    #[test]
    fn a_message_keeps_the_records_turn_it_was_last_asked_for_in() {
        let dir = std::env::temp_dir().join(format!("pill-node-store-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("node.sqlite3");
        let thread: ThreadId = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap();
        {
            drop(Store::open(&path).unwrap());
            let db = Connection::open(&path).unwrap();
            db.execute_batch("ALTER TABLE messages DROP COLUMN turn_id").unwrap();
            db.execute("INSERT INTO messages (thread, id, sender, text) VALUES (?1, 'old', '{}', 'Before')", [thread.as_str()]).unwrap();
        }
        drop(Store::open(&path).unwrap());
        let store = Store::open(&path).unwrap();
        let mut ids = IdGen::new();
        let (first, second): (TurnId, TurnId) = (ids.id(1), ids.id(2));
        let row = |id: &str, steer: bool, turn_id: Option<TurnId>| MessageRow { id: id.into(), sender: "{}".into(), text: id.into(), prompt: id.into(), words: None, steer, model: None, mentions: "[]".into(), ephemeral: None, files: "[]".into(), via: None, in_app: false, attachments: Vec::new(), via_from: None, sender_name: None, silent: false, attached: None, turn_id };
        store.add_message(&thread, &row("m1", false, Some(first.clone()))).unwrap();
        store.add_message(&thread, &row("s1", true, None)).unwrap();
        store.note_untaken(&thread, "s1", "s1").unwrap();
        let of = |id: &str| store.message(&thread, id).unwrap().unwrap().turn_id;
        assert_eq!((of("old"), of("m1")), (None, Some(first.clone())));
        let waiting: Vec<_> = store.turns_not_ended(&thread).unwrap().into_iter().map(|m| (m.id, m.turn_id)).collect();
        assert_eq!(waiting, [("old".to_owned(), None), ("m1".to_owned(), Some(first))]);
        let back: Vec<_> = store.steers_to_put_back(&thread).unwrap().into_iter().map(|(m, untaken)| (m.id, m.turn_id, untaken)).collect();
        assert_eq!(back, [("s1".to_owned(), None, true)]);

        store.run_refused(&thread, "m1").unwrap();
        store.turn_asked_again(&thread, "m1", Some(&second)).unwrap();
        assert_eq!(of("m1"), Some(second.clone()));
        assert!(!store.message_answered(&thread, "m1").unwrap());
        // Its turn alone, not whether it may run again.
        store.turn_cut(&thread, "m1").unwrap();
        store.set_message_turn(&thread, "m1", None).unwrap();
        assert_eq!(of("m1"), None);
        assert!(store.may_run_again(&thread, "m1").unwrap());
        store.set_message_turn(&thread, "s1", Some(&second)).unwrap();
        assert_eq!(of("s1"), None, "a steer starts none");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A steer the node put in the list before the engine showed it is seen
    /// but not arrived: a restart still finds it and gives it again. Once
    /// the transcript shows it, it has arrived.
    #[test]
    fn a_steer_seen_early_has_not_arrived_until_the_transcript_shows_it() {
        let (store, dir) = store();
        let mut ids = IdGen::new();
        let a = row(&mut ids);
        store.add_thread(&a).unwrap();
        let message = MessageRow { id: "s1".into(), sender: "{}".into(), text: "steer".into(), prompt: "steer".into(), words: None, steer: true, model: None, mentions: "[]".into(), ephemeral: None, files: "[]".into(), via: None, in_app: false, attachments: Vec::new(), via_from: None, sender_name: None, silent: false, attached: None, turn_id: None };
        store.add_message(&a.thread, &message).unwrap();
        store.append(&a.thread, &[(1, 0, "s1 piece".into())], &["s1".into()], &[], &[], r#"{"seq":1,"early_steers":["s1"]}"#).unwrap();
        assert!(store.seen(&a.thread).unwrap().contains("s1"));
        let waiting: Vec<String> = store.steers_not_arrived(&a.thread).unwrap().into_iter().map(|m| m.id).collect();
        assert_eq!(waiting, ["s1"], "seen in the list, not yet arrived in the engine");
        store.append(&a.thread, &[], &[], &["s1".into()], &[], r#"{"seq":1}"#).unwrap();
        assert!(store.steers_not_arrived(&a.thread).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A steer given past an action is in the engine's transcript as it is
    /// given, so it arrives (its prompt blanked) before the agent takes it.
    /// Kept as untaken, a start of the node still puts it back, with the
    /// prompt it was given with, in its place among the steers that never
    /// arrived; once taken (or given again), it is put back no more. A
    /// removed thread's go with it.
    #[test]
    fn a_steer_given_past_an_action_is_put_back_until_it_is_taken() {
        let (store, dir) = store();
        let mut ids = IdGen::new();
        let a = row(&mut ids);
        store.add_thread(&a).unwrap();
        for id in ["past", "late", "other"] {
            store.add_message(&a.thread, &message(id, true)).unwrap();
        }
        store.note_untaken(&a.thread, "past", "the opening, then the text of past").unwrap();
        // The transcript shows the one given past the action, and the other.
        store.append(&a.thread, &[], &["past".into(), "other".into()], &["past".into(), "other".into()], &[], r#"{"seq":1}"#).unwrap();
        assert_eq!(prompt_of(&store, &a.thread, "past"), "", "arrived: its row's prompt is blanked");
        assert!(store.steers_not_arrived(&a.thread).unwrap().iter().all(|m| m.id != "past"));
        let back: Vec<(String, String, bool)> = store.steers_to_put_back(&a.thread).unwrap().into_iter().map(|(m, untaken)| (m.id, m.prompt, untaken)).collect();
        assert_eq!(
            back,
            [("past".into(), "the opening, then the text of past".into(), true), ("late".into(), "the opening, then the text of late".into(), false)],
            "the untaken one with its prompt, in its place; the arrived other not"
        );
        let whole = store.steers_to_put_back(&a.thread).unwrap().remove(0).0;
        assert_eq!((whole.via.as_deref(), whole.sender_name.as_deref(), whole.steer), (Some("iMessage"), Some("Maya"), true), "the rest of its row");
        store.forget_untaken(&a.thread, "past").unwrap();
        let back: Vec<String> = store.steers_to_put_back(&a.thread).unwrap().into_iter().map(|(m, _)| m.id).collect();
        assert_eq!(back, ["late"], "taken: put back no more");
        store.note_untaken(&a.thread, "past", "again").unwrap();
        store.forget_all_untaken(&a.thread).unwrap();
        assert_eq!(store.steers_to_put_back(&a.thread).unwrap().len(), 1);
        store.note_untaken(&a.thread, "past", "again").unwrap();
        store.forget_thread(&a.thread).unwrap();
        let left: i64 = store.db().query_row("SELECT COUNT(*) FROM untaken_steers", [], |row| row.get(0)).unwrap();
        assert_eq!(left, 0, "a removed thread's go with it");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A message's native files are kept with it, for a turn or a steer
    /// given again after a restart; a file from before the column gains it,
    /// its messages with none.
    #[test]
    fn a_messages_native_files_are_kept_and_a_file_from_before_gains_the_column() {
        let dir = std::env::temp_dir().join(format!("pill-node-store-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("node.sqlite3");
        // The messages table as a node from before native files left it.
        {
            let db = Connection::open(&path).unwrap();
            db.execute_batch("CREATE TABLE messages (thread TEXT NOT NULL, id TEXT NOT NULL, sender TEXT NOT NULL, text TEXT NOT NULL, arrived INTEGER NOT NULL DEFAULT 0, answered INTEGER NOT NULL DEFAULT 0, prompt TEXT NOT NULL DEFAULT '', steer INTEGER NOT NULL DEFAULT 0, model TEXT, mentions TEXT NOT NULL DEFAULT '[]', again INTEGER NOT NULL DEFAULT 0, ephemeral INTEGER, PRIMARY KEY (thread, id));").unwrap();
            db.execute("INSERT INTO messages (thread, id, sender, text, steer) VALUES ('thr_01ARZ3NDEKTSV4RRFFQ69G5FAV', 'old', '{}', 'Before', 1)", []).unwrap();
        }
        let store = Store::open(&path).unwrap();
        drop(store);
        let store = Store::open(&path).unwrap();
        let thread: ThreadId = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap();
        assert!(store.message(&thread, "old").unwrap().unwrap().attachments.is_empty());
        let files = vec!["/n/staged/a.png".to_owned(), "/n/staged/b.jpg".to_owned()];
        for (id, steer) in [("turn", false), ("steer", true)] {
            let message = MessageRow { id: id.into(), sender: "{}".into(), text: id.into(), prompt: id.into(), words: None, steer, model: None, mentions: "[]".into(), ephemeral: None, files: "[]".into(), via: None, in_app: false, attachments: files.clone(), via_from: None, sender_name: None, silent: false, attached: None, turn_id: None };
            store.add_message(&thread, &message).unwrap();
            assert_eq!(store.message(&thread, id).unwrap().unwrap().attachments, files, "{id}");
        }
        let waiting: Vec<(String, Vec<String>)> = store.steers_not_arrived(&thread).unwrap().into_iter().map(|m| (m.id, m.attachments)).collect();
        assert_eq!(waiting, [("old".into(), Vec::new()), ("steer".into(), files.clone())]);
        // A garbled list reads as none: the paths still ride the prompt.
        store.db().execute("UPDATE messages SET attachments = 'not json' WHERE id = 'turn'", []).unwrap();
        assert!(store.message(&thread, "turn").unwrap().unwrap().attachments.is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    fn spec(name: &str) -> ToolSpec {
        ToolSpec { name: name.into(), description: format!("Does {name}."), input: serde_json::json!({"type": "object"}), ..ToolSpec::default() }
    }

    fn catalogs(store: &Store) -> i64 {
        store.db().query_row("SELECT COUNT(*) FROM tool_catalogs", [], |row| row.get(0)).unwrap()
    }

    /// A thread's list as a binary from before L4 reads it: the row alone.
    fn whole_row(store: &Store, thread: &ThreadId) -> Vec<ToolSpec> {
        let text: String = store.db().query_row("SELECT tools FROM threads WHERE thread = ?1", [thread.as_str()], |row| row.get(0)).unwrap();
        serde_json::from_str(&text).unwrap()
    }

    /// A node rolled back to a binary from before L4 after this one opened
    /// its file serves each thread's whole list from the row, as it always
    /// did; that binary then writes a thread a new list in the row alone,
    /// leaving the hash this one wrote; rolled forward again, this one
    /// serves the new list, never the one the stale hash names.
    #[test]
    fn a_rollback_and_a_roll_forward_serve_the_list_last_written() {
        let dir = std::env::temp_dir().join(format!("pill-node-rollback-{}", uuid::Uuid::new_v4()));
        let path = dir.join("node.sqlite3");
        let mut ids = IdGen::new();
        let (a, b, c) = (row(&mut ids), row(&mut ids), row(&mut ids));
        let first = vec![spec("look"), spec("post")];
        let by_ref = vec![spec("look")];
        let migrated = vec![spec("migrated")];
        {
            let store = Store::open(&path).unwrap();
            for thread in [&a, &b, &c] {
                store.add_thread(thread).unwrap();
            }
            store.set_tools(&a.thread, &first).unwrap();
            store.put_catalog(&tool_catalog_hash(&by_ref), &by_ref).unwrap();
            store.set_tools_ref(&b.thread, &tool_catalog_hash(&by_ref)).unwrap();
        }
        // c's list as a binary from before left it, not yet named.
        {
            let db = Connection::open(&path).unwrap();
            db.execute("UPDATE threads SET tools = ?2, tools_hash = NULL WHERE thread = ?1", params![c.thread.as_str(), serde_json::to_string(&migrated).unwrap()]).unwrap();
            db.execute("DELETE FROM meta WHERE key = 'tool_catalogs_v1'", []).unwrap();
        }
        Store::open(&path).unwrap().tidy();
        // The binary from before: `SELECT tools FROM threads`, nothing else.
        let before = |thread: &ThreadRow| -> Vec<ToolSpec> {
            let db = Connection::open(&path).unwrap();
            let text: String = db.query_row("SELECT tools FROM threads WHERE thread = ?1", [thread.thread.as_str()], |row| row.get(0)).unwrap();
            serde_json::from_str(&text).unwrap()
        };
        assert_eq!(before(&a), first);
        assert_eq!(before(&b), by_ref);
        assert_eq!(before(&c), migrated);
        // It takes a new list for a, as it writes one; and takes b's away.
        let newer = vec![spec("look"), spec("post"), spec("ask")];
        {
            let db = Connection::open(&path).unwrap();
            db.execute("UPDATE threads SET tools = ?2 WHERE thread = ?1", params![a.thread.as_str(), serde_json::to_string(&newer).unwrap()]).unwrap();
            db.execute("UPDATE threads SET tools = '[]' WHERE thread = ?1", params![b.thread.as_str()]).unwrap();
        }
        let store = Store::open(&path).unwrap();
        assert_eq!(store.tools(&a.thread).unwrap(), newer, "the list the binary from before wrote, not the stale hash's");
        assert!(store.tools(&b.thread).unwrap().is_empty());
        assert_eq!(store.tools(&c.thread).unwrap(), migrated);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Tidying a file can fail (a full disk, a bad page in an old frame):
    /// the file opens all the same and every thread keeps its list; a step
    /// that fails never keeps the other from running, and is done at the
    /// next start that can.
    #[test]
    fn a_tidy_step_that_fails_keeps_neither_the_node_nor_the_other_step_from_running() {
        let (store, dir) = store();
        let path = dir.join("node.sqlite3");
        let mut ids = IdGen::new();
        let a = row(&mut ids);
        store.add_thread(&a).unwrap();
        let tools = vec![spec("look")];
        store.set_tools(&a.thread, &tools).unwrap();
        store.take("done", "{\"frame\":\"tools\"}", 1).unwrap();
        store.put_catalog("orphan", &[spec("gone")]).unwrap();
        drop(store);
        // Blanking fails: no room to write a frame.
        {
            let db = Connection::open(&path).unwrap();
            db.execute_batch(
                "UPDATE inbox SET done = 1, ok = 1, frame = '{\"frame\":\"tools\"}' WHERE id = 'done';
                 DELETE FROM meta WHERE key = 'tool_catalogs_v1';
                 CREATE TRIGGER no_room BEFORE UPDATE OF frame ON inbox BEGIN SELECT RAISE(ABORT, 'database or disk is full'); END;",
            )
            .unwrap();
        }
        let store = Store::open(&path).unwrap();
        let tidied = store.tidy();
        assert_eq!(
            tidied,
            Tidied {
                blanked: None,
                forgotten: Some(1),
                prompts_blanked: Some(0)
            },
            "the lists are let go all the same"
        );
        assert!(!store.has_catalog("orphan").unwrap());
        assert_eq!(store.tools(&a.thread).unwrap(), tools);
        assert_eq!(store.meta("tool_catalogs_v1").unwrap(), None, "not marked done");
        drop(store);
        // Letting go fails; blanking, now that it can, runs all the same.
        {
            let db = Connection::open(&path).unwrap();
            db.execute_batch(
                "DROP TRIGGER no_room;
                 INSERT INTO tool_catalogs (hash, tools) VALUES ('orphan', '[]');
                 CREATE TRIGGER keep_lists BEFORE DELETE ON tool_catalogs BEGIN SELECT RAISE(ABORT, 'disk I/O error'); END;",
            )
            .unwrap();
        }
        let store = Store::open(&path).unwrap();
        assert_eq!(
            store.tidy(),
            Tidied {
                blanked: Some(1),
                forgotten: None,
                prompts_blanked: Some(0)
            }
        );
        assert_eq!(
            store.meta("tool_catalogs_v1").unwrap().as_deref(),
            Some("1")
        );
        let frame: String = store
            .db()
            .query_row("SELECT frame FROM inbox WHERE id = 'done'", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert!(frame.is_empty());
        assert!(store.has_catalog("orphan").unwrap());
        assert_eq!(store.tools(&a.thread).unwrap(), tools);
        drop(store);
        // And at the next start that can, the lists go too.
        Connection::open(&path)
            .unwrap()
            .execute_batch("DROP TRIGGER keep_lists")
            .unwrap();
        let store = Store::open(&path).unwrap();
        assert_eq!(
            store.tidy(),
            Tidied {
                blanked: Some(0),
                forgotten: Some(1),
                prompts_blanked: Some(0)
            }
        );
        assert!(!store.has_catalog("orphan").unwrap());
        assert_eq!(store.tools(&a.thread).unwrap(), tools);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// More done frames than one batch: every one is blanked, over more
    /// than one write, and a frame not yet done is kept whole.
    #[test]
    fn done_frames_over_more_than_one_batch_are_all_blanked() {
        let (store, dir) = store();
        let big = format!("{{\"frame\":\"tools\",\"pad\":\"{}\"}}", "x".repeat(256));
        let done = BLANK_BATCH as usize + 1;
        {
            let mut db = store.db();
            let tx = db.transaction().unwrap();
            for n in 0..done {
                tx.execute(
                    "INSERT INTO inbox (id, frame, done, ok, at) VALUES (?1, ?2, 1, 1, ?3)",
                    params![format!("o{n}"), big, n as i64],
                )
                .unwrap();
            }
            tx.execute(
                "INSERT INTO inbox (id, frame, at) VALUES ('open', ?1, ?2)",
                params![big, done as i64],
            )
            .unwrap();
            tx.execute("DELETE FROM meta WHERE key = 'tool_catalogs_v1'", [])
                .unwrap();
            tx.commit().unwrap();
        }
        assert_eq!(store.tidy().blanked, Some(done));
        let whole: i64 = store
            .db()
            .query_row(
                "SELECT COUNT(*) FROM inbox WHERE done = 1 AND octet_length(frame) > 0",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(whole, 0);
        assert_eq!(store.unfinished().unwrap(), [big]);
        for id in ["o0", "o511", "o512"] {
            assert!(
                matches!(
                    store.take(id, "{}", 1).unwrap(),
                    Inbox::Done { ok: true, .. }
                ),
                "{id}"
            );
        }
        // Once for each file.
        assert_eq!(store.tidy().blanked, Some(0));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// How long `Store::open` and then `Store::tidy` take on a file shaped
    /// like a busy node's: `PILL_BENCH_FRAMES` done frames (10,000) of
    /// `PILL_BENCH_FRAME_KB` KB (8) each, and `PILL_BENCH_THREADS` threads
    /// (500) whose whole lists (about 400 KB each) are 14 lists between
    /// them. Run by hand: `--run-ignored only --no-capture`.
    #[test]
    #[ignore = "a timing, run by hand"]
    fn bench_store_open_and_tidy_a_busy_nodes_file() {
        let knob = |name: &str, default: usize| std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(default);
        let (frames, frame_kb, threads) = (knob("PILL_BENCH_FRAMES", 10_000), knob("PILL_BENCH_FRAME_KB", 8), knob("PILL_BENCH_THREADS", 500));
        let dir = std::env::temp_dir().join(format!("pill-node-bench-{}", uuid::Uuid::new_v4()));
        let path = dir.join("node.sqlite3");
        let mut ids = IdGen::new();
        let lists: Vec<Vec<ToolSpec>> = (0..14)
            .map(|n| {
                (0..200)
                    .map(|t| ToolSpec {
                        name: format!("tool_{n}_{t}"),
                        description: "d".repeat(400),
                        input: serde_json::json!({"type": "object", "properties": {"text": {"type": "string", "description": "x".repeat(1500)}}}),
                        ..ToolSpec::default()
                    })
                    .collect()
            })
            .collect();
        let rows: Vec<ThreadRow> = (0..threads).map(|_| row(&mut ids)).collect();
        {
            let store = Store::open(&path).unwrap();
            for row in &rows {
                store.add_thread(row).unwrap();
            }
        }
        let list_bytes: usize;
        {
            let mut db = Connection::open(&path).unwrap();
            let tx = db.transaction().unwrap();
            let texts: Vec<String> = lists.iter().map(|list| serde_json::to_string(list).unwrap()).collect();
            list_bytes = texts[0].len();
            for (at, row) in rows.iter().enumerate() {
                tx.execute("UPDATE threads SET tools = ?2, tools_hash = NULL WHERE thread = ?1", params![row.thread.as_str(), texts[at % texts.len()]]).unwrap();
            }
            let pad = "p".repeat(frame_kb * 1024);
            for n in 0..frames {
                tx.execute("INSERT INTO inbox (id, frame, done, ok, at) VALUES (?1, ?2, 1, 1, ?3)", params![format!("o{n}"), format!("{{\"frame\":\"tools\",\"pad\":\"{pad}\"}}"), n as i64])
                    .unwrap();
            }
            tx.execute("DELETE FROM tool_catalogs", []).unwrap();
            tx.execute("DELETE FROM meta WHERE key = 'tool_catalogs_v1'", []).unwrap();
            tx.commit().unwrap();
            db.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)").unwrap();
        }
        let size = std::fs::metadata(&path).unwrap().len();
        let started = std::time::Instant::now();
        let store = Store::open(&path).unwrap();
        let opened = started.elapsed();
        let tidying = std::time::Instant::now();
        let tidied = store.tidy();
        let tidied_in = tidying.elapsed();
        let again = std::time::Instant::now();
        drop(Store::open(&path).unwrap());
        let reopened = again.elapsed();
        println!(
            "BENCH Store::open: {} ms, tidy: {} ms (reopen {} ms) | file {:.1} MB, {frames} done frames x {frame_kb} KB, {threads} threads x {:.0} KB lists, 14 distinct",
            opened.as_millis(),
            tidied_in.as_millis(),
            reopened.as_millis(),
            size as f64 / 1e6,
            list_bytes as f64 / 1024.0
        );
        assert_eq!(tidied.blanked, Some(frames));
        assert_eq!(store.tools(&rows[3].thread).unwrap(), lists[3]);
        assert_eq!(whole_row(&store, &rows[3].thread), lists[3]);
        let kept: i64 = store.db().query_row("SELECT COUNT(*) FROM inbox WHERE octet_length(frame) > 0", [], |row| row.get(0)).unwrap();
        assert_eq!(kept, 0);
        drop(store);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn threads_with_the_same_tools_share_one_list() {
        let (store, dir) = store();
        let mut ids = IdGen::new();
        let (a, b) = (row(&mut ids), row(&mut ids));
        store.add_thread(&a).unwrap();
        store.add_thread(&b).unwrap();
        let tools = vec![spec("look"), spec("post")];
        store.set_tools(&a.thread, &tools).unwrap();
        store.set_tools(&b.thread, &tools).unwrap();
        assert_eq!(catalogs(&store), 1);
        assert_eq!(store.tools(&a.thread).unwrap(), tools);
        assert_eq!(store.tools(&b.thread).unwrap(), tools);
        // The row names the list, and holds it whole for a binary from
        // before.
        assert_eq!(whole_row(&store, &a.thread), tools);
        // By hash: the list must be held first.
        let other = vec![spec("look")];
        let hash = tool_catalog_hash(&other);
        let err = store.set_tools_ref(&b.thread, &hash).unwrap_err().to_string();
        assert_eq!(err, format!("{TOOL_CATALOG_MISSING}{hash}"));
        assert_eq!(store.tools(&b.thread).unwrap(), tools, "unchanged");
        assert!(!store.has_catalog(&hash).unwrap());
        store.put_catalog(&hash, &other).unwrap();
        store.put_catalog(&hash, &other).unwrap();
        assert!(store.has_catalog(&hash).unwrap());
        store.set_tools_ref(&b.thread, &hash).unwrap();
        assert_eq!(store.tools(&b.thread).unwrap(), other);
        assert_eq!(whole_row(&store, &b.thread), other, "copied whole into the row");
        assert_eq!(catalogs(&store), 2);
        // An empty list is a list too: a thread may have its tools taken away.
        store.set_tools(&a.thread, &[]).unwrap();
        assert!(store.tools(&a.thread).unwrap().is_empty());
        // A list no thread names is let go when the file is tidied at the
        // next start.
        drop(store);
        let store = Store::open(&dir.join("node.sqlite3")).unwrap();
        assert_eq!(catalogs(&store), 3, "opening lets nothing go");
        assert_eq!(store.tidy().forgotten, Some(1));
        assert_eq!(catalogs(&store), 2, "the empty list and the one b names");
        assert_eq!(store.tools(&b.thread).unwrap(), other);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A tools order notes the names of the list it replaces as listed in
    /// the transaction that replaces it, by list or by hash: no moment holds
    /// the new list without the old names noted. The node's own
    /// `wait_on_background` is never noted, and an order by a hash the node
    /// does not hold notes nothing.
    #[test]
    fn the_list_a_tools_order_replaces_is_noted_listed_with_it() {
        // Rows written whole (on trial), rows written without their lists
        // from the start, and rows whole until the contract step empties
        // them midway: the list replaced is the one the thread was served
        // each time, never the row's text alone.
        for mode in ["whole", "contracting", "contracted midway"] {
            let (store, dir) = store();
            if mode == "contracting" {
                store.allow_contract();
            }
            let mut ids = IdGen::new();
            let a = row(&mut ids);
            store.add_thread(&a).unwrap();
            let names = |store: &Store| store.listed(&a.thread).unwrap().into_iter().collect::<Vec<_>>();
            store.set_tools(&a.thread, &[spec("keep"), spec("by_list"), spec(crate::tools::WAIT_ON_BACKGROUND)]).unwrap();
            assert!(names(&store).is_empty(), "{mode}: the first list replaces the empty one: nothing to note");
            store.set_tools(&a.thread, &[spec("keep"), spec("by_hash")]).unwrap();
            assert_eq!(names(&store), ["by_list", "keep"], "{mode}: the replaced list's names, never the node's own tool's");
            if mode == "contracted midway" {
                assert!(row_bytes(&store, &a.thread) > 2, "whole until the contract step");
                store.allow_contract();
                assert_eq!(store.contract_tools().unwrap(), 1);
            }
            if mode != "whole" {
                assert_eq!(row_bytes(&store, &a.thread), 0, "{mode}: the row is without its list");
            }
            let missing = tool_catalog_hash(&[spec("never_held")]);
            assert!(store.set_tools_ref(&a.thread, &missing).unwrap_err().to_string().starts_with(TOOL_CATALOG_MISSING));
            assert_eq!(names(&store), ["by_list", "keep"], "{mode}: a refused order notes nothing");
            assert_eq!(store.tools(&a.thread).unwrap(), [spec("keep"), spec("by_hash")], "{mode}: a refused order changes nothing");
            let later = vec![spec("keep")];
            let hash = tool_catalog_hash(&later);
            store.put_catalog(&hash, &later).unwrap();
            store.set_tools_ref(&a.thread, &hash).unwrap();
            assert_eq!(names(&store), ["by_hash", "by_list", "keep"], "{mode}: by hash, the same");
            assert_eq!(store.tools(&a.thread).unwrap(), later);
            assert_eq!(row_bytes(&store, &a.thread) == 0, mode != "whole", "{mode}: by hash, the row as the mode writes it");
            drop(store);
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// The contract step's writes are capped by the bytes of the lists they
    /// read past, not only by rows: a budget smaller than one row's list
    /// takes a row a write, and every row still goes on; a budget that
    /// holds two rows takes two a write.
    #[test]
    fn the_contract_step_writes_no_more_than_its_byte_budget_at_once() {
        let (store, dir) = store();
        let mut ids = IdGen::new();
        let list: Vec<ToolSpec> = (0..20).map(|n| spec(&format!("tool_{n}"))).collect();
        let bytes = serde_json::to_string(&list).unwrap().len();
        let mut rows = Vec::new();
        for _ in 0..5 {
            let thread = row(&mut ids);
            store.add_thread(&thread).unwrap();
            store.set_tools(&thread.thread, &list).unwrap();
            rows.push(thread);
        }
        store.allow_contract();
        assert_eq!(store.contract_tools_budget(NAMED_BATCH, bytes / 2).unwrap(), (5, 5), "one row a write, each larger than the budget");
        for thread in &rows {
            assert_eq!(row_bytes(&store, &thread.thread), 0);
            assert_eq!(store.tools(&thread.thread).unwrap(), list);
        }
        assert_eq!(store.contract_tools_budget(NAMED_BATCH, bytes / 2).unwrap(), (0, 0), "done once");
        for thread in &rows {
            write_as_before(&store, &thread.thread, &serde_json::to_string(&list).unwrap());
        }
        assert_eq!(store.contract_tools_budget(NAMED_BATCH, bytes * 2).unwrap(), (5, 3), "two rows a write, the last alone");
        assert_eq!(store.contract_tools_budget(NAMED_BATCH, bytes * 2).unwrap(), (0, 0));
        drop(store);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_list_an_unfinished_order_names_outlives_a_restart() {
        let (store, dir) = store();
        let tools = vec![spec("look")];
        let hash = tool_catalog_hash(&tools);
        store.put_catalog(&hash, &tools).unwrap();
        let order = format!(r#"{{"frame":"tools_ref","id":"tools:x:d","thread":"thr_01M7RXAANZ2SN60W5G9YW12PZC","hash":"{hash}"}}"#);
        assert!(matches!(store.take("tools:x:d", &order, 1).unwrap(), Inbox::New));
        store.put_catalog("orphan", &[spec("gone")]).unwrap();
        drop(store);
        let store = Store::open(&dir.join("node.sqlite3")).unwrap();
        store.tidy();
        assert!(store.has_catalog(&hash).unwrap(), "named by an order not yet done");
        assert!(!store.has_catalog("orphan").unwrap(), "named by nothing");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A byte budget smaller than one frame: each done frame is a batch of
    /// its own, every one goes on, and a frame not yet done is kept whole.
    #[test]
    fn done_frames_larger_than_the_byte_budget_go_one_write_each() {
        let (store, dir) = store();
        let big = format!("{{\"frame\":\"tools\",\"pad\":\"{}\"}}", "x".repeat(2_000));
        for n in 0..3 {
            let id = format!("o{n}");
            assert!(matches!(store.take(&id, &big, n).unwrap(), Inbox::New));
            store
                .db()
                .execute("UPDATE inbox SET done = 1, ok = 1 WHERE id = ?1", [&id])
                .unwrap();
        }
        assert!(matches!(store.take("open", &big, 3).unwrap(), Inbox::New));
        assert_eq!(
            store.blank_done_frames_budget(BLANK_BATCH, 1024).unwrap(),
            (3, 3)
        );
        let whole: i64 = store
            .db()
            .query_row(
                "SELECT COUNT(*) FROM inbox WHERE done = 1 AND octet_length(frame) > 0",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(whole, 0);
        assert_eq!(store.unfinished().unwrap(), [big]);
        // What fits the budget, and never less than one row.
        assert_eq!(
            upto_within(&[(1, 600), (2, 300), (3, 200)], 1024),
            Some((2, 900))
        );
        assert_eq!(upto_within(&[(7, 5_000), (8, 1)], 1024), Some((7, 5_000)));
        assert_eq!(upto_within(&[(4, 0), (5, 0)], 1), Some((5, 0)));
        assert_eq!(upto_within(&[], 1024), None);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// More threads than one batch of the gathering of the lists they name:
    /// every list a thread names is kept, and only the one none names goes.
    #[test]
    fn lists_named_by_threads_over_more_than_one_batch_are_all_kept() {
        let (store, dir) = store();
        let mut ids = IdGen::new();
        let count = NAMED_BATCH as usize + 1;
        let mut hashes = Vec::new();
        for n in 0..count {
            let thread = row(&mut ids);
            store.add_thread(&thread).unwrap();
            let tools = vec![spec(&format!("tool_{n}"))];
            store.set_tools(&thread.thread, &tools).unwrap();
            hashes.push(tool_catalog_hash(&tools));
        }
        store.put_catalog("orphan", &[spec("gone")]).unwrap();
        drop(store);
        let store = Store::open(&dir.join("node.sqlite3")).unwrap();
        assert_eq!(store.tidy().forgotten, Some(1));
        assert!(!store.has_catalog("orphan").unwrap());
        for hash in &hashes {
            assert!(store.has_catalog(hash).unwrap(), "{hash}");
        }
        assert_eq!(catalogs(&store), count as i64);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The tidying runs while the hub sends lists: a list this run kept
    /// before the order that names it came is never let go under it.
    #[test]
    fn a_list_kept_this_run_outlives_the_tidying_until_its_order_comes() {
        let (store, dir) = store();
        let mut ids = IdGen::new();
        let a = row(&mut ids);
        store.add_thread(&a).unwrap();
        let tools = vec![spec("look")];
        let hash = tool_catalog_hash(&tools);
        store.put_catalog(&hash, &tools).unwrap();
        store.put_catalog("from-before", &[spec("old")]).unwrap();
        drop(store);
        let store = Store::open(&dir.join("node.sqlite3")).unwrap();
        // This run: the hub sends the list again, ahead of its order.
        store.put_catalog(&hash, &tools).unwrap();
        assert_eq!(store.tidy().forgotten, Some(1));
        assert!(!store.has_catalog("from-before").unwrap());
        store.set_tools_ref(&a.thread, &hash).unwrap();
        assert_eq!(store.tools(&a.thread).unwrap(), tools);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A node from before `reads` kept a list without it under the hub's
    /// hash; the hub sends the same hash with it: the list kept now has it,
    /// and a thread named by the hash is served it.
    #[test]
    fn a_list_kept_again_under_its_hash_gains_the_fields_it_lacked() {
        let (store, dir) = store();
        let mut ids = IdGen::new();
        let (a, b) = (row(&mut ids), row(&mut ids));
        store.add_thread(&a).unwrap();
        store.add_thread(&b).unwrap();
        let hash = "H";
        let before = vec![spec("look")];
        let mut now = before.clone();
        now[0].reads = true;
        store.put_catalog(hash, &before).unwrap();
        store.set_tools_ref(&a.thread, hash).unwrap();
        assert!(!store.tools(&a.thread).unwrap()[0].reads);
        store.put_catalog(hash, &now).unwrap();
        store.set_tools_ref(&a.thread, hash).unwrap();
        assert!(
            store.tools(&a.thread).unwrap()[0].reads,
            "served with the field it lacked"
        );
        assert_eq!(catalogs(&store), 1);
        // The same through a whole list: a copy kept without the field
        // under its hash is replaced, and a thread named by the hash later
        // is served the whole list.
        let mut whole = vec![spec("post")];
        whole[0].reads = true;
        let whole_hash = tool_catalog_hash(&whole);
        store
            .db()
            .execute(
                "INSERT INTO tool_catalogs (hash, tools) VALUES (?1, ?2)",
                params![whole_hash, serde_json::to_string(&[spec("post")]).unwrap()],
            )
            .unwrap();
        store.set_tools(&b.thread, &whole).unwrap();
        assert_eq!(store.tools(&b.thread).unwrap(), whole);
        store.set_tools_ref(&a.thread, &whole_hash).unwrap();
        assert_eq!(store.tools(&a.thread).unwrap(), whole);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Every start of the node forgets every kept key: a thread's next key
    /// is another, the old one finds no thread, and the store reopened (the
    /// node started again) forgets the new one in turn. Within one run the
    /// key stays put, so a warm harness keeps the one it was given.
    #[test]
    fn tools_keys_are_cleared_on_every_start() {
        let dir = std::env::temp_dir().join(format!("pill-node-rotate-{}", uuid::Uuid::new_v4()));
        let store = Store::open(&dir.join("node.db")).unwrap();
        let thread: ThreadId = "thr_01M9ECNYV31QHP2887N7N10837".parse().unwrap();
        store
            .add_thread(&ThreadRow {
                thread: thread.clone(),
                chat: "chat-1".into(),
                title: String::new(),
                harness: "claude-code".into(),
                model: None,
                folder: dir.to_string_lossy().into_owned(),
                parent: None,
                token: None,
                merge: String::new(),
                quiet_after_ms: None,
                created_at: 1,
                ask_before: Default::default(),
                effort: None,
                run_auth: None,
            })
            .unwrap();
        let first = store.tools_key(&thread).unwrap();
        assert_eq!(store.tools_key(&thread).unwrap(), first, "steady within a run");
        assert_eq!(store.clear_tools_keys().unwrap(), 1);
        assert_eq!(store.thread_of_tools_key(&first).unwrap(), None, "the old key reaches no thread");
        let second = store.tools_key(&thread).unwrap();
        assert_ne!(second, first);
        assert_eq!(store.thread_of_tools_key(&second).unwrap(), Some(thread.clone()));
        // Every start, not once: the next clears the key made since.
        assert_eq!(store.clear_tools_keys().unwrap(), 1);
        assert_eq!(store.thread_of_tools_key(&second).unwrap(), None);
        let third = store.tools_key(&thread).unwrap();
        assert!(third != first && third != second);
        drop(store);
        let reopened = Store::open(&dir.join("node.db")).unwrap();
        assert_eq!(reopened.clear_tools_keys().unwrap(), 1, "a start after a reopen clears too");
        assert_eq!(reopened.thread_of_tools_key(&third).unwrap(), None);
        let fourth = reopened.tools_key(&thread).unwrap();
        assert!(fourth != first && fourth != second && fourth != third);
        // Nothing kept: nothing forgotten.
        assert_eq!(reopened.clear_tools_keys().unwrap(), 1);
        assert_eq!(reopened.clear_tools_keys().unwrap(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A tool server's key finds its thread through the index, not by
    /// reading every row (each can hold a list of some hundreds of KB).
    #[test]
    fn a_tools_key_finds_its_thread_through_the_index() {
        let (store, dir) = store();
        let plan: Vec<String> = {
            let db = store.db();
            let mut statement = db
                .prepare("EXPLAIN QUERY PLAN SELECT thread FROM threads WHERE tools_key = ?1")
                .unwrap();
            statement
                .query_map(["k"], |row| row.get::<_, String>(3))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap()
        };
        assert!(
            plan.iter()
                .any(|step| step.contains("USING INDEX idx_threads_tools_key")
                    || step.contains("USING COVERING INDEX idx_threads_tools_key")),
            "{plan:?}"
        );
        assert!(
            !plan.iter().any(|step| step.starts_with("SCAN threads")),
            "{plan:?}"
        );
        let mut ids = IdGen::new();
        let a = row(&mut ids);
        store.add_thread(&a).unwrap();
        let key = store.tools_key(&a.thread).unwrap();
        assert_eq!(
            store.thread_of_tools_key(&key).unwrap(),
            Some(a.thread.clone())
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_done_frame_is_kept_by_its_id_alone() {
        let (store, dir) = store();
        let big = format!("{{\"frame\":\"tools\",\"pad\":\"{}\"}}", "x".repeat(10_000));
        assert!(matches!(store.take("t1", &big, 1).unwrap(), Inbox::New));
        assert!(matches!(store.take("t2", &big, 2).unwrap(), Inbox::New));
        assert_eq!(store.unfinished().unwrap(), [big.clone(), big.clone()]);
        store.finish("t1", true, None).unwrap();
        // Still known as done, and never handed back to be done again.
        assert!(matches!(store.take("t1", &big, 3).unwrap(), Inbox::Done { ok: true, .. }));
        assert_eq!(store.unfinished().unwrap(), [big]);
        let frame: String = store.db().query_row("SELECT frame FROM inbox WHERE id = 't1'", [], |row| row.get(0)).unwrap();
        assert!(frame.is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A turn's start that rotated its thread's session is answered the same
    /// way when its frame comes again, from a file opened again too; a file
    /// from before the column gains it, its frames reading as not rotated.
    #[test]
    fn a_done_frame_says_again_whether_it_rotated() {
        let (store, dir) = store();
        assert!(matches!(store.take("turn:1", "{}", 1).unwrap(), Inbox::New));
        assert!(matches!(store.take("turn:2", "{}", 1).unwrap(), Inbox::New));
        assert!(matches!(store.take("turn:3", "{}", 1).unwrap(), Inbox::New));
        store.finish_with("turn:1", true, None, true).unwrap();
        store.finish("turn:2", true, None).unwrap();
        // A failed start never says it rotated.
        store.finish_with("turn:3", false, Some("no"), true).unwrap();
        assert!(matches!(store.take("turn:1", "{}", 2).unwrap(), Inbox::Done { ok: true, rotated: true, .. }));
        assert!(matches!(store.take("turn:2", "{}", 2).unwrap(), Inbox::Done { ok: true, rotated: false, .. }));
        assert!(matches!(store.take("turn:3", "{}", 2).unwrap(), Inbox::Done { ok: false, rotated: false, .. }));
        drop(store);
        let again = Store::open(&dir.join("node.sqlite3")).unwrap();
        assert!(matches!(again.take("turn:1", "{}", 3).unwrap(), Inbox::Done { ok: true, rotated: true, .. }));
        // A file from before: no `rotated` column. Opened, it gains one
        // defaulting to not rotated.
        again.db().execute_batch("CREATE TABLE inbox_old AS SELECT id, frame, done, ok, error, at FROM inbox; DROP TABLE inbox; ALTER TABLE inbox_old RENAME TO inbox;").unwrap();
        drop(again);
        let older = Store::open(&dir.join("node.sqlite3")).unwrap();
        assert!(matches!(older.take("turn:1", "{}", 4).unwrap(), Inbox::Done { ok: true, rotated: false, .. }));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A file from before lists were kept by hash: each thread keeps its
    /// whole list in its row and is served it, with no list kept by hash
    /// until the hub names one; the frames done before are no longer kept
    /// whole once the file is tidied. Done once: tidied again, nothing
    /// changes.
    #[test]
    fn an_older_files_lists_stay_in_their_rows_and_its_old_frames_shrink() {
        let dir = std::env::temp_dir().join(format!("pill-node-catalogs-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("node.sqlite3");
        let mut ids = IdGen::new();
        let (a, b, c, d) = (row(&mut ids), row(&mut ids), row(&mut ids), row(&mut ids));
        let tools = vec![spec("look"), spec("post")];
        let big = format!("{{\"frame\":\"tools\",\"pad\":\"{}\"}}", "x".repeat(10_000));
        {
            let store = Store::open(&path).unwrap();
            for thread in [&a, &b, &c, &d] {
                store.add_thread(thread).unwrap();
            }
            store.take("done", &big, 1).unwrap();
            store.take("open", &big, 2).unwrap();
        }
        // As an older node left it: whole lists in the rows, no hash column,
        // no lists, no index, the done frame whole, and nothing blanked.
        {
            let db = Connection::open(&path).unwrap();
            let text = serde_json::to_string(&tools).unwrap();
            for thread in [&a, &b] {
                db.execute("UPDATE threads SET tools = ?2 WHERE thread = ?1", params![thread.thread.as_str(), text]).unwrap();
            }
            db.execute("UPDATE threads SET tools = ?2 WHERE thread = ?1", params![c.thread.as_str(), serde_json::to_string(&[spec("other")]).unwrap()]).unwrap();
            db.execute("UPDATE threads SET tools = 'not a list' WHERE thread = ?1", params![d.thread.as_str()]).unwrap();
            db.execute("UPDATE inbox SET done = 1, ok = 1, frame = ?1 WHERE id = 'done'", [&big]).unwrap();
            db.execute_batch(
                "DROP INDEX idx_threads_tools_key; ALTER TABLE threads DROP COLUMN tools_hash; DROP TABLE tool_catalogs; DELETE FROM meta WHERE key = 'tool_catalogs_v1';",
            )
            .unwrap();
        }
        let store = Store::open(&path).unwrap();
        let whole: String = store
            .db()
            .query_row("SELECT frame FROM inbox WHERE id = 'done'", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(whole, big, "opening the file rewrites nothing");
        assert_eq!(
            store.tidy(),
            Tidied {
                blanked: Some(1),
                forgotten: Some(0),
                prompts_blanked: Some(0)
            }
        );
        assert_eq!(store.tools(&a.thread).unwrap(), tools);
        assert_eq!(store.tools(&b.thread).unwrap(), tools);
        assert_eq!(store.tools(&c.thread).unwrap(), vec![spec("other")]);
        assert!(store.tools(&d.thread).unwrap().is_empty(), "an unreadable list reads as none, as before");
        assert_eq!(catalogs(&store), 0);
        let hashes: i64 = store
            .db()
            .query_row(
                "SELECT COUNT(*) FROM threads WHERE tools_hash IS NOT NULL",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(hashes, 0, "no row is rewritten to be named");
        assert_eq!(whole_row(&store, &a.thread), tools);
        let done: String = store.db().query_row("SELECT frame FROM inbox WHERE id = 'done'", [], |row| row.get(0)).unwrap();
        assert!(done.is_empty());
        assert_eq!(store.unfinished().unwrap(), [big], "a frame not yet done is kept whole");
        assert!(matches!(store.take("done", "{}", 3).unwrap(), Inbox::Done { ok: true, .. }));
        drop(store);
        let store = Store::open(&path).unwrap();
        assert_eq!(
            store.tidy(),
            Tidied {
                blanked: Some(0),
                forgotten: Some(0),
                prompts_blanked: Some(0)
            }
        );
        assert_eq!(store.tools(&a.thread).unwrap(), tools);
        drop(store);
        let _ = std::fs::remove_dir_all(dir);
    }

    // --- the walks over every row, on their own connection -------------------

    /// How long a call that must not wait on a held walk may take.
    const PROMPT: std::time::Duration = std::time::Duration::from_secs(10);

    /// Runs `work` on another thread while `hold` keeps a lock taken here,
    /// and says whether it was done within [`PROMPT`]. The lock is let go
    /// before the other thread is joined, so a call that does wait shows as
    /// a failure, never as a test that hangs.
    fn done_while_held<G>(hold: G, work: impl FnOnce() + Send) -> bool {
        std::thread::scope(|scope| {
            let (tx, rx) = std::sync::mpsc::channel();
            scope.spawn(move || {
                work();
                let _ = tx.send(());
            });
            let done = rx.recv_timeout(PROMPT).is_ok();
            drop(hold);
            done
        })
    }

    /// A list of tools as large as a busy node's rows hold (~256 KB), and
    /// an effort, stored after it. `thread_chats` and `thread_folders` read
    /// only columns before the list; `lifecycle_dirs` reads `archived_at`,
    /// added later and stored after the list, so an archived row is walked
    /// past its list (on the walks' own connection).
    fn bloat(store: &Store, thread: &ThreadId) {
        let tools = format!(r#"[{{"name":"big","description":"{}","input_schema":{{}}}}]"#, "d".repeat(256 * 1024));
        store
            .db()
            .execute("UPDATE threads SET tools = ?2, effort = 'high' WHERE thread = ?1", params![thread.as_str(), tools])
            .unwrap();
    }

    fn sorted<T: Ord>(mut items: Vec<T>) -> Vec<T> {
        items.sort();
        items
    }

    /// A walk over every thread (taking seconds on a busy node's file) holds
    /// only its own connection: looks at one thread and every write go on
    /// beside it, even mid-read on the walk's own snapshot.
    #[test]
    fn a_walk_over_every_thread_never_holds_up_a_write_or_a_look_at_one_thread() {
        let (store, dir) = store();
        assert!(store.scan_db.is_some(), "a store on a file opens its own connection for the walks");
        let mut ids = IdGen::new();
        let a = ThreadRow { effort: Some("high".into()), ..row(&mut ids) };
        store.add_thread(&a).unwrap();
        bloat(&store, &a.thread);
        let scan = store.scan();
        // Mid-walk: a read open on the walk's connection.
        scan.execute_batch("BEGIN").unwrap();
        let before: i64 = scan.query_row("SELECT COUNT(*) FROM threads WHERE live = 1", [], |row| row.get(0)).unwrap();
        assert_eq!(before, 0);
        let store_ref = &store;
        let (thread, chat) = (a.thread.clone(), a.chat.clone());
        let done = done_while_held(scan, move || {
            assert_eq!(store_ref.thread(&thread).unwrap().unwrap().effort.as_deref(), Some("high"));
            assert!(store_ref.thread_of_chat(&chat).unwrap().is_some());
            store_ref.append(&thread, &[(1, 1, "{}".into())], &["e1".to_owned()], &[], &[], r#"{"seq":1}"#).unwrap();
            assert!(store_ref.seen(&thread).unwrap().contains("e1"));
            store_ref.set_live(&thread, true).unwrap();
            store_ref.mark_archived(&thread, 7).unwrap();
        });
        assert!(done, "a held walk held up the writer or a look at one thread");
        // The walk's lock is free again, its read ended: it sees the writes.
        store.scan().execute_batch("COMMIT").unwrap();
        let dirs = store.lifecycle_dirs().unwrap();
        assert_eq!(dirs, [ThreadLifecycle { thread: a.thread.clone(), folder: a.folder.clone(), archived_at: Some(7), live: true, last_active_at: Some(a.created_at) }]);
        drop(store);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// And the other way: a write open on the node's own connection (its
    /// lock held, nothing committed) never holds up a walk, which reads what
    /// was committed and nothing else.
    #[test]
    fn a_walk_over_every_thread_never_waits_on_a_write_under_way() {
        let (store, dir) = store();
        let mut ids = IdGen::new();
        let a = row(&mut ids);
        store.add_thread(&a).unwrap();
        store.note_run_session("claude-code", "s1", a.thread.as_str(), 1).unwrap();
        let db = store.db();
        db.execute_batch("BEGIN IMMEDIATE; DELETE FROM run_sessions;").unwrap();
        db.execute("UPDATE threads SET folder = '/elsewhere', live = 1 WHERE thread = ?1", [a.thread.as_str()]).unwrap();
        let store_ref = &store;
        let a_ref = &a;
        let done = done_while_held(db, move || {
            assert_eq!(store_ref.thread_folders().unwrap(), [(a_ref.thread.clone(), a_ref.folder.clone())], "nothing uncommitted is read");
            assert_eq!(store_ref.thread_chats().unwrap(), [(a_ref.thread.clone(), a_ref.chat.clone())]);
            assert!(!store_ref.lifecycle_dirs().unwrap()[0].live);
            assert_eq!(store_ref.current_sessions().unwrap().len(), 1);
            assert_eq!(store_ref.threads().unwrap().len(), 1);
            assert_eq!(
                store_ref.startup_threads().unwrap(),
                [StartupThread { thread: a_ref.thread.clone(), chat: a_ref.chat.clone(), parent: None }]
            );
            assert!(store_ref.live_thread_ids().unwrap().is_empty(), "a thread followed only in a write under way is not");
        });
        store.db().execute_batch("ROLLBACK").unwrap();
        assert!(done, "a walk waited on the node's own connection");
        drop(store);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Every thread is read with its folder and the thread above it; one whose
    /// parent is no thread's id says so for itself alone.
    #[test]
    fn every_threads_folder_and_parent_are_read_at_once() {
        let (store, dir) = store();
        let mut ids = IdGen::new();
        let top = ThreadRow { folder: "/work/top".into(), ..row(&mut ids) };
        let helper = ThreadRow { folder: "/work/helper".into(), parent: Some(top.thread.clone()), ..row(&mut ids) };
        let bad = ThreadRow { folder: "/work/bad".into(), ..row(&mut ids) };
        for row in [&top, &helper, &bad] {
            store.add_thread(row).unwrap();
        }
        store.db().execute("UPDATE threads SET parent = 'not-a-thread' WHERE thread = ?1", [bad.thread.as_str()]).unwrap();
        let lines = store.thread_folders_and_parents().unwrap();
        assert_eq!(lines.len(), 3);
        let of = |row: &ThreadRow| lines.iter().find(|line| line.thread == row.thread).unwrap();
        assert_eq!(*of(&top), ThreadLine { thread: top.thread.clone(), folder: "/work/top".into(), parent: Ok(None) });
        assert_eq!(*of(&helper), ThreadLine { thread: helper.thread.clone(), folder: "/work/helper".into(), parent: Ok(Some(top.thread.clone())) });
        assert_eq!(of(&bad).folder, "/work/bad");
        assert!(of(&bad).parent.as_ref().unwrap_err().contains("not a thread id: not-a-thread"), "{:?}", of(&bad));
        store.db().execute("UPDATE threads SET thread = 'nor-this' WHERE thread = ?1", [bad.thread.as_str()]).unwrap();
        assert!(store.thread_folders_and_parents().is_err(), "a row whose thread cannot be told");
        drop(store);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The walks' version stays while nothing is written, and is another once
    /// something was; with no connection of their own there is none to go by.
    #[test]
    fn the_walks_version_changes_with_every_write() {
        let (mut store, dir) = store();
        let mut ids = IdGen::new();
        let at = |store: &Store| store.walks_version().unwrap().expect("the walks have a connection");
        let first = at(&store);
        store.thread_folders().unwrap();
        assert_eq!(at(&store), first);
        let a = row(&mut ids);
        store.add_thread(&a).unwrap();
        let added = at(&store);
        assert_ne!(added, first);
        assert_eq!(at(&store), added);
        store.forget_thread(&a.thread).unwrap();
        assert_ne!(at(&store), added);
        store.scan_db = None;
        assert_eq!(store.walks_version().unwrap(), None);
        drop(store);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The folders a later sweep is owed: each once, as the newest, the oldest
    /// let go past the most kept, and there after the node starts again.
    #[test]
    fn the_folders_owed_a_sweep_are_kept_once_and_bounded() {
        let (store, dir) = store();
        let path = store.path.clone();
        let mut ids = IdGen::new();
        let [first, second]: [ThreadId; 2] = [ids.id(1), ids.id(2)];
        let named = |range: std::ops::Range<usize>| range.map(|n| format!("/work/{n}")).collect::<Vec<_>>();
        let of = |thread: &ThreadId, folder: &str| DeferredSweep { folder: folder.into(), threads: vec![thread.clone()] };
        let settle = |thread: &ThreadId, folder: &str| store.settle_deferred_sweep(folder, std::slice::from_ref(thread)).unwrap();
        assert!(store.deferred_sweeps().unwrap().is_empty());
        store.defer_sweeps(&first, &named(0..3)).unwrap();
        store.defer_sweeps(&second, &named(0..1)).unwrap();
        assert_eq!(store.deferred_sweeps().unwrap(), [of(&first, "/work/1"), of(&first, "/work/2"), of(&second, "/work/0")]);
        settle(&first, "/work/2");
        settle(&first, "/work/not-kept");
        // Read before the second's removal left some there too.
        settle(&first, "/work/0");
        assert_eq!(store.deferred_sweeps().unwrap(), [of(&first, "/work/1"), of(&second, "/work/0")]);

        store.defer_sweeps(&first, &named(10..10 + DEFERRED_SWEEPS_MOST - 1)).unwrap();
        let kept = store.deferred_sweeps().unwrap();
        assert_eq!(kept.len(), DEFERRED_SWEEPS_MOST);
        assert_eq!(kept[..2], [of(&second, "/work/0"), of(&first, "/work/10")], "the oldest went");
        drop(store);
        let store = Store::open(&path).unwrap();
        assert_eq!(store.deferred_sweeps().unwrap(), kept);

        // What does not read is said, and written over by the next.
        store.set_meta(DEFERRED_SWEEPS_KEY, "not a list").unwrap();
        assert!(store.deferred_sweeps().is_err());
        store.defer_sweeps(&first, &named(5..6)).unwrap();
        assert_eq!(store.deferred_sweeps().unwrap(), [of(&first, "/work/5")]);
        store.settle_deferred_sweep("/work/5", &[first]).unwrap();
        assert_eq!(store.meta(DEFERRED_SWEEPS_KEY).unwrap(), None, "nothing is left of none");
        drop(store);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The removed threads whose worktrees are still to go: each once, as the
    /// newest, the oldest let go past the most kept, and there after the node
    /// starts again and once their rows are gone.
    #[test]
    fn the_worktrees_owed_a_removal_are_kept_once_and_bounded() {
        let (store, dir) = store();
        let path = store.path.clone();
        let mut ids = IdGen::new();
        let row = row(&mut ids);
        store.add_thread(&row).unwrap();
        let others: Vec<ThreadId> = (0..DEFERRED_WORKTREE_REMOVALS_MOST).map(|n| ids.id(10 + n as i64)).collect();
        assert!(store.deferred_worktree_removals().unwrap().is_empty());
        for thread in [&row.thread, &others[0], &row.thread] {
            store.defer_worktree_removal(thread).unwrap();
        }
        store.forget_thread(&row.thread).unwrap();
        assert_eq!(store.deferred_worktree_removals().unwrap(), [others[0].clone(), row.thread.clone()]);
        store.settle_deferred_worktree_removal(&others[0]).unwrap();
        store.settle_deferred_worktree_removal(&others[1]).unwrap();
        assert_eq!(store.deferred_worktree_removals().unwrap(), std::slice::from_ref(&row.thread));

        for thread in &others {
            store.defer_worktree_removal(thread).unwrap();
        }
        assert_eq!(store.deferred_worktree_removals().unwrap(), others, "the oldest went, and no more");
        drop(store);
        let store = Store::open(&path).unwrap();
        assert_eq!(store.deferred_worktree_removals().unwrap(), others);

        // What does not read is said, and written over by the next.
        store.set_meta(DEFERRED_WORKTREE_REMOVALS_KEY, r#"["no thread"]"#).unwrap();
        assert!(store.deferred_worktree_removals().is_err());
        store.defer_worktree_removal(&row.thread).unwrap();
        assert_eq!(store.deferred_worktree_removals().unwrap(), std::slice::from_ref(&row.thread));
        store.settle_deferred_worktree_removal(&row.thread).unwrap();
        assert_eq!(store.meta(DEFERRED_WORKTREE_REMOVALS_KEY).unwrap(), None, "nothing is left of none");
        drop(store);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A folder is kept for each thread whose removal left some there, while it
    /// is here: settled for one, it waits for the others. One gone from here is
    /// dropped as the next comes, so the list grows with no thread long gone.
    /// One kept for a thread by itself reads.
    #[test]
    fn a_folder_owed_a_sweep_waits_for_each_thread_that_left_some() {
        let (store, dir) = store();
        let mut ids = IdGen::new();
        let [first, second, third] = [(); 3].map(|()| {
            let row = row(&mut ids);
            store.add_thread(&row).unwrap();
            row.thread
        });
        let work = ["/work".to_owned()];
        let waits_for = || store.deferred_sweeps().unwrap().into_iter().map(|left| (left.folder, left.threads)).collect::<Vec<_>>();
        let kept = |folder: &str, threads: &[&ThreadId]| (folder.to_owned(), threads.iter().map(|thread| (*thread).clone()).collect::<Vec<_>>());
        store.defer_sweeps(&first, &work).unwrap();
        store.defer_sweeps(&first, &["/other".to_owned()]).unwrap();
        store.defer_sweeps(&second, &work).unwrap();
        store.defer_sweeps(&second, &work).unwrap();
        assert_eq!(waits_for(), [kept("/other", &[&first]), kept("/work", &[&first, &second])], "each once, and the folder the newest");
        store.settle_deferred_sweep("/work", std::slice::from_ref(&second)).unwrap();
        assert_eq!(waits_for(), [kept("/other", &[&first]), kept("/work", &[&first])]);
        store.settle_deferred_sweep("/work", &[second.clone(), first.clone()]).unwrap();
        assert_eq!(waits_for(), [kept("/other", &[&first])]);

        store.defer_sweeps(&first, &work).unwrap();
        store.defer_sweeps(&second, &work).unwrap();
        store.forget_thread(&first).unwrap();
        store.defer_sweeps(&third, &work).unwrap();
        assert_eq!(waits_for(), [kept("/other", &[&first]), kept("/work", &[&second, &third])]);

        store.set_meta(DEFERRED_SWEEPS_KEY, &format!(r#"[{{"folder":"/work","thread":"{second}"}}]"#)).unwrap();
        assert_eq!(waits_for(), [kept("/work", &[&second])]);
        store.defer_sweeps(&third, &work).unwrap();
        assert_eq!(waits_for(), [kept("/work", &[&second, &third])]);
        drop(store);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Whatever is written through the node's own connection is read at
    /// once by the walks on the other: added, changed and forgotten.
    #[test]
    fn the_walks_read_every_write_at_once() {
        let (store, dir) = store();
        let mut ids = IdGen::new();
        let rows: Vec<ThreadRow> = (0..3).map(|n| ThreadRow { folder: format!("/work/{n}"), effort: Some("low".into()), ..row(&mut ids) }).collect();
        for row in &rows {
            store.add_thread(row).unwrap();
            assert!(store.thread_chats().unwrap().contains(&(row.thread.clone(), row.chat.clone())), "added, read at once");
        }
        let chats = |rows: &[ThreadRow]| sorted(rows.iter().map(|row| (row.thread.clone(), row.chat.clone())).collect());
        let folders = |rows: &[ThreadRow]| sorted(rows.iter().map(|row| (row.thread.clone(), row.folder.clone())).collect());
        assert_eq!(sorted(store.thread_chats().unwrap()), chats(&rows));
        assert_eq!(sorted(store.thread_folders().unwrap()), folders(&rows));
        let state = |store: &Store, thread: &ThreadId| store.lifecycle_dirs().unwrap().into_iter().find(|row| &row.thread == thread).map(|row| (row.archived_at, row.live));
        assert_eq!(state(&store, &rows[0].thread), Some((None, false)));
        assert!(store.live_thread_ids().unwrap().is_empty());
        store.set_live(&rows[0].thread, true).unwrap();
        assert_eq!(state(&store, &rows[0].thread), Some((None, true)));
        assert_eq!(store.live_thread_ids().unwrap(), [rows[0].thread.clone()], "followed, read at once");
        store.mark_archived(&rows[0].thread, 42).unwrap();
        assert_eq!(state(&store, &rows[0].thread), Some((Some(42), true)));
        store.touch_active(&rows[0].thread, 50).unwrap();
        assert_eq!(state(&store, &rows[0].thread), Some((None, true)));
        store.set_live(&rows[0].thread, false).unwrap();
        assert_eq!(state(&store, &rows[0].thread), Some((None, false)));
        assert!(store.live_thread_ids().unwrap().is_empty(), "no longer followed, read at once");
        store.note_run_session("claude-code", "s1", rows[1].thread.as_str(), 1).unwrap();
        assert_eq!(store.current_sessions().unwrap(), HashSet::from([("claude-code".to_owned(), "s1".to_owned())]));
        store.note_run_session("claude-code", "s2", rows[1].thread.as_str(), 2).unwrap();
        assert_eq!(store.current_sessions().unwrap(), HashSet::from([("claude-code".to_owned(), "s2".to_owned())]));
        store.forget_thread(&rows[1].thread).unwrap();
        assert!(store.current_sessions().unwrap().is_empty(), "forgotten, read at once");
        let left = [rows[0].clone(), rows[2].clone()];
        assert_eq!(sorted(store.thread_chats().unwrap()), chats(&left));
        assert_eq!(sorted(store.thread_folders().unwrap()), folders(&left));
        assert_eq!(store.lifecycle_dirs().unwrap().len(), 2);
        assert_eq!(store.threads().unwrap().len(), 2);
        let started: Vec<ThreadId> = store.startup_threads().unwrap().into_iter().map(|entry| entry.thread).collect();
        assert_eq!(sorted(started), sorted(left.iter().map(|row| row.thread.clone()).collect()), "forgotten, read at once");
        drop(store);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// #9912: a follower that ends with no turn open in its list lets the
    /// thread's `live` mark go (archived or not), so the next start neither
    /// follows it again nor drops its stale hub rows; one whose list shows
    /// a turn open, or cannot be read, stays followed for the next start to
    /// read its journal on. A thread not followed, or not here, is left be.
    #[test]
    fn a_follower_ending_with_no_turn_open_lets_its_live_mark_go() {
        let (store, dir) = store();
        let mut ids = IdGen::new();
        let rows: Vec<ThreadRow> = (0..5).map(|_| row(&mut ids)).collect();
        for row in &rows {
            store.add_thread(row).unwrap();
            store.set_live(&row.thread, true).unwrap();
        }
        let [settled, archived, open, unreadable, closed] = [0, 1, 2, 3, 4].map(|n| rows[n].thread.clone());
        let merge = |thread: &ThreadId, merge: &str| {
            store.db().execute("UPDATE threads SET merge = ?2 WHERE thread = ?1", params![thread.as_str(), merge]).unwrap();
        };
        merge(&settled, r#"{"seq":7,"journal":7,"turn_open":false}"#);
        store.mark_archived(&archived, 42).unwrap();
        merge(&open, r#"{"seq":3,"journal":3,"turn_open":true}"#);
        merge(&unreadable, "not json");
        merge(&closed, r#"{"seq":9,"turn_open":true}"#);
        merge(&closed, r#"{"seq":10,"journal":10,"turn_open":false}"#);
        assert_eq!(sorted(store.live_thread_ids().unwrap()), sorted(rows.iter().map(|row| row.thread.clone()).collect()));

        assert!(store.release_live(&settled).unwrap(), "no turn open: let go");
        assert!(store.release_live(&archived).unwrap(), "archived, its list as made (no turn open): let go");
        assert!(!store.release_live(&open).unwrap(), "a turn open: kept for the next start");
        assert!(!store.release_live(&unreadable).unwrap(), "a list that cannot be read: kept");
        assert!(store.release_live(&closed).unwrap(), "its turn since closed: let go");
        assert_eq!(sorted(store.live_thread_ids().unwrap()), sorted(vec![open.clone(), unreadable.clone()]));
        assert!(store.has_unacked_or_open(&open).unwrap(), "a thread kept followed still reads as open to the sweep");

        assert!(!store.release_live(&settled).unwrap(), "not followed: nothing to let go");
        assert!(!store.release_live(&ids.id(1)).unwrap(), "not here: nothing");
        // Followed again by a new follower: marked as before.
        store.set_live(&settled, true).unwrap();
        assert!(store.live_thread_ids().unwrap().contains(&settled));

        // A steer given past an action still untaken: kept followed, so the
        // next start never forgets it (`put_back`'s `forget_all_untaken`).
        store.note_untaken(&settled, "msg_past", "hold on").unwrap();
        assert!(!store.release_live(&settled).unwrap(), "an untaken steer: kept for the next start");
        assert!(store.live_thread_ids().unwrap().contains(&settled));
        let owed: i64 = store.db().query_row("SELECT COUNT(*) FROM untaken_steers WHERE thread = ?1", [settled.as_str()], |row| row.get(0)).unwrap();
        assert_eq!(owed, 1, "the steer still owed");
        // Taken since: let go.
        store.forget_untaken(&settled, "msg_past").unwrap();
        assert!(store.release_live(&settled).unwrap(), "its steer taken: let go");
        assert!(!store.live_thread_ids().unwrap().contains(&settled));
        drop(store);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Rows holding large lists of tools and an effort read the same by the
    /// light walks as by the whole-row ones, and nothing of the row changes.
    #[test]
    fn rows_with_large_lists_and_an_effort_read_the_same_by_the_light_walks() {
        let (store, dir) = store();
        let mut ids = IdGen::new();
        let rows: Vec<ThreadRow> = (0..12).map(|n| ThreadRow { folder: format!("/work/{n}"), effort: (n % 3 != 0).then(|| "high".to_owned()), ..row(&mut ids) }).collect();
        for (n, row) in rows.iter().enumerate() {
            store.add_thread(row).unwrap();
            bloat(&store, &row.thread);
            if n % 2 == 0 {
                store.mark_archived(&row.thread, n as i64).unwrap();
            }
            if n % 4 == 1 {
                store.set_live(&row.thread, true).unwrap();
            }
        }
        let whole = store.threads().unwrap();
        assert!(whole.iter().all(|row| row.effort.as_deref() == Some("high")), "the effort is kept");
        assert_eq!(sorted(store.thread_chats().unwrap()), sorted(whole.iter().map(|row| (row.thread.clone(), row.chat.clone())).collect()));
        assert_eq!(sorted(store.thread_folders().unwrap()), sorted(whole.iter().map(|row| (row.thread.clone(), row.folder.clone())).collect()));
        let from_lifecycle: Vec<ThreadLifecycle> = store
            .lifecycle()
            .unwrap()
            .into_iter()
            .map(|(row, archived_at, live)| ThreadLifecycle { last_active_at: Some(row.created_at), thread: row.thread, folder: row.folder, archived_at, live })
            .collect();
        let key = |row: &ThreadLifecycle| row.thread.clone();
        let mut light = store.lifecycle_dirs().unwrap();
        light.sort_by_key(key);
        let mut expected = from_lifecycle;
        expected.sort_by_key(key);
        assert_eq!(light, expected);
        assert_eq!(light.iter().filter(|row| row.archived_at.is_some()).count(), 6);
        assert_eq!(light.iter().filter(|row| row.live).count(), 3);
        let len: i64 = store.db().query_row("SELECT MIN(length(tools)) FROM threads", [], |row| row.get(0)).unwrap();
        assert!(len > 256 * 1024, "the lists stay whole");
        drop(store);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The walks' connection only reads; and a store without one (it could
    /// not be opened) walks on its own connection, the same.
    #[test]
    fn the_walks_connection_only_reads_and_a_store_without_one_walks_the_same() {
        let (mut store, dir) = store();
        let mut ids = IdGen::new();
        let a = row(&mut ids);
        store.add_thread(&a).unwrap();
        assert!(store.scan().execute("DELETE FROM threads", []).is_err(), "the walks' connection never writes");
        assert_eq!(store.thread_chats().unwrap().len(), 1);
        store.scan_db = None;
        assert_eq!(store.thread_chats().unwrap(), [(a.thread.clone(), a.chat.clone())]);
        assert_eq!(store.thread_folders().unwrap(), [(a.thread.clone(), a.folder.clone())]);
        assert_eq!(store.lifecycle_dirs().unwrap().len(), 1);
        assert_eq!(store.threads().unwrap().len(), 1);
        assert_eq!(store.startup_threads().unwrap(), [StartupThread { thread: a.thread.clone(), chat: a.chat.clone(), parent: None }]);
        store.set_live(&a.thread, true).unwrap();
        assert_eq!(store.live_thread_ids().unwrap(), std::slice::from_ref(&a.thread));
        drop(store);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The walks' own connection is opened only on the node's file in
    /// write-ahead mode: a file in a rollback journal (where a walk would
    /// hold up every write) or without threads is refused, and the store
    /// walks on `db`, as before. Dropped, the store closes the walks' one
    /// first, so the log is folded back into the file and removed.
    #[test]
    fn the_walks_connection_opens_only_on_the_nodes_file_in_write_ahead_mode() {
        let dir = std::env::temp_dir().join(format!("pill-node-store-scan-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("node.sqlite3");
        let writer = Connection::open(&path).unwrap();
        writer.execute_batch("PRAGMA journal_mode = DELETE; CREATE TABLE threads (thread TEXT PRIMARY KEY);").unwrap();
        let err = open_scan(&path).expect_err("a rollback journal is refused");
        assert!(err.to_string().contains("delete"), "{err}");
        let mode: String = writer.pragma_query_value(None, "journal_mode", |row| row.get(0)).unwrap();
        assert_eq!(mode, "delete");
        writer.pragma_update(None, "journal_mode", "WAL").unwrap();
        writer.execute("INSERT INTO threads (thread) VALUES ('t')", []).unwrap();
        open_scan(&path).expect("in write-ahead mode it opens");
        drop(writer);
        // A file in write-ahead mode without the node's threads.
        let other = dir.join("other.sqlite3");
        let foreign = Connection::open(&other).unwrap();
        foreign.execute_batch("PRAGMA journal_mode = WAL; CREATE TABLE notes (n INTEGER);").unwrap();
        let err = open_scan(&other).expect_err("a file without threads is refused");
        assert!(err.to_string().contains("no threads"), "{err}");
        drop(foreign);
        // The store's own file, made afresh: its walks' connection opens,
        // and dropped, the store leaves no log beside the file.
        let path = dir.join("store").join("node.sqlite3");
        let wal = dir.join("store").join("node.sqlite3-wal");
        let store = Store::open(&path).unwrap();
        assert!(store.scan_db.is_some());
        let mut ids = IdGen::new();
        let a = row(&mut ids);
        store.add_thread(&a).unwrap();
        assert_eq!(store.thread_chats().unwrap().len(), 1);
        assert!(wal.exists(), "written in write-ahead mode");
        drop(store);
        assert!(!wal.exists(), "the log was folded back into the file as the store closed");
        let reopened = Store::open(&path).unwrap();
        assert_eq!(reopened.thread_chats().unwrap(), [(a.thread.clone(), a.chat.clone())]);
        drop(reopened);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// What the node reads of its threads as it starts, from whole rows.
    fn startup_of(rows: Vec<ThreadRow>) -> Vec<StartupThread> {
        rows.into_iter().map(|row| StartupThread { thread: row.thread, chat: row.chat, parent: row.parent }).collect()
    }

    /// The node as it starts reads of every thread what the whole-row walks
    /// would give it, in the same order (`created_at`, then the id, ties
    /// included): helpers with their parent, followed threads alone, rows
    /// holding large lists and an effort alike. Nothing of the rows changes.
    #[test]
    fn the_startup_walks_read_what_the_whole_row_walks_do_in_the_same_order() {
        let (mut store, dir) = store();
        let mut ids = IdGen::new();
        let made: Vec<ThreadRow> = (0..10)
            .map(|n| ThreadRow { created_at: [5, 3, 3, 9, 1, 3, 7, 1, 5, 2][n], ..row(&mut ids) })
            .collect();
        let helpers: Vec<ThreadRow> = [(0, 3), (3, 1), (8, 5)]
            .into_iter()
            .map(|(of, at)| ThreadRow { parent: Some(made[of].thread.clone()), created_at: at, ..row(&mut ids) })
            .collect();
        // Added out of order, so the order read is the walk's own.
        for row in made.iter().rev().chain(&helpers) {
            store.add_thread(row).unwrap();
            bloat(&store, &row.thread);
        }
        for n in [1, 2, 5, 9] {
            store.set_live(&made[n].thread, true).unwrap();
        }
        store.set_live(&helpers[0].thread, true).unwrap();
        let check = |store: &Store| {
            let whole = store.threads().unwrap();
            assert_eq!(whole.len(), 13);
            assert!(whole.iter().all(|row| row.effort.as_deref() == Some("high")), "the effort is kept");
            let light = store.startup_threads().unwrap();
            assert_eq!(light, startup_of(whole.clone()));
            assert_eq!(light.iter().filter(|entry| entry.parent.is_some()).count(), 3, "helpers keep their parent");
            let mut by_order = whole;
            by_order.sort_by(|a, b| (a.created_at, a.thread.as_str()).cmp(&(b.created_at, b.thread.as_str())));
            assert_eq!(light, startup_of(by_order), "by when made, then the id");
            let live: Vec<ThreadId> = store.live_threads().unwrap().into_iter().map(|row| row.thread).collect();
            assert_eq!(live.len(), 5);
            assert_eq!(store.live_thread_ids().unwrap(), live);
        };
        check(&store);
        // Followed no longer, and followed anew.
        store.set_live(&made[2].thread, false).unwrap();
        store.set_live(&made[4].thread, true).unwrap();
        check(&store);
        let live = store.live_thread_ids().unwrap();
        assert!(!live.contains(&made[2].thread) && live.contains(&made[4].thread));
        // The same on the node's own connection.
        store.scan_db = None;
        check(&store);
        let len: i64 = store.db().query_row("SELECT MIN(length(tools)) FROM threads", [], |row| row.get(0)).unwrap();
        assert!(len > 256 * 1024, "the lists stay whole");
        drop(store);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A row whose parent is not a thread id is refused by the startup walk
    /// as by the whole-row one, never read as a thread with no parent.
    #[test]
    fn the_startup_walk_refuses_a_parent_that_is_not_a_thread_id() {
        let (store, dir) = store();
        let mut ids = IdGen::new();
        let a = row(&mut ids);
        store.add_thread(&a).unwrap();
        store.db().execute("UPDATE threads SET parent = 'not-a-thread' WHERE thread = ?1", [a.thread.as_str()]).unwrap();
        assert!(store.threads().is_err());
        let err = store.startup_threads().expect_err("a parent that is not a thread id");
        assert!(format!("{err:#}").contains("not a thread id: not-a-thread"), "{err:#}");
        drop(store);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The columns of `threads`' own rows that `sql` reads, by its program
    /// (`EXPLAIN`): each `Column` on a cursor opened on the table itself.
    fn threads_columns_read(db: &Connection, sql: &str) -> Vec<i64> {
        let root: i64 =
            db.query_row("SELECT rootpage FROM sqlite_master WHERE type = 'table' AND name = 'threads'", [], |row| row.get(0)).unwrap();
        let program = program_of(db, sql);
        let cursors: HashSet<i64> = program.iter().filter(|(op, _, p2)| op == "OpenRead" && *p2 == root).map(|(_, p1, _)| *p1).collect();
        assert!(!cursors.is_empty(), "{sql} reads the table's own rows: {program:?}");
        let columns: Vec<i64> = program.iter().filter(|(op, p1, _)| op == "Column" && cursors.contains(p1)).map(|(_, _, p2)| *p2).collect();
        assert!(!columns.is_empty(), "{sql} reads columns of the table: {program:?}");
        columns
    }

    /// `sql`'s program (`EXPLAIN`), each step's opcode, `p1` and `p2`; any
    /// parameter it takes bound to a placeholder.
    fn program_of(db: &Connection, sql: &str) -> Vec<(String, i64, i64)> {
        let mut statement = db.prepare(&format!("EXPLAIN {sql}")).unwrap();
        let placeholders = vec!["x"; statement.parameter_count()];
        statement
            .query_map(rusqlite::params_from_iter(placeholders), |row| Ok((row.get::<_, String>(1)?, row.get::<_, i64>(2)?, row.get::<_, i64>(3)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    /// The cursors `sql`'s program opens to read `threads`: on the table's
    /// own rows, and on any of its indexes.
    fn threads_cursors(db: &Connection, sql: &str) -> (Vec<i64>, Vec<i64>) {
        let roots = |kind: &str| -> HashSet<i64> {
            let mut statement = db.prepare("SELECT rootpage FROM sqlite_master WHERE type = ?1 AND tbl_name = 'threads'").unwrap();
            statement.query_map([kind], |row| row.get(0)).unwrap().collect::<Result<_, _>>().unwrap()
        };
        let (table, indexes) = (roots("table"), roots("index"));
        assert_eq!(table.len(), 1, "one table named threads");
        assert!(!indexes.is_empty(), "threads has its primary key's index");
        let program = program_of(db, sql);
        let opened = |on: &HashSet<i64>| -> Vec<i64> {
            program.iter().filter(|(op, _, p2)| op == "OpenRead" && on.contains(p2)).map(|(_, p1, _)| *p1).collect()
        };
        (opened(&table), opened(&indexes))
    }

    /// A file made before the list of tools (and what came after it) were
    /// columns of `threads`, opened: each is added at the end of the row, so
    /// the list is at 14. Its one thread is followed.
    fn older_store() -> (Store, std::path::PathBuf, ThreadRow) {
        let dir = std::env::temp_dir().join(format!("pill-node-store-older-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("node.sqlite3");
        let mut ids = IdGen::new();
        let a = row(&mut ids);
        {
            let db = Connection::open(&path).unwrap();
            db.execute_batch(
                "CREATE TABLE threads (thread TEXT PRIMARY KEY, chat TEXT NOT NULL UNIQUE, title TEXT NOT NULL, harness TEXT NOT NULL, \
                 model TEXT, folder TEXT NOT NULL, parent TEXT, token TEXT, acked INTEGER NOT NULL DEFAULT 0, merge TEXT NOT NULL DEFAULT '{}', \
                 quiet_after_ms INTEGER, created_at INTEGER NOT NULL, live INTEGER NOT NULL DEFAULT 0)",
            )
            .unwrap();
            db.execute(
                "INSERT INTO threads (thread, chat, title, harness, folder, created_at, live) VALUES (?1, ?2, 'Older', 'p', '/tmp', 4, 1)",
                params![a.thread.as_str(), a.chat],
            )
            .unwrap();
        }
        let store = Store::open(&path).unwrap();
        assert_eq!(tools_at(&store.db()), 14);
        (store, dir, a)
    }

    /// Whether a thread is here is told by its primary key's index alone:
    /// its program opens a cursor on an index of `threads` and none on the
    /// table's own rows, so no row (nor its list of tools) is read; on a
    /// file made afresh and on one made before the list was a column, on
    /// both connections. The same look for the whole row opens the table
    /// and reads past the list (`effort`), so the check cannot pass for
    /// want of reading anything.
    #[test]
    fn whether_a_thread_is_here_is_told_by_its_primary_keys_index_alone() {
        let check = |db: &Connection| {
            let (table, index) = threads_cursors(db, THREAD_EXISTS_SQL);
            assert!(table.is_empty(), "{THREAD_EXISTS_SQL} opens the table's own rows: cursors {table:?}");
            assert!(!index.is_empty(), "{THREAD_EXISTS_SQL} opens no index of threads");
            let whole = format!("SELECT {} FROM threads WHERE thread = ?1", Store::THREAD_COLUMNS);
            let (table, _) = threads_cursors(db, &whole);
            assert!(!table.is_empty(), "the whole row's look opens the table");
            let tools = tools_at(db);
            let columns = threads_columns_read(db, &whole);
            assert!(columns.iter().any(|&at| at > tools), "the whole row's look reads past the list: {columns:?} (tools at {tools})");
        };
        let (store, dir) = store();
        check(&store.db());
        check(&store.scan());
        drop(store);
        let _ = std::fs::remove_dir_all(dir);

        let (store, dir, a) = older_store();
        check(&store.db());
        check(&store.scan());
        bloat(&store, &a.thread);
        assert!(store.thread_exists(&a.thread).unwrap());
        assert_eq!(store.thread(&a.thread).unwrap().unwrap().effort.as_deref(), Some("high"));
        drop(store);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `thread_exists` says what `thread` finds: no for a thread never here
    /// or forgotten, yes for one whose row holds a large list (and an effort
    /// past it) and for a helper, and no for a row whose id is written
    /// otherwise (lower case), as `thread` finds none either.
    #[test]
    fn whether_a_thread_is_here_is_what_its_whole_row_says() {
        let (store, dir) = store();
        let mut ids = IdGen::new();
        let unknown = row(&mut ids);
        assert!(!store.thread_exists(&unknown.thread).unwrap());
        assert!(store.thread(&unknown.thread).unwrap().is_none());

        let big = row(&mut ids);
        store.add_thread(&big).unwrap();
        bloat(&store, &big.thread);
        assert!(store.thread_exists(&big.thread).unwrap());
        assert_eq!(store.thread(&big.thread).unwrap().unwrap().effort.as_deref(), Some("high"));
        assert!(row_bytes(&store, &big.thread) > 256 * 1024, "the list stays whole");

        let helper = ThreadRow { parent: Some(big.thread.clone()), ..row(&mut ids) };
        store.add_thread(&helper).unwrap();
        assert!(store.thread_exists(&helper.thread).unwrap());
        assert!(store.thread(&helper.thread).unwrap().is_some());

        store.forget_thread(&big.thread).unwrap();
        assert!(!store.thread_exists(&big.thread).unwrap());
        assert!(store.thread(&big.thread).unwrap().is_none());
        assert!(store.thread_exists(&helper.thread).unwrap(), "only the forgotten thread goes");

        let lower = row(&mut ids);
        store.add_thread(&lower).unwrap();
        let written = lower.thread.as_str().to_lowercase();
        assert_ne!(written, lower.thread.as_str(), "the id has letters to lower");
        store.db().execute("UPDATE threads SET thread = ?2 WHERE thread = ?1", params![lower.thread.as_str(), written]).unwrap();
        assert!(!store.thread_exists(&lower.thread).unwrap());
        assert!(store.thread(&lower.thread).unwrap().is_none(), "the same as the whole row's look");
        drop(store);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The row a follower is started from is read on the walks' connection:
    /// whole (its large list, and the effort past it), never waiting on a
    /// write under way on `db` (and reading only what was committed), never
    /// noting its folder, and none for a thread not here, forgotten, or
    /// written with another id (lower case). The same on `db` alone.
    #[test]
    fn a_followers_row_is_read_whole_on_the_walks_connection() {
        let (mut store, dir) = store();
        assert!(store.scan_db.is_some());
        let check = |store: &Store| {
            let mut ids = IdGen::new();
            let a = row(&mut ids);
            store.add_thread(&a).unwrap();
            bloat(store, &a.thread);
            store.folders_mut().clear();
            let read = store.thread_for_follow(&a.thread).unwrap().expect("its row");
            assert_eq!((read.thread.clone(), read.chat.clone(), read.effort.as_deref()), (a.thread.clone(), a.chat.clone(), Some("high")));
            let on_db = store.thread(&a.thread).unwrap().expect("its row on db");
            assert_eq!(format!("{read:?}"), format!("{on_db:?}"), "the same row as a look at it on db");
            store.folders_mut().clear();
            assert!(store.thread_for_follow(&a.thread).unwrap().is_some());
            assert_eq!(store.thread_folder_cached(&a.thread), None, "its folder is not noted");

            let unknown = row(&mut ids);
            assert!(store.thread_for_follow(&unknown.thread).unwrap().is_none());

            let lower = row(&mut ids);
            store.add_thread(&lower).unwrap();
            let written = lower.thread.as_str().to_lowercase();
            assert_ne!(written, lower.thread.as_str());
            store.db().execute("UPDATE threads SET thread = ?2 WHERE thread = ?1", params![lower.thread.as_str(), written]).unwrap();
            assert!(store.thread_for_follow(&lower.thread).unwrap().is_none(), "as a look at it on db finds none");

            let gone = row(&mut ids);
            store.add_thread(&gone).unwrap();
            assert!(store.thread_for_follow(&gone.thread).unwrap().is_some());
            store.forget_thread(&gone.thread).unwrap();
            assert!(store.thread_for_follow(&gone.thread).unwrap().is_none());
            a
        };
        let a = check(&store);
        // A write open on `db`, nothing committed: the read goes on beside
        // it and sees what was committed alone.
        let db = store.hold_db_for_test();
        db.execute_batch("BEGIN IMMEDIATE").unwrap();
        db.execute("UPDATE threads SET effort = 'low', title = 'Uncommitted' WHERE thread = ?1", [a.thread.as_str()]).unwrap();
        let store_ref = &store;
        let thread = a.thread.clone();
        let done = done_while_held(db, move || {
            let read = store_ref.thread_for_follow(&thread).unwrap().expect("its row");
            assert_eq!((read.effort.as_deref(), read.title.as_str()), (Some("high"), "A thread"), "nothing uncommitted is read");
        });
        store.db().execute_batch("ROLLBACK").unwrap();
        assert!(done, "the follower's read waited on a write under way on db");

        // On the node's own connection alone.
        store.scan_db = None;
        check(&store);
        drop(store);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Where `tools` is in `threads`' rows.
    fn tools_at(db: &Connection) -> i64 {
        db.query_row("SELECT cid FROM pragma_table_info('threads') WHERE name = 'tools'", [], |row| row.get(0)).unwrap()
    }

    /// The startup walks read no column at or past each row's list of tools
    /// (so never the list's overflow pages), by their own SQL's program: on
    /// a file made afresh and on one made before the list was a column. A
    /// read of `effort` (as the whole-row walks do) is seen past it, so the
    /// check cannot pass for want of reading anything.
    #[test]
    fn the_startup_walks_read_no_column_at_or_past_the_list_of_tools() {
        let check = |db: &Connection| {
            let tools = tools_at(db);
            for sql in [STARTUP_THREADS_SQL, LIVE_THREAD_IDS_SQL, THREAD_LINES_SQL] {
                let columns = threads_columns_read(db, sql);
                assert!(columns.iter().all(|&at| at < tools), "{sql} reads columns {columns:?}, the list of tools is at {tools}");
            }
            let effort = threads_columns_read(db, "SELECT effort FROM threads");
            assert!(effort.iter().any(|&at| at > tools), "a read of effort is past the list: {effort:?} (tools at {tools})");
            let whole = threads_columns_read(db, &format!("SELECT {} FROM threads ORDER BY created_at, thread", Store::THREAD_COLUMNS));
            assert!(whole.iter().any(|&at| at > tools), "the whole-row walk reads past the list: {whole:?}");
        };
        // Made afresh.
        let (store, dir) = store();
        check(&store.db());
        check(&store.scan());
        drop(store);
        let _ = std::fs::remove_dir_all(dir);

        // Made before the list (and what came after it) were columns.
        let (store, dir, a) = older_store();
        check(&store.db());
        check(&store.scan());
        bloat(&store, &a.thread);
        assert_eq!(store.startup_threads().unwrap(), [StartupThread { thread: a.thread.clone(), chat: a.chat.clone(), parent: None }]);
        assert_eq!(store.live_thread_ids().unwrap(), std::slice::from_ref(&a.thread));
        assert_eq!(store.thread(&a.thread).unwrap().unwrap().effort.as_deref(), Some("high"));
        drop(store);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The light looks at one thread the runtime's workers make (a chat's
    /// thread id, a thread's parent) find their row by an index and read no
    /// column at or past its list of tools: on a file made afresh and on one
    /// made before the list was a column, on both connections. The same
    /// looks for the whole row read past the list, so the check cannot pass
    /// for want of reading anything.
    #[test]
    fn the_light_looks_at_one_thread_read_by_index_and_before_the_list_of_tools() {
        let check = |db: &Connection| {
            let tools = tools_at(db);
            for sql in [THREAD_ID_OF_CHAT_SQL, THREAD_PARENT_SQL] {
                let (_, index) = threads_cursors(db, sql);
                assert!(!index.is_empty(), "{sql} opens no index of threads");
                let columns = threads_columns_read(db, sql);
                assert!(columns.iter().all(|&at| at < tools), "{sql} reads columns {columns:?}, the list of tools is at {tools}");
            }
            for column in ["chat", "thread"] {
                let whole = format!("SELECT {} FROM threads WHERE {column} = ?1", Store::THREAD_COLUMNS);
                let columns = threads_columns_read(db, &whole);
                assert!(columns.iter().any(|&at| at > tools), "the whole row's look reads past the list: {columns:?} (tools at {tools})");
            }
        };
        let (store, dir) = store();
        check(&store.db());
        check(&store.scan());
        drop(store);
        let _ = std::fs::remove_dir_all(dir);

        let (store, dir, a) = older_store();
        check(&store.db());
        check(&store.scan());
        bloat(&store, &a.thread);
        assert_eq!(store.thread_id_of_chat(&a.chat).unwrap(), Some(a.thread.clone()));
        assert_eq!(store.thread_parent(&a.thread).unwrap(), None);
        assert_eq!(store.thread(&a.thread).unwrap().unwrap().effort.as_deref(), Some("high"));
        drop(store);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `thread_id_of_chat` says what `thread_of_chat` finds, the id alone:
    /// none for a chat never here or a thread forgotten, the id for a row
    /// holding a large list (and an effort past it) and for a helper, and an
    /// error for an id stored that is no thread id. Its folder is not
    /// noted, and it never waits on a walk held on the other connection.
    #[test]
    fn a_chats_thread_id_is_what_its_whole_row_says() {
        let (store, dir) = store();
        assert!(store.scan_db.is_some());
        let mut ids = IdGen::new();
        let unknown = row(&mut ids);
        assert_eq!(store.thread_id_of_chat(&unknown.chat).unwrap(), None);
        assert!(store.thread_of_chat(&unknown.chat).unwrap().is_none());

        let big = row(&mut ids);
        store.add_thread(&big).unwrap();
        bloat(&store, &big.thread);
        let whole = store.thread_of_chat(&big.chat).unwrap().expect("its row");
        assert_eq!(whole.effort.as_deref(), Some("high"));
        assert_eq!(store.thread_id_of_chat(&big.chat).unwrap(), Some(whole.thread));
        assert!(row_bytes(&store, &big.thread) > 256 * 1024, "the list stays whole");

        let helper = ThreadRow { parent: Some(big.thread.clone()), ..row(&mut ids) };
        store.add_thread(&helper).unwrap();
        bloat(&store, &helper.thread);
        let whole = store.thread_of_chat(&helper.chat).unwrap().expect("the helper's row");
        assert_eq!(store.thread_id_of_chat(&helper.chat).unwrap(), Some(whole.thread));

        store.folders_mut().clear();
        assert_eq!(store.thread_id_of_chat(&big.chat).unwrap(), Some(big.thread.clone()));
        assert_eq!(store.thread_folder_cached(&big.thread), None, "its folder is not noted");

        // Mid-walk on the other connection: the look goes on beside it.
        let scan = store.scan();
        scan.execute_batch("BEGIN").unwrap();
        let _: i64 = scan.query_row("SELECT COUNT(*) FROM threads WHERE live = 1", [], |row| row.get(0)).unwrap();
        let store_ref = &store;
        let (chat, thread) = (big.chat.clone(), big.thread.clone());
        let done = done_while_held(scan, move || {
            assert_eq!(store_ref.thread_id_of_chat(&chat).unwrap(), Some(thread));
        });
        store.scan().execute_batch("COMMIT").unwrap();
        assert!(done, "a held walk held up the look at a chat's thread");

        store.forget_thread(&big.thread).unwrap();
        assert_eq!(store.thread_id_of_chat(&big.chat).unwrap(), None);
        assert!(store.thread_of_chat(&big.chat).unwrap().is_none());
        assert_eq!(store.thread_id_of_chat(&helper.chat).unwrap(), Some(helper.thread.clone()), "only the forgotten thread goes");

        let bad = row(&mut ids);
        store.add_thread(&bad).unwrap();
        store.db().execute("UPDATE threads SET thread = 'not-a-thread' WHERE thread = ?1", [bad.thread.as_str()]).unwrap();
        let err = store.thread_id_of_chat(&bad.chat).expect_err("an id that is not a thread id");
        assert!(format!("{err:#}").contains("not a thread id: not-a-thread"), "{err:#}");
        assert!(store.thread_of_chat(&bad.chat).is_err(), "as the whole row's look refuses it");

        // A row whose id reads but another column does not (a parent that is
        // no thread id): the light look finds its id, where the whole row's
        // look fails, so a chat with a row here is never taken for unknown.
        let odd = row(&mut ids);
        store.add_thread(&odd).unwrap();
        store.db().execute("UPDATE threads SET parent = 'not-a-thread' WHERE thread = ?1", [odd.thread.as_str()]).unwrap();
        assert_eq!(store.thread_id_of_chat(&odd.chat).unwrap(), Some(odd.thread.clone()));
        let err = store.thread_of_chat(&odd.chat).expect_err("a parent that is not a thread id");
        assert!(format!("{err:#}").contains("not a thread id: not-a-thread"), "{err:#}");
        drop(store);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `thread_parent` says what `thread` finds of a row's parent: none for
    /// a thread never here, forgotten, with no parent, or written with
    /// another id (lower case); the parent of a helper whose row holds a
    /// large list; and an error for a parent that is no thread id, as
    /// `thread` refuses it. Its folder is not noted, and it never waits on
    /// a walk held on the other connection.
    #[test]
    fn a_threads_parent_is_what_its_whole_row_says() {
        let (store, dir) = store();
        assert!(store.scan_db.is_some());
        let mut ids = IdGen::new();
        let unknown = row(&mut ids);
        assert_eq!(store.thread_parent(&unknown.thread).unwrap(), None);

        let top = row(&mut ids);
        store.add_thread(&top).unwrap();
        bloat(&store, &top.thread);
        assert_eq!(store.thread(&top.thread).unwrap().unwrap().parent, None);
        assert_eq!(store.thread_parent(&top.thread).unwrap(), None, "a thread with no parent");

        let helper = ThreadRow { parent: Some(top.thread.clone()), ..row(&mut ids) };
        store.add_thread(&helper).unwrap();
        bloat(&store, &helper.thread);
        let whole = store.thread(&helper.thread).unwrap().expect("the helper's row");
        assert_eq!(whole.effort.as_deref(), Some("high"));
        assert_eq!(store.thread_parent(&helper.thread).unwrap(), whole.parent);
        assert_eq!(store.thread_parent(&helper.thread).unwrap(), Some(top.thread.clone()));
        assert!(row_bytes(&store, &helper.thread) > 256 * 1024, "the list stays whole");

        store.folders_mut().clear();
        assert_eq!(store.thread_parent(&helper.thread).unwrap(), Some(top.thread.clone()));
        assert_eq!(store.thread_folder_cached(&helper.thread), None, "its folder is not noted");

        // Mid-walk on the other connection: the look goes on beside it.
        let scan = store.scan();
        scan.execute_batch("BEGIN").unwrap();
        let _: i64 = scan.query_row("SELECT COUNT(*) FROM threads WHERE live = 1", [], |row| row.get(0)).unwrap();
        let store_ref = &store;
        let (thread, parent) = (helper.thread.clone(), top.thread.clone());
        let done = done_while_held(scan, move || {
            assert_eq!(store_ref.thread_parent(&thread).unwrap(), Some(parent));
        });
        store.scan().execute_batch("COMMIT").unwrap();
        assert!(done, "a held walk held up the look at a thread's parent");

        let lower = ThreadRow { parent: Some(top.thread.clone()), ..row(&mut ids) };
        store.add_thread(&lower).unwrap();
        let written = lower.thread.as_str().to_lowercase();
        assert_ne!(written, lower.thread.as_str(), "the id has letters to lower");
        store.db().execute("UPDATE threads SET thread = ?2 WHERE thread = ?1", params![lower.thread.as_str(), written]).unwrap();
        assert_eq!(store.thread_parent(&lower.thread).unwrap(), None);
        assert!(store.thread(&lower.thread).unwrap().is_none(), "the same as the whole row's look");

        let gone = ThreadRow { parent: Some(top.thread.clone()), ..row(&mut ids) };
        store.add_thread(&gone).unwrap();
        assert!(store.thread_parent(&gone.thread).unwrap().is_some());
        store.forget_thread(&gone.thread).unwrap();
        assert_eq!(store.thread_parent(&gone.thread).unwrap(), None);

        let bad = row(&mut ids);
        store.add_thread(&bad).unwrap();
        store.db().execute("UPDATE threads SET parent = 'not-a-thread' WHERE thread = ?1", [bad.thread.as_str()]).unwrap();
        let err = store.thread_parent(&bad.thread).expect_err("a parent that is not a thread id");
        assert!(format!("{err:#}").contains("not a thread id: not-a-thread"), "{err:#}");
        assert!(store.thread(&bad.thread).is_err(), "as the whole row's look refuses it");
        drop(store);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A thread's parent is in memory from the moment its row is made or read
    /// on `db`, as the row says it, and is unknown (never none) for a thread
    /// never here, forgotten, not looked at since the store was opened, or
    /// whose parent does not read. A row already here keeps its own, a walk on
    /// the other connection notes nothing, and the look never waits on `db`.
    #[test]
    fn a_threads_parent_in_memory_is_its_rows_or_unknown() {
        let (store, dir) = store();
        let mut ids = IdGen::new();
        let unknown = row(&mut ids);
        assert_eq!(store.thread_parent_cached(&unknown.thread), CachedParent::Unknown, "never here");
        assert_eq!(store.thread_parent(&unknown.thread).unwrap(), None);
        assert!(store.thread(&unknown.thread).unwrap().is_none());
        assert_eq!(store.thread_parent_cached(&unknown.thread), CachedParent::Unknown, "a look that finds no row notes none");

        let top = row(&mut ids);
        store.add_thread(&top).unwrap();
        assert_eq!(store.thread_parent_cached(&top.thread), CachedParent::None);
        let helper = ThreadRow { parent: Some(top.thread.clone()), ..row(&mut ids) };
        store.add_thread(&helper).unwrap();
        assert_eq!(store.thread_parent_cached(&helper.thread), CachedParent::Some(top.thread.clone()));

        // Added again under another parent, or none: the row stays, and so
        // does what is noted; nor is anything noted where nothing was.
        for parent in [None, Some(unknown.thread.clone())] {
            store.add_thread(&ThreadRow { parent, ..helper.clone() }).unwrap();
            assert_eq!(store.thread_parent_cached(&helper.thread), CachedParent::Some(top.thread.clone()));
        }
        store.uncache_parent_for_test(&helper.thread);
        store.add_thread(&ThreadRow { parent: None, ..helper.clone() }).unwrap();
        assert_eq!(store.thread_parent_cached(&helper.thread), CachedParent::Unknown, "what was asked for is not what the row says");

        // Each look on `db` notes what the row says; none on the other
        // connection, nor one that reads no parent, does.
        assert!(store.thread_for_follow(&helper.thread).unwrap().is_some());
        assert!(store.threads().unwrap().iter().any(|row| row.thread == helper.thread));
        store.startup_threads().unwrap();
        store.thread_folder(&helper.thread).unwrap();
        assert_eq!(store.thread_parent_cached(&helper.thread), CachedParent::Unknown);
        assert_eq!(store.thread_parent(&helper.thread).unwrap(), Some(top.thread.clone()));
        assert_eq!(store.thread_parent_cached(&helper.thread), CachedParent::Some(top.thread.clone()));
        for by_chat in [false, true] {
            for row in [&helper, &top] {
                store.uncache_parent_for_test(&row.thread);
                let read = if by_chat { store.thread_of_chat(&row.chat) } else { store.thread(&row.thread) };
                assert_eq!(read.unwrap().expect("its row").parent, row.parent);
            }
            assert_eq!(store.thread_parent_cached(&helper.thread), CachedParent::Some(top.thread.clone()));
            assert_eq!(store.thread_parent_cached(&top.thread), CachedParent::None);
        }

        // A row changed past the store: the next look on `db` puts right what
        // was noted, and drops it where the parent does not read.
        let set_parent = |parent: Option<&str>| {
            assert_eq!(store.db().execute("UPDATE threads SET parent = ?2 WHERE thread = ?1", params![helper.thread.as_str(), parent]).unwrap(), 1);
        };
        set_parent(None);
        assert_eq!(store.thread_parent(&helper.thread).unwrap(), None);
        assert_eq!(store.thread_parent_cached(&helper.thread), CachedParent::None);
        set_parent(Some(top.thread.as_str()));
        assert!(store.thread(&helper.thread).unwrap().is_some());
        assert_eq!(store.thread_parent_cached(&helper.thread), CachedParent::Some(top.thread.clone()));
        set_parent(Some("not-a-thread"));
        assert!(store.thread_parent(&helper.thread).is_err());
        assert_eq!(store.thread_parent_cached(&helper.thread), CachedParent::Unknown, "a parent that does not read");
        set_parent(Some(top.thread.as_str()));
        store.thread_parent(&helper.thread).unwrap();

        // The whole row's look drops it too, where the parent does not read
        // or the row is gone past the store; a look by its chat names no
        // thread to drop.
        set_parent(Some("not-a-thread"));
        assert!(store.thread_of_chat(&helper.chat).is_err());
        assert_eq!(store.thread_parent_cached(&helper.thread), CachedParent::Some(top.thread.clone()), "looked for by its chat");
        assert!(store.thread(&helper.thread).is_err());
        assert_eq!(store.thread_parent_cached(&helper.thread), CachedParent::Unknown, "a whole row that does not read");
        assert_eq!(store.thread_parent_cached(&top.thread), CachedParent::None, "only the thread looked for goes");
        set_parent(Some(top.thread.as_str()));
        let gone = ThreadRow { parent: Some(top.thread.clone()), ..row(&mut ids) };
        store.add_thread(&gone).unwrap();
        assert_eq!(store.db().execute("DELETE FROM threads WHERE thread = ?1", [gone.thread.as_str()]).unwrap(), 1);
        assert_eq!(store.thread_parent_cached(&gone.thread), CachedParent::Some(top.thread.clone()), "not looked at since");
        assert!(store.thread(&gone.thread).unwrap().is_none());
        assert_eq!(store.thread_parent_cached(&gone.thread), CachedParent::Unknown, "a whole row not here");
        store.thread_parent(&helper.thread).unwrap();

        // From memory while `db` is held by someone else.
        let store_ref = &store;
        let (thread, parent) = (helper.thread.clone(), top.thread.clone());
        assert!(done_while_held(store.db(), move || {
            assert_eq!(store_ref.thread_parent_cached(&thread), CachedParent::Some(parent));
        }));

        // Forgotten: unknown, and so it stays however it is looked for; made
        // again, it has the parent it is made with.
        store.forget_thread(&helper.thread).unwrap();
        assert_eq!(store.thread_parent_cached(&helper.thread), CachedParent::Unknown);
        assert_eq!(store.thread_parent(&helper.thread).unwrap(), None);
        assert_eq!(store.thread_parent_cached(&helper.thread), CachedParent::Unknown);
        assert_eq!(store.thread_parent_cached(&top.thread), CachedParent::None, "only the forgotten thread goes");
        store.add_thread(&ThreadRow { parent: None, ..helper.clone() }).unwrap();
        assert_eq!(store.thread_parent_cached(&helper.thread), CachedParent::None);

        // A row gone past the store.
        assert_eq!(store.db().execute("DELETE FROM threads WHERE thread = ?1", [helper.thread.as_str()]).unwrap(), 1);
        assert_eq!(store.thread_parent(&helper.thread).unwrap(), None);
        assert_eq!(store.thread_parent_cached(&helper.thread), CachedParent::Unknown, "a row not here");

        // Opened again: nothing is known until it is looked at.
        drop(store);
        let store = Store::open(&dir.join("node.sqlite3")).unwrap();
        assert_eq!(store.thread_parent_cached(&top.thread), CachedParent::Unknown);
        drop(store);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The three-way look tells a row not here (never, forgotten, or gone past
    /// the store) from one that names no parent, which `thread_parent` answers
    /// alike; and notes, or drops, what the row says each time.
    #[test]
    fn a_row_not_here_is_told_from_one_with_no_parent() {
        let (store, dir) = store();
        let mut ids = IdGen::new();
        let looked = |thread: &ThreadId, says: ThreadParent, noted: CachedParent, what: &str| {
            assert_eq!(store.thread_parent_lookup(thread).unwrap(), says, "{what}");
            assert_eq!(store.thread_parent_cached(thread), noted, "{what}");
            let parent = match says {
                ThreadParent::Some(parent) => Some(parent),
                ThreadParent::Missing | ThreadParent::None => None,
            };
            assert_eq!(store.thread_parent(thread).unwrap(), parent, "{what}");
            assert_eq!(store.thread_parent_cached(thread), noted, "{what}");
        };
        looked(&row(&mut ids).thread, ThreadParent::Missing, CachedParent::Unknown, "never here");

        let top = row(&mut ids);
        store.add_thread(&top).unwrap();
        let helper = ThreadRow { parent: Some(top.thread.clone()), ..row(&mut ids) };
        store.add_thread(&helper).unwrap();
        for cold in [false, true] {
            if cold {
                store.uncache_parent_for_test(&top.thread);
                store.uncache_parent_for_test(&helper.thread);
            }
            looked(&top.thread, ThreadParent::None, CachedParent::None, "no parent");
            looked(&helper.thread, ThreadParent::Some(top.thread.clone()), CachedParent::Some(top.thread.clone()), "a parent");
        }

        // The parent forgotten: its helper's row names it still.
        store.forget_thread(&top.thread).unwrap();
        looked(&top.thread, ThreadParent::Missing, CachedParent::Unknown, "forgotten");
        looked(&helper.thread, ThreadParent::Some(top.thread.clone()), CachedParent::Some(top.thread.clone()), "its parent forgotten");

        store.db().execute("UPDATE threads SET parent = 'not-a-thread' WHERE thread = ?1", [helper.thread.as_str()]).unwrap();
        assert!(store.thread_parent_lookup(&helper.thread).is_err());
        assert_eq!(store.thread_parent_cached(&helper.thread), CachedParent::Unknown, "a parent that does not read");
        store.db().execute("UPDATE threads SET parent = NULL WHERE thread = ?1", [helper.thread.as_str()]).unwrap();
        looked(&helper.thread, ThreadParent::None, CachedParent::None, "no parent now");
        store.db().execute("DELETE FROM threads WHERE thread = ?1", [helper.thread.as_str()]).unwrap();
        looked(&helper.thread, ThreadParent::Missing, CachedParent::Unknown, "gone past the store");
        drop(store);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// How many bytes a thread's row holds of its list.
    fn row_bytes(store: &Store, thread: &ThreadId) -> i64 {
        store.db().query_row("SELECT octet_length(tools) FROM threads WHERE thread = ?1", [thread.as_str()], |row| row.get(0)).unwrap()
    }

    /// Writes a row as a binary from before does: the list alone, whatever
    /// hash is left beside it.
    fn write_as_before(store: &Store, thread: &ThreadId, text: &str) {
        store.db().execute("UPDATE threads SET tools = ?2 WHERE thread = ?1", params![thread.as_str(), text]).unwrap();
    }

    /// Past its trial, a binary writes a thread's row without its list and
    /// serves it the list the row names, whole or by hash. A row a binary
    /// from before writes after (a rollback, then a roll forward) holds its
    /// list again, and is served that list, never the one the stale hash
    /// names.
    #[test]
    fn past_its_trial_a_row_is_written_without_its_list_and_served_the_one_it_names() {
        let (store, dir) = store();
        let mut ids = IdGen::new();
        let (a, b) = (row(&mut ids), row(&mut ids));
        store.add_thread(&a).unwrap();
        store.add_thread(&b).unwrap();
        assert!(!store.contracting(), "not before it is allowed");
        store.allow_contract();
        assert!(store.contracting());
        let tools = vec![spec("look"), spec("post")];
        store.set_tools(&a.thread, &tools).unwrap();
        assert_eq!(row_bytes(&store, &a.thread), 0, "the row is left without it");
        assert_eq!(store.tools(&a.thread).unwrap(), tools);
        let other = vec![spec("look")];
        let hash = tool_catalog_hash(&other);
        assert!(store.set_tools_ref(&b.thread, &hash).unwrap_err().to_string().starts_with(TOOL_CATALOG_MISSING));
        store.put_catalog(&hash, &other).unwrap();
        store.set_tools_ref(&b.thread, &hash).unwrap();
        assert_eq!(row_bytes(&store, &b.thread), 0);
        assert_eq!(store.tools(&b.thread).unwrap(), other);
        // The list a hash names gains a field it lacked: every thread named
        // by it is served the list with it.
        let mut now = other.clone();
        now[0].reads = true;
        store.put_catalog(&hash, &now).unwrap();
        assert!(store.tools(&b.thread).unwrap()[0].reads);
        // A binary from before writes b's row; rolled forward, b is served
        // what it wrote, and the tidying keeps the list a's row names.
        let newer = vec![spec("ask")];
        write_as_before(&store, &b.thread, &serde_json::to_string(&newer).unwrap());
        assert_eq!(store.tools(&b.thread).unwrap(), newer, "the row's own list, not the stale hash's");
        store.tidy();
        assert_eq!(store.tools(&a.thread).unwrap(), tools, "the list a row without one names is kept");
        // A row that names a list no longer held reads as none.
        store.db().execute_batch("DELETE FROM tool_catalogs").unwrap();
        assert!(store.tools(&a.thread).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The contract step: nothing before it is allowed; then each row that
    /// holds a list (word for word the one it names, one a binary from
    /// before wrote with no hash or a stale one) is left without it and
    /// served the same, over more than one batch; a list that cannot be
    /// read stays in its row; done again, nothing changes; and the lists
    /// the rows name outlive the tidying.
    #[test]
    fn the_contract_step_empties_each_row_of_a_list_it_can_name_once() {
        let (store, dir) = store();
        let mut ids = IdGen::new();
        let named = vec![spec("look"), spec("post")];
        let mut rows = Vec::new();
        // More than one batch of rows, each holding its list whole as a
        // binary on trial (or from before) wrote it.
        for _ in 0..NAMED_BATCH as usize + 1 {
            let thread = row(&mut ids);
            store.add_thread(&thread).unwrap();
            store.set_tools(&thread.thread, &named).unwrap();
            rows.push(thread);
        }
        let (bare, stale, unreadable, none) = (row(&mut ids), row(&mut ids), row(&mut ids), row(&mut ids));
        for thread in [&bare, &stale, &unreadable, &none] {
            store.add_thread(thread).unwrap();
        }
        let own = vec![spec("own")];
        write_as_before(&store, &bare.thread, &serde_json::to_string(&own).unwrap());
        store.set_tools(&stale.thread, &named).unwrap();
        let rewritten = vec![spec("rewritten")];
        write_as_before(&store, &stale.thread, &serde_json::to_string(&rewritten).unwrap());
        write_as_before(&store, &unreadable.thread, "not a list");
        assert!(row_bytes(&store, &rows[0].thread) > 2, "whole while on trial");

        assert_eq!(store.contract_tools().unwrap(), 0, "nothing on trial");
        assert!(row_bytes(&store, &rows[0].thread) > 2);
        store.allow_contract();
        assert_eq!(store.contract_tools().unwrap(), rows.len() + 2);
        for thread in &rows {
            assert_eq!(row_bytes(&store, &thread.thread), 0);
            assert_eq!(store.tools(&thread.thread).unwrap(), named);
        }
        for (thread, list) in [(&bare, &own), (&stale, &rewritten)] {
            assert_eq!(row_bytes(&store, &thread.thread), 0);
            assert_eq!(store.tools(&thread.thread).unwrap(), *list);
        }
        assert_eq!(write_back(&store, &unreadable.thread), "not a list", "a list that cannot be read stays");
        assert!(store.tools(&unreadable.thread).unwrap().is_empty());
        assert!(store.tools(&none.thread).unwrap().is_empty());
        assert_eq!(store.contract_tools().unwrap(), 0, "done once");

        // Another start: the lists the rows name are kept, the one no row
        // names any longer goes.
        drop(store);
        let store = Store::open(&dir.join("node.sqlite3")).unwrap();
        store.allow_contract();
        assert_eq!(store.contract_tools().unwrap(), 0);
        assert_eq!(store.tidy().forgotten, Some(0), "every list kept is one a row names");
        assert_eq!(store.tools(&rows[NAMED_BATCH as usize].thread).unwrap(), named);
        assert_eq!(store.tools(&bare.thread).unwrap(), own);
        assert_eq!(store.tools(&stale.thread).unwrap(), rewritten);
        let _ = std::fs::remove_dir_all(dir);
    }

    fn write_back(store: &Store, thread: &ThreadId) -> String {
        store.db().query_row("SELECT tools FROM threads WHERE thread = ?1", [thread.as_str()], |row| row.get(0)).unwrap()
    }

    /// The tidying's wait for the contract ends once it is allowed.
    #[test]
    fn the_wait_for_the_contract_ends_when_it_is_allowed() {
        let (store, dir) = store();
        let store = std::sync::Arc::new(store);
        let waiting = {
            let store = store.clone();
            std::thread::spawn(move || store.wait_contract())
        };
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert!(!waiting.is_finished());
        store.allow_contract();
        waiting.join().unwrap();
        store.wait_contract();
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The hello names a list held only when this binary would hold the
    /// same under its hash: one it kept this run, or one from before whose
    /// list reads to its hash; never one kept without a field the hub's
    /// list has. A list named is kept for the rest of the run, though no
    /// thread names it.
    #[test]
    fn the_hello_names_only_lists_this_binary_would_hold_the_same() {
        let (store, dir) = store();
        let mut ids = IdGen::new();
        let a = row(&mut ids);
        store.add_thread(&a).unwrap();
        let tools = vec![spec("look")];
        let hash = tool_catalog_hash(&tools);
        store.set_tools(&a.thread, &tools).unwrap();
        let sent = vec![spec("sent")];
        let sent_hash = tool_catalog_hash(&sent);
        store.put_catalog(&sent_hash, &sent).unwrap();
        // Kept by a binary that lacked `reads`: the hub's list has it.
        let mut hubs = vec![spec("reads")];
        hubs[0].reads = true;
        let lacking = tool_catalog_hash(&hubs);
        store
            .db()
            .execute("INSERT INTO tool_catalogs (hash, tools) VALUES (?1, ?2)", params![lacking, serde_json::to_string(&[spec("reads")]).unwrap()])
            .unwrap();
        let mut expected = vec![hash.clone(), sent_hash.clone()];
        expected.sort();
        assert_eq!(store.held_catalogs(10).unwrap(), expected, "this run's own");
        drop(store);

        let store = Store::open(&dir.join("node.sqlite3")).unwrap();
        assert!(store.held_catalogs(10).unwrap().is_empty(), "none read yet");
        assert_eq!(store.verify_catalogs().unwrap(), 2);
        assert_eq!(store.held_catalogs(10).unwrap(), expected, "never the list without its field");
        assert_eq!(store.held_catalogs(1).unwrap().len(), 1);
        // Named in the hello, so kept though no thread names it.
        assert_eq!(store.tidy().forgotten, Some(1), "only the list without its field");
        assert!(store.has_catalog(&sent_hash).unwrap());
        assert!(!store.has_catalog(&lacking).unwrap());
        // Sent again by the hub, with the field: named from then on.
        store.put_catalog(&lacking, &hubs).unwrap();
        assert!(store.held_catalogs(10).unwrap().contains(&lacking));
        let _ = std::fs::remove_dir_all(dir);
    }

    // --- what the file keeps of orders and prompts, and its freed pages -----

    fn pragma(store: &Store, name: &str) -> i64 {
        store.db().pragma_query_value(None, name, |row| row.get(0)).unwrap()
    }

    fn inbox_ids(store: &Store) -> Vec<String> {
        let db = store.db();
        let mut statement = db.prepare("SELECT id FROM inbox ORDER BY rowid").unwrap();
        statement.query_map([], |row| row.get(0)).unwrap().collect::<Result<_, _>>().unwrap()
    }

    /// Orders done before the keep go, over more than one write; one done
    /// since, and every one not done, stay; the unfinished ones are read
    /// through their own index.
    #[test]
    fn orders_done_long_ago_go_a_batch_at_a_time_and_the_rest_stay() {
        let (store, dir) = store();
        let now = 1_000_000_000_000i64;
        let keep = INBOX_KEEP_MS;
        {
            let mut db = store.db();
            let tx = db.transaction().unwrap();
            for n in 0..20 {
                tx.execute("INSERT INTO inbox (id, frame, done, ok, at) VALUES (?1, '', 1, 1, ?2)", params![format!("old{n}"), now - keep - 1 - n]).unwrap();
                if n % 5 == 0 {
                    tx.execute("INSERT INTO inbox (id, frame, done, ok, at) VALUES (?1, '', 1, 1, ?2)", params![format!("recent{n}"), now - keep + 1]).unwrap();
                    tx.execute("INSERT INTO inbox (id, frame, at) VALUES (?1, ?2, ?3)", params![format!("open{n}"), format!("{{\"n\":{n}}}"), n]).unwrap();
                }
            }
            tx.commit().unwrap();
        }
        let indexed: bool = store
            .db()
            .prepare("SELECT 1 FROM sqlite_master WHERE type = 'index' AND name = 'idx_inbox_unfinished'")
            .unwrap()
            .exists([])
            .unwrap();
        assert!(indexed);
        let plan: String = store
            .db()
            .query_row("EXPLAIN QUERY PLAN SELECT frame FROM inbox WHERE done = 0 ORDER BY at, id", [], |row| row.get(3))
            .unwrap();
        assert!(plan.contains("idx_inbox_unfinished"), "{plan}");
        let (pruned, writes) = store.prune_done_inbox_budget(now, keep, 7).unwrap();
        assert_eq!(pruned, 20);
        assert!(writes > 1, "over more than one write: {writes}");
        let left = inbox_ids(&store);
        assert_eq!(left.iter().filter(|id| id.starts_with("old")).count(), 0, "{left:?}");
        assert_eq!(left.iter().filter(|id| id.starts_with("recent")).count(), 4, "{left:?}");
        assert_eq!(left.iter().filter(|id| id.starts_with("open")).count(), 4, "{left:?}");
        assert_eq!(store.unfinished().unwrap(), ["{\"n\":0}", "{\"n\":5}", "{\"n\":10}", "{\"n\":15}"]);
        assert!(matches!(store.take("recent5", "{}", now).unwrap(), Inbox::Done { ok: true, .. }));
        assert!(matches!(store.take("open5", "{}", now).unwrap(), Inbox::Unfinished));
        // Taken long ago and done only now: kept from when it was done.
        store.take("late", "{}", 1).unwrap();
        store.finish("late", true, None).unwrap();
        // Nothing left to let go: nothing written.
        assert_eq!(store.prune_done_inbox_budget(now, keep, 7).unwrap(), (0, 0));
        assert!(matches!(store.take("late", "{}", now).unwrap(), Inbox::Done { ok: true, .. }));
        assert_eq!(store.prune_done_inbox(now).unwrap(), 0);
        // A month on, the recent ones go too; the unfinished never.
        assert_eq!(store.prune_done_inbox(now + 30 * 24 * 3_600_000).unwrap(), 4);
        assert_eq!(store.unfinished().unwrap().len(), 4);
        let _ = std::fs::remove_dir_all(dir);
    }

    fn message(id: &str, steer: bool) -> MessageRow {
        MessageRow {
            id: id.into(),
            sender: "{\"kind\":\"member\"}".into(),
            text: format!("text of {id}"),
            prompt: format!("the opening, then the text of {id}"),
            words: None,
            steer,
            model: Some("m".into()),
            mentions: "[\"hive\"]".into(),
            ephemeral: steer.then_some(false),
            files: "[{\"id\":\"f\"}]".into(),
            via: Some("iMessage".into()),
            in_app: true,
            attachments: vec!["/tmp/a.png".into()],
            via_from: Some("{\"kind\":\"phone\",\"address\":\"+15550199\"}".into()),
            sender_name: Some("Maya".into()),
            silent: false,
            attached: None,
            turn_id: None,
        }
    }

    fn prompt_of(store: &Store, thread: &ThreadId, id: &str) -> String {
        store.message(thread, id).unwrap().unwrap().prompt
    }

    /// A steer's prompt goes once it arrived, a turn's once its turn is
    /// over (or its run refused), never before: everything else in the row
    /// stays, and so does every row.
    #[test]
    fn a_prompt_is_blanked_once_nothing_reads_it_and_the_rest_of_its_row_stays() {
        let (store, dir) = store();
        let mut ids = IdGen::new();
        let a = row(&mut ids);
        store.add_thread(&a).unwrap();
        for (id, steer) in [("turn", false), ("steer", true), ("late", true), ("other", false), ("refused", false)] {
            store.add_message(&a.thread, &message(id, steer)).unwrap();
        }
        // The turn and a steer show in the transcript: the steer's prompt
        // goes, the turn's stays while it runs.
        store.append(&a.thread, &[], &[], &["turn".to_owned(), "steer".to_owned()], &[], "{}").unwrap();
        assert_eq!(prompt_of(&store, &a.thread, "turn"), "the opening, then the text of turn");
        assert_eq!(prompt_of(&store, &a.thread, "steer"), "");
        let waiting: Vec<(String, String)> = store.turns_not_ended(&a.thread).unwrap().into_iter().map(|m| (m.id, m.prompt)).collect();
        assert_eq!(waiting[0], ("turn".to_owned(), "the opening, then the text of turn".to_owned()));
        let steers: Vec<(String, String)> = store.steers_not_arrived(&a.thread).unwrap().into_iter().map(|m| (m.id, m.prompt)).collect();
        assert_eq!(steers, [("late".to_owned(), "the opening, then the text of late".to_owned())]);
        // Seen arrive alone: a steer's goes, a turn's stays.
        store.message_arrived(&a.thread, "late").unwrap();
        store.message_arrived(&a.thread, "other").unwrap();
        assert_eq!(prompt_of(&store, &a.thread, "late"), "");
        assert_eq!(prompt_of(&store, &a.thread, "other"), "the opening, then the text of other");
        // The turn is over.
        store.append(&a.thread, &[], &[], &[], &["turn".to_owned()], "{}").unwrap();
        assert_eq!(prompt_of(&store, &a.thread, "turn"), "");
        // Its run refused: blanked, and it may still run again.
        store.run_refused(&a.thread, "refused").unwrap();
        assert_eq!(prompt_of(&store, &a.thread, "refused"), "");
        assert!(store.message_answered(&a.thread, "refused").unwrap());
        assert!(store.may_run_again(&a.thread, "refused").unwrap());
        store.turn_asked_again(&a.thread, "refused", None).unwrap();
        assert!(!store.message_answered(&a.thread, "refused").unwrap());
        // All else stays, in every row.
        for id in ["turn", "steer", "late", "other", "refused"] {
            let kept = store.message(&a.thread, id).unwrap().unwrap();
            let whole = message(id, kept.steer);
            assert_eq!(
                (&kept.sender, &kept.text, &kept.model, &kept.mentions, &kept.files, &kept.via, kept.in_app, &kept.attachments, kept.ephemeral, &kept.via_from, &kept.sender_name),
                (&whole.sender, &whole.text, &whole.model, &whole.mentions, &whole.files, &whole.via, whole.in_app, &whole.attachments, whole.ephemeral, &whole.via_from, &whole.sender_name),
                "{id}"
            );
        }
        assert!(store.message_answered(&a.thread, "turn").unwrap());
        assert!(!store.may_run_again(&a.thread, "turn").unwrap(), "a turn that ran is never run twice");
        assert!(store.turned_before(&a.thread, "new").unwrap());
        let count: i64 = store.db().query_row("SELECT COUNT(*) FROM messages", [], |row| row.get(0)).unwrap();
        assert_eq!(count, 5);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The prompts kept from before are blanked once for each file, a
    /// batch at a time, only those no one reads; a step of the tidying that
    /// fails keeps neither the others nor the node from running.
    #[test]
    fn prompts_kept_from_before_are_blanked_once_in_batches_and_alone_if_they_fail() {
        let (store, dir) = store();
        let path = dir.join("node.sqlite3");
        let mut ids = IdGen::new();
        let a = row(&mut ids);
        store.add_thread(&a).unwrap();
        // As a binary from before left them: every prompt whole.
        // (steer, arrived, answered) -> blanked
        let kinds = [
            ((0, 0, 0), false),
            ((0, 1, 0), false),
            ((0, 0, 1), true),
            ((0, 1, 1), true),
            ((1, 0, 0), false),
            ((1, 1, 0), true),
            // A steer whose turn ended before it arrived is still given at
            // the next start: kept.
            ((1, 0, 1), false),
        ];
        let prompt = "p".repeat(300);
        {
            let mut db = store.db();
            let tx = db.transaction().unwrap();
            for round in 0..3 {
                for (n, ((steer, arrived, answered), _)) in kinds.iter().enumerate() {
                    tx.execute(
                        "INSERT INTO messages (thread, id, sender, text, prompt, steer, arrived, answered) VALUES (?1, ?2, '{}', 'hi', ?3, ?4, ?5, ?6)",
                        params![a.thread.as_str(), format!("m{round}-{n}"), prompt, steer, arrived, answered],
                    )
                    .unwrap();
                }
            }
            tx.commit().unwrap();
        }
        let blank = kinds.iter().filter(|(_, blanked)| *blanked).count() * 3;
        // A failing step first: the others run all the same.
        store.db().execute_batch("CREATE TRIGGER no_room BEFORE UPDATE OF prompt ON messages BEGIN SELECT RAISE(ABORT, 'database or disk is full'); END;").unwrap();
        let tidied = store.tidy();
        assert_eq!((tidied.blanked, tidied.forgotten, tidied.prompts_blanked), (Some(0), Some(0), None));
        assert_eq!(store.meta("messages_prompt_v1").unwrap(), None, "not marked done");
        store.db().execute_batch("DROP TRIGGER no_room").unwrap();
        // A batch of 4 rows and no more than 2 prompts' bytes at a time.
        let (blanked, writes) = store.blank_done_prompts_budget(4, 600).unwrap();
        assert_eq!(blanked, blank);
        assert!(writes >= blank.div_ceil(2), "{writes} writes for {blank}");
        for round in 0..3 {
            for (n, (_, blanked)) in kinds.iter().enumerate() {
                let kept = prompt_of(&store, &a.thread, &format!("m{round}-{n}"));
                assert_eq!(kept.is_empty(), *blanked, "m{round}-{n} {:?}", kinds[n]);
            }
        }
        // Through the tidying: marked once, and not walked again.
        drop(store);
        Connection::open(&path).unwrap().execute("UPDATE messages SET prompt = 'again' WHERE answered = 1", []).unwrap();
        let store = Store::open(&path).unwrap();
        assert_eq!(store.tidy().prompts_blanked, Some(blank - 3));
        assert_eq!(store.meta("messages_prompt_v1").unwrap().as_deref(), Some("1"));
        store.db().execute("UPDATE messages SET prompt = 'again' WHERE answered = 1", []).unwrap();
        assert_eq!(store.tidy().prompts_blanked, Some(0));
        let count: i64 = store.db().query_row("SELECT COUNT(*) FROM messages", [], |row| row.get(0)).unwrap();
        assert_eq!(count, kinds.len() as i64 * 3, "no row is let go");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Pages freed by `rows` done frames of 8 KB, let go.
    fn free_pages(store: &Store, rows: usize) {
        let pad = "f".repeat(8 * 1024);
        {
            let mut db = store.db();
            let tx = db.transaction().unwrap();
            for n in 0..rows {
                tx.execute("INSERT INTO inbox (id, frame, done, ok, at) VALUES (?1, ?2, 1, 1, 1)", params![format!("pad{n}"), pad]).unwrap();
            }
            tx.commit().unwrap();
        }
        store.db().execute("DELETE FROM inbox WHERE id LIKE 'pad%'", []).unwrap();
    }

    fn wal_bytes(path: &Path) -> u64 {
        let mut wal = path.as_os_str().to_owned();
        wal.push("-wal");
        std::fs::metadata(std::path::PathBuf::from(wal)).map_or(0, |meta| meta.len())
    }

    /// A file made now gives back its freed pages on ask: a slice of N
    /// pages gives back about N (every row of the pragma stepped, not one),
    /// at most the slices asked, none below the least, and the write-ahead
    /// log is emptied once done.
    #[test]
    fn a_new_file_gives_back_its_freed_pages_a_slice_at_a_time() {
        let (store, dir) = store();
        let path = dir.join("node.sqlite3");
        assert_eq!(pragma(&store, "auto_vacuum"), AUTO_VACUUM_INCREMENTAL);
        free_pages(&store, 400);
        let free = pragma(&store, "freelist_count") as u64;
        assert!(free > 600, "{free} pages free");
        // Fewer than the least: nothing.
        assert_eq!(store.incremental_vacuum_budget(64, 1, free + 1).unwrap(), 0);
        assert_eq!(pragma(&store, "freelist_count") as u64, free);
        // One slice of 64.
        let one = store.incremental_vacuum_budget(64, 1, 0).unwrap();
        assert!((60..=64).contains(&one), "one slice of 64 gave back {one}");
        let after_one = pragma(&store, "freelist_count") as u64;
        assert_eq!(free - after_one, one);
        // Three slices at most.
        let three = store.incremental_vacuum_budget(64, 3, 0).unwrap();
        assert!((180..=192).contains(&three), "three slices of 64 gave back {three}");
        // The rest, then nothing left: it ends.
        let pages_before = pragma(&store, "page_count") as u64;
        let rest = store.incremental_vacuum_budget(1_024, 64, 0).unwrap();
        assert_eq!(rest, free - one - three);
        assert_eq!(pragma(&store, "freelist_count"), 0);
        // Its map pages past the end go with them.
        assert!(pragma(&store, "page_count") as u64 <= pages_before - rest);
        assert_eq!(store.incremental_vacuum_budget(1_024, 64, 0).unwrap(), 0);
        assert_eq!(store.incremental_vacuum().unwrap(), 0);
        // Folded back and emptied, the file idle.
        assert_eq!(wal_bytes(&path), 0);
        let size = std::fs::metadata(&path).unwrap().len();
        assert_eq!(size, pragma(&store, "page_count") as u64 * pragma(&store, "page_size") as u64);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A file from before (keeping its freed pages) is changed over once,
    /// only past the trial and under the cap: it shrinks, the store's wait
    /// is as it was, and the walks' connection reads on.
    #[test]
    fn a_file_from_before_is_changed_over_once_past_its_trial() {
        let dir = std::env::temp_dir().join(format!("pill-node-vacuum-{}", uuid::Uuid::new_v4()));
        let path = dir.join("node.sqlite3");
        let mut ids = IdGen::new();
        let a = row(&mut ids);
        {
            let store = Store::open(&path).unwrap();
            store.add_thread(&a).unwrap();
        }
        // As an older node made it: its freed pages kept for good.
        {
            let db = Connection::open(&path).unwrap();
            db.execute_batch("PRAGMA auto_vacuum = NONE; VACUUM;").unwrap();
            let mode: i64 = db.pragma_query_value(None, "auto_vacuum", |row| row.get(0)).unwrap();
            assert_eq!(mode, 0);
        }
        let store = Store::open(&path).unwrap();
        assert!(store.scan_db.is_some(), "the walks have their own connection");
        assert_eq!(pragma(&store, "auto_vacuum"), 0, "a file from before is not changed at its open");
        free_pages(&store, 400);
        let pages = pragma(&store, "page_count");
        let free = pragma(&store, "freelist_count");
        assert!(free > 600, "{free}");
        // Kept: on trial, nothing is changed over, and nothing given back.
        assert!(!store.enable_incremental_vacuum().unwrap());
        assert_eq!(store.incremental_vacuum_budget(64, 64, 0).unwrap(), 0);
        assert_eq!(pragma(&store, "auto_vacuum"), 0);
        store.allow_contract();
        // Past the cap: kept.
        assert!(!store.enable_incremental_vacuum_with(4096, VACUUM_BUSY, crate::node::now_ms(), free_bytes).unwrap());
        assert_eq!(pragma(&store, "auto_vacuum"), 0);
        // A walk on the read-only connection, then the change-over.
        assert_eq!(store.threads().unwrap().len(), 1);
        store.db().query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(())).unwrap();
        let size_before = std::fs::metadata(&path).unwrap().len() + wal_bytes(&path);
        assert!(store.enable_incremental_vacuum().unwrap());
        assert_eq!(pragma(&store, "auto_vacuum"), AUTO_VACUUM_INCREMENTAL);
        assert_eq!(pragma(&store, "freelist_count"), 0);
        assert!(pragma(&store, "page_count") < pages - free / 2, "{} pages of {pages}", pragma(&store, "page_count"));
        let size_after = std::fs::metadata(&path).unwrap().len() + wal_bytes(&path);
        assert!(size_after < size_before / 2, "{size_after} bytes of {size_before}");
        assert_eq!(pragma(&store, "busy_timeout"), 5_000, "the store's own wait is back");
        // The walks read on, and once only.
        assert_eq!(store.threads().unwrap()[0].thread, a.thread);
        assert!(!store.enable_incremental_vacuum().unwrap());
        // From now on its freed pages are given back.
        free_pages(&store, 400);
        assert!(store.incremental_vacuum().unwrap() > 600);
        assert_eq!(pragma(&store, "freelist_count"), 0);
        drop(store);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A file as an older node made it, its freed pages kept for good, and
    /// its store past the trial.
    fn legacy_store(name: &str) -> (Store, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("pill-node-{name}-{}", uuid::Uuid::new_v4()));
        let path = dir.join("node.sqlite3");
        drop(Store::open(&path).unwrap());
        Connection::open(&path).unwrap().execute_batch("PRAGMA auto_vacuum = NONE; VACUUM;").unwrap();
        let store = Store::open(&path).unwrap();
        assert_eq!(pragma(&store, "auto_vacuum"), 0);
        store.allow_contract();
        (store, dir)
    }

    /// The change-over needs room for two copies of the file's pages in use
    /// and a margin, beside the file and in the temporary folder alike; with
    /// less, or none it can read, the file is left as it is, said once.
    #[test]
    fn a_file_is_changed_over_only_with_room_for_it_on_the_disk() {
        let (store, dir) = legacy_store("vacuum-room");
        let (pages, free, size) = page_counts(&store.db()).unwrap();
        let needed = u128::from((pages - free) * size) * 2 + u128::from(VACUUM_FREE_MARGIN);
        let asked = std::sync::Mutex::new(Vec::new());
        let short = |dir: &Path| {
            asked.lock().unwrap().push(dir.to_path_buf());
            Ok(needed - 1)
        };
        assert!(!store.enable_incremental_vacuum_with(VACUUM_MAX_LIVE_BYTES, VACUUM_BUSY, 1_000, short).unwrap());
        assert_eq!(asked.lock().unwrap().first().map(|asked| asked.as_path()), Some(dir.as_path()), "the disk beside the file first");
        assert!(store.warned_vacuum_skip.load(std::sync::atomic::Ordering::Acquire), "said once");
        let unread = |_: &Path| Err(std::io::Error::other("no statvfs here"));
        assert!(!store.enable_incremental_vacuum_with(VACUUM_MAX_LIVE_BYTES, VACUUM_BUSY, 1_000, unread).unwrap());
        // Enough beside the file, too little in the temporary folder.
        let temp_short = |at: &Path| Ok(if at == dir.as_path() { needed } else { needed - 1 });
        assert!(!store.enable_incremental_vacuum_with(VACUUM_MAX_LIVE_BYTES, VACUUM_BUSY, 1_000, temp_short).unwrap());
        assert_eq!(pragma(&store, "auto_vacuum"), 0, "left as it is");
        assert_eq!(store.vacuum_failed_at.load(std::sync::atomic::Ordering::Acquire), 0, "a skip is no failure");
        // Just enough: changed over.
        assert!(store.enable_incremental_vacuum_with(VACUUM_MAX_LIVE_BYTES, VACUUM_BUSY, 1_000, |_: &Path| Ok(needed)).unwrap());
        assert_eq!(pragma(&store, "auto_vacuum"), AUTO_VACUUM_INCREMENTAL);
        drop(store);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A change-over that fails (another writer holds the file past its
    /// wait) puts the store's own wait back, is noted in memory and in the
    /// file, and is not tried again within a day, in this run or the next;
    /// a day on, it is.
    #[test]
    fn a_failed_change_over_puts_the_wait_back_and_waits_a_day() {
        let (store, dir) = legacy_store("vacuum-retry");
        let path = dir.join("node.sqlite3");
        let roomy = |_: &Path| Ok(u128::MAX);
        let at = 1_000_000_000_000i64;
        let (held_tx, held_rx) = std::sync::mpsc::channel();
        let writer = {
            let path = path.clone();
            std::thread::spawn(move || {
                let other = Connection::open(&path).unwrap();
                other.execute_batch("BEGIN IMMEDIATE").unwrap();
                held_tx.send(()).unwrap();
                std::thread::sleep(std::time::Duration::from_millis(300));
                other.execute_batch("COMMIT").unwrap();
            })
        };
        held_rx.recv().unwrap();
        let failed = store.enable_incremental_vacuum_with(VACUUM_MAX_LIVE_BYTES, std::time::Duration::from_millis(50), at, roomy);
        assert!(failed.is_err(), "{failed:?}");
        writer.join().unwrap();
        assert_eq!(pragma(&store, "busy_timeout"), 5_000, "the store's own wait is back");
        assert_eq!(pragma(&store, "auto_vacuum"), 0);
        assert_eq!(store.vacuum_failed_at.load(std::sync::atomic::Ordering::Acquire), at);
        assert_eq!(store.meta(VACUUM_TRIED_KEY).unwrap().as_deref(), Some(at.to_string().as_str()));
        // Within the day: not tried, nothing said.
        let hour = 60 * 60 * 1000;
        assert!(!store.enable_incremental_vacuum_with(VACUUM_MAX_LIVE_BYTES, VACUUM_BUSY, at + hour, roomy).unwrap());
        drop(store);
        // The next run reads the same from the file.
        let store = Store::open(&path).unwrap();
        store.allow_contract();
        assert!(!store.enable_incremental_vacuum_with(VACUUM_MAX_LIVE_BYTES, VACUUM_BUSY, at + 23 * hour, roomy).unwrap());
        assert_eq!(pragma(&store, "auto_vacuum"), 0);
        // A day on: tried, and changed over.
        assert!(store.enable_incremental_vacuum_with(VACUUM_MAX_LIVE_BYTES, VACUUM_BUSY, at + 25 * hour, roomy).unwrap());
        assert_eq!(pragma(&store, "auto_vacuum"), AUTO_VACUUM_INCREMENTAL);
        assert_eq!(pragma(&store, "busy_timeout"), 5_000);
        drop(store);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A steer whose turn ended before the engine showed it keeps its
    /// prompt, written so or kept from before, so the next start still gives
    /// it; once it arrives, the prompt goes.
    #[test]
    fn a_steer_not_arrived_keeps_its_prompt_though_its_turn_ended() {
        let (store, dir) = store();
        let mut ids = IdGen::new();
        let a = row(&mut ids);
        store.add_thread(&a).unwrap();
        store.add_message(&a.thread, &message("late", true)).unwrap();
        store.append(&a.thread, &[], &[], &[], &["late".to_owned()], "{}").unwrap();
        assert_eq!(prompt_of(&store, &a.thread, "late"), "the opening, then the text of late");
        let waiting: Vec<(String, String)> = store.steers_not_arrived(&a.thread).unwrap().into_iter().map(|m| (m.id, m.prompt)).collect();
        assert_eq!(waiting, [("late".to_owned(), "the opening, then the text of late".to_owned())]);
        // Kept from before so: the walk leaves it too.
        store
            .db()
            .execute(
                "INSERT INTO messages (thread, id, sender, text, prompt, steer, arrived, answered) VALUES (?1, 'old', '{}', 'hi', 'kept', 1, 0, 1)",
                [a.thread.as_str()],
            )
            .unwrap();
        assert_eq!(store.blank_done_prompts().unwrap(), 0);
        assert_eq!(prompt_of(&store, &a.thread, "old"), "kept");
        // Arrived: blanked.
        store.message_arrived(&a.thread, "late").unwrap();
        assert_eq!(prompt_of(&store, &a.thread, "late"), "");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// N3: before a sandbox sleeps, nothing a grant of the hub's wrote is
    /// left in the node's file or its write-ahead log: a turn's start not
    /// done is kept without its grant (its mode kept), one done that a
    /// binary from before never blanked is blanked, one naming a grant that
    /// cannot be read is blanked, any other frame is left as it was, and
    /// the log is folded back and emptied.
    #[test]
    fn a_sleep_leaves_no_grant_in_the_nodes_file_or_its_log() {
        use pill_proto::wire::{HubFrame, TurnAuth};
        let (store, dir) = store();
        let path = dir.join("node.sqlite3");
        let mut wal = path.as_os_str().to_owned();
        wal.push("-wal");
        let wal = std::path::PathBuf::from(wal);
        let token = "tok-legacy-scrub";
        let thread = "thr_01JD0000000000000000000045";
        let turn = |id: &str, auth: serde_json::Value| {
            serde_json::json!({
                "frame": "start_turn", "id": id, "thread": thread, "token": "thread-token",
                "message": { "id": format!("message-{id}"), "from": { "kind": "thread", "thread": thread }, "text": "Hello" },
                "auth": auth,
            })
            .to_string()
        };
        let granted = serde_json::json!({
            "mode": "account",
            "grant": {
                "harness": "claude-code", "account": "Claude Max", "version": 3,
                "files": [{ "path": "{home}/.claude/.credentials.json", "write": { "how": "key", "key": "claudeAiOauth", "value": { "accessToken": token, "refreshToken": "" } } }],
            },
        });
        // As a binary from before kept them: a turn's start with its grant,
        // not done; one done and never blanked; one naming a grant that
        // cannot be read; and a turn of no grant.
        let plain = turn("turn-plain", serde_json::json!({ "mode": "api" }));
        assert!(matches!(store.take("turn-held", &turn("turn-held", granted.clone()), 1).unwrap(), Inbox::New));
        assert!(matches!(store.take("turn-done", &turn("turn-done", granted), 2).unwrap(), Inbox::New));
        store.db().execute("UPDATE inbox SET done = 1, ok = 1 WHERE id = 'turn-done'", []).unwrap();
        assert!(matches!(store.take("broken", &format!("{{\"grant\":\"{token}\""), 3).unwrap(), Inbox::New));
        assert!(matches!(store.take("turn-plain", &plain, 4).unwrap(), Inbox::New));
        let holds = |at: &Path| std::fs::read(at).is_ok_and(|bytes| bytes.windows(token.len()).any(|window| window == token.as_bytes()));
        assert!(holds(&path) || holds(&wal), "written to the file or its log");

        store.scrub_for_sleep().unwrap();
        assert!(!holds(&path), "no token in the node's file");
        assert!(!holds(&wal), "no token in its log");
        assert_eq!(wal_bytes(&path), 0, "the log folded back and emptied");
        let on: i64 = store.db().pragma_query_value(None, "secure_delete", |row| row.get(0)).unwrap();
        assert_eq!(on, 1, "deleted content is zeroed");

        let unfinished = store.unfinished().unwrap();
        assert_eq!(unfinished.len(), 3, "{unfinished:?}");
        let HubFrame::StartTurn(held) = serde_json::from_str::<HubFrame>(&unfinished[0]).unwrap() else { panic!("a turn's start: {}", unfinished[0]) };
        assert_eq!(held.id, "turn-held");
        assert_eq!(held.auth, Some(TurnAuth::Account { grant: None }), "kept on its account, without the grant");
        assert_eq!(held.token, "thread-token");
        assert_eq!(unfinished[1], "", "a frame naming a grant that cannot be read is blanked");
        assert_eq!(unfinished[2], plain, "a frame of no grant is left as it was");
        assert!(matches!(store.take("turn-done", "", 9).unwrap(), Inbox::Done { ok: true, .. }), "done, and answered so again");
        let done: String = store.db().query_row("SELECT frame FROM inbox WHERE id = 'turn-done'", [], |row| row.get(0)).unwrap();
        assert_eq!(done, "");

        // Nothing left to scrub: done all the same.
        store.scrub_for_sleep().unwrap();
        assert_eq!(store.unfinished().unwrap().len(), 3);
        drop(store);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Step 4 P2-1: a file from before deleted content was zeroed still
    /// holds, in its free pages, a grant a binary from before kept and
    /// blanked. Its first sleep rewrites it whole, once (noted), leaving
    /// none of it; a file too big to rewrite fails the sleep, never noted;
    /// a file made now is never rewritten.
    #[test]
    fn a_file_from_before_is_rewritten_once_before_a_sleep_leaving_nothing_it_freed() {
        let dir = std::env::temp_dir().join(format!("pill-node-store-legacy-{}", uuid::Uuid::new_v4()));
        let path = dir.join("node.sqlite3");
        let mut wal = path.as_os_str().to_owned();
        wal.push("-wal");
        let wal = std::path::PathBuf::from(wal);
        let token = "tok-freed-before";
        let holds = |at: &Path| std::fs::read(at).is_ok_and(|bytes| bytes.windows(token.len()).any(|window| window == token.as_bytes()));
        let rewritten = |store: &Store| -> Option<String> {
            store.db().query_row("SELECT value FROM meta WHERE key = ?1", [SECURE_DELETE_VACUUMED_KEY], |row| row.get(0)).optional().unwrap()
        };
        {
            // As a binary from before made and kept it: nothing zeroed, a
            // turn's start kept with its grant (pages of it), then blanked.
            let store = Store::open(&path).unwrap();
            assert_eq!(rewritten(&store).as_deref(), Some("1"), "a file made now holds nothing freed before");
            store.db().execute("DELETE FROM meta WHERE key = ?1", [SECURE_DELETE_VACUUMED_KEY]).unwrap();
            store.db().pragma_update(None, "secure_delete", "OFF").unwrap();
            let grant = std::iter::repeat_n(token, 600).collect::<Vec<_>>().join("-");
            let frame = format!("{{\"frame\":\"start_turn\",\"id\":\"turn-old\",\"auth\":{{\"mode\":\"account\",\"grant\":\"{grant}\"}}}}");
            assert!(matches!(store.take("turn-old", &frame, 1).unwrap(), Inbox::New));
            store.finish("turn-old", true, None).unwrap();
            store.db().query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(())).unwrap();
        }
        assert!(holds(&path), "what a binary from before blanked is still in its file");

        let store = Store::open(&path).unwrap();
        assert_eq!(rewritten(&store), None, "a file from before is not noted at its open");
        // Too big to rewrite: the sleep fails, nothing noted.
        let why = store.scrub_for_sleep_with(1, free_bytes).unwrap_err().to_string();
        assert!(why.contains("too much"), "{why}");
        assert_eq!(rewritten(&store), None);
        // Too little room beside it: fails too.
        let why = store.scrub_for_sleep_with(VACUUM_MAX_LIVE_BYTES, |_: &Path| Ok(1)).unwrap_err().to_string();
        assert!(why.contains("too little room"), "{why}");
        assert_eq!(rewritten(&store), None);

        store.scrub_for_sleep().unwrap();
        assert!(!holds(&path), "nothing it freed is left in its file");
        assert!(!holds(&wal), "nor in its log");
        assert_eq!(wal_bytes(&path), 0, "the log folded back and emptied");
        assert_eq!(rewritten(&store).as_deref(), Some("1"), "noted rewritten");
        assert!(matches!(store.take("turn-old", "", 9).unwrap(), Inbox::Done { ok: true, .. }), "what it holds kept");
        // Never rewritten again: a sleep that would fail to rewrite it is done.
        store.scrub_for_sleep_with(1, free_bytes).unwrap();
        assert_eq!(wal_bytes(&path), 0);
        drop(store);

        // A file made now: never rewritten, however big.
        let fresh = Store::open(&dir.join("fresh.sqlite3")).unwrap();
        fresh.scrub_for_sleep_with(1, free_bytes).unwrap();
        drop(fresh);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A file as a binary from before deleted content was zeroed made and
    /// kept it: a turn's start kept with its grant (`token`, over pages of
    /// it), then blanked, so the grant is left in its free pages; its
    /// write-ahead log folded back. Its freed pages kept for good
    /// (`auto_vacuum` none), as an older node kept them. Not noted rewritten.
    fn file_holding_what_it_freed(path: &Path, token: &str) {
        drop(Store::open(path).unwrap());
        Connection::open(path).unwrap().execute_batch("PRAGMA auto_vacuum = NONE; VACUUM;").unwrap();
        let store = Store::open(path).unwrap();
        assert_eq!(pragma(&store, "auto_vacuum"), 0);
        store.db().execute("DELETE FROM meta WHERE key = ?1", [SECURE_DELETE_VACUUMED_KEY]).unwrap();
        store.db().pragma_update(None, "secure_delete", "OFF").unwrap();
        let grant = std::iter::repeat_n(token, 600).collect::<Vec<_>>().join("-");
        let frame = format!("{{\"frame\":\"start_turn\",\"id\":\"turn-old\",\"auth\":{{\"mode\":\"account\",\"grant\":\"{grant}\"}}}}");
        assert!(matches!(store.take("turn-old", &frame, 1).unwrap(), Inbox::New));
        store.finish("turn-old", true, None).unwrap();
        store.db().query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(())).unwrap();
    }

    /// Residual R-1: a sandbox server's file from before deleted content
    /// was zeroed is rewritten once at its start (noted, nothing it freed
    /// left, changed over past the trial in the same rewrite), so its first
    /// sleep never rewrites it; any other node's is never rewritten at its
    /// start; one that could not be rewritten at the start is left unnoted,
    /// and its first sleep rewrites it, failing closed as before.
    #[test]
    fn a_sandbox_servers_file_from_before_is_rewritten_at_its_start_not_at_its_sleep() {
        let dir = std::env::temp_dir().join(format!("pill-node-store-start-{}", uuid::Uuid::new_v4()));
        let token = "tok-freed-at-start";
        let holds = |at: &Path| std::fs::read(at).is_ok_and(|bytes| bytes.windows(token.len()).any(|window| window == token.as_bytes()));
        let wal_of = |path: &Path| {
            let mut wal = path.as_os_str().to_owned();
            wal.push("-wal");
            std::path::PathBuf::from(wal)
        };
        let rewritten = |store: &Store| -> Option<String> {
            store.db().query_row("SELECT value FROM meta WHERE key = ?1", [SECURE_DELETE_VACUUMED_KEY], |row| row.get(0)).optional().unwrap()
        };

        let path = dir.join("node.sqlite3");
        file_holding_what_it_freed(&path, token);
        assert!(holds(&path), "what a binary from before blanked is still in its file");
        let store = Store::open(&path).unwrap();
        store.allow_contract();

        // Any other node: nothing at its start.
        assert!(!store.vacuum_at_sandbox_start(false).unwrap());
        assert_eq!(rewritten(&store), None);
        assert!(holds(&path), "a desktop's file is not rewritten at its start");
        // Too big, or too little room: not rewritten, nothing noted.
        let why = store.vacuum_at_sandbox_start_with(true, 1, free_bytes).unwrap_err().to_string();
        assert!(why.contains("too much") && why.contains("at the sandbox's start"), "{why}");
        let why = store.vacuum_at_sandbox_start_with(true, VACUUM_MAX_LIVE_BYTES, |_: &Path| Ok(1)).unwrap_err().to_string();
        assert!(why.contains("too little room"), "{why}");
        assert_eq!(rewritten(&store), None, "a start that could not rewrite it notes nothing");
        assert_eq!(pragma(&store, "busy_timeout"), 5_000, "the store's own wait is back");

        // A sandbox server: rewritten whole once, at its start.
        assert!(store.vacuum_at_sandbox_start(true).unwrap());
        assert_eq!(rewritten(&store).as_deref(), Some("1"), "noted rewritten");
        assert!(!holds(&path), "nothing it freed is left in its file");
        assert!(!holds(&wal_of(&path)), "nor in its log");
        assert_eq!(pragma(&store, "auto_vacuum"), AUTO_VACUUM_INCREMENTAL, "changed over in the same rewrite");
        assert!(!store.enable_incremental_vacuum().unwrap(), "never rewritten again to change it over");
        assert!(matches!(store.take("turn-old", "", 9).unwrap(), Inbox::Done { ok: true, .. }), "what it holds kept");
        // Once only, and its sleep never rewrites it: one that could not
        // rewrite it (too big) is done.
        assert!(!store.vacuum_at_sandbox_start(true).unwrap());
        store.scrub_for_sleep_with(1, free_bytes).unwrap();
        assert_eq!(wal_bytes(&path), 0);
        drop(store);

        // Its start failed: the first sleep rewrites it (fail-closed).
        let failed = dir.join("failed.sqlite3");
        file_holding_what_it_freed(&failed, token);
        let store = Store::open(&failed).unwrap();
        assert!(store.vacuum_at_sandbox_start_with(true, VACUUM_MAX_LIVE_BYTES, |_: &Path| Ok(1)).is_err());
        assert!(holds(&failed));
        assert!(store.scrub_for_sleep_with(1, free_bytes).is_err(), "the sleep still fails closed where it cannot rewrite it");
        store.scrub_for_sleep().unwrap();
        assert_eq!(rewritten(&store).as_deref(), Some("1"));
        assert!(!holds(&failed) && !holds(&wal_of(&failed)), "the sleep rewrote it");
        drop(store);

        // On trial: rewritten all the same, never changed over.
        let trial = dir.join("trial.sqlite3");
        file_holding_what_it_freed(&trial, token);
        let store = Store::open(&trial).unwrap();
        assert!(store.vacuum_at_sandbox_start(true).unwrap());
        assert_eq!(pragma(&store, "auto_vacuum"), 0, "a binary on trial changes nothing over");
        assert_eq!(rewritten(&store).as_deref(), Some("1"));
        drop(store);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Residual R-2: a file changed over ([`Store::enable_incremental_vacuum`])
    /// is rewritten whole with deleted content zeroed: noted, so its first
    /// sleep never rewrites it again.
    #[test]
    fn a_file_changed_over_is_noted_rewritten_for_its_sleep() {
        let (store, dir) = legacy_store("vacuum-noted");
        store.db().execute("DELETE FROM meta WHERE key = ?1", [SECURE_DELETE_VACUUMED_KEY]).unwrap();
        let noted = |store: &Store| -> Option<String> {
            store.db().query_row("SELECT value FROM meta WHERE key = ?1", [SECURE_DELETE_VACUUMED_KEY], |row| row.get(0)).optional().unwrap()
        };
        // Not changed over (past the cap): nothing noted.
        assert!(!store.enable_incremental_vacuum_with(4096, VACUUM_BUSY, crate::node::now_ms(), free_bytes).unwrap());
        assert_eq!(noted(&store), None);
        assert!(store.enable_incremental_vacuum().unwrap());
        assert_eq!(noted(&store).as_deref(), Some("1"), "noted rewritten with the change-over");
        // Its sleep: never rewritten again (one too big to rewrite is done).
        store.scrub_for_sleep_with(1, free_bytes).unwrap();
        drop(store);
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// Pieces the hub acknowledged are kept a while, never sent or counted as
/// waiting, let go within their bounds, and waiting again, in order, for a
/// hub put back to an earlier copy of its record.
#[cfg(test)]
mod spool_retention_tests {
    use super::*;
    use pill_proto::IdGen;

    fn store() -> (Store, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("pill-node-spool-{}", uuid::Uuid::new_v4()));
        (Store::open(&dir.join("node.sqlite3")).unwrap(), dir)
    }

    fn row(ids: &mut IdGen) -> ThreadRow {
        ThreadRow {
            thread: ids.id(1),
            chat: uuid::Uuid::new_v4().to_string(),
            title: "A thread".into(),
            harness: "p".into(),
            model: None,
            folder: "/tmp".into(),
            parent: None,
            token: None,
            merge: "{}".into(),
            quiet_after_ms: None,
            created_at: 1,
            ask_before: AskBefore::Nothing,
            effort: None,
            run_auth: None,
        }
    }

    fn pieces(thread: &str, seqs: std::ops::RangeInclusive<u64>) -> Vec<(u64, i64, String)> {
        seqs.map(|seq| (seq, seq as i64, format!("{thread}{seq}"))).collect()
    }

    fn waiting(store: &Store) -> Vec<String> {
        store.kept_after(0, 1000).unwrap().into_iter().map(|(_, _, frame)| frame).collect()
    }

    fn acked(store: &Store, thread: &ThreadId) -> i64 {
        store.db().query_row("SELECT acked FROM threads WHERE thread = ?1", [thread.as_str()], |row| row.get(0)).unwrap()
    }

    fn base(store: &Store, thread: &ThreadId) -> i64 {
        store.db().query_row("SELECT seq FROM thread_bases WHERE thread = ?1", [thread.as_str()], |row| row.get(0)).unwrap()
    }

    /// Every row of the spool, waiting or not: (frame, acknowledged when).
    fn all_rows(store: &Store) -> Vec<(String, Option<i64>)> {
        let db = store.db();
        let mut statement = db.prepare("SELECT frame, acked_at FROM spool ORDER BY n").unwrap();
        statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?))).unwrap().collect::<Result<Vec<_>, _>>().unwrap()
    }

    fn frames_of(rows: &[(String, Option<i64>)], acked: bool) -> Vec<&str> {
        rows.iter().filter(|(_, at)| at.is_some() == acked).map(|(frame, _)| frame.as_str()).collect()
    }

    const KEEP: SpoolKeep = SpoolKeep { keep_ms: 1_000, max_rows: 1_000, max_bytes: 1 << 30 };

    #[test]
    fn a_spool_from_before_gains_the_columns_and_its_pieces_still_wait() {
        let dir = std::env::temp_dir().join(format!("pill-node-spool-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("node.sqlite3");
        {
            let db = Connection::open(&path).unwrap();
            db.execute_batch(
                "CREATE TABLE spool (n INTEGER PRIMARY KEY AUTOINCREMENT, thread TEXT NOT NULL, seq INTEGER NOT NULL, at INTEGER NOT NULL DEFAULT 0, frame TEXT NOT NULL, UNIQUE (thread, seq));
                 INSERT INTO spool (thread, seq, at, frame) VALUES ('t', 1, 1, 'one'), ('t', 2, 2, 'two');",
            )
            .unwrap();
        }
        let store = Store::open(&path).unwrap();
        let columns: Vec<String> = {
            let db = store.db();
            let mut statement = db.prepare("SELECT name FROM pragma_table_info('spool') ORDER BY cid").unwrap();
            statement.query_map([], |row| row.get(0)).unwrap().collect::<Result<_, _>>().unwrap()
        };
        assert_eq!(columns, ["n", "thread", "seq", "at", "frame", "acked_at", "bytes"]);
        assert_eq!(waiting(&store), ["one", "two"], "every row from before still waits");
        assert_eq!(store.kept().unwrap(), 2);
        drop(store);
        // Opened again: nothing to add, nothing changed.
        let store = Store::open(&path).unwrap();
        assert_eq!(waiting(&store), ["one", "two"]);
        let indexes: i64 = store.db().query_row("SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name IN ('spool_waiting', 'spool_waiting_thread', 'spool_acked')", [], |row| row.get(0)).unwrap();
        assert_eq!(indexes, 3);
        drop(store);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn acknowledged_pieces_are_kept_and_never_sent_or_counted_as_waiting() {
        let (store, dir) = store();
        let mut ids = IdGen::new();
        let (a, b) = (row(&mut ids), row(&mut ids));
        store.add_thread(&a).unwrap();
        store.add_thread(&b).unwrap();
        store.append(&a.thread, &pieces("a", 1..=3), &[], &[], &[], "{}").unwrap();
        store.append(&b.thread, &pieces("b", 1..=1), &[], &[], &[], "{}").unwrap();
        assert!(store.has_unacked_or_open(&a.thread).unwrap());

        store.ack_at(&a.thread, 3, 5_000).unwrap();
        assert_eq!(waiting(&store), ["b1"], "the line never reads what the hub has");
        assert_eq!(store.kept().unwrap(), 1, "nor does the heartbeat count it");
        assert_eq!(store.try_kept_after(0, 10).unwrap().unwrap().len(), 1);
        assert!(!store.has_unacked_or_open(&a.thread).unwrap(), "a thread whose pieces the hub has is not open");
        let rows = all_rows(&store);
        assert_eq!(frames_of(&rows, true), ["a1", "a2", "a3"], "kept, marked");
        assert!(rows.iter().filter(|(_, at)| at.is_some()).all(|(_, at)| *at == Some(5_000)));
        let bytes: i64 = store.db().query_row("SELECT SUM(bytes) FROM spool WHERE acked_at IS NOT NULL", [], |row| row.get(0)).unwrap();
        assert_eq!(bytes, 6);
        // Acknowledged again, or late: the mark stays as it was.
        store.ack_at(&a.thread, 2, 9_000).unwrap();
        assert!(all_rows(&store).iter().filter(|(_, at)| at.is_some()).all(|(_, at)| *at == Some(5_000)));
        // A piece appended again is kept once, and does not wait again.
        store.append(&a.thread, &pieces("a", 3..=3), &[], &[], &[], "{}").unwrap();
        assert_eq!(waiting(&store), ["b1"]);
        // Forgetting a thread takes its acknowledged pieces too.
        store.forget_thread(&a.thread).unwrap();
        assert_eq!(all_rows(&store).len(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// While no hub has welcomed the node (from its open, or from the
    /// line's loss until the next welcome), acknowledged pieces do not age
    /// out: a hub put back to an earlier copy while it was away finds them
    /// kept. Past the welcome, they go by age again.
    #[test]
    fn acknowledged_pieces_do_not_age_out_while_no_hub_holds_the_line() {
        let (store, dir) = store();
        let mut ids = IdGen::new();
        let a = row(&mut ids);
        store.add_thread(&a).unwrap();
        store.append(&a.thread, &pieces("a", 1..=3), &[], &[], &[], "{}").unwrap();
        let opened = store.line_down_since().expect("a node opens with no line");
        let acked = opened + 10;
        store.ack_at(&a.thread, 2, acked).unwrap();
        // An hour on, still no welcome: kept by age (the clock stood at the open).
        assert_eq!(store.prune_acked_with(acked + 3_600_000, KEEP).unwrap(), 0);
        assert_eq!(frames_of(&all_rows(&store), true), ["a1", "a2"]);
        // Welcomed: the line is held, and age counts again.
        store.welcome(&[(a.thread.clone(), 2)], acked + 20).unwrap();
        assert_eq!(store.line_down_since(), None);
        // Lost again a moment after: the clock stands at the loss.
        store.line_lost(acked + 100);
        store.line_lost(acked + 50_000);
        assert_eq!(store.line_down_since(), Some(acked + 100), "the first loss keeps its time");
        assert_eq!(store.prune_acked_with(acked + 3_600_000, KEEP).unwrap(), 0, "within its keep at the loss");
        // A hub back with less than it acknowledged is sent what it lost.
        let welcomed = store.welcome(&[(a.thread.clone(), 0)], acked + 3_600_000).unwrap();
        assert_eq!(welcomed.rolled_back.len(), 1);
        assert!(welcomed.rolled_back[0].missing.is_empty(), "{:?}", welcomed.rolled_back);
        assert_eq!(welcomed.rolled_back[0].replayed, 2);
        // Acknowledged again, then let go once the hub holds the line past the keep.
        store.ack_at(&a.thread, 3, acked + 3_600_100).unwrap();
        assert_eq!(store.prune_acked_with(acked + 3_600_100 + KEEP.keep_ms + 1, KEEP).unwrap(), 3);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The line's loss is kept over a restart of the node before the next
    /// welcome: the store opened again counts from that loss, not from its
    /// own open, and keeps what the hub acknowledged until a hub is back.
    #[test]
    fn a_restart_while_no_hub_holds_the_line_keeps_when_it_was_lost() {
        let (store, dir) = store();
        let path = dir.join("node.sqlite3");
        let mut ids = IdGen::new();
        let a = row(&mut ids);
        store.add_thread(&a).unwrap();
        store.append(&a.thread, &pieces("a", 1..=3), &[], &[], &[], "{}").unwrap();
        // Long before this open: the store opened again counts from it.
        let held = wall_ms() - 10 * 3_600_000;
        store.welcome(&[], held).unwrap();
        assert_eq!(store.line_down_since(), None);
        store.ack_at(&a.thread, 2, held + 10).unwrap();
        store.line_lost(held + 100);
        store.line_lost(held + 200);
        assert_eq!(store.meta(LINE_DOWN_AT_KEY).unwrap().as_deref(), Some((held + 100).to_string().as_str()), "the first loss is written");
        drop(store);

        let store = Store::open(&path).unwrap();
        assert_eq!(store.line_down_since(), Some(held + 100), "the loss outlives the restart");
        // Hours on, still no welcome: kept by age (the clock stands at the loss).
        assert_eq!(store.prune_acked_with(held + 3_600_000, KEEP).unwrap(), 0);
        assert_eq!(store.prune_acked(wall_ms()).unwrap(), 0, "nor at the node's own time");
        assert_eq!(frames_of(&all_rows(&store), true), ["a1", "a2"]);
        // Lost again (the reconnect loop) before any welcome: the first stands.
        store.line_lost(wall_ms());
        assert_eq!(store.line_down_since(), Some(held + 100));
        // A hub back with less than it acknowledged is sent what it lost, and
        // the loss written for a restart goes with the welcome.
        let welcomed = store.welcome(&[(a.thread.clone(), 0)], wall_ms()).unwrap();
        assert_eq!(welcomed.rolled_back.len(), 1);
        assert!(welcomed.rolled_back[0].missing.is_empty(), "{:?}", welcomed.rolled_back);
        assert_eq!(welcomed.rolled_back[0].replayed, 2);
        assert_eq!(store.line_down_since(), None);
        assert_eq!(store.meta(LINE_DOWN_AT_KEY).unwrap(), None, "taken out by the welcome");
        // Lost once more: written again, for this outage.
        let lost = wall_ms();
        store.line_lost(lost);
        assert_eq!(store.meta(LINE_DOWN_AT_KEY).unwrap().as_deref(), Some(lost.to_string().as_str()));
        drop(store);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A node that stopped without saying so (killed while it held the
    /// line: no loss written) counts, opened again, from the last
    /// acknowledgement it took: what the hub acknowledged before is not
    /// let go by age before the next welcome.
    #[test]
    fn a_node_stopped_unannounced_counts_from_its_last_acknowledgement() {
        let (store, dir) = store();
        let path = dir.join("node.sqlite3");
        let mut ids = IdGen::new();
        let a = row(&mut ids);
        store.add_thread(&a).unwrap();
        store.append(&a.thread, &pieces("a", 1..=3), &[], &[], &[], "{}").unwrap();
        let held = wall_ms() - 10 * 3_600_000;
        store.welcome(&[], held).unwrap();
        store.ack_at(&a.thread, 1, held + 5).unwrap();
        store.ack_at(&a.thread, 2, held + 10).unwrap();
        // No `line_lost`: the process is gone at once.
        assert_eq!(store.meta(LINE_DOWN_AT_KEY).unwrap(), None);
        drop(store);

        let store = Store::open(&path).unwrap();
        assert_eq!(store.line_down_since(), Some(held + 10), "the last acknowledgement, before the open");
        assert_eq!(store.prune_acked_with(held + 3_600_000, KEEP).unwrap(), 0);
        assert_eq!(store.prune_acked(wall_ms()).unwrap(), 0);
        assert_eq!(frames_of(&all_rows(&store), true), ["a1", "a2"]);
        drop(store);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A store with nothing acknowledged and no loss written counts from
    /// its own open; a written time that is not a time is passed over.
    #[test]
    fn a_store_with_nothing_acknowledged_counts_from_its_open() {
        let (store, dir) = store();
        let path = dir.join("node.sqlite3");
        let opened = store.line_down_since().expect("a node opens with no line");
        assert!(opened > 0 && opened <= wall_ms());
        store.set_meta(LINE_DOWN_AT_KEY, "not a time").unwrap();
        drop(store);
        let before = wall_ms();
        let store = Store::open(&path).unwrap();
        let reopened = store.line_down_since().unwrap();
        assert!(reopened >= before && reopened <= wall_ms(), "{reopened} not within the open");
        // The next loss takes the passed-over row's place, so a restart
        // after it counts from the open, not from its own open again.
        store.line_lost(wall_ms());
        assert_eq!(store.meta(LINE_DOWN_AT_KEY).unwrap().as_deref(), Some(reopened.to_string().as_str()), "the bad row is replaced");
        drop(store);
        let store = Store::open(&path).unwrap();
        assert_eq!(store.line_down_since(), Some(reopened), "the replaced loss outlives the restart");
        // A written time not after 0 is passed over and replaced too.
        store.set_meta(LINE_DOWN_AT_KEY, "-5").unwrap();
        drop(store);
        let store = Store::open(&path).unwrap();
        let again = store.line_down_since().unwrap();
        assert!(again > 0, "{again}");
        store.line_lost(wall_ms());
        assert_eq!(store.meta(LINE_DOWN_AT_KEY).unwrap().as_deref(), Some(again.to_string().as_str()));
        drop(store);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn acknowledged_pieces_go_past_their_age_and_waiting_ones_never() {
        let (store, dir) = store();
        let mut ids = IdGen::new();
        let a = row(&mut ids);
        store.add_thread(&a).unwrap();
        store.append(&a.thread, &pieces("a", 1..=5), &[], &[], &[], "{}").unwrap();
        store.ack_at(&a.thread, 2, 10_000).unwrap();
        store.ack_at(&a.thread, 3, 10_600).unwrap();
        // 10_000 is past a keep of 1_000 at 11_500; 10_600 is not.
        assert_eq!(store.prune_acked_with(11_500, KEEP).unwrap(), 2);
        let rows = all_rows(&store);
        assert_eq!(frames_of(&rows, true), ["a3"]);
        assert_eq!(frames_of(&rows, false), ["a4", "a5"]);
        // Long after, every acknowledged one goes, and the waiting stay.
        assert_eq!(store.prune_acked_with(1_000_000, KEEP).unwrap(), 1);
        assert_eq!(waiting(&store), ["a4", "a5"]);
        assert_eq!(store.prune_acked_with(1_000_000, KEEP).unwrap(), 0);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn acknowledged_pieces_past_the_count_go_oldest_first() {
        let (store, dir) = store();
        let mut ids = IdGen::new();
        let (a, b) = (row(&mut ids), row(&mut ids));
        store.add_thread(&a).unwrap();
        store.add_thread(&b).unwrap();
        store.append(&a.thread, &pieces("a", 1..=4), &[], &[], &[], "{}").unwrap();
        store.append(&b.thread, &pieces("b", 1..=3), &[], &[], &[], "{}").unwrap();
        store.ack_at(&b.thread, 2, 100).unwrap();
        store.ack_at(&a.thread, 3, 200).unwrap();
        let keep = SpoolKeep { max_rows: 3, ..KEEP };
        assert_eq!(store.prune_acked_with(250, keep).unwrap(), 2);
        let rows = all_rows(&store);
        assert_eq!(frames_of(&rows, true), ["a1", "a2", "a3"], "those acknowledged last stay");
        assert_eq!(frames_of(&rows, false), ["a4", "b3"], "waiting ones are never counted or let go");
        // Of pieces acknowledged together, the first made goes first.
        let keep = SpoolKeep { max_rows: 1, ..KEEP };
        assert_eq!(store.prune_acked_with(250, keep).unwrap(), 2);
        assert_eq!(frames_of(&all_rows(&store), true), ["a3"]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn acknowledged_pieces_past_the_bytes_go_oldest_first() {
        let (store, dir) = store();
        let mut ids = IdGen::new();
        let a = row(&mut ids);
        store.add_thread(&a).unwrap();
        let big: Vec<(u64, i64, String)> = (1..=4).map(|seq| (seq, 0, format!("{seq}{}", "x".repeat(99)))).collect();
        store.append(&a.thread, &big, &[], &[], &[], "{}").unwrap();
        store.append(&a.thread, &[(5, 0, "y".repeat(1_000))], &[], &[], &[], "{}").unwrap();
        for seq in 1..=4 {
            store.ack_at(&a.thread, seq, 100 + seq as i64).unwrap();
        }
        // 4 x 100 bytes acknowledged; 250 keeps the newest two.
        let keep = SpoolKeep { max_bytes: 250, ..KEEP };
        assert_eq!(store.prune_acked_with(110, keep).unwrap(), 2);
        let rows = all_rows(&store);
        let kept: Vec<char> = frames_of(&rows, true).iter().map(|frame| frame.chars().next().unwrap()).collect();
        assert_eq!(kept, ['3', '4']);
        assert_eq!(frames_of(&rows, false).len(), 1, "the large piece still waiting is never let go");
        // One acknowledged piece larger than the bound goes too.
        let keep = SpoolKeep { max_bytes: 50, ..KEEP };
        assert_eq!(store.prune_acked_with(110, keep).unwrap(), 2);
        assert!(frames_of(&all_rows(&store), true).is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn acknowledgements_let_go_of_old_pieces_as_they_are_written() {
        let (store, dir) = store();
        let mut ids = IdGen::new();
        let a = row(&mut ids);
        store.add_thread(&a).unwrap();
        store.append(&a.thread, &pieces("a", 1..=3), &[], &[], &[], "{}").unwrap();
        store.ack_at(&a.thread, 1, 1_000).unwrap();
        store.ack_at(&a.thread, 2, 1_000 + SPOOL_ACKED_KEEP.keep_ms / 2).unwrap();
        assert_eq!(frames_of(&all_rows(&store), true), ["a1", "a2"], "within the keep, and within the pause between prunes");
        store.ack_at(&a.thread, 3, 2_000 + SPOOL_ACKED_KEEP.keep_ms).unwrap();
        assert_eq!(frames_of(&all_rows(&store), true), ["a2", "a3"], "the one past the keep went with the next acknowledgement");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The hub holds 2 of `a`, which it had acknowledged to 4; 5 and 6 it
    /// never had. Each waits again, numbered anew in order, after `b`'s.
    #[test]
    fn a_hub_put_back_is_sent_what_it_lost_then_what_it_never_had_in_order() {
        let (store, dir) = store();
        let mut ids = IdGen::new();
        let (a, b) = (row(&mut ids), row(&mut ids));
        store.add_thread(&a).unwrap();
        store.add_thread(&b).unwrap();
        store.append(&a.thread, &pieces("a", 1..=4), &[], &[], &[], "{}").unwrap();
        store.ack_at(&a.thread, 4, 1_000).unwrap();
        store.append(&b.thread, &pieces("b", 1..=1), &[], &[], &[], "{}").unwrap();
        store.append(&a.thread, &pieces("a", 5..=6), &[], &[], &[], "{}").unwrap();
        assert_eq!(waiting(&store), ["b1", "a5", "a6"]);
        let rev = store.spool_rev();

        let places_before: Vec<i64> = {
            let db = store.db();
            let mut statement = db.prepare("SELECT n FROM spool WHERE thread = ?1 AND seq > 2 ORDER BY seq").unwrap();
            statement.query_map([a.thread.as_str()], |row| row.get(0)).unwrap().collect::<Result<_, _>>().unwrap()
        };

        let welcomed = store.welcome(&[(a.thread.clone(), 2)], 2_000).unwrap();
        assert_eq!(
            welcomed.rolled_back,
            [RolledBack { thread: a.thread.clone(), hub_has: 2, acked_was: 4, replayed: 2, pending: 2, missing: vec![] }]
        );
        // Waiting again in place: in the order they were made, the lost
        // ones ahead of the newer, with no gap.
        assert_eq!(waiting(&store), ["a3", "a4", "b1", "a5", "a6"]);
        let numbers: Vec<i64> = store.kept_after(0, 10).unwrap().into_iter().filter(|(_, _, frame)| frame.starts_with('a')).map(|(n, _, _)| n).collect();
        assert_eq!(numbers, places_before, "no row is written again");
        let ats: Vec<i64> = store.kept_after(0, 10).unwrap().into_iter().filter(|(_, _, frame)| frame.starts_with('a')).map(|(_, at, _)| at).collect();
        assert_eq!(ats, [3, 4, 5, 6], "each keeps when it was made");
        let bytes: Option<i64> = store.db().query_row("SELECT MAX(bytes) FROM spool WHERE thread = ?1 AND seq > 2", [a.thread.as_str()], |row| row.get(0)).unwrap();
        assert_eq!(bytes, None, "waiting again, its size is noted at its next acknowledgement");
        assert_eq!(acked(&store, &a.thread), 2);
        assert_eq!(base(&store, &a.thread), 2);
        assert_eq!(frames_of(&all_rows(&store), true), ["a1", "a2"], "what the hub still holds stays acknowledged");
        assert!(store.spool_rev() > rev, "the line reads the spool again");
        assert!(store.has_unacked_or_open(&a.thread).unwrap());

        // The same welcome again (a reconnect before anything went) changes nothing.
        let again = store.welcome(&[(a.thread.clone(), 2)], 2_100).unwrap();
        assert!(again.rolled_back.is_empty());
        assert_eq!(store.kept_after(0, 10).unwrap().into_iter().filter(|(_, _, frame)| frame.starts_with('a')).map(|(n, _, _)| n).collect::<Vec<_>>(), numbers);
        assert_eq!(waiting(&store), ["a3", "a4", "b1", "a5", "a6"]);
        assert_eq!(acked(&store, &a.thread), 2);

        // The hub takes them again: acknowledged as before.
        store.ack_at(&a.thread, 6, 2_200).unwrap();
        assert_eq!(waiting(&store), ["b1"]);
        assert_eq!(acked(&store, &a.thread), 6);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The first piece the hub lost is no longer here: nothing can follow
    /// on from what it holds, so nothing waits again and nothing changes;
    /// the pieces kept past the gap stay acknowledged, let go in their time.
    #[test]
    fn a_hub_put_back_past_the_first_piece_kept_is_told_the_gap_and_nothing_changes() {
        let (store, dir) = store();
        let mut ids = IdGen::new();
        let a = row(&mut ids);
        store.add_thread(&a).unwrap();
        store.append(&a.thread, &pieces("a", 1..=6), &[], &[], &[], "{}").unwrap();
        store.ack_at(&a.thread, 3, 1_000).unwrap();
        store.ack_at(&a.thread, 5, 1_500).unwrap();
        // Only 4 and 5 are kept.
        store.prune_acked_with(1_600, SpoolKeep { max_rows: 2, ..KEEP }).unwrap();
        let welcomed = store.welcome(&[(a.thread.clone(), 1)], 1_700).unwrap();
        assert_eq!(
            welcomed.rolled_back,
            [RolledBack { thread: a.thread.clone(), hub_has: 1, acked_was: 5, replayed: 0, pending: 1, missing: vec![(2, 3)] }]
        );
        assert_eq!(waiting(&store), ["a6"], "what already waited, and nothing kept past the gap");
        assert_eq!(frames_of(&all_rows(&store), true), ["a4", "a5"], "still acknowledged");
        assert_eq!(acked(&store, &a.thread), 5, "unchanged");

        // A thread with nothing waiting is not kept open by a gap, and its
        // pieces past the gap go in their time.
        let c = row(&mut ids);
        store.add_thread(&c).unwrap();
        store.append(&c.thread, &pieces("c", 1..=3), &[], &[], &[], "{}").unwrap();
        store.ack_at(&c.thread, 3, 2_000).unwrap();
        store.db().execute("DELETE FROM spool WHERE thread = ?1 AND seq < 3", [c.thread.as_str()]).unwrap();
        let welcomed = store.welcome(&[(c.thread.clone(), 1)], 2_100).unwrap();
        assert_eq!(
            welcomed.rolled_back,
            [RolledBack { thread: c.thread.clone(), hub_has: 1, acked_was: 3, replayed: 0, pending: 0, missing: vec![(2, 2)] }]
        );
        assert_eq!(acked(&store, &c.thread), 3);
        assert!(!store.has_unacked_or_open(&c.thread).unwrap());
        store.prune_acked_with(2_000 + KEEP.keep_ms + 1, KEEP).unwrap();
        assert!(!all_rows(&store).iter().any(|(frame, _)| frame.starts_with('c')), "let go in their time");

        // Nothing kept at all: everything it lost is the gap.
        let b = row(&mut ids);
        store.add_thread(&b).unwrap();
        store.append(&b.thread, &pieces("b", 1..=4), &[], &[], &[], "{}").unwrap();
        store.ack_at(&b.thread, 3, 2_000).unwrap();
        store.prune_acked_with(100_000, KEEP).unwrap();
        let welcomed = store.welcome(&[(b.thread.clone(), 1)], 100_000).unwrap();
        assert_eq!(
            welcomed.rolled_back,
            [RolledBack { thread: b.thread.clone(), hub_has: 1, acked_was: 3, replayed: 0, pending: 1, missing: vec![(2, 3)] }]
        );
        assert_eq!(acked(&store, &b.thread), 3);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Kept: 2, 3 and 5 of the 5 the hub lost (it holds 1). 2 and 3 follow
    /// on and wait again; 4 is gone, so 5 stays acknowledged.
    #[test]
    fn a_hub_put_back_over_a_gap_is_sent_only_what_follows_on_from_what_it_holds() {
        let (store, dir) = store();
        let mut ids = IdGen::new();
        let a = row(&mut ids);
        store.add_thread(&a).unwrap();
        store.append(&a.thread, &pieces("a", 1..=6), &[], &[], &[], "{}").unwrap();
        store.ack_at(&a.thread, 5, 1_000).unwrap();
        store.db().execute("DELETE FROM spool WHERE thread = ?1 AND seq IN (1, 4)", [a.thread.as_str()]).unwrap();
        let rev = store.spool_rev();
        let welcomed = store.welcome(&[(a.thread.clone(), 1)], 1_100).unwrap();
        assert_eq!(
            welcomed.rolled_back,
            [RolledBack { thread: a.thread.clone(), hub_has: 1, acked_was: 5, replayed: 2, pending: 1, missing: vec![(4, 4)] }]
        );
        assert_eq!(waiting(&store), ["a2", "a3", "a6"]);
        assert_eq!(frames_of(&all_rows(&store), true), ["a5"], "past the gap: still acknowledged");
        assert_eq!(acked(&store, &a.thread), 1);
        assert_eq!(base(&store, &a.thread), 1);
        assert!(store.spool_rev() > rev);
        assert_eq!(gap(&store, &a.thread), Some((3, 5)));

        // Those sent again acknowledged: the mark goes on past the gap, as
        // for a thread whose gap comes first.
        store.ack_at(&a.thread, 3, 1_200).unwrap();
        assert_eq!((acked(&store, &a.thread), base(&store, &a.thread)), (5, 5));
        assert_eq!(gap(&store, &a.thread), None);
        assert_eq!(waiting(&store), ["a6"]);
        // The hub, holding 3, is put back no further: only the gap is told.
        let welcomed = store.welcome(&[(a.thread.clone(), 3)], 1_300).unwrap();
        assert_eq!(
            welcomed.rolled_back,
            [RolledBack { thread: a.thread.clone(), hub_has: 3, acked_was: 5, replayed: 0, pending: 1, missing: vec![(4, 4)] }]
        );
        assert_eq!((acked(&store, &a.thread), waiting(&store)), (5, vec!["a6".to_string()]));
        let _ = std::fs::remove_dir_all(dir);
    }

    fn gap(store: &Store, thread: &ThreadId) -> Option<(i64, i64)> {
        store
            .db()
            .query_row("SELECT resume, upto FROM thread_gaps WHERE thread = ?1", [thread.as_str()], |row| Ok((row.get(0)?, row.get(1)?)))
            .optional()
            .unwrap()
    }

    /// A finished thread put back over a gap past what follows on from what
    /// the hub holds, nothing else waiting: open while those sent again
    /// wait, and not once the hub holds them (in a welcome or an
    /// acknowledgement), its list past the gap notwithstanding.
    #[test]
    fn a_thread_put_back_over_a_gap_in_its_middle_is_not_kept_open_once_what_followed_on_is_acknowledged() {
        let (store, dir) = store();
        let mut ids = IdGen::new();
        let merge = r#"{"seq":5}"#;
        for by_welcome in [false, true] {
            let a = row(&mut ids);
            store.add_thread(&a).unwrap();
            store.append(&a.thread, &pieces("a", 1..=5), &[], &[], &[], merge).unwrap();
            store.ack_at(&a.thread, 5, 1_000).unwrap();
            assert!(!store.has_unacked_or_open(&a.thread).unwrap());
            store.db().execute("DELETE FROM spool WHERE thread = ?1 AND seq = 4", [a.thread.as_str()]).unwrap();
            let welcomed = store.welcome(&[(a.thread.clone(), 1)], 1_100).unwrap();
            assert_eq!(
                welcomed.rolled_back,
                [RolledBack { thread: a.thread.clone(), hub_has: 1, acked_was: 5, replayed: 2, pending: 0, missing: vec![(4, 4)] }]
            );
            assert!(store.has_unacked_or_open(&a.thread).unwrap(), "what is sent again waits");
            if by_welcome {
                assert!(store.welcome(&[(a.thread.clone(), 3)], 1_200).unwrap().rolled_back.iter().all(|back| back.replayed == 0));
            } else {
                store.ack_at(&a.thread, 3, 1_200).unwrap();
            }
            assert_eq!(acked(&store, &a.thread), 5);
            assert!(!store.has_unacked_or_open(&a.thread).unwrap(), "done, with only the gap left");
        }

        // Put back again with no gap: a mark already passed (left by an
        // older node, its `resume` at or below the acknowledged mark) is
        // let go.
        let b = row(&mut ids);
        store.add_thread(&b).unwrap();
        store.append(&b.thread, &pieces("b", 1..=4), &[], &[], &[], r#"{"seq":4}"#).unwrap();
        store.ack_at(&b.thread, 4, 1_000).unwrap();
        store.db().execute("INSERT INTO thread_gaps (thread, resume, upto) VALUES (?1, 3, 9)", [b.thread.as_str()]).unwrap();
        store.welcome(&[(b.thread.clone(), 1)], 1_100).unwrap();
        assert_eq!(gap(&store, &b.thread), None);
        store.ack_at(&b.thread, 4, 1_200).unwrap();
        assert_eq!(acked(&store, &b.thread), 4);

        // Forgotten, nothing of its gap is left.
        store.db().execute("INSERT INTO thread_gaps (thread, resume, upto) VALUES (?1, 3, 9)", [b.thread.as_str()]).unwrap();
        store.forget_thread(&b.thread).unwrap();
        assert_eq!(gap(&store, &b.thread), None);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Put back again before what was sent again is acknowledged, the hub
    /// now short of it too: the gap still waiting is kept (with no gap of
    /// its own) or carried on to (with one), so the thread is not kept open
    /// once all is acknowledged.
    #[test]
    fn a_second_put_back_before_the_first_is_acknowledged_keeps_the_gap_still_waiting() {
        let (store, dir) = store();
        let mut ids = IdGen::new();

        // No gap of its own: the mark waiting at 3 stays.
        let a = row(&mut ids);
        store.add_thread(&a).unwrap();
        store.append(&a.thread, &pieces("a", 1..=5), &[], &[], &[], r#"{"seq":5}"#).unwrap();
        store.ack_at(&a.thread, 5, 1_000).unwrap();
        store.db().execute("DELETE FROM spool WHERE thread = ?1 AND seq = 4", [a.thread.as_str()]).unwrap();
        store.welcome(&[(a.thread.clone(), 2)], 1_100).unwrap();
        assert_eq!((acked(&store, &a.thread), gap(&store, &a.thread)), (2, Some((3, 5))));
        let welcomed = store.welcome(&[(a.thread.clone(), 1)], 1_200).unwrap();
        let [back] = welcomed.rolled_back.as_slice() else { panic!("one put back: {:?}", welcomed.rolled_back) };
        assert_eq!((back.acked_was, back.replayed, back.missing.as_slice()), (2, 1, &[][..]));
        assert_eq!((acked(&store, &a.thread), gap(&store, &a.thread)), (1, Some((3, 5))));
        assert_eq!(waiting(&store), ["a2", "a3"]);
        store.ack_at(&a.thread, 3, 1_300).unwrap();
        assert_eq!((acked(&store, &a.thread), base(&store, &a.thread), gap(&store, &a.thread)), (5, 5, None));
        assert!(!store.has_unacked_or_open(&a.thread).unwrap(), "done, with only the gap left");

        // A gap of its own, below the one waiting: the mark goes on to the
        // further of the two once what follows on from 1 is acknowledged.
        let b = row(&mut ids);
        store.add_thread(&b).unwrap();
        store.append(&b.thread, &pieces("b", 1..=10), &[], &[], &[], r#"{"seq":10}"#).unwrap();
        store.ack_at(&b.thread, 10, 2_000).unwrap();
        store.db().execute("DELETE FROM spool WHERE thread = ?1 AND seq = 7", [b.thread.as_str()]).unwrap();
        store.welcome(&[(b.thread.clone(), 5)], 2_100).unwrap();
        assert_eq!((acked(&store, &b.thread), gap(&store, &b.thread)), (5, Some((6, 10))));
        store.db().execute("DELETE FROM spool WHERE thread = ?1 AND seq = 3", [b.thread.as_str()]).unwrap();
        let welcomed = store.welcome(&[(b.thread.clone(), 1)], 2_200).unwrap();
        let [back] = welcomed.rolled_back.as_slice() else { panic!("one put back: {:?}", welcomed.rolled_back) };
        assert_eq!((back.acked_was, back.replayed, back.missing.as_slice()), (5, 1, &[(3, 3)][..]));
        assert_eq!((acked(&store, &b.thread), gap(&store, &b.thread)), (1, Some((2, 10))));
        assert_eq!(waiting(&store), ["b2", "b6"]);
        store.ack_at(&b.thread, 2, 2_300).unwrap();
        assert_eq!((acked(&store, &b.thread), base(&store, &b.thread), gap(&store, &b.thread)), (10, 10, None));
        assert!(store.has_unacked_or_open(&b.thread).unwrap(), "6 still waits");
        store.ack_at(&b.thread, 6, 2_400).unwrap();
        assert!(!store.has_unacked_or_open(&b.thread).unwrap(), "done, with only the gaps left");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Rows whose places do not follow their numbers (a file written
    /// otherwise) are written again, those sent again then those waiting,
    /// in the order of their numbers, after every other row.
    #[test]
    fn a_hub_put_back_whose_rows_are_out_of_place_has_them_written_again_in_order() {
        let (store, dir) = store();
        let mut ids = IdGen::new();
        let (a, b) = (row(&mut ids), row(&mut ids));
        store.add_thread(&a).unwrap();
        store.add_thread(&b).unwrap();
        store.append(&a.thread, &pieces("a", 1..=4), &[], &[], &[], "{}").unwrap();
        store.ack_at(&a.thread, 4, 1_000).unwrap();
        store.append(&b.thread, &pieces("b", 1..=1), &[], &[], &[], "{}").unwrap();
        store.append(&a.thread, &pieces("a", 5..=5), &[], &[], &[], "{}").unwrap();
        // 3 moved past every other row.
        store.db().execute("UPDATE spool SET n = 1000 WHERE thread = ?1 AND seq = 3", [a.thread.as_str()]).unwrap();
        let welcomed = store.welcome(&[(a.thread.clone(), 2)], 1_100).unwrap();
        assert_eq!(
            welcomed.rolled_back,
            [RolledBack { thread: a.thread.clone(), hub_has: 2, acked_was: 4, replayed: 2, pending: 1, missing: vec![] }]
        );
        assert_eq!(waiting(&store), ["b1", "a3", "a4", "a5"]);
        let ats: Vec<i64> = store.kept_after(0, 10).unwrap().into_iter().skip(1).map(|(_, at, _)| at).collect();
        assert_eq!(ats, [3, 4, 5], "each keeps when it was made");
        assert_eq!(frames_of(&all_rows(&store), true), ["a1", "a2"]);
        assert_eq!(acked(&store, &a.thread), 2);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A welcome lets go of pieces acknowledged past their keeping.
    #[test]
    fn a_welcome_lets_go_of_pieces_acknowledged_long_ago() {
        let (store, dir) = store();
        let mut ids = IdGen::new();
        let a = row(&mut ids);
        store.add_thread(&a).unwrap();
        store.append(&a.thread, &pieces("a", 1..=3), &[], &[], &[], "{}").unwrap();
        store.ack_at(&a.thread, 2, 1_000).unwrap();
        store.welcome(&[], 1_000 + SPOOL_ACKED_KEEP.keep_ms + 1).unwrap();
        assert!(frames_of(&all_rows(&store), true).is_empty());
        assert_eq!(waiting(&store), ["a3"]);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A clock put back (now before the last prune) prunes at once rather
    /// than waiting for it to catch up.
    #[test]
    fn an_acknowledgement_after_the_clock_went_back_lets_go_of_old_pieces() {
        let (store, dir) = store();
        let mut ids = IdGen::new();
        let a = row(&mut ids);
        store.add_thread(&a).unwrap();
        store.append(&a.thread, &pieces("a", 1..=3), &[], &[], &[], "{}").unwrap();
        store.ack_at(&a.thread, 1, 1_000).unwrap();
        store.acked_pruned_at.store(10_000_000, std::sync::atomic::Ordering::Release);
        store.ack_at(&a.thread, 2, 1_000_000).unwrap();
        assert_eq!(frames_of(&all_rows(&store), true), ["a2"], "the one past its keeping went");
        assert_eq!(store.acked_pruned_at.load(std::sync::atomic::Ordering::Acquire), 1_000_000);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The sweep lets go of a burst a batch at a time, all of it.
    #[test]
    fn acknowledged_pieces_past_one_batch_all_go_a_batch_at_a_time() {
        let (store, dir) = store();
        let mut ids = IdGen::new();
        let a = row(&mut ids);
        store.add_thread(&a).unwrap();
        store.append(&a.thread, &pieces("a", 1..=8), &[], &[], &[], "{}").unwrap();
        store.ack_at(&a.thread, 7, 1_000).unwrap();
        assert_eq!(store.prune_acked_batched(1_000_000, KEEP, 2, PRUNE_ACKED_BYTES).unwrap(), 7);
        assert!(frames_of(&all_rows(&store), true).is_empty());
        assert_eq!(waiting(&store), ["a8"]);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A batch stops at its bytes as well as its rows (the first piece goes
    /// whatever its size), and says more may be left; the sweep goes on
    /// until all of it went.
    #[test]
    fn acknowledged_pieces_go_a_batch_of_bytes_at_a_time() {
        let (store, dir) = store();
        let mut ids = IdGen::new();
        let a = row(&mut ids);
        store.add_thread(&a).unwrap();
        // Each frame two bytes ("a1".."a8").
        store.append(&a.thread, &pieces("a", 1..=8), &[], &[], &[], "{}").unwrap();
        store.ack_at(&a.thread, 7, 1_000).unwrap();
        let prune = |batch: usize, bytes: i64| {
            let mut db = store.db();
            let tx = db.transaction().unwrap();
            let pruned = Store::prune_acked_in(&tx, 1_000_000, KEEP, batch, bytes).unwrap();
            tx.commit().unwrap();
            pruned
        };
        assert_eq!(prune(100, 5), Pruned { rows: 3, more: true }, "0, 2 and 4 bytes before each: under 5");
        assert_eq!(frames_of(&all_rows(&store), true), ["a4", "a5", "a6", "a7"], "the oldest went");
        assert_eq!(prune(100, 1), Pruned { rows: 1, more: true }, "one goes past the bytes");
        assert_eq!(prune(100, 1_000), Pruned { rows: 3, more: false });
        assert_eq!(prune(100, 1_000), Pruned { rows: 0, more: false });

        store.append(&a.thread, &pieces("a", 9..=12), &[], &[], &[], "{}").unwrap();
        store.ack_at(&a.thread, 12, 2_000).unwrap();
        assert_eq!(store.prune_acked_batched(1_000_000, KEEP, 1_000, 3).unwrap(), 5, "a8 and a9, then 10 to 12 (three bytes each) one at a time");
        assert!(all_rows(&store).is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// An acknowledgement, and whether a thread has any piece waiting,
    /// read the thread's waiting pieces by their own index.
    #[test]
    fn a_threads_waiting_pieces_are_found_by_their_own_index() {
        let (store, dir) = store();
        let plan = |sql: &str| -> String {
            let db = store.db();
            let mut statement = db.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
            let rows: Vec<String> = statement.query_map([], |row| row.get::<_, String>(3)).unwrap().collect::<Result<_, _>>().unwrap();
            rows.join("; ")
        };
        let acknowledging = plan("UPDATE spool SET acked_at = 1, bytes = length(CAST(frame AS BLOB)) WHERE thread = 't' AND seq <= 5 AND acked_at IS NULL");
        assert!(acknowledging.contains("spool_waiting_thread"), "{acknowledging}");
        let open = plan("SELECT EXISTS (SELECT 1 FROM spool WHERE thread = 't' AND acked_at IS NULL)");
        assert!(open.contains("spool_waiting_thread"), "{open}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn one_welcome_puts_back_many_threads_moves_others_on_and_leaves_the_unnamed() {
        let (store, dir) = store();
        let mut ids = IdGen::new();
        let (a, b, c, d) = (row(&mut ids), row(&mut ids), row(&mut ids), row(&mut ids));
        for thread in [&a, &b, &c, &d] {
            store.add_thread(thread).unwrap();
            store.append(&thread.thread, &pieces("p", 1..=4), &[], &[], &[], "{}").unwrap();
        }
        store.ack_at(&a.thread, 4, 1_000).unwrap();
        store.ack_at(&b.thread, 3, 1_000).unwrap();
        store.ack_at(&c.thread, 1, 1_000).unwrap();
        store.ack_at(&d.thread, 4, 1_000).unwrap();
        // a and b put back; c moved on; d not named (the hub holds nothing
        // of it, or it is no longer this node's): left as it is.
        let welcomed = store.welcome(&[(a.thread.clone(), 1), (b.thread.clone(), 0), (c.thread.clone(), 3)], 1_100).unwrap();
        let back: Vec<(ThreadId, u64, u64)> = welcomed.rolled_back.iter().map(|back| (back.thread.clone(), back.replayed, back.pending)).collect();
        assert_eq!(back, [(a.thread.clone(), 3, 0), (b.thread.clone(), 3, 1)]);
        assert_eq!((acked(&store, &a.thread), acked(&store, &b.thread), acked(&store, &c.thread), acked(&store, &d.thread)), (1, 0, 3, 4));
        let waiting_now = waiting(&store);
        assert_eq!(waiting_now.len(), 3 + 4 + 1);
        assert_eq!(store.kept().unwrap(), 8);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_acknowledgement_of_a_session_before_the_last_welcome_is_not_written() {
        let (store, dir) = store();
        let mut ids = IdGen::new();
        let a = row(&mut ids);
        store.add_thread(&a).unwrap();
        store.append(&a.thread, &pieces("a", 1..=4), &[], &[], &[], "{}").unwrap();
        let first = store.welcome(&[], 1_000).unwrap();
        assert!(store.ack_since(&a.thread, 4, first.epoch).unwrap());
        // The hub is put back; its next welcome says it holds 2.
        let second = store.welcome(&[(a.thread.clone(), 2)], 2_000).unwrap();
        assert!(second.epoch > first.epoch);
        // The first session's writer, late, acknowledges what the hub lost.
        assert!(!store.ack_since(&a.thread, 4, first.epoch).unwrap());
        assert_eq!(acked(&store, &a.thread), 2);
        assert_eq!(waiting(&store), ["a3", "a4"]);
        assert!(store.ack_since(&a.thread, 3, second.epoch).unwrap());
        assert_eq!(waiting(&store), ["a4"]);
        let _ = std::fs::remove_dir_all(dir);
    }
}
