//! `assistant.note.write` and `assistant.note.resolve` (Assistant Hive Mind
//! S1): the notes the owner's assistant and the conversations that share
//! its hive mind keep for one another. One that takes the place of an
//! active note settles it in the same step. Who may touch which is
//! `crate::assistant_note`'s rule; every refusal that could say another
//! contact or note is there says it as if it were not.

use pill_proto::*;
use rusqlite::types::Value as Sql;
use serde_json::json;

use crate::assistant_note::{caller_of, may_mutate, may_read, Caller};
use crate::ctx::{self, invalid, no, not_allowed, Ctx, R};

fn no_note<T>(id: &AssistantNoteId) -> R<T> {
    no(Rejected::not_found(RowRef::new(RowKind::AssistantNote, id.to_string())))
}

fn no_contact<T>(id: &ContactId) -> R<T> {
    no(Rejected::not_found(RowRef::new(RowKind::Contact, id.to_string())))
}

/// The note `id` as `caller` may read it, else refused as not there.
fn seen(ctx: &Ctx, caller: &Caller, id: &AssistantNoteId) -> R<AssistantNoteRow> {
    match ctx.get::<AssistantNoteRow>(id.as_str())? {
        Some(found) if may_read(ctx.conn, caller, &found)? => Ok(found),
        _ => no_note(id),
    }
}

/// The note `id` as `caller` may settle or supersede it: one it reads
/// ([`seen`], else not there) and may change ([`may_mutate`]), else
/// refused as not its own.
fn mutable(ctx: &Ctx, caller: &Caller, id: &AssistantNoteId) -> R<AssistantNoteRow> {
    let found = seen(ctx, caller, id)?;
    if !may_mutate(caller, &found) {
        return not_allowed(format!("{} settles and replaces only the notes it wrote or those kept with it alone: the owner settles the rest", caller.who()));
    }
    Ok(found)
}

/// The contact a note names, for the owner's side: there (a thread of
/// his: one it reaches), a person or a group, not blocked; `with_owner`
/// never his own (a note with him alone is `owner_only`).
fn owners_contact(ctx: &Ctx, caller: &Caller, scope: AssistantNoteScope, id: &ContactId) -> R<ContactId> {
    let contact = match ctx.get::<Contact>(id.as_str())? {
        Some(c) if matches!(caller, Caller::Member) || crate::reduce::assistant::open_contact_on(ctx.conn, &c)? => c,
        _ => return no_contact(id),
    };
    if contact.tier() == Tier::Blocked {
        return not_allowed(format!("{} is blocked: unblock them to keep a note with them", contact.name_for(&ctx.actor)));
    }
    if scope == AssistantNoteScope::WithOwner && contact.tier() == Tier::Owner {
        return invalid("a note kept with you alone is `owner_only`");
    }
    Ok(contact.id)
}

/// The contact a note is kept with or about, as `caller` may name it:
/// `with_owner` needs one (a contact's conversation: its own, left out);
/// a contact's conversation names none but its own, refused before any
/// other is looked for.
fn contact_for(ctx: &Ctx, caller: &Caller, scope: AssistantNoteScope, given: Option<&ContactId>) -> R<Option<ContactId>> {
    match caller {
        Caller::Contact { me, .. } => match given {
            Some(id) if *id != me.id => not_allowed(format!("{} keeps notes about its own contact alone", caller.who())),
            _ if scope == AssistantNoteScope::WithOwner => Ok(Some(me.id.clone())),
            other => Ok(other.cloned()),
        },
        _ => match given {
            Some(id) => owners_contact(ctx, caller, scope, id).map(Some),
            None if scope == AssistantNoteScope::WithOwner => invalid("a `with_owner` note names the contact it is kept with (`contact_id`)"),
            None => Ok(None),
        },
    }
}

pub(crate) fn write(ctx: &mut Ctx, a: &AssistantNoteWrite) -> R<Output> {
    let caller = caller_of(ctx.conn, &ctx.actor)?;
    // What a contact's conversation may keep, decided by its own rights
    // before anything is looked for.
    if let Caller::Contact { me, mode, .. } = &caller {
        match a.scope {
            AssistantNoteScope::OwnerOnly => return not_allowed(format!("{} keeps no owner-only notes: those are the owner's alone", caller.who())),
            AssistantNoteScope::TrustedCircle if *mode != AssistantHiveMindMode::TrustedCircle || me.is_private_from_contacts() => {
                return not_allowed(format!("{} shares no Trusted circle notes: keep it `with_owner`", caller.who()));
            }
            _ => {}
        }
    }
    let title = assistant_note_title(&a.title).or_else(invalid)?;
    let body = assistant_note_body(&a.body).or_else(invalid)?;
    let contact_id = contact_for(ctx, &caller, a.scope, a.contact_id.as_ref())?;
    // The note it takes the place of: an active one of the same scope (and,
    // kept with one contact, the same contact), seen by the caller.
    let mut replaced = match &a.supersedes {
        None => None,
        Some(old) => {
            let found = mutable(ctx, &caller, old)?;
            if found.scope != a.scope || (a.scope == AssistantNoteScope::WithOwner && found.contact_id != contact_id) {
                return invalid(format!("note {old} is kept for another scope or contact: supersede one of the same"));
            }
            if found.status != AssistantNoteStatus::Active {
                return invalid(format!("note {old} is {} already: supersede an active one", found.status.as_str()));
            }
            Some(found)
        }
    };
    // Each side within a cap of its own (P2-1): a contact's conversations
    // within theirs, the owner's side within its own, so no contact crowds
    // out the owner or another contact. A note that takes the place of one
    // of the same side's adds none to it; one that takes the place of the
    // other side's (the owner superseding a contact's, or a contact one
    // kept with it by the owner) adds one to its own side's, and is held
    // to that side's cap (N1).
    let author = match &caller {
        Caller::Contact { me, .. } => Some(me.id.clone()),
        _ => None,
    };
    if replaced.as_ref().is_none_or(|old| old.author_contact_id != author) {
        let active = Sql::Text(AssistantNoteStatus::Active.as_str().into());
        match &caller {
            Caller::Contact { me, .. } => {
                let theirs = ctx.count(RowKind::AssistantNote, "status = ? AND json_extract(body, '$.author_contact_id') = ?", &[active, Sql::Text(me.id.to_string())])?;
                if theirs >= ASSISTANT_NOTES_PER_CONTACT_ACTIVE_MOST {
                    return invalid(format!("{} keeps at most {ASSISTANT_NOTES_PER_CONTACT_ACTIVE_MOST} active notes: settle or supersede one first", caller.who()));
                }
            }
            _ => {
                let owners = ctx.count(RowKind::AssistantNote, "status = ? AND json_extract(body, '$.author_contact_id') IS NULL", &[active])?;
                if owners >= ASSISTANT_NOTES_ACTIVE_MOST {
                    return invalid(format!("the owner's assistant keeps at most {ASSISTANT_NOTES_ACTIVE_MOST} active notes: settle or supersede one first"));
                }
            }
        }
    }
    let retention = super::retention::sources(&a.retention_sources)?;
    let (author_contact_id, author_channel) = match &caller {
        Caller::Contact { me, line, .. } => (Some(me.id.clone()), line.clone()),
        other => (None, other.thread().and_then(|t| t.assistant.as_ref()).map(|tag| tag.line.clone())),
    };
    let author_channel = author_channel.map(|line| line.chars().take(ASSISTANT_NOTE_CHANNEL_MOST).collect::<String>()).filter(|line| !line.trim().is_empty());
    let mut note = AssistantNoteRow {
        id: ctx.id(),
        scope: a.scope,
        contact_id,
        author_contact_id,
        author_thread: caller.thread().map(|t| t.id.clone()),
        author_channel,
        title,
        body,
        status: AssistantNoteStatus::Active,
        supersedes: replaced.as_ref().map(|old| old.id.clone()),
        superseded_by: None,
        retention_sources: retention,
        at: ctx.now,
        updated_at: ctx.now,
        rev: Revision::ZERO,
        created_rev: Revision::ZERO,
    };
    ctx.put(&mut note)?;
    ctx.emit(
        EventKind::AssistantNoteWritten,
        ctx::row_ref(&note),
        json!({ "note": note.id, "scope": note.scope, "contact_id": note.contact_id, "author_contact_id": note.author_contact_id, "supersedes": note.supersedes, "by": ctx.actor }),
    );
    if let Some(old) = replaced.as_mut() {
        old.status = AssistantNoteStatus::Settled;
        old.superseded_by = Some(note.id.clone());
        old.updated_at = ctx.now;
        ctx.put(old)?;
        ctx.emit(EventKind::AssistantNoteSettled, ctx::row_ref(&*old), json!({ "note": old.id, "scope": old.scope, "superseded_by": note.id, "by": ctx.actor }));
    }
    Ok(Output::AssistantNote { id: note.id, scope: note.scope, status: AssistantNoteStatus::Active, superseded: replaced.map(|old| old.id) })
}

pub(crate) fn resolve(ctx: &mut Ctx, a: &AssistantNoteResolve) -> R<Output> {
    let caller = caller_of(ctx.conn, &ctx.actor)?;
    let mut note = mutable(ctx, &caller, &a.id)?;
    if note.status != AssistantNoteStatus::Active {
        return invalid(format!("note {} is {} already", note.id, note.status.as_str()));
    }
    note.status = AssistantNoteStatus::Settled;
    note.updated_at = ctx.now;
    ctx.put(&mut note)?;
    ctx.emit(EventKind::AssistantNoteSettled, ctx::row_ref(&note), json!({ "note": note.id, "scope": note.scope, "superseded_by": null, "by": ctx.actor }));
    Ok(Output::AssistantNote { id: note.id, scope: note.scope, status: AssistantNoteStatus::Settled, superseded: None })
}

/// A note whose words came from a retention-bound integration, purged
/// (`hub.retention_purge`): its words scrubbed, settled, and gone from
/// every list and search, tombstoned in place. Whether it was there.
pub(crate) fn retention_purge(ctx: &mut Ctx, id: &str, takes: &dyn Fn(&RetentionSource) -> bool) -> R<bool> {
    let Some(mut note) = ctx.get::<AssistantNoteRow>(id)? else { return Ok(false) };
    note.retention_sources.retain(|s| !takes(s));
    note.title = RETENTION_REMOVED_LINE.to_owned();
    note.body = RETENTION_REMOVED_LINE.to_owned();
    let was = note.status;
    note.status = AssistantNoteStatus::Settled;
    note.updated_at = ctx.now;
    ctx.put(&mut note)?;
    ctx.remove(RowKind::AssistantNote, id)?;
    if was != AssistantNoteStatus::Settled {
        ctx.emit(EventKind::AssistantNoteSettled, ctx::row_ref(&note), json!({ "note": note.id, "scope": note.scope, "superseded_by": null, "by": ctx.actor, "why": RETENTION_REMOVED_LINE }));
    }
    Ok(true)
}
