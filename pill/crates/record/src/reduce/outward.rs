//! `outward.record`: an outward action recorded, or one changed in place.
//! Who may touch which is `crate::outward`'s rule, the same for writes as
//! for reads (nothing is written where it could not be read); every
//! refusal that could say another project or action is there says it as if
//! it were not.

use pill_proto::*;
use rusqlite::types::Value as Sql;
use serde_json::json;

use crate::ctx::{self, invalid, no, not_allowed, Ctx, R};
use crate::outward::{caller_of, may_touch, no_project, outside_sees, sees_project, sees_projectless, Caller};

/// The most open outward actions one project keeps, and outside projects
/// each recorder (the owner's own, and work's): settled ones are not
/// counted.
pub(crate) const OUTWARD_ACTIONS_MOST: i64 = 5_000;

/// Refused when one more open action of `project` (outside projects: of
/// `recorder`) would pass [`OUTWARD_ACTIONS_MOST`]. Outside projects the
/// owner's and work's are counted apart, so work outside projects never
/// fills, nor learns how full, the owner's own; the refusal says only the
/// caller's own count is full.
fn open_room(ctx: &Ctx, project: Option<&ProjectId>, recorder: OutwardRecorder) -> R<()> {
    let open = Sql::Text(OutwardActionStatus::Open.as_str().into());
    let (cond, params) = match project {
        Some(pid) => ("project = ? AND status = ?", vec![Sql::Text(pid.to_string()), open]),
        // A row that does not say whose it is, is the owner's.
        None => (
            "project IS NULL AND status = ? AND COALESCE(json_extract(body, '$.recorder'), ?) = ?",
            vec![open, Sql::Text(OutwardRecorder::Owner.as_str().into()), Sql::Text(recorder.as_str().into())],
        ),
    };
    if ctx.count(RowKind::OutwardAction, cond, &params)? >= OUTWARD_ACTIONS_MOST {
        return invalid(format!("at most {OUTWARD_ACTIONS_MOST} open outward actions are kept for one project, and outside projects for the owner's own and for work's apart: settle one (`status` resolved or cancelled) first"));
    }
    Ok(())
}

fn no_action<T>(id: &OutwardActionId) -> R<T> {
    no(Rejected::not_found(RowRef::new(RowKind::OutwardAction, id.to_string())))
}

fn no_item<T>(id: &ItemId) -> R<T> {
    no(Rejected::not_found(RowRef::new(RowKind::Item, id.to_string())))
}

/// An item named for an action of `project`: one of that project, else
/// refused as not there. Items belong to projects, so an action outside
/// projects names none.
fn item_of(ctx: &Ctx, project: Option<&ProjectId>, item: Option<&ItemId>) -> R<()> {
    let Some(item) = item else { return Ok(()) };
    let Some(project) = project else {
        return invalid("an action outside projects names no item: items are a project's");
    };
    match ctx.get::<Item>(item.as_str())? {
        Some(found) if found.project.as_ref() == Some(project) => Ok(()),
        _ => no_item(item),
    }
}

pub(crate) fn record(ctx: &mut Ctx, a: &OutwardRecord) -> R<Output> {
    let caller = caller_of(ctx.conn, &ctx.actor)?;
    match &a.id {
        None => create(ctx, &caller, a),
        Some(id) => update(ctx, &caller, id, a),
    }
}

fn create(ctx: &mut Ctx, caller: &Caller, a: &OutwardRecord) -> R<Output> {
    let project = match caller {
        Caller::Member => match &a.project {
            Some(pid) => match ctx.get::<Project>(pid.as_str())? {
                Some(found) if found.state != ProjectState::Archived => Some(found.id),
                _ => return no_project(pid),
            },
            None => None,
        },
        Caller::Project { own, row } => {
            // Never looked up: naming another project is refused as such,
            // whatever it is.
            if a.project.as_ref().is_some_and(|pid| pid != own) {
                return not_allowed("a project's thread records its own project's outward actions alone");
            }
            // One whose reach does not see its own project's work (under a
            // sealed parent) reads none of it, and so writes none.
            if !sees_project(ctx.conn, row, own)? {
                return not_allowed("this thread's reach does not see its project's work");
            }
            Some(own.clone())
        }
        Caller::Outside { row, .. } => match &a.project {
            Some(pid) => match outside_sees(ctx.conn, row, pid)? {
                Some(found) => Some(found.id),
                None => return no_project(pid),
            },
            None if sees_projectless(ctx.conn, row)? => None,
            None => return not_allowed("this thread records outward actions of the projects it works on: name `project`"),
        },
    };
    let (Some(kind), Some(counterparty), Some(summary)) = (&a.kind, &a.counterparty, &a.summary) else {
        return invalid("a new outward action says its `kind`, `counterparty` and `summary`");
    };
    let kind = outward_kind(kind).or_else(invalid)?;
    let counterparty = outward_counterparty(counterparty).or_else(invalid)?;
    let summary = outward_summary(summary).or_else(invalid)?;
    let references = outward_references(a.references.as_deref().unwrap_or_default()).or_else(invalid)?;
    item_of(ctx, project.as_ref(), a.item.as_ref())?;
    // One recorded settled already takes no open room.
    let status = a.status.unwrap_or_default();
    if status == OutwardActionStatus::Open {
        open_room(ctx, project.as_ref(), caller.recorder())?;
    }
    let thread = match &ctx.actor {
        Actor::Thread { thread } => Some(thread.clone()),
        _ => None,
    };
    let mut action = OutwardAction {
        id: ctx.id(),
        project,
        thread,
        recorder: caller.recorder(),
        kind,
        counterparty,
        references,
        summary,
        status,
        item: a.item.clone(),
        created_at: ctx.now,
        updated_at: ctx.now,
        rev: Revision::ZERO,
        created_rev: Revision::ZERO,
    };
    ctx.put(&mut action)?;
    ctx.emit(
        EventKind::OutwardActionRecorded,
        ctx::row_ref(&action),
        json!({ "action": action.id, "project": action.project, "thread": action.thread, "kind": action.kind, "status": action.status, "by": ctx.actor }),
    );
    Ok(Output::OutwardAction { id: action.id, project: action.project, status: action.status, updated: false })
}

/// Whether an ask's email or invite draft recorded `action` on its yes: told
/// by the id stamped on the part and the part's own channel, which no thread
/// writes after (the action's references and kind are a thread's to change).
/// The ask is the action's own thread's, so only that thread's asks are
/// read. A `message` draft is not one: Pill never sends it, the thread that
/// asked does, and says how it went.
fn drafted(ctx: &Ctx, action: &OutwardAction) -> R<bool> {
    let thread = action.thread.as_ref().map_or(Sql::Null, |thread| Sql::Text(thread.to_string()));
    let asks = ctx.list::<Ask>("thread IS ? AND instr(body, ?) > 0", &[thread, Sql::Text(action.id.to_string())])?;
    Ok(asks.iter().flat_map(|ask| &ask.parts).any(|part| matches!(&part.spec, PartSpec::OutwardDraft { outward_action_id: Some(id), channel: OutwardDraftChannel::Email | OutwardDraftChannel::CalendarInvite, .. } if *id == action.id)))
}

fn update(ctx: &mut Ctx, caller: &Caller, id: &OutwardActionId, a: &OutwardRecord) -> R<Output> {
    let mut action = match ctx.get::<OutwardAction>(id.as_str())? {
        Some(action) if may_touch(ctx.conn, caller, &action)? => action,
        _ => return no_action(id),
    };
    if a.project.is_some() && a.project != action.project {
        return invalid("an outward action's project never changes: record a new one");
    }
    let before = action.clone();
    if let Some(kind) = &a.kind {
        action.kind = outward_kind(kind).or_else(invalid)?;
    }
    if let Some(counterparty) = &a.counterparty {
        action.counterparty = outward_counterparty(counterparty).or_else(invalid)?;
    }
    if let Some(summary) = &a.summary {
        action.summary = outward_summary(summary).or_else(invalid)?;
    }
    if let Some(references) = &a.references {
        action.references = outward_references(references).or_else(invalid)?;
    }
    if let Some(status) = a.status {
        action.status = status;
    }
    if a.item.is_some() {
        item_of(ctx, action.project.as_ref(), a.item.as_ref())?;
        action.item = a.item.clone();
    }
    // Whether an approved email or invite went, and what became of it, is
    // what the member reads on its card: the hub's to say (it sends it) and
    // the member's, never a thread's; but on a hub that sends none, the
    // thread's that did (`thread_settles_draft`, the hub's word).
    if !matches!(caller, Caller::Member) && !a.thread_settles_draft && (action.status != before.status || action.summary != before.summary) && drafted(ctx, &before)? {
        return not_allowed("this action is an approved email's or invite's: Pill sets its `status` and `summary` as it sends it, or the member does, never a thread. Its `references` and `item` can be changed");
    }
    // Nothing new: nothing written, and nobody told again.
    if action == before {
        return Ok(Output::OutwardAction { id: action.id, project: action.project, status: action.status, updated: false });
    }
    // A settled one opened again takes open room, as a new one does, on
    // its own recorder's side.
    if before.status != OutwardActionStatus::Open && action.status == OutwardActionStatus::Open {
        open_room(ctx, action.project.as_ref(), action.recorder)?;
    }
    action.updated_at = ctx.now;
    ctx.put(&mut action)?;
    ctx.emit(
        EventKind::OutwardActionUpdated,
        ctx::row_ref(&action),
        json!({ "action": action.id, "project": action.project, "kind": action.kind, "status": action.status, "by": ctx.actor }),
    );
    Ok(Output::OutwardAction { id: action.id, project: action.project, status: action.status, updated: true })
}

/// The outward action an answered ask's part records on its yes (an
/// outward draft, or a pre-flight that names an `outward_kind`), in the
/// same step as the answer: of the ask's project, thread and item (the
/// item only when it is that project's), whose as the asking thread's
/// would be. Each field is held to what `outward.record` takes, cut where
/// a member's words are longer, so a yes is never lost to a long subject.
pub(crate) fn record_for_ask(ctx: &mut Ctx, ask: &Ask, kind: &str, counterparty: &str, summary: &str, references: &[String]) -> R<OutwardActionId> {
    fn cut(text: &str, most: usize) -> String {
        let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
        line.chars().take(most).collect::<String>().trim_end().to_owned()
    }
    let kind = outward_kind(kind).or_else(invalid)?;
    let counterparty = outward_counterparty(&cut(counterparty, OUTWARD_COUNTERPARTY_MOST)).or_else(invalid)?;
    let summary = outward_summary(&cut(summary, OUTWARD_SUMMARY_MOST)).or_else(invalid)?;
    let given: Vec<String> = references.iter().map(|r| cut(r, OUTWARD_REFERENCE_MOST)).filter(|r| !r.is_empty()).take(OUTWARD_REFERENCES_MOST).collect();
    let references = outward_references(&given).or_else(invalid)?;
    let recorder = match &ask.thread {
        Some(thread) => match caller_of(ctx.conn, &Actor::Thread { thread: thread.clone() }) {
            Ok(caller) => caller.recorder(),
            Err(_) => OutwardRecorder::Owner,
        },
        None => OutwardRecorder::Owner,
    };
    let item = match (&ask.item, &ask.project) {
        (Some(item), Some(project)) => ctx.get::<Item>(item.as_str())?.filter(|found| found.project.as_ref() == Some(project)).map(|found| found.id),
        _ => None,
    };
    open_room(ctx, ask.project.as_ref(), recorder)?;
    let mut action = OutwardAction {
        id: ctx.id(),
        project: ask.project.clone(),
        thread: ask.thread.clone(),
        recorder,
        kind,
        counterparty,
        references,
        summary,
        status: OutwardActionStatus::Open,
        item,
        created_at: ctx.now,
        updated_at: ctx.now,
        rev: Revision::ZERO,
        created_rev: Revision::ZERO,
    };
    ctx.put(&mut action)?;
    ctx.emit(
        EventKind::OutwardActionRecorded,
        ctx::row_ref(&action),
        json!({ "action": action.id, "project": action.project, "thread": action.thread, "kind": action.kind, "status": action.status, "by": ctx.actor, "ask": ask.id }),
    );
    Ok(action.id)
}
