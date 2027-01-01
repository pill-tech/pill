//! What was let go of `keys.db` for good, until no copy of it is left: the
//! file's own free pages and journal, and the copies the hub's updates keep
//! in `<data>/backups`.
//!
//! Each secret deleted, and each value let go as its source is fetched live,
//! is noted by name and version in the write that lets it go. A sweep
//! ([`Keys::gone_swept`]) then takes those rows, and no others, out of every
//! copy. A copy is never replaced by the live file here: a rollback that went
//! wrong, or a `keys.db` that was lost, may have left it the only one there is
//! with the rest of the secrets in it, and the hub it is kept for may know an
//! older file alone.

use std::io;
use std::path::Path;
use std::sync::PoisonError;

use pill_proto::vault::SyncState;
use pill_proto::Millis;
use rusqlite::{params, Connection, OpenFlags, OptionalExtension};

use super::vault_lock::folder_of;
use super::{sealed_of, synced, Keys};

/// How long what the hub kept for itself alone (a sandbox's key, a sign-in
/// under way) waits for a sweep nobody asked for: these come and go all day,
/// and each sweep writes every copy anew.
const HUBS_OWN_AFTER_MS: Millis = 60 * 60 * 1000;
/// The longest a sweep is put off after ones that failed.
const AGAIN_MOST_MS: Millis = 60 * 60 * 1000;

/// A secret let go: no copy is to hold it at `version`, or an earlier one.
struct Gone {
    name: String,
    version: i64,
    /// Kept by the hub for itself, not by the owner.
    hubs: bool,
    /// Nothing of it is left in the live file.
    scrubbed: bool,
    /// When it was last let go. 0 where that is not known, or only a write
    /// that was refused is to go.
    at: Millis,
    /// When it was first noted, of what is still to do.
    since: Millis,
}

fn failed(err: rusqlite::Error) -> String {
    format!("keys.db: {err}")
}

fn has_table(conn: &Connection, table: &str) -> rusqlite::Result<bool> {
    conn.prepare("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1")?.exists([table])
}

/// The table, made in `Keys::make_schema`'s one transaction. As it is first
/// made, every secret deleted before is noted too: its last version is kept,
/// and it is not.
pub(super) fn make_schema(conn: &Connection) -> rusqlite::Result<()> {
    if has_table(conn, "secret_gone")? {
        return Ok(());
    }
    conn.execute_batch(
        "CREATE TABLE secret_gone (\
            name TEXT PRIMARY KEY, version INTEGER NOT NULL, hubs INTEGER NOT NULL,\
            scrubbed INTEGER NOT NULL DEFAULT 0, at INTEGER NOT NULL, since INTEGER NOT NULL);\
         INSERT INTO secret_gone (name, version, hubs, at, since) \
            SELECT name, last, 0, 0, 0 FROM secret_version WHERE name NOT IN (SELECT name FROM secret);",
    )
}

/// Notes that `name` is let go at `version`, in the transaction that does it,
/// before what says whose it is goes.
pub(super) fn note(conn: &Connection, name: &str, version: i64) -> Result<(), String> {
    noted(conn, name, version, crate::now_ms())
}

/// Notes that a new secret under `name` was refused, in the transaction that
/// undoes it: what was written of it is to go from the file's free pages and
/// journal, and from those of a copy made meanwhile. No copy has it as a
/// secret, and one that has another under the name keeps it.
pub(super) fn note_refused(conn: &Connection, name: &str) -> Result<(), String> {
    noted(conn, name, 0, 0)
}

fn noted(conn: &Connection, name: &str, version: i64, at: Millis) -> Result<(), String> {
    let hubs = crate::way_in::hub_reserved_name(name) || conn.query_row("SELECT 1 FROM hub_secret WHERE name = ?1", [name], |_| Ok(())).optional().map_err(failed)?.is_some();
    conn.execute(
        "INSERT INTO secret_gone (name, version, hubs, at, since) VALUES (?1, ?2, ?3, ?4, ?5) \
         ON CONFLICT(name) DO UPDATE SET version = max(version, excluded.version), hubs = min(hubs, excluded.hubs), scrubbed = 0, at = max(at, excluded.at)",
        params![name, version, i64::from(hubs), at, crate::now_ms()],
    )
    .map(drop)
    .map_err(failed)
}

fn all_gone(conn: &Connection) -> Result<Vec<Gone>, String> {
    let mut stmt = conn.prepare("SELECT name, version, hubs, scrubbed, at, since FROM secret_gone ORDER BY name").map_err(failed)?;
    let rows = stmt.query_map([], |row| Ok(Gone { name: row.get(0)?, version: row.get(1)?, hubs: row.get(2)?, scrubbed: row.get(3)?, at: row.get(4)?, since: row.get(5)? })).map_err(failed)?;
    rows.collect::<Result<_, _>>().map_err(failed)
}

/// Writes `copy`, a `keys.db` of any version with its log beside it, to
/// `fresh` without what is `gone`: one whole file, with no free pages.
///
/// `left_at`: when a rollback put the copy aside, if one did. It was written
/// to by the version that failed, which counted on from the versions the file
/// put back has: all it holds under a name let go since is older than that,
/// whatever its version.
fn without(copy: &Path, fresh: &Path, gone: &[Gone], left_at: Option<Millis>) -> rusqlite::Result<()> {
    // SQLite takes the name of the file to write as text: one mangled to fit
    // would be another file, open to all.
    let into = fresh.to_str().ok_or_else(|| rusqlite::Error::InvalidPath(fresh.to_path_buf()))?;
    let mut conn = Connection::open_with_flags(copy, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
    let tx = conn.transaction()?;
    // One from before a table was there has none of it to lose.
    let mut beside = Vec::new();
    for table in ["secret_meta", "hub_secret", "vault_sync_queue"] {
        if has_table(&tx, table)? {
            beside.push(table);
        }
    }
    let (kept, history) = (has_table(&tx, "secret")?, has_table(&tx, "secret_history")?);
    for Gone { name, version, at, .. } in gone {
        let upto = if left_at.is_some_and(|left| left < *at) { i64::MAX } else { *version };
        if history {
            tx.execute("DELETE FROM secret_history WHERE name = ?1 AND version <= ?2", params![name, upto])?;
        }
        // One kept again under the name since is another, and stays.
        if kept && tx.execute("DELETE FROM secret WHERE name = ?1 AND version <= ?2", params![name, upto])? > 0 {
            for table in &beside {
                tx.execute(&format!("DELETE FROM {table} WHERE name = ?1"), [name])?;
            }
        }
    }
    tx.commit()?;
    conn.execute("VACUUM INTO ?1", [into]).map(drop)
}

/// When a rollback put the folder `dir` of `<data>/backups` aside; None where
/// it is another kind, or does not say.
fn left_at(dir: &Path) -> Option<Millis> {
    pill_watchdog::failed_at(dir.file_name()?.to_str()?).filter(|at| *at > 0)
}

impl Keys {
    /// Notes the value of `name`, about to be written over by the marker of an
    /// item fetched live, as let go; not where it is that marker already. One
    /// the Vault password locks does not say what it is: it is taken for a
    /// value unless its source is known to keep none but what it owes.
    pub(super) fn note_value_gone(&self, conn: &Connection, name: &str, source: &str) -> Result<(), String> {
        let row = conn
            .query_row(
                "SELECT s.value, s.version, s.vault_sealed, m.sync_state FROM secret s LEFT JOIN secret_meta m ON m.name = s.name WHERE s.name = ?1",
                [name],
                |row| Ok((sealed_of(row.get_ref(0)?, &format!("secret `{name}`")), row.get::<_, i64>(1)?, row.get::<_, bool>(2)?, row.get::<_, Option<String>>(3)?)),
            )
            .optional()
            .map_err(failed)?;
        let Some((sealed, version, locked, state)) = row else { return Ok(()) };
        let marker = if locked {
            let owes = [SyncState::Pending, SyncState::Failed, SyncState::Conflict].iter().any(|owed| state.as_deref() == Some(owed.as_str()));
            !owes && synced::noted_holding_none(conn, source)?
        } else {
            sealed.and_then(|sealed| self.opened(&sealed, name, version as u64, None)).is_ok_and(|text| crate::vault::is_jit(&text))
        };
        if marker {
            return Ok(());
        }
        note(conn, name, version)
    }

    /// Has no copy of `keys.db` hold what was let go of it: neither its own
    /// free pages and journal, nor a copy in `<data>/backups`. Whether there
    /// was anything to do. What could not be done stays noted, and is done by
    /// a later one. Blocking; the file itself is held only to be scrubbed.
    ///
    /// `asked`: for what was let go just now, at once. Else (each minute's
    /// look) not while one that failed is backed off from, nor for the hub's
    /// own alone until it has waited [`HUBS_OWN_AFTER_MS`].
    pub(crate) fn gone_swept(&self, asked: bool, now: Millis) -> Result<bool, String> {
        // One at a time; one that waited here finds what is left to do.
        let mut backoff = self.sweeping.lock().unwrap_or_else(PoisonError::into_inner);
        let (tries, next) = *backoff;
        // A clock set back never puts it off for longer than that.
        if !asked && next > now && next - now <= AGAIN_MOST_MS {
            return Ok(false);
        }
        let done = self.sweep_gone(asked);
        *backoff = match &done {
            Ok(_) => (0, 0),
            Err(_) => (tries.saturating_add(1), now + (60_000 << tries.min(10)).min(AGAIN_MOST_MS)),
        };
        done
    }

    fn sweep_gone(&self, asked: bool) -> Result<bool, String> {
        let (gone, scrubbed, data) = {
            let conn = self.conn_to_write()?;
            let gone = all_gone(&conn)?;
            let wall = crate::now_ms();
            if !gone.iter().any(|one| asked || !one.hubs || one.since > wall || wall - one.since >= HUBS_OWN_AFTER_MS) {
                return Ok(false);
            }
            let scrubbed = gone.iter().all(|one| one.scrubbed) || self.scrubbed_on(&conn);
            (gone, scrubbed, folder_of(&conn).map(Path::to_path_buf))
        };
        if let Some(data) = data {
            pill_watchdog::rewrite_key_backups(&data, |dir, copy, fresh| without(copy, fresh, &gone, left_at(dir)).map_err(io::Error::other)).map_err(|err| err.to_string())?;
        }
        if !scrubbed {
            return Err("keys.db could not be written anew, or is read by another program".into());
        }
        let mut conn = self.conn_to_write()?;
        let tx = conn.transaction().map_err(failed)?;
        for Gone { name, version, .. } in &gone {
            // One let go again meanwhile is still to do.
            tx.execute("DELETE FROM secret_gone WHERE name = ?1 AND version = ?2 AND scrubbed = 1", params![name, version]).map_err(failed)?;
        }
        tx.commit().map_err(failed)?;
        Ok(true)
    }

    /// The names still noted as let go.
    #[cfg(test)]
    pub(crate) fn gone_names(&self) -> Vec<String> {
        all_gone(&self.file()).unwrap().into_iter().map(|one| one.name).collect()
    }
}

/// Notes in the live file that nothing of what was let go is left in it.
pub(super) fn note_scrubbed(conn: &Connection) {
    if let Err(err) = conn.execute("UPDATE secret_gone SET scrubbed = 1 WHERE scrubbed = 0", []) {
        eprintln!("pill-hub: that keys.db was written anew was not noted, and it is done again: {err}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::synced::Provenance;
    use crate::keys::vault_lock::LockRow;
    use crate::keys::{Kek, Typed};
    use crate::vault_unlock::TypedIn;
    use std::path::PathBuf;

    const NOW: Millis = 1_900_000_000_000;
    const MARKER: &str = r#"{"kind":"jit"}"#;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pill-hub-let-go-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn opened(dir: &Path) -> Keys {
        Keys::open_with_key(&dir.join("keys.db"), &dir.join("local.key"), Kek::from_hex(&"01".repeat(32)).unwrap()).unwrap()
    }

    fn put(keys: &Keys, name: &str, value: &str) -> Vec<u8> {
        keys.put_secret(name, &format!("{value}-{}", "x".repeat(200)), 1).unwrap();
        keys.sealed_row(name).unwrap()
    }

    /// How many files under `dir` hold `seal`.
    fn holding(dir: &Path, seal: &[u8]) -> usize {
        std::fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|entry| {
                let path = entry.path();
                if path.is_dir() {
                    return holding(&path, seal);
                }
                usize::from(std::fs::read(path).unwrap().windows(48).any(|w| w == &seal[..48]))
            })
            .sum()
    }

    /// Deleted, a secret is left nowhere: not in the live file, nor in any
    /// copy. Each copy keeps the rest as it had it, and is put back so.
    #[test]
    fn a_secret_deleted_is_left_in_no_copy() {
        let dir = scratch("deleted");
        let keys = opened(&dir);
        let (gone, by_version) = (put(&keys, "GONE", "one"), put(&keys, "TOO", "two"));
        put(&keys, "KEPT", "before");
        let snap = pill_watchdog::snapshot(&dir, "0.2.0").unwrap();
        let left = dir.join("backups/failed-0.1.0-7");
        std::fs::create_dir_all(&left).unwrap();
        for name in ["keys.db", "keys.db-wal"] {
            let _ = std::fs::copy(snap.join(name), left.join(name));
        }
        let kept_now = put(&keys, "KEPT", "after");
        assert!(holding(&dir, &gone) >= 3 && holding(&dir, &by_version) >= 3, "the premise");
        assert!(!keys.gone_swept(true, NOW).unwrap(), "nothing let go: nothing to do");

        assert!(keys.drop_secret("GONE").unwrap());
        assert!(keys.drop_secret_if("TOO", 1).unwrap());
        assert!(keys.gone_swept(false, NOW).unwrap());
        assert_eq!((holding(&dir, &gone), holding(&dir, &by_version)), (0, 0));
        assert_eq!(holding(&dir.join("backups"), &kept_now), 0, "never given what is kept now");
        assert!(keys.gone_names().is_empty() && !keys.gone_swept(true, NOW).unwrap(), "once");

        drop(keys);
        pill_watchdog::restore(&dir, &snap, "0.2.0").unwrap();
        let keys = opened(&dir);
        assert!(keys.secret("GONE").is_none() && keys.secret("TOO").is_none());
        assert!(keys.secret("KEPT").unwrap().0.starts_with("before"), "as the copy had it");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// An earlier version of an agent's secret goes from the copies with it;
    /// one kept again under the name since stays in a copy made since.
    #[test]
    fn earlier_versions_go_and_a_later_secret_of_the_name_stays() {
        let dir = scratch("versions");
        let keys = opened(&dir);
        let first = put(&keys, "A", "first");
        keys.file().execute("UPDATE secret_meta SET origin = 'agent' WHERE name = 'A'", []).unwrap();
        let second = put(&keys, "A", "second");
        pill_watchdog::snapshot(&dir, "0.2.0").unwrap();
        keys.drop_secret("A").unwrap();
        let third = put(&keys, "A", "third");
        let since = pill_watchdog::snapshot(&dir, "0.3.0").unwrap();
        assert!(holding(&dir.join("backups"), &first) >= 1 && holding(&dir.join("backups"), &second) >= 1, "the premise");
        assert!(keys.gone_swept(true, NOW).unwrap());
        assert_eq!((holding(&dir, &first), holding(&dir, &second)), (0, 0));
        assert_eq!((holding(&dir, &third), holding(&since, &third)), (2, 1));
        assert!(keys.secret("A").unwrap().0.starts_with("third"));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The live `keys.db` lost, a new one is made: what is let go of it takes
    /// nothing else from the copy, which alone has the rest.
    #[test]
    fn a_copy_that_alone_has_the_secrets_keeps_them() {
        let dir = scratch("lost");
        let keys = opened(&dir);
        let only = put(&keys, "ONLY", "here");
        let snap = pill_watchdog::snapshot(&dir, "0.2.0").unwrap();
        drop(keys);
        for name in ["keys.db", "keys.db-wal", "keys.db-shm"] {
            let _ = std::fs::remove_file(dir.join(name));
        }
        let keys = opened(&dir);
        assert!(keys.gone_names().is_empty());
        put(&keys, "OTHER", "new");
        keys.drop_secret("OTHER").unwrap();
        assert!(keys.gone_swept(true, NOW).unwrap());
        assert_eq!(holding(&snap, &only), 1);
        drop(keys);
        pill_watchdog::restore(&dir, &snap, "0.2.0").unwrap();
        assert!(opened(&dir).secret("ONLY").is_some());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// What a hub from before this deleted goes from the copies too, those of
    /// an older file among them, which gain nothing.
    #[test]
    fn what_was_deleted_before_goes_from_an_older_copy_too() {
        let dir = scratch("older");
        let keys = opened(&dir);
        let gone = put(&keys, "GONE", "one");
        put(&keys, "KEPT", "two");
        keys.file().execute_batch("DROP TABLE secret_gone; DROP TABLE secret_history; DROP TABLE vault_sync_queue; DROP TABLE hub_secret;").unwrap();
        drop(keys);
        let snap = pill_watchdog::snapshot(&dir, "0.2.0").unwrap();
        let older = Connection::open(dir.join("keys.db")).unwrap();
        older.execute_batch("DELETE FROM secret WHERE name = 'GONE'; DELETE FROM secret_meta WHERE name = 'GONE';").unwrap();
        drop(older);
        let keys = opened(&dir);
        assert_eq!(keys.gone_names(), ["GONE"]);
        assert!(keys.gone_swept(false, NOW).unwrap());
        assert_eq!(holding(&dir, &gone), 0);
        let copy = Connection::open(snap.join("keys.db")).unwrap();
        assert!(!has_table(&copy, "secret_gone").unwrap() && !has_table(&copy, "secret_history").unwrap());
        assert_eq!(copy.query_row("SELECT group_concat(name) FROM secret", [], |row| row.get::<_, String>(0)).unwrap(), "KEPT");
        drop((keys, copy));
        assert!(opened(&dir).gone_names().is_empty(), "noted once");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A copy that cannot be read, or another program reading the live file,
    /// leaves it owed: the rest is done, and it is tried again later, or at
    /// once where asked.
    #[test]
    fn what_could_not_be_done_is_done_later() {
        let dir = scratch("owed");
        let keys = opened(&dir);
        let gone = put(&keys, "GONE", "one");
        let (whole, broken) = (pill_watchdog::snapshot(&dir, "0.2.0").unwrap(), pill_watchdog::snapshot(&dir, "0.3.0").unwrap());
        std::fs::write(broken.join("keys.db"), "no database at all, ".repeat(99)).unwrap();
        // Its log alone would give the whole of it back.
        let _ = std::fs::remove_file(broken.join("keys.db-wal"));
        keys.drop_secret("GONE").unwrap();
        let why = keys.gone_swept(false, NOW).unwrap_err();
        assert!(why.contains("pre-0.3.0"), "{why}");
        assert_eq!((holding(&whole, &gone), keys.gone_names()), (0, vec!["GONE".to_owned()]));
        std::fs::remove_dir_all(&broken).unwrap();
        assert!(!keys.gone_swept(false, NOW + 59_000).unwrap(), "backed off from");
        assert!(keys.gone_swept(false, NOW + 60_000).unwrap() && keys.gone_names().is_empty());

        let held = put(&keys, "HELD", "two");
        keys.file().busy_timeout(std::time::Duration::ZERO).unwrap();
        let other = Connection::open(dir.join("keys.db")).unwrap();
        other.execute_batch("BEGIN; SELECT count(*) FROM secret;").unwrap();
        keys.drop_secret("HELD").unwrap();
        keys.gone_swept(true, NOW).unwrap_err();
        assert!(holding(&dir, &held) > 0 && keys.gone_names() == ["HELD"]);
        other.execute_batch("COMMIT").unwrap();
        assert!(keys.gone_swept(true, NOW).unwrap(), "asked for, at once");
        assert_eq!(holding(&dir, &held), 0);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// What a failed update wrote under a name goes from what its rollback
    /// put aside once the name is let go, though its version is later than the
    /// one put back. One put aside since the name was let go keeps its own.
    #[test]
    fn what_a_failed_update_wrote_goes_with_the_secret_it_was_of() {
        let dir = scratch("rolled-back");
        let keys = opened(&dir);
        put(&keys, "ROTATED", "before");
        put(&keys, "KEPT", "before");
        let snap = pill_watchdog::snapshot(&dir, "0.2.0").unwrap();
        keys.file().execute("UPDATE secret_meta SET origin = 'agent'", []).unwrap();
        let (earlier, rotated, kept) = (put(&keys, "ROTATED", "two"), put(&keys, "ROTATED", "three"), put(&keys, "KEPT", "two"));
        drop(keys);
        let aside = pill_watchdog::restore(&dir, &snap, "0.2.0").unwrap();
        // As a rollback to come leaves it, by its name.
        let later = dir.join("backups/failed-0.3.0-99000000000000");
        std::fs::create_dir_all(&later).unwrap();
        for name in ["keys.db", "keys.db-wal"] {
            let _ = std::fs::copy(aside.join(name), later.join(name));
        }
        let keys = opened(&dir);
        assert!(keys.secret("ROTATED").unwrap().1 == 1 && holding(&aside, &rotated) > 0 && holding(&aside, &earlier) > 0, "the premise");
        std::thread::sleep(std::time::Duration::from_millis(2));
        assert!(keys.drop_secret("ROTATED").unwrap());
        assert!(keys.gone_swept(true, NOW).unwrap() && keys.gone_names().is_empty());
        assert_eq!((holding(&aside, &rotated), holding(&aside, &earlier), holding(&aside, &kept)), (0, 0, 1));
        assert_eq!(holding(&later, &rotated), 1, "older than the let-go by its version alone");

        // Noted with no time, it goes by its version alone.
        keys.file().execute("INSERT INTO secret_gone (name, version, hubs, at, since) VALUES ('KEPT', 1, 0, 0, 0)", []).unwrap();
        assert!(keys.gone_swept(true, NOW).unwrap());
        assert_eq!(holding(&aside, &kept), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The hub stopped with a copy's log gone and the copy written anew not
    /// yet in its place: a secret only that log held is put back by a rollback
    /// and kept by the next sweep, and the one deleted comes back with neither.
    #[test]
    fn a_secret_only_in_a_copys_log_outlives_a_sweep_cut_short() {
        for rollback in [true, false] {
            let dir = scratch(if rollback { "cut-rollback" } else { "cut-sweep" });
            let keys = opened(&dir);
            let gone = put(&keys, "GONE", "one");
            keys.file().execute_batch("PRAGMA wal_checkpoint(TRUNCATE); PRAGMA wal_autocheckpoint = 0;").unwrap();
            let logged = put(&keys, "LOGGED", "two");
            let snap = pill_watchdog::snapshot(&dir, "0.2.0").unwrap();
            let has = |name: &str, seal: &[u8]| std::fs::read(snap.join(name)).unwrap().windows(48).any(|w| w == &seal[..48]);
            assert!(!has("keys.db", &logged) && has("keys.db-wal", &logged) && has("keys.db", &gone), "the premise");
            keys.drop_secret("GONE").unwrap();

            // As it stops: whole beside the one it is made from, whose log is
            // gone and unlisted.
            let (work, all) = (dir.join("work"), all_gone(&keys.file()).unwrap());
            std::fs::create_dir(&work).unwrap();
            for name in ["keys.db", "keys.db-wal"] {
                std::fs::copy(snap.join(name), work.join(name)).unwrap();
            }
            std::fs::write(snap.join(".keys.db.ready"), "").unwrap();
            without(&work.join("keys.db"), &snap.join(".keys.db.ready"), &all, None).unwrap();
            let mut listed: serde_json::Value = serde_json::from_slice(&std::fs::read(snap.join("snapshot.json")).unwrap()).unwrap();
            listed["files"].as_array_mut().unwrap().retain(|name| !name.as_str().unwrap().starts_with("keys.db-"));
            std::fs::write(snap.join("snapshot.json"), listed.to_string()).unwrap();
            for name in ["keys.db-wal", "keys.db-shm"] {
                let _ = std::fs::remove_file(snap.join(name));
            }

            if !rollback {
                assert!(keys.gone_swept(true, NOW).unwrap() && keys.gone_names().is_empty());
                assert_eq!((holding(&snap, &gone), holding(&snap, &logged)), (0, 1));
            }
            drop(keys);
            pill_watchdog::restore(&dir, &snap, "0.2.0").unwrap();
            let keys = opened(&dir);
            assert!(keys.secret("LOGGED").unwrap().0.starts_with("two") && keys.secret("GONE").is_none(), "rollback: {rollback}");
            assert_eq!(holding(&snap, &gone), 0);
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// Written to a file whose name is no text, a copy would land in another:
    /// it is refused, and the copy stays as it was.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_copy_under_a_name_that_is_no_text_is_left_as_it_was() {
        use std::os::unix::ffi::OsStrExt;
        let dir = scratch("no-text");
        let keys = opened(&dir);
        let gone = put(&keys, "GONE", "one");
        let odd = dir.join("backups").join(std::ffi::OsStr::from_bytes(b"failed-0.1.0-\xff"));
        std::fs::create_dir_all(&odd).unwrap();
        for name in ["keys.db", "keys.db-wal"] {
            let _ = std::fs::copy(dir.join(name), odd.join(name));
        }
        keys.drop_secret("GONE").unwrap();
        keys.gone_swept(true, NOW).unwrap_err();
        assert!(holding(&odd, &gone) > 0 && keys.gone_names() == ["GONE"], "still owed");
        assert_eq!(std::fs::read_dir(dir.join("backups")).unwrap().count(), 1, "nothing is made beside it");
        assert!(std::fs::read_dir(&odd).unwrap().flatten().all(|file| !file.file_name().to_string_lossy().starts_with(".keys.db")));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A new secret that was refused is nowhere either, and takes no other of
    /// the name from a copy that has one.
    #[test]
    fn a_new_secret_refused_is_left_nowhere_and_takes_no_other_with_it() {
        let dir = scratch("refused");
        let keys = opened(&dir);
        let another = put(&keys, "NEW", "another");
        let snap = pill_watchdog::snapshot(&dir, "0.2.0").unwrap();
        // The live file lost, a new one is made.
        drop(keys);
        for name in ["keys.db", "keys.db-wal", "keys.db-shm"] {
            let _ = std::fs::remove_file(dir.join(name));
        }
        let keys = opened(&dir);
        let before = keys.put_secret_over("NEW", &"refused".repeat(40), 2).unwrap();
        let refused = keys.sealed_row("NEW").unwrap();
        assert!(keys.undo_write("NEW", &before).unwrap() && !keys.secret_kept("NEW"));
        assert!(holding(&dir, &refused) > 0 && keys.gone_names() == ["NEW"], "the premise");
        assert!(keys.gone_swept(false, NOW).unwrap() && keys.gone_names().is_empty());
        assert_eq!((holding(&dir, &refused), holding(&snap, &another)), (0, 1));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// One the Vault password locks goes from the copies as any other does,
    /// with nobody there to open it.
    #[test]
    fn a_secret_the_vault_password_locks_goes_from_the_copies_too() {
        let dir = scratch("locked");
        let keys = opened(&dir);
        put(&keys, "GONE", "one");
        put(&keys, "KEPT", "two");
        let (row, ..) = LockRow::make("correct horse battery", 10).unwrap();
        keys.vault_lock_enable(&row, &Default::default(), TypedIn::App).unwrap();
        assert!(keys.vault_sealed("GONE") && keys.vault_sealed("KEPT"), "the premise");
        let (gone, kept) = (keys.sealed_row("GONE").unwrap(), keys.sealed_row("KEPT").unwrap());
        let snap = pill_watchdog::snapshot(&dir, "0.2.0").unwrap();
        assert!(holding(&snap, &gone) > 0, "the premise");
        keys.drop_secret("GONE").unwrap();
        assert!(keys.gone_swept(true, NOW).unwrap() && keys.gone_names().is_empty());
        assert_eq!((holding(&dir, &gone), holding(&snap, &kept)), (0, 1));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The hub's own, which come and go all day, have no sweep of their own
    /// each minute; they go with the owner's, or after an hour.
    #[test]
    fn the_hubs_own_wait_for_the_owners_or_an_hour() {
        let dir = scratch("hubs");
        let keys = opened(&dir);
        keys.put_hub_secret("channel-token", "one", 1).unwrap();
        put(&keys, "signin:flow", "two");
        keys.drop_secret("channel-token").unwrap();
        keys.drop_secret("signin:flow").unwrap();
        assert!(!keys.gone_swept(false, NOW).unwrap() && keys.gone_names().len() == 2);
        keys.file().execute("UPDATE secret_gone SET since = since - ?1 WHERE name = 'signin:flow'", [HUBS_OWN_AFTER_MS]).unwrap();
        assert!(keys.gone_swept(false, NOW).unwrap() && keys.gone_names().is_empty());
        keys.put_hub_secret("channel-token", "one", 1).unwrap();
        keys.drop_secret("channel-token").unwrap();
        put(&keys, "MINE", "three");
        keys.drop_secret("MINE").unwrap();
        assert!(keys.gone_swept(false, NOW).unwrap() && keys.gone_names().is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The marker of an item fetched live put over its value lets the value
    /// go; put over a marker, nothing.
    #[test]
    fn a_value_fetched_live_is_let_go_once() {
        let dir = scratch("live");
        let keys = opened(&dir);
        let prov = Provenance { source_id: "vs_test".into(), external_id: "a1".into(), ..Default::default() };
        let value = format!(r#"{{"v":2,"password":"{}"}}"#, "x".repeat(200));
        let synced = |value: &str| keys.put_synced_secret("1p/one", value, 5, &Typed::default(), &prov).unwrap();
        synced(MARKER);
        assert!(keys.gone_names().is_empty(), "a new one");
        synced(&value);
        let seal = keys.sealed_row("1p/one").unwrap();
        pill_watchdog::snapshot(&dir, "0.2.0").unwrap();
        synced(MARKER);
        assert_eq!(keys.gone_names(), ["1p/one"]);
        assert!(keys.gone_swept(true, NOW).unwrap());
        assert_eq!(holding(&dir, &seal), 0);
        synced(MARKER);
        assert!(keys.gone_names().is_empty());
        assert!(keys.secret_kept("1p/one"));
        let _ = std::fs::remove_dir_all(dir);
    }
}
