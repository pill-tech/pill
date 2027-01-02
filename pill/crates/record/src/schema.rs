//! The SQLite tables.
//!
//! Every kind of row has one table. A row is stored whole, as JSON, beside
//! the few columns the queries need. A removed row stays as a marker with
//! `gone = 1`, so the change feed can tell clients it went.

use std::collections::HashMap;
use std::sync::OnceLock;

use pill_proto::RowKind;
use rusqlite::{Connection, OptionalExtension};

/// The columns a kind keeps beside its JSON, with their SQL types.
pub(crate) fn extra_cols(kind: RowKind) -> &'static [(&'static str, &'static str)] {
    match kind {
        RowKind::Member => &[("revoked", "INTEGER")],
        RowKind::Project => &[("state", "TEXT"), ("rank", "TEXT")],
        RowKind::Outcome => &[
            ("project", "TEXT"),
            ("parent", "TEXT"),
            ("state", "TEXT"),
            ("rank", "TEXT"),
        ],
        RowKind::Item => &[
            ("project", "TEXT"),
            ("outcome", "TEXT"),
            ("thread", "TEXT"),
            ("state", "TEXT"),
            ("holder_kind", "TEXT"),
            ("holder_ref", "TEXT"),
            ("claim_thread", "TEXT"),
            ("lease_until", "INTEGER"),
            ("round", "INTEGER"),
            ("waits_open", "INTEGER"),
            ("stuck_at", "INTEGER"),
            ("wake_due", "INTEGER"),
            ("failed_looks", "INTEGER"),
            ("closes_ask", "TEXT"),
            ("rank", "TEXT"),
            ("said_stuck", "INTEGER"),
        ],
        RowKind::Hold => &[
            ("state", "TEXT"),
            ("release_item", "TEXT"),
            ("release_at", "INTEGER"),
        ],
        RowKind::Thing => &[("key", "TEXT")],
        RowKind::ItemThing => &[("item", "TEXT"), ("thing", "TEXT")],
        RowKind::Ask => &[
            ("state", "TEXT"),
            ("item", "TEXT"),
            ("thread", "TEXT"),
            ("to_member", "TEXT"),
            ("gate", "TEXT"),
        ],
        RowKind::Notice => &[("key", "TEXT"), ("at", "INTEGER"), ("past", "INTEGER")],
        RowKind::Rule => &[("state", "TEXT")],
        RowKind::RuleUse => &[("rule", "TEXT"), ("thing", "TEXT"), ("at", "INTEGER")],
        RowKind::Thread => &[
            ("project", "TEXT"),
            ("state", "TEXT"),
            ("place", "TEXT"),
            ("role", "TEXT"),
            ("peer_due", "INTEGER"),
            ("handle", "TEXT"),
        ],
        RowKind::Seen => &[("member", "TEXT")],
        RowKind::Wake => &[
            ("state", "TEXT"),
            ("target_kind", "TEXT"),
            ("target_id", "TEXT"),
            ("due_at", "INTEGER"),
            ("event", "TEXT"),
        ],
        RowKind::Resource => &[("lease_min", "INTEGER")],
        // Schema 20's (`create_job_columns`), what `r_job_keys` covers.
        RowKind::Job => &[("thread", "TEXT"), ("state", "TEXT")],
        RowKind::Recall => &[("at", "INTEGER")],
        RowKind::BoardChannel => &[("project", "TEXT"), ("path", "TEXT")],
        RowKind::BoardPost => &[
            ("project", "TEXT"),
            ("channel", "TEXT"),
            ("parent", "TEXT"),
            ("seq", "INTEGER"),
            ("by_key", "TEXT"),
            ("task_state", "TEXT"),
        ],
        RowKind::BoardLabel => &[
            ("project", "TEXT"),
            ("post", "TEXT"),
            ("root", "TEXT"),
            ("key", "TEXT"),
            ("value", "TEXT"),
            ("seq", "INTEGER"),
        ],
        RowKind::BoardClaim => &[
            ("project", "TEXT"),
            ("task", "TEXT"),
            ("holder", "TEXT"),
            ("state", "TEXT"),
            ("until", "INTEGER"),
        ],
        RowKind::BoardSchedule => &[
            ("project", "TEXT"),
            ("by", "TEXT"),
            ("state", "TEXT"),
            ("next_at", "INTEGER"),
        ],
        RowKind::BoardWatch => &[("project", "TEXT"), ("thread", "TEXT")],
        RowKind::BoardRead => &[("reader", "TEXT"), ("project", "TEXT")],
        RowKind::BoardGrant => &[("project", "TEXT")],
        // `contact`: schema 12's (`create_contact_wikis`), a contact's page;
        // `project` is then empty.
        RowKind::WikiPage => &[
            ("project", "TEXT"),
            ("slug", "TEXT"),
            ("archived", "INTEGER"),
            ("contact", "TEXT"),
        ],
        RowKind::WikiRevision => &[
            ("page", "TEXT"),
            ("version", "INTEGER"),
        ],
        RowKind::WikiReviewSchedule => &[("next_at", "INTEGER")],
        RowKind::WikiAsset => &[("project", "TEXT"), ("at", "TEXT"), ("contact", "TEXT")],
        RowKind::OutwardAction => &[("project", "TEXT"), ("status", "TEXT"), ("updated_at", "INTEGER")],
        RowKind::Skill => &[("slug", "TEXT"), ("on", "INTEGER")],
        RowKind::McpServer => &[("name", "TEXT"), ("host_node", "TEXT"), ("on", "INTEGER")],
        // `scope`: its project's id, or `home`, so a slug is unique on
        // each sidebar, Home's too.
        RowKind::SidebarPage => &[("project", "TEXT"), ("scope", "TEXT"), ("slug", "TEXT"), ("status", "TEXT"), ("rank", "TEXT")],
        RowKind::SidebarPageEntry => &[("page", "TEXT"), ("kind", "TEXT"), ("key", "TEXT")],
        RowKind::IntegrationConnection => &[("integration_id", "TEXT")],
        RowKind::IntegrationProfile => &[("integration_id", "TEXT"), ("slug", "TEXT")],
        RowKind::IntegrationAccess => &[("place", "TEXT"), ("integration_id", "TEXT")],
        RowKind::IntegrationThreadGrant => &[("thread", "TEXT"), ("integration_id", "TEXT"), ("expires_at", "INTEGER")],
        RowKind::IntegrationAccessRequest => &[("thread", "TEXT"), ("integration_id", "TEXT"), ("state", "TEXT")],
        RowKind::IntegrationSession => &[("thread_id", "TEXT"), ("integration_id", "TEXT"), ("state", "TEXT")],
        RowKind::Deliverable => &[
            ("project", "TEXT"),
            ("thread", "TEXT"),
            ("outcome", "TEXT"),
            ("source_key", "TEXT"),
            ("archived", "INTEGER"),
            ("updated_at", "INTEGER"),
            ("scope", "TEXT"),
        ],
        RowKind::DeliverableRevision => &[("deliverable", "TEXT"), ("seq", "INTEGER"), ("state", "TEXT")],
        RowKind::DeliverableNote => &[
            ("deliverable", "TEXT"),
            ("revision", "TEXT"),
            ("status", "TEXT"),
            ("batch_state", "TEXT"),
            ("author", "TEXT"),
        ],
        RowKind::DeliverablePin => &[("project", "TEXT")],
        RowKind::Decision => &[("project", "TEXT"), ("status", "TEXT"), ("at", "INTEGER")],
        RowKind::AssistantNote => &[("scope", "TEXT"), ("status", "TEXT"), ("contact_id", "TEXT"), ("at", "INTEGER")],
        RowKind::Snippet => &[("project", "TEXT"), ("slug", "TEXT")],
        RowKind::ComposerDraft => &[
            ("member", "TEXT"),
            ("target", "TEXT"),
            ("thread", "TEXT"),
            ("project", "TEXT"),
            ("updated_at", "INTEGER"),
            ("client_updated_at", "INTEGER"),
        ],
        RowKind::AssistantRequest => &[("line", "TEXT"), ("state", "TEXT"), ("last_seen", "INTEGER")],
        RowKind::Preapproval => &[("line", "TEXT"), ("state", "TEXT")],
        RowKind::AuditEntry => &[("at", "INTEGER"), ("subject", "TEXT")],
        RowKind::A2aMessage => &[("state", "TEXT"), ("at", "INTEGER")],
        _ => &[],
    }
}

/// A role's or a playbook's project, read from the scope in its JSON. It
/// is indexed, so the rows of one project, or those of the workspace
/// (`IS NULL`), are found without reading every row of the kind. A query
/// writes it exactly so: SQLite uses the index only for the same
/// expression.
pub(crate) const SCOPE_PROJECT: &str = "json_extract(body, '$.scope.project')";

/// A run's routine and when it started, read from its JSON and indexed
/// together: a routine's runs since a time (its wakes today, read at every
/// run start), and its newest runs, are found without reading every run.
/// A query writes `json_extract(body, '$.routine') = ?` and
/// `json_extract(body, '$.started')` exactly so.
pub(crate) const RUN_ROUTINE_STARTED: &str = "json_extract(body, '$.routine'), json_extract(body, '$.started')";

/// A job's thread and when it was asked for, read from its JSON and
/// indexed together: a thread's newest jobs (the feed's `belongs`, once per
/// job when the hub starts; the job a new one pushes out, at every
/// `job_start`) are found without reading every job of the workspace.
/// Without it the hub's start read every job once per job, minutes on a
/// long-lived record. A query writes `json_extract(body, '$.thread') = ?`
/// and `json_extract(body, '$.at')` exactly so.
pub(crate) const JOB_THREAD_AT: &str = "json_extract(body, '$.thread'), json_extract(body, '$.at')";

/// The sandbox a job made and kept (`Job::sandbox_id`): who keeps a
/// sandbox is found without reading every job, on every unasked run in it,
/// preview and destroy. A query writes `json_extract(body, '$.sandbox_id')
/// = ?` exactly so (`reduce::job::KEPT_SANDBOX`).
pub(crate) const JOB_SANDBOX_ID: &str = "json_extract(body, '$.sandbox_id')";

/// A page's notes are read by their page (`page.read`, and counted by
/// `note.add`): an index on the page their body names, so neither reads
/// every note of the workspace.
pub(crate) const NOTE_PAGE: &str = "json_extract(body, '$.page')";

/// The item or outcome a hidden Hive worker reacts to (`origin.scope`,
/// HM-2), indexed: a scope's live worker is found without reading the
/// project's other threads. None for every other thread. A query writes it
/// exactly so.
pub(crate) const THREAD_SCOPE_ID: &str =
    "COALESCE(json_extract(body, '$.origin.scope.item'), json_extract(body, '$.origin.scope.outcome'))";

/// The kind of scope a hidden Hive worker reacts to, then its project and
/// its state: one project's workers for single items and outcomes under
/// way are counted without reading every thread, nor the scoped workers of
/// every other project. A query writes
/// `json_extract(body, '$.origin.scope.kind')` exactly so, with `project`
/// and `state` beside it.
pub(crate) const THREAD_SCOPE_KIND: &str = "json_extract(body, '$.origin.scope.kind')";
const THREAD_SCOPE_KIND_PROJECT_STATE: &str = "json_extract(body, '$.origin.scope.kind'), project, state";

/// The thread that started a thread: its parent (a helper's, or a
/// hand-off's), else the thread that delegated it (`origin.thread`, only a
/// `ThreadOrigin::Thread` carries one), as `run::waited_parent_of` reads
/// it. Indexed with its state: the started children of a hidden check-in
/// still under way (`run::started_child_at_work`, read as each check-in
/// ends and by the hub's sweep of hidden workers) are found without reading
/// every thread. A query writes it exactly so, `= ?` after it, with `state`
/// beside it.
pub(crate) const THREAD_STARTER: &str =
    "COALESCE(json_extract(body, '$.parent.thread'), json_extract(body, '$.origin.thread'))";
const THREAD_STARTER_STATE: &str =
    "COALESCE(json_extract(body, '$.parent.thread'), json_extract(body, '$.origin.thread')), state";

/// How many questions peers put to a thread are not answered yet (NULL
/// with none: the list is not written when empty), indexed: the threads
/// with one are found without reading every thread. Read by every hidden
/// check-in as it ends (`run::asks_a_peer`) and by the hub's sweeps of
/// hidden workers and quiet threads (`run::peer_askers`,
/// `auto_settle`). A query writes it exactly so, with `> 0` after it;
/// a `COALESCE` around it (auto-settle's candidates, which want the threads
/// with none) is a different expression and keeps its own plan.
pub(crate) const THREAD_PEER_QUESTIONS: &str = "json_array_length(body, '$.peer_questions')";

/// How many helpers a thread waits on (NULL with none: the list is not
/// written when empty), indexed: the threads that wait on one are found
/// without reading every thread, on every tick
/// (`run::sweep_settled_helpers`). A query writes it exactly so, with `> 0`
/// after it; a `COALESCE` or an `IFNULL` around it (auto-settle's
/// candidates and the like, which want the threads with none) is a different
/// expression and keeps its own plan. Made on an existing record as it is
/// opened: no new version.
pub(crate) const THREAD_WAITS_ON_HELPERS: &str = "json_array_length(body, '$.waits_on_helpers')";

/// The thread a thread was started under, then how (`helper` or
/// `handoff`), indexed together: a thread's children (`run::children_of`,
/// on every `thread.remove`), its live helpers (`check_ins::HELPER_LIVE`,
/// read for each worker the check-in sweep weighs) and its helpers settled
/// with it (`run::revive_helpers_settled_with`) are found without reading
/// every thread. NULL for a thread with no parent. A query writes
/// `json_extract(body, '$.parent.thread') = ?`, and
/// `json_extract(body, '$.parent.as')` after it, exactly so. Every helper
/// of any parent not archived (`auto_settle::HELPERS_NOT_ARCHIVED`) is
/// read along the threads with a parent,
/// `json_extract(body, '$.parent.thread') >= ''` (every text value, a
/// thread's id): an index led by `$.parent.as` would be taken for one
/// parent's helpers too, over this one.
pub(crate) const THREAD_PARENT: &str = "json_extract(body, '$.parent.thread'), json_extract(body, '$.parent.as')";

/// Whether a thread is a hidden Hive worker (1; NULL for every other
/// thread: `hidden` is not written when false), then whether it was
/// removed, then its state: the hidden workers idle
/// (`check_ins::IDLE_HIDDEN`) and archived (`check_ins::archived_hidden_sql`),
/// read by every check-in sweep, are found without reading every thread in
/// that state, nor any of the removed ones. A removed hidden worker keeps
/// its row (`gone = 1`, still `archived`, its body as it was) for good, the
/// fastest-growing rows of the table: with `gone` after the first, the
/// live ones are a range of their own and the removed ones are never
/// visited; without it, every sweep would open each of them to test
/// `gone`. A query writes `json_extract(body, '$.origin.hidden') = 1`
/// exactly so, with `gone` and `state` beside it.
pub(crate) const THREAD_HIDDEN_STATE: &str = "json_extract(body, '$.origin.hidden'), gone, state";

/// How many items an item names as overlapping it (NULL or 0 with none),
/// indexed: the items that name one (`item::NAMING_ITEM`, read for each
/// item whose overlaps are pruned) are found among those that name any,
/// never by reading every item. A query writes
/// `json_array_length(body, '$.overlaps') > 0` exactly so.
pub(crate) const ITEM_OVERLAPS: &str = "json_array_length(body, '$.overlaps')";

/// An ask's project, then its state and revision: one project's open asks,
/// and its asks answered since a revision (both read by every check-in's
/// digest, `check_in::open_asks` and `check_in::unasked_on_member`), are
/// found without reading every ask of the hub in that state. A query
/// writes `json_extract(body, '$.project')` exactly so, with `state` and
/// `rev` beside it.
pub(crate) const ASK_PROJECT_STATE_REV: &str = "json_extract(body, '$.project'), state, rev";

/// One item's open asks, as a query's filter (one parameter: the item).
/// `+state` keeps the `state` column out of the plan: a record without
/// statistics (every live one) ties the asks' `item` index with their
/// `state, gate` one and takes the later, reading every open ask of the
/// hub; this way it reads the item's asks alone. Every read of an item's
/// open asks writes it so (`hub::item_has_blocking_ask`, the answers that
/// reach it).
pub(crate) const OPEN_ASKS_OF_ITEM: &str = "item = ? AND +state = 'open'";

/// The open asks whose body names an item anywhere, as a query's filter (one
/// parameter: the item): the one each is on, a merged draft's, or one a
/// draft of it closes once sent (`Draft.then`), which no column holds. Read
/// only as an item is dropped or skipped (`item::asks_released_by`): the
/// open asks alone are read, through the asks' index on their state, and
/// only those that name it are decoded. What it finds may name the item in
/// passing: the caller reads which item each ask is about
/// (`setting::ask_items`).
pub(crate) const OPEN_ASKS_NAMING_ITEM: &str = "state = 'open' AND instr(body, ?) > 0";

/// A thread's answered asks with a part answered at or after a time, read
/// through the asks' index on their thread and state
/// (`store::answered_since`): only those are decoded, however many it had
/// answered before.
pub(crate) const ASKS_OF_THREAD_ANSWERED_SINCE: &str =
    "thread = ? AND state = 'answered' AND EXISTS (SELECT 1 FROM json_each(body, '$.parts') WHERE json_extract(value, '$.answer.at') >= ?)";

/// How many messages wait in a thread's queue (0 with none: `queued` is
/// always written), indexed: the threads whose queue may carry a board
/// message's wake (`board::QUEUE_CARRIES_POST`, read on every edit or
/// delete of a board message) are found among those with anything queued,
/// never by reading every thread. A query writes it exactly so, with `> 0`
/// after it; auto-settle's `COALESCE` around it is a different expression
/// and keeps its own plan.
pub(crate) const THREAD_QUEUED: &str = "json_array_length(body, '$.queued')";

/// How many waits an item holds, resolved or not (0 with none: `waits_on`
/// is always written, `[]` when empty), indexed: the items that wait, or
/// waited, on anything (`store::WAITING_ITEMS`, `store::HOLD_WAITERS`) are
/// found without reading every item. A query writes it exactly so, with
/// `> 0` after it.
pub(crate) const ITEM_WAITS: &str = "json_array_length(body, '$.waits_on')";

/// An item whose body says a wait on a hold, resolved or not, as one value
/// (`1`, else NULL), indexed: the few items a hold ever held
/// (`store::HOLD_WAITERS`, `store::HELD_BY`) are found without reading each
/// of the many that waited on anything else ([`ITEM_WAITS`]), let alone every
/// item. Told by the words a wait's `on` is written with (`WaitOn`'s tag,
/// as `serde_json` and SQLite's own JSON write it, no spaces; in a title or a
/// brief its quotes are escaped, so those never match): at most too many, so
/// a query walks the waits it finds as well. A query writes
/// `({ITEM_HOLD_WAITS}) = 1` exactly so. An expression of its own and alone
/// in its index, as [`ITEM_OPEN_LIVE`] is. Made on an existing record as it
/// is opened: no new version.
pub(crate) const ITEM_HOLD_WAITS: &str = "CASE WHEN instr(body, '\"kind\":\"hold\"') > 0 THEN 1 END";

/// The thread a board task is reserved for (absent for every other post),
/// then its task state: the tasks still open for a thread
/// (`auto_settle::TASKS_FOR_A_THREAD`, read on every auto-settle sweep)
/// are found among the few reserved, never by reading the whole board. It
/// leads with the reservation, not the state, so the per-project task reads
/// (`project = ? AND task_state = ?`) keep `project, task_state, seq`. A
/// query writes `json_extract(body, '$.task.for_thread') >= ''` (every text
/// value, a thread's id) exactly so, with `task_state` beside it.
pub(crate) const BOARD_TASK_FOR_THREAD: &str = "json_extract(body, '$.task.for_thread'), task_state";

/// A job still queued or running, as one value (`1`, else NULL): the jobs
/// whose threads `auto_settle::Guards::read` holds, on every auto-settle
/// sweep, are found among the few live ones, never by reading every job
/// the workspace ever ran. A query writes `({JOB_ACTIVE}) = 1` exactly so.
/// An expression of its own, and alone in its index: an index on the
/// state itself is weighed for every read that names a state (a thread's
/// open jobs, `run::OPEN_JOBS_OF_A_THREAD`, was turned onto it once
/// SQLite had statistics) and this one never is.
pub(crate) const JOB_ACTIVE: &str = "CASE WHEN json_extract(body, '$.state') IN ('queued', 'running') AND gone = 0 THEN 1 END";

/// An item open and not gone, as one value (`1`, else NULL): the threads
/// every open item holds (`auto_settle::Guards::read`) are read from the
/// open items alone, never every closed one. A query writes
/// `({ITEM_OPEN_LIVE}) = 1` exactly so. An expression of its own, so no
/// other item read is ever weighed on it; and alone in its index, never
/// with columns after it: SQLite with statistics skips over a column of
/// two values (this one) to search by the next one, and so took
/// `claim_thread >= ''` (`store::CLAIMED_OPEN_ITEMS`) off `r_item_i3`
/// when the claim and the thread came after it.
pub(crate) const ITEM_OPEN_LIVE: &str = "CASE WHEN state = 'open' AND gone = 0 THEN 1 END";

/// When an item's newest ended claim ended: its last `past_claims` entry's
/// `ended_at` (NULL with none). `Item::push_past_claim` appends each claim
/// as it ends, so the last entry is the newest, and any item with a claim
/// that ended at or after a time has its last entry at or after it too:
/// the claims that ended since a time (`store::CLAIMS_ENDED_SINCE`, a
/// pickup's fence on the hub's runner) are found among the items with one
/// that recent, never by reading every item. A query writes
/// `{ITEM_LAST_CLAIM_ENDED} >= ?` exactly so. Made on an existing record as
/// it is opened, as every index is: no new version.
pub(crate) const ITEM_LAST_CLAIM_ENDED: &str = "json_extract(body, '$.past_claims[#-1].ended_at')";

/// The owner's contact (`You`, of the owner's tier) not gone, as one value
/// (`1`, else NULL): found among the few rows it holds (one, as a rule),
/// never by reading every contact, so a turn of the owner's own reads it
/// on the hub's short readers. A query writes `({CONTACT_OWNER}) = 1`
/// exactly so (`reduce::assistant::owner_contacts_sql`). An expression of
/// its own and alone in its index, as [`ITEM_OPEN_LIVE`] is. Made on an
/// existing record as it is opened, as every index is: no new version.
pub(crate) const CONTACT_OWNER: &str = "CASE WHEN json_extract(body, '$.access.tier') = 'owner' AND gone = 0 THEN 1 END";

/// The thread a deliverable's revision was written by (NULL for a person's,
/// a routine's or the hub's own), then whether it is gone, its deliverable,
/// its place in the lineage and its state: the deliverables a thread wrote a
/// revision of (`reduce::deliverable::list` with `thread`, as a file another
/// thread made and this one published onto) and, per deliverable, the first
/// and last revision that thread wrote, how many, and the first and last
/// still standing, read from this index alone
/// (`reduce::deliverable::THREAD_REVISIONS`), never every revision. A query
/// writes `json_extract(body, '$.actor.thread') = ? AND gone = 0` exactly
/// so. Made on an existing record as it is opened: no new version.
pub(crate) const DELIVERABLE_REVISION_ACTOR_THREAD: &str = "json_extract(body, '$.actor.thread'), gone, deliverable, seq, state";

/// A deliverable's revisions in lineage order with their state and the
/// thread that wrote each: the next standing revision another thread wrote
/// after a seq (`reduce::deliverable::NEXT_OTHER_THREAD`) and a thread's
/// window up to it (`THREAD_WINDOW_OPEN`, `THREAD_WINDOW_BOUNDED`), read
/// from this index alone. Made on an existing record as it is opened: no
/// new version.
pub(crate) const DELIVERABLE_REVISION_DELIVERABLE_SEQ_THREAD: &str = "deliverable, gone, seq, state, json_extract(body, '$.actor.thread')";

/// When a page last changed, its newest version's time: every page newest
/// first (`reduce::deliverable::list` with `include_pages`). A query writes
/// it exactly so. Made on an existing record as it is opened: no new
/// version.
pub(crate) const PAGE_CHANGED_AT: &str = "json_extract(body, '$.versions[#-1].at')";

/// Those after a cursor, its time bound twice and then its id. The first
/// term is what the index is sought by: SQLite seeks no pair that starts
/// with an expression, so the pair alone reads every newer page again.
pub(crate) const PAGE_CHANGED_BEFORE: &str = "json_extract(body, '$.versions[#-1].at') <= ? AND (json_extract(body, '$.versions[#-1].at'), id) < (?, ?)";

/// One project's pages newest first, as [`PAGE_CHANGED_AT`].
pub(crate) const PAGE_PROJECT_CHANGED_AT: &str = "json_extract(body, '$.project'), json_extract(body, '$.versions[#-1].at')";

/// The hub's own seven-day-old notices still held (`hub::AGE_NOTICES`, on
/// every tick): whether past, who from, whether for the member, then when.
/// The old notices of agents, members and routines, and the hub's own for
/// the member, which stay until dismissed, are passed over, not read on
/// every tick. A query writes each part exactly so.
pub(crate) const NOTICE_HUB_AGE: &str = "past, json_extract(body, '$.from.kind'), coalesce(json_extract(body, '$.for_member'), 0), \"at\"";

/// When a person last wrote in a thread (NULL where none has), indexed: the
/// threads the member used last are read newest first with no sort and no
/// read of every thread (`setup::LAST_WRITTEN_IN`), each time new work
/// names no model and none was picked. A query writes it exactly so.
pub(crate) const THREAD_LAST_MEMBER_AT: &str = "json_extract(body, '$.last_member_at')";

/// The past session a thread went on from (`ThreadOrigin::Import`'s
/// `from`, `pill_hub::past::origin_of`; NULL for every other thread),
/// indexed: the threads that went on from a search's past sessions
/// (`registry::FROM_SESSIONS`, read for each batch of them Memory looks
/// through) are found by those sessions, never by reading every thread. A
/// query writes it exactly so. Made on an existing record as it is
/// opened: no new version.
pub(crate) const THREAD_IMPORTED_FROM: &str = "CASE WHEN json_extract(body, '$.origin.kind') = 'import' THEN json_extract(body, '$.origin.from') END";

/// A project's items of a state written since a revision (what a check-in's
/// delta closed or freed: `check_in::CLOSED_SINCE`,
/// `check_in::FREED_SINCE`), never each one it ever closed. A query writes
/// `ifnull(project, '') = ?` exactly so. Led by an expression, never by
/// `project` itself: with no statistics (as every live record is) SQLite
/// takes the newest of the indexes that lead with a column for every read
/// that names it, and so would read a project's open items in the order they
/// were last written, not by id (what `hub::Busy` names a conflict by). Made
/// on an existing record as it is opened: no new version.
pub(crate) const ITEM_PROJECT_STATE_REV: &str = "ifnull(project, ''), state, rev";

/// A project's threads written since a revision (a check-in's member
/// discussions, `check_in::MEMBER_WROTE_SINCE`), never each one it ever had.
/// Led by an expression as [`ITEM_PROJECT_STATE_REV`] is: led by `project`,
/// it would be taken off `project, state` for the reads of a project's
/// threads not archived, and each archived one's row opened to be told so.
pub(crate) const THREAD_PROJECT_REV: &str = "ifnull(project, ''), rev";

/// A thread no member named whose title begins as what the hub tells one
/// (`hub::TOLD_HEAD`), as one value (`1`, else NULL), indexed: the few that
/// `registry::unquote_told` may have a name to take out of, on every open,
/// are found without reading every thread. An index, not a mark of how far
/// an open has looked: an older build keeps it as it writes a row, though it
/// knows nothing of it, so a name one of those writes is found the next
/// time. A query writes `({THREAD_TOLD_TITLE}) = 1` exactly so. An
/// expression of its own and alone in its index, as [`ITEM_OPEN_LIVE`] is.
/// Made on an existing record as it is opened: no new version. Its words
/// stand in every record's file: others need an index of their own.
pub(crate) const THREAD_TOLD_TITLE: &str =
    "CASE WHEN instr(json_extract(body, '$.title'), 'What happened:') = 1 AND json_extract(body, '$.named_by') IS NOT 'member' THEN 1 END";

/// The revisions of a registration the hub wrote that may quote what it
/// told the thread, or the asks a worker's opening does (`hub::TOLD_HEAD`,
/// `hub::JOB_NOT_STARTED`, `hub::CHANGE_NOT_MADE`, `hub::APPROVED_HEAD`):
/// what `idx_treg_hist_told` holds, for `registry::unquote_told` as
/// [`THREAD_TOLD_TITLE`] is, and as fixed. A query writes it exactly so.
pub(crate) const REG_HISTORY_TOLD: &str = "WHERE by_json = '{\"kind\":\"hub\"}' AND (instr(title, 'What happened:') = 1 \
     OR (seq = 1 AND (instr(short_desc, 'What happened:') = 1 OR instr(short_desc, 'The job you asked for (`') = 1 \
     OR instr(short_desc, 'Your change (`') = 1 OR instr(short_desc, 'Approved (its gated action may go ahead, within any note):') > 0)))";

/// The indexes a kind needs on what is inside its JSON, as expressions.
/// Made on an existing record too, when it is opened.
fn json_indexes(kind: RowKind) -> &'static [&'static str] {
    match kind {
        RowKind::Role | RowKind::Playbook | RowKind::Routine => &[SCOPE_PROJECT],
        // Appended only: an index is known by its place (`_j{n}`), so one
        // put before another would leave a record's own on the wrong
        // expression, refused by `verify` as it opens.
        RowKind::Thread => &[THREAD_SCOPE_ID, THREAD_SCOPE_KIND_PROJECT_STATE, THREAD_PEER_QUESTIONS, THREAD_PARENT, THREAD_HIDDEN_STATE, THREAD_QUEUED, THREAD_STARTER_STATE, THREAD_LAST_MEMBER_AT, THREAD_IMPORTED_FROM, THREAD_PROJECT_REV, THREAD_WAITS_ON_HELPERS, THREAD_TOLD_TITLE],
        RowKind::Item => &[ITEM_OVERLAPS, ITEM_WAITS, ITEM_OPEN_LIVE, ITEM_HOLD_WAITS, ITEM_PROJECT_STATE_REV, ITEM_LAST_CLAIM_ENDED],
        RowKind::BoardPost => &[BOARD_TASK_FOR_THREAD],
        RowKind::Run => &[RUN_ROUTINE_STARTED],
        RowKind::Job => &[JOB_THREAD_AT, JOB_SANDBOX_ID, JOB_ACTIVE],
        RowKind::Notice => &[NOTICE_HUB_AGE],
        RowKind::Note => &[NOTE_PAGE],
        RowKind::Page => &[PAGE_CHANGED_AT, PAGE_PROJECT_CHANGED_AT],
        RowKind::Ask => &[ASK_PROJECT_STATE_REV],
        RowKind::Contact => &[CONTACT_OWNER],
        RowKind::DeliverableRevision => &[DELIVERABLE_REVISION_ACTOR_THREAD, DELIVERABLE_REVISION_DELIVERABLE_SEQ_THREAD],
        _ => &[],
    }
}

/// The indexes a kind needs, as column lists.
fn indexes(kind: RowKind) -> &'static [&'static str] {
    match kind {
        // Appended only, as `json_indexes`: the outcomes of a state (the
        // tick's `resume_due_outcomes`, every second) and a project's open
        // ones (`open_outcomes_of`) through `state, project`. `state` has a
        // handful of values: a new `<col> = ? AND state = ?` read should
        // have its `EXPLAIN QUERY PLAN` checked, lest it lead with this.
        RowKind::Outcome => &["project", "parent", "state, project"],
        RowKind::Item => &[
            "outcome, state",
            "project, state",
            "lease_until",
            "claim_thread",
            "closes_ask",
            "thread",
            // A new item goes after the last of its outcome, or of its
            // project when it has no outcome: found from the end of these
            // two, not by reading every item there.
            "outcome, rank",
            "project, outcome, rank",
        ],
        RowKind::Hold => &["release_item", "state, release_at"],
        RowKind::Thing => &["key"],
        RowKind::ItemThing => &["item", "thing"],
        RowKind::Ask => &["state, to_member", "item", "state, gate", "thread, state"],
        RowKind::Notice => &["key", "past, at"],
        RowKind::RuleUse => &["rule, at", "rule, thing, at"],
        // The threads of a state across the workspace (the runner's sweep
        // of the running ones every 30 s, the registry's): read through
        // `state` alone, never every thread.
        RowKind::Thread => &["place, state", "role, state", "project, state", "peer_due", "handle", "state"],
        RowKind::Seen => &["member"],
        RowKind::Wake => &["state, due_at", "target_id, state", "event, state"],
        RowKind::Resource => &["lease_min"],
        // The newest recalls in order (`at` with the key after it); and the
        // recalls still held (`gone, at`, the key after them) read from an
        // index alone: whether a recall has `RECALLS_HELD` newer than it
        // (the feed's `belongs`, once per recall as the hub starts) and the
        // one a new recall pushes out (`recall`), each without going back to
        // the table for `gone` once for every recall it passes.
        RowKind::Recall => &["at", "gone, at"],
        // A board's channels by path; a channel's threads, and a thread's
        // replies, in seq order; the whole board in seq order (the
        // firehose and the cursor feed); one author's; what changed after a
        // revision; the tasks of a state. Every read is a walk along one of
        // these, never an OFFSET and never a scan.
        RowKind::BoardChannel => &["project, path"],
        RowKind::BoardPost => &[
            "channel, parent, seq",
            "parent, seq",
            "project, seq",
            "project, by_key, seq",
            "project, rev",
            "project, task_state, seq",
        ],
        // Labels by key and value in seq order (filters), and a thread's
        // root's (root-or-message matching).
        RowKind::BoardLabel => &["project, key, value, seq", "root, key", "post"],
        RowKind::BoardClaim => &["state, until", "holder, state", "task"],
        RowKind::BoardSchedule => &["state, next_at", "project, state", "by"],
        RowKind::BoardWatch => &["project", "thread"],
        RowKind::BoardRead => &["reader, project"],
        RowKind::BoardGrant => &["project"],
        // A project's live pages (by slug: the unique `r_wiki_page_slug`);
        // a page's revisions newest first; the schedules that are due.
        RowKind::WikiPage => &["project, archived"],
        RowKind::WikiRevision => &["page, version"],
        RowKind::WikiReviewSchedule => &["next_at"],
        // A project's pictures, and one of them by its bytes' hash.
        RowKind::WikiAsset => &["project, at"],
        // A project's (or the workspace's) open or recent actions, newest first.
        RowKind::OutwardAction => &["project, status, updated_at", "status, updated_at"],
        // An MCP server by the node that hosts it (slug and name are the
        // unique indexes of `SKILLS_MCP`).
        RowKind::McpServer => &["host_node"],
        // A project's pages in sidebar order, a sidebar's (Home's too) by
        // status and order (its slugs are unique: `r_sidebar_page_slug`);
        // a page's entries of one kind (one by key: `r_sidebar_page_entry_key`).
        RowKind::SidebarPage => &["project, status, rank", "scope, status, rank"],
        RowKind::SidebarPageEntry => &["page, kind"],
        // A place's policies; the grants of a thread, and those due to end;
        // a thread's requests by what they are of, open ones first. (A
        // connection's integration and a profile's slug in it are the
        // unique indexes of `INTEGRATIONS`.)
        RowKind::IntegrationProfile => &["integration_id"],
        RowKind::IntegrationAccess => &["place", "integration_id"],
        RowKind::IntegrationThreadGrant => &["thread, integration_id", "expires_at"],
        RowKind::IntegrationAccessRequest => &["thread, integration_id, state", "state"],
        // The sessions still running (or owing a stop), and a thread's.
        RowKind::IntegrationSession => &["state", "thread_id, state"],
        // A project's (or the workspace's) live deliverables, newest change
        // first; one by its source within its project; a thread's and an
        // outcome's; every project's, newest change first. Never `archived`
        // before that last one: with no statistics (as every live record is)
        // SQLite takes it over `thread`, `outcome` and the id alike, and
        // each of those reads walks every live deliverable. The first also
        // covers the count of the live ones
        // (`reduce::deliverable::active_deliverable_count`), which reads no
        // row: keep `project, archived` leading it.
        RowKind::Deliverable => &["project, archived, updated_at", "project, source_key", "thread", "outcome", "updated_at"],
        // A deliverable's lineage in order, and its revisions in one state
        // (its waiting proposals). `seq` is unique per deliverable
        // (`DELIVERABLES`).
        RowKind::DeliverableRevision => &["deliverable, state, seq"],
        // A deliverable's notes by status and tray; those of one revision;
        // one author's drafts.
        RowKind::DeliverableNote => &["deliverable, batch_state, status", "revision", "author, batch_state"],
        // A project's active (or superseded, retracted) decisions, and its
        // decisions newest first.
        RowKind::Decision => &["project, status, rev", "project, at"],
        // Shared assistant notes by scope and status (the active ones of
        // a scope, newest change last), those kept with or about one
        // contact, and all of them newest first.
        RowKind::AssistantNote => &["scope, status, rev", "contact_id, status", "at"],
        // A place's snippets (one by its slug: `idx_snippet_scope_slug`).
        RowKind::Snippet => &["project, gone"],
        // A member's drafts (a thread's: `idx_composer_draft_thread`).
        RowKind::ComposerDraft => &["member, gone"],
        RowKind::AssistantRequest => &["line, state", "state, last_seen"],
        RowKind::Preapproval => &["line, state"],
        RowKind::AuditEntry => &["at", "subject, at"],
        RowKind::A2aMessage => &["state, at", "at"],
        _ => &[],
    }
}

/// The kinds the second shape of the record added: a project's wiki.
pub(crate) const WIKI_KINDS: &[RowKind] = &[
    RowKind::WikiPage,
    RowKind::WikiRevision,
    RowKind::WikiReviewSchedule,
];

/// The kinds the fourth shape of the record added: the pictures a
/// project's wiki keeps (their bytes are the hub's, by their hash).
pub(crate) const WIKI_ASSET_KINDS: &[RowKind] = &[RowKind::WikiAsset];

/// The kinds the sixth shape of the record added: the outward actions
/// threads record (a charge, an email, a booking) with the ids a reply
/// may carry.
pub(crate) const OUTWARD_ACTION_KINDS: &[RowKind] = &[RowKind::OutwardAction];
/// The kinds the seventh shape of the record added: the skills and MCP
/// servers the hub keeps for the workspace (a skill's files are the hub's,
/// by their hash; an MCP server's secrets are in the hub's key store).
pub(crate) const SKILL_MCP_KINDS: &[RowKind] = &[RowKind::Skill, RowKind::McpServer];

/// The kinds the eighth shape of the record added: the pages agents make
/// for a project's sidebar or Home's, and their entries (store keys,
/// datasets, diagnostics). Their bytes are the hub's, by their hash.
pub(crate) const SIDEBAR_PAGE_KINDS: &[RowKind] = &[RowKind::SidebarPage, RowKind::SidebarPageEntry];
/// The kinds the ninth shape of the record added: integrations' named
/// profiles, who may use them, the Allow once grants threads hold and the
/// access threads ask for (`architecture/integrations` §4).
pub(crate) const INTEGRATION_KINDS: &[RowKind] = &[
    RowKind::IntegrationConnection,
    RowKind::IntegrationProfile,
    RowKind::IntegrationAccess,
    RowKind::IntegrationThreadGrant,
    RowKind::IntegrationAccessRequest,
];
/// The kinds the fifteenth shape of the record added: the metered
/// integration sessions the hub supervises (NI-P4).
pub(crate) const INTEGRATION_SESSION_KINDS: &[RowKind] = &[RowKind::IntegrationSession];
/// The kinds the tenth shape of the record added: deliverables, their
/// revisions, the notes anchored on them, and what notices and asks pin.
pub(crate) const DELIVERABLE_KINDS: &[RowKind] = &[
    RowKind::Deliverable,
    RowKind::DeliverableRevision,
    RowKind::DeliverableNote,
    RowKind::DeliverablePin,
];
/// The kinds the thirteenth shape of the record added: the decisions a
/// project's conversations settled (Wave HM-5).
pub(crate) const DECISION_KINDS: &[RowKind] = &[RowKind::Decision];
/// The kinds the sixteenth shape of the record added: the notes the
/// owner's assistant and the conversations that share its hive mind keep
/// for one another (Assistant Hive Mind S1).
pub(crate) const ASSISTANT_NOTE_KINDS: &[RowKind] = &[RowKind::AssistantNote];
/// The kinds the nineteenth shape of the record added: the composer's
/// prompt snippets (C12) and the drafts members have not sent (C13).
pub(crate) const COMPOSER_KINDS: &[RowKind] = &[RowKind::Snippet, RowKind::ComposerDraft];
/// The kinds the twenty-third shape of the record added: how replies are
/// read aloud (Hub-Served TTS).
pub(crate) const TTS_KINDS: &[RowKind] = &[RowKind::Tts];

/// The kinds the third shape of the record added: the Assistant's held
/// requests, pre-approvals, audit, agent-to-agent messages and
/// subscriptions.
pub(crate) const ASSISTANT_KINDS: &[RowKind] = &[
    RowKind::AssistantRequest,
    RowKind::Preapproval,
    RowKind::AuditEntry,
    RowKind::A2aMessage,
    RowKind::Subscription,
];

pub(crate) fn table(kind: RowKind) -> &'static str {
    // `source` and a few others are plain words; prefix every table so none
    // can collide with a SQL keyword.
    static NAMES: OnceLock<HashMap<RowKind, String>> = OnceLock::new();
    NAMES
        .get_or_init(|| {
            RowKind::ALL
                .iter()
                .map(|kind| (*kind, format!("r_{}", kind.as_str())))
                .collect()
        })
        .get(&kind)
        .map(String::as_str)
        .unwrap_or("r_unknown")
}

/// The statements for one kind of row, built once.
pub(crate) struct RowSql {
    pub upsert: String,
    pub get: String,
    pub gone: String,
    pub rev: String,
}

pub(crate) fn sql(kind: RowKind) -> &'static RowSql {
    static ALL: OnceLock<HashMap<RowKind, RowSql>> = OnceLock::new();
    ALL.get_or_init(|| {
        RowKind::ALL
            .iter()
            .map(|kind| {
                let name = table(*kind);
                let cols = extra_cols(*kind);
                let mut names = String::new();
                let mut marks = String::new();
                let mut sets = String::new();
                for (col, _) in cols {
                    names.push_str(&format!(", \"{col}\""));
                    marks.push_str(", ?");
                    sets.push_str(&format!(", \"{col}\" = excluded.\"{col}\""));
                }
                let upsert = format!(
                    "INSERT INTO {name} (id, rev, created_rev, gone, body{names}) VALUES (?, ?, ?, 0, ?{marks}) \
                     ON CONFLICT(id) DO UPDATE SET rev = excluded.rev, created_rev = excluded.created_rev, \
                     gone = 0, body = excluded.body{sets}"
                );
                (
                    *kind,
                    RowSql {
                        upsert,
                        get: format!("SELECT body FROM {name} WHERE id = ? AND gone = 0"),
                        gone: format!("UPDATE {name} SET gone = 1, rev = ? WHERE id = ? AND gone = 0"),
                        rev: format!("SELECT rev FROM {name} WHERE id = ? AND gone = 0"),
                    },
                )
            })
            .collect()
    })
    .get(&kind)
    .expect("every kind has its statements")
}

/// Columns a later step adds to a kind's table with `ALTER TABLE`: never
/// made with the table itself, so the step that made the table stays
/// frozen at the shape it had (schema 1's jobs, schema 2's wiki pages,
/// schema 4's wiki pictures), and a record made new and one brought up end
/// in one shape.
const ADDED_LATER: &[(RowKind, &str)] = &[(RowKind::WikiPage, "contact"), (RowKind::WikiAsset, "contact"), (RowKind::Job, "thread"), (RowKind::Job, "state")];

/// The columns a kind's table is made with: [`extra_cols`] but those a
/// later step adds ([`ADDED_LATER`]).
fn made_cols(kind: RowKind) -> impl Iterator<Item = &'static (&'static str, &'static str)> {
    extra_cols(kind).iter().filter(move |(col, _)| !ADDED_LATER.contains(&(kind, *col)))
}

/// The tables and indexes of some kinds of row.
fn kinds_ddl<'a>(kinds: impl IntoIterator<Item = &'a RowKind>) -> String {
    let mut ddl = String::new();
    for kind in kinds {
        let name = table(*kind);
        let mut cols = String::new();
        for (col, ty) in made_cols(*kind) {
            cols.push_str(&format!(", \"{col}\" {ty}"));
        }
        ddl.push_str(&format!(
            "CREATE TABLE IF NOT EXISTS {name} (\
               id TEXT PRIMARY KEY, rev INTEGER NOT NULL, created_rev INTEGER NOT NULL, \
               gone INTEGER NOT NULL DEFAULT 0, body TEXT NOT NULL{cols}) WITHOUT ROWID;\n\
             CREATE INDEX IF NOT EXISTS {name}_rev ON {name}(rev);\n"
        ));
        for (n, index) in indexes(*kind).iter().enumerate() {
            let quoted: Vec<String> = index
                .split(',')
                .map(|c| format!("\"{}\"", c.trim()))
                .collect();
            ddl.push_str(&format!(
                "CREATE INDEX IF NOT EXISTS {name}_i{n} ON {name}({});\n",
                quoted.join(", ")
            ));
        }
        for (n, expr) in json_indexes(*kind).iter().enumerate() {
            ddl.push_str(&format!(
                "CREATE INDEX IF NOT EXISTS {name}_j{n} ON {name}({expr});\n"
            ));
        }
    }
    ddl
}

/// How long each step of opening a record took, in order: a step's name
/// and its time since the step before it ended, so together they are the
/// whole open. One named again has its times added together.
#[derive(Debug)]
pub(crate) struct Laps {
    at: std::time::Instant,
    took: Vec<(&'static str, std::time::Duration)>,
}

impl Laps {
    pub(crate) fn start() -> Laps {
        Laps { at: std::time::Instant::now(), took: Vec::new() }
    }

    /// The step in hand ended: `step`.
    pub(crate) fn lap(&mut self, step: &'static str) {
        let now = std::time::Instant::now();
        let took = now.duration_since(self.at);
        self.at = now;
        match self.took.iter_mut().find(|(name, _)| *name == step) {
            Some((_, sum)) => *sum += took,
            None => self.took.push((step, took)),
        }
    }

    pub(crate) fn took(self) -> Vec<(&'static str, std::time::Duration)> {
        self.took
    }
}

/// The whole record as this build writes it, on an empty file.
pub(crate) fn create(conn: &Connection) -> rusqlite::Result<()> {
    create_timed(conn, &mut Laps::start(), true)
}

/// [`create`], as every open runs it, its time told apart: the tables and
/// indexes (`tables`), and Memory's curated tier made or brought in step
/// (`curated`), which reads every curated row there is unless the record
/// says it is in step already and `check` does not ask for it anyway.
pub(crate) fn create_timed(conn: &Connection, laps: &mut Laps, check: bool) -> rusqlite::Result<()> {
    create_first(conn)?;
    create_wiki(conn)?;
    create_assistant(conn)?;
    create_wiki_assets(conn)?;
    laps.lap("tables");
    ensure_curated(conn, check)?;
    laps.lap("curated");
    create_outward_actions(conn)?;
    create_skills_mcp(conn)?;
    create_sidebar_pages(conn)?;
    create_integrations(conn)?;
    create_deliverables(conn)?;
    mark_page_actors(conn)?;
    create_contact_wikis(conn)?;
    create_decisions(conn)?;
    create_retention_provenance(conn)?;
    create_integration_sessions(conn)?;
    create_assistant_notes(conn)?;
    mark_sent_folder_nodes(conn)?;
    mark_folder_access(conn)?;
    create_composer(conn)?;
    create_job_columns(conn)?;
    ensure_rollback_tables(conn)?;
    ensure_job_key_scrub(conn)?;
    mark_view_consent(conn)?;
    mark_fractional_ram_gb(conn)?;
    create_tts(conn)?;
    #[cfg(feature = "next-schema")]
    create_next(conn)?;
    laps.lap("tables");
    Ok(())
}

/// The eleventh step (schema version 11): no table changes. From it a row
/// may name a Sidebar Page (a View) as who did something (`Actor::Page`,
/// in events, queued messages and board posts) and where a thread came
/// from (`ThreadOrigin::Page`); a build before reads neither, so the
/// version is what makes it refuse such a record, untouched, rather than
/// open it and fail on the first such row.
pub(crate) fn mark_page_actors(_conn: &Connection) -> rusqlite::Result<()> {
    Ok(())
}

/// The seventeenth step (schema version 17): no table changes. From it a
/// folder a project sends with its work may name the machine it is on
/// (`SentFolder`, `{ "path", "node" }` in `settings.sent.folders`); a build
/// before reads only bare paths, so the version is what makes it refuse
/// such a record, untouched, rather than open it and fail on that project.
pub(crate) fn mark_sent_folder_nodes(_conn: &Connection) -> rusqlite::Result<()> {
    Ok(())
}

/// The eighteenth step (schema version 18): no table changes. From it the
/// workspace, a machine and a project may say which folders threads read
/// and write (`folder_access`, `folder_access_machines`), and a thread
/// which of its paths the member gave it (`granted_paths`); a build before
/// would open such a record, drop the words unread and give every thread
/// every folder again, so the version is what makes it refuse the record,
/// untouched.
pub(crate) fn mark_folder_access(_conn: &Connection) -> rusqlite::Result<()> {
    Ok(())
}

/// What a hub puts right after its watchdog put the record back to an
/// earlier copy: the seq each project's board had reached before it
/// (`board_seq_floor`, read by `board::head`, so no seq lost is given to
/// another message), the rollbacks put right already
/// (`rollback_reconciled`), and the revisions each rollback left dead, which
/// no change is given again (`rollback_rev_gaps`, those between
/// `restored_rev` and `floor_rev`, neither among them; read by the store's
/// `last`). Made on every open and no step of its own: a build before reads
/// none of them and may open the record all the same, as the one a rollback
/// puts back must.
pub(crate) fn ensure_rollback_tables(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS board_seq_floor (project TEXT PRIMARY KEY, seq INTEGER NOT NULL) WITHOUT ROWID;\n\
         CREATE TABLE IF NOT EXISTS rollback_reconciled (rollback_id TEXT PRIMARY KEY, at INTEGER NOT NULL) WITHOUT ROWID;\n\
         CREATE TABLE IF NOT EXISTS rollback_rev_gaps (rollback_id TEXT PRIMARY KEY, restored_rev INTEGER NOT NULL, floor_rev INTEGER NOT NULL, at INTEGER NOT NULL) WITHOUT ROWID;",
    )
}

/// How far the jobs and their events are cut of links' keys, one row
/// (`reduce::upkeep::scrub_job_keys`, which a hub's start runs); none until
/// a start has read them all. Made on every open and no step of its own, as
/// [`ensure_rollback_tables`]'s are: a build before may open the record all
/// the same, leaves the row as it is, and what it writes is past it.
pub(crate) fn ensure_job_key_scrub(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS job_key_scrub (id INTEGER PRIMARY KEY CHECK (id = 1), rules_version INTEGER NOT NULL, job_rev INTEGER NOT NULL, event_seq INTEGER NOT NULL);",
    )
}

/// The twenty-first step (schema version 21): no table changes. From it an
/// open ask may keep a View's request for more folders
/// (`sidebar_page.allow_paths`), a command a build before does not know, so
/// it would fail on every read of the open asks; and a View's approvals
/// keep the rules and the schedule they were given for
/// (`SidebarPageApproval::policy_version`, `approved_schedule_ms`), which
/// such a build would drop unread and run a schedule nobody approved. The
/// version is what makes it refuse the record, untouched.
///
/// Approvals kept before it are left as they are: they read as given under
/// no rules (`policy_version` 0) and let nothing run until their machine's
/// owner approves again, in the live version and any brought back.
pub(crate) fn mark_view_consent(_conn: &Connection) -> rusqlite::Result<()> {
    Ok(())
}

/// The twenty-second step (schema version 22): no table changes. From it
/// the sizes a sandbox provider says it has, kept in the workspace's row
/// (`sandbox_providers[].resources`), may hold a fraction of a GiB
/// (`ram_gb` and `default_ram_gb`: E2B's default is `0.5`). A build before
/// reads whole numbers alone, so it would open the record and then fail on
/// every read of the workspace; the version is what makes it refuse such a
/// record, untouched.
pub(crate) fn mark_fractional_ram_gb(_conn: &Connection) -> rusqlite::Result<()> {
    Ok(())
}

/// The twenty-third step (schema version 23): how replies are read aloud
/// (`r_tts`, Hub-Served TTS), one row. A new table, so nothing is
/// backfilled: none kept reads as the device's own voices. From it an open
/// ask may hold a `tts.*` command too, which a build before does not know,
/// so it would fail on every read of the open asks; the version is what
/// makes it refuse such a record, untouched.
pub(crate) fn create_tts(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(&kinds_ddl(TTS_KINDS.iter()))
}

/// The upgrade tests' step (schema version 24, the `next-schema` feature):
/// a table backfilled from every event there is, and indexed. Real work
/// over the rows a record holds, so a migration that takes a while is what
/// the swap is shown with.
#[cfg(feature = "next-schema")]
pub(crate) fn create_next(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS event_kinds (seq INTEGER PRIMARY KEY, kind TEXT NOT NULL, at INTEGER NOT NULL);\n\
         INSERT OR IGNORE INTO event_kinds (seq, kind, at) SELECT seq, kind, at FROM events;\n\
         CREATE INDEX IF NOT EXISTS event_kinds_kind ON event_kinds(kind, at);",
    )
}

/// The record's first shape (schema version 1): every table but the
/// wiki's and the Assistant's. Frozen: what a later step adds is not made
/// here.
pub(crate) fn create_first(conn: &Connection) -> rusqlite::Result<()> {
    let mut ddl = kinds_ddl(
        RowKind::ALL
            .iter()
            .filter(|kind| !WIKI_KINDS.contains(kind) && !ASSISTANT_KINDS.contains(kind) && !WIKI_ASSET_KINDS.contains(kind) && !OUTWARD_ACTION_KINDS.contains(kind) && !SKILL_MCP_KINDS.contains(kind) && !SIDEBAR_PAGE_KINDS.contains(kind) && !INTEGRATION_KINDS.contains(kind) && !DELIVERABLE_KINDS.contains(kind) && !DECISION_KINDS.contains(kind) && !INTEGRATION_SESSION_KINDS.contains(kind) && !ASSISTANT_NOTE_KINDS.contains(kind) && !COMPOSER_KINDS.contains(kind) && !TTS_KINDS.contains(kind)),
    );
    ddl.push_str(
        "CREATE TABLE IF NOT EXISTS events (\
           seq INTEGER PRIMARY KEY, rev INTEGER NOT NULL, at INTEGER NOT NULL, actor TEXT NOT NULL, \
           cause TEXT, kind TEXT NOT NULL, row_kind TEXT NOT NULL, row_id TEXT NOT NULL, detail TEXT NOT NULL);\n\
         CREATE INDEX IF NOT EXISTS events_rev ON events(rev);\n\
         CREATE INDEX IF NOT EXISTS events_cause ON events(cause);\n\
         CREATE INDEX IF NOT EXISTS events_row ON events(row_kind, row_id);\n\
         CREATE TABLE IF NOT EXISTS commands (\
           id TEXT PRIMARY KEY, hash TEXT NOT NULL, rev INTEGER NOT NULL, output TEXT NOT NULL) WITHOUT ROWID;\n\
         CREATE INDEX IF NOT EXISTS commands_rev ON commands(rev);\n\
         CREATE TABLE IF NOT EXISTS wait_edge (\
           item TEXT NOT NULL, on_kind TEXT NOT NULL, on_id TEXT NOT NULL, \
           PRIMARY KEY (item, on_kind, on_id)) WITHOUT ROWID;\n\
         CREATE INDEX IF NOT EXISTS wait_edge_on ON wait_edge(on_kind, on_id);\n",
    );
    ddl.push_str(REGISTRY);
    ddl.push_str(&format!("CREATE INDEX IF NOT EXISTS idx_treg_hist_told ON thread_registry_history(thread_id) {REG_HISTORY_TOLD};\n"));
    ddl.push_str(BOARD);
    conn.execute_batch(&ddl)
}

/// The second step (schema version 2): a project's wiki, its revisions,
/// its Hive Review schedule, and the search index over its pages.
pub(crate) fn create_wiki(conn: &Connection) -> rusqlite::Result<()> {
    let mut ddl = kinds_ddl(WIKI_KINDS.iter());
    ddl.push_str(WIKI);
    conn.execute_batch(&ddl)
}

/// The third step (schema version 3): the Assistant's held requests,
/// pre-approvals, audit, agent-to-agent messages and subscriptions, and
/// the Memory its sessions stored with the search over it. All new tables,
/// so nothing is backfilled.
pub(crate) fn create_assistant(conn: &Connection) -> rusqlite::Result<()> {
    let mut ddl = kinds_ddl(ASSISTANT_KINDS.iter());
    ddl.push_str(ASSISTANT_MEMORY);
    conn.execute_batch(&ddl)
}

/// The fourth step (schema version 4): the pictures a project's wiki
/// keeps, as rows (`r_wiki_asset`); their bytes stay on the hub's disk. A
/// new table, so nothing is backfilled. Its live index ([`WIKI_ASSETS`])
/// is made on every open, as all of `create` is, so a record from before
/// it gains it with no step of its own.
pub(crate) fn create_wiki_assets(conn: &Connection) -> rusqlite::Result<()> {
    let mut ddl = kinds_ddl(WIKI_ASSET_KINDS.iter());
    ddl.push_str(WIKI_ASSETS);
    conn.execute_batch(&ddl)
}

/// A project's live pictures alone, by id (a `WITHOUT ROWID` index ends in
/// the key): counted from the index alone, and a page of them walked
/// newest first, with no sort and never the whole wiki. Partial, and on
/// `project` alone, so a lookup by its bytes' hash (`project = ? AND at =
/// ?`) still takes `r_wiki_asset_i0`, with two equal columns to this one's
/// one, statistics or none.
const WIKI_ASSETS: &str = "\
CREATE INDEX IF NOT EXISTS r_wiki_asset_project_live ON r_wiki_asset(project) WHERE gone = 0 AND project IS NOT NULL;
";

/// The fifth step (schema version 5): Memory's curated tier, one search
/// index over standing rules, answered asks, wiki pages, outcomes, roles
/// and board posts (`curated_doc`, `curated_fts`), filled from every live
/// row there is (`crate::curated::create`).
pub(crate) fn create_curated(conn: &Connection) -> rusqlite::Result<()> {
    crate::curated::create(conn)
}

/// The curated tier's tables made (and filled, as [`create_curated`]
/// does) where they are not there; where they are, brought in step with
/// the live rows ([`crate::curated::reconcile`]), never made again from
/// nothing. What an enrichment wrote there (alias phrases, the older
/// documents a newer one supersedes) and the names a document went by are
/// the index's alone, with no row to make them again from, so opening a
/// record never drops them.
///
/// Bringing it in step reads every curated row, so it is left out where the
/// record says nothing has changed since it was last done
/// ([`crate::curated::in_step`]), unless `check` asks for it: a schema step
/// ran on this open, or whoever runs the hub wants it. Whatever is done
/// here, `curated_state` says so in the same transaction.
///
/// The tier is a derived index, so what is wrong with it is put right here,
/// and as little as can be keeps a record from opening:
///
/// - Where looking at it fails in SQL, or a search or a change failed on it
///   since ([`crate::curated::doubted`]), what a search finds documents by
///   is made again first ([`crate::curated::mend`]), in a transaction of its
///   own; where a page of that is damaged, which can be neither cleared nor
///   dropped, in tables of its own beside the damaged ones
///   ([`crate::curated::mend_aside`]). Where that fails for damage too, no
///   search and no change of a document would work, so the tier is not left
///   as it is ([`past_damage`]); for anything else, all of it is rolled back
///   and the tier is brought in step as it is, and `curated_state` stays
///   `dirty`, so the next open tries again. Never where its documents are
///   damaged ([`crate::curated::docs_sound`]): the tier is made again, that
///   with it.
/// - Where an open before this one put it out of use
///   ([`crate::curated::put_out`]), it is made again from the live rows:
///   what it holds was not followed since, a purge least of all.
/// - Where its tables are not the shape this build makes
///   ([`crate::curated::shaped_as_built`]), or bringing them in step fails
///   (a table of its own gone, a trigger an older build left), what that did
///   is rolled back and the tier is made again from the live rows.
/// - Where that fails for damage too, the damaged tables are left where they
///   are under another name, and the tier made again beside them; and where
///   not even that can be done, the record opens with the tier out of use
///   ([`past_damage`]). So it is where nothing fails, but a page of what is
///   to be dropped or cleared is not proven to be the tier's alone.
///
/// What says nothing of the tier (busy, a full disk, an I/O error) fails the
/// open wherever it happens, with the tier as it was: the next one tries
/// again.
pub(crate) fn ensure_curated(conn: &Connection, check: bool) -> rusqlite::Result<()> {
    match bring_curated(conn, check) {
        // Never in a caller's transaction: after a damaged page SQLite takes
        // no write until the whole of it is rolled back.
        Err(err) if conn.is_autocommit() && crate::curated::damaged(&err) => past_damage(conn, &err),
        done => done,
    }
}

/// Opens the record past a curated tier that can be neither brought in step
/// nor dropped and made again (`err`): a page under one of its tables is
/// damaged.
///
/// All of its tables are set aside, renamed and never read, and it is made
/// again from the live rows, in one transaction
/// ([`crate::curated::set_tier_aside`]): searches and changes work at once,
/// and only what enrichments wrote is let go, as wherever it is made again.
/// Where that fails (its index over `curated_doc` is damaged, or has pages
/// that may be another's, and SQLite cannot rename it; a live row's own
/// table is damaged), all of it is
/// rolled back and the tier is put out of use until an open can make it
/// ([`crate::curated::put_out`]): nothing is found in it, since who may be
/// given each document could not be checked, and no change is held up by it.
/// Only where that cannot be written either is the record not opened.
fn past_damage(conn: &Connection, err: &rusqlite::Error) -> rusqlite::Result<()> {
    eprintln!("pill-record: warning: the curated tier is damaged and could not be made again in place ({err}): set aside, and made again beside it from the live rows (what enrichments wrote is let go)");
    let beside = |conn: &Connection| {
        crate::curated::set_tier_aside(conn)?;
        make_curated(conn)
    };
    let err = match in_savepoint(conn, "curated_aside", beside) {
        Ok(()) => {
            crate::curated::drop_aside(conn);
            return Ok(());
        }
        Err(err) if transient(&err) => return Err(err),
        Err(err) => err,
    };
    eprintln!("pill-record: warning: the curated tier could not be made again ({err}): Memory finds nothing in it until it is, tried at the next open; what is damaged may be the tier, or a table of the record's own it is made from");
    match in_savepoint(conn, "curated_out", |conn| crate::curated::put_out(conn, false)) {
        Err(err) if !transient(&err) => {
            in_savepoint(conn, "curated_out", |conn| crate::curated::put_out(conn, true))?;
            crate::curated::drop_aside(conn);
            Ok(())
        }
        done => done,
    }
}

/// [`ensure_curated`], but for damage the tier cannot be made again over.
fn bring_curated(conn: &Connection, check: bool) -> rusqlite::Result<()> {
    let there: i64 = conn.query_row("SELECT count(*) FROM sqlite_master WHERE name IN ('curated_doc', 'curated_fts')", [], |row| row.get(0))?;
    if there != 2 {
        return in_savepoint(conn, "curated_create", make_curated);
    }
    if !crate::curated::shaped_as_built(conn)? {
        eprintln!("pill-record: the curated tier's tables are not the shape this build makes: made again from the live rows (what enrichments wrote is let go)");
        return in_savepoint(conn, "curated_rebuild", make_curated);
    }
    match crate::curated::out_of_use(conn) {
        Ok(true) => {
            eprintln!("pill-record: the curated tier was out of use: made again from the live rows (what enrichments wrote is let go)");
            return in_savepoint(conn, "curated_rebuild", make_curated);
        }
        Err(err) if transient(&err) => return Err(err),
        // What does not say so does not take what bringing it in step says
        // either, so that fails and it is made again.
        Ok(false) | Err(_) => {}
    }
    if !check {
        match crate::curated::in_step(conn) {
            Ok(true) => return Ok(()),
            Ok(false) => {}
            Err(err) if transient(&err) => return Err(err),
            Err(err) => eprintln!("pill-record: warning: the curated tier does not read ({err}): checked whole"),
        }
    }
    let doubted = match crate::curated::doubted(conn) {
        Ok(doubted) => doubted,
        Err(err) if transient(&err) => return Err(err),
        Err(_) => true,
    };
    let again = |err: &rusqlite::Error| {
        eprintln!("pill-record: warning: the curated tier could not be brought in step ({err}): rolled back, and made again from the live rows (what enrichments wrote is let go)");
        in_savepoint(conn, "curated_rebuild", make_curated)
    };
    // Before anything is made again for documents that are not to be kept.
    if doubted {
        match crate::curated::docs_sound(conn) {
            Ok(()) => {}
            Err(err) if transient(&err) => return Err(err),
            Err(err) => return again(&err),
        }
    }
    // Never inside another transaction, the check's below or a caller's:
    // where it fails on a damaged page, SQLite takes no write after it, not
    // even past a rollback to a savepoint, until the whole transaction is
    // rolled back. An open has none here; a caller's leaves it to the next.
    let mended = !doubted || conn.is_autocommit() && mend_curated(conn)?;
    // In one transaction where none is open (one commit, not one a
    // write); inside the caller's where one is. A failure is rolled back
    // to here, never half applied.
    let bring_in_step = |conn: &Connection| {
        crate::curated::make_state(conn)?;
        crate::curated::reconcile(conn)?;
        crate::curated::mark_in_step(conn, mended)
    };
    match in_savepoint(conn, "curated_reconcile", bring_in_step) {
        Ok(()) => Ok(()),
        // Busy, locked, a full disk, an I/O error: nothing is wrong with
        // the tier, so what enrichments wrote is never let go for it. The
        // open fails as any other would, and the next one tries again.
        Err(err) if transient(&err) => {
            eprintln!("pill-record: the curated tier could not be brought in step ({err}): rolled back and kept, to be tried again at the next open");
            Err(err)
        }
        Err(err) => again(&err),
    }
}

/// What a search finds documents by made again from their words, in place
/// or, where a page of it is damaged, beside it: whether it was. Nothing is
/// changed where it was not; fails where that is for damage.
fn mend_curated(conn: &Connection) -> rusqlite::Result<bool> {
    let mut mended = in_savepoint(conn, "curated_mend", crate::curated::mend);
    if mended.as_ref().is_err_and(crate::curated::damaged) {
        mended = in_savepoint(conn, "curated_mend_aside", crate::curated::mend_aside);
        if mended.is_ok() {
            eprintln!("pill-record: warning: what Memory's curated index is searched by was damaged: set aside, and made again beside it from the words kept");
            crate::curated::drop_aside(conn);
        }
    }
    match mended {
        Ok(()) => Ok(true),
        // Damaged and not to be replaced: every search and every change of a
        // document would fail on it, so it is not left in use.
        Err(err) if transient(&err) || crate::curated::damaged(&err) => Err(err),
        Err(err) => {
            eprintln!("pill-record: warning: what Memory's curated index is searched by could not be made again ({err}): left as it is, to be tried again at the next open");
            Ok(false)
        }
    }
}

/// The curated tier made from the live rows ([`create_curated`]), and said
/// to be in step with them.
fn make_curated(conn: &Connection) -> rusqlite::Result<()> {
    crate::curated::make_state(conn)?;
    create_curated(conn)?;
    crate::curated::mark_in_step(conn, true)
}

/// Whether an error says nothing of the tier itself, only of this moment:
/// another connection holds the database or a table, the disk is full, an
/// I/O call failed, or memory ran out. Tried again, it may pass.
pub(crate) fn transient(err: &rusqlite::Error) -> bool {
    use rusqlite::ErrorCode::*;
    matches!(err.sqlite_error_code(), Some(DatabaseBusy | DatabaseLocked | DiskFull | SystemIoFailure | OutOfMemory))
}

/// `step` in a savepoint of its own: released where it succeeds, rolled
/// back to where it began where it, or its release, fails. A transaction of
/// its own where none is open, rolled back whole and never left open; nested
/// in the caller's where one is.
fn in_savepoint(conn: &Connection, name: &str, step: impl FnOnce(&Connection) -> rusqlite::Result<()>) -> rusqlite::Result<()> {
    let own = conn.is_autocommit();
    conn.execute_batch(&format!("SAVEPOINT {name}"))?;
    let done = step(conn).and_then(|()| conn.execute_batch(&format!("RELEASE {name}")));
    // SQLite rolls some failures back whole by itself (a full disk).
    if done.is_err() && !conn.is_autocommit() {
        let undo = if own { "ROLLBACK".to_owned() } else { format!("ROLLBACK TO {name}; RELEASE {name}") };
        if let Err(undo) = conn.execute_batch(&undo) {
            eprintln!("pill-record: the curated tier's step was not rolled back: {undo}");
        }
    }
    done
}

/// The sixth step (schema version 6): the outward actions threads record
/// (`r_outward_action`), by project, status and when each last changed. A
/// new table, so nothing is backfilled.
pub(crate) fn create_outward_actions(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(&kinds_ddl(OUTWARD_ACTION_KINDS.iter()))
}

/// The seventh step (schema version 7): the skills and MCP servers the hub
/// keeps (`r_skill`, `r_mcp_server`), a live skill's slug and a live
/// server's name each unique. New tables, so nothing is backfilled; a
/// node's own skills and MCP servers (`r_node`'s JSON) are left as they
/// are, never moved.
pub(crate) fn create_skills_mcp(conn: &Connection) -> rusqlite::Result<()> {
    let mut ddl = kinds_ddl(SKILL_MCP_KINDS.iter());
    ddl.push_str(SKILLS_MCP);
    conn.execute_batch(&ddl)
}

/// The ninth step (schema version 9): integrations' connections, named
/// profiles, places' access, Allow once grants and access requests (new
/// tables). Nothing is backfilled here: Git accounts are moved to profiles
/// by `hub.integration_migrate_git`, a command, so the move is a record
/// event of its own and a rollback before it finds its tables empty.
pub(crate) fn create_integrations(conn: &Connection) -> rusqlite::Result<()> {
    let mut ddl = kinds_ddl(INTEGRATION_KINDS.iter());
    ddl.push_str(INTEGRATIONS);
    conn.execute_batch(&ddl)
}

/// One live connection for each integration, and a live profile's slug is
/// unique in its integration.
const INTEGRATIONS: &str = "\
CREATE UNIQUE INDEX IF NOT EXISTS r_integration_connection_one ON r_integration_connection(integration_id) WHERE gone = 0;
CREATE UNIQUE INDEX IF NOT EXISTS r_integration_profile_slug ON r_integration_profile(integration_id, slug) WHERE gone = 0;
";

/// The thirteenth step (schema version 13): the decisions a project's
/// conversations settled (`r_decision`, Wave HM-5), by project, status and
/// when each was decided. A new table, so nothing is backfilled: the
/// curated tier takes each decision as it is written.
pub(crate) fn create_decisions(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(&kinds_ddl(DECISION_KINDS.iter()))
}

/// The fourteenth step (schema version 14): where a wiki page, a wiki
/// revision, a board message or a decision got its words from a
/// retention-bound integration (`retention_provenance`, kept beside the
/// rows by `crate::provenance`), indexed by integration, profile and time
/// so a disconnect or the hourly sweep finds what it purges without
/// reading any other row. A new table; no row is tagged before it, so
/// nothing is backfilled.
pub(crate) fn create_retention_provenance(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(crate::provenance::DDL)
}

/// The fifteenth step (schema version 15): the metered integration
/// sessions the hub supervises (`r_integration_session`, NI-P4): a cloud
/// simulator, a cloud browser, a vault opened for a while. A new table,
/// so nothing is backfilled.
pub(crate) fn create_integration_sessions(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(&kinds_ddl(INTEGRATION_SESSION_KINDS.iter()))
}

/// The sixteenth step (schema version 16): the notes the owner's
/// assistant and the conversations that share its hive mind keep for one
/// another (`r_assistant_note`, Assistant Hive Mind S1), by scope, status,
/// contact and when each was written. A new table, so nothing is
/// backfilled: the curated tier takes each note as it is written.
pub(crate) fn create_assistant_notes(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(&kinds_ddl(ASSISTANT_NOTE_KINDS.iter()))
}

/// The nineteenth step (schema version 19): the composer's prompt snippets
/// (`r_snippet`, C12), by project and slug, and the drafts members have not
/// sent (`r_composer_draft`, C13), by member and thread. New tables, so
/// nothing is backfilled: what a screen kept to itself it sends once.
pub(crate) fn create_composer(conn: &Connection) -> rusqlite::Result<()> {
    let mut ddl = kinds_ddl(COMPOSER_KINDS.iter());
    ddl.push_str(COMPOSER);
    conn.execute_batch(&ddl)
}

/// A live snippet's slug is unique in its place (its project, or Home: no
/// project, said as `''` since two NULLs are never equal); one with no slug
/// is left out. And the drafts in threads alone, which auto-settle reads
/// every sweep and a removed thread's go by.
const COMPOSER: &str = "\
CREATE UNIQUE INDEX IF NOT EXISTS idx_snippet_scope_slug ON r_snippet(COALESCE(project, ''), slug) WHERE gone = 0 AND slug != '';
CREATE INDEX IF NOT EXISTS idx_composer_draft_thread ON r_composer_draft(thread, gone) WHERE thread IS NOT NULL;
";

/// The twentieth step (schema version 20): a job's thread and state beside
/// its JSON, on every job there is, removed ones too, and [`JOB_KEYS`] over
/// them.
///
/// Made again on every open, as all of `create` is (`SqliteStore::with`):
/// the jobs are read and written only where a column was not there yet, so
/// a record already at this version opens without a look at any of them.
/// Backfilled before the index is made, so it is built once, over what the
/// rows hold.
pub(crate) fn create_job_columns(conn: &Connection) -> rusqlite::Result<()> {
    let have = columns(conn, "r_job")?;
    let mut added = false;
    for col in ["thread", "state"] {
        if !have.contains_key(col) {
            conn.execute_batch(&format!("ALTER TABLE r_job ADD COLUMN \"{col}\" TEXT;"))?;
            added = true;
        }
    }
    if added {
        conn.execute_batch(JOB_COLUMNS)?;
    }
    conn.execute_batch(JOB_KEYS)
}

/// Every job's columns from what its body says.
pub(crate) const JOB_COLUMNS: &str = "UPDATE r_job SET thread = json_extract(body, '$.thread'), state = json_extract(body, '$.state');\n";

/// The jobs' keys, by id (`store::job_keys_sql`, `store::JOB_THREADS`),
/// answered from this index alone: no job's row is opened, so none of the
/// output and commands their bodies hold is read off the disk.
///
/// Real columns, never `json_extract`: SQLite goes back to the row for an
/// expression's value even where the index holds it. Led by `id`, with
/// `gone` after it and no `WHERE`: led by `gone`, or partial on
/// `gone = 0`, SQLite takes it for reads of whole live jobs too
/// (`SqliteStore::all`, `feed::rows_in`, `reduce::job::retire`), a seek
/// back to the row for each of them.
const JOB_KEYS: &str = "\
CREATE INDEX IF NOT EXISTS r_job_keys ON r_job(id, gone, rev, thread, state);
";

/// A live skill's slug, and a live MCP server's name, is unique.
const SKILLS_MCP: &str = "\
CREATE UNIQUE INDEX IF NOT EXISTS r_skill_slug ON r_skill(slug) WHERE gone = 0;
CREATE UNIQUE INDEX IF NOT EXISTS r_mcp_server_name ON r_mcp_server(name) WHERE gone = 0;
";

/// The eighth step (schema version 8): the pages agents make for a
/// project's sidebar or Home's (`r_sidebar_page`) and their entries
/// (`r_sidebar_page_entry`), each live slug unique on its sidebar and each
/// live entry unique by page, kind and key. New tables, so nothing is
/// backfilled.
pub(crate) fn create_sidebar_pages(conn: &Connection) -> rusqlite::Result<()> {
    let mut ddl = kinds_ddl(SIDEBAR_PAGE_KINDS.iter());
    ddl.push_str(SIDEBAR_PAGES);
    conn.execute_batch(&ddl)
}

/// A live page's slug is unique on its sidebar, and a live entry by its
/// page, kind and key: a removed one's marker keeps neither.
const SIDEBAR_PAGES: &str = "\
CREATE UNIQUE INDEX IF NOT EXISTS r_sidebar_page_slug ON r_sidebar_page(scope, slug) WHERE gone = 0;
CREATE UNIQUE INDEX IF NOT EXISTS r_sidebar_page_entry_key ON r_sidebar_page_entry(page, kind, key) WHERE gone = 0;
";

/// The tenth step (schema version 10): deliverables (`r_deliverable`),
/// their revisions (`r_deliverable_revision`, `seq` unique within a
/// deliverable), the notes anchored on them (`r_deliverable_note`) and
/// what notices and asks pin (`r_deliverable_pin`). New tables, so nothing
/// is backfilled: a page's notes (`r_note`), notices and asks are left as
/// they are.
pub(crate) fn create_deliverables(conn: &Connection) -> rusqlite::Result<()> {
    let mut ddl = kinds_ddl(DELIVERABLE_KINDS.iter());
    ddl.push_str(DELIVERABLES);
    conn.execute_batch(&ddl)
}

/// A live revision's place in its deliverable's lineage is its alone; a
/// live deliverable is found by its source key (project, scope and source)
/// at once.
const DELIVERABLES: &str = "\
CREATE UNIQUE INDEX IF NOT EXISTS r_deliverable_revision_seq ON r_deliverable_revision(deliverable, seq) WHERE gone = 0;
CREATE INDEX IF NOT EXISTS idx_deliverable_source_key ON r_deliverable(source_key) WHERE gone = 0;
";

/// The twelfth step (schema version 12): contact wikis. A page, its search
/// row and a picture are a project's or a contact's: `contact` on
/// `r_wiki_page`, `r_wiki_asset` and `wiki_fts` (a contact's search row
/// keeps `project` empty), each indexed, and a slug unique in its
/// contact's wiki as in its project's. Every row there is a project's, so
/// nothing is backfilled.
///
/// Made again on every open, as all of `create` is (`SqliteStore::with`):
/// a column is added only where it is not there yet, since `ALTER TABLE
/// ... ADD COLUMN` has no `IF NOT EXISTS`.
pub(crate) fn create_contact_wikis(conn: &Connection) -> rusqlite::Result<()> {
    for table in ["r_wiki_page", "r_wiki_asset", "wiki_fts"] {
        if !columns(conn, table)?.contains_key("contact") {
            conn.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN \"contact\" TEXT;"))?;
        }
    }
    conn.execute_batch(CONTACT_WIKI_INDEXES)
}

const CONTACT_WIKI_INDEXES: &str = "\
CREATE INDEX IF NOT EXISTS r_wiki_page_contact ON r_wiki_page(contact, archived);
CREATE UNIQUE INDEX IF NOT EXISTS r_wiki_page_contact_slug ON r_wiki_page(contact, slug);
CREATE INDEX IF NOT EXISTS r_wiki_asset_contact ON r_wiki_asset(contact, at);
CREATE INDEX IF NOT EXISTS r_wiki_asset_contact_live ON r_wiki_asset(contact) WHERE gone = 0 AND contact IS NOT NULL;
CREATE INDEX IF NOT EXISTS wiki_fts_contact ON wiki_fts(contact);
";

/// A slug is unique in its project. The words of every page are
/// searchable: `wiki_fts` ties each search row to its page, since the row
/// tables have no rowid, and says whether the page is archived, so a
/// search leaves archived pages out in its query, before its limit.
const WIKI: &str = "\
CREATE UNIQUE INDEX IF NOT EXISTS r_wiki_page_slug ON r_wiki_page(project, slug);
CREATE TABLE IF NOT EXISTS wiki_fts (\
  fts INTEGER PRIMARY KEY, page TEXT NOT NULL UNIQUE, project TEXT NOT NULL, \
  archived INTEGER NOT NULL DEFAULT 0);
CREATE VIRTUAL TABLE IF NOT EXISTS wiki_page_fts USING fts5 (\
  slug, title, summary, body, \
  tokenize = \"unicode61 remove_diacritics 2 tokenchars '_-./'\");
";

/// The thread work registry: one row a thread with what it says it does
/// now and where it sits among the threads that started it, every revision
/// of that, the words of every revision for search, and when a thread was
/// last reminded of it. Not rows of the feed: no client holds them.
const REGISTRY: &str = "\
CREATE TABLE IF NOT EXISTS thread_registry (\
  thread_id TEXT PRIMARY KEY, project_id TEXT, compartment_id TEXT, root_thread TEXT NOT NULL, \
  parent_thread TEXT, depth INTEGER NOT NULL DEFAULT 0, role_id TEXT, state TEXT NOT NULL, \
  current_title TEXT NOT NULL, current_desc TEXT NOT NULL, focus_paths_json TEXT NOT NULL DEFAULT '[]', \
  lineage_json TEXT NOT NULL, registered_at INTEGER NOT NULL, updated_at INTEGER NOT NULL, \
  verified_at INTEGER NOT NULL, finished_at INTEGER, last_nudged_at INTEGER, \
  revision_count INTEGER NOT NULL DEFAULT 1) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS idx_treg_project_state_updated ON thread_registry(project_id, state, updated_at DESC);
CREATE INDEX IF NOT EXISTS idx_treg_project_finished ON thread_registry(project_id, finished_at DESC);
CREATE INDEX IF NOT EXISTS idx_treg_root ON thread_registry(root_thread, depth, registered_at);
CREATE INDEX IF NOT EXISTS idx_treg_parent ON thread_registry(parent_thread);
CREATE INDEX IF NOT EXISTS idx_treg_nudge_due ON thread_registry(state, verified_at, last_nudged_at);
CREATE INDEX IF NOT EXISTS idx_treg_updated ON thread_registry(updated_at DESC, thread_id DESC);
CREATE TABLE IF NOT EXISTS thread_registry_history (\
  thread_id TEXT NOT NULL, seq INTEGER NOT NULL, project_id TEXT, at INTEGER NOT NULL, \
  title TEXT NOT NULL, short_desc TEXT NOT NULL, focus_paths_json TEXT NOT NULL DEFAULT '[]', \
  by_json TEXT NOT NULL, reason TEXT NOT NULL, fts_rowid INTEGER, \
  PRIMARY KEY (thread_id, seq)) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS idx_treg_hist_project_at ON thread_registry_history(project_id, at DESC);
CREATE VIRTUAL TABLE IF NOT EXISTS thread_registry_fts USING fts5 (\
  thread_id UNINDEXED, project_id UNINDEXED, seq UNINDEXED, title, short_desc, focus_paths, \
  tokenize = 'unicode61 remove_diacritics 2');
CREATE TABLE IF NOT EXISTS thread_registry_nudge (\
  thread_id TEXT PRIMARY KEY, at INTEGER NOT NULL) WITHOUT ROWID;
";

/// What the board keeps beside its rows: a handle and a channel path are
/// unique, a board's seqs are unique, and the words of every message are
/// searchable. The search index is contentless (nothing is stored twice)
/// and its rows can be deleted; `board_fts` ties each of its rowids to the
/// message it indexes, since the row tables have no rowid.
const BOARD: &str = "\
CREATE UNIQUE INDEX IF NOT EXISTS r_thread_handle ON r_thread(handle) WHERE handle IS NOT NULL;
CREATE UNIQUE INDEX IF NOT EXISTS r_board_channel_path ON r_board_channel(project, path);
CREATE UNIQUE INDEX IF NOT EXISTS r_board_post_seq ON r_board_post(project, seq);
CREATE TABLE IF NOT EXISTS board_fts (\
  fts INTEGER PRIMARY KEY, post TEXT NOT NULL UNIQUE, project TEXT NOT NULL, path TEXT NOT NULL, seq INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS board_fts_project ON board_fts(project, seq);
CREATE VIRTUAL TABLE IF NOT EXISTS board_post_fts USING fts5 (\
  body, labels, content='', contentless_delete=1, \
  tokenize = \"unicode61 remove_diacritics 2 tokenchars '_-./='\");
";

/// What message-assistant sessions stored into Memory said, tagged with
/// their contact, tier and line (`context: message_assistant`), and the
/// words of each for search. Only sessions whose contact stores memory
/// (`memory_store`) are written here. Not rows of the feed.
const ASSISTANT_MEMORY: &str = "\
CREATE TABLE IF NOT EXISTS assistant_memory (\
  id INTEGER PRIMARY KEY, thread_id TEXT NOT NULL, contact_id TEXT NOT NULL, contact_name TEXT NOT NULL, \
  contact_tier TEXT NOT NULL, line TEXT NOT NULL, agent INTEGER NOT NULL DEFAULT 0, at INTEGER NOT NULL, \
  speaker TEXT NOT NULL, text TEXT NOT NULL);
CREATE INDEX IF NOT EXISTS idx_amem_contact_at ON assistant_memory(contact_id, at DESC);
CREATE INDEX IF NOT EXISTS idx_amem_thread_at ON assistant_memory(thread_id, at);
CREATE VIRTUAL TABLE IF NOT EXISTS assistant_memory_fts USING fts5 (\
  text, tokenize = 'unicode61 remove_diacritics 2');
";

/// The columns every row table has before the kind's own.
const ROW_COLS: &[(&str, &str)] = &[
    ("id", "TEXT"),
    ("rev", "INTEGER"),
    ("created_rev", "INTEGER"),
    ("gone", "INTEGER"),
    ("body", "TEXT"),
];

/// The tables beside the rows, with their columns.
const CORE_TABLES: &[(&str, &[(&str, &str)])] = &[
    (
        "events",
        &[
            ("seq", "INTEGER"),
            ("rev", "INTEGER"),
            ("at", "INTEGER"),
            ("actor", "TEXT"),
            ("cause", "TEXT"),
            ("kind", "TEXT"),
            ("row_kind", "TEXT"),
            ("row_id", "TEXT"),
            ("detail", "TEXT"),
        ],
    ),
    (
        "commands",
        &[
            ("id", "TEXT"),
            ("hash", "TEXT"),
            ("rev", "INTEGER"),
            ("output", "TEXT"),
        ],
    ),
    (
        "wait_edge",
        &[("item", "TEXT"), ("on_kind", "TEXT"), ("on_id", "TEXT")],
    ),
    (
        "thread_registry",
        &[
            ("thread_id", "TEXT"),
            ("project_id", "TEXT"),
            ("compartment_id", "TEXT"),
            ("root_thread", "TEXT"),
            ("parent_thread", "TEXT"),
            ("depth", "INTEGER"),
            ("role_id", "TEXT"),
            ("state", "TEXT"),
            ("current_title", "TEXT"),
            ("current_desc", "TEXT"),
            ("focus_paths_json", "TEXT"),
            ("lineage_json", "TEXT"),
            ("registered_at", "INTEGER"),
            ("updated_at", "INTEGER"),
            ("verified_at", "INTEGER"),
            ("finished_at", "INTEGER"),
            ("last_nudged_at", "INTEGER"),
            ("revision_count", "INTEGER"),
        ],
    ),
    (
        "thread_registry_history",
        &[
            ("thread_id", "TEXT"),
            ("seq", "INTEGER"),
            ("project_id", "TEXT"),
            ("at", "INTEGER"),
            ("title", "TEXT"),
            ("short_desc", "TEXT"),
            ("focus_paths_json", "TEXT"),
            ("by_json", "TEXT"),
            ("reason", "TEXT"),
            ("fts_rowid", "INTEGER"),
        ],
    ),
    (
        "thread_registry_fts",
        &[
            ("thread_id", ""),
            ("project_id", ""),
            ("seq", ""),
            ("title", ""),
            ("short_desc", ""),
            ("focus_paths", ""),
        ],
    ),
    (
        "thread_registry_nudge",
        &[("thread_id", "TEXT"), ("at", "INTEGER")],
    ),
    (
        "board_fts",
        &[
            ("fts", "INTEGER"),
            ("post", "TEXT"),
            ("project", "TEXT"),
            ("path", "TEXT"),
            ("seq", "INTEGER"),
        ],
    ),
    ("board_post_fts", &[("body", ""), ("labels", "")]),
    (
        "wiki_fts",
        &[
            ("fts", "INTEGER"),
            ("page", "TEXT"),
            ("project", "TEXT"),
            ("archived", "INTEGER"),
            ("contact", "TEXT"),
        ],
    ),
    (
        "wiki_page_fts",
        &[("slug", ""), ("title", ""), ("summary", ""), ("body", "")],
    ),
    (
        "assistant_memory",
        &[
            ("id", "INTEGER"),
            ("thread_id", "TEXT"),
            ("contact_id", "TEXT"),
            ("contact_name", "TEXT"),
            ("contact_tier", "TEXT"),
            ("line", "TEXT"),
            ("agent", "INTEGER"),
            ("at", "INTEGER"),
            ("speaker", "TEXT"),
            ("text", "TEXT"),
        ],
    ),
    ("assistant_memory_fts", &[("text", "")]),
    (
        "curated_doc",
        &[
            ("fts", "INTEGER"),
            ("doc_id", "TEXT"),
            ("kind", "TEXT"),
            ("row_id", "TEXT"),
            ("project_id", "TEXT"),
            ("compartment_id", "TEXT"),
            ("thread_id", "TEXT"),
            ("contact_id", "TEXT"),
            ("role_id", "TEXT"),
            ("audience", "TEXT"),
            ("path", "TEXT"),
            ("at", "INTEGER"),
            ("title", "TEXT"),
            ("superseded_by", "TEXT"),
            ("answered_by", "TEXT"),
        ],
    ),
    ("curated_fts", &[("title", ""), ("heading", ""), ("body", ""), ("alias", "")]),
    (
        "retention_provenance",
        &[("row_kind", "TEXT"), ("row_id", "TEXT"), ("integration_id", "TEXT"), ("profile_id", "TEXT"), ("at", "INTEGER")],
    ),
    ("board_seq_floor", &[("project", "TEXT"), ("seq", "INTEGER")]),
    ("rollback_reconciled", &[("rollback_id", "TEXT"), ("at", "INTEGER")]),
    ("rollback_rev_gaps", &[("rollback_id", "TEXT"), ("restored_rev", "INTEGER"), ("floor_rev", "INTEGER"), ("at", "INTEGER")]),
    ("job_key_scrub", &[("id", "INTEGER"), ("rules_version", "INTEGER"), ("job_rev", "INTEGER"), ("event_seq", "INTEGER")]),
];

/// The indexes beside the rows, with their columns.
const CORE_INDEXES: &[(&str, &[&str])] = &[
    ("events_rev", &["rev"]),
    ("events_cause", &["cause"]),
    ("events_row", &["row_kind", "row_id"]),
    ("commands_rev", &["rev"]),
    ("wait_edge_on", &["on_kind", "on_id"]),
    (
        "idx_treg_project_state_updated",
        &["project_id", "state", "updated_at"],
    ),
    ("idx_treg_project_finished", &["project_id", "finished_at"]),
    ("idx_treg_root", &["root_thread", "depth", "registered_at"]),
    ("idx_treg_parent", &["parent_thread"]),
    (
        "idx_treg_nudge_due",
        &["state", "verified_at", "last_nudged_at"],
    ),
    ("idx_treg_updated", &["updated_at", "thread_id"]),
    ("idx_treg_hist_project_at", &["project_id", "at"]),
    ("idx_treg_hist_told", &["thread_id"]),
    ("r_thread_handle", &["handle"]),
    ("r_board_channel_path", &["project", "path"]),
    ("r_board_post_seq", &["project", "seq"]),
    ("board_fts_project", &["project", "seq"]),
    ("r_wiki_page_slug", &["project", "slug"]),
    ("r_wiki_page_contact", &["contact", "archived"]),
    ("r_wiki_page_contact_slug", &["contact", "slug"]),
    ("r_wiki_asset_contact", &["contact", "at"]),
    ("r_wiki_asset_project_live", &["project"]),
    ("r_wiki_asset_contact_live", &["contact"]),
    ("wiki_fts_contact", &["contact"]),
    ("r_sidebar_page_slug", &["scope", "slug"]),
    ("r_sidebar_page_entry_key", &["page", "kind", "key"]),
    ("idx_amem_contact_at", &["contact_id", "at"]),
    ("idx_amem_thread_at", &["thread_id", "at"]),
    ("curated_doc_scope", &["audience", "project_id", "kind", "at"]),
    ("retention_prov_lookup", &["integration_id", "profile_id", "at"]),
    ("retention_prov_at", &["integration_id", "at"]),
    ("idx_composer_draft_thread", &["thread", "gone"]),
    ("r_job_keys", &["id", "gone", "rev", "thread", "state"]),
];

/// The partial indexes among [`CORE_INDEXES`] (and one on an expression,
/// which has no column to name there), with the `WHERE` each must
/// keep: a query reads one only when its own terms imply it, so the same
/// columns without it would leave a wiki's live pictures counted and paged
/// by a scan of every picture its scope ever had.
const PARTIAL_INDEXES: &[(&str, &str)] = &[
    ("r_wiki_asset_project_live", "WHERE gone = 0 AND project IS NOT NULL"),
    ("r_wiki_asset_contact_live", "WHERE gone = 0 AND contact IS NOT NULL"),
    ("idx_snippet_scope_slug", "(COALESCE(project, ''), slug) WHERE gone = 0 AND slug != ''"),
    ("idx_composer_draft_thread", "WHERE thread IS NOT NULL"),
    ("idx_treg_hist_told", REG_HISTORY_TOLD),
];

/// A table's columns and their declared types, as SQLite has them.
fn columns(conn: &Connection, table: &str) -> rusqlite::Result<HashMap<String, String>> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info(\"{table}\")"))?;
    let cols = stmt
        .query_map([], |row| {
            Ok((row.get::<_, String>(1)?, row.get::<_, String>(2)?))
        })?
        .collect::<Result<HashMap<_, _>, _>>()?;
    Ok(cols)
}

/// An index's columns in order, or `None` when it is not there. A column
/// made from an expression has no name and shows as `None`.
fn index_columns(conn: &Connection, index: &str) -> rusqlite::Result<Option<Vec<Option<String>>>> {
    let there: bool = conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name = ?",
        [index],
        |row| row.get::<_, i64>(0).map(|n| n > 0),
    )?;
    if !there {
        return Ok(None);
    }
    let mut stmt = conn.prepare(&format!("PRAGMA index_info(\"{index}\")"))?;
    let cols = stmt
        .query_map([], |row| row.get::<_, Option<String>>(2))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Some(cols))
}

/// Why the record's tables are not what this build declares.
#[derive(Debug, thiserror::Error)]
pub enum SchemaError {
    #[error("the record's tables differ from this build's schema: {0}")]
    Drift(String),
    #[error("sqlite: {0}")]
    Sql(#[from] rusqlite::Error),
}

fn drift(what: String) -> SchemaError {
    SchemaError::Drift(what)
}

fn check_table(conn: &Connection, table: &str, want: &[(&str, &str)]) -> Result<(), SchemaError> {
    let have = columns(conn, table)?;
    if have.is_empty() {
        return Err(drift(format!("table {table} is missing")));
    }
    for (col, ty) in want {
        match have.get(*col) {
            None => return Err(drift(format!("table {table} has no column \"{col}\""))),
            Some(found) if !found.eq_ignore_ascii_case(ty) => {
                return Err(drift(format!(
                    "column {table}.\"{col}\" is {found}, not {ty}"
                )))
            }
            Some(_) => {}
        }
    }
    Ok(())
}

fn check_index(conn: &Connection, index: &str, want: &[&str]) -> Result<(), SchemaError> {
    let Some(have) = index_columns(conn, index)? else {
        return Err(drift(format!("index {index} is missing")));
    };
    let same = have.len() == want.len()
        && have
            .iter()
            .zip(want)
            .all(|(have, want)| have.as_deref() == Some(*want));
    if !same {
        return Err(drift(format!("index {index} is on {have:?}, not {want:?}")));
    }
    Ok(())
}

/// An index's own text, as SQLite keeps it, or `None` when it is not there.
fn index_sql(conn: &Connection, index: &str) -> rusqlite::Result<Option<String>> {
    conn.query_row(
        "SELECT sql FROM sqlite_master WHERE type = 'index' AND name = ?",
        [index],
        |row| row.get(0),
    )
    .optional()
}

fn check_partial(conn: &Connection, index: &str, predicate: &str) -> Result<(), SchemaError> {
    match index_sql(conn, index)? {
        None => Err(drift(format!("index {index} is missing"))),
        Some(sql) if !sql.contains(predicate) => {
            Err(drift(format!("index {index} is not partial on {predicate}")))
        }
        Some(_) => Ok(()),
    }
}

/// Checks that the record has every table, column and index this build
/// declares: each kind's own columns (`extra_cols`) with their types, its
/// indexes on columns and on what is inside its JSON, and the tables beside
/// the rows, with each partial index's `WHERE` ([`PARTIAL_INDEXES`]). Run on every open, so a record whose shape has drifted from
/// the code is caught there and not by a query that fails later.
///
/// Not Memory's curated tier where it is out of use
/// ([`crate::curated::out_of_use`]): it may be damaged or partly gone, even
/// to be looked at (FTS5 reads its tables to say what columns it has), and
/// nothing reads or writes it until an open makes it again.
pub fn verify(conn: &Connection) -> Result<(), SchemaError> {
    for kind in RowKind::ALL {
        let name = table(*kind);
        let mut want: Vec<(&str, &str)> = ROW_COLS.to_vec();
        want.extend_from_slice(extra_cols(*kind));
        check_table(conn, name, &want)?;
        check_index(conn, &format!("{name}_rev"), &["rev"])?;
        for (n, index) in indexes(*kind).iter().enumerate() {
            let cols: Vec<&str> = index.split(',').map(str::trim).collect();
            check_index(conn, &format!("{name}_i{n}"), &cols)?;
        }
        for (n, expr) in json_indexes(*kind).iter().enumerate() {
            let index = format!("{name}_j{n}");
            match index_sql(conn, &index)? {
                None => return Err(drift(format!("index {index} is missing"))),
                Some(sql) if !sql.contains(expr) => {
                    return Err(drift(format!("index {index} is not on {expr}")))
                }
                Some(_) => {}
            }
        }
    }
    let out = crate::curated::out_of_use(conn)?;
    let left_be = |name: &str| out && crate::curated::CURATED_OBJECTS.contains(&name);
    for (table, cols) in CORE_TABLES.iter().filter(|(table, _)| !left_be(table)) {
        check_table(conn, table, cols)?;
    }
    for (index, cols) in CORE_INDEXES.iter().filter(|(index, _)| !left_be(index)) {
        check_index(conn, index, cols)?;
    }
    for (index, predicate) in PARTIAL_INDEXES {
        check_partial(conn, index, predicate)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sqlite_error(code: i32) -> rusqlite::Error {
        rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(code), Some("synthetic".into()))
    }

    /// The curated tier's shape is checked as any table's is, but where the
    /// tier is said to be out of use: not where nothing says so.
    #[test]
    fn a_curated_tier_out_of_use_is_not_looked_at() {
        for gone in ["DROP INDEX curated_doc_scope", "DROP TABLE curated_doc", "DROP TABLE curated_fts"] {
            let conn = &Connection::open_in_memory().unwrap();
            create(conn).unwrap();
            verify(conn).unwrap();
            conn.execute_batch(gone).unwrap();
            assert!(matches!(verify(conn), Err(SchemaError::Drift(_))), "{gone}: in use");
            crate::curated::put_out(conn, false).unwrap();
            verify(conn).unwrap();
            conn.execute_batch("DROP TABLE curated_state").unwrap();
            assert!(matches!(verify(conn), Err(SchemaError::Drift(_))), "{gone}: nothing says it is out of use");
        }
    }

    /// Only an error about the tier itself makes it again from nothing: a
    /// lock, a full disk or an I/O failure is passed on with the tier kept.
    #[test]
    fn only_a_lasting_error_rebuilds_the_curated_tier() {
        use rusqlite::ffi;
        for code in [ffi::SQLITE_BUSY, ffi::SQLITE_LOCKED, ffi::SQLITE_FULL, ffi::SQLITE_IOERR, ffi::SQLITE_IOERR_WRITE, ffi::SQLITE_BUSY_SNAPSHOT, ffi::SQLITE_NOMEM] {
            assert!(transient(&sqlite_error(code)), "{code} is passing");
        }
        for code in [ffi::SQLITE_ERROR, ffi::SQLITE_CORRUPT, ffi::SQLITE_CONSTRAINT, ffi::SQLITE_MISMATCH, ffi::SQLITE_SCHEMA] {
            assert!(!transient(&sqlite_error(code)), "{code} says something of the tier");
        }
        assert!(!transient(&rusqlite::Error::QueryReturnedNoRows));
    }

    /// Damage the tier is set aside for, met while the record is held by
    /// another or the disk is full: the open fails for that, and nothing of
    /// the tier is touched, named otherwise or put out of use. Once it has
    /// passed, the next open makes the tier again.
    #[test]
    fn a_passing_error_leaves_a_damaged_curated_tier_as_it_is() {
        use rusqlite::ErrorCode::{DatabaseBusy, DiskFull};
        const POSTS: i64 = 60;
        let path = std::env::temp_dir().join(format!("pill-curated-passing-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let conn = Connection::open(&path).unwrap();
        create(&conn).unwrap();
        for n in 0..POSTS {
            let id = format!("bpo_01MA{n:022}");
            let post = serde_json::json!({
                "id": id, "seq": n, "channel": "bch_01M97JDN156SG6Y6BCW7BDJDYG", "project": "prj_01M9KZ0000000000000000000P", "path": "dev/hub",
                "by": { "kind": "hub" }, "body": format!("Plover tally {n} {}", "roost ".repeat(300)), "at": 1, "rev": 1, "created_rev": 1,
            });
            conn.execute("INSERT INTO r_board_post (id, rev, created_rev, gone, body, project) VALUES (?1, 1, 1, 0, ?2, 'prj_01M9KZ0000000000000000000P')", rusqlite::params![id, post.to_string()]).unwrap();
        }
        ensure_curated(&conn, true).unwrap();
        let root: i64 = conn.query_row("SELECT rootpage FROM sqlite_master WHERE name = 'curated_fts_content'", [], |row| row.get(0)).unwrap();
        let size: i64 = conn.query_row("PRAGMA page_size", [], |row| row.get(0)).unwrap();
        drop(conn);
        let mut bytes = std::fs::read(&path).unwrap();
        bytes[((root - 1) * size) as usize..(root * size) as usize].fill(0);
        std::fs::write(&path, bytes).unwrap();

        let left = |conn: &Connection| -> (Vec<String>, i64, bool) {
            let names = conn.prepare("SELECT name || coalesce(sql, '') FROM sqlite_master ORDER BY 1").unwrap().query_map([], |row| row.get(0)).unwrap().collect::<Result<_, _>>().unwrap();
            let docs = conn.query_row("SELECT count(*) FROM curated_doc", [], |row| row.get(0)).unwrap();
            (names, docs, conn.query_row("SELECT stamp LIKE 'derived=%' FROM curated_state", [], |row| row.get(0)).unwrap())
        };
        let was = left(&Connection::open(&path).unwrap());
        assert_eq!((was.1, was.2), (POSTS, true));

        let holder = Connection::open(&path).unwrap();
        holder.execute_batch("BEGIN IMMEDIATE").unwrap();
        let conn = Connection::open(&path).unwrap();
        conn.busy_timeout(std::time::Duration::ZERO).unwrap();
        let busy = ensure_curated(&conn, false).unwrap_err();
        assert_eq!(busy.sqlite_error_code(), Some(DatabaseBusy), "{busy}");
        holder.execute_batch("ROLLBACK").unwrap();
        assert_eq!(left(&conn), was, "held by another");

        let pages: i64 = conn.query_row("PRAGMA page_count", [], |row| row.get(0)).unwrap();
        conn.query_row(&format!("PRAGMA max_page_count = {pages}"), [], |_| Ok(())).unwrap();
        let full = ensure_curated(&conn, false).unwrap_err();
        assert_eq!(full.sqlite_error_code(), Some(DiskFull), "{full}");
        assert!(conn.is_autocommit(), "nothing left open");
        assert_eq!(left(&conn), was, "a full disk");
        drop(conn);

        let conn = Connection::open(&path).unwrap();
        ensure_curated(&conn, false).unwrap();
        let found: i64 = conn.query_row("SELECT count(*) FROM curated_fts JOIN curated_doc d ON d.fts = curated_fts.rowid WHERE curated_fts MATCH 'plover'", [], |row| row.get(0)).unwrap();
        assert_eq!(found, POSTS, "made again once it has passed");
        drop((conn, holder));
        let _ = std::fs::remove_file(&path);
    }

    /// How SQLite will read a query, in its own words.
    fn plan(conn: &Connection, sql: &str) -> String {
        steps(conn, sql).join("; ")
    }

    /// Each step of SQLite's plan for a query. A query with parameters (the
    /// code's own text, `?1` and all) is planned with each bound to NULL:
    /// the plan a record without statistics runs, as every live record is
    /// (neither the record nor the hub runs `ANALYZE`). Once a record has
    /// them, SQLite (built with STAT4) may plan a statement again for the
    /// values bound to it, which this does not show.
    fn steps(conn: &Connection, sql: &str) -> Vec<String> {
        let mut stmt = conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
        let nulls = vec![rusqlite::types::Null; stmt.parameter_count()];
        stmt.query_map(rusqlite::params_from_iter(nulls), |row| row.get::<_, String>(3))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
    }

    /// A wiki's pictures, a project's or a contact's, are counted from
    /// their live index alone and paged newest first along it, with no
    /// sort; a lookup by their bytes' hash still takes the index on
    /// (scope, hash). Before statistics (as every live record is) and
    /// after `ANALYZE` alike.
    #[test]
    fn a_wikis_pictures_are_counted_and_paged_along_their_live_index() {
        let conn = Connection::open_in_memory().unwrap();
        create(&conn).unwrap();
        let name = table(RowKind::WikiAsset);
        {
            let mut insert = conn
                .prepare(&format!("INSERT INTO {name} (id, rev, created_rev, gone, body, project, at, contact) VALUES (?1, 1, 1, ?2, '{{}}', ?3, ?4, ?5)"))
                .unwrap();
            for n in 0..400 {
                let project = format!("prj_{}", n % 4);
                let contact = format!("con_{}", n % 3);
                let gone = (n % 5 == 0) as i64;
                let (project, contact) = if n % 2 == 0 { (Some(project), None) } else { (None, Some(contact)) };
                insert.execute(rusqlite::params![format!("wka_{n:05}"), gone, project, format!("sha256:{n:064}"), contact]).unwrap();
            }
        }
        let the_plans = |when: &str| {
            for (col, live, by_hash) in [("project", "r_wiki_asset_project_live", "r_wiki_asset_i0"), ("contact", "r_wiki_asset_contact_live", "r_wiki_asset_contact")] {
                // `ctx::count`, as `asset_room` and the unqueried list count.
                let sql = format!("SELECT COUNT(*) FROM {name} WHERE gone = 0 AND ({col} = ?)");
                let read = plan(&conn, &sql);
                assert!(read.contains(&format!("USING COVERING INDEX {live}")), "{when} {sql}: {read}");
                // `asset_page`: page one, and the pages after a cursor.
                for older in ["", " AND id < ?"] {
                    let sql = format!("SELECT body FROM {name} WHERE gone = 0 AND ({col} = ?){older} ORDER BY id DESC LIMIT ?");
                    let read = plan(&conn, &sql);
                    assert!(read.contains(&format!("USING INDEX {live}")), "{when} {sql}: {read}");
                    assert!(!read.contains("TEMP B-TREE"), "{when} {sql}: {read}");
                }
                // A lookup by its bytes' hash: `asset_admit` (`ctx::keys`)
                // and the reducer's upload (`ctx.list`).
                for what in ["id", "body"] {
                    let sql = format!("SELECT {what} FROM {name} WHERE gone = 0 AND ({col} = ? AND at = ?)");
                    let read = plan(&conn, &sql);
                    assert!(read.contains(&format!("USING INDEX {by_hash} ")) || read.contains(&format!("USING COVERING INDEX {by_hash} ")), "{when} {sql}: {read}");
                }
            }
        };
        the_plans("before ANALYZE");
        conn.execute_batch("ANALYZE").unwrap();
        the_plans("after ANALYZE");
    }

    /// A wiki's live picture index made again on the same column but whole
    /// (no `WHERE`) is drift, named by the index: its pictures' reads count
    /// on it being partial, which its columns alone do not show.
    #[test]
    fn a_wikis_live_picture_index_without_its_where_is_drift() {
        for (index, col) in [("r_wiki_asset_project_live", "project"), ("r_wiki_asset_contact_live", "contact")] {
            let conn = Connection::open_in_memory().unwrap();
            create(&conn).unwrap();
            verify(&conn).unwrap();
            conn.execute_batch(&format!("DROP INDEX {index}; CREATE INDEX {index} ON r_wiki_asset({col});")).unwrap();
            match verify(&conn) {
                Err(SchemaError::Drift(what)) => assert!(what.contains(index) && what.contains("partial"), "{what}"),
                other => panic!("{index} whole is drift, not {other:?}"),
            }
        }
    }

    /// A project's roles, playbooks and routines, and the workspace's, are
    /// read through the index on their scope's project, not by reading every
    /// row: a workspace holds two roles for every project, its playbooks
    /// grow without bound, and the tick asks every idle project whether its
    /// routines ran.
    #[test]
    fn rows_of_one_scope_are_found_through_the_index() {
        let conn = Connection::open_in_memory().unwrap();
        create(&conn).unwrap();
        for kind in [RowKind::Role, RowKind::Playbook, RowKind::Routine] {
            let name = table(kind);
            for cond in [
                format!("{SCOPE_PROJECT} = 'prj_x'"),
                format!("{SCOPE_PROJECT} IS NULL"),
            ] {
                // The same text `ctx::list` makes.
                let sql = format!("SELECT body FROM {name} WHERE gone = 0 AND ({cond})");
                let read = plan(&conn, &sql);
                assert!(
                    read.contains(&format!("USING INDEX {name}_j0")),
                    "{sql}: {read}"
                );
            }
        }
    }

    /// A scope's live hidden Hive workers (`hub::scope_workers`) and one
    /// project's item and outcome workers under way (`hub::scoped_room`)
    /// are found through their indexes, never by reading every thread.
    #[test]
    fn scoped_hive_workers_are_found_through_their_indexes() {
        let conn = Connection::open_in_memory().unwrap();
        create(&conn).unwrap();
        let name = table(RowKind::Thread);
        // The same text `ctx::list` makes of each read's filter.
        let workers = format!(
            "SELECT body FROM {name} WHERE gone = 0 AND ({THREAD_SCOPE_ID} = 'itm_x' AND project = 'prj_x' AND state != 'archived')"
        );
        let read = plan(&conn, &workers);
        assert!(read.contains(&format!("USING INDEX {name}_j0")), "{workers}: {read}");
        let room = format!(
            "SELECT body FROM {name} WHERE gone = 0 AND ({THREAD_SCOPE_KIND} IN ('item', 'outcome') \
             AND state IN ('running', 'queued', 'warm', 'asleep', 'parked') AND project = 'prj_x')"
        );
        let read = plan(&conn, &room);
        assert!(read.contains(&format!("USING INDEX {name}_j1")), "{room}: {read}");
    }

    /// A project's open asks and its asks answered since a revision, read
    /// by every check-in's digest (`check_in::open_asks`,
    /// `check_in::unasked_on_member`), are found through the index on the
    /// ask's project, state and revision, never by reading every ask in
    /// that state; and when each was last answered, through the index on
    /// an event's row.
    #[test]
    fn a_projects_asks_for_the_digest_are_found_through_their_indexes() {
        let conn = Connection::open_in_memory().unwrap();
        create(&conn).unwrap();
        let name = table(RowKind::Ask);
        // The same text `ctx::list` makes of each read's filter.
        let answered = format!(
            "SELECT body FROM {name} WHERE gone = 0 AND \
             (state = 'answered' AND json_extract(body, '$.project') = 'prj_x' AND rev >= 5)"
        );
        let read = plan(&conn, &answered);
        assert!(read.contains(&format!("USING INDEX {name}_j0")) && read.contains("rev>"), "{answered}: {read}");
        let open = format!("SELECT body FROM {name} WHERE gone = 0 AND (state = 'open' AND json_extract(body, '$.project') = 'prj_x')");
        let read = plan(&conn, &open);
        assert!(read.contains(&format!("USING INDEX {name}_j0")), "{open}: {read}");
        // The open asks that name an item dropped or skipped
        // (`OPEN_ASKS_NAMING_ITEM`): never the settled ones.
        let naming = format!("SELECT body FROM {name} WHERE gone = 0 AND ({OPEN_ASKS_NAMING_ITEM})");
        let read = plan(&conn, &naming);
        assert!(read.contains(&format!("SEARCH {name} USING INDEX")) && read.contains("state=?"), "{naming}: {read}");
        // One item's open asks (`OPEN_ASKS_OF_ITEM`: `hub::item_has_blocking_ask`,
        // `reduce::item::answers_reaching`),
        // through the `item` index, never every open ask (`state, gate`
        // ties without stats, so `+state` keeps it off).
        let n = indexes(RowKind::Ask).iter().position(|i| *i == "item").expect("an index on the ask's item");
        let about = format!("SELECT body FROM {name} WHERE gone = 0 AND ({OPEN_ASKS_OF_ITEM})");
        let read = plan(&conn, &about);
        assert!(read.contains(&format!("USING INDEX {name}_i{n} (item=?)")), "{about}: {read}");
        // A thread's asks answered since its last turn (`answered_since`).
        let n = indexes(RowKind::Ask).iter().position(|i| *i == "thread, state").expect("an index on the ask's thread, then its state");
        let since = format!("SELECT body FROM {name} WHERE gone = 0 AND ({ASKS_OF_THREAD_ANSWERED_SINCE})");
        let read = plan(&conn, &since);
        assert!(read.contains(&format!("USING INDEX {name}_i{n} (thread=? AND state=?)")), "{since}: {read}");
        // `check_in::answered_rev`, with its parameters written in.
        let last = format!(
            "SELECT MAX(rev) FROM events WHERE row_kind = '{}' AND row_id = 'ask_x' AND kind = '{}'",
            RowKind::Ask.as_str(),
            pill_proto::EventKind::AskAnswered.as_str()
        );
        let read = plan(&conn, &last);
        assert!(read.contains("USING INDEX events_row"), "{last}: {read}");
    }

    /// The check-in digest's board reads (`check_in::board_activity`'s
    /// recent posts, projected to the fields it says, and
    /// `check_in::board_depth`'s open tasks for a reader held to its
    /// grants) are found through the indexes on a post's project and
    /// revision, and its project and task state: never every post.
    #[test]
    fn the_digests_board_reads_are_found_through_their_indexes() {
        let conn = Connection::open_in_memory().unwrap();
        create(&conn).unwrap();
        let name = table(RowKind::BoardPost);
        let at = |cols: &str| indexes(RowKind::BoardPost).iter().position(|i| *i == cols).expect(cols);
        let recent = crate::check_in::recent_posts_sql();
        assert!(!recent.contains("SELECT body"), "only the fields it says: {recent}");
        let read = plan(&conn, &recent);
        assert!(read.contains(&format!("USING INDEX {name}_i{} (project=? AND rev>?)", at("project, rev"))), "{recent}: {read}");
        assert!(full_scans(&conn, &recent).is_empty(), "{recent}: {read}");
        let tasks = crate::check_in::open_tasks_sql();
        let read = plan(&conn, &tasks);
        assert!(read.contains(&format!("USING INDEX {name}_i{}", at("project, task_state, seq"))), "{tasks}: {read}");
        assert!(full_scans(&conn, &tasks).is_empty(), "{tasks}: {read}");
    }

    /// A routine's runs since a time, read at every run start for its wakes
    /// today, are found through the index on its routine and start, not by
    /// reading every run of every routine.
    #[test]
    fn a_routines_recent_runs_are_found_through_the_index() {
        let conn = Connection::open_in_memory().unwrap();
        create(&conn).unwrap();
        let name = table(RowKind::Run);
        let sql = format!(
            "SELECT body FROM {name} WHERE gone = 0 AND \
             (json_extract(body, '$.routine') = 'rtn_x' AND json_extract(body, '$.started') > 5)"
        );
        let read = plan(&conn, &sql);
        assert!(read.contains(&format!("USING INDEX {name}_j0")), "{sql}: {read}");
    }

    /// A project's threads made after one (`threads_of_after`, read when a
    /// check-in stopped at a limit is due to be resumed) are found through
    /// the index that names the project first, never by reading every
    /// thread.
    #[test]
    fn a_projects_threads_after_one_are_found_through_the_project_index() {
        let conn = Connection::open_in_memory().unwrap();
        create(&conn).unwrap();
        let name = table(RowKind::Thread);
        let n = indexes(RowKind::Thread).iter().position(|i| *i == "project, state").expect("an index on the project, then the state");
        // The same text `ctx::list` makes.
        let sql = format!("SELECT body FROM {name} WHERE gone = 0 AND (project = 'p' AND id > 'thr_')");
        let read = plan(&conn, &sql);
        assert!(read.contains(&format!("USING INDEX {name}_i{n}")), "{sql}: {read}");
        assert!(full_scans(&conn, &sql).is_empty(), "{sql}: {read}");
    }

    /// An item's or an outcome's hidden workers made after one, archived or
    /// not (`threads_of_scope_after`, read when one stopped at a limit is due
    /// to be resumed), are found through the index on the scope they name,
    /// never by reading every thread, nor every thread of the project.
    #[test]
    fn a_scopes_threads_after_one_are_found_through_the_scope_index() {
        let conn = Connection::open_in_memory().unwrap();
        create(&conn).unwrap();
        let name = table(RowKind::Thread);
        // The same text `ctx::list` makes.
        let sql = format!("SELECT body FROM {name} WHERE gone = 0 AND ({THREAD_SCOPE_ID} = 'itm_x' AND project = 'prj_x' AND id > 'thr_')");
        let read = plan(&conn, &sql);
        assert_eq!(name, "r_thread");
        assert!(read.contains("USING INDEX r_thread_j0"), "{sql}: {read}");
        assert!(full_scans(&conn, &sql).is_empty(), "{sql}: {read}");
    }

    /// The threads running across the workspace (`running_threads`, read
    /// by the runner's stale sweep every 30 s) are found through the index
    /// on their state, not by reading every thread; one place's, role's or
    /// project's running threads keep the index that names it first.
    #[test]
    fn running_threads_are_found_through_the_index_on_their_state() {
        let conn = Connection::open_in_memory().unwrap();
        create(&conn).unwrap();
        let name = table(RowKind::Thread);
        let n = indexes(RowKind::Thread).iter().position(|i| *i == "state").expect("an index on the state alone");
        // The same text `ctx::list` makes.
        let sql = format!("SELECT body FROM {name} WHERE gone = 0 AND (state = 'running')");
        let read = plan(&conn, &sql);
        assert!(read.contains(&format!("USING INDEX {name}_i{n}")), "{sql}: {read}");
        // The registry's read of the running threads in any project.
        let registry = format!("SELECT body FROM {name} WHERE gone = 0 AND (state = 'running' AND project IS NOT NULL)");
        assert!(plan(&conn, &registry).contains(&format!("USING INDEX {name}_i{n}")), "{registry}");
        for (col, first) in [("place", 0), ("role", 1), ("project", 2)] {
            let sql = format!("SELECT COUNT(*) FROM {name} WHERE gone = 0 AND ({col} = 'x' AND state = 'running')");
            let read = plan(&conn, &sql);
            assert!(read.contains(&format!("INDEX {name}_i{first}")), "{sql}: {read}");
        }
    }

    /// The threads that wait on a helper (`run::sweep_settled_helpers`, on
    /// every tick) are found through the index on how many each waits on,
    /// never by reading every thread, on a fresh record and on one from
    /// before the index, opened; with SQLite's statistics too. The reads
    /// that want the threads with none (auto-settle's candidates) keep the
    /// plan they had without it.
    #[test]
    fn threads_waiting_on_helpers_are_found_through_their_index() {
        let name = table(RowKind::Thread);
        let n = json_indexes(RowKind::Thread).iter().position(|e| *e == THREAD_WAITS_ON_HELPERS).expect("an index on the helpers waited on");
        assert_eq!(n, json_indexes(RowKind::Thread).iter().position(|e| *e == THREAD_PROJECT_REV).unwrap() + 1, "appended after what records have already");
        let step = format!("SEARCH {name} USING INDEX {name}_j{n} (<expr>>?)");
        // The same text `ctx::keys` makes.
        let waiting = format!("SELECT id FROM {name} WHERE gone = 0 AND ({})", crate::reduce::run::THREADS_WAITING_ON_HELPERS);
        let candidates = format!("SELECT id FROM {name} WHERE gone = 0 AND ({})", crate::reduce::auto_settle::CANDIDATES);
        let conn = Connection::open_in_memory().unwrap();
        create(&conn).unwrap();
        let mut ddl = String::from("BEGIN;\n");
        for n in 0..300 {
            ddl.push_str(&format!("INSERT INTO {name} (id, rev, created_rev, body, state) VALUES ('thr_quiet_{n:03}', {n}, {n}, json_object('title', 'waits_on_helpers'), 'warm');\n"));
        }
        for (id, waits, gone) in [("thr_a", "json_array('thr_x')", 0), ("thr_b", "json_array('thr_x', 'thr_y')", 0), ("thr_none", "json_array()", 0), ("thr_removed", "json_array('thr_x')", 1)] {
            ddl.push_str(&format!("INSERT INTO {name} (id, rev, created_rev, gone, body, state) VALUES ('{id}', 1, 1, {gone}, json_object('waits_on_helpers', {waits}), 'warm');\n"));
        }
        ddl.push_str("COMMIT;");
        conn.execute_batch(&ddl).unwrap();
        let found = || {
            let mut ids: Vec<String> = conn.prepare(&waiting).unwrap().query_map([], |row| row.get(0)).unwrap().collect::<Result<_, _>>().unwrap();
            ids.sort();
            ids
        };
        let check = |when: &str| {
            assert_eq!(steps(&conn, &waiting), std::slice::from_ref(&step), "{when}");
            assert!(full_scans(&conn, &waiting).is_empty(), "{when}");
            assert_eq!(found(), ["thr_a", "thr_b"], "{when}");
        };
        check("a fresh record");
        let settles = plan(&conn, &candidates);

        // A record from before the index: found by reading every thread until
        // it is opened, which makes it, at the version it had.
        let version = |conn: &Connection| conn.query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0)).unwrap();
        let before = version(&conn);
        conn.execute_batch(&format!("DROP INDEX {name}_j{n};")).unwrap();
        assert!(!full_scans(&conn, &waiting).is_empty(), "the premise: a scan without it");
        assert_eq!(plan(&conn, &candidates), settles, "auto-settle's candidates never read it");
        verify(&conn).expect_err("the index is missing");
        create(&conn).unwrap();
        verify(&conn).unwrap();
        assert_eq!(version(&conn), before, "no new version");
        check("a record from before, opened");

        conn.execute_batch("ANALYZE;").unwrap();
        check("analyzed");
        assert!(!plan(&conn, &candidates).contains(&format!("{name}_j{n}")), "{candidates}");
    }

    /// Whether a thread put a question to a peer not answered yet
    /// (`run::asks_a_peer`, read every time a hidden check-in ends, ~49 ms a
    /// scan on a live record) and every thread that did (`run::peer_askers`,
    /// the hidden workers' sweep) are found through the index on how many
    /// questions a thread holds, never by reading every thread; and what
    /// each finds is what it found before. Auto-settle's candidates, which
    /// want the threads with none, keep the index on their state.
    #[test]
    fn askers_of_peers_are_found_through_the_index_on_questions_held() {
        let name = table(RowKind::Thread);
        let n = json_indexes(RowKind::Thread).iter().position(|e| *e == THREAD_PEER_QUESTIONS).expect("an index on the questions held");
        let index = format!("USING INDEX {name}_j{n}");
        let asks = format!("SELECT COUNT(*) FROM {name} WHERE gone = 0 AND ({})", crate::reduce::run::ASKS_A_PEER);
        let askers = crate::reduce::run::peer_askers_sql();
        let candidates = format!("SELECT id FROM {name} WHERE gone = 0 AND ({})", crate::reduce::auto_settle::CANDIDATES);
        let conn = Connection::open_in_memory().unwrap();
        create(&conn).unwrap();
        // Many threads with none, a few asked, one asked twice by the same
        // asker, one that only names an asker, and an archived one asked.
        let mut ddl = String::from("BEGIN;\n");
        for n in 0..300 {
            ddl.push_str(&format!(
                "INSERT INTO {name} (id, rev, created_rev, body, state) VALUES ('thr_quiet_{n:03}', {n}, {n}, json_object('title', 'thr_a'), 'warm');\n"
            ));
        }
        let asked = |id: &str, from: &[&str], state: &str| {
            let qs: Vec<String> = from.iter().map(|f| format!("json_object('id', 'q', 'from', '{f}')")).collect();
            format!(
                "INSERT INTO {name} (id, rev, created_rev, body, state) VALUES ('{id}', 1, 1, json_object('peer_questions', json_array({})), '{state}');\n",
                qs.join(", ")
            )
        };
        ddl.push_str(&asked("thr_b", &["thr_a", "thr_a"], "warm"));
        ddl.push_str(&asked("thr_c", &["thr_d"], "asleep"));
        ddl.push_str(&asked("thr_e", &["thr_f"], "archived"));
        ddl.push_str("COMMIT;");
        conn.execute_batch(&ddl).unwrap();
        for sql in [&asks, &askers] {
            let read = plan(&conn, sql);
            assert!(read.contains(&index), "{sql}: {read}");
            assert!(full_scans(&conn, sql).iter().all(|s| s.contains("VIRTUAL TABLE")), "{sql}: {read}");
        }
        assert!(!plan(&conn, &candidates).contains(&index), "{candidates}");
        let count = |who: &str| conn.query_row(&asks, [who], |row| row.get::<_, i64>(0)).unwrap();
        assert_eq!(count("thr_a"), 1, "asked twice of one thread");
        assert_eq!(count("thr_d"), 1);
        assert_eq!(count("thr_b"), 0, "asked, not an asker");
        assert_eq!(count("thr_f"), 0, "its peer was archived");
        let mut found: Vec<String> = conn
            .prepare(&askers)
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        found.sort();
        assert_eq!(found, ["thr_a", "thr_d"]);
        // With statistics, as SQLite may plan once a record has them.
        conn.execute_batch("ANALYZE;").unwrap();
        for sql in [&asks, &askers] {
            let read = plan(&conn, sql);
            assert!(read.contains(&index), "analyzed {sql}: {read}");
        }
    }

    /// The threads a hidden check-in started still not archived
    /// (`run::started_child_at_work`, read as each check-in ends and by the
    /// hub's sweep of hidden workers) are found through the index on their
    /// starter, never by reading every thread; and the starter it reads is
    /// the parent first, else the thread that delegated it.
    #[test]
    fn started_threads_are_found_through_the_index_on_their_starter() {
        let name = table(RowKind::Thread);
        let n = json_indexes(RowKind::Thread).iter().position(|e| e.starts_with(THREAD_STARTER)).expect("an index on the starter");
        // Appended after LAT-C's two (`_j3`, `_j4`) and LAT-C2's queue
        // (`_j5`): a record a build of those already opened keeps its own
        // in place.
        assert_eq!(n, 6, "the starter index is r_thread_j6");
        let sql = format!("SELECT COUNT(*) FROM {name} WHERE gone = 0 AND ({THREAD_STARTER} = ? AND state != 'archived')");
        let conn = Connection::open_in_memory().unwrap();
        create(&conn).unwrap();
        let mut ddl = String::from("BEGIN;\n");
        // Many threads, each started by a thread of its own (a delegated
        // worker, a helper), as on a busy record.
        for n in 0..300 {
            ddl.push_str(&format!(
                "INSERT INTO {name} (id, rev, created_rev, body, state) VALUES ('thr_quiet_{n:03}', {n}, {n}, json_object('title', 'thr_a', 'origin', json_object('kind', 'thread', 'thread', 'thr_starter_{n:03}')), 'warm');\n"
            ));
        }
        let started = |id: &str, body: &str, state: &str| format!("INSERT INTO {name} (id, rev, created_rev, body, state) VALUES ('{id}', 1, 1, {body}, '{state}');\n");
        ddl.push_str(&started("thr_helper", "json_object('parent', json_object('thread', 'thr_a', 'as', 'helper'))", "warm"));
        ddl.push_str(&started("thr_worker", "json_object('origin', json_object('kind', 'thread', 'thread', 'thr_a'))", "running"));
        ddl.push_str(&started("thr_handed", "json_object('parent', json_object('thread', 'thr_b', 'as', 'handoff'), 'origin', json_object('kind', 'thread', 'thread', 'thr_a'))", "warm"));
        ddl.push_str(&started("thr_gone", "json_object('origin', json_object('kind', 'thread', 'thread', 'thr_a'))", "archived"));
        ddl.push_str("COMMIT;");
        conn.execute_batch(&ddl).unwrap();
        for analyzed in [false, true] {
            if analyzed {
                conn.execute_batch("ANALYZE;").unwrap();
            }
            let read = plan(&conn, &sql);
            assert!(read.contains(&format!("USING INDEX {name}_j{n}")), "analyzed {analyzed}: {sql}: {read}");
            assert!(full_scans(&conn, &sql).is_empty(), "analyzed {analyzed}: {sql}: {read}");
        }
        let count = |of: &str| conn.query_row(&sql, [of], |row| row.get::<_, i64>(0)).unwrap();
        assert_eq!(count("thr_a"), 2, "its helper and its worker, not one handed to another nor one archived");
        assert_eq!(count("thr_b"), 1);
    }

    /// Every thread one thread started, archived ones among them
    /// (`SqliteStore::threads_started_by`: a conversation's sub-threads,
    /// read on each `channelSent` ask of an open chat) is found through the
    /// same index on the starter, by its leading column alone, never by
    /// reading every thread.
    #[test]
    fn a_threads_started_threads_archived_or_not_are_found_through_the_index_on_their_starter() {
        let name = table(RowKind::Thread);
        let n = json_indexes(RowKind::Thread).iter().position(|e| e.starts_with(THREAD_STARTER)).expect("an index on the starter");
        let sql = format!("SELECT body FROM {name} WHERE gone = 0 AND ({})", crate::store::threads_started_by_cond());
        let conn = Connection::open_in_memory().unwrap();
        create(&conn).unwrap();
        let mut ddl = String::from("BEGIN;\n");
        for n in 0..300 {
            ddl.push_str(&format!(
                "INSERT INTO {name} (id, rev, created_rev, body, state) VALUES ('thr_quiet_{n:03}', {n}, {n}, json_object('parent', json_object('thread', 'thr_starter_{n:03}', 'as', 'helper')), 'warm');\n"
            ));
        }
        let started = |id: &str, body: &str, state: &str| format!("INSERT INTO {name} (id, rev, created_rev, body, state) VALUES ('{id}', 1, 1, {body}, '{state}');\n");
        ddl.push_str(&started("thr_helper", "json_object('parent', json_object('thread', 'thr_a', 'as', 'helper'))", "warm"));
        ddl.push_str(&started("thr_handed", "json_object('parent', json_object('thread', 'thr_a', 'as', 'handoff'))", "archived"));
        ddl.push_str(&started("thr_detached", "json_object('origin', json_object('kind', 'thread', 'thread', 'thr_a'))", "archived"));
        ddl.push_str(&started("thr_elsewhere", "json_object('parent', json_object('thread', 'thr_b', 'as', 'helper'), 'origin', json_object('kind', 'thread', 'thread', 'thr_a'))", "warm"));
        ddl.push_str("COMMIT;");
        conn.execute_batch(&ddl).unwrap();
        for analyzed in [false, true] {
            if analyzed {
                conn.execute_batch("ANALYZE;").unwrap();
            }
            let read = plan(&conn, &sql);
            assert!(read.contains(&format!("USING INDEX {name}_j{n}")), "analyzed {analyzed}: {sql}: {read}");
            assert!(full_scans(&conn, &sql).is_empty(), "analyzed {analyzed}: {sql}: {read}");
        }
        let count = |of: &str| conn.prepare(&sql).unwrap().query_map([of], |_| Ok(())).unwrap().count();
        assert_eq!(count("thr_a"), 3, "its helper, its hand-off and the one whose parent went, archived or not; not one whose parent is another");
        assert_eq!(count("thr_b"), 1);
    }

    /// A step that reads every row of a table (`SCAN r_job`, `SCAN l`), as
    /// opposed to a search through an index or the key.
    fn full_scans(conn: &Connection, sql: &str) -> Vec<String> {
        steps(conn, sql)
            .into_iter()
            .filter(|step| step.starts_with("SCAN ") && step != "SCAN CONSTANT ROW")
            .collect()
    }

    /// A record with rows in each table the feed's `belongs` reads, and
    /// SQLite's statistics of them (`ANALYZE`): what a long-lived hub's
    /// planner weighs, so an index it would pass over for a scan is caught.
    fn populated() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        create(&conn).unwrap();
        let mut ddl = String::from("BEGIN;\n");
        for n in 0..2_000 {
            // Jobs of 40 threads, runs of 20 routines, at times that repeat.
            ddl.push_str(&format!(
                "INSERT INTO r_job (id, rev, created_rev, body) VALUES ('job_{n:05}', {n}, {n}, \
                 json_object('thread', 'thr_{t:02}', 'at', {at}));\n\
                 INSERT INTO r_run (id, rev, created_rev, body) VALUES ('run_{n:05}', {n}, {n}, \
                 json_object('routine', 'rtn_{r:02}', 'started', {at}));\n\
                 INSERT INTO r_recall (id, rev, created_rev, body, at) VALUES ('rcl_{n:05}', {n}, {n}, '{{}}', {at});\n",
                t = n % 40,
                r = n % 20,
                at = n / 3,
            ));
        }
        for n in 0..150 {
            // One busy thread and one busy routine, each far past what the
            // feed holds of it, at times that repeat; and a quiet thread
            // that never reaches it.
            ddl.push_str(&format!(
                "INSERT INTO r_job (id, rev, created_rev, body) VALUES ('job_busy_{n:03}', {n}, {n}, \
                 json_object('thread', 'thr_busy', 'at', {at}));\n\
                 INSERT INTO r_run (id, rev, created_rev, body) VALUES ('run_busy_{n:03}', {n}, {n}, \
                 json_object('routine', 'rtn_busy', 'started', {at}));\n",
                at = n / 4,
            ));
            if n < 5 {
                ddl.push_str(&format!(
                    "INSERT INTO r_job (id, rev, created_rev, body) VALUES ('job_few_{n:03}', {n}, {n}, \
                     json_object('thread', 'thr_few', 'at', {n}));\n"
                ));
            }
        }
        for n in 0..500 {
            let state = if n % 2 == 0 { "open" } else { "closed" };
            ddl.push_str(&format!(
                "INSERT INTO r_item (id, rev, created_rev, body, state) VALUES ('itm_{n:05}', {n}, {n}, '{{}}', '{state}');\n\
                 INSERT INTO r_item_thing (id, rev, created_rev, body, item, thing) VALUES ('lnk_{n:05}', {n}, {n}, '{{}}', 'itm_{n:05}', 'thg_{t:03}');\n",
                t = n % 100,
            ));
        }
        ddl.push_str(JOB_COLUMNS);
        ddl.push_str("COMMIT;\nANALYZE;");
        conn.execute_batch(&ddl).unwrap();
        conn
    }
    /// P2-2: who keeps a sandbox (`reduce::job::KEPT_SANDBOX`, as
    /// `ctx::list` and `SqliteStore::kept_sandbox_jobs` run it) is found
    /// through its index, never by reading every job.
    #[test]
    fn the_jobs_that_kept_a_sandbox_are_found_through_the_index() {
        for conn in [
            {
                let conn = Connection::open_in_memory().unwrap();
                create(&conn).unwrap();
                conn
            },
            populated(),
        ] {
            let name = table(RowKind::Job);
            let sql = format!("SELECT body FROM {name} WHERE gone = 0 AND ({})", crate::reduce::job::KEPT_SANDBOX);
            // Planned with a sandbox's id bound, as every caller binds one
            // (a build that plans by what is bound never matches NULL).
            let mut stmt = conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
            let read: Vec<String> = stmt.query_map(["sb-1"], |row| row.get::<_, String>(3)).unwrap().collect::<Result<_, _>>().unwrap();
            let read = read.join("; ");
            assert!(read.contains(&format!("INDEX {name}_j1 (<expr>=?)")), "{read}");
            assert!(!read.split("; ").any(|step| step.starts_with("SCAN ")), "{read}");
        }
    }


    /// A thread's newest jobs are found through the index on its thread and
    /// time, never by reading every job: the feed's `belongs` looks for
    /// newer jobs once per job as the hub starts (a scan each time read a
    /// live record's 9,761 jobs 9,761 times, past the watchdog's stall
    /// limit), and every `job_start` finds the job it pushes out.
    #[test]
    fn a_threads_newest_jobs_are_found_through_the_index() {
        for conn in [
            {
                let conn = Connection::open_in_memory().unwrap();
                create(&conn).unwrap();
                conn
            },
            populated(),
        ] {
            let name = table(RowKind::Job);
            assert_eq!(json_indexes(RowKind::Job), &[JOB_THREAD_AT, JOB_SANDBOX_ID, JOB_ACTIVE]);
            // The feed's check, as `belongs` runs it.
            let newer = crate::feed::JOBS_PAST_HELD;
            let read = plan(&conn, newer);
            // The thread, then from the job's time on: never every job.
            assert!(read.contains(&format!("INDEX {name}_j0 (<expr>=? AND <expr>>?)")), "{newer}: {read}");
            assert!(full_scans(&conn, newer).is_empty(), "{newer}: {read}");
            // The job `job_start` pushes out, as `ctx::list` runs it: found
            // from the newest in the index's own order, with no sort.
            let out = format!(
                "SELECT body FROM {name} WHERE gone = 0 AND ({})",
                crate::reduce::job::pushed_out()
            );
            let read = plan(&conn, &out);
            assert!(read.contains(&format!("INDEX {name}_j0")), "{out}: {read}");
            assert!(full_scans(&conn, &out).is_empty(), "{out}: {read}");
            assert!(!read.contains("TEMP B-TREE"), "{out}: {read}");
            // A thread's own open jobs, `store::active_jobs_of`'s filter:
            // its thread's alone.
            let open = format!(
                "SELECT COUNT(*) FROM {name} WHERE gone = 0 AND ({})",
                crate::reduce::run::OPEN_JOBS_OF_A_THREAD
            );
            let read = plan(&conn, &open);
            assert!(read.contains(&format!("INDEX {name}_j0 (<expr>=?)")), "{open}: {read}");
            assert!(full_scans(&conn, &open).is_empty(), "{open}: {read}");
            // The open jobs of a hidden check-in or whose end wakes it, as
            // `run::check_in_holds_own` counts them at every clean end of
            // its turn: among the live jobs alone.
            let holds = format!(
                "SELECT COUNT(*) FROM {name} WHERE gone = 0 AND ({})",
                crate::check_in_ops::live_job_of_thread_sql()
            );
            let read = plan(&conn, &holds);
            assert!(read.contains(&format!("SEARCH {name} USING INDEX {name}_j2 (<expr>=?)")), "{holds}: {read}");
            assert!(full_scans(&conn, &holds).is_empty(), "{holds}: {read}");
        }
    }

    /// No read the feed's `belongs` makes, once for each row it weighs as
    /// the hub starts, reads a whole table: with no rows, and with rows and
    /// SQLite's statistics of them.
    #[test]
    fn the_feeds_reads_of_each_row_never_scan_a_table() {
        use crate::feed::{ITEM_OWED, JOBS_PAST_HELD, RECALLS_PAST_HELD, RUNS_PAST_HELD, THING_OWED};
        let empty = Connection::open_in_memory().unwrap();
        create(&empty).unwrap();
        for conn in [empty, populated()] {
            for sql in [ITEM_OWED, RECALLS_PAST_HELD, RUNS_PAST_HELD, JOBS_PAST_HELD, THING_OWED] {
                let scans = full_scans(&conn, sql);
                assert!(scans.is_empty(), "{sql}: {scans:?} in {}", plan(&conn, sql));
            }
            // The recalls newer than one, from the index on whether they
            // are gone and their time alone: never back to the table for each.
            let read = plan(&conn, RECALLS_PAST_HELD);
            assert!(
                read.contains("USING COVERING INDEX r_recall_i1 (gone=? AND at>?)"),
                "{RECALLS_PAST_HELD}: {read}"
            );
            // The recall a new one pushes out (`reduce::setup`'s `recall`, as
            // `ctx::list` runs it): from the same index, in its own order.
            let out = format!(
                "SELECT body FROM r_recall WHERE gone = 0 AND (id = (SELECT id FROM r_recall WHERE gone = 0 \
                 ORDER BY at DESC, id DESC LIMIT 1 OFFSET {}))",
                crate::feed::RECALLS_HELD
            );
            let read = plan(&conn, &out);
            assert!(read.contains("USING COVERING INDEX r_recall_i1 (gone=?)"), "{out}: {read}");
            assert!(full_scans(&conn, &out).is_empty(), "{out}: {read}");
            assert!(!read.contains("TEMP B-TREE"), "{out}: {read}");
        }
    }

    /// The feed's checks of whether a row has as many newer rows as it holds
    /// answer exactly what counting the plain `OR` they stand for answers:
    /// for every recall, run and job of the busy and quiet groups (and a
    /// sample of the rest) as `belongs` weighs them, at the threshold the
    /// feed holds and one either side, ties on the time included, and at
    /// times before, among and after those held.
    #[test]
    fn the_feeds_past_held_checks_match_the_plain_ors() {
        use crate::feed::{JOBS_PAST_HELD, RECALLS_HELD, RECALLS_PAST_HELD, RUNS_HELD, RUNS_PAST_HELD};
        use crate::reduce::job::JOBS_HELD;
        let conn = populated();
        let count = |sql: &str, params: &[&dyn rusqlite::ToSql]| -> i64 {
            conn.query_row(sql, params, |row| row.get(0)).unwrap()
        };
        let past = |sql: &str, params: &[&dyn rusqlite::ToSql]| -> bool {
            conn.query_row(sql, params, |row| row.get(0)).unwrap()
        };
        // Each row's group, time and id, as the feed weighs it.
        let rows = |sql: &str| -> Vec<(String, i64, String)> {
            conn.prepare(sql)
                .unwrap()
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap()
        };
        // Every row of a busy or quiet group, every seventh of the rest,
        // and each at times off the ones held.
        let probes = |all: Vec<(String, i64, String)>| -> Vec<(String, i64, String)> {
            let mut out = Vec::new();
            for (n, (group, at, id)) in all.into_iter().enumerate() {
                if group.ends_with("busy") || group.ends_with("few") || n % 7 == 0 {
                    if n % 11 == 0 {
                        for off in [-1_i64, 10_000] {
                            out.push((group.clone(), off, id.clone()));
                        }
                    }
                    out.push((group, at, id));
                }
            }
            out
        };
        // Whether `past` at each threshold is the plain count reaching it,
        // and how often the feed's own threshold held a row and let it go.
        let mut seen = [[0_u32; 2]; 3];
        let mut check = |which: usize, held: i64, plain: i64, ask: &dyn Fn(i64) -> bool, what: &str| {
            for threshold in [1, held - 1, held, held + 1] {
                assert_eq!(ask(threshold - 1), plain >= threshold, "{what}: {plain} newer, threshold {threshold}");
            }
            seen[which][usize::from(plain >= held)] += 1;
        };

        let recall_or = "SELECT COUNT(*) FROM r_recall WHERE gone = 0 AND (at > ?1 OR (at = ?1 AND id > ?2))";
        for (_, at, id) in probes(rows("SELECT '', at, id FROM r_recall ORDER BY id")) {
            let plain = count(recall_or, &[&at, &id]);
            let ask = |offset: i64| past(RECALLS_PAST_HELD, &[&at, &id, &offset]);
            check(0, RECALLS_HELD, plain, &ask, &format!("recall {at} {id}"));
        }

        let run_or = "SELECT COUNT(*) FROM r_run WHERE gone = 0 AND json_extract(body, '$.routine') = ?1 \
             AND (json_extract(body, '$.started') > ?2 OR (json_extract(body, '$.started') = ?2 AND id > ?3))";
        let runs = "SELECT json_extract(body, '$.routine'), json_extract(body, '$.started'), id FROM r_run ORDER BY id";
        for (routine, at, id) in probes(rows(runs)) {
            let plain = count(run_or, &[&routine, &at, &id]);
            let ask = |offset: i64| past(RUNS_PAST_HELD, &[&routine, &at, &id, &offset]);
            check(1, RUNS_HELD, plain, &ask, &format!("run {routine} {at} {id}"));
        }

        let job_or = "SELECT COUNT(*) FROM r_job WHERE gone = 0 AND json_extract(body, '$.thread') = ?1 \
             AND (json_extract(body, '$.at') > ?2 OR (json_extract(body, '$.at') = ?2 AND id > ?3))";
        let jobs = "SELECT json_extract(body, '$.thread'), json_extract(body, '$.at'), id FROM r_job ORDER BY id";
        for (thread, at, id) in probes(rows(jobs)) {
            let plain = count(job_or, &[&thread, &at, &id]);
            let ask = |offset: i64| past(JOBS_PAST_HELD, &[&thread, &at, &id, &offset]);
            check(2, JOBS_HELD, plain, &ask, &format!("job {thread} {at} {id}"));
        }

        // Each kind had rows the feed holds and rows it lets go.
        for (kind, [held, let_go]) in ["recalls", "runs", "jobs"].iter().zip(seen) {
            assert!(held > 0 && let_go > 0, "{kind}: {held} held, {let_go} let go");
        }
    }

    /// Whether a thread holds any item (read when a member edits one of its
    /// messages) is counted through the index on the claiming thread, not
    /// by reading every item.
    #[test]
    fn a_threads_claims_are_counted_through_the_index() {
        let conn = Connection::open_in_memory().unwrap();
        create(&conn).unwrap();
        let name = table(RowKind::Item);
        let n = indexes(RowKind::Item).iter().position(|i| *i == "claim_thread").expect("an index on the claiming thread");
        let sql = format!("SELECT COUNT(*) FROM {name} WHERE gone = 0 AND (claim_thread = 'thr_x')");
        let read = plan(&conn, &sql);
        assert!(read.contains(&format!("INDEX {name}_i{n}")), "{sql}: {read}");
    }

    /// The open items one thread claims (`SqliteStore::open_items_claimed_by`,
    /// read by `kept_through_pause` on every between-turns hold check) are
    /// read through the index on the claiming thread, never a scan of every
    /// item in the workspace.
    #[test]
    fn a_threads_open_claims_are_read_through_the_index() {
        let conn = Connection::open_in_memory().unwrap();
        create(&conn).unwrap();
        let name = table(RowKind::Item);
        let n = indexes(RowKind::Item).iter().position(|i| *i == "claim_thread").expect("an index on the claiming thread");
        let sql = format!("SELECT body FROM {name} WHERE gone = 0 AND ({})", crate::store::OPEN_ITEMS_CLAIMED_BY);
        let read = plan(&conn, &sql);
        assert!(read.contains(&format!("INDEX {name}_i{n}")), "{sql}: {read}");
        assert!(read.contains(&format!("SEARCH {name}")), "a search, not a scan: {sql}: {read}");
    }

    /// A thread's own Allow once grants (`SqliteStore::integration_grants_of`)
    /// are read through the index on the thread, never a scan of every
    /// thread's.
    #[test]
    fn a_threads_integration_grants_are_read_through_the_index() {
        let conn = Connection::open_in_memory().unwrap();
        create(&conn).unwrap();
        let name = table(RowKind::IntegrationThreadGrant);
        let n = indexes(RowKind::IntegrationThreadGrant).iter().position(|i| i.starts_with("thread")).expect("an index on the thread");
        let sql = format!("SELECT body FROM {name} WHERE gone = 0 AND ({})", crate::store::INTEGRATION_GRANTS_OF);
        let read = plan(&conn, &sql);
        assert!(read.contains(&format!("SEARCH {name} USING INDEX {name}_i{n} (thread=?)")), "a search, not a scan: {sql}: {read}");
    }

    /// A thread's Allow once grants of one integration
    /// (`SqliteStore::integration_grants_of_in`, read as every turn starts for
    /// each integration it may run) are read through both columns of that
    /// index: none of another integration's is.
    #[test]
    fn a_threads_grants_of_one_integration_are_read_through_the_index() {
        let conn = Connection::open_in_memory().unwrap();
        create(&conn).unwrap();
        let name = table(RowKind::IntegrationThreadGrant);
        let n = indexes(RowKind::IntegrationThreadGrant).iter().position(|i| *i == "thread, integration_id").expect("an index on the thread and the integration");
        let sql = format!("SELECT body FROM {name} WHERE gone = 0 AND ({})", crate::store::INTEGRATION_GRANTS_OF_IN);
        let read = plan(&conn, &sql);
        assert!(read.contains(&format!("SEARCH {name} USING INDEX {name}_i{n} (thread=? AND integration_id=?)")), "a search by both: {sql}: {read}");
    }

    /// The owed items one thread claims (`SqliteStore::owed_items_claimed_by`,
    /// read by `files::thread_folders` on every file read a thread makes),
    /// every open claimed item (`SqliteStore::claimed_open_items`, read
    /// by the runner's limit and retry drains) and every item one thread
    /// claims in any state (`SqliteStore::items_claimed_by`, read for the
    /// pull request notes of a thread's changes) are read through the index
    /// on the claiming thread, never a scan of every item in the workspace.
    #[test]
    fn owed_and_open_claims_are_read_through_the_index() {
        let conn = Connection::open_in_memory().unwrap();
        create(&conn).unwrap();
        let name = table(RowKind::Item);
        let n = indexes(RowKind::Item).iter().position(|i| *i == "claim_thread").expect("an index on the claiming thread");
        for filter in [crate::store::OWED_ITEMS_CLAIMED_BY, crate::store::CLAIMED_OPEN_ITEMS, crate::store::ITEMS_CLAIMED_BY] {
            let sql = format!("SELECT body FROM {name} WHERE gone = 0 AND ({filter})");
            let read = plan(&conn, &sql);
            assert!(read.contains(&format!("INDEX {name}_i{n}")), "{sql}: {read}");
            assert!(read.contains(&format!("SEARCH {name}")), "a search, not a scan: {sql}: {read}");
        }
        // One thread's claims, any state: a seek on the claiming thread alone.
        let sql = format!("SELECT body FROM {name} WHERE gone = 0 AND ({})", crate::store::ITEMS_CLAIMED_BY);
        let read = plan(&conn, &sql);
        assert!(read.split("; ").any(|step| step == format!("SEARCH {name} USING INDEX {name}_i{n} (claim_thread=?)")), "{sql}: {read}");
    }

    /// LAT-C: the reads that once opened every row whose body held a word
    /// (`instr(body, ...)`), each as its caller runs it, with its filter
    /// written in.
    fn lat_c_reads() -> Vec<(&'static str, String, String)> {
        use crate::reduce::{check_ins, item, run};
        let thread = table(RowKind::Thread);
        let item_table = table(RowKind::Item);
        let at = |n: usize| -> String {
            let exprs = json_indexes(RowKind::Thread);
            let want = [THREAD_PARENT, THREAD_HIDDEN_STATE][n];
            let at = exprs.iter().position(|e| *e == want).expect("indexed");
            // The hidden workers' reads search past whether a row is gone
            // too: the removed ones are never visited.
            let keys = ["", " (<expr>=? AND gone=? AND state=?)"][n];
            format!("USING INDEX {thread}_j{at}{keys}")
        };
        vec![
            ("helper_live", format!("SELECT COUNT(*) FROM {thread} WHERE gone = 0 AND ({})", check_ins::HELPER_LIVE), at(0)),
            ("idle hidden", format!("SELECT body FROM {thread} WHERE gone = 0 AND ({})", check_ins::IDLE_HIDDEN), at(1)),
            ("archived hidden", check_ins::archived_hidden_sql(), at(1)),
            ("settled helpers", format!("SELECT body FROM {thread} WHERE gone = 0 AND ({})", run::SETTLED_HELPERS), at(0)),
            ("children_of", format!("SELECT body FROM {thread} WHERE gone = 0 AND ({})", run::CHILDREN_OF), at(0)),
            (
                "OPEN_PEER_QUESTION",
                format!("SELECT body FROM {thread} WHERE gone = 0 AND ({})", run::OPEN_PEER_QUESTION),
                {
                    let n = json_indexes(RowKind::Thread).iter().position(|e| *e == THREAD_PEER_QUESTIONS).unwrap();
                    format!("USING INDEX {thread}_j{n}")
                },
            ),
            ("NAMING_ITEM", format!("SELECT body FROM {item_table} WHERE gone = 0 AND ({})", item::NAMING_ITEM), format!("USING INDEX {item_table}_j0")),
        ]
    }

    /// A record with many threads and items none of the LAT-C reads wants,
    /// and a few each wants: what a long-lived hub holds.
    fn lat_c_rows(conn: &Connection) {
        let thread = table(RowKind::Thread);
        let item = table(RowKind::Item);
        let mut ddl = String::from("BEGIN;\n");
        for n in 0..400 {
            // Plain threads in every state, each naming `thr_p` and
            // `"hidden":true` in its title, so only what a read wants of
            // its JSON may find it; and items naming `itm_x` in theirs.
            let state = ["warm", "asleep", "archived", "running"][n % 4];
            ddl.push_str(&format!(
                "INSERT INTO {thread} (id, rev, created_rev, body, state) VALUES ('thr_plain_{n:03}', {n}, {n}, \
                 json_object('title', 'thr_p \"hidden\":true \"as\":\"helper\"', 'origin', json_object('kind', 'member')), '{state}');\n\
                 INSERT INTO {item} (id, rev, created_rev, body, state) VALUES ('itm_plain_{n:03}', {n}, {n}, \
                 json_object('title', 'itm_x', 'overlaps', json_array()), 'open');\n"
            ));
        }
        let child = |id: &str, parent: &str, how: &str, state: &str| {
            format!(
                "INSERT INTO {thread} (id, rev, created_rev, body, state) VALUES ('{id}', 1, 1, \
                 json_object('parent', json_object('thread', '{parent}', 'as', '{how}')), '{state}');\n"
            )
        };
        ddl.push_str(&child("thr_h_live", "thr_p", "helper", "warm"));
        ddl.push_str(&child("thr_h_settled", "thr_p", "helper", "archived"));
        ddl.push_str(&child("thr_handoff", "thr_p", "handoff", "running"));
        ddl.push_str(&child("thr_h_other", "thr_q", "helper", "warm"));
        let hidden = |id: &str, kind: &str, state: &str| {
            format!(
                "INSERT INTO {thread} (id, rev, created_rev, body, state) VALUES ('{id}', 1, 1, \
                 json_object('origin', json_object('kind', '{kind}', 'hidden', json('true'))), '{state}');\n"
            )
        };
        ddl.push_str(&hidden("thr_hid_warm", "hub", "warm"));
        ddl.push_str(&hidden("thr_hid_asleep", "hub", "asleep"));
        ddl.push_str(&hidden("thr_hid_running", "hub", "running"));
        ddl.push_str(&hidden("thr_hid_archived", "hub", "archived"));
        ddl.push_str(&hidden("thr_hid_routine", "routine", "archived"));
        // Removed hidden workers: their rows stay, gone, archived or not.
        for (n, state) in ["archived", "archived", "warm", "asleep"].iter().enumerate() {
            ddl.push_str(&format!(
                "INSERT INTO {thread} (id, rev, created_rev, gone, body, state) VALUES ('thr_hid_removed_{n}', 1, 1, 1, \
                 json_object('origin', json_object('kind', 'hub', 'hidden', json('true'))), '{state}');\n"
            ));
        }
        // A removed helper and a removed thread with a peer's question:
        // neither is found by any read either.
        ddl.push_str(&format!(
            "INSERT INTO {thread} (id, rev, created_rev, gone, body, state) VALUES ('thr_h_removed', 1, 1, 1, \
             json_object('parent', json_object('thread', 'thr_p', 'as', 'helper')), 'warm');\n\
             INSERT INTO {thread} (id, rev, created_rev, gone, body, state) VALUES ('thr_peer_removed', 1, 1, 1, \
             json_object('peer_questions', json_array(json_object('id', 'msg_q1', 'from', 'thr_asker'))), 'warm');\n"
        ));
        let asked = |id: &str, q: &str, from: &str, state: &str| {
            format!(
                "INSERT INTO {thread} (id, rev, created_rev, body, state) VALUES ('{id}', 1, 1, \
                 json_object('peer_questions', json_array(json_object('id', '{q}', 'from', '{from}'))), '{state}');\n"
            )
        };
        ddl.push_str(&asked("thr_peer", "msg_q1", "thr_asker", "warm"));
        ddl.push_str(&asked("thr_peer_gone", "msg_q2", "thr_asker", "archived"));
        let naming = |id: &str, others: &[&str]| {
            let named: Vec<String> = others.iter().map(|o| format!("json_object('other', '{o}')")).collect();
            format!(
                "INSERT INTO {item} (id, rev, created_rev, body, state) VALUES ('{id}', 1, 1, \
                 json_object('overlaps', json_array({})), 'open');\n",
                named.join(", ")
            )
        };
        ddl.push_str(&naming("itm_a", &["itm_x", "itm_y"]));
        ddl.push_str(&naming("itm_b", &["itm_y"]));
        ddl.push_str(&naming("itm_x", &["itm_x", "itm_a"]));
        ddl.push_str("COMMIT;");
        conn.execute_batch(&ddl).unwrap();
    }

    /// What a LAT-C read's caller binds to it: never NULL.
    fn lat_c_params(what: &str) -> Vec<rusqlite::types::Value> {
        use rusqlite::types::Value;
        let text = |s: &str| Value::Text(s.into());
        match what {
            "helper_live" | "settled helpers" | "children_of" => vec![text("thr_p")],
            "archived hidden" => vec![text(RowKind::Thread.as_str()), text(pill_proto::EventKind::ThreadArchived.as_str()), text(pill_proto::EventKind::ThreadUnarchived.as_str())],
            "OPEN_PEER_QUESTION" => vec![text("msg_q1"), text("thr_asker")],
            "NAMING_ITEM" => vec![text("itm_x"), text("itm_x")],
            _ => vec![],
        }
    }

    /// Each step of SQLite's plan for a query with `params` bound: once a
    /// record has statistics, SQLite (built with STAT4) plans a statement
    /// again for the values bound to it, and a NULL no caller binds (`=
    /// NULL` matches nothing, but is weighed as the many threads with no
    /// parent) would show a plan no caller runs.
    fn bound_steps(conn: &Connection, sql: &str, params: Vec<rusqlite::types::Value>) -> Vec<String> {
        let mut stmt = conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
        stmt.query_map(rusqlite::params_from_iter(params), |row| row.get::<_, String>(3))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
    }

    /// The ids a LAT-C read finds, bound as its caller binds it.
    fn lat_c_found(conn: &Connection, what: &str, sql: &str) -> Vec<String> {
        let params = lat_c_params(what);
        // Each read's rows by id: `COUNT(*)` and `SELECT body` alike.
        let sql = if what == "helper_live" {
            sql.replacen("SELECT COUNT(*)", "SELECT id", 1)
        } else if what == "archived hidden" {
            format!("SELECT id FROM ({sql})")
        } else {
            sql.replacen("SELECT body", "SELECT id", 1)
        };
        let mut found: Vec<String> = conn
            .prepare(&sql)
            .unwrap()
            .query_map(rusqlite::params_from_iter(params), |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        found.sort();
        found
    }

    /// LAT-C: every read that once opened each row whose body held a word
    /// (`instr(body, ...)`, a scan of the table) is found through an index
    /// on what it reads of the JSON, with no rows, with rows, and with
    /// SQLite's statistics of them; and finds what it found before, never
    /// a row that only names the word elsewhere.
    #[test]
    fn lat_c_reads_are_found_through_their_indexes_and_find_what_they_did() {
        let conn = Connection::open_in_memory().unwrap();
        create(&conn).unwrap();
        // Without statistics (every live record) planned with NULLs bound,
        // as `plan` does; with or without, planned with what its caller
        // binds.
        let check = |conn: &Connection, when: &str| {
            for (what, sql, index) in lat_c_reads() {
                assert!(!sql.contains("instr("), "{what} still reads by a word: {sql}");
                let mut plans = vec![bound_steps(conn, &sql, lat_c_params(what))];
                if when != "analyzed" {
                    plans.push(steps(conn, &sql));
                }
                for read in plans {
                    let shown = read.join("; ");
                    assert!(shown.contains(&index), "{when} {what}: {sql}: {shown}");
                    assert!(
                        read.iter().all(|s| !s.starts_with("SCAN ") || s.contains("VIRTUAL TABLE")),
                        "{when} {what}: {sql}: {shown}"
                    );
                }
            }
        };
        check(&conn, "empty");
        lat_c_rows(&conn);
        check(&conn, "with rows");
        let expect: &[(&str, &[&str])] = &[
            ("helper_live", &["thr_h_live"]),
            ("idle hidden", &["thr_hid_asleep", "thr_hid_warm"]),
            ("archived hidden", &["thr_hid_archived"]),
            ("settled helpers", &["thr_h_settled"]),
            ("children_of", &["thr_h_live", "thr_h_settled", "thr_handoff"]),
            ("OPEN_PEER_QUESTION", &["thr_peer"]),
            ("NAMING_ITEM", &["itm_a"]),
        ];
        for (what, sql, _) in lat_c_reads() {
            let want = expect.iter().find(|(w, _)| *w == what).map(|(_, ids)| *ids).expect("an expectation");
            assert_eq!(lat_c_found(&conn, what, &sql), want, "{what}");
        }
        conn.execute_batch("ANALYZE;").unwrap();
        check(&conn, "analyzed");
    }

    /// LAT-C: a record from the build before, with rows in it and none of
    /// the new indexes, is refused by `verify` as drifted until it is
    /// opened, and opened (`create` then `verify`, as `SqliteStore::with`
    /// does) gains each index over the rows it holds: the reads find
    /// through them what they found before. Opening it again changes
    /// nothing.
    #[test]
    fn a_record_from_before_gains_the_lat_c_indexes_when_opened() {
        let conn = Connection::open_in_memory().unwrap();
        create(&conn).unwrap();
        let thread = table(RowKind::Thread);
        let item = table(RowKind::Item);
        let added = [format!("{thread}_j3"), format!("{thread}_j4"), format!("{item}_j0")];
        assert_eq!(&json_indexes(RowKind::Thread)[3..5], &[THREAD_PARENT, THREAD_HIDDEN_STATE]);
        assert_eq!(&json_indexes(RowKind::Item)[..1], &[ITEM_OVERLAPS]);
        for index in &added {
            conn.execute_batch(&format!("DROP INDEX {index};")).unwrap();
        }
        lat_c_rows(&conn);
        let before: Vec<Vec<String>> = lat_c_reads().iter().map(|(what, sql, _)| lat_c_found(&conn, what, sql)).collect();
        let drift = verify(&conn).expect_err("a record without the indexes has drifted");
        assert!(drift.to_string().contains("_j"), "{drift}");
        for _ in 0..2 {
            create(&conn).unwrap();
            verify(&conn).unwrap();
            for index in &added {
                let made: i64 = conn
                    .query_row("SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name = ?", [index], |row| row.get(0))
                    .unwrap();
                assert_eq!(made, 1, "{index}");
            }
            let check: String = conn.query_row("PRAGMA integrity_check", [], |row| row.get(0)).unwrap();
            assert_eq!(check, "ok");
            for ((what, sql, index), was) in lat_c_reads().into_iter().zip(&before) {
                assert!(plan(&conn, &sql).contains(&index), "{what}: {sql}");
                assert_eq!(&lat_c_found(&conn, what, &sql), was, "{what}");
            }
        }
    }

    /// The threads last written in (`setup::LAST_WRITTEN_IN`) are read down
    /// their index, newest first: no sort, and no read of every thread. It is
    /// searched, never scanned, so the threads no one wrote in are not opened.
    #[test]
    fn the_threads_last_written_in_are_read_down_their_index() {
        let conn = Connection::open_in_memory().unwrap();
        create(&conn).unwrap();
        let name = table(RowKind::Thread);
        let n = json_indexes(RowKind::Thread).iter().position(|e| *e == THREAD_LAST_MEMBER_AT).expect("an index on when it was last written in");
        let cond = crate::reduce::setup::LAST_WRITTEN_IN.replace('?', "64");
        let steps = plan(&conn, &format!("SELECT body FROM {name} WHERE gone = 0 AND ({cond})"));
        assert!(steps.contains(&format!("SEARCH {name} USING INDEX {name}_j{n}")) && !steps.contains("ORDER BY"), "{steps}");
    }

    /// The threads that went on from past sessions (`registry::from_sessions`)
    /// are found by those sessions, through the index alone: never a read of
    /// every thread or registration. A record from before the index gains it
    /// as it is opened, and finds the same threads through it.
    #[test]
    fn the_threads_that_went_on_from_past_sessions_are_found_by_their_index() {
        let conn = Connection::open_in_memory().unwrap();
        create(&conn).unwrap();
        let name = table(RowKind::Thread);
        let n = json_indexes(RowKind::Thread).iter().position(|e| *e == THREAD_IMPORTED_FROM).expect("an index on what it went on from");
        conn.execute_batch(&format!("DROP INDEX {name}_j{n};")).unwrap();
        for (id, gone, origin) in [
            ("went-on", 0, r#"{"kind":"import","from":"past:a"}"#),
            ("removed", 1, r#"{"kind":"import","from":"past:a"}"#),
            ("elsewhere", 0, r#"{"kind":"import","from":"past:b"}"#),
            ("no-import", 0, r#"{"kind":"hub","from":"past:a"}"#),
            ("unregistered", 0, r#"{"kind":"import","from":"past:a"}"#),
        ] {
            conn.execute(
                &format!("INSERT INTO {name} (id, rev, created_rev, gone, body, state) VALUES (?1, 1, 1, ?2, json_object('id', ?1, 'origin', json(?3)), 'warm')"),
                rusqlite::params![id, gone, origin],
            )
            .unwrap();
            if id != "unregistered" {
                conn.execute(
                    "INSERT INTO thread_registry (thread_id, root_thread, state, current_title, current_desc, lineage_json, registered_at, updated_at, verified_at) \
                     VALUES (?1, ?1, 'warm', 't', 'd', '{}', 1, 1, 1)",
                    [id],
                )
                .unwrap();
            }
        }
        let found = |conn: &Connection| -> Vec<String> {
            let mut stmt = conn.prepare(crate::registry::FROM_SESSIONS).unwrap();
            let bodies: Vec<String> = stmt.query_map([r#"["past:a","past:none"]"#], |row| row.get(0)).unwrap().collect::<Result<_, _>>().unwrap();
            bodies.iter().map(|body| serde_json::from_str::<serde_json::Value>(body).unwrap()["id"].as_str().unwrap().to_owned()).collect()
        };
        assert_eq!(found(&conn), ["went-on"], "before the index");
        create(&conn).unwrap();
        verify(&conn).unwrap();
        let steps = plan(&conn, &crate::registry::FROM_SESSIONS.replace('?', "'[\"past:a\"]'"));
        assert!(steps.contains(&format!("USING INDEX {name}_j{n} (<expr>=?)")), "{steps}");
        assert!(!steps.contains("SCAN t") && !steps.contains("SCAN g"), "{steps}");
        assert_eq!(found(&conn), ["went-on"], "through the index");
    }

    /// LAT-C2: what a board message's place says in a watch's wake, and its
    /// label's wake stem, as `board::scrub_wakes` makes them for `#7` by a
    /// handle with a `"` in it, in a channel whose path has a `\`: each
    /// spelled otherwise in the row's JSON (`\"`, `\\`).
    const LAT_C2_NAMED: &str = " on #7 by ha\"nd in #dev/x\\y";
    const LAT_C2_WAKE_STEM: &str = "board:wake:7:";

    /// LAT-C2: the reads LAT-C left that opened every row whose body held a
    /// word, each as its caller runs it now (`now`) and as it ran before
    /// (`was`, kept here alone), with the step of SQLite's plan that finds
    /// its rows now, written out whole: `USING INDEX` (each needs the table
    /// for `gone`, `state` or the body), never `USING COVERING INDEX`.
    fn lat_c2_reads() -> Vec<(&'static str, String, String, String)> {
        use crate::reduce::{auto_settle, board, run};
        let thread = table(RowKind::Thread);
        let item = table(RowKind::Item);
        let post = table(RowKind::BoardPost);
        let at = |kind: RowKind, expr: &str| json_indexes(kind).iter().position(|e| *e == expr).expect("indexed");
        let parent = at(RowKind::Thread, THREAD_PARENT);
        vec![
            (
                "settle helpers",
                format!("SELECT body FROM {thread} WHERE gone = 0 AND ({})", auto_settle::HELPERS_NOT_ARCHIVED),
                format!(
                    "SELECT body FROM {thread} WHERE gone = 0 AND (state != 'archived' AND instr(body, '\"helper\"') > 0 \
                     AND json_extract(body, '$.parent.as') = 'helper')"
                ),
                format!("SEARCH {thread} USING INDEX {thread}_j{parent} (<expr>>?)"),
            ),
            (
                "tasks for a thread",
                format!("SELECT json_extract(body, '$.task.for_thread') FROM {post} WHERE gone = 0 AND ({})", auto_settle::TASKS_FOR_A_THREAD),
                format!(
                    "SELECT json_extract(body, '$.task.for_thread') FROM {post} WHERE gone = 0 \
                     AND task_state IN ('waiting', 'ready', 'claimed', 'blocked') AND instr(body, '\"for_thread\"') > 0"
                ),
                format!("SEARCH {post} USING INDEX {post}_j{} (<expr>>?)", at(RowKind::BoardPost, BOARD_TASK_FOR_THREAD)),
            ),
            (
                "peer askers",
                run::peer_askers_sql(),
                format!(
                    "SELECT json_extract(q.value, '$.from') FROM {thread} t, json_each(t.body, '$.peer_questions') q \
                     WHERE t.gone = 0 AND t.state != 'archived' AND instr(t.body, '\"peer_questions\":[') > 0 \
                     AND json_array_length(t.body, '$.peer_questions') > 0"
                ),
                format!("SEARCH t USING INDEX {thread}_j{} (<expr>>?)", at(RowKind::Thread, THREAD_PEER_QUESTIONS)),
            ),
            (
                "queue carries post",
                format!("SELECT body FROM {thread} WHERE gone = 0 AND ({})", board::QUEUE_CARRIES_POST),
                format!("SELECT body FROM {thread} WHERE gone = 0 AND (state != 'archived' AND (instr(body, ?) > 0 OR instr(body, ?) > 0))"),
                format!("SEARCH {thread} USING INDEX {thread}_j{} (<expr>>?)", at(RowKind::Thread, THREAD_QUEUED)),
            ),
            (
                "removed hidden workers",
                format!("SELECT id FROM {thread} WHERE {}", crate::store::REMOVED_HIDDEN_WORKERS),
                format!(
                    "SELECT id FROM {thread} WHERE gone = 1 AND instr(body, '\"hidden\":true') > 0 \
                     AND json_extract(body, '$.origin.kind') = 'hub' AND json_extract(body, '$.origin.hidden') = 1"
                ),
                format!("SEARCH {thread} USING INDEX {thread}_j{} (<expr>=? AND gone=?)", at(RowKind::Thread, THREAD_HIDDEN_STATE)),
            ),
            (
                "waiting items",
                format!("SELECT body FROM {item} WHERE gone = 0 AND ({})", crate::store::WAITING_ITEMS),
                format!("SELECT body FROM {item} WHERE gone = 0 AND (instr(body, '\"waits_on\":[]') = 0 AND json_array_length(body, '$.waits_on') > 0)"),
                format!("SEARCH {item} USING INDEX {item}_j{} (<expr>>?)", at(RowKind::Item, ITEM_WAITS)),
            ),
            (
                "hold waiters",
                crate::store::HOLD_WAITERS.to_owned(),
                format!(
                    "SELECT json_extract(w.value, '$.on.hold'), i.id FROM {item} i, json_each(i.body, '$.waits_on') w \
                     WHERE i.gone = 0 AND instr(i.body, '\"hold\"') > 0 AND json_extract(w.value, '$.on.kind') = 'hold'"
                ),
                format!("SEARCH i USING INDEX {item}_j{} (<expr>=?)", at(RowKind::Item, ITEM_HOLD_WAITS)),
            ),
        ]
    }

    /// What a LAT-C2 read's caller binds to it, now and as it was: the
    /// board's words as they are now, as the row's JSON spelled them before.
    fn lat_c2_params(what: &str, now: bool) -> Vec<rusqlite::types::Value> {
        use rusqlite::types::Value;
        if what != "queue carries post" {
            return vec![];
        }
        let stored = |words: &str| {
            let said = serde_json::to_string(words).unwrap();
            said[1..said.len() - 1].to_owned()
        };
        if now {
            vec![Value::Text(LAT_C2_NAMED.into()), Value::Text(LAT_C2_WAKE_STEM.into())]
        } else {
            vec![Value::Text(stored(LAT_C2_NAMED)), Value::Text(stored(LAT_C2_WAKE_STEM))]
        }
    }

    /// What a LAT-C2 read's caller keeps of what it finds: each row's
    /// columns (`id` for a read of bodies) joined by `|`, a row with a NULL
    /// in it passed over as each caller passes it over (a helper with no
    /// parent, a task reserved for no thread, a wait on no hold), sorted,
    /// once each.
    fn lat_c2_kept(conn: &Connection, what: &str, sql: &str, now: bool) -> Vec<String> {
        let sql = sql.replacen("SELECT body", "SELECT id", 1);
        let mut stmt = conn.prepare(&sql).unwrap();
        let n = stmt.column_count();
        let mut kept: Vec<String> = stmt
            .query_map(rusqlite::params_from_iter(lat_c2_params(what, now)), |row| {
                (0..n).map(|c| row.get::<_, Option<String>>(c)).collect::<Result<Option<Vec<String>>, _>>()
            })
            .unwrap()
            .filter_map(|row| row.unwrap().map(|cols| cols.join("|")))
            .collect();
        kept.sort();
        kept.dedup();
        kept
    }

    /// A record with many rows none of the LAT-C2 reads wants, each saying
    /// every word the reads once looked for in its own text (where the JSON
    /// spells a `"` as `\"`), and a few rows each read wants, beside
    /// decoys: removed, archived or done ones, words under another key,
    /// `null`s, a `1` for `true`.
    fn lat_c2_rows(conn: &Connection) {
        let thread = table(RowKind::Thread);
        let item = table(RowKind::Item);
        let post = table(RowKind::BoardPost);
        let words = "\"as\":\"helper\" \"helper\" \"hidden\":true \"peer_questions\":[ \"waits_on\":[] \"hold\" \"for_thread\"";
        // A SQL string of any words: a `'` said twice.
        let lit = |words: &str| format!("'{}'", words.replace('\'', "''"));
        let mut ddl = String::from("BEGIN;\n");
        for n in 0..400 {
            let state = ["warm", "asleep", "archived", "running"][n % 4];
            ddl.push_str(&format!(
                "INSERT INTO {thread} (id, rev, created_rev, body, state) VALUES ('thr_plain_{n:03}', {n}, {n}, \
                 json_object('title', '{words}', 'origin', json_object('kind', 'member'), 'queued', json_array(), 'peer_questions', json_array()), '{state}');\n\
                 INSERT INTO {item} (id, rev, created_rev, body, state) VALUES ('itm_plain_{n:03}', {n}, {n}, \
                 json_object('title', '{words}', 'overlaps', json_array(), 'waits_on', json_array()), 'open');\n\
                 INSERT INTO {post} (id, rev, created_rev, body, project, seq, task_state) VALUES ('bpo_plain_{n:03}', {n}, {n}, \
                 json_object('body', '{words}'), 'prj_{}', {n}, {});\n",
                // Many projects' posts, and tasks done long ago: the board's most.
                n % 11,
                if n % 2 == 0 { "NULL" } else { "'done'" }
            ));
        }
        let row = |id: &str, gone: u8, body: &str, state: &str| {
            format!("INSERT INTO {thread} (id, rev, created_rev, gone, body, state) VALUES ('{id}', 1, 1, {gone}, {body}, '{state}');\n")
        };
        let parent = |thread: &str, how: &str| format!("json_object('parent', json_object('thread', {thread}, 'as', '{how}'), 'queued', json_array())");
        // Helpers, and threads that only look like one.
        ddl.push_str(&row("thr_h_live", 0, &parent("'thr_p'", "helper"), "warm"));
        ddl.push_str(&row("thr_h_settled", 0, &parent("'thr_p'", "helper"), "archived"));
        ddl.push_str(&row("thr_h_other", 0, &parent("'thr_q'", "helper"), "running"));
        ddl.push_str(&row("thr_handoff", 0, &parent("'thr_p'", "handoff"), "warm"));
        ddl.push_str(&row("thr_h_removed", 1, &parent("'thr_p'", "helper"), "warm"));
        ddl.push_str(&row("thr_h_null_parent", 0, &parent("NULL", "helper"), "archived"));
        ddl.push_str(&row("thr_h_orphan", 0, "json_object('parent', json_object('as', 'helper'), 'queued', json_array())", "archived"));
        ddl.push_str(&row(
            "thr_h_nested",
            0,
            "json_object('origin', json_object('kind', 'member', 'parent', json_object('thread', 'thr_p', 'as', 'helper')), 'queued', json_array())",
            "warm",
        ));
        // Questions put to a thread.
        let asked = |from: &str| format!("json_object('peer_questions', json_array(json_object('id', 'msg_{from}', 'from', '{from}')), 'queued', json_array())");
        ddl.push_str(&row("thr_pq", 0, &asked("thr_asker"), "warm"));
        ddl.push_str(&row("thr_pq_archived", 0, &asked("thr_asker_archived"), "archived"));
        ddl.push_str(&row("thr_pq_removed", 1, &asked("thr_asker_removed"), "warm"));
        // Queues: wakes that carry `#7` and ones that do not.
        let queued = |id: &str, text: &str| {
            format!(
                "json_object('queued', json_array(json_object('id', '{id}', 'text', {}, 'by', json_object('kind', 'hub'), 'at', 1)))",
                lit(text)
            )
        };
        let watch_text = format!("Watch matched{LAT_C2_NAMED}\nhello");
        ddl.push_str(&row("thr_q_watch", 0, &queued("board:bwt_1:prj_a", &watch_text), "warm"));
        ddl.push_str(&row("thr_q_wake", 0, &queued(&format!("{LAT_C2_WAKE_STEM}01ABC"), "a wake"), "asleep"));
        // Its words with the `\` left out: neither read takes it for #7's.
        ddl.push_str(&row("thr_q_near", 0, &queued("board:bwt_1:prj_a", "Watch matched on #7 by ha\"nd in #dev/xy\nhello"), "warm"));
        ddl.push_str(&row("thr_q_other", 0, &queued("board:wake:8:01ABC", "on #8 by someone in #dev/x"), "warm"));
        ddl.push_str(&row("thr_q_archived", 0, &queued("board:bwt_1:prj_a", &watch_text), "archived"));
        ddl.push_str(&row("thr_q_removed", 1, &queued(&format!("{LAT_C2_WAKE_STEM}01ABC"), "a wake"), "warm"));
        // Saying the words outside the queue: read before, never changed.
        ddl.push_str(&row("thr_q_stem_in_text", 0, &queued("msg_1", &format!("see {LAT_C2_WAKE_STEM}")), "warm"));
        ddl.push_str(&row(
            "thr_q_title",
            0,
            &format!("json_object('title', {}, 'queued', json_array())", lit(LAT_C2_NAMED)),
            "warm",
        ));
        // Hidden workers: removed ones of the hub, and ones that are not.
        let hidden = |kind: &str, flag: &str| format!("json_object('origin', json_object('kind', '{kind}', 'hidden', json('{flag}')), 'queued', json_array())");
        ddl.push_str(&row("thr_hw_removed_a", 1, &hidden("hub", "true"), "archived"));
        ddl.push_str(&row("thr_hw_removed_b", 1, &hidden("hub", "true"), "warm"));
        ddl.push_str(&row("thr_hw_live", 0, &hidden("hub", "true"), "warm"));
        ddl.push_str(&row("thr_hw_routine_removed", 1, &hidden("routine", "true"), "archived"));
        ddl.push_str(&row("thr_hw_one_removed", 1, &hidden("hub", "1"), "archived"));
        ddl.push_str(&row("thr_hw_false_removed", 1, &hidden("hub", "false"), "archived"));
        // Items' waits.
        let waits = |id: &str, gone: u8, waits: &str, extra: &str| {
            format!(
                "INSERT INTO {item} (id, rev, created_rev, gone, body, state) VALUES ('{id}', 1, 1, {gone}, \
                 json_object('waits_on', json_array({waits}){extra}), 'open');\n"
            )
        };
        let on = |kind: &str, key: &str, id: &str| format!("json_object('on', json_object('kind', '{kind}', '{key}', '{id}'))");
        ddl.push_str(&waits("itm_w_hold", 0, &on("hold", "hold", "hld_1"), ""));
        ddl.push_str(&waits("itm_w_item", 0, &on("item", "item", "itm_z"), ", 'hold', 'a key named so'"));
        ddl.push_str(&waits("itm_w_both", 0, &format!("{}, {}", on("item", "item", "itm_z"), on("hold", "hold", "hld_2")), ""));
        ddl.push_str(&waits("itm_w_removed", 1, &on("hold", "hold", "hld_3"), ""));
        ddl.push_str(&waits("itm_w_no_hold", 0, "json_object('on', json_object('kind', 'hold'))", ""));
        ddl.push_str(&format!("INSERT INTO {item} (id, rev, created_rev, body, state) VALUES ('itm_w_absent', 1, 1, json_object('title', 'x'), 'open');\n"));
        // Tasks reserved for a thread, open or not.
        // Each its own seq: a board's seqs are one each in a project.
        let task = |id: &str, seq: u32, gone: u8, for_thread: &str, state: &str| {
            format!(
                "INSERT INTO {post} (id, rev, created_rev, gone, body, project, seq, task_state) VALUES ('{id}', 1, 1, {gone}, \
                 json_object('task', json_object('state', '{state}', 'for_thread', {for_thread})), 'prj_a', {seq}, '{state}');\n"
            )
        };
        ddl.push_str(&task("bpo_t_ready", 1000, 0, "'thr_t1'", "ready"));
        ddl.push_str(&task("bpo_t_waiting", 1001, 0, "'thr_t2'", "waiting"));
        ddl.push_str(&task("bpo_t_claimed", 1002, 0, "'thr_t3'", "claimed"));
        ddl.push_str(&task("bpo_t_blocked", 1003, 0, "'thr_t4'", "blocked"));
        ddl.push_str(&task("bpo_t_done", 1004, 0, "'thr_t5'", "done"));
        ddl.push_str(&task("bpo_t_removed", 1005, 1, "'thr_t6'", "waiting"));
        ddl.push_str(&task("bpo_t_null", 1006, 0, "NULL", "ready"));
        ddl.push_str(&format!(
            "INSERT INTO {post} (id, rev, created_rev, body, project, seq, task_state) VALUES ('bpo_t_open', 1, 1, \
             json_object('task', json_object('state', 'ready')), 'prj_a', 1007, 'ready');\n"
        ));
        ddl.push_str("COMMIT;");
        conn.execute_batch(&ddl).unwrap();
    }

    /// What each LAT-C2 read keeps of [`lat_c2_rows`] now, and where it
    /// kept more before: only rows that say the words outside what the
    /// caller changes (a title, a message's words naming a wake it is not),
    /// which it read and left as they were.
    fn lat_c2_expected(what: &str) -> (&'static [&'static str], &'static [&'static str]) {
        match what {
            "settle helpers" => (&["thr_h_live", "thr_h_other"], &[]),
            "tasks for a thread" => (&["thr_t1", "thr_t2", "thr_t3", "thr_t4"], &[]),
            "peer askers" => (&["thr_asker"], &[]),
            "queue carries post" => (&["thr_q_wake", "thr_q_watch"], &["thr_q_stem_in_text", "thr_q_title"]),
            "removed hidden workers" => (&["thr_hw_removed_a", "thr_hw_removed_b"], &[]),
            "waiting items" => (&["itm_w_both", "itm_w_hold", "itm_w_item", "itm_w_no_hold"], &[]),
            "hold waiters" => (&["hld_1|itm_w_hold", "hld_2|itm_w_both"], &[]),
            _ => panic!("no expectation for {what}"),
        }
    }

    /// Each LAT-C2 read is found through its index, exactly the step it
    /// names, and scans no table: planned with NULLs bound (every live
    /// record, without statistics) and with what its caller binds.
    fn lat_c2_check_plans(conn: &Connection, when: &str) {
        for (what, now, _, step) in lat_c2_reads() {
            // An indexed expression is read off its index, not the row: the
            // step below holds the read to that index.
            let written = now.replace(&ITEM_HOLD_WAITS.replace("body", "i.body"), "");
            for word in ["instr(body", "instr(t.body", "instr(i.body"] {
                assert!(!written.contains(word), "{what} still reads the whole row by a word: {now}");
            }
            let mut plans = vec![bound_steps(conn, &now, lat_c2_params(what, true))];
            if when != "analyzed" {
                plans.push(steps(conn, &now));
            }
            for read in plans {
                let shown = read.join("; ");
                assert!(read.contains(&step), "{when} {what}: wants `{step}`: {now}: {shown}");
                assert!(read.iter().all(|s| !s.starts_with("SCAN ") || s.contains("VIRTUAL TABLE")), "{when} {what}: {now}: {shown}");
            }
        }
    }

    /// LAT-C2: every read LAT-C left that opened each row whose body held a
    /// word is found through an index on what it reads of the JSON, with no
    /// rows, with rows and with SQLite's statistics of them; and keeps what
    /// it kept before, read the old way over the same rows, never a decoy.
    #[test]
    fn lat_c2_reads_are_found_through_their_indexes_and_keep_what_they_did() {
        let conn = Connection::open_in_memory().unwrap();
        create(&conn).unwrap();
        lat_c2_check_plans(&conn, "empty");
        lat_c2_rows(&conn);
        lat_c2_check_plans(&conn, "with rows");
        // LAT-C's reads keep their own indexes beside the new ones, with
        // NULLs bound (every live record) and with what their callers bind.
        for (what, sql, index) in lat_c_reads() {
            assert!(plan(&conn, &sql).contains(&index), "LAT-C {what}: {sql}: {}", plan(&conn, &sql));
            let bound = bound_steps(&conn, &sql, lat_c_params(what)).join("; ");
            assert!(bound.contains(&index), "LAT-C {what}: {sql}: {bound}");
        }
        for (what, now, was, _) in lat_c2_reads() {
            let (want, read_before) = lat_c2_expected(what);
            assert_eq!(lat_c2_kept(&conn, what, &now, true), want, "{what} now");
            let mut before: Vec<&str> = want.iter().chain(read_before).copied().collect();
            before.sort_unstable();
            assert_eq!(lat_c2_kept(&conn, what, &was, false), before, "{what} as it was");
        }
        conn.execute_batch("ANALYZE;").unwrap();
        lat_c2_check_plans(&conn, "analyzed");
        for (what, sql, index) in lat_c_reads() {
            let bound = bound_steps(&conn, &sql, lat_c_params(what)).join("; ");
            assert!(bound.contains(&index), "analyzed LAT-C {what}: {sql}: {bound}");
        }
    }

    /// The threads with a message queued (`SqliteStore::threads_with_queued`,
    /// read by the hub's reconcile and its sweep of idle threads) are found
    /// through the index on how many messages a thread holds queued, never by
    /// reading every thread, with or without SQLite's statistics; and what it
    /// finds is every thread `all` holds with a message queued, in any state.
    #[test]
    fn threads_with_queued_are_found_through_the_index_on_their_queue() {
        use pill_proto::{MemberId, Thread, ThreadId};
        let name = table(RowKind::Thread);
        let n = json_indexes(RowKind::Thread).iter().position(|e| *e == THREAD_QUEUED).expect("an index on the queue");
        let sql = format!("SELECT body FROM {name} WHERE gone = 0 AND ({})", crate::store::THREADS_WITH_QUEUED);
        let step = format!("SEARCH {name} USING INDEX {name}_j{n} (<expr>>?)");
        let path = std::env::temp_dir().join(format!(
            "pill-record-threads-with-queued-{}-{}.db",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos())
        ));
        // Made as the hub makes it, then filled beside it.
        drop(crate::SqliteStore::open(&path).unwrap());
        let mut ids = pill_proto::IdGen::new();
        let member: MemberId = ids.id(1);
        let mut thread = |state: &str, queued: usize| -> (ThreadId, String) {
            let id: ThreadId = ids.id(2);
            let queued: Vec<serde_json::Value> = (0..queued)
                .map(|q| serde_json::json!({ "id": format!("job-ended:{q}"), "text": "a job ended", "by": { "kind": "hub" }, "at": 1 }))
                .collect();
            let row: Thread = serde_json::from_value(serde_json::json!({
                "id": id, "title": "A thread", "state": state, "origin": { "kind": "member", "member": member },
                "rev": 0, "created_rev": 0, "queued": queued,
            }))
            .unwrap_or_else(|why| panic!("a thread: {why}"));
            (id, serde_json::to_string(&row).unwrap())
        };
        let conn = Connection::open(&path).unwrap();
        let insert = |id: &ThreadId, gone: u8, body: &str, state: &str| {
            conn.execute(
                &format!("INSERT INTO {name} (id, rev, created_rev, gone, body, state) VALUES (?1, 1, 1, ?2, ?3, ?4)"),
                rusqlite::params![id.as_str(), gone, body, state],
            )
            .unwrap();
        };
        conn.execute_batch("BEGIN;").unwrap();
        // Many warm threads with nothing queued: a live record's most.
        for _ in 0..400 {
            let (id, body) = thread("warm", 0);
            insert(&id, 0, &body, "warm");
        }
        for (state, queued) in [("warm", 1), ("warm", 3), ("asleep", 1), ("parked", 2), ("running", 1), ("queued", 1), ("archived", 1), ("running", 0)] {
            let (id, body) = thread(state, queued);
            insert(&id, 0, &body, state);
        }
        // Removed, with a message queued: neither read finds it.
        let (id, body) = thread("warm", 1);
        insert(&id, 1, &body, "warm");
        conn.execute_batch("COMMIT;").unwrap();
        let read = plan(&conn, &sql);
        assert!(steps(&conn, &sql).contains(&step), "{sql}: {read}");
        assert!(full_scans(&conn, &sql).is_empty(), "{sql}: {read}");
        let parity = |when: &str| {
            let store = crate::SqliteStore::open(&path).unwrap();
            let mut found: Vec<ThreadId> = store.threads_with_queued().unwrap().into_iter().map(|row| row.id).collect();
            let mut all: Vec<ThreadId> = store.all::<Thread>().unwrap().into_iter().filter(|row| !row.queued.is_empty()).map(|row| row.id).collect();
            found.sort();
            all.sort();
            assert_eq!(found.len(), 7, "{when}: every state with a message queued, none removed");
            assert_eq!(found, all, "{when}");
        };
        parity("unanalyzed");
        // With statistics, as SQLite may plan once a record has them.
        conn.execute_batch("ANALYZE;").unwrap();
        let read = plan(&conn, &sql);
        assert!(steps(&conn, &sql).contains(&step), "analyzed {sql}: {read}");
        assert!(full_scans(&conn, &sql).is_empty(), "analyzed {sql}: {read}");
        parity("analyzed");
        drop(conn);
        for end in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{end}", path.display()));
        }
    }

    /// LAT-C2: a record from the build before, with rows in it and none of
    /// the new indexes, is refused by `verify` as drifted until it is
    /// opened; opened (`create` then `verify`, as `SqliteStore::with`
    /// does), it gains each over the rows it holds, the LAT-C ones left as
    /// they were, and the reads keep through them what they kept before.
    /// Opening it again changes nothing.
    #[test]
    fn a_record_from_before_gains_the_lat_c2_indexes_when_opened() {
        use rusqlite::OptionalExtension;
        let conn = Connection::open_in_memory().unwrap();
        create(&conn).unwrap();
        let (thread, item, post) = (table(RowKind::Thread), table(RowKind::Item), table(RowKind::BoardPost));
        // Appended after LAT-C's, never in their place.
        // Appended to later too: only the first ones are pinned here.
        assert_eq!(&json_indexes(RowKind::Thread)[..6], &[THREAD_SCOPE_ID, THREAD_SCOPE_KIND_PROJECT_STATE, THREAD_PEER_QUESTIONS, THREAD_PARENT, THREAD_HIDDEN_STATE, THREAD_QUEUED]);
        assert_eq!(&json_indexes(RowKind::Item)[..2], &[ITEM_OVERLAPS, ITEM_WAITS]);
        assert_eq!(&json_indexes(RowKind::BoardPost)[..1], &[BOARD_TASK_FOR_THREAD]);
        let added = [format!("{thread}_j5"), format!("{item}_j1"), format!("{post}_j0")];
        let index_sql = |conn: &Connection, name: &str| -> Option<String> {
            conn.query_row("SELECT sql FROM sqlite_master WHERE type = 'index' AND name = ?", [name], |row| row.get(0)).optional().unwrap()
        };
        let lat_c = [format!("{thread}_j3"), format!("{thread}_j4"), format!("{item}_j0")];
        let lat_c_sql: Vec<Option<String>> = lat_c.iter().map(|i| index_sql(&conn, i)).collect();
        for index in &added {
            conn.execute_batch(&format!("DROP INDEX {index};")).unwrap();
        }
        lat_c2_rows(&conn);
        let before: Vec<Vec<String>> = lat_c2_reads().iter().map(|(what, now, _, _)| lat_c2_kept(&conn, what, now, true)).collect();
        let drift = verify(&conn).expect_err("a record without the indexes has drifted");
        assert!(drift.to_string().contains("_j"), "{drift}");
        for _ in 0..2 {
            create(&conn).unwrap();
            verify(&conn).unwrap();
            for index in &added {
                assert!(index_sql(&conn, index).is_some(), "{index} is made on open");
            }
            let now_sql: Vec<Option<String>> = lat_c.iter().map(|i| index_sql(&conn, i)).collect();
            assert_eq!(now_sql, lat_c_sql, "LAT-C's indexes are left as they were");
            let check: String = conn.query_row("PRAGMA integrity_check", [], |row| row.get(0)).unwrap();
            assert_eq!(check, "ok");
            lat_c2_check_plans(&conn, "opened");
            for ((what, now, _, _), was) in lat_c2_reads().into_iter().zip(&before) {
                assert_eq!(&lat_c2_kept(&conn, what, &now, true), was, "{what}");
            }
        }
    }

    /// A record the tick's reads weigh (itm_01MA8C1R2M): items open,
    /// closed and gone, claimed or not, some leased; jobs in every state,
    /// few still queued or running; notices old and new from the hub,
    /// agents, members and routines, some for the member, some past;
    /// threads, few waiting on a peer; outcomes of every state across
    /// projects, some under a parent.
    fn tick_reads_seeded() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        create(&conn).unwrap();
        let mut ddl = String::from("BEGIN;\n");
        const JOBS: [&str; 8] = ["queued", "running", "completed", "failed", "completed", "completed", "cancelled", "completed"];
        const FROM: [&str; 4] = ["hub", "thread", "member", "routine"];
        const THREADS: [&str; 4] = ["asleep", "warm", "running", "archived"];
        for n in 0..3_000 {
            let state = if n % 4 == 0 { "open" } else { "closed" };
            let gone = i64::from(n % 29 == 0);
            let claim = if n % 3 == 0 { "NULL".to_owned() } else { format!("'thr_{:04}'", n % 300) };
            let own = if n % 2 == 0 { "NULL".to_owned() } else { format!("'thr_{:04}'", n % 50) };
            let lease = if n % 7 == 0 { n.to_string() } else { "NULL".to_owned() };
            let past = i64::from(n % 8 == 0);
            let peer_due = if n % 50 == 0 { n.to_string() } else { "NULL".to_owned() };
            ddl.push_str(&format!(
                "INSERT INTO r_item (id, rev, created_rev, gone, body, project, state, claim_thread, thread, lease_until) \
                 VALUES ('itm_{n:05}', {n}, {n}, {gone}, '{{}}', 'prj_{p}', '{state}', {claim}, {own}, {lease});\n\
                 INSERT INTO r_job (id, rev, created_rev, gone, body) VALUES ('job_{n:05}', {n}, {n}, {job_gone}, \
                 json_object('state', '{job}', 'thread', 'thr_{t:02}', 'at', {n}));\n\
                 INSERT INTO r_notice (id, rev, created_rev, body, key, \"at\", past) VALUES ('ntc_{n:05}', {n}, {n}, \
                 json_object('from', json_object('kind', '{from}'), 'for_member', json('{for_member}')), 'k{n}', {n}, {past});\n\
                 INSERT INTO r_thread (id, rev, created_rev, body, project, state, role, peer_due) \
                 VALUES ('thr_{n:04}', {n}, {n}, '{{}}', 'prj_{p}', '{thread}', 'rol_{r}', {peer_due});\n",
                p = n % 5,
                job_gone = i64::from(n % 31 == 0),
                job = JOBS[n % JOBS.len()],
                t = n % 40,
                from = FROM[n % FROM.len()],
                for_member = if n % 3 == 0 { "true" } else { "false" },
                thread = THREADS[n % THREADS.len()],
                r = n % 3,
            ));
        }
        for n in 0..400 {
            let parent = if n % 3 == 0 { "NULL".to_owned() } else { format!("'out_{:04}'", n / 5) };
            ddl.push_str(&format!(
                "INSERT INTO r_outcome (id, rev, created_rev, body, project, parent, state) VALUES ('out_{n:04}', {n}, {n}, '{{}}', 'prj_{p}', {parent}, '{state}');\n",
                p = n % 10,
                state = ["open", "open", "done", "later"][n % 4],
            ));
        }
        ddl.push_str(JOB_COLUMNS);
        ddl.push_str("COMMIT;");
        conn.execute_batch(&ddl).unwrap();
        conn
    }

    /// SQLite's plan for `sql` as it was before itm_01MA8C1R2M: the four
    /// indexes it appended dropped, in a savepoint rolled back after.
    fn plan_before_the_tick_indexes(conn: &Connection, sql: &str) -> String {
        let (item, job, outcome, notice) = (table(RowKind::Item), table(RowKind::Job), table(RowKind::Outcome), table(RowKind::Notice));
        conn.execute_batch(&format!("SAVEPOINT before; DROP INDEX {item}_j2; DROP INDEX {job}_j2; DROP INDEX {outcome}_i2; DROP INDEX {notice}_j0;")).unwrap();
        let read = plan(conn, sql);
        conn.execute_batch("ROLLBACK TO before; RELEASE before;").unwrap();
        read
    }

    /// Each read the tick (and the auto-settle sweep) runs again and again
    /// is a seek on its own index, without statistics (as every live
    /// record runs) and with them; and every read beside them on the same
    /// tables plans exactly as it did before the new indexes, with and
    /// without statistics, and through its own index without (itm_01MA8C1R2M).
    fn the_tick_reads(conn: &Connection, when: &str, analyzed: bool) {
        let item = table(RowKind::Item);
        let job = table(RowKind::Job);
        let outcome = table(RowKind::Outcome);
        let notice = table(RowKind::Notice);
        let thread = table(RowKind::Thread);
        let list = |name: &str, cond: &str| format!("SELECT body FROM {name} WHERE gone = 0 AND ({cond})");
        let moved = [
            // `auto_settle::Guards::read`: the open items' threads, only the open items.
            (crate::reduce::auto_settle::open_items_held_sql(), format!("SEARCH {item} USING INDEX {item}_j2 (<expr>=?)")),
            // And the jobs still queued or running.
            (crate::reduce::auto_settle::active_jobs_held_sql(), format!("SEARCH {job} USING INDEX {job}_j2 (<expr>=?)")),
            // `threads_with_active_notify_jobs`, the claim keepalive's: the
            // same live jobs, those whose end wakes a thread.
            (crate::store::active_notify_jobs_sql(), format!("SEARCH {job} USING INDEX {job}_j2 (<expr>=?)")),
            // `check_in::job_held`, a check-in's: those of them that are old.
            (list(job, &crate::check_in::long_jobs_sql()), format!("SEARCH {job} USING INDEX {job}_j2 (<expr>=?)")),
            // `hub::resume_due_outcomes` and `open_outcomes_of`.
            (list(outcome, "state = 'later'"), format!("SEARCH {outcome} USING INDEX {outcome}_i2 (state=?)")),
            (list(outcome, "project = ? AND state = 'open'"), format!("SEARCH {outcome} USING INDEX {outcome}_i2 (state=? AND project=?)")),
            // `hub::age_notices`: the hub's own, for no member, old enough.
            (list(notice, crate::hub::AGE_NOTICES), format!("SEARCH {notice} USING INDEX {notice}_j0 (past=? AND <expr>=? AND <expr>=? AND at<?)")),
            // `run::peer_waits_over`: only the threads waiting on a peer.
            (list(thread, crate::reduce::run::PEER_WAITS_OVER), format!("SEARCH {thread} USING INDEX {thread}_i3 (peer_due>? AND peer_due<?)")),
        ];
        for (sql, want) in moved {
            let read = plan(conn, &sql);
            assert!(read.split("; ").any(|step| step == want), "{when}: {sql}: want {want}, read {read}");
            assert!(full_scans(conn, &sql).is_empty(), "{when}: {sql}: {read}");
        }
        // The reads beside them, each with the plan it has with no
        // statistics: with statistics SQLite weighs the seed's own spread
        // (a seed claiming most items may be read whole), so there each is
        // held to the plan it had before the new indexes.
        let beside = [
            (format!("SELECT COUNT(*) FROM {job} WHERE gone = 0 AND ({})", crate::reduce::run::OPEN_JOBS_OF_A_THREAD), format!("SEARCH {job} USING INDEX {job}_j0 (<expr>=?)")),
            (list(outcome, "project = ?"), format!("SEARCH {outcome} USING INDEX {outcome}_i0 (project=?)")),
            (list(outcome, "parent = ?"), format!("SEARCH {outcome} USING INDEX {outcome}_i1 (parent=?)")),
            (list(item, "state = 'open' AND lease_until IS NOT NULL AND lease_until <= ?"), format!("SEARCH {item} USING INDEX {item}_i2 (lease_until>? AND lease_until<?)")),
            (list(item, crate::store::CLAIMED_OPEN_ITEMS), format!("SEARCH {item} USING INDEX {item}_i3 (claim_thread>?)")),
            (list(item, crate::store::OPEN_ITEMS_CLAIMED_BY), format!("SEARCH {item} USING INDEX {item}_i3 (claim_thread=?)")),
            (list(item, crate::store::OWED_ITEMS_CLAIMED_BY), format!("SEARCH {item} USING INDEX {item}_i3 (claim_thread=?)")),
            (list(item, crate::store::ITEMS_CLAIMED_BY), format!("SEARCH {item} USING INDEX {item}_i3 (claim_thread=?)")),
            // A notice by its key (`ask::` raising and withdrawing one).
            (list(notice, "key = ?"), format!("SEARCH {notice} USING INDEX {notice}_i0 (key=?)")),
        ];
        for (sql, want) in beside {
            let read = plan(conn, &sql);
            assert_eq!(read, plan_before_the_tick_indexes(conn, &sql), "{when}: {sql}");
            if !analyzed {
                assert!(read.split("; ").any(|step| step == want), "{when}: {sql}: want {want}, read {read}");
            }
        }
        // One thread's claims are few however many items are claimed, so
        // statistics leave each of these the same seek on the claiming thread.
        for filter in [crate::store::OPEN_ITEMS_CLAIMED_BY, crate::store::OWED_ITEMS_CLAIMED_BY, crate::store::ITEMS_CLAIMED_BY] {
            let sql = list(item, filter);
            let read = plan(conn, &sql);
            assert!(read.split("; ").any(|step| step == format!("SEARCH {item} USING INDEX {item}_i3 (claim_thread=?)")), "{when}: {sql}: {read}");
            assert!(full_scans(conn, &sql).is_empty(), "{when}: {sql}: {read}");
        }
        // The feed's notices (`feed::condition`, `past = 0` in id order):
        // `r_notice_i1` (`past, at`) and `r_notice_j0` both lead with
        // `past`, and SQLite may take either on a tie of cost. Without
        // statistics either is a search of the notices not yet past, never
        // a read of them all. With them, where most notices are not yet
        // past (as here), SQLite may read the table whole, as it did
        // before the new index: it is held to that plan, or to a search.
        let feed = format!("SELECT body FROM {notice} WHERE gone = 0 AND (past = 0) ORDER BY id");
        let read = plan(conn, &feed);
        let either = [format!("SEARCH {notice} USING INDEX {notice}_i1 (past=?)"), format!("SEARCH {notice} USING INDEX {notice}_j0 (past=?)")];
        let searched = read.split("; ").any(|step| either.iter().any(|want| step == want)) && full_scans(conn, &feed).is_empty();
        if analyzed {
            assert!(searched || read == plan_before_the_tick_indexes(conn, &feed), "{when}: {feed}: {read}");
        } else {
            assert!(searched, "{when}: {feed}: {read}");
        }
    }

    #[test]
    fn the_tick_reads_keep_to_their_indexes_before_and_after_analyze() {
        assert_eq!(json_indexes(RowKind::Item), &[ITEM_OVERLAPS, ITEM_WAITS, ITEM_OPEN_LIVE, ITEM_HOLD_WAITS, ITEM_PROJECT_STATE_REV, ITEM_LAST_CLAIM_ENDED]);
        assert_eq!(json_indexes(RowKind::Notice), &[NOTICE_HUB_AGE]);
        assert_eq!(indexes(RowKind::Outcome), &["project", "parent", "state, project"]);
        let empty = Connection::open_in_memory().unwrap();
        create(&empty).unwrap();
        the_tick_reads(&empty, "empty", false);
        let conn = tick_reads_seeded();
        the_tick_reads(&conn, "without statistics", false);
        conn.execute_batch("ANALYZE").unwrap();
        the_tick_reads(&conn, "analyzed", true);
        // The record, its new indexes and all, checks as this build writes it.
        verify(&conn).unwrap();
    }

    /// #46938: the claim ends a pickup's fence reads (`store::CLAIMS_ENDED_SINCE`)
    /// name the indexed expression exactly (`ITEM_LAST_CLAIM_ENDED`, on the
    /// item's alias), and search it, never reading every item, on an empty
    /// record, a seeded one without statistics and the same once analyzed;
    /// and they find what a read of every item's past claims finds of the
    /// ends at or after a time.
    #[test]
    fn claim_ends_since_a_time_search_the_newest_end_before_and_after_analyze() {
        let sql = crate::store::CLAIMS_ENDED_SINCE;
        let aliased = ITEM_LAST_CLAIM_ENDED.replace("body", "i.body");
        assert!(sql.contains(&format!("{aliased} >= ?1")), "{sql}");
        assert!(sql.contains(&format!("FROM {} i,", table(RowKind::Item))), "{sql}");
        assert_eq!(json_indexes(RowKind::Item).iter().position(|e| *e == ITEM_LAST_CLAIM_ENDED), Some(5), "r_item_j5");
        let item = table(RowKind::Item);
        let want = format!("SEARCH i USING INDEX {item}_j5 (<expr>>?)");
        let searched = |conn: &Connection, when: &str| {
            let read = steps(conn, sql);
            assert!(read.contains(&want), "{when}: want {want}, read {read:?}");
            assert!(!read.iter().any(|step| step.starts_with("SCAN ") && !step.contains("VIRTUAL TABLE")), "{when}: {read:?}");
        };
        let empty = Connection::open_in_memory().unwrap();
        create(&empty).unwrap();
        searched(&empty, "empty");

        let conn = Connection::open_in_memory().unwrap();
        create(&conn).unwrap();
        let mut ddl = String::from("BEGIN;\n");
        for n in 0..3_000i64 {
            let past: Vec<String> = (0..n % 4).map(|k| format!("{{\"thread\":\"thr_{:04}\",\"ended_at\":{}}}", (n + k) % 300, n * 10 + k)).collect();
            let body = if past.is_empty() { "{}".to_owned() } else { format!("{{\"past_claims\":[{}]}}", past.join(",")) };
            let state = if n % 4 == 0 { "open" } else { "closed" };
            ddl.push_str(&format!("INSERT INTO {item} (id, rev, created_rev, gone, body, state) VALUES ('itm_{n:05}', {n}, {n}, {gone}, '{body}', '{state}');\n", gone = i64::from(n % 29 == 0)));
        }
        ddl.push_str("COMMIT;");
        conn.execute_batch(&ddl).unwrap();
        searched(&conn, "without statistics");
        let ends = |since: i64| -> Vec<(String, i64)> {
            let mut stmt = conn.prepare(sql).unwrap();
            let mut out: Vec<(String, i64)> = stmt.query_map([since], |row| Ok((row.get(0)?, row.get(1)?))).unwrap().collect::<Result<_, _>>().unwrap();
            out.sort();
            out
        };
        let whole = |since: i64| -> Vec<(String, i64)> {
            let all = format!("SELECT json_extract(p.value, '$.thread'), MAX(json_extract(p.value, '$.ended_at')) FROM {item} i, json_each(i.body, '$.past_claims') p WHERE i.gone = 0 GROUP BY 1");
            let mut stmt = conn.prepare(&all).unwrap();
            let mut out: Vec<(String, i64)> = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?))).unwrap().collect::<Result<Vec<_>, _>>().unwrap().into_iter().filter(|(_, at)| *at >= since).collect();
            out.sort();
            out
        };
        for since in [0, 15_000, 29_000, 29_990, 40_000] {
            assert_eq!(ends(since), whole(since), "since {since}");
        }
        conn.execute_batch("ANALYZE").unwrap();
        searched(&conn, "analyzed");
        verify(&conn).unwrap();
    }

    /// The reads that moved onto the new indexes find what they found
    /// before, row for row.
    #[test]
    fn the_tick_reads_find_what_they_found_before() {
        let conn = tick_reads_seeded();
        let rows = |sql: &str, bind: &[rusqlite::types::Value]| -> Vec<(Option<String>, Option<String>)> {
            let mut stmt = conn.prepare(sql).unwrap();
            let mut out: Vec<(Option<String>, Option<String>)> = stmt
                .query_map(rusqlite::params_from_iter(bind), |row| Ok((row.get(0)?, row.get(1)?)))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap();
            out.sort();
            out
        };
        let item = table(RowKind::Item);
        let open = rows(&crate::reduce::auto_settle::open_items_held_sql(), &[]);
        assert_eq!(open, rows(&format!("SELECT claim_thread, thread FROM {item} WHERE gone = 0 AND state = 'open'"), &[]));
        assert!(open.len() > 500 && open.iter().any(|(claim, _)| claim.is_none()), "the premise: open items, some unclaimed, {}", open.len());

        let job = table(RowKind::Job);
        let active = rows(&crate::reduce::auto_settle::active_jobs_held_sql(), &[]);
        assert_eq!(
            active,
            rows(&format!("SELECT json_extract(body, '$.thread'), json_extract(body, '$.notify_thread') FROM {job} WHERE gone = 0 AND json_extract(body, '$.state') IN ('queued', 'running')"), &[])
        );
        assert!(active.len() > 500, "the premise: queued and running jobs, {}", active.len());

        let notice = table(RowKind::Notice);
        let at = rusqlite::types::Value::Integer(2_000);
        let aged = rows(&format!("SELECT id, NULL FROM {notice} WHERE gone = 0 AND ({})", crate::hub::AGE_NOTICES), std::slice::from_ref(&at));
        let before = "past = 0 AND \"at\" <= ? AND json_extract(body, '$.from.kind') = 'hub' AND coalesce(json_extract(body, '$.for_member'), 0) = 0";
        assert_eq!(aged, rows(&format!("SELECT id, NULL FROM {notice} WHERE gone = 0 AND ({before})"), std::slice::from_ref(&at)));
        assert!(aged.len() > 100, "the premise: old hub notices to age, {}", aged.len());

        let thread = table(RowKind::Thread);
        let due = rows(&format!("SELECT id, NULL FROM {thread} WHERE gone = 0 AND ({})", crate::reduce::run::PEER_WAITS_OVER), std::slice::from_ref(&at));
        assert_eq!(due, rows(&format!("SELECT id, NULL FROM {thread} WHERE gone = 0 AND (peer_due <= ?)"), std::slice::from_ref(&at)));
        assert!(!due.is_empty(), "the premise: askers due");
    }

    /// A record of 6,000 threads over 12 projects, most of them archived
    /// or parked, half of them registered with a few revisions each, and
    /// SQLite's statistics of them (`ANALYZE`): what a long-lived hub's
    /// planner weighs for `stale_work`'s view of one project.
    fn threads_with_registrations() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        create(&conn).unwrap();
        const STATES: [&str; 8] = ["archived", "archived", "archived", "parked", "warm", "asleep", "running", "queued"];
        let hub = serde_json::to_string(&pill_proto::Actor::Hub).unwrap().replace('\'', "''");
        let mut ddl = String::from("BEGIN;\n");
        for n in 0..6_000 {
            ddl.push_str(&format!(
                "INSERT INTO r_thread (id, rev, created_rev, gone, body, project, state, role) VALUES ('thr_{n:05}', {n}, {n}, {gone}, '{{}}', 'prj_{p:02}', '{state}', 'rol_{r}');\n",
                gone = i64::from(n % 41 == 0),
                p = n % 12,
                state = STATES[n % STATES.len()],
                r = n % 3,
            ));
            if n % 2 == 0 {
                ddl.push_str(&format!(
                    "INSERT INTO thread_registry (thread_id, project_id, root_thread, state, current_title, current_desc, lineage_json, registered_at, updated_at, verified_at) \
                     VALUES ('thr_{n:05}', 'prj_{p:02}', 'thr_{n:05}', 'active', 't', 'd', '{{}}', {n}, {n}, {n});\n",
                    p = n % 12,
                ));
                for seq in 1..=(1 + n % 4) {
                    let by = if seq == 1 { hub.clone() } else { "{\"kind\":\"member\"}".to_owned() };
                    ddl.push_str(&format!(
                        "INSERT INTO thread_registry_history (thread_id, seq, project_id, at, title, short_desc, by_json, reason) \
                         VALUES ('thr_{n:05}', {seq}, 'prj_{p:02}', {n}, 't', 'd', '{by}', 'update');\n",
                        p = n % 12,
                    ));
                }
            }
        }
        ddl.push_str("COMMIT;\nANALYZE;");
        conn.execute_batch(&ddl).unwrap();
        conn
    }

    /// `stale_work`'s view of one project (`reduce::registry::
    /// OPEN_THREADS_WITH_REGISTRATIONS`) is one read through `r_thread`'s
    /// index on `(project, state)`, its registrations and their history on
    /// their primary keys: never a scan of any table, with no statistics
    /// (as every live record is) and once SQLite has them, bound to NULL
    /// and to a real project. One thread with its registration
    /// (`THREAD_WITH_REGISTRATION`) is read on primary keys alone.
    #[test]
    fn a_projects_open_threads_with_their_registrations_are_read_through_indexes_alone() {
        use crate::reduce::registry::{OPEN_THREADS_WITH_REGISTRATIONS, THREAD_WITH_REGISTRATION};
        let name = table(RowKind::Thread);
        let at = indexes(RowKind::Thread).iter().position(|i| *i == "project, state").expect("r_thread's index on (project, state)");
        let hub = serde_json::to_string(&pill_proto::Actor::Hub).unwrap();
        let bound = |conn: &Connection, sql: &str, first: &str| -> Vec<String> {
            let mut stmt = conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
            stmt.query_map(rusqlite::params![first, hub], |row| row.get::<_, String>(3)).unwrap().collect::<Result<_, _>>().unwrap()
        };
        let unanalyzed = {
            let conn = Connection::open_in_memory().unwrap();
            create(&conn).unwrap();
            conn
        };
        for (what, conn) in [("unanalyzed", unanalyzed), ("analyzed", threads_with_registrations())] {
            let analyzed: i64 = conn.query_row("SELECT COUNT(*) FROM sqlite_master WHERE name = 'sqlite_stat1'", [], |row| row.get(0)).unwrap();
            assert_eq!(analyzed > 0, what == "analyzed", "the premise: {what}");
            for (sql, first, lead) in [
                (OPEN_THREADS_WITH_REGISTRATIONS, "prj_03", format!("SEARCH t USING INDEX {name}_i{at} (project=? AND state=?)")),
                (THREAD_WITH_REGISTRATION, "thr_00042", "SEARCH t USING PRIMARY KEY (id=?)".to_owned()),
            ] {
                for read in [steps(&conn, sql), bound(&conn, sql, first)] {
                    let joined = read.join("; ");
                    assert!(read.iter().all(|step| !step.starts_with("SCAN ")), "{what}: a scan: {joined}");
                    assert!(read.contains(&lead), "{what}: {lead}: {joined}");
                    assert!(read.iter().any(|step| step.starts_with("SEARCH g USING PRIMARY KEY (thread_id=?)")), "{what}: {joined}");
                    let history: Vec<&String> = read.iter().filter(|step| step.contains(" h ")).collect();
                    assert_eq!(history.len(), 3, "{what}: the latest reason, who wrote one and who its description: {joined}");
                    assert!(history.iter().all(|step| step.starts_with("SEARCH h USING PRIMARY KEY (thread_id=?)")), "{what}: {joined}");
                    assert!(read.iter().any(|step| step.starts_with("SEARCH p USING PRIMARY KEY (thread_id=? AND seq=?)")), "{what}: the revision before: {joined}");
                    assert!(!joined.contains("TEMP B-TREE"), "{what}: a sort: {joined}");
                }
            }
        }
    }

    /// Latency Wave A3: a record of many contacts, few of the owner's tier
    /// (one live, one gone) and the rest of every other tier or none.
    fn contacts_seeded(conn: &Connection) {
        let name = table(RowKind::Contact);
        let mut ddl = String::from("BEGIN;\n");
        for n in 0..600 {
            let tier = ["trusted", "read_only", "custom", "blocked"][n % 4];
            let access = if n % 9 == 0 { "NULL".to_owned() } else { format!("json_object('tier', '{tier}')") };
            ddl.push_str(&format!(
                "INSERT INTO {name} (id, rev, created_rev, body) VALUES ('ctc_{n:05}', {n}, {n}, json_object('id', 'ctc_{n:05}', 'name', 'Someone {n}', 'access', json({access})));\n"
            ));
        }
        ddl.push_str(&format!("INSERT INTO {name} (id, rev, created_rev, body) VALUES ('ctc_owner', 700, 1, json_object('id', 'ctc_owner', 'name', 'You', 'access', json_object('tier', 'owner')));\n"));
        ddl.push_str(&format!("INSERT INTO {name} (id, rev, created_rev, gone, body) VALUES ('ctc_owner_gone', 701, 2, 1, json_object('id', 'ctc_owner_gone', 'name', 'You', 'access', json_object('tier', 'owner')));\n"));
        ddl.push_str("COMMIT;");
        conn.execute_batch(&ddl).unwrap();
    }

    /// The owner's contact as every contact read in id order found it: the
    /// live ones of his tier, by id.
    fn owners_by_scan(conn: &Connection) -> Vec<String> {
        let sql = format!("SELECT id FROM {} WHERE gone = 0 AND json_extract(body, '$.access.tier') = 'owner' ORDER BY id", table(RowKind::Contact));
        let mut stmt = conn.prepare(&sql).unwrap();
        stmt.query_map([], |row| row.get::<_, String>(0)).unwrap().collect::<Result<_, _>>().unwrap()
    }

    /// The owner's contact as `reduce::assistant::owner_contacts_sql` reads it.
    fn owners_by_index(conn: &Connection) -> Vec<String> {
        let sql = crate::reduce::assistant::owner_contacts_sql().replacen("SELECT body", "SELECT id", 1);
        let mut stmt = conn.prepare(&sql).unwrap();
        stmt.query_map([], |row| row.get::<_, String>(0)).unwrap().collect::<Result<_, _>>().unwrap()
    }

    /// Latency Wave A3: the owner's contact (`reduce::assistant::owner_contacts_sql`,
    /// as `owner_in`, `Owners::owner`, `wiki::owner_contact` and
    /// `SqliteStore::owner_contact` read it) is searched through its own
    /// index, `r_contact_j0`, with no sort, never by reading every contact:
    /// with no rows, with many, and once SQLite has their statistics. It
    /// finds what reading every contact found.
    #[test]
    fn the_owners_contact_is_found_through_its_index_before_and_after_analyze() {
        let name = table(RowKind::Contact);
        assert_eq!(json_indexes(RowKind::Contact), &[CONTACT_OWNER]);
        let sql = crate::reduce::assistant::owner_contacts_sql();
        let check = |conn: &Connection, when: &str| {
            let read = plan(conn, &sql);
            assert!(read.contains(&format!("SEARCH {name} USING INDEX {name}_j0 (<expr>=?)")), "{when}: {sql}: {read}");
            assert!(full_scans(conn, &sql).is_empty(), "{when}: {sql}: {read}");
            assert!(!read.contains("TEMP B-TREE"), "{when}: {sql}: {read}");
        };
        let empty = Connection::open_in_memory().unwrap();
        create(&empty).unwrap();
        check(&empty, "empty");
        assert!(owners_by_index(&empty).is_empty());
        let conn = Connection::open_in_memory().unwrap();
        create(&conn).unwrap();
        contacts_seeded(&conn);
        check(&conn, "without statistics");
        assert_eq!(owners_by_index(&conn), vec!["ctc_owner".to_owned()], "the live owner alone, never the gone one");
        assert_eq!(owners_by_index(&conn), owners_by_scan(&conn));
        conn.execute_batch("ANALYZE").unwrap();
        check(&conn, "analyzed");
        assert_eq!(owners_by_index(&conn), owners_by_scan(&conn));
        // Gone, then back: the index follows the row.
        conn.execute_batch(&format!("UPDATE {name} SET gone = 1 WHERE id = 'ctc_owner'; UPDATE {name} SET gone = 0 WHERE id = 'ctc_owner_gone';")).unwrap();
        assert_eq!(owners_by_index(&conn), vec!["ctc_owner_gone".to_owned()]);
        assert_eq!(owners_by_index(&conn), owners_by_scan(&conn));
        verify(&conn).unwrap();
    }

    /// Latency Wave A3: a record from the build before, with contacts in it
    /// and no owner's index, is refused by `verify` as drifted until it is
    /// opened; opened (`create` then `verify`, as `SqliteStore::with` does)
    /// it gains `r_contact_j0` over the rows it holds, with no new version
    /// (`PRAGMA user_version` as it was), and the owner's
    /// contact is found through it as it was found before. Opening it again
    /// changes nothing.
    #[test]
    fn a_record_from_before_gains_the_owners_contact_index_when_opened() {
        use rusqlite::OptionalExtension;
        let conn = Connection::open_in_memory().unwrap();
        create(&conn).unwrap();
        let name = table(RowKind::Contact);
        let index = format!("{name}_j0");
        conn.execute_batch(&format!("DROP INDEX {index};")).unwrap();
        contacts_seeded(&conn);
        let before = owners_by_scan(&conn);
        assert_eq!(before, vec!["ctc_owner".to_owned()]);
        let drift = verify(&conn).expect_err("a record without the index has drifted");
        assert!(drift.to_string().contains(&index), "{drift}");
        // At this build's version, as `SqliteStore::with` leaves a record:
        // opened, it stays at it (an index asks for no new version).
        conn.pragma_update(None, "user_version", crate::migrate::CURRENT_SCHEMA_VERSION).unwrap();
        let version = crate::migrate::user_version(&conn).unwrap();
        for _ in 0..2 {
            create(&conn).unwrap();
            verify(&conn).unwrap();
            assert_eq!(crate::migrate::user_version(&conn).unwrap(), version, "no new version for an index");
            let sql: Option<String> = conn.query_row("SELECT sql FROM sqlite_master WHERE type = 'index' AND name = ?", [&index], |row| row.get(0)).optional().unwrap();
            assert!(sql.is_some_and(|sql| sql.contains(CONTACT_OWNER)), "{index} is made on open");
            let check: String = conn.query_row("PRAGMA integrity_check", [], |row| row.get(0)).unwrap();
            assert_eq!(check, "ok");
            assert!(plan(&conn, &crate::reduce::assistant::owner_contacts_sql()).contains(&format!("USING INDEX {index}")));
            assert_eq!(owners_by_index(&conn), before);
        }
    }

    /// Latency Wave A3 follow-up (R2): the upgrade above, through the real
    /// open. A record made on disk as the hub makes it (`SqliteStore::open`),
    /// then left as the build before left it (no `r_contact_j0`) with
    /// contacts in it, is opened through `SqliteStore::open` twice: each
    /// time it keeps its version (`PRAGMA user_version` as this build
    /// writes it), gains the owner's index over the rows it holds, checks
    /// clean, reads the owner's contact through the index, and
    /// `SqliteStore::owner_contact` finds the live owner, never the gone one.
    #[test]
    fn a_record_from_before_opened_on_disk_gains_the_owners_contact_index() {
        use pill_proto::assistant::{ContactAccess, Tier};
        use pill_proto::Contact;
        use rusqlite::OptionalExtension;
        // Ids end in a ULID, as a contact's must: the gone owner first by
        // id, then every other contact, then the live owner.
        const GONE_OWNER: &str = "ctc_01JC0000000000000000000001";
        const OWNER: &str = "ctc_01JE0000000000000000000001";
        let name = table(RowKind::Contact);
        let index = format!("{name}_j0");
        let path = std::env::temp_dir().join(format!(
            "pill-record-owner-contact-upgrade-{}-{}.db",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos())
        ));
        // Made as the hub makes it, then taken back to the build before.
        drop(crate::SqliteStore::open(&path).unwrap());
        let contact = |id: &str, tier: Option<Tier>| -> String {
            let access = tier.map(|tier| serde_json::to_value(ContactAccess { tier, ..ContactAccess::default() }).unwrap());
            let mut body = serde_json::json!({ "id": id, "name": format!("Contact {id}"), "rev": 1, "created_rev": 1 });
            if let Some(access) = access {
                body["access"] = access;
            }
            let row: Contact = serde_json::from_value(body).unwrap_or_else(|why| panic!("a contact: {why}"));
            serde_json::to_string(&row).unwrap()
        };
        let conn = Connection::open(&path).unwrap();
        let version = crate::migrate::user_version(&conn).unwrap();
        assert_eq!(version, crate::migrate::CURRENT_SCHEMA_VERSION, "made at this build's version");
        conn.execute_batch(&format!("DROP INDEX {index};")).unwrap();
        let insert = |id: &str, gone: u8, body: &str| {
            conn.execute(&format!("INSERT INTO {name} (id, rev, created_rev, gone, body) VALUES (?1, 1, 1, ?2, ?3)"), rusqlite::params![id, gone, body]).unwrap();
        };
        conn.execute_batch("BEGIN;").unwrap();
        for n in 0..200 {
            let tier = [Some(Tier::Trusted), Some(Tier::ReadOnly), None][n % 3];
            let id = format!("ctc_01JD{n:022}");
            insert(&id, 0, &contact(&id, tier));
        }
        // Gone, of the owner's tier, and before the live one by id: never found.
        insert(GONE_OWNER, 1, &contact(GONE_OWNER, Some(Tier::Owner)));
        insert(OWNER, 0, &contact(OWNER, Some(Tier::Owner)));
        conn.execute_batch("COMMIT;").unwrap();
        let before = owners_by_scan(&conn);
        assert_eq!(before, vec![OWNER.to_owned()]);
        drop(conn);
        for open in 0..2 {
            let store = crate::SqliteStore::open(&path).unwrap();
            let owner = store.owner_contact().unwrap().unwrap_or_else(|| panic!("open {open}: the owner's contact"));
            assert_eq!(owner.id.as_str(), OWNER, "open {open}");
            assert_eq!(owner.tier(), Tier::Owner, "open {open}");
            drop(store);
            let conn = Connection::open(&path).unwrap();
            assert_eq!(crate::migrate::user_version(&conn).unwrap(), version, "open {open}: no new version for an index");
            let sql: Option<String> = conn.query_row("SELECT sql FROM sqlite_master WHERE type = 'index' AND name = ?", [&index], |row| row.get(0)).optional().unwrap();
            assert!(sql.is_some_and(|sql| sql.contains(CONTACT_OWNER)), "open {open}: {index} is made on open");
            let check: String = conn.query_row("PRAGMA integrity_check", [], |row| row.get(0)).unwrap();
            assert_eq!(check, "ok", "open {open}");
            let owners = crate::reduce::assistant::owner_contacts_sql();
            let read = plan(&conn, &owners);
            assert!(read.contains(&format!("USING INDEX {index}")), "open {open}: {owners}: {read}");
            assert!(full_scans(&conn, &owners).is_empty(), "open {open}: {owners}: {read}");
            assert!(!read.contains("TEMP B-TREE"), "open {open}: {owners}: {read}");
            assert_eq!(owners_by_index(&conn), before, "open {open}");
        }
        for end in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{end}", path.display()));
        }
    }

    /// Revisions of 30 deliverables, each written by one of six threads or
    /// by a person (no `actor.thread`), some gone.
    fn deliverable_revisions_seeded(conn: &Connection) {
        let mut ddl = String::from("BEGIN;\n");
        for d in 0..30 {
            ddl.push_str(&format!(
                "INSERT INTO r_deliverable (id, rev, created_rev, body, project, thread, archived, updated_at) \
                 VALUES ('del_{d:02}', {d}, {d}, '{{}}', 'prj_a', 'thr_{t}', 0, {d});\n",
                t = d % 6
            ));
            for seq in 1..=8 {
                let actor = if seq % 4 == 0 { "json_object('kind', 'member', 'member', 'mem_a')".to_owned() } else { format!("json_object('kind', 'thread', 'thread', 'thr_{}')", (d + seq) % 6) };
                ddl.push_str(&format!(
                    "INSERT INTO r_deliverable_revision (id, rev, created_rev, gone, body, deliverable, seq, state) \
                     VALUES ('rev_{d:02}_{seq}', {seq}, {seq}, {gone}, json_object('actor', {actor}), 'del_{d:02}', {seq}, 'committed');\n",
                    gone = i32::from(seq == 7)
                ));
            }
        }
        ddl.push_str("COMMIT;");
        conn.execute_batch(&ddl).unwrap();
    }

    /// A thread's deliverables (`deliverables.list` with `thread`: those it
    /// made and those it wrote a revision of) and what it wrote of each
    /// (`THREAD_REVISIONS`) are read through `r_deliverable_revision_j0`,
    /// the revisions' thread index; another thread's next standing revision
    /// and the thread's window up to it (`NEXT_OTHER_THREAD`,
    /// `THREAD_WINDOW_OPEN`, `THREAD_WINDOW_BOUNDED`) through `_j1`, the
    /// deliverable's lineage: each from its index alone, never reading a
    /// revision's row, on an empty record, a seeded one, and once SQLite has
    /// its statistics. Opening a record from before makes the indexes with
    /// no new version.
    #[test]
    fn a_threads_deliverable_revisions_are_found_through_their_thread_index() {
        use crate::reduce::deliverable::{NEXT_OTHER_THREAD, THREADS_DELIVERABLES, THREAD_REVISIONS, THREAD_WINDOW_BOUNDED, THREAD_WINDOW_OPEN};
        let name = table(RowKind::DeliverableRevision);
        let j0 = format!("{name}_j0");
        let j1 = format!("{name}_j1");
        assert_eq!(json_indexes(RowKind::DeliverableRevision), &[DELIVERABLE_REVISION_ACTOR_THREAD, DELIVERABLE_REVISION_DELIVERABLE_SEQ_THREAD]);
        let listed = format!(
            "SELECT body FROM {} WHERE gone = 0 AND (project = ? AND {THREADS_DELIVERABLES} AND archived = 0) ORDER BY updated_at DESC, id DESC LIMIT ?",
            table(RowKind::Deliverable)
        );
        let check = |conn: &Connection, when: &str| {
            for (sql, index) in [
                (listed.as_str(), &j0),
                (THREAD_REVISIONS, &j0),
                (NEXT_OTHER_THREAD, &j1),
                (THREAD_WINDOW_OPEN, &j1),
                (THREAD_WINDOW_BOUNDED, &j1),
            ] {
                let read = plan(conn, sql);
                assert!(read.contains(&format!("USING COVERING INDEX {index}")), "{when}: {sql}: {read}");
                assert!(full_scans(conn, sql).is_empty(), "{when}: {sql}: {read}");
                // Every step on the revisions reads the index alone, never a row.
                for step in steps(conn, sql).iter().filter(|step| step.contains(name)) {
                    assert!(step.contains("USING COVERING INDEX"), "{when}: {sql}: {step}");
                }
            }
        };
        let empty = Connection::open_in_memory().unwrap();
        create(&empty).unwrap();
        check(&empty, "empty");
        let conn = Connection::open_in_memory().unwrap();
        create(&conn).unwrap();
        deliverable_revisions_seeded(&conn);
        check(&conn, "without statistics");
        let ids = |sql: &str, params: &[&dyn rusqlite::ToSql]| -> Vec<String> {
            let mut stmt = conn.prepare(sql).unwrap();
            stmt.query_map(params, |row| row.get::<_, String>(0)).unwrap().collect::<Result<_, _>>().unwrap()
        };
        let by_index = ids(&format!("SELECT id FROM {} WHERE gone = 0 AND {THREADS_DELIVERABLES} ORDER BY id", table(RowKind::Deliverable)), &[&"thr_0", &"thr_0"]);
        let by_scan = ids(
            &format!(
                "SELECT id FROM {d} WHERE gone = 0 AND (thread = ?1 OR id IN (SELECT deliverable FROM {name} NOT INDEXED WHERE gone = 0 AND json_extract(body, '$.actor.thread') = ?1)) ORDER BY id",
                d = table(RowKind::Deliverable)
            ),
            &[&"thr_0"],
        );
        assert!(!by_index.is_empty());
        assert_eq!(by_index, by_scan);
        type Window = (i64, i64, i64, Option<i64>, Option<i64>);
        let window: Window = conn.query_row(THREAD_REVISIONS, ["thr_0", "del_05"], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))).unwrap();
        // del_05's revisions by thr_0: seq 1 (6 % 6) and 7 (gone) of 1..=8 skipping the person's 4 and 8.
        assert_eq!(window, (1, 1, 1, Some(1), Some(1)));
        let next: Option<i64> = conn.query_row(NEXT_OTHER_THREAD, rusqlite::params!["del_05", 1, "thr_0"], |r| r.get(0)).unwrap();
        assert_eq!(next, Some(2), "thr_1 wrote seq 2 after");
        let next: Option<i64> = conn.query_row(NEXT_OTHER_THREAD, rusqlite::params!["del_05", 7, "thr_0"], |r| r.get(0)).unwrap();
        assert_eq!(next, None, "only the person's seq 8 after 7: never another thread");
        let bounded: (Option<i64>, i64) = conn.query_row(THREAD_WINDOW_BOUNDED, rusqlite::params!["del_05", 1, 2, "thr_0"], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!(bounded, (Some(1), 1));
        // From seq 3: the person's 4 and 8 count beside the thread's own, another thread's never (7 is gone).
        let open: (Option<i64>, i64) = conn.query_row(THREAD_WINDOW_OPEN, rusqlite::params!["del_05", 3, "thr_0"], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!(open, (Some(8), 2));
        conn.execute_batch("ANALYZE").unwrap();
        check(&conn, "analyzed");
        verify(&conn).unwrap();
        // A record from before: refused as drifted until opened, then made
        // on open with no new version.
        conn.execute_batch(&format!("DROP INDEX {j0}; DROP INDEX {j1};")).unwrap();
        assert!(verify(&conn).expect_err("drifted").to_string().contains(&j0));
        conn.pragma_update(None, "user_version", crate::migrate::CURRENT_SCHEMA_VERSION).unwrap();
        create(&conn).unwrap();
        verify(&conn).unwrap();
        assert_eq!(crate::migrate::user_version(&conn).unwrap(), crate::migrate::CURRENT_SCHEMA_VERSION);
        check(&conn, "reopened");
    }

    /// 2,000 deliverables and 2,000 pages of seven projects, the
    /// deliverables of 90 threads and 40 outcomes, one in 50 archived and
    /// one in four a working asset.
    fn delivered_seeded() -> Connection {
        let (d, p) = (table(RowKind::Deliverable), table(RowKind::Page));
        let conn = Connection::open_in_memory().unwrap();
        create(&conn).unwrap();
        let mut ddl = String::from("BEGIN;\n");
        for n in 0..2_000 {
            let project = n % 7;
            ddl.push_str(&format!(
                "INSERT INTO {d} (id, rev, created_rev, body, project, thread, outcome, source_key, archived, updated_at) \
                 VALUES ('del_{n:05}', {n}, {n}, '{body}', 'prj_{project}', 'thr_{t}', 'out_{o}', 'key_{n}', {gone}, {at});\n",
                body = if n % 4 == 1 { r#"{"role":"working_asset"}"# } else { "{}" },
                t = n % 90,
                o = n % 40,
                gone = i32::from(n % 50 == 0),
                at = n / 3
            ));
            ddl.push_str(&format!("INSERT INTO {p} (id, rev, created_rev, body) VALUES ('pag_{n:05}', {n}, {n}, json_object('project', 'prj_{project}', 'versions', json_array(json_object('at', 1), json_object('at', {at}))));\n", at = n / 3));
        }
        ddl.push_str("COMMIT;");
        conn.execute_batch(&ddl).unwrap();
        conn
    }

    /// The Deliverables screen's list, a page at a time: a project's and
    /// every project's, deliverables and pages alike, walked newest first
    /// along the index that orders it, never sorted; after a cursor, sought
    /// to where it stands, never walked from the top. With the working
    /// assets left out, as by default, and with them.
    #[test]
    fn a_page_of_the_deliverables_list_is_walked_along_its_index_and_sought_after_a_cursor() {
        let (d, p) = (table(RowKind::Deliverable), table(RowKind::Page));
        let filled = delivered_seeded();
        let empty = Connection::open_in_memory().unwrap();
        create(&empty).unwrap();
        let (live, whole) = ("archived = 0", format!("{PAGE_CHANGED_AT} IS NOT NULL"));
        let (one, ones) = ("project = ?", "json_extract(body, '$.project') = ?");
        let sought = "(updated_at, id) < (?, ?)";
        let finals = crate::reduce::deliverable::FINALS_ONLY;
        // What is read, its order, and the index with what it is sought by.
        let mut reads = vec![
            (p, whole.clone(), PAGE_CHANGED_AT, format!("{p} USING INDEX {p}_j0")),
            (p, format!("{whole} AND {PAGE_CHANGED_BEFORE}"), PAGE_CHANGED_AT, format!("SEARCH {p} USING INDEX {p}_j0 (<expr><?)")),
            (p, format!("{whole} AND {ones}"), PAGE_CHANGED_AT, format!("SEARCH {p} USING INDEX {p}_j1 (<expr>=?")),
            (p, format!("{whole} AND {ones} AND {PAGE_CHANGED_BEFORE}"), PAGE_CHANGED_AT, format!("SEARCH {p} USING INDEX {p}_j1 (<expr>=? AND <expr><?)")),
        ];
        for live in [live.to_owned(), format!("{live} AND {finals}")] {
            reads.extend([
                (d, format!("1 = 1 AND {live}"), "updated_at", format!("SCAN {d} USING INDEX {d}_i4")),
                (d, format!("1 = 1 AND {live} AND {sought}"), "updated_at", format!("SEARCH {d} USING INDEX {d}_i4 ((updated_at,id)<(?,?))")),
                (d, format!("1 = 1 AND {one} AND {live}"), "updated_at", format!("SEARCH {d} USING INDEX {d}_i0 (project=? AND archived=?)")),
                (d, format!("1 = 1 AND {one} AND {live} AND {sought}"), "updated_at", format!("SEARCH {d} USING INDEX {d}_i0 (project=? AND archived=? AND (updated_at,id)<(?,?))")),
            ]);
        }
        let check = |conn: &Connection, when: &str| {
            for (table, cond, at, wanted) in &reads {
                let sql = format!("SELECT body FROM {table} WHERE gone = 0 AND ({cond}) ORDER BY {at} DESC, id DESC LIMIT ?");
                let read = plan(conn, &sql);
                assert!(read.contains(wanted.as_str()) && !read.contains("TEMP B-TREE"), "{when}: {sql}: {read}");
            }
        };
        check(&empty, "empty");
        check(&filled, "without statistics");
        filled.execute_batch("ANALYZE").unwrap();
        check(&filled, "analyzed");
    }

    /// The reads of deliverables that name no project keep the index of what
    /// they do name, beside the one that orders every project's: a thread's
    /// (`deliverables.list`, its cards), a thread's settlement
    /// (`reduce::run::settlement_of`) and an outcome's. Each with its values
    /// unknown and with ones the record holds, since with statistics SQLite
    /// weighs the value too. The two lists with the working assets left out,
    /// as by default, and with them; a settlement asks for no role.
    #[test]
    fn the_every_project_index_takes_no_read_of_a_thread_or_an_outcome() {
        let d = table(RowKind::Deliverable);
        let mut reads = vec![(format!("SELECT body FROM {d} WHERE gone = 0 AND (thread = ? AND archived = 0)"), "'thr_7'", format!("SEARCH {d} USING INDEX {d}_i2 (thread=?)"))];
        for live in ["archived = 0".to_owned(), format!("archived = 0 AND {}", crate::reduce::deliverable::FINALS_ONLY)] {
            let page = |cond: &str| format!("SELECT body FROM {d} WHERE gone = 0 AND (1 = 1 AND {cond} AND {live}) ORDER BY updated_at DESC, id DESC LIMIT ?");
            reads.extend([
                (page(crate::reduce::deliverable::THREADS_DELIVERABLES), "'thr_7'", format!("SEARCH {d} USING PRIMARY KEY (id=?)")),
                (page("outcome = ?"), "'out_7'", format!("SEARCH {d} USING INDEX {d}_i3 (outcome=?)")),
            ]);
        }
        let check = |conn: &Connection, when: &str| {
            for (sql, value, wanted) in &reads {
                for sql in [sql.clone(), sql.replace("LIMIT ?", "LIMIT 51").replace('?', value)] {
                    let read = plan(conn, &sql);
                    assert!(read.contains(wanted.as_str()), "{when}: {sql}: {read}");
                    assert!(!read.contains(&format!("{d}_i4")) && full_scans(conn, &sql).is_empty(), "{when}: {sql}: {read}");
                }
            }
        };
        let empty = Connection::open_in_memory().unwrap();
        create(&empty).unwrap();
        check(&empty, "empty");
        let filled = delivered_seeded();
        check(&filled, "without statistics");
        filled.execute_batch("ANALYZE").unwrap();
        check(&filled, "analyzed");
    }

    /// The count of a project's live deliverables, and of those outside
    /// projects, asked at each registration and unarchiving, is answered by
    /// the index alone, reading no row; and counts what a scan does.
    #[test]
    fn the_count_of_live_deliverables_is_answered_by_its_index_alone() {
        use crate::reduce::deliverable::{ACTIVE_DELIVERABLES_IN_PROJECT, ACTIVE_DELIVERABLES_OUTSIDE_PROJECTS};
        let d = table(RowKind::Deliverable);
        let wanted = format!("SEARCH {d} USING COVERING INDEX {d}_i0 (project=? AND archived=?)");
        let check = |conn: &Connection, when: &str| {
            // With its project unknown, and with one the record holds, since
            // with statistics SQLite weighs the value too.
            for sql in [ACTIVE_DELIVERABLES_IN_PROJECT.to_owned(), ACTIVE_DELIVERABLES_IN_PROJECT.replace('?', "'prj_3'"), ACTIVE_DELIVERABLES_OUTSIDE_PROJECTS.to_owned()] {
                assert_eq!(plan(conn, &sql), wanted, "{when}: {sql}");
            }
        };
        let empty = Connection::open_in_memory().unwrap();
        create(&empty).unwrap();
        check(&empty, "empty");
        let filled = delivered_seeded();
        // One project's moved outside projects.
        assert!(filled.execute(&format!("UPDATE {d} SET project = NULL WHERE project = 'prj_5'"), []).unwrap() > 0);
        check(&filled, "without statistics");
        let scanned = |cond: &str| -> i64 { filled.query_row(&format!("SELECT COUNT(*) FROM {d} NOT INDEXED WHERE gone = 0 AND archived = 0 AND {cond}"), [], |row| row.get(0)).unwrap() };
        let inside: i64 = filled.query_row(ACTIVE_DELIVERABLES_IN_PROJECT, ["prj_3"], |row| row.get(0)).unwrap();
        let outside: i64 = filled.query_row(ACTIVE_DELIVERABLES_OUTSIDE_PROJECTS, [], |row| row.get(0)).unwrap();
        assert!(inside > 0 && outside > 0);
        assert_eq!((inside, outside), (scanned("project = 'prj_3'"), scanned("project IS NULL")));
        filled.execute_batch("ANALYZE").unwrap();
        check(&filled, "analyzed");
    }

    /// Jobs of 60 threads as a busy record keeps them: nearly all ended,
    /// each with output in its body, a few that kept a sandbox or wake a
    /// thread, and `gone_in` of every ten let go of, their bodies cut as
    /// `reduce::job::retire` cuts them. Their columns as every write of one
    /// leaves them.
    fn jobs_seeded(gone_in: usize) -> Connection {
        const STATES: [&str; 20] = [
            "done", "done", "failed", "done", "stopped", "done", "done", "done", "failed", "done", "done", "done", "done", "queued", "done", "done", "failed", "done", "running", "done",
        ];
        let conn = Connection::open_in_memory().unwrap();
        create(&conn).unwrap();
        conn.execute_batch("BEGIN").unwrap();
        for n in 0..3_000_usize {
            let gone = n % 10 < gone_in;
            let state = if gone { "done" } else { STATES[n % STATES.len()] };
            let mut body = serde_json::json!({ "id": format!("job_{n:05}"), "thread": format!("thr_{:03}", n * 7 % 60), "at": n, "state": state });
            if !gone {
                body["command"] = "make".into();
                body["output_tail"] = "x".repeat(400 + n % 900).into();
                if n % 9 == 0 {
                    body["sandbox_id"] = format!("sb-{n}").into();
                }
                if n % 4 == 0 {
                    body["notify_on_end"] = true.into();
                    body["notify_thread"] = format!("thr_{:03}", n % 60).into();
                }
            }
            conn.prepare_cached("INSERT INTO r_job (id, rev, created_rev, gone, body) VALUES (?1, ?2, ?2, ?3, ?4)")
                .unwrap()
                .execute(rusqlite::params![format!("job_{n:05}"), n as i64, gone, body.to_string()])
                .unwrap();
        }
        conn.execute_batch(JOB_COLUMNS).unwrap();
        conn.execute_batch("COMMIT").unwrap();
        conn
    }

    /// Runs `check` on a record with no jobs and on ones with jobs, few and
    /// nearly all of them let go of, each before statistics (as every live
    /// record is) and after `ANALYZE`.
    fn on_records_of_jobs(check: impl Fn(&Connection, &str)) {
        let empty = Connection::open_in_memory().unwrap();
        create(&empty).unwrap();
        for (what, conn) in [("no jobs", empty), ("no job gone", jobs_seeded(0)), ("some gone", jobs_seeded(3)), ("most gone", jobs_seeded(9))] {
            check(&conn, &format!("{what}, without statistics"));
            conn.execute_batch("ANALYZE").unwrap();
            check(&conn, &format!("{what}, analyzed"));
        }
    }

    /// What a statement does to the jobs' own table, in SQLite's bytecode:
    /// each opcode that opens it, or that moves or reads a cursor on it.
    /// `EXPLAIN QUERY PLAN` says `USING INDEX` of an index on an expression
    /// that holds all a read names, and still goes back to the row for the
    /// expression's value: only the bytecode shows that.
    fn touches_the_jobs(conn: &Connection, sql: &str) -> Vec<String> {
        let root: i64 = conn.query_row("SELECT rootpage FROM sqlite_master WHERE type = 'table' AND name = 'r_job'", [], |row| row.get(0)).unwrap();
        let mut stmt = conn.prepare(&format!("EXPLAIN {sql}")).unwrap();
        let nulls = vec![rusqlite::types::Null; stmt.parameter_count()];
        let ops: Vec<(String, i64, i64)> = stmt
            .query_map(rusqlite::params_from_iter(nulls), |row| Ok((row.get(1)?, row.get(2)?, row.get(3)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        let on_table: Vec<i64> = ops.iter().filter(|(op, _, page)| (op == "OpenRead" || op == "OpenWrite") && *page == root).map(|(_, cursor, _)| *cursor).collect();
        const MOVES: [&str; 13] = ["OpenRead", "OpenWrite", "Rewind", "Last", "Next", "Prev", "NotFound", "Found", "NotExists", "SeekGE", "SeekGT", "Column", "DeferredSeek"];
        ops.into_iter().filter(|(op, cursor, _)| MOVES.contains(&op.as_str()) && on_table.contains(cursor)).map(|(op, cursor, _)| format!("{op} {cursor}")).collect()
    }

    /// The jobs' keys and their threads (`SqliteStore::job_keys`,
    /// `SqliteStore::job_threads`) are read from `r_job_keys` alone, never a
    /// job's row, so no body: in the bytecode, not only in the plan; in id
    /// order with no sort; and one job's by its key. What they say is what
    /// the bodies do.
    #[test]
    fn the_jobs_keys_are_read_from_their_index_alone() {
        use crate::store::{job_keys_sql, JOB_THREADS};
        on_records_of_jobs(|conn, when| {
            for sql in [job_keys_sql(false, false), job_keys_sql(true, false), JOB_THREADS.to_owned()] {
                assert_eq!(plan(conn, &sql), "SCAN r_job USING COVERING INDEX r_job_keys", "{when}: {sql}");
                assert_eq!(touches_the_jobs(conn, &sql), Vec::<String>::new(), "{when}: {sql}");
            }
            for sql in [job_keys_sql(false, true), job_keys_sql(true, true)] {
                assert_eq!(plan(conn, &sql), "SEARCH r_job USING PRIMARY KEY (id=?)", "{when}: {sql}");
            }
            type Key = (String, i64, Option<String>);
            let read = |sql: &str, params: &[&str]| -> Vec<Key> {
                conn.prepare(sql).unwrap().query_map(rusqlite::params_from_iter(params), |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?))).unwrap().collect::<Result<_, _>>().unwrap()
            };
            let said = |cond: &str, params: &[&str]| read(&format!("SELECT id, rev, json_extract(body, '$.thread') FROM r_job NOT INDEXED WHERE gone = 0{cond} ORDER BY id"), params);
            assert_eq!(read(&job_keys_sql(false, false), &[]), said("", &[]), "{when}");
            for state in ["queued", "running", "done", "failed", "stopped", "no-such-state"] {
                assert_eq!(read(&job_keys_sql(true, false), &[state]), said(" AND json_extract(body, '$.state') = ?", &[state]), "{when}: {state}");
                assert_eq!(read(&job_keys_sql(true, true), &[state, "job_00013"]), said(" AND json_extract(body, '$.state') = ? AND id = ?", &[state, "job_00013"]), "{when}: {state}");
            }
        });
        // The premise: the bytecode does show a row read back for an
        // expression, the index on it or not.
        let conn = jobs_seeded(3);
        conn.execute_batch("CREATE INDEX on_expressions ON r_job(id, gone, rev, json_extract(body, '$.thread'))").unwrap();
        let old = "SELECT id, json_extract(body, '$.thread') FROM r_job INDEXED BY on_expressions WHERE gone = 0";
        assert!(!touches_the_jobs(&conn, old).is_empty(), "{old}: {}", plan(&conn, old));
    }

    /// `r_job_keys` changes the plan of no other read of the jobs, nor of
    /// the write that lets old ones go: each is planned as with the index
    /// dropped, whatever the jobs and with statistics or none, its
    /// parameters bound to nothing or to a value; and those with an index of
    /// their own still take it. (Partial on `gone = 0`, or led by `gone`, the
    /// index was taken for the reads of whole jobs, a seek for each.)
    #[test]
    fn the_jobs_keys_index_takes_no_other_read_of_the_jobs() {
        let list = |cond: &str| format!("SELECT body FROM r_job WHERE gone = 0 AND ({cond})");
        let page = crate::feed::changes_page_sql(RowKind::Job);
        let whole = "SEARCH r_job USING PRIMARY KEY (id=?)";
        let by_active = "SEARCH r_job USING INDEX r_job_j2 (<expr>=?)";
        // Each read, and a step its plan holds with statistics or none.
        let reads: Vec<(&str, String, Option<&str>)> = vec![
            ("feed::JOBS_PAST_HELD", crate::feed::JOBS_PAST_HELD.to_owned(), Some("SEARCH r_job USING INDEX r_job_j0 (<expr>=? AND <expr>>?)")),
            ("job::pushed_out", list(&crate::reduce::job::pushed_out()), None),
            ("job::KEPT_SANDBOX", list(crate::reduce::job::KEPT_SANDBOX), None),
            ("job::KEPT_FOR_SCREENS", list(crate::reduce::job::KEPT_FOR_SCREENS), None),
            ("run::OPEN_JOBS_OF_A_THREAD", list(crate::reduce::run::OPEN_JOBS_OF_A_THREAD), None),
            ("its count", format!("SELECT COUNT(*) FROM r_job WHERE gone = 0 AND ({})", crate::reduce::run::OPEN_JOBS_OF_A_THREAD), None),
            ("auto_settle::active_jobs_held_sql", crate::reduce::auto_settle::active_jobs_held_sql(), Some(by_active)),
            ("store::active_notify_jobs_sql", crate::store::active_notify_jobs_sql(), Some(by_active)),
            ("check_in::long_jobs_sql", list(&crate::check_in::long_jobs_sql()), Some(by_active)),
            ("store::local_active_jobs_sql", crate::store::local_active_jobs_sql(), Some(by_active)),
            ("check_in_ops::live_job_of_thread_sql", list(&crate::check_in_ops::live_job_of_thread_sql()), None),
            ("its count, as a check-in's hold", format!("SELECT COUNT(*) FROM r_job WHERE gone = 0 AND ({})", crate::check_in_ops::live_job_of_thread_sql()), None),
            ("SqliteStore::all", list("1"), Some("SCAN r_job")),
            ("every live job by id", "SELECT body FROM r_job WHERE gone = 0 ORDER BY id".to_owned(), Some("SCAN r_job")),
            (
                // As `feed::rows_belonging` writes it with `feed::condition`.
                "feed::rows_in",
                "SELECT body FROM r_job WHERE gone = 0 AND (id IN (SELECT id FROM (SELECT id, ROW_NUMBER() OVER (PARTITION BY json_extract(body, '$.thread') \
                 ORDER BY json_extract(body, '$.at') DESC, id DESC) AS rn FROM r_job WHERE gone = 0) WHERE rn <= ?1)) ORDER BY id"
                    .to_owned(),
                Some(whole),
            ),
            ("feed::changes_since", "SELECT id, rev, gone, body FROM r_job WHERE rev > ? ORDER BY rev, id".to_owned(), None),
            ("a page of changes: its end", page.revs, None),
            ("a page of changes: its rows", page.rows, None),
            ("a page of changes: any past it", page.past, None),
            ("job::RETIRED", crate::reduce::job::RETIRED.to_owned(), None),
            ("job::retire", crate::reduce::job::retire_sql(), None),
            ("RowSql::get", sql(RowKind::Job).get.clone(), Some(whole)),
            ("RowSql::rev", sql(RowKind::Job).rev.clone(), Some(whole)),
            ("RowSql::gone", sql(RowKind::Job).gone.clone(), Some(whole)),
        ];
        // Those SQLite weighs by what it holds of a value once it has
        // statistics: the index each takes without them.
        let own = [
            ("job::pushed_out", "SEARCH r_job USING INDEX r_job_j0 (<expr>=?)"),
            ("job::KEPT_SANDBOX", "SEARCH r_job USING INDEX r_job_j1 (<expr>=?)"),
            ("job::KEPT_FOR_SCREENS", "SEARCH r_job USING INDEX r_job_j1 (<expr>>?)"),
            ("run::OPEN_JOBS_OF_A_THREAD", "SEARCH r_job USING INDEX r_job_j0 (<expr>=?)"),
            ("its count", "SEARCH r_job USING INDEX r_job_j0 (<expr>=?)"),
            ("check_in_ops::live_job_of_thread_sql", by_active),
            ("its count, as a check-in's hold", by_active),
            ("feed::changes_since", "SEARCH r_job USING INDEX r_job_rev (rev>?)"),
        ];
        on_records_of_jobs(|conn, when| {
            let planned = |sql: &str| -> [Vec<String>; 2] {
                let params = conn.prepare(sql).unwrap().parameter_count();
                [steps(conn, sql), bound_steps(conn, sql, vec![rusqlite::types::Value::Text("thr_007".into()); params])]
            };
            let now: Vec<_> = reads.iter().map(|(_, sql, _)| planned(sql)).collect();
            conn.execute_batch("SAVEPOINT before; DROP INDEX r_job_keys;").unwrap();
            let before: Vec<_> = reads.iter().map(|(_, sql, _)| planned(sql)).collect();
            conn.execute_batch("ROLLBACK TO before; RELEASE before;").unwrap();
            for (((what, _, always), now), before) in reads.iter().zip(&now).zip(&before) {
                assert_eq!(now, before, "{when}: {what}");
                let without = own.iter().find(|(of, _)| of == what && when.contains("without")).map(|(_, step)| *step);
                for want in always.iter().chain(without.iter()) {
                    assert!(now.iter().all(|steps| steps.iter().any(|step| step == want)), "{when}: {what}: want {want}, read {now:?}");
                }
                assert!(!now.iter().flatten().any(|step| step.contains("r_job_keys")), "{when}: {what}: {now:?}");
            }
            // The job a new one pushes out, from the newest in the index's
            // own order.
            let pushed = plan(conn, &list(&crate::reduce::job::pushed_out()));
            assert!(pushed.contains("INDEX r_job_j0") && !pushed.contains("TEMP B-TREE"), "{when}: {pushed}");
        });
    }

    /// A start's cut of the links' keys kept in jobs reads what is new since
    /// the last one alone: the jobs down `r_job_rev` from a revision, their
    /// events by number from one, and where each ends, whatever the jobs and
    /// with statistics or none. Only with no mark does it read every job, in
    /// the table's own order.
    #[test]
    fn a_starts_cut_of_the_jobs_keys_reads_only_what_is_new() {
        use crate::reduce::upkeep::{job_events_that_may_hold_a_key_sql, jobs_that_may_hold_a_key_sql, NEWEST_EVENT_REV, NEWEST_EVENT_SEQ, NEWEST_JOB_REV};
        use rusqlite::types::Value;
        let events = "INSERT INTO events (seq, rev, at, actor, kind, row_kind, row_id, detail) \
             WITH RECURSIVE n(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM n WHERE n < 4000) \
             SELECT n, n, n, '{}', CASE n % 4 WHEN 0 THEN 'job.asked' WHEN 1 THEN 'job.ended' ELSE 'thread.renamed' END, \
             CASE WHEN n % 4 < 2 THEN 'job' ELSE 'thread' END, 'row_' || (n / 4), json_object('command', 'make') FROM n";
        on_records_of_jobs(|conn, when| {
            conn.execute_batch("SAVEPOINT events").unwrap();
            conn.execute_batch(events).unwrap();
            if when.contains("analyzed") {
                conn.execute_batch("ANALYZE").unwrap();
            }
            let jobs = jobs_that_may_hold_a_key_sql(true);
            let told = job_events_that_may_hold_a_key_sql(true);
            // Bound to nothing, and as a start binds them: near the end.
            for at in [Value::Null, Value::Integer(2_990)] {
                assert_eq!(bound_steps(conn, &jobs, vec![at]), ["SEARCH r_job USING INDEX r_job_rev (rev>?)"], "{when}");
            }
            for at in [Value::Null, Value::Integer(3_990)] {
                let params = vec![Value::Text("job".into()), Value::Text("job.asked".into()), Value::Text("job.ended".into()), at];
                assert_eq!(bound_steps(conn, &told, params), ["SEARCH events USING INTEGER PRIMARY KEY (rowid>?)"], "{when}");
            }
            assert_eq!(plan(conn, NEWEST_JOB_REV), "SEARCH r_job USING COVERING INDEX r_job_rev", "{when}");
            assert_eq!(plan(conn, NEWEST_EVENT_REV), "SEARCH events USING COVERING INDEX events_rev", "{when}");
            assert_eq!(plan(conn, NEWEST_EVENT_SEQ), "SEARCH events", "{when}");
            assert_eq!(plan(conn, &jobs_that_may_hold_a_key_sql(false)), "SCAN r_job", "{when}");
            assert!(!plan(conn, &job_events_that_may_hold_a_key_sql(false)).contains("rowid>"), "{when}");
            conn.execute_batch("ROLLBACK TO events; RELEASE events").unwrap();
        });
    }

    /// A record whose `r_job_keys` is not there, or is on other columns, has
    /// drifted.
    #[test]
    fn a_jobs_keys_index_missing_or_on_other_columns_is_drift() {
        let conn = Connection::open_in_memory().unwrap();
        create(&conn).unwrap();
        verify(&conn).unwrap();
        for other in ["", "CREATE INDEX r_job_keys ON r_job(id, gone, rev, thread);", "CREATE INDEX r_job_keys ON r_job(gone, id, rev, thread, state);"] {
            conn.execute_batch(&format!("DROP INDEX r_job_keys; {other}")).unwrap();
            let drift = verify(&conn).expect_err("drifted");
            assert!(drift.to_string().contains("r_job_keys"), "{other}: {drift}");
            conn.execute_batch(&format!("DROP INDEX IF EXISTS r_job_keys; {JOB_KEYS}")).unwrap();
            verify(&conn).unwrap();
        }
    }
}
