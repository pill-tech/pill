//! Past sessions: folders of them on this machine, indexed where they lie.
//!
//! The hub names a folder and what its sessions are written in (a
//! [`SourceOrder`]). The node keeps its own index of the folder in a file of
//! its own, `sessions.sqlite3`: for each session file its name, size and
//! time and the few things read from it, and for each session the file that
//! counts (of two files with one id, the one changed last). A file is read
//! again only when its size or time changed (a session kept as a SQLite file
//! also when its stamp did, or it has none), and the folder is watched, so a
//! change costs the reading of the one file it touched.
//!
//! Each change to a source's index gives the session it changes the next
//! version of that source. The rows go to the hub as they change, each with
//! the session's entries, so the hub holds every session whole; after a
//! reconnect the hub says the last version it holds whole and gets what is
//! newer.
//! Nothing here writes to a source's folder: the person's own sessions,
//! under their own home (`~/`, [`expand`]), are only read. Where a thread is
//! continued from a session, the copy is placed where the thread's harness
//! finds it: in the harness's own folder inside the node's
//! (`<data>/homes/<harness>/…`, its shape's `place_in`), or for the open
//! format in the thread's work folder (`.pill/`, with one line in its
//! repository's `.git/info/exclude`). A harness that keeps its sessions in
//! a store of its own takes the copy into its own store in its folder inside
//! the node's. Copies are taken away when the thread is archived or removed.
//! The index leaves out the copies it placed.

use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use pill_proto::wire::{
    NodeFrame, PastEntry, SessionBody, SessionPage, SessionRow, SessionShape, SessionsFrame, SourceFormat, SourceOrder, SourceState, SourceStateFrame,
};
use pill_platform::sealed_root::{FileIdentity, at::{self, Dir}, name_from_bytes};
use rusqlite::{Connection, OptionalExtension, params};

#[cfg(not(unix))]
use crate::harness_tools::write_at;
use crate::harness_tools::{HeldExclude, exclude_git, lexical_from};
use crate::node::{Node, now_ms};
use crate::past::{self, Head, Kind};
use crate::session_roots::Lost;
use crate::watch::{self, Change};

mod listed;
mod stored;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS sources (
    source TEXT PRIMARY KEY,
    format TEXT NOT NULL,
    version INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS files (
    source TEXT NOT NULL,
    path TEXT NOT NULL,
    size INTEGER NOT NULL,
    mtime INTEGER NOT NULL,
    born INTEGER NOT NULL,
    id TEXT,
    skipped TEXT,
    title TEXT NOT NULL DEFAULT '',
    first TEXT NOT NULL DEFAULT '',
    began INTEGER,
    ended INTEGER,
    folder TEXT,
    parent TEXT,
    grp TEXT,
    tool TEXT,
    model TEXT,
    PRIMARY KEY (source, path)
);
CREATE INDEX IF NOT EXISTS files_by_id ON files (source, id);
-- The few files skipped, so counting them does not read every file's row.
CREATE INDEX IF NOT EXISTS files_skipped ON files (source, path) WHERE skipped IS NOT NULL;
CREATE TABLE IF NOT EXISTS rows (
    source TEXT NOT NULL,
    id TEXT NOT NULL,
    version INTEGER NOT NULL,
    path TEXT,
    PRIMARY KEY (source, id)
);
CREATE INDEX IF NOT EXISTS rows_by_version ON rows (source, version);
CREATE TABLE IF NOT EXISTS continued (
    thread TEXT PRIMARY KEY,
    source TEXT NOT NULL,
    session TEXT NOT NULL,
    harness TEXT NOT NULL,
    resume TEXT NOT NULL,
    folder TEXT NOT NULL,
    copy TEXT NOT NULL,
    placed TEXT NOT NULL
);
-- The git exclude files the node added `.pill/` to, so it takes out only
-- the line it put in.
CREATE TABLE IF NOT EXISTS excluded (
    file TEXT PRIMARY KEY
);
-- The copies still in the `.pill` of a folder when their thread was
-- forgotten: the line stays while one is there.
CREATE TABLE IF NOT EXISTS left_behind (
    placed TEXT PRIMARY KEY,
    folder TEXT NOT NULL
);
-- The git folder of the repository each such copy was placed in, until the
-- copy is taken away: its folder may not tell later (one shut, or on a disk
-- that is not there).
CREATE TABLE IF NOT EXISTS placed_in (
    placed TEXT PRIMARY KEY,
    git TEXT NOT NULL
);
-- The folders besides a harness's own that a look offered (whole paths):
-- as sources they are read by the rules they were counted by ([`Extra`]).
CREATE TABLE IF NOT EXISTS extra_folders (
    folder TEXT PRIMARY KEY
);
";

/// The line that keeps the node's `.pill` folders out of a repository.
const EXCLUDE_LINE: &str = ".pill/";

/// Where the copy of a session of the open format is placed in a thread's
/// folder.
const PILL_FOLDER: &str = ".pill";

/// Added to `continued` after it was first made: the message whose turn
/// opened with a session of the open format.
const OPENED_BY: &str = "ALTER TABLE continued ADD COLUMN opened_by TEXT";

/// Added to `files` after it was first made: a session kept as a SQLite
/// file, its stamp when last read (`usage::sqlite_stamp_hash`). None for
/// every other file, and for one whose stamp could not be taken safely.
const FILES_STAMP: &str = "ALTER TABLE files ADD COLUMN stamp INTEGER";

/// How much of an open-format session's end goes in the first message of the
/// thread that goes on from it: a screenful.
const SCREEN_LINES: usize = 40;
const SCREEN_CHARS: usize = 4_000;
const ENTRY_CHARS: usize = 600;

/// How many rows go in one frame.
const ROWS_AT_ONCE: usize = 500;
/// About how many bytes of sessions' entries go in one frame.
const BODY_BYTES: usize = 2 << 20;
/// The longest a part of an entry (what was said, thought, sent or got
/// back) goes to the hub, a name (an action, a tool, who), how many files,
/// and whatever else a line held; and the most one entry may be.
const ENTRY_PART_MOST: usize = 256 << 10;
const NAME_MOST: usize = 4 << 10;
const FILES_MOST: usize = 100;
const REST_MOST: usize = 64 << 10;
const ENTRY_MOST: usize = 1 << 20;
/// A session being written to goes to the hub at most this often.
const RESEND_GAP: Duration = Duration::from_secs(3);
/// A session that could not be read is read again after this, doubled for
/// each try, up to `RETRY_MOST`.
const RETRY_FIRST: Duration = Duration::from_secs(30);
const RETRY_MOST: Duration = Duration::from_secs(60 * 60);
/// How often what waits to go to the hub is looked at again.
const LOOK_AGAIN: Duration = Duration::from_millis(500);
/// A page of a session, when the hub names no size, and at most.
const PAGE: u32 = 200;
const PAGE_MOST: u32 = 2_000;
/// Changes that come this close together are taken as one: a harness
/// appending to a transcript line by line has the burst read once, not once
/// a line.
const GATHER: Duration = Duration::from_millis(250);
/// A look at a whole source that found no session file changed reads the
/// usage of its whole folder again only this long after the last such
/// reading: a folder's usage is read whole when it starts and whenever a
/// look at it finds a change, and this is the floor for usage in files the
/// index does not list.
const FULL_USAGE_EVERY: Duration = Duration::from_secs(10 * 60);
/// How often a folder that is not there is looked for.
const LOOK_FOR_FOLDER: Duration = Duration::from_secs(5);
/// How often a folder that cannot be read is tried again.
const LOOK_AGAIN_UNREADABLE: Duration = Duration::from_secs(60);
/// How often the stores of a source read for its usage alone, kept at
/// known places, are looked at: a size and time of each, and of its log.
const LOOK_AT_STORES: Duration = Duration::from_secs(2);
/// How many files are read at once when a folder is indexed.
const READERS: usize = 4;

/// A file under a source's folder, as found on disk.
#[derive(Clone, Debug)]
struct Found {
    path: String,
    size: u64,
    mtime: i64,
    born: i64,
    id: Option<String>,
    /// A session kept as a SQLite file: its stamp ([`stamp_of`]).
    stamp: Option<i64>,
}

/// A file as the index has it.
#[derive(Clone, Debug)]
struct Known {
    size: u64,
    mtime: i64,
    stamp: Option<i64>,
    head: Head,
}

/// A thread made from a past session.
#[derive(Clone, Debug)]
pub struct Continued {
    pub harness: String,
    /// The id the copy goes by: what the harness resumes. Empty for a
    /// session of the open format, which no harness resumes.
    pub resume: String,
    /// The folder the session worked in.
    pub folder: String,
    /// The copy, in the node's folder.
    pub copy: PathBuf,
    /// Where the harness finds it: in the harness's folder of sessions, or
    /// for the open format in the thread's folder.
    pub placed: PathBuf,
}

impl Continued {
    pub fn open_format(&self) -> bool {
        self.resume.is_empty()
    }

    /// The copy was taken in by the harness's own command, and placed
    /// nowhere by the node.
    pub fn by_command(&self) -> bool {
        self.placed.as_os_str().is_empty()
    }
}

pub struct Sessions {
    db: Mutex<Connection>,
    /// The node's folder: copies of continued sessions go under it.
    data: PathBuf,
    /// Each harness's shape of sessions, from its settings.
    shapes: RwLock<HashMap<String, SessionShape>>,
    /// Each source's last version, for the link.
    versions: Mutex<HashMap<String, u64>>,
    /// What was last said of each source ([`Sessions::say`]).
    states: Mutex<HashMap<String, SourceStateFrame>>,
    running: Mutex<HashMap<String, tokio::task::JoinHandle<()>>>,
    /// The session read last, kept for its next page.
    read_last: Mutex<Option<ReadLast>>,
    /// Where the node placed copies: the index leaves them out.
    placed: RwLock<HashSet<PathBuf>>,
    /// Held while a copy of the open format is placed or taken away, with the
    /// line that keeps it out of its repository ([`Sessions::placing`]).
    placing: Mutex<()>,
    /// Each harness's setup, from its settings: where its commands are.
    setups: RwLock<HashMap<String, pill_proto::wire::HarnessSetup>>,
    /// Each harness's home, from its settings: where a copy of a session is
    /// taken in by the harness's own command. Kept as the harness's row cut
    /// down to what that needs ([`home_row`]).
    homes: RwLock<HashMap<String, pill_proto::wire::HarnessSettings>>,
    /// Where the node writes and where it only reads.
    paths: crate::harness_tools::Paths,
    /// The index changed: there may be rows for the hub.
    pub changed: tokio::sync::Notify,
    /// Each session last sent to the hub whole, by source and id: a newer
    /// version that only adds entries goes on from it.
    sent_whole: Mutex<HashMap<(String, String), Whole>>,
    /// Sessions that could not be read whole, by source and id: read again
    /// later, less often each time.
    retry: Mutex<HashMap<(String, String), Retry>>,
    /// How the import of usage from transcripts stands.
    pub usage_progress: crate::usage::Progress,
    /// What the hub last said it holds of the usage queue.
    pub usage_sender: crate::usage::Sender,
    /// Each source's folders that could not be opened when it was last
    /// walked, and why the first could not.
    unreadable: Mutex<HashMap<String, (u64, Option<String>)>>,
}

/// A session as last sent to the hub whole.
#[derive(Clone, Copy, Debug)]
struct Whole {
    version: u64,
    count: usize,
    /// Of all its entries, and of all but the last.
    all: u64,
    but_last: u64,
    at: std::time::Instant,
}

#[derive(Clone, Copy, Debug)]
struct Retry {
    tries: u32,
    at: std::time::Instant,
}

/// A session's entries as they go to the hub, each cut to fit, with its size
/// and a hash of it.
#[derive(Debug, Default)]
pub struct Prepared {
    entries: Vec<PastEntry>,
    sizes: Vec<usize>,
    hashes: Vec<u64>,
}

impl Prepared {
    fn of(entries: &[PastEntry]) -> Self {
        let mut prepared = Prepared::default();
        for entry in entries {
            let entry = fit(entry.clone());
            let bytes = serde_json::to_vec(&entry).unwrap_or_default();
            prepared.sizes.push(bytes.len());
            prepared.hashes.push(hash_of(&bytes));
            prepared.entries.push(entry);
        }
        prepared
    }

    fn len(&self) -> usize {
        self.entries.len()
    }

    /// A hash of the first `count` entries.
    fn prefix(&self, count: usize) -> u64 {
        use std::hash::Hasher;
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        hasher.write_usize(count);
        for hash in &self.hashes[..count.min(self.hashes.len())] {
            hasher.write_u64(*hash);
        }
        hasher.finish()
    }
}

fn hash_of(bytes: &[u8]) -> u64 {
    use std::hash::Hasher;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    hasher.write(bytes);
    hasher.finish()
}

/// `~/` at the start of a folder is the person's own home folder
/// ([`crate::harness_tools::real_home`]), which is only read.
pub fn expand(folder: &str) -> PathBuf {
    match folder.strip_prefix("~/") {
        Some(rest) => crate::harness_tools::real_home().join(rest),
        None if folder == "~" => crate::harness_tools::real_home(),
        None => PathBuf::from(folder),
    }
}

/// A harness's row cut down to what its home is prepared and named from: its
/// name, `home`, `tools` (where its skills go), and `files` with its
/// `account`'s (OpenCode is given only a settings file they write).
fn home_row(table: &pill_proto::wire::HarnessSettings) -> pill_proto::wire::HarnessSettings {
    pill_proto::wire::HarnessSettings {
        harness: table.harness.clone(),
        home: table.home.clone(),
        tools: table.tools.clone(),
        files: table.files.clone(),
        account: table.account.clone(),
        ..Default::default()
    }
}

fn mtime_of(meta: &std::fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|at| at.as_nanos() as i64)
        .unwrap_or(0)
}

fn born_of(meta: &std::fs::Metadata) -> i64 {
    meta.created()
        .ok()
        .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|at| at.as_millis() as i64)
        .unwrap_or_else(|| mtime_of(meta) / 1_000_000)
}

impl Sessions {
    pub fn open(data: &Path) -> anyhow::Result<Self> {
        let path = data.join("sessions.sqlite3");
        #[cfg(unix)]
        {
            use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
            std::fs::OpenOptions::new().create(true).append(true).mode(0o600).open(&path)?;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
        }
        let db = Connection::open(&path)?;
        db.pragma_update(None, "journal_mode", "WAL")?;
        db.pragma_update(None, "synchronous", "NORMAL")?;
        db.execute_batch(SCHEMA)?;
        let usage_epoch = crate::usage::migrate(&db)?;
        reread_empty_heads(&db)?;
        let has_opened_by: bool = db.prepare("SELECT 1 FROM pragma_table_info('continued') WHERE name = 'opened_by'")?.exists([])?;
        if !has_opened_by {
            db.execute_batch(OPENED_BY)?;
        }
        let has_stamp: bool = db.prepare("SELECT 1 FROM pragma_table_info('files') WHERE name = 'stamp'")?.exists([])?;
        if !has_stamp {
            db.execute_batch(FILES_STAMP)?;
        }
        let placed = {
            let mut statement = db.prepare("SELECT placed FROM continued")?;
            let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
            rows.map(|row| row.map(PathBuf::from)).collect::<Result<HashSet<_>, _>>()?
        };
        let versions = {
            let mut statement = db.prepare("SELECT source, version FROM sources")?;
            let rows = statement.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)? as u64)))?;
            rows.collect::<Result<HashMap<_, _>, _>>()?
        };
        Ok(Self {
            db: Mutex::new(db),
            data: data.to_owned(),
            shapes: RwLock::new(HashMap::new()),
            versions: Mutex::new(versions),
            states: Mutex::new(HashMap::new()),
            running: Mutex::new(HashMap::new()),
            read_last: Mutex::new(None),
            placed: RwLock::new(placed),
            placing: Mutex::new(()),
            setups: RwLock::new(HashMap::new()),
            homes: RwLock::new(HashMap::new()),
            paths: crate::harness_tools::Paths::new(data),
            changed: tokio::sync::Notify::new(),
            sent_whole: Mutex::new(HashMap::new()),
            retry: Mutex::new(HashMap::new()),
            usage_progress: crate::usage::Progress::default(),
            usage_sender: crate::usage::Sender::new(usage_epoch),
            unreadable: Mutex::new(HashMap::new()),
        })
    }

    /// Every place a copy of a past session is put for a thread to go on
    /// from: never taken by the retention sweep.
    pub(crate) fn placed(&self) -> HashSet<PathBuf> {
        self.placed.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    /// The index's file, for the usage importer beside it.
    pub(crate) fn db_mutex(&self) -> &Mutex<Connection> {
        &self.db
    }

    pub(crate) fn db(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.db.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Held from before the line is put in for a copy of the open format until
    /// the copy is there and remembered, and while one is taken away and its
    /// line with it. Else another thread's copy, taken away between the two,
    /// would find none left in that repository and take the line out. It is not
    /// the database's lock, which is not held while the disk is looked at: this
    /// one is taken first, never with that one held.
    fn placing(&self) -> std::sync::MutexGuard<'_, ()> {
        self.placing.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The harnesses' shapes of sessions, from their settings. Whether any
    /// changed: then sources of those harnesses are read again.
    pub fn set_shapes(&self, harnesses: &[pill_proto::wire::HarnessSettings]) -> Vec<String> {
        let fresh: HashMap<String, SessionShape> = harnesses.iter().filter_map(|table| Some((table.harness.clone(), table.sessions.clone()?))).collect();
        *self.setups.write().unwrap_or_else(std::sync::PoisonError::into_inner) =
            harnesses.iter().filter_map(|table| Some((table.harness.clone(), table.setup.clone()?))).collect();
        *self.homes.write().unwrap_or_else(std::sync::PoisonError::into_inner) =
            harnesses.iter().map(|table| (table.harness.clone(), home_row(table))).collect();
        let mut shapes = self.shapes.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut changed: Vec<String> = fresh.iter().filter(|(name, shape)| shapes.get(*name) != Some(shape)).map(|(name, _)| name.clone()).collect();
        changed.extend(shapes.keys().filter(|name| !fresh.contains_key(*name)).cloned());
        *shapes = fresh;
        changed
    }

    pub fn shape(&self, harness: &str) -> Option<SessionShape> {
        self.shapes.read().unwrap_or_else(std::sync::PoisonError::into_inner).get(harness).cloned()
    }

    /// The sources the node reads, with their formats.
    pub fn sources(&self) -> anyhow::Result<Vec<(String, SourceFormat)>> {
        let db = self.db();
        let mut statement = db.prepare("SELECT source, format FROM sources ORDER BY source")?;
        let rows = statement.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?;
        let mut sources = Vec::new();
        for row in rows {
            let (source, format) = row?;
            sources.push((source, serde_json::from_str(&format)?));
        }
        Ok(sources)
    }

    fn format_of(&self, source: &str) -> anyhow::Result<Option<SourceFormat>> {
        let format: Option<String> = self.db().query_row("SELECT format FROM sources WHERE source = ?1", [source], |row| row.get(0)).optional()?;
        Ok(format.map(|text| serde_json::from_str(&text)).transpose()?)
    }

    /// Each source's last version.
    pub fn versions(&self) -> Vec<(String, u64)> {
        self.versions.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter().map(|(source, version)| (source.clone(), *version)).collect()
    }

    /// How a source stands now, said to the hub when it changed. Each word
    /// of a source is later than the one before it, by the clock or by a
    /// millisecond, so the hub never takes two for one. Handed to the link
    /// under the lock, so the last one said is the one the link keeps.
    fn say(&self, link: &crate::link::Link, mut frame: SourceStateFrame) {
        let mut states = self.states.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(before) = states.get(&frame.source) {
            if (SourceStateFrame { at: frame.at, ..before.clone() }) == frame {
                return;
            }
            frame.at = frame.at.max(before.at.saturating_add(1));
        }
        states.insert(frame.source.clone(), frame.clone());
        link.source_state(frame);
    }

    fn counts(&self, source: &str) -> anyhow::Result<(u64, u64, u64, Option<String>, u64)> {
        let db = self.db();
        let found: i64 = db.query_row("SELECT COUNT(*) FROM files WHERE source = ?1", [source], |row| row.get(0))?;
        let sessions: i64 = db.query_row("SELECT COUNT(*) FROM rows WHERE source = ?1 AND path IS NOT NULL", [source], |row| row.get(0))?;
        // A file that holds only usage is no session, and not one skipped.
        let skipped: i64 =
            db.query_row("SELECT COUNT(*) FROM files WHERE source = ?1 AND skipped IS NOT NULL AND skipped != ?2", params![source, past::NOTHING_SAID], |row| row.get(0))?;
        let why: Option<String> = db
            .query_row(
                "SELECT path || ': ' || skipped FROM files WHERE source = ?1 AND skipped IS NOT NULL AND skipped != ?2 ORDER BY path LIMIT 1",
                params![source, past::NOTHING_SAID],
                |row| row.get(0),
            )
            .optional()?;
        let version: i64 = db.query_row("SELECT COALESCE((SELECT version FROM sources WHERE source = ?1), 0)", [source], |row| row.get(0))?;
        Ok((found as u64, sessions as u64, skipped as u64, why, version as u64))
    }

    fn state_now(&self, node: &Node, source: &str, state: SourceState, reason: Option<String>) {
        self.state_on(&node.link, source, state, reason);
    }

    fn state_on(&self, link: &crate::link::Link, source: &str, state: SourceState, reason: Option<String>) {
        let (found, sessions, skipped, skipped_why, version) = self.counts(source).unwrap_or_default();
        let (unreadable, unreadable_why) = self.unreadable.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(source).cloned().unwrap_or_default();
        self.say(link, SourceStateFrame { source: source.to_owned(), state, reason, found, sessions, skipped, skipped_why, unreadable, unreadable_why, version, at: now_ms() });
    }

    /// Says how a source stands once a batch of its changes is read
    /// ([`read_batch`]). A look at the whole folder says it with no row
    /// changed too: what could not be read in it may be more or less than
    /// before, and [`Sessions::say`] sends nothing when it is not.
    fn batch_done(&self, link: &crate::link::Link, source: &str, changed: usize, everything: bool) {
        if changed == 0 && !everything {
            return;
        }
        self.state_on(link, source, SourceState::Ready, None);
        if changed > 0 {
            link.wake();
        }
    }

    /// The folders of a source that could not be opened when it was walked.
    fn set_unreadable(&self, source: &str, folders: &[(String, String)]) {
        let mut all = self.unreadable.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if folders.is_empty() {
            all.remove(source);
            return;
        }
        let first = folders.first().map(|(path, why)| format!("{path}: {why}"));
        all.insert(source.to_owned(), (folders.len() as u64, first));
    }

    // --- the index -----------------------------------------------------------

    /// Every file of a source as the index has it.
    fn known(&self, source: &str) -> anyhow::Result<HashMap<String, Known>> {
        let db = self.db();
        let mut statement = db.prepare(&format!("{KNOWN} WHERE source = ?1"))?;
        let rows = statement.query_map([source], known_row)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// The files of a source named, as the index has them: what a change
    /// costs does not grow with the folder.
    fn known_of(&self, source: &str, paths: &[String]) -> anyhow::Result<HashMap<String, Known>> {
        let db = self.db();
        let mut statement = db.prepare_cached(&format!("{KNOWN} WHERE source = ?1 AND path = ?2"))?;
        let mut known = HashMap::new();
        for path in paths {
            if let Some((path, file)) = statement.query_row(params![source, path], known_row).optional()? {
                known.insert(path, file);
            }
        }
        Ok(known)
    }

    /// The files of a source the index has under a folder (`folder/...`, at
    /// any depth), by their path: a folder renamed or moved away is named
    /// alone, not its files.
    fn known_under(&self, source: &str, folder: &str) -> anyhow::Result<Vec<String>> {
        // `folder/` up to `folder0`: '0' follows '/', so the range is the
        // paths under it alone, read off the index on (source, path).
        let (from, until) = (format!("{folder}/"), format!("{folder}0"));
        let db = self.db();
        let mut statement = db.prepare_cached("SELECT path FROM files WHERE source = ?1 AND path >= ?2 AND path < ?3")?;
        let rows = statement.query_map(params![source, from, until], |row| row.get::<_, String>(0))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Read the files that changed and put what was read in the index, in one
    /// step. `gone` are files that are no longer there.
    fn apply(&self, source: &str, read: Vec<(Found, Result<Head, String>)>, gone: Vec<String>) -> anyhow::Result<usize> {
        if read.is_empty() && gone.is_empty() {
            return Ok(0);
        }
        let mut db = self.db();
        let step = db.transaction()?;
        let mut touched: HashSet<String> = HashSet::new();
        for path in &gone {
            if let Some(id) = step.query_row("SELECT id FROM files WHERE source = ?1 AND path = ?2", params![source, path], |row| row.get::<_, Option<String>>(0)).optional()?.flatten() {
                touched.insert(id);
            }
            step.execute("DELETE FROM files WHERE source = ?1 AND path = ?2", params![source, path])?;
        }
        for (found, head) in &read {
            if let Some(id) = step.query_row("SELECT id FROM files WHERE source = ?1 AND path = ?2", params![source, found.path], |row| row.get::<_, Option<String>>(0)).optional()?.flatten() {
                touched.insert(id);
            }
            let (id, skipped, head) = match head {
                Ok(head) => (Some(head.id.clone()), None, head.clone()),
                Err(why) => (None, Some(why.clone()), Head::default()),
            };
            if let Some(id) = &id {
                touched.insert(id.clone());
            }
            step.execute(
                "INSERT INTO files (source, path, size, mtime, born, id, skipped, title, first, began, ended, folder, parent, grp, tool, model, stamp)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)
                 ON CONFLICT (source, path) DO UPDATE SET size = ?3, mtime = ?4, born = ?5, id = ?6, skipped = ?7, title = ?8, first = ?9,
                    began = ?10, ended = ?11, folder = ?12, parent = ?13, grp = ?14, tool = ?15, model = ?16, stamp = ?17",
                params![
                    source,
                    found.path,
                    found.size as i64,
                    found.mtime,
                    found.born,
                    id,
                    skipped,
                    head.title,
                    head.first,
                    head.began,
                    head.ended,
                    head.folder,
                    head.parent,
                    head.group,
                    head.tool,
                    head.model,
                    found.stamp
                ],
            )?;
        }
        let mut version: i64 = step.query_row("SELECT COALESCE((SELECT version FROM sources WHERE source = ?1), 0)", [source], |row| row.get(0))?;
        let mut ids: Vec<&String> = touched.iter().collect();
        ids.sort();
        for id in ids {
            // Of two files with one id, the one changed last counts.
            let winner: Option<String> = step
                .query_row(
                    "SELECT path FROM files WHERE source = ?1 AND id = ?2 AND skipped IS NULL ORDER BY mtime DESC, path DESC LIMIT 1",
                    params![source, id],
                    |row| row.get(0),
                )
                .optional()?;
            let had = step.query_row("SELECT 1 FROM rows WHERE source = ?1 AND id = ?2", params![source, id], |_| Ok(())).optional()?.is_some();
            if winner.is_none() && !had {
                continue;
            }
            version += 1;
            step.execute(
                "INSERT INTO rows (source, id, version, path) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (source, id) DO UPDATE SET version = ?3, path = ?4",
                params![source, id, version, winner],
            )?;
        }
        step.execute("UPDATE sources SET version = ?2 WHERE source = ?1", params![source, version])?;
        step.commit()?;
        drop(db);
        self.versions.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(source.to_owned(), version as u64);
        self.changed.notify_one();
        Ok(read.len() + gone.len())
    }

    /// Rows of a source newer than `after`, in the order of their versions.
    pub fn rows_after(&self, source: &str, after: u64, limit: usize) -> anyhow::Result<Vec<SessionRow>> {
        let db = self.db();
        let mut statement = db.prepare(
            "SELECT r.id, r.version, r.path, f.title, f.first, f.began, f.ended, f.mtime, f.born, f.folder, f.size, f.parent, f.grp, f.tool, f.model
             FROM rows r LEFT JOIN files f ON f.source = r.source AND f.path = r.path
             WHERE r.source = ?1 AND r.version > ?2 ORDER BY r.version LIMIT ?3",
        )?;
        let rows = statement.query_map(params![source, after as i64, limit as i64], |row| {
            let path: Option<String> = row.get(2)?;
            let id: String = row.get(0)?;
            let version = row.get::<_, i64>(1)? as u64;
            let Some(path) = path else {
                return Ok(SessionRow { id, version, removed: true, ..SessionRow::default() });
            };
            let mtime: Option<i64> = row.get(7)?;
            let ended: Option<i64> = row.get(6)?;
            let born: Option<i64> = row.get(8)?;
            let began: Option<i64> = row.get(5)?;
            Ok(SessionRow {
                id,
                version,
                removed: false,
                path,
                title: row.get::<_, Option<String>>(3)?.unwrap_or_default(),
                first: row.get::<_, Option<String>>(4)?.unwrap_or_default(),
                began: began.or(born),
                changed: ended.or(mtime.map(|ns| ns / 1_000_000)).unwrap_or(0),
                folder: row.get(9)?,
                size: row.get::<_, Option<i64>>(10)?.unwrap_or(0).max(0) as u64,
                parent: row.get(11)?,
                group: row.get(12)?,
                tool: row.get(13)?,
                model: row.get(14)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// The file that counts for a session, and the kind it is read as.
    fn session_file(&self, source: &str, session: &str) -> anyhow::Result<(PathBuf, String, SourceFormat)> {
        let format = self.format_of(source)?.ok_or_else(|| anyhow::anyhow!("this node reads no source {source}"))?;
        let path: Option<String> = self
            .db()
            .query_row("SELECT path FROM rows WHERE source = ?1 AND id = ?2", params![source, session], |row| row.get(0))
            .optional()?
            .flatten();
        let path = path.ok_or_else(|| anyhow::anyhow!("the source {source} has no session {session}"))?;
        Ok((expand(source).join(&path), path, format))
    }

    /// How the sessions of `source` are read: by its format, and for a
    /// harness's archive by where it is ([`shape_in`]).
    fn kind_for(&self, source: &str, format: &SourceFormat) -> Result<KindOwned, String> {
        match format {
            SourceFormat::Open => Ok(KindOwned::Open),
            SourceFormat::Harness { harness } => self
                .shape(harness)
                .map(|shape| KindOwned::Shape(shape_in(harness, shape, &expand(source))))
                .ok_or_else(|| format!("the settings of {harness} say nothing of where its sessions are or how to read them")),
        }
    }

    // --- reading a session ---------------------------------------------------

    /// One page of a session.
    pub fn read(&self, source: &str, session: &str, from: u64, limit: Option<u32>) -> Result<(Vec<PastEntry>, Option<u64>), String> {
        let entries = self.entries_of(source, session)?;
        let limit = limit.unwrap_or(PAGE).clamp(1, PAGE_MOST) as usize;
        let from = (from as usize).min(entries.len());
        let to = (from + limit).min(entries.len());
        let page = entries[from..to].to_vec();
        Ok((page, (to < entries.len()).then_some(to as u64)))
    }

    /// Every entry of a session, read once for the pages that follow.
    fn entries_of(&self, source: &str, session: &str) -> Result<Arc<Vec<PastEntry>>, String> {
        let (path, relative, format) = self.session_file(source, session).map_err(|err| format!("{err:#}"))?;
        let kind = self.kind_for(source, &format)?;
        // A session read through its harness's command: as the index last saw it.
        let listed = match (&kind, &format) {
            (KindOwned::Shape(shape), SourceFormat::Harness { harness }) => shape.commands.clone().map(|commands| (harness.clone(), shape.clone(), commands)),
            _ => None,
        };
        let (size, mtime) = match &listed {
            Some(_) => (0, self.changed_of(source, &relative)),
            None => {
                let meta = std::fs::metadata(&path).map_err(|err| format!("{}: {err}", path.display()))?;
                size_and_time(kind.kind(), &path, &meta)
            }
        };
        // Taken before its entries are read, so a commit after it is seen
        // next time; as in the index ([`unchanged`]), a session kept as a
        // SQLite file is the one read last only with a stamp, and the same.
        let stamp = if listed.is_some() { None } else { stamp_of(kind.kind(), &path) };
        let rows = listed.is_none() && sqlite_rows(kind.kind());
        let cached = self
            .read_last
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            .filter(|(at, s, m, st, _)| *at == path && *s == size && *m == mtime && (!rows || (stamp.is_some() && *st == stamp)))
            .map(|(_, _, _, _, entries)| entries.clone());
        let entries = match cached {
            Some(entries) => entries,
            None => {
                let entries = Arc::new(match &listed {
                    Some((harness, shape, commands)) => self.listed_entries(harness, shape, commands, &relative)?,
                    None => past::entries(kind.kind(), &path)?,
                });
                *self.read_last.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some((path, size, mtime, stamp, entries.clone()));
                entries
            }
        };
        Ok(entries)
    }

    // --- continuing a session -----------------------------------------------

    pub fn continued(&self, thread: &str) -> anyhow::Result<Option<Continued>> {
        Ok(self
            .db()
            .query_row("SELECT harness, resume, folder, copy, placed FROM continued WHERE thread = ?1", [thread], |row| {
                Ok(Continued {
                    harness: row.get(0)?,
                    resume: row.get(1)?,
                    folder: row.get(2)?,
                    copy: PathBuf::from(row.get::<_, String>(3)?),
                    placed: PathBuf::from(row.get::<_, String>(4)?),
                })
            })
            .optional()?)
    }

    /// Copy a session into the node's folder and place the copy where the
    /// thread finds it. A harness's own session is copied under a new id and
    /// placed in the harness's folder of sessions, for the harness to resume.
    /// A session of the open format is copied as written and placed in the
    /// thread's folder as `.pill/<file name>`, for the agent to read. The
    /// session's own file is only read.
    pub fn copy_for(&self, thread: &str, source: &str, session: &str, harness: Option<&str>, folder: Option<&str>) -> anyhow::Result<Continued> {
        if let Some(done) = self.continued(thread)? {
            return Ok(done);
        }
        let (path, relative, format) = self.session_file(source, session)?;
        // A session kept as a SQLite file is not copied as bytes: its
        // commits may sit in its log, and opening and closing it raw here
        // would let go of the locks of any connection this node holds on it
        // (`past::with_unopened_rows_db`). Refused before anything else is
        // looked up, the folder it is to work in included: that is the
        // reason, whatever else is missing.
        if let SourceFormat::Harness { harness: own } = &format
            && let Some(shape) = self.shape(own)
        {
            anyhow::ensure!(
                shape.commands.is_some() || shape.rows.is_none(),
                "a session of {own} is kept in a SQLite file, which is not copied to go on from: its settings name no commands to take a copy in (sessions.commands)"
            );
        }
        let worked_in: Option<String> = self
            .db()
            .query_row("SELECT folder FROM files WHERE source = ?1 AND path = ?2", params![source, relative], |row| row.get(0))
            .optional()?
            .flatten();
        let folder = match folder.map(str::trim).filter(|folder| !folder.is_empty()) {
            Some(folder) => expand(folder).to_string_lossy().into_owned(),
            None => worked_in.ok_or_else(|| anyhow::anyhow!("the session does not say what folder it worked in, and none was named"))?,
        };
        anyhow::ensure!(Path::new(&folder).is_dir(), "the folder the thread is to work in, {folder}, is not on this machine");
        let name = |relative: &str| Path::new(relative).file_name().unwrap_or_default().to_owned();
        let body = || std::fs::read(&path).map_err(|err| anyhow::anyhow!("{}: {err}", path.display()));
        let done = match format {
            SourceFormat::Harness { harness: own } => {
                if let Some(asked) = harness.filter(|asked| *asked != own) {
                    anyhow::bail!("a session of {own} goes on in {own}, not in {asked}");
                }
                let shape = self.shape(&own).ok_or_else(|| anyhow::anyhow!("the settings of {own} say nothing of where its sessions are"))?;
                if let Some(commands) = &shape.commands {
                    let done = self.copy_listed(thread, &own, commands, &relative, folder)?;
                    self.remember(thread, source, session, &done)?;
                    return Ok(done);
                }
                // Refused above, before the folder; checked again on the
                // shape read here, in case the settings changed since.
                anyhow::ensure!(
                    shape.rows.is_none(),
                    "a session of {own} is kept in a SQLite file, which is not copied to go on from: its settings name no commands to take a copy in (sessions.commands)"
                );
                let body = body()?;
                anyhow::ensure!(relative.contains(session), "the session's id is not in its file's name");
                // A new id of the same kind as the old: a harness may check it.
                let fresh = new_id_like(session);
                let renamed = relative.replace(session, &fresh);
                let copy = self.data.join("sessions").join(thread).join(name(&renamed));
                std::fs::create_dir_all(copy.parent().unwrap_or(&self.data))?;
                std::fs::write(&copy, replace_all(&body, session.as_bytes(), fresh.as_bytes()))?;
                // An archive holds its files side by side; the harness looks
                // for one to resume under its day.
                let under = if is_archive(&own, &expand(source)) { by_day(&renamed)? } else { renamed };
                let placed = self.placed_at(&own, &shape, &under)?;
                Continued { harness: own, resume: fresh, folder, copy, placed }
            }
            SourceFormat::Open => {
                let harness = harness
                    .map(str::trim)
                    .filter(|harness| !harness.is_empty())
                    .ok_or_else(|| anyhow::anyhow!("a session of the open format goes on in a harness the order names"))?;
                let copy = self.data.join("sessions").join(thread).join(name(&relative));
                std::fs::create_dir_all(copy.parent().unwrap_or(&self.data))?;
                std::fs::write(&copy, body()?)?;
                let placed = Path::new(&folder).join(PILL_FOLDER).join(name(&relative));
                anyhow::ensure!(!placed.exists(), "{} is there already", placed.display());
                Continued { harness: harness.to_owned(), resume: String::new(), folder, copy, placed }
            }
        };
        // (Until it is remembered, below.)
        let _placing = done.open_format().then(|| self.placing());
        if done.open_format() {
            // Kept out of the repository the folder is in, before it is there.
            exclude(|| self.db(), Path::new(&done.folder), &done.placed)?;
            place_in_folder(&done.copy, &done.placed)?;
        } else {
            place(&done.copy, &done.placed)?;
        }
        self.placed.write().unwrap_or_else(std::sync::PoisonError::into_inner).insert(done.placed.clone());
        self.remember(thread, source, session, &done)?;
        Ok(done)
    }

    /// Where a copy of a harness's session is placed for the harness to
    /// resume: in its own folder inside the node's (`place_in`). A shape
    /// that names none places it beside the session, and only where that is
    /// inside the node's folder too: the node writes nowhere else.
    fn placed_at(&self, harness: &str, shape: &SessionShape, relative: &str) -> anyhow::Result<PathBuf> {
        let plain = Path::new(relative).components().all(|part| matches!(part, std::path::Component::Normal(_)));
        anyhow::ensure!(plain && !relative.is_empty(), "the session's file {relative} is not a plain path in its folder");
        let placed = match &shape.place_in {
            Some(place_in) => self.paths.write_target(harness, place_in).map_err(|why| anyhow::anyhow!(why))?.join(relative),
            None => expand(&folder_here(shape)).join(relative),
        };
        self.paths.inside(&placed).map_err(|why| {
            match &shape.place_in {
                Some(_) => anyhow::anyhow!(why),
                None => anyhow::anyhow!(
                    "the settings of {harness} name no place in its own folder for a copy (sessions.place_in), and the node writes nothing outside its own folder: {why}"
                ),
            }
        })?;
        Ok(placed)
    }

    /// The variables a harness's own command runs with, on top of the
    /// node's own (which are the person's: the node never changes its own).
    /// The person's own store is read as theirs: their variables as they set
    /// them (an `XDG_DATA_HOME` of their own, say), and their own home. A
    /// copy is taken in, and taken out, in the harness's own folder inside
    /// the node's: its home's variables.
    pub(crate) fn command_env(&self, harness: &str, at_home: bool) -> anyhow::Result<Vec<(String, Option<String>)>> {
        let mut env: Vec<(String, Option<String>)> = Vec::new();
        if !self.paths.real_home.as_os_str().is_empty() {
            env.push(("HOME".to_owned(), Some(self.paths.real_home.to_string_lossy().into_owned())));
        }
        if at_home {
            let row = self.homes.read().unwrap_or_else(std::sync::PoisonError::into_inner).get(harness).cloned();
            let table = row.unwrap_or_else(|| pill_proto::wire::HarnessSettings { harness: harness.to_owned(), ..Default::default() });
            // A harness whose settings name no home keeps its store where
            // it does by itself (and is warned of when it runs).
            crate::settings::prepare_home(&table, &self.paths).map_err(|why| anyhow::anyhow!(why))?;
            for (variable, value) in crate::settings::home_env(&table, &self.paths).map_err(|why| anyhow::anyhow!(why))? {
                env.push((variable, Some(value)));
            }
        }
        Ok(env)
    }

    /// Index a source now, all of it, as following it does at first: for
    /// tests that drive the node in process.
    #[doc(hidden)]
    pub fn index_now(&self, source: &str, format: &SourceFormat) -> anyhow::Result<usize> {
        self.add_source(source, format)?;
        let kind = self.kind_for(source, format).map_err(|why| anyhow::anyhow!(why))?;
        let root = expand(source);
        if let (KindOwned::Shape(shape), SourceFormat::Harness { harness }) = (&kind, format)
            && let Some(commands) = &shape.commands
        {
            return listed::index_now(self, source, harness, shape, commands, &root);
        }
        index_all(self, source, kind.kind(), &root).map(|indexed| indexed.changed)
    }

    /// That a thread goes on from a copy.
    fn remember(&self, thread: &str, source: &str, session: &str, done: &Continued) -> anyhow::Result<()> {
        self.db().execute(
            "INSERT OR IGNORE INTO continued (thread, source, session, harness, resume, folder, copy, placed) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                thread,
                source,
                session,
                done.harness,
                done.resume,
                done.folder,
                done.copy.to_string_lossy(),
                done.placed.to_string_lossy()
            ],
        )?;
        Ok(())
    }

    /// A harness's own folder of sessions, counted by file names and not
    /// read: what setup offers. The copies the node placed are left out.
    pub fn count(&self, harness: &str, shape: &SessionShape) -> pill_proto::wire::FolderFound {
        if let Some(commands) = &shape.commands {
            return self.count_listed(harness, shape, commands);
        }
        let folder = folder_here(shape);
        let root = expand(&folder);
        let mut found = pill_proto::wire::FolderFound { folder, exists: root.is_dir(), ..Default::default() };
        if !found.exists {
            return found;
        }
        if let Err(why) = opens_within(&root, OPEN_WAIT) {
            found.unreadable = Some(why);
            return found;
        }
        let walked = match walk(Kind::Shape(shape), &root, &self.placed()) {
            Ok(walked) => walked,
            Err(why) => {
                found.unreadable = Some(format!("{why:#}"));
                return found;
            }
        };
        for file in walked.found {
            found.count += 1;
            found.bytes += file.size;
            let at = file.mtime / 1_000_000;
            found.newest = Some(found.newest.map_or(at, |newest| newest.max(at)));
        }
        found
    }

    /// The rules a source is read by when a look offered its folder besides
    /// the harness's own; none for any other source, which is read as it
    /// always was.
    fn extra_of(&self, source: &str) -> anyhow::Result<Option<Extra>> {
        let Some(SourceFormat::Harness { harness }) = self.format_of(source)? else { return Ok(None) };
        let root = expand(source);
        if !self.is_offered(&root)? {
            return Ok(None);
        }
        let Some(shape) = self.shape(&harness) else { return Ok(None) };
        Ok(Some(Extra::new(&harness, &own_folders(&shape), &root, is_archive(&harness, &root), crate::session_roots::Guard::here())))
    }

    /// Whether a look offered this folder before ([`Sessions::offered`]).
    fn is_offered(&self, root: &Path) -> rusqlite::Result<bool> {
        Ok(self.db().query_row("SELECT 1 FROM extra_folders WHERE folder = ?1", [root.to_string_lossy()], |_| Ok(())).optional()?.is_some())
    }

    /// Whether a folder a look finds besides a harness's own is counted by
    /// [`Extra`]'s rules. Not one that was a source already when it was first
    /// found: that is read as it always was, so nothing the person has in
    /// Memory leaves it, and it is counted as it is read.
    pub(crate) fn takes_extra_rules(&self, root: &Path) -> anyhow::Result<bool> {
        Ok(self.is_offered(root)? || !self.sources()?.iter().any(|(source, _)| expand(source) == root))
    }

    /// A look offers this folder, counted by [`Extra`]'s rules: as a source it
    /// is read by them too.
    pub(crate) fn offered(&self, root: &Path) -> rusqlite::Result<()> {
        self.db().execute("INSERT OR IGNORE INTO extra_folders (folder) VALUES (?1)", [root.to_string_lossy()]).map(drop)
    }

    /// Put a continued thread's copy back where it was placed, if it was taken
    /// away (the thread was archived and is given a turn again).
    ///
    /// A harness's copy is placed only inside the node's folder: a row that
    /// names a place anywhere else is refused, and nothing is written.
    ///
    /// One of the open format is placed, and its repository noted, only where
    /// it is surely gone. One that may not be looked at (its worktree is shut)
    /// may be there still, and its folder would be taken for a part of the
    /// repository around it: what was noted stays.
    pub fn place_again(&self, thread: &str) -> anyhow::Result<()> {
        let Some(continued) = self.continued(thread)?.filter(|continued| !continued.by_command()) else {
            return Ok(());
        };
        if !continued.open_format() {
            self.paths.inside(&continued.placed).map_err(|why| anyhow::anyhow!(why))?;
            if continued.placed.symlink_metadata().is_err() && continued.copy.is_file() {
                place(&continued.copy, &continued.placed)?;
            }
            return Ok(());
        }
        if may_be_at(&continued.placed) {
            return self.note_where_placed(&continued);
        }
        if continued.copy.is_file() {
            let _placing = self.placing();
            exclude(|| self.db(), Path::new(&continued.folder), &continued.placed)?;
            // Where it cannot be (a `.pill` that is a link, say), the thread
            // goes on without it: its first message held the session's end.
            if let Err(err) = place_in_folder(&continued.copy, &continued.placed) {
                tracing::warn!(thread, error = %err, "the copy of the session a thread goes on from was not placed again");
            }
        }
        Ok(())
    }

    /// Note which repository a copy of the open format that is there is in,
    /// where none was noted: an older node placed it. Nothing is noted of one
    /// that cannot be seen, or that is not the node's.
    fn note_where_placed(&self, continued: &Continued) -> anyhow::Result<()> {
        let placed = continued.placed.to_string_lossy();
        if self.db().prepare("SELECT 1 FROM placed_in WHERE placed = ?1")?.exists([&*placed])? {
            return Ok(());
        }
        if !continued.placed.symlink_metadata().is_ok_and(|meta| is_copy(&continued.copy, &continued.placed, &meta)) {
            return Ok(());
        }
        // (Looked for with the database let go, as in [`exclude`].)
        if let Ok(Some(git)) = exclude_git(Path::new(&continued.folder)) {
            self.db().execute("INSERT OR IGNORE INTO placed_in (placed, git) VALUES (?1, ?2)", [&*placed, &*git.to_string_lossy()])?;
        }
        Ok(())
    }

    /// Take away what was placed for a thread outside the node's folder. With
    /// `forget`, the copy in the node's folder goes too, and the thread is no
    /// longer one that was continued.
    pub fn unplace(&self, thread: &str, forget: bool) -> anyhow::Result<bool> {
        let Some(continued) = self.continued(thread)? else {
            return Ok(false);
        };
        let _placing = continued.open_format().then(|| self.placing());
        let taken = if continued.by_command() {
            // In the harness's own store: taken out by the harness, and
            // only when the thread is removed.
            forget && self.remove_listed(&continued)?
        } else {
            unplace(&continued.copy, &continued.placed)?
        };
        let placed = continued.placed.to_string_lossy();
        // (Read before it is let go: where the folder is gone, it alone says.)
        let noted = if continued.open_format() { placed_in(&self.db())?.remove(&*placed).map(PathBuf::from) } else { None };
        if taken && continued.open_format() {
            self.db().execute("DELETE FROM placed_in WHERE placed = ?1", [&*placed])?;
        }
        if forget {
            if let Some(dir) = continued.copy.parent().filter(|dir| dir.starts_with(self.data.join("sessions"))) {
                let _ = std::fs::remove_dir_all(dir);
            }
            if continued.open_format() && !taken {
                // One not found may be on a disk that is not there now: it
                // was never taken away, or its folder is not there either.
                // (Looked at before the database is held: a disk may be slow.)
                let may_be = may_be_at(&continued.placed) || !Path::new(&continued.folder).is_dir();
                if may_be || noted.is_some() {
                    self.db().execute("INSERT OR REPLACE INTO left_behind (placed, folder) VALUES (?1, ?2)", [&*placed, &*continued.folder])?;
                }
            }
            self.db().execute("DELETE FROM continued WHERE thread = ?1", [thread])?;
            self.placed.write().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&continued.placed);
        }
        if continued.open_format() {
            let folder = Path::new(&continued.folder);
            match noted.filter(|git| nearest(folder) != Some(folder) && git.is_dir()) {
                Some(git) => release_exclude_of(&self.data, || self.db(), &git)?,
                None => release_exclude(&self.data, || self.db(), folder)?,
            }
        }
        Ok(taken)
    }

    /// For a thread that goes on from a session of the open format, what its
    /// first turn's message opens with: where the session's file is, and the
    /// end of the session as entries. Given once, to the first message the
    /// thread is sent, and again only to that message.
    pub fn opening(&self, thread: &str, message: &str) -> anyhow::Result<Option<String>> {
        let Some(continued) = self.continued(thread)?.filter(Continued::open_format) else {
            return Ok(None);
        };
        let opened_by: Option<String> =
            self.db().query_row("SELECT opened_by FROM continued WHERE thread = ?1", [thread], |row| row.get(0))?;
        match opened_by {
            Some(by) if by != message => return Ok(None),
            Some(_) => {}
            None => {
                self.db().execute("UPDATE continued SET opened_by = ?2 WHERE thread = ?1", params![thread, message])?;
            }
        }
        let entries = past::entries(Kind::Open, &continued.copy).map_err(|err| anyhow::anyhow!(err))?;
        let shown = screenful(&entries);
        let file = continued.placed.strip_prefix(&continued.folder).unwrap_or(&continued.placed).to_string_lossy().into_owned();
        let mut text = format!(
            "This thread goes on from an earlier session. The whole session, as it was written, is in the file {file} in this folder: \
             one JSON object per line, the first line says what the session is, each line after it is one entry. \
             Read it for anything you need from before.\n\n"
        );
        if shown.skipped > 0 {
            text.push_str(&format!("The session's last {} of {} entries:\n\n", shown.lines.len(), entries.len()));
        } else {
            text.push_str("The session's entries:\n\n");
        }
        for line in &shown.lines {
            text.push_str(line);
            text.push('\n');
        }
        text.push_str("\n---\n\n");
        Ok(Some(text))
    }

    fn add_source(&self, source: &str, format: &SourceFormat) -> anyhow::Result<bool> {
        let text = serde_json::to_string(format)?;
        let before = self.format_of(source)?;
        if before.as_ref() == Some(format) {
            return Ok(false);
        }
        let db = self.db();
        db.execute(
            "INSERT INTO sources (source, format) VALUES (?1, ?2) ON CONFLICT (source) DO UPDATE SET format = ?2",
            params![source, text],
        )?;
        if before.is_some() {
            // Read as another kind now: every file is read again.
            db.execute("DELETE FROM files WHERE source = ?1", [source])?;
        }
        Ok(true)
    }

    fn remove_source(&self, link: &crate::link::Link, source: &str) -> anyhow::Result<()> {
        let mut db = self.db();
        let step = db.transaction()?;
        for table in ["files", "rows", "sources"] {
            step.execute(&format!("DELETE FROM {table} WHERE source = ?1"), [source])?;
        }
        step.commit()?;
        drop(db);
        self.versions.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(source);
        let mut states = self.states.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        states.remove(source);
        link.forget_source_state(source);
        Ok(())
    }
}

/// What the index's files table holds of one file.
const KNOWN: &str = "SELECT path, size, mtime, id, title, first, began, ended, folder, parent, grp, tool, model, stamp FROM files";

fn known_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<(String, Known)> {
    Ok((
        row.get::<_, String>(0)?,
        Known {
            size: row.get::<_, i64>(1)? as u64,
            mtime: row.get(2)?,
            stamp: row.get(13)?,
            head: Head {
                id: row.get::<_, Option<String>>(3)?.unwrap_or_default(),
                title: row.get(4)?,
                first: row.get(5)?,
                began: row.get(6)?,
                ended: row.get(7)?,
                folder: row.get(8)?,
                parent: row.get(9)?,
                group: row.get(10)?,
                tool: row.get(11)?,
                model: row.get(12)?,
            },
        },
    ))
}

/// A session read whole: its file, size and time when read, its stamp (a
/// session kept as a SQLite file, [`stamp_of`]), and its entries.
type ReadLast = (PathBuf, u64, i64, Option<i64>, Arc<Vec<PastEntry>>);

/// A harness's shape, owned, so a read does not hold the settings.
#[allow(clippy::large_enum_variant)] // One short-lived value per read, never kept in bulk: boxing buys nothing.
enum KindOwned {
    Open,
    Shape(SessionShape),
}

impl KindOwned {
    fn kind(&self) -> Kind<'_> {
        match self {
            KindOwned::Open => Kind::Open,
            KindOwned::Shape(shape) => Kind::Shape(shape),
        }
    }
}

/// The copy under a second name where it is placed: the same file, so what
/// a harness adds is in the node's copy. Across two disks that cannot be:
/// then a link to it.
fn place(copy: &Path, placed: &Path) -> anyhow::Result<()> {
    if let Some(dir) = placed.parent() {
        std::fs::create_dir_all(dir)?;
    }
    if std::fs::hard_link(copy, placed).is_err() {
        #[cfg(unix)]
        std::os::unix::fs::symlink(copy, placed).map_err(|err| anyhow::anyhow!("{}: {err}", placed.display()))?;
        #[cfg(not(unix))]
        std::fs::copy(copy, placed).map_err(|err| anyhow::anyhow!("{}: {err}", placed.display()))?;
    }
    Ok(())
}

/// The `.pill` a copy of a session of the open format is placed in, its
/// name there, and the thread's folder it is in, both held open. What runs in
/// the folder may write it (an Isolated VM shares it) and make `.pill` a link
/// to anywhere on the machine: it is never opened through one. Made with
/// `make` when it is not there.
fn pill_folder(placed: &Path, make: bool) -> std::io::Result<(Dir, Dir, &OsStr)> {
    let (Some(folder), Some(name)) = (placed.parent().and_then(Path::parent), placed.file_name()) else {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "not a place in a folder's `.pill`"));
    };
    let folder = at::open_root(&folder.canonicalize()?)?;
    let pill = at::open_under(&folder, Path::new(PILL_FOLDER), make)?;
    Ok((folder, pill, name))
}

/// [`place`], for the copy of a session of the open format, in the thread's
/// folder ([`pill_folder`]).
fn place_in_folder(copy: &Path, placed: &Path) -> anyhow::Result<()> {
    let put = || -> std::io::Result<()> {
        let (_, pill, name) = pill_folder(placed, true)?;
        #[cfg(unix)]
        {
            let (Some(dir), Some(from)) = (copy.parent(), copy.file_name()) else {
                return Err(std::io::ErrorKind::InvalidInput.into());
            };
            at::link_between(&at::open_path(dir)?, from, &pill, name).or_else(|_| at::symlink(copy, &pill, name))
        }
        // (No second name is given to a file relative to a folder held open:
        // a copy, as [`same_file`] takes it there.)
        #[cfg(not(unix))]
        write_at(&pill, name, &std::fs::read(copy)?, 0o644)
    };
    put().map_err(|err| anyhow::anyhow!("{}: {err}", placed.display()))
}

/// [`unplace`], for the copy of a session of the open format. A `.pill` that
/// cannot be looked in, or that the copy cannot be taken out of (a link, or
/// what runs in the folder shut it or made it read-only), is left alone: it
/// never keeps the thread from being archived, nor the node from being
/// uninstalled.
fn unplace_in_folder(copy: &Path, placed: &Path) -> anyhow::Result<bool> {
    let looked = pill_folder(placed, false).and_then(|(folder, pill, name)| Ok((at::stat(&pill, name)?, folder, pill, name)));
    let (now, folder, pill, name) = match looked {
        Ok(found) => found,
        Err(err) => {
            if err.kind() != std::io::ErrorKind::NotFound {
                tracing::warn!(placed = %placed.display(), error = %err, "the `.pill` there could not be looked in: left alone");
            }
            return Ok(false);
        }
    };
    let ours = match now.kind {
        at::Kind::Link => at::read_link(&pill, name).is_ok_and(|target| target == copy),
        at::Kind::File if cfg!(unix) => FileIdentity::of_path(copy).is_ok_and(|copy| copy == now.identity),
        at::Kind::File => std::fs::metadata(copy).is_ok_and(|copy| copy.len() == now.len),
        _ => false,
    };
    if !ours {
        tracing::warn!(placed = %placed.display(), "what is there is not the node's copy: left alone");
        return Ok(false);
    }
    if let Err(err) = at::remove_file(&pill, name) {
        tracing::warn!(placed = %placed.display(), error = %err, "the node's copy could not be taken away: left there");
        return Ok(false);
    }
    drop(pill);
    // The `.pill` folder the node made in a thread's folder goes when empty.
    let _ = at::remove_dir(&folder, OsStr::new(PILL_FOLDER));
    Ok(true)
}

/// Take away what [`place`] put, if it is still the node's copy: the same
/// file, or a link to it. Anything else at that name is left alone.
fn unplace(copy: &Path, placed: &Path) -> anyhow::Result<bool> {
    if placed.parent().and_then(Path::file_name) == Some(OsStr::new(PILL_FOLDER)) {
        return unplace_in_folder(copy, placed);
    }
    let Ok(meta) = placed.symlink_metadata() else {
        return Ok(false);
    };
    if !is_copy(copy, placed, &meta) {
        tracing::warn!(placed = %placed.display(), "what is there is not the node's copy: left alone");
        return Ok(false);
    }
    std::fs::remove_file(placed).map_err(|err| anyhow::anyhow!("{}: {err}", placed.display()))?;
    Ok(true)
}

/// Whether what is at `placed` is still what [`place`] put there of `copy`.
fn is_copy(copy: &Path, placed: &Path, meta: &std::fs::Metadata) -> bool {
    if meta.file_type().is_symlink() { std::fs::read_link(placed).is_ok_and(|target| target == copy) } else { same_file(copy, meta) }
}

/// Whether what is at `placed` is the copy of a past session the node at
/// `data` placed there for `thread` to go on from ([`Sessions::copy_for`]),
/// which its next turn places again ([`Sessions::place_again`]) from the one
/// the node keeps: that very file, or a link to it. A file of the same name
/// that is not, is the member's.
pub(crate) fn placed_for(data: &Path, thread: &str, placed: &Path) -> bool {
    let (Some(name), Ok(meta)) = (placed.file_name(), placed.symlink_metadata()) else { return false };
    let copy = data.join("sessions").join(thread).join(name);
    // (Where the system does not say which file one is, by what is in it.)
    copy.is_file() && is_copy(&copy, placed, &meta) && (cfg!(unix) || same_bytes(&copy, placed))
}

/// Whether both files were read, and hold the same: one that cannot be read
/// is never the same as another, nor as one that cannot either.
fn same_bytes(a: &Path, b: &Path) -> bool {
    matches!((std::fs::read(a), std::fs::read(b)), (Ok(a), Ok(b)) if a == b)
}

#[cfg(unix)]
fn same_file(copy: &Path, placed: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(copy).is_ok_and(|meta| meta.dev() == placed.dev() && meta.ino() == placed.ino())
}

#[cfg(not(unix))]
fn same_file(copy: &Path, placed: &std::fs::Metadata) -> bool {
    std::fs::metadata(copy).is_ok_and(|meta| meta.len() == placed.len())
}

/// On a clean uninstall, before the node's folder is removed: take away
/// every copy placed outside it. Says how many were taken away. One that
/// could not be is said, and left with the line that keeps it out of its
/// repository.
pub fn unplace_all(data: &Path) -> anyhow::Result<usize> {
    let path = data.join("sessions.sqlite3");
    if !path.exists() {
        return Ok(0);
    }
    let db = Connection::open(&path)?;
    if !has_table(&db, "continued")? {
        return Ok(0);
    }
    let mut statement = db.prepare("SELECT copy, placed FROM continued")?;
    let rows = statement.query_map([], |row| Ok((PathBuf::from(row.get::<_, String>(0)?), PathBuf::from(row.get::<_, String>(1)?))))?;
    let mut taken = 0;
    for row in rows {
        let (copy, placed) = row?;
        if unplace(&copy, &placed)? {
            taken += 1;
        }
    }
    drop(statement);
    let forgotten = left_behind(&db)?;
    for OpenCopy { placed, .. } in forgotten.iter().filter(|copy| may_be_at(&copy.placed)) {
        tracing::warn!(placed = %placed.display(), "the copy a removed thread went on from could not be taken away with it: left there");
    }
    if has_table(&db, "excluded")? {
        // Each where its thread's folder says it is; then what is left (a
        // folder that is no more) where it was noted, never through a link.
        let folders: Vec<String> = db.prepare("SELECT DISTINCT folder FROM continued WHERE resume = ''")?.query_map([], |row| row.get(0))?.collect::<Result<_, _>>()?;
        for folder in folders {
            release_exclude(data, || &db, Path::new(&folder))?;
        }
        let files: Vec<String> = db.prepare("SELECT file FROM excluded")?.query_map([], |row| row.get(0))?.collect::<Result<_, _>>()?;
        let mut copies = open_copies(&db)?;
        copies.extend(forgotten);
        for file in files {
            let Some(git) = git_noted(&file) else { continue };
            if let Some(OpenCopy { placed, .. }) = copies.iter().find(|copy| may_be_in(data, &git, copy)) {
                tracing::warn!(%file, placed = %placed.display(), "a copy the node placed may still be there: its line stays in the repository's exclude file");
                continue;
            }
            if let Err(why) = take_line_out(&git) {
                tracing::warn!(%why, "the node's line was not taken out of a repository's exclude file");
            }
        }
    }
    Ok(taken)
}

/// Keep `.pill/` out of the repository `folder` is in, in that repository's
/// own exclude file (never a tracked file). A line already there was put
/// there by someone else, and is left to them. Where it cannot be written
/// safely ([`add_line`]) it is left as it is, and said: the thread goes on,
/// and `.pill` shows in `git status`. Which repository it is, is noted for the
/// copy to be placed at `placed`, whoever put the line in; where it cannot be
/// told now, what was noted before stays. `db` is not held while the disk is
/// looked at.
fn exclude<D: Deref<Target = Connection>>(db: impl Fn() -> D, folder: &Path, placed: &Path) -> anyhow::Result<()> {
    let git = exclude_git(folder);
    if let Ok(Some(git)) = &git {
        db().execute("INSERT OR REPLACE INTO placed_in (placed, git) VALUES (?1, ?2)", [placed.to_string_lossy(), git.to_string_lossy()])?;
    }
    match git.and_then(|git| git.map_or(Ok(None), |git| add_line(&git))) {
        Ok(Some(file)) => {
            db().execute("INSERT OR IGNORE INTO excluded (file) VALUES (?1)", [file.to_string_lossy()])?;
        }
        Ok(None) => {}
        Err(why) => tracing::warn!(folder = %folder.display(), %why, "the node's line was not put in the repository's exclude file: `.pill` may show in `git status`"),
    }
    race_point("line in");
    Ok(())
}

/// A point where another thread of the node may act on the same repository. In
/// tests a hook acts there ([`tests::at_race`]); otherwise nothing.
fn race_point(_point: &'static str) {
    #[cfg(test)]
    tests::race(_point);
}

/// The node's line in the exclude file of the git folder `git`, if it is not
/// there: the file it was put in. What runs in a thread's folder may write its
/// `.git` (an Isolated VM shares the folder): `git` is only one that is that
/// folder's ([`exclude_git`]), no link is followed on the way to the file, and
/// one that cannot be read as text is never written over ([`HeldExclude`]).
fn add_line(git: &Path) -> Result<Option<PathBuf>, String> {
    let Some(file) = HeldExclude::open(git, true)? else { return Ok(None) };
    if file.text().lines().any(|line| line.trim() == EXCLUDE_LINE) {
        return Ok(None);
    }
    let mut out = file.text().to_owned();
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(EXCLUDE_LINE);
    out.push('\n');
    file.write(&out)?;
    Ok(Some(git.join("info").join("exclude")))
}

/// Whether the node's database has this table: an older node's may not.
fn has_table(db: &Connection, name: &str) -> rusqlite::Result<bool> {
    db.prepare("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1")?.exists([name])
}

/// A copy placed for a thread that goes on from a session of the open format.
struct OpenCopy {
    /// The thread's folder.
    folder: PathBuf,
    placed: PathBuf,
    /// The git folder of the repository it was placed in, where it was noted
    /// (an older node noted none).
    git: Option<PathBuf>,
}

/// The git folder noted for each placed copy ([`exclude`]), by where the copy is.
fn placed_in(db: &Connection) -> rusqlite::Result<HashMap<String, String>> {
    if !has_table(db, "placed_in")? {
        return Ok(HashMap::new());
    }
    db.prepare("SELECT placed, git FROM placed_in")?.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?.collect()
}

/// The copies `sql` gives the folder and the place of.
fn copies_by(db: &Connection, sql: &str) -> rusqlite::Result<Vec<OpenCopy>> {
    let mut noted = placed_in(db)?;
    db.prepare(sql)?
        .query_map([], |row| {
            let placed: String = row.get(1)?;
            Ok(OpenCopy { folder: row.get::<_, String>(0)?.into(), git: noted.remove(&placed).map(PathBuf::from), placed: placed.into() })
        })?
        .collect()
}

/// The copy of each thread that goes on from a session of the open format.
fn open_copies(db: &Connection) -> rusqlite::Result<Vec<OpenCopy>> {
    copies_by(db, "SELECT folder, placed FROM continued WHERE resume = ''")
}

/// As [`open_copies`], of the threads forgotten before their copy was taken away.
fn left_behind(db: &Connection) -> rusqlite::Result<Vec<OpenCopy>> {
    if !has_table(db, "left_behind")? {
        return Ok(Vec::new());
    }
    copies_by(db, "SELECT folder, placed FROM left_behind")
}

/// Whether a lookup that failed says that nothing is there. One refused (a
/// folder on the way this user may not enter) does not.
fn says_gone(err: &std::io::Error) -> bool {
    matches!(err.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory)
}

/// Whether anything is at `path`, or may be: it could not be looked at.
fn may_be_at(path: &Path) -> bool {
    !path.symlink_metadata().is_err_and(|err| says_gone(&err))
}

/// The nearest folder to `folder`, itself or one above it, that is not gone:
/// it is there, or may not be looked at.
fn nearest(folder: &Path) -> Option<&Path> {
    folder.ancestors().find(|at| !at.metadata().is_err_and(|err| says_gone(&err)))
}

/// Whether `copy` may still be in the repository of the git folder `git`: the
/// one it was noted to be placed in, or the one its folder is in now. Where
/// the folder cannot be reached, that is the one of the nearest folder above
/// it that can. Where none was noted and none can be told, though a `.git` is
/// there or may be (a worktree's top that is shut, or a damaged or made-up
/// one), it may be any. One not found is there only where its worktree may be
/// on a disk that is not ([`in_absent_worktree`]). `data` is the node's folder.
fn may_be_in(data: &Path, git: &Path, copy: &OpenCopy) -> bool {
    if !may_be_at(&copy.placed) {
        return in_absent_worktree(data, git, copy);
    }
    if copy.git.as_deref().is_some_and(|noted| same_folder(noted, git)) {
        return true;
    }
    let reached = copy.folder.ancestors().find(|at| at.canonicalize().is_ok()).unwrap_or(&copy.folder);
    match exclude_git(reached) {
        Ok(Some(found)) => same_folder(&found, git),
        Ok(None) | Err(_) => copy.git.is_none() && copy.folder.ancestors().any(|at| may_be_at(&at.join(".git"))),
    }
}

/// Whether `copy`, which is not found, is in a worktree of the repository of
/// the git folder `git` that is not there now, though git still has it for
/// one: on a disk that is unplugged, the copy with it. Git keeps a record of
/// each worktree (`worktrees/<name>/gitdir`, which names the worktree's
/// `.git`) until `git worktree remove` takes both away. One deleted by hand
/// looks the same as one unplugged until git lets its record go (`git worktree
/// prune`, or in time `git gc`): till then its line stays, which hides nothing
/// of the member's. A thread's own worktree, in the node's folder `data`, is on
/// no disk of its own: gone, it was removed, and where no git might run for that
/// (an Isolated VM writes the repository) its record is still there
/// ([`is_own_tree`]). The record is only read, and only ever keeps a line.
///
/// The git folder of a submodule checked out in a worktree is in that
/// worktree's record (`worktrees/<name>/modules/<submodule>`), which is there
/// with the worktree's disk gone: that record says it of the submodule too, and
/// so does each one further up (a submodule's worktree with a submodule).
fn in_absent_worktree(data: &Path, git: &Path, copy: &OpenCopy) -> bool {
    if copy.git.as_deref().is_some_and(|noted| !same_folder(noted, git)) {
        return false;
    }
    let folder = as_reached(&copy.folder);
    let absent = |record: &Path| {
        let Ok(named) = pill_git_confine::small_file(&record.join("gitdir"), GITDIR_MOST) else { return false };
        // (Newer git may name it relative to the record.)
        let dot_git = lexical_from(record, Path::new(&name_from_bytes(named.trim_ascii_end())));
        // Its `.git` is looked for, as git does: where a disk was, an empty
        // folder may be left.
        !may_be_at(&dot_git)
            && dot_git.parent().is_some_and(|tree| {
                let tree = as_reached(tree);
                folder.starts_with(&tree) && !is_own_tree(data, &tree)
            })
    };
    let records = std::fs::read_dir(git.join("worktrees")).into_iter().flatten().flatten();
    records.map(|record| record.path()).any(|record| absent(&record)) || records_around(git).any(absent)
}

/// Each worktree's record that the git folder `git`, a submodule's, is in the
/// `modules` of, by its path: none for any other.
fn records_around(git: &Path) -> impl Iterator<Item = &Path> {
    git.ancestors().filter(move |at| {
        at.parent().is_some_and(|within| within.ends_with("worktrees")) && git.strip_prefix(at).is_ok_and(|rest| rest.starts_with("modules"))
    })
}

/// Whether `tree` ([`as_reached`]) is where the node keeps a thread's own
/// worktree, `threads/<id>/tree` in its folder `data`, there or gone. Not where
/// a part of the way below `data` is a link, or may not be looked at: what it
/// leads to may be on another disk.
fn is_own_tree(data: &Path, tree: &Path) -> bool {
    let Ok(mut at) = data.canonicalize() else { return false };
    let Ok(below) = tree.strip_prefix(&at) else { return false };
    let parts: Vec<_> = below.iter().collect();
    let [threads, thread, last] = parts[..] else { return false };
    if threads != crate::retention::THREADS_DIR || last != "tree" || !thread.to_str().is_some_and(|thread| pill_proto::ids::ThreadId::parse(thread).is_ok()) {
        return false;
    }
    parts.iter().all(|part| {
        at.push(part);
        at.symlink_metadata().map_or_else(|err| says_gone(&err), |meta| meta.is_dir())
    })
}

/// A worktree's record of where it is holds one path: no more than this is read.
const GITDIR_MOST: u64 = 64 << 10;

/// `path` with the part of it that is there as it really is, and the rest as
/// it reads: git names a worktree by where it really is.
fn as_reached(path: &Path) -> PathBuf {
    path.ancestors().find_map(|at| Some(at.canonicalize().ok()?.join(path.strip_prefix(at).ok()?))).unwrap_or_else(|| path.to_path_buf())
}

/// Whether `copy`, which is not found, was in the repository of the git folder
/// `git`: as noted, or else by the nearest folder above it that is there. One
/// on a disk that is not there now is not taken for another repository's.
fn was_in(git: &Path, copy: &OpenCopy) -> bool {
    match &copy.git {
        Some(noted) => same_folder(noted, git),
        None => nearest(&copy.folder).is_some_and(|at| matches!(exclude_git(at), Ok(Some(found)) if same_folder(&found, git))),
    }
}

/// Take the node's line out of the exclude file of `folder`'s repository
/// when no copy the node placed is left in that repository. A folder that is
/// no more (a subfolder since deleted) is looked for from the nearest one
/// above it that is there: whichever repository that is in, only a line the
/// node noted is taken out. One that cannot be entered is not taken for one
/// that is no more: its copy may still be there. (A thread's own worktree that
/// is gone has none of its repository above it: where that was noted,
/// [`Sessions::unplace`] goes by it instead.) `data` is the node's folder.
fn release_exclude<D: Deref<Target = Connection>>(data: &Path, db: impl Fn() -> D, folder: &Path) -> anyhow::Result<()> {
    let Some(folder) = nearest(folder) else { return Ok(()) };
    match exclude_git(folder) {
        Ok(Some(git)) => release_exclude_of(data, db, &git),
        Ok(None) => Ok(()),
        Err(why) => {
            tracing::warn!(folder = %folder.display(), %why, "the node's line was not taken out of the repository's exclude file");
            Ok(())
        }
    }
}

/// [`release_exclude`], for the repository of the git folder `git`: as a folder
/// in it says now, or as it was noted for a copy ([`placed_in`]). A line that
/// cannot be changed safely is left as it is, and said, as in [`exclude`].
fn release_exclude_of<D: Deref<Target = Connection>>(data: &Path, db: impl Fn() -> D, git: &Path) -> anyhow::Result<()> {
    let said = |why: String| tracing::warn!(git = %git.display(), %why, "the node's line was not taken out of the repository's exclude file");
    let (files, others, forgotten) = {
        let db = db();
        let files: Vec<String> = db.prepare("SELECT file FROM excluded")?.query_map([], |row| row.get(0))?.collect::<Result<_, _>>()?;
        (files, open_copies(&db)?, left_behind(&db)?)
    };
    if files.is_empty() && forgotten.is_empty() {
        return Ok(());
    }
    let here = match folder_itself(git) {
        Ok(here) => here,
        Err(err) => {
            said(err.to_string());
            return Ok(());
        }
    };
    // (By which folder it is: an older node noted the same file by other words.)
    let ours: Vec<&String> = files.iter().filter(|file| git_noted(file).is_some_and(|noted| folder_itself(&noted).is_ok_and(|noted| noted == here))).collect();
    if !ours.is_empty() {
        if others.iter().chain(&forgotten).any(|copy| may_be_in(data, git, copy)) {
            return Ok(());
        }
        race_point("no copy left");
        if let Err(why) = take_line_out(git) {
            said(why);
            return Ok(());
        }
        for file in ours {
            db().execute("DELETE FROM excluded WHERE file = ?1", [file])?;
        }
    }
    // No line of the node's is left here for a copy that is gone to keep.
    // Another repository's stays remembered, and so does one in a worktree of
    // this one that is not there: its disk may not be there now.
    for copy in forgotten.iter().filter(|copy| !may_be_at(&copy.placed) && was_in(git, copy) && !in_absent_worktree(data, git, copy)) {
        let (db, placed) = (db(), copy.placed.to_string_lossy());
        db.execute("DELETE FROM left_behind WHERE placed = ?1", [&*placed])?;
        // (At an uninstall, the file may be as an older node left it.)
        if has_table(&db, "placed_in")? {
            db.execute("DELETE FROM placed_in WHERE placed = ?1", [&*placed])?;
        }
    }
    Ok(())
}

/// The git folder of an exclude file the node noted, its `..` taken as they
/// read: an older node noted a worktree's by way of its own git folder
/// (`.git/worktrees/<name>/../../info/exclude`).
fn git_noted(file: &str) -> Option<PathBuf> {
    Some(lexical_from(Path::new("/"), Path::new(file)).parent()?.parent()?.to_path_buf())
}

/// Which folder is at `path`, opened a part at a time from the root and never
/// through a link: an error when one is in its place, or anywhere on the way
/// to it. A line noted there before the link was is not that of the
/// repository it leads to, whose own may be the member's.
fn folder_itself(path: &Path) -> std::io::Result<FileIdentity> {
    Ok(at::fstat(&at::open_root(path)?)?.identity)
}

/// Whether both paths are of one folder, by whatever words ([`folder_itself`]);
/// where either cannot be opened, whether they read the same.
fn same_folder(one: &Path, other: &Path) -> bool {
    one == other || matches!((folder_itself(one), folder_itself(other)), (Ok(one), Ok(other)) if one == other)
}

/// The node's line out of the exclude file of the git folder `git`, and
/// nothing else changed: never through a link, nor in one that cannot be
/// read as text ([`HeldExclude`]).
fn take_line_out(git: &Path) -> Result<(), String> {
    let Some(file) = HeldExclude::open(git, false)? else { return Ok(()) };
    let mut lines: Vec<&str> = file.text().split_inclusive('\n').collect();
    let Some(at) = lines.iter().rposition(|line| line.trim() == EXCLUDE_LINE) else {
        return Ok(());
    };
    lines.remove(at);
    let out = lines.concat();
    file.write(&out)
}

/// The end of a session, one line an entry, as much as fits a screen.
struct Screen {
    lines: Vec<String>,
    skipped: usize,
}

fn screenful(entries: &[PastEntry]) -> Screen {
    let mut lines = Vec::new();
    let mut chars = 0;
    for entry in entries.iter().rev() {
        let Some(line) = line_of(entry) else {
            continue;
        };
        if lines.len() == SCREEN_LINES || chars + line.len() > SCREEN_CHARS {
            break;
        }
        chars += line.len();
        lines.push(line);
    }
    lines.reverse();
    let shown = lines.len();
    let all = entries.iter().filter(|entry| line_of(entry).is_some()).count();
    Screen { lines, skipped: all - shown }
}

fn line_of(entry: &PastEntry) -> Option<String> {
    use pill_proto::wire::PastFrom;
    let who = match (entry.from, entry.name.as_deref()) {
        (Some(PastFrom::Person), _) => "person".to_owned(),
        (Some(PastFrom::Agent), _) => "agent".to_owned(),
        (Some(PastFrom::Other), Some(name)) => name.to_owned(),
        _ => "session".to_owned(),
    };
    let one = |text: &str| -> String {
        let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if flat.chars().count() > ENTRY_CHARS {
            let cut: String = flat.chars().take(ENTRY_CHARS).collect();
            format!("{cut}...")
        } else {
            flat
        }
    };
    if let Some(note) = &entry.note {
        return Some(format!("[{}] {}", one(note), entry.text.as_deref().map(one).unwrap_or_default()).trim_end().to_owned());
    }
    if let Some(text) = entry.text.as_deref().filter(|text| !text.trim().is_empty()) {
        return Some(format!("{who}: {}", one(text)));
    }
    if entry.action.is_some() || entry.tool.is_some() {
        let what = entry.action.as_deref().or(entry.tool.as_deref()).unwrap_or_default();
        let input = entry.input.as_deref().map(|input| format!(" ({})", one(input))).unwrap_or_default();
        let failed = if entry.failed { ", failed" } else { "" };
        return Some(format!("{who} did: {}{input}{failed}", one(what)));
    }
    None
}

/// A new id shaped like `old`: a UUID of the same version where `old` is a
/// UUID, otherwise a new UUID.
fn new_id_like(old: &str) -> String {
    match uuid::Uuid::parse_str(old) {
        Ok(id) if id.get_version_num() == 7 => uuid::Uuid::now_v7().to_string(),
        _ => uuid::Uuid::new_v4().to_string(),
    }
}

fn replace_all(body: &[u8], old: &[u8], new: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(body.len());
    let mut at = 0;
    while at < body.len() {
        if body[at..].starts_with(old) {
            out.extend_from_slice(new);
            at += old.len();
        } else {
            out.push(body[at]);
            at += 1;
        }
    }
    out
}

// --- finding and reading files ---------------------------------------------

fn relative_of(root: &Path, path: &Path) -> Option<String> {
    let relative = path.strip_prefix(root).ok()?;
    let parts: Vec<String> = relative.components().map(|part| part.as_os_str().to_string_lossy().into_owned()).collect();
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// Codex's folder of the chats a person archived, beside its sessions.
pub(crate) const ARCHIVE: &str = "archived_sessions";

/// Whether `folder` is Codex's archive: it holds its files side by side, not
/// by day as its sessions are.
pub(crate) fn is_archive(harness: &str, folder: &Path) -> bool {
    let harness = pill_proto::api::harness_id(harness);
    (harness == "codex" || harness == pill_proto::api::CODEX_SECURITY) && folder.file_name().is_some_and(|name| name == ARCHIVE)
}

/// A harness's shape for the sessions in `folder`: in its archive, only the
/// file's own name of its pattern.
pub(crate) fn shape_in(harness: &str, mut shape: SessionShape, folder: &Path) -> SessionShape {
    if is_archive(harness, folder)
        && let Some((_, name)) = shape.files.rsplit_once('/')
    {
        shape.files = name.to_owned();
    }
    shape
}

/// Where an archived rollout is among the sessions: under its day, as its
/// name says it (`rollout-2026-11-18T…` under `2026/11/18`).
fn by_day(name: &str) -> anyhow::Result<String> {
    let day = name.strip_prefix("rollout-").and_then(|rest| rest.get(..11)).filter(|day| {
        day.bytes().enumerate().all(|(at, byte)| match at {
            4 | 7 => byte == b'-',
            10 => byte == b'T',
            _ => byte.is_ascii_digit(),
        })
    });
    let day = day.ok_or_else(|| anyhow::anyhow!("the archived session's file does not say its day in its name"))?;
    Ok(format!("{}/{}/{}/{name}", &day[..4], &day[5..7], &day[8..10]))
}

/// A harness's own folder of sessions and its others, first to last, whole.
pub(crate) fn own_folders(shape: &SessionShape) -> Vec<PathBuf> {
    std::iter::once(&shape.folder).chain(&shape.folder_else).map(|folder| expand(folder)).collect()
}

/// [`folder_here`] of a harness's whole folders ([`own_folders`]).
pub(crate) fn own_here(folders: &[PathBuf]) -> PathBuf {
    folders.iter().find(|folder| folder.is_dir()).or(folders.first()).cloned().unwrap_or_default()
}

/// What is a session in a folder besides a harness's own (another home of
/// it, one an app keeps, its archive), beyond its shape's file names. The
/// look counts by it and the index reads by it, so what is counted is what
/// is imported.
#[derive(Clone, Debug)]
pub(crate) struct Extra {
    /// The harness's own folder (for an archive, its own archive): a file
    /// there too, at the same place under it, is that one and left out here.
    own: Option<PathBuf>,
    /// The harness names its sessions by UUID: any other name is no session.
    uuid: bool,
    guard: crate::session_roots::Guard,
}

/// Whether a file in a folder besides a harness's own is read there
/// ([`Extra::takes`]).
#[derive(Debug)]
enum Taken {
    Yes,
    /// Left out: what the index has of it goes.
    No,
    /// A link whose target could not be read just now, or the harness's own
    /// copy is such a link, and why: not seen, not gone, so what the index has
    /// of it stays.
    Unread(std::io::Error),
}

impl Extra {
    /// The rules for `harness`'s folder `root` (an `archive`, or not), its own
    /// being the first of `folders` that is here. Reads the disk.
    pub(crate) fn new(harness: &str, folders: &[PathBuf], root: &Path, archive: bool, guard: crate::session_roots::Guard) -> Extra {
        let own = own_here(folders);
        // Its own sessions are read wherever they lead, and always were. Its
        // archive is not read but here: one behind a guard has no say.
        let own = if archive { guard.resolve(&own.with_file_name(ARCHIVE)) } else { Some(own) };
        // The harness's own folder is no other than itself, by any name.
        let same = |own: &PathBuf| own == root || std::fs::canonicalize(own).is_ok_and(|own| std::fs::canonicalize(root).is_ok_and(|root| own == root));
        let uuid = matches!(pill_proto::api::harness_id(harness).as_str(), "claude-code" | "codex");
        Extra { own: own.filter(|own| !same(own)), uuid, guard }
    }

    /// Whether the harness's own folder has a file at `relative` that is read
    /// there: as its walk, through no link to a folder. An error when its copy
    /// is a link that could not be read just now: its own folder keeps the row
    /// it has of that one meanwhile, so read here too it would be there twice.
    fn own_has(&self, relative: &str) -> std::io::Result<bool> {
        let Some(own) = &self.own else { return Ok(false) };
        let mut at = own.clone();
        let mut parts = relative.split('/').peekable();
        while let Some(part) = parts.next() {
            at.push(part);
            let Ok(meta) = std::fs::symlink_metadata(&at) else { return Ok(false) };
            if parts.peek().is_none() {
                if !meta.file_type().is_symlink() {
                    return Ok(meta.is_file());
                }
                return match self.guard.follow(&at) {
                    Ok(real) => Ok(real.is_file()),
                    Err(Lost::Out) => Ok(false),
                    Err(Lost::Unread(err)) => Err(err),
                };
            }
            if !meta.is_dir() {
                return Ok(false);
            }
        }
        Ok(false)
    }

    /// Whether the file at `path` under `root` is read here. A name that is
    /// no session's is left to the reader.
    fn takes(&self, kind: Kind, root: &Path, path: &Path) -> Taken {
        let Some(relative) = relative_of(root, path) else { return Taken::No };
        let Some(id) = past::file_id(kind, &relative) else { return Taken::Yes };
        if self.uuid && !id.as_deref().is_some_and(|id| id.len() == 36 && uuid::Uuid::try_parse(id).is_ok()) {
            return Taken::No;
        }
        match self.own_has(&relative) {
            Ok(false) => self.reached(root, path),
            Ok(true) => Taken::No,
            Err(err) => Taken::Unread(err),
        }
    }

    /// Whether the file at `path` under `root` may be looked at, whatever it
    /// is. A link, itself or a folder on the way to it, is not followed where
    /// macOS would ask about what it names. One that could not be followed is
    /// not looked at again without the guard: it may open meanwhile, and lead
    /// there.
    fn reached(&self, root: &Path, path: &Path) -> Taken {
        let Ok(relative) = path.strip_prefix(root) else { return Taken::No };
        let mut at = root.to_owned();
        for part in relative.components() {
            at.push(part);
            match std::fs::symlink_metadata(&at) {
                Ok(meta) if meta.file_type().is_symlink() => {
                    return match self.guard.follow(path) {
                        Ok(_) => Taken::Yes,
                        Err(Lost::Out) => Taken::No,
                        Err(Lost::Unread(err)) => Taken::Unread(err),
                    };
                }
                Ok(_) => {}
                // No link so far, and nothing past it to reach: the reader
                // finds the same.
                Err(_) => break,
            }
        }
        Taken::Yes
    }
}

/// Why a walk told to stop ([`walk_in`]) found nothing.
const STOPPED: &str = "the folder was not gone through in time";

/// How many sessions a folder besides a harness's own holds, their bytes and
/// when the newest was written, by the files' names and sizes alone: no file
/// is opened. No folder is listed and no file looked at past `until`: whoever
/// asked has gone, and the thread it runs on is one of a few
/// ([`crate::fs_probe::MAX_HELD`]).
pub(crate) fn count_extra(shape: &SessionShape, root: &Path, placed: &HashSet<PathBuf>, extra: Option<&Extra>, until: std::time::Instant) -> anyhow::Result<(u64, u64, Option<i64>)> {
    let late = || std::time::Instant::now() >= until;
    // Asked here too: an interrupted listing is tried again, not past `until`.
    let lister = |dir: &Path| if late() { Err(std::io::ErrorKind::TimedOut.into()) } else { crate::folders::system(dir) };
    let walked = walk_in(Kind::Shape(shape), root, placed, extra, &lister, sized_at, &late)?;
    // One not gone through whole is not counted by half.
    anyhow::ensure!(!late(), STOPPED);
    let newest = walked.found.iter().map(|file| file.mtime / 1_000_000).max();
    Ok((walked.found.len() as u64, walked.found.iter().map(|file| file.size).sum(), newest))
}

/// A session file with its stamp, as the index keeps it.
fn found_at(kind: Kind, root: &Path, path: &Path) -> Option<Found> {
    let found = sized_at(kind, root, path)?;
    Some(Found { stamp: stamp_of(kind, path), ..found })
}

/// A session file by its name, size and time, not opened.
fn sized_at(kind: Kind, root: &Path, path: &Path) -> Option<Found> {
    let relative = relative_of(root, path)?;
    let id = past::file_id(kind, &relative)?;
    let meta = std::fs::metadata(path).ok().filter(std::fs::Metadata::is_file)?;
    let (size, mtime) = size_and_time(kind, path, &meta);
    Some(Found { path: relative, size, mtime, born: born_of(&meta), id, stamp: None })
}

/// Whether a source's sessions are kept as SQLite files.
fn sqlite_rows(kind: Kind) -> bool {
    matches!(kind, Kind::Shape(SessionShape { rows: Some(_), .. }))
}

/// A session kept as a SQLite file: its stamp, which a commit changes even
/// where the file's size and time do not (an `UPDATE` in place within one
/// tick of the clock). Taken before its head is read, so a commit after it
/// is seen next time. None for any other file, and where it cannot be taken
/// safely (one of this node's own connections holds the file, a commit is
/// under way): see [`unchanged`].
fn stamp_of(kind: Kind, path: &Path) -> Option<i64> {
    if !sqlite_rows(kind) {
        return None;
    }
    crate::usage::sqlite_stamp_hash(path).map(|hash| hash as i64)
}

/// Whether a file the index has is as it was read: its size and time, and,
/// for a session kept as a SQLite file, its stamp too. No stamp never
/// matches: such a file is read again until one is taken.
fn unchanged(kind: Kind, had: &Known, found: &Found) -> bool {
    had.size == found.size && had.mtime == found.mtime && (!sqlite_rows(kind) || (found.stamp.is_some() && found.stamp == had.stamp))
}

/// A session file's size and time. A session kept as a SQLite file is
/// written to its write-ahead log (`<file>-wal`) first, and to the file
/// only later: the two together.
fn size_and_time(kind: Kind, path: &Path, meta: &std::fs::Metadata) -> (u64, i64) {
    let (size, mtime) = (meta.len(), mtime_of(meta));
    if !matches!(kind, Kind::Shape(SessionShape { rows: Some(_), .. })) {
        return (size, mtime);
    }
    // Beside the store's target, where SQLite keeps it.
    match std::fs::metadata(crate::past::sidecars(path)("-wal")) {
        Ok(log) => (size + log.len(), mtime.max(mtime_of(&log))),
        Err(_) => (size, mtime),
    }
}

/// The session file a changed file is part of: a SQLite file's own, for its
/// write-ahead log or journal.
fn session_path(kind: Kind, path: PathBuf) -> PathBuf {
    if !matches!(kind, Kind::Shape(SessionShape { rows: Some(_), .. })) {
        return path;
    }
    let name = path.file_name().and_then(|name| name.to_str()).unwrap_or_default();
    match name.strip_suffix("-wal").or_else(|| name.strip_suffix("-journal")) {
        Some(file) if !file.is_empty() => path.with_file_name(file),
        _ => path,
    }
}

/// What walking a folder found: the session files under it, and the
/// folders and entries under it that could not be read (by their path under
/// it, and why).
struct Walked {
    found: Vec<Found>,
    unreadable: Vec<(String, String)>,
}

/// Every session file under a folder, by name, but the copies the node
/// placed there ([`crate::folders::walk`]). The folder itself not read is an
/// error (it is not taken as empty: what was indexed of it stays); a folder
/// or entry under it not read is counted, and what was indexed under it
/// stays too.
fn walk(kind: Kind, root: &Path, placed: &HashSet<PathBuf>) -> anyhow::Result<Walked> {
    walk_with(kind, root, placed, &crate::folders::system)
}

fn walk_with(kind: Kind, root: &Path, placed: &HashSet<PathBuf>, lister: crate::folders::Lister) -> anyhow::Result<Walked> {
    walk_in(kind, root, placed, None, lister, found_at, &|| false)
}

/// [`walk_with`], in a folder besides a harness's own by its rules
/// (`extra`), each file looked at by `look`, until `stop` says so: from then
/// on no folder is listed and no file looked at, and it is an error.
fn walk_in(
    kind: Kind,
    root: &Path,
    placed: &HashSet<PathBuf>,
    extra: Option<&Extra>,
    lister: crate::folders::Lister,
    look: fn(Kind, &Path, &Path) -> Option<Found>,
    stop: crate::folders::Stop,
) -> anyhow::Result<Walked> {
    let walked = crate::folders::walk_until(root, lister, stop).map_err(|err| {
        if stop() {
            return anyhow::anyhow!(STOPPED);
        }
        anyhow::anyhow!(unreadable_reason(root, &err, cfg!(target_os = "macos")))
    })?;
    let mut unreadable: Vec<(String, String)> = walked.unreadable.into_iter().map(|(dir, why)| (relative_of(root, &dir).unwrap_or_else(|| ".".to_owned()), why)).collect();
    let mut found = Vec::new();
    for entry in walked.entries.iter().filter(|entry| !placed.contains(&entry.path)) {
        anyhow::ensure!(!stop(), STOPPED);
        match extra.map_or(Taken::Yes, |extra| extra.takes(kind, root, &entry.path)) {
            Taken::Yes => {}
            Taken::No => continue,
            Taken::Unread(err) => {
                unreadable.extend(relative_of(root, &entry.path).map(|relative| (relative, err.to_string())));
                continue;
            }
        }
        match look(kind, root, &entry.path) {
            Some(file) => found.push(file),
            // A session file listed whose own look is refused (`EACCES`/
            // `EPERM`: a symlink into a protected folder, say) is not seen,
            // not gone: counted, as a folder that does not open is, and its
            // row kept, as [`index_files`] keeps it.
            None => {
                let Some(relative) = relative_of(root, &entry.path).filter(|relative| past::file_id(kind, relative).is_some()) else { continue };
                if let Err(err) = std::fs::metadata(&entry.path)
                    && err.kind() != std::io::ErrorKind::NotFound
                {
                    unreadable.push((relative, err.to_string()));
                }
            }
        }
    }
    Ok(Walked { found, unreadable })
}

pub(crate) use crate::folders::unreadable_reason;
use crate::folders::macos_hint;

/// Whether a folder opens within `wait`, off the caller's thread: a read
/// macOS holds (its privacy prompt unanswered) is not waited out.
/// One read held is waited on, never started again ([`crate::fs_probe`]).
pub(crate) fn opens_within(root: &Path, wait: Duration) -> Result<(), String> {
    let probe = root.to_owned();
    match crate::fs_probe::probe_bounded(root, wait, move || crate::folders::list(&probe, &crate::folders::system).map(drop)) {
        Ok(Ok(())) => Ok(()),
        Ok(Err(err)) => Err(unreadable_reason(root, &err, cfg!(target_os = "macos"))),
        Err(_) => Err(waiting_reason(root, cfg!(target_os = "macos"))),
    }
}

/// Whether a source's folder is there, looked at off Tokio. One whose look
/// macOS holds is taken as there: [`can_open`] then says it waits.
async fn folder_there(root: &Path) -> bool {
    let look = root.to_owned();
    crate::fs_probe::probe_bounded_async(root, OPEN_WAIT, move || look.is_dir()).await.unwrap_or(true)
}

/// Why a source's folder is not read yet: a read of it is held.
fn waiting_reason(root: &Path, macos: bool) -> String {
    waiting_reason_for(crate::os_alerts::host_app(), root, macos)
}

/// [`waiting_reason`], macOS naming the node `host`.
fn waiting_reason_for(host: &str, root: &Path, macos: bool) -> String {
    let mut why = format!("reading the folder {} waits on this machine", root.display());
    if macos {
        why.push_str(&format!(": a privacy prompt may be open, asking whether {host} may read it. Allow it there. {}", macos_hint(host, root)));
    }
    why
}

/// How long a folder is waited on before its source says it waits: macOS
/// holds a read of a protected folder until its privacy prompt is answered.
const OPEN_WAIT: Duration = Duration::from_secs(10);

/// Whether a source's folder opens, read off Tokio and waited on at most
/// [`OPEN_WAIT`] ([`crate::fs_probe`]). One macOS holds (its privacy prompt
/// unanswered) is said to wait, the owner is asked through the hub, and it
/// returns at once, never waiting the hold out: its caller looks again once
/// the held read returns (the person allowed it, [`Unopened::pending`]) or
/// after its own wait. One that opens takes back an ask said before for it.
async fn can_open(node: &Arc<Node>, source: &str, root: &Path) -> Result<(), Unopened> {
    let probe = root.to_owned();
    let opened = crate::fs_probe::probe_bounded_async(root, OPEN_WAIT, move || crate::folders::list(&probe, &crate::folders::system).map(drop)).await;
    match opened {
        Ok(Ok(())) => {
            let key = crate::os_alerts::folder_key_of(root);
            if node.link.alerts.active(&key) {
                node.link.permission_resolved(&key);
            }
            Ok(())
        }
        Ok(Err(err)) => Err(Unopened { why: unreadable_reason(root, &err, cfg!(target_os = "macos")), pending: None }),
        Err(held) => {
            let why = waiting_reason(root, cfg!(target_os = "macos"));
            tracing::warn!(source = %source, error = %held, app = crate::os_alerts::host_app(), "a source's folder does not open: macOS may be asking whether the app may read it");
            node.sessions.state_now(node, source, SourceState::Failed, Some(why.clone()));
            if held.is_held() {
                node.link.permission_blocked(crate::os_alerts::folder_alert(root, true, why.clone(), crate::node::now_ms()));
            }
            Err(Unopened { why, pending: held.pending })
        }
    }
}

/// Why a source's folder did not open ([`can_open`]), and the read macOS
/// still holds for it, if that is why.
struct Unopened {
    why: String,
    pending: Option<crate::fs_probe::Pending>,
}

/// Waits `wait`, or less: until a read macOS held for the folder returns
/// (the person allowed it), so the folder is read again at once.
async fn look_again(wait: Duration, pending: Option<crate::fs_probe::Pending>) {
    match pending {
        Some(pending) => {
            let _ = tokio::time::timeout(wait, pending.finished()).await;
        }
        None => tokio::time::sleep(wait).await,
    }
}

/// Read the heads of `files`, a few at once.
fn read_heads(kind: Kind, root: &Path, files: Vec<(Found, Option<Head>)>) -> Vec<(Found, Result<Head, String>)> {
    if files.len() < 16 {
        return files
            .into_iter()
            .map(|(found, before)| {
                let head = past::head(kind, &root.join(&found.path), found.id.clone(), before.as_ref());
                (found, head)
            })
            .collect();
    }
    let chunk = files.len().div_ceil(READERS);
    let mut parts: Vec<Vec<(Found, Option<Head>)>> = Vec::new();
    let mut files = files;
    while !files.is_empty() {
        let rest = files.split_off(chunk.min(files.len()));
        parts.push(files);
        files = rest;
    }
    std::thread::scope(|scope| {
        let handles: Vec<_> = parts
            .into_iter()
            .map(|part| {
                scope.spawn(move || {
                    part.into_iter()
                        .map(|(found, before)| {
                            let head = past::head(kind, &root.join(&found.path), found.id.clone(), before.as_ref());
                            (found, head)
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        handles.into_iter().flat_map(|handle| handle.join().unwrap_or_default()).collect()
    })
}

/// Bring a source's index up to date with its folder. Only files whose size
/// or time changed are read, and sessions kept as SQLite files whose stamp
/// changed or could not be taken ([`unchanged`]).
/// What indexing a whole source did: the session files found in it, how
/// many of them were read (new or changed) or gone, and the folders and
/// entries under it that could not be read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Indexed {
    found: usize,
    changed: usize,
    unreadable: usize,
}

fn index_all(sessions: &Sessions, source: &str, kind: Kind, root: &Path) -> anyhow::Result<Indexed> {
    let known = sessions.known(source)?;
    let extra = sessions.extra_of(source)?;
    let Walked { found: on_disk, unreadable } = walk_in(kind, root, &sessions.placed(), extra.as_ref(), &crate::folders::system, found_at, &|| false)?;
    if !unreadable.is_empty() {
        let first = unreadable.first().map(|(path, why)| format!("{path}: {why}")).unwrap_or_default();
        tracing::warn!(source = %source, unreadable = unreadable.len(), first = %first, "folders or entries under a source could not be read: the sessions in them are not read");
    }
    sessions.set_unreadable(source, &unreadable);
    let present: HashSet<&str> = on_disk.iter().map(|found| found.path.as_str()).collect();
    // A file under a folder that did not open, or one whose own look was
    // refused, is not gone: it is not seen.
    let unseen = |path: &str| unreadable.iter().any(|(entry, _)| path == entry.as_str() || path.strip_prefix(entry.as_str()).is_some_and(|rest| rest.starts_with('/')));
    let gone: Vec<String> = known.keys().filter(|path| !present.contains(path.as_str()) && !unseen(path)).cloned().collect();
    let found = on_disk.len();
    let changed: Vec<(Found, Option<Head>)> = on_disk
        .into_iter()
        .filter_map(|found| match known.get(&found.path) {
            Some(had) if unchanged(kind, had, &found) => None,
            // A file that only grew keeps what was read of its start.
            Some(had) if found.size >= had.size => Some((found, Some(had.head.clone()))),
            _ => Some((found, None)),
        })
        .collect();
    // Put in the index a few thousand at a time, so the hub sees the first
    // rows of a large folder early.
    let mut done = 0;
    for part in changed.chunks(2_000) {
        let read = read_heads(kind, root, part.to_vec());
        done += sessions.apply(source, read, Vec::new())?;
    }
    done += sessions.apply(source, Vec::new(), gone)?;
    Ok(Indexed { found, changed: done, unreadable: unreadable.len() })
}

/// Bring the index up to date for files the folder's watch named.
fn index_files(sessions: &Sessions, source: &str, kind: Kind, root: &Path, paths: HashSet<PathBuf>) -> anyhow::Result<usize> {
    let paths: HashSet<PathBuf> = paths.into_iter().map(|path| session_path(kind, path)).collect();
    let named: Vec<String> = paths.iter().filter_map(|path| relative_of(root, path)).collect();
    let known = sessions.known_of(source, &named)?;
    let placed = sessions.placed();
    let extra = sessions.extra_of(source)?;
    // Not a session of this source's, whatever is there.
    let taken = |path: &Path| if placed.contains(path) { Taken::No } else { extra.as_ref().map_or(Taken::Yes, |extra| extra.takes(kind, root, path)) };
    let mut changed = Vec::new();
    let mut gone = Vec::new();
    for path in paths {
        let Some(relative) = relative_of(root, &path) else {
            continue;
        };
        let out = match taken(&path) {
            Taken::Yes => false,
            Taken::No => true,
            // Not seen, not gone: its row stays, as [`index_all`] keeps it.
            Taken::Unread(err) => {
                tracing::debug!(path = %path.display(), error = %err, "a linked session file could not be looked at: it is kept");
                continue;
            }
        };
        let found = if out { None } else { found_at(kind, root, &path) };
        match found {
            Some(found) => match known.get(&found.path) {
                Some(had) if unchanged(kind, had, &found) => {}
                Some(had) if found.size >= had.size => changed.push((found, Some(had.head.clone()))),
                _ => changed.push((found, None)),
            },
            // A file the index has, found no longer: gone, unless the look
            // was refused (`EACCES`/`EPERM`, a privacy refusal), which says
            // nothing of whether it is there, so its row stays, as a
            // folder's rows do below. One left out (the node placed it, or
            // it is in the harness's own folder too), or that is there but
            // no file now, is gone.
            None if known.contains_key(&relative) => {
                if out || known_file_gone(&path, std::fs::metadata(&path)) {
                    gone.push(relative);
                }
            }
            // Nothing there, and no file the index has: a folder renamed or
            // moved away (FSEvents and Windows name the folder alone, not
            // its files). What the index has under it is gone.
            None if is_gone(&path, std::fs::symlink_metadata(&path)) => gone.extend(sessions.known_under(source, &relative)?),
            None => {}
        }
    }
    gone.sort();
    gone.dedup();
    let read = read_heads(kind, root, changed);
    sessions.apply(source, read, gone)
}

/// Whether a named path's lookup says it is no longer there. Only "not
/// found" does: a folder that could not be looked at (permission denied, a
/// passing `EACCES`/`EPERM`) is not gone, and taking it as gone would drop
/// every file the index has under it. A dangling symlink is still there.
fn is_gone(path: &Path, lookup: std::io::Result<std::fs::Metadata>) -> bool {
    match lookup {
        Ok(_) => false,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => true,
        Err(err) => {
            tracing::debug!(path = %path.display(), error = %err, "a named path could not be looked at: it is kept");
            false
        }
    }
}

/// Whether a session file the index has, which [`found_at`] no longer
/// finds, is gone: anything there now is not it (a folder, say), and
/// nothing there is gone; a look that was refused keeps it ([`is_gone`]).
fn known_file_gone(path: &Path, lookup: std::io::Result<std::fs::Metadata>) -> bool {
    lookup.is_ok() || is_gone(path, lookup)
}

/// Reads the usage in a source's transcripts, for the harnesses whose
/// transcripts say it: the whole folder, or the files a watch named. The
/// whole folder's reading takes no link; a file named may be one, and in a
/// folder a look offered it is judged before anything looks through it
/// ([`Extra::reached`]). Not by the rest of [`Extra`]'s rules: a subagent's
/// transcript is no session, and its usage is read all the same.
fn import_usage(sessions: &Sessions, source: &str, root: &Path, paths: Option<&[PathBuf]>) {
    let Ok(Some(SourceFormat::Harness { harness })) = sessions.format_of(source) else { return };
    let placed = sessions.placed();
    let result = match paths {
        None => crate::usage::import_root(&sessions.db, &sessions.usage_progress, &harness, root),
        Some(paths) => sessions.extra_of(source).and_then(|extra| {
            let Some(extract) = crate::usage::Extract::of(&harness) else { return Ok(0) };
            // The transcript itself is judged, not the log beside it that the
            // watch named.
            let transcripts: HashSet<PathBuf> = paths.iter().map(|path| extract.transcript_of(path)).filter(|path| !placed.contains(path)).collect();
            let reached = |path: &PathBuf| match extra.as_ref().map_or(Taken::Yes, |extra| extra.reached(root, path)) {
                Taken::Yes => true,
                Taken::No => false,
                Taken::Unread(err) => {
                    tracing::debug!(path = %path.display(), error = %err, "a linked transcript could not be looked at: its usage is not read now");
                    false
                }
            };
            let paths: Vec<PathBuf> = transcripts.into_iter().filter(reached).collect();
            crate::usage::import_paths(&sessions.db, &sessions.usage_progress, &harness, &paths)
        }),
    };
    if let Err(err) = result {
        tracing::warn!(source = %source, error = %err, "usage could not be read from a source");
    }
}

/// Where a harness keeps its sessions on this machine: its folder, else the
/// first of its other folders that is here, else its folder.
fn folder_here(shape: &SessionShape) -> String {
    std::iter::once(&shape.folder).chain(&shape.folder_else).find(|folder| expand(folder).is_dir()).unwrap_or(&shape.folder).clone()
}

/// Whether a look at a whole source reads the usage in its whole folder too:
/// when the look found session files changed, or the last such reading was
/// [`FULL_USAGE_EVERY`] ago. A look that found nothing changed walks the
/// folder once, for the index, not twice (the usage walk of a large history
/// takes seconds).
fn full_usage_due(changed: usize, last_full: std::time::Instant, now: std::time::Instant) -> bool {
    changed > 0 || now.saturating_duration_since(last_full) >= FULL_USAGE_EVERY
}

/// The usage a batch of changes reads once its look at the whole folder is
/// done.
#[derive(Debug, PartialEq)]
enum UsageAfter {
    /// The whole folder's.
    Whole,
    /// The files the batch named alone.
    Named(Vec<PathBuf>),
    Nothing,
}

/// What a batch that looked at the whole folder reads of its usage: the
/// whole folder's when due ([`full_usage_due`]; `changed` is `None` when the
/// look failed), else still that of the files the batch named. A subagent's
/// transcript is in no session row, so the index finding nothing changed
/// says nothing of it: its last write, landing in the same batch as a
/// folder's removal or a rescan, would otherwise not be read until the
/// next whole reading.
fn usage_after_whole_look(changed: Option<usize>, named: Vec<PathBuf>, last_full: std::time::Instant, now: std::time::Instant) -> UsageAfter {
    match changed {
        Some(changed) if full_usage_due(changed, last_full, now) => UsageAfter::Whole,
        _ if !named.is_empty() => UsageAfter::Named(named),
        _ => UsageAfter::Nothing,
    }
}

/// The same off the source's own reading: the index is never held up by it.
fn usage_in_background(node: &Arc<Node>, source: &str, root: &Path, paths: Option<Vec<PathBuf>>) {
    let (node, source, root) = (node.clone(), source.to_owned(), root.to_owned());
    tokio::task::spawn_blocking(move || import_usage(&node.sessions, &source, &root, paths.as_deref()));
}

/// Files indexed before a file that holds only usage was left out (a Codex
/// rollout of `token_count` events alone, listed as an empty session with
/// no title) are read again, once: their size is forgotten, so the next
/// reading of their source reads them, and one that holds no message
/// leaves the index (its row goes to the hub as removed).
fn reread_empty_heads(db: &Connection) -> rusqlite::Result<()> {
    const DONE: &str = "empty_heads_reread";
    let done = db.query_row("SELECT 1 FROM usage_meta WHERE key = ?1", [DONE], |_| Ok(())).optional()?.is_some();
    if done {
        return Ok(());
    }
    let tx = db.unchecked_transaction()?;
    tx.execute("UPDATE files SET size = -1 WHERE skipped IS NULL AND id IS NOT NULL AND title = '' AND first = ''", [])?;
    tx.execute("INSERT OR REPLACE INTO usage_meta (key, value) VALUES (?1, '1')", [DONE])?;
    tx.commit()
}

// --- a source as it runs -----------------------------------------------------

/// Read every source the node had when it last stopped.
pub fn run(node: &Arc<Node>) {
    tokio::spawn(crate::usage::poll_opencode(node.clone()));
    match node.sessions.sources() {
        Ok(sources) => {
            for (source, _) in sources {
                start(node, &source);
            }
        }
        Err(err) => tracing::warn!(error = %err, "could not read the node's list of sources"),
    }
}

/// The hub's order: read a folder from now on, or no longer.
pub fn order(node: &Arc<Node>, order: SourceOrder) -> anyhow::Result<()> {
    let source = order.folder.trim().to_owned();
    anyhow::ensure!(!source.is_empty(), "a source names a folder");
    if order.remove {
        stop(node, &source);
        node.sessions.remove_source(&node.link, &source)?;
        return Ok(());
    }
    if let SourceFormat::Harness { harness } = &order.format {
        anyhow::ensure!(!harness.trim().is_empty(), "a harness's source names the harness");
    }
    let added = node.sessions.add_source(&source, &order.format)?;
    if let Some(full) = order.again {
        // Read again, as asked: walked as it is now, and with `full` every
        // file read again.
        stop(node, &source);
        if full {
            node.sessions.db().execute("DELETE FROM files WHERE source = ?1", [&source])?;
        }
        tracing::info!(source = %source, full, "a source is read again");
        start(node, &source);
    } else if added || !node.sessions.running.lock().unwrap_or_else(std::sync::PoisonError::into_inner).contains_key(&source) {
        start(node, &source);
    }
    Ok(())
}

/// Harnesses' shapes changed: their sources are read again.
pub fn shapes_changed(node: &Arc<Node>, harnesses: &[String]) {
    let Ok(sources) = node.sessions.sources() else {
        return;
    };
    for (source, format) in sources {
        if matches!(&format, SourceFormat::Harness { harness } if harnesses.contains(harness)) {
            // Read by another shape: every file is read again.
            let _ = node.sessions.db().execute("DELETE FROM files WHERE source = ?1", [&source]);
            start(node, &source);
        }
    }
}

fn stop(node: &Node, source: &str) {
    if let Some(task) = node.sessions.running.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(source) {
        task.abort();
    }
}

/// Start reading a source, or start again.
fn start(node: &Arc<Node>, source: &str) {
    stop(node, source);
    let task = tokio::spawn(follow(node.clone(), source.to_owned()));
    node.sessions.running.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(source.to_owned(), task);
}

/// One batch of a watched source's changes, gathered over [`GATHER`].
#[derive(Debug, Default, PartialEq)]
struct Batch {
    /// The files named.
    paths: HashSet<PathBuf>,
    /// The whole folder is to be looked at again.
    everything: bool,
    /// The safety look ([`watch::SAFETY_LOOK`]) began it, and the watch
    /// sent nothing at all since the folder was last looked at whole, nor
    /// while the batch gathered: what this look finds changed, the watch
    /// missed. A safety look after any watch traffic is not one: its whole
    /// look also counts writes the watch did send, and ones made during the
    /// look itself.
    safety: bool,
}

impl Batch {
    fn take(&mut self, change: Change) {
        match change {
            Change::File(path) => {
                self.paths.insert(path);
            }
            Change::All => self.everything = true,
        }
    }
}

/// What a watched source does next.
#[derive(Debug, PartialEq)]
enum Next {
    /// Read a batch of changes.
    Batch(Batch),
    /// The usage queue had room again: read what waited.
    UsageResumed,
    /// The watch is gone.
    Closed,
}

/// The watching half of [`follow`]: when the whole folder's usage was last
/// read, and when the safety look ([`watch::SAFETY_LOOK`]) is due.
struct Watching {
    last_full_usage: std::time::Instant,
    safety_every: Duration,
    safety_due: tokio::time::Instant,
    /// The watch sent something since the folder was last looked at whole.
    heard: bool,
}

impl Watching {
    /// Just after a look at the whole folder (with its usage).
    fn new(safety_every: Duration) -> Self {
        Self { last_full_usage: std::time::Instant::now(), safety_every, safety_due: tokio::time::Instant::now() + safety_every, heard: false }
    }

    /// Wait for the next batch: the changes the watch sends, gathered, or a
    /// look at the whole folder once nothing has looked at all of it for
    /// [`Watching::safety_every`]. A timer, not a poll: nothing wakes in
    /// between.
    async fn next(&mut self, changes: &mut tokio::sync::mpsc::UnboundedReceiver<Change>, resume: &tokio::sync::Notify) -> Next {
        let (first, timer) = tokio::select! {
            change = changes.recv() => match change {
                Some(change) => {
                    self.heard = true;
                    (change, false)
                }
                None => return Next::Closed,
            },
            _ = resume.notified() => return Next::UsageResumed,
            _ = tokio::time::sleep_until(self.safety_due) => {
                tracing::debug!("nothing looked at a watched folder whole for a while: it is looked at whole now");
                (Change::All, true)
            }
        };
        let mut batch = Batch::default();
        batch.take(first);
        let until = tokio::time::Instant::now() + GATHER;
        while let Ok(Some(change)) = tokio::time::timeout_at(until, changes.recv()).await {
            self.heard = true;
            batch.take(change);
        }
        // Only a watch silent the whole while makes the look a safety look.
        batch.safety = timer && !self.heard;
        if batch.everything {
            self.looked_whole();
        }
        Next::Batch(batch)
    }

    /// The whole folder was just looked at: the safety look is a full
    /// [`Watching::safety_every`] off again, and the watch has said nothing
    /// since.
    fn looked_whole(&mut self) {
        self.safety_due = tokio::time::Instant::now() + self.safety_every;
        self.heard = false;
    }
}

/// Read one batch: bring the index up to date (the whole folder looked at
/// again, or the files named alone), and read the usage beside it through
/// `read_usage` (`None`: the whole folder's; else those files'). Moves
/// `last_full_usage` when it reads the whole folder's.
fn read_batch(sessions: &Sessions, source: &str, kind: Kind, root: &Path, batch: Batch, last_full_usage: &mut std::time::Instant, read_usage: &dyn Fn(Option<Vec<PathBuf>>)) -> anyhow::Result<usize> {
    let Batch { paths, everything, .. } = batch;
    let named: Vec<PathBuf> = paths.iter().cloned().collect();
    if !everything {
        // The files named: their usage is read beside the index.
        read_usage(Some(named));
        return index_files(sessions, source, kind, root, paths);
    }
    // A look at the whole folder reads its usage once the index says
    // whether anything changed.
    let result = index_all(sessions, source, kind, root).map(|indexed| indexed.changed);
    match usage_after_whole_look(result.as_ref().ok().copied(), named, *last_full_usage, std::time::Instant::now()) {
        UsageAfter::Whole => {
            read_usage(None);
            *last_full_usage = std::time::Instant::now();
        }
        UsageAfter::Named(named) => read_usage(Some(named)),
        UsageAfter::Nothing => {}
    }
    result
}

/// Index a source, then keep its index up to date for as long as it is read.
async fn follow(node: Arc<Node>, source: String) {
    let sessions = &node.sessions;
    let root = expand(&source);
    loop {
        let format = match sessions.format_of(&source) {
            Ok(Some(format)) => format,
            _ => return,
        };
        let kind = match sessions.kind_for(&source, &format) {
            Ok(kind) => Arc::new(kind),
            // A harness whose sessions are not read but whose usage is
            // (Muse, Hermes): only its usage.
            Err(_) if usage_only(&format) => {
                follow_usage_only(&node, &source, &root).await;
                return;
            }
            Err(why) => {
                sessions.state_now(&node, &source, SourceState::Failed, Some(why));
                return;
            }
        };
        if !folder_there(&root).await {
            sessions.state_now(&node, &source, SourceState::Offline, Some(format!("the folder {} is not on this machine now", root.display())));
            tokio::time::sleep(LOOK_FOR_FOLDER).await;
            continue;
        }
        // A folder there that cannot be read is said so, with what lets it
        // be read, and looked at again until it can.
        if let Err(Unopened { why, pending }) = can_open(&node, &source, &root).await {
            tracing::warn!(source = %source, why = %why, "a source's folder cannot be read");
            sessions.state_now(&node, &source, SourceState::Failed, Some(why));
            look_again(LOOK_AGAIN_UNREADABLE, pending).await;
            continue;
        }
        if let (KindOwned::Shape(shape), SourceFormat::Harness { harness }) = (&*kind, &format)
            && let Some(commands) = shape.commands.clone()
        {
            listed::follow_listed(node.clone(), source.clone(), harness.clone(), shape.clone(), commands, root.clone()).await;
            return;
        }
        // Watched before it is read, so nothing that changes while it is
        // read is missed.
        let (send, mut changes) = tokio::sync::mpsc::unbounded_channel();
        let _watch = watch::watch(&root, send);
        sessions.state_now(&node, &source, SourceState::Indexing, None);
        let all = {
            let (node, source, root, kind) = (node.clone(), source.clone(), root.clone(), kind.clone());
            tokio::task::spawn_blocking(move || {
                let started = std::time::Instant::now();
                let result = index_all(&node.sessions, &source, kind.kind(), &root);
                // `found`: the session files in it; `changed`: those read
                // (new or changed) or gone; `unreadable`: folders and entries
                // under it that could not be read.
                let indexed = result.as_ref().ok();
                tracing::info!(
                    source = %source,
                    ms = started.elapsed().as_millis() as u64,
                    found = indexed.map(|i| i.found),
                    changed = indexed.map(|i| i.changed),
                    unreadable = indexed.map(|i| i.unreadable),
                    "a source is indexed"
                );
                result
            })
            .await
        };
        // When the usage of the whole folder was last read (with this first
        // reading of it, just below), and the safety look's timer.
        let mut watching = Watching::new(watch::safety_look_every());
        match all {
            Ok(Ok(_)) => {
                sessions.state_now(&node, &source, SourceState::Ready, None);
                node.link.wake();
                // The usage in its history is read beside it: the source is
                // ready without waiting for that.
                usage_in_background(&node, &source, &root, None);
            }
            // Failed, with why, and read again from the start a minute on,
            // as a folder that cannot be read is: a failure is not for good.
            Ok(Err(err)) => {
                tracing::warn!(source = %source, error = %format!("{err:#}"), "a source could not be indexed: it is tried again");
                sessions.state_now(&node, &source, SourceState::Failed, Some(format!("{err:#}")));
                tokio::time::sleep(LOOK_AGAIN_UNREADABLE).await;
                continue;
            }
            Err(_) => return,
        }
        // From here, only what changes.
        loop {
            let batch = match watching.next(&mut changes, &sessions.usage_progress.resume).await {
                Next::Batch(batch) => batch,
                Next::UsageResumed => {
                    usage_in_background(&node, &source, &root, None);
                    watching.last_full_usage = std::time::Instant::now();
                    continue;
                }
                Next::Closed => break,
            };
            let (everything, safety) = (batch.everything, batch.safety);
            if everything && !root.is_dir() {
                break;
            }
            let (node2, source2, root2, kind2) = (node.clone(), source.clone(), root.clone(), kind.clone());
            let mut last_full_usage = watching.last_full_usage;
            let joined = tokio::task::spawn_blocking(move || {
                let read_usage = |paths: Option<Vec<PathBuf>>| usage_in_background(&node2, &source2, &root2, paths);
                let result = read_batch(&node2.sessions, &source2, kind2.kind(), &root2, batch, &mut last_full_usage, &read_usage);
                (result, last_full_usage)
            })
            .await;
            let result = joined.map(|(result, last)| {
                watching.last_full_usage = last;
                result
            });
            match result {
                Ok(Ok(changed)) => {
                    // What a safety look after a silent watch finds, the
                    // watch missed: said, so that a watch gone silent shows.
                    if safety && changed > 0 {
                        tracing::info!(source = %source, changed, "the safety look found changes after a silent watch");
                    }
                    sessions.batch_done(&node.link, &source, changed, everything);
                }
                // The whole folder no longer read: failed, with why, and
                // looked at again from the start.
                Ok(Err(err)) if everything => {
                    tracing::warn!(source = %source, error = %err, "a source could not be read again");
                    sessions.state_now(&node, &source, SourceState::Failed, Some(format!("{err:#}")));
                    break;
                }
                Ok(Err(err)) => tracing::warn!(source = %source, error = %err, "a change to a source could not be indexed"),
                Err(_) => return,
            }
        }
    }
}

/// Whether a source is read for its usage alone: Muse and Hermes, whose
/// sessions are not read but whose usage is. Any other harness whose
/// settings say nothing of its sessions fails, and says why.
fn usage_only(format: &SourceFormat) -> bool {
    matches!(format, SourceFormat::Harness { harness } if matches!(harness.as_str(), "muse" | "hermes"))
}

/// A source read for its usage alone: it lists no session, and is ready
/// once its folder is there; its usage is read then, and again for what
/// changes in it. One reading at a time: the changes that come while one
/// runs are gathered for the next. A harness that keeps its usage in a few
/// stores at known places (Hermes, [`crate::usage::stores_of`]) has only
/// those looked at ([`follow_stores`]), its folder never watched.
async fn follow_usage_only(node: &Arc<Node>, source: &str, root: &Path) {
    let sessions = &node.sessions;
    let harness = match sessions.format_of(source) {
        Ok(Some(SourceFormat::Harness { harness })) => harness,
        _ => return,
    };
    let extract = crate::usage::Extract::of(&harness);
    loop {
        if !folder_there(root).await {
            sessions.state_now(node, source, SourceState::Offline, Some(format!("the folder {} is not on this machine now", root.display())));
            tokio::time::sleep(LOOK_FOR_FOLDER).await;
            continue;
        }
        if let Err(Unopened { why, pending }) = can_open(node, source, root).await {
            sessions.state_now(node, source, SourceState::Failed, Some(why));
            look_again(LOOK_AGAIN_UNREADABLE, pending).await;
            continue;
        }
        if let Some(extract) = extract.filter(|extract| crate::usage::stores_of(*extract, root).is_some()) {
            follow_stores(node, source, root, extract).await;
            continue;
        }
        let (send, mut changes) = tokio::sync::mpsc::unbounded_channel();
        let _watch = watch::watch(root, send);
        sessions.state_now(node, source, SourceState::Ready, None);
        usage_now(node, source, root, None).await;
        // The same hourly safety look as a source whose sessions are read:
        // a silent watch still has the whole folder's usage read.
        let mut watching = Watching::new(watch::safety_look_every());
        loop {
            let Batch { paths, everything, .. } = match watching.next(&mut changes, &sessions.usage_progress.resume).await {
                Next::Batch(batch) => batch,
                Next::UsageResumed => {
                    // A whole reading: it puts the safety look off.
                    usage_now(node, source, root, None).await;
                    watching.looked_whole();
                    continue;
                }
                Next::Closed => break,
            };
            if everything && !root.is_dir() {
                break;
            }
            usage_now(node, source, root, (!everything).then(|| paths.into_iter().collect())).await;
        }
    }
}

/// A source read for its usage alone whose usage is in a few stores at
/// known places: those (and their logs) are looked at every
/// [`LOOK_AT_STORES`], a size and time each and a few bytes of each store's
/// header, log and WAL index (`crate::usage::stores_stamp`), and read when
/// one changed.
/// Its folder is never watched: Hermes's holds its own code too, tens of
/// thousands of folders, each an inotify watch on Linux. Returns once the
/// folder is gone.
async fn follow_stores(node: &Arc<Node>, source: &str, root: &Path, extract: crate::usage::Extract) {
    let sessions = &node.sessions;
    sessions.state_now(node, source, SourceState::Ready, None);
    look_at_stores(root, LOOK_AT_STORES, &sessions.usage_progress.resume, || crate::usage::stores_stamp(extract, root), || usage_now(node, source, root, None)).await;
}

/// [`follow_stores`]'s loop: `read` once, then again each time `stamp`
/// differs from the last one taken, looked at every `every`, or when
/// `resume` is told; returns once `root` is gone.
async fn look_at_stores<S: PartialEq, R: std::future::Future<Output = ()>>(root: &Path, every: Duration, resume: &tokio::sync::Notify, stamp: impl Fn() -> S, read: impl Fn() -> R) {
    let mut seen = stamp();
    read().await;
    loop {
        tokio::select! {
            _ = tokio::time::sleep(every) => {}
            _ = resume.notified() => {
                read().await;
                continue;
            }
        }
        if !root.is_dir() {
            return;
        }
        let now = stamp();
        if now != seen {
            seen = now;
            read().await;
        }
    }
}

/// Reads a source's usage, and waits for it.
async fn usage_now(node: &Arc<Node>, source: &str, root: &Path, paths: Option<Vec<PathBuf>>) {
    let (node, source, root) = (node.clone(), source.to_owned(), root.to_owned());
    if let Err(err) = tokio::task::spawn_blocking(move || import_usage(&node.sessions, &source, &root, paths.as_deref())).await {
        tracing::warn!(error = %err, "usage could not be read from a source");
    }
}

/// The hub asks for a page of a session. Read off the line of orders, since
/// a long session takes a while; the page goes back under the order's id.
pub fn read_page(node: &Arc<Node>, order: pill_proto::wire::ReadSession) {
    let node = node.clone();
    tokio::spawn(async move {
        let (source, session, from, limit) = (order.source.clone(), order.session.clone(), order.from, order.limit);
        let reader = node.clone();
        let read = tokio::task::spawn_blocking(move || reader.sessions.read(&source, &session, from, limit))
            .await
            .unwrap_or_else(|err| Err(format!("the read stopped: {err}")));
        let page = match read {
            Ok((entries, next)) => SessionPage { id: order.id, source: order.source, session: order.session, from: order.from, entries, next, error: None },
            Err(why) => SessionPage { id: order.id, source: order.source, session: order.session, from: order.from, error: Some(why), ..SessionPage::default() },
        };
        node.link.send(NodeFrame::SessionPage(page));
    });
}

/// What the link has sent the hub of each source on this connection.
#[derive(Debug, Default)]
pub struct Sent {
    /// The version of each source's last row sent.
    rows: HashMap<String, u64>,
    /// A session whose entries are partly sent, for each source.
    parts: HashMap<String, Part>,
}

/// A session partly sent: the rest goes from `next`, of the entries read
/// when it was started, so its parts agree with each other.
#[derive(Debug)]
struct Part {
    id: String,
    version: u64,
    next: usize,
    prepared: Arc<Prepared>,
}

impl Sent {
    /// From the versions the hub said in its welcome it holds whole.
    pub fn held(held: impl IntoIterator<Item = (String, u64)>) -> Self {
        Self { rows: held.into_iter().collect(), parts: HashMap::new() }
    }

    /// Whether anything is still to be sent.
    pub fn wants(&self, sessions: &Sessions) -> bool {
        !self.parts.is_empty()
            || sessions.versions().into_iter().any(|(source, latest)| latest > self.rows.get(&source).copied().unwrap_or(0))
            || sessions.retry.lock().unwrap_or_else(std::sync::PoisonError::into_inner).values().any(|retry| retry.at <= std::time::Instant::now())
    }
}

impl Sessions {
    /// A session's entries, read and cut to fit, for the hub.
    fn prepare(&self, source: &str, id: &str) -> Result<Arc<Prepared>, String> {
        Ok(Arc::new(Prepared::of(&self.entries_of(source, id)?)))
    }

    /// Where a session's entries start going to the hub: on from those of
    /// the version last sent whole when the new ones begin with them (all of
    /// them, or all but the last, which may have been written to since), or
    /// else from the start.
    fn goes_on_from(&self, source: &str, id: &str, version: u64, prepared: &Prepared) -> (usize, Option<u64>) {
        let sent = self.sent_whole.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(&(source.to_owned(), id.to_owned())).copied();
        let Some(sent) = sent.filter(|sent| sent.version < version && sent.count <= prepared.len()) else {
            return (0, None);
        };
        if sent.count > 0 && prepared.prefix(sent.count) == sent.all {
            return (sent.count, Some(sent.version));
        }
        if sent.count > 1 && prepared.prefix(sent.count - 1) == sent.but_last {
            return (sent.count - 1, Some(sent.version));
        }
        (0, None)
    }

    /// What the hub says it holds whole: a session last sent whole at a
    /// version above it may never have reached the hub (the frame lost with
    /// the connection), so a newer version does not go on from it.
    pub fn welcomed(&self, held: &[pill_proto::wire::SourceHave]) {
        self.sent_whole.lock().unwrap_or_else(std::sync::PoisonError::into_inner).retain(|(source, _), sent| {
            held.iter().find(|have| &have.source == source).is_some_and(|have| sent.version <= have.version)
        });
    }

    /// A version of a session starts going to the hub: the hub's entries are
    /// no longer those of the version last sent whole, until it is all sent.
    fn sending(&self, source: &str, id: &str) {
        self.sent_whole.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&(source.to_owned(), id.to_owned()));
    }

    fn sent_whole(&self, source: &str, id: &str, version: u64, prepared: &Prepared) {
        let count = prepared.len();
        let whole = Whole { version, count, all: prepared.prefix(count), but_last: prepared.prefix(count.saturating_sub(1)), at: std::time::Instant::now() };
        self.sent_whole.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert((source.to_owned(), id.to_owned()), whole);
        self.retry.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&(source.to_owned(), id.to_owned()));
    }

    /// Whether a session was sent whole a moment ago: one being written to
    /// goes again at most every `RESEND_GAP`.
    fn sent_lately(&self, source: &str, id: &str) -> bool {
        self.sent_whole
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&(source.to_owned(), id.to_owned()))
            .is_some_and(|sent| sent.at.elapsed() < RESEND_GAP)
    }

    fn forget_sent(&self, source: &str, id: &str) {
        let key = (source.to_owned(), id.to_owned());
        self.sent_whole.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&key);
        self.retry.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&key);
    }

    /// A session could not be read whole: tried again after a while, twice
    /// as long each time.
    fn failed(&self, source: &str, id: &str) {
        // The hub drops what it held of it: nothing to go on from.
        self.sending(source, id);
        let mut retry = self.retry.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let tries = retry.get(&(source.to_owned(), id.to_owned())).map_or(0, |retry| retry.tries) + 1;
        let wait = RETRY_FIRST.saturating_mul(1 << (tries - 1).min(16)).min(RETRY_MOST);
        retry.insert((source.to_owned(), id.to_owned()), Retry { tries, at: std::time::Instant::now() + wait });
    }

    /// The hub asks again for sessions its node could not read whole before.
    pub fn retry_now(&self, retries: &[pill_proto::wire::SourceRetry]) {
        let mut retry = self.retry.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        for source in retries {
            for id in &source.sessions {
                let tries = retry.get(&(source.source.clone(), id.clone())).map_or(0, |retry| retry.tries);
                retry.insert((source.source.clone(), id.clone()), Retry { tries, at: std::time::Instant::now() });
            }
        }
        drop(retry);
        self.changed.notify_one();
    }

    /// Sessions of a source due to be read again.
    fn due(&self, source: &str) -> Vec<String> {
        let now = std::time::Instant::now();
        let mut due: Vec<String> = self
            .retry
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .filter(|((at, _), retry)| at == source && retry.at <= now)
            .map(|((_, id), _)| id.clone())
            .collect();
        due.sort();
        due
    }

    /// A session's version, while it is there.
    fn version_of(&self, source: &str, id: &str) -> Option<u64> {
        self.db()
            .query_row("SELECT version FROM rows WHERE source = ?1 AND id = ?2 AND path IS NOT NULL", params![source, id], |row| row.get::<_, i64>(0))
            .optional()
            .ok()
            .flatten()
            .map(|version| version as u64)
    }
}

/// Cut a part of a string to at most `most` bytes, saying it was cut.
fn cut_to(part: &mut String, most: usize) {
    if part.len() > most {
        let mut cut = most;
        while !part.is_char_boundary(cut) {
            cut -= 1;
        }
        part.truncate(cut);
        part.push_str("\n[cut]");
    }
}

/// Cut an entry to fit, so one entry never makes a frame too big: each long
/// part to `ENTRY_PART_MOST`, names to `NAME_MOST`, the files it names and
/// whatever else the line held to a little. One still over `ENTRY_MOST` goes
/// as a note that says so; the node still has it whole.
pub fn fit(mut entry: PastEntry) -> PastEntry {
    for part in [&mut entry.text, &mut entry.thinking, &mut entry.input, &mut entry.output, &mut entry.note].into_iter().flatten() {
        cut_to(part, ENTRY_PART_MOST);
    }
    for part in [&mut entry.action, &mut entry.tool, &mut entry.name].into_iter().flatten() {
        cut_to(part, NAME_MOST);
    }
    if entry.files.len() > FILES_MOST {
        entry.files.truncate(FILES_MOST);
    }
    for file in &mut entry.files {
        cut_to(file, NAME_MOST);
    }
    let rest = serde_json::to_vec(&entry.rest).map(|bytes| bytes.len()).unwrap_or(0);
    if rest > REST_MOST {
        entry.rest.clear();
        entry.rest.insert("pill_cut".into(), serde_json::Value::from(format!("[{rest} bytes of other fields left out]")));
    }
    let size = serde_json::to_vec(&entry).map(|bytes| bytes.len()).unwrap_or(0);
    if size > ENTRY_MOST {
        return PastEntry {
            from: entry.from,
            at: entry.at,
            note: Some(format!("[an entry of {size} bytes, too large to keep on the hub; it is whole in the session's file]")),
            ..PastEntry::default()
        };
    }
    entry
}

/// The entries of a prepared session from `from`, as many as `room` (in
/// bytes) takes and always one at least; and where the next part starts.
fn part_of(prepared: &Prepared, id: &str, version: u64, from: usize, base: Option<u64>, room: &mut usize) -> (SessionBody, usize) {
    let mut body = SessionBody { id: id.to_owned(), version, from: from as u64, base, ..SessionBody::default() };
    let mut at = from;
    while at < prepared.len() {
        let size = prepared.sizes[at];
        if !body.entries.is_empty() && size > *room {
            break;
        }
        *room = room.saturating_sub(size);
        body.entries.push(prepared.entries[at].clone());
        at += 1;
    }
    body.done = at >= prepared.len();
    (body, at)
}

/// What could not be read: the hub reads the session from the node when it
/// is opened, and it is tried again later.
fn unreadable(id: &str, version: u64, why: String) -> SessionBody {
    SessionBody { id: id.to_owned(), version, done: true, error: Some(why), ..SessionBody::default() }
}

/// For the link: the frames a hub that holds what `sent` says has not got,
/// for every source. Each row that is there goes with its session's
/// entries: a long session's in parts, in the frames after it, before any
/// later row of its source; a newer version that only adds entries with
/// those added. A session being written to goes at most every
/// `RESEND_GAP`, and one that could not be read is tried again later.
pub fn rows_for(sessions: &Sessions, sent: &mut Sent) -> anyhow::Result<Vec<SessionsFrame>> {
    let mut frames = Vec::new();
    let versions = sessions.versions();
    // A source no longer read: its part-sent session is not sent on.
    sent.parts.retain(|source, _| versions.iter().any(|(read, _)| read == source));
    for (source, latest) in versions {
        let mut rows = Vec::new();
        let mut bodies = Vec::new();
        let mut room = BODY_BYTES;
        // Sends a session's entries from `from`, keeping what is left for
        // the frames after. Whether it is all sent.
        let send = |sent: &mut Sent, bodies: &mut Vec<SessionBody>, room: &mut usize, id: &str, version: u64, prepared: Arc<Prepared>, from: usize, base: Option<u64>| {
            sessions.sending(&source, id);
            let (body, next) = part_of(&prepared, id, version, from, base, room);
            bodies.push(body);
            if next < prepared.len() {
                sent.parts.insert(source.clone(), Part { id: id.to_owned(), version, next, prepared });
                false
            } else {
                sessions.sent_whole(&source, id, version, &prepared);
                true
            }
        };
        if let Some(part) = sent.parts.remove(&source) {
            send(sent, &mut bodies, &mut room, &part.id, part.version, part.prepared.clone(), part.next, None);
        }
        let had = sent.rows.get(&source).copied().unwrap_or(0);
        if !sent.parts.contains_key(&source) && room > 0 && latest > had {
            let after = sessions.rows_after(&source, had, ROWS_AT_ONCE)?;
            if after.is_empty() {
                sent.rows.insert(source.clone(), latest);
            }
            for row in after {
                if room == 0 || (!row.removed && sessions.sent_lately(&source, &row.id)) {
                    break;
                }
                sent.rows.insert(source.clone(), row.version);
                room = room.saturating_sub(row.title.len() + row.first.len() + row.path.len() + 256);
                if row.removed {
                    sessions.forget_sent(&source, &row.id);
                    rows.push(row);
                    continue;
                }
                let (id, version) = (row.id.clone(), row.version);
                rows.push(row);
                match sessions.prepare(&source, &id) {
                    Ok(prepared) => {
                        let (from, base) = sessions.goes_on_from(&source, &id, version, &prepared);
                        if !send(sent, &mut bodies, &mut room, &id, version, prepared, from, base) {
                            break;
                        }
                    }
                    Err(why) => {
                        sessions.failed(&source, &id);
                        bodies.push(unreadable(&id, version, why));
                    }
                }
            }
        }
        // Sessions that could not be read before, once they are due.
        if !sent.parts.contains_key(&source) && room > 0 {
            for id in sessions.due(&source) {
                if room == 0 {
                    break;
                }
                let Some(version) = sessions.version_of(&source, &id) else {
                    sessions.forget_sent(&source, &id);
                    continue;
                };
                match sessions.prepare(&source, &id) {
                    Ok(prepared) => {
                        if !send(sent, &mut bodies, &mut room, &id, version, prepared, 0, None) {
                            break;
                        }
                    }
                    Err(why) => {
                        sessions.failed(&source, &id);
                        bodies.push(unreadable(&id, version, why));
                    }
                }
            }
        }
        if !rows.is_empty() || !bodies.is_empty() {
            frames.push(SessionsFrame { source, rows, bodies: Some(bodies) });
        }
    }
    Ok(frames)
}

/// For the link: sends the hub the rows of past sessions it has not got, off
/// the line the rest goes on, so a long read never holds up a heartbeat or
/// a turn's pieces. Reads again when the index changes, and every moment
/// for what waits (a session being written to, one to try again).
pub async fn send_rows(node: Arc<Node>, mut sent: Sent, out: tokio::sync::mpsc::Sender<NodeFrame>) {
    loop {
        if sent.wants(&node.sessions) {
            let reader = node.clone();
            let mut taken = std::mem::take(&mut sent);
            let Ok((frames, back)) = tokio::task::spawn_blocking(move || {
                let frames = rows_for(&reader.sessions, &mut taken);
                (frames, taken)
            })
            .await
            else {
                return;
            };
            sent = back;
            match frames {
                Ok(frames) if !frames.is_empty() => {
                    for frame in frames {
                        if out.send(NodeFrame::Sessions(frame)).await.is_err() {
                            return;
                        }
                    }
                    continue;
                }
                Ok(_) => {}
                Err(err) => tracing::warn!(error = %err, "rows of past sessions could not be read for the hub"),
            }
        }
        tokio::select! {
            _ = node.sessions.changed.notified() => {}
            _ = tokio::time::sleep(LOOK_AGAIN) => {}
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A held source's reason names the app macOS asks about, twice over: in
    /// its prompt and in System Settings; off macOS, neither.
    #[test]
    fn a_held_sources_reason_names_the_app_the_node_runs_in() {
        let root = Path::new("/Users/me/.claude/projects");
        for host in ["Pill", "Pill Node"] {
            let why = waiting_reason_for(host, root, true);
            assert!(why.contains(&format!("asking whether {host} may read it")) && why.contains(&format!("give {host} Full Disk Access")) && !why.contains("pill-node"), "{why}");
        }
        assert_eq!(waiting_reason(root, true), waiting_reason_for("Pill Node", root, true), "a test runs in no app");
        assert_eq!(waiting_reason_for("Pill", root, false), "reading the folder /Users/me/.claude/projects waits on this machine");
    }

    /// Two words of a source within one millisecond (a small folder read
    /// again) are told apart by when they were said; the same word again is
    /// not sent; and one no longer read is said nothing of.
    #[test]
    fn each_word_of_a_source_is_later_than_the_last_and_none_outlives_it() {
        let dir = std::env::temp_dir().join(format!("pill-source-words-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let sessions = Sessions::open(&dir).unwrap();
        let link = crate::link::Link::new();
        let word = |source: &str, state: SourceState, at: i64| SourceStateFrame {
            source: source.into(),
            state,
            reason: None,
            found: 3,
            sessions: 3,
            skipped: 0,
            skipped_why: None,
            unreadable: 0,
            unreadable_why: None,
            version: 3,
            at,
        };
        let sent = || link.take_source_states(false).into_iter().map(|frame| (frame.state, frame.at)).collect::<Vec<_>>();
        sessions.say(&link, word("s", SourceState::Indexing, 100));
        assert_eq!(sent(), [(SourceState::Indexing, 100)]);
        sessions.say(&link, word("s", SourceState::Ready, 100));
        assert_eq!(sent(), [(SourceState::Ready, 101)], "the same millisecond");
        sessions.say(&link, word("s", SourceState::Indexing, 50));
        assert_eq!(sent(), [(SourceState::Indexing, 102)], "the clock set back");
        sessions.say(&link, word("s", SourceState::Ready, 200));
        assert_eq!(sent(), [(SourceState::Ready, 200)]);
        sessions.say(&link, word("s", SourceState::Ready, 300));
        assert_eq!(sent(), [], "said already");
        sessions.say(&link, word("s", SourceState::Indexing, 250));
        assert_eq!(sent(), [(SourceState::Indexing, 250)], "after the last one sent, not the one that was not");
        sessions.say(&link, word("other", SourceState::Ready, 100));
        assert_eq!(sent(), [(SourceState::Ready, 100)], "each source by itself");

        sessions.say(&link, word("s", SourceState::Indexing, 400));
        sessions.remove_source(&link, "s").unwrap();
        assert_eq!(sent(), [], "not sent once it is no longer read");
        let again: Vec<String> = link.take_source_states(true).into_iter().map(|frame| frame.source).collect();
        assert_eq!(again, ["other"], "nor on the next connection");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A source's folder macOS held is looked at again as soon as the held
    /// read returns (the person allowed it), not only after its whole wait;
    /// with nothing held, the whole wait.
    #[tokio::test]
    async fn a_held_folder_is_looked_at_again_once_its_read_returns() {
        let gate = std::sync::Arc::new(std::sync::Barrier::new(2));
        let g = gate.clone();
        let held = crate::fs_probe::probe_bounded_async("/Volumes/Held-for-look-again", Duration::from_millis(10), move || {
            g.wait();
        })
        .await
        .unwrap_err();
        let pending = held.pending.clone();
        let opener = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            gate.wait();
        });
        let began = std::time::Instant::now();
        look_again(Duration::from_secs(30), pending).await;
        assert!(began.elapsed() < Duration::from_secs(10), "looked at again once the read returned");
        opener.join().unwrap();
        let began = tokio::time::Instant::now();
        look_again(Duration::from_millis(30), None).await;
        assert!(began.elapsed() >= Duration::from_millis(30));
    }

    /// A source's stores looked at, not watched: read at the start, again
    /// when a store's stamp changes or a resume is told, not while nothing
    /// changes, and the loop ends once the folder is gone.
    #[tokio::test(start_paused = true)]
    async fn stores_are_read_when_they_change_and_left_when_the_folder_goes() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let root = std::env::temp_dir().join(format!("pill-look-at-stores-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("profiles/work")).unwrap();
        std::fs::write(root.join("state.db"), b"one").unwrap();
        std::fs::write(root.join("profiles/work/state.db"), b"two").unwrap();
        let reads = Arc::new(AtomicUsize::new(0));
        let resume = Arc::new(tokio::sync::Notify::new());
        let every = Duration::from_secs(2);
        let looking = {
            let (root, reads, resume) = (root.clone(), reads.clone(), resume.clone());
            tokio::spawn(async move {
                let stamp = || crate::usage::stores_stamp(crate::usage::Extract::Hermes, &root);
                let read = || {
                    reads.fetch_add(1, Ordering::SeqCst);
                    std::future::ready(())
                };
                look_at_stores(&root, every, &resume, stamp, read).await;
            })
        };
        let after = |n: u32| tokio::time::sleep(every * n + Duration::from_millis(10));
        after(3).await;
        assert_eq!(reads.load(Ordering::SeqCst), 1, "read at the start, then quiet while nothing changes");
        std::fs::write(root.join("profiles/work/state.db-wal"), b"x").unwrap();
        after(1).await;
        assert_eq!(reads.load(Ordering::SeqCst), 2, "a profile's log written");
        after(3).await;
        assert_eq!(reads.load(Ordering::SeqCst), 2);
        std::fs::write(root.join("notes.txt"), b"x").unwrap();
        std::fs::create_dir_all(root.join("hermes-agent")).unwrap();
        std::fs::write(root.join("hermes-agent/state.db"), b"x").unwrap();
        after(2).await;
        assert_eq!(reads.load(Ordering::SeqCst), 2, "nothing but its stores");
        resume.notify_one();
        tokio::task::yield_now().await;
        after(0).await;
        assert_eq!(reads.load(Ordering::SeqCst), 3, "told to resume");
        std::fs::remove_dir_all(&root).unwrap();
        after(1).await;
        assert!(looking.is_finished(), "the folder gone, the loop ends");
        assert_eq!(reads.load(Ordering::SeqCst), 3);
    }
    use serde_json::Value;

    /// A look at a whole source that found nothing changed (the fallback
    /// poll, a watch that dropped events) walks the folder once, for the
    /// index: the usage walk of the whole history is not run again beside it
    /// (on macOS it ran every 2 s over 80,000 files). A look that found a
    /// change reads it, and the floor reads it at most every
    /// `FULL_USAGE_EVERY` whatever the index says.
    #[test]
    fn a_look_that_finds_nothing_changed_does_not_read_all_the_usage_again() {
        let read = std::time::Instant::now();
        for later in [Duration::ZERO, Duration::from_secs(2), Duration::from_secs(60), FULL_USAGE_EVERY - Duration::from_secs(1)] {
            assert!(!full_usage_due(0, read, read + later), "{later:?} on");
        }
        assert!(full_usage_due(1, read, read), "a change is read at once");
        assert!(full_usage_due(0, read, read + FULL_USAGE_EVERY), "the floor");
        assert!(!full_usage_due(0, read + Duration::from_secs(5), read), "a clock read out of order is no panic, and not due");
        assert!(GATHER >= Duration::from_millis(200) && GATHER <= Duration::from_millis(500), "a burst of appends is read once, and soon");
    }

    /// A batch that looked at the whole folder (a rescan, a folder removed,
    /// a watch error) still reads the usage of the files it named when the
    /// whole folder's is not due: a subagent's transcript is in no session
    /// row, so an index that found nothing changed says nothing of it.
    #[test]
    fn a_whole_look_still_reads_the_usage_of_the_files_its_batch_named() {
        let read = std::time::Instant::now();
        let soon = read + Duration::from_secs(2);
        let subagent = PathBuf::from("/s/-w/abc/subagents/agent-1.jsonl");
        assert_eq!(usage_after_whole_look(Some(0), vec![subagent.clone()], read, soon), UsageAfter::Named(vec![subagent.clone()]));
        assert_eq!(usage_after_whole_look(Some(0), Vec::new(), read, soon), UsageAfter::Nothing);
        assert_eq!(usage_after_whole_look(None, vec![subagent.clone()], read, soon), UsageAfter::Named(vec![subagent.clone()]), "a failed look still reads what was named");
        assert_eq!(usage_after_whole_look(Some(3), vec![subagent.clone()], read, soon), UsageAfter::Whole, "the whole reading covers the named files");
        assert_eq!(usage_after_whole_look(Some(0), vec![subagent], read, read + FULL_USAGE_EVERY), UsageAfter::Whole);
    }

    /// A folder renamed or moved out of a source is named alone by FSEvents
    /// and Windows, not its files: the files the index has under it leave
    /// the index, and nothing else does (not a folder whose name only starts
    /// the same, nor anything for a name that was never there).
    #[test]
    fn a_folder_moved_away_takes_its_files_out_of_the_index() {
        let dir = scratch("moved-away");
        let data = dir.join("data");
        std::fs::create_dir_all(&data).unwrap();
        let root = dir.join("sessions");
        for (folder, name) in [("proj", "a"), ("proj/deep", "b"), ("proj-other", "c"), ("kept", "d")] {
            std::fs::create_dir_all(root.join(folder)).unwrap();
            std::fs::write(root.join(folder).join(format!("{name}.session.jsonl")), "{}\n").unwrap();
        }
        let sessions = Sessions::open(&data).unwrap();
        let source = root.to_string_lossy().into_owned();
        index_all(&sessions, &source, Kind::Open, &root).unwrap();
        let indexed = |sessions: &Sessions| {
            let mut paths: Vec<String> = sessions.known(&source).unwrap().into_keys().collect();
            paths.sort();
            paths
        };
        assert_eq!(indexed(&sessions), ["kept/d.session.jsonl", "proj-other/c.session.jsonl", "proj/a.session.jsonl", "proj/deep/b.session.jsonl"]);

        std::fs::rename(root.join("proj"), dir.join("elsewhere")).unwrap();
        index_files(&sessions, &source, Kind::Open, &root, HashSet::from([root.join("proj")])).unwrap();
        assert_eq!(indexed(&sessions), ["kept/d.session.jsonl", "proj-other/c.session.jsonl"], "the moved folder's files are gone, its neighbour's kept");

        // Names that were never there (an editor's temporary file renamed
        // away) take nothing out.
        index_files(&sessions, &source, Kind::Open, &root, HashSet::from([root.join("kept.tmp"), root.join("kep"), root.join("proj-other/c.session.jsonl.swp")])).unwrap();
        assert_eq!(indexed(&sessions), ["kept/d.session.jsonl", "proj-other/c.session.jsonl"]);

        // A file renamed away is still taken out alone.
        std::fs::remove_file(root.join("kept/d.session.jsonl")).unwrap();
        index_files(&sessions, &source, Kind::Open, &root, HashSet::from([root.join("kept/d.session.jsonl")])).unwrap();
        assert_eq!(indexed(&sessions), ["proj-other/c.session.jsonl"]);
        drop(sessions);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A folder a look offered besides the harness's own, followed by its
    /// watch: a file named there is held to the rules it was counted by, and
    /// one the harness's own folder gets too leaves it.
    #[test]
    fn a_batch_in_an_offered_folder_keeps_to_the_rules_it_was_counted_by() {
        let dir = scratch("extra-batch");
        crate::harness_tools::TEST_REAL_HOME.with(|home| *home.borrow_mut() = Some(dir.clone()));
        let sessions = Sessions::open(&dir).unwrap();
        let shape: SessionShape = serde_json::from_value(serde_json::json!({
            "folder": "~/own", "files": "*/{id}.jsonl", "lines": [{ "when": { "/type": "user" }, "entry": { "from": "person", "text": "/text" } }]
        }))
        .unwrap();
        sessions.set_shapes(&[pill_proto::wire::HarnessSettings { harness: "claude-code".into(), sessions: Some(shape.clone()), ..Default::default() }]);
        let (source, root) = ("~/other", dir.join("other"));
        let id = |n: usize| format!("0199a213-81a0-7800-8aa0-{n:012}");
        let put = |folder: &str, name: &str| {
            let at = dir.join(folder).join("-work").join(format!("{name}.jsonl"));
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::write(&at, "{\"type\":\"user\",\"text\":\"hello\"}\n").unwrap();
            at
        };
        std::fs::create_dir_all(&root).unwrap();
        assert!(sessions.takes_extra_rules(&root).unwrap());
        sessions.offered(&root).unwrap();
        sessions.add_source(source, &SourceFormat::Harness { harness: "claude-code".into() }).unwrap();
        assert!(sessions.takes_extra_rules(&root).unwrap(), "a source, and offered before it was one");
        let index = |paths: &[&PathBuf]| index_files(&sessions, source, Kind::Shape(&shape), &root, paths.iter().map(|path| (*path).clone()).collect()).unwrap();
        let ids = || -> Vec<String> { sessions.rows_after(source, 0, 10).unwrap().into_iter().filter(|row| !row.removed).map(|row| row.id).collect() };
        put("own", &id(1));
        let (both, alone, named) = (put("other", &id(1)), put("other", &id(2)), put("other", "agent-3"));
        index(&[&both, &alone, &named]);
        assert_eq!(ids(), [id(2)], "not one the harness has, nor one named as no session of its");
        put("own", &id(2));
        index(&[&alone]);
        assert!(ids().is_empty(), "the harness has it now");
        // The harness's own folder is read as ever.
        assert_eq!(sessions.index_now("~/own", &SourceFormat::Harness { harness: "claude-code".into() }).unwrap(), 2);
        crate::harness_tools::TEST_REAL_HOME.with(|home| *home.borrow_mut() = None);
        drop(sessions);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A session in an offered folder that is a link keeps its row while what
    /// it leads to cannot be read, by a whole look and by a batch, and is
    /// counted unreadable. Gone for good, or led where macOS would ask, it
    /// leaves. The read fails as "not a directory", which holds for root too,
    /// as a refusal does not.
    #[cfg(unix)]
    #[test]
    fn a_linked_file_in_an_offered_folder_is_kept_while_its_target_cannot_be_read() {
        use std::os::unix::fs::symlink;
        let dir = scratch("extra-link");
        crate::harness_tools::TEST_REAL_HOME.with(|home| *home.borrow_mut() = Some(dir.clone()));
        let sessions = Sessions::open(&dir).unwrap();
        let shape: SessionShape = serde_json::from_value(serde_json::json!({
            "folder": "~/own", "files": "*/{id}.jsonl", "lines": [{ "when": { "/type": "user" }, "entry": { "from": "person", "text": "/text" } }]
        }))
        .unwrap();
        sessions.set_shapes(&[pill_proto::wire::HarnessSettings { harness: "claude-code".into(), sessions: Some(shape.clone()), ..Default::default() }]);
        let (source, root) = ("~/other", dir.join("other"));
        let (disk, away) = (dir.join("disk"), dir.join("disk-away"));
        let line = "{\"type\":\"user\",\"text\":\"hello\"}\n";
        let id = "0199a213-81a0-7800-8aa0-000000000001";
        let (link, relative) = (root.join("-work").join(format!("{id}.jsonl")), format!("-work/{id}.jsonl"));
        std::fs::create_dir_all(link.parent().unwrap()).unwrap();
        std::fs::create_dir_all(&disk).unwrap();
        std::fs::write(disk.join("a.jsonl"), line).unwrap();
        symlink(disk.join("a.jsonl"), &link).unwrap();
        sessions.offered(&root).unwrap();
        sessions.add_source(source, &SourceFormat::Harness { harness: "claude-code".into() }).unwrap();
        let kind = Kind::Shape(&shape);
        let whole = || index_all(&sessions, source, kind, &root).map(|did| (did.found, did.changed, did.unreadable)).unwrap();
        let batch = || index_files(&sessions, source, kind, &root, HashSet::from([link.clone()])).unwrap();
        let has = || sessions.known(source).unwrap().contains_key(&relative);
        assert_eq!(whole(), (1, 1, 0));

        // What it leads to cannot be read: neither look takes it as gone.
        std::fs::rename(&disk, &away).unwrap();
        std::fs::write(&disk, "").unwrap();
        assert_ne!(std::fs::metadata(&link).unwrap_err().kind(), std::io::ErrorKind::NotFound);
        assert_eq!(batch(), 0);
        assert!(has(), "a batch keeps it");
        assert_eq!(whole(), (0, 0, 1));
        assert!(has(), "a whole look keeps it");

        // Read again: as it was, nothing read anew.
        std::fs::remove_file(&disk).unwrap();
        std::fs::rename(&away, &disk).unwrap();
        assert_eq!((batch(), whole()), (0, (1, 0, 0)));

        // Its target gone for good: so is its row.
        std::fs::remove_file(disk.join("a.jsonl")).unwrap();
        assert_eq!(batch(), 1);
        assert!(!has(), "a dangling link leaves");
        std::fs::write(disk.join("a.jsonl"), line).unwrap();
        assert_eq!(whole(), (1, 1, 0));
        std::fs::remove_file(disk.join("a.jsonl")).unwrap();
        assert_eq!(whole(), (0, 1, 0));
        assert!(!has(), "by a whole look too");

        // Led where macOS would ask: left out, as ever.
        std::fs::write(disk.join("a.jsonl"), line).unwrap();
        assert_eq!(whole(), (1, 1, 0));
        std::fs::create_dir_all(dir.join("Documents")).unwrap();
        std::fs::write(dir.join("Documents/a.jsonl"), line).unwrap();
        std::fs::remove_file(&link).unwrap();
        symlink(dir.join("Documents/a.jsonl"), &link).unwrap();
        assert_eq!(whole(), (0, 1, 0));
        assert!(!has(), "a guarded target is not followed");
        crate::harness_tools::TEST_REAL_HOME.with(|home| *home.borrow_mut() = None);
        drop(sessions);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A transcript a batch names in an offered folder has its usage read only
    /// where the guard lets it be reached: not through a link into a folder
    /// macOS asks about, be it the file or a folder on the way, nor one that
    /// cannot be read now. A subagent's, which is no session, is read, and any
    /// other source's links are followed as they always were.
    #[cfg(unix)]
    #[test]
    fn usage_named_in_an_offered_folder_is_read_through_no_guarded_link() {
        use std::os::unix::fs::symlink;
        let dir = scratch("extra-usage");
        crate::harness_tools::TEST_REAL_HOME.with(|home| *home.borrow_mut() = Some(dir.clone()));
        let sessions = Sessions::open(&dir).unwrap();
        let shape: SessionShape = serde_json::from_value(serde_json::json!({
            "folder": "~/own", "files": "*/{id}.jsonl", "lines": [{ "when": { "/type": "user" }, "entry": { "from": "person", "text": "/text" } }]
        }))
        .unwrap();
        sessions.set_shapes(&[pill_proto::wire::HarnessSettings { harness: "claude-code".into(), sessions: Some(shape), ..Default::default() }]);
        let put = |path: &str| {
            let at = dir.join(path);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            let line = serde_json::json!({
                "type": "assistant", "timestamp": "2026-11-17T10:00:00.000Z", "sessionId": path, "cwd": "/w/pill",
                "message": { "id": path, "model": "claude-opus-5-5", "usage": { "input_tokens": 10, "output_tokens": 5 } }
            });
            std::fs::write(&at, format!("{line}\n")).unwrap();
            at
        };
        let link = |target: &Path, path: &str| {
            let at = dir.join(path);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            symlink(target, &at).unwrap();
            at
        };
        for (source, offered) in [("~/other", true), ("~/always", false)] {
            if offered {
                sessions.offered(&dir.join("other")).unwrap();
            }
            sessions.add_source(source, &SourceFormat::Harness { harness: "claude-code".into() }).unwrap();
        }
        // The files read, by the cursor each leaves.
        let read = |source: &str, paths: &[PathBuf]| -> Vec<PathBuf> {
            import_usage(&sessions, source, &expand(source), Some(paths));
            let db = sessions.db();
            let mut statement = db.prepare("SELECT path FROM usage_cursor").unwrap();
            let mut read: Vec<PathBuf> = statement.query_map([], |row| row.get::<_, String>(0)).unwrap().map(|path| path.unwrap().into()).collect();
            db.execute("DELETE FROM usage_cursor", []).unwrap();
            read.sort();
            read
        };

        let plain = put("other/-work/plain.jsonl");
        let subagent = put("other/-work/plain/subagents/agent-1.jsonl");
        let open = link(&put("disk/open.jsonl"), "other/-work/open.jsonl");
        let guarded = link(&put("Documents/a.jsonl"), "other/-work/guarded.jsonl");
        put("Documents/claude/b.jsonl");
        link(&dir.join("Documents/claude"), "other/-linked");
        let behind = dir.join("other/-linked/b.jsonl");
        put("flat");
        let unread = link(&dir.join("flat/c.jsonl"), "other/-work/unread.jsonl");
        assert!(std::fs::metadata(&guarded).is_ok() && std::fs::metadata(&behind).is_ok(), "both open, were they followed");
        let named = [plain.clone(), subagent.clone(), open.clone(), guarded, behind, unread];
        let mut expected = vec![open, plain, subagent];
        expected.sort();
        assert_eq!(read("~/other", &named), expected);

        let followed = link(&dir.join("Documents/a.jsonl"), "always/-work/guarded.jsonl");
        assert_eq!(read("~/always", std::slice::from_ref(&followed)), [followed], "the person's own source is read as ever");
        crate::harness_tools::TEST_REAL_HOME.with(|home| *home.borrow_mut() = None);
        drop(sessions);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The harness's own copy of a session is a link that cannot be read for
    /// a while: its own folder keeps that row, so another's copy is not read
    /// beside it, nor let go of if it was. A link that goes round for good is
    /// no copy, and holds nothing back.
    #[cfg(unix)]
    #[test]
    fn an_own_copy_that_cannot_be_read_now_is_not_imported_twice() {
        use std::os::unix::fs::symlink;
        let dir = scratch("extra-own-link");
        crate::harness_tools::TEST_REAL_HOME.with(|home| *home.borrow_mut() = Some(dir.clone()));
        let sessions = Sessions::open(&dir).unwrap();
        let shape: SessionShape = serde_json::from_value(serde_json::json!({
            "folder": "~/own", "files": "*/{id}.jsonl", "lines": [{ "when": { "/type": "user" }, "entry": { "from": "person", "text": "/text" } }]
        }))
        .unwrap();
        sessions.set_shapes(&[pill_proto::wire::HarnessSettings { harness: "claude-code".into(), sessions: Some(shape.clone()), ..Default::default() }]);
        let line = "{\"type\":\"user\",\"text\":\"hello\"}\n";
        let name = "-work/0199a213-81a0-7800-8aa0-000000000001.jsonl";
        let (own, other, disk, away) = (dir.join("own"), dir.join("other"), dir.join("disk"), dir.join("disk-away"));
        for folder in [own.join("-work"), other.join("-work"), disk.clone()] {
            std::fs::create_dir_all(folder).unwrap();
        }
        std::fs::write(disk.join("a.jsonl"), line).unwrap();
        std::fs::write(other.join(name), line).unwrap();
        symlink(disk.join("a.jsonl"), own.join(name)).unwrap();
        sessions.offered(&other).unwrap();
        for source in ["~/own", "~/other"] {
            sessions.add_source(source, &SourceFormat::Harness { harness: "claude-code".into() }).unwrap();
        }
        let whole = |source: &str| index_all(&sessions, source, Kind::Shape(&shape), &expand(source)).map(|did| (did.found, did.changed, did.unreadable)).unwrap();
        let has = |source: &str| sessions.known(source).unwrap().contains_key(name);
        assert_eq!((whole("~/own"), whole("~/other")), ((1, 1, 0), (0, 0, 0)));

        // What its own leads to cannot be read for a while.
        let shut = || {
            std::fs::rename(&disk, &away).unwrap();
            std::fs::write(&disk, "").unwrap();
        };
        let open = || {
            std::fs::remove_file(&disk).unwrap();
            std::fs::rename(&away, &disk).unwrap();
        };
        shut();
        assert_eq!((whole("~/own"), whole("~/other")), ((0, 0, 1), (0, 0, 1)));
        assert!(has("~/own") && !has("~/other"), "listed once");
        open();
        assert_eq!((whole("~/own"), whole("~/other")), ((1, 0, 0), (0, 0, 0)));

        // Its own goes round: the other's is the one there is, and stays so
        // while its own is a link that cannot be read.
        std::fs::remove_file(own.join(name)).unwrap();
        symlink(own.join(name), own.join(name)).unwrap();
        assert_eq!(whole("~/other"), (1, 1, 0));
        std::fs::remove_file(own.join(name)).unwrap();
        symlink(disk.join("a.jsonl"), own.join(name)).unwrap();
        shut();
        assert_eq!(whole("~/other"), (0, 0, 1));
        assert!(has("~/other"), "not let go of");
        open();

        // A link in the offered folder that goes round is out, not unread.
        std::fs::remove_file(own.join(name)).unwrap();
        std::fs::remove_file(other.join(name)).unwrap();
        symlink(other.join(name), other.join(name)).unwrap();
        assert_eq!(whole("~/other"), (0, 1, 0));
        assert!(!has("~/other"));
        crate::harness_tools::TEST_REAL_HOME.with(|home| *home.borrow_mut() = None);
        drop(sessions);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A look at the whole folder that changes no row still tells the hub
    /// when what could not be read in it changed, and says nothing when it
    /// did not. A batch of named files that changes none says nothing.
    #[cfg(unix)]
    #[test]
    fn a_whole_look_that_changes_no_row_still_says_what_could_not_be_read() {
        let dir = scratch("unreadable-said");
        let data = dir.join("data");
        let root = dir.join("sessions");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::create_dir_all(root.join("p")).unwrap();
        std::fs::write(root.join("p/a.session.jsonl"), "{}\n").unwrap();
        let sessions = Sessions::open(&data).unwrap();
        let source = root.to_string_lossy().into_owned();
        let link = crate::link::Link::new();
        let mut last_full = std::time::Instant::now();
        let mut read = |everything: bool| {
            let batch = Batch { everything, ..Batch::default() };
            let changed = read_batch(&sessions, &source, Kind::Open, &root, batch, &mut last_full, &|_| {}).unwrap();
            sessions.batch_done(&link, &source, changed, everything);
            (changed, link.take_source_states(false).into_iter().map(|frame| (frame.found, frame.unreadable)).collect::<Vec<_>>())
        };
        assert_eq!(read(true), (1, vec![(1, 0)]));
        assert_eq!(read(true), (0, vec![]), "nothing new to say");

        // A session whose link leads through a file: not there to read.
        std::fs::write(dir.join("flat"), "").unwrap();
        std::os::unix::fs::symlink(dir.join("flat/b.jsonl"), root.join("p/b.session.jsonl")).unwrap();
        assert_eq!(read(false), (0, vec![]), "named files say nothing of the whole");
        assert_eq!(read(true), (0, vec![(1, 1)]), "one more unreadable");
        assert_eq!(read(true), (0, vec![]));
        std::fs::remove_file(root.join("p/b.session.jsonl")).unwrap();
        assert_eq!(read(true), (0, vec![(1, 0)]), "and one less");
        drop(sessions);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `known_under` reads `[folder/, folder0)` off the index: siblings whose
    /// names only start the same (`proj0/`, `proj_x/`, `proj-other/`, a file
    /// `proj0.session.jsonl`) sort outside it, so they never go with it.
    #[test]
    fn known_under_takes_the_folder_alone_not_its_siblings() {
        let dir = scratch("known-under");
        let data = dir.join("data");
        std::fs::create_dir_all(&data).unwrap();
        let root = dir.join("sessions");
        for (folder, name) in [("proj", "a"), ("proj/deep", "b"), ("proj0", "c"), ("proj_x", "d"), ("proj-other", "e"), ("", "proj0")] {
            std::fs::create_dir_all(root.join(folder)).unwrap();
            std::fs::write(root.join(folder).join(format!("{name}.session.jsonl")), "{}\n").unwrap();
        }
        let sessions = Sessions::open(&data).unwrap();
        let source = root.to_string_lossy().into_owned();
        index_all(&sessions, &source, Kind::Open, &root).unwrap();
        let under = |folder: &str| {
            let mut paths = sessions.known_under(&source, folder).unwrap();
            paths.sort();
            paths
        };
        assert_eq!(under("proj"), ["proj/a.session.jsonl", "proj/deep/b.session.jsonl"]);
        assert_eq!(under("proj0"), ["proj0/c.session.jsonl"]);
        assert_eq!(under("proj_x"), ["proj_x/d.session.jsonl"]);
        assert_eq!(under("proj/deep"), ["proj/deep/b.session.jsonl"]);
        assert!(under("pro").is_empty(), "a name's start is no folder");
        drop(sessions);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Only "not found" makes a named path gone: a lookup that was refused
    /// (`EACCES`/`EPERM`, or anything else) keeps what the index has under it.
    #[test]
    fn only_not_found_makes_a_named_path_gone() {
        use std::io::{Error, ErrorKind};
        let dir = scratch("is-gone");
        assert!(!is_gone(&dir, std::fs::symlink_metadata(&dir)), "a folder that is there");
        assert!(is_gone(&dir.join("never"), std::fs::symlink_metadata(dir.join("never"))), "a name that is not there");
        assert!(is_gone(&dir, Err(Error::from(ErrorKind::NotFound))));
        assert!(!is_gone(&dir, Err(Error::from(ErrorKind::PermissionDenied))), "a refused look is not gone");
        assert!(!is_gone(&dir, Err(Error::from_raw_os_error(1))), "EPERM");
        assert!(!is_gone(&dir, Err(Error::from_raw_os_error(13))), "EACCES");
        assert!(!is_gone(&dir, Err(Error::from(ErrorKind::Interrupted))));
        #[cfg(unix)]
        {
            let link = dir.join("dangling");
            std::os::unix::fs::symlink(dir.join("nowhere"), &link).unwrap();
            assert!(!is_gone(&link, std::fs::symlink_metadata(&link)), "a dangling link is still there");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A session file the index has and the scan no longer finds is gone
    /// when nothing is there or something else is (a folder), and kept when
    /// the look at it was refused (`EACCES`/`EPERM`, a macOS privacy
    /// refusal): its row stays, as the rows under a refused folder do.
    #[test]
    fn a_known_file_whose_look_is_refused_is_kept() {
        use std::io::{Error, ErrorKind};
        let dir = scratch("known-file-gone");
        let gone = dir.join("gone.session.jsonl");
        assert!(known_file_gone(&gone, std::fs::metadata(&gone)), "nothing there");
        let folder = dir.join("now-a-folder.session.jsonl");
        std::fs::create_dir_all(&folder).unwrap();
        assert!(known_file_gone(&folder, std::fs::metadata(&folder)), "a folder where the file was");
        assert!(known_file_gone(&gone, Err(Error::from(ErrorKind::NotFound))));
        assert!(!known_file_gone(&gone, Err(Error::from_raw_os_error(1))), "EPERM keeps it");
        assert!(!known_file_gone(&gone, Err(Error::from_raw_os_error(13))), "EACCES keeps it");
        assert!(!known_file_gone(&gone, Err(Error::from(ErrorKind::PermissionDenied))));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The whole look keeps what [`index_files`] keeps: a session file the
    /// folder lists whose own look is refused (a symlink into a folder that
    /// does not open) is counted unreadable by its path, and its row stays.
    /// Once its target is gone for good (a dangling link), so is its row.
    #[cfg(unix)]
    #[test]
    fn a_whole_look_keeps_a_known_file_whose_look_is_refused() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("refused-file");
        let data = dir.join("data");
        std::fs::create_dir_all(&data).unwrap();
        let locked = dir.join("elsewhere/locked");
        std::fs::create_dir_all(&locked).unwrap();
        std::fs::write(locked.join("a.session.jsonl"), "{}\n").unwrap();
        let root = dir.join("sessions");
        std::fs::create_dir_all(root.join("p")).unwrap();
        std::os::unix::fs::symlink(locked.join("a.session.jsonl"), root.join("p/a.session.jsonl")).unwrap();
        std::fs::write(root.join("p/b.session.jsonl"), "{}\n").unwrap();
        let sessions = Sessions::open(&data).unwrap();
        let source = root.to_string_lossy().into_owned();
        assert_eq!(index_all(&sessions, &source, Kind::Open, &root).unwrap().found, 2);
        let shut = |mode: u32| std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(mode)).unwrap();
        shut(0o000);
        if std::fs::metadata(root.join("p/a.session.jsonl")).is_ok() {
            // Run as root, nothing is refused: there is nothing to see here.
            shut(0o755);
            let _ = std::fs::remove_dir_all(dir);
            return;
        }
        let walked = walk(Kind::Open, &root, &HashSet::new()).unwrap();
        assert_eq!(walked.found.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), ["p/b.session.jsonl"]);
        assert_eq!(walked.unreadable.iter().map(|(path, _)| path.as_str()).collect::<Vec<_>>(), ["p/a.session.jsonl"]);
        let indexed = index_all(&sessions, &source, Kind::Open, &root).unwrap();
        assert_eq!((indexed.found, indexed.changed, indexed.unreadable), (1, 0, 1));
        assert!(sessions.known(&source).unwrap().contains_key("p/a.session.jsonl"), "refused, not gone: its row stays");
        let (count, _) = sessions.unreadable.lock().unwrap().get(&source).cloned().unwrap();
        assert_eq!(count, 1);
        // Its target gone for good: the link dangles (`NotFound`), and the
        // row goes.
        shut(0o755);
        std::fs::remove_file(locked.join("a.session.jsonl")).unwrap();
        let indexed = index_all(&sessions, &source, Kind::Open, &root).unwrap();
        assert_eq!((indexed.found, indexed.changed, indexed.unreadable), (1, 1, 0));
        assert!(!sessions.known(&source).unwrap().contains_key("p/a.session.jsonl"));
        drop(sessions);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// What `follow` does with each batch, on its real path: a batch of
    /// files reads their usage and indexes them alone; a whole look reads
    /// the whole folder's usage when due (a change, or the floor) and moves
    /// the floor, else still the files the batch named, else none.
    #[test]
    fn a_batch_reads_the_usage_its_look_calls_for() {
        let dir = scratch("read-batch");
        let data = dir.join("data");
        std::fs::create_dir_all(&data).unwrap();
        let root = dir.join("sessions");
        std::fs::create_dir_all(root.join("p")).unwrap();
        std::fs::write(root.join("p/a.session.jsonl"), "{}\n").unwrap();
        let sessions = Sessions::open(&data).unwrap();
        let source = root.to_string_lossy().into_owned();
        index_all(&sessions, &source, Kind::Open, &root).unwrap();
        let read = std::cell::RefCell::new(Vec::new());
        let record = |paths: Option<Vec<PathBuf>>| read.borrow_mut().push(paths);
        let subagent = root.join("p/a/subagents/agent-1.jsonl");
        let batch = |paths: &[&PathBuf], everything: bool| Batch { paths: paths.iter().map(|path| (*path).clone()).collect(), everything, safety: false };

        // Files named: their usage, and the index for them alone.
        let mut last_full = std::time::Instant::now();
        let fresh = last_full;
        let new_file = root.join("p/b.session.jsonl");
        std::fs::write(&new_file, "{}\n").unwrap();
        assert_eq!(read_batch(&sessions, &source, Kind::Open, &root, batch(&[&new_file], false), &mut last_full, &record).unwrap(), 1);
        assert_eq!(read.take(), [Some(vec![new_file.clone()])]);
        assert_eq!(last_full, fresh);

        // A whole look that finds nothing changed, the floor not due: still
        // the usage of the subagent file the batch named.
        assert_eq!(read_batch(&sessions, &source, Kind::Open, &root, batch(&[&subagent], true), &mut last_full, &record).unwrap(), 0);
        assert_eq!(read.take(), [Some(vec![subagent.clone()])]);
        assert_eq!(last_full, fresh, "no whole reading, so the floor stays");

        // Nothing named, nothing changed: no usage read.
        assert_eq!(read_batch(&sessions, &source, Kind::Open, &root, batch(&[], true), &mut last_full, &record).unwrap(), 0);
        assert!(read.take().is_empty());

        // A whole look that finds a change reads the whole folder's.
        std::fs::write(root.join("p/c.session.jsonl"), "{}\n").unwrap();
        assert_eq!(read_batch(&sessions, &source, Kind::Open, &root, batch(&[&subagent], true), &mut last_full, &record).unwrap(), 1);
        assert_eq!(read.take(), [None::<Vec<PathBuf>>]);
        assert!(last_full > fresh, "the whole reading moves the floor");

        // So does one past the floor, changed or not (where the clock goes
        // back that far: a machine up for less than the floor has no such
        // instant).
        if let Some(mut long_ago) = std::time::Instant::now().checked_sub(FULL_USAGE_EVERY) {
            let was = long_ago;
            assert_eq!(read_batch(&sessions, &source, Kind::Open, &root, batch(&[], true), &mut long_ago, &record).unwrap(), 0);
            assert_eq!(read.take(), [None::<Vec<PathBuf>>]);
            assert!(long_ago > was);
        }
        drop(sessions);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// M8: if the watch goes silent (an FSEvents stream that stops
    /// delivering), the folder is still looked at whole every
    /// `watch::SAFETY_LOOK`, and what changed in it is indexed. Any whole
    /// look puts the next safety look off by a full interval; a file's
    /// change does not. Only a look after a watch silent since the last
    /// whole look, and while it gathers, is a safety look (`Batch::safety`,
    /// said at info): one after ordinary watch traffic is not. Paused time:
    /// the hour passes at once, and nothing wakes before it.
    #[tokio::test(start_paused = true)]
    async fn a_silent_watch_still_has_the_folder_looked_at_whole_every_hour() {
        let dir = scratch("safety-look");
        let data = dir.join("data");
        std::fs::create_dir_all(&data).unwrap();
        let root = dir.join("sessions");
        std::fs::create_dir_all(root.join("p")).unwrap();
        std::fs::write(root.join("p/a.session.jsonl"), "{}\n").unwrap();
        let sessions = Sessions::open(&data).unwrap();
        let source = root.to_string_lossy().into_owned();
        index_all(&sessions, &source, Kind::Open, &root).unwrap();
        let (send, mut changes) = tokio::sync::mpsc::unbounded_channel();
        let resume = tokio::sync::Notify::new();
        let mut watching = Watching::new(watch::SAFETY_LOOK);

        // A session written while the watch says nothing.
        std::fs::write(root.join("p/missed.session.jsonl"), "{}\n").unwrap();
        let started = tokio::time::Instant::now();
        let next = watching.next(&mut changes, &resume).await;
        let waited = started.elapsed();
        assert!(waited >= watch::SAFETY_LOOK && waited < watch::SAFETY_LOOK + Duration::from_secs(1), "{waited:?}");
        assert_eq!(next, Next::Batch(Batch { paths: HashSet::new(), everything: true, safety: true }), "the safety look's own batch");
        let Next::Batch(batch) = next else { unreachable!() };
        let read = std::cell::RefCell::new(Vec::new());
        let record = |paths: Option<Vec<PathBuf>>| read.borrow_mut().push(paths);
        let mut last_full = watching.last_full_usage;
        assert_eq!(read_batch(&sessions, &source, Kind::Open, &root, batch, &mut last_full, &record).unwrap(), 1);
        assert!(sessions.known(&source).unwrap().contains_key("p/missed.session.jsonl"), "the safety look indexed what the watch missed");
        assert_eq!(read.take(), [None::<Vec<PathBuf>>], "and read the whole folder's usage");

        // A file's change half an hour on does not put the next one off...
        tokio::time::sleep(Duration::from_secs(30 * 60)).await;
        send.send(Change::File(root.join("p/a.session.jsonl"))).unwrap();
        let next = watching.next(&mut changes, &resume).await;
        assert!(matches!(&next, Next::Batch(batch) if !batch.everything && !batch.safety));
        let started = tokio::time::Instant::now();
        let next = watching.next(&mut changes, &resume).await;
        assert!(matches!(&next, Next::Batch(batch) if batch.everything && !batch.safety), "the watch was heard this hour: no safety look, {next:?}");
        let waited = started.elapsed();
        assert!(waited <= Duration::from_secs(30 * 60), "due an hour after the last whole look: {waited:?}");

        // ...but a whole look (a rescan) does, by a full hour.
        send.send(Change::All).unwrap();
        assert!(matches!(watching.next(&mut changes, &resume).await, Next::Batch(batch) if batch.everything && !batch.safety), "a rescan is no safety look");
        let started = tokio::time::Instant::now();
        assert!(matches!(watching.next(&mut changes, &resume).await, Next::Batch(batch) if batch.everything && batch.safety), "silent since the rescan: a safety look");
        assert!(started.elapsed() >= watch::SAFETY_LOOK);

        // A whole usage reading outside a batch (a usage-only source's
        // resume) puts it off by a full hour too.
        tokio::time::sleep(Duration::from_secs(50 * 60)).await;
        send.send(Change::File(root.join("p/a.session.jsonl"))).unwrap();
        assert!(matches!(watching.next(&mut changes, &resume).await, Next::Batch(batch) if !batch.everything));
        watching.looked_whole();
        let started = tokio::time::Instant::now();
        assert!(matches!(watching.next(&mut changes, &resume).await, Next::Batch(batch) if batch.everything && batch.safety), "heard before the whole reading only: a safety look");
        assert!(started.elapsed() >= watch::SAFETY_LOOK, "{:?}", started.elapsed());

        // A change the watch sends while the safety look gathers is taken
        // in, and the look is no safety look: the watch is not silent.
        let late = send.clone();
        let file = root.join("p/a.session.jsonl");
        let during = tokio::spawn(async move {
            tokio::time::sleep(watch::SAFETY_LOOK + GATHER / 2).await;
            late.send(Change::File(file)).unwrap();
        });
        let next = watching.next(&mut changes, &resume).await;
        during.await.unwrap();
        assert!(
            matches!(&next, Next::Batch(batch) if batch.everything && !batch.safety && batch.paths.contains(&root.join("p/a.session.jsonl"))),
            "a change while it gathers: {next:?}"
        );

        // The watch gone: the loop ends, timer or not.
        drop(send);
        assert_eq!(watching.next(&mut changes, &resume).await, Next::Closed);
        drop(sessions);
        let _ = std::fs::remove_dir_all(dir);
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pill-exclude-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn shape_placing(folder: &Path, place_in: Option<&str>) -> SessionShape {
        serde_json::from_value(serde_json::json!({ "folder": folder, "files": "*/{id}.jsonl", "place_in": place_in })).unwrap()
    }

    /// Reading the person's own store adds none of the variables a
    /// harness's home sets, so their own (`XDG_DATA_HOME`, say) reach the
    /// command as they set them; taking a copy in sets the home's.
    #[test]
    fn the_persons_own_store_is_read_with_their_own_variables() {
        let config = "{home}/xdg/config/opencode/opencode.json";
        let dir = scratch("command-env");
        let sessions = Sessions::open(&dir).unwrap();
        let home = pill_proto::wire::HarnessHome {
            env: std::collections::BTreeMap::from([
                ("XDG_DATA_HOME".to_owned(), "{home}/xdg/data".to_owned()),
                ("XDG_CONFIG_HOME".to_owned(), "{home}/xdg/config".to_owned()),
                ("OPENCODE_CONFIG".to_owned(), config.to_owned()),
            ]),
            dirs: vec![],
            replace_home: false,
        };
        let files = vec![pill_proto::wire::SettingsFile { path: config.to_owned(), body: "{}".to_owned() }];
        let mut row = pill_proto::wire::HarnessSettings { harness: "opencode".into(), home: Some(home), files, ..Default::default() };
        sessions.set_shapes(std::slice::from_ref(&row));
        let reading = sessions.command_env("opencode", false).unwrap();
        assert!(reading.iter().all(|(name, _)| name == "HOME"), "{reading:?}");
        let taking = sessions.command_env("opencode", true).unwrap();
        let data = taking.iter().find(|(name, _)| name == "XDG_DATA_HOME").and_then(|(_, value)| value.clone()).unwrap();
        assert!(Path::new(&data).starts_with(sessions.paths.data.join("homes/opencode")), "{data}");
        let read = |env: &[(String, Option<String>)]| env.iter().find(|(name, _)| name == "OPENCODE_CONFIG").and_then(|(_, value)| value.clone()).unwrap();
        let of_account = sessions.paths.data.join("homes/opencode/.modes/account/xdg/config/opencode/opencode.json");
        assert_eq!(Path::new(&read(&taking)), of_account, "its account's settings file");
        // One its account's settings alone write is known here too.
        row.account = Some(pill_proto::wire::AccountSettings { files: std::mem::take(&mut row.files), ..Default::default() });
        sessions.set_shapes(&[row]);
        assert_eq!(Path::new(&read(&sessions.command_env("opencode", true).unwrap())), of_account);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Taking a copy in prepares the harness's home from its whole row: an
    /// Antigravity whose skills are written in its default command folder
    /// keeps that folder writable, and one whose skills go elsewhere gets it
    /// read-only, as every other preparation of that home does.
    #[cfg(unix)]
    #[test]
    fn a_copy_taken_in_prepares_the_home_with_the_harness_s_skills_folder() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("command-env-skills");
        let sessions = Sessions::open(&dir).unwrap();
        let row = |skills: &str| pill_proto::wire::HarnessSettings {
            harness: "antigravity".into(),
            home: Some(pill_proto::wire::HarnessHome {
                env: std::collections::BTreeMap::from([("GEMINI_HOME".to_owned(), "{home}/.gemini".to_owned())]),
                dirs: vec![".gemini/antigravity-cli/skills".to_owned()],
                replace_home: false,
            }),
            tools: Some(pill_proto::wire::HarnessTools { skills: Some(skills.to_owned()), ..Default::default() }),
            ..Default::default()
        };
        let folder = sessions.paths.harness_home("antigravity").unwrap().join(".gemini/antigravity-cli/skills");
        let mode = || std::fs::symlink_metadata(&folder).unwrap().permissions().mode() & 0o777;
        sessions.set_shapes(&[row("{home}/.gemini/antigravity-cli/skills")]);
        sessions.command_env("antigravity", true).unwrap();
        assert_eq!(mode(), 0o700, "its skills are written there");
        sessions.set_shapes(&[row("{home}/.gemini/config/skills")]);
        sessions.command_env("antigravity", true).unwrap();
        assert_eq!(mode(), 0o500, "its skills go elsewhere");
        crate::settings::unseal_homes(&sessions.paths.data).unwrap();
        drop(sessions);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A Codex rollout of `token_count` events alone (no message) is no
    /// session: it is not listed, and not counted as skipped; one indexed
    /// before that, as an empty session with no title, is read again once
    /// and leaves the hub's list. One that says something is listed.
    #[test]
    fn a_rollout_of_usage_alone_is_no_session() {
        let dir = scratch("usage-alone");
        let data = dir.join("data");
        std::fs::create_dir_all(&data).unwrap();
        let root = dir.join("codex/sessions");
        let day = root.join("2026/11/17");
        std::fs::create_dir_all(&day).unwrap();
        let meta = |id: &str| format!("{{\"timestamp\":\"2026-11-17T10:00:00Z\",\"type\":\"session_meta\",\"payload\":{{\"id\":\"{id}\",\"cwd\":\"/w/demo\"}}}}\n");
        let usage = "{\"timestamp\":\"2026-11-17T10:00:01Z\",\"type\":\"event_msg\",\"payload\":{\"type\":\"token_count\",\"info\":{\"total_token_usage\":{\"total_tokens\":60},\"last_token_usage\":{\"input_tokens\":50,\"output_tokens\":10}}}}\n";
        let said = "{\"timestamp\":\"2026-11-17T10:00:02Z\",\"type\":\"event_msg\",\"payload\":{\"type\":\"user_message\",\"message\":\"Tidy the readme\"}}\n";
        let alone = "0199aaaa-0000-7000-8000-000000000001";
        let talks = "0199aaaa-0000-7000-8000-000000000002";
        std::fs::write(day.join(format!("rollout-2026-11-17T10-00-00-{alone}.jsonl")), format!("{}{usage}{usage}", meta(alone))).unwrap();
        std::fs::write(day.join(format!("rollout-2026-11-17T10-00-00-{talks}.jsonl")), format!("{}{said}{usage}", meta(talks))).unwrap();
        let manifest: Value = serde_json::from_str(include_str!("../../../harnesses/codex.json")).unwrap();
        let shape: SessionShape = serde_json::from_value(manifest["sessions"].clone()).unwrap();
        let sessions = Sessions::open(&data).unwrap();
        sessions.set_shapes(&[pill_proto::wire::HarnessSettings { harness: "codex".into(), sessions: Some(shape), ..Default::default() }]);
        let name = root.to_string_lossy().into_owned();
        let codex = SourceFormat::Harness { harness: "codex".into() };
        sessions.index_now(&name, &codex).unwrap();
        let (found, listed, skipped, why, _) = sessions.counts(&name).unwrap();
        assert_eq!((found, listed, skipped, why), (2, 1, 0, None), "found both, listed the one that talks, skipped none");
        let rows = sessions.rows_after(&name, 0, 10).unwrap();
        assert_eq!(rows.iter().map(|row| (row.id.as_str(), row.title.as_str())).collect::<Vec<_>>(), [(talks, "Tidy the readme")]);

        // As an index from before held it: the usage-only file as an
        // empty session.
        {
            let db = sessions.db();
            db.execute("UPDATE files SET id = ?2, skipped = NULL WHERE source = ?1 AND path LIKE '%' || ?2 || '%'", params![name, alone]).unwrap();
            db.execute("INSERT INTO rows (source, id, version, path) SELECT source, id, 99, path FROM files WHERE source = ?1 AND id = ?2", params![name, alone]).unwrap();
            db.execute("UPDATE sources SET version = 99 WHERE source = ?1", [&name]).unwrap();
            db.execute("DELETE FROM usage_meta WHERE key = 'empty_heads_reread'", []).unwrap();
            reread_empty_heads(&db).unwrap();
            let forgotten: i64 = db.query_row("SELECT COUNT(*) FROM files WHERE source = ?1 AND size = -1", [&name], |row| row.get(0)).unwrap();
            assert_eq!(forgotten, 1, "only the empty one is read again");
            // Once only.
            db.execute("UPDATE files SET size = 0 WHERE source = ?1 AND size = -1", [&name]).unwrap();
            reread_empty_heads(&db).unwrap();
            let again: i64 = db.query_row("SELECT COUNT(*) FROM files WHERE source = ?1 AND size = -1", [&name], |row| row.get(0)).unwrap();
            assert_eq!(again, 0);
        }
        sessions.index_now(&name, &codex).unwrap();
        let rows = sessions.rows_after(&name, 99, 10).unwrap();
        assert_eq!(rows.iter().map(|row| (row.id.as_str(), row.removed)).collect::<Vec<_>>(), [(alone, true)], "the hub is told it is gone");
        assert_eq!(sessions.counts(&name).unwrap().1, 1);
        drop(sessions);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A harness's sessions are looked for in its folder, else the first of
    /// its other folders that is on the machine: Antigravity's CLI 1.5
    /// folder first, its ACP server's after.
    #[test]
    fn a_harness_folder_else_is_where_it_keeps_its_sessions_here() {
        let dir = scratch("folder-else");
        let (newer, older) = (dir.join("cli/conversations"), dir.join("acp/conversations"));
        let shape: SessionShape = serde_json::from_value(serde_json::json!({ "folder": newer, "folder_else": [dir.join("gone"), older], "files": "{id}.db" })).unwrap();
        assert_eq!(folder_here(&shape), newer.to_string_lossy(), "none here: its own folder");
        std::fs::create_dir_all(&older).unwrap();
        assert_eq!(folder_here(&shape), older.to_string_lossy());
        std::fs::create_dir_all(&newer).unwrap();
        assert_eq!(folder_here(&shape), newer.to_string_lossy(), "its own folder first");
        let manifest: Value = serde_json::from_str(include_str!("../../../harnesses/antigravity.json")).unwrap();
        let shipped: SessionShape = serde_json::from_value(manifest["sessions"].clone()).unwrap();
        assert_eq!((shipped.folder.as_str(), shipped.folder_else.as_slice()), ("~/.gemini/antigravity-cli/conversations", &["~/.gemini/antigravity-acp/conversations".to_owned()][..]));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A harness whose sessions are not read but whose usage is (Muse,
    /// Hermes) is read for its usage alone; one with neither is not.
    #[test]
    fn a_harness_read_only_for_its_usage() {
        assert!(usage_only(&SourceFormat::Harness { harness: "muse".into() }));
        assert!(usage_only(&SourceFormat::Harness { harness: "hermes".into() }));
        assert!(!usage_only(&SourceFormat::Harness { harness: "pi".into() }));
        // A harness whose sessions are read, its settings gone, fails: it is
        // not read for its usage alone.
        for harness in ["codex", "claude-code", "opencode", "antigravity"] {
            assert!(!usage_only(&SourceFormat::Harness { harness: harness.into() }), "{harness}");
        }
        assert!(!usage_only(&SourceFormat::Open));
    }

    /// A copy is placed only in the node's folder: under `place_in`, or
    /// beside the session where that is in the node's folder, wherever the
    /// node's folder is (under the home folder, too). Anywhere else, the
    /// home folder or not, is refused.
    #[test]
    fn a_copy_is_placed_only_inside_the_nodes_folder() {
        let dir = scratch("placed");
        let data = dir.join("home/.local/share/pill");
        std::fs::create_dir_all(&data).unwrap();
        let sessions = Sessions::open(&data).unwrap();
        let data = sessions.paths.data.clone();
        let placed = sessions.placed_at("mock", &shape_placing(&dir.join("kept"), Some("{home}/sessions")), "-work/fresh.jsonl").unwrap();
        assert_eq!(placed, data.join("homes/mock/sessions/-work/fresh.jsonl"));
        let beside = data.join("store");
        assert_eq!(sessions.placed_at("mock", &shape_placing(&beside, None), "-work/fresh.jsonl").unwrap(), beside.join("-work/fresh.jsonl"));
        for outside in [dir.join("kept"), dir.join("home/.a-harness/sessions"), PathBuf::from("/tmp/pill-elsewhere"), PathBuf::from("/etc")] {
            let refused = sessions.placed_at("mock", &shape_placing(&outside, None), "-work/fresh.jsonl").unwrap_err().to_string();
            assert!(refused.contains("sessions.place_in") && refused.contains("outside"), "{}: {refused}", outside.display());
        }
        for place_in in ["~/sessions", "{home}/../../elsewhere", "/tmp/pill-elsewhere"] {
            assert!(sessions.placed_at("mock", &shape_placing(&dir.join("kept"), Some(place_in)), "a.jsonl").is_err(), "{place_in}");
        }
        assert!(sessions.placed_at("mock", &shape_placing(&beside, None), "../a.jsonl").is_err());
        assert!(sessions.placed_at("mock", &shape_placing(&beside, None), "/etc/a.jsonl").is_err());
        assert!(!dir.join("kept").exists() && !std::path::Path::new("/tmp/pill-elsewhere").exists(), "nothing is written by asking");
        drop(sessions);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A source's walk reads through what the shared folder reader does: a
    /// root interrupted twice (EINTR, macOS's tccd not answering) fails it
    /// with why; a folder under it interrupted twice is counted by its path
    /// under the source, and the rest is found.
    #[test]
    fn an_interrupted_source_fails_and_an_interrupted_folder_under_it_is_counted() {
        use crate::folders::{Entry, EntryKind};
        let dir = scratch("interrupted");
        let root = dir.join("sessions");
        for (folder, id) in [("a", "s-1"), ("b", "s-2")] {
            std::fs::create_dir_all(root.join(folder)).unwrap();
            std::fs::write(root.join(folder).join(format!("{id}.session.jsonl")), "{}\n").unwrap();
        }
        let interrupt = |which: &'static [&'static str]| {
            let root = root.clone();
            let tries = std::cell::RefCell::new(std::collections::HashMap::<PathBuf, usize>::new());
            move |path: &Path| -> std::io::Result<Vec<std::io::Result<Entry>>> {
                let name = path.strip_prefix(&root).map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
                *tries.borrow_mut().entry(path.to_owned()).or_default() += 1;
                if which.contains(&name.as_str()) {
                    return Err(std::io::Error::from_raw_os_error(4));
                }
                crate::folders::system(path)
            }
        };
        let fails = interrupt(&[""]);
        let failed = walk_with(Kind::Open, &root, &HashSet::new(), &fails).err().unwrap().to_string();
        assert!(failed.contains("could not be read") && failed.contains("EINTR"), "{failed}");
        let folder = interrupt(&["a"]);
        let walked = walk_with(Kind::Open, &root, &HashSet::new(), &folder).unwrap();
        assert_eq!(walked.found.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), ["b/s-2.session.jsonl"]);
        assert_eq!(walked.unreadable.len(), 1);
        assert_eq!(walked.unreadable[0].0, "a");
        let _ = EntryKind::File;
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A walk told to stop while it looks at the files it listed looks at no
    /// more of them, and is an error rather than the part it found.
    #[test]
    fn a_walk_told_to_stop_looks_at_no_more_files() {
        thread_local!(static LOOKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) });
        fn look(kind: Kind, root: &Path, path: &Path) -> Option<Found> {
            LOOKED.set(LOOKED.get() + 1);
            sized_at(kind, root, path)
        }
        let dir = scratch("stopped");
        let root = dir.join("sessions");
        std::fs::create_dir_all(&root).unwrap();
        for n in 0..5 {
            std::fs::write(root.join(format!("s-{n}.session.jsonl")), "{}\n").unwrap();
        }
        let walk = |stop: crate::folders::Stop| {
            LOOKED.set(0);
            walk_in(Kind::Open, &root, &HashSet::new(), None, &crate::folders::system, look, stop)
        };
        assert_eq!(walk(&|| false).unwrap().found.len(), 5);
        assert_eq!(LOOKED.get(), 5);
        let stopped = walk(&|| LOOKED.get() == 2).err().unwrap().to_string();
        assert_eq!(stopped, STOPPED);
        assert_eq!(LOOKED.get(), 2);
        // Before it listed anything: said so, not as a folder macOS refuses.
        assert_eq!(walk(&|| true).err().unwrap().to_string(), STOPPED);
        assert_eq!(LOOKED.get(), 0);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// A count whose time is up before it lists anything says so: its walk
    /// asks the count's own deadline ([`count_extra`]), and does not take the
    /// listing it then refuses for a folder that could not be read.
    #[test]
    fn a_count_past_its_time_says_so_not_that_its_folder_is_unreadable() {
        let dir = scratch("count-late");
        let shape: SessionShape = serde_json::from_value(serde_json::json!({ "folder": "~/own", "files": "{id}.jsonl", "lines": [] })).unwrap();
        std::fs::write(dir.join("a.jsonl"), "{}\n").unwrap();
        let count = |until: std::time::Instant| count_extra(&shape, &dir, &HashSet::new(), None, until);
        let now = std::time::Instant::now();
        assert_eq!(count(now + Duration::from_secs(600)).unwrap().0, 1);
        assert_eq!(count(now).unwrap_err().to_string(), STOPPED);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// A folder under a source that does not open is counted and passed
    /// over, and what was indexed in it stays: it is not seen, not gone.
    /// The source's own folder not opening fails its reading, and keeps its
    /// index as it was, rather than reading as empty.
    #[cfg(unix)]
    #[test]
    fn a_folder_that_does_not_open_is_counted_and_its_sessions_are_kept() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("unreadable");
        let data = dir.join("data");
        std::fs::create_dir_all(&data).unwrap();
        let source = dir.join("sessions");
        let session = |id: &str| format!("{{\"pill_session\":1,\"id\":\"{id}\",\"started_at\":\"2026-03-04T09:12:00Z\"}}\n{{\"from\":\"person\",\"text\":\"hello\"}}\n");
        for (folder, id) in [("open", "s-1"), ("shut", "s-2")] {
            std::fs::create_dir_all(source.join(folder)).unwrap();
            std::fs::write(source.join(folder).join(format!("{id}.session.jsonl")), session(id)).unwrap();
        }
        let sessions = Sessions::open(&data).unwrap();
        let name = source.to_string_lossy().into_owned();
        sessions.index_now(&name, &SourceFormat::Open).unwrap();
        assert_eq!(sessions.counts(&name).unwrap().0, 2);
        let shut = |mode: u32, path: &Path| std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
        shut(0o000, &source.join("shut"));
        if std::fs::read_dir(source.join("shut")).is_ok() {
            // Run as root, nothing is refused: there is nothing to see here.
            shut(0o755, &source.join("shut"));
            let _ = std::fs::remove_dir_all(dir);
            return;
        }
        sessions.index_now(&name, &SourceFormat::Open).unwrap();
        assert_eq!(sessions.counts(&name).unwrap().0, 2, "the session in the folder that did not open stays");
        let (count, why) = sessions.unreadable.lock().unwrap().get(&name).cloned().unwrap();
        assert_eq!(count, 1);
        assert!(why.unwrap().starts_with("shut: "));
        shut(0o755, &source.join("shut"));
        sessions.index_now(&name, &SourceFormat::Open).unwrap();
        assert!(sessions.unreadable.lock().unwrap().get(&name).is_none(), "opened again: none counted");
        // The source's own folder.
        shut(0o000, &source);
        let failed = sessions.index_now(&name, &SourceFormat::Open).unwrap_err().to_string();
        assert!(failed.contains("could not be read"), "{failed}");
        assert!(opens_within(&source, Duration::from_secs(5)).is_err());
        assert_eq!(sessions.counts(&name).unwrap().0, 2, "not read as empty");
        shut(0o755, &source);
        assert!(opens_within(&source, Duration::from_secs(5)).is_ok());
        drop(sessions);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A git folder at `at`, as git tells one.
    fn git_folder(at: &Path) {
        for part in ["objects", "refs", "info"] {
            std::fs::create_dir_all(at.join(part)).unwrap();
        }
        std::fs::write(at.join("HEAD"), "ref: refs/heads/main\n").unwrap();
    }

    /// A worktree of the repository `repo` at `tree`, as git makes one: each
    /// names the other.
    fn worktree(repo: &Path, tree: &Path) {
        let own = repo.join(".git/worktrees").join(tree.file_name().unwrap());
        std::fs::create_dir_all(&own).unwrap();
        std::fs::create_dir_all(tree).unwrap();
        std::fs::write(tree.join(".git"), format!("gitdir: {}\n", own.display())).unwrap();
        std::fs::write(own.join("HEAD"), "ref: refs/heads/tree\n").unwrap();
        std::fs::write(own.join("commondir"), "../..\n").unwrap();
        std::fs::write(own.join("gitdir"), format!("{}\n", tree.join(".git").display())).unwrap();
    }

    #[test]
    fn the_exclude_file_is_the_repositorys_own_for_a_folder_a_worktree_and_a_subfolder() {
        let dir = scratch("where").canonicalize().unwrap();
        let (repo, tree) = (dir.join("repo"), dir.join("tree"));
        git_folder(&repo.join(".git"));
        std::fs::create_dir_all(repo.join("sub/deeper")).unwrap();
        worktree(&repo, &tree);
        let git = Ok(Some(repo.join(".git")));
        assert_eq!(exclude_git(&repo), git);
        assert_eq!(exclude_git(&repo.join("sub/deeper")), git);
        // A worktree's is the one it shares.
        assert_eq!(exclude_git(&tree), git);
        let outside = dir.join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        // Unless the machine's temp folder is itself in a repository.
        if exclude_git(&std::env::temp_dir()) == Ok(None) {
            assert_eq!(exclude_git(&outside), Ok(None));
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A node with a thread `thr_open` that goes on in `folder` from a
    /// session of the open format, its copy not placed now: as an older node
    /// left one that was archived.
    pub(crate) fn gone_on_in(data: &Path, folder: &Path) -> (Sessions, Continued) {
        std::fs::create_dir_all(data).unwrap();
        let sessions = Sessions::open(data).unwrap();
        let copy = data.join("sessions/thr_open/past.jsonl");
        std::fs::create_dir_all(copy.parent().unwrap()).unwrap();
        std::fs::write(&copy, "{}\n").unwrap();
        let done = Continued {
            harness: "codex".into(),
            resume: String::new(),
            folder: folder.to_string_lossy().into_owned(),
            copy,
            placed: folder.join(".pill/past.jsonl"),
        };
        sessions.remember("thr_open", "source", "past", &done).unwrap();
        (sessions, done)
    }

    /// Another thread that goes on in `folder` from a session of the open
    /// format, its copy placed.
    pub(crate) fn goes_on_in(sessions: &Sessions, data: &Path, thread: &str, folder: &Path) {
        let copy = data.join("sessions").join(thread).join("past.jsonl");
        std::fs::create_dir_all(copy.parent().unwrap()).unwrap();
        std::fs::write(&copy, "{}\n").unwrap();
        let done = Continued { harness: "codex".into(), resume: String::new(), folder: folder.to_string_lossy().into_owned(), copy, placed: folder.join(".pill/past.jsonl") };
        sessions.remember(thread, "source", "past", &done).unwrap();
        sessions.place_again(thread).unwrap();
    }

    type Race = (&'static str, Box<dyn FnOnce()>);

    thread_local! {
        /// What a test does at a [`race_point`], once, on its own thread alone.
        static RACE: std::cell::RefCell<Option<Race>> = const { std::cell::RefCell::new(None) };
    }

    pub(super) fn race(point: &'static str) {
        let act = RACE.with(|race| race.borrow_mut().take_if(|(at, _)| *at == point));
        if let Some((_, act)) = act {
            act();
        }
    }

    /// At the race point `point` on this thread, have another thread do `act`,
    /// and go on once it is done, or, where it waits for this one, in a second.
    fn at_race(point: &'static str, act: impl FnOnce() + Send + 'static) -> std::sync::mpsc::Receiver<std::thread::JoinHandle<()>> {
        let (begun, other) = std::sync::mpsc::channel();
        let meanwhile = move || {
            let (done, ended) = std::sync::mpsc::channel::<()>();
            let thread = std::thread::spawn(move || {
                let _done = done;
                act();
            });
            let _ = ended.recv_timeout(Duration::from_secs(1));
            begun.send(thread).unwrap();
        };
        RACE.with(|race| *race.borrow_mut() = Some((point, Box::new(meanwhile))));
        other
    }

    fn noted(sessions: &Sessions) -> i64 {
        sessions.db().query_row("SELECT count(*) FROM excluded", [], |row| row.get(0)).unwrap()
    }

    /// What runs in a thread's folder may make its `.git`, the `info` in it
    /// or the exclude file a link to anywhere on the machine, or the exclude
    /// file no text: nothing is made or changed where a link leads, a file
    /// that cannot be read is left byte for byte, and the turn goes on, its
    /// copy placed.
    #[cfg(unix)]
    #[test]
    fn a_linked_or_unreadable_exclude_file_is_never_written() {
        use std::os::unix::fs::symlink;
        let dir = scratch("linked").canonicalize().unwrap();
        let bytes: &[u8] = b"*.log\n\xff\xfe\0not text\n";
        for case in ["info", "info with a file", "exclude", "git", "not text"] {
            let at = dir.join(case.replace(' ', "-"));
            let (repo, away) = (at.join("repo"), at.join("away"));
            let (info, file) = (repo.join(".git/info"), repo.join(".git/info/exclude"));
            git_folder(&repo.join(".git"));
            std::fs::create_dir_all(&away).unwrap();
            let kept = away.join("exclude");
            match case {
                "info" | "info with a file" => {
                    std::fs::remove_dir(&info).unwrap();
                    symlink(&away, &info).unwrap();
                }
                "exclude" => symlink(&kept, &file).unwrap(),
                "git" => {
                    std::fs::remove_dir_all(repo.join(".git")).unwrap();
                    git_folder(&away.join("git"));
                    symlink(away.join("git"), repo.join(".git")).unwrap();
                }
                _ => std::fs::write(&file, bytes).unwrap(),
            }
            if matches!(case, "info with a file" | "exclude") {
                std::fs::write(&kept, "# another's\n").unwrap();
            }
            let (sessions, done) = gone_on_in(&at.join("data"), &repo);
            sessions.place_again("thr_open").unwrap();
            assert!(done.placed.is_file(), "{case}: the copy is placed");
            assert_eq!(noted(&sessions), 0, "{case}: no line noted");
            match case {
                "info" => assert!(!kept.exists(), "nothing made where the link leads"),
                "git" => assert!(!away.join("git/info/exclude").exists(), "nothing made where the link leads"),
                "not text" => assert_eq!(std::fs::read(&file).unwrap(), bytes, "byte for byte"),
                _ => assert_eq!(std::fs::read_to_string(&kept).unwrap(), "# another's\n", "{case}"),
            }
            assert!(sessions.unplace("thr_open", false).unwrap(), "{case}: and taken away");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A `.git` that names a repository which does not name the folder back,
    /// by its `gitdir:` or by the `commondir` of a git folder made up in the
    /// folder itself, is not taken at its word.
    #[test]
    fn a_forged_gitdir_leads_to_no_other_repositorys_exclude_file() {
        let dir = scratch("forged").canonicalize().unwrap();
        let (other, others_tree) = (dir.join("other"), dir.join("others-tree"));
        git_folder(&other.join(".git"));
        worktree(&other, &others_tree);
        let forged: [(&str, PathBuf); 3] = [("repo", other.join(".git")), ("worktree", other.join(".git/worktrees/others-tree")), ("common", dir.join("common/made-up"))];
        for (case, names) in forged {
            let folder = dir.join(case);
            std::fs::create_dir_all(&folder).unwrap();
            if case == "common" {
                git_folder(&names);
                std::fs::write(names.join("commondir"), format!("{}\n", other.join(".git").display())).unwrap();
            }
            std::fs::write(folder.join(".git"), format!("gitdir: {}\n", names.display())).unwrap();
            let (sessions, done) = gone_on_in(&dir.join(format!("data-{case}")), &folder);
            sessions.place_again("thr_open").unwrap();
            assert!(!other.join(".git/info/exclude").exists(), "{case}: written in another repository");
            assert!(done.placed.is_file(), "{case}: the copy is placed");
            assert_eq!(noted(&sessions), 0, "{case}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Nor is a `.git` that is a folder of its own, whose `commondir` leads
    /// out of the checkout: only a `.git` file may lead to a repository
    /// elsewhere.
    #[test]
    fn a_git_folder_whose_commondir_leads_out_leads_to_no_other_repositorys_exclude_file() {
        let dir = scratch("commondir-out").canonicalize().unwrap();
        let (other, folder) = (dir.join("other"), dir.join("folder"));
        git_folder(&other.join(".git"));
        git_folder(&folder.join(".git"));
        std::fs::write(folder.join(".git/commondir"), format!("{}\n", other.join(".git").display())).unwrap();
        let refused = exclude_git(&folder).unwrap_err();
        assert!(refused.contains("through a link or a `commondir`"), "{refused}");
        let (sessions, done) = gone_on_in(&dir.join("data"), &folder);
        sessions.place_again("thr_open").unwrap();
        assert!(done.placed.is_file(), "the copy is placed");
        assert_eq!(noted(&sessions), 0);
        for git in [&other, &folder] {
            assert!(!git.join(".git/info/exclude").exists(), "{}: written", git.display());
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A `.git` made a link to another repository's, since the node's line was
    /// put in, does not make that one's line the node's: the member's own
    /// stays in it.
    #[cfg(unix)]
    #[test]
    fn a_line_noted_where_a_link_is_now_is_not_another_repositorys() {
        let dir = scratch("noted-linked").canonicalize().unwrap();
        let (repo, other) = (dir.join("repo"), dir.join("other"));
        git_folder(&repo.join(".git"));
        git_folder(&other.join(".git"));
        let theirs = other.join(".git/info/exclude");
        std::fs::write(&theirs, "*.log\n.pill/\n").unwrap();
        let (sessions, _) = gone_on_in(&dir.join("data"), &repo);
        sessions.place_again("thr_open").unwrap();
        assert_eq!(noted(&sessions), 1);
        assert!(sessions.unplace("thr_open", false).unwrap());
        assert_eq!(noted(&sessions), 0, "a `.git` that is a folder: its line is taken out");
        sessions.place_again("thr_open").unwrap();
        std::fs::remove_dir_all(repo.join(".git")).unwrap();
        std::os::unix::fs::symlink(other.join(".git"), repo.join(".git")).unwrap();
        // The copy of the thread in `repo` is gone, so nothing else keeps the line.
        std::fs::remove_dir_all(repo.join(".pill")).unwrap();
        release_exclude(&sessions.data, || sessions.db(), &other).unwrap();
        assert_eq!(std::fs::read_to_string(&theirs).unwrap(), "*.log\n.pill/\n");
        assert_eq!(noted(&sessions), 1, "still noted where it was put");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Nor does a folder above the `.git` made a link since, right above it or
    /// further up: whether the thread in the other repository is archived, or
    /// the one whose folder leads there now, or the node is uninstalled, the
    /// member's own line stays in it.
    #[cfg(unix)]
    #[test]
    fn a_line_noted_below_a_link_put_there_since_is_not_another_repositorys() {
        let dir = scratch("noted-below-link").canonicalize().unwrap();
        for (case, linked, leads_to) in [("right above", "repo/nested", "other/nested"), ("further up", "repo", "other")] {
            let dir = dir.join(case);
            let (nested, other, data) = (dir.join("repo/nested"), dir.join("other/nested"), dir.join("data"));
            git_folder(&nested.join(".git"));
            git_folder(&other.join(".git"));
            let theirs = other.join(".git/info/exclude");
            std::fs::write(&theirs, "*.log\n.pill/\n").unwrap();
            let (sessions, _) = gone_on_in(&data, &nested);
            sessions.place_again("thr_open").unwrap();
            assert_eq!(noted(&sessions), 1, "{case}");
            assert!(sessions.unplace("thr_open", false).unwrap(), "{case}");
            assert_eq!(noted(&sessions), 0, "{case}: no link on the way: its line is taken out");
            sessions.place_again("thr_open").unwrap();
            std::fs::remove_dir_all(dir.join(linked)).unwrap();
            std::os::unix::fs::symlink(dir.join(leads_to), dir.join(linked)).unwrap();
            assert_eq!(exclude_git(&nested), Ok(Some(other.join(".git"))), "{case}: the folder leads to the other repository");

            release_exclude(&sessions.data, || sessions.db(), &other).unwrap();
            assert_eq!(std::fs::read_to_string(&theirs).unwrap(), "*.log\n.pill/\n", "{case}: a thread in the other repository archived");
            sessions.unplace("thr_open", false).unwrap();
            assert_eq!(std::fs::read_to_string(&theirs).unwrap(), "*.log\n.pill/\n", "{case}: the thread whose folder leads there archived");
            assert_eq!(noted(&sessions), 1, "{case}: still noted where it was put");
            drop(sessions);
            unplace_all(&data).unwrap();
            assert_eq!(std::fs::read_to_string(&theirs).unwrap(), "*.log\n.pill/\n", "{case}: uninstalled");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A subfolder of a repository deleted since: its thread archived, the
    /// line is taken out all the same, unless another thread's copy is still
    /// in that repository.
    #[test]
    fn the_line_comes_out_when_the_threads_subfolder_is_no_more() {
        let dir = scratch("sub-gone").canonicalize().unwrap();
        let (repo, sub) = (dir.join("repo"), dir.join("repo/sub/deeper"));
        git_folder(&repo.join(".git"));
        std::fs::create_dir_all(&sub).unwrap();
        let file = repo.join(".git/info/exclude");
        std::fs::write(&file, "*.log\n").unwrap();
        let (sessions, done) = gone_on_in(&dir.join("data"), &sub);
        sessions.place_again("thr_open").unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "*.log\n.pill/\n");
        let other = Continued { folder: repo.to_string_lossy().into_owned(), placed: repo.join(".pill/past.jsonl"), ..done };
        sessions.remember("thr_other", "source", "past", &other).unwrap();
        sessions.place_again("thr_other").unwrap();
        std::fs::remove_dir_all(repo.join("sub")).unwrap();
        assert!(!sessions.unplace("thr_open", false).unwrap(), "its copy went with the folder");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "*.log\n.pill/\n", "another thread's copy is there");
        std::fs::remove_dir_all(repo.join(".pill")).unwrap();
        assert!(!sessions.unplace("thr_open", false).unwrap());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "*.log\n");
        assert_eq!(noted(&sessions), 0);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A `.pill` made read-only by what runs in the folder keeps its copy, and
    /// keeps neither the thread from being archived or removed nor the node
    /// from being uninstalled.
    #[cfg(unix)]
    #[test]
    fn a_read_only_pill_folder_keeps_no_thread_from_being_archived() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("pill-read-only").canonicalize().unwrap();
        let (folder, data) = (dir.join("folder"), dir.join("data"));
        std::fs::create_dir_all(&folder).unwrap();
        let (sessions, done) = gone_on_in(&data, &folder);
        sessions.place_again("thr_open").unwrap();
        let pill = folder.join(".pill");
        let mode = |mode: u32| std::fs::set_permissions(&pill, std::fs::Permissions::from_mode(mode)).unwrap();
        mode(0o555);
        if std::fs::write(pill.join("probe"), "").is_ok() {
            // Run as root, nothing is refused: there is nothing to see here.
            let _ = std::fs::remove_dir_all(dir);
            return;
        }
        assert!(!sessions.unplace("thr_open", false).unwrap(), "archived: left there");
        assert!(done.placed.is_file());
        assert_eq!(unplace_all(&data).unwrap(), 0, "uninstalled: left there");
        assert!(!sessions.unplace("thr_open", true).unwrap(), "removed: left there");
        assert!(sessions.continued("thr_open").unwrap().is_none(), "and forgotten");
        assert!(done.placed.is_file());
        mode(0o755);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A copy that cannot be taken away keeps the line that hides it: as its
    /// thread is archived, as it is removed and another thread in the
    /// repository is archived after it, and as the node is uninstalled. That
    /// holds whether its `.pill` is read-only or shut, or the thread's folder
    /// or one above it is shut, in a repository or a worktree of it. Another
    /// repository's line goes all the same, and this one's does once the copy
    /// is gone.
    #[cfg(unix)]
    #[test]
    fn the_line_stays_while_a_copy_that_could_not_be_taken_away_is_there() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("line-stays").canonicalize().unwrap();
        let mode = |at: &Path, mode: u32| std::fs::set_permissions(at, std::fs::Permissions::from_mode(mode)).unwrap();
        let probe = dir.join("probe");
        std::fs::create_dir_all(&probe).unwrap();
        mode(&probe, 0o555);
        if std::fs::write(probe.join("probe"), "").is_ok() {
            // Run as root, nothing is refused: there is nothing to see here.
            let _ = std::fs::remove_dir_all(dir);
            return;
        }
        // The thread's folder, what is shut below the case's own, and how.
        let cases = [
            ("read-only", "repo/shut/sub", "repo/shut/sub/.pill", 0o555),
            ("pill-shut", "repo/shut/sub", "repo/shut/sub/.pill", 0o000),
            ("folder-shut", "repo/shut/sub", "repo/shut/sub", 0o000),
            ("above-shut", "repo/shut/sub", "repo/shut", 0o000),
            ("worktree-shut", "tree", "tree", 0o000),
        ];
        for (case, folder, shut, how) in cases {
            for forget in [false, true] {
                let what = format!("{case}, removed: {forget}");
                let at = dir.join(format!("{case}-{forget}"));
                let (repo, elsewhere, folder, shut, data) = (at.join("repo"), at.join("elsewhere"), at.join(folder), at.join(shut), at.join("data"));
                git_folder(&repo.join(".git"));
                git_folder(&elsewhere.join(".git"));
                std::fs::create_dir_all(repo.join("shut/sub")).unwrap();
                worktree(&repo, &at.join("tree"));
                let (file, theirs) = (repo.join(".git/info/exclude"), elsewhere.join(".git/info/exclude"));
                std::fs::write(&file, "*.log\n").unwrap();
                let (sessions, done) = gone_on_in(&data, &folder);
                sessions.place_again("thr_open").unwrap();
                let goes_on = |thread: &str, folder: &Path| goes_on_in(&sessions, &data, thread, folder);
                goes_on("thr_beside", &repo);
                mode(&shut, how);
                let stays = |after: &str| assert_eq!(std::fs::read_to_string(&file).unwrap(), "*.log\n.pill/\n", "{what}: {after}");
                assert!(!sessions.unplace("thr_open", forget).unwrap(), "{what}: left there");
                assert_eq!(sessions.continued("thr_open").unwrap().is_none(), forget, "{what}");
                stays("its thread gone");
                assert!(sessions.unplace("thr_beside", true).unwrap(), "{what}");
                stays("another thread's copy taken away");
                goes_on("thr_elsewhere", &elsewhere);
                assert_eq!(std::fs::read_to_string(&theirs).unwrap(), ".pill/\n", "{what}");
                assert!(sessions.unplace("thr_elsewhere", false).unwrap(), "{what}");
                assert_eq!(std::fs::read_to_string(&theirs).unwrap(), "", "{what}: another repository's line goes");
                assert_eq!(unplace_all(&data).unwrap(), 0, "{what}");
                stays("uninstalled");
                mode(&shut, 0o755);
                assert!(done.placed.is_file(), "{what}: the copy is still there");
                // Gone by another's hand: the next thread to go takes the line with it.
                std::fs::remove_dir_all(folder.join(".pill")).unwrap();
                goes_on("thr_beside", &repo);
                assert!(sessions.unplace("thr_beside", false).unwrap(), "{what}");
                assert_eq!(std::fs::read_to_string(&file).unwrap(), "*.log\n", "{what}: the copy gone, the line goes");
                assert_eq!(noted(&sessions), 0, "{what}");
                assert!(left_behind(&sessions.db()).unwrap().is_empty(), "{what}");
            }
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A shut worktree inside another repository: its copy is in the
    /// repository the worktree is of, not in the one around it, and keeps that
    /// one's line.
    #[cfg(unix)]
    #[test]
    fn the_line_stays_for_a_shut_worktree_inside_another_repository() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("nested-shut").canonicalize().unwrap();
        for forget in [false, true] {
            let at = dir.join(forget.to_string());
            let (repo, around, elsewhere, data) = (at.join("repo"), at.join("around"), at.join("elsewhere"), at.join("data"));
            for repo in [&repo, &around, &elsewhere] {
                git_folder(&repo.join(".git"));
            }
            let tree = around.join("tree");
            worktree(&repo, &tree);
            let (file, theirs) = (repo.join(".git/info/exclude"), elsewhere.join(".git/info/exclude"));
            let (sessions, done) = gone_on_in(&data, &tree);
            // (The line is put in for another thread: the copy's repository is noted all the same.)
            goes_on_in(&sessions, &data, "thr_beside", &repo);
            sessions.place_again("thr_open").unwrap();
            let mode = |mode: u32| std::fs::set_permissions(&tree, std::fs::Permissions::from_mode(mode)).unwrap();
            mode(0o000);
            if std::fs::read_dir(&tree).is_ok() {
                // Run as root, nothing is refused: there is nothing to see here.
                mode(0o755);
                break;
            }
            assert_eq!(exclude_git(&tree), Ok(Some(around.join(".git"))), "shut, it is taken for a part of the one around it");
            // Its next turn begins while it is shut: nothing is placed or noted anew.
            sessions.place_again("thr_open").unwrap();
            let noted_in = placed_in(&sessions.db()).unwrap().remove(&*done.placed.to_string_lossy());
            assert_eq!(noted_in.as_deref(), repo.join(".git").to_str(), "the repository noted stays");
            assert!(!around.join(".git/info/exclude").exists(), "no line for the one around it");
            let stays = |after: &str| assert_eq!(std::fs::read_to_string(&file).unwrap(), ".pill/\n", "removed: {forget}: {after}");
            assert!(!sessions.unplace("thr_open", forget).unwrap(), "left there");
            stays("its thread gone");
            assert!(sessions.unplace("thr_beside", true).unwrap());
            stays("another thread's copy taken away");
            goes_on_in(&sessions, &data, "thr_elsewhere", &elsewhere);
            assert!(sessions.unplace("thr_elsewhere", true).unwrap());
            assert_eq!(std::fs::read_to_string(&theirs).unwrap(), "", "another repository's line goes");
            assert_eq!(unplace_all(&data).unwrap(), 0);
            stays("uninstalled");
            mode(0o755);
            assert!(done.placed.is_file(), "the copy is still there");
            std::fs::remove_dir_all(tree.join(".pill")).unwrap();
            goes_on_in(&sessions, &data, "thr_beside", &repo);
            assert!(sessions.unplace("thr_beside", true).unwrap());
            assert_eq!(std::fs::read_to_string(&file).unwrap(), "", "the copy gone, the line goes");
            assert!(left_behind(&sessions.db()).unwrap().is_empty());
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A copy an older node placed, its repository not noted, has it noted as
    /// its thread's next turn begins, once it can be seen: never the repository
    /// around a worktree that is shut, nor for a file that is the member's.
    #[cfg(unix)]
    #[test]
    fn a_copy_an_older_node_placed_has_its_repository_noted_at_the_next_turn() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("noted-later").canonicalize().unwrap();
        let (repo, around, data) = (dir.join("repo"), dir.join("around"), dir.join("data"));
        git_folder(&repo.join(".git"));
        git_folder(&around.join(".git"));
        let tree = around.join("tree");
        worktree(&repo, &tree);
        let (sessions, done) = gone_on_in(&data, &tree);
        sessions.place_again("thr_open").unwrap();
        sessions.db().execute("DELETE FROM placed_in", []).unwrap();
        let noted_in = || placed_in(&sessions.db()).unwrap().remove(&*done.placed.to_string_lossy()).map(PathBuf::from);
        let mode = |mode: u32| std::fs::set_permissions(&tree, std::fs::Permissions::from_mode(mode)).unwrap();
        mode(0o000);
        // (Run as root, nothing is refused.)
        let refused = std::fs::read_dir(&tree).is_err();
        if refused {
            sessions.place_again("thr_open").unwrap();
            assert_eq!(noted_in(), None, "shut, it is not told");
        }
        mode(0o755);
        sessions.place_again("thr_open").unwrap();
        assert_eq!(noted_in(), Some(repo.join(".git")));
        assert!(!around.join(".git/info/exclude").exists());

        sessions.db().execute("DELETE FROM placed_in", []).unwrap();
        std::fs::remove_file(&done.placed).unwrap();
        std::fs::write(&done.placed, "the member's\n").unwrap();
        sessions.place_again("thr_open").unwrap();
        assert_eq!(noted_in(), None, "not the node's copy");
        assert_eq!(std::fs::read_to_string(&done.placed).unwrap(), "the member's\n");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A worktree whose `.git` was damaged, or made to lead to a repository
    /// that does not name it back, since its copy was placed: the copy keeps
    /// its repository's line, noted there or (by an older node) not.
    #[test]
    fn the_line_stays_while_the_copys_repository_cannot_be_told() {
        let dir = scratch("untold").canonicalize().unwrap();
        for (case, older) in [("damaged", false), ("damaged", true), ("forged", false), ("forged", true)] {
            let what = format!("{case}, by an older node: {older}");
            let at = dir.join(format!("{case}-{older}"));
            let (repo, tree, elsewhere, data) = (at.join("repo"), at.join("tree"), at.join("elsewhere"), at.join("data"));
            git_folder(&repo.join(".git"));
            git_folder(&elsewhere.join(".git"));
            worktree(&repo, &tree);
            let (file, theirs) = (repo.join(".git/info/exclude"), elsewhere.join(".git/info/exclude"));
            let (sessions, done) = gone_on_in(&data, &tree);
            sessions.place_again("thr_open").unwrap();
            goes_on_in(&sessions, &data, "thr_beside", &repo);
            if older {
                sessions.db().execute("DROP TABLE placed_in", []).unwrap();
                sessions.db().execute_batch(SCHEMA).unwrap();
            }
            let was = std::fs::read(tree.join(".git")).unwrap();
            let leads_to = if case == "forged" { elsewhere.join(".git") } else { at.join("nowhere") };
            std::fs::write(tree.join(".git"), format!("gitdir: {}\n", leads_to.display())).unwrap();
            assert!(!matches!(exclude_git(&tree), Ok(Some(_))), "{what}");
            assert!(sessions.unplace("thr_beside", true).unwrap(), "{what}");
            assert!(done.placed.is_file(), "{what}");
            assert_eq!(std::fs::read_to_string(&file).unwrap(), ".pill/\n", "{what}: the line stays");
            if !older {
                goes_on_in(&sessions, &data, "thr_elsewhere", &elsewhere);
                assert!(sessions.unplace("thr_elsewhere", true).unwrap(), "{what}");
                assert_eq!(std::fs::read_to_string(&theirs).unwrap(), "", "{what}: another repository's line goes");
            }
            std::fs::write(tree.join(".git"), was).unwrap();
            if older {
                // Uninstalled with the file an older node left: it has no such
                // table, and a removed thread's copy, gone since, is remembered.
                let gone = repo.join("sub/.pill/past.jsonl");
                sessions.db().execute("INSERT INTO left_behind (placed, folder) VALUES (?1, ?2)", [&gone, &repo.join("sub")].map(|path| path.to_str().unwrap())).unwrap();
                sessions.db().execute("DROP TABLE placed_in", []).unwrap();
                assert_eq!(unplace_all(&data).unwrap(), 1, "{what}");
                assert!(left_behind(&sessions.db()).unwrap().is_empty(), "{what}: the one gone is forgotten");
            } else {
                assert!(sessions.unplace("thr_open", true).unwrap(), "{what}");
                assert!(placed_in(&sessions.db()).unwrap().is_empty(), "{what}: nothing noted of a copy taken away");
            }
            assert_eq!(std::fs::read_to_string(&file).unwrap(), "", "{what}: the line goes with the copy");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A copy on a disk that is not there as its thread is removed is
    /// remembered, whatever goes in another repository meanwhile: with the
    /// disk back, it keeps its line until it is gone.
    #[test]
    fn a_copy_on_a_disk_that_is_not_there_is_remembered_until_it_is_gone() {
        let dir = scratch("unplugged").canonicalize().unwrap();
        for older in [false, true] {
            let at = dir.join(older.to_string());
            let (disk, unplugged, elsewhere, data) = (at.join("disk"), at.join("unplugged"), at.join("elsewhere"), at.join("data"));
            let repo = disk.join("repo");
            git_folder(&repo.join(".git"));
            git_folder(&elsewhere.join(".git"));
            std::fs::create_dir_all(repo.join("sub")).unwrap();
            let (file, theirs) = (repo.join(".git/info/exclude"), elsewhere.join(".git/info/exclude"));
            let (sessions, done) = gone_on_in(&data, &repo);
            sessions.place_again("thr_open").unwrap();
            if older {
                sessions.db().execute("DELETE FROM placed_in", []).unwrap();
            }
            std::fs::rename(&disk, &unplugged).unwrap();
            assert!(!sessions.unplace("thr_open", true).unwrap(), "not found, so not taken away");
            let remembered = || left_behind(&sessions.db()).unwrap().into_iter().map(|copy| copy.placed).collect::<Vec<_>>();
            assert_eq!(remembered(), std::slice::from_ref(&done.placed), "by an older node: {older}");
            goes_on_in(&sessions, &data, "thr_elsewhere", &elsewhere);
            assert!(sessions.unplace("thr_elsewhere", true).unwrap());
            assert_eq!(std::fs::read_to_string(&theirs).unwrap(), "", "another repository's line goes");
            assert_eq!(remembered(), std::slice::from_ref(&done.placed), "by an older node: {older}: and the copy is still remembered");

            std::fs::rename(&unplugged, &disk).unwrap();
            goes_on_in(&sessions, &data, "thr_beside", &repo.join("sub"));
            assert!(sessions.unplace("thr_beside", true).unwrap());
            assert!(done.placed.is_file());
            assert_eq!(std::fs::read_to_string(&file).unwrap(), ".pill/\n", "the copy is there again: the line stays");
            std::fs::remove_dir_all(repo.join(".pill")).unwrap();
            goes_on_in(&sessions, &data, "thr_beside", &repo.join("sub"));
            assert!(sessions.unplace("thr_beside", true).unwrap());
            assert_eq!(std::fs::read_to_string(&file).unwrap(), "", "the copy gone, the line goes");
            assert!(remembered().is_empty() && placed_in(&sessions.db()).unwrap().is_empty());
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A copy in a worktree on a disk that is not there, its repository on one
    /// that is, keeps its line whatever goes in the repository meanwhile, its
    /// thread archived or removed, and as the node is uninstalled: git still
    /// has a record of the worktree. That holds for a record that names it from
    /// where the record is, and where the disk leaves an empty folder. The line
    /// goes with the record (`git worktree remove`), or once the worktree is
    /// there and the copy is not.
    #[test]
    fn the_line_stays_for_a_worktree_on_a_disk_that_is_not_there() {
        let dir = scratch("tree-unplugged").canonicalize().unwrap();
        for (case, forget, noted_then) in [("whole", true, true), ("whole", false, true), ("relative", true, true), ("emptied", true, true), ("whole", true, false)] {
            for removed in [true, false] {
                let what = format!("{case}, thread removed: {forget}, noted: {noted_then}, worktree removed: {removed}");
                let at = dir.join(format!("{case}-{forget}-{noted_then}-{removed}"));
                let (repo, disk, unplugged, data) = (at.join("repo"), at.join("disk"), at.join("unplugged"), at.join("data"));
                git_folder(&repo.join(".git"));
                let tree = disk.join("tree");
                worktree(&repo, &tree);
                let record = repo.join(".git/worktrees/tree");
                if case == "relative" {
                    std::fs::write(record.join("gitdir"), "../../../../disk/tree/.git\n").unwrap();
                }
                let file = repo.join(".git/info/exclude");
                let (sessions, done) = gone_on_in(&data, &tree);
                sessions.place_again("thr_open").unwrap();
                if !noted_then {
                    sessions.db().execute("DELETE FROM placed_in", []).unwrap();
                }
                let beside = |after: &str, line: &str| {
                    goes_on_in(&sessions, &data, "thr_beside", &repo);
                    assert!(sessions.unplace("thr_beside", true).unwrap(), "{what}");
                    assert_eq!(std::fs::read_to_string(&file).unwrap(), line, "{what}: {after}");
                };
                let remembered = || left_behind(&sessions.db()).unwrap().len();

                std::fs::rename(&disk, &unplugged).unwrap();
                if case == "emptied" {
                    std::fs::create_dir_all(&tree).unwrap();
                }
                assert!(!sessions.unplace("thr_open", forget).unwrap(), "{what}: not found, so not taken away");
                beside("its disk not there", ".pill/\n");
                // Nor is it forgotten where the line is not the node's to take out.
                sessions.db().execute("DELETE FROM excluded", []).unwrap();
                beside("the line the member's", ".pill/\n");
                assert_eq!(remembered(), usize::from(forget), "{what}: the copy is still remembered");
                sessions.db().execute("INSERT INTO excluded (file) VALUES (?1)", [file.to_str().unwrap()]).unwrap();
                assert_eq!(unplace_all(&data).unwrap(), 0, "{what}");
                assert_eq!(std::fs::read_to_string(&file).unwrap(), ".pill/\n", "{what}: uninstalled");

                if removed {
                    std::fs::remove_dir_all(&record).unwrap();
                } else {
                    let _ = std::fs::remove_dir_all(&disk);
                    std::fs::rename(&unplugged, &disk).unwrap();
                    beside("its disk there again", ".pill/\n");
                    assert!(done.placed.is_file(), "{what}");
                    std::fs::remove_dir_all(tree.join(".pill")).unwrap();
                }
                beside("the copy gone", "");
                // (Where none was noted, nothing says which repository one gone with its worktree was in.)
                assert_eq!(remembered(), usize::from(forget && removed && !noted_then), "{what}");
            }
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A submodule's git folder, checked out at `name` in the worktree `tree` of
    /// `repo`, as git makes one: in the worktree's own git folder.
    fn submodule_in(repo: &Path, tree: &Path, name: &str) -> (PathBuf, PathBuf) {
        let git = repo.join(".git/worktrees").join(tree.file_name().unwrap()).join("modules").join(name);
        git_folder(&git);
        let sub = tree.join(name);
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(sub.join(".git"), format!("gitdir: {}\n", git.display())).unwrap();
        (sub, git)
    }

    /// A copy in a submodule of a worktree on a disk that is not there keeps
    /// its line, and is remembered, as one in the worktree itself: the
    /// submodule's git folder is in the worktree's record, on the repository's
    /// disk, and has no record of its own. The line goes once the worktree is
    /// there and the copy is not.
    #[test]
    fn the_line_stays_for_a_submodule_of_a_worktree_on_a_disk_that_is_not_there() {
        let dir = scratch("sub-unplugged").canonicalize().unwrap();
        for name in ["sub", "libs/sub"] {
            for (forget, noted_then) in [(true, true), (false, true), (true, false)] {
                let what = format!("{name}, thread removed: {forget}, noted: {noted_then}");
                let at = dir.join(format!("{}-{forget}-{noted_then}", name.replace('/', "-")));
                let (repo, disk, unplugged, data) = (at.join("repo"), at.join("disk"), at.join("unplugged"), at.join("data"));
                git_folder(&repo.join(".git"));
                let tree = disk.join("tree");
                worktree(&repo, &tree);
                let (sub, git) = submodule_in(&repo, &tree, name);
                assert_eq!(exclude_git(&sub), Ok(Some(git.clone())), "{what}");
                let file = git.join("info/exclude");
                let line = || std::fs::read_to_string(&file).unwrap();
                let (sessions, done) = gone_on_in(&data, &sub);
                sessions.place_again("thr_open").unwrap();
                std::fs::create_dir_all(sub.join("deeper")).unwrap();
                goes_on_in(&sessions, &data, "thr_beside", &sub.join("deeper"));
                assert_eq!(line(), ".pill/\n", "{what}");
                if !noted_then {
                    sessions.db().execute("DELETE FROM placed_in WHERE placed = ?1", [done.placed.to_str().unwrap()]).unwrap();
                }
                let remembered = |placed: &Path| left_behind(&sessions.db()).unwrap().iter().any(|copy| copy.placed == placed);

                std::fs::rename(&disk, &unplugged).unwrap();
                assert!(!sessions.unplace("thr_open", forget).unwrap(), "{what}: not found, so not taken away");
                assert!(!sessions.unplace("thr_beside", true).unwrap(), "{what}: nor the other");
                assert_eq!(line(), ".pill/\n", "{what}: its disk not there");
                assert_eq!(noted(&sessions), 1, "{what}");
                assert_eq!(remembered(&done.placed), forget, "{what}");
                assert!(remembered(&sub.join("deeper/.pill/past.jsonl")), "{what}");
                // Nor is it forgotten where the line is not the node's to take out.
                sessions.db().execute("DELETE FROM excluded", []).unwrap();
                release_exclude_of(&data, || sessions.db(), &git).unwrap();
                assert_eq!(remembered(&done.placed), forget, "{what}: the line the member's");
                sessions.db().execute("INSERT INTO excluded (file) VALUES (?1)", [file.to_str().unwrap()]).unwrap();
                assert_eq!(unplace_all(&data).unwrap(), 0, "{what}");
                assert_eq!(line(), ".pill/\n", "{what}: uninstalled");

                std::fs::rename(&unplugged, &disk).unwrap();
                assert!(done.placed.is_file(), "{what}");
                std::fs::remove_dir_all(sub.join("deeper")).unwrap();
                let beside = || {
                    std::fs::create_dir_all(sub.join("other")).unwrap();
                    goes_on_in(&sessions, &data, "thr_other", &sub.join("other"));
                    assert!(sessions.unplace("thr_other", true).unwrap(), "{what}");
                };
                beside();
                assert_eq!(line(), ".pill/\n", "{what}: its disk there again");
                std::fs::remove_dir_all(sub.join(".pill")).unwrap();
                beside();
                assert_eq!(line(), "", "{what}: the copy gone");
                assert!(left_behind(&sessions.db()).unwrap().is_empty(), "{what}");
            }
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A submodule in a thread's own worktree that the node removed is not taken
    /// for one on a disk that is not there, though the worktree's record, its
    /// git folder in it, is left: its line goes.
    #[test]
    fn the_line_goes_for_a_submodule_of_a_threads_own_worktree_the_node_removed() {
        let dir = scratch("sub-own").canonicalize().unwrap();
        for forget in [true, false] {
            let at = dir.join(forget.to_string());
            let (repo, data) = (at.join("repo"), at.join("data"));
            git_folder(&repo.join(".git"));
            let tree = data.join("threads/thr_01JD0000000000000000000041/tree");
            worktree(&repo, &tree);
            let (sub, git) = submodule_in(&repo, &tree, "sub");
            let (sessions, _) = gone_on_in(&data, &sub);
            sessions.place_again("thr_open").unwrap();
            let line = || std::fs::read_to_string(git.join("info/exclude")).unwrap();
            assert_eq!(line(), ".pill/\n");
            crate::git::remove_path(&tree).unwrap();
            assert!(!sessions.unplace("thr_open", forget).unwrap(), "gone with its worktree");
            assert_eq!((line().as_str(), noted(&sessions)), ("", 0), "thread removed: {forget}");
            assert!(left_behind(&sessions.db()).unwrap().is_empty(), "thread removed: {forget}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Only the records a git folder is in the `modules` of are around it.
    #[test]
    fn the_records_around_a_git_folder_are_those_it_is_a_submodule_in() {
        let around = |git: &str| records_around(Path::new(git)).map(|at| at.to_str().unwrap().to_owned()).collect::<Vec<_>>();
        assert_eq!(around("/r/.git/worktrees/t/modules/libs/a"), ["/r/.git/worktrees/t"]);
        assert_eq!(around("/r/.git/worktrees/t/modules/a/modules/b"), ["/r/.git/worktrees/t"]);
        assert_eq!(around("/r/.git/worktrees/t/modules/a/worktrees/u/modules/b"), ["/r/.git/worktrees/t/modules/a/worktrees/u", "/r/.git/worktrees/t"]);
        for none in ["/r/.git", "/r/.git/modules/a", "/r/.git/worktrees/t", "/home/worktrees/r/.git"] {
            assert!(around(none).is_empty(), "{none}");
        }
    }

    /// A copy being placed in a repository as another thread's is taken away
    /// there ends with the line that keeps it out of `git status`, whichever
    /// was first, as a thread is made to go on from a session and as its copy is
    /// placed again. That line is still the node's to take out.
    #[test]
    fn a_copy_placed_as_anothers_is_taken_away_keeps_its_line() {
        let dir = scratch("placed-meanwhile").canonicalize().unwrap();
        for again in [false, true] {
            for placed_first in [true, false] {
                let what = format!("placed again: {again}, placed first: {placed_first}");
                let at = dir.join(format!("{again}-{placed_first}"));
                let (repo, data, source) = (at.join("repo"), at.join("data"), at.join("sessions"));
                git_folder(&repo.join(".git"));
                std::fs::create_dir_all(repo.join("sub")).unwrap();
                std::fs::create_dir_all(&source).unwrap();
                std::fs::create_dir_all(&data).unwrap();
                std::fs::write(
                    source.join("s-1.session.jsonl"),
                    "{\"pill_session\":1,\"id\":\"s-1\",\"started_at\":\"2026-03-04T09:12:00Z\"}\n{\"from\":\"person\",\"text\":\"hello\"}\n",
                )
                .unwrap();
                let sessions = Arc::new(Sessions::open(&data).unwrap());
                let source = source.to_string_lossy().into_owned();
                sessions.index_now(&source, &SourceFormat::Open).unwrap();
                let folder = repo.to_string_lossy().into_owned();
                let copied = move |sessions: &Sessions| sessions.copy_for("thr_new", &source, "s-1", Some("codex"), Some(&folder)).unwrap();
                if again {
                    copied(&sessions);
                    assert!(sessions.unplace("thr_new", false).unwrap(), "{what}");
                }
                let place = move |sessions: &Sessions| {
                    if again {
                        sessions.place_again("thr_new").unwrap();
                    } else {
                        copied(sessions);
                    }
                };
                goes_on_in(&sessions, &data, "thr_beside", &repo.join("sub"));
                let take = |sessions: &Sessions| assert!(sessions.unplace("thr_beside", true).unwrap());
                let file = repo.join(".git/info/exclude");
                assert_eq!(std::fs::read_to_string(&file).unwrap(), ".pill/\n", "{what}");

                let other = sessions.clone();
                let meanwhile = if placed_first {
                    let meanwhile = at_race("line in", move || take(&other));
                    place(&sessions);
                    meanwhile
                } else {
                    let meanwhile = at_race("no copy left", move || place(&other));
                    take(&sessions);
                    meanwhile
                };
                meanwhile.try_recv().expect("the race point was not met").join().unwrap();

                assert!(repo.join(".pill/s-1.session.jsonl").is_file(), "{what}");
                assert!(!repo.join("sub/.pill").exists(), "{what}");
                assert_eq!(std::fs::read_to_string(&file).unwrap(), ".pill/\n", "{what}: the copy there has its line");
                assert_eq!(noted(&sessions), 1, "{what}: and it is the node's");
                assert!(sessions.unplace("thr_new", true).unwrap(), "{what}");
                assert_eq!(std::fs::read_to_string(&file).unwrap(), "", "{what}: none is left");
            }
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A thread's own worktree, in the node's folder, that the node removed
    /// with no git run (an Isolated VM writes its repository) is not taken for
    /// one on a disk that is not there, though git still has a record of it:
    /// the line goes as its thread is archived or removed, or, where no
    /// repository was noted for it, with the next copy taken away there or as
    /// the node is uninstalled. One whose way there is a link by now, or that is
    /// somewhere else in the thread's folder, may be on such a disk: its line
    /// stays.
    #[test]
    fn the_line_goes_with_a_threads_own_worktree_the_node_removed() {
        const OWN: &str = "threads/thr_01JD0000000000000000000041";
        let dir = scratch("tree-own").canonicalize().unwrap();
        let mut cases = vec![("removed", true), ("its folder too", true), ("elsewhere", false)];
        if cfg!(unix) {
            cases.push(("linked", false));
        }
        for (case, goes) in cases {
            for (forget, noted_then) in [(true, true), (false, true), (true, false), (false, false)] {
                for uninstalled in [true, false] {
                    let what = format!("{case}, thread removed: {forget}, noted: {noted_then}, uninstalled: {uninstalled}");
                    let at = dir.join(format!("{}-{forget}-{noted_then}-{uninstalled}", case.replace(' ', "-")));
                    let (repo, data) = (at.join("repo"), at.join("data"));
                    git_folder(&repo.join(".git"));
                    let tree = data.join(OWN).join(if case == "elsewhere" { "other" } else { "tree" });
                    worktree(&repo, &tree);
                    let file = repo.join(".git/info/exclude");
                    let (sessions, done) = gone_on_in(&data, &tree);
                    sessions.place_again("thr_open").unwrap();
                    assert!(done.placed.is_file(), "{what}");
                    assert_eq!(std::fs::read_to_string(&file).unwrap(), ".pill/\n", "{what}");
                    if !noted_then {
                        sessions.db().execute("DELETE FROM placed_in", []).unwrap();
                    }

                    crate::git::remove_path(&tree).unwrap();
                    if case == "its folder too" {
                        std::fs::remove_dir_all(data.join(OWN)).unwrap();
                    }
                    #[cfg(unix)]
                    if case == "linked" {
                        std::fs::remove_dir_all(data.join("threads")).unwrap();
                        std::os::unix::fs::symlink(at.join("unplugged"), data.join("threads")).unwrap();
                    }
                    assert!(repo.join(".git/worktrees").join(tree.file_name().unwrap()).join("gitdir").is_file(), "{what}: git still has its record");
                    assert!(!sessions.unplace("thr_open", forget).unwrap(), "{what}: gone with its worktree");
                    // (Where none was noted, nothing says which repository it was in.)
                    let at_once = goes && noted_then;
                    assert_eq!(std::fs::read_to_string(&file).unwrap(), if at_once { "" } else { ".pill/\n" }, "{what}: at once");
                    assert_eq!(noted(&sessions), i64::from(!at_once), "{what}: at once");
                    assert_eq!(left_behind(&sessions.db()).unwrap().len(), usize::from(forget && !at_once), "{what}: at once");
                    if uninstalled {
                        assert_eq!(unplace_all(&data).unwrap(), 0, "{what}");
                    } else {
                        goes_on_in(&sessions, &data, "thr_beside", &repo);
                        assert!(sessions.unplace("thr_beside", true).unwrap(), "{what}");
                        assert_eq!(left_behind(&sessions.db()).unwrap().len(), usize::from(forget && !at_once), "{what}");
                    }
                    assert_eq!(std::fs::read_to_string(&file).unwrap(), if goes { "" } else { ".pill/\n" }, "{what}");
                }
            }
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A thread whose own worktree is gone lets go of the line in the repository
    /// noted for its copy, and no other: not while another thread's copy is in
    /// that repository, nor where its git folder is gone, or is by now a link to
    /// one whose line is the member's. A thread archived that way and then gone on
    /// with has the line put back.
    #[test]
    fn a_thread_whose_worktree_is_gone_lets_go_of_the_line_where_its_copy_was_noted() {
        let dir = scratch("tree-gone-noted").canonicalize().unwrap();
        let mut cases = vec!["another copy", "repository gone", "again"];
        if cfg!(unix) {
            cases.push("linked");
        }
        for case in cases {
            for forget in [true, false] {
                let what = format!("{case}, thread removed: {forget}");
                let at = dir.join(format!("{}-{forget}", case.replace(' ', "-")));
                let (repo, data) = (at.join("repo"), at.join("data"));
                git_folder(&repo.join(".git"));
                let tree = data.join("threads/thr_01JD0000000000000000000041/tree");
                worktree(&repo, &tree);
                let file = repo.join(".git/info/exclude");
                let line = || std::fs::read_to_string(&file).unwrap();
                let (sessions, done) = gone_on_in(&data, &tree);
                sessions.place_again("thr_open").unwrap();
                assert_eq!(line(), ".pill/\n", "{what}");
                if case == "another copy" {
                    goes_on_in(&sessions, &data, "thr_beside", &repo);
                }
                crate::git::remove_path(&tree).unwrap();
                let moved = at.join("moved");
                if matches!(case, "repository gone" | "linked") {
                    std::fs::rename(repo.join(".git"), &moved).unwrap();
                }
                #[cfg(unix)]
                if case == "linked" {
                    std::os::unix::fs::symlink(&moved, repo.join(".git")).unwrap();
                }

                assert!(!sessions.unplace("thr_open", forget).unwrap(), "{what}: gone with its worktree");
                match case {
                    "another copy" => {
                        assert_eq!(line(), ".pill/\n", "{what}: the other's is there");
                        assert!(sessions.unplace("thr_beside", true).unwrap(), "{what}");
                        assert_eq!(line(), "", "{what}: none is left");
                    }
                    "again" => {
                        assert_eq!(line(), "", "{what}");
                        worktree(&repo, &tree);
                        sessions.place_again("thr_open").unwrap();
                        assert_eq!((done.placed.is_file(), line()), (!forget, if forget { "" } else { ".pill/\n" }.to_owned()), "{what}: gone on with");
                    }
                    _ => {
                        assert_eq!(std::fs::read_to_string(moved.join("info/exclude")).unwrap(), ".pill/\n", "{what}");
                        assert_eq!(noted(&sessions), 1, "{what}: still remembered");
                    }
                }
            }
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A thread archived, its copy taken away, and then removed leaves nothing
    /// to remember.
    #[test]
    fn a_copy_taken_away_before_its_thread_is_removed_is_not_remembered() {
        let dir = scratch("archived-removed").canonicalize().unwrap();
        let (repo, data) = (dir.join("repo"), dir.join("data"));
        git_folder(&repo.join(".git"));
        let (sessions, _) = gone_on_in(&data, &repo);
        sessions.place_again("thr_open").unwrap();
        std::fs::create_dir_all(repo.join("sub")).unwrap();
        goes_on_in(&sessions, &data, "thr_beside", &repo.join("sub"));
        assert!(sessions.unplace("thr_open", false).unwrap());
        assert!(!sessions.unplace("thr_open", true).unwrap(), "taken away already");
        assert!(left_behind(&sessions.db()).unwrap().is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A repository is told by which folder its git folder is, not by the
    /// words of its path: a disk that takes `REPO` for `repo` has it by both.
    /// (Where the disk tells them apart, only that two are not one is seen.)
    #[test]
    fn a_copys_repository_is_told_by_which_folder_it_is() {
        let dir = scratch("by-identity").canonicalize().unwrap();
        let (repo, other, shouted) = (dir.join("repo"), dir.join("other"), dir.join("REPO/.git"));
        git_folder(&repo.join(".git"));
        git_folder(&other.join(".git"));
        let placed = repo.join(".pill/past.jsonl");
        std::fs::create_dir_all(placed.parent().unwrap()).unwrap();
        std::fs::write(&placed, "{}\n").unwrap();
        for noted in [None, Some(repo.join(".git"))] {
            let copy = OpenCopy { folder: repo.clone(), placed: placed.clone(), git: noted };
            assert!(may_be_in(&dir, &repo.join(".git"), &copy));
            assert!(!may_be_in(&dir, &other.join(".git"), &copy));
            assert!(!was_in(&other.join(".git"), &copy));
            if shouted.is_dir() {
                assert!(may_be_in(&dir, &shouted, &copy), "the same folder by another name");
                assert!(was_in(&shouted, &copy));
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The line put in is not taken out through a link put there since, as
    /// the copy is taken away or the node is uninstalled.
    #[cfg(unix)]
    #[test]
    fn the_line_is_not_taken_out_through_a_link_put_there_since() {
        let dir = scratch("out-linked").canonicalize().unwrap();
        for uninstalled in [false, true] {
            let at = dir.join(uninstalled.to_string());
            let (repo, away, data) = (at.join("repo"), at.join("away"), at.join("data"));
            git_folder(&repo.join(".git"));
            std::fs::create_dir_all(&away).unwrap();
            let (sessions, _) = gone_on_in(&data, &repo);
            sessions.place_again("thr_open").unwrap();
            assert_eq!(std::fs::read_to_string(repo.join(".git/info/exclude")).unwrap(), ".pill/\n");
            assert_eq!(noted(&sessions), 1);
            std::fs::write(away.join("exclude"), "a\n.pill/\n").unwrap();
            std::fs::remove_dir_all(repo.join(".git/info")).unwrap();
            std::os::unix::fs::symlink(&away, repo.join(".git/info")).unwrap();
            if uninstalled {
                drop(sessions);
                assert_eq!(unplace_all(&data).unwrap(), 1);
            } else {
                assert!(sessions.unplace("thr_open", false).unwrap());
            }
            assert_eq!(std::fs::read_to_string(away.join("exclude")).unwrap(), "a\n.pill/\n");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A `.pill` made a link to elsewhere on the machine is not followed: no
    /// copy is placed where it leads, nor taken away from there, and the turn
    /// goes on. One that is a folder has the copy, the same file as the
    /// node's, and goes with it.
    #[cfg(unix)]
    #[test]
    fn a_copy_is_neither_placed_nor_taken_away_through_a_linked_pill_folder() {
        let dir = scratch("pill-linked").canonicalize().unwrap();
        let (folder, away) = (dir.join("folder"), dir.join("away"));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::create_dir_all(&away).unwrap();
        std::os::unix::fs::symlink(&away, folder.join(".pill")).unwrap();
        let (sessions, done) = gone_on_in(&dir.join("data"), &folder);
        sessions.place_again("thr_open").unwrap();
        assert!(std::fs::read_dir(&away).unwrap().next().is_none(), "nothing placed where the link leads");
        std::fs::hard_link(&done.copy, away.join("past.jsonl")).unwrap();
        assert!(!sessions.unplace("thr_open", false).unwrap());
        assert!(away.join("past.jsonl").exists(), "nothing taken away where the link leads");

        std::fs::remove_file(folder.join(".pill")).unwrap();
        sessions.place_again("thr_open").unwrap();
        assert!(same_file(&done.copy, &done.placed.symlink_metadata().unwrap()));
        assert!(placed_for(&dir.join("data"), "thr_open", &done.placed));
        assert!(sessions.unplace("thr_open", false).unwrap());
        assert!(!folder.join(".pill").exists(), "the folder the node made goes when empty");
        // Another's file of that name is left alone.
        std::fs::create_dir(folder.join(".pill")).unwrap();
        std::fs::write(&done.placed, "the member's\n").unwrap();
        assert!(!sessions.unplace("thr_open", false).unwrap());
        assert_eq!(std::fs::read_to_string(&done.placed).unwrap(), "the member's\n");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A worktree's line goes in the repository's own exclude file, and out of
    /// it again, as an older node noted it too (by way of the worktree's own
    /// git folder), and at an uninstall with the worktree gone.
    #[test]
    fn a_worktrees_line_goes_in_and_out_of_its_repositorys_exclude_file() {
        let dir = scratch("tree-line").canonicalize().unwrap();
        let (repo, tree, data) = (dir.join("repo"), dir.join("tree"), dir.join("data"));
        git_folder(&repo.join(".git"));
        worktree(&repo, &tree);
        let file = repo.join(".git/info/exclude");
        std::fs::write(&file, "*.log\n").unwrap();
        let (sessions, _) = gone_on_in(&data, &tree);
        let older = repo.join(".git/worktrees/tree/../../info/exclude");
        for by_older in [false, true] {
            sessions.place_again("thr_open").unwrap();
            assert_eq!(std::fs::read_to_string(&file).unwrap(), "*.log\n.pill/\n");
            if by_older {
                sessions.db().execute("UPDATE excluded SET file = ?1", [older.to_string_lossy()]).unwrap();
            }
            assert!(sessions.unplace("thr_open", false).unwrap());
            assert_eq!(std::fs::read_to_string(&file).unwrap(), "*.log\n", "noted by an older node: {by_older}");
            assert_eq!(noted(&sessions), 0);
        }
        sessions.place_again("thr_open").unwrap();
        sessions.db().execute("UPDATE excluded SET file = ?1", [older.to_string_lossy()]).unwrap();
        drop(sessions);
        std::fs::remove_dir_all(&tree).unwrap();
        std::fs::remove_dir_all(repo.join(".git/worktrees")).unwrap();
        unplace_all(&data).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "*.log\n");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Every harness's default settings, as shipped: each is a harness's
    /// settings, and where a sample session is shipped beside it, its layout
    /// reads it as the sample says. Nothing here names a harness.
    #[test]
    fn the_shipped_harness_settings_read_their_sample_sessions() {
        let shipped = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../harnesses");
        let check = |name: &str, head: &past::Head, entries: &[pill_proto::wire::PastEntry], expect: &Value| {
            assert_eq!(head.id, expect["id"].as_str().unwrap(), "{}", name);
            assert_eq!(head.title, expect["title"].as_str().unwrap(), "{}", name);
            assert_eq!(head.first, expect["first"].as_str().unwrap(), "{}", name);
            assert_eq!(head.folder.as_deref(), expect["folder"].as_str(), "{}", name);
            // Only the session's own line names its parent: a message's
            // `parentID` (the message it answers) is no session.
            assert_eq!(head.parent.as_deref(), expect["parent"].as_str(), "{}", name);
            let kinds: Vec<String> = entries
                .iter()
                .map(|entry| {
                    let from = match entry.from {
                        Some(pill_proto::wire::PastFrom::Person) => "person",
                        Some(pill_proto::wire::PastFrom::Agent) => "agent",
                        _ => "other",
                    };
                    let what = if entry.thinking.is_some() {
                        "thinking".to_owned()
                    } else if let Some(tool) = &entry.tool {
                        format!("action {tool}")
                    } else {
                        "text".to_owned()
                    };
                    format!("{from} {what}")
                })
                .collect();
            let wanted: Vec<String> = serde_json::from_value(expect["entries"].clone()).unwrap();
            assert_eq!(kinds, wanted, "{}: {entries:#?}", name);
            let action = entries.iter().find(|entry| entry.tool.is_some()).unwrap();
            assert!(action.output.as_deref().is_some_and(|output| !output.is_empty()), "{}: an action has its output: {action:?}", name);
        };
        let mut read = 0;
        for entry in std::fs::read_dir(&shipped).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_none_or(|ext| ext != "json") {
                continue;
            }
            // A file that names its body by where it is (`body_from`) is
            // given it, as the hub gives it before a node sees the table.
            let mut value: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
            for file in value.get_mut("files").and_then(Value::as_array_mut).into_iter().flatten() {
                if let Some(from) = file.as_object_mut().and_then(|file| file.remove("body_from")) {
                    let body = std::fs::read_to_string(shipped.join(from.as_str().unwrap())).unwrap();
                    file["body"] = Value::String(body);
                }
            }
            let table: pill_proto::wire::HarnessSettings = serde_json::from_value(value).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
            let file_name = path.file_stem().unwrap().to_string_lossy().into_owned();
            assert_eq!(table.harness, file_name, "{}", path.display());
            // A harness with no setup is the engine's to find and install.
            if let Some(setup) = table.setup.as_ref() {
                assert!(!setup.command.is_empty() && setup.install.as_ref().is_some_and(|install| !install.run.is_empty()), "{}", path.display());
            }
            let Some(shape) = table.sessions.as_ref() else {
                continue;
            };
            let samples = shipped.join("samples").join(&table.harness);
            let expect: Value = serde_json::from_str(&std::fs::read_to_string(shipped.join("samples").join(format!("{}.expect.json", table.harness))).unwrap()).unwrap();
            // A harness read through its own commands: a session as its
            // command prints it, in `<id>.json`.
            let (head, entries) = match &shape.commands {
                Some(commands) => {
                    let file = std::fs::read_dir(&samples).unwrap().next().unwrap().unwrap().path();
                    let id = file.file_stem().unwrap().to_string_lossy().into_owned();
                    let document: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
                    // The same session started from another: its parent is
                    // what its own info names.
                    if shape.parent_at.iter().any(|pick| pick.at == "/info/parentID") {
                        let mut child = document.clone();
                        child["info"]["parentID"] = Value::from("ses_theparent");
                        let lines = past::document_lines(&commands.lines_at, child);
                        assert_eq!(past::head_of_lines(shape, &lines, id.clone()).unwrap().parent.as_deref(), Some("ses_theparent"), "{}", table.harness);
                    }
                    let lines = past::document_lines(&commands.lines_at, document);
                    (past::head_of_lines(shape, &lines, id).unwrap(), past::entries_of_lines(shape, lines))
                }
                None => {
                    let found = walk(Kind::Shape(shape), &samples, &HashSet::new()).unwrap().found;
                    assert_eq!(found.len(), 1, "{}: {found:?}", table.harness);
                    let file = samples.join(&found[0].path);
                    (past::head(Kind::Shape(shape), &file, found[0].id.clone(), None).unwrap(), past::entries(Kind::Shape(shape), &file).unwrap())
                }
            };
            check(&table.harness, &head, &entries, &expect);
            // Sessions an earlier version kept in files: a sample of them in
            // `<harness>-storage`, read as one document each.
            if let Some(kept) = shape.commands.as_ref().and_then(|commands| commands.stored.as_ref().map(|kept| (commands, kept))) {
                let (commands, kept) = kept;
                let folder = shipped.join("samples").join(format!("{}-storage", table.harness));
                let kept = pill_proto::wire::StoredSessions { folder: folder.to_string_lossy().into_owned(), ..kept.clone() };
                let files = stored::session_files(&kept);
                assert_eq!(files.len(), 1, "{}: {files:?}", table.harness);
                let (id, path) = &files[0];
                let document = stored::document(&kept, id, path).unwrap();
                // The sample's answer names the message it answers: no
                // parent of the session's.
                assert!(document["messages"].as_array().unwrap().iter().any(|message| message["info"]["parentID"].is_string()), "{}", table.harness);
                let lines = past::document_lines(&commands.lines_at, document);
                let expect: Value = serde_json::from_str(&std::fs::read_to_string(shipped.join("samples").join(format!("{}-storage.expect.json", table.harness))).unwrap()).unwrap();
                check(&format!("{} (stored)", table.harness), &past::head_of_lines(shape, &lines, id.clone()).unwrap(), &past::entries_of_lines(shape, lines), &expect);
            }
            read += 1;
        }
        assert!(read >= 4, "the shipped harnesses read {read} sample sessions");
    }

    /// However large an entry, what goes to the hub is small enough for a
    /// frame: each part cut, and an entry still too big a note that says so.
    #[test]
    fn an_entry_of_any_size_fits_in_a_frame() {
        let size = |entry: &PastEntry| serde_json::to_vec(entry).unwrap().len();
        // A 20 MB field the open format does not name.
        let mut extra: PastEntry = serde_json::from_value(serde_json::json!({ "from": "agent", "text": "kept as it is" })).unwrap();
        extra.rest.insert("blob".into(), Value::from("y".repeat(20 << 20)));
        let fitted = fit(extra);
        assert!(size(&fitted) < 1 << 20, "{}", size(&fitted));
        assert_eq!(fitted.text.as_deref(), Some("kept as it is"));
        assert!(fitted.rest["pill_cut"].as_str().unwrap().contains("bytes of other fields left out"));
        // Each part cut, the cut said.
        let long = "z".repeat(20 << 20);
        let parts = PastEntry {
            text: Some(long.clone()),
            action: Some(long.clone()),
            tool: Some(long.clone()),
            name: Some(long.clone()),
            files: vec!["f".repeat(8 << 10); 1_000],
            ..PastEntry::default()
        };
        let fitted = fit(parts);
        assert!(size(&fitted) < 1 << 20, "{}", size(&fitted));
        assert!(fitted.text.as_deref().unwrap().ends_with("[cut]"));
        assert!(fitted.tool.as_deref().unwrap().len() <= NAME_MOST + 6);
        assert_eq!(fitted.files.len(), FILES_MOST);
        // Every long part at its most: over a megabyte, so a note goes.
        let all = PastEntry {
            from: Some(pill_proto::wire::PastFrom::Agent),
            at: Some(7),
            text: Some(long.clone()),
            thinking: Some(long.clone()),
            input: Some(long.clone()),
            output: Some(long.clone()),
            note: Some(long),
            ..PastEntry::default()
        };
        let fitted = fit(all);
        assert!(size(&fitted) < 1 << 20);
        assert_eq!((fitted.from, fitted.at, fitted.text.is_none()), (Some(pill_proto::wire::PastFrom::Agent), Some(7), true));
        assert!(fitted.note.as_deref().unwrap().contains("too large to keep on the hub"));
        // A cut in the middle of a character keeps the text whole.
        let mut wide = PastEntry { text: Some("é".repeat(ENTRY_PART_MOST)), ..PastEntry::default() };
        wide = fit(wide);
        assert!(wide.text.as_deref().unwrap().ends_with("[cut]"));
    }

    /// A newer version goes on from the entries last sent whole when it
    /// begins with them, or with all of them but the last.
    #[test]
    fn a_session_that_only_grew_goes_on_from_what_was_sent() {
        let dir = scratch("grew");
        let sessions = Sessions::open(&dir).unwrap();
        let said = |texts: &[&str]| -> Vec<PastEntry> { texts.iter().map(|text| PastEntry { text: Some((*text).into()), ..PastEntry::default() }).collect() };
        let first = Prepared::of(&said(&["one", "two", "thr"]));
        assert_eq!(sessions.goes_on_from("s", "a", 1, &first), (0, None), "never sent: from the start");
        sessions.sent_whole("s", "a", 1, &first);
        assert!(sessions.sent_lately("s", "a"));
        assert_eq!(sessions.goes_on_from("s", "a", 2, &Prepared::of(&said(&["one", "two", "thr", "four"]))), (3, Some(1)));
        assert_eq!(sessions.goes_on_from("s", "a", 2, &Prepared::of(&said(&["one", "two", "three", "four"]))), (2, Some(1)), "the last was written to");
        assert_eq!(sessions.goes_on_from("s", "a", 2, &Prepared::of(&said(&["ONE", "two", "thr", "four"]))), (0, None), "changed before its end");
        assert_eq!(sessions.goes_on_from("s", "a", 2, &Prepared::of(&said(&["one"]))), (0, None), "shorter");
        assert_eq!(sessions.goes_on_from("s", "a", 1, &first), (0, None), "the same version again: whole");
        sessions.forget_sent("s", "a");
        assert_eq!(sessions.goes_on_from("s", "a", 2, &Prepared::of(&said(&["one", "two", "thr", "four"]))), (0, None));
        let grown = Prepared::of(&said(&["one", "two", "thr", "four"]));
        // A version that could not be read: the hub drops what it held, so
        // the next one that only grew goes from the start.
        sessions.sent_whole("s", "a", 1, &first);
        sessions.failed("s", "a");
        assert_eq!(sessions.goes_on_from("s", "a", 3, &grown), (0, None), "nothing to go on from after a failed read");
        sessions.retry.lock().unwrap().clear();
        // A reconnect: what was sent whole above what the hub says it holds
        // may have been lost with the line, so it is not gone on from.
        let have = |version: u64| vec![pill_proto::wire::SourceHave { source: "s".into(), version }];
        sessions.sent_whole("s", "a", 5, &first);
        sessions.welcomed(&have(4));
        assert_eq!(sessions.goes_on_from("s", "a", 6, &grown), (0, None), "lost with the line");
        sessions.sent_whole("s", "a", 5, &first);
        sessions.welcomed(&have(5));
        assert_eq!(sessions.goes_on_from("s", "a", 6, &grown), (3, Some(5)), "the hub holds it: gone on from");
        sessions.welcomed(&[]);
        assert_eq!(sessions.goes_on_from("s", "a", 6, &grown), (0, None), "a source the hub holds nothing of");
        // A version starting to go: until it is all sent, nothing to go on from.
        sessions.sent_whole("s", "a", 5, &first);
        sessions.sending("s", "a");
        assert_eq!(sessions.goes_on_from("s", "a", 6, &grown), (0, None));
        // One that could not be read is due later, less often each time.
        sessions.failed("s", "b");
        assert!(sessions.due("s").is_empty());
        sessions.retry_now(&[pill_proto::wire::SourceRetry { source: "s".into(), sessions: vec!["b".into()] }]);
        assert_eq!(sessions.due("s"), ["b"]);
        sessions.failed("s", "b");
        assert_eq!(sessions.retry.lock().unwrap()[&("s".to_owned(), "b".to_owned())].tries, 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Two files that cannot be read are not the same file.
    #[test]
    fn files_are_the_same_only_when_both_are_read() {
        let dir = std::env::temp_dir().join(format!("pill-same-bytes-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b, other, none) = (dir.join("a"), dir.join("b"), dir.join("other"), dir.join("none"));
        for (at, text) in [(&a, "one"), (&b, "one"), (&other, "two")] {
            std::fs::write(at, text).unwrap();
        }
        assert!(same_bytes(&a, &b));
        for (left, right) in [(&a, &other), (&a, &none), (&none, &a), (&none, &none), (&dir, &dir)] {
            assert!(!same_bytes(left, right), "{} {}", left.display(), right.display());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_line_goes_in_once_and_only_the_nodes_own_comes_out() {
        let dir = scratch("line");
        let repo = dir.join("repo");
        git_folder(&repo.join(".git"));
        let file = repo.join(".git/info/exclude");
        let before = "# the person's own\n*.log\n";
        let placed = repo.join(".pill/past.jsonl");
        std::fs::write(&file, before).unwrap();
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(SCHEMA).unwrap();
        db.execute_batch(OPENED_BY).unwrap();
        exclude(|| &db, &repo, &placed).unwrap();
        exclude(|| &db, &repo, &placed).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), format!("{before}.pill/\n"));
        release_exclude(&dir, || &db, &repo).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), before, "back as it was");
        // A line the person had is theirs: never taken out.
        std::fs::write(&file, format!("{before}.pill/\n")).unwrap();
        exclude(|| &db, &repo, &placed).unwrap();
        release_exclude(&dir, || &db, &repo).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), format!("{before}.pill/\n"));
        // A repository with no exclude file yet gets one.
        let fresh = dir.join("fresh");
        git_folder(&fresh.join(".git"));
        std::fs::remove_dir(fresh.join(".git/info")).unwrap();
        exclude(|| &db, &fresh, &fresh.join(".pill/past.jsonl")).unwrap();
        assert_eq!(std::fs::read_to_string(fresh.join(".git/info/exclude")).unwrap(), ".pill/\n");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    const AGY_ID: &str = "3f2b9c1e-5d7a-4e8b-9c0d-1a2b3c4d5e6f";

    /// A scratch folder holding Antigravity's sample session (a SQLite file
    /// in rollback-journal mode), and an index that reads it by the shape
    /// Antigravity ships: the folder, the index, the session's file and the
    /// source's name.
    fn agy_sessions(name: &str) -> (PathBuf, Sessions, PathBuf, String) {
        let dir = scratch(name);
        let (data, root) = (dir.join("data"), dir.join("conversations"));
        std::fs::create_dir_all(&data).unwrap();
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join(format!("{AGY_ID}.db"));
        std::fs::write(&path, include_bytes!("../../../harnesses/samples/antigravity/3f2b9c1e-5d7a-4e8b-9c0d-1a2b3c4d5e6f.db")).unwrap();
        let manifest: Value = serde_json::from_str(include_str!("../../../harnesses/antigravity.json")).unwrap();
        let shape: SessionShape = serde_json::from_value(manifest["sessions"].clone()).unwrap();
        let sessions = Sessions::open(&data).unwrap();
        sessions.set_shapes(&[pill_proto::wire::HarnessSettings { harness: "antigravity".into(), sessions: Some(shape), ..Default::default() }]);
        (dir, sessions, path, root.to_string_lossy().into_owned())
    }

    /// A commit in place to a session kept as a SQLite file that leaves its
    /// size and time as they were (an `UPDATE` within one tick of a coarse
    /// clock) is read again, by its watch, by a walk of its folder and for
    /// its entries (never the ones read before the commit, kept for the next
    /// page); one stamped and not changed since is not. While this node
    /// holds it open no stamp is taken, and it is read each time until one
    /// is.
    #[test]
    fn a_sqlite_session_committed_in_place_at_the_same_time_is_read_again() {
        let (dir, sessions, path, name) = agy_sessions("agy-same-time");
        let root = PathBuf::from(&name);
        let agy = SourceFormat::Harness { harness: "antigravity".into() };
        assert_eq!(sessions.index_now(&name, &agy).unwrap(), 1);
        let shape = sessions.shape("antigravity").unwrap();
        let kind = Kind::Shape(&shape);
        let walked = || index_all(&sessions, &name, kind, &root).unwrap().changed;
        let watched = || index_files(&sessions, &name, kind, &root, HashSet::from([path.clone()])).unwrap();
        let folder = || sessions.known(&name).unwrap().into_values().next().unwrap().head.folder;
        assert_eq!(folder().as_deref(), Some("/home/someone/work"));
        assert_eq!(walked(), 0, "stamped: not read again");
        assert_eq!(watched(), 0);

        let commit_in_place = |sql: &str| {
            let before = std::fs::metadata(&path).unwrap();
            let db = Connection::open(&path).unwrap();
            assert_eq!(db.query_row("PRAGMA journal_mode", [], |row| row.get::<_, String>(0)).unwrap(), "delete");
            db.execute_batch(sql).unwrap();
            drop(db);
            std::fs::File::options().write(true).open(&path).unwrap().set_modified(before.modified().unwrap()).unwrap();
            let after = std::fs::metadata(&path).unwrap();
            assert_eq!((after.len(), mtime_of(&after)), (before.len(), mtime_of(&before)), "its size and time as they were");
        };
        commit_in_place("DELETE FROM trajectory_metadata_blob");
        assert_eq!(watched(), 1, "its watch reads it again");
        assert_eq!(folder(), None, "its head as committed");
        assert_eq!(watched(), 0);
        assert_eq!(walked(), 0);
        let read = || sessions.entries_of(&name, AGY_ID).unwrap();
        let on_disk = || past::entries(kind, &path).unwrap();
        let warm = read();
        assert!(Arc::ptr_eq(&warm, &read()), "stamped and not changed: the entries read last");
        commit_in_place("DELETE FROM steps WHERE step_type = 14");
        let after = read();
        assert!(!Arc::ptr_eq(&warm, &after), "never the entries read before the commit");
        assert!(after.len() < warm.len(), "the person's step gone");
        assert_eq!(*after, on_disk(), "its entries as committed");
        assert!(Arc::ptr_eq(&after, &read()), "stamped again: the entries read last");
        assert_eq!(walked(), 1, "a walk reads it again");
        assert_eq!(walked(), 0);

        let held = past::open_rows_db(&path, std::time::Instant::now() + Duration::from_secs(5)).unwrap();
        assert_eq!(walked(), 1, "held: no stamp");
        let warm = read();
        assert!(!Arc::ptr_eq(&warm, &read()), "held: its entries read each time");
        commit_in_place("DELETE FROM steps WHERE step_type = 15");
        let after = read();
        assert!(after.len() < warm.len(), "held: the agent's steps gone");
        assert_eq!(*after, on_disk(), "held: its entries as committed");
        assert_eq!(walked(), 1, "never skipped while held");
        drop(held);
        assert_eq!(walked(), 1, "let go of: stamped");
        assert_eq!(walked(), 0);
        let warm = read();
        assert!(Arc::ptr_eq(&warm, &read()), "let go of: the entries read last");
        drop(sessions);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A session kept as a SQLite file is refused a copy before its file is
    /// opened: its bytes alone are not the session, and opening and closing
    /// it raw would let go of the locks of this node's own connections to
    /// it. (A FIFO in its place would block any open.) Refused for that
    /// reason even where no folder is named and it says none it worked in.
    #[cfg(unix)]
    #[test]
    fn a_sqlite_session_is_refused_a_copy_before_its_file_is_opened() {
        use std::os::unix::ffi::OsStrExt;
        let (dir, sessions, path, name) = agy_sessions("agy-copy");
        let agy = SourceFormat::Harness { harness: "antigravity".into() };
        assert_eq!(sessions.index_now(&name, &agy).unwrap(), 1);
        let work = dir.join("work");
        std::fs::create_dir_all(&work).unwrap();
        std::fs::remove_file(&path).unwrap();
        let fifo = std::ffi::CString::new(path.as_os_str().as_bytes()).unwrap();
        // SAFETY: `fifo` is a valid NUL-terminated path that outlives the call.
        assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
        let sessions = Arc::new(sessions);
        let (tx, rx) = std::sync::mpsc::channel();
        let copying = sessions.clone();
        let folder = work.to_string_lossy().into_owned();
        let source = name.clone();
        std::thread::spawn(move || {
            let _ = tx.send(copying.copy_for("thr_copy", &source, AGY_ID, Some("antigravity"), Some(&folder)).map_err(|err| format!("{err:#}")));
            copying.db().execute("UPDATE files SET folder = NULL", []).unwrap();
            let _ = tx.send(copying.copy_for("thr_copy", &source, AGY_ID, None, None).map_err(|err| format!("{err:#}")));
        });
        for _ in 0..2 {
            let copied = rx.recv_timeout(Duration::from_secs(10)).expect("the session's file was opened");
            let err = copied.unwrap_err();
            assert!(err.contains("kept in a SQLite file"), "{err}");
        }
        assert!(!sessions.data.join("sessions").join("thr_copy").exists(), "nothing copied");
        assert!(sessions.continued("thr_copy").unwrap().is_none(), "nothing remembered");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A session kept as a SQLite file and reached through a symlink is
    /// sized with the log beside its target, where SQLite keeps it, never
    /// with one beside the link.
    #[cfg(unix)]
    #[test]
    fn a_linked_sqlite_session_is_sized_with_its_targets_log() {
        let (dir, sessions, path, _) = agy_sessions("agy-linked");
        let shape = sessions.shape("antigravity").unwrap();
        let kind = Kind::Shape(&shape);
        let elsewhere = dir.join("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        let link = elsewhere.join(path.file_name().unwrap());
        std::os::unix::fs::symlink(&path, &link).unwrap();
        let sized = |at: &Path| size_and_time(kind, at, &std::fs::metadata(at).unwrap());
        let store = std::fs::metadata(&path).unwrap().len();
        assert_eq!(sized(&link), sized(&path));
        assert_eq!(sized(&link).0, store, "no log yet");
        let mut log = path.clone().into_os_string();
        log.push("-wal");
        std::fs::write(&log, [1u8; 4096]).unwrap();
        assert_eq!(sized(&link), sized(&path), "sized as its target");
        assert_eq!(sized(&link).0, store + 4096, "with the log beside its target");
        std::fs::remove_file(&log).unwrap();
        std::fs::write(elsewhere.join(format!("{}-wal", path.file_name().unwrap().to_string_lossy())), [1u8; 4096]).unwrap();
        assert_eq!(sized(&link).0, store, "a log beside the link is none of SQLite's");
        let _ = std::fs::remove_dir_all(dir);
    }
}
