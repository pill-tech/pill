//! Hive Check-In v2: the digest a project's periodic check-in opens with,
//! the ledger Hive carries from one check-in to the next, and the
//! scorecard the hub keeps of each check-in turn.
//!
//! The digest is the record's own count of what a check-in decides on
//! (role room, board and review queues, what changed since the last
//! check-in, stalled claims, open asks and what is due, stale items, the
//! ready items in priority order, the ledger and the last scorecards), so
//! Hive acts on it in a few reads rather than finding it out. It is the
//! same for the same record and time, bounded to [`DIGEST_MOST_BYTES`],
//! and names no role, channel or project of its own: every name in it is
//! the project's.

use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap, HashSet};

use pill_proto::command::{CheckInEfficiencyMarkInput, CheckInScored, ProjectSetCheckInLedger};
use pill_proto::*;
use rusqlite::types::Value as Sql;
use rusqlite::OptionalExtension;
use serde::Serialize;
use serde_json::json;

use crate::ctx::{self, conflict, invalid, no, not_allowed, Ctx, R};
use crate::reduce::setting;
use crate::{hub, may};

/// A check-in's digest's first line, whole: the told line whose first
/// line is exactly this is standing, never news to tell on
/// (`hub::standing_line`). A routine whose name only starts the same way
/// ("Check-in digest weekly failed 3 runs in a row") is news.
pub const DIGEST_HEAD: &str = "Check-in digest, counted by the hub as this check-in opened (decide from it; read further only to settle a specific decision):";

/// Whether a told line is a check-in's digest: its first line is
/// [`DIGEST_HEAD`], whole.
pub(crate) fn is_digest(line: &str) -> bool {
    line.split('\n').next() == Some(DIGEST_HEAD)
}

/// The most bytes of UTF-8 a digest takes, its every line included.
pub const DIGEST_MOST_BYTES: usize = 6_500;

/// The most ready items it names.
const READY_MOST: usize = 24;
/// The most of the ready line's first, placeable items ([`ReadyItem::actionable`])
/// that fitting the digest to its bytes never cuts while another line
/// can give up an entry instead.
const READY_FLOOR_MOST: usize = 8;
/// The most ready items `project.check_in_state` pages at once.
const READY_PAGE_MOST: u32 = 50;
/// The most stalled claims it names, failed ones aside.
const STALLED_MOST: usize = 10;
/// The most failed claims it names: never crowded out by healthy ones.
const FAILED_MOST: usize = 15;
/// The most stuck items it names.
const STUCK_MOST: usize = 10;
/// The most items needing recovery (a claim lapsed or taken back, the hub
/// not starting them again) it names.
const RECOVERY_MOST: usize = 15;
/// The most asks of each kind, and due things, it names.
const ASKS_MOST: usize = 10;
/// How old an open ask to the member is, and how long since anything
/// refreshed it, before a check-in is told to confirm it is not stale
/// ([`asks_to_refresh`]).
pub const ASK_REFRESH_AGE_MS: Millis = 12 * 60 * 60 * 1000;
/// The label of the digest's line of asks to refresh.
pub const ASKS_TO_REFRESH_LABEL: &str = "Asks to refresh (12h+ old: confirm not stale, else ask_withdraw or ask_update)";
/// The label of the digest's line of items an agent left on a member
/// with no ask: held for a member, an item sits in On you and tells them
/// nothing.
pub const UNASKED_ON_MEMBER_LABEL: &str = "On you with no ask (the owner is not told: raise one with `ask_raise`, or re-place it)";
/// The label of the digest's line of items held outside, or parked, with
/// nothing to wake them ([`unscheduled_outside`]): nobody hears the reply,
/// the release or the review they were left for.
pub const UNSCHEDULED_OUTSIDE_LABEL: &str = "Outside or parked with nothing to wake it (recheck now, then `item_park` with `until` or `wake_set`; if not parked, a watcher routine and a hold also do)";
/// The most stale items it names.
const STALE_MOST: usize = 8;
/// The most rows of each kind of change it names since the last check-in.
const DELTA_NAMED: usize = 6;
/// The most characters of a title it says.
const TITLE_CHARS: usize = 72;

/// The label of the digest's ready line: placeable items first, the
/// bounded roles with room taking turns with the rest, then those that say
/// a hold note, then those held back ([`ordered_ready`]); how many say a
/// note, and a filtered page, are said after its entries.
pub const READY_LINE: &str = "Ready, unclaimed, placeable first, roles with room in turn";
/// The labels of the digest's other lines a Hive acts on: each said where
/// its line is made, and kept by [`PROTECTED_LAST`].
const FAILED_CLAIMS_LABEL: &str = "Failed claims, longest failed first (resume, or reclaim and re-place)";
const STUCK_LABEL: &str = "Stuck (unblock or escalate)";
const NEEDS_RECOVERY_LABEL: &str = "Needs recovery, lapsed or reclaimed (re-dispatch, or hold with a reason)";
const STALLED_LABEL: &str = "Stalled or warm claims, oldest idle first";
/// The hours of [`JOB_HELD_AFTER_MS`], as a literal [`JOB_HELD_LABEL`] can
/// say too.
macro_rules! job_held_hours {
    () => {
        4
    };
}
/// How a digest's line of the claims a long job holds starts ([`job_held`]).
pub const JOB_HELD_LABEL: &str = concat!("Claims a job has held ", job_held_hours!(), "h+ (check it with `job_output`; `job_stop` a wedged one)");
/// How long a job queued or running may hold a claim before a check-in is
/// told ([`job_held`]).
pub const JOB_HELD_AFTER_MS: Millis = job_held_hours!() * 60 * 60 * 1000;
/// The most claims held by a long job a digest names.
const JOB_HELD_MOST: usize = 10;
const ASKS_FOR_HIVE_LABEL: &str = "Asks for Hive (first)";
const DUE_LABEL: &str = "Due";
const FAILED_ROUTINES_LABEL: &str = "Failed routines";
const HELD_LABEL: &str = "Held";
/// The most characters of a hold's words, a commitment or a note it says.
const WORDS_CHARS: usize = 120;
/// The last scorecards it says.
const SCORECARDS_SHOWN: usize = 3;
/// A day, in ms: an item untouched `stale_item_days` of them nobody has is
/// a stale candidate.
const DAY_MS: Millis = 24 * 60 * 60 * 1000;
/// The furthest back a check-in's delta reads: a project checked in with
/// last longer ago (one back after weeks of quiet) has its delta read from
/// the newest revision this old ([`delta`]), never the whole history since,
/// and says so.
pub const DELTA_LOOKBACK_MS: Millis = DAY_MS;
/// How long after the last Horizon check an active project's periodic
/// check-in carries the next one.
pub const HORIZON_ACTIVE_MS: Millis = 4 * 60 * 60 * 1000;
/// How long a quiet project with open outcomes or commitments sleeps before
/// it is woken for a Horizon check; also how long after its first beat a
/// project never checked in with is due one.
pub const HORIZON_QUIET_MS: Millis = 24 * 60 * 60 * 1000;
/// The most a quiet project's daily Horizon wake is put off past
/// [`HORIZON_QUIET_MS`], by an offset its id picks: quiet projects woken
/// together never wake together again.
pub const HORIZON_SPREAD_MS: Millis = 2 * 60 * 60 * 1000;
/// The most member discussions the digest names.
const MEMBER_DISCUSSIONS_MOST: usize = 6;
/// The most discussions still at work a project keeps for its next check-in
/// ([`Project::check_in_at_work`]).
const AT_WORK_MOST: usize = 32;
/// The most lanes the digest names.
const LANES_MOST: usize = 12;
/// Claimed items in one lane the policy does not limit past which the
/// digest names it (`lane used/unlimited`).
const UNLIMITED_LANE_BUSY: u32 = 2;
/// The most board channels the digest's recent posts name.
const BOARD_ACTIVITY_MOST: usize = 6;
/// The newest board posts it reads for them: the rest are older.
const BOARD_POSTS_READ: i64 = 500;
/// The most characters of a channel's latest post it says.
const BOARD_POST_CHARS: usize = 96;
/// The most authors of one channel it names.
const BOARD_AUTHORS_MOST: usize = 2;
/// The most characters of each named author's latest post, when a channel
/// names more than one.
const BOARD_AUTHOR_CHARS: usize = 64;
/// The most connections needing attention it names.
const CONNECTIONS_MOST: usize = 6;
/// The most characters of a connection's last reason it says.
const CONNECTION_REASON_CHARS: usize = 96;
/// The most coordinators of one outcome it names.
const COORDINATORS_MOST: usize = 3;
/// The most active outcomes it names.
const ACTIVE_OUTCOMES_MOST: usize = 6;
/// A routine that runs within this long is due.
const ROUTINE_DUE_WITHIN_MS: Millis = 60 * 60 * 1000;
/// The most failed routines and ready outcomes the digest names.
const FAILED_ROUTINES_MOST: usize = 10;
const READY_OUTCOMES_MOST: usize = 10;
/// The most of a project's playbooks the digest names, and the most step
/// titles it says of each (`+N more` past them).
const PLAYBOOKS_MOST: usize = 4;
const PLAYBOOK_STEPS_MOST: usize = 6;
/// The most bytes of the project's `rules` wiki page (trimmed) the digest
/// says whole ([`DigestRulesPage`]): a longer one is left to `wiki_read`.
pub const RULES_INLINE_MOST_BYTES: usize = 1_200;
/// The slug of the project's standing rules page.
const RULES_SLUG: &str = "rules";
/// The most characters of a routine's last error the digest says.
const ERROR_CHARS: usize = 160;
/// The newest scorecards the digest's friction reads.
const FRICTION_CARDS: usize = 3;
/// Free slots left idle that count as idle capacity.
const FRICTION_FREE_SLOTS: u32 = 2;
/// Reads in one check-in turn past which, placing nothing, it churned.
const FRICTION_READS: u32 = 10;
/// Reads per placement past which check-ins that read over
/// [`FRICTION_READS`] times churn though they placed some.
const FRICTION_READS_PER_DISPATCH: u32 = 5;
/// Free slots after a check-in past which placing under a third of the
/// placeable ready items is partial idle capacity.
const FRICTION_PARTIAL_FREE_SLOTS: u32 = 10;
/// The fewest placeable ready items for partial idle capacity.
const FRICTION_PARTIAL_ACTIONABLE: usize = 5;
/// Stalled claims that, together, pile up.
const FRICTION_STALLED: usize = 3;
/// Check-ins one claim stays stalled through before it is friction.
const FRICTION_STALLED_CHECK_INS: u32 = 3;
/// Threads marked ready in one board channel that build up.
const FRICTION_BOARD_READY: u32 = 6;
/// Open board tasks that build up beside free slots.
const FRICTION_BOARD_OPEN: i64 = 15;
/// The most characters of a waiting reason the friction names.
const FRICTION_LABEL_CHARS: usize = 60;
/// Ready items one `touches` conflict on a broad path blocks, or more,
/// that are friction: a broad touch stalling the queue, whatever the
/// check-ins placed.
const FRICTION_TOUCH_FANOUT: usize = 5;
/// The most `touches` conflicts the fan-out friction names, the widest
/// first.
const FRICTION_TOUCH_FANOUT_MOST: usize = 3;
/// The most declined efficiency marks a digest names, newest first: the
/// rest are counted in the line's `+N more` (each still refused reopening
/// on write), so up to [`CHECK_IN_DECLINED_MARKS_MOST`] keys never crowd
/// the digest.
const DECLINED_MARKS_SHOWN: usize = 8;

/// One role's room, as the digest counts it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RoleRoom {
    pub role: RoleId,
    pub name: String,
    /// What `at_once` counts (`hub::role_used`): threads running, waiting
    /// for room, or between turns with an open claim and started by the hub
    /// and not yet through a turn, at work without one (a live job,
    /// background work, a helper at work), or about to be woken by what
    /// waits in its queue. Never one idle with its claim: that is a stalled
    /// claim.
    pub active: i64,
    pub at_once: Option<u32>,
    /// None for a role with no `at_once`.
    pub free: Option<i64>,
    /// Ready, unclaimed items held for it, room or not.
    pub ready: u32,
    /// Of `ready`, those nothing holds back: under an open outcome, with
    /// no open ask, placing thread, live ledger hold, conflict (the hub's
    /// own holds among them), undecided overlap or hold note
    /// but a worker's own ([`ReadyItem::noted`]). Room aside, as `ready`:
    /// a role with none still counts what it would take.
    pub actionable: u32,
}

/// The board's queues: tasks by state, threads marked ready by channel,
/// and live leases.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct BoardDepth {
    /// Tasks waiting or ready to be claimed.
    pub open: i64,
    pub claimed: i64,
    pub blocked: i64,
    /// Board threads labeled `status=ready`, by channel path.
    pub ready_threads: Vec<(String, u32)>,
    pub leases: i64,
}

/// What changed since the last periodic check-in opened.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Delta {
    /// The revision it is read from: the last periodic check-in's, or, when
    /// that is older than [`DELTA_LOOKBACK_MS`], the newest that old.
    pub since_rev: u64,
    /// The last periodic check-in's revision, when it was older than
    /// [`DELTA_LOOKBACK_MS`] and the delta reads from `since_rev` instead:
    /// only the last day is counted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub capped_from_rev: Option<u64>,
    pub closed: Vec<String>,
    pub closed_count: usize,
    pub asks_raised: Vec<String>,
    pub asks_raised_count: usize,
    pub asks_answered: Vec<String>,
    pub asks_answered_count: usize,
    pub unblocked: Vec<String>,
    pub unblocked_count: usize,
    /// Free role slots when the last check-in turn ended, if one was scored.
    pub free_slots_was: Option<u32>,
    /// Turns of the project's threads that failed.
    pub failed_turns: usize,
    /// Items whose claim's lease lapsed.
    pub claims_lapsed: usize,
    /// Items whose claim was taken back (by the hub or by hand).
    pub claims_reclaimed: usize,
    /// Items said to be stuck.
    pub items_stuck: usize,
}

/// A claim whose thread runs nothing and holds no background work; or,
/// redacted and sorted after every governed one, a claim the project's
/// check-in does not govern (`ungoverned`: its thread is another
/// project's work, across a sealed wall, one of the assistant's
/// conversations, gone, or hidden from the caller), named with nothing of
/// its thread (no thread, role, idle time or state) whatever that thread
/// does, running or not: it runs to its lease.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct StalledClaim {
    pub item: ItemId,
    pub title: String,
    pub role: Option<String>,
    /// None for an ungoverned claim.
    pub thread: Option<ThreadId>,
    /// The project's check-in does not govern it: nothing of its thread is
    /// said.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub ungoverned: bool,
    pub idle_ms: Option<Millis>,
    pub lease_left_ms: Millis,
    /// The hub nudged its thread already (`nudged_at`).
    pub nudged: bool,
    /// Periodic check-ins it stayed stalled through.
    pub idle_check_ins: u32,
    /// Its thread's last turn failed and it runs nothing since
    /// (`check_in_ops::failed_turn`): a dead claim, named first.
    pub failed: bool,
    /// How long ago that turn failed.
    pub failed_ms: Option<Millis>,
    /// Why it failed, cut short.
    pub failure_reason: Option<String>,
    /// Messages waiting in its thread's queue. 0 for an ungoverned claim.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub queued_count: usize,
    /// The open ask its thread is blocked on (`hub::open_blocking_asks`): it
    /// takes no turn, and the hub keeps its lease, until that is answered.
    /// Only one the digest sees ([`AskSight::sees`]); one it does not is as
    /// if it were not there. None for an ungoverned claim.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocked_by: Option<AskId>,
    /// It waits on purpose ([`claim_waiting`]): its item waits on something
    /// still open, its thread has an open ask for the member, blocking
    /// (`blocked_by` names it then too) or not, or an open ask for the
    /// member holds its item (a blocking one, or any on a gated item). Only
    /// what the digest sees counts. False for a stuck item and an
    /// ungoverned claim.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub waiting: bool,
    /// With messages waiting, how long ago its thread's last turn was
    /// interrupted (its cloud sandbox did not wake for now, say, and the
    /// hub tries again): not `failed`, since it is still being tried, but
    /// never said to be healthy either.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interrupted_ms: Option<Millis>,
    /// Why it was interrupted, cut short.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interrupted_reason: Option<String>,
    /// The hub's idle sweep may take it back (`check_in_ops::idle`, and it
    /// waits on nothing the sweep goes by): a claim Hive holds, one whose
    /// item is stuck, waits on something open or is held by an open ask for
    /// the member, whoever raised it (`check_in_ops::member_ask_holds`; but
    /// for a dead one, `check_in_ops::failed_claim_due`), or whose own
    /// thread is blocked or has an open ask for the member is never said due
    /// for a reclaim. Only an ask the digest sees counts. Not on the wire.
    #[serde(skip)]
    pub(crate) sweep_eligible: bool,
}

impl StalledClaim {
    /// A governed claim on `item`, every other word empty and never due
    /// for the idle sweep: a digest built outside this crate (a test of
    /// the hub's) sets the public fields on it, `sweep_eligible` aside.
    #[doc(hidden)]
    pub fn named(item: ItemId, title: String) -> StalledClaim {
        StalledClaim {
            item,
            title,
            role: None,
            thread: None,
            ungoverned: false,
            idle_ms: None,
            lease_left_ms: 0,
            nudged: false,
            idle_check_ins: 0,
            failed: false,
            failed_ms: None,
            failure_reason: None,
            queued_count: 0,
            blocked_by: None,
            waiting: false,
            interrupted_ms: None,
            interrupted_reason: None,
            sweep_eligible: false,
        }
    }
}

/// A claim whose thread is at rest while a job it started, or whose end
/// wakes it, has been queued or running for [`JOB_HELD_AFTER_MS`] or more
/// of it. Such a job keeps the claim out of the stalled ones, the idle
/// sweep and a reclaim (`check_in_ops::ActiveWork`), and renews its lease
/// where its end wakes the thread, so one that never ends (a dev server, a
/// wedged build) would hold it for good unseen.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct JobHeldClaim {
    pub item: ItemId,
    pub title: String,
    pub role: Option<String>,
    pub thread: ThreadId,
    /// The oldest such job.
    pub job: JobId,
    /// Queued or running.
    pub job_state: JobState,
    /// How long the job has held the claim: since the later of the two.
    pub held_ms: Millis,
    /// The other such jobs the digest sees holding it: left out while there
    /// are none.
    #[serde(skip_serializing_if = "is_zero")]
    pub more_jobs: usize,
}

/// An open item said to be stuck.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct StuckItem {
    pub item: ItemId,
    pub title: String,
    /// The role it is held for, or its claim's thread's role.
    pub role: Option<String>,
    pub reason: String,
    /// How long ago it was said stuck.
    pub age_ms: Millis,
}

/// An open, unclaimed item whose last claim lapsed or was taken back and
/// that the hub will not start again on its own: Hive re-places it, or
/// holds it in the ledger with a reason.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RecoveryItem {
    pub item: ItemId,
    pub title: String,
    pub role: Option<String>,
    /// `lapsed` or `reclaimed`.
    pub how: &'static str,
    /// How long ago its claim ended.
    pub ended_ms: Millis,
    pub outcome_place: Option<u32>,
    /// Its last claimer may still be at it (running, queued, holding
    /// background work, or warm in a fresh hand-off window), as
    /// `hub::active_last_claimer_words` says it: only one the digest's
    /// reader sees.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_claimer: Option<String>,
}

/// An open ask in the project.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct OpenAsk {
    pub ask: AskId,
    pub title: String,
    pub age_ms: Millis,
}

/// An open item held for a member (On you, which notifies nobody) that an
/// agent filed or handed on, waiting on nothing, with no open ask to the
/// owner about it, none answered since it last changed, and no hold in the
/// ledger: Hive raises one (`ask_raise`) or places it elsewhere.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct UnaskedOnMember {
    pub item: ItemId,
    pub title: String,
}

/// An open item held by someone outside, or a parked one, that nothing will
/// ever bring back: no open wait, no pending wake and no hold in the
/// ledger. Hive gives it a time to be checked again, or a watcher.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct UnscheduledOutside {
    pub item: ItemId,
    pub title: String,
}

/// An open item nobody has touched for a long time.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct StaleItem {
    pub item: ItemId,
    pub title: String,
    pub has_outcome: bool,
}

/// A ready, unclaimed item, as the digest ranks it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ReadyItem {
    pub item: ItemId,
    pub title: String,
    pub outcome_rank: Option<String>,
    /// Where its outcome stands among the project's outcomes by rank, the
    /// first 1: what the digest says of `outcome_rank`.
    pub outcome_place: Option<u32>,
    pub role: Option<String>,
    pub behind: u32,
    /// `auto_dispatch` (the hub starts it once its role has room),
    /// `held_for_hive` (Hive places it) or `overlap_undecided` (an overlap
    /// with `overlaps` nobody decided holds it: `item.decide_overlap`
    /// decides it). Never `overlap_conflict`: that is a dispatch's
    /// refusal for an overlap decided with claimed work.
    pub tag: &'static str,
    pub overlaps: Option<ItemId>,
    pub held: Option<String>,
    /// The role whose run last handed it on away from that role, and how
    /// long ago (`workhorse 12m`): it is not started there again without
    /// handing it back (`hub::handed_back`). The role is named only when
    /// the digest sees that run's thread and the role is this project's;
    /// else `a worker`. Read for the rows kept alone (the first
    /// [`READY_MOST`], or a filtered read's page of at most
    /// [`READY_PAGE_MOST`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub handed_back: Option<String>,
    /// The note it was last handed on with, when the hub does not start it
    /// (`hub::hub_starts`, or an overlap nobody decided: any `tag` but
    /// `auto_dispatch`), whether its `auto_dispatch` is on or off, and no
    /// ledger hold says why (`held`): why it waits for Hive. Read for the
    /// rows kept alone, as `handed_back`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hold_note: Option<String>,
    /// It is Hive's to place and was handed on with a note the item keeps
    /// (`Item::held_note`), no ledger hold saying why (`held`): in review,
    /// in the merge queue, waiting on a sign-off. Not one whose note is a
    /// worker's ([`Notes::a_workers`]), nor one back from a park since
    /// (`hub::park_over`): its next step is nobody's yet.
    /// Known for every ready item; `hold_note` says the words, a worker's
    /// too.
    #[serde(skip)]
    pub noted: bool,
    /// The lanes it is in.
    pub lanes: Vec<String>,
    /// Why it may not start beside what is under way now (a claimed
    /// overlap, paths or touches under way, a full lane), in words: for a
    /// caller, only what it sees under way (`hub::Busy::seen_by`). One held
    /// for Hive is weighed as the worker it is handed to would be
    /// (`hub::Busy::conflict_to_place`).
    pub conflict: Option<String>,
    /// Why a role whose paths are weighed may not start on it now, for one
    /// held for Hive that a worker of the project handed back with a note
    /// ("needs a review", [`Notes::handed_back`]). It holds nothing back
    /// ([`ReadyItem::actionable`]): a reviewer starts on it all the same.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worker_conflict: Option<String>,
}

impl ReadyItem {
    /// Whether nothing the digest names holds it back: no live ledger hold,
    /// no conflict with what is under way, no undecided overlap, and no
    /// note it was handed on with but a worker's own (`noted`).
    pub fn actionable(&self) -> bool {
        !self.noted && self.unblocked()
    }

    /// Whether its hold note alone keeps it from being
    /// [`ReadyItem::actionable`]: what `ready_noted_count` counts.
    pub fn noted_alone(&self) -> bool {
        self.noted && self.unblocked()
    }

    fn unblocked(&self) -> bool {
        unblocked(self.held.is_some(), self.conflict.is_some(), self.overlaps.is_some())
    }
}

/// Whether nothing holds a ready item back but, maybe, its hold note: no
/// live ledger hold, no conflict and no undecided overlap. Said once, for
/// the digest's rows ([`ReadyItem`]) and for what they are read from
/// ([`Weighed`]).
fn unblocked(held: bool, conflict: bool, overlaps: bool) -> bool {
    !held && !conflict && !overlaps
}

/// Which of the ready items a read of the check-in state pages through
/// (`project.check_in_state`): every other count is the whole digest's.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReadyFilter {
    /// Only items held for this role of the project (its own, or a shared
    /// one of the workspace): its id, or its name in any case and spacing.
    /// One that names none of them is refused; a blank one asks for no
    /// role at all.
    pub role: Option<String>,
    /// Only items nothing holds back ([`ReadyItem::actionable`]): those
    /// noted ([`ReadyItem::noted`]) are left out.
    pub actionable_only: bool,
    /// At most this many (1 to [`READY_PAGE_MOST`]; none: [`READY_MOST`]).
    pub limit: Option<u32>,
    /// Skipping this many first.
    pub offset: Option<u32>,
}

impl From<&pill_proto::reads::CheckInStateArgs> for ReadyFilter {
    fn from(asked: &pill_proto::reads::CheckInStateArgs) -> ReadyFilter {
        ReadyFilter { role: asked_role(asked.role.as_deref()), actionable_only: asked.actionable_only, limit: asked.ready_limit, offset: asked.ready_offset }
    }
}

/// The role a filter asks for, trimmed: a blank one (empty or only
/// whitespace) asks for none, so it is never refused as a role no one has.
fn asked_role(role: Option<&str>) -> Option<String> {
    role.map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned)
}

impl ReadyFilter {
    /// The role it asks for, blank taken as none ([`asked_role`]).
    fn role_asked(&self) -> Option<String> {
        asked_role(self.role.as_deref())
    }
}

/// Where a filtered read's page of ready items stands
/// ([`ReadyFilter`]): how many match, and the page's place among them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct ReadyPage {
    pub ready_total_matching: usize,
    pub ready_offset: usize,
    pub ready_limit: usize,
    pub ready_has_more: bool,
}

/// A routine of the project that is failing: runs failed in a row, its
/// watcher crashed, or its newest run failed.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct FailedRoutine {
    pub id: RoutineId,
    pub name: String,
    pub state: RoutineState,
    /// Runs failed in a row.
    pub failures: u32,
    /// Its watcher's state, when it has one that is not running cleanly.
    pub watch_status: Option<String>,
    pub last_error: Option<String>,
    pub last_started: Option<Millis>,
}

/// What went wrong, whose words a digest says ([`WhyTold`]).
#[derive(Clone, Copy, Debug)]
pub enum WentWrong<'a> {
    /// A routine's failed run (`Run::error`).
    Run(&'a Run),
    /// A routine's watcher, crashed or backing off (its `last_error`).
    Watch(&'a Routine),
    /// A thread's last turn, failed or interrupted (`TurnOver::reason`).
    Turn(&'a Thread),
}

/// Why something went wrong, as the digest's reader is told it: the hub's
/// words name the machine, the place or the sandbox provider it ran at,
/// which a reader of another project may not be told of. Asked before the
/// words are cut and the digest is rendered, so what it withholds is in
/// neither the digest nor its Markdown. None: the member, told the words as
/// they are kept.
pub type WhyTold<'a> = &'a dyn Fn(WentWrong<'_>) -> Option<String>;

/// An open outcome with nothing left owed under it, that has done
/// something (offered, or an item under it settled): Hive closes it, or
/// files what is still missing.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ReadyOutcome {
    pub id: OutcomeId,
    pub title: String,
    pub rank: Rank,
    pub offered: bool,
    pub closed_items: usize,
    pub dropped_items: usize,
    /// Its parts ready too, said with it rather than on their own.
    pub parts: usize,
    /// The newest of its own revision and its settled items'.
    #[serde(skip)]
    pub rev: Revision,
}

/// A lane the project's policy limits, and how full it is.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LaneLoad {
    pub lane: String,
    pub used: u32,
    pub limit: u32,
}

/// A board channel posted in since the last check-in (else the last day):
/// how many posts and replies, and who wrote them: the busiest author
/// first, then the newest other (at most [`BOARD_AUTHORS_MOST`]), each with
/// its count and its newest post's words, cut.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct BoardActivity {
    pub path: String,
    pub posts: usize,
    pub latest_at: Millis,
    pub authors: Vec<BoardAuthor>,
    /// Authors who posted there too, not named.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub more_authors: usize,
}

/// One author's posts in a channel since: a thread by id, anyone else by
/// handle; how many, and the newest's words, cut.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct BoardAuthor {
    pub by: String,
    pub posts: usize,
    pub latest_at: Millis,
    pub latest: String,
}

/// An open outcome a check-in should see whole: coordinated by more than
/// one thread, by one, or with no open item under it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ActiveOutcome {
    pub id: OutcomeId,
    pub title: String,
    #[serde(skip)]
    pub rank: Rank,
    /// The live threads coordinating it: its keeper, and each of the
    /// project's top-level Hive threads linked to it that has been used;
    /// at most [`COORDINATORS_MOST`], the keeper first. A member's
    /// discussion is one only while it is the outcome's keeper.
    pub coordinators: Vec<Coordinator>,
    /// How many threads coordinate it in all, those not named too.
    pub coordinator_count: usize,
    /// Open items under it, at any depth, that the digest sees.
    pub open_items: usize,
    /// Items under it put off until later, at any depth, that it sees.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub later_items: usize,
}

/// A thread coordinating an outcome: its title, and whether it is the
/// outcome's keeper.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Coordinator {
    pub thread: ThreadId,
    pub title: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keeper: bool,
    /// Its thread's state, said when more than one thread coordinates the
    /// outcome, so a split can be told apart (which runs, which sits warm).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<ThreadState>,
}

/// A playbook of the project's own as the digest names it: its name and
/// its first step titles, with how many more steps it has.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DigestPlaybook {
    pub name: String,
    pub steps: Vec<String>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub more_steps: usize,
}

/// The project's `rules` wiki page as the digest says it whole: its
/// version and its body, trimmed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DigestRulesPage {
    pub version: u64,
    pub body: String,
}

impl CheckInDigest {
    /// Rows of the sections whose types stay inside this crate, for a
    /// digest built outside it (a test of the hub's, as
    /// [`StalledClaim::named`]): items needing recovery, channels posted in
    /// with the newest post's words, outcomes nothing is tracked under, and
    /// playbooks with their steps. Each count is what it names.
    #[doc(hidden)]
    pub fn with_named_rows(mut self, recovery: Vec<(ItemId, String)>, board: Vec<(String, String)>, outcomes: Vec<(OutcomeId, String)>, playbooks: Vec<(String, Vec<String>)>) -> CheckInDigest {
        let at = self.at;
        self.needs_recovery = recovery.into_iter().map(|(item, title)| RecoveryItem { item, title, role: Some("workhorse".into()), how: "lapsed", ended_ms: 5_400_000, outcome_place: Some(1), active_claimer: None }).collect();
        self.needs_recovery_count = self.needs_recovery.len();
        self.board_activity = board
            .into_iter()
            .map(|(path, latest)| BoardActivity { path, posts: 3, latest_at: at, authors: vec![BoardAuthor { by: "hive".into(), posts: 3, latest_at: at, latest }], more_authors: 0 })
            .collect();
        self.board_activity_count = self.board_activity.len();
        self.active_outcomes = outcomes.into_iter().map(|(id, title)| ActiveOutcome { id, title, rank: Rank::first(), coordinators: Vec::new(), coordinator_count: 0, open_items: 0, later_items: 0 }).collect();
        self.active_outcomes_count = self.active_outcomes.len();
        self.playbooks = playbooks.into_iter().map(|(name, steps)| DigestPlaybook { name, steps, more_steps: 0 }).collect();
        self.playbooks_count = self.playbooks.len();
        self
    }
}

impl ActiveOutcome {
    /// Split between coordinators first, then untracked, then coordinated.
    fn order(&self) -> u8 {
        match (self.coordinator_count, self.open_items) {
            (n, _) if n >= 2 => 0,
            (_, 0) => 1,
            _ => 2,
        }
    }
}

/// A connection the project's work may use that needs attention: its
/// state said plainly, and its last reason, cut.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ConnectionAttention {
    pub id: ConnectionId,
    pub name: String,
    pub state: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// What a project's periodic check-in is told, counted by the record.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct CheckInDigest {
    pub project: Option<ProjectId>,
    pub at: Millis,
    pub roles: Vec<RoleRoom>,
    /// Free slots across the project's bounded roles, Hive aside.
    pub free_slots: u32,
    pub board: BoardDepth,
    pub delta: Option<Delta>,
    /// Failed claims first (at most [`FAILED_MOST`]), then healthy ones (at
    /// most [`STALLED_MOST`]): governed stalled claims, then the redacted
    /// claims the project does not govern (`StalledClaim::ungoverned`),
    /// sorted last so they never crowd a governed one out.
    pub stalled: Vec<StalledClaim>,
    /// Every stalled claim on an item the digest sees
    /// ([`BehindSight::sees`]), failed ones and redacted ungoverned ones
    /// included: never one on an item it does not.
    pub stalled_count: usize,
    /// The stalled claims whose thread's last turn failed.
    pub failed_count: usize,
    /// Claims a job queued or running has held for [`JOB_HELD_AFTER_MS`] or
    /// more ([`job_held`]), each once however many such jobs hold it,
    /// longest held first (at most [`JOB_HELD_MOST`]): left out while there
    /// are none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub job_held: Vec<JobHeldClaim>,
    #[serde(skip_serializing_if = "is_zero")]
    pub job_held_count: usize,
    pub stuck: Vec<StuckItem>,
    pub stuck_count: usize,
    pub needs_recovery: Vec<RecoveryItem>,
    pub needs_recovery_count: usize,
    pub asks_for_hive: Vec<OpenAsk>,
    pub asks_for_hive_count: usize,
    pub member_asks: Vec<OpenAsk>,
    pub member_asks_count: usize,
    /// Of the asks to the member, those due a refresh
    /// ([`asks_to_refresh`]), longest unrefreshed first (at most
    /// [`ASKS_MOST`]): left out while there are none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub asks_to_refresh: Vec<OpenAsk>,
    #[serde(skip_serializing_if = "is_zero")]
    pub asks_to_refresh_count: usize,
    /// Open items an agent left on a member with no open ask to the owner
    /// about them, none answered since they last changed, and no hold in
    /// the ledger (at most [`ASKS_MOST`]): left out while there are none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unasked_on_member: Vec<UnaskedOnMember>,
    #[serde(skip_serializing_if = "is_zero")]
    pub unasked_on_member_count: usize,
    /// Items held outside, or parked, with nothing to wake them (at most
    /// [`ASKS_MOST`]): left out while there are none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unscheduled_outside: Vec<UnscheduledOutside>,
    #[serde(skip_serializing_if = "is_zero")]
    pub unscheduled_outside_count: usize,
    pub due: Vec<String>,
    pub due_count: usize,
    pub stale: Vec<StaleItem>,
    pub stale_count: usize,
    /// Days untouched before an item is stale (`stale_item_days`); 0: none is.
    pub stale_days: u32,
    /// The lanes the project's policy limits, by name; then the lanes it
    /// does not limit with [`UNLIMITED_LANE_BUSY`] or more claimed (limit 0).
    pub lanes: Vec<LaneLoad>,
    /// Placeable ready items first ([`ReadyItem::actionable`], the bounded
    /// roles with room taking turns), then those that say a hold note
    /// ([`ReadyItem::noted_alone`]), then those held back: at most
    /// [`READY_MOST`], or the page a [`ReadyFilter`] asked for.
    pub ready: Vec<ReadyItem>,
    pub ready_count: usize,
    /// Of every ready item the digest sees: those nothing holds back,
    /// those only the note they were handed on with does
    /// ([`ReadyItem::noted_alone`]), those a live ledger hold holds, and
    /// those that conflict with what is under way or overlap an owed item
    /// undecided (one held and in conflict is counted in both). One that
    /// only a writer waits on ([`ReadyItem::worker_conflict`]) is not in
    /// conflict: it holds nothing back, so it is counted among the
    /// actionable, never in `ready_conflicted_count` nor in the friction
    /// broad touches cause ([`friction`]).
    pub ready_actionable_count: usize,
    pub ready_noted_count: usize,
    pub ready_held_count: usize,
    pub ready_conflicted_count: usize,
    /// Where a filtered read's page of ready items stands ([`ReadyFilter`]):
    /// none for an unfiltered digest. Said beside the digest, not in it.
    #[serde(skip)]
    pub ready_page: Option<ReadyPage>,
    pub failed_routines: Vec<FailedRoutine>,
    pub failed_routines_count: usize,
    pub outcomes_ready: Vec<ReadyOutcome>,
    pub outcomes_ready_count: usize,
    pub ledger: CheckInLedger,
    /// The state of each seen hold's `release_item`, for the `Held:` line
    /// to say whether it closed, was dropped or is still to come. Only
    /// `release_item`s the digest kept (seen); not on the wire.
    #[serde(skip)]
    pub(crate) release_item_states: HashMap<ItemId, ItemState>,
    pub scorecards: Vec<CheckInScorecard>,
    /// Systemic friction the record counts from what the digest read
    /// ([`friction`]): idle capacity behind conflicts or holds, failing or
    /// churning check-ins, a stalled-claim pileup, a board queue building
    /// up. Left out while there is none: a healthy digest is not a byte
    /// longer.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub friction: Vec<String>,
    /// The project's discussions a member wrote in since the last periodic
    /// check-in (at most [`MEMBER_DISCUSSIONS_MOST`]), the settled first,
    /// then those marked `(at work: …)`, each newest first and named with
    /// its id; hidden check-ins and Wiki reviews aside, and only
    /// those the project's work and the caller see. Left out while there
    /// are none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub member_discussions: Vec<String>,
    /// How many such discussions there are, named or not (past
    /// [`MEMBER_DISCUSSIONS_MOST`], the rest is `+N more`).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub member_discussions_count: usize,
    /// The threads of `member_discussions`, in its order; not on the wire.
    #[serde(skip)]
    pub(crate) discussion_ids: Vec<ThreadId>,
    /// Those the project keeps whatever the digest has room to say
    /// ([`CheckInDigest::carried_after`]); not on the wire.
    #[serde(skip)]
    pub(crate) discussions_at_work: Vec<ThreadId>,
    /// A Horizon check is due: how long since the last one (else since the
    /// last check-in or beat). Left out on every other check-in, and, read
    /// as `project.check_in_state`, while no periodic check-in would open
    /// to carry it (`hub::periodic_would_open`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub horizon_check: Option<Millis>,
    /// How long idle a claim may be before its thread is nudged
    /// (`check_in_ops::stalled_after`): a governed claim idle less, never
    /// nudged nor stalled through a check-in, is healthy.
    #[serde(default, skip_serializing_if = "is_zero_millis")]
    pub nudge_after_ms: Millis,
    /// The project's nudges are off (`nudge_idle_mins` 0): `nudge_after_ms`
    /// is then the idle timer a claim is stalled past, and none is nudged.
    #[serde(skip)]
    pub nudges_off: bool,
    /// Stalled periodic check-ins before a claim is reclaimed
    /// (`reclaim_after_check_ins`; 0: never by count).
    #[serde(skip)]
    pub reclaim_after_check_ins: u32,
    /// How long idle before a claim is reclaimed (`reclaim_idle_mins`; 0:
    /// never by time).
    #[serde(skip)]
    pub reclaim_idle_ms: Millis,
    /// The connections the project's work may use that need attention
    /// (signed out, broken or failing; at most [`CONNECTIONS_MOST`]). Left
    /// out while every one is healthy.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub connections: Vec<ConnectionAttention>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub connections_count: usize,
    /// The board channels posted in since the last check-in (else the last
    /// day), most posts first (at most [`BOARD_ACTIVITY_MOST`]): only posts
    /// and replies (no tasks, notices or deleted ones), each by an author
    /// the project's work and the caller see. Left out while there are none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub board_activity: Vec<BoardActivity>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub board_activity_count: usize,
    /// Open outcomes not ready to close that more than one thread
    /// coordinates, that one does, or with no open item under them (at
    /// most [`ACTIVE_OUTCOMES_MOST`], splits first): only threads and items
    /// the project's work and the caller see. Left out while there are none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub active_outcomes: Vec<ActiveOutcome>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub active_outcomes_count: usize,
    /// The project's own playbooks (scoped to it, not the workspace's), by
    /// name then id (at most [`PLAYBOOKS_MOST`]), with their first steps, so
    /// a check-in can inspect a legacy playbook's steps and fold a fix into
    /// the `playbooks/` wiki pages or a rule (`rule_add`). Left out while
    /// there are none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub playbooks: Vec<DigestPlaybook>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub playbooks_count: usize,
    /// The project's live `rules` wiki page whole, so a check-in never
    /// spends a turn reading it: on every check-in, while it is compact
    /// (trimmed, not empty, at most [`RULES_INLINE_MOST_BYTES`]) and the
    /// reader may read the project's wiki (`wiki::scope_to_read`, as
    /// `wiki_read` weighs it). Left out otherwise (0 B). Rendered whole or
    /// not at all ([`render`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rules_page: Option<DigestRulesPage>,
}

// ------------------------------------------------------------------ roles

/// The project's roles that take handovers, Hive aside, by name then id.
fn project_roles(ctx: &Ctx, project: &ProjectId) -> R<Vec<Role>> {
    let of_project = format!("{} = ?", crate::schema::SCOPE_PROJECT);
    let mut roles: Vec<Role> = ctx
        .list::<Role>(&of_project, &[Sql::Text(project.to_string())])?
        .into_iter()
        .filter(|role| {
            matches!(&role.scope, Scope::Project { project: of } if of == project)
                && role.takes_handovers()
                && role.project_role != Some(ProjectRole::Hive)
        })
        .collect();
    roles.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.cmp(&b.id)));
    Ok(roles)
}

/// The free slots across a project's bounded roles that take handovers,
/// Hive aside: each role's `at_once` less what it counts as taken.
pub(crate) fn free_slots(ctx: &Ctx, project: &ProjectId) -> R<u32> {
    let mut free = 0i64;
    for role in project_roles(ctx, project)? {
        if let Some(limit) = role.at_once {
            free += i64::from(limit).saturating_sub(hub::role_used(ctx, &role)?).max(0);
        }
    }
    Ok(u32::try_from(free).unwrap_or(u32::MAX))
}

/// The free slots of the roles [`role_rooms`] read: each bounded role's
/// free room summed, as [`free_slots`] counts it.
fn slots_free(roles: &[RoleRoom]) -> u32 {
    let free: i64 = roles.iter().filter_map(|role| role.free).sum();
    u32::try_from(free).unwrap_or(u32::MAX)
}

/// Each of the project's roles that take handovers with its room, and how
/// many ready items held for it the digest sees (`behind_seen`): one it
/// does not see is never counted, nor is one an open ask holds back (a
/// blocking one, or any about a gated item: `hub::project_ask_blocked`),
/// nor one under an outcome that is not open (`hub::outcome_open`), as the
/// digest's ready items leave it out. Of those, `actionable` counts the
/// ones that may be placed now: no Hive thread placing it, and nothing the
/// digest weighs holding it back ([`Weighed::placeable`]).
/// `ledger` and `busy` are the digest's own, read once; each outcome and
/// placing thread is read once a pass.
///
/// Its `active` and `free` alone are held to nobody's sight: they are the
/// role's whole room (`hub::role_used`), what the hub weighs every start
/// against, so a thread working in the role that the reader does not see
/// still takes its slot. Held to sight they would offer room that is not
/// there, and what is placed in it would only wait. They are bare numbers
/// of the project's own role: which threads take the slots, their titles
/// and what they work on are said only where [`AskSight`] and
/// [`BehindSight`] see them.
fn role_rooms(ctx: &Ctx, project: &ProjectId, ledger: &CheckInLedger, busy: &hub::Busy, behind_seen: &mut BehindSight<'_>, notes: &mut Notes<'_>) -> R<Vec<RoleRoom>> {
    // Ready items held for each role, room or not, and those placeable now.
    let mut ready: BTreeMap<RoleId, (u32, u32)> = BTreeMap::new();
    let mut blocked: Option<hub::AskBlocked> = None;
    let mut open = OpenOutcomes::default();
    let mut placers = hub::Placers::default();
    for item in ctx.list::<Item>(
        "project = ? AND state = 'open' AND claim_thread IS NULL AND IFNULL(waits_open, 0) = 0 AND holder_kind = 'agent'",
        &[Sql::Text(project.to_string())],
    )? {
        if let (true, Holder::Agent { role: Some(role) }) = (hub::placeable(&item, false), &item.holder) {
            if !open.of(ctx, &item)? {
                continue;
            }
            if blocked.is_none() {
                blocked = Some(hub::project_ask_blocked(ctx, project, &mut behind_seen.work)?);
            }
            if blocked.as_ref().is_some_and(|b| b.blocks(&item, true)) {
                continue;
            }
            if !behind_seen.sees(ctx, &item)? {
                continue;
            }
            let counts = ready.entry(role.clone()).or_default();
            counts.0 += 1;
            // Placed by a Hive thread now, or about to be by its own
            // worker (`hub::Placers::being_placed`): not this check-in's to place.
            let placing_now = placers.being_placed(ctx, &item)?;
            // What the hub holds back as its own (`hub::hub_holds`) is one
            // `busy` blocks, so its conflict counts it out too.
            if !placing_now && Weighed::of(ctx, &item, ledger, busy, behind_seen, notes)?.placeable() {
                counts.1 += 1;
            }
        }
    }
    let mut rooms = Vec::new();
    for role in project_roles(ctx, project)? {
        let active = hub::role_used(ctx, &role)?;
        let (ready, actionable) = ready.get(&role.id).copied().unwrap_or((0, 0));
        rooms.push(RoleRoom {
            free: role.at_once.map(|limit| i64::from(limit).saturating_sub(active).max(0)),
            ready,
            actionable,
            name: flat(&role.name),
            role: role.id,
            active,
            at_once: role.at_once,
        });
    }
    Ok(rooms)
}

/// Whether each outcome an item is under is open ([`hub::outcome_open`]),
/// read once an outcome for a pass: nothing is written between.
#[derive(Default)]
struct OpenOutcomes(HashMap<OutcomeId, bool>);

impl OpenOutcomes {
    fn of(&mut self, ctx: &Ctx, item: &Item) -> R<bool> {
        let Some(outcome) = &item.outcome else { return Ok(true) };
        if let Some(open) = self.0.get(outcome) {
            return Ok(*open);
        }
        let open = hub::outcome_open(ctx, item)?;
        self.0.insert(outcome.clone(), open);
        Ok(open)
    }
}

/// The first owed item `item` has an undecided overlap with that the
/// digest sees. One across a sealed wall, or on a work item naming an item
/// an assistant's conversation held from work owes, is kept only by a
/// record from before (a rewall and the upgrade pass drop it, and
/// `item.file` writes none on the work item): never named.
fn seen_overlap(ctx: &Ctx, item: &Item, behind_seen: &mut BehindSight<'_>) -> R<Option<ItemId>> {
    for overlap in item.overlaps.iter().filter(|o| o.decision == Decision::Undecided) {
        if let Some(other) = ctx.get::<Item>(overlap.other.as_str())? {
            if other.state.owed() && behind_seen.sees(ctx, &other)? {
                return Ok(Some(overlap.other.clone()));
            }
        }
    }
    Ok(None)
}

// ------------------------------------------------------------------ board

/// The board's queues as `gate` lets its reader see them: tasks by state,
/// threads marked ready by channel and live leases, each counted only in a
/// channel the gate allows (a reader no channel is held from is counted
/// by the indexes alone).
fn board_depth(ctx: &Ctx, project: &ProjectId, gate: &crate::board::ReadGate) -> R<BoardDepth> {
    let of = [Sql::Text(project.to_string())];
    // Each channel's path, once, and whether it is archived: none for one
    // the gate does not allow (or not the project's).
    let mut allowed: HashMap<BoardChannelId, Option<(bool, String)>> = HashMap::new();
    let mut path_of = |channel: &BoardChannelId| -> R<Option<(bool, String)>> {
        if !allowed.contains_key(channel) {
            let path = ctx.get::<BoardChannel>(channel.as_str())?.filter(|c| c.project == *project && gate.allows(&c.path)).map(|c| (c.archived, flat(&c.path)));
            allowed.insert(channel.clone(), path);
        }
        Ok(allowed.get(channel).cloned().flatten())
    };
    let mut by_channel: BTreeMap<BoardChannelId, u32> = BTreeMap::new();
    for label in ctx.list::<BoardLabel>("project = ? AND key = 'status' AND value = 'ready' AND post = root", &of)? {
        *by_channel.entry(label.channel).or_default() += 1;
    }
    let mut ready_threads = Vec::new();
    for (channel, n) in by_channel {
        if let Some((false, path)) = path_of(&channel)? {
            ready_threads.push((path, n));
        }
    }
    // Most first, then by path: the deepest queue leads.
    ready_threads.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let leases_sql = "project = ? AND state = 'live' AND until > ?";
    // No channel held back (a member, the hub, or a seat no grant narrows):
    // counted by the indexes alone.
    if gate.allows_every_channel() {
        let count = |states: &str| ctx.count(RowKind::BoardPost, &format!("project = ? AND task_state IN ({states})"), &of);
        return Ok(BoardDepth {
            open: count("'ready', 'waiting'")?,
            claimed: count("'claimed'")?,
            blocked: count("'blocked'")?,
            ready_threads,
            leases: ctx.count(RowKind::BoardClaim, leases_sql, &[of[0].clone(), Sql::Integer(ctx.now)])?,
        });
    }
    // Held to the gate: the open tasks by channel and state, counted down
    // the index on a task's state, and the live leases by channel, each
    // channel's path read once.
    let mut depth = BoardDepth { ready_threads, ..BoardDepth::default() };
    let mut tasks: Vec<(BoardChannelId, String)> = Vec::new();
    {
        let mut stmt = ctx.conn.prepare_cached(&open_tasks_sql())?;
        let mut rows = stmt.query([project.as_str()])?;
        while let Some(row) = rows.next()? {
            let (Ok(channel), Ok(state)) = (row.get::<_, String>(0), row.get::<_, String>(1)) else { continue };
            if let Ok(channel) = channel.parse::<BoardChannelId>() {
                tasks.push((channel, state));
            }
        }
    }
    for (channel, state) in tasks {
        if path_of(&channel)?.is_none() {
            continue;
        }
        match state.as_str() {
            "ready" | "waiting" => depth.open += 1,
            "claimed" => depth.claimed += 1,
            _ => depth.blocked += 1,
        }
    }
    for lease in ctx.list::<BoardClaim>(leases_sql, &[of[0].clone(), Sql::Integer(ctx.now)])? {
        if path_of(&lease.channel)?.is_some() {
            depth.leases += 1;
        }
    }
    Ok(depth)
}

// ------------------------------------------------------------------ delta

fn named(title: &str, id: &str) -> String {
    format!("{} `{id}`", cut(title, TITLE_CHARS))
}

/// Of the rows `candidates` of `row`, those an event of these kinds was
/// written for after `since`: each once, in the order the first of those
/// events was written, this command's own as well as the record's. Each
/// row's events are read by the row (`events_row`), never the history
/// whole; a row with such an event was written after `since`, so the
/// candidates are read from the rows written since.
fn written_after(ctx: &Ctx, since: Revision, row: RowKind, candidates: Vec<String>, kinds: &[EventKind]) -> R<Vec<String>> {
    let mut first = ctx.conn.prepare_cached(&first_event_sql(kinds))?;
    let mut firsts: Vec<(u64, String)> = Vec::new();
    for id in candidates {
        let kept: Option<i64> = first.query_row(rusqlite::params![row.as_str(), id, since.0 as i64], |r| r.get(0))?;
        // This command's own come after every event the record keeps.
        let own = ctx.events.iter().filter(|e| e.row.id == id && kinds.contains(&e.kind)).map(|e| e.seq).min();
        if let Some(seq) = kept.map(|seq| seq as u64).or(own) {
            firsts.push((seq, id));
        }
    }
    firsts.sort();
    Ok(firsts.into_iter().map(|(_, id)| id).collect())
}

/// What [`written_after`] reads a row's first event of these kinds with.
pub(crate) fn first_event_sql(kinds: &[EventKind]) -> String {
    let named: Vec<String> = kinds.iter().map(|kind| format!("'{}'", kind.as_str())).collect();
    format!("SELECT MIN(seq) FROM events WHERE row_kind = ?1 AND row_id = ?2 AND rev > ?3 AND kind IN ({})", named.join(", "))
}

/// A project's (`?1`) items closed or dropped, written after a revision
/// (`?2`): read down the index on them (`schema::ITEM_PROJECT_STATE_REV`,
/// its expression written exactly so).
pub(crate) const CLOSED_SINCE: &str = "SELECT id FROM r_item WHERE gone = 0 AND ifnull(project, '') = ?1 AND state IN ('closed', 'dropped') AND rev > ?2";
/// A project's (`?`) open items nobody claims that wait on nothing, written
/// after a revision (`?`): read as [`CLOSED_SINCE`] is.
pub(crate) const FREED_SINCE: &str = "ifnull(project, '') = ? AND state = 'open' AND claim_thread IS NULL AND IFNULL(waits_open, 0) = 0 AND rev > ?";
/// A project's (`?1`) asks answered, written after a revision (`?2`): read
/// down an index on `state`.
pub(crate) const ANSWERED_SINCE: &str = "SELECT id FROM r_ask WHERE gone = 0 AND state = 'answered' AND rev > ?2 AND json_extract(body, '$.project') = ?1";

/// The ids `sql` reads.
fn ids_where(ctx: &Ctx, sql: &str, params: &[Sql]) -> R<Vec<String>> {
    let mut stmt = ctx.conn.prepare_cached(sql)?;
    let ids = stmt.query_map(rusqlite::params_from_iter(params.iter()), |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
    Ok(ids)
}

/// When revision `since` was written: the time of its first event, or of
/// the first after it (none: nothing has been written since).
pub(crate) fn time_of(ctx: &Ctx, since: Revision) -> R<Option<Millis>> {
    Ok(ctx
        .conn
        .prepare_cached("SELECT at FROM events WHERE rev >= ? ORDER BY rev LIMIT 1")?
        .query_row([since.0 as i64], |r| r.get(0))
        .optional()?
        .or_else(|| ctx.events.first().map(|e| e.at)))
}

/// What changed since the last periodic check-in opened at `since`, each
/// counted once by what happened rather than by its row being written
/// again: items closed or dropped and asks answered by their events after
/// it, asks raised by when they were made, and items unblocked by when
/// their last wait was resolved. Asks the project's work does not see
/// (`seen`) are not counted, nor are items the digest does not see
/// (`behind_seen`): closed, unblocked, lapsed, reclaimed or said stuck,
/// one it does not see is neither named nor counted. Nor is a failed turn
/// of a thread it does not see (`seen`, [`failed_turns`]).
///
/// Read from no further back than [`DELTA_LOOKBACK_MS`]: a project whose
/// last check-in is older reads from the newest revision that old
/// (`rev_at_or_before`, a search on the events' sequence), so none of its
/// reads walks weeks of history inside the tick's write or a
/// `project.check_in_state` read, and the delta says it was capped.
fn delta(ctx: &Ctx, project: &Project, since: Revision, seen: &mut AskSight<'_>, behind_seen: &mut BehindSight<'_>) -> R<Delta> {
    let last = since;
    let since = match rev_at_or_before(ctx.conn, ctx.now.saturating_sub(DELTA_LOOKBACK_MS))? {
        Some(floor) if floor > since.0 => Revision(floor),
        _ => since,
    };
    let capped_from_rev = (since != last).then_some(last.0);
    let rev = Sql::Integer(since.0 as i64);
    let of = Sql::Text(project.id.to_string());
    let mut closed = Vec::new();
    let candidates = ids_where(ctx, CLOSED_SINCE, &[of.clone(), rev.clone()])?;
    for id in written_after(ctx, since, RowKind::Item, candidates, &[EventKind::ItemClosed, EventKind::ItemDropped])? {
        if let Some(item) = ctx.get::<Item>(&id)?.filter(|i| i.project.as_ref() == Some(&project.id) && matches!(i.state, ItemState::Closed | ItemState::Dropped)) {
            if behind_seen.sees(ctx, &item)? {
                closed.push(item);
            }
        }
    }
    let mut raised = Vec::new();
    for ask in ctx.list::<Ask>("created_rev > ? AND json_extract(body, '$.project') = ?", &[rev.clone(), of.clone()])? {
        if seen.sees(ctx, &ask)? {
            raised.push(ask);
        }
    }
    raised.sort_by(|a, b| a.created_rev.cmp(&b.created_rev).then_with(|| a.id.cmp(&b.id)));
    let mut answered = Vec::new();
    let candidates = ids_where(ctx, ANSWERED_SINCE, &[of.clone(), rev.clone()])?;
    for id in written_after(ctx, since, RowKind::Ask, candidates, &[EventKind::AskAnswered])? {
        if let Some(ask) = ctx.get::<Ask>(&id)?.filter(|a| a.project.as_ref() == Some(&project.id) && a.state == AskState::Answered) {
            if seen.sees(ctx, &ask)? {
                answered.push(ask);
            }
        }
    }
    // Ready now, and its last wait resolved since: written again for any
    // other reason (reserved, released, a new item behind it, a hold), an
    // item ready long before is never counted again. Since is by the
    // revision it was resolved at, as every other count here is: one
    // resolved as the last check-in opened (that revision, the same
    // millisecond) was the last one's, never this one's too. A resolution
    // kept before its revision was goes by its time.
    let mut unblocked: Vec<Item> = Vec::new();
    let from = time_of(ctx, since)?;
    for item in ctx.list::<Item>(FREED_SINCE, &[of, rev])? {
        let last = item.waits_on.iter().filter_map(|w| w.resolved.as_ref()).max_by_key(|r| (r.at, r.rev));
        let freed = item.open_waits().next().is_none()
            && last.is_some_and(|r| match r.rev {
                Some(at) => at > since,
                None => from.is_some_and(|from| r.at >= from),
            });
        if freed && behind_seen.sees(ctx, &item)? {
            unblocked.push(item);
        }
    }
    unblocked.sort_by(|a, b| a.rank.cmp(&b.rank).then_with(|| a.id.cmp(&b.id)));
    let items = |rows: &[Item]| rows.iter().take(DELTA_NAMED).map(|i| named(&i.title, i.id.as_str())).collect::<Vec<_>>();
    let asks = |rows: &[Ask]| rows.iter().take(DELTA_NAMED).map(|a| named(&a.title, a.id.as_str())).collect::<Vec<_>>();
    let lost = item_events(ctx, &project.id, since, &[EventKind::ItemLeaseLapsed, EventKind::ItemClaimReclaimed, EventKind::ItemStuck], behind_seen)?;
    let of = |kind: EventKind| lost.get(&kind).copied().unwrap_or(0);
    Ok(Delta {
        failed_turns: failed_turns(ctx, &project.id, since, seen)?,
        claims_lapsed: of(EventKind::ItemLeaseLapsed),
        claims_reclaimed: of(EventKind::ItemClaimReclaimed),
        items_stuck: of(EventKind::ItemStuck),
        since_rev: since.0,
        capped_from_rev,
        closed: items(&closed),
        closed_count: closed.len(),
        asks_raised: asks(&raised),
        asks_raised_count: raised.len(),
        asks_answered: asks(&answered),
        asks_answered_count: answered.len(),
        unblocked: items(&unblocked),
        unblocked_count: unblocked.len(),
        free_slots_was: project.check_in_scorecards.last().map(|card| card.free_slots_after),
    })
}

/// What [`item_events`] reads a project's items' events of these kinds
/// written after a revision with (`?1` the revision, `?2` the row kind,
/// `?3` the project).
///
/// Read from the events after the revision (`events_rev`), each joined to
/// its item by id: `CROSS JOIN` keeps the events the outer loop, and the
/// unary `+` on `row_kind` keeps SQLite from reading every item event the
/// history ever held down `events_row` (`row_kind = ?`) instead, the plan
/// it otherwise picks.
pub(crate) fn item_events_sql(kinds: &[EventKind]) -> String {
    let named: Vec<String> = kinds.iter().map(|kind| format!("'{}'", kind.as_str())).collect();
    format!(
        "SELECT DISTINCT e.kind, e.row_id FROM events e CROSS JOIN {} i ON i.id = e.row_id \
         WHERE e.rev > ?1 AND +e.row_kind = ?2 AND e.kind IN ({}) AND i.project = ?3",
        crate::schema::table(RowKind::Item),
        named.join(", ")
    )
}

/// How many of the project's items each of `kinds` of event names after
/// `since`, each item once per kind, in one read of the record's events
/// (joined to the project's items) and those of this command's own. Only
/// items the digest sees (`behind_seen`) count: one no longer there cannot
/// be told whose it was, and counts nowhere.
fn item_events(ctx: &Ctx, project: &ProjectId, since: Revision, kinds: &[EventKind], behind_seen: &mut BehindSight<'_>) -> R<HashMap<EventKind, usize>> {
    let sql = item_events_sql(kinds);
    let mut seen: std::collections::HashSet<(EventKind, String)> = std::collections::HashSet::new();
    {
        let mut stmt = ctx.conn.prepare_cached(&sql)?;
        let mut rows = stmt.query(rusqlite::params![since.0 as i64, RowKind::Item.as_str(), project.as_str()])?;
        while let Some(row) = rows.next()? {
            if let Some(kind) = EventKind::parse(&row.get::<_, String>(0)?) {
                seen.insert((kind, row.get(1)?));
            }
        }
    }
    for event in ctx.events.iter().filter(|e| kinds.contains(&e.kind) && e.row.kind == RowKind::Item) {
        if ctx.get::<Item>(&event.row.id)?.is_some_and(|i| i.project.as_ref() == Some(project)) {
            seen.insert((event.kind, event.row.id.clone()));
        }
    }
    let mut counts = HashMap::new();
    for (kind, id) in seen {
        let Some(item) = ctx.get::<Item>(&id)? else { continue };
        if behind_seen.sees(ctx, &item)? {
            *counts.entry(kind).or_default() += 1;
        }
    }
    Ok(counts)
}

/// What [`failed_turns`] holds the events after its revision to (`?2` the
/// turn-ended kind), read with [`crate::store::read_events_since_where`].
pub(crate) const FAILED_TURNS_WHERE: &str = "kind = ?2 AND json_extract(detail, '$.how') = 'failed'";

/// How many turns of the project's threads failed after `since`, each
/// counted once, those of this command's own as well as the record's. Only
/// those of threads the digest sees (`seen`, [`AskSight::thread_seen`]):
/// there, none of the assistant's conversations, across no sealed wall and
/// straddling none, and seen by the caller. One of a thread that is gone,
/// whose it was cannot be told, counts nowhere.
fn failed_turns(ctx: &Ctx, project: &ProjectId, since: Revision, seen: &mut AskSight<'_>) -> R<usize> {
    let mut events = crate::store::read_events_since_where(ctx.conn, since, FAILED_TURNS_WHERE, &[Sql::Text(EventKind::TurnEnded.as_str().to_owned())])?;
    events.extend(ctx.events.iter().filter(|e| e.kind == EventKind::TurnEnded && e.detail["how"] == "failed").cloned());
    let mut of: HashMap<String, bool> = HashMap::new();
    let mut n = 0;
    for event in events {
        let ours = match of.get(&event.row.id) {
            Some(ours) => *ours,
            None => {
                let ours = match ctx.get::<Thread>(&event.row.id)?.filter(|t| t.project.as_ref() == Some(project)) {
                    Some(thread) => seen.thread_seen(ctx, &thread.id)?,
                    None => false,
                };
                of.insert(event.row.id.clone(), ours);
                ours
            }
        };
        if ours {
            n += 1;
        }
    }
    Ok(n)
}

/// Which asks a project's digest names: those the project's own work
/// sees whole, as a Hive thread of it finds an ask named by its id
/// (`setting::Viewer::sees_ask`, as `setting::hive_sees_ask` reads it):
/// across no sealed wall either way, not raised, merged or on an item in
/// any of the assistant's conversations, and nothing a setting or sign-in
/// it names kept from that work. Every thread it was asked or merged from
/// is there and seen (one that is gone fails closed, whose it was cannot be
/// told, but for a hidden check-in the hub swept, [`AskSight::swept_seen`]),
/// every item it names (its own, a merged draft's, the one a draft
/// closes once sent) is there; and, read for a caller (`caller`), the
/// caller sees every one of those threads and each live thread that owes
/// one of those items too.
pub(crate) struct AskSight<'a> {
    project: ProjectId,
    viewer: Option<crate::reduce::sight::Viewer>,
    caller: Option<&'a dyn Fn(&ThreadId) -> bool>,
    threads: HashMap<ThreadId, bool>,
    known: HashMap<AskId, bool>,
}

impl<'a> AskSight<'a> {
    pub(crate) fn new(project: &ProjectId, caller: Option<&'a dyn Fn(&ThreadId) -> bool>) -> AskSight<'a> {
        AskSight { project: project.clone(), viewer: None, caller, threads: HashMap::new(), known: HashMap::new() }
    }

    pub(crate) fn sees(&mut self, ctx: &Ctx, ask: &Ask) -> R<bool> {
        if let Some(seen) = self.known.get(&ask.id) {
            return Ok(*seen);
        }
        let seen = self.ask_seen(ctx, ask)?;
        self.known.insert(ask.id.clone(), seen);
        Ok(seen)
    }

    fn ask_seen(&mut self, ctx: &Ctx, ask: &Ask) -> R<bool> {
        // The thread that asked and every thread a draft was merged from.
        for thread in ask.thread.iter().chain(ask.merged.iter().filter_map(|m| m.thread.as_ref())) {
            if !self.thread_seen(ctx, thread)? && !self.swept_seen(ctx, thread)? {
                return Ok(false);
            }
        }
        // Every item it names: one that is gone cannot be told whose it
        // was. A live thread that owes one is the caller's to see too; one
        // that is gone leaves the item to its project (`Viewer::sees_item`),
        // but keeps the ask from whom it did where it went after the ask was
        // raised (`Viewer::sees_ask`, below).
        for id in crate::reduce::setting::ask_items(ask) {
            let Some(item) = ctx.get::<Item>(id.as_str())? else { return Ok(false) };
            if let (Some(sees), Some(owner)) = (self.caller, &item.thread) {
                if !sees(owner) && ctx.get::<Thread>(owner.as_str())?.is_some() {
                    return Ok(false);
                }
            }
        }
        // The whole of it, as the project's work reads an ask.
        self.viewer(ctx)?.sees_ask(ctx, ask)
    }

    fn viewer(&mut self, ctx: &Ctx) -> R<&crate::reduce::sight::Viewer> {
        if self.viewer.is_none() {
            self.viewer = Some(crate::reduce::sight::Viewer::work(ctx, Some(&self.project))?);
        }
        Ok(self.viewer.as_ref().expect("made above"))
    }

    /// Whether a thread is a hidden check-in the hub has swept whose asks
    /// the project's work, and the caller, may still read
    /// (`swept::sees_swept_hidden_worker`). For an ask's threads alone:
    /// never one that claims, runs or is told of
    /// ([`AskSight::thread_seen`]).
    fn swept_seen(&mut self, ctx: &Ctx, thread: &ThreadId) -> R<bool> {
        if self.caller.is_some_and(|sees| !sees(thread)) {
            return Ok(false);
        }
        let viewer = self.viewer(ctx)?;
        Ok(crate::reduce::swept::sees_swept_hidden_worker(ctx.conn, None, &viewer.mine, thread)?.is_some())
    }

    /// Whether the digest sees a thread: there (one that is gone fails
    /// closed), none of the assistant's conversations, across no sealed
    /// wall from the project's work, and seen by the caller. Worked out
    /// once a thread.
    pub(crate) fn thread_seen(&mut self, ctx: &Ctx, thread: &ThreadId) -> R<bool> {
        if let Some(seen) = self.threads.get(thread) {
            return Ok(*seen);
        }
        let seen = self.thread_seen_now(ctx, thread)?;
        self.threads.insert(thread.clone(), seen);
        Ok(seen)
    }

    fn thread_seen_now(&mut self, ctx: &Ctx, thread: &ThreadId) -> R<bool> {
        if self.caller.is_some_and(|sees| !sees(thread)) {
            return Ok(false);
        }
        // A thread that is gone: what it was cannot be told.
        let Some(row) = ctx.get::<Thread>(thread.as_str())? else { return Ok(false) };
        if crate::reduce::assistant::held_from_work(ctx.conn, &row)? {
            return Ok(false);
        }
        let viewer = self.viewer(ctx)?;
        crate::reduce::ask::walls_seen(ctx, &viewer.mine, &row)
    }

    /// The thread claiming `item`, when the project's check-in governs its
    /// claim and may say anything of it: the caller (if any) sees it, it is
    /// there, none of the assistant's conversations and across no sealed
    /// wall from the project's work ([`Self::thread_seen`]), and it is not
    /// another project's work and still sees the item
    /// (`check_in_ops::claim_governed_by_project`). Else None, the same for
    /// every such reason.
    pub(crate) fn governed_claim_thread(&mut self, ctx: &Ctx, item: &Item, thread_id: &ThreadId) -> R<Option<Thread>> {
        if !self.thread_seen(ctx, thread_id)? {
            return Ok(None);
        }
        let Some(thread) = ctx.get::<Thread>(thread_id.as_str())? else { return Ok(None) };
        if !crate::check_in_ops::claim_governed_by_project(ctx, &self.project, item, &thread)? {
            return Ok(None);
        }
        Ok(Some(thread))
    }
}

// -------------------------------------------------------- stalled claims

/// A thread's open asks, by id, as [`hub::open_blocking_asks`] orders them.
fn open_asks_of(ctx: &Ctx, thread: &ThreadId) -> R<Vec<Ask>> {
    let mut asks = ctx.list::<Ask>("thread = ? AND state = 'open'", &[Sql::Text(thread.to_string())])?;
    asks.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(asks)
}

/// The first of a thread's open `asks` that blocks it and that the digest
/// sees whole ([`AskSight::sees`]: the asker, each merged draft's thread,
/// every item it names and the caller's own sight). One it does not see
/// (across a sealed wall, say) is never named, nor hinted at: none, as with
/// no ask.
fn seen_blocking_ask(ctx: &Ctx, asks: &[Ask], seen: &mut AskSight<'_>) -> R<Option<AskId>> {
    for ask in asks.iter().filter(|ask| ask.blocking) {
        if seen.sees(ctx, ask)? {
            return Ok(Some(ask.id.clone()));
        }
    }
    Ok(None)
}

/// Whether one of a thread's open `asks` keeps it from idling
/// (`check_in_ops::own_ask_holds`), of those the digest sees whole
/// ([`AskSight::sees`]).
fn asks_hold(ctx: &Ctx, asks: &[Ask], seen: &mut AskSight<'_>) -> R<bool> {
    for ask in asks.iter().filter(|ask| crate::check_in_ops::own_ask_holds(ask)) {
        if seen.sees(ctx, ask)? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Whether a governed claim waits on purpose ([`StalledClaim::waiting`]):
/// its item is not stuck, its thread not archived, and it waits on something
/// still open, or on an open ask for the member (not `for_hive`) that the
/// digest sees whole ([`AskSight::sees`]): one of its thread's own (`asks`),
/// or one that holds its item (`held`, `check_in_ops::member_ask_holds`).
/// One the digest does not see is as if it were not there.
///
/// A wait open past its `stuck_after` still counts, on purpose, as in
/// `hub::claim_waits_healthily`, which says why.
fn claim_waiting(ctx: &Ctx, item: &Item, thread: &Thread, asks: &[Ask], held: bool, seen: &mut AskSight<'_>) -> R<bool> {
    if item.stuck.is_some() || thread.state == ThreadState::Archived {
        return Ok(false);
    }
    if held || item.open_waits().next().is_some() {
        return Ok(true);
    }
    for ask in asks.iter().filter(|ask| ask.for_hive.is_none()) {
        if seen.sees(ctx, ask)? {
            return Ok(true);
        }
    }
    Ok(false)
}

fn stalled(ctx: &Ctx, project: &ProjectId, policy: &CheckInPolicy, seen: &mut AskSight<'_>, behind_seen: &mut BehindSight<'_>, why: Option<WhyTold<'_>>) -> R<Vec<StalledClaim>> {
    let mut out = Vec::new();
    // Each claiming thread's open asks, read once however many it holds.
    let mut asked: HashMap<ThreadId, Vec<Ask>> = HashMap::new();
    for item in ctx.list::<Item>("project = ? AND state = 'open' AND claim_thread IS NOT NULL", &[Sql::Text(project.to_string())])? {
        // An item not seen is not named at all, nor counted: one owed by no
        // thread always is, however far its claim's thread went.
        if !behind_seen.sees(ctx, &item)? {
            continue;
        }
        let Some(claim) = &item.claim else { continue };
        // A claim the check-in does not govern, before anything of its
        // thread is read: named the same whatever that thread does (running
        // or not, gone or not), so its presence says nothing either.
        let Some(thread) = seen.governed_claim_thread(ctx, &item, &claim.thread)? else {
            out.push(StalledClaim {
                item: item.id.clone(),
                title: cut(&item.title, TITLE_CHARS),
                role: None,
                thread: None,
                ungoverned: true,
                idle_ms: None,
                lease_left_ms: claim.lease_until.saturating_sub(ctx.now),
                nudged: false,
                idle_check_ins: 0,
                failed: false,
                failed_ms: None,
                failure_reason: None,
                queued_count: 0,
                blocked_by: None,
                waiting: false,
                interrupted_ms: None,
                interrupted_reason: None,
                sweep_eligible: false,
            });
            continue;
        };
        // Running, waiting for room, holding background work, at work
        // through a live job, a helper or a peer it waits on, or at rest
        // until something set to wake it does: moving. But one whose item
        // says itself that it waits is named, as waiting, when nothing but
        // a wake keeps it.
        match crate::check_in_ops::claim_kept_by(ctx, &item, &thread)? {
            Some(crate::check_in_ops::ActiveWork::WakeToCome) if item.open_waits().next().is_some() => {}
            Some(_) => continue,
            None => {}
        }
        // Idle by the hub's own sweep clock (`check_in_ops::last_active`):
        // once nudged, from its activity frozen then, whatever turns its
        // thread took since, so a claim nearest its reclaim sorts first.
        let last = crate::check_in_ops::last_active(ctx, &item, claim, &thread)?;
        let role = match &thread.role {
            Some(role) => ctx.get::<Role>(role.as_str())?.map(|r| flat(&r.name)),
            None => None,
        };
        let failed = crate::check_in_ops::failed_turn(&thread);
        let queued_count = thread.queued.len();
        // Interrupted with messages still waiting: at rest, but not done.
        let interrupted = (failed.is_none() && queued_count > 0 && matches!(thread.state, ThreadState::Warm | ThreadState::Asleep))
            .then_some(thread.last_turn.as_ref())
            .flatten()
            .filter(|turn| turn.how == HowEnded::Interrupted);
        // Why it ended, as the reader is told it.
        let reason = |turn: &TurnOver| {
            let words = match why {
                Some(told) => told(WentWrong::Turn(&thread)),
                None => turn.reason.clone(),
            };
            words.map(|r| cut(&r, WORDS_CHARS)).filter(|r| !r.is_empty())
        };
        let asks: &[Ask] = match asked.entry(thread.id.clone()) {
            Entry::Occupied(read) => read.into_mut(),
            Entry::Vacant(unread) => unread.insert(open_asks_of(ctx, &thread.id)?),
        };
        // What the sweep skips is never said due: the same checks it makes
        // (`check_in_ops::sweep_one`). Its work was read above: none under
        // way. An ask the digest does not see, its thread's own or another's
        // about the item, is as if it were not there, so this never hints at
        // one: the claim is said due though the sweep leaves it.
        let on_purpose = crate::check_in_ops::waits_on_purpose(&item);
        let held = !on_purpose && crate::check_in_ops::member_ask_holds(ctx, &item, |ask| seen.sees(ctx, ask))?;
        let sweep_eligible = !on_purpose
            && (!held || crate::check_in_ops::failed_claim_due(ctx, policy, claim, &thread)?.is_some())
            && !crate::check_in_ops::hives_own(ctx, &thread)?
            && !asks_hold(ctx, asks, seen)?;
        out.push(StalledClaim {
            sweep_eligible,
            failed: failed.is_some(),
            failed_ms: failed.map(|turn| ctx.now.saturating_sub(turn.at).max(0)),
            failure_reason: failed.and_then(reason),
            queued_count,
            blocked_by: seen_blocking_ask(ctx, asks, seen)?,
            waiting: claim_waiting(ctx, &item, &thread, asks, held, seen)?,
            interrupted_ms: interrupted.map(|turn| ctx.now.saturating_sub(turn.at).max(0)),
            interrupted_reason: interrupted.and_then(reason),
            title: cut(&item.title, TITLE_CHARS),
            item: item.id.clone(),
            role,
            thread: Some(thread.id.clone()),
            ungoverned: false,
            idle_ms: last.map(|at| ctx.now.saturating_sub(at).max(0)),
            lease_left_ms: claim.lease_until.saturating_sub(ctx.now),
            nudged: claim.nudged_at.is_some(),
            idle_check_ins: claim.idle_check_ins,
        });
    }
    // Governed claims first: failed first, the longest failed first; then
    // those interrupted with messages waiting; then oldest idle first, a
    // thread that never did anything idlest. Then the
    // ungoverned ones, nearest their lease's end first: never crowding a
    // governed claim out past the cap.
    out.sort_by(|a, b| {
        a.ungoverned.cmp(&b.ungoverned).then_with(|| {
            if a.ungoverned {
                a.lease_left_ms.cmp(&b.lease_left_ms).then_with(|| a.item.cmp(&b.item))
            } else {
                b.failed
                    .cmp(&a.failed)
                    .then_with(|| b.interrupted_ms.is_some().cmp(&a.interrupted_ms.is_some()))
                    .then_with(|| b.failed_ms.cmp(&a.failed_ms))
                    .then_with(|| b.idle_ms.unwrap_or(Millis::MAX).cmp(&a.idle_ms.unwrap_or(Millis::MAX)))
                    .then_with(|| a.item.cmp(&b.item))
            }
        })
    });
    Ok(out)
}

/// The jobs queued or running since a time (bound to `?`) or before, found
/// through the job index on [`crate::schema::JOB_ACTIVE`] among the live
/// jobs alone. `+` keeps the time off the index on a job's thread and time
/// (`schema::JOB_THREAD_AT`): with statistics, SQLite would else skip
/// through that one, over every job there ever was.
pub(crate) fn long_jobs_sql() -> String {
    format!("({}) = 1 AND +json_extract(body, '$.at') <= ?", crate::schema::JOB_ACTIVE)
}

/// The project's claims a long job holds ([`JobHeldClaim`]): one entry a
/// claim, with the oldest such job of its thread and how many more there
/// are, longest held first. So a thread of many jobs takes no more of the
/// [`JOB_HELD_MOST`] named than it has claims. Read from the live jobs that
/// old alone, most often none, then the claims of the threads they name.
///
/// Only a claim the project's check-in governs, on an item the digest sees
/// ([`AskSight::governed_claim_thread`], [`BehindSight::sees`]), and only a
/// job whose own thread it sees too: one across a sealed wall is never named
/// nor hinted at, not by a redacted line nor in `more_jobs`, which would say
/// that work goes on behind the wall and for how long. A job named here is
/// one the reader may know of, not always one it may stop: that asks it to
/// answer for the job's thread too (`reduce::job::stop`). A thread at work
/// otherwise (its turn running, or waiting for room) is moving; one a job
/// does not keep at work (parked, archived) is among the stalled claims.
fn job_held(ctx: &Ctx, project: &ProjectId, seen: &mut AskSight<'_>, behind_seen: &mut BehindSight<'_>) -> R<Vec<JobHeldClaim>> {
    use crate::check_in_ops::ActiveWork;
    let since = ctx.now.saturating_sub(JOB_HELD_AFTER_MS);
    // By the thread whose claims they hold: the oldest such job, and how
    // many more.
    let mut holding: BTreeMap<ThreadId, (Job, usize)> = BTreeMap::new();
    for job in ctx::list_readable::<Job>(ctx.conn, &long_jobs_sql(), &[Sql::Integer(since)])? {
        if !seen.thread_seen(ctx, &job.thread)? {
            continue;
        }
        let other = job.notify_thread.as_ref().filter(|thread| **thread != job.thread);
        for claimer in std::iter::once(&job.thread).chain(other) {
            match holding.get_mut(claimer) {
                Some((oldest, more)) => {
                    *more += 1;
                    if (job.at, &job.id) < (oldest.at, &oldest.id) {
                        *oldest = job.clone();
                    }
                }
                None => {
                    holding.insert(claimer.clone(), (job.clone(), 0));
                }
            }
        }
    }
    let mut out = Vec::new();
    let mut roles: HashMap<RoleId, Option<String>> = HashMap::new();
    for (claimer, (job, more_jobs)) in &holding {
        for item in ctx.list::<Item>(crate::store::OPEN_ITEMS_CLAIMED_BY, &[Sql::Text(claimer.to_string())])? {
            let Some(claim) = item.claim.as_ref().filter(|_| item.project.as_ref() == Some(project)) else { continue };
            // Every job here is that old: a claim that is too is held by
            // them all, one made since by none for long enough.
            let from = claimed_at(ctx, claim)?.map_or(job.at, |at| at.max(job.at));
            if from > since || !behind_seen.sees(ctx, &item)? {
                continue;
            }
            let Some(thread) = seen.governed_claim_thread(ctx, &item, claimer)? else { continue };
            if !matches!(crate::check_in_ops::thread_active_work(ctx, &thread)?, Some(ActiveWork::LiveJob | ActiveWork::HoldsWork)) {
                continue;
            }
            out.push(JobHeldClaim {
                title: cut(&item.title, TITLE_CHARS),
                role: match &thread.role {
                    Some(role) => role_name(ctx, &mut roles, role)?,
                    None => None,
                },
                item: item.id,
                thread: thread.id,
                job: job.id.clone(),
                job_state: job.state,
                held_ms: ctx.now.saturating_sub(from),
                more_jobs: *more_jobs,
            });
        }
    }
    out.sort_by(|a, b| b.held_ms.cmp(&a.held_ms).then_with(|| a.item.cmp(&b.item)));
    Ok(out)
}

/// A role's name by its id, read once.
fn role_name(ctx: &Ctx, roles: &mut HashMap<RoleId, Option<String>>, id: &RoleId) -> R<Option<String>> {
    if let Some(name) = roles.get(id) {
        return Ok(name.clone());
    }
    let name = ctx.get::<Role>(id.as_str())?.map(|r| flat(&r.name));
    roles.insert(id.clone(), name.clone());
    Ok(name)
}

/// The role an item is held for (never another project's role, as an
/// item from before moves re-placed their holder may keep), or else its
/// claim's thread's role, only when the project's check-in governs that
/// claim (`seen`, [`AskSight::governed_claim_thread`]): a far side's role
/// is never said.
fn item_role(ctx: &Ctx, roles: &mut HashMap<RoleId, Option<String>>, item: &Item, seen: &mut AskSight<'_>) -> R<Option<String>> {
    if let Holder::Agent { role: Some(id) } = &item.holder {
        // An item from before moves re-placed their holder may still be
        // held for another project's role: its name is never said here.
        let foreign = ctx.get::<Role>(id.as_str())?.is_some_and(|r| matches!(&r.scope, Scope::Project { project: of } if of != &seen.project));
        if foreign {
            return Ok(None);
        }
        return role_name(ctx, roles, id);
    }
    let thread = match &item.claim {
        Some(claim) => seen.governed_claim_thread(ctx, item, &claim.thread)?,
        None => None,
    };
    match thread.and_then(|t| t.role) {
        Some(id) => role_name(ctx, roles, &id),
        None => Ok(None),
    }
}

// ------------------------------------------------------------------ stuck

/// The project's open items said to be stuck that it sees (`behind_seen`),
/// longest stuck first: out of every ready list and the idle sweep, so
/// named here or nowhere.
fn stuck(ctx: &Ctx, project: &ProjectId, seen: &mut AskSight<'_>, behind_seen: &mut BehindSight<'_>) -> R<Vec<StuckItem>> {
    let mut roles = HashMap::new();
    let mut out = Vec::new();
    for item in ctx.list::<Item>("project = ? AND state = 'open' AND IFNULL(said_stuck, 0) <> 0", &[Sql::Text(project.to_string())])? {
        if !behind_seen.sees(ctx, &item)? {
            continue;
        }
        let Some(said) = &item.stuck else { continue };
        out.push(StuckItem {
            role: item_role(ctx, &mut roles, &item, seen)?,
            reason: cut(&said.reason, WORDS_CHARS),
            age_ms: ctx.now.saturating_sub(said.at).max(0),
            title: cut(&item.title, TITLE_CHARS),
            item: item.id.clone(),
        });
    }
    out.sort_by(|a, b| b.age_ms.cmp(&a.age_ms).then_with(|| a.item.cmp(&b.item)));
    Ok(out)
}

// -------------------------------------------------------- needs recovery

/// How an item's last claim ended, if it lapsed (`lapsed`) or was taken
/// back from its thread (`reclaimed`, its thread fenced off), and when.
/// None for a claim of an earlier round: reopened since, that work is over.
fn claim_lost(item: &Item) -> Option<(&'static str, Millis)> {
    let last = item.past_claims.last().filter(|last| last.round == item.round)?;
    let fenced = item.fenced.as_ref().is_some_and(|f| f.thread == last.thread);
    match last.ended_how {
        ClaimEndReason::TimedOut if fenced => Some(("reclaimed", last.ended_at)),
        ClaimEndReason::TimedOut => Some(("lapsed", last.ended_at)),
        ClaimEndReason::Stopped if fenced => Some(("reclaimed", last.ended_at)),
        _ => None,
    }
}

/// What an item's lost claim is weighed against ([`handed_on_since_lost`]).
const CLAIM_MOVES: [EventKind; 4] = [EventKind::ItemHeld, EventKind::ItemLeaseLapsed, EventKind::ItemClaimReclaimed, EventKind::ItemClaimed];

/// The newest of an item's [`CLAIM_MOVES`] since a time, by its row's index
/// (`events_row`): the row's kind and id, those kinds, then the time. Past
/// any hold in the check-in's ledger alone
/// ([`crate::check_in_ops::LEDGER_HOLD`]).
const NEWEST_CLAIM_MOVE: &str = "SELECT kind FROM events WHERE row_kind = ? AND row_id = ? AND kind IN (?, ?, ?, ?) AND at >= ? \
     AND json_extract(detail, '$.ledger_hold') IS NOT 1 ORDER BY seq DESC LIMIT 1";

/// Whether an item was handed on (`item.held`) since it was last claimed
/// and lost, at `lost_at`: whoever did has said whose it is now, though its
/// last claim still reads as lost (an item nobody claims has none to end).
/// Told by the order of its events, as one change's share a time; none from
/// before `lost_at` counts, whatever of its history was let go of since. A
/// hold in the check-in's ledger alone hands nothing on: it runs out, and
/// the item needs recovery again.
fn handed_on_since_lost(ctx: &Ctx, item: &ItemId, lost_at: Millis) -> R<bool> {
    let moves = |e: &Event| {
        CLAIM_MOVES.contains(&e.kind)
            && e.row.kind == RowKind::Item
            && e.row.id == item.as_str()
            && e.at >= lost_at
            && e.detail[crate::check_in_ops::LEDGER_HOLD].as_bool() != Some(true)
    };
    if let Some(event) = ctx.events.iter().rev().find(|e| moves(e)) {
        return Ok(event.kind == EventKind::ItemHeld);
    }
    let [held, lapsed, reclaimed, claimed] = CLAIM_MOVES.map(|kind| kind.as_str());
    let newest: Option<String> = ctx
        .conn
        .prepare_cached(NEWEST_CLAIM_MOVE)?
        .query_row(rusqlite::params![RowKind::Item.as_str(), item.as_str(), held, lapsed, reclaimed, claimed, lost_at], |row| row.get(0))
        .optional()?;
    Ok(newest.as_deref() == Some(held))
}

/// The project's open, unclaimed items it sees (`behind_seen`), not stuck
/// and waiting on nothing, whose last claim this round lapsed or was taken
/// back, not handed on since ([`handed_on_since_lost`]: it stays in the
/// ready list, with its note), and
/// that the hub will not start again on its own (`auto_dispatch` off),
/// unless the ledger holds them now or an open ask holds them back (a
/// blocking one, or any about a gated item: `hub::project_ask_blocked`,
/// as the ready items leave them out): by outcome rank, then rank. Named
/// apart from the ready list, so a long backlog never hides them. As the
/// ready items and the role rooms leave them out, so are those under an
/// outcome that is not open (`hub::outcome_open`) and those a Hive thread
/// places now or their own worker is about to (`hub::Placers::being_placed`:
/// the worker a lapse or a reclaim opened places it, never a check-in
/// beside it). One whose last claimer may still be at it says so
/// (`hub::active_last_claimer_words`), when the reader sees that thread.
/// The first [`RECOVERY_MOST`] alone are worked out in full (their role,
/// their last claimer), with how many there are in all.
fn needs_recovery(ctx: &Ctx, project: &ProjectId, ledger: &CheckInLedger, seen: &mut AskSight<'_>, behind_seen: &mut BehindSight<'_>) -> R<(Vec<RecoveryItem>, usize)> {
    let mut by_rank = ctx.list::<Outcome>("project = ?", &[Sql::Text(project.to_string())])?;
    by_rank.sort_by(|a, b| a.rank.cmp(&b.rank).then_with(|| a.id.cmp(&b.id)));
    let places: HashMap<OutcomeId, u32> = by_rank.into_iter().enumerate().map(|(at, o)| (o.id, u32::try_from(at + 1).unwrap_or(u32::MAX))).collect();
    let mut roles = HashMap::new();
    let mut found = Vec::new();
    // The project's open asks, read once and only when an item is found.
    let mut blocked: Option<hub::AskBlocked> = None;
    let mut open = OpenOutcomes::default();
    let mut placers = hub::Placers::default();
    for item in ctx.list::<Item>(
        "project = ? AND state = 'open' AND claim_thread IS NULL AND IFNULL(waits_open, 0) = 0 AND IFNULL(said_stuck, 0) = 0 \
         AND holder_kind IN ('agent', 'none') AND IFNULL(json_extract(body, '$.auto_dispatch'), 0) = 0 \
         AND IFNULL(json_array_length(body, '$.past_claims'), 0) > 0",
        &[Sql::Text(project.to_string())],
    )? {
        if item.auto_dispatch || item.stuck.is_some() || item.open_waits().next().is_some() {
            continue;
        }
        let Some((how, at)) = claim_lost(&item) else { continue };
        if !open.of(ctx, &item)? {
            continue;
        }
        if !behind_seen.sees(ctx, &item)? {
            continue;
        }
        if ledger.holds.iter().any(|hold| hold.item == item.id && hold.remaining_check_ins > 0) {
            continue;
        }
        if handed_on_since_lost(ctx, &item.id, at)? {
            continue;
        }
        if placers.being_placed(ctx, &item)? {
            continue;
        }
        if blocked.is_none() {
            blocked = Some(hub::project_ask_blocked(ctx, project, &mut behind_seen.work)?);
        }
        if blocked.as_ref().is_some_and(|b| b.blocks(&item, true)) {
            continue;
        }
        let place = item.outcome.as_ref().and_then(|o| places.get(o).copied());
        found.push((place, item, how, at));
    }
    // A higher outcome's items first; items under no outcome last; then
    // the item's rank, then its id.
    found.sort_by(|(a_place, a, ..), (b_place, b, ..)| {
        (a_place.is_none(), *a_place).cmp(&(b_place.is_none(), *b_place)).then_with(|| a.rank.cmp(&b.rank)).then_with(|| a.id.cmp(&b.id))
    });
    let count = found.len();
    found.truncate(RECOVERY_MOST);
    let mut out = Vec::with_capacity(found.len());
    if !found.is_empty() && behind_seen.work.is_none() {
        behind_seen.work = Some(crate::reduce::sight::Viewer::work(ctx, Some(project))?);
    }
    for (place, item, how, at) in found {
        let active_claimer = match &behind_seen.work {
            Some(work) => hub::active_last_claimer_words(ctx, work, behind_seen.caller, &item)?,
            None => None,
        };
        out.push(RecoveryItem {
            active_claimer,
            role: item_role(ctx, &mut roles, &item, seen)?,
            title: cut(&item.title, TITLE_CHARS),
            how,
            ended_ms: ctx.now.saturating_sub(at).max(0),
            outcome_place: place,
            item: item.id,
        });
    }
    Ok((out, count))
}

/// When a claim was made: its own `claimed_at`, else (a claim from before
/// that was kept) the time its epoch was written.
pub(crate) fn claimed_at(ctx: &Ctx, claim: &Claim) -> R<Option<Millis>> {
    if claim.claimed_at.is_some() {
        return Ok(claim.claimed_at);
    }
    if claim.epoch > 0 {
        return time_of(ctx, Revision(claim.epoch));
    }
    Ok(None)
}

// ------------------------------------------------------------ asks & due

/// Every open ask filed under the project, oldest first, seen or not.
fn project_open_asks(ctx: &Ctx, project: &ProjectId) -> R<Vec<Ask>> {
    let mut asks = ctx.list::<Ask>("state = 'open' AND json_extract(body, '$.project') = ?", &[Sql::Text(project.to_string())])?;
    asks.sort_by(|a, b| a.raised.at.cmp(&b.raised.at).then_with(|| a.id.cmp(&b.id)));
    Ok(asks)
}

/// An open ask as the digest says it.
fn open_ask(ctx: &Ctx, ask: &Ask) -> OpenAsk {
    OpenAsk { title: cut(&ask.title, TITLE_CHARS), age_ms: ctx.now.saturating_sub(ask.raised.at).max(0), ask: ask.id.clone() }
}

/// The project's open asks (`asks`, [`project_open_asks`]) the digest sees:
/// those raised to Hive, those to the member, and every item the latter are
/// about (`setting::ask_items`: the ask's own, a merged draft's, a draft's
/// `then`). An ask it does not see is as if it were not there.
fn open_asks(ctx: &Ctx, asks: &[Ask], seen: &mut AskSight<'_>) -> R<(Vec<OpenAsk>, Vec<OpenAsk>, HashSet<ItemId>)> {
    let (mut hive, mut member, mut asked) = (Vec::new(), Vec::new(), HashSet::new());
    for ask in asks {
        if !seen.sees(ctx, ask)? {
            continue;
        }
        if ask.for_hive.is_some() {
            hive.push(open_ask(ctx, ask));
        } else {
            asked.extend(setting::ask_items(ask).cloned());
            member.push(open_ask(ctx, ask));
        }
    }
    Ok((hive, member, asked))
}

/// Whether an ask waits on the member under `project` now: open, not
/// Hive's (`for_hive`) and not held. What `Project::check_in_ask_refreshed_at`
/// keeps a time for.
pub(crate) fn awaits_member(ask: &Ask, project: &ProjectId) -> bool {
    ask.state == AskState::Open && ask.project.as_ref() == Some(project) && ask.for_hive.is_none() && ask.held.is_none()
}

/// The project's open asks to the member due a refresh, the longest
/// unrefreshed first: raised [`ASK_REFRESH_AGE_MS`] ago or more, and as long
/// since the last of it being raised, reaching the member (`surfaced_at`),
/// answered in part, changed (`ask.update`) or named to refresh by a check-in
/// (`Project::check_in_ask_refreshed_at`). What a periodic check-in whose
/// turn failed named (`PendingPeriodic::asks_to_refresh`) counts as not
/// named: Hive never took it in. Only asks a thread raised (never the
/// member's own, a harness's request or the hub's for a payment provider,
/// which are not Hive's to change), from a thread of the project still
/// there, so its Hive may withdraw it, and that the digest sees (`seen`).
/// One the record raised for a thread's command is named too: Hive may not
/// change it, but may withdraw it. `asks` is
/// [`project_open_asks`]; the sight is read last, for those due alone.
fn asks_to_refresh(ctx: &Ctx, project: &Project, asks: &[Ask], seen: &mut AskSight<'_>) -> R<Vec<OpenAsk>> {
    let old = |at: Millis| ctx.now.saturating_sub(at) >= ASK_REFRESH_AGE_MS;
    let failed = if asks.iter().any(|ask| old(ask.raised.at)) { hub::retried_of(ctx, project)? } else { None };
    let mut due = Vec::new();
    for ask in asks {
        if !old(ask.raised.at) || !awaits_member(ask, &project.id) || ask.from == AskFrom::Harness || !matches!(ask.raised.by, Actor::Thread { .. }) {
            continue;
        }
        let named = project.check_in_ask_refreshed_at.get(&ask.id).filter(|_| !failed.as_ref().is_some_and(|pending| pending.asks_to_refresh.contains(&ask.id)));
        let answered = ask.parts.iter().filter_map(|part| part.answer.as_ref().map(|answer| answer.at));
        let fresh = ask.updates.iter().map(|u| u.at).chain(answered).chain(ask.surfaced_at).chain(named.copied()).fold(ask.raised.at, Millis::max);
        if !old(fresh) {
            continue;
        }
        let Some(raiser) = &ask.thread else { continue };
        if ctx.get::<Thread>(raiser.as_str())?.is_none_or(|thread| thread.project.as_ref() != Some(&project.id)) || !seen.sees(ctx, ask)? {
            continue;
        }
        due.push((fresh, ask));
    }
    // `asks` go oldest raised first, then by id: a stable sort keeps that.
    due.sort_by_key(|(fresh, _)| *fresh);
    Ok(due.into_iter().map(|(_, ask)| open_ask(ctx, ask)).collect())
}

/// Whether the project's own work sees an ask due a refresh
/// ([`asks_to_refresh`]), unless `carried` says a check-in under way has it.
/// A project with no open ask reads nothing more.
pub(crate) fn ask_refresh_due(ctx: &Ctx, project: &Project, carried: impl FnOnce() -> R<bool>) -> R<bool> {
    let asks = project_open_asks(ctx, &project.id)?;
    if asks.is_empty() || carried()? {
        return Ok(false);
    }
    Ok(!asks_to_refresh(ctx, project, &asks, &mut AskSight::new(&project.id, None))?.is_empty())
}

/// The digest's line of asks to refresh: `named` of `count`.
fn refresh_line(named: &[OpenAsk], count: usize) -> Line {
    // The last one named is kept while another line can give one up: a
    // check-in woken for them always names some, so it is never woken for
    // the same ones again at once.
    Line::of(ASKS_TO_REFRESH_LABEL, ask_entries(named), count).with_floor(1)
}

/// What a check-in was told of the asks to refresh.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Refreshed {
    /// Those it was named.
    pub asks: Vec<AskId>,
    /// Others were due that it had no room for.
    pub left: bool,
}

/// The asks to refresh a check-in is told when its digest could not be
/// counted, and those the line names: none due, no line.
pub(crate) fn refresh_alone(ctx: &Ctx, project: &Project) -> R<(Option<String>, Refreshed)> {
    let due = asks_to_refresh(ctx, project, &project_open_asks(ctx, &project.id)?, &mut AskSight::new(&project.id, None))?;
    let named = &due[..due.len().min(ASKS_MOST)];
    let line = (!named.is_empty()).then(|| refresh_line(named, due.len()).render().trim_start().to_owned());
    Ok((line, Refreshed { asks: named.iter().map(|ask| ask.ask.clone()).collect(), left: due.len() > named.len() }))
}

/// Open asks as a line's entries.
fn ask_entries(asks: &[OpenAsk]) -> Vec<String> {
    asks.iter().map(|a| format!("`{}` {} old: {}", a.ask, span(a.age_ms), a.title)).collect()
}

/// Whether a count is zero: said in the digest's state only when not.
fn is_zero(count: &usize) -> bool {
    *count == 0
}

/// The project's open items held for a member (On you, which notifies
/// nobody) that wait on nothing and that no ask to the owner the digest
/// sees is about (`asked`, from [`open_asks`]), by id: an ask raised to
/// Hive (`for_hive`) never told the owner. Only those an agent placed or
/// touched (filed by anyone but a member, or claimed once): a member's own
/// untouched to-do is theirs, never a slip. One the ledger holds now is
/// Hive's known, as in [`needs_recovery`]; and one an ask to the owner,
/// seen, was answered about since it last changed has told them already
/// (an answer moves no item), while an answer from before an agent put it
/// on them never does. Only items the digest sees (`behind_seen`), with
/// the ledger's seen holds (a hold is seen exactly when its item is), so
/// an unseen item is never named, and its absence hints at no hold.
fn unasked_on_member(
    ctx: &Ctx,
    project: &ProjectId,
    ledger: &CheckInLedger,
    asked: &HashSet<ItemId>,
    seen: &mut AskSight<'_>,
    behind_seen: &mut BehindSight<'_>,
) -> R<Vec<UnaskedOnMember>> {
    let mut items: Vec<Item> = Vec::new();
    for item in ctx.list::<Item>("project = ? AND state = 'open' AND holder_kind = 'member' AND IFNULL(waits_open, 0) = 0", &[Sql::Text(project.to_string())])? {
        let slipped = matches!(item.holder, Holder::Member { .. })
            && item.open_waits().next().is_none()
            && (item.past_count > 0 || item.sources.iter().any(|source| !matches!(source.from, SourceOf::Member { .. })));
        if slipped && behind_seen.sees(ctx, &item)? {
            items.push(item);
        }
    }
    items.retain(|item| !asked.contains(&item.id) && !ledger.holds.iter().any(|hold| hold.item == item.id && hold.remaining_check_ins > 0));
    // Each item as of its own last write (`Item::own_revision`): the
    // record recounting what waits behind it, across a wall, is no change
    // the owner was not told of.
    let Some(since) = items.iter().map(Item::own_revision).min() else { return Ok(Vec::new()) };
    // The newest answer to a seen ask to the owner about each item, by the
    // revision it was answered at (its `AskAnswered`), never the ask's own:
    // a later write to an answered ask (its answer used, a draft's `then`
    // done) tells the owner nothing new. Read only as far back as the oldest
    // item left last changed (an ask's revision is never below its answer's).
    // Answered by the same command as the item (`>=`): an `item_hold` onto
    // the member after it is always a later revision.
    let candidates: HashSet<&ItemId> = items.iter().map(|item| &item.id).collect();
    let mut answered: HashMap<ItemId, Revision> = HashMap::new();
    for ask in ctx.list::<Ask>(
        "state = 'answered' AND json_extract(body, '$.project') = ? AND rev >= ?",
        &[Sql::Text(project.to_string()), Sql::Integer(i64::try_from(since.0).unwrap_or(i64::MAX))],
    )? {
        if ask.for_hive.is_some() || !setting::ask_items(&ask).any(|item| candidates.contains(item)) || !seen.sees(ctx, &ask)? {
            continue;
        }
        // No answer on record (its events compacted): it quiets nothing.
        let Some(at) = answered_rev(ctx, &ask.id)? else { continue };
        for item in setting::ask_items(&ask) {
            let newest = answered.entry(item.clone()).or_insert(at);
            *newest = (*newest).max(at);
        }
    }
    items.retain(|item| !answered.get(&item.id).is_some_and(|rev| *rev >= item.own_revision()));
    items.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(items.into_iter().map(|item| UnaskedOnMember { title: cut(&item.title, TITLE_CHARS), item: item.id }).collect())
}

/// The project's items left for something outside with nothing to bring them
/// back, by id: open ones held outside that no open ask the digest sees is
/// about (`open`, [`project_open_asks`]: the owner's or Hive's, either is
/// heard when it is answered), and parked ones, whose park's wake was
/// cancelled. Neither waits on anything open nor has a wake pending, on a
/// time or on an event alone (a park on `job.ended:<job>` is due at no
/// time: `wake_due` does not tell of it). An open one the ledger holds now
/// is Hive's known, as in [`unasked_on_member`]; a parked one cannot be held
/// ([`still_held`]), so only a wake or a wait quiets it. Nor is one a Hive
/// thread places now or is about to (`hub::Placers::being_placed`: the
/// worker its wake opened, or its owner told of it): that thread parks it
/// again or lets go of it, never a check-in beside it, and left with
/// nothing to wake it, it is named once that turn ends. A routine that
/// names the item is no wake: a run leaves a task still owed as it is
/// (`reduce::routine`). Only items the digest sees (`behind_seen`), with the
/// ledger's seen holds, and an ask it does not see quiets nothing, so what
/// it names, or leaves out, hints at nothing hidden.
fn unscheduled_outside(
    ctx: &Ctx,
    project: &ProjectId,
    ledger: &CheckInLedger,
    open: &[Ask],
    seen: &mut AskSight<'_>,
    behind_seen: &mut BehindSight<'_>,
) -> R<Vec<UnscheduledOutside>> {
    let mut items: Vec<Item> = Vec::new();
    let mut placers = hub::Placers::default();
    for which in ["state = 'open' AND holder_kind = 'outside'", "state = 'later'"] {
        for item in ctx.list::<Item>(&format!("project = ? AND {which} AND IFNULL(waits_open, 0) = 0 AND wake_due IS NULL"), &[Sql::Text(project.to_string())])? {
            let held = ledger.holds.iter().any(|hold| hold.item == item.id && hold.remaining_check_ins > 0);
            if !held
                && item.open_waits().next().is_none()
                && behind_seen.sees(ctx, &item)?
                && !placers.being_placed(ctx, &item)?
                && !hub::has_pending_wake(ctx, &item.id)?
            {
                items.push(item);
            }
        }
    }
    if items.iter().any(|item| item.state == ItemState::Open) {
        let mut asked: HashSet<&ItemId> = HashSet::new();
        for ask in open {
            if seen.sees(ctx, ask)? {
                asked.extend(setting::ask_items(ask));
            }
        }
        items.retain(|item| item.state != ItemState::Open || !asked.contains(&item.id));
    }
    items.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(items.into_iter().map(|item| UnscheduledOutside { title: cut(&item.title, TITLE_CHARS), item: item.id }).collect())
}

/// The revision an ask was last answered at: its newest `AskAnswered`,
/// this command's own included. None when none is on record.
fn answered_rev(ctx: &Ctx, ask: &AskId) -> R<Option<Revision>> {
    let stored: Option<i64> = ctx
        .conn
        .prepare_cached("SELECT MAX(rev) FROM events WHERE row_kind = ? AND row_id = ? AND kind = ?")?
        .query_row([RowKind::Ask.as_str(), ask.as_str(), EventKind::AskAnswered.as_str()], |row| row.get(0))?;
    let pending = ctx
        .events
        .iter()
        .filter(|e| e.kind == EventKind::AskAnswered && e.row.kind == RowKind::Ask && e.row.id == ask.as_str())
        .map(|e| e.rev);
    Ok(stored.and_then(|rev| u64::try_from(rev).ok()).map(Revision).into_iter().chain(pending).max())
}

/// Whether a digest tells of a routine of its project: one the project's
/// work sees (`setting::Viewer::sees_routine`: none of the assistant's, nor
/// one whose last run went to, that was proposed in, or that turns in a
/// thread held from the work or across a sealed wall), whose live threads
/// (those three) the caller sees too (`seen`); whose tasks (the one its
/// runs go to, the one its last run filed) the digest sees (`behind_seen`)
/// and the outcome its runs are filed under the work sees, each where it is
/// there, one gone holding nothing; and, read for a caller, one the caller
/// is told by a read of routines (`sees_routine`, the hub's
/// `sees_routine_in`).
fn routine_seen(ctx: &Ctx, routine: &Routine, seen: &mut AskSight<'_>, behind_seen: &mut BehindSight<'_>, sees_routine: Option<&dyn Fn(&Routine) -> bool>) -> R<bool> {
    if sees_routine.is_some_and(|sees| !sees(routine)) || !seen.viewer(ctx)?.sees_routine(ctx, routine)? {
        return Ok(false);
    }
    let named = routine.does.named_thread();
    for thread in [&routine.last_thread, &routine.proposed_in, &named].into_iter().flatten() {
        // One that is gone was weighed by the work's sight above.
        if ctx.get::<Thread>(thread.as_str())?.is_some() && !seen.thread_seen(ctx, thread)? {
            return Ok(false);
        }
    }
    let mut tasks = vec![routine.last_item.clone()];
    match routine.does.target() {
        Some(RoutineTarget::Task { item }) => tasks.push(Some(item)),
        Some(RoutineTarget::NewTask { outcome: Some(outcome) } | RoutineTarget::SameTask { outcome: Some(outcome) }) => {
            if let Some(outcome) = ctx.get::<Outcome>(outcome.as_str())? {
                if !seen.viewer(ctx)?.sees_outcome(ctx, &outcome)? {
                    return Ok(false);
                }
            }
        }
        _ => {}
    }
    for task in tasks.into_iter().flatten() {
        if let Some(item) = ctx.get::<Item>(task.as_str())? {
            if !behind_seen.sees(ctx, &item)? {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

/// What is due: the project's overdue board schedules in a channel `board`
/// lets its reader read (none with no gate: nothing of the board is said),
/// set by a thread the digest sees, as a read of schedules tells them; its
/// routines due within the hour that the digest sees ([`routine_seen`]);
/// and overdue wakes on what the digest sees: an item
/// only when `behind_seen` sees it, a thread only when `seen` does (there,
/// none of the assistant's conversations, across no sealed wall, and seen
/// by the caller); a wake on one gone is never said.
fn due(
    ctx: &Ctx,
    project: &ProjectId,
    board: Option<&crate::board::ReadGate>,
    seen: &mut AskSight<'_>,
    behind_seen: &mut BehindSight<'_>,
    sees_routine: Option<&dyn Fn(&Routine) -> bool>,
) -> R<Vec<String>> {
    let mut due: Vec<(Millis, String)> = Vec::new();
    if let Some(gate) = board {
        for schedule in ctx.list::<BoardSchedule>("project = ? AND state = 'live' AND next_at <= ?", &[Sql::Text(project.to_string()), Sql::Integer(ctx.now)])? {
            if gate.allows(&schedule.path) && seen.thread_seen(ctx, &schedule.by)? {
                due.push((schedule.next_at, format!("board schedule in `{}` {} overdue", flat(&schedule.path), span(ctx.now - schedule.next_at))));
            }
        }
    }
    // The project's routines that run now or within the hour.
    for routine in ctx.list::<Routine>(
        &format!("{} = ? AND json_extract(body, '$.state') IN ('on', 'test') AND json_extract(body, '$.next_at') <= ?", crate::schema::SCOPE_PROJECT),
        &[Sql::Text(project.to_string()), Sql::Integer(ctx.now.saturating_add(ROUTINE_DUE_WITHIN_MS))],
    )? {
        let Some(at) = routine.next_at else { continue };
        if !routine_seen(ctx, &routine, seen, behind_seen, sees_routine)? {
            continue;
        }
        let when = if at <= ctx.now { format!("{} overdue", span(ctx.now - at)) } else { format!("due in {}", span(at - ctx.now)) };
        due.push((at, format!("routine {} `{}` {when}", cut(&routine.name, TITLE_CHARS), routine.id)));
    }
    for wake in ctx.list::<Wake>("state = 'pending' AND due_at IS NOT NULL AND due_at <= ?", &[Sql::Integer(ctx.now)])? {
        let ours = match &wake.target {
            WakeTarget::Item { item } => match ctx.get::<Item>(item.as_str())?.filter(|i| i.project.as_ref() == Some(project)) {
                Some(item) => behind_seen.sees(ctx, &item)?,
                None => false,
            },
            WakeTarget::Thread { thread } => {
                ctx.get::<Thread>(thread.as_str())?.is_some_and(|t| t.project.as_ref() == Some(project)) && seen.thread_seen(ctx, thread)?
            }
        };
        if let (true, Some(at)) = (ours, wake.due_at) {
            let on = match &wake.target {
                WakeTarget::Item { item } => item.to_string(),
                WakeTarget::Thread { thread } => thread.to_string(),
            };
            due.push((at, format!("wake for `{on}` {} overdue", span(ctx.now - at))));
        }
    }
    due.sort();
    Ok(due.into_iter().map(|(_, line)| line).collect())
}

// ------------------------------------------------ failing routines, outcomes

/// A run's id, start, end and result (`ok`, `failed`, ...), read by
/// columns.
pub(crate) struct RunTimes {
    pub(crate) id: String,
    pub(crate) started: Option<Millis>,
    pub(crate) ended: Option<Millis>,
    pub(crate) result: Option<String>,
    /// It failed only for its node's or the hub's sake (`Run::infra`).
    pub(crate) infra: bool,
}

/// A routine's newest run, by its columns alone (never `gate_output`):
/// which it is, when it started, when it ended, how, and whether it failed
/// only for its node's or the hub's sake. One indexed lookup.
pub(crate) fn newest_run_times(ctx: &Ctx, routine: &str) -> R<Option<RunTimes>> {
    let sql = format!(
        "SELECT id, json_extract(body, '$.started'), json_extract(body, '$.ended'), json_extract(body, '$.result'), \
         IFNULL(json_extract(body, '$.infra'), 0) FROM {} \
         WHERE gone = 0 AND json_extract(body, '$.routine') = ?1 ORDER BY json_extract(body, '$.started') DESC LIMIT 1",
        crate::schema::table(RowKind::Run)
    );
    Ok(ctx
        .conn
        .prepare_cached(&sql)?
        .query_row([routine], |row| {
            Ok(RunTimes {
                id: row.get(0)?,
                started: row.get_ref(1)?.as_i64().ok(),
                ended: row.get_ref(2)?.as_i64().ok(),
                result: row.get_ref(3)?.as_str().ok().map(str::to_owned),
                infra: row.get_ref(4)?.as_i64().is_ok_and(|v| v != 0),
            })
        })
        .optional()?)
}

/// When a routine's newest failed run ended (or started, if it never did).
fn last_failed_at(ctx: &Ctx, routine: &RoutineId) -> R<Option<Millis>> {
    let sql = format!(
        "SELECT IFNULL(json_extract(body, '$.ended'), json_extract(body, '$.started')) FROM {} WHERE gone = 0 \
         AND json_extract(body, '$.routine') = ?1 AND json_extract(body, '$.result') = 'failed' \
         ORDER BY json_extract(body, '$.started') DESC LIMIT 1",
        crate::schema::table(RowKind::Run)
    );
    Ok(ctx.conn.prepare_cached(&sql)?.query_row([routine.as_str()], |row| Ok(row.get_ref(0)?.as_i64().ok())).optional()?.flatten())
}

/// The project's failing routines, most failures first, then by name and
/// id: runs failed in a row, a watcher crashed or backing off, or a newest
/// run that failed. One turned off (by Hive, or by the hub after failing
/// too often) is said only while its failure is newer than the last
/// check-in (`since_at`; none: always), so it is said once, not at every
/// check-in after it was dealt with. One the digest does not see
/// ([`routine_seen`]) is left out whole: its name and its last error are
/// what its own runs say. The last error of one it sees is said as the
/// reader is told it (`why`).
fn failed_routines(
    ctx: &Ctx,
    project: &ProjectId,
    since_at: Option<Millis>,
    seen: &mut AskSight<'_>,
    behind_seen: &mut BehindSight<'_>,
    sees_routine: Option<&dyn Fn(&Routine) -> bool>,
    why: Option<WhyTold<'_>>,
) -> R<Vec<FailedRoutine>> {
    let mut failing = Vec::new();
    for r in ctx.list::<Routine>(&format!("{} = ?", crate::schema::SCOPE_PROJECT), &[Sql::Text(project.to_string())])? {
        let (watch_status, watch_error) = match r.watch.as_ref().map(|w| &w.status) {
            Some(RoutineWatchStatus::Crashed { last_error, .. }) => (Some("crashed"), Some(last_error.clone())),
            Some(RoutineWatchStatus::Backoff { last_error, .. }) => (Some("backing off"), Some(last_error.clone())),
            _ => (None, None),
        };
        let newest_failed = newest_run_times(ctx, r.id.as_str())?.is_some_and(|run| run.result.as_deref() == Some("failed"));
        if r.failures == 0 && watch_status.is_none() && !newest_failed {
            continue;
        }
        if !routine_seen(ctx, &r, seen, behind_seen, sees_routine)? {
            continue;
        }
        if r.state == RoutineState::Off {
            if let Some(since) = since_at {
                let watched = watch_status.and(r.watch.as_ref().map(|w| w.updated_at));
                let failed_at = watched.into_iter().chain(last_failed_at(ctx, &r.id)?).max();
                if failed_at.is_none_or(|at| at <= since) {
                    continue;
                }
            }
        }
        let last_error = match watch_error {
            Some(error) => match why {
                Some(told) => told(WentWrong::Watch(&r)),
                None => Some(error),
            },
            None if newest_failed => crate::reduce::routine::newest_run(ctx, &r.id)?.and_then(|run| match why {
                Some(told) => told(WentWrong::Run(&run)),
                None => run.error,
            }),
            None => None,
        }
        .map(|e| cut(&e, ERROR_CHARS))
        .filter(|e| !e.is_empty());
        failing.push(FailedRoutine {
            id: r.id,
            name: cut(&r.name, TITLE_CHARS),
            state: r.state,
            failures: r.failures,
            watch_status: watch_status.map(str::to_owned),
            last_error,
            last_started: r.last_started,
        });
    }
    failing.sort_by(|a, b| b.failures.cmp(&a.failures).then_with(|| a.name.cmp(&b.name)).then_with(|| a.id.cmp(&b.id)));
    Ok(failing)
}

/// The project's open outcomes ready to close, by rank then id: nothing
/// left open or for later under it, and offered or with an item under it
/// closed or dropped (a new, empty outcome is not ready). A part whose
/// outcome is ready itself is said with it (counted in its `parts`), not
/// again. With `since_rev`, only those that became ready after it: the
/// outcome written, or an item under it closed or dropped, since. Reads the
/// outcomes' columns, never their whole rows, and skips one it cannot
/// read: the tick asks this of every idle project, and one bad row never
/// holds the tick up.
///
/// Its settled items are counted, and make it ready, only where the digest
/// sees them ([`seen_settled_under`]); that it was offered is its own
/// state, told whoever reads its row. What is still owed under it is
/// weighed whole, seen or not, and only ever keeps it from being said
/// ready: Hive closes what is said ready, and work it does not see would
/// be closed over. An item filed under an outcome is owed by no thread, so
/// every reader of the project sees it; only a record from before keeps
/// one a thread owes there.
pub(crate) fn ready_outcomes(ctx: &Ctx, project: &ProjectId, since_rev: Option<Revision>, behind_seen: &mut BehindSight<'_>) -> R<Vec<ReadyOutcome>> {
    let sql = format!(
        "SELECT id, rev, parent, json_extract(body, '$.offered'), json_extract(body, '$.title'), json_extract(body, '$.rank') \
         FROM {} WHERE gone = 0 AND project = ?1 AND state = 'open'",
        crate::schema::table(RowKind::Outcome)
    );
    let mut open: Vec<(OutcomeId, Revision, Option<OutcomeId>, bool, String, Rank)> = Vec::new();
    {
        let mut stmt = ctx.conn.prepare_cached(&sql)?;
        let mut rows = stmt.query([project.as_str()])?;
        while let Some(row) = rows.next()? {
            let text = |n: usize| -> R<Option<String>> { Ok(row.get_ref(n)?.as_str().ok().map(str::to_owned)) };
            let Some(Ok(id)) = text(0)?.map(|id| id.parse::<OutcomeId>()) else { continue };
            let Some(Ok(rank)) = text(5)?.map(|rank| Rank::parse(&rank)) else { continue };
            let Ok(rev) = row.get_ref(1)?.as_i64() else { continue };
            let parent = text(2)?.and_then(|p| p.parse::<OutcomeId>().ok());
            let offered = row.get_ref(3)?.as_i64().is_ok_and(|on| on != 0);
            let title = text(4)?.unwrap_or_default();
            open.push((id, Revision(u64::try_from(rev).unwrap_or(0)), parent, offered, title, rank));
        }
    }
    open.sort_by(|a, b| a.5.cmp(&b.5).then_with(|| a.0.cmp(&b.0)));
    let mut ready: Vec<(Option<OutcomeId>, ReadyOutcome)> = Vec::new();
    for (id, rev, parent, offered, title, rank) in open {
        if crate::derive::owed_under(ctx.conn, &id)? {
            continue;
        }
        let (closed_items, dropped_items, settled_rev) = seen_settled_under(ctx, &id, behind_seen)?;
        if !offered && closed_items + dropped_items == 0 {
            continue;
        }
        let rev = settled_rev.map_or(rev, |settled| rev.max(settled));
        ready.push((parent, ReadyOutcome { id, title: cut(&title, TITLE_CHARS), rank, offered, closed_items, dropped_items, parts: 0, rev }));
    }
    // A ready part is said with its ready outcome, and counted there.
    let listed: std::collections::HashSet<OutcomeId> = ready.iter().map(|(_, o)| o.id.clone()).collect();
    let mut parts: HashMap<OutcomeId, usize> = HashMap::new();
    let mut top: Vec<ReadyOutcome> = Vec::new();
    for (parent, outcome) in ready {
        match parent.filter(|p| listed.contains(p)) {
            Some(parent) => *parts.entry(parent).or_default() += 1,
            None => top.push(outcome),
        }
    }
    for outcome in &mut top {
        outcome.parts = parts.get(&outcome.id).copied().unwrap_or(0);
    }
    if let Some(since) = since_rev {
        top.retain(|o| o.rev > since);
    }
    Ok(top)
}

/// What was read, or none where the row's body does not read as one (a
/// damaged row, or one from a build this one does not know). Any other
/// error, the store's own, is the read's still.
pub(crate) fn readable<T>(read: R<T>) -> R<Option<T>> {
    match read {
        Ok(read) => Ok(Some(read)),
        Err(ctx::Stop::Json(_)) => Ok(None),
        Err(stop) => Err(stop),
    }
}

/// The settled items under an outcome that the digest sees, as
/// `derive::settled_under` counts them all: how many closed, how many
/// dropped, and the newest revision any of them was written at. They are
/// read one by one only where one a thread owes is not seen (a record from
/// before keeps such an item): else the columns' count is the whole of it.
/// One whose row does not read cannot be told whose it is: it is not seen,
/// and never holds up the tick that asks this of every idle project.
fn seen_settled_under(ctx: &Ctx, outcome: &OutcomeId, behind_seen: &mut BehindSight<'_>) -> R<(usize, usize, Option<Revision>)> {
    let mut hidden = false;
    for id in crate::derive::settled_owed_under(ctx.conn, outcome)? {
        hidden |= match readable(ctx.get::<Item>(&id))? {
            Some(Some(item)) => !behind_seen.sees(ctx, &item)?,
            Some(None) => false,
            None => true,
        };
    }
    if !hidden {
        return crate::derive::settled_under(ctx.conn, outcome);
    }
    let mut newest: Option<Revision> = None;
    let mut counted = |state: ItemState| -> R<usize> {
        let mut n = 0;
        for id in crate::derive::items_under(ctx.conn, outcome, state)? {
            if let Some(item) = readable(ctx.get::<Item>(&id))?.flatten() {
                if behind_seen.sees(ctx, &item)? {
                    n += 1;
                    newest = newest.max(Some(item.rev));
                }
            }
        }
        Ok(n)
    };
    let (closed, dropped) = (counted(ItemState::Closed)?, counted(ItemState::Dropped)?);
    Ok((closed, dropped, newest))
}

// ------------------------------------------------------------------ stale

/// The newest revision written at or before `at`, found by its events
/// (`retention::command_floor`, a search on their sequence, never a read
/// of every event). None when no event is that old: none written yet, or
/// all of them let go of.
pub(crate) fn rev_at_or_before(conn: &rusqlite::Connection, at: Millis) -> R<Option<u64>> {
    // `command_floor` finds the newest strictly before its cutoff.
    Ok(crate::retention::command_floor(conn, at.saturating_add(1))?.map(|rev: i64| rev as u64))
}

/// The project's open, unclaimed items untouched `days` that wait on
/// nothing and that the digest sees (`behind_seen`), oldest first.
fn stale(ctx: &Ctx, project: &ProjectId, days: u32, behind_seen: &mut BehindSight<'_>) -> R<Vec<StaleItem>> {
    if days == 0 {
        return Ok(Vec::new());
    }
    let Some(before) = stale_floor(ctx, days)? else { return Ok(Vec::new()) };
    // Untouched as of each item's own last write (`Item::own_revision`),
    // never the record's recount of what waits behind it: a waiter across
    // a wall coming or going moves no item in or out of Stale. Made at or
    // before the floor in SQL (its own revision is never below that), the
    // rest by its own revision here; and only items the digest sees.
    let mut items = Vec::new();
    for item in ctx.list::<Item>(
        "project = ? AND state = 'open' AND claim_thread IS NULL AND IFNULL(waits_open, 0) = 0 AND created_rev <= ?",
        &[Sql::Text(project.to_string()), Sql::Integer(before as i64)],
    )? {
        if item.own_revision().0 <= before && behind_seen.sees(ctx, &item)? {
            items.push(item);
        }
    }
    items.sort_by(|a, b| a.own_revision().cmp(&b.own_revision()).then_with(|| a.id.cmp(&b.id)));
    Ok(items.into_iter().map(|item| StaleItem { title: cut(&item.title, TITLE_CHARS), has_outcome: item.outcome.is_some(), item: item.id }).collect())
}

/// The newest revision an item last written at or before it is stale at,
/// `days` untouched: none while no event is that old.
pub(crate) fn stale_floor(ctx: &Ctx, days: u32) -> R<Option<u64>> {
    let age = Millis::from(days).saturating_mul(DAY_MS);
    rev_at_or_before(ctx.conn, ctx.now.saturating_sub(age))
}

// ------------------------------------------------------------------ ready

/// Which items a digest may tell of ([`BehindSight::sees`]): those the
/// project's own work sees, and, read for a caller (`caller`, as
/// [`AskSight`] has it), whose owing thread the caller sees too or is gone.
/// It weighs the ledger's holds, a ready item's overlaps, the stalled
/// claims, the stuck items and the items that need recovery so, and counts
/// how many items wait behind a ready item: the owed items waiting on it,
/// directly or behind an active hold it releases, and on those in turn, as
/// the record counts `behind` (`derive::behind`), walking only through
/// what is seen. A hold is walked only when every item it holds (each that
/// waits or waited on it, and the one that releases it) is seen, as
/// `setting::Viewer::sees_hold` has it; a waiter not seen is neither
/// counted nor walked through. So nothing behind a sealed compartment's
/// wall, in one of the assistant's conversations held from work, or behind
/// either, is counted.
pub(crate) struct BehindSight<'a> {
    project: ProjectId,
    work: Option<crate::reduce::sight::Viewer>,
    caller: Option<&'a dyn Fn(&ThreadId) -> bool>,
    known: HashMap<ItemId, bool>,
    /// Each hold worked out once ([`BehindSight::sees_hold`]).
    known_holds: HashMap<HoldId, bool>,
    /// The items every hold holds ([`held_by_hold`]), read once, for the
    /// first hold weighed.
    held_by: Option<HashMap<String, Vec<String>>>,
}

/// The items each hold holds, by the hold's id: every one that waits or
/// waited on it (open and resolved waits alike). One read of the items that
/// say a wait on a hold ([`crate::store::HOLD_WAITERS`]) for every hold a
/// digest weighs, never a read for each.
fn held_by_hold(ctx: &Ctx) -> R<HashMap<String, Vec<String>>> {
    let mut stmt = ctx.conn.prepare_cached(crate::store::HOLD_WAITERS)?;
    let mut rows = stmt.query([])?;
    let mut by: HashMap<String, Vec<String>> = HashMap::new();
    while let Some(row) = rows.next()? {
        let Some(hold) = row.get::<_, Option<String>>(0)? else { continue };
        by.entry(hold).or_default().push(row.get(1)?);
    }
    Ok(by)
}

impl<'a> BehindSight<'a> {
    pub(crate) fn new(project: &ProjectId, caller: Option<&'a dyn Fn(&ThreadId) -> bool>) -> BehindSight<'a> {
        BehindSight { project: project.clone(), work: None, caller, known: HashMap::new(), known_holds: HashMap::new(), held_by: None }
    }

    /// Whether an item is seen: by the project's work
    /// ([`hub::seen_by_project_work`]: one of `self.project`'s own owed by
    /// no thread with no read; any other, of this project or not, as
    /// `Viewer::work` sees it),
    /// and by the caller through the thread that owes it. One whose owing
    /// thread is gone is left to the project's work, as [`AskSight`] and
    /// `Viewer::sees_item` leave it: a caller that sees live threads only
    /// still sees the project's own.
    pub(crate) fn sees(&mut self, ctx: &Ctx, item: &Item) -> R<bool> {
        if let Some(seen) = self.known.get(&item.id) {
            return Ok(*seen);
        }
        let caller_sees = match (&self.caller, &item.thread) {
            (Some(sees), Some(owner)) => sees(owner) || ctx.get::<Thread>(owner.as_str())?.is_none(),
            _ => true,
        };
        let seen = caller_sees && hub::seen_by_project_work(ctx, &self.project, item, &mut self.work)?;
        self.known.insert(item.id.clone(), seen);
        Ok(seen)
    }

    /// Whether a hold `releasing` releases is seen: every item that waits
    /// or waited on it (open and resolved waits alike) and `releasing`.
    /// Worked out once per hold: its releasing item is always `releasing`
    /// (found by `release_item`), and nothing changes while a digest reads.
    fn sees_hold(&mut self, ctx: &Ctx, hold: &Hold, releasing: &Item) -> R<bool> {
        if let Some(seen) = self.known_holds.get(&hold.id) {
            return Ok(*seen);
        }
        let seen = self.hold_seen(ctx, hold, releasing)?;
        self.known_holds.insert(hold.id.clone(), seen);
        Ok(seen)
    }

    fn hold_seen(&mut self, ctx: &Ctx, hold: &Hold, releasing: &Item) -> R<bool> {
        if !self.sees(ctx, releasing)? {
            return Ok(false);
        }
        if self.held_by.is_none() {
            self.held_by = Some(held_by_hold(ctx)?);
        }
        let held = self.held_by.as_ref().and_then(|by| by.get(hold.id.as_str())).cloned().unwrap_or_default();
        for id in held {
            // An id that does not read cannot be told whose it is: not seen.
            let Ok(id) = id.parse::<ItemId>() else { return Ok(false) };
            if !self.sees_id(ctx, &id)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// [`BehindSight::sees`] of an item by where it is (its project and the
    /// thread that owes it, as its columns have them): one of the project's
    /// own owed by no thread is seen with no read, whoever asks, as `sees`
    /// has it; any other is read and weighed by it.
    fn sees_placed(&mut self, ctx: &Ctx, id: &str, place: &crate::derive::Place) -> R<bool> {
        if place.thread.is_none() && place.project.as_deref() == Some(self.project.as_str()) {
            return Ok(true);
        }
        match id.parse::<ItemId>() {
            Ok(id) => self.sees_id(ctx, &id),
            Err(_) => Ok(false),
        }
    }

    /// [`BehindSight::sees`] of an item by its id: its row is read only when
    /// it was not weighed yet. One that is not there is not seen.
    fn sees_id(&mut self, ctx: &Ctx, id: &ItemId) -> R<bool> {
        if let Some(seen) = self.known.get(id) {
            return Ok(*seen);
        }
        match ctx.get::<Item>(id.as_str())? {
            Some(item) => self.sees(ctx, &item),
            None => Ok(false),
        }
    }

    /// How many items wait behind `item` that are seen.
    fn behind(&mut self, ctx: &Ctx, item: &Item) -> R<u32> {
        // Never more than the record counts: none there, none here.
        if item.behind == 0 || !item.state.owed() {
            return Ok(0);
        }
        let waiting_on = |kind: &str, on: &str| -> R<Vec<Item>> {
            ctx.list::<Item>(
                "id IN (SELECT item FROM wait_edge WHERE on_kind = ? AND on_id = ?)",
                &[Sql::Text(kind.to_owned()), Sql::Text(on.to_owned())],
            )
        };
        let mut walked: std::collections::HashSet<ItemId> = std::collections::HashSet::from([item.id.clone()]);
        let mut frontier: std::collections::VecDeque<Item> = std::collections::VecDeque::from([item.clone()]);
        let mut count = 0u32;
        while let Some(current) = frontier.pop_front() {
            let mut next = waiting_on("item", current.id.as_str())?;
            let holds = ctx.list::<Hold>("state = 'active' AND release_item = ?", &[Sql::Text(current.id.to_string())])?;
            for hold in holds {
                if hold.state == HoldState::Active && self.sees_hold(ctx, &hold, &current)? {
                    next.extend(waiting_on("hold", hold.id.as_str())?);
                }
            }
            for waiter in next {
                if walked.contains(&waiter.id) || !waiter.state.owed() || !self.sees(ctx, &waiter)? {
                    continue;
                }
                walked.insert(waiter.id.clone());
                count = count.saturating_add(1);
                frontier.push_back(waiter);
            }
        }
        Ok(count)
    }
}

/// Whether an item keeps words it was handed on with (`Item::held_note`).
fn says_note(item: &Item) -> bool {
    // The kept note alone, never the events ([`kept_ready`] reads those,
    // for the rows it keeps): a few items from before notes were kept show
    // a `[HOLD NOTE: …]` and still count as un-noted. Each is right once
    // handed on again, so they are not worth an event read an un-noted item.
    item.held_note.as_deref().is_some_and(|note| !note.trim().is_empty())
}

/// Which ready items of a project their note says were placed
/// ([`ReadyItem::noted`], a ledger hold aside). Each item, and each thread
/// that wrote a note, is read once a digest: its role counts and its ready
/// items ask of the same ones, and nothing is written between.
struct Notes<'a> {
    project: &'a Project,
    noted: HashMap<ItemId, bool>,
    /// Whose each writer's notes are, by its thread alone.
    writers: HashMap<ThreadId, NoteBy>,
}

/// Whose note an item keeps ([`Notes::by`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NoteBy {
    /// Hive's own, the member's, or one whose hand-on is not in the
    /// history: it says the item was placed.
    Placer,
    /// Whoever did the work: a thread whose work is the project's (its own,
    /// or a helper outside projects under one), one whose row is gone, or
    /// one outside it that handed on the claim it held itself (a thread of
    /// Home's may pick the item up, `may::pick_up`).
    Worker,
    /// A thread outside the project (one of Home's, the assistant's or
    /// another project's) that held no claim it handed on. It places nothing
    /// here, and did none of the work.
    Outsider,
}

impl<'a> Notes<'a> {
    fn new(project: &'a Project) -> Notes<'a> {
        Notes { project, noted: HashMap::new(), writers: HashMap::new() }
    }

    /// Whether the item says a note that places it ([`Notes::placed`]), and
    /// no park of its ended since ([`hub::park_over`]): back from one, it is
    /// nobody's yet, and its note says what to look at.
    fn noted(&mut self, ctx: &Ctx, item: &Item) -> R<bool> {
        if !says_note(item) {
            return Ok(false);
        }
        if let Some(noted) = self.noted.get(&item.id) {
            return Ok(*noted);
        }
        let noted = self.placed(ctx, item)? && !hub::park_over(ctx, item)?;
        self.noted.insert(item.id.clone(), noted);
        Ok(noted)
    }

    /// Whether the item says a note, the hub does not start it itself, and
    /// the note is not a worker's ([`Notes::a_workers`]).
    fn placed(&mut self, ctx: &Ctx, item: &Item) -> R<bool> {
        Ok(says_note(item) && !hub_starts(ctx, item)? && !self.a_workers(ctx, item)?)
    }

    /// Whether the note an item keeps is a worker's ("Step 1 done, needs a
    /// review"): its next step waits for Hive, whoever it is held for, and
    /// however the worker's claim ended. Told by who handed it on last, as
    /// every hand-on sets the note anew: a thread that is not this
    /// project's Hive ([`may::hive`]), one of Home's or the assistant's
    /// too, as it places nothing among the project's work. One whose role
    /// or row is gone cannot be told for Hive's, so the item stays in
    /// sight. Hive's own, the member's, and one whose hand-on is not in the
    /// history say it was placed. Read only for an item that says a note.
    fn a_workers(&mut self, ctx: &Ctx, item: &Item) -> R<bool> {
        Ok(self.by(ctx, item)? != NoteBy::Placer)
    }

    /// Whether the note an item keeps is a hand-back of the project's own
    /// work ([`NoteBy::Worker`]): what a review, an audit or a merge may
    /// come next of. Never an outsider's: nothing was done yet, so what
    /// comes next is a writer's.
    fn handed_back(&mut self, ctx: &Ctx, item: &Item) -> R<bool> {
        Ok(self.by(ctx, item)? == NoteBy::Worker)
    }

    /// Whose note an item keeps, by who handed it on last.
    fn by(&mut self, ctx: &Ctx, item: &Item) -> R<NoteBy> {
        let Some((Actor::Thread { thread }, cleared)) = last_handed_on_by(ctx, &item.id)? else { return Ok(NoteBy::Placer) };
        let by = self.writer(ctx, &thread)?;
        Ok(if by == NoteBy::Outsider && cleared.as_ref() == Some(&thread) { NoteBy::Worker } else { by })
    }

    /// Whose the notes of a thread are, whatever claim it held.
    fn writer(&mut self, ctx: &Ctx, thread: &ThreadId) -> R<NoteBy> {
        if let Some(by) = self.writers.get(thread) {
            return Ok(*by);
        }
        // Removed or not: a check-in's thread is removed once it ages out,
        // and what it noted is Hive's still.
        let by = match crate::reduce::registry::any_thread(ctx.conn, thread.as_str())? {
            Some(row) if may::hive(ctx, self.project, &row)? => NoteBy::Placer,
            Some(row) if crate::derive::reaching(ctx.conn, &row)?.own.project.as_ref() != Some(&self.project.id) => NoteBy::Outsider,
            _ => NoteBy::Worker,
        };
        self.writers.insert(thread.clone(), by);
        Ok(by)
    }

    /// What holds an item back from whoever places it
    /// ([`hub::Busy::conflict_to_place`]), and, apart, what holds back a
    /// writer alone ([`ReadyItem::worker_conflict`]). A worker's hand-back
    /// held for Hive ([`Notes::handed_back`]) is next a reviewer's as often
    /// as a writer's, so paths under way never hide it
    /// ([`hub::Busy::conflict_handed_back`]). A reviewer's or an auditor's
    /// counts too: an approval goes on to an audit or the merge, and
    /// nothing in the record tells it from one sent back for a fix, whose
    /// dispatch to a writer is then refused `path_overlap`, as
    /// `worker_conflict` says beforehand. Hiding approved work costs more
    /// than that refusal.
    fn conflicts(
        &mut self,
        ctx: &Ctx,
        busy: &hub::Busy,
        item: &Item,
    ) -> R<(Option<hub::ConflictReason>, Option<hub::ConflictReason>)> {
        let Some(why) = busy.conflict_to_place(ctx, item)? else {
            return Ok((None, None));
        };
        if !says_note(item) || !self.handed_back(ctx, item)? {
            return Ok((Some(why), None));
        }
        Ok(match busy.conflict_handed_back(ctx, item)? {
            Some(any_role) => (Some(any_role), None),
            None => (None, Some(why)),
        })
    }
}

/// [`Notes::conflicts`] of one item, outside a digest.
pub(crate) fn conflicts_to_place(
    ctx: &Ctx,
    busy: &hub::Busy,
    item: &Item,
) -> R<(Option<hub::ConflictReason>, Option<hub::ConflictReason>)> {
    let project = match &item.project {
        Some(project) => ctx.get::<Project>(project.as_str())?,
        None => None,
    };
    match project {
        Some(project) => Notes::new(&project).conflicts(ctx, busy, item),
        None => Ok((busy.conflict_to_place(ctx, item)?, None)),
    }
}

/// Whether the note an item keeps says it was placed ([`Notes::placed`]),
/// whether or not a park of its ended since. Never outside a project, where
/// nothing is placed.
pub(crate) fn says_placed(ctx: &Ctx, item: &Item) -> R<bool> {
    let Some(project) = &item.project else { return Ok(false) };
    match ctx.get::<Project>(project.as_str())? {
        Some(project) => Notes::new(&project).placed(ctx, item),
        None => Ok(false),
    }
}

/// Who handed an item on last (its newest `item.held`, of this change or an
/// earlier one), and whose claim that ended, if any.
fn last_handed_on_by(ctx: &Ctx, item: &ItemId) -> R<Option<(Actor, Option<ThreadId>)>> {
    let cleared = |detail: &serde_json::Value| detail["cleared"]["thread"].as_str().and_then(|thread| thread.parse().ok());
    if let Some(event) = ctx.events.iter().rev().find(|e| e.kind == EventKind::ItemHeld && e.row.id == item.as_str()) {
        return Ok(Some((event.actor.clone(), cleared(&event.detail))));
    }
    let mut statement = ctx.conn.prepare_cached("SELECT actor, detail FROM events WHERE row_kind = ? AND row_id = ? AND kind = ? ORDER BY seq DESC LIMIT 1")?;
    let newest: Option<(String, String)> = statement
        .query_row(rusqlite::params![RowKind::Item.as_str(), item.as_str(), EventKind::ItemHeld.as_str()], |row| Ok((row.get(0)?, row.get(1)?)))
        .optional()?;
    let Some((by, detail)) = newest else { return Ok(None) };
    Ok(Some((serde_json::from_str(&by)?, cleared(&serde_json::from_str(&detail)?))))
}

/// Whether the hub starts a ready item itself, so any note on it holds
/// nothing: `hub::hub_starts`, its outcome known to be open (what is ready
/// leaves out work under one that is not), so that is not read again.
fn hub_starts(ctx: &Ctx, item: &Item) -> R<bool> {
    Ok(hub::auto_dispatchable(item) && hub::dispatch_role(ctx, item)?.is_some())
}

/// A ready item as [`ranked_ready`] orders it: the item, its row (who
/// handed it on, its hold note and what waits behind it not yet read:
/// [`kept_ready`] reads them for what is kept), and the role it is held for.
struct RankedReady {
    item: Item,
    row: ReadyItem,
    role: Option<RoleId>,
    /// Its conflict, when paths or touches meet on a broad path
    /// (`hub::ConflictReason::broad_touch_words`), in words naming no
    /// holder and never cut: judged before `row.conflict`'s words were cut
    /// and before an anchored touch read as an absolute folder, and the
    /// same whoever holds the path, so [`touch_fanout`] groups by path.
    broad_touch_words: Option<String>,
}

/// What holds one ready item back from being placed now, as the digest
/// weighs it. The one rule each role's placeable count ([`role_rooms`]),
/// the ready items ([`ranked_ready`]) and a scorecard ([`ready_after`])
/// read, so none of them drifts from the others.
struct Weighed<'l> {
    /// The reason of its live ledger hold.
    held: Option<&'l str>,
    /// What holds it back from whoever places it, and, apart, from a
    /// writer alone ([`Notes::conflicts`]).
    conflict: Option<hub::ConflictReason>,
    worker_conflict: Option<hub::ConflictReason>,
    /// The seen owed item it has an undecided overlap with ([`seen_overlap`]).
    overlaps: Option<ItemId>,
    /// Its hold note says it was placed ([`Notes::noted`]): never told of
    /// one a ledger hold holds.
    noted: bool,
}

impl<'l> Weighed<'l> {
    /// `ledger` is the digest's own ([`seen_ledger`]): a hold that ran out
    /// is at 0 check-ins left there and holds nothing. One whose
    /// `release_item` closed holds until it is pruned, as the digest says
    /// it, unlike `check_in_ops::ledger_held`.
    fn of(ctx: &Ctx, item: &Item, ledger: &'l CheckInLedger, busy: &hub::Busy, behind_seen: &mut BehindSight<'_>, notes: &mut Notes<'_>) -> R<Weighed<'l>> {
        let held = ledger.holds.iter().find(|hold| hold.item == item.id && hold.remaining_check_ins > 0).map(|hold| hold.reason.as_str());
        let (conflict, worker_conflict) = notes.conflicts(ctx, busy, item)?;
        Ok(Weighed {
            conflict,
            worker_conflict,
            overlaps: seen_overlap(ctx, item, behind_seen)?,
            noted: held.is_none() && notes.noted(ctx, item)?,
            held,
        })
    }

    /// As [`ReadyItem::actionable`] says of its row.
    fn placeable(&self) -> bool {
        !self.noted && unblocked(self.held.is_some(), self.conflict.is_some(), self.overlaps.is_some())
    }

    /// Whether it waits on a conflict or a live ledger hold: what
    /// [`friction`] counts as waiting. An undecided overlap alone is
    /// neither this nor placeable.
    fn waits(&self) -> bool {
        self.held.is_some() || self.conflict.is_some()
    }
}

/// The ready items ([`hub::ready_now`], only those the project's work
/// sees) the digest sees (`behind_seen`), placeable ones first
/// ([`ReadyItem::actionable`]; [`ordered_ready`]), then those that say a
/// hold note, then those held back, a higher outcome's first within each.
/// Nothing here reads who handed an item on or what waits behind it, but
/// for an item that says a note, whether a worker's ([`Notes::a_workers`]):
/// [`kept_ready`] reads those for the rows kept alone.
/// What is ready is `known` when the caller read it in this change already,
/// else read here against `busy`, the project's [`hub::Busy`] the digest
/// read once for this and its lanes alike. `turns` are the bounded roles,
/// each with its free room (0: full): the most turns it takes.
#[allow(clippy::too_many_arguments)]
fn ranked_ready(
    ctx: &Ctx,
    project: &ProjectId,
    ledger: &CheckInLedger,
    behind_seen: &mut BehindSight<'_>,
    notes: &mut Notes<'_>,
    busy: &hub::Busy,
    known: Option<&[Item]>,
    turns: &HashMap<RoleId, u32>,
) -> R<Vec<RankedReady>> {
    // Each outcome's place among the project's by rank, the first 1.
    let mut by_rank = ctx.list::<Outcome>("project = ?", &[Sql::Text(project.to_string())])?;
    by_rank.sort_by(|a, b| a.rank.cmp(&b.rank).then_with(|| a.id.cmp(&b.id)));
    let places: HashMap<OutcomeId, u32> = by_rank.into_iter().enumerate().map(|(at, o)| (o.id, u32::try_from(at + 1).unwrap_or(u32::MAX))).collect();
    let mut outcomes: HashMap<OutcomeId, Option<Rank>> = HashMap::new();
    let mut roles: HashMap<RoleId, Option<String>> = HashMap::new();
    let mut ranked = Vec::new();
    let read;
    let items: &[Item] = match known {
        Some(items) => items,
        None => {
            read = hub::ready_now_with_busy(ctx, project, Some(busy))?;
            &read
        }
    };
    for item in items.iter().cloned() {
        if !behind_seen.sees(ctx, &item)? {
            continue;
        }
        let outcome_rank = match &item.outcome {
            Some(id) => match outcomes.get(id) {
                Some(rank) => rank.clone(),
                None => {
                    let rank = ctx.get::<Outcome>(id.as_str())?.map(|o| o.rank);
                    outcomes.insert(id.clone(), rank.clone());
                    rank
                }
            },
            None => None,
        };
        ranked.push((outcome_rank, item));
    }
    // A higher outcome's items first, whatever their own rank; items under
    // no outcome last; then the item's rank, then its id.
    ranked.sort_by(|(a_rank, a), (b_rank, b)| {
        let key = |rank: &Option<Rank>| (rank.is_none(), rank.clone());
        key(a_rank).cmp(&key(b_rank)).then_with(|| a.rank.cmp(&b.rank)).then_with(|| a.id.cmp(&b.id))
    });
    let mut out = Vec::with_capacity(ranked.len());
    for (outcome_rank, item) in ranked {
        let role_id = match &item.holder {
            Holder::Agent { role: Some(id) } => Some(id.clone()),
            _ => None,
        };
        let role = match &role_id {
            Some(id) => match roles.get(id) {
                Some(name) => name.clone(),
                None => {
                    let name = ctx.get::<Role>(id.as_str())?.map(|r| flat(&r.name));
                    roles.insert(id.clone(), name.clone());
                    name
                }
            },
            None => None,
        };
        let Weighed { held, conflict, worker_conflict, overlaps, noted } = Weighed::of(ctx, &item, ledger, busy, behind_seen, notes)?;
        let hub_starts = hub_starts(ctx, &item)?;
        let tag = if overlaps.is_some() {
            "overlap_undecided"
        } else if hub_starts {
            "auto_dispatch"
        } else {
            "held_for_hive"
        };
        let broad_touch_words = conflict.as_ref().and_then(hub::ConflictReason::broad_touch_words);
        let row = ReadyItem {
            title: cut(&item.title, TITLE_CHARS),
            outcome_rank: outcome_rank.map(|rank| rank.to_string()),
            outcome_place: item.outcome.as_ref().and_then(|o| places.get(o).copied()),
            role,
            behind: 0,
            tag,
            overlaps,
            held: held.map(|reason| cut(reason, WORDS_CHARS)),
            handed_back: None,
            hold_note: None,
            noted,
            lanes: item.lanes.clone(),
            conflict: conflict.map(|why| cut(&why.words(), WORDS_CHARS)),
            worker_conflict: worker_conflict.map(|why| cut(&why.words(), WORDS_CHARS)),
            item: item.id.clone(),
        };
        out.push(RankedReady { item, row, role: role_id, broad_touch_words });
    }
    Ok(ordered_ready(out, turns))
}

/// Ready items in rank order (`ranked`), as the digest names them: first
/// the placeable ones ([`ReadyItem::actionable`]), then those only their
/// hold note keeps from it ([`ReadyItem::noted_alone`]: in review, in the
/// merge queue), each of the two in turns ([`in_turns`]), the second with
/// the room the first left; then those held back, in rank order. So an
/// item nobody has looked at is never past one Hive already placed
/// somewhere, however high that one's outcome ranks. `turns` is each
/// bounded role's free room, 0 for a full one (what is ready leaves out
/// what is held for a full role, but for the project's own Hive role, whose
/// room never hides an item and which has no turn here: `hub::ready_now`).
fn ordered_ready(ranked: Vec<RankedReady>, turns: &HashMap<RoleId, u32>) -> Vec<RankedReady> {
    let mut room = turns.clone();
    let (placeable, rest): (Vec<RankedReady>, Vec<RankedReady>) = ranked.into_iter().partition(|r| r.row.actionable());
    let (noted, waiting): (Vec<RankedReady>, Vec<RankedReady>) = rest.into_iter().partition(|r| r.row.noted_alone());
    let mut out = in_turns(placeable, &mut room);
    out.extend(in_turns(noted, &mut room));
    out.extend(waiting);
    out
}

/// `ranked` (in rank order) in rounds, each bounded role with free room
/// (`room`, taken from as it goes) taking one a round (the role whose best
/// item ranks first going first) until it has none left, then each of the
/// rest taking one a round: each role with no bound (the workspace's and
/// Hive's too), and the items held for no role (Hive's to place) together
/// as one, in the order each's best item ranks; then the bounded roles'
/// items past their room, a full role's every one, in rank order. So no
/// one role's backlog, bounded or not, crowds any other role or the
/// role-less items out of what the digest keeps, and a role with no room
/// left takes no turn from one with some.
fn in_turns(ranked: Vec<RankedReady>, room: &mut HashMap<RoleId, u32>) -> Vec<RankedReady> {
    use std::collections::VecDeque;
    let mut out = Vec::with_capacity(ranked.len());
    // Each bounded role, in the order its best item ranks, with its items
    // in rank order, each with its place in that order.
    let mut queues: Vec<(RoleId, VecDeque<(usize, RankedReady)>)> = Vec::new();
    // The rest, one queue each (each role, and none for the role-less), in
    // the order each's best item ranks: never a map's order.
    let mut rest_queues: Vec<(Option<RoleId>, VecDeque<RankedReady>)> = Vec::new();
    for (at, ready) in ranked.into_iter().enumerate() {
        match ready.role.clone().filter(|role| room.contains_key(role)) {
            Some(role) => match queues.iter_mut().find(|(key, _)| *key == role) {
                Some((_, queue)) => queue.push_back((at, ready)),
                None => queues.push((role, VecDeque::from([(at, ready)]))),
            },
            None => match rest_queues.iter_mut().find(|(key, _)| key == &ready.role) {
                Some((_, queue)) => queue.push_back(ready),
                None => rest_queues.push((ready.role.clone(), VecDeque::from([ready]))),
            },
        }
    }
    loop {
        let mut took = false;
        for (role, queue) in &mut queues {
            let Some(free) = room.get_mut(role).filter(|free| **free > 0) else { continue };
            if let Some((_, ready)) = queue.pop_front() {
                out.push(ready);
                *free -= 1;
                took = true;
            }
        }
        for (_, queue) in &mut rest_queues {
            if let Some(ready) = queue.pop_front() {
                out.push(ready);
                took = true;
            }
        }
        if !took {
            break;
        }
    }
    let mut past_room: Vec<(usize, RankedReady)> = queues.into_iter().flat_map(|(_, queue)| queue).collect();
    past_room.sort_by_key(|(at, _)| *at);
    out.extend(past_room.into_iter().map(|(_, ready)| ready));
    out
}

/// The rows of the ready items a digest keeps, with who handed each on
/// (named through `seen`), the note it was held back with and what waits
/// behind it: read for these alone, never for one left out.
fn kept_ready(ctx: &Ctx, seen: &mut AskSight<'_>, behind_seen: &mut BehindSight<'_>, kept: Vec<RankedReady>) -> R<Vec<ReadyItem>> {
    let mut out = Vec::with_capacity(kept.len());
    for RankedReady { item, mut row, .. } in kept {
        row.behind = behind_seen.behind(ctx, &item)?;
        row.handed_back = match hub::handed_back(ctx, &item)? {
            Some(back) => Some(format!("{} {}", handed_back_by(ctx, seen, &back)?, span(ctx.now.saturating_sub(back.at).max(0)))),
            None => None,
        };
        // One the hub starts itself says no note; any other is Hive's to
        // place, `auto_dispatch` on or not (gated, for any role or Hive's,
        // a role the hub may not start, sent back, an overlap Hive must
        // decide first), and says why it was handed on.
        row.hold_note = if row.held.is_none() && row.tag != "auto_dispatch" {
            // This round's alone ([`hub::note_to_place`]): never one a run
            // since took or its waits outlived, nor the last round's on a
            // reopened item. On one line as outside text is
            // ([`hub::as_data`]: no format marks or control characters),
            // and no `]` to close the `[HOLD NOTE: …]` it is shown in early.
            hub::note_to_place(ctx, &item)?.map(|note| cut(&hub::as_data(&note).replace(']', ")"), WORDS_CHARS)).filter(|note| !note.is_empty())
        } else {
            None
        };
        out.push(row);
    }
    Ok(out)
}

/// The ids of the roles in the project's scope `asked` names: its own, and
/// the workspace's shared ones (never a built-in system job's); by id, or
/// by name in any case and spacing. One that names none of them is
/// refused, naming those roles alone, so a role of another project or a
/// system job's is never matched nor told, and a misspelt one never reads
/// as an empty page.
fn roles_named(ctx: &Ctx, project: &ProjectId, asked: &str) -> R<HashSet<RoleId>> {
    let asked = asked.trim();
    let lower = flat(asked).to_lowercase();
    let in_scope = format!("{scope} = ? OR {scope} IS NULL", scope = crate::schema::SCOPE_PROJECT);
    let own: Vec<Role> = ctx
        .list::<Role>(&in_scope, &[Sql::Text(project.to_string())])?
        .into_iter()
        .filter(|role| match &role.scope {
            Scope::Project { project: of } => of == project,
            Scope::Workspace => role.built_in.is_none(),
        })
        .collect();
    let named: HashSet<RoleId> = own.iter().filter(|role| role.id.as_str() == asked || flat(&role.name).to_lowercase() == lower).map(|role| role.id.clone()).collect();
    if named.is_empty() {
        let mut names: Vec<String> = own.iter().map(|role| flat(&role.name)).collect();
        names.sort();
        names.dedup();
        let names = if names.is_empty() { "none".to_owned() } else { names.join(", ") };
        return invalid(format!("no role `{}` in this project; its roles: {names}", cut(&flat(asked), TITLE_CHARS)));
    }
    Ok(named)
}

/// Who handed a ready item on ([`hub::handed_back`]), as the digest says
/// it: the role's name only when the digest sees that run's thread
/// (`seen`) and the role is this project's own; else `a worker`, so no
/// unseen thread's role nor another project's or the workspace's is told.
fn handed_back_by(ctx: &Ctx, seen: &mut AskSight<'_>, back: &hub::HandedBack) -> R<String> {
    let unnamed = || Ok("a worker".to_owned());
    let Some(id) = &back.role else { return unnamed() };
    if !seen.thread_seen(ctx, &back.thread)? {
        return unnamed();
    }
    match ctx.get::<Role>(id.as_str())? {
        Some(role) if matches!(&role.scope, Scope::Project { project: of } if of == &seen.project) => Ok(flat(&role.name)),
        _ => unnamed(),
    }
}

// ------------------------------------------------------------------ digest

/// A project's digest as it stands now, `since` the revision its last
/// periodic check-in opened at (none: no delta is said). Reads only. Its
/// asks, open, changed since and waited on in the ledger alike, are those
/// the project's own work sees, and, read for a caller, whose threads the
/// caller sees too (`caller`, [`AskSight`]). The holds its ledger keeps
/// (`ledger.holds`, the `Held` section and each ready item's `held`) are
/// those on items the project's own work sees, and, read for a caller,
/// whose owing thread the caller sees too (`caller`, [`BehindSight::sees`]):
/// none on an item one of the assistant's conversations owes, nor one
/// owed across a sealed wall, nor one no longer there. Its stalled claims,
/// stuck items and items that need recovery (and their counts) are of
/// items seen so too: none owed across a sealed wall, by a straddling
/// helper, by one of the assistant's conversations, or by a live thread
/// the caller does not see; one owed by no thread always is. So are the
/// items On you with no ask, the stale and the ready ones, each role's
/// ready count, the delta's closed, unblocked, lapsed, reclaimed and stuck
/// items, and the overdue wakes on items and threads: each named and
/// counted only when seen. So are its routines due and failing
/// ([`routine_seen`]), the failed turns since the last check-in
/// ([`failed_turns`]) and what settled under an outcome ready to close
/// ([`ready_outcomes`]); and, for a caller, what is under way that a ready
/// item conflicts with and that fills a lane (`hub::Busy::seen_by`). Told
/// whole, seen or not, as bare numbers and never a name: each role's
/// active threads and free slots ([`role_rooms`]). What it says of the
/// board (its queues, threads marked ready, recent posts, overdue
/// schedules) is held to `board`, the reader's read gate
/// (`board::read_gate`, or the Hive seat's for the periodic check-in): only
/// channels it allows are counted, and with none nothing of the board is.
pub(crate) fn digest(
    ctx: &Ctx,
    project: &Project,
    since: Option<Revision>,
    since_at: Option<Millis>,
    caller: Option<&dyn Fn(&ThreadId) -> bool>,
    board: Option<&crate::board::ReadGate>,
    sees_rules: bool,
) -> R<CheckInDigest> {
    digest_reaching(ctx, project, since, since_at, caller, board, None, sees_rules)
}

/// [`digest`], the connections it names held to those that reach the
/// caller too (`reaches`, as a read of connections holds them: none for
/// the member and the hub's own check-in, reached by them all).
#[allow(clippy::too_many_arguments)]
pub(crate) fn digest_reaching(
    ctx: &Ctx,
    project: &Project,
    since: Option<Revision>,
    since_at: Option<Millis>,
    caller: Option<&dyn Fn(&ThreadId) -> bool>,
    board: Option<&crate::board::ReadGate>,
    reaches: Option<&dyn Fn(&Reach) -> bool>,
    sees_rules: bool,
) -> R<CheckInDigest> {
    digest_with_ready(ctx, project, since, since_at, caller, board, reaches, None, None, None, sees_rules)
}

/// [`digest_reaching`], given the project's ready items
/// ([`hub::ready_now`]) when its caller read them in this change already,
/// nothing written since (a periodic check-in opening): those items are
/// not read again. Here the project's [`hub::Busy`] is read once, and that
/// one read serves both [`ranked_ready`] and [`lane_loads_of`] (a caller giving
/// `known_ready` may have read a `Busy` of its own to find them); its
/// roles' room is read once for the roles and the free slots.
///
/// `counted`: the claims this check-in counts one more check-in of
/// (`check_in_ops::stalled_to_count`), when they are not written yet: each
/// is said as it will stand. `why`: why what failed did, as its reader is
/// told it ([`WhyTold`]).
#[allow(clippy::too_many_arguments)]
pub(crate) fn digest_with_ready(
    ctx: &Ctx,
    project: &Project,
    since: Option<Revision>,
    since_at: Option<Millis>,
    caller: Option<&dyn Fn(&ThreadId) -> bool>,
    board: Option<&crate::board::ReadGate>,
    reaches: Option<&dyn Fn(&Reach) -> bool>,
    why: Option<WhyTold<'_>>,
    known_ready: Option<&[Item]>,
    counted: Option<&HashSet<ItemId>>,
    sees_rules: bool,
) -> R<CheckInDigest> {
    digest_inner(ctx, project, since, since_at, caller, board, reaches, None, why, known_ready, counted, None, sees_rules)
}

/// [`digest_reaching`], its ready items paged through `filter`
/// (`project.check_in_state`): only those it matches, past its offset and
/// up to its limit, each read only after the digest sees it; who handed
/// one on and its hold note read for the page alone. Every other count,
/// the friction and each role's room are the whole digest's, and
/// `ready_page` says where the page stands. With no `filter`, the digest
/// unpaged. `sees_routine`: whether the caller is told a routine by a read
/// of routines (none: the member and the hub), weighed beside the digest's
/// own sight of it ([`routine_seen`]). `why`: why what failed did, as the
/// caller is told it ([`WhyTold`]).
#[allow(clippy::too_many_arguments)]
pub(crate) fn digest_filtered(
    ctx: &Ctx,
    project: &Project,
    since: Option<Revision>,
    since_at: Option<Millis>,
    caller: Option<&dyn Fn(&ThreadId) -> bool>,
    board: Option<&crate::board::ReadGate>,
    reaches: Option<&dyn Fn(&Reach) -> bool>,
    sees_routine: Option<&dyn Fn(&Routine) -> bool>,
    why: Option<WhyTold<'_>>,
    filter: Option<&ReadyFilter>,
    sees_rules: bool,
) -> R<CheckInDigest> {
    digest_inner(ctx, project, since, since_at, caller, board, reaches, sees_routine, why, None, None, filter, sees_rules)
}

/// A digest that takes this long, in milliseconds, or longer says where its
/// time went.
const SLOW_DIGEST_MS: u128 = 250;

/// Where a digest's time went, step by step: names and numbers alone.
struct Laps {
    began: std::time::Instant,
    at: std::time::Instant,
    spent: Vec<(&'static str, u128)>,
}

impl Laps {
    fn start() -> Laps {
        let now = std::time::Instant::now();
        Laps { began: now, at: now, spent: Vec::new() }
    }

    /// The step `name` ended now; the next begins.
    fn end(&mut self, name: &'static str) {
        let now = std::time::Instant::now();
        self.spent.push((name, now.duration_since(self.at).as_millis()));
        self.at = now;
    }

    fn line(&self, project: &ProjectId) -> Option<String> {
        let run_ms = self.began.elapsed().as_millis();
        if run_ms < SLOW_DIGEST_MS {
            return None;
        }
        let steps: Vec<String> = self.spent.iter().filter(|(_, ms)| *ms > 0).map(|(name, ms)| format!("{name}={ms}ms")).collect();
        Some(format!("pill-record: slow check-in digest: project={project} run_ms={run_ms} phases=[{}]", steps.join(" ")))
    }

    fn say(&self, project: &ProjectId) {
        if let Some(line) = self.line(project) {
            eprintln!("{line}");
        }
    }
}

/// The project's ledger as a digest tells it, its reader's sight its own
/// (`seen`, `behind_seen`), with the state of each `release_item` it names:
/// what the whole digest and a read of the ledger alone
/// ([`ledger_alone`]) both say. Read by key alone: the asks and the items
/// it names, never a table.
///
/// The project's own row keeps them all (the member's too), for
/// `open_periodic` to count down and prune.
fn seen_ledger(ctx: &Ctx, project: &Project, seen: &mut AskSight<'_>, behind_seen: &mut BehindSight<'_>) -> R<(CheckInLedger, HashMap<ItemId, ItemState>)> {
    let mut ledger = project.check_in_ledger.clone();
    // One whose time is up, the periodic check-in off, reads as expired
    // everywhere.
    for hold in &mut ledger.holds {
        if !crate::check_in_ops::hold_lasts(project, hold, ctx.now) {
            hold.remaining_check_ins = 0;
        }
    }
    // The asks the ledger waits on, as the digest's open asks are: only
    // those seen (`seen`), one no longer there never.
    let mut waiting = Vec::with_capacity(ledger.pending_asks.len());
    for pending in std::mem::take(&mut ledger.pending_asks) {
        if let Some(ask) = ctx.get::<Ask>(pending.ask.as_str())? {
            if seen.sees(ctx, &ask)? {
                waiting.push(pending);
            }
        }
    }
    ledger.pending_asks = waiting;
    // The holds the ledger keeps, alike: only those on an item seen
    // (`behind_seen`), one no longer there never, so no unseen item's id,
    // reason or recheck condition is told. The digest's lists that a hold
    // keeps an item out of (`needs_recovery`, `unasked_on_member`,
    // `unscheduled_outside`) read these seen holds: they name only seen
    // items, and a hold is seen exactly when its item is (one cache), so
    // hiding a hold never puts its item there.
    // A kept hold names the item whose close ends it (`release_item`) only
    // when that item is seen the same way: one held from the work or the
    // caller is left out, the hold told without it.
    let mut held = Vec::with_capacity(ledger.holds.len());
    let mut release_item_states = HashMap::new();
    for mut hold in std::mem::take(&mut ledger.holds) {
        if let Some(item) = ctx.get::<Item>(hold.item.as_str())? {
            if behind_seen.sees(ctx, &item)? {
                if let Some(release) = &hold.release_item {
                    let seen = match ctx.get::<Item>(release.as_str())? {
                        Some(releasing) if behind_seen.sees(ctx, &releasing)? => Some(releasing.state),
                        _ => None,
                    };
                    match seen {
                        Some(state) => {
                            release_item_states.insert(release.clone(), state);
                        }
                        None => hold.release_item = None,
                    }
                }
                held.push(hold);
            }
        }
    }
    ledger.holds = held;
    Ok((ledger, release_item_states))
}

/// The stalled claims a digest names, and how many of all of them failed:
/// failed claims first (at most [`FAILED_MOST`]), never crowded out by
/// healthy ones past their own cap ([`STALLED_MOST`]).
fn kept_stalled(stalled: Vec<StalledClaim>) -> (Vec<StalledClaim>, usize) {
    let (failed, healthy): (Vec<StalledClaim>, Vec<StalledClaim>) = stalled.into_iter().partition(|s| s.failed);
    let failed_count = failed.len();
    (failed.into_iter().take(FAILED_MOST).chain(healthy.into_iter().take(STALLED_MOST)).collect(), failed_count)
}

/// What is under way, as this reader is told it: for a caller, only what
/// it sees too, so what is ready, each conflict, the counts of both, each
/// role's placeable work, the friction and the lanes all say one thing and
/// none is backed by work kept from it. The hub's own starts weigh
/// `Busy::of`, whoever reads.
fn busy_told(ctx: &Ctx, project: &ProjectId, seen: &mut AskSight<'_>, behind_seen: &mut BehindSight<'_>) -> R<hub::Busy> {
    match behind_seen.caller {
        Some(_) => hub::Busy::seen_by(ctx, project, seen, behind_seen),
        None => hub::Busy::of(ctx, project),
    }
}

/// The bounded roles, each with its free room: the most turns it takes
/// among the placeable ready items ([`ranked_ready`]).
fn role_turns(roles: &[RoleRoom]) -> HashMap<RoleId, u32> {
    roles
        .iter()
        .filter(|r| r.at_once.is_some())
        .filter_map(|r| r.free.map(|free| (r.role.clone(), u32::try_from(free.max(0)).unwrap_or(u32::MAX))))
        .collect()
}

/// The ids of the roles a filter asks for ([`roles_named`]): none when it
/// asks for no role, one naming no role in scope refused.
fn roles_asked(ctx: &Ctx, project: &ProjectId, filter: &ReadyFilter) -> R<Option<HashSet<RoleId>>> {
    filter.role_asked().map(|asked| roles_named(ctx, project, &asked)).transpose()
}

/// How many ready items the digest sees, and how many of them of each kind,
/// as [`CheckInDigest`]'s fields of the same names say them: of every one,
/// whatever a [`ReadyFilter`] pages.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct ReadyCounts {
    pub ready_count: usize,
    pub ready_actionable_count: usize,
    pub ready_noted_count: usize,
    pub ready_held_count: usize,
    pub ready_conflicted_count: usize,
}

impl ReadyCounts {
    fn of(ranked: &[RankedReady]) -> ReadyCounts {
        let count = |of: fn(&ReadyItem) -> bool| ranked.iter().filter(|r| of(&r.row)).count();
        ReadyCounts {
            ready_count: ranked.len(),
            ready_actionable_count: count(ReadyItem::actionable),
            ready_noted_count: count(ReadyItem::noted_alone),
            ready_held_count: count(|row| row.held.is_some()),
            ready_conflicted_count: count(|row| row.conflict.is_some() || row.overlaps.is_some()),
        }
    }
}

/// The page of the ranked ready items `filter` asks for (`roles_asked`: its
/// role's ids, [`roles_asked`]), and where it stands among those that match.
fn paged_ready(
    ctx: &Ctx,
    seen: &mut AskSight<'_>,
    behind_seen: &mut BehindSight<'_>,
    ranked: Vec<RankedReady>,
    filter: &ReadyFilter,
    roles_asked: Option<&HashSet<RoleId>>,
) -> R<(Vec<ReadyItem>, ReadyPage)> {
    let matching: Vec<RankedReady> = ranked
        .into_iter()
        .filter(|r| !filter.actionable_only || r.row.actionable())
        .filter(|r| roles_asked.is_none_or(|ids| r.role.as_ref().is_some_and(|role| ids.contains(role))))
        .collect();
    let total = matching.len();
    let offset = usize::try_from(filter.offset.unwrap_or(0)).unwrap_or(usize::MAX);
    let limit = filter.limit.map_or(READY_MOST, |n| usize::try_from(n.clamp(1, READY_PAGE_MOST)).unwrap_or(READY_MOST));
    let rows: Vec<RankedReady> = matching.into_iter().skip(offset).take(limit).collect();
    let page = ReadyPage { ready_total_matching: total, ready_offset: offset, ready_limit: limit, ready_has_more: offset.saturating_add(rows.len()) < total };
    Ok((kept_ready(ctx, seen, behind_seen, rows)?, page))
}

// ------------------------------------------------ one section, read alone
//
// `project.check_in_state` with a `section`: what the whole digest says of
// it, worked out by the same functions under the same sight, and none of
// the rest read. Each is bounded by the digest's own caps.

/// The stalled claims, those a long job holds and the stuck items, as
/// [`CheckInDigest`]'s fields of the same names say them.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct StalledSection {
    pub stalled_count: usize,
    pub failed_count: usize,
    pub stuck_count: usize,
    #[serde(skip_serializing_if = "is_zero")]
    pub job_held_count: usize,
    pub nudge_after_ms: Millis,
    pub stalled: Vec<StalledClaim>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub job_held: Vec<JobHeldClaim>,
    pub stuck: Vec<StuckItem>,
}

/// Each role's room and the lanes, as [`CheckInDigest`]'s fields of the
/// same names say them.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RolesSection {
    pub free_slots: u32,
    pub roles: Vec<RoleRoom>,
    pub lanes: Vec<LaneLoad>,
}

/// A page of the ready items, where it stands and how many there are, as a
/// filtered [`CheckInDigest`] says them.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ReadySection {
    #[serde(flatten)]
    pub counts: ReadyCounts,
    #[serde(flatten)]
    pub page: ReadyPage,
    pub ready: Vec<ReadyItem>,
}

/// The digest's ledger alone ([`seen_ledger`]): reads by key, no table.
pub(crate) fn ledger_alone(ctx: &Ctx, project: &Project, caller: Option<&dyn Fn(&ThreadId) -> bool>) -> R<CheckInLedger> {
    let id = &project.id;
    Ok(seen_ledger(ctx, project, &mut AskSight::new(id, caller), &mut BehindSight::new(id, caller))?.0)
}

/// The digest's items to recover alone, and how many there are: those the
/// ledger holds left out, as there.
pub(crate) fn needs_recovery_alone(ctx: &Ctx, project: &Project, caller: Option<&dyn Fn(&ThreadId) -> bool>) -> R<(Vec<RecoveryItem>, usize)> {
    let id = &project.id;
    let (mut seen, mut behind_seen) = (AskSight::new(id, caller), BehindSight::new(id, caller));
    let (ledger, _) = seen_ledger(ctx, project, &mut seen, &mut behind_seen)?;
    needs_recovery(ctx, id, &ledger, &mut seen, &mut behind_seen)
}

/// The digest's stalled claims, those a long job holds and stuck items alone.
/// `why`: why a claim's thread failed, as the caller is told it
/// ([`WhyTold`]).
pub(crate) fn stalled_alone(ctx: &Ctx, project: &Project, caller: Option<&dyn Fn(&ThreadId) -> bool>, why: Option<WhyTold<'_>>) -> R<StalledSection> {
    let id = &project.id;
    let (mut seen, mut behind_seen) = (AskSight::new(id, caller), BehindSight::new(id, caller));
    let stalled = stalled(ctx, id, &project.check_in_policy, &mut seen, &mut behind_seen, why)?;
    let stalled_count = stalled.len();
    let (stalled, failed_count) = kept_stalled(stalled);
    let job_held = job_held(ctx, id, &mut seen, &mut behind_seen)?;
    let stuck = stuck(ctx, id, &mut seen, &mut behind_seen)?;
    Ok(StalledSection {
        stalled_count,
        failed_count,
        job_held_count: job_held.len(),
        job_held: job_held.into_iter().take(JOB_HELD_MOST).collect(),
        stuck_count: stuck.len(),
        nudge_after_ms: crate::check_in_ops::stalled_after(&project.check_in_policy),
        stalled,
        stuck: stuck.into_iter().take(STUCK_MOST).collect(),
    })
}

/// The digest's role rooms, free slots and lanes alone.
pub(crate) fn roles_alone(ctx: &Ctx, project: &Project, caller: Option<&dyn Fn(&ThreadId) -> bool>) -> R<RolesSection> {
    let id = &project.id;
    let (mut seen, mut behind_seen) = (AskSight::new(id, caller), BehindSight::new(id, caller));
    let (ledger, _) = seen_ledger(ctx, project, &mut seen, &mut behind_seen)?;
    let busy = busy_told(ctx, id, &mut seen, &mut behind_seen)?;
    let roles = role_rooms(ctx, id, &ledger, &busy, &mut behind_seen, &mut Notes::new(project))?;
    let lanes = lane_loads_of(ctx, project, &busy, Some(&mut behind_seen))?;
    Ok(RolesSection { free_slots: slots_free(&roles), roles, lanes })
}

/// The digest's ready items alone, the page `filter` asks for: always
/// paged, its first [`READY_MOST`] when `filter` asks for nothing.
pub(crate) fn ready_alone(ctx: &Ctx, project: &Project, caller: Option<&dyn Fn(&ThreadId) -> bool>, filter: &ReadyFilter) -> R<ReadySection> {
    let id = &project.id;
    let asked = roles_asked(ctx, id, filter)?;
    let (mut seen, mut behind_seen) = (AskSight::new(id, caller), BehindSight::new(id, caller));
    let (ledger, _) = seen_ledger(ctx, project, &mut seen, &mut behind_seen)?;
    let busy = busy_told(ctx, id, &mut seen, &mut behind_seen)?;
    let mut notes = Notes::new(project);
    let roles = role_rooms(ctx, id, &ledger, &busy, &mut behind_seen, &mut notes)?;
    let ranked = ranked_ready(ctx, id, &ledger, &mut behind_seen, &mut notes, &busy, None, &role_turns(&roles))?;
    let counts = ReadyCounts::of(&ranked);
    let (ready, page) = paged_ready(ctx, &mut seen, &mut behind_seen, ranked, filter, asked.as_ref())?;
    Ok(ReadySection { counts, page, ready })
}

#[allow(clippy::too_many_arguments)]
fn digest_inner(
    ctx: &Ctx,
    project: &Project,
    since: Option<Revision>,
    since_at: Option<Millis>,
    caller: Option<&dyn Fn(&ThreadId) -> bool>,
    board: Option<&crate::board::ReadGate>,
    reaches: Option<&dyn Fn(&Reach) -> bool>,
    sees_routine: Option<&dyn Fn(&Routine) -> bool>,
    why: Option<WhyTold<'_>>,
    known_ready: Option<&[Item]>,
    counted: Option<&HashSet<ItemId>>,
    filter: Option<&ReadyFilter>,
    sees_rules: bool,
) -> R<CheckInDigest> {
    let id = &project.id;
    let mut laps = Laps::start();
    // The role a filter asks for, checked before anything else is read: a
    // blank one asks for none, and one naming no role in scope is refused
    // at once.
    let roles_asked = match filter {
        Some(filter) => roles_asked(ctx, id, filter)?,
        None => None,
    };
    let mut seen = AskSight::new(id, caller);
    let mut behind_seen = BehindSight::new(id, caller);
    let (ledger, release_item_states) = seen_ledger(ctx, project, &mut seen, &mut behind_seen)?;
    laps.end("ledger");
    let open = project_open_asks(ctx, id)?;
    let (asks_for_hive, member_asks, asked_items) = open_asks(ctx, &open, &mut seen)?;
    let asks_to_refresh = asks_to_refresh(ctx, project, &open, &mut seen)?;
    let unasked_on_member = unasked_on_member(ctx, id, &ledger, &asked_items, &mut seen, &mut behind_seen)?;
    let unscheduled_outside = unscheduled_outside(ctx, id, &ledger, &open, &mut seen, &mut behind_seen)?;
    laps.end("asks");
    let mut stalled = stalled(ctx, id, &project.check_in_policy, &mut seen, &mut behind_seen, why)?;
    if let Some(counted) = counted {
        for claim in stalled.iter_mut().filter(|claim| !claim.ungoverned && counted.contains(&claim.item)) {
            claim.idle_check_ins = claim.idle_check_ins.saturating_add(1);
        }
    }
    laps.end("stalled");
    let stalled_count = stalled.len();
    let policy = &project.check_in_policy;
    let nudge_after_ms = crate::check_in_ops::stalled_after(policy);
    let (stalled_governed, stalled_longest) = stalled_governed(&stalled, nudge_after_ms);
    let (stalled, failed_count) = kept_stalled(stalled);
    let job_held = job_held(ctx, id, &mut seen, &mut behind_seen)?;
    laps.end("job_held");
    let stuck = stuck(ctx, id, &mut seen, &mut behind_seen)?;
    let (needs_recovery, needs_recovery_count) = needs_recovery(ctx, id, &ledger, &mut seen, &mut behind_seen)?;
    laps.end("recovery");
    let due = due(ctx, id, board, &mut seen, &mut behind_seen, sees_routine)?;
    let stale_days = project.check_in_policy.stale_days();
    let stale = stale(ctx, id, stale_days, &mut behind_seen)?;
    laps.end("due");
    let busy = busy_told(ctx, id, &mut seen, &mut behind_seen)?;
    laps.end("busy");
    // Each role's room, read once: the free slots are its bounded roles'
    // free room summed, as [`free_slots`] counts them, and the bounded
    // roles take turns among the placeable ready items, as many as their
    // room: a full one none, never as if it had no bound.
    let mut notes = Notes::new(project);
    let roles = role_rooms(ctx, id, &ledger, &busy, &mut behind_seen, &mut notes)?;
    laps.end("roles");
    let free_slots = slots_free(&roles);
    let turns = role_turns(&roles);
    // Each ready item's `held` from the seen holds alone (`ledger`).
    let ranked = ranked_ready(ctx, id, &ledger, &mut behind_seen, &mut notes, &busy, known_ready, &turns)?;
    laps.end("ready");
    let ReadyCounts { ready_count, ready_actionable_count, ready_noted_count, ready_held_count, ready_conflicted_count } = ReadyCounts::of(&ranked);
    let board_gate = board;
    let board = match board_gate {
        Some(gate) => board_depth(ctx, id, gate)?,
        None => BoardDepth::default(),
    };
    laps.end("board_depth");
    // Counted from every ready item, borrowed before the page takes them.
    let friction = {
        let all_ready: Vec<&ReadyItem> = ranked.iter().map(|r| &r.row).collect();
        let broad_touch: Vec<&str> = ranked.iter().filter_map(|r| r.broad_touch_words.as_deref()).collect();
        friction(&Friction {
            cards: &project.check_in_scorecards,
            ready: &all_ready,
            broad_touch: &broad_touch,
            ready_actionable_count,
            free_slots,
            stalled_governed,
            stalled_longest,
            board: &board,
        })
    };
    let (ready, ready_page) = match filter {
        None => (kept_ready(ctx, &mut seen, &mut behind_seen, ranked.into_iter().take(READY_MOST).collect())?, None),
        Some(filter) => {
            let (ready, page) = paged_ready(ctx, &mut seen, &mut behind_seen, ranked, filter, roles_asked.as_ref())?;
            (ready, Some(page))
        }
    };
    let failed = failed_routines(ctx, id, since_at, &mut seen, &mut behind_seen, sees_routine, why)?;
    laps.end("ready_page");
    let outcomes_ready = ready_outcomes(ctx, id, None, &mut behind_seen)?;
    laps.end("outcomes_ready");
    // A project's first check-in reads the last day's, as the board's
    // recent posts do.
    let discussions = member_discussions(ctx, id, since_at.unwrap_or_else(|| ctx.now.saturating_sub(DAY_MS)), &project.check_in_at_work, caller)?;
    laps.end("discussions");
    let board_activity = match board_gate {
        Some(gate) => board_activity(ctx, id, since, gate, &mut seen)?,
        None => Vec::new(),
    };
    laps.end("board_activity");
    let active_outcomes = active_outcomes(ctx, project, &mut seen, &mut behind_seen)?;
    laps.end("active_outcomes");
    let connections = connections_needing_attention(ctx, id, reaches)?;
    let (playbooks, playbooks_count) = project_playbooks(ctx, id)?;
    // Only for a reader the project's wiki is open to (`sees_rules`).
    let rules_page = if sees_rules { rules_page(ctx, id)? } else { None };
    laps.end("wiki");
    let delta = match since {
        Some(since) => Some(delta(ctx, project, since, &mut seen, &mut behind_seen)?),
        None => None,
    };
    laps.end("delta");
    let lanes = lane_loads_of(ctx, project, &busy, Some(&mut behind_seen))?;
    laps.end("lanes");
    laps.say(id);
    Ok(CheckInDigest {
        project: Some(id.clone()),
        at: ctx.now,
        roles,
        free_slots,
        board,
        delta,
        stalled_count,
        failed_count,
        stalled,
        job_held_count: job_held.len(),
        job_held: job_held.into_iter().take(JOB_HELD_MOST).collect(),
        stuck_count: stuck.len(),
        stuck: stuck.into_iter().take(STUCK_MOST).collect(),
        needs_recovery_count,
        needs_recovery,
        asks_for_hive_count: asks_for_hive.len(),
        asks_for_hive: asks_for_hive.into_iter().take(ASKS_MOST).collect(),
        member_asks_count: member_asks.len(),
        member_asks: member_asks.into_iter().take(ASKS_MOST).collect(),
        asks_to_refresh_count: asks_to_refresh.len(),
        asks_to_refresh: asks_to_refresh.into_iter().take(ASKS_MOST).collect(),
        unasked_on_member_count: unasked_on_member.len(),
        unasked_on_member: unasked_on_member.into_iter().take(ASKS_MOST).collect(),
        unscheduled_outside_count: unscheduled_outside.len(),
        unscheduled_outside: unscheduled_outside.into_iter().take(ASKS_MOST).collect(),
        due_count: due.len(),
        due: due.into_iter().take(ASKS_MOST).collect(),
        stale_count: stale.len(),
        stale: stale.into_iter().take(STALE_MOST).collect(),
        stale_days,
        lanes,
        ready_count,
        ready,
        ready_actionable_count,
        ready_noted_count,
        ready_held_count,
        ready_conflicted_count,
        ready_page,
        failed_routines_count: failed.len(),
        failed_routines: failed.into_iter().take(FAILED_ROUTINES_MOST).collect(),
        outcomes_ready_count: outcomes_ready.len(),
        outcomes_ready: outcomes_ready.into_iter().take(READY_OUTCOMES_MOST).collect(),
        ledger,
        release_item_states,
        scorecards: project.check_in_scorecards.iter().rev().take(SCORECARDS_SHOWN).rev().cloned().collect(),
        friction,
        member_discussions: discussions.named,
        member_discussions_count: discussions.count,
        discussion_ids: discussions.ids,
        discussions_at_work: discussions.at_work,
        // The periodic check-in opening sets its own (the row's was just
        // stamped, so this reads nothing there).
        horizon_check: match horizon_due_since(project, ctx.now) {
            Some(at) if hub::periodic_would_open(ctx, project)? => Some(ctx.now.saturating_sub(at)),
            _ => None,
        },
        nudge_after_ms,
        nudges_off: policy.nudge_mins() == 0,
        reclaim_after_check_ins: policy.reclaim_check_ins(),
        reclaim_idle_ms: Millis::from(policy.reclaim_mins()).saturating_mul(60_000),
        connections_count: connections.len(),
        connections: connections.into_iter().take(CONNECTIONS_MOST).collect(),
        board_activity_count: board_activity.len(),
        board_activity: board_activity.into_iter().take(BOARD_ACTIVITY_MOST).collect(),
        active_outcomes_count: active_outcomes.len(),
        active_outcomes: active_outcomes.into_iter().take(ACTIVE_OUTCOMES_MOST).collect(),
        playbooks,
        playbooks_count,
        rules_page,
    })
}

/// The project's `rules` wiki page whole ([`CheckInDigest::rules_page`]):
/// live (not archived), of the project's own wiki, and its trimmed body
/// not empty and at most [`RULES_INLINE_MOST_BYTES`]. Said on every
/// check-in, repeat ones too: a rule is never left to memory.
pub(crate) fn rules_page(ctx: &Ctx, project: &ProjectId) -> R<Option<DigestRulesPage>> {
    let Some(page) = ctx.list::<WikiPage>("project = ? AND slug = ?", &[Sql::Text(project.to_string()), Sql::Text(RULES_SLUG.to_owned())])?.into_iter().next() else {
        return Ok(None);
    };
    if page.archived || page.project.as_ref() != Some(project) {
        return Ok(None);
    }
    let body = page.body.trim();
    if body.is_empty() || body.len() > RULES_INLINE_MOST_BYTES {
        return Ok(None);
    }
    Ok(Some(DigestRulesPage { version: u64::from(page.version), body: body.to_owned() }))
}

/// The project's own playbooks (scoped to it), by name then id, at most
/// [`PLAYBOOKS_MOST`] named, each with at most [`PLAYBOOK_STEPS_MOST`]
/// step titles, and how many there are: read through the index on scope.
fn project_playbooks(ctx: &Ctx, project: &ProjectId) -> R<(Vec<DigestPlaybook>, usize)> {
    let mut all = ctx.list::<Playbook>(&format!("{} = ?", crate::schema::SCOPE_PROJECT), &[Sql::Text(project.to_string())])?;
    all.retain(|p| matches!(&p.scope, Scope::Project { project: of } if of == project));
    all.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then_with(|| a.id.cmp(&b.id)));
    let count = all.len();
    let kept = all
        .iter()
        .take(PLAYBOOKS_MOST)
        .map(|p| DigestPlaybook {
            name: cut(&p.name, TITLE_CHARS),
            steps: p.steps.iter().take(PLAYBOOK_STEPS_MOST).map(|s| cut(&s.title, TITLE_CHARS)).collect(),
            more_steps: p.steps.len().saturating_sub(PLAYBOOK_STEPS_MOST),
        })
        .collect();
    Ok((kept, count))
}

/// A playbook as the digest's Playbooks line says it: its name, then its
/// steps in order (`+N more` past those named).
fn playbook_entry(p: &DigestPlaybook) -> String {
    if p.steps.is_empty() {
        return p.name.clone();
    }
    let mut steps = p.steps.join(" -> ");
    if p.more_steps > 0 {
        steps.push_str(&format!(" -> +{} more", p.more_steps));
    }
    format!("{} ({steps})", p.name)
}

fn is_zero_millis(ms: &Millis) -> bool {
    *ms == 0
}

/// The project's board channels posted in after `since` (else in the last
/// day), most posts first, then the newest, then by path: posts and replies
/// alone (a task's brief or a notice the hub wrote is bookkeeping), none
/// deleted, in a channel not archived that `gate` allows (filtered before
/// anything is counted or capped), by an author the project's work and
/// the caller see (`AskSight`: a thread across a sealed wall, one of the
/// assistant's conversations, one gone or hidden from the caller is left
/// out, its post never counted). Each channel's posts are counted by
/// author too, so one author's run of posts is never masked by another's
/// newer one. Reads the newest [`BOARD_POSTS_READ`] written since, by the
/// board's own revision index, projecting only the fields it says.
fn board_activity(ctx: &Ctx, project: &ProjectId, since: Option<Revision>, gate: &crate::board::ReadGate, seen: &mut AskSight<'_>) -> R<Vec<BoardActivity>> {
    let (floor, at_least) = match since {
        Some(since) => (i64::try_from(since.0).unwrap_or(i64::MAX), Millis::MIN),
        None => {
            let from = ctx.now.saturating_sub(DAY_MS);
            (hub::written_floor(ctx, from)?, from)
        }
    };
    let mut posts: Vec<RecentPost> = Vec::new();
    {
        let mut stmt = ctx.conn.prepare_cached(&recent_posts_sql())?;
        let mut rows = stmt.query(rusqlite::params![project.as_str(), floor, at_least, BOARD_POSTS_READ])?;
        while let Some(row) = rows.next()? {
            let text = |n: usize| -> R<Option<String>> { Ok(row.get_ref(n)?.as_str().ok().map(str::to_owned)) };
            // One row it cannot read is left out, never the whole digest.
            let Some(Ok(channel)) = text(0)?.map(|c| c.parse::<BoardChannelId>()) else { continue };
            let thread = match text(1)?.as_deref() {
                Some("thread") => match text(2)?.map(|t| t.parse::<ThreadId>()) {
                    Some(Ok(thread)) => Some(thread),
                    _ => continue,
                },
                _ => None,
            };
            let at = row.get_ref(4)?.as_i64().unwrap_or(Millis::MIN);
            posts.push(RecentPost { channel, thread, handle: text(3)?.unwrap_or_default(), at, body: text(5)?.unwrap_or_default() });
        }
    }
    let mut channels: HashMap<BoardChannelId, Option<String>> = HashMap::new();
    // Each channel's authors, newest post first (rows come newest first).
    let mut by_path: BTreeMap<String, Vec<BoardAuthor>> = BTreeMap::new();
    for post in posts {
        if !channels.contains_key(&post.channel) {
            let path = ctx
                .get::<BoardChannel>(post.channel.as_str())?
                .filter(|c| !c.archived && c.project == *project && gate.allows(&c.path))
                .map(|c| flat(&c.path));
            channels.insert(post.channel.clone(), path);
        }
        let Some(Some(path)) = channels.get(&post.channel) else { continue };
        if let Some(thread) = &post.thread {
            if !seen.thread_seen(ctx, thread)? {
                continue;
            }
        }
        let by = match &post.thread {
            Some(thread) => thread.to_string(),
            None if post.handle.is_empty() => "member".to_owned(),
            None => flat(&post.handle),
        };
        let authors = by_path.entry(path.clone()).or_default();
        match authors.iter_mut().find(|a| a.by == by) {
            Some(author) => author.posts += 1,
            None => authors.push(BoardAuthor { by, posts: 1, latest_at: post.at, latest: post.body }),
        }
    }
    let mut out: Vec<BoardActivity> = by_path
        .into_iter()
        .map(|(path, authors)| {
            let posts = authors.iter().map(|a| a.posts).sum();
            let latest_at = authors.iter().map(|a| a.latest_at).max().unwrap_or(Millis::MIN);
            let more_authors = authors.len().saturating_sub(BOARD_AUTHORS_MOST);
            BoardActivity { path, posts, latest_at, authors: said_authors(authors), more_authors }
        })
        .collect();
    out.sort_by(|a, b| b.posts.cmp(&a.posts).then_with(|| b.latest_at.cmp(&a.latest_at)).then_with(|| a.path.cmp(&b.path)));
    Ok(out)
}

/// What [`board_depth`] reads for a reader held to its grants: a project's
/// (`?1`) open tasks, each one's channel and state alone.
pub(crate) fn open_tasks_sql() -> String {
    format!(
        "SELECT channel, task_state FROM {} WHERE gone = 0 AND project = ?1 AND task_state IN ('ready', 'waiting', 'claimed', 'blocked')",
        crate::schema::table(RowKind::BoardPost)
    )
}

/// One post [`board_activity`] reads: its channel, its author (a thread,
/// else its handle), when, and its words.
struct RecentPost {
    channel: BoardChannelId,
    thread: Option<ThreadId>,
    handle: String,
    at: Millis,
    body: String,
}

/// What [`board_activity`] reads: a project's (`?1`) posts and replies
/// written after a revision (`?2`), at or after a time (`?3`), newest
/// first, at most `?4`; only the fields it says, never the whole body.
pub(crate) fn recent_posts_sql() -> String {
    format!(
        "SELECT channel, json_extract(body, '$.by.kind'), json_extract(body, '$.by.thread'), json_extract(body, '$.handle'), \
         json_extract(body, '$.at'), json_extract(body, '$.body') FROM {} \
         WHERE gone = 0 AND project = ?1 AND rev > ?2 AND created_rev > ?2 \
         AND json_extract(body, '$.kind') = 'post' AND IFNULL(json_extract(body, '$.deleted'), 0) = 0 \
         AND json_extract(body, '$.at') >= ?3 ORDER BY seq DESC LIMIT ?4",
        crate::schema::table(RowKind::BoardPost)
    )
}

/// The authors a channel's line names (`authors` newest post first): the
/// busiest (ties to the newest), then the newest other, each latest post
/// cut; a lone author's post is cut longer.
fn said_authors(authors: Vec<BoardAuthor>) -> Vec<BoardAuthor> {
    let Some(busiest) = authors.iter().enumerate().max_by(|(ai, a), (bi, b)| a.posts.cmp(&b.posts).then_with(|| bi.cmp(ai))).map(|(at, _)| at) else {
        return Vec::new();
    };
    let most = if authors.len() == 1 { BOARD_POST_CHARS } else { BOARD_AUTHOR_CHARS };
    let mut said: Vec<BoardAuthor> = Vec::with_capacity(BOARD_AUTHORS_MOST);
    let mut authors: Vec<Option<BoardAuthor>> = authors.into_iter().map(Some).collect();
    said.extend(authors[busiest].take());
    // The newest other: the first left, as they are newest first.
    said.extend(authors.into_iter().flatten().take(BOARD_AUTHORS_MOST - 1));
    for author in &mut said {
        author.latest = cut(&author.latest, most);
    }
    said
}

/// The threads in a role (`?`, a project's Hive) of a project (`?`), not
/// archived and linked to an outcome: what [`active_outcomes`] weighs as
/// coordinators. Read down the index on `role, state`, each live state
/// named, so neither the project's workers nor the check-ins it archived
/// (most of its threads) are read; the `+` keeps SQLite from reading every
/// thread of the project down an index of its own instead.
pub(crate) const LINKED_HIVES: &str = "role = ? AND state IN ('running', 'warm', 'asleep', 'queued', 'parked') AND +project = ? \
     AND IFNULL(json_array_length(body, '$.outcomes'), 0) > 0";

/// Whether [`LINKED_HIVES`] reads the threads in `state`: every state but
/// archived. Its match names each state, so one added fails to build here
/// until the query's list is looked at again.
const fn linked_state_counts(state: ThreadState) -> bool {
    match state {
        ThreadState::Running | ThreadState::Warm | ThreadState::Asleep | ThreadState::Queued | ThreadState::Parked => true,
        ThreadState::Archived => false,
    }
}
const _: () = assert!(linked_state_counts(ThreadState::Parked) && !linked_state_counts(ThreadState::Archived));

/// The project's open outcomes a check-in should see whole, not ready to
/// close (`ready_outcomes`' own test: nothing owed under it, and offered or
/// something settled): those more than one live thread coordinates, those
/// with no open item under them, and those one thread coordinates. A
/// coordinator is the outcome's keeper, or a top-level Hive thread of the
/// project linked to it that has been used (it has spoken, ended a turn,
/// runs one or has a message waiting): never a worker, a helper, a
/// member-started discussion (Hive's by default) unless it is the keeper,
/// nor a Hive seat linked and never used. Each is
/// live (not archived), never one the hub hid, and only those the
/// project's work and the caller see (`AskSight`). Open and later items
/// are counted only when seen (`BehindSight`): one not seen is never said,
/// nor an outcome told apart by it. Splits first, then untracked ones,
/// then coordinated ones; each by rank, then id.
fn active_outcomes(ctx: &Ctx, project: &Project, seen: &mut AskSight<'_>, behind_seen: &mut BehindSight<'_>) -> R<Vec<ActiveOutcome>> {
    let id = &project.id;
    let sql = format!(
        "SELECT id, json_extract(body, '$.offered'), json_extract(body, '$.title'), json_extract(body, '$.rank'), json_extract(body, '$.keeper') \
         FROM {} WHERE gone = 0 AND project = ?1 AND state = 'open'",
        crate::schema::table(RowKind::Outcome)
    );
    let mut open: Vec<(OutcomeId, bool, String, Rank, Option<ThreadId>)> = Vec::new();
    {
        let mut stmt = ctx.conn.prepare_cached(&sql)?;
        let mut rows = stmt.query([id.as_str()])?;
        while let Some(row) = rows.next()? {
            let text = |n: usize| -> R<Option<String>> { Ok(row.get_ref(n)?.as_str().ok().map(str::to_owned)) };
            let Some(Ok(outcome)) = text(0)?.map(|id| id.parse::<OutcomeId>()) else { continue };
            let Some(Ok(rank)) = text(3)?.map(|rank| Rank::parse(&rank)) else { continue };
            let offered = row.get_ref(1)?.as_i64().is_ok_and(|on| on != 0);
            let keeper = text(4)?.and_then(|k| k.parse::<ThreadId>().ok());
            open.push((outcome, offered, text(2)?.unwrap_or_default(), rank, keeper));
        }
    }
    if open.is_empty() {
        return Ok(Vec::new());
    }
    // A live, shown thread of the project the digest sees.
    let mut shown = |ctx: &Ctx, thread: &Thread| -> R<bool> {
        Ok(thread.project.as_ref() == Some(id) && thread.state != ThreadState::Archived && !thread.origin.is_hidden_hub() && seen.thread_seen(ctx, &thread.id)?)
    };
    let hive = may::project_role(ctx, id, ProjectRole::Hive)?;
    let mut coordinators: HashMap<OutcomeId, Vec<Coordinator>> = HashMap::new();
    if let Some(role) = &hive {
        for thread in ctx.list::<Thread>(LINKED_HIVES, &[Sql::Text(role.id.to_string()), Sql::Text(id.to_string())])? {
            // A top-level Hive thread that has been used: a seat linked and
            // never used coordinates nothing yet.
            let used = thread.last_at.is_some() || thread.last_turn.is_some() || thread.state == ThreadState::Running || !thread.queued.is_empty();
            // A member's discussion is Hive's too, but no coordinator unless
            // it keeps the outcome (added with the keeper below): an outcome
            // accepted from a discussion and handed to one thread is never
            // split between them.
            if matches!(thread.origin, ThreadOrigin::Member { .. }) || thread.parent.is_some() || !used || !crate::derive::is_hive(project, &thread, hive.as_ref()) {
                continue;
            }
            if !thread.outcomes.iter().any(|o| open.iter().any(|(id, ..)| id == o)) || !shown(ctx, &thread)? {
                continue;
            }
            for outcome in &thread.outcomes {
                coordinators.entry(outcome.clone()).or_default().push(Coordinator { thread: thread.id.clone(), title: cut(&thread.title, TITLE_CHARS), keeper: false, state: Some(thread.state) });
            }
        }
    }
    let mut out = Vec::new();
    for (outcome, offered, title, rank, keeper) in open {
        if !crate::derive::owed_under(ctx.conn, &outcome)? {
            let (closed, dropped, _) = seen_settled_under(ctx, &outcome, behind_seen)?;
            if offered || closed + dropped > 0 {
                // Ready to close: said with the outcomes ready, not here.
                continue;
            }
        }
        let mut by: Vec<Coordinator> = coordinators.remove(&outcome).unwrap_or_default();
        if let Some(keeper) = keeper {
            match by.iter_mut().find(|c| c.thread == keeper) {
                Some(found) => found.keeper = true,
                None => {
                    if let Some(thread) = ctx.get::<Thread>(keeper.as_str())? {
                        if shown(ctx, &thread)? {
                            let title = cut(&crate::reduce::assistant::title_for(ctx.conn, &Actor::Hub, &thread)?, TITLE_CHARS);
                            by.push(Coordinator { thread: keeper, title, keeper: true, state: Some(thread.state) });
                        }
                    }
                }
            }
        }
        // The keeper first, then by id.
        by.sort_by(|a, b| b.keeper.cmp(&a.keeper).then_with(|| a.thread.cmp(&b.thread)));
        by.dedup_by(|a, b| a.thread == b.thread);
        let mut counted = |state: ItemState| -> R<usize> {
            let mut n = 0;
            for (item, place) in crate::derive::item_places_under(ctx.conn, &outcome, state)? {
                if behind_seen.sees_placed(ctx, &item, &place)? {
                    n += 1;
                }
            }
            Ok(n)
        };
        let open_items = counted(ItemState::Open)?;
        if by.is_empty() && open_items > 0 {
            continue;
        }
        let later_items = counted(ItemState::Later)?;
        let coordinator_count = by.len();
        // A state is said only for a split: one coordinator reads, in words
        // and JSON, exactly as before.
        if coordinator_count < 2 {
            for c in &mut by {
                c.state = None;
            }
        }
        by.truncate(COORDINATORS_MOST);
        out.push(ActiveOutcome { id: outcome, title: cut(&title, TITLE_CHARS), rank, coordinators: by, coordinator_count, open_items, later_items });
    }
    out.sort_by(|a, b| a.order().cmp(&b.order()).then_with(|| a.rank.cmp(&b.rank)).then_with(|| a.id.cmp(&b.id)));
    Ok(out)
}

/// The connections the project's work may use (`Reaching::covers`, so
/// none across a sealed wall either way) that need attention: waiting on a
/// sign-in, broken, or failing; by state (sign-in, broken, failing), then
/// name. For a caller, only those that reach it too (`reaches`): another
/// project's Hive reading this one is never told of a connection only
/// this project reaches. None while every one is healthy or in test.
fn connections_needing_attention(ctx: &Ctx, project: &ProjectId, reaches: Option<&dyn Fn(&Reach) -> bool>) -> R<Vec<ConnectionAttention>> {
    // A workspace keeps few connections: read whole, as its other readers do.
    let found: Vec<Connection> = ctx.list::<Connection>("1", &[])?.into_iter().filter(|c| !matches!(c.state, ConnectionState::Ok | ConnectionState::Test)).collect();
    if found.is_empty() {
        return Ok(Vec::new());
    }
    let look = crate::registry::Look(ctx.conn);
    let work = Reaching::work(reach_ctx_of(Some(project), &look)?);
    let mut out = Vec::new();
    for connection in found {
        let state = match &connection.state {
            ConnectionState::SignIn => "needs sign-in".to_owned(),
            ConnectionState::Broken => "broken".to_owned(),
            ConnectionState::Failing { since } => format!("failing {}", span(ctx.now.saturating_sub(*since).max(0))),
            ConnectionState::Ok | ConnectionState::Test => continue,
        };
        if !work.covers(&connection.reach) || reaches.is_some_and(|reaches| !reaches(&connection.reach)) {
            continue;
        }
        let order = match connection.state {
            ConnectionState::SignIn => 0,
            ConnectionState::Broken => 1,
            _ => 2,
        };
        out.push((
            order,
            ConnectionAttention {
                id: connection.id,
                name: cut(&connection.name, TITLE_CHARS),
                state,
                reason: connection.last_reason.as_deref().map(|r| cut(r, CONNECTION_REASON_CHARS)).filter(|r| !r.is_empty()),
            },
        ));
    }
    out.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.name.cmp(&b.1.name)).then_with(|| a.1.id.cmp(&b.1.id)));
    Ok(out.into_iter().map(|(_, c)| c).collect())
}

// ------------------------------------------------------- horizon checks

/// Whether the project's next periodic check-in carries a Horizon check,
/// and what it counts from: [`HORIZON_ACTIVE_MS`] after the last one (else
/// the last check-in); a project never checked in with, [`HORIZON_QUIET_MS`]
/// after its last beat. None: not due.
pub(crate) fn horizon_due_since(project: &Project, now: Millis) -> Option<Millis> {
    match project.last_horizon_check_at.or(project.last_check_in_at) {
        Some(at) => (now.saturating_sub(at) >= HORIZON_ACTIVE_MS).then_some(at),
        None => project.hive_beat_at.filter(|at| now.saturating_sub(*at) >= HORIZON_QUIET_MS),
    }
}

/// What the digest says of a project's member discussions ([`member_discussions`]).
#[derive(Default)]
struct MemberDiscussions {
    /// Those it names, at most [`MEMBER_DISCUSSIONS_MOST`], as it says them:
    /// the settled first, then those still at work, marked.
    named: Vec<String>,
    /// The threads of `named`, in its order.
    ids: Vec<ThreadId>,
    /// How many there are, named or not.
    count: usize,
    /// Those the next check-in names again whatever this one has room to say
    /// ([`CheckInDigest::carried_after`]).
    at_work: Vec<ThreadId>,
}

/// What [`member_discussions`] reads: a project's (`?`) threads written
/// after a revision (`?`) that a member wrote in after a time (`?`), the
/// hub's hidden ones and its Wiki reviews (`?`, their `why`) aside. Read down
/// the threads' index on them (`schema::THREAD_PROJECT_REV`, its expression
/// written exactly so).
pub(crate) const MEMBER_WROTE_SINCE: &str = "ifnull(project, '') = ? AND rev > ? \
     AND COALESCE(json_extract(body, '$.last_member_at'), json_extract(body, '$.joined_at'), 0) > ? \
     AND NOT (json_extract(body, '$.origin.kind') = 'hub' AND (IFNULL(json_extract(body, '$.origin.hidden'), 0) = 1 \
     OR json_extract(body, '$.origin.why') = ?))";

/// The project's discussions a member wrote in after `since`, newest
/// first, at most [`MEMBER_DISCUSSIONS_MOST`] named, and how many there
/// are: when a member last wrote (`last_member_at`, which a member's turn
/// moves on as it ends, else `joined_at`). One whose member turn is still
/// running or waits to run is left out until that turn ends, then named at
/// the next check-in, so the check-in never acts on it beside its own Hive
/// turn and never loses it. The hub's hidden check-ins and Wiki reviews
/// aside, and only those the project's work sees (never across a sealed
/// wall) and the caller does. A worker's thread that settled cleanly opens
/// no check-in (`hub::discussion_activity_since`) but is named in one that
/// opens: what a member asked for there may be in no item. Rows are read
/// among those written since (`hub::written_floor`), filtered on their JSON
/// in SQL; one that does not read is passed over, never holding up the tick.
///
/// One with work of its own still under way (a lead waiting on its helpers,
/// `check_in_ops::thread_active_work`) is marked (`(at work: helpers
/// running)`), so a check-in leaves it until it settles, and named after
/// every settled one, so those a check-in is to leave never keep one it is
/// to read out of the names. Its work ending moves no `last_member_at`, so
/// those the last check-in named so (`carried`) are named again until one
/// has said them settled.
fn member_discussions(ctx: &Ctx, project: &ProjectId, since: Millis, carried: &[ThreadId], caller: Option<&dyn Fn(&ThreadId) -> bool>) -> R<MemberDiscussions> {
    let written = ctx.keys(
        RowKind::Thread,
        MEMBER_WROTE_SINCE,
        &[Sql::Text(project.to_string()), Sql::Integer(hub::written_floor(ctx, since)?), Sql::Integer(since), Sql::Text(WIKI_REVIEW_WHY.to_owned())],
    )?;
    let mut threads: Vec<Thread> = Vec::new();
    for id in &written {
        threads.extend(readable(ctx.get::<Thread>(id))?.flatten());
    }
    for id in carried {
        if !threads.iter().any(|t| &t.id == id) {
            threads.extend(readable(ctx.get::<Thread>(id.as_str()))?.flatten().filter(|t| t.project.as_ref() == Some(project)));
        }
    }
    if threads.is_empty() {
        return Ok(MemberDiscussions::default());
    }
    let wiki_last = ctx.get::<WikiReviewSchedule>(project.as_str())?.and_then(|s| s.last_thread);
    let work = crate::reduce::sight::Viewer::work(ctx, Some(project))?;
    let mut at_work: Vec<ThreadId> = Vec::new();
    let mut seen: Vec<Thread> = Vec::with_capacity(threads.len());
    for thread in threads {
        // A member's turn under way, or a member's message waiting: said
        // once it ends. A thread said to run with no turn runs nothing.
        let in_flight = (thread.state == ThreadState::Running && thread.turn.is_some() && hub::members_turn(&thread)) || thread.queued.iter().any(|m| matches!(m.by, Actor::Member { .. }));
        if hub::is_wiki_review(&thread, wiki_last.as_ref()) || caller.is_some_and(|sees| !sees(&thread.id)) || !work.sees_other(ctx, &thread)? {
            continue;
        }
        if in_flight {
            if carried.contains(&thread.id) {
                at_work.push(thread.id.clone());
            }
            continue;
        }
        seen.push(thread);
    }
    let at = |t: &Thread| t.last_member_at.or(t.joined_at).unwrap_or(0);
    seen.sort_by(|a, b| at(b).cmp(&at(a)).then_with(|| b.id.cmp(&a.id)));
    let count = seen.len();
    // Only the newest are weighed, and every one carried: never each of a
    // busy project's.
    let (mut settled, mut busy) = (Vec::new(), Vec::new());
    for (n, thread) in seen.iter().enumerate() {
        if n >= AT_WORK_MOST && !carried.contains(&thread.id) {
            continue;
        }
        // Said to run with no turn, it runs nothing.
        let ghost = thread.state == ThreadState::Running && thread.turn.is_none();
        let active = if ghost { None } else { crate::check_in_ops::thread_active_work(ctx, thread)? };
        match active {
            None => settled.push((thread, String::new())),
            Some(work) => {
                at_work.push(thread.id.clone());
                busy.push((thread, format!(" (at work: {})", work.mark())));
            }
        }
    }
    // One carried and settled that there is no room to name was never said
    // settled.
    at_work.extend(settled.iter().skip(MEMBER_DISCUSSIONS_MOST).map(|(thread, _)| &thread.id).filter(|id| carried.contains(id)).cloned());
    let (named, ids) = settled.iter().chain(&busy).take(MEMBER_DISCUSSIONS_MOST).map(|(thread, mark)| (format!("{}{mark}", named(&thread.title, thread.id.as_str())), thread.id.clone())).unzip();
    Ok(MemberDiscussions { named, ids, count, at_work })
}

impl CheckInDigest {
    /// The discussions the project keeps for its next check-in
    /// ([`Project::check_in_at_work`]) once this digest was told as `text`:
    /// those still at work, and those `text` had no room to name, cut to
    /// [`DIGEST_MOST_BYTES`]. What it says is read off the discussions' own
    /// line: another section may name the same thread. At most
    /// [`AT_WORK_MOST`], those already `carried` first, so newer ones never
    /// push out one no check-in has said settled.
    pub(crate) fn carried_after(&self, text: &str, carried: &[ThreadId]) -> Vec<ThreadId> {
        let said = entries_said(text, self.member_discussions.len(), |n| Line::of(MEMBER_DISCUSSIONS_LABEL, self.member_discussions[..n].to_vec(), self.member_discussions_count));
        let mut kept: Vec<ThreadId> = Vec::new();
        for id in self.discussions_at_work.iter().chain(self.discussion_ids.iter().skip(said)) {
            if !kept.contains(id) {
                kept.push(id.clone());
            }
        }
        kept.sort_by_key(|id| !carried.contains(id));
        kept.truncate(AT_WORK_MOST);
        kept
    }

    /// The asks to refresh `text`, this digest as told, names: those it had
    /// no room for were never put to Hive, so stay due.
    pub(crate) fn refreshed_in(&self, text: &str) -> Refreshed {
        let said = entries_said(text, self.asks_to_refresh.len(), |n| refresh_line(&self.asks_to_refresh[..n], self.asks_to_refresh_count));
        Refreshed { asks: self.asks_to_refresh[..said].iter().map(|ask| ask.ask.clone()).collect(), left: self.asks_to_refresh_count > said }
    }
}

/// How many of a line's `most` entries `text` says, `line` being it with its
/// first `n` left: [`fit_lines`] takes them off its end.
fn entries_said(text: &str, most: usize, line: impl Fn(usize) -> Line) -> usize {
    (1..=most)
        .rev()
        .find(|n| {
            let line = line(*n).render();
            text.lines().any(|told| told == line)
        })
        .unwrap_or(0)
}

/// What a check-in carrying a Horizon check is told, `elapsed` since the
/// last one.
pub(crate) fn horizon_line(elapsed: Millis) -> String {
    format!(
        "  {HORIZON_LABEL}: due ({} since last) — sweep open outcomes, rules, wiki, recent member discussions and Memory for overdue, due or unprepared obligations not yet tracked; file/dispatch work or ask, and capture recurring needs as commitments or routines.",
        span(elapsed)
    )
}

/// How the digest's Horizon check line starts.
pub const HORIZON_LABEL: &str = "Horizon check";

/// How the digest's member discussions line starts.
pub const MEMBER_DISCUSSIONS_LABEL: &str = "Member discussions since last check-in";

/// How the digest's recent board posts line starts.
pub const BOARD_ACTIVITY_LABEL: &str = "Recent board posts";

/// How the digest's active outcomes line starts.
pub const ACTIVE_OUTCOMES_LABEL: &str = "Active outcomes";

/// How many periodic check-ins a governed claim stayed stalled through,
/// against how many reclaim it (`stalled 1/2 check-ins`; with none set,
/// the count alone). Nothing while it stayed stalled through none.
fn stalled_through(s: &StalledClaim, digest: &CheckInDigest) -> String {
    match (s.idle_check_ins, digest.reclaim_after_check_ins) {
        (0, _) => String::new(),
        (n, 0) => format!(", stalled {n} check-in{}", if n == 1 { "" } else { "s" }),
        (n, of) => format!(", stalled {n}/{of} check-in{}", if of == 1 { "" } else { "s" }),
    }
}

/// Where a governed claim stands against its idle timer, while nothing
/// else (a nudge, a stalled check-in, a lapsed lease) says so: within it
/// (healthy), or past it. The nudge timer while nudges are on, else the
/// idle timer a claim is stalled past. Nothing for one interrupted with
/// messages waiting, which says that instead and is not healthy, nor for
/// one blocked on an ask or waiting on purpose, which says that instead.
fn against_timer(s: &StalledClaim, digest: &CheckInDigest) -> String {
    if waits_healthily(s) {
        return String::new();
    }
    if s.queued_count > 0 && s.interrupted_ms.is_some() {
        return String::new();
    }
    if s.lease_left_ms <= 0 || s.nudged || s.idle_check_ins > 0 || digest.nudge_after_ms <= 0 {
        return String::new();
    }
    let timer = span(digest.nudge_after_ms);
    match (s.idle_ms.is_some_and(|ms| ms < digest.nudge_after_ms), digest.nudges_off) {
        (true, false) => format!(", within {timer} timer (healthy)"),
        (true, true) => format!(", within {timer} idle timer (healthy)"),
        (false, false) => format!(", past {timer} nudge timer"),
        (false, true) => format!(", past {timer} idle timer"),
    }
}

/// The ask a claim's thread is blocked on ([`StalledClaim::blocked_by`]):
/// resuming or nudging it does nothing until that is answered. With none,
/// that it waits on purpose ([`StalledClaim::waiting`]), if it does.
fn blocked_on(s: &StalledClaim) -> String {
    match &s.blocked_by {
        Some(ask) => format!(", blocked on `{ask}`"),
        None if s.waiting => ", waiting".to_owned(),
        None => String::new(),
    }
}

/// Whether a claim is idle only for what it waits on: blocked on an ask or
/// waiting on purpose, its last turn not failed and its lease still running.
fn waits_healthily(s: &StalledClaim) -> bool {
    (s.blocked_by.is_some() || s.waiting) && !s.failed && s.lease_left_ms > 0
}

/// What the hub's sweep does to a governed claim next: `[hub reclaims
/// next]` once it stayed stalled through `reclaim_after_check_ins` or sat
/// idle `reclaim_idle_ms`, and only when the sweep may take it back
/// (`sweep_eligible`). Never a nudge due: the sweep nudges on its own,
/// and a check-in that read one would nudge it a second time.
fn claim_due(s: &StalledClaim, digest: &CheckInDigest) -> &'static str {
    if !s.sweep_eligible {
        return "";
    }
    let by_count = digest.reclaim_after_check_ins > 0 && s.idle_check_ins >= digest.reclaim_after_check_ins;
    let by_time = digest.reclaim_idle_ms > 0 && s.idle_ms.is_some_and(|ms| ms >= digest.reclaim_idle_ms);
    if by_count || by_time {
        " [hub reclaims next]"
    } else {
        ""
    }
}

/// How the digest's line of connections needing attention starts.
pub const CONNECTIONS_LABEL: &str = "Connections needing attention";

/// A board channel as the digest says it: its posts, then its one
/// author's latest words, or each named author's count and latest words
/// (the busiest first) and how many more posted.
fn board_entry(b: &BoardActivity) -> String {
    let posts = format!("`{}` {} post{}", b.path, b.posts, if b.posts == 1 { "" } else { "s" });
    match b.authors.as_slice() {
        [] => posts,
        [only] if b.more_authors == 0 => format!("{posts} (latest: \"{}\")", only.latest),
        authors => {
            let mut said: Vec<String> = authors.iter().map(|a| format!("{}x `{}`: \"{}\"", a.posts, a.by, a.latest)).collect();
            if b.more_authors > 0 {
                said.push(format!("+{} author{}", b.more_authors, if b.more_authors == 1 { "" } else { "s" }));
            }
            format!("{posts} ({})", said.join("; "))
        }
    }
}

/// An active outcome as the digest says it: its coordinators (the keeper
/// marked, at most [`COORDINATORS_MOST`], then how many more), then its
/// open and later items.
fn outcome_entry(o: &ActiveOutcome) -> String {
    let items = match (o.open_items, o.later_items) {
        (0, 0) => "0 open items".to_owned(),
        (open, 0) => format!("{open} open"),
        (open, later) => format!("{open} open, {later} later"),
    };
    let said = match o.coordinator_count.max(o.coordinators.len()) {
        0 => items,
        n => {
            let mut named_ones: Vec<String> = o.coordinators.iter().take(COORDINATORS_MOST).map(|c| {
                    let who = if c.title.is_empty() { format!("`{}`", c.thread) } else { named(&c.title, c.thread.as_str()) };
                    // One coordinator is said as before; a split says each
                    // one's state beside its keeper mark.
                    let state = if n == 1 { None } else { c.state.map(|s| s.as_str()) };
                    let tags: Vec<&str> = c.keeper.then_some("keeper").into_iter().chain(state).collect();
                    if tags.is_empty() { who } else { format!("{who} [{}]", tags.join(", ")) }
                }).collect();
            if n > COORDINATORS_MOST {
                named_ones.push(format!("+{} more", n - COORDINATORS_MOST));
            }
            let head = if n == 1 { "coordinator".to_owned() } else { format!("{n} coordinators [split]") };
            format!("{head}: {}; {items}", named_ones.join(", "))
        }
    };
    format!("{} ({said})", named(&o.title, o.id.as_str()))
}

/// What [`friction`] reads: what the digest read already, nothing more.
pub(crate) struct Friction<'a> {
    /// The project's scorecards, oldest first.
    pub cards: &'a [CheckInScorecard],
    /// Every ready item the digest sees, before its cap.
    pub ready: &'a [&'a ReadyItem],
    /// Of `ready`, the conflicts (each item's, in words naming no holder,
    /// never cut) that are paths or touches meeting on a broad path, as the
    /// hub judged them (`hub::ConflictReason::broad_touch_words`): what
    /// [`touch_fanout`] weighs, never re-judged from the words.
    pub broad_touch: &'a [&'a str],
    /// Of `ready`, those nothing holds back ([`ReadyItem::actionable`]).
    pub ready_actionable_count: usize,
    pub free_slots: u32,
    /// The stalled claims the project's check-in governs
    /// ([`stalled_governed`]): never one it does not, which runs to its
    /// lease whatever Hive does.
    pub stalled_governed: usize,
    /// The most check-ins a governed stalled claim stayed stalled through.
    pub stalled_longest: u32,
    pub board: &'a BoardDepth,
}

/// Of stalled claims, those the project's check-in governs (never one it
/// does not: `StalledClaim::ungoverned`) and should act on, and the most
/// check-ins one of them stayed stalled through. One is acted on when it
/// failed, was nudged, stayed stalled through a check-in, ran out its
/// lease, or sat idle `nudge_after_ms` or more (or since it was claimed):
/// a claim idle a while within its timer is healthy, no friction, and so is
/// one waiting on an ask or on purpose ([`waits_healthily`]), failed or
/// lapsed aside.
pub(crate) fn stalled_governed(stalled: &[StalledClaim], nudge_after_ms: Millis) -> (usize, u32) {
    let governed = stalled.iter().filter(|s| !s.ungoverned && actionable(s, nudge_after_ms));
    (governed.clone().count(), governed.map(|s| s.idle_check_ins).max().unwrap_or(0))
}

/// Whether a governed claim is past its healthy idle time
/// ([`stalled_governed`]).
fn actionable(s: &StalledClaim, nudge_after_ms: Millis) -> bool {
    if waits_healthily(s) {
        return false;
    }
    s.failed || s.nudged || s.idle_check_ins > 0 || s.lease_left_ms <= 0 || s.idle_ms.is_none_or(|ms| ms >= nudge_after_ms)
}

/// The systemic friction a check-in should look past single items for,
/// counted the same for the same record: free capacity idle across the
/// last check-ins while ready items wait on conflicts or holds, or many
/// slots free while well under the placeable ready items were placed;
/// check-ins failing, or reading much and placing nothing or little;
/// stalled claims piling up; a board queue building up beside free slots.
/// None when healthy.
pub(crate) fn friction(f: &Friction<'_>) -> Vec<String> {
    let mut out = Vec::new();
    let newest: Vec<&CheckInScorecard> = f.cards.iter().rev().take(FRICTION_CARDS).collect();
    // Idle capacity: the newest check-ins in a row left slots free and
    // placed nothing, while most ready items wait on a conflict or a hold.
    // A check-in counts only when it ended with ready items waiting: a
    // quiet one (nothing waiting) or one scored before that was counted
    // (`None`) breaks the run, so a backlog that just appeared never reads
    // as capacity idle for check-ins past.
    let idle = newest
        .iter()
        .take_while(|c| c.free_slots_after >= FRICTION_FREE_SLOTS && c.dispatches == 0 && c.ready_waiting_after.is_some_and(|w| w > 0))
        .count();
    let mut idle_said = false;
    if idle >= 2 && !f.ready.is_empty() {
        let mut reasons: Vec<(String, usize)> = Vec::new();
        for item in f.ready {
            let why = match (&item.conflict, &item.held) {
                (Some(conflict), _) => cut(conflict, FRICTION_LABEL_CHARS),
                (None, Some(_)) => "held in the ledger".to_owned(),
                (None, None) => continue,
            };
            match reasons.iter_mut().find(|(said, _)| *said == why) {
                Some((_, n)) => *n += 1,
                None => reasons.push((why, 1)),
            }
        }
        let waiting: usize = reasons.iter().map(|(_, n)| n).sum();
        if waiting >= 3 || waiting * 2 >= f.ready.len() {
            // The most common reason, the first named on a tie: said only
            // when it recurs, so one item's words never read as a pattern.
            let mut top: Option<&(String, usize)> = None;
            for reason in &reasons {
                if top.is_none_or(|(_, n)| reason.1 > *n) {
                    top = Some(reason);
                }
            }
            let free = newest.first().map_or(f.free_slots, |c| c.free_slots_after);
            let top = top.filter(|(_, n)| *n >= 2).map_or_else(String::new, |(why, _)| format!(", most: {why}"));
            out.push(format!("idle capacity {idle} check-ins running ({free} free, none placed) while {waiting}/{} ready wait{top}", f.ready.len()));
            idle_said = true;
        }
    }
    // Partial idle capacity: the newest check-ins in a row left many slots
    // free while placing well under what was placeable, each ending with
    // many placeable items still unplaced: a quiet one, one scored before
    // that was counted (`None`), or one that placed a third or more of
    // what it left breaks the run.
    if !idle_said && f.ready_actionable_count >= FRICTION_PARTIAL_ACTIONABLE {
        let partial = newest
            .iter()
            .take_while(|c| {
                let placed = (c.dispatches as usize).saturating_mul(3);
                c.free_slots_after >= FRICTION_PARTIAL_FREE_SLOTS
                    && c.ready_actionable_after.is_some_and(|a| (a as usize) >= FRICTION_PARTIAL_ACTIONABLE && placed < (a as usize))
                    && placed < f.ready_actionable_count
            })
            .count();
        if partial >= 2 {
            let free = newest.first().map_or(f.free_slots, |c| c.free_slots_after);
            out.push(format!("partial idle capacity {partial} check-ins running ({free} free, {} actionable ready)", f.ready_actionable_count));
        }
    }
    let failed = newest.iter().filter(|c| c.outcome == "failed" || c.outcome == "interrupted").count();
    if failed >= 2 {
        out.push(format!("{failed} of the last {} check-ins failed or were interrupted", newest.len()));
    }
    if newest.len() >= 2 {
        let churned = newest.iter().filter(|c| c.read_calls > FRICTION_READS && c.dispatches == 0).count();
        if churned >= 2 {
            out.push(format!("{churned} of the last {} check-ins read over {FRICTION_READS} times and placed nothing", newest.len()));
        } else {
            // Partial churn: the newest check-ins in a row read far more
            // than they placed, though they placed some.
            let partial = newest.iter().take_while(|c| c.read_calls > FRICTION_READS && c.read_calls >= c.dispatches.max(1).saturating_mul(FRICTION_READS_PER_DISPATCH)).count();
            if partial >= 2 {
                out.push(format!("{partial} consecutive check-ins read over {FRICTION_READS} times (>={FRICTION_READS_PER_DISPATCH}x dispatches)"));
            }
        }
    }
    if f.stalled_governed >= FRICTION_STALLED || f.stalled_longest >= FRICTION_STALLED_CHECK_INS {
        let mut said = format!("{} stalled claim{}", f.stalled_governed, if f.stalled_governed == 1 { "" } else { "s" });
        if f.stalled_longest > 0 {
            said.push_str(&format!(", longest {} check-in{}", f.stalled_longest, if f.stalled_longest == 1 { "" } else { "s" }));
        }
        out.push(said);
    }
    for (path, n) in &f.board.ready_threads {
        if *n >= FRICTION_BOARD_READY {
            out.push(format!("`{path}` {n} status=ready building up"));
        }
    }
    if f.board.open >= FRICTION_BOARD_OPEN && f.free_slots >= FRICTION_FREE_SLOTS {
        out.push(format!("{} open board tasks beside {} free slots", f.board.open, f.free_slots));
    }
    out.extend(touch_fanout(f.broad_touch));
    out
}

/// The `touches` conflicts on a broad path (`broad`, each ready item's
/// conflict the hub judged broad: one an item's `touches` would refuse
/// now, kept from before, or another item's `paths` or a thread's focus
/// path; an anchored touch judged by the touch itself) that each block
/// [`FRICTION_TOUCH_FANOUT`] or more ready items, whatever the check-ins
/// placed: at most [`FRICTION_TOUCH_FANOUT_MOST`], the most blocked first,
/// then by the conflict's words. A conflict on a specific file or a nested
/// leaf folder (anchored under a read grant or not) is real contention,
/// never friction, and is never in `broad`; one whose path was cut (no
/// closing backtick) is not weighed, as distinct paths could read alike.
fn touch_fanout(broad: &[&str]) -> Vec<String> {
    let whole = |conflict: &str| conflict.strip_prefix("touches `").and_then(|rest| rest.split_once('`')).is_some();
    let mut blocked: BTreeMap<&str, usize> = BTreeMap::new();
    for conflict in broad.iter().copied().filter(|c| whole(c)) {
        *blocked.entry(conflict).or_default() += 1;
    }
    let mut wide: Vec<(&str, usize)> = blocked.into_iter().filter(|(_, n)| *n >= FRICTION_TOUCH_FANOUT).collect();
    wide.sort_by(|(a, an), (b, bn)| bn.cmp(an).then_with(|| a.cmp(b)));
    wide.into_iter()
        .take(FRICTION_TOUCH_FANOUT_MOST)
        .map(|(why, n)| format!("{n} ready items blocked on {} — narrow to leaf files", cut(why, FRICTION_LABEL_CHARS)))
        .collect()
}

/// The lanes a project's policy limits, each with its claimed items now;
/// then, by name, each lane it does not limit with
/// [`UNLIMITED_LANE_BUSY`] or more claimed items (limit 0: unlimited),
/// counting only claimed items the project's work sees (`busy`, read once
/// by the caller for what is ready too) and, with `seen`, the digest's
/// caller too (a limited lane by `busy` itself, `hub::Busy::seen_by`).
pub(crate) fn lane_loads_of(ctx: &Ctx, project: &Project, busy: &hub::Busy, seen: Option<&mut BehindSight<'_>>) -> R<Vec<LaneLoad>> {
    debug_assert_eq!(busy.project, project.id, "a project's lanes counted from another's `Busy`");
    let limits = &project.check_in_policy.lane_limits;
    let mut out: Vec<LaneLoad> = limits.iter().map(|(lane, limit)| LaneLoad { lane: lane.clone(), used: busy.lane_counts.get(lane).copied().unwrap_or(0), limit: *limit }).collect();
    let mut unlimited: BTreeMap<String, u32> = BTreeMap::new();
    let mut seen = seen;
    for item in &busy.claimed {
        if item.lanes.iter().all(|lane| limits.contains_key(lane)) {
            continue;
        }
        if let Some(seen) = seen.as_deref_mut() {
            if !seen.sees(ctx, item)? {
                continue;
            }
        }
        for lane in item.lanes.iter().filter(|lane| !limits.contains_key(*lane)) {
            *unlimited.entry(lane.clone()).or_insert(0) += 1;
        }
    }
    out.extend(unlimited.into_iter().filter(|(_, used)| *used >= UNLIMITED_LANE_BUSY).map(|(lane, used)| LaneLoad { lane, used, limit: 0 }));
    Ok(out)
}

/// Lanes as a digest says them: `lane used/limit`, a full one marked
/// `FULL` and one past its limit `OVER LIMIT`; one the policy does not
/// limit (limit 0) `lane used/unlimited`.
pub(crate) fn lane_entries(lanes: &[LaneLoad]) -> Vec<String> {
    lanes
        .iter()
        .map(|l| match l.limit {
            0 => format!("{} {}/unlimited", l.lane, l.used),
            limit => format!(
                "{} {}/{limit}{}",
                l.lane,
                l.used,
                match l.used.cmp(&limit) {
                    std::cmp::Ordering::Greater => " OVER LIMIT",
                    std::cmp::Ordering::Equal => " FULL",
                    std::cmp::Ordering::Less => "",
                }
            ),
        })
        .collect()
}

/// One line of the digest: its label, its entries, and how many more
/// there are than it names.
pub(crate) struct Line {
    label: std::borrow::Cow<'static, str>,
    entries: Vec<String>,
    more: usize,
    /// Said after the entries, never cut.
    tail: Option<String>,
    /// The entries [`fit_lines`] keeps while another line can give one up.
    floor: usize,
    /// Its entries said shorter, one for each: what a digest held to few
    /// bytes says of them before it gives any up ([`give_up`]).
    compact: Option<Vec<String>>,
}

impl Line {
    pub(crate) fn of(label: impl Into<std::borrow::Cow<'static, str>>, entries: Vec<String>, total: usize) -> Line {
        let more = total.saturating_sub(entries.len());
        Line { label: label.into(), entries, more, tail: None, floor: 0, compact: None }
    }

    /// This line, its first `floor` entries given up only once no other
    /// line has one past its own floor to give.
    pub(crate) fn with_floor(mut self, floor: usize) -> Line {
        self.floor = floor;
        self
    }

    /// This line, its entries said as `compact` (one for each) before any
    /// is given up, where the digest is held to few bytes ([`give_up`]).
    fn with_compact(mut self, compact: Vec<String>) -> Line {
        debug_assert_eq!(compact.len(), self.entries.len());
        self.compact = Some(compact);
        self
    }

    /// Gives up its last entry, counted in its `+N more`.
    fn drop_last(&mut self) {
        if self.entries.pop().is_some() {
            self.more += 1;
        }
    }

    fn render(&self) -> String {
        let mut parts = self.entries.clone();
        if self.more > 0 {
            parts.push(format!("+{} more", self.more));
        }
        let mut text = format!("  {}: {}", self.label, if parts.is_empty() { "none".to_owned() } else { parts.join("; ") });
        if let Some(tail) = &self.tail {
            text.push_str(tail);
        }
        text
    }
}

/// The most characters of the live sandbox queue's line a digest says.
const QUEUE_LINE_CHARS: usize = 600;

/// The digest as a check-in is told it: one standing line, then one
/// indented line per section, at most [`DIGEST_MOST_BYTES`]. Past that, the
/// longest section gives up its last entry (counted in its `+N more`)
/// until it fits.
pub fn render(digest: &CheckInDigest) -> String {
    render_with(digest, None)
}

/// The digest as `project.check_in_state` gives it: [`render`] with the
/// live sandbox queue's line last, within the same [`DIGEST_MOST_BYTES`]
/// (the sections give up entries for it; the line is never cut past
/// [`QUEUE_LINE_CHARS`]).
pub fn with_queue_line(digest: &CheckInDigest, queue: &str) -> String {
    with_hub_lines(digest, &[queue])
}

/// [`render`] with the hub's own live lines last (the sandbox queue, the
/// project's token use), each cut past [`QUEUE_LINE_CHARS`], within the
/// same [`DIGEST_MOST_BYTES`]: the sections give up entries for them. An
/// empty line is left out; none, and it is [`render`].
pub fn with_hub_lines(digest: &CheckInDigest, lines: &[&str]) -> String {
    render_hub_lines(digest, lines, DIGEST_MOST_BYTES, false)
}

/// [`with_hub_lines`] in at most `most` bytes (never more than
/// [`DIGEST_MOST_BYTES`]): the sections give up their last entries (each
/// says its `+N more`) as they do to fit [`DIGEST_MOST_BYTES`], so a
/// smaller answer keeps every section's first entries rather than only
/// the first sections. What a thread's `project.check_in_state` says when
/// it is held to its page cap (Hill-Climb Wave 5C).
///
/// So small an answer never gives up the last entry of a section a Hive
/// acts on ([`PROTECTED_LAST`]: a claim to recover, an ask to refresh, a
/// ready item, a hold) while one that only informs it (its last check-ins,
/// its playbooks, the board's posts) still has an entry to give. Nor does
/// it cut the roles' room while one of [`BEFORE_ROLES`] has any, and then it
/// says each role's free slots alone before it leaves one out.
pub fn render_within(digest: &CheckInDigest, lines: &[&str], most: usize) -> String {
    render_hub_lines(digest, lines, most.min(DIGEST_MOST_BYTES), true)
}

fn render_hub_lines(digest: &CheckInDigest, lines: &[&str], most: usize, protect_last: bool) -> String {
    let said: Vec<String> = lines.iter().map(|line| line.trim()).filter(|line| !line.is_empty()).map(|line| format!("  {}", cut(line, QUEUE_LINE_CHARS))).collect();
    let last = (!said.is_empty()).then(|| said.join("\n"));
    render_lines(digest, last.as_deref(), most, protect_last)
}

/// A role's ready items as the Roles line says them: how many placeable
/// beside how many there are, said only while any is ready.
fn ready_of(r: &RoleRoom) -> String {
    match r.ready {
        0 => "0 ready".to_owned(),
        n => format!("{n} ready ({} actionable)", r.actionable),
    }
}

fn render_with(digest: &CheckInDigest, last: Option<&str>) -> String {
    render_lines(digest, last, DIGEST_MOST_BYTES, false)
}

/// The sections a Hive acts on, whose last entry [`render_within`] keeps
/// while any other section still has one to give: `+1 more` alone names
/// nothing to act on.
const PROTECTED_LAST: &[&str] = &[
    FAILED_CLAIMS_LABEL,
    STUCK_LABEL,
    NEEDS_RECOVERY_LABEL,
    STALLED_LABEL,
    JOB_HELD_LABEL,
    ASKS_FOR_HIVE_LABEL,
    ASKS_TO_REFRESH_LABEL,
    UNASKED_ON_MEMBER_LABEL,
    UNSCHEDULED_OUTSIDE_LABEL,
    DUE_LABEL,
    READY_LINE,
    FAILED_ROUTINES_LABEL,
    CONNECTIONS_LABEL,
    HELD_LABEL,
];

/// The digest's line of each role's room.
const ROLES_LABEL: &str = "Roles";
const BOARD_LABEL: &str = "Board";
const PLAYBOOKS_LABEL: &str = "Playbooks";
const EFFICIENCY_MARKS_LABEL: &str = "Efficiency marks";
const LAST_CHECK_INS_LABEL: &str = "Last check-ins, newest first";

/// The sections that only inform a Hive, each of whose entries
/// [`render_within`] gives up before it cuts the roles' room
/// ([`ROLES_LABEL`]): where there is room to place work is acted on. The
/// roles themselves come after every section of [`PROTECTED_LAST`].
const BEFORE_ROLES: &[&str] = &[PLAYBOOKS_LABEL, ACTIVE_OUTCOMES_LABEL, BOARD_ACTIVITY_LABEL, EFFICIENCY_MARKS_LABEL, LAST_CHECK_INS_LABEL, BOARD_LABEL];

/// A ready item as the digest's Ready line says it.
fn ready_entry(r: &ReadyItem) -> String {
    let mut text = format!("{} `{}` ({}", r.title, r.item, r.outcome_place.map_or_else(|| "no outcome".to_owned(), |n| format!("outcome #{n}")));
    text.push_str(&format!("; {}; {}", r.role.as_deref().unwrap_or("any role"), r.tag));
    if let Some(other) = &r.overlaps {
        text.push_str(&format!(" with `{other}`, `item_decide_overlap` decides it"));
    }
    if let Some(back) = &r.handed_back {
        text.push_str(&format!("; handed back by {back} ago"));
    }
    if r.behind > 0 {
        text.push_str(&format!("; {} behind", r.behind));
    }
    if !r.lanes.is_empty() {
        text.push_str(&format!("; lanes {}", r.lanes.join(",")));
    }
    if let Some(why) = &r.conflict {
        text.push_str(&format!("; waits: {why}"));
    }
    if let Some(why) = &r.worker_conflict {
        text.push_str(&format!("; a writer waits: {why}"));
    }
    text.push(')');
    // Why is said once, in the Held section.
    if r.held.is_some() {
        text.push_str(" [HELD]");
    }
    if let Some(why) = &r.hold_note {
        text.push_str(&format!(" [HOLD NOTE: {why}]"));
    }
    text
}

/// How many of the digest's ready items `markdown`, this digest rendered,
/// still names in its Ready line: the first so many, as a line gives up its
/// last entry first. An item another section or another item's words name is
/// not counted, nor one cut short.
pub fn ready_named(digest: &CheckInDigest, markdown: &str) -> usize {
    let label = format!("\n  {READY_LINE}: ");
    let Some(at) = markdown.find(&label) else { return 0 };
    let mut rest = &markdown[at + label.len()..];
    let mut named = 0;
    for item in &digest.ready {
        let Some(after) = rest.strip_prefix(ready_entry(item).as_str()) else { break };
        named += 1;
        let Some(next) = after.strip_prefix("; ") else { break };
        rest = next;
    }
    named
}

fn render_lines(digest: &CheckInDigest, last: Option<&str>, most: usize, protect_last: bool) -> String {
    let head = DIGEST_HEAD.to_owned();
    let mut lines: Vec<Line> = Vec::new();

    let roles: Vec<String> = digest
        .roles
        .iter()
        .map(|r| match (r.at_once, r.free) {
            (Some(limit), Some(free)) => format!("{} {}/{} ({free} free), {}", r.name, r.active, limit, ready_of(r)),
            _ => format!("{} {}/unlimited, {}", r.name, r.active, ready_of(r)),
        })
        .collect();
    // Held to few bytes, each role's free slots alone.
    let room: Vec<String> = digest
        .roles
        .iter()
        .map(|r| match (r.at_once, r.free) {
            (Some(_), Some(free)) => format!("{} {free} free", r.name),
            _ => format!("{} unlimited", r.name),
        })
        .collect();
    let total = roles.len();
    let mut line = Line::of(ROLES_LABEL, roles, total).with_compact(room);
    line.tail = Some(format!(". Free slots: {}", digest.free_slots));
    lines.push(line);

    let b = &digest.board;
    let mut board = vec![format!("tasks {} open, {} claimed, {} blocked", b.open, b.claimed, b.blocked), format!("{} live leases", b.leases)];
    board.extend(b.ready_threads.iter().map(|(path, n)| format!("`{path}` {n} status=ready")));
    let total = board.len();
    lines.push(Line::of(BOARD_LABEL, board, total));

    match &digest.delta {
        Some(d) => {
            let part = |what: &str, named: &[String], count: usize| -> String {
                let mut text = format!("{count} {what}");
                if !named.is_empty() {
                    let more = count.saturating_sub(named.len());
                    text.push_str(&format!(" ({}{})", named.join(", "), if more > 0 { format!(", +{more} more") } else { String::new() }));
                }
                text
            };
            let mut delta = Vec::new();
            // Its last check-in longer ago than the delta reads: said first,
            // so no count below reads as the whole time since.
            if d.capped_from_rev.is_some() {
                delta.push(format!("last {}h only (the last check-in was longer ago)", DELTA_LOOKBACK_MS / 3_600_000));
            }
            delta.extend([
                part("closed or dropped", &d.closed, d.closed_count),
                part("asks raised", &d.asks_raised, d.asks_raised_count),
                part("asks answered", &d.asks_answered, d.asks_answered_count),
                part("unblocked", &d.unblocked, d.unblocked_count),
            ]);
            for (n, one, many) in [
                (d.failed_turns, "failed turn", "failed turns"),
                (d.claims_lapsed, "claim lapsed", "claims lapsed"),
                (d.claims_reclaimed, "claim reclaimed", "claims reclaimed"),
                (d.items_stuck, "item said stuck", "items said stuck"),
            ] {
                if n > 0 {
                    delta.push(format!("{n} {}", if n == 1 { one } else { many }));
                }
            }
            delta.push(match d.free_slots_was {
                Some(was) => format!("free slots {} (was {was} as the last check-in ended)", digest.free_slots),
                None => format!("free slots {}", digest.free_slots),
            });
            let total = delta.len();
            lines.push(Line::of("Since the last check-in", delta, total));
        }
        None => lines.push(Line::of("Since the last check-in", vec!["first digest: no delta".to_owned()], 1)),
    }
    // Said only when there is some: a healthy digest is not a byte longer.
    if !digest.friction.is_empty() {
        lines.push(Line::of("Friction", digest.friction.clone(), digest.friction.len()));
    }
    // Said only when a member wrote somewhere since: 0 B otherwise.
    if digest.member_discussions_count > 0 {
        lines.push(Line::of(MEMBER_DISCUSSIONS_LABEL, digest.member_discussions.clone(), digest.member_discussions_count));
    }
    // Said only when someone posted on the board since: 0 B otherwise.
    if digest.board_activity_count > 0 {
        let posts = digest.board_activity.iter().map(board_entry).collect();
        lines.push(Line::of(BOARD_ACTIVITY_LABEL, posts, digest.board_activity_count));
    }
    // Said only when an outcome is split, untracked or coordinated: 0 B otherwise.
    if digest.active_outcomes_count > 0 {
        let outcomes = digest.active_outcomes.iter().map(outcome_entry).collect();
        lines.push(Line::of(ACTIVE_OUTCOMES_LABEL, outcomes, digest.active_outcomes_count));
    }

    if digest.failed_count > 0 {
        let failed = digest
            .stalled
            .iter()
            .filter(|s| s.failed)
            .map(|s| {
                format!(
                    "{} `{}` ({}, {}, lease {}{}) [FAILED {} ago{}]",
                    s.title,
                    s.item,
                    s.role.as_deref().unwrap_or("no role"),
                    s.thread.as_ref().map_or_else(|| "no thread".to_owned(), |t| format!("`{t}`")),
                    if s.lease_left_ms > 0 { format!("{} left", span(s.lease_left_ms)) } else { "lapsed".to_owned() },
                    blocked_on(s),
                    s.failed_ms.map_or_else(|| "?".to_owned(), span),
                    s.failure_reason.as_deref().map_or_else(String::new, |r| format!(": {r}"))
                )
            })
            .collect();
        lines.push(Line::of(FAILED_CLAIMS_LABEL, failed, digest.failed_count));
    }
    if digest.stuck_count > 0 {
        let stuck = digest
            .stuck
            .iter()
            .map(|s| format!("{} `{}` ({}, stuck {}): {}", s.title, s.item, s.role.as_deref().unwrap_or("any role"), span(s.age_ms), s.reason))
            .collect();
        lines.push(Line::of(STUCK_LABEL, stuck, digest.stuck_count));
    }
    if digest.needs_recovery_count > 0 {
        let recovery = digest
            .needs_recovery
            .iter()
            .map(|r| {
                // A last claimer still at it is said within the entry's
                // own parentheses: entries are joined with "; ".
                let active = r.active_claimer.as_deref().map(|active| format!("; {active}")).unwrap_or_default();
                format!(
                    "{} `{}` ({}; {}; {} {} ago{active})",
                    r.title,
                    r.item,
                    r.outcome_place.map_or_else(|| "no outcome".to_owned(), |n| format!("outcome #{n}")),
                    r.role.as_deref().unwrap_or("any role"),
                    r.how,
                    span(r.ended_ms)
                )
            })
            .collect();
        lines.push(Line::of(NEEDS_RECOVERY_LABEL, recovery, digest.needs_recovery_count));
    }
    if digest.stalled_count > digest.failed_count {
        let stalled = digest
            .stalled
            .iter()
            .filter(|s| !s.failed)
            .map(|s| {
                let lease = if s.lease_left_ms > 0 { format!("{} left", span(s.lease_left_ms)) } else { "lapsed".to_owned() };
                let Some(thread) = s.thread.as_ref().filter(|_| !s.ungoverned) else {
                    return format!("{} `{}` (not governed here; lease {lease})", s.title, s.item);
                };
                let (queued, interrupted) = match (s.queued_count, s.interrupted_ms) {
                    (0, _) => (String::new(), String::new()),
                    (n, None) => (format!(", {n} queued"), String::new()),
                    (n, Some(ms)) => {
                        let why = s.interrupted_reason.as_deref().map_or_else(String::new, |r| format!(": {r}"));
                        (String::new(), format!(" [{n} queued, interrupted {} ago{why}]", span(ms)))
                    }
                };
                let blocked = blocked_on(s);
                format!(
                    "{} `{}` ({}, `{}`, idle {}, lease {}{queued}{blocked}{}{}{}){interrupted}{}",
                    s.title,
                    s.item,
                    s.role.as_deref().unwrap_or("no role"),
                    thread,
                    s.idle_ms.map_or_else(|| "since claimed".to_owned(), span),
                    lease,
                    if s.nudged { ", nudged" } else { "" },
                    stalled_through(s, digest),
                    against_timer(s, digest),
                    claim_due(s, digest),
                )
            })
            .collect();
        lines.push(Line::of(STALLED_LABEL, stalled, digest.stalled_count - digest.failed_count));
    }
    // Said only when a job has held one that long: 0 B otherwise.
    if digest.job_held_count > 0 {
        let held = digest
            .job_held
            .iter()
            .map(|h| {
                let more = match h.more_jobs {
                    0 => String::new(),
                    1 => ", +1 more job".to_owned(),
                    n => format!(", +{n} more jobs"),
                };
                format!(
                    "{} `{}` ({}, `{}`, held {} by job `{}`, {}{more})",
                    h.title,
                    h.item,
                    h.role.as_deref().unwrap_or("no role"),
                    h.thread,
                    span(h.held_ms),
                    h.job,
                    if h.job_state == JobState::Queued { "queued" } else { "running" }
                )
            })
            .collect();
        lines.push(Line::of(JOB_HELD_LABEL, held, digest.job_held_count));
    }
    if digest.asks_for_hive_count > 0 {
        lines.push(Line::of(ASKS_FOR_HIVE_LABEL, ask_entries(&digest.asks_for_hive), digest.asks_for_hive_count));
    }
    if digest.member_asks_count > 0 {
        lines.push(Line::of("Asks for the owner", ask_entries(&digest.member_asks), digest.member_asks_count));
    }
    // Said only when one is due a refresh: 0 B otherwise.
    if digest.asks_to_refresh_count > 0 {
        lines.push(refresh_line(&digest.asks_to_refresh, digest.asks_to_refresh_count));
    }
    // Said only when there is one: a clean digest is not a byte longer.
    if digest.unasked_on_member_count > 0 {
        let items = digest.unasked_on_member.iter().map(|u| format!("{} `{}`", u.title, u.item)).collect();
        lines.push(Line::of(UNASKED_ON_MEMBER_LABEL, items, digest.unasked_on_member_count));
    }
    // Likewise: 0 B while every such item has something to wake it.
    if digest.unscheduled_outside_count > 0 {
        let items = digest.unscheduled_outside.iter().map(|u| format!("{} `{}`", u.title, u.item)).collect();
        lines.push(Line::of(UNSCHEDULED_OUTSIDE_LABEL, items, digest.unscheduled_outside_count));
    }
    if digest.due_count > 0 {
        lines.push(Line::of(DUE_LABEL, digest.due.clone(), digest.due_count));
    }
    if digest.stale_count > 0 {
        let stale = digest.stale.iter().map(|s| format!("{} `{}`{}", s.title, s.item, if s.has_outcome { "" } else { " (no outcome)" })).collect();
        if digest.stale_days == DEFAULT_STALE_ITEM_DAYS {
            lines.push(Line::of("Stale, untouched 30+ days", stale, digest.stale_count));
        } else {
            let mut line = Line::of("Stale, untouched past the project's stale age", stale, digest.stale_count);
            line.tail = Some(format!(" ({}+ days)", digest.stale_days));
            lines.push(line);
        }
    }
    let ready: Vec<String> = digest.ready.iter().map(ready_entry).collect();
    if !digest.lanes.is_empty() {
        let lanes: Vec<String> = lane_entries(&digest.lanes).into_iter().take(LANES_MOST).collect();
        lines.push(Line::of("Lanes", lanes, digest.lanes.len()));
    }
    // The placeable items come first: the first of them are kept while
    // any other line can give up an entry instead. A page of a filtered
    // read counts only what matches past it.
    let floor = digest.ready.iter().take_while(|r| r.actionable()).count().min(READY_FLOOR_MOST);
    // A filtered page says so, and how many of all the ready match: an
    // empty page is never read as nothing ready.
    let total = digest.ready_page.as_ref().map_or(digest.ready_count, |page| page.ready_total_matching.saturating_sub(page.ready_offset));
    let mut ready = Line::of(READY_LINE, ready, total).with_floor(floor);
    // How many of all the ready say a hold note, said only while any does:
    // they come after the placeable, so may be past what is named. In
    // parentheses, so it never reads as the end of a `[HOLD NOTE: …]`.
    let mut tail = String::new();
    if digest.ready_noted_count > 0 {
        tail.push_str(&format!(" (noted: {} of {} ready, after the placeable)", digest.ready_noted_count, digest.ready_count));
    }
    if let Some(page) = &digest.ready_page {
        tail.push_str(&format!(" [filtered: {} of {} ready match; from {}]", page.ready_total_matching, digest.ready_count, page.ready_offset));
    }
    ready.tail = (!tail.is_empty()).then_some(tail);
    lines.push(ready);
    if digest.failed_routines_count > 0 {
        let failed = digest
            .failed_routines
            .iter()
            .map(|r| {
                let mut text = format!("{} `{}` ({}", r.name, r.id, routine_state_words(r.state));
                if r.failures > 0 {
                    text.push_str(&format!(", {} failed in a row", r.failures));
                }
                if let Some(watch) = &r.watch_status {
                    text.push_str(&format!(", watcher {watch}"));
                }
                if let Some(at) = r.last_started {
                    text.push_str(&format!(", last ran {} ago", span(digest.at.saturating_sub(at))));
                }
                text.push(')');
                if let Some(error) = &r.last_error {
                    text.push_str(&format!(": {error}"));
                }
                text
            })
            .collect();
        lines.push(Line::of(FAILED_ROUTINES_LABEL, failed, digest.failed_routines_count));
    }
    // Said only when a connection the work uses is signed out, broken or
    // failing: 0 B otherwise.
    if digest.connections_count > 0 {
        let connections = digest
            .connections
            .iter()
            .map(|c| format!("{} `{}` ({}{})", c.name, c.id, c.state, c.reason.as_ref().map_or_else(String::new, |r| format!(": {r}"))))
            .collect();
        lines.push(Line::of(CONNECTIONS_LABEL, connections, digest.connections_count));
    }
    if digest.outcomes_ready_count > 0 {
        let ready = digest
            .outcomes_ready
            .iter()
            .map(|o| {
                let mut said = Vec::new();
                if o.offered {
                    said.push("offered".to_owned());
                }
                if o.closed_items > 0 {
                    said.push(format!("{} closed", o.closed_items));
                }
                if o.dropped_items > 0 {
                    said.push(format!("{} dropped", o.dropped_items));
                }
                if o.parts > 0 {
                    said.push(format!("+{} part{}", o.parts, if o.parts == 1 { "" } else { "s" }));
                }
                format!("{} `{}` ({})", o.title, o.id, said.join(", "))
            })
            .collect();
        lines.push(Line::of("Outcomes ready to close", ready, digest.outcomes_ready_count));
    }
    // Said only when the project keeps playbooks of its own: 0 B otherwise.
    if digest.playbooks_count > 0 {
        let playbooks = digest.playbooks.iter().map(playbook_entry).collect();
        lines.push(Line::of(PLAYBOOKS_LABEL, playbooks, digest.playbooks_count));
    }
    // Said whole or not at all, right after Playbooks: its label says no
    // `wiki_read` is needed, so it is never cut to `+N more`. Placed below
    // once the rest is known to leave room for it.
    let rules_line = digest.rules_page.as_ref().and_then(|rules| {
        let entries: Vec<String> = rules.body.lines().map(str::trim).filter(|line| !line.is_empty()).map(str::to_owned).collect();
        let total = entries.len();
        (total > 0).then(|| (lines.len(), Line::of(format!("Rules (wiki `{RULES_SLUG}` v{}, loaded here; no `wiki_read` needed)", rules.version), entries, total)))
    });

    let ledger = &digest.ledger;
    if !ledger.holds.is_empty() {
        let holds = ledger
            .holds
            .iter()
            .map(|h| {
                let left = match h.remaining_check_ins {
                    0 => "EXPIRED: place it, or hold it again with new words".to_owned(),
                    1 => "1 check-in left".to_owned(),
                    n => format!("{n} check-ins left"),
                };
                // The item whose close ends it, as it stands: closed (the
                // hold ends at the next check-in), dropped (it never will),
                // or still to come.
                let release = match &h.release_item {
                    None => String::new(),
                    Some(rel) => match digest.release_item_states.get(rel) {
                        Some(ItemState::Closed) => format!(" [RELEASED: `{rel}` closed]"),
                        Some(ItemState::Dropped) => format!(" [release item `{rel}` dropped]"),
                        _ => format!("; releases on `{rel}`"),
                    },
                };
                format!("`{}` because {}; until {} ({left}){release}", h.item, cut(&h.reason, WORDS_CHARS), cut(&h.recheck_condition, WORDS_CHARS))
            })
            .collect();
        lines.push(Line::of(HELD_LABEL, holds, ledger.holds.len()));
    }
    if !ledger.commitments.is_empty() {
        let said = ledger.commitments.iter().map(|c| cut(c, WORDS_CHARS)).collect();
        lines.push(Line::of("Commitments", said, ledger.commitments.len()));
    }
    if !ledger.pending_asks.is_empty() {
        let tracked = ledger
            .pending_asks
            .iter()
            .map(|p| if p.note.is_empty() { format!("`{}`", p.ask) } else { format!("`{}` {}", p.ask, cut(&p.note, WORDS_CHARS)) })
            .collect();
        lines.push(Line::of("Waiting on asks", tracked, ledger.pending_asks.len()));
    }
    if !ledger.efficiency_marks.is_empty() {
        // The active marks first, each with its time left and note; then the
        // newest [`DECLINED_MARKS_SHOWN`] declined ones by key alone (the
        // rest counted in `+N more`), so many never crowd an active one or
        // another section out. One expired since the last check-in opened
        // (pruned as the next opens or a ledger write carrying
        // `efficiency_marks` next lands) is not said: never `1h left` on a
        // mark already gone.
        let declined = |m: &&CheckInEfficiencyMark| m.status == CheckInEfficiencyStatus::Declined;
        let active = ledger.efficiency_marks.iter().filter(|m| !declined(m) && m.expires_at.is_none_or(|at| at > digest.at)).map(|m| {
            let mut text = format!("{} ({}", m.key, m.status.as_str());
            if let Some(at) = m.expires_at {
                text.push_str(&format!(", {} left", time_left(at.saturating_sub(digest.at))));
            }
            if !m.note.is_empty() {
                text.push_str(&format!(": {}", cut(&m.note, WORDS_CHARS)));
            }
            text.push(')');
            text
        });
        // Newest first, a tie the reverse of how they are kept: eviction
        // drops the first kept of a tie (`set_efficiency_marks`), so the
        // ones said are the last to go, as with distinct times.
        let mut refused: Vec<&CheckInEfficiencyMark> = ledger.efficiency_marks.iter().rev().filter(declined).collect();
        refused.sort_by_key(|m| std::cmp::Reverse(m.updated_at));
        let marks: Vec<String> = active.chain(refused.iter().take(DECLINED_MARKS_SHOWN).map(|m| format!("{} (declined)", m.key))).collect();
        let total = marks.len() + refused.len().saturating_sub(DECLINED_MARKS_SHOWN);
        if total > 0 {
            lines.push(Line::of(EFFICIENCY_MARKS_LABEL, marks, total));
        }
    }
    if !digest.scorecards.is_empty() {
        let cards = digest
            .scorecards
            .iter()
            .rev()
            .map(|c| {
                format!(
                    "{} ago | {} | {} calls ({} reads) | free {}->{} | placed {}, released {}, closed {}, asked {} | {}",
                    span(digest.at.saturating_sub(c.at).max(0)),
                    span(c.duration_ms as Millis),
                    c.tool_calls,
                    c.read_calls,
                    c.free_slots_before,
                    c.free_slots_after,
                    c.dispatches,
                    c.reclaims,
                    c.closes,
                    c.asks_raised,
                    c.outcome
                )
            })
            .collect();
        lines.push(Line::of(LAST_CHECK_INS_LABEL, cards, digest.scorecards.len()));
    }

    // A Horizon check is said last, never cut for the sections: 0 B on any
    // check-in that carries none.
    let horizon = digest.horizon_check.map(horizon_line);
    let last = match (horizon, last) {
        (Some(horizon), Some(last)) => Some(format!("{horizon}\n{last}")),
        (Some(horizon), None) => Some(horizon),
        (None, last) => last.map(str::to_owned),
    };
    // The rules line whole, only while every other section fits with it
    // uncut: a tight digest leaves it out (the check-in reads `rules`
    // with `wiki_read`), never crushing the others to make room.
    if let Some((at, rules)) = rules_line {
        // Fitting as it stands, nothing past it gives up an entry, so it
        // is said whole.
        if lines_size(&head, &lines, last.as_deref()) + 1 + rules.render().len() <= most {
            lines.insert(at, rules);
        }
    }
    fit_lines_keeping(&head, lines, last.as_deref(), most, if protect_last { PROTECTED_LAST } else { &[] })
}

/// Time left on an efficiency mark, in its one largest unit rounded up:
/// `23h`, `3d`; under a day in hours, so a mark never reads as gone early.
fn time_left(ms: Millis) -> String {
    const HOUR: Millis = 60 * 60 * 1000;
    let hours = (ms.max(0) + HOUR - 1) / HOUR;
    if hours >= 48 {
        format!("{}d", (hours + 23) / 24)
    } else {
        format!("{}h", hours.max(1))
    }
}

/// A routine's state, as the digest says it.
fn routine_state_words(state: RoutineState) -> &'static str {
    match state {
        RoutineState::Proposed => "proposed",
        RoutineState::On => "on",
        RoutineState::Off => "off",
        RoutineState::Test => "in test",
    }
}

/// The bytes `head`, then each line, then `last` come to, each on a line
/// of its own: what [`fit_lines`] holds to its most.
fn lines_size(head: &str, lines: &[Line], last: Option<&str>) -> usize {
    head.len() + last.map_or(0, |line| 1 + line.len()) + lines.iter().map(|l| 1 + l.render().len()).sum::<usize>()
}

/// `head`, then each line, then `last`, at most `most` bytes of UTF-8: past
/// that, the longest line with entries past its floor ([`Line::with_floor`])
/// gives up its last entry (counted in its `+N more`) until it fits; once
/// none has, the longest line with any; and whatever is left over a single
/// line's own words is cut on a character.
pub(crate) fn fit_lines(head: &str, lines: Vec<Line>, last: Option<&str>, most: usize) -> String {
    fit_lines_keeping(head, lines, last, most, &[])
}

/// [`fit_lines`], where a line labeled in `keep_last` gives up its last
/// entry only once no other line has one to give, and, when any is, the
/// roles' room is cut only as [`give_up`] says.
fn fit_lines_keeping(head: &str, mut lines: Vec<Line>, last: Option<&str>, most: usize, keep_last: &[&str]) -> String {
    let size = |lines: &[Line]| lines_size(head, lines, last);
    let kept = |l: &Line| l.entries.len() == 1 && keep_last.contains(&l.label.as_ref());
    while size(&lines) > most {
        let gives = lines.iter().any(|l| !l.entries.is_empty() && !kept(l));
        let open = |l: &Line| !l.entries.is_empty() && (!gives || !kept(l));
        let longest_of = |pick: &dyn Fn(&Line) -> bool| lines.iter().enumerate().filter(|(_, l)| pick(l)).max_by_key(|(_, l)| l.render().len()).map(|(at, _)| at);
        let Some(at) = longest_of(&|l: &Line| open(l) && l.entries.len() > l.floor).or_else(|| longest_of(&open)) else { break };
        if keep_last.is_empty() {
            lines[at].drop_last();
        } else {
            give_up(&mut lines, at);
        }
    }
    let mut text = head.to_owned();
    for line in &lines {
        text.push('\n');
        text.push_str(&line.render());
    }
    if let Some(line) = last {
        text.push('\n');
        text.push_str(line);
    }
    // Whatever is left over a single line's own words: cut on a character.
    if text.len() > most {
        let mut end = most;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
    }
    text
}

/// The line at `at` gives something up, in a digest held to few bytes: its
/// last entry, but for the roles' room ([`ROLES_LABEL`]). In its stead the
/// longest of [`BEFORE_ROLES`] with an entry left gives up its last; with
/// none, the roles are said shorter ([`Line::compact`]); then they too give
/// up their last.
fn give_up(lines: &mut [Line], at: usize) {
    if lines[at].label != ROLES_LABEL {
        return lines[at].drop_last();
    }
    let informs = lines.iter().enumerate().filter(|(_, l)| !l.entries.is_empty() && BEFORE_ROLES.contains(&l.label.as_ref())).max_by_key(|(_, l)| l.render().len()).map(|(at, _)| at);
    if let Some(informs) = informs {
        return lines[informs].drop_last();
    }
    match lines[at].compact.take() {
        Some(compact) => lines[at].entries = compact,
        None => lines[at].drop_last(),
    }
}

/// A length of time in its two largest units: `3d4h`, `5h12m`, `3m10s`, `40s`.
pub(crate) fn span(ms: Millis) -> String {
    let s = ms.max(0) / 1000;
    let (d, h, m, sec) = (s / 86_400, s / 3_600 % 24, s / 60 % 60, s % 60);
    match (d, h, m) {
        (0, 0, 0) => format!("{sec}s"),
        (0, 0, _) => format!("{m}m{sec:02}s"),
        (0, _, _) => format!("{h}h{m:02}m"),
        _ => format!("{d}d{h}h"),
    }
}

/// `text` on one line: every run of whitespace (a line break among them)
/// one space, so a name never starts a told line of its own.
pub(crate) fn flat(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `text` at most `most` characters, ellipsis included, on one line.
pub(crate) fn cut(text: &str, most: usize) -> String {
    let one = flat(text);
    if one.chars().count() <= most {
        return one;
    }
    let mut out: String = one.chars().take(most.saturating_sub(1)).collect();
    out.push('…');
    out
}

// ------------------------------------------------- a periodic check-in opens

/// A project's periodic check-in opens: the ledger is pruned (holds on
/// items no longer ready to place, expired holds, asks no longer open),
/// each remaining hold has one check-in fewer (2, then 1, then expired:
/// shown once more as such, then gone), and the project remembers this
/// revision and time for the next one's delta. When each ask was last
/// named to refresh is kept only while it waits on the member. Answers the
/// revision and time the last one opened at, and whether it carries a Horizon check
/// ([`horizon_due_since`]: stamped `last_horizon_check_at` then, as the
/// first periodic check-in seeds it).
pub(crate) fn open_periodic(ctx: &mut Ctx, project: &ProjectId) -> R<OpenedPeriodic> {
    open_periodic_with(ctx, project, true, true)
}

/// What a periodic check-in opened from ([`open_periodic`]).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct OpenedPeriodic {
    /// The revision the last one opened at: its delta's baseline.
    pub since: Option<Revision>,
    /// The time the last one opened at.
    pub since_at: Option<Millis>,
    /// A Horizon check is due, counted from this time.
    pub horizon_since: Option<Millis>,
}

/// [`open_periodic`], counting the holds down only with `count_down`: a
/// check-in that retries one whose turn failed (Hive never saw it) prunes
/// only holds that mean nothing now and asks no longer open, an expired
/// hold still shown once more. With `horizon` false (a retry that keeps
/// the Horizon check it failed with), none is worked out or stamped.
pub(crate) fn open_periodic_with(ctx: &mut Ctx, project: &ProjectId, count_down: bool, horizon: bool) -> R<OpenedPeriodic> {
    let row: Project = ctx.need(project.as_str())?;
    let (mut row, since, changed) = opened_row(ctx, row, count_down, horizon)?;
    if let Some(changed) = changed {
        let l = &row.check_in_ledger;
        let mut detail = json!({ "holds": l.holds.len(), "commitments": l.commitments.len(), "pending_asks": l.pending_asks.len(), "by": Actor::Hub });
        match changed {
            LedgerChange::Pruned => detail["pruned"] = json!(true),
            LedgerChange::CountedDown => detail["counted_down"] = json!(true),
        }
        ctx.emit(EventKind::ProjectCheckInLedgerSet, ctx::row_ref(&row), detail);
    }
    ctx.put(&mut row)?;
    Ok(since)
}

/// How a check-in opening changed the ledger, as its event says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LedgerChange {
    /// A hold, an ask no longer open or an expired mark was let go of.
    Pruned,
    /// Nothing went: its holds only counted one check-in down.
    CountedDown,
}

/// The project's row as [`open_periodic_with`] leaves it, what it opened
/// from, and how its ledger changed, if it did. Reads only: a check-in
/// prepared beside the writer (`hub::prepare_check_in`) tells what this row
/// says.
pub(crate) fn opened_row(ctx: &Ctx, mut row: Project, count_down: bool, horizon: bool) -> R<(Project, OpenedPeriodic, Option<LedgerChange>)> {
    let project = &row.id.clone();
    // Worked out before this check-in counts as the last one.
    let horizon_since = if horizon { horizon_due_since(&row, ctx.now) } else { None };
    if horizon && (row.last_horizon_check_at.is_none() || horizon_since.is_some()) {
        row.last_horizon_check_at = Some(ctx.now);
    }
    let since = OpenedPeriodic { since: row.last_check_in_rev, since_at: row.last_check_in_at, horizon_since };
    let before = row.check_in_ledger.clone();
    let mut holds = Vec::new();
    let mut work = None;
    let mut released = Vec::new();
    for mut hold in std::mem::take(&mut row.check_in_ledger.holds) {
        if (count_down && hold.remaining_check_ins == 0) || !still_held(ctx, project, &hold.item)? {
            continue;
        }
        // Its `release_item` closed where the close could not end it (held
        // from the work then): it ends now, its item shown again.
        if released_by_close(ctx, project, &hold, &mut work)? {
            released.push(hold.item.clone());
            continue;
        }
        if count_down {
            hold.remaining_check_ins -= 1;
        }
        holds.push(hold);
    }
    row.check_in_ledger.holds = holds;
    row.check_in_shown.retain(|shown| !released.contains(shown));
    let mut asks = Vec::new();
    for pending in std::mem::take(&mut row.check_in_ledger.pending_asks) {
        if ctx.get::<Ask>(pending.ask.as_str())?.is_some_and(|ask| ask.state == AskState::Open) {
            asks.push(pending);
        }
    }
    row.check_in_ledger.pending_asks = asks;
    // Each efficiency mark lasts its time, then goes, however many
    // check-ins pass (a retried one too); a declined one never expires.
    let now = ctx.now;
    row.check_in_ledger.efficiency_marks.retain(|mark| mark.expires_at.is_none_or(|at| at > now));
    // A retry names what the failed one was to, as well as what it kept:
    // the former first, as the failed one may have said them settled to
    // nobody, while what it found itself is found again.
    if let (false, Some(pending)) = (count_down, &row.periodic_pending) {
        let mut kept = pending.at_work.clone();
        kept.extend(row.check_in_at_work.iter().filter(|id| !pending.at_work.contains(id)).cloned());
        kept.truncate(AT_WORK_MOST);
        row.check_in_at_work = kept;
        // Nor were the asks it named to refresh refreshed: each stays due
        // until a check-in names it again, and holds back no wake.
        for ask in &pending.asks_to_refresh {
            row.check_in_ask_refreshed_at.remove(ask);
            row.check_in_ask_refresh_at = None;
        }
    }
    let mut refreshed = BTreeMap::new();
    for (id, at) in std::mem::take(&mut row.check_in_ask_refreshed_at) {
        if ctx.get::<Ask>(id.as_str())?.is_some_and(|ask| awaits_member(&ask, project)) {
            refreshed.insert(id, at);
        }
    }
    row.check_in_ask_refreshed_at = refreshed;
    row.last_check_in_rev = Some(ctx.rev);
    row.last_check_in_at = Some(ctx.now);
    // Pruned only when something went (a hold, an ask no longer open, an
    // expired mark): holds that only counted one check-in down are said so,
    // never as pruned.
    let l = &row.check_in_ledger;
    let went = l.holds.len() != before.holds.len() || l.pending_asks.len() != before.pending_asks.len() || l.efficiency_marks.len() != before.efficiency_marks.len();
    let changed = match (went, *l != before) {
        (true, _) => Some(LedgerChange::Pruned),
        (false, true) => Some(LedgerChange::CountedDown),
        (false, false) => None,
    };
    Ok((row, since, changed))
}

/// Whether a hold's `release_item` is closed and seen by the project's
/// work, as `hub::end_check_in_holds` ends one: a dropped one ends nothing,
/// and one held from the work is never read.
pub(crate) fn released_by_close(ctx: &Ctx, project: &ProjectId, hold: &CheckInHold, work: &mut Option<crate::reduce::sight::Viewer>) -> R<bool> {
    let Some(release) = &hold.release_item else { return Ok(false) };
    let Some(releasing) = ctx.get::<Item>(release.as_str())? else { return Ok(false) };
    Ok(releasing.state == ItemState::Closed && crate::hub::seen_by_project_work(ctx, project, &releasing, work)?)
}

/// Whether a hold on `item` still means anything: it is the project's,
/// open and nobody has claimed it.
fn still_held(ctx: &Ctx, project: &ProjectId, item: &ItemId) -> R<bool> {
    Ok(ctx.get::<Item>(item.as_str())?.is_some_and(|i| i.project.as_ref() == Some(project) && i.state == ItemState::Open && i.claim.is_none()))
}

// -------------------------------------------------------------- commands

/// The project a ledger or a check-in state is about: the one named, else
/// the calling thread's own.
///
/// A straddler (`setting::straddles`) leaving its own project implicit is
/// refused as `setting::guard` refuses it naming it: the project reads word
/// for word as one that is not there, ahead of every other check.
pub(crate) fn project_named(ctx: &Ctx, named: Option<&ProjectId>) -> R<Project> {
    let id = match (named, &ctx.actor) {
        (Some(id), _) => id.clone(),
        (None, Actor::Thread { thread }) => match ctx.get::<Thread>(thread.as_str())? {
            Some(row) => match &row.project {
                Some(project) if crate::reduce::reach::straddles_at(&row, ctx)? => {
                    return no(Rejected::NotFound { row: RowRef::new(RowKind::Project, project.as_str()) });
                }
                Some(project) => project.clone(),
                None => return invalid("name the project: this thread is in none"),
            },
            None => return invalid("name the project: this thread is in none"),
        },
        (None, _) => return invalid("name the project"),
    };
    ctx.need(id.as_str())
}

/// Trimmed words, refused empty; past `most` characters cut at a word
/// (ending in `…`), with what was cut said for the caller at `path`.
pub(crate) fn fitted(what: &str, path: impl FnOnce() -> String, text: &str, most: usize) -> R<(String, Option<LedgerAdjusted>)> {
    let text = text.trim();
    if text.is_empty() {
        return invalid(format!("{what} is empty: name it"));
    }
    Ok(match pill_proto::cut_at_word(text, most) {
        Some(cut) => {
            let adjusted = LedgerAdjusted { path: path(), was: text.chars().count(), now: cut.chars().count() };
            (cut, Some(adjusted))
        }
        None => (text.to_owned(), None),
    })
}

/// `project.set_check_in_ledger`: the member, or the project's own Hive.
///
/// Text over its bound is cut at a word, never refused (`adjusted`); a
/// hold on an item no longer open, or claimed, one in the same words as
/// it is held already, or one past [`CHECK_IN_HOLDS_MOST`] is left out
/// and the rest applied (`skipped`), its holds let go of first. A hold it
/// keeps that means nothing any more ([`still_held`]) goes, whatever the
/// call sets, so it takes no room (`pruned_holds`).
pub(crate) fn set_ledger(ctx: &mut Ctx, a: &ProjectSetCheckInLedger) -> R<Output> {
    let mut project = project_named(ctx, a.project.as_ref())?;
    // The Hive thread that keeps it, or none for the member.
    let caller: Option<Thread> = match ctx.actor.clone() {
        Actor::Member { .. } => None,
        Actor::Thread { thread } => {
            let by: Thread = ctx.need(thread.as_str())?;
            if !may::hive(ctx, &project, &by)? {
                return not_allowed("a project's check-in ledger is kept by the member or the project's own Hive");
            }
            Some(by)
        }
        _ => return not_allowed("a project's check-in ledger is kept by the member or the project's own Hive"),
    };
    // A call naming no field would change nothing: refused, after who may
    // keep the ledger is settled, so a stranger is told only that. `[]`
    // names a field (it clears it).
    if a.upsert_holds.is_none() && a.remove_holds.is_none() && a.commitments.is_none() && a.pending_asks.is_none() && a.efficiency_marks.is_none() {
        return invalid("name at least one ledger field to update: `upsert_holds`, `remove_holds`, `commitments`, `pending_asks`, or `efficiency_marks`");
    }
    // Let go of and held again in one call would renew a hold in the same
    // words: never both.
    if let Some(both) = a.remove_holds.iter().flatten().find(|item| a.upsert_holds.iter().flatten().any(|hold| &hold.item == *item)) {
        return invalid(format!("{both} is both in `remove_holds` and in `upsert_holds`: name it in one"));
    }
    // A Hive keeps only the holds it sees: those on an item it sees
    // (`Viewer::sees_item`) that its digest names too (`hold_seen`). One
    // the member placed on an item it is kept from (owed by one of the
    // assistant's conversations, or across a sealed wall) it can neither
    // name, let go of nor count. The member sees every hold.
    let viewer = match &caller {
        Some(by) => Some(crate::reduce::sight::Viewer::thread(ctx, by)?),
        None => None,
    };
    let mut work = viewer.as_ref().map(|_| BehindSight::new(&project.id, None));
    let mut ledger = project.check_in_ledger.clone();
    // Of those it sees, the ones on an item since parked, moved, claimed or
    // done: never one it is kept from, which it is neither told of nor
    // changes (the next check-in prunes it).
    let mut stale: HashSet<ItemId> = HashSet::new();
    for hold in &ledger.holds {
        let seen = match (&viewer, work.as_mut()) {
            (Some(viewer), Some(work)) => hold_seen(ctx, viewer, work, &hold.item)?,
            _ => true,
        };
        if seen && !still_held(ctx, &project.id, &hold.item)? {
            stale.insert(hold.item.clone());
        }
    }
    for item in a.remove_holds.iter().flatten() {
        // A hold on an item it does not see stays as the member left it:
        // the call goes on as for an item nobody holds, refusing nothing.
        if let (Some(viewer), Some(work)) = (&viewer, work.as_mut()) {
            if !hold_seen(ctx, viewer, work, item)? {
                continue;
            }
        }
        ledger.holds.retain(|hold| &hold.item != item);
    }
    // One the call let go of itself is not said again.
    let pruned_holds: Vec<ItemId> = ledger.holds.iter().filter(|hold| stale.contains(&hold.item)).map(|hold| hold.item.clone()).collect();
    ledger.holds.retain(|hold| !stale.contains(&hold.item));
    // Bounded by the holds the caller sees, never by those it is kept
    // from: a count of both would tell a Hive of those, so the stored
    // list may hold more than the most. A call that leaves no more holds
    // than there were is never cut short for the most, so neither the
    // member nor a Hive is stuck behind holds the other placed: a new
    // hold past the most is left out (`skipped`), never refused. The stale
    // ones, all of them seen, are no part of what there was.
    let before = match (&viewer, work.as_mut()) {
        (Some(viewer), Some(work)) => seen_holds(ctx, viewer, work, &project.check_in_ledger.holds)?,
        _ => project.check_in_ledger.holds.len(),
    }
    .saturating_sub(stale.len());
    let room = before.max(CHECK_IN_HOLDS_MOST);
    let mut held = match (&viewer, work.as_mut()) {
        (Some(viewer), Some(work)) => seen_holds(ctx, viewer, work, &ledger.holds)?,
        _ => ledger.holds.len(),
    };
    let mut adjusted = Vec::new();
    let mut skipped = Vec::new();
    let skip = |skipped: &mut Vec<LedgerSkipped>, item: &ItemId, why: &str| skipped.push(LedgerSkipped { item: item.clone(), why: why.to_owned() });
    for (at, input) in a.upsert_holds.iter().flatten().enumerate() {
        let (reason, cut_reason) = fitted("a hold's `reason`", || format!("upsert_holds[{at}].reason"), &input.reason, CHECK_IN_HOLD_WORDS_MOST)?;
        let (recheck, cut_recheck) = fitted("a hold's `recheck_condition`", || format!("upsert_holds[{at}].recheck_condition"), &input.recheck_condition, CHECK_IN_HOLD_WORDS_MOST)?;
        // An item it does not see is refused as a ghost is, word for word,
        // ahead of whether it is this project's, open and unclaimed, or
        // held already in the same words: none of those is told of it.
        if let (Some(viewer), Some(work)) = (&viewer, work.as_mut()) {
            if !hold_seen(ctx, viewer, work, &input.item)? {
                return no(Rejected::NotFound { row: RowRef::new(RowKind::Item, input.item.as_str()) });
            }
        }
        let Some(item) = ctx.get::<Item>(input.item.as_str())?.filter(|i| i.project.as_ref() == Some(&project.id)) else {
            return invalid(format!("{} is no item of this project", input.item));
        };
        // Nothing to hold: it moved on since the digest said it.
        if item.state != ItemState::Open {
            skip(&mut skipped, &item.id, "not_open");
            continue;
        }
        if item.claim.is_some() {
            skip(&mut skipped, &item.id, "claimed");
            continue;
        }
        // The item whose close ends the hold: seen as the held item is
        // (one it does not see is refused as a ghost, word for word), and
        // an owed item of this project other than the one held.
        if let Some(release) = &input.release_item {
            if let (Some(viewer), Some(work)) = (&viewer, work.as_mut()) {
                if !hold_seen(ctx, viewer, work, release)? {
                    return no(Rejected::NotFound { row: RowRef::new(RowKind::Item, release.as_str()) });
                }
            }
            let Some(releasing) = ctx.get::<Item>(release.as_str())? else {
                return no(Rejected::NotFound { row: RowRef::new(RowKind::Item, release.as_str()) });
            };
            if releasing.project.as_ref() != Some(&project.id) {
                return invalid(format!("{release} is no item of this project: a hold ends only on one of its own"));
            }
            if releasing.id == item.id {
                return invalid(format!("{release} is the item held: a hold ends on another item's close"));
            }
            if !releasing.state.owed() {
                return invalid(format!("{release} is {} already: it will not close to end the hold", releasing.state.as_str()));
            }
        }
        let full = held >= room;
        match ledger.holds.iter_mut().find(|hold| hold.item == item.id) {
            // The same words with a new `release_item`: that alone changes,
            // and the hold lasts no longer for it.
            Some(hold)
                if hold.reason == reason
                    && hold.recheck_condition == recheck
                    && input.release_item.as_ref().is_some_and(|release| hold.release_item.as_ref() != Some(release)) =>
            {
                hold.release_item = input.release_item.clone();
                hold.updated_at = ctx.now;
            }
            // A hold is renewed only in new words: the same again changes
            // nothing, and it runs out as it would have.
            Some(hold) if hold.reason == reason && hold.recheck_condition == recheck => {
                skip(&mut skipped, &item.id, "same_words");
                continue;
            }
            Some(hold) => {
                hold.reason = reason;
                hold.recheck_condition = recheck;
                hold.remaining_check_ins = CHECK_IN_HOLD_CHECK_INS;
                hold.updated_at = ctx.now;
                if input.release_item.is_some() {
                    hold.release_item = input.release_item.clone();
                }
            }
            None if full => {
                skip(&mut skipped, &item.id, &format!("at_most_{CHECK_IN_HOLDS_MOST}_holds"));
                continue;
            }
            None => {
                ledger.holds.push(CheckInHold {
                    item: item.id,
                    reason,
                    recheck_condition: recheck,
                    remaining_check_ins: CHECK_IN_HOLD_CHECK_INS,
                    updated_at: ctx.now,
                    release_item: input.release_item.clone(),
                });
                held += 1;
            }
        }
        adjusted.extend(cut_reason.into_iter().chain(cut_recheck));
    }
    if let Some(commitments) = &a.commitments {
        if commitments.len() > CHECK_IN_COMMITMENTS_MOST {
            return invalid(format!("at most {CHECK_IN_COMMITMENTS_MOST} commitments"));
        }
        let mut kept = Vec::with_capacity(commitments.len());
        for (at, commitment) in commitments.iter().enumerate() {
            let (text, cut) = fitted("a commitment", || format!("commitments[{at}]"), commitment, CHECK_IN_COMMITMENT_MOST)?;
            kept.push(text);
            adjusted.extend(cut);
        }
        ledger.commitments = kept;
    }
    if let Some(pending) = &a.pending_asks {
        if pending.len() > CHECK_IN_PENDING_ASKS_MOST {
            return invalid(format!("at most {CHECK_IN_PENDING_ASKS_MOST} asks tracked"));
        }
        // A Hive tracks only an ask it sees, as every ask named by its id
        // is seen (`setting::Viewer::ask_seen`): one raised in a
        // conversation the assistant holds from it (the owner's assistant,
        // a helper of it, a contact's), merged from one, or on an item it
        // does not see is refused as a ghost is, word for word, ahead of
        // whether it is this project's (#9052 L2). The member sees every
        // ask; one not there is no ask for him either. One its digest
        // leaves out (`AskSight`: a draft merged from a thread that is gone,
        // say) is refused the same way, so what a Hive may name and what
        // its digest names always agree. Bounded by what the caller names,
        // never by what it is kept from: a count of both would tell it of
        // those.
        let mut sight = viewer.as_ref().map(|_| AskSight::new(&project.id, None));
        let mut tracked = Vec::new();
        for (at, input) in pending.iter().enumerate() {
            match (&viewer, sight.as_mut()) {
                (Some(viewer), Some(sight)) => {
                    viewer.ask_seen(ctx, &input.ask)?;
                    let digested = match ctx.get::<Ask>(input.ask.as_str())? {
                        Some(ask) => sight.sees(ctx, &ask)?,
                        None => false,
                    };
                    if !digested {
                        return no(Rejected::NotFound { row: RowRef::new(RowKind::Ask, input.ask.as_str()) });
                    }
                }
                _ => {
                    ctx.need::<Ask>(input.ask.as_str())?;
                }
            }
            let ours = ctx.get::<Ask>(input.ask.as_str())?.is_some_and(|ask| ask.project.as_ref() == Some(&project.id));
            if !ours {
                return invalid(format!("{} is no ask of this project", input.ask));
            }
            if tracked.iter().any(|t: &CheckInPendingAsk| t.ask == input.ask) {
                continue;
            }
            let note = input.note.trim();
            let note = match pill_proto::cut_at_word(note, CHECK_IN_ASK_NOTE_MOST) {
                Some(cut) => {
                    adjusted.push(LedgerAdjusted { path: format!("pending_asks[{at}].note"), was: note.chars().count(), now: cut.chars().count() });
                    cut
                }
                None => note.to_owned(),
            };
            let recorded_at = ledger.pending_asks.iter().find(|p| p.ask == input.ask).map_or(ctx.now, |p| p.recorded_at);
            tracked.push(CheckInPendingAsk { ask: input.ask.clone(), note, recorded_at });
        }
        // A Hive replaces only what it sees: an ask the member tracks that
        // it is kept from (refused it when named, or left out of its
        // digest) stays as the member left it, its note and time too. The
        // member replaces the whole list.
        if let (Some(viewer), Some(sight)) = (&viewer, sight.as_mut()) {
            for existing in &ledger.pending_asks {
                if tracked.iter().any(|t| t.ask == existing.ask) {
                    continue;
                }
                let Some(ask) = ctx.get::<Ask>(existing.ask.as_str())? else { continue };
                if !viewer.sees_ask(ctx, &ask)? || !sight.sees(ctx, &ask)? {
                    tracked.push(existing.clone());
                }
            }
        }
        ledger.pending_asks = tracked;
    }
    if let Some(marks) = &a.efficiency_marks {
        adjusted.extend(set_efficiency_marks(ctx, &mut ledger, marks, caller.is_none())?);
    }
    ledger.updated_at = Some(ctx.now);
    project.check_in_ledger = ledger;
    crate::check_in_ops::forget_left_held(&mut project);
    ctx.put(&mut project)?;
    let l = &project.check_in_ledger;
    ctx.emit(
        EventKind::ProjectCheckInLedgerSet,
        ctx::row_ref(&project),
        json!({ "holds": l.holds.len(), "commitments": l.commitments.len(), "pending_asks": l.pending_asks.len(), "by": ctx.actor }),
    );
    if adjusted.is_empty() && skipped.is_empty() && pruned_holds.is_empty() {
        return Ok(Output::Done);
    }
    Ok(Output::LedgerSet { adjusted, skipped, pruned_holds })
}

/// An efficiency mark's key: `[a-z0-9._/-]`, 1 to
/// [`CHECK_IN_EFFICIENCY_KEY_MOST`] characters.
fn mark_key(key: &str) -> R<String> {
    let key = key.trim();
    let fits = (1..=CHECK_IN_EFFICIENCY_KEY_MOST).contains(&key.chars().count());
    if !fits || !key.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '/' | '-')) {
        return invalid(format!("an efficiency mark's `key` is 1 to {CHECK_IN_EFFICIENCY_KEY_MOST} of `[a-z0-9._/-]`"));
    }
    Ok(key.to_owned())
}

/// `efficiency_marks` of `project.set_check_in_ledger`: each upserted by
/// its key, lasting as its status does from now (the same status and note
/// sent again change nothing, its time left included); `[]` clears them. An
/// idea the owner declined stays declined for a Hive: it may neither reopen
/// it (investigating, proposed or applied) nor clear it, so a fresh check-in
/// never raises it again. The member may do either. Active marks are
/// bounded apart from declined ones, so declined ideas never keep a Hive
/// from marking a new one: past [`CHECK_IN_DECLINED_MARKS_MOST`], the one
/// declined longest ago goes. Answers the notes cut to fit.
fn set_efficiency_marks(ctx: &Ctx, ledger: &mut CheckInLedger, marks: &[CheckInEfficiencyMarkInput], member: bool) -> R<Vec<LedgerAdjusted>> {
    // Expired marks go first, as the next periodic check-in would prune
    // them: one the digest no longer says never counts against the cap.
    ledger.efficiency_marks.retain(|mark| mark.expires_at.is_none_or(|at| at > ctx.now));
    let is_active = |mark: &CheckInEfficiencyMark| mark.status != CheckInEfficiencyStatus::Declined;
    let active_before = ledger.efficiency_marks.iter().filter(|m| is_active(m)).count();
    if marks.is_empty() {
        ledger.efficiency_marks.retain(|mark| !member && !is_active(mark));
        return Ok(Vec::new());
    }
    let mut adjusted = Vec::new();
    for (at, input) in marks.iter().enumerate() {
        let key = mark_key(&input.key)?;
        // A mark needs no note: an empty one is kept as none, never refused.
        let (note, cut) = match input.note.trim() {
            "" => (String::new(), None),
            note => fitted("an efficiency mark's `note`", || format!("efficiency_marks[{at}].note"), note, CHECK_IN_EFFICIENCY_NOTE_MOST)?,
        };
        adjusted.extend(cut);
        let mark = CheckInEfficiencyMark {
            key,
            status: input.status,
            note,
            expires_at: input.status.lasts_ms().map(|lasts| ctx.now.saturating_add(lasts)),
            updated_at: ctx.now,
        };
        match ledger.efficiency_marks.iter_mut().find(|m| m.key == mark.key) {
            Some(was) if was.status == CheckInEfficiencyStatus::Declined && mark.status != CheckInEfficiencyStatus::Declined && !member => {
                return conflict(format!("`{}` was declined: only the member reopens it", mark.key));
            }
            // Sent again unchanged while it lasts: it lasts no longer for it.
            // Once expired, it was pruned above and is set afresh.
            Some(was) if was.status == mark.status && was.note == mark.note => {}
            Some(was) => *was = mark,
            None => ledger.efficiency_marks.push(mark),
        }
    }
    let active_after = ledger.efficiency_marks.iter().filter(|m| is_active(m)).count();
    if active_after > CHECK_IN_EFFICIENCY_MARKS_MOST && active_after > active_before {
        return invalid(format!("at most {CHECK_IN_EFFICIENCY_MARKS_MOST} active efficiency marks: let some expire, or clear them (`[]` keeps declined ones) and mark again those still open"));
    }
    // The declined ideas past their most: the one declined longest ago goes
    // (the first kept, on a tie).
    while ledger.efficiency_marks.iter().filter(|m| !is_active(m)).count() > CHECK_IN_DECLINED_MARKS_MOST {
        let oldest = ledger
            .efficiency_marks
            .iter()
            .enumerate()
            .filter(|(_, m)| !is_active(m))
            .min_by_key(|(at, m)| (m.updated_at, *at))
            .map(|(at, _)| at);
        match oldest {
            Some(at) => {
                ledger.efficiency_marks.remove(at);
            }
            None => break,
        }
    }
    Ok(adjusted)
}

/// Whether a Hive (`viewer`) sees a hold on the item of this id: the item
/// is there, it sees it (`Viewer::sees_item`), and its project's digest
/// names a hold on it (`work`, read for no caller, as [`digest`] keeps
/// `ledger.holds`). So what a Hive may name, let go of or count and what
/// its digest tells always agree, here and in `item.batch`'s `hold`
/// (`check_in_ops`).
pub(crate) fn hold_seen(ctx: &Ctx, viewer: &crate::reduce::sight::Viewer, work: &mut BehindSight<'_>, item: &ItemId) -> R<bool> {
    let Some(item) = ctx.get::<Item>(item.as_str())? else { return Ok(false) };
    Ok(viewer.sees_item(ctx, &item)? && work.sees(ctx, &item)?)
}

/// How many of `holds` a Hive sees ([`hold_seen`]).
pub(crate) fn seen_holds(ctx: &Ctx, viewer: &crate::reduce::sight::Viewer, work: &mut BehindSight<'_>, holds: &[CheckInHold]) -> R<usize> {
    let mut seen = 0;
    for hold in holds {
        if hold_seen(ctx, viewer, work, &hold.item)? {
            seen += 1;
        }
    }
    Ok(seen)
}

/// What a check-in turn did, counted from its thread's events.
#[derive(Debug, Default, PartialEq)]
struct Done {
    dispatches: u32,
    reclaims: u32,
    closes: u32,
    asks_raised: u32,
    asks_answered: u32,
}

/// Whether a holder is one of the project's roles the hub starts handed
/// work in, as [`hub::dispatch_role`] has it: it takes handed work, is not
/// the Hive, and its own `auto_dispatch` is on. An item held for it with
/// its own `auto_dispatch` on is placed; one held for a role the hub never
/// starts (`auto_dispatch` off on the role) waits for a hand, placed
/// nowhere.
fn placed_with(ctx: &Ctx, project: &ProjectId, holder: &serde_json::Value, roles: &mut HashMap<String, bool>) -> R<bool> {
    let Ok(Holder::Agent { role: Some(role) }) = serde_json::from_value::<Holder>(holder.clone()) else { return Ok(false) };
    if let Some(known) = roles.get(role.as_str()) {
        return Ok(*known);
    }
    let worker = ctx.get::<Role>(role.as_str())?.is_some_and(|r| {
        matches!(&r.scope, Scope::Project { project: of } if of == project) && r.project_role != Some(ProjectRole::Hive) && r.takes_handovers() && r.auto_dispatch
    });
    roles.insert(role.to_string(), worker);
    Ok(worker)
}

/// What [`done_by`] holds the events after its revision to (`?2` the
/// thread), read with [`crate::store::read_events_since_where`].
pub(crate) const DONE_BY_WHERE: &str = "json_extract(actor, '$.thread') = ?2";

/// What `thread` did after `start_rev`, up to `end_rev` (its turn's end,
/// when known: what it did in a later turn is that turn's), by the
/// record's events:
/// - placed (each item once): an item it claimed for a worker it started
///   (never one it claimed for itself), one it filed or held for a worker
///   role the hub may start with the item's own `auto_dispatch` on as it
///   stands once handed on ([`placed_with`]); never one held back to Hive,
///   the member, a time or nobody;
/// - released: a claim it let go of, or another thread's claim its hold
///   cleared;
/// - closed: an item closed or dropped;
/// - asked: an ask raised;
/// - answered: an ask answered (kept by no scorecard: it says only that the
///   turn did something).
fn done_by(ctx: &Ctx, project: &ProjectId, thread: &ThreadId, start_rev: u64, end_rev: Option<u64>) -> R<Done> {
    let mut events = crate::store::read_events_since_where(ctx.conn, Revision(start_rev), DONE_BY_WHERE, &[Sql::Text(thread.to_string())])?;
    if let Some(end) = end_rev {
        events.retain(|event| event.rev.0 <= end);
    }
    let mut roles = HashMap::new();
    // Each item placed once, however many of its events say so (filed for
    // a role, then claimed for the worker the thread started).
    let mut placed: std::collections::HashSet<&str> = std::collections::HashSet::new();
    let mut done = Done::default();
    for event in &events {
        let d = &event.detail;
        match event.kind {
            // Claimed for a worker it started, or started by its
            // `item.batch` (the dispatch is the thread's own).
            // A claim it took for itself (`item.claim` by the check-in)
            // starts no worker: it is its own work, never a dispatch.
            EventKind::ItemClaimed | EventKind::ItemDispatched => {
                if d["thread"].as_str() != Some(thread.as_str()) {
                    placed.insert(&event.row.id);
                }
            }
            EventKind::ItemFiled => {
                if d["auto_dispatch"] == true && placed_with(ctx, project, &d["holder"], &mut roles)? {
                    placed.insert(&event.row.id);
                }
            }
            EventKind::ItemHeld => {
                if d["auto_dispatch"] == true && placed_with(ctx, project, &d["to"], &mut roles)? {
                    placed.insert(&event.row.id);
                }
                if d["cleared"]["thread"].as_str().is_some_and(|by| by != thread.as_str()) {
                    done.reclaims += 1;
                }
            }
            EventKind::ItemReleased | EventKind::ItemClaimReclaimed => done.reclaims += 1,
            EventKind::ItemClosed | EventKind::ItemDropped => done.closes += 1,
            EventKind::AskRaised => done.asks_raised += 1,
            EventKind::AskAnswered => done.asks_answered += 1,
            _ => {}
        }
    }
    done.dispatches = u32::try_from(placed.len()).unwrap_or(u32::MAX);
    Ok(done)
}

/// The ready unclaimed items a check-in left behind as it ended, weighed as
/// the digest weighs them ([`Weighed`], over its own ledger,
/// [`seen_ledger`]), since its [`friction`] reads both: those that wait
/// ([`Weighed::waits`]) and those placeable ([`Weighed::placeable`]). One
/// only an undecided overlap or its note holds back is neither.
/// Only items the project's work sees
/// ([`BehindSight`]) are counted, so nothing behind a sealed compartment's
/// wall or in an assistant's conversation held from work moves a count.
fn ready_after(ctx: &Ctx, project: &Project) -> R<(u32, u32)> {
    let busy = hub::Busy::of(ctx, &project.id)?;
    let mut behind_seen = BehindSight::new(&project.id, None);
    let (ledger, _) = seen_ledger(ctx, project, &mut AskSight::new(&project.id, None), &mut behind_seen)?;
    let mut notes = Notes::new(project);
    let (mut waiting, mut actionable) = (0usize, 0usize);
    for item in hub::ready_now_with_busy(ctx, &project.id, Some(&busy))? {
        if !behind_seen.sees(ctx, &item)? {
            continue;
        }
        let weighed = Weighed::of(ctx, &item, &ledger, &busy, &mut behind_seen, &mut notes)?;
        if weighed.waits() {
            waiting += 1;
        } else if weighed.placeable() {
            actionable += 1;
        }
    }
    Ok((u32::try_from(waiting).unwrap_or(u32::MAX), u32::try_from(actionable).unwrap_or(u32::MAX)))
}

/// `hub.check_in_scored`: a project's check-in turn ended. What its thread
/// did after `start_rev` is counted from the record's events ([`done_by`]),
/// its free slots after and the ready items it left waiting
/// (`ready_waiting_after`) and placeable (`ready_actionable_after`:
/// [`ready_after`]) are read now, and the scorecard is kept, the last
/// [`CHECK_IN_SCORECARDS_KEPT`].
pub(crate) fn scored(ctx: &mut Ctx, a: &CheckInScored) -> R<Output> {
    if !["completed", "failed", "interrupted"].contains(&a.outcome.as_str()) {
        return invalid(format!("`{}` is no way a turn ends", a.outcome));
    }
    let Some(mut project) = ctx.get::<Project>(a.project.as_str())? else {
        return Ok(Output::Skipped { reason: "the project is gone".into() });
    };
    // The project's own check-in: hidden as it began, or shown since its
    // turn set a lasting watch or schedule (`show_lasting_worker` keeps it
    // the hub's, with no scope), never an item's or an outcome's worker.
    let is_its_check_in = ctx.get::<Thread>(a.thread.as_str())?.is_some_and(|t| {
        t.project.as_ref() == Some(&project.id) && matches!(&t.origin, ThreadOrigin::Hub { why, .. } if why == hub::CHECK_IN) && matches!(t.origin.hub_scope(), None | Some(ReactionScope::Project { .. }))
    });
    if !is_its_check_in {
        return Ok(Output::Skipped { reason: "not the project's check-in".into() });
    }
    let done = done_by(ctx, &project.id, &a.thread, a.start_rev, a.end_rev)?;
    let (ready_waiting_after, ready_actionable_after) = ready_after(ctx, &project)?;
    let card = CheckInScorecard {
        thread: a.thread.clone(),
        at: ctx.now,
        duration_ms: ctx.now.saturating_sub(a.started_at).max(0) as u64,
        tool_calls: a.tool_calls,
        read_calls: a.read_calls.min(a.tool_calls),
        free_slots_before: a.free_slots_before,
        free_slots_after: free_slots(ctx, &project.id)?,
        dispatches: done.dispatches,
        reclaims: done.reclaims,
        closes: done.closes,
        asks_raised: done.asks_raised,
        outcome: a.outcome.clone(),
        ready_waiting_after: Some(ready_waiting_after),
        ready_actionable_after: Some(ready_actionable_after),
    };
    project.check_in_scorecards.push(card.clone());
    let over = project.check_in_scorecards.len().saturating_sub(CHECK_IN_SCORECARDS_KEPT);
    project.check_in_scorecards.drain(..over);
    let acted = done.dispatches + done.reclaims + done.closes + done.asks_raised + done.asks_answered > 0;
    crate::check_in_ops::event_check_in_scored(ctx, &mut project, &a.thread, &a.outcome, acted)?;
    ctx.put(&mut project)?;
    ctx.emit(EventKind::ProjectCheckInScored, ctx::row_ref(&project), serde_json::to_value(&card).unwrap_or_default());
    Ok(Output::Done)
}

#[cfg(test)]
mod tests {
    use super::{answered_rev, cut, rev_at_or_before, span};

    /// When an ask was last answered: none with no `AskAnswered` on record
    /// for it (another kind, or another row's, counts for nothing); else
    /// the newest stored one, unless this change's own answer is newer.
    #[test]
    fn an_asks_answering_revision_is_its_newest_answer_this_change_included() {
        use pill_proto::{Actor, AskId, EventKind, Revision, RowKind, RowRef};
        let mut store = crate::SqliteStore::in_memory().unwrap();
        let ask: AskId = "ask_01JD0000000000000000000001".parse().unwrap();
        let other: AskId = "ask_01JD0000000000000000000002".parse().unwrap();
        store
            .with_ctx(Actor::Hub, 1_000, |ctx| {
                let store_event = |seq: i64, rev: i64, kind: EventKind, row_kind: RowKind, row_id: &str| {
                    ctx.conn
                        .execute(
                            "INSERT INTO events (seq, rev, at, actor, cause, kind, row_kind, row_id, detail) \
                             VALUES (?1, ?2, 0, '\"hub\"', NULL, ?3, ?4, ?5, '{}')",
                            rusqlite::params![seq, rev, kind.as_str(), row_kind.as_str(), row_id],
                        )
                        .unwrap();
                };
                // Nothing answered yet: only another kind of event about the
                // ask, and another ask's answer.
                store_event(9_001, 3, EventKind::AskRaised, RowKind::Ask, ask.as_str());
                store_event(9_002, 9, EventKind::AskAnswered, RowKind::Ask, other.as_str());
                store_event(9_003, 10, EventKind::AskAnswered, RowKind::Item, ask.as_str());
                assert_eq!(answered_rev(ctx, &ask).unwrap(), None);

                // Answered twice (taken back between): the newer counts.
                store_event(9_004, 5, EventKind::AskAnswered, RowKind::Ask, ask.as_str());
                store_event(9_005, 7, EventKind::AskAnswered, RowKind::Ask, ask.as_str());
                store_event(9_006, 8, EventKind::AnswerUsed, RowKind::Ask, ask.as_str());
                assert_eq!(answered_rev(ctx, &ask).unwrap(), Some(Revision(7)));

                // This change's own events: only its answer to this ask counts.
                ctx.rev = Revision(12);
                ctx.emit(EventKind::AnswerUsed, RowRef { kind: RowKind::Ask, id: ask.to_string() }, serde_json::json!({}));
                ctx.emit(EventKind::AskAnswered, RowRef { kind: RowKind::Ask, id: other.to_string() }, serde_json::json!({}));
                assert_eq!(answered_rev(ctx, &ask).unwrap(), Some(Revision(7)), "nothing of this change answers it");
                ctx.emit(EventKind::AskAnswered, RowRef { kind: RowKind::Ask, id: ask.to_string() }, serde_json::json!({}));
                assert_eq!(answered_rev(ctx, &ask).unwrap(), Some(Revision(12)), "this change's answer is newer");
                Ok(())
            })
            .unwrap();
    }

    /// Stale is counted from the newest revision written at or before the
    /// cutoff: none while no event is that old, an empty history or one
    /// whose older events were let go of alike.
    #[test]
    fn the_stale_floor_is_none_with_no_event_that_old() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE TABLE events (seq INTEGER PRIMARY KEY, at INTEGER NOT NULL, rev INTEGER NOT NULL)").unwrap();
        assert_eq!(rev_at_or_before(&conn, 1_000).unwrap(), None, "no events at all");
        // Seq 1 and 2 let go of: the history starts at 3.
        conn.execute_batch("INSERT INTO events (seq, at, rev) VALUES (3, 100, 7), (4, 200, 8), (6, 300, 9)").unwrap();
        assert_eq!(rev_at_or_before(&conn, 50).unwrap(), None, "every event left is newer");
        assert_eq!(rev_at_or_before(&conn, 100).unwrap(), Some(7), "at the cutoff counts");
        assert_eq!(rev_at_or_before(&conn, 250).unwrap(), Some(8));
        assert_eq!(rev_at_or_before(&conn, 10_000).unwrap(), Some(9));
    }

    /// Failed routines and outcomes ready to close each read as one line,
    /// under their caps, with what makes each so; none, no line.
    #[test]
    fn failed_routines_and_ready_outcomes_read_as_lines() {
        use super::{render, CheckInDigest, FailedRoutine, ReadyOutcome};
        use pill_proto::{Rank, Revision, RoutineState};
        let quiet = render(&CheckInDigest::default());
        assert!(!quiet.contains("Failed routines") && !quiet.contains("Outcomes ready to close"), "{quiet}");
        let crashed = FailedRoutine {
            id: "rtn_01JD0000000000000000000001".parse().unwrap(),
            name: "Inbox watch".into(),
            state: RoutineState::On,
            failures: 0,
            watch_status: Some("crashed".into()),
            last_error: Some("exit 1: token expired".into()),
            last_started: None,
        };
        let failing = FailedRoutine { id: "rtn_01JD0000000000000000000002".parse().unwrap(), name: "Nightly sync".into(), failures: 3, watch_status: None, last_error: None, last_started: Some(1_000), state: RoutineState::Off };
        let ready = ReadyOutcome { id: "out_01JD0000000000000000000001".parse().unwrap(), title: "The press kit".into(), rank: Rank::first(), offered: true, closed_items: 2, dropped_items: 1, parts: 2, rev: Revision::ZERO };
        let digest = CheckInDigest {
            at: 1_000 + 120_000,
            failed_routines: vec![failing, crashed],
            failed_routines_count: 12,
            outcomes_ready: vec![ready],
            outcomes_ready_count: 1,
            ..CheckInDigest::default()
        };
        let text = render(&digest);
        assert!(
            text.contains("  Failed routines: Nightly sync `rtn_01JD0000000000000000000002` (off, 3 failed in a row, last ran 2m00s ago); Inbox watch `rtn_01JD0000000000000000000001` (on, watcher crashed): exit 1: token expired; +10 more"),
            "{text}"
        );
        assert!(text.contains("  Outcomes ready to close: The press kit `out_01JD0000000000000000000001` (offered, 2 closed, 1 dropped, +2 parts)"), "{text}");
    }

    fn card(free_after: u32, dispatches: u32, reads: u32, outcome: &str) -> pill_proto::CheckInScorecard {
        pill_proto::CheckInScorecard {
            thread: "thr_01JD0000000000000000000001".parse().unwrap(),
            at: 0,
            duration_ms: 60_000,
            tool_calls: reads + 2,
            read_calls: reads,
            free_slots_before: free_after,
            free_slots_after: free_after,
            dispatches,
            reclaims: 0,
            closes: 0,
            asks_raised: 0,
            outcome: outcome.into(),
            ready_waiting_after: None,
            ready_actionable_after: None,
        }
    }

    /// A card that ended with `waiting` ready items held back by a conflict
    /// or a hold, and `actionable` placeable ones left unplaced.
    fn left(card: pill_proto::CheckInScorecard, waiting: u32, actionable: u32) -> pill_proto::CheckInScorecard {
        pill_proto::CheckInScorecard { ready_waiting_after: Some(waiting), ready_actionable_after: Some(actionable), ..card }
    }

    fn waiting(n: u64, conflict: Option<&str>, held: Option<&str>) -> super::ReadyItem {
        super::ReadyItem {
            item: format!("itm_01JD00000000000000000000{n:02}").parse().unwrap(),
            title: format!("Item {n}"),
            outcome_rank: None,
            outcome_place: None,
            role: None,
            behind: 0,
            tag: "held_for_hive",
            overlaps: None,
            held: held.map(str::to_owned),
            handed_back: None,
            hold_note: None,
            noted: false,
            lanes: Vec::new(),
            conflict: conflict.map(str::to_owned),
            worker_conflict: None,
        }
    }

    /// Partial starvation: check-ins in a row that read far more than they
    /// placed, or left many slots free while placing under a third of the
    /// placeable ready items, are friction though they placed some; one
    /// such check-in, or a healthy run, is none.
    #[test]
    fn check_in_friction_counts_partial_starvation_and_never_when_healthy() {
        use super::{friction, BoardDepth, Friction};
        let board = BoardDepth::default();
        let of = |cards: &[pill_proto::CheckInScorecard], actionable: usize, free: u32| {
            friction(&Friction { cards, ready: &[], broad_touch: &[], ready_actionable_count: actionable, free_slots: free, stalled_governed: 0, stalled_longest: 0, board: &board })
        };
        // Reading over ten times and five times what was placed, twice running.
        let churn = [card(0, 2, 4, "completed"), card(0, 2, 14, "completed"), card(0, 3, 16, "completed")];
        assert_eq!(of(&churn, 0, 0), ["2 consecutive check-ins read over 10 times (>=5x dispatches)"]);
        // Not running: the newest read little.
        let broken = [card(0, 2, 14, "completed"), card(0, 3, 16, "completed"), card(0, 2, 4, "completed")];
        assert!(of(&broken, 0, 0).is_empty(), "{:?}", of(&broken, 0, 0));
        // Reading much but placing in step with it is no churn.
        let busy = [card(0, 4, 14, "completed"), card(0, 4, 16, "completed")];
        assert!(of(&busy, 0, 0).is_empty());
        // Placing nothing is said by the rule for that alone, never twice.
        let none = [card(0, 0, 14, "completed"), card(0, 0, 16, "completed")];
        assert_eq!(of(&none, 0, 0), ["2 of the last 2 check-ins read over 10 times and placed nothing"]);

        // Ten or more slots free twice running, placing under a third of
        // the placeable ready items.
        let partial = [left(card(4, 3, 4, "completed"), 0, 12), left(card(12, 2, 4, "completed"), 0, 12), left(card(11, 3, 4, "completed"), 0, 12)];
        assert_eq!(of(&partial, 12, 11), ["partial idle capacity 2 check-ins running (11 free, 12 actionable ready)"]);
        // Too few placeable, placing a third or more, few slots free, or once: none.
        assert!(of(&partial, 4, 11).is_empty());
        assert!(of(&partial, 9, 11).is_empty(), "three placed of nine is a third");
        assert!(of(&[left(card(9, 1, 4, "completed"), 0, 12), left(card(9, 1, 4, "completed"), 0, 12)], 12, 9).is_empty());
        assert!(of(&partial[1..2], 12, 11).is_empty(), "one is no pattern");
        // Placing nothing beside free slots and placeable items is partial
        // idle capacity too, where the idle rule finds nothing waiting.
        let idle = [left(card(10, 0, 4, "completed"), 3, 6), left(card(10, 0, 4, "completed"), 3, 6)];
        assert_eq!(of(&idle, 6, 10), ["partial idle capacity 2 check-ins running (10 free, 6 actionable ready)"]);
        // When the idle rule speaks, it alone does.
        let waiting = [&waiting(1, Some("lane hub full"), None), &waiting(2, Some("lane hub full"), None), &waiting(3, None, Some("x"))];
        let said = friction(&Friction { cards: &idle, ready: &waiting, broad_touch: &[], ready_actionable_count: 6, free_slots: 10, stalled_governed: 0, stalled_longest: 0, board: &board });
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(said[0].starts_with("idle capacity 2 check-ins running"), "{said:?}");
    }

    /// Idle and partial idle capacity count only check-ins that ended with
    /// ready items left behind: quiet ones (nothing waiting, nothing
    /// placeable left) and cards scored before that was counted (`None`)
    /// break the run, so a backlog that just appeared never reads as
    /// capacity idle for check-ins past; one placing a third or more of
    /// what it left breaks a partial run. Real runs still fire as before.
    #[test]
    fn idle_friction_counts_only_check_ins_that_left_ready_items_behind() {
        use super::{friction, BoardDepth, Friction};
        let board = BoardDepth::default();
        let of = |cards: &[pill_proto::CheckInScorecard], ready: &[&super::ReadyItem], actionable: usize, free: u32| {
            friction(&Friction { cards, ready, broad_touch: &[], ready_actionable_count: actionable, free_slots: free, stalled_governed: 0, stalled_longest: 0, board: &board })
        };
        let one = waiting(1, Some("lane hub full"), None);
        let one_waits = [&one];

        // 1. Quiet check-ins with free slots, then one item waits: silent.
        let quiet = [left(card(4, 0, 2, "completed"), 0, 0), left(card(4, 0, 2, "completed"), 0, 0), left(card(4, 0, 2, "completed"), 0, 0)];
        assert!(of(&quiet, &one_waits, 0, 4).is_empty(), "{:?}", of(&quiet, &one_waits, 0, 4));
        // One quiet check-in newest breaks a run older ones made.
        let broken = [left(card(4, 0, 2, "completed"), 1, 0), left(card(4, 0, 2, "completed"), 1, 0), left(card(4, 0, 2, "completed"), 0, 0)];
        assert!(of(&broken, &one_waits, 0, 4).is_empty());

        // 2. Cards from before the counts (`None`): neither rule fires.
        let legacy = [card(12, 0, 2, "completed"), card(12, 0, 2, "completed"), card(12, 0, 2, "completed")];
        assert!(of(&legacy, &one_waits, 0, 12).is_empty());
        assert!(of(&legacy, &[], 12, 12).is_empty());

        // 3. Quiet or few placeable left: no partial idle capacity on a
        // fresh batch of twelve.
        for few in [0, 4] {
            let cards = [left(card(12, 0, 2, "completed"), 0, few), left(card(12, 0, 2, "completed"), 0, few)];
            assert!(of(&cards, &[], 12, 12).is_empty(), "{few} left");
        }

        // 4. Placing a third or more of what it left breaks the run, though
        // under a third of what is placeable now.
        let placed_a_third = [left(card(12, 2, 2, "completed"), 0, 6), left(card(12, 2, 2, "completed"), 0, 6)];
        assert!(of(&placed_a_third, &[], 12, 12).is_empty(), "two placed of six is a third");
        let mixed = [left(card(12, 2, 2, "completed"), 0, 12), left(card(12, 2, 2, "completed"), 0, 6)];
        assert!(of(&mixed, &[], 12, 12).is_empty(), "the newest broke it");

        // 5. Real runs fire, said as before.
        let waited = [left(card(4, 0, 2, "completed"), 1, 0), left(card(4, 0, 2, "completed"), 1, 0)];
        assert_eq!(of(&waited, &one_waits, 0, 4), ["idle capacity 2 check-ins running (4 free, none placed) while 1/1 ready wait"]);
        let starved = [left(card(12, 2, 2, "completed"), 0, 12), left(card(12, 2, 2, "completed"), 0, 12)];
        assert_eq!(of(&starved, &[], 12, 12), ["partial idle capacity 2 check-ins running (12 free, 12 actionable ready)"]);
        // A quiet check-in oldest past a real run of two leaves it two.
        let after_quiet = [left(card(4, 0, 2, "completed"), 0, 0), left(card(4, 0, 2, "completed"), 1, 0), left(card(4, 0, 2, "completed"), 1, 0)];
        assert_eq!(of(&after_quiet, &one_waits, 0, 4), ["idle capacity 2 check-ins running (4 free, none placed) while 1/1 ready wait"]);
    }

    /// A card stored before the counts were kept reads back with none, and
    /// one with none writes no key for them; one with counts round-trips.
    #[test]
    fn a_scorecard_from_before_the_ready_counts_reads_back_without_them() {
        let legacy = serde_json::json!({
            "thread": "thr_01JD0000000000000000000001",
            "at": 5,
            "duration_ms": 60000,
            "tool_calls": 3,
            "read_calls": 1,
            "free_slots_before": 4,
            "free_slots_after": 4,
            "dispatches": 0,
            "reclaims": 0,
            "closes": 0,
            "asks_raised": 0,
            "outcome": "completed"
        });
        let read: pill_proto::CheckInScorecard = serde_json::from_value(legacy.clone()).unwrap();
        assert_eq!((read.ready_waiting_after, read.ready_actionable_after), (None, None));
        assert_eq!(serde_json::to_value(&read).unwrap(), legacy, "no null keys written");
        let counted = left(read, 0, 7);
        let wrote = serde_json::to_value(&counted).unwrap();
        assert_eq!((wrote["ready_waiting_after"].as_u64(), wrote["ready_actionable_after"].as_u64()), (Some(0), Some(7)));
        assert_eq!(serde_json::from_value::<pill_proto::CheckInScorecard>(wrote).unwrap(), counted);
    }

    /// A broad path held back by several holders (claimed items and a
    /// thread's focus paths alike) is one friction line, counted by path
    /// whoever holds it: `ConflictReason::broad_touch_words` names no
    /// holder and is never cut, so a long path a holder's name pushes past
    /// the digest's cut (`WORDS_CHARS`) is still weighed. Words naming a
    /// holder, or cut short, are never weighed.
    #[test]
    fn a_broad_touch_held_by_several_holders_is_one_friction_line() {
        use super::{cut, touch_fanout, WORDS_CHARS};
        use crate::hub::{ConflictReason, PathHolder};
        use pill_proto::{ItemId, ThreadId};
        let item = |tail: char| PathHolder::ClaimedItem(ItemId::parse(&format!("itm_01M7MBR2M0430FKZZ2PMXXR2T{tail}")).expect("an item id"));
        let thread = PathHolder::Thread(ThreadId::parse("thr_01M7MBR2M0430FKZZ2PMXXR2TE").expect("a thread id"));
        let held = |path: &str, by: PathHolder| ConflictReason::PathOrTouchOverlap { path: path.to_owned(), broad: true, by };
        let fanout_of = |words: &[String]| touch_fanout(&words.iter().map(String::as_str).collect::<Vec<_>>());

        let path = "pill/client/app/src/asks";
        let conflicts = [held(path, item('A')), held(path, item('B')), held(path, item('B')), held(path, item('C')), held(path, thread.clone())];
        let words: Vec<String> = conflicts.iter().filter_map(ConflictReason::broad_touch_words).collect();
        assert_eq!(words.len(), 5, "every one broad");
        assert_eq!(fanout_of(&words), [format!("5 ready items blocked on touches `{path}` under way — narrow to leaf files")], "one line for the path, whoever holds it");
        let named: Vec<String> = conflicts.iter().map(ConflictReason::words).collect();
        assert!(named.iter().all(|w| !w.starts_with("touches `")), "the premise: each names its holder: {named:?}");
        assert!(fanout_of(&named).is_empty(), "a holder's words are never weighed: {named:?}");

        // A long path: named by its holder, cut to the digest's words; the
        // friction weighs the path whole.
        let long = format!("/Volumes/ExternalSSD/{}/pill", "a".repeat(70));
        let long_held = held(&long, item('D'));
        assert!(long_held.words().chars().count() > WORDS_CHARS, "the premise: its holder's name pushes it past the cut");
        let cut_words = vec![cut(&long_held.words(), WORDS_CHARS); 5];
        assert!(fanout_of(&cut_words).is_empty(), "cut words are never weighed");
        let whole = vec![long_held.broad_touch_words().expect("broad"); 5];
        let said = fanout_of(&whole);
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(said[0].starts_with("5 ready items blocked on touches `/Volumes/ExternalSSD/aaa"), "{said:?}");

        // Never for a path that is not broad, nor another reason.
        let leaf = ConflictReason::PathOrTouchOverlap { path: path.to_owned(), broad: false, by: thread };
        assert_eq!(leaf.broad_touch_words(), None);
        assert_eq!(ConflictReason::LaneWipFull { lane: "hub".into(), used: 1, limit: 1 }.broad_touch_words(), None);
    }

    /// A `touches` conflict the hub judged broad (`Friction::broad_touch`)
    /// blocking five or more ready items is friction whatever the check-ins
    /// placed; four is not, nor is a conflict it did not judge broad (a
    /// specific file, or a nested leaf folder, anchored under a read grant
    /// as an absolute folder or not: real contention), nor any other
    /// conflict, nor one whose path was cut; at most three are named, the
    /// widest first, ties by words. The words are never judged again.
    #[test]
    fn a_broad_touch_blocking_five_ready_items_is_friction() {
        use super::{friction, BoardDepth, Friction};
        let board = BoardDepth::default();
        let of = |ready: &[&super::ReadyItem], broad: &[&str]| {
            friction(&Friction { cards: &[], ready, broad_touch: broad, ready_actionable_count: 0, free_slots: 0, stalled_governed: 0, stalled_longest: 0, board: &board })
        };
        let blocked = |from: u64, n: u64, why: &str| (from..from + n).map(|i| waiting(i, Some(why), None)).collect::<Vec<_>>();
        fn all(items: &[super::ReadyItem]) -> Vec<&super::ReadyItem> {
            items.iter().collect()
        }
        // Every conflict of `ready`, as the hub judging each broad says them.
        fn judged<'a>(ready: &[&'a super::ReadyItem]) -> Vec<&'a str> {
            ready.iter().filter_map(|r| r.conflict.as_deref()).collect()
        }
        let said_for = |path: &str, n: usize| format!("{n} ready items blocked on touches `{path}` under way — narrow to leaf files");

        // Broad paths fire: a crate, a feature folder right under `src`, a
        // mount, a legacy broad touch anchored under a repo grant.
        for broad in ["pill/crates/hub", "pill/client/app/src/asks", "/Volumes/ExternalSSD/pill", "/srv/pill/pill/crates/hub"] {
            let five = blocked(1, 5, &format!("touches `{broad}` under way"));
            let ready = all(&five);
            assert_eq!(of(&ready, &judged(&ready)), [said_for(broad, 5)], "{broad}");
            // Four is silent.
            assert!(of(&ready[..4], &judged(&ready[..4])).is_empty(), "{broad}");
        }
        // An empty broad list is silent, however many ready items wait on
        // conflicts (whether a specific file or a nested leaf folder, even
        // one an anchored touch makes absolute, is judged broad is the
        // hub's: `hub::paths_meet_tests` and the end-to-end tests).
        for leaf in [
            "pill/crates/hub/src/runner/mod.rs",
            "pill/client/app/src/asks/new-drawer",
            "/srv/repo/crates/hub/src/runner.rs",
            "/Volumes/ExternalSSD/pill/pill/client/app/src/asks/new-drawer",
        ] {
            let many = blocked(1, 8, &format!("touches `{leaf}` under way"));
            assert!(of(&all(&many), &[]).is_empty(), "{leaf}");
        }
        // A conflict cut before its closing backtick (a long path cut to
        // the conflict's words) is never weighed, though judged broad.
        let cut_short = format!("touches `pill/client/app/src/{}…", "a".repeat(80));
        let cut_ready = blocked(1, 6, &cut_short);
        let ready = all(&cut_ready);
        assert!(of(&ready, &judged(&ready)).is_empty());
        // A conflict that is no touch is never weighed, even passed as broad.
        let five = blocked(1, 5, "touches `pill/crates/hub` under way");
        let lanes = blocked(10, 6, "lane hub full");
        let ready = all(&lanes);
        assert!(of(&ready, &judged(&ready)).is_empty(), "a lane conflict is not a touch");
        // Four touches and lanes, all passed as broad: still four, silent.
        let mixed: Vec<&super::ReadyItem> = five[..4].iter().chain(lanes.iter()).collect();
        assert!(of(&mixed, &judged(&mixed)).is_empty(), "a lane conflict never makes up a touch's five");
        // Fires beside healthy check-ins that placed work.
        let busy = [card(0, 4, 3, "completed"), card(0, 5, 3, "completed")];
        let ready = all(&five);
        let broad = judged(&ready);
        let said = friction(&Friction { cards: &busy, ready: &ready, broad_touch: &broad, ready_actionable_count: 0, free_slots: 0, stalled_governed: 0, stalled_longest: 0, board: &board });
        assert_eq!(said.len(), 1, "{said:?}");
        // At most three, the most blocked first, ties by the conflict's words.
        let groups = [
            blocked(20, 5, "touches `d` under way"),
            blocked(30, 7, "touches `c` under way"),
            blocked(40, 5, "touches `a` under way"),
            blocked(50, 5, "touches `b` under way"),
        ];
        let ready: Vec<&super::ReadyItem> = groups.iter().flatten().collect();
        let said = of(&ready, &judged(&ready));
        assert_eq!(said, [said_for("c", 7), said_for("a", 5), said_for("b", 5)]);
        // The same, whatever order the ready items come in.
        let reversed: Vec<&super::ReadyItem> = ready.iter().rev().copied().collect();
        assert_eq!(of(&reversed, &judged(&reversed)), said);
        // A long broad path, whole in the conflict, fires cut to the label's length.
        let long = format!("touches `/srv/{}/repo` under way", "a".repeat(60));
        let long_ready = blocked(60, 5, &long);
        let ready = all(&long_ready);
        let said = of(&ready, &judged(&ready));
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(said[0].starts_with("5 ready items blocked on touches `/srv/aaa") && said[0].contains('…') && !said[0].contains(&long), "{said:?}");
        assert!(said[0].ends_with(" — narrow to leaf files"), "{said:?}");
    }

    /// Fitting a digest to its bytes cuts the longest line past its floor
    /// first, so a line's first entries outlast longer lines; once every
    /// line is at its floor, the longest gives up entries still.
    #[test]
    fn fitting_lines_keeps_a_lines_floor_while_another_can_give() {
        use super::{fit_lines, Line};
        let entries = |what: &str, n: usize, width: usize| (0..n).map(|i| format!("{what} {i:02} {}", "x".repeat(width))).collect::<Vec<_>>();
        let lines = || vec![Line::of("Kept", entries("kept", 10, 40), 10).with_floor(8), Line::of("Other", entries("other", 6, 20), 6)];
        // Room for the floor and little else: the other line gives first.
        let text = fit_lines("Head", lines(), None, 600);
        assert!(text.len() <= 600, "{}", text.len());
        let kept = text.lines().find(|l| l.starts_with("  Kept: ")).unwrap();
        assert!((0..8).all(|i| kept.contains(&format!("kept {i:02} "))), "the floor kept: {text}");
        let other = text.lines().find(|l| l.starts_with("  Other: ")).unwrap();
        assert!(other.contains("more"), "{text}");
        // With no floor, the longest line gives first, as before.
        let text = fit_lines("Head", vec![Line::of("Kept", entries("kept", 10, 40), 10), Line::of("Other", entries("other", 6, 20), 6)], None, 600);
        assert!(!text.contains("kept 07 "), "{text}");
        // Too little room even for the floor: it gives too, within the bytes.
        let text = fit_lines("Head", lines(), None, 250);
        assert!(text.len() <= 250, "{}", text.len());
        assert!(text.lines().find(|l| l.starts_with("  Kept: ")).unwrap().contains("more"), "{text}");
    }

    /// Held to few bytes, every section a Hive acts on still names an entry
    /// while one that only informs it has any left, however long the
    /// actionable entry is; with none left to inform, the longest gives.
    #[test]
    fn a_tight_digest_names_every_actionable_section_before_an_informational_one() {
        use super::{fit_lines_keeping, Line, PROTECTED_LAST};
        assert_eq!(PROTECTED_LAST.len(), 14);
        let informs = ["Last check-ins, newest first", "Playbooks", "Recent board posts", "Active outcomes", "Commitments"];
        let lines = || {
            let acted = PROTECTED_LAST.iter().map(|label| Line::of(*label, vec![format!("act {}", "x".repeat(120)), "act too".to_owned()], 2));
            let told = informs.iter().map(|label| Line::of(*label, (0..4).map(|n| format!("told {n}")).collect(), 4));
            told.chain(acted).collect::<Vec<_>>()
        };
        let whole = fit_lines_keeping("Head", lines(), None, usize::MAX, PROTECTED_LAST);
        let (mut squeezed, mut spent) = (false, false);
        for most in (400..whole.len()).rev() {
            let text = fit_lines_keeping("Head", lines(), None, most, PROTECTED_LAST);
            assert!(text.len() <= most, "{} B in {most}", text.len());
            let bare = PROTECTED_LAST.iter().filter(|label| text.contains(&format!("  {label}: +"))).count();
            let told = text.matches("told ").count();
            assert!(bare == 0 || told == 0, "{bare} actionable sections name nothing beside {told} informational entries at {most} B: {text}");
            squeezed |= bare == 0 && told == 0;
            spent |= bare > 0;
        }
        assert!(squeezed && spent, "both ends of the squeeze are reached");
    }

    /// Held to few bytes, the roles' room is cut only once nothing that
    /// merely informs has an entry left, first to each role's free slots
    /// alone and only then to `+N more`; and none of it is kept at the cost
    /// of the last entry of a section a Hive acts on.
    #[test]
    fn the_roles_room_gives_way_after_what_informs_and_before_what_is_acted_on() {
        use super::{fit_lines, fit_lines_keeping, Line, BEFORE_ROLES, PROTECTED_LAST, ROLES_LABEL};
        assert!(BEFORE_ROLES.iter().all(|label| !PROTECTED_LAST.contains(label)) && !PROTECTED_LAST.contains(&ROLES_LABEL));
        let lines = || {
            let full = (0..8).map(|n| format!("role-{n} 4/15 (11 free), 3 ready (2 actionable)")).collect();
            let mut roles = Line::of(ROLES_LABEL, full, 8).with_compact((0..8).map(|n| format!("role-{n} 11 free")).collect());
            roles.tail = Some(". Free slots: 88".to_owned());
            let told = BEFORE_ROLES.iter().map(|label| Line::of(*label, (0..4).map(|n| format!("told {n}")).collect(), 4));
            let acted = PROTECTED_LAST.iter().map(|label| Line::of(*label, vec![format!("act {}", "x".repeat(60)), "act too".to_owned()], 2));
            std::iter::once(roles).chain(told).chain(acted).collect::<Vec<_>>()
        };
        let whole = fit_lines_keeping("Head", lines(), None, usize::MAX, PROTECTED_LAST);
        let (mut full, mut compact, mut cut, mut gone) = (false, false, false, false);
        for most in (400..whole.len()).rev() {
            let text = fit_lines_keeping("Head", lines(), None, most, PROTECTED_LAST);
            assert!(text.len() <= most, "{} B in {most}", text.len());
            let roles = text.lines().find(|l| l.starts_with("  Roles: ")).unwrap();
            let named = roles.matches("role-").count();
            let told = text.matches("told ").count();
            if named == 8 && roles.contains("4/15") {
                full = true;
                assert!(!roles.contains(" more"), "{roles}");
            } else {
                assert_eq!(told, 0, "cut beside {told} informational entries at {most} B: {text}");
                assert!(!roles.contains("4/15"), "each said short before one is left out: {roles}");
                compact |= named == 8;
                cut |= (1..8).contains(&named);
                gone |= named == 0;
            }
            assert!(named == 8 || roles.contains(&format!("+{} more", 8 - named)), "{roles}");
            let bare = PROTECTED_LAST.iter().filter(|label| text.contains(&format!("  {label}: +"))).count();
            assert!(bare == 0 || named == 0, "{bare} actionable sections name nothing beside {named} roles at {most} B: {text}");
        }
        assert!(full && compact && cut && gone, "every step of the squeeze is reached: {full} {compact} {cut} {gone}");
        // A digest with its whole room (a check-in's own) keeps to the
        // longest line's turn, never said short.
        let text = fit_lines("Head", lines(), None, whole.len() - 200);
        assert!(text.contains("role-0 4/15") && text.contains("told 3"), "{text}");
    }

    /// As reported live on `1.0.2-redpill.3`: one item to recover, one
    /// stalled claim, one ask to refresh and five due things, among long
    /// board posts, outcomes, playbooks, scorecards and changes, read as
    /// `+1 more` once the digest was held to a thread's page. Each is named,
    /// whether or not the read asked for a page of ready items.
    #[test]
    fn a_tight_digest_names_the_one_item_to_recover_beside_long_informational_lines() {
        use super::{render, render_within, CheckInDigest, Delta, OpenAsk, ReadyPage, StalledClaim, ASKS_TO_REFRESH_LABEL, DUE_LABEL, NEEDS_RECOVERY_LABEL, STALLED_LABEL};
        let item = |n: usize| -> pill_proto::ItemId { format!("itm_01JD{n:022}").parse().unwrap() };
        let ask: pill_proto::AskId = "ask_01JD0000000000000000000031".parse().unwrap();
        let mut stalled = StalledClaim::named(item(21), "Reconcile the settlement ledger against the custody export nightly".into());
        stalled.role = Some("workhorse".into());
        stalled.thread = Some("thr_01JD0000000000000000000021".parse().unwrap());
        stalled.idle_ms = Some(9_000_000);
        stalled.lease_left_ms = 600_000;
        let words = "the review waits on the sandbox run and the merge train lane before it can move again";
        for page in [None, Some(ReadyPage { ready_total_matching: 0, ready_offset: 0, ready_limit: 3, ready_has_more: false })] {
            let digest = CheckInDigest {
                at: 1_800_000_000_000,
                stalled: vec![stalled.clone()],
                stalled_count: 1,
                asks_to_refresh: vec![OpenAsk { ask: ask.clone(), title: "Which custody provider should hold the cold wallet keys".into(), age_ms: 50_000_000 }],
                asks_to_refresh_count: 1,
                due: (0..5).map(|n| format!("Routine {n} `rtn_01JD00000000000000000000{n:02}` was due 2h10m ago")).collect(),
                due_count: 5,
                delta: Some(Delta { closed: (0..6).map(|n| format!("Closed wave item {n} `{}`", item(40 + n))).collect(), closed_count: 6, ..Default::default() }),
                friction: (0..4).map(|n| format!("friction {n}: {words}")).collect(),
                ready_page: page,
                ..Default::default()
            }
            .with_named_rows(
                vec![(item(11), "Rebuild the order book snapshot after the matching engine restarts".into())],
                (0..5).map(|n| (format!("dev/area-{n}"), format!("post {n}: {words}"))).collect(),
                (0..6).map(|n| (format!("out_01JD00000000000000000000{n:02}").parse().unwrap(), format!("Outcome {n}: {words}"))).collect(),
                (0..8).map(|n| (format!("playbook-{n}"), (0..5).map(|step| format!("step {step} of the flow")).collect())).collect(),
            );
            assert!(render(&digest).len() > 4_000, "{} B", render(&digest).len());
            for most in [1_800, 1_500] {
                let text = render_within(&digest, &[], most);
                assert!(text.len() <= most, "{} B", text.len());
                for (label, id) in [(NEEDS_RECOVERY_LABEL, item(11).to_string()), (STALLED_LABEL, item(21).to_string()), (ASKS_TO_REFRESH_LABEL, ask.to_string()), (DUE_LABEL, "rtn_01JD0000000000000000000000".into())] {
                    let line = text.lines().find(|l| l.starts_with(&format!("  {label}: "))).unwrap_or_else(|| panic!("no {label}: {text}"));
                    assert!(line.contains(&id), "{label} names it within {most} B: {text}");
                }
            }
        }
    }

    /// What a digest's Ready line still names, however little room it had:
    /// its first items, never one only another's words or section name.
    #[test]
    fn the_ready_items_a_cut_digest_names_are_counted_as_its_line_says_them() {
        use super::{ready_named, render_within, CheckInDigest, ReadyPage, DIGEST_MOST_BYTES, READY_LINE};
        let ready: Vec<_> = (1..=12)
            .map(|n| {
                let mut row = waiting(n, None, None);
                row.title = format!("Item {n}; its `quoted` words ({n})");
                row.overlaps = Some(waiting(n + 1, None, None).item);
                row
            })
            .collect();
        let page = ReadyPage { ready_total_matching: 40, ready_offset: 0, ready_limit: 12, ready_has_more: true };
        let digest = CheckInDigest { ready_count: 40, ready: ready.clone(), ready_page: Some(page), ..Default::default() };
        let mut counts = std::collections::BTreeSet::new();
        for most in 0..=DIGEST_MOST_BYTES {
            let text = render_within(&digest, &[], most);
            let line = text.lines().find(|line| line.starts_with(&format!("  {READY_LINE}: "))).unwrap_or_default();
            let named = ready_named(&digest, &text);
            // The line's own count of what it leaves out, where it is whole.
            if line.ends_with(']') {
                assert!(line.contains(&format!("+{} more [filtered", 40 - named)), "{named} at {most} B: {line}");
            }
            counts.insert(named);
        }
        assert_eq!(counts, (0..=12).collect());
        assert_eq!((ready_named(&digest, ""), ready_named(&digest, &render_within(&CheckInDigest::default(), &[], DIGEST_MOST_BYTES))), (0, 0));
    }

    /// Each of the five frictions fires on what the digest read, and only
    /// past its bar; a healthy project has none.
    #[test]
    fn check_in_friction_fires_on_each_systemic_signal_and_never_when_healthy() {
        use super::{friction, BoardDepth, Friction};
        let board = BoardDepth::default();
        let quiet = Friction { cards: &[], ready: &[], broad_touch: &[], ready_actionable_count: 0, free_slots: 4, stalled_governed: 0, stalled_longest: 0, board: &board };
        assert!(friction(&quiet).is_empty());
        let healthy = [card(3, 2, 4, "completed"), card(1, 1, 12, "completed"), card(0, 3, 3, "failed")];
        let ready = [&waiting(1, None, None), &waiting(2, Some("lane hub full"), None)];
        assert!(friction(&Friction { cards: &healthy, ready: &ready, broad_touch: &[], ready_actionable_count: 0, free_slots: 1, stalled_governed: 2, stalled_longest: 2, board: &board }).is_empty());

        // 1. Free capacity idle two check-ins running, most ready items
        // waiting on a conflict or a hold: the most common reason named.
        let idle = [left(card(3, 2, 4, "completed"), 3, 1), left(card(3, 0, 4, "completed"), 3, 1), left(card(2, 0, 4, "completed"), 3, 1)];
        let ready = [&waiting(1, Some("lane hub full"), None), &waiting(2, Some("lane hub full"), None), &waiting(3, None, Some("waits on the owner")), &waiting(4, None, None)];
        let said = friction(&Friction { cards: &idle, ready: &ready, broad_touch: &[], ready_actionable_count: 0, free_slots: 2, stalled_governed: 0, stalled_longest: 0, board: &board });
        assert_eq!(said, ["idle capacity 2 check-ins running (2 free, none placed) while 3/4 ready wait, most: lane hub full"]);
        // One idle check-in is no stall; nor are ready items that wait on nothing.
        assert!(friction(&Friction { cards: &idle[..2], ready: &ready, broad_touch: &[], ready_actionable_count: 0, free_slots: 2, stalled_governed: 0, stalled_longest: 0, board: &board }).is_empty());
        let free = [&waiting(1, None, None), &waiting(2, None, None), &waiting(3, Some("lane hub full"), None)];
        assert!(friction(&Friction { cards: &idle, ready: &free, broad_touch: &[], ready_actionable_count: 0, free_slots: 2, stalled_governed: 0, stalled_longest: 0, board: &board }).is_empty());
        // A reason that does not recur is not named as the most common.
        let mixed = [&waiting(1, Some("lane hub full"), None), &waiting(2, Some("touches docs/"), None), &waiting(3, None, Some("waits on the owner"))];
        let said = friction(&Friction { cards: &idle, ready: &mixed, broad_touch: &[], ready_actionable_count: 0, free_slots: 2, stalled_governed: 0, stalled_longest: 0, board: &board });
        assert_eq!(said, ["idle capacity 2 check-ins running (2 free, none placed) while 3/3 ready wait"]);

        // 2. Check-ins failing in a row.
        let failing = [card(0, 1, 2, "completed"), card(0, 1, 2, "failed"), card(0, 1, 2, "interrupted")];
        assert_eq!(friction(&Friction { cards: &failing, ready: &[], broad_touch: &[], ready_actionable_count: 0, free_slots: 0, stalled_governed: 0, stalled_longest: 0, board: &board }), ["2 of the last 3 check-ins failed or were interrupted"]);

        // 3. Check-ins reading much and placing nothing.
        let churn = [card(0, 0, 11, "completed"), card(0, 0, 25, "completed")];
        assert_eq!(friction(&Friction { cards: &churn, ready: &[], broad_touch: &[], ready_actionable_count: 0, free_slots: 0, stalled_governed: 0, stalled_longest: 0, board: &board }), ["2 of the last 2 check-ins read over 10 times and placed nothing"]);
        assert!(friction(&Friction { cards: &churn[..1], ready: &[], broad_touch: &[], ready_actionable_count: 0, free_slots: 0, stalled_governed: 0, stalled_longest: 0, board: &board }).is_empty(), "one is no pattern");

        // 4. Stalled claims piling up, or one stalled long.
        assert_eq!(friction(&Friction { cards: &[], ready: &[], broad_touch: &[], ready_actionable_count: 0, free_slots: 0, stalled_governed: 3, stalled_longest: 0, board: &board }), ["3 stalled claims"]);
        assert_eq!(friction(&Friction { cards: &[], ready: &[], broad_touch: &[], ready_actionable_count: 0, free_slots: 0, stalled_governed: 1, stalled_longest: 3, board: &board }), ["1 stalled claim, longest 3 check-ins"]);
        // Claims the check-in does not govern run to their lease whatever
        // Hive does: three of them are no pileup; three governed ones are.
        let claim = |n: u64, ungoverned: bool| super::StalledClaim {
            item: format!("itm_01JD00000000000000000000{n:02}").parse().unwrap(),
            title: format!("Claim {n}"),
            role: None,
            thread: (!ungoverned).then(|| "thr_01JD0000000000000000000001".parse().unwrap()),
            ungoverned,
            idle_ms: None,
            lease_left_ms: 60_000,
            nudged: false,
            idle_check_ins: if ungoverned { 9 } else { 1 },
            failed: false,
            failed_ms: None,
            failure_reason: None,
            queued_count: 0,
            blocked_by: None,
            waiting: false,
            interrupted_ms: None,
            interrupted_reason: None,
            sweep_eligible: true,
        };
        let walled: Vec<_> = (1..=3).map(|n| claim(n, true)).collect();
        let (governed, longest) = super::stalled_governed(&walled, 60_000);
        assert_eq!((governed, longest), (0, 0));
        assert!(friction(&Friction { cards: &[], ready: &[], broad_touch: &[], ready_actionable_count: 0, free_slots: 0, stalled_governed: governed, stalled_longest: longest, board: &board }).is_empty());
        let ours: Vec<_> = (1..=3).map(|n| claim(n, false)).chain(walled).collect();
        let (governed, longest) = super::stalled_governed(&ours, 60_000);
        assert_eq!(friction(&Friction { cards: &[], ready: &[], broad_touch: &[], ready_actionable_count: 0, free_slots: 0, stalled_governed: governed, stalled_longest: longest, board: &board }), ["3 stalled claims, longest 1 check-in"]);

        // 5. A board queue building up.
        let piled = BoardDepth { open: 15, ready_threads: vec![("reviews/ready".into(), 6), ("ship/queue".into(), 5)], ..BoardDepth::default() };
        assert_eq!(
            friction(&Friction { cards: &[], ready: &[], broad_touch: &[], ready_actionable_count: 0, free_slots: 2, stalled_governed: 0, stalled_longest: 0, board: &piled }),
            ["`reviews/ready` 6 status=ready building up", "15 open board tasks beside 2 free slots"]
        );
        assert_eq!(friction(&Friction { cards: &[], ready: &[], broad_touch: &[], ready_actionable_count: 0, free_slots: 1, stalled_governed: 0, stalled_longest: 0, board: &piled }).len(), 1, "open tasks with no room are no buildup");
    }

    /// Friction and efficiency marks are said only when there are some, and
    /// the hub's live lines (each only when said) fit within the digest's
    /// bytes, the sections giving up entries for them.
    #[test]
    fn check_in_friction_marks_and_hub_lines_are_said_only_when_there_are_some() {
        use super::{render, with_hub_lines, with_queue_line, CheckInDigest, DIGEST_MOST_BYTES};
        use pill_proto::{CheckInEfficiencyMark, CheckInEfficiencyStatus};
        let quiet = CheckInDigest::default();
        let text = render(&quiet);
        assert!(!text.contains("Friction") && !text.contains("Efficiency marks"), "{text}");
        assert_eq!(with_hub_lines(&quiet, &[]), text);
        assert_eq!(with_hub_lines(&quiet, &["", "  "]), text, "an empty line is not said");
        assert_eq!(with_queue_line(&quiet, "Sandbox queue: 0 waiting"), with_hub_lines(&quiet, &["Sandbox queue: 0 waiting"]));
        let both = with_hub_lines(&quiet, &["Sandbox queue: 0 waiting", "Usage friction: 24h token cache hit 12% (900k tokens)"]);
        assert!(both.ends_with("\n  Sandbox queue: 0 waiting\n  Usage friction: 24h token cache hit 12% (900k tokens)"), "{both}");

        let mut digest = CheckInDigest { friction: vec!["3 stalled claims".into()], ..CheckInDigest::default() };
        digest.ledger.efficiency_marks.push(CheckInEfficiencyMark { key: "cache".into(), status: CheckInEfficiencyStatus::Proposed, note: "ask raised".into(), expires_at: Some(5 * 24 * 60 * 60 * 1000), updated_at: 0 });
        let text = render(&digest);
        assert!(text.contains("\n  Friction: 3 stalled claims\n"), "{text}");
        assert!(text.ends_with("\n  Efficiency marks: cache (proposed, 5d left: ask raised)"), "{text}");
        // Expired and not yet pruned: not said, nor its line when it was the only one.
        let mut gone = CheckInDigest { at: 10 * 24 * 60 * 60 * 1000, ..CheckInDigest::default() };
        gone.ledger.efficiency_marks = digest.ledger.efficiency_marks.clone();
        assert!(!render(&gone).contains("Efficiency marks"), "{}", render(&gone));

        // Many declined ideas: the newest few by key, the rest counted, so
        // they never crowd the digest; the active mark still said first.
        let mut refused = digest.clone();
        for i in 0..20u32 {
            refused.ledger.efficiency_marks.push(CheckInEfficiencyMark { key: format!("no{i}"), status: CheckInEfficiencyStatus::Declined, note: String::new(), expires_at: None, updated_at: i64::from(i) });
        }
        let text = render(&refused);
        let line = text.lines().find_map(|l| l.strip_prefix("  Efficiency marks: ")).expect("the marks' line");
        let newest: Vec<String> = (12..20u32).rev().map(|i| format!("no{i} (declined)")).collect();
        assert_eq!(line, format!("cache (proposed, 5d left: ask raised); {}; +12 more", newest.join("; ")));
        // Declined ones alone: still said, bounded the same.
        let mut only = CheckInDigest::default();
        only.ledger.efficiency_marks = refused.ledger.efficiency_marks[1..].to_vec();
        assert!(render(&only).ends_with("\n  Efficiency marks: no19 (declined); no18 (declined); no17 (declined); no16 (declined); no15 (declined); no14 (declined); no13 (declined); no12 (declined); +12 more"), "{}", render(&only));

        // Crowded: every line still fits, the hub's lines whole.
        digest.friction = (0..200).map(|i| format!("friction number {i} with some words to it")).collect();
        let long = "Usage friction: ".to_owned() + &"x".repeat(500);
        let text = with_hub_lines(&digest, &["Sandbox queue: 9 waiting", &long]);
        assert!(text.len() <= DIGEST_MOST_BYTES, "{}", text.len());
        assert!(text.ends_with(&long) && text.contains("+") && text.contains("more"), "{text}");
    }

    #[test]
    fn spans_and_cuts_read_short() {
        assert_eq!(span(40_000), "40s");
        assert_eq!(span(190_000), "3m10s");
        assert_eq!(span(5 * 3_600_000 + 12 * 60_000), "5h12m");
        assert_eq!(span(3 * 86_400_000 + 4 * 3_600_000), "3d4h");
        assert_eq!(cut("a  b\nc", 10), "a b c");
        assert_eq!(cut("abcdefghij", 5).chars().count(), 5);
    }

    /// A governed claim idle within its nudge timer is healthy: named so,
    /// never friction. One past it, nudged, stalled through a check-in,
    /// failed, lapsed or idle since claimed is acted on.
    #[test]
    fn healthy_claims_are_no_friction_and_say_where_they_stand() {
        use super::{render, stalled_governed, CheckInDigest, StalledClaim};
        const TIMER: pill_proto::Millis = 4 * 60 * 60 * 1000;
        let claim = |n: u64, idle_ms: Option<pill_proto::Millis>| StalledClaim {
            item: format!("itm_01JD00000000000000000000{n:02}").parse().unwrap(),
            title: format!("Claim {n}"),
            role: Some("workhorse".into()),
            thread: Some(format!("thr_01JD00000000000000000000{n:02}").parse().unwrap()),
            ungoverned: false,
            idle_ms,
            lease_left_ms: 60 * 60 * 1000,
            nudged: false,
            idle_check_ins: 0,
            failed: false,
            failed_ms: None,
            failure_reason: None,
            queued_count: 0,
            blocked_by: None,
            waiting: false,
            interrupted_ms: None,
            interrupted_reason: None,
            sweep_eligible: true,
        };
        let healthy: Vec<StalledClaim> = [15, 20, 25].iter().enumerate().map(|(n, mins)| claim(n as u64 + 1, Some(mins * 60_000))).collect();
        assert_eq!(stalled_governed(&healthy, TIMER), (0, 0), "three claims idle 15m-25m under a 4h timer are healthy");
        let digest = CheckInDigest { stalled_count: 3, stalled: healthy.clone(), nudge_after_ms: TIMER, ..Default::default() };
        let text = render(&digest);
        assert_eq!(text.matches(", within 4h00m timer (healthy))").count(), 3, "{text}");
        assert!(text.contains("  Stalled or warm claims, oldest idle first: Claim 1 "), "{text}");

        // Each reason a claim needs acting on counts it.
        let mut acted = vec![claim(4, Some(TIMER)), claim(5, None), claim(6, Some(60_000)), claim(7, Some(60_000)), claim(8, Some(60_000)), claim(9, Some(60_000))];
        acted[2].nudged = true;
        acted[3].idle_check_ins = 2;
        acted[4].lease_left_ms = 0;
        acted[5].failed = true;
        assert_eq!(stalled_governed(&acted, TIMER), (6, 2));
        // Waiting on an ask, one that still has its lease is no friction,
        // however idle, nudged or long stalled; failed or lapsed, it is.
        let blocked: Vec<StalledClaim> = acted.iter().cloned().map(|s| StalledClaim { blocked_by: Some("ask_01JD0000000000000000000001".parse().unwrap()), ..s }).collect();
        assert_eq!(stalled_governed(&blocked[..4], TIMER), (0, 0));
        assert_eq!(stalled_governed(&blocked, TIMER), (2, 0), "the lapsed and the failed one");
        // Waiting on purpose with no ask that blocks it: the same.
        let waits: Vec<StalledClaim> = acted.iter().cloned().map(|s| StalledClaim { waiting: true, ..s }).collect();
        assert_eq!(stalled_governed(&waits[..4], TIMER), (0, 0));
        assert_eq!(stalled_governed(&waits, TIMER), (2, 0), "the lapsed and the failed one");
        let mut all = healthy;
        all.extend(acted[..5].iter().cloned());
        let digest = CheckInDigest { stalled_count: 8, stalled: all, nudge_after_ms: TIMER, ..Default::default() };
        let text = render(&digest);
        assert_eq!(text.matches("(healthy)").count(), 3, "{text}");
        // Past the timer, or idle since claimed: said so; nudged, stalled or
        // lapsed say so themselves.
        assert_eq!(text.matches(", past 4h00m nudge timer)").count(), 2, "{text}");
        // No timer said with none known.
        let digest = CheckInDigest { stalled_count: 1, stalled: vec![claim(1, Some(60_000))], ..Default::default() };
        let text = render(&digest);
        assert!(!text.contains("timer"), "{text}");
        assert!(!serde_json::to_string(&digest).unwrap().contains("nudge_after_ms"), "0 B when unset");
    }

    /// Recent board posts and active outcomes each read as one line, 0 B
    /// with none; a lane no policy limits reads `used/unlimited`.
    #[test]
    fn board_posts_active_outcomes_and_unlimited_lanes_read_as_lines() {
        use super::{lane_entries, render, ActiveOutcome, BoardActivity, BoardAuthor, CheckInDigest, Coordinator, LaneLoad, ACTIVE_OUTCOMES_LABEL, BOARD_ACTIVITY_LABEL, DIGEST_MOST_BYTES};
        let empty = render(&CheckInDigest::default());
        assert!(!empty.contains(BOARD_ACTIVITY_LABEL) && !empty.contains(ACTIVE_OUTCOMES_LABEL) && !empty.contains("Lanes"), "{empty}");
        let json = serde_json::to_string(&CheckInDigest::default()).unwrap();
        for key in ["board_activity", "active_outcomes", "connections"] {
            assert!(!json.contains(key), "{key}: {json}");
        }

        let thread = |n: u8| -> pill_proto::ThreadId { format!("thr_01JD00000000000000000000{n:02}").parse().unwrap() };
        let outcome = |n: u8| -> pill_proto::OutcomeId { format!("out_01JD00000000000000000000{n:02}").parse().unwrap() };
        let author = |by: &str, posts: usize, latest: &str| BoardAuthor { by: by.into(), posts, latest_at: 1, latest: latest.into() };
        let coordinator = |n: u8, title: &str, keeper: bool| Coordinator { thread: thread(n), title: title.into(), keeper, state: None };
        let in_state = |c: Coordinator, state: pill_proto::ThreadState| Coordinator { state: Some(state), ..c };
        let digest = CheckInDigest {
            board_activity: vec![
                BoardActivity { path: "dev/hub".into(), posts: 3, latest_at: 2, authors: vec![author("thr_a", 3, "Plan")], more_authors: 0 },
                BoardActivity { path: "work".into(), posts: 6, latest_at: 2, authors: vec![author("thr_a", 4, "Failed again"), author("thr_b", 1, "Fine")], more_authors: 1 },
            ],
            board_activity_count: 3,
            active_outcomes: vec![
                ActiveOutcome { id: outcome(1), title: "Split".into(), rank: pill_proto::Rank::first(), coordinators: vec![in_state(coordinator(1, "Lead", true), pill_proto::ThreadState::Warm), in_state(coordinator(2, "Other", false), pill_proto::ThreadState::Running)], coordinator_count: 2, open_items: 1, later_items: 0 },
                ActiveOutcome { id: outcome(2), title: "Untracked".into(), rank: pill_proto::Rank::first(), coordinators: Vec::new(), coordinator_count: 0, open_items: 0, later_items: 0 },
                ActiveOutcome { id: outcome(3), title: "Led".into(), rank: pill_proto::Rank::first(), coordinators: vec![in_state(coordinator(3, "", false), pill_proto::ThreadState::Warm)], coordinator_count: 1, open_items: 2, later_items: 1 },
                ActiveOutcome { id: outcome(4), title: "Parked".into(), rank: pill_proto::Rank::first(), coordinators: Vec::new(), coordinator_count: 0, open_items: 0, later_items: 2 },
                ActiveOutcome {
                    id: outcome(5),
                    title: "Crowded".into(),
                    rank: pill_proto::Rank::first(),
                    // Bounded as the digest bounds it: the JSON names at most
                    // three, the count says how many in all.
                    coordinators: (6..=8).map(|n| coordinator(n, &format!("Seat {n}"), false)).collect(),
                    coordinator_count: 5,
                    open_items: 1,
                    later_items: 0,
                },
            ],
            active_outcomes_count: 5,
            ..Default::default()
        };
        let text = render(&digest);
        assert!(
            text.contains("\n  Recent board posts: `dev/hub` 3 posts (latest: \"Plan\"); `work` 6 posts (4x `thr_a`: \"Failed again\"; 1x `thr_b`: \"Fine\"; +1 author); +1 more\n"),
            "{text}"
        );
        let line = text.lines().find_map(|l| l.strip_prefix("  Active outcomes: ")).expect("named");
        assert_eq!(
            line,
            format!(
                "Split `{}` (2 coordinators [split]: Lead `{}` [keeper, warm], Other `{}` [running]; 1 open); Untracked `{}` (0 open items); Led `{}` (coordinator: `{}`; 2 open, 1 later); Parked `{}` (0 open, 2 later); Crowded `{}` (5 coordinators [split]: Seat 6 `{}`, Seat 7 `{}`, Seat 8 `{}`, +2 more; 1 open)",
                outcome(1),
                thread(1),
                thread(2),
                outcome(2),
                outcome(3),
                thread(3),
                outcome(4),
                outcome(5),
                thread(6),
                thread(7),
                thread(8)
            ),
            "{text}"
        );
        assert!(text.len() <= DIGEST_MOST_BYTES);
        // Its JSON bounded as its text: three named, the count in all.
        let json = serde_json::to_value(&digest).unwrap();
        let crowded = &json["active_outcomes"][4];
        assert_eq!((crowded["coordinators"].as_array().map(Vec::len), crowded["coordinator_count"].as_u64()), (Some(3), Some(5)), "{crowded}");

        let lanes = [LaneLoad { lane: "review".into(), used: 3, limit: 3 }, LaneLoad { lane: "hot".into(), used: 2, limit: 0 }];
        assert_eq!(lane_entries(&lanes), ["review 3/3 FULL", "hot 2/unlimited"]);
        // Past its limit (lowered under claims already made), said apart
        // from a lane merely full; under it, nothing.
        let lanes = [LaneLoad { lane: "review".into(), used: 4, limit: 3 }, LaneLoad { lane: "deploy".into(), used: 1, limit: 2 }];
        assert_eq!(lane_entries(&lanes), ["review 4/3 OVER LIMIT", "deploy 1/2"]);
    }

    /// A channel's busiest author leads, then the newest other: one late
    /// post by another never masks a run of posts by the first.
    #[test]
    fn a_channels_authors_name_the_busiest_then_the_newest_other() {
        use super::{said_authors, BoardAuthor};
        // Newest post first, as the digest reads them.
        let author = |by: &str, posts: usize, at: pill_proto::Millis| BoardAuthor { by: by.into(), posts, latest_at: at, latest: "x".repeat(200) };
        let said = said_authors(vec![author("b", 1, 9), author("c", 1, 8), author("a", 4, 7)]);
        assert_eq!(said.iter().map(|a| (a.by.as_str(), a.posts)).collect::<Vec<_>>(), [("a", 4), ("b", 1)]);
        assert!(said.iter().all(|a| a.latest.chars().count() <= super::BOARD_AUTHOR_CHARS));
        // Tied: the newer first.
        let said = said_authors(vec![author("b", 2, 9), author("a", 2, 7)]);
        assert_eq!(said.iter().map(|a| a.by.as_str()).collect::<Vec<_>>(), ["b", "a"]);
        // One author alone keeps the longer cut.
        let said = said_authors(vec![author("a", 3, 9)]);
        assert_eq!(said[0].latest.chars().count(), super::BOARD_POST_CHARS);
        assert!(said_authors(Vec::new()).is_empty());
    }

    /// A governed stalled claim says how many check-ins it stayed stalled
    /// through against the reclaim threshold, and what the hub does next:
    /// `[hub reclaims next]` at the threshold or past the reclaim idle time.
    /// Never a nudge due (the sweep nudges; a check-in reading one would
    /// nudge twice). With nudges off, the timer is the idle timer.
    #[test]
    fn stalled_claims_say_their_threshold_and_what_is_due() {
        use super::{render, CheckInDigest, StalledClaim};
        const TIMER: pill_proto::Millis = 4 * 60 * 60 * 1000;
        const RECLAIM: pill_proto::Millis = 24 * 60 * 60 * 1000;
        let claim = |idle_ms: pill_proto::Millis, nudged: bool, idle_check_ins: u32| StalledClaim {
            item: "itm_01JD0000000000000000000001".parse().unwrap(),
            title: "Claim".into(),
            role: Some("workhorse".into()),
            thread: Some("thr_01JD0000000000000000000001".parse().unwrap()),
            ungoverned: false,
            idle_ms: Some(idle_ms),
            lease_left_ms: 60 * 60 * 1000,
            nudged,
            idle_check_ins,
            failed: false,
            failed_ms: None,
            failure_reason: None,
            queued_count: 0,
            blocked_by: None,
            waiting: false,
            interrupted_ms: None,
            interrupted_reason: None,
            sweep_eligible: true,
        };
        let said = |s: StalledClaim, nudges_off: bool| {
            let digest = CheckInDigest { stalled_count: 1, stalled: vec![s], nudge_after_ms: TIMER, nudges_off, reclaim_after_check_ins: 2, reclaim_idle_ms: RECLAIM, ..Default::default() };
            let text = render(&digest);
            text.lines().find_map(|l| l.strip_prefix("  Stalled or warm claims, oldest idle first: ")).expect("named").to_owned()
        };
        // Below the timer: healthy, nothing due.
        let below = said(claim(20 * 60 * 1000, false, 0), false);
        assert!(below.ends_with(", within 4h00m timer (healthy))"), "{below}");
        assert!(!below.contains(" ["), "{below}");
        // Past the nudge timer, not nudged: past it, nothing said due (the
        // hub's sweep nudges it).
        let nudge = said(claim(5 * 60 * 60 * 1000, false, 0), false);
        assert!(nudge.ends_with(", past 4h00m nudge timer)"), "{nudge}");
        // Nudged, stalled through one of two check-ins: nothing due yet.
        let one = said(claim(5 * 60 * 60 * 1000, true, 1), false);
        assert!(one.ends_with(", nudged, stalled 1/2 check-ins)"), "{one}");
        // Through both: a reclaim is due.
        let two = said(claim(5 * 60 * 60 * 1000, true, 2), false);
        assert!(two.ends_with(", nudged, stalled 2/2 check-ins) [hub reclaims next]"), "{two}");
        // Idle past the reclaim time: due too, whatever the count.
        let long = said(claim(RECLAIM, true, 0), false);
        assert!(long.ends_with(" [hub reclaims next]"), "{long}");
        // One the sweep skips (Hive's, blocked on an ask, stuck, waiting)
        // is never said due, however long or often it stalled.
        let skipped = said(StalledClaim { sweep_eligible: false, ..claim(RECLAIM, true, 2) }, false);
        assert!(skipped.ends_with(", nudged, stalled 2/2 check-ins)") && !skipped.contains("[hub reclaims next]"), "{skipped}");
        // Nudges off: the idle timer, never a nudge due.
        let off = said(claim(20 * 60 * 1000, false, 0), true);
        assert!(off.ends_with(", within 4h00m idle timer (healthy))"), "{off}");
        let off = said(claim(5 * 60 * 60 * 1000, false, 0), true);
        assert!(off.ends_with(", past 4h00m idle timer)"), "{off}");
        // Messages waiting, its last turn not interrupted: counted within
        // the parentheses, its standing said as before. None: 0 B.
        let queued = said(StalledClaim { queued_count: 2, ..claim(20 * 60 * 1000, false, 0) }, false);
        assert_eq!(queued, below.replace(" left, within", " left, 2 queued, within"));
        assert!(!serde_json::to_string(&claim(1, false, 0)).unwrap().contains("queued"), "0 B when none");
        // Blocked on an ask: which, after what waits; none: 0 B.
        let ask: pill_proto::AskId = "ask_01JD0000000000000000000001".parse().unwrap();
        let blocked = said(StalledClaim { queued_count: 2, blocked_by: Some(ask.clone()), ..claim(20 * 60 * 1000, false, 0) }, false);
        assert_eq!(blocked, below.replace(" left, within 4h00m timer (healthy)", &format!(" left, 2 queued, blocked on `{ask}`")));
        // Past the timer too: none runs on it, so none is said.
        for nudges_off in [false, true] {
            let long = said(StalledClaim { blocked_by: Some(ask.clone()), sweep_eligible: false, ..claim(RECLAIM, false, 0) }, nudges_off);
            assert!(long.ends_with(&format!(" left, blocked on `{ask}`)")) && !long.contains("timer"), "{long}");
        }
        assert!(!serde_json::to_string(&claim(1, false, 0)).unwrap().contains("blocked_by"), "0 B when none");
        // Waiting on purpose: said so with no timer; with an ask that blocks
        // it, that ask alone is. Not waiting: 0 B.
        for nudges_off in [false, true] {
            let waits = StalledClaim { waiting: true, sweep_eligible: false, ..claim(RECLAIM, false, 0) };
            let long = said(waits.clone(), nudges_off);
            assert!(long.ends_with(" left, waiting)"), "{long}");
            let both = said(StalledClaim { blocked_by: Some(ask.clone()), ..waits }, nudges_off);
            assert!(both.ends_with(&format!(" left, blocked on `{ask}`)")), "{both}");
        }
        assert!(!serde_json::to_string(&claim(1, false, 0)).unwrap().contains("waiting"), "0 B when not");
        // Interrupted with messages waiting: said so with why, before what
        // is due, never healthy; no reason known, none said.
        let cut_off = StalledClaim { queued_count: 1, interrupted_ms: Some(87_000), interrupted_reason: Some("no answer".into()), ..claim(RECLAIM, true, 2) };
        let interrupted = said(cut_off.clone(), false);
        assert!(interrupted.ends_with(", nudged, stalled 2/2 check-ins) [1 queued, interrupted 1m27s ago: no answer] [hub reclaims next]"), "{interrupted}");
        let unsaid = said(StalledClaim { interrupted_reason: None, nudged: false, idle_check_ins: 0, idle_ms: Some(87_000), ..cut_off }, false);
        assert!(unsaid.ends_with(" left) [1 queued, interrupted 1m27s ago]"), "{unsaid}");
    }
}

/// What the digest says of a claim whose thread's last turn was interrupted
/// with messages still waiting (its cloud sandbox did not wake for now and
/// the hub tries again), as the record holds it.
#[cfg(test)]
mod interrupted_claim_tests {
    use pill_proto::command::{Command, Envelope};
    use pill_proto::{Actor, HowEnded, Item, ItemId, Millis, Output, Project, ProjectId, ProjectRole, Role, Scope, Thread, ThreadId, ThreadState, TurnOver};
    use serde_json::json;

    use crate::{RecordStore, SqliteStore};

    const CLAIMED: Millis = 2_000;
    const NOW: Millis = CLAIMED + 60 * 60 * 1000;
    const WHY: &str = "resume: boat.dev could not be reached: no answer within 25 s";

    /// A project, another, and in the first an item each of `titles`,
    /// claimed by a workhorse thread of its own with one message waiting.
    fn scene(titles: &[&str]) -> (SqliteStore, ProjectId, ProjectId, Vec<(ItemId, ThreadId)>) {
        let mut store = SqliteStore::in_memory().unwrap();
        let member = Actor::Member { member: store.init("A workspace", "The owner", 1_000).unwrap() };
        let mut sent = 0;
        let mut made = |store: &mut SqliteStore, name: &str, args: serde_json::Value| -> String {
            sent += 1;
            let command: Command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap();
            match store.apply(&Envelope::new(format!("c{sent}"), member.clone(), command), CLAIMED).unwrap_or_else(|e| panic!("{name}: {e:?}")).output {
                Output::Created { row } => row.id.to_string(),
                Output::Filed { item, .. } => item.to_string(),
                _ => String::new(),
            }
        };
        let project = made(&mut store, "project.create", json!({ "name": "Launch" }));
        let other = made(&mut store, "project.create", json!({ "name": "Elsewhere" }));
        let outcome = made(&mut store, "outcome.create", json!({ "project": project, "title": "The kit" }));
        let claims: Vec<(ItemId, ThreadId)> = titles
            .iter()
            .map(|title| {
                let thread = made(&mut store, "thread.create", json!({ "project": project, "title": title }));
                let item = made(&mut store, "item.file", json!({ "outcome": outcome, "title": title, "auto_dispatch": false, "claim": { "thread": thread, "lease": 6 * 60 * 60 * 1000 } }));
                made(&mut store, "thread.send", json!({ "thread": thread, "text": "Check the run" }));
                (item.parse().unwrap(), thread.parse().unwrap())
            })
            .collect();
        let project: ProjectId = project.parse().unwrap();
        let workhorse = store.all::<Role>().unwrap().into_iter().find(|r| r.project_role == Some(ProjectRole::Workhorse) && r.scope == Scope::Project { project: project.clone() }).expect("its workhorse").id;
        store
            .with_ctx(Actor::Hub, CLAIMED, |ctx| {
                for (item, thread) in &claims {
                    let mut row: Thread = ctx.need(thread.as_str())?;
                    assert_eq!(row.queued.len(), 1, "the premise: one message waits");
                    (row.role, row.state) = (Some(workhorse.clone()), ThreadState::Warm);
                    ctx.put(&mut row)?;
                    let row: Item = ctx.need(item.as_str())?;
                    assert_eq!(row.claim.map(|c| c.thread).as_ref(), Some(thread), "the premise: claimed");
                }
                Ok(())
            })
            .unwrap();
        (store, project, other.parse().unwrap(), claims)
    }

    fn over(how: HowEnded, at: Millis) -> Option<TurnOver> {
        Some(TurnOver { turn: "trn_01JD0000000000000000000001".parse().unwrap(), how, reason: Some(WHY.into()), at, tried: Vec::new() })
    }

    /// Named before claims idle far longer, with how many messages wait and
    /// why it was interrupted; never failed nor healthy. With nothing
    /// waiting, or its last turn ended otherwise, none of that is said.
    #[test]
    fn a_check_in_names_a_claim_interrupted_with_messages_waiting_before_idle_ones() {
        let (mut store, project, _, claims) = scene(&["Idle long", "Cut off", "Emptied"]);
        store
            .with_ctx(Actor::Hub, NOW, |ctx| {
                let [(_, idle), (cut, cut_by), (emptied, emptied_by)] = &claims[..] else { unreachable!() };
                let mut row: Thread = ctx.need(idle.as_str())?;
                row.queued.clear();
                ctx.put(&mut row)?;
                let mut row: Thread = ctx.need(emptied_by.as_str())?;
                row.queued.clear();
                row.last_turn = over(HowEnded::Interrupted, NOW - 87_000);
                ctx.put(&mut row)?;
                for state in [ThreadState::Warm, ThreadState::Asleep] {
                    let mut row: Thread = ctx.need(cut_by.as_str())?;
                    (row.state, row.last_turn) = (state, over(HowEnded::Interrupted, NOW - 87_000));
                    ctx.put(&mut row)?;
                    let row: Project = ctx.need(project.as_str())?;
                    let digest = super::digest(ctx, &row, None, None, None, None, false)?;
                    let first = &digest.stalled[0];
                    assert_eq!(&first.item, cut, "before the claims idle longer: {:?}", digest.stalled);
                    assert_eq!((first.failed, first.queued_count, first.interrupted_ms, first.interrupted_reason.as_deref()), (false, 1, Some(87_000), Some(WHY)), "{state:?}");
                    assert_eq!((digest.stalled_count, digest.failed_count), (3, 0));
                    assert!(digest.friction.is_empty(), "a passing retry is no friction: {:?}", digest.friction);
                    let text = super::render(&digest);
                    let line = text.lines().find_map(|l| l.strip_prefix("  Stalled or warm claims, oldest idle first: ")).expect("named");
                    let entry = line.split("; ").next().unwrap();
                    assert!(entry.starts_with("Cut off ") && entry.ends_with(&format!(") [1 queued, interrupted 1m27s ago: {WHY}]")), "{line}");
                    assert!(!entry.contains("(healthy)"), "{entry}");
                    assert_eq!(line.matches("(healthy)").count(), 2, "the others as before: {line}");
                    let rest = digest.stalled.iter().find(|s| &s.item == emptied).expect("named");
                    assert_eq!((rest.queued_count, rest.interrupted_ms, rest.interrupted_reason.as_deref()), (0, None, None), "nothing waits: nothing said");
                    assert!(!serde_json::to_string(rest).unwrap().contains("interrupted"), "0 B when unset");
                    // A reader told why in other words reads those alone, in
                    // the digest and in its text.
                    let why = |wrong: super::WentWrong<'_>| matches!(wrong, super::WentWrong::Turn(thread) if thread.id == *cut_by).then(|| "withheld".to_owned());
                    let told = super::digest_filtered(ctx, &row, None, None, None, None, None, None, Some(&why), None, false)?;
                    assert_eq!(told.stalled[0].interrupted_reason.as_deref(), Some("withheld"), "{state:?}");
                    let text = super::render(&told);
                    assert!(text.contains("interrupted 1m27s ago: withheld]") && !text.contains(WHY), "{text}");
                }
                // Ended otherwise: the messages counted, no interruption.
                for how in [HowEnded::Completed, HowEnded::Failed] {
                    let mut row: Thread = ctx.need(cut_by.as_str())?;
                    row.last_turn = over(how, NOW - 87_000);
                    ctx.put(&mut row)?;
                    let row: Project = ctx.need(project.as_str())?;
                    let digest = super::digest(ctx, &row, None, None, None, None, false)?;
                    let said = digest.stalled.iter().find(|s| &s.item == cut).expect("named");
                    assert_eq!((said.failed, said.queued_count, said.interrupted_ms, said.interrupted_reason.as_deref()), (how == HowEnded::Failed, 1, None, None), "{how:?}");
                }
                Ok(())
            })
            .unwrap();
    }

    /// Another thread's ask for the member holds a claim back from the idle
    /// sweep, but a dead one only until `failed_reclaim_mins` after its
    /// thread failed: the digest takes it as one the sweep may take back
    /// just as the sweep does. One whose own thread has the open ask stays
    /// held, dead or not. The text never says it of a failed claim, so the
    /// field is read itself.
    #[test]
    fn a_check_in_and_the_sweep_agree_on_a_dead_claim_an_ask_holds() {
        const MINUTE: Millis = 60_000;
        for off in [false, true] {
            let (mut store, project, _, claims) = scene(&["Dead", "Well", "Asker"]);
            let asker = claims[2].1.clone();
            let workhorse = store.all::<Role>().unwrap().into_iter().find(|r| r.project_role == Some(ProjectRole::Workhorse) && r.scope == Scope::Project { project: project.clone() }).expect("its workhorse").id;
            let owner = store.all::<pill_proto::Member>().unwrap().remove(0).id;
            for (at, (item, _)) in claims[..2].iter().enumerate() {
                let mut part = pill_proto::PartKind::Approve.example();
                part["id"] = "p1".into();
                let args = json!({ "thread": asker, "to": owner, "title": "May we print?", "item": item, "blocking": true, "parts": [part], "context": "A thread asks so its work can go on: this ask is a test fixture." });
                let command: Command = serde_json::from_value(json!({ "name": "ask.raise", "args": args })).unwrap();
                store.apply(&Envelope::new(format!("ask{at}"), Actor::Thread { thread: asker.clone() }, command), CLAIMED).unwrap();
            }
            let asks = store.all::<pill_proto::Ask>().unwrap();
            assert!(asks.len() == 2 && asks.iter().all(|a| a.blocking && a.for_hive.is_none()), "the premise: two for the member: {asks:?}");
            store
                .with_ctx(Actor::Hub, NOW, |ctx| {
                    let mut row: Project = ctx.need(project.as_str())?;
                    row.check_in_policy.failed_reclaim_mins = Some(if off { 0 } else { 30 });
                    ctx.put(&mut row)?;
                    // The asker's own claim is as dead as the first. Workers
                    // all, set here as `with_ctx` keeps nothing it wrote: a
                    // claim of Hive's own thread is never swept.
                    for (at, (_, thread)) in claims.iter().enumerate() {
                        let mut row: Thread = ctx.need(thread.as_str())?;
                        (row.role, row.state) = (Some(workhorse.clone()), ThreadState::Warm);
                        if at != 1 {
                            row.last_turn = over(HowEnded::Failed, NOW);
                        }
                        ctx.put(&mut row)?;
                        assert!(!crate::check_in_ops::hives_own(ctx, &row)?, "the premise: a worker");
                    }
                    for (mins, due) in [(29, false), (30, !off)] {
                        ctx.now = NOW + mins * MINUTE;
                        let row: Project = ctx.need(project.as_str())?;
                        let digest = super::digest(ctx, &row, None, None, None, None, false)?;
                        let said = |at: usize| digest.stalled.iter().find(|s| s.item == claims[at].0).map(|s| (s.failed, s.sweep_eligible)).expect("named");
                        assert_eq!([said(0), said(1), said(2)], [(true, due), (false, false), (true, false)], "off {off}, {mins}m");
                        crate::check_in_ops::sweep_idle_claims(ctx)?;
                        for (at, taken) in [due, false, false].into_iter().enumerate() {
                            let item: Item = ctx.need(claims[at].0.as_str())?;
                            assert_eq!(item.claim.is_none(), taken, "off {off}, {mins}m: {}", item.title);
                        }
                    }
                    Ok(())
                })
                .unwrap();
        }
    }

    /// A claim the project does not govern (its thread another project's)
    /// says nothing of its thread's queue nor of its interrupted turn.
    #[test]
    fn a_check_in_says_nothing_of_an_ungoverned_claims_queue_or_interruption() {
        let (mut store, project, other, claims) = scene(&["Cut off"]);
        store
            .with_ctx(Actor::Hub, NOW, |ctx| {
                let mut row: Thread = ctx.need(claims[0].1.as_str())?;
                (row.project, row.last_turn) = (Some(other.clone()), over(HowEnded::Interrupted, NOW - 87_000));
                ctx.put(&mut row)?;
                let row: Project = ctx.need(project.as_str())?;
                let digest = super::digest(ctx, &row, None, None, None, None, false)?;
                let said = &digest.stalled[0];
                assert!(said.ungoverned, "the premise: another project's thread: {said:?}");
                assert_eq!((said.queued_count, said.interrupted_ms, said.interrupted_reason.as_deref()), (0, None, None));
                let (json, text) = (serde_json::to_string(said).unwrap(), super::render(&digest));
                assert!(!json.contains("queued") && !json.contains("interrupted"), "{json}");
                assert!(!text.contains("interrupted") && !text.contains(WHY), "{text}");
                Ok(())
            })
            .unwrap();
    }
}

/// The check-in's reads of the history after a revision (`failed_turns`,
/// `done_by`, `item_events`) walk `events_rev` from that revision on,
/// never every event the record ever kept: on a live hub's record
/// (millions of events) each was a full scan of `events` (or of every item
/// event, down `events_row`) on the writer, seconds a turn end. Held to
/// that before and after `ANALYZE`, and to the same events as before.
#[cfg(test)]
mod events_index_tests {
    use pill_proto::{Actor, EventKind, Revision, RowKind, ThreadId};
    use rusqlite::types::Value as Sql;
    use rusqlite::Connection;

    use super::{item_events_sql, CLAIM_MOVES, DONE_BY_WHERE, FAILED_TURNS_WHERE, NEWEST_CLAIM_MOVE};
    use crate::store::{events_since_where_sql, read_events_since, read_events_since_where};

    const PROJECT: &str = "prj_01JD0000000000000000000001";
    const OTHER: &str = "prj_01JD0000000000000000000002";
    const REVS: i64 = 1_500;

    fn thread(n: i64) -> ThreadId {
        format!("thr_01JD00000000000000000000{:02}", n % 4).parse().unwrap()
    }

    fn item(n: i64) -> String {
        format!("itm_01JD0000000000000000{:06}", n % 200)
    }

    /// A long history: every revision a change of several events (a turn
    /// ended, failed or not, an item's event of one of the delta's kinds or
    /// another, an ask's), by threads and by the hub, over 200 items of two
    /// projects.
    fn seed(conn: &Connection) {
        let items = crate::schema::table(RowKind::Item);
        for n in 0..200 {
            let project = if n % 3 == 0 { OTHER } else { PROJECT };
            conn.execute(&format!("INSERT INTO {items} (id, rev, created_rev, body, project, state) VALUES (?1, 1, 1, '{{}}', ?2, 'ready')"), rusqlite::params![item(n), project]).unwrap();
        }
        let hub = serde_json::to_string(&Actor::Hub).unwrap();
        let mut insert = conn
            .prepare("INSERT INTO events (seq, rev, at, actor, cause, kind, row_kind, row_id, detail) VALUES (?1, ?2, ?3, ?4, NULL, ?5, ?6, ?7, ?8)")
            .unwrap();
        let mut seq = 0_i64;
        let item_kinds = [EventKind::ItemLeaseLapsed, EventKind::ItemClaimReclaimed, EventKind::ItemStuck, EventKind::ItemClaimed, EventKind::ItemFiled, EventKind::ItemClosed];
        for rev in 1..=REVS {
            let by = serde_json::to_string(&Actor::Thread { thread: thread(rev) }).unwrap();
            let how = if rev % 7 == 0 { "failed" } else { "done" };
            let mut put = |actor: &str, kind: EventKind, row_kind: RowKind, row_id: String, detail: serde_json::Value| {
                seq += 1;
                insert.execute(rusqlite::params![seq, rev, rev * 1_000, actor, kind.as_str(), row_kind.as_str(), row_id, detail.to_string()]).unwrap();
            };
            put(&by, EventKind::TurnEnded, RowKind::Thread, thread(rev).to_string(), serde_json::json!({ "how": how }));
            put(&by, item_kinds[(rev % 6) as usize], RowKind::Item, item(rev), serde_json::json!({}));
            if rev % 2 == 0 {
                put(&hub, item_kinds[(rev % 5) as usize], RowKind::Item, item(rev * 7), serde_json::json!({}));
            }
            if rev % 3 == 0 {
                put(&by, EventKind::AskRaised, RowKind::Ask, format!("ask_01JD0000000000000000{rev:06}"), serde_json::json!({}));
            }
        }
    }

    /// SQLite's plan for `sql` with these values bound (so an analyzed
    /// record plans for them, as it does live), one step a line.
    fn plan(conn: &Connection, sql: &str, values: &[Sql]) -> Vec<String> {
        let mut stmt = conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
        stmt.query_map(rusqlite::params_from_iter(values.iter()), |row| row.get::<_, String>(3)).unwrap().collect::<Result<Vec<_>, _>>().unwrap()
    }

    /// A walk of `events_rev` from the revision on (as `table`, `events` or
    /// its alias): no scan of the events, no sort of them, and nothing read
    /// down `events_row` by its row kind alone.
    fn walks_the_revision_index(what: &str, steps: &[String], table: &str) {
        let all = steps.join("; ");
        eprintln!("{what}: {all}");
        assert!(steps.iter().any(|s| s.starts_with(&format!("SEARCH {table} USING INDEX events_rev (rev>?)"))), "{what}: {all}");
        assert!(!steps.iter().any(|s| s.starts_with(&format!("SCAN {table}"))), "{what}: {all}");
        assert!(!all.contains("events_row"), "{what}: {all}");
    }

    fn the_three_plans(conn: &Connection, since: i64) {
        let thread = Sql::Text(thread(1).to_string());
        let turn_ended = Sql::Text(EventKind::TurnEnded.as_str().to_owned());
        let failed = plan(conn, &events_since_where_sql(FAILED_TURNS_WHERE), &[Sql::Integer(since), turn_ended]);
        walks_the_revision_index("failed_turns", &failed, "events");
        assert!(!failed.join("; ").contains("TEMP B-TREE"), "failed_turns: {failed:?}");
        let done = plan(conn, &events_since_where_sql(DONE_BY_WHERE), &[Sql::Integer(since), thread]);
        walks_the_revision_index("done_by", &done, "events");
        assert!(!done.join("; ").contains("TEMP B-TREE"), "done_by: {done:?}");
        let sql = item_events_sql(&[EventKind::ItemLeaseLapsed, EventKind::ItemClaimReclaimed, EventKind::ItemStuck]);
        let items = plan(conn, &sql, &[Sql::Integer(since), Sql::Text(RowKind::Item.as_str().to_owned()), Sql::Text(PROJECT.to_owned())]);
        walks_the_revision_index("item_events", &items, "e");
        // The events lead; each item is found by its id.
        assert!(items.iter().position(|s| s.starts_with("SEARCH e ")) < items.iter().position(|s| s.starts_with("SEARCH i ")), "item_events: {items:?}");
        assert!(items.iter().any(|s| s.starts_with("SEARCH i USING PRIMARY KEY (id=?)")), "item_events: {items:?}");
        assert!(!items.iter().any(|s| s.starts_with("SCAN i")), "item_events: {items:?}");
    }

    #[test]
    fn the_check_in_reads_walk_the_revision_index_before_and_after_analyze() {
        let mut store = crate::SqliteStore::in_memory().unwrap();
        store
            .with_ctx(Actor::Hub, 1_000, |ctx| {
                seed(ctx.conn);
                // Without statistics (as every live record runs), from a
                // recent revision and from the start.
                for since in [REVS - 20, 0] {
                    the_three_plans(ctx.conn, since);
                }
                ctx.conn.execute_batch("ANALYZE").unwrap();
                // With them: SQLite plans for the revision bound.
                // SQLite planner canary: `REVS / 2` (half the history) is where a newer planner could flip to scan + sort.
                for since in [REVS - 20, REVS - 1, REVS / 2] {
                    the_three_plans(ctx.conn, since);
                }
                Ok(())
            })
            .unwrap();
    }

    /// An item's newest claim move is read down its own history, newest first
    /// (`events_row`), before and after ANALYZE: neither the record's whole
    /// history nor a sort of the item's.
    #[test]
    fn an_items_newest_claim_move_is_read_down_its_own_history() {
        let mut store = crate::SqliteStore::in_memory().unwrap();
        store
            .with_ctx(Actor::Hub, 1_000, |ctx| {
                seed(ctx.conn);
                let mut values = vec![Sql::Text(RowKind::Item.as_str().to_owned()), Sql::Text(item(1))];
                values.extend(CLAIM_MOVES.map(|kind| Sql::Text(kind.as_str().to_owned())));
                values.push(Sql::Integer(1_000));
                let reads_its_row = || {
                    let steps = plan(ctx.conn, NEWEST_CLAIM_MOVE, &values);
                    assert!(matches!(steps.as_slice(), [one] if one.starts_with("SEARCH events USING INDEX events_row (row_kind=? AND row_id=?")), "{steps:?}");
                };
                reads_its_row();
                ctx.conn.execute_batch("ANALYZE").unwrap();
                reads_its_row();
                Ok(())
            })
            .unwrap();
    }

    /// What they read before, `ORDER BY seq` and an ungoverned join, is the
    /// scan this replaces: kept here so the trap stays named.
    // SQLite planner canary: if an upgrade stops scanning here, the trap (not this fix) changed.
    #[test]
    fn the_old_reads_scanned_the_history() {
        let mut store = crate::SqliteStore::in_memory().unwrap();
        store
            .with_ctx(Actor::Hub, 1_000, |ctx| {
                seed(ctx.conn);
                let old = "SELECT seq, rev, at, actor, cause, kind, row_kind, row_id, detail FROM events WHERE rev > ? AND json_extract(actor, '$.thread') = ? ORDER BY seq";
                let steps = plan(ctx.conn, old, &[Sql::Integer(REVS - 20), Sql::Text(thread(1).to_string())]);
                eprintln!("done_by before: {}", steps.join("; "));
                assert!(steps.iter().any(|s| s.starts_with("SCAN events")), "{steps:?}");
                Ok(())
            })
            .unwrap();
    }

    /// The same events as the reads they replace, in the same order (`seq`'s,
    /// many to a revision), from the start, the middle and the end.
    #[test]
    fn the_reads_hold_the_same_events_as_before() {
        let mut store = crate::SqliteStore::in_memory().unwrap();
        store
            .with_ctx(Actor::Hub, 1_000, |ctx| {
                seed(ctx.conn);
                let all = read_events_since(ctx.conn, Revision::ZERO).unwrap();
                assert!(all.windows(2).all(|w| w[0].seq < w[1].seq));
                for since in [0, 1, REVS / 2, REVS - 1, REVS] {
                    let from = Revision(since as u64);
                    let seqs = |events: Vec<pill_proto::Event>| events.into_iter().map(|e| e.seq).collect::<Vec<_>>();

                    let failed = read_events_since_where(ctx.conn, from, FAILED_TURNS_WHERE, &[Sql::Text(EventKind::TurnEnded.as_str().to_owned())]).unwrap();
                    let want: Vec<u64> = all.iter().filter(|e| e.rev > from && e.kind == EventKind::TurnEnded && e.detail["how"] == "failed").map(|e| e.seq).collect();
                    assert_eq!(seqs(failed), want, "failed turns after {since}");

                    let by = thread(1);
                    let done = read_events_since_where(ctx.conn, from, DONE_BY_WHERE, &[Sql::Text(by.to_string())]).unwrap();
                    let want: Vec<u64> = all.iter().filter(|e| e.rev > from && e.actor == Actor::Thread { thread: by.clone() }).map(|e| e.seq).collect();
                    assert_eq!(seqs(done), want, "done by after {since}");

                    let kinds = [EventKind::ItemLeaseLapsed, EventKind::ItemClaimReclaimed, EventKind::ItemStuck];
                    let rows = |sql: &str| {
                        let mut stmt = ctx.conn.prepare(sql).unwrap();
                        let mut got: Vec<(String, String)> = stmt
                            .query_map(rusqlite::params![since, RowKind::Item.as_str(), PROJECT], |r| Ok((r.get(0)?, r.get(1)?)))
                            .unwrap()
                            .collect::<Result<_, _>>()
                            .unwrap();
                        got.sort();
                        got
                    };
                    let before = format!(
                        "SELECT DISTINCT e.kind, e.row_id FROM events e JOIN {} i ON i.id = e.row_id WHERE e.rev > ?1 AND e.row_kind = ?2 AND e.kind IN ('item.lease_lapsed', 'item.claim_reclaimed', 'item.stuck') AND i.project = ?3",
                        crate::schema::table(RowKind::Item)
                    );
                    let now = rows(&item_events_sql(&kinds));
                    assert_eq!(now, rows(&before), "item events after {since}");
                    if since < REVS - 10 {
                        assert!(!now.is_empty(), "item events after {since}");
                    }
                }
                Ok(())
            })
            .unwrap();
    }
}

#[cfg(test)]
mod member_discussion_tests {
    //! A discussion said to run with no turn runs nothing: it is never left
    //! out of the member discussions as under way.

    use pill_proto::command::*;
    use pill_proto::*;
    use serde_json::json;

    use crate::{RecordStore, SqliteStore};

    #[test]
    fn a_discussion_said_to_run_with_no_turn_is_no_turn_under_way() {
        let mut store = SqliteStore::in_memory().unwrap();
        let owner = store.init("A workspace", "The owner", 1).unwrap();
        let member = Actor::Member { member: owner.clone() };
        let mut n = 0;
        let mut apply = |store: &mut SqliteStore, command: serde_json::Value| {
            n += 1;
            let command: Command = serde_json::from_value(command).unwrap();
            match store.apply(&Envelope::new(format!("c{n}"), member.clone(), command), 1).unwrap_or_else(|why| panic!("{why:?}")).output {
                Output::Created { row } => row.id,
                other => panic!("{other:?}"),
            }
        };
        let project: ProjectId = apply(&mut store, json!({ "name": "project.create", "args": { "name": "Office" } })).parse().unwrap();
        let thread: ThreadId = apply(&mut store, json!({ "name": "thread.create", "args": { "project": project, "title": "Venue" } })).parse().unwrap();
        store
            .in_test_ctx(member.clone(), |ctx| {
                let mut row: Thread = ctx.need(thread.as_str())?;
                row.state = ThreadState::Running;
                row.turn = None;
                row.turn_by = Some(member.clone());
                row.queued.clear();
                row.last_member_at = Some(500);
                ctx.put(&mut row)?;
                let found = super::member_discussions(ctx, &project, 0, &[], None)?;
                assert_eq!((found.named, found.count), (vec![format!("Venue `{thread}`")], 1), "a turn of nothing is not under way");
                // A member's turn that runs is under way: said once it ends.
                row.turn = Some("trn_01JD0000000000000000000001".parse().unwrap());
                ctx.put(&mut row)?;
                let found = super::member_discussions(ctx, &project, 0, &[], None)?;
                assert!(found.named.is_empty() && found.count == 0, "{:?}", found.named);
                assert!(found.at_work.is_empty(), "never carried before: its turn's end names it");
                // Carried before, it is kept; but never one the reader no
                // longer sees, which would only take a place.
                let carried = [thread.clone()];
                let found = super::member_discussions(ctx, &project, 0, &carried, None)?;
                assert_eq!((found.count, found.at_work.as_slice()), (0, carried.as_slice()));
                let unseen = |_: &ThreadId| false;
                let found = super::member_discussions(ctx, &project, 0, &carried, Some(&unseen))?;
                assert!(found.count == 0 && found.at_work.is_empty(), "{:?}", found.at_work);
                Ok(())
            })
            .unwrap();
    }

    fn threads(n: usize) -> Vec<ThreadId> {
        let mut ids = IdGen::new();
        (0..n).map(|_| ids.id(1)).collect()
    }

    /// What the digest had no room to say is carried, read off the
    /// discussions' own line: another section saying the same words is no
    /// check-in told that a discussion settled.
    #[test]
    fn a_discussion_the_digest_cut_is_carried_whatever_another_section_says() {
        use super::{render, CheckInDigest, DIGEST_MOST_BYTES};
        let ids = threads(6);
        let digest_of = |words: usize| {
            let named: Vec<String> = ids.iter().map(|id| format!("{} `{id}`", "x".repeat(words))).collect();
            CheckInDigest { friction: vec![named[5].clone()], member_discussions: named, member_discussions_count: 6, discussion_ids: ids.clone(), discussions_at_work: vec![ids[1].clone()], ..CheckInDigest::default() }
        };
        let roomy = digest_of(20);
        let text = render(&roomy);
        assert!(roomy.member_discussions.iter().all(|entry| text.contains(entry)), "the premise: all said: {text}");
        assert_eq!(roomy.carried_after(&text, &ids), [ids[1].clone()], "only the one still at work");

        let tight = digest_of(1_100);
        let text = render(&tight);
        assert!(text.len() <= DIGEST_MOST_BYTES, "{}", text.len());
        let line = text.lines().find(|l| l.starts_with(&format!("  {}: ", super::MEMBER_DISCUSSIONS_LABEL))).expect("their line");
        let said = tight.member_discussions.iter().filter(|entry| line.contains(entry.as_str())).count();
        assert!((2..6).contains(&said), "the premise: some cut, the one at work said: {said}");
        assert!(text.contains(&tight.member_discussions[5]), "the premise: another section says the last");
        let expected: Vec<ThreadId> = std::iter::once(&ids[1]).chain(&ids[said..]).cloned().collect();
        assert_eq!(tight.carried_after(&text, &[]), expected);
        // Told nothing at all: all are carried.
        assert_eq!(tight.carried_after("", &ids), [&ids[1], &ids[0], &ids[2], &ids[3], &ids[4], &ids[5]].map(Clone::clone));
    }

    /// At most [`super::AT_WORK_MOST`] are carried, and a burst of newer ones
    /// at work never pushes out one carried already.
    #[test]
    fn a_burst_of_newer_discussions_never_pushes_out_one_carried() {
        let ids = threads(43);
        let (fresh, carried) = ids.split_at(40);
        let digest = super::CheckInDigest { discussions_at_work: ids.clone(), ..Default::default() };
        let kept = digest.carried_after("", carried);
        assert_eq!(kept.len(), super::AT_WORK_MOST);
        assert_eq!((&kept[..3], &kept[3..]), (carried, &fresh[..super::AT_WORK_MOST - 3]));
    }

    /// A check-in whose digest could not be counted still names what is due
    /// a refresh, as the digest does: they may be all that woke it.
    #[test]
    fn asks_to_refresh_are_named_without_a_digest() {
        let mut store = SqliteStore::in_memory().unwrap();
        let owner = store.init("A workspace", "The owner", 1).unwrap();
        let member = Actor::Member { member: owner };
        let mut sent = 0;
        let mut apply = |store: &mut SqliteStore, by: &Actor, name: &str, args: serde_json::Value| {
            sent += 1;
            let command: Command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap();
            store.apply(&Envelope::new(format!("c{sent}"), by.clone(), command), 1).unwrap().output
        };
        let row = |output: Output| match output {
            Output::Created { row } => row.id,
            other => panic!("{other:?}"),
        };
        let project = row(apply(&mut store, &member, "project.create", json!({ "name": "Office" })));
        let thread = row(apply(&mut store, &member, "thread.create", json!({ "project": project, "title": "Hive" })));
        let mut part = PartKind::Approve.example();
        part["id"] = "p1".into();
        let asker = Actor::Thread { thread: thread.parse().unwrap() };
        apply(&mut store, &asker, "ask.raise", json!({ "thread": thread, "title": "May we print?", "parts": [part], "context": "A thread asks so its work can go on: this ask is a test fixture." }));
        store
            .in_test_ctx(member, |ctx| {
                let row: Project = ctx.need(&project)?;
                assert_eq!(super::refresh_alone(ctx, &row)?, (None, super::Refreshed::default()), "not due yet");
                ctx.now = 1 + super::ASK_REFRESH_AGE_MS;
                let (line, named) = super::refresh_alone(ctx, &row)?;
                let line = line.expect("due");
                assert!(named.asks.len() == 1 && !named.left, "{named:?}");
                assert_eq!(line, format!("{}: `{}` 12h00m old: May we print?", super::ASKS_TO_REFRESH_LABEL, named.asks[0]));
                Ok(())
            })
            .unwrap();
    }

    /// A retry carries what the failed check-in was to name, first, and what
    /// that one kept, together no more than a check-in carries.
    #[test]
    fn a_retry_carries_no_more_than_a_check_in_does() {
        let mut store = SqliteStore::in_memory().unwrap();
        let owner = store.init("A workspace", "The owner", 1).unwrap();
        let member = Actor::Member { member: owner };
        let create: Command = serde_json::from_value(json!({ "name": "project.create", "args": { "name": "Office" } })).unwrap();
        let project = match store.apply(&Envelope::new("c1".to_owned(), member.clone(), create), 1).unwrap().output {
            Output::Created { row } => row.id,
            other => panic!("{other:?}"),
        };
        let most = super::AT_WORK_MOST;
        let ids = threads(2 * most + 1);
        store
            .in_test_ctx(member, |ctx| {
                let opened = |ctx: &crate::ctx::Ctx, kept: &[ThreadId], failed: &[ThreadId], count_down: bool| -> crate::ctx::R<Vec<ThreadId>> {
                    let mut row: Project = ctx.need(&project)?;
                    row.check_in_at_work = kept.to_vec();
                    row.periodic_pending = Some(PendingPeriodic { thread: ids[2 * most].clone(), since: None, since_at: None, failed: true, horizon_due: false, horizon_since: None, at_work: failed.to_vec(), asks_to_refresh: Vec::new() });
                    super::opened_row(ctx, row, count_down, true).map(|(row, _, _)| row.check_in_at_work)
                };
                assert_eq!(opened(ctx, &ids[1..3], &ids[..2], false)?, &ids[..3], "each once");
                assert_eq!(opened(ctx, &ids[most..2 * most], &ids[..most], false)?, &ids[..most], "cut to the most, the older first");
                assert_eq!(opened(ctx, &ids[1..3], &ids[..2], true)?, &ids[1..3], "no retry: as it was");
                Ok(())
            })
            .unwrap();
    }
}

/// A hold whose `release_item` closed where the close could not end it
/// (held from the work then) ends as the next periodic check-in opens, and
/// its item is no longer counted as shown (`check_in_shown`); one whose
/// `release_item` was dropped ends nothing and stays as it was.
#[cfg(test)]
mod release_prune_tests {
    use pill_proto::command::{Command, Envelope};
    use pill_proto::{Actor, Item, ItemId, ItemState, Output, Project, ProjectId};
    use serde_json::json;

    use crate::RecordStore;

    #[test]
    fn a_closed_release_item_ends_its_hold_and_unshows_its_item_as_the_periodic_check_in_opens() {
        let mut store = crate::SqliteStore::in_memory().unwrap();
        let owner = store.init("A workspace", "The owner", 1_000).unwrap();
        let member = Actor::Member { member: owner };
        let mut sent = 0;
        let mut ok = |store: &mut crate::SqliteStore, name: &str, args: serde_json::Value| -> String {
            sent += 1;
            let command: Command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap();
            let applied = store.apply(&Envelope::new(format!("c{sent}"), member.clone(), command), 2_000).unwrap_or_else(|e| panic!("{name}: {e} ({e:?})"));
            match applied.output {
                Output::Created { row } => row.id.to_string(),
                Output::Filed { item, .. } => item.to_string(),
                _ => String::new(),
            }
        };
        let project = ok(&mut store, "project.create", json!({ "name": "Launch" }));
        let outcome = ok(&mut store, "outcome.create", json!({ "project": project, "title": "The kit" }));
        let file = |title: &str| json!({ "outcome": outcome, "title": title, "auto_dispatch": false });
        let closed_held: ItemId = ok(&mut store, "item.file", file("Print the kit")).parse().unwrap();
        let dropped_held: ItemId = ok(&mut store, "item.file", file("Ship the kit")).parse().unwrap();
        let closes: ItemId = ok(&mut store, "item.file", file("Book the venue")).parse().unwrap();
        let drops: ItemId = ok(&mut store, "item.file", file("Hire a band")).parse().unwrap();
        for (held, release) in [(&closed_held, &closes), (&dropped_held, &drops)] {
            ok(
                &mut store,
                "project.set_check_in_ledger",
                json!({ "project": project, "upsert_holds": [{ "item": held, "reason": "it waits on another item", "recheck_condition": "that item closes", "release_item": release }] }),
            );
        }
        let project: ProjectId = project.parse().unwrap();

        store
            .with_ctx(Actor::Hub, 3_000, |ctx| {
                // Settled where no close or drop could end a hold, both items
                // shown to the last check-in.
                for (id, state) in [(&closes, ItemState::Closed), (&drops, ItemState::Dropped)] {
                    let mut item: Item = ctx.need(id.as_str())?;
                    item.state = state;
                    ctx.put(&mut item)?;
                }
                let mut row: Project = ctx.need(project.as_str())?;
                assert_eq!(row.check_in_ledger.holds.len(), 2, "the premise: both held");
                row.check_in_shown = vec![closed_held.clone(), dropped_held.clone()];
                ctx.put(&mut row)?;

                super::open_periodic_with(ctx, &project, true, false)?;
                let row: Project = ctx.need(project.as_str())?;
                let held: Vec<ItemId> = row.check_in_ledger.holds.iter().map(|h| h.item.clone()).collect();
                assert_eq!(held, std::slice::from_ref(&dropped_held), "only the closed release item's hold ends");
                assert_eq!(row.check_in_shown, std::slice::from_ref(&dropped_held), "its item is no longer shown; the other stays");
                Ok(())
            })
            .unwrap();
    }
}

/// What [`ordered_ready`] and the counts make of items as the record holds
/// them, set here as no command leaves them for long.
#[cfg(test)]
mod ready_order_tests {
    use std::collections::HashMap;

    use pill_proto::command::{Command, Envelope};
    use pill_proto::{Actor, Holder, HowEnded, Item, ItemId, ItemState, Output, Project, ProjectId, ProjectRole, Role, RoleId, RowKind, Scope, Thread, ThreadId, ThreadState, TurnOver};
    use serde_json::json;

    use crate::{RecordStore, SqliteStore};

    /// A project with an outcome's items filed by the member, held for no
    /// role and off for the hub, in rank order; and its workhorse.
    fn scene(titles: &[&str]) -> (SqliteStore, ProjectId, RoleId, Vec<ItemId>) {
        let mut store = SqliteStore::in_memory().unwrap();
        let member = Actor::Member { member: store.init("A workspace", "The owner", 1_000).unwrap() };
        let mut sent = 0;
        let mut made = |store: &mut SqliteStore, name: &str, args: serde_json::Value| -> String {
            sent += 1;
            let command: Command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap();
            match store.apply(&Envelope::new(format!("c{sent}"), member.clone(), command), 2_000).unwrap_or_else(|e| panic!("{name}: {e:?}")).output {
                Output::Created { row } => row.id.to_string(),
                Output::Filed { item, .. } => item.to_string(),
                other => panic!("{name} gave {other:?}"),
            }
        };
        let project = made(&mut store, "project.create", json!({ "name": "Launch" }));
        let outcome = made(&mut store, "outcome.create", json!({ "project": project, "title": "The kit" }));
        let items = titles.iter().map(|title| made(&mut store, "item.file", json!({ "outcome": outcome, "title": title, "auto_dispatch": false })).parse().unwrap()).collect();
        let project: ProjectId = project.parse().unwrap();
        let workhorse = store.all::<Role>().unwrap().into_iter().find(|r| r.project_role == Some(ProjectRole::Workhorse) && r.scope == Scope::Project { project: project.clone() }).expect("its workhorse").id;
        (store, project, workhorse, items)
    }

    /// A note on an item the hub starts itself holds nothing back: it is
    /// placeable, in its role's count too; off for the hub, or its note
    /// blank, it is as its note says.
    #[test]
    fn a_note_demotes_only_an_item_the_hub_does_not_start() {
        let (mut store, project, workhorse, items) = scene(&["Fix the two nits"]);
        store
            .with_ctx(Actor::Hub, 3_000, |ctx| {
                for (auto_dispatch, note, tag, counts) in [
                    (true, "Fix the two nits", "auto_dispatch", (1, 0)),
                    (false, "Fix the two nits", "held_for_hive", (0, 1)),
                    (false, " \n ", "held_for_hive", (1, 0)),
                ] {
                    let mut item: Item = ctx.need(items[0].as_str())?;
                    (item.auto_dispatch, item.held_note, item.placing) = (auto_dispatch, Some(note.into()), None);
                    item.holder = Holder::Agent { role: Some(workhorse.clone()) };
                    ctx.put(&mut item)?;
                    let row: Project = ctx.need(project.as_str())?;
                    let digest = super::digest(ctx, &row, None, None, None, None, false)?;
                    assert_eq!(digest.ready.iter().map(|r| r.tag).collect::<Vec<_>>(), [tag], "{note:?}");
                    assert_eq!((digest.ready_actionable_count, digest.ready_noted_count), counts, "{tag} {note:?}");
                    let room = digest.roles.iter().find(|r| r.role == workhorse).unwrap();
                    assert_eq!((room.ready, room.actionable as usize), (1, counts.0), "{tag} {note:?}");
                    assert_eq!(super::render(&digest).contains("(noted: "), counts.1 > 0, "{tag} {note:?}");
                }
                Ok(())
            })
            .unwrap();
    }

    /// A settled item a thread owes whose row does not read is not seen:
    /// it is not counted under its outcome, and stops neither the digest's
    /// read of what is ready to close nor the tick's
    /// (`hub::outcome_ready_since`, asked of every idle project).
    #[test]
    fn a_settled_item_that_does_not_read_holds_up_no_outcome() {
        let (mut store, project, _, items) = scene(&["Print the kit", "Damaged"]);
        store
            .with_ctx(Actor::Hub, 3_000, |ctx| {
                for (at, id) in items.iter().enumerate() {
                    let mut item: Item = ctx.need(id.as_str())?;
                    item.state = pill_proto::ItemState::Closed;
                    item.thread = (at == 1).then(|| "thr_01JD0000000000000000000009".parse().unwrap());
                    ctx.put(&mut item)?;
                }
                let ready = |ctx: &crate::ctx::Ctx| -> crate::ctx::R<Vec<usize>> {
                    Ok(super::ready_outcomes(ctx, &project, None, &mut super::BehindSight::new(&project, None))?.iter().map(|o| o.closed_items).collect())
                };
                assert_eq!(ready(ctx)?, [2], "the premise: both read");
                assert_eq!(ctx.conn.execute("UPDATE r_item SET body = '{}' WHERE id = ?1", [items[1].as_str()])?, 1);
                assert!(ctx.get::<Item>(items[1].as_str()).is_err(), "the premise: it does not read");
                assert_eq!(ready(ctx)?, [1], "only the one that reads counts");
                assert!(crate::hub::outcome_ready_since(ctx, &project, None)?, "the tick goes on, the outcome ready");
                Ok(())
            })
            .unwrap();
    }

    /// A thread of the scene's project.
    fn thread_of(store: &mut SqliteStore, project: &ProjectId) -> ThreadId {
        let member = store.all::<pill_proto::Member>().unwrap().remove(0).id;
        let command: Command = serde_json::from_value(json!({ "name": "thread.create", "args": { "project": project, "title": "Port the crate" } })).unwrap();
        match store.apply(&Envelope::new("port", Actor::Member { member }, command), 2_000).unwrap().output {
            Output::Created { row } => row.id.parse().unwrap(),
            other => panic!("{other:?}"),
        }
    }

    /// It, as a worker whose turn completed at 2_500, a member having
    /// written in it: settled, with nothing left of it.
    fn settled(ctx: &mut crate::ctx::Ctx, thread: &ThreadId, workhorse: &RoleId) -> crate::ctx::R<Thread> {
        let mut thread: Thread = ctx.need(thread.as_str())?;
        (thread.role, thread.state, thread.last_member_at) = (Some(workhorse.clone()), ThreadState::Warm, Some(2_400));
        thread.last_turn = Some(TurnOver { turn: "trn_01JD0000000000000000000001".parse().unwrap(), how: HowEnded::Completed, reason: None, at: 2_500, tried: Vec::new() });
        ctx.put(&mut thread)?;
        Ok(thread)
    }

    /// What a worker left decides whether its run opens a check-in, and the
    /// check-in's own look at a project (`discussion_activity_since`, most
    /// of it in SQL) goes by just what `hub::settled_worker` says of the
    /// row: a claimed or owed item put off until later is left too, as an
    /// open one is; a helper only at rest is not.
    #[test]
    fn what_a_settled_worker_left_opens_a_check_in() {
        let left_item = |ctx: &mut crate::ctx::Ctx, thread: &Thread, item: &Item, state: ItemState, claimed: bool| -> crate::ctx::R<()> {
            let mut item = item.clone();
            item.state = state;
            if claimed {
                item.claim = Some(serde_json::from_value(json!({ "thread": thread.id, "lease_until": 9_000_000, "epoch": 1 })).unwrap());
            } else {
                item.thread = Some(thread.id.clone());
            }
            ctx.put(&mut item)
        };
        fn helper(ctx: &mut crate::ctx::Ctx, thread: &Thread, state: ThreadState) -> crate::ctx::R<()> {
            let mut helper = thread.clone();
            helper.id = "thr_01JD0000000000000000000077".parse().unwrap();
            helper.handle = "the-helper".into();
            helper.parent = Some(serde_json::from_value(json!({ "thread": thread.id, "as": "helper" })).unwrap());
            (helper.state, helper.last_turn, helper.last_member_at) = (state, None, None);
            ctx.put(&mut helper)
        }
        fn job(ctx: &mut crate::ctx::Ctx, thread: &Thread, state: &str) -> crate::ctx::R<()> {
            let body = json!({ "thread": thread.id, "state": state }).to_string();
            ctx.conn.execute(&format!("INSERT INTO {} (id, rev, created_rev, body) VALUES ('job_01JD0000000000000000000001', 1, 1, ?1)", crate::schema::table(RowKind::Job)), [body])?;
            Ok(())
        }
        type Leaves = Box<dyn Fn(&mut crate::ctx::Ctx, &mut Thread, &Item) -> crate::ctx::R<()>>;
        let cases: Vec<(&str, bool, Leaves)> = vec![
            ("nothing", false, Box::new(|_, _, _| Ok(()))),
            ("a closed item", false, Box::new(move |ctx, thread, item| left_item(ctx, thread, item, ItemState::Closed, true))),
            ("an open item claimed", true, Box::new(move |ctx, thread, item| left_item(ctx, thread, item, ItemState::Open, true))),
            ("a later item claimed", true, Box::new(move |ctx, thread, item| left_item(ctx, thread, item, ItemState::Later, true))),
            ("an open item owed", true, Box::new(move |ctx, thread, item| left_item(ctx, thread, item, ItemState::Open, false))),
            ("a later item owed", true, Box::new(move |ctx, thread, item| left_item(ctx, thread, item, ItemState::Later, false))),
            ("a failed turn", true, Box::new(|_, thread, _| { thread.last_turn.as_mut().unwrap().how = HowEnded::Failed; Ok(()) })),
            ("a turn cut short", true, Box::new(|_, thread, _| { thread.last_turn.as_mut().unwrap().how = HowEnded::Interrupted; Ok(()) })),
            ("a message waiting", true, Box::new(|_, thread, _| {
                thread.queued = vec![serde_json::from_value(json!({ "id": "m1", "text": "And this", "by": { "kind": "hub" }, "at": 2_600 })).unwrap()];
                Ok(())
            })),
            ("a turn running", true, Box::new(|_, thread, _| { thread.state = ThreadState::Running; Ok(()) })),
            ("background work", true, Box::new(|_, thread, _| { thread.holds_work = true; Ok(()) })),
            ("a helper waited on", true, Box::new(|_, thread, _| { thread.waits_on_helpers = vec!["thr_01JD0000000000000000000077".parse().unwrap()]; Ok(()) })),
            ("a wait on a peer", true, Box::new(|_, thread, _| {
                thread.waiting_on = Some(serde_json::from_value(json!({ "question": "q1", "thread": "thr_01JD0000000000000000000078", "until": 9_000_000 })).unwrap());
                Ok(())
            })),
            ("a helper at work", true, Box::new(|ctx, thread, _| helper(ctx, thread, ThreadState::Running))),
            ("a helper at rest", false, Box::new(|ctx, thread, _| helper(ctx, thread, ThreadState::Warm))),
            ("a job running", true, Box::new(|ctx, thread, _| job(ctx, thread, "running"))),
            ("a job done", false, Box::new(|ctx, thread, _| job(ctx, thread, "exited"))),
            ("no role: a discussion with Hive", true, Box::new(|_, thread, _| { thread.role = None; Ok(()) })),
        ];
        for (left, opens, leave) in cases {
            let (mut store, project, workhorse, items) = scene(&["The port"]);
            let id = thread_of(&mut store, &project);
            store
                .with_ctx(Actor::Hub, 3_000, |ctx| {
                    let mut thread = settled(ctx, &id, &workhorse)?;
                    let item: Item = ctx.need(items[0].as_str())?;
                    leave(ctx, &mut thread, &item)?;
                    ctx.put(&mut thread)?;
                    assert_eq!(crate::hub::discussion_activity_since(ctx, &project, 2_100, None)?, opens, "{left}");
                    assert!(!crate::hub::discussion_activity_since(ctx, &project, 2_500, None)?, "{left}: not since its turn ended");
                    let hive = crate::may::project_role(ctx, &project, ProjectRole::Hive)?.map(|role| role.id);
                    assert_eq!(!crate::hub::settled_worker(ctx, &thread, hive.as_ref())?, opens, "{left}: the row itself says the same");
                    Ok(())
                })
                .unwrap();
        }
    }

    /// A worker's row this build cannot read never holds up the tick. One
    /// whose columns say it settled is passed over unread; one that may not
    /// have counts as a discussion that ran, and the check-in that opens for
    /// it passes it over too.
    #[test]
    fn a_settled_worker_that_does_not_read_holds_up_no_tick() {
        const TEN: i64 = 10 * 60_000;
        for (damage, opens) in [
            ("json_set(body, '$.origin', json('{\"kind\":\"unheard_of\"}'))", false),
            ("json_set(body, '$.last_turn.how', 'unheard_of')", true),
        ] {
            let (mut store, project, workhorse, _) = scene(&[]);
            let id = thread_of(&mut store, &project);
            let hurt = |ctx: &mut crate::ctx::Ctx| -> crate::ctx::R<()> {
                let thread = settled(ctx, &id, &workhorse)?;
                assert!(!crate::hub::discussion_activity_since(ctx, &project, 2_100, None)?, "the premise: settled");
                assert_eq!(ctx.conn.execute(&format!("UPDATE r_thread SET body = {damage} WHERE id = ?1"), [thread.id.as_str()])?, 1);
                assert!(ctx.get::<Thread>(thread.id.as_str()).is_err(), "the premise: it does not read");
                Ok(())
            };
            store
                .with_ctx(Actor::Hub, 3_000, |ctx| {
                    hurt(ctx)?;
                    assert_eq!(crate::hub::discussion_activity_since(ctx, &project, 2_100, None)?, opens, "{damage}");
                    // As the digest of a check-in opened now reads it.
                    let named = super::member_discussions(ctx, &project, 2_100, &[], None)?;
                    assert_eq!(named.count, 0, "{damage}: passed over");
                    // And the beat itself, once due.
                    ctx.now = 2_000 + 2 * TEN;
                    crate::hub::check_in_with_hives(ctx, &mut Default::default())?;
                    let row: Project = ctx.need(project.as_str())?;
                    assert_eq!(row.last_check_in_at.is_some(), opens, "{damage}: a check-in opened");
                    Ok(())
                })
                .unwrap();
        }
    }

    /// A full bounded role takes no turn: its items, though ranked first,
    /// follow the role-less ones. With no bound it takes its turns.
    #[test]
    fn a_full_bounded_roles_items_come_past_the_rest() {
        let (mut store, project, workhorse, items) = scene(&["A", "B", "C", "D"]);
        store
            .with_ctx(Actor::Hub, 3_000, |ctx| {
                // The first two for the workhorse, the rest for no role.
                for (at, id) in items.iter().enumerate() {
                    let mut item: Item = ctx.need(id.as_str())?;
                    item.placing = None;
                    item.holder = Holder::Agent { role: (at < 2).then(|| workhorse.clone()) };
                    ctx.put(&mut item)?;
                }
                let busy = crate::hub::Busy::of(ctx, &project)?;
                let row: Project = ctx.need(project.as_str())?;
                let order = |turns: &[(RoleId, u32)]| -> crate::ctx::R<Vec<ItemId>> {
                    let turns: HashMap<RoleId, u32> = turns.iter().cloned().collect();
                    let mut sight = super::BehindSight::new(&project, None);
                    let ranked = super::ranked_ready(ctx, &project, &Default::default(), &mut sight, &mut super::Notes::new(&row), &busy, None, &turns)?;
                    Ok(ranked.into_iter().map(|r| r.row.item).collect())
                };
                let by = |at: [usize; 4]| at.map(|i| items[i].clone()).to_vec();
                assert_eq!(order(&[(workhorse.clone(), 0)])?, by([2, 3, 0, 1]), "full");
                assert_eq!(order(&[(workhorse.clone(), 1)])?, by([0, 2, 3, 1]), "room for one");
                assert_eq!(order(&[])?, by([0, 2, 1, 3]), "no bound");
                Ok(())
            })
            .unwrap();
    }
}

/// What a digest reads is what it says and what is under way, never the
/// project's whole history: no table is scanned, and no statement does more
/// for the items closed, the threads done with and the holds let go of since
/// the project began. (The one read that is a history's: the items a hold
/// ever held, few, read once a digest that weighs a hold.)
#[cfg(test)]
mod digest_read_tests {
    use std::collections::BTreeMap;
    use std::ffi::CStr;

    use pill_proto::command::{Command, Envelope};
    use pill_proto::reads::CheckInStateArgs;
    use pill_proto::{Actor, ItemId, Output, ProjectId, ProjectRole, Role, Scope, ThreadId};
    use rusqlite::{ffi, Connection};
    use serde_json::json;

    use crate::{RecordStore, SqliteStore};

    /// How many closed items, threads done with and released holds are added.
    const HISTORY: i64 = 1_000;

    /// The most virtual machine steps one statement may take more once they
    /// are: far fewer than one for each.
    const GROWTH: i64 = 200;

    /// When the scene is read: within [`super::DELTA_LOOKBACK_MS`] of all it
    /// did, so its delta is read from its last check-in, uncapped.
    const READ_AT: pill_proto::Millis = super::DELTA_LOOKBACK_MS / 2;

    /// Each statement this connection keeps that ran since it was last
    /// asked, with the virtual machine steps it took; counted from nothing
    /// after.
    fn ran(conn: &Connection) -> BTreeMap<String, i64> {
        let mut out = BTreeMap::new();
        let mut statement = std::ptr::null_mut();
        loop {
            // SAFETY: a live connection's handle, and the statement it gave
            // before (none is finalized while they are walked).
            statement = unsafe { ffi::sqlite3_next_stmt(conn.handle(), statement) };
            if statement.is_null() {
                return out;
            }
            // SAFETY: a statement of that connection, not finalized; its
            // text is SQLite's own and is copied at once.
            let (runs, steps, sql) = unsafe {
                (
                    ffi::sqlite3_stmt_status(statement, ffi::SQLITE_STMTSTATUS_RUN, 1),
                    ffi::sqlite3_stmt_status(statement, ffi::SQLITE_STMTSTATUS_VM_STEP, 1),
                    CStr::from_ptr(ffi::sqlite3_sql(statement)).to_string_lossy().into_owned(),
                )
            };
            if runs > 0 {
                *out.entry(sql).or_default() += i64::from(steps);
            }
        }
    }

    /// The steps of SQLite's plan for `sql` that read a whole table: never
    /// what a statement made itself (a subquery the plan says it makes,
    /// whose own steps are held to this too), nor a workspace's few roles
    /// and connections.
    fn scans(conn: &Connection, sql: &str) -> Vec<String> {
        let mut stmt = conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
        // Left unbound: a plan is made without the values.
        let steps: Vec<String> = stmt.raw_query().mapped(|row| row.get(3)).collect::<Result<_, _>>().unwrap();
        let made: Vec<&str> = steps.iter().filter_map(|s| s.strip_prefix("CO-ROUTINE ").or_else(|| s.strip_prefix("MATERIALIZE "))).collect();
        let whole = |step: &&String| {
            let Some(of) = step.strip_prefix("SCAN ").and_then(|rest| rest.split(' ').next()) else { return false };
            !made.contains(&of) && !["r_role", "r_connection"].contains(&of) && *step != "SCAN CONSTANT ROW" && !step.contains("VIRTUAL TABLE")
        };
        steps.iter().filter(whole).cloned().collect()
    }

    /// A project mid-work: two items a hold holds, released by a ready one;
    /// one closed that waited; a discussion with Hive linked to its outcome
    /// and a worker's thread; a last check-in to say what changed since.
    fn scene() -> (SqliteStore, ProjectId, ItemId) {
        let mut store = SqliteStore::in_memory().unwrap();
        let member = Actor::Member { member: store.init("A workspace", "The owner", 1_000).unwrap() };
        let mut sent = 0;
        let mut did = |store: &mut SqliteStore, name: &str, args: serde_json::Value| -> String {
            sent += 1;
            let command: Command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|e| panic!("{name}: {e}"));
            match store.apply(&Envelope::new(format!("c{sent}"), member.clone(), command), 2_000).unwrap_or_else(|e| panic!("{name}: {e:?}")).output {
                Output::Created { row } => row.id.to_string(),
                Output::Filed { item, .. } => item.to_string(),
                _ => String::new(),
            }
        };
        let project = did(&mut store, "project.create", json!({ "name": "Launch" }));
        let outcome = did(&mut store, "outcome.create", json!({ "project": project, "title": "The kit" }));
        let mut file = |store: &mut SqliteStore, title: &str, waits: serde_json::Value| did(store, "item.file", json!({ "outcome": outcome, "title": title, "auto_dispatch": false, "waits_on": waits }));
        let ready = file(&mut store, "Lands first", json!([]));
        let held: Vec<String> = ["Held one", "Held two"].iter().map(|title| file(&mut store, title, json!([]))).collect();
        let first = file(&mut store, "Went first", json!([]));
        let waited = file(&mut store, "Waited", json!([{ "on": { "kind": "item", "item": first } }]));
        did(&mut store, "hold.set", json!({ "reason": "until it lands", "releases": { "kind": "item", "item": ready }, "items": held }));
        for item in [&first, &waited] {
            did(&mut store, "item.close", json!({ "item": item, "proof": { "kind": "manual", "note": "done" } }));
        }
        // An outcome with nothing left owed under it, ready to close.
        let over = did(&mut store, "outcome.create", json!({ "project": project, "title": "The teaser" }));
        let last = did(&mut store, "item.file", json!({ "outcome": over, "title": "Shipped", "auto_dispatch": false }));
        did(&mut store, "item.close", json!({ "item": last, "proof": { "kind": "manual", "note": "done" } }));
        let thread = did(&mut store, "thread.create", json!({ "project": project, "title": "Talk it over" }));
        did(&mut store, "thread.link", json!({ "thread": thread, "outcome": outcome, "on": true }));
        let project: ProjectId = project.parse().unwrap();
        // A check-in opened near the start; and the thread Hive's own and
        // used, so it coordinates the outcome it is linked to (one a member
        // started never does). Written to the rows themselves: `with_ctx`
        // keeps nothing.
        let wrote = store
            .test_conn()
            .execute("UPDATE r_project SET body = json_set(body, '$.last_check_in_rev', 2, '$.last_check_in_at', 1500) WHERE id = ?", [project.as_str()])
            .unwrap()
            + store
                .test_conn()
                .execute("UPDATE r_thread SET body = json_set(body, '$.origin', json('{\"kind\":\"hub\",\"why\":\"a plan to carry out\"}'), '$.last_at', 1800) WHERE id = ?", [&thread])
                .unwrap();
        assert_eq!(wrote, 2, "the premise: both rows are there");
        (store, project, ready.parse().unwrap())
    }

    /// What `project_check_in_state` reads of the project, as its member.
    fn read(store: &SqliteStore, project: &ProjectId) -> (super::CheckInDigest, BTreeMap<String, i64>) {
        ran(store.test_conn());
        let asked = CheckInStateArgs { actionable_only: true, ready_limit: Some(50), ..Default::default() };
        let gate = crate::board::ReadGate::open();
        let (digest, _) = store.check_in_digest_filtered(project, READ_AT, None, Some(&gate), None, None, &asked, true).unwrap();
        (digest, ran(store.test_conn()))
    }

    /// Each read that walked a project's (or the workspace's) every row, by
    /// the step that finds its rows now: with no statistics, as every live
    /// record is, and with them.
    #[test]
    fn the_reads_of_what_changed_and_of_a_hold_seek_their_indexes() {
        let (store, ..) = scene();
        // Rows of ten projects, in every state: with statistics SQLite reads
        // a table of a few rows whole, whatever its indexes.
        let count = format!("WITH RECURSIVE c(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM c WHERE n < {HISTORY})");
        store
            .test_conn()
            .execute_batch(&format!(
                "{count} INSERT INTO r_item (id, rev, created_rev, body, project, state) \
                   SELECT 'itm_' || n, 1, 1, '{{\"waits_on\":[]}}', 'prj_' || n % 10, CASE n % 4 WHEN 0 THEN 'open' WHEN 1 THEN 'dropped' ELSE 'closed' END FROM c; \
                 {count} INSERT INTO r_thread (id, rev, created_rev, body, project, role, state, handle) \
                   SELECT 'thr_' || n, 1, 1, '{{}}', 'prj_' || n % 10, 'rol_' || n % 10, CASE n % 4 WHEN 0 THEN 'asleep' ELSE 'archived' END, 'h-' || n FROM c;"
            ))
            .unwrap();
        let rows = |table: &str, cond: &str| format!("SELECT body FROM {table} WHERE gone = 0 AND ({cond})");
        let reads = [
            ("closed since", super::CLOSED_SINCE.to_owned(), "SEARCH r_item USING INDEX r_item_j4 (<expr>=? AND state=? AND rev>?)"),
            ("freed since", rows("r_item", super::FREED_SINCE), "SEARCH r_item USING INDEX r_item_j4 (<expr>=? AND state=? AND rev>?)"),
            ("member discussions", rows("r_thread", super::MEMBER_WROTE_SINCE), "SEARCH r_thread USING INDEX r_thread_j9 (<expr>=? AND rev>?)"),
            ("linked Hives", rows("r_thread", super::LINKED_HIVES), "SEARCH r_thread USING INDEX r_thread_i1 (role=? AND state=?)"),
            ("held by one hold", rows("r_item", crate::store::HELD_BY), "SEARCH r_item USING INDEX r_item_j3 (<expr>=?)"),
            ("held by every hold", crate::store::HOLD_WAITERS.to_owned(), "SEARCH i USING INDEX r_item_j3 (<expr>=?)"),
        ];
        for when in ["with no statistics", "analyzed"] {
            for (what, sql, step) in &reads {
                let mut stmt = store.test_conn().prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
                let steps: Vec<String> = stmt.raw_query().mapped(|row| row.get(3)).collect::<Result<_, _>>().unwrap();
                assert!(steps.iter().any(|s| s == step), "{what} {when}: {steps:?}");
                assert!(scans(store.test_conn(), sql).is_empty(), "{what} {when}: {steps:?}");
            }
            store.test_conn().execute_batch("ANALYZE").unwrap();
        }
    }

    /// A wait on a hold is written as `schema::ITEM_HOLD_WAITS` finds it,
    /// with no spaces: one written otherwise would be left off that index,
    /// and the hold told, or let go of, without the item it holds. Every
    /// item the record wrote that waits on a hold is on it.
    #[test]
    fn a_wait_on_a_hold_is_written_as_its_index_finds_it() {
        let hold: pill_proto::HoldId = "hld_01JD0000000000000000000001".parse().unwrap();
        let written = serde_json::to_string(&pill_proto::WaitOn::Hold { hold }).unwrap();
        assert_eq!(written, r#"{"kind":"hold","hold":"hld_01JD0000000000000000000001"}"#);
        let (store, ..) = scene();
        let count = |sql: &str| store.test_conn().query_row(sql, [], |row| row.get::<_, i64>(0)).unwrap();
        let waits = "EXISTS (SELECT 1 FROM json_each(body, '$.waits_on') w WHERE json_extract(w.value, '$.on.kind') = 'hold')";
        assert_eq!(count(&format!("SELECT COUNT(*) FROM r_item WHERE {waits}")), 2, "the premise: two items wait on the hold");
        assert_eq!(count(&format!("SELECT COUNT(*) FROM r_item WHERE {waits} AND ({}) = 1", crate::schema::ITEM_HOLD_WAITS)), 2, "each is on the index");
    }

    /// The ledger read alone looks up what it names by key: no table
    /// scanned, and none of the project's items, asks or threads listed.
    /// Its ledger takes every way there: an ask raised by a thread about an
    /// item it owes, a hold on that item, and one its close releases; and
    /// so for a caller who does not see that thread, told of none of them.
    #[test]
    fn the_ledger_alone_is_read_by_key() {
        let (mut store, project, ready) = scene();
        let owner = Actor::Member { member: store.all::<pill_proto::Member>().unwrap().remove(0).id };
        let mut sent = 0;
        let mut did = |store: &mut SqliteStore, actor: &Actor, name: &str, args: serde_json::Value| -> Output {
            sent += 1;
            let command: Command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|e| panic!("{name}: {e}"));
            store.apply(&Envelope::new(format!("ledger{sent}"), actor.clone(), command), 3_000).unwrap_or_else(|e| panic!("{name}: {e:?}")).output
        };
        let Output::Created { row: desk } = did(&mut store, &owner, "thread.create", json!({ "project": project, "title": "Proofs desk" })) else { panic!("no thread made") };
        let desk: ThreadId = desk.id.parse().unwrap();
        let Output::Filed { item: owed, .. } = did(&mut store, &owner, "item.file", json!({ "thread": desk, "title": "Check the proofs", "auto_dispatch": false })) else { panic!("no item filed") };
        let mut part = pill_proto::PartKind::Approve.example();
        part["id"] = "p1".into();
        let Output::Raised { ask } = did(&mut store, &Actor::Thread { thread: desk.clone() }, "ask.raise", json!({ "thread": desk, "item": owed, "title": "Print them?", "parts": [part], "context": "A thread asks so its work can go on: this ask is a test fixture." })) else { panic!("no ask raised") };
        did(&mut store, &owner, "project.set_check_in_ledger", json!({
            "project": project, "commitments": ["Ship the kit by Friday"], "pending_asks": [{ "ask": ask.id }],
            "upsert_holds": [
                { "item": ready, "reason": "the proofs first", "recheck_condition": "the proofs are back", "release_item": owed },
                { "item": owed, "reason": "the paper is late", "recheck_condition": "the paper is here" },
            ],
        }));
        let (digest, whole) = read(&store, &project);
        let everyone = |_: &ThreadId| true;
        let blind = |thread: &ThreadId| *thread != desk;
        type Caller<'a> = Option<&'a dyn Fn(&ThreadId) -> bool>;
        let callers: [(Caller<'_>, bool); 3] = [(None, true), (Some(&everyone), true), (Some(&blind), false)];
        for (caller, sees) in callers {
            ran(store.test_conn());
            let ledger = store.check_in_ledger_filtered(&project, READ_AT, caller).unwrap();
            let ran = ran(store.test_conn());
            let holds: Vec<_> = ledger.holds.iter().map(|hold| (&hold.item, hold.release_item.as_ref())).collect();
            if sees {
                assert_eq!((holds, ledger.pending_asks.len(), &ledger), (vec![(&ready, Some(&owed)), (&owed, None)], 1, &digest.ledger));
            } else {
                assert_eq!((holds, ledger.pending_asks.len(), ledger.commitments.len()), (vec![(&ready, None)], 0, 1), "what the desk owes and asks is not told");
            }
            assert!(ran.len() * 4 < whole.len(), "{} statements, the whole digest {}", ran.len(), whole.len());
            for table in ["r_item", "r_ask", "r_thread"] {
                assert!(ran.keys().any(|sql| sql.contains(&format!("FROM {table} "))), "the premise: {table} is read, {ran:?}");
            }
            for sql in ran.keys() {
                assert!(scans(store.test_conn(), sql).is_empty(), "{sql}");
                let listed = ["r_item", "r_ask", "r_thread"].iter().any(|table| sql.contains(&format!("FROM {table} "))) && !sql.contains("id = ?");
                assert!(!listed, "a list is read: {sql}");
            }
        }
    }

    #[test]
    fn a_digest_scans_no_table_and_reads_no_more_for_a_longer_history() {
        let (store, project, ready) = scene();
        let (before, few) = read(&store, &project);
        assert_eq!(before.ready.iter().find(|r| r.item == ready).map(|r| r.behind), Some(2), "the premise: the held wait behind it");
        assert_eq!(before.active_outcomes.len(), 1, "the premise: an outcome its thread coordinates");
        assert!(before.delta.as_ref().is_some_and(|d| d.closed_count == 3), "the premise: what changed since is read, {:?}", before.delta);
        assert_eq!(before.outcomes_ready.len(), 1, "the premise: an outcome ready to close");
        assert!(few.len() > 40, "the premise: what it runs is seen, {}", few.len());
        let mut wrong: Vec<String> = few.keys().map(|sql| (scans(store.test_conn(), sql), sql)).filter(|(whole, _)| !whole.is_empty()).map(|(whole, sql)| format!("{whole:?}: {sql}")).collect();

        // What the project did long ago (revision 1): items closed that had
        // waited on another, holds let go of, its Hive's threads archived,
        // and its workers' asleep, linked to the outcome they worked under.
        let role = |of: ProjectRole| store.all::<Role>().unwrap().into_iter().find(|r| r.project_role == Some(of) && r.scope == Scope::Project { project: project.clone() }).unwrap().id;
        let count = format!("WITH RECURSIVE c(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM c WHERE n < {HISTORY})");
        let id = |prefix: &str| format!("'{prefix}' || printf('%026d', c.n)");
        store
            .test_conn()
            .execute_batch(&format!(
                "{count} INSERT INTO r_item (id, rev, created_rev, body, project, outcome, state, holder_kind, waits_open, rank) \
                   SELECT {item}, 1, 1, json_set(body, '$.id', {item}), project, outcome, state, holder_kind, waits_open, rank \
                   FROM r_item, c WHERE id = (SELECT id FROM r_item WHERE state = 'closed' AND json_array_length(body, '$.waits_on') > 0); \
                 {count} INSERT INTO r_hold (id, rev, created_rev, body, state) SELECT {hold}, 1, 1, '{{}}', 'released' FROM c; \
                 {count} INSERT INTO r_thread (id, rev, created_rev, body, project, state, role, handle) \
                   SELECT {hive}, 1, 1, json_set(body, '$.id', {hive}, '$.state', 'archived'), project, 'archived', role, 'h-' || c.n \
                   FROM r_thread, c WHERE id = (SELECT id FROM r_thread WHERE json_array_length(body, '$.outcomes') > 0); \
                 {count} INSERT INTO r_thread (id, rev, created_rev, body, project, state, role, handle) \
                   SELECT {work}, 1, 1, json_set(body, '$.id', {work}, '$.state', 'asleep', '$.role', '{workhorse}'), project, 'asleep', '{workhorse}', 'w-' || c.n \
                   FROM r_thread, c WHERE id = (SELECT id FROM r_thread WHERE state != 'archived' AND json_array_length(body, '$.outcomes') > 0);",
                item = id("itm_"),
                hold = id("hld_"),
                hive = id("thr_"),
                work = "'thr_1' || printf('%025d', c.n)",
                workhorse = role(ProjectRole::Workhorse),
            ))
            .unwrap();
        let (after, many) = read(&store, &project);
        assert_eq!(after.ready, before.ready);
        assert_eq!(after.active_outcomes, before.active_outcomes);
        assert_eq!(after.delta, before.delta);
        wrong.extend(many.iter().map(|(sql, steps)| (steps - few.get(sql).copied().unwrap_or(0), sql)).filter(|(more, _)| *more > GROWTH).map(|(more, sql)| format!("{more} steps more for a longer history: {sql}")));
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }
}
