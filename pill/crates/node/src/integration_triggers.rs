//! Integrations' triggers on this node, for routines (`architecture/integrations`
//! §5, Wave C): an integration's `stream` (a long-running outbound call that
//! prints one JSON event per line) or its `poll` (one call every interval,
//! printing what is new since `{cursor}`), supervised here in place of a
//! watcher's script, each event said to the hub as a watcher's line is.
//!
//! - **Nothing listens.** A trigger is outbound only; a webhook is never
//!   one. The hub sends a trigger only to the node that keeps its profile,
//!   as a [`RoutineWatchSpec`] carrying [`IntegrationTriggerRun`].
//! - **Run as any call from elsewhere is.** Each start of a stream and each
//!   poll goes through the node's own integration runner
//!   ([`crate::integrations::Runner`]): argument vectors only, the blocked
//!   subcommands and flags checked again on the exact vector, the profile's
//!   isolated folders, its secrets in its environment alone, the OS's own
//!   sandbox, `DO_NOT_TRACK` and the rest of the telemetry baseline, and
//!   `HOME` never moved on macOS. What it prints is scrubbed of every secret
//!   the profile keeps, in every form, before a byte goes to the hub.
//! - **Each event once.** The cursor and the ids seen (at most
//!   [`TRIGGER_SEEN_MAX`] per trigger, oldest forgotten first) are kept in
//!   `<data>/integration_triggers.db` (`0600`, WAL), written together, in
//!   one transaction, before an event is passed on: a crash or a restart
//!   never passes one on twice. An event with no id is known by its
//!   payload's hash. A poll's first run (no state kept yet) only takes note
//!   of what is there, so turning a routine on never floods it with the
//!   past. A reset (`routine.reset_position`) is a new `cursor_epoch`: the
//!   state is started afresh.
//! - **Read as its manifest says.** A poll's page is a JSON array or JSON
//!   lines, or (`items_path`) the array at a dotted path of the one JSON
//!   object it prints (`data`); a page listed newest first (`order:
//!   newest_first`) is turned around ([`poll_items`]), so events always pass
//!   on oldest first and the cursor reaches the newest in one poll.
//! - **Narrowed as its routine says.** A trigger's parameters
//!   (`{param:<name>}`) are held to what its manifest declares again here,
//!   before every run, and a filter (`match_filter`) is read from each
//!   event in code: one that does not match is noted as seen and never
//!   leaves the node. Changing a parameter starts the state afresh.
//! - **A change of state, too.** A poll with `diff_fields` prints what is
//!   so now, not what is new ([`take_state`]): the watched fields it read
//!   last are kept (`state_snapshots`), the first poll only takes note, and
//!   an event is passed on when one of them changes.
//! - **One for several.** A trigger the hub shares between routines, Views
//!   and threads' subscriptions (`shared`) passes every event on, none
//!   dropped for how many come at once, and the hub reads each one's filter
//!   ([`Batch::whole`]). One that goes on from another's watcher (`adopt`)
//!   takes over its cursor, seen items and last state before it starts
//!   ([`adopt`]).
//! - **Supervised.** A stream that ends is started again after a backoff
//!   (2 s, doubling, at most 5 min); five failures within five minutes and
//!   it is parked until its routine changes, as a watcher is. A poll that
//!   fails waits longer each time (never less than its interval); one rate
//!   limited (`429`, `Retry-After`) waits as it was told and says it waits,
//!   no failure of its own. Stopped, its whole process group ends.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use pill_proto::integrations_exec::{check_trigger_params, substitute_trigger_args, trigger_items_path_ok, whole_value_pattern, EscapeOptions, IntegrationOp, IntegrationResult, IntegrationRunOutput, IntegrationRunSpec, TriggerOrder, EXEC_OUTPUT_MOST};
use pill_proto::wire::{IntegrationTriggerRun, RoutineWatchSpec};
use pill_proto::{
    dedupe_id, json_path, normalize_trigger_event, parse_poll_items, retry_after_secs, says_rate_limited, Millis, NormalizedTriggerEvent, RoutineWatchReport, TriggerRunKind, DEBOUNCE_MAX_MS, ROUTINE_ERROR_MAX,
    TRIGGER_ITEMS_PER_POLL_MAX, TRIGGER_FIELDS_MAX, TRIGGER_KEY_MAX, TRIGGER_POLL_TIMEOUT_MS, TRIGGER_RETRY_AFTER_MOST_SECS, TRIGGER_SEEN_MAX, WATCH_BACKOFF_MAX_MS, ROUTINE_PAYLOAD_MAX,
};
use rusqlite::{params, Connection, OptionalExtension};
use sha2::{Digest, Sha256};
use tokio::sync::watch;
use tokio::time::Instant;

use super::{error_text, terminate_process_group_within, wait_stop, Batch, ChildEnd, Inner, LineReader, Redactor, Says, StopHow, PARKED_NOTICE};
use crate::integrations::{wacli, Clipboard, Runner, TriggerStream};
use crate::node::now_ms;
use crate::tasks::AbortOnDrop;

/// The file a node keeps its triggers' cursors and seen ids in, under its
/// data folder.
pub const DB_FILE: &str = "integration_triggers.db";
/// A trigger's state unused this long (its routine removed while the node
/// was away, or never run again) is forgotten when the node starts.
pub const STATE_UNUSED_MS: Millis = 90 * 24 * 60 * 60 * 1_000;
/// The longest line of a stream read whole; a longer one is passed over
/// (as JSON cut short it could not be read).
pub const STREAM_LINE_MAX: usize = 1024 * 1024;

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

/// The node's triggers' cursors and seen ids, durably: one SQLite file,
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

impl TriggerStore {
    /// `<data>/integration_triggers.db`.
    pub fn path(data: &Path) -> PathBuf {
        data.join(DB_FILE)
    }

    /// Opens (or makes) the store in a node's data folder: the file and its
    /// journal `0600`, never through a link.
    pub fn open(data: &Path) -> Result<TriggerStore, String> {
        std::fs::create_dir_all(data).map_err(|err| format!("the node's data folder could not be made: {err}"))?;
        let path = Self::path(data);
        private_file(&path, true)?;
        let conn = Connection::open(&path).map_err(sql)?;
        conn.busy_timeout(Duration::from_secs(5)).map_err(sql)?;
        let _: String = conn.query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0)).map_err(sql)?;
        // Durable at each checkpoint, not each line: WAL keeps it whole
        // across a crash of the node, and a stream's lines never wait on an
        // fsync each.
        conn.pragma_update(None, "synchronous", "NORMAL").map_err(sql)?;
        conn.execute_batch(SCHEMA).map_err(sql)?;
        for suffix in ["-wal", "-shm"] {
            let mut journal = path.clone().into_os_string();
            journal.push(suffix);
            private_file(Path::new(&journal), false)?;
        }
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

fn sha256_hex(text: &str) -> String {
    Sha256::digest(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// How an event is known when it is seen again: its id (the manifest's
/// `dedupe_key`; hashed when it would not fit [`TRIGGER_KEY_MAX`], so a
/// long id is still kept and never passed on twice), else its payload's
/// hash.
pub fn seen_key(event: &NormalizedTriggerEvent) -> String {
    match &event.item_id {
        Some(id) => id_key(id),
        None => format!("sha256:{}", sha256_hex(&serde_json::to_string(&event.payload).unwrap_or_default())),
    }
}

/// How a thing with an id is known, within [`TRIGGER_KEY_MAX`].
fn id_key(id: &str) -> String {
    let key = format!("id:{id}");
    if key.len() <= TRIGGER_KEY_MAX { key } else { format!("idsha256:{}", sha256_hex(id)) }
}

/// A cursor a later run may be given: never one read as a flag, nor one
/// naming a path a call held in its sandbox is refused, under the run's own
/// switches and this machine's OS (`opts`,
/// [`pill_proto::integrations_exec::escapes_with`]: a bare `$NAME` where the
/// manifest blocks one, a drive-relative `C:x` or bare `%NAME%` on
/// Windows): kept, it would have every later poll refused until a reset.
fn cursor_ok(cursor: &str, opts: EscapeOptions) -> bool {
    !cursor.is_empty()
        && !cursor.starts_with('-')
        && cursor.len() <= TRIGGER_KEY_MAX
        && !cursor.chars().any(char::is_control)
        && !pill_proto::integrations_exec::escapes_with(cursor, opts)
}

/// What a trigger run's cursors are held to: its manifest's switches, on
/// this machine's OS.
fn cursor_options(run: &IntegrationTriggerRun) -> EscapeOptions {
    EscapeOptions::of_run_on(&run.run, cfg!(windows))
}

/// Whether a parameter's value is, whole, what its `pattern` says: the
/// engine the hub's check runs too (linear in time, its size bounded).
fn param_matches(pattern: &str, value: &str) -> Result<bool, String> {
    let compiled = |text: &str| regex::RegexBuilder::new(text).size_limit(1 << 20).build().map_err(|err| err.to_string());
    compiled(pattern)?;
    Ok(compiled(&whole_value_pattern(pattern))?.is_match(value))
}

/// What a trigger asks beyond its command, held here to the rules the hub
/// held it to: its parameters, its filter, and the fields whose change it
/// watches.
fn check_run(run: &IntegrationTriggerRun) -> Result<(), String> {
    check_trigger_params(&run.param_specs, &run.params, cursor_options(run), &param_matches)?;
    if let Some(filter) = &run.match_filter {
        filter.validate()?;
    }
    if run.shared && run.match_filter.is_some() {
        return Err("a trigger several listen to passes every event on: its filters are the hub's to read".into());
    }
    if run.diff_fields.is_empty() {
        return Ok(());
    }
    if run.kind != TriggerRunKind::Poll || pages_by_cursor(run) {
        return Err("only a poll with no {cursor} watches for a change of state".into());
    }
    if run.diff_fields.len() > TRIGGER_FIELDS_MAX || !run.diff_fields.iter().all(|field| trigger_items_path_ok(field)) {
        return Err(format!("the fields a poll watches are at most {TRIGGER_FIELDS_MAX} dotted paths of letters, digits, `_` and `-`"));
    }
    Ok(())
}

/// The arguments of one run: the trigger's own, its parameters and where it
/// stopped reading filled in. Checked again each time, before anything runs.
fn args_of(run: &IntegrationTriggerRun, cursor: &str) -> Result<Vec<String>, String> {
    check_trigger_params(&run.param_specs, &run.params, cursor_options(run), &param_matches)?;
    substitute_trigger_args(&run.run.argv, cursor, &run.params, &run.param_specs)
}

/// The mark a trigger's state is kept under: the routine's last reset, and,
/// where it sets parameters, watches a state or knows an event by several
/// fields, what it reads. Another
/// repository's cursor, or another flight's state, is never read as this
/// one's: the state starts afresh. One with none of them keeps the mark it always
/// had, so nothing kept before is lost.
fn state_epoch(run: &IntegrationTriggerRun) -> String {
    if run.params.is_empty() && run.diff_fields.is_empty() && !run.dedupe_key.as_deref().is_some_and(pill_proto::is_composite_key) {
        return run.cursor_epoch.clone();
    }
    let reads = serde_json::json!([run.cursor_epoch, run.params, run.diff_fields, run.items_path, run.dedupe_key]);
    format!("{}#{}", run.cursor_epoch, sha256_hex(&reads.to_string()))
}

/// Takes over what the watchers a trigger goes on from kept
/// ([`IntegrationTriggerRun::adopt`]): the cursor, the seen items and the
/// state read last of the oldest that still has them, where it read the very
/// same thing. Whether there was any: none once it was done, and what
/// `routine` keeps of its own stands.
pub(super) fn adopt(store: &TriggerStore, routine: &str, run: &IntegrationTriggerRun) -> Result<bool, String> {
    let to = TriggerKey::of(routine, run);
    for from in &run.adopt {
        let was = TriggerKey { routine: from.routine.clone(), profile: from.profile_id.clone(), ..to.clone() };
        let mark = state_epoch(&IntegrationTriggerRun { cursor_epoch: from.cursor_epoch.clone(), ..run.clone() });
        if was == to {
            // It ran under this very id before, and never left it here.
            if store.kept_epoch(&to)?.as_deref() == Some(mark.as_str()) {
                return Ok(false);
            }
        } else if store.move_state(&was, &mark, &to, &state_epoch(run), now_ms())? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Whether the routine asked for an event like this one.
fn wanted(run: &IntegrationTriggerRun, event: &NormalizedTriggerEvent) -> bool {
    run.match_filter.as_ref().is_none_or(|filter| filter.matches(event))
}

/// The most polls a `{cursor}` trigger runs to catch up before it passes
/// anything on: past it, it takes what it has seen as caught up.
pub const TRIGGER_PRIME_POLLS_MAX: u32 = 50;
/// The most polls one after another that fail before a poller is parked,
/// however far apart they come.
pub const POLL_CRASH_CONSECUTIVE: u32 = 5;

/// How a run's items are taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Taking {
    /// Caught up: what is new is passed on.
    Live,
    /// Catching up: what is there is noted, nothing passed on. `settle`:
    /// this run counts as caught up whatever it finds (a trigger with no
    /// `{cursor}` sees its whole window at once; or the catch-up's cap).
    Priming { settle: bool },
}

/// Whether a trigger's arguments read where it stopped (`{cursor}`): it
/// then pages through what is there before it is caught up.
pub fn pages_by_cursor(run: &IntegrationTriggerRun) -> bool {
    run.run.argv.iter().any(|arg| arg.contains(pill_proto::integrations_exec::CURSOR_PLACEHOLDER))
}

/// What one run read, kept before it is passed on: the events not seen
/// before (each one JSON line, [`NormalizedTriggerEvent::line`]), with the
/// cursor moved to the last that says one. While it catches up
/// ([`Taking::Priming`]) nothing is passed on, and it is caught up once a
/// run finds nothing it had not seen (or `settle`). An event the routine's
/// filter does not match is noted as seen all the same, and not passed on.
/// Whether it is caught up now comes back with the lines.
pub fn take_items(store: &TriggerStore, key: &TriggerKey, run: &IntegrationTriggerRun, items: Vec<serde_json::Value>, taking: Taking, now: Millis) -> Result<(Vec<String>, bool), String> {
    let mut lines = Vec::new();
    let mut fresh: Vec<String> = Vec::new();
    let mut cursor: Option<String> = None;
    let opts = cursor_options(run);
    for item in items.into_iter().take(TRIGGER_ITEMS_PER_POLL_MAX) {
        let event = normalize_trigger_event(&run.integration_id, &run.profile_id, &run.trigger_id, run.cursor_field.as_deref(), run.dedupe_key.as_deref(), item, now);
        if let Some(at) = event.cursor.as_deref().filter(|c| cursor_ok(c, opts)) {
            cursor = Some(at.to_owned());
        }
        let known = seen_key(&event);
        if fresh.contains(&known) || store.is_seen(key, &known)? {
            continue;
        }
        fresh.push(known);
        if wanted(run, &event) {
            lines.push(event.line_keeping(&run.keep_fields));
        }
    }
    let caught_up = match taking {
        Taking::Live => true,
        Taking::Priming { settle } => settle || fresh.is_empty(),
    };
    store.record(key, cursor.as_deref(), &fresh, caught_up, now)?;
    Ok((if taking == Taking::Live { lines } else { Vec::new() }, caught_up))
}

// -------------------------------------------------------- a change of state

/// The watched fields of one thing, by their dotted paths: null for one that
/// is not there.
pub type WatchedFields = BTreeMap<String, serde_json::Value>;

/// What a poll for a change of state printed.
#[derive(Clone, Debug, PartialEq)]
pub enum StateRead {
    /// Nothing at all: it says nothing of the state.
    Nothing,
    /// The one thing it watches: an object, or null for nothing now (no
    /// ride in progress; a list that is empty).
    One(serde_json::Value),
    /// Several, told apart by the trigger's `dedupe_key`.
    Many(Vec<serde_json::Value>),
}

/// The key the one thing a [`StateRead::One`] watches is kept under. Never
/// one an id gives ([`id_key`]).
const ONE: &str = "";

/// Reads what a poll for a change of state printed: one JSON value, or the
/// one at `items_path` in the object it printed. A path that is not there,
/// or a value that is no object, null or array of objects, is an error: a
/// failed read is never taken for a state. The quiet ending its manifest
/// names (`empty_exit`) says it found nothing, as null does.
pub fn read_state(out: &IntegrationRunOutput, run: &IntegrationTriggerRun) -> Result<StateRead, PollMiss> {
    let text = match poll_stdout(out, run)? {
        Some(text) if text.trim().is_empty() => return Ok(StateRead::Nothing),
        Some(text) => text.trim(),
        None => return Ok(StateRead::One(serde_json::Value::Null)),
    };
    let printed: serde_json::Value = serde_json::from_str(text).map_err(|err| PollMiss::Failed(format!("the poll printed something that is not one JSON value: {err}")))?;
    let state = match run.items_path.as_deref() {
        None => printed,
        Some(path) => at_items_path(printed, path).map_err(PollMiss::Failed)?,
    };
    match state {
        serde_json::Value::Object(_) | serde_json::Value::Null => Ok(StateRead::One(state)),
        serde_json::Value::Array(items) => match items.iter().position(|item| !item.is_object()) {
            Some(at) => Err(PollMiss::Failed(format!("item {at} of what the poll printed is not a JSON object"))),
            None => Ok(StateRead::Many(items)),
        },
        _ => Err(PollMiss::Failed("what the poll printed is neither a JSON object, null nor an array of objects".into())),
    }
}

/// What changed since the poll before, kept before it is passed on: one
/// event for each thing, `{change, previous, current, changed_fields,
/// snapshot}`. The first poll (`primed` false) only takes note. Of the one
/// thing a state is, a watched field that is not what it was is a change
/// (`changed`). Of a list, each item is told apart by its `dedupe_key`: one
/// with a watched field that changed, one not there before (`added`,
/// `previous` null) and one no longer there (`removed`, `current` null).
/// Nothing printed says nothing of the state: no item is removed by it, and
/// a first poll that prints nothing has taken note of nothing, so the next
/// is still the first.
/// More changes than one poll passes on ([`TRIGGER_ITEMS_PER_POLL_MAX`])
/// are found again by the next. A change the routine's filter does not
/// match is kept all the same, and not passed on.
pub fn take_state(store: &TriggerStore, key: &TriggerKey, run: &IntegrationTriggerRun, read: StateRead, primed: bool, now: Millis) -> Result<Vec<String>, String> {
    let before = store.snapshots(key)?;
    // Null where a list was: a program that writes an empty one so.
    let read = match read {
        StateRead::One(serde_json::Value::Null) if before.keys().any(|known| known != ONE) => StateRead::Many(Vec::new()),
        read => read,
    };
    let mut things: Vec<(String, Option<String>, serde_json::Value)> = Vec::new();
    let mut present = BTreeSet::new();
    let listed = matches!(read, StateRead::Many(_));
    match read {
        StateRead::Nothing => return Ok(Vec::new()),
        StateRead::One(state) => {
            present.insert(ONE.to_owned());
            things.push((ONE.to_owned(), run.dedupe_key.as_deref().and_then(|path| dedupe_id(&state, path)), state));
        }
        StateRead::Many(items) => {
            if items.len() > TRIGGER_SNAPSHOTS_MAX {
                return Err(format!("the poll printed {} things to watch, and a trigger watches at most {TRIGGER_SNAPSHOTS_MAX}", items.len()));
            }
            let path = run.dedupe_key.as_deref().ok_or("the poll printed an array, and its trigger names no dedupe_key to tell its items apart")?;
            for (at, item) in items.into_iter().enumerate() {
                let id = dedupe_id(&item, path).ok_or_else(|| format!("item {at} of what the poll printed has no `{path}` to tell it apart"))?;
                let known = id_key(&id);
                // Listed twice: the first is it.
                if present.insert(known.clone()) {
                    things.push((known, Some(id), item));
                }
            }
        }
    }
    let watched: Vec<WatchedFields> = things.iter().map(|(_, _, state)| run.diff_fields.iter().map(|field| (field.clone(), json_path(state, field).cloned().unwrap_or_default())).collect()).collect();
    let mut lines = Vec::new();
    let mut say = |id: Option<String>, change: &str, previous: Option<&WatchedFields>, current: Option<&WatchedFields>, changed_fields: Vec<&String>, snapshot: &serde_json::Value| {
        let payload = serde_json::json!({ "change": change, "previous": previous, "current": current, "changed_fields": changed_fields, "snapshot": snapshot });
        let mut event = normalize_trigger_event(&run.integration_id, &run.profile_id, &run.trigger_id, None, None, payload, now);
        event.item_id = id;
        if wanted(run, &event) {
            lines.push(state_line(event, &run.keep_fields));
        }
        lines.len() < TRIGGER_ITEMS_PER_POLL_MAX
    };
    let mut room = true;
    let mut gone = Vec::new();
    for (known, previous) in before.iter().filter(|(known, _)| !present.contains(*known)) {
        // What it was before it was a list (or one thing) is no item.
        if primed && listed && known != ONE {
            if !room {
                break;
            }
            let had = previous.iter().filter(|(_, value)| !value.is_null()).map(|(field, _)| field).collect();
            // An id kept by its hash is not known again.
            room = say(known.strip_prefix("id:").map(str::to_owned), "removed", Some(previous), None, had, &serde_json::Value::Null);
        }
        gone.push(known.clone());
    }
    let mut changed = Vec::new();
    for ((known, id, state), current) in things.iter().zip(&watched) {
        let previous = before.get(known);
        let kept = as_kept(current)?;
        if previous == Some(&kept) {
            continue;
        }
        let changed_fields: Vec<&String> = kept.iter().filter(|(field, value)| previous.and_then(|p| p.get(*field)).unwrap_or(&serde_json::Value::Null) != *value).filter_map(|(field, _)| current.get_key_value(field)).map(|(field, _)| field).collect();
        let change = if listed && previous.is_none() { "added" } else { "changed" };
        if primed && (change == "added" || !changed_fields.is_empty()) {
            if !room {
                break;
            }
            room = say(id.clone(), change, previous, Some(current), changed_fields, state);
        }
        changed.push((known.clone(), current));
    }
    if !primed || !changed.is_empty() || !gone.is_empty() {
        store.record_snapshots(key, &changed, &gone, now)?;
    }
    Ok(lines)
}

/// Watched fields as they read back once kept: written as JSON and read
/// again. What is kept is compared with this, never with the fields as they
/// were printed: unless serde_json is built with `float_roundtrip`, some
/// numbers read back a hair off, and would be a change at every poll.
fn as_kept(fields: &WatchedFields) -> Result<WatchedFields, String> {
    serde_json::to_string(fields).and_then(|text| serde_json::from_str(&text)).map_err(|err| format!("the state could not be written: {err}"))
}

/// A change's line: one too long to pass on whole goes without its
/// `snapshot` (`snapshot_dropped`), so what changed still reaches the
/// routine; of one the hub reads the filters of, the snapshot's own `keep`
/// fields stay.
fn state_line(mut event: NormalizedTriggerEvent, keep: &[String]) -> String {
    if serde_json::to_string(&event).is_ok_and(|text| text.len() > ROUTINE_PAYLOAD_MAX) {
        let of_snapshot: Vec<String> = keep.iter().filter(|field| field.starts_with("snapshot.")).cloned().collect();
        let mut left = pill_proto::picked_fields(&event.payload, &of_snapshot);
        event.payload["snapshot"] = left["snapshot"].take();
        event.payload["snapshot_dropped"] = true.into();
    }
    event.line_keeping(keep)
}

// ------------------------------------------------------------ supervision

/// The integrations' runner on this node, as the supervisor's data folder
/// and the node's own `PATH` find programs.
fn runner_for(data: &Path) -> Runner {
    let home = crate::harness_tools::real_home();
    Runner { data: data.to_path_buf(), path: crate::connections::path_with_more(std::env::var_os("PATH").unwrap_or_default(), &home), clipboard: Clipboard::Unavailable, mcp: None }
}

/// Failures one after another, for a crash: within the crash window of the
/// first, and how many restarts it has waited out.
#[derive(Default)]
struct Failures {
    at: VecDeque<Instant>,
    attempt: u32,
    /// Polls failed one after another, however far apart.
    in_a_row: u32,
}

impl Failures {
    /// One more, after a run that began at `started`: whether it has now
    /// crashed (too many too fast).
    fn one(&mut self, inner: &Inner, started: Instant) -> bool {
        let now = Instant::now();
        if now.duration_since(started) >= inner.config.stable_after {
            self.at.clear();
            self.attempt = 0;
        }
        self.at.push_back(now);
        while self.at.front().is_some_and(|at| now.duration_since(*at) > inner.config.crash_window) {
            self.at.pop_front();
        }
        self.attempt += 1;
        self.at.len() as u32 >= inner.config.crash_failures
    }

    /// One more failed poll: whether the poller is now parked, after
    /// [`POLL_CRASH_CONSECUTIVE`] in a row. Never forgotten for coming
    /// slowly; only a poll that worked starts the count again.
    fn poll_failed(&mut self) -> bool {
        self.attempt += 1;
        self.in_a_row += 1;
        self.in_a_row >= POLL_CRASH_CONSECUTIVE
    }

    fn clear(&mut self) {
        self.at.clear();
        self.attempt = 0;
        self.in_a_row = 0;
    }
}

/// Starts a trigger's supervised loop, in place of a watcher's script,
/// for a spec that carries one; refused (said as the watcher's failure)
/// when its store cannot be opened.
pub(super) fn spawn(inner: Arc<Inner>, spec: RoutineWatchSpec, says: Says, stop: watch::Receiver<Option<StopHow>>, pid: Arc<AtomicU32>) -> Result<tokio::task::JoinHandle<()>, String> {
    let run = spec.integration.clone().ok_or("no integration trigger to run")?;
    pill_proto::integrations_exec::program_check(&run.run.program)?;
    check_run(&run)?;
    let store = inner.trigger_store()?;
    let runner = runner_for(&inner.data);
    let key = TriggerKey::of(spec.routine.as_str(), &run);
    Ok(match run.kind {
        // WhatsApp's new messages: read from its store at a poll's pace
        // while the node keeps the store current ([`wacli_tail_once`]).
        TriggerRunKind::Stream if wacli::tails_store(&run) => tokio::spawn(poll_loop(inner, spec, run, key, store, runner, says, stop)),
        TriggerRunKind::Stream => tokio::spawn(stream_loop(inner, spec, run, key, store, runner, says, stop, pid)),
        TriggerRunKind::Poll => tokio::spawn(poll_loop(inner, spec, run, key, store, runner, says, stop)),
    })
}

fn debounce_of(inner: &Inner, spec: &RoutineWatchSpec) -> Duration {
    Duration::from_millis(spec.debounce_ms.clamp(inner.config.debounce_min.as_millis() as u64, DEBOUNCE_MAX_MS))
}

/// How long the events of a trigger several listen to gather before they go
/// to the hub, which gathers them again for each as it asked.
const SHARED_GATHER: Duration = Duration::from_millis(100);

/// How a trigger's lines gather: as its routine says, or, shared, briefly and
/// with none left out.
fn batch_of(inner: &Inner, spec: &RoutineWatchSpec, run: &IntegrationTriggerRun) -> Batch {
    if run.shared { Batch::whole(SHARED_GATHER) } else { Batch::new(debounce_of(inner, spec), spec.coalesce) }
}

fn send(says: &Says, seq: &mut u64, (payloads, dropped): (Vec<String>, u32)) {
    *seq += 1;
    says.event(*seq, payloads, dropped);
}

// ---------------------------------------------------------------- streams

#[allow(clippy::too_many_arguments)]
async fn stream_loop(
    inner: Arc<Inner>,
    spec: RoutineWatchSpec,
    run: IntegrationTriggerRun,
    key: TriggerKey,
    store: Arc<TriggerStore>,
    runner: Runner,
    says: Says,
    mut stop: watch::Receiver<Option<StopHow>>,
    pid_cell: Arc<AtomicU32>,
) {
    let node = inner.node.clone();
    let mut seq = 0u64;
    let mut failures = Failures::default();
    let how = loop {
        if let Some(how) = *stop.borrow() {
            break how;
        }
        says.state(RoutineWatchReport::Starting { node: node.clone() }, None, false);
        let started = Instant::now();
        let error = match start_stream(&runner, &store, &key, &run).await {
            Err(error) => error,
            Ok(mut stream) => {
                let pid = stream.child.id();
                pid_cell.store(pid.unwrap_or(0), Ordering::Release);
                says.state(RoutineWatchReport::Running { node: node.clone(), started_at: now_ms() }, pid, false);
                let group = pid.and_then(|p| i32::try_from(p).ok());
                let end = read_stream(&inner, &spec, &run, &key, &store, &mut stream, group, &says, &mut stop, &mut seq).await;
                pid_cell.store(0, Ordering::Release);
                match end {
                    ChildEnd::Stopped(how) => {
                        terminate_process_group_within(&mut stream.child, group, inner.config.grace, inner.config.reap_wait).await;
                        break how;
                    }
                    ChildEnd::Failed(error) => error,
                }
            }
        };
        let crashed = failures.one(&inner, started);
        let error = if crashed {
            format!("{PARKED_NOTICE} ({} failures within {} s): {error}", failures.at.len(), inner.config.crash_window.as_secs())
        } else {
            error
        };
        tracing::info!(routine = %spec.routine, attempt = failures.attempt, crashed, "a routine's integration stream failed");
        says.state(RoutineWatchReport::Failed { node: node.clone(), error: error_text(&error), parked: crashed }, None, crashed);
        if crashed {
            break wait_stop(&mut stop).await;
        }
        let wait = (inner.config.backoff)(failures.attempt);
        tokio::select! {
            how = wait_stop(&mut stop) => break how,
            _ = tokio::time::sleep(wait) => {}
        }
    };
    if how.report {
        says.state(RoutineWatchReport::Stopped { reason: None }, None, false);
    }
}

/// A stream started from where it stopped reading.
async fn start_stream(runner: &Runner, store: &TriggerStore, key: &TriggerKey, run: &IntegrationTriggerRun) -> Result<TriggerStream, String> {
    let state = store.start(key, &state_epoch(run), now_ms())?;
    let mut spec = run.run.clone();
    spec.argv = args_of(run, state.cursor.as_deref().unwrap_or_default())?;
    // Prepared off Tokio: a program on a disk macOS holds never holds a worker.
    runner.spawn_stream_async(&spec).await.map_err(|why| runner.redact(&why))
}

/// One start of a stream, from its first line to its end or its stop:
/// each line scrubbed, read as one JSON event, passed on once.
#[allow(clippy::too_many_arguments)]
async fn read_stream(
    inner: &Inner,
    spec: &RoutineWatchSpec,
    run: &IntegrationTriggerRun,
    key: &TriggerKey,
    store: &TriggerStore,
    stream: &mut TriggerStream,
    group: Option<i32>,
    says: &Says,
    stop: &mut watch::Receiver<Option<StopHow>>,
    seq: &mut u64,
) -> ChildEnd {
    let scrubber = stream.scrubber();
    let redactor = Redactor::new(scrubber.secrets().iter().map(String::as_str));
    let held_err = Arc::new(Mutex::new(super::Tail::default()));
    let keep_err = super::STDERR_TAIL + redactor.slack();
    let stderr = stream.child.stderr.take().map(|err| AbortOnDrop::new(tokio::spawn(super::tail(err, keep_err, held_err.clone()))));
    let Some(stdout) = stream.child.stdout.take() else {
        return ChildEnd::Failed("the stream's output could not be read".into());
    };
    let mut lines = LineReader::new(stdout, STREAM_LINE_MAX);
    let mut batch = batch_of(inner, spec, run);
    let mut exited: Option<std::io::Result<std::process::ExitStatus>> = None;
    let mut drain_by: Option<Instant> = None;
    let failed = loop {
        let deadline = batch.deadline;
        tokio::select! {
            biased;
            how = wait_stop(stop) => {
                // What was taken (and kept as seen) still goes.
                if let Some(out) = batch.flush(Instant::now()) {
                    send(says, seq, out);
                }
                return ChildEnd::Stopped(how);
            }
            _ = tokio::time::sleep_until(deadline.unwrap_or_else(Instant::now)), if deadline.is_some() => {
                if let Some(out) = batch.flush(Instant::now()) {
                    send(says, seq, out);
                }
            }
            status = stream.child.wait(), if exited.is_none() => {
                exited = Some(status);
                drain_by = Some(Instant::now() + inner.config.pipe_grace);
            }
            _ = tokio::time::sleep_until(drain_by.unwrap_or_else(Instant::now)), if drain_by.is_some() => break None,
            line = lines.next_line() => match line {
                Ok(Some((bytes, cut))) => {
                    // A line cut short is no JSON: passed over, never read.
                    if cut {
                        tracing::debug!(routine = %spec.routine, "a stream's line longer than it reads whole was passed over");
                        continue;
                    }
                    let text = redactor.redact(&scrubber.scrub(&String::from_utf8_lossy(&bytes)));
                    let text = text.trim();
                    if text.is_empty() {
                        continue;
                    }
                    let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else {
                        tracing::debug!(routine = %spec.routine, "a stream's line that is not JSON was passed over");
                        continue;
                    };
                    if !value.is_object() {
                        continue;
                    }
                    match take_items(store, key, run, vec![value], Taking::Live, now_ms()) {
                        Ok((fresh, _)) => {
                            for line in fresh {
                                if let Some(out) = batch.push(line, Instant::now()) {
                                    send(says, seq, out);
                                }
                            }
                        }
                        Err(why) => break Some(why),
                    }
                    tokio::task::consume_budget().await;
                }
                Ok(None) | Err(_) => break None,
            },
        }
    };
    if let Some(out) = batch.flush(Instant::now()) {
        send(says, seq, out);
    }
    // Its state could not be kept: it is ended, whole, before it fails.
    if let Some(why) = failed {
        terminate_process_group_within(&mut stream.child, group, inner.config.grace, inner.config.reap_wait).await;
        return ChildEnd::Failed(why);
    }
    let ended = match exited {
        Some(status) => Ok(status),
        None => tokio::select! {
            biased;
            how = wait_stop(stop) => return ChildEnd::Stopped(how),
            status = tokio::time::timeout(inner.config.grace, stream.child.wait()) => status,
        },
    };
    let what = match ended {
        Ok(Ok(status)) => match (status.code(), exit_signal(&status)) {
            (Some(code), _) => format!("the stream exited with code {code}"),
            (None, Some(signal)) => format!("the stream was ended by signal {signal}"),
            (None, None) => "the stream ended".to_owned(),
        },
        Ok(Err(err)) => format!("the node lost track of the stream: {err}"),
        Err(_) => "the stream closed its output and was ended".to_owned(),
    };
    if let Some(group) = group {
        super::end_leftovers(group, inner.config.grace).await;
    }
    if let Some(task) = stderr {
        task.finish(Duration::from_millis(500)).await;
    }
    let said = {
        let held = held_err.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let text = super::decode_cut(&held.bytes, held.cut, false);
        redactor.redact_cut(&scrubber.scrub_cut(&text, held.cut, false), held.cut, false)
    };
    let said = super::last_bytes(said.trim(), super::STDERR_TAIL).trim();
    ChildEnd::Failed(if said.is_empty() { what } else { format!("{what}: {said}") })
}

// ------------------------------------------------------------------ polls

/// How a poll did not pass anything on.
#[derive(Debug, PartialEq, Eq)]
pub enum PollMiss {
    /// It was told to wait: what it said, for its `Retry-After`.
    RateLimited(String),
    Failed(String),
}

/// The signal that ended a stream, where the OS ends processes by signal.
fn exit_signal(status: &std::process::ExitStatus) -> Option<i32> {
    #[cfg(unix)]
    {
        std::os::unix::process::ExitStatusExt::signal(status)
    }
    #[cfg(not(unix))]
    {
        let _ = status;
        None
    }
}

/// What a poll's run said, read as its trigger reads its page
/// ([`poll_items`]): its events oldest first, or why not.
pub fn read_poll(out: &IntegrationRunOutput, run: &IntegrationTriggerRun) -> Result<Vec<serde_json::Value>, PollMiss> {
    match poll_stdout(out, run)? {
        Some(stdout) => poll_items(stdout, run.items_path.as_deref(), run.order).map_err(PollMiss::Failed),
        None => Ok(Vec::new()),
    }
}

/// What a poll that worked printed, whole; none for the quiet ending its
/// manifest names (`empty_exit`); or why it did not work.
fn poll_stdout<'a>(out: &'a IntegrationRunOutput, run: &IntegrationTriggerRun) -> Result<Option<&'a str>, PollMiss> {
    if out.exit_code != Some(0) {
        // Its quiet ending, as its manifest names it: found nothing, no
        // failure (jira-cli's `issue list`). A cut stderr is still read: the
        // words it holds are its program's own.
        if run.empty_exit.as_ref().is_some_and(|quiet| quiet.matches(out.exit_code, &out.stdout, &out.stderr)) {
            return Ok(None);
        }
        let said = if out.stderr.trim().is_empty() { out.stdout.trim() } else { out.stderr.trim() };
        let said = super::last_bytes(said, ROUTINE_ERROR_MAX / 2).to_owned();
        if says_rate_limited(&said) {
            return Err(PollMiss::RateLimited(said));
        }
        let code = out.exit_code.map_or_else(|| "a signal".to_owned(), |code| format!("code {code}"));
        return Err(PollMiss::Failed(format!("the poll exited with {code}: {said}")));
    }
    // Cut: only stdout at the cap is told as too long; otherwise a reading
    // that stopped short (a cut-off character, secret or redaction's edge)
    // or stderr running over is told as cut.
    if out.truncated {
        return Err(PollMiss::Failed(if out.stdout.len() >= EXEC_OUTPUT_MOST {
            format!("the poll printed more than {EXEC_OUTPUT_MOST} bytes: its items were not read")
        } else {
            format!("the poll's output was truncated or incomplete (limit {EXEC_OUTPUT_MOST} bytes): its items were not read")
        }));
    }
    Ok(Some(&out.stdout))
}

/// A poll's page as its items, oldest first. With no `items_path`, a JSON
/// array of objects or one object per line ([`parse_poll_items`]); with
/// one, a single JSON object whose array of objects is at that dotted path
/// (`data` in `{"object": "list", "data": [...]}`). A page listed newest
/// first (`order: newest_first`) is turned around, so its events are
/// passed on oldest first and the cursor ends on the newest. Nothing
/// printed is no item; a path not there, or not an array of objects, is an
/// error: the poll failed, and its cursor does not move.
pub fn poll_items(stdout: &str, items_path: Option<&str>, order: TriggerOrder) -> Result<Vec<serde_json::Value>, String> {
    let mut items = match items_path {
        None => parse_poll_items(stdout)?,
        Some(path) => envelope_items(stdout, path)?,
    };
    if order == TriggerOrder::NewestFirst {
        items.reverse();
    }
    Ok(items)
}

/// What is at `path` (a trigger's `items_path`) of the JSON object a poll
/// printed.
fn at_items_path(mut page: serde_json::Value, path: &str) -> Result<serde_json::Value, String> {
    // The hub held the manifest to it; the node holds it again.
    if !trigger_items_path_ok(path) {
        return Err("the trigger's items_path is not a dotted path of letters, digits, `_` and `-`".into());
    }
    if !page.is_object() {
        return Err(format!("the poll printed something other than a JSON object holding its items at `{path}`"));
    }
    let pointer: String = path.split('.').map(|part| format!("/{part}")).collect();
    page.pointer_mut(&pointer).map(serde_json::Value::take).ok_or_else(|| format!("what the poll printed has no `{path}`"))
}

/// The items at `path` of the one JSON object a poll printed.
fn envelope_items(stdout: &str, path: &str) -> Result<Vec<serde_json::Value>, String> {
    let text = stdout.trim();
    if text.is_empty() {
        return Ok(Vec::new());
    }
    let page: serde_json::Value = serde_json::from_str(text).map_err(|err| format!("the poll printed something that is not one JSON object: {err}"))?;
    let serde_json::Value::Array(items) = at_items_path(page, path)? else {
        return Err(format!("`{path}` of what the poll printed is not a JSON array"));
    };
    if let Some(at) = items.iter().position(|item| !item.is_object()) {
        return Err(format!("item {at} at `{path}` of what the poll printed is not a JSON object"));
    }
    Ok(items)
}

/// One poll: run from where it stopped reading, read, and what is new
/// kept before it is passed on. A trigger not yet caught up passes nothing
/// on; one that reads by `{cursor}` pages on until a poll finds nothing
/// new, at most [`TRIGGER_PRIME_POLLS_MAX`] polls (`primed_polls` so far),
/// each at its own interval. What comes back: the lines to pass on, and
/// whether it is still catching up.
async fn poll_once(runner: &Runner, store: &TriggerStore, key: &TriggerKey, run: &IntegrationTriggerRun, primed_polls: u32) -> Result<(Vec<String>, bool), PollMiss> {
    if wacli::tails_store(run) {
        return wacli_tail_once(runner, store, key, run).await;
    }
    let state = store.start(key, &state_epoch(run), now_ms()).map_err(PollMiss::Failed)?;
    let taking = if state.primed { Taking::Live } else { Taking::Priming { settle: !pages_by_cursor(run) || primed_polls + 1 >= TRIGGER_PRIME_POLLS_MAX } };
    let mut spec = run.run.clone();
    spec.argv = args_of(run, state.cursor.as_deref().unwrap_or_default()).map_err(PollMiss::Failed)?;
    let out = run_for_trigger(runner, spec).await?;
    if !run.diff_fields.is_empty() {
        let lines = take_state(store, key, run, read_state(&out, run)?, state.primed, now_ms()).map_err(PollMiss::Failed)?;
        return Ok((lines, false));
    }
    let items = read_poll(&out, run)?;
    let (lines, caught_up) = take_items(store, key, run, items, taking, now_ms()).map_err(PollMiss::Failed)?;
    Ok((lines, !caught_up))
}

/// One run of the integration's program for a trigger, as any call is.
async fn run_for_trigger(runner: &Runner, spec: IntegrationRunSpec) -> Result<IntegrationRunOutput, PollMiss> {
    match runner.answer(IntegrationOp::Exec { run: spec, timeout_ms: TRIGGER_POLL_TIMEOUT_MS, max_output_bytes: EXEC_OUTPUT_MOST, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default() }).await {
        IntegrationResult::Ran(out) => Ok(out),
        IntegrationResult::Refused { reason } => Err(PollMiss::Failed(runner.redact(&reason))),
        _ => Err(PollMiss::Failed("the poll answered something else".into())),
    }
}

/// One read of WhatsApp's store for its `messages.new` trigger, which
/// wacli prints no stream of ([`wacli`]): the profile's background sync
/// kept running, then the manifest's own `messages list --asc --after
/// {cursor}` run from [`wacli::TAIL_REWIND_SECS`] before the newest
/// message seen, each message passed on once by its id, oldest first, a
/// LID put as its phone number where the profile's session knows it.
///
/// - **Pages by time.** While a page says there is more, the next is the
///   same words from one second before the newest message read (`--after`
///   is to the second; the overlap is known by id). wacli's own `--cursor`
///   is refused whenever the running sync writes anything, so it is tried
///   only for a full page within one second, once; refused, the read
///   steps past that second. At most [`wacli::TAIL_PAGES_MOST`] reads;
///   past them the rest is read next time, oldest first.
/// - **Never the past.** The first run reads nothing: its cursor is put
///   [`wacli::TAIL_REWIND_SECS`] ahead of now, so every later read starts at
///   or after the moment the trigger began, whatever was in the store.
/// - The cursor (the newest message read) never moves back.
/// - **Never lost to a filter.** Every LID is asked for, however many; where
///   asking fails and a filter reads a JID
///   ([`pill_proto::WHATSAPP_JID_FIELDS`]), the routine's own here or one the
///   hub reads for those who share it (`require_jid_resolve`), the read
///   fails with nothing noted, and the next reads the same messages again.
async fn wacli_tail_once(runner: &Runner, store: &TriggerStore, key: &TriggerKey, run: &IntegrationTriggerRun) -> Result<(Vec<String>, bool), PollMiss> {
    wacli::arm(runner, &run.run);
    let state = store.start(key, &state_epoch(run), now_ms()).map_err(PollMiss::Failed)?;
    let Some(cursor) = state.cursor.as_deref().filter(|cursor| state.primed && wacli::unix_of(cursor).is_some()).map(str::to_owned) else {
        store.record(key, Some(&wacli::primed_cursor()), &[], true, now_ms()).map_err(PollMiss::Failed)?;
        return Ok((Vec::new(), false));
    };
    let at = wacli::unix_of(&cursor).unwrap_or_default();
    let mut after = at - wacli::TAIL_REWIND_SECS;
    let mut pages: Vec<serde_json::Value> = Vec::new();
    let mut continuation: Option<String> = None;
    // Where a refused cursor leaves the read: past its crowded second.
    let mut past: Option<i64> = None;
    let mut tried_cursor = false;
    for read_no in 1..=wacli::TAIL_PAGES_MOST {
        let mut spec = run.run.clone();
        spec.argv = args_of(run, &wacli::utc_text(after)).map_err(PollMiss::Failed)?;
        let by_cursor = continuation.take();
        spec.argv.extend(by_cursor.as_ref().map(|page| format!("--cursor={page}")));
        let read = match run_for_trigger(runner, spec).await {
            Ok(out) => read_poll(&out, run),
            Err(miss) => Err(miss),
        };
        let page = match read {
            Ok(page) => page,
            Err(miss) if read_no == 1 => return Err(miss),
            // wacli's cursor refused (the sync wrote since): on past the
            // crowded second it was tried for.
            Err(_) if by_cursor.is_some() => {
                after = past.take().unwrap_or(after + 1);
                continue;
            }
            Err(miss) => {
                tracing::info!(profile = %run.profile_id, "WhatsApp's new messages: a later page could not be read; the rest is read next time: {miss:?}");
                break;
            }
        };
        let more = page.iter().any(wacli::has_more);
        let newest = page.iter().filter_map(wacli::newest_at).max();
        let next = page.iter().find_map(wacli::next_page);
        pages.extend(page);
        if !more {
            break;
        }
        if read_no == wacli::TAIL_PAGES_MOST {
            tracing::warn!(profile = %run.profile_id, reads = read_no, "WhatsApp's new messages: more than one read takes; the rest is read next time, oldest first");
            break;
        }
        match newest {
            // From the newest second read, again: the overlap is known by id.
            Some(newest) if newest - 1 > after => after = newest - 1,
            // A full page within one second: wacli's own cursor, once;
            // else (or refused) past that second.
            newest => {
                let crowded = newest.unwrap_or(after + 1).max(after + 1);
                if let Some(page) = next.filter(|_| !tried_cursor) {
                    // The very same words, continued by the cursor.
                    tried_cursor = true;
                    continuation = Some(page);
                    past = Some(crowded);
                } else {
                    after = crowded;
                }
            }
        }
    }
    let mut events = wacli::message_events(pages).map_err(PollMiss::Failed)?;
    // Each read starts minutes back: only a message not passed on yet has
    // its LID asked for, so a quiet read runs one program.
    let mut unseen = Vec::new();
    for event in &events {
        let id = event.get("id").and_then(serde_json::Value::as_str).unwrap_or_default();
        if !store.is_seen(key, &id_key(id)).map_err(PollMiss::Failed)? {
            unseen.push(event.clone());
        }
    }
    let by_jid = run.require_jid_resolve || run.match_filter.as_ref().is_some_and(pill_proto::TriggerMatchFilter::reads_whatsapp_jid);
    for lids in wacli::lids(&unseen).chunks(wacli::RESOLVE_MOST) {
        let mut spec = run.run.clone();
        spec.argv = ["--json", "contacts", "resolve"].iter().map(|word| (*word).to_owned()).chain(lids.iter().cloned()).collect();
        let answered = match run_for_trigger(runner, spec).await {
            Ok(said) if said.exit_code == Some(0) => wacli::resolutions(&said.stdout).ok_or_else(|| PollMiss::Failed("WhatsApp's `contacts resolve` printed no answer".into())),
            Ok(said) => Err(PollMiss::Failed(format!("WhatsApp's `contacts resolve` exited with {}: {}", said.exit_code.map_or_else(|| "a signal".to_owned(), |code| format!("code {code}")), super::last_bytes(said.stderr.trim(), ROUTINE_ERROR_MAX / 2)))),
            Err(miss) => Err(miss),
        };
        match answered {
            // A LID the session cannot match is passed on as it is.
            Ok(found) => wacli::apply_resolutions(&mut events, &found),
            // A filter on who it is from would leave the message out and
            // have it noted as seen: nothing is noted, and the next read
            // asks again.
            Err(miss) if by_jid => return Err(miss),
            // Nothing reads who it is from: the rest go on as they are, and
            // no more is asked of what just failed.
            Err(miss) => {
                tracing::info!(profile = %run.profile_id, "WhatsApp's new messages: some LIDs could not be asked for, and are passed on as they are: {miss:?}");
                break;
            }
        }
    }
    let newest = events.iter().rev().find_map(|event| event.get("created_at").and_then(serde_json::Value::as_str).and_then(wacli::unix_of));
    // Known by its id, its cursor moved here alone.
    let mut by_id = run.clone();
    by_id.cursor_field = None;
    by_id.dedupe_key = Some("id".into());
    let mut lines = Vec::new();
    for chunk in events.chunks(TRIGGER_ITEMS_PER_POLL_MAX) {
        let (fresh, _) = take_items(store, key, &by_id, chunk.to_vec(), Taking::Live, now_ms()).map_err(PollMiss::Failed)?;
        lines.extend(fresh);
    }
    let moved = match newest {
        Some(newest) if newest > at => wacli::utc_text(newest),
        _ => cursor,
    };
    store.record(key, Some(&moved), &[], true, now_ms()).map_err(PollMiss::Failed)?;
    Ok((lines, false))
}

#[allow(clippy::too_many_arguments)]
async fn poll_loop(
    inner: Arc<Inner>,
    spec: RoutineWatchSpec,
    run: IntegrationTriggerRun,
    key: TriggerKey,
    store: Arc<TriggerStore>,
    runner: Runner,
    says: Says,
    mut stop: watch::Receiver<Option<StopHow>>,
) {
    let node = inner.node.clone();
    // The hub says it already held to its least; the node holds it again.
    let interval = Duration::from_secs(run.poll_interval_secs).max(inner.config.poll_least);
    // WhatsApp's store is read more often: a read of it is local.
    let pace = if wacli::tails_store(&run) { interval.min(wacli::TAIL_EVERY) } else { interval };
    let mut batch = batch_of(&inner, &spec, &run);
    let mut seq = 0u64;
    let mut failures = Failures::default();
    let mut running = false;
    let mut next = Instant::now();
    // Polls run while catching up (at its own interval, never faster).
    let mut priming = 0u32;
    says.state(RoutineWatchReport::Starting { node: node.clone() }, None, false);
    let how = loop {
        let deadline = batch.deadline;
        tokio::select! {
            biased;
            how = wait_stop(&mut stop) => break how,
            _ = tokio::time::sleep_until(deadline.unwrap_or_else(Instant::now)), if deadline.is_some() => {
                if let Some(out) = batch.flush(Instant::now()) {
                    send(&says, &mut seq, out);
                }
            }
            _ = tokio::time::sleep_until(next) => {
                let polled = tokio::select! {
                    biased;
                    how = wait_stop(&mut stop) => break how,
                    polled = poll_once(&runner, &store, &key, &run, priming) => polled,
                };
                match polled {
                    Ok((fresh, catching_up)) => {
                        failures.clear();
                        priming = if catching_up { priming + 1 } else { 0 };
                        if !running {
                            running = true;
                            says.state(RoutineWatchReport::Running { node: node.clone(), started_at: now_ms() }, None, false);
                        }
                        for line in fresh {
                            if let Some(out) = batch.push(line, Instant::now()) {
                                send(&says, &mut seq, out);
                            }
                        }
                        next = Instant::now() + pace;
                    }
                    // Told to wait: no failure of its own, and it says so.
                    Err(PollMiss::RateLimited(said)) => {
                        failures.attempt += 1;
                        let wait = poll_wait(&inner, failures.attempt, interval, &said);
                        running = false;
                        let reason = error_text(&format!("rate limited; it polls again in {} s: {said}", wait.as_secs()));
                        says.state(RoutineWatchReport::Waiting { node: Some(node.clone()), reason }, None, false);
                        next = Instant::now() + wait;
                    }
                    // Parked after a few in a row, however slowly they come:
                    // a poll that cannot work (a bad token, output it cannot
                    // read) asks, never retries for ever.
                    Err(PollMiss::Failed(error)) => {
                        let crashed = failures.poll_failed();
                        running = false;
                        let error = if crashed { format!("{PARKED_NOTICE} ({} polls failed in a row): {error}", failures.in_a_row) } else { error };
                        tracing::info!(routine = %spec.routine, attempt = failures.attempt, crashed, "a routine's integration poll failed");
                        says.state(RoutineWatchReport::Failed { node: node.clone(), error: error_text(&error), parked: crashed }, None, crashed);
                        if crashed {
                            break wait_stop(&mut stop).await;
                        }
                        next = Instant::now() + poll_wait(&inner, failures.attempt, interval, &error);
                    }
                }
            }
        }
    };
    if let Some(out) = batch.flush(Instant::now()) {
        send(&says, &mut seq, out);
    }
    if how.report {
        says.state(RoutineWatchReport::Stopped { reason: None }, None, false);
    }
}

/// How long a poll waits after one that did not pass anything on: as long
/// as a rate limit said (`Retry-After`, within
/// [`TRIGGER_RETRY_AFTER_MOST_SECS`]), else its interval doubled for each
/// miss in a row (at most five minutes, or its interval when that is
/// longer), and never less than a watcher's restart would wait. Never
/// sooner than its interval.
fn poll_wait(inner: &Inner, attempt: u32, interval: Duration, said: &str) -> Duration {
    if let Some(secs) = retry_after_secs(said) {
        return Duration::from_secs(secs.clamp(1, TRIGGER_RETRY_AFTER_MOST_SECS)).max(interval);
    }
    let most = Duration::from_millis(WATCH_BACKOFF_MAX_MS as u64).max(interval);
    let grown = interval.saturating_mul(1u32 << attempt.saturating_sub(1).min(10)).min(most);
    (inner.config.backoff)(attempt.max(1)).max(grown)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::routines::{Emit, RoutineConfig, RoutineSupervisor};
    use pill_proto::integrations_exec::{SecretMap, REDACTED};
    use pill_proto::wire::NodeFrame;
    use pill_proto::{IdGen, NodeId, RoutineId};
    use std::os::unix::fs::PermissionsExt;

    const SOON: Duration = Duration::from_secs(20);
    const SECRET: &str = "tok_live_wavec_abcdef123456";

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pill-trig-{name}-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::canonicalize(dir).unwrap()
    }

    fn key(routine: &str) -> TriggerKey {
        TriggerKey { routine: routine.into(), integration: "example".into(), profile: "work".into(), trigger: "items.new".into() }
    }

    fn trigger_run(program: &str, argv: &[&str], kind: TriggerRunKind) -> IntegrationTriggerRun {
        IntegrationTriggerRun {
            run: IntegrationRunSpec {
                integration_id: "example".into(),
                profile: "work".into(),
                program: program.into(),
                argv: argv.iter().map(|a| (*a).to_owned()).collect(),
                secret_envs: vec!["EX_TOKEN".into()],
                ..IntegrationRunSpec::default()
            },
            integration_id: "example".into(),
            profile_id: "work".into(),
            trigger_id: "items.new".into(),
            kind,
            poll_interval_secs: 0,
            cursor_field: Some("at".into()),
            dedupe_key: Some("id".into()),
            cursor_epoch: String::new(),
            items_path: None,
            order: TriggerOrder::OldestFirst,
            empty_exit: None,
            params: BTreeMap::new(),
            param_specs: BTreeMap::new(),
            diff_fields: Vec::new(),
            match_filter: None,
            shared: false,
            require_jid_resolve: false,
            keep_fields: Vec::new(),
            adopt: Vec::new(),
        }
    }

    #[test]
    fn the_store_is_private_keeps_each_item_once_and_starts_afresh_on_a_reset() {
        let data = scratch("store");
        let store = TriggerStore::open(&data).unwrap();
        let mode = std::fs::metadata(TriggerStore::path(&data)).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "the store is this user's alone");
        let k = key("rtn_a");
        assert_eq!(store.start(&k, "", 1).unwrap(), TriggerState::default());
        store.record(&k, Some("c1"), &["id:1".into(), "id:2".into()], true, 2).unwrap();
        assert!(store.is_seen(&k, "id:1").unwrap() && !store.is_seen(&k, "id:3").unwrap());
        assert_eq!(store.start(&k, "", 3).unwrap(), TriggerState { cursor: Some("c1".into()), primed: true });
        // A record with no cursor keeps the one there.
        store.record(&k, None, &["id:3".into()], true, 4).unwrap();
        assert_eq!(store.start(&k, "", 5).unwrap().cursor.as_deref(), Some("c1"));
        // Reopened (the node restarted): all of it is still there.
        drop(store);
        let store = TriggerStore::open(&data).unwrap();
        assert!(store.is_seen(&k, "id:3").unwrap());
        // A reset: a new mark starts it afresh.
        assert_eq!(store.start(&k, "reset@9", 6).unwrap(), TriggerState::default());
        assert!(!store.is_seen(&k, "id:1").unwrap());
        // Another trigger of the same routine: the old one's state goes.
        store.record(&k, Some("c9"), &["id:9".into()], true, 7).unwrap();
        let other = TriggerKey { trigger: "other.event".into(), ..k.clone() };
        store.start(&other, "", 8).unwrap();
        assert_eq!(store.seen_count(&k).unwrap(), 0);
        // Removed: everything kept for the routine goes; another's stays.
        let b = key("rtn_b");
        store.start(&b, "", 9).unwrap();
        store.record(&b, Some("x"), &["id:1".into()], true, 9).unwrap();
        assert_eq!(store.clear_routine("rtn_a").unwrap(), 1);
        assert!(store.is_seen(&b, "id:1").unwrap());
        // Unused for long: forgotten.
        assert_eq!(store.prune_unused(9 + STATE_UNUSED_MS + 1).unwrap(), 1);
        assert!(!store.is_seen(&b, "id:1").unwrap());
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn the_seen_items_are_bounded_oldest_first() {
        let data = scratch("bounded");
        let store = TriggerStore::open(&data).unwrap();
        let k = key("rtn_c");
        store.start(&k, "", 1).unwrap();
        let first: Vec<String> = (0..TRIGGER_SEEN_MAX).map(|n| format!("id:{n}")).collect();
        store.record(&k, None, &first, true, 2).unwrap();
        store.record(&k, None, &["id:new-a".into(), "id:new-b".into()], true, 3).unwrap();
        assert_eq!(store.seen_count(&k).unwrap(), TRIGGER_SEEN_MAX);
        assert!(!store.is_seen(&k, "id:0").unwrap() && !store.is_seen(&k, "id:1").unwrap(), "the oldest went");
        assert!(store.is_seen(&k, "id:2").unwrap() && store.is_seen(&k, "id:new-b").unwrap());
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn a_first_run_only_takes_note_and_later_ones_pass_on_what_is_new_once() {
        let data = scratch("take");
        let store = TriggerStore::open(&data).unwrap();
        let run = trigger_run("ex", &[], TriggerRunKind::Poll);
        let k = key("rtn_d");
        let items = |ids: &[i64]| ids.iter().map(|n| serde_json::json!({ "id": n, "at": format!("c{n}") })).collect::<Vec<_>>();
        let priming = Taking::Priming { settle: false };
        assert_eq!(take_items(&store, &k, &run, items(&[1, 2]), priming, 1).unwrap(), (Vec::new(), false), "catching up: nothing passed on, and not caught up while it found something");
        assert_eq!(store.start(&k, "", 2).unwrap(), TriggerState { cursor: Some("c2".into()), primed: false });
        assert_eq!(take_items(&store, &k, &run, items(&[1, 2]), priming, 2).unwrap(), (Vec::new(), true), "nothing it had not seen: caught up");
        assert_eq!(store.start(&k, "", 2).unwrap(), TriggerState { cursor: Some("c2".into()), primed: true });
        let (lines, _) = take_items(&store, &k, &run, items(&[1, 2, 3, 3]), Taking::Live, 3).unwrap();
        assert_eq!(lines.len(), 1, "only the new one, once: {lines:?}");
        let event: NormalizedTriggerEvent = serde_json::from_str(&lines[0]).unwrap();
        assert_eq!((event.item_id.as_deref(), event.cursor.as_deref(), event.event_type.as_str()), (Some("3"), Some("c3"), "items.new"));
        // No id: known by its payload; a cursor read as a flag is never kept.
        let bare = IntegrationTriggerRun { dedupe_key: None, ..run.clone() };
        let same = || vec![serde_json::json!({ "text": "hello", "at": "-rf" })];
        assert_eq!(take_items(&store, &k, &bare, same(), Taking::Live, 4).unwrap().0.len(), 1);
        assert!(take_items(&store, &k, &bare, same(), Taking::Live, 5).unwrap().0.is_empty(), "the same payload is the same event");
        assert_eq!(store.start(&k, "", 6).unwrap().cursor.as_deref(), Some("c3"), "`-rf` never becomes the cursor");
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn a_polls_ending_is_read_as_items_a_rate_limit_or_a_failure() {
        let out = |code: Option<i32>, stdout: &str, stderr: &str, truncated: bool| IntegrationRunOutput { exit_code: code, stdout: stdout.into(), stdout_base64: None, stdout_spool: None, stdout_spool_error: None, stderr: stderr.into(), truncated, duration_ms: 1, live_view_url: None };
        let run = trigger_run("ex", &[], TriggerRunKind::Poll);
        assert_eq!(read_poll(&out(Some(0), "[{\"id\":1}]", "", false), &run).unwrap().len(), 1);
        assert_eq!(read_poll(&out(Some(0), "", "", false), &run).unwrap().len(), 0);
        assert!(matches!(read_poll(&out(Some(1), "", "HTTP 429: Retry-After: 30", false), &run), Err(PollMiss::RateLimited(_))));
        let Err(PollMiss::Failed(why)) = read_poll(&out(Some(2), "", "no such repo", false), &run) else { panic!() };
        assert!(why.contains("code 2") && why.contains("no such repo"), "{why}");
        assert!(matches!(read_poll(&out(Some(0), "[{\"id\":1}", "", true), &run), Err(PollMiss::Failed(_))), "cut output is never read");
        // Cut: only stdout at the cap is told as too long.
        let Err(PollMiss::Failed(why)) = read_poll(&out(Some(0), &"x".repeat(EXEC_OUTPUT_MOST), "", true), &run) else { panic!() };
        assert_eq!(why, format!("the poll printed more than {EXEC_OUTPUT_MOST} bytes: its items were not read"));
        // Cut on a character's boundary just short of the cap: not at it.
        let Err(PollMiss::Failed(why)) = read_poll(&out(Some(0), &"x".repeat(EXEC_OUTPUT_MOST - 1), "", true), &run) else { panic!() };
        assert!(why.contains("truncated or incomplete") && !why.contains("printed more than"), "{why}");
        for stderr in ["", "warn"] {
            let Err(PollMiss::Failed(why)) = read_poll(&out(Some(0), "[{\"id\":1}", stderr, true), &run) else { panic!() };
            assert_eq!(why, format!("the poll's output was truncated or incomplete (limit {EXEC_OUTPUT_MOST} bytes): its items were not read"));
            assert!(!why.contains("printed more than"), "{why}");
        }
        assert!(matches!(read_poll(&out(Some(0), "not json", "", false), &run), Err(PollMiss::Failed(_))));
        // An envelope the trigger names, newest first: read and turned around.
        let stripe = IntegrationTriggerRun { items_path: Some("data".into()), order: TriggerOrder::NewestFirst, ..run.clone() };
        let page = "{\n  \"object\": \"list\",\n  \"data\": [\n    {\"id\": \"evt_2\"},\n    {\"id\": \"evt_1\"}\n  ]\n}\n";
        let items = read_poll(&out(Some(0), page, "", false), &stripe).unwrap();
        assert_eq!(items.iter().map(|i| i["id"].as_str().unwrap()).collect::<Vec<_>>(), ["evt_1", "evt_2"]);
        assert!(matches!(read_poll(&out(Some(0), page, "", false), &run), Err(PollMiss::Failed(_))), "an envelope with no items_path is not a page it reads");
        // A quiet ending its manifest names is an empty page; any other a failure.
        let said = "\u{1b}[0;31m✗\u{1b}[0m No result found for given query in project \"PROJ\"\n";
        assert!(matches!(read_poll(&out(Some(1), "\n", said, false), &run), Err(PollMiss::Failed(_))), "not named: a failure as before");
        let jira = IntegrationTriggerRun { empty_exit: Some(pill_proto::integrations_exec::TriggerEmptyExit { code: 1, stderr_contains: "No result found".into() }), ..run.clone() };
        assert_eq!(read_poll(&out(Some(1), "\n", said, false), &jira).unwrap(), Vec::<serde_json::Value>::new());
        let Err(PollMiss::Failed(why)) = read_poll(&out(Some(1), "", "Error: 401 Unauthorized", false), &jira) else { panic!() };
        assert!(why.contains("code 1") && why.contains("401"), "{why}");
        assert!(matches!(read_poll(&out(Some(2), "", said, false), &jira), Err(PollMiss::Failed(_))), "another code");
        assert!(matches!(read_poll(&out(Some(1), "", "HTTP 429: Retry-After: 30", false), &jira), Err(PollMiss::RateLimited(_))), "a rate limit still waits");
    }

    #[test]
    fn a_polls_items_are_read_from_its_envelope_and_turned_oldest_first() {
        let ids = |items: Vec<serde_json::Value>| items.iter().map(|i| i["id"].as_i64().unwrap()).collect::<Vec<_>>();
        let list = r#"{"object": "list", "has_more": false, "url": "/v1/events", "data": [{"id": 3}, {"id": 2}, {"id": 1}]}"#;
        assert_eq!(ids(poll_items(list, Some("data"), TriggerOrder::OldestFirst).unwrap()), [3, 2, 1], "as listed");
        assert_eq!(ids(poll_items(list, Some("data"), TriggerOrder::NewestFirst).unwrap()), [1, 2, 3], "newest first, turned around");
        let nested = r#"{"result": {"items": [{"id": 1}, {"id": 2}], "next": null}}"#;
        assert_eq!(ids(poll_items(nested, Some("result.items"), TriggerOrder::OldestFirst).unwrap()), [1, 2]);
        let indexed = r#"{"pages": [{"events": [{"id": 9}]}]}"#;
        assert_eq!(ids(poll_items(indexed, Some("pages.0.events"), TriggerOrder::OldestFirst).unwrap()), [9], "a part may be an array's index");
        assert!(poll_items(r#"{"data": []}"#, Some("data"), TriggerOrder::NewestFirst).unwrap().is_empty());
        assert!(poll_items("  \n", Some("data"), TriggerOrder::NewestFirst).unwrap().is_empty(), "nothing printed is no item");
        // No items_path: an array or JSON lines as before, turned around when newest first.
        assert_eq!(ids(poll_items("{\"id\": 2}\n{\"id\": 1}\n", None, TriggerOrder::NewestFirst).unwrap()), [1, 2]);
        assert_eq!(ids(poll_items("[{\"id\": 1}, {\"id\": 2}]", None, TriggerOrder::OldestFirst).unwrap()), [1, 2]);
        // What it cannot read fails the poll, saying why.
        let fails = |stdout: &str, path: &str, why: &str| {
            let said = poll_items(stdout, Some(path), TriggerOrder::OldestFirst).unwrap_err();
            assert!(said.contains(why), "{stdout} at {path}: {said}");
        };
        fails(r#"{"object": "list"}"#, "data", "has no `data`");
        fails(r#"{"result": {}}"#, "result.items", "has no `result.items`");
        fails(r#"{"data": {"id": 1}}"#, "data", "`data` of what the poll printed is not a JSON array");
        fails(r#"{"data": null}"#, "data", "is not a JSON array");
        fails(r#"{"data": [{"id": 1}, 2]}"#, "data", "item 1 at `data`");
        fails(r#"[{"id": 1}]"#, "data", "other than a JSON object");
        fails("{\"data\": [\n", "data", "not one JSON object");
        fails(r#"{"data": []}"#, "$.data", "not a dotted path");
        fails(r#"{"data": []}"#, "data..x", "not a dotted path");
    }

    #[test]
    fn a_newest_first_page_primes_on_its_newest_and_passes_on_a_whole_new_page_oldest_first_in_one_poll() {
        let data = scratch("newest");
        let store = TriggerStore::open(&data).unwrap();
        let mut run = trigger_run("stripe", &["events", "list", "--ending-before", "{cursor}"], TriggerRunKind::Poll);
        run.cursor_field = Some("id".into());
        run.items_path = Some("data".into());
        run.order = TriggerOrder::NewestFirst;
        let k = key("rtn_stripe");
        let page = |newest: u32, oldest: u32| {
            let data: Vec<serde_json::Value> = (oldest..=newest).rev().map(|n| serde_json::json!({ "id": format!("evt_{n:03}"), "object": "event" })).collect();
            serde_json::json!({ "object": "list", "has_more": false, "data": data }).to_string()
        };
        let priming = Taking::Priming { settle: false };
        // The first poll (no cursor): the newest page, e100..e1, all noted,
        // nothing passed on, the cursor on the newest.
        let items = poll_items(&page(100, 1), run.items_path.as_deref(), run.order).unwrap();
        assert_eq!(take_items(&store, &k, &run, items, priming, 1).unwrap(), (Vec::new(), false));
        assert_eq!(store.start(&k, "", 2).unwrap(), TriggerState { cursor: Some("evt_100".into()), primed: false }, "the newest, not the oldest");
        // `--ending-before evt_100`: nothing newer, so caught up, with none of the past passed on.
        let items = poll_items(&page(0, 1), run.items_path.as_deref(), run.order).unwrap();
        assert!(items.is_empty());
        assert_eq!(take_items(&store, &k, &run, items, priming, 3).unwrap(), (Vec::new(), true));
        assert_eq!(store.start(&k, "", 4).unwrap(), TriggerState { cursor: Some("evt_100".into()), primed: true });
        // Three new, listed newest first: all three passed on, oldest first,
        // and the cursor on the newest after this one poll.
        let items = poll_items(&page(103, 101), run.items_path.as_deref(), run.order).unwrap();
        let (lines, caught_up) = take_items(&store, &k, &run, items, Taking::Live, 5).unwrap();
        assert!(caught_up);
        let passed: Vec<String> = lines.iter().map(|l| serde_json::from_str::<NormalizedTriggerEvent>(l).unwrap().item_id.unwrap()).collect();
        assert_eq!(passed, ["evt_101", "evt_102", "evt_103"]);
        assert_eq!(store.start(&k, "", 6).unwrap().cursor.as_deref(), Some("evt_103"));
        // The same page again passes nothing on twice.
        let items = poll_items(&page(103, 101), run.items_path.as_deref(), run.order).unwrap();
        assert!(take_items(&store, &k, &run, items, Taking::Live, 7).unwrap().0.is_empty());
        let _ = std::fs::remove_dir_all(data);
    }

    // ------------------------------------------------- through the runner

    #[derive(Clone, Default)]
    struct Frames(Arc<Mutex<Vec<NodeFrame>>>);

    impl Frames {
        fn emit(&self) -> Emit {
            let me = self.clone();
            Arc::new(move |frame| me.0.lock().unwrap().push(frame))
        }

        fn all(&self) -> Vec<NodeFrame> {
            self.0.lock().unwrap().clone()
        }

        fn lines(&self) -> Vec<String> {
            self.all()
                .into_iter()
                .filter_map(|f| match f {
                    NodeFrame::RoutineWatchEvent(e) => Some(e.payloads),
                    _ => None,
                })
                .flatten()
                .collect()
        }

        fn reports(&self) -> Vec<RoutineWatchReport> {
            self.all()
                .into_iter()
                .filter_map(|f| match f {
                    NodeFrame::RoutineWatchState(s) => Some(s.report),
                    _ => None,
                })
                .collect()
        }

        async fn wait<T>(&self, what: &str, mut read: impl FnMut(&Frames) -> Option<T>) -> T {
            let by = std::time::Instant::now() + SOON;
            loop {
                if let Some(found) = read(self) {
                    return found;
                }
                assert!(std::time::Instant::now() < by, "waited for {what}; frames: {:#?}", self.all());
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        }
    }

    /// A node data folder with `program` installed as the integration's
    /// own, the profile keeping [`SECRET`] as `EX_TOKEN`, and a supervisor
    /// with short timings.
    async fn node_with(name: &str, program: &str, script: &str) -> (PathBuf, RoutineSupervisor) {
        let data = scratch(name);
        let runner = Runner { data: data.clone(), path: std::ffi::OsString::from("/usr/bin:/bin"), clipboard: Clipboard::Unavailable, mcp: None };
        std::fs::create_dir_all(runner.bin()).unwrap();
        let file = runner.bin().join(program);
        crate::test_files::write_executable(&file, script);
        let secrets = SecretMap(BTreeMap::from([("EX_TOKEN".to_owned(), SECRET.to_owned())]));
        let saved = runner.answer(IntegrationOp::ProfileSecretSet { integration_id: "example".into(), profile: "work".into(), secrets }).await;
        assert!(matches!(saved, IntegrationResult::SecretsSaved { .. }), "{saved:?}");
        let config = RoutineConfig {
            grace: Duration::from_millis(300),
            backoff: Arc::new(|attempt| Duration::from_millis(50 * u64::from(attempt))),
            debounce_min: Duration::from_millis(10),
            pipe_grace: Duration::from_millis(300),
            poll_least: Duration::from_millis(100),
            ..RoutineConfig::default()
        };
        let node: NodeId = IdGen::new().id(now_ms());
        (data.clone(), RoutineSupervisor::with_config(&data, node, config))
    }

    fn spec_of(routine: &RoutineId, run: IntegrationTriggerRun) -> RoutineWatchSpec {
        RoutineWatchSpec {
            routine: routine.clone(),
            script: RoutineWatchSpec::trigger_placeholder(),
            fingerprint: "fp-trigger".into(),
            content_sha256: None,
            debounce_ms: 10,
            coalesce: true,
            env: BTreeMap::new(),
            restart_nonce: 0,
            integration: Some(run),
        }
    }

    /// A poll that prints items 1..n-1 on its nth call (item 1 on the
    /// first two), each carrying the profile's secret, and notes its
    /// arguments: its second poll finds nothing new, so it is caught up.
    const POLL: &str = "#!/bin/sh\necho \"$*\" >> \"$EX_STATE/args\"\nn=$(( $(wc -l < \"$EX_STATE/args\") - 1 ))\n[ $n -lt 1 ] && n=1\ni=1\nwhile [ $i -le $n ]; do echo \"{\\\"id\\\": $i, \\\"at\\\": \\\"c$i\\\", \\\"token\\\": \\\"$EX_TOKEN\\\"}\"; i=$((i+1)); done\n";

    #[tokio::test]
    async fn a_poll_takes_note_first_then_passes_on_each_new_item_once_scrubbed_from_its_cursor() {
        let (data, sup) = node_with("poll", "ex-poll", POLL).await;
        let state = data.join("state");
        std::fs::create_dir_all(&state).unwrap();
        let mut run = trigger_run("ex-poll", &["list", "--since", "{cursor}", "--json"], TriggerRunKind::Poll);
        run.run.profile_env = BTreeMap::from([("EX_STATE".to_owned(), state.to_string_lossy().into_owned())]);
        let routine: RoutineId = IdGen::new().id(now_ms());
        let frames = Frames::default();
        sup.sync(vec![spec_of(&routine, run)], frames.emit()).await;
        // The first two polls catch up (item 1, then nothing new); the
        // next pass on 2, then 3, each once.
        let lines = frames.wait("two new items", |f| Some(f.lines()).filter(|l| l.len() >= 2)).await;
        let events: Vec<NormalizedTriggerEvent> = lines.iter().map(|l| serde_json::from_str(l).unwrap()).collect();
        assert_eq!(events[0].item_id.as_deref(), Some("2"), "{lines:?}");
        assert_eq!(events[1].item_id.as_deref(), Some("3"), "{lines:?}");
        for line in &lines {
            assert!(!line.contains(SECRET) && line.contains(REDACTED), "the profile's secret never leaves the node: {line}");
        }
        let args = std::fs::read_to_string(state.join("args")).unwrap();
        let calls: Vec<&str> = args.lines().collect();
        assert_eq!(calls[0], "list --json", "no cursor yet: the flag that takes it goes with it");
        assert_eq!(calls[1], "list --since c1 --json", "{args}");
        assert!(frames.reports().iter().any(|r| matches!(r, RoutineWatchReport::Running { .. })));
        sup.sync(Vec::new(), frames.emit()).await;
        frames.wait("it stopped", |f| f.reports().iter().any(|r| matches!(r, RoutineWatchReport::Stopped { .. })).then_some(())).await;
        // Its state outlives it, kept as this user's alone.
        let store = TriggerStore::open(&data).unwrap();
        assert!(store.is_seen(&TriggerKey { routine: routine.to_string(), integration: "example".into(), profile: "work".into(), trigger: "items.new".into() }, "id:3").unwrap());
        let _ = std::fs::remove_dir_all(data);
    }

    /// A fake `wacli` as a live store is: `messages list --after T` lists
    /// the messages after T (in `old`, then `new` and `later` once their
    /// `.on` marks exist), oldest first, two to a page; every `--cursor=`
    /// continuation is refused (the sync wrote since); `contacts resolve`
    /// knows one LID's phone number. Each message line: `ID TIME CHAT`.
    const WACLI: &str = r#"#!/bin/sh
echo "$*" >> "$EX_STATE/args"
case "$*" in
  *"contacts resolve"*) echo '{"success":true,"data":[{"input":"111@lid","jid":"15551234567@s.whatsapp.net","phone":"15551234567","lid":"111@lid","resolved":true}]}'; exit 0 ;;
  *--cursor=*) echo "archive changed since cursor; restart the read" >&2; exit 1 ;;
esac
after=""
prev=""
for word in "$@"; do
  [ "$prev" = "--after" ] && after="$word"
  prev="$word"
done
files="$EX_STATE/old"
[ -f "$EX_STATE/new.on" ] && files="$files $EX_STATE/new"
[ -f "$EX_STATE/later.on" ] && files="$files $EX_STATE/later"
cat $files | sort -k2,2 -s | awk -v a="$after" '$2 > a' > "$EX_STATE/sel"
count=$(grep -c . "$EX_STATE/sel")
more=false
[ "$count" -gt 2 ] && more=true
msgs=$(head -n 2 "$EX_STATE/sel" | awk '{printf "%s{\"ChatJID\":\"%s\",\"MsgID\":\"%s\",\"SenderJID\":\"%s\",\"Timestamp\":\"%s\",\"FromMe\":false,\"Text\":\"%s\"}", (NR>1?",":""), $3, $1, $3, $2, $1}')
echo "{\"success\":true,\"data\":{\"messages\":[$msgs],\"page\":{\"has_more\":$more,\"next_cursor\":\"c1\"}}}"
"#;

    #[tokio::test]
    async fn whatsapps_new_messages_page_by_time_past_a_refused_cursor_and_never_take_the_past() {
        let (data, sup) = node_with("wacli", "wacli", WACLI).await;
        let state = data.join("state");
        std::fs::create_dir_all(&state).unwrap();
        let t0 = now_ms().div_euclid(1000);
        let at = |offset: i64| wacli::utc_text(t0 + offset);
        // Three messages there before the trigger began: more than a page.
        std::fs::write(state.join("old"), format!("O1 {} 222@s.whatsapp.net\nO2 {} 222@s.whatsapp.net\nO3 {} 222@s.whatsapp.net\n", at(-300), at(-200), at(-100))).unwrap();
        // New ones: three within one second (a full page that does not
        // move on), then one a second later; then one more.
        std::fs::write(state.join("new"), format!("N1 {s} 111@lid\nN2 {s} 222@s.whatsapp.net\nN3 {s} 222@s.whatsapp.net\nN4 {t} 222@s.whatsapp.net\n", s = at(5), t = at(6))).unwrap();
        std::fs::write(state.join("later"), format!("N5 {} 222@s.whatsapp.net\n", at(7))).unwrap();
        let mut run = trigger_run("wacli", &["--json", "messages", "list", "--asc", "--limit", "200", "--after", "{cursor}"], TriggerRunKind::Stream);
        run.run.integration_id = "wacli".into();
        run.run.secret_envs = Vec::new();
        run.integration_id = "wacli".into();
        run.trigger_id = wacli::MESSAGES_TRIGGER.into();
        run.cursor_field = Some("created_at".into());
        run.run.profile_env = BTreeMap::from([("EX_STATE".to_owned(), state.to_string_lossy().into_owned())]);
        assert!(wacli::tails_store(&run));
        let routine: RoutineId = IdGen::new().id(now_ms());
        let frames = Frames::default();
        sup.sync(vec![spec_of(&routine, run)], frames.emit()).await;
        // Primed and reading: nothing from before it began, however many reads.
        frames.wait("a few reads", |_| std::fs::read_to_string(state.join("args")).ok().filter(|a| a.matches("messages list").count() >= 3).map(|_| ())).await;
        assert!(frames.lines().is_empty(), "the past was passed on: {:?}", frames.lines());
        std::fs::write(state.join("new.on"), b"").unwrap();
        let ids = |f: &Frames| f.lines().iter().map(|l| serde_json::from_str::<NormalizedTriggerEvent>(l).unwrap().item_id.unwrap()).collect::<Vec<_>>();
        frames.wait("the new messages", |f| ids(f).contains(&"N4".to_owned()).then_some(())).await;
        // Every later read re-reads the rewound window (more than a page,
        // all seen) and still finds the next one.
        std::fs::write(state.join("later.on"), b"").unwrap();
        frames.wait("the later message", |f| ids(f).contains(&"N5".to_owned()).then_some(())).await;
        let seen_reads = std::fs::read_to_string(state.join("args")).unwrap().matches("messages list").count();
        frames.wait("more reads", |_| std::fs::read_to_string(state.join("args")).ok().filter(|a| a.matches("messages list").count() >= seen_reads + 6).map(|_| ())).await;
        let passed = ids(&frames);
        let mut unique = passed.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), passed.len(), "a message passed on twice: {passed:?}");
        assert!(passed.iter().all(|id| id.starts_with('N')), "the past was passed on: {passed:?}");
        for id in ["N1", "N2", "N4", "N5"] {
            assert!(passed.contains(&id.to_owned()), "{id} missing: {passed:?}");
        }
        let n4 = passed.iter().position(|id| id == "N4").unwrap();
        assert!(passed.iter().position(|id| id == "N1").unwrap() < n4, "oldest first: {passed:?}");
        let lines = frames.lines();
        let n1: NormalizedTriggerEvent = lines.iter().map(|l| serde_json::from_str::<NormalizedTriggerEvent>(l).unwrap()).find(|e| e.item_id.as_deref() == Some("N1")).unwrap();
        assert_eq!(n1.payload["chat_jid"], "15551234567@s.whatsapp.net");
        assert_eq!(n1.payload["chat_lid"], "111@lid");
        let args = std::fs::read_to_string(state.join("args")).unwrap();
        // It never read from before it began, and tried wacli's cursor for
        // the crowded second before stepping past it.
        let floor = at(0);
        for line in args.lines().filter(|l| l.contains("messages list")) {
            let after = line.split_whitespace().skip_while(|w| *w != "--after").nth(1).unwrap();
            assert!(after >= floor.as_str(), "a read from before the trigger began: {line}");
            assert!(line.starts_with("--json messages list --asc --limit 200 --after "), "{line}");
        }
        assert!(args.contains("--cursor=c1"), "{args}");
        sup.sync(Vec::new(), frames.emit()).await;
        frames.wait("it stopped", |f| f.reports().iter().any(|r| matches!(r, RoutineWatchReport::Stopped { .. })).then_some(())).await;
        let _ = std::fs::remove_dir_all(data);
    }

    /// A stream that prints two events (one twice), a line that is not
    /// JSON, then a child that sleeps on in its group.
    const STREAM: &str = "#!/bin/sh\necho \"$*\" >> \"$EX_STATE/args\"\necho '{\"id\": 1, \"at\": \"s1\"}'\necho 'not json'\necho \"{\\\"id\\\": 2, \\\"at\\\": \\\"s2\\\", \\\"token\\\": \\\"$EX_TOKEN\\\"}\"\necho '{\"id\": 1, \"at\": \"s1\"}'\nsleep 30 &\necho $! > \"$EX_STATE/child\"\nwait\n";

    #[tokio::test]
    async fn a_stream_passes_each_event_on_once_scrubbed_and_its_whole_group_ends_when_stopped() {
        let (data, sup) = node_with("stream", "ex-stream", STREAM).await;
        let state = data.join("state");
        std::fs::create_dir_all(&state).unwrap();
        let mut run = trigger_run("ex-stream", &["watch", "--after", "{cursor}"], TriggerRunKind::Stream);
        run.run.profile_env = BTreeMap::from([("EX_STATE".to_owned(), state.to_string_lossy().into_owned())]);
        let routine: RoutineId = IdGen::new().id(now_ms());
        let frames = Frames::default();
        sup.sync(vec![spec_of(&routine, run)], frames.emit()).await;
        let lines = frames.wait("both events", |f| Some(f.lines()).filter(|l| l.len() >= 2)).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        let lines_after = frames.lines();
        assert_eq!(lines_after.len(), 2, "each event once, and no line that is not JSON: {lines_after:?}");
        assert!(lines.iter().all(|l| !l.contains(SECRET)), "{lines:?}");
        assert!(lines[1].contains(REDACTED), "{lines:?}");
        assert_eq!(std::fs::read_to_string(state.join("args")).unwrap().trim(), "watch", "no cursor yet");
        let pid = sup.watcher_pid(&routine).await.expect("it runs");
        let child: i32 = frames
            .wait("the child's pid", |_| std::fs::read_to_string(state.join("child")).ok().and_then(|t| t.trim().parse().ok()))
            .await;
        sup.sync(Vec::new(), frames.emit()).await;
        frames.wait("it stopped", |f| f.reports().iter().any(|r| matches!(r, RoutineWatchReport::Stopped { .. })).then_some(())).await;
        assert!(!crate::routines::group_alive(pid as i32), "its group is gone");
        // SAFETY: signal 0 only asks whether the process is there.
        assert!(unsafe { libc::kill(child, 0) } != 0, "what it started is gone too");
        let _ = std::fs::remove_dir_all(data);
    }

    #[tokio::test]
    async fn a_stream_started_again_reads_on_from_its_cursor_and_never_says_an_event_twice() {
        // Exits at once: started again after its backoff.
        let script = "#!/bin/sh\necho \"$*\" >> \"$EX_STATE/args\"\necho '{\"id\": 7, \"at\": \"s7\"}'\nexit 3\n";
        let (data, sup) = node_with("stream-again", "ex-again", script).await;
        let state = data.join("state");
        std::fs::create_dir_all(&state).unwrap();
        let mut run = trigger_run("ex-again", &["watch", "--after", "{cursor}"], TriggerRunKind::Stream);
        run.run.profile_env = BTreeMap::from([("EX_STATE".to_owned(), state.to_string_lossy().into_owned())]);
        let routine: RoutineId = IdGen::new().id(now_ms());
        let frames = Frames::default();
        sup.sync(vec![spec_of(&routine, run)], frames.emit()).await;
        frames
            .wait("it is parked after repeated failures", |f| {
                f.all().iter().any(|frame| matches!(frame, NodeFrame::RoutineWatchState(s) if s.parked)).then_some(())
            })
            .await;
        assert_eq!(frames.lines().len(), 1, "the same event once across its restarts");
        let args = std::fs::read_to_string(state.join("args")).unwrap();
        let calls: Vec<&str> = args.lines().collect();
        assert_eq!(calls[0], "watch");
        assert!(calls[1..].iter().all(|c| *c == "watch --after s7"), "{args}");
        let failed = frames.reports().into_iter().find_map(|r| match r {
            RoutineWatchReport::Failed { error, .. } => Some(error),
            _ => None,
        });
        assert!(failed.is_some_and(|e| e.contains("code 3")));
        sup.stop_all().await;
        let _ = std::fs::remove_dir_all(data);
    }

    #[tokio::test]
    async fn a_trigger_whose_program_is_blocked_or_missing_fails_without_running() {
        let (data, sup) = node_with("refused", "ex-poll", POLL).await;
        let mut run = trigger_run("ex-missing", &["list"], TriggerRunKind::Poll);
        run.run.blocked_subcommands = vec![vec!["list".into()]];
        let routine: RoutineId = IdGen::new().id(now_ms());
        let frames = Frames::default();
        sup.sync(vec![spec_of(&routine, run)], frames.emit()).await;
        let error = frames
            .wait("a failure", |f| {
                f.reports().into_iter().find_map(|r| match r {
                    RoutineWatchReport::Failed { error, .. } => Some(error),
                    _ => None,
                })
            })
            .await;
        assert!(error.contains("not installed") || error.contains("blocked"), "{error}");
        sup.stop_all().await;
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn a_cursor_naming_a_path_is_never_kept_and_a_long_id_is_kept_hashed() {
        let none = EscapeOptions::default();
        for bad in ["/etc/passwd", "~/x", "a/../b", "file:/x", "x=/etc", "-rf", ""] {
            assert!(!cursor_ok(bad, none), "{bad:?}");
        }
        assert!(cursor_ok("2026-12-15T09:00:00Z", none) && cursor_ok("evt_123", none) && cursor_ok("https://api.example.com/next?page=2", none));
        let data = scratch("keys");
        let store = TriggerStore::open(&data).unwrap();
        let run = trigger_run("ex", &[], TriggerRunKind::Poll);
        let k = key("rtn_k");
        let item = |at: &str| vec![serde_json::json!({ "id": "x".repeat(TRIGGER_KEY_MAX), "at": at })];
        let (lines, _) = take_items(&store, &k, &run, item("/etc/shadow"), Taking::Live, 1).unwrap();
        assert_eq!(lines.len(), 1);
        assert_eq!(store.start(&k, "", 2).unwrap().cursor, None, "a cursor naming a path is never kept");
        // An id too long to keep as it is: kept by its hash, never passed on twice.
        let event: NormalizedTriggerEvent = serde_json::from_str(&lines[0]).unwrap();
        let known = seen_key(&event);
        assert!(known.starts_with("idsha256:") && known.len() <= TRIGGER_KEY_MAX, "{known}");
        assert!(take_items(&store, &k, &run, item("c2"), Taking::Live, 3).unwrap().0.is_empty());
        assert_eq!(store.start(&k, "", 4).unwrap().cursor.as_deref(), Some("c2"));
        let _ = std::fs::remove_dir_all(data);
    }

    /// `#51068` N1: a cursor is held to the run's own switches and this
    /// machine's OS, exactly as the run it is given to: a bare `$NAME`
    /// where the manifest blocks one, a drive-relative `C:x` or a bare
    /// `%NAME%` where the host is Windows, is never kept.
    #[test]
    fn a_cursor_is_held_to_the_runs_switches_and_this_hosts_os() {
        let bare = EscapeOptions { block_bare_env_vars: true, ..EscapeOptions::default() };
        let windows = EscapeOptions { block_drive_relative: true, ..EscapeOptions::default() };
        for word in ["$HOME", "next=$TOKEN_FILE"] {
            assert!(cursor_ok(word, EscapeOptions::default()) && !cursor_ok(word, bare), "{word}");
        }
        for word in ["C:x", "c:Windows", "%USERPROFILE%", "at=%APPDATA%"] {
            assert!(cursor_ok(word, EscapeOptions::default()) && !cursor_ok(word, windows), "{word}");
        }
        for word in ["%USERPROFILE%\\x", "%TMP%/x"] {
            assert!(!cursor_ok(word, EscapeOptions::default()) && !cursor_ok(word, windows), "{word}");
        }
        assert!(cursor_ok("2026-12-15T09:00:00Z", windows) && cursor_ok("evt_123", bare));
        // A run's switches reach its cursors, on this machine's OS.
        let mut run = trigger_run("ex", &[], TriggerRunKind::Poll);
        assert_eq!(cursor_options(&run), EscapeOptions { block_drive_relative: cfg!(windows), ..EscapeOptions::default() });
        run.run.block_bare_env_vars = true;
        assert_eq!(cursor_options(&run), EscapeOptions { block_bare_env_vars: true, block_drive_relative: cfg!(windows), ..EscapeOptions::default() });
        let data = scratch("cursor-switches");
        let store = TriggerStore::open(&data).unwrap();
        let k = key("rtn_bare");
        let item = |id: &str, at: &str| vec![serde_json::json!({ "id": id, "at": at })];
        let _ = take_items(&store, &k, &run, item("a", "$HOME"), Taking::Live, 1).unwrap();
        assert_eq!(store.start(&k, "", 2).unwrap().cursor, None, "a bare variable never kept where the manifest blocks one");
        let _ = take_items(&store, &k, &run, item("b", "evt_2"), Taking::Live, 3).unwrap();
        assert_eq!(store.start(&k, "", 4).unwrap().cursor.as_deref(), Some("evt_2"));
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn a_poller_is_parked_after_five_failures_in_a_row_however_far_apart() {
        // No clock: failures a minute or more apart (a slow poll, a long
        // backoff) count the same; only a poll that worked starts again.
        let mut failures = Failures::default();
        for _ in 1..POLL_CRASH_CONSECUTIVE {
            assert!(!failures.poll_failed());
        }
        failures.clear();
        for n in 1..=POLL_CRASH_CONSECUTIVE {
            assert_eq!(failures.poll_failed(), n == POLL_CRASH_CONSECUTIVE, "failure {n}");
        }
    }

    /// A poll that pages oldest first, 100 at most, after `--since`, over
    /// as many items as `$EX_STATE/total` says (`t0001`, `t0002`...).
    const PAGES: &str = "#!/bin/sh\necho \"$*\" >> \"$EX_STATE/args\"\nsince=0\nwhile [ $# -gt 0 ]; do if [ \"$1\" = \"--since\" ]; then since=$(echo \"$2\" | sed 's/^t0*//'); [ -z \"$since\" ] && since=0; shift; fi; shift; done\ntotal=$(cat \"$EX_STATE/total\")\ni=$((since + 1)); n=0\nwhile [ $i -le $total ] && [ $n -lt 100 ]; do printf '{\"id\": %d, \"at\": \"t%04d\"}\\n' $i $i; i=$((i+1)); n=$((n+1)); done\n";

    #[tokio::test]
    async fn a_cursor_poll_catches_up_through_every_page_before_it_passes_anything_on() {
        let (data, sup) = node_with("pages", "ex-pages", PAGES).await;
        let state = data.join("state");
        std::fs::create_dir_all(&state).unwrap();
        std::fs::write(state.join("total"), "250").unwrap();
        let mut run = trigger_run("ex-pages", &["list", "--since", "{cursor}", "--limit", "100"], TriggerRunKind::Poll);
        run.run.profile_env = BTreeMap::from([("EX_STATE".to_owned(), state.to_string_lossy().into_owned())]);
        let routine: RoutineId = IdGen::new().id(now_ms());
        let frames = Frames::default();
        sup.sync(vec![spec_of(&routine, run)], frames.emit()).await;
        // Pages 1-100, 101-200, 201-250, then nothing new: caught up.
        let args = frames
            .wait("four polls", |_| {
                let args = std::fs::read_to_string(state.join("args")).unwrap_or_default();
                (args.lines().count() >= 5).then_some(args)
            })
            .await;
        let calls: Vec<&str> = args.lines().collect();
        assert_eq!(calls[0], "list --limit 100");
        assert_eq!(&calls[1..4], ["list --since t0100 --limit 100", "list --since t0200 --limit 100", "list --since t0250 --limit 100"]);
        assert!(frames.lines().is_empty(), "nothing from before it was turned on: {:?}", frames.lines());
        // A new one: passed on, alone.
        std::fs::write(state.join("total"), "251").unwrap();
        let lines = frames.wait("the new item", |f| Some(f.lines()).filter(|l| !l.is_empty())).await;
        tokio::time::sleep(Duration::from_millis(400)).await;
        let lines_after = frames.lines();
        assert_eq!(lines_after.len(), 1, "{lines_after:?}");
        let event: NormalizedTriggerEvent = serde_json::from_str(&lines[0]).unwrap();
        assert_eq!(event.item_id.as_deref(), Some("251"));
        sup.stop_all().await;
        let _ = std::fs::remove_dir_all(data);
    }

    /// A list API that pages newest first, as Stripe's `events list` does:
    /// one pretty-printed `{"object": "list", "data": [...]}` object over
    /// as many events as `$EX_STATE/total` says (`e0001`, `e0002`...); with
    /// no `--ending-before`, the newest 100; with one, the 100 at most just
    /// newer than it. Newest first, always.
    const NEWEST_FIRST: &str = r##"#!/bin/sh
echo "$*" >> "$EX_STATE/args"
before=""
while [ $# -gt 0 ]; do if [ "$1" = "--ending-before" ]; then before=$(echo "$2" | sed 's/^e0*//'); [ -z "$before" ] && before=0; shift; fi; shift; done
total=$(cat "$EX_STATE/total")
if [ -z "$before" ]; then hi=$total; lo=$((total - 99)); [ $lo -lt 1 ] && lo=1; else lo=$((before + 1)); hi=$((before + 100)); [ $hi -gt $total ] && hi=$total; fi
printf '{\n  "object": "list",\n  "has_more": false,\n  "url": "/v1/events",\n  "data": ['
i=$hi; sep=""
while [ $i -ge $lo ]; do printf '%s\n    {"id": "e%04d", "object": "event", "type": "payment_intent.succeeded", "created": %d}' "$sep" $i $i; sep=","; i=$((i - 1)); done
printf '\n  ]\n}\n'
"##;

    #[tokio::test]
    async fn a_newest_first_envelope_poll_primes_on_its_newest_and_passes_on_each_new_page_oldest_first() {
        let (data, sup) = node_with("newest-first", "ex-list", NEWEST_FIRST).await;
        let state = data.join("state");
        std::fs::create_dir_all(&state).unwrap();
        std::fs::write(state.join("total"), "150").unwrap();
        let mut run = trigger_run("ex-list", &["events", "list", "--ending-before", "{cursor}", "--limit", "100"], TriggerRunKind::Poll);
        run.cursor_field = Some("id".into());
        run.items_path = Some("data".into());
        run.order = TriggerOrder::NewestFirst;
        run.run.profile_env = BTreeMap::from([("EX_STATE".to_owned(), state.to_string_lossy().into_owned())]);
        let routine: RoutineId = IdGen::new().id(now_ms());
        let frames = Frames::default();
        sup.sync(vec![spec_of(&routine, run)], frames.emit()).await;
        // The newest page (e0150..e0051), then nothing newer than e0150:
        // caught up once a third poll has begun (polls never overlap).
        let args = frames
            .wait("three polls", |_| {
                let args = std::fs::read_to_string(state.join("args")).unwrap_or_default();
                (args.lines().count() >= 3).then_some(args)
            })
            .await;
        let calls: Vec<&str> = args.lines().collect();
        assert_eq!(calls[0], "events list --limit 100", "no cursor yet: the newest page");
        assert_eq!(calls[1], "events list --ending-before e0150 --limit 100", "the cursor is the newest it saw, never the oldest");
        assert_eq!(calls[2], calls[1], "nothing newer: it stays");
        assert!(frames.lines().is_empty(), "nothing from before it was turned on: {:?}", frames.lines());
        // Three new, in one poll: each passed on once, oldest first.
        std::fs::write(state.join("total"), "153").unwrap();
        let lines = frames.wait("the three new events", |f| Some(f.lines()).filter(|l| l.len() >= 3)).await;
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert_eq!(frames.lines().len(), 3, "each once: {:?}", frames.lines());
        let passed: Vec<String> = lines.iter().map(|l| serde_json::from_str::<NormalizedTriggerEvent>(l).unwrap().item_id.unwrap()).collect();
        assert_eq!(passed, ["e0151", "e0152", "e0153"], "oldest first");
        let args = std::fs::read_to_string(state.join("args")).unwrap();
        assert_eq!(args.lines().last(), Some("events list --ending-before e0153 --limit 100"), "the cursor reached the newest in one poll: {args}");
        sup.stop_all().await;
        let _ = std::fs::remove_dir_all(data);
    }

    // ------------------------------------------------- Trigger Engine v2

    fn filter(clauses: serde_json::Value) -> Option<pill_proto::TriggerMatchFilter> {
        Some(serde_json::from_value(serde_json::json!({ "clauses": clauses })).unwrap())
    }

    fn param(pattern: Option<&str>, flag: Option<&str>) -> pill_proto::integrations_exec::TriggerParamSpec {
        pill_proto::integrations_exec::TriggerParamSpec {
            kind: pill_proto::integrations_exec::TriggerParamKind::String,
            description: String::new(),
            required: false,
            pattern: pattern.map(str::to_owned),
            max_len: None,
            flag: flag.map(str::to_owned),
        }
    }

    /// A poll of `result` for a change of `status` or `driver.name`.
    fn ride_run() -> IntegrationTriggerRun {
        IntegrationTriggerRun {
            cursor_field: None,
            dedupe_key: Some("uuid".into()),
            items_path: Some("result".into()),
            diff_fields: vec!["status".into(), "driver.name".into()],
            ..trigger_run("ex", &["rides", "status"], TriggerRunKind::Poll)
        }
    }

    fn payloads(lines: &[String]) -> Vec<serde_json::Value> {
        lines.iter().map(|l| serde_json::from_str::<NormalizedTriggerEvent>(l).unwrap().payload).collect()
    }

    /// One poll that printed `stdout`, taken as `poll_once` takes it.
    fn polled(store: &TriggerStore, k: &TriggerKey, run: &IntegrationTriggerRun, stdout: &str) -> Vec<String> {
        let out = IntegrationRunOutput { exit_code: Some(0), stdout: stdout.into(), stdout_base64: None, stdout_spool: None, stdout_spool_error: None, stderr: String::new(), truncated: false, duration_ms: 1, live_view_url: None };
        let state = store.start(k, &state_epoch(run), 1).unwrap();
        take_state(store, k, run, read_state(&out, run).unwrap(), state.primed, 1).unwrap()
    }

    #[test]
    fn a_state_is_noted_first_and_passed_on_only_when_a_watched_field_changes() {
        let data = scratch("diff");
        let store = TriggerStore::open(&data).unwrap();
        let (k, run) = (key("rtn_ride"), ride_run());
        check_run(&run).unwrap();
        let ride = |status: &str, driver: Option<&str>, eta: u32| serde_json::json!({ "ok": true, "result": { "uuid": "r1", "status": status, "driver": driver.map(|name| serde_json::json!({ "name": name })), "eta": eta } }).to_string();
        assert!(polled(&store, &k, &run, r#"{"result": null}"#).is_empty(), "the first poll takes note");
        assert!(polled(&store, &k, &run, r#"{"result": null}"#).is_empty(), "nothing now, as before");
        // From nothing to a ride.
        let lines = polled(&store, &k, &run, &ride("Dispatching", None, 9));
        let event: NormalizedTriggerEvent = serde_json::from_str(&lines[0]).unwrap();
        assert_eq!((lines.len(), event.item_id.as_deref(), event.event_type.as_str(), event.cursor), (1, Some("r1"), "items.new", None));
        assert_eq!((&event.payload["change"], &event.payload["previous"]), (&"changed".into(), &serde_json::json!({ "status": null, "driver.name": null })));
        assert_eq!(event.payload["current"], serde_json::json!({ "status": "Dispatching", "driver.name": null }));
        assert_eq!(event.payload["changed_fields"], serde_json::json!(["status"]));
        assert_eq!(event.payload["snapshot"]["eta"], 9, "all of it, as it is now");
        // A field nobody watches changes at every poll, and is no event.
        assert!(polled(&store, &k, &run, &ride("Dispatching", None, 8)).is_empty());
        // Two at once; then back again, which is a change too.
        let both = payloads(&polled(&store, &k, &run, &ride("EnRoute", Some("Ada"), 7)));
        assert_eq!(both[0]["changed_fields"], serde_json::json!(["driver.name", "status"]));
        assert_eq!(payloads(&polled(&store, &k, &run, &ride("Dispatching", Some("Ada"), 6)))[0]["previous"]["status"], "EnRoute");
        // Kept across a restart of the node; the end of the ride is a change.
        drop(store);
        let store = TriggerStore::open(&data).unwrap();
        assert!(polled(&store, &k, &run, &ride("Dispatching", Some("Ada"), 5)).is_empty(), "never said twice");
        let ended = payloads(&polled(&store, &k, &run, r#"{"result": null}"#));
        assert_eq!((&ended[0]["current"]["status"], &ended[0]["snapshot"]), (&serde_json::Value::Null, &serde_json::Value::Null));
        // Nothing printed says nothing of the state.
        assert!(polled(&store, &k, &run, " \n").is_empty());
        assert!(polled(&store, &k, &run, r#"{"result": null}"#).is_empty(), "and changed nothing");
        // A reset takes note afresh; a removed routine leaves nothing.
        let reset = IntegrationTriggerRun { cursor_epoch: "reset@9".into(), ..run.clone() };
        assert!(polled(&store, &k, &reset, &ride("OnTrip", None, 1)).is_empty());
        assert_eq!(store.snapshots(&k).unwrap().len(), 1);
        store.clear_routine("rtn_ride").unwrap();
        assert!(store.snapshots(&k).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn a_list_of_states_is_told_apart_by_its_key() {
        let data = scratch("diff-list");
        let store = TriggerStore::open(&data).unwrap();
        let k = key("rtn_builds");
        let run = IntegrationTriggerRun { items_path: None, dedupe_key: Some("id".into()), diff_fields: vec!["state".into()], ..ride_run() };
        let list = |of: &[(u32, &str)]| serde_json::Value::from(of.iter().map(|(id, state)| serde_json::json!({ "id": id, "state": state })).collect::<Vec<_>>()).to_string();
        assert!(polled(&store, &k, &run, &list(&[(1, "ok"), (2, "running")])).is_empty());
        let changed = polled(&store, &k, &run, &list(&[(2, "failed"), (1, "ok"), (3, "queued"), (3, "ok")]));
        let said = payloads(&changed);
        assert_eq!(said.len(), 2, "one that changed, one that is new, the same one listed twice once: {changed:?}");
        assert_eq!((&said[0]["snapshot"]["id"], &said[0]["previous"]["state"], &said[0]["current"]["state"]), (&2.into(), &"running".into(), &"failed".into()));
        assert_eq!((&said[1]["snapshot"]["id"], &said[1]["previous"], &said[1]["current"]["state"]), (&3.into(), &serde_json::Value::Null, &"queued".into()));
        assert_eq!((&said[0]["change"], &said[1]["change"]), (&"changed".into(), &"added".into()));
        // No longer listed: said once, by its id, with what it was.
        let removed = polled(&store, &k, &run, &list(&[(1, "ok"), (3, "queued")]));
        let event: NormalizedTriggerEvent = serde_json::from_str(&removed[0]).unwrap();
        assert_eq!((removed.len(), event.item_id.as_deref()), (1, Some("2")));
        assert_eq!(event.payload, serde_json::json!({ "change": "removed", "previous": { "state": "failed" }, "current": null, "changed_fields": ["state"], "snapshot": null }));
        // Nothing printed says nothing: a list read empty does.
        assert!(polled(&store, &k, &run, "").is_empty());
        assert_eq!(payloads(&polled(&store, &k, &run, "null")).iter().map(|p| p["change"].as_str().unwrap().to_owned()).collect::<Vec<_>>(), ["removed", "removed"], "an empty list written as null");
        assert!(polled(&store, &k, &run, "[]").is_empty());
        assert_eq!(payloads(&polled(&store, &k, &run, &list(&[(2, "failed")])))[0]["change"], "added", "back again");
        // An item is new whatever its watched fields hold.
        let bare = payloads(&polled(&store, &k, &run, r#"[{"id": 2, "state": "failed"}, {"id": 9}]"#));
        assert_eq!((bare.len(), &bare[0]["change"], &bare[0]["changed_fields"]), (1, &"added".into(), &serde_json::json!([])));
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn more_changes_than_one_poll_passes_on_come_with_the_next_ones_each_once() {
        let data = scratch("diff-many");
        let store = TriggerStore::open(&data).unwrap();
        let k = key("rtn_many");
        let run = IntegrationTriggerRun { items_path: None, dedupe_key: Some("id".into()), diff_fields: vec!["state".into()], ..ride_run() };
        assert!(polled(&store, &k, &run, "[]").is_empty());
        let page = serde_json::Value::from((0..TRIGGER_ITEMS_PER_POLL_MAX as u32 + 5).map(|id| serde_json::json!({ "id": id, "state": "new" })).collect::<Vec<_>>()).to_string();
        for page in [page.as_str(), "[]"] {
            let first = polled(&store, &k, &run, page);
            let rest = polled(&store, &k, &run, page);
            assert_eq!((first.len(), rest.len(), polled(&store, &k, &run, page).len()), (TRIGGER_ITEMS_PER_POLL_MAX, 5, 0));
            let ids: BTreeSet<_> = first.iter().chain(&rest).map(|l| serde_json::from_str::<NormalizedTriggerEvent>(l).unwrap().item_id.unwrap()).collect();
            assert_eq!(ids.len(), TRIGGER_ITEMS_PER_POLL_MAX + 5);
        }
        assert!(store.snapshots(&k).unwrap().is_empty(), "nothing kept of what is gone");
        // A filter that leaves the removals out still has them noted.
        let quiet = IntegrationTriggerRun { match_filter: filter(serde_json::json!([{ "field": "change", "op": "not_eq", "value": "removed" }])), ..run };
        assert_eq!(polled(&store, &k, &quiet, r#"[{"id": 1, "state": "a"}]"#).len(), 1);
        assert!(polled(&store, &k, &quiet, "[]").is_empty() && store.snapshots(&k).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn an_item_known_by_several_fields_is_an_event_again_when_one_of_them_changes() {
        let data = scratch("composite");
        let store = TriggerStore::open(&data).unwrap();
        let k = key("rtn_composite");
        let run = IntegrationTriggerRun { dedupe_key: Some("id+at".into()), ..trigger_run("ex", &[], TriggerRunKind::Poll) };
        let take = |id: u32, at: &str| take_items(&store, &k, &run, vec![serde_json::json!({ "id": id, "at": at })], Taking::Live, 1).unwrap().0;
        store.start(&k, &state_epoch(&run), 1).unwrap();
        assert_eq!((take(1, "t1").len(), take(1, "t1").len(), take(1, "t2").len(), take(2, "t2").len()), (1, 0, 1, 1));
        // Its key changed from `id` alone: what was read is noted afresh,
        // never all said again.
        assert_ne!(state_epoch(&run), state_epoch(&IntegrationTriggerRun { dedupe_key: Some("id".into()), ..run.clone() }));
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn what_is_no_state_fails_the_poll_and_changes_nothing() {
        let run = ride_run();
        let read = |stdout: &str, run: &IntegrationTriggerRun| read_state(&IntegrationRunOutput { exit_code: Some(0), stdout: stdout.into(), stdout_base64: None, stdout_spool: None, stdout_spool_error: None, stderr: String::new(), truncated: false, duration_ms: 1, live_view_url: None }, run);
        for (stdout, why) in [
            (r#"{"ok": false, "error": {"code": "auth"}}"#, "has no `result`"),
            (r#"{"result": "gone"}"#, "neither a JSON object, null nor an array"),
            (r#"{"result": [1]}"#, "item 0"),
            (r#"[{"result": null}]"#, "other than a JSON object"),
            ("{\"result\": null}\n{\"result\": null}", "not one JSON value"),
        ] {
            let Err(PollMiss::Failed(said)) = read(stdout, &run) else { panic!("{stdout}") };
            assert!(said.contains(why), "{stdout}: {said}");
        }
        assert_eq!(read("", &run).unwrap(), StateRead::Nothing);
        let data = scratch("diff-bad");
        let store = TriggerStore::open(&data).unwrap();
        let k = key("rtn_bad");
        store.start(&k, "", 1).unwrap();
        let take = |run: &IntegrationTriggerRun, items: Vec<serde_json::Value>| take_state(&store, &k, run, StateRead::Many(items), true, 1);
        assert!(take(&run, vec![serde_json::json!({ "uuid": "a" }), serde_json::json!({ "status": "x" })]).unwrap_err().contains("item 1") );
        assert!(take(&IntegrationTriggerRun { dedupe_key: None, ..run.clone() }, vec![serde_json::json!({})]).unwrap_err().contains("no dedupe_key"));
        assert!(take(&run, vec![serde_json::json!({ "uuid": "a" }); TRIGGER_SNAPSHOTS_MAX + 1]).unwrap_err().contains("at most 1000"));
        assert!(store.snapshots(&k).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn a_change_too_long_to_pass_on_goes_without_its_snapshot() {
        let data = scratch("diff-long");
        let store = TriggerStore::open(&data).unwrap();
        let (k, run) = (key("rtn_long"), ride_run());
        polled(&store, &k, &run, r#"{"result": null}"#);
        let long = serde_json::json!({ "result": { "status": "EnRoute", "route": "x".repeat(ROUTINE_PAYLOAD_MAX) } }).to_string();
        let lines = polled(&store, &k, &run, &long);
        assert!(lines[0].len() < ROUTINE_PAYLOAD_MAX);
        let said = &payloads(&lines)[0];
        assert_eq!((&said["current"]["status"], &said["snapshot"], &said["snapshot_dropped"]), (&"EnRoute".into(), &serde_json::Value::Null, &true.into()));
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn an_event_its_filter_does_not_match_is_noted_and_never_passed_on() {
        let data = scratch("filter");
        let store = TriggerStore::open(&data).unwrap();
        let k = key("rtn_filter");
        let run = IntegrationTriggerRun { match_filter: filter(serde_json::json!([{ "field": "chat", "op": "eq", "value": "ada" }])), ..trigger_run("ex", &[], TriggerRunKind::Poll) };
        let items = |of: &[(i64, &str)]| of.iter().map(|(id, chat)| serde_json::json!({ "id": id, "at": format!("c{id}"), "chat": chat })).collect::<Vec<_>>();
        let (lines, _) = take_items(&store, &k, &run, items(&[(1, "eve"), (2, "ada"), (3, "eve")]), Taking::Live, 1).unwrap();
        assert_eq!(payloads(&lines).iter().map(|p| p["id"].as_i64().unwrap()).collect::<Vec<_>>(), [2]);
        assert_eq!(store.start(&k, "", 2).unwrap().cursor.as_deref(), Some("c3"), "the cursor passes what was left out");
        // The filter changed: what it left out is not brought back.
        let all = IntegrationTriggerRun { match_filter: None, ..run };
        assert!(take_items(&store, &k, &all, items(&[(1, "eve"), (3, "eve")]), Taking::Live, 3).unwrap().0.is_empty());

        // A change of state is read by its filter as it is passed on, and
        // one left out is still the state the next is compared with.
        let k = key("rtn_filter_ride");
        let run = IntegrationTriggerRun { match_filter: filter(serde_json::json!([{ "field": "current.status", "op": "eq", "value": "Arrived" }, { "field": "changed_fields", "op": "contains", "value": "status" }])), ..ride_run() };
        let ride = |status: &str| serde_json::json!({ "result": { "status": status } }).to_string();
        assert!(polled(&store, &k, &run, &ride("Dispatching")).is_empty());
        assert!(polled(&store, &k, &run, &ride("EnRoute")).is_empty());
        let said = payloads(&polled(&store, &k, &run, &ride("Arrived")));
        assert_eq!((said.len(), &said[0]["previous"]["status"]), (1, &"EnRoute".into()));
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn a_runs_parameters_are_held_to_their_rules_here_too_and_another_scope_starts_afresh() {
        let mut run = trigger_run("ex", &["list", "--repo", "{param:repo}", "--since", "{cursor}"], TriggerRunKind::Poll);
        assert_eq!(state_epoch(&IntegrationTriggerRun { cursor_epoch: "reset@5".into(), ..trigger_run("ex", &[], TriggerRunKind::Poll) }), "reset@5", "one with no scope keeps the state it had");
        run.param_specs = BTreeMap::from([("repo".to_owned(), param(Some("[a-z]+/[a-z]+"), Some("--repo")))]);
        let with = |value: &str| IntegrationTriggerRun { params: BTreeMap::from([("repo".to_owned(), value.to_owned())]), ..run.clone() };
        assert_eq!(args_of(&with("octo/app"), "c1").unwrap(), ["list", "--repo", "octo/app", "--since", "c1"]);
        assert_eq!(args_of(&run, "").unwrap(), ["list"]);
        // A hub that sent one anyway: refused before anything runs.
        for bad in ["octo/app/x", "xocto/app\n", "--exec=x", "../x", "/etc/x", "octo/app --web", "a\0b", ""] {
            assert!(args_of(&with(bad), "c1").is_err() && check_run(&with(bad)).is_err(), "{bad:?}");
        }
        assert!(check_run(&IntegrationTriggerRun { params: BTreeMap::from([("host".to_owned(), "x".to_owned())]), ..run.clone() }).is_err(), "one no one declared");
        assert!(check_run(&IntegrationTriggerRun { diff_fields: vec!["a".into()], ..run.clone() }).is_err(), "a state has no cursor");
        assert!(check_run(&IntegrationTriggerRun { diff_fields: vec!["a..b".into()], ..ride_run() }).is_err());
        assert!(check_run(&IntegrationTriggerRun { kind: TriggerRunKind::Stream, ..ride_run() }).is_err());

        let data = scratch("scope");
        let store = TriggerStore::open(&data).unwrap();
        let k = key("rtn_scope");
        let (one, other) = (with("octo/app"), with("octo/api"));
        store.start(&k, &state_epoch(&one), 1).unwrap();
        store.record(&k, Some("c9"), &["id:9".into()], true, 1).unwrap();
        assert_eq!(store.start(&k, &state_epoch(&one), 2).unwrap(), TriggerState { cursor: Some("c9".into()), primed: true });
        assert_eq!(store.start(&k, &state_epoch(&other), 3).unwrap(), TriggerState::default(), "never one repository's cursor for another's");
        assert!(!store.is_seen(&k, "id:9").unwrap());
        let _ = std::fs::remove_dir_all(data);
    }

    /// `P2-2`: a first poll that printed nothing took note of nothing, so
    /// what the next one finds was there already; one that says it found
    /// nothing (`empty_exit`, null, `[]`) is an empty baseline.
    #[test]
    fn a_first_poll_that_prints_nothing_is_no_baseline_and_a_quiet_ending_is_an_empty_one() {
        let data = scratch("diff-first");
        let store = TriggerStore::open(&data).unwrap();
        let list = IntegrationTriggerRun {
            items_path: None,
            dedupe_key: Some("id".into()),
            diff_fields: vec!["state".into()],
            empty_exit: Some(pill_proto::integrations_exec::TriggerEmptyExit { code: 1, stderr_contains: "No result found".into() }),
            ..ride_run()
        };
        let quiet = |store: &TriggerStore, k: &TriggerKey, run: &IntegrationTriggerRun| {
            let out = IntegrationRunOutput { exit_code: Some(1), stdout: "\n".into(), stdout_base64: None, stdout_spool: None, stdout_spool_error: None, stderr: "No result found".into(), truncated: false, duration_ms: 1, live_view_url: None };
            let state = store.start(k, &state_epoch(run), 1).unwrap();
            take_state(store, k, run, read_state(&out, run).unwrap(), state.primed, 1).unwrap()
        };
        let changes = |lines: Vec<String>| payloads(&lines).iter().map(|p| p["change"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
        let two = r#"[{"id": 1, "state": "a"}, {"id": 2, "state": "a"}]"#;

        // Blank, twice, then a list: noted, none of it announced as new.
        let k = key("rtn_blank");
        assert!(polled(&store, &k, &list, "").is_empty() && polled(&store, &k, &list, " \n").is_empty());
        assert!(!store.start(&k, &state_epoch(&list), 1).unwrap().primed, "still to take note");
        assert!(polled(&store, &k, &list, two).is_empty(), "what was there already is never passed on");
        // The one thing of a trigger that lists nothing, the same way.
        let k = key("rtn_blank_one");
        assert!(polled(&store, &k, &ride_run(), "").is_empty());
        assert!(polled(&store, &k, &ride_run(), r#"{"result": {"status": "EnRoute"}}"#).is_empty(), "a ride already under way");

        // Said to be empty: a baseline, so what comes next is new.
        let k = key("rtn_quiet");
        assert!(quiet(&store, &k, &list).is_empty() && quiet(&store, &k, &list).is_empty());
        assert_eq!(changes(polled(&store, &k, &list, two)), ["added", "added"]);
        // Drained the same way: each one gone, once; back again, new again.
        assert_eq!(changes(quiet(&store, &k, &list)), ["removed", "removed"]);
        assert!(quiet(&store, &k, &list).is_empty() && polled(&store, &k, &list, "[]").is_empty());
        assert_eq!(changes(polled(&store, &k, &list, two)), ["added", "added"]);
        assert!(polled(&store, &k, &list, "").is_empty() && polled(&store, &k, &list, two).is_empty(), "blank removes nothing");
        let _ = std::fs::remove_dir_all(data);
    }

    /// Numbers that read back a hair off what was printed are no change,
    /// poll after poll; one that did change is. Whether any does is up to
    /// serde_json's `float_roundtrip`, which a dependency of the node's may
    /// turn on for all of it: with it on (as here when this was written) none
    /// does, and this holds either way; without it, some of these do.
    #[test]
    fn a_number_that_reads_back_a_hair_off_is_no_change() {
        let data = scratch("diff-floats");
        let store = TriggerStore::open(&data).unwrap();
        let run = IntegrationTriggerRun { items_path: None, dedupe_key: None, diff_fields: vec!["n".into(), "deep".into()], ..ride_run() };
        let k = key("rtn_floats");
        let page = |n: f64| serde_json::json!({ "n": n, "deep": { "z": [n], "a": 1 } });
        for at in 0..200u32 {
            for n in [1e-9 + f64::from(at) * 4.99e-9, 1e12 + f64::from(at) * 4.99e12 + 0.123] {
                take_state(&store, &k, &run, StateRead::One(page(n)), false, 1).unwrap();
                assert!(take_state(&store, &k, &run, StateRead::One(page(n)), true, 1).unwrap().is_empty(), "{n:e} is what it was");
            }
        }
        assert_eq!(take_state(&store, &k, &run, StateRead::One(page(2.5)), true, 1).unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn a_state_kept_for_a_trigger_with_no_row_yet_makes_its_row() {
        let data = scratch("diff-row");
        let store = TriggerStore::open(&data).unwrap();
        let k = key("rtn_row");
        store.record_snapshots(&k, &[("id:1".into(), &WatchedFields::from([("a".into(), 1.into())]))], &[], 1).unwrap();
        assert_eq!((store.start(&k, "", 2).unwrap().primed, store.snapshots(&k).unwrap().len()), (true, 1), "caught up, and never pruned for having no row");
        let _ = std::fs::remove_dir_all(data);
    }

    /// WhatsApp's store with 70 new messages once `$EX_STATE/on` holds their
    /// time, each from someone known by LID: `N@lid` is the number `1555N`.
    /// `contacts resolve` fails while `$EX_STATE/down` is there.
    const WACLI_MANY: &str = r#"#!/bin/sh
echo "$*" >> "$EX_STATE/args"
case "$*" in
  *"contacts resolve"*)
    [ -f "$EX_STATE/down" ] && { echo "store is locked" >&2; exit 1; }
    shift 3; sep=""; printf '{"success":true,"data":['
    for lid in "$@"; do printf '%s{"input":"%s","jid":"1555%s@s.whatsapp.net","lid":"%s","resolved":true}' "$sep" "$lid" "${lid%@lid}" "$lid"; sep=","; done
    echo ']}'; exit 0 ;;
esac
[ -f "$EX_STATE/on" ] || { echo '{"success":true,"data":{"messages":[],"page":{"has_more":false}}}'; exit 0; }
at=$(cat "$EX_STATE/on"); i=1; sep=""
printf '{"success":true,"data":{"messages":['
while [ $i -le 70 ]; do printf '%s{"ChatJID":"%s@lid","MsgID":"M%s","SenderJID":"%s@lid","Timestamp":"%s","FromMe":false,"Text":"hi"}' "$sep" $i $i $i "$at"; sep=","; i=$((i+1)); done
echo '],"page":{"has_more":false}}}'
"#;

    /// `P2-1`: a filter on whom a message is from finds it however many LIDs
    /// a read holds, and a resolve that fails loses nothing: the read is
    /// made again. With no such filter the messages go on as they are.
    #[tokio::test]
    async fn a_filter_on_a_jid_never_loses_a_message_whose_lid_was_not_asked_for() {
        let (data, sup) = node_with("wacli-many", "wacli", WACLI_MANY).await;
        let run_in = |state: &Path, clauses: serde_json::Value| {
            std::fs::create_dir_all(state).unwrap();
            let mut run = trigger_run("wacli", &["--json", "messages", "list", "--after", "{cursor}"], TriggerRunKind::Stream);
            run.run.integration_id = "wacli".into();
            run.run.secret_envs = Vec::new();
            run.integration_id = "wacli".into();
            run.trigger_id = wacli::MESSAGES_TRIGGER.into();
            run.cursor_field = Some("created_at".into());
            run.run.profile_env = BTreeMap::from([("EX_STATE".to_owned(), state.to_string_lossy().into_owned())]);
            run.match_filter = filter(clauses);
            run
        };
        let store = TriggerStore::open(&data).unwrap();
        let runner = Runner { data: data.clone(), path: std::ffi::OsString::from("/usr/bin:/bin"), clipboard: Clipboard::Unavailable, mcp: None };
        let resolves = |state: &Path| std::fs::read_to_string(state.join("args")).unwrap().lines().filter(|l| l.contains("contacts resolve")).map(|l| l.matches("@lid").count()).collect::<Vec<_>>();
        let now = wacli::utc_text(now_ms().div_euclid(1000));

        let state = data.join("filtered");
        let run = run_in(&state, serde_json::json!([{ "field": "chat_jid", "op": "eq", "value": "155570@s.whatsapp.net" }]));
        let k = key("rtn_from");
        assert!(poll_once(&runner, &store, &k, &run, 0).await.unwrap().0.is_empty(), "it began");
        std::fs::write(state.join("down"), "").unwrap();
        std::fs::write(state.join("on"), &now).unwrap();
        let Err(PollMiss::Failed(why)) = poll_once(&runner, &store, &k, &run, 0).await else { panic!("the read fails") };
        assert!(why.contains("contacts resolve") && why.contains("store is locked"), "{why}");
        assert_eq!(store.seen_count(&k).unwrap(), 0, "nothing noted: nothing lost");
        std::fs::remove_file(state.join("down")).unwrap();
        let (lines, _) = poll_once(&runner, &store, &k, &run, 0).await.unwrap();
        assert_eq!(payloads(&lines).iter().map(|p| p["id"].as_str().unwrap().to_owned()).collect::<Vec<_>>(), ["M70"], "the 70th LID was asked for too");
        assert_eq!(resolves(&state), [64, 64, 6], "the one that failed, then every LID, 64 at a time");
        assert!(poll_once(&runner, &store, &k, &run, 0).await.unwrap().0.is_empty(), "once");
        assert_eq!(resolves(&state).len(), 3, "and none asked for again");

        // Nothing reads a JID: a resolve that fails holds nothing back.
        let state = data.join("plain");
        let run = run_in(&state, serde_json::json!([{ "field": "is_from_me", "op": "eq", "value": false }]));
        let k = key("rtn_all");
        poll_once(&runner, &store, &k, &run, 0).await.unwrap();
        std::fs::write(state.join("down"), "").unwrap();
        std::fs::write(state.join("on"), &now).unwrap();
        let (lines, _) = poll_once(&runner, &store, &k, &run, 0).await.unwrap();
        assert_eq!((lines.len(), payloads(&lines)[0]["chat_jid"].as_str()), (70, Some("1@lid")));
        assert_eq!(resolves(&state), [64], "and no more is asked of what just failed");
        sup.stop_all().await;
        let _ = std::fs::remove_dir_all(data);
    }

    /// Wave 1A Review 2 Note 1: a watcher several share reads no filter of
    /// its own, so the hub says when one of theirs reads an address. A
    /// resolve that fails is then tried again with nothing noted as seen,
    /// where the raw LID would have passed every filter by for good.
    #[tokio::test]
    async fn a_shared_watcher_told_a_filter_reads_a_jid_retries_a_failed_resolve_and_notes_nothing() {
        let (data, sup) = node_with("wacli-shared", "wacli", WACLI_MANY).await;
        let run_in = |state: &Path, require_jid_resolve: bool| {
            std::fs::create_dir_all(state).unwrap();
            let mut run = trigger_run("wacli", &["--json", "messages", "list", "--after", "{cursor}"], TriggerRunKind::Stream);
            run.run.integration_id = "wacli".into();
            run.run.secret_envs = Vec::new();
            run.integration_id = "wacli".into();
            run.trigger_id = wacli::MESSAGES_TRIGGER.into();
            run.cursor_field = Some("created_at".into());
            run.run.profile_env = BTreeMap::from([("EX_STATE".to_owned(), state.to_string_lossy().into_owned())]);
            (run.shared, run.require_jid_resolve) = (true, require_jid_resolve);
            assert!(run.match_filter.is_none());
            run
        };
        let store = TriggerStore::open(&data).unwrap();
        let runner = Runner { data: data.clone(), path: std::ffi::OsString::from("/usr/bin:/bin"), clipboard: Clipboard::Unavailable, mcp: None };
        let now = wacli::utc_text(now_ms().div_euclid(1000));
        let by_chat = filter(serde_json::json!([{ "field": "chat_jid", "op": "eq", "value": "155570@s.whatsapp.net" }])).unwrap();
        let read = |lines: &[String]| lines.iter().map(|l| serde_json::from_str::<NormalizedTriggerEvent>(l).unwrap()).filter(|e| by_chat.matches(e)).filter_map(|e| e.item_id).collect::<Vec<_>>();

        let state = data.join("told");
        let run = run_in(&state, true);
        let k = key("rtn_shared");
        assert!(poll_once(&runner, &store, &k, &run, 0).await.unwrap().0.is_empty(), "it began");
        std::fs::write(state.join("down"), "").unwrap();
        std::fs::write(state.join("on"), &now).unwrap();
        for _ in 0..2 {
            let Err(PollMiss::Failed(why)) = poll_once(&runner, &store, &k, &run, 0).await else { panic!("the read fails") };
            assert!(why.contains("contacts resolve"), "{why}");
            assert_eq!(store.seen_count(&k).unwrap(), 0, "nothing noted: nothing lost");
        }
        std::fs::remove_file(state.join("down")).unwrap();
        let (lines, _) = poll_once(&runner, &store, &k, &run, 0).await.unwrap();
        assert_eq!((lines.len(), read(&lines)), (70, vec!["M70".to_owned()]), "every message, and the one the hub's filter waits for by its number");

        // Not told: the messages go on as they are, as they always did.
        let state = data.join("untold");
        let run = run_in(&state, false);
        let k = key("rtn_untold");
        poll_once(&runner, &store, &k, &run, 0).await.unwrap();
        std::fs::write(state.join("down"), "").unwrap();
        std::fs::write(state.join("on"), &now).unwrap();
        let (lines, _) = poll_once(&runner, &store, &k, &run, 0).await.unwrap();
        assert_eq!((lines.len(), read(&lines)), (70, Vec::new()));
        sup.stop_all().await;
        let _ = std::fs::remove_dir_all(data);
    }

    /// A trigger that goes on under another watcher passes on what is new
    /// since, never what the one before did; another scope's state, or one
    /// taken already, is left alone.
    #[test]
    fn a_watcher_goes_on_from_the_one_before_it_and_takes_nothing_of_another_scope() {
        let data = scratch("adopt");
        let store = TriggerStore::open(&data).unwrap();
        let items = |of: std::ops::RangeInclusive<i64>| of.map(|id| serde_json::json!({ "id": id, "at": format!("c{id}") })).collect::<Vec<_>>();
        let from = pill_proto::wire::TriggerStateFrom { routine: "rtn_a".into(), profile_id: "work".into(), cursor_epoch: "reset@1".into() };
        let first = IntegrationTriggerRun { cursor_epoch: "reset@1".into(), ..trigger_run("ex", &["{cursor}"], TriggerRunKind::Poll) };
        let next = IntegrationTriggerRun { cursor_epoch: "subscriptions@9".into(), profile_id: "ipr_1".into(), adopt: vec![from], ..first.clone() };
        let (a, b) = (TriggerKey::of("rtn_a", &first), TriggerKey::of("rtn_b", &next));
        store.start(&a, &state_epoch(&first), 1).unwrap();
        take_items(&store, &a, &first, items(1..=3), Taking::Priming { settle: true }, 1).unwrap();
        // What it had of its own, from before, goes.
        store.start(&b, &state_epoch(&next), 1).unwrap();
        take_items(&store, &b, &next, items(1..=1), Taking::Live, 1).unwrap();

        // Another repository's state is not this one's.
        let other = IntegrationTriggerRun { params: BTreeMap::from([("repo".to_owned(), "o/x".to_owned())]), ..next.clone() };
        assert!(!adopt(&store, "rtn_b", &other).unwrap());
        assert!(adopt(&store, "rtn_b", &next).unwrap());
        assert_eq!(store.start(&b, &state_epoch(&next), 2).unwrap(), TriggerState { cursor: Some("c3".into()), primed: true });
        let (lines, _) = take_items(&store, &b, &next, items(2..=4), Taking::Live, 3).unwrap();
        assert_eq!(payloads(&lines).iter().map(|p| p["id"].as_i64().unwrap()).collect::<Vec<_>>(), [4]);
        assert_eq!(store.seen_count(&a).unwrap(), 0, "moved, not copied");
        // Told again (its node started again): there is nothing to take, and
        // what it has stands.
        assert!(!adopt(&store, "rtn_b", &next).unwrap());
        assert_eq!(store.start(&b, &state_epoch(&next), 4).unwrap().cursor.as_deref(), Some("c4"));

        // The last state of a poll for its changes moves too.
        let ride = ride_run();
        let k = TriggerKey::of("rtn_ride", &ride);
        polled(&store, &k, &ride, r#"{"result": {"status": "EnRoute"}}"#);
        let after = IntegrationTriggerRun { cursor_epoch: "subscriptions@9".into(), adopt: vec![pill_proto::wire::TriggerStateFrom { routine: "rtn_ride".into(), profile_id: ride.profile_id.clone(), cursor_epoch: ride.cursor_epoch.clone() }], ..ride };
        assert!(adopt(&store, "rtn_ride2", &after).unwrap());
        let said = payloads(&polled(&store, &TriggerKey::of("rtn_ride2", &after), &after, r#"{"result": {"status": "Arrived"}}"#));
        assert_eq!((said.len(), &said[0]["previous"]["status"]), (1, &"EnRoute".into()));
        let _ = std::fs::remove_dir_all(data);
    }

    /// Handed on twice before its node ran any of it, or once it ran the
    /// first: what is kept is found where it is, the oldest first.
    #[test]
    fn a_trigger_handed_on_twice_is_found_wherever_its_node_left_it() {
        let from = |routine: &str, epoch: &str| pill_proto::wire::TriggerStateFrom { routine: routine.into(), profile_id: "work".into(), cursor_epoch: epoch.into() };
        let item = |id: i64| vec![serde_json::json!({ "id": id, "at": format!("c{id}") })];
        let base = trigger_run("ex", &["{cursor}"], TriggerRunKind::Poll);
        let second = IntegrationTriggerRun { cursor_epoch: "b".into(), adopt: vec![from("rtn_a", "")], ..base.clone() };
        let third = IntegrationTriggerRun { cursor_epoch: "c".into(), adopt: vec![from("rtn_a", ""), from("rtn_b", "b")], ..base.clone() };
        for ran_second in [false, true] {
            let data = scratch("adopt-twice");
            let store = TriggerStore::open(&data).unwrap();
            let k = TriggerKey::of("rtn_a", &base);
            store.start(&k, "", 1).unwrap();
            take_items(&store, &k, &base, item(1), Taking::Priming { settle: true }, 1).unwrap();
            if ran_second {
                assert!(adopt(&store, "rtn_b", &second).unwrap());
                take_items(&store, &TriggerKey::of("rtn_b", &second), &second, item(2), Taking::Live, 2).unwrap();
            }
            assert!(adopt(&store, "rtn_c", &third).unwrap(), "{ran_second}");
            let at = if ran_second { "c2" } else { "c1" };
            assert_eq!(store.start(&TriggerKey::of("rtn_c", &third), "c", 3).unwrap(), TriggerState { cursor: Some(at.into()), primed: true }, "{ran_second}");
            assert!(!adopt(&store, "rtn_c", &third).unwrap(), "once");
            // Back under the first's own id, whichever ran meanwhile.
            let back = IntegrationTriggerRun { adopt: vec![from("rtn_a", ""), from("rtn_b", "b"), from("rtn_c", "c")], ..base.clone() };
            assert!(adopt(&store, "rtn_a", &back).unwrap());
            assert!(!adopt(&store, "rtn_a", &back).unwrap(), "there already: it stands");
            assert_eq!(store.start(&k, "", 4).unwrap().cursor.as_deref(), Some(at));
            let _ = std::fs::remove_dir_all(data);
        }
    }

    /// 200 events at once: more than a frame holds.
    const FLOOD: &str = "#!/bin/sh\ni=1\nwhile [ $i -le 200 ]; do echo \"{\\\"id\\\": $i, \\\"at\\\": \\\"c$i\\\"}\"; i=$((i+1)); done\nsleep 30\n";

    #[tokio::test]
    async fn a_shared_trigger_passes_a_flood_on_whole() {
        let (data, sup) = node_with("flood", "ex-flood", FLOOD).await;
        let mut run = trigger_run("ex-flood", &["watch"], TriggerRunKind::Stream);
        run.shared = true;
        let routine: RoutineId = IdGen::new().id(now_ms());
        let frames = Frames::default();
        sup.sync(vec![spec_of(&routine, run.clone())], frames.emit()).await;
        let lines = frames.wait("every event", |f| Some(f.lines()).filter(|l| l.len() >= 200)).await;
        let ids: Vec<i64> = payloads(&lines).iter().map(|p| p["id"].as_i64().unwrap()).collect();
        assert_eq!(ids, (1..=200).collect::<Vec<_>>(), "each once, in order");
        assert!(frames.all().iter().all(|f| !matches!(f, NodeFrame::RoutineWatchEvent(e) if e.dropped > 0)));
        assert!(check_run(&IntegrationTriggerRun { match_filter: filter(serde_json::json!([{ "field": "id", "op": "eq", "value": 1 }])), ..run }).unwrap_err().contains("the hub's to read"));
        sup.stop_all().await;
        let _ = std::fs::remove_dir_all(data);
    }

    /// Prints the state in `$EX_STATE/now`, the profile's secret in it.
    const STATUS: &str = "#!/bin/sh\necho \"$*\" >> \"$EX_STATE/args\"\nprintf '{\"ok\": true, \"result\": {\"uuid\": \"r1\", \"status\": \"%s\", \"n\": %d, \"token\": \"%s\"}}' \"$(cat \"$EX_STATE/now\")\" \"$(wc -l < \"$EX_STATE/args\")\" \"$EX_TOKEN\"\n";

    #[tokio::test]
    async fn a_state_polled_through_the_runner_passes_on_its_changes_alone_scrubbed_with_its_parameter_filled() {
        let (data, sup) = node_with("status", "ex-status", STATUS).await;
        let state = data.join("state");
        std::fs::create_dir_all(&state).unwrap();
        std::fs::write(state.join("now"), "Dispatching").unwrap();
        let mut run = IntegrationTriggerRun { run: trigger_run("ex-status", &["rides", "status", "--for", "{param:who}", "--json"], TriggerRunKind::Poll).run, ..ride_run() };
        run.param_specs = BTreeMap::from([("who".to_owned(), param(None, Some("--for")))]);
        run.params = BTreeMap::from([("who".to_owned(), "ada b; $(id)".to_owned())]);
        run.run.profile_env = BTreeMap::from([("EX_STATE".to_owned(), state.to_string_lossy().into_owned())]);
        let routine: RoutineId = IdGen::new().id(now_ms());
        let frames = Frames::default();
        sup.sync(vec![spec_of(&routine, run)], frames.emit()).await;
        let calls = |state: &Path| std::fs::read_to_string(state.join("args")).unwrap_or_default().lines().count();
        frames.wait("a few polls", |_| (calls(&state) >= 4).then_some(())).await;
        assert!(frames.lines().is_empty(), "nothing changed: {:?}", frames.lines());
        // Whole, as a rename is: never read half written.
        std::fs::write(state.join("next"), "EnRoute").unwrap();
        std::fs::rename(state.join("next"), state.join("now")).unwrap();
        let lines = frames.wait("the change", |f| Some(f.lines()).filter(|l| !l.is_empty())).await;
        let seen = calls(&state);
        frames.wait("a few more polls", |_| (calls(&state) >= seen + 3).then_some(())).await;
        assert_eq!(frames.lines().len(), 1, "once: {:?}", frames.lines());
        assert!(!lines[0].contains(SECRET) && lines[0].contains(REDACTED), "{lines:?}");
        assert_eq!(payloads(&lines)[0]["previous"]["status"], "Dispatching");
        let args = std::fs::read_to_string(state.join("args")).unwrap();
        assert!(args.lines().all(|l| l == "rides status --for ada b; $(id) --json"), "one argument, read by no shell: {args}");
        sup.stop_all().await;
        let _ = std::fs::remove_dir_all(data);
    }

    #[tokio::test]
    async fn a_run_sent_with_a_parameter_it_may_not_have_never_starts() {
        let (data, sup) = node_with("bad-param", "ex-status", STATUS).await;
        let mut run = trigger_run("ex-status", &["list", "--repo", "{param:repo}"], TriggerRunKind::Poll);
        run.param_specs = BTreeMap::from([("repo".to_owned(), param(Some("[a-z]+"), Some("--repo")))]);
        run.params = BTreeMap::from([("repo".to_owned(), "--exec=x".to_owned())]);
        let routine: RoutineId = IdGen::new().id(now_ms());
        let frames = Frames::default();
        sup.sync(vec![spec_of(&routine, run)], frames.emit()).await;
        let error = frames
            .wait("a failure", |f| f.reports().into_iter().find_map(|r| match r {
                RoutineWatchReport::Failed { error, .. } => Some(error),
                _ => None,
            }))
            .await;
        assert!(error.contains("read as a flag"), "{error}");
        sup.stop_all().await;
        let _ = std::fs::remove_dir_all(data);
    }

    /// Read every two seconds, so a message is passed on within a few: the
    /// hub's own floor for a poll would alone take five.
    #[test]
    fn whatsapps_store_is_read_more_often_than_any_poll() {
        assert!(wacli::TAIL_EVERY <= Duration::from_secs(2) && wacli::TAIL_EVERY < Duration::from_secs(pill_proto::TRIGGER_POLL_LEAST_SECS));
    }
}
