//! `composer_draft.put`, `.clear` and `.transfer` (C13): what a member's
//! composers hold, not sent yet, carried between his own screens. Only he
//! writes one, and only his own.
//!
//! A draft is let go with its words taken out first: a removed row stays as
//! a marker with its JSON, and nobody's unsent words outlive their draft.
//! No event says what a draft holds.
//!
//! The marker keeps when the draft was let go, by the screen's clock
//! (`client_updated_at`): a write no later than that, from a screen that was
//! offline or slow, never brings the draft back ([`put`]). One is left even
//! where no draft was kept yet, so what lets a draft go may arrive before
//! it. No clock is taken for more than [`DRAFT_SKEW_MOST`] past the hub's.
//!
//! What lets one go besides its own commands: the member's message, where
//! his composer says it was written in that draft ([`sent`]), and its
//! thread removed ([`thread_removed`]). While one is live its thread is not
//! settled by itself (`auto_settle::Guards`), nor taken back as empty
//! (`thread.remove` with `only_if_empty`).

use pill_proto::*;
use rusqlite::types::Value as Sql;
use rusqlite::OptionalExtension as _;
use serde_json::json;

use crate::ctx::{self, conflict, invalid, Ctx, R};

/// What a write older than the draft kept is answered.
const STALE: &str = "stale";
/// What a write no later than when the draft was let go is answered: apart
/// from [`STALE`], so a screen whose clock is behind knows to stamp what was
/// typed since anew.
const CLEARED: &str = "cleared";
/// What a transfer onto a composer that holds a draft is answered.
const DESTINATION_HAS_DRAFT: &str = "destination_has_draft";
const NO_DRAFT: &str = "no_draft";

fn skipped(reason: &str) -> R<Output> {
    Ok(Output::Skipped { reason: reason.into() })
}

/// What the record holds of one composer's draft.
enum Held {
    Live(ComposerDraftRow),
    /// Let go: the marker, its words out, that says when.
    Gone(ComposerDraftRow),
    Never,
}

/// The draft under `id`, or the marker it left: every other read passes a
/// removed row over.
fn held(ctx: &Ctx, id: &str) -> R<Held> {
    let mut stmt = ctx.conn.prepare_cached("SELECT body, gone FROM r_composer_draft WHERE id = ?1")?;
    let found: Option<(String, bool)> = stmt.query_row([id], |row| Ok((row.get(0)?, row.get(1)?))).optional()?;
    Ok(match found {
        Some((body, false)) => Held::Live(serde_json::from_str(&body)?),
        Some((body, true)) => Held::Gone(serde_json::from_str(&body)?),
        None => Held::Never,
    })
}

/// A screen's clock as it is taken.
fn clamped(ctx: &Ctx, at: Millis) -> Millis {
    at.min(ctx.now.saturating_add(DRAFT_SKEW_MOST))
}

/// Refuses a composer where no draft may be kept now: one in a thread or a
/// project that is not there, or of an archived project. A settled thread's
/// is kept while its project is live: a member's message brings it back.
fn open_target(ctx: &Ctx, target: &DraftTarget) -> R<()> {
    if let Some(thread) = target.thread() {
        let thread: Thread = ctx.need(thread.as_str())?;
        super::run::settled_project_live(ctx, &thread)?;
    }
    if let Some(project) = target.project() {
        if ctx.need::<Project>(project.as_str())?.state == ProjectState::Archived {
            return conflict("the project is archived: it keeps no draft");
        }
    }
    Ok(())
}

/// Refuses a draft more where the member has as many as are kept.
fn room(ctx: &Ctx, member: &MemberId) -> R<()> {
    if ctx.count(RowKind::ComposerDraft, "member = ?", &[Sql::Text(member.to_string())])? >= DRAFTS_PER_MEMBER_MOST {
        return invalid(format!("at most {DRAFTS_PER_MEMBER_MOST} drafts are kept: send or clear one first"));
    }
    Ok(())
}

fn keep(ctx: &mut Ctx, row: &mut ComposerDraftRow) -> R<()> {
    if serde_json::to_vec(&*row)?.len() > DRAFT_ROW_MOST {
        return invalid(format!("a draft holds at most {DRAFT_ROW_MOST} bytes in all"));
    }
    ctx.put(row)?;
    ctx.emit(EventKind::ComposerDraftKept, ctx::row_ref(&*row), json!({}));
    Ok(())
}

/// Leaves a draft's marker, let go at `at` (never earlier than what it
/// said), its words out first.
fn let_go(ctx: &mut Ctx, mut row: ComposerDraftRow, at: Millis, why: &str) -> R<()> {
    row.scrub();
    row.client_updated_at = row.client_updated_at.max(at);
    row.updated_at = ctx.now;
    ctx.put(&mut row)?;
    ctx.remove(RowKind::ComposerDraft, &row.id)?;
    ctx.emit(EventKind::ComposerDraftCleared, ctx::row_ref(&row), json!({ "why": why }));
    Ok(())
}

/// Lets the member's draft in one composer go as of `at` (already
/// [`clamped`]; none: whatever it holds), and leaves its marker whether one
/// was kept or not. A draft changed after `at` stays: [`STALE`]. With
/// nothing to change, [`NO_DRAFT`].
fn clear_as_of(ctx: &mut Ctx, member: &MemberId, target: &DraftTarget, at: Option<Millis>, why: &str) -> R<Output> {
    let id = composer_draft_key(member, target);
    let row = match (held(ctx, &id)?, at) {
        (Held::Live(kept), Some(at)) if kept.client_updated_at > at => return skipped(STALE),
        (Held::Live(kept), _) => kept,
        (Held::Gone(marker), Some(at)) if marker.client_updated_at < at => marker,
        (Held::Never, Some(at)) => ComposerDraftRow {
            id,
            member: member.clone(),
            target: target.to_string(),
            words: String::new(),
            dictated: false,
            cites: Vec::new(),
            notes: Vec::new(),
            refs: Vec::new(),
            pastes: Vec::new(),
            updated_at: ctx.now,
            client_updated_at: at,
            origin_device: None,
            rev: Revision::ZERO,
            created_rev: Revision::ZERO,
        },
        _ => return skipped(NO_DRAFT),
    };
    let at = at.unwrap_or(row.client_updated_at);
    let_go(ctx, row, at, why)?;
    Ok(Output::Done)
}

pub(crate) fn put(ctx: &mut Ctx, a: &ComposerDraftPut) -> R<Output> {
    let member = ctx.member("composer_draft.put")?;
    a.check().or_else(invalid)?;
    let target = DraftTarget::parse(&a.target).or_else(invalid)?;
    let at = clamped(ctx, a.client_updated_at);
    // Emptied: let go wherever it was, its thread or project gone or put
    // away since or not.
    if a.is_empty() {
        return clear_as_of(ctx, &member, &target, Some(at), "emptied");
    }
    open_target(ctx, &target)?;
    let id = composer_draft_key(&member, &target);
    let created_rev = match held(ctx, &id)? {
        Held::Live(kept) if kept.client_updated_at > at => return skipped(STALE),
        Held::Live(kept) => kept.created_rev,
        Held::Gone(marker) if marker.client_updated_at >= at => return skipped(CLEARED),
        Held::Gone(_) | Held::Never => {
            room(ctx, &member)?;
            Revision::ZERO
        }
    };
    let mut row = ComposerDraftRow {
        id,
        member,
        target: target.to_string(),
        words: a.words.clone(),
        dictated: a.dictated,
        cites: a.cites.clone(),
        notes: a.notes.clone(),
        refs: a.refs.clone(),
        pastes: a.pastes.clone(),
        updated_at: ctx.now,
        client_updated_at: at,
        origin_device: a.origin_device.clone(),
        rev: Revision::ZERO,
        created_rev,
    };
    keep(ctx, &mut row)?;
    Ok(Output::Done)
}

pub(crate) fn clear(ctx: &mut Ctx, a: &ComposerDraftClear) -> R<Output> {
    let member = ctx.member("composer_draft.clear")?;
    // Its thread or project may be gone or put away since: a draft is
    // cleared all the same.
    let target = DraftTarget::parse(&a.target).or_else(invalid)?;
    let at = a.client_updated_at.map(|at| clamped(ctx, at));
    clear_as_of(ctx, &member, &target, at, "cleared")
}

pub(crate) fn transfer(ctx: &mut Ctx, a: &ComposerDraftTransfer) -> R<Output> {
    let member = ctx.member("composer_draft.transfer")?;
    draft_origin(a.origin_device.as_deref()).or_else(invalid)?;
    let from = DraftTarget::parse(&a.from).or_else(invalid)?;
    let to = DraftTarget::parse(&a.to).or_else(invalid)?;
    if from.thread().is_some() || to.thread().is_some() {
        return invalid("a new thread's draft alone moves, between `new:home` and `new:prj_...`: a thread's own stays with it");
    }
    if from == to {
        return invalid("a draft moves to another composer: `from` and `to` are the same");
    }
    open_target(ctx, &to)?;
    let at = clamped(ctx, a.client_updated_at);
    let Held::Live(kept) = held(ctx, &composer_draft_key(&member, &from))? else {
        return skipped(NO_DRAFT);
    };
    // What it holds is as new as its last change, whatever the clock of the
    // screen that moves it says: that is what a marker there is weighed
    // against, and what both composers keep.
    let moved_at = kept.client_updated_at.max(at);
    let id = composer_draft_key(&member, &to);
    match held(ctx, &id)? {
        Held::Live(_) => return skipped(DESTINATION_HAS_DRAFT),
        Held::Gone(marker) if marker.client_updated_at >= moved_at => return skipped(CLEARED),
        Held::Gone(_) | Held::Never => {}
    }
    let mut moved = ComposerDraftRow {
        id,
        target: to.to_string(),
        updated_at: ctx.now,
        client_updated_at: moved_at,
        origin_device: a.origin_device.clone(),
        rev: Revision::ZERO,
        created_rev: Revision::ZERO,
        ..kept.clone()
    };
    // The old one first: a member with as many drafts as are kept still
    // moves one.
    let_go(ctx, kept, moved_at, "moved")?;
    keep(ctx, &mut moved)?;
    Ok(Output::Done)
}

/// The member's message was taken (`out`), and his composer says which of
/// his drafts it was written in (`draft`): that one goes in the same write,
/// unless another screen changed it since, so none gives it back. With none
/// said (a view's event, a button's words) no draft is touched, and one said
/// by anyone else is nothing.
pub(crate) fn sent(ctx: &mut Ctx, draft: Option<&ClearComposerDraft>, out: Output) -> R<Output> {
    let (Actor::Member { member }, Some(draft)) = (ctx.actor.clone(), draft) else { return Ok(out) };
    // A thread's setting applied on his word is not his own message.
    if ctx.directed.is_some() || matches!(out, Output::Skipped { .. }) {
        return Ok(out);
    }
    let target = DraftTarget::parse(&draft.target).or_else(invalid)?;
    let at = clamped(ctx, draft.client_updated_at);
    clear_as_of(ctx, &member, &target, Some(at), "sent")?;
    Ok(out)
}

/// Whether any member's draft waits in `thread`.
pub(crate) fn waits_in(ctx: &Ctx, thread: &ThreadId) -> R<bool> {
    Ok(ctx.count(RowKind::ComposerDraft, IN_THREAD, &[Sql::Text(thread.to_string())])? > 0)
}

/// A thread was removed: every member's draft in it goes with it.
pub(crate) fn thread_removed(ctx: &mut Ctx, thread: &ThreadId) -> R<()> {
    for kept in ctx.list::<ComposerDraftRow>(IN_THREAD, &[Sql::Text(thread.to_string())])? {
        let at = kept.client_updated_at;
        let_go(ctx, kept, at, "thread_removed")?;
    }
    Ok(())
}

/// A thread's drafts, along `idx_composer_draft_thread`, whose terms it
/// says.
const IN_THREAD: &str = "thread IS NOT NULL AND thread = ?";
