//! Events: what a command, or the hub acting by itself, appends to the
//! record's history, and what comes back from applying a command.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::ask::{Ask, PartRefusal};
use crate::ids::*;
use crate::rows::{Actor, AnyRow, Capacity, ChannelAddress, ChannelStyle, ProjectState, Revision, RowRef, Runner, ThreadState};

macro_rules! event_kinds {
    ($( $(#[$meta:meta])* $variant:ident => $name:tt ),* $(,)?) => {
        /// Everything that can happen in the record, by name.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
        pub enum EventKind {
            $( $(#[$meta])* #[serde(rename = $name)] $variant, )*
        }

        impl EventKind {
            pub const ALL: &'static [EventKind] = &[ $( EventKind::$variant, )* ];

            pub fn as_str(&self) -> &'static str {
                match self { $( EventKind::$variant => $name, )* }
            }

            pub fn parse(name: &str) -> Option<EventKind> {
                match name { $( $name => Some(EventKind::$variant), )* _ => None }
            }
        }
    };
}

event_kinds! {
    WorkspaceCreated => "workspace.created",
    WorkspaceRenamed => "workspace.renamed",
    AssistantNamed => "workspace.assistant_named",
    /// `{picture}`: where the hub keeps it, or null when it was taken off.
    AssistantPictureSet => "workspace.assistant_picture_set",
    WorkspaceTimezoneSet => "workspace.timezone_set",
    WorkspaceRulesBudgetSet => "workspace.rules_budget_set",
    /// `{asks_first}`.
    WorkspaceAsksFirstSet => "workspace.asks_first_set",
    /// `{voice, rate, listen_after}`.
    WorkspaceReadAloudSet => "workspace.read_aloud_set",
    /// `{model, harness, effort}`; an empty model, cleared.
    WorkspaceDefaultModelSet => "workspace.default_model_set",
    /// The Assistant's model: `{model, harness, effort, threads}`; an empty
    /// model, cleared to the default model. `threads`: the Assistant's
    /// threads moved onto it.
    WorkspaceAssistantModelSet => "workspace.assistant_model_set",
    WorkspaceDecisionModelSet => "workspace.decision_model_set",
    ProviderAdded => "provider.added",
    ProviderRemoved => "provider.removed",
    /// A setting changed by a thread: `{command, by, asked_by, thread, ask}`,
    /// with `hive` and `finished_by: "hub"` when the hub finished it. Asked
    /// by the member in that thread (his message started the turn), through
    /// a `change` ask he answered (`ask`), or, for a sandbox job, one the
    /// project's Hive thread `hive` said yes to (`asked_by` null).
    SettingChanged => "setting.changed",
    /// A thread asked to change a setting: `{command, by, ask}`.
    SettingAsked => "setting.asked",
    PageCreated => "page.created",
    PageVersionAdded => "page.version_added",
    PageSignedOff => "page.signed_off",
    /// `{page, version, kind, by, project, thread}`: what it says and where
    /// it is anchored are on the note's row.
    NoteAdded => "note.added",
    /// `{page, version, outcome, how, by}`: `outcome` is `addressed` (by
    /// that version of the page) or `dismissed`.
    NoteAddressed => "note.addressed",
    /// `{project, name, topic, by}`.
    BoardChannelCreated => "board.channel_created",
    /// `{project, channel, path, seq, parent, by}`. The body is on the post's row.
    BoardPosted => "board.posted",
    /// `{project, path, topic, archived}`.
    BoardChannelUpdated => "board.channel_updated",
    /// `{project, seq, revision}`.
    BoardEdited => "board.edited",
    /// `{project, seq, revision}`: a tombstone; replies stay.
    BoardDeleted => "board.deleted",
    /// `{project, seq, set, unset}`.
    BoardLabeled => "board.labeled",
    /// `{project, seq, name, off}`.
    BoardAcked => "board.acked",
    /// `{project, seq, path, state}` on each of the task events below.
    TaskCreated => "task.created",
    TaskReady => "task.ready",
    TaskClaimed => "task.claimed",
    /// Bookkeeping, hidden from reads unless asked.
    TaskRenewed => "task.renewed",
    TaskReleased => "task.released",
    TaskExpired => "task.expired",
    TaskCompleted => "task.completed",
    TaskFailed => "task.failed",
    TaskBlocked => "task.blocked",
    TaskUnblocked => "task.unblocked",
    TaskCanceled => "task.canceled",
    TaskReopened => "task.reopened",
    TaskAssigned => "task.assigned",
    TaskNeedsChanged => "task.needs_changed",
    /// `{project, path, thread_seq, next_at, by}`.
    BoardScheduleSet => "board.schedule_set",
    /// `{project, n, seq}`: it posted (or woke its creator).
    BoardScheduleFired => "board.schedule_fired",
    BoardScheduleEnded => "board.schedule_ended",
    /// `{project, thread, scope}`.
    BoardWatchSet => "board.watch_set",
    BoardWatchRemoved => "board.watch_removed",
    /// `{project, thread, watch, matched, from, to}`: one coalesced wake.
    BoardWoke => "board.woke",
    /// `{project, principal, pattern, perms}`.
    BoardGrantSet => "board.grant_set",
    /// `{name}`.
    BoardSchemaRegistered => "board.schema_registered",
    /// `{project, slug, version, title, change_summary, superseded, by}`.
    WikiWritten => "wiki.written",
    /// An agent's write to a pinned page was asked of the member: `{project, slug, ask}`.
    WikiWriteAsked => "wiki.write_asked",
    /// `{project, slug, reason}`.
    WikiFlaggedStale => "wiki.flagged_stale",
    /// `{project, slug, version}`.
    WikiVerified => "wiki.verified",
    /// `{project, slug, pinned}`.
    WikiPinned => "wiki.pinned",
    /// `{project, slug, archived}`.
    WikiArchived => "wiki.archived",
    /// A path a page watches was touched: `{project, slug, paths, commit, repo?}`.
    WikiNeedsReview => "wiki.needs_review",
    /// Mistaken review marks were withdrawn, the page not verified:
    /// `{project, slug, cleared_paths, remaining_paths, needs_review, commit, reason, by}`.
    WikiReviewCleared => "wiki.review_cleared",
    /// `{project, thread, scheduled, opened}`.
    WikiReviewStarted => "wiki.review_started",
    /// `{project, cadence, next_run_at}`.
    WikiReviewScheduleSet => "wiki.review_schedule_set",
    /// A page moved to a new slug: `{project, from, to, version, by}`.
    WikiMoved => "wiki.moved",
    /// An agent's move of a pinned page was asked of the member: `{project, from, to, recursive, ask, by}`.
    WikiMoveAsked => "wiki.move_asked",
    /// A picture was kept for a project's wiki: `{project, asset, at, media_type, size, filename, by}`.
    WikiAssetUploaded => "wiki.asset_uploaded",
    /// An outward action was recorded: `{action, project, thread, kind, status, by}`.
    OutwardActionRecorded => "outward.action_recorded",
    /// An outward action was changed: `{action, project, kind, status, by}`.
    OutwardActionUpdated => "outward.action_updated",
    /// A sidebar page's version went live: `{page, project, slug, version, status, created, by}`.
    SidebarPagePublished => "sidebar_page.published",
    /// A sidebar page was renamed, given another icon or layout, moved or reordered: `{page, project, from_project, slug, by}`.
    SidebarPageUpdated => "sidebar_page.updated",
    /// `{page, project, archived, by}`.
    SidebarPageArchived => "sidebar_page.archived",
    /// A sidebar page and its entries were removed: `{page, project, slug, by}`.
    SidebarPageDeleted => "sidebar_page.deleted",
    /// An earlier version went live again as a new one: `{page, project, version, from, by}`.
    SidebarPageReverted => "sidebar_page.reverted",
    /// A version ran and said it was ready: `{page, version, last_good_version}`.
    SidebarPageReady => "sidebar_page.ready",
    /// A version failed where it ran: `{page, version, source, action, by}`.
    SidebarPageErrored => "sidebar_page.errored",
    /// One key of a page's store was set or removed: `{page, key, entry_rev, removed, by}`.
    SidebarPageStoreSet => "sidebar_page.store_set",
    /// A page's dataset was filled, or an attempt failed: `{page, name, state, bytes, by}`.
    SidebarPageDatasetPut => "sidebar_page.dataset_put",
    /// A page's status badge was set, or cleared (`badge` null): `{page, project, badge, by}`.
    SidebarPageBadgeSet => "sidebar_page.badge_set",
    /// A page's settings were changed, by their ids alone, never a value (`rev`: one more than the change before, a reset's too): `{page, project, rev, set, removed, by}`.
    SidebarPageCustomized => "sidebar_page.customized",
    /// A page sent a command through its bridge as the member viewing it: `{page, version, title, tool, command, via, by}`.
    SidebarPageCalled => "sidebar_page.called",
    /// A deliverable was registered: `{deliverable, project, thread, source, media_type, by}`; or one there already linked or moved to an outcome: `{deliverable, project, outcome, linked: true, by}`.
    DeliverableRegistered => "deliverable.registered",
    /// A deliverable was archived or brought back: `{deliverable, project, archived, by}`.
    DeliverableArchived => "deliverable.archived",
    /// A working asset was promoted to a final deliverable: `{deliverable, project, role, name, by}`.
    DeliverablePromoted => "deliverable.promoted",
    /// A revision was committed and the head moved to it: `{deliverable, project, revision, seq, parents, by}`.
    DeliverableRevisionCommitted => "deliverable.revision_committed",
    /// A revision was proposed; the head stays: `{deliverable, project, revision, seq, parents, by}`.
    DeliverableRevisionProposed => "deliverable.revision_proposed",
    /// A proposal was accepted, rejected or superseded: `{deliverable, project, revision, state, superseded_by, head_revision, by}`.
    DeliverableProposalResolved => "deliverable.proposal_resolved",
    /// A note was added: `{deliverable, project, note, revision, selector, batch_state, by}`.
    DeliverableNoteAdded => "deliverable.note_added",
    /// A note was changed: `{deliverable, project, note, status, remap_state, replied, by}`.
    DeliverableNoteUpdated => "deliverable.note_updated",
    /// A draft note was discarded by its author: `{deliverable, project, note, by}`.
    DeliverableNoteDiscarded => "deliverable.note_discarded",
    /// Draft notes were sent together: `{deliverable, project, thread, notes, head_revision, by}`.
    DeliverableNotesSent => "deliverable.notes_sent",
    /// Deliverables were pinned on a notice or an ask: `{subject, project, deliverables, by}`.
    DeliverablePinned => "deliverable.pinned",
    /// An answer to an ask showing deliverables carried an edit or notes: `{ask, project, edited_revision, attached_note_ids, by}`.
    DeliverableReviewAnswered => "deliverable.review_answered",
    /// A target node's owner approved an action's closure to run there: `{page, action, closure_sha256, node, by}`.
    SidebarPageActionApproved => "sidebar_page.action_approved",
    /// A dataset's refresh began, waits for its node, or was called off: `{page, name, state, waiting}`.
    SidebarPageRefresh => "sidebar_page.refresh",
    /// An action's run went to its machine: `{page, action, closure_sha256, node, by}`.
    SidebarPageActionRan => "sidebar_page.action_ran",
    /// A decision was recorded: `{decision, project, thread, decided_by, supersedes, by}`.
    DecisionRecorded => "decision.recorded",
    /// A decision was superseded by a later one: `{decision, project, superseded_by, by}`.
    DecisionSuperseded => "decision.superseded",
    /// A decision was retracted: `{decision, project, by}`.
    DecisionRetracted => "decision.retracted",
    /// A prompt snippet was kept or changed: `{snippet, project, created, by}`.
    SnippetSaved => "snippet.saved",
    /// A prompt snippet was let go: `{snippet, project, by}`.
    SnippetRemoved => "snippet.removed",
    /// A member's draft was kept. It says nothing of what the draft holds.
    ComposerDraftKept => "composer_draft.kept",
    /// A member's draft was let go: `{why}`. It says nothing of what it held.
    ComposerDraftCleared => "composer_draft.cleared",
    MemberPaired => "member.paired",
    MemberRenamed => "member.renamed",
    MemberRevoked => "member.revoked",
    NodePaired => "node.paired",
    NodeRenamed => "node.renamed",
    /// Its access is gone: the hub ends its line and the turns it ran.
    NodeRevoked => "node.revoked",
    DevicePaired => "device.paired",
    DeviceRenamed => "device.renamed",
    /// Its access is gone: the hub ends its lines.
    DeviceRevoked => "device.revoked",
    /// It connected, left, or is still in use: the time on its row moved
    /// on. Said so every screen is sent the row; nothing announces it, and
    /// no routine runs on it.
    DeviceSeen => "device.seen",
    /// The machine it runs on was said, or taken away: `{node}`.
    DeviceNodeSet => "device.node_set",
    /// A machine connected, left, or is still connected: the time on its row
    /// moved on. Said as `device.seen` is, for the same screens alone.
    NodeSeen => "node.seen",

    ProjectCreated => "project.created",
    ProjectRenamed => "project.renamed",
    ProjectIconSet => "project.icon_set",
    /// Its description was set or cleared (`project.set_description`).
    ProjectDescriptionSet => "project.description_set",
    /// A picture was uploaded and the hub keeps it: where, its type, its size.
    PictureKept => "picture.kept",
    /// A file was uploaded for a message to carry, and the hub keeps it:
    /// its id, name, type, size and class.
    AttachmentKept => "attachment.kept",
    ProjectRanked => "project.ranked",
    ProjectPlacesSet => "project.places_set",
    ProjectRuleSet => "project.rule_set",
    ProjectSentSet => "project.sent_set",
    ProjectFolderAccessSet => "project.folder_access_set",
    ProjectGatesSet => "project.gates_set",
    /// Turning a project's memory off, or on by Hive, was asked of the member:
    /// `{ask, on, forgets}`.
    ProjectMemoryAsked => "project.memory_asked",
    /// A project's memory was switched: `{on, since, forgot, by}`.
    ProjectMemorySet => "project.memory_set",
    /// A project's memory filters were set: `{default_excluded, interests}`.
    ProjectMemoryFiltersSet => "project.memory_filters_set",
    ProjectPaused => "project.paused",
    ProjectResumed => "project.resumed",
    ProjectStopped => "project.stopped",
    ProjectStarted => "project.started",
    ProjectArchived => "project.archived",

    OutcomeCreated => "outcome.created",
    OutcomeRenamed => "outcome.renamed",
    OutcomeRanked => "outcome.ranked",
    OutcomeMoved => "outcome.moved",
    OutcomeParked => "outcome.parked",
    OutcomeResumed => "outcome.resumed",
    OutcomeStated => "outcome.stated",
    OutcomeClosed => "outcome.closed",
    OutcomeReopened => "outcome.reopened",
    /// The last open item under it closed: it is offered for close.
    OutcomeOffered => "outcome.offered",
    OutcomeAccepted => "outcome.accepted",
    OutcomeDeclined => "outcome.declined",
    /// Its keeper changed: from, to, by whom and why. A line in its history.
    OutcomeHandedOver => "outcome.handed_over",
    /// Its plan changed after it started from a playbook: an item added,
    /// dropped (with the reason) or held by someone else. A line in its
    /// history.
    OutcomePlanChanged => "outcome.plan_changed",
    PlaybookCreated => "playbook.created",
    PlaybookUpdated => "playbook.updated",
    PlaybookRemoved => "playbook.removed",
    PlaybookCopied => "playbook.copied",
    /// Its steps were filed under an outcome, which started from it.
    PlaybookFiled => "playbook.filed",

    ItemFiled => "item.filed",
    /// A new report of the same thing joined this item as a source.
    ItemJoined => "item.joined",
    /// Two items about one thing, and what was decided. One event per item.
    ItemOverlap => "item.overlap",
    ItemClaimed => "item.claimed",
    ItemRenewed => "item.renewed",
    ItemReleased => "item.released",
    /// A lease lapsed and the item reopened.
    ItemLeaseLapsed => "item.lease_lapsed",
    ItemHeld => "item.held",
    /// The hub claimed a ready item and started a worker in its role:
    /// `{thread, role, trigger}` (`auto_dispatch`).
    ItemDispatched => "item.dispatched",
    /// Its `auto_dispatch` was turned off: `{why}`. Hive places it now.
    ItemAutoDispatchOff => "item.auto_dispatch_off",
    /// Its lanes or what it touches were set (`item.set_scope`):
    /// `{lanes, touches, by}`.
    ItemScopeSet => "item.scope_set",
    /// Its one-off target was set or cleared by `item.hold`, or cleared
    /// because it can no longer take a run (its provider removed, its VM
    /// turned off, its node revoked) or no longer reaches the project it
    /// moved to: `{target, was, why?}`. One named on `item.file` is the new
    /// item's own (`item.filed`); a filing merged into an open item keeps
    /// that item's.
    ItemTargetSet => "item.target_set",
    /// The hub nudged the idle thread holding its claim once:
    /// `{thread, idle_ms}`.
    ItemClaimNudged => "item.claim_nudged",
    /// Its idle claim was taken back, the thread fenced off:
    /// `{thread, epoch, why, idle_ms?, idle_check_ins?, by}`.
    ItemClaimReclaimed => "item.claim_reclaimed",
    ItemWaits => "item.waits",
    ItemWaitResolved => "item.wait_resolved",
    ItemLimitReached => "item.limit_reached",
    ItemLimitRaised => "item.limit_raised",
    WaitAdded => "wait.added",
    WaitRemoved => "wait.removed",
    WaitOpened => "wait.opened",
    ConnectionHealthChanged => "connection.health_changed",
    /// Its holder or the project's Hive said it is stuck, and why.
    ItemStuck => "item.stuck",
    /// Its title or body was edited in place (`item.update`).
    ItemUpdated => "item.updated",
    ItemRanked => "item.ranked",
    ItemParked => "item.parked",
    /// A parked item came back.
    ItemWoken => "item.woken",
    ItemClosed => "item.closed",
    ItemReopened => "item.reopened",
    ItemDropped => "item.dropped",
    ItemMoved => "item.moved",
    /// A source of a closed item is to be told. One event per source.
    SourceTold => "item.source_told",
    /// A Hive thread is to be told: an outcome's keeper, or the
    /// discussion the work came from. The hub gathers what one thread is
    /// told over a few seconds into one turn.
    HiveTold => "hive.told",

    ThingUpserted => "thing.upserted",
    ThingLinked => "thing.linked",
    ThingUnlinked => "thing.unlinked",
    ThingReported => "thing.reported",

    HoldSet => "hold.set",
    HoldReleased => "hold.released",

    AskRaised => "ask.raised",
    AskPartAnswered => "ask.part_answered",
    AskAnswered => "ask.answered",
    AskTakenBack => "ask.taken_back",
    AskWithdrawn => "ask.withdrawn",
    /// Its project paused or stopped: still open, asked of nobody.
    AskHeld => "ask.held",
    /// Its project went on again: asked again.
    AskReleased => "ask.released",
    AnswerUsed => "ask.answer_used",
    /// An answer could not be used; the part is asked again.
    AnswerNotUsed => "ask.answer_not_used",

    NoticePosted => "notice.posted",
    /// One of the hub's own notices is older than seven days and leaves
    /// what clients hold (anyone else's stays until dismissed).
    NoticeAged => "notice.aged",
    /// A notice dismissed by the member or the owner's own assistant
    /// thread: past, and leaves what clients hold.
    NoticeDismissed => "notice.dismissed",
    /// A notice withdrawn by its poster, a thread that started its poster,
    /// the Hive of its poster's project, the owner's assistant or the
    /// member (`notice.withdraw`, or `notice.post`'s `supersedes`); never by
    /// another thread when the member or the hub posted it: past, and
    /// leaves what clients hold.
    NoticeWithdrawn => "notice.withdrawn",

    RuleAdded => "rule.added",
    RuleEdited => "rule.edited",
    RuleRemoved => "rule.removed",
    RuleMarked => "rule.marked",
    RuleUsed => "rule.used",

    RoleCreated => "role.created",
    RoleUpdated => "role.updated",
    RoleRemoved => "role.removed",

    ModelAdded => "model.added",
    ModelUpdated => "model.updated",
    ModelStateSet => "model.state_set",
    ModelRemoved => "model.removed",

    AccountAdded => "account.added",
    /// Switched on or off, its order, its warm-up, or a saved reset's
    /// timing changed.
    AccountUpdated => "account.updated",
    /// What was learned about it from an answer, or a limit of its that
    /// ended.
    AccountStateSet => "account.state_set",
    /// Its limits and saved resets, as its provider reported them.
    AccountRead => "account.read",
    AccountResetSpent => "account.reset_spent",
    AccountRemoved => "account.removed",
    SignInStarted => "sign_in.started",
    /// What the person pasted, or what a helper caught, was handed in.
    SignInHandedIn => "sign_in.handed_in",
    /// It is done, it failed, or it lapsed.
    SignInEnded => "sign_in.ended",
    HarnessAdded => "harness.added",
    HarnessUpdated => "harness.updated",
    /// A harness's settings changed: `{set, removed}`.
    HarnessSettingsSet => "harness.settings_set",
    HarnessRemoved => "harness.removed",

    ThreadCreated => "thread.created",
    ThreadMessageQueued => "thread.message_queued",
    ThreadRenamed => "thread.renamed",
    /// `{project, seq, title, short_desc, root, parent, reason, changed}`:
    /// a registration written; `changed` false when it only confirmed the
    /// one before (no new revision).
    ThreadRegistered => "thread.registered",
    /// `{last_verified_at, registered, delivery}`: the thread was reminded
    /// its registration is stale, steered into its running turn or put
    /// before its next one.
    ThreadRegistryNudged => "thread.registry_nudged",
    ThreadLinked => "thread.linked",
    ThreadHelperQueued => "thread.helper_queued",
    ThreadHelperStarted => "thread.helper_started",
    ThreadHelperEnded => "thread.helper_ended",
    ThreadResumeQueued => "thread.resume_queued",
    ThreadMoved => "thread.moved",
    ThreadPlacePinned => "thread.place_pinned",
    ThreadPinned => "thread.pinned",
    ThreadAutoSettleSet => "thread.auto_settle_set",
    /// `{integrations}`: the member's Not now on a Connect card.
    ThreadSuggestionsDismissed => "thread.suggestions_dismissed",
    /// `{prompt_cache_ttl}`: a thread's own prompt cache lifetime, `5m`,
    /// `1h` or null (its role's, else the CLI's).
    ThreadPromptCacheTtlSet => "thread.prompt_cache_ttl_set",
    ThreadRanked => "thread.ranked",
    ThreadSnoozed => "thread.snoozed",
    ThreadHelperWaitSet => "thread.helper_wait_set",
    /// The hub observed what a thread's turn verifiably left behind
    /// (`hub.delegation` `settled`), kept on its row.
    ThreadSettled => "thread.settled",
    ThreadQueuedEdited => "thread.queued_edited",
    ThreadQueuedMoved => "thread.queued_moved",
    ThreadQueuedCancelled => "thread.queued_cancelled",
    ThreadQueuedSent => "thread.queued_sent",
    ThreadArchived => "thread.archived",
    /// Brought back from the archive, asleep.
    ThreadUnarchived => "thread.unarchived",
    /// Removed, with what it held: its asks, wakes, claims and seen marks.
    ThreadRemoved => "thread.removed",
    /// A message for the turn that is running, given without stopping it.
    ThreadSteered => "thread.steered",
    /// Another thread asked it a question directly: given to its running
    /// turn as a steer is, or queued for it as a message when none runs.
    ThreadPeerAsked => "thread.peer_asked",
    /// The answer to a peer question, on the asking thread: into its turn
    /// when that turn still runs, else queued for it as a message.
    ThreadPeerAnswered => "thread.peer_answered",
    /// A blocking question's wait is over with no answer yet; the asking
    /// turn goes on, and a later answer still arrives.
    ThreadPeerWaited => "thread.peer_waited",
    /// A question that will not be answered comes back to the asker, with
    /// why: the thread asked ended its turn, was removed or archived, or
    /// is stuck.
    ThreadPeerUnanswered => "thread.peer_unanswered",
    /// A wait of the thread is about to answer it with a peer's answer that
    /// still waits in its queue and marks what reads it: the thread is
    /// marked from here, the message still queued until the answer is had
    /// (`hub.peer_reading`). `{message, question, read_by_wait}`, with the
    /// `routine` whose run the answer was given on, or `local_key`.
    ThreadPeerRead => "thread.peer_read",
    /// The turn that is running is to stop; its end comes as
    /// `thread.turn_ended`.
    ThreadInterruptAsked => "thread.interrupt_asked",
    /// The thread goes on with another model or in another place from its
    /// next turn; the hub writes the `handoff` entry when that turn starts.
    ThreadHandedOff => "thread.handed_off",
    /// The thread is to compact its context before its next turn.
    ThreadCompactAsked => "thread.compact_asked",
    /// Its context was compacted where it runs: tokens before and after.
    ThreadCompacted => "thread.compacted",
    /// What the thread's turns changed is to go back to a point its
    /// transcript offers.
    ThreadRestoreAsked => "thread.restore_asked",
    /// A member edited a message he sent: a new version runs from it, the
    /// turn that ran was stopped and the asks of the old version withdrawn.
    ThreadEdited => "thread.edited",
    ThreadRewound => "thread.rewound",
    /// A member forked a thread: the new thread (made in the same revision,
    /// `thread.created`) began with a copy of the source's conversation.
    /// On the new thread's row; its detail names the source.
    ThreadForked => "thread.forked",
    RoutineProposed => "routine.proposed",
    /// The member declined a proposed routine; it is not offered in that
    /// thread again.
    RoutineDeclined => "routine.declined",
    RoutineCreated => "routine.created",
    RoutineUpdated => "routine.updated",
    RoutineTurnedOn => "routine.turned_on",
    RoutineTurnedOff => "routine.turned_off",
    RoutineInTest => "routine.in_test",
    RoutineRunAsked => "routine.run_asked",
    RoutineRescheduled => "routine.rescheduled",
    RoutinePositionReset => "routine.position_reset",
    RoutineRemoved => "routine.removed",
    RunStarted => "run.started",
    /// `{thread, command, by}`: a job was asked for.
    JobAsked => "job.asked",
    /// `{thread}`: its node started it.
    JobStarted => "job.started",
    /// `{thread, state, exit_code, reason}`.
    JobEnded => "job.ended",
    RunEnded => "run.ended",
    /// A slot the routine could not run, with why.
    RunMissed => "run.missed",
    /// A run its gate skipped: `{routine, reason, gate_ms}`. It woke nobody
    /// and used no wake.
    RunSkipped => "run.skipped",
    /// An event or a watcher's line set a routine off: `{event, cause,
    /// coalesced}`.
    RoutineTriggered => "routine.triggered",
    /// An event came while a routine waited out its debounce or a run:
    /// `{event, coalesced, at}` folded into its next run, or `{dropped}`.
    RoutineEventFolded => "routine.event_folded",
    /// A run's gate is to run: `{run, routine, runs_on, timeout_ms, mode,
    /// fingerprint}`. The hub runs it and answers `hub.routine_gate_finished`.
    RoutineGateDue => "routine.gate_due",
    /// A run's script is to run: `{run, routine, runs_on, timeout_ms,
    /// fingerprint}`. The hub runs it and answers
    /// `hub.routine_script_finished`.
    RoutineScriptDue => "routine.script_due",
    /// How a routine's watcher stands changed: `{status, consecutive_failures}`.
    RoutineWatchChanged => "routine.watch_changed",
    RunHeld => "run.held",
    RunReleased => "run.released",
    ConnectionMade => "connection.made",
    ConnectionUpdated => "connection.updated",
    ConnectionTestAsked => "connection.test_asked",
    ConnectionSignInAsked => "connection.sign_in_asked",
    /// What the hub found when it tested or used a connection.
    ConnectionChecked => "connection.checked",
    ConnectionRemoved => "connection.removed",
    /// The thread was put on an account, or moved to another.
    ThreadBound => "thread.bound",
    ThreadSeen => "thread.seen",
    ListSeen => "member.list_seen",
    /// A member dismissed a release's What's New, for all his devices.
    WhatsNewSeen => "member.whats_new_seen",
    /// A member changed his own UI preferences, for all his devices.
    MemberUiPrefsSet => "member.ui_prefs_set",
    /// A member changed his own notification choices, for all his devices.
    MemberNotificationPrefsSet => "member.notification_prefs_set",
    /// A member read his In-app chat with his assistant further, for all
    /// his devices (`read_at`): its notifications leave his devices.
    MemberInAppRead => "member.in_app_read",
    /// A project's *Can notify you* or its agents' pings changed.
    ProjectNotificationsSet => "project.notifications_set",
    /// A project's, or the Assistant's, blanket approval for public
    /// `pill.link` card shares was turned on or off.
    CardPublicLinksSet => "card.public_links_set",
    /// A device's push registration was kept, switched or let go: never
    /// its token nor its key.
    DevicePushMetaSet => "device.push_meta_set",
    /// A member asked for a test notification on his devices.
    NotificationsTestAsked => "notifications.test_asked",
    /// The thread wanted a turn and nothing had room.
    ThreadQueued => "thread.queued",
    TurnStarted => "thread.turn_started",
    TurnEnded => "thread.turn_ended",
    /// Where a turn runs: its node, its harness and its model.
    TurnRunning => "thread.turn_running",
    /// A running turn made no progress for a while and was nudged.
    TurnNudged => "thread.turn_nudged",
    /// A nudged turn stayed quiet: its claims are released and its items
    /// are stuck.
    TurnStuck => "thread.turn_stuck",
    /// What a running turn last did: its last line, its last piece, its
    /// context in use.
    ThreadProgress => "thread.progress",
    /// `{holds_work}`: whether its harness holds background work now, as
    /// its node said.
    ThreadHoldsWorkSet => "thread.holds_work_set",
    /// `{by, handoff, deferred}`: a rotation of its harness session was
    /// asked for; its next turn starts a fresh session (`thread.rotate`).
    ThreadRotationAsked => "thread.rotation_asked",
    /// `{step, generation}`: the hub took a step of its session rotation:
    /// nudged it, found it due, or started its fresh session.
    ThreadSessionRotation => "thread.session_rotation",
    /// Interrupted and parked because its project was stopped.
    ThreadParked => "thread.parked",

    WakeSet => "wake.set",
    WakeCancelled => "wake.cancelled",
    WakeFired => "wake.fired",

    ResourceAdded => "resource.added",
    ResourceUpdated => "resource.updated",
    ResourceRemoved => "resource.removed",
    ResourceTaken => "resource.taken",
    ResourceGivenBack => "resource.given_back",
    ResourceLeaseLapsed => "resource.lease_lapsed",

    PlaceAdded => "place.added",
    PlaceUpdated => "place.updated",
    PlaceRemoved => "place.removed",
    ChannelAdded => "channel.added",
    ChannelUpdated => "channel.updated",
    ChannelRuleSet => "channel.rule_set",
    ChannelRemoved => "channel.removed",
    ChannelStyleSet => "channel.style_set",
    ChannelReceived => "channel.received",
    /// A thread, or the member, sent a message on a channel.
    ChannelSent => "channel.sent",
    /// A thread, or the member, reacted to a message on a channel.
    ChannelReacted => "channel.reacted",
    /// A thread, or the member, asked someone on a channel to share their
    /// location.
    ChannelLocationRequested => "channel.location_requested",
    /// A thread, or the member, changed a message it sent on a channel.
    ChannelEdited => "channel.edited",
    /// A thread, or the member, took back a message it sent on a channel.
    ChannelUnsent => "channel.unsent",
    /// `{channel, message_id, text, attachments, reply_to, client_msg_id}`:
    /// the member texted his assistant on the In-app channel; on his
    /// assistant thread.
    ChannelInAppReceived => "channel.in_app_received",
    /// `{channel, send, ids, previews}`: what the assistant sent on the
    /// In-app channel went out, by the ids the chat knows each message and
    /// file by; on the thread that sent it, kept whole for the chat.
    ChannelInAppDelivered => "channel.in_app_delivered",
    /// A message recorded as sent on a channel went out, all of it.
    ChannelDelivered => "channel.delivered",
    /// A message recorded as sent on a channel did not go out in full.
    ChannelSendFailed => "channel.send_failed",
    ContactChannelStyleSet => "contact_channel.style_set",
    ContactChannelVoiceSet => "contact_channel.voice_set",
    ContactChannelCardsSet => "contact_channel.cards_set",
    PluginInstalled => "plugin.installed",
    PluginUpdated => "plugin.updated",
    PluginRemoved => "plugin.removed",
    /// Who may use a resource changed.
    ReachSet => "reach.set",
    CompartmentCreated => "compartment.created",
    CompartmentUpdated => "compartment.updated",
    CompartmentRemoved => "compartment.removed",
    ProjectCompartmentSet => "project.compartment_set",
    /// A thread was unbound from what no longer reaches it: its next turn
    /// is placed and served afresh.
    ThreadReachMoved => "thread.reach_moved",
    ThreadIntegrationChosen => "thread.integration_chosen",
    ContactAdded => "contact.added",
    ContactUpdated => "contact.updated",
    ContactRemoved => "contact.removed",
    Recalled => "recall.answered",
    /// `{line, request, from, group}`: a message from someone the assistant
    /// does not know, held unanswered.
    AssistantRequestHeld => "assistant.request_held",
    /// `{request, more, member, line, channel, to, sealed}`: the owner is to
    /// be told a new sender waits (`more`: how many others with them). The
    /// hub writes the notice itself and sends it to `to` on `channel`, his
    /// own address; both null where no line reaches him, and it notifies his
    /// devices instead. Never told to a thread, and nothing the sender wrote
    /// is here. `sealed`: the line they wrote on is in a sealed compartment.
    AssistantSendersWaiting => "assistant.senders_waiting",
    /// `{line, request}`: dropped by the ignore policy, logged.
    AssistantRequestIgnored => "assistant.request_ignored",
    /// `{request, contact, thread, line, runs_at, parts}`: an approved
    /// request's held messages were released to its conversation; the hub
    /// fetches their attachments on its place.
    AssistantRequestReleased => "assistant.request_released",
    /// `{request, message, part, line, media_ref, mime, name}`: the owner
    /// chose to see a held attachment; the hub fetches it, quarantined.
    AssistantRevealAsked => "assistant.reveal_asked",
    AssistantRevealed => "assistant.revealed",
    /// `{request, line}`: one reply sent without approving the sender.
    AssistantRepliedOnce => "assistant.replied_once",
    /// `{contact, summary}`: a contact approved, changed or blocked.
    AssistantContactChanged => "assistant.contact_changed",
    AssistantPreapprovalChanged => "assistant.preapproval_changed",
    AssistantPolicySet => "assistant.policy_set",
    AssistantLineUpdated => "assistant.line_updated",
    /// `{message, from, to, kind, urgent}`.
    AssistantA2aSent => "assistant.a2a_sent",
    /// `{message, decision}`.
    AssistantA2aDecided => "assistant.a2a_decided",
    AssistantSubscriptionSet => "assistant.subscription_set",
    AssistantSubscriptionRemoved => "assistant.subscription_removed",
    /// `{entry, undoes}`.
    AssistantUndone => "assistant.undone",
    /// `{thread, contact}`: a message from a contact whose assistant does
    /// not auto-reply: kept, no turn.
    AssistantReceivedQuiet => "assistant.received_quiet",
    /// `{note, scope, contact_id, author_contact_id, supersedes, by}`: a
    /// shared assistant note kept.
    AssistantNoteWritten => "assistant.note_written",
    /// `{note, scope, superseded_by, by}`: a shared assistant note settled
    /// (done with, or replaced by `superseded_by`).
    AssistantNoteSettled => "assistant.note_settled",
    SourceAdded => "source.added",
    SourceRead => "source.read",
    SourceRemoved => "source.removed",
    /// `{full}`: its node is to read it again.
    SourceRescanned => "source.rescanned",

    QueueEntered => "queue.entered",
    QueueRunNext => "queue.run_next",
    QueueMoved => "queue.moved",
    QueueCancelled => "queue.cancelled",
    QueueAdmitted => "queue.admitted",

    GitAccountAdded => "git_account.added",
    GitAccountUpdated => "git_account.updated",
    GitAccountRemoved => "git_account.removed",
    GitAccountChecked => "git_account.checked",
    /// `{repos, no_ai_attribution}`: the project's repositories as set, by
    /// name, and those of them that refuse AI attribution (none: `[]`).
    ProjectReposSet => "project.repos_set",
    ProjectStuckIfSilentSet => "project.stuck_if_silent_set",
    /// `{minutes}`: the project's Hive check-in, none for the default.
    ProjectHiveHeartbeatSet => "project.hive_heartbeat_set",
    /// `{thread, opened, coalesced}`: the hub checked in with the project's
    /// Hive. `coalesced` names why nothing new was queued: `running` or
    /// `queued`, a Hive thread is at a turn of Hive's own or waits for room
    /// to take one (a member's turn and a thread blocked on an ask do not
    /// count); `told`, a check-in already waits in the check-in discussion.
    /// `{counting_from}`: a project made before check-ins starts counting,
    /// and nobody is checked in with.
    ProjectHiveCheckedIn => "project.hive_checked_in",
    /// `{holds, commitments, pending_asks, by}`: what Hive carries between
    /// check-ins was set (`project.set_check_in_ledger`), counted.
    ProjectCheckInLedgerSet => "project.check_in_ledger_set",
    /// `{thread, outcome, duration_ms, tool_calls, dispatches, ...}`: a
    /// check-in turn's scorecard was kept (`hub.check_in_scored`).
    ProjectCheckInScored => "project.check_in_scored",
    /// `{changed, by}`: how the hub runs the project's check-ins and
    /// dispatch was set (`project.set_check_in_policy`).
    ProjectCheckInPolicySet => "project.check_in_policy_set",
    /// `{trigger, thread?, bytes}`: an event opened (or told) a focused
    /// micro check-in with the project's Hive.
    ProjectMicroCheckIn => "project.micro_check_in",
    /// `{job?, recent}`: one of the project's sandbox jobs failed
    /// (`hub.sandbox_job_failed`).
    ProjectSandboxJobFailed => "project.sandbox_job_failed",
    PrLinked => "pr.linked",
    PrUnlinked => "pr.unlinked",
    PrChecked => "pr.checked",
    AskDraftsMerged => "ask.drafts_merged",
    AskCombined => "ask.combined",
    AskUpdated => "ask.updated",
    /// A draft rewritten by the member before it was answered.
    AskEdited => "ask.edited",
    AskSplit => "ask.split",
    /// `{by, from, via, to, note}`: an ask raised to Hive passed on to the
    /// member (`ask.escalate`), or by the hub when no Hive thread could take
    /// it once the one it was raised to was archived or removed.
    AskEscalated => "ask.escalated",
    /// `{from, to, why}`: an open ask raised to a Hive thread that was
    /// archived or removed, handed to another live Hive thread of its project.
    AskRerouted => "ask.rerouted",
    WorkspaceDraftsWindowSet => "workspace.drafts_window_set",
    /// `{after_ms}`: auto-settle set to this much inactivity, or null (off).
    WorkspaceAutoSettleSet => "workspace.auto_settle_set",
    /// `{mode, lead_ms, min_tokens}`: pre-expiry idle compaction as it is now.
    WorkspaceIdleCompactSet => "workspace.idle_compact_set",
    WorkspaceSessionRotationSet => "workspace.session_rotation_set",
    WorkspaceRoutingSet => "workspace.routing_set",
    /// `{url, enabled, has_key}` as it is now, or null: pill-router was
    /// connected, changed or disconnected. Never its key.
    PillRouterSet => "workspace.pill_router_set",
    /// The member or a connection asked the hub to look at pill-router now.
    PillRouterSyncWanted => "workspace.pill_router_sync_wanted",
    /// `{ok, models}`: how pill-router answered, and how many models it routes.
    PillRouterSynced => "workspace.pill_router_synced",
    /// `{model, enabled}`: a model pill-router routes turned on or off.
    PillRouterModelSet => "workspace.pill_router_model_set",
    /// A node's skills or MCP servers were set.
    NodeToolsSet => "node.tools_set",
    /// A skill the hub keeps was made: `{skill, slug, version, files, total_bytes, by}`.
    SkillCreated => "skill.created",
    /// A skill's name, slug, description, switch or access changed: `{skill, slug, changed, by}`.
    SkillUpdated => "skill.updated",
    /// A skill's files changed: `{skill, version, bundle_hash, files, total_bytes, by}`.
    SkillFilesPut => "skill.files_put",
    /// A skill was deleted: `{skill, slug, by}`.
    SkillDeleted => "skill.deleted",
    /// An MCP server the hub keeps was added: `{server, name, host_node, transport, secrets, by}` (secret names only).
    McpServerAdded => "mcp_server.added",
    /// An MCP server changed: `{server, name, changed, by}`.
    McpServerUpdated => "mcp_server.updated",
    /// An MCP server was removed: `{server, name, by}`.
    McpServerRemoved => "mcp_server.removed",
    /// An integration was connected: `{connection, integration_id, tier, default_node, by}`.
    IntegrationConnected => "integration.connected",
    /// A connection's machine, way, vault or switch changed: `{connection, integration_id, changed, by}`.
    IntegrationUpdated => "integration.updated",
    /// An integration was disconnected: `{connection, integration_id, profiles, policies, grants, by}`.
    IntegrationDisconnected => "integration.disconnected",
    /// What the record kept of a retention-bound integration's data went
    /// (`hub.retention_purge`): `{integration_id, profile_id, before,
    /// wiki_pages, wiki_revisions, board_posts, decisions, memory}`, counts
    /// only.
    RetentionPurged => "retention.purged",
    /// A profile was added: `{profile, integration_id, slug, node, tier, by}`.
    IntegrationProfileAdded => "integration.profile_added",
    /// A profile changed: `{profile, integration_id, changed, by}`.
    IntegrationProfileUpdated => "integration.profile_updated",
    /// A profile was removed: `{profile, integration_id, slug, by}`.
    IntegrationProfileRemoved => "integration.profile_removed",
    /// How a profile's sign-in was found: `{profile, auth_state, reason}`.
    IntegrationProfileChecked => "integration.profile_checked",
    /// A place's access to an integration was set or taken away: `{place, integration_id, all_profiles, tier, profiles, by}`.
    IntegrationAccessSet => "integration.access_set",
    /// Retired: a scope's route of an integration was set or cleared
    /// (`{integration_id, scope, profile, payment_method_id, defaults, cleared}`).
    /// No longer emitted since built-in routing was removed
    /// (ask_01MAEVZ66A72XBWT3GDZJCTFD4); kept so historical events still read.
    IntegrationRoutingSet => "integration.routing_set",
    /// A spend part's provider request moved on: `{part, spend_request_id, approval_status, settled}`.
    AskSpendStatus => "ask.spend_status",
    /// A secret lease part's vault lock or lease moved on: `{part, vault_state, lease_status}` (never a value).
    AskSecretLeaseStatus => "ask.secret_lease_status",
    /// A thread was allowed once: `{grant, thread, integration_id, profile, tier, expires_at, request}`.
    IntegrationAllowedOnce => "integration.allowed_once",
    /// An Allow once grant ended: `{grant, thread, why}`.
    IntegrationOnceEnded => "integration.once_ended",
    /// A metered integration session began (NI-P4): `{session, kind, integration_id, thread, provider_session_id, expires_at}`.
    IntegrationSessionStarted => "integration.session_started",
    /// A running session's row moved: `{session, kind, live_stream_mode, controller, agent_paused}` as it is written
    /// again, `{session, frame_count}` as it is used.
    IntegrationSessionUpdated => "integration.session_updated",
    /// The member stopped a session from its chip: `{session, kind, thread, by}`.
    IntegrationSessionStopAsked => "integration.session_stop_asked",
    /// The hub began a session's stop at its provider: `{session, reason}`.
    IntegrationSessionStopping => "integration.session_stopping",
    /// A session's stop ended: `{session, state, reason, error}`.
    IntegrationSessionEnded => "integration.session_ended",
    /// A vault opened for a while was locked: `{integration_id, session, reason}`.
    IntegrationVaultLocked => "integration.vault_locked",
    /// A thread asked for access: `{request, thread, place, integration_id, profile, all_profiles, tier, asked_tier, blocking}`.
    IntegrationAccessRequested => "integration.access_requested",
    /// The member answered an access request: `{request, decision, by}`.
    IntegrationAccessResolved => "integration.access_resolved",
    /// A Git account was moved to an integration profile: `{git_account, profile, connection, integration_id, places}`;
    /// onto one the member had already, `{onto_existing: true, changed}` too (`changed` names `auth_state` where it is
    /// not checked yet by that).
    IntegrationGitMigrated => "integration.git_migrated",
    HubMoveSet => "workspace.hub_move_set",
    HubNodeSet => "workspace.hub_node_set",
    /// A move of the hub to another server finished.
    HubMoved => "workspace.hub_moved",
    /// This copy of the hub moved away and takes no more commands.
    HubDemoted => "workspace.hub_demoted",
    /// The hub was paused, resumed or turned off.
    HubStateSet => "workspace.hub_state_set",
    /// A rollout of a release to the fleet started, paused, resumed or was
    /// called off.
    FleetSet => "workspace.fleet_set",
    /// The hub's report moved a rollout on: `{version, state, wave}`.
    FleetProgressed => "workspace.fleet_progressed",
    /// What the hub updates by itself, when, or whether it downloads ahead
    /// changed: `{auto_update, schedule, auto_download}`.
    AutoUpdateSet => "workspace.auto_update_set",
    /// The update of the desktop app that runs the hub stands elsewhere:
    /// `{phase, version}`; or there is nothing to say of one: `{cleared:
    /// true}`. Never how far a download has come.
    DesktopUpdateSet => "workspace.desktop_update_set",
    /// The hub found a release it had not offered: `{version, channel,
    /// updates_hub, updates_nodes, interrupts_threads}`; or the one it
    /// offered is offered no more: `{version, cleared: true}`.
    UpdateAvailable => "workspace.update_available",
    /// A look for a release changed what the hub keeps of it with no release
    /// newly offered or gone (what taking the one on offer does, or the
    /// hub's own version): `{version, running}`, `version` null with none on
    /// offer.
    UpdateChecked => "workspace.update_checked",
    /// Another release channel is followed: `{release_channel}`.
    ReleaseChannelSet => "workspace.release_channel_set",
    /// How screens reach the hub changed, or the hub found its machine.
    ConnectionSet => "workspace.connection_set",
    /// The owner set who may use a vaulted card without asking (or let the
    /// policy go): `{secret, cleared}`, never a value.
    VaultPolicySet => "workspace.vault_policy_set",
    VaultLockSet => "workspace.vault_lock_set",
    /// The owner connected, changed or disconnected a password manager
    /// source, or the hub noted how its sync stands: `{id, change}`, never
    /// a value.
    VaultSourceChanged => "workspace.vault_source_changed",
    /// A node was paused, resumed or turned off. Turned off, it names the
    /// turns it ran, which the hub cuts.
    NodeStateSet => "node.state_set",
    /// A join or pairing token was made.
    EnrollmentMade => "token.made",
    EnrollmentRevoked => "token.revoked",
    /// A machine joined as a node with a token.
    NodeJoined => "node.joined",
    /// A screen paired as a device with a link.
    DeviceJoined => "device.joined",
    /// A screen showed a pairing link and waits for a member's approval.
    PairingRequested => "pairing.requested",
    /// A member let a waiting screen in.
    PairingApproved => "pairing.approved",
    /// A member turned a waiting screen away.
    PairingDenied => "pairing.denied",
    /// Nobody answered a waiting screen in time, or it went away.
    PairingEnded => "pairing.ended",
    SandboxProviderAdded => "sandbox_provider.added",
    SandboxProviderRemoved => "sandbox_provider.removed",
    SandboxProviderUpdated => "sandbox_provider.updated",
    /// The sandbox providers were put in a new order: the order heavy jobs
    /// try them in.
    SandboxProviderReordered => "sandbox_provider.reordered",
    /// The hub read another number of sandboxes active at a provider:
    /// `{provider, count}`.
    SandboxProviderCounted => "sandbox_provider.counted",
    SandboxStopped => "sandbox.stopped",
    /// A member woke a sleeping sandbox.
    SandboxWoken => "sandbox.woken",
    /// A node's Isolated VM was turned on or off, or its idle time, caps
    /// or network changed. Turned off, it names the VMs it ran, which stop.
    NodeVmSet => "node.vm_set",
    /// A member asked a node to stop one of its VMs.
    NodeVmStopAsked => "node.vm_stop_asked",
    /// A node said what its Isolated VM can do, or which VMs it has.
    NodeVmReported => "node.vm_reported",
    /// A node's computer use was turned on or off, or how its live frames
    /// or cursor are shown changed. The node is sent its settings again.
    NodeCuaSet => "node.cua_set",
    /// A machine's remote commands were turned on or off: `{enabled}`. The
    /// node is sent its settings again.
    NodeRemoteCommandsSet => "node.remote_commands_set",
    /// A machine's row from before `remote_commands` was always written was
    /// sent to devices again, once, saying it: `{enabled}`. Nothing about
    /// the machine changed.
    NodeRemoteCommandsResent => "node.remote_commands_resent",
    NodeFolderAccessSet => "node.folder_access_set",
    WorkspaceFolderAccessSet => "workspace.folder_access_set",
    /// A member asked a node's computer use to restart, to let its desktop
    /// go, or to stop one thread's use of it: `{control, thread}`.
    NodeCuaAsked => "node.cua_asked",
    /// A node said how its computer use stands: `{available, running,
    /// generation}`.
    NodeCuaReported => "node.cua_reported",
    /// How a machine's retention sweep is set changed
    /// (`node.retention_configure`): `{retention}`, what is set now. The
    /// node is sent its settings again.
    NodeRetentionConfigured => "node.retention_configured",
    /// A node said what its folder holds: `{total_bytes,
    /// reclaimable_bytes, automatic_enabled}`.
    NodeStorageReported => "node.storage_reported",
    /// Which of a Mac's folders are kept out of Spotlight changed
    /// (`node.spotlight_configure`): `{enabled, rev, extra_paths,
    /// keep_indexed_paths}`, the last two counted. The node is sent its
    /// settings again.
    NodeSpotlightConfigured => "node.spotlight_configured",
    /// A Mac said how its Spotlight exclusions stand: `{available, enabled,
    /// managed_count, error_count}`.
    NodeSpotlightReported => "node.spotlight_reported",
    /// Where new runs start was set, by a member or because the target it
    /// named could no longer take one.
    WorkspaceTargetSet => "workspace.target_set",
    /// Where a project's threads run was set.
    ProjectTargetSet => "project.target_set",
    /// Where a project's new discussions with Hive run was set, by a member
    /// or because the target it named could no longer take one.
    ProjectDiscussionTargetSet => "project.discussion_target_set",
    /// Where a thread runs was set.
    ThreadTargetSet => "thread.target_set",
    /// How a project's threads' Isolated VMs reach the network was set.
    ProjectVmNetworkSet => "project.vm_network_set",
    /// How a thread's Isolated VM reaches the network was set.
    ThreadVmNetworkSet => "thread.vm_network_set",
    /// What a thread's task may read on other nodes grew: Hive named it
    /// on a task, or the member let it read more (`thread.allow_paths`).
    ThreadPathsSet => "thread.paths_set",
    /// A model or harness a thread named went (its harness or the last
    /// account that served it was removed), and the thread names it no
    /// more: `{model, harness, granted_models, pruned, why, running}`.
    ThreadModelCleared => "thread.model_cleared",
    /// The node on the hub's own machine was named.
    HubLocalNodeSet => "workspace.local_node_set",
    /// Threads a record from before kept at the hub were moved to the node
    /// on the hub's machine.
    ThreadsMovedOffHub => "workspace.threads_moved_off_hub",
    /// Old records only: the personal channel is a channel row now.
    PersonalChannelSet => "workspace.personal_channel_set",
    /// Old records only.
    PersonalChannelChecked => "workspace.personal_channel_checked",
    /// How speech is written down changed: `{mode, local_model, provider,
    /// base_url, wire_format, model, key_ref, language}`. Never a key.
    DictationTranscriptionSet => "dictation.transcription_set",
    /// The cleanup model changed: `{enabled, harness, model, effort,
    /// prompt_default}`.
    DictationCleanupSet => "dictation.cleanup_set",
    /// A term was added, changed or removed: `{op, term}`.
    DictationVocabChanged => "dictation.vocab_changed",
    /// Terms were imported: `{mode, added, updated, skipped, total}`.
    DictationVocabImported => "dictation.vocab_imported",
    /// A local model was asked to be downloaded: `{model_id}`.
    DictationModelRequested => "dictation.model_requested",
    /// A local model was removed: `{model_id}`.
    DictationModelRemoved => "dictation.model_removed",
    /// How replies are read aloud changed: `{mode, local_model,
    /// local_voice, provider, base_url, wire_format, api_model, api_voice,
    /// key_ref}`. Never a key, never text.
    TtsConfigSet => "tts.config_set",
    /// A local speech model was asked to be downloaded: `{model_id,
    /// activate?}`.
    TtsModelRequested => "tts.model_requested",
    /// A local speech model was removed, or only its runner's install
    /// stopped: `{model_id, runner_only?}`.
    TtsModelRemoved => "tts.model_removed",
}

/// The caller-chosen id of a command, so a retry is harmless.
pub type CommandId = String;

/// What caused an event.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Cause {
    Command {
        id: CommandId,
    },
    /// The hub acting by itself as time passes.
    Tick,
}

/// One entry in the record's append-only history.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Event {
    /// The event's place in the history, counted from one.
    pub seq: u64,
    /// The revision the event belongs to. Every event of one command shares
    /// one revision.
    pub rev: Revision,
    pub at: Millis,
    pub actor: Actor,
    pub cause: Cause,
    pub kind: EventKind,
    /// The row the event is about.
    pub row: RowRef,
    /// What else there is to say, by kind of event.
    #[serde(default)]
    pub detail: Value,
}

/// How a filed item ended up.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FiledAs {
    /// A new item.
    New,
    /// It joined an existing item as a source. No new item was made.
    Merged,
    /// A new item that waits on an existing one.
    Queued,
    /// A new item that was dropped in favour of an existing one.
    Yielded,
}

/// What one of the owner's own plugins runs, read from the manifest text the
/// hub checked (`integration.plugin_check`) or keeps (`integration.catalog`'s
/// `plugins[]`, the owner's alone): shown before it is added and approved.
/// Its program and fixed arguments, the variables set on every run, its
/// install, its triggers, its sign-in and check steps (which run outside
/// the blocklists agents are held to), the files and variables each
/// profile adds, and what a call from another machine is allowed: the
/// hosts it may reach, the ports besides 443 and the helper programs it may
/// start.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PluginExecution {
    /// `cli`, `stdio_mcp` or `remote_mcp`.
    pub mode: String,
    /// The program; none for a hosted MCP server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// Arguments always passed first (`runtime.args`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
    /// A hosted MCP server's address (a bundle's first:
    /// `runtime.remote_mcp_servers`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_mcp_url: Option<String>,
    /// Every server's address of a bundle behind one sign-in
    /// (`runtime.remote_mcp_servers`), each sent that sign-in; empty for
    /// one server.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub remote_mcp_servers: Vec<String>,
    /// What the manifest gives each setup field a hosted server's address
    /// names in braces: an address says no host of its own there. A field it
    /// gives nothing is left out: the member's to type. Left out by a hub
    /// from before it was said.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub remote_mcp_values: Vec<PluginSetupValue>,
    /// The fixed headers sent to a hosted MCP server with every call
    /// (`runtime.remote_mcp_headers`), by name, their values as written: a
    /// manifest's own text, never a secret.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub remote_mcp_headers: std::collections::BTreeMap<String, String>,
    /// Variables set on every run (`runtime.env_overrides`).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub env_overrides: std::collections::BTreeMap<String, String>,
    /// What a way in sets on every run of its own profiles
    /// (`auth.providers[].env_overrides`), by the way's id: values too, as
    /// [`Self::env_overrides`] says its own. Their names are among
    /// [`Self::extra_envs`] as well, for a screen that reads only those.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub provider_env_overrides: std::collections::BTreeMap<String, std::collections::BTreeMap<String, String>>,
    /// Whether other machines may call it through its own: always, before
    /// the owner's switch on its connection (`#26009`); its manifest's
    /// `runtime.proxy_allowed` no longer decides it.
    pub proxy_allowed: bool,
    /// It is one machine's own (`execution_locality: local_host_only`): it
    /// runs on that machine as its own runs do, reached from elsewhere
    /// through it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub local_host_only: bool,
    /// It runs on a Mac alone (`execution_locality: macos_node_only`). Left
    /// out by a hub from before it was said.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub macos_node_only: bool,
    /// The files and folders of the machine's own it uses outside its own
    /// (`permissions.files`), as the manifest writes them. Left out by a hub
    /// from before it was said.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    /// What macOS has to permit it (`permissions.os_permissions`), by id:
    /// `full_disk_access`, `calendars`. Left out by a hub from before it was
    /// said.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub os_permissions: Vec<String>,
    /// Its machine's sandbox does not hold it: an MCP server whoever calls
    /// it, a command-line tool's triggers alone (its calls from another
    /// machine are held all the same). Never a hosted server, which no
    /// machine runs. Left out by a hub from before it was said, which says
    /// it of an MCP server by [`Self::local_host_only`] alone.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unconfined: bool,
    /// The hosts a run from another machine may reach
    /// (`permissions.network`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub network_hosts: Vec<String>,
    /// The ports besides 443 a run from another machine may reach on those
    /// hosts (`runtime.egress_ports`), in the manifest's order; a
    /// command-line tool's alone. Left out by a hub from before it was said.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub egress_ports: Vec<PluginEgressPort>,
    /// The programs of the machine's own a run from another machine may
    /// start besides its own (`runtime.exec_helpers`), by name; a
    /// command-line tool's alone. Left out by a hub from before it was said.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exec_helpers: Vec<String>,
    /// The local Unix sockets of the machine's own a run from another machine
    /// may connect to, on a Mac alone (`permissions.unix_sockets`), each its
    /// exact path as the manifest writes it (`/var/run/app.sock`,
    /// `~/.daemon/app.sock`); a command-line tool's alone. Left out by a hub
    /// from before it was said.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unix_sockets: Vec<String>,
    /// No call of it ever reaches the network, whatever profile it runs as:
    /// a machine that holds only such tools' calls lets it in. Left out where
    /// one may, and by a hub from before it was said.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub offline: bool,
    /// What installing it does; none: nothing is installed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub install: Option<PluginInstallPlan>,
    /// Each trigger and the arguments it runs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub triggers: Vec<PluginTriggerRun>,
    /// Its sign-in, check, sign-out, vault and extension steps: run for the
    /// owner's setup, held to neither of the blocklists agents are.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub setup: Vec<PluginSetupStep>,
    /// Files written into each profile's folder (`profiles.seed_files`), by
    /// their path in it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub seed_files: Vec<String>,
    /// More variables each run is given that hold no secret
    /// (`profiles.config_dir_env`, `.profile_env_var` under the
    /// `keychain_namespace` and `oauth_token_set` isolations alone,
    /// `.extra_dir_envs`, `.file_envs`, each field's and its port's), by
    /// name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extra_envs: Vec<String>,
    /// The variables its secrets reach a run in (`auth.secrets[].env`,
    /// `auth.vault.session_env`, `auth.oauth.token_env`), by name alone:
    /// their values stay in the keystore and are never said here.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub secret_envs: Vec<String>,
    /// What its manifest sets of each browser sign-in Pill makes for it
    /// (`auth.oauth`, `auth.remote_mcp_oauth`): what is added to the address
    /// opened, the scopes asked for and a hosted server's client. Left out for a way in
    /// that sets none of it, and by a hub from before it was said.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sign_ins: Vec<PluginSignIn>,
}

/// One port besides 443 a plugin's run from another machine may reach
/// (`runtime.egress_ports[]`): a port of the manifest's own (`port`), or the
/// one a profile gives beside a server's name (`port_field`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PluginEgressPort {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// The setup field that gives the port, by name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port_field: Option<String>,
    /// Every port the manifest itself gives that field, once each: its
    /// default, and what a way in or a choice sets it to. Never 443 or one
    /// a call from another machine is refused.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub default_ports: Vec<u16>,
    /// How it is held to TLS: `tls` or `smtp_starttls`.
    pub security: String,
}

/// What a plugin's manifest sets of one browser sign-in, as written. Its
/// client secret is never said, not even by name. Each is left out where
/// the manifest leaves it out.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PluginSignIn {
    /// The way in it belongs to, where there are several
    /// (`auth.providers[]`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    /// It signs in to a hosted MCP server (`remote_mcp_oauth`), whose
    /// addresses are found from it as it signs in; else at the addresses
    /// written here.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hosted: bool,
    /// The page the browser opens (`auth.oauth.authorize_url`), which may
    /// name setup fields in braces ([`Self::setup_values`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub authorize_url: Option<String>,
    /// Where the hosting machine asks for the code the member approves
    /// (`auth.oauth.device_url`): a device sign-in's, which has no
    /// [`Self::authorize_url`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_url: Option<String>,
    /// Where the sign-in's code, and the client's secret where it has one,
    /// are sent for the tokens (`auth.oauth.token_url`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_url: Option<String>,
    /// Where a device sign-in's token is sent as it is signed out
    /// (`auth.oauth.revoke_url`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revoke_url: Option<String>,
    /// What the manifest gives each setup field the values here name in
    /// braces. A field it gives nothing is left out: the member's to type.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub setup_values: Vec<PluginSetupValue>,
    /// The query parameters added to the authorization address
    /// (`extra_params`).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub extra_params: std::collections::BTreeMap<String, String>,
    /// The scopes it asks for: one entry for every level, or one a level
    /// offered. An entry of none: the manifest names none there, so the
    /// server grants its default or, for a hosted server, Pill asks for
    /// those the server's challenge names, else every one it lists.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scopes: Vec<PluginSignInScopes>,
    /// How a hosted server's client is got (`registration`): `dcr`, `cimd`
    /// or `byo_client`; none: found automatically.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub registration: Option<String>,
    /// The client's id, or the field that gives it (`{client_id}`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_id: Option<String>,
    /// The Client ID Metadata Document's address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cimd_url: Option<String>,
    /// Where the browser is sent back, or the field that gives it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub redirect_uri: Option<String>,
    /// How the client proves itself (`none`, `client_secret_post`,
    /// `client_secret_basic`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_endpoint_auth_method: Option<String>,
    /// What holds a Read-only grant (`tool_annotations`, `oauth_scopes`,
    /// `both`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_only_enforcement: Option<String>,
    /// A Read-only grant is refused where the server does not say what it
    /// granted.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub require_granted_scope: bool,
    /// The audiences a token may name besides the server's own address.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub token_audiences: Vec<String>,
    /// The hosts a hosted server's sign-in may use besides the server's own,
    /// from `permissions.network` (`IntegrationManifest::sign_in_hosts`): at
    /// one company's typed subdomain those written out whole, else each, a
    /// `*.` as it is written. Left out where there are none, and by a hub
    /// from before it was said.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sign_in_hosts: Vec<String>,
}

/// What a manifest gives one setup field that a hosted server's address, or
/// a sign-in's address or client, names in braces.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PluginSetupValue {
    /// As it is named in the braces: `host`, or `region.domain` for a part
    /// of the option chosen.
    pub name: String,
    /// The member picks one of `values` and no other; else `values` only
    /// fill the field in, and the member may type over them.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub chosen: bool,
    pub values: Vec<String>,
}

/// The scopes one sign-in asks for at a level.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PluginSignInScopes {
    /// `read_only`, `standard` or `admin`; none: every level.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<String>,
    pub scopes: Vec<String>,
}

/// One of a plugin's setup steps and what it runs.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PluginSetupStep {
    /// `login`, `test`, `test_cleanup`, `logout`, `vault_unlock`, or an
    /// extension's (`extension_pair`, `extension_verify`, ...).
    pub step: String,
    /// The way in it belongs to, where there are several
    /// (`auth.providers[]`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    /// The arguments it runs, after the program's own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
    /// An MCP server's check: the tool it calls (`test_mcp_tool`), its
    /// arguments as JSON in `args`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mcp_tool: Option<String>,
}

/// What installing one of the owner's plugins does (`install`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PluginInstallPlan {
    /// `github_release`, `npm`, `uv`, `cargo`, `brew_fallback`,
    /// `system_binary` or `remote_mcp`.
    pub strategy: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// The package installed, or the program looked for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub package: Option<String>,
    /// Each download, by platform, with the hash it is checked against.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub downloads: Vec<PluginDownload>,
    /// Bounds on its dependencies' versions (uv).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub constraints: Vec<String>,
    /// The Python its environment is made with, where its manifest pins one
    /// (uv, `install.python`): none for the default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub python: Option<String>,
}

/// One artifact a plugin's install downloads.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PluginDownload {
    pub platform: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
}

/// One trigger of a plugin's, and what it runs.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PluginTriggerRun {
    pub id: String,
    pub name: String,
    /// `poll`, `stream` or `mcp_poll`.
    pub kind: String,
    /// The arguments it runs (`command_args`); an `mcp_poll`'s, the tool it
    /// calls and what it passes it.
    pub args: Vec<String>,
    /// A poll's interval, in seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub every_secs: Option<u64>,
}

/// One kind of thing a plugin's new manifest changes of what its owner
/// approved (`integration.plugin_update`): the lines it adds and those it
/// takes away, as the manifest writes them; a line changed is one of each.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PluginChange {
    /// `mode`, `program` (with its fixed arguments), `server`, `network`,
    /// `other_machines`, `helpers`, `unix_sockets`, `files`, `levels`,
    /// `level_commands`, `blocked`, `triggers`, `install`, `variables`, `more_variables`,
    /// `secret_variables` (names alone), `setup` or `sign_ins`; or `other`:
    /// what else changed, each by its place in the manifest alone
    /// (`agent_hints.safety_notes`), all in `added`.
    pub what: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub added: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed: Vec<String>,
}

/// What updating an approved plugin to the file checked would do
/// (`integration.plugin_check`): said to the owner alone, never to a thread.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PluginUpdatePreview {
    /// The hash of the manifest in force now.
    pub installed_sha256: String,
    /// None: the file says what is in force already.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changes: Vec<PluginChange>,
    /// Why `integration.plugin_update` would refuse it, as its kept
    /// profiles are now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused: Option<String>,
}

/// What a command gives back besides the revision.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Output {
    Done,
    Created {
        row: RowRef,
    },
    Filed {
        /// The item the report now lives in.
        item: ItemId,
        how: FiledAs,
        /// The existing item it joined, waits on or yielded to.
        #[serde(default)]
        existing: Option<ItemId>,
        /// Open items on the same thing that nothing decided about.
        #[serde(default)]
        undecided: Vec<ItemId>,
    },
    /// The ask as the person will see it.
    Raised {
        ask: Box<Ask>,
    },
    /// A thread's registration: the revision it stands at, and whether
    /// this one wrote a new revision or only confirmed the last.
    Registered {
        thread: ThreadId,
        seq: u32,
        changed: bool,
        /// What the caller should know: what was changed to fit (a short
        /// description cut at a word), or that the thread is still finished
        /// and how to hold its kept focus paths again.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        note: Option<String>,
    },
    /// A change to the assistant's people, lines or rules: the audit entry
    /// that undoes it, and the row it made, if it made one.
    Audited {
        audit_id: crate::AuditId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        row: Option<RowRef>,
    },
    /// The command was fine and there was nothing to do.
    Skipped {
        reason: String,
    },
    /// Nothing had room; it waits in the queue.
    Queued {
        who: Runner,
        waits_for: Capacity,
        /// For a thread: the turn that waits.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        turn: Option<TurnId>,
    },
    /// It had room and started.
    Started,
    /// A message was queued for a thread (`thread.send`,
    /// `thread.send_attached`): how that thread stands, and how many
    /// messages wait there with it, the one its running turn takes aside.
    MessageQueued {
        message: String,
        thread_state: ThreadState,
        waiting: usize,
        /// What the sender does well to know: left out when the thread is at
        /// rest with nothing else waiting.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        note: Option<String>,
    },
    /// What `thread.queued_clear` took off a thread's queue, and how many
    /// messages wait there still.
    QueuedCleared {
        cleared: usize,
        remaining: usize,
        ids: Vec<String>,
    },
    /// A node's computer use was asked to restart, let its desktop go, or
    /// stop a thread's use of it. `queued_offline`: the node is away, and
    /// the hub gives it the order when it is back.
    CuaAsked {
        node: NodeId,
        #[serde(default)]
        queued_offline: bool,
    },
    /// A board command's result: the seq written, a claim's token, the
    /// next command to run.
    Board {
        board: crate::board::BoardOut,
    },
    /// A peer question was asked: its id, for the answer.
    PeerAsked {
        question: String,
    },
    /// The thread has an open ask that blocks it: it takes no turn until
    /// the ask is answered or withdrawn.
    Blocked {
        ask: AskId,
    },
    AnswerUsed,
    /// A wiki page was written: its slug and the version it is at now.
    WikiWritten {
        page: WikiPageId,
        slug: String,
        version: u32,
        /// The summary it landed with, when it is not what was sent: made
        /// from the page (none sent) or cut to fit.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        summary: Option<String>,
        /// What was done to the summary, said for the caller.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        note: Option<String>,
    },
    /// A wiki page split: the subpages made from its sections; the page
    /// itself as the overview of them (moved to its new slug, if any) or,
    /// with no overview (its parts took all of it), the slug archived and
    /// the live pages still linking to it; and the pages whose links were
    /// rewritten.
    WikiSplit {
        parts: Vec<crate::wiki::WikiSplitPage>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        overview: Option<crate::wiki::WikiSplitPage>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        archived: Option<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        relinked: Vec<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        inbound_links: Vec<String>,
    },
    /// Wiki pages moved: each page's old and new slug, and the slugs of the
    /// pages whose links to them were rewritten.
    WikiMoved {
        moved: Vec<crate::wiki::WikiMovedPage>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        relinked: Vec<String>,
    },
    /// `thread.rewind`: the version the thread goes on as, the message
    /// rewound to and its words (to say again), and what was done to the
    /// files.
    ThreadRewound {
        thread: ThreadId,
        version: u32,
        message_seq: u64,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        text: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        files: Vec<crate::transcript::MessageFile>,
        #[serde(default)]
        has_git_checkpoints: bool,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        restored: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        safety_ref: Option<String>,
        #[serde(default)]
        checkpoint_turns: u32,
        #[serde(default)]
        turns_without_checkpoints: u32,
        /// Messages that waited in its queue, set aside with the version.
        #[serde(default)]
        dropped_queued: u32,
    },
    /// `threads.settle_idle`: the listed threads it settled, in the order
    /// it settled them (their idle helpers, settled with them, not named),
    /// and their titles.
    ThreadsSettled {
        threads: Vec<ThreadId>,
        /// Each settled thread's title, where it has one: what a client
        /// that does not hold the row says it as.
        #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
        titles: std::collections::BTreeMap<ThreadId, String>,
    },
    /// An outward action recorded or changed. `updated`: an action there
    /// already was changed; false for a new one, and for a change that
    /// changed nothing (nothing written).
    OutwardAction {
        id: OutwardActionId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project: Option<ProjectId>,
        status: crate::outward::OutwardActionStatus,
        updated: bool,
    },
    /// A sidebar page published (`created`: a new one) or changed: where it
    /// sits, its slug, its live version and status.
    SidebarPage {
        id: SidebarPageId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project: Option<ProjectId>,
        slug: String,
        version: u32,
        status: crate::sidebar_page::SidebarPageStatus,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        created: bool,
    },
    /// One key of a sidebar page's store set: its own revision now (`0`:
    /// removed).
    SidebarPageStore {
        page: SidebarPageId,
        key: String,
        entry_rev: u64,
        /// Whose store: the View's (`page`), or the member's own (`member`).
        #[serde(default)]
        scope: crate::sidebar_page::SidebarPageStoreScope,
    },
    /// A sidebar page's dataset filled, or its attempt noted.
    SidebarPageDataset {
        page: SidebarPageId,
        name: String,
        state: crate::sidebar_page::SidebarPageDatasetState,
    },
    /// What a deliverable command did (`deliverable.*`).
    Deliverable {
        deliverable: crate::deliverable::DeliverableOut,
    },
    /// A media render as the hub keeps it after `media_render.*` (the
    /// hub's own commands, never the record's).
    MediaRender {
        render: Box<crate::media_render::MediaRenderJob>,
    },
    /// A decision recorded (`superseded`: the one it took the place of)
    /// or retracted.
    Decision {
        id: DecisionId,
        project: ProjectId,
        status: crate::decision::DecisionStatus,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        superseded: Option<DecisionId>,
    },
    /// A shared assistant note kept (`superseded`: the one it took the
    /// place of) or settled.
    AssistantNote {
        id: AssistantNoteId,
        scope: crate::assistant::AssistantNoteScope,
        status: crate::assistant::AssistantNoteStatus,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        superseded: Option<AssistantNoteId>,
    },
    /// A picture a project's wiki keeps: its id, how a page names it
    /// (`uri`) and a Markdown picture of it to paste, what it is, its size,
    /// its bytes' SHA-256 and its file name. `existing`: the wiki had these
    /// bytes already, and this is that asset.
    WikiAsset {
        id: WikiAssetId,
        uri: String,
        markdown: String,
        media_type: String,
        size: u64,
        sha256: String,
        filename: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        existing: bool,
    },
    /// A Hive Review: the Hive thread it runs in, and whether this call
    /// started it (false: one was already under way there).
    WikiReview {
        thread: ThreadId,
        started: bool,
    },
    /// A join or pairing token was made. The token itself is added by the
    /// hub to the first answer alone; the record never holds it.
    Enrollment {
        enrollment: EnrollmentId,
        what: crate::places::EnrollKind,
        expires_at: Millis,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        multi: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_uses: Option<u32>,
        /// The token, once.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        token: Option<String>,
        /// For a pairing link: the link, and the hub's key in it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        url: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hub_key: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        via: Option<crate::places::Via>,
        /// For a machine: how to install pill there, and the command it
        /// joins with.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        install: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        join: Option<String>,
        /// For a move of the hub: the folder its snapshot is made in and
        /// taken from, named in both commands (`snapshot export` and
        /// `move-in`), relative to the home folder on each machine.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        snapshot_folder: Option<String>,
    },
    /// An Agent-Managed node was detached and revoked: what is left to do
    /// (its server, still at its provider) in words.
    AgentNodeDetached {
        node: crate::ids::NodeId,
        reminder: String,
    },
    /// A check-in ledger was set, with what was changed to fit: text cut
    /// at a word (`adjusted`), holds left out (`skipped`), and holds it
    /// kept that meant nothing any more let go of (`pruned_holds`, their
    /// items), never the whole call refused for them. A call with none of
    /// these is `Done`.
    LedgerSet {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        adjusted: Vec<LedgerAdjusted>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        skipped: Vec<LedgerSkipped>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pruned_holds: Vec<ItemId>,
    },
    /// What `item.batch` did, item by item: a refused item never undoes
    /// another. `warnings`: what of the call was cut to fit or ignored.
    Batched {
        action: String,
        attempted: u32,
        succeeded: u32,
        failed: u32,
        results: Vec<BatchResult>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        warnings: Vec<String>,
    },
    /// A picture was uploaded: where the hub keeps it, for an icon.
    Picture {
        at: String,
    },
    /// A file was uploaded for a message to carry: what the hub keeps of
    /// it, by the id `thread.send_attached` names it with.
    Attachment {
        id: AttachmentId,
        name: String,
        mime: String,
        size: u64,
        class: crate::assistant::AttachmentClass,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        width: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        height: Option<u32>,
    },
    /// Vocabulary imported: how many terms were added, changed and
    /// skipped, and how many there are now.
    VocabImported {
        added: usize,
        updated: usize,
        skipped: usize,
        total: usize,
    },
    /// A thread started a sign-in: the link the member opens to finish it.
    SignInLink {
        account: String,
        link: String,
        lapses_at: Millis,
        /// The code the person enters on the provider's page, for a
        /// sign-in with a code. Not a secret: it is shown to be typed.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        code: Option<String>,
    },
    /// `integration.install` (Wave B): whether the integration's program is
    /// on its machine at the version its manifest pins, newly or already;
    /// `error` why not. Never recorded.
    IntegrationInstalled {
        ok: bool,
        installed: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        version: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    /// `integration.profile_secret_set` and `integration.profile_import`: the
    /// secrets now kept for the profile on its machine, by the manifest's
    /// names; never a value.
    IntegrationSecretsSaved { ok: bool, saved_keys: Vec<String> },
    /// `integration.profile_secret_import`: the secrets the profile's
    /// machine read itself from an app signed in there and now keeps, by
    /// the manifest's names, and the account's name as that app shows it;
    /// never a value.
    IntegrationSecretImported {
        ok: bool,
        saved_keys: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account_label: Option<String>,
    },
    /// `integration.local_signin_detect`: whether the built-in's own CLI or
    /// app is signed in on the machine, whose it is and the way in it would
    /// use; never a secret or a path.
    IntegrationLocalSigninDetected {
        found: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        source_label: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account_hint: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        provider_hint: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        detail: Option<crate::integrations_exec::LocalSigninDetail>,
    },
    /// `integration.profile_local_signin_adopt`: whether that sign-in is now
    /// the profile's, its live check passed; else why not, in plain words,
    /// with the profile as it was.
    IntegrationLocalSigninAdopted {
        ok: bool,
        saved_keys: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account_label: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    /// `integration.profile_local_signin_cancel`: whether that press was
    /// stopped; not where the profile had its sign-in already.
    IntegrationLocalSigninCancelled { stopped: bool },
    /// `integration.profile_secret_clear`: the secrets it kept that were
    /// forgotten, by the manifest's names.
    IntegrationSecretsCleared { ok: bool, cleared_keys: Vec<String> },
    /// `integration.profile_test`: the host's check of a profile's sign-in;
    /// `summary` what passed, `error` why it did not.
    IntegrationTested {
        ok: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        summary: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    /// `integration.plugin_check` (§5.3): what one of the owner's own
    /// plugin files would add, once its machine read it and the hub checked
    /// it in full. `plugin_kind` is `"cli"` or `"mcp"` (never `kind`: the
    /// tag of this answer). Never recorded.
    IntegrationPluginChecked {
        id: String,
        name: String,
        plugin_kind: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        category: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        subcategory: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        program: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        summary: Option<String>,
        /// Its real path on that machine.
        file: String,
        /// `sha256:<hex>` of the manifest text checked: passed back to
        /// `integration.plugin_add`, which refuses a file that changed
        /// since. Left out by a hub from before it.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        manifest_sha256: String,
        /// What it runs, for the owner to read before adding it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        execution: Option<Box<PluginExecution>>,
        /// The SVG its `icon` names, checked, for the owner to see before
        /// adding it. Left out when it names none (the default icon shows).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        icon_svg: Option<String>,
        /// What it changes, where it is the file of a plugin approved
        /// already: what `integration.plugin_update` would do.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        update: Option<Box<PluginUpdatePreview>>,
    },
    /// `integration.plugin_add`: the plugin kept by the hub, in test
    /// (`state: "test"`): no agent may use it until the owner approves it.
    IntegrationPluginAdded { id: String, state: String },
    /// `integration.plugin_approve`: agents may use it where the owner
    /// gives it access (`state: "ok"`).
    IntegrationPluginApproved { id: String, state: String },
    /// `integration.plugin_remove`: gone from the hub, its connection with
    /// it; its files left on its machine.
    IntegrationPluginRemoved { id: String },
    /// `integration.plugin_update`: the plugin in force as its file says now
    /// (`manifest_sha256`), its connection, profiles, access and secrets as
    /// they were, and what that changed.
    IntegrationPluginUpdated {
        id: String,
        state: String,
        manifest_sha256: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        changes: Vec<PluginChange>,
    },
    /// `integration.owner_step`: one of the manifest's own setup commands
    /// run for the owner on the profile's machine, what it printed scrubbed
    /// of every secret there.
    IntegrationOwnerStep {
        ok: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stdout: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stderr: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        exit_code: Option<i32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    /// `integration.owner_step_start` (§15.3): a live sign-in session
    /// started on the profile's machine, under the hub's id. Never recorded.
    IntegrationOwnerStepStarted { session_id: String },
    /// `integration.owner_step_poll`: what the session printed since the
    /// poll's `after_seq`, scrubbed of every secret on its machine, what was
    /// found in it so far (a code, its `https` page, a QR), and how it
    /// stands (`running`, `done`, `failed`, `expired`, `cancelled`).
    IntegrationOwnerStepEvents {
        session_id: String,
        state: crate::integrations_exec::OwnerStepSessionState,
        seq: u64,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        chunks: Vec<crate::integrations_exec::OwnerStepChunk>,
        /// On the heap: every future that holds an `Output` would grow
        /// with what a sign-in may show (`way_in::future_sizes`).
        #[serde(default)]
        parsed: Box<crate::integrations_exec::OwnerStepParsed>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        exit_code: Option<i32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    /// `integration.wallet_update`: a wallet's card or account as its
    /// machine now has it, its number never in it (brand, last four,
    /// expiry, nickname, default).
    IntegrationWalletUpdated { profile_id: String, payment_method: Value },
    /// `integration.spend_check`: where a spend request stands now at its
    /// provider, and whether that settled the ask that names it.
    IntegrationSpendChecked {
        spend_request_id: String,
        approval_status: String,
        settled: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ask_id: Option<String>,
    },
    /// `integration.pr_refresh` (`NI-W2`): a pull request's snapshot as its
    /// forge says it now (`snapshot`, `PullRequestSnapshotV1`), and the
    /// revision of its deliverable that holds it: a new one when it
    /// `changed`, else the head as it was. Never a token.
    IntegrationPrSnapshot { deliverable: DeliverableId, revision: DeliverableRevisionId, revision_number: u64, changed: bool, snapshot: Value },
    /// `integration.pr_action` (`NI-W2`): a pull request approved, sent
    /// back with changes asked for, or merged at its forge as the member;
    /// its deliverable's revision after (when the snapshot was fetched
    /// again), the outward action that records it, whether the ask that
    /// pins it was `settled`, and a merge's commit where the forge said one.
    IntegrationPrAction {
        action: String,
        ok: bool,
        deliverable: DeliverableId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        revision: Option<DeliverableRevisionId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        revision_number: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        outward_action: Option<OutwardActionId>,
        settled: bool,
        #[serde(default)]
        merge_sha: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        snapshot: Option<Value>,
    },
    /// `integration.secret_lease_unlock` / `_lock` / `_revoke`: where a
    /// `secret_lease` part's vault and lease stand now. Never a secret.
    SecretLeaseVaultState {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ask: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        part: Option<String>,
        vault_state: crate::ask::VaultLockState,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        vault_unlocked_until: Option<Millis>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lease_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lease_status: Option<crate::ask::SecretLeaseStatus>,
        /// How many leases a lock or revoke ended.
        #[serde(default)]
        revoked: u32,
    },
    /// `integration.owner_step_cancel`: the session called off, its
    /// program's whole process group ended (`cancelled`), or it had ended.
    IntegrationOwnerStepCancelled { session_id: String, cancelled: bool },
    /// `integration.owner_step_input`: the owner's answer, or the code he
    /// pasted, handed to the session on its machine, never the answer
    /// itself. Never recorded.
    IntegrationOwnerStepInputAccepted { session_id: String },
    /// `integration.remote_mcp_oauth_start` (Bridge 2): a hosted MCP
    /// server's sign-in started by the hub: the address the member opens,
    /// where the browser comes back (`callback_mode` `hub`: the hub's own
    /// `/oauth/remote-mcp/callback`; `paste`: an address the manifest pins,
    /// pasted back; `bounce`: the static page of the app the member uses,
    /// which hands the return to its waiting tab), and how long the flow is kept. Never recorded.
    IntegrationRemoteMcpOauthStarted { flow_id: String, authorize_url: String, redirect_uri: String, callback_mode: String, expires_in_secs: u64 },
    /// `integration.remote_mcp_oauth_poll` / `_finish`: how the flow stands
    /// (`pending`, `expired`, `done`); once `done`, how many tools the
    /// server listed to the hub's own check, and the profile signed in.
    IntegrationRemoteMcpOauth {
        flow_id: String,
        state: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tool_count: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        profile: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        integration: Option<String>,
        /// While `pending`, on a hub that catches returns: how its catchers
        /// stand ([`crate::client::OauthCaptureSaid::state`]).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        capture: Option<String>,
    },
    /// `integration.remote_mcp_oauth_cancel`: the flow forgotten
    /// (`cancelled`), or it was gone already.
    IntegrationRemoteMcpOauthCancelled { flow_id: String, cancelled: bool },
    /// The answer was not used. `asked_again` says whether the part went
    /// back to the person.
    AnswerNotUsed {
        reason: String,
        asked_again: bool,
    },
    /// Several asks answered in one step: how many, and the ones left for
    /// the member to answer one by one (a draft that goes outside, or a
    /// deletion).
    Batch {
        answered: u32,
        left: u32,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        left_asks: Vec<AskId>,
    },
    /// The member's yes finished more than one setting a thread asked
    /// for that the hub does (`hub_finishes`): what each gave back that he
    /// is to see (a one-time token, a pairing link), in order, and why any
    /// it could not finish was refused. Given to him alone, in his answer.
    Several {
        outputs: Vec<Output>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        refused: Vec<String>,
    },
    /// Drafts split back out of a merged ask, each into its own ask.
    Split {
        asks: Vec<AskId>,
    },
    /// A message on a channel, recorded and to go out now (`channel.send`):
    /// the channel, the address it goes to, who that is, and how it is
    /// written there. The hub sends it once, on this answer; a repeat of
    /// the command is never sent again.
    ChannelSent {
        channel: String,
        to: ChannelAddress,
        /// The contact it goes to; none when it goes to the member.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        contact: Option<ContactId>,
        /// Their style there, else the channel's, else `texting`.
        style: ChannelStyle,
        /// Their voice there, where the plugin lists voices.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        voice: Option<String>,
        messages: Vec<String>,
        /// The provider's id of the message it answers, where the plugin
        /// threads replies.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reply_to: Option<String>,
        /// Tappable choices on its last message, where the plugin shows
        /// buttons.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        choices: Vec<String>,
        /// The provider's ids of what went out, in order, once the hub
        /// sent it: what `channel.edit` and `channel.unsend` name. Never
        /// in the record's own answer.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        message_ids: Vec<String>,
    },
    /// A message the member texted his assistant on the In-app channel
    /// (`channel.in_app_send`): the thread it went to, the id it is known
    /// by there and when.
    ChannelInAppSent {
        channel: String,
        thread: ThreadId,
        message_id: String,
        at: Millis,
    },
    /// A reaction on a channel, recorded and to go out now
    /// (`channel.react`): the channel, whose message, and the emoji. The
    /// hub sends it once, on this answer.
    ChannelReacted {
        channel: String,
        to: ChannelAddress,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        contact: Option<ContactId>,
        message_id: String,
        emoji: String,
    },
    /// A request that someone share their location (`channel.location_request`),
    /// recorded and to go out now. The hub sends it once, on this answer.
    ChannelLocationRequested {
        channel: String,
        to: ChannelAddress,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        contact: Option<ContactId>,
    },
    /// A message the thread sent, given new words (`channel.edit`),
    /// recorded and to go out now. The hub sends it once, on this answer.
    ChannelEdited {
        channel: String,
        to: ChannelAddress,
        message_id: String,
        text: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        choices: Vec<String>,
    },
    /// A message the thread sent, to be taken back (`channel.unsend`),
    /// recorded and to go out now. The hub sends it once, on this answer.
    ChannelUnsent {
        channel: String,
        to: ChannelAddress,
        message_id: String,
    },
    /// What the member is shown to pair a channel (`channel.pair_start`):
    /// `link`, `code` or `qr` and its value, with a copyable code beside
    /// it where there is one. Never a secret.
    ChannelPairing {
        channel: String,
        show: Box<PairingShow>,
    },
    /// How pairing a channel ended (`channel.pair_finish`, and
    /// `channel.pair_cancel`): paired or not, and what pairing found out,
    /// kept on the channel.
    ChannelPaired(Box<ChannelPaired>),
    /// What `channel.check` found: how the channel would be with what was
    /// pasted, never kept. `ok` exactly when there is no `error_kind`.
    ChannelChecked(Box<ChannelChecked>),
    /// The in-flight consults a `consult.cancel` stopped: only those this
    /// call cancelled (none when nothing it names was running, or it had
    /// settled first), by their ids.
    ConsultCancelled {
        cancelled: Vec<String>,
    },
    /// The consult a `consult.pause` paused, by its id: its node stopped
    /// its turn and kept its session, and it settled as paused. Any other
    /// way it went is refused, never answered with this.
    ConsultPaused {
        consult_id: String,
    },
    /// A typed secret kept in the vault (`secret.save`, an intake form):
    /// its name, version and safe metadata, never its value.
    SecretKept {
        name: String,
        version: u64,
        secret_kind: crate::vault::SecretKind,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<Value>,
    },
    /// A vaulted secret let go (`secret.delete`): whether one was kept.
    SecretDeleted {
        name: String,
        gone: bool,
    },
    /// A one-use secret intake link (`secret.intake_link`): sent to the
    /// owner, opened once, until `expires_at`.
    SecretIntakeLink {
        /// The link; for a card's share (`mode: card_approve`), which answers
        /// as the owner, a placeholder the hub puts the link in place of on
        /// its way to the owner's own chat alone.
        url: String,
        name: String,
        expires_at: Millis,
    },
    /// A vaulted TOTP key's current code (`secret.totp_code`), never the key.
    TotpCode {
        name: String,
        code: String,
        valid_for_secs: u64,
    },
    /// A vaulted card's field typed into a page (`secret.card_fill`): its
    /// last four alone.
    CardFilled {
        ok: bool,
        card: String,
        field: crate::vault::CardField,
        last4: String,
    },
    /// A vaulted login's field typed into a page (`secret.login_fill`):
    /// which, never its value.
    LoginFilled {
        ok: bool,
        login: String,
        field: crate::vault::LoginField,
    },
    /// What `vault.source_probe` found: each manager, where, and whether
    /// it is ready. No value in it.
    VaultSourcesProbed {
        found: Vec<crate::vault::ProviderProbe>,
    },
    /// A vault source connected or changed (`vault.source_add`,
    /// `vault.source_update`): its id.
    VaultSourceKept {
        id: String,
    },
    /// A vault source disconnected (`vault.source_delete`): how many of
    /// its items went with it.
    VaultSourceDeleted {
        id: String,
        items_dropped: u32,
    },
    /// What a source's sync did (`vault.source_sync`): counts alone.
    VaultSynced {
        id: String,
        pulled: u32,
        changed: u32,
        conflicts: u32,
        tombstoned: u32,
        pushed: u32,
        failed: u32,
        /// A fixed short code when it could not run (`machine_away`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    /// A synced item's conflict settled (`vault.conflict_resolve`).
    VaultConflictResolved {
        name: String,
        resolution: crate::vault::ConflictResolution,
    },
    /// What came of taking an item again from its manager
    /// (`vault.item_retake`).
    VaultItemRetaken {
        name: String,
        outcome: crate::vault::RetakeOutcome,
        /// A fixed short code, as `vault_synced` has, when the manager could
        /// not be asked (`failed`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    /// How the Vault password stands (`vault.lock_status`).
    VaultLock {
        enabled: bool,
        channels_may_unlock: bool,
        /// Whether the Settings unlock given still holds, and until when.
        settings_unlocked: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        settings_expires_at: Option<Millis>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        enabled_at: Option<Millis>,
        /// When the password or the recovery key last changed.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rotated_at: Option<Millis>,
    },
    /// The vault locked with a password (`vault.password_enable`): the
    /// recovery key, told this once, and Settings unlocked.
    VaultPasswordEnabled {
        ok: bool,
        recovery_key: crate::vault::OneTimeSecret,
        migrated: u32,
        /// How many of the owner's items stay unlocked: the hub signs in
        /// with them itself, or keeps their name for its own (`lease:`).
        exempt_count: u32,
        /// Whether the workspace's own word of it is still to be written:
        /// the vault is locked all the same.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        record_behind: bool,
        settings_token: crate::vault::OneTimeSecret,
        settings_expires_at: Millis,
    },
    /// The Vault password changed (`vault.password_change`), with the new
    /// recovery key when one was made.
    VaultPasswordChanged {
        ok: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        recovery_key: Option<crate::vault::OneTimeSecret>,
    },
    /// The Vault password turned off (`vault.password_disable`).
    VaultPasswordDisabled {
        ok: bool,
        migrated: u32,
        /// As on [`Output::VaultPasswordEnabled`]: turned off all the same.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        record_behind: bool,
    },
    /// `vault.password_set_options`.
    VaultPasswordOptions {
        ok: bool,
        channels_may_unlock: bool,
    },
    /// Settings unlocked (`vault.settings_unlock`) for the screen that asked.
    VaultSettingsUnlocked {
        ok: bool,
        settings_token: crate::vault::OneTimeSecret,
        expires_at: Millis,
    },
    /// `vault.settings_lock`.
    VaultSettingsLocked {
        ok: bool,
    },
    /// An ask's part answered with the Vault password, or said no to
    /// (`vault.unlock_for_ask`): until when its thread may use the item.
    VaultUnlockedForAsk {
        ok: bool,
        ask: crate::ids::AskId,
        part: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        unlocked_until: Option<Millis>,
    },
    /// A check-in policy set (`project.set_check_in_policy`) whose new lane
    /// limits some lanes already hold more claims than: each such lane,
    /// with what the caller sees of it. Otherwise it answers `done`.
    CheckInPolicy {
        over_limit_lanes: Vec<OverLimitLane>,
        note: String,
    },
    /// An outcome handover (`outcome.hand_over`) where visible open Hive
    /// threads remained on that outcome as its prior keeper or linked via
    /// `outcomes`: each stays open until told to stand down or archived.
    /// Otherwise `outcome.hand_over` answers `done`.
    OutcomeHandedOver {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<ThreadId>,
        to: ThreadId,
        superseded_threads: Vec<ThreadId>,
        note: String,
    },
}

/// A lane holding more claimed items than the limit just set for it
/// (`Output::CheckInPolicy`): how many, its limit, and the claimed items
/// in it the caller sees (at most 16, by id).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct OverLimitLane {
    pub lane: String,
    pub active: u32,
    pub limit: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<ItemId>,
}

/// How pairing a channel ended, or stands (`Output::ChannelPaired`). Read
/// from a hub that says no `state`, it is `paired` when paired, else
/// `waiting`.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct ChannelPaired {
    pub channel: String,
    pub paired: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member_address: Option<ChannelAddress>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub own_address: Option<ChannelAddress>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// One of [`PAIRING_STATES`]: `waiting`, `paired`, `expired`,
    /// `voided`, `cancelled` or `failed`.
    #[serde(default = "waiting")]
    pub state: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Where the member opens a chat with the channel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat_url: Option<String>,
}

impl<'de> Deserialize<'de> for ChannelPaired {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Said {
            channel: String,
            paired: bool,
            #[serde(default)]
            member_address: Option<ChannelAddress>,
            #[serde(default)]
            own_address: Option<ChannelAddress>,
            #[serde(default)]
            label: Option<String>,
            #[serde(default)]
            state: Option<String>,
            #[serde(default)]
            reason: Option<String>,
            #[serde(default)]
            chat_url: Option<String>,
        }
        let said = Said::deserialize(d)?;
        let state = said.state.unwrap_or_else(|| if said.paired { "paired".to_owned() } else { waiting() });
        Ok(ChannelPaired { channel: said.channel, paired: said.paired, member_address: said.member_address, own_address: said.own_address, label: said.label, state, reason: said.reason, chat_url: said.chat_url })
    }
}

/// What `channel.check` found (`Output::ChannelChecked`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ChannelChecked {
    pub ok: bool,
    /// `ok`, `degraded`, `needs_setup`, `failing` or `invalid`.
    pub state: String,
    /// One of [`CHECK_ERROR_KINDS`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_kind: Option<String>,
    /// In plain words, at most 240 characters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Raw words beside the reason (a status, the provider's own).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// Required fields left blank.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing: Vec<String>,
    /// The fields the trouble is with.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub invalid: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conflict: Option<ChannelConflict>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_after_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub own_address: Option<ChannelAddress>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tier: Option<crate::tier::PluginTier>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<AccountLine>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat_url: Option<String>,
}

fn waiting() -> String {
    "waiting".to_owned()
}

/// How pairing a channel stands (`ChannelPaired::state`).
pub const PAIRING_STATES: [&str; 6] = ["waiting", "paired", "expired", "voided", "cancelled", "failed"];

/// What `channel.check` may say went wrong (`ChannelChecked::error_kind`).
pub const CHECK_ERROR_KINDS: [&str; 8] = ["missing_fields", "auth_failed", "invalid_settings", "conflict_in_use", "rate_limited", "unreachable", "provider_error", "plugin_failed"];

/// What a channel's keys or line are in use by already: another program
/// (`other_program`), or another channel of the workspace (`channel`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ChannelConflict {
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
}

/// One line an account can send from, as `channel.check` found it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AccountLine {
    pub address: String,
    /// The kind of address (`phone`).
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Others share it (a provider's shared number).
    #[serde(default)]
    pub shared: bool,
    /// `active`, `pending`, `suspended` or `unknown`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    /// The workspace's channel on this line already, if one is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub in_use_by: Option<String>,
}

/// What the member is shown to pair a channel: `link`, `code` or `qr`
/// (the value is what the QR encodes), and a copyable code beside it
/// (`/start <token>`) where there is one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PairingShow {
    pub kind: String,
    pub value: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    /// Where the member sends it: a phone number, an `@username` or an
    /// email address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    /// When it runs out, in ms since the epoch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<i64>,
    /// How long it still holds, in ms, as answered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ttl_ms: Option<u64>,
}

/// A command that was applied.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Applied {
    /// The workspace revision after the command.
    pub revision: Revision,
    pub events: Vec<Event>,
    pub output: Output,
    /// True when this command id had been applied before and this is the
    /// first result again.
    #[serde(default)]
    pub replayed: bool,
}

/// A row the caller expected at one revision, as it is now.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Current {
    pub row: RowRef,
    /// Zero when the row does not exist.
    pub rev: Revision,
    #[serde(default)]
    pub now: Option<AnyRow>,
}

/// A command that was refused. Nothing changed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema, thiserror::Error)]
#[serde(tag = "why", rename_all = "snake_case")]
pub enum Rejected {
    #[error("a row is not at the revision the caller saw")]
    Expect { current: Vec<Current> },
    #[error("`{command}` is not built yet")]
    NotYet { command: String },
    #[error("{row} does not exist")]
    NotFound { row: RowRef },
    #[error("{row} already exists")]
    Exists { row: RowRef },
    #[error("{}", members_only_words(command))]
    MembersOnly { command: String },
    #[error("`{command}` is the hub's alone")]
    HubOnly { command: String },
    #[error("not allowed: {reason}")]
    NotAllowed { reason: String },
    /// An answer sent from a push notification's buttons, to an ask that
    /// shows pinned deliverables: it is answered where they can be seen. A
    /// client tells it by its kind alone (`pinned_push`), never its words;
    /// a hub from before it said `not_allowed` with the same reason.
    #[error("{reason}")]
    PinnedPush { reason: String },
    /// A model is run by a harness that has a name for it. More than one
    /// could run this model and none was named, or the one named cannot.
    /// `harnesses` is empty where none could.
    #[error("{}", harness_needed_words(model, harnesses))]
    HarnessNeeded {
        model: String,
        harnesses: Vec<String>,
    },
    /// The thread's role does not let it. `role` is empty for a thread
    /// with no role, and where the role is withheld: the refusal turns on a
    /// sealed target the caller cannot see. A member changes what a role may
    /// do.
    #[error("{reason}; what a role may do is a member's to change")]
    RoleMayNot {
        #[serde(default)]
        role: Option<RoleId>,
        reason: String,
    },
    /// There is no room for it now: what is full, and the reason in
    /// words. It may be tried again later.
    #[error("{reason}")]
    Full { capacity: Capacity, reason: String },
    #[error("{reason}")]
    Invalid { reason: String },
    #[error("the ask cannot be answered as written")]
    AskRefused { parts: Vec<PartRefusal> },
    /// One part's yes could not be made, in an ask whose changes are made
    /// together or not at all: nothing was answered and nothing made.
    /// `part` is that part's id in the ask, so a client says why on it and
    /// on no other, by the kind (`ask_part`), never by the words. A hub
    /// from before it said `conflict` with the same reason.
    #[error("{reason}")]
    AskPart { part: String, reason: String },
    #[error("{reason}")]
    Conflict { reason: String },
    /// An item another thread holds the live claim of (HM-3): final for
    /// this caller, never to be retried while the lease runs. `code` is
    /// always `claim_conflict`; `holder_state` is `running`, `idle` or
    /// `parked`; `dispatched` is `auto` (the hub started the holder for the
    /// item) or `manual`; `retry` is always false. Only to a caller that
    /// sees the holder: one that does not (across a sealed wall, or held by
    /// the assistant from it) is refused with a plain `conflict`, saying
    /// only that another thread holds it, until when, and not to retry.
    #[error("{item} is claimed by {holder} ({holder_state}, dispatched {dispatched}) until {lease_until}. Do not retry; take another item or thread_ask_peer {holder}")]
    ClaimConflict {
        code: ClaimConflictCode,
        item: ItemId,
        holder: ThreadId,
        holder_state: ClaimHolderState,
        dispatched: ClaimDispatch,
        lease_until: Millis,
        retry: bool,
    },
    /// A wiki write named a version the page is no longer at: the page as
    /// it is now, to merge with and write again at `version`.
    #[error("the wiki page `{slug}` is at version {version}, not the one you read: merge your change into what it says now (given here) and write again with `expected_version: {version}`")]
    WikiConflict {
        slug: String,
        version: u32,
        title: String,
        summary: String,
        body: String,
    },
    /// A wiki write to a slug whose page is archived: nothing was written.
    /// Unarchive the page first, or write under another slug.
    #[error("the wiki page `{slug}` is archived; unarchive it first (`wiki_unarchive`), or write under another slug")]
    WikiArchived { slug: String, title: String, version: u32 },
    /// Narrowing a reach would leave out these threads, bound to the
    /// resource and none running on it: sent again with `force`, each is
    /// unbound and told.
    #[error("{reason}")]
    Stranded { reason: String, threads: Vec<ThreadId> },
    #[error("project {project} is {state:?}: it starts nothing that is not kept")]
    ProjectHeld {
        project: ProjectId,
        state: ProjectState,
    },
    #[error("command id `{id}` was already used for a different command")]
    IdReused { id: CommandId },
    #[error("the store failed: {error}")]
    Failed { error: String },
    /// A board command refused for one of the board's fixed reasons, with
    /// at most two commands that get the caller out.
    #[error("{message}")]
    Board {
        reason: crate::board::BoardReason,
        message: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        next: Vec<String>,
        /// For `rate_limited`: milliseconds until a post is let through.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        retry_after: Option<u64>,
    },
    /// Nothing is set up to run it: no harness added and no account
    /// connected (and no default model). `needs` names what to set up
    /// first (`harness`, `account`), in that order; nothing was made.
    #[error("{reason}")]
    NotSetUp { needs: Vec<String>, reason: String },
    /// A rewind's files changed outside the thread since it last did: none
    /// was put back. Asked again with `confirm_conflicts`, they are.
    #[error("{reason}")]
    RewindConflicts { paths: Vec<String>, reason: String },
    #[error("{reason}")]
    KeyRefused {
        field: String,
        reason: String,
        retry_later: bool,
    },
    /// A `secret` part's value pasted under a name a secret is kept under
    /// already, without `replace`: nothing was written. The member picks
    /// it as saved, or says `replace` to write over it. `owner`: who the
    /// one kept is kept for (`workspace`, `project:<id>`), when a `secret`
    /// part's answer kept it new. Said to the member answering alone.
    #[error("{reason}")]
    SecretExists {
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        owner: Option<String>,
        reason: String,
    },
}

/// A claim conflict's `code`: always `claim_conflict`, said beside its
/// `why` so a caller reading either stops. One value, so it costs nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ClaimConflictCode {
    #[default]
    ClaimConflict,
}

/// What the thread holding a claim is doing: `running` (a turn runs or
/// waits for room), `idle` (between turns) or `parked` (set aside).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ClaimHolderState {
    Running,
    Idle,
    Parked,
}

/// Who put a claim's holder on its item: `auto`, the hub, starting a
/// worker for it; `manual`, anyone else.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ClaimDispatch {
    Auto,
    Manual,
}

impl std::fmt::Display for ClaimHolderState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            ClaimHolderState::Running => "running",
            ClaimHolderState::Idle => "idle",
            ClaimHolderState::Parked => "parked",
        })
    }
}

impl std::fmt::Display for ClaimDispatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            ClaimDispatch::Auto => "auto",
            ClaimDispatch::Manual => "manual",
        })
    }
}

/// Why a member's command was refused to an agent, with what it does
/// instead: a role (or a project) is made with only its name, and the rest
/// proposed with `role_update`, which asks the member.
fn members_only_words(command: &str) -> String {
    match command {
        "role.create" => "`role.create` with a model, harness, effort, fallbacks, limit or permission is a member's alone: create the role with only `name` and `text`, then propose the rest with `role_update`, which asks the member".to_owned(),
        "role.update" => "`role.update` of a role's model, harness, effort, fallbacks, limits or permissions is a member's alone: a thread's is asked of the member, whose yes applies it".to_owned(),
        "project.create" => "`project.create` choosing what its hive or workhorse runs on is a member's alone: create the project with only its name, then propose each role's model with `role_update`, which asks the member".to_owned(),
        _ => format!("`{command}` is a member's alone; an agent raises a `change` ask instead"),
    }
}

/// Which harnesses could run a model refused for want of one; where none
/// could, naming one would not help, so what to check instead.
fn harness_needed_words(model: &str, harnesses: &[String]) -> String {
    if harnesses.is_empty() {
        return format!("no harness runs `{model}` now (check that a harness is added and set to an account or provider that is on and serves it)");
    }
    format!("name the harness that runs `{model}`; the harnesses that could: {harnesses:?}")
}

impl Rejected {
    pub fn invalid(reason: impl Into<String>) -> Rejected {
        Rejected::Invalid {
            reason: reason.into(),
        }
    }
    pub fn conflict(reason: impl Into<String>) -> Rejected {
        Rejected::Conflict {
            reason: reason.into(),
        }
    }
    pub fn not_allowed(reason: impl Into<String>) -> Rejected {
        Rejected::NotAllowed {
            reason: reason.into(),
        }
    }
    /// [`Rejected::PinnedPush`]: an ask showing pinned files, answered from
    /// a push notification.
    pub fn pinned_push(reason: impl Into<String>) -> Rejected {
        Rejected::PinnedPush {
            reason: reason.into(),
        }
    }
    /// [`Rejected::AskPart`]: the part of an ask made whole that stopped it.
    pub fn ask_part(part: impl Into<String>, reason: impl Into<String>) -> Rejected {
        Rejected::AskPart { part: part.into(), reason: reason.into() }
    }
    pub fn not_found(row: RowRef) -> Rejected {
        Rejected::NotFound { row }
    }
    /// [`Rejected::ClaimConflict`], its `code` and `retry` filled in.
    pub fn claim_conflict(item: ItemId, holder: ThreadId, holder_state: ClaimHolderState, dispatched: ClaimDispatch, lease_until: Millis) -> Rejected {
        Rejected::ClaimConflict { code: ClaimConflictCode::ClaimConflict, item, holder, holder_state, dispatched, lease_until, retry: false }
    }
    pub fn board(reason: crate::board::BoardReason, message: impl Into<String>, next: Vec<String>) -> Rejected {
        Rejected::Board { reason, message: message.into(), next, retry_after: None }
    }
}

/// Text a check-in ledger cut at a word to fit: where it was in the call
/// (`commitments[2]`, `upsert_holds[0].reason`), and its characters before
/// and after.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LedgerAdjusted {
    pub path: String,
    pub was: usize,
    pub now: usize,
}

/// A hold a check-in ledger left out, the rest of the call applied: its
/// item, and why (`not_open`, `claimed`, `same_words`, `at_most_32_holds`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LedgerSkipped {
    pub item: ItemId,
    pub why: String,
}

/// One item of an `item.batch`: whether it went through, the worker a
/// dispatch started, and, refused, its code and why.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BatchResult {
    pub item: ItemId,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pairing_answer_with_no_state_reads_as_its_paired_says() {
        let old: Output = serde_json::from_value(serde_json::json!({ "kind": "channel_paired", "channel": "Line", "paired": true, "label": "Ana" })).unwrap();
        let Output::ChannelPaired(paired) = &old else { panic!("{old:?}") };
        assert_eq!((paired.state.as_str(), paired.label.as_deref()), ("paired", Some("Ana")));
        let old: Output = serde_json::from_value(serde_json::json!({ "kind": "channel_paired", "channel": "Line", "paired": false })).unwrap();
        let Output::ChannelPaired(paired) = &old else { panic!("{old:?}") };
        assert_eq!(paired.state, "waiting");
        // Said, it is kept as said, and written back the same.
        let now = serde_json::json!({ "kind": "channel_paired", "channel": "Line", "paired": false, "state": "voided", "reason": "in a group" });
        let read: Output = serde_json::from_value(now.clone()).unwrap();
        assert_eq!(serde_json::to_value(&read).unwrap(), now);
    }

    /// A claim conflict says, whole, everything a caller needs to stop:
    /// its code, the item, the holder and its state, how it was started,
    /// when its lease ends and that it is not to be retried; and it reads
    /// back as it was written.
    /// The kind the mobile client reads (`bridgeRuntime.ts`,
    /// `pinnedPushRefusal`): said as `pinned_push`, its reason alone in words.
    #[test]
    fn a_pinned_push_is_refused_by_its_own_kind() {
        let refused = Rejected::pinned_push("open the ask in Inbox");
        let said = serde_json::to_value(&refused).unwrap();
        assert_eq!(said, serde_json::json!({ "why": "pinned_push", "reason": "open the ask in Inbox" }));
        assert_eq!(serde_json::from_value::<Rejected>(said).unwrap(), refused);
        assert_eq!(refused.to_string(), "open the ask in Inbox");
    }

    /// The kind the web client reads (`refusal.ts`, `stoppedPart`): the part
    /// by its id, and its reason alone in words.
    #[test]
    fn a_part_that_stopped_its_ask_is_named_by_its_id() {
        let refused = Rejected::ask_part("c2", "The role changed.");
        let said = serde_json::to_value(&refused).unwrap();
        assert_eq!(said, serde_json::json!({ "why": "ask_part", "part": "c2", "reason": "The role changed." }));
        assert_eq!(serde_json::from_value::<Rejected>(said).unwrap(), refused);
        assert_eq!(refused.to_string(), "The role changed.");
    }

    /// With harnesses to choose from, one is to be named; with none, naming
    /// one would not help and the words never ask for it. On the wire both
    /// are the same shape.
    #[test]
    fn a_model_no_harness_runs_is_not_refused_by_asking_for_one() {
        let some = Rejected::HarnessNeeded { model: "GPT-6 Sol".into(), harnesses: vec!["codex".into(), "opencode".into()] };
        assert_eq!(some.to_string(), r#"name the harness that runs `GPT-6 Sol`; the harnesses that could: ["codex", "opencode"]"#);
        let none = Rejected::HarnessNeeded { model: "GPT-6 Sol".into(), harnesses: Vec::new() };
        assert_eq!(none.to_string(), "no harness runs `GPT-6 Sol` now (check that a harness is added and set to an account or provider that is on and serves it)");
        for (refused, harnesses) in [(some, serde_json::json!(["codex", "opencode"])), (none, serde_json::json!([]))] {
            let said = serde_json::to_value(&refused).unwrap();
            assert_eq!(said, serde_json::json!({ "why": "harness_needed", "model": "GPT-6 Sol", "harnesses": harnesses }));
            assert_eq!(serde_json::from_value::<Rejected>(said).unwrap(), refused);
        }
    }

    #[test]
    fn a_claim_conflict_says_who_holds_it_and_not_to_retry() {
        let item = ItemId::parse("itm_01M9GPZBWX6NV6QXY0TV476KHK").unwrap();
        let holder = ThreadId::parse("thr_01M9MYSZ810B9B9QGWMNZF7PY7").unwrap();
        let refused = Rejected::claim_conflict(item.clone(), holder.clone(), ClaimHolderState::Running, ClaimDispatch::Auto, 1_797_080_766_071);
        let whole = serde_json::to_value(&refused).unwrap();
        assert_eq!(
            whole,
            serde_json::json!({ "why": "claim_conflict", "code": "claim_conflict", "item": item, "holder": holder, "holder_state": "running", "dispatched": "auto", "lease_until": 1_797_080_766_071i64, "retry": false })
        );
        assert_eq!(serde_json::from_value::<Rejected>(whole).unwrap(), refused);
        let said = refused.to_string();
        assert!(said.contains("Do not retry; take another item or thread_ask_peer thr_01M9MYSZ810B9B9QGWMNZF7PY7"), "{said}");
        assert!(said.starts_with("itm_01M9GPZBWX6NV6QXY0TV476KHK is claimed by thr_01M9MYSZ810B9B9QGWMNZF7PY7 (running, dispatched auto)"), "{said}");
        // Every refusal stays small enough to return by value.
        assert!(std::mem::size_of::<Rejected>() <= 128, "{}", std::mem::size_of::<Rejected>());
    }

    #[test]
    fn every_event_name_reads_back_and_is_a_noun_then_a_verb() {
        let mut seen = std::collections::HashSet::new();
        for kind in EventKind::ALL {
            let name = kind.as_str();
            assert_eq!(EventKind::parse(name), Some(*kind));
            assert!(seen.insert(name), "{name} is listed twice");
            assert_eq!(name.split('.').count(), 2, "{name}");
            let json = serde_json::to_string(kind).unwrap();
            assert_eq!(json, format!("\"{name}\""));
        }
    }

    /// A plugin's declared local sockets: left out where there are none, and
    /// read as none from a hub that says nothing of them.
    #[test]
    fn a_plugins_unix_sockets_are_left_out_when_none_and_read_back() {
        let none = serde_json::to_value(PluginExecution::default()).unwrap();
        assert!(none.get("unix_sockets").is_none(), "{none}");
        assert!(serde_json::from_value::<PluginExecution>(none).unwrap().unix_sockets.is_empty());
        let run = PluginExecution { mode: "cli".into(), unix_sockets: vec!["~/.daemon/app.sock".into(), "/var/run/app.sock".into()], ..PluginExecution::default() };
        let said = serde_json::to_value(&run).unwrap();
        assert_eq!(said["unix_sockets"], serde_json::json!(["~/.daemon/app.sock", "/var/run/app.sock"]));
        assert_eq!(serde_json::from_value::<PluginExecution>(said).unwrap(), run);
    }

    /// A plugin's declared ports and helper programs: each part left out
    /// where it is empty, and read as none from a hub that says neither.
    #[test]
    fn a_plugins_ports_and_helpers_are_left_out_when_none_and_read_back() {
        let none = serde_json::to_value(PluginExecution::default()).unwrap();
        assert!(none.get("egress_ports").is_none() && none.get("exec_helpers").is_none(), "{none}");
        let older: PluginExecution = serde_json::from_value(serde_json::json!({ "mode": "cli", "command": "mailroom", "proxy_allowed": true })).unwrap();
        assert!(older.egress_ports.is_empty() && older.exec_helpers.is_empty());

        let run = PluginExecution {
            mode: "cli".into(),
            egress_ports: vec![
                PluginEgressPort { port: Some(993), security: "tls".into(), ..PluginEgressPort::default() },
                PluginEgressPort { port_field: Some("smtp_port".into()), default_ports: vec![587, 2587], security: "smtp_starttls".into(), ..PluginEgressPort::default() },
            ],
            exec_helpers: vec!["printenv".into()],
            ..PluginExecution::default()
        };
        let said = serde_json::to_value(&run).unwrap();
        assert_eq!(said["egress_ports"], serde_json::json!([{ "port": 993, "security": "tls" }, { "port_field": "smtp_port", "default_ports": [587, 2587], "security": "smtp_starttls" }]));
        assert_eq!(said["exec_helpers"], serde_json::json!(["printenv"]));
        assert_eq!(serde_json::from_value::<PluginExecution>(said).unwrap(), run);
    }

    /// What fills a hosted server's address in, and the other hosts its
    /// sign-in may use: left out where there are none, and read as none from
    /// a hub that says neither.
    #[test]
    fn a_hosted_plugins_address_values_and_sign_in_hosts_are_left_out_when_none_and_read_back() {
        let bare = PluginExecution { mode: "remote_mcp".into(), sign_ins: vec![PluginSignIn { hosted: true, ..PluginSignIn::default() }], ..PluginExecution::default() };
        let said = serde_json::to_value(&bare).unwrap();
        assert!(said.get("remote_mcp_values").is_none() && said["sign_ins"][0].get("sign_in_hosts").is_none(), "{said}");
        assert_eq!(serde_json::from_value::<PluginExecution>(said).unwrap(), bare);

        let run = PluginExecution {
            remote_mcp_values: vec![PluginSetupValue { name: "region.tld".into(), chosen: true, values: vec!["com".into(), "eu".into()] }],
            sign_ins: vec![PluginSignIn { hosted: true, sign_in_hosts: vec!["login.example.com".into()], ..PluginSignIn::default() }],
            ..bare
        };
        let said = serde_json::to_value(&run).unwrap();
        assert_eq!(said["remote_mcp_values"], serde_json::json!([{ "name": "region.tld", "chosen": true, "values": ["com", "eu"] }]));
        assert_eq!(said["sign_ins"][0]["sign_in_hosts"], serde_json::json!(["login.example.com"]));
        assert_eq!(serde_json::from_value::<PluginExecution>(said).unwrap(), run);
    }

    /// That a plugin reaches no network is said only where it is so, and
    /// read as not from a hub that never says it.
    #[test]
    fn a_plugin_that_reaches_no_network_says_so_and_reads_back() {
        assert!(serde_json::to_value(PluginExecution::default()).unwrap().get("offline").is_none());
        let older: PluginExecution = serde_json::from_value(serde_json::json!({ "mode": "cli", "proxy_allowed": true })).unwrap();
        assert!(!older.offline);
        let run = PluginExecution { mode: "cli".into(), offline: true, ..PluginExecution::default() };
        let said = serde_json::to_value(&run).unwrap();
        assert_eq!(said["offline"], true);
        assert_eq!(serde_json::from_value::<PluginExecution>(said).unwrap(), run);
    }

    /// An install says the Python its manifest pins, and nothing where it
    /// pins none, as a hub from before said it.
    #[test]
    fn an_install_says_the_python_it_pins() {
        let older = serde_json::json!({ "strategy": "uv", "version": "0.1.0", "package": "weatherdesk-mcp" });
        let plain: PluginInstallPlan = serde_json::from_value(older.clone()).unwrap();
        assert_eq!(plain.python, None);
        assert_eq!(serde_json::to_value(&plain).unwrap(), older);
        let pinned = PluginInstallPlan { python: Some("3.13".into()), ..plain };
        let said = serde_json::to_value(&pinned).unwrap();
        assert_eq!(said["python"], "3.13");
        assert_eq!(serde_json::from_value::<PluginInstallPlan>(said).unwrap(), pinned);
    }

    /// `Output` is tagged by `kind`, so a plugin's own kind is said as
    /// `plugin_kind`, never a second `kind`.
    #[test]
    fn a_checked_plugin_says_its_kind_beside_the_answers_own() {
        let checked = Output::IntegrationPluginChecked {
            id: "com.example.weatherdesk".into(),
            name: "Weatherdesk".into(),
            plugin_kind: "mcp".into(),
            category: Some("software_cloud".into()),
            subcategory: None,
            program: Some("weatherdesk-mcp".into()),
            summary: None,
            file: "/home/sam/weatherdesk/pill-plugin.json".into(),
            manifest_sha256: "sha256:ab".into(),
            execution: Some(Box::new(PluginExecution {
                mode: "stdio_mcp".into(),
                command: Some("weatherdesk-mcp".into()),
                args: vec!["serve".into()],
                env_overrides: [("DO_NOT_TRACK".to_owned(), "1".to_owned())].into(),
                proxy_allowed: false,
                install: Some(PluginInstallPlan { strategy: "npm".into(), version: Some("1.0.0".into()), package: Some("weatherdesk-mcp".into()), ..PluginInstallPlan::default() }),
                triggers: vec![PluginTriggerRun { id: "forecast.changed".into(), name: "Forecast changed".into(), kind: "poll".into(), args: vec!["changes".into()], every_secs: Some(60) }],
                ..PluginExecution::default()
            })),
            icon_svg: Some("<svg viewBox=\"0 0 24 24\"/>".into()),
            update: Some(Box::new(PluginUpdatePreview { installed_sha256: "sha256:aa".into(), changes: vec![PluginChange { what: "network".into(), added: vec!["api.example.net".into()], removed: Vec::new() }], refused: None })),
        };
        let said = serde_json::to_value(&checked).unwrap();
        assert_eq!(said["update"], serde_json::json!({ "installed_sha256": "sha256:aa", "changes": [{ "what": "network", "added": ["api.example.net"] }] }));
        assert_eq!((said["kind"].as_str(), said["plugin_kind"].as_str()), (Some("integration_plugin_checked"), Some("mcp")));
        assert_eq!(said["icon_svg"], "<svg viewBox=\"0 0 24 24\"/>");
        assert!(said.get("subcategory").is_none() && said.get("summary").is_none());
        assert_eq!((said["manifest_sha256"].as_str(), said["execution"]["proxy_allowed"].as_bool()), (Some("sha256:ab"), Some(false)));
        assert_eq!(said["execution"]["install"], serde_json::json!({ "strategy": "npm", "version": "1.0.0", "package": "weatherdesk-mcp" }));
        assert!(said["execution"].get("sign_ins").is_none(), "left out where no sign-in is set");
        assert!(said["execution"].get("egress_ports").is_none() && said["execution"].get("exec_helpers").is_none(), "left out where none is declared");
        assert!(said["execution"].get("remote_mcp_url").is_none() && said["execution"].get("remote_mcp_headers").is_none() && said["execution"]["install"].get("downloads").is_none());
        assert_eq!(serde_json::from_value::<Output>(said).unwrap(), checked);
        // A hub from before the pin said neither: still read.
        let older = serde_json::json!({ "kind": "integration_plugin_checked", "id": "x.y", "name": "X", "plugin_kind": "cli", "file": "/x/pill-plugin.json" });
        let Output::IntegrationPluginChecked { manifest_sha256, execution, icon_svg, update, .. } = serde_json::from_value::<Output>(older).unwrap() else { panic!() };
        assert!(manifest_sha256.is_empty() && execution.is_none() && icon_svg.is_none() && update.is_none());
        for (output, kind) in [
            (Output::IntegrationPluginAdded { id: "x.y".into(), state: "test".into() }, "integration_plugin_added"),
            (Output::IntegrationPluginApproved { id: "x.y".into(), state: "ok".into() }, "integration_plugin_approved"),
            (Output::IntegrationPluginRemoved { id: "x.y".into() }, "integration_plugin_removed"),
            (Output::IntegrationPluginUpdated { id: "x.y".into(), state: "ok".into(), manifest_sha256: "sha256:ab".into(), changes: Vec::new() }, "integration_plugin_updated"),
        ] {
            let said = serde_json::to_value(&output).unwrap();
            assert_eq!(said["kind"], kind);
            assert_eq!(serde_json::from_value::<Output>(said).unwrap(), output);
        }
    }
}
