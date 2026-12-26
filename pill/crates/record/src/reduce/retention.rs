//! `hub.retention_purge`: what the record keeps of a retention-bound
//! integration's data goes, in one transaction (`architecture/integrations/
//! retention-enforcement` §3.3). The rows a thread wrote after calling it
//! are found by their provenance (`crate::provenance`), never by reading
//! any other row:
//!
//! - a wiki page goes back to its newest revision without those words, or
//!   is tombstoned and archived; every revision that had them says only
//!   that they were removed (`wiki::retention_purge`);
//! - a board message (a task's with its result, reason and hold) is
//!   tombstoned in place, its replies kept;
//! - a board schedule loses its words and, live, is cancelled;
//! - a decision is retracted with its words scrubbed;
//! - an ask loses its words (title, brief, parts and answers, attachments,
//!   notes), keeping its ids so it still reads as an ask; open, it is
//!   withdrawn ([`scrub_ask`]);
//! - an item loses its words (title, brief, notes, reasons, a manual
//!   proof's), its place in the plan and what it waits on kept
//!   ([`scrub_item`]);
//! - a page's versions that hold those words say only that they were
//!   removed ([`REDACTED_PAGE_BLOB`]), its title too when its first does or
//!   none is left; what the hub kept of them goes with them (the hub's
//!   own, [`page_blobs_due`]), and every note on them loses its anchor;
//! - a page's note loses its words;
//! - a pinned wiki page or a project's rules taken back or archived is
//!   told to the owner in their Inbox (`retention-revert:`), with no word
//!   of the data;
//! - a shared assistant note is settled with its words scrubbed and
//!   tombstoned in place;
//! - a prompt snippet is removed with its words scrubbed;
//! - the Assistant's memory of the threads named, each from when it first
//!   called the integration (at or before `before`), is deleted, its
//!   search with it.
//!
//! Fail closed: a row a provenance line names is purged even when its own
//! JSON no longer says so.
//!
//! Each leaves every search and Memory as its own write does. The event
//! says counts alone: nothing of the data.

use pill_proto::*;
use rusqlite::types::Value as Sql;
use serde_json::json;

use crate::ctx::{self, invalid, Ctx, R};
use crate::provenance::{self, Scope};

/// The sources a write carries, checked: each naming an integration,
/// merged one per integration and profile (past [`RETENTION_SOURCES_MOST`],
/// an integration's profiles fold into one: none is dropped,
/// [`merge_retention_sources`]).
pub(crate) fn sources(given: &[RetentionSource]) -> R<Vec<RetentionSource>> {
    for source in given {
        let id = source.integration_id.trim();
        if id.is_empty() || id.len() > INTEGRATION_ID_MOST || id != source.integration_id {
            return invalid("a retention source names an integration by its id");
        }
    }
    Ok(merge_retention_sources(&[], given))
}

/// The Assistant's memory a purge takes, as SQL: each thread named, from
/// when it first called the integration, at or before `before` when set.
/// Read through `idx_amem_thread_at`.
const MEMORY_SCOPE: &str = "id IN (SELECT m.id FROM json_each(?1) AS j JOIN assistant_memory AS m \
     ON m.thread_id = json_extract(j.value, '$.thread') AND m.at >= json_extract(j.value, '$.first_at') \
     AND (json_extract(j.value, '$.last_at') IS NULL OR m.at <= json_extract(j.value, '$.last_at')) AND (?2 IS NULL OR m.at <= ?2))";

/// Whether the record holds anything a purge of this scope would change:
/// read alone, so an hourly sweep with nothing due writes nothing.
pub(crate) fn due(conn: &rusqlite::Connection, a: &RetentionPurge) -> R<bool> {
    let profile = a.profile_id.as_ref().map(|p| p.to_string());
    let scope = Scope { integration_id: &a.integration_id, profile_id: profile.as_deref(), before: a.before };
    if provenance::any_in(conn, &scope)? {
        return Ok(true);
    }
    if a.threads.is_empty() {
        return Ok(false);
    }
    let threads = serde_json::to_string(&a.threads)?;
    let held: i64 = conn.query_row(&format!("SELECT EXISTS (SELECT 1 FROM assistant_memory WHERE {MEMORY_SCOPE})"), rusqlite::params![threads, a.before], |row| row.get(0))?;
    Ok(held != 0)
}

pub(crate) fn purge(ctx: &mut Ctx, a: &RetentionPurge) -> R<Output> {
    if a.integration_id.trim().is_empty() || a.integration_id.len() > INTEGRATION_ID_MOST {
        return invalid("name the integration whose data goes");
    }
    if !due(ctx.conn, a)? {
        return Ok(Output::Skipped { reason: "nothing the record keeps is due to go".into() });
    }
    let profile = a.profile_id.as_ref().map(|p| p.to_string());
    let scope = Scope { integration_id: &a.integration_id, profile_id: profile.as_deref(), before: a.before };
    let takes = |source: &RetentionSource| scope.takes(source);
    let (mut pages, mut revisions, mut posts, mut decisions, mut schedules) = (0usize, 0usize, 0usize, 0usize, 0usize);
    let (mut asks, mut items, mut deliverable_pages, mut page_notes, mut holds) = (0usize, 0usize, 0usize, 0usize, 0usize);
    let mut reverted = Vec::new();
    let (mut assistant_notes, mut snippets) = (0usize, 0usize);
    // Fail closed: every row a provenance line of this scope names is
    // purged, whatever its own JSON says of its tags.
    let rows = provenance::rows_in(ctx.conn, &scope)?;
    let indexed_revisions: std::collections::BTreeSet<String> = rows.iter().filter(|(kind, _)| *kind == RowKind::WikiRevision).map(|(_, id)| id.clone()).collect();
    let indexed_pages: std::collections::BTreeSet<String> = rows.iter().filter(|(kind, _)| *kind == RowKind::WikiPage).map(|(_, id)| id.clone()).collect();
    // A page's own line and its revisions' lines name one page: it is
    // purged once, its history with it.
    let mut seen_pages = std::collections::BTreeSet::new();
    for (kind, id) in rows {
        match kind {
            RowKind::WikiPage | RowKind::WikiRevision => {
                let page_id = match kind {
                    RowKind::WikiPage => id.clone(),
                    _ => match ctx.get::<WikiRevision>(&id)? {
                        Some(revision) => revision.page.to_string(),
                        None => continue,
                    },
                };
                if !seen_pages.insert(page_id.clone()) {
                    continue;
                }
                let Some(mut page) = ctx.get::<WikiPage>(&page_id)? else { continue };
                let page_indexed = indexed_pages.contains(&page_id);
                let done = super::wiki::retention_purge(ctx, &mut page, &takes, page_indexed, &indexed_revisions)?;
                pages += done.pages;
                revisions += done.revisions;
                reverted.extend(done.reverted);
            }
            RowKind::Ask => {
                let Some(mut ask) = ctx.get::<Ask>(&id)? else { continue };
                ask.retention_sources.retain(|s| !takes(s));
                scrub_ask(&mut ask);
                if ask.state == AskState::Open {
                    // Asked of nobody any more: withdrawn as the record's
                    // own doing, what waits on its answer let go.
                    crate::hub::withdraw_ask(ctx, &mut ask, RETENTION_REMOVED_LINE, None)?;
                } else {
                    ctx.put(&mut ask)?;
                }
                // Its words leave Memory's curated tier whole: no alias kept.
                crate::curated::on_remove(ctx.conn, RowKind::Ask, &id)?;
                scrub_events(ctx.conn, RowKind::Ask, &id, ASK_EVENT_WORDS)?;
                asks += 1;
            }
            RowKind::Item => {
                let Some(mut item) = ctx.get::<Item>(&id)? else { continue };
                item.retention_sources.retain(|s| !takes(s));
                scrub_item(&mut item);
                ctx.put_item(&mut item)?;
                scrub_events(ctx.conn, RowKind::Item, &id, ITEM_EVENT_WORDS)?;
                items += 1;
            }
            RowKind::Page => {
                let Some(mut page) = ctx.get::<Page>(&id)? else { continue };
                let tainted = page_tainted(&page, &takes);
                page_notes += purge_page(ctx, &mut page, &tainted, &takes)?;
                deliverable_pages += 1;
            }
            RowKind::Note => {
                let Some(mut note) = ctx.get::<Note>(&id)? else { continue };
                note.retention_sources.retain(|s| !takes(s));
                note.body = REDACTED_RECORD_TEXT.to_owned();
                note.anchor.clear();
                if let Some(addressed) = &mut note.addressed {
                    addressed.how = RETENTION_REMOVED_LINE.to_owned();
                }
                ctx.put(&mut note)?;
                scrub_events(ctx.conn, RowKind::Note, &id, &["$.how", "$.body", "$.anchor"])?;
                page_notes += 1;
            }
            RowKind::Hold => {
                // Its reason goes; what it parks, and whether it still
                // does, stays.
                let Some(mut hold) = ctx.get::<Hold>(&id)? else { continue };
                hold.retention_sources.retain(|s| !takes(s));
                hold.reason = RETENTION_REMOVED_LINE.to_owned();
                ctx.put(&mut hold)?;
                scrub_events(ctx.conn, RowKind::Hold, &id, &["$.reason"])?;
                holds += 1;
            }
            RowKind::BoardPost => {
                let Some(mut post) = ctx.get::<BoardPost>(&id)? else { continue };
                post.retention_sources.retain(|s| !takes(s));
                if post.deleted {
                    // Its words are gone already: its task's too, and its tags.
                    if let Some(task) = &mut post.task {
                        task.result = None;
                        task.reason = Some(RETENTION_REMOVED_LINE.to_owned());
                        task.blocked = None;
                    }
                    ctx.put(&mut post)?;
                } else {
                    super::board::tombstone(ctx, &mut post, RETENTION_REMOVED_LINE)?;
                    post.body = REDACTED_RECORD_TEXT.to_owned();
                    ctx.put(&mut post)?;
                }
                posts += 1;
            }
            RowKind::BoardSchedule => {
                let Some(mut schedule) = ctx.get::<BoardSchedule>(&id)? else { continue };
                // What it would send goes, and it sends nothing more.
                schedule.retention_sources.retain(|s| !takes(s));
                schedule.body = REDACTED_RECORD_TEXT.to_owned();
                schedule.labels.clear();
                schedule.data = None;
                let was = schedule.state;
                if was == ScheduleState::Live {
                    schedule.state = ScheduleState::Canceled;
                }
                ctx.put(&mut schedule)?;
                if was == ScheduleState::Live {
                    ctx.emit(EventKind::BoardScheduleEnded, ctx::row_ref(&schedule), json!({ "project": schedule.project, "state": schedule.state }));
                }
                schedules += 1;
            }
            RowKind::Decision => {
                let Some(mut decision) = ctx.get::<DecisionRow>(&id)? else { continue };
                decision.retention_sources.retain(|s| !takes(s));
                decision.title = RETENTION_REMOVED_LINE.to_owned();
                decision.statement = RETENTION_REMOVED_LINE.to_owned();
                decision.rationale = None;
                let was = decision.status;
                decision.status = DecisionStatus::Retracted;
                decision.updated_at = ctx.now;
                ctx.put(&mut decision)?;
                if was != DecisionStatus::Retracted {
                    ctx.emit(
                        EventKind::DecisionRetracted,
                        ctx::row_ref(&decision),
                        json!({ "decision": decision.id, "project": decision.project, "by": ctx.actor, "why": RETENTION_REMOVED_LINE }),
                    );
                }
                decisions += 1;
            }
            RowKind::AssistantNote if super::assistant_note::retention_purge(ctx, &id, &takes)? => assistant_notes += 1,
            RowKind::Snippet if super::snippet::retention_purge(ctx, &id)? => snippets += 1,
            _ => {}
        }
    }
    provenance::forget(ctx.conn, &scope)?;
    let memory = forget_memory(ctx, &a.threads, a.before)?;
    for page in &reverted {
        tell_owner_of_revert(ctx, page, a)?;
    }
    ctx.emit(
        EventKind::RetentionPurged,
        RowRef::new(RowKind::Workspace, WORKSPACE_KEY),
        json!({
            "integration_id": a.integration_id,
            "profile_id": a.profile_id,
            "before": a.before,
            "wiki_pages": pages,
            "wiki_revisions": revisions,
            "board_posts": posts,
            "board_schedules": schedules,
            "decisions": decisions,
            "asks": asks,
            "items": items,
            "pages": deliverable_pages,
            "page_notes": page_notes,
            "assistant_notes": assistant_notes,
            "holds": holds,
            "snippets": snippets,
            "memory": memory,
        }),
    );
    Ok(Output::Done)
}

/// The Assistant's memory of `threads`, each from when it first called the
/// integration (at or before `before`): gone, its search with it. What it
/// kept of a thread before then stays. How many lines.
fn forget_memory(ctx: &mut Ctx, threads: &[RetentionThread], before: Option<Millis>) -> R<usize> {
    if threads.is_empty() {
        return Ok(0);
    }
    let threads = Sql::Text(serde_json::to_string(threads)?);
    let before = before.map(Sql::Integer).unwrap_or(Sql::Null);
    ctx.conn
        .prepare_cached(&format!("DELETE FROM assistant_memory_fts WHERE rowid IN (SELECT id FROM assistant_memory WHERE {MEMORY_SCOPE})"))?
        .execute(rusqlite::params![threads, before])?;
    Ok(ctx.conn.prepare_cached(&format!("DELETE FROM assistant_memory WHERE {MEMORY_SCOPE}"))?.execute(rusqlite::params![threads, before])?)
}

/// The sources a thread's write to asks carried (the hub's stamp): each
/// ask it wrote says so too, merged with what it said before. Nothing at
/// all when the write carried none.
pub(crate) fn tag_asks<'a>(ctx: &mut Ctx, asks: impl IntoIterator<Item = &'a AskId>, given: &[RetentionSource]) -> R<()> {
    if given.is_empty() {
        return Ok(());
    }
    let given = sources(given)?;
    for id in asks {
        let Some(mut ask) = ctx.get::<Ask>(id.as_str())? else { continue };
        let merged = merge_retention_sources(&ask.retention_sources, &given);
        if merged != ask.retention_sources {
            ask.retention_sources = merged;
            ctx.put(&mut ask)?;
        }
    }
    Ok(())
}

/// Whether words were written: a note, a reason, anything but blanks.
pub(crate) fn worded(text: &str) -> bool {
    !text.trim().is_empty()
}

/// [`worded`], of a note that may be left out.
pub(crate) fn worded_opt(text: Option<&str>) -> bool {
    text.is_some_and(worded)
}

/// Whether an answer wrote words onto its ask: words for an answer, a
/// note, or files or references noted with it. A yes, a no, a pick of
/// what was offered carries none.
pub(crate) fn answer_worded(value: &AnswerValue, note: &str, noted: bool) -> bool {
    worded(note)
        || noted
        || match value {
            AnswerValue::Text { text } => worded(text),
            AnswerValue::Files { files, stored } => !files.is_empty() || !stored.is_empty(),
            _ => false,
        }
}

/// [`tag_asks`], only when the write put words on them (`worded`) and was
/// not skipped (it wrote nothing).
pub(crate) fn tag_asks_if<'a>(ctx: &mut Ctx, out: &Output, worded: bool, asks: impl IntoIterator<Item = &'a AskId>, given: &[RetentionSource]) -> R<()> {
    if !worded || matches!(out, Output::Skipped { .. }) {
        return Ok(());
    }
    tag_asks(ctx, asks, given)
}

/// [`tag_items`], only when the write put words on them (`worded`) and
/// was not skipped.
pub(crate) fn tag_items_if<'a>(ctx: &mut Ctx, out: &Output, worded: bool, items: impl IntoIterator<Item = &'a ItemId>, given: &[RetentionSource]) -> R<()> {
    if !worded || matches!(out, Output::Skipped { .. }) {
        return Ok(());
    }
    tag_items(ctx, items, given)
}

/// An `item.batch`'s tags: only a `hold` or a `close_stale` with a note
/// writes words onto its items (the held note, a manual proof's), and only
/// onto those it did; a dispatch, a reclaim, or a hold's reason (kept in
/// the project's ledger) writes none.
pub(crate) fn tag_batch(ctx: &mut Ctx, a: &pill_proto::command::ItemBatch, out: &Output) -> R<()> {
    use pill_proto::command::BatchAction;
    let noted = matches!(a.action, BatchAction::CloseStale | BatchAction::Hold) && worded_opt(a.note.as_deref());
    let Output::Batched { results, .. } = out else { return Ok(()) };
    if !noted {
        return Ok(());
    }
    let done: Vec<ItemId> = results.iter().filter(|r| r.ok).map(|r| r.item.clone()).collect();
    tag_items(ctx, &done, &a.retention_sources)
}

/// [`tag_asks`], for the items a write named.
pub(crate) fn tag_items<'a>(ctx: &mut Ctx, items: impl IntoIterator<Item = &'a ItemId>, given: &[RetentionSource]) -> R<()> {
    if given.is_empty() {
        return Ok(());
    }
    let given = sources(given)?;
    for id in items {
        let Some(mut item) = ctx.get::<Item>(id.as_str())? else { continue };
        let merged = merge_retention_sources(&item.retention_sources, &given);
        if merged != item.retention_sources {
            item.retention_sources = merged;
            ctx.put_item(&mut item)?;
        }
    }
    Ok(())
}

/// What of an ask's events may hold its words: a withdrawal's or a pass
/// on's note, an update's reason and summary, a reroute's why.
const ASK_EVENT_WORDS: &[&str] = &["$.note", "$.reason", "$.summary", "$.why", "$.title", "$.text"];
/// What of an item's events may hold its words.
const ITEM_EVENT_WORDS: &[&str] = &["$.title", "$.body", "$.note", "$.reason", "$.why", "$.text", "$.hold_note", "$.proof.what.note"];

/// The words at `keys` of every event of one row: each said only as
/// [`RETENTION_REMOVED_LINE`] (a list, as a list of that one line), its
/// shape and every other field kept.
fn scrub_events(conn: &rusqlite::Connection, kind: RowKind, row_id: &str, keys: &[&str]) -> R<()> {
    for key in keys {
        conn.prepare_cached("UPDATE events SET detail = json_replace(detail, ?3, ?4) WHERE row_kind = ?1 AND row_id = ?2 AND json_type(detail, ?3) = 'text'")?
            .execute(rusqlite::params![kind.as_str(), row_id, key, RETENTION_REMOVED_LINE])?;
        conn.prepare_cached("UPDATE events SET detail = json_replace(detail, ?3, json_array(?4)) WHERE row_kind = ?1 AND row_id = ?2 AND json_type(detail, ?3) = 'array'")?
            .execute(rusqlite::params![kind.as_str(), row_id, key, RETENTION_REMOVED_LINE])?;
    }
    Ok(())
}

/// An ask's words gone: its title, brief, attachments, blocks, notes and
/// updates, and each part's (what it asks, proposes and was answered).
/// Its ids, kinds, state and who asked whom stay, so it reads as an ask.
pub(crate) fn scrub_ask(ask: &mut Ask) {
    ask.title = RETENTION_REMOVED_LINE.to_owned();
    ask.attachments.clear();
    ask.brief = Brief { context: REDACTED_RECORD_TEXT.to_owned(), ..Brief::default() };
    ask.blocks.clear();
    for merged in &mut ask.merged {
        merged.context.clear();
    }
    if ask.combined.is_some() {
        ask.combined = Some(REDACTED_RECORD_TEXT.to_owned());
    }
    ask.channel_prompt = None;
    for update in &mut ask.updates {
        update.reason = RETENTION_REMOVED_LINE.to_owned();
        if !update.summary.is_empty() {
            update.summary = vec![RETENTION_REMOVED_LINE.to_owned()];
        }
    }
    if let Some(withdrawn) = &mut ask.withdrawn {
        if !withdrawn.note.is_empty() {
            withdrawn.note = RETENTION_REMOVED_LINE.to_owned();
        }
        withdrawn.note_files.clear();
        withdrawn.note_stored.clear();
        withdrawn.note_refs.clear();
    }
    let mut renamed = std::collections::HashMap::new();
    for part in &mut ask.parts {
        let options = scrub_part(part);
        renamed.insert(part.id.clone(), options);
    }
    for part in &mut ask.parts {
        if let Some(when) = &mut part.when {
            scrub_when(when, &renamed);
        }
    }
}

/// One line in place of words that were there; an empty field stays empty.
fn line(text: &mut String) {
    if !text.is_empty() {
        *text = RETENTION_REMOVED_LINE.to_owned();
    }
}

fn line_opt(text: &mut Option<String>) {
    if let Some(text) = text {
        line(text);
    }
}

/// What a change proposes, without its words: an outcome's title and
/// statement. A proposed command (a setting, a routine, a project's setup)
/// goes whole: no scrub of its arguments could say which are the data's,
/// and a yes to what is left must never run it.
fn scrub_change(of: &mut Option<ChangeOf>) {
    match of {
        None | Some(ChangeOf::Rule { .. } | ChangeOf::Role { .. } | ChangeOf::Memory { .. }) => {}
        Some(ChangeOf::Outcome { title, statement }) => {
            line(title);
            line(statement);
        }
        Some(ChangeOf::Routine { .. } | ChangeOf::Setting { .. } | ChangeOf::ProjectSetup { .. }) => *of = None,
    }
}

/// A part's words gone, every kind matched by name so a new field is
/// scrubbed or kept on purpose: what it asks, proposes and offers, and
/// what it was answered. Its kind, id, flags, amounts and ids stay; a
/// choice's options are renamed (`removed-1`...), the answer kept pointing
/// at the one it chose. The options it renamed, each from its old id to
/// its new, for what other parts' conditions name ([`scrub_when`]).
fn scrub_part(part: &mut Part) -> Vec<(String, String)> {
    let mut renamed: Vec<(String, String)> = Vec::new();
    match &mut part.spec {
        PartSpec::Choice { question, options, several: _ } => {
            line(question);
            for (i, option) in options.iter_mut().enumerate() {
                let new = format!("removed-{}", i + 1);
                renamed.push((std::mem::replace(&mut option.id, new.clone()), new));
                line(&mut option.label);
                line(&mut option.consequence);
                option.blocks.clear();
            }
        }
        PartSpec::Draft { recipient, text, quoted, then: _, messages } => {
            line(recipient);
            line(text);
            line(quoted);
            messages.iter_mut().for_each(line);
        }
        PartSpec::Approve { action, does, place, undo } => {
            line(action);
            line(does);
            line(place);
            line(undo);
        }
        PartSpec::SignOff { what, proofs } => {
            line(what);
            for proof in proofs {
                line(&mut proof.what);
                line(&mut proof.version);
            }
        }
        PartSpec::Text { question, multiline: _, initial, placeholder } => {
            line(question);
            line(initial);
            line(placeholder);
        }
        PartSpec::Spend {
            vendor,
            item,
            amount: _,
            currency: _,
            how_often,
            approval_url,
            spend_request_id: _,
            integration_id: _,
            profile: _,
            profile_id: _,
            payment_method: _,
            expires_at: _,
            approval_status: _,
            next_action,
            card: _,
        } => {
            line(vendor);
            line(item);
            line(how_often);
            *approval_url = None;
            *next_action = None;
        }
        PartSpec::Private { what } => line(what),
        // Its name, variable and field keys are where the hub keeps the
        // secret and how the asker reaches it: kept, so the secret it holds
        // is still found (and let go of) by them.
        PartSpec::Secret { name: _, what, service, setup_url, env: _, scope: _, secret_kind: _, label, fields } => {
            line(what);
            line(service);
            line(setup_url);
            line_opt(label);
            for field in fields.iter_mut() {
                line(&mut field.label);
            }
        }
        PartSpec::Pick { question, from, at_most: _ } => {
            line(question);
            from.iter_mut().for_each(line);
        }
        PartSpec::Change { of, before, after } => {
            scrub_change(of);
            line(before);
            line(after);
        }
        PartSpec::Connect { connection: _, account: _, integration_id: _, integration_profile: _ } => {}
        PartSpec::Page { page: _ } => {}
        PartSpec::File { question, accept: _, several: _ } => line(question),
        PartSpec::Model { question, suggested: _, why, allow_clear: _ } => {
            line(question);
            line(why);
        }
        PartSpec::ComputerUse { node: _, what, permissions: _ } => line(what),
        PartSpec::OutwardDraft {
            to,
            subject,
            body,
            channel: _,
            cc,
            from_label,
            integration_id: _,
            profile: _,
            profile_id: _,
            attachments,
            event_meta,
            outward_kind: _,
            outward_action_id: _,
        } => {
            to.iter_mut().for_each(line);
            line(subject);
            line(body);
            cc.iter_mut().for_each(line);
            line_opt(from_label);
            attachments.clear();
            for fact in event_meta.iter_mut() {
                line(&mut fact.label);
                line(&mut fact.value);
            }
        }
        PartSpec::PreflightApproval {
            action,
            target,
            undo,
            category: _,
            integration_id: _,
            profile: _,
            profile_id: _,
            facts,
            chips,
            deliverables,
            signers,
            line_items,
            totals: _,
            approve_label,
            decline_label,
            outward_kind: _,
            outward_action_id: _,
        } => {
            line(action);
            line(target);
            line(undo);
            for fact in facts.iter_mut() {
                line(&mut fact.label);
                line(&mut fact.value);
            }
            for chip in chips.iter_mut() {
                line(&mut chip.label);
                line_opt(&mut chip.value);
            }
            for item in deliverables.iter_mut() {
                line_opt(&mut item.title);
            }
            for signer in signers.iter_mut() {
                line(&mut signer.name);
                line_opt(&mut signer.email);
                line_opt(&mut signer.role);
                line_opt(&mut signer.status);
            }
            for item in line_items.iter_mut() {
                line(&mut item.description);
                line_opt(&mut item.account);
            }
            line_opt(approve_label);
            line_opt(decline_label);
        }
        PartSpec::SecretLease {
            vault_integration: _,
            item_name,
            target_host,
            ttl_secs: _,
            why,
            vault_profile_id: _,
            vault_profile: _,
            item_ref,
            target_integration: _,
            env: _,
            vault_state: _,
            vault_unlocked_until: _,
            lease_id: _,
            lease_expires_at: _,
            lease_status: _,
        } => {
            line(item_name);
            line(target_host);
            line(why);
            line_opt(item_ref);
        }
        PartSpec::VaultUnlock { secret, action: _, reason, target } => {
            line(secret);
            line(reason);
            line_opt(target);
        }
    }
    part.blocks.clear();
    // What it recommended named an option, a pick or words: none stays.
    part.recommended = None;
    if let Some(on) = &mut part.on {
        line_opt(&mut on.last_message);
    }
    if let Some(again) = &mut part.asked_again {
        again.changed = RETENTION_REMOVED_LINE.to_owned();
    }
    if let Some(answer) = &mut part.answer {
        if !answer.note.is_empty() {
            answer.note = REDACTED_RECORD_TEXT.to_owned();
        }
        answer.note_files.clear();
        answer.note_stored.clear();
        answer.note_refs.clear();
        line_opt(&mut answer.lapsed);
        line_opt(&mut answer.on.last_message);
        match &mut answer.value {
            AnswerValue::Text { text } => *text = REDACTED_RECORD_TEXT.to_owned(),
            AnswerValue::Chosen { options } => {
                for chosen in options.iter_mut() {
                    *chosen = renamed.iter().find(|(was, _)| was == chosen).map_or_else(|| RETENTION_REMOVED_LINE.to_owned(), |(_, now)| now.clone());
                }
            }
            AnswerValue::Files { files, stored } => {
                files.clear();
                stored.clear();
            }
            _ => {}
        }
    }
    renamed
}

/// The answers a condition may name that are no option's id: kept.
const ANSWER_WORDS: [&str; 4] = ["yes", "no", "always", "default"];

/// A part's condition after the parts it names were scrubbed: an option it
/// names is named by its new id ([`scrub_part`]); a value that is no
/// option's (words) goes, but the answers every part may give.
fn scrub_when(when: &mut When, renamed: &std::collections::HashMap<String, Vec<(String, String)>>) {
    let now = |part: &str, value: &str| renamed.get(part).and_then(|map| map.iter().find(|(was, _)| was == value)).map(|(_, now)| now.clone());
    let value = |part: &str, value: &mut String| {
        *value = match now(part, value) {
            Some(now) => now,
            None if ANSWER_WORDS.contains(&value.as_str()) => return,
            None => RETENTION_REMOVED_LINE.to_owned(),
        };
    };
    match when {
        When::Selected { part, option } => *option = now(part, option).unwrap_or_else(|| RETENTION_REMOVED_LINE.to_owned()),
        When::Equals { part, value: v } => value(part, v),
        When::AnyOf { part, values } => values.iter_mut().for_each(|v| value(part, v)),
        When::Answered { .. } | When::NonEmpty { .. } => {}
        When::All(all) | When::Any(all) => all.iter_mut().for_each(|w| scrub_when(w, renamed)),
        When::Not(not) => scrub_when(not, renamed),
    }
}

/// An item's words gone: its title and brief, why it was dropped, said
/// stuck, handed on or waits, a manual proof's note, an overlap's note.
/// Where it is, who holds it, its state, rank and what it waits on stay.
pub(crate) fn scrub_item(item: &mut Item) {
    item.title = RETENTION_REMOVED_LINE.to_owned();
    item.body = REDACTED_RECORD_TEXT.to_owned();
    if item.drop_note.is_some() {
        item.drop_note = Some(RETENTION_REMOVED_LINE.to_owned());
    }
    if let Some(stuck) = &mut item.stuck {
        stuck.reason = RETENTION_REMOVED_LINE.to_owned();
    }
    if let Some(Proof { what: ProofOf::Manual { note }, .. }) = &mut item.proof {
        *note = RETENTION_REMOVED_LINE.to_owned();
    }
    if item.held_note.is_some() {
        item.held_note = Some(RETENTION_REMOVED_LINE.to_owned());
    }
    for wait in &mut item.waits_on {
        if !wait.why.is_empty() {
            wait.why = RETENTION_REMOVED_LINE.to_owned();
        }
    }
    for overlap in &mut item.overlaps {
        if overlap.note.is_some() {
            overlap.note = Some(RETENTION_REMOVED_LINE.to_owned());
        }
    }
}

/// The versions of a page a purge takes: each tagged with a source it
/// takes; fail closed, every one when none is (the page's own provenance
/// named it, so some version held those words).
pub(crate) fn page_tainted(page: &Page, takes: &dyn Fn(&RetentionSource) -> bool) -> Vec<u32> {
    let tagged: Vec<u32> = page.versions.iter().filter(|v| v.retention_sources.iter().any(takes)).map(|v| v.number).collect();
    if tagged.is_empty() {
        page.versions.iter().map(|v| v.number).collect()
    } else {
        tagged
    }
}

/// A page's `tainted` versions say only that their words were removed
/// ([`REDACTED_PAGE_BLOB`]); its title too when its first did or none is
/// left clean. The notes on those versions lose their anchors (a quote of
/// the page). Its events name no title or blob of them. How many notes
/// changed.
fn purge_page(ctx: &mut Ctx, page: &mut Page, tainted: &[u32], takes: &dyn Fn(&RetentionSource) -> bool) -> R<usize> {
    let id = page.id.to_string();
    for version in page.versions.iter_mut().filter(|v| tainted.contains(&v.number)) {
        version.blob = REDACTED_PAGE_BLOB.to_owned();
        version.retention_sources.retain(|s| !takes(s));
    }
    // What its versions left still came from where it came from: a later
    // version this purge does not take (a sweep's cut-off before it) keeps
    // the page found by its provenance, at that version's own time.
    let kept: Vec<RetentionSource> = page.retention_sources.iter().filter(|s| !takes(s)).cloned().collect();
    let left: Vec<RetentionSource> = page.versions.iter().flat_map(|v| v.retention_sources.iter().cloned()).collect();
    page.retention_sources = merge_retention_sources(&kept, &left);
    let titled = tainted.contains(&1) || page.versions.iter().all(|v| tainted.contains(&v.number));
    if titled {
        page.title = RETENTION_REMOVED_LINE.to_owned();
    }
    ctx.put(page)?;
    if titled {
        ctx.conn
            .prepare_cached("UPDATE events SET detail = json_replace(detail, '$.title', ?1) WHERE row_kind = ?2 AND row_id = ?3 AND json_type(detail, '$.title') = 'text'")?
            .execute(rusqlite::params![RETENTION_REMOVED_LINE, RowKind::Page.as_str(), id])?;
    }
    for number in tainted {
        ctx.conn
            .prepare_cached("UPDATE events SET detail = json_replace(detail, '$.blob', ?1) WHERE row_kind = ?2 AND row_id = ?3 AND json_extract(detail, '$.version') = ?4 AND json_type(detail, '$.blob') = 'text'")?
            .execute(rusqlite::params![REDACTED_PAGE_BLOB, RowKind::Page.as_str(), id, number])?;
    }
    let mut notes = 0;
    for mut note in ctx.list::<Note>(crate::store::NOTES_OF_PAGE, &[Sql::Text(id.clone())])? {
        if tainted.contains(&note.version) && !note.anchor.is_empty() {
            note.anchor.clear();
            ctx.put(&mut note)?;
            notes += 1;
        }
    }
    Ok(notes)
}

/// The blobs of page versions a purge of `a` would take (each but the
/// redacted one): read before it runs, so the hub lets go of what it kept
/// of them once nothing names them ([`page_blobs_named`]).
pub(crate) fn page_blobs_due(conn: &rusqlite::Connection, a: &RetentionPurge) -> R<Vec<String>> {
    let profile = a.profile_id.as_ref().map(|p| p.to_string());
    let scope = Scope { integration_id: &a.integration_id, profile_id: profile.as_deref(), before: a.before };
    let takes = |source: &RetentionSource| scope.takes(source);
    let mut blobs = Vec::new();
    for (kind, id) in provenance::rows_in(conn, &scope)? {
        if kind != RowKind::Page {
            continue;
        }
        let Some(page) = ctx::get::<Page>(conn, &id)? else { continue };
        let tainted = page_tainted(&page, &takes);
        for version in page.versions.iter().filter(|v| tainted.contains(&v.number) && v.blob != REDACTED_PAGE_BLOB) {
            if !blobs.contains(&version.blob) {
                blobs.push(version.blob.clone());
            }
        }
    }
    Ok(blobs)
}

/// Which of `blobs` a page (any version) still names: those the hub keeps.
pub(crate) fn page_blobs_named(conn: &rusqlite::Connection, blobs: &[String]) -> R<std::collections::BTreeSet<String>> {
    let mut named = std::collections::BTreeSet::new();
    for blob in blobs {
        if !ctx::list::<Page>(conn, "instr(body, ?) > 0", &[Sql::Text(blob.clone())])?.iter().any(|page| page.versions.iter().any(|v| &v.blob == blob)) {
            continue;
        }
        named.insert(blob.clone());
    }
    Ok(named)
}

/// Every blob a page names (any version, a page gone too), and the
/// redacted one: read whole for the hub's sweep of what it keeps of pages.
pub(crate) fn page_blobs(conn: &rusqlite::Connection) -> R<std::collections::HashSet<String>> {
    let mut blobs = std::collections::HashSet::from([REDACTED_PAGE_BLOB.to_owned()]);
    let sql = format!("SELECT body FROM {}", crate::schema::table(RowKind::Page));
    let mut stmt = conn.prepare_cached(&sql)?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let body: String = row.get(0)?;
        let page: Page = serde_json::from_str(&body)?;
        blobs.extend(page.versions.into_iter().map(|v| v.blob));
    }
    Ok(blobs)
}

/// The asks a purge of `a` would take, as they are before it.
pub(crate) fn asks_due(conn: &rusqlite::Connection, a: &RetentionPurge) -> R<Vec<Ask>> {
    let profile = a.profile_id.as_ref().map(|p| p.to_string());
    let scope = Scope { integration_id: &a.integration_id, profile_id: profile.as_deref(), before: a.before };
    let mut asks = Vec::new();
    for (kind, id) in provenance::rows_in(conn, &scope)? {
        if kind != RowKind::Ask {
            continue;
        }
        if let Some(ask) = ctx::get::<Ask>(conn, &id)? {
            asks.push(ask);
        }
    }
    Ok(asks)
}

/// Which of `ids` any ask (one gone too) still names.
pub(crate) fn asks_naming(conn: &rusqlite::Connection, ids: &[String]) -> R<std::collections::BTreeSet<String>> {
    use rusqlite::OptionalExtension as _;
    let sql = format!("SELECT 1 FROM {} WHERE instr(body, ?1) > 0 LIMIT 1", crate::schema::table(RowKind::Ask));
    let mut named = std::collections::BTreeSet::new();
    for id in ids {
        if conn.prepare_cached(&sql)?.query_row([id], |_| Ok(())).optional()?.is_some() {
            named.insert(id.clone());
        }
    }
    Ok(named)
}

/// The owner is told, in their Inbox, that a pinned wiki page or a
/// project's rules went back to a clean version (or was archived) as an
/// integration's retention purge took its words: once each, no word of
/// the data said.
fn tell_owner_of_revert(ctx: &mut Ctx, page: &super::wiki::RevertedPage, a: &RetentionPurge) -> R<()> {
    let integration_id = a.integration_id.as_str();
    let name = a.integration_name.as_deref().map(str::trim).filter(|n| !n.is_empty()).unwrap_or(integration_id);
    let slug = &page.slug;
    // Its title is said only when it went back to a clean one: an
    // archived page's was the data's.
    let what = match (page.rules, &page.clean_title) {
        (true, _) => format!("The project's rules page (`{slug}`)"),
        (false, Some(title)) => format!("Pinned wiki doc \"{title}\" (`{slug}`)"),
        (false, None) => format!("Pinned wiki doc `{slug}`"),
    };
    let text = match page.reverted_to {
        Some(version) => format!(
            "{what} went back to version {version}: what was written in it since held data from {name}, which its retention policy says Pill may not keep. Read it again and write back anything that should stay."
        ),
        None => format!(
            "{what} was archived: every version of it held data from {name}, which its retention policy says Pill may not keep. Write it again if it should stay."
        ),
    };
    let key = format!("retention-revert:{}:{}:{}", page.page_id, page.version, integration_id);
    super::ask::post_notice(ctx, None, &text, Some(key), page.project.clone(), None)?;
    Ok(())
}

#[cfg(test)]
mod scrub_tests {
    use super::*;
    use serde_json::json;

    fn part(spec: serde_json::Value, answer: Option<serde_json::Value>) -> Part {
        let mut part = json!({ "id": "p1", "spec": spec });
        if let Some(answer) = answer {
            part["answer"] = answer;
        }
        serde_json::from_value(part).expect("a part")
    }

    fn clean(part: &Part) -> bool {
        !serde_json::to_string(part).unwrap().to_lowercase().contains("zephyrine")
    }

    /// Every kind keeps its kind: a model part's question and why, a
    /// choice's options (renamed, the answer kept on the one it chose), a
    /// pick's lose every word of the data; files handed with an answer go.
    #[test]
    fn a_parts_words_go_and_its_kind_stays() {
        let mut model = part(json!({ "kind": "model", "question": "zephyrine model?", "why": "zephyrine says so", "suggested": { "model": "m-1" } }), None);
        scrub_part(&mut model);
        assert!(matches!(&model.spec, PartSpec::Model { why, question, suggested: Some(_), .. } if why == RETENTION_REMOVED_LINE && question == RETENTION_REMOVED_LINE), "{model:?}");
        assert!(clean(&model));

        let mut choice = part(
            json!({ "kind": "choice", "question": "Which zephyrine?", "options": [
                { "id": "zephyrine-a", "label": "Zephyrine A", "consequence": "zephyrine goes" },
                { "id": "zephyrine-b", "label": "Zephyrine B", "consequence": "zephyrine stays" },
            ] }),
            Some(json!({ "value": { "kind": "chosen", "options": ["zephyrine-b"] }, "at": 1 })),
        );
        choice.recommended = Some("zephyrine-a".into());
        let renamed = scrub_part(&mut choice);
        assert_eq!(renamed, vec![("zephyrine-a".to_owned(), "removed-1".to_owned()), ("zephyrine-b".to_owned(), "removed-2".to_owned())]);
        let PartSpec::Choice { options, .. } = &choice.spec else { panic!("{choice:?}") };
        assert_eq!(options.iter().map(|o| o.id.as_str()).collect::<Vec<_>>(), ["removed-1", "removed-2"]);
        assert_eq!(choice.answer.as_ref().map(|a| &a.value), Some(&AnswerValue::Chosen { options: vec!["removed-2".into()] }), "still the one it chose");
        assert!(choice.recommended.is_none() && clean(&choice), "{choice:?}");

        let mut pick = part(json!({ "kind": "pick", "question": "zephyrine?", "from": ["zephyrine one", "zephyrine two"] }), Some(json!({ "value": { "kind": "chosen", "options": ["zephyrine two"] }, "at": 1 })));
        scrub_part(&mut pick);
        assert!(matches!(pick.spec, PartSpec::Pick { .. }) && clean(&pick), "{pick:?}");

        let mut file = part(json!({ "kind": "file", "question": "The zephyrine export?" }), Some(json!({ "value": { "kind": "files", "files": ["att_01ARZ3NDEKTSV4RRFFQ69G5FAV"] }, "at": 1 })));
        scrub_part(&mut file);
        assert_eq!(file.answer.as_ref().map(|a| &a.value), Some(&AnswerValue::Files { files: Vec::new(), stored: Vec::new() }));
        assert!(clean(&file));
        assert!(answer_worded(&AnswerValue::Files { files: vec!["att_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap()], stored: Vec::new() }, "", false), "files handed are words");
    }

    /// A secret part keeps where the hub keeps the secret (its name, its
    /// variable, its fields' keys) and the answer naming it; what it said
    /// of it (what, service, address, label, fields' labels) goes.
    #[test]
    fn a_secret_part_keeps_where_its_secret_is_and_loses_its_words() {
        let mut secret = part(
            json!({ "kind": "secret", "name": "ZEPHYRINE_KEY", "what": "zephyrine key", "service": "zephyrine.example", "setup_url": "https://zephyrine.example/keys", "env": "ZEPHYRINE_TOKEN", "label": "Zephyrine", "fields": [{ "key": "zephyrine_field", "label": "Zephyrine field" }] }),
            Some(json!({ "value": { "kind": "given", "kept": "my-secret" }, "at": 1 })),
        );
        scrub_part(&mut secret);
        let PartSpec::Secret { name, what, service, setup_url, env, label, fields, .. } = &secret.spec else { panic!("{secret:?}") };
        assert_eq!((name.as_str(), env.as_str(), fields[0].key.as_str()), ("ZEPHYRINE_KEY", "ZEPHYRINE_TOKEN", "zephyrine_field"), "where it is kept stays");
        for said in [what, service, setup_url, &fields[0].label] {
            assert_eq!(said, RETENTION_REMOVED_LINE);
        }
        assert_eq!(label.as_deref(), Some(RETENTION_REMOVED_LINE));
        assert!(matches!(&secret.answer.as_ref().unwrap().value, AnswerValue::Given { kept: Some(kept), .. } if kept == "my-secret"));
    }

    /// A proposed command (a setting, one whose arguments hold kinds too, a
    /// routine) goes whole: nothing of it is kept, and no yes runs it.
    #[test]
    fn a_proposed_command_goes_whole() {
        let write = Command::WikiWrite(WikiWrite { slug: "plan".into(), title: Some("Zephyrine plan".into()), body: "Zephyrine numbers".into(), ..WikiWrite::default() });
        let batch: Command = serde_json::from_value(json!({ "name": "item.batch", "args": { "action": "hold", "items": ["itm_01ARZ3NDEKTSV4RRFFQ69G5FAV"], "reason": "zephyrine", "recheck_condition": "zephyrine" } })).expect("a batch");
        let routine = json!({ "kind": "routine", "routine": { "name": "Zephyrine digest", "prompt": "Summarise zephyrine", "trigger": { "kind": "manual" } } });
        let mut changes = vec![json!({ "kind": "setting", "command": write }), json!({ "kind": "setting", "command": batch })];
        if serde_json::from_value::<ChangeOf>(routine.clone()).is_ok() {
            changes.push(routine);
        }
        for of in changes {
            let mut change = part(json!({ "kind": "change", "of": of, "before": "zephyrine before", "after": "zephyrine after" }), Some(json!({ "value": { "kind": "yes" }, "at": 1 })));
            scrub_part(&mut change);
            assert!(matches!(&change.spec, PartSpec::Change { of: None, .. }), "{change:?}");
            assert!(clean(&change), "{change:?}");
        }
    }

    /// A part's condition names the options it was asked on by their new
    /// ids; words it named go; the answers any part gives stay.
    #[test]
    fn a_parts_condition_follows_the_options_it_names() {
        let mut ask: Ask = serde_json::from_value(json!({
            "id": "ask_01ARZ3NDEKTSV4RRFFQ69G5FAV", "title": "Zephyrine", "state": "open",
            "raised": { "by": { "kind": "hub" }, "at": 1 },
            "parts": [
                { "id": "which", "spec": { "kind": "choice", "question": "Which?", "options": [{ "id": "zephyrine-a", "label": "A" }, { "id": "zephyrine-b", "label": "B" }] } },
                { "id": "words", "spec": { "kind": "text", "question": "Say?" } },
                { "id": "then", "spec": { "kind": "text", "question": "Then?" }, "when": { "all": [
                    { "selected": { "part": "which", "option": "zephyrine-a" } },
                    { "equals": { "part": "which", "value": "zephyrine-b" } },
                    { "equals": { "part": "words", "value": "zephyrine words" } },
                    { "any_of": { "part": "words", "values": ["yes", "zephyrine"] } },
                ] } },
            ],
            "rev": 1, "created_rev": 1,
        }))
        .expect("an ask");
        scrub_ask(&mut ask);
        let when = serde_json::to_value(ask.parts[2].when.as_ref().unwrap()).unwrap();
        assert_eq!(
            when,
            serde_json::to_value(When::All(vec![
                When::Selected { part: "which".into(), option: "removed-1".into() },
                When::Equals { part: "which".into(), value: "removed-2".into() },
                When::Equals { part: "words".into(), value: RETENTION_REMOVED_LINE.into() },
                When::AnyOf { part: "words".into(), values: vec!["yes".into(), RETENTION_REMOVED_LINE.into()] },
            ]))
            .unwrap()
        );
    }

    #[test]
    fn ni_p3_parts_lose_their_words_and_keep_their_structure() {
        let mut draft = part(
            json!({
                "kind": "outward_draft",
                "to": ["zephyrine@example.com"],
                "cc": ["cc-zephyrine@example.com"],
                "subject": "Zephyrine invoice",
                "body": "Hello Zephyrine",
                "from_label": "Zephyrine Ops",
                "integration_id": "gmail",
                "attachments": [{ "name": "zephyrine.pdf", "attachment": "att_01ARZ3NDEKTSV4RRFFQ69G5FAV" }],
                "event_meta": [{ "label": "Zephyrine room", "value": "Zephyrine Hall" }]
            }),
            None,
        );
        scrub_part(&mut draft);
        assert!(matches!(&draft.spec, PartSpec::OutwardDraft { attachments, integration_id, .. } if attachments.is_empty() && integration_id.as_deref() == Some("gmail")));
        assert!(clean(&draft), "{draft:?}");

        let mut preflight = part(
            json!({
                "kind": "preflight_approval",
                "action": "Send Zephyrine contract",
                "target": "Zephyrine LLC",
                "undo": "Void Zephyrine envelope",
                "category": "signature",
                "integration_id": "docusign",
                "facts": [{ "label": "Zephyrine ID", "value": "zephyrine-42" }],
                "chips": [{ "label": "Zephyrine ready", "value": "zephyrine-ok" }],
                "deliverables": [{ "deliverable": "del_01ARZ3NDEKTSV4RRFFQ69G5FAV", "title": "Zephyrine NDA" }],
                "signers": [{ "name": "Zephyrine CEO", "email": "ceo@zephyrine.example", "role": "Zephyrine", "order": 1, "status": "zephyrine-pending" }],
                "line_items": [{ "description": "Zephyrine retainer", "account": "Zephyrine AR", "amount": 5000 }],
                "totals": { "currency": "USD", "total": 5000 },
                "approve_label": "Send Zephyrine",
                "decline_label": "Skip Zephyrine"
            }),
            None,
        );
        scrub_part(&mut preflight);
        assert!(matches!(&preflight.spec, PartSpec::PreflightApproval { totals: Some(t), deliverables, .. } if t.total == Some(5000) && deliverables.len() == 1));
        assert!(clean(&preflight), "{preflight:?}");

        let mut lease = part(
            json!({
                "kind": "secret_lease",
                "vault_integration": "bitwarden",
                "item_name": "Zephyrine Prod Token",
                "target_host": "api.zephyrine.example",
                "ttl_secs": 300,
                "why": "Deploy Zephyrine",
                "item_ref": "vault/zephyrine/prod",
                "env": "API_TOKEN"
            }),
            None,
        );
        scrub_part(&mut lease);
        assert!(matches!(&lease.spec, PartSpec::SecretLease { vault_integration, ttl_secs: 300, env, .. } if vault_integration == "bitwarden" && env.as_deref() == Some("API_TOKEN")));
        assert!(clean(&lease), "{lease:?}");
    }
}
