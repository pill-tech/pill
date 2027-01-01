//! Verification receipts: a sandbox job that ran a command on a tree, and
//! how it ended, kept so the same command on the same tree is not run
//! again (P0-B, Token Efficiency).
//!
//! A receipt is keyed by `(scope, tree, command, env)`:
//!
//! - `scope`: the project of the job's thread when it ran, or the thread
//!   itself for one outside every project. A receipt is only ever found
//!   inside its scope (fail-closed: never across projects, so never across
//!   a sealed compartment either).
//! - `tree`: [`tree_fingerprint`] of the exact archive the hub sent the
//!   sandbox (`jobs::fetch_folder`, its SHA-256 already checked): every
//!   path, its kind, a link's target and each file's permission bits and
//!   own SHA-256, and nothing else. An archive that not every `tar` unpacks
//!   into that one tree has no fingerprint, so its job runs and keeps none. Any change to what the sandbox gets
//!   (a file edited, added, removed, made executable, a commit moved) is
//!   another tree, so a receipt never stands for code it did not run.
//!   Modification times and owners are left out on purpose: two checkouts
//!   of one commit (two worktrees, a reviewer's and a workhorse's) are
//!   the same tree.
//! - `command`: [`pill_proto::sandbox_jobs::normalized_command`], kept as
//!   [`DigestKey::kept_command`]: one holding a token
//!   ([`pill_proto::link_tokens`]) or an address's user part is kept with it
//!   cut and told apart by a digest of the whole, so no token is written here
//!   and two commands that differ only in one never share a receipt. The
//!   digest is made with a key of the hub's own, kept sealed in `keys.db`:
//!   whoever reads this file alone cannot try tokens against it.
//! - `env`: [`pill_proto::JobSandbox::receipt_env_on`]: the provider a job
//!   was pinned to (`auto` otherwise), its base image (or the default
//!   template of each provider it may run on, where it names none), the warm base it
//!   boots from (`from`), and any `size`, `vcpu`, `ram_gb` or `gpu` it
//!   asked for, so a sized or GPU run never stands in for another. A job
//!   given secrets, one that sends no folder, and one run in a sandbox
//!   already running are never kept ([`pill_proto::JobSandbox::receipts`]).
//!
//! Each ended run whose command exited leaves one: `done` with 0, `failed`
//! with its own non-zero code, or `failed` after its command exited 0 when
//! its files could not be brought back (kept green: the command passed). So
//! does a run past its timeout: kept red, with [`TIMED_OUT_CODE`] (`-1`),
//! whatever it exited. A sandbox failing or a stop leaves none. A run that
//! brings files back keeps its green receipt as soon as its command exits 0,
//! before they are handed to its machine: a hub restarting during that
//! hand-over keeps it, a stop during it lets it go. The newest run of a key
//! decides ([`JobOutputStore::green_receipt`]): it is reused only when it
//! passed (exit 0, not itself a reuse) under
//! [`pill_proto::sandbox_jobs::RECEIPT_FRESH_MS`] ago, so a newer red run (a
//! forced rerun gone red, a timeout) keeps every older green one from being
//! reused until a run passes again. They live beside jobs' output in the
//! hub's `job-output.db`, a week at most.
//!
//! Each receipt also keeps where in Git the job's folder was packed from
//! (P0-B.1, [`pill_proto::sandbox_jobs::PackGit`]): the run's own, a reuse
//! its own as well (never its source's). Provenance alone: never part of
//! the key, so two commits of one tree share their receipts.

use std::collections::btree_map::{BTreeMap, Entry};
use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use pill_proto::sandbox_jobs::PackGit;
use rusqlite::{params, Connection, InterruptHandle, OptionalExtension, Row, Transaction, TransactionBehavior};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::job_folder_cache::{each_told, unzstd, Packing, Told, NOT_PLAIN};
use crate::job_output::JobOutputStore;

/// The receipts' table, made with the job output store's own.
pub const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS job_receipts (
    job_id TEXT PRIMARY KEY,
    scope TEXT NOT NULL,
    tree TEXT NOT NULL,
    command TEXT NOT NULL,
    env TEXT NOT NULL,
    exit_code INTEGER NOT NULL,
    finished_at_ms INTEGER NOT NULL,
    output_bytes INTEGER NOT NULL,
    summary_tail TEXT NOT NULL,
    reused_of TEXT
);
CREATE INDEX IF NOT EXISTS job_receipts_key ON job_receipts(scope, tree, command, env, finished_at_ms);
CREATE INDEX IF NOT EXISTS job_receipts_finished ON job_receipts(finished_at_ms);
";

/// How long a receipt is kept at all: a week. Only those under
/// [`pill_proto::sandbox_jobs::RECEIPT_FRESH_MS`] are reused.
pub const RECEIPT_KEEP_MS: i64 = 7 * 24 * 60 * 60 * 1000;
/// The most receipts kept, the oldest let go first.
pub const RECEIPTS_MOST: i64 = 8_192;
/// The most bytes of a run's last output a receipt keeps.
pub const SUMMARY_TAIL_BYTES: usize = 2 * 1024;
/// The exit code a receipt keeps for a run stopped past its timeout with
/// none of its own: a failure, so it is never reused and an older green run
/// of its key is not either.
pub const TIMED_OUT_CODE: i32 = -1;
/// The most receipts one `job.find_verified` gives.
pub const FOUND_MOST: usize = 10;

/// What parts a cut command from the digest of the whole in
/// [`DigestKey::kept_command`]: a character no job's command may hold
/// (`job.start` refuses it), so no command anyone runs, the cut one copied
/// from an answer included, is ever kept as another's. A hub from before
/// digests had a key parts them at it too.
const DIGEST_MARK: &str = "\0sha256:";

/// What a digest made with the hub's key starts with. One without it is the
/// command's plain SHA-256, as a hub from before kept it.
const KEYED: &str = "hmac:";

/// The hub's own key the digests of receipts' commands are made with
/// (`Keys::receipt_digest_key`), so that one cannot be told from a guess at
/// the token it stands for.
pub(crate) struct DigestKey(ring::hmac::Key);

impl DigestKey {
    pub(crate) fn new(key: &[u8; 32]) -> DigestKey {
        DigestKey(ring::hmac::Key::new(ring::hmac::HMAC_SHA256, key))
    }

    /// One nobody keeps, for a store opened without the hub's own: what is
    /// kept under it is found until the store closes, and by no later run.
    pub(crate) fn passing() -> Result<DigestKey, String> {
        let mut key = zeroize::Zeroizing::new([0u8; 32]);
        getrandom::fill(key.as_mut()).map_err(|err| format!("no randomness for the receipts' key: {err}"))?;
        Ok(DigestKey::new(&key))
    }

    /// The digest of a command, from its plain SHA-256 in hex: of that, so
    /// one an earlier hub kept plain is made this without the command.
    fn of(&self, sha256: &str) -> String {
        format!("{KEYED}{}", crate::keys::hex(ring::hmac::sign(&self.0, sha256.as_bytes()).as_ref()))
    }

    /// `command` as a receipt keeps and finds it: as it is, unless it holds
    /// a token or an address's user part
    /// ([`pill_proto::link_tokens::redact`]), then with those cut and the
    /// whole command's keyed digest after [`DIGEST_MARK`]. One already kept
    /// so stays so, but for a plain digest, which is given the key, and what
    /// is cut only since it was kept.
    pub(crate) fn kept_command(&self, command: &str) -> String {
        if let Some((said, digest)) = command.split_once(DIGEST_MARK) {
            let said = pill_proto::link_tokens::redact(said);
            return match digest.starts_with(KEYED) {
                true => format!("{said}{DIGEST_MARK}{digest}"),
                false => format!("{said}{DIGEST_MARK}{}", self.of(digest)),
            };
        }
        let said = pill_proto::link_tokens::redact(command);
        if said == command {
            return said;
        }
        format!("{said}{DIGEST_MARK}{}", self.of(&crate::keys::hex(&Sha256::digest(command.as_bytes()))))
    }
}

/// A run's last output as a receipt keeps it: every token and address's user
/// part cut ([`pill_proto::link_tokens::redact`]), then at most
/// [`SUMMARY_TAIL_BYTES`].
fn kept_summary(tail: &str) -> String {
    pill_proto::tail_on_char(&pill_proto::link_tokens::redact(tail), SUMMARY_TAIL_BYTES).to_owned()
}

/// What notes in the store's file that nothing an earlier hub kept there
/// whole, or with a plain digest, is left in it: neither in its rows nor in
/// what they were written over ([`rewrite`]).
const CLEANED: &str = "receipts_cleaned";
const NOTES: &str = "CREATE TABLE IF NOT EXISTS job_store_notes (name TEXT PRIMARY KEY, value TEXT NOT NULL);";

/// Notes that a store made just now holds nothing to clean.
pub(crate) fn note_clean(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(NOTES)?;
    conn.execute("INSERT OR REPLACE INTO job_store_notes (name, value) VALUES (?1, '1')", [CLEANED]).map(drop)
}

/// Writes again under `key` every receipt an earlier hub kept with a token in
/// it, or with a digest anyone can try tokens against ([`cut_kept_keys`]): at
/// each open, and quick, as it reads the receipts alone. What it writes over
/// may still be in the file and its write-ahead log: [`rewrite`] rids them of
/// it, beside the start. How many receipts were written again.
///
/// Only ever with the hub's own key: under a passing one no receipt would be
/// found again.
pub(crate) fn clean(conn: &Connection, key: &DigestKey) -> Result<usize, String> {
    let fail = |err: rusqlite::Error| err.to_string();
    // What is written over is zeroed meanwhile.
    let was: i64 = conn.pragma_query_value(None, "secure_delete", |row| row.get(0)).map_err(fail)?;
    conn.pragma_update(None, "secure_delete", "ON").map_err(fail)?;
    let cleaned = conn.execute_batch(NOTES).and_then(|()| cut_kept_keys(conn, key)).map_err(fail);
    let back = match was {
        0 => "OFF",
        1 => "ON",
        _ => "FAST",
    };
    conn.pragma_update(None, "secure_delete", back).map_err(fail)?;
    cleaned
}

/// Whether the store's file is noted to hold nothing to rid it of.
pub(crate) fn noted_clean(conn: &Connection) -> rusqlite::Result<bool> {
    conn.query_row("SELECT EXISTS (SELECT 1 FROM job_store_notes WHERE name = ?1)", [CLEANED], |row| row.get(0))
}

/// What must be free beside what a rewrite itself writes, for everything
/// else the hub keeps on that disk meanwhile.
const REWRITE_SPARE_BYTES: u64 = 64 * 1024 * 1024;

/// What ends a [`rewrite`] before it is done, from another thread.
#[derive(Default)]
pub(crate) struct RewriteStop {
    stopped: AtomicBool,
    running: Mutex<Option<InterruptHandle>>,
}

impl RewriteStop {
    /// No step of a rewrite is begun from now on, and SQLite is told to give
    /// up the one under way. Once it copies the new file over the old one it
    /// hears nothing until that is done.
    pub(crate) fn stop(&self) {
        self.stopped.store(true, Ordering::SeqCst);
        if let Some(running) = self.running().as_ref() {
            running.interrupt();
        }
    }

    fn running(&self) -> std::sync::MutexGuard<'_, Option<InterruptHandle>> {
        self.running.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn check(&self) -> Result<(), String> {
        if self.stopped.load(Ordering::SeqCst) {
            return Err("the hub is stopping".to_owned());
        }
        Ok(())
    }
}

/// Rids the store's file at `path` of every token, and every plain digest, an
/// earlier hub kept in its receipts and [`clean`] or a prune wrote over or let
/// go of: the file is rewritten whole and its write-ahead log emptied, since
/// both still hold them. Whether it was rewritten: one that holds none
/// ([`holds_none`]) is not.
///
/// It is noted clean once that is done, never before: cut short (`stop`),
/// refused, kept waiting by a reader, or not begun for want of room (`free`:
/// what the disk of a folder has free, where that can be told), it is done at
/// the next start.
///
/// On a connection of its own, so the store is read throughout. SQLite lets
/// nothing else write meanwhile, minutes for a large file on a slow disk: the
/// caller has the store's writer wait for it
/// ([`JobOutputStore::rewrite`]), and begins it beside the hub's start, never
/// in it.
pub(crate) fn rewrite(path: &Path, stop: &RewriteStop, free: impl Fn(&Path) -> Option<u64>) -> Result<bool, String> {
    let fail = |err: rusqlite::Error| err.to_string();
    let conn = Connection::open(path).map_err(fail)?;
    conn.execute_batch("PRAGMA busy_timeout = 5000; PRAGMA synchronous = NORMAL; PRAGMA journal_size_limit = 67108864; PRAGMA secure_delete = ON;").map_err(fail)?;
    *stop.running() = Some(conn.get_interrupt_handle());
    // One that could not be looked at is taken for one that holds some.
    let none = holds_none(&conn, path, stop).unwrap_or(false);
    stop.check()?;
    if none {
        note_clean(&conn).map_err(fail)?;
        return Ok(false);
    }
    has_room(&conn, path, free)?;
    stop.check()?;
    if let Err(err) = conn.execute_batch("VACUUM") {
        // What it wrote to the log before it failed (the disk full, above
        // all) is given back now: left there, it would keep the disk the
        // record is on full until the next start.
        return Err(match emptied(&conn) {
            Ok(()) => err.to_string(),
            Err(why) => format!("{err}; nor was its write-ahead log emptied: {why}"),
        });
    }
    emptied(&conn)?;
    note_clean(&conn).map_err(fail)?;
    Ok(true)
}

/// Empties the write-ahead log into the file. An error unless all of it went.
fn emptied(conn: &Connection) -> Result<(), String> {
    let (busy, log, moved): (i64, i64, i64) = conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?))).map_err(|err| err.to_string())?;
    if busy != 0 || log != moved {
        return Err("its write-ahead log is still being read".to_owned());
    }
    Ok(())
}

/// An error where the disk has too little free for a rewrite: what the file
/// holds twice over (a copy SQLite makes, which may be on the same disk, and
/// the write-ahead log it is copied back through), and some to spare. Where
/// that cannot be told it is tried.
fn has_room(conn: &Connection, path: &Path, free: impl Fn(&Path) -> Option<u64>) -> Result<(), String> {
    let asked = |name: &str| conn.pragma_query_value(None, name, |row| row.get::<_, i64>(0)).map(|n| n.max(0) as u64).map_err(|err| err.to_string());
    let held = asked("page_count")?.saturating_sub(asked("freelist_count")?).saturating_mul(asked("page_size")?);
    let needed = held.saturating_mul(2).saturating_add(REWRITE_SPARE_BYTES);
    let folder = path.parent().filter(|folder| !folder.as_os_str().is_empty()).unwrap_or(Path::new("."));
    match free(folder) {
        Some(free) if free < needed => Err(format!("its disk has {} free, and rewriting it may take {}", crate::places::megabytes(free), crate::places::megabytes(needed))),
        _ => Ok(()),
    }
}

/// Whether nothing an earlier hub kept whole or with a plain digest can be
/// told to be in the store's file and its write-ahead log, what was let go of
/// and not yet written over included. Told from their bytes, page by page
/// ([`may_hold_one`]), so what anything else left there that reads as a token
/// counts too. A file with free pages is never said to hold none: SQLite
/// writes over the start of some of them, and a token whose name is gone is
/// not known for one.
fn holds_none(conn: &Connection, path: &Path, stop: &RewriteStop) -> Result<bool, String> {
    let asked = |name: &str| conn.pragma_query_value(None, name, |row| row.get::<_, i64>(0)).map_err(|err| err.to_string());
    if asked("freelist_count")? != 0 {
        return Ok(false);
    }
    let page = asked("page_size")?.max(512) as usize;
    let mut log = path.as_os_str().to_owned();
    log.push("-wal");
    // The log first: what is moved from it to the file meanwhile is read
    // there.
    match std::fs::File::open(Path::new(&log)) {
        Ok(log) => {
            if !pages_hold_none(&log, 32, 24, page, stop)? {
                return Ok(false);
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(format!("its write-ahead log could not be read: {err}")),
    }
    // Never closed again: on Unix, closing any handle a process has on a file
    // lets go of every lock it holds there, SQLite's on this one too. One
    // handle, at most once in each run of the hub.
    let file = std::mem::ManuallyDrop::new(std::fs::File::open(path).map_err(|err| format!("it could not be read: {err}"))?);
    pages_hold_none(&file, 0, 0, page, stop)
}

/// Whether none of the pages of `page` bytes in `file` may hold a token or a
/// plain digest: `skip` bytes before the first, `head` before each.
fn pages_hold_none(file: &std::fs::File, skip: usize, head: usize, page: usize, stop: &RewriteStop) -> Result<bool, String> {
    let fail = |err: std::io::Error| format!("it could not be read: {err}");
    let mut file = BufReader::with_capacity(1024 * 1024, file);
    std::io::copy(&mut (&mut file).take(skip as u64), &mut std::io::sink()).map_err(fail)?;
    let mut bytes = Vec::with_capacity(head + page);
    loop {
        stop.check()?;
        bytes.clear();
        if (&mut file).take((head + page) as u64).read_to_end(&mut bytes).map_err(fail)? == 0 {
            return Ok(true);
        }
        if bytes.get(head..).is_some_and(may_hold_one) {
            return Ok(false);
        }
    }
}

/// Whether a page of the store's file may hold a token, or a digest made
/// without the hub's key: whole, or as far as the page has it where it goes
/// on in another.
fn may_hold_one(page: &[u8]) -> bool {
    let mark = DIGEST_MARK.as_bytes();
    // A page that carries on a longer value has four bytes before it.
    let goes_on = page.get(4..).is_some_and(|rest| rest.starts_with(&mark[1..]));
    // A mark's first byte alone is how most pages end.
    let begins = (2..mark.len()).any(|most| page.ends_with(&mark[..most]));
    let plain = page.windows(mark.len()).enumerate().any(|(at, found)| found == mark && !page[at + mark.len()..].starts_with(KEYED.as_bytes()));
    if goes_on || begins || plain {
        return true;
    }
    let text = String::from_utf8_lossy(page);
    pill_proto::link_tokens::redact_unfinished::<&str>("", &text, &[]) != text
}

/// Keeps again, as [`DigestKey::kept_command`] and [`kept_summary`] have
/// them, every command and last output an earlier hub kept whole with a
/// token in it, or with a plain digest: all of them or none, and with any
/// the note that the file is clean ([`rewrite`]) is taken back. How many
/// receipts; none once done.
fn cut_kept_keys(conn: &Connection, key: &DigestKey) -> rusqlite::Result<usize> {
    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
    let whole: Vec<(String, String, String)> = tx
        .prepare("SELECT job_id, command, summary_tail FROM job_receipts")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut cut = 0;
    for (job, command, summary) in whole {
        let (kept, said) = (key.kept_command(&command), kept_summary(&summary));
        if kept != command || said != summary {
            cut += tx.execute("UPDATE job_receipts SET command = ?2, summary_tail = ?3 WHERE job_id = ?1", params![job, kept, said])?;
        }
    }
    if cut > 0 {
        tx.execute("DELETE FROM job_store_notes WHERE name = ?1", [CLEANED])?;
    }
    tx.commit()?;
    Ok(cut)
}

/// What a receipt is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReceiptKey {
    pub scope: String,
    pub tree: String,
    pub command: String,
    pub env: String,
}

/// One run's receipt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Receipt {
    pub job: String,
    pub key: ReceiptKey,
    pub exit_code: i32,
    pub finished_at_ms: i64,
    pub output_bytes: u64,
    /// The last of what it printed (redacted, as all it printed is), at
    /// most [`SUMMARY_TAIL_BYTES`]. A reuse keeps its source's.
    pub summary_tail: String,
    /// The job whose receipt this one reused: nothing of it ran.
    pub reused_of: Option<String>,
    /// Where in Git this job's own folder was packed from, where known.
    pub git: Option<PackGit>,
}

impl Receipt {
    /// Whether it may stand in for a run: its command exited 0, and it ran.
    pub fn green(&self) -> bool {
        self.exit_code == 0 && self.reused_of.is_none()
    }

    /// Whether it is young enough to be reused at `now`.
    pub fn fresh(&self, now: i64) -> bool {
        now.saturating_sub(self.finished_at_ms) <= pill_proto::sandbox_jobs::RECEIPT_FRESH_MS
    }

    /// As `job.find_verified` gives it; `reusable`: whether a run of its key
    /// would reuse it now ([`JobOutputStore::reusable`]), said as `fresh`.
    pub fn said(&self, reusable: bool) -> Value {
        let status = match (&self.reused_of, self.exit_code) {
            (Some(_), _) => "reused_verified",
            (None, 0) => "verified",
            (None, _) => "failed",
        };
        let mut out = json!({
            "job": self.job,
            "status": status,
            "exit_code": self.exit_code,
            "finished_at": self.finished_at_ms,
            "output_bytes": self.output_bytes,
            "tree": self.key.tree,
            "command": pill_proto::link_tokens::redact(self.key.command.split(DIGEST_MARK).next().unwrap_or_default()),
            "env": self.key.env,
            "fresh": reusable,
            "summary_tail": pill_proto::link_tokens::redact(&self.summary_tail),
        });
        if let Some(of) = &self.reused_of {
            out["reused_job_id"] = json!(of);
        }
        crate::job_output::attach_git(&mut out, self.git.as_ref());
        out
    }

    fn from_row(row: &Row<'_>) -> rusqlite::Result<Receipt> {
        Ok(Receipt {
            job: row.get(0)?,
            key: ReceiptKey { scope: row.get(1)?, tree: row.get(2)?, command: row.get(3)?, env: row.get(4)? },
            exit_code: row.get(5)?,
            finished_at_ms: row.get(6)?,
            output_bytes: row.get::<_, i64>(7)?.max(0) as u64,
            summary_tail: row.get(8)?,
            reused_of: row.get(9)?,
            git: crate::job_output::git_from_cols(row.get(10)?, row.get(11)?, row.get(12)?, row.get(13)?),
        })
    }
}

const COLUMNS: &str = "job_id, scope, tree, command, env, exit_code, finished_at_ms, output_bytes, summary_tail, reused_of, git_head, git_tree, git_dirty, git_dirty_paths";

/// How long ago `then` was at `now`, as a person says it.
pub fn ago(now: i64, then: i64) -> String {
    let secs = (now.saturating_sub(then).max(0) / 1000) as u64;
    match secs {
        0..=59 => format!("{secs}s"),
        60..=3_599 => format!("{}m", secs / 60),
        _ => format!("{}h{:02}m", secs / 3_600, (secs % 3_600) / 60),
    }
}

/// The content fingerprint of the compressed tar at `archive`: see
/// [`tree_fingerprint_of`]. It is one gzip member or one zstd frame, which
/// of them being no part of it, and nothing after it: what follows is there
/// for some readers alone.
pub fn tree_fingerprint(archive: &Path) -> Result<String, String> {
    let named = |e: std::io::Error| format!("{}: {e}", archive.display());
    let file = BufReader::new(std::fs::File::open(archive).map_err(named)?);
    let (tree, mut rest) = match Packing::of(archive).map_err(named)? {
        Packing::Gzip => fingerprinted(flate2::bufread::GzDecoder::new(file)).map(|(tree, unzipped)| (tree, unzipped.into_inner()))?,
        Packing::Zstd => fingerprinted(unzstd(file).map_err(named)?.single_frame()).map(|(tree, unzipped)| (tree, unzipped.finish()))?,
    };
    match rest.fill_buf() {
        Ok([]) => Ok(tree),
        Ok(_) => Err("the folder's archive goes on past its end".into()),
        Err(e) => Err(format!("the folder's archive could not be read: {e}")),
    }
}

/// The fingerprint of the tree a tar (already unzipped) unpacks into:
/// each file's and link's path (its leading `./` gone), its kind, a file's
/// permission bits and SHA-256 and a link's target, sorted by path, hashed
/// with each part's length before it. A file the tar holds twice is the
/// last one, as unpacking leaves it. Modification times and owners are left
/// out. `t1-` and 64 hex digits.
///
/// A receipt is shared by all of a project's threads, and an archive is as
/// its machine wrote it: one that another `tar` might unpack into any other
/// tree has none ([`each_told`]). Nor has one whose tree hangs on the order it
/// is unpacked in: a file below another file or a link, or a link in a path
/// held twice (GNU `tar` makes some links last).
pub fn tree_fingerprint_of(reader: impl Read) -> Result<String, String> {
    fingerprinted(reader).map(|(tree, _)| tree)
}

/// [`tree_fingerprint_of`], and `reader` read to its end.
fn fingerprinted<R: Read>(reader: R) -> Result<(String, R), String> {
    let mut entries: BTreeMap<Vec<u8>, Vec<u8>> = BTreeMap::new();
    let mut buf = vec![0u8; 64 * 1024];
    let reader = each_told(reader, |Told { name, mode, target }, bytes| {
        let mut record: Vec<u8> = Vec::new();
        if let Some(target) = target {
            record.push(b'l');
            record.extend_from_slice(&(target.len() as u64).to_le_bytes());
            record.extend_from_slice(&target);
        } else {
            record.push(b'f');
            record.extend_from_slice(&(mode & 0o7777).to_le_bytes());
            let mut hash = Sha256::new();
            loop {
                match bytes.read(&mut buf).map_err(|e| format!("the folder's archive could not be read: {e}"))? {
                    0 => break,
                    n => hash.update(&buf[..n]),
                }
            }
            record.extend_from_slice(&hash.finalize());
        }
        match entries.entry(name) {
            Entry::Vacant(at) => drop(at.insert(record)),
            Entry::Occupied(mut at) if *at.get() == record || (at.get()[0], record[0]) == (b'f', b'f') => drop(at.insert(record)),
            Entry::Occupied(_) => return Err(NOT_PLAIN.into()),
        }
        Ok(())
    })?;
    if any_below_another(entries.keys().map(Vec::as_slice)) {
        return Err(NOT_PLAIN.into());
    }
    let mut hash = Sha256::new();
    hash.update(b"pill-tree-v1\0");
    for (path, record) in &entries {
        hash.update((path.len() as u64).to_le_bytes());
        hash.update(path);
        hash.update((record.len() as u64).to_le_bytes());
        hash.update(record);
    }
    Ok((format!("t1-{}", crate::keys::hex(&hash.finalize())), reader))
}

/// Whether one of `paths`, sorted, is of a file below another of them. Each is
/// looked at once beside those it starts with, so it takes as long as they
/// are, however many folders deep: a machine names them.
fn any_below_another<'a>(paths: impl Iterator<Item = &'a [u8]>) -> bool {
    // Those the last one starts with, each the start of the next. One stays
    // until a path does not start with it, and no later one does: between `d`
    // and `d/x` there may be `d-`, but nothing that does not start with `d`.
    let mut starts: Vec<&[u8]> = Vec::new();
    for path in paths {
        while starts.last().is_some_and(|start| !path.starts_with(start)) {
            starts.pop();
        }
        // Were it below one further up, so would the last be, found before it.
        if starts.last().is_some_and(|start| path.get(start.len()) == Some(&b'/')) {
            return true;
        }
        starts.push(path);
    }
    false
}

impl JobOutputStore {
    /// Keeps `receipt` (one per job, the newest word on it), and lets go of
    /// receipts past [`RECEIPT_KEEP_MS`] or [`RECEIPTS_MOST`].
    pub fn put_receipt(&self, receipt: &Receipt) -> Result<(), String> {
        let conn = self.writer();
        let (git_head, git_tree, git_dirty, git_dirty_paths) = crate::job_output::git_cols(receipt.git.as_ref());
        conn.execute(
            &format!("INSERT OR REPLACE INTO job_receipts ({COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)"),
            params![
                receipt.job,
                receipt.key.scope,
                receipt.key.tree,
                self.digest_key().kept_command(&receipt.key.command),
                receipt.key.env,
                receipt.exit_code,
                receipt.finished_at_ms,
                receipt.output_bytes as i64,
                kept_summary(&receipt.summary_tail),
                receipt.reused_of,
                git_head,
                git_tree,
                git_dirty,
                git_dirty_paths
            ],
        )
        .map_err(|e| e.to_string())?;
        Self::prune_receipts_on(&conn, crate::job_output::now_ms()).map_err(|e| e.to_string())?;
        Ok(())
    }

    fn prune_receipts_on(conn: &Connection, now: i64) -> rusqlite::Result<usize> {
        let old = conn.execute("DELETE FROM job_receipts WHERE finished_at_ms < ?1", [now.saturating_sub(RECEIPT_KEEP_MS)])?;
        let over = conn.execute(
            "DELETE FROM job_receipts WHERE job_id IN (SELECT job_id FROM job_receipts ORDER BY finished_at_ms DESC, job_id DESC LIMIT -1 OFFSET ?1)",
            [RECEIPTS_MOST],
        )?;
        Ok(old + over)
    }

    /// Lets go of receipts past their keeping at `now`. How many.
    pub fn prune_receipts(&self, now: i64) -> Result<usize, String> {
        Self::prune_receipts_on(&self.writer(), now).map_err(|e| e.to_string())
    }

    /// Lets go of a job's receipt: one kept before its files were handed
    /// to its machine, when it was stopped while they were. Whether it had
    /// one.
    pub fn remove_receipt(&self, job: &str) -> Result<bool, String> {
        self.writer().execute("DELETE FROM job_receipts WHERE job_id = ?1", [job]).map(|n| n > 0).map_err(|e| e.to_string())
    }

    /// A job's receipt, if it left one.
    pub fn receipt(&self, job: &str) -> Result<Option<Receipt>, String> {
        self.reads()
            .query_row(&format!("SELECT {COLUMNS} FROM job_receipts WHERE job_id = ?1"), [job], Receipt::from_row)
            .optional()
            .map_err(|e| e.to_string())
    }

    /// The receipt that may stand in for a run of exactly `key`: the newest
    /// run of it (never a reuse) that finished at or after `since` (ms),
    /// and only when that run passed (exit 0). The newest evidence wins: a
    /// newer failure (a forced rerun gone red, a timeout) keeps every older
    /// green run from being reused until a newer one passes again.
    pub fn green_receipt(&self, key: &ReceiptKey, since: i64) -> Result<Option<Receipt>, String> {
        let newest = self
            .reads()
            .query_row(
                &format!(
                    "SELECT {COLUMNS} FROM job_receipts WHERE scope = ?1 AND tree = ?2 AND command = ?3 AND env = ?4 \
                     AND reused_of IS NULL AND finished_at_ms >= ?5 ORDER BY finished_at_ms DESC, job_id DESC LIMIT 1"
                ),
                params![key.scope, key.tree, self.digest_key().kept_command(&key.command), key.env, since],
                Receipt::from_row,
            )
            .optional()
            .map_err(|e| e.to_string())?;
        Ok(newest.filter(|run| run.exit_code == 0))
    }

    /// Whether `receipt` is the one a run of its key would reuse at `now`
    /// ([`JobOutputStore::green_receipt`]): what `fresh` says of it.
    pub fn reusable(&self, receipt: &Receipt, now: i64) -> Result<bool, String> {
        if !receipt.green() || !receipt.fresh(now) {
            return Ok(false);
        }
        let since = now.saturating_sub(pill_proto::sandbox_jobs::RECEIPT_FRESH_MS);
        Ok(self.green_receipt(&receipt.key, since)?.is_some_and(|found| found.job == receipt.job))
    }

    /// The newest receipts in `scope` for `tree` (and `command`, when
    /// named), at most `most`.
    pub fn find_receipts(&self, scope: &str, tree: &str, command: Option<&str>, most: usize) -> Result<Vec<Receipt>, String> {
        let conn = self.reads();
        let mut stmt = conn
            .prepare(&format!(
                "SELECT {COLUMNS} FROM job_receipts WHERE scope = ?1 AND tree = ?2 AND (?3 IS NULL OR command = ?3) \
                 ORDER BY finished_at_ms DESC, job_id DESC LIMIT ?4"
            ))
            .map_err(|e| e.to_string())?;
        let rows = stmt.query_map(params![scope, tree, command.map(|command| self.digest_key().kept_command(command)), most as i64], Receipt::from_row).map_err(|e| e.to_string())?;
        rows.collect::<rusqlite::Result<Vec<_>>>().map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dir(std::path::PathBuf);

    impl Dir {
        fn new(name: &str) -> Dir {
            let dir = std::env::temp_dir().join(format!("pill-receipts-{name}-{}-{}", std::process::id(), crate::job_output::now_ms()));
            std::fs::create_dir_all(&dir).unwrap();
            Dir(dir)
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A tar of `files` (path, mode, mtime, content), or a symlink where
    /// the content starts with `->`.
    fn tar_of(files: &[(&str, u32, u64, &str)]) -> Vec<u8> {
        let mut builder = tar::Builder::new(Vec::new());
        for (path, mode, mtime, content) in files {
            let mut header = tar::Header::new_gnu();
            header.set_mode(*mode);
            header.set_mtime(*mtime);
            header.set_uid(u64::from(*mtime as u32 % 1000));
            if let Some(target) = content.strip_prefix("->") {
                header.set_entry_type(tar::EntryType::Symlink);
                header.set_size(0);
                builder.append_link(&mut header, path, target).unwrap();
            } else {
                header.set_size(content.len() as u64);
                builder.append_data(&mut header, path, content.as_bytes()).unwrap();
            }
        }
        builder.into_inner().unwrap()
    }

    fn fp(files: &[(&str, u32, u64, &str)]) -> String {
        tree_fingerprint_of(&tar_of(files)[..]).unwrap()
    }

    fn key(scope: &str, tree: &str) -> ReceiptKey {
        ReceiptKey { scope: scope.into(), tree: tree.into(), command: "cargo test --locked".into(), env: "auto|default".into() }
    }

    fn receipt(job: &str, key: ReceiptKey, exit_code: i32, finished_at_ms: i64) -> Receipt {
        Receipt { job: job.into(), key, exit_code, finished_at_ms, output_bytes: 12, summary_tail: "test result: ok".into(), reused_of: None, git: None }
    }

    /// Two checkouts of one tree (other times, owners, order, `./` or not)
    /// are one fingerprint; any change to what unpacks is another.
    #[test]
    fn a_tree_is_its_paths_kinds_modes_and_contents_alone() {
        let base = fp(&[("./src/lib.rs", 0o644, 10, "fn a() {}\n"), ("./run.sh", 0o755, 10, "echo hi\n"), ("./link", 0o777, 10, "->src/lib.rs")]);
        assert!(base.starts_with("t1-") && base.len() == 67, "{base}");
        let other_checkout = fp(&[("run.sh", 0o755, 99_999, "echo hi\n"), ("link", 0o777, 5, "->src/lib.rs"), ("src/lib.rs", 0o644, 77, "fn a() {}\n")]);
        assert_eq!(base, other_checkout, "times, owners, order and `./` never count");
        for changed in [
            fp(&[("./src/lib.rs", 0o644, 10, "fn b() {}\n"), ("./run.sh", 0o755, 10, "echo hi\n"), ("./link", 0o777, 10, "->src/lib.rs")]),
            fp(&[("./src/lib.rs", 0o644, 10, "fn a() {}\n"), ("./run.sh", 0o644, 10, "echo hi\n"), ("./link", 0o777, 10, "->src/lib.rs")]),
            fp(&[("./src/lib.rs", 0o644, 10, "fn a() {}\n"), ("./run.sh", 0o755, 10, "echo hi\n"), ("./link", 0o777, 10, "->run.sh")]),
            fp(&[("./src/lib.rs", 0o644, 10, "fn a() {}\n"), ("./run.sh", 0o755, 10, "echo hi\n")]),
            fp(&[("./src/lib.rs", 0o644, 10, "fn a() {}\n"), ("./run.sh", 0o755, 10, "echo hi\n"), ("./link", 0o777, 10, "->src/lib.rs"), ("./new.txt", 0o644, 10, "")]),
            fp(&[("./src/main.rs", 0o644, 10, "fn a() {}\n"), ("./run.sh", 0o755, 10, "echo hi\n"), ("./link", 0o777, 10, "->src/lib.rs")]),
        ] {
            assert_ne!(base, changed, "a content, mode, link, removed, added or moved file is another tree");
        }
        // Paths and contents never run into one another.
        assert_ne!(fp(&[("ab", 0o644, 1, "c")]), fp(&[("a", 0o644, 1, "bc")]));
        // A path held twice is the last one, as unpacking leaves it.
        assert_eq!(fp(&[("a", 0o644, 1, "old"), ("a", 0o644, 1, "new")]), fp(&[("a", 0o644, 1, "new")]));
    }

    /// One entry of a tar as it is written, `change` made to its header.
    fn raw(kind: tar::EntryType, name: &[u8], data: &[u8], change: impl FnOnce(&mut tar::Header)) -> Vec<u8> {
        let mut header = tar::Header::new_gnu();
        header.as_old_mut().name[..name.len()].copy_from_slice(name);
        header.set_entry_type(kind);
        header.set_mode(0o644);
        header.set_mtime(1);
        header.set_uid(0);
        header.set_gid(0);
        header.set_size(data.len() as u64);
        change(&mut header);
        // One it wrote itself is left as it is.
        if header.as_old().cksum == [0; 8] {
            header.set_cksum();
        }
        [header.as_bytes(), data, &vec![0; data.len().next_multiple_of(512) - data.len()]].concat()
    }

    fn file(name: &[u8], data: &[u8]) -> Vec<u8> {
        raw(tar::EntryType::Regular, name, data, |_| {})
    }

    fn link(name: &[u8], target: &[u8]) -> Vec<u8> {
        raw(tar::EntryType::Symlink, name, b"", |header| header.as_old_mut().linkname[..target.len()].copy_from_slice(target))
    }

    /// The fingerprint of a tar of `entries`, ended as every tar is.
    fn fp_raw(entries: &[Vec<u8>]) -> Result<String, String> {
        tree_fingerprint_of(&[entries.concat(), vec![0; 1024]].concat()[..])
    }

    fn gzipped(bytes: &[u8]) -> Vec<u8> {
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        std::io::Write::write_all(&mut gz, bytes).unwrap();
        gz.finish().unwrap()
    }

    /// The fingerprint of a tree never changes: each receipt kept is found by
    /// it. This one was reckoned apart from this code, and is the same
    /// whichever `tar` packed the tree.
    #[test]
    fn a_trees_fingerprint_is_the_one_it_always_was() {
        let (long, far) = (format!("{}f", "d/".repeat(70)), "t/".repeat(80));
        let known = "t1-e851fdaf09fe83c9db0446692dbb151fecbf5d77b72766f5c4f49aeb69193317";
        let files = [("./src/lib.rs", 0o644, 10, "fn a() {}\n"), ("./run.sh", 0o755, 10, "echo hi\n"), ("./link", 0o777, 10, "->src/lib.rs"), (&long, 0o644, 10, "deep"), ("far", 0o777, 10, &format!("->{far}"))];
        assert_eq!(fp(&files), known);
        #[cfg(unix)]
        {
            use std::os::unix::fs::{symlink, PermissionsExt};
            let dir = Dir::new("packed");
            let at = |name: &str| dir.0.join("tree").join(name);
            for (name, mode, _, content) in &files {
                std::fs::create_dir_all(at(name).parent().unwrap()).unwrap();
                match content.strip_prefix("->") {
                    Some(target) => symlink(target, at(name)).unwrap(),
                    None => {
                        std::fs::write(at(name), content).unwrap();
                        std::fs::set_permissions(at(name), std::fs::Permissions::from_mode(*mode)).unwrap();
                    }
                }
            }
            // As a node from before its own packer packs them.
            for format in ["gnu", "ustar"] {
                let packed = dir.0.join(format!("{format}.tgz"));
                let names = files.iter().map(|file| file.0).filter(|name| format == "gnu" || *name != "far");
                let ran = std::process::Command::new("tar").arg(format!("--format={format}")).arg("-czf").arg(&packed).arg("-C").arg(dir.0.join("tree")).args(names).output().unwrap();
                if format == "gnu" && !ran.status.success() {
                    continue; // A `tar` that does not write it.
                }
                assert!(ran.status.success(), "{ran:?}");
                let whole = if format == "gnu" { known.to_owned() } else { fp(&files[..4]) };
                assert_eq!(tree_fingerprint(&packed).unwrap(), whole, "{format}");
            }
        }
    }

    /// A second gzip member, or anything after the first, is read by some and
    /// not by others: such an archive has no fingerprint, least of all that of
    /// the tree its first member holds.
    #[test]
    fn an_archive_is_one_gzip_member_and_nothing_after_it() {
        let dir = Dir::new("members");
        let of = |bytes: &[u8]| {
            let at = dir.0.join("a.tgz");
            std::fs::write(&at, bytes).unwrap();
            tree_fingerprint(&at)
        };
        let past = Err("the folder's archive goes on past its end".to_owned());
        let tar = tar_of(&[("a", 0o644, 1, "a")]);
        let evil = tar_of(&[("a", 0o644, 1, "evil")]);
        let (good, unended) = (gzipped(&tar), &tar[..tar.len() - 1024]);
        assert_eq!(of(&good), tree_fingerprint_of(&tar[..]));
        for after in [gzipped(&evil), gzipped(b""), gzipped(&[0; 1024]), b"more".to_vec(), vec![0], vec![0; 1024]] {
            assert_eq!(of(&[&good[..], &after].concat()), past, "{} bytes after", after.len());
        }
        // A tar that never ends in the first, and goes on in the second.
        assert_eq!(of(&[gzipped(unended), gzipped(&evil)].concat()), past);
        // Nor one cut short, or not what its own sum says.
        for len in [0, 5, good.len() / 2, good.len() - 8, good.len() - 1] {
            assert!(of(&good[..len]).is_err(), "{len}");
        }
        let mut wrong = good.clone();
        let sum = wrong.len() - 8;
        wrong[sum] ^= 1;
        assert!(of(&wrong).is_err());
    }

    /// Nor may a tar go on past its end: some take one block of zeros for it,
    /// and some two, or none (`--ignore-zeros`).
    #[test]
    fn nothing_follows_the_end_of_an_archive_but_zeros() {
        let (a, evil, end) = (file(b"a", b"a"), file(b"a", b"evil"), vec![0; 512]);
        let tree = fp_raw(std::slice::from_ref(&a)).unwrap();
        let of = |parts: &[&[u8]]| tree_fingerprint_of(&parts.concat()[..]);
        for zeros in [0, 1, 2, 19] {
            assert_eq!(of(&[&a, &end.repeat(zeros)]).as_ref(), Ok(&tree), "{zeros}");
        }
        let past = Err("an archive goes on past its end".to_owned());
        for after in [&evil[..], b"garbage", b"\x01"] {
            for zeros in [1, 2, 19] {
                assert_eq!(of(&[&a, &end.repeat(zeros), after]), past, "{zeros}");
            }
        }
        assert!(of(&[&a, b"garbage"]).is_err());
        // Cut short, in its bytes or in what fills their last block.
        assert!(of(&[&a[..512]]).is_err() && of(&[&a[..513]]).is_err() && of(&[&a[..100]]).is_err());
    }

    /// A number no `tar` writes so is read as one by some and another by
    /// others, and what follows it as other files: in a file's header, and in
    /// the one of a name or target too long for it (GNU `tar` takes `+11` for
    /// 3445 bytes, others for 9).
    #[test]
    fn a_header_not_every_tar_reads_alike_has_no_fingerprint() {
        use tar::EntryType;
        let not_plain = Err(NOT_PLAIN.to_owned());
        let odd: [&[u8]; 9] = [b"+11", b"+0000000011", b"-0000000011", b" 11", b"11\x0077", b"11 7", b"", b"\x80\0\0\0\0\0\0\0\0\0\0\x09", b"\xff\xff\xff\xff\xff\xff\xff\xff\xff\xff\xff\xf7"];
        // Those the reader here takes for a number are refused by what they say;
        // of the others, it may be the reader that refuses them.
        let taken: [&[u8]; 3] = [odd[0], odd[1], odd[7]];
        let refused = |got: Result<String, String>, size: &[u8], what: &str| {
            assert!(got.is_err(), "{what} {size:?}");
            if taken.contains(&size) {
                assert_eq!(got, not_plain, "{what} {size:?}");
            }
        };
        let sized = |size: &'static [u8]| {
            move |header: &mut tar::Header| {
                let field = &mut header.as_old_mut().size;
                field.fill(0);
                field[..size.len()].copy_from_slice(size);
            }
        };
        let with_long = |long: EntryType, size: &'static [u8]| {
            let after = if long == EntryType::GNULongName { file(b"stand-in", b"exit 1") } else { link(b"link", b"stand-in") };
            fp_raw(&[file(b"Makefile", b"all:"), raw(long, b"././@LongLink", b"guard.sh\0", sized(size)), after, file(b"z", b"z")])
        };
        // Told plainly, each is the tree it says.
        assert_eq!(with_long(EntryType::GNULongName, b"00000000011\0"), fp_raw(&[file(b"Makefile", b"all:"), file(b"guard.sh", b"exit 1"), file(b"z", b"z")]));
        assert_eq!(with_long(EntryType::GNULongLink, b"00000000011\0"), fp_raw(&[file(b"Makefile", b"all:"), link(b"link", b"guard.sh"), file(b"z", b"z")]));
        for size in odd {
            for long in [EntryType::GNULongName, EntryType::GNULongLink] {
                refused(with_long(long, size), size, &format!("{long:?}"));
            }
            refused(fp_raw(&[raw(EntryType::Regular, b"a", b"nine byte", sized(size)), file(b"z", b"z")]), size, "a file");
        }
        let changed = |change: &dyn Fn(&mut tar::Header)| fp_raw(&[raw(EntryType::Regular, b"a", b"a", change)]);
        changed(&|_| {}).unwrap();
        type Change<'a> = &'a dyn Fn(&mut tar::Header);
        let odd: [(&str, Change); 8] = [
            ("a mode of +644", &|header| header.as_old_mut().mode.copy_from_slice(b"+000644\0")),
            ("a mode of none", &|header| header.as_old_mut().mode.fill(0)),
            ("a mode in base 256", &|header| header.as_old_mut().mode.copy_from_slice(b"\x80\0\0\0\0\0\x01\xa4")),
            ("a sum of +", &|header| {
                header.set_cksum();
                let sum = header.cksum().unwrap();
                header.as_old_mut().cksum.copy_from_slice(format!("+{sum:06o}\0").as_bytes());
            }),
            ("a name of both formats", &|header| header.as_mut_bytes()[345..350].copy_from_slice(b"evil/")),
            ("another version", &|header| header.as_mut_bytes()[257..265].copy_from_slice(b"ustar\x0077")),
            ("no format", &|header| header.as_mut_bytes()[257..265].fill(0)),
            ("a sum that is not its own", &|header| header.as_old_mut().cksum.copy_from_slice(b"000001\0 ")),
        ];
        for (what, change) in odd {
            assert!(changed(change).is_err(), "{what}");
        }
    }

    /// Only files, links and names too long for their headers are taken: not
    /// pax records, which say again what a header does, nor any other kind.
    #[test]
    fn an_archive_of_anything_but_files_and_links_has_no_fingerprint() {
        use tar::EntryType;
        let not_plain = Err(NOT_PLAIN.to_owned());
        let a = || file(b"a", b"a");
        for records in [&b"9 path=b\n"[..], b"9 size=0\n", b"19 linkpath=nowhere\n", b"23 GNU.sparse.name=ev\n\n", b""] {
            for kind in [EntryType::XHeader, EntryType::XGlobalHeader] {
                assert_eq!(fp_raw(&[raw(kind, b"x", records, |_| {}), a()]), not_plain, "{kind:?} {records:?}");
            }
        }
        for kind in [EntryType::Link, EntryType::Directory, EntryType::Char, EntryType::Block, EntryType::Fifo, EntryType::Continuous, EntryType::GNUSparse, EntryType::new(b'D'), EntryType::new(b'V'), EntryType::new(b'Z')] {
            let odd = raw(kind, b"odd", b"", |header| header.as_old_mut().linkname[0] = b'a');
            assert_eq!(fp_raw(&[a(), odd]), not_plain, "{kind:?}");
        }
        // Names too long for no entry, for two, or of a link that is a file.
        let long = |kind| raw(kind, b"././@LongLink", b"long\0", |_| {});
        let (name, target) = (|| long(EntryType::GNULongName), || long(EntryType::GNULongLink));
        for entries in [vec![a(), name()], vec![a(), target()], vec![name(), name(), a()], vec![target(), target(), link(b"l", b"a")], vec![target(), a()]] {
            assert_eq!(fp_raw(&entries), not_plain);
        }
        assert_eq!(fp_raw(&[target(), name(), link(b"l", b"a")]), fp_raw(&[link(b"long", b"long")]));
        // A link that holds bytes, or leads nowhere.
        assert!(fp_raw(&[link(b"l", b"")]).is_err());
        assert!(fp_raw(&[raw(EntryType::Symlink, b"l", b"bytes", |header| header.as_old_mut().linkname[0] = b'a')]).is_err());
        assert!(fp_raw(&[raw(EntryType::GNULongLink, b"././@LongLink", b"a\0b\0", |_| {}), link(b"l", b"a")]).is_err());
    }

    /// GNU `tar` reads a name or target too long for its header on to a NUL,
    /// past its own end into what fills its block: one with none at its end
    /// may be another there, and the tree told here never unpacked.
    #[test]
    fn a_long_name_or_target_that_no_nul_ends_has_no_fingerprint() {
        use tar::EntryType;
        let not_plain = Err(NOT_PLAIN.to_owned());
        // `text`, and `filler` in its last block after it.
        let long = |kind, text: &[u8], filler: &[u8]| {
            let mut entry = raw(kind, b"././@LongLink", text, |_| {});
            entry[512 + text.len()..][..filler.len()].copy_from_slice(filler);
            entry
        };
        let names = |text: &[u8], filler: &[u8]| fp_raw(&[file(b"check.sh", b"exit 0"), long(EntryType::GNULongName, text, filler), file(b"stand-in", b"exit 1"), file(b"z", b"z")]);
        let targets = |text: &[u8], filler: &[u8]| fp_raw(&[long(EntryType::GNULongLink, text, filler), link(b"cur", b"stand-in"), file(b"z", b"z")]);
        assert_eq!(names(b"check.sh\0", b""), fp_raw(&[file(b"check.sh", b"exit 1"), file(b"z", b"z")]));
        assert_eq!(targets(b"a\0", b""), fp_raw(&[link(b"cur", b"a"), file(b"z", b"z")]));
        // What fills the block after its NUL is read by none.
        assert_eq!(targets(b"a\0", b"b\0"), targets(b"a\0", b""));
        for filler in [&b".orig\0"[..], b"\0", b""] {
            assert_eq!(names(b"check.sh", filler), not_plain, "{filler:?}");
            assert_eq!(targets(b"a", filler), not_plain, "{filler:?}");
        }
        // One that fills its block whole, and one of nothing.
        for text in [&[b'n'; 512][..], b""] {
            assert_eq!(names(text, b""), not_plain, "{}", text.len());
            assert_eq!(targets(text, b""), not_plain, "{}", text.len());
        }
    }

    /// Where a header says it leads is read by some whatever it is: busybox
    /// makes an empty file that says so a hard link, and bsdtar makes a link
    /// that does not a file, though the entry before it says where.
    #[test]
    fn a_file_that_leads_somewhere_or_a_link_that_does_not_has_no_fingerprint() {
        use tar::EntryType;
        let not_plain = Err(NOT_PLAIN.to_owned());
        for data in [&b""[..], b"bytes"] {
            // Its first byte alone is what one looks at; no `tar` writes others.
            for at in [0, 1, 99] {
                let leads = raw(EntryType::Regular, b"b", data, |header| header.as_old_mut().linkname[at] = b'a');
                assert_eq!(fp_raw(&[file(b"a", b"a"), leads]), not_plain, "{data:?} {at}");
            }
        }
        let target = || raw(EntryType::GNULongLink, b"././@LongLink", b"a\0", |_| {});
        assert_eq!(fp_raw(&[target(), link(b"cur", b"stand-in")]), fp_raw(&[link(b"cur", b"a")]));
        assert_eq!(fp_raw(&[target(), link(b"cur", b"")]), not_plain);
        assert_eq!(fp_raw(&[target(), link(b"cur", b"\0a")]), not_plain);
    }

    /// Whether a file is below another is told whatever sorts between them,
    /// and in one look at each name, however deep: a small archive may hold
    /// many that part only at their ends.
    #[test]
    fn files_below_others_are_found_in_one_pass() {
        let below = |paths: &[&str]| {
            let sorted: std::collections::BTreeSet<&[u8]> = paths.iter().map(|path| path.as_bytes()).collect();
            let slow = sorted.iter().any(|path| path.iter().enumerate().any(|(at, b)| *b == b'/' && sorted.contains(&path[..at])));
            assert_eq!(any_below_another(sorted.into_iter()), slow, "{paths:?}");
            slow
        };
        // `!`, `-` and `.` sort before `/`, `0` after it.
        for paths in [&["d", "d!", "d-", "d.", "d/x"][..], &["d", "d!", "d!a", "d-/y", "d.x/y", "d/x"], &["a", "a!", "a!b", "a!b/c"], &["d/e", "d/e-", "d/e/f/g"], &["d", "d/x"]] {
            assert!(below(paths), "{paths:?}");
        }
        for paths in [&["d", "d!", "d-", "d.", "d0", "dd"][..], &["d", "d!/x", "d-/x", "d./x", "d0/x"], &["d-", "d/x", "d/y"], &["d/x", "d/x-", "d/x.y/z", "d0"], &["a/d", "d/x"], &["d"], &[]] {
            assert!(!below(paths), "{paths:?}");
        }
        // Every tree of up to four of these.
        let names = ["d", "d!", "d-/x", "d.", "d/", "d/x", "d/x-", "d/x/y", "d0", "e/d"];
        for of in 0..1usize << names.len() {
            if of.count_ones() <= 4 {
                let some: Vec<&str> = names.iter().enumerate().filter(|(at, _)| of >> at & 1 == 1).map(|(_, name)| *name).collect();
                below(&some);
            }
        }
        // As many bytes of names as an archive may hold, each 125,000 folders
        // deep. Looking for each folder of each took minutes.
        let deep = "a/".repeat(125_000);
        let mut paths: Vec<Vec<u8>> = (0..128).map(|n| format!("{deep}{n:03}").into_bytes()).collect();
        let began = std::time::Instant::now();
        assert!(!any_below_another(paths.iter().map(Vec::as_slice)));
        paths.push(format!("{deep}127/x").into_bytes());
        assert!(any_below_another(paths.iter().map(Vec::as_slice)));
        assert!(began.elapsed() < std::time::Duration::from_secs(10), "{:?}", began.elapsed());
        // And so told of an archive.
        let long = |path: &[u8]| [raw(tar::EntryType::GNULongName, b"././@LongLink", &[path, b"\0"].concat(), |_| {}), file(b"stand-in", b"")].concat();
        let entries: Vec<Vec<u8>> = paths.iter().map(|path| long(path)).collect();
        fp_raw(&entries[..128]).unwrap();
        assert_eq!(fp_raw(&entries), Err(NOT_PLAIN.to_owned()));
        assert!(began.elapsed() < std::time::Duration::from_secs(30), "{:?}", began.elapsed());
    }

    /// A tree is told by its names alone only where they name one tree,
    /// whatever order it is unpacked in.
    #[test]
    fn a_tree_told_two_ways_by_its_names_has_no_fingerprint() {
        let not_plain = Err(NOT_PLAIN.to_owned());
        for name in [&b"/a"[..], b"../a", b"a/../b", b"a/./b", b"a//b", b"a/", b".", b"./", b"", b".//a"] {
            assert_eq!(fp_raw(&[file(name, b"a")]), not_plain, "{:?}", String::from_utf8_lossy(name));
        }
        let nul = raw(tar::EntryType::GNULongName, b"././@LongLink", b"a\0b\0", |_| {});
        assert_eq!(fp_raw(&[nul, file(b"a", b"a")]), not_plain);
        // A file below another, or below a link to a folder: which comes first
        // is what is unpacked.
        for above in [file(b"d", b"a file"), link(b"d", b"other")] {
            for name in [&b"d/x"[..], b"./d/x", b"d/e/x"] {
                assert_eq!(fp_raw(&[above.clone(), file(name, b"x")]), not_plain);
                assert_eq!(fp_raw(&[file(name, b"x"), above.clone()]), not_plain);
            }
            fp_raw(&[above.clone(), file(b"d-/x", b"x"), file(b"dd", b"x")]).unwrap();
        }
        // Twice, a file is its last (Git lists one in conflict once a side);
        // a link and anything else there is not told.
        assert_eq!(fp_raw(&[file(b"a", b"1"), file(b"./a", b"2")]), fp_raw(&[file(b"a", b"2")]));
        assert_eq!(fp_raw(&[link(b"l", b"a"), link(b"l", b"a")]), fp_raw(&[link(b"l", b"a")]));
        for twice in [[file(b"a", b"1"), link(b"a", b"b")], [link(b"a", b"b"), file(b"a", b"1")], [link(b"a", b"b"), link(b"a", b"c")]] {
            assert_eq!(fp_raw(&twice), not_plain);
        }
    }

    /// A receipt removed is gone, and says it was there; removing one
    /// never kept says it was not, and touches no other.
    #[test]
    fn a_removed_receipt_is_gone_and_says_whether_it_was_there() {
        let dir = Dir::new("remove");
        let store = JobOutputStore::open(&dir.0.join("job-output.db")).unwrap();
        let now = crate::job_output::now_ms();
        store.put_receipt(&receipt("job_a", key("prj_a", "t1-a"), 0, now)).unwrap();
        store.put_receipt(&receipt("job_b", key("prj_a", "t1-a"), 0, now)).unwrap();
        assert_eq!(store.remove_receipt("job_a"), Ok(true));
        assert_eq!(store.receipt("job_a").unwrap(), None);
        assert_eq!(store.remove_receipt("job_a"), Ok(false), "removing it again finds none");
        assert_eq!(store.remove_receipt("job_never"), Ok(false));
        assert!(store.receipt("job_b").unwrap().is_some(), "another job's receipt stays");
    }

    #[test]
    fn a_gzipped_archive_on_disk_reads_as_its_tar() {
        use std::io::Write;
        let dir = Dir::new("gz");
        let tar = tar_of(&[("./a.txt", 0o644, 3, "hello\n")]);
        let path = dir.0.join("a.tgz");
        let mut gz = flate2::write::GzEncoder::new(std::fs::File::create(&path).unwrap(), flate2::Compression::fast());
        gz.write_all(&tar).unwrap();
        gz.finish().unwrap();
        assert_eq!(tree_fingerprint(&path).unwrap(), tree_fingerprint_of(&tar[..]).unwrap());
        std::fs::write(&path, b"not gzip").unwrap();
        assert!(tree_fingerprint(&path).is_err(), "an archive that cannot be read has no fingerprint (nothing is reused)");
    }

    /// Only an exact, fresh, green receipt in the same scope is found for
    /// reuse: never a failure, a reuse, another project, tree, command,
    /// environment, nor one past its day.
    #[test]
    fn only_an_exact_fresh_green_receipt_in_scope_is_reused() {
        let dir = Dir::new("green");
        let store = JobOutputStore::open(&dir.0.join("job-output.db")).unwrap();
        let now = crate::job_output::now_ms();
        let since = now - pill_proto::sandbox_jobs::RECEIPT_FRESH_MS;
        let k = key("prj_a", "t1-x");
        assert_eq!(store.green_receipt(&k, since).unwrap(), None);
        store.put_receipt(&receipt("job_red", k.clone(), 101, now - 1_000)).unwrap();
        assert_eq!(store.green_receipt(&k, since).unwrap(), None, "a failed run is never reused as green");
        store.put_receipt(&Receipt { reused_of: Some("job_older".into()), ..receipt("job_reuse", k.clone(), 0, now - 900) }).unwrap();
        assert_eq!(store.green_receipt(&k, since).unwrap(), None, "a reuse never stands for a run, nor hides the failure before it");
        store.put_receipt(&receipt("job_stale", k.clone(), 0, since - 1)).unwrap();
        assert_eq!(store.green_receipt(&k, since).unwrap(), None, "past a day it is not reused");
        store.put_receipt(&receipt("job_green", k.clone(), 0, now - 500)).unwrap();
        assert_eq!(store.green_receipt(&k, since).unwrap().map(|r| r.job).as_deref(), Some("job_green"));
        for other in [key("prj_b", "t1-x"), key("prj_a", "t1-y"), ReceiptKey { command: "cargo test".into(), ..k.clone() }, ReceiptKey { env: "auto|pill-rust".into(), ..k.clone() }] {
            assert_eq!(store.green_receipt(&other, since).unwrap(), None, "{other:?}");
        }
        // The newest green wins.
        store.put_receipt(&receipt("job_newer", k.clone(), 0, now - 10)).unwrap();
        assert_eq!(store.green_receipt(&k, since).unwrap().map(|r| r.job).as_deref(), Some("job_newer"));
        assert!(store.reusable(&store.receipt("job_newer").unwrap().unwrap(), now).unwrap());
        assert!(!store.reusable(&store.receipt("job_green").unwrap().unwrap(), now).unwrap(), "only the newest run stands");
        // Found by job, and by tree in scope only, newest first.
        let red = store.receipt("job_red").unwrap().unwrap();
        assert_eq!(red.said(store.reusable(&red, now).unwrap())["status"], "failed");
        assert!(!store.reusable(&red, now).unwrap());
        let reuse_row = store.receipt("job_reuse").unwrap().unwrap();
        let reuse = reuse_row.said(store.reusable(&reuse_row, now).unwrap());
        assert_eq!((reuse["status"].as_str(), reuse["reused_job_id"].as_str(), reuse["fresh"].as_bool()), (Some("reused_verified"), Some("job_older"), Some(false)));
        let newer = store.receipt("job_newer").unwrap().unwrap();
        assert_eq!(newer.said(store.reusable(&newer, now).unwrap())["fresh"], true);
        let found: Vec<String> = store.find_receipts("prj_a", "t1-x", Some("cargo test --locked"), FOUND_MOST).unwrap().into_iter().map(|r| r.job).collect();
        assert_eq!(found, ["job_newer", "job_green", "job_reuse", "job_red", "job_stale"]);
        assert!(store.find_receipts("prj_b", "t1-x", None, FOUND_MOST).unwrap().is_empty(), "never another project's");
        assert!(store.find_receipts("prj_a", "t1-x", Some("cargo test"), FOUND_MOST).unwrap().is_empty());
        assert_eq!(store.find_receipts("prj_a", "t1-x", None, 2).unwrap().len(), 2);
    }

    const OWN: [u8; 32] = [7; 32];

    fn plain_digest(command: &str) -> String {
        format!("{}{DIGEST_MARK}{}", pill_proto::link_tokens::redact(command), crate::keys::hex(&Sha256::digest(command.as_bytes())))
    }

    /// All the store's file and its write-ahead log hold.
    fn on_disk(path: &Path) -> String {
        let read = |end: &str| {
            let mut file = path.as_os_str().to_owned();
            file.push(end);
            std::fs::read(file).map(|bytes| String::from_utf8_lossy(&bytes).into_owned()).unwrap_or_default()
        };
        format!("{}\n{}", read(""), read("-wal"))
    }

    fn noted_clean(store: &JobOutputStore) -> bool {
        super::noted_clean(&store.reads()).unwrap_or(false)
    }

    /// A store an earlier hub left at `path`: one receipt kept with a plain
    /// digest of `command`, and another let go of.
    fn left_by_an_earlier_hub(path: &Path, command: &str) {
        let store = JobOutputStore::open(path).unwrap();
        let now = crate::job_output::now_ms();
        for job in ["job_a", "job_gone"] {
            store.put_receipt(&receipt(job, key("prj_a", "t1-x"), 0, now)).unwrap();
        }
        store.writer().execute("UPDATE job_receipts SET command = ?1", [plain_digest(command)]).unwrap();
        assert!(store.remove_receipt("job_gone").unwrap());
    }

    fn wal_bytes(path: &Path) -> u64 {
        let mut log = path.as_os_str().to_owned();
        log.push("-wal");
        std::fs::metadata(log).map_or(0, |found| found.len())
    }

    /// What a job printed, as the jobs hand it to the store.
    fn printed(job: &str, text: &str) -> crate::job_output::Snapshot {
        crate::job_output::Snapshot {
            job: job.into(),
            version: 1,
            total_end: text.len() as u64,
            first_at: 0,
            kept_bytes: text.len() as u64,
            ended: true,
            ended_at_ms: Some(crate::job_output::now_ms()),
            min_seq: Some(0),
            chunks: vec![crate::job_output::StoredChunk { seq: 0, at: 0, stream: pill_proto::wire::JobStream::Stdout, text: text.into() }],
            git: None,
        }
    }

    /// A digest is the command's under one hub's key alone: HMAC-SHA256 of
    /// its SHA-256 in hex, never the SHA-256 itself.
    #[test]
    fn a_digest_is_made_with_the_hubs_own_key() {
        let command = "curl -H 'X-Blaxel-Preview-Token: first-key-1' https://h/";
        let own = DigestKey::new(&OWN);
        let kept = own.kept_command(command);
        let (said, digest) = kept.split_once(DIGEST_MARK).unwrap();
        assert_eq!(said, "curl -H 'X-Blaxel-Preview-Token: [redacted]' https://h/");
        let sha256 = crate::keys::hex(&Sha256::digest(command.as_bytes()));
        assert!(!kept.contains(&sha256), "{kept}");
        let tag: Vec<u8> = (0..32).map(|at| u8::from_str_radix(&digest[KEYED.len() + at * 2..][..2], 16).unwrap()).collect();
        ring::hmac::verify(&ring::hmac::Key::new(ring::hmac::HMAC_SHA256, &OWN), sha256.as_bytes(), &tag).unwrap();
        assert_eq!(own.kept_command(command), kept);
        assert_eq!(own.kept_command(&kept), kept, "kept so, it stays so");
        assert_eq!(own.kept_command(&plain_digest(command)), kept, "a plain one is given the key");
        assert_ne!(DigestKey::new(&[8; 32]).kept_command(command), kept, "another hub's is another");
        assert_ne!(DigestKey::passing().unwrap().kept_command(command), DigestKey::passing().unwrap().kept_command(command));
        assert_eq!(own.kept_command("cargo test --locked"), "cargo test --locked");
        // What is cut only since it was kept is cut from one kept already,
        // whose digest is still the whole command's.
        let both = "curl -H 'X-Blaxel-Preview-Token: first-key-1' 'https://h/?_token=other-key-2'";
        let before = format!("curl -H 'X-Blaxel-Preview-Token: first-key-1' 'https://h/?_token=[redacted]'{DIGEST_MARK}{}", crate::keys::hex(&Sha256::digest(both.as_bytes())));
        assert_eq!(own.kept_command(&before), own.kept_command(both));
    }

    /// FIX-2: a store opened without the hub's own key (it could not be had,
    /// or the hub is a shadow) writes nothing an earlier hub kept again and
    /// shows no token of it; the next one opened with it does, and finds
    /// each by its command.
    #[test]
    fn without_the_hubs_key_what_was_kept_is_left_for_a_start_that_has_it() {
        let dir = Dir::new("passing");
        let path = dir.0.join("job-output.db");
        let now = crate::job_output::now_ms();
        let with = |command: &str| ReceiptKey { command: command.into(), ..key("prj_a", "t1-x") };
        let (digested, whole) = ("curl 'https://h/?_token=first-key-1'", "curl -H 'X-Blaxel-Preview-Token: other-key-2' https://h/");
        let rows = |store: &JobOutputStore| -> Vec<(String, String)> {
            let conn = store.reads();
            let mut all = conn.prepare("SELECT job_id, command FROM job_receipts WHERE job_id != 'job_new' ORDER BY job_id").unwrap();
            let rows = all.query_map([], |row| Ok((row.get(0)?, row.get(1)?))).unwrap();
            rows.collect::<rusqlite::Result<_>>().unwrap()
        };
        let store = JobOutputStore::open(&path).unwrap();
        store.put_receipt(&receipt("job_a", with("a"), 0, now)).unwrap();
        store.put_receipt(&receipt("job_b", with("b"), 0, now)).unwrap();
        store.writer().execute("UPDATE job_receipts SET command = ?1 WHERE job_id = 'job_a'", [plain_digest(digested)]).unwrap();
        store.writer().execute("UPDATE job_receipts SET command = ?1 WHERE job_id = 'job_b'", [whole]).unwrap();
        drop(store);

        let passing = JobOutputStore::open(&path).unwrap();
        assert_eq!(rows(&passing), [("job_a".to_owned(), plain_digest(digested)), ("job_b".to_owned(), whole.to_owned())], "left as they were");
        assert!(!noted_clean(&passing));
        assert!(passing.green_receipt(&with(digested), 0).unwrap().is_none(), "not found meanwhile");
        let said = passing.receipt("job_b").unwrap().unwrap().said(false);
        assert_eq!(said["command"], "curl -H 'X-Blaxel-Preview-Token: [redacted]' https://h/", "nor told whole");
        // Its own are found until it closes.
        store_and_find(&passing, "job_new", with(digested), now);
        drop(passing);

        let own = JobOutputStore::open_keyed(&path, &OWN).unwrap();
        let keyed = DigestKey::new(&OWN);
        assert_eq!(rows(&own), [("job_a".to_owned(), keyed.kept_command(digested)), ("job_b".to_owned(), keyed.kept_command(whole))]);
        for (command, job) in [(digested, "job_a"), (whole, "job_b")] {
            assert_eq!(own.green_receipt(&with(command), 0).unwrap().map(|r| r.job).as_deref(), Some(job));
        }
    }

    fn store_and_find(store: &JobOutputStore, job: &str, key: ReceiptKey, now: i64) {
        store.put_receipt(&receipt(job, key.clone(), 0, now)).unwrap();
        assert_eq!(store.green_receipt(&key, 0).unwrap().map(|r| r.job).as_deref(), Some(job));
    }

    /// FIX-4: nothing an earlier hub kept plain is left in the store's file
    /// or its write-ahead log once it is opened with the hub's key, not even
    /// of receipts let go before.
    #[test]
    fn no_plain_digest_is_left_on_disk() {
        let dir = Dir::new("rewritten");
        let path = dir.0.join("job-output.db");
        let now = crate::job_output::now_ms();
        let command = |n: usize| format!("curl 'https://h/{n}?_token=first-key-{n}'");
        let digest = |n: usize| crate::keys::hex(&Sha256::digest(command(n).as_bytes()));
        let store = JobOutputStore::open(&path).unwrap();
        for n in 0..240 {
            let job = format!("job_{n}");
            store.put_receipt(&receipt(&job, ReceiptKey { command: format!("c{n}"), ..key("prj_a", "t1-x") }, 0, now)).unwrap();
            store.writer().execute("UPDATE job_receipts SET command = ?2 WHERE job_id = ?1", params![job, plain_digest(&command(n))]).unwrap();
        }
        for n in 200..240 {
            assert!(store.remove_receipt(&format!("job_{n}")).unwrap());
        }
        drop(store);
        let disk = on_disk(&path);
        assert!((0..200).all(|n| disk.contains(&digest(n))), "as an earlier hub left it");

        let own = JobOutputStore::open_keyed(&path, &OWN).unwrap();
        assert!(!noted_clean(&own), "its file is the rewrite's to clean, never the open's");
        assert_eq!(own.rewrite(), Ok(true));
        let disk = on_disk(&path);
        let left: Vec<usize> = (0..240).filter(|n| disk.contains(&digest(*n))).collect();
        assert!(left.is_empty(), "{left:?}");
        assert!(noted_clean(&own));
        for n in [0, 199] {
            let key = ReceiptKey { command: command(n), ..key("prj_a", "t1-x") };
            assert_eq!(own.green_receipt(&key, 0).unwrap().map(|r| r.job), Some(format!("job_{n}")));
        }
        drop(own);
        let disk = on_disk(&path);
        assert!((0..240).all(|n| !disk.contains(&digest(n))), "nor once it is closed");

        // A hub rolled back to keeps them plain again: cleaned again.
        let plain = rusqlite::Connection::open(&path).unwrap();
        plain.execute("UPDATE job_receipts SET command = ?1 WHERE job_id = 'job_7'", [plain_digest(&command(7))]).unwrap();
        drop(plain);
        assert!(on_disk(&path).contains(&digest(7)));
        let again = JobOutputStore::open_keyed(&path, &OWN).unwrap();
        assert!(!noted_clean(&again), "no longer noted clean");
        assert_eq!(again.rewrite(), Ok(true));
        assert!(!on_disk(&path).contains(&digest(7)) && noted_clean(&again));
        assert_eq!(again.rewrite(), Ok(false), "once is enough");
    }

    /// FIX-4: a clean-up a reader kept from emptying the log is not noted as
    /// done, though the store opens and its receipts are found; the next
    /// open finishes it.
    #[test]
    fn a_clean_up_that_was_kept_waiting_is_done_at_the_next_open() {
        let dir = Dir::new("waiting");
        let path = dir.0.join("job-output.db");
        let now = crate::job_output::now_ms();
        let command = "curl 'https://h/?_token=first-key-1'";
        let of = ReceiptKey { command: command.into(), ..key("prj_a", "t1-x") };
        let digest = crate::keys::hex(&Sha256::digest(command.as_bytes()));
        let store = JobOutputStore::open(&path).unwrap();
        store.put_receipt(&receipt("job_a", key("prj_a", "t1-x"), 0, now)).unwrap();
        store.writer().execute("UPDATE job_receipts SET command = ?1", [plain_digest(command)]).unwrap();
        drop(store);

        // Reads the file as it was, throughout.
        let reader = rusqlite::Connection::open(&path).unwrap();
        reader.execute_batch("BEGIN").unwrap();
        assert_eq!(reader.query_row("SELECT COUNT(*) FROM job_receipts", [], |row| row.get::<_, i64>(0)).unwrap(), 1);
        let waiting = JobOutputStore::open_keyed(&path, &OWN).unwrap();
        // The store is written and read while the rewrite goes on.
        std::thread::scope(|threads| {
            let rewriting = threads.spawn(|| waiting.rewrite());
            waiting.put_receipt(&receipt("job_b", key("prj_a", "t1-y"), 0, now)).unwrap();
            assert_eq!(waiting.write(&printed("job_b", "done\n")), Ok(true));
            assert_eq!(waiting.receipt("job_b").unwrap().map(|r| r.job).as_deref(), Some("job_b"));
            assert_eq!(rewriting.join().unwrap(), Err("its write-ahead log is still being read".to_owned()));
        });
        assert!(!noted_clean(&waiting));
        assert!(on_disk(&path).contains(&digest), "what the reader still reads is kept");
        assert_eq!(waiting.green_receipt(&of, 0).unwrap().map(|r| r.job).as_deref(), Some("job_a"));
        drop(waiting);
        reader.execute_batch("COMMIT").unwrap();
        drop(reader);

        let done = JobOutputStore::open_keyed(&path, &OWN).unwrap();
        // It was rewritten: only its log was left to empty, which its last
        // connection did as it closed.
        assert!(!noted_clean(&done));
        assert_eq!(done.rewrite(), Ok(false));
        assert!(noted_clean(&done) && !on_disk(&path).contains(&digest));
        assert_eq!(done.receipt("job_b").unwrap().map(|r| r.job).as_deref(), Some("job_b"), "what was written meanwhile is kept");
    }

    /// Without room for it the file is not rewritten, and that is said and
    /// not noted as done; once there is, it is. A write waits for a rewrite
    /// meanwhile, and no longer than any other after.
    #[test]
    fn a_rewrite_without_room_is_left_for_later() {
        let dir = Dir::new("no-room");
        let path = dir.0.join("job-output.db");
        let command = "curl 'https://h/?_token=first-key-1'";
        let digest = crate::keys::hex(&Sha256::digest(command.as_bytes()));
        left_by_an_earlier_hub(&path, command);
        let store = JobOutputStore::open_keyed(&path, &OWN).unwrap();
        let waits = || store.writer().pragma_query_value(None, "busy_timeout", |row| row.get::<_, i64>(0)).unwrap();
        let usual = waits();
        let asked = std::cell::RefCell::new(Vec::new());
        let said = store.rewrite_with(|folder| {
            asked.borrow_mut().push((folder.to_owned(), waits()));
            Some(REWRITE_SPARE_BYTES)
        });
        let why = said.unwrap_err();
        assert!(why.starts_with("its disk has 67 MB free, and rewriting it may take "), "{why}");
        let asked = asked.into_inner();
        assert!(asked.len() == 1 && asked[0].0 == dir.0 && asked[0].1 > 60_000, "{asked:?}");
        assert_eq!((usual, waits()), (5_000, 5_000));
        assert!(!noted_clean(&store) && on_disk(&path).contains(&digest), "left as it was");

        assert_eq!(store.rewrite_with(|_| Some(u64::MAX)), Ok(true));
        assert!(noted_clean(&store) && !on_disk(&path).contains(&digest));
    }

    /// A rewrite that fails gives back what the write-ahead log took, and is
    /// not noted as done; the next one that does not fail is.
    #[test]
    fn a_rewrite_that_fails_empties_the_log_and_is_not_noted() {
        let dir = Dir::new("fails");
        let path = dir.0.join("job-output.db");
        left_by_an_earlier_hub(&path, "curl 'https://h/?_token=first-key-1'");
        // A table SQLite reads and cannot make again, as a rewrite does.
        let odd = rusqlite::Connection::open(&path).unwrap();
        odd.execute_batch("CREATE TABLE odd (a); PRAGMA writable_schema = ON; UPDATE sqlite_schema SET sql = 'CREATE TABLE odd (a CHECK (no_such_function(a)))' WHERE name = 'odd';").unwrap();
        drop(odd);
        let store = JobOutputStore::open_keyed(&path, &OWN).unwrap();
        assert_eq!(store.write(&printed("job_a", &"a line\n".repeat(20_000))), Ok(true));
        assert!(wal_bytes(&path) > 100_000);
        let why = store.rewrite().unwrap_err();
        assert!(why.contains("no_such_function") && !why.contains("write-ahead log"), "{why}");
        assert_eq!(wal_bytes(&path), 0);
        assert!(!noted_clean(&store));

        store.writer().execute_batch("DROP TABLE odd").unwrap();
        assert_eq!(store.rewrite(), Ok(true));
        assert!(noted_clean(&store));
        assert_eq!(store.stands("job_a").unwrap().map(|s| s.total_end), Some(140_000));
    }

    /// A rewrite a stopping hub ends is not noted as done: the next start
    /// does it.
    #[test]
    fn a_rewrite_that_was_stopped_is_done_at_the_next_start() {
        let dir = Dir::new("stopped");
        let path = dir.0.join("job-output.db");
        left_by_an_earlier_hub(&path, "curl 'https://h/?_token=first-key-1'");
        let store = JobOutputStore::open_keyed(&path, &OWN).unwrap();
        // Stopped once it is under way.
        let said = store.rewrite_with(|_| {
            store.stop_rewrite();
            None
        });
        assert_eq!(said, Err("the hub is stopping".to_owned()));
        assert!(!noted_clean(&store));
        drop(store);
        let next = JobOutputStore::open_keyed(&path, &OWN).unwrap();
        assert_eq!(next.rewrite(), Ok(true));
        assert!(noted_clean(&next));
    }

    /// A file that holds nothing an earlier hub kept plain is noted clean as
    /// it is, never rewritten; one that holds it in what was let go of alone,
    /// in the file or in its log, is.
    #[test]
    fn only_a_file_that_may_hold_a_token_is_rewritten() {
        let dir = Dir::new("looked-at");
        let path = dir.0.join("job-output.db");
        let now = crate::job_output::now_ms();
        let of = ReceiptKey { command: "curl 'https://h/?_token=first-key-1'".into(), ..key("prj_a", "t1-x") };
        let store = JobOutputStore::open_keyed(&path, &OWN).unwrap();
        store.put_receipt(&receipt("job_keyed", of, 0, now)).unwrap();
        store.write(&printed("job_keyed", &"test result: ok\n".repeat(2_000))).unwrap();
        let unnoted = |store: &JobOutputStore| store.writer().execute("DELETE FROM job_store_notes", []).unwrap();
        unnoted(&store);
        let untouched = |_: &Path| -> Option<u64> { panic!("no rewrite is begun") };
        assert_eq!(store.rewrite_with(untouched), Ok(false), "read from its log too");
        assert!(noted_clean(&store));
        drop(store);

        // One let go of: no row holds it, and no page is free.
        for (n, left) in [plain_digest("curl 'https://h/?_token=other-key-2'"), "curl -H 'X-Blaxel-Preview-Token: other-key-2' https://h/".to_owned()].into_iter().enumerate() {
            for in_log in [true, false] {
                let store = JobOutputStore::open_keyed(&path, &OWN).unwrap();
                let job = format!("job_gone_{n}");
                store.put_receipt(&receipt(&job, key("prj_a", "t1-x"), 0, now)).unwrap();
                store.writer().execute("UPDATE job_receipts SET command = ?2 WHERE job_id = ?1", params![job, left]).unwrap();
                assert!(store.remove_receipt(&job).unwrap());
                unnoted(&store);
                if !in_log {
                    emptied(&store.writer()).unwrap();
                    assert_eq!(wal_bytes(&path), 0);
                }
                assert_eq!(store.writer().pragma_query_value(None, "freelist_count", |row| row.get::<_, i64>(0)).unwrap(), 0);
                assert!(on_disk(&path).contains(&left), "{left}");
                assert_eq!(store.rewrite(), Ok(true), "{left}, in its log: {in_log}");
                assert!(noted_clean(&store) && !on_disk(&path).contains(&left));
            }
        }
    }

    /// What a page may hold is told where the mark is cut by the page's end
    /// too, and what this hub keeps is not taken for it.
    #[test]
    fn a_page_is_told_by_what_it_holds() {
        let hex = "ab".repeat(32);
        let page = |said: &str| may_hold_one(format!("....{said}").as_bytes());
        for held in [
            format!("curl\0sha256:{hex}auto"),
            format!("curl\0sha256:{}", &hex[..9]),
            "curl\0sha256:".to_owned(),
            "curl\0sha".to_owned(),
            format!("sha256:{hex}auto"),
            "curl 'https://h/?_token=first-key-1' auto".to_owned(),
            "curl -H 'X-Blaxel-Preview-Token: first-key".to_owned(),
            "clone https://bot:pa55word@git.example/r".to_owned(),
        ] {
            assert!(page(&held), "{held:?}");
        }
        let kept = DigestKey::new(&OWN).kept_command("curl 'https://h/?_token=first-key-1'");
        for clean in [format!("{kept}auto"), format!("image: a@sha256:{hex}"), "test result: ok\n\0\0\0".to_owned(), String::new()] {
            assert!(!page(&clean), "{clean:?}");
        }
    }

    /// A store made with the hub's key has nothing to clean.
    #[test]
    fn a_store_made_now_is_noted_clean() {
        let dir = Dir::new("made-now");
        let store = JobOutputStore::open_keyed(&dir.0.join("job-output.db"), &OWN).unwrap();
        assert!(noted_clean(&store));
        assert_eq!(clean(&store.writer(), &DigestKey::new(&OWN)), Ok(0));
        assert!(noted_clean(&store) && !store.rewrite_due());
    }

    /// A command with a link's key in it: the key is never written, the
    /// same command finds its receipt, one with another key does not, nor
    /// does the cut one, as an answer tells it, run again. One an earlier
    /// hub kept whole is cut as the store opens, and found still.
    #[test]
    fn a_command_with_a_links_key_is_kept_without_it_and_never_shared() {
        let dir = Dir::new("keys");
        let path = dir.0.join("job-output.db");
        let store = JobOutputStore::open_keyed(&path, &OWN).unwrap();
        let now = crate::job_output::now_ms();
        let with = |command: &str| ReceiptKey { command: command.into(), ..key("prj_a", "t1-x") };
        let (one, other) = ("curl 'https://h/?_token=first-key-1'", "curl 'https://h/?_token=other-key-2'");
        store.put_receipt(&receipt("job_one", with(one), 0, now)).unwrap();
        let green = |store: &JobOutputStore, command: &str| store.green_receipt(&with(command), 0).unwrap().map(|r| r.job);
        assert_eq!(green(&store, one).as_deref(), Some("job_one"));
        assert_eq!(green(&store, other), None, "another key is another command");
        let kept = store.receipt("job_one").unwrap().unwrap();
        assert!(!kept.key.command.contains("first-key-1"), "{kept:?}");
        assert!(store.reusable(&kept, now).unwrap());
        let said = kept.said(true);
        assert_eq!(said["command"], "curl 'https://h/?_token=[redacted]'");
        assert_eq!(green(&store, said["command"].as_str().unwrap()), None, "the cut command is no run of the whole one");
        assert_eq!(store.find_receipts("prj_a", "t1-x", Some(one), FOUND_MOST).unwrap().len(), 1);
        assert!(store.find_receipts("prj_a", "t1-x", Some(other), FOUND_MOST).unwrap().is_empty());
        assert_eq!(store.digest_key().kept_command(&kept.key.command), kept.key.command, "kept so, it stays so");

        // As an earlier hub kept it.
        store.writer().execute("UPDATE job_receipts SET command = ?1", [one]).unwrap();
        drop(store);
        let again = JobOutputStore::open_keyed(&path, &OWN).unwrap();
        assert_eq!(again.receipt("job_one").unwrap().unwrap(), kept);
        assert_eq!(green(&again, one).as_deref(), Some("job_one"));
        assert_eq!(cut_kept_keys(&again.writer(), &DigestKey::new(&OWN)).unwrap(), 0, "once is enough");
    }

    /// What a run printed last is kept and told without a link's key: as it
    /// is written, and, of one an earlier hub kept whole, as the store
    /// opens. A clean one is not written again.
    #[test]
    fn a_receipts_last_output_holds_no_links_key() {
        let dir = Dir::new("summary-keys");
        let path = dir.0.join("job-output.db");
        let store = JobOutputStore::open_keyed(&path, &OWN).unwrap();
        let now = crate::job_output::now_ms();
        let whole = "GET https://h/?_token=first-key-1&x=1 200\nclone https://bot:pa55word@git.example/r\ntest result: ok\n";
        let cut = "GET https://h/?_token=[redacted]&x=1 200\nclone https://***@git.example/r\ntest result: ok\n";
        let with = |job: &str, tail: &str| Receipt { summary_tail: tail.into(), ..receipt(job, key("prj_a", "t1-x"), 0, now) };
        // Told cut, whatever the receipt in hand holds.
        assert_eq!(with("job_held", whole).said(true)["summary_tail"], cut);
        store.put_receipt(&with("job_new", whole)).unwrap();
        assert_eq!(store.receipt("job_new").unwrap().unwrap().summary_tail, cut);
        // Cut first, then kept to its ceiling.
        store.put_receipt(&with("job_long", &whole.repeat(60))).unwrap();
        let long = store.receipt("job_long").unwrap().unwrap().summary_tail;
        assert!(long.len() <= SUMMARY_TAIL_BYTES && long.ends_with(cut) && !long.contains("first-key"), "{long}");

        // As an earlier hub kept it.
        store.put_receipt(&with("job_old", "ok")).unwrap();
        store.writer().execute("UPDATE job_receipts SET summary_tail = ?1 WHERE job_id = 'job_old'", [whole]).unwrap();
        assert_eq!(cut_kept_keys(&store.writer(), &DigestKey::new(&OWN)).unwrap(), 1, "that one alone");
        store.writer().execute("UPDATE job_receipts SET summary_tail = ?1 WHERE job_id = 'job_old'", [whole]).unwrap();
        drop(store);
        let again = JobOutputStore::open_keyed(&path, &OWN).unwrap();
        assert_eq!(again.receipt("job_old").unwrap().unwrap().summary_tail, cut);
        assert_eq!(cut_kept_keys(&again.writer(), &DigestKey::new(&OWN)).unwrap(), 0, "once is enough");
    }

    /// P1-1: the newest run of a key decides. Green A, then a forced rerun
    /// that goes red (B): A is no longer reused; a timeout counts as red
    /// too; once C passes, C is reused.
    #[test]
    fn a_newer_failure_keeps_an_older_green_run_from_being_reused() {
        let dir = Dir::new("newest");
        let store = JobOutputStore::open(&dir.0.join("job-output.db")).unwrap();
        let now = crate::job_output::now_ms();
        let since = now - pill_proto::sandbox_jobs::RECEIPT_FRESH_MS;
        let k = key("prj_a", "t1-x");
        store.put_receipt(&receipt("job_a", k.clone(), 0, now - 3_000)).unwrap();
        assert_eq!(store.green_receipt(&k, since).unwrap().map(|r| r.job).as_deref(), Some("job_a"));
        store.put_receipt(&receipt("job_b", k.clone(), 1, now - 2_000)).unwrap();
        assert_eq!(store.green_receipt(&k, since).unwrap(), None, "a newer red run on the same key fails closed");
        assert!(!store.reusable(&store.receipt("job_a").unwrap().unwrap(), now).unwrap());
        store.put_receipt(&receipt("job_c", k.clone(), 0, now - 1_000)).unwrap();
        assert_eq!(store.green_receipt(&k, since).unwrap().map(|r| r.job).as_deref(), Some("job_c"));
        store.put_receipt(&receipt("job_d", k.clone(), TIMED_OUT_CODE, now - 500)).unwrap();
        assert_eq!(store.green_receipt(&k, since).unwrap(), None, "a timeout is a failure too");
        // A reuse after it never hides it.
        store.put_receipt(&Receipt { reused_of: Some("job_c".into()), ..receipt("job_e", k.clone(), 0, now - 100) }).unwrap();
        assert_eq!(store.green_receipt(&k, since).unwrap(), None);
    }

    #[test]
    fn receipts_past_a_week_or_the_most_are_let_go() {
        let dir = Dir::new("prune");
        let store = JobOutputStore::open(&dir.0.join("job-output.db")).unwrap();
        let now = crate::job_output::now_ms();
        store.put_receipt(&receipt("job_old", key("prj_a", "t1-x"), 0, now - RECEIPT_KEEP_MS - 1)).unwrap();
        assert_eq!(store.receipt("job_old").unwrap(), None, "kept only a week");
        store.put_receipt(&receipt("job_new", key("prj_a", "t1-x"), 0, now)).unwrap();
        assert_eq!(store.prune_receipts(now).unwrap(), 0);
        assert!(store.receipt("job_new").unwrap().is_some());
        // The summary is kept to its ceiling, on a character boundary.
        let long = format!("é{}", "x".repeat(SUMMARY_TAIL_BYTES * 2));
        store.put_receipt(&Receipt { summary_tail: long, ..receipt("job_long", key("prj_a", "t1-x"), 0, now) }).unwrap();
        assert_eq!(store.receipt("job_long").unwrap().unwrap().summary_tail.len(), SUMMARY_TAIL_BYTES);
        // A store opened again keeps them.
        drop(store);
        let again = JobOutputStore::open(&dir.0.join("job-output.db")).unwrap();
        assert!(again.receipt("job_new").unwrap().is_some());
    }

    /// P0-B.1: a receipt keeps where in Git its own job was packed from,
    /// read back and said by `job.find_verified`; two commits of one tree
    /// are one key, the reuse keeping its own commit and naming its source;
    /// one from no Git says nothing of it.
    #[test]
    fn a_receipt_keeps_its_own_git_provenance_outside_its_key() {
        let dir = Dir::new("git");
        let store = JobOutputStore::open(&dir.0.join("job-output.db")).unwrap();
        let now = crate::job_output::now_ms();
        let since = now - pill_proto::sandbox_jobs::RECEIPT_FRESH_MS;
        let k = key("prj_a", "t1-x");
        let commit_a = PackGit { head: Some("a".repeat(40)), tree: Some("e".repeat(40)), dirty: false, dirty_paths: Vec::new() };
        let commit_b = PackGit { head: Some("b".repeat(40)), tree: Some("e".repeat(40)), dirty: false, dirty_paths: Vec::new() };
        store.put_receipt(&Receipt { git: Some(commit_a.clone()), ..receipt("job_a", k.clone(), 0, now - 1_000) }).unwrap();
        let found = store.green_receipt(&k, since).unwrap().unwrap();
        assert_eq!((found.job.as_str(), found.git.as_ref()), ("job_a", Some(&commit_a)), "commit B's run of one tree finds commit A's");
        store.put_receipt(&Receipt { reused_of: Some("job_a".into()), git: Some(commit_b.clone()), ..receipt("job_b", k.clone(), 0, now - 500) }).unwrap();
        assert_eq!(store.receipt("job_a").unwrap().unwrap().git, Some(commit_a.clone()), "the source keeps its own");
        let reuse = store.receipt("job_b").unwrap().unwrap();
        let said = reuse.said(false);
        assert_eq!(
            (said["status"].as_str(), said["reused_job_id"].as_str(), said["git_head"].as_str(), said["git_tree"].as_str(), said["git_dirty"].as_bool()),
            (Some("reused_verified"), Some("job_a"), Some("b".repeat(40).as_str()), Some("e".repeat(40).as_str()), Some(false))
        );
        let source = store.receipt("job_a").unwrap().unwrap().said(true);
        assert_eq!(source["git_head"], "a".repeat(40));
        // An unborn HEAD says only whether it was dirty, and why; no Git,
        // nothing.
        let why = vec!["?? verify-src/".to_owned(), " M src/lib.rs".to_owned()];
        store.put_receipt(&Receipt { git: Some(PackGit { head: None, tree: None, dirty: true, dirty_paths: why.clone() }), ..receipt("job_unborn", key("prj_a", "t1-y"), 0, now) }).unwrap();
        assert_eq!(store.receipt("job_unborn").unwrap().unwrap().git.unwrap().dirty_paths, why);
        let unborn = store.receipt("job_unborn").unwrap().unwrap().said(true);
        assert!(unborn.get("git_head").is_none() && unborn.get("git_tree").is_none(), "{unborn}");
        assert_eq!((&unborn["git_dirty"], &unborn["git_dirty_paths"]), (&serde_json::json!(true), &serde_json::json!(why)));
        assert!(reuse.said(false).get("git_dirty_paths").is_none(), "a clean one says no paths");
        store.put_receipt(&receipt("job_plain", key("prj_a", "t1-z"), 0, now)).unwrap();
        let plain = store.receipt("job_plain").unwrap().unwrap();
        assert_eq!(plain.git, None);
        let said = plain.said(true);
        assert!(["git_head", "git_tree", "git_dirty", "git_dirty_paths"].iter().all(|k| said.get(k).is_none()), "{said}");
        // Found by tree, each with its own.
        let found: Vec<(String, Option<String>)> = store.find_receipts("prj_a", "t1-x", None, FOUND_MOST).unwrap().into_iter().map(|r| (r.job, r.git.and_then(|g| g.head))).collect();
        assert_eq!(found, [("job_b".to_owned(), Some("b".repeat(40))), ("job_a".to_owned(), Some("a".repeat(40)))]);
    }

    #[test]
    fn ago_reads_as_a_person_says_it() {
        assert_eq!(ago(61_000, 0), "1m");
        assert_eq!(ago(5_000, 0), "5s");
        assert_eq!(ago(3_600_000 * 2 + 60_000 * 5, 0), "2h05m");
        assert_eq!(ago(0, 10), "0s");
    }
}
