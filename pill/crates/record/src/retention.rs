//! What the record lets go of as it ages.
//!
//! Five things grow without end otherwise:
//!
//! - **Command results** (`commands`), kept so a command sent again with
//!   the same id is answered from the first time and changes nothing. A
//!   caller retries within seconds or minutes; keeping a month is plenty.
//! - **Events** (`events`), the history. Off by default: the history of
//!   every row that is still in the record is what `events_of`, `since` and
//!   a member's catch-up read, so only the history of rows that have since
//!   been removed is let go.
//! - **Events of drafts let go** (`composer_draft.*`). A draft is written
//!   again every moment its member types, and says nothing in its events:
//!   while none is kept in its composer, those older than
//!   [`Retention::history_for`] go, whatever `events_for` says.
//! - **The long history of a row still in the record** (compaction). A row
//!   changed many times keeps its newest [`Retention::history_per_row`]
//!   events and everything newer than [`Retention::history_for`]; older
//!   churn goes. The row itself is the snapshot: what a client holds, and
//!   every catch-up, is read from the rows and their removal markers, never
//!   from `events`, so a client that boots cold or comes back after a month
//!   is brought up to exactly the record's rows. History a screen reads in
//!   full ([`HISTORY_KEPT`]: messages sent on a line, banked resets spent,
//!   dictation models asked for, a blanket approval set) is never compacted,
//!   nor is what says a registration's words were typed in its thread
//!   (`registry::TYPED`).
//! - **Old jobs and runs** (`r_job`, `r_run`), appended at every
//!   `job.start` and every routine's run. Each thread keeps its newest
//!   `reduce::job::JOBS_RETAINED` jobs and each routine its newest
//!   `reduce::routine::RUNS_RETAINED` runs (and a run its first day); an
//!   older one that has ended is retired: marked removed (`gone = 1`) at
//!   the revision it already has, its body cut to what names it. Only
//!   rows past what the feed holds of each are retired, and those it
//!   already tells devices are gone at that revision, so the change feed
//!   says exactly what it said, from every revision, and the record's
//!   revision does not move. Read by its id, a retired row is not there.
//!
//! What is never let go, whatever the cutoff:
//!
//! - anything at or after the record's current revision, so the record's
//!   revision and its next event number are what they were;
//! - a command applied at or after the cutoff (see [`command_floor`]);
//! - an event about a row that is still in the record (not `gone`);
//! - an event whose command's result is still kept, so a retried command is
//!   still answered with the events it made;
//! - the rows themselves (but retired jobs and runs, which become
//!   markers), and the markers of removed rows the change feed tells
//!   clients about.
//!
//! Each call removes at most `at_most` of each, oldest first, so a large
//! backlog is worked through in short transactions rather than one long
//! one that holds the writer.

use pill_proto::{EventKind, Millis, RowKind};
use rusqlite::{Connection, OptionalExtension};

use crate::schema;

/// A month: how long a command's result is kept for a retry by default.
pub const COMMANDS_KEPT: Millis = 30 * 24 * 60 * 60 * 1000;

/// Two weeks: how long the full history of a row still in the record is
/// kept by default before it is compacted to its newest events.
pub const HISTORY_KEPT_FOR: Millis = 14 * 24 * 60 * 60 * 1000;

/// How many of a live row's newest events compaction always keeps.
pub const HISTORY_PER_ROW: usize = 64;

/// Kinds of event a screen or the hub reads as a whole list, from a row's
/// history: never compacted. A thread's `thread.created` is when it was
/// made (`registry::created_at`): kept for as long as the thread is.
pub const HISTORY_KEPT: &[EventKind] = &[
    EventKind::ChannelSent,
    EventKind::AccountResetSpent,
    EventKind::DictationModelRequested,
    EventKind::DictationModelRemoved,
    EventKind::TtsModelRequested,
    EventKind::TtsModelRemoved,
    EventKind::ThreadCreated,
    // The In-app chat is read back from its thread's history whole
    // (`channel.in_app_feed`): the member's messages, what went out to him
    // and every tapback, edit and unsend on a line. Rare, small, and the
    // conversation itself.
    EventKind::ChannelInAppReceived,
    EventKind::ChannelInAppDelivered,
    EventKind::ChannelReacted,
    EventKind::ChannelEdited,
    EventKind::ChannelUnsent,
    // How a machine came to be there, and whether the member turned its
    // remote commands off: rare, and read back for a row from before it
    // always said so, where a history cut short is read as one that may
    // have said off (`remote::keep_said_off`).
    EventKind::NodePaired,
    EventKind::NodeJoined,
    EventKind::NodeRemoteCommandsSet,
    // When a device was paired, and what it was called: rare, and its row
    // keeps no time of either. A device in use writes `device.seen` every
    // few minutes, which would push both out of its newest events.
    EventKind::DevicePaired,
    EventKind::DeviceRenamed,
    // And what a machine was called, for the same reason: one connected
    // writes `node.seen` as often.
    EventKind::NodeRenamed,
    // A scope's blanket approval for public card links, turned on or off:
    // rare, and what tells an *Always* given before the member set it
    // himself from one that still counts (the hub's `cards::keep_always`).
    // His "off" let go of, a very old *Always* would turn it on again.
    EventKind::CardPublicLinksSet,
    // Who handed an item on last, when and with what words (the check-in's
    // `last_handed_on_by`, `hub::last_hold`): a busy item's hand-on let go
    // of, a worker's hand-back would read as placed by Hive. With it, what
    // says the hold it told of is over: the item came back from its park
    // (`hub::park_over`), or a wait went off it whole (`hub::outlived`).
    // Without those, its note would place it again, or the hand-on's old
    // words be said again. A few an item, and a purge scrubs their words
    // all the same.
    EventKind::ItemHeld,
    EventKind::ItemWoken,
    EventKind::WaitRemoved,
    // And what a hand-on is weighed against to tell whether an item lost its
    // claim since (`check_in::handed_on_since_lost`): without these, a
    // hand-on from before that claim would read as the newest word again,
    // and the check-in never name the item as needing recovery.
    EventKind::ItemClaimed,
    EventKind::ItemLeaseLapsed,
    EventKind::ItemClaimReclaimed,
];

/// Where compaction's walk over the rows' histories goes on from: the row
/// (kind, id) it stopped at, or the start.
pub(crate) type CompactFrom = Option<(String, String)>;

/// How many rows' histories one call reads the length of at a time.
const COMPACT_BATCH: i64 = 256;

/// The most events one call reads, in all, to find the rows with a long
/// history: a call reads a bounded part of the index and the next goes on
/// from there, so no call reads the whole history.
pub(crate) const COMPACT_SCAN: i64 = 250_000;

/// What [`crate::SqliteStore::prune`] lets go of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Retention {
    /// How long a command's result is kept for a retry. `None`: for ever.
    pub commands_for: Option<Millis>,
    /// How long the history of a removed row is kept. `None`: for ever.
    pub events_for: Option<Millis>,
    /// How long the full history of a row still in the record is kept;
    /// older events past its newest `history_per_row` go. `None`: for ever.
    pub history_for: Option<Millis>,
    /// How many of a live row's newest events are always kept.
    pub history_per_row: usize,
    /// The most of each removed in one call.
    pub at_most: usize,
}

impl Default for Retention {
    fn default() -> Self {
        Retention {
            commands_for: Some(COMMANDS_KEPT),
            events_for: None,
            history_for: Some(HISTORY_KEPT_FOR),
            history_per_row: HISTORY_PER_ROW,
            at_most: 10_000,
        }
    }
}

/// What one call let go of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pruned {
    pub commands: u64,
    pub events: u64,
    /// Events of rows still in the record let go by compaction.
    pub compacted: u64,
    /// Ended jobs past the newest the record keeps of each thread
    /// (`reduce::job::JOBS_RETAINED`), marked removed.
    pub retired_jobs: u64,
    /// Ended runs past the newest the record keeps of each routine
    /// (`reduce::routine::RUNS_RETAINED`), marked removed.
    pub retired_runs: u64,
}

impl Pruned {
    /// Whether any of it reached the call's limit: more is waiting.
    pub fn full(&self, at_most: usize) -> bool {
        let most = at_most as u64;
        self.commands >= most || self.events >= most || self.compacted >= most || self.retired_jobs >= most || self.retired_runs >= most
    }

    pub fn total(&self) -> u64 {
        self.commands + self.events + self.compacted + self.retired_jobs + self.retired_runs
    }
}

/// The revision below which everything was applied before `cutoff`.
///
/// A command is stored with the revision it left the record at, and one
/// that changed nothing with the revision it found. So a command applied
/// at or after `cutoff` has a revision at least that of the newest event
/// before `cutoff`, and every command with a revision below it was applied
/// before `cutoff`. `None` when no event is older than `cutoff`.
///
/// Found by a binary search over `seq`, each probe one lookup on the
/// primary key: a few dozen lookups however long the history, and however
/// many events are newer than the cutoff. It takes the hub's clock to go
/// forwards (`at` never falls as `seq` rises); `seq` may have gaps where
/// history was let go of.
pub(crate) fn command_floor(conn: &Connection, cutoff: Millis) -> rusqlite::Result<Option<i64>> {
    // The first event at or after `from` and before `to`: its seq and time.
    let first = |from: i64, to: i64| -> rusqlite::Result<Option<(i64, Millis)>> {
        conn.prepare_cached("SELECT seq, at FROM events WHERE seq >= ?1 AND seq < ?2 ORDER BY seq LIMIT 1")?
            .query_row([from, to], |row| Ok((row.get(0)?, row.get(1)?)))
            .optional()
    };
    let Some((oldest, at)) = first(i64::MIN, i64::MAX)? else { return Ok(None) };
    if at >= cutoff {
        return Ok(None);
    }
    let newest: i64 = conn.prepare_cached("SELECT MAX(seq) FROM events")?.query_row([], |row| row.get(0))?;
    // `lo` is an event before the cutoff; every event at or past `hi` is not.
    let (mut lo, mut hi) = (oldest, newest.saturating_add(1));
    while hi - lo > 1 {
        let mid = lo + (hi - lo) / 2;
        match first(mid, hi)? {
            Some((seq, at)) if at < cutoff => lo = seq,
            // None in [mid, hi), or the first of them is not before the
            // cutoff, so none of them is.
            _ => hi = mid,
        }
    }
    conn.prepare_cached("SELECT rev FROM events WHERE seq = ?1")?.query_row([lo], |row| row.get(0)).optional()
}

/// Removes the results of commands applied before `cutoff`, at most
/// `at_most`, oldest first, never one at or after `current`. Returns how
/// many.
pub(crate) fn commands_before(
    conn: &Connection,
    cutoff: Millis,
    current: i64,
    at_most: usize,
) -> rusqlite::Result<u64> {
    let Some(floor) = command_floor(conn, cutoff)? else {
        return Ok(0);
    };
    let below = floor.min(current);
    let removed = conn
        .prepare_cached(
            "DELETE FROM commands WHERE id IN \
             (SELECT id FROM commands WHERE rev < ?1 ORDER BY rev LIMIT ?2)",
        )?
        .execute(rusqlite::params![below, at_most as i64])?;
    Ok(removed as u64)
}

/// Removes the events from before `cutoff` about rows that are no longer
/// in the record, at most `at_most`, oldest first. Never one at or after
/// `current`, one about a row that is still there, or one whose command's
/// result is still kept. Returns how many.
pub(crate) fn events_before(
    conn: &Connection,
    cutoff: Millis,
    current: i64,
    at_most: usize,
) -> rusqlite::Result<u64> {
    removed_rows_events_before(conn, RowKind::ALL, cutoff, current, at_most)
}

/// [`events_before`], for the drafts let go alone.
pub(crate) fn draft_events_before(
    conn: &Connection,
    cutoff: Millis,
    current: i64,
    at_most: usize,
) -> rusqlite::Result<u64> {
    removed_rows_events_before(conn, &[RowKind::ComposerDraft], cutoff, current, at_most)
}

fn removed_rows_events_before(
    conn: &Connection,
    kinds: &[RowKind],
    cutoff: Millis,
    current: i64,
    at_most: usize,
) -> rusqlite::Result<u64> {
    let Some(floor) = command_floor(conn, cutoff)? else {
        return Ok(0);
    };
    let below = floor.min(current);
    let mut left = at_most as i64;
    let mut removed = 0u64;
    for kind in kinds {
        if left <= 0 {
            break;
        }
        let table = schema::table(*kind);
        let sql = format!(
            "DELETE FROM events WHERE seq IN (\
               SELECT e.seq FROM events e \
               WHERE e.row_kind = ?1 AND e.rev < ?2 \
                 AND NOT EXISTS (SELECT 1 FROM {table} r WHERE r.id = e.row_id AND r.gone = 0) \
                 AND (e.cause IS NULL OR NOT EXISTS (SELECT 1 FROM commands c WHERE c.id = e.cause)) \
               ORDER BY e.seq LIMIT ?3)"
        );
        let n =
            conn.prepare_cached(&sql)?
                .execute(rusqlite::params![kind.as_str(), below, left])?;
        left -= n as i64;
        removed += n as u64;
    }
    Ok(removed)
}

/// Compacts the history of rows still in the record: of each row with more
/// than `per_row` events, those older than `cutoff` and not among its newest
/// `per_row` go, unless their kind is in [`HISTORY_KEPT`], they say a
/// registration took words typed in its thread (`registry::TYPED`: with that
/// let go of, `registry::unquote_told` could not tell them from the hub's),
/// their command's result is still kept, or they are at or after `current`.
/// At most `at_most` events go. Returns how many.
///
/// The rows are walked in the order of the `events_row` index, from `from`,
/// where the last call stopped, reading at most [`COMPACT_SCAN`] events of
/// it; at the end it starts again from the first row. So every row is
/// reached in turn, however many rows ahead of it have a long history that
/// cannot be compacted, and no call reads the whole history.
pub(crate) fn compact_history(
    conn: &Connection,
    cutoff: Millis,
    current: i64,
    per_row: usize,
    at_most: usize,
    from: &mut CompactFrom,
) -> rusqlite::Result<u64> {
    let Some(floor) = command_floor(conn, cutoff)? else {
        return Ok(0);
    };
    let below = floor.min(current);
    let per_row = per_row.max(1) as i64;
    let kept: Vec<String> = HISTORY_KEPT.iter().map(|k| format!("'{}'", k.as_str())).collect();
    let kept = kept.join(",");
    let (registered, typed) = (EventKind::ThreadRegistered.as_str(), crate::reduce::registry::TYPED);
    let began = from.clone();
    // The next batch: from a row on (`at`), after one (`after`), or from the
    // first.
    enum Next {
        At(String, String),
        After(String, String),
        First,
    }
    let mut next = match from.take() {
        Some((kind, id)) => Next::At(kind, id),
        None => Next::First,
    };
    let mut wrapped = began.is_none();
    let mut left = at_most as i64;
    let mut removed = 0u64;
    let mut scanned = 0i64;
    loop {
        let batch: Vec<(String, String, i64)> = {
            const GROUPS: &str = "SELECT row_kind, row_id, COUNT(*) FROM events";
            const ORDER: &str = "GROUP BY row_kind, row_id ORDER BY row_kind, row_id LIMIT";
            let read = |row: &rusqlite::Row<'_>| -> rusqlite::Result<(String, String, i64)> { Ok((row.get(0)?, row.get(1)?, row.get(2)?)) };
            match &next {
                Next::At(kind, id) => conn
                    .prepare_cached(&format!("{GROUPS} WHERE (row_kind, row_id) >= (?1, ?2) {ORDER} ?3"))?
                    .query_map(rusqlite::params![kind, id, COMPACT_BATCH], read)?
                    .collect::<Result<_, _>>()?,
                Next::After(kind, id) => conn
                    .prepare_cached(&format!("{GROUPS} WHERE (row_kind, row_id) > (?1, ?2) {ORDER} ?3"))?
                    .query_map(rusqlite::params![kind, id, COMPACT_BATCH], read)?
                    .collect::<Result<_, _>>()?,
                Next::First => conn
                    .prepare_cached(&format!("{GROUPS} {ORDER} ?1"))?
                    .query_map(rusqlite::params![COMPACT_BATCH], read)?
                    .collect::<Result<_, _>>()?,
            }
        };
        let at_end = (batch.len() as i64) < COMPACT_BATCH;
        for (kind, id, count) in batch {
            // Round again to where this call began: the rest is the next
            // call's.
            if wrapped {
                if let Some((k, i)) = &began {
                    if (kind.as_str(), id.as_str()) >= (k.as_str(), i.as_str()) {
                        *from = began.clone();
                        return Ok(removed);
                    }
                }
            }
            if left <= 0 || scanned >= COMPACT_SCAN {
                *from = Some((kind, id));
                return Ok(removed);
            }
            scanned += count;
            next = Next::After(kind.clone(), id.clone());
            if count <= per_row {
                continue;
            }
            let Some(row_kind) = RowKind::ALL.iter().find(|k| k.as_str() == kind) else { continue };
            let table = schema::table(*row_kind);
            // Only a row still in the record: the history of one that left
            // is `events_before`'s to let go of, after its own wait.
            let live: bool = conn
                .prepare_cached(&format!("SELECT EXISTS (SELECT 1 FROM {table} WHERE id = ?1 AND gone = 0)"))?
                .query_row([&id], |r| r.get(0))?;
            if !live {
                continue;
            }
            // The oldest of the newest `per_row`: everything before it may go.
            let Some(keep_from): Option<i64> = conn
                .prepare_cached("SELECT seq FROM events WHERE row_kind = ?1 AND row_id = ?2 ORDER BY seq DESC LIMIT 1 OFFSET ?3")?
                .query_row(rusqlite::params![kind, id, per_row - 1], |r| r.get(0))
                .optional()?
            else {
                continue;
            };
            let sql = format!(
                "DELETE FROM events WHERE seq IN (\
                   SELECT e.seq FROM events e \
                   WHERE e.row_kind = ?1 AND e.row_id = ?2 AND e.seq < ?3 AND e.rev < ?4 \
                     AND e.kind NOT IN ({kept}) \
                     AND NOT (e.kind = '{registered}' AND json_extract(e.detail, '$.{typed}') IS 1) \
                     AND (e.cause IS NULL OR NOT EXISTS (SELECT 1 FROM commands c WHERE c.id = e.cause)) \
                   ORDER BY e.seq LIMIT ?5)"
            );
            let n = conn.prepare_cached(&sql)?.execute(rusqlite::params![kind, id, keep_from, below, left])? as i64;
            if n >= left {
                // The limit was reached in this row: it may have more, and
                // the next call starts with it.
                removed += n as u64;
                *from = Some((kind, id));
                return Ok(removed);
            }
            left -= n;
            removed += n as u64;
        }
        if at_end {
            if wrapped {
                *from = None;
                return Ok(removed);
            }
            wrapped = true;
            next = Next::First;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A record's tables, empty, with events written straight in.
    fn record() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        schema::create(&conn).unwrap();
        conn
    }

    fn live(conn: &Connection, kind: RowKind, id: &str) {
        conn.execute(&format!("INSERT INTO {} (id, rev, created_rev, gone, body) VALUES (?1, 1, 1, 0, '{{}}')", schema::table(kind)), [id]).unwrap();
    }

    fn event(conn: &Connection, kind: &str, row_kind: RowKind, row_id: &str) {
        conn.execute(
            "INSERT INTO events (rev, at, actor, cause, kind, row_kind, row_id, detail) \
             VALUES (COALESCE((SELECT MAX(rev) FROM events), 0) + 1, 1000, '{}', NULL, ?1, ?2, ?3, '{}')",
            rusqlite::params![kind, row_kind.as_str(), row_id],
        )
        .unwrap();
    }

    fn count(conn: &Connection, row_kind: RowKind, row_id: &str) -> i64 {
        conn.query_row("SELECT COUNT(*) FROM events WHERE row_kind = ?1 AND row_id = ?2", [row_kind.as_str(), row_id], |r| r.get(0)).unwrap()
    }

    /// Rows whose long history cannot be compacted (kept whole, or no
    /// longer in the record), more of them than one look takes in, ahead of
    /// one that can: the walk still reaches it, and comes round again.
    #[test]
    fn rows_that_cannot_be_compacted_never_starve_one_that_can() {
        let conn = record();
        for n in 0..1_100 {
            let id = format!("a-line-{n:05}");
            live(&conn, RowKind::Channel, &id);
            for _ in 0..6 {
                event(&conn, EventKind::ChannelSent.as_str(), RowKind::Channel, &id);
            }
        }
        live(&conn, RowKind::Place, "z-place");
        for _ in 0..5 {
            event(&conn, "place.updated", RowKind::Place, "z-place");
        }
        let mut from: CompactFrom = None;
        let mut gone = 0;
        // A few calls at most: the walk is bounded, and goes on.
        for _ in 0..4 {
            gone += compact_history(&conn, 10_000, i64::MAX, 2, 1_000, &mut from).unwrap();
        }
        assert_eq!(gone, 3, "the place's older history went");
        assert_eq!(count(&conn, RowKind::Place, "z-place"), 2);
        assert_eq!(count(&conn, RowKind::Channel, "a-line-00000"), 6, "history kept whole stays");
    }

    /// One call reads a bounded part of the history and the next goes on
    /// from there; the limit reached inside a row, the next call starts
    /// with that row.
    #[test]
    fn a_call_reads_a_bounded_part_and_the_next_goes_on() {
        let conn = record();
        for n in 0..3 {
            let id = format!("place-{n}");
            live(&conn, RowKind::Place, &id);
            for _ in 0..10 {
                event(&conn, "place.updated", RowKind::Place, &id);
            }
        }
        let mut from: CompactFrom = None;
        assert_eq!(compact_history(&conn, 10_000, i64::MAX, 2, 5, &mut from).unwrap(), 5);
        assert_eq!(from, Some(("place".to_owned(), "place-0".to_owned())), "stopped inside place-0");
        assert_eq!(compact_history(&conn, 10_000, i64::MAX, 2, 5, &mut from).unwrap(), 5);
        assert_eq!(count(&conn, RowKind::Place, "place-0"), 2);
        let mut total = 10;
        for _ in 0..5 {
            total += compact_history(&conn, 10_000, i64::MAX, 2, 5, &mut from).unwrap();
        }
        assert_eq!(total, 24);
        for n in 0..3 {
            assert_eq!(count(&conn, RowKind::Place, &format!("place-{n}")), 2);
        }
        assert_eq!(compact_history(&conn, 10_000, i64::MAX, 2, 5, &mut from).unwrap(), 0);
    }

    /// When a thread was made is read from its `thread.created`: never
    /// compacted, however long its history grows.
    #[test]
    fn a_threads_making_is_never_compacted() {
        let conn = record();
        live(&conn, RowKind::Thread, "thr-1");
        event(&conn, EventKind::ThreadCreated.as_str(), RowKind::Thread, "thr-1");
        for _ in 0..20 {
            event(&conn, "thread.renamed", RowKind::Thread, "thr-1");
        }
        let mut from: CompactFrom = None;
        assert_eq!(compact_history(&conn, 10_000, i64::MAX, 4, 1_000, &mut from).unwrap(), 16);
        let made: Option<i64> = conn
            .query_row("SELECT MIN(at) FROM events WHERE row_kind = 'thread' AND row_id = 'thr-1' AND kind = 'thread.created'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(made, Some(1000));
    }

    /// What says a registration's words were typed in its thread is never
    /// compacted; any other registration of it is, as ever.
    #[test]
    fn a_registration_of_typed_words_is_never_compacted() {
        let conn = record();
        live(&conn, RowKind::Thread, "thr-1");
        for detail in ["{\"typed\":true}", "{\"typed\":false}", "{\"typed\":null}", "{}"] {
            event(&conn, EventKind::ThreadRegistered.as_str(), RowKind::Thread, "thr-1");
            conn.execute("UPDATE events SET detail = ?1 WHERE seq = (SELECT MAX(seq) FROM events)", [detail]).unwrap();
        }
        for _ in 0..20 {
            event(&conn, "thread.renamed", RowKind::Thread, "thr-1");
        }
        let mut from: CompactFrom = None;
        assert_eq!(compact_history(&conn, 10_000, i64::MAX, 4, 1_000, &mut from).unwrap(), 19);
        let left: Vec<String> = conn.prepare("SELECT detail FROM events WHERE kind = 'thread.registered'").unwrap().query_map([], |r| r.get(0)).unwrap().collect::<Result<_, _>>().unwrap();
        assert_eq!(left, ["{\"typed\":true}"]);
    }

    /// The walk reads the history through the `events_row` index alone, a
    /// batch at a time, never the whole table and never a sort.
    #[test]
    fn the_walk_reads_through_the_index() {
        let conn = record();
        let mut stmt = conn
            .prepare(
                "EXPLAIN QUERY PLAN SELECT row_kind, row_id, COUNT(*) FROM events WHERE (row_kind, row_id) > (?1, ?2) \
                 GROUP BY row_kind, row_id ORDER BY row_kind, row_id LIMIT ?3",
            )
            .unwrap();
        let plan: Vec<String> = stmt.query_map(["a", "b", "1"], |r| r.get::<_, String>(3)).unwrap().collect::<Result<_, _>>().unwrap();
        let plan = plan.join("; ");
        assert!(plan.contains("COVERING INDEX events_row"), "{plan}");
        assert!(!plan.contains("TEMP B-TREE"), "{plan}");
    }

    /// The newest event before the cutoff, read the long way.
    fn floor_by_scan(conn: &Connection, cutoff: Millis) -> Option<i64> {
        conn.query_row("SELECT rev FROM events WHERE at < ? ORDER BY seq DESC LIMIT 1", [cutoff], |row| row.get(0))
            .optional()
            .unwrap()
    }

    #[test]
    fn the_floor_is_the_newest_event_before_the_cutoff_on_a_long_history_with_gaps() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE TABLE events (seq INTEGER PRIMARY KEY, at INTEGER NOT NULL, rev INTEGER NOT NULL)").unwrap();
        assert_eq!(command_floor(&conn, 1_000).unwrap(), None);
        // Five thousand events, some at the same time, with stretches let go of.
        let tx = conn.unchecked_transaction().unwrap();
        let mut at = 10_000i64;
        for seq in 1..=5_000i64 {
            if seq % 7 == 0 {
                at += 3;
            }
            let gone = (1_200..1_500).contains(&seq) || seq % 11 == 0;
            if !gone {
                tx.execute("INSERT INTO events (seq, at, rev) VALUES (?1, ?2, ?3)", [seq, at, seq * 2]).unwrap();
            }
        }
        tx.commit().unwrap();
        let last_at = at;
        for cutoff in 9_990..=last_at + 10 {
            assert_eq!(command_floor(&conn, cutoff).unwrap(), floor_by_scan(&conn, cutoff), "cutoff {cutoff}");
        }
        // Before everything: none; after everything: the newest.
        assert_eq!(command_floor(&conn, 10_000).unwrap(), None);
        assert_eq!(command_floor(&conn, i64::MAX).unwrap(), Some(5_000 * 2));
    }
}
