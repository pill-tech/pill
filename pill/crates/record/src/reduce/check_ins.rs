//! What the hub keeps of its hidden Hive workers (check-ins, and the workers
//! for one item or outcome), as they age.
//!
//! The hub opens a fresh hidden worker for every check-in and every event it
//! reacts to: a busy project makes a hundred and more a day. One whose turn
//! ends cleanly with nothing left in it is archived at once
//! (`run::archive_done_check_in`); without this sweep the rest would stay for
//! ever:
//!
//! - **Idle past its grace.** One whose last turn failed or was cut short, or
//!   that ended holding something since let go of (a claim that lapsed), and
//!   that has done nothing since for [`CheckInRetention::idle_grace`], is
//!   archived. What the hub told it and no turn took is told on to the
//!   project's Hive once every worker of the sweep is archived, while it is
//!   recent (within [`CheckInRetention::kept_for`]) and not about an item
//!   that is closed. One its project's stop parked goes too, whether it
//!   ever ran or not, once its project is active again and nothing waits in
//!   it: starting a project wakes only the parked threads with a message
//!   waiting, so nothing else would ever end it.
//! - **Archived past its retention.** An archived one older than
//!   [`CheckInRetention::kept_for`] (counted from when it was archived, or
//!   last did anything since), or past the newest
//!   [`CheckInRetention::kept_most`] of its project, is removed as
//!   `thread.remove` removes a thread: its node takes away its folder, and the
//!   row leaves what every client and every read of all threads holds. The
//!   newest stay to be looked into. A helper or hand-off under it that is not
//!   hidden stays as it is. Its transcript stays in the hub's log for now;
//!   pruning the hub's transcripts is its own work.
//!
//! Neither touches one that anything could still come back to
//! (`run::check_in_holds`: an open ask of its own or put to it, an item it
//! holds, a board watch or schedule, a wake, a job of its own or whose end
//! wakes it still queued or running, a question to a peer, a live routine
//! that turns in it), one a thread it started (a helper, a hand-off, a
//! worker it delegated) of which is still at work or holds any of those, one
//! a member or another thread wrote in, nor any thread that is not a hidden
//! hub worker. Each sweep does at most [`CheckInRetention::at_most`] of
//! each, oldest first, so a backlog is worked through in short ticks.

use std::collections::HashSet;

use pill_proto::*;

use rusqlite::types::Value as Sql;
use serde_json::json;

use crate::ctx::{self, Ctx, R};
use crate::hub;

/// An hour.
const HOUR: Millis = 60 * 60 * 1000;

/// How long the hub keeps its hidden Hive workers, and how many it lets go of
/// at once. `None` turns a part off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CheckInRetention {
    /// How long a hidden worker whose last turn is over (failed, cut short,
    /// or ended holding what it has since let go of) may sit idle before it
    /// is archived.
    pub idle_grace: Option<Millis>,
    /// How long an archived hidden worker is kept, from when it was archived
    /// or last did anything since. What an idle one was told is told on only
    /// while it is this recent ([`CHECK_INS_KEPT_FOR`] when `None`).
    pub kept_for: Option<Millis>,
    /// How many archived hidden workers a project keeps at most, the newest.
    pub kept_most: Option<usize>,
    /// The most a sweep archives, and the most it removes.
    pub at_most: usize,
}

/// Six hours: well past any retry or wait a turn is held for before it fails.
pub const CHECK_IN_IDLE_GRACE: Millis = 6 * HOUR;

/// Two days of archived check-ins kept to be looked into.
pub const CHECK_INS_KEPT_FOR: Millis = 48 * HOUR;

/// At most this many archived check-ins a project keeps, whatever their age.
pub const CHECK_INS_KEPT_MOST: usize = 200;

/// The most a sweep archives, and the most it removes.
pub const CHECK_INS_SWEPT_MOST: usize = 25;

impl Default for CheckInRetention {
    fn default() -> Self {
        CheckInRetention {
            idle_grace: Some(CHECK_IN_IDLE_GRACE),
            kept_for: Some(CHECK_INS_KEPT_FOR),
            kept_most: Some(CHECK_INS_KEPT_MOST),
            at_most: CHECK_INS_SWEPT_MOST,
        }
    }
}

/// The longest line told on from a worker archived idle, its end marked
/// [`TRUNCATED`] when cut.
const CARRIED_MOST: usize = 4_000;

/// How a line told on from a worker archived idle starts, then its id, then
/// [`CARRIED_SAID`], then what it was told.
const CARRIED_FROM: &str = "Told to an earlier check-in (";

/// What follows the archived worker's id in a line told on from it.
const CARRIED_SAID: &str = ") that stopped before it took it: ";

/// The end of a line told on that was cut at [`CARRIED_MOST`].
const TRUNCATED: &str = "… (truncated)";

/// Archives the hub's idle hidden workers and removes the archived ones past
/// their retention, as `keep` says. Run from the tick, every few minutes.
pub(crate) fn sweep(ctx: &mut Ctx, keep: &CheckInRetention) -> R<()> {
    let removing = keep.kept_for.is_some() || keep.kept_most.is_some();
    if keep.at_most == 0 || (keep.idle_grace.is_none() && !removing) {
        return Ok(());
    }
    let holds = Holds::read(ctx)?;
    let mut archived = HashSet::new();
    if let Some(grace) = keep.idle_grace {
        archived = archive_idle(ctx, &holds, grace, keep.kept_for.unwrap_or(CHECK_INS_KEPT_FOR), keep.at_most)?;
    }
    if removing {
        remove_aged(ctx, &holds, keep, &archived)?;
    }
    Ok(())
}

/// What keeps a hidden worker that is read across all threads and routines,
/// read once for a sweep rather than once for each worker: the threads with
/// a question to a peer not answered yet, and those a live routine turns
/// in. What one worker holds of its own is read by its id
/// ([`super::run::check_in_holds_own`]), and the threads it started by the
/// index on their starter ([`super::run::started_child_at_work`]).
struct Holds {
    peer_askers: HashSet<ThreadId>,
    routines: HashSet<ThreadId>,
}

impl Holds {
    fn read(ctx: &Ctx) -> R<Holds> {
        Ok(Holds {
            peer_askers: super::run::peer_askers(ctx)?,
            routines: super::cascade::routine_threads(ctx.conn)?,
        })
    }

    /// Whether anything could still come back to the thread
    /// (`run::check_in_holds`), read with what the sweep read once.
    fn holds(&self, ctx: &Ctx, thread: &ThreadId) -> R<bool> {
        Ok(self.peer_askers.contains(thread) || self.routines.contains(thread) || super::run::check_in_holds_own(ctx, thread)?)
    }

    /// Whether anything keeps a hidden worker: what could still come back to
    /// it, or a thread it started at work.
    fn keep(&self, ctx: &Ctx, row: &Thread) -> R<bool> {
        let mut seen = HashSet::from([row.id.clone()]);
        Ok(self.holds(ctx, &row.id)? || self.child_at_work(ctx, &row.id, &mut seen)?)
    }

    /// Whether a thread the worker started (a helper, a hand-off, a worker
    /// it delegated), or one of theirs, is still at work: running or waiting
    /// to, with a message or an answer waiting for it, holding work, or
    /// holding anything that could come back to it (a job under way among
    /// them). An idle one that holds nothing keeps nothing: one not hidden
    /// stays as it is when the worker goes, a hidden one goes with it.
    fn child_at_work(&self, ctx: &Ctx, parent: &ThreadId, seen: &mut HashSet<ThreadId>) -> R<bool> {
        super::run::started_child_at_work(ctx, parent, seen, &|thread| self.holds(ctx, thread))
    }
}

/// Whether the thread waits in the queue for a turn.
pub(crate) fn queued(ctx: &Ctx, thread: &ThreadId) -> R<bool> {
    Ok(ctx.get::<QueueEntry>(&Runner::Thread { thread: thread.clone() }.key())?.is_some())
}

/// When a thread last did anything: its last turn's end, the start of the
/// one it runs, its last progress, the last message queued for it, or when
/// it was made. One at rest whose last turn failed is never kept alive by
/// what it is told since (lines folded into it move their time on, and it
/// may never take them up): it ages from that turn on, so it is archived on
/// time and what it was told goes on to a fresh worker.
fn last_active(row: &Thread) -> Millis {
    let failed = crate::check_in_ops::failed_turn(row).is_some();
    let queued = if failed { None } else { row.queued.iter().map(|m| m.at).max() };
    [row.last_turn.as_ref().map(|turn| turn.at), row.running_since, row.last_at, queued]
        .into_iter()
        .flatten()
        .max()
        .unwrap_or_else(|| row.id.made_at())
}

/// When the thread was last archived, brought back or parked, as the
/// record's history says.
fn put_away_at(ctx: &Ctx, thread: &ThreadId) -> R<Option<Millis>> {
    Ok(ctx
        .conn
        .prepare_cached(
            "SELECT MAX(at) FROM events WHERE row_kind = ?1 AND row_id = ?2 AND kind IN (?3, ?4, ?5)",
        )?
        .query_row(
            [
                RowKind::Thread.as_str(),
                thread.as_str(),
                EventKind::ThreadArchived.as_str(),
                EventKind::ThreadUnarchived.as_str(),
                EventKind::ThreadParked.as_str(),
            ],
            |found| found.get::<_, Option<i64>>(0),
        )?)
}

/// A line told on from a worker archived idle that was itself told on from
/// an earlier one, unwrapped to what was told, so a chain of them never
/// nests and the words that matter are never the ones cut.
fn unwrapped(mut line: &str) -> &str {
    while let Some(rest) = line.strip_prefix(CARRIED_FROM) {
        match rest.find(CARRIED_SAID) {
            Some(at) => line = &rest[at + CARRIED_SAID.len()..],
            None => break,
        }
    }
    line
}

/// What only the hub wrote in a hidden worker's queue says, line by line:
/// the lines it was told, without the standing lines and summaries a fresh
/// worker of its scope is told again anyway (`hub::standing_line`). None:
/// something waits in it that the hub did not write (a member's message, a
/// peer's question or answer), or a message with files (an ask answered
/// with files): only its words would be told on, so it is kept, files and
/// all, rather than archived without them. Grouped by what each message was
/// told as ([`ToldAs`]), a fresh group each time that changes, so they stay
/// in the order they were told and each goes on as it was:
/// never a routine's line in a turn of no routine's, nor the project's
/// unrelated work in a routine's; and one that goes back to the hub's local
/// key still does, and marks no other.
/// A group with no line left is left out.
fn hubs_lines(ctx: &Ctx, row: &Thread) -> R<Option<Vec<Marked>>> {
    if !row.queued.iter().all(hubs_own) {
        return Ok(None);
    }
    let of = Teller::read(ctx, row)?;
    let mut groups: Vec<Marked> = Vec::new();
    for message in &row.queued {
        message_lines(&of, message, group_of(&mut groups, message));
    }
    groups.retain(|(_, lines)| !lines.is_empty());
    Ok(Some(groups))
}

/// The worker whose lines are told on: its id, its scope, and the titles of
/// the asks it raised itself.
struct Teller {
    id: ThreadId,
    scope: Option<ReactionScope>,
    asks: Vec<String>,
}

impl Teller {
    /// The asks through the index on their thread, only where anything waits
    /// to be told on.
    fn read(ctx: &Ctx, row: &Thread) -> R<Teller> {
        let asks = if row.queued.is_empty() { Vec::new() } else { ctx.list::<Ask>("thread = ?", &[Sql::Text(row.id.to_string())])? };
        Ok(Teller { id: row.id.clone(), scope: hub::worker_scope(row), asks: asks.into_iter().map(|ask| ask.title).collect() })
    }

    /// Whether `line` tells the worker an answer to an ask of its own, or
    /// that one no longer holds: not one told in another's place, which says
    /// whose it was ahead of the ask's title.
    fn of_its_ask(&self, line: &str) -> bool {
        use super::ask::{tells_answer, undoes_answer};
        let elsewhere = line.split('\u{201c}').next().is_some_and(|ahead| ahead.contains(hub::EARLIER));
        !elsewhere && self.asks.iter().any(|title| tells_answer(line, title) || undoes_answer(line, title))
    }
}

/// What a line was told as: the routine's run it was (or none), and whether
/// it goes back to the hub's local key ([`QueuedMessage::local_key`]).
pub(crate) type ToldAs = (Option<RoutineId>, bool);

/// Lines, as what they were told as.
type Marked = (ToldAs, Vec<String>);

/// The lines of the last of `groups` when it was told as `message` was, else
/// those of a fresh one at the end: never an earlier group's, which would
/// put a line ahead of what was told between.
fn group_of<'a>(groups: &'a mut Vec<Marked>, message: &QueuedMessage) -> &'a mut Vec<String> {
    let told_as = (message.from_routine.clone(), message.local_key);
    if groups.last().is_none_or(|(last, _)| *last != told_as) {
        groups.push((told_as, Vec::new()));
    }
    let last = groups.len() - 1;
    &mut groups[last].1
}

/// Whether a queued message is the hub's alone: written by it, with no files.
fn hubs_own(message: &QueuedMessage) -> bool {
    matches!(message.by, Actor::Hub) && message.attachments.is_empty()
}

/// The lines a message the hub wrote to the worker `of` says, each once,
/// added to `lines`: never a standing line or summary a fresh worker of its
/// scope is told again anyway, and a line told on before unwrapped to what
/// was told. One said again counts where it was said last: answered, taken
/// back and answered again, what stands is still heard last. One of an ask
/// of the worker's own says whose it was (`hub::for_earlier`), which stays
/// however often it is told on, so the answer is found once undone.
fn message_lines(of: &Teller, message: &QueuedMessage, lines: &mut Vec<String>) {
    let told: Vec<&str> = message.text.lines().filter_map(|l| l.strip_prefix("- ")).collect();
    let said: Vec<&str> = if told.is_empty() { vec![message.text.trim()] } else { told };
    for line in said {
        // One line each, however the hub wrote it.
        let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
        let told = unwrapped(&line);
        if told.is_empty() || hub::standing_line(of.scope.as_ref(), told) {
            continue;
        }
        // One unwrapped was told to an earlier worker, of its own asks.
        let told = if told.len() == line.len() && of.of_its_ask(told) { format!("{}{told}", hub::for_earlier(&of.id)) } else { told.to_owned() };
        lines.retain(|had| *had != told);
        lines.push(told);
    }
}

/// Why a hidden worker superseded by a fresh one of its scope is archived.
pub(crate) const SUPERSEDED: &str = "superseded: its last turn failed and a fresh worker of its scope opened";

/// Retires a hidden worker at rest whose last turn failed, as a fresh one
/// of its scope opens: what waits in it would otherwise run once its
/// harness has room again (a refused turn is tried again then, and on every
/// hub start), beside the fresh one, on what it was told before. What it was
/// told, standing lines aside, is given back as one line for the fresh one
/// to be told. One that nothing holds, waiting only on what the hub wrote,
/// is archived. One that holds anything (an ask, an item, a watch, a
/// helper at work) or has a message the hub did not write stays: only the
/// hub's own messages are taken off its queue. One line for each group of
/// what it was told ([`hubs_lines`]), with what it was told as.
pub(crate) fn retire_failed(ctx: &mut Ctx, mut row: Thread) -> R<Vec<(ToldAs, String)>> {
    let at_rest = row.turn.is_none()
        && row.cut_for.is_none()
        && row.waiting_on.is_none()
        && row.waits_on_helpers.is_empty()
        && !row.helper_wait_indefinite
        && !queued(ctx, &row.id)?;
    if at_rest && !super::run::check_in_holds(ctx, &row)? && !helper_live(ctx, &row.id)? {
        if let Some(groups) = hubs_lines(ctx, &row)? {
            let id = row.id.clone();
            super::run::archive_idle_check_in(ctx, row, SUPERSEDED)?;
            return Ok(carried_each(&id, groups));
        }
    }
    let of = Teller::read(ctx, &row)?;
    let mut groups: Vec<Marked> = Vec::new();
    let mut taken = Vec::new();
    row.queued.retain(|message| {
        if !hubs_own(message) {
            return true;
        }
        message_lines(&of, message, group_of(&mut groups, message));
        taken.push(message.id.clone());
        false
    });
    if taken.is_empty() {
        return Ok(Vec::new());
    }
    if row.cut_for.as_ref().is_some_and(|cut| cut.message.as_ref().is_some_and(|m| taken.contains(m))) {
        row.cut_for = None;
    }
    // A turn that waits is for what heads its queue now.
    super::run::put_queue_changed(ctx, &mut row)?;
    for message in taken {
        ctx.emit(EventKind::ThreadQueuedCancelled, ctx::row_ref(&row), json!({ "message": message, "why": SUPERSEDED }));
    }
    Ok(carried_each(&row.id, groups))
}

/// Each group's lines told on in one line ([`carried`]), with what it was
/// told as: a group with none left out.
fn carried_each(from: &ThreadId, groups: Vec<Marked>) -> Vec<(ToldAs, String)> {
    groups.into_iter().filter(|(_, lines)| !lines.is_empty()).map(|(told_as, lines)| (told_as, carried(from, &lines))).collect()
}

/// Whether a helper under the thread is still live (not archived): it keeps
/// the thread, which is then never archived as superseded.
pub(crate) fn helper_live(ctx: &Ctx, parent: &ThreadId) -> R<bool> {
    Ok(ctx.count(RowKind::Thread, HELPER_LIVE, &[Sql::Text(parent.to_string())])? > 0)
}

/// [`helper_live`]'s filter, the parent bound to `?`: found through the
/// index on a thread's parent (`schema::THREAD_PARENT`, written exactly
/// so), never by reading every thread.
pub(crate) const HELPER_LIVE: &str =
    "json_extract(body, '$.parent.thread') = ? AND json_extract(body, '$.parent.as') = 'helper' AND state != 'archived'";

/// How a line told on from the worker `from` starts ([`carried`]), and so how
/// one is known since (`hub::correct_told`).
pub(crate) fn carried_from(from: &ThreadId) -> String {
    format!("{CARRIED_FROM}{from}{CARRIED_SAID}")
}

/// The one line `lines` are told on in, from the worker `from`: at most
/// [`CARRIED_MOST`] characters, marked where it was cut.
fn carried(from: &ThreadId, lines: &[String]) -> String {
    let said = format!("{}{}", carried_from(from), lines.join("; "));
    if said.chars().count() <= CARRIED_MOST {
        return said;
    }
    let kept: String = said.chars().take(CARRIED_MOST - TRUNCATED.chars().count()).collect();
    format!("{kept}{TRUNCATED}")
}

/// The row a worker's lines are told on about: its item's or outcome's, so
/// they reach that scope's worker, else its project's. None: its item is
/// closed, dropped or gone, and what it was told about it is over too.
fn about_of(ctx: &Ctx, row: &Thread, project: &ProjectId) -> R<Option<RowRef>> {
    Ok(match hub::worker_scope(row) {
        Some(ReactionScope::Item { item }) => match ctx.get::<Item>(item.as_str())? {
            Some(found) if matches!(found.state, ItemState::Open | ItemState::Later) => Some(RowRef::new(RowKind::Item, item.to_string())),
            _ => None,
        },
        Some(ReactionScope::Outcome { outcome }) if ctx.get::<Outcome>(outcome.as_str())?.is_some() => {
            Some(RowRef::new(RowKind::Outcome, outcome.to_string()))
        }
        _ => Some(RowRef::new(RowKind::Project, project.to_string())),
    })
}

/// Whether a hidden worker is idle past `grace`: its last turn over, no turn
/// wanted or running, nothing it waits on, and nothing done, told, archived,
/// brought back or parked for `grace`. One parked is idle only with nothing
/// in its queue (a message there wakes it as its project goes on) and its
/// project active (parked is how a stopped one's threads rest); it may have
/// been stopped before it ever ran a turn.
fn idle(ctx: &Ctx, row: &Thread, grace: Millis) -> R<bool> {
    let over = row.origin.is_hidden_hub()
        && match row.state {
            ThreadState::Warm | ThreadState::Asleep => row.last_turn.is_some(),
            ThreadState::Parked => row.queued.is_empty() && project_active(ctx, row)?,
            _ => false,
        }
        && row.turn.is_none()
        && row.cut_for.is_none()
        && row.waiting_on.is_none()
        && row.waits_on_helpers.is_empty()
        && !row.helper_wait_indefinite
        && ctx.now.saturating_sub(last_active(row)) >= grace;
    // Brought back by a member, or parked, it has a fresh grace.
    Ok(over && put_away_at(ctx, &row.id)?.is_none_or(|at| ctx.now.saturating_sub(at) >= grace))
}

/// Whether the thread is of a project, and that project is active.
fn project_active(ctx: &Ctx, row: &Thread) -> R<bool> {
    let Some(id) = &row.project else { return Ok(false) };
    Ok(ctx.get::<Project>(id.as_str())?.is_some_and(|project| project.state == ProjectState::Active))
}

/// What an idle worker was told, to be told on once the sweep's archiving
/// is over.
struct ToTell {
    project: ProjectId,
    about: RowRef,
    from: ThreadId,
    groups: Vec<Marked>,
}

/// Archives hidden workers idle past `grace` ([`idle`]) that hold nothing,
/// at most `at_most`, the longest idle first. What each was told goes on to
/// its project's Hive once all are archived, while it is no older than
/// `carry_for`. The ids archived.
fn archive_idle(ctx: &mut Ctx, holds: &Holds, grace: Millis, carry_for: Millis, at_most: usize) -> R<HashSet<ThreadId>> {
    let mut idle_ones: Vec<(Millis, ThreadId)> = ctx
        .list::<Thread>(IDLE_HIDDEN, &[])?
        .into_iter()
        .filter(|row| row.origin.is_hidden_hub() && row.turn.is_none() && ctx.now.saturating_sub(last_active(row)) >= grace)
        .map(|row| (last_active(&row), row.id))
        .collect();
    idle_ones.sort();
    let mut archived = HashSet::new();
    let mut to_tell: Vec<ToTell> = Vec::new();
    for (_, id) in idle_ones {
        if archived.len() == at_most {
            break;
        }
        // Read afresh: archiving one before it may have given a peer's
        // question back to it, and nothing archived here is written from
        // what was read before.
        let Some(row) = ctx.get::<Thread>(id.as_str())? else { continue };
        if !idle(ctx, &row, grace)? || queued(ctx, &row.id)? {
            continue;
        }
        let Some(groups) = hubs_lines(ctx, &row)? else { continue };
        let count: usize = groups.iter().map(|(_, lines)| lines.len()).sum();
        if holds.keep(ctx, &row)? {
            continue;
        }
        let project = match &row.project {
            Some(id) => ctx.get::<Project>(id.as_str())?,
            None => None,
        };
        let about = match &project {
            Some(project) => about_of(ctx, &row, &project.id)?,
            None => None,
        };
        // Lines older than what is kept of a worker, or about an item that
        // is over, are news no more: a fresh worker is not opened for them.
        let stale = ctx.now.saturating_sub(last_active(&row)) >= carry_for;
        let (groups, dropped) = match (&project, &about) {
            (Some(_), Some(_)) if !stale => (groups, 0),
            _ => (Vec::new(), count),
        };
        // What it was told goes on only while its project is active, so the
        // worker it opens can run. Until then it stays as it is.
        if !groups.is_empty() && project.as_ref().is_some_and(|p| p.state != ProjectState::Active) {
            continue;
        }
        let last = row.last_turn.as_ref().map_or_else(|| "it never ran a turn".to_owned(), |turn| format!("its last turn {}", turn.how.as_str()));
        let mut why = format!("idle hidden check-in archived: {last} and nothing came since");
        if dropped > 0 {
            why.push_str(&format!("; {dropped} line(s) it was told were not told on: too old, or about work that is over"));
        }
        super::run::archive_idle_check_in(ctx, row, &why)?;
        archived.insert(id.clone());
        if let (Some(project), Some(about)) = (project, about) {
            if !groups.is_empty() {
                to_tell.push(ToTell { project: project.id, about, from: id, groups });
            }
        }
    }
    // Told on only now: a line told to a worker the loop archives after
    // would be archived with it, unread.
    // Each group goes on as the routine's run it was (or none): the sweep
    // acts for that run meanwhile, so a routine's line never runs in a turn
    // of no routine's, nor the project's work in a routine's. So with one
    // that goes back to the hub's local key.
    for tell in to_tell {
        for ((mark, local_key), lines) in tell.groups {
            let before = (std::mem::replace(&mut ctx.acting_for, mark), std::mem::replace(&mut ctx.local_key, local_key));
            let told = hub::tell_hive(ctx, &tell.project, tell.about.clone(), &carried(&tell.from, &lines));
            (ctx.acting_for, ctx.local_key) = before;
            told?;
        }
    }
    Ok(archived)
}

/// [`archive_idle`]'s read of the hidden workers that may be idle: found
/// through the index on whether a thread is hidden, whether it was
/// removed, and its state (`schema::THREAD_HIDDEN_STATE`, written exactly
/// so), never by reading every warm, asleep or parked thread nor a removed
/// one.
pub(crate) const IDLE_HIDDEN: &str = "json_extract(body, '$.origin.hidden') = 1 AND state IN ('warm', 'asleep', 'parked')";

/// [`remove_aged`]'s read of the archived hidden workers, by their columns
/// alone: found through the index on whether a thread is hidden, whether
/// it was removed, and its state (`schema::THREAD_HIDDEN_STATE`, written
/// exactly so; `t.gone = 0` is its second key), never by reading every
/// archived thread nor the removed hidden workers, which stay for good.
pub(crate) fn archived_hidden_sql() -> String {
    format!(
        "SELECT t.id, t.project, json_extract(t.body, '$.last_turn.at'), json_extract(t.body, '$.running_since'), json_extract(t.body, '$.last_at'), \
           (SELECT MAX(e.at) FROM events e WHERE e.row_kind = ?1 AND e.row_id = t.id AND e.kind IN (?2, ?3)) \
         FROM {} t WHERE t.gone = 0 AND json_extract(t.body, '$.origin.hidden') = 1 AND t.state = 'archived' \
         AND json_extract(t.body, '$.origin.kind') = 'hub'",
        crate::schema::table(RowKind::Thread)
    )
}

/// Removes archived hidden workers past their retention, at most
/// `keep.at_most`, the oldest first, never one archived in this sweep. Read
/// by their columns alone; only those to go are opened up.
fn remove_aged(ctx: &mut Ctx, holds: &Holds, keep: &CheckInRetention, just_archived: &HashSet<ThreadId>) -> R<()> {
    let sql = archived_hidden_sql();
    let mut archived: Vec<(Option<String>, Millis, String)> = Vec::new();
    {
        let mut stmt = ctx.conn.prepare_cached(&sql)?;
        let mut rows = stmt.query([RowKind::Thread.as_str(), EventKind::ThreadArchived.as_str(), EventKind::ThreadUnarchived.as_str()])?;
        while let Some(found) = rows.next()? {
            let id: String = found.get(0)?;
            let project: Option<String> = found.get(1)?;
            let times = [
                found.get::<_, Option<i64>>(2)?,
                found.get::<_, Option<i64>>(3)?,
                found.get::<_, Option<i64>>(4)?,
                found.get::<_, Option<i64>>(5)?,
            ];
            let at = match times.into_iter().flatten().max() {
                Some(at) => at,
                None => ThreadId::parse(&id).map(|t| t.made_at()).unwrap_or(0),
            };
            archived.push((project, at, id));
        }
    }
    // The newest of each project first: past `kept_most` of them, or older
    // than `kept_for`, a worker goes.
    archived.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)).then(b.2.cmp(&a.2)));
    let mut aged: Vec<(Millis, String)> = Vec::new();
    let (mut project, mut nth): (Option<&Option<String>>, usize) = (None, 0);
    for (of, at, id) in &archived {
        if project != Some(of) {
            (project, nth) = (Some(of), 0);
        }
        nth += 1;
        let too_many = keep.kept_most.is_some_and(|most| nth > most);
        let too_old = keep.kept_for.is_some_and(|kept| ctx.now.saturating_sub(*at) >= kept);
        if too_many || too_old {
            aged.push((*at, id.clone()));
        }
    }
    aged.sort();
    let mut removed = 0;
    for (_, id) in aged {
        if removed == keep.at_most {
            break;
        }
        let Some(row) = ctx.get::<Thread>(&id)? else { continue };
        if just_archived.contains(&row.id) || row.state != ThreadState::Archived || !row.origin.is_hidden_hub() || holds.keep(ctx, &row)? {
            continue;
        }
        let thread = row.id.clone();
        super::run::remove_hidden_worker(ctx, row, "an archived hidden check-in aged out")?;
        super::registry::forget(ctx, &thread)?;
        removed += 1;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_told_on_twice_is_unwrapped_to_what_was_told() {
        let a = ThreadId::parse("thr_01M9AY0THZ1VVE8GSQJFM0RH71").unwrap();
        let once = carried(&a, &["The venue cancelled".into(), "Stuck: the photos".into()]);
        assert_eq!(unwrapped(&once), "The venue cancelled; Stuck: the photos");
        let b = ThreadId::parse("thr_01M9FXH4PFWE2K5RFJWBD7XA8K").unwrap();
        let twice = carried(&b, std::slice::from_ref(&once));
        assert_eq!(unwrapped(&twice), "The venue cancelled; Stuck: the photos");
        assert_eq!(unwrapped("Stuck: the photos"), "Stuck: the photos");
        // Only a whole prefix is taken off.
        assert_eq!(unwrapped("Told to an earlier check-in (x"), "Told to an earlier check-in (x");
    }

    /// Lines told again count where they were told last, and one of the
    /// worker's own ask says whose it is, once, however often it is told on.
    #[test]
    fn a_line_said_again_is_told_on_where_it_was_said_last() {
        let of = |id: &str, asks: &[&str]| Teller { id: ThreadId::parse(id).unwrap(), scope: None, asks: asks.iter().map(|&a| a.to_owned()).collect() };
        let message = |lines: &[&str]| -> QueuedMessage {
            let text = format!("What happened:{}", lines.iter().map(|l| format!("\n- {l}")).collect::<String>());
            serde_json::from_value(json!({ "id": "told:1", "text": text, "by": { "kind": "hub" }, "at": 0 })).unwrap()
        };
        let a = of("thr_01M9AY0THZ1VVE8GSQJFM0RH71", &["Ship it?"]);
        let (yes, back) = ("The member answered your ask \u{201c}Ship it?\u{201d}:", "The member took back an answer to your ask \u{201c}Ship it?\u{201d}, which is open again:");
        let bus = "The member answered your ask \u{201c}Book the bus?\u{201d}:";
        let own = |line: &str| format!("{}{line}", hub::for_earlier(&a.id));
        let mut lines = Vec::new();
        message_lines(&a, &message(&["Closed: the flyers", yes, back, bus]), &mut lines);
        message_lines(&a, &message(&["Closed: the flyers", yes]), &mut lines);
        assert_eq!(lines, [own(back), bus.to_owned(), "Closed: the flyers".to_owned(), own(yes)], "of another's ask, it says nothing of whose");

        // Told on by one that asked the same, it stays the first one's.
        let b = of("thr_01M9FXH4PFWE2K5RFJWBD7XA8K", &["Ship it?"]);
        let in_place = format!("An answer came {}", own(yes));
        let mut again = Vec::new();
        message_lines(&b, &message(&[&carried(&a.id, &lines), &in_place, yes]), &mut again);
        assert_eq!(again, [lines.join("; "), in_place, format!("{}{yes}", hub::for_earlier(&b.id))]);
    }

    #[test]
    fn a_long_line_told_on_is_cut_and_says_so() {
        let a = ThreadId::parse("thr_01M9AY0THZ1VVE8GSQJFM0RH71").unwrap();
        let said = carried(&a, &["x".repeat(2 * CARRIED_MOST)]);
        assert_eq!(said.chars().count(), CARRIED_MOST);
        assert!(said.ends_with(TRUNCATED));
        let short = carried(&a, &["The venue cancelled".into()]);
        assert!(!short.ends_with(TRUNCATED));
    }
}
