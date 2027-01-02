//! What jobs printed, kept on the hub's disk (`job-output.db`) beside the
//! record, so `job.output` reads a job's output after the hub restarted,
//! and after the hub's memory let it go.
//!
//! [`crate::jobs::Jobs`] keeps each job's newest `KEEP_BYTES` in memory as
//! it prints and hands this store snapshots of it: while it runs, every so
//! often (its partial output survives a hub that stops mid-run), and once
//! more when it ends, before its end is written to the record (a job the
//! record says ended always has its output here, none at all too). A
//! snapshot carries only the job's chunks this store has not yet taken,
//! each by its number (`seq`). They are added to those kept, and this store
//! alone cuts the front: it keeps each job's newest `DISK_KEEP_BYTES`, far
//! more than memory does, so what a long run printed early still reads.
//! Each snapshot has a version, one higher with every change to the job's
//! output; a write older than the one kept is never taken, so a slow
//! periodic write never undoes a newer one or a job's end.
//!
//! Jobs that ended are let go in two stages, oldest end first
//! ([`Retention`]): first their output is cut to its newest
//! `COMPACT_TAIL_BYTES` (what was printed in all, and where each byte kept
//! starts, stay as they were, so a read still answers, saying the front was
//! dropped); only long after is a job let go whole. One that runs never is
//! cut or let go. A hub that starts marks every job still open here as
//! ended (nothing runs it now), so what it printed stays readable and is
//! let go in its turn.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use pill_proto::reads::{JobOutputArgs, JobOutputFrom};
use pill_proto::sandbox_jobs::PackGit;
use pill_proto::wire::JobStream;
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use serde_json::{json, Value};

use crate::job_receipts::{DigestKey, RewriteStop};

/// What memory keeps of each job's output once it is on disk: its newest
/// bytes.
pub const KEEP_BYTES: usize = 512 * 1024;
/// What the disk keeps of each job's output, until it is cut to its tail
/// ([`Retention`]): its newest bytes.
pub const DISK_KEEP_BYTES: u64 = 8 * 1024 * 1024;
/// The most one read gives.
pub const READ_MOST: usize = 256 * 1024;
/// The most one read by a thread gives when it names no `max_bytes`: enough
/// for a failure and its summary, never a whole build's noise.
pub const AGENT_READ_DEFAULT: usize = 6 * 1024;
/// The most that default read's text takes once escaped in JSON, where a
/// terminal's control bytes take six each, with what each piece after the
/// first takes besides ([`PIECE_ESCAPED`]): past it, less is given.
pub const AGENT_READ_ESCAPED: usize = 8 * 1024;
/// The most a thread's read gives, whatever `max_bytes` it names.
pub const AGENT_READ_MOST: usize = 64 * 1024;
/// How many ended jobs' output is kept at least (cut to its tail or not).
pub const DISK_KEEP_JOBS: u64 = 4096;
/// How long an ended job's output is kept at least, past `DISK_KEEP_JOBS`.
pub const MIN_RETAIN_MS: i64 = 7 * 24 * 60 * 60 * 1000;
/// The most ended jobs kept, however young.
pub const DISK_HARD_MAX_JOBS: u64 = 32_768;
/// The most bytes of ended jobs' output kept, however young.
pub const DISK_HARD_MAX_BYTES: u64 = 1024 * 1024 * 1024;
/// What is left of an ended job's output once it is cut: its newest bytes.
pub const COMPACT_TAIL_BYTES: u64 = 16 * 1024;
/// How many ended jobs keep their output whole at least (up to
/// `DISK_KEEP_BYTES`), while under `DISK_FULL_MAX_BYTES`.
pub const DISK_FULL_KEEP_JOBS: u64 = 1024;
/// How long an ended job keeps its output whole at least, past
/// `DISK_FULL_KEEP_JOBS`, while under `DISK_FULL_MAX_BYTES`.
pub const FULL_MIN_RETAIN_MS: i64 = 24 * 60 * 60 * 1000;
/// The most bytes of full-size ended output (jobs keeping more than
/// `COMPACT_TAIL_BYTES`) kept, however young: past it, the oldest of them
/// are cut to their tail. Tails already cut do not count; with every job
/// at most a tail, this and `DISK_HARD_MAX_JOBS` tails fit in
/// `DISK_HARD_MAX_BYTES`.
pub const DISK_FULL_MAX_BYTES: u64 = 512 * 1024 * 1024;
/// The most jobs one prune cuts while only past `DISK_FULL_KEEP_JOBS` or
/// `DISK_FULL_MAX_BYTES`, so cutting a big backlog (a store opened after an
/// upgrade) never holds the writer for long; past `hard_max_bytes` it cuts
/// as many as it takes, before any job is let go.
pub const COMPACT_BATCH_MOST: usize = 64;

/// How much of each stream before a tail is read with it ([`tail_chunks`]):
/// longer than a link and the key it carries, and than any token with the
/// name that tells it, a bearer's of many claims too.
const TAIL_LEAD_BYTES: usize = 8 * 1024;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS job_output_meta (
    job_id TEXT PRIMARY KEY,
    total_end INTEGER NOT NULL,
    first_at INTEGER NOT NULL,
    kept_bytes INTEGER NOT NULL,
    ended INTEGER NOT NULL,
    ended_at_ms INTEGER,
    updated_at_ms INTEGER NOT NULL,
    version INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS job_output_chunks (
    job_id TEXT NOT NULL,
    seq INTEGER NOT NULL,
    at INTEGER NOT NULL,
    stream TEXT NOT NULL,
    text TEXT NOT NULL,
    PRIMARY KEY (job_id, seq),
    FOREIGN KEY (job_id) REFERENCES job_output_meta(job_id) ON DELETE CASCADE
);
CREATE INDEX IF NOT EXISTS job_output_meta_ended ON job_output_meta(ended, ended_at_ms, updated_at_ms);
CREATE INDEX IF NOT EXISTS job_output_meta_ended_kept ON job_output_meta(ended, kept_bytes, ended_at_ms);
";

/// The columns added since a table was first made (P0-B.1: where in Git a
/// job's folder was packed from, [`PackGit`]), each `(table, column,
/// type)`: added to a store made before them as it opens, empty (`NULL`)
/// on the rows it already held.
const ADDED_COLUMNS: &[(&str, &str, &str)] = &[
    ("job_output_meta", "git_head", "TEXT"),
    ("job_output_meta", "git_tree", "TEXT"),
    ("job_output_meta", "git_dirty", "INTEGER"),
    ("job_receipts", "git_head", "TEXT"),
    ("job_receipts", "git_tree", "TEXT"),
    ("job_receipts", "git_dirty", "INTEGER"),
    // Why a dirty folder read dirty ([`PackGit::dirty_paths`]), as a JSON
    // list of strings; empty where none was said.
    ("job_output_meta", "git_dirty_paths", "TEXT"),
    ("job_receipts", "git_dirty_paths", "TEXT"),
];

/// Adds each of [`ADDED_COLUMNS`] its table lacks; none twice.
fn add_missing_columns(conn: &Connection) -> rusqlite::Result<()> {
    for (table, column, kind) in ADDED_COLUMNS {
        let has: bool = conn.query_row(&format!("SELECT COUNT(*) FROM pragma_table_info('{table}') WHERE name = ?1"), [column], |row| row.get::<_, i64>(0)).map(|n| n > 0)?;
        if !has {
            conn.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} {kind}"))?;
        }
    }
    Ok(())
}

/// Where in Git a job's folder was packed from, as a row keeps it in its
/// `git_head`, `git_tree`, `git_dirty` and `git_dirty_paths` columns: none
/// where the first three are empty (a folder outside Git, a node from
/// before, a row from before); an unborn `HEAD` keeps only whether it was
/// dirty. Paths that do not read as a JSON list of strings read as none.
pub(crate) fn git_from_cols(head: Option<String>, tree: Option<String>, dirty: Option<i64>, dirty_paths: Option<String>) -> Option<PackGit> {
    if head.is_none() && tree.is_none() && dirty.is_none() {
        return None;
    }
    let dirty_paths = dirty_paths.and_then(|json| serde_json::from_str::<Vec<String>>(&json).ok()).unwrap_or_default();
    Some(PackGit { head, tree, dirty: dirty.is_some_and(|d| d != 0), dirty_paths })
}

/// The columns [`git_from_cols`] reads back, as a row keeps them.
pub(crate) type GitCols<'a> = (Option<&'a str>, Option<&'a str>, Option<i64>, Option<String>);

/// ... as [`git_from_cols`] reads them: `git_dirty_paths` empty (`NULL`)
/// where there are none.
pub(crate) fn git_cols(git: Option<&PackGit>) -> GitCols<'_> {
    match git {
        None => (None, None, None, None),
        Some(g) => (
            g.head.as_deref(),
            g.tree.as_deref(),
            Some(i64::from(g.dirty)),
            (!g.dirty_paths.is_empty()).then(|| serde_json::to_string(&g.dirty_paths).unwrap_or_default()),
        ),
    }
}

/// Says where in Git a job's folder was packed from on what `job.output`
/// or `job.find_verified` gives (`git_head`, `git_tree`, each where known,
/// and `git_dirty`, with `git_dirty_paths` where it says why); nothing at
/// all where it is not known.
pub fn attach_git(out: &mut Value, git: Option<&PackGit>) {
    let Some(git) = git else { return };
    if let Some(head) = &git.head {
        out["git_head"] = json!(head);
    }
    if let Some(tree) = &git.tree {
        out["git_tree"] = json!(tree);
    }
    out["git_dirty"] = json!(git.dirty);
    if !git.dirty_paths.is_empty() {
        out["git_dirty_paths"] = json!(git.dirty_paths);
    }
}

/// How much ended jobs' output is kept, in two stages. The oldest end goes
/// first; a job that runs is never cut or let go.
///
/// First, cut: ended jobs keeping more than `compact_tail_bytes` are cut to
/// their newest `compact_tail_bytes`, oldest end first, while the bytes
/// those jobs keep are past `full_max_bytes`, all ended jobs' bytes are
/// past `hard_max_bytes`, or while more than
/// `full_keep_jobs` keep more and they ended at least `full_min_retain_ms`
/// ago. A `compact_tail_bytes` of 0, or of `disk_keep_bytes` or more,
/// cuts none.
///
/// Then, let go: past the hard ceilings (`hard_max_jobs` jobs,
/// `hard_max_bytes` bytes) the oldest go, however young. Under them, the
/// oldest go while more than `keep_jobs` are kept and they ended at least
/// `min_retain_ms` ago.
///
/// Before either, every job, one that runs too, keeps at most its newest
/// `disk_keep_bytes`: what is past it is cut as more is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Retention {
    pub disk_keep_bytes: u64,
    pub keep_jobs: u64,
    pub min_retain_ms: i64,
    pub hard_max_jobs: u64,
    pub hard_max_bytes: u64,
    pub compact_tail_bytes: u64,
    pub full_keep_jobs: u64,
    pub full_min_retain_ms: i64,
    pub full_max_bytes: u64,
}

impl Default for Retention {
    fn default() -> Self {
        Retention {
            disk_keep_bytes: DISK_KEEP_BYTES,
            keep_jobs: DISK_KEEP_JOBS,
            min_retain_ms: MIN_RETAIN_MS,
            hard_max_jobs: DISK_HARD_MAX_JOBS,
            hard_max_bytes: DISK_HARD_MAX_BYTES,
            compact_tail_bytes: COMPACT_TAIL_BYTES,
            full_keep_jobs: DISK_FULL_KEEP_JOBS,
            full_min_retain_ms: FULL_MIN_RETAIN_MS,
            full_max_bytes: DISK_FULL_MAX_BYTES,
        }
    }
}

/// What one prune did: how many ended jobs' output was cut to its tail,
/// and how many jobs were let go whole.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pruned {
    pub compacted: usize,
    pub deleted: usize,
}

/// One piece of a job's output, by its number in the job.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredChunk {
    pub seq: u64,
    /// Where it starts, in bytes since the job's first.
    pub at: u64,
    pub stream: JobStream,
    pub text: String,
}

/// How a job's output stands, as the hub's memory has it, to be written.
/// `first_at`, `kept_bytes` and `min_seq` say what memory keeps of it, and
/// nothing of what this store does: it keeps more, and works out its own
/// ([`JobOutputStore::write`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub job: String,
    /// One higher with every change to the job's output.
    pub version: u64,
    /// Bytes printed in all.
    pub total_end: u64,
    /// Where the oldest byte memory keeps starts.
    pub first_at: u64,
    /// Bytes memory keeps.
    pub kept_bytes: u64,
    pub ended: bool,
    pub ended_at_ms: Option<i64>,
    /// The number of the oldest chunk memory keeps; None when it keeps none.
    pub min_seq: Option<u64>,
    /// The chunks not known to be written yet, oldest first. One that is
    /// written already is passed over.
    pub chunks: Vec<StoredChunk>,
    /// Where in Git its folder was packed from, once known: never unsaid by
    /// a snapshot that does not say it.
    pub git: Option<PackGit>,
}

/// A job's output as this store keeps it, to be taken back into memory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Loaded {
    pub version: u64,
    pub total_end: u64,
    /// Where the oldest byte kept here starts: `total_end` when none is.
    pub first_at: u64,
    /// The highest number a chunk kept here has; None when none is kept.
    pub newest: Option<u64>,
    /// The chunks kept here, oldest first: all of them, or as many as a read
    /// tells of ([`JobOutputStore::load_for`]).
    pub chunks: Vec<StoredChunk>,
    pub git: Option<PackGit>,
}

/// How a job stands in this store.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stands {
    pub ended: bool,
    pub ended_at_ms: Option<i64>,
    pub version: u64,
    pub total_end: u64,
}

/// What jobs printed, on disk.
pub struct JobOutputStore {
    /// Writes and prunes.
    conn: Mutex<Connection>,
    /// Reads, on a connection of their own: in WAL mode a reader never
    /// waits on the writer, so `job.output` is never held up by a write.
    reader: Mutex<Connection>,
    retention: Retention,
    /// What the digests of its receipts' commands are made with.
    digest_key: DigestKey,
    path: PathBuf,
    /// Whether its receipts are all kept under the hub's own key, so that
    /// its file may be rid of what they were written over
    /// ([`JobOutputStore::rewrite`]).
    cut: bool,
    rewriting: RewriteStop,
}

/// How long a write waits for another connection's.
const WRITE_WAIT: Duration = Duration::from_secs(5);
/// How long one waits while the file is rewritten, which lets nothing else
/// write until it is done: a job's last output and its receipt are written
/// once, never tried again, so they wait rather than fail.
const REWRITE_WAIT: Duration = Duration::from_secs(60 * 60);

/// Has the store's writer wait out a rewrite, until dropped.
struct WaitsOut<'a>(&'a JobOutputStore);

impl<'a> WaitsOut<'a> {
    fn of(store: &'a JobOutputStore) -> Result<WaitsOut<'a>, String> {
        store.conn().busy_timeout(REWRITE_WAIT).map_err(|err| err.to_string())?;
        Ok(WaitsOut(store))
    }
}

impl Drop for WaitsOut<'_> {
    fn drop(&mut self) {
        let _ = self.0.conn().busy_timeout(WRITE_WAIT);
    }
}

/// Now, in milliseconds since the epoch.
pub fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// The largest index at or below `at` that starts a character.
pub fn floor_char(text: &str, mut at: usize) -> usize {
    while at > 0 && !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

/// The smallest index at or above `at` that starts a character (the
/// text's length past its end).
pub fn ceil_char(text: &str, mut at: usize) -> usize {
    if at >= text.len() {
        return text.len();
    }
    while !text.is_char_boundary(at) {
        at += 1;
    }
    at
}

/// What a `job.output` read asks of a job's output: where from, how much
/// at most, and which lines ([`OutputQuery::from_args`] checks the asked
/// arguments into one).
#[derive(Clone, Debug)]
pub struct OutputQuery {
    /// The byte to read from (`head` only).
    pub after: u64,
    /// The most bytes to give, 1 to `READ_MOST`.
    pub max_bytes: usize,
    pub from: JobOutputFrom,
    /// Only the lines this matches, when given.
    pub grep: Option<LineMatcher>,
    /// A thread's read (no `grep`): the answer also says where it stands,
    /// from the head `more`, `remaining_bytes` and `truncated`, from the
    /// tail `start`, `truncated`, `more_earlier` and a `note` on reading
    /// earlier bytes.
    pub cursor: bool,
    /// A thread's read that named no `max_bytes`: also held to
    /// [`AGENT_READ_ESCAPED`], cut between lines where one ends in reach,
    /// and, where it was cut, with a `note` on reading more. It is the read
    /// of an explicit `max_bytes` that many bytes long, but for the note.
    pub bounded: bool,
}

/// What a line must hold to be kept: a text, matched as is, or a regular
/// expression (a text matched without case is one too, escaped).
#[derive(Clone, Debug)]
pub enum LineMatcher {
    Literal(String),
    Regex(regex::Regex),
}

/// The most characters a `grep` holds.
pub const GREP_MOST_CHARS: usize = 1_024;
/// The most a `regex` `grep`'s compiled program may take: small enough that
/// a pathological counted repetition (`[a-z]{0,4000}[^a-z]`) is refused when
/// it is compiled, never matched slowly over a job's whole output.
const GREP_NFA_SIZE_LIMIT: usize = 1 << 16;
/// The same for a text matched without case (escaped, so it holds no
/// repetition): room for `GREP_MOST_CHARS` characters, each folded.
const GREP_TEXT_NFA_SIZE_LIMIT: usize = 1 << 20;
/// The most a `grep`'s lazy DFA may cache as it matches.
const GREP_DFA_SIZE_LIMIT: usize = 1 << 20;

impl LineMatcher {
    /// Whether `line` (its line ending left out) is one to keep.
    pub fn is_match(&self, line: &str) -> bool {
        match self {
            LineMatcher::Literal(text) => line.contains(text.as_str()),
            LineMatcher::Regex(re) => re.is_match(line),
        }
    }
}

impl OutputQuery {
    /// Everything from byte `after`, as `job.output` read before it took
    /// any option.
    pub fn from_after(after: u64) -> OutputQuery {
        OutputQuery { after, max_bytes: READ_MOST, from: JobOutputFrom::Head, grep: None, cursor: false, bounded: false }
    }

    /// The asked arguments checked into a query, or why they cannot be
    /// read: the member's (and a client's) read ([`Self::from_args_for`]).
    pub fn from_args(args: &JobOutputArgs) -> Result<OutputQuery, String> {
        OutputQuery::from_args_for(args, false)
    }

    /// The asked arguments checked into a query for the member
    /// (`is_thread` false: up to [`READ_MOST`] from the head, as ever) or a
    /// thread: at most [`AGENT_READ_DEFAULT`] bytes, or the `max_bytes` it
    /// names up to [`AGENT_READ_MOST`]; its newest bytes when it names
    /// neither `after` nor `from`, else from the head; and, with no `grep`,
    /// a cursor on where the answer stands.
    pub fn from_args_for(args: &JobOutputArgs, is_thread: bool) -> Result<OutputQuery, String> {
        let (default_most, most) = if is_thread { (AGENT_READ_DEFAULT, AGENT_READ_MOST) } else { (READ_MOST, READ_MOST) };
        let max_bytes = match args.max_bytes {
            None => default_most,
            Some(0) => return Err("`max_bytes` must be at least 1".into()),
            Some(n) => (n as usize).min(most),
        };
        let from = match args.from {
            Some(from) => from,
            None if is_thread && args.after.is_none() => JobOutputFrom::Tail,
            None => JobOutputFrom::Head,
        };
        if from == JobOutputFrom::Tail && args.after.is_some_and(|after| after > 0) {
            return Err("`from: \"tail\"` cannot be combined with `after`".into());
        }
        let grep = match args.grep.as_deref() {
            None => {
                if args.regex {
                    return Err("`regex` requires `grep`".into());
                }
                if args.case_sensitive.is_some() {
                    return Err("`case_sensitive` requires `grep`".into());
                }
                None
            }
            Some("") => return Err("`grep` must not be empty".into()),
            Some(pat) if pat.chars().count() > GREP_MOST_CHARS => return Err(format!("`grep` is too long (at most {GREP_MOST_CHARS} characters)")),
            Some(pat) => {
                let sensitive = args.case_sensitive.unwrap_or_else(|| pat.chars().any(char::is_uppercase));
                let build = |pattern: &str, nfa: usize| {
                    regex::RegexBuilder::new(pattern).case_insensitive(!sensitive).size_limit(nfa).dfa_size_limit(GREP_DFA_SIZE_LIMIT).build()
                };
                Some(if args.regex {
                    LineMatcher::Regex(build(pat, GREP_NFA_SIZE_LIMIT).map_err(|err| format!("invalid `grep` regex: {err}"))?)
                } else if sensitive {
                    LineMatcher::Literal(pat.to_owned())
                } else {
                    LineMatcher::Regex(build(&regex::escape(pat), GREP_TEXT_NFA_SIZE_LIMIT).map_err(|err| format!("invalid `grep` text: {err}"))?)
                })
            }
        };
        let cursor = is_thread && grep.is_none();
        Ok(OutputQuery { after: args.after.unwrap_or(0), max_bytes, from, grep, cursor, bounded: is_thread && args.max_bytes.is_none() })
    }
}

/// What a job printed from byte `after`, as `job.output` gives it: at most
/// `READ_MOST` bytes, cut on character boundaries, from the chunks kept
/// (`at`, stream, text, oldest first) of a job that printed `end` bytes in
/// all. `dropped` says bytes past `after` are no longer kept. Memory and
/// disk read through [`read_chunks`] alone, so both answer alike.
pub fn slice_chunks<'a>(chunks: impl IntoIterator<Item = (u64, JobStream, &'a str)>, end: u64, after: u64) -> Value {
    read_chunks(chunks, end, &OutputQuery::from_after(after))
}

/// What a job printed, as `job.output` gives it for `query`, from the
/// chunks kept (`at`, stream, text, oldest first) of a job that printed
/// `end` bytes in all: `chunks`, `next` to read on from, `end` and
/// `dropped`, and with a `grep`, `truncated` (not every matching line
/// fit), and with a `cursor`, where the answer stands ([`OutputQuery`]).
/// Memory and disk read through this alone, so both answer alike.
///
/// The user part of every address, every link's key and a sandbox's own
/// token are cut from what is given ([`Cuts`]): output is cut as it is
/// printed, but what was kept before it was is not. Every number (`after`,
/// `max_bytes`, `next`, `end`) counts bytes as they are kept, so reading on
/// from `next` never skips nor repeats any.
pub fn read_chunks<'a>(chunks: impl IntoIterator<Item = (u64, JobStream, &'a str)>, end: u64, query: &OutputQuery) -> Value {
    let chunks: Vec<(u64, JobStream, &str)> = chunks.into_iter().collect();
    let cuts = &Cuts::of(&chunks);
    match (&query.grep, query.from) {
        (None, JobOutputFrom::Head) if !query.cursor => head_bytes(chunks, end, query.after, query.max_bytes, cuts),
        (None, JobOutputFrom::Tail) if !query.cursor => tail_bytes(chunks, end, query.max_bytes, None, cuts),
        // A thread's: what one stream printed in a row is one piece, however
        // many it came in, as each costs its JSON besides its text.
        (None, JobOutputFrom::Head) => {
            let runs = runs(chunks);
            let pieces = || runs.iter().map(|(at, stream, text)| (*at, *stream, text.as_ref()));
            let most = if query.bounded {
                let from = query.after;
                let unread = pieces().filter(|(at, _, text)| at + text.len() as u64 > from).map(|(at, stream, text)| (stream, &text[floor_char(text, from.saturating_sub(at) as usize)..]));
                bounded_front(unread, query.max_bytes).between_lines
            } else {
                query.max_bytes
            };
            let mut said = head_bytes(pieces(), end, query.after, most, cuts);
            let next = said["next"].as_u64().unwrap_or(end);
            let more = next < end;
            said["more"] = json!(more);
            said["remaining_bytes"] = json!(end.saturating_sub(next));
            said["truncated"] = json!(more);
            if query.bounded && more {
                said["note"] = json!(default_note(JobOutputFrom::Head));
            }
            said
        }
        (None, JobOutputFrom::Tail) => {
            let runs = runs(chunks);
            let pieces = || runs.iter().map(|(at, stream, text)| (*at, *stream, text.as_ref()));
            let most = if query.bounded { bounded_back(pieces().rev().map(|(_, stream, text)| (stream, text)), query.max_bytes).between_lines } else { query.max_bytes };
            // Its note steps back by the cap, never by the less this gave.
            let mut said = tail_bytes(pieces(), end, most, Some(query.max_bytes), cuts);
            if query.bounded {
                // Its note on the earlier bytes: only where some are left out.
                if let Some(earlier) = said["note"].as_str().map(str::to_owned) {
                    said["note"] = json!(format!("{earlier} {}", default_note(JobOutputFrom::Tail)));
                }
            }
            said
        }
        (Some(matcher), from) => {
            let mut said = grep_lines(chunks, end, query, matcher, cuts);
            if query.bounded && said["truncated"] == true {
                said["note"] = json!(default_note(from));
            }
            said
        }
    }
}

/// What a thread's read cut by its default cap says of reading more. `next`
/// reads on from the head alone: from the tail it is where the output ends.
fn default_note(from: JobOutputFrom) -> String {
    let on = match from {
        JobOutputFrom::Head => "continue with `next`, ",
        JobOutputFrom::Tail => "",
    };
    format!("thread default {AGENT_READ_DEFAULT} B: {on}narrow with `grep`, or pass `max_bytes` (up to {AGENT_READ_MOST})")
}

/// How many bytes of a text a bounded read gives: `most` as asked where the
/// whole text fits.
struct Fits {
    /// Whole characters within both caps.
    chars: usize,
    /// The same, cut back to between two lines, or `chars` where that is
    /// not to be done.
    between_lines: usize,
}

/// The most `c` takes in a JSON string (a backspace or a form feed, which
/// may be written in two, is counted as the other control characters are).
fn escaped_len(c: char) -> usize {
    match c {
        '"' | '\\' | '\n' | '\r' | '\t' => 2,
        c if c < ' ' => 6,
        c => c.len_utf8(),
    }
}

/// What each piece of an answer after the first takes besides its text:
/// `,{"stream":"stdout","text":""}`.
const PIECE_ESCAPED: usize = 30;

/// Whether `next`, given after `before`, is a piece of its own: lines of one
/// stream in a row are one ([`runs`], and [`grep_lines`]' answer).
fn parts_pieces(before: (JobStream, &str), next: (JobStream, &str)) -> bool {
    before.0 != next.0 || !before.1.ends_with('\n')
}

/// How much of the front of `pieces` (one after another) fits in `most`
/// bytes and [`AGENT_READ_ESCAPED`], ending past a line's end.
fn bounded_front<'a>(pieces: impl Iterator<Item = (JobStream, &'a str)>, most: usize) -> Fits {
    let (mut bytes, mut escaped, mut lines) = (0, 0, 0);
    let mut before: Option<(JobStream, &str)> = None;
    for piece in pieces {
        if before.is_some_and(|before| parts_pieces(before, piece)) {
            escaped += PIECE_ESCAPED;
        }
        before = Some(piece);
        for c in piece.1.chars() {
            if bytes + c.len_utf8() > most || escaped + escaped_len(c) > AGENT_READ_ESCAPED {
                return Fits { chars: bytes, between_lines: if lines > 0 { lines } else { bytes } };
            }
            bytes += c.len_utf8();
            escaped += escaped_len(c);
            if c == '\n' {
                lines = bytes;
            }
        }
    }
    Fits { chars: most, between_lines: most }
}

/// How much of the back of `pieces` (given last first) fits as
/// [`bounded_front`] says, starting where a line does only where that keeps
/// at least half of what fits: a long line before a short last one is given
/// in part, never left out for it.
fn bounded_back<'a>(pieces: impl Iterator<Item = (JobStream, &'a str)>, most: usize) -> Fits {
    let (mut bytes, mut escaped, mut lines) = (0, 0, 0);
    let mut after: Option<(JobStream, &str)> = None;
    for piece in pieces {
        if after.is_some_and(|after| parts_pieces(piece, after)) {
            escaped += PIECE_ESCAPED;
        }
        after = Some(piece);
        for c in piece.1.chars().rev() {
            // What was taken so far starts a line.
            if c == '\n' {
                lines = bytes;
            }
            if bytes + c.len_utf8() > most || escaped + escaped_len(c) > AGENT_READ_ESCAPED {
                return Fits { chars: bytes, between_lines: if lines * 2 >= bytes { lines } else { bytes } };
            }
            bytes += c.len_utf8();
            escaped += escaped_len(c);
        }
    }
    Fits { chars: most, between_lines: most }
}

/// A piece of what is kept that is said as something else.
#[derive(Debug, PartialEq, Eq)]
struct Cut {
    /// Where it starts and ends, in bytes since the job's first.
    at: u64,
    end: u64,
    /// What it is said as, where it starts.
    said: &'static str,
}

/// Where what is kept holds a key ([`pill_proto::link_tokens::cuts`]), each
/// alone, none crossing another, in the order they are kept. Found over a whole
/// stream before any of it is taken, so a key that a page, or a chunk, ends
/// in is cut in both.
struct Cuts(Vec<Cut>);

impl Cuts {
    fn of(chunks: &[(u64, JobStream, &str)]) -> Cuts {
        let mut cuts = Vec::new();
        for stream in [JobStream::Stdout, JobStream::Stderr] {
            let of_it = || chunks.iter().filter(|(_, of, _)| *of == stream);
            let whole: String = of_it().map(|(_, _, text)| *text).collect();
            let found = pill_proto::link_tokens::cuts(&whole);
            if found.is_empty() {
                continue;
            }
            // Each chunk, and where it starts in `whole`.
            let places: Vec<(usize, u64, usize)> = of_it()
                .scan(0, |from, (at, _, text)| {
                    let place = (*from, *at, text.len());
                    *from += text.len();
                    Some(place)
                })
                .collect();
            for cut in found {
                let first = places.partition_point(|(start, _, len)| start + len <= cut.start);
                for (n, (start, at, len)) in places[first..].iter().take_while(|(start, _, _)| *start < cut.end).enumerate() {
                    let (from, to) = (cut.start.max(*start) - start, cut.end.min(start + len) - start);
                    cuts.push(Cut { at: at + from as u64, end: at + to as u64, said: if n == 0 { cut.said } else { "" } });
                }
            }
        }
        cuts.sort_by_key(|cut| cut.at);
        Cuts(cuts)
    }

    /// `text`, kept at `at`, as it is given: each cut in it said as it is
    /// where it starts, and as nothing past that, so what is read in pages
    /// says it once.
    fn said<'a>(&self, at: u64, text: &'a str) -> std::borrow::Cow<'a, str> {
        let end = at + text.len() as u64;
        let first = self.0.partition_point(|cut| cut.end <= at);
        let mut within = self.0[first..].iter().take_while(|cut| cut.at < end).peekable();
        if within.peek().is_none() {
            return text.into();
        }
        let mut out = String::with_capacity(text.len());
        let mut from = 0;
        for cut in within {
            if cut.at >= at {
                let start = (cut.at - at) as usize;
                out.push_str(&text[from..start]);
                out.push_str(cut.said);
            }
            from = (cut.end.min(end) - at) as usize;
        }
        out.push_str(&text[from..]);
        out.into()
    }
}

/// From byte `after`, up to `most` bytes.
fn head_bytes<'a>(chunks: impl IntoIterator<Item = (u64, JobStream, &'a str)>, end: u64, after: u64, most: usize, cuts: &Cuts) -> Value {
    let mut chunks = chunks.into_iter().peekable();
    let first = chunks.peek().map_or(end, |c| c.0);
    let from = after.max(first);
    let mut given = 0usize;
    let mut out = Vec::new();
    let mut next = from;
    for (at, stream, text) in chunks {
        let stop_at = at + text.len() as u64;
        if stop_at <= from {
            continue;
        }
        // A character given past the cap (one wider than it, alone) leaves
        // no room: never less than none.
        let room = most.saturating_sub(given);
        if room == 0 {
            break;
        }
        let start = floor_char(text, (from.saturating_sub(at)) as usize);
        let mut stop = floor_char(text, (start + room).min(text.len()));
        if stop <= start && given == 0 && start < text.len() {
            // A cap smaller than the one character there: that character
            // all the same, so reading on always gets somewhere.
            stop = ceil_char(text, start + 1);
        }
        if stop <= start {
            break;
        }
        given += stop - start;
        next = at + stop as u64;
        let said = cuts.said(at + start as u64, &text[start..stop]);
        if !said.is_empty() {
            out.push(json!({ "stream": stream, "text": said }));
        }
        if stop < text.len() {
            break;
        }
    }
    json!({ "chunks": out, "next": next, "end": end, "dropped": first > after })
}

/// The newest `most` bytes kept, starting on a character boundary (never
/// more than `most`). With a `cursor`, also `start` (the first byte
/// given), whether anything before it is left out (`truncated`) or still
/// kept to be read (`more_earlier`), and a `note` on reading it from
/// `cursor` bytes before `start`.
///
/// `truncated` says the same in every cursor read: this answer is not all
/// the job printed. Here that is output before `start`; from the head,
/// output past `next`.
fn tail_bytes<'a>(chunks: impl IntoIterator<Item = (u64, JobStream, &'a str)>, end: u64, most: usize, cursor: Option<usize>, cuts: &Cuts) -> Value {
    let chunks: Vec<(u64, JobStream, &str)> = chunks.into_iter().collect();
    let first = chunks.first().map_or(end, |c| c.0);
    let wanted = end.saturating_sub(most as u64);
    let from = wanted.max(first);
    let mut out = Vec::new();
    let mut given_from: Option<u64> = None;
    for (at, stream, text) in chunks {
        if at + text.len() as u64 <= from {
            continue;
        }
        let start = ceil_char(text, (from.saturating_sub(at)) as usize);
        if start >= text.len() {
            continue;
        }
        given_from.get_or_insert(at + start as u64);
        let said = cuts.said(at + start as u64, &text[start..]);
        if !said.is_empty() {
            out.push(json!({ "stream": stream, "text": said }));
        }
    }
    let mut said = json!({ "chunks": out, "next": end, "end": end, "dropped": first > wanted });
    if let Some(back) = cursor {
        let start = given_from.unwrap_or(end);
        said["start"] = json!(start);
        said["truncated"] = json!(start > 0);
        said["more_earlier"] = json!(start > first);
        if start > first {
            let earlier = start.saturating_sub(back as u64).max(first);
            said["note"] = json!(format!("The newest {} of {end} bytes. Earlier: after={earlier} (then its next), or after=0 with from=\"head\" from the start.", end - start));
        }
    }
    said
}

/// One line of output (its line ending kept), where it starts.
struct Line<'a> {
    at: u64,
    stream: JobStream,
    text: &'a str,
}

/// Chunks of one stream that follow each other byte for byte, joined, so a
/// line printed across several chunks reads as one.
fn runs<'a>(chunks: impl IntoIterator<Item = (u64, JobStream, &'a str)>) -> Vec<(u64, JobStream, std::borrow::Cow<'a, str>)> {
    let mut runs: Vec<(u64, JobStream, std::borrow::Cow<'a, str>)> = Vec::new();
    for (at, stream, text) in chunks {
        if text.is_empty() {
            continue;
        }
        if let Some((run_at, run_stream, run_text)) = runs.last_mut() {
            if *run_stream == stream && *run_at + run_text.len() as u64 == at {
                run_text.to_mut().push_str(text);
                continue;
            }
        }
        runs.push((at, stream, std::borrow::Cow::Borrowed(text)));
    }
    runs
}

/// The lines matching `query`'s `grep`: from the head, those from `after`
/// on, until `max_bytes` (`next` where the first left out starts); from
/// the tail, the newest that fit. A line is matched as it is given, so no
/// `grep` tells what a cut in it hides.
fn grep_lines<'a>(chunks: impl IntoIterator<Item = (u64, JobStream, &'a str)>, end: u64, query: &OutputQuery, matcher: &LineMatcher, cuts: &Cuts) -> Value {
    let from = query.from;
    let runs = runs(chunks);
    let first = runs.first().map_or(end, |r| r.0);
    let start_at = match from {
        JobOutputFrom::Head => query.after.max(first),
        JobOutputFrom::Tail => first,
    };
    if from == JobOutputFrom::Head && start_at >= end {
        return json!({ "chunks": [], "next": start_at, "end": end, "dropped": first > query.after, "truncated": false });
    }
    let mut lines = Vec::new();
    for (at, stream, text) in &runs {
        let text: &str = text;
        if *at + text.len() as u64 <= start_at {
            continue;
        }
        let mut line_at = floor_char(text, (start_at.saturating_sub(*at)) as usize);
        // A line `after` cuts into (a page that stopped inside one too long
        // for its cap) is matched whole and given from `after` on, so
        // reading on from `next` gives the rest of it.
        let mut line_start = text[..line_at].rfind('\n').map_or(0, |i| i + 1);
        for line in text[line_at..].split_inclusive('\n') {
            let whole = cuts.said(at + line_start as u64, &text[line_start..line_at + line.len()]);
            if matcher.is_match(whole.trim_end_matches(['\r', '\n'])) {
                lines.push(Line { at: at + line_at as u64, stream: *stream, text: line });
            }
            line_at += line.len();
            line_start = line_at;
        }
    }
    // Whole lines are taken below, so the caps alone count here.
    let most = match from {
        _ if !query.bounded => query.max_bytes,
        JobOutputFrom::Head => bounded_front(lines.iter().map(|line| (line.stream, line.text)), query.max_bytes).chars,
        JobOutputFrom::Tail => bounded_back(lines.iter().rev().map(|line| (line.stream, line.text)), query.max_bytes).chars,
    };
    let mut given = 0usize;
    let mut truncated = false;
    let mut taken: Vec<(JobStream, std::borrow::Cow<'_, str>)> = Vec::new();
    let (next, dropped) = match from {
        JobOutputFrom::Head => {
            let mut next = end;
            for (i, line) in lines.iter().enumerate() {
                if given + line.text.len() <= most {
                    given += line.text.len();
                    taken.push((line.stream, cuts.said(line.at, line.text)));
                    continue;
                }
                if given == 0 {
                    // One line longer than the cap: its front, and the rest
                    // read on from where it stopped. A cap narrower than its
                    // first character gives that character whole, which may
                    // be the whole line: then only a later line is more.
                    let mut stop = floor_char(line.text, most);
                    if stop == 0 {
                        stop = ceil_char(line.text, 1);
                    }
                    taken.push((line.stream, cuts.said(line.at, &line.text[..stop])));
                    let rest = stop < line.text.len();
                    let later = lines.get(i + 1);
                    truncated = rest || later.is_some();
                    next = match (rest, later) {
                        (true, _) => line.at + stop as u64,
                        (false, Some(later)) => later.at,
                        (false, None) => end,
                    };
                } else {
                    truncated = true;
                    next = line.at;
                }
                break;
            }
            (next, first > query.after)
        }
        JobOutputFrom::Tail => {
            for line in lines.iter().rev() {
                if given + line.text.len() <= most {
                    given += line.text.len();
                    taken.push((line.stream, cuts.said(line.at, line.text)));
                    continue;
                }
                truncated = true;
                if given == 0 {
                    // One line longer than the cap: its end.
                    let start = ceil_char(line.text, line.text.len().saturating_sub(most));
                    if start < line.text.len() {
                        taken.push((line.stream, cuts.said(line.at + start as u64, &line.text[start..])));
                    }
                }
                break;
            }
            taken.reverse();
            (end, first > 0)
        }
    };
    // Lines of one stream in a row as one chunk, never two pieces glued
    // where no line ended between them.
    let mut out: Vec<(JobStream, String)> = Vec::new();
    for (stream, text) in taken.into_iter().filter(|(_, text)| !text.is_empty()) {
        match out.last_mut() {
            Some((last_stream, last)) if *last_stream == stream && last.ends_with('\n') => last.push_str(&text),
            _ => out.push((stream, text.into_owned())),
        }
    }
    let out: Vec<Value> = out.into_iter().map(|(stream, text)| json!({ "stream": stream, "text": text })).collect();
    json!({ "chunks": out, "next": next, "end": end, "dropped": dropped, "truncated": truncated })
}

/// The last `most` bytes of what a job printed, from its chunks kept
/// (oldest first), stdout and stderr in the order printed, starting on a
/// character boundary: what a failed job's end wake shows of it. Memory
/// and disk read through this alone, so both answer alike.
///
/// The user part of every address and every key and token in it are cut
/// ([`pill_proto::link_tokens::cuts`]) as [`read_chunks`] cuts them: each
/// stream alone, so what stderr printed in the middle of a token on stdout
/// neither hides it nor is taken for it. [`TAIL_LEAD_BYTES`] more of each
/// stream are read before the tail for what tells a token that the tail
/// starts inside of, and none of that is ever shown, however much was cut
/// after it: it may itself start inside of a token whose name was not read.
pub fn tail_chunks<'a>(chunks: impl DoubleEndedIterator<Item = (JobStream, &'a str)>, most: usize) -> String {
    // Newest first, each with where it starts, counted back from the end.
    let mut taken: Vec<(usize, JobStream, &str)> = Vec::new();
    let mut back = 0usize;
    // How much of each stream is read before the tail.
    let (mut out, mut err) = (0usize, 0usize);
    for (stream, text) in chunks.rev() {
        let lead = if stream == JobStream::Stdout { &mut out } else { &mut err };
        // All of it that is in the tail, and no more before it than is read.
        let within = text.len().min(most.saturating_sub(back));
        let read = pill_proto::tail_on_char(text, within + (TAIL_LEAD_BYTES - *lead));
        *lead = if read.len() < text.len() { TAIL_LEAD_BYTES } else { *lead + read.len() - within };
        if !read.is_empty() {
            back += read.len();
            taken.push((back, stream, read));
        }
        if out >= TAIL_LEAD_BYTES && err >= TAIL_LEAD_BYTES {
            break;
        }
    }
    let read: Vec<(u64, JobStream, &str)> = taken.iter().rev().map(|&(from, stream, text)| ((back - from) as u64, stream, text)).collect();
    let cuts = Cuts::of(&read);
    let start = back.saturating_sub(most) as u64;
    let mut said = String::new();
    for &(at, _, text) in read.iter().filter(|(at, _, text)| at + text.len() as u64 > start) {
        let from = ceil_char(text, start.saturating_sub(at) as usize);
        said.push_str(&cuts.said(at + from as u64, &text[from..]));
    }
    // What a cut says may be longer than what it cuts.
    pill_proto::tail_on_char(&said, most).to_owned()
}

/// How far back a tail of `most` bytes must be read for [`tail_chunks`] to
/// say of it what it says of the whole output. What it cuts in a stream's
/// bytes is told by what stands before them on their line of that stream (no
/// key stands on more than one), at most [`TAIL_LEAD_BYTES`] of it: so each
/// stream with a byte in the tail is read back to a line's end, or that far.
/// One with none in it is not looked for, however far back it last printed.
struct TailReach {
    most: usize,
    /// Bytes walked back over.
    back: usize,
    /// For stdout, then stderr: whether the tail holds a byte of it, and how
    /// many of its bytes before the tail were walked over, [`usize::MAX`]
    /// once a line ended in them.
    streams: [(bool, usize); 2],
}

impl TailReach {
    fn of(most: usize) -> TailReach {
        TailReach { most, back: 0, streams: [(false, 0); 2] }
    }

    /// The next older chunk was read.
    fn back_over(&mut self, stream: JobStream, text: &str) {
        let within = text.len().min(self.most.saturating_sub(self.back));
        let before = &text.as_bytes()[..text.len() - within];
        let (shown, lead) = &mut self.streams[nth(stream)];
        *shown |= within > 0;
        *lead = if before.contains(&b'\n') { usize::MAX } else { lead.saturating_add(before.len()) };
        self.back += text.len();
    }

    /// Nothing older would change the tail.
    fn is_whole(&self) -> bool {
        self.back >= self.most && !self.lacks(JobStream::Stdout) && !self.lacks(JobStream::Stderr)
    }

    /// Whether the tail holds a byte of `stream` and not enough was read of
    /// what it printed before.
    fn lacks(&self, stream: JobStream) -> bool {
        let (shown, lead) = self.streams[nth(stream)];
        shown && lead < TAIL_LEAD_BYTES
    }

    /// The one stream that alone is still to be read back on, once all the
    /// tail holds was: the other's older chunks would change nothing.
    fn behind(&self) -> Option<JobStream> {
        if self.back < self.most {
            return None;
        }
        match (self.lacks(JobStream::Stdout), self.lacks(JobStream::Stderr)) {
            (true, false) => Some(JobStream::Stdout),
            (false, true) => Some(JobStream::Stderr),
            _ => None,
        }
    }
}

/// The oldest chunk of a job kept once its front is cut.
struct Oldest {
    seq: i64,
    /// Where what is kept of it starts.
    at: i64,
    /// What is kept of it, where its front was cut.
    cut: Option<String>,
}

/// Where a stream stands in a pair kept for stdout, then stderr.
pub(crate) fn nth(stream: JobStream) -> usize {
    usize::from(stream == JobStream::Stderr)
}

/// The widest a character is, in bytes.
const CHAR_MOST: u64 = 4;

/// One stream's chunks before a number, newest first.
const STREAM_BACK: &str = "SELECT seq, at, stream, text FROM job_output_chunks WHERE job_id = ?1 AND seq < ?2 AND stream = ?3 ORDER BY seq DESC";
/// One stream's chunks from a number on, oldest first.
const STREAM_ON: &str = "SELECT seq, at, stream, text FROM job_output_chunks WHERE job_id = ?1 AND seq >= ?2 AND stream = ?3 ORDER BY seq";

/// A row of `seq, at, stream, text`.
fn chunk_of(row: &rusqlite::Row<'_>) -> rusqlite::Result<StoredChunk> {
    let stream: String = row.get(2)?;
    let chunk = StoredChunk { seq: row.get::<_, i64>(0)? as u64, at: row.get::<_, i64>(1)? as u64, stream: stream_of(&stream), text: row.get(3)? };
    #[cfg(test)]
    rows_read::note(&chunk.text);
    Ok(chunk)
}

/// Tests alone: how many chunks a thread read from a store, and how many
/// bytes of output they held.
#[cfg(test)]
pub(crate) mod rows_read {
    use std::cell::Cell;

    thread_local! {
        static READ: Cell<(usize, usize)> = const { Cell::new((0, 0)) };
    }

    pub(super) fn note(text: &str) {
        READ.with(|read| {
            let (rows, bytes) = read.get();
            read.set((rows + 1, bytes + text.len()));
        });
    }

    /// What `reads` gives, and the chunks and bytes it read on this thread.
    pub(crate) fn by<T>(reads: impl FnOnce() -> T) -> (T, (usize, usize)) {
        READ.with(|read| read.set((0, 0)));
        let given = reads();
        (given, READ.with(Cell::get))
    }
}

fn stream_name(stream: JobStream) -> &'static str {
    match stream {
        JobStream::Stdout => "stdout",
        JobStream::Stderr => "stderr",
    }
}

fn stream_of(name: &str) -> JobStream {
    if name == "stderr" {
        JobStream::Stderr
    } else {
        JobStream::Stdout
    }
}

impl JobOutputStore {
    /// Opens (or makes) the store at `path`, with the default retention and
    /// without the hub's own key for its receipts: one whose command holds a
    /// token is found until the store closes alone, and what an earlier hub
    /// kept is left as it is ([`JobOutputStore::open_keyed`]).
    pub fn open(path: &Path) -> Result<JobOutputStore, String> {
        Self::open_with(path, Retention::default())
    }

    pub fn open_with(path: &Path, retention: Retention) -> Result<JobOutputStore, String> {
        Self::open_as(path, retention, DigestKey::passing()?, false)
    }

    /// Opens (or makes) the store at `path` with the hub's own key for the
    /// digests of its receipts' commands, and keeps again under it what an
    /// earlier hub kept there without one ([`crate::job_receipts::clean`]).
    /// Where that cannot be done it is said, and tried at the next open. The
    /// file is rid of what was written over by [`JobOutputStore::rewrite`],
    /// which takes long and is the caller's to run.
    pub fn open_keyed(path: &Path, key: &[u8; 32]) -> Result<JobOutputStore, String> {
        Self::open_as(path, Retention::default(), DigestKey::new(key), true)
    }

    fn open_as(path: &Path, retention: Retention, digest_key: DigestKey, own: bool) -> Result<JobOutputStore, String> {
        let fail = |err: rusqlite::Error| format!("{}: {err}", path.display());
        let conn = Connection::open(path).map_err(fail)?;
        let made_now = conn.pragma_query_value(None, "page_count", |row| row.get::<_, i64>(0)).map_err(fail)? == 0;
        // NORMAL: in WAL mode a commit survives the hub's process ending;
        // only the machine losing power may lose the newest, and job output
        // is not the record.
        // The write-ahead log is cut back to 64 MiB after each checkpoint.
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;\
             PRAGMA synchronous = NORMAL;\
             PRAGMA busy_timeout = 5000;\
             PRAGMA foreign_keys = ON;\
             PRAGMA journal_size_limit = 67108864;",
        )
        .map_err(fail)?;
        conn.execute_batch(SCHEMA).map_err(fail)?;
        conn.execute_batch(crate::job_receipts::SCHEMA).map_err(fail)?;
        add_missing_columns(&conn).map_err(fail)?;
        let mut cut = own;
        if own {
            if made_now {
                crate::job_receipts::note_clean(&conn).map_err(fail)?;
            }
            if let Err(why) = crate::job_receipts::clean(&conn, &digest_key) {
                eprintln!("pill-hub: what an earlier hub kept in its receipts is not cleared from {} yet, tried again at the next start: {why}", path.display());
                cut = false;
            }
        }
        conn.set_prepared_statement_cache_capacity(16);
        // Opened once the writer made the store and put it in WAL mode.
        let reader = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX).map_err(fail)?;
        reader.execute_batch("PRAGMA busy_timeout = 5000; PRAGMA query_only = ON;").map_err(fail)?;
        reader.set_prepared_statement_cache_capacity(16);
        Ok(JobOutputStore { conn: Mutex::new(conn), reader: Mutex::new(reader), retention, digest_key, path: path.to_owned(), cut, rewriting: RewriteStop::default() })
    }

    /// Rids the file of what an earlier hub kept in its receipts and was
    /// written over since ([`crate::job_receipts::rewrite`]), where that is
    /// not noted as done: whether the file was rewritten. Never without the
    /// hub's own key. It may take minutes: reads go on meanwhile, and writes
    /// wait for it ([`REWRITE_WAIT`]), so it is run on a thread of its own,
    /// once nothing the hub's start waits on writes here.
    pub(crate) fn rewrite(&self) -> Result<bool, String> {
        self.rewrite_with(crate::places::free_bytes)
    }

    /// As [`JobOutputStore::rewrite`], told by `free` what a folder's disk
    /// has free.
    pub(crate) fn rewrite_with(&self, free: impl Fn(&Path) -> Option<u64>) -> Result<bool, String> {
        if !self.rewrite_due() {
            return Ok(false);
        }
        let _waits = WaitsOut::of(self)?;
        crate::job_receipts::rewrite(&self.path, &self.rewriting, free)
    }

    /// Whether [`JobOutputStore::rewrite`] has anything to look at.
    pub(crate) fn rewrite_due(&self) -> bool {
        self.cut && !crate::job_receipts::noted_clean(&self.reader()).unwrap_or(false)
    }

    /// Ends a rewrite under way, as far as SQLite lets it, and lets none
    /// begin: the next start does it.
    pub(crate) fn stop_rewrite(&self) {
        self.rewriting.stop();
    }

    /// The key the digests of its receipts' commands are made with.
    pub(crate) fn digest_key(&self) -> &DigestKey {
        &self.digest_key
    }

    fn conn(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn reader(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.reader.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The writer, for the receipts kept beside jobs' output
    /// (`crate::job_receipts`).
    pub(crate) fn writer(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.conn()
    }

    /// The reader, for the receipts kept beside jobs' output.
    pub(crate) fn reads(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.reader()
    }

    /// The most bytes of one job's output kept here: its newest.
    pub(crate) fn disk_keep_bytes(&self) -> u64 {
        self.retention.disk_keep_bytes
    }

    /// Writes a snapshot, in one transaction: its chunks not kept yet are
    /// added to those that are, and what is then past `disk_keep_bytes` is
    /// cut from the front. False, and nothing written, when the store holds
    /// this version of the job or a newer one. Refused when its chunks do not
    /// go on from those kept here (a hub that could not read what was kept of
    /// the job numbers what it prints anew): passed over as kept already, they
    /// would be lost without a word.
    pub fn write(&self, snap: &Snapshot) -> Result<bool, String> {
        let mut conn = self.conn();
        // Immediate: it reads first, and SQLite waits for no lock
        // ([`WaitsOut`]) in a transaction that has read.
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
        let fail = |e: rusqlite::Error| e.to_string();
        let prev: Option<(u64, u64, u64, u64)> = tx
            .query_row("SELECT version, total_end, first_at, kept_bytes FROM job_output_meta WHERE job_id = ?1", [&snap.job], |row| {
                Ok((row.get::<_, i64>(0)? as u64, row.get::<_, i64>(1)? as u64, row.get::<_, i64>(2)? as u64, row.get::<_, i64>(3)? as u64))
            })
            .optional()
            .map_err(fail)?;
        if prev.is_some_and(|(version, ..)| snap.version <= version) {
            return Ok(false);
        }
        let newest: Option<u64> = tx.query_row("SELECT MAX(seq) FROM job_output_chunks WHERE job_id = ?1", [&snap.job], |row| row.get::<_, Option<i64>>(0)).map_err(fail)?.map(|seq| seq as u64);
        // A chunk two snapshots carry is taken from the first alone: never
        // counted twice, and what was cut of it here stays cut.
        let new: Vec<&StoredChunk> = snap.chunks.iter().filter(|c| newest.is_none_or(|newest| c.seq > newest)).collect();
        let (_, prev_end, mut first_at, mut kept_bytes) = prev.unwrap_or_default();
        // What is kept ends where the newest chunk here does: one numbered up
        // to it was printed by then, and one numbered past it after.
        if let Some(newest) = newest {
            let astray = |c: &StoredChunk| if c.seq <= newest { c.at + c.text.len() as u64 > prev_end } else { c.at < prev_end };
            if !snap.chunks.is_empty() && (snap.total_end < prev_end || snap.chunks.iter().any(astray)) {
                return Err(format!("what it printed to byte {} does not go on from the {prev_end} bytes kept before", snap.total_end));
            }
        }
        // Where what it adds starts. Past where what is kept ends, memory let
        // go of what stood between before it was written: what is kept would
        // not join on to it, so it goes.
        let from = new.first().map_or(snap.total_end, |c| c.at);
        if from > prev_end {
            tx.execute("DELETE FROM job_output_chunks WHERE job_id = ?1", [&snap.job]).map_err(fail)?;
            kept_bytes = 0;
        }
        if kept_bytes == 0 {
            first_at = from;
        }
        kept_bytes += new.iter().map(|c| c.text.len() as u64).sum::<u64>();
        let total_end = prev_end.max(snap.total_end);
        let (git_head, git_tree, git_dirty, git_dirty_paths) = git_cols(snap.git.as_ref());
        tx.execute(
            "INSERT INTO job_output_meta (job_id, total_end, first_at, kept_bytes, ended, ended_at_ms, updated_at_ms, version, git_head, git_tree, git_dirty, git_dirty_paths)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
             ON CONFLICT(job_id) DO UPDATE SET total_end = excluded.total_end, first_at = excluded.first_at, kept_bytes = excluded.kept_bytes,
                 ended = excluded.ended, ended_at_ms = excluded.ended_at_ms, updated_at_ms = excluded.updated_at_ms, version = excluded.version,
                 git_head = COALESCE(excluded.git_head, job_output_meta.git_head), git_tree = COALESCE(excluded.git_tree, job_output_meta.git_tree),
                 git_dirty = COALESCE(excluded.git_dirty, job_output_meta.git_dirty),
                 git_dirty_paths = CASE WHEN excluded.git_dirty IS NULL THEN job_output_meta.git_dirty_paths ELSE excluded.git_dirty_paths END",
            params![snap.job, total_end as i64, first_at as i64, kept_bytes as i64, snap.ended as i64, snap.ended_at_ms, now_ms(), snap.version as i64, git_head, git_tree, git_dirty, git_dirty_paths],
        )
        .map_err(fail)?;
        {
            let mut put = tx.prepare_cached("INSERT INTO job_output_chunks (job_id, seq, at, stream, text) VALUES (?1, ?2, ?3, ?4, ?5)").map_err(fail)?;
            for c in &new {
                put.execute(params![snap.job, c.seq as i64, c.at as i64, stream_name(c.stream), c.text]).map_err(fail)?;
            }
        }
        if kept_bytes > self.retention.disk_keep_bytes {
            Self::cut_front(&tx, &snap.job, kept_bytes, kept_bytes - self.retention.disk_keep_bytes).map_err(fail)?;
        }
        tx.commit().map_err(fail)?;
        Ok(true)
    }

    /// Cuts the oldest `over` bytes of a job's `kept`, and what is left of a
    /// character that ends past them. Only what goes is read, oldest first,
    /// so a job that prints on costs each write no more than it adds.
    fn cut_front(conn: &Connection, job: &str, kept: u64, over: u64) -> rusqlite::Result<()> {
        let mut gone = 0u64;
        let mut oldest: Option<Oldest> = None;
        {
            let mut stmt = conn.prepare_cached("SELECT seq, at, text FROM job_output_chunks WHERE job_id = ?1 ORDER BY seq ASC")?;
            let mut rows = stmt.query([job])?;
            while let Some(row) = rows.next()? {
                let (seq, at, text): (i64, i64, String) = (row.get(0)?, row.get(1)?, row.get(2)?);
                let cut = ceil_char(&text, usize::try_from(over.saturating_sub(gone)).unwrap_or(usize::MAX));
                gone += cut as u64;
                if cut < text.len() {
                    oldest = Some(Oldest { seq, at: at + cut as i64, cut: (cut > 0).then(|| text[cut..].to_owned()) });
                    break;
                }
            }
        }
        Self::keep_from(conn, job, oldest, kept.saturating_sub(gone))
    }

    /// Lets go of a job's chunks before `oldest` (all, when none is kept),
    /// which keeps its back alone where it was cut, and notes where what is
    /// kept starts and how many bytes it is.
    fn keep_from(conn: &Connection, job: &str, oldest: Option<Oldest>, kept: u64) -> rusqlite::Result<()> {
        match &oldest {
            Some(oldest) => conn.prepare_cached("DELETE FROM job_output_chunks WHERE job_id = ?1 AND seq < ?2")?.execute(params![job, oldest.seq])?,
            None => conn.prepare_cached("DELETE FROM job_output_chunks WHERE job_id = ?1")?.execute([job])?,
        };
        if let Some(Oldest { seq, at, cut: Some(text) }) = &oldest {
            conn.prepare_cached("UPDATE job_output_chunks SET at = ?3, text = ?4 WHERE job_id = ?1 AND seq = ?2")?.execute(params![job, seq, at, text])?;
        }
        // None kept: the oldest byte kept would start at the end.
        conn.prepare_cached("UPDATE job_output_meta SET first_at = COALESCE(?2, total_end), kept_bytes = ?3 WHERE job_id = ?1")?.execute(params![job, oldest.map(|oldest| oldest.at), kept as i64])?;
        Ok(())
    }

    fn chunks(conn: &Connection, job: &str) -> rusqlite::Result<Vec<StoredChunk>> {
        let mut stmt = conn.prepare_cached("SELECT seq, at, stream, text FROM job_output_chunks WHERE job_id = ?1 ORDER BY seq")?;
        let rows = stmt.query_map([job], chunk_of)?;
        rows.collect()
    }

    /// The chunks a read of `most` bytes from byte `from` on tells of, oldest
    /// first: those it gives bytes of, and, of each stream it may show, what
    /// is before and after them on the same line, which tells a key they hold
    /// a part of (no key stands on more than one). Each stream is asked after
    /// alone, so one that last printed long ago never brings all the other
    /// printed since.
    fn chunks_around(conn: &Connection, job: &str, kept: &Loaded, from: u64, most: usize) -> rusqlite::Result<Vec<StoredChunk>> {
        let Some(newest) = kept.newest else { return Ok(Vec::new()) };
        let from = from.max(kept.first_at);
        // And the character past the cap: one wider than the cap is given
        // whole, and a read cut between two lines looks at the next.
        let to = from.saturating_add(most as u64).saturating_add(CHAR_MOST);
        let first = if from < kept.total_end { Self::seq_at(conn, job, from, newest)? } else { newest + 1 };
        let mut chunks = Vec::new();
        // For stdout, then stderr: whether the read may show any of it (what
        // is not written here yet may be of either), and whether a line ended
        // before what it shows, and after.
        let (mut shown, mut begun, mut ended) = ([to > kept.total_end; 2], [false; 2], [false; 2]);
        {
            let mut stmt = conn.prepare_cached("SELECT seq, at, stream, text FROM job_output_chunks WHERE job_id = ?1 AND seq >= ?2 ORDER BY seq")?;
            let mut rows = stmt.query(params![job, first as i64])?;
            while let Some(row) = rows.next()? {
                let chunk = chunk_of(row)?;
                let text = chunk.text.as_bytes();
                let upto = |byte: u64| byte.saturating_sub(chunk.at).min(text.len() as u64) as usize;
                let of = nth(chunk.stream);
                shown[of] = true;
                begun[of] |= text[..upto(from)].contains(&b'\n');
                ended[of] |= text[upto(to)..].contains(&b'\n');
                let is_last = chunk.at + text.len() as u64 >= to;
                chunks.push(chunk);
                if is_last {
                    break;
                }
            }
        }
        let next = chunks.last().map_or(first, |c| c.seq + 1);
        for stream in [JobStream::Stdout, JobStream::Stderr] {
            let of = nth(stream);
            if shown[of] && !begun[of] {
                Self::to_a_line_end(conn, STREAM_BACK, job, first, stream, &mut chunks)?;
            }
            if shown[of] && !ended[of] {
                Self::to_a_line_end(conn, STREAM_ON, job, next, stream, &mut chunks)?;
            }
        }
        chunks.sort_by_key(|c| c.seq);
        Ok(chunks)
    }

    /// Adds a stream's chunks as `sql` gives them from number `seq`
    /// ([`STREAM_BACK`], [`STREAM_ON`]), up to the first a line ends in.
    fn to_a_line_end(conn: &Connection, sql: &str, job: &str, seq: u64, stream: JobStream, chunks: &mut Vec<StoredChunk>) -> rusqlite::Result<()> {
        let mut stmt = conn.prepare_cached(sql)?;
        let mut rows = stmt.query(params![job, seq as i64, stream_name(stream)])?;
        while let Some(row) = rows.next()? {
            let chunk = chunk_of(row)?;
            let is_last = chunk.text.contains('\n');
            chunks.push(chunk);
            if is_last {
                break;
            }
        }
        Ok(())
    }

    /// The number of the chunk that holds byte `at`, one of those kept, the
    /// highest of which is `newest`. Chunks are numbered in the order they
    /// stand, so it is found by halves, and no text is read.
    fn seq_at(conn: &Connection, job: &str, at: u64, newest: u64) -> rusqlite::Result<u64> {
        let mut stmt = conn.prepare_cached("SELECT seq, at FROM job_output_chunks WHERE job_id = ?1 AND seq <= ?2 ORDER BY seq DESC LIMIT 1")?;
        // The newest chunk numbered up to `seq`, and where it starts.
        let mut upto = |seq: u64| stmt.query_row(params![job, seq as i64], |row| Ok((row.get::<_, i64>(0)? as u64, row.get::<_, i64>(1)? as u64)));
        let mut low = conn.query_row("SELECT MIN(seq) FROM job_output_chunks WHERE job_id = ?1", [job], |row| row.get::<_, i64>(0))? as u64;
        let mut high = newest;
        while low < high {
            let middle = low + (high - low).div_ceil(2);
            let (seq, starts) = upto(middle)?;
            if starts <= at {
                low = middle;
            } else {
                high = seq - 1;
            }
        }
        Ok(upto(low)?.0)
    }

    /// What a job printed, as `job.output` gives it for `query`; None for a
    /// job this store does not hold.
    pub fn read(&self, job: &str, query: &OutputQuery) -> Result<Option<Value>, String> {
        let Some(loaded) = self.load_for(job, query, None)? else { return Ok(None) };
        let mut out = read_chunks(loaded.chunks.iter().map(|c| (c.at, c.stream, c.text.as_str())), loaded.total_end, query);
        attach_git(&mut out, loaded.git.as_ref());
        Ok(Some(out))
    }

    /// How many bytes a job printed in all and the last `most` of them
    /// ([`tail_chunks`]); None for a job this store does not hold. Its
    /// chunks are read newest first, only as far back as that tail may tell
    /// of ([`TailReach`]), never all a long job printed.
    pub fn tail(&self, job: &str, most: usize) -> Result<Option<(u64, String)>, String> {
        let fail = |e: rusqlite::Error| e.to_string();
        let conn = self.reader();
        // One read transaction, as in [`Self::load`].
        let tx = conn.unchecked_transaction().map_err(fail)?;
        let total_end: Option<i64> = tx.query_row("SELECT total_end FROM job_output_meta WHERE job_id = ?1", [job], |row| row.get(0)).optional().map_err(fail)?;
        let Some(total_end) = total_end else { return Ok(None) };
        let mut read: Vec<StoredChunk> = Vec::new();
        let mut reach = TailReach::of(most);
        {
            let mut stmt = tx.prepare_cached("SELECT seq, at, stream, text FROM job_output_chunks WHERE job_id = ?1 ORDER BY seq DESC").map_err(fail)?;
            let mut rows = stmt.query([job]).map_err(fail)?;
            while !reach.is_whole() && reach.behind().is_none() {
                let Some(row) = rows.next().map_err(fail)? else { break };
                let chunk = chunk_of(row).map_err(fail)?;
                reach.back_over(chunk.stream, &chunk.text);
                read.push(chunk);
            }
        }
        // A stream that printed little, its line begun long before: what the
        // other printed between is never read.
        if let (Some(stream), Some(oldest)) = (reach.behind(), read.last().map(|c| c.seq)) {
            let mut stmt = tx.prepare_cached(STREAM_BACK).map_err(fail)?;
            let mut rows = stmt.query(params![job, oldest as i64, stream_name(stream)]).map_err(fail)?;
            while !reach.is_whole() {
                let Some(row) = rows.next().map_err(fail)? else { break };
                let chunk = chunk_of(row).map_err(fail)?;
                reach.back_over(chunk.stream, &chunk.text);
                read.push(chunk);
            }
        }
        drop(tx);
        Ok(Some((total_end as u64, tail_chunks(read.iter().rev().map(|c| (c.stream, c.text.as_str())), most))))
    }

    /// A job's output as kept, to be taken back into memory.
    pub fn load(&self, job: &str) -> Result<Option<Loaded>, String> {
        self.load_with(job, |conn, _| Self::chunks(conn, job))
    }

    /// As [`Self::load`], with no more of its chunks than a read of `query`
    /// tells of: [`read_chunks`] says of them what it says of all. One from
    /// the head that matches no `grep` reads its page alone
    /// ([`Self::chunks_around`]), however much the job printed; any other
    /// reads all that is kept. `printed` is how many bytes the job printed
    /// where more may be in memory than is written here: then what this store
    /// would let go of, were it all written, is passed over.
    pub(crate) fn load_for(&self, job: &str, query: &OutputQuery, printed: Option<u64>) -> Result<Option<Loaded>, String> {
        if query.grep.is_some() || query.from != JobOutputFrom::Head {
            return self.load(job);
        }
        self.load_with(job, |conn, kept| {
            let let_go = printed.map_or(0, |printed| printed.max(kept.total_end).saturating_sub(self.retention.disk_keep_bytes));
            Self::chunks_around(conn, job, kept, query.after.max(let_go), query.max_bytes)
        })
    }

    /// As [`Self::load`], with none of its chunks: where what the job prints
    /// goes on from, for one whose kept output could not be read.
    pub(crate) fn load_end(&self, job: &str) -> Result<Option<Loaded>, String> {
        self.load_with(job, |_, _| Ok(Vec::new()))
    }

    /// How a job's output stands here, with the chunks `chunks` reads of it.
    fn load_with(&self, job: &str, chunks: impl FnOnce(&Connection, &Loaded) -> rusqlite::Result<Vec<StoredChunk>>) -> Result<Option<Loaded>, String> {
        let fail = |e: rusqlite::Error| e.to_string();
        let conn = self.reader();
        // One read transaction: the meta row and the chunks as one write
        // left them.
        let tx = conn.unchecked_transaction().map_err(fail)?;
        let kept = tx
            .query_row(
                "SELECT version, total_end, git_head, git_tree, git_dirty, git_dirty_paths,
                     (SELECT at FROM job_output_chunks WHERE job_id = ?1 ORDER BY seq LIMIT 1), (SELECT MAX(seq) FROM job_output_chunks WHERE job_id = ?1)
                 FROM job_output_meta WHERE job_id = ?1",
                [job],
                |row| {
                    let total_end = row.get::<_, i64>(1)?;
                    Ok(Loaded {
                        version: row.get::<_, i64>(0)? as u64,
                        total_end: total_end as u64,
                        first_at: row.get::<_, Option<i64>>(6)?.unwrap_or(total_end) as u64,
                        newest: row.get::<_, Option<i64>>(7)?.map(|seq| seq as u64),
                        chunks: Vec::new(),
                        git: git_from_cols(row.get(2)?, row.get(3)?, row.get(4)?, row.get(5)?),
                    })
                },
            )
            .optional()
            .map_err(fail)?;
        let Some(mut kept) = kept else { return Ok(None) };
        kept.chunks = chunks(&tx, &kept).map_err(fail)?;
        drop(tx);
        Ok(Some(kept))
    }

    /// How a job stands here; None for one this store does not hold.
    pub fn stands(&self, job: &str) -> Result<Option<Stands>, String> {
        self.reader()
            .query_row("SELECT ended, ended_at_ms, version, total_end FROM job_output_meta WHERE job_id = ?1", [job], |row| {
                Ok(Stands { ended: row.get::<_, i64>(0)? != 0, ended_at_ms: row.get(1)?, version: row.get::<_, i64>(2)? as u64, total_end: row.get::<_, i64>(3)? as u64 })
            })
            .optional()
            .map_err(|e| e.to_string())
    }

    /// As the hub starts: every job still open here ended at `now` (nothing
    /// runs it now), but for those `held` says the hub has taken on since,
    /// and what is past the retention is let go. How many were marked ended.
    pub fn sweep(&self, now: i64, held: impl Fn(&str) -> bool) -> Result<usize, String> {
        // Read before any is asked after: one open here is held by then.
        let open: Vec<String> = {
            let conn = self.conn();
            let mut asked = conn.prepare("SELECT job_id FROM job_output_meta WHERE ended = 0").map_err(|e| e.to_string())?;
            let rows = asked.query_map([], |row| row.get(0)).map_err(|e| e.to_string())?;
            rows.collect::<rusqlite::Result<_>>().map_err(|e| e.to_string())?
        };
        let left: Vec<String> = open.into_iter().filter(|job| !held(job)).collect();
        let marked = {
            let mut conn = self.conn();
            let tx = conn.transaction().map_err(|e| e.to_string())?;
            let mut marked = 0;
            for job in &left {
                marked += tx
                    .execute("UPDATE job_output_meta SET ended = 1, ended_at_ms = ?1, updated_at_ms = ?1, version = version + 1 WHERE job_id = ?2 AND ended = 0", rusqlite::params![now, job])
                    .map_err(|e| e.to_string())?;
            }
            tx.commit().map_err(|e| e.to_string())?;
            marked
        };
        self.prune(now)?;
        Ok(marked)
    }

    /// Lets go of ended jobs' output past the retention, oldest end first;
    /// never a job that runs. How many were let go whole ([`Self::prune_with_stats`]).
    pub fn prune(&self, now: i64) -> Result<usize, String> {
        self.prune_with_stats(now).map(|pruned| pruned.deleted)
    }

    /// Keeps ended jobs' output within the retention, in one transaction:
    /// first the oldest are cut to their tail, then, only past what is kept
    /// even so, the oldest are let go whole. Never a job that runs.
    pub fn prune_with_stats(&self, now: i64) -> Result<Pruned, String> {
        let retention = self.retention;
        let mut conn = self.conn();
        // Immediate, as in [`Self::write`]: it reads first.
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
        let compacted = Self::compact_oldest(&tx, &retention, now).map_err(|e| e.to_string())?;
        let deleted = Self::delete_oldest(&tx, &retention, now).map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(Pruned { compacted, deleted })
    }

    /// Ended jobs' output: how many jobs, and how many bytes kept.
    fn ended_totals(conn: &Connection) -> rusqlite::Result<(u64, u64)> {
        conn.query_row("SELECT COUNT(*), COALESCE(SUM(kept_bytes), 0) FROM job_output_meta WHERE ended = 1", [], |row| Ok((row.get::<_, i64>(0)? as u64, row.get::<_, i64>(1)? as u64)))
    }

    /// The first stage: the oldest ended jobs keeping more than
    /// `compact_tail_bytes` are cut to their tail, while past the bounds
    /// on output kept whole. How many were cut.
    fn compact_oldest(conn: &Connection, retention: &Retention, now: i64) -> rusqlite::Result<usize> {
        let Retention { disk_keep_bytes, hard_max_bytes, compact_tail_bytes: tail, full_keep_jobs, full_min_retain_ms, full_max_bytes, .. } = *retention;
        if tail == 0 || tail >= disk_keep_bytes {
            return Ok(0);
        }
        // All ended jobs' bytes, against `hard_max_bytes`; those of jobs
        // kept whole (more than `tail`), against `full_max_bytes`.
        let (_, mut bytes) = Self::ended_totals(conn)?;
        let (mut full, mut full_bytes): (u64, u64) = conn.query_row(
            "SELECT COUNT(*), COALESCE(SUM(kept_bytes), 0) FROM job_output_meta WHERE ended = 1 AND kept_bytes > ?1",
            [tail as i64],
            |row| Ok((row.get::<_, i64>(0)? as u64, row.get::<_, i64>(1)? as u64)),
        )?;
        if full_bytes <= full_max_bytes && bytes <= hard_max_bytes && full <= full_keep_jobs {
            return Ok(0);
        }
        // Read oldest end first, only as far as some must be cut: every
        // later one ended later still. What is left of each is at most
        // `tail`, so the bytes counted as left are never fewer than are.
        let mut doomed: Vec<String> = Vec::new();
        {
            let mut stmt = conn.prepare_cached(
                "SELECT job_id, COALESCE(ended_at_ms, updated_at_ms), kept_bytes FROM job_output_meta WHERE ended = 1 AND kept_bytes > ?1 ORDER BY COALESCE(ended_at_ms, updated_at_ms) ASC, job_id ASC",
            )?;
            let mut rows = stmt.query([tail as i64])?;
            while let Some(row) = rows.next()? {
                let (job, ended_at, kept): (String, i64, i64) = (row.get(0)?, row.get(1)?, row.get(2)?);
                let over_hard = bytes > hard_max_bytes;
                let over_full = full_bytes > full_max_bytes || (full > full_keep_jobs && now.saturating_sub(ended_at) >= full_min_retain_ms);
                if !over_hard && !over_full {
                    break;
                }
                if !over_hard && doomed.len() >= COMPACT_BATCH_MOST {
                    break;
                }
                // Once cut, it keeps at most `tail`: no longer kept whole.
                full -= 1;
                full_bytes = full_bytes.saturating_sub(kept as u64);
                bytes = bytes.saturating_sub((kept as u64).saturating_sub(tail));
                doomed.push(job);
            }
        }
        for job in &doomed {
            Self::compact(conn, job, tail)?;
        }
        Ok(doomed.len())
    }

    /// Cuts one job's output to its newest `tail` bytes at most, starting on
    /// a character boundary: every chunk kept keeps its number, stream and
    /// where it starts, and the oldest kept loses its front. What it printed
    /// in all, its end and its version stay as they were. Read newest first,
    /// no further back than the tail starts.
    fn compact(conn: &Connection, job: &str, tail: u64) -> rusqlite::Result<()> {
        let mut kept = 0u64;
        let mut oldest: Option<Oldest> = None;
        {
            let mut stmt = conn.prepare_cached("SELECT seq, at, text FROM job_output_chunks WHERE job_id = ?1 ORDER BY seq DESC")?;
            let mut rows = stmt.query([job])?;
            while kept < tail {
                let Some(row) = rows.next()? else { break };
                let (seq, at, text): (i64, i64, String) = (row.get(0)?, row.get(1)?, row.get(2)?);
                // Of the one the tail starts in, its back, as much as fits.
                let cut = ceil_char(&text, text.len().saturating_sub(usize::try_from(tail - kept).unwrap_or(usize::MAX)));
                if cut < text.len() {
                    kept += (text.len() - cut) as u64;
                    oldest = Some(Oldest { seq, at: at + cut as i64, cut: (cut > 0).then(|| text[cut..].to_owned()) });
                }
                if cut > 0 {
                    break;
                }
            }
        }
        Self::keep_from(conn, job, oldest, kept)
    }

    /// The second stage: the oldest ended jobs let go whole, past what is
    /// kept at least and old enough, or past the hard ceilings. How many.
    fn delete_oldest(conn: &Connection, retention: &Retention, now: i64) -> rusqlite::Result<usize> {
        let Retention { keep_jobs, min_retain_ms, hard_max_jobs, hard_max_bytes, .. } = *retention;
        let (mut count, mut bytes) = Self::ended_totals(conn)?;
        if count <= keep_jobs && count <= hard_max_jobs && bytes <= hard_max_bytes {
            return Ok(0);
        }
        // Read oldest end first, only as far as some must go: every later
        // one ended later still.
        let mut doomed: Vec<String> = Vec::new();
        {
            let mut stmt = conn.prepare_cached("SELECT job_id, COALESCE(ended_at_ms, updated_at_ms), kept_bytes FROM job_output_meta WHERE ended = 1 ORDER BY COALESCE(ended_at_ms, updated_at_ms) ASC, job_id ASC")?;
            let mut rows = stmt.query([])?;
            while let Some(row) = rows.next()? {
                let (job, ended_at, kept): (String, i64, i64) = (row.get(0)?, row.get(1)?, row.get(2)?);
                let over_hard = count > hard_max_jobs || bytes > hard_max_bytes;
                let over_keep = count > keep_jobs && now.saturating_sub(ended_at) >= min_retain_ms;
                if !over_hard && !over_keep {
                    break;
                }
                count -= 1;
                bytes = bytes.saturating_sub(kept as u64);
                doomed.push(job);
            }
        }
        let mut delete = conn.prepare_cached("DELETE FROM job_output_meta WHERE job_id = ?1")?;
        for job in &doomed {
            delete.execute([job])?;
        }
        Ok(doomed.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dir(std::path::PathBuf);

    impl Dir {
        fn new(name: &str) -> Dir {
            let dir = std::env::temp_dir().join(format!("pill-hub-job-output-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Dir(dir)
        }

        fn db(&self) -> std::path::PathBuf {
            self.0.join("job-output.db")
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn snap(job: &str, version: u64, text: &str, ended: Option<i64>) -> Snapshot {
        let chunks = if text.is_empty() { Vec::new() } else { vec![StoredChunk { seq: 0, at: 0, stream: JobStream::Stdout, text: text.to_owned() }] };
        Snapshot {
            job: job.to_owned(),
            version,
            total_end: text.len() as u64,
            first_at: 0,
            kept_bytes: text.len() as u64,
            ended: ended.is_some(),
            ended_at_ms: ended,
            min_seq: (!text.is_empty()).then_some(0),
            chunks,
            git: None,
        }
    }

    /// A later snapshot of a job: one chunk more, its number `seq`, printed
    /// from byte `at` on.
    fn adds(job: &str, version: u64, (seq, at): (u64, u64), text: &str, ended: Option<i64>) -> Snapshot {
        let mut more = snap(job, version, text, ended);
        more.chunks = vec![chunk(seq, at, JobStream::Stdout, text)];
        more.total_end += at;
        more
    }

    fn text_of(store: &JobOutputStore, job: &str) -> Option<String> {
        store.read(job, &OutputQuery::from_after(0)).unwrap().map(|v| v["chunks"].as_array().unwrap().iter().map(|c| c["text"].as_str().unwrap().to_owned()).collect())
    }

    /// A stale snapshot, written after a newer one, never undoes it or the
    /// job's end.
    #[test]
    fn an_older_snapshot_never_overwrites_a_newer_one_or_its_end() {
        let dir = Dir::new("version");
        let store = JobOutputStore::open(&dir.db()).unwrap();
        assert!(store.write(&snap("job_a", 5, "the newest", Some(1_000))).unwrap());
        assert!(!store.write(&snap("job_a", 3, "older", None)).unwrap(), "an older version is refused");
        assert!(!store.write(&snap("job_a", 5, "same version", None)).unwrap(), "the same version is refused");
        assert_eq!(text_of(&store, "job_a").as_deref(), Some("the newest"));
        let stands = store.stands("job_a").unwrap().unwrap();
        assert_eq!((stands.ended, stands.ended_at_ms, stands.version), (true, Some(1_000), 5));
        assert!(store.write(&adds("job_a", 6, (1, 10), ", and newer still", Some(2_000))).unwrap());
        assert_eq!(text_of(&store, "job_a").as_deref(), Some("the newest, and newer still"));
    }

    /// A job's output, new or kept already, and a prune wait for another
    /// connection's write lock, as a rewrite holds it, and are done once it
    /// is let go: never refused for having read first.
    #[test]
    fn a_write_and_a_prune_wait_for_the_write_lock_a_rewrite_holds() {
        let dir = Dir::new("write-lock");
        let store = JobOutputStore::open_with(&dir.db(), Retention { hard_max_jobs: 2, ..Retention::default() }).unwrap();
        let now = now_ms();
        assert_eq!(store.write(&snap("job_kept", 1, "so far", None)), Ok(true));
        let other = Connection::open(dir.db()).unwrap();
        let _waits = WaitsOut::of(&store).unwrap();
        let waited = |what: &str, done: &(dyn Fn() -> Result<bool, String> + Sync)| {
            other.execute_batch("BEGIN IMMEDIATE").unwrap();
            std::thread::scope(|threads| {
                let (said, over) = std::sync::mpsc::channel();
                threads.spawn(move || said.send(done()));
                let early = over.recv_timeout(Duration::from_millis(300));
                other.execute_batch("COMMIT").unwrap();
                assert_eq!(early, Err(std::sync::mpsc::RecvTimeoutError::Timeout), "{what}: it waits while the lock is held");
                assert_eq!(over.recv_timeout(Duration::from_secs(30)), Ok(Ok(true)), "{what}: done once it is let go");
            });
        };
        waited("a new job", &|| store.write(&snap("job_new", 1, "all of it", Some(now - 2))));
        waited("a job kept already", &|| store.write(&adds("job_kept", 2, (1, 6), " to its end", Some(now - 1))));
        assert_eq!(text_of(&store, "job_new").as_deref(), Some("all of it"));
        assert_eq!(text_of(&store, "job_kept").as_deref(), Some("so far to its end"));
        assert_eq!(store.write(&snap("job_last", 1, "", Some(now))), Ok(true));
        waited("a prune", &|| store.prune_with_stats(now).map(|pruned| pruned.deleted == 1));
        assert!(store.stands("job_new").unwrap().is_none(), "the oldest went");
    }

    /// A snapshot of chunks `(seq, at, text)` of a job that runs.
    fn of_chunks(job: &str, version: u64, chunks: &[(u64, u64, &str)]) -> Snapshot {
        let end = chunks.last().map_or(0, |(_, at, text)| at + text.len() as u64);
        let chunks: Vec<StoredChunk> = chunks.iter().map(|(seq, at, text)| chunk(*seq, *at, JobStream::Stdout, text)).collect();
        Snapshot { chunks, total_end: end, ..snap(job, version, "", None) }
    }

    /// Chunks are added as they come, whatever memory let go of since: what
    /// the disk keeps it keeps until it is past its own bound.
    #[test]
    fn snapshots_add_chunks_and_leave_those_memory_let_go_of() {
        let dir = Dir::new("incremental");
        let store = JobOutputStore::open(&dir.db()).unwrap();
        store.write(&of_chunks("job_b", 1, &[(0, 0, "abc"), (1, 3, "def")])).unwrap();
        // Memory has let go of "abc" and the front of "def" since.
        store.write(&Snapshot { first_at: 4, kept_bytes: 5, min_seq: Some(1), ..of_chunks("job_b", 2, &[(2, 6, "ghi")]) }).unwrap();
        assert_eq!(store.load("job_b").unwrap().unwrap().chunks, vec![chunk(0, 0, JobStream::Stdout, "abc"), chunk(1, 3, JobStream::Stdout, "def"), chunk(2, 6, JobStream::Stdout, "ghi")]);
        assert_eq!(meta(&store, "job_b"), (0, 9));
        // Its end, with nothing new: all stays, and so does where it ends.
        let end = Snapshot { total_end: 9, first_at: 9, kept_bytes: 0, ended: true, ended_at_ms: Some(5), ..of_chunks("job_b", 3, &[]) };
        store.write(&end).unwrap();
        assert_eq!(store.read("job_b", &OutputQuery::from_after(0)).unwrap().unwrap(), json!({ "chunks": [{ "stream": "stdout", "text": "abc" }, { "stream": "stdout", "text": "def" }, { "stream": "stdout", "text": "ghi" }], "next": 9, "end": 9, "dropped": false }));
        assert!(store.stands("job_b").unwrap().unwrap().ended);
    }

    /// A chunk two snapshots carry (the word of the first's write came after
    /// the second was taken) is kept once, counted once, and never brings
    /// back what was cut of it.
    #[test]
    fn overlapping_snapshots_neither_count_twice_nor_bring_back_what_was_cut() {
        let dir = Dir::new("overlap");
        let store = JobOutputStore::open_with(&dir.db(), Retention { disk_keep_bytes: 8, ..loose() }).unwrap();
        store.write(&of_chunks("job_o", 1, &[(0, 0, "abcd"), (1, 4, "efgh")])).unwrap();
        assert_eq!(meta(&store, "job_o"), (0, 8));
        store.write(&of_chunks("job_o", 2, &[(0, 0, "abcd"), (1, 4, "efgh"), (2, 8, "ij")])).unwrap();
        assert_eq!(meta(&store, "job_o"), (2, 8));
        // All of them again, and nothing new.
        store.write(&of_chunks("job_o", 3, &[(0, 0, "abcd"), (1, 4, "efgh"), (2, 8, "ij")])).unwrap();
        assert_eq!(meta(&store, "job_o"), (2, 8));
        assert_eq!(store.load("job_o").unwrap().unwrap().chunks, vec![chunk(0, 2, JobStream::Stdout, "cd"), chunk(1, 4, JobStream::Stdout, "efgh"), chunk(2, 8, JobStream::Stdout, "ij")]);
        assert_eq!(store.stands("job_o").unwrap().unwrap().version, 3);
    }

    /// Past its own bound the disk cuts the front, on character boundaries,
    /// and keeps exactly where what is left starts and how much it is,
    /// however what was printed was parted into writes.
    #[test]
    fn what_is_past_the_disks_bound_is_cut_from_the_front_exactly() {
        let printed: Vec<String> = (0..40).map(|n| format!("{n}{}", "é".repeat(n % 7))).collect();
        let whole = printed.concat();
        for keep in [0, 1, 2, 9, 10, 11, 64] {
            for each in [1, 3, 40] {
                let dir = Dir::new(&format!("bound-{keep}-{each}"));
                let store = JobOutputStore::open_with(&dir.db(), Retention { disk_keep_bytes: keep, ..loose() }).unwrap();
                let (mut at, mut seq) = (0u64, 0u64);
                for (n, batch) in printed.chunks(each).enumerate() {
                    let mut chunks = Vec::new();
                    for text in batch {
                        chunks.push((seq, at, text.as_str()));
                        seq += 1;
                        at += text.len() as u64;
                    }
                    store.write(&of_chunks("job_c", n as u64 + 1, &chunks)).unwrap();
                    let first = ceil_char(&whole, (at as usize).saturating_sub(keep as usize)) as u64;
                    assert_eq!(meta(&store, "job_c"), (first, at - first), "{keep}, {each}, {at}");
                    assert_eq!(text_of(&store, "job_c").unwrap(), whole[first as usize..at as usize], "{keep}, {each}, {at}");
                    for after in [first.saturating_sub(1), first, first + 1] {
                        let read = store.read("job_c", &OutputQuery::from_after(after)).unwrap().unwrap();
                        assert_eq!((read["dropped"].as_bool(), read["end"].as_u64()), (Some(after < first), Some(at)), "{keep}, {each}, {at}, from {after}");
                    }
                }
            }
        }
    }

    /// Output memory let go of before it was ever written leaves a gap: what
    /// was kept before it goes, so what is kept is one run of bytes.
    #[test]
    fn a_gap_before_what_is_new_lets_go_of_what_was_kept() {
        let dir = Dir::new("gap");
        let store = JobOutputStore::open(&dir.db()).unwrap();
        store.write(&of_chunks("job_g", 1, &[(0, 0, "abc"), (1, 3, "def")])).unwrap();
        store.write(&of_chunks("job_g", 2, &[(7, 50, "uvw"), (8, 53, "xyz")])).unwrap();
        assert_eq!(store.load("job_g").unwrap().unwrap().chunks, vec![chunk(7, 50, JobStream::Stdout, "uvw"), chunk(8, 53, JobStream::Stdout, "xyz")]);
        assert_eq!(meta(&store, "job_g"), (50, 6));
        assert_eq!(store.read("job_g", &OutputQuery::from_after(0)).unwrap().unwrap(), json!({ "chunks": [{ "stream": "stdout", "text": "uvw" }, { "stream": "stdout", "text": "xyz" }], "next": 56, "end": 56, "dropped": true }));
        // One that joins on, no gap: both stay.
        store.write(&of_chunks("job_g", 3, &[(9, 56, "!")])).unwrap();
        assert_eq!(meta(&store, "job_g"), (50, 7));
        // More was printed and none of it is left: none is kept.
        store.write(&Snapshot { total_end: 90, ..of_chunks("job_g", 4, &[]) }).unwrap();
        assert_eq!(meta(&store, "job_g"), (90, 0));
    }

    /// The disk's tail, read back only as far as it may tell of, is what
    /// [`tail_chunks`] gives of all it keeps: wherever it starts, with a key
    /// across chunks, a name far back on its stream's line, and another
    /// stream between.
    #[test]
    fn the_disks_tail_is_the_tail_of_all_it_keeps() {
        let token = "Zq7w".repeat(20);
        let (long, noise) = (format!("{}\n", "x".repeat(3 * TAIL_LEAD_BYTES)), "ok\n".repeat(5_000));
        let (front, back) = token.split_at(33);
        let (bearer, rest) = (format!("> Authorization: Bearer {front}"), format!("{back}\r\n"));
        use JobStream::{Stderr, Stdout};
        let jobs: [&[(JobStream, &str)]; 5] = [
            &[(Stdout, &long), (Stdout, "one\n> Authorization: "), (Stdout, "Bearer "), (Stdout, &token), (Stdout, "\nafter\n")],
            &[(Stderr, "> Authorization: Bearer "), (Stdout, &noise), (Stderr, &token), (Stdout, "done\n")],
            &[(Stderr, "early\n"), (Stdout, &noise), (Stdout, &bearer), (Stderr, "warning: é\n"), (Stdout, &rest)],
            &[(Stdout, &long), (Stdout, &long[1..])],
            &[(Stderr, "é"), (Stdout, "é")],
        ];
        let dir = Dir::new("tail-reach");
        let store = JobOutputStore::open(&dir.db()).unwrap();
        for (n, chunks) in jobs.iter().enumerate() {
            let job = format!("job_{n}");
            store.write(&ended_chunks(&job, 1, chunks)).unwrap();
            let all: usize = chunks.iter().map(|(_, text)| text.len()).sum();
            for most in (0..400).chain([4_096, TAIL_LEAD_BYTES, 16_000, all, all + 1]) {
                let tail = store.tail(&job, most).unwrap();
                assert_eq!(tail, Some((all as u64, tail_chunks(chunks.iter().copied(), most))), "{n}, {most}");
                assert!(!tail.unwrap().1.contains("Zq7"), "{n}, {most}");
            }
        }
        // And it does not read on for a stream the tail holds nothing of.
        let mut reach = TailReach::of(4);
        reach.back_over(Stdout, "a line\nlast");
        assert!(reach.is_whole());
        let mut reach = TailReach::of(4);
        reach.back_over(Stdout, "no line ends, then last");
        assert!(!reach.is_whole());
        reach.back_over(Stderr, &noise);
        assert!(!reach.is_whole());
        reach.back_over(Stdout, "\n");
        assert!(reach.is_whole());
    }

    /// One stream's last line, its others long before or none: the tail is
    /// read without what the other stream printed between.
    #[test]
    fn a_tail_reads_back_over_the_one_stream_it_still_needs() {
        let dir = Dir::new("tail-sparse");
        let store = JobOutputStore::open(&dir.db()).unwrap();
        let (passes, token) = ("test some::case ... ok\n".repeat(400), "Zq7w".repeat(20));
        let last = format!("{token}\n");
        use JobStream::{Stderr, Stdout};
        let firsts: [&[(JobStream, &str)]; 4] = [&[], &[(Stderr, "early\n")], &[(Stderr, "early\n> Authorization: "), (Stderr, "Bearer ")], &[(Stdout, "no line ends here")]];
        for (n, first) in firsts.iter().enumerate() {
            let job = format!("job_{n}");
            let mut chunks = first.to_vec();
            chunks.extend(vec![(Stdout, passes.as_str()); 200]);
            chunks.push((Stderr, last.as_str()));
            store.write(&ended_chunks(&job, 1, &chunks)).unwrap();
            let all: usize = chunks.iter().map(|(_, text)| text.len()).sum();
            for most in [1, last.len() - 30, last.len(), 1_500] {
                let (tail, (rows, bytes)) = rows_read::by(|| store.tail(&job, most).unwrap());
                assert_eq!(tail, Some((all as u64, tail_chunks(chunks.iter().copied(), most))), "{n}, {most}");
                assert_eq!(tail.unwrap().1.contains("Zq7"), most > 1 && n != 2, "{n}, {most}");
                assert!(rows <= 5 && bytes <= 2 * passes.len() + 200, "{n}, {most}: {rows} chunks, {bytes} bytes");
            }
        }
    }

    /// A chunk numbered as one kept already that was printed past it, as by
    /// a hub that could not read what was kept of the job: refused, never
    /// passed over as written, and what is kept stays.
    #[test]
    fn chunks_that_do_not_go_on_from_what_is_kept_are_refused() {
        let dir = Dir::new("astray");
        let store = JobOutputStore::open(&dir.db()).unwrap();
        store.write(&of_chunks("job_s", 1, &[(0, 0, "abc"), (1, 3, "def")])).unwrap();
        // Numbered anew: less than was kept, more in as many chunks, and more
        // in more.
        let astray: [&[(u64, u64, &str)]; 3] = [&[(0, 0, "x")], &[(0, 0, "uvwxyz"), (1, 6, "!")], &[(0, 0, "u"), (1, 1, "v"), (2, 2, "wxyz!")]];
        for (n, chunks) in astray.iter().enumerate() {
            assert!(store.write(&of_chunks("job_s", 2, chunks)).is_err(), "{n}");
        }
        assert_eq!(text_of(&store, "job_s").as_deref(), Some("abcdef"));
        assert_eq!(store.stands("job_s").unwrap().unwrap().version, 1);
        // Its end alone, and what goes on, are written as ever.
        assert!(store.write(&of_chunks("job_s", 2, &[])).unwrap());
        assert!(store.write(&of_chunks("job_s", 3, &[(1, 3, "def"), (2, 6, "ghi")])).unwrap());
        assert_eq!(text_of(&store, "job_s").as_deref(), Some("abcdefghi"));
    }

    /// Each way a page is asked for from the head: the member's, a thread's,
    /// and a thread's by its default cap.
    fn pages(after: u64, max_bytes: usize) -> [OutputQuery; 3] {
        [(false, false), (true, false), (true, true)].map(|(cursor, bounded)| OutputQuery { after, max_bytes, from: JobOutputFrom::Head, grep: None, cursor, bounded })
    }

    /// A page read alone from the disk is, byte for byte, what it is read
    /// from all the disk keeps: from any byte, of any length, with keys
    /// across chunks and pages, lines of both streams at once, and the front
    /// cut.
    #[test]
    fn a_page_of_what_is_kept_reads_as_from_all_of_it() {
        let token = "Zq7w".repeat(6);
        let (front, back) = token.split_at(9);
        let bearer = format!("x\n> Authorization: Bearer {front}");
        let rest = format!("{back}\r\né\n");
        use JobStream::{Stderr, Stdout};
        let jobs: [&[(JobStream, &str)]; 4] = [
            &[(Stderr, "early\n"), (Stdout, &bearer), (Stderr, "warn"), (Stdout, &rest), (Stderr, "ing: é\n"), (Stdout, "done")],
            &[(Stderr, "> Authorization: "), (Stdout, "one\ntwo\n"), (Stderr, "Bearer "), (Stdout, "three\n"), (Stdout, "four\nfi"), (Stderr, &token), (Stdout, "ve\n"), (Stderr, " and on\nlast\n")],
            &[(Stdout, "no line ends é"), (Stdout, "é in any"), (Stderr, "of it"), (Stdout, " at all")],
            &[(Stdout, "é")],
        ];
        for keep in [u64::MAX, 70, 1] {
            let dir = Dir::new(&format!("page-{keep}"));
            let store = JobOutputStore::open_with(&dir.db(), Retention { disk_keep_bytes: keep, ..loose() }).unwrap();
            for (n, chunks) in jobs.iter().enumerate() {
                let job = format!("job_{n}");
                // Numbers with some left out find their chunks as well.
                let mut snap = ended_chunks(&job, 1, chunks);
                snap.chunks.iter_mut().for_each(|c| c.seq = 2 + c.seq * c.seq);
                store.write(&snap).unwrap();
                let all = store.load(&job).unwrap().unwrap();
                assert_eq!((all.first_at, snap.total_end - all.first_at), meta(&store, &job));
                let said = store.read(&job, &OutputQuery::from_after(0)).unwrap().unwrap().to_string();
                assert!(keep < u64::MAX || !said.contains("Zq7"), "the premise: {said}");
                for after in 0..snap.total_end + 2 {
                    for query in [1, 2, 5, 33, 1_000].into_iter().flat_map(|most| pages(after, most)) {
                        let whole = read_chunks(all.chunks.iter().map(|c| (c.at, c.stream, c.text.as_str())), all.total_end, &query);
                        let page = store.read(&job, &query).unwrap().unwrap();
                        assert_eq!(page.to_string(), whole.to_string(), "{keep}, {n}: {query:?}");
                    }
                }
            }
        }
        // None of it kept, nor any printed.
        let dir = Dir::new("page-none");
        let store = JobOutputStore::open(&dir.db()).unwrap();
        store.write(&snap("job_none", 1, "", None)).unwrap();
        assert_eq!(store.read("job_none", &OutputQuery::from_after(3)).unwrap().unwrap(), json!({ "chunks": [], "next": 3, "end": 0, "dropped": false }));
    }

    /// A page in the middle of a long job reads the chunks it stands in and
    /// the line it starts in alone, one stream's far back without what the
    /// other printed since.
    #[test]
    fn a_page_in_the_middle_of_a_long_job_reads_little_of_it() {
        let dir = Dir::new("page-bounded");
        let store = JobOutputStore::open(&dir.db()).unwrap();
        let passes = "test some::case ... ok\n".repeat(400);
        let mut chunks = vec![(JobStream::Stderr, "early\nand ")];
        chunks.extend(vec![(JobStream::Stdout, passes.as_str()); 40]);
        let middle: u64 = chunks.iter().map(|(_, text)| text.len() as u64).sum();
        chunks.push((JobStream::Stderr, "late"));
        chunks.extend(vec![(JobStream::Stdout, passes.as_str()); 40]);
        chunks.push((JobStream::Stderr, " at last\n"));
        store.write(&ended_chunks("job_long", 1, &chunks)).unwrap();
        let (all, (rows, bytes)) = rows_read::by(|| store.load("job_long").unwrap().unwrap());
        assert_eq!((rows, bytes as u64), (83, all.total_end));
        for after in [0, 20_000, middle - 1_000, middle + 2, all.total_end - 1_000, all.total_end] {
            for query in pages(after, AGENT_READ_DEFAULT) {
                let (page, (rows, bytes)) = rows_read::by(|| store.read("job_long", &query).unwrap().unwrap());
                let whole = read_chunks(all.chunks.iter().map(|c| (c.at, c.stream, c.text.as_str())), all.total_end, &query);
                assert!(page.to_string() == whole.to_string(), "{query:?}");
                assert!(rows <= 8 && bytes <= 4 * passes.len(), "{query:?}: {rows} chunks, {bytes} bytes");
            }
        }
    }

    /// [`tail_chunks`] of what stdout alone printed.
    fn tail_of(chunks: &[&str], most: usize) -> String {
        tail_chunks(chunks.iter().map(|text| (JobStream::Stdout, *text)), most)
    }

    /// A failed job's tail: its last bytes across chunks, in order, cut
    /// on a character boundary, and the total it printed; from the disk as
    /// from memory.
    #[test]
    fn the_tail_is_the_last_bytes_on_a_character_boundary() {
        assert_eq!(tail_of(&["abc", "def"], 4), "cdef");
        assert_eq!(tail_of(&["abc", "def"], 100), "abcdef");
        assert_eq!(tail_of(&[], 10), "");
        // "é" is two bytes: a cut inside it moves past it.
        assert_eq!(tail_of(&["xé", "z"], 2), "z");
        assert_eq!(tail_of(&["xé", "z"], 3), "éz");
        // A link's key is cut before the tail is: one across its start, or
        // brought into it by others cut after it, leaves no part.
        let key = "k3y".repeat(20);
        let line = format!("GET https://h/?_token={key}&x=1 200\n");
        for most in 1..line.len() * 3 {
            let tail = tail_of(&[line.as_str(), &line, &line], most);
            assert!(!tail.contains("k3y") && tail.len() <= most, "{most}: {tail}");
        }
        let many = line.repeat(60);
        for most in [40, 400, 4_000] {
            let tail = tail_of(&[many.as_str()], most);
            assert!(!tail.contains("k3y") && tail.ends_with("x=1 200\n"), "{most}: {tail}");
        }
        let dir = Dir::new("tail");
        let store = JobOutputStore::open(&dir.db()).unwrap();
        let c = |seq: u64, at: u64, text: &str| StoredChunk { seq, at, stream: JobStream::Stdout, text: text.to_owned() };
        let s = Snapshot { job: "job_t".into(), version: 1, total_end: 12, first_at: 0, kept_bytes: 12, ended: true, ended_at_ms: Some(1), min_seq: Some(0), chunks: vec![c(0, 0, "hello "), c(1, 6, "wörld")], git: None };
        store.write(&s).unwrap();
        assert_eq!(store.tail("job_t", 5).unwrap(), Some((12, "örld".to_owned())));
        assert_eq!(store.tail("job_none", 5).unwrap(), None);
    }

    /// One line with no space in it, full of links, keeps no part of a key
    /// wherever the tail's read starts: in each way a link is written, at
    /// the sizes a job's row, `op_wait` and a receipt keep.
    #[test]
    fn a_tail_of_one_unbroken_line_of_links_holds_no_part_of_a_key() {
        let hub = "abcdefghijklmnopqrstuvwxyz234567";
        let key = "Zq7".repeat(21);
        let parts = ["Zq7", "q7Z", "7Zq"];
        for (link, joined) in [
            (format!(r#"{{"u":"https://p.example/?_token={key}&x=1"}},"#), "minified JSON"),
            (format!(r#"{{"u":"https://p.example/?x=1\u0026_token={key}"}},"#), "JSON, its & escaped"),
            (format!("https%3A%2F%2Fp.example%2F%3F_token%3D{key}%26x%3D1%2C"), "percent-encoded, nothing plain between"),
            (format!(r#"{{"u":"https:\/\/r.example\/d\/{hub}\/{key}\/a.zip"}},"#), "a download, its slashes escaped"),
            (format!("https://r.example/d/{hub}/{key}/a.zip|"), "a download"),
            (format!("https://bot:{key}@git.example/r,"), "a password"),
        ] {
            let line = link.repeat(200);
            for most in [pill_proto::JOB_ENDED_TAIL_BYTES, 4_096, crate::job_receipts::SUMMARY_TAIL_BYTES] {
                for past in 0..link.len() + 3 {
                    // Each start of the read, by how much follows the links.
                    let output = format!("{line}{}", "-".repeat(past));
                    let tail = tail_of(&[output.as_str()], most);
                    assert!(!parts.iter().any(|part| tail.contains(part)), "{joined}, {most}, {past}: {tail}");
                    assert!(tail.len() <= most && tail.contains("[redacted]") | tail.contains("***"), "{joined}, {most}, {past}: {tail}");
                }
            }
        }
        // One long run that is no key keeps its tail whole.
        assert_eq!(tail_of(&["x".repeat(20_000).as_str()], 4_096), "x".repeat(4_096));
        assert_eq!(tail_of(&["é".repeat(9_000).as_str()], 4_096), "é".repeat(2_048));
    }

    /// Wherever a tail starts in what `curl -v` prints of a request, before
    /// the name of a token, inside it, or inside the token, short or long, no
    /// part of it is left: from one chunk, from chunks parted in the token,
    /// and with what stderr printed in the middle of it.
    #[test]
    fn a_tail_that_starts_anywhere_in_a_named_token_holds_no_part_of_it() {
        let token = |length: usize| "Zq7w".repeat(length / 4);
        for (name, length) in [("X-Blaxel-Preview-Token: ", 24), ("Authorization: Bearer ", 24), ("Authorization: Bearer ", 300), ("Authorization: Bearer ", 900), ("Authorization: Bearer ", 6_000)] {
            let token = token(length);
            let before = format!("{}\n> GET / HTTP/2\r\n> Host: h\r\n> {name}", "-".repeat(20));
            let after = "\r\n> Accept: */*\r\n\r\nHTTP/2 502\r\n";
            let whole = format!("{before}{token}{after}");
            let parted = before.len() + token.len() / 2;
            let want = format!("{before}[redacted]{after}");
            for most in 1..=whole.len() {
                let (first, rest) = whole.split_at(parted);
                let one = tail_of(&[&whole], most);
                assert_eq!(one, tail_of(&[first, rest], most), "{name}{length}, {most}");
                assert!(!["Zq7", "q7w", "7wZ", "wZq"].iter().any(|part| one.contains(part)) && one.len() <= most, "{name}{length}, {most}: {one}");
                assert!(want.ends_with(&one) || one.ends_with(after), "{name}{length}, {most}: {one}");
                // Stderr in the middle of it: its words stand, whole.
                let mixed = [(JobStream::Stdout, first), (JobStream::Stderr, "warning: slow\n"), (JobStream::Stdout, rest)];
                let tail = tail_chunks(mixed.into_iter(), most);
                assert!(!["Zq7", "q7w", "7wZ", "wZq"].iter().any(|part| tail.contains(part)) && tail.len() <= most, "{name}{length}, {most}: {tail}");
                assert!(most < rest.len() + 14 || tail.contains("warning: slow\n"), "{name}{length}, {most}: {tail}");
            }
        }
    }

    /// Each stream is read on its own before the tail: a name far back on
    /// one still tells its token though the other printed much since, and a
    /// line that is all one stream printed is shown whole.
    #[test]
    fn a_tail_reads_each_stream_on_its_own() {
        let noise = "ok\n".repeat(20_000);
        let chunks = [(JobStream::Stderr, "> Authorization: Bearer "), (JobStream::Stdout, noise.as_str()), (JobStream::Stderr, "Zq7wZq7wZq7wZq7wZq7w\n"), (JobStream::Stdout, "done\n")];
        for most in 1..200 {
            let tail = tail_chunks(chunks.into_iter(), most);
            assert!(!tail.contains("Zq") && !tail.contains("7w"), "{most}: {tail}");
        }
        let chunks = [(JobStream::Stderr, "Compiling\n"), (JobStream::Stdout, noise.as_str()), (JobStream::Stderr, "error: it failed\n"), (JobStream::Stdout, "done\n")];
        assert_eq!(tail_chunks(chunks.into_iter(), 31), "ok\nok\nok\nerror: it failed\ndone\n");
        // What was read before it is not shown in the place of what was cut.
        let (key, secret) = ("x".repeat(600), "s3cr3t".repeat(40));
        let text = format!("{secret}\n{}https://h/?_token={key}&end\n", "-".repeat(1_000));
        assert_eq!(tail_of(&[&text], 300), "&end\n");
    }

    /// Ended jobs go oldest end first, past what is kept at least and once
    /// old enough, or past the hard ceilings at any age; one that runs never.
    #[test]
    fn retention_lets_the_oldest_ended_go_and_never_one_that_runs() {
        let dir = Dir::new("retention");
        let retention = Retention { keep_jobs: 3, min_retain_ms: 1_000, hard_max_jobs: 5, hard_max_bytes: 100, ..Retention::default() };
        let store = JobOutputStore::open_with(&dir.db(), retention).unwrap();
        let now = 1_000_000;
        // One that runs, older than all: never let go.
        store.write(&snap("job_running", 1, "xxxx", None)).unwrap();
        // Old ends, written out of order: they go by when they ended.
        for (job, at) in [("job_old_2", now - 50_000), ("job_old_1", now - 60_000), ("job_old_3", now - 40_000)] {
            store.write(&snap(job, 1, "0123456789", Some(at))).unwrap();
        }
        // Young ends: kept past `keep_jobs`, up to the ceilings.
        for (job, at) in [("job_young_1", now - 500), ("job_young_2", now - 400)] {
            store.write(&snap(job, 1, "0123456789", Some(at))).unwrap();
        }
        let have = |store: &JobOutputStore| -> Vec<&str> {
            ["job_running", "job_old_1", "job_old_2", "job_old_3", "job_young_1", "job_young_2"].into_iter().filter(|j| store.stands(j).unwrap().is_some()).collect()
        };
        // Five ended, three kept at least: the two oldest go; the third old
        // one stays, within `keep_jobs`.
        assert_eq!(store.prune(now).unwrap(), 2);
        assert_eq!(have(&store), vec!["job_running", "job_old_3", "job_young_1", "job_young_2"]);
        // More young ones: past `keep_jobs` but young, kept up to the hard
        // ceiling of jobs; past it, the oldest go at any age.
        for (n, job) in ["job_y3", "job_y4", "job_y5"].into_iter().enumerate() {
            store.write(&snap(job, 1, "0123456789", Some(now - 300 + n as i64))).unwrap();
        }
        assert_eq!(store.prune(now).unwrap(), 1, "six ended, five at most: the oldest goes");
        assert_eq!(have(&store), vec!["job_running", "job_young_1", "job_young_2"]);
        assert!(store.stands("job_y5").unwrap().is_some());
        // The byte ceiling: one big young end pushes the oldest out.
        store.write(&snap("job_big", 1, &"b".repeat(70), Some(now - 10))).unwrap();
        let gone = store.prune(now).unwrap();
        assert!(gone >= 1);
        let left: u64 = ["job_young_1", "job_young_2", "job_y3", "job_y4", "job_y5", "job_big"].iter().filter_map(|j| store.stands(j).unwrap()).map(|s| s.total_end).sum();
        assert!(left <= 100, "within the byte ceiling: {left}");
        assert!(store.stands("job_big").unwrap().is_some(), "the newest stays");
        assert!(store.stands("job_young_1").unwrap().is_none(), "the oldest went first");
        assert!(store.stands("job_running").unwrap().is_some(), "one that runs is never let go");
        // Old enough now: down to `keep_jobs`.
        let later = now + 10_000;
        store.prune(later).unwrap();
        let ended = ["job_young_1", "job_young_2", "job_y3", "job_y4", "job_y5", "job_big"].iter().filter(|j| store.stands(j).unwrap().is_some()).count();
        assert_eq!(ended, 3);
        assert!(store.stands("job_running").unwrap().is_some());
    }

    /// A hub that starts again marks what was open here as ended, so it
    /// stays readable and is let go in its turn.
    #[test]
    fn the_sweep_ends_what_was_open_and_keeps_its_output() {
        let dir = Dir::new("sweep");
        let store = JobOutputStore::open(&dir.db()).unwrap();
        store.write(&snap("job_open", 3, "half way", None)).unwrap();
        store.write(&snap("job_done", 2, "all", Some(10))).unwrap();
        drop(store);
        let store = JobOutputStore::open(&dir.db()).unwrap();
        assert_eq!(store.sweep(99, |_| false).unwrap(), 1);
        let open = store.stands("job_open").unwrap().unwrap();
        assert_eq!((open.ended, open.ended_at_ms, open.version), (true, Some(99), 4));
        assert_eq!(text_of(&store, "job_open").as_deref(), Some("half way"));
        let done = store.stands("job_done").unwrap().unwrap();
        assert_eq!((done.ended_at_ms, done.version), (Some(10), 2), "an ended job is left as it was");
    }

    /// Reads go through a connection of their own: one is answered while
    /// the writer's is held (a write or a prune under way).
    #[test]
    fn reads_never_wait_on_the_writer() {
        let dir = Dir::new("reader");
        let store = JobOutputStore::open(&dir.db()).unwrap();
        store.write(&snap("job_r", 1, "kept", Some(5))).unwrap();
        let writing = store.conn();
        assert_eq!(text_of(&store, "job_r").as_deref(), Some("kept"));
        assert!(store.stands("job_r").unwrap().is_some_and(|s| s.ended));
        assert_eq!(store.load("job_r").unwrap().unwrap().total_end, 4);
        drop(writing);
        // And the reader sees what is written after it opened.
        store.write(&adds("job_r", 2, (1, 4), " more", Some(6))).unwrap();
        assert_eq!(text_of(&store, "job_r").as_deref(), Some("kept more"));
        let limit: i64 = store.conn().query_row("PRAGMA journal_size_limit", [], |row| row.get(0)).unwrap();
        assert_eq!(limit, 64 * 1024 * 1024);
    }

    /// P0-B.1: a store made before the Git columns gains them as it opens
    /// (once, however often it opens), its rows reading as from no Git;
    /// where in Git a job was packed from is kept across opening again,
    /// an unborn `HEAD` too, and a later snapshot that does not say it
    /// never unsays it.
    #[test]
    fn git_provenance_is_kept_and_a_store_from_before_gains_its_columns() {
        let dir = Dir::new("git-migrate");
        {
            let old = Connection::open(dir.db()).unwrap();
            old.execute_batch(SCHEMA).unwrap();
            old.execute_batch(
                "CREATE TABLE job_receipts (job_id TEXT PRIMARY KEY, scope TEXT NOT NULL, tree TEXT NOT NULL, command TEXT NOT NULL, env TEXT NOT NULL,
                 exit_code INTEGER NOT NULL, finished_at_ms INTEGER NOT NULL, output_bytes INTEGER NOT NULL, summary_tail TEXT NOT NULL, reused_of TEXT);",
            )
            .unwrap();
            old.execute(
                "INSERT INTO job_output_meta (job_id, total_end, first_at, kept_bytes, ended, ended_at_ms, updated_at_ms, version) VALUES ('job_legacy', 3, 0, 3, 1, 5, 5, 1)",
                [],
            )
            .unwrap();
            old.execute("INSERT INTO job_output_chunks (job_id, seq, at, stream, text) VALUES ('job_legacy', 0, 0, 'stdout', 'old')", []).unwrap();
            old.execute(
                "INSERT INTO job_receipts (job_id, scope, tree, command, env, exit_code, finished_at_ms, output_bytes, summary_tail, reused_of)
                 VALUES ('job_legacy', 'prj_a', 't1-x', 'true', 'auto|default', 0, 5, 3, 'old', NULL)",
                [],
            )
            .unwrap();
        }
        let store = JobOutputStore::open(&dir.db()).unwrap();
        drop(store);
        let store = JobOutputStore::open(&dir.db()).unwrap();
        for table in ["job_output_meta", "job_receipts"] {
            let cols: Vec<String> = store
                .conn()
                .prepare(&format!("SELECT name FROM pragma_table_info('{table}') WHERE name LIKE 'git_%' ORDER BY cid"))
                .unwrap()
                .query_map([], |row| row.get(0))
                .unwrap()
                .collect::<rusqlite::Result<_>>()
                .unwrap();
            assert_eq!(cols, ["git_head", "git_tree", "git_dirty", "git_dirty_paths"], "{table}");
        }
        let legacy = store.read("job_legacy", &OutputQuery::from_after(0)).unwrap().unwrap();
        assert_eq!(legacy, json!({ "chunks": [{ "stream": "stdout", "text": "old" }], "next": 3, "end": 3, "dropped": false }), "no Git keys from a row from before");
        assert_eq!(store.load("job_legacy").unwrap().unwrap().git, None);
        let receipt = store.receipt("job_legacy").unwrap().expect("a receipt from before still reads");
        assert_eq!((receipt.git.as_ref(), receipt.summary_tail.as_str()), (None, "old"));
        let said = receipt.said(false);
        assert!(["git_head", "git_tree", "git_dirty"].iter().all(|k| said.get(k).is_none()), "{said}");

        let git = PackGit { head: Some("a".repeat(40)), tree: Some("b".repeat(40)), dirty: true, dirty_paths: vec!["?? verify-src/".into()] };
        store.write(&Snapshot { git: Some(git.clone()), ..snap("job_git", 1, "built", None) }).unwrap();
        let unborn = PackGit { head: None, tree: None, dirty: false, dirty_paths: Vec::new() };
        store.write(&Snapshot { git: Some(unborn.clone()), ..snap("job_unborn", 1, "x", Some(9)) }).unwrap();
        // A later snapshot that says nothing of Git keeps what was said.
        store.write(&adds("job_git", 2, (1, 5), " and tested", Some(10))).unwrap();
        drop(store);
        let store = JobOutputStore::open(&dir.db()).unwrap();
        assert_eq!(store.load("job_git").unwrap().unwrap().git, Some(git.clone()));
        let read = store.read("job_git", &OutputQuery::from_after(0)).unwrap().unwrap();
        assert_eq!((read["git_head"].as_str(), read["git_tree"].as_str(), read["git_dirty"].as_bool()), (Some("a".repeat(40).as_str()), Some("b".repeat(40).as_str()), Some(true)));
        assert_eq!(read["git_dirty_paths"], json!(["?? verify-src/"]), "why it read dirty, kept through a later snapshot and a reopen");
        assert_eq!(read["end"], 16);
        assert_eq!(store.load("job_unborn").unwrap().unwrap().git, Some(unborn));
        let read = store.read("job_unborn", &OutputQuery::from_after(0)).unwrap().unwrap();
        assert!(read.get("git_head").is_none() && read.get("git_tree").is_none() && read.get("git_dirty_paths").is_none(), "{read}");
        assert_eq!(read["git_dirty"], false);
    }

    #[test]
    fn git_columns_read_back_as_they_were_written() {
        assert_eq!(git_from_cols(None, None, None, None), None);
        assert_eq!(git_from_cols(None, None, None, Some("[\"?? x\"]".into())), None, "paths alone say nothing of Git");
        for git in [
            PackGit { head: Some("a".repeat(40)), tree: Some("b".repeat(40)), dirty: false, dirty_paths: Vec::new() },
            PackGit { head: Some("c".repeat(64)), tree: Some("d".repeat(64)), dirty: true, dirty_paths: Vec::new() },
            PackGit { head: None, tree: None, dirty: true, dirty_paths: Vec::new() },
            PackGit { head: None, tree: None, dirty: false, dirty_paths: Vec::new() },
            PackGit { head: Some("a".repeat(40)), tree: Some("b".repeat(40)), dirty: true, dirty_paths: vec!["?? verify-src/".into(), " M \"a b\\tc.rs\"".into(), "…".into()] },
        ] {
            let (h, t, d, p) = git_cols(Some(&git));
            assert_eq!(p.is_some(), !git.dirty_paths.is_empty(), "NULL where there are none");
            assert_eq!(git_from_cols(h.map(str::to_owned), t.map(str::to_owned), d, p), Some(git));
        }
        // A column that does not read as a list reads as none.
        assert_eq!(git_from_cols(None, None, Some(1), Some("not json".into())), Some(PackGit { dirty: true, ..PackGit::default() }));
        let mut out = json!({});
        attach_git(&mut out, Some(&PackGit { dirty: true, dirty_paths: vec!["?? verify-src/".into()], ..PackGit::default() }));
        assert_eq!(out, json!({ "git_dirty": true, "git_dirty_paths": ["?? verify-src/"] }));
        let mut out = json!({ "end": 0 });
        attach_git(&mut out, None);
        assert_eq!(out, json!({ "end": 0 }));
    }

    /// Reads cut on character boundaries and say what was dropped.
    #[test]
    fn slices_cut_on_characters_and_say_what_was_dropped() {
        let chunks = [(10u64, JobStream::Stdout, "aé"), (13, JobStream::Stderr, "z")];
        assert_eq!(slice_chunks(chunks, 14, 0), json!({ "chunks": [{ "stream": "stdout", "text": "aé" }, { "stream": "stderr", "text": "z" }], "next": 14, "end": 14, "dropped": true }));
        assert_eq!(slice_chunks(chunks, 14, 10)["dropped"], false);
        // Inside the two bytes of "é": from its start.
        assert_eq!(slice_chunks(chunks, 14, 12)["chunks"][0]["text"], "é");
        assert_eq!(slice_chunks(chunks, 14, 14), json!({ "chunks": [], "next": 14, "end": 14, "dropped": false }));
        assert_eq!(slice_chunks(std::iter::empty(), 0, 0), json!({ "chunks": [], "next": 0, "end": 0, "dropped": false }));
    }

    fn chunk(seq: u64, at: u64, stream: JobStream, text: &str) -> StoredChunk {
        StoredChunk { seq, at, stream, text: text.to_owned() }
    }

    /// An ended job's snapshot of `chunks`, laid end to end from byte 0.
    fn ended_chunks(job: &str, ended_at: i64, chunks: &[(JobStream, &str)]) -> Snapshot {
        let mut at = 0u64;
        let chunks: Vec<StoredChunk> = chunks
            .iter()
            .enumerate()
            .map(|(seq, (stream, text))| {
                let c = chunk(seq as u64, at, *stream, text);
                at += text.len() as u64;
                c
            })
            .collect();
        Snapshot { job: job.to_owned(), version: 1, total_end: at, first_at: 0, kept_bytes: at, ended: true, ended_at_ms: Some(ended_at), min_seq: Some(0), chunks, git: None }
    }

    /// `first_at` and `kept_bytes` as the store's meta row has them.
    fn meta(store: &JobOutputStore, job: &str) -> (u64, u64) {
        store.conn().query_row("SELECT first_at, kept_bytes FROM job_output_meta WHERE job_id = ?1", [job], |row| Ok((row.get::<_, i64>(0)? as u64, row.get::<_, i64>(1)? as u64))).unwrap()
    }

    /// A loose retention, to be tightened field by field: nothing is cut or
    /// let go until a test says so.
    fn loose() -> Retention {
        Retention {
            keep_jobs: 1_000,
            min_retain_ms: i64::MAX,
            hard_max_jobs: 1_000,
            hard_max_bytes: u64::MAX,
            disk_keep_bytes: u64::MAX,
            compact_tail_bytes: 16,
            full_keep_jobs: 1_000,
            full_min_retain_ms: i64::MAX,
            full_max_bytes: u64::MAX,
        }
    }

    /// The defaults: output is cut to its tail long before any job is let
    /// go whole, and a job is let go only after days.
    #[test]
    fn the_default_retention_cuts_before_it_lets_go() {
        let r = Retention::default();
        assert_eq!((r.compact_tail_bytes, r.full_keep_jobs, r.full_min_retain_ms, r.full_max_bytes), (16 * 1024, 1024, 24 * 60 * 60 * 1000, 512 * 1024 * 1024));
        assert_eq!((r.keep_jobs, r.min_retain_ms, r.hard_max_jobs, r.hard_max_bytes), (4096, 7 * 24 * 60 * 60 * 1000, 32_768, 1024 * 1024 * 1024));
        assert!(r.full_max_bytes < r.hard_max_bytes && r.full_keep_jobs < r.keep_jobs && r.full_min_retain_ms < r.min_retain_ms);
        assert_eq!((r.disk_keep_bytes, DISK_KEEP_BYTES), (8 * 1024 * 1024, 8 * 1024 * 1024));
        assert!(r.compact_tail_bytes < r.disk_keep_bytes && (KEEP_BYTES as u64) < r.disk_keep_bytes);
        // The budget split: full-size output up to its ceiling, and every
        // other job kept as a tail, fit under the hard byte ceiling.
        const { assert!(DISK_FULL_MAX_BYTES + DISK_HARD_MAX_JOBS * COMPACT_TAIL_BYTES <= DISK_HARD_MAX_BYTES) };
        assert_eq!((ceil_char("aé", 0), ceil_char("aé", 2), ceil_char("aé", 3), ceil_char("aé", 9)), (0, 3, 3, 3));
    }

    /// Past the bytes kept whole, the oldest ended jobs are cut to their
    /// tail before any is let go: each still reads, from any byte, with
    /// what it printed in all, saying its front was dropped.
    #[test]
    fn compaction_keeps_the_tail_before_any_job_goes() {
        let dir = Dir::new("compact");
        let retention = Retention { full_max_bytes: 150, hard_max_bytes: 250, ..loose() };
        let store = JobOutputStore::open_with(&dir.db(), retention).unwrap();
        let now = 1_000_000;
        let line = |n: u64| format!("line {n:04} of forty bytes, give or take.\n");
        assert_eq!(line(1).len(), 40);
        for (job, at) in [("job_1", now - 300), ("job_2", now - 200), ("job_3", now - 100)] {
            let lines: Vec<String> = (0..2).map(line).collect();
            let text = format!("{}{}{}", lines[0], lines[1], &line(2)[..20]);
            store.write(&ended_chunks(job, at, &[(JobStream::Stdout, &lines[0]), (JobStream::Stderr, &lines[1]), (JobStream::Stdout, &text[80..])])).unwrap();
        }
        let before = store.load("job_3").unwrap().unwrap();
        // 300 bytes: the two oldest are cut (to 16 bytes each), and none go.
        assert_eq!(store.prune_with_stats(now).unwrap(), Pruned { compacted: 2, deleted: 0 });
        for job in ["job_1", "job_2"] {
            let read = store.read(job, &OutputQuery::from_after(0)).unwrap().expect("still read, never gone");
            assert_eq!(read, json!({ "chunks": [{ "stream": "stdout", "text": " 0002 of forty b" }], "next": 100, "end": 100, "dropped": true }), "{job}");
            assert_eq!(meta(&store, job), (84, 16));
            let stands = store.stands(job).unwrap().unwrap();
            assert_eq!((stands.ended, stands.ended_at_ms, stands.version, stands.total_end), (true, Some(if job == "job_1" { now - 300 } else { now - 200 }), 1, 100));
            assert_eq!(store.tail(job, 4).unwrap(), Some((100, "ty b".to_owned())));
            assert_eq!(store.tail(job, 1_000).unwrap(), Some((100, " 0002 of forty b".to_owned())));
            assert_eq!(store.read(job, &OutputQuery::from_after(90)).unwrap().unwrap(), json!({ "chunks": [{ "stream": "stdout", "text": "of forty b" }], "next": 100, "end": 100, "dropped": false }));
            assert_eq!(store.read(job, &OutputQuery::from_after(100)).unwrap().unwrap()["chunks"], json!([]));
        }
        assert_eq!(store.load("job_3").unwrap().unwrap(), before, "the newest is kept whole");
        // Within bounds now: a second prune does nothing.
        assert_eq!(store.prune_with_stats(now).unwrap(), Pruned::default());
        assert_eq!(store.prune(now).unwrap(), 0);
    }

    /// A cut inside a character moves past it; streams, numbers and where
    /// each byte starts stay as they were, and reads from the store answer
    /// as they would have of what is left.
    #[test]
    fn compaction_cuts_on_characters_and_keeps_offsets_and_streams() {
        let dir = Dir::new("compact-utf8");
        // Past `full_keep_jobs` and old enough: cut, at any byte count.
        let retention = Retention { compact_tail_bytes: 8, full_keep_jobs: 0, full_min_retain_ms: 1_000, ..loose() };
        let store = JobOutputStore::open_with(&dir.db(), retention).unwrap();
        let now = 1_000_000;
        // "ééé" is six bytes, at 4..10; eight bytes back from 13 is inside
        // its first "é" (4..6), so it keeps "éé" from 6.
        store.write(&ended_chunks("job_u", now - 5_000, &[(JobStream::Stdout, "aaaa"), (JobStream::Stderr, "ééé"), (JobStream::Stdout, "xyz")])).unwrap();
        // Ended too lately: kept whole.
        store.write(&ended_chunks("job_new", now - 10, &[(JobStream::Stdout, "a long line, longer than eight")])).unwrap();
        assert_eq!(store.prune_with_stats(now).unwrap(), Pruned { compacted: 1, deleted: 0 });
        let loaded = store.load("job_u").unwrap().unwrap();
        assert_eq!(loaded.chunks, vec![chunk(1, 6, JobStream::Stderr, "éé"), chunk(2, 10, JobStream::Stdout, "xyz")]);
        assert_eq!((loaded.total_end, loaded.version), (13, 1));
        assert_eq!(meta(&store, "job_u"), (6, 7));
        assert_eq!(store.read("job_u", &OutputQuery::from_after(0)).unwrap().unwrap(), json!({ "chunks": [{ "stream": "stderr", "text": "éé" }, { "stream": "stdout", "text": "xyz" }], "next": 13, "end": 13, "dropped": true }));
        // From inside the second "é" (8..10): from its start, as before.
        assert_eq!(store.read("job_u", &OutputQuery::from_after(9)).unwrap().unwrap(), json!({ "chunks": [{ "stream": "stderr", "text": "é" }, { "stream": "stdout", "text": "xyz" }], "next": 13, "end": 13, "dropped": false }));
        assert_eq!(store.read("job_u", &OutputQuery::from_after(11)).unwrap().unwrap()["chunks"], json!([{ "stream": "stdout", "text": "yz" }]));
        let memory = slice_chunks(loaded.chunks.iter().map(|c| (c.at, c.stream, c.text.as_str())), 13, 8);
        assert_eq!(store.read("job_u", &OutputQuery::from_after(8)).unwrap().unwrap(), memory);
        assert_eq!(store.tail("job_u", 5).unwrap(), Some((13, "éxyz".to_owned())));
        assert_eq!(store.tail("job_u", 4).unwrap(), Some((13, "xyz".to_owned())));
        assert_eq!(meta(&store, "job_new").1, 30, "a young one is kept whole");

        // Room for less than a character of the straddling chunk: it goes whole.
        let dir = Dir::new("compact-utf8-drop");
        let store = JobOutputStore::open_with(&dir.db(), Retention { compact_tail_bytes: 4, ..retention }).unwrap();
        store.write(&ended_chunks("job_d", now - 5_000, &[(JobStream::Stdout, "aaaa"), (JobStream::Stderr, "ééé"), (JobStream::Stdout, "xyz")])).unwrap();
        assert_eq!(store.prune_with_stats(now).unwrap().compacted, 1);
        assert_eq!(store.load("job_d").unwrap().unwrap().chunks, vec![chunk(2, 10, JobStream::Stdout, "xyz")]);
        assert_eq!(meta(&store, "job_d"), (10, 3));
        assert_eq!(store.read("job_d", &OutputQuery::from_after(0)).unwrap().unwrap(), json!({ "chunks": [{ "stream": "stdout", "text": "xyz" }], "next": 13, "end": 13, "dropped": true }));
        // One chunk alone, bigger than the tail: its back is kept.
        store.write(&ended_chunks("job_one", now - 5_000, &[(JobStream::Stderr, "0123456789")])).unwrap();
        store.prune(now).unwrap();
        assert_eq!(store.load("job_one").unwrap().unwrap().chunks, vec![chunk(0, 6, JobStream::Stderr, "6789")]);
        assert_eq!(meta(&store, "job_one"), (6, 4));
    }

    /// P0-B.1: a job cut to its tail keeps where in Git its folder was
    /// packed from, said as before beside what was dropped.
    #[test]
    fn compaction_keeps_git_provenance() {
        let dir = Dir::new("compact-git");
        let retention = Retention { full_keep_jobs: 0, full_min_retain_ms: 0, ..loose() };
        let store = JobOutputStore::open_with(&dir.db(), retention).unwrap();
        let git = PackGit { head: Some("a".repeat(40)), tree: Some("b".repeat(40)), dirty: true, dirty_paths: vec!["?? verify-src/".into(), " M src/lib.rs".into()] };
        store.write(&Snapshot { git: Some(git.clone()), ..ended_chunks("job_g", 1, &[(JobStream::Stdout, &"x".repeat(100))]) }).unwrap();
        assert_eq!(store.prune_with_stats(1_000_000).unwrap(), Pruned { compacted: 1, deleted: 0 });
        assert_eq!(meta(&store, "job_g"), (84, 16));
        assert_eq!(store.load("job_g").unwrap().unwrap().git, Some(git));
        let read = store.read("job_g", &OutputQuery::from_after(0)).unwrap().unwrap();
        assert_eq!(read["dropped"], true);
        assert_eq!((read["git_head"].as_str(), read["git_tree"].as_str(), read["git_dirty"].as_bool()), (Some("a".repeat(40).as_str()), Some("b".repeat(40).as_str()), Some(true)));
        assert_eq!(read["git_dirty_paths"], json!(["?? verify-src/", " M src/lib.rs"]), "why it read dirty survives compaction");
    }

    /// Cut from many chunks, a job keeps exactly its newest bytes that fit
    /// on a character boundary, wherever the cut falls: where they start, how
    /// many they are, and where in Git its folder was packed from.
    #[test]
    fn compaction_of_many_chunks_keeps_exactly_the_newest_that_fit() {
        let printed: Vec<String> = (0..30).map(|n| format!("{n}{}", "é".repeat(n % 5))).collect();
        let whole = printed.concat();
        let parts: Vec<(JobStream, &str)> = printed.iter().enumerate().map(|(n, text)| (if n % 3 == 0 { JobStream::Stderr } else { JobStream::Stdout }, text.as_str())).collect();
        let git = PackGit { head: Some("a".repeat(40)), tree: Some("b".repeat(40)), dirty: true, dirty_paths: vec!["?? verify-src/".into()] };
        for tail in 1..40 {
            let dir = Dir::new(&format!("compact-many-{tail}"));
            let store = JobOutputStore::open_with(&dir.db(), Retention { compact_tail_bytes: tail, full_keep_jobs: 0, full_min_retain_ms: 0, ..loose() }).unwrap();
            let all = Snapshot { git: Some(git.clone()), ..ended_chunks("job_m", 1, &parts) };
            store.write(&all).unwrap();
            assert_eq!(store.prune_with_stats(1_000).unwrap(), Pruned { compacted: 1, deleted: 0 });
            let first = ceil_char(&whole, whole.len() - tail as usize) as u64;
            assert_eq!(meta(&store, "job_m"), (first, whole.len() as u64 - first), "{tail}");
            let want: Vec<StoredChunk> = all
                .chunks
                .iter()
                .filter(|c| c.at + c.text.len() as u64 > first)
                .map(|c| chunk(c.seq, c.at.max(first), c.stream, &c.text[first.saturating_sub(c.at) as usize..]))
                .collect();
            assert_eq!(store.load("job_m").unwrap(), Some(Loaded { version: 1, total_end: whole.len() as u64, first_at: first, newest: want.last().map(|c| c.seq), chunks: want, git: Some(git.clone()) }), "{tail}");
        }
    }

    /// A job that runs is never cut nor let go, however big and old.
    #[test]
    fn compaction_never_touches_a_job_that_runs() {
        let dir = Dir::new("compact-running");
        let retention = Retention { full_max_bytes: 0, hard_max_bytes: 0, hard_max_jobs: 0, keep_jobs: 0, min_retain_ms: 0, full_keep_jobs: 0, full_min_retain_ms: 0, ..loose() };
        let store = JobOutputStore::open_with(&dir.db(), retention).unwrap();
        let mut running = ended_chunks("job_running", 0, &[(JobStream::Stdout, &"r".repeat(100)), (JobStream::Stderr, &"s".repeat(100))]);
        running.ended = false;
        running.ended_at_ms = None;
        store.write(&running).unwrap();
        let before = store.load("job_running").unwrap().unwrap();
        store.write(&ended_chunks("job_ended", 1, &[(JobStream::Stdout, &"e".repeat(100))])).unwrap();
        // The ended one is cut, then let go (past every ceiling); the one
        // that runs stays as it was.
        assert_eq!(store.prune_with_stats(1_000_000).unwrap(), Pruned { compacted: 1, deleted: 1 });
        assert_eq!(store.load("job_running").unwrap().unwrap(), before);
        assert_eq!(meta(&store, "job_running"), (0, 200));
        assert!(!store.stands("job_running").unwrap().unwrap().ended);
        assert_eq!(store.stands("job_ended").unwrap(), None);
        assert_eq!(store.prune_with_stats(2_000_000).unwrap(), Pruned::default());
        assert_eq!(store.load("job_running").unwrap().unwrap(), before);
    }

    /// Jobs are let go whole only once old enough past `keep_jobs`, or past
    /// the hard ceilings once cutting every one left them still past.
    #[test]
    fn jobs_go_whole_only_after_the_retention_or_past_the_hard_ceilings() {
        const DAY: i64 = 24 * 60 * 60 * 1000;
        let dir = Dir::new("compact-archive");
        let retention = Retention { keep_jobs: 1, min_retain_ms: 7 * DAY, ..loose() };
        let store = JobOutputStore::open_with(&dir.db(), retention).unwrap();
        let now = 100 * DAY;
        store.write(&ended_chunks("job_a", now - DAY, &[(JobStream::Stdout, "a")])).unwrap();
        store.write(&ended_chunks("job_b", now - DAY + 1, &[(JobStream::Stdout, "b")])).unwrap();
        assert_eq!(store.prune_with_stats(now).unwrap(), Pruned::default(), "a day old: kept");
        assert_eq!(store.prune_with_stats(now + 6 * DAY - 1).unwrap(), Pruned::default(), "just short of seven days: kept");
        assert_eq!(store.prune_with_stats(now + 6 * DAY).unwrap(), Pruned { compacted: 0, deleted: 1 }, "seven days: the oldest goes, down to `keep_jobs`");
        assert_eq!(store.stands("job_a").unwrap(), None);
        assert!(store.stands("job_b").unwrap().is_some());

        // Past the hard byte ceiling: every job is cut first, and only what
        // is still past it goes, oldest first.
        let dir = Dir::new("compact-hard");
        let store = JobOutputStore::open_with(&dir.db(), Retention { hard_max_bytes: 40, ..loose() }).unwrap();
        for (n, job) in ["job_1", "job_2", "job_3"].into_iter().enumerate() {
            store.write(&ended_chunks(job, now - 100 + n as i64, &[(JobStream::Stdout, &"x".repeat(100))])).unwrap();
        }
        // 300 bytes: cut to 16 each (48), then the oldest goes (32).
        assert_eq!(store.prune_with_stats(now).unwrap(), Pruned { compacted: 3, deleted: 1 });
        assert_eq!(store.stands("job_1").unwrap(), None);
        for job in ["job_2", "job_3"] {
            assert_eq!(meta(&store, job), (84, 16));
            assert_eq!(store.read(job, &OutputQuery::from_after(0)).unwrap().unwrap()["end"], 100);
        }
        // Past the hard ceiling on jobs: the oldest goes, however young.
        let dir = Dir::new("compact-hard-jobs");
        let store = JobOutputStore::open_with(&dir.db(), Retention { hard_max_jobs: 1, ..loose() }).unwrap();
        store.write(&ended_chunks("job_x", now - 2, &[(JobStream::Stdout, "x")])).unwrap();
        store.write(&ended_chunks("job_y", now - 1, &[(JobStream::Stdout, "y")])).unwrap();
        assert_eq!(store.prune(now).unwrap(), 1);
        assert_eq!(store.stands("job_x").unwrap(), None);
    }

    /// Past the soft bounds alone, one prune cuts at most
    /// `COMPACT_BATCH_MOST` jobs, the oldest; the next cuts the rest.
    #[test]
    fn compaction_past_soft_bounds_is_batched() {
        let dir = Dir::new("compact-batch");
        let retention = Retention { full_keep_jobs: 0, full_min_retain_ms: 0, ..loose() };
        let store = JobOutputStore::open_with(&dir.db(), retention).unwrap();
        let many = COMPACT_BATCH_MOST + 6;
        for n in 0..many {
            store.write(&ended_chunks(&format!("job_{n:03}"), n as i64, &[(JobStream::Stdout, &"z".repeat(20))])).unwrap();
        }
        assert_eq!(store.prune_with_stats(1_000).unwrap(), Pruned { compacted: COMPACT_BATCH_MOST, deleted: 0 });
        assert_eq!(meta(&store, "job_000").1, 16);
        assert_eq!(meta(&store, &format!("job_{:03}", COMPACT_BATCH_MOST - 1)).1, 16);
        assert_eq!(meta(&store, &format!("job_{:03}", COMPACT_BATCH_MOST)).1, 20, "past the batch: next time");
        assert_eq!(store.prune_with_stats(1_000).unwrap(), Pruned { compacted: 6, deleted: 0 });
        assert_eq!(store.prune_with_stats(1_000).unwrap(), Pruned::default());

        // No tail to cut to, or one as big as all that is kept: never cut.
        for tail in [0, 30] {
            let dir = Dir::new(&format!("compact-off-{tail}"));
            let store = JobOutputStore::open_with(&dir.db(), Retention { compact_tail_bytes: tail, disk_keep_bytes: 30, ..retention }).unwrap();
            store.write(&ended_chunks("job_off", 0, &[(JobStream::Stdout, &"z".repeat(20))])).unwrap();
            assert_eq!(store.prune_with_stats(1_000).unwrap(), Pruned::default());
            assert_eq!(meta(&store, "job_off").1, 20);
        }
    }

    /// The full-size byte ceiling counts only jobs kept whole: many tails
    /// already cut never push young full-size jobs to be cut; past the
    /// hard ceiling they are cut, before any job goes.
    #[test]
    fn the_full_byte_ceiling_counts_only_jobs_kept_whole() {
        let dir = Dir::new("compact-full-bytes");
        let retention = Retention { full_max_bytes: 250, hard_max_bytes: 500, ..loose() };
        let store = JobOutputStore::open_with(&dir.db(), retention).unwrap();
        let now = 1_000_000;
        // Twenty small ended jobs, each within the tail: 320 bytes.
        for n in 0..20 {
            store.write(&ended_chunks(&format!("job_small_{n:02}"), now - 1_000 + n, &[(JobStream::Stdout, &"s".repeat(16))])).unwrap();
        }
        // Two young full-size ones: 120 bytes kept whole, under
        // `full_max_bytes`, though all ended bytes (440) are past it.
        store.write(&ended_chunks("job_full_1", now - 20, &[(JobStream::Stdout, &"f".repeat(60))])).unwrap();
        store.write(&ended_chunks("job_full_2", now - 10, &[(JobStream::Stdout, &"g".repeat(60))])).unwrap();
        // 440 bytes ended (under the hard ceiling), 120 kept whole: none cut.
        assert_eq!(store.prune_with_stats(now).unwrap(), Pruned::default(), "tails never count against the full-size ceiling");
        assert_eq!((meta(&store, "job_full_1").1, meta(&store, "job_full_2").1), (60, 60));
        // Past the hard ceiling (560 > 500): the oldest full-size job is
        // cut (to 16, 516 bytes left), then the next (472); none goes.
        store.write(&ended_chunks("job_full_3", now - 5, &[(JobStream::Stdout, &"h".repeat(120))])).unwrap();
        assert_eq!(store.prune_with_stats(now).unwrap(), Pruned { compacted: 2, deleted: 0 });
        assert_eq!((meta(&store, "job_full_1").1, meta(&store, "job_full_2").1, meta(&store, "job_full_3").1), (16, 16, 120));
        assert_eq!(store.read("job_full_1", &OutputQuery::from_after(0)).unwrap().unwrap(), json!({ "chunks": [{ "stream": "stdout", "text": "f".repeat(16) }], "next": 60, "end": 60, "dropped": true }));
        assert!((0..20).all(|n| meta(&store, &format!("job_small_{n:02}")).1 == 16), "every small job stays");
    }

    /// `chunks` laid end to end from byte `from`, and where they end.
    fn laid<'a>(from: u64, chunks: &[(JobStream, &'a str)]) -> (Vec<(u64, JobStream, &'a str)>, u64) {
        let mut at = from;
        let laid = chunks
            .iter()
            .map(|(stream, text)| {
                let c = (at, *stream, *text);
                at += text.len() as u64;
                c
            })
            .collect();
        (laid, at)
    }

    /// The query `args` ask for (a `job` added), or why it is refused.
    fn ask(mut args: Value) -> Result<OutputQuery, String> {
        args["job"] = json!("job_01M9D1C1B0AAH8K71QE6PTNPP8");
        OutputQuery::from_args(&serde_json::from_value(args).expect("arguments"))
    }

    fn read(chunks: &[(u64, JobStream, &str)], end: u64, args: Value) -> Value {
        read_chunks(chunks.iter().copied(), end, &ask(args).expect("a query"))
    }

    /// The texts a read gave, as (stream, text).
    fn said(read: &Value) -> Vec<(String, String)> {
        read["chunks"].as_array().unwrap().iter().map(|c| (c["stream"].as_str().unwrap().to_owned(), c["text"].as_str().unwrap().to_owned())).collect()
    }

    fn out(text: &str) -> (String, String) {
        ("stdout".to_owned(), text.to_owned())
    }

    fn err(text: &str) -> (String, String) {
        ("stderr".to_owned(), text.to_owned())
    }

    /// `max_bytes` caps a read from the head, cut on characters; reading
    /// on from `next` gives the rest, byte for byte; more than `READ_MOST`
    /// is read as `READ_MOST`.
    #[test]
    fn max_bytes_caps_a_read_and_reading_on_gives_the_rest() {
        let (chunks, end) = laid(0, &[(JobStream::Stdout, "hello\n"), (JobStream::Stderr, "world\n")]);
        assert_eq!(read(&chunks, end, json!({ "max_bytes": 4 })), json!({ "chunks": [{ "stream": "stdout", "text": "hell" }], "next": 4, "end": 12, "dropped": false }));
        assert_eq!(said(&read(&chunks, end, json!({ "after": 4, "max_bytes": 4 }))), [out("o\n"), err("wo")]);
        assert_eq!(read(&chunks, end, json!({ "after": 4, "max_bytes": 4 }))["next"], 8);
        let mut after = 0u64;
        let mut whole = String::new();
        for _ in 0..10 {
            let page = read(&chunks, end, json!({ "after": after, "max_bytes": 5 }));
            whole.extend(said(&page).into_iter().map(|(_, text)| text));
            after = page["next"].as_u64().unwrap();
            if after == end {
                break;
            }
        }
        assert_eq!((whole.as_str(), after), ("hello\nworld\n", end));
        assert_eq!(ask(json!({ "max_bytes": 1_000_000 })).unwrap().max_bytes, READ_MOST);
        assert_eq!(ask(json!({ "max_bytes": u32::MAX })).unwrap().max_bytes, READ_MOST);
        assert_eq!(ask(json!({})).unwrap().max_bytes, READ_MOST);
        // Left out, the read is the one it always was.
        assert_eq!(read(&chunks, end, json!({ "after": 3 })), slice_chunks(chunks.iter().copied(), end, 3));
    }

    /// A cap that lands inside a character stops before it; one smaller
    /// than the character at the start gives that character, so reading
    /// on always gets somewhere; past the first piece it never goes over.
    #[test]
    fn max_bytes_cuts_on_characters_and_always_reads_on() {
        let (chunks, end) = laid(0, &[(JobStream::Stdout, "aéb")]);
        assert_eq!(read(&chunks, end, json!({ "max_bytes": 2 })), json!({ "chunks": [{ "stream": "stdout", "text": "a" }], "next": 1, "end": 4, "dropped": false }));
        assert_eq!(read(&chunks, end, json!({ "after": 1, "max_bytes": 1 })), json!({ "chunks": [{ "stream": "stdout", "text": "é" }], "next": 3, "end": 4, "dropped": false }));
        assert_eq!(read(&chunks, end, json!({ "after": 3, "max_bytes": 1 }))["chunks"][0]["text"], "b");
        let (chunks, end) = laid(0, &[(JobStream::Stdout, "a"), (JobStream::Stderr, "é")]);
        assert_eq!(read(&chunks, end, json!({ "max_bytes": 2 })), json!({ "chunks": [{ "stream": "stdout", "text": "a" }], "next": 1, "end": 3, "dropped": false }));
        // A character wider than the cap, given whole, then a chunk after
        // it: no room is left (never less than none), and that is all.
        let (chunks, end) = laid(0, &[(JobStream::Stdout, "é"), (JobStream::Stdout, "x")]);
        assert_eq!(read(&chunks, end, json!({ "max_bytes": 1 })), json!({ "chunks": [{ "stream": "stdout", "text": "é" }], "next": 2, "end": 3, "dropped": false }));
        let (chunks, end) = laid(0, &[(JobStream::Stdout, "Done ✓"), (JobStream::Stdout, "\nnext step\n")]);
        assert_eq!(read(&chunks, end, json!({ "after": 5, "max_bytes": 2 })), json!({ "chunks": [{ "stream": "stdout", "text": "✓" }], "next": 8, "end": 19, "dropped": false }));
    }

    /// `from: "tail"` gives the newest `max_bytes` kept, each chunk's
    /// stream as it was, starting on a character, never over the cap;
    /// `dropped` says part of what was asked for is no longer kept.
    #[test]
    fn the_tail_reads_the_newest_bytes_by_stream() {
        let (chunks, end) = laid(0, &[(JobStream::Stdout, "one\n"), (JobStream::Stderr, "two\n"), (JobStream::Stdout, "three\n")]);
        assert_eq!(read(&chunks, end, json!({ "from": "tail", "max_bytes": 6 })), json!({ "chunks": [{ "stream": "stdout", "text": "three\n" }], "next": 14, "end": 14, "dropped": false }));
        assert_eq!(said(&read(&chunks, end, json!({ "from": "tail", "max_bytes": 8 }))), [err("o\n"), out("three\n")]);
        assert_eq!(said(&read(&chunks, end, json!({ "from": "tail", "max_bytes": 100 }))), [out("one\n"), err("two\n"), out("three\n")]);
        assert_eq!(said(&read(&chunks, end, json!({ "from": "tail", "after": 0 }))).len(), 3, "`after: 0` is no `after`");
        // Its front let go: dropped only when the tail asked reaches past it.
        let (kept, end) = laid(4, &[(JobStream::Stderr, "two\n"), (JobStream::Stdout, "three\n")]);
        assert_eq!(read(&kept, end, json!({ "from": "tail", "max_bytes": 100 }))["dropped"], true);
        assert_eq!(read(&kept, end, json!({ "from": "tail", "max_bytes": 10 })), json!({ "chunks": [{ "stream": "stderr", "text": "two\n" }, { "stream": "stdout", "text": "three\n" }], "next": 14, "end": 14, "dropped": false }));
        // On a character, never over the cap.
        let (chunks, end) = laid(0, &[(JobStream::Stdout, "aéb")]);
        assert_eq!(said(&read(&chunks, end, json!({ "from": "tail", "max_bytes": 2 }))), [out("b")]);
        assert_eq!(said(&read(&chunks, end, json!({ "from": "tail", "max_bytes": 3 }))), [out("éb")]);
        let (chunks, end) = laid(0, &[(JobStream::Stdout, "aé")]);
        assert_eq!(read(&chunks, end, json!({ "from": "tail", "max_bytes": 1 })), json!({ "chunks": [], "next": 3, "end": 3, "dropped": false }));
        assert_eq!(read(&[], 0, json!({ "from": "tail" })), json!({ "chunks": [], "next": 0, "end": 0, "dropped": false }));
    }

    /// A job's log, its lines printed across chunks and both streams.
    fn log() -> (Vec<(u64, JobStream, &'static str)>, u64) {
        laid(0, &[(JobStream::Stdout, "compiling foo\nwarn"), (JobStream::Stdout, "ing: unused\nERROR one\n"), (JobStream::Stderr, "error: two\r\n"), (JobStream::Stdout, "done\n")])
    }

    /// `grep` keeps the lines holding its text, a line printed across
    /// chunks of one stream read as one; case counts only when `grep`
    /// holds an uppercase letter, or as `case_sensitive` says.
    #[test]
    fn grep_keeps_matching_lines_with_smart_case() {
        let (chunks, end) = log();
        assert_eq!(read(&chunks, end, json!({ "grep": "warning" })), json!({ "chunks": [{ "stream": "stdout", "text": "warning: unused\n" }], "next": end, "end": end, "dropped": false, "truncated": false }));
        assert_eq!(said(&read(&chunks, end, json!({ "grep": "error" }))), [out("ERROR one\n"), err("error: two\r\n")]);
        assert_eq!(said(&read(&chunks, end, json!({ "grep": "ERROR" }))), [out("ERROR one\n")]);
        assert_eq!(said(&read(&chunks, end, json!({ "grep": "error", "case_sensitive": true }))), [err("error: two\r\n")]);
        assert_eq!(said(&read(&chunks, end, json!({ "grep": "ERROR", "case_sensitive": false }))), [out("ERROR one\n"), err("error: two\r\n")]);
        assert_eq!(said(&read(&chunks, end, json!({ "grep": "nowhere" }))), Vec::<(String, String)>::new());
        // A pattern's own characters are text, not a regular expression.
        assert!(said(&read(&chunks, end, json!({ "grep": "e.r" }))).is_empty());
        // Case beyond ASCII.
        let (chunks, end) = laid(0, &[(JobStream::Stdout, "Straße ÉCOLE\nother\n")]);
        assert_eq!(said(&read(&chunks, end, json!({ "grep": "école" }))), [out("Straße ÉCOLE\n")]);
        assert!(said(&read(&chunks, end, json!({ "grep": "école", "case_sensitive": true }))).is_empty());
    }

    /// With `regex`, `grep` is a regular expression, its `$` at a line's
    /// end before LF or CRLF alike.
    #[test]
    fn grep_as_a_regular_expression() {
        let (chunks, end) = log();
        assert_eq!(said(&read(&chunks, end, json!({ "grep": "two$", "regex": true }))), [err("error: two\r\n")]);
        assert_eq!(said(&read(&chunks, end, json!({ "grep": "^(compiling|done)$|unused$", "regex": true }))).concat_texts(), "warning: unused\ndone\n");
        // Lines of one stream in a row are one chunk.
        assert_eq!(said(&read(&chunks, end, json!({ "grep": "one$|^done", "regex": true }))), [out("ERROR one\ndone\n")]);
        assert_eq!(said(&read(&chunks, end, json!({ "grep": "e.r", "regex": true }))), [out("ERROR one\n"), err("error: two\r\n")]);
    }

    trait Texts {
        fn concat_texts(&self) -> String;
    }

    impl Texts for Vec<(String, String)> {
        fn concat_texts(&self) -> String {
            self.iter().map(|(_, text)| text.as_str()).collect()
        }
    }

    /// Streams are never joined into one line, nor bytes of one stream
    /// that do not follow each other; a piece with no line end is never
    /// glued to the next.
    #[test]
    fn grep_lines_keep_to_their_stream() {
        let (chunks, end) = laid(0, &[(JobStream::Stdout, "ab"), (JobStream::Stderr, "cd\n"), (JobStream::Stdout, "ef\n")]);
        assert!(said(&read(&chunks, end, json!({ "grep": "bcd" }))).is_empty());
        assert!(said(&read(&chunks, end, json!({ "grep": "abef" }))).is_empty());
        assert_eq!(said(&read(&chunks, end, json!({ "grep": "ab" }))), [out("ab")]);
        let (chunks, end) = laid(0, &[(JobStream::Stdout, "x1"), (JobStream::Stderr, "y\n"), (JobStream::Stdout, "x2\n")]);
        assert_eq!(said(&read(&chunks, end, json!({ "grep": "x" }))), [out("x1"), out("x2\n")]);
        let (chunks, end) = laid(0, &[(JobStream::Stdout, "x1\nx2")]);
        assert_eq!(said(&read(&chunks, end, json!({ "grep": "x" }))), [out("x1\nx2")]);
    }

    /// What was kept before output was cut as it is printed: every read cuts
    /// a key in it, parted over chunks (another stream's between them) or
    /// pages, and counts bytes as they are kept, so reading on from `next`,
    /// from any byte and by any step, neither skips, repeats nor loops.
    #[test]
    fn a_key_kept_raw_is_cut_from_every_read_and_no_byte_is_lost() {
        let token = "0paque-t0ken-0123456789";
        let (chunks, end) = laid(
            0,
            &[
                (JobStream::Stdout, "é one\nASCII_TOKEN=0paque-t0k"),
                (JobStream::Stderr, "warn h?_token=k3y"),
                (JobStream::Stdout, "en-0123456789\ntwo \"ASCII_TOKEN\": \"0paque-t0ken-0123456789\", \"h?_token=k3y&\"\n"),
                (JobStream::Stderr, "-0 ok\n"),
                (JobStream::Stdout, "last é"),
            ],
        );
        let stdout = "é one\nASCII_TOKEN=[redacted]\ntwo \"ASCII_TOKEN\": \"[redacted]\", \"h?_token=[redacted]&\"\nlast é";
        let of = |read: &Value, stream: &str| -> String { read["chunks"].as_array().unwrap().iter().filter(|c| c["stream"] == stream).filter_map(|c| c["text"].as_str()).collect() };
        for ask in [read, read_thread] {
            let whole = ask(&chunks, end, json!({ "after": 0, "max_bytes": 60_000 }));
            assert_eq!((of(&whole, "stdout").as_str(), of(&whole, "stderr").as_str()), (stdout, "warn h?_token=[redacted] ok\n"));
            assert_eq!((whole["next"].as_u64(), whole["end"].as_u64(), whole["dropped"].as_bool()), (Some(end), Some(end), Some(false)));
            for step in [1, 2, 3, 7, 20, 64] {
                let (mut after, mut out, mut err, mut reads) = (0, String::new(), String::new(), 0);
                while after < end {
                    let page = ask(&chunks, end, json!({ "after": after, "max_bytes": step }));
                    let next = page["next"].as_u64().unwrap();
                    assert!(next > after && page["end"] == end, "step {step} at {after}: {page}");
                    out += &of(&page, "stdout");
                    err += &of(&page, "stderr");
                    (after, reads) = (next, reads + 1);
                }
                assert_eq!((out.as_str(), err.as_str()), (stdout, "warn h?_token=[redacted] ok\n"), "step {step}, {reads} reads");
            }
            for n in 1..=end {
                for args in [json!({ "after": n }), json!({ "from": "tail", "max_bytes": n }), json!({ "grep": "two", "after": n }), json!({ "grep": "TOKEN", "from": "tail", "max_bytes": n })] {
                    let said = ask(&chunks, end, args.clone()).to_string();
                    for part in ["0paque", "t0k", "en-0", "0123", "789", "k3y", "-0 ok"] {
                        assert!(!said.contains(part), "{args}: {part} in {said}");
                    }
                }
            }
        }
        // A `grep` finds what is said, never what a cut hides.
        assert_eq!(said(&read(&chunks, end, json!({ "grep": "\"[redacted]\"" }))).len(), 1);
        for hidden in [token, "0paque", "t0ken", "k3y"] {
            let read = read(&chunks, end, json!({ "grep": hidden }));
            assert_eq!((&read["chunks"], &read["next"], &read["truncated"]), (&json!([]), &json!(end), &json!(false)), "{hidden}");
        }
        // From disk alike, as it was kept there.
        let dir = Dir::new("kept-raw");
        let store = JobOutputStore::open(&dir.db()).unwrap();
        store.write(&ended_chunks("job_raw", 1, &chunks.iter().map(|(_, stream, text)| (*stream, *text)).collect::<Vec<_>>())).unwrap();
        assert!(store.load("job_raw").unwrap().unwrap().chunks.iter().any(|c| c.text.contains(token)), "kept as it was");
        assert_eq!(of(&store.read("job_raw", &OutputQuery::from_after(0)).unwrap().unwrap(), "stdout"), stdout);
    }

    /// Two keys far apart on one line are two cuts: a page gives what it
    /// was asked for, never the whole line, and one that starts between the
    /// two gives what stands there.
    #[test]
    fn keys_far_apart_on_one_line_are_cut_each_alone() {
        let middle = "0123456789abcde ".repeat(8 * 1024);
        let line = format!("{{\"u\":\"h?_token=k3y-one&\",\"m\":\"{middle}\",\"ASCII_TOKEN\":\"k3y-two\"}}\n");
        let want = line.replace("k3y-one", "[redacted]").replace("k3y-two", "[redacted]");
        // In one chunk, and in many.
        let parts: Vec<(JobStream, &str)> = (0..line.len()).step_by(1000).map(|at| (JobStream::Stdout, &line[at..(at + 1000).min(line.len())])).collect();
        for (chunks, end) in [laid(0, &[(JobStream::Stdout, line.as_str())]), laid(0, &parts)] {
            let texts = |read: &Value| -> String { read["chunks"].as_array().unwrap().iter().filter_map(|c| c["text"].as_str()).collect() };
            for ask in [read, read_thread] {
                let (mut after, mut all) = (0, String::new());
                while after < end {
                    let page = ask(&chunks, end, json!({ "after": after, "max_bytes": 1024 }));
                    let text = texts(&page);
                    assert!(text.len() <= 1024 + 2 * "[redacted]".len(), "{} bytes from {after}", text.len());
                    all += &text;
                    after = page["next"].as_u64().unwrap();
                }
                assert_eq!(all, want);
                // From between the two, by a byte or from the tail.
                let half = end - 60_000;
                let from_half = &want[want.len() - (60_000 + "[redacted]".len() - "k3y-two".len())..];
                assert_eq!(texts(&ask(&chunks, end, json!({ "after": half, "max_bytes": 60_000 }))), from_half);
                assert_eq!(texts(&ask(&chunks, end, json!({ "from": "tail", "max_bytes": 60_000 }))), from_half);
                let grep = texts(&ask(&chunks, end, json!({ "grep": "0123", "max_bytes": 1024, "after": 0 })));
                assert!(grep.len() <= 1024 + "[redacted]".len() && grep.starts_with("{\"u\":\"h?_token=[redacted]&"), "{} bytes", grep.len());
            }
        }
    }

    /// From the head, matching lines up to `max_bytes`: `truncated` says
    /// more were left, `next` where the first left out starts; a line
    /// alone over the cap gives its front, and reading on its rest.
    #[test]
    fn grep_from_the_head_pages_on_from_next() {
        let (chunks, end) = laid(0, &[(JobStream::Stdout, "m1\nx\nm2\nm3\n")]);
        assert_eq!(read(&chunks, end, json!({ "grep": "m", "max_bytes": 6 })), json!({ "chunks": [{ "stream": "stdout", "text": "m1\nm2\n" }], "next": 8, "end": 11, "dropped": false, "truncated": true }));
        assert_eq!(read(&chunks, end, json!({ "grep": "m", "max_bytes": 6, "after": 8 })), json!({ "chunks": [{ "stream": "stdout", "text": "m3\n" }], "next": 11, "end": 11, "dropped": false, "truncated": false }));
        assert_eq!(read(&chunks, end, json!({ "grep": "m", "after": 20 })), json!({ "chunks": [], "next": 20, "end": 11, "dropped": false, "truncated": false }));
        let (chunks, end) = laid(0, &[(JobStream::Stdout, "long-match-line\nm\n")]);
        assert_eq!(read(&chunks, end, json!({ "grep": "match", "max_bytes": 5 })), json!({ "chunks": [{ "stream": "stdout", "text": "long-" }], "next": 5, "end": 18, "dropped": false, "truncated": true }));
        assert_eq!(read(&chunks, end, json!({ "grep": "match", "max_bytes": 5, "after": 5 })), json!({ "chunks": [{ "stream": "stdout", "text": "match" }], "next": 10, "end": 18, "dropped": false, "truncated": true }));
        // The rest of a matching line is still that line's, the match left
        // behind on the page before.
        assert_eq!(read(&chunks, end, json!({ "grep": "match", "max_bytes": 5, "after": 10 })), json!({ "chunks": [{ "stream": "stdout", "text": "-line" }], "next": 15, "end": 18, "dropped": false, "truncated": true }));
        assert_eq!(read(&chunks, end, json!({ "grep": "match", "max_bytes": 5, "after": 15 })), json!({ "chunks": [{ "stream": "stdout", "text": "\n" }], "next": 18, "end": 18, "dropped": false, "truncated": false }));
        let mut after = 0u64;
        let mut whole = String::new();
        loop {
            let page = read(&chunks, end, json!({ "grep": "match", "max_bytes": 5, "after": after }));
            whole.extend(said(&page).into_iter().map(|(_, text)| text));
            after = page["next"].as_u64().unwrap();
            if page["truncated"] == false {
                break;
            }
        }
        assert_eq!(whole, "long-match-line\n", "paged, the line comes back whole");
        // From inside a line that does not match: none of it.
        assert!(said(&read(&chunks, end, json!({ "grep": "match", "after": 17 }))).is_empty());
        // Less than a character of room: that character all the same.
        let (chunks, end) = laid(0, &[(JobStream::Stdout, "ééé\n")]);
        assert_eq!(read(&chunks, end, json!({ "grep": "é", "max_bytes": 1 })), json!({ "chunks": [{ "stream": "stdout", "text": "é" }], "next": 2, "end": 7, "dropped": false, "truncated": true }));
        // That character the whole line: more only if a later line matches.
        let (chunks, end) = laid(0, &[(JobStream::Stdout, "é")]);
        assert_eq!(read(&chunks, end, json!({ "grep": "é", "max_bytes": 1 })), json!({ "chunks": [{ "stream": "stdout", "text": "é" }], "next": 2, "end": 2, "dropped": false, "truncated": false }));
        let (chunks, end) = laid(0, &[(JobStream::Stdout, "é\n"), (JobStream::Stdout, "é\n")]);
        assert_eq!(read(&chunks, end, json!({ "grep": "é", "max_bytes": 1 })), json!({ "chunks": [{ "stream": "stdout", "text": "é" }], "next": 2, "end": 6, "dropped": false, "truncated": true }));
        let (chunks, end) = laid(0, &[(JobStream::Stdout, "é"), (JobStream::Stderr, "x\n"), (JobStream::Stdout, "é")]);
        assert_eq!(read(&chunks, end, json!({ "grep": "é", "max_bytes": 1 })), json!({ "chunks": [{ "stream": "stdout", "text": "é" }], "next": 4, "end": 6, "dropped": false, "truncated": true }));
        assert_eq!(read(&chunks, end, json!({ "grep": "é", "max_bytes": 1, "after": 4 })), json!({ "chunks": [{ "stream": "stdout", "text": "é" }], "next": 6, "end": 6, "dropped": false, "truncated": false }));
        // Its front let go.
        let (chunks, end) = laid(5, &[(JobStream::Stdout, "m9\n")]);
        assert_eq!(read(&chunks, end, json!({ "grep": "m" }))["dropped"], true);
        assert_eq!(read(&chunks, end, json!({ "grep": "m", "after": 5 }))["dropped"], false);
    }

    /// From the tail, the newest matching lines that fit, oldest first;
    /// a newest line alone over the cap gives its end.
    #[test]
    fn grep_from_the_tail_takes_the_newest_lines() {
        let (chunks, end) = laid(0, &[(JobStream::Stdout, "m1\nx\n"), (JobStream::Stderr, "m2\n"), (JobStream::Stdout, "m3\n")]);
        assert_eq!(read(&chunks, end, json!({ "grep": "m", "from": "tail", "max_bytes": 6 })), json!({ "chunks": [{ "stream": "stderr", "text": "m2\n" }, { "stream": "stdout", "text": "m3\n" }], "next": 11, "end": 11, "dropped": false, "truncated": true }));
        assert_eq!(said(&read(&chunks, end, json!({ "grep": "m", "from": "tail" }))), [out("m1\n"), err("m2\n"), out("m3\n")]);
        assert_eq!(read(&chunks, end, json!({ "grep": "m", "from": "tail" }))["truncated"], false);
        let (chunks, end) = laid(0, &[(JobStream::Stdout, "aaaa-match\n")]);
        assert_eq!(read(&chunks, end, json!({ "grep": "match", "from": "tail", "max_bytes": 6 })), json!({ "chunks": [{ "stream": "stdout", "text": "match\n" }], "next": 11, "end": 11, "dropped": false, "truncated": true }));
        let (chunks, end) = laid(5, &[(JobStream::Stdout, "m9\n")]);
        assert_eq!(read(&chunks, end, json!({ "grep": "m", "from": "tail" })), json!({ "chunks": [{ "stream": "stdout", "text": "m9\n" }], "next": 8, "end": 8, "dropped": true, "truncated": false }));
        assert_eq!(read(&[], 0, json!({ "grep": "m", "from": "tail" })), json!({ "chunks": [], "next": 0, "end": 0, "dropped": false, "truncated": false }));
    }

    /// Arguments that cannot be read together are refused, saying why.
    #[test]
    fn a_query_asked_wrong_is_refused() {
        let refused = |args: Value| ask(args).unwrap_err();
        assert_eq!(refused(json!({ "max_bytes": 0 })), "`max_bytes` must be at least 1");
        assert_eq!(refused(json!({ "from": "tail", "after": 3 })), "`from: \"tail\"` cannot be combined with `after`");
        assert_eq!(refused(json!({ "grep": "" })), "`grep` must not be empty");
        assert_eq!(refused(json!({ "grep": "a".repeat(1_025) })), "`grep` is too long (at most 1024 characters)");
        assert!(ask(json!({ "grep": "é".repeat(1_024) })).is_ok(), "characters, not bytes");
        // The longest text, matched without case, still compiles.
        assert!(ask(json!({ "grep": "ſk".repeat(512) })).is_ok());
        assert!(ask(json!({ "grep": "[a-z]{0,4000}[^a-z]" })).is_ok(), "as text, nothing repeats");
        assert_eq!(refused(json!({ "regex": true })), "`regex` requires `grep`");
        assert_eq!(refused(json!({ "case_sensitive": false })), "`case_sensitive` requires `grep`");
        assert!(refused(json!({ "grep": "(unclosed", "regex": true })).starts_with("invalid `grep` regex: "));
        // A counted repetition too big to match in time: refused as it is
        // compiled, never run over a job's output.
        assert!(refused(json!({ "grep": "[a-z]{0,4000}[^a-z]", "regex": true })).starts_with("invalid `grep` regex: "));
        assert!(ask(json!({ "grep": "^test .* (ok|FAILED)$|error\\[E[0-9]{4}\\]", "regex": true })).is_ok(), "an everyday pattern compiles");
        assert!(ask(json!({ "grep": "(unclosed" })).is_ok(), "as text it is no regular expression");
        assert!(ask(json!({ "from": "head", "after": 3 })).is_ok());
    }

    /// The store reads a query as memory does.
    #[test]
    fn the_store_reads_a_query_as_memory_does() {
        let dir = Dir::new("query");
        let store = JobOutputStore::open(&dir.db()).unwrap();
        let parts = [(JobStream::Stdout, "compiling foo\nwarn"), (JobStream::Stdout, "ing: unused\nERROR one\n"), (JobStream::Stderr, "error: two\r\n"), (JobStream::Stdout, "done\n")];
        store.write(&ended_chunks("job_q", now_ms(), &parts)).unwrap();
        let (chunks, end) = laid(0, &parts);
        for args in [json!({ "max_bytes": 7, "after": 3 }), json!({ "from": "tail", "max_bytes": 9 }), json!({ "grep": "error" }), json!({ "grep": "one$|^done", "regex": true, "from": "tail", "max_bytes": 12 })] {
            let query = ask(args.clone()).unwrap();
            assert_eq!(store.read("job_q", &query).unwrap().unwrap(), read_chunks(chunks.iter().copied(), end, &query), "{args}");
        }
    }

    /// The query a thread's `args` ask for (a `job` added), or why it is refused.
    fn ask_thread(mut args: Value) -> Result<OutputQuery, String> {
        args["job"] = json!("job_01M9D1C1B0AAH8K71QE6PTNPP8");
        OutputQuery::from_args_for(&serde_json::from_value(args).expect("arguments"), true)
    }

    fn read_thread(chunks: &[(u64, JobStream, &str)], end: u64, args: Value) -> Value {
        read_chunks(chunks.iter().copied(), end, &ask_thread(args).expect("a query"))
    }

    /// A thread reads at most 6 KiB by default and 64 KiB however much it
    /// names (a small cap kept as named); its newest bytes when it names
    /// neither `after` nor `from`, else from the head; a cursor unless it
    /// greps. The member reads exactly as before.
    #[test]
    fn a_threads_query_is_its_newest_bytes_or_a_bounded_cursor_and_the_members_is_unchanged() {
        let q = ask_thread(json!({})).unwrap();
        assert_eq!((q.max_bytes, q.from, q.after, q.cursor), (AGENT_READ_DEFAULT, JobOutputFrom::Tail, 0, true));
        let q = ask_thread(json!({ "after": 0 })).unwrap();
        assert_eq!((q.max_bytes, q.from, q.after, q.cursor), (AGENT_READ_DEFAULT, JobOutputFrom::Head, 0, true), "an explicit 0 reads from the head");
        let q = ask_thread(json!({ "after": 5 })).unwrap();
        assert_eq!((q.from, q.after), (JobOutputFrom::Head, 5));
        let q = ask_thread(json!({ "from": "head" })).unwrap();
        assert_eq!((q.from, q.after), (JobOutputFrom::Head, 0));
        assert_eq!(ask_thread(json!({ "from": "tail", "after": 0 })).unwrap().from, JobOutputFrom::Tail);
        assert_eq!(ask_thread(json!({ "max_bytes": 1 })).unwrap().max_bytes, 1, "a small cap is kept");
        assert_eq!(ask_thread(json!({ "max_bytes": 300 })).unwrap().max_bytes, 300);
        assert_eq!(ask_thread(json!({ "max_bytes": 65_536 })).unwrap().max_bytes, AGENT_READ_MOST);
        assert_eq!(ask_thread(json!({ "max_bytes": u32::MAX })).unwrap().max_bytes, AGENT_READ_MOST);
        assert_eq!(ask_thread(json!({ "max_bytes": 0 })).unwrap_err(), "`max_bytes` must be at least 1");
        assert_eq!(ask_thread(json!({ "from": "tail", "after": 3 })).unwrap_err(), "`from: \"tail\"` cannot be combined with `after`");
        let q = ask_thread(json!({ "grep": "error" })).unwrap();
        assert_eq!((q.max_bytes, q.from, q.cursor), (AGENT_READ_DEFAULT, JobOutputFrom::Tail, false), "a grep keeps its own answer");
        let q = ask_thread(json!({ "grep": "error", "after": 0, "max_bytes": u32::MAX })).unwrap();
        assert_eq!((q.max_bytes, q.from, q.cursor), (AGENT_READ_MOST, JobOutputFrom::Head, false));

        // The member: as `from_args` always read.
        let q = ask(json!({})).unwrap();
        assert_eq!((q.max_bytes, q.from, q.after, q.cursor, q.bounded), (READ_MOST, JobOutputFrom::Head, 0, false, false));
        assert!(ask_thread(json!({ "after": 0 })).unwrap().bounded && !ask_thread(json!({ "max_bytes": 6_144 })).unwrap().bounded, "only where no `max_bytes` is named");
        let q = ask(json!({ "max_bytes": 300, "from": "tail" })).unwrap();
        assert_eq!((q.max_bytes, q.from, q.cursor), (300, JobOutputFrom::Tail, false));
        assert_eq!(ask(json!({ "max_bytes": u32::MAX })).unwrap().max_bytes, READ_MOST);
        let (chunks, end) = laid(0, &[(JobStream::Stdout, "aé"), (JobStream::Stderr, "z")]);
        for after in [0, 1, 3] {
            assert_eq!(read(&chunks, end, json!({ "after": after })), slice_chunks(chunks.iter().copied(), end, after));
        }
    }

    /// A thread's tail says where it starts, what is left out before it and
    /// how to read it; its head says what is left past `next`.
    #[test]
    fn a_threads_read_says_where_it_stands() {
        let (words, end) = laid(0, &[(JobStream::Stdout, "hello "), (JobStream::Stderr, "world")]);
        let tail = read_thread(&words, end, json!({ "max_bytes": 5 }));
        assert_eq!(said(&tail), [err("world")]);
        assert_eq!((tail["start"].as_u64(), tail["next"].as_u64(), tail["end"].as_u64()), (Some(6), Some(11), Some(11)));
        assert_eq!((tail["truncated"].as_bool(), tail["more_earlier"].as_bool(), tail["dropped"].as_bool()), (Some(true), Some(true), Some(false)));
        let note = tail["note"].as_str().unwrap();
        assert!(note.contains("after=1") && note.contains("from=\"head\""), "{note}");
        let whole = read_thread(&words, end, json!({}));
        assert_eq!(said(&whole), [out("hello "), err("world")]);
        assert_eq!((whole["start"].as_u64(), whole["truncated"].as_bool(), whole["more_earlier"].as_bool(), whole.get("note")), (Some(0), Some(false), Some(false), None));
        // On a character, never over the cap.
        let (chunks, end) = laid(0, &[(JobStream::Stdout, "aé"), (JobStream::Stderr, "z")]);
        let tail = read_thread(&chunks, end, json!({ "max_bytes": 2 }));
        assert_eq!(said(&tail), [err("z")]);
        assert_eq!((tail["start"].as_u64(), tail["more_earlier"].as_bool()), (Some(3), Some(true)));
        // Its front let go: truncated, nothing earlier kept to read.
        let (kept, end) = laid(4, &[(JobStream::Stdout, "three\n")]);
        let tail = read_thread(&kept, end, json!({}));
        assert_eq!((tail["start"].as_u64(), tail["truncated"].as_bool(), tail["more_earlier"].as_bool(), tail["dropped"].as_bool(), tail.get("note")), (Some(4), Some(true), Some(false), Some(true), None));
        assert_eq!(read_thread(&[], 0, json!({})), json!({ "chunks": [], "start": 0, "next": 0, "end": 0, "dropped": false, "truncated": false, "more_earlier": false }));

        // From the head: bounded, saying what is left.
        assert_eq!(read_thread(&words, 11, json!({ "after": 0, "max_bytes": 4 })), json!({ "chunks": [{ "stream": "stdout", "text": "hell" }], "next": 4, "end": 11, "dropped": false, "more": true, "remaining_bytes": 7, "truncated": true }));
        let last = read_thread(&words, 11, json!({ "after": 4 }));
        assert_eq!((last["next"].as_u64(), last["more"].as_bool(), last["remaining_bytes"].as_u64(), last["truncated"].as_bool()), (Some(11), Some(false), Some(0), Some(false)));
        // A grep keeps `grep_lines`'s answer, within the thread's cap.
        let (chunks, end) = log();
        let grep = read_thread(&chunks, end, json!({ "grep": "error" }));
        assert_eq!(said(&grep), [out("ERROR one\n"), err("error: two\r\n")]);
        let mut keys: Vec<String> = grep.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        assert_eq!(keys, ["chunks", "dropped", "end", "next", "truncated"], "no cursor on a grep");
        let big = "x".repeat(AGENT_READ_DEFAULT) + "\n";
        let (chunks, end) = laid(0, &[(JobStream::Stdout, "x first\n"), (JobStream::Stdout, &big)]);
        let grep = read_thread(&chunks, end, json!({ "grep": "x" }));
        assert_eq!((said(&grep), grep["truncated"].as_bool()), (vec![out(&big[1..])], Some(true)), "the newest that fit in 6 KiB");
    }

    /// What a read gave, its texts put together.
    fn text(read: &Value) -> String {
        said(read).into_iter().map(|(_, text)| text).collect()
    }

    /// What `text` takes inside a JSON string.
    fn escaped(text: &str) -> usize {
        serde_json::to_string(text).unwrap().len() - 2
    }

    /// `read` with its `note` left out, and the note.
    fn unnoted(mut read: Value) -> (Value, Option<String>) {
        let note = read.as_object_mut().unwrap().remove("note").map(|note| note.as_str().unwrap().to_owned());
        (read, note)
    }

    const HEAD_NOTE: &str = "thread default 6144 B: continue with `next`, narrow with `grep`, or pass `max_bytes` (up to 65536)";
    const TAIL_NOTE: &str = "thread default 6144 B: narrow with `grep`, or pass `max_bytes` (up to 65536)";

    /// The whole note of a default tail that gave the last `given` of `end`
    /// bytes, more than the default's worth kept before them.
    fn tail_note(end: u64, given: u64) -> String {
        format!("The newest {given} of {end} bytes. Earlier: after={} (then its next), or after=0 with from=\"head\" from the start. {TAIL_NOTE}", end - given - 6_144)
    }

    /// About `bytes` of numbered lines, some coloured and quoted, in pieces
    /// that end anywhere, on both streams.
    fn noisy(bytes: usize) -> Vec<(JobStream, String)> {
        let mut whole = String::new();
        let mut n = 0;
        while whole.len() < bytes {
            n += 1;
            whole.push_str(&match n % 4 {
                0 => format!("\u{1b}[31merror\u{1b}[0m: \"é{n}\"\t{}\n", "x".repeat(n % 97)),
                1 => format!("line {n} {}\r\n", "✓".repeat(n % 31)),
                _ => format!("line {n}\n"),
            });
        }
        let mut pieces = Vec::new();
        let mut rest = whole.as_str();
        while !rest.is_empty() {
            let (piece, left) = rest.split_at(ceil_char(rest, 700 + pieces.len() % 13 * 91));
            pieces.push((if pieces.len() % 5 == 4 { JobStream::Stderr } else { JobStream::Stdout }, piece.to_owned()));
            rest = left;
        }
        pieces
    }

    /// 100 KB read on the thread's default from `next` to `next` comes back
    /// byte for byte, each page within both caps, ending a line, and saying
    /// how to read on until the last.
    #[test]
    fn a_threads_default_pages_a_long_output_whole() {
        let pieces = noisy(100 * 1024);
        let pieces: Vec<(JobStream, &str)> = pieces.iter().map(|(stream, text)| (*stream, text.as_str())).collect();
        let (chunks, end) = laid(0, &pieces);
        let whole: String = pieces.iter().map(|(_, text)| *text).collect();
        let (mut after, mut read, mut pages) = (0u64, String::new(), 0);
        while after < end {
            let page = read_thread(&chunks, end, json!({ "after": after }));
            let given = text(&page);
            assert!(!given.is_empty() && given.len() <= AGENT_READ_DEFAULT && escaped(&given) <= AGENT_READ_ESCAPED, "{} B", given.len());
            assert_eq!(page["next"], after + given.len() as u64, "no gap");
            // The same read as asking for just that many bytes.
            let (plain, note) = unnoted(page.clone());
            assert_eq!(plain, read_thread(&chunks, end, json!({ "after": after, "max_bytes": given.len() })));
            after += given.len() as u64;
            assert_eq!(note.as_deref(), (after < end).then_some(HEAD_NOTE));
            assert!(given.ends_with('\n'), "a line's end");
            read.push_str(&given);
            pages += 1;
        }
        assert_eq!(read, whole);
        assert!((17..40).contains(&pages), "{pages} pages");
    }

    /// The default tail is the newest lines that fit both caps, its note
    /// saying how to read a whole default's worth before them and never
    /// `next`; asked for by `max_bytes` it is the same but for that note.
    #[test]
    fn a_threads_default_tail_starts_a_line_and_says_how_to_read_more() {
        let pieces = noisy(100 * 1024);
        let pieces: Vec<(JobStream, &str)> = pieces.iter().map(|(stream, text)| (*stream, text.as_str())).collect();
        let (chunks, end) = laid(0, &pieces);
        let whole: String = pieces.iter().map(|(_, text)| *text).collect();
        let tail = read_thread(&chunks, end, json!({}));
        let given = text(&tail);
        assert!(whole.ends_with(&given) && given.len() <= AGENT_READ_DEFAULT && escaped(&given) <= AGENT_READ_ESCAPED);
        assert!(whole[..whole.len() - given.len()].ends_with('\n'), "it starts a line");
        assert_eq!((tail["next"].as_u64(), tail["start"].as_u64()), (Some(end), Some(end - given.len() as u64)));
        let (plain, note) = unnoted(tail);
        let (asked, _) = unnoted(read_thread(&chunks, end, json!({ "max_bytes": given.len() })));
        assert_eq!(plain, asked);
        assert_eq!(note.unwrap(), tail_note(end, given.len() as u64));
        // One more line would have passed a cap.
        let before = whole[..whole.len() - given.len() - 1].rfind('\n').unwrap() + 1;
        let longer = &whole[before..];
        assert!(longer.len() > AGENT_READ_DEFAULT || escaped(longer) + plain["chunks"].as_array().unwrap().len() * PIECE_ESCAPED > AGENT_READ_ESCAPED);
    }

    /// A line past the cap before a short last one is given in part, never
    /// left out for starting a line; a line's start is taken only where it
    /// keeps at least half of what fits. Reading from where the note says
    /// gives the whole default's worth before the tail.
    #[test]
    fn a_threads_default_tail_never_shrinks_to_a_short_last_line() {
        for last in ["HTTP 200\n", "HTTP 200", "note: run with `RUST_BACKTRACE=1`\n\n\ntest result: FAILED\n"] {
            let whole = format!("{}\n{last}", "j".repeat(20_000));
            let (chunks, end) = laid(0, &[(JobStream::Stdout, &whole)]);
            let tail = read_thread(&chunks, end, json!({}));
            assert_eq!((text(&tail).as_str(), tail["start"].as_u64()), (&whole[whole.len() - 6_144..], Some(end - 6_144)), "{last:?}");
            assert_eq!(tail["note"].as_str(), Some(tail_note(end, 6_144).as_str()));
            let earlier = read_thread(&chunks, end, json!({ "after": end - 2 * 6_144 }));
            assert_eq!((text(&earlier).len(), earlier["next"].as_u64()), (6_144, Some(end - 6_144)));
        }
        // Lines of one length after the long one: half the window, then a
        // byte less than half.
        for (kept, given) in [(3_072, 3_072), (3_071, 6_144)] {
            let whole = format!("{}\n{}\n", "j".repeat(20_000), "s".repeat(kept - 1));
            let (chunks, end) = laid(0, &[(JobStream::Stdout, &whole)]);
            let tail = read_thread(&chunks, end, json!({}));
            assert_eq!(text(&tail).len(), given, "{kept}");
            assert_eq!(tail["note"].as_str(), Some(tail_note(end, given as u64).as_str()), "back by the default, not by what was given");
        }
        // Half of what fits, not of the byte cap: 1,365 control bytes do.
        let whole = format!("{}\n{}", "\u{1b}".repeat(5_000), "\u{1b}".repeat(700));
        let (chunks, end) = laid(0, &[(JobStream::Stdout, &whole)]);
        assert_eq!(text(&read_thread(&chunks, end, json!({}))), "\u{1b}".repeat(700));
        // From the head, a line's end wherever there is one.
        let whole = format!("short\n{}", "j".repeat(20_000));
        let (chunks, end) = laid(0, &[(JobStream::Stdout, &whole)]);
        assert_eq!(text(&read_thread(&chunks, end, json!({ "after": 0 }))), "short\n");
    }

    /// Output that came in many small pieces: one stream's in a row are one
    /// to a thread, and each that is left counts, so its default answer
    /// stays small whichever end it is read from; the member's is as kept.
    #[test]
    fn many_small_pieces_keep_a_threads_default_answer_small() {
        for stream in ["stdout", "stderr"] {
            assert_eq!(format!(",{}", json!({ "stream": stream, "text": "" })).len(), PIECE_ESCAPED);
        }
        let build: Vec<String> = (0..400).map(|n| format!("   Compiling some-crate-{n:03} v1.0.{n}\n")).collect();
        let poll: Vec<String> = (0..900).map(|n| format!("still waiting {n:02}\n")).collect();
        let dots = vec![".".to_owned(); 9_000];
        for (what, lines) in [("build", &build), ("poll", &poll), ("dots", &dots)] {
            for (every, by) in [("one stream", 0), ("by turns", 2), ("now and then", 7)] {
                let pieces: Vec<(JobStream, &str)> = lines.iter().enumerate().map(|(n, line)| (if by > 0 && n % by == 1 { JobStream::Stderr } else { JobStream::Stdout }, line.as_str())).collect();
                let (chunks, end) = laid(0, &pieces);
                let whole: String = lines.concat();
                for asked in [json!({}), json!({ "after": 0 }), json!({ "grep": "i|\\.", "regex": true }), json!({ "grep": "i|\\.", "regex": true, "after": 0 })] {
                    let answer = read_thread(&chunks, end, asked.clone());
                    let sent = answer.to_string();
                    eprintln!("WAVE20B {what}, {every}, {asked}: {} B in {} pieces, {} B, {} B as sent", text(&answer).len(), said(&answer).len(), sent.len(), json!(sent).to_string().len());
                    assert!(sent.len() < 10_000, "{what}, {every}, {asked}: {} B", sent.len());
                    assert!(answer["note"].is_string());
                    if every == "one stream" && asked.get("grep").is_none() {
                        assert_eq!(said(&answer).len(), 1, "{what}, {asked}");
                    }
                }
                // Paged, whole; no two pieces of one stream in a row.
                let (mut after, mut read_on) = (0u64, String::new());
                while after < end {
                    let page = read_thread(&chunks, end, json!({ "after": after }));
                    assert!(page.to_string().len() < 10_000);
                    assert!(said(&page).windows(2).all(|two| two[0].0 != two[1].0), "{what}, {every}");
                    assert!(page["next"].as_u64().unwrap() > after, "it gets somewhere");
                    after = page["next"].as_u64().unwrap();
                    read_on.push_str(&text(&page));
                }
                assert_eq!(read_on, whole);
                // The member's: each piece as it came.
                assert_eq!(said(&read(&chunks, end, json!({}))).len(), pieces.len());
                assert_eq!(said(&read(&chunks, end, json!({ "from": "tail" }))).len(), pieces.len());
            }
        }
    }

    /// An explicit `max_bytes` is neither guarded, cut to lines nor told of
    /// the default; asking for the default's own bytes gives the default
    /// but for its note; the member's read, and an output that fits, are as
    /// they were.
    #[test]
    fn an_explicit_cap_the_member_and_a_short_output_read_as_before() {
        let lines = "0123456789abcde\n".repeat(1024);
        let (chunks, end) = laid(0, &[(JobStream::Stdout, &lines)]);
        let whole = read_thread(&chunks, end, json!({ "from": "head", "max_bytes": 262_144 }));
        assert_eq!((text(&whole) == lines, whole.get("note")), (true, None));
        for asked in [json!({ "from": "head" }), json!({ "grep": "0", "from": "head" }), json!({ "grep": "0" })] {
            let mut explicit = asked.clone();
            explicit["max_bytes"] = json!(6_144);
            let (plain, note) = unnoted(read_thread(&chunks, end, asked.clone()));
            assert_eq!(plain, read_thread(&chunks, end, explicit), "{asked}");
            assert_eq!(note.as_deref(), Some(if asked.get("from").is_some() { HEAD_NOTE } else { TAIL_NOTE }), "{asked}");
        }
        // Control bytes, an unfinished line: an explicit cap gives them all.
        let esc = "\u{1b}".repeat(6_144) + "x";
        let (chunks, end) = laid(0, &[(JobStream::Stdout, &esc)]);
        let asked = read_thread(&chunks, end, json!({ "after": 0, "max_bytes": 6_144 }));
        assert_eq!((text(&asked).len(), asked.get("note")), (6_144, None));

        // The member: whole, to `READ_MOST`, no note, no guard.
        let big = "\u{1b}[0m x\n".repeat(40_000);
        let (chunks, end) = laid(0, &[(JobStream::Stdout, &big)]);
        let all = read(&chunks, end, json!({}));
        assert_eq!(all, json!({ "chunks": [{ "stream": "stdout", "text": &big[..READ_MOST] }], "next": READ_MOST, "end": end, "dropped": false }));

        // Fits both caps to the byte: whole, no note, whatever is asked.
        let fits = "a".repeat(6_143) + "\n";
        let quotes = "\"".repeat(4_096);
        for short in [fits.as_str(), quotes.as_str(), "", "no line end"] {
            let (chunks, end) = laid(0, &[(JobStream::Stdout, short)]);
            let head = read_thread(&chunks, end, json!({ "after": 0 }));
            assert_eq!(head, json!({ "chunks": if short.is_empty() { json!([]) } else { json!([{ "stream": "stdout", "text": short }]) }, "next": end, "end": end, "dropped": false, "more": false, "remaining_bytes": 0, "truncated": false }));
            for asked in [json!({}), json!({ "after": 0 }), json!({ "grep": "a" }), json!({ "grep": "a", "after": 0 })] {
                let mut explicit = asked.clone();
                explicit["max_bytes"] = json!(8_192);
                assert_eq!(read_thread(&chunks, end, asked), read_thread(&chunks, end, explicit));
            }
        }
        // One byte more escaped than fits is cut.
        let (chunks, end) = laid(0, &[(JobStream::Stdout, &quotes), (JobStream::Stdout, "a")]);
        let cut = read_thread(&chunks, end, json!({ "after": 0 }));
        assert_eq!((cut["next"].as_u64(), cut["note"].as_str()), (Some(4_096), Some(HEAD_NOTE)));
    }

    /// Bytes JSON writes in six each keep the whole answer small, whichever
    /// end it is read from and through a `grep`.
    #[test]
    fn control_bytes_keep_a_threads_default_answer_small() {
        let esc = "\u{1b}".repeat(6_144);
        let (chunks, end) = laid(0, &[(JobStream::Stdout, &esc)]);
        for asked in [json!({}), json!({ "after": 0 }), json!({ "grep": "\u{1b}" }), json!({ "grep": "\u{1b}", "after": 0 })] {
            let answer = read_thread(&chunks, end, asked.clone());
            assert_eq!(text(&answer).len(), AGENT_READ_ESCAPED / 6, "{asked}");
            assert!(answer.to_string().len() < 10_000, "{asked}: {} B", answer.to_string().len());
            assert!(answer["note"].as_str().is_some_and(|note| note.ends_with("(up to 65536)")), "{asked}");
        }
        for c in (0..=0x7f_u8).map(char::from).chain(['é', '✓', '\u{2028}', '🦀']) {
            assert!(escaped(&c.to_string()) <= escaped_len(c), "{c:?}");
        }
    }

    /// A line past the cap with no end in reach, and a character astride
    /// it, are cut between characters, and reading on gives the rest.
    #[test]
    fn a_threads_default_reads_on_through_a_line_with_no_end() {
        let one_line = "x".repeat(50 * 1024);
        let wide = format!("a{}", "é".repeat(20_000));
        let crab = format!("{}🦀{}", "a".repeat(AGENT_READ_DEFAULT - 1), "b".repeat(9_000));
        for whole in [&one_line, &wide, &crab] {
            let (chunks, end) = laid(0, &[(JobStream::Stdout, whole)]);
            for grep in [None, Some("a|x|é")] {
                let (mut after, mut read) = (0u64, String::new());
                while after < end {
                    let mut asked = json!({ "after": after });
                    if let Some(grep) = grep {
                        asked["grep"] = json!(grep);
                        asked["regex"] = json!(true);
                    }
                    let page = read_thread(&chunks, end, asked);
                    let given = text(&page);
                    assert!(!given.is_empty() && given.len() <= AGENT_READ_DEFAULT);
                    assert!(page["next"].as_u64().unwrap() > after, "it gets somewhere");
                    after = page["next"].as_u64().unwrap();
                    read.push_str(&given);
                }
                assert_eq!(&read, whole);
            }
            let tail = text(&read_thread(&chunks, end, json!({})));
            assert!(whole.ends_with(&tail) && (AGENT_READ_DEFAULT - 3..=AGENT_READ_DEFAULT).contains(&tail.len()), "{} B", tail.len());
        }
        // Its only line's end the last byte: the newest of it all the same.
        let ended = one_line.clone() + "\n";
        let (chunks, end) = laid(0, &[(JobStream::Stdout, &ended)]);
        assert_eq!(text(&read_thread(&chunks, end, json!({}))).len(), AGENT_READ_DEFAULT);
    }

    /// A `grep` past the default gives whole lines, from either end, with
    /// that end's note; one that finds nothing says none.
    #[test]
    fn a_threads_default_grep_gives_whole_lines_and_a_note_only_when_cut() {
        let log: String = (0..2_000).map(|n| format!("{} {n} \u{1b}[31m\"{}\"\n", if n % 2 == 0 { "error" } else { "fine" }, "é".repeat(n % 23))).collect();
        let (chunks, end) = laid(0, &[(JobStream::Stdout, &log)]);
        let matching: String = log.split_inclusive('\n').filter(|line| line.contains("error")).collect();
        let (mut after, mut read) = (0u64, String::new());
        loop {
            let page = read_thread(&chunks, end, json!({ "grep": "error", "after": after }));
            let given = text(&page);
            assert!(given.ends_with('\n') && given.len() <= AGENT_READ_DEFAULT && escaped(&given) <= AGENT_READ_ESCAPED);
            read.push_str(&given);
            after = page["next"].as_u64().unwrap();
            assert_eq!(page["note"].as_str(), page["truncated"].as_bool().unwrap().then_some(HEAD_NOTE));
            if page["truncated"] == false {
                break;
            }
        }
        assert_eq!(read, matching);
        let tail = read_thread(&chunks, end, json!({ "grep": "error" }));
        let given = text(&tail);
        assert!(matching.ends_with(&given) && given.starts_with("error") && escaped(&given) <= AGENT_READ_ESCAPED, "whole lines");
        assert_eq!((tail["truncated"].as_bool(), tail["note"].as_str()), (Some(true), Some(TAIL_NOTE)));
        for asked in [json!({ "grep": "nowhere" }), json!({ "grep": "nowhere", "after": 0 })] {
            let none = read_thread(&chunks, end, asked);
            assert_eq!((none["chunks"].as_array().unwrap().len(), none["truncated"].as_bool(), none.get("note")), (0, Some(false), None));
        }
    }

    /// The store reads a thread's query as memory does.
    #[test]
    fn the_store_reads_a_threads_query_as_memory_does() {
        let dir = Dir::new("thread-query");
        let store = JobOutputStore::open(&dir.db()).unwrap();
        let parts = [(JobStream::Stdout, "compiling foo\nwarn"), (JobStream::Stdout, "ing: unused\nERROR one\n"), (JobStream::Stderr, "error: two\r\n"), (JobStream::Stdout, "done\n")];
        store.write(&ended_chunks("job_t", now_ms(), &parts)).unwrap();
        let (chunks, end) = laid(0, &parts);
        for args in [json!({}), json!({ "max_bytes": 9 }), json!({ "after": 3, "max_bytes": 7 }), json!({ "from": "head" }), json!({ "grep": "error", "max_bytes": 12 })] {
            let query = ask_thread(args.clone()).unwrap();
            assert_eq!(store.read("job_t", &query).unwrap().unwrap(), read_chunks(chunks.iter().copied(), end, &query), "{args}");
        }
    }
}
