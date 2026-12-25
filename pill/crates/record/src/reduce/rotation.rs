//! A thread's harness session rotated in place (`pill_proto::rotation`):
//! asked for by the thread, the member or its project's Hive
//! (`thread.rotate`), the steps the hub takes (`hub.session_rotation`), and
//! the workspace's policy (`workspace.set_session_rotation`).
//!
//! The record only keeps where a thread's session stands. When to nudge or
//! rotate, and the fresh session itself, are the hub's.

use pill_proto::command::*;
use pill_proto::rotation::{check_interval, handoff_kept};
use pill_proto::*;
use serde_json::json;

use crate::ctx::{self, invalid, no, Ctx, R};

fn skipped(reason: &str) -> R<Output> {
    Ok(Output::Skipped { reason: reason.into() })
}

/// A rotation is asked for: the thread's next turn starts a fresh session.
/// Asked mid-turn, nothing is stopped: the turn running ends as it would,
/// and the one after it is the fresh one. Asked again before it is done, a
/// new handoff note replaces the one kept. Every change stamps it with the
/// change's revision (`PendingSessionRotation::rev`): a fresh session whose
/// brief was made before it leaves it pending ([`hub_step`]).
pub(crate) fn thread_rotate(ctx: &mut Ctx, a: &ThreadRotate) -> R<Output> {
    let id = match (&a.thread, &ctx.actor) {
        (Some(thread), _) => thread.clone(),
        (None, Actor::Thread { thread }) => thread.clone(),
        (None, _) => return invalid("name the thread to rotate: `thread`"),
    };
    // A contact's conversation rotates its own session alone. Any other
    // thread it names reads as missing, before the row is looked up, so
    // one there and one not are refused alike.
    if let Actor::Thread { thread } = &ctx.actor {
        if *thread != id && ctx.get::<Thread>(thread.as_str())?.is_some_and(|caller| super::assistant::is_contact_thread(&caller)) {
            return no(Rejected::not_found(RowRef::new(RowKind::Thread, id.as_str())));
        }
    }
    let mut row: Thread = ctx.need(id.as_str())?;
    super::run::own_or_member(ctx, &row, "thread.rotate")?;
    super::direct::note_held(ctx, a.handoff.as_deref())?;
    if row.state == ThreadState::Archived {
        return invalid("the thread is settled: bring it back before rotating its session");
    }
    let by = match &ctx.actor {
        Actor::Member { .. } => RotationBy::Member,
        Actor::Thread { thread } if *thread == row.id => RotationBy::Agent,
        Actor::Hub => RotationBy::Policy,
        _ => RotationBy::Hive,
    };
    let handoff = handoff_kept(a.handoff.as_deref());
    let include_recent = a.include_recent.unwrap_or(true);
    match &mut row.rotation.rotation_pending {
        Some(pending) => {
            // Asked again: a new note, or the other mode, replaces what is
            // kept; the same again changes nothing.
            let note_changes = handoff.is_some() && pending.handoff_note != handoff;
            let mode_changes = a.include_recent.is_some_and(|recent| recent != pending.include_recent);
            if !note_changes && !mode_changes {
                return skipped("a rotation is already asked for: the next turn starts a fresh session");
            }
            // The note is headed by who left it (`clear_brief`): a new one
            // is the asker's.
            if note_changes {
                pending.handoff_note = handoff.clone();
                pending.by = by;
            }
            if mode_changes {
                pending.include_recent = include_recent;
            }
            pending.rev = ctx.rev.0;
        }
        None => {
            row.rotation.rotation_pending = Some(PendingSessionRotation::asked(ctx.now, handoff.clone(), by, include_recent, ctx.rev.0));
        }
    }
    asked(ctx, &mut row, by, handoff.is_some())
}

/// A routine's thread (`thread`) reached its context ceiling (`used` of
/// `threshold` tokens): its context is cleared in place before the
/// routine's turn, on the same thread. Its id, pin, origin and history stay
/// as they are; its next turn starts a fresh session told `handoff` and
/// none of its earlier messages. Asked again before it is done, the clear
/// stands, with the newer note, now the routine's (and so taken only on a
/// turn for a routine's message, `hub::session_rotation::fresh_for`). The routine's note is kept whole, never cut
/// at [`pill_proto::rotation::HANDOFF_MOST_CHARS`] as an agent's is: it is
/// bounded where it is written, and a cut could split the fence around the
/// data from outside it carries.
pub(crate) fn routine_clear(ctx: &mut Ctx, thread: &ThreadId, handoff: &str) -> R<()> {
    let mut row: Thread = ctx.need(thread.as_str())?;
    let handoff = Some(handoff.trim()).filter(|note| !note.is_empty()).map(str::to_owned);
    match &mut row.rotation.rotation_pending {
        Some(pending) => {
            let changes = pending.include_recent || (handoff.is_some() && (pending.handoff_note != handoff || pending.by != RotationBy::Routine));
            pending.include_recent = false;
            if handoff.is_some() {
                pending.handoff_note = handoff.clone();
                pending.by = RotationBy::Routine;
            }
            // Only a change is stamped: the same clear asked again is no
            // newer than a brief that told it.
            if changes {
                pending.rev = ctx.rev.0;
            }
        }
        None => {
            row.rotation.rotation_pending = Some(PendingSessionRotation::asked(ctx.now, handoff.clone(), RotationBy::Routine, false, ctx.rev.0));
        }
    }
    asked(ctx, &mut row, RotationBy::Routine, handoff.is_some()).map(|_| ())
}

/// Keeps a rotation asked for on `row` and says so.
fn asked(ctx: &mut Ctx, row: &mut Thread, by: RotationBy, handoff: bool) -> R<Output> {
    // Mid-turn: rotated once the turn ends, never cut short.
    let deferred = row.turn.is_some() || row.state == ThreadState::Running;
    let include_recent = row.rotation.rotation_pending.as_ref().is_none_or(|pending| pending.include_recent);
    ctx.put(row)?;
    ctx.emit(
        EventKind::ThreadRotationAsked,
        ctx::row_ref(row),
        json!({
            "by": by,
            "handoff": handoff,
            "deferred": deferred,
            "generation": row.rotation.session_generation,
            "include_recent": include_recent,
        }),
    );
    Ok(Output::Done)
}

/// A step of a thread's session rotation the hub took.
pub(crate) fn hub_step(ctx: &mut Ctx, a: &SessionRotationStep) -> R<Output> {
    let Some(mut row) = ctx.get::<Thread>(a.thread.as_str())? else {
        return skipped("no such thread");
    };
    let step = match &a.step {
        RotationStep::Nudged => {
            if row.rotation.is_pending() {
                return skipped("a rotation is already asked for");
            }
            row.rotation.rotation_nudged_at = Some(ctx.now);
            "nudged"
        }
        RotationStep::Due => {
            if row.rotation.is_pending() {
                return skipped("a rotation is already asked for");
            }
            if row.state == ThreadState::Archived {
                return skipped("the thread is settled");
            }
            row.rotation.rotation_pending = Some(PendingSessionRotation::asked(ctx.now, None, RotationBy::Policy, true, ctx.rev.0));
            "due"
        }
        RotationStep::Started { generation, stamp, frame } => {
            // Said for the session it ended: a step said twice, or late
            // after another fresh session, changes nothing.
            if row.rotation.session_generation != *generation {
                return skipped("that session already rotated");
            }
            // One frame makes one session: the node answers a frame once
            // (its inbox), so the same answer said again (a retransmit, or a
            // frame sent again answered from the inbox) made no other, even
            // with a newer rotation pending since (RB-3).
            if frame.is_some() && row.rotation.started_by == *frame {
                return skipped("that frame's fresh session already started");
            }
            // A rotation asked for, or changed, after the brief the fresh
            // session was told stays pending: its next turn tells it to a
            // fresh session in turn (RB-1). Its floor moves up to now: every
            // brief made for it from here tells it as it stands.
            let pending = row.rotation.rotation_pending.take().filter(|pending| pending.newer_than(*stamp)).map(|pending| PendingSessionRotation { floor_rev: pending.rev, ..pending });
            row.rotation = SessionRotation {
                session_started_at: Some(ctx.now),
                rotation_nudged_at: None,
                rotation_pending: pending,
                session_generation: generation + 1,
                started_by: frame.clone(),
            };
            // The old session's context is no measure of the fresh one: left
            // as it was, a routine that runs before the fresh session's first
            // progress would read the old figure and ask to clear it again.
            row.context = None;
            "started"
        }
    };
    ctx.put(&mut row)?;
    ctx.emit(EventKind::ThreadSessionRotation, ctx::row_ref(&row), json!({ "step": step, "generation": row.rotation.session_generation }));
    Ok(Output::Done)
}

/// How long channel and assistant threads keep one session, and how often
/// a busy one past that is nudged: the workspace's, or one channel's own.
pub(crate) fn set_policy(ctx: &mut Ctx, a: &SetSessionRotation) -> R<Output> {
    if let Err(why) = check_interval("after_ms", a.after_ms).and_then(|()| check_interval("nudge_ms", a.nudge_ms)) {
        return invalid(why);
    }
    let policy = SessionRotationPolicy { after_ms: a.after_ms, nudge_ms: a.nudge_ms };
    let mut row: Workspace = ctx.need(WORKSPACE_KEY)?;
    let before = row.session_rotation.clone();
    match a.channel.as_deref().map(str::trim) {
        Some("") => return invalid("`channel` names a channel, or is left out for the workspace's own"),
        Some(name) => {
            if ctx.get::<Channel>(name)?.is_none() {
                return invalid(format!("there is no channel `{name}`"));
            }
            if policy == SessionRotationPolicy::default() {
                row.session_rotation.channels.remove(name);
            } else {
                row.session_rotation.channels.insert(name.to_owned(), policy);
            }
        }
        None => row.session_rotation.policy = policy,
    }
    if row.session_rotation == before {
        return skipped("it is already so");
    }
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::WorkspaceSessionRotationSet,
        ctx::row_ref(&row),
        json!({ "channel": a.channel, "after_ms": a.after_ms, "nudge_ms": a.nudge_ms }),
    );
    Ok(Output::Done)
}
