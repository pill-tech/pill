//! What triggers keep between polls: one SQLite file, owner-only.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use pill_proto::wire::IntegrationTriggerRun;
use pill_proto::{Millis, TRIGGER_KEY_MAX, TRIGGER_SEEN_MAX};
use rusqlite::{params, Connection, OptionalExtension};

use crate::take::WatchedFields;

/// The file the triggers' cursors and seen ids are kept in, under the data
/// folder of whoever runs them. The same name at a node and at the hub, so
/// the walls that keep it from agents (`pill_files`) hold at both.
pub const DB_FILE: &str = "integration_triggers.db";
/// A trigger's state unused this long (its routine removed while the node
/// was away, or never run again) is forgotten when it starts.
pub const STATE_UNUSED_MS: Millis = 90 * 24 * 60 * 60 * 1_000;
const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS triggers (
    routine TEXT NOT NULL,
    integration TEXT NOT NULL,
    profile TEXT NOT NULL,
    trigger TEXT NOT NULL,
    epoch TEXT NOT NULL DEFAULT '',
    cursor TEXT,
    primed INTEGER NOT NULL DEFAULT 0,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (routine, integration, profile, trigger)
);
CREATE TABLE IF NOT EXISTS seen (
    routine TEXT NOT NULL,
    integration TEXT NOT NULL,
    profile TEXT NOT NULL,
    trigger TEXT NOT NULL,
    item TEXT NOT NULL,
    seq INTEGER NOT NULL,
    PRIMARY KEY (routine, integration, profile, trigger, item)
);
CREATE INDEX IF NOT EXISTS seen_order ON seen (routine, integration, profile, trigger, seq);
CREATE TABLE IF NOT EXISTS state_snapshots (
    routine TEXT NOT NULL,
    integration TEXT NOT NULL,
    profile TEXT NOT NULL,
    trigger TEXT NOT NULL,
    item TEXT NOT NULL,
    fields TEXT NOT NULL,
    PRIMARY KEY (routine, integration, profile, trigger, item)
);
";
/// The tables that hold what a trigger keeps beside its own row.
const KEPT_TABLES: [&str; 2] = ["seen", "state_snapshots"];
/// The most things one poll for a change of state tells apart, so the most a
/// trigger keeps the last state of.
pub const TRIGGER_SNAPSHOTS_MAX: usize = 1_000;

// ------------------------------------------------------------------ state

/// Whose state it is: one routine's trigger on one profile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TriggerKey {
    pub routine: String,
    pub integration: String,
    pub profile: String,
    pub trigger: String,
}

impl TriggerKey {
    pub fn of(routine: &str, run: &IntegrationTriggerRun) -> TriggerKey {
        TriggerKey { routine: routine.to_owned(), integration: run.integration_id.clone(), profile: run.profile_id.clone(), trigger: run.trigger_id.clone() }
    }
}

/// A trigger's state as it starts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TriggerState {
    /// Where it stopped reading, when it has.
    pub cursor: Option<String>,
    /// Whether it has taken note of what was there once: a poll that has
    /// not yet passes nothing on.
    pub primed: bool,
}

/// Triggers' cursors and seen ids, durably: one SQLite file,
/// `0600`, written ahead (WAL).
pub struct TriggerStore {
    conn: Mutex<Connection>,
}

impl std::fmt::Debug for TriggerStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TriggerStore").finish_non_exhaustive()
    }
}

fn sql(err: rusqlite::Error) -> String {
    format!("the trigger's state could not be kept: {err}")
}

/// A file of the store, owner-only (`0600`; the owner-only access list on
/// Windows), never through a link.
fn private_file(path: &Path, create: bool) -> Result<(), String> {
    use pill_platform::storage::{OsStorage, PrivateStorage};
    let plain = |meta: &std::fs::Metadata| !meta.file_type().is_symlink() && meta.is_file();
    match std::fs::symlink_metadata(path) {
        Ok(meta) if !plain(&meta) => return Err("the trigger's state is not a plain file".into()),
        Ok(_) => {}
        Err(_) if create => match OsStorage.create_file_private(path) {
            Ok(_) => {}
            // Made meanwhile: a plain file is kept as found, as above.
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                if !std::fs::symlink_metadata(path).is_ok_and(|meta| plain(&meta)) {
                    return Err("the trigger's state is not a plain file".into());
                }
            }
            Err(err) => return Err(format!("the trigger's state could not be made: {err}")),
        },
        Err(_) => return Ok(()),
    }
    OsStorage.make_file_private(path).map_err(|err| format!("the trigger's state could not be kept private: {err}"))
}

/// The files SQLite keeps beside the store at `path`, those there are: each
/// held to what the store is ([`private_file`]).
fn private_journals(path: &Path) -> Result<(), String> {
    for suffix in ["-journal", "-wal", "-shm"] {
        let mut journal = path.to_path_buf().into_os_string();
        journal.push(suffix);
        private_file(Path::new(&journal), false)?;
    }
    Ok(())
}

impl TriggerStore {
    /// `<data>/integration_triggers.db`.
    pub fn path(data: &Path) -> PathBuf {
        data.join(DB_FILE)
    }

    /// Opens (or makes) the store in a data folder: the file and its
    /// journals `0600`, never through a link.
    pub fn open(data: &Path) -> Result<TriggerStore, String> {
        std::fs::create_dir_all(data).map_err(|err| format!("the data folder could not be made: {err}"))?;
        let path = Self::path(data);
        private_file(&path, true)?;
        // Before SQLite opens them as well as after: a link planted where one
        // goes is refused, never followed.
        private_journals(&path)?;
        let conn = Connection::open(&path).map_err(sql)?;
        conn.busy_timeout(Duration::from_secs(5)).map_err(sql)?;
        let _: String = conn.query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0)).map_err(sql)?;
        // Durable at each checkpoint, not each line: WAL keeps it whole
        // across a crash, and a stream's lines never wait on an
        // fsync each.
        conn.pragma_update(None, "synchronous", "NORMAL").map_err(sql)?;
        conn.execute_batch(SCHEMA).map_err(sql)?;
        private_journals(&path)?;
        Ok(TriggerStore { conn: Mutex::new(conn) })
    }

    fn conn(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// A trigger about to run: its state, started afresh when the reset
    /// mark (`epoch`) differs from the one kept or none is kept. What the
    /// routine kept for another trigger or profile is forgotten.
    pub fn start(&self, key: &TriggerKey, epoch: &str, now: Millis) -> Result<TriggerState, String> {
        let mut conn = self.conn();
        let tx = conn.transaction().map_err(sql)?;
        for table in ["triggers"].into_iter().chain(KEPT_TABLES) {
            tx.execute(
                &format!("DELETE FROM {table} WHERE routine = ?1 AND NOT (integration = ?2 AND profile = ?3 AND trigger = ?4)"),
                params![key.routine, key.integration, key.profile, key.trigger],
            )
            .map_err(sql)?;
        }
        let kept: Option<(String, Option<String>, bool)> = tx
            .query_row(
                "SELECT epoch, cursor, primed FROM triggers WHERE routine = ?1 AND integration = ?2 AND profile = ?3 AND trigger = ?4",
                params![key.routine, key.integration, key.profile, key.trigger],
                |row| Ok((row.get(0)?, row.get(1)?, row.get::<_, i64>(2)? != 0)),
            )
            .optional()
            .map_err(sql)?;
        let state = match kept {
            Some((kept_epoch, cursor, primed)) if kept_epoch == epoch => {
                tx.execute(
                    "UPDATE triggers SET updated_at = ?5 WHERE routine = ?1 AND integration = ?2 AND profile = ?3 AND trigger = ?4",
                    params![key.routine, key.integration, key.profile, key.trigger, now],
                )
                .map_err(sql)?;
                TriggerState { cursor, primed }
            }
            _ => {
                for table in KEPT_TABLES {
                    tx.execute(
                        &format!("DELETE FROM {table} WHERE routine = ?1 AND integration = ?2 AND profile = ?3 AND trigger = ?4"),
                        params![key.routine, key.integration, key.profile, key.trigger],
                    )
                    .map_err(sql)?;
                }
                tx.execute(
                    "INSERT OR REPLACE INTO triggers (routine, integration, profile, trigger, epoch, cursor, primed, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, NULL, 0, ?6)",
                    params![key.routine, key.integration, key.profile, key.trigger, epoch, now],
                )
                .map_err(sql)?;
                TriggerState::default()
            }
        };
        tx.commit().map_err(sql)?;
        Ok(state)
    }

    /// The mark what is kept for a trigger is under, if anything is.
    pub fn kept_epoch(&self, key: &TriggerKey) -> Result<Option<String>, String> {
        self.conn()
            .query_row(
                "SELECT epoch FROM triggers WHERE routine = ?1 AND integration = ?2 AND profile = ?3 AND trigger = ?4",
                params![key.routine, key.integration, key.profile, key.trigger],
                |row| row.get(0),
            )
            .optional()
            .map_err(sql)
    }

    /// All that is kept under `from` with the mark `from_epoch` becomes
    /// `to`'s, in place of whatever `to` had, under the mark `epoch`: whether
    /// there was any. Under another mark it reads something else, and stays.
    pub fn move_state(&self, from: &TriggerKey, from_epoch: &str, to: &TriggerKey, epoch: &str, now: Millis) -> Result<bool, String> {
        if from == to {
            return Ok(false);
        }
        let mut conn = self.conn();
        let tx = conn.transaction().map_err(sql)?;
        let kept: Option<String> = tx
            .query_row(
                "SELECT epoch FROM triggers WHERE routine = ?1 AND integration = ?2 AND profile = ?3 AND trigger = ?4",
                params![from.routine, from.integration, from.profile, from.trigger],
                |row| row.get(0),
            )
            .optional()
            .map_err(sql)?;
        if kept.as_deref() != Some(from_epoch) {
            return Ok(false);
        }
        for table in ["triggers"].into_iter().chain(KEPT_TABLES) {
            tx.execute(
                &format!("DELETE FROM {table} WHERE routine = ?1 AND integration = ?2 AND profile = ?3 AND trigger = ?4"),
                params![to.routine, to.integration, to.profile, to.trigger],
            )
            .map_err(sql)?;
            tx.execute(
                &format!("UPDATE {table} SET routine = ?5, integration = ?6, profile = ?7, trigger = ?8 WHERE routine = ?1 AND integration = ?2 AND profile = ?3 AND trigger = ?4"),
                params![from.routine, from.integration, from.profile, from.trigger, to.routine, to.integration, to.profile, to.trigger],
            )
            .map_err(sql)?;
        }
        tx.execute(
            "UPDATE triggers SET epoch = ?5, updated_at = ?6 WHERE routine = ?1 AND integration = ?2 AND profile = ?3 AND trigger = ?4",
            params![to.routine, to.integration, to.profile, to.trigger, epoch, now],
        )
        .map_err(sql)?;
        tx.commit().map_err(sql)?;
        Ok(true)
    }

    /// Whether an item was passed on (or noted) already.
    pub fn is_seen(&self, key: &TriggerKey, item: &str) -> Result<bool, String> {
        self.conn()
            .query_row(
                "SELECT 1 FROM seen WHERE routine = ?1 AND integration = ?2 AND profile = ?3 AND trigger = ?4 AND item = ?5",
                params![key.routine, key.integration, key.profile, key.trigger, item],
                |_| Ok(()),
            )
            .optional()
            .map(|found| found.is_some())
            .map_err(sql)
    }

    /// What a run read, kept in one transaction before any of it is passed
    /// on: the cursor it moved to (none: where it was), the items it saw
    /// (each at most [`TRIGGER_KEY_MAX`] bytes), and whether it has caught
    /// up (`primed`; once it has, it stays so until a reset). Past
    /// [`TRIGGER_SEEN_MAX`] items the oldest are forgotten.
    pub fn record(&self, key: &TriggerKey, cursor: Option<&str>, items: &[String], primed: bool, now: Millis) -> Result<(), String> {
        let mut conn = self.conn();
        let tx = conn.transaction().map_err(sql)?;
        let changed = tx
            .execute(
                "UPDATE triggers SET cursor = COALESCE(?5, cursor), primed = MAX(primed, ?7), updated_at = ?6 WHERE routine = ?1 AND integration = ?2 AND profile = ?3 AND trigger = ?4",
                params![key.routine, key.integration, key.profile, key.trigger, cursor, now, i64::from(primed)],
            )
            .map_err(sql)?;
        if changed == 0 {
            tx.execute(
                "INSERT INTO triggers (routine, integration, profile, trigger, epoch, cursor, primed, updated_at) VALUES (?1, ?2, ?3, ?4, '', ?5, ?7, ?6)",
                params![key.routine, key.integration, key.profile, key.trigger, cursor, now, i64::from(primed)],
            )
            .map_err(sql)?;
        }
        let mut seq: i64 = tx
            .query_row(
                "SELECT COALESCE(MAX(seq), 0) FROM seen WHERE routine = ?1 AND integration = ?2 AND profile = ?3 AND trigger = ?4",
                params![key.routine, key.integration, key.profile, key.trigger],
                |row| row.get(0),
            )
            .map_err(sql)?;
        for item in items.iter().filter(|item| !item.is_empty() && item.len() <= TRIGGER_KEY_MAX) {
            seq += 1;
            tx.execute(
                "INSERT OR IGNORE INTO seen (routine, integration, profile, trigger, item, seq) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![key.routine, key.integration, key.profile, key.trigger, item, seq],
            )
            .map_err(sql)?;
        }
        tx.execute(
            "DELETE FROM seen WHERE routine = ?1 AND integration = ?2 AND profile = ?3 AND trigger = ?4 AND seq <= (
                SELECT seq FROM seen WHERE routine = ?1 AND integration = ?2 AND profile = ?3 AND trigger = ?4 ORDER BY seq DESC LIMIT 1 OFFSET ?5)",
            params![key.routine, key.integration, key.profile, key.trigger, TRIGGER_SEEN_MAX as i64],
        )
        .map_err(sql)?;
        tx.commit().map_err(sql)
    }

    /// How many items are kept as seen for a trigger.
    pub fn seen_count(&self, key: &TriggerKey) -> Result<usize, String> {
        self.conn()
            .query_row(
                "SELECT COUNT(*) FROM seen WHERE routine = ?1 AND integration = ?2 AND profile = ?3 AND trigger = ?4",
                params![key.routine, key.integration, key.profile, key.trigger],
                |row| row.get::<_, i64>(0),
            )
            .map(|n| usize::try_from(n).unwrap_or(0))
            .map_err(sql)
    }

    /// The watched fields of each thing a poll for a change of state read
    /// last, by its key.
    pub fn snapshots(&self, key: &TriggerKey) -> Result<BTreeMap<String, WatchedFields>, String> {
        let conn = self.conn();
        let mut read = conn.prepare("SELECT item, fields FROM state_snapshots WHERE routine = ?1 AND integration = ?2 AND profile = ?3 AND trigger = ?4").map_err(sql)?;
        let rows = read
            .query_map(params![key.routine, key.integration, key.profile, key.trigger], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))
            .map_err(sql)?;
        rows.map(|row| {
            let (item, fields) = row.map_err(sql)?;
            let fields = serde_json::from_str(&fields).map_err(|err| format!("the state read last could not be read back: {err}"))?;
            Ok((item, fields))
        })
        .collect()
    }

    /// What a poll for a change of state read, kept in one transaction
    /// before any of it is passed on: the fields of each thing that is new
    /// or changed, those no longer there forgotten, and that the first poll
    /// is behind it.
    pub fn record_snapshots(&self, key: &TriggerKey, changed: &[(String, &WatchedFields)], gone: &[String], now: Millis) -> Result<(), String> {
        let mut conn = self.conn();
        let tx = conn.transaction().map_err(sql)?;
        let changed_row = tx.execute(
            "UPDATE triggers SET primed = 1, updated_at = ?5 WHERE routine = ?1 AND integration = ?2 AND profile = ?3 AND trigger = ?4",
            params![key.routine, key.integration, key.profile, key.trigger, now],
        )
        .map_err(sql)?;
        if changed_row == 0 {
            tx.execute(
                "INSERT INTO triggers (routine, integration, profile, trigger, epoch, cursor, primed, updated_at) VALUES (?1, ?2, ?3, ?4, '', NULL, 1, ?5)",
                params![key.routine, key.integration, key.profile, key.trigger, now],
            )
            .map_err(sql)?;
        }
        for item in gone {
            tx.execute(
                "DELETE FROM state_snapshots WHERE routine = ?1 AND integration = ?2 AND profile = ?3 AND trigger = ?4 AND item = ?5",
                params![key.routine, key.integration, key.profile, key.trigger, item],
            )
            .map_err(sql)?;
        }
        for (item, fields) in changed {
            let fields = serde_json::to_string(fields).map_err(|err| format!("the state could not be written: {err}"))?;
            tx.execute(
                "INSERT OR REPLACE INTO state_snapshots (routine, integration, profile, trigger, item, fields) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![key.routine, key.integration, key.profile, key.trigger, item, fields],
            )
            .map_err(sql)?;
        }
        tx.commit().map_err(sql)
    }

    /// Everything kept for a routine, gone (it was removed): how many of
    /// its triggers' states there were.
    pub fn clear_routine(&self, routine: &str) -> Result<u32, String> {
        let mut conn = self.conn();
        let tx = conn.transaction().map_err(sql)?;
        let removed = tx.execute("DELETE FROM triggers WHERE routine = ?1", params![routine]).map_err(sql)?;
        for table in KEPT_TABLES {
            tx.execute(&format!("DELETE FROM {table} WHERE routine = ?1"), params![routine]).map_err(sql)?;
        }
        tx.commit().map_err(sql)?;
        Ok(u32::try_from(removed).unwrap_or(u32::MAX))
    }

    /// States unused since before `now - STATE_UNUSED_MS`, gone.
    pub fn prune_unused(&self, now: Millis) -> Result<u32, String> {
        let mut conn = self.conn();
        let tx = conn.transaction().map_err(sql)?;
        let removed = tx.execute("DELETE FROM triggers WHERE updated_at < ?1", params![now - STATE_UNUSED_MS]).map_err(sql)?;
        for table in KEPT_TABLES {
            tx.execute(
                &format!("DELETE FROM {table} WHERE NOT EXISTS (SELECT 1 FROM triggers t WHERE t.routine = {table}.routine AND t.integration = {table}.integration AND t.profile = {table}.profile AND t.trigger = {table}.trigger)"),
                [],
            )
            .map_err(sql)?;
        }
        tx.commit().map_err(sql)?;
        Ok(u32::try_from(removed).unwrap_or(u32::MAX))
    }
}
