//! Reducers: what each command does to the rows.
//!
//! A reducer checks its command against the rows as they are, changes them,
//! and appends events. It runs inside the store's transaction; if it stops,
//! nothing it did remains.

use pill_proto::*;
use rusqlite::types::Value as Sql;
use rusqlite::{params_from_iter, OptionalExtension};

use crate::ctx::{self, no, Ctx, Stored, R};
use crate::schema;

pub(crate) mod account;
mod attach;
pub(crate) mod job;
pub(crate) mod assistant;
pub(crate) mod auto_settle;
pub(crate) mod ask;
pub(crate) mod board;
pub(crate) mod cascade;
mod cards;
pub(crate) mod containment;
mod cua;
pub(crate) mod deliverable;
pub(crate) mod direct;
pub(crate) mod channel;
pub(crate) mod in_app;
pub(crate) mod check_ins;
mod dictation;
mod tts;
mod fleet;
pub(crate) mod folder_access;
mod git;
pub(crate) mod integrations;
mod integration_sessions;
pub(crate) mod item;
mod notifications;
mod outward;
pub(crate) mod sidebar_page;
pub(crate) mod vault;
pub(crate) mod decision;
pub(crate) mod assistant_note;
mod composer_draft;
mod memory;
mod native_ask_blocks;
pub(crate) mod page;
pub(crate) mod pairing;
pub(crate) mod places;
pub(crate) mod place_refs;
mod personal;
pub(crate) mod plain;
mod playbook;
mod project;
pub(crate) mod routine;
pub(crate) mod rule;
mod skills_mcp;
pub(crate) mod snippet;
pub(crate) mod reach;
pub(crate) mod remote;
pub(crate) mod registry;
pub(crate) mod retention;
pub(crate) mod rotation;
pub(crate) mod run;
mod scope;
pub(crate) mod setting;
pub(crate) mod setup;
pub(crate) mod spotlight;
pub(crate) mod storage;
pub(crate) mod swept;
pub(crate) mod sight;
pub(crate) mod targets;
pub(crate) mod wait;
pub(crate) mod why_told;
pub(crate) mod upkeep;
pub(crate) mod wiki;
#[cfg(test)]
mod unknown_wall_tests;

pub use project::PROJECT_SETUP_OPENING;

pub(crate) fn created<T: Stored>(row: &T) -> Output {
    Output::Created {
        row: ctx::row_ref(row),
    }
}

/// A rank after the last row of a kind that matches `cond`.
pub(crate) fn rank_at_end(ctx: &Ctx, kind: RowKind, cond: &str, params: &[Sql]) -> R<Rank> {
    // The last by rank, read from the end of an index where there is one.
    let sql = format!(
        "SELECT \"rank\" FROM {} WHERE gone = 0 AND ({cond}) ORDER BY \"rank\" DESC LIMIT 1",
        schema::table(kind)
    );
    let last: Option<String> = ctx
        .conn
        .prepare_cached(&sql)?
        .query_row(params_from_iter(params.iter()), |row| row.get(0))
        .optional()?;
    Ok(match last.and_then(|text| Rank::parse(&text).ok()) {
        Some(last) => Rank::after(&last),
        None => Rank::first(),
    })
}

/// What time does to accounts and sign-ins.
pub(crate) use run::peer_waits_over;

pub(crate) fn move_personal_channel(ctx: &mut Ctx) -> R<()> {
    channel::move_personal_channel(ctx)
}

pub(crate) fn move_threads_off_hub(ctx: &mut Ctx) -> R<()> {
    upkeep::move_threads_off_hub(ctx)
}

pub(crate) fn place_paired_nodes(ctx: &mut Ctx) -> R<()> {
    pairing::place_paired_nodes(ctx)
}

/// Time spends no saved reset here: one is spent only by a member, or by
/// the hub's planner on a fresh reading of the provider when the member
/// armed it, and the provider's next reading says what it cleared.
pub(crate) fn age_accounts(ctx: &mut Ctx) -> R<()> {
    account::age(ctx)
}

pub(crate) fn named(text: &str, what: &str) -> R<()> {
    if text.trim().is_empty() {
        return ctx::invalid(format!("{what} cannot be empty"));
    }
    Ok(())
}

pub(crate) fn run(ctx: &mut Ctx, command: &Command) -> R<Output> {
    // What would let another speak as the owner, or widens what may be
    // reached, is a paired device's to do, never the hub's local key's,
    // whichever way it came.
    direct::held_to_a_device(ctx, command)?;
    // A setting the hub finishes on the member's yes, sent again as him
    // (`setting-approved:<ask>:<part>`): done on the behalf of the routine's
    // run that asked for it or that the yes was given on (invariant 9),
    // and put back after it, done or refused. A job is settled where it
    // starts (`job::start`).
    if let Some(routine) = approved_setting_routine(ctx, command)? {
        let before = ctx.acting_for.replace(routine);
        let out = run_command(ctx, command);
        ctx.acting_for = before;
        return out;
    }
    run_command(ctx, command)
}

/// The routine whose run a setting the member's yes sends again is
/// ([`setting::member_approved_setting_routine`]): only for one the hub
/// finishes, sent as the member and on no run's behalf already.
fn approved_setting_routine(ctx: &Ctx, command: &Command) -> R<Option<RoutineId>> {
    if !matches!(ctx.actor, Actor::Member { .. }) || ctx.acting_for.is_some() || matches!(command, Command::JobStart(_)) || !pill_proto::hub_finishes(command) {
        return Ok(None);
    }
    match &ctx.cause {
        Cause::Command { id } if id.starts_with("setting-approved:") => setting::member_approved_setting_routine(ctx, id, command),
        _ => Ok(None),
    }
}

/// What a routine's run or a Sidebar Page may send at all, checked before
/// anything else of the command: `Some` is what a test run would have done.
fn sender_may(ctx: &Ctx, command: &Command) -> R<Option<Output>> {
    match &ctx.actor {
        // Invariant 9: what a routine's run may send. A test run changes
        // nothing.
        Actor::Routine { routine } => routine::may_act(ctx, routine, command),
        // What a Sidebar Page sends as itself ("via page"), checked as a
        // routine's run is: only its own few commands, within its own scope.
        Actor::Page { page, member } => sidebar_page::page_may(ctx, page, member, command).map(|()| None),
        _ => Ok(None),
    }
}

/// The thread a `thread.rewind` names, where the record would take it from
/// its caller: every check of the caller `apply` makes ahead of the
/// thread's own state, in its order and its words, with nothing written.
/// What the hub asks before it does anything of a rewind ahead of the
/// record ([`crate::SqliteStore::may_rewind`]). A thread that is not there
/// and one the caller may not see are refused alike.
pub(crate) fn may_rewind(ctx: &Ctx, command: &Command, thread: &ThreadId) -> R<Thread> {
    if let Actor::Thread { thread: caller } = &ctx.actor {
        assistant::contact_thread_guard(ctx.conn, caller, command.name())?;
    }
    setting::guard(ctx, command)?;
    sender_may(ctx, command)?;
    run::rewindable(ctx, thread)
}

fn run_command(ctx: &mut Ctx, command: &Command) -> R<Output> {
    use Command as C;
    if let Some(would) = sender_may(ctx, command)? {
        return Ok(would);
    }
    match command {
        C::WorkspaceRename(a) => setup::workspace_rename(ctx, a),
        C::WorkspaceNameAssistant(a) => setup::name_assistant(ctx, a),
        C::WorkspaceSetAssistantPicture(a) => setup::set_assistant_picture(ctx, a),
        C::WorkspaceSetTimezone(a) => setup::set_timezone(ctx, a),
        C::WorkspaceSetReadAloud(a) => setup::set_read_aloud(ctx, a),
        C::WorkspaceSetDefaultModel(a) => setup::set_default_model(ctx, a),
        C::WorkspaceSetAssistantModel(a) => setup::set_assistant_model(ctx, a),
        C::WorkspaceSetDraftsWindow(a) => personal::set_drafts_window(ctx, a),
        C::WorkspaceSetAutoSettle(a) => setup::set_auto_settle(ctx, a),
        C::WorkspaceSetIdleCompact(a) => setup::set_idle_compact(ctx, a),
        C::WorkspaceSetSessionRotation(a) => rotation::set_policy(ctx, a),
        C::DictationSetTranscription(a) => dictation::set_transcription(ctx, a),
        C::DictationSetCleanup(a) => dictation::set_cleanup(ctx, a),
        C::DictationVocabAdd(a) => dictation::vocab_add(ctx, a),
        C::DictationVocabRemove(a) => dictation::vocab_remove(ctx, a),
        C::DictationVocabImportCsv(a) => dictation::vocab_import_csv(ctx, a),
        C::DictationLocalModelDownload(a) => dictation::local_model_download(ctx, a),
        C::DictationLocalModelRemove(a) => dictation::local_model_remove(ctx, a),
        C::TtsSetConfig(a) => tts::set_config(ctx, a),
        C::TtsLocalModelDownload(a) => tts::local_model_download(ctx, a),
        C::TtsLocalModelRemove(a) => tts::local_model_remove(ctx, a),
        C::HubChannelReceived(a) => channel::received(ctx, a),
        C::AssistantContactApprove(a) => assistant::approve(ctx, a),
        C::AssistantContactSetTier(a) => assistant::set_tier(ctx, a),
        C::AssistantContactUpdate(a) => assistant::update(ctx, a),
        C::AssistantContactBlock(a) => assistant::block(ctx, a),
        C::AssistantContactAddOwnerLine(a) => assistant::add_owner_line(ctx, a),
        C::AssistantContactRemoveOwnerLine(a) => assistant::remove_owner_line(ctx, a),
        C::AssistantContactPreapprove(a) => assistant::preapprove(ctx, a),
        C::AssistantContactUpdatePreapproval(a) => assistant::update_preapproval(ctx, a),
        C::AssistantContactRevokePreapproval(a) => assistant::revoke_preapproval(ctx, a),
        C::AssistantRequestReplyOnce(a) => assistant::reply_once(ctx, a),
        C::AssistantRequestReveal(a) => assistant::reveal(ctx, a),
        C::HubAssistantRevealed(a) => assistant::revealed(ctx, a),
        C::HubAssistantAttached(a) => assistant::attached(ctx, a),
        C::HubAssistantFlush(_) => assistant::flush(ctx),
        C::AssistantRequestDismissMatch(a) => assistant::dismiss_match(ctx, a),
        C::AssistantPolicySetUnknown(a) => assistant::set_unknown(ctx, a),
        C::AssistantLineUpdate(a) => assistant::line_update(ctx, a),
        C::HubLineCounted(a) => assistant::line_counted(ctx, a),
        C::AssistantRoutineUpsert(a) => assistant::routine_upsert(ctx, a),
        C::AssistantRoutineToggle(a) => assistant::routine_toggle(ctx, a),
        C::AssistantA2aSend(a) => assistant::a2a_send(ctx, a),
        C::AssistantA2aReply(a) => assistant::a2a_reply(ctx, a),
        C::AssistantSubscriptionUpsert(a) => assistant::subscription_upsert(ctx, a),
        C::AssistantSubscriptionRemove(a) => assistant::subscription_remove(ctx, a),
        C::AssistantAuditUndo(a) => assistant::audit_undo(ctx, a),
        C::HubReplySent(a) => channel::reply_sent(ctx, a),
        C::ChannelSend(a) => channel::channel_send(ctx, a),
        C::ChannelReact(a) => channel::channel_react(ctx, a),
        C::ChannelInAppSend(a) => in_app::send(ctx, a),
        C::ChannelInAppReact(a) => in_app::react(ctx, a),
        C::ChannelLocationRequest(a) => channel::channel_location_request(ctx, a),
        C::ChannelEdit(a) => channel::channel_edit(ctx, a),
        C::ChannelUnsend(a) => channel::channel_unsend(ctx, a),
        C::ChannelPairStart(a) | C::ChannelPairFinish(a) => channel::channel_pair(ctx, a),
        C::ChannelPairCancel(a) => channel::channel_pair_cancel(ctx, a),
        C::ChannelCheck(a) => channel::channel_check(ctx, a),
        C::HubChannelSendFailed(a) => channel::send_failed(ctx, a),
        C::HubChannelDelivered(a) => channel::delivered(ctx, a),
        C::HubIntegrationAsk(a) => scope::integration_ask(ctx, a),
        C::ThreadIntegrationChoose(a) => scope::integration_choose(ctx, a),
        C::HubPluginBuiltIn(a) => channel::plugin_built_in(ctx, a),
        C::GitAccountAdd(a) => git::add(ctx, a),
        C::GitAccountUpdate(a) => git::update(ctx, a),
        C::GitAccountRemove(a) => git::remove(ctx, a),
        C::HubGitAccountChecked(a) => git::checked(ctx, a),
        C::PrLink(a) => git::link(ctx, a),
        C::PrUnlink(a) => git::unlink(ctx, a),
        C::HubPrChecked(a) => git::pr_checked(ctx, a),
        C::ProjectSetStuckIfSilent(a) => project::set_stuck_if_silent(ctx, a),
        C::ProjectSetHiveHeartbeat(a) => project::set_hive_heartbeat(ctx, a),
        C::ProjectSetCheckInLedger(a) => crate::check_in::set_ledger(ctx, a),
        C::HubCheckInScored(a) => crate::check_in::scored(ctx, a),
        C::ProjectSetCheckInPolicy(a) => crate::check_in_ops::set_policy(ctx, a),
        C::ItemSetScope(a) => crate::check_in_ops::set_scope(ctx, a),
        C::ItemBatch(a) => crate::check_in_ops::batch(ctx, a).and_then(|out| retention::tag_batch(ctx, a, &out).map(|()| out)),
        C::ItemDecideOverlap(a) => item::decide_overlap(ctx, a),
        C::HubSandboxJobFailed(a) => crate::check_in_ops::sandbox_job_failed(ctx, a),
        // A moved Git account's grants follow the repositories a project
        // binds, and who the Git screen lets use it.
        C::ProjectSetRepos(a) => project::set_repos(ctx, a).and_then(|out| integrations::git_reach_changed(ctx).map(|()| out)),
        C::AskCombine(a) => ask::combine(ctx, a).and_then(|out| retention::tag_asks_if(ctx, &out, retention::worded(&a.text), [&a.ask], &a.retention_sources).map(|()| out)),
        C::AskUpdate(a) => ask::update(ctx, a).and_then(|out| retention::tag_asks_if(ctx, &out, true, [&a.ask], &a.retention_sources).map(|()| out)),
        C::AskEdit(a) => ask::edit(ctx, a).and_then(|out| retention::tag_asks_if(ctx, &out, true, [&a.ask], &a.retention_sources).map(|()| out)),
        C::AskSplit(a) => ask::split(ctx, a),
        C::AskEscalate(a) => ask::escalate(ctx, a).and_then(|out| retention::tag_asks_if(ctx, &out, retention::worded(&a.note), [&a.ask], &a.retention_sources).map(|()| out)),
        C::WorkspaceSetDecisionModel(a) => setup::set_decision_model(ctx, a),
        C::ProviderAdd(a) => setup::provider_add(ctx, a),
        C::WorkspaceSetRulesBudget(a) => setup::set_rules_budget(ctx, a),
        C::WorkspaceSetAsksFirst(a) => setup::set_asks_first(ctx, a),
        C::MemberRename(a) => setup::member_rename(ctx, a),
        C::RoleCreate(a) => setup::role_create(ctx, a),
        C::RoleUpdate(a) => setup::role_update(ctx, a),
        C::RoleRemove(a) => setup::role_remove(ctx, a),
        C::ModelAdd(a) => setup::model_add(ctx, a),
        C::ModelUpdate(a) => setup::model_update(ctx, a),
        C::HubModelState(a) => setup::model_state(ctx, a),
        C::ModelRemove(a) => setup::model_remove(ctx, a),
        C::PlaceAdd(a) => setup::place_add(ctx, a),
        C::PlaceUpdate(a) => setup::place_update(ctx, a),
        C::PlaceRemove(a) => setup::place_remove(ctx, a),

        C::ProjectCreate(a) => project::create(ctx, a),
        C::ProjectPropose(a) => project::propose(ctx, a),
        C::ProjectRename(a) => project::rename(ctx, a),
        C::ProjectSetIcon(a) => project::set_icon(ctx, a),
        C::ProjectSetDescription(a) => project::set_description(ctx, a),
        C::PictureUpload(a) => project::picture_upload(ctx, a),
        C::AttachmentUpload(a) => attach::attachment_upload(ctx, a),
        C::ProjectRank(a) => project::rank(ctx, a),
        C::ProjectSetPlaces(a) => project::set_places(ctx, a),
        C::ProjectSetDiscussionTarget(a) => targets::project_set_discussion_target(ctx, a),
        C::ProjectSetRule(a) => project::set_rule(ctx, a),
        C::ProjectSetSent(a) => project::set_sent(ctx, a),
        C::ProjectSetFolderAccess(a) => folder_access::set_project(ctx, a),
        C::ProjectSetGates(a) => project::set_gates(ctx, a),
        C::ProjectSetMemory(a) => memory::set(ctx, a),
        C::ProjectSetMemoryFilters(a) => memory::set_filters(ctx, a),
        C::ProjectPause(a) => project::pause(ctx, a),
        C::ProjectResume(a) => project::resume(ctx, a),
        C::ProjectStop(a) => project::stop(ctx, a),
        C::ProjectStart(a) => project::start(ctx, a),
        // Archived, a project is reached by no Git account: the moved
        // grants there follow.
        C::ProjectArchive(a) => project::archive(ctx, a).and_then(|out| integrations::reach_changed_by(ctx, out)),
        C::OutcomePropose(a) => project::outcome_propose(ctx, a),
        C::OutcomeHandOver(a) => project::outcome_hand_over(ctx, a),
        C::PlaybookCreate(a) => playbook::create(ctx, a),
        C::PlaybookUpdate(a) => playbook::update(ctx, a),
        C::PlaybookRemove(a) => playbook::remove(ctx, a),
        C::PlaybookCopy(a) => playbook::copy(ctx, a),
        C::PlaybookFile(a) => playbook::file(ctx, a),
        C::OutcomeCreate(a) => project::outcome_create(ctx, a),
        C::OutcomeRename(a) => project::outcome_rename(ctx, a),
        C::OutcomeRank(a) => project::outcome_rank(ctx, a),
        C::OutcomeReorder(a) => project::outcome_reorder(ctx, a),
        C::OutcomeMove(a) => project::outcome_move(ctx, a),
        C::OutcomePark(a) => project::outcome_park(ctx, a),
        C::OutcomeResume(a) => project::outcome_resume(ctx, a),
        C::OutcomeState(a) => project::outcome_state(ctx, a),
        C::OutcomeClose(a) => project::outcome_close(ctx, a),

        C::ItemFile(a) => item::file(ctx, a),
        C::ItemClaim(a) => item::claim(ctx, a),
        C::ItemRenew(a) => item::renew(ctx, a),
        C::ItemRelease(a) => item::release(ctx, a),
        C::ItemHold(a) => item::hold(ctx, a).and_then(|out| retention::tag_items_if(ctx, &out, retention::worded_opt(a.note.as_deref()), [&a.item], &a.retention_sources).map(|()| out)),
        C::ItemWait(a) => item::wait(ctx, a),
        // An item's wait keeps its why on the item: tagged with it. A
        // routine's is no row a purge reads.
        C::WaitAdd(a) => wait::add(ctx, a).and_then(|out| match &a.waiter {
            pill_proto::command::Waiter::Item { item } => retention::tag_items_if(ctx, &out, retention::worded(&a.why), [item], &a.retention_sources).map(|()| out),
            pill_proto::command::Waiter::Routine { .. } => Ok(out),
        }),
        C::WaitRemove(a) => wait::remove(ctx, a),
        C::ItemStuck(a) => item::stuck(ctx, a).and_then(|out| retention::tag_items_if(ctx, &out, retention::worded(&a.reason), [&a.item], &a.retention_sources).map(|()| out)),
        C::ItemUpdate(a) => item::update(ctx, a).and_then(|out| {
            let worded = retention::worded_opt(a.title.as_deref()) || retention::worded_opt(a.body.as_deref());
            retention::tag_items_if(ctx, &out, worded, [&a.item], &a.retention_sources).map(|()| out)
        }),
        C::ItemRank(a) => item::rank(ctx, a),
        C::ItemPark(a) => item::park(ctx, a),
        C::ItemResume(a) => item::resume(ctx, a),
        C::ItemClose(a) => item::close(ctx, a).and_then(|out| {
            let worded = matches!(&a.proof, ProofOf::Manual { note } if retention::worded(note));
            retention::tag_items_if(ctx, &out, worded, [&a.item], &a.retention_sources).map(|()| out)
        }),
        C::ItemReopen(a) => item::reopen(ctx, a).and_then(|out| retention::tag_items_if(ctx, &out, retention::worded(&a.note), [&a.item], &a.retention_sources).map(|()| out)),
        C::ItemDrop(a) => item::drop(ctx, a).and_then(|out| retention::tag_items_if(ctx, &out, retention::worded(&a.note), [&a.item], &a.retention_sources).map(|()| out)),
        C::ItemMove(a) => item::move_(ctx, a),
        C::HoldSet(a) => item::hold_set(ctx, a),
        C::HoldRelease(a) => item::hold_release(ctx, a),
        C::ThingUpsert(a) => item::thing_upsert(ctx, a),
        C::ThingLink(a) => item::thing_link(ctx, a),
        C::ThingUnlink(a) => item::thing_unlink(ctx, a),
        C::ThingReport(a) => {
            // Refused for every actor before the thing is read: an event
            // only the hub fires is never reported.
            crate::hub::reject_reserved_event(a.event.as_deref())?;
            item::thing_report(ctx, a)
        }

        C::AskRaise(a) => ask::raise(ctx, a),
        C::AskAnswer(a) => ask::answer(ctx, a).and_then(|out| {
            let worded = retention::answer_worded(&a.value, &a.note, !a.note_files.is_empty() || !a.note_refs.is_empty() || !a.kept_files.is_empty());
            retention::tag_asks_if(ctx, &out, worded, [&a.ask], &a.retention_sources).map(|()| out)
        }),
        C::AskAnswerMany(a) => ask::answer_many(ctx, a).and_then(|out| {
            let worded = a.answers.iter().filter(|one| retention::answer_worded(&one.value, &one.note, !one.note_files.is_empty() || !one.note_refs.is_empty())).map(|one| &one.ask);
            retention::tag_asks_if(ctx, &out, true, worded, &a.retention_sources).map(|()| out)
        }),
        C::AskTakeBack(a) => ask::take_back(ctx, a),
        C::AskWithdraw(a) => ask::withdraw(ctx, a).and_then(|out| {
            let worded = retention::worded(&a.note) || !a.note_files.is_empty() || !a.note_refs.is_empty() || !a.kept_files.is_empty();
            retention::tag_asks_if(ctx, &out, worded, [&a.ask], &a.retention_sources).map(|()| out)
        }),
        C::HubAskSpendStatus(a) => ask::spend_status(ctx, a),
        C::HubAskSecretLeaseStatus(a) => ask::secret_lease_status(ctx, a),
        C::HubAskUnlockKind(a) => ask::unlock_kind(ctx, a),
        C::NoticePost(a) => ask::notice_post(ctx, a),
        C::NoticeDismiss(a) => ask::notice_dismiss(ctx, a),
        C::NoticeWithdraw(a) => ask::notice_withdraw(ctx, a),
        C::HubAnswerUsed(a) => ask::answer_used(ctx, a),

        C::RuleAdd(a) => rule::add(ctx, a),
        C::RuleEdit(a) => rule::edit(ctx, a),
        C::RuleRemove(a) => rule::remove(ctx, a),
        C::RuleMark(a) => rule::mark(ctx, a),
        C::RuleUsed(a) => rule::used(ctx, a),

        C::ThreadCreate(a) => run::thread_create(ctx, a),
        C::ThreadSend(a) => run::thread_send(ctx, a).and_then(|out| composer_draft::sent(ctx, a.draft.as_ref(), out)),
        C::ThreadRename(a) => run::thread_rename(ctx, a),
        C::ThreadLink(a) => run::thread_link(ctx, a),
        C::ThreadMove(a) => run::thread_move(ctx, a),
        C::ThreadPinPlace(a) => run::thread_pin_place(ctx, a),
        C::ThreadAllowPaths(a) => run::thread_allow_paths(ctx, a),
        C::ThreadPin(a) => run::thread_pin(ctx, a),
        C::ThreadSetAutoSettle(a) => run::thread_set_auto_settle(ctx, a),
        C::ThreadSetPromptCacheTtl(a) => run::thread_set_prompt_cache_ttl(ctx, a),
        C::ThreadReorder(a) => run::thread_reorder(ctx, a),
        C::ThreadSnooze(a) => run::thread_snooze(ctx, a),
        C::ThreadWaitHelpers(a) => run::thread_wait_helpers(ctx, a),
        C::ThreadQueuedEdit(a) => run::queued_edit(ctx, a),
        C::ThreadQueuedMove(a) => run::queued_move(ctx, a),
        C::ThreadQueuedCancel(a) => run::queued_cancel(ctx, a),
        C::ThreadQueuedClear(a) => run::queued_clear(ctx, a),
        C::ThreadArchive(a) => run::thread_archive(ctx, a),
        C::ThreadUnarchive(a) => run::thread_unarchive(ctx, a),
        C::ThreadsSettleIdle(a) => auto_settle::settle_idle(ctx, a),
        C::ThreadRemove(a) => run::thread_remove(ctx, a),
        C::ThreadSteer(a) => run::thread_steer(ctx, a).and_then(|out| composer_draft::sent(ctx, a.draft.as_ref(), out)),
        C::ThreadSendAttached(a) => attach::send_attached(ctx, a).and_then(|out| composer_draft::sent(ctx, a.draft.as_ref(), out)),
        C::JobStart(a) => job::start(ctx, a),
        C::JobStop(a) => job::stop(ctx, a),
        C::HubJobState(a) => job::state(ctx, a),
        C::HubJobObserved(a) => job::observed(ctx, a),
        C::HubSandboxDestroying(a) => job::sandbox_destroying(ctx, a),
        C::HubCancelPeer(a) => run::cancel_peer(ctx, a),
        C::HubCardAction(a) => run::card_action(ctx, a),
        C::HubPeerObserved(a) => crate::hub::peer_answer_observed(ctx, a),
        C::HubPeerReading(a) => crate::hub::peer_answer_reading(ctx, a),
        C::ThreadRegister(a) => registry::register(ctx, a),
        C::HubRegistryNudged(a) => registry::nudged(ctx, a),
        C::ThreadAskPeer(a) => run::thread_ask_peer(ctx, a),
        C::DiscussionCreate(a) => run::discussion_create(ctx, a),
        C::ThreadAnswerPeer(a) => run::thread_answer_peer(ctx, a),
        C::ThreadInterrupt(a) => run::thread_interrupt(ctx, a),
        C::ThreadRespond(a) => ask::respond(ctx, a),
        C::NodePair(a) => pairing::node_pair(ctx, a),
        C::NodeRename(a) => pairing::node_rename(ctx, a),
        C::NodeRevoke(a) => pairing::node_revoke(ctx, a),
        C::DevicePair(a) => pairing::device_pair(ctx, a),
        C::DeviceRename(a) => pairing::device_rename(ctx, a),
        C::DeviceSetNode(a) => pairing::device_set_node(ctx, a),
        C::DeviceRevoke(a) => pairing::device_revoke(ctx, a),
        C::ThreadSeen(a) => run::thread_seen(ctx, a),
        C::MemberSeen(a) => run::list_seen(ctx, a),
        C::MemberWhatsNewSeen(a) => run::whats_new_seen(ctx, a),
        C::MemberMarkInAppRead(a) => in_app::mark_read(ctx, a),
        C::MemberSetUiPrefs(a) => run::set_ui_prefs(ctx, a),
        C::MemberSetNotificationPrefs(a) => notifications::set_member_prefs(ctx, a),
        C::ProjectSetNotifications(a) => notifications::set_project(ctx, a),
        C::CardSetPublicLinks(a) => cards::set_public_links(ctx, a),
        C::DeviceSetPushMeta(a) => notifications::set_device(ctx, a),
        C::HubDevicePush(a) => notifications::hub_device(ctx, a),
        C::NotificationsTest(a) => notifications::test(ctx, a),
        C::WakeSet(a) => run::wake_set(ctx, a),
        C::WakeCancel(a) => run::wake_cancel(ctx, a),
        C::ResourceAdd(a) => run::resource_add(ctx, a),
        C::ResourceUpdate(a) => run::resource_update(ctx, a),
        C::ResourceRemove(a) => run::resource_remove(ctx, a),
        C::ResourceTake(a) => run::resource_take(ctx, a),
        C::ResourceGiveBack(a) => run::resource_give_back(ctx, a),
        C::QueueRunNext(a) => run::queue_run_next(ctx, a),
        C::QueueMove(a) => run::queue_move(ctx, a),
        C::QueueCancel(a) => run::queue_cancel(ctx, a),
        C::HubTurnWanted(a) => run::turn_wanted(ctx, a),
        C::HubTurnBegun(a) => run::turn_begun(ctx, a),
        C::HubHelperWanted(a) => run::helper_wanted(ctx, a),
        C::HubTurnEnded(a) => run::turn_ended(ctx, a),
        C::HubTurnStarted(a) => run::turn_started(ctx, a),
        C::HubTurnTaken(a) => run::turn_taken(ctx, a),
        C::HubTurnStranded(a) => run::turn_stranded(ctx, a),
        C::HubTurnEnd(a) => run::turn_end(ctx, a),
        C::HubTurnCut(a) => run::turn_cut(ctx, a),
        C::HubProgress(a) => run::progress(ctx, a),
        C::HubThreadHoldsWork(a) => auto_settle::holds_work(ctx, a),
        C::HubSessionRotation(a) => rotation::hub_step(ctx, a),
        C::HubThreadCompacted(a) => run::hub_thread_compacted(ctx, a),
        C::HubTurnAbandoned(a) => run::turn_abandoned(ctx, a),
        C::HubNudged(a) => run::nudged(ctx, a),
        C::HubStuck(a) => run::stuck(ctx, a),
        C::HubDelegation(a) => run::delegation(ctx, a),
        C::HubQueuedSent(a) => run::queued_sent(ctx, a),
        C::HubDirectedStep(a) => direct::directed_step(ctx, a),
        C::HubSteerFolded(a) => run::steer_folded(ctx, a),
        C::HubSteerQueuedChannels(a) => channel::steer_queued_channels(ctx, a),
        C::SourceAdd(a) => setup::source_add(ctx, a),
        C::ChannelAdd(a) => channel::channel_add(ctx, a),
        C::ChannelUpdate(a) => channel::channel_update(ctx, a),
        C::ChannelRemove(a) => channel::channel_remove(ctx, a),
        C::ChannelStyleSet(a) => channel::channel_style_set(ctx, a),
        C::ContactChannelStyleSet(a) => channel::contact_style_set(ctx, a),
        C::ContactChannelVoiceSet(a) => channel::contact_voice_set(ctx, a),
        C::ContactChannelCardsSet(a) => channel::contact_cards_set(ctx, a),
        C::PluginInstall(a) => channel::plugin_install(ctx, a),
        C::PluginUpdate(a) => channel::plugin_update(ctx, a),
        C::PluginRemove(a) => channel::plugin_remove(ctx, a),
        C::ReachSet(a) => reach::reach_set(ctx, a).and_then(|out| match a.target {
            ReachTarget::GitAccount { .. } => integrations::git_reach_changed(ctx).map(|()| out),
            _ => Ok(out),
        }),
        C::CompartmentCreate(a) => reach::compartment_create(ctx, a),
        // Sealing (or unsealing) changes which projects a Git account's
        // broad reach covers: the moved grants follow. A rename changes
        // none.
        C::CompartmentUpdate(a) => {
            let was = ctx.get::<Compartment>(a.compartment.as_str())?.map(|c| c.sealed);
            reach::compartment_update(ctx, a).and_then(|out| match (a.sealed, was) {
                (Some(sealed), Some(was)) if sealed != was => integrations::reach_changed_by(ctx, out),
                _ => Ok(out),
            })
        }
        C::CompartmentRemove(a) => reach::compartment_remove(ctx, a),
        C::ProjectSetCompartment(a) => reach::project_set_compartment(ctx, a).and_then(|out| integrations::reach_changed_by(ctx, out)),
        C::ChannelRuleSet(a) => setup::channel_rule_set(ctx, a),
        C::ContactAdd(a) => setup::contact_add(ctx, a),
        C::ContactUpdate(a) => setup::contact_update(ctx, a),
        C::ContactRemove(a) => setup::contact_remove(ctx, a),
        C::SourceRemove(a) => setup::source_remove(ctx, a),
        C::SourceRescan(a) => setup::source_rescan(ctx, a),
        C::HubSourceRead(a) => setup::source_read(ctx, a),
        C::HubRecalled(a) => setup::recalled(ctx, a),

        C::AccountAdd(a) => account::auth_may_move(ctx, |ctx| account::add(ctx, a)),
        C::AccountSignIn(a) => account::sign_in(ctx, a),
        C::AccountFinishSignIn(a) => account::auth_may_move(ctx, |ctx| account::finish_sign_in(ctx, a)),
        C::AccountTurnOff(a) => account::auth_may_move(ctx, |ctx| account::turn_off(ctx, a)),
        C::AccountTurnOn(a) => account::auth_may_move(ctx, |ctx| account::turn_on(ctx, a)),
        C::AccountSpendReset(a) => account::spend_reset(ctx, a),
        C::AccountSpendWhenBest(a) => account::spend_when_best(ctx, a),
        C::HubResetSpend(a) => account::hub_reset_spend(ctx, a),
        C::AccountWarmUp(a) => account::warm_up(ctx, a),
        C::AccountRemove(a) => account::auth_may_move(ctx, |ctx| account::remove(ctx, a)),
        C::AccountCancelSignIn(a) => account::cancel_sign_in(ctx, a),
        C::AccountDiscoverModels(a) => account::account_discover_models(ctx, a),
        C::AccountSetModel(a) => account::account_set_model(ctx, a),
        C::AccountRemoveModel(a) => account::account_remove_model(ctx, a),
        C::HubModelsDiscovered(a) => account::hub_models_discovered(ctx, a),
        C::HubHarnessModelsDiscovered(a) => account::hub_harness_models_discovered(ctx, a),
        C::HarnessSetAuth(a) => account::auth_may_move(ctx, |ctx| account::harness_set_auth(ctx, a)),
        C::HarnessSetSources(a) => account::harness_set_sources(ctx, a),
        C::HarnessSetModel(a) => account::harness_set_model(ctx, a),
        C::HarnessSetModels(a) => account::harness_set_models(ctx, a),
        C::HarnessSignIn(a) => account::harness_sign_in(ctx, a),
        C::HarnessUpdate(a) => account::harness_update(ctx, a),
        C::ApiProviderAdd(a) => account::auth_may_move(ctx, |ctx| account::api_provider_add(ctx, a)),
        C::ApiProviderUpdate(a) => account::auth_may_move(ctx, |ctx| account::api_provider_update(ctx, a)),
        C::ApiProviderSetModel(a) => account::api_provider_set_model(ctx, a),
        C::ApiProviderRemoveModel(a) => account::api_provider_remove_model(ctx, a),
        C::ApiProviderTest(a) => account::api_provider_test(ctx, a),
        C::ApiProviderRemove(a) => account::auth_may_move(ctx, |ctx| account::api_provider_remove(ctx, a)),
        C::HubApiProviderTested(a) => account::hub_api_provider_tested(ctx, a),
        C::PillRouterConnect(a) => account::pill_router_connect(ctx, a),
        C::PillRouterUpdate(a) => account::pill_router_update(ctx, a),
        C::PillRouterSync(a) => account::pill_router_sync(ctx, a),
        C::PillRouterSetModel(a) => account::pill_router_set_model(ctx, a),
        C::PillRouterDisconnect(a) => account::pill_router_disconnect(ctx, a),
        C::HubPillRouterSynced(a) => account::hub_pill_router_synced(ctx, a),
        C::AccountUpdate(a) => account::auth_may_move(ctx, |ctx| upkeep::account_update(ctx, a)),
        C::NodeSetSkills(a) => upkeep::node_set_skills(ctx, a),
        C::NodeSetMcpServers(a) => upkeep::node_set_mcp_servers(ctx, a),
        C::SkillCreate(a) => skills_mcp::skill_create(ctx, a),
        C::SkillUpdate(a) => skills_mcp::skill_update(ctx, a),
        C::SkillPutFiles(a) => skills_mcp::skill_put_files(ctx, a),
        C::SkillSetAccess(a) => skills_mcp::skill_set_access(ctx, a),
        C::SkillDelete(a) => skills_mcp::skill_delete(ctx, a),
        C::McpServerAdd(a) => skills_mcp::mcp_server_add(ctx, a),
        C::McpServerUpdate(a) => skills_mcp::mcp_server_update(ctx, a),
        C::McpServerSetAccess(a) => skills_mcp::mcp_server_set_access(ctx, a),
        C::McpServerRemove(a) => skills_mcp::mcp_server_remove(ctx, a),
        C::McpServerTest(a) => skills_mcp::mcp_server_test(ctx, a),
        C::IntegrationConnect(a) => integrations::connect(ctx, a),
        C::IntegrationUpdate(a) => integrations::update(ctx, a),
        C::IntegrationDisconnect(a) => integrations::disconnect(ctx, a),
        C::IntegrationProfileAdd(a) => integrations::profile_add(ctx, a),
        C::IntegrationProfileUpdate(a) => integrations::profile_update(ctx, a),
        C::IntegrationProfileRemove(a) => integrations::profile_remove(ctx, a),
        C::IntegrationSetAccess(a) => integrations::set_access(ctx, a),
        C::IntegrationRevokeOnce(a) => integrations::revoke_once(ctx, a),
        C::IntegrationResolveAccessRequest(a) => integrations::resolve_access_request(ctx, a),
        C::IntegrationInstall(_)
        | C::IntegrationProfileSecretSet(_)
        | C::IntegrationProfileSecretClear(_)
        | C::IntegrationPluginAdd(_)
        | C::IntegrationPluginApprove(_)
        | C::IntegrationPluginRemove(_) => integrations::setup_step_is_the_hubs(command),
        C::HubIntegrationRequestAccess(a) => integrations::request_access(ctx, a),
        C::HubIntegrationProfileChecked(a) => integrations::profile_checked(ctx, a),
        C::HubIntegrationGrantsExpire(a) => integrations::grants_expire(ctx, a),
        C::HubIntegrationMigrateGit(a) => integrations::migrate_git(ctx, a),
        C::HubIntegrationSyncCatalog(a) => integrations::sync_catalog(ctx, a),
        C::HubRetentionPurge(a) => retention::purge(ctx, a),
        C::IntegrationSessionStop(a) => integration_sessions::member_stop(ctx, a),
        C::HubIntegrationSessionUpsert(a) => integration_sessions::upsert(ctx, a),
        C::HubIntegrationSessionHeartbeat(a) => integration_sessions::heartbeat(ctx, a),
        C::HubIntegrationSessionStop(a) => integration_sessions::hub_stop(ctx, a),
        C::HubIntegrationVaultLock(a) => integration_sessions::vault_lock(ctx, a),
        C::HubIntegrationMigrateProxyDefault(a) => integrations::migrate_proxy_default(ctx, a),
        // Live consults are the hub's alone: it cancels and pauses them,
        // never the record.
        C::ConsultCancel(_) => ctx::invalid("a consult is cancelled by the hub"),
        C::ConsultPause(_) => ctx::invalid("a consult is paused by the hub"),
        // The vault (VC-1): a policy is the record's; what is kept in the
        // vault and what it is used for are the hub's, which holds the key
        // store.
        C::SecretSetPolicy(a) => vault::set_policy(ctx, a),
        C::HubVaultPolicyFirst(a) => vault::policy_first(ctx, a),
        C::SecretStore(_) | C::SecretRestoreVersion(_) | C::SecretSetOwner(_) => ctx::invalid("the vault is the hub's"),
        C::SecretSave(_) | C::SecretDelete(_) | C::SecretIntakeLink(_) | C::SecretTotpCode(_) | C::SecretCardFill(_) | C::SecretLoginFill(_) => ctx::invalid("the vault is the hub's"),
        // Password manager sync (VS-1): a source's metadata is the record's,
        // set by the owner (its credential taken out by the hub first) and
        // its status by the hub; probing, syncing and settling a conflict
        // are the hub's, which holds the key store.
        C::VaultSourceAdd(a) => vault::source_add(ctx, a),
        C::VaultSourceUpdate(a) => vault::source_update(ctx, a),
        C::VaultSourceDelete(a) => vault::source_delete(ctx, a),
        C::HubVaultSourceStatus(a) => vault::source_status(ctx, a),
        C::VaultSourceProbe(_) | C::VaultSourceSync(_) | C::VaultConflictResolve(_) => ctx::invalid("the vault is the hub's"),
        // The Vault password (VP-1) is the hub's, which holds the key store:
        // the record is told only whether it is on.
        C::HubVaultLock(a) => vault::lock_set(ctx, a),
        C::VaultLockStatus(_)
        | C::VaultPasswordEnable(_)
        | C::VaultPasswordChange(_)
        | C::VaultPasswordDisable(_)
        | C::VaultPasswordSetOptions(_)
        | C::VaultSettingsUnlock(_)
        | C::VaultSettingsLock(_)
        | C::VaultUnlockForAsk(_)
        | C::VaultReplaceSecretForAsk(_) => ctx::invalid("the vault is the hub's"),
        C::WorkspaceMoveHub(a) => upkeep::hub_move(ctx, a),
        C::WorkspaceSetHubNode(a) => places::set_hub_node(ctx, a),
        C::HubLocalNode(a) => upkeep::hub_local_node(ctx, a),
        C::HubMoved(a) => upkeep::hub_moved(ctx, a),
        C::WorkspacePauseHub(_) => places::pause_hub(ctx),
        C::WorkspaceResumeHub(_) => places::resume_hub(ctx),
        C::WorkspaceTurnOffHub(_) => places::turn_off_hub(ctx),
        C::WorkspaceSetConnection(a) => places::set_connection(ctx, a),
        C::UsageSetSettings(a) => setup::usage_set_settings(ctx, a),
        C::DevicePairLink(a) => places::device_pair_link(ctx, a),
        C::DeviceApprovePairing(a) => places::approve_pairing(ctx, a),
        C::DeviceDenyPairing(a) => places::deny_pairing(ctx, a),
        C::NodePause(a) => places::node_pause(ctx, a),
        C::NodeResume(a) => places::node_resume(ctx, a),
        C::NodeTurnOff(a) => places::node_turn_off(ctx, a),
        C::NodeEnableOnHub(a) => places::node_enable_on_hub(ctx, a),
        C::NodeDisableOnHub(a) => places::node_disable_on_hub(ctx, a),
        C::NodeJoinToken(a) => places::node_join_token(ctx, a),
        C::AgentNodeAttach(a) => places::agent_node_attach(ctx, a),
        C::AgentNodeDetach(a) => places::agent_node_detach(ctx, a),
        C::NodeDetachAgentManaged(a) => {
            ctx.member("node.detach_agent_managed")?;
            places::agent_node_detach(ctx, a)
        }
        C::NodeVmConfigure(a) => targets::node_vm_configure(ctx, a),
        C::NodeVmStop(a) => targets::node_vm_stop(ctx, a),
        C::WorkspaceSetTarget(a) => targets::workspace_set_target(ctx, a),
        C::ProjectSetTarget(a) => targets::project_set_target(ctx, a),
        C::ThreadSetTarget(a) => targets::thread_set_target(ctx, a),
        C::ProjectSetVmNetwork(a) => targets::project_set_vm_network(ctx, a),
        C::ThreadSetVmNetwork(a) => targets::thread_set_vm_network(ctx, a),
        C::HubNodeVmReported(a) => targets::node_vm_reported(ctx, a),
        C::NodeCuaConfigure(a) => cua::node_cua_configure(ctx, a),
        C::NodeRemoteCommandsConfigure(a) => remote::configure(ctx, a),
        C::NodeSetFolderAccess(a) => folder_access::set_node(ctx, a),
        C::NodeCuaRestart(a) => cua::node_cua_restart(ctx, a),
        C::NodeCuaReleaseLease(a) => cua::node_cua_release_lease(ctx, a),
        C::NodeCuaRefresh(a) => cua::node_cua_refresh(ctx, a),
        C::NodeCuaPermissionOpen(a) => cua::node_cua_permission_open(ctx, a),
        C::NodeCuaPermissionRequest(a) => cua::node_cua_permission_request(ctx, a),
        C::ThreadCuaStop(a) => cua::thread_cua_stop(ctx, a),
        C::HubNodeCuaReported(a) => cua::node_cua_reported(ctx, a),
        C::NodeRetentionConfigure(a) => storage::node_retention_configure(ctx, a),
        C::NodeStorageRefresh(a) => storage::node_storage_refresh(ctx, a),
        C::NodeGcRun(a) => storage::node_gc_run(ctx, a),
        C::HubNodeStorageReported(a) => storage::node_storage_reported(ctx, a),
        C::NodeSpotlightConfigure(a) => spotlight::node_spotlight_configure(ctx, a),
        C::NodeSpotlightRefresh(a) => spotlight::node_spotlight_refresh(ctx, a),
        C::HubNodeSpotlightReported(a) => spotlight::node_spotlight_reported(ctx, a),
        C::TokenRevoke(a) => places::token_revoke(ctx, a),
        C::SandboxProviderAdd(a) => places::sandbox_provider_add(ctx, a),
        C::SandboxProviderRemove(a) => places::sandbox_provider_remove(ctx, a),
        C::SandboxProviderUpdate(a) => places::sandbox_provider_update(ctx, a),
        C::SandboxProviderReorder(a) => places::sandbox_provider_reorder(ctx, a),
        C::PluginAttach(a) => places::plugin_attach(ctx, a),
        C::SandboxStop(a) => places::sandbox_stop(ctx, a),
        C::SandboxWake(a) => places::sandbox_wake(ctx, a),
        C::HubNodeJoined(a) => places::node_joined(ctx, a),
        C::HubDeviceJoined(a) => places::device_joined(ctx, a),
        C::HubPairingRequested(a) => places::pairing_requested(ctx, a),
        C::HubReviewPairing(a) => places::review_pairing(ctx, a),
        C::HubPairingEnded(a) => places::pairing_ended(ctx, a),
        C::HubDeviceSeen(a) => pairing::hub_device_seen(ctx, a),
        C::HubNodeSeen(a) => pairing::hub_node_seen(ctx, a),
        C::HubConnectionFound(a) => places::connection_found(ctx, a),
        C::HubNodeReported(a) => places::node_reported(ctx, a),
        C::HubSandboxCounted(a) => places::sandbox_counted(ctx, a),
        C::HubSandboxDescribed(a) => places::sandbox_described(ctx, a),
        C::HubSandboxRoutingExpire(a) => places::sandbox_routing_expire(ctx, a),
        C::HubSandboxStatus(a) => run::sandbox_status(ctx, a),
        C::HubLeaseWait(a) => run::lease_wait(ctx, a),
        C::HubTurnSandboxWait(a) => run::turn_sandbox_wait(ctx, a),
        C::HubSandboxAdmit(a) => run::sandbox_admit(ctx, a),
        C::HubAntigravityBroker(a) => account::auth_may_move(ctx, |ctx| account::antigravity_broker(ctx, a)),
        C::HubLegacyAsksFirst(_) => setup::legacy_asks_first(ctx),
        C::HubLegacyJoinedAt(_) => setup::legacy_joined_at(ctx),
        C::HubServersLetGo(_) => run::servers_let_go(ctx),
        C::HubThreadsRelined(a) => setup::threads_relined(ctx, a),
        C::FleetUpdateStart(a) => fleet::start(ctx, a),
        C::FleetUpdatePause(_) => fleet::pause(ctx),
        C::FleetUpdateResume(_) => fleet::resume(ctx),
        C::FleetUpdateCancel(_) => fleet::cancel(ctx),
        // The desktop app is the hub's to ask, never the record's.
        C::FleetDesktopRestart(_) | C::FleetDesktopUpdate(_) | C::FleetDesktopCancelRestart(_) => ctx::invalid("the desktop app is updated and restarted by the hub"),
        C::WorkspaceSetReleaseChannel(a) => fleet::set_channel(ctx, a),
        C::WorkspaceSetAutoUpdate(a) => fleet::set_auto_update(ctx, a),
        C::WorkspaceSetFolderAccess(a) => folder_access::set_workspace(ctx, a),
        C::HubFleetAutoStart(a) => fleet::auto_start(ctx, a),
        C::HubFleetProgress(a) => fleet::progress(ctx, a),
        C::HubUpdateChecked(a) => fleet::update_checked(ctx, a),
        C::HubDesktopUpdate(a) => fleet::desktop_update(ctx, a),
        C::HubDemoted(a) => places::hub_demoted(ctx, a),
        C::HubAccountLearned(a) => account::learned(ctx, a),
        C::HubAccountRead(a) => account::read(ctx, a),
        C::HubSignInResult(a) => account::sign_in_result(ctx, a),
        C::HubThreadBound(a) => account::thread_bound(ctx, a),
        C::HarnessAdd(a) => account::harness_add(ctx, a),
        C::HarnessSet(a) => account::harness_set(ctx, a),
        C::HarnessSetIcon(a) => account::harness_set_icon(ctx, a),
        C::HarnessSetVersion(a) => account::harness_set_version(ctx, a),
        C::HarnessRemove(a) => account::harness_remove(ctx, a),

        C::ThreadHandoff(a) => run::thread_handoff(ctx, a),
        C::ThreadCompact(a) => run::thread_compact(ctx, a),
        C::ThreadRotate(a) => rotation::thread_rotate(ctx, a),
        C::ThreadRestore(a) => run::thread_restore(ctx, a),
        C::ThreadEdit(a) => run::thread_edit(ctx, a),
        C::ThreadRewind(a) => run::thread_rewind(ctx, a),
        C::ThreadFork(a) => run::thread_fork(ctx, a),
        C::RoutinePropose(a) => routine::propose(ctx, a),
        C::SettingsPropose(a) => setting::settings_propose(ctx, a),
        C::RoutineCreate(a) => routine::create(ctx, a),
        C::RoutineUpdate(a) => routine::update(ctx, a),
        C::RoutineTurnOn(a) => routine::turn_on(ctx, a),
        C::RoutineTurnOff(a) => routine::turn_off(ctx, a),
        C::RoutineTest(a) => routine::test(ctx, a),
        C::RoutineRunNow(a) => routine::run_now(ctx, a),
        C::RoutineResetPosition(a) => routine::reset_position(ctx, a),
        C::RoutineRemove(a) => routine::remove(ctx, a),
        C::HubRunStarted(a) => routine::hub_run_started(ctx, a),
        C::HubRunEnded(a) => routine::run_ended(ctx, a),
        C::HubRunMissed(a) => routine::run_missed(ctx, a),
        C::HubRunHeld(a) => wait::run_held(ctx, a),
        C::HubRoutineTriggerEvent(a) => routine::trigger_event(ctx, a),
        C::HubRoutineGateFinished(a) => routine::gate_finished(ctx, a),
        C::HubRoutineScriptFinished(a) => routine::script_finished(ctx, a),
        C::HubRoutineWatchStateChanged(a) => routine::watch_state_changed(ctx, a),
        C::HubHealthChecked(a) => wait::health_checked(ctx, a),
        C::ConnectionMake(a) => routine::connection_make(ctx, a),
        C::ConnectionUpdate(a) => routine::connection_update(ctx, a),
        C::ConnectionTest(a) => routine::connection_test(ctx, a),
        C::ConnectionSignIn(a) => routine::connection_sign_in(ctx, a),
        C::ConnectionRemove(a) => routine::connection_remove(ctx, a),
        C::HubConnectionChecked(a) => routine::connection_checked(ctx, a),

        C::WikiWrite(a) => wiki::write(ctx, a),
        C::WikiFlagStale(a) => wiki::flag_stale(ctx, a),
        C::WikiVerify(a) => wiki::verify(ctx, a),
        C::WikiPin(a) => wiki::pin(ctx, a),
        C::WikiArchive(a) => wiki::archive(ctx, a, true),
        C::WikiUnarchive(a) => wiki::archive(ctx, a, false),
        C::WikiReviewStart(a) => wiki::review_start(ctx, a),
        C::WikiReviewScheduleSet(a) => wiki::review_schedule_set(ctx, a),
        C::WikiCheckWatchPaths(a) => wiki::check_watch_paths(ctx, a),
        C::WikiClearReview(a) => wiki::clear_review(ctx, a),
        C::WikiMove(a) => wiki::move_pages(ctx, a),
        C::WikiSplit(a) => wiki::split(ctx, a),
        C::WikiAssetUpload(a) => wiki::asset_upload(ctx, a),
        C::OutwardRecord(a) => outward::record(ctx, a),
        C::SidebarPageUpsert(a) => sidebar_page::upsert(ctx, a),
        C::SidebarPageUpdateMeta(a) => sidebar_page::update_meta(ctx, a),
        C::SidebarPageArchive(a) => sidebar_page::archive(ctx, a, true),
        C::SidebarPageUnarchive(a) => sidebar_page::archive(ctx, a, false),
        C::SidebarPageDelete(a) => sidebar_page::delete(ctx, a),
        C::SidebarPageRevert(a) => sidebar_page::revert(ctx, a),
        C::SidebarPageReadyAck(a) => sidebar_page::ready_ack(ctx, a),
        C::SidebarPageReportError(a) => sidebar_page::report_error(ctx, a),
        C::SidebarPageStoreSet(a) => sidebar_page::store_set(ctx, a),
        C::SidebarPageDatasetPut(a) => sidebar_page::dataset_put(ctx, a),
        C::SidebarPageSetBadge(a) => sidebar_page::set_badge(ctx, a),
        C::SidebarPageCustomize(a) => sidebar_page::customize(ctx, a),
        C::HubSidebarPageCalled(a) => sidebar_page::called(ctx, a),
        C::DeliverableRegister(a) => deliverable::register(ctx, a),
        C::DeliverableCommitRevision(a) => deliverable::commit_revision(ctx, a),
        C::DeliverableResolveProposal(a) => deliverable::resolve_proposal(ctx, a),
        C::DeliverableNoteAdd(a) => deliverable::note_add(ctx, a),
        C::DeliverableNoteUpdate(a) => deliverable::note_update(ctx, a),
        C::DeliverableNoteSendBatch(a) => deliverable::note_send_batch(ctx, a),
        C::DeliverableNoteDiscard(a) => deliverable::note_discard(ctx, a),
        C::DeliverableArchive(a) => deliverable::archive(ctx, a),
        C::DeliverablePromote(a) => deliverable::promote(ctx, a),
        C::DeliverablePinRefs(a) => deliverable::pin(ctx, a),
        C::DeliverableAnswerReview(a) => deliverable::answer_review(ctx, a),
        C::SidebarPageActionApprove(a) => sidebar_page::action_approve(ctx, a),
        C::SidebarPageAllowPaths(a) => sidebar_page::allow_paths(ctx, a),
        C::SidebarPageAuthDisconnect(a) => sidebar_page::auth_disconnect(ctx, a),
        C::HubSidebarPageRefresh(a) => sidebar_page::refresh(ctx, a),
        C::DecisionRecord(a) => decision::record(ctx, a),
        C::DecisionRetract(a) => decision::retract(ctx, a),
        C::AssistantNoteWrite(a) => assistant_note::write(ctx, a),
        C::AssistantNoteResolve(a) => assistant_note::resolve(ctx, a),
        C::SnippetSave(a) => snippet::save(ctx, a),
        C::SnippetRemove(a) => snippet::remove(ctx, a),
        C::ComposerDraftPut(a) => composer_draft::put(ctx, a),
        C::ComposerDraftClear(a) => composer_draft::clear(ctx, a),
        C::ComposerDraftTransfer(a) => composer_draft::transfer(ctx, a),
        C::PageCreate(a) => page::create(ctx, a),
        C::PageAddVersion(a) => page::add_version(ctx, a),
        C::PageSignOff(a) => page::sign_off(ctx, a),
        C::BoardCreateChannel(a) => board::create_channel(ctx, a),
        C::BoardChannelUpdate(a) => board::channel_update(ctx, a),
        C::BoardPost(a) => board::post(ctx, a),
        C::BoardReply(a) => board::reply(ctx, a),
        C::BoardPostMany(a) => board::post_many(ctx, a),
        C::BoardEdit(a) => board::edit(ctx, a),
        C::BoardDelete(a) => board::delete(ctx, a),
        C::BoardLabel(a) => board::label(ctx, a),
        C::BoardReact(a) => board::react(ctx, a),
        C::BoardTaskCreate(a) => board::task_create(ctx, a),
        C::BoardTaskPlan(a) => board::task_plan(ctx, a),
        C::BoardTaskClaim(a) => board::task_claim(ctx, a),
        C::BoardTaskRenew(a) => board::task_renew(ctx, a),
        C::BoardTaskComplete(a) => board::task_complete(ctx, a),
        C::BoardTaskFail(a) => board::task_fail(ctx, a),
        C::BoardTaskBlock(a) => board::task_block(ctx, a),
        C::BoardTaskRelease(a) => board::task_release(ctx, a),
        C::BoardTaskUnblock(a) => board::task_unblock(ctx, a),
        C::BoardTaskCancel(a) => board::task_cancel(ctx, a),
        C::BoardTaskReopen(a) => board::task_reopen(ctx, a),
        C::BoardTaskMove(a) => board::task_move(ctx, a),
        C::BoardTaskAssign(a) => board::task_assign(ctx, a),
        C::BoardSchedule(a) => board::schedule(ctx, a),
        C::BoardScheduleCancel(a) => board::schedule_cancel(ctx, a),
        C::BoardWatch(a) => board::watch(ctx, a),
        C::BoardUnwatch(a) => board::unwatch(ctx, a),
        C::BoardMarkRead(a) => board::mark_read(ctx, a),
        C::BoardChannelPref(a) => board::channel_pref(ctx, a),
        C::BoardGrantSet(a) => board::grant_set(ctx, a),
        C::BoardSchemaRegister(a) => board::schema_register(ctx, a),

        C::NoteAdd(a) => page::note_add(ctx, a),
        C::NoteAddress(a) => page::note_address(ctx, a),

        C::ProviderRemove(a) => setup::provider_remove(ctx, a),

        // Their rows exist; their reducers come with the parts of the hub
        // that run them.
        C::ProviderInstall(_) => no(Rejected::NotYet {
            command: command.name().to_owned(),
        }),
    }
}

/// The names of the commands this slice of the record applies.
pub fn built() -> Vec<&'static str> {
    COMMAND_NAMES
        .iter()
        .copied()
        .filter(|name| !NOT_YET.contains(name))
        .collect()
}

/// The names of the commands that are refused with `NotYet`.
pub const NOT_YET: &[&str] = &[
    "provider.install",
];
