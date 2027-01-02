//! The Assistant (`pill_proto::assistant`), the record's part.
//!
//! What comes in on a line is gated here before any thread hears it: the
//! owner (You, on any of his lines) goes to his assistant thread; an
//! approved contact (or their linked agent) to their own conversation,
//! which runs only where they run; a blocked one is dropped quietly;
//! anyone else, 1:1 or group, is **held** as a request (deny by default).
//! A group is never let in because the owner is one of its participants:
//! it is bound only by the owner approving it. A held message's
//! attachments are never fetched until the owner reveals one.
//!
//! Every change the owner (or his own assistant) makes to people, lines
//! and rules is written to the audit in plain words with what it changed,
//! so it can be undone with one command.
//!
//! Every assistant session is tagged with its contact, tier and line
//! (`context: message_assistant`). What a session whose contact stores
//! memory says, in and out, is written to `assistant_memory`, which Memory
//! searches by contact and attributes on every hit.

use pill_proto::command::*;
use pill_proto::*;
use rusqlite::types::Value as Sql;
use serde::Serialize;
use serde_json::{json, Value};

use super::{created, named};
use crate::ctx::{self, conflict, invalid, not_allowed, Ctx, Stored, R};

// ------------------------------------------------------------- callers

/// The owner's own assistant thread: the workspace's assistant thread.
pub(crate) fn is_owners_assistant(ctx: &Ctx, thread: &ThreadId) -> R<bool> {
    Ok(ctx
        .get::<Workspace>(WORKSPACE_KEY)?
        .and_then(|w| w.assistant_thread)
        .is_some_and(|own| &own == thread))
}

/// Whether a thread is a run of a workspace routine, a turn of one, or a
/// thread under one: what never writes on a channel itself, but hands what
/// it found to the owner's assistant
/// (`channel::WORKSPACE_ROUTINE_CHANNEL_REFUSED`).
///
/// The owner's assistant thread is never one (a routine run in it, or a
/// routine's turn of it, included), nor anything under it, nor a contact's
/// conversation. Up the thread's lineage (its parent, helper or handoff;
/// outside any project, the thread that started it with no parent), each
/// thread read once, all the way to its root: the first routine's run met
/// decides ([`workspace_routine_owns`]), and so does a thread whose turn
/// now is a workspace routine's (one a routine sent to an existing
/// thread), or one such a turn still holds ([`Thread::routine_hold`],
/// until a member's turn takes it). Those are read before the routine that
/// opened it, so a workspace routine's turn of a project routine's thread
/// is held too. A thread with no routine above it is not one. A lineage
/// that comes back on itself, which no command makes, is one outside any
/// project (fail closed).
pub(crate) fn is_workspace_routine_thread(conn: &rusqlite::Connection, row: &Thread) -> R<bool> {
    let assistant = ctx::get::<Workspace>(conn, WORKSPACE_KEY)?.and_then(|w| w.assistant_thread);
    let mut seen = std::collections::HashSet::new();
    let mut at: std::borrow::Cow<'_, Thread> = std::borrow::Cow::Borrowed(row);
    loop {
        if assistant.as_ref() == Some(&at.id) || at.contact_conversation() {
            return Ok(false);
        }
        if held_by(conn, &at)?.is_some() {
            return Ok(true);
        }
        if let ThreadOrigin::Routine { routine, .. } = &at.origin {
            return workspace_routine_owns(conn, routine, &at);
        }
        let next = match (&at.parent, &at.origin) {
            (Some(parent), _) => parent.thread.clone(),
            (None, ThreadOrigin::Thread { thread }) if at.project.is_none() => thread.clone(),
            _ => return Ok(false),
        };
        if !seen.insert(at.id.clone()) {
            return Ok(at.project.is_none());
        }
        match ctx::get::<Thread>(conn, next.as_str())? {
            Some(next) => at = std::borrow::Cow::Owned(next),
            None => return Ok(false),
        }
    }
}

/// Whether `row` is the owner's assistant thread, or a thread that works for
/// it beside `by`: one whose end is told up to it ([`told_line`]), so what
/// is written into it comes back into his assistant thread as its report.
/// What a workspace routine's run acts on none of
/// (`run::routine_kept_from_assistant`).
///
/// `by` itself is never one, nor is a thread held as it is
/// ([`is_workspace_routine_thread`]) that is of its own line, under it or
/// one it is under, or that it works beside under a held one: a thread of
/// his assistant's that a workspace routine's turn holds steers the helpers
/// it started, they write to it, and they write to each other. What those
/// write goes nowhere the held one above them does not stop it: the nearest
/// thread both are told up to is the one that must be held. Under one that
/// nothing holds, or under the assistant thread alone, two held threads are
/// beside each other still. One `by` is under that nothing holds (a helper
/// whose helper the routine posts into, or one a member's turn let go) is
/// one: woken by `by`, it could write on a channel itself. The assistant
/// thread is one even to a thread under it.
pub(crate) fn is_assistants_beside(conn: &rusqlite::Connection, by: &Thread, row: &Thread) -> R<bool> {
    let Some(assistant) = ctx::get::<Workspace>(conn, WORKSPACE_KEY)?.and_then(|w| w.assistant_thread) else { return Ok(false) };
    if row.id == assistant {
        return Ok(true);
    }
    if row.id == by.id {
        return Ok(false);
    }
    let over_row = told_line(conn, row)?;
    if !over_row.contains(&assistant) {
        return Ok(false);
    }
    if !is_workspace_routine_thread(conn, row)? {
        return Ok(true);
    }
    let over_by = told_line(conn, by)?;
    if over_row.contains(&by.id) || over_by.contains(&row.id) {
        return Ok(false);
    }
    let shared = over_row.iter().take_while(|up| **up != assistant).find(|up| over_by.contains(up));
    Ok(match shared {
        Some(shared) => match ctx::get::<Thread>(conn, shared.as_str())? {
            Some(shared) => !is_workspace_routine_thread(conn, &shared)?,
            None => true,
        },
        None => true,
    })
}

/// The threads what `row` ends with is told up to, nearest first
/// ([`pill_proto::waited_parent_of`]: a helper's parent, the thread a
/// handoff took over from, the thread that started one with no parent;
/// never a fork's source). A thread begun in a project with no parent (a
/// discussion there) is that project's work and ends the walk, as it does
/// for [`is_workspace_routine_thread`]. So does a thread that is gone,
/// which is told nothing, and a lineage that comes back on itself.
fn told_line(conn: &rusqlite::Connection, row: &Thread) -> R<Vec<ThreadId>> {
    let mut line: Vec<ThreadId> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut at: std::borrow::Cow<'_, Thread> = std::borrow::Cow::Borrowed(row);
    loop {
        if at.parent.is_none() && at.project.is_some() {
            return Ok(line);
        }
        let Some(up) = pill_proto::waited_parent_of(&at).map(|(up, _)| up.clone()) else { return Ok(line) };
        if !seen.insert(up.clone()) {
            return Ok(line);
        }
        line.push(up.clone());
        match ctx::get::<Thread>(conn, up.as_str())? {
            Some(up) => at = std::borrow::Cow::Owned(up),
            None => return Ok(line),
        }
    }
}

/// The workspace routine that holds `at` itself, if any: the hold its
/// turn left ([`Thread::routine_hold`]), else whose turn it is now (a row
/// written before the hold was kept). Its lineage is not read.
fn held_by(conn: &rusqlite::Connection, at: &Thread) -> R<Option<RoutineId>> {
    let turn = match &at.turn_by {
        Some(Actor::Routine { routine }) => Some(routine),
        _ => None,
    };
    for routine in [at.routine_hold.as_ref(), turn].into_iter().flatten() {
        if workspace_routine_owns(conn, routine, at)? {
            return Ok(Some(routine.clone()));
        }
    }
    Ok(None)
}

/// Whether a turn (or steer) of `routine` holds `row` off every channel
/// ([`Thread::routine_hold`]): a workspace routine's
/// ([`workspace_routine_owns`]), never on the owner's assistant thread or
/// a contact's conversation, which are never held.
pub(crate) fn workspace_routine_hold_applies(conn: &rusqlite::Connection, routine: &RoutineId, row: &Thread) -> R<bool> {
    let assistant = ctx::get::<Workspace>(conn, WORKSPACE_KEY)?.and_then(|w| w.assistant_thread);
    if assistant.as_ref() == Some(&row.id) || row.contact_conversation() {
        return Ok(false);
    }
    workspace_routine_owns(conn, routine, row)
}

/// The hold a thread begun by `from` in its lineage (its helper or
/// handoff, or a thread outside any project) takes with it: the first
/// workspace routine's hold met up `from`'s lineage, as
/// [`is_workspace_routine_thread`] walks it, each thread's own hold (or a
/// workspace routine's turn of it) read before its origin. None at the
/// owner's assistant thread or a contact's conversation; a routine's run
/// with no such hold ends the walk with none (its run holds by its origin,
/// which a thread it begins reaches by its lineage), and so does a thread
/// with no lineage left. A thread begun in a project with no parent (a
/// discussion there) inherits nothing: its callers ask only for lineage.
pub(crate) fn inherited_workspace_routine_hold(conn: &rusqlite::Connection, from: &ThreadId) -> R<Option<RoutineId>> {
    hold_up_line(conn, from, false)
}

/// The workspace routine that holds `from` off every channel as it writes
/// now: [`inherited_workspace_routine_hold`], and the routine whose run
/// opened it or one above it. Some just where [`is_workspace_routine_thread`]
/// is true. What a message it sends is marked with
/// ([`QueuedMessage::sender_hold`]).
pub(crate) fn sender_hold(conn: &rusqlite::Connection, from: &ThreadId) -> R<Option<RoutineId>> {
    hold_up_line(conn, from, true)
}

/// The first workspace routine's hold met up `from`'s lineage, `from` read
/// first. A routine's run with no hold on it ends the walk: with that
/// routine where it is a workspace one and `runs` counts, else with none.
fn hold_up_line(conn: &rusqlite::Connection, from: &ThreadId, runs: bool) -> R<Option<RoutineId>> {
    let assistant = ctx::get::<Workspace>(conn, WORKSPACE_KEY)?.and_then(|w| w.assistant_thread);
    let mut seen = std::collections::HashSet::new();
    let Some(mut at) = ctx::get::<Thread>(conn, from.as_str())? else { return Ok(None) };
    loop {
        if assistant.as_ref() == Some(&at.id) || at.contact_conversation() {
            return Ok(None);
        }
        if let Some(routine) = held_by(conn, &at)? {
            return Ok(Some(routine));
        }
        if let ThreadOrigin::Routine { routine, .. } = &at.origin {
            return Ok(if runs && workspace_routine_owns(conn, routine, &at)? { Some(routine.clone()) } else { None });
        }
        let next = match (&at.parent, &at.origin) {
            (Some(parent), _) => parent.thread.clone(),
            (None, ThreadOrigin::Thread { thread }) if at.project.is_none() => thread.clone(),
            _ => return Ok(None),
        };
        if !seen.insert(at.id.clone()) {
            return Ok(None);
        }
        match ctx::get::<Thread>(conn, next.as_str())? {
            Some(next) => at = next,
            None => return Ok(None),
        }
    }
}

/// Keeps [`Thread::routine_hold`] with the turn that takes `row` now (its
/// `turn_by` just set): a member's turn lets it go, unless it only goes on
/// from a cut one (`goes_on`), which let go as it started of what held it
/// before: what holds it now came into that turn since (a held thread's or
/// a routine's steer), and nothing the member said lets go of it. A
/// workspace routine's turn ([`workspace_routine_hold_applies`]) holds it
/// for that routine; any other (the hub's, a thread's, another routine's)
/// leaves it as it was, so the turns a routine's run leads to (a wake, its
/// own or a peer's message, a job's end) stay held. `turn_by` itself is
/// never made to stick. Whether what a held thread wrote holds it is
/// [`take_senders_hold`]'s.
pub(crate) fn keep_routine_hold(conn: &rusqlite::Connection, row: &mut Thread, goes_on: bool) -> R<()> {
    match &row.turn_by {
        Some(Actor::Member { .. }) if !goes_on => row.routine_hold = None,
        Some(Actor::Routine { routine }) if workspace_routine_hold_applies(conn, routine, row)? => row.routine_hold = Some(routine.clone()),
        _ => {}
    }
    Ok(())
}

/// Holds `row` as it acts from here on what a held thread wrote it (a turn
/// starting now takes its message, or it steers or asks into the turn that
/// runs): a thread a workspace routine holds ([`is_workspace_routine_thread`])
/// writes to one that works for the owner's assistant only while that one is
/// held too ([`is_assistants_beside`]), but what it wrote may be read later.
/// A member's turn may have let `row` go while the message waited, or may yet
/// let go the thread above that alone holds `row`; on that message's turn
/// it would then write on a channel, or to his assistant, what the routine
/// led to. The message is kept, never dropped, and `row` is held with a
/// hold of its own until a member's turn takes it, as any hold is.
///
/// Held for the routine the message says held its sender as it was sent
/// (`sent`, [`QueuedMessage::sender_hold`]), whoever the message is now said
/// to be from and whatever a member let go of since; else for the one that
/// holds any of `senders` now, other than `row` itself (one sent before
/// messages said so, or by a thread held since: fail closed). That sender
/// may be a thread `row` is under: `row` is held through it already, but
/// only until a member's turn lets that one go, which may come while `row`'s
/// turn still acts on what it wrote.
///
/// None is taken by a thread with a hold of its own, nor by one that does
/// not work for the assistant, which a routine's run may write to and which
/// stays free, nor ever by his assistant thread or a contact's conversation.
pub(crate) fn take_senders_hold(conn: &rusqlite::Connection, row: &mut Thread, sent: Option<&RoutineId>, senders: &[ThreadId]) -> R<()> {
    if (sent.is_none() && senders.iter().all(|from| *from == row.id)) || held_by(conn, row)?.is_some() {
        return Ok(());
    }
    let Some(assistant) = ctx::get::<Workspace>(conn, WORKSPACE_KEY)?.and_then(|w| w.assistant_thread) else { return Ok(()) };
    if !told_line(conn, row)?.contains(&assistant) {
        return Ok(());
    }
    if let Some(routine) = sent {
        if workspace_routine_hold_applies(conn, routine, row)? {
            row.routine_hold = Some(routine.clone());
            return Ok(());
        }
    }
    for from in senders.iter().filter(|from| **from != row.id) {
        let Some(routine) = sender_hold(conn, from)? else { continue };
        if workspace_routine_hold_applies(conn, &routine, row)? {
            row.routine_hold = Some(routine);
            return Ok(());
        }
    }
    Ok(())
}

/// Whether `routine`, met on `at` (a run of it, or a turn of it), is a
/// workspace routine whose runs write on no channel: of the workspace, and
/// not a contact's (one owned by a contact there still, not of the owner's
/// tier, as [`routine_contact`] reads it). One that is gone is one where
/// `at` is outside any project (fail closed).
fn workspace_routine_owns(conn: &rusqlite::Connection, routine: &RoutineId, at: &Thread) -> R<bool> {
    let Some(r) = ctx::get::<Routine>(conn, routine.as_str())? else { return Ok(at.project.is_none()) };
    if r.scope != Scope::Workspace {
        return Ok(false);
    }
    let contacts = match r.assistant.as_ref().and_then(|owner| owner.contact.as_ref()) {
        Some(id) => ctx::get::<Contact>(conn, id.as_str())?.is_some_and(|c| c.tier() != Tier::Owner),
        None => false,
    };
    Ok(!contacts)
}

/// The workspace's owner as a member: the active (not revoked) member
/// whose role is `Owner`, the lowest id among them, so it is the same one
/// every time. None while there is none.
pub(crate) fn owner_member(ctx: &Ctx) -> R<Option<MemberId>> {
    owner_member_on(ctx.conn)
}

/// [`owner_member`], read straight from the record.
fn owner_member_on(conn: &rusqlite::Connection) -> R<Option<MemberId>> {
    Ok(ctx::list::<Member>(conn, "revoked = 0", &[])?
        .into_iter()
        .filter(|member| !member.revoked && member.role == MemberRole::Owner)
        .map(|member| member.id)
        .min_by(|a, b| a.as_str().cmp(b.as_str())))
}

/// The owner's assistant thread as it is now: none when there is none, or
/// it, or the project it was moved into, was archived.
pub(crate) fn live_assistant_thread(ctx: &Ctx) -> R<Option<ThreadId>> {
    let Some(thread) = ctx.get::<Workspace>(WORKSPACE_KEY)?.and_then(|w| w.assistant_thread) else { return Ok(None) };
    let Some(row) = ctx.get::<Thread>(thread.as_str())?.filter(|row| row.state != ThreadState::Archived) else { return Ok(None) };
    Ok((!crate::hub::project_archived(ctx, &row)?).then_some(row.id))
}

/// What a move or a seal is told when it would leave the owner's assistant
/// thread, live, with a side in a sealed compartment: from there it would
/// decide on and watch nothing (`SEALED_ASSISTANT`), so it is kept out.
pub(crate) const ASSISTANT_KEPT_UNSEALED: &str = "the owner's assistant thread cannot be moved into a sealed compartment";

/// The owner's assistant thread, not archived itself, whatever its project
/// is. One in an archived project starts no turn, and is not live to
/// [`live_assistant_thread`], yet it is as it was once that project is
/// back: what keeps it out of sealed walls holds it all the same.
pub(crate) fn unarchived_assistant(ctx: &Ctx) -> R<Option<Thread>> {
    let Some(thread) = ctx.get::<Workspace>(WORKSPACE_KEY)?.and_then(|w| w.assistant_thread) else { return Ok(None) };
    Ok(ctx.get::<Thread>(thread.as_str())?.filter(|row| row.state != ThreadState::Archived))
}

/// [`unarchived_assistant`], when it has a side (itself, a parent or its
/// root) in a sealed compartment as the record stands now. None when there
/// is none, it was archived, or it is open.
pub(crate) fn sealed_live_assistant(ctx: &Ctx) -> R<Option<Thread>> {
    let Some(row) = unarchived_assistant(ctx)? else { return Ok(None) };
    Ok(if open_thread(ctx, &row)? { None } else { Some(row) })
}

/// The owner's assistant thread, made for `member` (else the owner's
/// member, `owner_member`) when there is none yet. None when no member can
/// have one: nothing is made then.
pub(crate) fn ensure_assistant_thread(ctx: &mut Ctx, member: Option<&MemberId>) -> R<Option<ThreadId>> {
    if let Some(thread) = live_assistant_thread(ctx)? {
        return Ok(Some(thread));
    }
    let member = match member {
        Some(member) if ctx.get::<Member>(member.as_str())?.is_some_and(|m| !m.revoked) => Some(member.clone()),
        _ => owner_member(ctx)?,
    };
    match member {
        Some(member) => Ok(Some(super::channel::assistant_thread(ctx, &member)?)),
        None => Ok(None),
    }
}

/// The owner, the hub, or the owner's own assistant thread. Every other
/// thread (a contact's conversation of any tier, a project thread) is
/// refused: managing the assistant is the owner's. His assistant thread
/// with a side in a sealed compartment (moved into one, or its project
/// sealed since) is refused as that, before any row it names is read.
fn owner_side(ctx: &Ctx, what: &str) -> R<()> {
    match &ctx.actor {
        Actor::Member { .. } | Actor::Hub => Ok(()),
        Actor::Thread { thread } => {
            if is_owners_assistant(ctx, thread)? {
                return open_assistant(ctx, thread);
            }
            let tier = ctx
                .get::<Thread>(thread.as_str())?
                .and_then(|t| t.assistant)
                .map(|tag| tag.contact_tier.label());
            match tier {
                Some(tier) => not_allowed(format!(
                    "{what} is the owner's: a {tier} contact's assistant may not change the assistant"
                )),
                None => not_allowed(format!("{what} is the owner's, or his own assistant's")),
            }
        }
        _ => not_allowed(format!("{what} is the owner's, or his own assistant's")),
    }
}

/// The owner alone (or the hub).
fn owner_only(ctx: &Ctx, what: &str) -> R<()> {
    match &ctx.actor {
        Actor::Member { .. } | Actor::Hub => Ok(()),
        _ => not_allowed(format!("{what} is the owner's alone")),
    }
}

// ------------------------------------------- an SMS in someone's name

/// Whether the new-senders policy given would take an SMS from the owner's
/// own number as his, where now it is held. One that says what is kept
/// already, as an older client's may, changes nothing.
pub(crate) fn policy_lets_sms_in(conn: &rusqlite::Connection, a: &PolicySetUnknown) -> R<bool> {
    let now = ctx::get::<Workspace>(conn, WORKSPACE_KEY)?.is_some_and(|w| w.assistant.unknown.lets_owner_sms_in());
    Ok(a.policy.lets_owner_sms_in() && !now)
}

/// Whether approving a request as asked lets in an SMS that proves nothing
/// of who sent it, as the owner's own word or a contact's who does more than
/// chat: what it releases, and for a contact their next ones too once none is
/// left waiting.
pub(crate) fn approval_lets_sms_in(conn: &rusqlite::Connection, a: &ContactApprove) -> R<bool> {
    let Some(request) = ctx::get::<AssistantRequest>(conn, a.request.as_str())? else { return Ok(false) };
    if !matches!(request.conversation, Conversation::Direct) || !request.held.iter().any(|m| m.transport == Some(Transport::Basic) && released_by(a, m)) {
        return Ok(false);
    }
    let into = match &a.contact {
        Some(id) => ctx::get::<Contact>(conn, id.as_str())?,
        None => None,
    };
    if let Some(into) = into.as_ref().filter(|c| c.tier() == Tier::Owner || (c.access.is_some() && !a.change_access)) {
        let policy = ctx::get::<Workspace>(conn, WORKSPACE_KEY)?.map(|w| w.assistant.unknown).unwrap_or_default();
        return Ok(!policy.proves(into, Some(Transport::Basic)));
    }
    // Another match than the one confirmed: `approve` refuses it, saying so.
    if a.preapproval.is_some() && a.preapproval != request.maybe {
        return Ok(false);
    }
    let tier = match request.maybe.as_ref().filter(|_| a.confirm_preapproval) {
        Some(pre) => ctx::get::<Preapproval>(conn, pre.as_str())?.map(|pre| pre.tier),
        None => Some(a.access.tier),
    };
    Ok(!matches!(tier, None | Some(Tier::ReadOnly | Tier::Blocked)) && !into.is_some_and(|c| c.lets_sms_in()))
}

/// Whether a change of a contact would take an SMS in their name as theirs,
/// where now it is held.
pub(crate) fn update_lets_sms_in(conn: &rusqlite::Connection, a: &ContactAssistantUpdate) -> R<bool> {
    Ok(a.sms == Some(true) && !ctx::get::<Contact>(conn, a.contact.as_str())?.is_some_and(|c| c.lets_sms_in()))
}

/// Whether putting back what a change replaced would take an SMS in the
/// owner's or a contact's name as theirs, where now it is held. A row that
/// cannot be read is taken for one that would.
pub(crate) fn undo_lets_sms_in(conn: &rusqlite::Connection, undo: &Undo) -> R<bool> {
    for UndoRow { row, before, .. } in &undo.rows {
        let Some(before) = before else { continue };
        let lets = match row.kind {
            RowKind::Workspace => {
                let was = match at_path(before, "assistant.unknown") {
                    Some(policy) => serde_json::from_value::<UnknownPolicy>(policy.clone()).map_or(true, |policy| policy.lets_owner_sms_in()),
                    None => false,
                };
                was && !ctx::get::<Workspace>(conn, WORKSPACE_KEY)?.is_some_and(|w| w.assistant.unknown.lets_owner_sms_in())
            }
            RowKind::Contact => {
                let was = serde_json::from_value::<Contact>(before.clone()).map_or(true, |c| c.lets_sms_in());
                was && !ctx::get::<Contact>(conn, &row.id)?.is_some_and(|c| c.lets_sms_in())
            }
            _ => false,
        };
        if lets {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Whether undoing a change to a contact, left as the change left it (`now`),
/// would turn their public cards on or off. From a thread, `contact.update`
/// does that at once on the member's direct word, else asks him, his alone to
/// answer (`setting::by_thread`, as `card.set_public_links`). An undo from one
/// is stricter: refused even on his word, so it is his alone to make. A row
/// that cannot be read, or a contact no longer there, is taken for one that
/// would.
fn undo_sets_public_cards(row: &UndoRow, now: Option<&Contact>) -> bool {
    // `now` is only ever read for a contact: any other row sets no cards.
    let (RowKind::Contact, Some(before)) = (row.row.kind, &row.before) else { return false };
    serde_json::from_value::<Contact>(before.clone()).map_or(true, |was| now.is_none_or(|now| was.may_share_public_cards() != now.may_share_public_cards()))
}

/// Whether approving a request as asked releases this held message: each
/// where it names none.
fn released_by(a: &ContactApprove, message: &HeldMessage) -> bool {
    a.messages.is_empty() || a.messages.contains(&message.id)
}

// ---------------------------------------------------- contact threads

/// A contact's own conversation (any tier but the owner's): its tag, if
/// the thread is one.
pub(crate) fn contact_tag(thread: &Thread) -> Option<&AssistantSession> {
    thread.assistant.as_ref().filter(|tag| tag.contact_tier != Tier::Owner)
}

/// What a contact's conversation may send to the record, whatever tools
/// it was offered: only what [`contact_thread_may_for`] lets their tier and
/// access do, read from the contact as it is now (a contact gone or
/// blocked, nothing).
/// Every other thread is let through to the command's own checks.
pub(crate) fn contact_thread_guard(conn: &rusqlite::Connection, thread: &ThreadId, command: &str) -> R<()> {
    let Some(row) = ctx::get::<Thread>(conn, thread.as_str())? else { return Ok(()) };
    let Some(tag) = contact_tag(&row) else { return Ok(()) };
    // Its wiki mode as it reads now (its tier's preset where the contact
    // was kept before contact wikis): the record's wiki rules then hold
    // each wiki command to whose wiki it may write.
    // Its tier as it reads now too: a trusted contact downgraded or
    // blocked starts no more helpers from the next command on.
    let (tier, caps) = ctx::get::<Contact>(conn, tag.contact_id.as_str())?
        .filter(|c| c.tier() != Tier::Blocked)
        .map(|c| -> R<(Tier, Capabilities)> {
            // A group with a walled person shares no hive mind (Review 2
            // P2-R2-2): its notes and peers are refused before the record's
            // own rules are asked.
            let hive_mind = if group_walled(conn, &c)? { AssistantHiveMindMode::Off } else { c.hive_mind_mode() };
            Ok((c.tier(), Capabilities { wiki: Some(c.wiki_mode()), hive_mind: Some(hive_mind), ..c.caps() }))
        })
        .transpose()?
        .unwrap_or((Tier::Blocked, Capabilities::default()));
    // A contact's helper starts, stops and waits on no subagents of its own
    // (one level deep alone): held as a tier that starts none.
    let tier = if is_contact_helper(&row) { Tier::Custom } else { tier };
    if contact_thread_may_for(command, tier, &caps) {
        return Ok(());
    }
    not_allowed(format!(
        "{}'s assistant can't do that: it only talks with them on their line, and never touches your projects, boards or settings",
        tag.name_told()
    ))
}

/// A contact's conversation reads and writes contact wikis alone: a wiki
/// command of one that names a `project` is refused before any project is
/// looked for, in the words the wiki's own rules give
/// (`wiki::scope_to_write`), so nothing says whether the project is there.
/// Every other thread is let through to the command's own checks.
pub(crate) fn contact_wiki_names_no_project(conn: &rusqlite::Connection, thread: &ThreadId, command: &Command) -> R<()> {
    let names_project = match command {
        Command::WikiWrite(a) => a.project.is_some(),
        Command::WikiFlagStale(a) => a.project.is_some(),
        Command::WikiVerify(a) => a.project.is_some(),
        Command::WikiArchive(a) | Command::WikiUnarchive(a) => a.project.is_some(),
        Command::WikiMove(a) => a.project.is_some(),
        Command::WikiSplit(a) => a.project.is_some(),
        Command::WikiAssetUpload(a) => a.project.is_some(),
        Command::WikiPin(a) => a.project.is_some(),
        Command::WikiCheckWatchPaths(a) => a.project.is_some(),
        Command::WikiClearReview(a) => a.project.is_some(),
        _ => false,
    };
    if !names_project {
        return Ok(());
    }
    let Some(row) = ctx::get::<Thread>(conn, thread.as_str())? else { return Ok(()) };
    let name = match Owners::of(conn)?.whose(&row)? {
        whose if whose.owners() => return Ok(()),
        Whose::Tagged(tag) => tag.name_told(),
        Whose::Contact { id, .. } => match ctx::get::<Contact>(conn, id.as_str())? {
            Some(contact) => contact.name_or_kind(),
            None => return not_allowed("this conversation reads and writes contact wikis alone, never a project's"),
        },
        Whose::Owner | Whose::Work => return Ok(()),
    };
    not_allowed(format!("{name}'s assistant reads and writes contact wikis alone, never a project's"))
}

/// A contact's conversation reaches only threads of the same contact:
/// never the owner's assistant, another contact's, or a thread of work.
/// Any other caller is let through.
pub(crate) fn same_contact_only(ctx: &Ctx, target: &Thread) -> R<()> {
    let Actor::Thread { thread } = &ctx.actor else { return Ok(()) };
    if thread == &target.id {
        return Ok(());
    }
    let Some(caller) = ctx.get::<Thread>(thread.as_str())? else { return Ok(()) };
    let Some(tag) = contact_tag(&caller) else { return Ok(()) };
    if target.assistant.as_ref().is_some_and(|theirs| theirs.contact_id == tag.contact_id) {
        return Ok(());
    }
    not_allowed(format!("{}'s assistant only writes in {}'s own conversations", tag.name_told(), tag.name_told()))
}

/// The most subagents one contact's conversations keep at work at once
/// (running, queued, or waited on): what they run is the owner's to spend.
pub(crate) const CONTACT_ACTIVE_HELPERS_MAX: usize = 4;

/// Whether `row` is a contact's helper: tagged with a contact (any tier
/// but the owner's) and started as a helper under one of their
/// conversations. It starts, stops and waits on no subagents of its own.
pub(crate) fn is_contact_helper(row: &Thread) -> bool {
    contact_tag(row).is_some() && row.parent.as_ref().is_some_and(|parent| parent.parent_as == ParentAs::Helper)
}

/// A contact that starts subagents no more (downgraded, its tools off, or
/// blocked): each helper of theirs still at work is stopped (its queue
/// cleared, its turn interrupted or its wait for a turn let go), and none
/// of their conversations waits on one any more, so a stale helper's end
/// wakes nothing. Read by the contact's id alone, so it stops the helpers
/// of a contact gone too (an undo that removes the contact it made).
pub(crate) fn stop_contact_helpers(ctx: &mut Ctx, contact: &ContactId) -> R<()> {
    let theirs: Vec<Thread> = ctx
        .list::<Thread>("1", &[])?
        .into_iter()
        .filter(|t| t.state != ThreadState::Archived && t.assistant.as_ref().is_some_and(|tag| &tag.contact_id == contact))
        .collect();
    let helpers: Vec<ThreadId> = theirs.iter().filter(|t| is_contact_helper(t)).map(|t| t.id.clone()).collect();
    if helpers.is_empty() {
        return Ok(());
    }
    for id in &helpers {
        let mut row: Thread = ctx.need(id.as_str())?;
        if !row.queued.is_empty() {
            row.queued.clear();
            ctx.put(&mut row)?;
        }
        if row.turn.is_some() || matches!(row.state, ThreadState::Running | ThreadState::Queued) {
            let by = std::mem::replace(&mut ctx.actor, Actor::Hub);
            let stopped = super::run::thread_interrupt(ctx, &OnThread { thread: id.clone() });
            ctx.actor = by;
            stopped?;
        }
    }
    for parent in &theirs {
        let mut row: Thread = ctx.need(parent.id.as_str())?;
        let state = |row: &Thread| (row.waits_on_helpers.len(), row.helper_answers_pending.len(), row.helper_answers_pending_directed.len(), row.helper_wait_armed, row.helper_wait_indefinite, row.helper_wake_on_blocked, row.helper_wait_until);
        let before = state(&row);
        row.waits_on_helpers.retain(|id| !helpers.contains(id));
        row.helper_answers_pending.retain(|id| !helpers.contains(id));
        row.helper_answers_pending_directed.retain(|pending| !helpers.contains(&pending.helper));
        row.helper_wait_indefinite = false;
        // Waiting on none, nothing of the wait is left to wake it.
        if row.waits_on_helpers.is_empty() {
            row.helper_wait_armed = false;
            row.helper_wake_on_blocked = false;
            row.helper_wait_until = None;
        }
        if state(&row) != before {
            ctx.put(&mut row)?;
        }
    }
    Ok(())
}

/// Whether a contact changed from access `was` leaves a machine it ran on
/// directly because it may run there no more: it ran exposed
/// ([`target_exposes`]), is moved off that (elsewhere, or to nowhere yet),
/// and as it reads now runs only isolated.
fn leaves_the_host(ctx: &Ctx, was: Option<&ContactAccess>, contact: &Contact) -> R<bool> {
    let ran = was.and_then(|a| a.runs_at.as_ref());
    let runs = contact.access.as_ref().and_then(|a| a.runs_at.as_ref());
    Ok(match ran {
        Some(at) => ran != runs && contact.requires_isolated_runtime() && target_exposes(ctx, at)?,
        None => false,
    })
}

/// After a contact's access changed from `was`: one that may run on no
/// machine now (restricted, or blocked) has every turn of its threads that
/// is not known to be isolated stopped, its helpers' and its conversations',
/// wherever it was set to run: moved to a VM first, a turn begun on the
/// machine before goes on there. What waits in a conversation is kept, and
/// runs next where it runs now. Any other has its helpers stopped where it
/// starts none now ([`contact_access_stops_helpers`]).
fn stop_what_access_ended(ctx: &mut Ctx, was: Option<&ContactAccess>, contact: &Contact) -> R<()> {
    let off_host = leaves_the_host(ctx, was, contact)?;
    let held = contact.requires_isolated_runtime();
    let exposed = match held || contact.tier() == Tier::Blocked {
        true => {
            // A turn let in and not placed yet is judged as the hub places
            // it (`run::turn_started`): stopped only where it was let in at
            // a machine.
            let isolates = |access: Option<&ContactAccess>| match access.and_then(|a| a.runs_at.as_ref()) {
                Some(at) => target_isolates(ctx, at),
                None => Ok(false),
            };
            let judged_later = held && isolates(was)? && isolates(contact.access.as_ref())?;
            threads_not_isolated(ctx, &contact.id, judged_later)?
        }
        false => Vec::new(),
    };
    if off_host || !exposed.is_empty() || contact_access_stops_helpers(was, contact.access.as_ref()) {
        stop_contact_helpers(ctx, &contact.id)?;
    }
    interrupt_all(ctx, exposed)
}

/// A contact that may run on no machine at all now (gone, say): its helpers
/// stop, and every turn of its conversations not known to be isolated.
pub(crate) fn stop_exposed_contact(ctx: &mut Ctx, contact: &ContactId) -> R<()> {
    let exposed = threads_not_isolated(ctx, contact, false)?;
    stop_contact_helpers(ctx, contact)?;
    interrupt_all(ctx, exposed)
}

/// A sandbox provider keeps its sandboxes isolated no more: nothing that ran
/// in one is known to be isolated now, and each contact there that runs only
/// isolated has its helpers and its conversations' turns there stopped.
pub(crate) fn sandbox_exposed(ctx: &mut Ctx, provider: &SandboxProviderId) -> R<()> {
    // One on a machine now (moved off the sandbox) runs there, whatever it
    // is set to.
    let there = |t: &Thread| {
        t.node.is_none()
            && (t.turn_sandbox_provider.as_ref() == Some(provider) || t.sandbox_provider.as_ref() == Some(provider) || matches!(&t.runs_at, Some(RunsAt::Sandbox(at)) if at == provider))
    };
    let mut contacts: Vec<ContactId> = Vec::new();
    for mut thread in ctx.list::<Thread>("1", &[])?.into_iter().filter(there) {
        if thread.turn_isolated || thread.session_isolated {
            thread.turn_isolated = false;
            thread.session_isolated = false;
            ctx.put(&mut thread)?;
        }
        if !crate::hub::contact_isolated_only(ctx, &thread)? {
            continue;
        }
        if let Some(tag) = contact_tag(&thread) {
            if !contacts.contains(&tag.contact_id) {
                contacts.push(tag.contact_id.clone());
            }
        }
    }
    for contact in &contacts {
        stop_exposed_contact(ctx, contact)?;
    }
    Ok(())
}

/// The conversations of a contact whose turn runs and is not known to be
/// isolated ([`Thread::turn_isolated`]), or a helper's that is not. With
/// `placed_only`, not one the hub has yet to say it placed. One queued runs
/// nothing: it is weighed again where its contact runs now.
fn threads_not_isolated(ctx: &Ctx, contact: &ContactId, placed_only: bool) -> R<Vec<ThreadId>> {
    Ok(ctx
        .list::<Thread>("state = 'running'", &[])?
        .into_iter()
        .filter(|t| t.assistant.as_ref().is_some_and(|tag| &tag.contact_id == contact))
        .filter(|t| match is_contact_helper(t) {
            // No word of where its harness launched it follows its start.
            true => !t.session_isolated,
            false => !t.turn_isolated && !(placed_only && t.turn_unsaid),
        })
        .map(|t| t.id)
        .collect())
}

/// Each conversation's turn interrupted, by the hub's word. A helper among
/// them was stopped already ([`stop_contact_helpers`]).
fn interrupt_all(ctx: &mut Ctx, threads: Vec<ThreadId>) -> R<()> {
    for thread in threads {
        if ctx.get::<Thread>(thread.as_str())?.is_none_or(|t| is_contact_helper(&t)) {
            continue;
        }
        let by = std::mem::replace(&mut ctx.actor, Actor::Hub);
        let stopped = super::run::thread_interrupt(ctx, &OnThread { thread });
        ctx.actor = by;
        stopped?;
    }
    Ok(())
}

/// Whether a change of a contact's access, from `was` to `now`, stops its
/// helpers: downgraded from starting subagents, its tools off, blocked, or
/// no access left (a contact gone, or one kept before tiers, which starts
/// none). Any other change (a fine-tuned contact's memory or wiki, its
/// tools still on; a trusted one renamed) leaves its helpers at work.
fn contact_access_stops_helpers(was: Option<&ContactAccess>, now: Option<&ContactAccess>) -> bool {
    let was_subagents = was.is_some_and(|a| pill_proto::contact_starts_subagents(a.tier, &a.caps));
    let Some(now) = now else { return true };
    let now_subagents = pill_proto::contact_starts_subagents(now.tier, &now.caps);
    (was_subagents && !now_subagents) || now.tier == Tier::Blocked || !now.caps.run_tools
}

/// Whether a contact's conversation (its tag) may start subagents of its
/// own, read from the contact as it is now: a trusted one that runs tools
/// (`pill_proto::contact_starts_subagents`). A contact gone, blocked or
/// downgraded starts none, whatever its tag still says.
pub(crate) fn contact_starts_helpers(ctx: &Ctx, tag: &AssistantSession) -> R<bool> {
    Ok(ctx
        .get::<Contact>(tag.contact_id.as_str())?
        .is_some_and(|c| pill_proto::contact_starts_subagents(c.tier(), &c.caps())))
}

/// What a contact's conversation `by` may ask of `thread.create`, checked
/// before anything else is looked up: a helper of its own and nothing that
/// names the owner's workspace (a project, role, outcome, item, ask, place,
/// target, folder, paths or handoff) or another lineage, so nothing it names says
/// whether a row is there. Then, as its contact reads now, only a trusted
/// one that runs tools starts one; any other contact is refused (one that
/// names a model or harness as the member's alone, as before). What it
/// starts is held as a helper under it (`parent` forced), on a model of the
/// workspace's it names by its name, case aside, or a harness's or
/// provider's name for it, never one switched off.
pub(crate) fn contact_helper_create(ctx: &Ctx, by: &Thread, a: &ThreadCreate) -> R<ThreadCreate> {
    let Some(tag) = contact_tag(by) else {
        return not_allowed("only a contact's conversation starts a contact's helper");
    };
    contact_helper_names_nothing(tag, &by.id, a)?;
    // One level deep: a contact's helper starts none of its own.
    if is_contact_helper(by) {
        return not_allowed(format!("{}'s assistant can't do that: a helper starts no helpers of its own", tag.name_told()));
    }
    // A sealed-in conversation (a line's rule routed it into a sealed
    // project) starts none: what it starts would be outside its wall.
    if !open_thread_on(ctx.conn, by)? {
        return not_allowed(format!("{}'s assistant can't do that: a sealed conversation starts no subagents", tag.name_told()));
    }
    if by.project.is_some() {
        return not_allowed(format!("{}'s assistant can't do that: a conversation in a project starts no subagents", tag.name_told()));
    }
    if !contact_starts_helpers(ctx, tag)? {
        if a.model.is_some() || a.harness.is_some() {
            return ctx::no(Rejected::MembersOnly { command: "thread.create".into() });
        }
        return not_allowed(format!(
            "{}'s assistant starts no subagents: only a trusted contact's that runs tools does",
            tag.name_told()
        ));
    }
    // Its task is given now: a helper waited on with nothing to do would
    // keep the conversation waiting for ever.
    if !a.first_message.as_deref().is_some_and(|text| !text.trim().is_empty()) {
        return invalid(format!("{}'s assistant gives a subagent its task as it starts it: say what it is to do in its first message", tag.name_told()));
    }
    // A few at a time per contact: what runs is the owner's to spend.
    let active = ctx
        .list::<Thread>("1", &[])?
        .into_iter()
        .filter(|t| t.state != ThreadState::Archived && is_contact_helper(t))
        .filter(|t| t.assistant.as_ref().is_some_and(|theirs| theirs.contact_id == tag.contact_id))
        .filter(|t| matches!(t.state, ThreadState::Running | ThreadState::Queued) || by.waits_on_helpers.contains(&t.id))
        .count();
    if active >= CONTACT_ACTIVE_HELPERS_MAX {
        return not_allowed(format!(
            "{}'s assistant can't do that now: {CONTACT_ACTIVE_HELPERS_MAX} subagents already work for them; wait for one to finish, or stop one first",
            tag.name_told()
        ));
    }
    let model = match &a.model {
        Some(wanted) => Some(contact_model(ctx, wanted)?),
        None => None,
    };
    Ok(ThreadCreate {
        model,
        parent: Some(ThreadParent { thread: by.id.clone(), parent_as: ParentAs::Helper }),
        ..a.clone()
    })
}

/// A contact's conversation's `thread.create`, refused at the store before
/// any guard looks a row up (`setting::guard` would say whether a project
/// named is there): what [`contact_helper_create`] refuses of what it
/// names. Every other command and thread is let through.
pub(crate) fn contact_create_names_nothing(conn: &rusqlite::Connection, thread: &ThreadId, command: &Command) -> R<()> {
    let Command::ThreadCreate(a) = command else { return Ok(()) };
    let Some(row) = ctx::get::<Thread>(conn, thread.as_str())? else { return Ok(()) };
    let Some(tag) = contact_tag(&row) else { return Ok(()) };
    contact_helper_names_nothing(tag, &row.id, a)
}

/// What a contact's conversation (`tag`, thread `by`) names of the owner's
/// workspace or another lineage on `thread.create`: refused, in words that
/// look nothing up.
fn contact_helper_names_nothing(tag: &AssistantSession, by: &ThreadId, a: &ThreadCreate) -> R<()> {
    let named = [
        ("project", a.project.is_some()),
        ("role", a.role.is_some()),
        ("outcomes", !a.outcomes.is_empty()),
        ("claim_item", a.claim_item.is_some()),
        ("claim_lease_ms", a.claim_lease_ms.is_some()),
        ("expected_holder_role", a.expected_holder_role.is_some()),
        ("ask", a.ask.is_some()),
        ("place", a.place.is_some()),
        ("target", a.target.is_some()),
        ("sandbox_image", a.sandbox_image.is_some()),
        ("anywhere", a.anywhere),
        ("paths", !a.paths.is_empty()),
        ("folder", a.folder.is_some()),
        ("worktree", a.worktree.is_some()),
        ("focus_paths", !a.focus_paths.is_empty()),
        // A handoff is a board post of a project or told to a worker of one:
        // never a contact's helper's (P0-A2 N3).
        ("handoff", a.handoff.as_ref().is_some_and(|v| !v.is_null())),
        ("handoff_post", a.handoff_post.is_some()),
    ];
    if let Some((field, _)) = named.iter().find(|(_, given)| *given) {
        return not_allowed(contact_names_nothing(tag, field));
    }
    if a.parent.as_ref().is_some_and(|parent| parent.thread != *by || parent.parent_as != ParentAs::Helper) {
        return not_allowed(contact_names_nothing(tag, "parent"));
    }
    if a.origin.as_ref().is_some_and(|origin| *origin != ThreadOrigin::Thread { thread: by.clone() }) {
        return not_allowed(contact_names_nothing(tag, "origin"));
    }
    Ok(())
}

/// What a contact's conversation is told naming `field` on a helper it
/// starts: in its guard's words, with no command or argument shown as one.
fn contact_names_nothing(tag: &AssistantSession, field: &str) -> String {
    format!(
        "{}'s assistant can't do that: it starts only a helper of its own conversation, where it runs, and names no {}",
        tag.name_told(),
        field.replace('_', " ")
    )
}

/// A model a contact's conversation names for its helper, as the workspace
/// calls it: by its name, its name case aside, or a harness's or provider's
/// name for it, never one switched off. Unknown or off, refused naming the
/// models it may choose and their harnesses alone (never an account, a
/// provider, a key or an address), so the next call names one of them.
pub(crate) fn contact_model(ctx: &Ctx, wanted: &str) -> R<String> {
    let wanted = wanted.trim();
    let on: Vec<Model> = ctx.list::<Model>("1", &[])?.into_iter().filter(|m| m.state != ModelState::Off).collect();
    let alias = |m: &Model| {
        m.names.harnesses.iter().map(|n| n.name.as_str()).chain(m.names.providers.iter().map(|n| n.name.as_str())).any(|n| n.trim().eq_ignore_ascii_case(wanted))
    };
    let found = on
        .iter()
        .find(|m| m.name == wanted)
        .or_else(|| on.iter().find(|m| m.name.eq_ignore_ascii_case(wanted)))
        .or_else(|| on.iter().find(|m| alias(m)));
    if let Some(found) = found {
        return Ok(found.name.clone());
    }
    let mut choices: Vec<String> = on
        .iter()
        .map(|m| {
            let mut harnesses: Vec<&str> = m.names.harnesses.iter().map(|n| n.harness.as_str()).collect();
            harnesses.sort_unstable();
            harnesses.dedup();
            if harnesses.is_empty() { m.name.clone() } else { format!("{} ({})", m.name, harnesses.join(", ")) }
        })
        .collect();
    choices.sort();
    if choices.is_empty() {
        return invalid(format!("there is no model {wanted} to choose here, and none is on: leave the model out"));
    }
    invalid(format!("there is no model {wanted} to choose here: name one of {}, or leave the model out", choices.join("; ")))
}

/// A helper a contact's conversation starts with `thread.create` is held
/// as theirs ([`contain_helper`]: the same tag and hard pin, where they
/// run) and kept from the owner's workspace: outside every project, in no
/// role, no folder, path, outcome or ask of anyone's, answering no channel
/// itself (its parent replies to them) and carrying no member's word. Its
/// network is never more than its parent's.
pub(crate) fn contain_contact_helper(ctx: &Ctx, parent: &Thread, helper: &mut Thread) -> R<()> {
    if contact_tag(parent).is_none() {
        return not_allowed("only a contact's conversation starts a contact's helper");
    }
    contain_helper(ctx, parent, helper)?;
    helper.project = None;
    helper.role = None;
    helper.target = None;
    helper.folder = None;
    helper.shares_folder = false;
    helper.paths = Vec::new();
    helper.granted_paths = Vec::new();
    helper.outcomes = Vec::new();
    helper.ask = None;
    helper.reply_on = None;
    helper.turn_reply_on = None;
    helper.directed_by = None;
    if helper.vm_network.is_none() {
        helper.vm_network = parent.vm_network;
    }
    Ok(())
}

/// A contact's conversation's helper that answers no channel conversation
/// (none it replies on, none its turn answers) writes on no channel: it
/// answers the conversation that started it, which replies to them. Any
/// other thread is let through to the send's own checks.
pub(crate) fn contact_helper_writes_nowhere(row: &Thread) -> R<()> {
    let Some(tag) = contact_tag(row) else { return Ok(()) };
    let helper = row.parent.as_ref().is_some_and(|parent| parent.parent_as == ParentAs::Helper);
    if helper && row.reply_on.is_none() && row.turn_reply_on.is_none() {
        return not_allowed(format!(
            "a helper of {}'s assistant writes on no channel: it answers the conversation that started it, which replies to them",
            tag.name_told()
        ));
    }
    Ok(())
}

/// A contact's conversation (or helper) naming a thread to write to, steer,
/// stop or wait on: one that is not the same contact's (missing, archived
/// or open, the owner's, work, or another contact's) is refused before
/// anything of it is read, word for word as a missing one, so no id tells
/// whether it is there. Any other caller is let through.
pub(crate) fn contact_target_or_ghost(ctx: &Ctx, target: &ThreadId) -> R<()> {
    let Actor::Thread { thread } = &ctx.actor else { return Ok(()) };
    if thread == target {
        return Ok(());
    }
    let Some(caller) = ctx.get::<Thread>(thread.as_str())? else { return Ok(()) };
    let Some(tag) = contact_tag(&caller) else { return Ok(()) };
    let theirs = ctx
        .get::<Thread>(target.as_str())?
        .is_some_and(|row| row.assistant.as_ref().is_some_and(|their| their.contact_id == tag.contact_id));
    if theirs {
        return Ok(());
    }
    ctx::no(Rejected::not_found(RowRef::new(RowKind::Thread, target.as_str())))
}

/// Whether `thread` is a contact's conversation.
pub(crate) fn is_contact_thread(thread: &Thread) -> bool {
    contact_tag(thread).is_some()
}

/// Refused to a contact's conversation: what is the owner's work.
pub(crate) fn no_contact_thread(ctx: &Ctx, what: &str) -> R<()> {
    let Actor::Thread { thread } = &ctx.actor else { return Ok(()) };
    let Some(caller) = ctx.get::<Thread>(thread.as_str())? else { return Ok(()) };
    match contact_tag(&caller) {
        Some(tag) => not_allowed(format!("{}'s assistant can't change {what}: that is your work, not theirs", tag.name_told())),
        None => Ok(()),
    }
}

/// A routine owned by a contact (not `You`): that contact.
pub(crate) fn routine_contact(ctx: &Ctx, routine: &Routine) -> R<Option<Contact>> {
    let Some(id) = routine.assistant.as_ref().and_then(|owner| owner.contact.clone()) else { return Ok(None) };
    Ok(ctx.get::<Contact>(id.as_str())?.filter(|c| c.tier() != Tier::Owner))
}

/// A thread a contact's routine starts runs as that contact: tagged with
/// them on the routine's line, hard-pinned to where they run (waiting when
/// that is not ready, never the host), outside every project, and replying
/// to them on that line. One the owner's routine starts is his
/// ([`owners_line`]).
///
/// A routine with no assistant owner runs as whose the thread its
/// proposal was accepted in is (`proposed_in`), read as the record keeps
/// it, removed or not ([`Owners::through_removed`]), as [`Owners::whose`]
/// tells its runs: the owner's own makes it his; a contact's conversation
/// makes it theirs, tagged and pinned as theirs, outside every project
/// (refused while that contact is blocked or gone, as a contact's
/// routine is); work leaves it work. So a run started by hand, or once it
/// is turned on again, after that thread is removed is never work. The
/// routine is never made the assistant's own.
pub(crate) fn as_routines_contact(ctx: &mut Ctx, row: &mut Thread, routine: &Routine) -> R<()> {
    let Some(owner) = &routine.assistant else {
        let proposed = match &routine.proposed_in {
            Some(thread) => super::registry::any_thread(ctx.conn, thread.as_str())?,
            None => None,
        };
        let Some(proposed) = proposed else { return Ok(()) };
        match Owners::through_removed(ctx.conn)?.whose(&proposed)? {
            Whose::Work => {}
            // The owner's own, tagged or not (`Whose::owners`).
            Whose::Owner | Whose::Tagged(AssistantSession { contact_tier: Tier::Owner, .. }) => owners_line(ctx, row, None)?,
            Whose::Tagged(tag) => as_contact(ctx, row, &tag.contact_id, &tag.line, None, "the thread that routine was proposed in")?,
            Whose::Contact { id, line } => as_contact(ctx, row, &id, &line, None, "the thread that routine was proposed in")?,
        }
        return Ok(());
    };
    match &owner.contact {
        // `You`: the owner's own, as any thread of theirs; on a line, in
        // their own conversation there, so that is where it answers.
        None => owners_line(ctx, row, owner.line.as_deref())?,
        Some(id) => {
            let line = owner.line.clone().unwrap_or_default();
            as_contact(ctx, row, id, &line, owner.line.as_deref(), "that routine's owner")?;
        }
    }
    Ok(())
}

/// A routine's run as contact `id`'s, on `line`: refused while they are
/// blocked or gone (`who` says whose that is); the owner's own (his
/// tier) on `routines_line`; else tagged with them, outside every
/// project, pinned to where they run, and replying to them on `line` when
/// the routine names a line of its own (`routines_line`: a contact's own
/// routine's). A run of a routine only proposed in their conversation
/// replies to nobody: as a workspace routine's run it writes on no channel.
fn as_contact(ctx: &Ctx, row: &mut Thread, id: &ContactId, line: &str, routines_line: Option<&str>, who: &str) -> R<()> {
    let contact: Contact = match ctx.get::<Contact>(id.as_str())? {
        Some(c) if c.tier() != Tier::Blocked => c,
        _ => return not_allowed(format!("{who} is blocked or gone: it starts nothing")),
    };
    if contact.tier() == Tier::Owner {
        return owners_line(ctx, row, routines_line);
    }
    row.project = None;
    row.role = None;
    row.target = None;
    tag_thread(ctx, row, &contact, line, false)?;
    // Never anywhere but where they run.
    if row.runs_at.is_none() {
        row.place = None;
        row.pinned_place = None;
    }
    if routines_line.is_some() {
        row.reply_on = contact
            .addresses
            .iter()
            .find(|at| at.channel == line)
            .map(|at| ReplyOn { channel: line.to_owned(), to: ChannelAddress { kind: at.kind.clone().unwrap_or_default(), address: at.address.clone() }, last_id: None });
    }
    Ok(())
}

/// A thread the owner's routine starts is his own conversation: outside
/// any project, tagged his (his tier: placed as any thread of his) once
/// there is an owner's contact, so it is held from threads of work as his
/// assistant thread is (before that, it is told his by its routine,
/// [`Owners::whose`]). On a line it is bound to his own conversation there
/// (the line's `member_address`), but as a workspace routine's run it
/// writes on no channel itself ([`is_workspace_routine_thread`]): what
/// needs him, its asks included, it hands to his assistant thread
/// (`assistant.a2a.send`), which decides whether and how to tell him, never
/// the hub. None known yet: left unbound. One started in a project is that
/// project's work, and stays untagged.
fn owners_line(ctx: &Ctx, row: &mut Thread, line: Option<&str>) -> R<()> {
    let line = line.filter(|line| !line.is_empty());
    if row.project.is_none() && row.assistant.is_none() {
        if let Some(owner) = owner_in(ctx)? {
            let on = match line {
                Some(line) => line.to_owned(),
                None => super::channel::owners_tag_line(ctx, &owner)?,
            };
            tag_thread(ctx, row, &owner, &on, false)?;
        }
    }
    let Some(line) = line else { return Ok(()) };
    if let Some(own) = ctx.get::<Channel>(line)?.and_then(|channel| channel.member_address) {
        row.reply_on = Some(ReplyOn { channel: line.to_owned(), to: own, last_id: None });
        row.turn_reply_on = row.reply_on.clone();
    }
    Ok(())
}

/// The owner's contact, if there is one yet. None is made here.
pub(crate) fn owner_in(ctx: &Ctx) -> R<Option<Contact>> {
    owner_contact_on(ctx.conn)
}

/// Every contact of the owner's tier not gone, by id: read through the
/// contact index on [`crate::schema::CONTACT_OWNER`], never every contact.
pub(crate) fn owner_contacts_sql() -> String {
    format!("SELECT body FROM {} WHERE ({}) = 1 ORDER BY id", crate::schema::table(RowKind::Contact), crate::schema::CONTACT_OWNER)
}

/// Every contact of the owner's tier ([`owner_contacts_sql`]), by id: one,
/// as a rule.
pub(crate) fn owner_contacts_on(conn: &rusqlite::Connection) -> R<Vec<Contact>> {
    let mut stmt = conn.prepare_cached(&owner_contacts_sql())?;
    let mut rows = stmt.query([])?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        let body: String = row.get(0)?;
        let contact: Contact = serde_json::from_str(&body)?;
        if contact.tier() == Tier::Owner {
            out.push(contact);
        }
    }
    Ok(out)
}

/// The owner's contact, if there is one yet: the first of his tier by id,
/// as reading every contact in the record's order found it.
pub(crate) fn owner_contact_on(conn: &rusqlite::Connection) -> R<Option<Contact>> {
    Ok(owner_contacts_on(conn)?.into_iter().next())
}

/// A helper a contact's conversation's harness starts is theirs too: the
/// same tag and hard pin, outside every project, and only where their
/// access runs tools. Gives the one place it may start at. A helper the
/// owner's own (his assistant thread, a helper of it, a run of his
/// routine: [`Owners::whose`]) starts outside any project is his: tagged
/// his (his tier: placed as any thread of his, with no pin) once there is
/// an owner's contact, so it is held from threads of work and reads its
/// parent as its parent does. One started in a project is that project's
/// work, and stays untagged.
pub(crate) fn contain_helper(ctx: &Ctx, parent: &Thread, helper: &mut Thread) -> R<Option<Vec<PlaceId>>> {
    if helper.project.is_none() && helper.assistant.is_none() && Owners::of(ctx.conn)?.whose(parent)?.owners() {
        match parent.assistant.as_ref().filter(|tag| tag.contact_tier == Tier::Owner) {
            Some(tag) => helper.assistant = Some(tag.clone()),
            None => {
                if let Some(owner) = owner_in(ctx)? {
                    let line = super::channel::owners_tag_line(ctx, &owner)?;
                    tag_thread(ctx, helper, &owner, &line, false)?;
                }
            }
        }
        return Ok(None);
    }
    let Some(tag) = contact_tag(parent) else { return Ok(None) };
    // One level deep, its harness's helpers too.
    if is_contact_helper(parent) {
        return not_allowed(format!("a helper of {}'s assistant starts no helpers of its own", tag.name_told()));
    }
    let Some(contact) = ctx.get::<Contact>(tag.contact_id.as_str())?.filter(|c| c.tier() != Tier::Blocked && c.caps().run_tools) else {
        return not_allowed(format!("{}'s assistant doesn't run tools, so it starts no helpers", tag.name_told()));
    };
    helper.assistant = parent.assistant.clone();
    helper.runs_at = parent.runs_at.clone();
    // The harness runs it beside itself, and no `hub.turn_started` judges
    // where. For a contact that runs only isolated, as they read now, it is
    // refused unless they are set to run in an isolated sandbox and the
    // parent's own session is known to be isolated: never by the parent's pin
    // or machine alone.
    if contact.requires_isolated_runtime() {
        let runs_at = contact.access.as_ref().and_then(|a| a.runs_at.clone());
        let isolated = match &runs_at {
            Some(at) => target_isolates(ctx, at)?,
            None => false,
        };
        if !isolated {
            return not_allowed(crate::hub::CONTACT_NOT_ISOLATED);
        }
        if let Some(why) = crate::hub::helpers_exposed(ctx, parent)? {
            return not_allowed(why);
        }
        helper.runs_at = runs_at;
    }
    helper.target = None;
    helper.project = None;
    helper.reply_on = None;
    let place = match &helper.runs_at {
        Some(target) => place_of(ctx, target)?,
        None => None,
    };
    // Their own isolated cloud sandbox: the helper runs in it too, at no
    // place ([`crate::hub::in_cloud_sandbox`]).
    if place.is_none() && crate::hub::in_cloud_sandbox(ctx, helper)? {
        helper.place = None;
        helper.pinned_place = None;
        return Ok(Some(Vec::new()));
    }
    let Some(place) = place else {
        return conflict(format!("where {}'s assistant runs isn't ready, so it starts no helpers", tag.name_told()));
    };
    helper.place = Some(place.clone());
    helper.pinned_place = Some(place.clone());
    Ok(Some(vec![place]))
}

// --------------------------------------------------------------- lines

/// A line by its name. To a thread (the owner's assistant), a line kept
/// for a sealed compartment is told word for word as one that is not
/// there ([`open_channel_on`]).
fn line_named(ctx: &Ctx, name: &str) -> R<Channel> {
    match ctx.get::<Channel>(name.trim())? {
        Some(line) if !matches!(ctx.actor, Actor::Thread { .. }) || open_channel_on(ctx.conn, &line)? => Ok(line),
        _ => invalid(format!("there is no line called {}", line_label(name))),
    }
}

/// What kind of handle a line takes.
pub(crate) fn handle_kind(ctx: &Ctx, line: &Channel) -> R<HandleKind> {
    let plugin = super::channel::plugin_of(ctx, line)?;
    let kind = plugin.map(|p| format!("{} {}", p.id, p.name)).unwrap_or_else(|| line.kind.clone());
    Ok(handle_kind_for(&kind, &line.name))
}

/// A handle checked against what its line takes.
fn handle_on(ctx: &Ctx, line: &Channel, text: &str) -> R<ChannelAddress> {
    match normal_handle(handle_kind(ctx, line)?, text) {
        Ok(address) => Ok(address),
        Err(why) => invalid(format!("{} on {}: {why}", text.trim(), line_label(&line.name))),
    }
}

/// Whether a line's people write from addresses of a kind: one its plugin
/// uses, or any kind there is where it names none.
fn kind_used(plugin: Option<&Plugin>, kind: &str) -> bool {
    ADDRESS_KINDS.contains(&kind) && plugin.is_none_or(|p| p.offers.addresses.is_empty() || p.offers.addresses.iter().any(|k| k == kind))
}

/// The kind of a linked agent's address given with none: what it reads as
/// on its line, where the line's people write from that kind, else the one
/// kind they do. None where neither says: a plain `handle` is no answer on
/// a line that does not name it, as it would never match who writes.
fn kind_left_out(plugin: Option<&Plugin>, takes: HandleKind, text: &str) -> Option<String> {
    let named = plugin.is_some_and(|p| !p.offers.addresses.is_empty());
    let reads_as = normal_handle(takes, text).ok().map(|address| address.kind);
    reads_as.filter(|kind| kind_used(plugin, kind) && (named || kind != "handle")).or_else(|| only_kind(plugin))
}

/// An address as one of `kind` is kept, none where it could never match who
/// writes: Pill's own spelling on a line whose form Pill knows (Telegram's
/// people write from a number), as it was given on any other, whose plugin
/// alone says how its addresses are written.
fn written_as(takes: HandleKind, kind: &str, text: &str) -> Option<String> {
    match (takes, kind) {
        (HandleKind::PhoneOrAppleId | HandleKind::Phone, "phone") => normal_phone(text),
        (HandleKind::PhoneOrAppleId | HandleKind::Email, "email") => normal_email(text),
        (HandleKind::Username, "username") => normal_username(text),
        (HandleKind::Username, "user_id") => (!text.starts_with('0') && !text.is_empty() && text.chars().all(|c| c.is_ascii_digit())).then(|| text.to_owned()),
        _ => Some(text.to_owned()),
    }
}

/// A linked agent's address as it is kept: held to what a contact's is
/// (`channel::contact_address`), and always of a kind its line's people
/// write from, so the gate knows the agent and nobody spelled like it.
fn agent_address(ctx: &Ctx, at: &Address) -> R<Address> {
    let line = line_named(ctx, &at.channel)?;
    let plugin = super::channel::plugin_of(ctx, &line)?;
    let takes = handle_kind(ctx, &line)?;
    let (text, on) = (at.address.trim(), line_label(&line.name));
    let kind = match at.kind.as_deref().map(str::trim).filter(|kind| !kind.is_empty()) {
        Some(kind) => kind.to_owned(),
        None => match kind_left_out(plugin.as_ref(), takes, text) {
            Some(kind) => kind,
            None => {
                // Not written as anything the line takes: said in its words.
                handle_on(ctx, &line, text)?;
                let kinds: Vec<&str> = ADDRESS_KINDS.into_iter().filter(|kind| *kind != "group_id" && kind_used(plugin.as_ref(), kind)).collect();
                if kinds.is_empty() {
                    return invalid(format!("{on} takes only groups: no agent writes on it"));
                }
                return invalid(format!("say what kind of address {text} is on {on}: {}", kinds.join(" or ")));
            }
        },
    };
    let mut address = Address { channel: line.name.clone(), address: text.to_owned(), kind: Some(kind.clone()) };
    super::channel::contact_address(ctx, &address)?;
    if kind == "group_id" {
        return invalid(format!("{text} on {on} is a group: an agent is linked by the address it writes from"));
    }
    let Some(canonical) = written_as(takes, &kind, text) else {
        return invalid(format!("{text} on {on} is not written as a {kind} address"));
    };
    address.address = canonical;
    Ok(address)
}

/// The kind the gate gives a linked agent's address kept from before
/// [`agent_address`] checked it (or put back by an undo): the one filled in
/// now where it has none, one there is none of, or a plain `handle` its line
/// does not name. None for any other, a real kind the line's people do not
/// write from included: the owner said it, so its sender is held, never
/// taken for another kind's. None too where nothing says the kind.
fn mended_kind(plugin: Option<&Plugin>, takes: HandleKind, at: &Address) -> Option<String> {
    let unclear = match at.kind.as_deref() {
        None | Some("") => true,
        Some("handle") => !kind_used(plugin, "handle"),
        Some(kind) => !ADDRESS_KINDS.contains(&kind),
    };
    if !unclear || plugin.is_some_and(|p| p.offers.audience == Audience::SelfOnly) {
        return None;
    }
    let text = at.address.trim();
    kind_left_out(plugin, takes, text).filter(|kind| written_as(takes, kind, text).is_some())
}

/// Gives the linked agents on a line the kind their address was kept
/// without ([`mended_kind`]), so each is heard again and nobody spelled like
/// it is. One whose kind nothing says is left as it is, and held.
fn mend_agents(ctx: &mut Ctx, line: &Channel, contacts: &mut [Contact]) -> R<()> {
    let linked = |c: &Contact| c.access.as_ref().and_then(|a| a.agent.as_ref()).is_some_and(|agent| agent.addresses.iter().any(|at| at.channel == line.name));
    if !contacts.iter().any(linked) {
        return Ok(());
    }
    let plugin = super::channel::plugin_of(ctx, line)?;
    let takes = handle_kind(ctx, line)?;
    for contact in contacts.iter_mut().filter(|c| linked(c)) {
        let Some(agent) = contact.access.as_mut().and_then(|a| a.agent.as_mut()) else { continue };
        let mut mended = false;
        for at in agent.addresses.iter_mut().filter(|at| at.channel == line.name) {
            if let Some(kind) = mended_kind(plugin.as_ref(), takes, at) {
                at.kind = Some(kind);
                mended = true;
            }
        }
        if mended {
            ctx.put(contact)?;
        }
    }
    Ok(())
}

/// A contact as a change left it, with the kinds the gate has given its
/// linked agent's addresses since ([`mend_agents`]): traffic, which blocks
/// no undo. Any other change of a kind stays one, made by someone.
fn with_mended_kinds(ctx: &Ctx, after: &Value, now: &Value) -> R<Value> {
    const AT: &str = "/access/agent/addresses";
    let mut after = after.clone();
    let Some(now) = now.pointer(AT).and_then(Value::as_array) else { return Ok(after) };
    if let Some(then) = after.pointer_mut(AT).and_then(Value::as_array_mut) {
        for (then, now) in then.iter_mut().zip(now).filter(|(then, now)| *then != *now) {
            let Ok(mut at) = serde_json::from_value::<Address>(then.clone()) else { continue };
            let Some(line) = ctx.get::<Channel>(&at.channel)? else { continue };
            let Some(kind) = mended_kind(super::channel::plugin_of(ctx, &line)?.as_ref(), handle_kind(ctx, &line)?, &at) else { continue };
            at.kind = Some(kind);
            let mended = json!(at);
            if mended == *now {
                *then = mended;
            }
        }
    }
    Ok(after)
}

/// Refuses a line whose plugin reaches only the member's own line: no
/// handle is added or pre-approved there, as no contact is reached on it
/// (the record's rule for contacts, `channel::contact_address`).
fn reaches_others(ctx: &Ctx, line: &Channel, why: &str) -> R<()> {
    let plugin = super::channel::plugin_of(ctx, line)?;
    if plugin.is_some_and(|plugin| plugin.offers.audience == Audience::SelfOnly) {
        return invalid(format!("{} reaches only the member's own line: {why}", line_label(&line.name)));
    }
    Ok(())
}

// -------------------------------------------------------- where it runs

/// Every target Places offers, safest first; the first ready isolated one
/// (else the first isolated one) is the default for a new contact.
pub(crate) fn targets(ctx: &Ctx) -> R<Vec<RunsAtOption>> {
    targets_in(ctx.conn)
}

/// [`targets`], read from the record outside a change.
pub(crate) fn targets_in(conn: &rusqlite::Connection) -> R<Vec<RunsAtOption>> {
    let workspace: Option<Workspace> = ctx::get(conn, WORKSPACE_KEY)?;
    let places = ctx::list::<Place>(conn, "1", &[])?;
    let mut out: Vec<RunsAtOption> = Vec::new();
    for provider in workspace.iter().flat_map(|w| w.sandbox_providers.iter()) {
        let target = RunsAt::Sandbox(provider.id.clone());
        // Only a provider that runs a contact's thread in a sandbox of its
        // own with none of the account's environment, or one with a place
        // of its own from before: never one for heavy jobs alone, nor one
        // whose sandboxes are not isolated.
        let placed = place_for(&places, &target, &[]).is_some();
        if !provider.supports_isolated_threads() && !placed {
            continue;
        }
        let ready = provider.supports_isolated_threads() || placed;
        out.push(RunsAtOption { class: "sandbox".into(), name: provider.name.clone(), target, default: false, ready });
    }
    // Never an Agent-Managed server: only its project's own threads run there.
    let nodes: Vec<Node> = ctx::list::<Node>(conn, "1", &[])?.into_iter().filter(|n| !n.revoked && n.agent_managed.is_none()).collect();
    for node in &nodes {
        // A node's Isolated VM, as it reports one (`microvm`), or as it
        // says it carries one.
        let vm = pill_proto::vm::MicroVm::of(&node.vm, node.microvm.as_ref());
        if vm.available || node.carries.isolation.iter().any(|i| i == "vm") {
            let target = RunsAt::Vm(node.id.clone());
            let ready = vm.usable() && node.state.takes_work() && place_for(&places, &target, &nodes).is_some();
            out.push(RunsAtOption { class: "vm".into(), name: format!("{}, Isolated VM", node.name), target, default: false, ready });
        }
    }
    for node in &nodes {
        let target = RunsAt::Node(node.id.clone());
        let ready = place_for(&places, &target, &nodes).is_some();
        out.push(RunsAtOption { class: "node".into(), name: node.name.clone(), target, default: false, ready });
    }
    // Never a sandbox offered only for the place it had before: its
    // provider does not keep it isolated.
    let providers = workspace.as_ref().map(|w| w.sandbox_providers.as_slice()).unwrap_or_default();
    let isolated = |o: &RunsAtOption| isolates(providers, &o.target);
    if let Some(first) = out.iter().position(|o| o.ready && isolated(o)).or_else(|| out.iter().position(isolated)) {
        out[first].default = true;
    }
    Ok(out)
}

/// Whether a target keeps what runs there isolated from the machine: an
/// Isolated VM, or a sandbox of a provider that keeps its sandboxes so.
fn isolates(providers: &[SandboxProvider], target: &RunsAt) -> bool {
    match target {
        RunsAt::Sandbox(id) => providers.iter().any(|p| &p.id == id && p.supports_isolated_threads()),
        _ => target.is_isolated(),
    }
}

fn sandbox_providers(ctx: &Ctx) -> R<Vec<SandboxProvider>> {
    Ok(ctx.get::<Workspace>(WORKSPACE_KEY)?.map(|w| w.sandbox_providers).unwrap_or_default())
}

/// [`isolates`], by the workspace's providers as they are now.
pub(crate) fn target_isolates(ctx: &Ctx, target: &RunsAt) -> R<bool> {
    Ok(isolates(&sandbox_providers(ctx)?, target))
}

/// Whether a kept target would run a contact exposed: on a machine
/// directly, or in a sandbox its provider does not keep isolated. One whose
/// provider is gone exposes nothing, as it runs nowhere: it is kept, to
/// fail loudly, never moved by itself.
fn target_exposes(ctx: &Ctx, target: &RunsAt) -> R<bool> {
    Ok(match target {
        RunsAt::Sandbox(id) => sandbox_providers(ctx)?.iter().any(|p| &p.id == id && !p.supports_isolated_threads()),
        _ => !target.is_isolated(),
    })
}

/// Why a contact that runs only isolated is refused a target.
const RUNS_ISOLATED: &str = "untrusted or restricted contacts must run in an isolated VM or sandbox, not directly on a machine";

/// Whether access of `tier` with `caps` may run at `target`.
fn may_run_at(ctx: &Ctx, target: &RunsAt, tier: Tier, caps: &Capabilities) -> R<bool> {
    Ok(!requires_isolated_runtime(tier, caps) || target_isolates(ctx, target)?)
}

/// The safest isolated target Places offers: a sandbox provider that keeps
/// its sandboxes isolated, else a node's isolated VM. Never a node's host
/// directly.
pub(crate) fn default_target(ctx: &Ctx) -> R<Option<RunsAt>> {
    Ok(targets(ctx)?.into_iter().find(|o| o.default).map(|o| o.target))
}

/// The place row a target runs threads at, if there is one.
fn place_for(places: &[Place], target: &RunsAt, _nodes: &[Node]) -> Option<PlaceId> {
    let takes = |p: &&Place| p.kind.takes_threads() && p.state == PlaceState::On;
    match target {
        RunsAt::Place(id) => places.iter().filter(takes).find(|p| &p.id == id).map(|p| p.id.clone()),
        RunsAt::Node(node) => places.iter().filter(takes).find(|p| p.node.as_ref() == Some(node)).map(|p| p.id.clone()),
        // An Isolated VM runs at its node's place; the hub places the turn
        // in the node's VM (its target, `vm:<node>`), never on the node's
        // host, and waits while the VM is unavailable.
        RunsAt::Vm(node) => places.iter().filter(takes).find(|p| p.node.as_ref() == Some(node)).map(|p| p.id.clone()),
        // A sandbox place is the provider's own place row, by its id or
        // its name as the place's provider.
        RunsAt::Sandbox(provider) => places
            .iter()
            .filter(takes)
            .find(|p| p.provider == provider.as_str())
            .map(|p| p.id.clone()),
    }
}

/// The place a target runs at now, for the scheduler.
pub(crate) fn place_of(ctx: &Ctx, target: &RunsAt) -> R<Option<PlaceId>> {
    let places = ctx.list::<Place>("1", &[])?;
    Ok(place_for(&places, target, &[]))
}

/// Whether a target is one Places offers, or a place that takes threads.
fn offered(conn: &rusqlite::Connection, target: &RunsAt) -> R<bool> {
    Ok(targets_in(conn)?.into_iter().any(|o| &o.target == target)
        || matches!(target, RunsAt::Place(id) if ctx::get::<Place>(conn, id.as_str())?.is_some_and(|p| p.kind.takes_threads())))
}

/// Whether where a pre-approval runs is no longer there: its sandbox
/// provider, machine or place removed since, or on a server only its own
/// project's threads run on. A place on a removed machine stands, switched
/// off (`pairing::revoke`), and runs nothing again: gone too. A place only
/// switched off is not, nor an Isolated VM its machine cannot run for now:
/// what waits there runs once it can.
fn target_gone(conn: &rusqlite::Connection, target: &RunsAt) -> R<bool> {
    let node = match target {
        RunsAt::Sandbox(_) => return Ok(!offered(conn, target)?),
        RunsAt::Node(id) | RunsAt::Vm(id) => id.clone(),
        RunsAt::Place(id) => match ctx::get::<Place>(conn, id.as_str())?.filter(|p| p.kind.takes_threads()) {
            None => return Ok(true),
            Some(Place { node: None, .. }) => return Ok(false),
            Some(Place { node: Some(node), .. }) => node,
        },
    };
    Ok(ctx::get::<Node>(conn, node.as_str())?.is_none_or(|n| n.revoked || n.agent_managed.is_some()))
}

/// The pre-approval a waiting request may be, where it is one to confirm: it
/// is live, still stands for this sender ([`match_stands`]), and no contact is
/// reached at their address already ([`holder`]): whoever they were let in as,
/// or an SMS in someone's name, held apart from them. `approve` lets them in as
/// no one else then, only into that contact. What a request names beside that
/// is only kept, and is told to no one as their match. The app's `holderOf`
/// must agree.
pub(crate) fn standing_match(conn: &rusqlite::Connection, request: &AssistantRequest, now: Millis) -> R<Option<Preapproval>> {
    let Some(maybe) = request.maybe.as_ref().filter(|_| request.state == RequestState::Waiting) else { return Ok(None) };
    let Some(pre) = ctx::get::<Preapproval>(conn, maybe.as_str())?.filter(|p| p.live(now)) else { return Ok(None) };
    Ok(if match_stands(conn, now, &pre, request)? && holder(conn, &request.line, &request_address(request), None)?.is_none() { Some(pre) } else { None })
}

/// Whether where a request's match ([`standing_match`]) runs is gone: it is
/// confirmed only with another place chosen (`approve`).
pub(crate) fn match_place_gone(conn: &rusqlite::Connection, request: &AssistantRequest, now: Millis) -> R<bool> {
    match standing_match(conn, request, now)? {
        Some(pre) => target_gone(conn, &pre.runs_at),
        None => Ok(false),
    }
}

/// Whether a pre-approval is not this request's sender's: they are not shown
/// to have its handle, whoever shares the name, or it has none and they give
/// another name. The app's `claimOf` (`assistant/Requests.tsx`) must agree.
fn for_another(pre: &Preapproval, request: &AssistantRequest) -> bool {
    match &pre.handle {
        Some(h) => !written_as_theirs(h, &request.from) && !same_handle(h, &request.from) && !same_username(h, request.from_handle.as_deref()),
        None => !named_as(pre, request),
    }
}

/// Whether a request's sender goes by the name a pre-approval was given.
fn named_as(pre: &Preapproval, request: &AssistantRequest) -> bool {
    pre.name_hint.as_ref().zip(request.name.as_ref()).is_some_and(|(hint, name)| hint.trim().eq_ignore_ascii_case(name.trim()))
}

/// Whether a request's match still stands, the pre-approval or what was said
/// of it having changed since it was offered. It is for this sender
/// ([`for_another`]); and, as `hold_for`, one Not them was said of stands only
/// where that was of an SMS alone, they have written by more since, and its
/// handle is theirs as the gate finds it. The app's `claimOf` must agree.
fn match_stands(conn: &rusqlite::Connection, now: Millis, pre: &Preapproval, request: &AssistantRequest) -> R<bool> {
    if for_another(pre, request) {
        return Ok(false);
    }
    if !request.not_them.contains(&pre.id) {
        return Ok(true);
    }
    let since = request.held.iter().any(|m| m.transport != Some(Transport::Basic));
    if !since || request.not_them_proven.contains(&pre.id) || !pre.live(now) {
        return Ok(false);
    }
    let Some(line) = ctx::get::<Channel>(conn, &request.line)? else { return Ok(false) };
    let only = only_kind(super::channel::plugin_on(conn, &line)?.as_ref());
    let by_handle = pre.handle.as_ref().is_some_and(|h| same_handle(&of_only_kind(h, only.as_deref()), &request.from));
    Ok(by_handle || by_username(std::slice::from_ref(pre), request.from_handle.as_deref(), || blocked_request(conn, &line.name, &request.from))?.is_some())
}

/// Whether the contact a request was let in as is still reached at its
/// address: what waits there since is theirs, and is offered as no one else.
fn still_reached(conn: &rusqlite::Connection, request: &AssistantRequest) -> R<bool> {
    let Some(id) = &request.contact else { return Ok(false) };
    Ok(ctx::get::<Contact>(conn, id.as_str())?.is_some_and(|c| holds(&c, &request.line, &request_address(request))))
}

/// Refuses a target that is not one Places offers, or that is gone.
fn check_target(ctx: &Ctx, target: &RunsAt) -> R<()> {
    if !offered(ctx.conn, target)? || target_gone(ctx.conn, target)? {
        return invalid(match target {
            RunsAt::Vm(_) => "that node offers no isolated VM: choose a target from Places".to_string(),
            _ => "that is not a target in Places: choose a sandbox provider, an isolated VM or a node".to_string(),
        });
    }
    Ok(())
}

/// [`check_target`], for access of `tier` with `caps`: one that runs only
/// isolated is refused a machine directly, and a sandbox its provider does
/// not keep isolated.
fn check_target_for(ctx: &Ctx, target: &RunsAt, tier: Tier, caps: &Capabilities) -> R<()> {
    check_target(ctx, target)?;
    if !may_run_at(ctx, target, tier, caps)? {
        return invalid(RUNS_ISOLATED);
    }
    Ok(())
}

/// Where a new contact runs: as chosen, if its access may run there
/// ([`check_target_for`]), else the safest default, always isolated;
/// refused when Places offers nothing isolated and nothing was chosen.
fn chosen_or_default_for(ctx: &Ctx, chosen: &Option<RunsAt>, tier: Tier, caps: &Capabilities) -> R<RunsAt> {
    match chosen {
        Some(target) => {
            check_target_for(ctx, target, tier, caps)?;
            Ok(target.clone())
        }
        None => match default_target(ctx)? {
            Some(target) => Ok(target),
            None => invalid(
                "choose where it runs: Places has no sandbox provider or isolated VM to default to",
            ),
        },
    }
}

/// What [`targets_in`] calls a node's Isolated VM after the node's own name.
const VM_SUFFIX: &str = ", Isolated VM";

/// The hub's machine when it has no name a person would know it by, as the
/// app says it (`HUB_LABEL`, `client/app/src/settings/placesWords.ts`).
const HUB_LABEL: &str = "Pill hub";

/// What the hub names the place it makes for its own machine
/// (`upkeep::make_hub_node`): no name a person chose, so that place is said
/// by its machine's name.
const HUB_PLACE_NAME: &str = "This machine";

/// A container's own hostname (`box-node-…`, a Docker id): a machine's
/// address, never a name a person chose. The app's `CONTAINER_HOST`
/// (`client/app/src/settings/placesWords.ts`), kept the same.
fn is_container_host(name: &str) -> bool {
    let name = name.trim().to_ascii_lowercase();
    if let Some(rest) = name.strip_prefix("box-node-") {
        return !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit() || b.is_ascii_lowercase() || b == b'-');
    }
    matches!(name.len(), 12 | 32..=64) && name.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// A target in words, for the audit: never an id, and never the hostname
/// the hub's own machine was given by its container ("Pill hub" then). A
/// name a person chose, and every other machine's, is said as it is; the
/// hub's place still called "This machine" by its machine's.
fn target_words(ctx: &Ctx, target: &RunsAt) -> R<String> {
    let place = match target {
        RunsAt::Place(id) => ctx.get::<Place>(id.as_str())?,
        _ => None,
    };
    let node = match target {
        RunsAt::Node(id) | RunsAt::Vm(id) => Some(id),
        RunsAt::Place(_) => place.as_ref().and_then(|p| p.node.as_ref()),
        RunsAt::Sandbox(_) => None,
    };
    let offered = targets(ctx)?.into_iter().find(|o| &o.target == target).map(|o| o.name);
    let Some(name) = offered.or_else(|| place.as_ref().map(|p| p.name.clone())) else {
        return Ok("a place that is gone".into());
    };
    let local = ctx.get::<Workspace>(WORKSPACE_KEY)?.and_then(|w| w.local_node);
    if node.is_none() || node != local.as_ref() {
        return Ok(name);
    }
    let name = match (target, node) {
        (RunsAt::Place(_), Some(id)) if name.trim() == HUB_PLACE_NAME => ctx.get::<Node>(id.as_str())?.map_or(name, |n| n.name),
        _ => name,
    };
    let (machine, suffix) = match (target, name.strip_suffix(VM_SUFFIX)) {
        (RunsAt::Vm(_), Some(machine)) => (machine, VM_SUFFIX),
        _ => (name.as_str(), ""),
    };
    Ok(if is_container_host(machine) { format!("{HUB_LABEL}{suffix}") } else { name })
}

/// Where a contact taken off a machine was moved, for the audit: nowhere
/// yet, when Places offers nothing isolated.
fn moved_words(ctx: &Ctx, to: Option<&RunsAt>) -> R<String> {
    Ok(match to {
        Some(at) => {
            // The only isolated one there is, and it runs nothing now: said,
            // since nothing they write is answered until it does.
            let waits = targets(ctx)?.into_iter().any(|o| &o.target == at && !o.ready);
            format!("moved to {}{}", target_words(ctx, at)?, if waits { " (not ready yet)" } else { "" })
        }
        None => "paused until moved to an isolated VM or sandbox".to_owned(),
    })
}

// ---------------------------------------------------------------- audit

/// A row as it is now, kept to put back on undo.
fn snap<T: Stored + Serialize>(row: &T) -> (RowRef, Option<Value>) {
    (ctx::row_ref(row), serde_json::to_value(row).ok())
}

/// A row that did not exist before this change.
fn fresh<T: Stored>(row: &T) -> (RowRef, Option<Value>) {
    (ctx::row_ref(row), None)
}

/// Writes one audit entry for this change, in plain words, with what to
/// put back to undo it. Keeps the newest [`AUDIT_KEPT`].
fn audit(ctx: &mut Ctx, summary: String, subject: AuditSubject, command: &str, before: Vec<(RowRef, Option<Value>)>) -> R<AuditId> {
    let mut rows = Vec::with_capacity(before.len());
    for (row, before) in before {
        let after = row_json(ctx.conn, &row)?;
        rows.push(UndoRow { after_rev: ctx.rev, row, before, after });
    }
    let id: AuditId = ctx.id();
    let mut entry = AuditEntry {
        id: id.clone(),
        at: ctx.now,
        by: ctx.actor.clone(),
        summary,
        subject,
        command: command.to_owned(),
        undo: (!rows.is_empty()).then_some(Undo { rows }),
        undone_at: None,
        undoes: None,
        rev: Revision::ZERO,
        created_rev: Revision::ZERO,
    };
    ctx.put(&mut entry)?;
    let total = ctx.count(RowKind::AuditEntry, "1", &[])?;
    if total as usize > AUDIT_KEPT {
        let over = total as usize - AUDIT_KEPT;
        let oldest = ctx.keys(RowKind::AuditEntry, &format!("1 ORDER BY at ASC LIMIT {over}"), &[])?;
        for key in oldest {
            ctx.remove(RowKind::AuditEntry, &key)?;
        }
    }
    Ok(id)
}

fn about_contact(contact: &Contact) -> AuditSubject {
    AuditSubject { kind: "contact".into(), id: contact.id.to_string(), name: contact.name.clone() }
}

/// The most of what an audited change says, as a thread reads it.
const AUDIT_SUMMARY_MOST: usize = 1_000;

/// Who an audited change was of: what they went by, and were reached at, in
/// every row it kept and in the one it is about.
#[derive(Default)]
struct ChangeOf {
    group: bool,
    names: Vec<String>,
    addresses: Vec<String>,
    /// A row of it does not read as its kind: what it was reached at is not
    /// known, so nothing it says can be told ([`audit_told`]).
    unread: bool,
}

impl ChangeOf {
    /// A row it kept, none where it does not read as its kind.
    fn read<T: serde::de::DeserializeOwned>(&mut self, row: serde_json::Result<T>) -> Option<T> {
        self.unread |= row.is_err();
        row.ok()
    }

    /// A row as the record keeps it, removed or not.
    fn ever<T: serde::de::DeserializeOwned>(&mut self, conn: &rusqlite::Connection, kind: RowKind, id: &str) -> R<Option<T>> {
        use rusqlite::OptionalExtension;
        let sql = format!("SELECT body FROM {} WHERE id = ?", crate::schema::table(kind));
        let body: Option<String> = conn.prepare_cached(&sql)?.query_row([id], |row| row.get(0)).optional()?;
        Ok(body.and_then(|body| self.read(serde_json::from_str(&body))))
    }

    fn contact(&mut self, contact: &Contact) {
        self.group |= contact.is_group();
        self.names.push(contact.name.clone());
        self.addresses.extend(contact.own_addresses().map(str::to_owned));
    }

    fn preapproval(&mut self, row: &Preapproval) {
        self.names.extend(row.name_hint.clone());
        self.addresses.extend(row.handle.iter().map(|at| at.address.clone()));
    }

    fn request(&mut self, conn: &rusqlite::Connection, row: &AssistantRequest) -> R<()> {
        self.names.extend(row.name.clone());
        self.addresses.push(row.from.address.clone());
        self.addresses.extend(row.from_handle.clone());
        if let Conversation::Group { key, name, participants } = &row.conversation {
            self.group = true;
            self.names.extend(name.clone());
            self.addresses.push(key.clone());
            self.addresses.extend(participants.iter().map(|at| at.address.clone()));
        }
        // Who they were said not to be is named with them.
        for id in row.not_them.iter().chain(&row.maybe) {
            if let Some(pre) = self.ever::<Preapproval>(conn, RowKind::Preapproval, id.as_str())? {
                self.preapproval(&pre);
            }
        }
        Ok(())
    }

    fn routine(&mut self, conn: &rusqlite::Connection, row: &Routine) -> R<()> {
        if let Some(id) = row.assistant.as_ref().and_then(|owner| owner.contact.as_ref()) {
            if let Some(contact) = self.ever::<Contact>(conn, RowKind::Contact, id.as_str())? {
                self.contact(&contact);
            }
        }
        Ok(())
    }
}

/// An audited change as a thread is told it, its words and whom it is about:
/// they name people as they were kept then, a stranger as they named
/// themselves or by their address, which may be on a line the thread does not
/// reach. One with a row that does not read as its kind is told as of someone,
/// and no more (it fails closed). A change that is of no one (a line's, the
/// policy's) only has its words made safe.
pub(crate) fn audit_told(conn: &rusqlite::Connection, entry: &AuditEntry) -> R<AuditEntry> {
    let mut told = entry.clone();
    let (name, kind, id) = (&entry.subject.name, entry.subject.kind.as_str(), entry.subject.id.as_str());
    // A long name is said as it is told where it stands, so what was done is
    // still said.
    let summary = |name_told: &str| if name.chars().count() > SENDER_NAME_MOST { entry.summary.replace(name.as_str(), name_told) } else { entry.summary.clone() };
    let mut of = ChangeOf::default();
    match kind {
        "contact" => {
            if let Some(row) = of.ever::<Contact>(conn, RowKind::Contact, id)? {
                of.contact(&row);
            }
        }
        "preapproval" => {
            if let Some(row) = of.ever::<Preapproval>(conn, RowKind::Preapproval, id)? {
                of.preapproval(&row);
            }
        }
        "request" => {
            if let Some(row) = of.ever::<AssistantRequest>(conn, RowKind::AssistantRequest, id)? {
                of.request(conn, &row)?;
            }
        }
        "routine" => {
            if let Some(row) = of.ever::<Routine>(conn, RowKind::Routine, id)? {
                of.routine(conn, &row)?;
            }
        }
        _ => {
            told.subject.name = pill_proto::untrusted(name, SENDER_NAME_MOST);
            told.summary = pill_proto::untrusted(&summary(&told.subject.name), AUDIT_SUMMARY_MOST);
            return Ok(told);
        }
    }
    if kind != "routine" {
        of.names.push(name.clone());
    }
    for row in entry.undo.iter().flat_map(|undo| &undo.rows) {
        for was in [&row.before, &row.after].into_iter().flatten() {
            let was = was.clone();
            match row.row.kind {
                RowKind::Contact => {
                    if let Some(row) = of.read(serde_json::from_value(was)) {
                        of.contact(&row);
                    }
                }
                RowKind::Preapproval => {
                    if let Some(row) = of.read(serde_json::from_value(was)) {
                        of.preapproval(&row);
                    }
                }
                RowKind::AssistantRequest => {
                    if let Some(row) = of.read(serde_json::from_value(was)) {
                        of.request(conn, &row)?;
                    }
                }
                RowKind::Routine => {
                    if let Some(row) = of.read(serde_json::from_value(was)) {
                        of.routine(conn, &row)?;
                    }
                }
                _ => {}
            }
        }
    }
    if of.unread {
        (told.subject.name, told.summary) = (SOMEONE.to_owned(), format!("Changed {SOMEONE}"));
        return Ok(told);
    }
    let words = ContactWords::of_change(of.group, &of.names, &of.addresses);
    told.subject.name = Some(words.text(name, SENDER_NAME_MOST)).filter(|name| !name.is_empty()).unwrap_or_else(|| words.name().to_owned());
    told.summary = words.text(&summary(&told.subject.name), AUDIT_SUMMARY_MOST);
    Ok(told)
}

/// A row's JSON as it is now, if it is there.
fn row_json(conn: &rusqlite::Connection, row: &RowRef) -> R<Option<Value>> {
    Ok(ctx::any_row(conn, row)?.and_then(|r| serde_json::to_value(&r).ok()).and_then(|v| v.get("row").cloned()))
}

/// What of a row the assistant's changes are made to, by its kind: undo
/// compares and puts back only these, so what traffic writes beside them
/// (a line's counters, a request's last seen, the workspace's notice
/// stamps, a routine's runs) neither blocks an undo nor is rolled back by
/// one. `None`: the whole row.
fn policy_fields(kind: RowKind) -> Option<&'static [&'static str]> {
    match kind {
        RowKind::Channel => Some(&["line"]),
        RowKind::Workspace => Some(&["assistant.unknown"]),
        RowKind::AssistantRequest => Some(&["state", "held", "maybe", "not_them", "not_them_proven", "contact"]),
        // Whose words `does` holds goes back with them (`Routine::local_key`).
        RowKind::Routine => Some(&["name", "when", "does", "state", "assistant", "settings", "gate", "local_key"]),
        RowKind::Thread => Some(&["assistant", "runs_at", "place", "pinned_place"]),
        _ => None,
    }
}

/// What the owner said a sender is not, apart from the rest of a request.
const NOT_THEM: [&str; 2] = ["not_them", "not_them_proven"];

/// The [`policy_fields`] an undo of this row compares and puts back. Of a
/// request, Not them stands apart from what its sender writes and how it is
/// answered: a change of the one alone (another handle for a pre-approval,
/// which lifts it from anyone it was said of) is undone whatever they wrote
/// since, and leaves the other as it is now. A change of both, both. A match
/// that change took from them is in neither ([`match_taken`]), nor is one it
/// left as it was: letting someone in for part of what they wrote says nothing
/// of it, and a change of the pre-approval since may have taken it. Either is
/// offered again apart ([`match_aside`]). (`command`: what made the change.)
fn undo_fields(command: &str, row: &UndoRow) -> Option<Vec<&'static str>> {
    let fields = policy_fields(row.row.kind)?;
    let (RowKind::AssistantRequest, Some(before), Some(after)) = (row.row.kind, &row.before, &row.after) else { return Some(fields.to_vec()) };
    let (said, mut rest): (Vec<&str>, Vec<&str>) = fields.iter().copied().partition(|f| NOT_THEM.contains(f));
    if match_taken(command, row).is_some() {
        rest.clear();
    }
    let differs = |f: &str| at_path(before, f) != at_path(after, f);
    rest.retain(|f| *f != "maybe" || differs(f));
    let changed = |part: &Vec<&str>| part.iter().any(|f| differs(f));
    Some([said, rest].into_iter().filter(changed).flatten().collect())
}

/// What a change of a pre-approval is audited as.
const UPDATE_PREAPPROVAL: &str = "assistant.contact.update_preapproval";

/// What Not them is audited as.
const DISMISS_MATCH: &str = "assistant.request.dismiss_match";

/// The match a changed pre-approval took from a request (`update_preapproval`,
/// which changes nothing else of how it stands). Never what any other change
/// took: the owner said it is not them, or let them in, and that is put back
/// as it was.
fn match_taken(command: &str, row: &UndoRow) -> Option<PreapprovalId> {
    if command != UPDATE_PREAPPROVAL || row.row.kind != RowKind::AssistantRequest {
        return None;
    }
    let read = |row: &Option<Value>| row.clone().and_then(|v| serde_json::from_value::<AssistantRequest>(v).ok());
    let (before, after) = (read(&row.before)?, read(&row.after)?);
    before.maybe.filter(|_| after.maybe.is_none())
}

/// The match a request named before a change whose undo does not put it back
/// itself ([`undo_fields`]): it is offered again if it still stands
/// ([`offer_again`]).
fn match_aside(command: &str, row: &UndoRow) -> Option<PreapprovalId> {
    if row.row.kind != RowKind::AssistantRequest || undo_fields(command, row)?.contains(&"maybe") {
        return None;
    }
    serde_json::from_value::<AssistantRequest>(row.before.clone()?).ok()?.maybe
}

/// Whether the owner said Not them of a request since a change whose undo
/// compares no word of his (`fields`, its [`undo_fields`]), and has not undone
/// it: his later change to it, undone first. The match it names tells nothing
/// of that: another may be offered it since, or none was as the change was made.
fn dismissed_since(ctx: &Ctx, entry: &AuditEntry, row: &UndoRow, fields: Option<&[&str]>) -> R<bool> {
    if row.row.kind != RowKind::AssistantRequest || fields.is_none_or(|f| f.is_empty() || f.contains(&NOT_THEM[0])) {
        return Ok(false);
    }
    let of_it = ctx.list::<AuditEntry>("subject = ?", &[Sql::Text(row.row.id.clone())])?;
    Ok(of_it.iter().any(|e| e.command == DISMISS_MATCH && e.undone_at.is_none() && e.created_rev > entry.created_rev))
}

fn at_path<'a>(value: &'a Value, path: &str) -> Option<&'a Value> {
    path.split('.').try_fold(value, |v, key| v.get(key))
}

/// A group's people as the owner named them, the one part of `members`
/// an audited change makes: each named one by line, handle (a phone by its
/// digits, else case-folded) and name, in order. Who the line showed and
/// the name it showed (`seen_name`, `kind`, someone new) are traffic, which
/// neither blocks an undo nor is rolled back by one.
fn named_members(row: &Value) -> Value {
    let members: Vec<GroupMember> = row.get("members").cloned().and_then(|m| serde_json::from_value(m).ok()).unwrap_or_default();
    let mut named: Vec<(String, String, String)> = members
        .into_iter()
        .filter_map(|m| {
            let key = normal_phone(&m.address).unwrap_or_else(|| m.address.trim().to_lowercase());
            m.name.map(|name| (m.channel, key, name))
        })
        .collect();
    named.sort();
    json!(named)
}

/// A contact as an undo puts it back: `before` whole, but its people as the
/// line shows them now, each named as `before` named them (one named then
/// and gone since is named again).
fn contact_put_back(now: &Value, before: &Value) -> Value {
    let read = |row: &Value| -> Vec<GroupMember> { row.get("members").cloned().and_then(|m| serde_json::from_value(m).ok()).unwrap_or_default() };
    let mut members = read(now);
    for member in &mut members {
        member.name = None;
    }
    for was in read(before).into_iter().filter(|m| m.name.is_some()) {
        match members.iter_mut().find(|m| m.is(&was.channel, &was.handle())) {
            Some(member) => member.name = was.name,
            None => members.push(was),
        }
    }
    let mut row = before.clone();
    if let Some(map) = row.as_object_mut() {
        if members.is_empty() {
            map.remove("members");
        } else {
            map.insert("members".into(), json!(members));
        }
    }
    row
}

/// What a change touched of a row, to compare. (`fields`: [`undo_fields`].)
fn touched(kind: RowKind, fields: Option<&[&str]>, row: &Value) -> Value {
    if kind == RowKind::Contact {
        let mut row = row.clone();
        if let Some(map) = row.as_object_mut() {
            map.remove("rev");
            map.remove("created_rev");
            let named = named_members(&Value::Object(map.clone()));
            map.insert("members".into(), named);
        }
        return row;
    }
    match fields {
        Some(fields) => Value::Array(fields.iter().map(|f| at_path(row, f).cloned().unwrap_or(Value::Null)).collect()),
        None => {
            let mut row = row.clone();
            if let Some(map) = row.as_object_mut() {
                map.remove("rev");
                map.remove("created_rev");
            }
            row
        }
    }
}

/// `before`'s `fields` ([`undo_fields`]) laid onto the row as it is now.
fn merged(kind: RowKind, fields: Option<&[&str]>, now: Option<Value>, before: &Value) -> Value {
    if kind == RowKind::Contact {
        return match now {
            Some(now) => contact_put_back(&now, before),
            None => before.clone(),
        };
    }
    let (Some(fields), Some(mut now)) = (fields, now) else { return before.clone() };
    for field in fields {
        let keys: Vec<&str> = field.split('.').collect();
        let Some((last, parents)) = keys.split_last() else { continue };
        let pointer: String = parents.iter().map(|k| format!("/{k}")).collect();
        if let Some(map) = now.pointer_mut(&pointer).and_then(Value::as_object_mut) {
            match at_path(before, field) {
                Some(v) => {
                    map.insert((*last).to_owned(), v.clone());
                }
                None => {
                    map.remove(*last);
                }
            }
        }
    }
    now
}

/// Offers a request again the match a change took from it, or left it and a
/// later one took ([`match_aside`]), that change being undone: unless another
/// was found since, or they were let in. What no longer stands goes again
/// ([`withdraw_stale_match`]).
fn offer_again(ctx: &mut Ctx, request: &str, pre: PreapprovalId) -> R<()> {
    let Some(mut request) = ctx.get::<AssistantRequest>(request)?.filter(|r| r.state == RequestState::Waiting && r.maybe.is_none()) else { return Ok(()) };
    if still_reached(ctx.conn, &request)? {
        return Ok(());
    }
    request.maybe = Some(pre);
    ctx.put(&mut request)
}

/// Whether a waiting request names a match that no longer stands. One left
/// waiting by a contact reached there keeps it: it is offered to no one, and is
/// theirs again once that contact is not. A pre-approval that is gone is no
/// match to confirm or show.
fn stale_match(ctx: &Ctx, request: &AssistantRequest) -> R<bool> {
    let Some(maybe) = request.maybe.as_ref().filter(|_| request.state == RequestState::Waiting) else { return Ok(false) };
    let Some(pre) = ctx.get::<Preapproval>(maybe.as_str())? else { return Ok(false) };
    Ok(!match_stands(ctx.conn, ctx.now, &pre, request)? && !still_reached(ctx.conn, request)?)
}

/// Takes from a request a match an undo leaves it that no longer stands.
/// Called once every row is back, the pre-approval's too.
fn withdraw_stale_match(ctx: &mut Ctx, request: &str) -> R<()> {
    let Some(mut request) = ctx.get::<AssistantRequest>(request)? else { return Ok(()) };
    if stale_match(ctx, &request)? {
        request.maybe = None;
        ctx.put(&mut request)?;
    }
    Ok(())
}

/// Puts a row back as it was, or removes one a change (`command`) made.
fn put_back(ctx: &mut Ctx, command: &str, undo: &UndoRow) -> R<()> {
    let row = &undo.row;
    let Some(before) = &undo.before else {
        ctx.remove(row.kind, &row.id)?;
        return Ok(());
    };
    let before = merged(row.kind, undo_fields(command, undo).as_deref(), row_json(ctx.conn, row)?, before);
    let any = AnyRow::from_json(row.kind, &before.to_string())?;
    macro_rules! back {
        ($($kind:ident),*) => {
            match any {
                $( AnyRow::$kind(mut r) => ctx.put(&mut r)?, )*
                _ => return invalid("that change can't be undone"),
            }
        };
    }
    back!(Contact, Channel, Workspace, Preapproval, AssistantRequest, Routine, Subscription, Thread);
    Ok(())
}

/// An undo never gives back a handle someone else is reached at now, nor
/// one another live pre-approval names: a contact given back a handle it
/// had, or a pre-approval live again on one, is checked as the change that
/// first gave it would be. What the undo leaves as it was is not.
/// (`was`: each row as it was before the undo.)
fn still_one_per_handle(ctx: &Ctx, was: &[(RowRef, Option<Value>)]) -> R<()> {
    let again = |reason: String| conflict(format!("Can't undo this change: {reason}"));
    for (row, before) in was {
        match row.kind {
            RowKind::Contact => {
                let Some(contact) = ctx.get::<Contact>(&row.id)? else { continue };
                let had: Vec<Address> = before.as_ref().and_then(|v| serde_json::from_value::<Contact>(v.clone()).ok()).map(|c| c.addresses).unwrap_or_default();
                for at in contact.addresses.iter().filter(|at| !had.contains(at)) {
                    let handle = ChannelAddress { kind: at.kind.clone().unwrap_or_default(), address: at.address.clone() };
                    if let Some(other) = handle_taken(ctx, &at.channel, &handle, Some(&contact.id))? {
                        return again(whose(ctx, &handle, &other, &at.channel)?);
                    }
                }
            }
            RowKind::Preapproval => {
                let Some(pre) = ctx.get::<Preapproval>(&row.id)? else { continue };
                let Some(handle) = pre.handle.as_ref().filter(|_| pre.live(ctx.now)) else { continue };
                let had = before.as_ref().and_then(|v| serde_json::from_value::<Preapproval>(v.clone()).ok());
                if had.is_some_and(|p| p.live(ctx.now) && p.handle.as_ref().is_some_and(|h| same_handle(h, handle))) {
                    continue;
                }
                if let Some(reason) = preapproval_clash(ctx, &pre.line, handle, Some(&pre.id))? {
                    return again(reason);
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// An undo never gives a contact or a pre-approval back a place its access
/// may not run at: one kept from before untrusted and restricted contacts
/// ran only isolated. What it had until the undo, unchanged by it, is left
/// (`was`: each row as it was before the undo).
fn still_isolated(ctx: &Ctx, was: &[(RowRef, Option<Value>)]) -> R<()> {
    let refused = |name: &str| invalid(format!("Can't undo this change: it would put {name} back on a machine directly, and {RUNS_ISOLATED}"));
    for (row, before) in was {
        match row.kind {
            RowKind::Contact => {
                let Some(contact) = ctx.get::<Contact>(&row.id)? else { continue };
                let Some(at) = contact.access.as_ref().and_then(|a| a.runs_at.as_ref()) else { continue };
                if !contact.requires_isolated_runtime() || !target_exposes(ctx, at)? {
                    continue;
                }
                let had = before.as_ref().and_then(|v| serde_json::from_value::<Contact>(v.clone()).ok());
                if !had.is_some_and(|c| c.requires_isolated_runtime() && c.access.as_ref().and_then(|a| a.runs_at.as_ref()) == Some(at)) {
                    return refused(&contact.name_for(&ctx.actor));
                }
            }
            RowKind::Preapproval => {
                let Some(pre) = ctx.get::<Preapproval>(&row.id)? else { continue };
                if !requires_isolated_runtime(pre.tier, &pre.caps) || !target_exposes(ctx, &pre.runs_at)? {
                    continue;
                }
                let had = before.as_ref().and_then(|v| serde_json::from_value::<Preapproval>(v.clone()).ok());
                if !had.is_some_and(|p| p.state == pre.state && requires_isolated_runtime(p.tier, &p.caps) && p.runs_at == pre.runs_at) {
                    return refused(&preapproval_name(&pre));
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// Whether an audited change can be undone: one with something to put
/// back, not undone already, and not itself an undo. Every listing's
/// `can_undo` is this; `assistant.audit.undo` checks the same three apart,
/// to say which one refused it, and asserts this holds once they pass.
pub(crate) fn can_undo_entry(entry: &AuditEntry) -> bool {
    entry.undo.is_some() && entry.undone_at.is_none() && entry.undoes.is_none()
}

/// The revision a removed row was removed at; `None` when it is live or
/// was never there. [`ctx::rev_of`] reads live rows only, so a removal is
/// checked against its tombstone.
fn tombstone_rev(conn: &rusqlite::Connection, kind: RowKind, key: &str) -> R<Option<Revision>> {
    use rusqlite::OptionalExtension;
    let sql = format!("SELECT rev FROM {} WHERE id = ? AND gone = 1", crate::schema::table(kind));
    let rev: Option<i64> = conn.prepare_cached(&sql)?.query_row([key], |r| r.get(0)).optional()?;
    Ok(rev.map(|rev| Revision(rev as u64)))
}

pub(crate) fn audit_undo(ctx: &mut Ctx, a: &AuditUndo) -> R<Output> {
    owner_side(ctx, "undoing a change")?;
    // The owner's assistant undoes only a change it reaches, from a thread
    // that reaches anything: its own thread sealed in is refused as that
    // before any change is read, and a change touching a sealed
    // compartment (a row as it was, as the change left it or as it is
    // now), or one undoing such a change, is refused as one not there,
    // before whether it was undone already or can be undone is told.
    let mut entry: AuditEntry = need_reached(ctx, a.entry.as_str(), |ctx, e| open_audit_entry_on(ctx.conn, e))?;
    if entry.undone_at.is_some() {
        return Ok(Output::Skipped { reason: "it was undone already".into() });
    }
    // An undo is undone by making the change again, never by undoing it:
    // it keeps its rows only so who reaches it is still judged by them.
    if entry.undoes.is_some() {
        return invalid("an undo cannot be undone");
    }
    let Some(undo) = entry.undo.clone() else {
        return invalid("that change cannot be undone");
    };
    debug_assert!(can_undo_entry(&entry));
    if undo_lets_sms_in(ctx.conn, &undo)? {
        owner_only(ctx, "letting an SMS in again")?;
    }
    // Each row must be as the change left it: a later change is undone
    // first, or not at all.
    for row in &undo.rows {
        let kind = row.row.kind;
        let fields = undo_fields(&entry.command, row);
        let fields = fields.as_deref();
        let moved = match &row.after {
            Some(after) => match row_json(ctx.conn, &row.row)? {
                Some(now) if kind == RowKind::Contact => touched(kind, fields, &now) != touched(kind, fields, &with_mended_kinds(ctx, after, &now)?),
                Some(now) => touched(kind, fields, &now) != touched(kind, fields, after) || dismissed_since(ctx, &entry, row, fields)?,
                None => true,
            },
            // Removed by the change: still removed, at the change's own
            // revision. An older entry kept no `after` for a row it left
            // live either: that one is still at the change's revision. No
            // change is made at revision zero: such an entry fails closed.
            None => {
                row.after_rev == Revision::ZERO
                    || (tombstone_rev(ctx.conn, row.row.kind, &row.row.id)? != Some(row.after_rev)
                        && ctx::rev_of(ctx.conn, row.row.kind, &row.row.id)? != row.after_rev)
            }
        };
        if moved {
            // It may be a stranger's own name for themselves, told a thread,
            // or someone's address where they had no other: then no name.
            let name = match &ctx.actor {
                Actor::Member { .. } => pill_proto::untrusted(&entry.subject.name, SENDER_NAME_MOST),
                _ => audit_told(ctx.conn, &entry)?.subject.name,
            };
            return conflict(format!("{name} changed again since: undo the later change first"));
        }
    }
    let mut again: Vec<(RowRef, Option<Value>)> = Vec::new();
    for row in &undo.rows {
        again.push((row.row.clone(), row_json(ctx.conn, &row.row)?));
    }
    // Each contact as it is before the undo, so what the undo does to its
    // access is judged as a change of it.
    let mut contacts_was: Vec<Option<Contact>> = Vec::new();
    for row in &undo.rows {
        contacts_was.push(if row.row.kind == RowKind::Contact { ctx.get::<Contact>(&row.row.id)? } else { None });
    }
    // Read once each row is known to be as the change left it, so an older
    // change is refused as one changed since, never as this.
    if undo.rows.iter().zip(&contacts_was).any(|(row, now)| undo_sets_public_cards(row, now.as_ref())) {
        owner_only(ctx, "undoing a change to who may share public cards")?;
    }
    // A removed watch comes back as it was: subscriptions keep no one per
    // target (an upsert by id, or a retarget, already makes a second), so
    // none is checked here; handles are (`still_one_per_handle`).
    for row in &undo.rows {
        put_back(ctx, &entry.command, row)?;
    }
    for row in undo.rows.iter().filter(|r| r.row.kind == RowKind::AssistantRequest) {
        if let Some(pre) = match_aside(&entry.command, row) {
            offer_again(ctx, &row.row.id, pre)?;
        }
        withdraw_stale_match(ctx, &row.row.id)?;
    }
    // A change of a pre-approval holds only the requests it lifted Not them or
    // took the match from. One offered it since the change is in no row of it:
    // each that names a pre-approval put back is looked at too.
    for row in undo.rows.iter().filter(|r| r.row.kind == RowKind::Preapproval) {
        let Some(pre) = ctx.get::<Preapproval>(&row.row.id)? else { continue };
        for request in ctx.list::<AssistantRequest>("line = ? AND state = 'waiting'", &[Sql::Text(pre.line.clone())])?.into_iter().filter(|r| r.maybe.as_ref() == Some(&pre.id)) {
            withdraw_stale_match(ctx, request.id.as_str())?;
        }
    }
    still_one_per_handle(ctx, &again)?;
    still_isolated(ctx, &again)?;
    // Contact threads follow their contact's tier and place, and a contact
    // the undo leaves starting subagents no more (downgraded, its tools
    // off, blocked, or removed) has its helpers stopped, as `set_tier`
    // does, and one it takes off a machine every turn there. An undo that
    // keeps what it may start leaves them at work.
    for (row, was) in undo.rows.iter().zip(&contacts_was) {
        if row.row.kind != RowKind::Contact {
            continue;
        }
        match ctx.get::<Contact>(&row.row.id)? {
            Some(contact) => {
                retag_threads(ctx, &contact)?;
                stop_what_access_ended(ctx, was.as_ref().and_then(|c| c.access.as_ref()), &contact)?;
            }
            None => {
                if let Some(was) = was {
                    stop_exposed_contact(ctx, &was.id)?;
                }
            }
        }
    }
    entry.undone_at = Some(ctx.now);
    ctx.put(&mut entry)?;
    let summary = format!("Undid: {}", entry.summary);
    let id = audit(ctx, summary, entry.subject.clone(), "assistant.audit.undo", again)?;
    let mut made: AuditEntry = ctx.need(id.as_str())?;
    made.undoes = Some(entry.id.clone());
    ctx.put(&mut made)?;
    ctx.emit(EventKind::AssistantUndone, ctx::row_ref(&made), json!({ "entry": made.id, "undoes": entry.id }));
    Ok(Output::Audited { audit_id: id, row: None })
}

// ----------------------------------------------------------------- owner

/// The owner's contact when there is one; nothing is made.
pub(crate) fn owner_if_any(ctx: &Ctx) -> R<Option<Contact>> {
    owner_contact_on(ctx.conn)
}

/// The owner's contact, `You`, made on first need: one contact, any
/// number of lines.
pub(crate) fn owner_contact(ctx: &mut Ctx) -> R<Contact> {
    if let Some(owner) = owner_contact_on(ctx.conn)? {
        return Ok(owner);
    }
    // His lines in the order they were added, never the order the record
    // keys channels in (by name): his first is the line he was first on.
    let mut lines: Vec<Channel> = ctx.list::<Channel>("1", &[])?.into_iter().filter(|c| c.assistant).collect();
    lines.sort_by(|a, b| (a.created_rev, &a.name).cmp(&(b.created_rev, &b.name)));
    let addresses: Vec<Address> = lines
        .into_iter()
        .filter_map(|c| {
            c.member_address.map(|a| Address { channel: c.name.clone(), address: a.address, kind: Some(a.kind) })
        })
        .collect();
    let id: ContactId = ctx.id();
    let mut row = Contact {
        id,
        name: "You".into(),
        addresses,
        place: None,
        projects: Vec::new(),
        channels: Vec::new(),
        access: Some(ContactAccess {
            tier: Tier::Owner,
            caps: Capabilities::preset(Tier::Owner).unwrap_or_default(),
            runs_at: None,
            agent: None,
            approved_at: Some(ctx.now),
            preapproval: None,
            sms: false,
        }),
        rev: Revision::ZERO,
        created_rev: Revision::ZERO,
        cards_public_links: None,
        members: Vec::new(),
    };
    ctx.put(&mut row)?;
    Ok(row)
}

/// Whether a contact is reached at a handle on a line, whatever kind it
/// was kept as.
fn holds(contact: &Contact, line: &str, handle: &ChannelAddress) -> bool {
    contact.addresses.iter().any(|at| {
        at.channel == line && same_handle_text(&at.address, &handle.address)
    })
}

/// The contact reached at a handle on a line, if any, other than `but`.
fn holder(conn: &rusqlite::Connection, line: &str, handle: &ChannelAddress, but: Option<&ContactId>) -> R<Option<Contact>> {
    Ok(ctx::list::<Contact>(conn, "1", &[])?.into_iter().find(|c| Some(&c.id) != but && holds(c, line, handle)))
}

fn handle_taken(ctx: &Ctx, line: &str, handle: &ChannelAddress, but: Option<&ContactId>) -> R<Option<Contact>> {
    holder(ctx.conn, line, handle, but)
}

/// Whose a handle on a line is already, refused in words: yours, a
/// group's by its name, or someone's.
fn taken(ctx: &Ctx, handle: &ChannelAddress, other: &Contact, line: &str) -> R<Output> {
    conflict(whose(ctx, handle, other, line)?)
}

/// [`taken`]'s words. To a thread (the owner's assistant), a contact it
/// does not reach ([`open_contact_on`]) is never named: the handle is told
/// as taken, by no one it may know of.
fn whose(ctx: &Ctx, handle: &ChannelAddress, other: &Contact, line: &str) -> R<String> {
    let named = !matches!(ctx.actor, Actor::Thread { .. }) || open_contact_on(ctx.conn, other)?;
    Ok(whose_words(handle, other, line, named))
}

/// [`whose`]'s words, with a contact's name said only where `named`.
fn whose_words(handle: &ChannelAddress, other: &Contact, line: &str, named: bool) -> String {
    let on = line_label(line);
    if other.tier() == Tier::Owner {
        format!("{} is yours on {on}", handle.address)
    } else if !named {
        if handle.kind == "group_id" {
            format!("That group is already saved on {on}")
        } else {
            format!("{} is already taken on {on}", handle.address)
        }
    } else if handle.kind == "group_id" {
        format!("That group is already saved as {} on {on}", other.name_or_kind())
    } else {
        format!("{} is {}'s on {on}", handle.address, other.name_or_kind())
    }
}

/// One contact per handle on a line, for the address book's own
/// `contact.add` and `contact.update`, as everywhere else.
pub(crate) fn refuse_taken(ctx: &Ctx, at: &Address, but: Option<&ContactId>) -> R<()> {
    let handle = ChannelAddress { kind: at.kind.clone().unwrap_or_default(), address: at.address.clone() };
    match handle_taken(ctx, &at.channel, &handle, but)? {
        Some(other) => taken(ctx, &handle, &other, &at.channel).map(|_| ()),
        None => Ok(()),
    }
}

/// What a request waiting on a line is known by: a group's key, else who
/// wrote.
fn request_address(request: &AssistantRequest) -> ChannelAddress {
    match &request.conversation {
        Conversation::Group { key, .. } => ChannelAddress { kind: "group_id".into(), address: key.clone() },
        Conversation::Direct => request.from.clone(),
    }
}

/// What became of the requests waiting from handles a contact was just
/// given ([`settle_waiting`]).
#[derive(Default)]
struct Settled {
    /// Each request as it was, to put back on undo.
    changed: Vec<(RowRef, Option<Value>)>,
    /// Released: the request, its line, the conversation it went to and
    /// the held files named for fetching there.
    released: Vec<(AssistantRequest, String, Option<ThreadId>, Vec<Value>)>,
    /// Held messages delivered where their next message goes.
    delivered: usize,
    /// Held messages of a request released where the line's rule does not
    /// answer them: none delivered, as their next message would not be.
    unanswered: usize,
    /// Held messages released with nothing of them kept to deliver: a
    /// file the hub stored that the hold did not keep.
    empty: usize,
    /// Held messages blocked with a blocked contact.
    blocked: usize,
}

fn earlier(n: usize) -> String {
    if n == 1 { "1 earlier message".into() } else { format!("{n} earlier messages") }
}

/// Held messages left out as they were released ([`Released::unanswered`]),
/// in an audit line's words; none when none were.
fn left_out(unanswered: usize) -> Option<String> {
    (unanswered > 0).then(|| format!("{} not delivered: the line doesn't answer them", earlier(unanswered)))
}

impl Settled {
    /// What became of the waiting requests, in words: only what was
    /// delivered is said released.
    fn words(&self) -> Vec<String> {
        let mut words = Vec::new();
        if self.delivered > 0 {
            words.push(format!("released {}", earlier(self.delivered)));
        }
        words.extend(left_out(self.unanswered));
        if self.empty > 0 {
            words.push(format!("{} had nothing kept to deliver", earlier(self.empty)));
        }
        if !self.released.is_empty() && self.delivered + self.unanswered + self.empty == 0 {
            let n = self.released.len();
            words.push(if n == 1 { "approved the waiting request".into() } else { format!("approved {n} waiting requests") });
        }
        if self.changed.len() > self.released.len() {
            words.push(format!("blocked {}", earlier(self.blocked)));
        }
        words
    }

    /// One release named for the hub per request, so their held files
    /// are fetched where the contact runs.
    fn emit(self, ctx: &mut Ctx, contact: &Contact) {
        let runs_at = contact.access.as_ref().and_then(|x| x.runs_at.clone());
        for (request, line, thread, parts) in self.released {
            ctx.emit(
                EventKind::AssistantRequestReleased,
                ctx::row_ref(&request),
                json!({ "request": request.id, "contact": contact.id, "thread": thread, "line": line, "runs_at": runs_at, "parts": parts }),
            );
        }
    }
}

/// A handle given to a contact takes with it every request still waiting
/// on its line that the gate would now let through to them: approved as
/// them, its held messages released where their next message would go,
/// so it is never left to approve as someone new (nor into You). A
/// blocked contact's are blocked with them, nothing of them kept. You
/// take no group. A request that holds an SMS, while one in their name (or
/// yours) proves nothing ([`proven`]), waits for you to add it. A handle
/// removed again in the same change takes none.
fn settle_waiting(ctx: &mut Ctx, contact: &Contact, added: &[Address]) -> R<Settled> {
    let mut settled = Settled::default();
    for at in added.iter().filter(|at| contact.addresses.contains(at)) {
        let Some(line) = ctx.get::<Channel>(&at.channel)? else { continue };
        let waiting: Vec<AssistantRequest> = ctx
            .list::<AssistantRequest>("line = ?", &[Sql::Text(line.name.clone())])?
            .into_iter()
            .filter(|r| r.state == RequestState::Waiting && address_is(at, &line.name, &request_address(r)))
            .filter(|r| contact.tier() != Tier::Owner || matches!(r.conversation, Conversation::Direct))
            .collect();
        for mut request in waiting {
            if !proven(ctx, contact, &request)? {
                continue;
            }
            settled.changed.push(snap(&request));
            let messages = request.held.len();
            if contact.tier() == Tier::Blocked {
                request.state = RequestState::Blocked;
                request.held.clear();
                ctx.put(&mut request)?;
                settled.blocked += messages;
                continue;
            }
            let Released { thread, parts, delivered, unanswered } = release(ctx, &line, &mut request, contact, &[])?;
            settled.delivered += delivered;
            settled.unanswered += unanswered;
            settled.empty += messages - delivered - unanswered;
            settled.released.push((request, line.name.clone(), thread, parts));
        }
    }
    Ok(settled)
}

/// The address book's `contact.add` and `contact.update`, once the contact
/// is written: a request waiting from a handle it gave them is settled as
/// when the Assistant adds one, in one audit entry with the contact as it
/// was (`before`, none for one just made), so undo puts both back. Whether
/// they may share public cards, turned on or off, is said in that entry too,
/// or in one of its own. Gives back the entry, if it made one.
pub(crate) fn address_book_changed(ctx: &mut Ctx, contact: &Contact, before: Option<&Contact>, added: &[Address], command: &str) -> R<Option<AuditId>> {
    let settled = settle_waiting(ctx, contact, added)?;
    let on = contact.may_share_public_cards();
    let cards = before
        .filter(|was| was.may_share_public_cards() != on)
        .map(|was| (was, format!("sharing public pill.link cards turned {}", if on { "on" } else { "off" })));
    if settled.changed.is_empty() {
        // That switch alone is what its undo puts back: a name or a project
        // sent with it, which the entry does not say, stays.
        let Some((was, said)) = cards else { return Ok(None) };
        let kept = Contact { cards_public_links: was.cards_public_links, ..contact.clone() };
        return audit(ctx, format!("{}: {said}", contact.name), about_contact(contact), command, vec![snap(&kept)]).map(Some);
    }
    let mut changed = vec![match before {
        Some(row) => snap(row),
        None => fresh(contact),
    }];
    // Said as what one undo puts back: the contact added, or changed as a
    // whole, with what it settled.
    let words = settled.words().into_iter().chain(cards.map(|(_, said)| said)).collect::<Vec<_>>().join(", ");
    let summary = match before {
        Some(_) => format!("Changed {}: {words}", contact.name),
        None => format!("Added {}, {words}", contact.name),
    };
    changed.extend(settled.changed.iter().cloned());
    let audit_id = audit(ctx, summary, about_contact(contact), command, changed)?;
    settled.emit(ctx, contact);
    Ok(Some(audit_id))
}

pub(crate) fn add_owner_line(ctx: &mut Ctx, a: &OwnerLineAdd) -> R<Output> {
    owner_only(ctx, "adding a line of yours")?;
    let line = line_named(ctx, &a.line)?;
    reaches_others(ctx, &line, "every 1:1 there is the member's already, with no handle to add")?;
    let handle = handle_on(ctx, &line, &a.handle)?;
    let mut owner = owner_contact(ctx)?;
    if let Some(other) = handle_taken(ctx, &line.name, &handle, Some(&owner.id))? {
        return taken(ctx, &handle, &other, &line.name);
    }
    if owner.addresses.iter().any(|at| at.channel == line.name && same_handle(&ChannelAddress { kind: String::new(), address: at.address.clone() }, &handle)) {
        return Ok(Output::Skipped { reason: "that is yours already".into() });
    }
    let before = snap(&owner);
    let address = Address { channel: line.name.clone(), address: handle.address.clone(), kind: Some(handle.kind.clone()) };
    owner.addresses.push(address.clone());
    ctx.put(&mut owner)?;
    // What you sent from it before it was yours waits no more: it is
    // yours, in your assistant thread.
    let settled = settle_waiting(ctx, &owner, &[address])?;
    let label = line_label(&line.name);
    let summary = std::iter::once(format!("Added you on {label}")).chain(settled.words()).collect::<Vec<_>>().join(", ");
    let mut changed = vec![before];
    changed.extend(settled.changed.iter().cloned());
    audit(ctx, summary, about_contact(&owner), "assistant.contact.add_owner_line", changed)?;
    settled.emit(ctx, &owner);
    ctx.emit(EventKind::AssistantContactChanged, ctx::row_ref(&owner), json!({ "contact": owner.id, "line": line.name }));
    super::channel::tag_owners_thread(ctx)?;
    Ok(Output::Done)
}

pub(crate) fn remove_owner_line(ctx: &mut Ctx, a: &OwnerLineRemove) -> R<Output> {
    owner_only(ctx, "removing a line of yours")?;
    let line = line_named(ctx, &a.line)?;
    let handle = handle_on(ctx, &line, &a.handle)?;
    let mut owner = owner_contact(ctx)?;
    let before = snap(&owner);
    let had = owner.addresses.len();
    owner.addresses.retain(|at| {
        !(at.channel == line.name && same_handle(&ChannelAddress { kind: String::new(), address: at.address.clone() }, &handle))
    });
    if owner.addresses.len() == had {
        return Ok(Output::Skipped { reason: "that is not one of yours".into() });
    }
    ctx.put(&mut owner)?;
    audit(ctx, format!("Removed you on {}", line_label(&line.name)), about_contact(&owner), "assistant.contact.remove_owner_line", vec![before])?;
    Ok(Output::Done)
}

// --------------------------------------------------------------- tagging

/// Tags a thread with its contact, tier and line, and pins it to where
/// they run. A contact with nowhere to run is pinned to nothing and waits.
pub(crate) fn tag_thread(ctx: &Ctx, thread: &mut Thread, contact: &Contact, line: &str, agent: bool) -> R<()> {
    let caps = contact.caps();
    thread.assistant = Some(AssistantSession {
        session_context: SessionContext::MessageAssistant,
        contact_id: contact.id.clone(),
        contact_name: contact.name.clone(),
        contact_tier: contact.tier(),
        line: line.to_owned(),
        agent,
        stored: caps.memory_store(),
        reads: caps.memory_read(),
    });
    if contact.tier() == Tier::Owner {
        return Ok(());
    }
    let runs_at = contact.access.as_ref().and_then(|a| a.runs_at.clone());
    thread.runs_at = runs_at.clone();
    let place = match &runs_at {
        Some(target) => place_of(ctx, target)?,
        None => None,
    };
    thread.place = place.clone();
    thread.pinned_place = place;
    // Its pin is the only say in where it runs: never a target of its own,
    // its project's or the workspace's.
    thread.target = None;
    Ok(())
}

/// A hand-off about to stand alone (its parent being removed,
/// `run::remove_one`) keeps whose it is now, while that parent is still
/// there: told by its chain alone (untagged, under the owner's own or a
/// contact's conversation), it would be work once it has no parent. Whose
/// it is ([`Owners::whose`]) is written on its own row
/// ([`stamp_ownership`]). Work, and a thread told by its own row already
/// (tagged, marked one of the Assistant's, his assistant thread, in a
/// project, opened by a channel, a run of an assistant routine), are left
/// as they are. The caller writes the row.
pub(crate) fn preserve_ownership_on_detach(ctx: &Ctx, child: &mut Thread) -> R<()> {
    let mut owners = Owners::of(ctx.conn)?;
    let before = owners.whose(child)?;
    if before == Whose::Work {
        return Ok(());
    }
    let mut detached = child.clone();
    detached.parent = None;
    if owners.whose(&detached)? == before {
        return Ok(());
    }
    stamp_ownership(ctx, child, before)
}

/// A thread about to be removed (`run::remove_alone`) keeps whose it is on
/// its own removed row (`gone`): one outside any project with no tag and
/// no mark, told the owner's or a contact's by his assistant thread now or
/// by its chain, has that written on it first ([`stamp_ownership`]), so
/// the row stays held as it is now even once another thread is his
/// assistant thread, or a thread on its chain changes. Written on the
/// record's own row as it is now (`row` is told the same), not on what the
/// caller changed in memory.
pub(crate) fn preserve_ownership_on_remove(ctx: &mut Ctx, row: &mut Thread) -> R<()> {
    if row.project.is_some() || row.assistant.is_some() || row.follows_assistant.is_some() {
        return Ok(());
    }
    let whose = Owners::of(ctx.conn)?.whose(row)?;
    if whose == Whose::Work {
        return Ok(());
    }
    let Some(mut stored) = ctx.get::<Thread>(row.id.as_str())? else { return Ok(()) };
    stamp_ownership(ctx, &mut stored, whose.clone())?;
    ctx.put(&mut stored)?;
    stamp_ownership(ctx, row, whose)
}

/// Writes whose a thread is on its own row, so it is told so with no
/// parent and no assistant thread to tell it: the owner's own is tagged
/// his once there is his contact (else marked one of the Assistant's,
/// following no model, `follows_assistant`, which `channel::
/// tag_owners_own` tags his once he has one); a contact's is tagged with
/// them as they are now, replying to nobody, or, with that contact gone,
/// tagged as it was told with no agent, no memory stored or read, run
/// nowhere and replying to nobody (fail closed). Work is left as it is.
fn stamp_ownership(ctx: &Ctx, row: &mut Thread, whose: Whose) -> R<()> {
    let (id, line, was) = match whose {
        Whose::Work => return Ok(()),
        Whose::Owner => {
            match owner_in(ctx)? {
                Some(owner) => {
                    let line = super::channel::owners_tag_line(ctx, &owner)?;
                    tag_thread(ctx, row, &owner, &line, false)?;
                }
                None => row.follows_assistant = Some(false),
            }
            return Ok(());
        }
        Whose::Tagged(tag) => (tag.contact_id.clone(), tag.line.clone(), tag),
        Whose::Contact { id, line } => {
            let was = AssistantSession {
                session_context: SessionContext::MessageAssistant,
                contact_id: id.clone(),
                contact_name: String::new(),
                contact_tier: Tier::ReadOnly,
                line: line.clone(),
                agent: false,
                stored: false,
                reads: false,
            };
            (id, line, was)
        }
    };
    match ctx.get::<Contact>(id.as_str())? {
        Some(contact) => {
            tag_thread(ctx, row, &contact, &line, false)?;
            if contact.tier() != Tier::Owner {
                row.reply_on = None;
                row.turn_reply_on = None;
            }
        }
        None if was.contact_tier == Tier::Owner => row.assistant = Some(AssistantSession { agent: false, ..was }),
        None => {
            row.assistant = Some(AssistantSession { agent: false, stored: false, reads: false, ..was });
            row.runs_at = None;
            row.place = None;
            row.pinned_place = None;
            row.target = None;
            row.reply_on = None;
            row.turn_reply_on = None;
        }
    }
    Ok(())
}

/// A thread moved while a turn of it waited for room at a place waits for
/// that place no more: for wherever it runs now.
fn no_longer_waits_there(ctx: &mut Ctx, thread: &Thread) -> R<()> {
    let who = Runner::Thread { thread: thread.id.clone() };
    let Some(mut entry) = ctx.get::<QueueEntry>(&who.key())? else { return Ok(()) };
    if matches!(entry.waits_for, Capacity::Place { .. }) {
        entry.waits_for = Capacity::Reach { needs: ReachNeeds::Place, project: thread.project.clone(), compartment: None };
        ctx.put(&mut entry)?;
    }
    Ok(())
}

/// Every thread of a contact, tagged and pinned again after a change.
pub(crate) fn retag_threads(ctx: &mut Ctx, contact: &Contact) -> R<()> {
    let threads: Vec<Thread> = ctx
        .list::<Thread>("1", &[])?
        .into_iter()
        .filter(|t| t.assistant.as_ref().is_some_and(|tag| tag.contact_id == contact.id))
        .collect();
    for mut thread in threads {
        let tag = thread.assistant.clone().expect("filtered on its tag");
        let before = (thread.assistant.clone(), thread.runs_at.clone(), thread.place.clone(), thread.target.clone(), thread.title.clone());
        tag_thread(ctx, &mut thread, contact, &tag.line, tag.agent)?;
        if tag.contact_name != contact.name {
            if let Some(title) = renamed_title(&thread, contact, &tag.contact_name) {
                thread.title = title;
            }
        }
        // Moved, or let run where they are (unblocked, or trusted): a turn of
        // theirs that waits is weighed again now, never only once something
        // else makes room.
        if thread.state == ThreadState::Queued {
            ctx.room = true;
        }
        if thread.runs_at != before.1 {
            ctx.room = true;
            no_longer_waits_there(ctx, &thread)?;
        }
        if (thread.assistant.clone(), thread.runs_at.clone(), thread.place.clone(), thread.target.clone(), thread.title.clone()) != before {
            ctx.put(&mut thread)?;
        }
    }
    Ok(())
}

/// A conversation's title once its contact is renamed from `old`: only a
/// channel conversation of theirs still titled as it was made (their old
/// name, or their agent's), never one titled otherwise since.
fn renamed_title(thread: &Thread, contact: &Contact, old: &str) -> Option<String> {
    if !matches!(&thread.origin, ThreadOrigin::Channel { contact: id, .. } if id == &contact.id) {
        return None;
    }
    let clip = |title: String| title.chars().take(MAX_REG_TITLE_CHARS).collect::<String>();
    // Made of their name as it was kept, or (since) made safe.
    let made = |said: fn(&str) -> String| [old.to_owned(), untrusted(old, SENDER_ADDRESS_MOST)].iter().any(|old| !old.is_empty() && thread.title == clip(said(old)));
    if made(str::to_owned) {
        Some(clip(contact.name_shown()))
    } else if made(|old| format!("{old} (agent)")) {
        Some(clip(format!("{} (agent)", contact.name_shown())))
    } else {
        None
    }
}

/// Writes what was said in a session into Memory, when its contact
/// stores memory. Tagged with the contact, tier and line.
pub(crate) fn remember(ctx: &mut Ctx, thread: &Thread, speaker: &str, text: &str, at: Millis) -> R<()> {
    let Some(tag) = &thread.assistant else { return Ok(()) };
    if !tag.stored || text.trim().is_empty() {
        return Ok(());
    }
    ctx.conn.execute(
        "INSERT INTO assistant_memory (thread_id, contact_id, contact_name, contact_tier, line, agent, at, speaker, text) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
        rusqlite::params![
            thread.id.as_str(),
            tag.contact_id.as_str(),
            tag.contact_name,
            tag.contact_tier.as_str(),
            tag.line,
            tag.agent as i64,
            at,
            speaker,
            text
        ],
    )?;
    let id = ctx.conn.last_insert_rowid();
    ctx.conn.execute("INSERT INTO assistant_memory_fts (rowid, text) VALUES (?, ?)", rusqlite::params![id, text])?;
    Ok(())
}

// ----------------------------------------------------------- the gate

/// What becomes of a message on a line.
pub(crate) enum Gate {
    /// From the owner, on one of his lines.
    Owner,
    /// From an approved contact, or their linked agent (`true`).
    Contact(Contact, bool),
    /// Held, dropped or quietly kept: the command's answer.
    Stop(Output),
}

fn is_group(a: &ChannelReceived) -> Option<(&str, Option<&String>, &Vec<ChannelAddress>)> {
    match &a.conversation {
        Conversation::Group { key, name, participants } => Some((key.as_str(), name.as_ref(), participants)),
        Conversation::Direct => None,
    }
}

fn address_is(at: &Address, line: &str, address: &ChannelAddress) -> bool {
    at.channel == line
        && at.kind.as_ref().is_none_or(|kind| kind == &address.kind || address.kind.is_empty())
        && same_handle(&ChannelAddress { kind: at.kind.clone().unwrap_or_default(), address: at.address.clone() }, address)
}

/// What of a known sender starts no turn: an unsent message alone. A
/// reaction or an edit wakes one, so the assistant can answer, react back
/// or stay quiet.
fn no_turn(a: &ChannelReceived) -> Option<Output> {
    (a.event == InboundEvent::Unsend).then(|| Output::Skipped { reason: "an unsent message starts no turn".into() })
}

/// The owner himself wrote on a line: when, kept apart from anyone's
/// (`traffic.last_owner_in`), for the line he last wrote on.
fn owner_heard(ctx: &mut Ctx, line: &mut Channel) -> R<Gate> {
    line.traffic.last_owner_in = Some(ctx.now);
    ctx.put(line)?;
    Ok(Gate::Owner)
}

/// The workspace's new-senders policy.
pub(crate) fn unknown_policy(ctx: &Ctx) -> R<UnknownPolicy> {
    let workspace: Option<Workspace> = ctx.get(WORKSPACE_KEY)?;
    Ok(workspace.map(|w| w.assistant.unknown).unwrap_or_default())
}

/// Whether what a request holds may go to a contact unasked: never an SMS
/// that proves nothing.
fn proven(ctx: &Ctx, contact: &Contact, request: &AssistantRequest) -> R<bool> {
    if matches!(request.conversation, Conversation::Group { .. }) || contact.tier() == Tier::Blocked {
        return Ok(true);
    }
    let policy = unknown_policy(ctx)?;
    Ok(request.held.iter().all(|m| policy.proves(contact, m.transport)))
}

/// Whether someone writes from the address the line keeps as the owner's.
fn his_address(line: &Channel, from: &ChannelAddress) -> bool {
    line.member_address.as_ref().is_some_and(|member| super::channel::same_address(member, from))
}

/// Holds an SMS in the name of someone known, as anyone can send one.
fn hold_sms(ctx: &mut Ctx, line: &Channel, a: &ChannelReceived) -> R<Gate> {
    if a.event != InboundEvent::Message {
        return Ok(Gate::Stop(Output::Skipped { reason: "a reaction by SMS in someone's name is dropped".into() }));
    }
    hold(ctx, line, a, true)
}

/// Who wrote, and what becomes of it, before any thread hears it.
pub(crate) fn gate(ctx: &mut Ctx, line: &mut Channel, from_member: bool, a: &ChannelReceived) -> R<Gate> {
    if line.line.paused {
        return Ok(Gate::Stop(Output::Skipped { reason: format!("{} is disabled", line.name) }));
    }
    let mut contacts = ctx.list::<Contact>("1", &[])?;
    let group = is_group(a);
    let policy = unknown_policy(ctx)?;
    // A line still being set up is closed to everyone but the owner: every
    // other message is held silently as a request (never told about, never
    // approved by a pre-approval), and anything else is dropped. None of it
    // is counted: the first message counted is the owner's own hello.
    if line.setting_up && !from_member {
        let owner = policy.proves_owner(a.transport) && group.is_none() && contacts.iter().any(|c| c.tier() == Tier::Owner && c.addresses.iter().any(|at| address_is(at, &line.name, &a.from)));
        if !owner {
            if a.event != InboundEvent::Message {
                return Ok(Gate::Stop(Output::Skipped { reason: format!("{} is still being set up", line.name) }));
            }
            return hold(ctx, line, a, false);
        }
    }
    line.traffic.inbound += 1;
    line.traffic.last_in = Some(ctx.now);
    ctx.put(line)?;
    // A group is known only by being approved as one: never by who is in it.
    if let Some((key, _, _)) = group {
        let address = ChannelAddress { kind: "group_id".into(), address: key.to_owned() };
        if let Some(contact) = contacts.iter().find(|c| c.addresses.iter().any(|at| address_is(at, &line.name, &address))) {
            if contact.tier() == Tier::Blocked {
                return Ok(Gate::Stop(Output::Skipped { reason: "blocked".into() }));
            }
            if let Some(stop) = no_turn(a) {
                return Ok(Gate::Stop(stop));
            }
            return Ok(Gate::Contact(contact.clone(), false));
        }
        if a.event != InboundEvent::Message {
            return Ok(Gate::Stop(Output::Skipped { reason: "a reaction from someone unknown is dropped".into() }));
        }
        return hold(ctx, line, a, false);
    }
    if from_member {
        return match no_turn(a) {
            Some(stop) => Ok(Gate::Stop(stop)),
            None => owner_heard(ctx, line),
        };
    }
    // His own address on the line, by an SMS that proves nothing (`received`):
    // held, to add to You.
    if his_address(line, &a.from) {
        return hold_sms(ctx, line, a);
    }
    // A known sender only by the address they wrote from: a `@username`
    // kept for someone is never bound to the id they write from, so it
    // never lets them in (nor the owner, who is bound by pairing).
    if let Some(contact) = contacts.iter().find(|c| c.addresses.iter().any(|at| address_is(at, &line.name, &a.from))) {
        if contact.tier() == Tier::Blocked {
            return Ok(Gate::Stop(Output::Skipped { reason: "blocked".into() }));
        }
        if let Some(stop) = no_turn(a) {
            return Ok(Gate::Stop(stop));
        }
        if !policy.proves(contact, a.transport) {
            return hold_sms(ctx, line, a);
        }
        if contact.tier() == Tier::Owner {
            return owner_heard(ctx, line);
        }
        return Ok(Gate::Contact(contact.clone(), false));
    }
    mend_agents(ctx, line, &mut contacts)?;
    if let Some(contact) = contacts.iter().find(|c| c.agent_at(&line.name, &a.from)) {
        if contact.tier() == Tier::Blocked {
            return Ok(Gate::Stop(Output::Skipped { reason: "blocked".into() }));
        }
        if let Some(stop) = no_turn(a) {
            return Ok(Gate::Stop(stop));
        }
        // Their agent is heard only where agent-to-agent is on: a reaction
        // or an edit from it is never held as a request.
        if !contact.caps().a2a_enabled {
            if a.event != InboundEvent::Message {
                return Ok(Gate::Stop(Output::Skipped { reason: "a reaction from an agent not heard here is dropped".into() }));
            }
            return hold(ctx, line, a, true);
        }
        if !policy.proves(contact, a.transport) {
            return hold_sms(ctx, line, a);
        }
        return Ok(Gate::Contact(contact.clone(), true));
    }
    if a.event != InboundEvent::Message {
        return Ok(Gate::Stop(Output::Skipped { reason: "a reaction from someone unknown is dropped".into() }));
    }
    // Someone is reached at this handle already, kept under another kind
    // than it was written from: held, to approve into them, never made a
    // second contact by a pre-approval.
    // A blocked holder's is dropped, as from the kind they are kept under.
    if let Some(holder) = contacts.iter().find(|c| holds(c, &line.name, &a.from)) {
        if holder.tier() == Tier::Blocked {
            return Ok(Gate::Stop(Output::Skipped { reason: "blocked".into() }));
        }
        return hold(ctx, line, a, true);
    }
    // A pre-approval with their handle on this line approves them now: by
    // the address they wrote from, else by the `@username` the line
    // vouched for, which is then pinned to that address. Never by a
    // username for someone the owner blocked: they choose their own.
    let preapprovals: Vec<Preapproval> = ctx
        .list::<Preapproval>("line = ? AND state = 'waiting'", &[Sql::Text(line.name.clone())])?
        .into_iter()
        .filter(|p| p.live(ctx.now))
        .collect();
    // One the owner gave on a line of no known form is kept as a plain
    // `handle` (`normal_handle`): it is of the one kind the line's people
    // have. Where they have several, a name someone picks could be another's
    // id, so they are held, with it offered for the owner to confirm (`hold`).
    let only = only_kind(super::channel::plugin_of(ctx, line)?.as_ref());
    let mut found = preapprovals.iter().find(|p| p.handle.as_ref().is_some_and(|h| same_handle(&of_only_kind(h, only.as_deref()), &a.from))).cloned();
    if found.is_none() {
        found = by_username(&preapprovals, a.from_handle.as_deref(), || blocked_request(ctx.conn, &line.name, &a.from))?.cloned();
    }
    let plain = |p: &&Preapproval| p.handle.as_ref().is_some_and(|h| written_as_theirs(h, &a.from));
    // Read only where one may be theirs, which few unknown senders' are.
    let said_no = if found.is_some() || preapprovals.iter().any(|p| plain(&p)) { not_them(ctx, &line.name, &a.from)? } else { Vec::new() };
    // Not them, said of someone who had written from the very handle by more
    // than SMS, which anyone can send: the owner's word stands, and they are
    // a stranger.
    if let Some(pre) = found.filter(|p| !said_no.iter().any(|(id, proven)| *proven && id == &p.id)) {
        // An SMS is held for the owner to confirm, unless they only chat and
        // he has not said an SMS from there is not them.
        let unproven = a.transport == Some(Transport::Basic) && (pre.tier != Tier::ReadOnly || said_no.iter().any(|(id, _)| id == &pre.id));
        // So is anyone whose place is gone: let in, nothing would answer
        // them. The owner chooses another first (`approve`).
        if unproven || target_gone(ctx.conn, &pre.runs_at)? {
            return hold_for(ctx, line, a, true, Some(&pre.id));
        }
        let contact = from_preapproval(ctx, pre, line, &a.from, a.from_name.clone())?;
        return Ok(Gate::Contact(contact, false));
    }
    // One written as a plain `handle` is offered to the owner, so never
    // dropped unseen, unless he said it is not them.
    let known = preapprovals.iter().filter(plain).any(|p| !said_no.iter().any(|(id, _)| id == &p.id));
    hold(ctx, line, a, known)
}

/// The pre-approvals the owner said whoever writes from this address is not
/// (Not them), each with whether they had written by more than SMS then
/// (`not_them_proven`).
fn not_them(ctx: &Ctx, line: &str, from: &ChannelAddress) -> R<Vec<(PreapprovalId, bool)>> {
    let theirs = ctx.list::<AssistantRequest>("line = ?", &[Sql::Text(line.to_owned())])?.into_iter().find(|r| matches!(r.conversation, Conversation::Direct) && same_handle(&r.from, from));
    let Some(request) = theirs else { return Ok(Vec::new()) };
    let AssistantRequest { not_them, not_them_proven, .. } = request;
    Ok(not_them.into_iter().map(|id| { let proven = not_them_proven.contains(&id); (id, proven) }).collect())
}

/// The waiting pre-approval the `@username` a line vouched for names,
/// unless its sender was blocked. Whether they were is asked only when one
/// does: most unknown senders name none, and never pay for that scan.
fn by_username<'p>(waiting: &'p [Preapproval], from_handle: Option<&str>, blocked: impl FnOnce() -> R<bool>) -> R<Option<&'p Preapproval>> {
    if from_handle.is_none() {
        return Ok(None);
    }
    let Some(pre) = waiting.iter().find(|p| p.handle.as_ref().is_some_and(|h| same_username(h, from_handle))) else { return Ok(None) };
    Ok(if blocked()? { None } else { Some(pre) })
}

/// The one kind of address a line's people write from (a group's id aside),
/// where its plugin names only one.
fn only_kind(plugin: Option<&Plugin>) -> Option<String> {
    let mut kinds = plugin?.offers.addresses.iter().filter(|kind| *kind != "group_id");
    let only = kinds.next()?;
    kinds.next().is_none().then(|| only.clone())
}

/// A plain `handle` as the one kind the line's people have (`only_kind`),
/// where they have only one; any other as it is.
fn of_only_kind(handle: &ChannelAddress, only: Option<&str>) -> ChannelAddress {
    match only {
        Some(kind) if handle.kind == "handle" => ChannelAddress { kind: kind.to_owned(), address: handle.address.clone() },
        _ => handle.clone(),
    }
}

/// Whether a request is a 1:1 the owner blocked from this address, whatever
/// kind it was written from.
fn blocks(request: &AssistantRequest, from: &ChannelAddress) -> bool {
    request.state == RequestState::Blocked && matches!(request.conversation, Conversation::Direct) && same_handle_text(&request.from.address, &from.address)
}

/// Whether the owner blocked a 1:1 request from this address on the line.
fn blocked_request(conn: &rusqlite::Connection, line: &str, from: &ChannelAddress) -> R<bool> {
    Ok(ctx::list::<AssistantRequest>(conn, "line = ?", &[Sql::Text(line.to_owned())])?.iter().any(|r| blocks(r, from)))
}

/// Makes the contact a pre-approval names, now that they wrote. A request
/// of theirs still waiting on the line is theirs too: approved as them,
/// its held messages released to their conversation before this one, so
/// it is never there to approve as someone new.
fn from_preapproval(ctx: &mut Ctx, mut pre: Preapproval, line: &Channel, from: &ChannelAddress, name: Option<String>) -> R<Contact> {
    let before_pre = snap(&pre);
    let id: ContactId = ctx.id();
    // The owner's own name for them as he wrote it, else theirs made safe.
    let name = pre.name_hint.clone().or_else(|| contact_name(name.as_deref())).unwrap_or_else(|| name_from_address(&from.address));
    // One kept from before restricted contacts ran only isolated is never
    // used as it says: they run at the safest isolated target, or nowhere
    // until the owner moves them.
    let runs_at = match requires_isolated_runtime(pre.tier, &pre.caps) && target_exposes(ctx, &pre.runs_at)? {
        true => default_target(ctx)?,
        false => Some(pre.runs_at.clone()),
    };
    let place = match &runs_at {
        Some(target) => place_of(ctx, target)?,
        None => None,
    };
    let mut contact = Contact {
        id,
        name,
        addresses: vec![Address { channel: line.name.clone(), address: from.address.clone(), kind: Some(from.kind.clone()) }],
        place,
        projects: Vec::new(),
        channels: Vec::new(),
        access: Some(ContactAccess {
            tier: pre.tier,
            caps: pre.caps,
            runs_at: runs_at.clone(),
            agent: None,
            approved_at: Some(ctx.now),
            preapproval: Some(pre.id.clone()),
            sms: false,
        }),
        rev: Revision::ZERO,
        created_rev: Revision::ZERO,
        cards_public_links: None,
        members: Vec::new(),
    };
    ctx.put(&mut contact)?;
    pre.state = PreapprovalState::Used;
    pre.contact = Some(contact.id.clone());
    ctx.put(&mut pre)?;
    let mut changed = vec![fresh(&contact), before_pre];
    let waiting: Vec<AssistantRequest> = ctx
        .list::<AssistantRequest>("line = ?", &[Sql::Text(line.name.clone())])?
        .into_iter()
        .filter(|r| r.state == RequestState::Waiting && matches!(r.conversation, Conversation::Direct) && same_handle(&r.from, from))
        .collect();
    let mut released = Vec::new();
    let mut not_answered = 0;
    for mut request in waiting {
        // An SMS he said is not them stays for him to see, though one who
        // only chats is heard by SMS: never put in their mouth unasked.
        let dismissed_sms = request.not_them.contains(&pre.id) && request.held.iter().any(|m| m.transport == Some(Transport::Basic));
        if dismissed_sms || !proven(ctx, &contact, &request)? {
            continue;
        }
        changed.push(snap(&request));
        let Released { thread, parts, unanswered, .. } = release(ctx, line, &mut request, &contact, &[])?;
        not_answered += unanswered;
        released.push((request, thread, parts));
    }
    let mut summary = format!("{} wrote first and was approved as {} (pre-approved)", contact.name, contact.tier().label());
    if runs_at.as_ref() != Some(&pre.runs_at) {
        summary = format!("{summary}, {}", moved_words(ctx, runs_at.as_ref())?);
    }
    if let Some(words) = left_out(not_answered) {
        summary = format!("{summary}, {words}");
    }
    audit(ctx, summary, about_contact(&contact), "hub.channel_received", changed)?;
    for (request, thread, parts) in released {
        ctx.emit(
            EventKind::AssistantRequestReleased,
            ctx::row_ref(&request),
            json!({ "request": request.id, "contact": contact.id, "thread": thread, "line": line.name, "runs_at": runs_at, "parts": parts }),
        );
    }
    ctx.emit(EventKind::AssistantContactChanged, ctx::row_ref(&contact), json!({ "contact": contact.id, "preapproval": pre.id }));
    Ok(contact)
}

/// The policy that applies on a line.
fn unknown_mode(ctx: &Ctx, line: &Channel) -> R<UnknownMode> {
    // Still being set up: held in Requests, and the owner is never texted.
    if line.setting_up {
        return Ok(UnknownMode::HoldSilent);
    }
    let workspace: Option<Workspace> = ctx.get(WORKSPACE_KEY)?;
    Ok(line.line.unknown.unwrap_or_else(|| workspace.map(|w| w.assistant.unknown.mode).unwrap_or_default()))
}

/// A group's name as the line gave it: trimmed, none when blank.
fn group_named(name: Option<&str>) -> Option<String> {
    name.map(str::trim).filter(|n| !n.is_empty()).map(str::to_owned)
}

/// The name a new contact is kept under, made safe and held to a length
/// ([`untrusted`]): what a sender or a group calls itself is a stranger's
/// words, and threads read a contact's name. None when nothing of it shows.
fn contact_name(name: Option<&str>) -> Option<String> {
    name.map(|n| untrusted(n, SENDER_NAME_MOST)).filter(|n| !n.is_empty())
}

/// [`contact_name`] for one who gave none: their address.
fn name_from_address(address: &str) -> String {
    Some(untrusted(address, SENDER_ADDRESS_MOST)).filter(|a| !a.is_empty()).unwrap_or_else(|| "someone".into())
}

/// Adds a group's people the line showed to its contact (never the line's
/// own address): whether any changed. `from` is who wrote, with the name
/// the line showed for them.
pub(crate) fn seen_in_group(contact: &mut Contact, line: &Channel, from: Option<(&ChannelAddress, Option<&str>)>, participants: &[ChannelAddress]) -> bool {
    let mine = |at: &ChannelAddress| is_lines_own(line, at);
    let mut changed = false;
    if let Some((from, name)) = from {
        if !mine(from) {
            changed |= contact.saw_member(&line.name, from, name);
        }
    }
    for at in participants {
        if !mine(at) {
            changed |= contact.saw_member(&line.name, at, None);
        }
    }
    changed
}

fn clip(text: &str, most: usize) -> String {
    text.chars().take(most).collect()
}

/// Holds a message, unanswered, as a request; never fetches its attachments.
/// One from someone `known` ([`gate`]: the owner, a contact, their agent, or
/// one pre-approved) is never dropped unseen, whatever the line does with
/// strangers.
fn hold(ctx: &mut Ctx, line: &Channel, a: &ChannelReceived, known: bool) -> R<Gate> {
    hold_for(ctx, line, a, known, None)
}

/// [`hold`], for one the gate found is `theirs`: the pre-approval of the
/// handle they wrote from, which may not let them in by itself.
fn hold_for(ctx: &mut Ctx, line: &Channel, a: &ChannelReceived, known: bool, theirs: Option<&PreapprovalId>) -> R<Gate> {
    let mut mode = unknown_mode(ctx, line)?;
    let group = is_group(a);
    let his = group.is_none() && his_address(line, &a.from);
    if known && mode == UnknownMode::Ignore {
        mode = UnknownMode::HoldSilent;
    }
    let requests = ctx.list::<AssistantRequest>("line = ?", &[Sql::Text(line.name.clone())])?;
    if group.is_none() && requests.iter().any(|r| blocks(r, &a.from)) {
        return Ok(Gate::Stop(Output::Skipped { reason: "blocked".into() }));
    }
    let found = requests.into_iter().find(|r| match (group, &r.conversation) {
        (Some((key, _, _)), Conversation::Group { key: k, .. }) => k == key,
        (None, Conversation::Direct) => same_handle(&r.from, &a.from),
        _ => false,
    });
    if found.as_ref().is_some_and(|r| r.state == RequestState::Blocked) {
        return Ok(Gate::Stop(Output::Skipped { reason: "blocked".into() }));
    }
    if his {
        // Kept as his, so it is offered to add to You.
        owner_contact(ctx)?;
    }
    let message = HeldMessage {
        id: a.id.clone().filter(|id| !id.trim().is_empty()).unwrap_or_else(|| ctx.ids.ulid(ctx.now).to_string()),
        // When the hub held it: a sender's own clock is never trusted to
        // keep or drop what it said.
        at: ctx.now,
        from: a.from.clone(),
        text: clip(&a.text, HELD_TEXT_MOST),
        parts: a
            .parts
            .iter()
            .map(|p| HeldPart {
                kind: p.kind.clone(),
                media_ref: p.media_ref.clone(),
                mime: p.mime.clone(),
                name: p.name.clone(),
                size: p.size,
                revealed: false,
                attachment: None,
            })
            .collect(),
        minted: a.id.as_deref().is_none_or(|id| id.trim().is_empty()),
        transport: a.transport,
    };
    let conversation = match group {
        Some((key, name, participants)) => Conversation::Group { key: key.to_owned(), name: name.cloned(), participants: participants.clone() },
        None => Conversation::Direct,
    };
    // One let in before is told of again, one left waiting beside what was
    // released too (`release`).
    let fresh_request = found.as_ref().is_none_or(|r| r.state == RequestState::Approved || (r.contact.is_some() && r.notified_at.is_none()));
    // A group is named by its own name, never by whoever wrote first.
    let group_name = group.and_then(|(_, n, _)| group_named(n.map(String::as_str)));
    let mut request = match found {
        Some(mut r) => {
            // A group's members, kept as last seen; its name too, unless
            // the line gave none this time.
            let mut conversation = conversation;
            if let (Conversation::Group { name: now, .. }, Conversation::Group { name: was, .. }) = (&mut conversation, &r.conversation) {
                if group_named(now.as_deref()).is_none() {
                    now.clone_from(was);
                }
            }
            r.conversation = conversation;
            // The group's own name as the line gives it now: over none, and
            // over a sender's an older record kept for it.
            if group_name.is_some() {
                r.name = group_name.clone();
            }
            r
        }
        None => AssistantRequest {
            id: ctx.id(),
            line: line.name.clone(),
            conversation,
            from: a.from.clone(),
            name: if group.is_some() { group_name.clone() } else { a.from_name.clone() },
            state: RequestState::Waiting,
            held: Vec::new(),
            first_seen: ctx.now,
            last_seen: ctx.now,
            notified_at: None,
            maybe: None,
            contact: None,
            replied_once: Vec::new(),
            not_them: Vec::new(),
            not_them_proven: Vec::new(),
            from_handle: None,
            rev: Revision::ZERO,
            created_rev: Revision::ZERO,
        },
    };
    request.last_seen = ctx.now;
    // As vouched with this message: a username changes hands.
    request.from_handle = a.from_handle.clone().filter(|_| group.is_none());
    if mode == UnknownMode::Ignore {
        // Dropped quietly: logged, nothing of what they said kept.
        if request.state == RequestState::Waiting && request.held.is_empty() {
            request.state = RequestState::Ignored;
        }
        ctx.put(&mut request)?;
        ctx.emit(EventKind::AssistantRequestIgnored, ctx::row_ref(&request), json!({ "line": line.name, "request": request.id }));
        return Ok(Gate::Stop(Output::Skipped { reason: "an unknown sender, ignored by the line's policy".into() }));
    }
    if request.state == RequestState::Ignored {
        request.state = RequestState::Waiting;
    }
    if request.state == RequestState::Approved {
        // Approved before, and held again: no contact holds the address any
        // more, or this came by SMS. A file of what was released then may
        // still be on its way to one who does (`attached`).
        request.state = RequestState::Waiting;
        if !still_reached(ctx.conn, &request)? {
            request.contact = None;
        }
    }
    if !request.held.iter().any(|m| m.id == message.id) {
        request.held.push(message);
    }
    let cutoff = ctx.now.saturating_sub(HELD_FOR);
    request.held.retain(|m| m.at >= cutoff);
    if request.held.len() > HELD_MOST {
        let extra = request.held.len() - HELD_MOST;
        request.held.drain(..extra);
    }
    // A pre-approval they may be: shown for one-tap confirmation, never
    // granted by itself. First the one the gate found is theirs; then one kept
    // as a plain `handle` written as their address, which the gate takes from
    // no one where the line's people have several kinds, or one for the number
    // an SMS came from; else a name-only one. Looked for each time they write:
    // one the owner has changed or added since may be another's, or theirs.
    if group.is_none() {
        // Not them, said of an SMS alone, is not said of whoever has written
        // from the handle itself since: they are offered it. It is kept, for
        // the SMS it was said of (`from_preapproval`). One said of more never
        // gets here as `theirs` (`gate`).
        let since = request.held.iter().any(|m| m.transport != Some(Transport::Basic));
        let theirs = theirs.filter(|id| since || !request.not_them.contains(id));
        let waiting: Vec<Preapproval> = ctx
            .list::<Preapproval>("line = ? AND state = 'waiting'", &[Sql::Text(line.name.clone())])?
            .into_iter()
            .filter(|p| p.live(ctx.now) && (Some(&p.id) == theirs || !request.not_them.contains(&p.id)))
            .collect();
        let sms = request.held.iter().any(|m| m.transport == Some(Transport::Basic));
        let by_handle = |p: &&Preapproval| p.handle.as_ref().is_some_and(|h| written_as_theirs(h, &a.from) || (sms && same_handle(h, &a.from)));
        let by_name = |p: &&Preapproval| p.handle.is_none() && named_as(p, &request);
        let pre = waiting.iter().find(|p| Some(&p.id) == theirs).or_else(|| waiting.iter().find(by_handle)).or_else(|| waiting.iter().find(by_name)).map(|p| p.id.clone());
        request.maybe = pre;
    }
    ctx.put(&mut request)?;
    ctx.emit(
        EventKind::AssistantRequestHeld,
        ctx::row_ref(&request),
        json!({ "line": line.name, "request": request.id, "from": a.from, "group": group.map(|g| g.0) }),
    );
    if mode == UnknownMode::NotifyOwnerLine {
        notify_owner(ctx, &mut request, fresh_request)?;
    }
    Ok(Gate::Stop(Output::Done))
}

/// Whether a pre-approval's plain `handle` is written as a sender's address,
/// whatever kind they write from: enough to offer it, never to let them in.
fn written_as_theirs(handle: &ChannelAddress, from: &ChannelAddress) -> bool {
    handle.kind == "handle" && same_handle_text(&handle.address, &from.address)
}

/// Has the owner told of a new sender, outside quiet hours and at most once
/// per bundling window; the rest are bundled into the next. Told by the hub
/// itself, never through a thread ([`tell_owner_of_senders`]).
fn notify_owner(ctx: &mut Ctx, request: &mut AssistantRequest, first: bool) -> R<()> {
    if !first {
        return Ok(());
    }
    let mut workspace: Workspace = ctx.need(WORKSPACE_KEY)?;
    if notice_waits(ctx, &workspace) {
        if !workspace.assistant.unnotified.contains(&request.id) {
            workspace.assistant.unnotified.push(request.id.clone());
        }
        ctx.put(&mut workspace)?;
        return Ok(());
    }
    // No member to tell yet: kept with the rest held back, so the next
    // notice (the tick, once there is one) names it.
    if !tell_owner_of_senders(ctx, request)? {
        let mut workspace: Workspace = ctx.need(WORKSPACE_KEY)?;
        if !workspace.assistant.unnotified.contains(&request.id) {
            workspace.assistant.unnotified.push(request.id.clone());
            ctx.put(&mut workspace)?;
        }
    }
    Ok(())
}

/// Whether a new-sender notice waits now: quiet hours, or one went to the
/// owner within the bundling window.
fn notice_waits(ctx: &Ctx, workspace: &Workspace) -> bool {
    let policy = &workspace.assistant.unknown;
    let quiet = policy
        .quiet_hours
        .is_some_and(|q| q.holds(crate::zone::minute_of_day(&workspace.timezone, ctx.now)));
    let bundled = workspace.assistant.notified_at.is_some_and(|at| ctx.now.saturating_sub(at) < policy.bundle_ms);
    quiet || bundled
}

/// The member told of a line's new senders: the one it belongs to while he
/// is active, else the workspace's owner. None while there is neither.
fn told_of_senders(ctx: &Ctx, line: &str) -> R<Option<MemberId>> {
    if let Some(member) = ctx.get::<Channel>(line)?.and_then(|channel| channel.member) {
        if ctx.get::<Member>(member.as_str())?.is_some_and(|m| !m.revoked) {
            return Ok(Some(member));
        }
    }
    owner_member(ctx)
}

/// Has the hub tell the owner of a new sender, with how many others were held
/// back since the last notice (`assistant.senders_waiting`): where, the
/// request, and nothing they wrote. No thread is told, his assistant's
/// neither: a stranger's words, name, group and address never reach an agent
/// for having come in. False, with the request left held as it is, when there
/// is no member to tell yet.
fn tell_owner_of_senders(ctx: &mut Ctx, request: &mut AssistantRequest) -> R<bool> {
    let Some(member) = told_of_senders(ctx, &request.line)? else { return Ok(false) };
    let mut workspace: Workspace = ctx.need(WORKSPACE_KEY)?;
    let mut more = 0usize;
    for id in std::mem::take(&mut workspace.assistant.unnotified) {
        if id != request.id && ctx.get::<AssistantRequest>(id.as_str())?.is_some_and(|r| r.state == RequestState::Waiting) {
            more += 1;
        }
    }
    workspace.assistant.notified_at = Some(ctx.now);
    ctx.put(&mut workspace)?;
    request.notified_at = Some(ctx.now);
    ctx.put(request)?;
    let sealed = !open_line_name_on(ctx.conn, &request.line)?;
    let (channel, to) = super::channel::senders_notice_to(ctx, &member, &request.line, sealed)?.unzip();
    ctx.emit(
        EventKind::AssistantSendersWaiting,
        ctx::row_ref(request),
        json!({ "request": request.id, "more": more, "member": member, "line": request.line, "channel": channel, "to": to, "sealed": sealed }),
    );
    Ok(true)
}

// ------------------------------------------------------------- approve

pub(crate) fn approve(ctx: &mut Ctx, a: &ContactApprove) -> R<Output> {
    owner_side(ctx, "approving a sender")?;
    let mut request: AssistantRequest = need_reached::<AssistantRequest>(ctx, a.request.as_str(), |ctx, r| open_line_name_on(ctx.conn, &r.line))?;
    if request.state != RequestState::Waiting {
        return conflict("that sender isn't waiting any more");
    }
    if a.messages.iter().any(|id| !request.held.iter().any(|m| &m.id == id)) {
        return conflict("a message named isn't waiting any more: look again at what is");
    }
    if a.preapproval.is_some() && !a.confirm_preapproval {
        return invalid("a pre-approval is named only to confirm it");
    }
    let lets_sms_in = approval_lets_sms_in(ctx.conn, a)?;
    if lets_sms_in {
        owner_only(ctx, "letting in an SMS, which anyone can send in someone's name,")?;
    }
    let before_request = snap(&request);
    let line = line_named(ctx, &request.line)?;
    let address = match &request.conversation {
        Conversation::Group { key, .. } => Address { channel: line.name.clone(), address: key.clone(), kind: Some("group_id".into()) },
        Conversation::Direct => Address { channel: line.name.clone(), address: request.from.address.clone(), kind: Some(request.from.kind.clone()) },
    };
    let handle = ChannelAddress { kind: address.kind.clone().unwrap_or_default(), address: address.address.clone() };
    let mut changed: Vec<(RowRef, Option<Value>)> = vec![before_request];
    // Where they run: a pre-approval's own, else what was chosen or the
    // safest default, worked out only once it is used (below), so adding to
    // You, or to someone who keeps what they had, needs no target at all.
    let (tier, caps, pre_runs_at, preapproval) = if a.confirm_preapproval {
        let Some(pre_id) = request.maybe.clone() else {
            return invalid("no pre-approval matches this sender");
        };
        // What they may be is looked for each time they write: the one shown
        // when the owner said yes may not be the one it is now.
        if a.preapproval.as_ref().is_some_and(|shown| shown != &pre_id) {
            return conflict("this could be someone else now: look again");
        }
        let mut pre: Preapproval = need_reached::<Preapproval>(ctx, pre_id.as_str(), |ctx, p| open_line_name_on(ctx.conn, &p.line))?;
        if !pre.live(ctx.now) {
            return conflict("that pre-approval has expired or was revoked");
        }
        // Changed since it was suggested: given another's handle, or left with
        // a name that is not this sender's.
        if !match_stands(ctx.conn, ctx.now, &pre, &request)? {
            return conflict(if pre.handle.is_some() && for_another(&pre, &request) {
                format!("{} is pre-approved by another handle: this sender is not shown to be them", preapproval_name(&pre))
            } else {
                "this could be someone else now: look again".into()
            });
        }
        changed.push(snap(&pre));
        let runs_at = (pre.runs_at.clone(), preapproval_name(&pre));
        pre.state = PreapprovalState::Used;
        pre.handle = Some(request.from.clone());
        let out = (pre.tier, pre.caps, Some(runs_at), Some(pre.id.clone()));
        ctx.put(&mut pre)?;
        out
    } else {
        let (tier, caps) = a.access.resolve().or_else(invalid)?;
        match tier {
            Tier::Owner => return invalid("you can't approve a sender as yourself: add your own handle under You instead"),
            Tier::Blocked => {
                return block(ctx, &ContactBlock { contact: None, request: Some(request.id.clone()) });
            }
            _ => {}
        }
        (tier, caps, None, None)
    };
    // Judged by the access they come to have (`caps`), once what is kept of
    // theirs is worked in. A pre-approval kept from before restricted
    // contacts ran only isolated is confirmed only at a place that is, if
    // one was chosen here.
    let target = |ctx: &Ctx, caps: &Capabilities| -> R<RunsAt> {
        match &pre_runs_at {
            // Another place chosen as this one is confirmed, for them alone:
            // the pre-approval keeps its own, so undone, it lets no one in
            // where he only meant to say yes once.
            Some(_) if a.preapproval.is_some() && a.runs_at.is_some() => chosen_or_default_for(ctx, &a.runs_at, tier, caps),
            // Never into a place that is gone, where nothing would answer
            // them, nor moved to another by itself.
            Some((runs_at, whose)) if target_gone(ctx.conn, runs_at)? => conflict(format!("where {whose} was to run is no longer available: choose another place for that pre-approval first")),
            Some((runs_at, _)) if may_run_at(ctx, runs_at, tier, caps)? => Ok(runs_at.clone()),
            Some(_) if a.runs_at.is_none() => invalid(format!("{RUNS_ISOLATED}: change where this pre-approval runs first, or choose an isolated VM or sandbox here")),
            _ => chosen_or_default_for(ctx, &a.runs_at, tier, caps),
        }
    };
    let now = ctx.now;
    let access_at = |runs_at: RunsAt, caps: Capabilities| ContactAccess { tier, caps, runs_at: Some(runs_at), agent: None, approved_at: Some(now), preapproval: preapproval.clone(), sms: false };
    // One contact per handle on a line: a sender someone else is reached at
    // there already is never approved as a new contact, nor into another.
    // Blocking them, above, is still theirs to do. The contact named to
    // approve them into is read first: to a thread, one it does not reach
    // is refused as one not there, whoever holds the handle.
    if let Some(id) = &a.contact {
        need_reached::<Contact>(ctx, id.as_str(), |ctx, c| open_contact_on(ctx.conn, c))?;
    }
    if let Some(other) = handle_taken(ctx, &line.name, &handle, a.contact.as_ref())? {
        return taken(ctx, &handle, &other, &line.name);
    }
    let is_group_address = |at: &Address| at.kind.as_deref() == Some("group_id");
    // A known contact's access before this changes it, when it does.
    let mut access_was: Option<Option<ContactAccess>> = None;
    let mut contact = match &a.contact {
        Some(id) => {
            let mut c: Contact = need_reached(ctx, id.as_str(), |ctx, c| open_contact_on(ctx.conn, c))?;
            // You take only what you sent from a handle that is yours
            // already (a request left waiting from before it was): never a
            // group, a pre-approval or a handle of someone else's.
            if c.tier() == Tier::Owner && (a.confirm_preapproval || matches!(request.conversation, Conversation::Group { .. }) || !holds(&c, &line.name, &handle)) {
                return invalid("a sender can't be added to You: add your own handle under You instead");
            }
            // Blocked stays blocked until the owner unblocks them: a new
            // line of theirs never lets them back in by itself.
            if c.tier() == Tier::Blocked {
                return conflict(format!("{} is blocked: unblock them first, then approve this", c.name_for(&ctx.actor)));
            }
            // A group is its own contact; a person is never a group.
            let group = matches!(request.conversation, Conversation::Group { .. });
            if !c.addresses.is_empty() && c.addresses.iter().any(|at| is_group_address(at) != group) {
                return invalid(if group {
                    format!("{} is a person: approve this group as its own contact", c.name_for(&ctx.actor))
                } else {
                    format!("{} is a group: approve this sender as their own contact", c.name_for(&ctx.actor))
                });
            }
            changed.push(snap(&c));
            // Reached there already as the gate knows them (a request left
            // waiting from before): approved into them, never kept twice.
            // Kept under another kind only, this one is added, so what they
            // send next passes the gate instead of being held again.
            if !c.addresses.iter().any(|at| address_is(at, &line.name, &handle)) {
                c.addresses.push(address);
            }
            // Another line of someone known keeps what they had: their
            // access and where they run change only when asked to. Yours
            // never change here.
            if c.tier() != Tier::Owner && (a.change_access || c.access.is_none()) {
                access_was = Some(c.access.clone());
                let mut caps = caps;
                let kept_wiki = c.wiki_mode();
                // Its hive mind as it reads now (its tier's preset where none
                // is kept: a trusted contact from before the hive mind stays
                // in the circle), and whether it is kept private.
                let kept_hive_mind = c.hive_mind_mode();
                let kept_private = c.caps().private_from_contacts;
                // A Fine-tuned choice with no wiki mode keeps the one kept.
                if !a.confirm_preapproval && keeps_wiki(&a.access) {
                    caps.wiki = Some(kept_wiki);
                }
                // ... and one with no hive-mind mode, the mode kept; privacy
                // kept where it was on, never a sent `true` dropped.
                if !a.confirm_preapproval && keeps_hive_mind(&a.access) {
                    caps.hive_mind = Some(kept_hive_mind);
                    caps.private_from_contacts |= kept_private;
                }
                let runs_at = target(ctx, &caps)?;
                c.place = place_of(ctx, &runs_at)?;
                c.access = Some(ContactAccess {
                    agent: c.access.as_ref().and_then(|x| x.agent.clone()),
                    sms: c.access.as_ref().is_some_and(|x| x.sms),
                    ..access_at(runs_at, caps)
                });
            }
            c
        }
        None => {
            // Made safe whoever gave it: the app offers a group's own name to
            // start from, so one asked for may be the stranger's still, whole
            // or edited. The owner's rename later is kept as he writes it.
            let asked = contact_name(a.name.as_deref());
            let name = match &request.conversation {
                // A group: its own name, never whoever wrote first.
                Conversation::Group { name, .. } => asked.or_else(|| contact_name(name.as_deref())).unwrap_or_else(|| GROUP_FALLBACK_NAME.to_owned()),
                Conversation::Direct => asked.or_else(|| contact_name(request.name.as_deref())).unwrap_or_else(|| name_from_address(&request.from.address)),
            };
            let runs_at = target(ctx, &caps)?;
            let place = place_of(ctx, &runs_at)?;
            Contact {
                id: ctx.id(),
                name,
                addresses: vec![address],
                place,
                projects: Vec::new(),
                channels: Vec::new(),
                access: Some(access_at(runs_at, caps)),
                rev: Revision::ZERO,
                created_rev: Revision::ZERO,
                cards_public_links: None,
                members: Vec::new(),
            }
        }
    };
    // A group's people as the line showed them: who wrote while it was
    // held, and its participants. Never the line's own.
    if let Conversation::Group { participants, .. } = &request.conversation {
        let mut senders: Vec<ChannelAddress> = vec![request.from.clone()];
        senders.extend(request.held.iter().map(|m| m.from.clone()));
        senders.extend(participants.iter().cloned());
        seen_in_group(&mut contact, &line, None, &senders);
    }
    // He let an SMS of theirs in, and left none waiting: the next ones are
    // heard. While he leaves one, it may be another's, who would be heard
    // too. His own stay asked, and one who only chats is heard as it is: made
    // more, they are asked of.
    let sms_on = lets_sms_in && contact.tier() != Tier::Owner && request.held.iter().all(|m| released_by(a, m));
    if let Some(access) = contact.access.as_mut().filter(|_| sms_on) {
        access.sms = true;
    }
    let made = a.contact.is_none();
    ctx.put(&mut contact)?;
    if made {
        changed.push(fresh(&contact));
    } else {
        // Their conversations follow what they have now, and a contact
        // that starts subagents no more has its helpers stopped, one taken
        // off a machine every turn there.
        retag_threads(ctx, &contact)?;
        if let Some(was) = &access_was {
            stop_what_access_ended(ctx, was.as_ref(), &contact)?;
        }
    }
    // What they have, which for another line of someone known may be what
    // they had already.
    let tier = contact.tier();
    let Released { thread, parts, unanswered, .. } = release(ctx, &line, &mut request, &contact, &a.messages)?;
    // Where they run now: yours where you do, as when a handle added under
    // You takes them; someone kept as they were, where they ran.
    let runs_at = contact.access.as_ref().and_then(|x| x.runs_at.clone());
    let mut summary = if tier == Tier::Owner {
        format!("Approved {} as yours on {}", handle.address, line_label(&line.name))
    } else {
        let how = if tier == Tier::Custom { "Fine-tuned".to_string() } else { tier.label().to_string() };
        match &runs_at {
            Some(at) => format!("Approved {} as {how} on {}, runs on {}", contact.name, line_label(&line.name), target_words(ctx, at)?),
            None => format!("Approved {} as {how} on {}", contact.name, line_label(&line.name)),
        }
    };
    if sms_on {
        summary = format!("{summary}, SMS from their number let in");
    }
    if let Some(words) = left_out(unanswered) {
        summary = format!("{summary}, {words}");
    }
    let audit_id = audit(ctx, summary, about_contact(&contact), "assistant.contact.approve", changed)?;
    ctx.emit(
        EventKind::AssistantRequestReleased,
        ctx::row_ref(&request),
        json!({ "request": request.id, "contact": contact.id, "thread": thread, "line": line.name, "runs_at": runs_at, "parts": parts }),
    );
    ctx.emit(EventKind::AssistantContactChanged, ctx::row_ref(&contact), json!({ "contact": contact.id, "tier": tier }));
    Ok(Output::Audited { audit_id, row: Some(ctx::row_ref(&contact)) })
}

/// A request approved as `contact`: theirs from now on, its held messages
/// released in order where their next message would go. Their
/// conversation, made in the project the line's rule for them names; the
/// owner's assistant thread when the contact is You; nowhere when the
/// line's rule says it does not answer them, as it skips what they send
/// next. In a group each message goes by who wrote it, as it would live:
/// one from someone the line is switched off for is left out, its files
/// too, whoever wrote first. A delivered message names each of its files
/// as not opened yet, a line each, until the hub fetches it and it joins
/// the message (`attached`); one never fetched stays named. Only the held
/// messages `named` are, where any is: the rest stay waiting, and the next
/// one to come is told of anew.
fn release(ctx: &mut Ctx, line: &Channel, request: &mut AssistantRequest, contact: &Contact, named: &[String]) -> R<Released> {
    let (mut held, left): (Vec<HeldMessage>, Vec<HeldMessage>) = std::mem::take(&mut request.held).into_iter().partition(|m| named.is_empty() || named.contains(&m.id));
    if left.is_empty() {
        request.state = RequestState::Approved;
    } else {
        request.held = left;
        request.notified_at = None;
    }
    request.contact = Some(contact.id.clone());
    ctx.put(request)?;
    let owner = contact.tier() == Tier::Owner;
    let messages = held.len();
    if !owner {
        let mut answered = Vec::with_capacity(messages);
        for message in held {
            if super::channel::answers(ctx, line, contact, &request.conversation, &message.from)? {
                answered.push(message);
            }
        }
        held = answered;
    }
    let unanswered = messages - held.len();
    let nowhere = Released { thread: None, parts: Vec::new(), delivered: 0, unanswered: messages };
    if messages > 0 && held.is_empty() {
        return Ok(nowhere);
    }
    let thread = if owner {
        Some(super::channel::owners_conversation(ctx, line)?.0)
    } else {
        super::channel::ruled_conversation(ctx, line, contact, &request.conversation, &request.from)?
    };
    let Some(thread) = thread else { return Ok(nowhere) };
    let mut parts = Vec::new();
    let mut delivered = 0;
    for message in &held {
        let received = ChannelReceived {
            channel: line.name.clone(),
            from: message.from.clone(),
            text: message.text.clone(),
            at: message.at,
            // The provider's id only: one the record made is no message
            // there to react to or answer.
            id: (!message.minted).then(|| message.id.clone()),
            conversation: request.conversation.clone(),
            event: InboundEvent::Message,
            parts: message
                .parts
                .iter()
                .map(|p| InboundPart { kind: p.kind.clone(), media_ref: String::new(), mime: p.mime.clone(), name: p.name.clone(), size: p.size, expires_at: None, unstored: false })
                .collect(),
            attachments: Vec::new(),
            // An SMS in a group is told as one, held or not.
            transport: message.transport,
            from_name: None,
            from_handle: None,
            // A held message answers no prompt: it is released as it came.
            reply_to: None,
            reply_to_text: None,
            // Its words say any location it shared.
            locations: Vec::new(),
        };
        if !message.text.trim().is_empty() || !message.parts.is_empty() {
            let queued_id = held_queued_id(&request.id, &message.id);
            if owner {
                super::channel::deliver_owner(ctx, line, &received, Some(queued_id))?;
            } else {
                super::channel::deliver_held(ctx, line, &thread, &received, contact, &queued_id)?;
            }
            delivered += 1;
        }
        for (i, part) in message.parts.iter().enumerate() {
            parts.push(json!({ "message": message.id, "part": i, "media_ref": part.media_ref, "mime": part.mime, "name": part.name }));
        }
    }
    Ok(Released { thread: Some(thread), parts, delivered, unanswered })
}

/// What became of a request's held messages as it was released.
struct Released {
    /// The conversation they went to, if any.
    thread: Option<ThreadId>,
    /// The held files, named for the hub to fetch where the contact runs.
    parts: Vec<Value>,
    /// How many were delivered: an empty one, of which nothing was kept,
    /// never is.
    delivered: usize,
    /// How many were not, the line not answering who wrote them.
    unanswered: usize,
}

/// The id a released held message is queued under in its conversation,
/// so a file of it fetched later joins it.
pub(crate) fn held_queued_id(request: &RequestId, message: &str) -> String {
    format!("{HELD}{request}:{message}")
}

/// How the id of a released held message's place in its queue starts
/// ([`held_queued_id`]).
pub(crate) const HELD: &str = "held:";

/// The id the word that a released held message's file has been opened is
/// queued under, when it waits as a message of its own (its message taken
/// by a turn already, or being taken by one).
fn opened_held_id(request: &RequestId, message: &str, part: u32) -> String {
    format!("{OPENED}{request}:{message}:{part}")
}

/// How the id of an opened file's own place in the queue starts
/// ([`opened_held_id`]). Never [`HELD`]: no file joins it, so it waits for
/// nothing and is steered in, in its turn, as any message of a line is.
pub(crate) const OPENED: &str = pill_proto::OPENED_FILE;

pub(crate) fn set_tier(ctx: &mut Ctx, a: &ContactSetTier) -> R<Output> {
    owner_side(ctx, "changing a contact's access")?;
    let mut contact: Contact = need_reached(ctx, a.contact.as_str(), |ctx, c| open_contact_on(ctx.conn, c))?;
    if contact.tier() == Tier::Owner {
        return invalid("you have every access on your own lines");
    }
    let (tier, mut caps) = a.access.resolve().or_else(invalid)?;
    if tier == Tier::Owner {
        return invalid("nobody else can be made You");
    }
    // A client that knows no contact wikis sends Fine-tuned capabilities
    // without `wiki`: the mode the contact has is kept, never dropped (an
    // `off` read back as its tier's `own`).
    if keeps_wiki(&a.access) {
        caps.wiki = Some(contact.wiki_mode());
    }
    // One that sends no `hive_mind` (a client that knows no hive mind, or
    // one that left it out): the mode the contact reads with now is kept
    // (its tier's preset where none is kept: a trusted contact from before
    // the hive mind stays in the circle), and privacy kept where it was on.
    // Only an absent `private_from_contacts` is ambiguous: a sent `true` is
    // never dropped (a private contact never read back as shared).
    if keeps_hive_mind(&a.access) {
        caps.hive_mind = Some(contact.hive_mind_mode());
        caps.private_from_contacts |= contact.caps().private_from_contacts;
    }
    let before = snap(&contact);
    let mut access = contact.access.clone().unwrap_or_default();
    // One that runs only isolated now is moved off a machine it ran on
    // directly: to the safest isolated target, else to nowhere, waiting
    // until the owner moves it. Less access is never refused for want of
    // a place.
    let mut moved = None;
    if requires_isolated_runtime(tier, &caps) {
        let exposed = match &access.runs_at {
            Some(at) => target_exposes(ctx, at)?,
            None => true,
        };
        if exposed {
            let to = default_target(ctx)?;
            let place = match &to {
                Some(at) => place_of(ctx, at)?,
                None => None,
            };
            // A place left over from where they ran is let go of too.
            if to != access.runs_at || access.tier != tier || access.caps != caps || contact.place != place {
                moved = Some(moved_words(ctx, to.as_ref())?);
            }
            contact.place = place;
            access.runs_at = to;
        }
    }
    if access.tier == tier && access.caps == caps && contact.access.is_some() && moved.is_none() {
        return Ok(Output::Skipped { reason: "it is that already".into() });
    }
    // A contact the assistant answers runs somewhere: a Blocked contact
    // made Trusted again needs a place.
    if tier != Tier::Blocked && access.runs_at.is_none() {
        access.runs_at = default_target(ctx)?;
    }
    let was = access.tier;
    let was_access = contact.access.clone();
    access.tier = tier;
    access.caps = caps;
    contact.access = Some(access);
    ctx.put(&mut contact)?;
    retag_threads(ctx, &contact)?;
    // Downgraded from starting subagents, its tools off, or blocked: its
    // helpers stop now, and moved off a machine, every turn there. Any
    // other change (a fine-tuned contact's memory or wiki, its tools still
    // on) leaves its harness's helpers at work.
    stop_what_access_ended(ctx, was_access.as_ref(), &contact)?;
    let mut summary = match tier {
        Tier::Custom if was == Tier::Custom => format!("Fine-tuned {}: {}", contact.name, caps_words(&caps)),
        Tier::Custom => format!("{} moved to Fine-tuned: {}", contact.name, caps_words(&caps)),
        Tier::Blocked => format!("Blocked {}", contact.name),
        _ => format!("{} moved to {}", contact.name, tier.label()),
    };
    if let Some(moved) = moved {
        summary = format!("{summary}, {moved}");
    }
    let audit_id = audit(ctx, summary, about_contact(&contact), "assistant.contact.set_tier", vec![before])?;
    ctx.emit(EventKind::AssistantContactChanged, ctx::row_ref(&contact), json!({ "contact": contact.id, "tier": tier }));
    Ok(Output::Audited { audit_id, row: None })
}

/// Whether a Fine-tuned choice came without a contact-wiki mode (from a
/// client that knows none), so the mode already kept is kept.
fn keeps_wiki(access: &AccessChoice) -> bool {
    access.tier == Tier::Custom && access.caps.is_some_and(|caps| caps.wiki.is_none())
}

/// Whether a Fine-tuned choice was sent by a client that knows no hive
/// mind: no `hive_mind` (and so no word on `private_from_contacts`, whose
/// absence reads as `false`). What was kept of both is kept.
fn keeps_hive_mind(access: &AccessChoice) -> bool {
    access.tier == Tier::Custom && access.caps.is_some_and(|caps| caps.hive_mind.is_none())
}

fn caps_words(caps: &Capabilities) -> String {
    let mut words = Vec::new();
    words.push(if caps.auto_reply { "replies" } else { "no replies" }.to_string());
    if caps.public_lookups {
        words.push("public lookups".into());
    }
    if caps.run_tools {
        words.push("runs tools".into());
    }
    words.push(format!("memory {}", caps.memory.label().to_lowercase()));
    if caps.a2a_enabled {
        words.push("agent-to-agent".into());
    }
    if let Some(mode) = caps.wiki {
        words.push(format!("contact wiki {}", mode.label().to_lowercase()));
    }
    if let Some(mode) = caps.hive_mind {
        words.push(format!("hive mind {}", mode.label().to_lowercase()));
    }
    if caps.private_from_contacts {
        words.push("private from other contacts".into());
    }
    words.join(", ")
}

pub(crate) fn update(ctx: &mut Ctx, a: &ContactAssistantUpdate) -> R<Output> {
    owner_side(ctx, "changing a contact")?;
    let mut contact: Contact = need_reached(ctx, a.contact.as_str(), |ctx, c| open_contact_on(ctx.conn, c))?;
    // You: your handles are added and removed as yours, one by one, by
    // you alone; you have no linked agent of your own.
    if contact.tier() == Tier::Owner && (!a.add_addresses.is_empty() || !a.remove_addresses.is_empty() || a.agent.is_some()) {
        return invalid("your own handles are added and removed under You, and You has no linked agent");
    }
    let before = snap(&contact);
    let mut said: Vec<String> = Vec::new();
    if let Some(name) = &a.name {
        named(name, "a contact's name")?;
        if name.trim() != contact.name {
            said.push(format!("renamed from {}", contact.name));
            contact.name = name.trim().to_owned();
        }
    }
    let mut access = contact.access.clone().unwrap_or_else(|| ContactAccess {
        tier: Tier::ReadOnly,
        caps: Capabilities::preset(Tier::ReadOnly).unwrap_or_default(),
        ..ContactAccess::default()
    });
    if let Some(target) = &a.runs_at {
        if contact.tier() == Tier::Owner {
            return invalid("you run everywhere yours do: where it runs is for other people");
        }
        check_target_for(ctx, target, contact.tier(), &contact.caps())?;
        if access.runs_at.as_ref() != Some(target) {
            said.push(format!("now runs on {}", target_words(ctx, target)?));
            access.runs_at = Some(target.clone());
            contact.place = place_of(ctx, target)?;
        }
    }
    if let Some(agent) = &a.agent {
        access.agent = match agent {
            Some(agent) => {
                let addresses = agent.addresses.iter().map(|at| agent_address(ctx, at)).collect::<R<Vec<Address>>>()?;
                said.push("linked their agent".into());
                Some(LinkedAgent { addresses, note: agent.note.clone() })
            }
            None => {
                said.push("unlinked their agent".into());
                None
            }
        };
    }
    let mut added: Vec<Address> = Vec::new();
    for at in &a.add_addresses {
        let line = line_named(ctx, &at.channel)?;
        reaches_others(ctx, &line, "no one but the member is reached on it")?;
        let handle = handle_on(ctx, &line, &at.address)?;
        if let Some(other) = handle_taken(ctx, &line.name, &handle, Some(&contact.id))? {
            return taken(ctx, &handle, &other, &line.name);
        }
        if !contact.addresses.iter().any(|x| address_is(x, &line.name, &handle)) {
            let address = Address { channel: line.name.clone(), address: handle.address.clone(), kind: Some(handle.kind.clone()) };
            contact.addresses.push(address.clone());
            said.push(format!("added on {}", line_label(&line.name)));
            added.push(address);
        }
    }
    for at in &a.remove_addresses {
        // To a thread, a line it does not reach is told as one not there,
        // and nothing of the contact on it is touched. The member may still
        // take a handle off a line that is gone.
        if matches!(ctx.actor, Actor::Thread { .. }) {
            line_named(ctx, &at.channel)?;
        }
        let address = ChannelAddress { kind: at.kind.clone().unwrap_or_default(), address: at.address.clone() };
        let had = contact.addresses.len();
        contact.addresses.retain(|x| !address_is(x, &at.channel, &address));
        if contact.addresses.len() != had {
            said.push(format!("removed from {}", line_label(&at.channel)));
        }
    }
    if let Some(on) = a.sms {
        if contact.tier() == Tier::Owner {
            return invalid("an SMS from your own number is let in by the new-sender policy, not here");
        }
        if on && contact.access.is_none() {
            return invalid(format!("{} has no access yet: give them some first", contact.name_for(&ctx.actor)));
        }
        if on && contact.is_group() {
            return invalid(format!("{} is a group: an SMS is let in for a person", contact.name_for(&ctx.actor)));
        }
        if update_lets_sms_in(ctx.conn, a)? {
            owner_only(ctx, "letting an SMS in, which anyone can send in someone's name,")?;
        }
        if access.sms != on {
            access.sms = on;
            said.push(if on { "SMS from their number let in" } else { "SMS from their number held" }.into());
        }
    }
    if !a.member_names.is_empty() {
        said.extend(name_members(ctx, &mut contact, &a.member_names)?);
    }
    if said.is_empty() {
        return Ok(Output::Skipped { reason: "nothing changed".into() });
    }
    let was_access = contact.access.clone();
    if contact.access.is_some() || a.runs_at.is_some() || a.agent.is_some() {
        contact.access = Some(access);
    }
    ctx.put(&mut contact)?;
    retag_threads(ctx, &contact)?;
    // One kept on a machine it may run on no more, moved off it now: its
    // turns there stop.
    let ran = |access: Option<&ContactAccess>| access.and_then(|a| a.runs_at.clone());
    if contact.requires_isolated_runtime() && ran(was_access.as_ref()) != ran(contact.access.as_ref()) {
        stop_what_access_ended(ctx, was_access.as_ref(), &contact)?;
    }
    // A request still waiting from a handle of theirs added now is theirs,
    // so it is never left to approve as someone new.
    let settled = settle_waiting(ctx, &contact, &added)?;
    said.extend(settled.words());
    let mut changed = vec![before];
    changed.extend(settled.changed.iter().cloned());
    let summary = format!("{}: {}", contact.name, said.join(", "));
    let audit_id = audit(ctx, summary, about_contact(&contact), "assistant.contact.update", changed)?;
    settled.emit(ctx, &contact);
    ctx.emit(EventKind::AssistantContactChanged, ctx::row_ref(&contact), json!({ "contact": contact.id }));
    Ok(Output::Audited { audit_id, row: None })
}

/// A group's people named in it: each a label in this group alone, never a
/// contact of theirs or access of their own. A blank name clears it.
fn name_members(ctx: &Ctx, contact: &mut Contact, names: &[GroupMemberName]) -> R<Vec<String>> {
    if !contact.is_group() {
        return invalid("only group contacts have group members to name");
    }
    let mut said = Vec::new();
    for asked in names {
        if asked.channel.trim().is_empty() || asked.address.trim().is_empty() {
            return invalid("a group member is named by their line and address");
        }
        if matches!(ctx.actor, Actor::Thread { .. }) {
            line_named(ctx, &asked.channel)?;
        }
        if !contact.addresses.iter().any(|at| at.channel == asked.channel) {
            return invalid(format!("{} is not on {}", contact.name_for(&ctx.actor), line_label(&asked.channel)));
        }
        let name = asked.name.as_deref().map(str::trim).filter(|n| !n.is_empty());
        if let Some(name) = name {
            named(name, "a group member's name")?;
            if name.chars().count() > GROUP_MEMBER_NAME_MOST {
                return invalid(format!("a group member's name is at most {GROUP_MEMBER_NAME_MOST} characters"));
            }
        }
        let handle = ChannelAddress { kind: asked.kind.clone().unwrap_or_default(), address: asked.address.trim().to_owned() };
        // The line's own number is the line, never one of the group's people.
        if let Some(line) = ctx.get::<Channel>(&asked.channel)? {
            if is_lines_own(&line, &handle) {
                return invalid(format!("{} is {}'s own number, not someone in the group", handle.address, line_label(&line.name)));
            }
        }
        let name = name.map(str::to_owned);
        let member = match contact.members.iter_mut().position(|m| m.is(&asked.channel, &handle)) {
            Some(i) => &mut contact.members[i],
            None if name.is_none() => continue,
            None => {
                if contact.members.len() >= GROUP_MEMBERS_MOST {
                    return invalid(format!("a group keeps at most {GROUP_MEMBERS_MOST} people"));
                }
                contact.members.push(GroupMember { channel: asked.channel.clone(), address: handle.address.clone(), kind: asked.kind.clone().filter(|k| !k.is_empty()), name: None, seen_name: None });
                contact.members.last_mut().expect("just pushed")
            }
        };
        if member.name == name {
            continue;
        }
        // A provider's opaque id is never told; a phone or a username is.
        let shown = !opaque_handle(&member.handle()) && !opaque_handle(&handle);
        said.push(match (&name, shown) {
            (Some(name), true) => format!("named {} {name} in the group", member.address),
            (Some(name), false) => format!("named {name} in the group"),
            (None, true) => format!("cleared the name of {} in the group", member.address),
            (None, false) => match &member.name {
                Some(old) => format!("cleared the name {old} in the group"),
                None => "cleared a name in the group".to_owned(),
            },
        });
        member.name = name;
    }
    Ok(said)
}

/// Whether a handle is a provider's opaque id (Telegram's numeric
/// `user_id`, WhatsApp's `user:…`): saved and matched, never shown.
fn opaque_handle(handle: &ChannelAddress) -> bool {
    handle.kind == "user_id" || handle.address.trim().get(..5).is_some_and(|head| head.eq_ignore_ascii_case("user:"))
}

pub(crate) fn block(ctx: &mut Ctx, a: &ContactBlock) -> R<Output> {
    owner_side(ctx, "blocking someone")?;
    match (&a.contact, &a.request) {
        (Some(contact), None) => set_tier(ctx, &ContactSetTier { contact: contact.clone(), access: AccessChoice::preset(Tier::Blocked) }),
        (None, Some(request)) => {
            let mut row: AssistantRequest = need_reached::<AssistantRequest>(ctx, request.as_str(), |ctx, r| open_line_name_on(ctx.conn, &r.line))?;
            if row.state == RequestState::Blocked {
                return Ok(Output::Skipped { reason: "blocked already".into() });
            }
            let before = snap(&row);
            row.state = RequestState::Blocked;
            // Nothing of what they said is kept once blocked.
            row.held.clear();
            ctx.put(&mut row)?;
            let name = row.name.clone().unwrap_or_else(|| row.from.address.clone());
            let audit_id = audit(
                ctx,
                format!("Blocked {name} on {}", line_label(&row.line)),
                AuditSubject { kind: "request".into(), id: row.id.to_string(), name },
                "assistant.contact.block",
                vec![before],
            )?;
            ctx.emit(EventKind::AssistantContactChanged, ctx::row_ref(&row), json!({ "request": row.id, "tier": "blocked" }));
            Ok(Output::Audited { audit_id, row: None })
        }
        _ => invalid("name a contact or a request to block"),
    }
}

// ---------------------------------------------------------- requests

pub(crate) fn reply_once(ctx: &mut Ctx, a: &RequestReplyOnce) -> R<Output> {
    owner_side(ctx, "replying to a sender")?;
    named(&a.text, "the reply")?;
    let mut request: AssistantRequest = need_reached::<AssistantRequest>(ctx, a.request.as_str(), |ctx, r| open_line_name_on(ctx.conn, &r.line))?;
    if request.state != RequestState::Waiting {
        return conflict("that sender isn't waiting any more");
    }
    let line = line_named(ctx, &request.line)?;
    if super::channel::plugin_of(ctx, &line)?.is_none() {
        return invalid(format!("{} can't send yet: its plugin isn't installed", line_label(&line.name)));
    }
    let to = match &request.conversation {
        Conversation::Group { key, .. } => ChannelAddress { kind: "group_id".into(), address: key.clone() },
        Conversation::Direct => request.from.clone(),
    };
    request.replied_once.push(ReplyOnce { at: ctx.now, text: a.text.trim().to_owned() });
    ctx.put(&mut request)?;
    ctx.emit(EventKind::AssistantRepliedOnce, ctx::row_ref(&request), json!({ "request": request.id, "line": line.name }));
    let style = line.style.clone().unwrap_or_default();
    Ok(Output::ChannelSent { channel: line.name.clone(), to, contact: None, style, voice: None, messages: vec![a.text.trim().to_owned()], reply_to: None, choices: Vec::new(), message_ids: Vec::new() })
}

pub(crate) fn reveal(ctx: &mut Ctx, a: &RequestReveal) -> R<Output> {
    ctx.member("assistant.request.reveal")?;
    let mut request: AssistantRequest = ctx.need(a.request.as_str())?;
    let line = request.line.clone();
    let id = request.id.clone();
    let Some(message) = request.held.iter_mut().find(|m| m.id == a.message) else {
        return invalid("that message isn't held any more");
    };
    let Some(part) = message.parts.get_mut(a.part) else {
        return invalid("that message has no such file");
    };
    if part.revealed {
        return Ok(Output::Skipped { reason: "shown already".into() });
    }
    part.revealed = true;
    let detail = json!({ "request": id, "message": a.message, "part": a.part, "line": line, "media_ref": part.media_ref, "mime": part.mime, "name": part.name });
    ctx.put(&mut request)?;
    ctx.emit(EventKind::AssistantRevealAsked, ctx::row_ref(&request), detail);
    Ok(Output::Done)
}

pub(crate) fn revealed(ctx: &mut Ctx, a: &RequestRevealed) -> R<Output> {
    let mut request: AssistantRequest = ctx.need(a.request.as_str())?;
    let Some(part) = request.held.iter_mut().find(|m| m.id == a.message).and_then(|m| m.parts.get_mut(a.part)) else {
        return Ok(Output::Skipped { reason: "the held message is gone".into() });
    };
    if !part.revealed {
        return not_allowed("only an attachment the owner chose to see is fetched");
    }
    part.attachment = Some(a.attachment.clone());
    ctx.put(&mut request)?;
    ctx.emit(EventKind::AssistantRevealed, ctx::row_ref(&request), json!({ "request": a.request, "attachment": a.attachment }));
    Ok(Output::Done)
}

/// The owner says a waiting sender is not the one a suggested
/// pre-approval names: the match goes, and that pre-approval never lets
/// them in by itself. Said of an SMS alone, that holds for the SMS alone:
/// whoever writes from the handle itself may still be them (`gate`). Given
/// another handle, that pre-approval is not held to it (`update_preapproval`).
/// Never where any contact is reached at their address already ([`holder`]),
/// as none is suggested there ([`standing_match`]): what the request still
/// names is only kept, and his word on it would have to be undone before an
/// approval that left it ([`dismissed_since`]). That contact is named only
/// where the owner's assistant reaches them ([`open_contact_on`]), whoever
/// asks: it says this as the owner, so the actor does not tell the two apart.
pub(crate) fn dismiss_match(ctx: &mut Ctx, a: &RequestDismissMatch) -> R<Output> {
    ctx.member("assistant.request.dismiss_match")?;
    let mut request: AssistantRequest = ctx.need(a.request.as_str())?;
    if request.state != RequestState::Waiting {
        return conflict("that sender isn't waiting any more");
    }
    // Said of the one shown, never of another found since, nor of one that
    // is suggested no more; said of it already, it stands.
    if a.preapproval.as_ref().is_some_and(|shown| request.maybe.as_ref() != Some(shown) && !(request.maybe.is_none() && request.not_them.contains(shown))) {
        return conflict("this could be someone else now: look again");
    }
    let Some(pre) = request.maybe.clone() else {
        return Ok(Output::Skipped { reason: "no pre-approval is suggested for them".into() });
    };
    if let Some(contact) = holder(ctx.conn, &request.line, &request_address(&request), None)? {
        let named = open_contact_on(ctx.conn, &contact)?;
        return conflict(whose_words(&request_address(&request), &contact, &request.line, named));
    }
    let first = !request.not_them.contains(&pre);
    // Kept now: what they wrote goes in time, his word does not.
    let proven = request.held.iter().any(|m| m.transport != Some(Transport::Basic)) && !request.not_them_proven.contains(&pre);
    // Said of all they wrote already, so it is suggested no more: what the
    // request still names is left, as for someone reached (their handle may be
    // given back to them).
    if !first && !proven {
        return Ok(Output::Skipped { reason: "no pre-approval is suggested for them".into() });
    }
    let before = snap(&request);
    request.maybe = None;
    if first {
        request.not_them.push(pre.clone());
    }
    if proven {
        request.not_them_proven.push(pre.clone());
    }
    ctx.put(&mut request)?;
    let name = request.name.clone().unwrap_or_else(|| request.from.address.clone());
    let named = ctx.get::<Preapproval>(pre.as_str())?.map(|p| preapproval_name(&p)).unwrap_or_else(|| "the pre-approved person".into());
    let audit_id = audit(
        ctx,
        format!("{name} on {} is not {named}", line_label(&request.line)),
        AuditSubject { kind: "request".into(), id: request.id.to_string(), name },
        DISMISS_MATCH,
        vec![before],
    )?;
    Ok(Output::Audited { audit_id, row: None })
}

/// A released sender's held file, fetched where their assistant runs, put
/// on their conversation: on the message it came with while that waits
/// for a turn (its line saying the file is not opened taken away), else as
/// a message of its own, steered into a turn that runs and may take it.
/// One that waits but a turn is taking already (`Thread::may_take`) is the
/// turn's as it was: the file comes as a message of its own. Nothing for a
/// quiet contact (auto-reply off), whose messages reach no conversation.
pub(crate) fn attached(ctx: &mut Ctx, a: &AssistantAttached) -> R<Output> {
    let request: AssistantRequest = ctx.need(a.request.as_str())?;
    let Some(contact) = request.contact.clone() else {
        return conflict("that sender was not approved: their files stay unopened");
    };
    let contact: Contact = ctx.need(contact.as_str())?;
    if contact.tier() == Tier::Blocked {
        return Ok(Output::Skipped { reason: "they are blocked: nothing of theirs is kept".into() });
    }
    // A quiet contact's messages reach no conversation (`deliver_as`): nor
    // does a file of theirs, even one fetched as their auto-reply was
    // turned off, so it never queues a message or starts a turn.
    if contact.tier() != Tier::Owner && !contact.caps().auto_reply {
        return Ok(Output::Skipped { reason: format!("{} is not auto-replied to: their file stays out of the conversation", contact.name_or_kind()) });
    }
    // Only a file where their assistant runs, never elsewhere.
    let runs_at = contact.access.as_ref().and_then(|x| x.runs_at.clone());
    if contact.tier() != Tier::Owner && a.attachment.runs_at != runs_at {
        return not_allowed("their files are kept only where their assistant runs");
    }
    let line = line_named(ctx, &request.line)?;
    // Where its message was released: yours to your assistant thread.
    let (thread, by, text) = if contact.tier() == Tier::Owner {
        let (thread, member) = super::channel::owners_conversation(ctx, &line)?;
        (thread, Actor::Member { member }, format!("[A file you sent before this handle was yours has been opened: {}]", a.attachment.name))
    } else {
        let Some(thread) = super::channel::ruled_conversation(ctx, &line, &contact, &request.conversation, &request.from)? else {
            return Ok(Output::Skipped { reason: format!("{} does not answer {}", line.name, contact.name_or_kind()) });
        };
        // Words a thread reads as they are: never their address in them.
        let text = format!("[A file {} sent before you knew them has been opened: {}]", contact.name_or_kind(), a.attachment.name);
        (thread, Actor::Outside { name: contact.name_sent() }, text)
    };
    let mut row: Thread = ctx.need(thread.as_str())?;
    if row.queued.iter().flat_map(|m| m.attachments.iter()).any(|x| x.id == a.attachment.id) {
        return Ok(Output::Skipped { reason: "it is there already".into() });
    }
    let id = held_queued_id(&request.id, &a.message);
    // A turn taking it now has its words as they were: never changed under
    // it, nor a file it was not given.
    let taking = row.may_take() == Some(id.as_str());
    let queued_as = match row.queued.iter_mut().find(|m| m.id == id).filter(|_| !taking) {
        Some(message) => {
            message.attachments.push(a.attachment.clone());
            // Opened now: its words no longer say it is not.
            message.text = super::channel::opened_held_part(&message.text, a.part as usize);
            id
        }
        None => {
            let opened = QueuedMessage {
                id: opened_held_id(&request.id, &a.message, a.part),
                text,
                by,
                at: ctx.now,
                via: Some(line.name.clone()),
                via_id: None,
                via_from: None,
                via_group: None,
                via_event: Default::default(),
                attachments: vec![a.attachment.clone()],
                mentions: Vec::new(),
                via_reply_to: None,
                via_reply_to_text: None,
                via_parts: Vec::new(),
                from_routine: crate::reduce::routine::routine_mark(ctx, &ctx.actor.clone())?,
                via_unproven: false,
                via_from_name: None,
                job_ended: Vec::new(),
                execution_target: None,
                directed_by: None,
                local_key: super::direct::by_local_key(ctx)?,
                attached: Some(false),
                opened_file: true,
                coalesced_ids: Vec::new(),
                coalesced_from: Vec::new(),
                sender_hold: None,
                in_transcript: false,
            };
            // Its message was taken by a turn already: a turn that runs
            // now takes the file at once, steered in, as a message from the
            // line would be.
            if super::channel::steers_now(&row, &opened.by) && !crate::hub::session_exposed(ctx, &row)? {
                super::channel::steer_message(ctx, &row, &opened)?;
                return Ok(Output::Done);
            }
            let opened_as = opened.id.clone();
            row.queued.push(opened);
            opened_as
        }
    };
    super::run::put_queue_changed(ctx, &mut row)?;
    // `opened_file`: a file that came, on its own or onto its message, is
    // nobody acting on the thread (the hub's `someone_acted`).
    ctx.emit(
        EventKind::ThreadMessageQueued,
        ctx::row_ref(&row),
        json!({ "message": queued_as, "opened_file": true, "waiting": row.queued.len(), "via": line.name, "attachment": a.attachment.id }),
    );
    Ok(Output::Done)
}

/// The hub's minute tick: new senders held back by quiet hours or the
/// bundling window are told to the owner once those end, in one notice.
pub(crate) fn flush(ctx: &mut Ctx) -> R<Output> {
    let Some(mut workspace) = ctx.get::<Workspace>(WORKSPACE_KEY)? else {
        return Ok(Output::Skipped { reason: "no workspace yet".into() });
    };
    if workspace.assistant.unnotified.is_empty() {
        return Ok(Output::Skipped { reason: "nobody waits to be told about".into() });
    }
    if notice_waits(ctx, &workspace) {
        return Ok(Output::Skipped { reason: "quiet hours, or one was told within the bundling window".into() });
    }
    // The first still waiting leads; the rest are named with it.
    let mut lead: Option<AssistantRequest> = None;
    for id in &workspace.assistant.unnotified {
        if let Some(r) = ctx.get::<AssistantRequest>(id.as_str())? {
            if r.state == RequestState::Waiting {
                lead = Some(r);
                break;
            }
        }
    }
    let Some(mut lead) = lead else {
        workspace.assistant.unnotified.clear();
        ctx.put(&mut workspace)?;
        return Ok(Output::Skipped { reason: "they were all dealt with already".into() });
    };
    if workspace.assistant.unknown.mode != UnknownMode::NotifyOwnerLine {
        workspace.assistant.unnotified.clear();
        ctx.put(&mut workspace)?;
        return Ok(Output::Skipped { reason: "new senders are no longer told about".into() });
    }
    // The lead and every other one waiting are told together; those left
    // as they were wait for a member to tell.
    if tell_owner_of_senders(ctx, &mut lead)? {
        Ok(Output::Done)
    } else {
        Ok(Output::Skipped { reason: "there is no member to tell yet".into() })
    }
}

// ------------------------------------------------------- pre-approvals

fn preapproval_name(p: &Preapproval) -> String {
    p.name_hint.clone().or_else(|| p.handle.as_ref().map(|h| h.address.clone())).unwrap_or_else(|| "someone".into())
}

/// A handle a pre-approval may name on a line: no contact is reached
/// there (the gate would let them through as that contact, never use the
/// pre-approval), and no other live pre-approval names it (`but`, the one
/// being changed).
fn preapproval_free(ctx: &Ctx, line: &str, handle: &ChannelAddress, but: Option<&PreapprovalId>) -> R<()> {
    match preapproval_clash(ctx, line, handle, but)? {
        Some(reason) => conflict(reason),
        None => Ok(()),
    }
}

/// Why a pre-approval may not name a handle on a line, in words; none
/// when it may ([`preapproval_free`]).
fn preapproval_clash(ctx: &Ctx, line: &str, handle: &ChannelAddress, but: Option<&PreapprovalId>) -> R<Option<String>> {
    if let Some(other) = handle_taken(ctx, line, handle, None)? {
        return Ok(Some(whose(ctx, handle, &other, line)?));
    }
    let live = ctx.list::<Preapproval>("line = ? AND state = 'waiting'", &[Sql::Text(line.to_owned())])?;
    if live.iter().any(|p| Some(&p.id) != but && p.live(ctx.now) && p.handle.as_ref().is_some_and(|h| same_handle(h, handle))) {
        return Ok(Some(format!("{} is pre-approved on {} already", handle.address, line_label(line))));
    }
    Ok(None)
}

pub(crate) fn preapprove(ctx: &mut Ctx, a: &PreapprovalCreate) -> R<Output> {
    owner_side(ctx, "pre-approving someone")?;
    let line_name = a.line.trim();
    if line_name.is_empty() || line_name.eq_ignore_ascii_case("all") || line_name == "*" {
        return invalid("a pre-approval is for one line: choose the line first");
    }
    let line = line_named(ctx, line_name)?;
    reaches_others(ctx, &line, "no one else is pre-approved on it")?;
    let handle = match a.handle.as_deref().map(str::trim).filter(|h| !h.is_empty()) {
        Some(text) => Some(handle_on(ctx, &line, text)?),
        None => None,
    };
    let name_hint = a.name_hint.as_deref().map(str::trim).filter(|n| !n.is_empty()).map(|n| clip(n, NOTE_MOST));
    if handle.is_none() && name_hint.is_none() {
        return invalid("give their handle on the line, or at least a name");
    }
    if let Some(at) = a.expires_at {
        if at <= ctx.now {
            return invalid("the expiry is in the past");
        }
    }
    let (tier, caps) = a.access.resolve().or_else(invalid)?;
    if matches!(tier, Tier::Owner | Tier::Blocked) {
        return invalid("a pre-approval is Read only, Trusted or Fine-tune");
    }
    if let Some(handle) = &handle {
        preapproval_free(ctx, &line.name, handle, None)?;
    }
    let runs_at = chosen_or_default_for(ctx, &a.runs_at, tier, &caps)?;
    let id = ctx.new_id(RowKind::Preapproval, &a.id)?;
    let mut row = Preapproval {
        id,
        line: line.name.clone(),
        handle,
        name_hint,
        note: a.note.as_deref().map(str::trim).filter(|n| !n.is_empty()).map(|n| clip(n, NOTE_MOST)),
        expires_at: a.expires_at,
        tier,
        caps,
        runs_at,
        state: PreapprovalState::Waiting,
        at: ctx.now,
        contact: None,
        rev: Revision::ZERO,
        created_rev: Revision::ZERO,
    };
    ctx.put(&mut row)?;
    let how = if tier == Tier::Custom { "Fine-tuned".to_string() } else { tier.label().to_string() };
    let summary = format!("Pre-approved {} as {how} on {}", preapproval_name(&row), line_label(&row.line));
    let audit_id = audit(ctx, summary, AuditSubject { kind: "preapproval".into(), id: row.id.to_string(), name: preapproval_name(&row) }, "assistant.contact.preapprove", vec![fresh(&row)])?;
    ctx.emit(EventKind::AssistantPreapprovalChanged, ctx::row_ref(&row), json!({ "preapproval": row.id, "line": row.line }));
    Ok(Output::Audited { audit_id, row: Some(ctx::row_ref(&row)) })
}

pub(crate) fn update_preapproval(ctx: &mut Ctx, a: &PreapprovalUpdate) -> R<Output> {
    owner_side(ctx, "changing a pre-approval")?;
    let mut row: Preapproval = need_reached::<Preapproval>(ctx, a.preapproval.as_str(), |ctx, p| open_line_name_on(ctx.conn, &p.line))?;
    if row.state != PreapprovalState::Waiting {
        return conflict("that pre-approval was used or revoked");
    }
    let mut changed = vec![snap(&row)];
    let mut lifted = false;
    let (had, had_name, was_live) = (row.handle.clone(), row.name_hint.clone(), row.live(ctx.now));
    let line = line_named(ctx, &row.line)?;
    reaches_others(ctx, &line, "this pre-approval is never used there: revoke it instead")?;
    // Each field: left out, kept; `null` or empty, cleared.
    fn text(set: &Option<String>) -> Option<&str> {
        set.as_deref().map(str::trim).filter(|t| !t.is_empty())
    }
    if let Some(set) = &a.handle {
        row.handle = match text(set) {
            Some(t) => Some(handle_on(ctx, &line, t)?),
            None => None,
        };
    }
    if let Some(set) = &a.name_hint {
        row.name_hint = text(set).map(|n| clip(n, NOTE_MOST));
    }
    if row.handle.is_none() && row.name_hint.is_none() {
        return invalid("a pre-approval keeps a handle or a name");
    }
    if let Some(set) = &a.note {
        row.note = text(set).map(|n| clip(n, NOTE_MOST));
    }
    if let Some(set) = a.expires_at {
        if set.is_some_and(|at| at <= ctx.now) {
            return invalid("the expiry is in the past");
        }
        row.expires_at = set;
    }
    if let Some(access) = &a.access {
        let (tier, mut caps) = access.resolve().or_else(invalid)?;
        if matches!(tier, Tier::Owner | Tier::Blocked) {
            return invalid("a pre-approval is Read only, Trusted or Fine-tune");
        }
        // As for a contact (`set_tier`): a Fine-tuned choice sent without
        // `wiki` keeps the mode the pre-approval had.
        if keeps_wiki(access) {
            caps.wiki = Some(row.caps.wiki_or(row.tier));
        }
        if keeps_hive_mind(access) {
            // As `Contact::hive_mind_mode` reads it (N5): a read-only or
            // blocked pre-approval's hive mind is off, whatever it kept.
            let kept = match row.tier {
                Tier::ReadOnly | Tier::Blocked => AssistantHiveMindMode::Off,
                tier => row.caps.hive_mind_or(tier),
            };
            caps.hive_mind = Some(kept);
            caps.private_from_contacts |= row.caps.private_from_contacts;
        }
        row.tier = tier;
        row.caps = caps;
    }
    // Where it runs is judged by the access it comes to have. One restricted
    // now and left on a machine moves to the safest isolated target, or is
    // refused where there is none: it is not anyone's yet, so nothing of
    // theirs waits on it.
    if let Some(target) = &a.runs_at {
        check_target_for(ctx, target, row.tier, &row.caps)?;
        row.runs_at = target.clone();
    } else if requires_isolated_runtime(row.tier, &row.caps) && target_exposes(ctx, &row.runs_at)? {
        row.runs_at = match default_target(ctx)? {
            Some(target) => target,
            None => return invalid(format!("{RUNS_ISOLATED}: Places has none to move this pre-approval to, so set one up first")),
        };
    }
    // Pointed at another handle, or live again after it expired: held to
    // what `preapprove` holds a new one to. One left as it was keeps it.
    let mut moved = false;
    if let Some(handle) = &row.handle {
        moved = had.as_ref().is_none_or(|h| !same_handle(h, handle));
        if moved || (!was_live && row.live(ctx.now)) {
            preapproval_free(ctx, &line.name, handle, Some(&row.id))?;
        }
    }
    ctx.put(&mut row)?;
    // Not them was said of the match as it was. Whose handle this is now is his
    // newer word, so it stops no one who writes from it. Undone, it stands
    // again: the handle they had may be back with it. And whoever is waiting
    // is offered it no more once neither its handle nor its name is theirs.
    if had != row.handle || had_name != row.name_hint {
        // Not them is lifted from every request; a match is only a waiting one's.
        let of = if moved { "line = ?" } else { "line = ? AND state = 'waiting'" };
        for mut request in ctx.list::<AssistantRequest>(of, &[Sql::Text(line.name.clone())])? {
            let lifts = moved && request.not_them.contains(&row.id);
            if !lifts && request.maybe.as_ref() != Some(&row.id) {
                continue;
            }
            let before = snap(&request);
            if lifts {
                request.not_them.retain(|id| id != &row.id);
                request.not_them_proven.retain(|id| id != &row.id);
                lifted = true;
            }
            let goes = request.maybe.as_ref() == Some(&row.id) && stale_match(ctx, &request)?;
            if goes {
                request.maybe = None;
            }
            if lifts || goes {
                changed.push(before);
                ctx.put(&mut request)?;
            }
        }
    }
    let mut summary = format!("Changed the pre-approval for {}", preapproval_name(&row));
    if lifted {
        summary.push_str(", which lifts Not them");
    }
    let audit_id = audit(ctx, summary, AuditSubject { kind: "preapproval".into(), id: row.id.to_string(), name: preapproval_name(&row) }, UPDATE_PREAPPROVAL, changed)?;
    ctx.emit(EventKind::AssistantPreapprovalChanged, ctx::row_ref(&row), json!({ "preapproval": row.id }));
    Ok(Output::Audited { audit_id, row: None })
}

pub(crate) fn revoke_preapproval(ctx: &mut Ctx, a: &OnPreapproval) -> R<Output> {
    owner_side(ctx, "revoking a pre-approval")?;
    let mut row: Preapproval = need_reached::<Preapproval>(ctx, a.preapproval.as_str(), |ctx, p| open_line_name_on(ctx.conn, &p.line))?;
    if row.state != PreapprovalState::Waiting {
        return Ok(Output::Skipped { reason: "it is not waiting".into() });
    }
    let before = snap(&row);
    row.state = PreapprovalState::Revoked;
    ctx.put(&mut row)?;
    let summary = format!("Revoked the pre-approval for {}", preapproval_name(&row));
    let audit_id = audit(ctx, summary, AuditSubject { kind: "preapproval".into(), id: row.id.to_string(), name: preapproval_name(&row) }, "assistant.contact.revoke_preapproval", vec![before])?;
    ctx.emit(EventKind::AssistantPreapprovalChanged, ctx::row_ref(&row), json!({ "preapproval": row.id, "revoked": true }));
    Ok(Output::Audited { audit_id, row: None })
}

// ------------------------------------------------------- policy, lines

pub(crate) fn set_unknown(ctx: &mut Ctx, a: &PolicySetUnknown) -> R<Output> {
    owner_side(ctx, "the new-sender policy")?;
    let policy = &a.policy;
    if let Some(q) = policy.quiet_hours {
        if q.from >= 1440 || q.to >= 1440 || q.from == q.to {
            return invalid("quiet hours are two different times of day");
        }
    }
    if policy.bundle_ms < 0 || policy.bundle_ms > 24 * 3_600_000 {
        return invalid("bundling is between none and a day");
    }
    // Kept by the line's own name, as every lookup compares it.
    let mut policy = policy.clone();
    if let Some(named) = &policy.owner_line {
        let line = line_named(ctx, named)?;
        // Newly chosen, it is one of his assistant lines. One chosen
        // before this was checked is kept as it is when the rest of the
        // policy changes, until it is changed or its line goes.
        let unchanged = ctx.get::<Workspace>(WORKSPACE_KEY)?.and_then(|w| w.assistant.unknown.owner_line).as_deref() == Some(line.name.as_str());
        if !line.assistant && !unchanged {
            return invalid(format!("{} is not one of your assistant's lines: turn the assistant on there first", line_label(&line.name)));
        }
        // He is reached on it: his own handle there, or the line's own on
        // a plugin that reaches only him.
        if !super::channel::member_reached_on(ctx, &line)? {
            return invalid(format!("you have no handle on {}: add yours there first", line_label(&line.name)));
        }
        policy.owner_line = Some(line.name);
    }
    let mut workspace: Workspace = ctx.need(WORKSPACE_KEY)?;
    // One that sends no `owner_sms` (a client from before it) keeps what he
    // chose. Off is kept as none, as it was before he chose.
    let was_in = workspace.assistant.unknown.lets_owner_sms_in();
    if policy_lets_sms_in(ctx.conn, a)? {
        owner_only(ctx, "taking an SMS from your number as yours")?;
    }
    policy.owner_sms = policy.owner_sms.or(workspace.assistant.unknown.owner_sms).filter(|on| *on);
    let policy = &policy;
    if &workspace.assistant.unknown == policy {
        return Ok(Output::Skipped { reason: "it is that already".into() });
    }
    let before = snap(&workspace);
    workspace.assistant.unknown = policy.clone();
    ctx.put(&mut workspace)?;
    let words = match policy.mode {
        UnknownMode::NotifyOwnerLine => "Text me to approve",
        UnknownMode::HoldSilent => "Hold in Requests",
        UnknownMode::Ignore => "Ignore",
    };
    let sms = match (was_in, policy.lets_owner_sms_in()) {
        (_, true) => ", SMS from your number counts as yours",
        (true, false) => ", an SMS in your name is held again",
        (false, false) => "",
    };
    let audit_id = audit(ctx, format!("New senders: {words}{sms}"), AuditSubject { kind: "policy".into(), id: "unknown".into(), name: "New senders".into() }, "assistant.policy.set_unknown", vec![before])?;
    ctx.emit(EventKind::AssistantPolicySet, ctx::row_ref(&workspace), json!({ "mode": policy.mode }));
    Ok(Output::Audited { audit_id, row: None })
}

pub(crate) fn line_update(ctx: &mut Ctx, a: &LineUpdate) -> R<Output> {
    owner_side(ctx, "changing a line")?;
    let mut line = line_named(ctx, &a.line)?;
    let before = snap(&line);
    let mut said = Vec::new();
    if let Some(debounce) = a.debounce {
        // A line a channel plugin runs waits as its plugin's manifest says
        // (`channels.catalog` shows it, read only): it is not set here.
        // Rows that hold an older setting still load.
        if line.plugin.is_some() {
            return invalid(format!("{} waits as its channel plugin says: that is shown, not set", line_label(&line.name)));
        }
        if line.line.debounce != debounce {
            line.line.debounce = debounce;
            said.push(format!("waits {}", debounce.label()));
        }
    }
    if let Some(unknown) = a.unknown {
        if line.line.unknown != unknown {
            line.line.unknown = unknown;
            said.push(match unknown {
                None => "new senders follow the default".into(),
                Some(UnknownMode::NotifyOwnerLine) => "new senders: text me to approve".into(),
                Some(UnknownMode::HoldSilent) => "new senders: hold in Requests".into(),
                Some(UnknownMode::Ignore) => "new senders: ignore".into(),
            });
        }
    }
    if let Some(paused) = a.paused {
        if line.line.paused != paused {
            line.line.paused = paused;
            said.push(if paused { "paused" } else { "resumed" }.into());
        }
    }
    if said.is_empty() {
        return Ok(Output::Skipped { reason: "nothing changed".into() });
    }
    ctx.put(&mut line)?;
    let label = line_label(&line.name);
    let audit_id = audit(ctx, format!("{label}: {}", said.join(", ")), AuditSubject { kind: "line".into(), id: line.name.clone(), name: label }, "assistant.line.update", vec![before])?;
    ctx.emit(EventKind::AssistantLineUpdated, ctx::row_ref(&line), json!({ "line": line.name }));
    Ok(Output::Audited { audit_id, row: None })
}

pub(crate) fn line_counted(ctx: &mut Ctx, a: &LineCounted) -> R<Output> {
    let mut line = line_named(ctx, &a.line)?;
    line.traffic.outbound += a.outbound;
    line.traffic.last_out = Some(ctx.now);
    ctx.put(&mut line)?;
    Ok(Output::Done)
}

// ------------------------------------------------------------- routines

/// What an assistant routine does: a turn with its text, in a new thread
/// or the same one each run, on the model chosen for it.
fn upsert_does(a: &RoutineUpsert) -> RoutineDoes {
    let trimmed = |v: &Option<String>| v.as_deref().map(str::trim).filter(|v| !v.is_empty()).map(str::to_owned);
    RoutineDoes::Turn {
        text: a.text.trim().to_owned(),
        thread: None,
        role: None,
        to: a.to.clone().unwrap_or_default(),
        model: trimmed(&a.model),
        harness: trimmed(&a.harness),
        effort: trimmed(&a.effort),
        speed: trimmed(&a.speed),
    }
}

pub(crate) fn routine_upsert(ctx: &mut Ctx, a: &RoutineUpsert) -> R<Output> {
    owner_side(ctx, "an assistant routine")?;
    // A watcher runs a program on a node: only the member's yes to a
    // proposal (`routine.propose`) makes one, never an upsert.
    if a.when.supervised() {
        return invalid("an assistant routine runs no program: propose a routine that watches with `routine.propose`");
    }
    named(&a.name, "a routine's name")?;
    named(&a.text, "what the routine does")?;
    let line = line_named(ctx, &a.line)?;
    // Where its runs go, as the owner's assistant names it: a thread it
    // does not reach is told as one not there.
    if let (Actor::Thread { .. }, Some(RoutineTarget::Thread { thread })) = (&ctx.actor, &a.to) {
        reached::<Thread>(ctx, thread.as_str(), open_thread)?;
    }
    let (owner_name, place) = match &a.owner {
        Some(id) => {
            let contact: Contact = need_reached(ctx, id.as_str(), |ctx, c| open_contact_on(ctx.conn, c))?;
            if contact.tier() == Tier::Blocked {
                return invalid(format!("{} is blocked: a routine belongs to you or an approved contact", contact.name_for(&ctx.actor)));
            }
            if contact.tier() == Tier::Owner {
                ("You".to_string(), None)
            } else {
                let place = match contact.access.as_ref().and_then(|x| x.runs_at.clone()) {
                    Some(target) => place_of(ctx, &target)?,
                    None => None,
                };
                (contact.name.clone(), place)
            }
        }
        None => ("You".to_string(), None),
    };
    let owner = RoutineOwner {
        contact: a.owner.clone().filter(|id| ctx.get::<Contact>(id.as_str()).ok().flatten().is_some_and(|c| c.tier() != Tier::Owner)),
        line: Some(line.name.clone()),
    };
    match &a.routine {
        Some(id) => {
            let mut row: Routine = need_reached(ctx, id.as_str(), |ctx, r| open_routine_on(ctx.conn, r))?;
            if row.assistant.is_none() {
                return invalid("that routine is not an assistant routine");
            }
            if row.running.is_some() {
                return conflict("a run is going; change it after the run ends");
            }
            let was_row = row.clone();
            let before = snap(&row);
            row.name = a.name.trim().to_owned();
            // A new `when` starts it afresh: no watcher's health (an
            // assistant's routine never watches) and nothing folded.
            if row.when != a.when {
                row.watch = None;
                row.pending = None;
            }
            row.when = a.when.clone();
            let did = std::mem::replace(&mut row.does, upsert_does(a));
            row.does = super::routine::kept_does(&did, row.does);
            row.settings.place = place;
            row.settings.target = a.target.clone();
            let was = row.state;
            row.state = if a.on { RoutineState::On } else { RoutineState::Off };
            row.assistant = Some(owner);
            row.local_key = super::direct::routine_marked(ctx, &was_row, &row)?;
            super::routine::check_changed(ctx, &did, &row)?;
            ctx.put(&mut row)?;
            audit(ctx, format!("Changed {owner_name}'s routine {}", row.name), AuditSubject { kind: "routine".into(), id: row.id.to_string(), name: row.name.clone() }, "assistant.routine.upsert", vec![before])?;
            // Said as any change to a routine is: what runs it (the hub's
            // `on` routines and watchers) takes the change at once.
            ctx.emit(EventKind::RoutineUpdated, ctx::row_ref(&row), json!({ "name": row.name }));
            if was != row.state {
                let kind = if row.state == RoutineState::On { EventKind::RoutineTurnedOn } else { EventKind::RoutineTurnedOff };
                ctx.emit(kind, ctx::row_ref(&row), json!({ "by": ctx.actor }));
            }
            Ok(Output::Done)
        }
        None => {
            let create = RoutineCreate {
                id: None,
                scope: Scope::Workspace,
                name: a.name.trim().to_owned(),
                note: String::new(),
                reads: None,
                when: a.when.clone(),
                does: upsert_does(a),
                settings: RoutineSettings { place, target: a.target.clone(), ..RoutineSettings::default() },
                gate: None,
            };
            let mut row = super::routine::make(ctx, &create, if a.on { RoutineState::On } else { RoutineState::Off })?;
            row.assistant = Some(owner);
            ctx.put(&mut row)?;
            audit(ctx, format!("Made {owner_name}'s routine {}", row.name), AuditSubject { kind: "routine".into(), id: row.id.to_string(), name: row.name.clone() }, "assistant.routine.upsert", vec![fresh(&row)])?;
            Ok(created(&row))
        }
    }
}

pub(crate) fn routine_toggle(ctx: &mut Ctx, a: &RoutineToggle) -> R<Output> {
    // A routine's own thread may turn it off (a one-shot reminder, done),
    // never on, and never a contact's conversation.
    let its_own = match &ctx.actor {
        Actor::Thread { thread } if !a.on => ctx
            .get::<Thread>(thread.as_str())?
            .is_some_and(|row| !row.contact_conversation() && matches!(&row.origin, ThreadOrigin::Routine { routine, .. } if routine == &a.routine)),
        _ => false,
    };
    if !its_own {
        owner_side(ctx, "an assistant routine")?;
    } else if let Actor::Thread { thread } = &ctx.actor {
        // Its own thread sealed in turns nothing across the wall.
        open_assistant(ctx, thread)?;
    }
    let mut row: Routine = need_reached(ctx, a.routine.as_str(), |ctx, r| open_routine_on(ctx.conn, r))?;
    if row.assistant.is_none() {
        return invalid("that routine is not an assistant routine");
    }
    let state = if a.on { RoutineState::On } else { RoutineState::Off };
    if row.state == state {
        return Ok(Output::Skipped { reason: "it is already so".into() });
    }
    let before = snap(&row);
    row.state = state;
    if a.on {
        row.failures = 0;
    }
    ctx.put(&mut row)?;
    let summary = format!("Turned {} {}", if a.on { "on" } else { "off" }, row.name);
    audit(ctx, summary, AuditSubject { kind: "routine".into(), id: row.id.to_string(), name: row.name.clone() }, "assistant.routine.toggle", vec![before])?;
    ctx.emit(if a.on { EventKind::RoutineTurnedOn } else { EventKind::RoutineTurnedOff }, ctx::row_ref(&row), json!({ "by": ctx.actor }));
    Ok(Output::Done)
}

// --------------------------------------------------------- agent to agent

/// What a thread with a side in a sealed compartment is told when it would
/// send agent-to-agent.
const SEALED_SENDER: &str = "that thread is in a sealed compartment: nothing of it reaches the owner's assistant";

/// What the owner's assistant is told when its own thread was moved into a
/// sealed compartment (or its project sealed since): it decides on and
/// watches nothing from there.
const SEALED_ASSISTANT: &str = "the owner's assistant thread is in a sealed compartment: it reaches nothing from there";

/// Whether the owner's assistant reaches a thread: one with no side (itself,
/// a parent or its root) in a sealed compartment.
pub(crate) fn open_thread(ctx: &Ctx, thread: &Thread) -> R<bool> {
    open_thread_on(ctx.conn, thread)
}

/// Whether the owner's assistant reaches a project's work (none: work
/// outside projects): one in no sealed compartment.
fn open_work(ctx: &Ctx, project: Option<&ProjectId>) -> R<bool> {
    open_work_on(ctx.conn, project)
}

/// Whether the owner's assistant reaches a task: by its project, and by the
/// thread that owes it. One owed by a thread that is gone and in no project
/// is not reached (it fails closed), as `sight::Viewer::sees_item` has it.
fn open_item(ctx: &Ctx, item: &Item) -> R<bool> {
    open_item_on(ctx.conn, item)
}

/// Whether the owner's assistant reaches a job: by its thread's whole
/// reach. One whose thread is gone is not reached (it fails closed).
fn open_job(ctx: &Ctx, job: &Job) -> R<bool> {
    open_job_on(ctx.conn, job)
}

// The same walls on the record's connection alone, so what the reducers
// hold the owner's assistant to and what its list reads show it
// (`SqliteStore::assistant_*_list`) are said in one place and never drift.

/// [`open_thread`], on a connection.
pub(crate) fn open_thread_on(conn: &rusqlite::Connection, thread: &Thread) -> R<bool> {
    Ok(!reaching_of(thread, &crate::registry::Look(conn))?.sealed())
}

/// [`open_work`], on a connection.
pub(crate) fn open_work_on(conn: &rusqlite::Connection, project: Option<&ProjectId>) -> R<bool> {
    Ok(!Reaching::work(reach_ctx_of(project, &crate::registry::Look(conn))?).sealed())
}

/// [`open_item`], on a connection.
pub(crate) fn open_item_on(conn: &rusqlite::Connection, item: &Item) -> R<bool> {
    if !open_work_on(conn, item.project.as_ref())? {
        return Ok(false);
    }
    if let Some(owner) = &item.thread {
        match ctx::get::<Thread>(conn, owner.as_str())? {
            Some(owner) => return open_thread_on(conn, &owner),
            None if item.project.is_none() => return Ok(false),
            None => {}
        }
    }
    Ok(true)
}

/// [`open_job`], on a connection.
pub(crate) fn open_job_on(conn: &rusqlite::Connection, job: &Job) -> R<bool> {
    match ctx::get::<Thread>(conn, job.thread.as_str())? {
        Some(thread) => open_thread_on(conn, &thread),
        None => Ok(false),
    }
}

/// Whether a calling thread reaches anything at all: one that is there and
/// has no side in a sealed compartment. One that is not there reaches
/// nothing (it fails closed).
pub(crate) fn open_caller_on(conn: &rusqlite::Connection, thread: &ThreadId) -> R<bool> {
    match ctx::get::<Thread>(conn, thread.as_str())? {
        Some(row) => open_thread_on(conn, &row),
        None => Ok(false),
    }
}

/// Whether the owner's assistant reaches one side of an agent-to-agent
/// message, as `a2a_send` holds what it names: the owner is the
/// workspace's; a contact by [`open_contact_on`] (a contact's conversation
/// in a sealed project is passed over where a message lands,
/// `thread_of_party`); a thread, task, job or discussion by its whole
/// reach, one that is gone failing closed.
pub(crate) fn open_a2a_party_on(conn: &rusqlite::Connection, party: &A2aParty) -> R<bool> {
    match party {
        A2aParty::Owner => Ok(true),
        A2aParty::Contact { contact } => match ctx::get::<Contact>(conn, contact.as_str())? {
            Some(c) => open_contact_on(conn, &c),
            None => Ok(false),
        },
        A2aParty::Thread { thread } => open_caller_on(conn, thread),
        A2aParty::Item { item } => match ctx::get::<Item>(conn, item.as_str())? {
            Some(row) => open_item_on(conn, &row),
            None => Ok(false),
        },
        A2aParty::Job { job } => match ctx::get::<Job>(conn, job.as_str())? {
            Some(row) => open_job_on(conn, &row),
            None => Ok(false),
        },
        A2aParty::Discussion { channel } => match ctx::get::<BoardChannel>(conn, channel.as_str())? {
            Some(row) => open_work_on(conn, Some(&row.project)),
            None => Ok(false),
        },
        // Pill itself is the workspace's: no project, no wall.
        A2aParty::Hub => Ok(true),
    }
}

/// How far up a reply's chain, or an undo's, the walls are read.
const CHAIN_MOST: usize = 64;

/// Whether the owner's assistant reaches an agent-to-agent message: both
/// its sides, and both sides of every message it answers up its chain. A
/// chain that comes back on itself, runs past [`CHAIN_MOST`] or answers a
/// message that is not there is not reached (it fails closed).
pub(crate) fn open_a2a_on(conn: &rusqlite::Connection, msg: &A2aMessage) -> R<bool> {
    let mut seen = std::collections::HashSet::new();
    let mut at = msg.clone();
    for _ in 0..CHAIN_MOST {
        if !seen.insert(at.id.clone()) {
            return Ok(false);
        }
        if !open_a2a_party_on(conn, &at.from)? || !open_a2a_party_on(conn, &at.to)? {
            return Ok(false);
        }
        let Some(parent) = &at.reply_to else { return Ok(true) };
        match ctx::get::<A2aMessage>(conn, parent.as_str())? {
            Some(up) => at = up,
            None => return Ok(false),
        }
    }
    Ok(false)
}

/// Whether the owner's assistant reaches a routine: its project, the one
/// thread it always turns in (gone: not reached), and the threads its last
/// run went to and its proposal was accepted in, where they are there.
pub(crate) fn open_routine_on(conn: &rusqlite::Connection, routine: &Routine) -> R<bool> {
    if let Scope::Project { project } = &routine.scope {
        if !open_work_on(conn, Some(project))? {
            return Ok(false);
        }
    }
    if let Some(thread) = routine.does.named_thread() {
        if !open_caller_on(conn, &thread)? {
            return Ok(false);
        }
    }
    for thread in [&routine.last_thread, &routine.proposed_in].into_iter().flatten() {
        if let Some(row) = ctx::get::<Thread>(conn, thread.as_str())? {
            if !open_thread_on(conn, &row)? {
                return Ok(false);
            }
        }
    }
    // An assistant routine's line and owner: a line not there or kept for
    // a sealed compartment, or a contact not there or of one, is not
    // reached.
    if let Some(owner) = &routine.assistant {
        if let Some(line) = owner.line.as_deref() {
            if !open_line_name_on(conn, line)? {
                return Ok(false);
            }
        }
        if let Some(contact) = &owner.contact {
            match ctx::get::<Contact>(conn, contact.as_str())? {
                Some(c) if open_contact_on(conn, &c)? => {}
                _ => return Ok(false),
            }
        }
    }
    // The task its runs go to, and the one its last run filed, where there.
    let open_outcome = |outcome: &OutcomeId| -> R<bool> {
        match ctx::get::<Outcome>(conn, outcome.as_str())? {
            Some(row) => open_work_on(conn, Some(&row.project)),
            None => Ok(true),
        }
    };
    let open_task = |item: &ItemId| -> R<bool> {
        match ctx::get::<Item>(conn, item.as_str())? {
            Some(row) => open_item_on(conn, &row),
            None => Ok(true),
        }
    };
    let target_open = match routine.does.target() {
        Some(RoutineTarget::Task { item }) => open_task(&item)?,
        Some(RoutineTarget::NewTask { outcome: Some(outcome) } | RoutineTarget::SameTask { outcome: Some(outcome) }) => open_outcome(&outcome)?,
        _ => true,
    };
    if !target_open {
        return Ok(false);
    }
    match &routine.last_item {
        Some(item) => open_task(item),
        None => Ok(true),
    }
}

/// Whether the owner's assistant reaches a contact: You always; anyone
/// else unless one of the projects they are kept for is in a sealed
/// compartment, as `setting` holds a thread's view of a contact. A
/// personal one (kept for no project) and one of open projects alone are
/// reached.
pub(crate) fn open_contact_on(conn: &rusqlite::Connection, contact: &Contact) -> R<bool> {
    if contact.tier() == Tier::Owner {
        return Ok(true);
    }
    for project in &contact.projects {
        if !open_work_on(conn, Some(project))? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Whether the owner's assistant reaches a line by its name: one that is
/// there and that it reaches ([`open_channel_on`]). One that is not there
/// is not reached (it fails closed).
pub(crate) fn open_line_name_on(conn: &rusqlite::Connection, name: &str) -> R<bool> {
    match ctx::get::<Channel>(conn, name.trim())? {
        Some(line) => open_channel_on(conn, &line),
        None => Ok(false),
    }
}

/// Whether the owner's assistant (work outside projects) reaches a line:
/// one its channel covers, or one whose channel names nothing sealed, as
/// `setting` holds a thread's view of a line.
pub(crate) fn open_channel_on(conn: &rusqlite::Connection, channel: &Channel) -> R<bool> {
    let open_work = Reaching::work(reach_ctx_of(None, &crate::registry::Look(conn))?);
    Ok(open_work.covers(&channel.reach) || !super::setting::names_sealed_on(conn, &channel.reach)?)
}

/// Whether the owner's assistant reaches one row an audited change touched:
/// as it was before, as the change left it, and as it is now, each that is
/// there. A row of a kind kept behind a wall that is none of the three, or
/// one that does not read as its kind, is not reached (it fails closed).
fn undo_side_open<T: Stored>(conn: &rusqlite::Connection, row: &UndoRow, open: impl Fn(&rusqlite::Connection, &T) -> R<bool>) -> R<bool> {
    let mut any = false;
    for side in [&row.before, &row.after].into_iter().flatten() {
        let Ok(side) = serde_json::from_value::<T>(side.clone()) else { return Ok(false) };
        any = true;
        if !open(conn, &side)? {
            return Ok(false);
        }
    }
    if let Some(live) = ctx::get::<T>(conn, &row.row.id)? {
        any = true;
        if !open(conn, &live)? {
            return Ok(false);
        }
    }
    Ok(any)
}

/// What of a contact is kept on each line: its handles, a group's people
/// and its linked agent's handles there, each in words, in one order, so
/// two sides of a change compare line by line whatever order they were in.
fn contact_on_lines(contact: &Contact) -> std::collections::BTreeMap<String, Vec<String>> {
    let mut lines: std::collections::BTreeMap<String, Vec<String>> = std::collections::BTreeMap::new();
    let mut keep = |line: &str, what: &str, row: String| lines.entry(line.to_owned()).or_default().push(format!("{what}:{row}"));
    for at in &contact.addresses {
        keep(&at.channel, "address", serde_json::to_string(at).unwrap_or_default());
    }
    for member in &contact.members {
        keep(&member.channel, "member", serde_json::to_string(member).unwrap_or_default());
    }
    for at in contact.access.iter().filter_map(|a| a.agent.as_ref()).flat_map(|agent| &agent.addresses) {
        keep(&at.channel, "agent", serde_json::to_string(at).unwrap_or_default());
    }
    for kept in lines.values_mut() {
        kept.sort();
    }
    lines
}

/// Whether the owner's assistant reaches an audited change of a contact:
/// the contact, by [`open_contact_on`] on every side of it, and every line
/// the change touched (a handle, a group's person or a linked agent's
/// handle added, removed or changed there; all of them, for a contact made
/// or removed) by [`open_line_name_on`]. A change on a line kept for a
/// sealed compartment, of You included, is not reached; one of the same
/// contact on open lines alone is.
fn open_contact_undo_on(conn: &rusqlite::Connection, row: &UndoRow) -> R<bool> {
    if !undo_side_open::<Contact>(conn, row, open_contact_on)? {
        return Ok(false);
    }
    let side = |value: &Option<Value>| -> Option<Contact> { value.as_ref().and_then(|v| serde_json::from_value::<Contact>(v.clone()).ok()) };
    let after = match side(&row.after) {
        Some(after) => Some(after),
        None => match ctx::get::<Contact>(conn, &row.row.id)? {
            // An older entry kept no `after` for a row it left live. While
            // the row is still at the change's revision, the live row is as
            // the change left it; once it moved since (or no revision was
            // kept), which lines it touched is not known: it fails closed.
            Some(live) if row.after_rev != Revision::ZERO && ctx::rev_of(conn, row.row.kind, &row.row.id)? == row.after_rev => Some(live),
            Some(_) => return Ok(false),
            // No live row: only a removal at the change's own revision has
            // no `after` (it touched every line `before` had). An older edit
            // of a contact removed since fails closed.
            None if row.after_rev != Revision::ZERO && tombstone_rev(conn, row.row.kind, &row.row.id)? == Some(row.after_rev) => None,
            None => return Ok(false),
        },
    };
    let (before, after) = (side(&row.before).map(|c| contact_on_lines(&c)), after.map(|c| contact_on_lines(&c)));
    let touched: Vec<String> = match (&before, &after) {
        (Some(before), Some(after)) => {
            let empty = Vec::new();
            before.keys().chain(after.keys()).filter(|line| before.get(*line).unwrap_or(&empty) != after.get(*line).unwrap_or(&empty)).cloned().collect()
        }
        (Some(one), None) | (None, Some(one)) => one.keys().cloned().collect(),
        (None, None) => Vec::new(),
    };
    for line in &touched {
        if !open_line_name_on(conn, line)? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// [`undo_side_open`] by the row's kind: a subscription by what it
/// watches, a thread, routine, line or contact by its wall, a pre-approval
/// or held request by its line's; the assistant's own rules are the
/// workspace's. Any other kind is not reached.
pub(crate) fn open_undo_row_on(conn: &rusqlite::Connection, row: &UndoRow) -> R<bool> {
    match row.row.kind {
        RowKind::Subscription => undo_side_open::<Subscription>(conn, row, |conn, s| open_target_on(conn, &s.target)),
        RowKind::Thread => undo_side_open::<Thread>(conn, row, open_thread_on),
        RowKind::Routine => undo_side_open::<Routine>(conn, row, open_routine_on),
        RowKind::Channel => undo_side_open::<Channel>(conn, row, open_channel_on),
        RowKind::Contact => open_contact_undo_on(conn, row),
        RowKind::Preapproval => undo_side_open::<Preapproval>(conn, row, |conn, p| open_line_name_on(conn, &p.line)),
        RowKind::AssistantRequest => undo_side_open::<AssistantRequest>(conn, row, |conn, r| open_line_name_on(conn, &r.line)),
        RowKind::Workspace => Ok(true),
        _ => Ok(false),
    }
}

/// Whether the owner's assistant reaches an audited change: every row it
/// touched, what it is about as it is now, the change it undid (up its
/// chain, where still kept), and the thread that made it, where there.
pub(crate) fn open_audit_entry_on(conn: &rusqlite::Connection, entry: &AuditEntry) -> R<bool> {
    open_audit_entry_seen(conn, entry, &mut std::collections::HashSet::new())
}

fn open_audit_entry_seen(conn: &rusqlite::Connection, entry: &AuditEntry, seen: &mut std::collections::HashSet<AuditId>) -> R<bool> {
    if !seen.insert(entry.id.clone()) || seen.len() > CHAIN_MOST {
        return Ok(false);
    }
    if let Some(undo) = &entry.undo {
        for row in &undo.rows {
            if !open_undo_row_on(conn, row)? {
                return Ok(false);
            }
        }
    }
    match entry.subject.kind.as_str() {
        "subscription" => match ctx::get::<Subscription>(conn, &entry.subject.id)? {
            Some(row) if !open_target_on(conn, &row.target)? => return Ok(false),
            None if entry.undo.is_none() => return Ok(false),
            _ => {}
        },
        "routine" => {
            if let Some(row) = ctx::get::<Routine>(conn, &entry.subject.id)? {
                if !open_routine_on(conn, &row)? {
                    return Ok(false);
                }
            }
        }
        "line" => {
            if let Some(row) = ctx::get::<Channel>(conn, &entry.subject.id)? {
                if !open_channel_on(conn, &row)? {
                    return Ok(false);
                }
            }
        }
        "contact" => {
            if let Some(row) = ctx::get::<Contact>(conn, &entry.subject.id)? {
                if !open_contact_on(conn, &row)? {
                    return Ok(false);
                }
            }
        }
        "preapproval" => {
            if let Some(row) = ctx::get::<Preapproval>(conn, &entry.subject.id)? {
                if !open_line_name_on(conn, &row.line)? {
                    return Ok(false);
                }
            }
        }
        "request" => {
            if let Some(row) = ctx::get::<AssistantRequest>(conn, &entry.subject.id)? {
                if !open_line_name_on(conn, &row.line)? {
                    return Ok(false);
                }
            }
        }
        _ => {}
    }
    if let Some(undid) = &entry.undoes {
        if seen.contains(undid) {
            return Ok(false);
        }
        // One pruned past what is kept is read by this entry's own rows.
        if let Some(undid) = ctx::get::<AuditEntry>(conn, undid.as_str())? {
            if !open_audit_entry_seen(conn, &undid, seen)? {
                return Ok(false);
            }
        }
    }
    if let Actor::Thread { thread } = &entry.by {
        if let Some(row) = ctx::get::<Thread>(conn, thread.as_str())? {
            if !open_thread_on(conn, &row)? {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

/// A row the owner's assistant names by its id, as it is told of it: one
/// that is not there and one it does not reach (`reaches`) are refused
/// alike, as that row not being there, so naming an id never tells it a
/// sealed one is there.
fn reached<T: Stored>(ctx: &Ctx, key: &str, reaches: impl FnOnce(&Ctx, &T) -> R<bool>) -> R<T> {
    match ctx.get::<T>(key)? {
        Some(row) if reaches(ctx, &row)? => Ok(row),
        _ => ctx::no(Rejected::not_found(RowRef::new(T::KIND, key))),
    }
}

/// A row named by its id: held to [`reached`] for a thread (the owner's
/// assistant), any that is there for the member and the hub.
fn need_reached<T: Stored>(ctx: &Ctx, key: &str, reaches: impl FnOnce(&Ctx, &T) -> R<bool>) -> R<T> {
    match &ctx.actor {
        Actor::Thread { .. } => reached(ctx, key, reaches),
        _ => ctx.need(key),
    }
}

/// The owner's assistant's own thread, refused when it has a side in a
/// sealed compartment: moved into one by the member, or its project sealed
/// since.
fn open_assistant(ctx: &Ctx, thread: &ThreadId) -> R<()> {
    let row: Thread = ctx.need(thread.as_str())?;
    if !open_thread(ctx, &row)? {
        return not_allowed(SEALED_ASSISTANT);
    }
    Ok(())
}

/// Who a thread is when it sends agent-to-agent.
fn sender_of(ctx: &Ctx, thread: &Thread, on_behalf: &Option<A2aParty>) -> R<A2aParty> {
    // A thread with any side in a sealed compartment says nothing outside
    // it: by its whole reach, not its own project alone, so a helper outside
    // projects under a sealed root, or one that straddles a wall, is kept in.
    // Before the assistant's tag: a contact's conversation a line's rule
    // routed into a sealed project, its helpers, and a thread of the owner's
    // moved into one are kept in too. Before the owner's assistant itself
    // too: moved into a sealed project by the member (or its project sealed
    // since), it speaks for him no more, and is told so as itself, the
    // same words `owner_side` and the hub's reads give it.
    if !open_thread(ctx, thread)? {
        if is_owners_assistant(ctx, &thread.id)? {
            return not_allowed(SEALED_ASSISTANT);
        }
        return not_allowed(SEALED_SENDER);
    }
    if is_owners_assistant(ctx, &thread.id)? {
        return Ok(A2aParty::Owner);
    }
    // A workspace routine's run (the owner's own included, tagged his) is
    // not his assistant: it hands what it found to it as itself.
    let routine_run = is_workspace_routine_thread(ctx.conn, thread)?;
    if let Some(tag) = thread.assistant.as_ref().filter(|_| !routine_run) {
        if tag.contact_tier == Tier::Owner {
            return Ok(A2aParty::Owner);
        }
        let contact: Contact = ctx.need(tag.contact_id.as_str())?;
        // A contact kept for a sealed project says nothing outside it, on
        // an open line too.
        if !open_contact_on(ctx.conn, &contact)? {
            return not_allowed(SEALED_SENDER);
        }
        if !contact.caps().a2a_enabled {
            return not_allowed(format!(
                "agent-to-agent is off for {}: {} contacts do not reach the owner's agent",
                contact.name_or_kind(),
                contact.tier().label()
            ));
        }
        return Ok(A2aParty::Contact { contact: contact.id });
    }
    // On behalf only of work of its own: in its project, or its own. A row
    // that is not there is told as one elsewhere, so neither tells a missing
    // id from one across a wall. A row in its project with a side in a sealed
    // compartment (a task owed by, or a job of, a thread straddling a wall),
    // and a job of a conversation the assistant holds from it, are told as
    // one elsewhere too.
    let elsewhere = || not_allowed("a thread sends on behalf of its own project's tasks, jobs and discussions only");
    match on_behalf {
        None => Ok(A2aParty::Thread { thread: thread.id.clone() }),
        Some(A2aParty::Item { item }) => {
            let Some(row) = ctx.get::<Item>(item.as_str())? else {
                return elsewhere();
            };
            if row.thread.as_ref() != Some(&thread.id) && (row.project.is_none() || row.project != thread.project) {
                return elsewhere();
            }
            if !open_item(ctx, &row)? {
                return elsewhere();
            }
            Ok(A2aParty::Item { item: item.clone() })
        }
        Some(A2aParty::Job { job }) => {
            let Some(row) = ctx.get::<Job>(job.as_str())? else {
                return elsewhere();
            };
            if row.thread != thread.id {
                let Some(owner) = ctx.get::<Thread>(row.thread.as_str())? else {
                    return elsewhere();
                };
                if !(owner.project.is_some()
                    && owner.project == thread.project
                    && open_thread(ctx, &owner)?
                    && !holds_from(ctx.conn, &thread.id, &owner)?)
                {
                    return elsewhere();
                }
            }
            Ok(A2aParty::Job { job: job.clone() })
        }
        Some(A2aParty::Discussion { channel }) => {
            let Some(row) = ctx.get::<BoardChannel>(channel.as_str())? else {
                return elsewhere();
            };
            if Some(&row.project) != thread.project.as_ref() {
                return elsewhere();
            }
            Ok(A2aParty::Discussion { channel: channel.clone() })
        }
        Some(A2aParty::Thread { thread: t }) if t == &thread.id => Ok(A2aParty::Thread { thread: t.clone() }),
        Some(_) => invalid("a thread sends on its own behalf, or for a task, job or discussion"),
    }
}

/// The thread a message to a party lands in, if one hears it.
///
/// Sent by a thread, nothing lands in a thread with a side in a sealed
/// compartment: a contact's conversation a line's rule routed into one is
/// passed over for one that is not (none: it lands nowhere), and a thread,
/// a task's owing thread or the owner's assistant thread now in one (moved
/// there, or its project sealed since the message it answers) hears
/// nothing, as one that is gone hears nothing. The member's and the hub's
/// are not held.
fn thread_of_party(ctx: &mut Ctx, party: &A2aParty) -> R<Option<ThreadId>> {
    let held = matches!(ctx.actor, Actor::Thread { .. });
    let found = match party {
        A2aParty::Owner => {
            let member = match ctx.list::<Member>("revoked = 0", &[])?.into_iter().next() {
                Some(m) => m.id,
                None => return Ok(None),
            };
            Some(super::channel::assistant_thread(ctx, &member)?)
        }
        A2aParty::Thread { thread } => Some(thread.clone()),
        A2aParty::Contact { contact } => {
            let mut theirs = Vec::new();
            for t in ctx.list::<Thread>("1", &[])? {
                if t.state == ThreadState::Archived || !t.assistant.as_ref().is_some_and(|tag| &tag.contact_id == contact) {
                    continue;
                }
                if held && !open_thread(ctx, &t)? {
                    continue;
                }
                if crate::hub::project_archived(ctx, &t)? {
                    continue;
                }
                theirs.push(t);
            }
            theirs.into_iter().max_by_key(|t| (t.assistant.as_ref().is_some_and(|tag| tag.agent), t.created_rev)).map(|t| t.id)
        }
        A2aParty::Item { item } => ctx.get::<Item>(item.as_str())?.and_then(|i| i.thread),
        // Pill keeps no thread: a reply to it is kept, and lands nowhere.
        A2aParty::Job { .. } | A2aParty::Discussion { .. } | A2aParty::Hub => None,
    };
    let Some(thread) = found else { return Ok(None) };
    if held {
        match ctx.get::<Thread>(thread.as_str())? {
            Some(row) if open_thread(ctx, &row)? => {}
            _ => return Ok(None),
        }
    }
    Ok(Some(thread))
}

fn party_words(ctx: &Ctx, party: &A2aParty) -> R<String> {
    Ok(match party {
        A2aParty::Owner => "your assistant".into(),
        A2aParty::Contact { contact } => format!("{}'s agent", ctx.get::<Contact>(contact.as_str())?.map(|c| c.name_or_kind()).unwrap_or_default()),
        A2aParty::Thread { thread } => {
            let row = ctx.get::<Thread>(thread.as_str())?;
            // A thread a workspace routine's turn holds (or one now drives),
            // or a routine's run: the first of them still a routine with a
            // name.
            let mut routine = None;
            if let Some(row) = row.as_ref() {
                let turn = match &row.turn_by {
                    Some(Actor::Routine { routine }) => Some(routine),
                    _ => None,
                };
                let origin = match &row.origin {
                    ThreadOrigin::Routine { routine, .. } => Some(routine),
                    _ => None,
                };
                for id in [row.routine_hold.as_ref(), turn, origin].into_iter().flatten() {
                    if let Some(name) = ctx.get::<Routine>(id.as_str())?.map(|r| r.name).filter(|name| !name.trim().is_empty()) {
                        routine = Some(name);
                        break;
                    }
                }
            }
            match routine {
                Some(name) => format!("routine {}", name.trim()),
                None => format!("thread {}", row.map(|t| title_for(ctx.conn, &Actor::Hub, &t)).transpose()?.unwrap_or_default()),
            }
        }
        A2aParty::Item { item } => format!("task {}", ctx.get::<Item>(item.as_str())?.map(|i| i.title).unwrap_or_default()),
        A2aParty::Job { .. } => "a job".into(),
        A2aParty::Discussion { channel } => format!("discussion {}", ctx.get::<BoardChannel>(channel.as_str())?.map(|c| c.name).unwrap_or_default()),
        A2aParty::Hub => "Pill".into(),
    })
}

/// A thread settled by hand, in an archived project, or under an ancestor
/// that can't come back, takes no message: refused, rather than sent to
/// land nowhere, so the sender knows it was not delivered and can tell the
/// owner. One the hub auto-settled is brought back for it where it lands
/// ([`land`]).
fn takes_messages(ctx: &Ctx, thread: Option<&ThreadId>) -> R<()> {
    let Some(thread) = thread else { return Ok(()) };
    if let Some(row) = ctx.get::<Thread>(thread.as_str())? {
        if row.state == ThreadState::Archived && !super::run::revivable(ctx, &row)? {
            return conflict("that thread is archived: only the owner can unarchive it to take messages");
        }
        if row.state != ThreadState::Archived && crate::hub::project_archived(ctx, &row)? {
            return conflict("that thread's project is archived: it takes no messages");
        }
    }
    Ok(())
}

/// Lands a message in a thread, as a steer would: agent traffic is never
/// queued behind a person. It steers into a running turn only when nothing
/// waits but the message that turn takes, and the turn's routine is the
/// sender's (none and none, or the same one); otherwise it waits in order
/// for a turn of its own. One the hub auto-settled for inactivity (or with
/// such a parent) is brought back first, as no one settled it: a late
/// answer from the owner, past the window that held it, still reaches it.
/// One archived by hand, or in an archived project, takes nothing
/// (`a2a_send` and `a2a_reply` refuse it before this: [`takes_messages`]).
fn land(ctx: &mut Ctx, thread: &ThreadId, text: String, by: Actor) -> R<()> {
    let Some(mut row) = ctx.get::<Thread>(thread.as_str())? else { return Ok(()) };
    if crate::hub::project_archived(ctx, &row)? {
        return Ok(());
    }
    if row.state == ThreadState::Archived {
        match super::run::revive_auto_settled(ctx, row, "brought back for an agent-to-agent message")? {
            Some(back) => row = back,
            None => return Ok(()),
        }
    }
    let id = ctx.ids.ulid(ctx.now).to_string();
    // The routine whose run sends it (the doer of this command, or the
    // sender named), as `run::steer_running` would mark the turn with it.
    let from_routine = match crate::reduce::routine::routine_mark(ctx, &ctx.actor.clone())? {
        Some(routine) => Some(routine),
        None => crate::reduce::routine::routine_mark(ctx, &by)?,
    };
    // A turn of it that runs takes it now, steered in: only when nothing
    // else waits in its queue (but the message that turn takes), so it
    // never overtakes what came before it, and only into a turn of the
    // same routine's run, or of none: a routine's message never taints a
    // clean turn (the member's own), nor an agent's a routine's turn, nor
    // one routine's another's (invariant 9). Otherwise it waits for a turn
    // of its own.
    let waiting = row.queued.iter().any(|m| row.may_take() != Some(m.id.as_str()));
    if !waiting && row.turn_routine == from_routine && super::run::steer_running(ctx, &row, &id, &text, &by, json!({}))? {
        return Ok(());
    }
    let local_key = super::direct::by_local_key(ctx)?;
    let message = QueuedMessage { id, text, by, at: ctx.now, via: None, via_id: None, via_from: None, via_group: None, via_event: Default::default(), attachments: Vec::new(), mentions: Vec::new(), via_reply_to: None, via_reply_to_text: None, via_parts: Vec::new(), from_routine, via_unproven: false, via_from_name: None, job_ended: Vec::new(), execution_target: None, directed_by: None, local_key, attached: Some(false), opened_file: false, coalesced_ids: Vec::new(), coalesced_from: Vec::new(), sender_hold: None, in_transcript: false };
    row.queued.push(message.clone());
    super::run::put_queue_changed(ctx, &mut row)?;
    ctx.emit(EventKind::ThreadMessageQueued, ctx::row_ref(&row), json!({ "message": message.id, "waiting": row.queued.len() }));
    Ok(())
}

pub(crate) fn a2a_send(ctx: &mut Ctx, a: &A2aSend) -> R<Output> {
    named(&a.text, "the message")?;
    let to = a.to.clone().unwrap_or(A2aParty::Owner);
    // Pill writes as itself to the owner's assistant (what it found by
    // itself: a sign-in its health check found broken), never as the
    // assistant writing to itself; nothing else writes as Pill, and Pill
    // hears no message.
    if to == A2aParty::Hub || a.on_behalf.as_ref() == Some(&A2aParty::Hub) {
        return invalid("Pill takes no agent-to-agent message: decide Pill's with `assistant_a2a_reply`");
    }
    let from = match ctx.actor.clone() {
        Actor::Hub if to == A2aParty::Owner => A2aParty::Hub,
        Actor::Member { .. } | Actor::Hub => A2aParty::Owner,
        Actor::Thread { thread } => {
            let row: Thread = ctx.need(thread.as_str())?;
            sender_of(ctx, &row, &a.on_behalf)?
        }
        _ => return not_allowed("an agent-to-agent message is sent by a thread"),
    };
    if from == to {
        return invalid("a message to itself");
    }
    // Only the owner's assistant writes to others; everyone else writes to
    // it: spends and approvals always route to the owner's agent.
    if from != A2aParty::Owner && to != A2aParty::Owner {
        return not_allowed("agent-to-agent goes through the owner's assistant: send to it");
    }
    if let A2aParty::Contact { contact } = &to {
        let c: Contact = need_reached(ctx, contact.as_str(), |ctx, c| open_contact_on(ctx.conn, c))?;
        if !c.caps().a2a_enabled {
            return not_allowed(format!("agent-to-agent is off for {}", c.name_or_kind()));
        }
    }
    // The owner's assistant reaches no sealed compartment, as it watches
    // none: by the whole reach of what it names (a thread, the thread that
    // owes a task or runs a job, a discussion's project), not its own
    // project alone, so a helper outside projects under a sealed root and a
    // straddler are out of it too. One that is not there and one it does
    // not reach are refused alike, as that row not being there. A contact's
    // conversation in a sealed project is passed over where it lands
    // (`thread_of_party`).
    if from == A2aParty::Owner && matches!(ctx.actor, Actor::Thread { .. }) {
        match &to {
            A2aParty::Thread { thread } => {
                reached::<Thread>(ctx, thread.as_str(), open_thread)?;
            }
            A2aParty::Item { item } => {
                reached::<Item>(ctx, item.as_str(), open_item)?;
            }
            A2aParty::Discussion { channel } => {
                reached::<BoardChannel>(ctx, channel.as_str(), |ctx, c| open_work(ctx, Some(&c.project)))?;
            }
            A2aParty::Job { job } => {
                reached::<Job>(ctx, job.as_str(), open_job)?;
            }
            A2aParty::Owner | A2aParty::Contact { .. } | A2aParty::Hub => {}
        }
    }
    if a.kind == A2aKind::Spend && a.spend.is_none() {
        return invalid("a spend names its amount and currency");
    }
    if let Some(spend) = &a.spend {
        if !SpendLink::currency_ok(&spend.currency) {
            return invalid("a spend's `currency` is a code of 3 to 5 letters (`EUR`, `USDC`)");
        }
    }
    // Found once, here: finding the owner's thread may start it.
    let target = thread_of_party(ctx, &to)?;
    takes_messages(ctx, target.as_ref())?;
    let id = ctx.new_id(RowKind::A2aMessage, &a.id)?;
    let mut row = A2aMessage {
        id,
        from: from.clone(),
        to: to.clone(),
        kind: a.kind,
        text: a.text.trim().to_owned(),
        urgent: a.urgent,
        spend: a.spend.clone(),
        reply_to: None,
        state: A2aState::New,
        note: None,
        at: ctx.now,
        rev: Revision::ZERO,
        created_rev: Revision::ZERO,
    };
    ctx.put(&mut row)?;
    // It lands in the receiver's thread for its agent to judge: the owner
    // is never told directly.
    if let Some(thread) = target {
        let mut words = format!("[Agent-to-agent from {}", party_words(ctx, &from)?);
        if a.urgent {
            words.push_str(", urgent");
        }
        if let Some(spend) = &a.spend {
            words.push_str(&format!(", spend {} {}{}", spend.currency.trim(), pill_proto::currency::minor_decimal(spend.amount, &spend.currency), spend.vendor.as_ref().map(|v| format!(" at {v}")).unwrap_or_default()));
        }
        words.push_str(&format!(", message {}] {}", row.id, row.text));
        if to == A2aParty::Owner {
            words.push_str("\nNothing was sent to the owner. Decide with assistant_a2a_reply: handled (silently), replied (answer them), or escalated. assistant_a2a_reply never messages the owner on a channel: to tell him, write to him yourself with channel_send (or ask_raise / notice_post), then mark it escalated with an optional internal note. Never pass it on raw.");
        }
        land(ctx, &thread, words, ctx.actor.clone())?;
    }
    ctx.emit(
        EventKind::AssistantA2aSent,
        ctx::row_ref(&row),
        json!({ "message": row.id, "from": row.from, "to": row.to, "kind": row.kind, "urgent": row.urgent }),
    );
    Ok(created(&row))
}

pub(crate) fn a2a_reply(ctx: &mut Ctx, a: &A2aReply) -> R<Output> {
    match &ctx.actor {
        Actor::Member { .. } | Actor::Hub => {}
        // Moved into a sealed compartment (or its project sealed since), it
        // decides on nothing from there.
        Actor::Thread { thread } if is_owners_assistant(ctx, thread)? => open_assistant(ctx, thread)?,
        _ => return not_allowed("only the owner's assistant decides on agent-to-agent messages"),
    }
    // One the owner's assistant does not reach (`#9147` holds it from
    // `assistant.a2a.list`) is told as one not there, before who it is to
    // or whether it was decided on is told, and nothing of it changes.
    let mut row: A2aMessage = need_reached(ctx, a.message.as_str(), |ctx, m| open_a2a_on(ctx.conn, m))?;
    if row.to != A2aParty::Owner {
        return invalid("only messages to the owner's assistant are decided on");
    }
    if row.state != A2aState::New {
        return conflict("that message was decided on already");
    }
    match a.decision {
        A2aState::New => return invalid("decide `handled`, `replied` or `escalated`"),
        A2aState::Handled => {}
        A2aState::Replied => {
            named(&a.text, "the reply")?;
            // Refused before anything is written, the message stays `new`:
            // to be handled or escalated instead (the owner told on
            // `channel_send`).
            let target = thread_of_party(ctx, &row.from)?;
            takes_messages(ctx, target.as_ref())?;
            let id: A2aId = ctx.id();
            let mut reply = A2aMessage {
                id,
                from: A2aParty::Owner,
                to: row.from.clone(),
                kind: A2aKind::Reply,
                text: a.text.trim().to_owned(),
                urgent: false,
                spend: None,
                reply_to: Some(row.id.clone()),
                state: A2aState::Handled,
                note: None,
                at: ctx.now,
                rev: Revision::ZERO,
                created_rev: Revision::ZERO,
            };
            ctx.put(&mut reply)?;
            if let Some(thread) = target {
                land(ctx, &thread, format!("[Agent-to-agent reply from the owner's assistant, to message {}] {}", row.id, reply.text), ctx.actor.clone())?;
            }
        }
        // A disposition only: escalated records that the owner was told,
        // by the assistant itself on `channel_send` (or an Inbox ask or
        // notice). Nothing goes out on a channel from here; the text is
        // an optional internal note, as on `handled`.
        A2aState::Escalated => {}
    }
    row.state = a.decision;
    row.note = Some(a.text.trim().to_owned()).filter(|t| !t.is_empty());
    ctx.put(&mut row)?;
    ctx.emit(EventKind::AssistantA2aDecided, ctx::row_ref(&row), json!({ "message": row.id, "decision": row.state }));
    Ok(Output::Done)
}

// ---------------------------------------------------------- subscriptions

/// What a subscription watches must be there. The owner's assistant runs
/// outside every project: it never watches into a sealed compartment, by
/// the whole reach of what it names (a thread, the thread that owes a task
/// or runs a job, a discussion's or a project's compartment), and one that
/// is not there and one it does not reach are refused alike, as that row
/// not being there. Its own thread moved into a sealed compartment watches
/// nothing. The member and the hub may watch anything that is there.
fn sees_target(ctx: &Ctx, target: &SubTarget) -> R<()> {
    let Actor::Thread { thread } = &ctx.actor else {
        match target {
            SubTarget::Item { item } => {
                ctx.need::<Item>(item.as_str())?;
            }
            SubTarget::Thread { thread } => {
                ctx.need::<Thread>(thread.as_str())?;
            }
            SubTarget::Discussion { channel } => {
                ctx.need::<BoardChannel>(channel.as_str())?;
            }
            SubTarget::Job { job } => {
                ctx.need::<Job>(job.as_str())?;
            }
            SubTarget::Project { project } => {
                ctx.need::<Project>(project.as_str())?;
            }
            SubTarget::NeedsYou => {}
        }
        return Ok(());
    };
    open_assistant(ctx, thread)?;
    if open_target(ctx, target)? {
        return Ok(());
    }
    // Every target not reached names a row; were one ever to name none, it
    // is refused, never let through (it fails closed). Its own thread is
    // open here (`open_assistant` above), so it is the target that is not.
    match target_ref(target) {
        Some(row) => ctx::no(Rejected::not_found(row)),
        None => invalid("that target cannot be watched"),
    }
}

/// The row a subscription's target names, as it is refused when it is not
/// there or not reached (none: what needs the owner, no row).
fn target_ref(target: &SubTarget) -> Option<RowRef> {
    Some(match target {
        SubTarget::Item { item } => RowRef::new(<Item as Stored>::KIND, item.as_str()),
        SubTarget::Thread { thread } => RowRef::new(<Thread as Stored>::KIND, thread.as_str()),
        SubTarget::Discussion { channel } => RowRef::new(<BoardChannel as Stored>::KIND, channel.as_str()),
        SubTarget::Job { job } => RowRef::new(<Job as Stored>::KIND, job.as_str()),
        SubTarget::Project { project } => RowRef::new(<Project as Stored>::KIND, project.as_str()),
        SubTarget::NeedsYou => return None,
    })
}

/// Whether the owner's assistant reaches what a subscription watches, by
/// the same whole reach `sees_target` holds it to (the one place it is
/// said): a target row that is not there is not reached (it fails closed),
/// so one gone since and one in a sealed compartment are alike.
fn open_target(ctx: &Ctx, target: &SubTarget) -> R<bool> {
    open_target_on(ctx.conn, target)
}

/// [`open_target`], on a connection.
pub(crate) fn open_target_on(conn: &rusqlite::Connection, target: &SubTarget) -> R<bool> {
    match target {
        SubTarget::Item { item } => match ctx::get::<Item>(conn, item.as_str())? {
            Some(row) => open_item_on(conn, &row),
            None => Ok(false),
        },
        SubTarget::Thread { thread } => open_caller_on(conn, thread),
        SubTarget::Discussion { channel } => match ctx::get::<BoardChannel>(conn, channel.as_str())? {
            Some(row) => open_work_on(conn, Some(&row.project)),
            None => Ok(false),
        },
        SubTarget::Job { job } => match ctx::get::<Job>(conn, job.as_str())? {
            Some(row) => open_job_on(conn, &row),
            None => Ok(false),
        },
        SubTarget::Project { project } => match ctx::get::<Project>(conn, project.as_str())? {
            Some(row) => open_work_on(conn, Some(&row.id)),
            None => Ok(false),
        },
        SubTarget::NeedsYou => Ok(true),
    }
}

fn subscriber(ctx: &Ctx) -> R<()> {
    match &ctx.actor {
        Actor::Member { .. } | Actor::Hub => Ok(()),
        Actor::Thread { thread } if is_owners_assistant(ctx, thread)? => Ok(()),
        _ => not_allowed("only the owner's assistant watches things for him"),
    }
}

pub(crate) fn subscription_upsert(ctx: &mut Ctx, a: &SubscriptionUpsert) -> R<Output> {
    subscriber(ctx)?;
    sees_target(ctx, &a.target)?;
    // The owner's assistant names by id only a subscription it reaches: one
    // that watches into a sealed compartment, or what is gone, is to it as
    // an id never used, so it is neither overwritten nor told it is there.
    let existing = match &a.id {
        Some(id) => match ctx.get::<Subscription>(id.as_str())? {
            Some(row) if matches!(ctx.actor, Actor::Thread { .. }) && !open_target(ctx, &row.target)? => None,
            found => found,
        },
        None => ctx.list::<Subscription>("1", &[])?.into_iter().find(|s| s.target == a.target),
    };
    match existing {
        Some(mut row) => {
            let before = snap(&row);
            row.target = a.target.clone();
            row.note = a.note.trim().to_owned();
            row.on = a.on;
            ctx.put(&mut row)?;
            audit(ctx, "Changed what your assistant watches".into(), AuditSubject { kind: "subscription".into(), id: row.id.to_string(), name: "Watching".into() }, "assistant.subscription.upsert", vec![before])?;
            ctx.emit(EventKind::AssistantSubscriptionSet, ctx::row_ref(&row), json!({ "subscription": row.id }));
            Ok(Output::Done)
        }
        None => {
            let id = ctx.new_id(RowKind::Subscription, &a.id)?;
            let mut row = Subscription {
                id,
                target: a.target.clone(),
                note: a.note.trim().to_owned(),
                on: a.on,
                by: ctx.actor.clone(),
                at: ctx.now,
                rev: Revision::ZERO,
                created_rev: Revision::ZERO,
            };
            ctx.put(&mut row)?;
            audit(ctx, "Your assistant started watching something".into(), AuditSubject { kind: "subscription".into(), id: row.id.to_string(), name: "Watching".into() }, "assistant.subscription.upsert", vec![fresh(&row)])?;
            ctx.emit(EventKind::AssistantSubscriptionSet, ctx::row_ref(&row), json!({ "subscription": row.id }));
            Ok(created(&row))
        }
    }
}

pub(crate) fn subscription_remove(ctx: &mut Ctx, a: &OnSubscription) -> R<Output> {
    subscriber(ctx)?;
    // The owner's assistant removes only a subscription it reaches, from a
    // thread that reaches anything: one that watches into a sealed
    // compartment, or what is gone, is refused as one not there.
    let row: Subscription = match &ctx.actor {
        Actor::Thread { thread } => {
            open_assistant(ctx, thread)?;
            reached::<Subscription>(ctx, a.subscription.as_str(), |ctx, s| open_target(ctx, &s.target))?
        }
        _ => ctx.need(a.subscription.as_str())?,
    };
    let before = snap(&row);
    ctx.remove(RowKind::Subscription, row.id.as_str())?;
    audit(ctx, "Your assistant stopped watching something".into(), AuditSubject { kind: "subscription".into(), id: row.id.to_string(), name: "Watching".into() }, "assistant.subscription.remove", vec![before])?;
    ctx.emit(EventKind::AssistantSubscriptionRemoved, ctx::row_ref(&row), json!({ "subscription": row.id }));
    Ok(Output::Done)
}

// ------------------------------------------------------------- recall

/// Whose a thread's sessions are, as Memory, the threads index and the
/// record's rows hold them apart ([`Owners::whose`]).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Whose {
    /// Tagged: whose its tag says (the owner's tier, or a contact's).
    Tagged(AssistantSession),
    /// A contact's, with no tag: a channel opened it, or it is a run of a
    /// routine of theirs.
    Contact { id: ContactId, line: String },
    /// The owner's own, with no tag yet (none is made before there is an
    /// owner's contact, `channel::tag_owners_thread`): his assistant
    /// thread, one he had, a helper or handoff of one outside any project,
    /// or a run of a routine of his.
    Owner,
    /// Work: a project's, a Hive's, or one outside any project.
    Work,
}

impl Whose {
    /// The owner's own, tagged or not.
    pub(crate) fn owners(&self) -> bool {
        match self {
            Whose::Owner => true,
            Whose::Tagged(tag) => tag.contact_tier == Tier::Owner,
            Whose::Contact { .. } | Whose::Work => false,
        }
    }

    /// A contact's, tagged with a tier other than the owner's or not.
    pub(crate) fn contact(&self) -> bool {
        match self {
            Whose::Contact { .. } => true,
            Whose::Tagged(tag) => tag.contact_tier != Tier::Owner,
            Whose::Owner | Whose::Work => false,
        }
    }
}

/// One step of [`Owners::whose`]: known, or its parent's.
enum Step {
    Is(Whose),
    Parent(ThreadId),
}

/// What of a thread's own row tells whose it is, as [`Owners::step`] reads
/// it: kept beside it, and changed with it.
#[derive(serde::Deserialize)]
struct ThreadTells {
    #[serde(default)]
    assistant: Option<AssistantSession>,
    origin: ThreadOrigin,
    #[serde(default)]
    project: Option<ProjectId>,
    #[serde(default)]
    follows_assistant: Option<bool>,
    #[serde(default)]
    parent: Option<ThreadParent>,
}

impl ThreadTells {
    /// The first of them [`Owners::step`] stops at, and what it says.
    fn first(&self) -> (u8, Option<&str>, Option<&str>) {
        let parent = self.parent.as_ref().map(|p| p.thread.as_str());
        match (&self.assistant, &self.origin) {
            (Some(tag), _) if tag.contact_tier == Tier::Owner => (0, None, None),
            (Some(tag), _) => (1, Some(tag.contact_id.as_str()), None),
            (None, ThreadOrigin::Channel { contact, .. }) => (1, Some(contact.as_str()), None),
            _ if self.project.is_some() => (2, None, None),
            _ if self.follows_assistant.is_some() => (3, None, None),
            (None, ThreadOrigin::Routine { routine, .. }) => (4, Some(routine.as_str()), parent),
            _ => (5, None, parent),
        }
    }
}

/// What of a routine's row tells whose its runs are ([`Owners::routine`]).
#[derive(PartialEq, serde::Deserialize)]
struct RoutineTells {
    #[serde(default)]
    assistant: Option<RoutineOwner>,
    #[serde(default)]
    proposed_in: Option<ThreadId>,
}

/// What of the workspace's row does: which thread is the owner's
/// assistant's now.
#[derive(PartialEq, serde::Deserialize)]
struct WorkspaceTells {
    #[serde(default)]
    assistant_thread: Option<ThreadId>,
}

/// Whether writing `body` as the row `key` of `kind` tells whose a thread
/// is otherwise than the row the record holds: the threads whose own row,
/// or place as the owner's assistant thread, says it otherwise (a
/// routine's: its key, which is no thread's). None: it tells the same, or
/// is of a kind that tells nothing ([`Owners::whose`]). Every way a row is
/// written goes through here (`Ctx::put`), so no command has to know that
/// what it changes is one of these.
///
/// A row that did not read before is taken to have said otherwise.
pub(crate) fn told_otherwise(conn: &rusqlite::Connection, kind: RowKind, key: &str, body: &str) -> R<Vec<String>> {
    let sql = match kind {
        RowKind::Thread => "SELECT body FROM r_thread WHERE id = ?1",
        RowKind::Routine => "SELECT body FROM r_routine WHERE id = ?1",
        RowKind::Workspace => "SELECT body FROM r_workspace WHERE id = ?1",
        _ => return Ok(Vec::new()),
    };
    use rusqlite::OptionalExtension;
    let was: Option<String> = conn.prepare_cached(sql)?.query_row([key], |row| row.get(0)).optional()?;
    let Some(was) = was else { return Ok(Vec::new()) };
    let same = match kind {
        RowKind::Thread => {
            let now: ThreadTells = serde_json::from_str(body)?;
            serde_json::from_str::<ThreadTells>(&was).is_ok_and(|was| was.first() == now.first())
        }
        RowKind::Routine => {
            let now: RoutineTells = serde_json::from_str(body)?;
            serde_json::from_str::<RoutineTells>(&was).is_ok_and(|was| was == now)
        }
        _ => {
            let now: WorkspaceTells = serde_json::from_str(body)?;
            let was = serde_json::from_str::<WorkspaceTells>(&was).ok();
            if was.as_ref() != Some(&now) {
                let threads = [was.and_then(|w| w.assistant_thread), now.assistant_thread];
                // The workspace's own key where it names neither.
                let named: Vec<String> = threads.into_iter().flatten().map(|t| t.to_string()).collect();
                return Ok(if named.is_empty() { vec![key.to_owned()] } else { named });
            }
            true
        }
    };
    Ok(if same { Vec::new() } else { vec![key.to_owned()] })
}

/// What tells whose a thread is, read once: the owner's assistant thread
/// now, and (for a scan of every thread) the threads its parents are read
/// from first. A parent (or proposing thread) the scan does not hold is
/// read as the record keeps it, removed or not ([`Owners::thread`]), and a
/// routine likewise ([`Owners::routine`]), so nothing is work for being
/// gone. Routines, the owner's contact, and whose each parent read on the
/// way up was, are read as they are first needed and kept, so a scan of
/// every thread reads each parent on a chain with no loop once however
/// deep its chain (a chain that loops keeps nothing, and is walked again).
/// A thread of work in a project is told with no read at all.
pub(crate) struct Owners<'a> {
    conn: &'a rusqlite::Connection,
    current: Option<ThreadId>,
    threads: Option<&'a std::collections::HashMap<ThreadId, Thread>>,
    routines: std::collections::HashMap<RoutineId, (Option<RoutineOwner>, Option<ThreadId>)>,
    owner: Option<Option<Contact>>,
    /// Whose each parent read on the way up is ([`Owners::whose`]): only
    /// a thread read from the record (or the scan's rows), never the row a
    /// caller passed in, which may not be the record's own. So an `Owners`
    /// asked again expects the record's own rows: a row changed in memory
    /// to sit under a thread already kept here is told what is kept for
    /// that thread, not walked again.
    parents: std::collections::HashMap<ThreadId, Whose>,
}

impl<'a> Owners<'a> {
    pub(crate) fn of(conn: &'a rusqlite::Connection) -> R<Owners<'a>> {
        let current = ctx::get::<Workspace>(conn, WORKSPACE_KEY)?.and_then(|w| w.assistant_thread);
        Ok(Owners {
            conn,
            current,
            threads: None,
            routines: std::collections::HashMap::new(),
            owner: None,
            parents: std::collections::HashMap::new(),
        })
    }

    /// For a thread the record may no longer have (`registry::any_thread`):
    /// each parent is read removed or not, so a removed thread is told
    /// whose it was by the threads it came from as they were, never taken
    /// for work because one of them is gone too. Every `Owners` reads its
    /// parents so now ([`Owners::thread`]); this one says so where a
    /// removed row is what is asked about.
    pub(crate) fn through_removed(conn: &'a rusqlite::Connection) -> R<Owners<'a>> {
        Owners::of(conn)
    }

    /// For a scan of `threads` (every live thread): a parent is read from
    /// them, and one they do not hold (removed) as the record keeps it
    /// ([`Owners::thread`]).
    pub(crate) fn scan(conn: &'a rusqlite::Connection, threads: &'a std::collections::HashMap<ThreadId, Thread>) -> R<Owners<'a>> {
        Ok(Owners { threads: Some(threads), ..Owners::of(conn)? })
    }

    /// A parent on the way up (or the thread a routine was proposed in):
    /// from the scan's rows where it is one of them, else as the record
    /// keeps it, removed or not (`registry::any_thread`). A thread removed
    /// from the middle of a chain (or the thread a routine's run was
    /// proposed in, removed since) is still whose it was, never work
    /// because it is gone; only a thread the record never had ends the
    /// chain as work.
    fn thread(&self, id: &ThreadId) -> R<Option<std::borrow::Cow<'a, Thread>>> {
        if let Some(found) = self.threads.and_then(|threads| threads.get(id)) {
            return Ok(Some(std::borrow::Cow::Borrowed(found)));
        }
        Ok(crate::reduce::registry::any_thread(self.conn, id.as_str())?.map(std::borrow::Cow::Owned))
    }

    /// A routine's owner, for an assistant routine, and the thread its
    /// proposal was accepted in: read as the record keeps it, removed or
    /// not, as a thread is ([`Owners::thread`]). So a run of the owner's
    /// assistant routine, or of a routine proposed in his own or a
    /// contact's thread, is still his or theirs once the routine is removed
    /// (`routine.remove`), never work because the routine is gone; only a
    /// routine the record never had tells nothing.
    fn routine(&mut self, id: &RoutineId) -> R<(Option<RoutineOwner>, Option<ThreadId>)> {
        if !self.routines.contains_key(id) {
            use rusqlite::OptionalExtension;
            let body: Option<String> = self
                .conn
                .prepare_cached("SELECT body FROM r_routine WHERE id = ?")?
                .query_row([id.as_str()], |row| row.get(0))
                .optional()?;
            let found = match body {
                Some(body) => {
                    let r: Routine = serde_json::from_str(&body)?;
                    (r.assistant, r.proposed_in)
                }
                None => (None, None),
            };
            self.routines.insert(id.clone(), found);
        }
        Ok(self.routines[id].clone())
    }

    /// The owner's contact, if there is one yet.
    pub(crate) fn owner(&mut self) -> R<Option<Contact>> {
        if self.owner.is_none() {
            self.owner = Some(owner_contact_on(self.conn)?);
        }
        Ok(self.owner.clone().flatten())
    }

    /// Whose a thread is. Its tag says, where it has one. Else: a contact's
    /// where a channel opened it; the owner's for his assistant thread now;
    /// work for any other thread in a project; outside any project, the
    /// owner's for an assistant thread he had (marked as following the
    /// Assistant's model, `channel::adopt_assistant_model`, which no thread
    /// of work ever is) and for a run of an assistant routine of his (a
    /// contact's routine's, theirs); a run of any other routine is whose
    /// the thread its proposal was accepted in is (`proposed_in`); else its
    /// parent's (a routine's proposing thread standing for its parent), up
    /// the whole chain however deep, where it is the owner's or a
    /// contact's; else work. A chain that comes back to a thread already
    /// on it (a loop no command makes, only a damaged record) found nothing
    /// of the owner's or a contact's anywhere on it, so it is work. Each
    /// parent read on the way up a chain with no loop is kept with whose it
    /// is, so a scan of every thread reads each one once; a loop keeps
    /// nothing.
    pub(crate) fn whose(&mut self, row: &Thread) -> R<Whose> {
        // Told by its own row: nothing kept, nothing read.
        let mut next = match self.step(row)? {
            Step::Is(whose) => return Ok(whose),
            Step::Parent(parent) => parent,
        };
        if let Some(whose) = self.parents.get(&next) {
            return Ok(whose.clone());
        }
        let mut visited = std::collections::HashSet::from([row.id.clone()]);
        let mut walked: Vec<ThreadId> = Vec::new();
        let whose = loop {
            if !visited.insert(next.clone()) {
                // Back on the chain: nothing walked is kept, since the loop
                // may be closed by `row` (not the record's own, perhaps) or
                // by a damaged chain of the record's.
                return Ok(Whose::Work);
            }
            if let Some(whose) = self.parents.get(&next) {
                break whose.clone();
            }
            let Some(parent) = self.thread(&next)? else { break Whose::Work };
            walked.push(next);
            match self.step(&parent)? {
                Step::Is(whose) => break whose,
                Step::Parent(up) => next = up,
            }
        };
        for id in walked {
            self.parents.insert(id, whose.clone());
        }
        Ok(whose)
    }

    fn step(&mut self, row: &Thread) -> R<Step> {
        if let Some(tag) = &row.assistant {
            return Ok(Step::Is(Whose::Tagged(tag.clone())));
        }
        if let ThreadOrigin::Channel { channel, contact } = &row.origin {
            return Ok(Step::Is(Whose::Contact { id: contact.clone(), line: channel.clone() }));
        }
        if self.current.as_ref() == Some(&row.id) {
            return Ok(Step::Is(Whose::Owner));
        }
        if row.project.is_some() {
            return Ok(Step::Is(Whose::Work));
        }
        if row.follows_assistant.is_some() {
            return Ok(Step::Is(Whose::Owner));
        }
        if let ThreadOrigin::Routine { routine, .. } = &row.origin {
            match self.routine(routine)? {
                (Some(RoutineOwner { contact: Some(id), line }), _) => return Ok(Step::Is(Whose::Contact { id, line: line.unwrap_or_default() })),
                (Some(RoutineOwner { contact: None, .. }), _) => return Ok(Step::Is(Whose::Owner)),
                (None, Some(proposed)) => return Ok(Step::Parent(proposed)),
                (None, None) => {}
            }
        }
        Ok(match &row.parent {
            Some(parent) => Step::Parent(parent.thread.clone()),
            None => Step::Is(Whose::Work),
        })
    }

    /// The context and tag a thread is filtered by: a contact's name (or
    /// the owner's contact) is read only for a filter that names contacts.
    fn session(&mut self, thread: &Thread, filter: &RecallFilter) -> R<(SessionContext, Option<AssistantSession>)> {
        let names = filter.contact.is_some() || !filter.exclude_contacts.is_empty();
        let untagged = |id: ContactId, name: String, tier: Tier, line: String| AssistantSession {
            session_context: SessionContext::MessageAssistant,
            contact_id: id,
            contact_name: name,
            contact_tier: tier,
            line,
            agent: false,
            stored: false,
            reads: false,
        };
        Ok(match self.whose(thread)? {
            Whose::Tagged(tag) => (SessionContext::MessageAssistant, Some(tag)),
            Whose::Contact { id, line } => {
                let name = if names { ctx::get::<Contact>(self.conn, id.as_str())?.map(|c| c.name).unwrap_or_default() } else { String::new() };
                (SessionContext::MessageAssistant, Some(untagged(id, name, Tier::ReadOnly, line)))
            }
            Whose::Owner => {
                let owner = if names { self.owner()? } else { None };
                (SessionContext::MessageAssistant, owner.map(|o| untagged(o.id, o.name, Tier::Owner, String::new())))
            }
            Whose::Work => (if thread.project.is_some() { SessionContext::Project } else { SessionContext::Direct }, None),
        })
    }

    /// Whether a thread passes a filter ([`passes`]). Held to a contact's
    /// circle (`RecallFilter::circle_of`, [`held_filter`]): a thread in a
    /// project passes only where it is that contact's own, never the
    /// owner's or another contact's (work, whoever's line it came in on).
    pub(crate) fn passes(&mut self, filter: &RecallFilter, thread: &Thread) -> R<bool> {
        if filter.is_empty() {
            return Ok(true);
        }
        if let Some(own) = &filter.circle_of {
            if !self.in_circle_view(own, thread)? {
                return Ok(false);
            }
        }
        let (context, tag) = self.session(thread, filter)?;
        Ok(filter.passes(context, tag.as_ref()))
    }

    /// Whether a contact's conversation held to its circle (`own` its
    /// contact, [`held_filter`]) may be given `thread` by whose it is, its
    /// contacts' filter told after (S2, Review 1 P1-3): its own contact's,
    /// any; the owner's, only his assistant thread or a conversation on one
    /// of his lines ([`Owners::owners_line`]), never a run of a routine, a
    /// helper or one he had; another contact's, only a conversation of
    /// theirs outside every project (never a helper or a routine's run).
    /// Work is the filter's to hold.
    pub(crate) fn in_circle_view(&mut self, own: &ContactId, thread: &Thread) -> R<bool> {
        Ok(match self.whose(thread)? {
            Whose::Tagged(tag) if tag.contact_id == *own => true,
            Whose::Contact { id, .. } if id == *own => true,
            whose if whose.owners() => self.owners_line(thread)?,
            Whose::Work => true,
            Whose::Tagged(_) | Whose::Contact { .. } | Whose::Owner => {
                thread.project.is_none() && thread.parent.is_none() && !matches!(thread.origin, ThreadOrigin::Routine { .. })
            }
        })
    }

    /// Whether `thread` is the owner's side of the hive mind a contact may
    /// share: his assistant thread now, or a conversation on one of his own
    /// lines (tagged with his tier, opened by a channel); outside every
    /// project, never a helper, a routine's run or an assistant thread he
    /// had.
    pub(crate) fn owners_line(&mut self, thread: &Thread) -> R<bool> {
        if thread.project.is_some() || thread.parent.is_some() || matches!(thread.origin, ThreadOrigin::Routine { .. }) {
            return Ok(false);
        }
        if self.current.as_ref() == Some(&thread.id) {
            return Ok(true);
        }
        Ok(matches!(thread.origin, ThreadOrigin::Channel { .. }) && thread.assistant.as_ref().is_some_and(|tag| tag.contact_tier == Tier::Owner))
    }

    /// What a contact's conversation is called and registered as, as `actor`
    /// is told it: its words made safe, by its contact as kept now (its tag
    /// where the contact is gone); the owner's own by his contact, tagged or
    /// not. None for a thread of anything else, for his own before he is a
    /// contact, and for the member, who reads every title as it is kept.
    pub(crate) fn words(&mut self, actor: &Actor, thread: &Thread) -> R<Option<ContactWords>> {
        if matches!(actor, Actor::Member { .. }) {
            return Ok(None);
        }
        Ok(match self.whose(thread)? {
            // The name on the tag may be an address they are kept under no more.
            Whose::Tagged(tag) => Some(match ctx::get::<Contact>(self.conn, tag.contact_id.as_str())? {
                Some(contact) => ContactWords::of(&contact).and_once([tag.contact_name.as_str()]),
                None => ContactWords::of_tag(&tag),
            }),
            Whose::Contact { id, .. } => Some(ctx::get::<Contact>(self.conn, id.as_str())?.map_or_else(ContactWords::unknown, |c| ContactWords::of(&c))),
            Whose::Owner => self.owner()?.map(|owner| ContactWords::of(&owner)),
            Whose::Work => None,
        })
    }

    /// Whose a thread's sessions are, for every Memory item served to
    /// `actor` ([`attribution`]): a contact by the name `actor` is told them
    /// by, as kept now ([`Contact::name_for`]).
    pub(crate) fn attribution(&mut self, actor: &Actor, thread: &Thread) -> R<Attribution> {
        match self.whose(thread)? {
            Whose::Tagged(tag) => {
                let name = ctx::get::<Contact>(self.conn, tag.contact_id.as_str())?.map_or_else(|| tag.name_for(actor), |c| c.name_for(actor));
                Ok(Attribution::assistant(ContactRef { id: tag.contact_id, name, line: tag.line }))
            }
            Whose::Contact { id, line } => {
                let name = ctx::get::<Contact>(self.conn, id.as_str())?.map(|c| c.name_for(actor)).unwrap_or_else(|| "unknown".into());
                Ok(Attribution::assistant(ContactRef { id, name, line }))
            }
            // His, before it is tagged his: by his contact once there is
            // one, else as his assistant.
            Whose::Owner => Ok(match self.owner()? {
                Some(owner) => {
                    let line = owner.addresses.first().map(|at| at.channel.clone()).unwrap_or_default();
                    Attribution::assistant(ContactRef { name: owner.name_for(actor), id: owner.id, line })
                }
                None => Attribution {
                    context: SessionContext::MessageAssistant,
                    contact: None,
                    project: None,
                    label: "[Message assistant — You]".into(),
                },
            }),
            Whose::Work => {
                let Some(project_id) = &thread.project else {
                    return Ok(Attribution::project(SessionContext::Direct, None));
                };
                let project: Option<Project> = ctx::get(self.conn, project_id.as_str())?;
                let role: Option<Role> = match &thread.role {
                    Some(role) => ctx::get(self.conn, role.as_str())?,
                    None => None,
                };
                let hive = role.as_ref().is_some_and(|r| r.project_role == Some(ProjectRole::Hive));
                Ok(Attribution::project(
                    if hive { SessionContext::Hive } else { SessionContext::Project },
                    project.map(|p| ProjectRef { id: p.id, name: p.name }),
                ))
            }
        }
    }
}

/// Whose a thread's sessions are, for every Memory item served to `actor`.
pub(crate) fn attribution(conn: &rusqlite::Connection, actor: &Actor, thread: &Thread) -> R<Attribution> {
    Owners::of(conn)?.attribution(actor, thread)
}

/// A thread's title as `actor` is told it: a contact's conversation by
/// [`Owners::words`], any other, one with no title, and every one to the
/// member as it is kept.
pub(crate) fn title_for(conn: &rusqlite::Connection, actor: &Actor, thread: &Thread) -> R<String> {
    if thread.title.trim().is_empty() {
        return Ok(thread.title.clone());
    }
    Ok(Owners::of(conn)?.words(actor, thread)?.map_or_else(|| thread.title.clone(), |words| words.title(&thread.title)))
}

/// The context and tag a thread is filtered by: the owner's own and a
/// contact's are the assistant's conversations ([`Owners::whose`]), tagged
/// or not; a thread of work is told with no read of its project or role.
pub(crate) fn passes(filter: &RecallFilter, conn: &rusqlite::Connection, thread: &Thread) -> R<bool> {
    if filter.is_empty() {
        return Ok(true);
    }
    Owners::of(conn)?.passes(filter, thread)
}

/// The project a caller's searches of memory start from: a thread's own
/// project. None for the member, the hub, a routine, a caller from outside
/// and a thread outside any project.
fn caller_project(conn: &rusqlite::Connection, actor: &Actor) -> R<Option<ProjectId>> {
    let Actor::Thread { thread } = actor else { return Ok(None) };
    Ok(ctx::get::<Thread>(conn, thread.as_str())?.and_then(|t| t.project))
}

/// Where a search of memory looks for this caller, by project: what the
/// filter names, and where it names none, the soft defaults of each
/// project's memory (`pill_proto::ProjectScope::recall`). Only ever narrows
/// what the caller may read.
pub(crate) fn recall_scope(conn: &rusqlite::Connection, actor: &Actor, filter: &RecallFilter) -> R<ProjectScope> {
    let projects = ctx::list::<Project>(conn, "1", &[])?;
    Ok(ProjectScope::recall(filter, &projects, caller_project(conn, actor)?.as_ref()))
}

/// Where a read looks by project when it is only what the filter names:
/// `threads.index`, and a thread read by name.
pub(crate) fn explicit_scope(conn: &rusqlite::Connection, filter: &RecallFilter) -> R<ProjectScope> {
    if !filter.names_projects() {
        return Ok(ProjectScope::default());
    }
    let projects = ctx::list::<Project>(conn, "1", &[])?;
    Ok(ProjectScope::explicit(filter, &projects))
}

/// A project's name, for the tag every Memory hit carries; none: the
/// thread is outside any project.
pub(crate) fn project_name(conn: &rusqlite::Connection, project: Option<&ProjectId>) -> R<Option<String>> {
    match project {
        Some(p) => Ok(ctx::get::<Project>(conn, p.as_str())?.map(|p| p.name)),
        None => Ok(None),
    }
}

/// What a thread's turn is told of its project's memory filters, when its
/// project has any (`pill_proto::memory_interests_note`). Only projects the
/// thread may see are named: none across a sealed compartment, whichever
/// side the thread is on, and none archived. A thread that straddles a
/// sealed wall sees no project's work, its own included: it is told none.
pub(crate) fn memory_note(conn: &rusqlite::Connection, thread: &ThreadId) -> R<Option<String>> {
    let Some(row) = ctx::get::<Thread>(conn, thread.as_str())? else { return Ok(None) };
    // What tells nothing without a walk first: no project, or one with no
    // filters. Then one walk of the thread's reach, read fail closed: a
    // straddler is told nothing.
    let Some(project) = row.project.clone() else { return Ok(None) };
    let Some(own) = ctx::get::<Project>(conn, project.as_str())? else { return Ok(None) };
    if own.settings.memory.interests.is_all() && !own.settings.memory.default_excluded {
        return Ok(None);
    }
    let look = crate::registry::Look(conn);
    let mine = reaching_of(&row, &look)?;
    if super::setting::straddles(&mine) {
        return Ok(None);
    }
    let sees = |at: Option<&ProjectId>| -> R<bool> { Ok(sees_thread(&mine, &Reaching::work(reach_ctx_of(at, &look)?))) };
    let mut seen = Vec::new();
    for p in ctx::list::<Project>(conn, "1", &[])? {
        if p.state != ProjectState::Archived && sees(Some(&p.id))? {
            seen.push(p);
        }
    }
    Ok(pill_proto::memory_interests_note(&own, &seen, sees(None)?))
}

/// A contact filter no session passes: no contact at all. Never a name
/// that a contact could have (`RecallFilter::passes` matches a name too).
fn nobody() -> Option<OneOrMany> {
    Some(OneOrMany::Many(Vec::new()))
}

/// The filter a caller's own memory is held to: a contact's thread reads
/// only its own contact's memories, and only where it may read memory.
pub(crate) fn held_filter(conn: &rusqlite::Connection, actor: &Actor, asked: &RecallFilter) -> R<RecallFilter> {
    held_filter_in(conn, actor, asked, true)
}

/// [`held_filter`], a contact's conversation held to its circle
/// (`circle`: what it reads, Assistant Hive Mind S2) or to its own
/// contact alone (what it may touch: every write, wake, steer, item,
/// page or attachment keeps to its own, [`holds_from`]).
fn held_filter_in(conn: &rusqlite::Connection, actor: &Actor, asked: &RecallFilter, circle: bool) -> R<RecallFilter> {
    // What people said to the assistant is read by the owner, his own
    // assistant (and what else is his own: its helpers outside any
    // project, a run of a routine of his, an assistant thread he had), and
    // each contact's own conversation (its own only). A routine's run of
    // work or a caller from outside reads none of it, nor does any other
    // thread: a project's, a Hive's, one in a sealed compartment or one
    // whose memory is off. They read their own kind of work alone.
    let Actor::Thread { thread } = actor else {
        return match actor {
            Actor::Member { .. } | Actor::Hub => Ok(asked.clone()),
            _ => not_assistant(asked),
        };
    };
    let Some(row) = ctx::get::<Thread>(conn, thread.as_str())? else { return not_assistant(asked) };
    let whose = Owners::of(conn)?.whose(&row)?;
    if whose.owners() {
        return Ok(asked.clone());
    }
    // A conversation a channel opened with no tag, or work: work alone.
    let Whose::Tagged(tag) = whose else { return not_assistant(asked) };
    // Their access as it is now, not only as the thread was last tagged.
    let reads_now = ctx::get::<Contact>(conn, tag.contact_id.as_str())?
        .filter(|c| c.tier() != Tier::Blocked)
        .is_some_and(|c| c.caps().memory_read());
    if !tag.reads || !reads_now {
        return not_allowed(format!(
            "{}'s assistant does not read past memory ({})",
            tag.name_told(),
            tag.contact_tier.label()
        ));
    }
    // Whose conversations it reads: its own contact's, and where its hive
    // mind shares, its circle's as each contact is now (`circle_of`), so a
    // contact walled off since (read only, blocked, kept private, its
    // hive mind off, kept for a sealed project) is held from the next read
    // on, with no index rebuilt. A conversation sealed in, or routed into
    // a project, reads its own contact's alone.
    let mut readable: Vec<(ContactId, String)> = vec![(tag.contact_id.clone(), tag.contact_name.clone())];
    let me = ctx::get::<Contact>(conn, tag.contact_id.as_str())?;
    let circle = match &me {
        Some(me) if circle && row.project.is_none() && open_thread_on(conn, &row)? && open_contact_on(conn, me)? => circle_of(conn, me)?,
        _ => Vec::new(),
    };
    if let Some(me) = &me {
        readable[0].1 = me.name.clone();
    }
    let shares = !circle.is_empty();
    readable.extend(circle.into_iter().map(|c| (c.id, c.name)));
    // Asking for someone it may not read finds nothing: it is never
    // answered with its own memories in place of another's, nor told
    // whether that someone is there.
    let names = |who: &str, id: &ContactId, name: &str| {
        names_contact(who, id, name) || (*id == tag.contact_id && names_contact(who, id, &tag.contact_name))
    };
    let kept: Vec<String> = match &asked.contact {
        None => readable.iter().map(|(id, _)| id.to_string()).collect(),
        Some(wanted) => readable.iter().filter(|(id, name)| wanted.list().iter().any(|w| names(w, id, name))).map(|(id, _)| id.to_string()).collect(),
    };
    let mut held = asked.clone();
    held.contact = match kept.len() {
        0 => nobody(),
        1 => Some(OneOrMany::One(kept[0].clone())),
        _ => Some(OneOrMany::Many(kept)),
    };
    held.context = Some(ContextFilter::MessageAssistant);
    held.circle_of = shares.then(|| tag.contact_id.clone());
    Ok(held)
}

/// The contacts whose conversations, memory, wiki and shared notes a
/// contact's own conversation shares one mind with beside its own
/// (Assistant Hive Mind S2), each as it is now: none where its hive mind
/// is off (read only and blocked always are); `with_owner`, the owner's
/// alone; the Trusted circle, the owner's and every other contact's (a
/// person or a group) whose own mode is the Trusted circle and who is not
/// walled off from other contacts (read only, blocked, kept private).
/// Never a contact kept for a project in a sealed compartment
/// (`open_contact_on`), nor itself. A contact kept private still reads
/// its circle: its privacy walls others off from it, not it from them.
pub(crate) fn circle_of(conn: &rusqlite::Connection, me: &Contact) -> R<Vec<Contact>> {
    let mode = me.hive_mind_mode();
    if !mode.shares() || me.tier() == Tier::Owner || !open_contact_on(conn, me)? || group_walled(conn, me)? {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for c in ctx::list::<Contact>(conn, "1", &[])? {
        if c.id == me.id {
            continue;
        }
        let shared = c.tier() == Tier::Owner || (mode == AssistantHiveMindMode::TrustedCircle && shares_circle(conn, &c)?);
        if shared && open_contact_on(conn, &c)? {
            out.push(c);
        }
    }
    out.sort_by(|a, b| a.id.as_str().cmp(b.id.as_str()));
    Ok(out)
}

/// Whether a contact other than the owner is of the Trusted circle as it
/// is now: its own mode the Trusted circle, walled off from no one (read
/// only, blocked, kept private), and, a group, none of its people walled
/// ([`group_walled`]). Its compartment is `open_contact_on`'s.
fn shares_circle(conn: &rusqlite::Connection, c: &Contact) -> R<bool> {
    Ok(c.hive_mind_mode() == AssistantHiveMindMode::TrustedCircle && !c.walled_from_contacts() && !group_walled(conn, c)?)
}

/// Whether a group is walled off from the circle, both ways (S2, Review
/// 1 P2-1): fail closed where any of its people is no contact the record
/// has (or is blocked, which resolves to none), or resolves to one other
/// than the owner that is not of the Trusted circle itself (read only,
/// kept private, its hive mind off or with the owner alone). A person is
/// never more than their own access gives them.
pub(crate) fn group_walled(conn: &rusqlite::Connection, c: &Contact) -> R<bool> {
    if !c.is_group() {
        return Ok(false);
    }
    // Each person as they resolve (one under two handles twice, Review 2
    // M-R2-1): none, blocked, walled, out of the circle, or kept for a
    // sealed project walls the group.
    for person in crate::wiki::resolve_each_group_member(conn, c)? {
        let Some(p) = person else { return Ok(true) };
        if p.tier() == Tier::Owner {
            continue;
        }
        if p.walled_from_contacts() || p.hive_mind_mode() != AssistantHiveMindMode::TrustedCircle || !open_contact_on(conn, &p)? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// What a contact's conversation reaches of the owner's curated documents
/// (`curated::CircleReach`, Assistant Hive Mind S2): one that may keep
/// shared notes (`assistant_note::caller_of`: open, its hive mind sharing,
/// never read only or blocked), outside every project, whose memory reads.
/// Its circle's contacts and the wikis it reads, each as it is now. None
/// for any other caller.
pub(crate) fn circle_reach(conn: &rusqlite::Connection, actor: &Actor) -> R<Option<crate::curated::CircleReach>> {
    let Ok(crate::assistant_note::Caller::Contact { me, mode, row, circle: theirs, .. }) = crate::assistant_note::caller_of(conn, actor) else { return Ok(None) };
    if row.project.is_some() || !me.caps().memory_read() {
        return Ok(None);
    }
    let mut circle = vec![me.id.clone()];
    let mut theirs: Vec<ContactId> = theirs.into_iter().collect();
    theirs.sort_by(|a, b| a.as_str().cmp(b.as_str()));
    circle.extend(theirs);
    let wikis = crate::wiki::contact_wikis_read(conn, actor)?;
    Ok(Some(crate::curated::CircleReach { me: Some(me.id.clone()), wikis, circle_notes: mode == AssistantHiveMindMode::TrustedCircle, circle }))
}

/// The contacts walled off from the owner's own thread's curated recall
/// (S1 review M5): each kept for a project in a sealed compartment
/// (`open_contact_on`), as `assistant_note::sees_contact` holds them.
pub(crate) fn walled_from_owner(conn: &rusqlite::Connection) -> R<Vec<ContactId>> {
    let mut out = Vec::new();
    for c in ctx::list::<Contact>(conn, "1", &[])? {
        if !open_contact_on(conn, &c)? {
            out.push(c.id);
        }
    }
    Ok(out)
}

/// The contact a thread is the conversation of (or a helper or routine's
/// run of), where it is a contact's and not the owner's own
/// ([`Owners::whose`]).
fn contact_of(owners: &mut Owners<'_>, row: &Thread) -> R<Option<ContactId>> {
    Ok(match owners.whose(row)? {
        Whose::Tagged(tag) if tag.contact_tier != Tier::Owner => Some(tag.contact_id),
        Whose::Contact { id, .. } => Some(id),
        _ => None,
    })
}

/// Whether a contact's conversation shares a live hive mind with it, read
/// as each contact is now: there, not blocked, its memory read, its hive
/// mind sharing, and neither it nor its thread sealed in or in a project.
fn shares_live(conn: &rusqlite::Connection, contact: &ContactId, row: &Thread) -> R<Option<Contact>> {
    let Some(c) = ctx::get::<Contact>(conn, contact.as_str())? else { return Ok(None) };
    if c.tier() == Tier::Blocked || !c.caps().memory_read() || !c.hive_mind_mode().shares() || row.project.is_some() || !open_thread_on(conn, row)? || !open_contact_on(conn, &c)? || group_walled(conn, &c)? {
        return Ok(None);
    }
    Ok(Some(c))
}

/// A contact's conversation whose turn another thread's question started
/// (a peer's, Assistant Hive Mind S2, Review 1 P2-3) writes nothing on a
/// channel: it answers the thread that asked (`thread_answer_peer`), never
/// the contact or their group on another's words. A turn its own contact's
/// thread started (a helper of theirs) is let through.
pub(crate) fn peer_turn_writes_nowhere(conn: &rusqlite::Connection, row: &Thread) -> R<()> {
    let Some(tag) = contact_tag(row) else { return Ok(()) };
    let Some(Actor::Thread { thread: by }) = &row.turn_by else { return Ok(()) };
    // Only a turn a peer's question started, carried on or not
    // (`Thread::peer_turn`, Review 2b P2-R2b-1): an agent-to-agent reply or
    // message from the owner's assistant binds the contact's line, and its
    // turn tells them on it.
    if *by == row.id || row.state != ThreadState::Running || !row.peer_turn {
        return Ok(());
    }
    let theirs = ctx::get::<Thread>(conn, by.as_str())?.is_some_and(|t| t.assistant.as_ref().is_some_and(|other| other.contact_id == tag.contact_id));
    if theirs {
        return Ok(());
    }
    not_allowed(format!("{}'s assistant answers another thread's question in this turn: reply with `thread_answer_peer`, nothing goes out on their line", tag.name_told()))
}

/// Each contact's circle, read once a request ([`circle_of`], Review 1 M1).
#[derive(Default)]
pub(crate) struct Circles {
    of: std::collections::HashMap<ContactId, std::collections::HashSet<ContactId>>,
}

impl Circles {
    /// Whether `other` is in `of`'s circle.
    fn has(&mut self, conn: &rusqlite::Connection, of: &Contact, other: &ContactId) -> R<bool> {
        if !self.of.contains_key(&of.id) {
            let ids = circle_of(conn, of)?.into_iter().map(|c| c.id).collect();
            self.of.insert(of.id.clone(), ids);
        }
        Ok(self.of[&of.id].contains(other))
    }
}

/// Whether `asker` may ask `row` a question as a peer (`thread.ask_peer`;
/// an answer goes back the same way, `thread.answer_peer`), one of them a
/// contact's conversation (Assistant Hive Mind S2): both top-level threads
/// of the assistant's live hive mind outside every project, neither a
/// helper, a routine's run or sealed in, each in the other's reach.
/// - The owner's side is only his assistant thread or a conversation on one
///   of his lines ([`Owners::owners_line`]), never a Hive, work or Home.
/// - A contact's conversation whose hive mind shares, as it is now
///   (`shares_live`); one asking the owner's side only where its contact's
///   agent-to-agent is on (Review 1 P1-1), as `assistant.a2a.send` is.
/// - Two contacts' conversations: each in the other's circle (neither kept
///   private, both the Trusted circle, no walled group), or the same
///   contact's.
pub(crate) fn hive_peers(conn: &rusqlite::Connection, asker: &Thread, row: &Thread) -> R<bool> {
    hive_peers_in(conn, &mut Owners::of(conn)?, &mut Circles::default(), asker, row)
}

/// [`hive_peers`], whose each thread is and each contact's circle read
/// with what was read before (an index's rows).
pub(crate) fn hive_peers_in(conn: &rusqlite::Connection, owners: &mut Owners<'_>, circles: &mut Circles, asker: &Thread, row: &Thread) -> R<bool> {
    let mut contacts: Vec<Option<Contact>> = Vec::with_capacity(2);
    for side in [asker, row] {
        if matches!(side.origin, ThreadOrigin::Routine { .. }) || side.project.is_some() || side.parent.is_some() || !open_thread_on(conn, side)? {
            return Ok(false);
        }
        match contact_of(owners, side)? {
            Some(id) => match shares_live(conn, &id, side)? {
                Some(c) => contacts.push(Some(c)),
                None => return Ok(false),
            },
            None if owners.whose(side)?.owners() && owners.owners_line(side)? => contacts.push(None),
            None => return Ok(false),
        }
    }
    match contacts.as_slice() {
        [None, None] => return Ok(false),
        // A contact asking the owner's side: as agent-to-agent is held.
        [Some(a), None] if !a.caps().a2a_enabled => return Ok(false),
        [Some(a), Some(b)] if a.id != b.id && (!circles.has(conn, a, &b.id)? || !circles.has(conn, b, &a.id)?) => return Ok(false),
        // The owner's side with a contact's: only where the contact reads
        // his side at all, his contact in its circle (none before he has
        // one: his thread is not theirs to see).
        [Some(c), None] | [None, Some(c)] => {
            let Some(owner) = owners.owner()? else { return Ok(false) };
            if !circles.has(conn, c, &owner.id)? {
                return Ok(false);
            }
        }
        _ => {}
    }
    // Neither across a sealed wall from the other.
    let look = crate::registry::Look(conn);
    let (mine, theirs) = (reaching_of(asker, &look)?, reaching_of(row, &look)?);
    Ok(sees_thread(&mine, &theirs) && sees_thread(&theirs, &mine))
}

/// Another conversation of the assistant's a turn may be told of live
/// (`[Assistant pulse]`, Assistant Hive Mind S3).
#[derive(Clone, Debug)]
pub struct HiveSibling {
    pub row: Thread,
    /// The contact it is with, as they are now; none for the owner's side
    /// (his assistant thread, or a conversation on one of his lines).
    pub contact: Option<Contact>,
    /// The line it is on, by its channel's name; empty for his assistant
    /// thread, which is on none of its own.
    pub line: String,
}

/// What an assistant thread's turn may be told of the assistant's other
/// conversations, every contact read as it is now.
#[derive(Clone, Debug)]
pub struct HiveView {
    /// The thread is the owner's side: told every contact not blocked nor
    /// kept for a sealed project, the read-only and private ones too.
    pub owners: bool,
    pub siblings: Vec<HiveSibling>,
    /// Every contact it may be told the words of, by id: for the owner's
    /// side as above; for a contact's, itself and its circle
    /// ([`circle_of`]), the owner's own contact among them.
    pub contacts: std::collections::HashMap<ContactId, Contact>,
    /// Where the owner is written to on each of his own lines
    /// ([`owners_own_addresses`]), on his contact or not.
    pub owners_own: Vec<Address>,
    /// His own lines that reach no one but him, by their channels' names:
    /// whatever address a 1:1 there is at is his, one he had before too
    /// (`channel::received` takes a new one for his as it comes).
    pub owners_alone: Vec<String>,
    /// For a contact's turn, the conversations active lately that it may be
    /// told nothing of: with a contact out of its view (read only, private,
    /// blocked, sealed in, out of its circle), or sealed in themselves; one
    /// archived since too. The owner's side is told most of them, so what
    /// his assistant answers him soon after may repeat them. Never told of,
    /// nor that they are there. Empty for the owner's side.
    pub walled: Vec<Thread>,
    /// The workspace's members, so whose words a member's are is told by
    /// their role: the owner's, or another's by name.
    pub members: std::collections::HashMap<MemberId, Member>,
}

/// What `me`'s turn may be told of the assistant's other live conversations
/// (Assistant Hive Mind S3), of those `live` says were active lately (or
/// that run a turn now), read without reading any other thread. `live` is
/// asked of every one, the running too. None, at the cost of no contact
/// read, for a thread that is told nothing: one of a project, a helper, a
/// routine's run, a hidden or archived one, Home's, one sealed in, and a
/// contact's whose hive mind is off, that is read only, blocked, kept for a
/// sealed project, a walled group or whose memory does not read
/// ([`shares_live`]).
///
/// - The owner's side ([`Owners::owners_line`]) is told his other lines and
///   every contact's own conversation but a blocked or sealed one's.
/// - A contact's conversation, exactly what it recalls ([`held_filter`]):
///   its own contact's others, the owner's side where his contact is in its
///   circle, and its circle's ([`circle_of`]). One kept private still reads
///   its circle; no one reads it.
///
/// Never a thread of a project, a helper, a routine's run, one sealed in, or
/// one archived, which is only ever counted ([`HiveView::walled`]).
pub(crate) fn hive_view(conn: &rusqlite::Connection, me: &Thread, live: &dyn Fn(&ThreadId) -> bool) -> R<Option<HiveView>> {
    let top = |row: &Thread| row.project.is_none() && row.parent.is_none() && !matches!(row.origin, ThreadOrigin::Routine { .. }) && !row.origin.is_hidden_hub();
    if !top(me) || me.state == ThreadState::Archived {
        return Ok(None);
    }
    let mut owners = Owners::of(conn)?;
    let mine = contact_of(&mut owners, me)?;
    let owners_side = mine.is_none();
    if owners_side && !(owners.whose(me)?.owners() && owners.owners_line(me)?) {
        return Ok(None);
    }
    if !open_thread_on(conn, me)? {
        return Ok(None);
    }
    let known: Vec<Contact> = match &mine {
        None => {
            let mut open = Vec::new();
            for c in ctx::list::<Contact>(conn, "1", &[])? {
                if c.tier() != Tier::Blocked && open_contact_on(conn, &c)? {
                    open.push(c);
                }
            }
            open
        }
        Some(id) => {
            let Some(own) = shares_live(conn, id, me)? else { return Ok(None) };
            let mut known = circle_of(conn, &own)?;
            known.push(own);
            known
        }
    };
    let contacts: std::collections::HashMap<ContactId, Contact> = known.into_iter().map(|c| (c.id.clone(), c)).collect();
    let told_owners = owners_side || contacts.values().any(|c| c.tier() == Tier::Owner);
    let candidates: Vec<(String, String)> = {
        // A contact's turn is asked of the archived too: putting a
        // conversation away takes back nothing the owner was told of it.
        let mut stmt = conn.prepare_cached("SELECT id, state FROM r_thread WHERE gone = 0 AND project IS NULL AND (?1 OR state != 'archived') ORDER BY id")?;
        let rows = stmt.query_map([!owners_side], |row| Ok((row.get(0)?, row.get(1)?)))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    let (mut siblings, mut walled) = (Vec::new(), Vec::new());
    for (id, state) in candidates {
        let Ok(id) = id.parse::<ThreadId>() else { continue };
        if id == me.id {
            continue;
        }
        // Asked of a running one too: when it last said something is what
        // the caller orders them by.
        let lately = live(&id);
        if !lately && state != "running" {
            continue;
        }
        let Some(row) = ctx::get::<Thread>(conn, id.as_str())? else { continue };
        if !top(&row) {
            continue;
        }
        let theirs = contact_of(&mut owners, &row)?;
        let open = open_thread_on(conn, &row)?;
        if !owners_side && theirs.as_ref().is_some_and(|theirs| !open || !contacts.contains_key(theirs)) {
            walled.push(row);
            continue;
        }
        if !open || row.state == ThreadState::Archived {
            continue;
        }
        let line = match (&row.assistant, &row.origin) {
            (_, ThreadOrigin::Channel { channel, .. }) => channel.clone(),
            (Some(tag), _) => tag.line.clone(),
            _ => String::new(),
        };
        match theirs {
            Some(theirs) => {
                if let Some(contact) = contacts.get(&theirs) {
                    siblings.push(HiveSibling { contact: Some(contact.clone()), line, row });
                }
            }
            None if told_owners && owners.whose(&row)?.owners() && owners.owners_line(&row)? => siblings.push(HiveSibling { row, contact: None, line }),
            None => {}
        }
    }
    let members = ctx::list::<Member>(conn, "1", &[])?.into_iter().map(|m| (m.id.clone(), m)).collect();
    let (owners_own, owners_alone) = owners_own_addresses(conn)?;
    Ok(Some(HiveView { owners: owners_side, siblings, contacts, owners_own, owners_alone, walled, members }))
}

/// Where a send to the member (`channel.send` to `member`) goes on each of
/// the owner's own lines: his address there, or, where none is known on a
/// line that reaches only his, the line's own. His contact may lack it: a
/// line added since (his In-app one, always) is not put on it.
///
/// Only his lines: never another member's (one that names no member is his,
/// as in `channel::senders_notice_to`). Nor an address another contact is
/// reached at on that line, which stays theirs (`channel::owner_moved`).
///
/// With them, the names of those of his lines that reach only his, where no
/// other contact has an address ([`HiveView::owners_alone`]).
fn owners_own_addresses(conn: &rusqlite::Connection) -> R<(Vec<Address>, Vec<String>)> {
    let owner = owner_member_on(conn)?;
    let others: Vec<Contact> = ctx::list::<Contact>(conn, "1", &[])?.into_iter().filter(|c| c.tier() != Tier::Owner).collect();
    let (mut own, mut alone) = (Vec::new(), Vec::new());
    for line in ctx::list::<Channel>(conn, "1", &[])? {
        if line.member.is_some() && line.member != owner {
            continue;
        }
        let self_only = match &line.plugin {
            Some(plugin) => ctx::get::<Plugin>(conn, plugin)?.is_some_and(|plugin| plugin.offers.audience == Audience::SelfOnly),
            None => false,
        };
        let theirs: Vec<&Address> = others.iter().flat_map(|c| &c.addresses).filter(|theirs| theirs.channel == line.name).collect();
        if self_only && theirs.is_empty() {
            alone.push(line.name.clone());
        }
        let at = match (line.member_address, line.own_address) {
            (Some(his), _) => his,
            (None, Some(lines_own)) if self_only => lines_own,
            _ => continue,
        };
        if theirs.iter().any(|theirs| same_handle_text(&theirs.address, &at.address)) {
            continue;
        }
        own.push(Address { channel: line.name, address: at.address, kind: Some(at.kind) });
    }
    Ok((own, alone))
}

/// The newest revision in `table`, a removed row's kept: the end of its index
/// on `rev`, so whatever was written there last moved it.
pub(crate) fn newest_rev(conn: &rusqlite::Connection, table: &str) -> R<i64> {
    Ok(conn.prepare_cached(&format!("SELECT COALESCE(MAX(rev), 0) FROM {table}"))?.query_row([], |row| row.get(0))?)
}

/// What changes with every compartment written (one sealed or opened) and
/// with which projects are in which.
pub(crate) fn walls_said(conn: &rusqlite::Connection) -> R<String> {
    let mut said = newest_rev(conn, "r_compartment")?.to_string();
    // A project's row moves for much that is no wall: only its compartment.
    let mut stmt = conn.prepare_cached("SELECT id, json_extract(body, '$.compartment') FROM r_project WHERE gone = 0 ORDER BY id")?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let (id, compartment): (String, Option<String>) = (row.get(0)?, row.get(1)?);
        if let Some(compartment) = compartment {
            said.push_str(&format!("|{id}:{compartment}"));
        }
    }
    Ok(said)
}

/// What decides whose words an assistant thread may be told, as one number
/// (Assistant Hive Mind S3): it changes with every contact written (its
/// tier, hive mind, privacy, memory, wiki, addresses, people), with which
/// thread is the owner's assistant, with which projects are in which
/// compartment and which of those are sealed, with which of the assistant's
/// conversations are outside every project (one moved into a project, sealed
/// or not, or archived, leaves the hive mind), and with whose each line is
/// (its member, their address there and its own, and whether it reaches only
/// them, by which a group's people and what was sent resolve to the owner).
/// Never with a thread's words or turns, nor with any other thread: one of
/// Home's, a helper, a routine's run. A turn prepared on another value
/// is never handed what was read for it. Zero, at the cost of one row read,
/// for a thread that is no assistant's (a project's own work; or no tag,
/// opened by no channel, not the owner's assistant): nothing of a contact's
/// is read for it.
pub(crate) fn access_print(conn: &rusqlite::Connection, row: &Thread) -> R<u64> {
    let theirs = row.assistant.is_some() || matches!(row.origin, ThreadOrigin::Channel { .. });
    if row.project.is_some() && !theirs {
        return Ok(0);
    }
    let current = ctx::get::<Workspace>(conn, WORKSPACE_KEY)?.and_then(|w| w.assistant_thread);
    if !theirs && current.as_ref() != Some(&row.id) {
        return Ok(0);
    }
    let mut said = format!("{}|{}|{}", newest_rev(conn, "r_contact")?, current.as_ref().map_or("", |id| id.as_str()), walls_said(conn)?);
    // The conversations [`hive_view`] weighs, found through the index on
    // `project, state`. A thread's own revision moves with every message, so
    // it stands for nothing here; and the index gives them by state, which a
    // turn's start moves: summed, so their order is nothing either.
    let mut stmt = conn.prepare_cached(
        "SELECT id FROM r_thread WHERE project IS NULL AND state != 'archived' \
         AND (json_extract(body, '$.assistant') IS NOT NULL OR json_extract(body, '$.origin.kind') = 'channel' OR id = ?1) \
         AND json_extract(body, '$.parent') IS NULL AND json_extract(body, '$.origin.kind') IS NOT 'routine'",
    )?;
    let mut rows = stmt.query([current.as_ref().map_or("", |id| id.as_str())])?;
    let (mut outside, mut count) = (0u64, 0u64);
    while let Some(row) = rows.next()? {
        outside = outside.wrapping_add(fnv1a64(row.get::<_, String>(0)?.as_bytes()));
        count += 1;
    }
    said.push_str(&format!("|{count}:{outside}"));
    // Each address by itself: one of the member's that is the line's own
    // too, given since, is another wall ([`owners_own_addresses`]).
    let mut stmt = conn.prepare_cached(
        "SELECT c.id, json_extract(c.body, '$.member_address'), json_extract(c.body, '$.own_address'), json_extract(c.body, '$.member'), \
         COALESCE(json_extract(p.body, '$.offers.audience') = 'self_only', 0) \
         FROM r_channel c LEFT JOIN r_plugin p ON p.id = json_extract(c.body, '$.plugin') AND p.gone = 0 WHERE c.gone = 0 ORDER BY c.id",
    )?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let text = |at: usize| row.get::<_, Option<String>>(at).map(Option::unwrap_or_default);
        said.push_str(&format!("|{}:{}:{}:{}:{}", text(0)?, text(1)?, text(2)?, text(3)?, row.get::<_, bool>(4)?));
    }
    Ok(fnv1a64(said.as_bytes()).max(1))
}

/// The threads a thread is not given when it reads the record's rows: the
/// assistant's conversations, held from it as Memory and the threads index
/// hold them ([`held_filter`], [`passes`]), whose they are told by
/// [`Owners::whose`]. A thread of work (a project's, a Hive's, one outside
/// any project) is given none of them: no contact's conversation, and
/// nothing of the owner's own, tagged his or not yet: his assistant thread,
/// an assistant thread he had (settled, replaced or moved), a helper or
/// handoff of one outside any project, a run of a routine of his. What is
/// the owner's own (his assistant, its helpers, his routine's runs) is
/// given them all; a contact's conversation only its own contact's, and
/// none when its contact reads no memory. A thread is never held from
/// itself. Every thread is read once, and whose each is told from those
/// rows: a thread of work in a project with no read at all.
pub(crate) fn held_threads(conn: &rusqlite::Connection, reader: &ThreadId) -> R<std::collections::HashSet<ThreadId>> {
    let filter = reader_filter(conn, reader)?;
    if filter.is_empty() {
        return Ok(std::collections::HashSet::new());
    }
    let threads: std::collections::HashMap<ThreadId, Thread> =
        ctx::list::<Thread>(conn, "1", &[])?.into_iter().map(|t| (t.id.clone(), t)).collect();
    held_with(conn, reader, &filter, &threads)
}

/// [`held_threads`] told from every thread already read (`threads`, as
/// `ctx::list::<Thread>` reads them all), so a caller that reads them
/// anyway reads them once.
pub(crate) fn held_threads_in(conn: &rusqlite::Connection, reader: &ThreadId, threads: &std::collections::HashMap<ThreadId, Thread>) -> R<std::collections::HashSet<ThreadId>> {
    let filter = reader_filter(conn, reader)?;
    if filter.is_empty() {
        return Ok(std::collections::HashSet::new());
    }
    held_with(conn, reader, &filter, threads)
}

fn held_with(
    conn: &rusqlite::Connection,
    reader: &ThreadId,
    filter: &RecallFilter,
    threads: &std::collections::HashMap<ThreadId, Thread>,
) -> R<std::collections::HashSet<ThreadId>> {
    let mut held = std::collections::HashSet::new();
    let mut owners = Owners::scan(conn, threads)?;
    for row in threads.values() {
        if &row.id == reader {
            continue;
        }
        if !owners.passes(filter, row)? {
            held.insert(row.id.clone());
        }
    }
    hold_routines_removed_threads(conn, threads, &mut owners, filter, Some(reader), &mut held)?;
    Ok(held)
}

/// Which of `rows` (live threads) and `removed` (threads named that are
/// not live) are among the threads held from `reader` ([`held_threads`]),
/// told for them alone as [`holds_from`] tells each: the reader's filter
/// read once, and whose each is by point reads of its parents, never a
/// scan of every thread. A removed one is held, as [`held_threads`] holds
/// it, only where a routine still there names it in passing
/// ([`hold_routines_removed_threads`]).
pub(crate) fn held_among(conn: &rusqlite::Connection, reader: &ThreadId, rows: &[Thread], removed: &[ThreadId]) -> R<std::collections::HashSet<ThreadId>> {
    let mut held = std::collections::HashSet::new();
    let filter = reader_filter(conn, reader)?;
    if filter.is_empty() {
        return Ok(held);
    }
    let mut owners = Owners::of(conn)?;
    for row in rows {
        if &row.id != reader && !owners.passes(&filter, row)? {
            held.insert(row.id.clone());
        }
    }
    if !removed.is_empty() {
        for routine in ctx::list::<Routine>(conn, "1", &[])? {
            for id in [&routine.proposed_in, &routine.last_thread].into_iter().flatten() {
                if !removed.contains(id) || id == reader || held.contains(id) {
                    continue;
                }
                let Some(gone) = crate::reduce::registry::any_thread(conn, id.as_str())? else { continue };
                if !owners.passes(&filter, &gone)? {
                    held.insert(id.clone());
                }
            }
        }
    }
    Ok(held)
}

/// The removed threads a routine still there names in passing (the thread
/// its proposal was accepted in, the one its last run went to), held from
/// a reader as they would be were they there: whose each was is told
/// through its removed row ([`Owners::thread`]). The hub hides a routine
/// whose `proposed_in` or `last_thread` it holds (`Sight::sees_routine`),
/// so one of the owner's or a contact's is hidden from work still once
/// that thread is removed. A thread is never held from itself.
fn hold_routines_removed_threads(
    conn: &rusqlite::Connection,
    threads: &std::collections::HashMap<ThreadId, Thread>,
    owners: &mut Owners<'_>,
    filter: &RecallFilter,
    reader: Option<&ThreadId>,
    held: &mut std::collections::HashSet<ThreadId>,
) -> R<()> {
    for routine in ctx::list::<Routine>(conn, "1", &[])? {
        for id in [&routine.proposed_in, &routine.last_thread].into_iter().flatten() {
            if threads.contains_key(id) || reader == Some(id) || held.contains(id) {
                continue;
            }
            let Some(gone) = crate::reduce::registry::any_thread(conn, id.as_str())? else { continue };
            if !owners.passes(filter, &gone)? {
                held.insert(id.clone());
            }
        }
    }
    Ok(())
}

/// The threads held from work of a project's or Home's that is no thread
/// of its own (a sidebar page): what [`held_threads`] holds from a thread
/// of work, the assistant's conversations and all of the owner's own,
/// worked out with no reader's row.
pub(crate) fn held_from_page_scope(conn: &rusqlite::Connection) -> R<std::collections::HashSet<ThreadId>> {
    let filter = not_assistant(&RecallFilter::default())?;
    let threads: std::collections::HashMap<ThreadId, Thread> =
        ctx::list::<Thread>(conn, "1", &[])?.into_iter().map(|t| (t.id.clone(), t)).collect();
    let mut owners = Owners::scan(conn, &threads)?;
    let mut held = std::collections::HashSet::new();
    for row in threads.values() {
        if !owners.passes(&filter, row)? {
            held.insert(row.id.clone());
        }
    }
    hold_routines_removed_threads(conn, &threads, &mut owners, &filter, None, &mut held)?;
    Ok(held)
}

/// Whether `row` is one of the threads held from `reader`
/// ([`held_threads`]), told for that one thread alone: the same filter,
/// and whose it is read by point reads of its parents, never a scan of
/// every thread. A thread is never held from itself.
/// Its parents (and a run's routine and proposing thread) are read
/// removed or not ([`Owners::thread`]), so a thread whose ancestor is gone
/// is held as it was.
pub(crate) fn holds_from(conn: &rusqlite::Connection, reader: &ThreadId, row: &Thread) -> R<bool> {
    if &row.id == reader {
        return Ok(false);
    }
    let filter = reader_filter(conn, reader)?;
    if filter.is_empty() {
        return Ok(false);
    }
    Ok(!Owners::of(conn)?.passes(&filter, row)?)
}

/// [`holds_from`] for a read alone (Memory, the threads index, a peer's
/// question): a contact's conversation that shares the assistant hive mind
/// is held from its circle's conversations no more ([`held_filter`]),
/// while every write, wake, steer, item, page or attachment keeps to
/// [`holds_from`], its own contact's alone.
pub(crate) fn holds_from_reading(conn: &rusqlite::Connection, reader: &ThreadId, row: &Thread) -> R<bool> {
    if &row.id == reader {
        return Ok(false);
    }
    holds_from_reading_with(conn, &reading_filter(conn, reader)?, row)
}

/// The filter a thread's reads are held to ([`holds_from_reading`]): its
/// circle, worked out once for every thread a read asks of (Review 2
/// M-R2-2); a contact's conversation that reads no memory, its own alone.
pub(crate) fn reading_filter(conn: &rusqlite::Connection, reader: &ThreadId) -> R<RecallFilter> {
    let actor = Actor::Thread { thread: reader.clone() };
    match held_filter_in(conn, &actor, &RecallFilter::default(), true) {
        Ok(filter) => Ok(filter),
        Err(ctx::Stop::No(_)) => Ok(RecallFilter { contact: nobody(), context: Some(ContextFilter::MessageAssistant), ..RecallFilter::default() }),
        Err(stop) => Err(stop),
    }
}

/// [`holds_from_reading`] with the reader's filter read already
/// ([`reading_filter`]). Never for the reader's own row.
pub(crate) fn holds_from_reading_with(conn: &rusqlite::Connection, filter: &RecallFilter, row: &Thread) -> R<bool> {
    if filter.is_empty() {
        return Ok(false);
    }
    Ok(!Owners::of(conn)?.passes(filter, row)?)
}

/// [`holds_from`] for a thread that may have been removed, told the same
/// way (every `Owners` reads removed rows, [`Owners::through_removed`]):
/// a removed thread the assistant held from `reader` is held still, so its
/// id never shows where a live one's would not
/// (`registry::Viewer::sees_id`).
pub(crate) fn holds_removed_from(conn: &rusqlite::Connection, reader: &ThreadId, row: &Thread) -> R<bool> {
    holds_from(conn, reader, row)
}

/// Whether a thread is a contact's: their conversation, untagged or
/// tagged with a tier other than the owner's, a helper of it or a run of
/// their routine ([`Owners::whose`]). The owner's own is not.
pub(crate) fn is_contact_owned(conn: &rusqlite::Connection, row: &Thread) -> R<bool> {
    Ok(Owners::of(conn)?.whose(row)?.contact())
}

/// Whether a thread may be let read the assistant's conversations the
/// member attaches to a message of his ([`Thread::granted_threads`]): a
/// thread of work (`Whose::Work`) outside any project, opened by no channel
/// and no routine's run, with no side of it in a sealed compartment or
/// behind a wall that cannot be known (a parent missing or too deep).
pub(crate) fn is_open_home_thread(conn: &rusqlite::Connection, row: &Thread) -> R<bool> {
    if row.project.is_some() || matches!(row.origin, ThreadOrigin::Channel { .. } | ThreadOrigin::Routine { .. }) {
        return Ok(false);
    }
    if Owners::of(conn)?.whose(row)? != Whose::Work {
        return Ok(false);
    }
    Ok(!reaching_of(row, &crate::registry::Look(conn))?.sealed())
}

/// Whether the member let `reader` read `target` by attaching it
/// ([`Thread::granted_threads`]), and `reader` may still be let read it: a
/// live open Home thread ([`is_open_home_thread`]), told again at each read.
pub(crate) fn reader_has_grant(conn: &rusqlite::Connection, reader: &ThreadId, target: &ThreadId) -> R<bool> {
    if reader == target {
        return Ok(false);
    }
    let Some(row) = ctx::get::<Thread>(conn, reader.as_str())? else { return Ok(false) };
    if !row.granted_threads.contains(target) {
        return Ok(false);
    }
    is_open_home_thread(conn, &row)
}

/// [`holds_from`] (or [`holds_removed_from`]) for a read alone: a live
/// thread the member let `reader` read ([`reader_has_grant`]) is not held
/// from it. Never for a write, a send, a steer, a wake or a change of any
/// kind, which keep [`holds_from`]; and never for what the thread owns.
/// The reader's filter is read once for every thread a read asks of
/// ([`reading_filter`]).
pub(crate) fn holds_from_for_read_with(conn: &rusqlite::Connection, reader: &ThreadId, filter: &RecallFilter, row: &Thread, removed: bool) -> R<bool> {
    if &row.id == reader || !holds_from_reading_with(conn, filter, row)? {
        return Ok(false);
    }
    if !removed && reader_has_grant(conn, reader, &row.id)? {
        return Ok(false);
    }
    Ok(true)
}

/// Whether `row` is held from a thread of work (a project's, a Hive's,
/// one outside any project): one of the assistant's conversations or the
/// owner's own, as [`holds_from`] holds it from any such reader, with no
/// reader named.
pub(crate) fn held_from_work(conn: &rusqlite::Connection, row: &Thread) -> R<bool> {
    Ok(!Owners::of(conn)?.passes(&not_assistant(&RecallFilter::default())?, row)?)
}

/// The filter a thread's reads of the record's rows are held to
/// ([`held_filter`] with nothing asked): a contact's conversation that
/// reads no memory is given no conversation but its own.
pub(crate) fn reader_filter(conn: &rusqlite::Connection, reader: &ThreadId) -> R<RecallFilter> {
    let actor = Actor::Thread { thread: reader.clone() };
    match held_filter_in(conn, &actor, &RecallFilter::default(), false) {
        Ok(filter) => Ok(filter),
        Err(ctx::Stop::No(_)) => Ok(RecallFilter { contact: nobody(), context: Some(ContextFilter::MessageAssistant), ..RecallFilter::default() }),
        Err(stop) => Err(stop),
    }
}

/// A filter for a caller that reads no assistant conversations: its own
/// kind of work only, and nothing at all when it asked for those alone.
fn not_assistant(asked: &RecallFilter) -> R<RecallFilter> {
    let mut held = asked.clone();
    if asked.context == Some(ContextFilter::MessageAssistant) || asked.contact.is_some() {
        held.contact = nobody();
    }
    held.context = Some(ContextFilter::Project);
    Ok(held)
}

/// Memory's search of what assistant sessions stored, filtered, held to
/// the lines stored in `range` and attributed.
pub(crate) fn memory_search(
    conn: &rusqlite::Connection,
    actor: &Actor,
    words: &str,
    filter: &RecallFilter,
    range: &pill_proto::reads::TimeRange,
    limit: u32,
) -> R<Vec<MemoryHit>> {
    let scope = recall_scope(conn, actor, filter)?;
    let filter = held_filter(conn, actor, filter)?;
    if filter.context == Some(ContextFilter::Project) {
        return Ok(Vec::new());
    }
    let Some(query) = crate::registry::fts_query(words) else {
        return invalid("give some words to look for");
    };
    let limit = limit.clamp(1, 100) as usize;
    // A memory line is read only by a caller that may see the conversation
    // it was stored from: the same compartment check `recall_gate` makes, so
    // a contact's conversation routed into a sealed project is never read
    // by a thread outside it.
    let mut viewer = crate::registry::Viewer::of(conn, actor)?;
    let mut stmt = conn.prepare_cached(
        "SELECT m.thread_id, m.contact_id, m.contact_name, m.contact_tier, m.line, m.agent, m.at, m.speaker, \
         snippet(assistant_memory_fts, 0, '[', ']', '…', 16) \
         FROM assistant_memory_fts JOIN assistant_memory m ON m.id = assistant_memory_fts.rowid \
         WHERE assistant_memory_fts MATCH ?1 AND (?2 IS NULL OR m.at >= ?2) AND (?3 IS NULL OR m.at < ?3) ORDER BY rank LIMIT 1000",
    )?;
    let mut rows = stmt.query(rusqlite::params![query, range.after, range.before])?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        let thread: String = row.get(0)?;
        let contact_id: String = row.get(1)?;
        let Ok(contact_id) = contact_id.parse::<ContactId>() else { continue };
        let Ok(thread) = thread.parse::<ThreadId>() else { continue };
        let tier: String = row.get(3)?;
        let tag = AssistantSession {
            session_context: SessionContext::MessageAssistant,
            contact_id: contact_id.clone(),
            contact_name: row.get(2)?,
            contact_tier: serde_json::from_value(json!(tier)).unwrap_or_default(),
            line: row.get(4)?,
            agent: row.get::<_, i64>(5)? != 0,
            stored: true,
            reads: false,
        };
        if !filter.passes(SessionContext::MessageAssistant, Some(&tag)) {
            continue;
        }
        // Tagged with its conversation's project, and looked in only where
        // the scope says.
        if !viewer.sees_id(conn, &thread)? {
            continue;
        }
        // Its row removed or not (as `sees_id` reads it): a removed
        // conversation keeps the project it was in, never passing for
        // work outside projects.
        let project = crate::reduce::registry::any_thread(conn, thread.as_str())?.and_then(|t| t.project);
        if !scope.passes(project.as_ref()) {
            continue;
        }
        let project_name = project_name(conn, project.as_ref())?;
        // The contact's name now, if it changed since.
        let name = ctx::get::<Contact>(conn, contact_id.as_str())?.map_or_else(|| tag.name_for(actor), |c| c.name_for(actor));
        let contact = ContactRef { id: contact_id, name, line: tag.line.clone() };
        let source = Attribution::assistant(contact.clone());
        let snippet: String = row.get(8)?;
        // Someone in a group the line showed no name for was kept by their
        // address: one of the others to everyone but the member.
        let speaker: String = row.get(7)?;
        let unnamed = !matches!(actor, Actor::Member { .. }) && speaker.strip_prefix(GROUP_SPEAKER).is_some_and(reads_as_address);
        out.push(MemoryHit {
            thread,
            at: row.get(6)?,
            speaker: if unnamed { "them".to_owned() } else { speaker },
            snippet: source.prefix(&snippet),
            context: SessionContext::MessageAssistant,
            contact,
            source,
            project,
            project_name,
        });
        if out.len() >= limit {
            break;
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A thread outside any project, as a scan reads it: `parent` its
    /// helper's parent, `his` an assistant thread the owner had.
    fn scanned(n: u32, parent: Option<u32>, his: bool) -> Thread {
        let mut row: Thread = serde_json::from_value(json!({
            "id": tid(n), "state": "warm", "origin": { "kind": "member", "member": "mem_01JD0000000000000000000001" },
            "rev": 0, "created_rev": 0,
        }))
        .unwrap();
        row.parent = parent.map(|p| ThreadParent { thread: tid(p), parent_as: ParentAs::Helper });
        row.follows_assistant = his.then_some(true);
        row
    }

    fn tid(n: u32) -> ThreadId {
        ThreadId::parse(&format!("thr_01JD000000000000000000{n:04}")).unwrap()
    }

    fn record() -> rusqlite::Connection {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::schema::create(&conn).unwrap();
        conn
    }

    /// The owner's own (an assistant thread he had, `1`), `deep` helpers
    /// deep under it (`2..=deep+1`), and a thread of work with as many
    /// under it (`1001..`).
    fn chains(deep: u32) -> std::collections::HashMap<ThreadId, Thread> {
        let mut rows = vec![scanned(1, None, true), scanned(1000, None, false)];
        for d in 1..=deep {
            rows.push(scanned(1 + d, Some(d), false));
            rows.push(scanned(1000 + d, Some(999 + d), false));
        }
        rows.into_iter().map(|t| (t.id.clone(), t)).collect()
    }

    /// Whose a helper is is told through its whole chain, however deep:
    /// the owner's at 16, 17, 64, 70 and 200 parents up, work under work.
    /// Past 16 it was told work (`PARENTS_MOST`), so the owner's own was
    /// given to every thread of work.
    #[test]
    fn a_helper_is_whose_its_chain_is_at_any_depth() {
        let conn = record();
        let threads = chains(200);
        for depth in [1u32, 16, 17, 64, 70, 200] {
            let mut owners = Owners::scan(&conn, &threads).unwrap();
            assert_eq!(owners.whose(&threads[&tid(1 + depth)]).unwrap(), Whose::Owner, "{depth} parents under his");
            assert_eq!(owners.parents.len(), depth as usize, "{depth} parents of his walked");
            let mut owners = Owners::scan(&conn, &threads).unwrap();
            assert_eq!(owners.whose(&threads[&tid(1000 + depth)]).unwrap(), Whose::Work, "{depth} parents under work");
            assert_eq!(owners.parents.len(), depth as usize, "{depth} work parents walked");
        }
        // A scan reads each parent once: what the deepest walked is kept,
        // and every shallower one is then told from it with no walk.
        let mut owners = Owners::scan(&conn, &threads).unwrap();
        assert_eq!(owners.whose(&threads[&tid(201)]).unwrap(), Whose::Owner);
        assert_eq!(owners.parents.len(), 200, "each parent walked kept, the row asked about not");
        assert!(!owners.parents.contains_key(&tid(201)), "the row asked about is never kept");
        for depth in 1..200 {
            assert_eq!(owners.whose(&threads[&tid(1 + depth)]).unwrap(), Whose::Owner, "{depth}");
        }
        assert_eq!(owners.parents.len(), 200, "nothing more read");
    }

    /// The owner's own is told by its own row, whatever its parent says: an
    /// assistant thread he had, and his assistant thread now, each with a
    /// parent damaged to point down into a deep chain of his helpers (a
    /// loop) or into a ring, are his at once, with no parent read.
    #[test]
    fn the_owners_own_is_told_by_its_row_whatever_its_parent_says() {
        let conn = record();
        let mut threads = chains(70);
        // His former assistant thread `1`, its parent now its own helper 70
        // deep; his assistant thread now (`500`), its parent in a ring.
        threads.get_mut(&tid(1)).unwrap().parent = Some(ThreadParent { thread: tid(71), parent_as: ParentAs::Helper });
        threads.insert(tid(500), scanned(500, Some(501), false));
        threads.insert(tid(501), scanned(501, Some(502), false));
        threads.insert(tid(502), scanned(502, Some(501), false));
        let mut owners = Owners::scan(&conn, &threads).unwrap();
        owners.current = Some(tid(500));
        for n in [1, 500] {
            assert_eq!(owners.whose(&threads[&tid(n)]).unwrap(), Whose::Owner, "{n}");
            assert!(owners.parents.is_empty(), "{n}: a parent read: {:?}", owners.parents);
        }
        // His helpers under the damaged root are still his: the walk ends
        // at the root, before its parent.
        assert_eq!(owners.whose(&threads[&tid(71)]).unwrap(), Whose::Owner);
        assert_eq!(owners.parents.len(), 70, "each parent up to the root, once");
    }

    /// A chain that comes back on itself (a loop no command makes) ends:
    /// a thread on it, or under it, is work, and no thread of the loop is
    /// kept as anything, so the owner's own and work read in the same scan
    /// are told as ever.
    #[test]
    fn a_loop_ends_as_work_and_is_never_kept() {
        let conn = record();
        let mut threads = chains(20);
        let mut add = |row: Thread| threads.insert(row.id.clone(), row);
        // A thread its own parent; two each other's; twenty in a ring; and
        // one under the ring.
        add(scanned(500, Some(500), false));
        add(scanned(501, Some(502), false));
        add(scanned(502, Some(501), false));
        for n in 0..20 {
            add(scanned(600 + n, Some(600 + (n + 1) % 20), false));
        }
        add(scanned(700, Some(605), false));
        let looped: Vec<u32> = [500, 501, 502, 700].into_iter().chain(600..620).collect();
        let mut owners = Owners::scan(&conn, &threads).unwrap();
        for n in &looped {
            assert_eq!(owners.whose(&threads[&tid(*n)]).unwrap(), Whose::Work, "{n}");
        }
        for n in &looped {
            assert!(!owners.parents.contains_key(&tid(*n)), "{n} kept from a loop");
        }
        assert_eq!(owners.whose(&threads[&tid(21)]).unwrap(), Whose::Owner, "his own, after the loops");
        assert_eq!(owners.whose(&threads[&tid(1020)]).unwrap(), Whose::Work);
    }

    /// A row a caller passes that is not the record's own (its parent
    /// changed in memory) is told by its own fields and never kept: a loop
    /// it alone closes leaves the threads it walked through untold, so the
    /// record's own rows are told as they are.
    #[test]
    fn a_row_not_the_records_own_never_poisons_what_is_kept() {
        let conn = record();
        let mut threads = chains(20);
        // 800 is the record's helper of his (`21`, 20 deep); 801 is under
        // it. Passed in with its parent changed to 801, it closes a loop.
        threads.insert(tid(800), scanned(800, Some(21), false));
        threads.insert(tid(801), scanned(801, Some(800), false));
        let mut owners = Owners::scan(&conn, &threads).unwrap();
        let moved = scanned(800, Some(801), false);
        assert_eq!(owners.whose(&moved).unwrap(), Whose::Work, "a loop through itself");
        assert!(owners.parents.is_empty(), "nothing kept from a loop: {:?}", owners.parents);
        assert_eq!(owners.whose(&threads[&tid(801)]).unwrap(), Whose::Owner, "the record's own: his");
        assert_eq!(owners.whose(&threads[&tid(800)]).unwrap(), Whose::Owner);
        assert!(!owners.parents.contains_key(&tid(801)), "a row asked about is never kept");
        // And told by its own fields, never by what is kept for its id.
        let mut tagged_work = threads[&tid(800)].clone();
        tagged_work.parent = Some(ThreadParent { thread: tid(1020), parent_as: ParentAs::Helper });
        assert_eq!(owners.whose(&tagged_work).unwrap(), Whose::Work, "its own parent, not the record's");
        // A parent gone is work, as it always was.
        let orphan = scanned(900, Some(901), false);
        assert_eq!(owners.whose(&orphan).unwrap(), Whose::Work);
    }

    fn waiting(handle: Option<(&str, &str)>) -> Preapproval {
        Preapproval {
            id: "apv_01JD0000000000000000000000".parse().unwrap(),
            line: "tg".into(),
            handle: handle.map(|(kind, address)| ChannelAddress { kind: kind.into(), address: address.into() }),
            name_hint: None,
            note: None,
            expires_at: None,
            tier: Tier::Trusted,
            caps: Capabilities::preset(Tier::Trusted).unwrap(),
            runs_at: RunsAt::Place("plc_01JD0000000000000000000000".parse().unwrap()),
            state: PreapprovalState::Waiting,
            at: 0,
            contact: None,
            rev: Revision::ZERO,
            created_rev: Revision::ZERO,
        }
    }

    /// A filter held to no contact matches none, whatever a contact is
    /// named: never by a name that once stood for nobody (`ctc_nobody`).
    #[test]
    fn a_filter_held_to_nobody_matches_no_contact_whatever_its_name() {
        let tag = |id: &str, name: &str| AssistantSession {
            session_context: SessionContext::MessageAssistant,
            contact_id: id.parse().unwrap(),
            contact_name: name.into(),
            contact_tier: Tier::Trusted,
            line: "imessage".into(),
            agent: false,
            stored: true,
            reads: true,
        };
        let held = RecallFilter { contact: nobody(), context: Some(ContextFilter::MessageAssistant), ..RecallFilter::default() };
        assert_eq!(held.contact, Some(OneOrMany::Many(Vec::new())));
        for who in [tag("ctc_01JD0000000000000000000001", "ctc_nobody"), tag("ctc_01JD0000000000000000000002", "Maya"), tag("ctc_01JD0000000000000000000003", "")] {
            assert!(!held.passes(SessionContext::MessageAssistant, Some(&who)), "{who:?}");
        }
        assert!(!held.passes(SessionContext::MessageAssistant, None));
        // What it replaced did match one so named.
        let named = RecallFilter { contact: Some(OneOrMany::One("ctc_nobody".into())), ..RecallFilter::default() };
        assert!(named.passes(SessionContext::MessageAssistant, Some(&tag("ctc_01JD0000000000000000000001", "ctc_nobody"))));
    }

    /// Whether a sender was blocked is asked only when a waiting
    /// pre-approval names the `@username` their line vouched for, and then
    /// it decides.
    #[test]
    fn a_vouched_username_asks_about_a_block_only_when_a_preapproval_names_it() {
        let never = || -> R<bool> { panic!("asked about a block with no pre-approval to take") };
        let pres = [waiting(Some(("username", "@maya_k"))), waiting(Some(("phone", "+12025550100"))), waiting(None)];
        assert!(by_username(&pres, None, never).unwrap().is_none(), "no vouched handle");
        assert!(by_username(&pres, Some("@someone_else"), never).unwrap().is_none(), "named by none");
        assert!(by_username(&pres, Some("+12025550100"), never).unwrap().is_none(), "a phone never matches as a username");
        assert!(by_username(&[], Some("@maya_k"), never).unwrap().is_none(), "nothing waiting");
        let asked = std::cell::Cell::new(0);
        let found = by_username(&pres, Some("Maya_K"), || {
            asked.set(asked.get() + 1);
            Ok(false)
        })
        .unwrap();
        assert_eq!((found.map(|p| p.handle.clone()), asked.get()), (Some(pres[0].handle.clone()), 1));
        assert!(by_username(&pres, Some("@maya_k"), || Ok(true)).unwrap().is_none(), "blocked: never theirs");
    }
}
