//! Asks, their answers, and notices.

use std::collections::{BTreeMap, BTreeSet};

use pill_proto::command::*;
use pill_proto::*;
use rusqlite::types::Value as Sql;
use serde_json::json;

use super::{created, deliverable, named, rule};
use crate::ctx::{self, conflict, invalid, no, not_allowed, Ctx, R};
use crate::{derive, hub, may};

/// An ask is checked when it is raised, so an agent cannot raise one a
/// person cannot answer. The ask comes back as the person will see it.
pub(crate) fn raise(ctx: &mut Ctx, a: &AskRaise) -> R<Output> {
    // The files it names by their paths, as the hub kept them: named as the
    // attachments they are kept as (`AskRaise::with_kept_media`).
    let a = &*a.with_kept_media();
    // The project an ask on no thread and no item is raised in
    // (`AskRaise::project`) is the hub's alone to name, as for
    // `raise_checked_in`: a project View's gated write
    // (`view_contract.prepare`), kept in that View's project so it is in
    // that project's Inbox and never shown outside its walls. Anyone else
    // naming one could place an ask in a project (a sealed one too) it may
    // not speak for. `cascade::members_view_write` relies on this: any other
    // hub ask named so, `to` a member and not `record_raised`, would never
    // be held by its project's pause or stop.
    if let Some(project) = &a.project {
        if !matches!(ctx.actor, Actor::Hub) {
            return not_allowed("an ask's project is the hub's alone to name: an ask a thread raises is placed by its thread");
        }
        if a.thread.is_some() || a.item.is_some() {
            return invalid("an ask on a thread or an item is placed by them, not by the project named");
        }
        ctx.need::<Project>(project.as_str())?;
    }
    // A proposed outcome is raised by `outcome.propose`, which checks who
    // proposes it and where.
    if a.parts.iter().any(|part| {
        matches!(
            part.spec,
            PartSpec::Change {
                of: Some(ChangeOf::Outcome { .. }),
                ..
            }
        )
    }) {
        return invalid("an outcome is proposed with `outcome.propose`");
    }
    // A whole project's setup is proposed with `project.propose`, which
    // checks every row it names as the thread may see it.
    if a.parts.iter().any(|part| matches!(part.spec, PartSpec::Change { of: Some(ChangeOf::ProjectSetup { .. }), .. })) {
        return invalid("a new project is proposed with `project.propose`");
    }
    if a.parts
        .iter()
        .any(|part| super::routine::proposes(&part.spec))
    {
        return invalid("a routine is proposed with `routine.propose`");
    }
    if a.parts.iter().any(|part| super::setting::asks(&part.spec)) {
        return invalid("a setting is changed with its own command; the record asks when it must");
    }
    if a.parts.iter().any(|part| super::memory::asks(&part.spec)) {
        return invalid("a project's memory is switched with `project.set_memory`");
    }
    // A role's change a thread wants is proposed with `role.update`, which
    // the record checks and asks of the member as a change his yes applies.
    // A role change in a plain ask would read as one and change nothing.
    if matches!(ctx.actor, Actor::Thread { .. })
        && a.parts.iter().any(|part| matches!(part.spec, PartSpec::Change { of: Some(ChangeOf::Role { .. }), .. }))
    {
        return invalid("a role's change is proposed with `role_update` (or a new role with `role_create`): the record asks the member, and the yes applies it");
    }
    // A thread raises an ask for itself, or for a thread it answers for
    // (`registry::thread_answers_for`: one it started, at any depth, or one
    // of the project it is Hive of, a Hive that writes), never for another: whose an ask is
    // says who is told of its answers and whose family it wakes, so a
    // project's thread never passes its ask off as the owner's assistant's
    // or an unrelated thread's. A thread named that is not there is refused
    // the same, so the refusal tells nothing of which threads are.
    if let (Actor::Thread { thread: caller }, Some(named)) = (&ctx.actor, &a.thread) {
        if named != caller {
            let answers = match ctx.get::<Thread>(named.as_str())? {
                Some(row) => super::registry::thread_answers_for(ctx.conn, caller, &row)?,
                None => false,
            };
            if !answers {
                // A contact's conversation is told what it does instead.
                if ctx.get::<Thread>(caller.as_str())?.map(|row| contacts_thread(ctx, &row)).transpose()?.unwrap_or(false) {
                    return contact_ask_refused(Raising::Agent);
                }
                return not_allowed("a thread raises an ask for itself, a thread it started, or (as Hive) a thread of its project; name no other thread");
            }
        }
    }
    // An agent's ask is read by a person who has not read its thread: it
    // says, in plain words, what it is about, why it asks and what each
    // answer does. Checked only here, as a thread raises one: the harness's
    // own request (raised by the hub), a member's, and the asks the record
    // raises itself (`raise_checked`) are not, and an ask already in the
    // record is never checked again.
    if matches!(ctx.actor, Actor::Thread { .. }) {
        if let Err(why) = check_context(&a.brief.context) {
            return invalid(why);
        }
    }
    // A view's ask (`Actor::Page`) is read cold as an agent's is, and says
    // which view raised it ("via view"): its own words, after that, say
    // what it is about by themselves. Held to the parts and blocks a view
    // may ask (`sidebar_page::page_ask_held`) here too, whoever let it in.
    if let Actor::Page { page, member } = &ctx.actor {
        super::sidebar_page::page_ask_held(a, member)?;
        let title = ctx.get::<SidebarPage>(page.as_str())?.map(|view| view.title).unwrap_or_default();
        let Some(words) = view_words(&title, &a.brief.context) else {
            return invalid("a view's ask says which view raised it: its `context` begins `[via view \"<title>\" v<n>] `");
        };
        if let Err(why) = check_context(words).and_then(|()| check_context(&a.brief.context)) {
            return invalid(why);
        }
        // Never one it still has open again, and never more than a few open
        // at once, for each member viewing it: a view raising asks in a
        // render or refresh loop floods nobody's Inbox, and one member's open
        // asks never hold up or collide with another's.
        let open = super::sidebar_page::open_asks_of(ctx, page, Some(member))?;
        let same = |ask: &Ask| ask.title.trim() == a.title.trim() && ask.parts.len() == a.parts.len() && ask.parts.iter().zip(&a.parts).all(|(kept, new)| kept.spec == new.spec);
        if open.iter().any(same) {
            return conflict("this view has the same ask open already: wait for its answer");
        }
        if open.len() >= SIDEBAR_PAGE_OPEN_ASKS_MOST {
            return conflict(format!("a view keeps at most {SIDEBAR_PAGE_OPEN_ASKS_MOST} asks open at once for each member: wait for one to be answered or withdrawn"));
        }
    }
    // A payment provider's request on a spend part (Stripe Link's spend
    // request: its id, approval page, status, step-up, account and card) is
    // the hub's alone to name, from what the provider printed: an ask naming
    // it is settled by the provider's own status (`hub.ask_spend_status`), so
    // one a thread, a view or a member named could be answered yes by a
    // request nobody asked them about.
    let provider = a.parts.iter().any(|part| part.spec.names_spend_provider());
    if provider && !matches!(ctx.actor, Actor::Hub) {
        return not_allowed(format!(
            "a spend part's payment provider fields ({}) are the hub's alone: raise a spend ask without them, or make the request with `integration_exec` and the hub raises its ask",
            SPEND_PROVIDER_FIELDS.iter().map(|f| format!("`{f}`")).collect::<Vec<_>>().join(", ")
        ));
    }
    if provider && a.thread.is_none() {
        return invalid("a payment provider's spend ask is raised on the thread that made the request");
    }
    // Asked about once: a second ask could be answered yes where the first
    // was held or denied. Weighed as a new ask comes in alone: those kept
    // from before this was refused read, and are answered, as they were.
    if provider {
        for request in a.parts.iter().filter_map(|part| spend_request_of(&part.spec)) {
            if let Some(kept) = of_spend_request(ctx.conn, request)?.first() {
                return conflict(format!("the payment provider's request {request} is asked about already, in {}", kept.id));
            }
        }
    }
    // What the record stamps on a yes (an outward action's id) and what
    // the hub keeps of a lease (its vault's lock, the lease it minted) are
    // never a thread's, a view's or a member's to name: an ask naming them
    // could show a vault unlocked, or a lease live, that nobody unlocked.
    if !matches!(ctx.actor, Actor::Hub) {
        if let Some(field) = a.parts.iter().find_map(|part| part.spec.names_hub_only()) {
            return not_allowed(format!("`{field}` is the hub's alone: raise the part without it"));
        }
    }
    // The harness's own request reaches the record only this way: the hub
    // raising an ask for the thread whose harness asked. Every ask the
    // record raises itself, and every ask a thread raises, is pill's; so is
    // the hub's ask for a payment provider's request, which the thread is
    // told the answer to as any ask of pill's, and which nobody rewrites.
    let (from, raising) = match &ctx.actor {
        Actor::Hub if provider => (AskFrom::Pill, Raising::Gate),
        Actor::Hub if a.thread.is_some() => (AskFrom::Harness, Raising::Harness),
        Actor::Thread { .. } => (AskFrom::Pill, Raising::Agent),
        _ => (AskFrom::Pill, Raising::Gate),
    };
    raise_as(ctx, a, from, raising, provider, a.project.clone())
}

/// The payment provider's request a spend part names.
fn spend_request_of(spec: &PartSpec) -> Option<&str> {
    match spec {
        PartSpec::Spend { spend_request_id, .. } => spend_request_id.as_deref(),
        _ => None,
    }
}

/// The hub's asks ([`Ask::provider_spend`]) for a payment provider's
/// `request`, the first raised first: open and answered ones, on whichever
/// thread, never one withdrawn. The id is looked for in each row's words
/// first (it holds nothing JSON would escape, `SpendLink::id_ok`), so no
/// other ask is read whole; no request has an empty one, which every row
/// would hold.
pub(crate) fn of_spend_request(conn: &rusqlite::Connection, request: &str) -> R<Vec<Ask>> {
    if request.is_empty() {
        return Ok(Vec::new());
    }
    let mut asks = ctx::list::<Ask>(conn, "state != 'withdrawn' AND instr(body, ?) > 0", &[Sql::Text(request.to_owned())])?;
    asks.retain(|ask| ask.provider_spend() && ask.parts.iter().any(|part| spend_request_of(&part.spec) == Some(request)));
    asks.sort_by(|a, b| (a.raised.at, a.id.as_str()).cmp(&(b.raised.at, b.id.as_str())));
    Ok(asks)
}

/// The hub's asks ([`Ask::provider_spend`]) for any payment provider's
/// request, open and answered ones, the first raised first: never one
/// withdrawn. The field is looked for in each row's words first, so no other
/// ask is read whole. One that cannot be read is said in the log and left out,
/// in the way of no other.
pub(crate) fn of_spend_requests(conn: &rusqlite::Connection) -> R<Vec<Ask>> {
    let mut asks = ctx::list_readable::<Ask>(conn, "state != 'withdrawn' AND instr(body, '\"spend_request_id\"') > 0", &[])?;
    asks.retain(Ask::provider_spend);
    asks.sort_by(|a, b| (a.raised.at, a.id.as_str()).cmp(&(b.raised.at, b.id.as_str())));
    Ok(asks)
}

/// An outward draft, a pre-flight or a lease as it is kept when raised:
/// its words trimmed at their ends, its integration ids lowercase (so a
/// vault is one vault whatever its case), a lease's host canonical and its
/// vault locked with nothing lent; every Deliverable it names one the
/// asking thread sees, and every profile it names one that is there, of
/// the integration it names. A lease is always a thread's: it lends to the
/// thread that asked alone. Whether that thread may use the profile is
/// checked where it is used (the integration's run, `resolve_access_for_thread`).
fn typed_part_raised(ctx: &Ctx, spec: &PartSpec, thread: Option<&ThreadId>) -> R<PartSpec> {
    let mut spec = spec.clone();
    let lower = |id: &mut Option<String>| {
        if let Some(id) = id.as_mut() {
            *id = id.trim().to_ascii_lowercase();
        }
    };
    let trim_all = |list: &mut Vec<String>| list.iter_mut().for_each(|r| *r = r.trim().to_owned());
    match &mut spec {
        PartSpec::OutwardDraft { to, cc, subject, body, integration_id, profile_id, attachments, .. } => {
            trim_all(to);
            trim_all(cc);
            *subject = subject.trim().to_owned();
            *body = body.trim().to_owned();
            lower(integration_id);
            profile_named(ctx, profile_id.as_ref(), integration_id.as_deref())?;
            for deliverable in attachments.iter().filter_map(|a| a.deliverable.as_ref()) {
                deliverable_seen(ctx, deliverable)?;
            }
        }
        PartSpec::PreflightApproval { integration_id, profile_id, deliverables, .. } => {
            lower(integration_id);
            profile_named(ctx, profile_id.as_ref(), integration_id.as_deref())?;
            for pinned in deliverables.iter() {
                deliverable_seen(ctx, &pinned.deliverable)?;
                // A pinned revision is one of the Deliverable it pins, never
                // another's shown under its name.
                if let Some(revision) = &pinned.revision {
                    revision_paired(ctx, &pinned.deliverable, revision)?;
                }
            }
        }
        PartSpec::SecretLease { vault_integration, target_host, target_integration, vault_profile_id, vault_state, lease_status, .. } => {
            if thread.is_none() {
                return invalid("a secret's lease is lent to the thread that asks for it: raise it on a thread");
            }
            *vault_integration = vault_integration.trim().to_ascii_lowercase();
            lower(target_integration);
            if let Some(host) = target_host_checked(target_host) {
                *target_host = host;
            }
            profile_named(ctx, vault_profile_id.as_ref(), Some(vault_integration.as_str()))?;
            vault_state.get_or_insert(VaultLockState::Locked);
            lease_status.get_or_insert(SecretLeaseStatus::Pending);
        }
        PartSpec::VaultUnlock { secret, reason, target, .. } => {
            if thread.is_none() {
                return invalid("a vault item is unlocked for the thread that asks for it: raise it on a thread");
            }
            *secret = secret.trim().to_owned();
            *reason = reason.trim().to_owned();
            *target = target.take().map(|t| t.trim().to_owned()).filter(|t| !t.is_empty());
        }
        PartSpec::CardSave { card, vendor, purpose, billing_terms } => {
            if thread.is_none() {
                return invalid("a card is saved on file by the thread that asks for it: raise it on a thread");
            }
            *card = card.trim().to_owned();
            *vendor = vendor.trim().to_owned();
            *purpose = purpose.trim().to_owned();
            *billing_terms = billing_terms.take().map(|t| t.trim().to_owned()).filter(|t| !t.is_empty());
        }
        _ => {}
    }
    Ok(spec)
}

/// A profile a part names: one the record keeps, of the integration the
/// part names (when it names one).
fn profile_named(ctx: &Ctx, profile: Option<&IntegrationProfileId>, integration: Option<&str>) -> R<()> {
    let Some(profile) = profile else { return Ok(()) };
    let row: IntegrationProfileRow = ctx.need(profile.as_str())?;
    if integration.is_some_and(|named| !row.integration_id.eq_ignore_ascii_case(named)) {
        return invalid(format!("the profile {profile} is not one of `{}`", integration.unwrap_or_default()));
    }
    Ok(())
}

/// An ask that lends a secret is addressed to the owner alone, or to no
/// one: only the owner unlocks, locks or revokes a lease
/// (`integration.secret_lease_{unlock,lock,revoke}`), so another member
/// could neither lend nor end it.
fn lease_addressee_ok<'a>(to: &Member, mut specs: impl Iterator<Item = &'a PartSpec>) -> R<()> {
    let (mut unlocks, mut saves) = (false, false);
    let lends = specs.any(|spec| {
        unlocks |= matches!(spec, PartSpec::VaultUnlock { .. });
        saves |= matches!(spec, PartSpec::CardSave { .. });
        matches!(spec, PartSpec::SecretLease { .. } | PartSpec::VaultUnlock { .. } | PartSpec::CardSave { .. })
    });
    if lends && saves && (to.role != MemberRole::Owner || to.revoked) {
        return invalid(format!("a vaulted card is the owner's to save on file: address it to the owner, or leave `to` out (not {})", to.name));
    }
    if lends && unlocks && (to.role != MemberRole::Owner || to.revoked) {
        return invalid(format!("the vault is the owner's to unlock: address it to the owner, or leave `to` out (not {})", to.name));
    }
    if lends && (to.role != MemberRole::Owner || to.revoked) {
        return invalid(format!("a secret's lease is the owner's to lend: address it to the owner, or leave `to` out (not {})", to.name));
    }
    Ok(())
}

/// A revision a part pins: one of the Deliverable it names. Another's, or
/// none at all, is refused, naming both.
fn revision_paired(ctx: &Ctx, deliverable: &DeliverableId, revision: &DeliverableRevisionId) -> R<()> {
    match super::deliverable::revision_of(ctx.conn, deliverable, revision) {
        Ok(_) => Ok(()),
        Err(crate::ctx::Stop::No(Rejected::NotFound { .. })) => invalid(format!("the revision {revision} is not one of the Deliverable {deliverable}: pin one of its own revisions, or leave `revision` out for its head")),
        Err(other) => Err(other),
    }
}

/// A Deliverable a thread's part names: one it sees (a member sees every
/// one); one it may not see reads as not there.
fn deliverable_seen(ctx: &Ctx, deliverable: &DeliverableId) -> R<()> {
    if matches!(ctx.actor, Actor::Thread { .. }) {
        super::deliverable::visible_to(ctx.conn, &ctx.actor, deliverable)?;
    }
    Ok(())
}

/// A view's own words in its ask's `context`, after the line that says
/// which view raised it (`[via view "<title>" v<n>] `); none without it.
pub(crate) fn view_words<'a>(title: &str, context: &'a str) -> Option<&'a str> {
    let rest = context.strip_prefix(&format!("[via view \"{title}\" v"))?;
    let digits = rest.chars().take_while(char::is_ascii_digit).count();
    if digits == 0 {
        return None;
    }
    rest[digits..].strip_prefix("] ")
}

/// A view raises an ask (`ask.raise`) and does nothing else with asks:
/// answering, taking back, changing, combining, editing, splitting,
/// passing on or withdrawing one is the member's, or an agent's.
fn not_a_views(ctx: &Ctx, command: &str) -> R<()> {
    if matches!(ctx.actor, Actor::Page { .. }) {
        return not_allowed(format!("a view raises an ask and nothing else: `{command}` is the member's, or an agent's"));
    }
    Ok(())
}

/// How an ask is raised: by a thread with pill's ask, by the record for a
/// gate (or a command that checks its own), or as the harness's request.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Raising {
    Agent,
    Gate,
    Harness,
}

/// An ask the record raises itself, or one checked by the command that
/// raises it: pill's.
pub(crate) fn raise_checked(ctx: &mut Ctx, a: &AskRaise) -> R<Output> {
    raise_as(ctx, a, AskFrom::Pill, Raising::Gate, true, None)
}

/// [`raise_checked`], in `project`: an ask the record raises on no thread
/// and no item about a project's own work (a routine of it held too long,
/// `wait::held_too_long`). Kept there (`derive::ask_place`), it is that
/// project's, seen only where its work is, never the workspace's that
/// every open thread and open `ask.raised` routine sees.
///
/// Only the hub names a project so (`hub.run_held`, and the record's own
/// reactions run as the hub): a thread acting would be the ask's thread
/// (`raise_as`), and one that straddles a sealed wall would pair a project
/// it may not speak for with its own (`derive::ask_place`); a view, a
/// routine's run or the member has no such ask to raise. Anything else is
/// refused before a row is written.
pub(crate) fn raise_checked_in(ctx: &mut Ctx, a: &AskRaise, project: Option<ProjectId>) -> R<Output> {
    if project.is_some() && (a.thread.is_some() || a.item.is_some()) {
        return invalid("an ask on a thread or an item is placed by them, not by the project named");
    }
    if project.is_some() && !matches!(ctx.actor, Actor::Hub) {
        return invalid("an ask a thread raises is placed by its thread, not by the project named: only the hub names one");
    }
    raise_as(ctx, a, AskFrom::Pill, Raising::Gate, true, project)
}

/// `record`: the record raises it itself, for a gate or a command that
/// checks its own (`raise_checked`), and marks it so no asker rewrites it.
/// `in_project`: the project an ask on no thread and no item is in
/// ([`raise_checked_in`]); none for every other.
fn raise_as(ctx: &mut Ctx, a: &AskRaise, from: AskFrom, raising: Raising, record: bool, in_project: Option<ProjectId>) -> R<Output> {
    named(&a.title, "an ask's title")?;
    if a.parts.is_empty() {
        return invalid("an ask has at least one part");
    }
    let refusals = check_parts(&a.parts);
    if !refusals.is_empty() {
        return no(Rejected::AskRefused { parts: refusals });
    }
    connect_once(ctx, &a.parts)?;
    let item: Option<Item> = match &a.item {
        Some(item) => Some(ctx.need(item.as_str())?),
        None => None,
    };
    let thread = match (&a.thread, &ctx.actor) {
        (Some(thread), _) => Some(thread.clone()),
        (None, Actor::Thread { thread }) => Some(thread.clone()),
        (None, _) => None,
    };
    // A project named for the ask (`raise_checked_in`) is only ever paired
    // with no thread: the ask's place is its thread's otherwise.
    if in_project.is_some() && thread.is_some() {
        return invalid("an ask on a thread is placed by its thread, not by the project named");
    }
    // A contact's conversation raising one for another thread is refused
    // the same.
    if let Actor::Thread { thread: asker } = &ctx.actor {
        if thread.as_ref() != Some(asker) {
            if let Some(row) = ctx.get::<Thread>(asker.as_str())? {
                if contacts_thread(ctx, &row)? {
                    return contact_ask_refused(raising);
                }
            }
        }
    }
    // The turn it is raised in, when the thread raises it (or the hub for
    // the thread's harness) while a turn runs. A member's ask for a thread
    // belongs to no turn.
    let mut turn = None;
    if let Some(thread) = &thread {
        let row: Thread = ctx.need(thread.as_str())?;
        // A contact's conversation (or a helper of one) never raises an
        // ask, nor does the record or its harness for it: nothing of it
        // reaches the owner's Needs you or wakes his assistant with an
        // ask. Only the member himself raises one on it.
        if !matches!(ctx.actor, Actor::Member { .. }) && contacts_thread(ctx, &row)? {
            return contact_ask_refused(raising);
        }
        let by_thread = match &ctx.actor {
            Actor::Thread { thread: asker } => asker == thread,
            Actor::Hub => true,
            _ => false,
        };
        if by_thread && row.state == ThreadState::Running {
            turn = row.turn;
        }
    }
    // A thread raises a channel draft only if its role drafts outward, and
    // an outward draft (for the member to approve) unless it only reads.
    // Nor is an outward draft raised for a thread that only reads: the
    // thread an ask is for is the one that sends it.
    if let Actor::Thread { thread: asker } = &ctx.actor {
        if a.parts.iter().any(|part| matches!(part.spec, PartSpec::Draft { .. })) {
            may::draft_outward(ctx, asker)?;
        }
        if a.parts.iter().any(|part| matches!(part.spec, PartSpec::OutwardDraft { .. })) {
            may::draft_for_inbox(ctx, asker)?;
            if let Some(sender) = thread.as_ref().filter(|sender| *sender != asker) {
                may::draft_for_inbox(ctx, sender)?;
            }
        }
    }
    if let Some(member) = &a.to {
        let row: Member = ctx.need(member.as_str())?;
        lease_addressee_ok(&row, a.parts.iter().map(|p| &p.spec))?;
    }
    // A thread in a project asks its project's Hive, in a hidden check-in
    // (`hive_above`), unless it is Hive itself, which asks the member. What
    // is the member's alone goes straight to the member, and Hive is never
    // told of it. That covers a draft that goes outside, a spend, and an
    // ask for a gate the member set to `ask`. An ask for a gate handed to
    // Hive or a role is Hive's. A thread whose project's Hive does not see
    // its work, across a sealed wall, asks the member.
    //
    // An ask about an item of another project is that project's: its gates
    // judge it and its Hive takes it, as for any action across projects.
    //
    // A thread whose role only reads runs in the member's own folder, not a
    // worktree of its own, as does one started to edit that folder itself
    // (`worktree: false`), so leave to act there (a command, a file change
    // its harness asks to make) is the member's too, never Hive's.
    //
    // An ask the thread addresses to a member (`to`) is that member's: it
    // reaches their Needs you and only they answer it.
    //
    // An ask that is the member's, for any of these reasons, is never told
    // to Hive. Hive could not answer it (`answer_part` refuses), so no
    // hidden check-in is opened or woken for it. `via` names the live Hive
    // thread the asker was started under (`hive_passed`), found without
    // telling or waking it, or nothing: a worker the hub dispatched, with
    // no Hive thread above it, has no `via`.
    //
    // So what routes to the member is: `to`, a part only the member answers
    // (a draft, a spend, a secret, computer use to set up, a setting, a
    // scope), the ask's own gate when the
    // member decides it, or any of several (`ask_gates`; the gate of the item being worked on is
    // never read here, so a plain question about a gated item stays
    // Hive's), or leave to act in a folder that is not the thread's
    // own (`in_given_folder`). Everything else is Hive's.
    //
    // A job a thread under Hive asks to start is Hive's too, while its
    // project's Hive may decide it (`setting::asks_member`), and only if
    // the Hive it would reach does. That Hive must be its own project's,
    // checked before any Hive thread is told (`hive_takes_job`). Otherwise
    // the job is the member's, as every other setting is.
    let mut member_only = false;
    for part in &a.parts {
        member_only = member_only
            // A secret is pasted by the member alone (B28): Hive could only
            // answer it in words, so it goes to the member, as a spend does.
            // So is computer use, turned on and granted on the machine by
            // the member alone.
            // So are an outward draft, a pre-flight and a secret's lease
            // (NI-P3): what goes outside, signs, pays or lends a secret.
            || part.spec.members_alone()
            // A whole new project is the member's to make, never Hive's.
            || matches!(part.spec, PartSpec::Change { of: Some(ChangeOf::ProjectSetup { .. }), .. })
            || super::setting::asks_member(ctx, &part.spec, thread.as_ref())?
            || super::scope::asks_member(ctx, part);
    }
    let jobs: Vec<&JobStart> = a
        .parts
        .iter()
        .filter_map(|part| match &part.spec {
            PartSpec::Change { of: Some(ChangeOf::Setting { command }), .. } => match &**command {
                Command::JobStart(job) => Some(job),
                _ => None,
            },
            _ => None,
        })
        .collect();
    let asks_job = !jobs.is_empty();
    // A job asked that touches a machine (a command on one, a sandbox's
    // that sends a folder from it or brings files back): never a Hive's in
    // an Isolated VM to decide (`hive_takes_job`).
    let asks_on_machine = jobs.iter().any(|job| job.sandbox.as_ref().is_none_or(JobSandbox::on_machine));
    let ask_gates = gates_asked(a)?;
    let gated_in = if ask_gates.is_empty() { None } else { gate_project(ctx, item.as_ref(), thread.as_ref(), in_project.as_ref())? };
    let member_only = member_only
        || ask_gates.iter().any(|gate| gate_asks_member(Some(gate.as_str()), gated_in.as_ref()))
        || (a.parts.iter().any(|part| matches!(part.spec, PartSpec::Approve { .. }))
            && match &thread {
                Some(thread) => in_given_folder(ctx, thread)?,
                None => false,
            });
    let members = member_only || a.to.is_some();
    let across = match (&thread, item.as_ref().and_then(|i| i.project.as_ref())) {
        (Some(thread), Some(target)) => {
            let own = ctx.get::<Thread>(thread.as_str())?.and_then(|t| t.project);
            (own.as_ref() != Some(target)).then(|| target.clone())
        }
        _ => None,
    };
    for gate in &ask_gates {
        let known = match &gated_in {
            Some(project) => project.settings.gates.iter().any(|g| &g.name == gate),
            None => BUILT_IN_GATES.contains(&gate.as_str()),
        };
        // A remote command's key is a gate the record raises its own asks
        // under (`setting::by_thread`), never one a thread names; nor is a
        // send's, whatever a project's gates say. Nor is either ever one of
        // several, the record's own asks included: what each allows is
        // judged by that key alone.
        if super::remote::reserved_gate(gate) && (!record || ask_gates.len() > 1) {
            return invalid(format!("`{gate}` is a gate Pill keeps for its own asks: name one of the project's gates"));
        }
        let known = known || (record && item.is_none() && super::remote::is_key(gate));
        if !known {
            return invalid(match &gated_in {
                Some(_) => format!("`{gate}` is not one of the project's gates"),
                None => format!(
                    "this ask has no project context, so its gate is one of the built-in ones ({}), not `{gate}`: to use a project's gate, pass an `item` of that project, or raise the ask from a thread in it",
                    super::item::built_in_gates()
                ),
            });
        }
    }
    // Nor does an approval part name such a key as its action: `always` on
    // it would make a standing approval under a gate Pill keeps for its
    // own asks (a remote command's, a send's).
    if !record {
        reserved_actions_refused(a.parts.iter().map(|p| &p.spec))?;
    }
    let mut parts: Vec<Part> = Vec::with_capacity(a.parts.len());
    for (index, part) in a.parts.iter().enumerate() {
        let id = part.id.clone().unwrap_or_else(|| format!("p{}", index + 1));
        if id.trim().is_empty() || parts.iter().any(|p| p.id == id) {
            return invalid(format!(
                "part ids differ from each other; `{id}` is used twice or empty"
            ));
        }
        if let Some(thing) = part.on.as_ref().and_then(|on| on.thing.as_ref()) {
            super::item::need_thing_reached(ctx, thing)?;
        }
        if let PartSpec::Draft {
            then: Some(then), ..
        } = &part.spec
        {
            ctx.need::<Item>(then.as_str())?;
        }
        // Computer use on the machine named, or the asking thread's own:
        // kept with the machine it resolved, so whoever reads the ask, and
        // the report that answers it, knows which.
        let spec = match &part.spec {
            PartSpec::ComputerUse { node, what, permissions } => PartSpec::ComputerUse {
                node: Some(super::cua::asked_machine(ctx, node.as_ref(), thread.as_ref())?),
                what: what.trim().to_owned(),
                permissions: super::cua::asked_permissions(permissions),
            },
            // A lease starts with its vault locked and nothing lent: the
            // member unlocks it in Inbox (`integration.secret_lease_unlock`)
            // before his yes can lend it. The hub may say otherwise.
            spec if spec.members_own_acting() => typed_part_raised(ctx, &part.spec, thread.as_ref())?,
            spec => spec.clone(),
        };
        parts.push(Part {
            id,
            spec,
            required: part.required,
            recommended: part.recommended.clone(),
            on: part.on.clone(),
            answer: None,
            asked_again: None,
            blocks: part.blocks.clone(),
            when: part.when.clone(),
            updated_rev: Revision::ZERO,
            edited_by_member: false,
            edited_rev: None,
        });
    }
    if !parts.iter().any(|p| p.required) {
        return invalid("an ask has at least one required part, or it could never be answered");
    }
    // When each part is asked: conditions on other parts of the ask, with no
    // cycle, and a required part asked before anything is answered.
    check_branches(&parts)?;
    // An ask for a gate its item carries can lift it: it has a part that
    // acts, and each one must be answered. The gate waits for a yes on every
    // one asked (`hub::ask_satisfies_gate`), so with none, or with one that
    // may be skipped, the ask could be answered and the item stay gated.
    if let Some(gate) = item.as_ref().and_then(|item| ask_gates.iter().find(|gate| item.gate.contains(gate))) {
        let acting: Vec<&Part> = parts.iter().filter(|p| p.spec.acts()).collect();
        // Those that may be skipped, each named by its id and kind.
        let optional: Vec<String> = acting.iter().filter(|p| !p.required).map(|p| format!("part `{}` (`{}`)", p.id, p.spec.kind().as_str())).collect();
        if acting.is_empty() || !optional.is_empty() {
            let found = if optional.is_empty() { String::new() } else { format!(" (optional here: {})", optional.join(", ")) };
            return invalid(format!(
                "an ask for an item's `{gate}` gate needs at least one required approval or other part that acts (`approve`, `draft`, `spend`, `outward_draft`, `preflight_approval`, `secret_lease`, `vault_unlock` or `card_save`), and no optional ones{found}: the gate lifts only once each one asked is answered yes, never on a choice or words alone (make every such part required, alongside a choice or `when` its proceed option is chosen, or omit `gate` for a plain question)"
            ));
        }
    }
    // What it gives to read: a brief within its bounds, and pages that are
    // there.
    if let Err(why) = a.brief.check() {
        return invalid(why);
    }
    // A page it brings, or asks about, is one there that the raiser sees
    // (`seen_page`).
    for part in &a.parts {
        if let PartSpec::Page { page: Some(page) } = &part.spec {
            seen_page(ctx, page)?;
        }
    }
    // What it shows to be reviewed: within its bounds, each kind as it
    // should be, and any page it shows (a comparison's too) one there that
    // the raiser sees.
    let placed: Vec<(&[ReviewBlock], Vec<&[ReviewBlock]>)> = a.parts.iter().map(|p| (p.blocks.as_slice(), option_blocks(&p.spec))).collect();
    let checked = if record { check_record_ask_blocks(&a.blocks, &placed) } else { check_ask_blocks(&a.blocks, &placed) };
    if let Err(why) = checked {
        return invalid(why);
    }
    for (blocks, options) in std::iter::once((a.blocks.as_slice(), Vec::new())).chain(placed.iter().cloned()) {
        for block in blocks.iter().chain(options.iter().flat_map(|o| o.iter())) {
            for page in block.pages() {
                seen_page(ctx, page)?;
            }
        }
    }
    // What it brings: each as its kind should be (`Attachment::check`), and a
    // page one there that the raiser sees.
    for attachment in &a.attachments {
        if let Err(why) = attachment.check() {
            return invalid(why);
        }
        if let Attachment::Page { page, .. } = attachment {
            seen_page(ctx, page)?;
        }
    }
    // Raised on a routine's run's doing (invariant 9): the caller's, or for
    // the hub's own ask (a harness's request), its thread's. A job a yes to
    // it starts later stays that run's (`Job::from_routine`).
    let mut from_routine = super::routine::routine_mark(ctx, &ctx.actor.clone())?;
    if from_routine.is_none() && ctx.actor.is_hub() {
        if let Some(thread) = &thread {
            from_routine = super::routine::thread_mark(ctx, thread)?;
        }
    }
    let id = ctx.new_id(RowKind::Ask, &a.id)?;
    // Kept one way however it was sent: one gate in `gate` alone, as every
    // ask was before; several all in `gates`, the strictest in `gate` too.
    let (gate, gates) = (ask_gates.first().cloned(), if ask_gates.len() > 1 { ask_gates } else { Vec::new() });
    let mut ask = Ask {
        retention_sources: super::retention::sources(&a.retention_sources)?,
        id,
        item: a.item.clone(),
        thread,
        to: a.to.clone(),
        // Routed below, once it is known to be no retry.
        for_hive: None,
        for_hive_sandbox: None,
        via: None,
        title: a.title.clone(),
        attachments: a.attachments.clone(),
        blocking: a.blocking,
        gate,
        gates,
        state: AskState::Open,
        parts,
        together: a.together,
        raised: ctx.stamp(),
        withdrawn: None,
        held: None,
        surfaced_at: None,
        surfaced_rev: None,
        proved: Vec::new(),
        turn,
        project: in_project,
        behind: 0,
        own_rev: None,
        pinned_deliverables_count: 0,
        pins_rev: Revision::ZERO,
        rev: Revision::ZERO,
        created_rev: Revision::ZERO,
        brief: a.brief.clone(),
        merged: Vec::new(),
        combined: None,
        // Only the hub raises an ask as the harness's own request (`asks::raise_of`): a
        // thread or a member raising one, whatever it says, raises pill's.
        from,
        // Never asked on a channel: an agent tells the owner there itself.
        on_channel: None,
        channel_prompt: None,
        blocks: a.blocks.clone(),
        updates: Vec::new(),
        retired_parts: Vec::new(),
        record_raised: record,
        always_scope: None,
        from_routine,
    };
    (ask.project, ask.behind) = derive::ask_place(ctx.conn, &ask)?;
    // A secret asked for from where it may be, with the reach it may have.
    secret_parts_allowed(ctx, &ask, ask.parts.iter().map(|p| &p.spec))?;
    ask.always_scope = derive::ask_always_scope(ctx.conn, &ask)?;
    // The deliverables it brings, held to the one rule `deliverable.pin`
    // holds them to, and read before any Hive is told of it and before
    // anything is written: one that may not be pinned refuses the ask
    // whole. Its row says how many from its first write, so nobody is ever
    // shown it without its files (`deliverable::write_pin`, below).
    let pinned = if a.deliverables.is_empty() {
        Vec::new()
    } else {
        let who = deliverable::who(ctx.conn, &ctx.actor)?;
        let pinned = deliverable::resolve_pins(ctx, &who, &ask.project, &a.deliverables)?;
        ask.pinned_deliverables_count = deliverable::pins_count(&pinned);
        ask.pins_rev = ctx.rev;
        pinned
    };
    // Raised while its project is paused or stopped: held at once, as the
    // pause held the asks before it, so it asks nobody until it resumes.
    // Settled before a merge, so a held draft never rides an unheld ask past
    // the pause, nor an unheld draft vanishes into a held one.
    let held_by = super::cascade::held_on_raise(ctx, &ask)?;
    if held_by.is_some() {
        ask.held = Some(ctx.now);
    }
    // A thread's blind retry of the ask it just raised (its call timed out
    // while the record kept it): the ask it raised comes back, and nothing
    // is written, told or woken again.
    if a.id.is_none() && matches!(ctx.actor, Actor::Thread { .. }) && raising == Raising::Agent && !record {
        // Where it would go now, read without telling any Hive.
        let routed = match &ask.thread {
            Some(thread) if members || (asks_job && !hive_takes_job(ctx, thread, across.as_ref(), asks_on_machine)?) => {
                Routed::Member { via: hive_passed(ctx, thread, across.as_ref().and(item.as_ref()))? }
            }
            Some(thread) => Routed::Hive { found: hive_found(ctx, thread, across.as_ref(), item.as_ref())? },
            None => Routed::Hive { found: false },
        };
        if let Some(kept) = thread_retry_of(ctx, &ask, &pinned, &routed)? {
            return Ok(Output::Raised { ask: Box::new(kept) });
        }
    }
    // A standing approval that covers it answers it as it is raised, before
    // any Hive is told: raised and withdrawn in this one step, so it reaches
    // nobody's Inbox and wakes nobody, and its raiser reads here that it is
    // withdrawn by the rule.
    if let Some(rule) = hub::rule_answering_raised(ctx, &ask)? {
        ctx.put(&mut ask)?;
        emit_raised(ctx, &ask);
        // It keeps the files it was raised with, as its row counts them.
        if !pinned.is_empty() {
            deliverable::write_pin(ctx, PinSubject::Ask { ask: ask.id.clone() }, ask.project.clone(), pinned)?;
        }
        hub::withdraw_raised_by_rule(ctx, &mut ask, rule)?;
        return Ok(Output::Raised { ask: Box::new(ctx.need(ask.id.as_str())?) });
    }
    // Who it goes to, once it is known to be no retry: a Hive thread found
    // here is told of it at once (`hive_above`, `hive_of_other_project`).
    // Invariant: an ask that is not Hive's (`for_hive` is `None`) never
    // tells a Hive of it. No `hive.told` is emitted for it, and no hidden
    // check-in is opened or woken. Whether it is Hive's is settled before
    // any Hive thread is told: only then is one found (`hive_above`,
    // `hive_of_other_project`), and the thread found is the one it is for.
    let (for_hive, via) = match (&ask.thread, &ctx.actor) {
        // The member's (`to`, or a part only the member answers): Hive is
        // not told, so `via` is only looked up. It names the live Hive
        // thread the asker was started under, if there is one.
        (Some(thread), Actor::Thread { .. } | Actor::Hub) if members => {
            let other_project = across.as_ref().and(item.as_ref());
            (None, hive_passed(ctx, thread, other_project)?)
        }
        // A job that no Hive the ask would reach may decide is the
        // member's, and Hive is not told of it either. An example is a job
        // asked about another project's item: that project's Hive never
        // starts a job for a thread outside it (`setting::hive_may_start`).
        (Some(thread), Actor::Thread { .. } | Actor::Hub) if asks_job && !hive_takes_job(ctx, thread, across.as_ref(), asks_on_machine)? => {
            let other_project = across.as_ref().and(item.as_ref());
            (None, hive_passed(ctx, thread, other_project)?)
        }
        (Some(thread), Actor::Thread { .. } | Actor::Hub) => {
            let head = match (&across, &item) {
                (Some(target), Some(item)) => hive_of_other_project(ctx, target, thread, item)?,
                _ => hive_above(ctx, thread, item.as_ref(), &ask.id, &jobs)?,
            };
            match head {
                // `hive_takes_job` checked this before any thread was told.
                // The check-in told is its project's Hive and holds that
                // project's Hive role, so it decides the job too. This arm
                // is a safety net only: it never leaves a job with a Hive
                // whose yes could not start it. Reaching it means the two
                // checks drifted apart, and a Hive was told of an ask that
                // is not its own, so it fails loudly in tests.
                Some(head) if asks_job && !super::setting::hive_decides(ctx, &head)? => {
                    debug_assert!(false, "hive_takes_job let a job ask reach Hive thread {head}, which may not decide it: the pre-check and `setting::hive_decides` drifted apart");
                    (None, Some(head))
                }
                Some(head) => (Some(head), None),
                None => (None, None),
            }
        }
        _ => (None, None),
    };
    // Computer use is set up on the machine by the member alone: never an
    // ask Hive answers (routed to the member above, `member_only`).
    if for_hive.is_some() && a.parts.iter().any(|part| matches!(part.spec, PartSpec::ComputerUse { .. })) {
        return invalid("computer use is set up by the member, in Inbox: never an ask for Hive");
    }
    (ask.for_hive, ask.via) = (for_hive, via);
    // A job asked of Hive that brings files back into the workspace of the
    // cloud sandbox its thread's turn runs in: that sandbox is kept with the
    // ask, so Hive's yes still holds once the turn has ended
    // (`setting::hive_may_start`).
    if ask.for_hive.is_some() {
        for part in &a.parts {
            if let PartSpec::Change { of: Some(ChangeOf::Setting { command }), .. } = &part.spec {
                if let Command::JobStart(job) = &**command {
                    if let Some(found) = super::setting::hive_sandbox_of(ctx, job)? {
                        ask.for_hive_sandbox = Some(found);
                        break;
                    }
                }
            }
        }
    }
    // Drafts to the same person close together are one `To send` ask.
    if a.id.is_none() && ask.held.is_none() {
        if let Some(into) = merge_target(ctx, &ask)? {
            // Told as a new ask would be, from where the draft came.
            let from = ask.thread.clone();
            let merged = merge_into(ctx, into, ask)?;
            if let Output::Raised { ask } = &merged {
                tell_assistant_of_ask(ctx, ask, from.as_ref())?;
            }
            return Ok(merged);
        }
    }
    // Raised straight to the member: in their Inbox from now on.
    let raised = ask.raised.at;
    mark_surfaced(&mut ask, raised, ctx.rev);
    ctx.put(&mut ask)?;
    emit_raised(ctx, &ask);
    // In the same step, so whoever hears of the ask finds its files there.
    if !pinned.is_empty() {
        deliverable::write_pin(ctx, PinSubject::Ask { ask: ask.id.clone() }, ask.project.clone(), pinned)?;
    }
    if let Some(project) = held_by {
        ctx.emit(EventKind::AskHeld, ctx::row_ref(&ask), json!({ "project": project }));
    }
    tell_assistant_of_ask(ctx, &ask, ask.thread.as_ref())?;
    Ok(Output::Raised { ask: Box::new(ask) })
}

/// Says an ask was raised.
fn emit_raised(ctx: &mut Ctx, ask: &Ask) {
    let kinds: Vec<&str> = ask.parts.iter().map(|p| p.spec.kind().as_str()).collect();
    ctx.emit(
        EventKind::AskRaised,
        ctx::row_ref(ask),
        json!({ "item": ask.item, "to": ask.to, "for_hive": ask.for_hive, "via": ask.via, "blocking": ask.blocking, "parts": kinds }),
    );
}

/// An open ask that has just reached the member's Inbox (raised, passed
/// on by Hive or the hub, released from a hold, merged into, or opened
/// again): `surfaced_at` moves to `now`, which Inbox orders it by, and
/// `surfaced_rev` to `rev`, which Inbox's seen mark reads it new by. Not
/// while it is still Hive's (`for_hive`) or held: it reaches nobody then.
pub(crate) fn mark_surfaced(ask: &mut Ask, now: Millis, rev: Revision) {
    if ask.for_hive.is_none() && ask.held.is_none() {
        ask.surfaced_at = Some(now);
        ask.surfaced_rev = Some(rev);
    }
}

/// How long after a thread raises an ask the very same ask raised again by
/// it is taken for a retry of the first (`thread_retry_of`).
const THREAD_RETRY_DEDUP_WINDOW_MS: Millis = 120_000;

/// The open ask `ask` repeats, when the calling thread raised the very
/// same one within `THREAD_RETRY_DEDUP_WINDOW_MS` and nothing has touched
/// it since: a blind retry after its call timed out while the record kept
/// it. Either an ask of its own (raised by it, never answered in any part,
/// never updated, no draft merged into it), or, for a `To send` draft,
/// the parts its draft was merged as into another's ask, still unanswered.
/// The same ask pins the same deliverables (`pinned`, what `ask` brings, at
/// the same revisions): one showing other files, or none, is another ask.
/// Read through the asks of its project (`ASK_PROJECT_STATE_REV`), never
/// every ask.
///
/// Asked before `ask` is routed: routing tells Hive at once
/// (`hive_above`), so a retry would wake it again. Where it would go now
/// (`routed`, read without telling any Hive) is compared with where the
/// kept one went, so one routed the other way since (a gate moved between
/// the member and Hive) is no retry of it.
fn thread_retry_of(ctx: &Ctx, ask: &Ask, pinned: &[DeliverableRefBlock], routed: &Routed) -> R<Option<Ask>> {
    let Actor::Thread { thread: caller } = &ctx.actor else { return Ok(None) };
    let mut open: Vec<Ask> = match &ask.project {
        Some(project) => ctx.list::<Ask>("state = 'open' AND json_extract(body, '$.project') = ?", &[Sql::Text(project.as_str().to_owned())])?,
        None => ctx.list::<Ask>("state = 'open' AND json_extract(body, '$.project') IS NULL", &[])?,
    };
    // The newest first, the same way each time.
    open.sort_by(|a, b| (b.raised.at, b.id.as_str()).cmp(&(a.raised.at, a.id.as_str())));
    let recent = |at: Millis| at <= ctx.now && ctx.now - at <= THREAD_RETRY_DEDUP_WINDOW_MS;
    let same_part = |kept: &Part, new: &Part| {
        kept.spec == new.spec && kept.required == new.required && kept.recommended == new.recommended && kept.on == new.on && kept.blocks == new.blocks && kept.when == new.when
    };
    let untouched = |kept: &Ask| kept.updates.is_empty() && kept.parts.iter().all(|p| p.answer.is_none());
    // Gone the same way: the member's through the same Hive thread (or
    // none), or Hive's when a Hive is found for it now (and no one's when
    // none is). A merged draft's ask went through its first draft's Hive,
    // so of it only that it is the member's is asked (`whole: false`).
    let routed_alike = |kept: &Ask, whole: bool| match routed {
        Routed::Member { via } => kept.for_hive.is_none() && (!whole || &kept.via == via),
        Routed::Hive { found } => kept.via.is_none() && kept.for_hive.is_some() == *found,
    };
    for kept in open {
        if !untouched(&kept) || !routed_alike(&kept, kept.merged.is_empty()) {
            continue;
        }
        if kept.merged.is_empty() {
            let same = kept.raised.by == ctx.actor
                && recent(kept.raised.at)
                && kept.from == ask.from
                && !kept.record_raised
                && kept.thread == ask.thread
                && kept.item == ask.item
                && kept.to == ask.to
                && kept.blocking == ask.blocking
                && kept.gate == ask.gate
                && kept.gates == ask.gates
                && kept.together == ask.together
                && kept.project == ask.project
                // Held by a pause now as it was then: a held ask is never
                // the retry of one asking now, nor the other way round.
                && kept.held.is_some() == ask.held.is_some()
                && kept.title.trim() == ask.title.trim()
                && kept.attachments == ask.attachments
                && kept.blocks == ask.blocks
                && kept.brief == ask.brief
                // Tainted by the same integrations' data as it was then: a
                // tainted retry never comes back as an untainted ask, so
                // never drops what a retention purge takes.
                && kept.retention_sources == ask.retention_sources
                && kept.parts.len() == ask.parts.len()
                && kept.parts.iter().zip(&ask.parts).all(|(k, n)| k.id == n.id && same_part(k, n));
            if same && pins_on(ctx, &kept.id)? == pinned {
                return Ok(Some(kept));
            }
            continue;
        }
        // A `To send` draft merged into another's ask: its parts there, one
        // merge's worth (`merge_into` stamps each with the merge's time and
        // renumbers it), in order.
        // A held draft is never merged (`raise`), so never found merged. Nor
        // is one for a gate, on either side (`merge_target`): the same words
        // raised again for a gate are an ask of their own, whose yes lifts
        // it, never the merged one, which is for none.
        let mergeable = |x: &Ask| x.to_send() && !x.has_gate() && !x.blocking && x.for_hive.is_none() && x.held.is_none() && x.blocks.is_empty() && x.parts.iter().all(|p| p.when.is_none());
        // Nor is one bringing deliverables (`merge_target`). The ask it
        // merged into may have been pinned since: still where it went.
        if !mergeable(ask)
            || !pinned.is_empty()
            || !mergeable(&kept)
            || ask.thread.as_ref() != Some(caller)
            || kept.to != ask.to
            || kept.project != ask.project
            // The ask it merged into holds every integration whose data
            // tainted the draft (`merge_into` merges them): else the
            // retry's taint would be dropped with it.
            || !ask.retention_sources.iter().all(|s| kept.retention_sources.contains(s))
        {
            continue;
        }
        if merged_again(&kept, ask, &recent, &same_part) {
            return Ok(Some(kept));
        }
    }
    Ok(None)
}

/// Where an ask would go, read before it is routed, without telling any
/// Hive: to the member, through the Hive thread `via` (if any), as
/// `hive_passed` finds it; or to Hive, `found` when a Hive thread would be
/// found (and told) for it.
enum Routed {
    Member { via: Option<ThreadId> },
    Hive { found: bool },
}

/// Whether `hive_above` (or, about another project's item,
/// `hive_of_other_project`) would find a Hive thread for `thread`'s ask,
/// read with nothing told: the same checks they make before they tell one.
fn hive_found(ctx: &Ctx, thread: &ThreadId, across: Option<&ProjectId>, item: Option<&Item>) -> R<bool> {
    let row: Thread = ctx.need(thread.as_str())?;
    if let (Some(target), Some(_)) = (across, item) {
        return hive_sees(ctx, target, &row);
    }
    let Some(project) = row.project.clone() else {
        return Ok(top_seeing(ctx, &row)?.is_some());
    };
    let project_row: Project = ctx.need(project.as_str())?;
    if may::hive(ctx, &project_row, &row)? {
        return Ok(false);
    }
    hive_sees(ctx, &project, &row)
}

/// Whether `kept`'s merged drafts hold `ask`'s draft once already: one
/// whole merge (every entry of one time, thread, item and context, side by
/// side), raised recently, whose parts are `ask`'s in order.
fn merged_again(kept: &Ask, ask: &Ask, recent: &impl Fn(Millis) -> bool, same_part: &impl Fn(&Part, &Part) -> bool) -> bool {
    let k = ask.parts.len();
    let ours = |m: &MergedDraft| m.thread == ask.thread && m.item == ask.item && m.context == ask.brief.context;
    let mut start = 0;
    while start < kept.merged.len() {
        // One merge: the entries side by side with its time and its draft.
        let first = &kept.merged[start];
        let mut end = start + 1;
        while end < kept.merged.len() && kept.merged[end].at == first.at && kept.merged[end].thread == first.thread && kept.merged[end].item == first.item && kept.merged[end].context == first.context {
            end += 1;
        }
        let group = &kept.merged[start..end];
        if group.len() == k
            && recent(first.at)
            && group.iter().all(ours)
            && group.iter().zip(&ask.parts).all(|(entry, new)| kept.parts.iter().find(|p| p.id == entry.part).is_some_and(|p| same_part(p, new)))
        {
            return true;
        }
        start = end;
    }
    false
}

/// Whether a thread is a contact's: their own conversation (tagged, or
/// one a channel opened), a helper of one, or a run of their routine
/// (`assistant::Owners::whose`).
fn contacts_thread(ctx: &Ctx, row: &Thread) -> R<bool> {
    if row.contact_conversation() {
        return Ok(true);
    }
    let whose = super::assistant::Owners::of(ctx.conn)?.whose(row)?;
    Ok(!whose.owners() && !matches!(whose, super::assistant::Whose::Work))
}

/// The refusal of an ask from a contact's conversation, saying how to ask
/// instead: nothing of it reaches the owner. A harness's is the hub's to
/// tell it no (`CONTACT_LEAVE_REFUSED`).
fn contact_ask_refused(raising: Raising) -> R<Output> {
    let how = "ask them with `channel_send`, or ask the owner's agent with `assistant_a2a_send`";
    match raising {
        Raising::Agent => not_allowed(format!("this is a contact's conversation: `ask_raise` reaches nobody from here, and nothing of it goes to the owner's Inbox. Instead, {how}")),
        Raising::Gate => not_allowed(format!(
            "a contact's conversation never confirms the owner's settings, sends, access or routines, and nothing of it goes to the owner's Inbox. Instead, {how}"
        )),
        Raising::Harness => not_allowed(format!("{CONTACT_LEAVE_REFUSED}: it is told no, and nothing goes to the owner. Instead, {how}")),
    }
}

/// The owner's assistant thread to tell of what `thread` raised or posted,
/// when it is the assistant's family (Scope 1B): outside any project, the
/// owner's own (`assistant::Owners::whose`: a helper of the assistant, a run
/// of an assistant routine, an earlier assistant thread, the assistant
/// thread itself), never a contact's. None when there is no live assistant
/// thread, or it is the caller itself (it has what it did in its tool's
/// answer), or the member did it.
fn assistant_family(ctx: &Ctx, thread: Option<&ThreadId>) -> R<Option<(ThreadId, Thread)>> {
    let Some(thread) = thread else { return Ok(None) };
    if matches!(ctx.actor, Actor::Member { .. }) {
        return Ok(None);
    }
    let Some(assistant) = super::assistant::live_assistant_thread(ctx)? else { return Ok(None) };
    if ctx.actor.thread() == Some(&assistant) {
        return Ok(None);
    }
    let Some(row) = ctx.get::<Thread>(thread.as_str())? else { return Ok(None) };
    if row.project.is_some() || row.contact_conversation() {
        return Ok(None);
    }
    if !super::assistant::Owners::of(ctx.conn)?.whose(&row)?.owners() {
        return Ok(None);
    }
    Ok(Some((assistant, row)))
}

/// Where something came from, for the owner's assistant thread: the thread
/// by its title and id, and the routine it is a run of.
fn origin_said(ctx: &Ctx, row: &Thread, assistant: &ThreadId) -> R<String> {
    if &row.id == assistant {
        return Ok("your own thread".to_owned());
    }
    let title = if row.title.trim().is_empty() { "untitled".to_owned() } else { super::assistant::title_for(ctx.conn, &Actor::Hub, row)?.trim().to_owned() };
    let mut said = format!("thread \u{201c}{title}\u{201d} ({})", row.id);
    if let ThreadOrigin::Routine { routine, .. } = &row.origin {
        match ctx.get::<Routine>(routine.as_str())? {
            Some(found) => said.push_str(&format!(", a run of routine \u{201c}{}\u{201d} ({routine})", found.name.trim())),
            None => said.push_str(&format!(", a run of routine {routine}")),
        }
    }
    Ok(said)
}

/// At most `most` characters of `text` on one line, cut with `…`.
fn short(text: &str, most: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= most {
        return line;
    }
    let mut cut: String = line.chars().take(most.saturating_sub(1)).collect();
    cut.push('\u{2026}');
    cut
}

/// The most characters a part is said in ([`part_said`]).
const PART_SAID_MOST: usize = 160;
/// The most of them which change of a bundle it is takes, its name for it.
const CHANGE_WHICH_MOST: usize = 100;
/// The most of them what a change is now takes, where both do not fit.
const CHANGE_WAS_MOST: usize = 50;

/// A change in a few words: which of a bundle it is (`which`, empty for one
/// asked alone), what is now, then what would be, each cut by itself, so a
/// long one now never takes the place of what is asked.
fn change_said(which: &str, before: &str, after: &str) -> String {
    let which = match short(which, CHANGE_WHICH_MOST) {
        which if which.is_empty() => which,
        which => format!("{which}: "),
    };
    let room = PART_SAID_MOST - which.chars().count() - " \u{2192} ".chars().count();
    let after = short(after, room);
    let before = short(before, room.saturating_sub(after.chars().count()).max(CHANGE_WAS_MOST.min(room / 3)));
    let after = short(&after, room - before.chars().count());
    format!("{which}{before} \u{2192} {after}")
}

/// A part in a few words: what it asks, as its kind and its own words. One
/// of a bundle of settings leads with which change it is and where ("Change
/// the role gate-auditor in Books: model"), so the same change to roles of
/// one name in several projects is never the same line twice.
fn part_said(part: &Part) -> String {
    let spec = &part.spec;
    let joined = |bits: &[&str]| bits.iter().map(|b| b.trim()).filter(|b| !b.is_empty()).collect::<Vec<_>>().join(" \u{2014} ");
    let said = match spec {
        PartSpec::Approve { action, does, .. } => joined(&[does.as_str(), action.as_str()]),
        // It may quote a command to run: no link's key nor address's user
        // part, cut before it is kept short.
        PartSpec::Change { before, after, .. } => {
            let which = super::setting::bundled_what(&part.blocks).unwrap_or_default();
            let [which, before, after] = [&which, before, after].map(|text| pill_proto::link_tokens::redact(text));
            change_said(&which, &before, &after)
        }
        PartSpec::Draft { recipient, text, .. } => format!("to {}: {}", recipient.trim(), text.trim()),
        PartSpec::SignOff { what, .. } => what.clone(),
        PartSpec::Spend { vendor, item, amount, currency, how_often, .. } => {
            let cost = amount.map(|minor| format!("{} {}", pill_proto::currency::minor_decimal(minor, currency), currency.trim())).unwrap_or_default();
            joined(&[item.as_str(), vendor.as_str(), cost.as_str(), how_often.as_str()])
        }
        PartSpec::Choice { question, options, .. } => {
            let labels: Vec<&str> = options.iter().map(|o| o.label.trim()).collect();
            format!("{} [{}]", question.trim(), labels.join(" / "))
        }
        PartSpec::Pick { question, from, .. } => format!("{} [{}]", question.trim(), from.join(" / ")),
        PartSpec::Text { question, .. } => question.clone(),
        PartSpec::Model { question, suggested, .. } => match suggested {
            Some(model) => format!("{} [{}]", question.trim(), model.model.trim()),
            None => question.clone(),
        },
        PartSpec::Private { what } => what.clone(),
        // Its name and what it is for: never a value, which is in no row.
        PartSpec::Secret { name, what, .. } => format!("{} ({})", what.trim(), name.trim()),
        PartSpec::Page { page } => page.as_ref().map(|page| page.to_string()).unwrap_or_default(),
        PartSpec::Connect { .. } => String::new(),
        PartSpec::ComputerUse { what, permissions, .. } if permissions.is_empty() => what.clone(),
        PartSpec::ComputerUse { what, permissions, .. } => format!("{} [{}]", what.trim(), permissions.join(" / ")),
        PartSpec::OutwardDraft { to, subject, channel, .. } => format!("{} to {}: {}", channel.as_str(), to.join(", "), subject.trim()),
        PartSpec::PreflightApproval { action, target, .. } => joined(&[action.as_str(), target.as_str()]),
        // The entry and where it goes: never a value, which is in no row.
        PartSpec::SecretLease { item_name, target_host, ttl_secs, .. } => format!("{} for {} ({}s)", item_name.trim(), target_host.trim(), ttl_secs),
        PartSpec::VaultUnlock { secret, reason, .. } => joined(&[secret.as_str(), reason.as_str()]),
        PartSpec::CardSave { card, vendor, purpose, billing_terms } => {
            joined(&[&format!("{} on file with {}", card.trim(), vendor.trim()), purpose, billing_terms.as_deref().unwrap_or_default()])
        }
        PartSpec::File { question, accept, several } => {
            let how = if *several { "one or more files" } else { "one file" };
            if accept.is_empty() {
                format!("{} ({how})", question.trim())
            } else {
                format!("{} ({how}) [{}]", question.trim(), accept.join(" / "))
            }
        }
    };
    let said = short(&said, PART_SAID_MOST);
    if said.is_empty() {
        spec.kind().as_str().to_owned()
    } else {
        format!("{}: {said}", spec.kind().as_str())
    }
}

/// An ask raised in the owner's assistant family (Scope 1B) from `from`
/// (its asking thread, or the thread a draft merged into it came from),
/// unheld and in no project, told to his assistant thread: it decides whether to answer
/// or withdraw it for him, or tell him about it itself. Never one the
/// assistant thread raised itself (its tool answered it), never its own
/// harness's (the owner answers that in the app while its turn waits), and
/// never one raised to another thread as Hive. A harness's ask on a helper
/// or a routine's run is told.
fn tell_assistant_of_ask(ctx: &mut Ctx, ask: &Ask, from: Option<&ThreadId>) -> R<()> {
    tell_assistant(ctx, ask, from, None)
}

/// An ask raised outside any project to the thread at the top of its
/// asker's starters (`first`, as Hive is in a project) that is the
/// member's now (Scope 1B): passed on by that thread (`ask.escalate`), or
/// left to the member when that thread was archived or removed
/// ([`reroute_for_hive`]). The record moved it, so whose it is is the
/// asker's as kept on the ask (`ask.thread`), never a caller's word, even
/// when the thread acting is not the asker. The assistant thread is told
/// as of a new ask, with what [`assistant_family`] skips skipped alike:
/// the member's own act, the assistant's own, a contact's conversation.
fn tell_assistant_of_passed_ask(ctx: &mut Ctx, ask: &Ask, first: &ThreadId) -> R<()> {
    tell_assistant(ctx, ask, ask.thread.as_ref(), Some(first))
}

/// [`tell_assistant_of_ask`], and of one passed on to the owner from the
/// thread it was raised to first (`passed`).
fn tell_assistant(ctx: &mut Ctx, ask: &Ask, from: Option<&ThreadId>, passed: Option<&ThreadId>) -> R<()> {
    if ask.held.is_some() || ask.project.is_some() || ask.state != AskState::Open {
        return Ok(());
    }
    // Whose it is is never taken from what a caller says (`ask.thread`):
    // the hub's (a harness's ask, a routine's), the record's own, a
    // thread's raised for itself, or one the record passed on (`passed`).
    let trusted = passed.is_some() || ctx.actor.is_hub() || ask.record_raised || matches!(&ctx.actor, Actor::Thread { thread } if from == Some(thread));
    if !trusted {
        return Ok(());
    }
    let Some((assistant, row)) = assistant_family(ctx, from)? else { return Ok(()) };
    // One the assistant would find no ask in (a sealed wall it is outside
    // stands between them: a helper outside projects under a helper moved
    // into a sealed project) is never told to it, nor named to it.
    if !thread_sees_ask(ctx, &assistant, &ask.id)? {
        return Ok(());
    }
    // Raised to the assistant thread itself as Hive (its helper's
    // question) is its to answer, so it is told too; never another's.
    if ask.for_hive.as_ref().is_some_and(|hive| hive != &assistant) {
        return Ok(());
    }
    if ask.from == AskFrom::Harness && row.id == assistant {
        return Ok(());
    }
    let mut text = format!("An ask is waiting, raised by {}: \u{201c}{}\u{201d} (ask {}).", origin_said(ctx, &row, &assistant)?, ask.title.trim(), ask.id);
    if ask.from == AskFrom::Harness {
        text.push_str(" Its harness asked it and waits for the answer.");
    }
    // Outside projects an ask goes first to the thread at the top of its
    // asker's starters, never to Hive: that thread is named.
    if let Some(first) = passed {
        let first = match ctx.get::<Thread>(first.as_str())? {
            Some(first) => origin_said(ctx, &first, &assistant)?,
            None => format!("thread {first}"),
        };
        text.push_str(&format!(" It was raised first to {first}, and is passed on to the owner."));
    }
    for part in ask.active_parts() {
        let required = if part.required { "" } else { " (optional)" };
        text.push_str(&format!("\n  - part `{}`{required}: {}", part.id, part_said(part)));
    }
    // One that makes a one-time secret (a pairing link, a join token, a
    // move of the hub) or moves a wall is never the assistant's to answer
    // (`assistant_may_answer`): it is told so up front, never invited to
    // answer it, so it lets the owner know instead of trying.
    let setting = |is: fn(&Command) -> bool| ask.parts.iter().any(|part| matches!(&part.spec, PartSpec::Change { of: Some(ChangeOf::Setting { command }), .. } if is(command)));
    let mints = setting(pill_proto::mints_once);
    // So is a change of the skills or MCP servers the hub keeps.
    let skills_mcp = setting(pill_proto::changes_skills_or_mcp);
    // And an owner's integration setup step, a harness's update on a
    // machine, and anything else that is the member's alone
    // (`pill_proto::member_answers_alone`).
    let setup = setting(pill_proto::changes_integration_setup);
    let installs = setting(|command| matches!(command, Command::HarnessUpdate(_)));
    // A key or where it is sent set up, a custom sandbox plugin, a sandbox
    // provider's max job size, what may
    // notify the owner, who may share public pill.link cards (a contact's
    // `contact.update` with `cards_public_links` among them), or a View
    // deleted for good
    // (`pill_proto::members_own_change`): refused to it with
    // `KEY_SETUP_MEMBERS_OWN`, so it is told so here too (TP-3 Review 2).
    let members_own = setting(pill_proto::members_own_change);
    // An edit to a standing approval, or a rule put in its place, says so by
    // the rule it names alone ([`changes_standing_rule`]).
    let mut alone = setting(|command| pill_proto::member_answers_alone(command) || super::remote::moves_threads(command)) || ask.parts.iter().any(host_file_part) || remote_mcp_elicit_ask(ask);
    for part in &ask.parts {
        alone = alone || changes_standing_rule(ctx, part)?;
        if let PartSpec::Change { of: Some(ChangeOf::Setting { command }), .. } = &part.spec {
            alone = alone || super::folder_access::passes_folder_access(ctx, ask.asked_by(), command)?;
        }
    }
    alone = alone || revokes_last_device(ctx, ask)?;
    // A wall's change is his alone too (`moves_wall`), but one raised to it
    // as Hive (its helper's question) it answers as Hive.
    let walls = ask.for_hive.is_none() && setting(moves_wall);
    // An outward draft goes out, a pre-flight's action goes ahead, a secret
    // is lent and a card is saved on file on the owner's own yes alone
    // (`answer_part`). A secret to paste and a vault item to unlock are his
    // too, but a one-use link takes them on a channel, and computer use is
    // answered by its machine: none of those is said to wait for him in the
    // app alone.
    alone = alone || ask.parts.iter().any(|part| matches!(part.spec, PartSpec::OutwardDraft { .. } | PartSpec::PreflightApproval { .. } | PartSpec::SecretLease { .. } | PartSpec::CardSave { .. }));
    // A pill.link card's share: its yes counts from the member alone, never
    // through his assistant ([`members_own`]), which may send him the
    // one-use form that takes it.
    if ask.parts.iter().any(offers_card_share) {
        text.push_str(&format!(
            "\n  It is in the owner's Inbox, and was not sent to any channel. It approves a card's public link, so only the owner can answer it: it is not yours to answer (never `ask_answer`). To reach the owner on a channel, call `secret_intake_link` (`mode: \"card_approve\"`, `ask: \"{}\"`) and write the placeholder it answers with alone on its own line in a `channel_send` to them (`to: member`): the one-use link takes its place on the way, an encrypted page where they answer it and may set the card's password. You are never given the link. Never ask for a password in chat.",
            ask.id
        ));
    } else if mints || skills_mcp || setup || installs || members_own || walls || alone {
        let why = if mints {
            "It creates a one-time secret link or token"
        } else if skills_mcp {
            "It changes the workspace's skills or MCP servers"
        } else if setup {
            "It installs an integration, keeps a profile's secret or changes the owner's own plugins"
        } else if installs {
            "It installs or stops software on a machine"
        } else if members_own {
            "It sets up a key or where it is sent, adds a custom sandbox plugin, changes a sandbox provider's max job size, changes what may notify the owner or who may share public pill.link cards, or deletes a View for good"
        } else if walls {
            "It changes a wall between the owner's work"
        } else {
            "It is the owner's own to approve"
        };
        text.push_str(&format!(
            "\n  It is in the owner's Inbox, and was not sent to any channel. {why}, so only the owner can confirm it, in the app: it is not yours to answer. Let the owner know it is waiting there yourself with `channel_send` if they should hear of it."
        ));
    } else {
        let to_you = if ask.for_hive.is_some() { "It was raised to you to answer" } else { "It is in the owner's Inbox" };
        text.push_str(&format!(
            "\n  {to_you}, and was not sent to any channel. Answer or withdraw it for the owner where that is yours to decide (`ask_answer`, `ask_withdraw`), or tell the owner about it yourself with `channel_send`."
        ));
    }
    hub::queue_told(ctx, &assistant, &text)
}

/// A notice posted from the owner's assistant family (Scope 1B), told to
/// his assistant thread, which decides whether to share it with him. The
/// notices it withdrew as it was posted (`supersedes`) are named in the
/// same words, each the assistant sees, so it never shares one of them as
/// news: no word more, nor another wake.
fn tell_assistant_of_notice(ctx: &mut Ctx, notice: &Notice, replaces: &[NoticeId]) -> R<()> {
    if notice.project.is_some() {
        return Ok(());
    }
    // Posted by a thread of the family itself: never one the hub or the
    // record posts about a thread.
    let poster = ctx.actor.thread().cloned();
    let Some((assistant, row)) = assistant_family(ctx, poster.as_ref())? else { return Ok(()) };
    // One the assistant would find no notice in (posted by a helper outside
    // projects under a helper moved into a sealed project) is never told
    // to it, nor its poster named to it, as an ask is not.
    if !thread_sees_notice(ctx, &assistant, &notice.id)? {
        return Ok(());
    }
    let mut replaced: Vec<&str> = Vec::new();
    for id in replaces {
        if thread_sees_notice(ctx, &assistant, id)? {
            replaced.push(id.as_str());
        }
    }
    let replaces = if replaced.is_empty() {
        String::new()
    } else {
        format!("; it replaces notice {}, now withdrawn", replaced.join(", "))
    };
    let links = notice_links_told(&notice.links);
    let text = format!(
        "A notice was posted by {} (notice {}{replaces}): \u{201c}{}\u{201d}{links}\n  It was not sent to any channel. Share it with the owner yourself with `channel_send` if they should hear of it, or clear it with `notice_dismiss`.",
        origin_said(ctx, &row, &assistant)?,
        notice.id,
        short(&notice.text, 600)
    );
    hub::queue_told(ctx, &assistant, &text)
}

/// The most of a notice's links its line to the owner's assistant names.
const NOTICE_LINKS_TOLD: usize = 3;

/// A notice's links as its line to the owner's assistant says them: the
/// first [`NOTICE_LINKS_TOLD`], each `Link: <title> <url>` (or the url
/// alone), title and url cut short, then how many more there are. Nothing
/// for a notice of none.
fn notice_links_told(links: &[ReviewLink]) -> String {
    let mut said: String = links
        .iter()
        .take(NOTICE_LINKS_TOLD)
        .map(|link| {
            let url = short(&link.url, 200);
            if link.title.is_empty() { format!("\n  Link: {url}") } else { format!("\n  Link: {} <{url}>", short(&link.title, 120)) }
        })
        .collect();
    if links.len() > NOTICE_LINKS_TOLD {
        said.push_str(&format!(" (+{} more links)", links.len() - NOTICE_LINKS_TOLD));
    }
    said
}

/// A notice the owner's assistant family posted outside projects, and so
/// told to his assistant thread ([`tell_assistant_of_notice`]), withdrawn
/// by a thread other than the assistant (its poster, or a helper above
/// it): the assistant is told in one line, so it never shares it with
/// the owner as news. Never one it would find no notice in.
fn tell_assistant_of_withdrawal(ctx: &mut Ctx, notice: &Notice, note: &str) -> R<()> {
    if notice.project.is_some() {
        return Ok(());
    }
    let Actor::Thread { thread: poster } = &notice.from else { return Ok(()) };
    let Some(caller) = ctx.actor.thread().cloned() else { return Ok(()) };
    // None to the member, and to the assistant itself: it knows.
    let Some((assistant, _)) = assistant_family(ctx, Some(poster))? else { return Ok(()) };
    if !thread_sees_notice(ctx, &assistant, &notice.id)? {
        return Ok(());
    }
    let by = match ctx.get::<Thread>(caller.as_str())? {
        Some(row) => origin_said(ctx, &row, &assistant)?,
        None => format!("thread {caller}"),
    };
    let why = if note.trim().is_empty() { String::new() } else { format!(": \u{201c}{}\u{201d}", short(note, 300)) };
    let text = format!("Notice {} was withdrawn by {by}{why}. It is stale: don't share it with the owner.", notice.id);
    hub::queue_told(ctx, &assistant, &text)
}

/// Who a draft goes to, as one key: the contact whose address it is, or
/// whose name (as it is kept or as a thread is told it, [`same_name`]), else
/// the words themselves, folded. None for a draft to nobody, or by a name
/// more than one contact has: whose it is is not known, so it is never put
/// with another.
fn recipient_key(ctx: &Ctx, recipient: &str) -> R<Option<String>> {
    let fold = |text: &str| -> String {
        untrusted(text, usize::MAX)
            .chars()
            .filter(|c| !c.is_whitespace() && !matches!(c, '-' | '(' | ')' | '.'))
            .flat_map(char::to_lowercase)
            .collect()
    };
    let wanted = fold(recipient);
    if wanted.is_empty() {
        return Ok(None);
    }
    let contacts = ctx.list::<Contact>("1", &[])?;
    if let Some(contact) = contacts.iter().find(|c| c.addresses.iter().any(|a| fold(&a.address) == wanted)) {
        return Ok(Some(format!("contact:{}", contact.id)));
    }
    let mut named = contacts.iter().filter(|c| fold(&c.name) == wanted || same_name(&c.name, recipient));
    Ok(match (named.next(), named.next()) {
        (None, _) => Some(format!("to:{wanted}")),
        (Some(contact), None) => Some(format!("contact:{}", contact.id)),
        (Some(_), Some(_)) => None,
    })
}

/// The one person every draft of a `To send` ask goes to.
fn ask_recipient(ctx: &Ctx, ask: &Ask) -> R<Option<String>> {
    if !ask.to_send() {
        return Ok(None);
    }
    let mut key = None;
    for part in &ask.parts {
        let PartSpec::Draft { recipient, .. } = &part.spec else {
            return Ok(None);
        };
        let Some(this) = recipient_key(ctx, recipient)? else {
            return Ok(None);
        };
        match &key {
            None => key = Some(this),
            Some(first) if *first == this => {}
            Some(_) => return Ok(None),
        }
    }
    Ok(key)
}

/// A page an ask brings, asks about or shows is one there that its raiser
/// (or whoever changes it) sees: else, as to anyone, there is no such page
/// (never across a sealed compartment).
fn seen_page(ctx: &Ctx, page: &PageId) -> R<()> {
    // A view names no page of the record: no wall was checked for it.
    if matches!(ctx.actor, Actor::Page { .. }) {
        return no(Rejected::not_found(RowRef::new(RowKind::Page, page.to_string())));
    }
    match ctx.get::<Page>(page.as_str())? {
        Some(row) if super::page::sees_page(ctx, &row)? => Ok(()),
        _ => no(Rejected::not_found(RowRef::new(RowKind::Page, page.to_string()))),
    }
}

/// The parts' `when`s, checked as an ask is raised or updated: each within
/// its bounds and naming parts the ask has, and options those parts have
/// (`check_when_parts`), with no cycle, and at least one required part asked
/// before anything is answered.
fn check_branches(parts: &[Part]) -> R<()> {
    if let Err(why) = check_when_parts(&parts.iter().map(|p| (p.id.as_str(), &p.spec, p.when.as_ref())).collect::<Vec<_>>()) {
        return invalid(why);
    }
    let first = active_parts(&parts.iter().map(|p| (p.id.as_str(), p.when.as_ref(), None)).collect::<Vec<_>>());
    if !parts.iter().zip(first).any(|(p, on)| on && p.required) {
        return invalid("at least one required part is asked before anything is answered (has no `when`, or one that holds with no answers)");
    }
    Ok(())
}

/// Answers on parts no longer asked are cleared, down the line until none
/// is left: an ask never keeps an answer on a branch not taken. Refused when
/// such an answer was used already (or set a standing approval).
fn clear_unasked(ask: &mut Ask) -> R<Vec<String>> {
    clear_unasked_before(ask, &[])
}

/// The same, while `coming` are still to be taken in this step: a part they
/// bring back is not cleared for being closed between two of them.
fn clear_unasked_before(ask: &mut Ask, coming: &[&OneAnswer]) -> R<Vec<String>> {
    let mut cleared = Vec::new();
    loop {
        let mut active = ask.active();
        if !coming.is_empty() {
            for (on, then) in active.iter_mut().zip(active_after(ask, coming)) {
                *on |= then;
            }
        }
        let mut changed = false;
        for (part, on) in ask.parts.iter_mut().zip(active) {
            let Some(given) = part.answer.as_ref().filter(|_| !on) else { continue };
            if given.used.is_some() || matches!(given.value, AnswerValue::Always { .. }) || part.acted_yes() {
                return conflict(format!("a follow-up answer that depends on this was already used (part `{}`)", part.id));
            }
            let denied = matches!(given.value, AnswerValue::No);
            part.answer = None;
            // A lease's no cleared with its branch waits again, as one taken
            // back does (`take_back`): nothing was lent on it.
            if let PartSpec::SecretLease { lease_status, .. } = &mut part.spec {
                if denied && *lease_status == Some(SecretLeaseStatus::Denied) {
                    *lease_status = Some(SecretLeaseStatus::Pending);
                }
            }
            cleared.push(part.id.clone());
            changed = true;
        }
        if !changed {
            return Ok(cleared);
        }
    }
}

/// What an answer to `part` is taken as. One use of a machine's files is all
/// such an ask gives, and one confirmation all a hosted MCP server's:
/// `always` is a yes to it, and makes no standing approval.
fn as_taken<'v>(ask: &Ask, part: &str, value: &'v AnswerValue) -> &'v AnswerValue {
    static ONCE: AnswerValue = AnswerValue::Yes;
    match value {
        AnswerValue::Always { .. } if ask.part(part).is_some_and(host_file_part) || (part == pill_proto::ask::REMOTE_MCP_ELICIT_PART && remote_mcp_elicit_ask(ask)) => &ONCE,
        value => value,
    }
}

/// Refused: an answer to a part the answers so far do not ask. It names the
/// part; the apps know it by the words after that (`refusalWords.ts`).
fn not_asked<T>(part: &str) -> R<T> {
    conflict(format!("that part (`{part}`) is not active under the current answers"))
}

/// Which parts are asked once `coming` are taken too, in order.
fn active_after(ask: &Ask, coming: &[&OneAnswer]) -> Vec<bool> {
    let parts: Vec<_> = ask
        .parts
        .iter()
        .map(|p| {
            let given = p.answer.as_ref().map(|a| &a.value);
            (p.id.as_str(), p.when.as_ref(), given.or_else(|| coming.iter().find(|one| one.part == p.id).map(|one| as_taken(ask, &one.part, &one.value))))
        })
        .collect();
    active_parts(&parts)
}

/// The answers one ask is given together, in the order they are taken: each
/// after those its part's `when` reads, itself or through the parts it
/// names, and never before one given ahead of it but for that. So a
/// follow-up comes after what opens it, and no answer taken later closes the
/// branch of one taken before it.
fn in_reading_order<'a>(parts: &[Part], given: &[&'a OneAnswer]) -> Vec<&'a OneAnswer> {
    fn read<'p>(id: &str, parts: &'p [Part], seen: &mut BTreeSet<&'p str>) {
        for on in parts.iter().find(|p| p.id == id).and_then(|p| p.when.as_ref()).map(When::parts).unwrap_or_default() {
            if seen.insert(on) {
                read(on, parts, seen);
            }
        }
    }
    let mut left: Vec<(&OneAnswer, BTreeSet<&str>)> = given
        .iter()
        .map(|one| {
            let mut reads = BTreeSet::new();
            read(&one.part, parts, &mut reads);
            (*one, reads)
        })
        .collect();
    let mut ordered = Vec::with_capacity(left.len());
    while !left.is_empty() {
        // The first that reads none still to be taken. There always is one:
        // conditions that read each other are refused as an ask is raised.
        let next = left.iter().position(|(_, reads)| !left.iter().any(|(other, _)| reads.contains(other.part.as_str()))).unwrap_or(0);
        ordered.push(left.remove(next).0);
    }
    ordered
}

/// The blocks each option of a choice shows, in order; none for any other part.
fn option_blocks(spec: &PartSpec) -> Vec<&[ReviewBlock]> {
    match spec {
        PartSpec::Choice { options, .. } => options.iter().map(|o| o.blocks.as_slice()).collect(),
        _ => Vec::new(),
    }
}

/// Whether two asks' parts, put together, still show no more than one ask
/// may (`check_ask_blocks`): counts, media and bytes.
fn parts_fit_together(into: &[Part], new: &[Part]) -> bool {
    let placed: Vec<(&[ReviewBlock], Vec<&[ReviewBlock]>)> = into.iter().chain(new).map(|p| (p.blocks.as_slice(), option_blocks(&p.spec))).collect();
    check_ask_blocks(&[], &placed).is_ok()
}

/// An open `To send` ask to the same person, in the same project, raised
/// within the workspace's drafts window and not answered at all: the new
/// one is merged into it. Never a blocking ask, nor one for Hive, nor one
/// showing blocks or pinning deliverables, nor one whose parts with the new one's would show more
/// than an ask may; and never one that the new draft's parties and its
/// own do not both see, each the other's (`draft_viewers`, by
/// `Viewer::sees_ask`). The thread raising it for another thread it
/// answers for is a party of the new draft too: the merged ask is
/// returned to it.
///
/// Never one for a gate either, on either side, whatever gate and item the
/// other is for: an ask for a gate stays as it was raised. A gate is lifted
/// by the ask's own `gate` and `item` (`hub::ask_satisfies_gate`), never by
/// those of a draft in `merged`, so a gated draft folded into another would
/// lift nothing; and one folded into a gated ask would be answered under a
/// gate it was not raised for, its no keeping that gate on.
fn merge_target(ctx: &Ctx, new: &Ask) -> R<Option<Ask>> {
    if new.has_gate() {
        return Ok(None);
    }
    // Blocks on an ask belong to its own question: an ask showing any is
    // never folded into another, nor another into it, so none is lost.
    // Its pinned deliverables the same.
    if new.blocking || new.for_hive.is_some() || !new.blocks.is_empty() || new.pinned_deliverables_count > 0 || new.parts.iter().any(|p| p.when.is_some()) {
        return Ok(None);
    }
    // Held by its paused project: never folded into an ask that asks
    // someone now, nor an ask that asks someone now into a held one.
    if new.held.is_some() {
        return Ok(None);
    }
    let window = ctx.need::<Workspace>(WORKSPACE_KEY)?.drafts_window;
    if window <= 0 {
        return Ok(None);
    }
    let Some(key) = ask_recipient(ctx, new)? else {
        return Ok(None);
    };
    // Tied to a thread that is gone: whose it was is not known, so it is
    // never merged into another, nor another into it.
    let Some(mut viewers) = draft_viewers(ctx, new)? else {
        return Ok(None);
    };
    // The calling thread, when it raises for another (`thread_answers_for`:
    // one it started, or as Hive one of its project): it is handed the
    // merged ask back, so it sees whatever the new draft joins. Only for
    // this merge: it is no draft's thread, so it is not kept in `merged`.
    if let Actor::Thread { thread: caller } = &ctx.actor {
        if new.thread.as_ref() != Some(caller) {
            let Some(row) = ctx.get::<Thread>(caller.as_str())? else {
                return Ok(None);
            };
            viewers.push(super::sight::Viewer::thread(ctx, &row)?);
        }
    }
    let mut open = ctx.list::<Ask>("state = 'open'", &[])?;
    open.sort_by_key(|ask| ask.raised.at);
    for ask in open {
        if !ask.to_send()
            || ask.blocking
            || ask.for_hive.is_some()
            || ask.has_gate()
            || ask.held.is_some()
            || ask.to != new.to
            || ask.project != new.project
            || ask.raised.at < ctx.now - window
            || ask.parts.iter().any(|p| p.answer.is_some())
            || !ask.blocks.is_empty()
            || ask.pinned_deliverables_count > 0
            || ask.parts.iter().any(|p| p.when.is_some())
            || !parts_fit_together(&ask.parts, &new.parts)
        {
            continue;
        }
        // To the same person, read before the sight below, which reads
        // threads and their parents.
        if ask_recipient(ctx, &ask)?.as_deref() != Some(key.as_str()) {
            continue;
        }
        // Seen both ways, as each party would name the other's ask: never
        // across a sealed wall (a straddler and a thread wholly inside
        // its sealed compartment, a sealed thread's helper outside
        // projects and the owner's assistant's, a projectless item owed
        // by a sealed helper and open work), nor across a conversation
        // the assistant holds (a Home thread's draft and the owner's
        // assistant's, or a contact's conversation's), so the merged ask
        // is never shown or answered where either draft would not be.
        let Some(theirs) = draft_viewers(ctx, &ask)? else {
            continue;
        };
        if !all_see(ctx, &viewers, &ask)? || !all_see(ctx, &theirs, new)? {
            continue;
        }
        return Ok(Some(ask));
    }
    Ok(None)
}

/// Why a `secret` part is refused from a messaging channel's conversation.
pub const SECRET_ON_CHANNEL: &str = "a `secret` part is never asked from a messaging channel's conversation (iMessage, WhatsApp, Telegram): its value is not for chat. Ask from a Pill app thread instead, where the member pastes it in Inbox";

/// Where a `secret` part may be asked from, and the reach it may ask for
/// (Track 3). Never from a messaging channel's conversation (the owner's
/// assistant thread, a contact's, a thread a channel opened), but by the
/// member himself. A `scope` of `workspace` never from behind a sealed
/// compartment's walls ([`ask_is_sealed`]: its project's, its item's, those
/// of a thread it names, or a wall that cannot be known), so those walls stay
/// whole; `project` only for an ask of a project.
fn secret_parts_allowed<'a>(ctx: &Ctx, ask: &Ask, specs: impl IntoIterator<Item = &'a PartSpec>) -> R<()> {
    let scopes: Vec<Option<SecretAskScope>> = specs
        .into_iter()
        .filter_map(|spec| match spec {
            PartSpec::Secret { scope, .. } => Some(*scope),
            _ => None,
        })
        .collect();
    if scopes.is_empty() {
        return Ok(());
    }
    // The thread it is raised for, and the thread raising it (a caller may
    // name another): neither a messaging channel's conversation.
    if !matches!(ctx.actor, Actor::Member { .. }) {
        for thread in ask.thread.iter().chain(ctx.actor.thread()) {
            if ctx.get::<Thread>(thread.as_str())?.is_some_and(|row| row.assistant.is_some() || matches!(row.origin, ThreadOrigin::Channel { .. })) {
                return invalid(SECRET_ON_CHANNEL);
            }
        }
    }
    let is_sealed = ask_is_sealed(ctx, ask)?;
    if scopes.contains(&Some(SecretAskScope::Workspace)) && is_sealed {
        return not_allowed("a `secret` part asked from a sealed compartment is that project's own: leave out `scope` (or say `project`), never `workspace`");
    }
    if ask.project.is_none() {
        // A helper outside projects works for its nearest parent in one.
        let chained = match &ask.thread {
            Some(thread) => match super::registry::any_thread(ctx.conn, thread.as_str())? {
                Some(row) => super::reach::reaching(ctx, &row)?.own.project,
                None => None,
            },
            None => None,
        };
        if chained.is_none() {
            if is_sealed {
                return not_allowed("a `secret` part asked from behind a sealed wall needs a project to keep it for");
            }
            if scopes.contains(&Some(SecretAskScope::Project)) {
                return invalid("an ask outside any project keeps a secret for the workspace: leave out `scope`, or say `workspace`");
            }
        }
    }
    Ok(())
}

/// Whether an ask is behind a sealed wall: its project's, its item's,
/// each merged draft's item's and each item a draft of it closes once sent
/// (`Draft.then`, `setting::ask_items`), or any side of the work of its
/// asking thread, of the thread that raised it, of a merged draft's or of
/// one that owes such an item (`reach::reaching`; one removed only where it
/// went since the ask was raised, `setting::owner_since_removed`).
/// Fails closed: a side sealed in no known compartment (a parent missing or
/// past `ROOT_DEPTH`) is sealed, and so is a thread named whose row (removed
/// or not) is not there at all, as which wall it was on cannot be known.
fn ask_is_sealed(ctx: &Ctx, ask: &Ask) -> R<bool> {
    let mut projects: Vec<ProjectId> = ask.project.clone().into_iter().collect();
    let mut owners = Vec::new();
    for item in super::setting::ask_items(ask) {
        let Some(item) = ctx.get::<Item>(item.as_str())? else { continue };
        if let Some(owner) = &item.thread {
            owners.extend(match ctx.get::<Thread>(owner.as_str())? {
                None => super::setting::owner_since_removed(ctx, ask, &item)?,
                there => there,
            });
        }
        projects.extend(item.project);
    }
    for owner in &owners {
        if super::reach::reaching(ctx, owner)?.sealed() {
            return Ok(true);
        }
    }
    for project in &projects {
        if super::reach::of_work(ctx, Some(project))?.sealed() {
            return Ok(true);
        }
    }
    for thread in ask.thread.iter().chain(ask.raised.by.thread()).chain(ask.merged.iter().filter_map(|m| m.thread.as_ref())) {
        match super::registry::any_thread(ctx.conn, thread.as_str())? {
            Some(row) if !super::reach::reaching(ctx, &row)?.sealed() => {}
            _ => return Ok(true),
        }
    }
    Ok(false)
}

/// Who an ask's drafts are shown to as their own, each as a
/// [`Viewer`](super::sight::Viewer): the thread that raised it and each
/// merged draft's, and the thread owing its item, each merged draft's item
/// and each item a draft of it closes once sent (`Draft.then`,
/// `setting::ask_items`). A draft raised by no thread on no item owed by
/// one (the member's, the hub's) is its project's work, as a routine's run
/// sees it (`Viewer::work`): none of the assistant's conversations. None
/// when any of those threads is gone: whose it was is no longer known, so
/// it fails closed.
fn draft_viewers(ctx: &Ctx, ask: &Ask) -> R<Option<Vec<super::sight::Viewer>>> {
    let mut threads: Vec<ThreadId> = ask.thread.iter().chain(ask.merged.iter().filter_map(|m| m.thread.as_ref())).cloned().collect();
    for item in super::setting::ask_items(ask) {
        threads.extend(ctx.get::<Item>(item.as_str())?.and_then(|i| i.thread));
    }
    // Each draft by where it was raised: the ask's own until one is
    // merged into it, then every draft listed (the first among them).
    let drafts: Vec<(Option<&ThreadId>, Option<&ItemId>)> = if ask.merged.is_empty() {
        vec![(ask.thread.as_ref(), ask.item.as_ref())]
    } else {
        ask.merged.iter().map(|m| (m.thread.as_ref(), m.item.as_ref())).collect()
    };
    let mut work = false;
    for (thread, item) in drafts {
        if thread.is_some() {
            continue;
        }
        let owed = match item {
            Some(item) => ctx.get::<Item>(item.as_str())?.is_some_and(|i| i.thread.is_some()),
            None => false,
        };
        work |= !owed;
    }
    let mut seen: Vec<&ThreadId> = Vec::new();
    let mut viewers = Vec::new();
    for thread in &threads {
        if seen.contains(&thread) {
            continue;
        }
        seen.push(thread);
        let Some(row) = ctx.get::<Thread>(thread.as_str())? else {
            return Ok(None);
        };
        viewers.push(super::sight::Viewer::thread(ctx, &row)?);
    }
    if work || viewers.is_empty() {
        viewers.push(super::sight::Viewer::work(ctx, ask.project.as_ref())?);
    }
    Ok(Some(viewers))
}

/// Whether every viewer sees `ask` (`Viewer::sees_ask`).
fn all_see(ctx: &Ctx, viewers: &[super::sight::Viewer], ask: &Ask) -> R<bool> {
    for viewer in viewers {
        if !viewer.sees_ask(ctx, ask)? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// The new drafts join the ask, each part listing the thread and item it
/// came from; the ask's parts go together, as one message. A folded text
/// written before is dropped: it no longer says everything.
fn merge_into(ctx: &mut Ctx, mut into: Ask, new: Ask) -> R<Output> {
    into.retention_sources = merge_retention_sources(&into.retention_sources, &new.retention_sources);
    if into.merged.is_empty() {
        let (thread, item, at) = (into.thread.clone(), into.item.clone(), into.raised.at);
        let context = into.brief.context.clone();
        let by_thread = matches!(into.raised.by, Actor::Thread { .. });
        into.merged = into
            .parts
            .iter()
            .map(|part| MergedDraft {
                part: part.id.clone(),
                thread: thread.clone(),
                item: item.clone(),
                at,
                context: context.clone(),
                by_thread,
            })
            .collect();
    }
    let mut added = Vec::new();
    for mut part in new.parts {
        let mut n = into.parts.len() + 1;
        while into.parts.iter().any(|p| p.id == format!("p{n}")) {
            n += 1;
        }
        part.id = format!("p{n}");
        into.merged.push(MergedDraft {
            part: part.id.clone(),
            thread: new.thread.clone(),
            item: new.item.clone(),
            at: ctx.now,
            context: new.brief.context.clone(),
            by_thread: matches!(new.raised.by, Actor::Thread { .. }),
        });
        added.push(part.id.clone());
        into.parts.push(part);
    }
    // The ask reads with every draft's context: the new one's is added to
    // what it says, once.
    into.brief.context = joined_contexts([into.brief.context.as_str(), new.brief.context.as_str()]);
    into.together = true;
    into.combined = None;
    // One draft raised on a routine's run's doing marks the whole ask.
    into.from_routine = into.from_routine.take().or(new.from_routine);
    // A new draft in it: back at the top of the member's Inbox.
    mark_surfaced(&mut into, ctx.now, ctx.rev);
    (into.project, into.behind) = derive::ask_place(ctx.conn, &into)?;
    into.always_scope = derive::ask_always_scope(ctx.conn, &into)?;
    ctx.put(&mut into)?;
    ctx.emit(
        EventKind::AskDraftsMerged,
        ctx::row_ref(&into),
        json!({ "parts": added, "thread": new.thread, "item": new.item, "drafts": into.merged.len() }),
    );
    Ok(Output::Raised {
        ask: Box::new(into),
    })
}

/// Contexts said together: each once, in order, a blank line between,
/// within `BRIEF_CONTEXT_MOST` characters (cut at a character, with `…`).
fn joined_contexts<'a>(contexts: impl IntoIterator<Item = &'a str>) -> String {
    let mut kept: Vec<&str> = Vec::new();
    for context in contexts.into_iter().map(str::trim).filter(|c| !c.is_empty()) {
        if !kept.iter().any(|k| k.contains(context)) {
            kept.retain(|k| !context.contains(*k));
            kept.push(context);
        }
    }
    let joined = kept.join("\n\n");
    if joined.chars().count() <= BRIEF_CONTEXT_MOST {
        return joined;
    }
    let mut cut: String = joined.chars().take(BRIEF_CONTEXT_MOST - 1).collect();
    cut.push('\u{2026}');
    cut
}

/// The one message a merged `To send` ask is sent as: Hive folds the
/// drafts, or the member edits it. Empty: each draft's own text again.
pub(crate) fn combine(ctx: &mut Ctx, a: &AskCombine) -> R<Output> {
    not_a_views(ctx, "ask.combine")?;
    let mut ask: Ask = ctx.need(a.ask.as_str())?;
    if ask.state != AskState::Open {
        return conflict("the ask is answered or withdrawn");
    }
    if !ask.to_send() {
        return invalid("only a To send ask is sent as one message");
    }
    // The member, the Hive thread it came through (`via`), or a Hive thread
    // of the ask's project. A worker the hub dispatched has no Hive thread
    // above it, so its draft has no `via`, and its project's Hive still
    // folds it, as it may change the ask (`update`). That Hive must see
    // both the asker's work and the whole ask, as `hand_on` requires:
    // nothing is written across a sealed wall. A Hive whose role only
    // reads writes no other thread's draft.
    let may = match &ctx.actor {
        Actor::Member { .. } | Actor::Hub => true,
        Actor::Thread { thread } => {
            !reads_only(ctx, thread)? && (ask.via.as_ref() == Some(thread) || project_hive_sees(ctx, &ask, thread)?)
        }
        _ => false,
    };
    if !may {
        return not_allowed("the member, the Hive thread it came through, or its project's Hive writes it");
    }
    if ask.parts.iter().any(|p| p.answer.is_some()) {
        return conflict("a draft of it is answered already");
    }
    let text = a.text.trim();
    let combined = (!text.is_empty()).then(|| text.to_owned());
    if ask.combined == combined {
        return Ok(Output::Skipped {
            reason: "it says that already".into(),
        });
    }
    ask.combined = combined;
    ctx.put(&mut ask)?;
    ctx.emit(
        EventKind::AskCombined,
        ctx::row_ref(&ask),
        json!({ "by": ctx.actor, "cleared": ask.combined.is_none() }),
    );
    Ok(Output::Done)
}

/// Refuses an approval part that names, as its action, a key Pill keeps
/// for the asks it raises itself (`remote::reserved_gate`: a remote
/// command's, a send's), padded or not: `always` on it would make a
/// standing approval under that key. Only the record raises such a part.
fn reserved_actions_refused<'a>(specs: impl IntoIterator<Item = &'a PartSpec>) -> R<()> {
    for spec in specs {
        if let PartSpec::Approve { action, .. } = spec {
            if super::remote::reserved_gate(action) {
                return invalid(format!("`{}` is an action Pill keeps for its own asks: say the action in a few words", action.trim()));
            }
        }
    }
    Ok(())
}

/// An open ask changed by its asker while it waits (`ask.update`): its
/// title, brief or blocks, and parts added, rewritten or taken out, never an
/// answered one. Who raised it routes it, so what it is for, who answers it
/// and how it is sent stay as raised; so does every answer, and the branch
/// each answer is on. It is left with a required part still to answer, and
/// keeps a line of what changed and why.
pub(crate) fn update(ctx: &mut Ctx, a: &AskUpdate) -> R<Output> {
    // As `raise`: the files the hub kept named as kept.
    let a = &*a.with_kept_media();
    not_a_views(ctx, "ask.update")?;
    let ask: Ask = ctx.need(a.ask.as_str())?;
    if ask.state != AskState::Open {
        return conflict("the ask is answered or withdrawn: raise a new one");
    }
    let may = match &ctx.actor {
        Actor::Member { .. } | Actor::Hub => true,
        // The thread that raised it, or the Hive thread it went through or
        // to, or its project's Hive; never one the record raised itself.
        // A thread whose role only reads changes only an ask it raised: a
        // Hive's say over its project's other asks is a writer's.
        Actor::Thread { thread } => {
            matches!(ask.raised.by, Actor::Thread { .. })
                && (ask.thread.as_ref() == Some(thread)
                    || (!reads_only(ctx, thread)?
                        && (ask.via.as_ref() == Some(thread)
                            || ask.for_hive.as_ref() == Some(thread)
                            || (ask.thread.is_some() && hive_of_asks_project(ctx, &ask, thread)?))))
        }
        _ => false,
    };
    if !may {
        return not_allowed("only the thread that raised it, the Hive thread above it, or the member changes an ask");
    }
    if ask.from == AskFrom::Harness {
        return not_allowed("a harness's own request stays as the harness asked it");
    }
    // What the record raised for a command (a proposal, a setting, a
    // project's memory) changes only as that command does.
    let recorded = ask.parts.iter().any(|p| {
        matches!(
            p.spec,
            PartSpec::Change { of: Some(ChangeOf::Outcome { .. } | ChangeOf::Routine { .. } | ChangeOf::Setting { .. } | ChangeOf::Memory { .. } | ChangeOf::ProjectSetup { .. }), .. }
        )
    });
    // Nor what the record raised itself (marked on the row; before that,
    // known by a command's change or a send's key), nor any ask for a gate:
    // what a gate asks is what is judged, and stays as it was raised.
    let send = ask.parts.iter().any(|p| matches!(&p.spec, PartSpec::Approve { action, .. } if super::channel::is_send_key(action)));
    if ask.record_raised || recorded || send {
        return not_allowed("the record raised this ask for a gate or a command: it is not changed here");
    }
    if ask.has_gate() {
        return not_allowed("an ask for a gate stays as it was raised: withdraw it and raise a new one");
    }
    // Nor a card's share: the gate raises it as the thread that shares, and
    // the member's answer is read off it as the gate worded it.
    if asks_card_share(&ask) {
        return not_allowed("an ask to share a card stays as it was raised: withdraw it and share the card again");
    }
    // An ask rewritten without end is no longer the question it was.
    if ask.updates.len() >= ASK_UPDATES_MOST {
        return conflict(format!("an ask is updated at most {ASK_UPDATES_MOST} times: withdraw it and raise a new one"));
    }
    let reason = a.reason.trim();
    if reason.is_empty() {
        return invalid("say what changed and why in `reason`: the person answering reads it");
    }
    let mut next = ask.clone();
    let mut summary: Vec<String> = Vec::new();
    if let Some(title) = &a.title {
        named(title, "an ask's title")?;
        if title.trim() != ask.title.trim() {
            next.title = title.trim().to_owned();
            summary.push("Updated title".into());
        }
    }
    if let Some(brief) = &a.brief {
        if let Err(why) = brief.check() {
            return invalid(why);
        }
        // Read cold, as when it was raised.
        if matches!(ctx.actor, Actor::Thread { .. }) {
            if let Err(why) = check_context(&brief.context) {
                return invalid(why);
            }
        }
        if *brief != ask.brief {
            if brief.context != ask.brief.context {
                summary.push("Updated context".into());
            }
            let rest = |b: &Brief| Brief { context: String::new(), ..b.clone() };
            if rest(brief) != rest(&ask.brief) {
                summary.push("Updated brief".into());
            }
            next.brief = brief.clone();
        }
    }
    let mut pages: Vec<PageId> = Vec::new();
    if let Some(blocks) = &a.blocks {
        if *blocks != ask.blocks {
            // Merged drafts are one message: they show no blocks of their own.
            if !ask.merged.is_empty() {
                return invalid("drafts merged into one To send ask show no blocks of their own");
            }
            pages.extend(blocks.iter().flat_map(|b| b.pages().into_iter().cloned()));
            next.blocks = blocks.clone();
            summary.push(if blocks.is_empty() { "Removed review blocks" } else { "Updated review blocks" }.into());
        }
    }
    let parts_change = !a.add_parts.is_empty() || !a.replace_parts.is_empty() || !a.remove_parts.is_empty();
    if parts_change && ask.to_send() {
        return invalid("a To send ask's drafts are the member's to change (`ask.edit`, `ask.split`)");
    }
    // Parts written here: never a draft, a spend, a change, a sign-in or
    // computer use to set up, which route an ask to the member or the
    // record and are raised on their own; each as complete as a raised one.
    let written: Vec<&NewPart> = a.replace_parts.iter().chain(&a.add_parts).collect();
    if written.iter().any(|p| matches!(p.spec, PartSpec::Draft { .. } | PartSpec::Spend { .. } | PartSpec::Change { .. } | PartSpec::Connect { .. } | PartSpec::ComputerUse { .. })) {
        return invalid("a draft, a spend, a change, a sign-in or computer use to set up is raised in an ask of its own");
    }
    // Nor an outward draft, a pre-flight or a lease, written or rewritten:
    // the member's alone, raised on their own, and edited only in Inbox.
    if written.iter().any(|p| p.spec.members_own_acting())
        || a.replace_parts.iter().any(|p| p.id.as_deref().and_then(|id| ask.part(id)).is_some_and(|old| old.spec.members_own_acting()))
    {
        return invalid("an outward draft, a pre-flight approval, a secret's lease, a vault unlock or a card saved on file is raised in an ask of its own and changed only in Inbox: withdraw the ask and raise a new one");
    }
    // Nor is a computer-use part replaced: its machine and what it needs
    // are what its report answers.
    if a.replace_parts.iter().any(|p| p.id.as_deref().and_then(|id| ask.part(id)).is_some_and(|old| matches!(old.spec, PartSpec::ComputerUse { .. }))) {
        return invalid("a computer-use part stays as it was raised: withdraw the ask and raise a new one");
    }
    // Nor is another ask made into a card's share.
    if written.iter().any(|p| p.id.as_deref().is_some_and(|id| names_card_share(id.trim(), &p.spec))) {
        return invalid(format!("a choice named `{}` is a card's share, raised in an ask of its own: name the part something else", pill_proto::cards::APPROVAL_PART));
    }
    // An approval written here never names a key Pill keeps for its own
    // asks as its action (`reserved_actions_refused`, as `raise` refuses).
    reserved_actions_refused(written.iter().map(|p| &p.spec))?;
    let refusals = check_parts(&written.iter().map(|p| (*p).clone()).collect::<Vec<_>>());
    if !refusals.is_empty() {
        return no(Rejected::AskRefused { parts: refusals });
    }
    secret_parts_allowed(ctx, &ask, written.iter().copied().map(|p| &p.spec))?;
    let unanswered = |id: &str| -> R<()> {
        match ask.part(id) {
            None => invalid(format!("the ask has no part `{id}`")),
            Some(p) if p.answer.is_some() => conflict(format!("part `{id}` is answered: answered parts stay as they are")),
            Some(_) => Ok(()),
        }
    };
    let mut touched: Vec<&str> = Vec::new();
    for id in &a.remove_parts {
        unanswered(id)?;
        if touched.contains(&id.as_str()) {
            return invalid(format!("part `{id}` is named twice"));
        }
        touched.push(id);
        next.parts.retain(|p| &p.id != id);
        if !next.retired_parts.contains(id) {
            next.retired_parts.push(id.clone());
        }
        summary.push(format!("Removed part {id}"));
    }
    let made = |ctx: &Ctx, id: String, part: &NewPart| -> R<Part> {
        if let Some(thing) = part.on.as_ref().and_then(|on| on.thing.as_ref()) {
            super::item::need_thing_reached(ctx, thing)?;
        }
        Ok(Part {
            id,
            spec: part.spec.clone(),
            required: part.required,
            recommended: part.recommended.clone(),
            on: part.on.clone(),
            answer: None,
            asked_again: None,
            blocks: part.blocks.clone(),
            when: part.when.clone(),
            updated_rev: Revision::ZERO,
            edited_by_member: false,
            edited_rev: None,
        })
    };
    // An id the ask has, had a moment ago, or retired in an earlier update.
    let taken = |next: &Ask, id: &str| ask.part(id).is_some() || next.part(id).is_some() || next.retired_parts.iter().any(|r| r == id);
    for part in &a.replace_parts {
        let Some(id) = part.id.as_deref().filter(|id| !id.trim().is_empty()) else {
            return invalid("a part replaced names the part by its `id`");
        };
        unanswered(id)?;
        if touched.contains(&id) {
            return invalid(format!("part `{id}` is named twice"));
        }
        touched.push(id);
        let mut new = made(ctx, id.to_owned(), part)?;
        if let Some(slot) = next.parts.iter_mut().find(|p| p.id == id) {
            new.updated_rev = slot.updated_rev;
            if *slot != new {
                // An answer made against what it said before is refused.
                new.updated_rev = ctx.rev;
                *slot = new;
                summary.push(format!("Updated part {id}"));
            }
        }
    }
    for part in &a.add_parts {
        let id = match part.id.as_deref().map(str::trim) {
            Some(id) if !id.is_empty() => {
                // Never the id of a part the ask has, or ever had.
                if taken(&next, id) {
                    return invalid(format!("part ids differ from each other; `{id}` is used already, or was"));
                }
                id.to_owned()
            }
            _ => {
                let mut n = next.parts.len() + 1;
                while taken(&next, &format!("p{n}")) {
                    n += 1;
                }
                format!("p{n}")
            }
        };
        let new = made(ctx, id.clone(), part)?;
        next.parts.push(new);
        summary.push(format!("Added part {id}"));
    }
    if summary.is_empty() {
        return Ok(Output::Skipped { reason: "nothing changed".into() });
    }
    // Pages the parts written ask about or show are ones whoever changes
    // the ask sees.
    for part in &written {
        if let PartSpec::Page { page: Some(page) } = &part.spec {
            pages.push(page.clone());
        }
        for block in part.blocks.iter().chain(option_blocks(&part.spec).into_iter().flatten()) {
            pages.extend(block.pages().into_iter().cloned());
        }
    }
    for page in &pages {
        seen_page(ctx, page)?;
    }
    // The ask as it now is: within its bounds, branches sound, every answer
    // still on a part that is asked, and something required left to answer.
    if next.parts.is_empty() {
        return invalid("an ask keeps at least one part");
    }
    let placed: Vec<(&[ReviewBlock], Vec<&[ReviewBlock]>)> = next.parts.iter().map(|p| (p.blocks.as_slice(), option_blocks(&p.spec))).collect();
    if let Err(why) = check_ask_blocks(&next.blocks, &placed) {
        return invalid(why);
    }
    check_branches(&next.parts)?;
    if let Some(stranded) = next.parts.iter().zip(next.active()).find(|(p, on)| !on && p.answer.is_some()) {
        return conflict(format!("part `{}` is answered and would no longer be asked: answered parts stay as they are", stranded.0.id));
    }
    if !next.active_parts().iter().any(|p| p.required && p.answer.is_none()) {
        return invalid("after the change a required part asked now is still to answer: an update never answers an ask");
    }
    next.updates.push(AskUpdateNote { at: ctx.now, by: ctx.actor.clone(), reason: reason.to_owned(), summary: summary.clone() });
    ctx.put(&mut next)?;
    ctx.emit(EventKind::AskUpdated, ctx::row_ref(&next), json!({ "by": ctx.actor, "reason": reason, "summary": summary }));
    Ok(Output::Done)
}

/// A part in the member's own words before he answers it: a draft's
/// messages (what the yes then sends, as one message or several in order),
/// or what a proposal would make (`patch` of kind `change`, the member's
/// alone), the yes then making exactly that.
pub(crate) fn edit(ctx: &mut Ctx, a: &AskEdit) -> R<Output> {
    not_a_views(ctx, "ask.edit")?;
    match &a.patch {
        None => edit_draft(ctx, a, &a.messages),
        Some(_) if !a.messages.is_empty() => invalid("give a draft's `messages` or a `patch`, not both"),
        Some(AskEditPatch::Draft { messages }) => edit_draft(ctx, a, messages),
        Some(AskEditPatch::Change { after, proposal }) => edit_proposal(ctx, a, after.as_deref(), proposal.as_ref()),
        Some(AskEditPatch::OutwardDraft { to, cc, subject, body, remove_attachments }) => {
            edit_outward_draft(ctx, a, OutwardEdit { to: to.as_deref(), cc: cc.as_deref(), subject: subject.as_deref(), body: body.as_deref(), remove: remove_attachments.as_deref() })
        }
    }
}

/// What an outward draft's edit in Inbox changes, each left out kept.
struct OutwardEdit<'a> {
    to: Option<&'a [String]>,
    cc: Option<&'a [String]>,
    subject: Option<&'a str>,
    body: Option<&'a str>,
    remove: Option<&'a [usize]>,
}

/// An outward draft the member changed in Inbox before saying yes: its
/// recipients, subject and body as he left them, held to the checks it was
/// raised under, and attachments taken out by their place in its list
/// (never one added, nor any id named: what it carries is the asker's).
/// On an answered ask too, while the draft is asked and unanswered, as
/// [`answer_part`] takes its late yes.
/// The member's alone, never Hive's nor the owner's assistant thread's.
fn edit_outward_draft(ctx: &mut Ctx, a: &AskEdit, edit: OutwardEdit<'_>) -> R<Output> {
    let member = ctx.member("ask.edit")?;
    let mut ask: Ask = ctx.need(a.ask.as_str())?;
    if let Some(hive) = &ask.for_hive {
        return not_allowed(format!("this ask is for Hive, in {hive}"));
    }
    if ask.to.as_ref().is_some_and(|to| *to != member) {
        return not_allowed("this ask is for another member");
    }
    if ask.state == AskState::Withdrawn {
        return conflict("the ask was withdrawn");
    }
    let Some(index) = ask.parts.iter().position(|p| p.id == a.part) else {
        return invalid(format!("the ask has no part `{}`", a.part));
    };
    if !ask.part_is_active(&a.part) {
        return not_asked(&a.part);
    }
    if ask.parts[index].answer.is_some() {
        return conflict("that draft is answered already: take the answer back first");
    }
    if a.expect_rev.is_some_and(|seen| ask.parts[index].changed_rev() > seen) {
        return conflict(EDITED_UNDER_YOU);
    }
    if edit.to.is_none() && edit.cc.is_none() && edit.subject.is_none() && edit.body.is_none() && edit.remove.is_none() {
        return invalid("say what changes: `to`, `cc`, `subject`, `body` or `remove_attachments`");
    }
    let PartSpec::OutwardDraft { to, cc, subject, body, attachments, .. } = &mut ask.parts[index].spec else {
        return invalid("only an outward draft is edited this way");
    };
    let trimmed = |list: &[String]| list.iter().map(|r| r.trim().to_owned()).collect::<Vec<_>>();
    let new_to = edit.to.map(trimmed).unwrap_or_else(|| to.clone());
    let new_cc = edit.cc.map(trimmed).unwrap_or_else(|| cc.clone());
    let new_subject = edit.subject.map(|s| s.trim().to_owned()).unwrap_or_else(|| subject.clone());
    // A body keeps its own lines and spacing: only its ends are trimmed.
    let new_body = edit.body.map(|b| b.trim().to_owned()).unwrap_or_else(|| body.clone());
    let wrong = outward_draft_wrong(&new_to, &new_cc, &new_subject, &new_body);
    if !wrong.is_empty() {
        return invalid(format!("an outward draft needs {}", wrong.join("; ")));
    }
    let mut new_attachments = attachments.clone();
    if let Some(remove) = edit.remove {
        if remove.len() > OUTWARD_ATTACHMENTS_MOST {
            return invalid(format!("an outward draft carries at most {OUTWARD_ATTACHMENTS_MOST} attachments"));
        }
        let mut places: Vec<usize> = remove.to_vec();
        places.sort_unstable();
        places.dedup();
        if let Some(out) = places.iter().find(|at| **at >= attachments.len()) {
            return invalid(format!("no attachment at {out}: this draft carries {} (counted from 0)", attachments.len()));
        }
        for at in places.into_iter().rev() {
            new_attachments.remove(at);
        }
    }
    if *to == new_to && *cc == new_cc && *subject == new_subject && *body == new_body && *attachments == new_attachments {
        return Ok(Output::Skipped { reason: "it says that already".into() });
    }
    let removed = attachments.len() - new_attachments.len();
    *to = new_to;
    *cc = new_cc;
    *subject = new_subject;
    *body = new_body;
    *attachments = new_attachments;
    // Never its `updated_rev`: that is the asker's rewrite. Its own
    // revision holds an answer or edit made against the draft before it.
    ask.parts[index].edited_by_member = true;
    ask.parts[index].edited_rev = Some(ctx.rev);
    ctx.put(&mut ask)?;
    ctx.emit(EventKind::AskEdited, ctx::row_ref(&ask), json!({ "part": a.part, "patch": "outward_draft", "attachments_removed": removed }));
    Ok(Output::Done)
}

/// A draft's messages, rewritten by the member (or the owner's assistant
/// thread for him): the yes then sends exactly these.
fn edit_draft(ctx: &mut Ctx, a: &AskEdit, messages: &[String]) -> R<Output> {
    let mut ask: Ask = ctx.need(a.ask.as_str())?;
    members_or_assistants(ctx, "ask.edit", Some(&ask))?;
    if ask.state != AskState::Open {
        return conflict("the ask is answered or withdrawn");
    }
    let Some(index) = ask.parts.iter().position(|p| p.id == a.part) else {
        return invalid(format!("the ask has no part `{}`", a.part));
    };
    if ask.parts[index].answer.is_some() {
        return conflict("that draft is answered already: take the answer back first");
    }
    // Rewritten by its asker since it was read: edited as it is now.
    if a.expect_rev.is_some_and(|seen| ask.parts[index].updated_rev > seen) {
        return conflict(EDITED_UNDER_YOU);
    }
    let messages: Vec<String> = messages.iter().map(|m| m.trim().to_owned()).collect();
    if messages.is_empty() || messages.iter().any(|m| m.is_empty()) {
        return invalid("every message has words in it");
    }
    if messages.len() > DRAFT_MESSAGES_MOST {
        return invalid(format!("a draft is sent as at most {DRAFT_MESSAGES_MOST} messages"));
    }
    let PartSpec::Draft {
        text,
        messages: kept,
        ..
    } = &mut ask.parts[index].spec
    else {
        return invalid("only a draft is edited");
    };
    let joined = messages.join(DRAFT_BETWEEN);
    let split = if messages.len() > 1 { messages } else { Vec::new() };
    if *text == joined && *kept == split {
        return Ok(Output::Skipped {
            reason: "it says that already".into(),
        });
    }
    let count = split.len().max(1);
    *text = joined;
    *kept = split;
    // A folded message no longer says what the drafts say.
    ask.combined = None;
    ctx.put(&mut ask)?;
    ctx.emit(
        EventKind::AskEdited,
        ctx::row_ref(&ask),
        json!({ "part": a.part, "messages": count }),
    );
    Ok(Output::Done)
}

/// Refused when a part was rewritten by its asker after it was read.
const EDITED_UNDER_YOU: &str = "this part was updated while you were editing it: review the new wording and edit it again";

/// Refused for a patch that does not fit the proposal it is sent to.
const NOT_EDITED_SO: &str = "this proposal is not edited in Inbox that way: its patch is of another kind";

/// Refused for a proposal no patch edits.
const NOT_EDITED: &str = "this proposal is not edited in Inbox: answer it, or answer in words";

/// The most characters a role's "When to use" holds when edited in Inbox.
const ROLE_TEXT_MOST: usize = 4_000;
/// The most characters an outcome's first statement holds when edited.
const STATEMENT_MOST: usize = 4_000;

/// What a proposal says in words and shows, once edited.
struct Reshown {
    of: ChangeOf,
    before: String,
    after: String,
    blocks: Vec<ReviewBlock>,
    /// The kind of patch, for the event.
    kind: &'static str,
}

/// A proposal (a `change` part) the member changed in Inbox before saying
/// yes: its fields as he left them, checked as the record checks them
/// where they are made (and, for what a thread asked, as that thread may
/// see), and its words and blocks shown anew. Never an id, a scope, what a
/// role picks up or may use, a routine's programs, nor a secret: only what
/// [`ProposalPatch`] names.
fn edit_proposal(ctx: &mut Ctx, a: &AskEdit, after: Option<&str>, proposal: Option<&ProposalPatch>) -> R<Output> {
    let member = ctx.member("ask.edit")?;
    let mut ask: Ask = ctx.need(a.ask.as_str())?;
    if let Some(hive) = &ask.for_hive {
        return not_allowed(format!("this ask is for Hive, in {hive}"));
    }
    if ask.to.as_ref().is_some_and(|to| *to != member) {
        return not_allowed("this ask is for another member");
    }
    if ask.state != AskState::Open {
        return conflict("the ask is answered or withdrawn");
    }
    let Some(index) = ask.parts.iter().position(|p| p.id == a.part) else {
        return invalid(format!("the ask has no part `{}`", a.part));
    };
    if !ask.part_is_active(&a.part) {
        return not_asked(&a.part);
    }
    if ask.parts[index].answer.is_some() {
        return conflict("that part is answered already: take the answer back first");
    }
    if a.expect_rev.is_some_and(|seen| ask.parts[index].updated_rev > seen) {
        return conflict(EDITED_UNDER_YOU);
    }
    if after.is_none() && proposal.is_none() {
        return invalid("say what changes: the words `after`, or the `proposal`'s fields");
    }
    let PartSpec::Change { of: Some(of), before, .. } = ask.parts[index].spec.clone() else {
        return invalid("only a proposal (a `change` part) is edited this way; a draft's words are `messages`");
    };
    let shown = reshown(ctx, &ask, index, of, before, after, proposal)?;
    let spec = PartSpec::Change { of: Some(shown.of), before: shown.before, after: shown.after };
    let blocks = super::native_ask_blocks::fit(shown.blocks);
    let part = &mut ask.parts[index];
    if part.spec == spec && part.blocks == blocks {
        return Ok(Output::Skipped { reason: "it says that already".into() });
    }
    part.spec = spec;
    part.blocks = blocks;
    // Never its `updated_rev`: that is the asker's rewrite, which an
    // answer given after this edit is still checked against.
    part.edited_by_member = true;
    super::setting::later_reshown(ctx, &mut ask, index)?;
    ctx.put(&mut ask)?;
    ctx.emit(EventKind::AskEdited, ctx::row_ref(&ask), json!({ "part": a.part, "patch": shown.kind }));
    Ok(Output::Done)
}

/// The words of a rule, from `after` or a `rule` patch, never both.
fn rule_words(after: Option<&str>, proposal: Option<&ProposalPatch>) -> R<String> {
    let text: &str = match (after, proposal) {
        (Some(_), Some(_)) => return invalid("give the rule's words once: `after` or a `rule` proposal"),
        (Some(text), None) => text,
        (None, Some(ProposalPatch::Rule { text })) => text,
        _ => return invalid(NOT_EDITED_SO),
    };
    let text = text.trim();
    named(text, "a rule's text")?;
    if text.chars().count() > EDIT_TEXT_MOST {
        return invalid(format!("a rule's text is at most {EDIT_TEXT_MOST} characters"));
    }
    Ok(text.to_owned())
}

/// A model the member picked for a role, a routine or a project: well
/// formed, and its harness, where named, one that runs it.
fn model_checked(ctx: &Ctx, model: &RoleModel) -> R<RoleModel> {
    if let Some(wrong) = model_wrong(model) {
        return invalid(format!("pick a model: {wrong}"));
    }
    model_picked(ctx, model)
}

/// One proposal edited: its `of`, words and blocks as they now read.
fn reshown(ctx: &mut Ctx, ask: &Ask, at: usize, of: ChangeOf, before: String, after: Option<&str>, proposal: Option<&ProposalPatch>) -> R<Reshown> {
    match of {
        // A rule's change asked in words: its words after.
        ChangeOf::Rule { rule } => {
            let text = rule_words(after, proposal)?;
            let blocks = super::native_ask_blocks::change_text(&before, &text);
            Ok(Reshown { of: ChangeOf::Rule { rule }, before, after: text, blocks, kind: "rule" })
        }
        ChangeOf::Outcome { title: was_title, statement: was_statement } => {
            let (Some(ProposalPatch::Outcome { title, statement }), None) = (proposal, after) else {
                return invalid(NOT_EDITED_SO);
            };
            let title = title.as_deref().map(|t| t.trim().to_owned()).unwrap_or(was_title);
            named(&title, "an outcome's title")?;
            let statement = statement.as_deref().map(|s| s.trim().to_owned()).unwrap_or(was_statement);
            if statement.chars().count() > STATEMENT_MOST {
                return invalid(format!("an outcome's statement is at most {STATEMENT_MOST} characters"));
            }
            // As `outcome.propose` says it: the statement, else the title.
            let words = if statement.trim().is_empty() { title.clone() } else { statement.clone() };
            let discussion = match &ask.thread {
                Some(thread) => ctx.get::<Thread>(thread.as_str())?,
                None => None,
            };
            let project = match discussion.as_ref().and_then(|d| d.project.as_ref()) {
                Some(project) => ctx.get::<Project>(project.as_str())?.map(|p| p.name).unwrap_or_default(),
                None => String::new(),
            };
            let from = discussion.as_ref().map(|d| d.title.clone()).unwrap_or_default();
            let blocks = super::native_ask_blocks::outcome(&project, &title, &statement, &from);
            let said = super::setting::outcome_title(&title);
            let own = discussion.and_then(|d| d.project);
            let blocks = super::setting::header_kept(ctx, ask, at, said, own.as_ref(), blocks)?;
            Ok(Reshown { of: ChangeOf::Outcome { title, statement }, before, after: words, blocks, kind: "outcome" })
        }
        ChangeOf::Routine { routine } => {
            let (Some(ProposalPatch::Routine { name, prompt, model, clear_model }), None) = (proposal, after) else {
                return invalid(NOT_EDITED_SO);
            };
            let mut routine = *routine;
            if let Some(name) = name {
                named(name, "a routine's name")?;
                routine.name = name.trim().to_owned();
            }
            if model.is_some() && *clear_model {
                return invalid("pick a model or clear it, not both");
            }
            // A project's routine runs as its Hive, on the Hive's model.
            if (model.is_some() || *clear_model) && matches!(routine.scope, Scope::Project { .. }) {
                return invalid("a project's routine runs as its Hive, on Hive's model: change the Hive's model instead");
            }
            let picked = match model {
                Some(m) => Some(model_checked(ctx, m)?),
                None => None,
            };
            if prompt.is_some() || model.is_some() || *clear_model {
                let RoutineDoes::Turn { text, model: run_model, harness, effort, speed, .. } = &mut routine.does else {
                    return invalid("this routine runs a program, not a prompt: its program is never edited in Inbox");
                };
                if let Some(prompt) = prompt {
                    let prompt = prompt.trim();
                    named(prompt, "a routine's prompt")?;
                    if prompt.chars().count() > EDIT_TEXT_MOST {
                        return invalid(format!("a routine's prompt is at most {EDIT_TEXT_MOST} characters"));
                    }
                    *text = prompt.to_owned();
                }
                if model.is_some() || *clear_model {
                    *run_model = picked.as_ref().map(|m| m.model.clone());
                    *harness = picked.as_ref().and_then(|m| m.harness.clone());
                    *effort = picked.as_ref().and_then(|m| m.effort.clone());
                    *speed = picked.and_then(|m| m.speed);
                }
            }
            let (after, blocks) = super::routine::reshown_proposal(ctx, ask, at, &routine)?;
            Ok(Reshown { of: ChangeOf::Routine { routine: Box::new(routine) }, before, after, blocks, kind: "routine" })
        }
        ChangeOf::Setting { command } => {
            let (command, kind) = setting_edited(ctx, ask, at, *command, after, proposal)?;
            let (before, after, blocks) = super::setting::reshown(ctx, ask, at, &command)?;
            Ok(Reshown { of: ChangeOf::Setting { command: Box::new(command) }, before, after, blocks, kind })
        }
        ChangeOf::ProjectSetup { setup, sealed_origin, .. } => {
            let (Some(ProposalPatch::ProjectSetup(patch)), None) = (proposal, after) else {
                return invalid(NOT_EDITED_SO);
            };
            let next = patch.applied_to(&setup);
            let asker = ask.thread.clone().or_else(|| match &ask.raised.by {
                Actor::Thread { thread } => Some(thread.clone()),
                _ => None,
            });
            super::project::setup_checked(ctx, &next, asker.as_ref(), sealed_origin)?;
            let (after, blocks) = super::project::setup_shown(&next, sealed_origin);
            Ok(Reshown { of: ChangeOf::ProjectSetup { setup: Box::new(next), sealed_origin, made: None, setup_thread: None }, before, after, blocks, kind: "project_setup" })
        }
        ChangeOf::Memory { .. } | ChangeOf::Role { .. } => invalid(NOT_EDITED),
    }
}

/// A setting a thread asked to change, with the member's edit on it: only
/// a role made or changed, a rule added or changed, or a new project, and
/// only their fields a person reads. Its id, scope, what a role picks up,
/// may use or may decide, its fallbacks and how much it asks first are
/// never touched. The source it asked for stays with another model or
/// harness he picks only where it serves that too, as the thread that asked
/// may name it (`account::source_still_runs`); else it goes, and the thread
/// is told none is named ([`edited_summary`]).
fn setting_edited(ctx: &Ctx, ask: &Ask, at: usize, command: Command, after: Option<&str>, proposal: Option<&ProposalPatch>) -> R<(Command, &'static str)> {
    let asker = super::setting::asking_thread(ask);
    match (command, proposal) {
        (Command::RuleAdd(mut a), _) => {
            a.text = rule_words(after, proposal)?;
            Ok((Command::RuleAdd(a), "rule"))
        }
        (Command::RuleEdit(mut a), _) => {
            a.text = Some(rule_words(after, proposal)?);
            Ok((Command::RuleEdit(a), "rule"))
        }
        (_, _) if after.is_some() => invalid("a setting's words follow its fields: edit them in `proposal`"),
        (Command::RoleCreate(mut a), Some(ProposalPatch::Role { name, model, clear_model, at_once, clear_at_once, text })) => {
            let edit = role_edit(ctx, name, model, *clear_model, *at_once, *clear_at_once, text)?;
            if let Some(name) = edit.name {
                a.name = name;
            }
            if let Some(text) = edit.text {
                a.text = text;
            }
            match edit.model {
                Some(Some(model)) => {
                    let same = runs_the_same((&a.model, &a.harness), (&Some(model.model.clone()), &model.harness));
                    if let Some(source) = a.source.take() {
                        a.source = if same { Some(source) } else { super::account::source_still_runs(ctx, asker.as_ref(), model.harness.as_deref(), Some(&model.model), &source)? };
                    }
                    a.model = Some(model.model);
                    a.harness = model.harness;
                    a.effort = model.effort;
                    a.speed = model.speed;
                }
                Some(None) => (a.model, a.harness, a.source, a.effort, a.speed) = (None, None, None, None, None),
                None => {}
            }
            if let Some(at_once) = edit.at_once {
                a.at_once = at_once;
            }
            Ok((Command::RoleCreate(a), "role"))
        }
        (Command::RoleUpdate(mut a), Some(ProposalPatch::Role { name, model, clear_model, at_once, clear_at_once, text })) => {
            let edit = role_edit(ctx, name, model, *clear_model, *at_once, *clear_at_once, text)?;
            if edit.name.is_some() {
                a.name = edit.name;
            }
            if let Some(text) = edit.text {
                a.text = Some(text);
                a.clear.retain(|f| *f != RoleField::Text);
            }
            let fields = [RoleField::Model, RoleField::Harness, RoleField::Effort];
            match edit.model {
                Some(Some(model)) => {
                    // What the change leaves out is as the role has it, after
                    // the changes to it before this one in the same ask.
                    let role = match super::setting::role_so_far(ctx, ask, at, &a.role)? {
                        Some(role) => role,
                        None => ctx.need::<Role>(a.role.as_str())?,
                    };
                    let asked = |given: &Option<String>, field: RoleField, had: &Option<String>| match given {
                        None if !a.clear.contains(&field) => had.clone(),
                        given => given.clone(),
                    };
                    let was = (asked(&a.model, RoleField::Model, &role.model), asked(&a.harness, RoleField::Harness, &role.harness));
                    let harness = model.harness.clone().or_else(|| role.harness.clone());
                    let same = runs_the_same((&was.0, &was.1), (&Some(model.model.clone()), &harness));
                    let serves = |source: &str| super::account::source_still_runs(ctx, asker.as_ref(), harness.as_deref(), Some(&model.model), source);
                    let named = match a.source.take().filter(|source| !source.trim().is_empty()) {
                        Some(source) if same => Some(source),
                        Some(source) => serves(&source)?,
                        None => None,
                    };
                    // The source it names, else the one a change to this role
                    // before it in the same ask puts it on, unless this one
                    // clears it: his pick never takes that back unsaid
                    // either. That one is left to be worked out from the
                    // change before (`setting::carries_source`), or named
                    // empty where it does not serve his pick, so a later
                    // edit to one it serves has it again. Named empty, it
                    // leaves that one behind and nothing else: with that
                    // change said no to, the role keeps its own source
                    // (`setting::source_as_made`).
                    a.source = match (named, super::setting::source_before_edit(ask, at, &a.role)) {
                        (None, Some(before)) if !a.clear.contains(&RoleField::Source) && serves(&before)?.is_none() => Some(String::new()),
                        (named, _) => named,
                    };
                    a.clear.retain(|f| !fields.contains(f));
                    // Picked with no effort or no speed, it runs at its
                    // model's own and at `standard`: what the role had is
                    // emptied, never left on a model he picked without it.
                    if model.effort.is_none() {
                        a.clear.push(RoleField::Effort);
                    }
                    a.model = Some(model.model);
                    a.harness = model.harness;
                    a.effort = model.effort;
                    a.speed = Some(model.speed.unwrap_or_default());
                }
                Some(None) => {
                    // Its source and its speed go with its model: the speed
                    // `standard` again.
                    (a.model, a.harness, a.source, a.effort, a.speed) = (None, None, None, None, Some(String::new()));
                    for field in fields {
                        if !a.clear.contains(&field) {
                            a.clear.push(field);
                        }
                    }
                }
                None => {}
            }
            match edit.at_once {
                Some(Some(n)) => {
                    a.at_once = Some(n);
                    a.clear.retain(|f| *f != RoleField::AtOnce);
                }
                Some(None) => {
                    a.at_once = None;
                    if !a.clear.contains(&RoleField::AtOnce) {
                        a.clear.push(RoleField::AtOnce);
                    }
                }
                None => {}
            }
            Ok((Command::RoleUpdate(a), "role"))
        }
        (Command::ProjectCreate(mut a), Some(ProposalPatch::ProjectCreate { name, icon, hive, workhorse })) => {
            if let Some(name) = name {
                named(name, "a project's name")?;
                a.name = name.trim().to_owned();
            }
            if let Some(icon) = icon {
                super::project::icon_ok(icon.as_ref())?;
                a.icon = icon.clone();
            }
            if let Some(hive) = hive {
                a.hive = Some(model_checked(ctx, hive)?);
            }
            if let Some(workhorse) = workhorse {
                a.workhorse = Some(model_checked(ctx, workhorse)?);
            }
            Ok((Command::ProjectCreate(a), "project_create"))
        }
        _ => invalid(NOT_EDITED),
    }
}

/// Whether a model and its harness are the ones a source was asked for,
/// the harness however it is written: it stays with them as it was asked
/// for, and with any other only where it serves that too.
fn runs_the_same(was: (&Option<String>, &Option<String>), now: (&Option<String>, &Option<String>)) -> bool {
    let harness = |name: &Option<String>| name.as_deref().map(pill_proto::api::harness_id);
    was.0 == now.0 && harness(was.1) == harness(now.1)
}

/// A role's fields as the member edited them, checked: each `Some` is a
/// change, and an inner `None` clears it.
struct RoleEdit {
    name: Option<String>,
    text: Option<String>,
    model: Option<Option<RoleModel>>,
    at_once: Option<Option<u32>>,
}

fn role_edit(ctx: &Ctx, name: &Option<String>, model: &Option<RoleModel>, clear_model: bool, at_once: Option<u32>, clear_at_once: bool, text: &Option<String>) -> R<RoleEdit> {
    if model.is_some() && clear_model {
        return invalid("pick a model or clear it, not both");
    }
    if at_once.is_some() && clear_at_once {
        return invalid("set how many run at once or clear it, not both");
    }
    if at_once == Some(0) {
        return invalid("at least one runs at once: clear it for no limit");
    }
    let name = match name {
        Some(name) => {
            named(name, "a role's name")?;
            Some(name.trim().to_owned())
        }
        None => None,
    };
    let text = match text {
        Some(text) if text.chars().count() > ROLE_TEXT_MOST => return invalid(format!("a role's \"When to use\" is at most {ROLE_TEXT_MOST} characters")),
        Some(text) => Some(text.trim().to_owned()),
        None => None,
    };
    let model = match (model, clear_model) {
        (Some(model), _) => Some(Some(model_checked(ctx, model)?)),
        (None, true) => Some(None),
        (None, false) => None,
    };
    let at_once = match (at_once, clear_at_once) {
        (Some(n), _) => Some(Some(n)),
        (None, true) => Some(None),
        (None, false) => None,
    };
    Ok(RoleEdit { name, text, model, at_once })
}

/// Takes merged drafts back out, each into its own ask, as it was raised.
/// The first draft always stays: the ask is the one it was raised in.
pub(crate) fn split(ctx: &mut Ctx, a: &AskSplit) -> R<Output> {
    not_a_views(ctx, "ask.split")?;
    let mut ask: Ask = ctx.need(a.ask.as_str())?;
    let member = members_or_assistants(ctx, "ask.split", Some(&ask))?;
    if ask.state != AskState::Open {
        return conflict("the ask is answered or withdrawn");
    }
    if ask.merged.len() < 2 {
        return invalid("nothing was merged into this ask");
    }
    // A draft whose thread is gone stays in the ask, as `merge_target`
    // never merges one: whose it was is not known. Alone, one on no item of
    // a project would be placed at Home (`derive::ask_place` reads a gone
    // thread's project as none), out of its project and its pause's hold.
    // One on a project's item would be placed there, but be an open ask of
    // a removed thread, which removing the thread withdraws
    // (`run::remove_alone`). So does one naming an item whose owner was
    // removed since the ask was raised, which `merge_target` never merges
    // either: that owner's wall holds this ask, but not one raised now
    // (`setting::owner_since_removed`).
    let mut gone = Vec::new();
    let mut owner_gone = Vec::new();
    for merged in &ask.merged {
        if let Some(thread) = &merged.thread {
            if !ctx.exists(RowKind::Thread, thread.as_str())? {
                gone.push(merged.part.clone());
                continue;
            }
        }
        let closes = ask.parts.iter().find(|p| p.id == merged.part).and_then(|p| super::setting::draft_then(&p.spec));
        for item in merged.item.iter().chain(closes) {
            let Some(item) = ctx.get::<Item>(item.as_str())? else { continue };
            if super::setting::owner_since_removed(ctx, &ask, &item)?.is_some() {
                owner_gone.push(merged.part.clone());
                break;
            }
        }
    }
    let taking: Vec<MergedDraft> = match &a.part {
        // The ask is the first draft's own: its thread and item, who raised
        // it and in which turn, its files and pins. Without it, what is left
        // would still be answered to, and withdrawn with, the thread of the
        // draft taken out. Taking the others out parts them the same.
        Some(part) if ask.merged[0].part == *part => {
            return invalid(format!("`{part}` is the draft this ask was raised with: it stays, take the others out instead"))
        }
        Some(part) => match ask.merged.iter().find(|m| &m.part == part) {
            Some(_) if gone.contains(part) => {
                return conflict(format!("`{part}`'s thread is gone: it stays in this ask"))
            }
            Some(_) if owner_gone.contains(part) => {
                return conflict(format!("the thread that owed `{part}`'s item is gone: it stays in this ask"))
            }
            Some(one) => vec![one.clone()],
            None => return invalid(format!("`{part}` is not a merged draft of this ask")),
        },
        // The rest: every draft but the first whose threads are still there.
        None => {
            let rest: Vec<MergedDraft> = ask.merged[1..]
                .iter()
                .filter(|m| !gone.contains(&m.part) && !owner_gone.contains(&m.part))
                .cloned()
                .collect();
            if rest.is_empty() {
                return conflict(if owner_gone.is_empty() {
                    "every other draft's thread is gone: they stay in this ask"
                } else {
                    "every other draft's thread, or the one that owed its item, is gone: they stay in this ask"
                });
            }
            rest
        }
    };
    let mut asks = Vec::new();
    for merged in &taking {
        let index = ask
            .parts
            .iter()
            .position(|p| p.id == merged.part)
            .ok_or(())
            .or_else(|_| invalid(format!("`{}` is not a part of this ask", merged.part)))?;
        if ask.parts[index].answer.is_some() {
            return conflict(format!("`{}` is answered already", merged.part));
        }
        let mut part = ask.parts.remove(index);
        ask.merged.retain(|m| m.part != merged.part);
        // Split out, it reads with the context it was raised with (a merge
        // made before that was kept: the merged ask's).
        let context = if merged.context.trim().is_empty() { ask.brief.context.clone() } else { merged.context.clone() };
        part.id = "p1".into();
        let id: AskId = ctx.id();
        // Raised now, but a thread's draft is still that thread's ask, not
        // the splitter's, so its asker and its Hive may still change it
        // (`update`) and a check-in names it to refresh
        // (`check_in::asks_to_refresh`). By the thread it is for: one that
        // raised it in that thread's name is no draft's thread, so the merge
        // kept none (`merge_target`). Any other draft (the member's, a
        // View's, one merged before this was kept) is the member's who split
        // it, or whom the owner's assistant split it for: never the
        // assistant thread's, which would make it an agent's to change. Who
        // split it is said by the events' actor.
        let by = match (merged.by_thread, &merged.thread) {
            (true, Some(thread)) => Actor::Thread { thread: thread.clone() },
            _ => Actor::Member { member: member.clone() },
        };
        let raised = Stamp { by, at: ctx.now };
        let mut own = Ask {
            // Where the ask's words came from, its drafts' are said to have
            // come from too: none is told apart.
            retention_sources: ask.retention_sources.clone(),
            id,
            item: merged.item.clone(),
            thread: merged.thread.clone(),
            to: ask.to.clone(),
            for_hive: None,
            for_hive_sandbox: None,
            via: ask.via.clone(),
            title: ask.title.clone(),
            attachments: Vec::new(),
            blocking: false,
            gate: ask.gate.clone(),
            gates: ask.gates.clone(),
            state: AskState::Open,
            parts: vec![part],
            together: false,
            raised,
            withdrawn: None,
            held: None,
            surfaced_at: None,
            surfaced_rev: None,
            proved: Vec::new(),
            turn: None,
            // A draft raised by no thread on no item has nothing of its
            // own to read a project from: it stays in the ask's
            // (`derive::ask_place` keeps the one it is raised with), never
            // Home, where its project's pause would not hold it. Any other
            // draft is placed by its thread or its item, as raised alone.
            project: if merged.thread.is_none() && merged.item.is_none() { ask.project.clone() } else { None },
            behind: 0,
            own_rev: None,
            pinned_deliverables_count: 0,
            pins_rev: Revision::ZERO,
            rev: Revision::ZERO,
            created_rev: Revision::ZERO,
            brief: Brief { context, ..Brief::default() },
            merged: Vec::new(),
            combined: None,
            from: ask.from,
            on_channel: None,
            channel_prompt: None,
            blocks: Vec::new(),
            updates: Vec::new(),
            retired_parts: Vec::new(),
            record_raised: ask.record_raised,
            always_scope: None,
            from_routine: ask.from_routine.clone(),
        };
        (own.project, own.behind) = derive::ask_place(ctx.conn, &own)?;
        // Held as it would have been raised alone: by its own thread's
        // project, or the project it is shown in, when that one is paused
        // or stopped and does not keep its thread. Never the hold of the ask
        // it came from as such: that may be another project's (a draft
        // about another project's item, merged with this one), whose resume
        // would never find this ask, and a kept thread's draft asks now.
        let held_by = super::cascade::held_on_raise(ctx, &own)?;
        if held_by.is_some() {
            own.held = Some(ctx.now);
        }
        let raised = own.raised.at;
        mark_surfaced(&mut own, raised, ctx.rev);
        own.always_scope = derive::ask_always_scope(ctx.conn, &own)?;
        ctx.put(&mut own)?;
        ctx.emit(
            EventKind::AskRaised,
            ctx::row_ref(&own),
            json!({ "item": own.item, "to": own.to, "for_hive": null, "via": own.via, "blocking": false, "parts": ["draft"], "split_from": ask.id }),
        );
        if let Some(project) = held_by {
            ctx.emit(EventKind::AskHeld, ctx::row_ref(&own), json!({ "project": project }));
        }
        asks.push(own.id);
    }
    // What stays reads with its own drafts' contexts, where they were kept.
    if ask.merged.iter().any(|m| !m.context.trim().is_empty()) {
        ask.brief.context = joined_contexts(ask.merged.iter().map(|m| m.context.as_str()));
    }
    if ask.merged.len() < 2 {
        ask.merged.clear();
        ask.together = false;
    }
    ask.combined = None;
    (ask.project, ask.behind) = derive::ask_place(ctx.conn, &ask)?;
    ask.always_scope = derive::ask_always_scope(ctx.conn, &ask)?;
    ctx.put(&mut ask)?;
    ctx.emit(
        EventKind::AskSplit,
        ctx::row_ref(&ask),
        json!({ "parts": taking.iter().map(|m| &m.part).collect::<Vec<_>>(), "asks": asks }),
    );
    Ok(Output::Split { asks })
}

/// The Hive thread an ask of `thread` goes to, or `None` when `thread`
/// asks the member itself: it is a Hive thread, or a thread outside any
/// project that no thread started. In a project, a hidden check-in of its
/// Hive, told of the question ([`crate::hub::tell_hive`]): never the
/// discussion that started it, nor an outcome's keeper (HM-1).
///
/// It tells that Hive, so `raise` calls it only for an ask already known
/// to be Hive's. An ask that is the member's looks up its `via` with
/// `hive_passed`, which tells nobody.
///
/// A thread that straddles a sealed wall asks the member too (`None`): one
/// whose work its project's Hive does not see (`hive_sees`, both ways: an
/// open project's thread under a sealed parent, a sealed project's thread
/// under an open one), and one outside projects whose work its top thread
/// does not see (`top_sees`; a helper outside projects under a helper
/// moved into a sealed project, started by the owner's open assistant, or
/// one under a sealed top whose parent is an open project's). Nothing of
/// it is named across the wall, and its ask is never left with a thread
/// that would then find no ask there.
///
/// An ask about one of the project's own items the project's work sees
/// (`item`, else the item the asker was dispatched on, its origin's
/// scope) is told as that item's (`ReactionScope::Item`), so it folds into
/// the same hidden worker the item's other news (`item_stuck`, a wake)
/// reaches, never a second, project-wide check-in racing it.
///
/// The one thread told instead of a check-in is the Hive thread, never a
/// member's discussion, that started the asker and waits on it to be told
/// when it is blocked (`run::hive_waiting_on`): the ask (`ask`) is its.
/// Woken on it as the asker's block and a check-in opened for it too, two of
/// Hive's would work on one question.
fn hive_above(ctx: &mut Ctx, thread: &ThreadId, item: Option<&Item>, ask: &AskId, jobs: &[&JobStart]) -> R<Option<ThreadId>> {
    let row: Thread = ctx.need(thread.as_str())?;
    let Some(project) = row.project.clone() else {
        // Outside a project the thread at the top asks the member.
        return top_seeing(ctx, &row);
    };
    let project_row: Project = ctx.need(project.as_str())?;
    if may::hive(ctx, &project_row, &row)? {
        return Ok(None);
    }
    // A thread whose work spans a sealed compartment its project's Hive
    // does not see (an open project's thread under a parent moved into a
    // sealed project) asks the member: its project's Hive is never told of
    // it, so nothing of it is named across the wall, and the ask is never
    // left with a Hive that could not answer it.
    if !hive_sees(ctx, &project, &row)? {
        return Ok(None);
    }
    let why = format!(
        "{}{}",
        crate::hub::QUESTION_FROM,
        if row.title.is_empty() {
            row.id.to_string()
        } else {
            super::assistant::title_for(ctx.conn, &Actor::Hub, &row)?
        }
    );
    if let Some(parent) = super::run::hive_waiting_on(ctx, &project_row, &row, item, jobs)? {
        super::run::tell_waiting_hive(ctx, &parent, &row, ask, &why)?;
        return Ok(Some(parent.id));
    }
    let about = match asked_item(ctx, &project, &row, item)? {
        Some(item) => ctx::row_ref(&item),
        None => ctx::row_ref(&row),
    };
    crate::hub::tell_hive(ctx, &project, about, &why)
}

/// The item of `project` an ask from `row` is about, for `hive_above` to
/// tell it as that item's: `item` when named, else the item `row` was
/// dispatched on (its origin's scope) while that is still `row`'s: owed,
/// and claimed by or owed by `row`. A closed or dropped origin item, or
/// one reclaimed away from it, falls back to the project's telling, never
/// waking that item's stale worker. Only one of `project`'s own items its
/// work sees (`hub::seen_by_project_work`), so no item across a sealed
/// wall, nor one of another project, names the worker told.
fn asked_item(ctx: &Ctx, project: &ProjectId, row: &Thread, item: Option<&Item>) -> R<Option<Item>> {
    let found = match item {
        Some(item) => Some(item.clone()),
        None => match row.origin.hub_scope() {
            Some(ReactionScope::Item { item }) => ctx.get::<Item>(item.as_str())?.filter(|found| {
                found.state.owed() && (found.claim.as_ref().is_some_and(|c| c.thread == row.id) || found.thread.as_ref() == Some(&row.id))
            }),
            _ => None,
        },
    };
    let Some(found) = found else {
        return Ok(None);
    };
    if found.project.as_ref() != Some(project) || !crate::hub::seen_by_project_work(ctx, project, &found, &mut None)? {
        return Ok(None);
    }
    Ok(Some(found))
}

/// Whether `project`'s Hive may take `row`'s asks: `row` is a thread of
/// work, not one of the conversations the assistant holds from work (the
/// owner's assistant, a thread of his, a contact's: `assistant::Owners::
/// whose`), and no project a side of `row`'s work is in
/// (`reach::reaching`) is in a sealed compartment the project's own work
/// does not see. The asker's half of what `setting::hive_sees_ask` (and
/// `Viewer::ask_seen`) puts to a Hive answering the ask, so no ask of
/// `row`'s is routed to, or through, a Hive that would then find no ask
/// there (`hive_above`, `hive_passed`, `hive_of_other_project`, `hand_on`).
fn hive_sees(ctx: &Ctx, project: &ProjectId, row: &Thread) -> R<bool> {
    if super::assistant::Owners::of(ctx.conn)?.whose(row)? != super::assistant::Whose::Work {
        return Ok(false);
    }
    let work = super::reach::of_work(ctx, Some(project))?;
    walls_seen(ctx, &work, row)
}

/// Whether work `viewer` sees `row`'s work (`reach::reaching`, every side
/// of it): `sees_thread`, both ways across a sealed wall. Work outside
/// every sealed compartment sees no thread with a side in one; work wholly
/// inside one sees only threads wholly inside it, never an open one, nor
/// a straddler, which no work sees.
pub(crate) fn walls_seen(ctx: &Ctx, viewer: &Reaching, row: &Thread) -> R<bool> {
    Ok(sees_thread(viewer, &super::reach::reaching(ctx, row)?))
}

/// Whether thread `top` sees `row`'s work, as a Hive thread must
/// (`hive_sees`), by `top`'s own work rather than a project's.
fn top_sees(ctx: &Ctx, top: &Thread, row: &Thread) -> R<bool> {
    let work = super::reach::reaching(ctx, top)?;
    walls_seen(ctx, &work, row)
}

/// The thread at the top of `row`'s starters (`top_thread`) when it sees
/// `row`'s work (`top_sees`); else `None`, so the ask of a thread outside
/// projects that straddles a sealed wall goes to the member.
fn top_seeing(ctx: &Ctx, row: &Thread) -> R<Option<ThreadId>> {
    let Some(top) = top_thread(ctx, row)? else {
        return Ok(None);
    };
    let Some(top_row) = ctx.get::<Thread>(top.as_str())? else {
        return Ok(None);
    };
    Ok(top_sees(ctx, &top_row, row)?.then_some(top))
}

/// The thread that started `thread`: its parent, or the thread it came
/// from.
fn starter(thread: &Thread) -> Option<ThreadId> {
    match (&thread.parent, &thread.origin) {
        (Some(parent), _) => Some(parent.thread.clone()),
        (None, ThreadOrigin::Thread { thread }) => Some(thread.clone()),
        _ => None,
    }
}

/// The thread at the top of `row`'s starters, or `None` when nothing
/// started it, or the top one is archived: an archived thread never takes
/// a turn for an ask, so its helpers ask the member instead of an ask
/// waiting on it (`hive_above`, `hive_passed`).
fn top_thread(ctx: &Ctx, row: &Thread) -> R<Option<ThreadId>> {
    let mut at = starter(row);
    let mut top = None;
    for _ in 0..16 {
        let Some(id) = at.take() else { break };
        let Some(up) = ctx.get::<Thread>(id.as_str())? else {
            break;
        };
        at = starter(&up);
        top = Some(up);
    }
    Ok(top.filter(|up| up.state != ThreadState::Archived).map(|up| up.id))
}

/// The Hive thread an ask that is the member's passes through (`via`).
/// That is any ask `raise` routes to the member: one addressed to a
/// member (`to`), one with a part only the member answers, the ask of a
/// gate the member decides, a reader's leave to act, or a job no Hive may
/// decide. It is looked up without telling the thread, waking it or
/// opening a discussion: up the asker's starters to the first live Hive thread of
/// its project (outside a project, the thread at the top). `None` when
/// there is none, the asker is Hive, or the ask is about an item of another
/// project (`other_project`): no thread of that project's Hive is looked up
/// for it, an outcome's keeper no more than any (HM-1). `None` too for an
/// asker that straddles a sealed wall, as in `hive_above`: its project's
/// Hive does not see its work, or (outside projects) its top thread does
/// not.
fn hive_passed(ctx: &Ctx, thread: &ThreadId, other_project: Option<&Item>) -> R<Option<ThreadId>> {
    if other_project.is_some() {
        return Ok(None);
    }
    let row: Thread = ctx.need(thread.as_str())?;
    let Some(project) = &row.project else {
        return top_seeing(ctx, &row);
    };
    if !hive_sees(ctx, project, &row)? {
        return Ok(None);
    }
    let project: Project = ctx.need(project.as_str())?;
    if may::hive(ctx, &project, &row)? {
        return Ok(None);
    }
    let mut at = starter(&row);
    for _ in 0..16 {
        let Some(id) = at.take() else { break };
        let Some(up) = ctx.get::<Thread>(id.as_str())? else {
            break;
        };
        if up.state != ThreadState::Archived && may::hive(ctx, &project, &up)? {
            return Ok(Some(up.id));
        }
        at = starter(&up);
    }
    Ok(None)
}

/// Whether the Hive that a job ask of `thread` would go to may decide it.
/// `raise` settles this before any Hive thread is told, so a job that ends
/// up the member's never opens or wakes a check-in. Only `thread`'s own
/// project's Hive starts a job for it (`setting::hive_may_start`), so an
/// ask about another project's item (`across`) is the member's. Every
/// Hive thread holds its project's Hive role (`derive::is_hive`), so that
/// role decides for whichever check-in would be told (`setting::
/// hive_decides`): it must not only read, and its approvals must ask
/// nothing first. A job that touches a machine (`on_machine`) is never a
/// Hive's whose role runs in an Isolated VM, nor one's in a cloud sandbox
/// closed out of that machine: its yes could not start it (`job::check`,
/// `containment::hive_acts_for`), in step with `setting::hive_may_decide`.
fn hive_takes_job(ctx: &Ctx, thread: &ThreadId, across: Option<&ProjectId>, on_machine: bool) -> R<bool> {
    if across.is_some() {
        return Ok(false);
    }
    let row: Thread = ctx.need(thread.as_str())?;
    let Some(project) = &row.project else {
        return Ok(false);
    };
    let Some(role) = may::project_role(ctx, project, ProjectRole::Hive)? else {
        return Ok(false);
    };
    if on_machine && (super::targets::role_in_isolated_vm(ctx, project, &role.id)? || !super::containment::hive_acts_for(ctx, project, &role.id, thread)?) {
        return Ok(false);
    }
    let workspace = ctx.get::<Workspace>(WORKSPACE_KEY)?.map(|w| w.asks_first).unwrap_or_default();
    Ok(!role.reads_only && role.asks_first.unwrap_or(workspace) == AsksFirst::Nothing)
}

/// The Hive thread of another project that a thread's ask about one of
/// that project's items goes to: a hidden check-in of that project's Hive
/// (HM-1). `None` when that Hive does not see every sealed side of the
/// asker's work (`hive_sees`: a sealed thread, or one straddling a sealed
/// wall, asking about an open project's item): that Hive is never told of
/// it (no `Question from` names the asker across the wall), and the ask is
/// the member's. `None` too for an asker in a conversation the assistant
/// holds from work (the owner's assistant, a helper of it outside projects,
/// a contact's; `hive_sees`): that Hive would find no ask there
/// (`Viewer::ask_seen`), so it is never told of it, and the ask is the
/// member's. `None` as well for a project archived or gone, which has no
/// Hive to answer. Like `hive_above`, it tells that Hive, so it is called only
/// for an ask already known to be Hive's.
fn hive_of_other_project(ctx: &mut Ctx, project: &ProjectId, thread: &ThreadId, item: &Item) -> R<Option<ThreadId>> {
    let asker: Thread = ctx.need(thread.as_str())?;
    if !hive_sees(ctx, project, &asker)? {
        return Ok(None);
    }
    let from = match &asker.project {
        Some(own) => ctx
            .get::<Project>(own.as_str())?
            .map(|p| format!(" in {}", p.name))
            .unwrap_or_default(),
        None => String::new(),
    };
    let title = if asker.title.is_empty() { asker.id.to_string() } else { asker.title.clone() };
    crate::hub::tell_hive(
        ctx,
        project,
        ctx::row_ref(item),
        &format!("{}{title}{from}", crate::hub::QUESTION_FROM),
    )
}

/// Whether `thread` is a Hive thread of the ask's project (`ask.project`:
/// its item's, else its asker's, which is the project whose Hive it was
/// raised to). Outside a project only the thread it was raised to answers.
/// `deliverable.answer_review` reads it too, so whoever may answer an ask
/// says its review.
pub(super) fn hive_of_asks_project(ctx: &Ctx, ask: &Ask, thread: &ThreadId) -> R<bool> {
    let Some(project) = &ask.project else {
        return Ok(false);
    };
    let (Some(project), Some(row)) = (
        ctx.get::<Project>(project.as_str())?,
        ctx.get::<Thread>(thread.as_str())?,
    ) else {
        return Ok(false);
    };
    may::hive(ctx, &project, &row)
}

/// Whether `thread` is a Hive thread of the ask's project
/// (`hive_of_asks_project`) that sees the asker's work (`hive_sees`) and
/// the whole ask (`setting::hive_sees_ask`, as `Viewer::ask_seen` reads
/// it), the test `hand_on` applies. An ask with no asking thread, or whose
/// asker is gone, fails closed.
fn project_hive_sees(ctx: &Ctx, ask: &Ask, thread: &ThreadId) -> R<bool> {
    let Some(asker) = &ask.thread else {
        return Ok(false);
    };
    if !hive_of_asks_project(ctx, ask, thread)? {
        return Ok(false);
    }
    let (Some(project), Some(asker)) = (&ask.project, ctx.get::<Thread>(asker.as_str())?) else {
        return Ok(false);
    };
    Ok(hive_sees(ctx, project, &asker)? && super::setting::hive_sees_ask(ctx, project, ask)?)
}

/// Who answers an ask: the member (or the owner's assistant thread acting
/// for him, `owners_assistant_member`), or a Hive thread (the one it was
/// raised to, or another of the ask's project).
pub(crate) enum Answerer {
    Member(MemberId),
    Hive(ThreadId),
}

/// Records one answer on an ask that is already loaded; `coming` are those
/// the same step gives it next. Returns whether the ask became answered,
/// which the last of them decides.
#[allow(clippy::too_many_arguments)]
fn answer_part(
    ctx: &mut Ctx,
    ask: &mut Ask,
    part: &str,
    value: &AnswerValue,
    note: &str,
    noted: Noted<'_>,
    through: &str,
    who: &Answerer,
    expect: Option<Revision>,
    assistant: Option<&ThreadId>,
    coming: &[&OneAnswer],
) -> R<bool> {
    if ask.state == AskState::Withdrawn {
        return conflict("the ask was withdrawn");
    }
    let member = match (who, &ask.for_hive) {
        (Answerer::Member(_), Some(hive)) => {
            return not_allowed(format!("this ask is for Hive, in {hive}"))
        }
        // An ask that is the member's (in Inbox) is never Hive's to answer:
        // say so plainly, so a thread does not retry with `expect_rev` or
        // `through` as if lineage or revision were at fault.
        (Answerer::Hive(_), None) => {
            return match &ask.to {
                Some(to) => not_allowed(format!(
                    "member-only ask: this ask is for the member {to} (in Inbox), not Hive; a Hive thread cannot answer it — do not retry `ask_answer`"
                )),
                None => not_allowed(
                    "member-only ask: this ask is for the member (in Inbox), not Hive; a Hive thread cannot answer it — do not retry `ask_answer`",
                ),
            }
        }
        // The Hive thread it was raised to answers, and so may any other Hive
        // thread of the ask's project; another project's Hive may not.
        (Answerer::Hive(thread), Some(hive))
            if thread != hive && !hive_of_asks_project(ctx, ask, thread)? =>
        {
            return not_allowed(
                "a thread answers only an ask raised to its project's Hive by a thread under it",
            )
        }
        (Answerer::Member(member), None) => Some(member.clone()),
        (Answerer::Hive(_), Some(_)) => None,
    };
    if let Some(member) = &member {
        if ask.to.as_ref().is_some_and(|to| to != member) {
            return not_allowed("this ask is for another member");
        }
    }
    // An ask showing pinned files is answered where they can be seen: never
    // from a push notification's lock-screen buttons. Checked here, in the
    // same write as the answer, so a pin added a moment earlier still holds.
    if is_push_through(through) && ask_has_pinned_deliverables(ctx, &ask.id)? {
        return no(Rejected::pinned_push(PINNED_PUSH_REFUSED));
    }
    let value = as_taken(ask, part, value);
    let ask_ref = ctx::row_ref(&*ask);
    if ask.parts.iter().any(|p| p.id == part) && !ask.part_is_active(part) {
        return not_asked(part);
    }
    // `always` on a remote command asked under its machine's key
    // (`remote::always_part`): the member's own, never Hive's nor his
    // assistant thread's. It starts the command as a yes does and adds the
    // standing approval in the same step; the answer is kept as `always`,
    // so the card and the asker read it as given.
    let remote_always = match value {
        AnswerValue::Always { limits } if ask.parts.iter().find(|p| p.id == part).is_some_and(|p| super::remote::always_part(ask, &p.spec)) => {
            if member.is_none() || assistant.is_some() {
                return invalid("a standing approval for remote commands is the member's to give, in Inbox: answer `yes`, or raise your own ask to the member");
            }
            ask.gate.clone().map(|gate| (gate, limits.clone()))
        }
        _ => None,
    };
    let Some(slot) = ask.parts.iter_mut().find(|p| p.id == part) else {
        return invalid(format!("the ask has no part `{part}`"));
    };
    if slot.answer.is_some() {
        return conflict(format!(
            "part `{part}` is already answered; take the answer back first"
        ));
    }
    // Rewritten by its asker since it was read: answered as it is now.
    if expect.is_some_and(|seen| slot.changed_rev() > seen) {
        return conflict("this part was updated while you were answering: review the new wording and answer again");
    }
    // A change part takes a yes or a no; `always` on a remote command's
    // was weighed above (`remote::always_part`).
    if remote_always.is_none() {
        if let Err(why) = slot.spec.takes(value) {
            return invalid(why);
        }
    }
    // A lease is lent by the workspace's owner alone, as only the owner
    // unlocks, locks or revokes one (`lease_addressee_ok`): an ask with no
    // `to` is in every member's Inbox, so another member's yes is refused
    // here, before the vault's lock is told. It is lent only from a vault
    // unlocked, and only while that unlock lasts: never from one locked,
    // still unlocking or in error (fail closed), and never by the owner's
    // assistant thread.
    if let (PartSpec::SecretLease { vault_state, vault_unlocked_until, .. }, AnswerValue::Yes) = (&slot.spec, value) {
        if assistant.is_some() {
            return not_allowed("a secret's lease is approved by the member alone, in Inbox");
        }
        let owner = match &member {
            Some(member) => ctx.get::<Member>(member.as_str())?.is_some_and(|m| m.role == MemberRole::Owner && !m.revoked),
            None => false,
        };
        if !owner {
            return not_allowed(LEASE_OWNERS_OWN);
        }
        match vault_state {
            Some(VaultLockState::Unlocked) if vault_unlocked_until.is_none_or(|until| until <= ctx.now) => {
                return conflict("the vault's unlock ran out: unlock it again in Inbox, then approve the lease")
            }
            Some(VaultLockState::Unlocked) => {}
            // Locked, still unlocking, in error, or never said: fail closed.
            _ => return conflict(LEASE_VAULT_LOCKED),
        }
    }
    // A vault item's use is the workspace's owner's to allow, as a lease
    // is, whether a password is on or was turned off since it was asked:
    // never another member's, nor the owner's assistant's.
    if matches!((&slot.spec, value), (PartSpec::VaultUnlock { .. }, AnswerValue::Yes)) {
        if assistant.is_some() {
            return not_allowed("a vault item's unlock is approved by the member alone, in Inbox");
        }
        let owner = match &member {
            Some(member) => ctx.get::<Member>(member.as_str())?.is_some_and(|m| m.role == MemberRole::Owner && !m.revoked),
            None => false,
        };
        if !owner {
            return not_allowed(UNLOCK_OWNERS_OWN);
        }
    }
    // An outward draft goes out on the member's own yes: never the owner's
    // assistant thread's, whoever raised it (itself, its helper, or a
    // project's thread it may have started), or it would send mail no
    // person saw. It may decline one or answer in words for him.
    if matches!((&slot.spec, value), (PartSpec::OutwardDraft { .. }, AnswerValue::Yes)) && assistant.is_some() {
        return not_allowed("an outward draft is approved by the member alone, in Inbox");
    }
    // Nor does a payment, a ledger entry, a signature, a deploy or anything
    // else a pre-flight holds go ahead on it: the hub spends that yes on
    // the held call (`integrations::preflight`, `integrations::web_deploy`),
    // so the assistant would approve its own. It may decline one or answer
    // in words for him.
    if matches!((&slot.spec, value), (PartSpec::PreflightApproval { .. }, AnswerValue::Yes)) && assistant.is_some() {
        return not_allowed("a pre-flight approval is approved by the member alone, in Inbox");
    }
    // A card is put on file on the owner's own yes too: the merchant may
    // charge it later for any amount, so a chat's word never stands for the
    // owner reading that, and the card's `channels_may_approve`, a spend's
    // alone, lets none.
    if matches!((&slot.spec, value), (PartSpec::CardSave { .. }, AnswerValue::Yes)) {
        if assistant.is_some() {
            return not_allowed("a card on file is approved by the member alone, in Inbox");
        }
        let owner = match &member {
            Some(member) => ctx.get::<Member>(member.as_str())?.is_some_and(|m| m.role == MemberRole::Owner && !m.revoked),
            None => false,
        };
        if !owner {
            return not_allowed(CARD_SAVE_OWNERS_OWN);
        }
    }
    // With a Vault password on, a vault item is unlocked, and a spend paid
    // with a vaulted card (or that card saved on file) approved, only with
    // the password: the hub's own answer once it opened the vault
    // (`vault.unlock_for_ask`, an unlock link), so no yes ever stands for a
    // card that is still locked. The hub refuses that `through` to anyone
    // else.
    if matches!(value, AnswerValue::Yes) && through != pill_proto::vault::VAULT_UNLOCK_THROUGH {
        // Turned off since it was asked, an unlock takes a plain yes: the
        // item is used as its grants say again, so no ask is left stuck.
        let vaulted = matches!(&slot.spec, PartSpec::VaultUnlock { .. } | PartSpec::CardSave { .. } | PartSpec::Spend { card: Some(_), .. });
        if vaulted && ctx.get::<Workspace>(WORKSPACE_KEY)?.is_some_and(|ws| ws.vault_lock.enabled) {
            return not_allowed(VAULT_PASSWORD_NEEDED);
        }
    }
    // A model picked is one that can run as picked: its harness added and
    // able to run it, its effort one it offers, kept in its own spelling.
    let picked;
    let value = match (&slot.spec, value) {
        (PartSpec::Model { .. }, AnswerValue::Model { model: Some(model) }) => {
            picked = AnswerValue::Model { model: Some(model_picked(ctx, model)?) };
            &picked
        }
        _ => value,
    };
    // A secret is kept by the member alone, through the hub's own way in
    // (`way_in` puts it in the key store and names it here): never by Hive
    // or the owner's assistant thread acting for him, whose words would be
    // in a transcript.
    if matches!(slot.spec, PartSpec::Secret { .. }) && value.kept().is_some() && (member.is_none() || assistant.is_some()) {
        return not_allowed("a secret is kept by the member alone, pasted in Inbox: raise your own ask to the member");
    }
    // Computer use is ready when its machine says so (answered by itself),
    // or the member says it is: the owner's assistant thread may decline
    // it or answer in words for him, never say yes.
    if matches!(slot.spec, PartSpec::ComputerUse { .. }) && matches!(value, AnswerValue::Yes) && assistant.is_some() {
        return not_allowed("computer use is set up by the member on the machine: it is answered by itself once the machine says it is ready, or by the member in Inbox");
    }
    // Uploaded files: each one named has what the hub kept of it, and the
    // hub gave nothing more (`way_in` fills it; a caller never does).
    if let AnswerValue::Files { files, stored } = value {
        if let Some(id) = files.iter().find(|id| !stored.iter().any(|m| m.id == **id)) {
            return invalid(format!("no file `{id}` is kept on the hub: upload it with `attachment.upload` and name the id it gives"));
        }
        if stored.len() != files.len() {
            return invalid("the hub's files are named in `files`, never sent as `stored`");
        }
    }
    // Words with an answer are kept on it, so never with a private value,
    // which is not.
    let note = note.trim();
    if !note.is_empty() && matches!(slot.spec, PartSpec::Private { .. } | PartSpec::Secret { .. }) {
        return invalid("a private value takes no note: it would be kept where the value is not");
    }
    // Files and references attached to the note are kept on the answer as
    // the note is: never with a private value. A note of attachments alone,
    // with no words, is one.
    if noted.any() && matches!(slot.spec, PartSpec::Private { .. } | PartSpec::Secret { .. }) {
        return invalid("a private value takes no attachments: they would be kept where the value is not");
    }
    let note_stored = noted_files(noted.files, noted.stored)?;
    // Resolved as the caller is the sender: the owner's assistant thread
    // answering for the member (`acting_as` makes the actor the member) is
    // held to what it reads itself, as its `thread.send_attached` is, so it
    // never carries a board post or routine of the asker's project it may
    // not read.
    let note_refs = as_sender(ctx, assistant, |ctx| noted_refs(ctx, ask.thread.as_ref(), ask.project.as_ref(), noted.refs))?;
    // What goes outside, money and standing approvals are the member's:
    // Hive raises its own ask for them.
    if member.is_none()
        && (slot.spec.members_own_acting()
            || matches!(slot.spec, PartSpec::Draft { .. } | PartSpec::Spend { .. })
            || matches!(value, AnswerValue::Always { .. }))
    {
        return invalid("a draft, a spend or a standing approval is the member's to answer: raise your own ask to the member");
    }
    // An answer holds for the state it was given on.
    // Read as the thread that asked sees it, whoever answers: a member
    // answering reaches every wall, but the asker is told only its own.
    let version = match slot.on.as_ref().and_then(|on| on.thing.as_ref()) {
        Some(thing) => {
            let sight = super::sight::Sight::asker(ctx, ask.thread.as_ref())?;
            super::item::thing_seen_by(ctx, &sight, thing)?.and_then(|t| t.version)
        }
        None => None,
    };
    let approved_for = match (&slot.spec, value) {
        (PartSpec::Spend { .. }, AnswerValue::Yes) => Some(spend_approved_for(ctx, ask.thread.as_ref(), ask.project.as_ref())?),
        _ => None,
    };
    slot.answer = Some(PartAnswer {
        value: value.clone(),
        by: member.clone(),
        hive: match who {
            Answerer::Hive(thread) => Some(thread.clone()),
            Answerer::Member(_) => None,
        },
        at: ctx.now,
        through: through.to_owned(),
        on: AnsweredOn {
            version,
            last_message: slot.on.as_ref().and_then(|on| on.last_message.clone()),
        },
        used: None,
        note: note.to_owned(),
        lapsed: None,
        note_files: noted.files.to_vec(),
        note_stored,
        note_refs,
        approved_for,
    });
    slot.asked_again = None;
    let always = match (&slot.spec, value) {
        (PartSpec::Approve { action, .. }, AnswerValue::Always { limits }) => {
            Some((action.clone(), limits.clone()))
        }
        _ => remote_always,
    };
    // A secret kept for it, or one a branch it closes held: the secrets
    // routines reach change (B28).
    let secrets_before: Vec<String> = ask.parts.iter().filter(|p| names_kept_secret(p)).map(|p| p.id.clone()).collect();
    // A branch this answer closes: the answers given on it are cleared.
    let cleared = clear_unasked_before(ask, coming)?;
    let mut detail = json!({ "part": part, "through": through, "always": always.is_some(), "noted": !note.is_empty() || noted.any(), "cleared": cleared });
    if secrets_before.iter().any(|id| id == part || cleared.contains(id)) {
        detail["secret"] = json!(true);
    }
    // Answered by the owner's assistant thread for the member: the thread
    // that acted is kept beside the member it acted as.
    if let Some(thread) = assistant {
        detail["assistant"] = json!(thread);
    }
    // An answer Hive, or the owner's assistant thread for him, gave on a
    // routine's run's doing says so: a job its yes starts later stays that
    // run's, whatever turn the thread is on by then
    // (`routine::approval_routine`, invariant 9).
    let approver = match who {
        Answerer::Hive(thread) => Some(thread),
        Answerer::Member(_) => assistant,
    };
    let answer_routine = match approver {
        Some(thread) => super::routine::routine_mark(ctx, &Actor::Thread { thread: thread.clone() })?,
        None => None,
    };
    if let Some(routine) = &answer_routine {
        detail["routine"] = json!(routine);
    }
    ctx.emit(EventKind::AskPartAnswered, ask_ref.clone(), detail);
    // What the answer does at once is the doing of the routine's run that
    // raised the ask, or that this answer was given on (invariant 9): its
    // events say so, and what it queues is that run's. Already on a run's
    // behalf, that run's it stays. Put back on every way out, a refusal
    // too, so no answer after it in the same step is taken as that run's.
    let previous = ctx.acting_for.clone();
    if previous.is_none() {
        ctx.acting_for = match super::routine::ask_routine_provenance(ctx, ask)? {
            Some(routine) => Some(routine),
            None => answer_routine,
        };
    }
    let applied = apply_part_effects(ctx, ask, part, value, always, member.as_ref(), coming.is_empty()).and_then(|()| acted_on_yes(ctx, ask, part, value));
    ctx.acting_for = previous;
    applied?;
    // Answers given together leave the ask where the last of them does: it is
    // never answered, or opened again and shown as new, between two of them.
    if !coming.is_empty() {
        return Ok(false);
    }
    if ask.state == AskState::Open && ask.all_required_answered() {
        ask.state = AskState::Answered;
        return Ok(true);
    }
    // A branch this answer opened asks something required: open again
    // (an ask whose parts went together refuses that once the command is
    // done, `kept_together`, never midway through its answers).
    if ask.state == AskState::Answered && !ask.all_required_answered() {
        ask.state = AskState::Open;
        mark_surfaced(ask, ctx.now, ctx.rev);
    }
    Ok(false)
}

/// Whose threads a yes to a spend lets pay with it (`PartAnswer::approved_for`):
/// the project its ask is in (`project`), where a thread of that very project
/// asked, archived since or not, or none did. The workspace else, which
/// shares it with nobody: asked outside projects, or by a thread of another
/// one about this one's item.
fn spend_approved_for(ctx: &Ctx, asker: Option<&ThreadId>, project: Option<&ProjectId>) -> R<KeptFor> {
    let of_project = match (project, asker) {
        (None, _) => false,
        (Some(_), None) => true,
        (Some(_), Some(asker)) => ctx.get::<Thread>(asker.as_str())?.is_some_and(|row| row.project.as_ref() == project),
    };
    Ok(KeptFor::of(project.filter(|_| of_project).cloned()))
}

/// Refused for a yes that needs the Vault password and came without it.
pub const VAULT_PASSWORD_NEEDED: &str = "the vault is locked with a password: the owner says yes with it, in Inbox or on a one-use unlock link (`secret_intake_link`, `mode: vault_unlock`)";

/// Refused for a card saved on file from anyone but the workspace's owner.
const CARD_SAVE_OWNERS_OWN: &str = "a vaulted card is the owner's to save on file: only the workspace's owner approves it, in Inbox";

/// Refused for a vault item's unlock from anyone but the workspace's owner.
const UNLOCK_OWNERS_OWN: &str = "a vault item's unlock is the owner's to give: only the workspace's owner approves it, in Inbox";

/// Refused for a lease's yes from anyone but the workspace's owner.
const LEASE_OWNERS_OWN: &str = "a secret's lease is the owner's to lend: only the workspace's owner approves it, in Inbox";

/// Refused for a lease's yes while its vault is not unlocked.
const LEASE_VAULT_LOCKED: &str = "the vault is locked: unlock it in Inbox first (Face ID, Touch ID or a passkey), then approve the lease";

/// What a yes to an outward draft, a pre-flight or a secret's lease makes
/// in the very step it is given: the outward action it records (its id
/// stamped on the part, so the hub sends from the part as approved and
/// updates that action), or the lease the hub then lends (its id, until
/// when, and `active`). Words and a no make nothing.
fn acted_on_yes(ctx: &mut Ctx, ask: &mut Ask, part: &str, value: &AnswerValue) -> R<()> {
    let Some(index) = ask.parts.iter().position(|p| p.id == part) else { return Ok(()) };
    // A lease said no to is denied: the hub lends nothing for it.
    if matches!(value, AnswerValue::No) {
        if let PartSpec::SecretLease { lease_status, .. } = &mut ask.parts[index].spec {
            *lease_status = Some(SecretLeaseStatus::Denied);
        }
        return Ok(());
    }
    if !matches!(value, AnswerValue::Yes) {
        return Ok(());
    }
    let spec = ask.parts[index].spec.clone();
    let stamped = matches!(
        &spec,
        PartSpec::OutwardDraft { outward_action_id: Some(_), .. } | PartSpec::PreflightApproval { outward_action_id: Some(_), .. } | PartSpec::SecretLease { lease_id: Some(_), .. }
    );
    if stamped {
        return conflict("that part was acted on already: a yes never records or lends twice");
    }
    if let Some(kind) = spec.outward_kind_on_yes() {
        let (counterparty, summary, integration, profile) = match &spec {
            PartSpec::OutwardDraft { to, subject, integration_id, profile, .. } => (to.join(", "), subject.clone(), integration_id.clone(), profile.clone()),
            PartSpec::PreflightApproval { target, action, integration_id, profile, .. } => (target.clone(), action.clone(), integration_id.clone(), profile.clone()),
            _ => return Ok(()),
        };
        let references: Vec<String> = [Some(ask.id.to_string()), Some(format!("part:{part}")), integration, profile].into_iter().flatten().collect();
        let action = super::outward::record_for_ask(ctx, ask, &kind, &counterparty, &summary, &references)?;
        match &mut ask.parts[index].spec {
            PartSpec::OutwardDraft { outward_action_id, .. } | PartSpec::PreflightApproval { outward_action_id, .. } => *outward_action_id = Some(action),
            _ => {}
        }
    }
    if let PartSpec::SecretLease { ttl_secs, .. } = spec {
        // A lease's id from the record's own ids, so it sorts by time and
        // is never one a caller chose: the ULID of a fresh id, `slse_`'d.
        let fresh: OutwardActionId = ctx.id();
        let ulid = fresh.as_str().trim_start_matches(OutwardActionId::PREFIX).to_owned();
        if let PartSpec::SecretLease { lease_id, lease_expires_at, lease_status, .. } = &mut ask.parts[index].spec {
            *lease_id = Some(format!("{LEASE_ID_PREFIX}{ulid}"));
            *lease_expires_at = Some(ctx.now.saturating_add(i64::from(ttl_secs).saturating_mul(1_000)));
            *lease_status = Some(SecretLeaseStatus::Active);
        }
    }
    Ok(())
}

/// What an answer to `part` does in the very step it is given
/// ([`answer_part`]), in this order: an `always` adds its standing
/// approval, a proposed outcome or routine is made or declined, a held
/// routine turned off, an item past its limit given one more run, a
/// project's memory switched, a setting applied, and a thread's
/// integration of a kind chosen.
///
/// `last`: no other answer to the ask comes in the same step. Parts that go
/// together are made only then, as an answer still to come may open another
/// required part; the last makes every yes not made yet.
fn apply_part_effects(ctx: &mut Ctx, ask: &mut Ask, part: &str, value: &AnswerValue, always: Option<(String, Limits)>, member: Option<&MemberId>, last: bool) -> R<()> {
    let made_now = last || !ask.together;
    // Answered `always`: the action goes ahead as on a yes, and the hub
    // adds the standing approval in the same step. A remote command's is
    // weighed again as the thread that asked first (`setting::answered`):
    // one it now refuses (the thread moved into an Isolated VM, made a
    // reader, sealed off from the machine, the machine turned off, paused
    // or revoked) lapses the ask, starts nothing and adds no standing
    // approval either.
    let remote = ask.parts.iter().find(|p| p.id == part).is_some_and(|p| super::remote::always_part(ask, &p.spec));
    if let (Some((action, limits)), Some(member)) = (&always, member) {
        if remote {
            super::setting::answered(ctx, ask, part, value, made_now)?;
            let standing = ask.state != AskState::Withdrawn
                && ask.parts.iter().find(|p| p.id == part).and_then(|p| p.answer.as_ref()).is_some_and(|given| given.used.is_none() && given.lapsed.is_none());
            if standing {
                rule::always(ctx, ask, action, member, limits, true)?;
            }
        } else {
            rule::always(ctx, ask, action, member, limits, false)?;
        }
    }
    // A remote command's `always` was made above, the setting with it.
    let setting_done = remote && always.is_some() && member.is_some();
    // Words are never a yes: what a part proposes is made only on a yes,
    // and words go to the asker to read instead.
    let in_words = value.words().is_some();
    // Parts that go together are made once the last is answered, which may be
    // in words: each acts only on its own parts' yeses.
    if !in_words || ask.together {
        if made_now {
            // A proposed outcome, accepted, is made in the same step.
            super::project::proposal_answered(ctx, ask, part, value)?;
            // So is a whole project's setup, all at once.
            super::project::setup_proposal_answered(ctx, ask, part, value)?;
        }
        // So is a proposed routine, made on.
        super::routine::proposal_answered(ctx, ask, part, value, made_now)?;
    }
    // And a held routine, turned off or kept held.
    if ask.thread.is_none() && matches!(value, AnswerValue::Chosen { .. }) {
        super::wait::held_answered(ctx, ask, value)?;
    }
    // And an item past its step's limit, given one more run or not.
    if ask.item.is_some() && ask.thread.is_none() {
        super::item::limit_answered(ctx, ask, value)?;
    }
    // And a project's memory, switched.
    if made_now {
        super::memory::answered(ctx, ask, part, value)?;
    }
    // And a setting a thread asked to change.
    if !setting_done {
        super::setting::answered(ctx, ask, part, value, made_now)?;
    }
    // And which integration of a kind a thread uses.
    super::scope::choice_answered(ctx, ask, part, value)?;
    Ok(())
}

/// A model a `model` part's answer picks, as it is kept: its name and
/// harness trimmed (an empty harness or effort is none); a harness named
/// is one added that runs the model ([`super::setup::harness_runs`]); an
/// effort is one the model offers, in its own spelling. A model the record
/// does not list yet is taken as given, its effort read as one of the
/// usual efforts where it is one, else kept as said.
fn model_picked(ctx: &Ctx, picked: &RoleModel) -> R<RoleModel> {
    let model = picked.model.trim().to_owned();
    let said = |field: &Option<String>| field.as_deref().map(str::trim).filter(|f| !f.is_empty()).map(str::to_owned);
    let harness = said(&picked.harness);
    if let Some(harness) = &harness {
        super::setup::harness_runs(ctx, &model, Some(harness))?;
    }
    let effort = match said(&picked.effort) {
        None => None,
        Some(effort) if ctx.get::<Model>(&model)?.is_some() => Some(super::run::given_effort(ctx, Some(&model), &effort)?),
        Some(effort) => Some(super::run::offered_effort(ctx, Some(&model), &effort)?.unwrap_or(effort)),
    };
    // A speed: one the model offers (`standard` on one whose speeds are
    // not known) and the harness named can send, faster only as the member's own answer.
    let speed = match said(&picked.speed) {
        None => None,
        Some(speed) => {
            super::run::may_choose_speed(ctx, Some(&speed), "ask.answer")?;
            Some(super::run::given_speed(ctx, Some(&model), harness.as_deref(), &speed)?)
        }
    };
    Ok(RoleModel { model, harness, effort, speed, source: None })
}

/// What is attached to an answer's note: files uploaded with
/// `attachment.upload` with what the hub kept of each (`way_in` fills it,
/// never a caller), and references to things in Pill.
#[derive(Clone, Copy)]
struct Noted<'a> {
    files: &'a [AttachmentId],
    stored: &'a [StoredFile],
    refs: &'a [pill_proto::attach::Reference],
}

impl<'a> Noted<'a> {
    const NONE: Noted<'static> = Noted { files: &[], stored: &[], refs: &[] };

    fn of(files: &'a [AttachmentId], stored: &'a [StoredFile], refs: &'a [pill_proto::attach::Reference]) -> Noted<'a> {
        Noted { files, stored, refs }
    }

    fn any(&self) -> bool {
        !self.files.is_empty() || !self.refs.is_empty()
    }
}

/// The files attached to a note, as the hub kept them, in the order named:
/// at most [`pill_proto::ask::FILE_PART_MOST`], none twice, each kept on
/// the hub, and nothing the hub did not give.
fn noted_files(files: &[AttachmentId], stored: &[StoredFile]) -> R<Vec<StoredFile>> {
    if files.len() > pill_proto::ask::FILE_PART_MOST {
        return invalid(format!("a note takes at most {} files", pill_proto::ask::FILE_PART_MOST));
    }
    let mut kept: Vec<StoredFile> = Vec::with_capacity(files.len());
    for id in files {
        if kept.iter().any(|file| file.id == *id) {
            return invalid(format!("the file `{id}` is attached to the note twice"));
        }
        let Some(file) = stored.iter().find(|file| file.id == *id) else {
            return invalid(format!("no file `{id}` is kept on the hub: upload it with `attachment.upload` and name the id it gives"));
        };
        kept.push(file.clone());
    }
    if stored.len() != files.len() {
        return invalid("the hub's files are named in `note_files`, never sent as `note_stored`");
    }
    Ok(kept)
}

/// The references attached to a note, each resolved to what the asking
/// thread (else the work of the ask's project) and an answering thread
/// may see (`attach::resolve_noted`): at most
/// [`pill_proto::attach::REFS_MOST`], none twice. One across a sealed
/// compartment is refused as one that is not there.
fn noted_refs(ctx: &Ctx, asker: Option<&ThreadId>, project: Option<&ProjectId>, refs: &[pill_proto::attach::Reference]) -> R<Vec<pill_proto::attach::Resolved>> {
    use pill_proto::attach::REFS_MOST;
    if refs.len() > REFS_MOST {
        return invalid(format!("a note takes at most {REFS_MOST} references"));
    }
    let mut seen = std::collections::BTreeSet::new();
    let mut resolved = Vec::with_capacity(refs.len());
    for r in refs {
        if r.id.trim().is_empty() {
            return invalid("a reference names what it points at by its id");
        }
        if !seen.insert((r.kind, r.kind.canonical(&r.id))) {
            return invalid(format!("`{}` is attached to the note twice", r.id));
        }
        resolved.push(super::attach::resolve_noted(ctx, asker, project, r)?);
    }
    Ok(resolved)
}

/// The member the owner's own assistant thread acts for on asks: only when
/// the caller is `Workspace::assistant_thread` itself, not archived and
/// no contact's conversation, it is the workspace's owner
/// (`owners_assistant_caller`). None for an ask addressed to another
/// member, and for any other caller: a helper, a routine's run, a thread
/// of work, Hive, a worker or a contact.
pub(crate) fn owners_assistant_member(ctx: &Ctx, ask: Option<&Ask>) -> R<Option<MemberId>> {
    let Some(owner) = owners_assistant_caller(ctx.conn, &ctx.actor)? else {
        return Ok(None);
    };
    // An ask addressed to another member is theirs alone: the owner's
    // assistant never answers as anyone but the owner.
    if ask.and_then(|ask| ask.to.as_ref()).is_some_and(|to| to != &owner) {
        return Ok(None);
    }
    Ok(Some(owner))
}

/// The owner a caller acts for as the owner's own assistant thread,
/// whatever ask it names: the caller is `Workspace::assistant_thread`
/// itself, live (not archived), no contact's conversation, with no side in
/// a sealed compartment, and the workspace has an owner (`assistant::owner_member`: the owner with the
/// lowest id). None for any other caller. Read from the connection alone,
/// so the store's gate (`store::apply_one`) refuses every other caller
/// before any ask or notice is read, by the same test the reducer puts.
pub(crate) fn owners_assistant_caller(conn: &rusqlite::Connection, actor: &Actor) -> R<Option<MemberId>> {
    let Actor::Thread { thread } = actor else {
        return Ok(None);
    };
    let Some(workspace) = ctx::get::<Workspace>(conn, WORKSPACE_KEY)? else {
        return Ok(None);
    };
    if workspace.assistant_thread.as_ref() != Some(thread) {
        return Ok(None);
    }
    let Some(row) = ctx::get::<Thread>(conn, thread.as_str())? else {
        return Ok(None);
    };
    if row.state == ThreadState::Archived || row.contact_conversation() {
        return Ok(None);
    }
    // One with a side in a sealed compartment (left there by a record from
    // before moves and seals refused it) acts for no one.
    if !super::assistant::open_thread_on(conn, &row)? {
        return Ok(None);
    }
    Ok(ctx::list::<Member>(conn, "revoked = 0", &[])?
        .into_iter()
        .filter(|member| !member.revoked && member.role == MemberRole::Owner)
        .map(|member| member.id)
        .min_by(|a, b| a.as_str().cmp(b.as_str())))
}

/// Why a thread is refused the member's say on asks and notices: the same
/// words from the store's gate (`store::apply_one`) and the reducer.
pub(crate) fn owners_say_refused(command: &str) -> String {
    format!("`{command}` is the member's, or the owner's own assistant thread's acting for them")
}

/// The member a member's command on an ask acts as: the member himself,
/// or the one the owner's assistant thread acts for. Any other thread is
/// refused.
fn members_or_assistants(ctx: &Ctx, command: &str, ask: Option<&Ask>) -> R<MemberId> {
    if let Actor::Member { member } = &ctx.actor {
        return Ok(member.clone());
    }
    if let Some(member) = owners_assistant_member(ctx, ask)? {
        return Ok(member);
    }
    // The owner's own assistant thread, refused only because the ask is
    // addressed to another member: said so, as an answer of it is
    // (`answer_part`).
    if owners_assistant_member(ctx, None)?.is_some() {
        return not_allowed("this ask is for another member");
    }
    match &ctx.actor {
        Actor::Thread { .. } => not_allowed(owners_say_refused(command)),
        _ => no(Rejected::MembersOnly { command: command.to_owned() }),
    }
}

/// What an answer given from a push notification's buttons says it came
/// through.
const PUSH_THROUGH: &str = "push";

/// Why an answer from a push notification is refused on an ask that shows
/// pinned deliverables.
const PINNED_PUSH_REFUSED: &str = "asks with pinned deliverables cannot be answered from a push notification: open the ask in Inbox to review the pinned files first";

/// Whether an answer came from a push notification's buttons, however it is
/// spelled or spaced.
fn is_push_through(through: &str) -> bool {
    through.trim().eq_ignore_ascii_case(PUSH_THROUGH)
}

/// Whether an ask shows at least one pinned deliverable. One whose pins were
/// all cleared shows none.
fn ask_has_pinned_deliverables(ctx: &Ctx, ask: &AskId) -> R<bool> {
    Ok(!pins_on(ctx, ask)?.is_empty())
}

/// The deliverables an ask pins now, in order; none when it never did.
fn pins_on(ctx: &Ctx, ask: &AskId) -> R<Vec<DeliverableRefBlock>> {
    Ok(ctx.get::<DeliverablePin>(&PinSubject::Ask { ask: ask.clone() }.key())?.map(|pin| pin.deliverables).unwrap_or_default())
}

/// What an answer the owner's assistant thread gave for the member says it
/// came through ([`through_of`]): never the member's own word. The one
/// word the hub reads it by too (`pill_proto::ask::ASSISTANT_THROUGH`).
pub(crate) use pill_proto::ask::ASSISTANT_THROUGH;

/// The member whose own answer `given` is: none when a Hive thread gave
/// it, or the owner's Assistant gave it for him, which is never his word
/// (as `direct::of_approved_job` reads one). For hub-side approvals the
/// record does not apply itself, such as a card's public link.
pub fn members_own(given: &pill_proto::ask::PartAnswer) -> Option<&MemberId> {
    given.by.as_ref().filter(|_| given.hive.is_none() && given.through != ASSISTANT_THROUGH)
}

/// What an answer says it came through: as given by the member; from the
/// owner's assistant thread always `assistant`, whatever it says (it never
/// passes for the member in the app).
fn through_of(through: &str, assistant: bool) -> &str {
    if assistant {
        ASSISTANT_THROUGH
    } else {
        through
    }
}

/// Whether a part asks for one use of a machine's files
/// ([`pill_proto::ask::HOST_FILE_PART`]).
fn host_file_part(part: &Part) -> bool {
    part.id == pill_proto::ask::HOST_FILE_PART && matches!(part.spec, PartSpec::Approve { .. })
}

/// Whether an ask is a hosted MCP server's elicitation, raised by the hub
/// ([`pill_proto::ask::REMOTE_MCP_ELICIT_PART`]). Never one a thread
/// raised, whatever it names its parts, nor a harness's own request, whose
/// parts the hub names by their place.
fn remote_mcp_elicit_ask(ask: &Ask) -> bool {
    matches!(ask.raised.by, Actor::Hub) && ask.parts.iter().any(|part| part.id == pill_proto::ask::REMOTE_MCP_ELICIT_PART && matches!(part.spec, PartSpec::Approve { .. }))
}

/// Whether a part asks to share a pill.link card: read as the hub's gate
/// reads its answer (`cards::share_answer`), by the part's name and kind
/// alone. Never by its options: one more or one fewer than the gate offers
/// is a share to the gate all the same.
fn card_share_part(part: &Part) -> bool {
    names_card_share(&part.id, &part.spec)
}

/// [`card_share_part`], of a part not on an ask yet.
fn names_card_share(id: &str, spec: &PartSpec) -> bool {
    id == pill_proto::cards::APPROVAL_PART && matches!(spec, PartSpec::Choice { .. })
}

/// Whether an ask holds a card's share, whatever else it asks.
fn asks_card_share(ask: &Ask) -> bool {
    ask.parts.iter().any(card_share_part)
}

/// Whether a part is worded as the gate words a card's share, with its
/// choices and no other: what the owner's assistant is told is about a
/// card. Never what an answer is held to ([`card_share_part`], which takes
/// in any choice of that name).
fn offers_card_share(part: &Part) -> bool {
    let PartSpec::Choice { options, .. } = &part.spec else { return false };
    let has = |id: &str| options.iter().any(|option| option.id == id);
    card_share_part(part) && has("allow_once") && has("in_app_only") && has("decline") && options.iter().all(|option| matches!(option.id.as_str(), "allow_once" | "always" | "in_app_only" | "decline"))
}

/// Why the owner's assistant thread is refused a yes or no to a thread's use
/// of files on a machine of his.
const HOST_FILE_MEMBERS_OWN: &str = "a thread's use of files on one of the owner's machines is the member's own to approve: the owner answers this himself, in the app";

/// Why the owner's assistant thread is refused any answer to a hosted MCP
/// server's elicitation, its approval or a field of its form: the server
/// asks the person before it sends, shares or deletes, and the assistant
/// may be the one that called it.
const REMOTE_MCP_ELICIT_MEMBERS_OWN: &str = "what a hosted MCP server asks before it goes on is the member's own to answer: the owner answers this himself, in the app";

/// Why the owner's assistant thread is refused a yes or no to a standing
/// approval added, changed or replaced: it would answer for him from then
/// on.
pub const STANDING_RULE_MEMBERS_OWN: &str = "adding, changing or replacing a standing approval is the member's own to approve: the owner answers this himself, in the app";

/// Whether a part's setting adds a standing approval, changes one or puts a
/// rule in its place, by the rules it names as they are now
/// (`setting::names_standing_rule`): what the command says alone does not
/// tell (`pill_proto::sets_standing_rule`).
fn changes_standing_rule(ctx: &Ctx, part: &Part) -> R<bool> {
    match &part.spec {
        PartSpec::Change { of: Some(ChangeOf::Setting { command }), .. } => super::setting::names_standing_rule(ctx, command),
        _ => Ok(false),
    }
}

/// Whether a yes to the ask would revoke the last paired device
/// (`pairing::revokes_last_device`), all its parts taken together.
fn revokes_last_device(ctx: &Ctx, ask: &Ask) -> R<bool> {
    let commands = ask.parts.iter().filter_map(|part| match &part.spec {
        PartSpec::Change { of: Some(ChangeOf::Setting { command }), .. } => Some(command.as_ref()),
        _ => None,
    });
    super::pairing::revokes_last_device(ctx, commands, None)
}

/// What the owner's assistant thread never answers for him: a setting that
/// mints a one-time secret (`pill_proto::mints_once`: a pairing link, a
/// join token, a move of the hub), which only the member makes himself; and
/// a change of the skills or MCP servers the hub keeps
/// (`pill_proto::changes_skills_or_mcp`), which the member approves himself;
/// an owner's integration setup step (`pill_proto::changes_integration_setup`);
/// a harness's update on a machine (`harness.update`); and a key or where
/// it is sent set up (an account added or its address, format or
/// credential moved, a provider's, pill-router's, or dictation's key,
/// provider or address, a sandbox provider's kept key, or a custom sandbox
/// plugin added), a sandbox provider's Linux max job size, what may interrupt
/// him, who may share public pill.link cards (`card.set_public_links`, or a
/// `contact.update` that sets `cards_public_links`), or a View deleted for
/// good (`pill_proto::members_own_change`); any part of a hosted MCP server's
/// elicitation ([`remote_mcp_elicit_ask`]); or a wall's change
/// ([`moves_wall`]). Nor anything on a turn that goes back to the hub's local
/// key alone (`direct::by_local_key`).
fn assistant_may_answer(ctx: &Ctx, ask: &Ask, part: &str) -> R<()> {
    if super::direct::by_local_key(ctx)? {
        return not_allowed(super::direct::LOCAL_KEY_REFUSED);
    }
    if let Some(part) = ask.part(part) {
        if changes_standing_rule(ctx, part)? {
            return not_allowed(STANDING_RULE_MEMBERS_OWN);
        }
    }
    let setting = ask.part(part).and_then(|p| match &p.spec {
        PartSpec::Change { of: Some(ChangeOf::Setting { command }), .. } => Some(command.as_ref()),
        _ => None,
    });
    if setting.is_some_and(pill_proto::mints_once) {
        return not_allowed("a one-time token or link is the member's own to make: the owner answers this himself, in the app");
    }
    if setting.is_some_and(pill_proto::changes_skills_or_mcp) {
        return not_allowed(SKILLS_MCP_MEMBERS_OWN);
    }
    if setting.is_some_and(pill_proto::changes_integration_setup) {
        return not_allowed(INTEGRATION_SETUP_MEMBERS_OWN);
    }
    if setting.is_some_and(|command| matches!(command, Command::HarnessUpdate(_))) {
        return not_allowed(HARNESS_UPDATE_MEMBERS_OWN);
    }
    if setting.is_some_and(pill_proto::members_own_change) {
        return not_allowed(KEY_SETUP_MEMBERS_OWN);
    }
    if setting.is_some_and(|command| matches!(command, Command::DeviceRevoke(_))) && revokes_last_device(ctx, ask)? {
        return not_allowed("removing the last paired device is the owner's own to approve: the owner answers this himself, in the app");
    }
    // The files of a machine of his, one use at a time.
    if ask.part(part).is_some_and(host_file_part) {
        return not_allowed(HOST_FILE_MEMBERS_OWN);
    }
    // A hosted MCP server's elicitation, whichever of its parts: a field's
    // value is sent to the server as the member's own too.
    if remote_mcp_elicit_ask(ask) {
        return not_allowed(REMOTE_MCP_ELICIT_MEMBERS_OWN);
    }
    if setting.is_some_and(moves_wall) {
        return not_allowed(WALL_MEMBERS_OWN);
    }
    // Whatever else is the member's alone (`pill_proto::member_answers_alone`),
    // and work a thread would put on another machine where its approvals ask
    // everything first (`setting::exec_by_thread`).
    // A job that takes a folder past those allowed off a machine, or brings
    // files back into one, is too.
    let past_folders = match setting {
        Some(command) => super::folder_access::passes_folder_access(ctx, ask.asked_by(), command)?,
        None => false,
    };
    if past_folders || setting.is_some_and(|command| pill_proto::member_answers_alone(command) || super::remote::moves_threads(command)) {
        return not_allowed("this change is the member's own to approve: the owner answers this himself, in the app");
    }
    Ok(())
}

/// Why the owner's assistant thread is refused a yes or no to a wall's
/// change ([`moves_wall`]).
const WALL_MEMBERS_OWN: &str = "a wall's change is the member's own to answer: the owner answers this himself, in the app";

/// A setting that moves a wall between sealed and open work: a project put
/// in or out of a compartment, or a compartment sealed, unsealed or renamed.
/// Its yes may be refused in words that say a sealed compartment's name
/// whoever reads them: the one a project would move to
/// (`reach::project_set_compartment`), or one that has the name asked for
/// already (`reach::compartment_update`). Those are for the member alone, so
/// it is never the owner's assistant's to answer, whoever raised it
/// (`#12146` P2-2). A `reach.set` is not one: what stands in its way is
/// named to the assistant only as it sees it (`InTheWay`).
fn moves_wall(command: &Command) -> bool {
    matches!(command, Command::ProjectSetCompartment(_) | Command::CompartmentUpdate(_))
}

/// Why the owner's assistant is refused a yes to a spend paid with a
/// vaulted card whose policy keeps his channels from approving it (VC-1).
pub const CARD_SPEND_MEMBERS_OWN: &str = "a spend paid with a vaulted card is approved by the owner in the app, unless the card's policy lets his channels approve it";

/// The owner's assistant approves a spend paid with a vaulted card only
/// while that card's policy lets the owner's channels approve it
/// (`channels_may_approve`); a no is always his to say.
fn assistant_may_approve_card(ctx: &Ctx, ask: &Ask, part: &str, value: &AnswerValue) -> R<()> {
    let Some(PartSpec::Spend { card: Some(card), .. }) = ask.part(part).map(|p| &p.spec) else { return Ok(()) };
    // A no, in a word or in words (a spend's text answer reads as no yes
    // at all), is always his to say.
    if matches!(value, AnswerValue::No | AnswerValue::Text { .. }) {
        return Ok(());
    }
    let allowed = ctx.get::<Workspace>(WORKSPACE_KEY)?.is_some_and(|ws| ws.vault_policies.iter().any(|p| &p.secret == card && p.channels_may_approve));
    if !allowed {
        return not_allowed(CARD_SPEND_MEMBERS_OWN);
    }
    Ok(())
}

/// Why the owner's assistant thread is refused a yes or no to an owner's
/// integration setup step (his plugins, an install, a profile's secret).
pub const INTEGRATION_SETUP_MEMBERS_OWN: &str = "installing an integration, keeping a profile's secret or changing the owner's own plugins is the member's own to approve: the owner answers this himself, in the app";

/// Why the owner's assistant thread is refused a yes or no to a harness's
/// update on a machine (`harness.update`, TP-2): it installs or stops
/// software there, which the owner approves himself.
pub const HARNESS_UPDATE_MEMBERS_OWN: &str = "updating a harness on a machine, or calling its update off, is the owner's own to approve: the owner answers this himself, in the app";

/// Why the owner's assistant thread is refused a yes or no to a change of
/// the skills or MCP servers the hub keeps.
pub const SKILLS_MCP_MEMBERS_OWN: &str = "a change to the workspace's skills or MCP servers is the member's own to approve: the owner answers this himself, in the app";

/// Why the owner's assistant thread is refused a yes or no to a thread's
/// change that is the member's own (`pill_proto::members_own_change`): a
/// key or where it is sent set up (an account's, a provider's,
/// pill-router's, or dictation's key, provider or address, or a sandbox
/// provider's kept key), a custom sandbox plugin added, the most one Linux
/// heavy job may ask of a sandbox provider, what may
/// interrupt him (his notifications, a device's pushes, a project's), who
/// may share public pill.link cards, or a View deleted for good.
pub const KEY_SETUP_MEMBERS_OWN: &str = "setting up a key or where it is sent (an account, provider, pill-router, dictation or sandbox provider), adding a custom sandbox plugin, changing a sandbox provider's max job size, changing what may notify the owner or who may share public pill.link cards, or deleting a View for good is the member's own to approve: the owner answers this himself, in the app";

/// `f` run as `member` (the owner's assistant thread answering for him),
/// so what his answer does (a setting changed, a standing approval, a
/// proposal made) is his to do; the actor is put back after, whatever `f`
/// gives. What it is refused with goes back to that thread, so it is said by
/// the thread's sight meanwhile ([`Ctx::read_by`]), never by the member's.
/// With no member, `f` as the caller.
fn acting_as<T>(ctx: &mut Ctx, member: Option<&MemberId>, f: impl FnOnce(&mut Ctx) -> R<T>) -> R<T> {
    let Some(member) = member else {
        return f(ctx);
    };
    let caller = std::mem::replace(&mut ctx.actor, Actor::Member { member: member.clone() });
    let reader = std::mem::replace(&mut ctx.read_by, caller.thread().cloned());
    let out = f(ctx);
    ctx.read_by = reader;
    ctx.actor = caller;
    out
}

/// `f` run as the thread that sent the command (the owner's assistant
/// thread, while [`acting_as`] has made the actor the member it acts for),
/// the actor put back after, whatever `f` gives. With no thread, `f` as
/// the actor is.
fn as_sender<T>(ctx: &mut Ctx, thread: Option<&ThreadId>, f: impl FnOnce(&mut Ctx) -> R<T>) -> R<T> {
    let Some(thread) = thread else {
        return f(ctx);
    };
    let actor = std::mem::replace(&mut ctx.actor, Actor::Thread { thread: thread.clone() });
    let out = f(ctx);
    ctx.actor = actor;
    out
}

pub(crate) fn answer(ctx: &mut Ctx, a: &AskAnswer) -> R<Output> {
    not_a_views(ctx, "ask.answer")?;
    let mut ask: Ask = ctx.need(a.ask.as_str())?;
    // The owner's assistant thread answers as the member it acts for,
    // unless the ask was raised to it as Hive (its helper's question).
    let assistant = match &ctx.actor {
        Actor::Thread { thread } if ask.for_hive.as_ref() != Some(thread) => owners_assistant_member(ctx, Some(&ask))?,
        _ => None,
    };
    // The owner's own assistant thread, refused only because the ask is
    // addressed to another member: said so, in the words of the member's
    // other commands on it (`members_or_assistants`, `answer_part`).
    if assistant.is_none()
        && ctx.actor.thread().is_some_and(|thread| ask.for_hive.as_ref() != Some(thread))
        && owners_assistant_member(ctx, None)?.is_some()
    {
        return not_allowed("this ask is for another member");
    }
    let who = match (&ctx.actor, &assistant) {
        (Actor::Member { member }, _) => Answerer::Member(member.clone()),
        (Actor::Thread { .. }, Some(member)) => Answerer::Member(member.clone()),
        (Actor::Thread { thread }, None) => Answerer::Hive(thread.clone()),
        _ => {
            return no(Rejected::MembersOnly {
                command: "ask.answer".into(),
            })
        }
    };
    if assistant.is_some() {
        assistant_may_answer(ctx, &ask, &a.part)?;
        assistant_may_approve_card(ctx, &ask, &a.part, &a.value)?;
    }
    let before = ask.clone();
    let through = through_of(&a.through, assistant.is_some());
    let acting = assistant.as_ref().and(ctx.actor.thread().cloned());
    let answered = acting_as(ctx, assistant.as_ref(), |ctx| answer_part(ctx, &mut ask, &a.part, &a.value, &a.note, Noted::of(&a.note_files, &a.note_stored, &a.note_refs), through, &who, a.expect_rev, acting.as_ref(), &[]))?;
    kept_whole(&a.value, &a.note_stored, &a.kept_files)?;
    kept_together(&before, &ask)?;
    ctx.put(&mut ask)?;
    // What it took back, and whether it is open again, before the answer;
    // and the files of answers a closed branch took back, out of what waits.
    if let Some(thread) = &ask.thread {
        hub::drop_told_attachments(ctx, thread, &files_cleared(&before, &ask))?;
    }
    // One message for the asker: what changed, then what it is told of
    // the answer.
    let mut tells: Vec<Told> = told_changed(&before, &ask).into_iter().collect();
    if answered {
        ctx.emit(EventKind::AskAnswered, ctx::row_ref(&ask), json!({}));
        tells.extend(told_asker(ctx, &ask, None, &a.kept_files)?);
    } else if before.state == AskState::Answered && ask.state == AskState::Answered {
        // An optional part answered after the ask was: the asker hears
        // that part too.
        tells.extend(told_asker(ctx, &ask, Some(std::slice::from_ref(&a.part)), &a.kept_files)?);
    }
    tell_each(ctx, tells)?;
    if before.state == AskState::Answered && ask.state == AskState::Open {
        reopened_for_hive(ctx, &ask.id, FOLLOW_UP_OPENED, true)?;
    }
    Ok(Output::Done)
}

/// The open or answered asks with a `computer_use` part about one machine
/// (`?`) still unanswered: never every one answered long ago.
const UNANSWERED_COMPUTER_USE: &str = "state IN ('open', 'answered') \
     AND EXISTS (SELECT 1 FROM json_each(body, '$.parts') AS part \
     WHERE json_extract(part.value, '$.spec.kind') = 'computer_use' \
     AND json_extract(part.value, '$.spec.node') = ? \
     AND json_extract(part.value, '$.answer') IS NULL)";

/// Computer use ready on `node` (`cua::cua_ready_for`), after its report,
/// the member's refresh, or the member turning it on: each unanswered
/// `computer_use` part about it asked now, in an open ask or an answered
/// one, is answered yes by itself, through the machine's report
/// (`cua::CUA_READY_THROUGH`), as a member's answer would be: an ask it
/// answers whole is answered (`AskAnswered`) and its thread told and woken;
/// a part answered late on an answered ask is told alone; and one that
/// opens a required follow-up there opens the ask again (`told_changed`,
/// `reopened_for_hive`). An ask the yes cannot be given to as it stands (it
/// would take back an answer used or given `always`, or split one answered
/// `together`) is left for the member: a machine's report or the member's
/// switch never fails for an ask. Never on raising the ask. Whether it
/// answered any.
pub(crate) fn computer_use_ready(ctx: &mut Ctx, node: &Node) -> R<bool> {
    if node.revoked || !node.cua.enabled || node.computer_use.is_none() {
        return Ok(false);
    }
    let asks = ctx.list::<Ask>(UNANSWERED_COMPUTER_USE, &[Sql::Text(node.id.to_string())])?;
    let ready = |spec: &PartSpec| matches!(spec, PartSpec::ComputerUse { node: Some(on), permissions, .. } if on == &node.id && super::cua::cua_ready_for(node, permissions));
    let given = MachineAnswer { through: super::cua::CUA_READY_THROUGH, value: AnswerValue::Yes, detail: json!({ "node": node.id }) };
    answered_by_itself(ctx, asks, &ready, &given)
}

/// How the record answers parts by itself ([`answered_by_itself`]): the
/// answer, through what, and what each part's event adds.
struct MachineAnswer {
    through: &'static str,
    value: AnswerValue,
    detail: serde_json::Value,
}

/// Each part of `asks` that `ready` takes, asked now and unanswered,
/// answered with `given`, as `computer_use_ready` answers a machine's
/// `computer_use` parts: an ask it answers whole is answered
/// (`AskAnswered`) and its asker told and woken; a part answered late on an
/// answered ask is told alone; one that opens a required follow-up opens
/// the ask again. An ask the answer cannot be given to as it stands is left
/// for the member. Whether it answered any.
fn answered_by_itself(ctx: &mut Ctx, asks: Vec<Ask>, ready: &dyn Fn(&PartSpec) -> bool, given_as: &MachineAnswer) -> R<bool> {
    let mut tells: Vec<Told> = Vec::new();
    let mut reopened: Vec<AskId> = Vec::new();
    let mut any = false;
    for before in asks {
        let Some((mut ask, given)) = answered_by_machine(&before, ready, given_as, ctx.now, ctx.rev) else {
            continue;
        };
        any = true;
        let ask_ref = ctx::row_ref(&ask);
        for (id, cleared) in &given {
            let mut detail = json!({ "part": id, "through": given_as.through, "always": false, "noted": false, "cleared": cleared });
            if let (Some(detail), Some(more)) = (detail.as_object_mut(), given_as.detail.as_object()) {
                detail.extend(more.iter().map(|(k, v)| (k.clone(), v.clone())));
            }
            // A secret kept for a branch this yes closes: the secrets
            // routines reach change (B28), as on a member's answer.
            if cleared.iter().any(|c| before.part(c).is_some_and(names_kept_secret)) {
                detail["secret"] = json!(true);
            }
            ctx.emit(EventKind::AskPartAnswered, ask_ref.clone(), detail);
        }
        ctx.put(&mut ask)?;
        if let Some(thread) = &ask.thread {
            hub::drop_told_attachments(ctx, thread, &files_cleared(&before, &ask))?;
        }
        // One message for the asker, as on a member's answer: what changed
        // (answers a closed branch took back, a follow-up opened), then the
        // answer.
        tells.extend(told_changed(&before, &ask));
        let parts: Vec<String> = given.iter().map(|(id, _)| id.clone()).collect();
        match (before.state, ask.state) {
            (AskState::Open, AskState::Answered) => {
                ctx.emit(EventKind::AskAnswered, ctx::row_ref(&ask), json!({}));
                tells.extend(told_asker(ctx, &ask, None, &[])?);
            }
            (AskState::Answered, AskState::Answered) => tells.extend(told_asker(ctx, &ask, Some(&parts), &[])?),
            (AskState::Answered, AskState::Open) => reopened.push(ask.id.clone()),
            _ => {}
        }
    }
    tell_each(ctx, tells)?;
    for ask in &reopened {
        reopened_for_hive(ctx, ask, FOLLOW_UP_OPENED, true)?;
    }
    Ok(any)
}

/// How an open sign-in ask is answered when a health check finds what it
/// names good again ([`integration_profile_healthy`], [`connection_healthy`]).
pub(crate) const INTEGRATION_HEALTH_THROUGH: &str = "integration_health";

/// The open or answered asks with a sign-in part (`connect`) still
/// unanswered that names one integration profile (`?`).
const UNANSWERED_CONNECT_PROFILE: &str = "state IN ('open', 'answered') \
     AND EXISTS (SELECT 1 FROM json_each(body, '$.parts') AS part \
     WHERE json_extract(part.value, '$.spec.kind') = 'connect' \
     AND json_extract(part.value, '$.spec.integration_profile') = ? \
     AND json_extract(part.value, '$.answer') IS NULL)";

/// [`UNANSWERED_CONNECT_PROFILE`], of one connection (`?`).
const UNANSWERED_CONNECT_CONNECTION: &str = "state IN ('open', 'answered') \
     AND EXISTS (SELECT 1 FROM json_each(body, '$.parts') AS part \
     WHERE json_extract(part.value, '$.spec.kind') = 'connect' \
     AND json_extract(part.value, '$.spec.connection') = ? \
     AND json_extract(part.value, '$.answer') IS NULL)";

/// The answer a sign-in part is given by itself: signed in, nothing kept.
fn signed_in_by_itself() -> AnswerValue {
    AnswerValue::Given { kept: None, secret: None, saved: None, fresh: false, how_kept: None, replace: false, kept_for: None }
}

/// An integration's profile found good again by a check
/// (`hub.integration_profile_checked`): each unanswered sign-in part
/// naming it, asked now, is answered by itself (signed in, through
/// [`INTEGRATION_HEALTH_THROUGH`]), as `computer_use_ready` answers a
/// machine's: the ask it answers whole is answered and its asker told.
pub(crate) fn integration_profile_healthy(ctx: &mut Ctx, profile: &IntegrationProfileRow) -> R<bool> {
    let asks = ctx.list::<Ask>(UNANSWERED_CONNECT_PROFILE, &[Sql::Text(profile.id.to_string())])?;
    let ready = |spec: &PartSpec| matches!(spec, PartSpec::Connect { integration_profile: Some(named), .. } if named == &profile.id);
    let given = MachineAnswer { through: INTEGRATION_HEALTH_THROUGH, value: signed_in_by_itself(), detail: json!({ "integration_profile": profile.id }) };
    answered_by_itself(ctx, asks, &ready, &given)
}

/// [`integration_profile_healthy`], of a connection found good again
/// (`hub.connection_checked`).
pub(crate) fn connection_healthy(ctx: &mut Ctx, connection: &Connection) -> R<bool> {
    let asks = ctx.list::<Ask>(UNANSWERED_CONNECT_CONNECTION, &[Sql::Text(connection.id.to_string())])?;
    let ready = |spec: &PartSpec| matches!(spec, PartSpec::Connect { connection: Some(named), .. } if named == &connection.id);
    let given = MachineAnswer { through: INTEGRATION_HEALTH_THROUGH, value: signed_in_by_itself(), detail: json!({ "connection": connection.id }) };
    answered_by_itself(ctx, asks, &ready, &given)
}

/// The open asks with a sign-in part (`connect`) still unanswered naming
/// one integration profile (first `?`) or one connection (second `?`).
const OPEN_CONNECT_FOR: &str = "state = 'open' \
     AND EXISTS (SELECT 1 FROM json_each(body, '$.parts') AS part \
     WHERE json_extract(part.value, '$.spec.kind') = 'connect' \
     AND json_extract(part.value, '$.answer') IS NULL \
     AND (json_extract(part.value, '$.spec.integration_profile') = ? \
          OR json_extract(part.value, '$.spec.connection') = ?))";

/// One sign-in ask open at a time per integration profile or connection:
/// an ask raised with a sign-in part naming one that an open ask asks
/// already (unanswered) is refused, so the member is never asked twice for
/// one sign-in, whoever asks. The open ask is named only to a caller that
/// sees it (the member, the hub, or a thread whose sight holds it): any
/// other is told one is open, never which, so no id crosses a sealed wall.
/// A profile's sign-in names a profile there, of the integration it names.
fn connect_once(ctx: &Ctx, parts: &[NewPart]) -> R<()> {
    for part in parts {
        let PartSpec::Connect { connection, integration_profile, integration_id, .. } = &part.spec else { continue };
        if let Some(profile) = integration_profile {
            let Some(row) = ctx.get::<IntegrationProfileRow>(profile.as_str())? else {
                return invalid(format!("no integration profile {profile}"));
            };
            if integration_id.as_deref().map(str::trim) != Some(row.integration_id.as_str()) {
                return invalid(format!("the `integration_profile` is a profile of {}: name that `integration_id`", row.integration_id));
            }
        }
        if connection.is_none() && integration_profile.is_none() {
            continue;
        }
        let key = |id: Option<String>| id.map_or(Sql::Null, Sql::Text);
        let open = ctx.list::<Ask>(OPEN_CONNECT_FOR, &[key(integration_profile.as_ref().map(|p| p.to_string())), key(connection.as_ref().map(|c| c.to_string()))])?;
        let Some(ask) = open.into_iter().next() else { continue };
        let seen = match &ctx.actor {
            Actor::Member { .. } | Actor::Hub => true,
            Actor::Thread { thread } => match ctx.get::<Thread>(thread.as_str())? {
                Some(row) => super::sight::Viewer::thread(ctx, &row)?.sees_ask(ctx, &ask)?,
                None => false,
            },
            _ => false,
        };
        if seen {
            return conflict(format!("ask {} already asks the member for this sign-in: update or withdraw it, never ask twice", ask.id));
        }
        return conflict("a sign-in ask for it is open already: never ask twice");
    }
    Ok(())
}

/// `hub.ask_spend_status`: the payment provider's request a spend part
/// names (`spend_request_id`) moved on. Its status, step-up and lapse are
/// kept on the part; a status that settles it ([`spend_settles`]) answers
/// the part, as the member's own say in the provider's app (approved: yes;
/// denied, expired, cancelled: no), through [`SPEND_PROVIDER_THROUGH`],
/// once: an ask it answers whole is answered (`AskAnswered`) and its asker
/// told and woken, as on a member's answer. An answered or withdrawn part
/// is never answered again. A payment the member denied that the provider
/// let through is told in the Inbox in the same step
/// ([`denied_spend_notice`]).
pub(crate) fn spend_status(ctx: &mut Ctx, a: &AskSpendStatus) -> R<Output> {
    if !SpendLink::id_ok(&a.spend_request_id) || !SpendLink::id_ok(&a.approval_status) {
        return invalid("`spend_request_id` and `approval_status` are ids: letters, digits, `_` and `-`");
    }
    if let Some(next) = &a.next_action {
        let url_bad = next.action_url.as_deref().is_some_and(|url| SpendLink::url(url).is_none());
        let message_bad = next.display_message.as_deref().is_some_and(|m| !SpendLink::word_ok(m, SPEND_MESSAGE_MOST) || SpendLink::holds_card_number(m));
        let resolution_bad = next.resolution.as_deref().is_some_and(|r| !SpendLink::id_ok(r));
        if url_bad || message_bad || resolution_bad || !SpendLink::word_ok(&next.kind, SPEND_WORD_MOST) {
            return invalid("a step-up's `kind` is plain words, its `action_url` an `https` address, its message plain words with no card's number");
        }
    }
    if a.amount.is_some_and(|amount| amount <= 0) || a.currency.as_deref().is_some_and(|c| !SpendLink::currency_ok(c)) {
        return invalid("a request's `amount` is above zero, in minor units, and its `currency` a code");
    }
    // A payee is kept cut at `SPEND_VENDOR_MOST`, as the hub cuts it; one
    // holding a card's number or a control character is never kept, and
    // never fails the status it came with (its step-up, its settling).
    let vendor_now = a.vendor.as_deref().and_then(SpendLink::vendor_clamped);
    let mut ask: Ask = ctx.need(a.ask.as_str())?;
    // Only the hub's own ask for a provider's request is the provider's to
    // settle: one a thread raised naming the same request never is.
    if !ask.provider_spend() {
        return not_allowed(format!("{} is not the hub's ask for a payment provider's request: the provider never answers it", ask.id));
    }
    let Some(index) = ask.parts.iter().position(|p| matches!(&p.spec, PartSpec::Spend { spend_request_id: Some(id), .. } if id == &a.spend_request_id)) else {
        return invalid(format!("no spend part of {} names the request {}", ask.id, a.spend_request_id));
    };
    if ask.state == AskState::Withdrawn {
        return Ok(Output::Skipped { reason: "the ask was withdrawn".into() });
    }
    let before = ask.clone();
    let mut settles = spend_settles(&a.approval_status);
    let status = a.approval_status.trim().to_ascii_lowercase();
    let unanswered = ask.parts[index].answer.is_none();
    let provider = match &ask.parts[index].spec {
        PartSpec::Spend { integration_id: Some(id), .. } => id.clone(),
        _ => "the payment provider".to_owned(),
    };
    // A yes is kept only for what the part says: the very amount, in the
    // very currency. A request the provider says is for another amount (or
    // currency, or payee) is written to the part, which waits on: the
    // member's yes, on the provider's page, was to what it says now. A
    // status that leaves its amount or currency out holds no yes back for
    // it: the part's are the hub's own, from the provider, already.
    let (said_amount, said_currency) = match &ask.parts[index].spec {
        PartSpec::Spend { amount, currency, .. } => (*amount, currency.trim().to_owned()),
        _ => (None, String::new()),
    };
    let amount_differs = a.amount.is_some_and(|now| Some(now) != said_amount);
    let currency_differs = a.currency.as_deref().map(str::trim).filter(|c| !c.is_empty()).is_some_and(|now| !now.eq_ignore_ascii_case(&said_currency));
    let facts_match = !amount_differs && !currency_differs;
    if settles == Some(true) && !facts_match {
        settles = None;
    }
    if let PartSpec::Spend { approval_status, next_action, expires_at, amount, currency, vendor, .. } = &mut ask.parts[index].spec {
        *approval_status = Some(status.clone());
        // A settled request asks for no more step-up.
        *next_action = if settles.is_some() { None } else { a.next_action.clone() };
        if a.expires_at.is_some() {
            *expires_at = a.expires_at;
        }
        if let Some(now) = a.amount {
            *amount = Some(now);
        }
        if let Some(now) = a.currency.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
            if !now.eq_ignore_ascii_case(currency.trim()) {
                *currency = now.to_ascii_uppercase();
            }
        }
        if let Some(now) = vendor_now {
            *vendor = now;
        }
    }
    let part_id = ask.parts[index].id.clone();
    let mut cleared: Vec<String> = Vec::new();
    let answering = settles.filter(|_| unanswered && ask.part_is_active(&part_id));
    if let Some(yes) = answering {
        let slot = &mut ask.parts[index];
        slot.answer = Some(PartAnswer {
            value: if yes { AnswerValue::Yes } else { AnswerValue::No },
            note: format!("{status} in {provider}"),
            by: None,
            hive: None,
            at: ctx.now,
            through: SPEND_PROVIDER_THROUGH.to_owned(),
            on: AnsweredOn { version: None, last_message: slot.on.as_ref().and_then(|on| on.last_message.clone()) },
            used: None,
            lapsed: None,
            note_files: Vec::new(),
            note_stored: Vec::new(),
            note_refs: Vec::new(),
            approved_for: None,
        });
        slot.asked_again = None;
        cleared = clear_unasked(&mut ask)?;
        match ask.state {
            AskState::Open if ask.all_required_answered() => ask.state = AskState::Answered,
            AskState::Answered if !ask.all_required_answered() => {
                kept_together(&before, &ask)?;
                ask.state = AskState::Open;
                mark_surfaced(&mut ask, ctx.now, ctx.rev);
            }
            _ => {}
        }
    }
    if ask == before {
        return Ok(Output::Skipped { reason: "the request stands so already".into() });
    }
    ctx.put(&mut ask)?;
    let ask_ref = ctx::row_ref(&ask);
    ctx.emit(
        EventKind::AskSpendStatus,
        ask_ref.clone(),
        json!({ "part": part_id, "spend_request_id": a.spend_request_id, "approval_status": status, "settled": answering.is_some() }),
    );
    denied_spend_notice(ctx, &ask, index)?;
    if answering.is_none() {
        return Ok(Output::Done);
    }
    ctx.emit(
        EventKind::AskPartAnswered,
        ask_ref,
        json!({ "part": part_id, "through": SPEND_PROVIDER_THROUGH, "always": false, "noted": true, "cleared": cleared }),
    );
    if let Some(thread) = &ask.thread {
        hub::drop_told_attachments(ctx, thread, &files_cleared(&before, &ask))?;
    }
    let mut tells: Vec<Told> = told_changed(&before, &ask).into_iter().collect();
    match (before.state, ask.state) {
        (AskState::Open, AskState::Answered) => {
            ctx.emit(EventKind::AskAnswered, ctx::row_ref(&ask), json!({}));
            tells.extend(told_asker(ctx, &ask, None, &[])?);
        }
        (AskState::Answered, AskState::Answered) => tells.extend(told_asker(ctx, &ask, Some(std::slice::from_ref(&part_id)), &[])?),
        _ => {}
    }
    tell_each(ctx, tells)?;
    if before.state == AskState::Answered && ask.state == AskState::Open {
        reopened_for_hive(ctx, &ask.id, FOLLOW_UP_OPENED, true)?;
    }
    Ok(Output::Done)
}

/// `hub.ask_secret_lease_status`: a `secret_lease` part's vault lock or
/// lease moved on, as the hub's lease registry found it. Each field given
/// is kept; an unlock says until when (later than now), any other state
/// clears it; a lease once ended never comes back; and its id is the one
/// the part's yes stamped. There is no field for a secret's value.
pub(crate) fn secret_lease_status(ctx: &mut Ctx, a: &AskSecretLeaseStatus) -> R<Output> {
    if !matches!(ctx.actor, Actor::Hub) {
        return not_allowed("a lease's vault and status are the hub's alone");
    }
    if a.vault_state.is_none() && a.vault_unlocked_until.is_none() && a.lease_id.is_none() && a.lease_expires_at.is_none() && a.lease_status.is_none() {
        return invalid("say what moved on: `vault_state`, `lease_id`, `lease_expires_at` or `lease_status`");
    }
    if a.lease_id.as_deref().is_some_and(|id| !lease_id_ok(id)) {
        return invalid("a `lease_id` is a lease's (`slse_…`)");
    }
    if a.verified_via.as_deref().is_some_and(|via| !LEASE_VERIFIED_VIA.contains(&via)) {
        return invalid(format!("`verified_via` is one of {}", LEASE_VERIFIED_VIA.join(", ")));
    }
    match a.vault_state {
        Some(VaultLockState::Unlocked) if a.vault_unlocked_until.is_none_or(|until| until <= ctx.now) => {
            return invalid("an unlock says until when (`vault_unlocked_until`), later than now");
        }
        Some(VaultLockState::Unlocked) => {}
        _ if a.vault_unlocked_until.is_some() => return invalid("`vault_unlocked_until` goes with `vault_state: unlocked`"),
        _ => {}
    }
    let mut ask: Ask = ctx.need(a.ask.as_str())?;
    let Some(index) = ask.parts.iter().position(|p| p.id == a.part && matches!(p.spec, PartSpec::SecretLease { .. })) else {
        return invalid(format!("{} has no secret lease part `{}`", ask.id, a.part));
    };
    // A withdrawn ask's lease may still end (revoked, expired, used), so
    // nothing reads it as live; its vault is never unlocked for it again.
    let withdrawn = ask.state == AskState::Withdrawn;
    let ending = a.lease_status.is_some_and(|status| matches!(status, SecretLeaseStatus::Revoked | SecretLeaseStatus::Expired | SecretLeaseStatus::Used));
    if withdrawn && !ending {
        return Ok(Output::Skipped { reason: "the ask was withdrawn".into() });
    }
    let a = &if withdrawn { AskSecretLeaseStatus { vault_state: None, vault_unlocked_until: None, lease_expires_at: None, ..a.clone() } } else { a.clone() };
    let before = ask.clone();
    let PartSpec::SecretLease { vault_state, vault_unlocked_until, lease_id, lease_expires_at, lease_status, .. } = &mut ask.parts[index].spec else {
        return invalid("only a secret lease part");
    };
    if let Some(state) = a.vault_state {
        *vault_state = Some(state);
        *vault_unlocked_until = a.vault_unlocked_until.filter(|_| state == VaultLockState::Unlocked);
    }
    if let Some(id) = &a.lease_id {
        if lease_id.as_ref().is_some_and(|kept| kept != id) {
            return conflict("that part lends another lease");
        }
        *lease_id = Some(id.clone());
    }
    if let Some(at) = a.lease_expires_at {
        *lease_expires_at = Some(at);
    }
    if let Some(status) = a.lease_status {
        if lease_status.is_some_and(|kept| kept.is_settled() && kept != status) {
            return conflict("that lease has ended: it never comes back");
        }
        if !matches!(status, SecretLeaseStatus::Pending | SecretLeaseStatus::Denied) && lease_id.is_none() {
            return invalid("a lease lent, used, expired or revoked names its `lease_id`");
        }
        *lease_status = Some(status);
    }
    if ask == before {
        return Ok(Output::Skipped { reason: "the lease stands so already".into() });
    }
    let (state_now, status_now) = match &ask.parts[index].spec {
        PartSpec::SecretLease { vault_state, lease_status, .. } => (*vault_state, *lease_status),
        _ => (None, None),
    };
    ctx.put(&mut ask)?;
    let mut detail = json!({ "part": a.part, "vault_state": state_now, "lease_status": status_now });
    if let Some(via) = &a.verified_via {
        detail["verified_via"] = json!(via);
    }
    ctx.emit(EventKind::AskSecretLeaseStatus, ctx::row_ref(&ask), detail);
    Ok(Output::Done)
}

/// `hub.ask_unlock_kind`: the item a `vault_unlock` part names was saved as
/// another kind while the part waits. Only how it is shown moves on: the
/// part is no newer for it (`updated_rev`), so an answer on its way is
/// still taken, and nobody is told. One answered, withdrawn with its ask,
/// or ruled out by an answered ask's own answers, stays as it was.
pub(crate) fn unlock_kind(ctx: &mut Ctx, a: &AskUnlockKind) -> R<Output> {
    if !matches!(ctx.actor, Actor::Hub) {
        return not_allowed("what kind of item an unlock names is the hub's alone to say");
    }
    let mut ask: Ask = ctx.need(a.ask.as_str())?;
    if ask.state == AskState::Withdrawn {
        return Ok(Output::Skipped { reason: "the ask was withdrawn".into() });
    }
    // On an answered ask, a part its answers rule out waits for nothing.
    let asked = ask.state == AskState::Open || ask.part_is_active(&a.part);
    let Some(Part { spec: PartSpec::VaultUnlock { secret_kind, .. }, answer, .. }) = ask.parts.iter_mut().find(|p| p.id == a.part) else {
        return invalid(format!("{} has no vault unlock part `{}`", a.ask, a.part));
    };
    if answer.is_some() {
        return Ok(Output::Skipped { reason: "the part is answered".into() });
    }
    if !asked {
        return Ok(Output::Skipped { reason: "the part is not active".into() });
    }
    if *secret_kind == Some(a.secret_kind) {
        return Ok(Output::Skipped { reason: "it says that kind already".into() });
    }
    *secret_kind = Some(a.secret_kind);
    ctx.put(&mut ask)?;
    ctx.emit(EventKind::AskUpdated, ctx::row_ref(&ask), json!({ "by": ctx.actor, "reason": "the item it unlocks is kept as another kind now", "part": a.part }));
    Ok(Output::Done)
}

/// The parts a machine's yes answered, each with the answers it took back
/// (`clear_unasked`), in order.
type MachineYeses = Vec<(String, Vec<String>)>;

/// `before` with each of its `computer_use` parts about `node` that is
/// asked now, unanswered and ready answered yes by the machine, one at a
/// time (an answer may stop asking the next), and its state after, as
/// `answer_part` and `kept_together` leave a member's: with each part
/// answered and the answers it took back. None when it answers nothing, or
/// when the ask cannot take it as it stands: a branch it closes holds an
/// answer used or given `always`, or it would open a required follow-up on
/// an ask answered `together`.
fn answered_by_machine(before: &Ask, ready: &dyn Fn(&PartSpec) -> bool, given_as: &MachineAnswer, now: Millis, rev: Revision) -> Option<(Ask, MachineYeses)> {
    let mut ask = before.clone();
    let mut given: MachineYeses = Vec::new();
    let ids: Vec<String> = before
        .parts
        .iter()
        .filter(|part| ready(&part.spec))
        .map(|part| part.id.clone())
        .collect();
    for id in ids {
        if !ask.part_is_active(&id) {
            continue;
        }
        let slot = ask.parts.iter_mut().find(|p| p.id == id)?;
        if slot.answer.is_some() || !ready(&slot.spec) {
            continue;
        }
        slot.answer = Some(PartAnswer {
            value: given_as.value.clone(),
            note: String::new(),
            by: None,
            hive: None,
            at: now,
            through: given_as.through.to_owned(),
            on: AnsweredOn { version: None, last_message: slot.on.as_ref().and_then(|on| on.last_message.clone()) },
            used: None,
            lapsed: None,
            note_files: Vec::new(),
            note_stored: Vec::new(),
            note_refs: Vec::new(),
            approved_for: None,
        });
        slot.asked_again = None;
        let cleared = clear_unasked(&mut ask).ok()?;
        given.push((id, cleared));
    }
    if given.is_empty() {
        return None;
    }
    match ask.state {
        AskState::Open if ask.all_required_answered() => ask.state = AskState::Answered,
        AskState::Answered if !ask.all_required_answered() => {
            kept_together(before, &ask).ok()?;
            ask.state = AskState::Open;
            mark_surfaced(&mut ask, now, rev);
        }
        _ => {}
    }
    Some((ask, given))
}

/// Why an answered ask is open again when a late answer opened a required
/// follow-up ([`reopened_for_hive`]).
const FOLLOW_UP_OPENED: &str = "a later answer opened a required follow-up";

/// Each file an answer uploads is handed to the asker whole: the hub gave
/// its whole record beside the answer (`kept_files`), the same file the ask
/// keeps what shows of. The ask never keeps the rest (where the hub keeps
/// it, its hash), so it is never taken from anywhere else.
fn kept_whole(value: &AnswerValue, noted: &[StoredFile], kept: &[AttachmentMeta]) -> R<()> {
    let uploaded = match value {
        AnswerValue::Files { stored, .. } => stored.as_slice(),
        _ => &[],
    };
    kept_each(uploaded.iter().chain(noted), kept)
}

/// Each of `files` is one the hub gave its whole record of (`kept`).
fn kept_each<'a>(files: impl IntoIterator<Item = &'a StoredFile>, kept: &[AttachmentMeta]) -> R<()> {
    for file in files {
        if !kept.iter().any(|meta| StoredFile::from(meta) == *file) {
            return invalid(format!("no file `{}` is kept on the hub: upload it with `attachment.upload` and name the id it gives", file.id));
        }
    }
    Ok(())
}

/// Why a custom plugin's approval is refused from a row's tick
/// ([`plugin_yes_in_passing`]). An app that has no words of its own for it
/// opens the ask and says to try again, which there is taken.
const PLUGIN_YES_IN_PASSING: &str = "a custom plugin is approved on its own ask, opened, once what it may do is read: answer that ask by itself (`ask.answer`)";

/// Whether `one` is a yes to a custom plugin's approval still open in
/// `ask`. Given among several answers it comes from a row's tick or a
/// sweep: the opened ask, which has that one part, sends `ask.answer`.
fn plugin_yes_in_passing(ask: &Ask, one: &OneAnswer) -> bool {
    ask.state == AskState::Open && matches!(one.value, AnswerValue::Yes) && ask.part(&one.part).is_some_and(|part| part.answer.is_none() && part.spec.approves_plugin())
}

/// Several answers in one step. All of them stand, or none does, but for
/// the asks left to the member: what "Take all" never takes, and a custom
/// plugin's approval in a sweep of several asks.
pub(crate) fn answer_many(ctx: &mut Ctx, a: &AskAnswerMany) -> R<Output> {
    not_a_views(ctx, "ask.answer_many")?;
    let member = members_or_assistants(ctx, "ask.answer_many", None)?;
    // The owner's assistant thread answers as the member it acts for.
    let assistant = (!matches!(ctx.actor, Actor::Member { .. })).then(|| member.clone());
    let acting = assistant.as_ref().and(ctx.actor.thread().cloned());
    let through = through_of(&a.through, assistant.is_some());
    if a.answers.is_empty() {
        return invalid("there is nothing to answer");
    }
    // Each ask, whether it was answered before, and the parts this step
    // answered.
    let mut asks: BTreeMap<AskId, (Ask, bool, Vec<String>)> = BTreeMap::new();
    // What each ask is given, in the order given; and each as it was.
    let mut given: BTreeMap<AskId, Vec<&OneAnswer>> = BTreeMap::new();
    let mut changed: BTreeMap<AskId, Ask> = BTreeMap::new();
    // What "Take all" never takes: the member answers each himself.
    let mut left: Vec<AskId> = Vec::new();
    for one in &a.answers {
        if left.contains(&one.ask) {
            continue;
        }
        if !asks.contains_key(&one.ask) {
            let ask: Ask = ctx.need(one.ask.as_str())?;
            if ask.outside_or_deleting() {
                left.push(one.ask.clone());
                continue;
            }
            // The assistant's yes to one is refused below, in its own words.
            if assistant.is_none() && a.answers.iter().any(|given| given.ask == one.ask && plugin_yes_in_passing(&ask, given)) {
                // An app sends an ask it is told was left again, part by
                // part (`ask.answer`), which is the opened ask's own yes. A
                // tick sends its one ask alone: refused, so nothing is sent
                // again and the ask opens instead.
                if a.answers.iter().all(|given| given.ask == one.ask) {
                    return conflict(PLUGIN_YES_IN_PASSING);
                }
                left.push(one.ask.clone());
                continue;
            }
            let was = ask.state == AskState::Answered;
            asks.insert(one.ask.clone(), (ask, was, Vec::new()));
        }
        given.entry(one.ask.clone()).or_default().push(one);
    }
    // Each ask's answers in the order its parts are asked: one that opens or
    // closes a follow-up comes first, whatever the order given, so every
    // answer taken is kept; a part not asked once the others are answered is
    // refused.
    for (id, given) in given {
        let Some((ask, _, parts)) = asks.get_mut(&id) else { continue };
        let before = ask.clone();
        let ordered = in_reading_order(&ask.parts, &given);
        for (n, one) in ordered.iter().enumerate() {
            parts.push(one.part.clone());
            if assistant.is_some() {
                assistant_may_answer(ctx, ask, &one.part)?;
                assistant_may_approve_card(ctx, ask, &one.part, &one.value)?;
            }
            acting_as(ctx, assistant.as_ref(), |ctx| answer_part(ctx, &mut *ask, &one.part, &one.value, &one.note, Noted::of(&one.note_files, &one.note_stored, &one.note_refs), through, &Answerer::Member(member.clone()), one.expect_rev, acting.as_ref(), &ordered[n + 1..]))?;
            kept_whole(&one.value, &one.note_stored, &a.kept_files)?;
        }
        kept_together(&before, ask)?;
        changed.insert(id, before);
    }
    let mut count = 0;
    // Answered before and open again: a follow-up an answer opened.
    let mut reopened: Vec<AskId> = Vec::new();
    // What each asking thread is told, in the order of its asks
    // ([`tell_each`]).
    let mut told: Vec<Told> = Vec::new();
    // The files of answers a closed branch took back, for each thread.
    let mut cleared: Vec<(ThreadId, Vec<AttachmentId>)> = Vec::new();
    for (id, (mut ask, was_answered, parts)) in asks {
        ctx.put(&mut ask)?;
        if let (Some(thread), Some(before)) = (&ask.thread, changed.get(&id)) {
            let gone = files_cleared(before, &ask);
            if !gone.is_empty() {
                match cleared.iter_mut().find(|(t, _)| t == thread) {
                    Some((_, ids)) => ids.extend(gone),
                    None => cleared.push((thread.clone(), gone)),
                }
            }
        }
        // Decided by where the batch left it: answered now and not before,
        // still answered, or opened again by a follow-up an answer opened.
        let now_answered = ask.state == AskState::Answered;
        if was_answered && ask.state == AskState::Open {
            reopened.push(id.clone());
        }
        let mut tells: Vec<Told> = changed
            .get(&id)
            .and_then(|before| told_changed(before, &ask))
            .into_iter()
            .collect();
        if now_answered && !was_answered {
            count += 1;
            ctx.emit(EventKind::AskAnswered, ctx::row_ref(&ask), json!({}));
            tells.extend(told_asker(ctx, &ask, None, &a.kept_files)?);
        } else if now_answered {
            tells.extend(told_asker(ctx, &ask, Some(&parts), &a.kept_files)?);
        }
        told.extend(tells);
    }
    // Taken out before anything new is told, once every ask is written.
    for (thread, ids) in cleared {
        hub::drop_told_attachments(ctx, &thread, &ids)?;
    }
    tell_each(ctx, told)?;
    for ask in &reopened {
        reopened_for_hive(ctx, ask, FOLLOW_UP_OPENED, true)?;
    }
    Ok(Output::Batch {
        answered: count,
        left: left.len() as u32,
        left_asks: left,
    })
}

/// A member can take an answer back until it has been used.
pub(crate) fn take_back(ctx: &mut Ctx, a: &AskTakeBack) -> R<Output> {
    not_a_views(ctx, "ask.take_back")?;
    let mut ask: Ask = ctx.need(a.ask.as_str())?;
    members_or_assistants(ctx, "ask.take_back", Some(&ask))?;
    if !ask.proved.is_empty() {
        return conflict("the answer has been used: it closed an item");
    }
    // Taken back, the ask would be open again for a thread that is gone.
    if let Some(thread) = &ask.thread {
        if !ctx.exists(RowKind::Thread, thread.as_str())? {
            return conflict("the thread that asked was removed");
        }
    }
    let was = ask.clone();
    let Some(slot) = ask.parts.iter_mut().find(|p| p.id == a.part) else {
        return invalid(format!("the ask has no part `{}`", a.part));
    };
    let Some(given) = &slot.answer else {
        return conflict("that part has no answer");
    };
    if given.used.is_some() {
        return conflict("the answer has been used");
    }
    // A yes that recorded an outward action, or lent a secret, was acted
    // on in its own step: a lease is ended with Revoke, never undone here.
    let acted = matches!(
        &slot.spec,
        PartSpec::OutwardDraft { outward_action_id: Some(_), .. } | PartSpec::PreflightApproval { outward_action_id: Some(_), .. } | PartSpec::SecretLease { lease_id: Some(_), .. }
    );
    if acted && matches!(given.value, AnswerValue::Yes) {
        return conflict("that yes was acted on at once (an outward action recorded, or a secret lent): revoke a lease in Inbox, or settle the outward action");
    }
    // Nor any answer to a payment provider's request: a yes is the
    // provider's own, and a no was carried out there as it was given (its
    // request cancelled), so an ask opened again would say it still waits.
    if matches!(&slot.spec, PartSpec::Spend { spend_request_id: Some(_), .. }) {
        return conflict("a payment handled in its provider cannot be taken back in Inbox");
    }
    let denied_lease = matches!(given.value, AnswerValue::No) && matches!(&slot.spec, PartSpec::SecretLease { lease_status: Some(SecretLeaseStatus::Denied), .. });
    let always = given
        .by
        .clone()
        .filter(|_| matches!(given.value, AnswerValue::Always { .. }));
    // What the asker was told of this answer, when it was told: it hears
    // that it is taken back, so it never acts on an answer undone.
    let harness = ask.from == AskFrom::Harness;
    let told = (ask.state == AskState::Answered && told_of(slot, given, harness))
        .then(|| answer_line(slot, given, harness, false));
    // Whether the answer taken back is one that carried the member's word
    // to the asker (his own approving answer, `tell_ask_thread`): the turn
    // it stamped acts on it no more.
    let carried = (given.by.is_some() && given.hive.is_none() && given.through != ASSISTANT_THROUGH && hands_word(&was, slot, given)).then_some(given.at);
    slot.answer = None;
    // A lease's no taken back waits again: nothing was lent on it.
    if denied_lease {
        if let PartSpec::SecretLease { lease_status, .. } = &mut slot.spec {
            *lease_status = Some(SecretLeaseStatus::Pending);
        }
    }
    // The follow-ups that hung on it are no longer asked: their answers go
    // too, and the asker hears of each it was told.
    let before = ask.clone();
    let cleared = clear_unasked(&mut ask)?;
    let mut lines: Vec<String> = told.into_iter().collect();
    if before.state == AskState::Answered {
        for id in &cleared {
            if let Some((part, given)) = before.part(id).and_then(|p| p.answer.as_ref().map(|g| (p, g))) {
                if told_of(part, given, harness) {
                    lines.push(answer_line(part, given, harness, false));
                }
            }
        }
    }
    if ask.state == AskState::Answered {
        ask.state = AskState::Open;
        mark_surfaced(&mut ask, ctx.now, ctx.rev);
    }
    // A no taken back may be a yes again: what its change puts a role on
    // shows on the later ones to it once more.
    if let Some(at) = ask.parts.iter().position(|p| p.id == a.part) {
        super::setting::later_reshown(ctx, &mut ask, at)?;
    }
    ctx.put(&mut ask)?;
    let mut detail = json!({ "part": a.part, "cleared": cleared });
    // A secret's kept name taken back with it: the secrets routines reach
    // change (B28).
    if was.parts.iter().any(|p| names_kept_secret(p) && ask.part(&p.id).is_some_and(|now| !names_kept_secret(now))) {
        detail["secret"] = json!(true);
    }
    ctx.emit(EventKind::AskTakenBack, ctx::row_ref(&ask), detail);
    // Files it handed the asker that it has not taken yet are never handed.
    if let Some(thread) = &ask.thread {
        hub::drop_told_attachments(ctx, thread, &files_cleared(&was, &ask))?;
    }
    // Told once, as the answered ask opens again, and for the whole ask: an
    // answer taken back after that, while it is open, was already covered,
    // so another part of it undone (a choice beside an approval) is never
    // left to be acted on. Never told back to the thread that took it back
    // itself (the owner's assistant thread, on its own ask), though what
    // waits to tell it the answer carries no word of the member's either.
    if let (false, Some(thread)) = (lines.is_empty(), &ask.thread) {
        let lines: Vec<String> = lines.iter().map(|line| format!("  - {}", line.replace('\n', "\n    "))).collect();
        let taken = if lines.len() == 1 { ONE_ANSWER } else { ANSWERS };
        let why = format!(
            "The member {}, which is open again:\n{}\n  Do not act on any answer to it until it is answered again; you are told when it is.",
            taken_back_words(taken, &ask.title),
            lines.join("\n")
        );
        // A hidden worker archived since it asked hears it in the live
        // check-in or a fresh worker, as an answer does: one told the
        // answer never acts on it undone.
        // Never carrying the member's word: an answer taken back approves
        // nothing, and the running turn its yes stamped keeps none of it
        // (a hub's steer keeps the turn's word, `run::steer_running`), nor
        // does a message put back from that turn (`direct::answer_taken_back`).
        if let Some(given_at) = carried.filter(|_| ctx.actor.thread() != Some(thread)) {
            if let Some(mut row) = ctx.get::<Thread>(thread.as_str())? {
                if super::direct::answer_taken_back(&mut row, given_at) {
                    ctx.put(&mut row)?;
                }
            }
        }
        // Said in the message that still waits to tell it the answer,
        // whatever run either is, never in a turn after that one's.
        if !hub::correct_told(ctx, thread, &ask.title, &why, TAKEN_BACK)? {
            hub::tell_ask_thread(ctx, thread, &[&ask.title], &[&why], &[], TAKEN_BACK, false)?;
        }
    }
    if let Some(member) = always {
        rule::always_taken_back(ctx, &ask.id, &member)?;
    }
    reopened_for_hive(ctx, &ask.id, "an answer to it was taken back", was.state == AskState::Answered)?;
    Ok(Output::Done)
}

/// Withdrawing an ask is never itself an answer, and never undoes an
/// earlier one: the answers its parts already have stay as they are.
pub(crate) fn withdraw(ctx: &mut Ctx, a: &AskWithdraw) -> R<Output> {
    not_a_views(ctx, "ask.withdraw")?;
    let mut ask: Ask = ctx.need(a.ask.as_str())?;
    if ask.state != AskState::Open {
        return conflict(format!("the ask is {}", ask.state.as_str()));
    }
    if !actor_may_withdraw(ctx, &ask)? {
        return not_allowed(
            "an ask is withdrawn by the thread that raised it, a thread that started that thread, the Hive of that thread's project, the owner's assistant thread, or a member",
        );
    }
    // Trimmed once: what is held, kept and told is the same note.
    let note = a.note.trim();
    // What is attached to it, held to all an answer's is (`answer_part`).
    // The actor is the caller itself here (the owner's assistant thread is
    // never made the member), so each reference is one the sender reads.
    let noted = hub::WithdrawnNoted {
        files: a.note_files.clone(),
        stored: noted_files(&a.note_files, &a.note_stored)?,
        refs: noted_refs(ctx, ask.thread.as_ref(), ask.project.as_ref(), &a.note_refs)?,
    };
    kept_each(&noted.stored, &a.kept_files)?;
    // Withdrawn by its own command: a member's is a dismissal, said so on
    // screen; the record's own withdrawals (a thread settled or removed, a
    // rule, an edit) leave it unmarked. What waits on its answer is let go
    // with it, however quiet: each wake on `ask.answered:<ask>` cancelled,
    // each item's wait on it resolved `withdrawn`, and a thread that did not
    // ask it, whose wake was cancelled, told so; the threads that asked are
    // told by the note below, and there only the one a blocking ask held,
    // when another thread withdrew it (`hub::withdraw_ask_explicit`).
    hub::withdraw_ask_explicit(ctx, &mut ask, note, noted)?;
    // A member's dismissal (or the owner's assistant's, for the owner) with
    // a note wakes each thread that asked, with the note: it is what to do
    // instead. Files or references alone are a note. With none it goes
    // quietly, blocking or not. A thread's own cleanup (the asker, a
    // starter, its Hive) and the hub's never wake a thread that asked, but
    // for one that stopped for the answer (`blocking`) to an ask another
    // thread withdrew, told once as it goes (`hub::held_asker`). What
    // `hub::withdraw_ask_explicit` lets go may still tell others: a thread
    // that did not ask, whose wake on the answer was cancelled, and the
    // project's Hive, of an item whose wait on it resolved or that comes back
    // from a park on it (as any resolved wait or fired park tells it; that may
    // be the asking check-in itself). Told after the ask is withdrawn, so a
    // blocking ask no longer holds it.
    // The note first: a quiet withdrawal reads nothing more.
    let attached = ask.withdrawn.as_ref().is_some_and(|w| w.note_attached());
    if (!note.is_empty() || attached)
        && (matches!(ctx.actor, Actor::Member { .. }) || owners_assistant_member(ctx, Some(&ask))?.is_some())
    {
        let mut threads: Vec<&ThreadId> = Vec::new();
        for thread in ask.thread.iter().chain(ask.merged.iter().filter_map(|m| m.thread.as_ref())) {
            if !threads.contains(&thread) {
                threads.push(thread);
            }
        }
        // The files whole, as the hub keeps them, in the order named.
        let files: Vec<AttachmentMeta> = a.note_files.iter().filter_map(|id| a.kept_files.iter().find(|meta| meta.id == *id)).cloned().collect();
        for thread in threads {
            // The references were resolved for the thread that asked: a
            // merged draft's thread is told only those it may see itself.
            let mut refs = ask.withdrawn.as_ref().map(|w| w.note_refs.clone()).unwrap_or_default();
            if ask.thread.as_ref() != Some(thread) {
                refs.clear();
                for r in &a.note_refs {
                    match super::attach::resolve_noted(ctx, Some(thread), ask.project.as_ref(), r) {
                        Ok(seen) => refs.push(seen),
                        Err(crate::ctx::Stop::No(_)) => {}
                        Err(stop) => return Err(stop),
                    }
                }
            }
            if note.is_empty() && files.is_empty() && refs.is_empty() {
                continue;
            }
            hub::tell_ask_thread(ctx, thread, &[&ask.title], &[&dismissed_line(&ask, note, &a.note_files, &a.note_stored, &refs)], &files, DISMISSED_CAME, false)?;
        }
    }
    Ok(Output::Done)
}

/// What a thread that asked is told of a dismissal: the note, then what
/// came attached to it, a line each as under an answer's note
/// ([`attached_items`]). Attachments alone are what to act on. With words
/// alone it is what the client draws ahead of it, word for word
/// (`client/sync/src/predict.ts`); with more, its start is.
fn dismissed_line(ask: &Ask, note: &str, files: &[AttachmentId], stored: &[StoredFile], refs: &[pill_proto::attach::Resolved]) -> String {
    let (said, lead, act) = if note.is_empty() {
        (":".to_owned(), "Attached:", "what is attached")
    } else {
        (format!(" a note:\n  {}", note.replace('\n', "\n  ")), "Attached to the note:", "the note above")
    };
    let mut line = format!("The member dismissed your ask \u{201c}{}\u{201d} ({}) with{said}", ask.title.trim(), ask.id);
    for item in attached_items(files, stored, refs, true) {
        line.push_str(&format!("\n  {lead} {item}"));
    }
    if !files.is_empty() {
        line.push_str("\n  The files uploaded come with this message.");
    }
    line.push_str(&format!("\n  Dismissing is not an answer; do not treat it as approval. Act on {act}, or raise a new ask if you still need a decision."));
    line
}

/// How a dismissal's note for a hidden worker archived since it asked is
/// said to the worker that takes it ([`hub::tell_ask_thread`]).
const DISMISSED_CAME: &str = "An ask was dismissed";

/// Whether the one acting may withdraw this ask, by the rules of
/// `ask.withdraw`: a member, or the hub, always; a thread only when it
/// raised the ask, started the thread that did, is the Hive of that
/// thread's own project ([`thread_withdraws`]), or is the owner's assistant
/// acting for the owner on an ask that is the owner's. Anything a thread
/// does that withdraws asks as a side effect (`thread.archive`) is held to
/// the same rule, so it never withdraws what `ask.withdraw` would refuse.
pub(crate) fn actor_may_withdraw(ctx: &Ctx, ask: &Ask) -> R<bool> {
    may_withdraw_as(ctx.conn, &ctx.actor, ask)
}

/// [`actor_may_withdraw`] read from the connection alone, for `actor`: so
/// what settling a thread would withdraw (`lifecycle.preflight`) is told by
/// the same rule `thread.archive` applies.
pub(crate) fn may_withdraw_as(conn: &rusqlite::Connection, actor: &Actor, ask: &Ask) -> R<bool> {
    let thread = match actor {
        Actor::Thread { thread } => thread,
        // A view withdraws no ask, even one it raised (`not_a_views`).
        Actor::Page { .. } => return Ok(false),
        _ => return Ok(true),
    };
    if ask.thread.as_ref() == Some(thread) {
        return Ok(true);
    }
    let is_assistant = ctx::get::<Workspace>(conn, WORKSPACE_KEY)?.is_some_and(|w| w.assistant_thread.as_ref() == Some(thread));
    if is_assistant {
        // The owner's assistant acts strictly as the owner: never
        // withdraws another member's ask, even one its own helper raised.
        let Some(owner) = owners_assistant_caller(conn, actor)? else {
            return Ok(false);
        };
        return Ok(ask.to.as_ref().is_none_or(|to| to == &owner));
    }
    thread_withdraws(conn, ask, thread)
}

/// Whether settling `thread` (`thread.archive`) withdraws `ask`, an open
/// ask it raised: one nobody acts on once the thread is settled. A hidden
/// hub thread (a check-in, a scoped Hive worker) keeps every ask, as an
/// answer for one opens a fresh worker for the same scope. So does a
/// change the record applies by itself on the member's yes, with no thread
/// needed (an outcome, a routine, a project's memory, a role, a setting
/// other than a job's start): it stays under Settled, answerable, and comes
/// back with the thread. Everything else goes: an agent's question, a
/// harness's request, a job's gate, a pick, a send. Shared by
/// `thread.archive` and its preflight (`lifecycle.preflight`).
///
/// An outcome, a routine, a project's memory or a setting is raised only by
/// its own command (`ask.raise` refuses each), so the record raised it
/// whatever `record_raised` says: a row from before that mark (2026-12-09)
/// reads it false, and is kept the same (as `ask.update` already judges
/// them). A role's change is judged by the mark alone: a member may put one
/// in a plain ask, which applies nothing by itself.
pub(crate) fn thread_archive_withdraws_ask(thread: &Thread, ask: &Ask) -> bool {
    if thread.origin.is_hidden_hub() {
        return false;
    }
    let applies_itself = ask.parts.iter().any(|part| match &part.spec {
        PartSpec::Change { of: Some(of), .. } => match of {
            ChangeOf::Outcome { .. } | ChangeOf::Routine { .. } | ChangeOf::Memory { .. } | ChangeOf::ProjectSetup { .. } => true,
            ChangeOf::Setting { command } => !matches!(**command, Command::JobStart(_)),
            ChangeOf::Role { .. } => ask.record_raised,
            ChangeOf::Rule { .. } => false,
        },
        _ => false,
    });
    !applies_itself
}

/// Whether a thread may withdraw an ask: the thread that raised it, one
/// that started that thread at any depth, or a Hive thread that writes of
/// that thread's own project ([`super::registry::thread_answers_for`]). Judged
/// by the raising thread, not `ask.project`, which may be its item's: a
/// Hive never withdraws an ask a thread outside its project raised (in
/// another project, or in none). An ask no thread raised is the member's
/// to withdraw.
fn thread_withdraws(conn: &rusqlite::Connection, ask: &Ask, thread: &ThreadId) -> R<bool> {
    let Some(raiser) = &ask.thread else {
        return Ok(false);
    };
    if raiser == thread {
        return Ok(true);
    }
    let Some(row) = ctx::get::<Thread>(conn, raiser.as_str())? else {
        return Ok(false);
    };
    super::registry::thread_answers_for(conn, thread, &row)
}

// ------------------------------------------------- escalating, rerouting

/// An open ask raised to Hive (`for_hive`) passed on to the member's Needs
/// you (`ask.escalate`): by the Hive thread it was raised to, or any other
/// Hive thread of the ask's project (whoever may answer it may instead hand
/// it on). It is the member's then, as if raised through that thread
/// (`via`), and only `to` answers it when named. Another project's Hive, a
/// thread that is not Hive, the member and the hub are refused: the member
/// sees no ask raised to Hive, and the hub hands asks on itself only when
/// their Hive thread goes ([`reroute_for_hive`]). An ask across a sealed
/// compartment the thread does not see is refused as no ask at all
/// (`setting::guard`).
pub(crate) fn escalate(ctx: &mut Ctx, a: &AskEscalate) -> R<Output> {
    not_a_views(ctx, "ask.escalate")?;
    let Actor::Thread { thread } = ctx.actor.clone() else {
        return not_allowed("an ask raised to Hive is passed on to the member by a Hive thread of its project");
    };
    let mut ask: Ask = ctx.need(a.ask.as_str())?;
    if ask.state != AskState::Open {
        return conflict(format!("the ask is {}", ask.state.as_str()));
    }
    let Some(from) = ask.for_hive.clone() else {
        return conflict("the ask is already the member's, not Hive's");
    };
    if thread != from && !hive_of_asks_project(ctx, &ask, &thread)? {
        return not_allowed("an ask raised to Hive is passed on to the member only by a Hive thread of its project");
    }
    // A member's ask holds only the member's answers.
    if answered_by_hive(&ask) {
        return conflict("Hive already answered part of this ask: answer the rest, or withdraw it and raise the member's own");
    }
    if let Some(member) = &a.to {
        let row: Member = ctx.need(member.as_str())?;
        if row.revoked {
            return invalid(format!("{} is revoked: name a member who is still in the workspace", row.name));
        }
        lease_addressee_ok(&row, ask.parts.iter().map(|p| &p.spec))?;
        ask.to = Some(member.clone());
    }
    ask.for_hive = None;
    ask.via = Some(thread.clone());
    // Now the member's: at the top of their Inbox, however long ago it was
    // raised to Hive.
    mark_surfaced(&mut ask, ctx.now, ctx.rev);
    // Kept as raised; passed on on a routine's run's doing, that run's too
    // (invariant 9).
    if ask.from_routine.is_none() {
        ask.from_routine = super::routine::routine_mark(ctx, &ctx.actor.clone())?;
    }
    let note = a.note.trim();
    if ask.updates.len() < ASK_UPDATES_MOST {
        let reason = if note.is_empty() { "Passed on to the member by Hive".to_owned() } else { note.to_owned() };
        ask.updates.push(AskUpdateNote { at: ctx.now, by: ctx.actor.clone(), reason, summary: vec!["Passed on to the member".into()] });
    }
    ctx.put(&mut ask)?;
    ctx.emit(
        EventKind::AskEscalated,
        ctx::row_ref(&ask),
        json!({ "by": ctx.actor, "from": from, "via": ask.via, "to": ask.to, "note": note }),
    );
    // Outside any project, the owner's assistant hears of it as of a new
    // ask of its family (Scope 1B), whoever passed it on.
    tell_assistant_of_passed_ask(ctx, &ask, &from)?;
    // A hidden worker this ask alone kept open is let go now, as when the
    // ask is answered (#3250).
    super::run::archive_done_check_in(ctx, &from)?;
    Ok(Output::Done)
}

/// Whether a Hive thread answered any part of the ask.
fn answered_by_hive(ask: &Ask) -> bool {
    ask.parts.iter().any(|p| p.answer.as_ref().is_some_and(|a| a.hive.is_some()))
}

/// The open asks raised to a Hive thread (`for_hive`) that was just
/// archived or removed (`gone`), handed on so none waits on a thread that
/// will never take a turn for it: each to a live Hive thread of its project,
/// told of it as a question is ([`crate::hub::tell_hive`], which opens a
/// hidden check-in when none may be told). When no Hive thread may take it
/// (it is in no project, its project is archived or gone, or its asker's
/// work is behind a sealed compartment the project's Hive does not see),
/// it is the member's instead, as `ask.escalate` would leave it, with no
/// `via` (the Hive thread is gone), and outside any project the owner's
/// assistant is told of it (Scope 1B); one Hive answered part of already is
/// withdrawn instead, as a member's ask holds no Hive's answer, and its
/// asker is told why, so one the ask held wakes.
pub(crate) fn reroute_for_hive(ctx: &mut Ctx, gone: &ThreadId, why: &str) -> R<()> {
    let asks = ctx.list::<Ask>("state = 'open' AND json_extract(body, '$.for_hive') = ?", &[Sql::Text(gone.to_string())])?;
    for ask in asks {
        hand_on(ctx, ask, gone, why)?;
    }
    Ok(())
}

/// One open ask raised to Hive thread `gone`, which was archived or removed
/// ([`reroute_for_hive`]): to a live Hive thread of its project, else the
/// member's (or withdrawn, when Hive answered part of it). The project's
/// Hive takes it only when it sees the whole ask
/// (`setting::hive_sees_ask`, as `Viewer::ask_seen` reads it: its asker's
/// work, its item's, a merged draft's, each item a draft of it closes once
/// sent (`Draft.then`), a setting or sign-in it names, and
/// no conversation the assistant holds from work, the owner's or a
/// contact's), tested before any Hive thread is told or opened, so none is
/// told of it across a sealed wall or out of a held conversation. `gone`,
/// and what went with it, may be removed by then: each is read as it was
/// kept, and keeps the ask from Hive as it did.
fn hand_on(ctx: &mut Ctx, mut ask: Ask, gone: &ThreadId, why: &str) -> R<()> {
    let asker = match &ask.thread {
        Some(thread) => ctx.get::<Thread>(thread.as_str())?,
        None => None,
    };
    let project = match &ask.project {
        Some(project) => ctx.get::<Project>(project.as_str())?.filter(|p| p.state != ProjectState::Archived),
        None => None,
    };
    // With no asker row to test the compartment wall on, it fails
    // closed: the member takes it, never a Hive that may not see it.
    let seen = match (&project, &asker) {
        (Some(project), Some(asker)) => hive_sees(ctx, &project.id, asker)? && super::setting::hive_sees_ask(ctx, &project.id, &ask)?,
        _ => false,
    };
    let to = match project.filter(|_| seen) {
        Some(project) => {
            let from = match &asker {
                Some(t) if t.title.is_empty() => t.id.to_string(),
                Some(t) => super::assistant::title_for(ctx.conn, &Actor::Hub, t)?,
                None => ask.title.clone(),
            };
            // Never `gone` itself, though it may be live (one that no
            // longer sees the ask, [`reopened_for_hive`]).
            let told = crate::hub::tell_hive_but(ctx, &project.id, ctx::row_ref(&ask), &format!("{}{from}", crate::hub::QUESTION_FROM), Some(gone))?;
            told.filter(|told| told != gone)
        }
        None => None,
    };
    match to {
        Some(to) => {
            ask.for_hive = Some(to.clone());
            ctx.put(&mut ask)?;
            ctx.emit(EventKind::AskRerouted, ctx::row_ref(&ask), json!({ "from": gone, "to": to, "why": why }));
        }
        // Hive answered part of it already: no member's ask holds a
        // Hive's answer, so it is withdrawn and the asker told why.
        None if answered_by_hive(&ask) => {
            hub::withdraw_ask(ctx, &mut ask, &format!("No Hive thread could take it: {why}"), None)?;
            // Its asker is told, so one the ask held wakes and asks the
            // member again for what it still needs.
            if let Some(asker) = ask.thread.clone().filter(|asker| asker != gone) {
                let said = format!(
                    "Your ask \u{201c}{}\u{201d} ({}) was withdrawn: {why}, and no Hive thread could take it. Hive had answered part of it, so it could not go to the member as it was: raise what you still need again with `ask_raise`.",
                    ask.title.trim(),
                    ask.id
                );
                hub::queue_told(ctx, &asker, &said)?;
            }
        }
        None => {
            ask.for_hive = None;
            ask.via = None;
            mark_surfaced(&mut ask, ctx.now, ctx.rev);
            if ask.updates.len() < ASK_UPDATES_MOST {
                ask.updates.push(AskUpdateNote {
                    at: ctx.now,
                    by: Actor::Hub,
                    reason: format!("No Hive thread could take it: {why}"),
                    summary: vec!["Passed on to the member".into()],
                });
            }
            ctx.put(&mut ask)?;
            ctx.emit(
                EventKind::AskEscalated,
                ctx::row_ref(&ask),
                json!({ "by": Actor::Hub, "from": gone, "via": null, "to": ask.to, "note": why }),
            );
            tell_assistant_of_passed_ask(ctx, &ask, gone)?;
        }
    }
    Ok(())
}

/// An ask raised to Hive (`for_hive`) open again, or changed while open
/// (`ask.take_back`; the hub asking a part again because what it was given
/// on moved on, `hub.answer_used`; a late answer opening a required
/// follow-up, `ask.answer`, `ask.answer_many`, `thread.respond`).
/// `was_answered` says whether it was answered before, so what its Hive
/// thread hears is true. Its Hive thread is usually archived by then (a
/// hidden check-in goes once the ask settles, `for_hive_settled`; a top
/// thread outside projects may be archived after it answered), so it is
/// handed on as when that thread goes ([`hand_on`]) rather than left
/// waiting on a thread that never takes a turn for it. A live one that no
/// longer sees it (an answered ask is not rerouted when what reaches its
/// work changes, `reroute_unseen`: its asker or item went behind a sealed
/// wall since) is handed on too, and never told of it, nor told it again by
/// [`hand_on`]. A live one that sees it is told, so it never sits unheard,
/// unless it is the thread acting (its own answer opened a follow-up).
fn reopened_for_hive(ctx: &mut Ctx, ask: &AskId, how: &str, was_answered: bool) -> R<()> {
    let Some(ask) = ctx.get::<Ask>(ask.as_str())? else { return Ok(()) };
    if ask.state != AskState::Open {
        return Ok(());
    }
    let Some(hive) = ask.for_hive.clone() else { return Ok(()) };
    match ctx.get::<Thread>(hive.as_str())? {
        None => return hand_on(ctx, ask, &hive, "the Hive thread it was raised to was removed"),
        Some(row) if row.state == ThreadState::Archived => return hand_on(ctx, ask, &hive, "the Hive thread it was raised to was archived"),
        Some(_) => {}
    }
    // Tested before it is told anything: nothing of the ask is named across
    // a sealed wall, and it is never left on a thread that would find no
    // ask there.
    if !thread_sees_ask(ctx, &hive, &ask.id)? {
        return hand_on(ctx, ask, &hive, "the thread it was raised to no longer sees it");
    }
    if ctx.actor.thread() == Some(&hive) {
        return Ok(());
    }
    let state = if was_answered { "is open again" } else { "changed while still open" };
    let said = format!(
        "The ask \u{201c}{}\u{201d} ({}) raised to you {state}: {how}. Answer it again (`ask_answer`), or pass it on to the member (`ask_escalate`).",
        ask.title.trim(),
        ask.id
    );
    hub::queue_told_queued(ctx, &hive, &said)
}

// ------------------------------------------------------------------ notices

/// Posts a notice the record itself writes. Returns `None` when one with
/// the same key is already there, whoever posted it: these keys are the
/// record's own (`resource-low:`, `rule-use:` ...). No new `notice.post`
/// by a caller can write one, since a caller's key is now kept under its
/// own name (`caller_notice_key`); only a notice a caller posted before
/// that, still kept under the raw key it gave, can match one.
pub(crate) fn post_notice(
    ctx: &mut Ctx,
    id: Option<NoticeId>,
    text: &str,
    key: Option<String>,
    project: Option<ProjectId>,
    thread: Option<ThreadId>,
) -> R<Option<Notice>> {
    if let Some(key) = &key {
        debug_assert!(!key.starts_with('@'), "record notice keys must not start with '@': {key}");
        if ctx.count(RowKind::Notice, "key = ?", &[Sql::Text(key.clone())])? > 0 {
            return Ok(None);
        }
    }
    // A notice the record writes itself is the hub's, whoever's command
    // set it off: no thread but the owner's assistant withdraws or
    // supersedes it. An operational alert (`resource-low:`,
    // `cannot-place:`) ages as the hub's do; one for the member
    // (`rule-use:`, `routine-failing:`) is listed in the Inbox and stays
    // (`Notice::for_member`). Its project and thread keep it within the
    // work it is about.
    put_notice(ctx, Actor::Hub, id, text, key, project, thread, Vec::new(), 0, false).map(Some)
}

#[allow(clippy::too_many_arguments)]
fn put_notice(
    ctx: &mut Ctx,
    from: Actor,
    id: Option<NoticeId>,
    text: &str,
    key: Option<String>,
    project: Option<ProjectId>,
    thread: Option<ThreadId>,
    links: Vec<ReviewLink>,
    // How many deliverables it is posted with, which its caller pins in
    // this same step (`deliverable::write_pin`).
    pinned: u32,
    // Its poster, a helper outside projects, named no project: `project` is
    // the one over it. Said in the event alone, for a later pin of the
    // helper's own files (`deliverable::leaves_project`).
    from_parent: bool,
) -> R<Notice> {
    let id = ctx.new_id(RowKind::Notice, &id)?;
    // The hub's own for the member (`rule-use:`, `routine-failing:`,
    // `setting-lost:`): listed in the Inbox and never aged, though still
    // the hub's. Only the hub's can be: anyone else's key is kept under
    // its own name (`caller_notice_key`).
    let for_member = pill_proto::notice_for_member(&from, key.as_deref());
    let mut notice = Notice {
        id,
        from,
        text: text.to_owned(),
        key,
        project,
        thread,
        at: ctx.now,
        for_member,
        past: false,
        links,
        pinned_deliverables_count: pinned,
        pins_rev: if pinned > 0 { ctx.rev } else { Revision::ZERO },
        rev: Revision::ZERO,
        created_rev: Revision::ZERO,
    };
    ctx.put(&mut notice)?;
    let mut detail = json!({ "key": notice.key });
    if from_parent {
        detail[deliverable::PROJECT_FROM_PARENT] = json!(true);
    }
    ctx.emit(EventKind::NoticePosted, ctx::row_ref(&notice), detail);
    Ok(notice)
}

/// What the notice of a payment not cancelled, or (`unconfirmed`) not known to
/// be, says ([`denied_spend_notice`]): how much was asked for and for whom,
/// else the ask's title. The payee, and the title that names it, are in words
/// the asker gave: said as they are on one line, never read as markdown in the
/// hub's own notice. `approved`: what its provider approved, where that is known
/// not to be what was asked for ([`SpendLink::approved_sum`]).
fn not_cancelled_words(unconfirmed: bool, title: &str, amount: Option<i64>, currency: &str, vendor: &str, approved: Option<&str>) -> String {
    let said = |words: &str| pill_proto::plain_markdown::escaped(&words.split_whitespace().collect::<Vec<_>>().join(" "));
    let what = match amount {
        Some(minor) if minor > 0 && SpendLink::currency_ok(currency) && !vendor.trim().is_empty() => {
            format!("{} {} requested for {}", pill_proto::currency::minor_decimal(minor, currency), currency.trim().to_ascii_uppercase(), said(vendor))
        }
        _ => said(title),
    };
    let title = if unconfirmed { "Cancellation not confirmed in Link" } else { "Payment not cancelled in Link" };
    // The amount is left to check only where it is not said.
    let check = if unconfirmed || approved.is_some() { "payment" } else { "amount" };
    format!("{title}\n\n{what}. You denied it, but Link approved {}. Check the {check} in Link.", approved.unwrap_or("a payment"))
}

/// The Inbox's word of a payment the member denied that its provider let
/// through and did not cancel ([`SPEND_NOT_CANCELLED`]): the answered ask
/// has left the Inbox, so nothing else would tell them. One notice an ask,
/// posted as its part comes to say so and never again once dismissed; taken
/// back as stale once the provider says the request ended with no payment
/// (or it was approved, the member having said no such thing).
///
/// The same, under a key of its own, of a payment the provider let through,
/// before their no or since, that is not known to be cancelled
/// ([`SPEND_CANCEL_UNCONFIRMED`]): the one that says it was not cancelled
/// takes its place, and it never comes after that one. A request that only
/// waited when they said no is told of nowhere: nothing was let through.
///
/// The amount is said as what was asked for. The provider may have approved
/// another: it is said too where the step the hub keeps names it, and the
/// member is sent to look all the same.
fn denied_spend_notice(ctx: &mut Ctx, ask: &Ask, index: usize) -> R<()> {
    let part = &ask.parts[index];
    let PartSpec::Spend { approval_status, next_action, approval_url, amount, currency, vendor, .. } = &part.spec else { return Ok(()) };
    let key = format!("{SPEND_NOT_CANCELLED_NOTICE}{}", ask.id);
    let unconfirmed_key = format!("{SPEND_CANCEL_UNCONFIRMED_NOTICE}{}", ask.id);
    // Their no in words too, as the hub takes it: any answer of theirs but a yes.
    let denied = part.answer.as_ref().is_some_and(|a| a.value != AnswerValue::Yes && a.through != SPEND_PROVIDER_THROUGH);
    if approval_status.as_deref().and_then(spend_settles).is_some_and(|paid| !(paid && denied)) {
        for key in [key, unconfirmed_key] {
            withdraw_hub_notice(ctx, key, "the payment ended at its provider")?;
        }
        return Ok(());
    }
    let Some(next) = next_action.as_ref().filter(|_| denied && approval_status.as_deref() == Some("requires_action")) else { return Ok(()) };
    let unconfirmed = next.kind != SPEND_NOT_CANCELLED;
    if (unconfirmed && next.resolution.as_deref() != Some(SPEND_CANCEL_UNCONFIRMED)) || ctx.count(RowKind::Notice, "key = ?", &[Sql::Text(key.clone())])? > 0 {
        return Ok(());
    }
    let key = if unconfirmed {
        if ctx.count(RowKind::Notice, "key = ?", &[Sql::Text(unconfirmed_key.clone())])? > 0 {
            return Ok(());
        }
        unconfirmed_key
    } else {
        withdraw_hub_notice(ctx, unconfirmed_key, "the payment was not cancelled at its provider")?;
        key
    };
    let text = not_cancelled_words(unconfirmed, &ask.title, *amount, currency, vendor, next.display_message.as_deref().and_then(SpendLink::approved_sum));
    // Its page, where the notice can carry it: never a reason to lose the word.
    let page = approval_url.iter().map(|url| ReviewLink { url: url.clone(), title: "Open in Link".to_owned(), note: String::new() }).collect::<Vec<_>>();
    let links = notice_links(&page).unwrap_or_default();
    put_notice(ctx, Actor::Hub, None, &text, Some(key), ask.project.clone(), ask.thread.clone(), links, 0, false)?;
    Ok(())
}

/// The hub's own notice kept under `key`, where it is not put away yet.
pub(super) fn hub_notice(ctx: &Ctx, key: &str) -> R<Option<Notice>> {
    Ok(ctx.list::<Notice>("key = ?", &[Sql::Text(key.to_owned())])?.into_iter().find(|notice| !notice.past && notice.from.is_hub()))
}

/// Takes back the hub's own notices kept under `key`, those not put away yet.
pub(super) fn withdraw_hub_notice(ctx: &mut Ctx, key: String, note: &str) -> R<()> {
    for mut stale in ctx.list::<Notice>("key = ?", &[Sql::Text(key)])? {
        if !stale.past && stale.from.is_hub() {
            stale.past = true;
            ctx.put(&mut stale)?;
            ctx.emit(EventKind::NoticeWithdrawn, ctx::row_ref(&stale), json!({ "note": note }));
        }
    }
    Ok(())
}

/// The key a `notice.post` caller's notice is kept under. The hub's are
/// kept as given (`stuck:{thread}:{turn}`, `quiet-undecided:...`), so a
/// repeat by the hub is dropped as before. Anyone else's is kept under its
/// own name, so it can't take a key the hub or the record will use: a
/// thread's `stuck:{thread}:1` is `@thread:{its id}/stuck:{thread}:1`, and
/// the `@` starts no key the hub or the record writes. Two posters' kept
/// keys can still read alike (an `Outside` name may hold a `/`), but a
/// repeat is never matched across posters: `posted_by` compares `from` too.
fn caller_notice_key(from: &Actor, key: &str) -> String {
    match from {
        Actor::Hub => key.to_owned(),
        Actor::Member { member } => format!("@member:{member}/{key}"),
        Actor::Thread { thread } => format!("@thread:{thread}/{key}"),
        Actor::Routine { routine } => format!("@routine:{routine}/{key}"),
        Actor::Outside { name } => format!("@outside:{name}/{key}"),
        Actor::Page { page, .. } => format!("@page:{page}/{key}"),
    }
}

/// Whether `from` already posted a notice kept under this key. Only that
/// poster's own notices count: what anyone else posted, under any key, is
/// neither found nor told of here.
fn posted_by(ctx: &Ctx, key: &str, from: &Actor) -> R<bool> {
    Ok(ctx
        .list::<Notice>("key = ?", &[Sql::Text(key.to_owned())])?
        .iter()
        .any(|notice| &notice.from == from))
}

/// The most characters a notice link's `url`, `title` and `note` hold.
const NOTICE_LINK_URL_MOST: usize = 2048;
const NOTICE_LINK_TITLE_MOST: usize = 200;
const NOTICE_LINK_NOTE_MOST: usize = 500;

/// A `notice.post`'s `links`, trimmed and judged before anything is
/// written: at most [`NOTICE_LINKS_MOST`], each a web address (`https://`
/// or `http://`, never `javascript:` or `data:`) whose `url` holds no
/// control character, and each `url`, `title` and `note` within its bound. One
/// refused refuses the post whole, naming which.
fn notice_links(links: &[ReviewLink]) -> R<Vec<ReviewLink>> {
    if links.len() > NOTICE_LINKS_MOST {
        return invalid(format!("a notice carries at most {NOTICE_LINKS_MOST} links"));
    }
    let mut kept = Vec::with_capacity(links.len());
    for (n, link) in links.iter().enumerate() {
        let n = n + 1;
        let url = link.url.trim();
        // A title's or a note's control characters (a newline, a tab, an escape) are taken out, never refused: they are
        // words drawn on one card, and the assistant's line names the title. Each run of them stands as one space, so
        // the words either side stay apart ("one\ntwo" is "one two").
        let plain = |text: &str| text.split(char::is_control).map(str::trim).filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" ");
        let title = plain(&link.title);
        let title = title.as_str();
        let note = plain(&link.note);
        let note = note.as_str();
        if url.is_empty() {
            return invalid(format!("link {n} of a notice has no `url`"));
        }
        if url.chars().any(char::is_control) {
            return invalid(format!("link {n} of a notice's `url` holds a control character"));
        }
        if let Err(why) = pill_proto::blocks::web(&format!("link {n} of a notice's `url`"), url) {
            return invalid(why);
        }
        for (field, text, most) in [("url", url, NOTICE_LINK_URL_MOST), ("title", title, NOTICE_LINK_TITLE_MOST), ("note", note, NOTICE_LINK_NOTE_MOST)] {
            if text.chars().count() > most {
                return invalid(format!("link {n} of a notice's `{field}` is at most {most} characters"));
            }
        }
        kept.push(ReviewLink { url: url.to_owned(), title: title.to_owned(), note: note.to_owned() });
    }
    Ok(kept)
}

pub(crate) fn notice_post(ctx: &mut Ctx, a: &NoticePost) -> R<Output> {
    named(&a.text, "a notice's text")?;
    let links = notice_links(&a.links)?;
    if let Some(project) = &a.project {
        ctx.need::<Project>(project.as_str())?;
    }
    if let Some(thread) = &a.thread {
        ctx.need::<Thread>(thread.as_str())?;
    }
    let from = ctx.actor.clone();
    // Can notify you, off: nothing but the hub's own reaches the member
    // from that project, whichever way it is involved (the poster's own
    // project, the project the notice is in, or the project of the thread
    // it is about), so naming another project or thread never gets round
    // it. A thread outside projects (a helper) counts as in the project
    // of the nearest thread above it that is in one, so a quiet project's
    // helper is quiet too. Skipped before anything is written or
    // superseded.
    if !from.is_hub() {
        let look: &Ctx = ctx;
        let project_of = |thread: Option<&ThreadId>| -> R<Option<ProjectId>> {
            let Some(row) = thread.map(|thread| look.get::<Thread>(thread.as_str())).transpose()?.flatten() else {
                return Ok(None);
            };
            Ok(super::reach::reaching(look, &row)?.own.project)
        };
        let poster = project_of(from.thread())?;
        let about = project_of(a.thread.as_ref())?;
        for involved in [poster, a.project.clone(), about].iter().flatten() {
            let off = ctx.get::<Project>(involved.as_str())?.is_some_and(|p| p.settings.notifications.as_ref().is_some_and(|n| !n.can_notify));
            if off {
                return Ok(Output::Skipped {
                    reason: "notices are turned off for this project".into(),
                });
            }
        }
    }
    let key = a.key.as_deref().map(|key| caller_notice_key(&from, key));
    if let (Some(given), Some(kept)) = (a.key.as_deref(), key.as_deref()) {
        // A repeat by the same poster is dropped: under the key it is kept
        // as now, or as it was given before keys were kept by poster.
        if posted_by(ctx, kept, &from)? || (kept != given && posted_by(ctx, given, &from)?) {
            return Ok(Output::Skipped {
                reason: "a notice with this key was already posted".into(),
            });
        }
    }
    // Every notice it supersedes, read and judged before anything is
    // written: one not there, or one the caller may not withdraw, refuses
    // the post whole, with no notice posted and none withdrawn. Named
    // twice, it is withdrawn once. (One across a sealed wall was already
    // refused as no notice at all, `setting::guard`.)
    let superseded = superseded_by_post(ctx, a)?;
    // In no project named, the poster's own. One outside projects (a
    // helper) posts in the project of the nearest thread over it, as
    // counted above, but not when it brings deliverables: it sees none of
    // that project's (`deliverable::who`), and its own are of no project,
    // so in it neither could go. The hub reads the same project before it
    // makes a file's first revision (`initial_revisions_wanted`): one
    // changed without the other pins a file at no revision. That it was the
    // project over it is kept with the post (`from_parent`): its own files
    // pinned on it later take it out of that project, as brought with it.
    let mut from_parent = false;
    let notice_project = match (&a.project, from.thread()) {
        (Some(project), _) => Some(project.clone()),
        (None, Some(thread)) => match ctx.get::<Thread>(thread.as_str())? {
            Some(row) if row.project.is_some() || !a.deliverables.is_empty() => row.project,
            Some(row) => {
                let over = super::reach::reaching(ctx, &row)?.own.project;
                from_parent = over.is_some();
                over
            }
            None => None,
        },
        (None, None) => None,
    };
    // The deliverables it brings, held to the one rule `deliverable.pin`
    // holds them to, read before anything is written too: one that may not
    // be pinned refuses the post whole. Of the project the notice is in,
    // else of its thread's, as one pinned on it later is.
    let (pin_project, pinned) = if a.deliverables.is_empty() {
        (None, Vec::new())
    } else {
        let who = deliverable::who(ctx.conn, &ctx.actor)?;
        let project = deliverable::notice_project(ctx, notice_project.as_ref(), a.thread.as_ref())?;
        let pinned = deliverable::resolve_pins(ctx, &who, &project, &a.deliverables)?;
        (project, pinned)
    };
    let notice = put_notice(
        ctx,
        from.clone(),
        a.id.clone(),
        &a.text,
        key,
        notice_project,
        a.thread.clone(),
        links,
        deliverable::pins_count(&pinned),
        from_parent,
    )?;
    if !pinned.is_empty() {
        deliverable::write_pin(ctx, PinSubject::Notice { notice: notice.id.clone() }, pin_project, pinned)?;
    }
    let mut withdrawn = Vec::new();
    for mut old in superseded {
        // One already past (dismissed, aged or withdrawn) is left as it is.
        if old.past {
            continue;
        }
        old.past = true;
        ctx.put(&mut old)?;
        ctx.emit(EventKind::NoticeWithdrawn, ctx::row_ref(&old), json!({ "superseded_by": notice.id }));
        withdrawn.push(old.id);
    }
    tell_assistant_of_notice(ctx, &notice, &withdrawn)?;
    Ok(created(&notice))
}

/// The notices a `notice.post` names in `supersedes`, each once, in the
/// order named: at most [`NOTICE_SUPERSEDES_MOST`], each there and one the
/// caller may withdraw ([`actor_may_withdraw_notice`]), else the post is
/// refused before anything is written, naming the notice refused so the
/// caller may leave it out and post again.
fn superseded_by_post(ctx: &Ctx, a: &NoticePost) -> R<Vec<Notice>> {
    if a.supersedes.len() > NOTICE_SUPERSEDES_MOST {
        return invalid(format!("a notice supersedes at most {NOTICE_SUPERSEDES_MOST} notices"));
    }
    let mut seen: Vec<&NoticeId> = Vec::new();
    let mut superseded = Vec::new();
    for id in &a.supersedes {
        if seen.contains(&id) {
            continue;
        }
        seen.push(id);
        let old: Notice = ctx.need(id.as_str())?;
        if !actor_may_withdraw_notice(ctx, &old)? {
            return not_allowed(format!("{id}: {}", notice_withdraw_refused(ctx, &old)?));
        }
        superseded.push(old);
    }
    Ok(superseded)
}

/// Why a caller is refused withdrawing a notice, by `notice.withdraw` or
/// `notice.post`'s `supersedes`.
const NOTICE_WITHDRAW_REFUSED: &str =
    "a notice is withdrawn by the thread that posted it, a thread that started that thread, the Hive of that thread's project, the owner's assistant thread, or a member; never by another thread when the member or the hub posted it";

/// Why any thread, the owner's assistant's too, is refused putting away a
/// security notice.
const SECURITY_NOTICE_REFUSED: &str = "a security notice is the member's alone to dismiss, in Inbox";

/// The same, of a notice that a denied payment was not cancelled, or is not
/// confirmed to be.
const SPEND_NOTICE_REFUSED: &str = "a notice that a denied payment was not cancelled, or not confirmed to be, is the member's alone to dismiss, in Inbox";

/// Why a new device is refused putting away the notice about itself.
const NEW_DEVICE_REFUSED: &str = "this notice is about this device, so dismiss it on an earlier one";

/// Why a device paired after the one a notice is about is refused putting it away.
const NEWER_DEVICE_REFUSED: &str = "this notice is about a device paired before this one, so dismiss it on a device paired before it";

/// Why another member is refused putting away the notice of a new device, or
/// of a device's key replaced.
const OTHER_MEMBERS_DEVICE_REFUSED: &str = "only the member whose device this is can dismiss this notice";

/// Why the device whose key was replaced is refused putting away the notice
/// of it.
const DEVICE_KEY_REFUSED: &str = "this notice is about this device's own key, so dismiss it on another device paired before the notice";

/// Why a device paired after the notice of a replaced key is refused putting
/// it away.
const SINCE_DEVICE_KEY_REFUSED: &str = "this device was paired after this notice, so dismiss it on one paired before it";

/// Why a device the one whose key was replaced let in is refused putting away
/// the notice of it, while one it did not let in is signed in.
const LET_IN_BY_DEVICE_KEY_REFUSED: &str = "this device was let in by the one this notice is about, so dismiss it on another device paired before the notice";

/// Why the member who sent this, or the device they sent it from, may not
/// put away the hub's notice of a new device ([`NEW_DEVICE_NOTICE`]) or of a
/// device's key replaced ([`DEVICE_KEY_NOTICE`]); none where they may, and
/// none for any other notice.
///
/// It is for the member whose device it is, never another's to put away, and
/// some devices of theirs are to be trusted with it: of a new device, those
/// paired before it; of a key replaced, every other one paired by the time
/// the notice was written. While one of those is signed in, only such a one
/// puts it away: neither the device it is about, nor one paired since, which
/// that one could have let in to do it. Of a key replaced, nor one that device
/// let in before, itself or through others (`Device::paired_by`), while one it
/// did not is signed in: whoever has its token could pair one first, and
/// replace the key after. With only those left, they may, and it still
/// may not. That holds once the device it is
/// about is signed out too (its row stays, and still names its member), or it
/// could let one in and sign itself out. With none left, any device of theirs
/// may, so the notice is never stuck for them. A device that names no member
/// counts as theirs ([`super::pairing::same_member`]), and a notice that
/// names no device in the record is any member's. The hub's local key is
/// refused before this ([`super::direct::for_a_device`]), and a thread by
/// [`members_alone_refused`].
pub(super) fn device_notice_refused(ctx: &Ctx, notice: &Notice) -> R<Option<&'static str>> {
    let Some(key) = notice.key.as_deref().filter(|_| notice.from.is_hub()) else { return Ok(None) };
    let (about, key_replaced) = match (key.strip_prefix(NEW_DEVICE_NOTICE), key.strip_prefix(DEVICE_KEY_NOTICE)) {
        (Some(about), _) => (about, false),
        // `device-key:{device}:{name}:{at}:{once}`.
        (_, Some(rest)) => (rest.split(':').next().unwrap_or_default(), true),
        _ => return Ok(None),
    };
    let sender = match &ctx.shown {
        Shown::Device(sender) => match ctx.get::<Device>(sender.as_str())?.filter(|device| !device.revoked) {
            Some(sender) => Some(sender),
            None => return Ok(Some(super::pairing::NO_ACCESS_NOW)),
        },
        _ => None,
    };
    let Some(about) = ctx.get::<Device>(about)? else { return Ok(None) };
    let theirs = |member: Option<&MemberId>| super::pairing::same_member(about.member.as_ref(), member);
    if !theirs(ctx.actor.member()) || !theirs(sender.as_ref().and_then(|sender| sender.member.as_ref())) {
        return Ok(Some(OTHER_MEMBERS_DEVICE_REFUSED));
    }
    let Some(sender) = sender else { return Ok(None) };
    let devices = ctx.list::<Device>("1", &[])?;
    let before = |device: &Device| device.id != about.id && if key_replaced { device.created_rev <= notice.created_rev } else { device.created_rev < about.created_rev };
    let apart = |device: &Device| !key_replaced || !super::pairing::let_in_by(&devices, device, &about.id);
    let any = |trusted: &dyn Fn(&Device) -> bool| devices.iter().any(|device| !device.revoked && theirs(device.member.as_ref()) && trusted(device));
    if before(&sender) {
        return Ok((!apart(&sender) && any(&|device| before(device) && apart(device))).then_some(LET_IN_BY_DEVICE_KEY_REFUSED));
    }
    if !any(&before) {
        return Ok(None);
    }
    Ok(Some(match (key_replaced, sender.id == about.id) {
        (false, true) => NEW_DEVICE_REFUSED,
        (false, false) => NEWER_DEVICE_REFUSED,
        (true, true) => DEVICE_KEY_REFUSED,
        (true, false) => SINCE_DEVICE_KEY_REFUSED,
    }))
}

/// Why a thread is refused putting this notice away, where it is the
/// member's alone ([`pill_proto::notice_members_alone`]); none where it is
/// not.
fn members_alone_refused(notice: &Notice) -> Option<&'static str> {
    let key = notice.key.as_deref();
    pill_proto::notice_members_alone(&notice.from, key).then(|| if key.is_some_and(|key| [SPEND_NOT_CANCELLED_NOTICE, SPEND_CANCEL_UNCONFIRMED_NOTICE].iter().any(|start| key.starts_with(start))) { SPEND_NOTICE_REFUSED } else { SECURITY_NOTICE_REFUSED })
}

fn notice_withdraw_refused(ctx: &Ctx, notice: &Notice) -> R<&'static str> {
    if let (Actor::Member { .. }, Some(refused)) = (&ctx.actor, device_notice_refused(ctx, notice)?) {
        return Ok(refused);
    }
    Ok(members_alone_refused(notice).unwrap_or(NOTICE_WITHDRAW_REFUSED))
}

/// Whether the one acting may withdraw this notice (`notice.withdraw`, or
/// superseded by `notice.post`): a member, or the hub, always (but a member
/// on the notice of a new device or of a device's key replaced, by
/// [`device_notice_refused`]); the owner's own assistant thread on any
/// notice it sees but one that is the member's alone
/// ([`pill_proto::notice_members_alone`]); a thread when it posted
/// the notice, started the thread that did, or is the writing Hive of that
/// thread's own project ([`super::registry::thread_answers_for`], as
/// `ask.withdraw` judges an ask's raiser: a thread that only reads, for
/// its own line alone), or is the writing Hive of the project a routine
/// posted it in. A hidden check-in the hub has swept is answered for as it
/// was while it was there, by its kept row (`swept::seen_row`); any other
/// poster that is gone, by none of them. Never a worker on another's notice, another project's
/// thread, nor any thread but the owner's assistant on one the member, the
/// hub or an outside caller posted. A notice across a sealed wall is refused before this, as
/// no notice at all (`setting::guard`).
pub(crate) fn actor_may_withdraw_notice(ctx: &Ctx, notice: &Notice) -> R<bool> {
    let thread = match &ctx.actor {
        Actor::Member { .. } => return Ok(device_notice_refused(ctx, notice)?.is_none()),
        Actor::Hub => return Ok(true),
        Actor::Thread { thread } => thread,
        _ => return Ok(false),
    };
    if pill_proto::notice_members_alone(&notice.from, notice.key.as_deref()) {
        return Ok(false);
    }
    if owners_assistant_caller(ctx.conn, &ctx.actor)?.is_some() {
        return Ok(true);
    }
    match &notice.from {
        Actor::Thread { thread: poster } => {
            if poster == thread {
                return Ok(true);
            }
            let row = match ctx.get::<Thread>(poster.as_str())? {
                Some(row) => Some(row),
                None => super::swept::seen_row(ctx.conn, thread, poster)?,
            };
            match row {
                Some(row) => super::registry::thread_answers_for(ctx.conn, thread, &row),
                None => Ok(false),
            }
        }
        Actor::Routine { .. } => {
            // `may::hive` asks nothing of reading only: a Hive that only
            // reads never withdraws a routine's notice.
            if reads_only(ctx, thread)? {
                return Ok(false);
            }
            let Some(project) = &notice.project else {
                return Ok(false);
            };
            let (Some(project), Some(me)) = (ctx.get::<Project>(project.as_str())?, ctx.get::<Thread>(thread.as_str())?) else {
                return Ok(false);
            };
            may::hive(ctx, &project, &me)
        }
        _ => Ok(false),
    }
}

/// A notice withdrawn as stale (`notice.withdraw`): marked past, as a
/// dismissed one is, so it leaves every Inbox, with one
/// `notice.withdrawn` saying why. One already past is left as it is.
pub(crate) fn notice_withdraw(ctx: &mut Ctx, a: &NoticeWithdraw) -> R<Output> {
    // The notice first, so a missing one reads as a sealed one does.
    let mut notice: Notice = ctx.need(a.notice.as_str())?;
    if !actor_may_withdraw_notice(ctx, &notice)? {
        return not_allowed(notice_withdraw_refused(ctx, &notice)?);
    }
    if notice.past {
        return Ok(Output::Done);
    }
    notice.past = true;
    ctx.put(&mut notice)?;
    ctx.emit(EventKind::NoticeWithdrawn, ctx::row_ref(&notice), json!({ "note": a.note }));
    tell_assistant_of_withdrawal(ctx, &notice, &a.note)?;
    Ok(Output::Done)
}

/// A notice dismissed by the member, or by the owner's own assistant
/// thread for them: marked past, as an aged one is, so it leaves what
/// clients hold. One already past is left as it is. One of the Vault
/// password's, of a new device, of a device's key replaced, or of a payment
/// not cancelled, is the member's alone ([`pill_proto::notice_members_alone`]),
/// and from a device: never the hub's local key's while one is paired
/// ([`super::direct::for_a_device`]). One of a new device or of a key replaced
/// is not for just any device of theirs ([`device_notice_refused`]).
pub(crate) fn notice_dismiss(ctx: &mut Ctx, a: &NoticeDismiss) -> R<Output> {
    // The caller first, so nothing is said of a notice to one refused.
    members_or_assistants(ctx, "notice.dismiss", None)?;
    let mut notice: Notice = ctx.need(a.notice.as_str())?;
    if let Some(refused) = members_alone_refused(&notice).filter(|_| !matches!(ctx.actor, Actor::Member { .. })) {
        return not_allowed(refused);
    }
    if let Some(refused) = device_notice_refused(ctx, &notice)? {
        return not_allowed(refused);
    }
    if notice.past {
        return Ok(Output::Done);
    }
    notice.past = true;
    ctx.put(&mut notice)?;
    ctx.emit(EventKind::NoticeDismissed, ctx::row_ref(&notice), json!({}));
    Ok(Output::Done)
}

// ------------------------------------------------------- using an answer

fn not_used(reason: impl Into<String>) -> R<Output> {
    Ok(Output::AnswerNotUsed {
        reason: reason.into(),
        asked_again: false,
    })
}

/// The hub is about to act on an answer.
///
/// A draft is sent only with the text and recipient that were answered. A
/// spend answer is used once, for exactly what was answered. And an answer
/// holds for the state it was given on: if the thing has a new version, or
/// the recipient has written since, the action is not taken and the part is
/// asked again with what changed.
pub(crate) fn answer_used(ctx: &mut Ctx, a: &AnswerUse) -> R<Output> {
    let mut ask: Ask = ctx.need(a.ask.as_str())?;
    // Nothing acts, or is asked again, for a thread that is gone.
    if let Some(thread) = &ask.thread {
        if !ctx.exists(RowKind::Thread, thread.as_str())? {
            return not_used("the thread that asked was removed");
        }
    }
    if ask.together && !ask.all_required_answered() {
        return not_used("the parts go together and not every required part is answered");
    }
    let Some(index) = ask.parts.iter().position(|p| p.id == a.part) else {
        return invalid(format!("the ask has no part `{}`", a.part));
    };
    let part = &ask.parts[index];
    let Some(given) = &part.answer else {
        return not_used("that part has no answer");
    };
    // A setting a thread asked for and the hub finished is used once, and
    // only on a yes.
    let setting = match &part.spec {
        PartSpec::Change { of: Some(ChangeOf::Setting { command }), .. } => Some((**command).clone()),
        _ => None,
    };
    let acts = part.spec.acts() || setting.is_some();
    if acts && given.used.is_some() {
        return not_used("the answer was already used; it is good once");
    }
    if acts && given.value.words().is_some() {
        return not_used("the answer was in words, not a yes");
    }
    if acts && !matches!(given.value, AnswerValue::Yes | AnswerValue::Always { .. }) {
        return not_used("the answer was no");
    }
    match (&part.spec, &a.draft, &a.spend) {
        (
            PartSpec::Draft {
                recipient, text, ..
            },
            Some(draft),
            _,
        ) => {
            if &draft.recipient != recipient || &draft.text != text {
                return not_used("the text or the recipient is not what was answered");
            }
        }
        (PartSpec::Draft { .. }, None, _) => {
            return invalid("say what is about to be sent, in `draft`")
        }
        (
            PartSpec::Spend {
                vendor,
                item,
                amount,
                currency,
                ..
            },
            _,
            Some(spend),
        ) => {
            if &spend.vendor != vendor
                || &spend.item != item
                || Some(spend.amount) != *amount
                || &spend.currency != currency
            {
                return not_used("the spend is not exactly what was answered");
            }
        }
        (PartSpec::Spend { .. }, _, None) => {
            return invalid("say what is about to be paid, in `spend`")
        }
        _ => {}
    }

    // Has what it was given on moved on?
    let version_now = match part.on.as_ref().and_then(|on| on.thing.as_ref()) {
        Some(thing) => super::item::thing_reached(ctx, thing)?.and_then(|t| t.version),
        None => None,
    };
    let mut changed: Vec<String> = Vec::new();
    if version_now != given.on.version {
        changed.push(format!(
            "the thing is at version {} now; the answer was given on {}",
            version_now.as_deref().unwrap_or("none"),
            given.on.version.as_deref().unwrap_or("none")
        ));
    }
    if a.last_message.is_some() && a.last_message != given.on.last_message {
        changed.push("the recipient has written since the answer".to_owned());
    }

    let ask_ref = ctx::row_ref(&ask);
    // A yes acted on in its own step (an outward action, a lease) is never
    // asked again: what it set going stands.
    if !changed.is_empty() && ask.parts[index].acted_yes() {
        return not_used("that yes was acted on at once (an outward action recorded, or a secret lent): it is never asked again");
    }
    if !changed.is_empty() {
        let changed = changed.join("; ");
        let part = &mut ask.parts[index];
        part.answer = None;
        part.asked_again = Some(AskedAgain {
            at: ctx.now,
            changed: changed.clone(),
        });
        if let (Some(on), Some(last)) = (part.on.as_mut(), &a.last_message) {
            on.last_message = Some(last.clone());
        }
        let was_answered = ask.state == AskState::Answered;
        if was_answered {
            ask.state = AskState::Open;
            mark_surfaced(&mut ask, ctx.now, ctx.rev);
        }
        ctx.put(&mut ask)?;
        ctx.emit(
            EventKind::AnswerNotUsed,
            ask_ref,
            json!({ "part": a.part, "changed": changed }),
        );
        reopened_for_hive(ctx, &ask.id, &format!("a part is asked again, as what it was answered on moved on ({changed})"), was_answered)?;
        return Ok(Output::AnswerNotUsed {
            reason: changed,
            asked_again: true,
        });
    }

    let then = match &part.spec {
        PartSpec::Draft { then, .. } => then.clone(),
        _ => None,
    };
    let part = &mut ask.parts[index];
    if let Some(given) = &mut part.answer {
        if given.used.is_none() {
            given.used = Some(ctx.now);
        }
    }
    let answered_by = part.answer.as_ref().and_then(|given| given.by.clone());
    // A job asked of Hive is said yes to by a Hive thread, never a member.
    let hive_said = part.answer.as_ref().and_then(|given| given.hive.clone()).filter(|_| answered_by.is_none());
    ctx.put(&mut ask)?;
    // A setting's answer used: what it writes (its `answer.used`, what the
    // thread that asked is told, the `setting.changed` line) is the doing
    // of the routine's run that raised the ask, or that the yes was given
    // on (invariant 9), however long after the hub finishes it. Put back
    // on every way out.
    let previous = ctx.acting_for.clone();
    if previous.is_none() && setting.is_some() {
        ctx.acting_for = match super::routine::ask_routine_provenance(ctx, &ask)? {
            Some(routine) => Some(routine),
            None => match super::routine::approval_routine(ctx, &ask.id, &a.part, hive_said.as_ref())? {
                Some(routine) => Some(routine),
                // A member's yes to a change asked with another part it
                // needs (a key account's key): the run any of its answers
                // was given on, as the hub's finish of it is
                // (`setting::member_approved_setting_routine`).
                None if hive_said.is_none() => super::setting::answered_routine(ctx, &ask)?,
                None => None,
            },
        };
    }
    let said = answer_used_lines(ctx, &ask, a, setting, ask_ref, answered_by, hive_said);
    ctx.acting_for = previous;
    said?;
    // What closes once the draft is sent: only an item the answer still
    // reaches (`sight::answer_reaches_item`), as `hub::answered` closes
    // one. One moved or sealed across a wall from the ask since stays owed,
    // so no id crosses in `proof.by` or `proved`.
    if let Some(then) = then {
        if let Some(mut item) = ctx.get::<Item>(then.as_str())? {
            if item.state.owed() && super::sight::answer_reaches_item(ctx, &ask, &item)? {
                let proof = Proof {
                    what: ProofOf::Answer {
                        ask: ask.id.clone(),
                    },
                    at: ctx.now,
                    by: ctx.actor.clone(),
                    version: None,
                    result: None,
                    tags: Vec::new(),
                };
                hub::close_item(ctx, &mut item, proof)?;
                ask.proved.push(item.id.clone());
                ctx.put(&mut ask)?;
            }
        }
    }
    Ok(Output::AnswerUsed)
}

/// A member answers what a thread's agent asked, in the thread: the ask is
/// one the thread raised and still open. With one part open, the response
/// is that part's answer, or words for it; otherwise it names the parts.
pub(crate) fn respond(ctx: &mut Ctx, a: &ThreadRespond) -> R<Output> {
    let member = ctx.member("thread.respond")?;
    let mut ask: Ask = ctx.need(a.request.as_str())?;
    if ask.thread.as_ref() != Some(&a.thread) {
        return invalid(format!(
            "`{}` was not asked in thread {}",
            a.request, a.thread
        ));
    }
    if ask.state != AskState::Open {
        return conflict("the request is no longer open");
    }
    let open: Vec<String> = ask
        .parts
        .iter()
        .filter(|p| p.answer.is_none())
        .map(|p| p.id.clone())
        .collect();
    let one = |value: &serde_json::Value| -> Option<AnswerValue> {
        match value {
            serde_json::Value::String(text) => Some(AnswerValue::Text { text: text.clone() }),
            serde_json::Value::Object(map) if map.contains_key("kind") => {
                serde_json::from_value(value.clone()).ok()
            }
            _ => None,
        }
    };
    let answers: Vec<(String, AnswerValue)> = match (&a.response, open.as_slice()) {
        (serde_json::Value::Null, _) => return invalid("a response is needed"),
        (value, [part]) if one(value).is_some() => {
            vec![(part.clone(), one(value).expect("checked"))]
        }
        (serde_json::Value::Object(map), _) if !map.contains_key("kind") => {
            let mut answers = Vec::new();
            for (part, value) in map {
                let Some(value) = one(value) else {
                    return invalid(format!("the answer to part `{part}` is not one"));
                };
                answers.push((part.clone(), value));
            }
            answers
        }
        _ => {
            return invalid(format!(
                "{} parts are open ({}): name each part's answer",
                open.len(),
                open.join(", ")
            ))
        }
    };
    // Uploads are answered only where the hub fills in what it keeps of
    // them (`ask.answer`): never here, where `stored` would be the caller's.
    if answers.iter().any(|(_, value)| matches!(value, AnswerValue::Files { .. })) {
        return invalid("an uploaded file is answered with `ask.answer`, not `thread.respond`");
    }
    // Nor anything else only the hub fills in (a secret's kept name, whether
    // it was new) or only its key store takes (a secret): a secret is kept
    // through `ask.answer`, where the hub checks and keeps it (B28).
    if answers.iter().any(|(_, value)| value.hub_filled() || value.carries_secret()) {
        return invalid(pill_proto::ask::SECRET_GIVEN_HOW);
    }
    let before = ask.clone();
    let was = before.state == AskState::Answered;
    // Taken in the order their parts are asked, as `ask.answer_many` takes
    // them: the response names them in none.
    let answers: Vec<OneAnswer> = answers
        .into_iter()
        .map(|(part, value)| OneAnswer { ask: ask.id.clone(), part, value, note: String::new(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), expect_rev: None })
        .collect();
    let ordered = in_reading_order(&ask.parts, &answers.iter().collect::<Vec<_>>());
    for (n, one) in ordered.iter().enumerate() {
        answer_part(
            ctx,
            &mut ask,
            &one.part,
            &one.value,
            "",
            Noted::NONE,
            "thread",
            &Answerer::Member(member.clone()),
            None,
            None,
            &ordered[n + 1..],
        )?;
    }
    kept_together(&before, &ask)?;
    ctx.put(&mut ask)?;
    if !was && ask.state == AskState::Answered {
        ctx.emit(EventKind::AskAnswered, ctx::row_ref(&ask), json!({}));
        tell_asker(ctx, &ask, None, &a.kept_files)?;
    }
    if was && ask.state == AskState::Open {
        reopened_for_hive(ctx, &ask.id, FOLLOW_UP_OPENED, true)?;
    }
    Ok(Output::Done)
}

// ------------------------------------------------- telling the asker

/// The thread that asked hears the answer, in the answerer's exact words,
/// as a message the hub queues on it: it wakes (an ask that blocked it no
/// longer does) and reads what was decided. If it still needs something,
/// it raises a new ask.
///
/// A harness hears its own answers through its node, so for an ask the
/// harness raised the thread is told only what could not reach it that
/// way: words given for a part that takes none (its harness was told no,
/// or its question closed), and the notes given with an answer.
///
/// `only` names the parts to tell, when the ask was answered before and
/// this step answered more of it (an optional part, answered late). `kept`
/// is the hub's whole record of the files told answers uploaded, which the
/// command carries (`kept_files`): the ask keeps only what shows each.
pub(crate) fn tell_asker(ctx: &mut Ctx, ask: &Ask, only: Option<&[String]>, kept: &[AttachmentMeta]) -> R<()> {
    let Some(Told { thread, title, text: told, attachments, approving, .. }) = told_asker(ctx, ask, only, kept)? else {
        return Ok(());
    };
    // The thread that answered its own ask (the owner's assistant thread)
    // knows already: never woken by its own answer. A hidden worker
    // archived since it asked never drops it ([`hub::tell_ask_thread`]).
    hub::tell_ask_thread(ctx, &thread, &[&title], &[&told], &attachments, ANSWER_CAME, approving)
}

/// Whether [`tell_asker`] (or [`tell_each`]) told `ask.thread` this ask's
/// answer in the command that just answered it: the asker is another
/// thread than the one that answered, and at least one part it is asked
/// has an answer it is told of. Its wakes on the answer then fire with no
/// message of their own (`hub::ask_answered_wakes`).
pub(crate) fn asker_is_told(ctx: &Ctx, ask: &Ask) -> bool {
    let Some(thread) = &ask.thread else {
        return false;
    };
    if ctx.actor.thread() == Some(thread) {
        return false;
    }
    let harness = ask.from == AskFrom::Harness;
    ask.parts
        .iter()
        .zip(ask.active())
        .filter(|(_, asked)| *asked)
        .any(|(part, _)| part.answer.as_ref().is_some_and(|given| told_of(part, given, harness)))
}

/// When the thread that asked `ask` was last told an answer to it, by the
/// ask alone: the latest answer it is told of ([`told_of`]) to a part it is
/// asked, once the ask is answered. None while the ask is open (it is told
/// nothing yet) or withdrawn, for an ask of no thread's, and for an answer
/// the asker gave itself.
pub(crate) fn answer_told_at(ask: &Ask) -> Option<Millis> {
    let thread = ask.thread.as_ref().filter(|_| ask.state == AskState::Answered)?;
    let harness = ask.from == AskFrom::Harness;
    let given = ask.parts.iter().zip(ask.active()).filter(|(_, asked)| *asked).filter_map(|(part, _)| part.answer.as_ref().map(|given| (part, given)));
    given.filter(|(part, given)| told_of(part, given, harness) && given.hive.as_ref() != Some(thread)).map(|(_, given)| given.at).max()
}

/// How a line for a hidden worker archived since it asked is said to the
/// worker that takes it ([`hub::tell_ask_thread`]).
const ANSWER_CAME: &str = "An answer came";

/// The same, for an answer taken back.
const TAKEN_BACK: &str = "An answer was taken back";

/// What each asking thread is told, one message for each, its lines in
/// the order given and the files they brought each once: a thread whose
/// turn runs is steered once. A hidden worker archived since it asked
/// never drops it ([`hub::tell_ask_thread`]).
fn tell_each(ctx: &mut Ctx, tells: Vec<Told>) -> R<()> {
    /// What one thread is told: of which asks, the lines, the files, and
    /// whether every answer in it approves.
    #[derive(Default)]
    struct Each {
        titles: Vec<String>,
        lines: Vec<String>,
        files: Vec<AttachmentMeta>,
        approving: bool,
    }
    let mut told: Vec<(ThreadId, Each)> = Vec::new();
    for Told { thread, title, text, attachments, approving, corrects } in tells {
        // Said where the answers that no longer hold wait still; else beside
        // the new one, as the turn that took them is over or runs now.
        let said = corrects && hub::correct_told(ctx, &thread, &title, &text, ANSWER_CAME)?;
        let at = told.iter().position(|(t, _)| *t == thread).unwrap_or_else(|| {
            told.push((thread, Each { approving: true, ..Each::default() }));
            told.len() - 1
        });
        let each = &mut told[at].1;
        // One told message carries the member's word only when every answer
        // in it approves, and none was undone (fail closed).
        each.approving &= approving;
        each.titles.push(title);
        if !said {
            each.lines.push(text);
        }
        for meta in attachments {
            if !each.files.iter().any(|kept| kept.id == meta.id) {
                each.files.push(meta);
            }
        }
    }
    for (thread, Each { titles, lines, files, approving }) in told {
        let titles: Vec<&str> = titles.iter().map(String::as_str).collect();
        let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
        hub::tell_ask_thread(ctx, &thread, &titles, &lines, &files, ANSWER_CAME, approving)?;
    }
    Ok(())
}

/// An ask raised for a Hive thread (`for_hive`) that left `open`, however
/// it left (answered by another Hive thread, in the app or on a channel,
/// with others, withdrawn by hand, by a rule or in a cascade): a hidden
/// worker it alone held open is archived now (#3250), as it would have
/// been at its turn's end.
pub(crate) fn for_hive_settled(ctx: &mut Ctx, ask: &str) -> R<()> {
    let Some(ask) = ctx.get::<Ask>(ask)? else {
        return Ok(());
    };
    if ask.state == AskState::Open {
        return Ok(());
    }
    if let Some(hive) = &ask.for_hive {
        super::run::archive_done_check_in(ctx, hive)?;
    }
    Ok(())
}

/// After what reaches work changed (a thread moved, with every thread
/// under it; a project moved between compartments; a compartment sealed),
/// or an account or connection was removed (`account::remove_row`,
/// `routine::connection_remove`: a sign-in naming it is then seen by no
/// thread, `setting::NamedTarget`): an open ask raised to a Hive thread
/// (`for_hive`) that no longer sees it is the member's now, in Needs you,
/// rather than left with a Hive that would find no ask there while the
/// member is told it is Hive's. A `via` that no longer sees it is let go
/// too. Seen as that thread naming the ask is (`thread_sees_ask`), so
/// routing and answering never disagree. Every open ask is checked: a
/// thread whose reach changed under a moved parent or a sealed project is
/// covered, wherever it is.
pub(crate) fn reroute_unseen(ctx: &mut Ctx) -> R<()> {
    let open = ctx.list::<Ask>(
        "state = 'open' AND (json_extract(body, '$.for_hive') IS NOT NULL OR json_extract(body, '$.via') IS NOT NULL)",
        &[],
    )?;
    for mut ask in open {
        let hive_lost = match ask.for_hive.clone() {
            Some(hive) => !thread_sees_ask(ctx, &hive, &ask.id)?,
            None => false,
        };
        let via_lost = match ask.via.clone() {
            Some(via) => !thread_sees_ask(ctx, &via, &ask.id)?,
            None => false,
        };
        if !hive_lost && !via_lost {
            continue;
        }
        let hive = if hive_lost { ask.for_hive.take() } else { None };
        if hive.is_some() {
            // Left to the member: it reaches their Inbox now.
            mark_surfaced(&mut ask, ctx.now, ctx.rev);
        }
        if via_lost {
            ask.via = None;
        }
        ctx.put(&mut ask)?;
        ctx.emit(
            EventKind::AskUpdated,
            ctx::row_ref(&ask),
            json!({ "by": ctx.actor, "reason": "what reaches its work changed: the thread it was raised to no longer sees it", "for_hive": ask.for_hive, "via": ask.via }),
        );
        // A hidden check-in it alone held open is let go, as when the ask
        // leaves `open` (`for_hive_settled`).
        if let Some(hive) = hive {
            super::run::archive_done_check_in(ctx, &hive)?;
        }
    }
    Ok(())
}

/// Whether `thread` sees `ask`: the record's guard (`setting::guard`, by
/// `Viewer::ask_seen`: across no sealed wall either way, and not raised,
/// merged or on an item in a conversation the assistant holds from it)
/// lets that thread name it, rather than refusing it as no ask (or the
/// thread as gone).
fn thread_sees_ask(ctx: &mut Ctx, thread: &ThreadId, ask: &AskId) -> R<bool> {
    thread_may_name(ctx, thread, &Command::AskWithdraw(AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Default::default(), ask: ask.clone(), note: String::new() }))
}

/// Whether `thread` sees `notice`: the record's guard (by
/// `setting::notice_sealed_from`) lets that thread dismiss it, rather than
/// refusing it as no notice.
fn thread_sees_notice(ctx: &mut Ctx, thread: &ThreadId, notice: &NoticeId) -> R<bool> {
    thread_may_name(ctx, thread, &Command::NoticeDismiss(NoticeDismiss { notice: notice.clone() }))
}

/// Whether the record's guard, run as `thread`, lets it send `naming`
/// rather than refusing a row it names as not there: what it sees.
fn thread_may_name(ctx: &mut Ctx, thread: &ThreadId, naming: &Command) -> R<bool> {
    let caller = std::mem::replace(&mut ctx.actor, Actor::Thread { thread: thread.clone() });
    let guarded = super::setting::guard(ctx, naming);
    ctx.actor = caller;
    match guarded {
        Ok(()) => Ok(true),
        Err(ctx::Stop::No(Rejected::NotFound { .. })) => Ok(false),
        // Any other refusal is not of the ask being out of its sight.
        Err(ctx::Stop::No(_)) => Ok(true),
        Err(other) => Err(other),
    }
}

/// An ask whose parts went together acted as one once answered: a command
/// that leaves it, answered before, with a required part to answer again
/// is refused. Judged where the command ends, so answers given together in
/// any order are taken.
fn kept_together(before: &Ask, after: &Ask) -> R<()> {
    if before.state == AskState::Answered && after.together && !after.all_required_answered() {
        return conflict("the ask is already answered together");
    }
    Ok(())
}

/// What the asker hears when answers changed an ask it was told was
/// answered: the earlier answers a closed branch took back, and, when a
/// follow-up opened, that it is open again until that is answered. Told
/// where the earlier answers still wait ([`tell_each`]).
fn told_changed(before: &Ask, after: &Ask) -> Option<Told> {
    let thread = after.thread.clone()?;
    if before.state != AskState::Answered {
        return None;
    }
    let harness = after.from == AskFrom::Harness;
    let gone: Vec<String> = before
        .parts
        .iter()
        .filter_map(|part| part.answer.as_ref().map(|given| (part, given)))
        .filter(|(part, given)| after.part(&part.id).is_some_and(|p| p.answer.is_none()) && told_of(part, given, harness))
        .map(|(part, given)| format!("  - {}", answer_line(part, given, harness, false).replace('\n', "\n    ")))
        .collect();
    let open: Vec<String> = after.active_parts().iter().filter(|p| p.required && p.answer.is_none()).map(|p| format!("`{}`", p.id)).collect();
    let reopened = after.state == AskState::Open;
    if gone.is_empty() && !reopened {
        return None;
    }
    let mut text = changed_words(&after.title);
    if !gone.is_empty() {
        text.push_str(&format!(": these answers no longer hold, so do not act on them:\n{}", gone.join("\n")));
    }
    if reopened {
        let parts = if open.len() == 1 { format!("part {} is", open[0]) } else { format!("parts {} are", open.join(", ")) };
        text.push_str(&format!("\n  It is open again until {parts} answered; wait for that before acting on it."));
    } else {
        text.push('.');
    }
    Some(Told { thread, title: after.title.clone(), text, attachments: Vec::new(), approving: false, corrects: true })
}

/// The thread [`tell_asker`] tells, and what: none when there is nothing
/// to tell it.
///
/// A page the ask asked about, or brought, with notes still open on it: the
/// asker is told them too (each with its id, version, where and what it
/// says), and how to answer them, so a page sent back comes back as its
/// next version.
///
/// The files the told answers uploaded are handed on whole from `kept`, the
/// hub's record of each the command carries: the ask keeps only what shows
/// them ([`StoredFile`]). One the hub no longer keeps is named in the words
/// and not handed on.
fn told_asker(ctx: &Ctx, ask: &Ask, only: Option<&[String]>, kept: &[AttachmentMeta]) -> R<Option<Told>> {
    let Some(thread) = ask.thread.clone() else {
        return Ok(None);
    };
    let harness = ask.from == AskFrom::Harness;
    let mut lines = Vec::new();
    // The files the told answers uploaded, each once, in order.
    let mut attachments: Vec<AttachmentMeta> = Vec::new();
    // The pages whose open notes go with what is told, each once, in order;
    // and whether what was told approved them, a page part's answer
    // deciding, else every part's (a page only brought).
    let mut pages: Vec<PageId> = Vec::new();
    let approving = |given: &PartAnswer| matches!(given.value, AnswerValue::Yes | AnswerValue::Always { .. });
    let (mut pages_approved, mut all_approved, mut asked_pages) = (true, true, false);
    // Whether every told answer approves what it was asked
    // ([`hands_word`]): only then does the member's answer carry his
    // direct word to the asker.
    let mut carries = true;
    // Whether a told answer came with a note of words: said by the answer
    // itself, never read off the lines, where a title or a file name someone
    // else wrote could hold the note's own words.
    let mut noted = false;
    // How each told answer came (`computer_use_ready` answers through the
    // machine's report).
    let mut told_through: Vec<&str> = Vec::new();
    for (part, asked) in ask.parts.iter().zip(ask.active()) {
        if !asked || only.is_some_and(|only| !only.contains(&part.id)) {
            continue;
        }
        let Some(given) = &part.answer else { continue };
        if !told_of(part, given, harness) {
            continue;
        }
        lines.push(answer_line(part, given, harness, true));
        noted |= !given.note.trim().is_empty();
        told_through.push(given.through.as_str());
        // Uploaded as the answer, then attached to its note.
        let uploaded = match &given.value {
            AnswerValue::Files { stored, .. } => stored.as_slice(),
            _ => &[],
        };
        for file in uploaded.iter().chain(&given.note_stored) {
            if attachments.iter().any(|told| told.id == file.id) {
                continue;
            }
            if let Some(meta) = kept.iter().find(|meta| meta.id == file.id) {
                attachments.push(meta.clone());
            }
        }
        all_approved &= approving(given);
        carries &= hands_word(ask, part, given);
        if let PartSpec::Page { page: Some(page) } = &part.spec {
            asked_pages = true;
            pages_approved &= approving(given);
            if !pages.contains(page) {
                pages.push(page.clone());
            }
        }
        // Pages the part showed to be reviewed, on it or on its options.
        let options: Vec<&ReviewBlock> = match &part.spec {
            PartSpec::Choice { options, .. } => options.iter().flat_map(|o| o.blocks.iter()).collect(),
            _ => Vec::new(),
        };
        for page in part.blocks.iter().chain(options).flat_map(ReviewBlock::pages) {
            if !pages.contains(page) {
                pages.push(page.clone());
            }
        }
    }
    if lines.is_empty() {
        return Ok(None);
    }
    // What the whole ask brought, when the whole ask is told.
    if only.is_none() {
        for page in ask.blocks.iter().flat_map(ReviewBlock::pages) {
            if !pages.contains(page) {
                pages.push(page.clone());
            }
        }
        for brought in &ask.attachments {
            if let Attachment::Page { page, .. } = brought {
                if !pages.contains(page) {
                    pages.push(page.clone());
                }
            }
        }
    }
    let mut page_notes = Vec::new();
    for page in &pages {
        // Never a page the asker does not see (one sealed off since).
        if let Some(block) = super::page::open_notes_for(ctx, &thread, page)? {
            page_notes.push(block);
        }
    }
    let hive = ask
        .parts
        .iter()
        .filter_map(|p| p.answer.as_ref())
        .any(|given| given.by.is_none() && given.hive.is_some());
    // Answered by the machine alone (`computer_use` parts its report
    // answered): said so, never as the member's.
    let by_machine = told_through.iter().all(|through| *through == super::cua::CUA_READY_THROUGH);
    let who = if by_machine {
        "The machine"
    } else if hive {
        "Hive"
    } else {
        "The member"
    };
    let what = if only.is_some() { MORE_OF_ASK } else { WHOLE_ASK };
    let mut told = format!("{who} {}", answered_words(what, &ask.title));
    for line in lines {
        told.push_str("\n  - ");
        told.push_str(&line.replace('\n', "\n    "));
    }
    if noted {
        told.push_str("\n  A note given with an answer is part of that answer: do what it says along with what was chosen.");
    }
    for block in &page_notes {
        told.push_str("\n  ");
        told.push_str(&block.replace('\n', "\n  "));
    }
    // Sent back: a next version answers the notes. Approved with notes still
    // open: nothing to publish, only notes to close if need be.
    let approved = if asked_pages { pages_approved } else { all_approved };
    if !page_notes.is_empty() && !approved {
        told.push_str("\n  To address open page notes, publish a new version with `page_add_version` and mark each resolved note with `note_address` using its id.");
    } else if !page_notes.is_empty() {
        told.push_str("\n  Notes are still open on the page: address or dismiss them with `note_address` if needed.");
    }
    if !attachments.is_empty() {
        told.push_str("\n  The files uploaded come with this message.");
    }
    told.push_str("\n  If you still need something from them, raise a new ask.");
    Ok(Some(Told { thread, title: ask.title.clone(), text: told, attachments, approving: carries, corrects: false }))
}

/// What an answer told answered: the ask, or more of one answered before.
const WHOLE_ASK: &str = "your ask";
const MORE_OF_ASK: &str = "more of your ask";

/// The words that tell a thread the ask `title` was answered, after who did:
/// written by [`told_asker`], and read back by [`tells_answer`].
fn answered_words(what: &str, title: &str) -> String {
    format!("answered {what} \u{201c}{}\u{201d}:", title.trim())
}

/// How many answers a member took back.
const ONE_ANSWER: &str = "an answer";
const ANSWERS: &str = "answers";

/// The words that tell a thread that `taken` to its ask `title` was taken
/// back, after who did: written by [`take_back`], and read back by
/// [`undoes_answer`].
fn taken_back_words(taken: &str, title: &str) -> String {
    format!("took back {taken} to your ask \u{201c}{}\u{201d}", title.trim())
}

/// The words that tell a thread that a later answer to its ask `title` undid
/// earlier ones, or opened it again: written by [`told_changed`], and read
/// back by [`undoes_answer`].
fn changed_words(title: &str) -> String {
    format!("A new answer changed your ask \u{201c}{}\u{201d}", title.trim())
}

/// Whether `text`, told to a thread, tells it an answer to its ask `title`
/// ([`told_asker`]), whatever it is told after.
pub(crate) fn tells_answer(text: &str, title: &str) -> bool {
    says_any(text, &[answered_words(WHOLE_ASK, title), answered_words(MORE_OF_ASK, title)])
}

/// How many times `text`, told to a thread, tells it an answer to an ask
/// `title` of its own ([`tells_answer`]): two asks may share a title.
pub(crate) fn answers_told(text: &str, title: &str) -> usize {
    let text = flat(text);
    [WHOLE_ASK, MORE_OF_ASK].iter().map(|what| text.matches(&flat(&answered_words(what, title))).count()).sum()
}

/// Whether two asks' titles are told in the same words ([`says_any`]).
pub(crate) fn same_title(a: &str, b: &str) -> bool {
    flat(a) == flat(b)
}

/// Whether `text`, told to a thread, tells it that an answer to its ask
/// `title` no longer holds ([`take_back`], [`told_changed`]).
pub(crate) fn undoes_answer(text: &str, title: &str) -> bool {
    says_any(text, &[taken_back_words(ONE_ANSWER, title), taken_back_words(ANSWERS, title), changed_words(title)])
}

/// `text` with every gap one space, as a line carried on from a failed
/// worker is written (`check_ins::message_lines`).
fn flat(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Whether `text` holds any of `words`, read with every gap one space
/// ([`flat`]).
fn says_any(text: &str, words: &[String]) -> bool {
    let text = flat(text);
    words.iter().any(|words| text.contains(&flat(words)))
}

/// What [`told_asker`] or [`told_changed`] tells an asking thread: of which
/// ask, the words, the files the answers it tells uploaded, whether every
/// one of them approves what it was asked and hands his word on
/// ([`hands_word`]), and whether it says that earlier answers no longer hold
/// ([`hub::correct_told`]).
struct Told {
    thread: ThreadId,
    title: String,
    text: String,
    attachments: Vec<AttachmentMeta>,
    approving: bool,
    corrects: bool,
}

/// Whether a member's answer to a part goes ahead with what it asked, and
/// so carries his direct word to the asker's next turn: a yes, a choice,
/// words where words were asked, a secret or files handed over. Never his
/// No, nor words given to any other part: they are never a yes
/// (`PartSpec::takes`), and are the only no some parts take ("I don't have
/// it yet" to an upload, "keep it private" to a key). Words of his own in
/// place of the options offered carry none either: he took none of them,
/// and nothing here tells "neither, leave it" from an option he wrote in.
/// The asker is told the words all the same, and asks for what it then
/// changes.
///
/// An option chosen carries it whichever it is, one that reads as a "don't"
/// too: its label and consequence are words the asker wrote, so nothing here
/// tells a refusal among them, and the pick is the member's own instruction
/// as those words typed to the thread would be. The asker is told the option
/// by name and is held to it. An ask that needs a no kept apart is one with
/// a yes or a no (`approve`); a card's share, whose choices are the hub's
/// own, is left out by [`hands_word`].
pub(crate) fn carries_word(part: &Part, given: &PartAnswer) -> bool {
    // A command on another machine: the member's yes runs that one
    // command, never a word carried on to the asker's next turn, which
    // would run the next remote command unasked (`directed_allows`).
    if remote_job_part(part) {
        return false;
    }
    // Every answer and every part named, so a new one is weighed here
    // before it carries anything.
    match &given.value {
        AnswerValue::No => false,
        AnswerValue::Text { .. } => match &part.spec {
            PartSpec::Text { .. } => true,
            PartSpec::Choice { .. }
            | PartSpec::Pick { .. }
            | PartSpec::Draft { .. }
            | PartSpec::Approve { .. }
            | PartSpec::SignOff { .. }
            | PartSpec::Spend { .. }
            | PartSpec::Private { .. }
            | PartSpec::Secret { .. }
            | PartSpec::Change { .. }
            | PartSpec::Connect { .. }
            | PartSpec::Page { .. }
            | PartSpec::File { .. }
            | PartSpec::Model { .. }
            | PartSpec::ComputerUse { .. }
            | PartSpec::OutwardDraft { .. }
            | PartSpec::PreflightApproval { .. }
            | PartSpec::SecretLease { .. }
            | PartSpec::VaultUnlock { .. }
            | PartSpec::CardSave { .. } => false,
        },
        AnswerValue::Yes | AnswerValue::Always { .. } | AnswerValue::Chosen { .. } | AnswerValue::Given { .. } | AnswerValue::Files { .. } | AnswerValue::Model { .. } => true,
    }
}

/// Whether a member's answer hands his direct word to the asker's next turn:
/// one that carries it ([`carries_word`]), but on an ask to share a card.
/// Whichever of its choices he picks says what becomes of that one card, and
/// the hub's gate reads it there: a *Decline* is a choice as any other, and
/// on the word it carried the asker turned blanket sharing on
/// (`card.set_public_links`), and any setting of his, unasked. Nor does any
/// other part of that ask, answered with the share or after it: words beside
/// a *Decline* are no way round it.
fn hands_word(ask: &Ask, part: &Part, given: &PartAnswer) -> bool {
    !asks_card_share(ask) && carries_word(part, given)
}

/// Whether a part asks for a command on another machine (`JobStart` with
/// its machine kept, as `setting::by_thread` keeps it for every remote
/// command).
fn remote_job_part(part: &Part) -> bool {
    matches!(&part.spec, PartSpec::Change { of: Some(ChangeOf::Setting { command }), .. } if matches!(&**command, Command::JobStart(JobStart { node: Some(_), .. })))
}

/// Whether the asker is told of a part's answer: always for pill's ask; for
/// the harness's own, only what its node could not hand it (words for a
/// part that takes none, and notes).
fn told_of(part: &Part, given: &PartAnswer, harness: bool) -> bool {
    let unheard = given.value.words().is_some() && !matches!(part.spec, PartSpec::Text { .. });
    // Files reach the asker only through the hub, never its node.
    let files = matches!(given.value, AnswerValue::Files { .. });
    !harness || unheard || files || !given.note.trim().is_empty() || given.note_attached()
}

/// What [`answer_used`] writes once the answer is used: its
/// `answer.used`, what the thread that asked a setting is told, and the
/// hub's `setting.changed` line for a setting it finished.
fn answer_used_lines(ctx: &mut Ctx, ask: &Ask, a: &AnswerUse, setting: Option<Command>, ask_ref: RowRef, answered_by: Option<MemberId>, hive_said: Option<ThreadId>) -> R<()> {
    ctx.emit(
        EventKind::AnswerUsed,
        ask_ref.clone(),
        json!({ "part": a.part, "draft": a.draft, "spend": a.spend, "unapplied": a.unapplied }),
    );
    // A job the member said yes to: the thread that asked was told its id
    // with his answer. If the hub could not start it, the thread is told
    // so, and does not wait on a job that never ran. A job asked before
    // its id was kept in the ask, and started by the hub only now, is
    // named to the thread by the id its start gave.
    if let (Some(Command::JobStart(job)), Some(thread)) = (&setting, &ask.thread) {
        let command = command_line(&job.command);
        let who = if hive_said.is_some() { "Hive" } else { "the member" };
        let told = match (&a.unapplied, &job.id) {
            // Not started, and its id now another job's (one started under
            // it meanwhile): the id is not named again, so the thread never
            // reads that other job's output as its own.
            (Some(why), Some(id)) if ctx.exists(RowKind::Job, id.as_str())? => Some(format!(
                "The job you asked {who} for (`{command}`) did not start: {who}'s yes {}. The id you were told for it is another job's: do not read it. Call `job_start` again, with a new id or none, once you have fixed what stopped it.",
                why.trim()
            )),
            // Hive may no longer decide it: the thread is told in its own
            // words to ask again, which reaches the member, never Hive's.
            (Some(why), id) if hive_said.is_some() && why.contains(super::setting::WORKER_ASKS_AGAIN) => {
                let named = id.as_ref().map(|id| format!(" `{id}`")).unwrap_or_default();
                Some(format!("The job{named} you asked Hive for (`{command}`) did not start. {}.", super::setting::WORKER_ASKS_AGAIN))
            }
            (Some(why), id) => {
                let named = id.as_ref().map(|id| format!(" `{id}`")).unwrap_or_default();
                Some(format!(
                    "The job{named} you asked {who} for (`{command}`) did not start: {who}'s yes {}. Do not wait on its output; call `job_start` again once you have fixed what stopped it.",
                    why.trim()
                ))
            }
            (None, None) => replayed_job(ctx, &ask.id, &a.part)?.map(|id| {
                if job.notify_on_end == Some(false) {
                    // Asked not to be woken: no wake is promised.
                    format!("The job you asked {who} for (`{command}`) started as `{id}`: `job_output` with that id reads what it prints.")
                } else {
                    format!("The job you asked {who} for (`{command}`) started as `{id}`: you are woken once when it ends; `job_output` with that id reads what it prints. Do not sleep or poll for it.")
                }
            }),
            (None, Some(_)) => None,
        };
        if let Some(told) = told {
            hub::queue_told(ctx, thread, &told)?;
        }
    }
    // Any other setting the member said yes to that the hub used without
    // doing it (refused as it was told, refused after a restart, lost as
    // the hub stopped): the thread that asked is told it was not made, as
    // for a job, so it never goes on as if it were.
    if let (Some(command), Some(why), Some(thread)) = (&setting, &a.unapplied, &ask.thread) {
        if !matches!(command, Command::JobStart(_)) {
            let who = if hive_said.is_some() { "Hive" } else { "the member" };
            let told = format!(
                "Your change (`{}`) was not made: {who}'s yes {}. Do not count on it; ask again once you have fixed what stopped it.",
                command.name(),
                why.trim()
            );
            hub::queue_told(ctx, thread, &told)?;
        }
    }
    // The hub finished a setting a thread asked for: the same line a
    // setting the record finished itself writes, so the log names every
    // change, which thread asked and who said yes. A yes marked used
    // without being done changed nothing, and says so only as used.
    if let (Some(command), None) = (setting, &a.unapplied) {
        let about = match &ask.thread {
            Some(thread) => RowRef::new(RowKind::Thread, thread.to_string()),
            None => ask_ref,
        };
        ctx.emit(
            EventKind::SettingChanged,
            about,
            json!({ "command": command.name(), "by": ask.raised.by, "asked_by": answered_by, "hive": hive_said, "thread": ask.thread, "ask": ask.id, "finished_by": "hub" }),
        );
    }
    Ok(())
}

/// The job the hub's start of a yes made, from what that start gave back:
/// the hub sends the setting again as the member under the id
/// `setting-approved:{ask}:{part}`, and the record keeps each command's
/// output under its id.
fn replayed_job(ctx: &Ctx, ask: &AskId, part: &str) -> R<Option<JobId>> {
    use rusqlite::OptionalExtension;
    let kept: Option<String> = ctx
        .conn
        .prepare_cached("SELECT output FROM commands WHERE id = ?")?
        .query_row([format!("setting-approved:{ask}:{part}")], |row| row.get(0))
        .optional()?;
    let Some(Ok(Output::Created { row })) = kept.map(|kept| serde_json::from_str::<Output>(&kept)) else {
        return Ok(None);
    };
    Ok((row.kind == RowKind::Job).then(|| JobId::parse(&row.id).ok()).flatten())
}

/// A job's command in a line the thread is told: its first line, at most
/// `COMMAND_LINE` characters, with any mark of code made a plain quote so
/// it never ends the quoting it is told in. Cut short, it says so. The user
/// part of every address and every link's key in it are cut first
/// ([`pill_proto::link_tokens::redact`]), so cutting it short never leaves
/// part of one.
pub(crate) fn command_line(command: &str) -> String {
    const COMMAND_LINE: usize = 100;
    let command = pill_proto::link_tokens::redact(command.trim());
    let first = command.lines().next().unwrap_or_default().trim_end();
    let mut line: String = first.chars().take(COMMAND_LINE).map(|c| if c == '`' { '\'' } else { c }).collect();
    if first.chars().count() > COMMAND_LINE || command.lines().nth(1).is_some() {
        line.push('\u{2026}');
    }
    line
}

/// The job a thread asked the member to start, by the id kept in the ask.
/// The id a job asked for is kept under, and whether its end wakes the
/// asker (all but one asked with `notify_on_end: false`).
fn asked_job(spec: &PartSpec) -> Option<(&JobId, bool)> {
    match spec {
        PartSpec::Change { of: Some(ChangeOf::Setting { command }), .. } => match &**command {
            Command::JobStart(job) => job.id.as_ref().map(|id| (id, job.notify_on_end != Some(false))),
            _ => None,
        },
        _ => None,
    }
}

/// The project a yes to a thread's `project.create` made: its name, its id
/// and its setup discussion's, kept on the part once it was
/// (`setting::apply_answered`; a thread never names either id itself).
fn asked_project(spec: &PartSpec) -> Option<(&str, &ProjectId, &ThreadId)> {
    match spec {
        PartSpec::Change { of: Some(ChangeOf::Setting { command }), .. } => match &**command {
            Command::ProjectCreate(a) => Some((a.name.trim(), a.id.as_ref()?, a.setup_thread.as_ref()?)),
            _ => None,
        },
        _ => None,
    }
}

/// Words as they were given, quoted.
fn quoted(text: &str) -> String {
    format!("\u{201c}{}\u{201d}", text.trim())
}

/// One part's answer as the asker reads it: what was asked, then what was
/// answered, in plain words. `start`: the answer stands, so the line names
/// the job a yes starts and how to read it, and says its note is to be
/// followed; never for an answer taken back, which is not acted on.
pub(crate) fn answer_line(part: &Part, given: &PartAnswer, harness: bool, start: bool) -> String {
    let asked = match &part.spec {
        PartSpec::Choice { question, .. }
        | PartSpec::Pick { question, .. }
        | PartSpec::Text { question, .. } => question.trim().to_owned(),
        PartSpec::Approve { action, .. } if super::channel::is_send_key(action) => "Send the message".to_owned(),
        // A harness's leave to act names little in its action ("Approve
        // command"): what it would do says which.
        PartSpec::Approve { action, does, .. } if harness && !does.trim().is_empty() => {
            format!("{} ({})", action.trim(), does.trim())
        }
        PartSpec::Approve { action, .. } => action.trim().to_owned(),
        PartSpec::Draft { recipient, .. } => format!("The draft to {}", recipient.trim()),
        PartSpec::SignOff { what, .. } => format!("Sign off {}", what.trim()),
        PartSpec::Spend { vendor, item, .. } => format!("Spend with {} on {}", vendor.trim(), item.trim()),
        // A bundle's part says which change it is ("Create the role
        // Research"), so each line of the answer is told apart.
        PartSpec::Change { .. } => super::setting::bundled_what(&part.blocks).unwrap_or_else(|| "The proposed change".to_owned()),
        PartSpec::Private { what } => what.trim().to_owned(),
        PartSpec::Secret { what, .. } => what.trim().to_owned(),
        PartSpec::Connect { .. } => "Sign in".to_owned(),
        PartSpec::Page { .. } => "The page".to_owned(),
        PartSpec::File { question, .. } => question.trim().to_owned(),
        PartSpec::Model { question, .. } => question.trim().to_owned(),
        PartSpec::ComputerUse { what, .. } => format!("Computer use: {}", what.trim()),
        PartSpec::OutwardDraft { channel, to, .. } => format!("The {} to {}", channel.as_str().replace('_', " "), to.join(", ")),
        PartSpec::PreflightApproval { action, target, .. } => format!("{} on {}", action.trim(), target.trim()),
        PartSpec::SecretLease { item_name, target_host, .. } => format!("Lend {} for {}", item_name.trim(), target_host.trim()),
        PartSpec::VaultUnlock { secret, .. } => format!("Unlock {}", secret.trim()),
        PartSpec::CardSave { card, vendor, .. } => format!("Save {} on file with {}", card.trim(), vendor.trim()),
    };
    let asked = if asked.is_empty() { format!("Part {}", part.id) } else { asked };
    let answer = match (&given.value, &part.spec) {
        // A yes that could not be made as asked: said so, with why, never
        // as a plain yes.
        (AnswerValue::Yes, _) if given.lapsed.is_some() => format!("yes, not made: {}", given.lapsed.as_deref().unwrap_or_default().trim()),
        (AnswerValue::Yes, PartSpec::Draft { .. }) => "yes, send it".to_owned(),
        // Sent exactly as approved, which may be as the member edited it:
        // the hub sends from the part (`approved_outward_draft`), and the
        // outward action recorded is updated with the provider's ids.
        (AnswerValue::Yes, PartSpec::OutwardDraft { to, cc, subject, body, attachments, outward_action_id, .. }) => {
            let edited = if part.edited_by_member { " as the member edited it" } else { "" };
            let mut said = format!("yes, send it exactly{edited}: to {}", to.join(", "));
            if !cc.is_empty() {
                said.push_str(&format!("; cc {}", cc.join(", ")));
            }
            said.push_str(&format!("; subject {:?}", subject.trim()));
            if !attachments.is_empty() {
                said.push_str(&format!("; attachments {}", attachments.iter().map(|a| a.name.trim()).collect::<Vec<_>>().join(", ")));
            }
            if let Some(action) = outward_action_id {
                said.push_str(&format!("; recorded as outward action `{action}`"));
            }
            said.push_str(&format!("\n  Body:\n{}", body));
            said
        }
        (AnswerValue::Yes, PartSpec::PreflightApproval { outward_action_id: Some(action), .. }) => format!("yes, go ahead; recorded as outward action `{action}`"),
        (AnswerValue::Yes, PartSpec::PreflightApproval { .. }) => "yes, go ahead".to_owned(),
        // Its id and how long alone: the value goes from the vault to the
        // run, never through the record or this message.
        (AnswerValue::Yes, PartSpec::SecretLease { lease_id: Some(lease), lease_expires_at, target_host, env, .. }) => {
            let until = lease_expires_at.map(|at| format!(" until {at} (ms)")).unwrap_or_default();
            let as_env = env.as_deref().map(|e| format!(" as `{e}`")).unwrap_or_default();
            format!("yes, lease `{lease}` is lent to this thread for {} alone{until}, once: the hub hands it to the run{as_env}; its value is never shown here", target_host.trim())
        }
        (AnswerValue::No, PartSpec::SecretLease { .. }) => "no, the lease is denied: nothing is lent".to_owned(),
        // What it may do with it now, once: never the value.
        (AnswerValue::Yes, PartSpec::VaultUnlock { secret, .. }) if given.through != pill_proto::vault::VAULT_UNLOCK_THROUGH => {
            format!("yes, and the vault has no password any more: use `{}` as its grant says", secret.trim())
        }
        (AnswerValue::Yes, PartSpec::VaultUnlock { secret, action, .. }) => format!(
            "yes, `{}` is unlocked for this thread, for one use (`{}`) within 4 hours: pass this ask's id as `ask` where the tool takes one",
            secret.trim(),
            action.as_str()
        ),
        (AnswerValue::No, PartSpec::VaultUnlock { .. }) => "no, it stays locked: do not ask again for the same use".to_owned(),
        // How it is used, once: this approves no charge, so a fill that names
        // an amount is refused.
        (AnswerValue::Yes, PartSpec::CardSave { card, vendor, .. }) => format!(
            "yes, this thread may save `{}` on file with {} once, within 4 hours: call `secret_card_fill` with this ask's id as `ask` and no `amount_minor`; a purchase needs a `spend` of its own",
            card.trim(),
            vendor.trim()
        ),
        (AnswerValue::No, PartSpec::CardSave { .. }) => "no, the card is not saved there: do not ask again for the same merchant".to_owned(),
        // A project's setup said yes to is made in the same step, and its
        // setup discussion opened: the asker sends the member there.
        (AnswerValue::Yes, PartSpec::Change { of: Some(ChangeOf::ProjectSetup { setup, made, setup_thread, .. }), .. }) if start => {
            let name = setup.name.trim();
            match (made, setup_thread) {
                (Some(project), Some(discussion)) => {
                    let handed = if setup.metadata.is_some() { ", handed your `metadata`" } else { "" };
                    format!("yes, so the project {name} (`{project}`) was made with its team, and its \"Project setup\" discussion (`{discussion}`) is open with its Hive{handed}: send the member there, and open no other discussion")
                }
                (Some(project), None) => format!("yes, so the project {name} (`{project}`) was made with its team"),
                (None, _) => format!("yes, so the project {name} was made with its team"),
            }
        }
        // Answered by itself: the machine said it is ready.
        (AnswerValue::Yes, PartSpec::ComputerUse { .. }) if given.through == super::cua::CUA_READY_THROUGH => {
            "ready: computer use is on and the permissions it needs are granted on that machine, so use the desktop again now".to_owned()
        }
        (AnswerValue::Yes, PartSpec::ComputerUse { .. }) => "yes, the member says computer use is set up: use the desktop again now".to_owned(),
        (AnswerValue::No, PartSpec::ComputerUse { .. }) => "no, computer use stays as it is: do the work without the desktop, or say why you need it".to_owned(),
        (AnswerValue::No, PartSpec::Connect { .. }) => "no, not now: the member dismissed this sign-in; do not ask again for it".to_owned(),
        // A job asked of the member starts on his yes under the id kept in
        // the ask: the asker reads what it prints by that id.
        (AnswerValue::Yes, spec) => match asked_job(spec).filter(|_| start) {
            Some((job, false)) => format!("yes, so the job starts as `{job}`: `job_output` with that id reads what it prints (if it cannot start, you will be told)"),
            Some((job, true)) => format!("yes, so the job starts as `{job}`: you are woken once when it ends (or if it cannot start); `job_output` with that id reads what it prints"),
            None => match asked_project(spec).filter(|_| start) {
                Some((name, project, setup)) => format!("yes, so the project {name} (`{project}`) was made with its team, and its \"Project setup\" discussion (`{setup}`) is open with its Hive: send the member there, and open no other discussion"),
                None => "yes".to_owned(),
            },
        },
        (AnswerValue::No, _) => "no".to_owned(),
        // A remote command answered `always`: it starts as on a yes, and
        // the next of its kind on that machine runs without asking.
        (AnswerValue::Always { .. }, _) if given.lapsed.is_some() => format!("yes, and from now on without asking, but this one was not made: {}", given.lapsed.as_deref().unwrap_or_default().trim()),
        (AnswerValue::Always { .. }, spec) => match asked_job(spec).filter(|_| start) {
            Some((job, false)) => format!("yes, and from now on without asking, so the job starts as `{job}`: `job_output` with that id reads what it prints (if it cannot start, you will be told)"),
            Some((job, true)) => format!("yes, and from now on without asking, so the job starts as `{job}`: you are woken once when it ends (or if it cannot start); `job_output` with that id reads what it prints"),
            None => "yes, and from now on without asking".to_owned(),
        },
        (AnswerValue::Chosen { options }, PartSpec::Choice { options: offered, .. }) => options
            .iter()
            .map(|id| {
                let label = offered.iter().find(|o| &o.id == id).map_or("", |o| o.label.trim());
                quoted(if label.is_empty() { id.as_str() } else { label })
            })
            .collect::<Vec<_>>()
            .join(", "),
        (AnswerValue::Chosen { options }, _) => options.iter().map(|o| quoted(o)).collect::<Vec<_>>().join(", "),
        (AnswerValue::Text { text }, PartSpec::Text { .. }) => quoted(text),
        (AnswerValue::Text { text }, PartSpec::File { .. }) => format!("answered in words instead of uploading a file: {}", quoted(text)),
        (AnswerValue::Text { text }, PartSpec::Approve { .. }) if harness => {
            format!("answered in words, so your harness was told no: {}", quoted(text))
        }
        (AnswerValue::Text { text }, _) if harness => {
            format!("answered in words, so your harness's question was closed: {}", quoted(text))
        }
        (AnswerValue::Text { text }, _) => format!("answered in words, not with a yes or a no: {}", quoted(text)),
        // Answered by itself: a health check found it good again.
        (AnswerValue::Given { .. }, PartSpec::Connect { .. }) if given.through == INTEGRATION_HEALTH_THROUGH => "signed in again: Pill's health check found it working".to_owned(),
        (AnswerValue::Given { .. }, PartSpec::Connect { .. }) => "signed in".to_owned(),
        // The name alone: the value is in the hub's key store, never here.
        (AnswerValue::Given { kept: Some(name), how_kept, .. }, PartSpec::Secret { name: asked, env, .. }) => secret_kept_line(name, asked, env, *how_kept),
        (AnswerValue::Given { .. }, _) => "handed over".to_owned(),
        (AnswerValue::Files { files, stored }, _) => uploaded_line(files, stored),
        (AnswerValue::Model { model: Some(model) }, _) => model_words(model),
        (AnswerValue::Model { model: None }, _) => "default model".to_owned(),
    };
    // A proposal the member edited before saying yes: the asker acts on
    // what was confirmed, never on what it proposed.
    let answer = if part.edited_by_member && start && given.lapsed.is_none() && matches!(given.value, AnswerValue::Yes | AnswerValue::Always { .. }) {
        match edited_summary(&part.spec) {
            Some(summary) => format!("{answer} (edited by member before confirming): {summary}"),
            None => format!("{answer} (edited by member before confirming)"),
        }
    } else {
        answer
    };
    // The note is said on a line of its own, under the answer it goes with,
    // so it is never read past: it is part of that answer. On an answer
    // taken back (`start` false) it is only said, never to be followed: the
    // asker acts on neither until the new answer comes.
    let note = given.note.trim();
    let mut line = if note.is_empty() {
        format!("{asked}: {answer}")
    } else if start {
        format!("{asked}: {answer}\n{NOTE_LEAD} {}", quoted(note))
    } else {
        format!("{asked}: {answer}\n{NOTE_TAKEN_BACK} {}", quoted(note))
    };
    // What was attached to the note, on lines of its own under it: never a
    // word more when nothing was.
    for attached in noted_lines(given, start) {
        line.push('\n');
        line.push_str(&attached);
    }
    line
}

/// A title, a name or a type someone else wrote, as the asker is told it:
/// on one line (`attach::one_line`), and with no curly quote that could
/// close the quotes it is told in and read on as words of the message.
fn outside_words(text: &str) -> String {
    pill_proto::attach::one_line(text).replace(['\u{201c}', '\u{201d}'], "\"")
}

/// What was attached to an answer's note, as the asker reads it: the
/// files, by name, type and size, on one line, then each reference with
/// what reads it. `start`: the answer stands; else it was taken back, and
/// what was attached is only said.
fn noted_lines(given: &PartAnswer, start: bool) -> Vec<String> {
    let lead = if start { NOTED_LEAD } else { NOTED_TAKEN_BACK };
    noted_items(given, start).into_iter().map(|item| format!("{lead} {item}")).collect()
}

/// What was attached to an answer's note, each said once with no lead:
/// the files on one item, then each reference ([`noted_lines`]). `read`:
/// each reference names the tools that read it. Every name and title
/// someone else wrote is told on one line (`attach::one_line`), so none
/// reads as a line of the message of its own.
pub(crate) fn noted_items(given: &PartAnswer, read: bool) -> Vec<String> {
    attached_items(&given.note_files, &given.note_stored, &given.note_refs, read)
}

/// [`noted_items`], of any note's: an answer's, or a dismissal's.
fn attached_items(files: &[AttachmentId], stored: &[StoredFile], refs: &[pill_proto::attach::Resolved], read: bool) -> Vec<String> {
    let one_line = outside_words;
    let mut items = Vec::new();
    if !files.is_empty() {
        let files = uploaded_line(files, stored);
        items.push(files.strip_prefix("uploaded ").unwrap_or(&files).to_owned());
    }
    for r in refs {
        let within = match (&r.project, &r.project_name) {
            (Some(id), Some(name)) if r.kind != "project" => format!(", in the project \u{201c}{}\u{201d} ({id})", one_line(name)),
            (Some(id), None) if r.kind != "project" => format!(", in the project {id}"),
            _ => String::new(),
        };
        let tools = r.read_with.iter().map(|t| format!("`{}`", one_line(t))).collect::<Vec<_>>().join(" or ");
        let reads = if read && !tools.is_empty() { format!(": read it with {tools}") } else { String::new() };
        items.push(format!("the {} {} ({}){within}{reads}", one_line(&r.kind.replace('_', " ")), quoted(&one_line(&r.title)), one_line(&r.id)));
    }
    items
}

/// A model as the asker is told it: its name, then its harness and effort
/// where they are set (`m (claude-code, effort: high)`).
fn model_words(model: &RoleModel) -> String {
    let set = |field: &Option<String>| field.as_deref().map(str::trim).filter(|f| !f.is_empty()).map(str::to_owned);
    let mut how: Vec<String> = set(&model.harness).into_iter().collect();
    if let Some(effort) = set(&model.effort) {
        how.push(format!("effort: {effort}"));
    }
    if let Some(speed) = set(&model.speed) {
        how.push(format!("speed: {speed}"));
    }
    if how.is_empty() {
        model.model.trim().to_owned()
    } else {
        format!("{} ({})", model.model.trim(), how.join(", "))
    }
}

/// A model as its three fields are kept on a role or a routine.
fn model_of(model: Option<&String>, harness: Option<&String>, effort: Option<&String>, speed: Option<&String>) -> Option<String> {
    model.filter(|m| !m.trim().is_empty()).map(|model| model_words(&RoleModel { model: model.clone(), harness: harness.cloned(), effort: effort.cloned(), speed: speed.cloned(), source: None }))
}

/// A rule's words as the member confirmed them, whole and fenced (at most
/// [`EDIT_TEXT_MOST`] characters): the asker keeps to exactly these, so
/// they are never cut short.
fn verbatim(text: &str) -> String {
    let text: String = text.trim().chars().take(EDIT_TEXT_MOST).collect();
    // Longer than any run of backticks in it, and never fewer than four,
    // so nothing in the rule closes its fence.
    let longest = text.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let fence = "`".repeat((longest + 1).max(4));
    format!("the rule, word for word:\n{fence}\n{text}\n{fence}")
}

/// The source a role's change names, for the asker: as its own call names
/// one (`api:Moon`), or that it names none.
fn source_bit(source: Option<&String>) -> String {
    match source.map(|s| s.trim()).filter(|s| !s.is_empty()) {
        Some(source) => format!("source {}", quoted(&outside_words(source))),
        None => "no source named".to_owned(),
    }
}

/// Whether a role's source is worth saying: one it names, or none beside a
/// model or harness that may take one. A harness with one way in has none.
fn source_said(source: Option<&String>, model: Option<&String>, harness: Option<&String>) -> bool {
    source.is_some_and(|s| !s.trim().is_empty()) || ((model.is_some() || harness.is_some()) && harness.is_none_or(|h| pill_proto::api::is_multi_source_harness(h)))
}

/// What a proposal the member edited says now, in a few words, for the
/// asker: never a place, a repository, a Git account or a folder, which a
/// member may have added from where the asker does not see.
fn edited_summary(spec: &PartSpec) -> Option<String> {
    let PartSpec::Change { of: Some(of), after, .. } = spec else { return None };
    let said = match of {
        ChangeOf::Rule { .. } => verbatim(after),
        ChangeOf::Outcome { title, .. } => format!("outcome {}", quoted(title)),
        ChangeOf::Routine { routine } => {
            let mut said = format!("routine {}", quoted(&routine.name));
            if let RoutineDoes::Turn { model, harness, effort, speed, .. } = &routine.does {
                if let Some(model) = model_of(model.as_ref(), harness.as_ref(), effort.as_ref(), speed.as_ref()) {
                    said.push_str(&format!(", on {model}"));
                }
            }
            said
        }
        ChangeOf::Setting { command } => match &**command {
            Command::RoleCreate(a) => {
                let mut bits = vec![format!("role {}", quoted(&a.name))];
                bits.extend(model_of(a.model.as_ref(), a.harness.as_ref(), a.effort.as_ref(), a.speed.as_ref()).map(|m| format!("on {m}")));
                if a.model.is_none() {
                    bits.push("no model named".to_owned());
                }
                if source_said(a.source.as_ref(), a.model.as_ref(), a.harness.as_ref()) {
                    bits.push(source_bit(a.source.as_ref()));
                }
                bits.extend(a.at_once.map(|n| format!("{n} at once")));
                bits.extend(a.context_window.map(|w| format!("{} context", w.as_str())));
                bits.extend(a.auto_compact_cold_over.map(|n| format!("compact when idle over {n} tokens")));
                bits.extend(a.auto_rotate_over.map(|n| format!("fresh session when idle over {n} tokens")));
                bits.extend(a.prompt_cache_ttl.map(|t| format!("{} prompt cache", t.as_str())));
                bits.join(", ")
            }
            Command::RoleUpdate(a) => {
                let mut bits = vec![match &a.name {
                    Some(name) => format!("role {}", quoted(name)),
                    None => "the role".to_owned(),
                }];
                bits.extend(model_of(a.model.as_ref(), a.harness.as_ref(), a.effort.as_ref(), a.speed.as_ref()).map(|m| format!("on {m}")));
                if a.clear.contains(&RoleField::Model) {
                    bits.push("no model".to_owned());
                }
                // A source goes with its model and its harness: said with
                // either, whether it is named, emptied or dropped in the edit.
                let emptied = [RoleField::Model, RoleField::Harness, RoleField::Source].iter().any(|f| a.clear.contains(f));
                if a.source.is_none() && emptied {
                    bits.push("no source".to_owned());
                } else if source_said(a.source.as_ref(), a.model.as_ref(), a.harness.as_ref()) {
                    bits.push(source_bit(a.source.as_ref()));
                }
                bits.extend(a.at_once.map(|n| format!("{n} at once")));
                if a.clear.contains(&RoleField::AtOnce) {
                    bits.push("no limit at once".to_owned());
                }
                bits.extend(a.context_window.map(|w| format!("{} context", w.as_str())));
                if a.clear.contains(&RoleField::ContextWindow) {
                    bits.push("default context".to_owned());
                }
                bits.extend(a.auto_compact_cold_over.map(|n| format!("compact when idle over {n} tokens")));
                bits.extend(a.auto_rotate_over.map(|n| format!("fresh session when idle over {n} tokens")));
                if a.clear.contains(&RoleField::AutoCompactColdOver) {
                    bits.push("never compact when idle".to_owned());
                }
                if a.clear.contains(&RoleField::AutoRotateOver) {
                    bits.push("no fresh session by context".to_owned());
                }
                bits.extend(a.prompt_cache_ttl.map(|t| format!("{} prompt cache", t.as_str())));
                if a.clear.contains(&RoleField::PromptCacheTtl) {
                    bits.push("default prompt cache".to_owned());
                }
                bits.join(", ")
            }
            Command::RuleAdd(a) => verbatim(&a.text),
            Command::RuleEdit(a) => verbatim(a.text.as_deref().unwrap_or_default()),
            Command::ProjectCreate(a) => {
                let mut bits = vec![format!("project {}", quoted(&a.name))];
                bits.extend(a.hive.as_ref().map(|m| format!("Hive on {}", model_words(m))));
                bits.extend(a.workhorse.as_ref().map(|m| format!("workhorse on {}", model_words(m))));
                bits.join(", ")
            }
            _ => return None,
        },
        ChangeOf::ProjectSetup { setup, .. } => {
            let mut bits = vec![format!("project {}", quoted(&setup.name))];
            bits.extend(setup.hive.as_ref().map(|m| format!("Hive on {}", model_words(&m.model))));
            bits.extend(setup.workhorse.as_ref().map(|m| format!("workhorse on {}", model_words(&m.model))));
            bits.join(", ")
        }
        ChangeOf::Memory { .. } | ChangeOf::Role { .. } => return None,
    };
    Some(said)
}

/// A secret kept for the asker, as it is told: the name it is kept under
/// (the value is never told), how (new, written over, or one kept before
/// picked), and how it is given to a job or a routine. A saved secret the
/// member picked in place of the one asked for (`asked`) is said so, so
/// the asker names the one picked. An `env` other than the name is given
/// with `secrets` (a job) or `env_secrets` (a routine).
fn secret_kept_line(name: &str, asked: &str, env: &str, how: Option<HowKept>) -> String {
    let env = env.trim();
    let how = match how {
        Some(HowKept::Saved) => " (new)",
        Some(HowKept::Replaced) => " (written over the one kept before)",
        Some(HowKept::UsedSaved) => " (one kept before)",
        None => "",
    };
    let asked = asked.trim();
    let chose = if !asked.is_empty() && asked != name { format!("; asked for `{asked}`, member chose `{name}`") } else { String::new() };
    // The variable it is given as: the one asked for, else the name asked
    // for when it is one a program may have, else one the asker names.
    let shaped = |text: &str| !text.is_empty() && pill_proto::validate_env_keys(&[text.to_owned()]).is_ok();
    let var = if !env.is_empty() {
        env
    } else if shaped(asked) {
        asked
    } else {
        "<VAR>"
    };
    // A routine takes it in `env_keys` only under its own name, which must
    // be a variable's; else under another, in `env_secrets`.
    let routine = if var == name && shaped(name) { format!("`env_keys: [\"{name}\"]`") } else { format!("`env_secrets: {{\"{var}\": \"{name}\"}}`") };
    format!("kept in the hub's secrets as `{name}`{how}{chose}: give it to a job with `secrets: {{\"{var}\": \"{name}\"}}`, to a routine with {routine}; `secrets_list` lists it; its value is never told")
}

/// Whether a part's answer names a secret the hub kept for it (B28): what
/// a routine's reach to secrets reads, so its answer or its taking back
/// changes that reach.
fn names_kept_secret(part: &Part) -> bool {
    matches!(part.spec, PartSpec::Secret { .. }) && part.answer.as_ref().is_some_and(|given| given.value.kept().is_some())
}

/// Files uploaded as an answer, in plain words: how many, then each one's
/// name, type and size (`uploaded 1 file: a.pdf (application/pdf, 248 KB)`).
fn uploaded_line(files: &[AttachmentId], stored: &[StoredFile]) -> String {
    let one_line = outside_words;
    let count = files.len();
    let noun = if count == 1 { "file" } else { "files" };
    let each: Vec<String> = files
        .iter()
        .map(|id| match stored.iter().find(|m| m.id == *id) {
            Some(meta) => format!("{} ({}, {})", one_line(&meta.name), one_line(&meta.mime), size_said(meta.size)),
            None => format!("`{id}`"),
        })
        .collect();
    if each.is_empty() {
        format!("uploaded {count} {noun}")
    } else {
        format!("uploaded {count} {noun}: {}", each.join(", "))
    }
}

/// The files of answers `before` held that `after` no longer does, each
/// once: an answer taken back, or one a closed branch cleared.
fn files_cleared(before: &Ask, after: &Ask) -> Vec<AttachmentId> {
    let mut gone: Vec<AttachmentId> = Vec::new();
    for part in &before.parts {
        let Some(given) = &part.answer else { continue };
        if after.part(&part.id).is_some_and(|p| p.answer.is_some()) {
            continue;
        }
        let uploaded = match &given.value {
            AnswerValue::Files { files, .. } => files.as_slice(),
            _ => &[],
        };
        for id in uploaded.iter().chain(&given.note_files) {
            if !gone.contains(id) {
                gone.push(id.clone());
            }
        }
    }
    gone
}

/// What starts the line of a note given with an answer, as the asker reads it.
pub(crate) const NOTE_LEAD: &str = "Their note with this answer (part of the answer, follow it):";
/// What starts it on an answer taken back: said, not to be acted on.
pub(crate) const NOTE_TAKEN_BACK: &str = "The note given with it:";
/// What starts each line of what was attached to that note.
pub(crate) const NOTED_LEAD: &str = "Attached to their note:";
/// And on an answer taken back.
pub(crate) const NOTED_TAKEN_BACK: &str = "Attached to the note given with it:";

/// Whether a thread only reads: its role reads only, or it helps a thread
/// that does (the node runs a reader's helper read-only too). Read from the
/// role as it is now, as the hub reads it when it starts the thread's run.
/// A helper chain deeper than the walk looks reads as read-only
/// (`pill_proto::rows::reads_only_through_helpers`).
pub(crate) fn reads_only(ctx: &Ctx, thread: &ThreadId) -> R<bool> {
    reads_only_in(ctx.conn, thread)
}

/// Whether a thread works in the folder it was given itself, with no worktree
/// of its own: it only reads ([`reads_only`]), or it was started to edit that
/// folder ([`Thread::shares_folder`]), or it helps a thread that does. Looked
/// for up its helper parents as [`reads_only`] is, and for the same reason: a
/// helper's own row says neither.
fn in_given_folder(ctx: &Ctx, thread: &ThreadId) -> R<bool> {
    Ok(reads_only(ctx, thread)?
        || pill_proto::rows::reads_only_through_helpers(thread, |id| -> R<_> {
            let row = ctx.get::<Thread>(id.as_str())?;
            Ok(row.map(|row| (row.shares_folder, pill_proto::rows::helper_parent(row.parent.as_ref()))))
        })?)
}

/// [`reads_only`], read straight from the record.
pub(crate) fn reads_only_in(conn: &rusqlite::Connection, thread: &ThreadId) -> R<bool> {
    pill_proto::rows::reads_only_through_helpers(thread, |id| {
        let Some(row) = crate::ctx::get::<Thread>(conn, id.as_str())? else {
            return Ok(None);
        };
        let reads = match &row.role {
            Some(role) => crate::ctx::get::<Role>(conn, role.as_str())?.is_some_and(|role| role.reads_only),
            None => false,
        };
        Ok(Some((reads, pill_proto::rows::helper_parent(row.parent.as_ref()))))
    })
}

/// The project whose gates judge an ask, as `derive::ask_place` places it:
/// its item's (also when a thread of another project asks it), else its
/// thread's, else the one the record raised it in (`in_project`).
///
/// A thread that straddles a sealed wall speaks for no project, its own
/// included, so it has none here. Nor has an ask one thread raises for
/// another whose work it does not see (`sees_thread`: an open thread for a
/// helper of its own in a sealed project). So neither what is refused nor
/// who is asked tells of a sealed project's gates across its wall.
fn gate_project(ctx: &Ctx, item: Option<&Item>, thread: Option<&ThreadId>, in_project: Option<&ProjectId>) -> R<Option<Project>> {
    let mut project = item.and_then(|i| i.project.clone());
    if project.is_none() {
        project = match thread {
            Some(thread) => match ctx.get::<Thread>(thread.as_str())? {
                Some(row) if row.project.is_some() && !super::reach::straddles_at(&row, ctx)? && caller_sees(ctx, &row)? => row.project,
                _ => None,
            },
            None => in_project.cloned(),
        };
    }
    match project {
        Some(project) => ctx.get::<Project>(project.as_str()),
        None => Ok(None),
    }
}

/// Whether the caller sees this thread's work: another thread by its reach
/// (`sees_thread`); the thread itself, the member and the hub always.
pub(crate) fn caller_sees(ctx: &Ctx, row: &Thread) -> R<bool> {
    let Actor::Thread { thread: caller } = &ctx.actor else {
        return Ok(true);
    };
    if *caller == row.id {
        return Ok(true);
    }
    let Some(caller) = ctx.get::<Thread>(caller.as_str())? else {
        return Ok(false);
    };
    Ok(sees_thread(&super::reach::reaching(ctx, &caller)?, &super::reach::reaching(ctx, row)?))
}

/// The most gates one ask is for.
const ASK_GATES_MOST: usize = 16;

/// Where a gate comes among several an ask is for: what goes outside or
/// cannot be undone, then what spends, then any other.
fn gate_rank(gate: &str) -> u8 {
    match gate {
        "outside" | "irreversible" => 0,
        "spends" => 1,
        _ => 2,
    }
}

/// Every gate an ask is raised for (`gate`, then `gates`), each once, the
/// strictest first ([`gate_rank`]) and otherwise as sent: the first is kept
/// in `gate`, all that a client from before `gates` reads, and it must not
/// take such an ask for one it may answer in one press. A name that is
/// blank, or more than [`ASK_GATES_MOST`], refuses it.
fn gates_asked(a: &AskRaise) -> R<Vec<String>> {
    let mut gates: Vec<String> = Vec::new();
    for gate in a.gate.iter().chain(&a.gates) {
        if gate.trim().is_empty() {
            return invalid("an ask's gate has a name: leave out `gate` and `gates` for a plain question");
        }
        if gates.contains(gate) {
            continue;
        }
        if gates.len() == ASK_GATES_MOST {
            return invalid(format!("an ask is for at most {ASK_GATES_MOST} gates"));
        }
        gates.push(gate.clone());
    }
    gates.sort_by_key(|gate| gate_rank(gate));
    Ok(gates)
}

/// Whether an ask's gate is one the member decides (`ask`) in the project
/// it is asked in ([`gate_project`]). Outside a project the built-in gates
/// ask the member.
fn gate_asks_member(gate: Option<&str>, project: Option<&Project>) -> bool {
    let Some(gate) = gate else {
        return false;
    };
    let Some(project) = project else {
        return true;
    };
    project
        .settings
        .gates
        .iter()
        .find(|g| g.name == gate)
        .is_none_or(|g| matches!(g.decides, Decides::Ask { .. }))
}

#[cfg(test)]
mod secret_part_tests {
    //! Track 3: where a `secret` part may be asked from, and the reach it
    //! may ask for, on rows tagged as a channel's conversation (which the
    //! record's own commands make only through a channel's message).

    use pill_proto::command::{AskRaise, CompartmentCreate, ProjectCreate, ProjectSetCompartment, ThreadCreate};
    use pill_proto::*;

    use crate::ctx::Stop;
    use crate::{RecordStore, SqliteStore};

    fn applied(store: &mut SqliteStore, owner: &MemberId, n: u32, command: Command) -> String {
        let applied = store.apply(&Envelope::new(format!("c{n}"), Actor::Member { member: owner.clone() }, command), 1_000).unwrap();
        let Output::Created { row } = applied.output else { panic!("{:?}", applied.output) };
        row.id
    }

    fn thread_in(store: &mut SqliteStore, owner: &MemberId, n: u32, project: Option<ProjectId>) -> ThreadId {
        let create = ThreadCreate {
            target: None,
            id: None,
            project,
            title: "Release job".into(),
            ask: None,
            role: None,
            model: None,
            harness: None,
            place: None,
            anywhere: false,
            paths: Vec::new(),
            origin: None,
            parent: None,
            outcomes: Vec::new(),
            short_desc: None,
            focus_paths: Vec::new(),
            folder: Some("/srv/work".into()),
            effort: None,
            claim_item: None,
            worktree: None,
            claim_lease_ms: None,
            expected_holder_role: None,
            sandbox_image: None,
            first_message: None,
            speed: None,
            source: None,
            handoff: None,
            handoff_post: None,
        };
        ThreadId::parse(&applied(store, owner, n, Command::ThreadCreate(create))).unwrap()
    }

    fn secret_raise(thread: &ThreadId, scope: Option<&str>) -> AskRaise {
        let mut part = serde_json::json!({ "id": "token", "kind": "secret", "name": "GH_TOKEN", "what": "A GitHub token for the release job" });
        if let Some(scope) = scope {
            part["scope"] = serde_json::json!(scope);
        }
        AskRaise {
            deliverables: Vec::new(),
            retention_sources: Default::default(),
            kept_media: Vec::new(),
            project: None,
            id: None,
            item: None,
            thread: Some(thread.clone()),
            to: None,
            title: "A GitHub token".into(),
            attachments: Vec::new(),
            blocking: false,
            gate: None,
            gates: Vec::new(),
            parts: vec![serde_json::from_value(part).unwrap()],
            together: false,
            brief: Brief { context: "The release job opens pull requests and no token is kept for it yet.".into(), ..Brief::default() },
            blocks: Vec::new(),
        }
    }

    fn refusal(out: Result<Output, Stop>) -> String {
        match out {
            Err(Stop::No(rejected)) => rejected.to_string(),
            other => panic!("not refused: {:?}", other.map_err(Stop::into_rejected)),
        }
    }

    #[test]
    fn a_secret_is_never_asked_from_a_channels_conversation() {
        let mut store = SqliteStore::in_memory().unwrap();
        let owner = store.init("A workspace", "The owner", 1_000).unwrap();
        let thread = thread_in(&mut store, &owner, 1, None);
        let tags = [
            // The owner's own assistant thread, on iMessage.
            (Some(AssistantSession {
                session_context: SessionContext::MessageAssistant,
                contact_id: ContactId::parse("ctc_01JD0000000000000000000001").unwrap(),
                contact_name: "The owner".into(),
                contact_tier: Tier::Owner,
                line: "imessage".into(),
                agent: false,
                stored: false,
                reads: false,
            }), None),
            // A thread a channel opened.
            (None, Some(ThreadOrigin::Channel { channel: "telegram".into(), contact: ContactId::parse("ctc_01JD0000000000000000000001").unwrap() })),
        ];
        for (assistant, origin) in tags {
            store
                .in_test_ctx(Actor::Thread { thread: thread.clone() }, |ctx| {
                    let mut row: Thread = ctx.need(thread.as_str()).unwrap();
                    row.assistant = assistant.clone();
                    if let Some(origin) = origin.clone() {
                        row.origin = origin;
                    }
                    ctx.put(&mut row).unwrap();
                    let why = refusal(super::raise(ctx, &secret_raise(&thread, None)));
                    // The owner's own assistant thread: refused for its secret
                    // part. A thread a channel opened is a contact's, which
                    // raises no ask at all.
                    let contacts = origin.is_some() && why.contains("contact's conversation");
                    assert!(contacts || (why.contains("messaging channel") && why.contains("Inbox")), "{why}");
                    Ok(())
                })
                .unwrap();
        }
    }

    #[test]
    fn a_secrets_scope_is_the_asking_projects_and_never_the_workspace_from_a_sealed_one() {
        let mut store = SqliteStore::in_memory().unwrap();
        let owner = store.init("A workspace", "The owner", 1_000).unwrap();
        let project = |store: &mut SqliteStore, n: u32, name: &str| ProjectId::parse(&applied(store, &owner, n, Command::ProjectCreate(serde_json::from_value::<ProjectCreate>(serde_json::json!({ "name": name })).unwrap()))).unwrap();
        let sealed = project(&mut store, 1, "Client S");
        let open = project(&mut store, 2, "Website");
        let wall = CompartmentId::parse(&applied(&mut store, &owner, 3, Command::CompartmentCreate(CompartmentCreate { id: None, name: "S".into(), sealed: true }))).unwrap();
        store.apply(&Envelope::new("c4".to_owned(), Actor::Member { member: owner.clone() }, Command::ProjectSetCompartment(ProjectSetCompartment { project: sealed.clone(), compartment: Some(wall) })), 1_000).unwrap();
        let in_sealed = thread_in(&mut store, &owner, 5, Some(sealed));
        let in_open = thread_in(&mut store, &owner, 6, Some(open));
        let outside = thread_in(&mut store, &owner, 7, None);
        let raise = |store: &mut SqliteStore, thread: &ThreadId, scope: Option<&str>| store.in_test_ctx(Actor::Thread { thread: thread.clone() }, |ctx| super::raise(ctx, &secret_raise(thread, scope)));
        // From a sealed compartment: its project's, never the workspace's.
        let why = refusal(raise(&mut store, &in_sealed, Some("workspace")));
        assert!(why.contains("sealed compartment") && why.contains("never `workspace`"), "{why}");
        assert!(raise(&mut store, &in_sealed, Some("project")).is_ok());
        assert!(raise(&mut store, &in_sealed, None).is_ok());
        // From an open project: either.
        for scope in [None, Some("project"), Some("workspace")] {
            assert!(raise(&mut store, &in_open, scope).is_ok(), "{scope:?}");
        }
        // Outside every project: the workspace's, never a project's.
        let why = refusal(raise(&mut store, &outside, Some("project")));
        assert!(why.contains("outside any project"), "{why}");
        assert!(raise(&mut store, &outside, Some("workspace")).is_ok());
        assert!(raise(&mut store, &outside, None).is_ok());
    }
    /// The ask the record raises in a project (`raise_checked_in`, a
    /// routine held too long) is placed by that project only on no thread:
    /// a thread acting, or one named, is refused before a row is written,
    /// so no thread (a straddler least of all) pairs a project it may not
    /// speak for with its own. The hub's, on no thread, is raised there.
    #[test]
    fn an_ask_raised_in_a_project_is_never_a_threads() {
        let mut store = SqliteStore::in_memory().unwrap();
        let owner = store.init("A workspace", "The owner", 1_000).unwrap();
        let project = |store: &mut SqliteStore, n: u32, name: &str| ProjectId::parse(&applied(store, &owner, n, Command::ProjectCreate(serde_json::from_value::<ProjectCreate>(serde_json::json!({ "name": name })).unwrap()))).unwrap();
        let sealed = project(&mut store, 1, "Client S");
        let open = project(&mut store, 2, "Website");
        let wall = CompartmentId::parse(&applied(&mut store, &owner, 3, Command::CompartmentCreate(CompartmentCreate { id: None, name: "S".into(), sealed: true }))).unwrap();
        store.apply(&Envelope::new("c4".to_owned(), Actor::Member { member: owner.clone() }, Command::ProjectSetCompartment(ProjectSetCompartment { project: sealed.clone(), compartment: Some(wall) })), 1_000).unwrap();
        let in_sealed = thread_in(&mut store, &owner, 5, Some(sealed.clone()));
        let held = |thread: Option<&ThreadId>| AskRaise {
            deliverables: Vec::new(),
            retention_sources: Default::default(),
            kept_media: Vec::new(),
            project: None,
            id: None,
            item: None,
            thread: thread.cloned(),
            to: None,
            title: "Poster sweep is held".into(),
            attachments: Vec::new(),
            blocking: false,
            gate: None,
            gates: Vec::new(),
            parts: vec![NewPart {
                id: None,
                spec: PartSpec::Choice {
                    question: "Poster sweep has not run since it fell due: it waits on an item.".into(),
                    options: vec![
                        ChoiceOption { id: "wait".into(), label: "Keep it held".into(), consequence: "It runs once when what it needs is back.".into(), blocks: Vec::new() },
                        ChoiceOption { id: "off".into(), label: "Turn it off".into(), consequence: "It stops, and the held run is dropped.".into(), blocks: Vec::new() },
                    ],
                    several: false,
                },
                required: true,
                recommended: None,
                on: None,
                blocks: Vec::new(),
                when: None,
            }],
            together: false,
            brief: Default::default(),
            blocks: Vec::new(),
        };
        let as_thread = Actor::Thread { thread: in_sealed.clone() };
        store
            .in_test_ctx(Actor::Hub, |ctx| {
                // A thread acting, a straddler's or any: refused, with no
                // thread named.
                ctx.actor = as_thread.clone();
                for project in [&open, &sealed] {
                    let why = refusal(super::raise_checked_in(ctx, &held(None), Some(project.clone())));
                    assert!(why.contains("placed by its thread"), "{why}");
                }
                // The member, a routine's run or a view: none is the hub,
                // and none names a project for an ask either (m3).
                for actor in [Actor::Member { member: owner.clone() }, Actor::Routine { routine: RoutineId::parse("rtn_01JD0000000000000000000000").unwrap() }] {
                    ctx.actor = actor;
                    let why = refusal(super::raise_checked_in(ctx, &held(None), Some(open.clone())));
                    assert!(why.contains("only the hub"), "{why}");
                }
                ctx.actor = as_thread.clone();
                // And below it: `raise_as` itself never pairs a project
                // with a thread, the acting one included, should a caller
                // skip the check.
                let why = refusal(super::raise_as(ctx, &held(None), AskFrom::Pill, super::Raising::Gate, true, Some(open.clone())));
                assert!(why.contains("placed by its thread"), "{why}");
                // Named, by the hub: refused as before.
                ctx.actor = Actor::Hub;
                let why = refusal(super::raise_checked_in(ctx, &held(Some(&in_sealed)), Some(open.clone())));
                assert!(why.contains("placed by them"), "{why}");
                assert!(ctx.list::<Ask>("1", &[])?.is_empty(), "nothing refused was written");

                // The hub's, on no thread: raised in the project named.
                let raised = super::raise_checked_in(ctx, &held(None), Some(sealed.clone()))?;
                let Output::Raised { ask } = raised else { panic!("{raised:?}") };
                assert_eq!((ask.project.as_ref(), ask.thread.as_ref()), (Some(&sealed), None));
                Ok(())
            })
            .unwrap();
    }
}

#[cfg(test)]
mod member_ask_routing_tests {
    //! Member asks never tell Hive (`itm_01MA5BZ3MFFRE7ZT87ZDGKDDNQ`,
    //! `bugs/triage #27165`). These tests call the reducer directly and
    //! reach two paths no command reaches. A job ask about another
    //! project's item: a setting's ask carries no item. And
    //! `project_hive_sees` on its own, without the outer `Viewer::ask_seen`
    //! guard every thread's command passes first.

    use pill_proto::command::*;
    use pill_proto::*;

    use crate::ctx::Ctx;
    use crate::{RecordStore, SqliteStore};

    fn apply(store: &mut SqliteStore, actor: Actor, n: &mut u32, command: Command) -> Output {
        *n += 1;
        let name = command.name();
        match store.apply(&Envelope::new(format!("c{n}"), actor, command), 1_000) {
            Ok(applied) => applied.output,
            Err(rejected) => panic!("`{name}` was refused: {rejected}"),
        }
    }

    fn created(output: Output) -> String {
        match output {
            Output::Created { row } => row.id,
            other => panic!("nothing was made: {other:?}"),
        }
    }

    fn new_thread(project: &ProjectId, title: &str, role: Option<RoleId>) -> ThreadCreate {
        ThreadCreate {
            target: None,
            id: None,
            project: Some(project.clone()),
            title: title.into(),
            ask: None,
            role,
            model: None,
            harness: None,
            place: None,
            anywhere: false,
            paths: Vec::new(),
            origin: None,
            parent: None,
            outcomes: Vec::new(),
            short_desc: None,
            focus_paths: Vec::new(),
            folder: None,
            effort: None,
            claim_item: None,
            worktree: None,
            claim_lease_ms: None,
            expected_holder_role: None,
            sandbox_image: None,
            first_message: None,
            speed: None,
            source: None,
            handoff: None,
            handoff_post: None,
        }
    }

    /// A workspace with the owner, made up step by step.
    struct Desk {
        store: SqliteStore,
        owner: Actor,
        n: u32,
    }

    impl Desk {
        fn new() -> Desk {
            let mut store = SqliteStore::in_memory().unwrap();
            let owner = store.init("A workspace", "The owner", 1_000).unwrap();
            Desk { store, owner: Actor::Member { member: owner }, n: 0 }
        }

        fn project(&mut self, name: &str) -> ProjectId {
            let create = serde_json::from_value::<ProjectCreate>(serde_json::json!({ "name": name })).unwrap();
            ProjectId::parse(&created(apply(&mut self.store, self.owner.clone(), &mut self.n, Command::ProjectCreate(create)))).unwrap()
        }

        /// The member's discussion in `project`: a Hive thread.
        fn hive(&mut self, project: &ProjectId) -> ThreadId {
            let create = new_thread(project, "Hive", None);
            ThreadId::parse(&created(apply(&mut self.store, self.owner.clone(), &mut self.n, Command::ThreadCreate(create)))).unwrap()
        }

        /// A workhorse `hive` starts in `project`.
        fn worker(&mut self, project: &ProjectId, hive: &ThreadId) -> ThreadId {
            let role = self
                .store
                .all::<Role>()
                .unwrap()
                .into_iter()
                .find(|r| r.project_role == Some(ProjectRole::Workhorse) && r.scope == Scope::Project { project: project.clone() })
                .expect("every project starts with a workhorse")
                .id;
            let create = new_thread(project, "Worker", Some(role));
            ThreadId::parse(&created(apply(&mut self.store, Actor::Thread { thread: hive.clone() }, &mut self.n, Command::ThreadCreate(create)))).unwrap()
        }

        /// An item filed under a new outcome of `project`.
        fn item(&mut self, project: &ProjectId) -> ItemId {
            let outcome = OutcomeId::parse(&created(apply(
                &mut self.store,
                self.owner.clone(),
                &mut self.n,
                Command::OutcomeCreate(OutcomeCreate { id: None, project: project.clone(), parent: None, title: "The launch".into(), rank: None }),
            )))
            .unwrap();
            let file = serde_json::from_value::<ItemFile>(serde_json::json!({ "outcome": outcome, "title": "Launch post approved" })).unwrap();
            match apply(&mut self.store, self.owner.clone(), &mut self.n, Command::ItemFile(file)) {
                Output::Filed { item, .. } => item,
                other => panic!("nothing was filed: {other:?}"),
            }
        }
    }

    fn hidden_threads(ctx: &Ctx) -> usize {
        ctx.list::<Thread>("1", &[]).unwrap().into_iter().filter(|t| t.origin.is_hidden_hub()).count()
    }

    fn told(ctx: &Ctx) -> usize {
        ctx.events.iter().filter(|e| e.kind == EventKind::HiveTold).count()
    }

    fn ask_of(thread: &ThreadId, item: Option<ItemId>, spec: PartSpec) -> AskRaise {
        AskRaise {
            deliverables: Vec::new(),
            retention_sources: Default::default(),
            kept_media: Vec::new(),
            project: None,
            id: None,
            item,
            thread: Some(thread.clone()),
            to: None,
            title: "A question".into(),
            attachments: Vec::new(),
            blocking: false,
            gate: None,
            gates: Vec::new(),
            parts: vec![NewPart { id: None, spec, required: true, recommended: None, on: None, blocks: Vec::new(), when: None }],
            together: false,
            brief: Brief { context: "A worker asks so its work can go on: this ask is a test fixture.".into(), ..Brief::default() },
            blocks: Vec::new(),
        }
    }

    fn raised(output: Output) -> Ask {
        match output {
            Output::Raised { ask } => *ask,
            other => panic!("no ask was raised: {other:?}"),
        }
    }

    /// P2-2: a worker of project A asks for a job its own Hive could
    /// decide (a new sandbox, destroyed after), on an item of project B.
    /// Project B's Hive never starts a job for a thread outside it
    /// (`setting::hive_may_start`). So the ask is the member's, and it is
    /// settled before any Hive thread is told (`hive_takes_job` with
    /// `across`). No `hive.told` is emitted, no check-in is opened in
    /// either project, and `via` is none, as no Hive is looked up across
    /// projects. The same job asked on no item stays Hive's: its own
    /// project's check-in is told and takes it.
    #[test]
    fn a_job_asked_about_another_projects_item_tells_no_hive() {
        let mut desk = Desk::new();
        let a = desk.project("Engineering");
        let b = desk.project("Marketing");
        let a_hive = desk.hive(&a);
        desk.hive(&b);
        let worker = desk.worker(&a, &a_hive);
        let theirs = desk.item(&b);
        let job = PartSpec::Change {
            of: Some(ChangeOf::Setting {
                command: Box::new(Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: worker.clone(), command: "cargo test --locked".into(), place: None, sandbox: Some(Default::default()), notify_on_end: None, node: None, folder: None, if_allowed: false })),
            }),
            before: String::new(),
            after: "Run `cargo test --locked` in a new sandbox, destroyed once it ends.".into(),
        };
        desk.store
            .in_test_ctx(Actor::Thread { thread: worker.clone() }, |ctx| {
                // The premise: the job alone is one Hive may decide.
                assert!(!super::super::setting::asks_member(ctx, &job, Some(&worker))?, "a job its own Hive could decide");
                let hidden = hidden_threads(ctx);
                let ask = raised(super::raise_checked(ctx, &ask_of(&worker, Some(theirs.clone()), job.clone()))?);
                assert_eq!(ask.project.as_ref(), Some(&b), "an ask about B's item is B's");
                assert_eq!((ask.for_hive.as_ref(), ask.via.as_ref()), (None, None), "the member's, through no Hive");
                assert_eq!(told(ctx), 0, "no Hive was told");
                assert_eq!(hidden_threads(ctx), hidden, "no check-in opened in either project");

                // The same job on no item: its own project's Hive's.
                let own = raised(super::raise_checked(ctx, &ask_of(&worker, None, job.clone()))?);
                let check_in = own.for_hive.clone().expect("Hive's to decide");
                let row: Thread = ctx.need(check_in.as_str())?;
                assert_eq!((row.project.as_ref(), row.origin.is_hidden_hub()), (Some(&a), true));
                assert_eq!(told(ctx), 1, "its own project's check-in was told");
                Ok(())
            })
            .unwrap();
    }

    /// M4: `project_hive_sees`, the test `combine` puts to a Hive thread
    /// that is not the ask's `via`. It holds only for a Hive thread of the
    /// ask's project that sees the asker's work and the whole ask. It is
    /// refused to a worker, to another project's Hive, once the asker is
    /// behind a sealed wall from that Hive, and, failing closed, for an ask
    /// with no asking thread or one whose asker is gone.
    #[test]
    fn project_hive_sees_holds_only_for_a_hive_that_sees_the_asker() {
        let mut desk = Desk::new();
        let p = desk.project("Spring launch");
        let other = desk.project("The office move");
        let vault = desk.project("Client books");
        let wall = CompartmentId::parse(&created(apply(&mut desk.store, desk.owner.clone(), &mut desk.n, Command::CompartmentCreate(CompartmentCreate { id: None, name: "Client".into(), sealed: true })))).unwrap();
        apply(&mut desk.store, desk.owner.clone(), &mut desk.n, Command::ProjectSetCompartment(ProjectSetCompartment { project: vault.clone(), compartment: Some(wall) }));
        let hive = desk.hive(&p);
        let theirs = desk.hive(&other);
        let worker = desk.worker(&p, &hive);
        let question = serde_json::from_value::<NewPart>(serde_json::json!({ "kind": "text", "question": "Matte or gloss?" })).unwrap().spec;
        desk.store
            .in_test_ctx(Actor::Thread { thread: worker.clone() }, |ctx| {
                let ask = raised(super::raise(ctx, &ask_of(&worker, None, question.clone()))?);
                assert_eq!(ask.project.as_ref(), Some(&p));
                assert!(super::project_hive_sees(ctx, &ask, &hive)?, "its project's Hive sees it");
                assert!(!super::project_hive_sees(ctx, &ask, &worker)?, "a worker is no Hive");
                assert!(!super::project_hive_sees(ctx, &ask, &theirs)?, "another project's Hive");

                // Fails closed: no asking thread, or one that is gone.
                let mut orphan = ask.clone();
                orphan.thread = None;
                assert!(!super::project_hive_sees(ctx, &orphan, &hive)?);
                orphan.thread = Some(ThreadId::parse("thr_01JD0000000000000000000000").unwrap());
                assert!(!super::project_hive_sees(ctx, &orphan, &hive)?);

                // The asker behind a sealed wall: its old project's Hive
                // no longer sees its work, and so never writes its ask.
                let mut moved: Thread = ctx.need(worker.as_str())?;
                moved.project = Some(vault.clone());
                ctx.put(&mut moved)?;
                assert!(!super::project_hive_sees(ctx, &ask, &hive)?, "across the sealed wall");
                Ok(())
            })
            .unwrap();
    }
}

#[cfg(test)]
mod role_change_summary_tests {
    //! What a role's change asked of a member says once he edits it: its
    //! cold-boundary compaction mark too (Token Efficiency Fix 3, M8).

    use pill_proto::ask::{ChangeOf, PartSpec};
    use pill_proto::command::{Command, RoleCreate, RoleUpdate};
    use serde_json::json;

    use super::edited_summary;

    fn said(command: Command) -> String {
        let spec = PartSpec::Change { of: Some(ChangeOf::Setting { command: Box::new(command) }), before: String::new(), after: String::new() };
        edited_summary(&spec).expect("a role's change is summed up")
    }

    #[test]
    fn a_roles_cold_compaction_mark_is_in_its_summary() {
        let create: RoleCreate = serde_json::from_value(json!({ "scope": { "kind": "workspace" }, "name": "Worker", "auto_compact_cold_over": 60_000 })).unwrap();
        assert_eq!(said(Command::RoleCreate(create)), "role \u{201c}Worker\u{201d}, no model named, compact when idle over 60000 tokens");
        let role = "rol_01JD0000000000000000000001";
        let set: RoleUpdate = serde_json::from_value(json!({ "role": role, "auto_compact_cold_over": 80_000 })).unwrap();
        assert!(said(Command::RoleUpdate(set)).ends_with("compact when idle over 80000 tokens"));
        let cleared: RoleUpdate = serde_json::from_value(json!({ "role": role, "clear": ["auto_compact_cold_over"] })).unwrap();
        assert!(said(Command::RoleUpdate(cleared)).ends_with("never compact when idle"));
        let rotates: RoleUpdate = serde_json::from_value(json!({ "role": role, "auto_rotate_over": 150_000 })).unwrap();
        assert!(said(Command::RoleUpdate(rotates)).ends_with("fresh session when idle over 150000 tokens"));
        let never: RoleUpdate = serde_json::from_value(json!({ "role": role, "clear": ["auto_rotate_over"] })).unwrap();
        assert!(said(Command::RoleUpdate(never)).ends_with("no fresh session by context"));
    }

    /// A role's source is said as the change names it, with its model and
    /// its harness, and that it names none where they are and it is not; a
    /// change to neither says nothing of it.
    #[test]
    fn a_roles_source_is_in_its_summary() {
        let role = "rol_01JD0000000000000000000001";
        let update = |args: serde_json::Value| {
            let mut args = args;
            args["role"] = json!(role);
            said(Command::RoleUpdate(serde_json::from_value(args).unwrap()))
        };
        assert_eq!(update(json!({ "source": "api:Moon" })), "the role, source \u{201c}api:Moon\u{201d}");
        assert_eq!(update(json!({ "model": "kimi-k3", "harness": "pi", "source": "api:Moon" })), "the role, on kimi-k3 (pi), source \u{201c}api:Moon\u{201d}");
        assert_eq!(update(json!({ "model": "qwen-4", "harness": "pi" })), "the role, on qwen-4 (pi), no source named");
        assert_eq!(update(json!({ "model": "careful", "harness": "codex" })), "the role, on careful (codex)");
        assert_eq!(update(json!({ "clear": ["source"] })), "the role, no source");
        assert_eq!(update(json!({ "model": "qwen-4", "clear": ["source"] })), "the role, on qwen-4, no source");
        assert_eq!(update(json!({ "clear": ["model", "harness"] })), "the role, no model, no source");
        assert_eq!(update(json!({ "at_once": 2 })), "the role, 2 at once");
        let create = |args: serde_json::Value| {
            let mut args = args;
            (args["scope"], args["name"]) = (json!({ "kind": "workspace" }), json!("Worker"));
            said(Command::RoleCreate(serde_json::from_value(args).unwrap()))
        };
        assert_eq!(create(json!({ "model": "kimi-k3", "harness": "pi", "source": "pill_router" })), "role \u{201c}Worker\u{201d}, on kimi-k3 (pi), source \u{201c}pill_router\u{201d}");
        assert_eq!(create(json!({ "model": "qwen-4", "harness": "pi" })), "role \u{201c}Worker\u{201d}, on qwen-4 (pi), no source named");
    }
}

#[cfg(test)]
mod command_line_tests {
    use super::command_line;

    /// A job's command in a line a thread is told: a link's key is cut
    /// before the line is, so no part of one is left at its end.
    #[test]
    fn a_links_key_is_cut_before_the_line_is() {
        assert_eq!(command_line("curl 'https://h/?_token=abc123&x=1'"), "curl 'https://h/?_token=[redacted]&x=1'");
        let hub = "abcdefghijklmnopqrstuvwxyz234567";
        assert_eq!(command_line(&format!("curl https://relay.example/d/{hub}/Q2FyZHNBcmVQdWJsaWNMaW5r/a.ipa\nls")), format!("curl https://relay.example/d/{hub}/[redacted]/a.ipa\u{2026}"));
        let line = command_line(&format!("{} https://h/?_token=s3cr3ts3cr3ts3cr3t", "x".repeat(75)));
        assert!(!line.contains("s3c") && line.ends_with('\u{2026}'), "{line}");
        assert_eq!(command_line("make `all`"), "make 'all'");
    }
}

#[cfg(test)]
mod not_cancelled_words_tests {
    use super::not_cancelled_words;

    /// How much was asked for and for whom, in the currency's own decimals;
    /// with any of it missing, the ask's title in its place. Either way one
    /// line, and only words.
    #[test]
    fn it_says_what_was_asked_for_else_the_asks_title() {
        let said = |what: &str| format!("Payment not cancelled in Link\n\n{what}. You denied it, but Link approved a payment. Check the amount in Link.");
        let title = " Pay\r\n*now* ";
        assert_eq!(not_cancelled_words(false, title, Some(14_000), "usd", "Corner Catering", None), said("140.00 USD requested for Corner Catering"));
        assert_eq!(not_cancelled_words(false, title, Some(5_000), " JPY ", " Corner\n\n# Catering ", None), said("5000 JPY requested for Corner \\# Catering"));
        for (amount, currency, vendor) in [(None, "USD", "Shop"), (Some(0), "USD", "Shop"), (Some(14_000), "", "Shop"), (Some(14_000), "US dollars", "Shop"), (Some(14_000), "USD", " \n ")] {
            assert_eq!(not_cancelled_words(false, title, amount, currency, vendor, None), said("Pay \\*now\\*"), "{amount:?} {currency:?} {vendor:?}");
        }
        for (unconfirmed, title) in [(true, "Cancellation not confirmed in Link"), (false, "Payment not cancelled in Link")] {
            let said = format!("{title}\n\n140.00 USD requested for Corner Catering. You denied it, but Link approved 150.00 USD. Check the payment in Link.");
            assert_eq!(not_cancelled_words(unconfirmed, "Pay", Some(14_000), "usd", "Corner Catering", Some("150.00 USD")), said);
        }
    }
}

#[cfg(test)]
mod change_said_tests {
    use super::{change_said, PART_SAID_MOST};

    /// Which change of a bundle it is, and what it asks, are both said however
    /// long the other words are, in no more than a part's line.
    #[test]
    fn which_change_it_is_and_what_it_asks_are_never_cut_away() {
        assert_eq!(change_said("", "Text: a", "Text: b"), "Text: a \u{2192} Text: b");
        assert_eq!(change_said("Change a rule", "a", "b"), "Change a rule: a \u{2192} b");
        let long = "Cite every source. ".repeat(20);
        for which in ["", "Change a rule in Launch", long.as_str()] {
            let said = change_said(which, &long, "Text: Cite none");
            assert!(said.chars().count() <= PART_SAID_MOST && said.ends_with(" \u{2192} Text: Cite none"), "{said}");
            assert!(said.starts_with(which.get(..20).unwrap_or(which)), "{said}");
            let said = change_said(which, &long, &long);
            assert!(said.chars().count() <= PART_SAID_MOST && said.contains(" \u{2192} Cite every source."), "{said}");
        }
    }
}
