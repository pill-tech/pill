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
//!   path, its kind, its permission bits, a link's target and each file's
//!   own SHA-256, and nothing else. Any change to what the sandbox gets
//!   (a file edited, added, removed, made executable, a commit moved) is
//!   another tree, so a receipt never stands for code it did not run.
//!   Modification times and owners are left out on purpose: two checkouts
//!   of one commit (two worktrees, a reviewer's and a workhorse's) are
//!   the same tree.
//! - `command`: [`pill_proto::sandbox_jobs::normalized_command`], kept as
//!   [`kept_command`]: one holding a link's key or an address's user part
//!   is kept with it cut and told apart by a digest of the whole, so no key
//!   is written here and two commands that differ only in one never share
//!   a receipt.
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

use std::io::Read;
use std::path::Path;

use pill_proto::sandbox_jobs::PackGit;
use rusqlite::{params, OptionalExtension, Row};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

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
/// [`kept_command`]: a character no job's command may hold (`job.start`
/// refuses it), so no command anyone runs, the cut one copied from an
/// answer included, is ever kept as another's.
const DIGEST_MARK: &str = "\0sha256:";

/// `command` as a receipt keeps and finds it: as it is, unless it holds a
/// link's key or an address's user part
/// ([`pill_proto::link_tokens::redact`]), then with those cut and the whole
/// command's SHA-256 after [`DIGEST_MARK`]. One already kept so stays so.
pub fn kept_command(command: &str) -> String {
    if command.contains(DIGEST_MARK) {
        return command.to_owned();
    }
    let said = pill_proto::link_tokens::redact(command);
    if said == command {
        return said;
    }
    format!("{said}{DIGEST_MARK}{}", crate::keys::hex(&Sha256::digest(command.as_bytes())))
}

/// A run's last output as a receipt keeps it: every link's key and address's
/// user part cut ([`pill_proto::link_tokens::redact`]), then at most
/// [`SUMMARY_TAIL_BYTES`].
fn kept_summary(tail: &str) -> String {
    pill_proto::tail_on_char(&pill_proto::link_tokens::redact(tail), SUMMARY_TAIL_BYTES).to_owned()
}

/// Keeps again, as [`kept_command`] and [`kept_summary`] have them, every
/// command and last output an earlier hub kept whole with a key in it. How
/// many receipts; none once done.
pub(crate) fn cut_kept_keys(conn: &rusqlite::Connection) -> rusqlite::Result<usize> {
    let whole: Vec<(String, String, String)> = conn
        .prepare("SELECT job_id, command, summary_tail FROM job_receipts")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut cut = 0;
    for (job, command, summary) in whole {
        let (kept, said) = (kept_command(&command), kept_summary(&summary));
        if kept != command || said != summary {
            cut += conn.execute("UPDATE job_receipts SET command = ?2, summary_tail = ?3 WHERE job_id = ?1", params![job, kept, said])?;
        }
    }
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
            "command": self.key.command.split(DIGEST_MARK).next().unwrap_or_default(),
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

/// The content fingerprint of a gzipped tar at `archive`: see
/// [`tree_fingerprint_of`].
pub fn tree_fingerprint(archive: &Path) -> Result<String, String> {
    let file = std::fs::File::open(archive).map_err(|e| format!("{}: {e}", archive.display()))?;
    tree_fingerprint_of(flate2::read::GzDecoder::new(std::io::BufReader::new(file)))
}

/// The fingerprint of the tree a tar (already unzipped) unpacks into:
/// each entry's path (its leading `./` gone), its kind, its permission
/// bits, a link's target and a file's SHA-256, sorted by path, hashed
/// with each part's length before it. A path the tar holds twice is the
/// last one, as unpacking leaves it. Modification times, owners and
/// headers' own metadata (pax records, GNU long names: their meaning is in
/// the path) are left out. `t1-` and 64 hex digits.
pub fn tree_fingerprint_of(reader: impl Read) -> Result<String, String> {
    use tar::EntryType;
    let fail = |e: std::io::Error| format!("the folder's archive could not be read: {e}");
    let mut archive = tar::Archive::new(reader);
    let mut entries: std::collections::BTreeMap<Vec<u8>, Vec<u8>> = std::collections::BTreeMap::new();
    let mut buf = vec![0u8; 64 * 1024];
    for entry in archive.entries().map_err(fail)? {
        let mut entry = entry.map_err(fail)?;
        let kind = entry.header().entry_type();
        let mode = entry.header().mode().map_err(fail)? & 0o7777;
        let raw = entry.path_bytes().into_owned();
        let mut path: &[u8] = &raw;
        while let Some(rest) = path.strip_prefix(b"./") {
            path = rest;
        }
        let path = path.strip_suffix(b"/").unwrap_or(path).to_vec();
        if path.is_empty() || path == b"." {
            continue;
        }
        let mut record: Vec<u8> = Vec::new();
        match kind {
            EntryType::Regular | EntryType::Continuous | EntryType::GNUSparse => {
                record.push(b'f');
                record.extend_from_slice(&mode.to_le_bytes());
                let mut hash = Sha256::new();
                loop {
                    let n = entry.read(&mut buf).map_err(fail)?;
                    if n == 0 {
                        break;
                    }
                    hash.update(&buf[..n]);
                }
                record.extend_from_slice(&hash.finalize());
            }
            EntryType::Symlink | EntryType::Link => {
                record.push(if kind == EntryType::Symlink { b'l' } else { b'h' });
                let target = entry.link_name_bytes().map(|t| t.into_owned()).unwrap_or_default();
                record.extend_from_slice(&(target.len() as u64).to_le_bytes());
                record.extend_from_slice(&target);
            }
            EntryType::Directory => {
                record.push(b'd');
                record.extend_from_slice(&mode.to_le_bytes());
            }
            // Read by `entries` into the entry they name; never one here.
            EntryType::XGlobalHeader | EntryType::XHeader | EntryType::GNULongName | EntryType::GNULongLink => continue,
            other => {
                record.push(b'o');
                record.push(other.as_byte());
                record.extend_from_slice(&mode.to_le_bytes());
            }
        }
        entries.insert(path, record);
    }
    let mut hash = Sha256::new();
    hash.update(b"pill-tree-v1\0");
    for (path, record) in &entries {
        hash.update((path.len() as u64).to_le_bytes());
        hash.update(path);
        hash.update((record.len() as u64).to_le_bytes());
        hash.update(record);
    }
    Ok(format!("t1-{}", crate::keys::hex(&hash.finalize())))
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
                kept_command(&receipt.key.command),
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

    fn prune_receipts_on(conn: &rusqlite::Connection, now: i64) -> rusqlite::Result<usize> {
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
                params![key.scope, key.tree, kept_command(&key.command), key.env, since],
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
        let rows = stmt.query_map(params![scope, tree, command.map(kept_command), most as i64], Receipt::from_row).map_err(|e| e.to_string())?;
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

    /// A command with a link's key in it: the key is never written, the
    /// same command finds its receipt, one with another key does not, nor
    /// does the cut one, as an answer tells it, run again. One an earlier
    /// hub kept whole is cut as the store opens, and found still.
    #[test]
    fn a_command_with_a_links_key_is_kept_without_it_and_never_shared() {
        let dir = Dir::new("keys");
        let path = dir.0.join("job-output.db");
        let store = JobOutputStore::open(&path).unwrap();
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
        assert_eq!(kept_command(&kept.key.command), kept.key.command, "kept so, it stays so");
        assert_eq!(kept_command("cargo test --locked"), "cargo test --locked");

        // As an earlier hub kept it.
        store.writer().execute("UPDATE job_receipts SET command = ?1", [one]).unwrap();
        drop(store);
        let again = JobOutputStore::open(&path).unwrap();
        assert_eq!(again.receipt("job_one").unwrap().unwrap(), kept);
        assert_eq!(green(&again, one).as_deref(), Some("job_one"));
        assert_eq!(cut_kept_keys(&again.writer()).unwrap(), 0, "once is enough");
    }

    /// What a run printed last is kept and told without a link's key: as it
    /// is written, and, of one an earlier hub kept whole, as the store
    /// opens. A clean one is not written again.
    #[test]
    fn a_receipts_last_output_holds_no_links_key() {
        let dir = Dir::new("summary-keys");
        let path = dir.0.join("job-output.db");
        let store = JobOutputStore::open(&path).unwrap();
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
        assert_eq!(cut_kept_keys(&store.writer()).unwrap(), 1, "that one alone");
        store.writer().execute("UPDATE job_receipts SET summary_tail = ?1 WHERE job_id = 'job_old'", [whole]).unwrap();
        drop(store);
        let again = JobOutputStore::open(&path).unwrap();
        assert_eq!(again.receipt("job_old").unwrap().unwrap().summary_tail, cut);
        assert_eq!(cut_kept_keys(&again.writer()).unwrap(), 0, "once is enough");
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
