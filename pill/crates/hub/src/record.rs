//! The record's one writer.
//!
//! The hub opens the record and is the only thing that writes to it. One
//! thread owns the store. Everything that changes the record reaches that
//! thread as a command, a member's and the hub's own alike, and commands
//! that arrive together are applied under one commit. Every event a command
//! or a tick appends is handed to the runner, in order, so that the hub
//! acts on what the record decided and on nothing else. A commit is forced
//! to disk before its callers are answered, so nothing is acted on that a
//! loss of power could take back.
//!
//! Reads go through connections of their own beside the writer's. A read is
//! not held up by a commit and holds none up, and it sees everything that
//! was committed before it began.
//!
//! Time is the hub's: each command is applied at the time the hub's clock
//! gives, and the same clock drives the tick.

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, AtomicUsize, Ordering};
use std::sync::mpsc as std_mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use pill_proto::{Actor, Applied, Command, Envelope, Event, EventKind, MemberId, ProjectId, Rejected, Revision};
use pill_record::{ApplyTiming, LogKeeper, LogKeeping, LogPass, PreparedCheckIn, RecordStore, SqliteStore, TickTiming};
use tokio::sync::{mpsc, oneshot, watch};

use crate::clock::Clock;
use crate::runner::Msg;
use crate::transcripts::SaidReader;

/// How often the record is told what the hub owes it a word of before that is
/// left to the next minute's tick, and how long between.
pub(crate) const NOTE_TRIES: u32 = 3;
pub(crate) const NOTE_AGAIN: Duration = Duration::from_millis(100);

/// The most commands applied under one commit.
const TOGETHER: usize = 256;

/// How many connections read the record beside the one that writes,
/// unless said otherwise ([`readers_for`]).
pub const READERS: usize = 8;

/// The readers where the process may open few files: each reader holds
/// the record's files open, and a machine that runs many hubs at once (a
/// test run) runs out.
pub const FEW_FILES_READERS: usize = 2;

/// The connections that read the record's short reads alone
/// ([`Record::read_fast`]), beside [`READERS`]: point look-ups by key (a
/// node's hello, the check that its line is still a paired node's),
/// incremental deltas whose revision gap is bounded (a client's catch-up
/// a few revisions behind, see `clients::FAST_SINCE_MAX_REV_GAP`), the
/// small config tables a turn's start reads (accounts, models), and a
/// turn's bounded context (`runner::context::ready_bounded`): its rows by
/// key and its parents', its own project's rows by their index (its
/// project's wiki index among them: some 7 ms for 400 pages of ~15 KB,
/// release), the owner's contact by its index (so his assistant thread's
/// turn is read here too), and those config tables. And the rest of a
/// turn's start (`runner::dispatch`): its line's allowed threads
/// (`allowed_threads_of`), its tags (`mentions::told`), its channel's note
/// and its sender's names but for a contact's or a group's message
/// (`turn_channel_bounded`), a routine's name among them, here and in the
/// tag of a steer, the words joined to a turn and the note of what waits
/// (`runner::context::sender_names`), only where the told thread sees that
/// routine (`reads::routine_seen_by`: by key, the threads and tasks the
/// routine names, those threads' parents and its own line and contact; the
/// projects and compartments, few, whole; each sender read once for a note
/// or for the words joined), the duplicate check (`active_duplicate_block`),
/// its tool list (`Tools::order_for`, one read), its lease's and model's
/// config (`lease_context`, `antigravity_model_refusal`), a check-in's free
/// slots (`check_in_free_slots`), a handoff brief's reach
/// (`handoff_brief_held`), the cross-project pulse's cooldown check
/// (`outward_action_max_rev`). And beside turns: the workspace row, the
/// thread a node's lease is leased for (as it comes back to a restarted
/// hub, or as it says it holds work in the background with no lease out),
/// with its role's and model's rows and the accounts
/// (`Runner::rehydrate_lease`), the open turns' rows for their progress
/// (`progress`), a thread's name from a model (`name_by_model`), a tool
/// call's caller and flags
/// (`Tools::{caller_of, thread_flags, channel_actions_of, reads_only,
/// kept_from_skills, thread_row}`), what its thread's list is held to
/// (`Tools::held_for`, one read) and whether it may call at all
/// (`Tools::run_call`'s `caller_if_it_may_call`: the thread by key, who it
/// is by `caller_for_row`'s role, Hive seat and contact look-ups, and for a
/// thread not running its project by key, its open asks by index and, its
/// project paused, `kept_through_pause`'s claims by `claim_thread` and
/// outcome walks of at most 64; for `tool_find` and `tool_run`, what the
/// thread's list is held to besides, from the same row in the same read),
/// a board's reader and
/// a channel named by its id (`board::{reader, board_scope}`), and one
/// board thread's page read unfiltered with its notices, of at most
/// `board::BOARD_READ_FAST_LIMIT` messages (`board::board_read_is_fast`;
/// a filtered, channel or whole-board read stays shared), a batch of board
/// threads read unfiltered with their notices, at most
/// `BOARD_READ_THREADS_MOST` of them, a couple of messages each by key and
/// index (`board::board_read_threads_is_fast`; one filtered or without
/// notices stays shared), a wiki page read by its slug (`wiki::read_page`:
/// the page or its version by index, its caller by key, a missing page's
/// folder by its slugs' index range, each page there looked up by key to
/// count them, so that grows with the folder; a group's conversation,
/// whose people are resolved from every contact, is read on the shared
/// readers instead), a recovery's claims (`resume_fenced`), and a batch
/// of work taken on alone with its duplicates' walls (`runner::lifecycle`,
/// the leader's narrow view) and the threads stale or duplicate work
/// matched, read again by key (`Runner::read_targets`), a deliverable
/// note's or pin's look-ups by key before its first
/// revision (`deliverables::{deliverable_seen_by,
/// initial_revisions_wanted}`, and the head a first revision's commit
/// lands on, `deliverables::head_of`), and whether a thread only reads
/// (`deliverables::thread_only_reads`, by key): asked once for a note's
/// or pin's first revisions (`deliverables::ensure_initial_revisions`),
/// and before a deliverable's patch or commit (`Deliverables::{patch,
/// commit}`) or a cloud document's link, sync or remove
/// (`deliverable_providers::only_writer`). And the parity reads' bounded
/// paths (`reads::read`, ahead of the caller's whole sight): whether a
/// thread is held from one of the reads once the member's alone
/// (`reads::held_from_thread`: its row by key, its reach's parents and its
/// role), and `reply.formats` (the caller by key), `page.read` (the
/// caller, the page, its thread and notes by key), `device.pairing_requests`
/// (the caller and the workspace by key), `job.find_verified` (the caller,
/// and for a job its row by key) and `job.output` of a job that is there
/// and was not stopped by a routine (the caller, the job and its end's
/// waits by key) and `record.rows` of one item by its `id` (the caller, the
/// item, and by key what it names and at most `reads::BEHIND_BY_KEY_MOST`
/// items waiting behind it; the few lines' reach where a message reported
/// it) or of one job by its `id` that names no routine, or that the caller
/// may not read (the caller, the job, at most `reads::NAMED_BY_KEY_MOST`
/// threads told of it and the few others it names by key; the places' reach
/// where it names a place), each seen through the caller's sight of only the
/// threads it names (`reads::sight_among_bounded`: never every thread, contact
/// or line; where one of them is removed, its `held_among` reads the small
/// `r_routine` table whole, for the routines that name it in passing). Never
/// an unbounded scan (events since revision zero, every row of a large kind
/// such as every wiki's pages or every contact, a search, a project's
/// pulse): those stay on the shared queue, so nothing here is queued behind
/// a long read that holds every shared reader. One that waits or runs 50 ms
/// or more is said ([`slow_fast_read`]).
pub const FAST_READERS: usize = 4;

/// How many point look-up readers to open: [`FAST_READERS`], or one where
/// the soft limit on open files is [`FEW_FILES`] or less (each holds the
/// record's files open, as [`FEW_FILES_READERS`] says).
pub fn fast_readers_for(soft_file_limit: Option<u64>) -> usize {
    match soft_file_limit {
        Some(limit) if limit <= FEW_FILES => 1,
        _ => FAST_READERS,
    }
}

/// A soft limit on open files at or under which [`FEW_FILES_READERS`] are
/// opened.
pub const FEW_FILES: u64 = 2048;

/// How many readers to open: `PILL_HUB_READERS` when it is a whole number
/// from 1 to 16; else [`READERS`], or [`FEW_FILES_READERS`] where the soft
/// limit on open files is [`FEW_FILES`] or less.
pub fn readers_for(said: Option<&str>, soft_file_limit: Option<u64>) -> usize {
    if let Some(readers) = said.and_then(|said| said.trim().parse::<usize>().ok()).filter(|readers| (1..=16).contains(readers)) {
        return readers;
    }
    match soft_file_limit {
        Some(limit) if limit <= FEW_FILES => FEW_FILES_READERS,
        _ => READERS,
    }
}

/// The soft limit on files this process may open, where it can be read.
#[cfg(unix)]
#[allow(clippy::unnecessary_cast)]
fn soft_file_limit() -> Option<u64> {
    let mut limit = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    // SAFETY: `getrlimit` only writes the struct it is given.
    let read = unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) };
    (read == 0).then_some(limit.rlim_cur as u64)
}

/// Windows has no limit on open files to read (handles are bounded by
/// memory alone).
#[cfg(not(unix))]
fn soft_file_limit() -> Option<u64> {
    None
}

/// The size past which the log beside the record's file is folded back and
/// emptied, beside the writer ([`LogKeeper`]). A commit goes into the log
/// first; while some read is always going on the log is never started again
/// from its beginning, and grows.
const EMPTY_LOG_OVER: u64 = 64 * 1024 * 1024;

/// How many of `readers` shared connections the bulk reads
/// ([`Record::read_bulk`]) may hold at once: three of eight, never all
/// (but where there is one alone).
pub fn bulk_reads_for(readers: usize) -> usize {
    (readers * 3 / 8).max(1)
}

/// How many of `readers` shared connections are kept for Memory's searches
/// ([`Record::read_search`]) beside the bulk reads' own: one, or none where
/// that would leave no reader to every other read.
pub fn search_reads_for(readers: usize) -> usize {
    usize::from(bulk_reads_for(readers) + 1 < readers)
}

/// How long one tick goes on weighing projects for their check-ins, one
/// always weighed: the rest are the next tick's.
const CHECK_IN_BUDGET: Duration = Duration::from_millis(50);

/// What a read of the record is, in the lines that say it was slow: a name,
/// or where it was called from.
#[derive(Clone, Copy, Debug)]
pub(crate) enum ReadOf {
    Named(&'static str),
    At(&'static std::panic::Location<'static>),
}

impl std::fmt::Display for ReadOf {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ReadOf::Named(name) => f.write_str(name),
            ReadOf::At(at) => write!(f, "{}:{}", at.file(), at.line()),
        }
    }
}

/// Which readers a read runs on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pool {
    Shared,
    Fast,
    /// The one that prepares check-ins ([`prepare_check_ins`]).
    CheckIn,
}

impl Pool {
    fn as_str(self) -> &'static str {
        match self {
            Pool::Shared => "shared",
            Pool::Fast => "fast",
            Pool::CheckIn => "check_in",
        }
    }
}

/// A read being done: the snapshot it holds keeps the log from being
/// emptied past it for as long as it runs.
#[derive(Clone, Copy, Debug)]
struct Snapshot {
    id: u64,
    of: ReadOf,
    pool: Pool,
    waited: Duration,
    began: Instant,
    /// The age it is said at next ([`Snapshots::long`]).
    say_at: Duration,
}

/// A snapshot held this long is said, and again each time its age doubles.
const LONG_SNAPSHOT: Duration = Duration::from_secs(5);

/// The snapshots held now, by every reader of the record.
#[derive(Clone, Debug, Default)]
pub(crate) struct Snapshots(Arc<Mutex<(u64, Vec<Snapshot>)>>);

/// One snapshot held: let go as it drops, however its read ended.
struct SnapshotHeld<'a>(&'a Snapshots, u64);

impl Drop for SnapshotHeld<'_> {
    fn drop(&mut self) {
        self.0.lock().1.retain(|held| held.id != self.1);
    }
}

impl Snapshots {
    fn lock(&self) -> std::sync::MutexGuard<'_, (u64, Vec<Snapshot>)> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn hold(&self, of: ReadOf, pool: Pool, waited: Duration, began: Instant) -> SnapshotHeld<'_> {
        let mut held = self.lock();
        held.0 += 1;
        let id = held.0;
        held.1.push(Snapshot { id, of, pool, waited, began, say_at: LONG_SNAPSHOT });
        SnapshotHeld(self, id)
    }

    /// The oldest snapshot held now, as a slow line names it.
    fn oldest(&self, now: Instant) -> Option<String> {
        let held = self.lock();
        let oldest = held.1.iter().min_by_key(|held| held.began)?;
        Some(format!("oldest_snapshot={} pool={} snapshot_age_ms={}", oldest.of, oldest.pool.as_str(), now.saturating_duration_since(oldest.began).as_millis()))
    }

    /// A line for each snapshot held for [`LONG_SNAPSHOT`] or longer and not
    /// said since its age last doubled: what it reads, on which readers, how
    /// long it waited for one and how old it is. Never what it read.
    fn long(&self, now: Instant) -> Vec<String> {
        let mut held = self.lock();
        let mut lines = Vec::new();
        for snapshot in &mut held.1 {
            let age = now.saturating_duration_since(snapshot.began);
            if age < snapshot.say_at {
                continue;
            }
            while snapshot.say_at <= age {
                snapshot.say_at *= 2;
            }
            lines.push(format!("pill-hub: long snapshot: read={} pool={} snapshot_age_ms={} wait_ms={}", snapshot.of, snapshot.pool.as_str(), age.as_millis(), snapshot.waited.as_millis()));
        }
        lines
    }
}

/// A shared read's line when it waited for a reader or ran [`SLOW_MS`] or
/// more. Its snapshot was held as long as it ran. Nothing is formatted for
/// a quick one.
fn slow_shared_read(wait: Duration, run: Duration, of: ReadOf) -> Option<String> {
    let (wait_ms, run_ms) = (wait.as_millis(), run.as_millis());
    (wait_ms >= SLOW_MS || run_ms >= SLOW_MS).then(|| format!("pill-hub: slow shared read: wait_ms={wait_ms} run_ms={run_ms} read={of}"))
}

/// What a pass over the log is said as: emptied, failed, warned of, or slow;
/// and a pass a reader held back, at most once a minute.
fn log_pass_line(pass: &LogPass, oldest: Option<String>, said: &mut Option<Instant>, now: Instant) -> Option<String> {
    let took = pass.passive_ms + pass.truncate_ms;
    let quiet = said.is_some_and(|at| now.saturating_duration_since(at) < Duration::from_secs(60));
    if !(pass.emptied() || pass.warn || pass.error.is_some() && !quiet || u128::from(took) >= 5 * SLOW_MS || !quiet) {
        return None;
    }
    *said = (!pass.emptied()).then_some(now);
    let step = |done: &Option<pill_record::Checkpointed>| done.map_or_else(|| "none".to_owned(), |d| format!("busy={} log_frames={} checkpointed_frames={}", d.busy, d.log_frames, d.checkpointed_frames));
    Some(format!(
        "pill-hub: {}: wal_bytes={} wal_bytes_after={} emptied={} passive=[{}] passive_ms={} truncate=[{}] truncate_ms={} pinned_ms={} retry_in_ms={} error={}{}",
        if pass.warn { "WARNING: the record's log stays large" } else { "wal maintenance" },
        pass.wal_bytes,
        pass.wal_bytes_after,
        pass.emptied(),
        step(&pass.passive),
        pass.passive_ms,
        step(&pass.truncate),
        pass.truncate_ms,
        pass.pinned_ms,
        pass.retry_in_ms.unwrap_or(0),
        pass.error.as_deref().unwrap_or("none"),
        oldest.filter(|_| !pass.emptied()).map_or_else(String::new, |oldest| format!(" {oldest}")),
    ))
}

type Reading = Box<dyn FnOnce(&SqliteStore) + Send>;

/// Where a tool call stands, as [`CallTiming`] keeps it: waiting for its
/// turn at the hub, waiting for or inside a read or a write of the
/// record, or in the hub's own work between.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum CallPhase {
    QueueWait = 0,
    StoreReadWait = 1,
    StoreRead = 2,
    StoreWriteWait = 3,
    StoreWrite = 4,
    Handler = 5,
}

impl CallPhase {
    pub fn as_str(self) -> &'static str {
        match self {
            CallPhase::QueueWait => "queue_wait",
            CallPhase::StoreReadWait => "store_read_wait",
            CallPhase::StoreRead => "store_read",
            CallPhase::StoreWriteWait => "store_write_wait",
            CallPhase::StoreWrite => "store_write",
            CallPhase::Handler => "handler",
        }
    }

    fn of(byte: u8) -> CallPhase {
        match byte {
            0 => CallPhase::QueueWait,
            1 => CallPhase::StoreReadWait,
            2 => CallPhase::StoreRead,
            3 => CallPhase::StoreWriteWait,
            4 => CallPhase::StoreWrite,
            _ => CallPhase::Handler,
        }
    }
}

impl std::fmt::Display for CallPhase {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// How long one tool call spent where: its wait for a turn at the hub
/// (`admit`), its waits in the record's queues and its time inside the
/// record's reads and writes, and the phase it is in now. Kept beside the
/// call's task ([`CALL_TIMING`]) and moved on by the record's threads, so a
/// call stopped or late midway still says where it stood.
///
/// A call may read the record several times at once (`recall_search` joins
/// its reads): their waits and their reads are each summed, so
/// `queue_wait_ms + store_ms` may pass the call's whole time, and the phase
/// is the record's while any of them is outstanding ([`CallTiming::phase`]).
#[derive(Debug)]
pub struct CallTiming {
    started: Instant,
    /// Where the call is while none of its reads or writes is outstanding:
    /// waiting for its turn, then the hub's own work.
    base: AtomicU8,
    admit_us: AtomicU64,
    read_wait_us: AtomicU64,
    read_us: AtomicU64,
    write_wait_us: AtomicU64,
    write_us: AtomicU64,
    /// The call's reads and writes outstanding now, waiting for a reader or
    /// the writer, or being done.
    read_waiting: AtomicUsize,
    read_running: AtomicUsize,
    write_waiting: AtomicUsize,
    write_running: AtomicUsize,
    /// How many reads and writes the call has asked for.
    reads: AtomicU64,
    writes: AtomicU64,
    /// Its longest single read or write, its wait included, and where most
    /// of that went.
    worst: std::sync::Mutex<(u64, CallPhase)>,
    /// Its reads and writes not yet done: what [`CallTiming::times_at`]
    /// adds as far as they have come, so a call stuck in one says so.
    outstanding: std::sync::Mutex<Vec<std::sync::Weak<StoreOp>>>,
    /// Calls being done when this one was let in, itself among them.
    in_flight: AtomicUsize,
}

/// A [`CallTiming`] read at one moment, in milliseconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CallTimes {
    pub total_ms: u64,
    /// The wait for a turn at the hub and in the record's queues.
    pub queue_wait_ms: u64,
    /// Inside the record's reads and writes.
    pub store_ms: u64,
    /// The rest: `total_ms` less the two above.
    pub handler_ms: u64,
    /// Where the call is now.
    pub phase: CallPhase,
    /// Where the call spent the most of its time so far.
    pub dominant: CallPhase,
    /// The wait for a turn at the hub.
    pub admit_ms: u64,
    /// The longest single read or write, its wait included, and where most
    /// of it went: what a long poll, which reads again on every wake, is
    /// judged by beside `admit_ms`.
    pub worst_op_ms: u64,
    pub worst_op_phase: CallPhase,
    pub reads: u64,
    pub writes: u64,
    pub in_flight: usize,
}

fn micros(duration: Duration) -> u64 {
    u64::try_from(duration.as_micros()).unwrap_or(u64::MAX)
}

impl CallTiming {
    pub fn new() -> CallTiming {
        CallTiming::started_at(Instant::now())
    }

    pub fn started_at(started: Instant) -> CallTiming {
        CallTiming {
            started,
            base: AtomicU8::new(CallPhase::QueueWait as u8),
            admit_us: AtomicU64::new(0),
            read_wait_us: AtomicU64::new(0),
            read_us: AtomicU64::new(0),
            write_wait_us: AtomicU64::new(0),
            write_us: AtomicU64::new(0),
            read_waiting: AtomicUsize::new(0),
            read_running: AtomicUsize::new(0),
            write_waiting: AtomicUsize::new(0),
            write_running: AtomicUsize::new(0),
            reads: AtomicU64::new(0),
            writes: AtomicU64::new(0),
            worst: std::sync::Mutex::new((0, CallPhase::Handler)),
            outstanding: std::sync::Mutex::new(Vec::new()),
            in_flight: AtomicUsize::new(0),
        }
    }

    /// When the call came in.
    pub fn started(&self) -> Instant {
        self.started
    }

    /// Where the call is now: in the record while any of its reads or
    /// writes is outstanding (a wait named before work, a write before a
    /// read), else waiting for its turn or in the hub's own work. Back in
    /// the hub's own work only once every one of them is done.
    pub fn phase(&self) -> CallPhase {
        let now = |count: &AtomicUsize| count.load(Ordering::Acquire) > 0;
        if now(&self.write_waiting) {
            CallPhase::StoreWriteWait
        } else if now(&self.read_waiting) {
            CallPhase::StoreReadWait
        } else if now(&self.write_running) {
            CallPhase::StoreWrite
        } else if now(&self.read_running) {
            CallPhase::StoreRead
        } else {
            CallPhase::of(self.base.load(Ordering::Acquire))
        }
    }

    /// Let in after waiting `waited` for its turn, with `in_flight` calls
    /// being done, itself among them.
    pub fn admitted(&self, waited: Duration, in_flight: usize) {
        self.admit_us.fetch_add(micros(waited), Ordering::AcqRel);
        self.in_flight.store(in_flight, Ordering::Release);
        self.base.store(CallPhase::Handler as u8, Ordering::Release);
    }

    fn counters(&self, kind: OpKind) -> (&AtomicUsize, &AtomicUsize, &AtomicU64, &AtomicU64) {
        match kind {
            OpKind::Read => (&self.read_waiting, &self.read_running, &self.read_wait_us, &self.read_us),
            OpKind::Write => (&self.write_waiting, &self.write_running, &self.write_wait_us, &self.write_us),
        }
    }

    fn worst_op(&self, kind: OpKind, waited: u64, took: u64) {
        let phase = phase_of(kind, waited, took);
        let mut worst = self.worst.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if waited + took > worst.0 {
            *worst = (waited + took, phase);
        }
    }

    pub fn times(&self) -> CallTimes {
        self.times_at(Instant::now())
    }

    /// Where the call's time went up to `now`: the reads and writes not yet
    /// done counted as far as they have come (waiting, or being done).
    pub fn times_at(&self, now: Instant) -> CallTimes {
        let us = |us: &AtomicU64| us.load(Ordering::Acquire);
        let (mut read_wait, mut read, mut write_wait, mut write) = (us(&self.read_wait_us), us(&self.read_us), us(&self.write_wait_us), us(&self.write_us));
        let mut worst = *self.worst.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let outstanding: Vec<Arc<StoreOp>> = self.outstanding.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter().filter_map(std::sync::Weak::upgrade).collect();
        for op in outstanding {
            let Some((waited, ran)) = op.so_far(now) else { continue };
            match (op.kind, ran) {
                (OpKind::Read, None) => read_wait += waited,
                (OpKind::Write, None) => write_wait += waited,
                (OpKind::Read, Some(ran)) => read += ran,
                (OpKind::Write, Some(ran)) => write += ran,
            }
            let ran = ran.unwrap_or(0);
            if waited + ran > worst.0 {
                worst = (waited + ran, op.phase_of(waited, ran));
            }
        }
        let (admit, read_wait, read, write_wait, write) = (us(&self.admit_us) / 1_000, read_wait / 1_000, read / 1_000, write_wait / 1_000, write / 1_000);
        let total_ms = u64::try_from(now.saturating_duration_since(self.started).as_millis()).unwrap_or(u64::MAX);
        let queue_wait_ms = admit + read_wait + write_wait;
        let store_ms = read + write;
        let handler_ms = total_ms.saturating_sub(queue_wait_ms + store_ms);
        let outside = [
            (CallPhase::QueueWait, admit),
            (CallPhase::StoreReadWait, read_wait),
            (CallPhase::StoreRead, read),
            (CallPhase::StoreWriteWait, write_wait),
            (CallPhase::StoreWrite, write),
        ];
        // The first of the largest: ties go to the earlier phase.
        let (outside_most, most) = outside.iter().fold((CallPhase::Handler, 0u64), |best, &(phase, ms)| if ms > best.1 { (phase, ms) } else { best });
        let dominant = if handler_ms > most { CallPhase::Handler } else { outside_most };
        let (worst_us, worst_op_phase) = worst;
        CallTimes {
            total_ms,
            queue_wait_ms,
            store_ms,
            handler_ms,
            phase: self.phase(),
            dominant,
            admit_ms: admit,
            worst_op_ms: worst_us / 1_000,
            worst_op_phase,
            reads: self.reads.load(Ordering::Acquire),
            writes: self.writes.load(Ordering::Acquire),
            in_flight: self.in_flight.load(Ordering::Acquire),
        }
    }
}

impl Default for CallTiming {
    fn default() -> Self {
        CallTiming::new()
    }
}

tokio::task_local! {
    /// The timing of the tool call this task is doing, when it does one:
    /// the record's reads and writes made for it add to it.
    pub static CALL_TIMING: Arc<CallTiming>;
}

fn current_timing() -> Option<Arc<CallTiming>> {
    CALL_TIMING.try_with(Arc::clone).ok()
}

/// Whether a call has started its work (a command taken by the record's
/// writer, a read that writes run, a consult asked), or was cancelled
/// before it did. Until then it waits for its turn, its caller and its
/// arguments checked, its command waiting in the writer's queue, and
/// nothing of it is done: a cancel from its node stops it there
/// (`Tools::cancel`). The two race in one step: exactly one of
/// [`CallStart::begin`] and [`CallStart::cancel_unstarted`] wins.
#[derive(Debug, Default)]
pub struct CallStart {
    at: AtomicU8,
    /// It came over the link of its thread's cloud sandbox, or from the node
    /// whose Isolated VM its thread's turn was sent to: read as it came in,
    /// so what the call does is held as from there though its thread is
    /// placed on a machine before it is done ([`pill_proto::Shown::KeptOff`]).
    kept_off: bool,
}

impl CallStart {
    const QUEUED: u8 = 0;
    const STARTED: u8 = 1;
    const CANCELLED: u8 = 2;

    /// One not started yet, of a call that came in as `kept_off` says.
    pub(crate) fn queued(kept_off: bool) -> CallStart {
        CallStart { at: AtomicU8::new(Self::QUEUED), kept_off }
    }

    /// Whether it came from off the machine its thread is placed on.
    pub(crate) fn is_kept_off(&self) -> bool {
        self.kept_off
    }

    /// The call is about to do its work: true, and from now on it is let
    /// finish; false if it was cancelled first, and it must do nothing.
    pub fn begin(&self) -> bool {
        match self.at.compare_exchange(Self::QUEUED, Self::STARTED, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => true,
            Err(now) => now == Self::STARTED,
        }
    }

    /// Its node gave it up: true if it had not started (it never will, and
    /// may be stopped where it stands), false if it had.
    pub fn cancel_unstarted(&self) -> bool {
        match self.at.compare_exchange(Self::QUEUED, Self::CANCELLED, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => true,
            Err(now) => now == Self::CANCELLED,
        }
    }

    /// Whether it started its work.
    pub fn started(&self) -> bool {
        self.at.load(Ordering::Acquire) == Self::STARTED
    }

    /// Whether its node gave it up before it started: it never will.
    pub fn cancelled(&self) -> bool {
        self.at.load(Ordering::Acquire) == Self::CANCELLED
    }
}

tokio::task_local! {
    /// Whether the tool call this task is doing, when it does one, has
    /// started its work: a command it sends is begun by the record's
    /// writer as it takes it ([`Record::apply`]), never before, so one its
    /// node gave up while it waited in the writer's queue is never done.
    pub static CALL_START: Arc<CallStart>;
}

/// The start of the tool call this task is doing, when it does one.
pub(crate) fn current_start() -> Option<Arc<CallStart>> {
    CALL_START.try_with(Arc::clone).ok()
}

/// Begins the tool call this task is doing, when it does one, before the
/// hub does anything of it outside the record (a key kept, a file
/// written, a server asked): at once if it may; never, if its node
/// cancelled it first, for then its task was stopped (`Tools::cancel`) and
/// ends at this wait, having done nothing.
pub(crate) async fn begin_call() {
    if current_start().is_some_and(|start| !start.begin()) {
        std::future::pending::<()>().await;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OpKind {
    Read,
    Write,
}

/// Where most of one read or write went: its wait, or its work.
fn phase_of(kind: OpKind, waited: u64, took: u64) -> CallPhase {
    match (kind, waited > took) {
        (OpKind::Read, true) => CallPhase::StoreReadWait,
        (OpKind::Read, false) => CallPhase::StoreRead,
        (OpKind::Write, true) => CallPhase::StoreWriteWait,
        (OpKind::Write, false) => CallPhase::StoreWrite,
    }
}

const OP_WAITING: u8 = 0;
const OP_RUNNING: u8 = 1;
const OP_DONE: u8 = 2;

/// One read or write of the record made for a call: counted in its
/// [`CallTiming`] as waiting, then being done, then done, each step once
/// however it ends: done by the record's thread, or given up by the call
/// (its future dropped, [`OpHeld`]) wherever it stood.
#[derive(Debug)]
struct StoreOp {
    timing: Arc<CallTiming>,
    kind: OpKind,
    state: AtomicU8,
    queued: Instant,
    waited_us: AtomicU64,
}

impl StoreOp {
    fn new(timing: Arc<CallTiming>, kind: OpKind) -> Arc<StoreOp> {
        StoreOp::queued_at(timing, kind, Instant::now())
    }

    fn queued_at(timing: Arc<CallTiming>, kind: OpKind, queued: Instant) -> Arc<StoreOp> {
        let (waiting, ..) = timing.counters(kind);
        waiting.fetch_add(1, Ordering::AcqRel);
        match kind {
            OpKind::Read => timing.reads.fetch_add(1, Ordering::AcqRel),
            OpKind::Write => timing.writes.fetch_add(1, Ordering::AcqRel),
        };
        let op = Arc::new(StoreOp { timing: timing.clone(), kind, state: AtomicU8::new(OP_WAITING), queued, waited_us: AtomicU64::new(0) });
        let mut outstanding = timing.outstanding.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        outstanding.retain(|op| op.upgrade().is_some_and(|op| op.state.load(Ordering::Acquire) != OP_DONE));
        outstanding.push(Arc::downgrade(&op));
        drop(outstanding);
        op
    }

    fn phase_of(&self, waited: u64, ran: u64) -> CallPhase {
        phase_of(self.kind, waited, ran)
    }

    /// How far it has come at `now`, in microseconds, while not done: its
    /// wait so far (None run), or its wait and its run so far.
    fn so_far(&self, now: Instant) -> Option<(u64, Option<u64>)> {
        let elapsed = micros(now.saturating_duration_since(self.queued));
        match self.state.load(Ordering::Acquire) {
            OP_WAITING => Some((elapsed, None)),
            // Its wait is counted already: only its run so far is added.
            OP_RUNNING => {
                let waited = self.waited_us.load(Ordering::Acquire);
                Some((waited, Some(elapsed.saturating_sub(waited))))
            }
            _ => None,
        }
    }

    /// Taken by the record's thread at `at`; false when the call gave it up.
    fn begin(&self, at: Instant) -> bool {
        if self.state.compare_exchange(OP_WAITING, OP_RUNNING, Ordering::AcqRel, Ordering::Acquire).is_err() {
            return false;
        }
        let (waiting, running, wait_us, _) = self.timing.counters(self.kind);
        let waited = micros(at.saturating_duration_since(self.queued));
        self.waited_us.store(waited, Ordering::Release);
        wait_us.fetch_add(waited, Ordering::AcqRel);
        running.fetch_add(1, Ordering::AcqRel);
        waiting.fetch_sub(1, Ordering::AcqRel);
        true
    }

    /// Done by the record's thread, having taken `took`.
    fn finish(&self, took: Duration) {
        if self.state.compare_exchange(OP_RUNNING, OP_DONE, Ordering::AcqRel, Ordering::Acquire).is_err() {
            return;
        }
        let (_, running, _, took_us) = self.timing.counters(self.kind);
        let took = micros(took);
        took_us.fetch_add(took, Ordering::AcqRel);
        self.timing.worst_op(self.kind, self.waited_us.load(Ordering::Acquire), took);
        running.fetch_sub(1, Ordering::AcqRel);
    }

    /// Given up by the call: no longer counted as outstanding wherever it
    /// stood, its time so far kept.
    fn abandon(&self) {
        let (waiting, running, wait_us, took_us) = self.timing.counters(self.kind);
        let elapsed = micros(self.queued.elapsed());
        match self.state.swap(OP_DONE, Ordering::AcqRel) {
            OP_WAITING => {
                wait_us.fetch_add(elapsed, Ordering::AcqRel);
                self.timing.worst_op(self.kind, elapsed, 0);
                waiting.fetch_sub(1, Ordering::AcqRel);
            }
            OP_RUNNING => {
                let waited = self.waited_us.load(Ordering::Acquire);
                let ran = elapsed.saturating_sub(waited);
                took_us.fetch_add(ran, Ordering::AcqRel);
                self.timing.worst_op(self.kind, waited, ran);
                running.fetch_sub(1, Ordering::AcqRel);
            }
            _ => {}
        }
    }
}

/// The call's hold on one of its reads or writes: dropped, as the call
/// stops waiting for it however that happens, it gives up what is not
/// done yet.
struct OpHeld(Option<Arc<StoreOp>>);

impl Drop for OpHeld {
    fn drop(&mut self) {
        if let Some(op) = &self.0 {
            op.abandon();
        }
    }
}

/// One job counted in a queue's depth until it is taken, or dropped
/// untaken: however it ends, it is counted out once.
struct Depth(Arc<AtomicUsize>);

impl Depth {
    fn enter(depth: &Arc<AtomicUsize>) -> Depth {
        depth.fetch_add(1, Ordering::AcqRel);
        Depth(depth.clone())
    }
}

impl Drop for Depth {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// A command as it waits in the writer's queue: the write it is for the
/// call that sends it, when a call does, counted in the queue's depth until
/// taken.
struct Queued {
    op: Option<Arc<StoreOp>>,
    /// The start of the call that sends it, when a call does: begun by the
    /// writer as it takes the command, which is skipped, never applied, if
    /// the call's node gave it up while it waited ([`apply_batch`]).
    start: Option<Arc<CallStart>>,
    _depth: Depth,
    /// When it was handed to the writer: how long it waited, said when a
    /// batch is slow ([`slow_apply`]).
    at: Instant,
    /// For a command its caller may give up while it waits
    /// ([`Record::hub_while`]): true once given up, read as the writer
    /// takes it. None for every other command.
    cancelled: Option<watch::Receiver<bool>>,
}

/// Who is told how an applied command came out: a caller waiting for it
/// ([`Record::apply`]); one waiting for it that may give it up before the
/// writer takes it, told `None` then ([`Record::hub_while`]); or nobody,
/// its failure only logged under the words it was sent with
/// ([`Record::hub_detached`]).
enum Reply {
    Wait(oneshot::Sender<Result<Applied, Rejected>>),
    WaitCancellable(oneshot::Sender<Option<Result<Applied, Rejected>>>),
    Detached(Box<Detached>),
}

/// What a command handed off unwaited keeps until it is done: the words its
/// failure is logged under, and its id's place among those pending. Boxed in
/// its [`Reply`], so every other queued job stays small.
struct Detached {
    on_err: String,
    _pending: Pending,
}

/// The ids of the commands handed off unwaited ([`Record::hub_detached`])
/// and not yet done: one sent again before the first is done is the same
/// write, and is not queued twice.
type PendingIds = Arc<Mutex<std::collections::HashSet<String>>>;

/// A detached command's id among those pending until it is done, or let go
/// unapplied (a stopped writer, a dropped job).
struct Pending {
    id: String,
    ids: PendingIds,
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.ids.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&self.id);
    }
}

impl Reply {
    fn send(self, result: Result<Applied, Rejected>) {
        match self {
            Reply::Wait(done) => {
                let _ = done.send(result);
            }
            Reply::WaitCancellable(done) => {
                let _ = done.send(Some(result));
            }
            Reply::Detached(detached) => {
                if let Err(err) = result {
                    eprintln!("pill-hub: {}: {err:?}", detached.on_err);
                }
            }
        }
    }

    /// Its command was given up before the writer took it: never applied.
    fn skipped(self) {
        match self {
            Reply::WaitCancellable(done) => {
                let _ = done.send(None);
            }
            // A tool call's, given up by its node ([`CallStart`]): its task
            // was stopped, so nobody reads this.
            other => other.send(Err(Rejected::Failed { error: "the command was given up before it was applied".into() })),
        }
    }
}

enum Job {
    /// A command to apply; `true` when a person waits on it though the hub
    /// sends it ([`Record::hub_priority`], [`is_member_priority`]).
    Apply(Box<Envelope>, Reply, Queued, bool),
    /// An index-only write on the writer's connection, between commands:
    /// no row changes, no event, no revision ([`Record::maintain`]).
    Maintain(Maintenance),
    /// The revisions a rollback left dead ([`Record::record_rollback_rev_gap`]).
    RevGap(RevGapWrite),
    Tick,
    /// A project's check-in prepared, or none where it could not be: opened
    /// by the tick that follows ([`prepare_check_ins`]).
    Prepared(pill_proto::ProjectId, Option<Box<PreparedCheckIn>>),
    /// Answered once every job before it is done: what a freeze waits on.
    Barrier(oneshot::Sender<()>),
}

/// One index-only write, run on the writer's connection.
type Maintenance = Box<dyn FnOnce(&SqliteStore) + Send>;

/// What [`SqliteStore::record_rollback_rev_gap`] is given, and who waits.
struct RevGapWrite {
    rollback_id: String,
    restored_rev: Revision,
    floor_rev: Revision,
    at: pill_proto::Millis,
    done: oneshot::Sender<Result<Revision, String>>,
}

/// What a frozen record still takes: the demotion that ends a move's copy,
/// or the resume that calls it off.
fn thaws(command: &Command) -> bool {
    matches!(command, Command::HubDemoted(_) | Command::WorkspaceResumeHub(_))
}

pub(crate) fn frozen_out() -> Rejected {
    Rejected::conflict("the hub is being copied for its move: try again in a moment")
}

/// Why nothing is taken where a move ended with nobody able to say whether
/// the hub went ([`Record::left_unsettled`]).
pub(crate) const UNSETTLED: &str = "the hub's move was cut short, and it is not known whether the hub moved: start it again";

/// Whether a command was refused only because the record is frozen for a
/// move's copy: the same command can be sent again once it thaws.
pub fn is_frozen_out(rejected: &Rejected) -> bool {
    *rejected == frozen_out()
}

/// Whether a move is copying the hub, or has taken it, read without the
/// record's handle: held by what outlives none of the writer
/// ([`Record::moving`]).
#[derive(Clone)]
pub(crate) struct Moving {
    frozen: Arc<std::sync::atomic::AtomicBool>,
    demoted: Arc<std::sync::atomic::AtomicBool>,
    unsettled: Arc<std::sync::atomic::AtomicBool>,
}

impl Moving {
    /// Whether a move copies the hub now, and will say how it ended.
    pub(crate) fn is_being_copied(&self) -> bool {
        self.frozen.load(std::sync::atomic::Ordering::SeqCst) && !self.unsettled.load(std::sync::atomic::Ordering::SeqCst)
    }

    pub(crate) fn is_demoted(&self) -> bool {
        self.demoted.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Refused while the hub is copied for its move, and, with `moved`,
    /// after. The freeze is read first: a move demotes the record before it
    /// lets the freeze go, so one of the two is always seen.
    pub(crate) fn refused(&self, moved: &str) -> Result<(), Rejected> {
        if self.frozen.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(if self.unsettled.load(std::sync::atomic::Ordering::SeqCst) { Rejected::not_allowed(UNSETTLED) } else { frozen_out() });
        }
        if self.is_demoted() {
            return Err(Rejected::not_allowed(moved));
        }
        Ok(())
    }
}

/// Where the freeze for a move's copy stands, for whoever waits it out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Gate {
    Open,
    Frozen,
    /// This copy was demoted: the hub went with the snapshot, and nothing
    /// that waited for a thaw is for this record any more.
    Demoted,
}

/// Each thaw of a record from here on ([`Record::each_thaw`]).
pub(crate) struct Thaws(watch::Receiver<Gate>);

impl Thaws {
    /// Waits for the next: `true` once the record takes commands again
    /// after a freeze, `false` once this copy is demoted or the record
    /// gone. A freeze let go before this is asked is one all the same.
    pub(crate) async fn next(&mut self) -> bool {
        if self.0.changed().await.is_err() {
            return false;
        }
        let open = match self.0.wait_for(|gate| *gate != Gate::Frozen).await {
            Ok(gate) => *gate == Gate::Open,
            Err(_) => false,
        };
        open
    }
}

/// What [`Record::read_within_wait`] gives: the read, or why it was left
/// unread.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WithinWait<T> {
    /// A shared reader took it within its wait and read it to its end.
    Read(T),
    /// Every shared reader busy and as many reads again waiting: never
    /// queued, answered at once.
    BackedUp,
    /// Queued, and no shared reader took it within its wait: let go, and
    /// skipped by a reader that comes to it later.
    TimedOut,
}

#[derive(Clone)]
pub struct Record {
    /// Held by every handle, and by nothing the writer waits on: with the
    /// last one gone, the writer stops.
    tx: Arc<std_mpsc::Sender<Job>>,
    reads: std_mpsc::Sender<Reading>,
    /// The point look-ups' own readers ([`Record::read_fast`]).
    fast_reads: std_mpsc::Sender<Reading>,
    /// A place for each bulk read that may be handed to the shared readers
    /// ([`Record::read_bulk`]).
    bulk: Arc<tokio::sync::Semaphore>,
    /// The place no other bulk read may take ([`Record::read_search`]).
    searches: Arc<tokio::sync::Semaphore>,
    /// The snapshots every reader holds now.
    snapshots: Snapshots,
    revision: watch::Receiver<Revision>,
    clock: Arc<dyn Clock>,
    /// Set while the hub's folder is copied for a move: nothing is written
    /// but the demotion that ends the copy, or the resume that calls it off.
    frozen: Arc<std::sync::atomic::AtomicBool>,
    /// Set once this copy is demoted (`hub.demoted` committed, or found on
    /// disk at open): the writer drops every tick from then on, one queued
    /// before the demotion too, and [`Record::tick`] queues none.
    demoted: Arc<std::sync::atomic::AtomicBool>,
    /// Set, with the freeze kept, where it could not be told whether the
    /// demotion is on disk ([`Record::left_unsettled`]).
    unsettled: Arc<std::sync::atomic::AtomicBool>,
    /// The freeze as those waiting for it to end see it ([`Record::thawed`]).
    /// Frozen whenever `frozen` is set, and set first: a command refused as
    /// frozen out never finds it open until the freeze is let go.
    gate: Arc<watch::Sender<Gate>>,
    /// Told of every event appended, in order, beside the runner
    /// ([`Record::subscribe`]).
    listeners: Listeners,
    /// Reads handed to the readers and not yet taken by one.
    read_depth: Arc<AtomicUsize>,
    /// Point look-ups handed to their own readers and not yet taken.
    fast_read_depth: Arc<AtomicUsize>,
    /// Commands handed to the writer and not yet taken by it.
    write_depth: Arc<AtomicUsize>,
    /// The ids of detached commands not yet done ([`Pending`]).
    detached: PendingIds,
    /// How many readers it opened ([`readers_for`]).
    readers: usize,
    /// How many short-read readers it opened ([`fast_readers_for`]).
    fast_readers: usize,
    /// The runner's liveness, told of each batch of events handed to the
    /// runner as it is handed ([`Record::watch_runner`]); none till then.
    runner_health: RunnerHealthSlot,
    /// How long each step of opening it took ([`Record::open_steps`]).
    opened: Arc<[(&'static str, Duration)]>,
    /// Each project's board generation ([`Record::board_gen`]), moved on by
    /// the writer as it commits what changes a board's read.
    board_gens: Arc<Mutex<BoardGens>>,
    /// Changes each time some board generation does
    /// ([`Record::follow_board`]).
    board_notify: watch::Receiver<u64>,
    /// How many short reads were said to be slow ([`slow_fast_read`],
    /// [`Record::slow_fast_read_count`]).
    slow_fast_reads: Arc<AtomicU64>,
    /// Who waits for a command to reach the writer's queue, by its id
    /// ([`Record::wait_queued_for_tests`]).
    queued_watchers: Arc<Mutex<HashMap<String, oneshot::Sender<()>>>>,
    /// Whether anyone does: all a command sent outside tests looks at.
    has_queued_watchers: Arc<AtomicBool>,
    /// The threads that hold its connections, for [`Record::close`].
    #[cfg(test)]
    threads: Arc<Mutex<Vec<std::thread::JoinHandle<()>>>>,
}

/// How far each project's board has moved, in memory alone: a generation
/// per project, and one for every project (`global`), moved on when a
/// board event names no project it can be read as. Never read from the
/// store: it counts from zero each time the record is opened.
#[derive(Debug, Default)]
struct BoardGens {
    by_project: HashMap<ProjectId, u64>,
    global: u64,
}

/// The events that may change what `board.read` answers.
fn moves_a_board(kind: &EventKind) -> bool {
    matches!(
        kind,
        EventKind::BoardChannelCreated
            | EventKind::BoardPosted
            | EventKind::BoardChannelUpdated
            | EventKind::BoardEdited
            | EventKind::BoardDeleted
            | EventKind::BoardLabeled
            | EventKind::BoardAcked
            | EventKind::TaskCreated
            | EventKind::TaskReady
            | EventKind::TaskClaimed
            | EventKind::TaskRenewed
            | EventKind::TaskReleased
            | EventKind::TaskExpired
            | EventKind::TaskCompleted
            | EventKind::TaskFailed
            | EventKind::TaskBlocked
            | EventKind::TaskUnblocked
            | EventKind::TaskCanceled
            | EventKind::TaskReopened
            | EventKind::TaskAssigned
            | EventKind::TaskNeedsChanged
            | EventKind::BoardScheduleSet
            | EventKind::BoardScheduleFired
            | EventKind::BoardScheduleEnded
            | EventKind::BoardGrantSet
    )
}

/// The writer's side of the boards' generations: what it moves on as it
/// commits, and whom it tells.
struct BoardMoves {
    gens: Arc<Mutex<BoardGens>>,
    notify: watch::Sender<u64>,
}

impl BoardMoves {
    /// Moves on the generation of each project whose board `events` change
    /// (every project's, for one whose project cannot be read: never a
    /// wake missed), and tells those following once if any moved. Nothing
    /// is read from the store.
    fn note<'a>(&self, events: impl IntoIterator<Item = &'a Event>) {
        let mut moved = false;
        {
            let mut gens: Option<std::sync::MutexGuard<'_, BoardGens>> = None;
            for event in events {
                if !moves_a_board(&event.kind) {
                    continue;
                }
                let gens = gens.get_or_insert_with(|| self.gens.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
                match event.detail.get("project").and_then(serde_json::Value::as_str).and_then(|p| ProjectId::parse(p).ok()) {
                    Some(project) => {
                        let gen = gens.by_project.entry(project).or_insert(0);
                        *gen = gen.wrapping_add(1);
                    }
                    None => gens.global = gens.global.wrapping_add(1),
                }
                moved = true;
            }
        }
        if moved {
            self.notify.send_modify(|n| *n = n.wrapping_add(1));
        }
    }
}

/// Where the record's writer finds the runner's liveness, once it is set.
type RunnerHealthSlot = Arc<std::sync::OnceLock<Arc<crate::runner::health::RunnerHealth>>>;

/// What is told of the events the record appends, beside the runner.
type Listeners = Arc<Mutex<Vec<Box<dyn Fn(&[Event]) + Send>>>>;

/// The steps of opening the record, each with how long it took.
type OpenSteps = Vec<(&'static str, Duration)>;

/// Why the record could not be opened or read.
#[derive(Debug, thiserror::Error)]
pub enum RecordError {
    #[error("{0}")]
    Open(String),
    #[error("the record's writer has stopped")]
    Stopped,
    #[error("{0}")]
    Store(String),
}

impl Record {
    /// Opens the record at `path` on a thread of its own. `events` is told
    /// of every event appended from now on. `forced`: each commit is forced
    /// to disk before its callers are answered.
    pub fn open(
        path: &Path,
        said: SaidReader,
        clock: Arc<dyn Clock>,
        events: mpsc::UnboundedSender<Msg>,
        forced: bool,
        registry_nudge_ms: pill_proto::Millis,
        board_sweep_ms: pill_proto::Millis,
    ) -> Result<Record, RecordError> {
        let keeping = LogKeeping { over: EMPTY_LOG_OVER, ..LogKeeping::default() };
        Record::open_keeping(path, said, clock, events, forced, registry_nudge_ms, board_sweep_ms, keeping)
    }

    /// [`Record::open`], its log kept as `keeping` says.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn open_keeping(
        path: &Path,
        said: SaidReader,
        clock: Arc<dyn Clock>,
        events: mpsc::UnboundedSender<Msg>,
        forced: bool,
        registry_nudge_ms: pill_proto::Millis,
        board_sweep_ms: pill_proto::Millis,
        keeping: LogKeeping,
    ) -> Result<Record, RecordError> {
        let (tx, rx) = std_mpsc::channel::<Job>();
        let tx = Arc::new(tx);
        let snapshots = Snapshots::default();
        let writer_snapshots = snapshots.clone();
        let (wanted, to_prepare) = std_mpsc::channel::<pill_proto::ProjectId>();
        let kept_clock = clock.clone();
        let began = Instant::now();
        let (opened_tx, opened_rx) = std_mpsc::channel::<Result<OpenSteps, String>>();
        let (revision_tx, revision) = watch::channel(Revision::ZERO);
        let at = path.to_path_buf();
        let frozen: Arc<std::sync::atomic::AtomicBool> = Arc::default();
        let writer_frozen = frozen.clone();
        let demoted: Arc<std::sync::atomic::AtomicBool> = Arc::default();
        let writer_demoted = demoted.clone();
        let listeners: Listeners = Arc::default();
        let writer_listeners = listeners.clone();
        let runner_health: RunnerHealthSlot = Arc::default();
        let writer_runner_health = runner_health.clone();
        let board_gens: Arc<Mutex<BoardGens>> = Arc::default();
        let (board_tx, board_notify) = watch::channel(0u64);
        let board_moves = BoardMoves { gens: board_gens.clone(), notify: board_tx };
        let writer = std::thread::Builder::new()
            .name("pill-record".into())
            .spawn(move || {
                let opened = SqliteStore::open(&at).and_then(|store| {
                    store.force_writes(forced)?;
                    Ok(store.with_transcripts(Box::new(said)).with_registry_nudge_ms(registry_nudge_ms).with_board_sweep_ms(board_sweep_ms).with_check_ins_prepared(CHECK_IN_BUDGET))
                });
                let store = match opened {
                    Ok(store) => store,
                    Err(err) => {
                        let _ = opened_tx.send(Err(format!("{}: {err}", at.display())));
                        return;
                    }
                };
                // A copy a hub move left behind, as it was on disk: it never
                // ticks again.
                if store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY).ok().flatten().is_some_and(|w| w.moved_to.is_some()) {
                    writer_demoted.store(true, std::sync::atomic::Ordering::SeqCst);
                }
                let _ = revision_tx.send(store.revision());
                let _ = opened_tx.send(Ok(store.open_steps().to_vec()));
                let beside = Beside::start(&at, keeping, writer_snapshots, wanted);
                run(store, rx, clock, events, writer_listeners, writer_runner_health, revision_tx, board_moves, writer_frozen, writer_demoted, &beside);
            })
            .map_err(|err| RecordError::Open(format!("the record's writer: {err}")))?;
        let mut opened = match opened_rx.recv() {
            Ok(Ok(steps)) => steps,
            Ok(Err(err)) => return Err(RecordError::Open(err)),
            Err(_) => return Err(RecordError::Stopped),
        };
        // The writer's thread begun and its store set up, beside the open.
        let written = began.elapsed();
        opened.push(("writer", written.saturating_sub(opened.iter().map(|(_, took)| *took).sum())));
        // The readers, once the writer has made the record's file: the
        // shared queue's, and the point look-ups' own.
        let file_limit = soft_file_limit();
        let readers = readers_for(std::env::var("PILL_HUB_READERS").ok().as_deref(), file_limit);
        // Each runs until the record's last handle is gone; only tests wait
        // for them to end ([`Record::close`]).
        let mut threads = vec![writer];
        let reads = spawn_readers(path, readers, "pill-record-read", registry_nudge_ms, &mut threads)?;
        let fast_readers = fast_readers_for(file_limit);
        let fast_reads = spawn_readers(path, fast_readers, "pill-record-fast", registry_nudge_ms, &mut threads)?;
        opened.push(("readers", began.elapsed().saturating_sub(written)));
        threads.push(prepare_check_ins(path, to_prepare, Arc::downgrade(&tx), kept_clock.clone(), snapshots.clone(), registry_nudge_ms)?);
        Ok(Record {
            tx,
            reads,
            fast_reads,
            bulk: Arc::new(tokio::sync::Semaphore::new(bulk_reads_for(readers))),
            searches: Arc::new(tokio::sync::Semaphore::new(search_reads_for(readers))),
            snapshots,
            revision,
            clock: kept_clock,
            gate: Arc::new(watch::Sender::new(if demoted.load(std::sync::atomic::Ordering::SeqCst) { Gate::Demoted } else { Gate::Open })),
            frozen,
            demoted,
            unsettled: Arc::default(),
            listeners,
            read_depth: Arc::default(),
            fast_read_depth: Arc::default(),
            write_depth: Arc::default(),
            detached: Arc::default(),
            readers,
            fast_readers,
            runner_health,
            opened: opened.into(),
            board_gens,
            board_notify,
            slow_fast_reads: Arc::default(),
            queued_watchers: Arc::default(),
            has_queued_watchers: Arc::default(),
            #[cfg(test)]
            threads: Arc::new(Mutex::new(threads)),
        })
    }

    /// Lets the record go and waits until its writer and readers have closed
    /// their connections: a drop alone does not wait, and the last of them to
    /// close deletes the `-wal` and `-shm` beside the file at some moment
    /// after it. For tests that then copy or move the files, as a watchdog
    /// does once the hub's process has ended. It must be the last handle:
    /// with another one held the writer never stops, so this panics rather
    /// than wait on it.
    #[cfg(test)]
    pub(crate) fn close(self) {
        // Not `tx`'s count: the check-ins' thread holds that too for a moment.
        assert_eq!(Arc::strong_count(&self.threads), 1, "Record::close: another handle still holds this record, so its writer would never stop");
        let threads = std::mem::take(&mut *self.threads.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
        drop(self);
        for thread in threads {
            // One that panicked let its connection go as it unwound.
            let _ = thread.join();
        }
    }

    /// A record whose writer and readers have stopped: every read and
    /// command fails as [`RecordError::Stopped`]. For tests. It says it has
    /// one reader: with none, [`Record::read_within_wait`] would take its
    /// empty queue for a backed-up one and never come to the stopped reader.
    #[cfg(test)]
    pub(crate) fn stopped() -> Record {
        let (tx, _) = std_mpsc::channel::<Job>();
        let (reads, _) = std_mpsc::channel::<Reading>();
        let (fast_reads, _) = std_mpsc::channel::<Reading>();
        let (_, revision) = watch::channel(Revision::ZERO);
        let (_, board_notify) = watch::channel(0u64);
        Record {
            tx: Arc::new(tx),
            reads,
            fast_reads,
            bulk: Arc::new(tokio::sync::Semaphore::new(1)),
            searches: Arc::new(tokio::sync::Semaphore::new(0)),
            snapshots: Snapshots::default(),
            revision,
            clock: Arc::new(crate::clock::SystemClock),
            frozen: Arc::default(),
            demoted: Arc::default(),
            unsettled: Arc::default(),
            gate: Arc::new(watch::Sender::new(Gate::Open)),
            listeners: Arc::default(),
            read_depth: Arc::default(),
            fast_read_depth: Arc::default(),
            write_depth: Arc::default(),
            detached: Arc::default(),
            readers: 1,
            fast_readers: 0,
            runner_health: Arc::default(),
            opened: Arc::default(),
            board_gens: Arc::default(),
            board_notify,
            slow_fast_reads: Arc::default(),
            queued_watchers: Arc::default(),
            has_queued_watchers: Arc::default(),
            threads: Arc::default(),
        }
    }

    /// How long a read on the short readers may take while
    /// [`Record::hold_every_shared_reader`] holds the shared ones. Those are
    /// let go only once it has answered, so a read that waits on them never
    /// does, however long this is: it only leaves a loaded machine room.
    /// For tests.
    #[cfg(test)]
    pub(crate) const FAST_ANSWER: Duration = Duration::from_secs(5);

    /// Every shared reader held by a long read, and as many reads again
    /// waiting behind them: let go by storing `false`. For tests.
    #[cfg(test)]
    pub(crate) async fn hold_every_shared_reader(&self) -> (Arc<AtomicBool>, Vec<tokio::task::JoinHandle<Result<(), RecordError>>>) {
        let held = Arc::new(AtomicBool::new(true));
        let inside = Arc::new(AtomicUsize::new(0));
        let long: Vec<_> = (0..self.readers() * 2)
            .map(|_| {
                let (record, held, inside) = (self.clone(), held.clone(), inside.clone());
                tokio::spawn(async move {
                    record
                        .read(move |_| {
                            inside.fetch_add(1, Ordering::SeqCst);
                            while held.load(Ordering::SeqCst) {
                                std::thread::sleep(Duration::from_millis(5));
                            }
                            Ok(())
                        })
                        .await
                })
            })
            .collect();
        let until = Instant::now() + Duration::from_secs(5);
        // Both: the last of the reads may still be on their way into the
        // queue once every reader is held.
        while (inside.load(Ordering::SeqCst) != self.readers() || self.read_queue_depth() < self.readers()) && Instant::now() < until {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let (inside, waiting, readers) = (inside.load(Ordering::SeqCst), self.read_queue_depth(), self.readers());
        assert_eq!(inside, readers, "every shared reader held: {inside} of {readers}, {waiting} waiting");
        assert!(waiting >= readers, "and as many waiting behind them: {waiting} waiting, {readers} readers");
        (held, long)
    }

    /// Waits for the short readers to have taken every read queued for them:
    /// the hub's own may be passing through at any moment. One that stays
    /// queued fails. For tests.
    #[cfg(test)]
    pub(crate) async fn wait_fast_read_queue_drained(&self) {
        let until = Instant::now() + Duration::from_secs(5);
        while self.fast_read_queue_depth() != 0 && Instant::now() < until {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert_eq!(self.fast_read_queue_depth(), 0, "the short reads' queue drains");
    }

    /// How many handles hold this record open now: with none its threads and
    /// connections go. For tests, asked after the last was dropped.
    #[cfg(test)]
    pub(crate) fn holders(&self) -> Box<dyn Fn() -> usize> {
        let tx = Arc::downgrade(&self.tx);
        Box::new(move || tx.strong_count())
    }

    /// Tells `health` of every batch of events handed to the runner from now
    /// on, as it is handed: how far behind the runner is
    /// ([`crate::runner::health::RunnerHealth::note_events_enqueued`]).
    /// Once; a second is ignored.
    pub fn watch_runner(&self, health: Arc<crate::runner::health::RunnerHealth>) {
        health.follow_record(self.follow());
        let _ = self.runner_health.set(health);
    }

    /// Tells `listen` of every event appended from now on, in order, each
    /// commit's together, before the commit's callers are answered (as the
    /// runner is told). It runs on the record's writer: it only hands the
    /// events on, and never blocks.
    pub fn subscribe(&self, listen: impl Fn(&[Event]) + Send + 'static) {
        self.listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(Box::new(listen));
    }

    /// How long each step of opening the record took, in order: the
    /// store's own ([`SqliteStore::open_steps`]), then `writer` and
    /// `readers`. For the hub's start to say where a slow open was slow.
    pub fn open_steps(&self) -> &[(&'static str, Duration)] {
        &self.opened
    }

    /// How many connections read the record ([`readers_for`]).
    pub fn readers(&self) -> usize {
        self.readers
    }

    /// How many connections serve the short reads ([`fast_readers_for`],
    /// [`Record::read_fast`]).
    pub fn fast_readers(&self) -> usize {
        self.fast_readers
    }

    /// How many reads wait for a reader now.
    pub fn read_queue_depth(&self) -> usize {
        self.read_depth.load(Ordering::Acquire)
    }

    /// How many point look-ups wait for their own readers now
    /// ([`Record::read_fast`]).
    pub fn fast_read_queue_depth(&self) -> usize {
        self.fast_read_depth.load(Ordering::Acquire)
    }

    /// How many commands wait for the writer now.
    pub fn write_queue_depth(&self) -> usize {
        self.write_depth.load(Ordering::Acquire)
    }

    /// Resolves once the command sent as `id` is in the writer's queue,
    /// whatever else is queued before it ([`Record::write_queue_depth`]
    /// counts the hub's own writes too). Called before the command is sent;
    /// one wait at a time for an id. For tests.
    #[doc(hidden)]
    pub fn wait_queued_for_tests(&self, id: impl Into<String>) -> oneshot::Receiver<()> {
        let (tell, told) = oneshot::channel();
        let mut watchers = self.queued_watchers.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        watchers.insert(id.into(), tell);
        self.has_queued_watchers.store(true, Ordering::Release);
        told
    }

    /// Tells whoever waits for the command `id` that it is queued.
    fn notify_queued(&self, id: &str) {
        if !self.has_queued_watchers.load(Ordering::Acquire) {
            return;
        }
        let told = {
            let mut watchers = self.queued_watchers.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let told = watchers.remove(id);
            if watchers.is_empty() {
                self.has_queued_watchers.store(false, Ordering::Release);
            }
            told
        };
        if let Some(told) = told {
            let _ = told.send(());
        }
    }

    /// Hands a command to the writer, and tells whoever waits for it to be
    /// queued. Its id is copied only while a test waits for one.
    fn queue_apply(&self, command: Envelope, reply: Reply, queued: Queued, priority: bool) -> Result<(), std_mpsc::SendError<Job>> {
        let watched = self.has_queued_watchers.load(Ordering::Acquire).then(|| command.id.clone());
        self.tx.send(Job::Apply(Box::new(command), reply, queued, priority))?;
        if let Some(id) = watched {
            self.notify_queued(&id);
        }
        Ok(())
    }

    /// Applies a command. It is checked, applied and committed before this
    /// returns.
    pub async fn apply(&self, command: Envelope) -> Result<Applied, Rejected> {
        self.apply_with_priority(command, false).await
    }

    /// [`Record::apply`]; `priority` puts the command among the members'
    /// whoever sends it ([`is_member_priority`]).
    async fn apply_with_priority(&self, command: Envelope, priority: bool) -> Result<Applied, Rejected> {
        // Refused here early, and by the writer for good: a command that got
        // past this as the freeze began is refused when its turn comes.
        if self.frozen.load(std::sync::atomic::Ordering::SeqCst) && !thaws(&command.command) {
            return Err(self.frozen_out());
        }
        let demotes = matches!(command.command, Command::HubDemoted(_));
        // Begun by the writer as it takes it, for the tool call that sends
        // it, when one does: a call its node gave up already queues nothing,
        // its task stopped (`Tools::cancel`) and ending at this wait.
        let start = current_start();
        if start.as_ref().is_some_and(|start| start.cancelled()) {
            std::future::pending::<()>().await;
        }
        let (done, wait) = oneshot::channel();
        // Timed for the tool call that writes, when one does. A command whose
        // caller stops waiting after the writer took it is still done; only
        // its timing is let go.
        let op = current_timing().map(|timing| StoreOp::new(timing, OpKind::Write));
        let _held = OpHeld(op.clone());
        let queued = Queued { op, start, _depth: Depth::enter(&self.write_depth), at: Instant::now(), cancelled: None };
        if self.queue_apply(command, Reply::Wait(done), queued, priority).is_err() {
            return Err(Rejected::Failed { error: "the record's writer has stopped".into() });
        }
        let applied = wait.await.unwrap_or_else(|_| Err(Rejected::Failed { error: "the record's writer has stopped".into() }));
        if demotes && applied.is_ok() {
            self.found_demoted();
        }
        applied
    }

    /// The demotion is on disk: this copy is the hub no longer, whatever was
    /// answered to it.
    pub(crate) fn found_demoted(&self) {
        self.demoted.store(true, std::sync::atomic::Ordering::SeqCst);
        self.gate.send_replace(Gate::Demoted);
    }

    /// Frozen for good: whether the demotion is on disk could not be told, so
    /// this copy takes nothing more until the hub's next start looks. Two
    /// copies never both go on as the hub.
    pub(crate) fn left_unsettled(&self) {
        self.unsettled.store(true, std::sync::atomic::Ordering::SeqCst);
    }

    pub(crate) fn is_unsettled(&self) -> bool {
        self.unsettled.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Why a frozen record refuses a command now.
    fn frozen_out(&self) -> Rejected {
        if self.is_unsettled() { Rejected::not_allowed(UNSETTLED) } else { frozen_out() }
    }

    /// Freezes the record for a move's copy, or lets it go. Every write
    /// that was committed before this returns is in the copy; none after:
    /// the writer checks the freeze as it takes each command, and this
    /// waits for the writer to finish every job queued before it.
    pub async fn freeze(&self, on: bool) {
        // The gate frozen before the record is, and opened after: whoever
        // was frozen out never finds it open while the record still refuses.
        let gate = |to: Gate| {
            self.gate.send_if_modified(|gate| {
                let changed = *gate != Gate::Demoted && *gate != to;
                if changed {
                    *gate = to;
                }
                changed
            });
        };
        if on {
            gate(Gate::Frozen);
        }
        self.frozen.store(on, std::sync::atomic::Ordering::SeqCst);
        if !on {
            gate(Gate::Open);
        }
        let (done, wait) = oneshot::channel();
        if self.tx.send(Job::Barrier(done)).is_ok() {
            let _ = wait.await;
        }
    }

    /// Returns once the writer has taken every command handed to it before
    /// this: each is committed and on disk once this returns, but for one
    /// whose call its node gave up before the writer took it
    /// ([`CallStart::cancel_unstarted`]), which is skipped, never applied.
    /// One whose caller went otherwise (its task aborted, its call already
    /// begun) is committed all the same.
    pub(crate) async fn barrier(&self) {
        let (done, wait) = oneshot::channel();
        if self.tx.send(Job::Barrier(done)).is_ok() {
            let _ = wait.await;
        }
    }

    /// Waits out a freeze for a move's copy, without polling: `true` once
    /// the record takes commands again (at once when it is not frozen),
    /// `false` once this copy is demoted, when what waited is for the hub
    /// that moved, not for this record. Dropped while it waits, it leaves
    /// nothing behind.
    pub async fn thawed(&self) -> bool {
        let mut gate = self.gate.subscribe();
        let open = match gate.wait_for(|gate| *gate != Gate::Frozen).await {
            Ok(gate) => *gate == Gate::Open,
            Err(_) => false,
        };
        open
    }

    /// Every freeze let go from now on, for what has to be said again after
    /// one; [`Record::thawed`] waits out the one there is.
    pub(crate) fn each_thaw(&self) -> Thaws {
        Thaws(self.gate.subscribe())
    }

    /// Whether this copy was demoted by a hub move.
    pub fn is_demoted(&self) -> bool {
        self.demoted.load(std::sync::atomic::Ordering::SeqCst) || *self.gate.borrow() == Gate::Demoted
    }

    pub fn is_frozen(&self) -> bool {
        self.frozen.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// [`Record::freeze`], from what cannot wait: a test's callback.
    #[cfg(test)]
    pub(crate) fn freeze_now(&self, on: bool) {
        std::thread::scope(|scope| {
            scope.spawn(|| tokio::runtime::Builder::new_current_thread().build().unwrap().block_on(self.freeze(on)));
        });
    }

    /// Whether a move copies or has taken the hub, as this record says it
    /// from now on ([`Moving`]). It keeps no writer running.
    pub(crate) fn moving(&self) -> Moving {
        Moving { frozen: self.frozen.clone(), demoted: self.demoted.clone(), unsettled: self.unsettled.clone() }
    }

    /// The hub's time, as the record goes by it.
    pub fn now(&self) -> pill_proto::Millis {
        self.clock.now()
    }

    /// Applies one of the commands only the hub may send.
    pub async fn hub(&self, id: impl Into<String>, command: Command) -> Result<Applied, Rejected> {
        self.apply(Envelope::new(id, Actor::Hub, command)).await
    }

    /// Tells a notice the hub owes (`keys.db` keeps it until then), `what` it
    /// is of in the log: whether nothing more of it is owed, as the record
    /// has it, or refuses what it says and always will. Tried [`NOTE_TRIES`]
    /// times now; what keeps it tries again later. Told twice, the record
    /// keeps one.
    ///
    /// Each time under a command id of its own: one that could be told
    /// beforehand could be taken beforehand, by a device that means to make
    /// the change unseen. The record tells a repeat by the notice's `key`.
    pub(crate) async fn owed_notice_told(&self, what: &str, key: &str, text: &str) -> bool {
        for tried in 1..=NOTE_TRIES {
            let notice = Command::NoticePost(pill_proto::command::NoticePost { deliverables: Vec::new(), links: Vec::new(), id: None, text: text.to_owned(), key: Some(key.to_owned()), project: None, thread: None, supersedes: Vec::new() });
            let id = match crate::keys::random_hex(8) {
                Ok(random) => format!("notice:{key}:{random}"),
                Err(why) => {
                    eprintln!("pill-hub: a notice of {what} could not be written: {why}");
                    return false;
                }
            };
            match Box::pin(self.hub(id, notice)).await {
                Ok(_) => return true,
                Err(err @ (Rejected::Invalid { .. } | Rejected::NotFound { .. })) => {
                    eprintln!("pill-hub: a notice of {what} is refused for good, and is let go ({key}): {err}");
                    return true;
                }
                Err(err) => eprintln!("pill-hub: a notice of {what} could not be written (try {tried} of {NOTE_TRIES}): {err}"),
            }
            if tried < NOTE_TRIES {
                tokio::time::sleep(NOTE_AGAIN).await;
            }
        }
        false
    }

    /// [`Record::hub`] for a command a person waits on (the start of a turn
    /// a member's message asked for): taken with the members' own, ahead of
    /// the hub's other writes. Frozen, fenced and refused as any command is.
    pub async fn hub_priority(&self, id: impl Into<String>, command: Command) -> Result<Applied, Rejected> {
        self.apply_with_priority(Envelope::new(id, Actor::Hub, command), true).await
    }

    /// Applies one of the commands only the hub may send for a call that
    /// may be given up while it waits (`cancelled` turning true): `None`
    /// where it was given up before the writer took it, at once when it
    /// was given up already. Skipped so, it is never applied: no row
    /// changes, nothing is let go, and its id is not kept as done, so it
    /// is no retry of anything. Once the writer took it, it is applied and
    /// answered as [`Record::hub`] would. Never for a demotion.
    pub async fn hub_while(&self, id: impl Into<String>, command: Command, cancelled: watch::Receiver<bool>) -> Result<Option<Applied>, Rejected> {
        debug_assert!(!matches!(command, Command::HubDemoted(_)), "a demotion is applied and waited on");
        if *cancelled.borrow() {
            return Ok(None);
        }
        if self.frozen.load(std::sync::atomic::Ordering::SeqCst) && !thaws(&command) {
            return Err(self.frozen_out());
        }
        let (done, wait) = oneshot::channel();
        let op = current_timing().map(|timing| StoreOp::new(timing, OpKind::Write));
        let _held = OpHeld(op.clone());
        let queued = Queued { op, start: current_start(), _depth: Depth::enter(&self.write_depth), at: Instant::now(), cancelled: Some(cancelled) };
        if self.queue_apply(Envelope::new(id, Actor::Hub, command), Reply::WaitCancellable(done), queued, false).is_err() {
            return Err(Rejected::Failed { error: "the record's writer has stopped".into() });
        }
        match wait.await {
            Ok(Some(applied)) => applied.map(Some),
            Ok(None) => Ok(None),
            Err(_) => Err(Rejected::Failed { error: "the record's writer has stopped".into() }),
        }
    }

    /// Hands one of the commands only the hub may send to the writer and
    /// returns at once, waiting for nothing: for a write whose outcome
    /// nobody acts on (a read noting it was made), kept off the calling
    /// tool's time. It is queued before this returns, so whatever is sent
    /// or waited on after it (the caller's next command, a [`Record::barrier`]
    /// or a freeze) comes after it in the writer's queue. Its events are
    /// told as any command's are; a refusal, a freeze or a stopped writer
    /// is only logged, as `pill-hub: {on_err}: ...`. One sent again under
    /// the id of one still pending is the same write, already queued: it is
    /// dropped, and never counts twice against the writer's queue. Never
    /// for a demotion, whose caller must see it done ([`Record::apply`]).
    pub fn hub_detached(&self, id: impl Into<String>, command: Command, on_err: impl Into<String>) {
        debug_assert!(!matches!(command, Command::HubDemoted(_)), "a demotion is applied and waited on");
        let (id, on_err) = (id.into(), on_err.into());
        if self.frozen.load(std::sync::atomic::Ordering::SeqCst) && !thaws(&command) {
            eprintln!("pill-hub: {on_err}: {:?}", self.frozen_out());
            return;
        }
        // The pending ids held until it is in the writer's queue: one of the
        // same id sent meanwhile finds it there, never merely about to be.
        let mut ids = self.detached.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if !ids.insert(id.clone()) {
            return;
        }
        let pending = Pending { id: id.clone(), ids: self.detached.clone() };
        // Counted in the writer's queue, but in no call's timing.
        let queued = Queued { op: None, start: None, _depth: Depth::enter(&self.write_depth), at: Instant::now(), cancelled: None };
        let sent = self.queue_apply(Envelope::new(id, Actor::Hub, command), Reply::Detached(Box::new(Detached { on_err, _pending: pending })), queued, false);
        // Let go before a job the writer could not take is dropped: its
        // pending id takes the lock again to leave.
        drop(ids);
        if let Err(std_mpsc::SendError(Job::Apply(_, Reply::Detached(detached), ..))) = sent {
            eprintln!("pill-hub: {}: the record's writer has stopped", detached.on_err);
        }
    }

    /// A write beside the rows (Memory's curated enrichment, the boards'
    /// floors after a rollback): `write` runs on the connection that
    /// writes, between commands, and changes no row,
    /// appends no event and moves no revision. Refused while the record is
    /// frozen for a move's copy (`RecordError::Stopped`), and never waited
    /// on by a command.
    pub async fn maintain<T: Send + 'static>(&self, write: impl FnOnce(&SqliteStore) -> Result<T, pill_record::StoreError> + Send + 'static) -> Result<T, RecordError> {
        if self.is_frozen() {
            return Err(RecordError::Stopped);
        }
        let (done, wait) = oneshot::channel();
        let job: Maintenance = Box::new(move |store| {
            let _ = done.send(write(store).map_err(|err| err.to_string()));
        });
        self.tx.send(Job::Maintain(job)).map_err(|_| RecordError::Stopped)?;
        wait.await.map_err(|_| RecordError::Stopped)?.map_err(RecordError::Store)
    }

    /// Whether what a rollback undid was put right already
    /// ([`SqliteStore::rollback_reconciled`]).
    pub async fn rollback_reconciled(&self, rollback_id: String) -> Result<bool, RecordError> {
        self.read(move |store| store.rollback_reconciled(&rollback_id)).await
    }

    /// [`SqliteStore::advance_board_seq_floors`], on the connection that
    /// writes.
    pub async fn advance_board_seq_floors(&self, floors: Vec<(ProjectId, u64)>) -> Result<(), RecordError> {
        self.maintain(move |store| store.advance_board_seq_floors(&floors)).await
    }

    /// [`SqliteStore::mark_rollback_reconciled`], on the connection that
    /// writes.
    pub async fn mark_rollback_reconciled(&self, rollback_id: String, at: pill_proto::Millis) -> Result<(), RecordError> {
        self.maintain(move |store| store.mark_rollback_reconciled(&rollback_id, at)).await
    }

    /// [`SqliteStore::record_rollback_rev_gap`], on the connection that
    /// writes, telling whoever follows the revision where it is now. A job of
    /// its own, since [`Record::maintain`] moves no revision; refused while
    /// the record is frozen, as that is.
    pub async fn record_rollback_rev_gap(&self, rollback_id: String, restored_rev: Revision, floor_rev: Revision, at: pill_proto::Millis) -> Result<Revision, RecordError> {
        if self.is_frozen() {
            return Err(RecordError::Stopped);
        }
        let (done, wait) = oneshot::channel();
        self.tx.send(Job::RevGap(RevGapWrite { rollback_id, restored_rev, floor_rev, at, done })).map_err(|_| RecordError::Stopped)?;
        wait.await.map_err(|_| RecordError::Stopped)?.map_err(RecordError::Store)
    }

    /// [`SqliteStore::rollback_rev_gaps`].
    pub async fn rollback_rev_gaps(&self) -> Result<Vec<(Revision, Revision)>, RecordError> {
        self.read(|store| store.rollback_rev_gaps()).await
    }

    /// Reads the record. The closure runs on a connection of its own, inside
    /// one read: what it sees is one state of the record, with everything
    /// that was committed before the read began. One that waits or runs
    /// [`SLOW_MS`] or more is said, by where it was called from.
    #[track_caller]
    pub fn read<T: Send + 'static>(
        &self,
        read: impl FnOnce(&SqliteStore) -> Result<T, pill_record::StoreError> + Send + 'static,
    ) -> impl std::future::Future<Output = Result<T, RecordError>> + Send + '_ {
        let of = ReadOf::At(std::panic::Location::caller());
        async move { read_on(&self.reads, &self.read_depth, self.reading(of, Pool::Shared), read).await }
    }

    /// Reads the record as [`Record::read`] does, for a read that may take
    /// long however little is asked of it (a collection's rows, a search, a
    /// project's digest), named `name` where it is slow. At most
    /// [`bulk_reads_for`] of them are handed to the shared readers at once,
    /// first come first served: however many are asked for, the rest of the
    /// shared readers are left to every other read, and the short reads'
    /// own ([`Record::read_fast`]) are never touched. Its wait for its turn
    /// is a wait for a reader in its call's timing.
    pub async fn read_bulk<T: Send + 'static>(
        &self,
        name: &'static str,
        read: impl FnOnce(&SqliteStore) -> Result<T, pill_record::StoreError> + Send + 'static,
    ) -> Result<T, RecordError> {
        self.read_placed(name, self.bulk.clone().acquire_owned(), read).await
    }

    /// Reads the record as [`Record::read_bulk`] does, for Memory's search:
    /// in the place kept for searches ([`search_reads_for`]) or a bulk
    /// read's, whichever is free first. So a search never waits behind
    /// queued bulk reads alone (many threads listing the record's rows at
    /// once), and searches made together still share the bulk reads' places.
    pub async fn read_search<T: Send + 'static>(
        &self,
        name: &'static str,
        read: impl FnOnce(&SqliteStore) -> Result<T, pill_record::StoreError> + Send + 'static,
    ) -> Result<T, RecordError> {
        let (own, shared) = (self.searches.clone(), self.bulk.clone());
        let place = async move {
            tokio::select! {
                biased;
                place = own.acquire_owned() => place,
                place = shared.acquire_owned() => place,
            }
        };
        self.read_placed(name, place, read).await
    }

    /// Reads the record on the shared readers once `place` is given, its
    /// wait for it timed as a wait for a reader.
    async fn read_placed<T: Send + 'static>(
        &self,
        name: &'static str,
        place: impl std::future::Future<Output = Result<tokio::sync::OwnedSemaphorePermit, tokio::sync::AcquireError>>,
        read: impl FnOnce(&SqliteStore) -> Result<T, pill_record::StoreError> + Send + 'static,
    ) -> Result<T, RecordError> {
        let how = self.reading(ReadOf::Named(name), Pool::Shared);
        let _held = OpHeld(how.op.clone());
        let place = place.await.map_err(|_| RecordError::Stopped)?;
        // Given back once the read is done, or skipped: not when its caller
        // stops waiting, while the reader still runs it.
        let read = move |store: &SqliteStore| {
            let _place = place;
            read(store)
        };
        read_on(&self.reads, &self.read_depth, how, read).await
    }

    /// How a read made now is timed and named.
    fn reading(&self, of: ReadOf, pool: Pool) -> HowRead {
        HowRead { of, pool, queued: Instant::now(), op: current_timing().map(|timing| StoreOp::new(timing, OpKind::Read)), snapshots: self.snapshots.clone(), slow_fast_reads: self.slow_fast_reads.clone() }
    }

    /// Reads the record on the shared queue as [`Record::read`] does, for a
    /// read that may be left undone: one that waits at most `wait` for a
    /// reader to take it. Once a reader has begun it, it is waited for to
    /// its end, however long it runs (never cut off part way); one no reader
    /// took in time is let go, and a reader that comes to it later skips it.
    /// With every shared reader busy and as many reads again waiting
    /// (`read_queue_depth() >= readers()`), it is not queued at all
    /// ([`WithinWait::BackedUp`], answered at once); queued and not taken
    /// within `wait`, [`WithinWait::TimedOut`]. `wait` bounds the wait for
    /// a reader alone, never the read once begun. Readers free, it is read
    /// as `read` would read it ([`WithinWait::Read`]).
    #[track_caller]
    pub fn read_within_wait<T: Send + 'static>(
        &self,
        wait: Duration,
        read: impl FnOnce(&SqliteStore) -> Result<T, pill_record::StoreError> + Send + 'static,
    ) -> impl std::future::Future<Output = Result<WithinWait<T>, RecordError>> + Send + '_ {
        let of = ReadOf::At(std::panic::Location::caller());
        self.read_waiting(of, wait, read)
    }

    async fn read_waiting<T: Send + 'static>(
        &self,
        of: ReadOf,
        wait: Duration,
        read: impl FnOnce(&SqliteStore) -> Result<T, pill_record::StoreError> + Send + 'static,
    ) -> Result<WithinWait<T>, RecordError> {
        if self.read_queue_depth() >= self.readers {
            return Ok(WithinWait::BackedUp);
        }
        let (started_tx, mut started) = oneshot::channel();
        let (done, _held) = queue_read(&self.reads, &self.read_depth, self.reading(of, Pool::Shared), read, Some(started_tx))?;
        let begun = match tokio::time::timeout(wait, &mut started).await {
            Ok(Ok(())) => true,
            // The reader dropped it unbegun: the record is stopping.
            Ok(Err(_)) => return Err(RecordError::Stopped),
            // Not taken in time: closed first, so a reader that takes it
            // from here on skips it; one that took it just now said so.
            Err(_) => {
                started.close();
                started.try_recv().is_ok()
            }
        };
        if !begun {
            return Ok(WithinWait::TimedOut);
        }
        done.await.map_err(|_| RecordError::Stopped)?.map(WithinWait::Read).map_err(RecordError::Store)
    }

    /// Reads the record as [`Record::read`] does, on readers of its own
    /// ([`FAST_READERS`]) that no other read waits for: for short reads that
    /// must not wait behind the long reads of the shared queue. That is a
    /// look-up of rows by their keys (a node's, a device's, a thread's), an
    /// incremental delta whose revision gap is bounded (a client's catch-up
    /// a few revisions behind), a small config table (accounts, models), or
    /// a turn's bounded context (`runner::context::ready_bounded`: by key,
    /// its own project's rows and wiki index by their index, config tables;
    /// the owner's contact by its index; never a cross-project or
    /// every-wiki read, nor every contact), the rest of a turn's start and
    /// the runner's and tools' other bounded reads (a tool call's caller,
    /// whether it may call and what its thread's list is held to, a
    /// board's reader, one board thread's bounded unfiltered page or a
    /// small unfiltered batch of threads, a wiki page by its slug but for a
    /// group's conversation), the parity reads' bounded paths
    /// (`reads::held_from_thread`; `reply.formats`, `page.read`,
    /// `device.pairing_requests`, `job.find_verified`, `job.output` and
    /// `record.rows` of one item or job read through the caller's sight of
    /// only the threads they name), as [`FAST_READERS`] lists them. Never an
    /// unbounded scan (events since revision zero, every row of a large
    /// kind, a search): a long read here holds up every short one.
    ///
    /// A read that waited or ran [`SLOW_FAST_READ_MS`] or more is said in
    /// one line naming where it was called from ([`slow_fast_read`]), and
    /// counted ([`Record::slow_fast_read_count`]), so a read that drifts
    /// past what these readers are for is caught.
    #[track_caller]
    pub fn read_fast<T: Send + 'static>(
        &self,
        read: impl FnOnce(&SqliteStore) -> Result<T, pill_record::StoreError> + Send + 'static,
    ) -> impl std::future::Future<Output = Result<T, RecordError>> + Send + '_ {
        let caller = fast_read_caller();
        async move { read_on(&self.fast_reads, &self.fast_read_depth, self.reading(ReadOf::At(caller), Pool::Fast), read).await }
    }

    /// [`Record::read_fast`] for a caller that cannot wait as a task does
    /// (it sends in order, under a lock): its thread waits for the answer
    /// itself, at most [`READ_NOW_MOST`], and one not had by then is an
    /// error, as is one that failed. For a point look-up alone, on a path
    /// few calls take. The readers run on threads of their own, so a caller
    /// on the runtime's only thread is answered too.
    #[track_caller]
    pub fn read_now<T: Send + 'static>(&self, read: impl FnOnce(&SqliteStore) -> Result<T, pill_record::StoreError> + Send + 'static) -> Result<T, RecordError> {
        let how = self.reading(ReadOf::At(fast_read_caller()), Pool::Fast);
        let (tell, told) = std_mpsc::sync_channel(1);
        let read = move |store: &SqliteStore| {
            let _ = tell.send(read(store).map_err(|err| err.to_string()));
            Ok(())
        };
        // Held to the end: a reader that comes to it after that skips it.
        let _asked = queue_read(&self.fast_reads, &self.fast_read_depth, how, read, None)?;
        match told.recv_timeout(READ_NOW_MOST) {
            Ok(read) => read.map_err(RecordError::Store),
            Err(std_mpsc::RecvTimeoutError::Timeout) => Err(RecordError::Store("the record was not read in time".into())),
            Err(std_mpsc::RecvTimeoutError::Disconnected) => Err(RecordError::Stopped),
        }
    }

    /// Runs the record's tick now, at the clock's time. Never on a copy a
    /// hub move left behind: the hub that moved owns its time (its slots,
    /// leases, holds and wakes), and nothing is acted on here again.
    pub fn tick(&self) {
        if self.frozen.load(std::sync::atomic::Ordering::SeqCst) || self.is_demoted() {
            return;
        }
        let _ = self.tx.send(Job::Tick);
    }

    /// The workspace revision after the last commit.
    pub fn revision(&self) -> Revision {
        *self.revision.borrow()
    }

    /// Changes each time the revision does, and with it still on every
    /// [`QUIET_TICKS`]th tick: a follower that also waits on what is not in
    /// the record (a time come, a node connected, a read that failed) looks
    /// again within that. Every commit of a command tells too, whether or not
    /// the revision moved: a row put with no event leaves it as it was, so
    /// an equal revision never says that nothing was written.
    pub fn follow(&self) -> watch::Receiver<Revision> {
        self.revision.clone()
    }

    /// How far `project`'s board has moved since the record was opened: a
    /// number that changes (never back to one it was) each time a commit
    /// changes what a read of that board may answer (a post, an edit, a
    /// label, a task's state, a schedule, a grant), and only then, as far
    /// as the events say. A board event that names no project moves every
    /// project's. Kept in memory by the writer as it commits, before the
    /// commit's callers are answered: never read from the store. A waiter
    /// takes it before it reads, and reads again only once it has changed
    /// ([`Record::follow_board`]).
    pub fn board_gen(&self, project: &ProjectId) -> u64 {
        let gens = self.board_gens.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        gens.by_project.get(project).copied().unwrap_or(0).wrapping_add(gens.global)
    }

    /// Changes each time some project's board generation does
    /// ([`Record::board_gen`]), and on no other commit: a board's long poll
    /// waits on it, not on every revision of the workspace.
    pub fn follow_board(&self) -> watch::Receiver<u64> {
        self.board_notify.clone()
    }

    /// How many short reads ([`Record::read_fast`]) waited or ran
    /// [`SLOW_FAST_READ_MS`] or more ([`slow_fast_read`]) since the record
    /// was opened: one that drifted past what the fast readers are for.
    pub fn slow_fast_read_count(&self) -> u64 {
        self.slow_fast_reads.load(Ordering::Relaxed)
    }
}

/// How a read is timed and named: what it is, on which readers, since when
/// it waits for one, and the call it is for, when one makes it.
struct HowRead {
    of: ReadOf,
    pool: Pool,
    queued: Instant,
    op: Option<Arc<StoreOp>>,
    snapshots: Snapshots,
    /// Counts the short reads said to be slow
    /// ([`Record::slow_fast_read_count`]).
    slow_fast_reads: Arc<AtomicU64>,
}

/// Hands `read` to the readers that wait on `reads`, and waits for it.
async fn read_on<T: Send + 'static>(
    reads: &std_mpsc::Sender<Reading>,
    read_depth: &Arc<AtomicUsize>,
    how: HowRead,
    read: impl FnOnce(&SqliteStore) -> Result<T, pill_record::StoreError> + Send + 'static,
) -> Result<T, RecordError> {
    let (wait, _held) = queue_read(reads, read_depth, how, read, None)?;
    wait.await.map_err(|_| RecordError::Stopped)?.map_err(RecordError::Store)
}

/// What a read handed to the readers sends back, once it has run.
type ReadDone<T> = oneshot::Receiver<Result<T, String>>;

/// Hands `read` to the readers that wait on `reads`: what it sends back,
/// and the call's hold on it. With `started`, a reader that takes it says
/// so before it runs it, and skips it when nobody can be told any more (the
/// caller let it go before a reader was free: [`Record::read_within_wait`]).
fn queue_read<T: Send + 'static>(
    reads: &std_mpsc::Sender<Reading>,
    read_depth: &Arc<AtomicUsize>,
    how: HowRead,
    read: impl FnOnce(&SqliteStore) -> Result<T, pill_record::StoreError> + Send + 'static,
    started: Option<oneshot::Sender<()>>,
) -> Result<(ReadDone<T>, OpHeld), RecordError> {
    let (done, wait) = oneshot::channel();
    // Timed for the tool call that reads, when one does: how long it
    // waited for a reader, and how long the read took.
    let HowRead { of, pool, queued, op, snapshots, slow_fast_reads } = how;
    let held = OpHeld(op.clone());
    let depth = Depth::enter(read_depth);
    let job: Reading = Box::new(move |store| {
        drop(depth);
        // Nobody waits for it any more (its call stopped, or was late):
        // the reader goes to the next read instead.
        if done.is_closed() {
            return;
        }
        // Its caller stopped waiting for a reader: never begun. Once this
        // is said, the caller waits for the read to its end.
        if let Some(started) = started {
            if started.send(()).is_err() {
                return;
            }
        }
        let began = Instant::now();
        if let Some(op) = &op {
            op.begin(began);
        }
        let waited = began.saturating_duration_since(queued);
        let held = snapshots.hold(of, pool, waited, began);
        let read = read(store).map_err(|err| err.to_string());
        drop(held);
        let took = began.elapsed();
        if let Some(op) = &op {
            op.finish(took);
        }
        say(match (pool, of) {
            (Pool::Fast, ReadOf::At(caller)) => {
                let line = slow_fast_read(waited, took, caller);
                if line.is_some() {
                    slow_fast_reads.fetch_add(1, Ordering::Relaxed);
                }
                line
            }
            _ => slow_shared_read(waited, took, of),
        });
        let _ = done.send(read);
    });
    reads.send(job).map_err(|_| RecordError::Stopped)?;
    Ok((wait, held))
}

/// Opens `count` connections that read the record at `path`, each on a
/// thread of its own named `name` and its number, all taking from one
/// queue: the sender of that queue. The threads are added to `threads`.
fn spawn_readers(
    path: &Path,
    count: usize,
    name: &str,
    registry_nudge_ms: pill_proto::Millis,
    threads: &mut Vec<std::thread::JoinHandle<()>>,
) -> Result<std_mpsc::Sender<Reading>, RecordError> {
    let (reads, waiting) = std_mpsc::channel::<Reading>();
    let waiting = Arc::new(Mutex::new(waiting));
    for n in 0..count {
        let store = SqliteStore::open_reader(path)
            .map_err(|err| RecordError::Open(format!("{}: {err}", path.display())))?
            .with_registry_nudge_ms(registry_nudge_ms);
        let waiting = waiting.clone();
        let reader = std::thread::Builder::new()
            .name(format!("{name}-{n}"))
            .spawn(move || loop {
                // One reader waits at a time; the lock is let go before
                // the read is done.
                let next = match waiting.lock() {
                    Ok(waiting) => waiting.recv(),
                    Err(_) => return,
                };
                let Ok(read) = next else { return };
                // Inside one read, so every row is of the same revision.
                // A read that could not begin drops its answer, and its
                // caller is told the read failed.
                let _ = store.snapshot(read);
            })
            .map_err(|err| RecordError::Open(format!("the record's reader: {err}")))?;
        threads.push(reader);
    }
    Ok(reads)
}

/// What runs beside the writer for it: the log's keeper, and whoever
/// prepares check-ins.
struct Beside {
    keeper: Option<LogKeeper>,
    snapshots: Snapshots,
    check_ins: CheckInsWanted,
}

/// The projects whose check-ins the ticks want prepared, sent to whoever
/// prepares them ([`prepare_check_ins`]). A tick asks again for one that is
/// long in coming; one asked for and not yet back is not asked for twice, so
/// a slow one never has more of its own waiting behind it, ahead of every
/// other project's. The writer's alone: it asks, and hears what came.
struct CheckInsWanted {
    to: std_mpsc::Sender<pill_proto::ProjectId>,
    /// Those sent, until what came of each is back ([`Job::Prepared`]).
    out: std::cell::RefCell<std::collections::HashSet<pill_proto::ProjectId>>,
}

impl CheckInsWanted {
    fn new(to: std_mpsc::Sender<pill_proto::ProjectId>) -> CheckInsWanted {
        CheckInsWanted { to, out: Default::default() }
    }

    fn ask(&self, project: pill_proto::ProjectId) {
        let mut out = self.out.borrow_mut();
        // Nobody left to prepare it: not kept as if somebody were.
        if !out.contains(&project) && self.to.send(project.clone()).is_ok() {
            out.insert(project);
        }
    }

    /// What came of `project`'s is back, a check-in or none.
    fn back(&self, project: &pill_proto::ProjectId) {
        self.out.borrow_mut().remove(project);
    }
}

impl Beside {
    fn start(path: &Path, keeping: LogKeeping, snapshots: Snapshots, wanted: std_mpsc::Sender<pill_proto::ProjectId>) -> Beside {
        let (held, said) = (snapshots.clone(), Mutex::new(None));
        let keeper = LogKeeper::start(path, keeping, move |pass| {
            let now = Instant::now();
            let mut said = said.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            say(log_pass_line(pass, held.oldest(now), &mut said, now));
        });
        // Without it the log grows, but the record works: said, never fatal.
        let keeper = keeper.map_err(|err| eprintln!("pill-hub: the record's log is not kept small: {err}")).ok();
        Beside { keeper, snapshots, check_ins: CheckInsWanted::new(wanted) }
    }

    /// Asks for a pass over the log when it is past its size, and waits for
    /// nothing.
    fn tidy(&self, store: &SqliteStore) {
        if let Some(keeper) = &self.keeper {
            keeper.look(store);
        }
    }
}

/// Counts the periodic check-ins the ticks want (`wanted`), one at a time,
/// on a reader and a thread of their own: a digest that takes seconds holds
/// up neither a commit nor any other read. Each goes back to the writer
/// ([`Job::Prepared`]), whose next tick weighs it again and opens it. Every
/// one asked for is answered, one whose count panicked too: nobody else
/// counts them. Answers the thread it runs on.
fn prepare_check_ins(
    path: &Path,
    wanted: std_mpsc::Receiver<pill_proto::ProjectId>,
    tx: std::sync::Weak<std_mpsc::Sender<Job>>,
    clock: Arc<dyn Clock>,
    snapshots: Snapshots,
    registry_nudge_ms: pill_proto::Millis,
) -> Result<std::thread::JoinHandle<()>, RecordError> {
    let path = path.to_path_buf();
    let open = move || {
        SqliteStore::open_reader(&path)
            .map_err(|err| RecordError::Open(format!("{}: {err}", path.display())))
            .map(|store| store.with_registry_nudge_ms(registry_nudge_ms))
    };
    let mut store = open()?;
    std::thread::Builder::new()
        .name("pill-record-check-in".into())
        .spawn(move || {
            while let Ok(project) = wanted.recv() {
                let began = Instant::now();
                let of = ReadOf::Named("check_in.prepare");
                let held = snapshots.hold(of, Pool::CheckIn, Duration::ZERO, began);
                let prepared = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| store.prepare_check_in(&project, clock.now())));
                drop(held);
                say(slow_job("check_in.prepare", began.elapsed(), &format!("project={project}")));
                let prepared = match prepared {
                    Ok(Ok(prepared)) => prepared,
                    Ok(Err(err)) => {
                        eprintln!("pill-hub: the check-in of {project} was not prepared: {err}");
                        None
                    }
                    Err(_) => {
                        eprintln!("pill-hub: the check-in of {project} was not prepared: its count panicked");
                        // The read it was in is open still: a reader anew.
                        match open() {
                            Ok(anew) => store = anew,
                            Err(err) => eprintln!("pill-hub: the check-ins' reader was not opened again: {err}"),
                        }
                        None
                    }
                };
                // The record's last handle gone: nobody opens it.
                let Some(tx) = tx.upgrade() else { return };
                if tx.send(Job::Prepared(project, prepared.map(Box::new))).is_err() {
                    return;
                }
            }
        })
        .map_err(|err| RecordError::Open(format!("the check-ins' reader: {err}")))
}

/// How long a writer's job, or a wait for one, may take before the hub
/// says so (`pill-hub: slow ...`).
const SLOW_MS: u128 = 200;

/// How many batches of members' commands (and of those a person waits on,
/// [`is_member_priority`]) in a row the writer takes while other work
/// waits, before it takes one job of that work: a member's command goes
/// first, and the hub's own never starves behind a stream of them.
const MEMBER_RUN: usize = 4;

/// How many jobs the writer takes off its channel at once before it picks
/// what runs next: enough that a member's command sent behind a burst is
/// seen, never an unbounded drain under a flood.
const DRAIN_AT_MOST: usize = 4 * TOGETHER;

/// Whether a command is a member's own, as a slow batch counts them
/// ([`slow_apply`]).
fn by_member(command: &Envelope) -> bool {
    matches!(command.actor, Actor::Member { .. })
}

/// Whether a command is taken ahead of the hub's, agents' and routines'
/// writes, ticks and index upkeep: a member's own, or one of the hub's a
/// person waits on. Those are a turn wanted for a person, and what is sent
/// with `priority` ([`Record::hub_priority`]).
fn is_member_priority(command: &Envelope, priority: bool) -> bool {
    priority || by_member(command) || matches!(command.command, Command::HubTurnWanted(pill_proto::command::TurnWanted { person_waiting: true, .. }))
}

/// A command as the writer takes it: the command, who waits for its
/// result, and how it waited.
type Taken = (Box<Envelope>, Reply, Queued);

/// What the writer runs next ([`WriteQueue::next`]).
enum Next {
    /// Commands applied under one commit: all of the members' lane
    /// ([`is_member_priority`]) or none.
    Apply(Vec<Taken>),
    /// A tick, an index write or a barrier, alone.
    Other(Job),
}

/// The writer's jobs as it takes them: a member's command, or one a person
/// waits on ([`is_member_priority`]), ahead of the rest, each in the order
/// sent. A barrier is a fence: what was sent before it is done before it is
/// answered, and nothing sent after it (a member's command included) runs
/// before it.
#[derive(Default)]
struct WriteQueue {
    /// Members' commands, and those a person waits on, sent before the
    /// first waiting barrier.
    member: std::collections::VecDeque<Job>,
    /// Everything else sent before it.
    rest: std::collections::VecDeque<Job>,
    /// The first waiting barrier and all sent after it, in order.
    fenced: std::collections::VecDeque<Job>,
    /// Members' batches taken in a row while `rest` waited.
    member_run: usize,
}

impl WriteQueue {
    fn is_empty(&self) -> bool {
        self.member.is_empty() && self.rest.is_empty() && self.fenced.is_empty()
    }

    fn push(&mut self, job: Job) {
        if !self.fenced.is_empty() || matches!(job, Job::Barrier(_)) {
            self.fenced.push_back(job);
        } else {
            self.sort(job);
        }
    }

    /// A job before any waiting barrier, to its lane. A tick behind
    /// another still waiting is dropped: the one waiting does all a tick
    /// does, and ticks sent each second never pile up behind members.
    fn sort(&mut self, job: Job) {
        if matches!(&job, Job::Apply(command, _, _, priority) if is_member_priority(command, *priority)) {
            self.member.push_back(job);
        } else if !(matches!(job, Job::Tick) && matches!(self.rest.back(), Some(Job::Tick))) {
            self.rest.push_back(job);
        }
    }

    /// What runs next, None when nothing waits.
    fn next(&mut self) -> Option<Next> {
        if self.member.is_empty() && self.rest.is_empty() {
            // Everything before the fence is done: the barrier is answered,
            // and what was sent after it is sorted up to the next one.
            let barrier = self.fenced.pop_front()?;
            // Sorted straight to their lanes: `push` would put each back
            // behind the fence while anything is left in it.
            while let Some(job) = self.fenced.pop_front() {
                if matches!(job, Job::Barrier(_)) {
                    self.fenced.push_front(job);
                    break;
                }
                self.sort(job);
            }
            self.member_run = 0;
            return Some(Next::Other(barrier));
        }
        let member_first = !self.member.is_empty() && (self.rest.is_empty() || self.member_run < MEMBER_RUN);
        let from = if member_first {
            if self.rest.is_empty() {
                self.member_run = 0;
            } else {
                self.member_run += 1;
            }
            &mut self.member
        } else {
            self.member_run = 0;
            &mut self.rest
        };
        let mut batch = Vec::new();
        while batch.len() < TOGETHER {
            match from.pop_front() {
                Some(Job::Apply(command, done, queued, _)) => batch.push((command, done, queued)),
                Some(other) if batch.is_empty() => return Some(Next::Other(other)),
                // A tick or an index write after the commands: its turn
                // is after them, as it was sent.
                Some(other) => {
                    from.push_front(other);
                    break;
                }
                None => break,
            }
        }
        Some(Next::Apply(batch))
    }
}

/// A batch's line when it waited or ran long: how many commands, how many
/// skipped as their calls were given up while they waited (`given_up`),
/// how many a member's, the longest wait, the run, what kinds they were (each
/// command's name, counted) and where its run went (`phases=[...]`, each
/// phase's name and milliseconds, and its slowest command's name). Never
/// what they carry. Nothing is formatted for a quick one.
fn slow_apply(commands: &[Envelope], given_up: usize, wait: Duration, run: Duration, timing: &ApplyTiming) -> Option<String> {
    let (wait_ms, run_ms) = (wait.as_millis(), run.as_millis());
    if wait_ms < SLOW_MS && run_ms < SLOW_MS {
        return None;
    }
    let mut kinds: Vec<(&'static str, usize)> = Vec::new();
    for command in commands {
        let name = command.command.name();
        match kinds.iter_mut().find(|(kind, _)| *kind == name) {
            Some((_, n)) => *n += 1,
            None => kinds.push((name, 1)),
        }
    }
    kinds.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    let shown: Vec<String> = kinds.iter().take(8).map(|(kind, n)| format!("{kind}x{n}")).collect();
    let more = if kinds.len() > 8 { format!(" +{} more", kinds.len() - 8) } else { String::new() };
    let members = commands.iter().filter(|command| by_member(command)).count();
    Some(format!(
        "pill-hub: slow apply: count={} given_up={given_up} member_count={members} wait_ms={wait_ms} run_ms={run_ms} commands=[{}{more}] phases=[{}]",
        commands.len(),
        shown.join(","),
        timing.format_phases()
    ))
}

/// Where [`Record::read_fast`] was called from: its own caller's file and
/// line, `#[track_caller]` carrying it through both. Noted for the tests.
#[track_caller]
fn fast_read_caller() -> &'static std::panic::Location<'static> {
    let caller = std::panic::Location::caller();
    #[cfg(test)]
    LAST_FAST_CALLER.with(|last| last.set(Some(caller)));
    caller
}

#[cfg(test)]
thread_local! {
    /// The last caller [`fast_read_caller`] took on this thread.
    static LAST_FAST_CALLER: std::cell::Cell<Option<&'static std::panic::Location<'static>>> = const { std::cell::Cell::new(None) };
}

/// A short read ([`Record::read_fast`]) waits or runs this long, in
/// milliseconds, or longer, only when it is not what its readers are for.
const SLOW_FAST_READ_MS: u128 = 50;

/// The longest [`Record::read_now`] holds up the thread that asks.
const READ_NOW_MOST: Duration = Duration::from_millis(250);

/// A short read's line when it waited for a reader or ran
/// [`SLOW_FAST_READ_MS`] or more: how long each, and where it was called
/// from (its file and line). Never what it read. Nothing is formatted for a
/// quick one.
fn slow_fast_read(wait: Duration, run: Duration, caller: &std::panic::Location<'_>) -> Option<String> {
    let (wait_ms, run_ms) = (wait.as_millis(), run.as_millis());
    (wait_ms >= SLOW_FAST_READ_MS || run_ms >= SLOW_FAST_READ_MS).then(|| format!("pill-hub: slow fast read: wait_ms={wait_ms} run_ms={run_ms} caller={}:{}", caller.file(), caller.line()))
}

/// A tick's line when it ran long: its run, how many events it appended,
/// and where its run went (`phases=[...]`, each phase's name and
/// milliseconds). Nothing is formatted for a quick one.
fn slow_tick(run: Duration, events: usize, timing: &TickTiming) -> Option<String> {
    let run_ms = run.as_millis();
    (run_ms >= SLOW_MS).then(|| format!("pill-hub: slow tick: run_ms={run_ms} events={events} phases=[{}]", timing.format_phases()))
}

/// A line for one of the writer's own jobs (`what`) that ran long, with
/// what it says of itself; None when it was quick.
fn slow_job(what: &str, run: Duration, detail: &str) -> Option<String> {
    let run_ms = run.as_millis();
    (run_ms >= SLOW_MS).then(|| {
        let detail = if detail.is_empty() { String::new() } else { format!(" {detail}") };
        format!("pill-hub: slow {what}: run_ms={run_ms}{detail}")
    })
}

fn say(line: Option<String>) {
    if let Some(line) = line {
        eprintln!("{line}");
    }
}

/// How many ticks in a row may leave the revision as it was before those
/// who follow it are told all the same ([`Record::follow`]): five seconds at
/// the hub's tick. Told on every tick, each of them read the record again
/// every second of an idle hub.
const QUIET_TICKS: u32 = 5;

/// Tells the followers of `revision` it is `now` after a tick: at once
/// where it moved, else on the [`QUIET_TICKS`]th tick since they were last
/// told. `quiet` counts the ticks between.
fn tell_after_tick(revision: &watch::Sender<Revision>, now: Revision, quiet: &mut u32) {
    revision.send_if_modified(|at| {
        *quiet += 1;
        let tell = *at != now || *quiet >= QUIET_TICKS;
        *at = now;
        if tell {
            *quiet = 0;
        }
        tell
    });
}

/// How often the record's tick prunes what retention lets go.
const PRUNE_EVERY_MS: i64 = 60 * 60 * 1000;

#[allow(clippy::too_many_arguments)]
fn run(
    mut store: SqliteStore,
    rx: std_mpsc::Receiver<Job>,
    clock: Arc<dyn Clock>,
    events: mpsc::UnboundedSender<Msg>,
    listeners: Listeners,
    runner_health: RunnerHealthSlot,
    revision: watch::Sender<Revision>,
    boards: BoardMoves,
    frozen: Arc<std::sync::atomic::AtomicBool>,
    demoted: Arc<std::sync::atomic::AtomicBool>,
    beside: &Beside,
) {
    let tell = |appended: Vec<Event>| {
        if !appended.is_empty() {
            for listen in listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter() {
                listen(&appended);
            }
            // Noted before it is sent, so the runner never takes in a batch
            // the watch has not heard of.
            if let (Some(health), Some(rev)) = (runner_health.get(), appended.iter().map(|event| event.rev).max()) {
                health.note_events_enqueued(rev);
            }
            let _ = events.send(Msg::Events(appended));
        }
    };
    // Keeps the log beside the record's file from growing without end,
    // beside this thread: no commit waits for a reader to let the log go.
    let tidy = |store: &SqliteStore| beside.tidy(store);
    // Retention: old command results (kept for retries) are pruned on the
    // tick, once an hour and a bounded number at a time, so the record does
    // not grow without end (see `pill_record::Retention`). A backlog larger
    // than one chunk is worked through a chunk a tick until it is gone.
    let retention = pill_record::Retention::default();
    let mut pruned_at: Option<i64> = None;
    let mut quiet_ticks = 0;
    // A member's command goes ahead of the rest ([`WriteQueue`]).
    let mut queue = WriteQueue::default();
    let mut open = true;
    loop {
        if queue.is_empty() {
            if !open {
                return;
            }
            match rx.recv() {
                Ok(job) => queue.push(job),
                Err(_) => return,
            }
        }
        // What else was sent meanwhile is sorted before the next is picked:
        // a member's command sent behind a burst of the hub's goes first.
        for _ in 0..DRAIN_AT_MOST {
            match rx.try_recv() {
                Ok(job) => queue.push(job),
                Err(std_mpsc::TryRecvError::Empty) => break,
                Err(std_mpsc::TryRecvError::Disconnected) => {
                    open = false;
                    break;
                }
            }
        }
        let Some(next) = queue.next() else { continue };
        match next {
            Next::Other(Job::Barrier(done)) => {
                let _ = done.send(());
            }
            Next::Other(Job::Apply(first, done, queued, _)) => {
                // Never picked alone; kept whole all the same.
                apply_batch(&mut store, vec![(first, done, queued)], &clock, &revision, &boards, &frozen, &demoted, &tell, &tidy);
            }
            Next::Apply(batch) => apply_batch(&mut store, batch, &clock, &revision, &boards, &frozen, &demoted, &tell, &tidy),
            // Frozen for a move's copy: dropped, its caller told it stopped.
            Next::Other(Job::Maintain(_)) if frozen.load(std::sync::atomic::Ordering::SeqCst) => {}
            Next::Other(Job::Maintain(write)) => {
                let began = Instant::now();
                write(&store);
                say(slow_job("maintain", began.elapsed(), ""));
            }
            // As a maintenance write: dropped while frozen.
            Next::Other(Job::RevGap(_)) if frozen.load(std::sync::atomic::Ordering::SeqCst) => {}
            Next::Other(Job::RevGap(gap)) => {
                let noted = store.record_rollback_rev_gap(&gap.rollback_id, gap.restored_rev, gap.floor_rev, gap.at).map_err(|err| err.to_string());
                // Before it is answered, so its caller reads it moved.
                revision.send_replace(store.revision());
                let _ = gap.done.send(noted);
            }
            // Opened by a tick of its own, as any tick runs: after what
            // waits already, never frozen or demoted.
            Next::Other(Job::Prepared(project, prepared)) => {
                beside.check_ins.back(&project);
                store.offer_check_in(project, prepared.map(|prepared| *prepared));
                queue.push(Job::Tick);
            }
            // A tick queued before a freeze waits for the thaw.
            Next::Other(Job::Tick) if frozen.load(std::sync::atomic::Ordering::SeqCst) => {}
            // One queued before this copy was demoted is dropped: the hub
            // that moved owns its time.
            Next::Other(Job::Tick) if demoted.load(std::sync::atomic::Ordering::SeqCst) => {}
            Next::Other(Job::Tick) => {
                let began = Instant::now();
                match store.tick_timed(clock.now()) {
                    Ok((appended, timing)) => {
                        tell_after_tick(&revision, store.revision(), &mut quiet_ticks);
                        boards.note(&appended);
                        let (took, events) = (began.elapsed(), appended.len());
                        tell(appended);
                        say(slow_tick(took, events, &timing));
                        for project in store.take_check_ins_wanted() {
                            beside.check_ins.ask(project);
                        }
                        for line in beside.snapshots.long(Instant::now()) {
                            say(Some(line));
                        }
                        let now = clock.now();
                        if pruned_at.is_none_or(|at| now - at >= PRUNE_EVERY_MS) {
                            pruned_at = Some(now);
                            let began = Instant::now();
                            match store.prune(&retention, now) {
                                Ok(pruned) if pruned.total() > 0 => {
                                    say(slow_job("prune", began.elapsed(), &format!("pruned={}", pruned.total())));
                                    eprintln!(
                                        "pill-hub: retention pruned {} command result(s), {} event(s), compacted {} older event(s) of rows still in the record and retired {} old job(s) and {} old run(s)",
                                        pruned.commands, pruned.events, pruned.compacted, pruned.retired_jobs, pruned.retired_runs
                                    );
                                    // A full chunk: more is waiting. The next
                                    // tick takes the next chunk, with the
                                    // commands that came between first.
                                    if pruned.full(retention.at_most) {
                                        pruned_at = None;
                                    }
                                }
                                Ok(_) => say(slow_job("prune", began.elapsed(), "pruned=0")),
                                Err(err) => eprintln!("pill-hub: the record's retention prune failed: {err}"),
                            }
                        }
                        tidy(&store);
                    }
                    Err(err) => eprintln!("pill-hub: the record's tick failed: {err}"),
                }
            }
        }
    }
}

/// Applies commands under one commit. While the record is frozen, only what
/// thaws it is taken; the rest are refused as frozen out.
#[allow(clippy::too_many_arguments)]
fn apply_batch(
    store: &mut SqliteStore,
    batch: Vec<Taken>,
    clock: &Arc<dyn Clock>,
    revision: &watch::Sender<Revision>,
    boards: &BoardMoves,
    frozen: &std::sync::atomic::AtomicBool,
    demoted: &std::sync::atomic::AtomicBool,
    tell: &dyn Fn(Vec<Event>),
    tidy: &dyn Fn(&SqliteStore),
) {
    let mut commands = Vec::with_capacity(batch.len());
    let mut waiting = Vec::with_capacity(batch.len());
    let mut ops = Vec::new();
    let began = Instant::now();
    let mut waited = Duration::ZERO;
    let mut given_up_count = 0usize;
    for (command, done, queued) in batch {
        let Queued { op, start, _depth: depth, at, cancelled } = queued;
        drop(depth);
        waited = waited.max(began.saturating_duration_since(at));
        if cancelled.as_ref().is_some_and(|given_up| *given_up.borrow()) {
            // Given up while it waited: never applied, nothing kept of it,
            // and no refusal of a freeze that came meanwhile.
            if let Some(op) = &op {
                op.begin(began);
                op.finish(Duration::ZERO);
            }
            given_up_count += 1;
            done.skipped();
        } else if frozen.load(std::sync::atomic::Ordering::SeqCst) && !thaws(&command.command) {
            if let Some(op) = &op {
                op.begin(began);
                op.finish(Duration::ZERO);
            }
            done.send(Err(frozen_out()));
        } else if start.as_ref().is_some_and(|start| !start.begin()) {
            // Its call's node gave it up while it waited here, and its task
            // was stopped (`Tools::cancel`): never applied, no event told,
            // nobody waits for its answer. Its wait was counted as its call
            // let go of it (`OpHeld`); given up here too, should that not
            // have come yet.
            if let Some(op) = &op {
                op.abandon();
            }
            given_up_count += 1;
            done.skipped();
        } else {
            // Begun: from here a cancel from its node lets it finish.
            if let Some(op) = &op {
                op.begin(began);
            }
            commands.push(*command);
            waiting.push(done);
            ops.extend(op);
        }
    }
    if commands.is_empty() {
        // Only given-up commands, after a long wait: said, so a stalled
        // writer that skipped them is seen too.
        if given_up_count > 0 {
            say(slow_apply(&commands, given_up_count, waited, Duration::ZERO, &ApplyTiming::default()));
        }
        return;
    }
    let now = clock.now();
    let (results, timing) = if commands.len() == 1 {
        let (result, timing) = store.apply_timed(&commands[0], now);
        (vec![result], timing)
    } else {
        store.apply_all_timed(&commands, now)
    };
    let _ = revision.send(store.revision());
    // A command applied before (given back again) moved its boards then.
    boards.note(results.iter().filter_map(|result| result.as_ref().ok()).filter(|applied| !applied.replayed).flat_map(|applied| applied.events.iter()));
    let took = began.elapsed();
    for op in &ops {
        op.finish(took);
    }
    for ((result, done), command) in results.into_iter().zip(waiting).zip(&commands) {
        // Demoted: set before anyone is answered, so no tick queued behind
        // the demotion runs.
        if result.is_ok() && matches!(command.command, Command::HubDemoted(_)) {
            demoted.store(true, std::sync::atomic::Ordering::SeqCst);
        }
        if let Ok(applied) = &result {
            // A command that was applied before told its events then.
            if !applied.replayed {
                tell(applied.events.clone());
            }
        }
        done.send(result);
    }
    // Said once its callers have their answers.
    say(slow_apply(&commands, given_up_count, waited, took, &timing));
    tidy(store);
}

/// Makes the workspace in an empty record: its owner and the built-in
/// roles. Returns the owner. Done before the hub starts, with nothing else
/// holding the record open.
pub fn init(path: &Path, workspace: &str, owner: &str, clock: &dyn Clock) -> Result<MemberId, RecordError> {
    init_with_timezone(path, workspace, owner, pill_proto::rows::UTC, clock)
}

/// [`init`] on a time zone of its own: a name the time zone database knows,
/// or `auto` (this machine's), as `pill-hub init` makes one. A zone it does
/// not know is refused before the record's file is made.
pub fn init_with_timezone(path: &Path, workspace: &str, owner: &str, timezone: &str, clock: &dyn Clock) -> Result<MemberId, RecordError> {
    check_timezone(timezone)?;
    let mut store = SqliteStore::open(path).map_err(|err| RecordError::Open(format!("{}: {err}", path.display())))?;
    store.init_with_timezone(workspace, owner, timezone, clock.now()).map_err(|err| RecordError::Store(err.to_string()))
}

/// Refuses a time zone no workspace can be on.
pub fn check_timezone(timezone: &str) -> Result<(), RecordError> {
    if pill_record::timezone_known(timezone) {
        return Ok(());
    }
    Err(RecordError::Store(format!("`{timezone}` is not a time zone the time zone database knows; use a name such as `Europe/Paris`, or `auto` for this machine's")))
}

/// Whether the record at `path` holds a workspace yet: only a look
/// ([`SqliteStore::holds_workspace`]), which changes nothing in the file and
/// takes no longer the more it holds. The record is opened whole, its schema
/// steps run and its shape checked, once: by [`Record::open`]. One written by
/// a newer build is refused here already.
pub fn is_made(path: &Path) -> Result<bool, RecordError> {
    SqliteStore::holds_workspace(path).map_err(|err| RecordError::Open(format!("{}: {err}", path.display())))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A record on disk with a task a worker holds on a one-minute lease:
    /// a tick past the minute lapses it (`item.lease_lapsed`). Returns the
    /// record, its clock, its owner and the task.
    async fn leased(name: &str) -> (Record, Arc<crate::clock::ManualClock>, Actor, String, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("pill-hub-record-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::clock::ManualClock::at(1_800_000_000_000));
        let path = dir.join("record.db");
        let owner = init(&path, "A workspace", "Its owner", clock.as_ref()).unwrap();
        let record = open_at(&dir, &path, clock.clone());
        let me = Actor::Member { member: owner };
        let n = std::sync::atomic::AtomicU32::new(0);
        let send = |actor: Actor, name: &str, args: serde_json::Value| {
            let command: Command = serde_json::from_value(serde_json::json!({ "name": name, "args": args })).unwrap();
            let id = format!("c{}", n.fetch_add(1, Ordering::Relaxed));
            let record = record.clone();
            async move { record.apply(Envelope::new(id, actor, command)).await.unwrap() }
        };
        let made = |applied: Applied| match applied.output {
            pill_proto::Output::Created { row } => row.id,
            other => panic!("{other:?}"),
        };
        let project = made(send(me.clone(), "project.create", serde_json::json!({ "name": "Ops" })).await);
        let outcome = made(send(me.clone(), "outcome.create", serde_json::json!({ "project": project, "title": "Keys" })).await);
        let hive = made(send(me.clone(), "thread.create", serde_json::json!({ "project": project, "title": "Hive" })).await);
        let workhorse = record
            .read(|s| s.all::<pill_proto::Role>())
            .await
            .unwrap()
            .into_iter()
            .find(|r| r.project_role == Some(pill_proto::ProjectRole::Workhorse) && r.scope == pill_proto::Scope::Project { project: project.parse().unwrap() })
            .unwrap()
            .id;
        let hive_actor = Actor::Thread { thread: hive.parse().unwrap() };
        let worker = made(send(hive_actor, "thread.create", serde_json::json!({ "project": project, "title": "Worker", "role": workhorse })).await);
        let filed = send(me.clone(), "item.file", serde_json::json!({ "outcome": outcome, "title": "Rotate the keys", "holder": { "kind": "agent" } })).await;
        let task = match filed.output {
            pill_proto::Output::Filed { item, .. } => item.to_string(),
            other => panic!("{other:?}"),
        };
        send(Actor::Thread { thread: worker.parse().unwrap() }, "item.claim", serde_json::json!({ "item": task, "thread": worker, "lease": 60_000 })).await;
        (record, clock, me, task, dir)
    }

    fn open_at(dir: &std::path::Path, path: &std::path::Path, clock: Arc<crate::clock::ManualClock>) -> Record {
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let grouping = crate::transcripts::Grouping { every: Duration::from_millis(5), most: 1_000, backlog: 10_000 };
        let transcripts = crate::transcripts::Transcripts::open(&dir.join("transcripts.db"), grouping, crate::outbox::Outbox::with_bound(64), tx.clone()).unwrap();
        Record::open(path, transcripts.said().unwrap(), clock, tx, false, pill_proto::DEFAULT_REGISTRY_NUDGE_MS, pill_record::DEFAULT_BOARD_SWEEP_MS).unwrap()
    }

    /// A record another handle still holds is not closed: that fails at
    /// once, where waiting for its writer would never end. The handle left,
    /// now the last, closes it.
    #[tokio::test]
    async fn closing_a_record_another_handle_holds_fails_at_once() {
        let dir = std::env::temp_dir().join(format!("pill-hub-record-close-held-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::clock::ManualClock::at(1_800_000_000_000));
        let path = dir.join("record.db");
        init(&path, "A workspace", "Its owner", clock.as_ref()).unwrap();
        let record = open_at(&dir, &path, clock);
        let holders = record.holders();
        let held = record.clone();
        let refused = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| record.close())).unwrap_err();
        let why = refused.downcast_ref::<String>().unwrap();
        assert!(why.contains("another handle still holds this record"), "{why}");
        held.close();
        assert_eq!(holders(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    async fn claimed(record: &Record, task: &str) -> bool {
        let id = task.to_owned();
        record.read(move |s| s.find::<pill_proto::Item>(&id)).await.unwrap().unwrap().claim.is_some()
    }

    async fn demote(record: &Record, me: &Actor) {
        let start: Command = serde_json::from_value(serde_json::json!({ "name": "workspace.move_hub", "args": { "dest": { "kind": "new", "mode": "standalone" }, "digest": format!("sha256:{}", "ab".repeat(32)) } })).unwrap();
        record.apply(Envelope::new("move".to_string(), me.clone(), start)).await.unwrap();
        let demoted = Command::HubDemoted(pill_proto::command::HubDemoted { to: "a new machine".into(), export_id: "e1".into() });
        record.hub("demoted:e1", demoted).await.unwrap();
    }

    /// TEAR-W8-FU1 §3.1: a tick queued behind `hub.demoted` (sent to the
    /// writer before the demotion's caller heard back) is dropped by the
    /// writer, and `Record::tick` queues none: a demoted copy acts on no
    /// lease, hold or wake. A live copy's tick lapses the same lease.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_demoted_copy_never_ticks_not_even_a_tick_queued_behind_its_demotion() {
        // A live copy: the tick past the lease lapses it.
        let (live, clock, _, task, dir) = leased("tick-live").await;
        clock.advance(2 * 60_000);
        live.tick();
        live.barrier().await;
        assert!(!claimed(&live, &task).await, "a live copy's tick lapses the lease");
        let _ = std::fs::remove_dir_all(&dir);

        let (left, clock, me, task, dir) = leased("tick-demoted").await;
        clock.advance(2 * 60_000);
        demote(&left, &me).await;
        assert!(left.is_demoted() && !left.thawed().await);
        // As a tick sent just behind the demotion: straight to the writer.
        left.tx.send(Job::Tick).unwrap();
        left.tick();
        left.barrier().await;
        assert!(claimed(&left, &task).await, "no tick ran on the demoted copy");
        drop(left);

        // Opened again from disk: demoted from the start.
        let path = dir.join("record.db");
        let again = open_at(&dir, &path, clock.clone());
        assert!(again.is_demoted(), "a record demoted on disk opens demoted");
        assert!(!again.thawed().await, "nothing waiting on a thaw is for it");
        again.tick();
        again.barrier().await;
        assert!(claimed(&again, &task).await);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A call's reads made at once (as `recall_search` joins them) keep it
    /// in the record until the last is done: one read done while another
    /// still waits never puts the call back in the hub's own work, and
    /// their waits and reads are each summed.
    #[test]
    fn concurrent_reads_keep_the_call_in_the_record_until_the_last_is_done() {
        let began = Instant::now();
        let timing = Arc::new(CallTiming::started_at(began));
        timing.admitted(Duration::from_millis(5), 1);
        assert_eq!(timing.phase(), CallPhase::Handler);
        let ms = Duration::from_millis;
        let first = StoreOp::queued_at(timing.clone(), OpKind::Read, began);
        let second = StoreOp::queued_at(timing.clone(), OpKind::Read, began);
        assert_eq!(timing.phase(), CallPhase::StoreReadWait);
        assert!(first.begin(began + ms(10)));
        assert_eq!(timing.phase(), CallPhase::StoreReadWait, "the second still waits for a reader");
        first.finish(ms(20));
        assert_eq!(timing.phase(), CallPhase::StoreReadWait, "one read done is not the call done");
        assert!(second.begin(began + ms(300)));
        assert_eq!(timing.phase(), CallPhase::StoreRead);
        second.finish(ms(40));
        assert_eq!(timing.phase(), CallPhase::Handler, "back in the hub's own work once both are done");
        let times = timing.times_at(began + ms(400));
        assert_eq!((times.reads, times.writes), (2, 0));
        assert_eq!(times.store_ms, 60, "the reads summed");
        assert_eq!(times.queue_wait_ms, 5 + 10 + 300, "the turn and both waits summed");
        assert_eq!((times.worst_op_ms, times.worst_op_phase), (340, CallPhase::StoreReadWait), "the longest single read, its wait the most of it");
        assert_eq!(times.admit_ms, 5);
    }

    /// A command handed off unwaited (`hub_detached`) to a writer that has
    /// stopped, or while the record is frozen, is only logged: nothing
    /// panics, and nothing is left counted in the writer's queue nor
    /// pending. Frozen, it is never queued at all: with a live writer held,
    /// a frozen one leaves the queue empty where the same one thawed waits
    /// counted in it until taken. One sent again while the first is
    /// pending is the same write, counted once.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_detached_command_the_writer_cannot_take_is_counted_out() {
        let observed = || {
            Command::HubJobObserved(pill_proto::command::JobObserved {
                job: pill_proto::JobId::parse("job_01JD0000000000000000000001").unwrap(),
                thread: pill_proto::ThreadId::parse("thr_01JD0000000000000000000001").unwrap(),
                turn: None,
            })
        };
        let pending = |record: &Record| record.detached.lock().unwrap().len();
        let stopped = Record::stopped();
        stopped.hub_detached("job-observed:stopped", observed(), "a read could not be noted");
        assert_eq!(stopped.write_queue_depth(), 0, "the writer has stopped: not left counted");
        assert_eq!(pending(&stopped), 0, "the writer has stopped: not left pending");

        // A live record, its one writer held inside an index write.
        let dir = std::env::temp_dir().join(format!("pill-hub-detached-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::clock::ManualClock::at(1_000));
        let path = dir.join("record.db");
        init(&path, "A workspace", "Its owner", clock.as_ref()).unwrap();
        let record = open_at(&dir, &path, clock);
        let (inside, mut entered) = mpsc::unbounded_channel::<()>();
        let (go, gate) = std_mpsc::channel::<()>();
        let held = record.clone();
        let hold = tokio::spawn(async move {
            held.maintain(move |_| {
                let _ = inside.send(());
                let _ = gate.recv();
                Ok(())
            })
            .await
            .unwrap();
        });
        tokio::time::timeout(Duration::from_secs(10), entered.recv()).await.ok().flatten().expect("the writer held");

        record.frozen.store(true, Ordering::SeqCst);
        record.hub_detached("job-observed:frozen", observed(), "a read could not be noted");
        assert_eq!(record.write_queue_depth(), 0, "frozen: never queued, though the writer would have left it counted");
        assert_eq!(pending(&record), 0, "frozen: never pending");
        record.frozen.store(false, Ordering::SeqCst);

        // Thawed, the same hand-off waits counted behind the held writer:
        // the freeze, not the writer, kept the frozen one out.
        record.hub_detached("job-observed:thawed", observed(), "a read could not be noted");
        assert_eq!(record.write_queue_depth(), 1, "thawed: queued behind the held writer");
        record.hub_detached("job-observed:thawed", observed(), "a read could not be noted");
        assert_eq!(record.write_queue_depth(), 1, "the same write pending: not queued twice");
        assert_eq!(pending(&record), 1);

        go.send(()).unwrap();
        hold.await.unwrap();
        record.barrier().await;
        assert_eq!(record.write_queue_depth(), 0, "taken by the writer once let go");
        assert_eq!(pending(&record), 0, "done: no longer pending");
        record.hub_detached("job-observed:thawed", observed(), "a read could not be noted");
        record.barrier().await;
        assert_eq!((record.write_queue_depth(), pending(&record)), (0, 0), "sent again once done: taken afresh");
        drop(record);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The bulk reads never take every shared reader but where there is one
    /// alone.
    #[test]
    fn bulk_reads_leave_shared_readers_free() {
        assert_eq!(bulk_reads_for(8), 3);
        assert_eq!((bulk_reads_for(1), bulk_reads_for(2), bulk_reads_for(16)), (1, 1, 6));
        assert!((2..=16).all(|readers| bulk_reads_for(readers) < readers));
    }

    /// However many bulk reads are asked for, only their share of the shared
    /// readers runs them: every other read, short or shared, is answered
    /// while they are held, and each of them is in its turn. One whose
    /// caller has gone gives its place back.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn bulk_reads_preserve_fast_reader_capacity() {
        let (record, _clock, _me, task, dir) = leased("bulk-reads").await;
        let most = bulk_reads_for(record.readers());
        let running = Arc::new(AtomicUsize::new(0));
        let peak = Arc::new(AtomicUsize::new(0));
        let (release, held) = std_mpsc::channel::<()>();
        let held = Arc::new(Mutex::new(held));
        let mut bulk = Vec::new();
        for _ in 0..12 {
            let (record, running, peak, held) = (record.clone(), running.clone(), peak.clone(), held.clone());
            bulk.push(tokio::spawn(async move {
                record
                    .read_bulk("test.bulk", move |s| {
                        peak.fetch_max(running.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                        let _ = held.lock().unwrap().recv_timeout(Duration::from_secs(20));
                        running.fetch_sub(1, Ordering::SeqCst);
                        Ok(s.revision())
                    })
                    .await
            }));
        }
        let began = Instant::now();
        while running.load(Ordering::SeqCst) < most {
            assert!(began.elapsed() < Duration::from_secs(10), "the bulk reads begin");
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
        // Every one of their readers held: the rest answer all the same.
        let soon = Duration::from_secs(5);
        for _ in 0..20 {
            let id = task.clone();
            assert!(tokio::time::timeout(soon, record.read_fast(move |s| s.find::<pill_proto::Item>(&id))).await.expect("a short read waits for no bulk read").unwrap().is_some());
            if record.readers() > most {
                tokio::time::timeout(soon, record.read(|s| Ok(s.revision()))).await.expect("nor does a shared one").unwrap();
            }
        }
        assert_eq!((running.load(Ordering::SeqCst), peak.load(Ordering::SeqCst)), (most, most));
        assert_eq!(record.read_queue_depth(), 0, "those waiting for a place are in no reader's queue");
        // One still waiting is given up: its place is the next one's.
        bulk.pop().unwrap().abort();
        for _ in 0..12 {
            let _ = release.send(());
        }
        for read in bulk {
            tokio::time::timeout(Duration::from_secs(20), read).await.expect("each has its turn").unwrap().unwrap();
        }
        assert_eq!(peak.load(Ordering::SeqCst), most, "never more at once");
        tokio::time::timeout(soon, record.read_bulk("test.after", |s| Ok(s.revision()))).await.expect("every place was given back").unwrap();
        drop(record);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The searches' own place leaves a reader to every other read, and is
    /// none where it could not.
    #[test]
    fn the_searches_place_leaves_shared_readers_free() {
        assert_eq!([1, 2, 3, 8, 16].map(search_reads_for), [0, 0, 1, 1, 1]);
        assert!((2..=16).all(|readers| bulk_reads_for(readers) + search_reads_for(readers) < readers));
    }

    /// With every bulk place held and more bulk reads queued for them, a
    /// search is read at once in its own place; one made while that is held
    /// too takes the next bulk place given back, in its turn. A search given
    /// up while it waits keeps no place.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_search_never_waits_behind_bulk_reads_alone() {
        let (record, _clock, _me, _task, dir) = leased("search-place").await;
        // Where few files may be open there is no place to keep.
        if search_reads_for(record.readers()) == 0 {
            drop(record);
            let _ = std::fs::remove_dir_all(&dir);
            return;
        }
        let soon = Duration::from_secs(5);
        let most = bulk_reads_for(record.readers());
        let running = Arc::new(AtomicUsize::new(0));
        let hold = |search: bool| {
            let (record, running) = (record.clone(), running.clone());
            let (release, held) = std_mpsc::channel::<()>();
            let read = move |s: &SqliteStore| {
                running.fetch_add(1, Ordering::SeqCst);
                let _ = held.recv_timeout(Duration::from_secs(20));
                Ok(s.revision())
            };
            let task = tokio::spawn(async move {
                if search {
                    record.read_search("test.search", read).await
                } else {
                    record.read_bulk("test.bulk", read).await
                }
            });
            (release, task)
        };
        let begun = |wanted: usize| {
            let running = running.clone();
            async move {
                let began = Instant::now();
                while running.load(Ordering::SeqCst) < wanted {
                    assert!(began.elapsed() < Duration::from_secs(10), "{wanted} reads begin");
                    tokio::time::sleep(Duration::from_millis(2)).await;
                }
            }
        };
        let mut bulk: Vec<_> = (0..most).map(|_| hold(false)).collect();
        begun(most).await;
        let queued: Vec<_> = (0..6).map(|_| hold(false)).collect();
        tokio::time::timeout(soon, record.read_search("test.search", |s| Ok(s.revision()))).await.expect("a search waits for no bulk read").unwrap();
        assert_eq!(running.load(Ordering::SeqCst), most, "the bulk reads keep to their share");

        // Its own place held as well: a search waits, and one given up
        // there leaves both kinds of place as they were.
        let own = hold(true);
        begun(most + 1).await;
        assert!(tokio::time::timeout(Duration::from_millis(50), record.read_search("test.given_up", |s| Ok(s.revision()))).await.is_err(), "every place is held");
        tokio::time::timeout(soon, record.read(|s| Ok(s.revision()))).await.expect("a shared read is still answered").unwrap();
        for (_release, task) in queued {
            task.abort();
            let _ = task.await;
        }
        let next = record.clone();
        let waiting = tokio::spawn(async move { next.read_search("test.next", |s| Ok(s.revision())).await });
        let (release, first) = bulk.pop().unwrap();
        release.send(()).unwrap();
        first.await.unwrap().unwrap();
        tokio::time::timeout(soon, waiting).await.expect("a search takes a bulk place given back").unwrap().unwrap();

        for (release, task) in bulk.into_iter().chain([own]) {
            release.send(()).unwrap();
            task.await.unwrap().unwrap();
        }
        assert_eq!((record.bulk.available_permits(), record.searches.available_permits()), (most, 1), "every place was given back");
        drop(record);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A snapshot held long says what holds it: its name or the line that
    /// asked, its readers, its age and its wait; once as it is five seconds
    /// old and again as its age doubles. A log that cannot be emptied names
    /// the oldest.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn long_snapshot_identity_and_age_are_reported() {
        let snapshots = Snapshots::default();
        let began = Instant::now();
        let ms = Duration::from_millis;
        let at = |after: u64| began + ms(after);
        let long = snapshots.hold(ReadOf::Named("record_rows"), Pool::Shared, ms(7), began);
        let short = snapshots.hold(ReadOf::Named("project_check_in_state"), Pool::Shared, ms(0), at(4_000));
        assert!(snapshots.long(at(4_999)).is_empty(), "none is old yet");
        assert_eq!(snapshots.long(at(5_200)), ["pill-hub: long snapshot: read=record_rows pool=shared snapshot_age_ms=5200 wait_ms=7"]);
        assert!(snapshots.long(at(6_000)).is_empty(), "said already");
        drop(short);
        assert_eq!(snapshots.long(at(10_000)), ["pill-hub: long snapshot: read=record_rows pool=shared snapshot_age_ms=10000 wait_ms=7"], "twice as old");
        let oldest = snapshots.oldest(at(11_000));
        assert_eq!(oldest.as_deref(), Some("oldest_snapshot=record_rows pool=shared snapshot_age_ms=11000"));
        let pass = LogPass { wal_bytes: 300 << 20, wal_bytes_after: 300 << 20, warn: true, pinned_ms: 61_000, retry_in_ms: Some(10_000), passive: Some(pill_record::Checkpointed { busy: false, log_frames: 39_349, checkpointed_frames: 28_578 }), ..LogPass::default() };
        let line = log_pass_line(&pass, oldest, &mut None, began).expect("warned of");
        for part in ["WARNING", "wal_bytes=314572800", "emptied=false", "busy=false log_frames=39349 checkpointed_frames=28578", "pinned_ms=61000", "retry_in_ms=10000", "error=none", "oldest_snapshot=record_rows"] {
            assert!(line.contains(part), "{part}: {line}");
        }
        drop(long);
        assert_eq!(snapshots.oldest(at(12_000)), None, "let go with its read");
        // A pass held back is said once a minute; an emptied log each time.
        let mut said = None;
        let quiet = LogPass { warn: false, ..pass.clone() };
        assert!(log_pass_line(&quiet, None, &mut said, began).is_some() && log_pass_line(&quiet, None, &mut said, at(59_000)).is_none() && log_pass_line(&quiet, None, &mut said, at(60_000)).is_some());

        // A read's own: by the line that asked, on the readers it ran on.
        let (record, _clock, _me, _task, dir) = leased("long-snapshot").await;
        let held = record.snapshots.clone();
        let line = line!() + 1;
        let named = record.read(move |_| Ok(held.oldest(Instant::now()))).await.unwrap().expect("its own");
        assert!(named.contains(&format!("record.rs:{line} pool=shared")), "{named}");
        let held = record.snapshots.clone();
        let named = record.read_fast(move |_| Ok(held.oldest(Instant::now()))).await.unwrap().expect("its own");
        assert!(named.contains("pool=fast"), "{named}");
        assert_eq!(slow_shared_read(ms(3), ms(199), ReadOf::Named("x")), None, "a quick one is not said");
        assert_eq!(slow_shared_read(ms(3), ms(200), ReadOf::Named("x")).as_deref(), Some("pill-hub: slow shared read: wait_ms=3 run_ms=200 read=x"));
        drop(record);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A read that pins the record's log, past its size, holds up no
    /// command and no tick: the old writer waited 250 ms for it after each.
    /// Once it is done the log is emptied by itself.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_pinned_log_never_holds_up_the_writer() {
        let (record, clock, me, _task, dir) = leased("pinned-log").await;
        drop(record);
        let path = dir.join("record.db");
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let grouping = crate::transcripts::Grouping { every: Duration::from_millis(5), most: 1_000, backlog: 10_000 };
        let transcripts = crate::transcripts::Transcripts::open(&dir.join("transcripts-2.db"), grouping, crate::outbox::Outbox::with_bound(64), tx.clone()).unwrap();
        let keeping = LogKeeping { over: 1, retry_first: Duration::from_millis(20), ..LogKeeping::default() };
        let record = Record::open_keeping(&path, transcripts.said().unwrap(), clock, tx, false, pill_proto::DEFAULT_REGISTRY_NUDGE_MS, pill_record::DEFAULT_BOARD_SWEEP_MS, keeping).unwrap();
        let (release, held) = std_mpsc::channel::<()>();
        let (pinned, is_pinned) = oneshot::channel();
        let pin = {
            let record = record.clone();
            tokio::spawn(async move {
                record
                    .read(move |s| {
                        let rev = s.revision();
                        let _ = pinned.send(());
                        let _ = held.recv_timeout(Duration::from_secs(60));
                        assert_eq!(s.revision(), rev, "one state of the record throughout");
                        Ok(())
                    })
                    .await
            })
        };
        is_pinned.await.unwrap();
        let (began, mut slowest) = (Instant::now(), Duration::ZERO);
        for n in 0..40 {
            let command: Command = serde_json::from_value(serde_json::json!({ "name": "project.create", "args": { "name": format!("Project {n}") } })).unwrap();
            let at = Instant::now();
            record.apply(Envelope::new(format!("pinned-{n}"), me.clone(), command)).await.unwrap();
            record.tick();
            slowest = slowest.max(at.elapsed());
        }
        record.barrier().await;
        assert!(slowest < Duration::from_millis(1_000), "one command waited {slowest:?}");
        assert!(began.elapsed() < Duration::from_secs(10), "eighty of the writer's jobs took {:?}: 20 s at 250 ms each", began.elapsed());
        let wal = dir.join("record.db-wal");
        assert!(std::fs::metadata(&wal).unwrap().len() > 1, "the premise: the log is past its size");
        release.send(()).unwrap();
        pin.await.unwrap().unwrap();
        let began = Instant::now();
        while std::fs::metadata(&wal).map_or(0, |log| log.len()) > 0 {
            assert!(began.elapsed() < Duration::from_secs(20), "the log is emptied once nothing pins it");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        drop(record);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A revision that moved is told at once; one that did not, on every
    /// fifth tick, counted from the last time it was told.
    #[test]
    fn a_tick_that_changes_nothing_tells_followers_only_now_and_then() {
        let (tx, mut rx) = watch::channel(Revision(1));
        let mut quiet = 0;
        let mut told = |at: u64| {
            tell_after_tick(&tx, Revision(at), &mut quiet);
            let told = rx.has_changed().unwrap();
            assert_eq!(*rx.borrow_and_update(), Revision(at));
            told
        };
        assert!(told(2), "it moved");
        assert_eq!([2; 5].map(&mut told), [false, false, false, false, true]);
        assert_eq!([2; 3].map(&mut told), [false; 3]);
        assert!(told(3), "it moved again: at once");
        assert_eq!([3; 5].map(&mut told), [false, false, false, false, true], "counted from then");
    }

    /// The same of a record: ticks with nothing due wake its followers one
    /// time in [`QUIET_TICKS`], and a command's commit always does.
    #[tokio::test]
    async fn an_idle_records_followers_are_left_alone_between_quiet_ticks() {
        let (record, _clock, me, _task, dir) = leased("quiet-ticks").await;
        // What the first ticks have to do is done.
        for _ in 0..3 {
            record.tick();
            record.barrier().await;
        }
        let mut follow = record.follow();
        follow.borrow_and_update();
        let (at, mut told) = (record.revision(), 0);
        for _ in 0..QUIET_TICKS * 4 {
            record.tick();
            record.barrier().await;
            told += u32::from(follow.has_changed().unwrap());
            follow.borrow_and_update();
        }
        assert_eq!(record.revision(), at, "the premise: nothing was due");
        assert_eq!(told, 4);
        let command: Command = serde_json::from_value(serde_json::json!({ "name": "project.create", "args": { "name": "Loud" } })).unwrap();
        record.apply(Envelope::new("loud", me.clone(), command)).await.unwrap();
        assert!(follow.has_changed().unwrap());
        assert!(record.revision() > at);
        drop(record);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A periodic check-in due on a running hub is counted beside the
    /// writer and opens by itself, once, with no tick but its own to wait
    /// for; and the record still stops once its last handle is gone.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_due_check_in_is_prepared_beside_the_writer_and_opens_once() {
        let (record, clock, _me, _task, dir) = leased("prepared-check-in").await;
        let check_ins = |record: &Record| {
            let record = record.clone();
            async move { record.read(|s| Ok(s.all::<pill_proto::Thread>()?.into_iter().filter(|t| t.origin.is_hidden_hub() && t.title == pill_record::CHECK_IN).count())).await.unwrap() }
        };
        // The first tick counts the project's beat from a point its id
        // picks; an hour on, it is due.
        record.tick();
        record.barrier().await;
        let before = check_ins(&record).await;
        clock.advance(60 * 60_000);
        record.tick();
        let began = Instant::now();
        while check_ins(&record).await == before {
            assert!(began.elapsed() < Duration::from_secs(20), "the check-in opens");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        for _ in 0..3 {
            record.tick();
            record.barrier().await;
        }
        assert_eq!(check_ins(&record).await, before + 1, "once");
        let mut revision = record.follow();
        drop(record);
        let stopped = tokio::time::timeout(Duration::from_secs(10), async { while revision.changed().await.is_ok() {} }).await;
        assert!(stopped.is_ok(), "nothing beside the writer keeps it running");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A check-in asked for again while one of the same project waits or is
    /// being prepared is not asked for twice; once that one is back it may
    /// be, and another project's is never held back by it.
    #[test]
    fn a_check_in_still_being_prepared_is_not_asked_for_twice() {
        let (to, asked) = std_mpsc::channel();
        let wanted = CheckInsWanted::new(to);
        let (slow, other) = (ProjectId::parse("prj_01M9AY0THZ1VVE8GSQJFM0RH71").unwrap(), ProjectId::parse("prj_01M9FXH4PFWE2K5RFJWBD7XA8K").unwrap());
        wanted.ask(slow.clone());
        wanted.ask(slow.clone());
        wanted.ask(other.clone());
        assert_eq!(asked.try_iter().collect::<Vec<_>>(), [slow.clone(), other.clone()], "each once while it waits");
        // Taken up by now, and still not back.
        wanted.ask(slow.clone());
        assert!(asked.try_recv().is_err(), "nor while it is prepared");
        wanted.back(&slow);
        wanted.ask(slow.clone());
        wanted.ask(other);
        assert_eq!(asked.try_iter().collect::<Vec<_>>(), std::slice::from_ref(&slow), "asked for again once it is back, the other still out");
        // Nobody prepares any more: nothing is kept as on its way.
        wanted.back(&slow);
        drop(asked);
        wanted.ask(slow.clone());
        assert!(!wanted.out.borrow().contains(&slow));
    }

    /// Eight readers, unless said otherwise, or two where the process may
    /// open few files (a test machine running many hubs at once).
    #[test]
    fn readers_are_eight_unless_files_are_few_or_said() {
        assert_eq!(readers_for(None, None), READERS);
        assert_eq!(READERS, 8);
        assert_eq!(readers_for(None, Some(65_536)), 8);
        assert_eq!(readers_for(None, Some(2_048)), 2);
        assert_eq!(readers_for(None, Some(1_024)), 2);
        assert_eq!(readers_for(Some("3"), Some(1_024)), 3, "said wins");
        assert_eq!(readers_for(Some(" 6 "), None), 6, "said, trimmed, over the default");
        for wrong in ["0", "17", "four", ""] {
            assert_eq!(readers_for(Some(wrong), Some(65_536)), 8, "{wrong:?}");
        }
    }

    /// Four point look-up readers, or one where the process may open few
    /// files.
    #[test]
    fn fast_readers_are_four_unless_files_are_few() {
        assert_eq!(fast_readers_for(None), FAST_READERS);
        assert_eq!(FAST_READERS, 4);
        assert_eq!(fast_readers_for(Some(65_536)), 4);
        assert_eq!(fast_readers_for(Some(FEW_FILES)), 1);
        assert_eq!(fast_readers_for(Some(256)), 1);
    }

    /// A call stuck in a read says so while it is stuck: the read's wait so
    /// far is in its times, its phase the read's, and once the call gives
    /// it up its time is kept.
    #[test]
    fn a_read_not_yet_done_counts_as_far_as_it_has_come() {
        let began = Instant::now();
        let ms = Duration::from_millis;
        let timing = Arc::new(CallTiming::started_at(began));
        timing.admitted(Duration::ZERO, 1);
        let stuck = StoreOp::queued_at(timing.clone(), OpKind::Read, began);
        let times = timing.times_at(began + ms(300));
        assert_eq!((times.phase, times.queue_wait_ms, times.store_ms), (CallPhase::StoreReadWait, 300, 0));
        assert_eq!((times.worst_op_ms, times.worst_op_phase), (300, CallPhase::StoreReadWait));
        assert!(stuck.begin(began + ms(400)));
        let times = timing.times_at(began + ms(450));
        assert_eq!((times.phase, times.queue_wait_ms, times.store_ms), (CallPhase::StoreRead, 400, 50));
        assert_eq!(times.worst_op_ms, 450);
        stuck.finish(ms(100));
        let times = timing.times_at(began + ms(600));
        assert_eq!((times.phase, times.queue_wait_ms, times.store_ms, times.worst_op_ms), (CallPhase::Handler, 400, 100, 500));

        let given_up = StoreOp::queued_at(timing.clone(), OpKind::Write, Instant::now());
        std::thread::sleep(ms(20));
        drop(OpHeld(Some(given_up)));
        let times = timing.times();
        assert_eq!(times.phase, CallPhase::Handler);
        assert!(times.queue_wait_ms >= 400 + 20, "its wait kept: {times:?}");
    }

    /// A read or write the call gives up (its future dropped, late or
    /// stopped) is counted out wherever it stood, once: the record's thread
    /// taking it later counts nothing.
    #[test]
    fn a_given_up_op_is_counted_out_once_wherever_it_stood() {
        let began = Instant::now();
        let timing = Arc::new(CallTiming::started_at(began));
        let waiting = StoreOp::queued_at(timing.clone(), OpKind::Write, began);
        drop(OpHeld(Some(waiting.clone())));
        assert_eq!(timing.phase(), CallPhase::QueueWait, "nothing outstanding: still waiting for its turn");
        assert!(!waiting.begin(began), "the writer taking it counts nothing");
        waiting.finish(Duration::from_millis(5));
        let running = StoreOp::queued_at(timing.clone(), OpKind::Read, began);
        assert!(running.begin(began));
        assert_eq!(timing.phase(), CallPhase::StoreRead);
        drop(OpHeld(Some(running.clone())));
        assert_eq!(timing.phase(), CallPhase::QueueWait);
        running.finish(Duration::from_millis(5));
        let counts = |t: &CallTiming| [&t.read_waiting, &t.read_running, &t.write_waiting, &t.write_running].map(|c| c.load(Ordering::Acquire));
        assert_eq!(counts(&timing), [0, 0, 0, 0]);
        // A wait is named before work, and a write before a read.
        let read = StoreOp::queued_at(timing.clone(), OpKind::Read, began);
        let write = StoreOp::queued_at(timing.clone(), OpKind::Write, began);
        assert_eq!(timing.phase(), CallPhase::StoreWriteWait);
        assert!(write.begin(began));
        assert_eq!(timing.phase(), CallPhase::StoreReadWait);
        assert!(read.begin(began));
        assert_eq!(timing.phase(), CallPhase::StoreWrite);
    }

    /// Every reader reads at once: as many reads as there are readers,
    /// each waiting for all the others, all meet, where fewer readers than
    /// [`Record::readers`] says would leave some of them queued.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn every_reader_reads_at_once() {
        let dir = std::env::temp_dir().join(format!("pill-hub-readers-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::clock::ManualClock::at(1_000));
        let path = dir.join("record.db");
        init(&path, "A workspace", "Its owner", clock.as_ref()).unwrap();
        let (tx, _rx) = mpsc::unbounded_channel();
        let grouping = crate::transcripts::Grouping { every: Duration::from_millis(5), most: 1_000, backlog: 10_000 };
        let transcripts =
            crate::transcripts::Transcripts::open(&dir.join("transcripts.db"), grouping, crate::outbox::Outbox::with_bound(16), tx.clone()).unwrap();
        let record =
            Record::open(&path, transcripts.said().unwrap(), clock, tx, false, pill_proto::DEFAULT_REGISTRY_NUDGE_MS, pill_record::DEFAULT_BOARD_SWEEP_MS).unwrap();
        let at_once = record.readers();
        assert!(at_once >= FEW_FILES_READERS, "{at_once} readers");
        let inside = Arc::new(AtomicUsize::new(0));
        let reads: Vec<_> = (0..at_once)
            .map(|_| {
                let (record, inside) = (record.clone(), inside.clone());
                tokio::spawn(async move {
                    record
                        .read(move |_| {
                            inside.fetch_add(1, Ordering::SeqCst);
                            let until = Instant::now() + Duration::from_secs(3);
                            while inside.load(Ordering::SeqCst) < at_once && Instant::now() < until {
                                std::thread::sleep(Duration::from_millis(2));
                            }
                            Ok(inside.load(Ordering::SeqCst) >= at_once)
                        })
                        .await
                        .unwrap()
                })
            })
            .collect();
        for read in reads {
            assert!(read.await.unwrap(), "{at_once} reads were in the record at once");
        }
        drop(transcripts);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A point look-up on the record's own readers for it is answered at
    /// once while every reader of the shared queue is held by a long read
    /// and more wait in line behind them: a node's hello and the check on
    /// its line never queue behind a scan.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_fast_read_is_answered_while_every_shared_reader_is_held() {
        let dir = std::env::temp_dir().join(format!("pill-hub-fast-reads-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::clock::ManualClock::at(1_000));
        let path = dir.join("record.db");
        let owner = init(&path, "A workspace", "Its owner", clock.as_ref()).unwrap();
        let (tx, _rx) = mpsc::unbounded_channel();
        let grouping = crate::transcripts::Grouping { every: Duration::from_millis(5), most: 1_000, backlog: 10_000 };
        let transcripts =
            crate::transcripts::Transcripts::open(&dir.join("transcripts.db"), grouping, crate::outbox::Outbox::with_bound(16), tx.clone()).unwrap();
        let record =
            Record::open(&path, transcripts.said().unwrap(), clock, tx, false, pill_proto::DEFAULT_REGISTRY_NUDGE_MS, pill_record::DEFAULT_BOARD_SWEEP_MS).unwrap();

        // Every shared reader held, and as many reads again waiting in line.
        let (held, long) = record.hold_every_shared_reader().await;

        // A shared read waits; a fast one does not.
        let shared = tokio::time::timeout(Duration::from_millis(300), record.read(|_| Ok(()))).await;
        assert!(shared.is_err(), "a shared read waits behind the held ones");
        let at = owner.clone();
        let found = tokio::time::timeout(Record::FAST_ANSWER, record.read_fast(move |store| store.find::<pill_proto::Member>(at.as_str())))
            .await
            .expect("a fast read is answered while every shared reader is held")
            .unwrap();
        assert!(found.is_some(), "it reads the record as it is");
        record.wait_fast_read_queue_drained().await;
        held.store(false, Ordering::SeqCst);
        for read in long {
            read.await.unwrap().unwrap();
        }
        drop(transcripts);
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ------------------------------------------------- the writer's queue

    fn job(id: &str, member: bool, depth: &Arc<AtomicUsize>) -> (Job, oneshot::Receiver<Result<Applied, Rejected>>) {
        let actor = if member { Actor::Member { member: MemberId::parse("mem_01JD0000000000000000000001").unwrap() } } else { Actor::Hub };
        job_of(Envelope::new(id, actor, Command::WorkspacePauseHub(Default::default())), false, depth)
    }

    fn job_of(command: Envelope, priority: bool, depth: &Arc<AtomicUsize>) -> (Job, oneshot::Receiver<Result<Applied, Rejected>>) {
        let (done, wait) = oneshot::channel();
        let queued = Queued { op: None, start: None, _depth: Depth::enter(depth), at: Instant::now(), cancelled: None };
        (Job::Apply(Box::new(command), Reply::Wait(done), queued, priority), wait)
    }

    fn a_thread() -> pill_proto::ThreadId {
        pill_proto::ThreadId::parse("thr_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap()
    }

    /// The hub's ask for a turn, as the runner sends it.
    fn wanted(person_waiting: bool, move_up_only_if_queued: bool) -> Command {
        Command::HubTurnWanted(pill_proto::command::TurnWanted { thread: a_thread(), person_waiting, move_up_only_if_queued })
    }

    /// The hub's word of where a turn runs, as the runner sends it.
    fn turn_started() -> Command {
        serde_json::from_value(serde_json::json!({ "name": "hub.turn_started", "args": { "thread": a_thread(), "turn": "trn_01ARZ3NDEKTSV4RRFFQ69G5FAV" } })).unwrap()
    }

    /// One of the hub's commands, sent with `priority` or not.
    fn push_hub(queue: &mut WriteQueue, depth: &Arc<AtomicUsize>, id: &str, command: Command, priority: bool) {
        let (job, _) = job_of(Envelope::new(id, Actor::Hub, command), priority, depth);
        queue.push(job);
    }

    fn push(queue: &mut WriteQueue, depth: &Arc<AtomicUsize>, id: &str, member: bool) {
        let (job, _) = job(id, member, depth);
        queue.push(job);
    }

    /// What the queue hands out, one entry for each job: the commands'
    /// ids of a batch (`a+b`), or `tick`, `maintain`, `barrier`.
    fn order(queue: &mut WriteQueue) -> Vec<String> {
        let mut out = Vec::new();
        while let Some(next) = queue.next() {
            out.push(match next {
                Next::Apply(batch) => batch.iter().map(|(command, ..)| command.id.to_string()).collect::<Vec<_>>().join("+"),
                Next::Other(Job::Tick) => "tick".into(),
                Next::Other(Job::Maintain(_)) => "maintain".into(),
                Next::Other(Job::RevGap(_)) => "rev gap".into(),
                Next::Other(Job::Barrier(_)) => "barrier".into(),
                Next::Other(Job::Apply(..)) => "apply alone".into(),
                Next::Other(Job::Prepared(..)) => "prepared".into(),
            });
        }
        out
    }

    /// A member's command sent behind the hub's writes, a tick and index
    /// upkeep goes first; the rest keep the order they were sent in, and
    /// members' commands theirs.
    #[test]
    fn a_members_command_goes_ahead_of_background_writes_ticks_and_upkeep() {
        let depth = Arc::default();
        let mut queue = WriteQueue::default();
        push(&mut queue, &depth, "hub-1", false);
        push(&mut queue, &depth, "hub-2", false);
        queue.push(Job::Tick);
        queue.push(Job::Maintain(Box::new(|_| {})));
        push(&mut queue, &depth, "hub-3", false);
        push(&mut queue, &depth, "member-1", true);
        push(&mut queue, &depth, "member-2", true);
        assert_eq!(order(&mut queue), ["member-1+member-2", "hub-1+hub-2", "tick", "maintain", "hub-3"]);
        assert!(queue.is_empty());
    }

    /// A barrier is a fence: a member's command sent after it never runs
    /// before it, and it is answered only once everything sent before it,
    /// the hub's writes included, is done.
    #[test]
    fn a_barrier_fences_members_commands_sent_after_it() {
        let depth = Arc::default();
        let mut queue = WriteQueue::default();
        push(&mut queue, &depth, "hub-1", false);
        queue.push(Job::Tick);
        push(&mut queue, &depth, "member-1", true);
        let (done, _) = oneshot::channel();
        queue.push(Job::Barrier(done));
        push(&mut queue, &depth, "hub-2", false);
        push(&mut queue, &depth, "member-2", true);
        let (done, _) = oneshot::channel();
        queue.push(Job::Barrier(done));
        push(&mut queue, &depth, "member-3", true);
        assert_eq!(
            order(&mut queue),
            ["member-1", "hub-1", "tick", "barrier", "member-2", "hub-2", "barrier", "member-3"]
        );
    }

    /// A barrier with jobs behind it and none after them (the shape that
    /// looped for ever before `22d1fff`): answered, then the jobs behind
    /// it run, members first.
    #[test]
    fn a_barrier_with_jobs_behind_it_and_no_later_barrier_is_answered_and_they_run() {
        let depth = Arc::default();
        let mut queue = WriteQueue::default();
        let (done, _) = oneshot::channel();
        queue.push(Job::Barrier(done));
        push(&mut queue, &depth, "hub-1", false);
        push(&mut queue, &depth, "member-1", true);
        queue.push(Job::Tick);
        assert_eq!(order(&mut queue), ["barrier", "member-1", "hub-1", "tick"]);
        assert!(queue.is_empty());
    }

    /// Ticks sent while one still waits are one tick: never a run of them
    /// back to back ahead of the hub's waiting writes. One after a write
    /// is kept.
    #[test]
    fn ticks_waiting_back_to_back_are_one() {
        let depth = Arc::default();
        let mut queue = WriteQueue::default();
        queue.push(Job::Tick);
        queue.push(Job::Tick);
        queue.push(Job::Tick);
        push(&mut queue, &depth, "hub-1", false);
        queue.push(Job::Tick);
        queue.push(Job::Tick);
        assert_eq!(order(&mut queue), ["tick", "hub-1", "tick"]);
    }

    /// A steady stream of members' commands never starves the hub's own
    /// work: after a few members' batches in a row, one job of the rest.
    #[test]
    fn members_commands_never_starve_the_rest() {
        let depth = Arc::default();
        let mut queue = WriteQueue::default();
        push(&mut queue, &depth, "hub-1", false);
        queue.push(Job::Tick);
        let mut seen = Vec::new();
        for n in 0..(MEMBER_RUN * 3) {
            push(&mut queue, &depth, &format!("member-{n}"), true);
            let next = queue.next().unwrap();
            seen.push(match next {
                Next::Apply(batch) => batch.iter().map(|(command, ..)| command.id.to_string()).collect::<Vec<_>>().join("+"),
                Next::Other(Job::Tick) => "tick".into(),
                Next::Other(_) => "other".into(),
            });
        }
        let at = |what: &str| seen.iter().position(|s| s == what).unwrap_or_else(|| panic!("{what} ran: {seen:?}"));
        assert_eq!(at("hub-1"), MEMBER_RUN, "{seen:?}");
        assert_eq!(at("tick"), 2 * MEMBER_RUN + 1, "{seen:?}");
    }

    /// What the hub sends for a turn a person waits on goes with members'
    /// commands: the turn wanted (asked for or only moved up) and its start
    /// sent with priority, in the order sent and in no commit with the
    /// rest. One nobody waits on, and a start sent without, wait their turn.
    #[test]
    fn a_turn_a_person_waits_on_goes_ahead_of_background_writes_ticks_and_upkeep() {
        let depth = Arc::default();
        let mut queue = WriteQueue::default();
        push(&mut queue, &depth, "hub-1", false);
        push_hub(&mut queue, &depth, "wanted-by-nobody", wanted(false, false), false);
        push_hub(&mut queue, &depth, "moved-for-nobody", wanted(false, true), false);
        push_hub(&mut queue, &depth, "started", turn_started(), false);
        queue.push(Job::Tick);
        queue.push(Job::Maintain(Box::new(|_| {})));
        push(&mut queue, &depth, "hub-2", false);
        push_hub(&mut queue, &depth, "wanted", wanted(true, false), false);
        push(&mut queue, &depth, "member-1", true);
        push_hub(&mut queue, &depth, "moved-up", wanted(true, true), false);
        push_hub(&mut queue, &depth, "started-for-him", turn_started(), true);
        assert_eq!(
            order(&mut queue),
            ["wanted+member-1+moved-up+started-for-him", "hub-1+wanted-by-nobody+moved-for-nobody+started", "tick", "maintain", "hub-2"]
        );
        assert!(queue.is_empty());
    }

    /// A barrier fences them as it does members' commands: sent after it,
    /// they never run before it, nor before what was sent ahead of it.
    #[test]
    fn a_barrier_fences_a_turn_a_person_waits_on() {
        let depth = Arc::default();
        let mut queue = WriteQueue::default();
        push(&mut queue, &depth, "hub-1", false);
        push_hub(&mut queue, &depth, "wanted-1", wanted(true, false), false);
        let (done, _) = oneshot::channel();
        queue.push(Job::Barrier(done));
        push(&mut queue, &depth, "hub-2", false);
        push_hub(&mut queue, &depth, "wanted-2", wanted(true, true), false);
        push_hub(&mut queue, &depth, "started-2", turn_started(), true);
        let (done, _) = oneshot::channel();
        queue.push(Job::Barrier(done));
        push_hub(&mut queue, &depth, "started-3", turn_started(), true);
        assert_eq!(order(&mut queue), ["wanted-1", "hub-1", "barrier", "wanted-2+started-2", "hub-2", "barrier", "started-3"]);
    }

    /// A steady stream of them never starves the hub's own work either.
    #[test]
    fn turns_people_wait_on_never_starve_the_rest() {
        let depth = Arc::default();
        let mut queue = WriteQueue::default();
        push(&mut queue, &depth, "hub-1", false);
        queue.push(Job::Tick);
        let mut seen = Vec::new();
        for n in 0..(MEMBER_RUN * 3) {
            let (command, priority) = if n % 2 == 0 { (wanted(true, false), false) } else { (turn_started(), true) };
            push_hub(&mut queue, &depth, &format!("turn-{n}"), command, priority);
            seen.push(match queue.next().unwrap() {
                Next::Apply(batch) => batch.iter().map(|(command, ..)| command.id.to_string()).collect::<Vec<_>>().join("+"),
                Next::Other(Job::Tick) => "tick".into(),
                Next::Other(_) => "other".into(),
            });
        }
        let at = |what: &str| seen.iter().position(|s| s == what).unwrap_or_else(|| panic!("{what} ran: {seen:?}"));
        assert_eq!(at("hub-1"), MEMBER_RUN, "{seen:?}");
        assert_eq!(at("tick"), 2 * MEMBER_RUN + 1, "{seen:?}");
    }

    /// The writer itself: what `hub_priority` sends behind the hub's own
    /// waiting writes, detached ones too, is applied before them, and is
    /// refused as any command is while the record is frozen.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn hub_priority_goes_ahead_of_the_hubs_waiting_writes_and_keeps_the_freeze() {
        let (record, _, _, _, dir) = leased("hub-priority").await;
        let role = |name: &str| -> Command { serde_json::from_value(serde_json::json!({ "name": "role.create", "args": { "scope": { "kind": "workspace" }, "name": name } })).unwrap() };
        // The writer held in one job while the rest are sent behind it.
        let (held, holding) = oneshot::channel();
        let (release, released) = std_mpsc::channel::<()>();
        let holder = tokio::spawn({
            let record = record.clone();
            async move {
                record
                    .maintain(move |_| {
                        let _ = held.send(());
                        let _ = released.recv();
                        Ok(())
                    })
                    .await
            }
        });
        holding.await.unwrap();
        let waiting = |n: usize| {
            let record = record.clone();
            async move {
                tokio::time::timeout(Duration::from_secs(10), async {
                    while record.write_queue_depth() < n {
                        tokio::time::sleep(Duration::from_millis(1)).await;
                    }
                })
                .await
                .expect("it is sent")
            }
        };
        record.hub_detached("detached", role("detached"), "a role could not be made");
        let plain = tokio::spawn({
            let (record, command) = (record.clone(), role("plain"));
            async move { record.hub("plain", command).await }
        });
        waiting(2).await;
        let ahead = tokio::spawn({
            let (record, command) = (record.clone(), role("ahead"));
            async move { record.hub_priority("ahead", command).await }
        });
        waiting(3).await;
        release.send(()).unwrap();
        holder.await.unwrap().unwrap();
        let (plain, ahead) = (plain.await.unwrap().unwrap(), ahead.await.unwrap().unwrap());
        let made: Vec<String> = {
            let mut roles = record.read(|s| s.all::<pill_proto::Role>()).await.unwrap();
            roles.retain(|r| ["detached", "plain", "ahead"].contains(&r.name.as_str()));
            roles.sort_by_key(|r| r.created_rev);
            roles.into_iter().map(|r| r.name).collect()
        };
        assert_eq!(made, ["ahead", "detached", "plain"]);
        assert!(ahead.revision < plain.revision);
        assert!(matches!(ahead.events[0].actor, Actor::Hub), "it is still the hub's own");

        record.freeze(true).await;
        let refused = record.hub_priority("frozen", role("frozen")).await;
        assert!(refused.as_ref().is_err_and(is_frozen_out), "{refused:?}");
        record.freeze(false).await;
        record.hub_priority("thawed", role("thawed")).await.unwrap();
        assert_eq!(record.write_queue_depth(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A test waiting for one command to be queued is told of that one
    /// alone, while the writer is still held: never of another queued
    /// before it, sent detached or waited on. Nothing is left watched after.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_wait_for_a_queued_command_is_told_of_that_command_alone() {
        use tokio::sync::oneshot::error::TryRecvError;
        let (record, _, _, _, dir) = leased("wait-queued").await;
        let role = |name: &str| -> Command { serde_json::from_value(serde_json::json!({ "name": "role.create", "args": { "scope": { "kind": "workspace" }, "name": name } })).unwrap() };
        let (held, holding) = oneshot::channel();
        let (release, released) = std_mpsc::channel::<()>();
        let holder = tokio::spawn({
            let record = record.clone();
            async move {
                record
                    .maintain(move |_| {
                        let _ = held.send(());
                        let _ = released.recv();
                        Ok(())
                    })
                    .await
            }
        });
        holding.await.unwrap();
        let send = |id: &'static str| {
            let (record, command) = (record.clone(), role(id));
            tokio::spawn(async move { record.hub(id, command).await })
        };
        let within = Duration::from_secs(10);

        assert!(!record.has_queued_watchers.load(Ordering::Acquire), "none waits yet");
        let mut target = record.wait_queued_for_tests("target");
        let other = record.wait_queued_for_tests("other");
        let detached = record.wait_queued_for_tests("detached");
        record.hub_detached("unwatched", role("unwatched"), "a role could not be made");
        assert_eq!(target.try_recv(), Err(TryRecvError::Empty), "another's detached write is not it");
        record.hub_detached("detached", role("detached"), "a role could not be made");
        tokio::time::timeout(within, detached).await.expect("a detached write is told of too").unwrap();
        let other_sent = send("other");
        tokio::time::timeout(within, other).await.expect("the other is queued").unwrap();
        assert_eq!(record.write_queue_depth(), 3);
        assert_eq!(target.try_recv(), Err(TryRecvError::Empty), "nor is another's command");
        assert!(record.has_queued_watchers.load(Ordering::Acquire), "still waited for");

        let target_sent = send("target");
        tokio::time::timeout(within, target).await.expect("told while the writer is held").unwrap();
        assert_eq!(record.write_queue_depth(), 4, "the writer has taken none of them");
        assert!(!record.has_queued_watchers.load(Ordering::Acquire), "none waits any more");
        assert!(record.queued_watchers.lock().unwrap().is_empty());

        release.send(()).unwrap();
        holder.await.unwrap().unwrap();
        other_sent.await.unwrap().unwrap();
        target_sent.await.unwrap().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Members' commands are applied under one commit up to the most a
    /// commit takes, in the order sent.
    #[test]
    fn members_commands_batch_in_order_up_to_the_most() {
        let depth = Arc::default();
        let mut queue = WriteQueue::default();
        for n in 0..(TOGETHER + 3) {
            push(&mut queue, &depth, &format!("m{n:04}"), true);
        }
        let Some(Next::Apply(first)) = queue.next() else { panic!("a batch") };
        assert_eq!(first.len(), TOGETHER);
        let ids: Vec<String> = first.iter().map(|(command, ..)| command.id.to_string()).collect();
        let mut sorted = ids.clone();
        sorted.sort();
        assert_eq!(ids, sorted, "in the order sent");
        let Some(Next::Apply(rest)) = queue.next() else { panic!("the rest") };
        assert_eq!(rest.len(), 3);
        assert!(queue.next().is_none());
    }

    /// The writer itself: with the record frozen, a member's command queued
    /// ahead of the barrier is refused as frozen out; what thaws it is
    /// taken; and once let go, members' commands are applied again.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_writer_keeps_the_freeze_with_members_first() {
        let dir = std::env::temp_dir().join(format!("pill-hub-member-first-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::clock::ManualClock::at(1_000));
        let path = dir.join("record.db");
        let owner = init(&path, "A workspace", "Its owner", clock.as_ref()).unwrap();
        let (tx, _rx) = mpsc::unbounded_channel();
        let grouping = crate::transcripts::Grouping { every: Duration::from_millis(5), most: 1_000, backlog: 10_000 };
        let transcripts =
            crate::transcripts::Transcripts::open(&dir.join("transcripts.db"), grouping, crate::outbox::Outbox::with_bound(16), tx.clone()).unwrap();
        let record =
            Record::open(&path, transcripts.said().unwrap(), clock, tx, false, pill_proto::DEFAULT_REGISTRY_NUDGE_MS, pill_record::DEFAULT_BOARD_SWEEP_MS).unwrap();
        let member = Actor::Member { member: owner };
        record.freeze(true).await;
        let refused = record.apply(Envelope::new("frozen-1", member.clone(), Command::WorkspacePauseHub(Default::default()))).await;
        assert!(refused.as_ref().is_err_and(is_frozen_out), "{refused:?}");
        let thawing = record.apply(Envelope::new("resume-1", member.clone(), Command::WorkspaceResumeHub(Default::default()))).await;
        assert!(!thawing.as_ref().is_err_and(is_frozen_out), "what thaws it is taken: {thawing:?}");
        record.freeze(false).await;
        let applied = record.apply(Envelope::new("open-1", member, Command::WorkspacePauseHub(Default::default()))).await;
        assert!(!applied.as_ref().is_err_and(is_frozen_out), "{applied:?}");
        assert_eq!(record.write_queue_depth(), 0);
        drop(transcripts);
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ------------------------------------- a call given up in the queue

    /// A record of its own in a folder of its own, its owner made, and
    /// every event it appends kept; the folder removed once dropped.
    struct Opened {
        record: Record,
        owner: Actor,
        told: Arc<Mutex<Vec<Event>>>,
        _transcripts: crate::transcripts::Transcripts,
        dir: std::path::PathBuf,
    }

    impl Drop for Opened {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn opened(name: &str) -> Opened {
        let dir = std::env::temp_dir().join(format!("pill-hub-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::clock::ManualClock::at(1_000));
        let path = dir.join("record.db");
        let owner = init(&path, "A workspace", "Its owner", clock.as_ref()).unwrap();
        let (tx, _rx) = mpsc::unbounded_channel();
        let grouping = crate::transcripts::Grouping { every: Duration::from_millis(5), most: 1_000, backlog: 10_000 };
        let transcripts =
            crate::transcripts::Transcripts::open(&dir.join("transcripts.db"), grouping, crate::outbox::Outbox::with_bound(16), tx.clone()).unwrap();
        let record =
            Record::open(&path, transcripts.said().unwrap(), clock, tx, false, pill_proto::DEFAULT_REGISTRY_NUDGE_MS, pill_record::DEFAULT_BOARD_SWEEP_MS).unwrap();
        let told: Arc<Mutex<Vec<Event>>> = Arc::default();
        let keep = told.clone();
        record.subscribe(move |events| keep.lock().unwrap().extend_from_slice(events));
        Opened { record, owner: Actor::Member { member: owner }, told, _transcripts: transcripts, dir }
    }

    /// The record's one writer held, known to be inside the hold before
    /// this returns: every command sent after waits in its queue until the
    /// sender given back is dropped.
    async fn hold_writer(record: &Record) -> std_mpsc::Sender<()> {
        let (inside, entered) = oneshot::channel();
        let (release, held) = std_mpsc::channel::<()>();
        let record = record.clone();
        tokio::spawn(async move {
            let _ = record
                .maintain(move |_| {
                    let _ = inside.send(());
                    let _ = held.recv();
                    Ok(())
                })
                .await;
        });
        tokio::time::timeout(Duration::from_secs(10), entered).await.expect("the writer held").unwrap();
        release
    }

    async fn until_queued(record: &Record, depth: usize) {
        tokio::time::timeout(Duration::from_secs(10), async {
            while record.write_queue_depth() < depth {
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("{depth} commands queued: {}", record.write_queue_depth()));
    }

    fn project(id: &str, owner: &Actor, name: &str) -> Envelope {
        Envelope::new(id, owner.clone(), Command::ProjectCreate(serde_json::from_value(serde_json::json!({ "name": name })).unwrap()))
    }

    /// A command sent as a call's (`CALL_START`, `CALL_TIMING`), in a task
    /// of its own, as the hub's tools send one.
    fn sent_by_call(record: &Record, envelope: Envelope, start: &Arc<CallStart>, timing: &Arc<CallTiming>) -> tokio::task::JoinHandle<Result<Applied, Rejected>> {
        let (record, start, timing) = (record.clone(), start.clone(), timing.clone());
        tokio::spawn(CALL_TIMING.scope(timing, CALL_START.scope(start, async move { record.apply(envelope).await })))
    }

    /// A call's start and timing as the hub's tools keep them, let in.
    fn a_call() -> (Arc<CallStart>, Arc<CallTiming>) {
        let timing = Arc::new(CallTiming::new());
        timing.admitted(Duration::ZERO, 1);
        (Arc::new(CallStart::default()), timing)
    }

    async fn is_recorded(record: &Record, id: &str) -> bool {
        let id = id.to_owned();
        record.read(move |store| store.recorded(&id)).await.unwrap()
    }

    fn told_of(told: &Mutex<Vec<Event>>, id: &str) -> usize {
        told.lock().unwrap().iter().filter(|event| matches!(&event.cause, pill_proto::Cause::Command { id: of } if of == id)).count()
    }

    /// Nothing of a call's writes is left counted in its timing: neither
    /// waiting nor being done.
    fn counted_out(timing: &CallTiming) {
        let (waiting, running, ..) = timing.counters(OpKind::Write);
        assert_eq!((waiting.load(Ordering::Acquire), running.load(Ordering::Acquire)), (0, 0), "nothing left counted");
        assert_eq!(timing.phase(), CallPhase::Handler, "back in the hub's own work");
    }

    /// The zombie command (itm_01MA6NB17KAP2V31W3AJHSYRT9): a call's command
    /// waiting in the writer's queue (`store_write_wait`) whose node gives
    /// it up is never applied once the writer comes to it: no row, no
    /// event, nothing recorded under its id, and nothing of it left counted
    /// in its call's timing. The next command is applied as ever.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_command_given_up_while_it_waits_for_the_writer_is_never_applied() {
        let o = opened("given-up-queued");
        let release = hold_writer(&o.record).await;
        let (start, timing) = a_call();
        let task = sent_by_call(&o.record, project("zombie-1", &o.owner, "Zombie"), &start, &timing);
        until_queued(&o.record, 1).await;
        assert!(!start.started(), "waiting for the writer, it has not begun");
        assert_eq!(timing.phase(), CallPhase::StoreWriteWait);
        // The node gives it up: as `Tools::cancel` does, the cancel wins
        // and its task is stopped where it stands.
        assert!(start.cancel_unstarted());
        task.abort();
        assert!(task.await.unwrap_err().is_cancelled());
        assert_eq!(o.record.write_queue_depth(), 1, "still in the writer's queue");
        drop(release);
        // A command after it: applied, so the writer has come past it.
        let control = o.record.apply(project("control-1", &o.owner, "Control")).await;
        assert!(control.is_ok(), "{control:?}");
        assert!(!is_recorded(&o.record, "zombie-1").await, "never applied");
        assert!(is_recorded(&o.record, "control-1").await);
        assert_eq!(told_of(&o.told, "zombie-1"), 0, "no event told");
        assert!(told_of(&o.told, "control-1") > 0);
        assert!(!start.started(), "it never began");
        counted_out(&timing);
        assert_eq!(o.record.write_queue_depth(), 0);
    }

    /// A call given up before its command is sent queues nothing at all:
    /// its task waits where it stands, for the stop that follows.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_call_given_up_already_queues_nothing() {
        let o = opened("given-up-before");
        let (start, timing) = a_call();
        assert!(start.cancel_unstarted());
        let task = sent_by_call(&o.record, project("early-1", &o.owner, "Early"), &start, &timing);
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(!task.is_finished(), "it waits, never sent");
        assert_eq!(o.record.write_queue_depth(), 0, "nothing queued");
        task.abort();
        o.record.barrier().await;
        assert!(!is_recorded(&o.record, "early-1").await);
        counted_out(&timing);
    }

    /// Commands taken together under one commit (a batch of a member's),
    /// one given up while they waited: it alone is skipped; the others are
    /// applied and answered as ever, each call's timing counted out.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_batch_skips_only_the_command_given_up() {
        let o = opened("given-up-batch");
        let release = hold_writer(&o.record).await;
        let calls: Vec<(Arc<CallStart>, Arc<CallTiming>)> = (0..3).map(|_| a_call()).collect();
        let tasks: Vec<_> = ["live-a", "zombie-b", "live-c"]
            .iter()
            .zip(&calls)
            .map(|(id, (start, timing))| sent_by_call(&o.record, project(id, &o.owner, id), start, timing))
            .collect();
        until_queued(&o.record, 3).await;
        let mut tasks = tasks.into_iter();
        let (a, b, c) = (tasks.next().unwrap(), tasks.next().unwrap(), tasks.next().unwrap());
        assert!(calls[1].0.cancel_unstarted());
        b.abort();
        drop(release);
        let (a, c) = (a.await.unwrap(), c.await.unwrap());
        assert!(a.is_ok() && c.is_ok(), "{a:?} {c:?}");
        assert!(calls[0].0.started() && calls[2].0.started(), "begun by the writer as it took them");
        assert!(!calls[1].0.started());
        assert!(is_recorded(&o.record, "live-a").await && is_recorded(&o.record, "live-c").await);
        assert!(!is_recorded(&o.record, "zombie-b").await, "the one given up is never applied");
        assert_eq!(told_of(&o.told, "zombie-b"), 0);
        for (_, timing) in &calls {
            counted_out(timing);
        }
        assert_eq!(o.record.write_queue_depth(), 0);
    }

    /// Once the writer took a call's command it has begun: a cancel that
    /// comes after (here, while the commit is told, on the writer itself)
    /// loses, and the command is applied and answered whole.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_cancel_after_the_writer_took_the_command_lets_it_finish() {
        let o = opened("given-up-late");
        let (start, timing) = a_call();
        let late: Arc<Mutex<Option<bool>>> = Arc::default();
        {
            let (start, late) = (start.clone(), late.clone());
            o.record.subscribe(move |events| {
                if events.iter().any(|event| matches!(&event.cause, pill_proto::Cause::Command { id } if id == "late-1")) {
                    *late.lock().unwrap() = Some(start.cancel_unstarted());
                }
            });
        }
        let release = hold_writer(&o.record).await;
        let task = sent_by_call(&o.record, project("late-1", &o.owner, "Late"), &start, &timing);
        until_queued(&o.record, 1).await;
        assert!(!start.started());
        drop(release);
        let applied = task.await.unwrap();
        assert!(applied.is_ok(), "{applied:?}");
        assert_eq!(*late.lock().unwrap(), Some(false), "the cancel lost: it had begun");
        assert!(start.started());
        assert!(is_recorded(&o.record, "late-1").await);
        counted_out(&timing);
    }

    /// A slow batch is said with its counts, its wait and run, and the
    /// names of its commands, never what they carry; a quick one is not.
    #[test]
    fn a_slow_batch_is_said_without_what_its_commands_carry() {
        let secret = "sk-live-do-not-log";
        let thread = pill_proto::ThreadId::parse("thr_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();
        let text = pill_proto::command::ThreadText { thread, text: format!("my key is {secret}"), mentions: Vec::new(), execution_target: None, draft: None };
        let member = Actor::Member { member: MemberId::parse("mem_01JD0000000000000000000001").unwrap() };
        let commands = vec![
            Envelope::new("c1", member.clone(), Command::ThreadSend(text.clone())),
            Envelope::new("c2", member, Command::ThreadSend(text)),
            Envelope::new("c3", Actor::Hub, Command::WorkspacePauseHub(Default::default())),
        ];
        let ms = Duration::from_millis;
        let timing = ApplyTiming { reduce_ms: 7, slowest_command: Some((commands[0].command.name(), 8)), ..Default::default() };
        assert_eq!(slow_apply(&commands, 0, ms(199), ms(10), &timing), None, "quick");
        let line = slow_apply(&commands, 0, ms(250), ms(10), &timing).expect("a long wait is said");
        assert!(line.starts_with("pill-hub: slow apply: count=3 given_up=0 member_count=2 wait_ms=250 run_ms=10 "), "{line}");
        assert!(line.ends_with(&format!("] phases=[reduce=7ms slowest={}:8ms]", commands[0].command.name())), "{line}");
        let send = Command::ThreadSend(pill_proto::command::ThreadText {
            thread: pill_proto::ThreadId::parse("thr_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap(),
            text: String::new(),
            mentions: Vec::new(),
            execution_target: None,
            draft: None,
        })
        .name();
        assert!(line.contains(&format!("{send}x2")), "{line}");
        assert!(!line.contains(secret) && !line.contains("my key"), "{line}");
        assert!(slow_apply(&commands, 0, ms(0), ms(200), &timing).is_some(), "a long run is said");
        // A turn wanted for a person goes with them, and is still the hub's:
        // counted among the commands, not as a member's.
        let mut with_turn = commands.clone();
        with_turn.push(Envelope::new("c4", Actor::Hub, wanted(true, false)));
        let line = slow_apply(&with_turn, 0, ms(250), ms(10), &timing).expect("a long wait is said");
        assert!(line.starts_with("pill-hub: slow apply: count=4 given_up=0 member_count=2 wait_ms=250 run_ms=10 "), "{line}");
        assert!(line.contains(&format!("{}x1", with_turn[3].command.name())), "{line}");
        let quick = slow_apply(&commands, 0, ms(300), ms(0), &ApplyTiming::default()).expect("a long wait is said");
        assert!(quick.ends_with(" phases=[all<1ms]"), "{quick}");
        // A batch whose every command was given up while it waited: said,
        // with how many.
        assert_eq!(slow_apply(&[], 2, ms(199), ms(0), &ApplyTiming::default()), None, "a quick skip says nothing");
        let skipped = slow_apply(&[], 2, ms(400), ms(0), &ApplyTiming::default()).expect("a long wait is said");
        assert!(skipped.starts_with("pill-hub: slow apply: count=0 given_up=2 member_count=0 wait_ms=400 run_ms=0 commands=[]"), "{skipped}");
        assert_eq!(slow_job("tick", ms(199), ""), None);
        let tick = TickTiming {
            hub: pill_record::HubTickTiming { age_notices_ms: 180, ..Default::default() },
            commit_ms: 21,
            ..Default::default()
        };
        assert_eq!(slow_tick(ms(199), 3, &tick), None, "a quick tick says nothing");
        assert_eq!(slow_tick(ms(201), 3, &tick).as_deref(), Some("pill-hub: slow tick: run_ms=201 events=3 phases=[age_notices=180ms commit=21ms]"));
        assert_eq!(slow_tick(ms(200), 0, &TickTiming::default()).as_deref(), Some("pill-hub: slow tick: run_ms=200 events=0 phases=[all<1ms]"));
        assert_eq!(slow_job("prune", ms(250), "pruned=7").as_deref(), Some("pill-hub: slow prune: run_ms=250 pruned=7"));
    }

    /// A record of its own in a fresh folder, for the read tests.
    fn a_record(name: &str) -> (Record, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("pill-hub-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::clock::ManualClock::at(1_000));
        let path = dir.join("record.db");
        init(&path, "A workspace", "Its owner", clock.as_ref()).unwrap();
        (open_at(&dir, &path, clock), dir)
    }

    /// `count` shared reads that hold their readers until `held` is let go,
    /// and how many have begun.
    fn holding(record: &Record, count: usize, held: &Arc<std::sync::atomic::AtomicBool>) -> (Vec<tokio::task::JoinHandle<Result<(), RecordError>>>, Arc<AtomicUsize>) {
        let inside = Arc::new(AtomicUsize::new(0));
        let reads = (0..count)
            .map(|_| {
                let (record, held, inside) = (record.clone(), held.clone(), inside.clone());
                tokio::spawn(async move {
                    record
                        .read(move |_| {
                            inside.fetch_add(1, Ordering::SeqCst);
                            while held.load(Ordering::SeqCst) {
                                std::thread::sleep(Duration::from_millis(5));
                            }
                            Ok(())
                        })
                        .await
                })
            })
            .collect();
        (reads, inside)
    }

    async fn until(what: &str, done: impl Fn() -> bool) {
        let by = Instant::now() + Duration::from_secs(10);
        while !done() && Instant::now() < by {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert!(done(), "{what}");
    }

    /// Latency Wave A3 (Review 1 P2-1): with readers free, a read
    /// `read_within_wait` hands over is begun at once and waited for to its
    /// end, however much longer than its wait it runs.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_read_begun_within_its_wait_is_read_to_its_end() {
        let (record, dir) = a_record("within-wait-free");
        let began = Instant::now();
        let read = record
            .read_within_wait(Duration::from_millis(200), |_| {
                std::thread::sleep(Duration::from_millis(300));
                Ok(7)
            })
            .await
            .unwrap();
        assert_eq!(read, WithinWait::Read(7), "never cut off part way");
        assert!(began.elapsed() >= Duration::from_millis(300), "{:?}", began.elapsed());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Every shared reader held: a read no reader takes within its wait is
    /// let go (`WithinWait::TimedOut` after the wait), and a reader that comes to it
    /// once free skips it: it never runs.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_read_no_reader_takes_within_its_wait_is_let_go_and_never_run() {
        let (record, dir) = a_record("within-wait-held");
        let held = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let (reads, inside) = holding(&record, record.readers(), &held);
        until("every shared reader held", || inside.load(Ordering::SeqCst) == record.readers()).await;
        assert!(record.read_queue_depth() < record.readers(), "the premise: the queue is not backed up");
        let ran = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let began = Instant::now();
        let flag = ran.clone();
        let read = record
            .read_within_wait(Duration::from_millis(200), move |_| {
                flag.store(true, Ordering::SeqCst);
                Ok(())
            })
            .await
            .unwrap();
        let waited = began.elapsed();
        assert_eq!(read, WithinWait::TimedOut, "not begun in time: let go");
        assert!(waited >= Duration::from_millis(200) && waited < Duration::from_secs(5), "{waited:?}");
        held.store(false, Ordering::SeqCst);
        for read in reads {
            read.await.unwrap().unwrap();
        }
        // A read behind it on each reader: the one let go has been taken
        // from the queue, and skipped.
        for _ in 0..record.readers() {
            record.read(|_| Ok(())).await.unwrap();
        }
        assert_eq!(record.read_queue_depth(), 0);
        assert!(!ran.load(Ordering::SeqCst), "the read let go never ran");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Every shared reader held and as many reads again waiting: a read is
    /// not queued at all, and answered at once (`WithinWait::BackedUp`).
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_read_behind_a_backed_up_queue_is_not_queued() {
        let (record, dir) = a_record("within-wait-backed-up");
        let (held, reads) = record.hold_every_shared_reader().await;
        let depth = record.read_queue_depth();
        let ran = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = ran.clone();
        let began = Instant::now();
        let read = record
            .read_within_wait(Duration::from_millis(200), move |_| {
                flag.store(true, Ordering::SeqCst);
                Ok(())
            })
            .await
            .unwrap();
        let waited = began.elapsed();
        assert_eq!(read, WithinWait::BackedUp, "never queued: answered at once");
        assert!(waited < Duration::from_millis(50), "{waited:?}");
        assert_eq!(record.read_queue_depth(), depth, "never queued");
        held.store(false, Ordering::SeqCst);
        for read in reads {
            read.await.unwrap().unwrap();
        }
        assert!(!ran.load(Ordering::SeqCst));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Phase 3a P2-1b: a command sent with `hub_while` whose call is given
    /// up while it waits in the writer's queue, behind an earlier write, is
    /// never applied (`Ok(None)`): the store is as the earlier write left
    /// it, and its id is not kept as done, so the same id sent again is
    /// applied afresh. Given up before it is sent, it is never queued.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_command_given_up_while_queued_is_never_applied() {
        let dir = std::env::temp_dir().join(format!("pill-hub-hub-while-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::clock::ManualClock::at(1_800_000_000_000));
        let path = dir.join("record.db");
        let owner = init(&path, "A workspace", "Its owner", clock.as_ref()).unwrap();
        let record = open_at(&dir, &path, clock);
        let me = Actor::Member { member: owner };
        let send = |id: &str, name: &str, args: serde_json::Value| {
            let command: Command = serde_json::from_value(serde_json::json!({ "name": name, "args": args })).unwrap();
            let (record, me, id) = (record.clone(), me.clone(), id.to_owned());
            async move { record.apply(Envelope::new(id, me, command)).await.unwrap() }
        };
        let made = |applied: Applied| match applied.output {
            pill_proto::Output::Created { row } => row.id,
            other => panic!("{other:?}"),
        };
        let project = made(send("p", "project.create", serde_json::json!({ "name": "Ops" })).await);
        let thread: pill_proto::ThreadId = made(send("t", "thread.create", serde_json::json!({ "project": project, "title": "Worker" })).await).parse().unwrap();
        let holds = |holds_work: bool| Command::HubThreadHoldsWork(pill_proto::command::ThreadHoldsWork { thread: thread.clone(), holds_work, drains: false, sandbox_provider: None, sandbox_workspace: None });
        let holds_work = |record: Record, thread: pill_proto::ThreadId| async move { record.read(move |s| s.find::<pill_proto::Thread>(thread.as_str())).await.unwrap().unwrap().holds_work };

        // Given up before it is sent: answered at once, never queued.
        let (give_up, given_up) = watch::channel(true);
        assert_eq!(record.hub_while("while-0", holds(true), given_up).await.map(|a| a.is_some()), Ok(false));
        assert!(!holds_work(record.clone(), thread.clone()).await);

        // The writer held busy; an earlier write queued; then this one.
        let held = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let inside = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (h, i) = (held.clone(), inside.clone());
        let blocker = {
            let record = record.clone();
            tokio::spawn(async move {
                record
                    .maintain(move |_| {
                        i.store(true, Ordering::SeqCst);
                        while h.load(Ordering::SeqCst) {
                            std::thread::sleep(Duration::from_millis(5));
                        }
                        Ok(())
                    })
                    .await
            })
        };
        until("the writer held", || inside.load(Ordering::SeqCst)).await;
        let earlier = {
            let (record, command) = (record.clone(), holds(true));
            tokio::spawn(async move { record.hub("earlier", command).await })
        };
        until("the earlier write queued", || record.write_queue_depth() == 1).await;
        drop(give_up);
        let (give_up, given_up) = watch::channel(false);
        let skipped = {
            let (record, command) = (record.clone(), holds(false));
            tokio::spawn(async move { record.hub_while("while-1", command, given_up).await })
        };
        until("queued behind it", || record.write_queue_depth() == 2).await;
        give_up.send_replace(true);
        held.store(false, Ordering::SeqCst);
        blocker.await.unwrap().unwrap();
        assert!(matches!(earlier.await.unwrap().map(|a| a.output), Ok(pill_proto::Output::Done)), "the earlier write applied");
        assert_eq!(skipped.await.unwrap().map(|a| a.is_some()), Ok(false), "given up while queued: never applied");
        assert_eq!(record.write_queue_depth(), 0);
        assert!(holds_work(record.clone(), thread.clone()).await, "the store as the earlier write left it");

        // Its id was not kept as done: the same id again is applied afresh.
        let again = record.hub("while-1", holds(false)).await.unwrap();
        assert!(!again.replayed && matches!(again.output, pill_proto::Output::Done), "{again:?}");
        assert!(!holds_work(record.clone(), thread.clone()).await);
        // Not given up: applied and answered as `hub` would.
        let (_keep, open) = watch::channel(false);
        let applied = record.hub_while("while-2", holds(true), open).await.unwrap().expect("applied");
        assert!(matches!(applied.output, pill_proto::Output::Done), "{applied:?}");
        assert!(holds_work(record.clone(), thread).await);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Phase 3a blind audit m4: a `hub_while` command queued before a freeze
    /// began, taken after it: given up meanwhile it is skipped (`Ok(None)`),
    /// never refused as frozen out; not given up, it is refused.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_command_given_up_behind_a_freeze_is_skipped_not_refused() {
        let (record, dir) = a_record("hub-while-frozen");
        let held = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let inside = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let blocker = {
            let (record, held, inside) = (record.clone(), held.clone(), inside.clone());
            tokio::spawn(async move {
                record
                    .maintain(move |_| {
                        inside.store(true, Ordering::SeqCst);
                        while held.load(Ordering::SeqCst) {
                            std::thread::sleep(Duration::from_millis(5));
                        }
                        Ok(())
                    })
                    .await
            })
        };
        until("the writer held", || inside.load(Ordering::SeqCst)).await;
        let send = |id: &'static str, given_up: watch::Receiver<bool>| {
            let record = record.clone();
            let thread = pill_proto::ThreadId::parse("thr_01JD0000000000000000000001").unwrap();
            let command = Command::HubThreadHoldsWork(pill_proto::command::ThreadHoldsWork { thread, holds_work: true, drains: false, sandbox_provider: None, sandbox_workspace: None });
            tokio::spawn(async move { record.hub_while(id, command, given_up).await })
        };
        let (give_up, given_up) = watch::channel(false);
        let (_keep, waited_for) = watch::channel(false);
        let skipped = send("given-up", given_up);
        let refused = send("waited-for", waited_for);
        until("both queued", || record.write_queue_depth() == 2).await;
        let freeze = {
            let record = record.clone();
            tokio::spawn(async move { record.freeze(true).await })
        };
        until("frozen", || record.is_frozen()).await;
        give_up.send_replace(true);
        held.store(false, Ordering::SeqCst);
        blocker.await.unwrap().unwrap();
        freeze.await.unwrap();
        assert_eq!(skipped.await.unwrap().map(|applied| applied.is_some()), Ok(false), "given up: skipped");
        let refused = refused.await.unwrap();
        assert!(refused.as_ref().is_err_and(is_frozen_out), "{refused:?}");
        assert_eq!(record.write_queue_depth(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Review 1 N3: `read_fast` names the line that called it, not one inside
    /// the record (`#[track_caller]` through it and `fast_read_caller`), and
    /// reads as it did.
    #[tokio::test]
    async fn read_fast_names_the_line_that_called_it() {
        let (record, dir) = a_record("fast-caller");
        let (line, read) = (line!(), record.read_fast(|_| Ok(5)));
        let caller = LAST_FAST_CALLER.with(std::cell::Cell::get).expect("a caller taken");
        assert_eq!(caller.line(), line, "{caller}");
        assert!(caller.file().ends_with("record.rs"), "{caller}");
        assert_eq!(read.await.unwrap(), 5);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A read its caller's thread waits for is answered on a runtime of one
    /// thread, says an error as it was, and is given up when no reader is
    /// free in time: never run later, nobody being there to tell.
    #[tokio::test]
    async fn a_read_waited_for_in_place_answers_or_gives_up() {
        let (record, dir) = a_record("read-now");
        assert_eq!(record.read_now(|_| Ok(5)).unwrap(), 5);
        let held = Arc::new(AtomicBool::new(true));
        // Every one of the fast readers, and as many more behind them.
        for _ in 0..FAST_READERS * 2 {
            let (reading, held) = (record.clone(), held.clone());
            tokio::spawn(async move {
                let _ = reading
                    .read_fast(move |_| {
                        while held.load(Ordering::SeqCst) {
                            std::thread::sleep(Duration::from_millis(1));
                        }
                        Ok(())
                    })
                    .await;
            });
        }
        tokio::task::yield_now().await;
        let ran = Arc::new(AtomicBool::new(false));
        let late = ran.clone();
        let began = Instant::now();
        let read = record.read_now(move |_| {
            late.store(true, Ordering::SeqCst);
            Ok(())
        });
        assert!(read.is_err(), "no reader was free");
        assert!(began.elapsed() >= READ_NOW_MOST);
        held.store(false, Ordering::SeqCst);
        // Behind it in the same queue.
        record.read_fast(|_| Ok(())).await.unwrap();
        assert!(!ran.load(Ordering::SeqCst), "given up: skipped");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Latency Wave A3: a short read that waited or ran 50 ms or more is
    /// said with where it was called from, and never what it read; a
    /// quicker one says nothing.
    #[test]
    fn a_slow_fast_read_is_said_with_its_caller() {
        let ms = Duration::from_millis;
        let here = std::panic::Location::caller();
        let at = format!("caller={}:{}", here.file(), here.line());
        assert_eq!(SLOW_FAST_READ_MS, 50);
        assert_eq!(slow_fast_read(ms(49), ms(49), here), None, "quick");
        assert_eq!(slow_fast_read(ms(0), ms(0), here), None);
        assert_eq!(slow_fast_read(ms(50), ms(3), here), Some(format!("pill-hub: slow fast read: wait_ms=50 run_ms=3 {at}")), "a long wait");
        assert_eq!(slow_fast_read(ms(2), ms(75), here), Some(format!("pill-hub: slow fast read: wait_ms=2 run_ms=75 {at}")), "a long run");
        let line = slow_fast_read(ms(120), ms(90), here).expect("both long");
        assert!(line.ends_with(&at) && line.contains("record.rs:"), "{line}");
    }

    /// A project's board generation moves on with its own board alone (a
    /// channel, a post, a label, a task and its claim), never with another
    /// project's board or a commit that is no board's; those following the
    /// boards are told only when one moves.
    #[tokio::test]
    async fn a_projects_board_generation_moves_with_its_own_board_alone() {
        let dir = std::env::temp_dir().join(format!("pill-hub-board-gen-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::clock::ManualClock::at(1_000));
        let path = dir.join("record.db");
        let owner = init(&path, "A workspace", "Its owner", clock.as_ref()).unwrap();
        let record = open_at(&dir, &path, clock);
        let me = Actor::Member { member: owner };
        let made = AtomicUsize::new(0);
        let apply_as = |actor: &Actor, name: &str, args: serde_json::Value| {
            let id = format!("board-gen-{}", made.fetch_add(1, Ordering::Relaxed));
            let command: Command = serde_json::from_value(serde_json::json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}"));
            let (record, actor) = (&record, actor.clone());
            async move { record.apply(Envelope::new(id, actor, command)).await.unwrap_or_else(|why| panic!("{why:?}")) }
        };
        let apply = |name: &str, args: serde_json::Value| apply_as(&me, name, args);
        let project = |applied: Applied| match applied.output {
            pill_proto::Output::Created { row } => ProjectId::parse(&row.id).unwrap(),
            other => panic!("{other:?}"),
        };
        let a = project(apply("project.create", serde_json::json!({ "name": "Alpha" })).await);
        let b = project(apply("project.create", serde_json::json!({ "name": "Beta" })).await);
        // The board takes posts from agents alone: one in each project.
        let agent = |applied: Applied| match applied.output {
            pill_proto::Output::Created { row } => Actor::Thread { thread: row.id.parse().unwrap() },
            other => panic!("{other:?}"),
        };
        let in_a = agent(apply("thread.create", serde_json::json!({ "project": a, "title": "Alpha's agent" })).await);
        let in_b = agent(apply("thread.create", serde_json::json!({ "project": b, "title": "Beta's agent" })).await);
        let mut follow = record.follow_board();
        follow.borrow_and_update();
        let (a0, b0) = (record.board_gen(&a), record.board_gen(&b));

        // No board's: neither moves, and nobody is told.
        apply("thread.create", serde_json::json!({ "project": a, "title": "Builds" })).await;
        record.tick();
        record.maintain(|_| Ok(())).await.unwrap();
        assert_eq!((record.board_gen(&a), record.board_gen(&b)), (a0, b0));
        assert!(!follow.has_changed().unwrap(), "no board moved");

        // Each of Alpha's board's changes moves Alpha's alone.
        let mut last = a0;
        let mut moved = |what: &str, follow: &mut watch::Receiver<u64>| {
            let now = record.board_gen(&a);
            assert_ne!(now, last, "{what} moved Alpha's board");
            assert_eq!(record.board_gen(&b), b0, "{what} left Beta's");
            assert!(follow.has_changed().unwrap(), "{what} was told");
            follow.borrow_and_update();
            last = now;
        };
        apply("board.create_channel", serde_json::json!({ "project": a, "path": "dev/hub" })).await;
        moved("a channel", &mut follow);
        let posted = apply_as(&in_a, "board.post", serde_json::json!({ "project": a, "channel": "dev/hub", "body": "The plan" })).await;
        moved("a post", &mut follow);
        let seq = match posted.output {
            pill_proto::Output::Board { board } => board.seq.expect("a seq"),
            other => panic!("{other:?}"),
        };
        apply_as(&in_a, "board.label", serde_json::json!({ "project": a, "seq": seq, "set": { "kind": "plan" } })).await;
        moved("a label", &mut follow);
        apply("board.task_create", serde_json::json!({ "project": a, "channel": "dev/hub", "text": "Sweep" })).await;
        moved("a task", &mut follow);

        // Beta's board moves Beta's alone.
        apply("board.create_channel", serde_json::json!({ "project": b, "path": "dev/hub" })).await;
        apply_as(&in_b, "board.post", serde_json::json!({ "project": b, "channel": "dev/hub", "body": "Beta's" })).await;
        assert_eq!(record.board_gen(&a), last, "Beta's board left Alpha's");
        assert_ne!(record.board_gen(&b), b0, "Beta's board moved Beta's");
        drop(record);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A short read that ran past what the fast readers are for is counted.
    #[tokio::test]
    async fn a_slow_fast_read_is_counted() {
        let (record, dir) = a_record("slow-fast-count");
        let before = record.slow_fast_read_count();
        record
            .read_fast(|_| {
                std::thread::sleep(Duration::from_millis(SLOW_FAST_READ_MS as u64 + 20));
                Ok(())
            })
            .await
            .unwrap();
        assert!(record.slow_fast_read_count() > before, "the slow read was counted");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
