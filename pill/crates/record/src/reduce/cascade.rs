//! Nothing outlives its owner. Pausing or stopping a project holds what it
//! owns: its routines and board schedules wait, and its open asks are held,
//! asked of nobody, until it resumes. Archiving a project or removing
//! a thread stops what it owns for good: routines that run for it turn off,
//! board schedules are cancelled, watches and wakes end, and open asks are
//! withdrawn. An archived project's threads run no turn again: what waited
//! in the queue for one, or for a resource, is let go of. A routine left with nothing to run for always stops.
//! Settling a thread (`thread.archive`) cancels its board schedules, ends
//! its watches at once (HM-1) and withdraws the open asks it raised that
//! nobody acts on once it is settled (not a hidden hub thread's, nor a
//! change the record applies by itself), none of which `thread.unarchive`
//! brings back; the rest it holds stays. Snoozing a thread or an outcome is not
//! pausing and touches none of this.
//!
//! `what_stops` is the same list, read before: `lifecycle.preflight`.

use pill_proto::board::{BoardSchedule, BoardWatch, ScheduleState};
use pill_proto::reads::{LifecycleAction, LifecyclePreflight, LifecycleTarget, Stopping, WhatStops};
use pill_proto::*;
use rusqlite::types::Value as Sql;
use rusqlite::Connection;
use serde_json::json;

use crate::ctx::{self, invalid, Ctx, R};
use crate::{derive, hub};

fn stopping(id: impl ToString, name: impl Into<String>) -> Stopping {
    Stopping { id: id.to_string(), name: name.into() }
}

fn title_of(conn: &Connection, by: &Actor, thread: &Thread) -> R<String> {
    if thread.title.trim().is_empty() { Ok("Untitled thread".to_owned()) } else { super::assistant::title_for(conn, by, thread) }
}

fn live(routine: &Routine) -> bool {
    matches!(routine.state, RoutineState::On | RoutineState::Test)
}

/// The routines that start turns in a thread: left with no thread, they
/// stop.
fn turning_in(conn: &Connection, thread: &ThreadId) -> R<Vec<Routine>> {
    Ok(ctx::list::<Routine>(conn, "1", &[])?
        .into_iter()
        .filter(|r| r.does.named_thread().as_ref() == Some(thread))
        .collect())
}

/// Whether a thread is the owner's own or a contact's, as the record
/// keeps it removed or not (`registry::any_thread`), told through its
/// parents removed or not ([`super::assistant::Owners::through_removed`]).
/// One the record never had is no one's.
fn of_the_assistants(conn: &Connection, thread: &ThreadId) -> R<bool> {
    let Some(row) = super::registry::any_thread(conn, thread.as_str())? else { return Ok(false) };
    Ok(!matches!(super::assistant::Owners::through_removed(conn)?.whose(&row)?, super::assistant::Whose::Work))
}

/// A workspace routine with no assistant owner is whose the thread its
/// proposal was accepted in is (`assistant::Owners::whose` tells its runs
/// so): proposed in `thread`.
fn proposed_there(routine: &Routine, thread: &ThreadId) -> bool {
    routine.scope == Scope::Workspace && routine.assistant.is_none() && routine.proposed_in.as_ref() == Some(thread)
}

/// Every routine read once: those that start turns in `thread`
/// ([`turning_in`]), and apart from them the workspace routines with no
/// assistant owner proposed in it ([`proposed_there`]), whoever's that
/// thread is.
fn turning_in_or_proposed(conn: &Connection, thread: &ThreadId) -> R<(Vec<Routine>, Vec<Routine>)> {
    let mut turning = Vec::new();
    let mut proposed = Vec::new();
    for routine in ctx::list::<Routine>(conn, "1", &[])? {
        if routine.does.named_thread().as_ref() == Some(thread) {
            turning.push(routine);
        } else if proposed_there(&routine, thread) {
            proposed.push(routine);
        }
    }
    Ok((turning, proposed))
}

/// Of the routines proposed in `thread` ([`turning_in_or_proposed`]),
/// those that are his or theirs by it alone: all of them where it is the
/// owner's own or a contact's, none where it is work. Whose it is is told
/// only when one was proposed there.
fn proposed_in_assistants(conn: &Connection, thread: &ThreadId, proposed: Vec<Routine>) -> R<Vec<Routine>> {
    if proposed.is_empty() || !of_the_assistants(conn, thread)? {
        return Ok(Vec::new());
    }
    Ok(proposed)
}

/// The routines removing a thread stops: those that start turns in it
/// ([`turning_in`]), and, where it is the owner's own or a contact's, the
/// workspace routines with no assistant owner proposed in it, which are
/// his or theirs by it alone (each once; [`stop_proposed_in`] stops
/// these). A routine proposed in a thread of work goes on: it is work.
/// Settling a thread, or archiving the project it is in, stops none of
/// those proposed in it: the thread is still there to tell whose they are.
pub(crate) fn stopped_by_thread(conn: &Connection, thread: &ThreadId) -> R<Vec<Routine>> {
    let (mut out, proposed) = turning_in_or_proposed(conn, thread)?;
    out.extend(proposed_in_assistants(conn, thread, proposed)?);
    Ok(out)
}

/// A thread of the owner's own or a contact's removed: the live workspace
/// routines with no assistant owner proposed in it turn off
/// ([`stopped_by_thread`] names them before). Only removal stops them, not
/// [`end_thread`], which a project's archive shares: a thread settled or
/// archived with its project still tells whose they are.
pub(crate) fn stop_proposed_in(ctx: &mut Ctx, thread: &ThreadId, why: &str) -> R<()> {
    let (_, proposed) = turning_in_or_proposed(ctx.conn, thread)?;
    let proposed: Vec<Routine> = proposed.into_iter().filter(live).collect();
    for mut routine in proposed_in_assistants(ctx.conn, thread, proposed)? {
        routine_off(ctx, &mut routine, why)?;
    }
    Ok(())
}

/// Whether a live routine would stop with the thread
/// ([`stopped_by_thread`]): ending the thread would turn it off, so the
/// hub's sweep of hidden workers keeps it.
pub(crate) fn routine_turns_in(conn: &Connection, thread: &ThreadId) -> R<bool> {
    Ok(stopped_by_thread(conn, thread)?.iter().any(live))
}

/// Every thread a live routine would stop with, read once for a sweep:
/// each it starts turns in, and each of the owner's own or a contact's
/// that a live workspace routine was proposed in ([`stopped_by_thread`]).
pub(crate) fn routine_threads(conn: &Connection) -> R<std::collections::HashSet<ThreadId>> {
    let mut out = std::collections::HashSet::new();
    let mut owners = super::assistant::Owners::of(conn)?;
    for routine in ctx::list::<Routine>(conn, "1", &[])?.into_iter().filter(live) {
        if let Some(thread) = routine.does.named_thread() {
            out.insert(thread);
        }
        let Some(proposed) = routine.proposed_in.clone().filter(|thread| proposed_there(&routine, thread)) else { continue };
        if out.contains(&proposed) {
            continue;
        }
        let Some(row) = ctx::get::<Thread>(conn, proposed.as_str())? else { continue };
        if !matches!(owners.whose(&row)?, super::assistant::Whose::Work) {
            out.insert(proposed);
        }
    }
    Ok(out)
}

fn project_threads(conn: &Connection, project: &ProjectId) -> R<Vec<Thread>> {
    ctx::list::<Thread>(conn, crate::store::OPEN_THREADS_OF, &[Sql::Text(project.to_string())])
}

/// The open asks a project owns: raised in its threads, or about it.
fn project_asks(conn: &Connection, project: &ProjectId, threads: &[Thread]) -> R<Vec<Ask>> {
    let mut out: Vec<Ask> = ctx::list::<Ask>(
        conn,
        "state = 'open' AND json_extract(body, '$.project') = ?",
        &[Sql::Text(project.to_string())],
    )?;
    for thread in threads {
        for ask in thread_asks(conn, &thread.id)? {
            if !out.iter().any(|a| a.id == ask.id) {
                out.push(ask);
            }
        }
    }
    Ok(out)
}

fn thread_asks(conn: &Connection, thread: &ThreadId) -> R<Vec<Ask>> {
    ctx::list::<Ask>(conn, "thread = ? AND state = 'open'", &[Sql::Text(thread.to_string())])
}

fn thread_wakes(conn: &Connection, thread: &ThreadId) -> R<Vec<Wake>> {
    ctx::list::<Wake>(conn, "target_id = ? AND state = 'pending'", &[Sql::Text(thread.to_string())])
}

fn schedule_name(row: &BoardSchedule) -> String {
    let body: String = row.body.chars().take(60).collect();
    if super::board::posts_nowhere(row) {
        return format!("wake: {}", body.trim());
    }
    format!("#{}: {}", row.path, body.trim())
}

/// What an action would stop, read before it is done.
/// `sees` says which routines the caller may see: one it may not (a sealed
/// project's, read by an open thread) is never named, nor counted.
/// `sees_thread` says which threads it may see: a thread it may not (a
/// contact's conversation routed into the project, read by a thread of
/// work) is never named, nor are the asks raised in it, the wakes, board
/// schedules and watches it holds, nor are they counted.
/// `by` is who would act: settling a thread withdraws only the asks it may
/// withdraw ([`super::ask::may_withdraw_as`]), so only those are named.
pub(crate) fn what_stops(
    conn: &Connection,
    asked: &LifecyclePreflight,
    sees: &dyn Fn(&Routine) -> bool,
    sees_thread: &dyn Fn(&ThreadId) -> bool,
    by: &Actor,
) -> R<WhatStops> {
    use LifecycleAction as A;
    let mut out = WhatStops::default();
    match (&asked.target, asked.action) {
        (LifecycleTarget::Project { project }, A::Pause | A::Stop | A::Archive) => {
            let row: Project = ctx::need(conn, project.as_str())?;
            let threads = project_threads(conn, &row.id)?;
            let busy = |t: &Thread| matches!(t.state, ThreadState::Running | ThreadState::Warm | ThreadState::Queued);
            for t in threads.iter().filter(|t| sees_thread(&t.id)) {
                if asked.action == A::Archive || busy(t) {
                    out.threads.push(stopping(&t.id, title_of(conn, by, t)?));
                }
            }
            for r in ctx::list::<Routine>(conn, "1", &[])? {
                let mine = matches!(&r.scope, Scope::Project { project: p } if p == &row.id)
                    || threads.iter().any(|t| r.does.named_thread().as_ref() == Some(&t.id));
                if mine && live(&r) && sees(&r) {
                    out.routines.push(stopping(&r.id, r.name.clone()));
                }
            }
            for s in ctx::list::<BoardSchedule>(conn, "project = ? AND state = 'live'", &[Sql::Text(row.id.to_string())])? {
                if sees_thread(&s.by) {
                    out.schedules.push(stopping(&s.id, schedule_name(&s)));
                }
            }
            if asked.action == A::Archive {
                for w in ctx::list::<BoardWatch>(conn, "project = ?", &[Sql::Text(row.id.to_string())])? {
                    if sees_thread(&w.thread) {
                        out.watches.push(stopping(&w.id, format!("#{}", w.scope)));
                    }
                }
                for t in threads.iter().filter(|t| sees_thread(&t.id)) {
                    out.wakes += thread_wakes(conn, &t.id)?.len() as u32;
                }
            }
            for a in project_asks(conn, &row.id, &threads)? {
                if a.thread.as_ref().is_some_and(|t| !sees_thread(t)) {
                    continue;
                }
                // Paused or stopped, the member's own View write
                // confirmation is never held ([`members_view_write`]):
                // not named as held. Archived, it is withdrawn with the rest.
                if asked.action == A::Archive || (a.held.is_none() && !members_view_write(&a)) {
                    out.asks.push(stopping(&a.id, a.title.clone()));
                }
            }
            out.asks_held = asked.action != A::Archive;
        }
        (LifecycleTarget::Thread { thread }, A::Remove) => {
            let row: Thread = ctx::need(conn, thread.as_str())?;
            out.threads.push(stopping(&row.id, title_of(conn, by, &row)?));
            for r in stopped_by_thread(conn, &row.id)?.into_iter().filter(live).filter(|r| sees(r)) {
                out.routines.push(stopping(&r.id, r.name.clone()));
            }
            for s in ctx::list::<BoardSchedule>(conn, "by = ? AND state = 'live'", &[Sql::Text(row.id.to_string())])? {
                out.schedules.push(stopping(&s.id, schedule_name(&s)));
            }
            for w in ctx::list::<BoardWatch>(conn, "thread = ?", &[Sql::Text(row.id.to_string())])? {
                out.watches.push(stopping(&w.id, format!("#{}", w.scope)));
            }
            out.wakes = thread_wakes(conn, &row.id)?.len() as u32;
            for a in thread_asks(conn, &row.id)? {
                out.asks.push(stopping(&a.id, a.title.clone()));
            }
        }
        // Settled, a thread's board schedules and watches end with it
        // (HM-1), and so do the open asks it raised that nobody acts on once
        // it is settled ([`super::ask::thread_archive_withdraws_ask`]): a
        // hidden hub thread's, a change the record applies by itself, and
        // one the settler may not withdraw, stay. The rest it holds stays,
        // as it was.
        (LifecycleTarget::Thread { thread }, A::Archive) => {
            let row: Thread = ctx::need(conn, thread.as_str())?;
            for s in ctx::list::<BoardSchedule>(conn, "by = ? AND state = 'live'", &[Sql::Text(row.id.to_string())])? {
                out.schedules.push(stopping(&s.id, schedule_name(&s)));
            }
            for w in ctx::list::<BoardWatch>(conn, "thread = ?", &[Sql::Text(row.id.to_string())])? {
                out.watches.push(stopping(&w.id, format!("#{}", w.scope)));
            }
            for a in thread_asks(conn, &row.id)? {
                if super::ask::thread_archive_withdraws_ask(&row, &a) && super::ask::may_withdraw_as(conn, by, &a)? {
                    out.asks.push(stopping(&a.id, a.title.clone()));
                }
            }
        }
        (LifecycleTarget::Connection { connection }, A::Remove) => {
            let _: Connection_ = ctx::need(conn, connection.as_str())?;
            for r in ctx::list::<Routine>(conn, "1", &[])? {
                if r.reads.as_ref().is_some_and(|reads| &reads.connection == connection) && sees(&r) {
                    out.routines.push(stopping(&r.id, r.name.clone()));
                }
            }
        }
        (LifecycleTarget::Thread { .. }, _) => return invalid("a thread is removed or settled; snoozing it stops nothing"),
        (LifecycleTarget::Project { .. }, A::Remove) => return invalid("a project is paused, stopped or archived"),
        (LifecycleTarget::Connection { .. }, _) => return invalid("a connection is removed"),
    }
    Ok(out)
}

type Connection_ = pill_proto::Connection;

/// Whether an ask is the member's own confirmation of a change a project's
/// View asked to make (`view_contract.prepare`, F3): the one ask the hub
/// raises on no thread and no item in a project it names
/// (`AskRaise::project`), which the record takes from the hub alone and
/// only so ([`super::ask::raise`]), and not one the record raises there
/// itself ([`super::ask::raise_checked_in`], a routine of the project held
/// too long, is `record_raised`).
///
/// A pause or a stop holds the project's own work, its agents and
/// routines, not the member: the write waits on nobody but the member,
/// runs only on their yes, and is let go at its own expiry. Held, it would
/// be unanswerable ("On hold until its project resumes") until that
/// expiry withdrew it. So it is never held ([`hold_asks`],
/// [`held_on_raise`]); archiving the project still withdraws it.
pub(crate) fn members_view_write(ask: &Ask) -> bool {
    matches!(ask.raised.by, Actor::Hub) && ask.thread.is_none() && ask.item.is_none() && ask.project.is_some() && ask.to.is_some() && !ask.record_raised
}

/// A project paused or stopped: its open asks are held, except those of a
/// thread it keeps going and the member's own View write confirmations
/// ([`members_view_write`]).
pub(crate) fn hold_asks(ctx: &mut Ctx, project: &Project) -> R<u32> {
    let threads = project_threads(ctx.conn, &project.id)?;
    let mut kept = Vec::new();
    for t in &threads {
        if derive::kept_thread(ctx.conn, project, t)? {
            kept.push(t.id.clone());
        }
    }
    let mut held = 0;
    for mut ask in project_asks(ctx.conn, &project.id, &threads)? {
        if ask.held.is_some() || ask.thread.as_ref().is_some_and(|t| kept.contains(t)) || members_view_write(&ask) {
            continue;
        }
        ask.held = Some(ctx.now);
        ctx.put(&mut ask)?;
        ctx.emit(EventKind::AskHeld, ctx::row_ref(&ask), json!({ "project": project.id }));
        held += 1;
    }
    Ok(held)
}

/// Whether an ask raised now is held at once, and by which project: its
/// thread's project, or the project it is shown in, is paused or stopped
/// and does not keep that thread going. So it is never Needs you while
/// what it is for waits; `release_asks` asks it again with the rest. The
/// member's own View write confirmation is never held
/// ([`members_view_write`]).
pub(crate) fn held_on_raise(ctx: &Ctx, ask: &Ask) -> R<Option<ProjectId>> {
    if members_view_write(ask) {
        return Ok(None);
    }
    let thread = match &ask.thread {
        Some(id) => ctx.get::<Thread>(id.as_str())?,
        None => None,
    };
    let mut places: Vec<ProjectId> = Vec::new();
    if let Some(project) = thread.as_ref().and_then(|t| t.project.clone()) {
        places.push(project);
    }
    if let Some(project) = ask.project.clone() {
        if !places.contains(&project) {
            places.push(project);
        }
    }
    for id in places {
        let Some(project) = ctx.get::<Project>(id.as_str())? else { continue };
        if !derive::held(&project) {
            continue;
        }
        let kept = match &thread {
            Some(t) if t.project.as_ref() == Some(&project.id) => derive::kept_thread(ctx.conn, &project, t)?,
            _ => false,
        };
        if !kept {
            return Ok(Some(project.id));
        }
    }
    Ok(None)
}

/// A project going on again: what it held is asked again.
pub(crate) fn release_asks(ctx: &mut Ctx, project: &Project) -> R<()> {
    let threads = project_threads(ctx.conn, &project.id)?;
    for mut ask in project_asks(ctx.conn, &project.id, &threads)? {
        if ask.held.take().is_none() {
            continue;
        }
        // Asked of the member again: at the top of their Inbox (one still
        // Hive's stays off it).
        super::ask::mark_surfaced(&mut ask, ctx.now, ctx.rev);
        ctx.put(&mut ask)?;
        ctx.emit(EventKind::AskReleased, ctx::row_ref(&ask), json!({ "project": project.id }));
    }
    Ok(())
}

/// What a thread owns, stopped for good: it was removed, or its project
/// archived.
pub(crate) fn end_thread(ctx: &mut Ctx, thread: &ThreadId, why: &str) -> R<()> {
    for mut ask in thread_asks(ctx.conn, thread)? {
        hub::withdraw_ask(ctx, &mut ask, why, None)?;
    }
    for mut routine in turning_in(ctx.conn, thread)?.into_iter().filter(live) {
        routine_off(ctx, &mut routine, why)?;
    }
    end_board_presence(ctx, thread, why)?;
    for mut wake in thread_wakes(ctx.conn, thread)? {
        wake.state = WakeState::Cancelled;
        ctx.put(&mut wake)?;
        ctx.emit(EventKind::WakeCancelled, ctx::row_ref(&wake), json!({ "why": why }));
    }
    Ok(())
}

/// A thread's live board schedules cancelled and its board watches
/// removed, at once: it was archived, removed, or its project archived. A
/// thread that is gone neither posts on a schedule nor is woken by a watch,
/// and nothing of it lingers until a later post prunes it.
pub(crate) fn end_board_presence(ctx: &mut Ctx, thread: &ThreadId, why: &str) -> R<()> {
    for mut row in ctx.list::<BoardSchedule>("by = ? AND state = 'live'", &[Sql::Text(thread.to_string())])? {
        row.state = ScheduleState::Canceled;
        ctx.put(&mut row)?;
        ctx.emit(EventKind::BoardScheduleEnded, ctx::row_ref(&row), json!({ "project": row.project, "state": row.state, "why": why }));
    }
    for watch in ctx.list::<BoardWatch>("thread = ?", &[Sql::Text(thread.to_string())])? {
        ctx.remove(RowKind::BoardWatch, watch.id.as_str())?;
        ctx.emit(EventKind::BoardWatchRemoved, ctx::row_ref(&watch), json!({ "project": watch.project, "thread": watch.thread, "ended": true }));
    }
    Ok(())
}

/// What an archived project's threads and jobs wait for, and the resources
/// its threads hold, let go of: every
/// thread at rest for good first ([`super::run::rest_for_good`]), and only
/// then are those that waited on one of them told, so none is told into a
/// thread about to be let go of itself.
fn end_waits(ctx: &mut Ctx, project: &Project, threads: &[Thread], why: &str) -> R<()> {
    let mut unanswered_by = Vec::new();
    let mut resting = std::collections::HashSet::new();
    for t in threads {
        let mut row: Thread = ctx.need(t.id.as_str())?;
        let unanswered = super::run::rest_for_good(ctx, &mut row, why)?;
        if row.state != ThreadState::Running {
            resting.insert(row.id.clone());
            unanswered_by.push((row, unanswered));
        }
    }
    for entry in ctx.list::<QueueEntry>("1", &[])? {
        let Runner::Job { job } = &entry.who else { continue };
        let Some(job) = ctx.get::<Job>(job.as_str())? else { continue };
        if ctx.get::<Thread>(job.thread.as_str())?.is_some_and(|t| t.project.as_ref() == Some(&project.id)) {
            super::run::end_queue_wait(ctx, &entry.who, None, why)?;
        }
    }
    // At rest for good, a thread gives nothing back itself: what it holds is
    // another project's to wait for. After every wait above, so none of the
    // project is there to be given it. What a job of it holds, its end gives
    // back.
    super::run::give_back_held(ctx, |by| matches!(by, Runner::Thread { thread } if resting.contains(thread)), why)?;
    for (row, unanswered) in unanswered_by {
        super::run::peers_come_back(ctx, &row.id, unanswered, why)?;
        // A parent in another project waits on it no more: it ends no turn
        // to say so.
        super::run::helper_cancelled(ctx, &row, super::run::CancelNotice::Archived { self_archived: false })?;
    }
    Ok(())
}

/// A project archived: everything its threads own ends, its routines turn
/// off, its schedules are cancelled and its open asks are withdrawn. What
/// its threads wait for is let go of first ([`end_waits`]): an ask withdrawn
/// has the queue weighed again, and nothing of it may be found there.
pub(crate) fn end_project(ctx: &mut Ctx, project: &Project) -> R<()> {
    let why = hub::PROJECT_ARCHIVED;
    let threads = project_threads(ctx.conn, &project.id)?;
    end_waits(ctx, project, &threads, why)?;
    for t in &threads {
        end_thread(ctx, &t.id, why)?;
    }
    for mut ask in project_asks(ctx.conn, &project.id, &threads)? {
        hub::withdraw_ask(ctx, &mut ask, why, None)?;
    }
    for mut routine in ctx.list::<Routine>("1", &[])? {
        if matches!(&routine.scope, Scope::Project { project: p } if p == &project.id) && live(&routine) {
            routine_off(ctx, &mut routine, why)?;
        }
    }
    for mut row in ctx.list::<BoardSchedule>("project = ? AND state = 'live'", &[Sql::Text(project.id.to_string())])? {
        row.state = ScheduleState::Canceled;
        ctx.put(&mut row)?;
        ctx.emit(EventKind::BoardScheduleEnded, ctx::row_ref(&row), json!({ "project": row.project, "state": row.state, "why": why }));
    }
    // What the preflight listed and no live thread took with it: the
    // project's watches left by settled threads, and their wakes.
    for watch in ctx.list::<BoardWatch>("project = ?", &[Sql::Text(project.id.to_string())])? {
        ctx.remove(RowKind::BoardWatch, watch.id.as_str())?;
        ctx.emit(EventKind::BoardWatchRemoved, ctx::row_ref(&watch), json!({ "project": watch.project, "thread": watch.thread, "ended": true }));
    }
    let settled = ctx.list::<Thread>("project = ? AND state = 'archived'", &[Sql::Text(project.id.to_string())])?;
    for t in &settled {
        for mut wake in thread_wakes(ctx.conn, &t.id)? {
            wake.state = WakeState::Cancelled;
            ctx.put(&mut wake)?;
            ctx.emit(EventKind::WakeCancelled, ctx::row_ref(&wake), json!({ "why": why }));
        }
    }
    Ok(())
}

pub(crate) fn routine_off(ctx: &mut Ctx, routine: &mut Routine, why: &str) -> R<()> {
    routine.state = RoutineState::Off;
    // Its hold is dropped, and the ask it points at with it.
    if let Some(held) = routine.held.take() {
        super::wait::forget_held_ask(ctx, held.ask.as_ref(), why)?;
    }
    ctx.put(routine)?;
    ctx.emit(EventKind::RoutineTurnedOff, ctx::row_ref(&*routine), json!({ "by": Actor::Hub, "why": why }));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A thread with no title is named in words, never by its id.
    #[test]
    fn an_untitled_thread_is_named_in_words() {
        let id: ThreadId = IdGen::new().id(1);
        let mut row: Thread = serde_json::from_value(json!({
            "id": id, "title": "The desk", "state": "warm",
            "origin": { "kind": "hub", "why": "a test" }, "rev": 0, "created_rev": 0,
        }))
        .unwrap();
        let mut store = crate::store::SqliteStore::in_memory().unwrap();
        let mut title_of = |row: &Thread| store.with_ctx(Actor::Hub, 1, |ctx| super::title_of(ctx.conn, &Actor::Hub, row)).unwrap_or_else(|_| panic!("read"));
        assert_eq!(title_of(&row), "The desk");
        row.title = "   ".into();
        assert_eq!(title_of(&row), "Untitled thread");
        assert!(!title_of(&row).contains(id.as_str()));
    }
}
