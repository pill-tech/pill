//! The record: the data the hub owns and the commands that change it.
//!
//! One SQLite database per workspace, one writer. Every change is a command
//! that is checked and applied in one transaction, appends events, and
//! returns the new revision. See `docs/record.md` for what each row and
//! command means.
//!
//! - [`RecordStore`] is what callers see; [`SqliteStore`] is the store.
//! - Derived values (an item's status, what waits behind it, an outcome's
//!   counts, the queue's order, what needs a member, what changed since) are
//!   queries on the store. A caller never stores them. So are the two reads
//!   the judge makes before a gated action: who decides the gate for the
//!   thread, and which standing rules cover the action.
//! - What the hub does without being asked runs inside every command's
//!   transaction, and from [`RecordStore::tick`] as time passes.
//! - [`RecordStore::changes_since`] is the feed clients sync from.

mod assistant_note;
mod board;
mod check_in;
mod check_in_ops;
mod ctx;
mod curated;
mod decision;
mod deliverables_touched;
mod derive;
mod fallback;
mod handoff;
mod feed;
mod file;
mod hub;
pub mod inflect;
mod may;
mod migrate;
mod outward;
mod pass;
mod provenance;
mod sidebar_page;
mod snippet;
mod reduce;
pub mod redact;
mod registry;
mod retention;
mod said;
mod schema;
mod store;
mod wiki;
mod writer;
mod zone;

pub use board::{channel_id_named, filter_flags, grant_for, list_limit, next_of, read_limit, schedules_touched_sql, title_of, BoardQuery, BoardStats, BoardView, ChannelView, Lease, Matcher, ReadGate, ThreadSummary, Who};
pub use ctx::Stored;
pub use deliverables_touched::deliverables_touched_sql;
pub use wiki::ContactTurnWikis;
pub use zone::known as timezone_known;
pub use curated::{
    copy_database, is_doc_id as curated_is_doc_id, filled as curated_filled, match_query as curated_match_query, CatalogueEntry, CatalogueOf, CircleReach, CuratedHealth, CuratedHit, CuratedPage, CuratedReach, CuratedState, EnrichSource, Enriched, PageMeta, Superseded, BY_IDS_MOST as CURATED_BY_IDS_MOST,
    BackfillAt as CuratedBackfillAt, CuratedKindStats, CuratedStats, ENRICH_KINDS as CURATED_ENRICH_KINDS, KINDS as CURATED_KINDS, READ_MOST as CURATED_READ_MOST, REPLACES_MOST as CURATED_REPLACES_MOST, SUPERSEDABLE_KINDS as CURATED_SUPERSEDABLE_KINDS,
};
/// Who wrote in a group, told apart the one way everywhere.
pub use pill_proto::{resolve_group_sender, GroupSender};
pub use derive::{
    is_hive, order_queue, pill_router_antigravity_view, pill_router_views, status_of, Behind, Covered, GateDecision, HiveThread, HolderKind,
    ItemFacts, Need,
};
pub use fallback::Fallbacks;
pub use feed::{RECALLS_HELD, RUNS_HELD};
pub use reduce::account::SIGN_IN_CALLED_OFF;
pub use reduce::job::{in_use_refusal as kept_sandbox_in_use_refusal, keeper_reached, kept_across_refusal, KeptTimeLeft, Succession, JOBS_HELD, JOBS_RETAINED};
pub use reduce::routine::{HELD_ON_A_WAIT, MOVED_AWAY_NO_RUN, RUNS_KEPT_FOR, RUNS_RETAINED};
pub use file::{Candidate, DefaultDecider, FileDecider, Verdict};
pub use check_in::{
    ready_named, render_within, with_hub_lines, with_queue_line, BoardDepth, CheckInDigest, Delta, DigestRulesPage, LaneLoad, OpenAsk, ReadyItem, RoleRoom, StaleItem, StalledClaim, WentWrong, WhyTold, DELTA_LOOKBACK_MS, DIGEST_HEAD, DIGEST_MOST_BYTES, RULES_INLINE_MOST_BYTES, READY_LINE, JOB_HELD_AFTER_MS, JOB_HELD_LABEL, UNASKED_ON_MEMBER_LABEL, UNSCHEDULED_OUTSIDE_LABEL, ASKS_TO_REFRESH_LABEL, ASK_REFRESH_AGE_MS,
};
pub use check_in_ops::{CLOSE_BURST_MOST, CLOSE_BURST_WINDOW_MS, MICRO_DIGEST_HEAD, MICRO_DIGEST_MOST_BYTES, NUDGE_HEAD, OVER_LIMIT_NOTE, SANDBOX_FAILURES_MOST, SANDBOX_FAILURE_QUIET_MS, SANDBOX_FAILURE_WINDOW_MS};
pub use hub::{tells_claim_revoked, words_to_name, BESIDE_LINE, CHECK_IN, CHECK_IN_LINE, DISPATCH_COOLDOWN_MS, DISPATCH_LINE, EVENT_COALESCE_MS, JOB_ENDED_MSG, MICRO_CHECK_IN_LINE, MORE_TOLD_LINE, OWNER_REACT_LINE, PEER_ANSWER_MSG, QUESTION_ONLY_LINE, REACT_LINE, ROUTINE_REACT_LINE, ROUTINE_SCOPED_OVERFLOW, SCOPED_FANOUT, TOLD};
pub use migrate::{
    migrate_to, migrate_with, report_progress, user_version, Progress, Create, MigrateError, Migration, CURRENT_SCHEMA_VERSION,
    MIGRATIONS,
};
pub use reduce::{built, NOT_YET, PROJECT_SETUP_OPENING};
pub use reduce::assistant::{HiveSibling, HiveView};
pub use reduce::ask::{members_own as ask_answer_members_own, VAULT_PASSWORD_NEEDED};
pub use reduce::remote::{odd_char, plainly};
pub use reduce::containment::{helps_in_vm, left_in_vm, runs_off_machines, HelpsInVm, Kept};
pub use reduce::direct::{LocalKeyHold, DEVICE_ONLY, LOCAL_KEY_HOLDS, LOCAL_KEY_REFUSED};
pub use reduce::pairing::device_holds;
pub use reduce::integrations::{git_account_node, given_level_for_thread as integration_given_level_for_thread, known_runtime, moved_onto_own, resolve_access_for_place as resolve_integration_access_for_place, resolve_access_for_place_at as resolve_integration_access_for_place_at, resolve_access_for_thread as resolve_integration_access_for_thread, places_of_thread as integration_places_of_thread, runtime_of, runtime_of_its_own, ACCESS_REQUEST_REFUSED as INTEGRATION_ACCESS_REQUEST_REFUSED};
pub use reduce::setting::{names_by_parts as ask_names_by_parts, sandbox_sizing_moved, CHOSEN_ID_REFUSED, MADE_ID_COMMANDS, MADE_ID_REFUSED};
pub use reduce::check_ins::{CheckInRetention, CHECK_INS_KEPT_FOR, CHECK_INS_KEPT_MOST, CHECK_INS_SWEPT_MOST, CHECK_IN_IDLE_GRACE};
pub use reduce::channel::{steers_waiting_channel_messages, WORKSPACE_ROUTINE_CHANNEL_REFUSED};
pub use reduce::run::{joined_since, peer_answer_text, senders_words, stop_keeps, utc_second, FAILED, FOLDED, MOVED_OFF_SANDBOX, STOP_KEPT, TURN_PLACEMENT_REFUSED};
pub use reduce::routine::READS_ACROSS_WALL;
pub use reduce::item::covered_by_parent;
pub use reduce::upkeep::{hub_move_already_done, hub_move_refused};
pub use reduce::registry::reminder as registry_reminder;
pub use reduce::swept::SweptWorkers;
pub use reduce::run::{withdrawal_told, CUT_SHORT, QUIET};
pub use reduce::why_told::{crash_spent_words, notice_told, stands_in, CRASH_SPENT, UNTOLD_RUN, UNTOLD_TURN, UNTOLD_WATCH};
pub use registry::{cursor_of as index_cursor, Preamble, RegistrationSummary};
pub use retention::{Pruned, Retention, HISTORY_KEPT, HISTORY_KEPT_FOR, HISTORY_PER_ROW};
pub use said::{NoTranscripts, Said, Transcripts};
pub use schema::{verify as verify_schema, SchemaError};
pub use hub::{is_assistant_main_thread, machine_out_of_reach, HubTickTiming, OutOfReach, PeerAnswerWaits, PlacementGate, PreparedCheckIn, SandboxWaiter, SettleTiming, CONTACT_BLOCKED, CONTACT_NOT_ISOLATED, HELPERS_NOT_ISOLATED, NO_PLACE_CONFINED, NO_PLACE_UNPLACED, NO_PLACE_SEALED, POOL_SEALED, SANDBOX_STRADDLES};
pub use store::{attachments_named_in, channel_delivered_command, channel_send_failed_command, ApplyTiming, AttachmentsNamed, Checkpoint, Checkpointed, CrossProjectPulse, OpenThread, PickupClaims, ProjectPulseDelta, ProjectPulseDeltaRead, QueuedHelper, RecordStore, RegisteredWork, RowKey, SidebarPagePublishTarget, SqliteStore, StoreError, TickTiming, DEFAULT_AUTO_SETTLE_SWEEP_MS, DEFAULT_BOARD_SWEEP_MS, DEFAULT_CHECK_IN_SWEEP_MS, READER_CACHE_KIB, READER_MMAP_BYTES, WAL_SIZE_LIMIT, WRITER_CACHE_KIB};
pub use writer::{GroupCommit, Groups, LogKeeper, LogKeeping, LogKept, LogPass, Pending, Writer};

/// How far back a thread's line is followed for [`workspace_lineage`].
pub const LINEAGE_MOST: usize = 32;

/// The threads whose own folders in Pill's state
/// (`~/.pill/node/threads/<thread>`) a thread may hold among its paths:
/// its own, and those of the threads it comes from (`origin`, back up its
/// line, at most [`LINEAGE_MOST`] and never round a loop), which may have
/// passed it a folder of theirs when they started it (`thread.create` with
/// `paths`). Only the thread whose folder it is ever writes one into a
/// thread's paths; this says which of those a thread's paths keep, so no
/// other thread's folder is ever kept. `find` reads a thread by its id: the
/// record's own commands and the hub's reads walk the line alike.
pub fn workspace_lineage<E>(thread: &pill_proto::Thread, mut find: impl FnMut(&pill_proto::ThreadId) -> Result<Option<pill_proto::Thread>, E>) -> Result<Vec<String>, E> {
    let mut line = vec![thread.id.to_string()];
    let mut origin = thread.origin.clone();
    while line.len() < LINEAGE_MOST {
        let pill_proto::ThreadOrigin::Thread { thread: from } = &origin else { break };
        if line.iter().any(|had| had == from.as_str()) {
            break;
        }
        line.push(from.to_string());
        match find(from)? {
            Some(row) => origin = row.origin,
            None => break,
        }
    }
    Ok(line)
}
