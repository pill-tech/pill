//! The thread work registry: what a thread says it is doing, every revision
//! of that, and where it sits among the threads that started it.
//!
//! A registration is kept beside the rows, in tables of its own
//! (`schema::REGISTRY`), never synced to clients: it is for agents. It is
//! written by `thread.register` (or the registration fields of
//! `thread.create`), and by the record itself, as the hub's, for a thread
//! that has none: from its first message before its first turn (a Home
//! thread only from the member's own), or for a project's thread as its
//! first turn starts ([`sync`]). Until someone registers it explicitly,
//! such a registration takes the thread's new name in place. It is kept in
//! step with the thread's row after every command
//! and tick ([`sync`]): its state, when it finished, its project and
//! compartment, its role and lineage. Lineage is the record's own, worked
//! out from the threads' rows ([`lineage_of`]).
//!
//! The hourly check-in is the record's too ([`nudge_running`]): on its tick
//! a running turn whose registration is an hour old is steered a short
//! reminder, at most once an hour and at most one unanswered per turn. A
//! thread between turns is never woken for it; the hub puts the reminder
//! before the message of its next turn and stamps it
//! (`hub.registry_nudged`). A discussion is never reminded, and a quiet
//! thread only once it is at work again ([`discussion`], [`busy`]).

use pill_proto::command::*;
use pill_proto::*;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::json;

use crate::ctx::{self, invalid, no, not_allowed, Ctx, R};

/// A running turn that started less than this ago is not steered: the
/// reminder went before its message when it started.
pub(crate) const STEER_GRACE_MS: Millis = 30_000;

// ------------------------------------------------------------- reading

/// A thread's row, removed or not: lineage stays whole when a thread in
/// the middle of it is removed.
pub(crate) fn any_thread(conn: &Connection, id: &str) -> R<Option<Thread>> {
    let body: Option<String> = conn
        .prepare_cached("SELECT body FROM r_thread WHERE id = ?")?
        .query_row([id], |row| row.get(0))
        .optional()?;
    Ok(match body {
        Some(body) => Some(serde_json::from_str(&body)?),
        None => None,
    })
}

/// A thread's row as it was kept, where it was removed after `since`; none
/// for one still there, removed by then, or never there. A row removed is
/// marked at the revision that removed it (`Ctx::remove`).
pub(crate) fn removed_since(conn: &Connection, id: &str, since: Revision) -> R<Option<Thread>> {
    let body: Option<String> = conn
        .prepare_cached("SELECT body FROM r_thread WHERE id = ? AND gone = 1 AND rev > ?")?
        .query_row(params![id, since.0 as i64], |row| row.get(0))
        .optional()?;
    Ok(match body {
        Some(body) => Some(serde_json::from_str(&body)?),
        None => None,
    })
}

/// Whether an item there now is owed by a thread removed after `since`
/// ([`removed_since`]), by the two rows' columns alone: neither is read.
pub(crate) fn owner_removed_since(conn: &Connection, item: &str, since: Revision) -> R<bool> {
    Ok(conn
        .prepare_cached("SELECT EXISTS (SELECT 1 FROM r_item i CROSS JOIN r_thread t ON t.id = i.thread WHERE i.id = ? AND i.gone = 0 AND t.gone = 1 AND t.rev > ?)")?
        .query_row(params![item, since.0 as i64], |row| row.get(0))?)
}

/// Whether a thread was removed before event `seq` was written: by an earlier
/// change, never by the one that wrote it. One still there, or that the
/// record never had, was not.
pub(crate) fn removed_before_event(conn: &Connection, id: &str, seq: u64) -> R<bool> {
    Ok(conn
        .prepare_cached("SELECT EXISTS (SELECT 1 FROM r_thread t JOIN events e ON e.seq = ? WHERE t.id = ? AND t.gone = 1 AND t.rev < e.rev)")?
        .query_row(params![seq as i64, id], |row| row.get(0))?)
}

fn origin_kind(origin: &ThreadOrigin) -> &'static str {
    match origin {
        ThreadOrigin::Member { .. } => "member",
        ThreadOrigin::Hub { .. } => "hub",
        ThreadOrigin::Channel { .. } => "channel",
        ThreadOrigin::Routine { .. } => "routine",
        ThreadOrigin::Thread { .. } => "thread",
        ThreadOrigin::Import { .. } => "import",
        ThreadOrigin::Page { .. } => "page",
    }
}

/// The thread that started this one, as lineage counts it: its parent
/// (a helper's or a handoff's), else the thread of its own project, or
/// outside projects with it, that it was started from. A discussion
/// started from another project's thread is a root of its own.
#[allow(clippy::type_complexity)]
fn starter_of(
    row: &Thread,
    look: &mut dyn FnMut(&ThreadId) -> R<Option<Thread>>,
) -> R<Option<(ThreadId, Option<ParentAs>, Option<Thread>)>> {
    if let Some(parent) = &row.parent {
        let up = look(&parent.thread)?;
        return Ok(Some((parent.thread.clone(), Some(parent.parent_as), up)));
    }
    if let ThreadOrigin::Thread { thread } = &row.origin {
        if let Some(up) = look(thread)? {
            if up.project == row.project {
                return Ok(Some((thread.clone(), None, Some(up))));
            }
        }
    }
    Ok(None)
}

/// A thread's lineage, walked up through at most `MAX_LINEAGE_DEPTH`
/// starters and never round a cycle.
pub(crate) fn lineage_with(
    row: &Thread,
    note: Option<String>,
    look: &mut dyn FnMut(&ThreadId) -> R<Option<Thread>>,
) -> R<ThreadLineage> {
    let mut chain: Vec<ThreadId> = Vec::new();
    let mut first: Option<(ThreadId, Option<ParentAs>)> = None;
    let mut at = Some(row.clone());
    while let Some(here) = at.take() {
        if chain.len() >= MAX_LINEAGE_DEPTH {
            break;
        }
        let Some((up, parent_as, up_row)) = starter_of(&here, look)? else {
            break;
        };
        if up == row.id || chain.contains(&up) {
            break;
        }
        if first.is_none() {
            first = Some((up.clone(), parent_as));
        }
        chain.push(up);
        at = up_row;
    }
    chain.reverse();
    let (parent, parent_as) = match first {
        Some((parent, parent_as)) => (Some(parent), parent_as),
        None => (None, None),
    };
    Ok(ThreadLineage {
        root: chain.first().cloned().unwrap_or_else(|| row.id.clone()),
        parent,
        parent_as,
        depth: chain.len() as u16,
        ancestors: chain,
        origin_kind: origin_kind(&row.origin).to_owned(),
        role: row.role.clone(),
        outcomes: row.outcomes.clone(),
        note,
    })
}

pub(crate) fn lineage_of(conn: &Connection, row: &Thread, note: Option<String>) -> R<ThreadLineage> {
    lineage_with(row, note, &mut |id| any_thread(conn, id.as_str()))
}

fn paths_of(json: &str) -> Vec<String> {
    serde_json::from_str(json).unwrap_or_default()
}

fn parse_id<T: std::str::FromStr>(text: &str) -> R<T> {
    text.parse()
        .map_err(|_| ctx::Stop::No(Rejected::Failed { error: format!("the registry holds a bad id: {text}") }))
}

/// A thread's registration, if it has one.
pub(crate) fn load(conn: &Connection, thread: &str) -> R<Option<ThreadRegistration>> {
    let found = conn
        .prepare_cached(
            "SELECT thread_id, project_id, compartment_id, state, current_title, current_desc, \
             focus_paths_json, lineage_json, registered_at, updated_at, verified_at, finished_at, \
             last_nudged_at, revision_count FROM thread_registry WHERE thread_id = ?",
        )?
        .query_row([thread], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, Option<String>>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, String>(6)?,
                row.get::<_, String>(7)?,
                row.get::<_, i64>(8)?,
                row.get::<_, i64>(9)?,
                row.get::<_, i64>(10)?,
                row.get::<_, Option<i64>>(11)?,
                row.get::<_, Option<i64>>(12)?,
                row.get::<_, i64>(13)?,
            ))
        })
        .optional()?;
    let Some((id, project, compartment, state, title, desc, paths, lineage, registered, updated, verified, finished, nudged, count)) = found
    else {
        return Ok(None);
    };
    Ok(Some(ThreadRegistration {
        thread: parse_id(&id)?,
        project: project.as_deref().map(parse_id).transpose()?,
        compartment: compartment.as_deref().map(parse_id).transpose()?,
        state,
        current_title: title,
        current_desc: desc,
        focus_paths: paths_of(&paths),
        lineage: serde_json::from_str(&lineage)?,
        registered_at: registered,
        updated_at: updated,
        verified_at: verified,
        finished_at: finished,
        last_nudged_at: nudged,
        revision_count: count as u32,
    }))
}

/// A thread's revisions, oldest first: every one, or those before `below`
/// only, the newest `limit` of them.
pub(crate) fn revisions(conn: &Connection, thread: &str, below: Option<u32>, limit: u32) -> R<Vec<ThreadRegRevision>> {
    let mut stmt = conn.prepare_cached(
        "SELECT seq, at, title, short_desc, focus_paths_json, by_json, reason FROM thread_registry_history \
         WHERE thread_id = ?1 AND seq < ?2 ORDER BY seq DESC LIMIT ?3",
    )?;
    let below = below.map(i64::from).unwrap_or(i64::MAX);
    let mut rows = stmt.query(params![thread, below, limit as i64])?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        let by: String = row.get(5)?;
        let reason: String = row.get(6)?;
        out.push(ThreadRegRevision {
            seq: row.get::<_, i64>(0)? as u32,
            at: row.get(1)?,
            title: row.get(2)?,
            short_desc: row.get(3)?,
            focus_paths: paths_of(&row.get::<_, String>(4)?),
            by: serde_json::from_str(&by)?,
            reason: RegReason::parse(&reason).unwrap_or(RegReason::Update),
        });
    }
    out.reverse();
    Ok(out)
}

/// [`member_first_revisions_since`]'s read: planned on
/// `idx_treg_hist_project_at` (`project_id`, `at` descending), whose
/// entries carry the primary key (`thread_id`, `seq`) too, each row's
/// registration joined on its primary key for where its thread came from.
const MEMBER_FIRST_REVISIONS_SINCE: &str = "SELECT h.thread_id, h.seq, h.at, h.title, h.short_desc, h.focus_paths_json, h.by_json, h.reason \
     FROM thread_registry_history h JOIN thread_registry r ON r.thread_id = h.thread_id \
     WHERE h.project_id = ?1 AND h.at >= ?2 AND h.seq = 1 AND h.reason = ?3 AND h.by_json = ?4 \
     AND h.thread_id > ?5 AND h.thread_id != ?6 AND (h.at < ?7 OR (h.at = ?7 AND h.thread_id < ?8)) \
     AND json_extract(r.lineage_json, '$.origin_kind') = 'member' \
     ORDER BY h.at DESC, h.thread_id DESC LIMIT ?9";

/// The first revisions of a project's registrations the record wrote from
/// a thread's first message (`seq = 1`, `initial`, by the hub), of threads
/// the member opened (their lineage's `origin_kind` is `member`: never a
/// worker the hub started, nor a thread an agent opened, whose first
/// messages the record registers alike), written at `since` or later, of
/// threads made after `made_after` (ids sort by when a thread was made),
/// never `exclude`'s: the newest first (`at`, then the thread's id,
/// descending), past `before` (the last one a page before ended on), at
/// most `limit`. One range read of the history's
/// `idx_treg_hist_project_at`, each row's registration read on its primary
/// key; never a thread's row nor a revision after its first.
pub(crate) fn member_first_revisions_since(
    conn: &Connection,
    project: &ProjectId,
    since: Millis,
    made_after: &ThreadId,
    exclude: &ThreadId,
    before: Option<(Millis, &ThreadId)>,
    limit: u32,
) -> R<Vec<(ThreadId, ThreadRegRevision)>> {
    let mut stmt = conn.prepare_cached(MEMBER_FIRST_REVISIONS_SINCE)?;
    let hub = serde_json::to_string(&Actor::Hub)?;
    // No page before: every row is below a time past any written.
    let (below_at, below_id) = before.map_or((Millis::MAX, ""), |(at, id)| (at, id.as_str()));
    let mut rows = stmt.query(params![
        project.as_str(),
        since,
        RegReason::Initial.as_str(),
        hub,
        made_after.as_str(),
        exclude.as_str(),
        below_at,
        below_id,
        i64::from(limit),
    ])?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        let by: String = row.get(6)?;
        let reason: String = row.get(7)?;
        out.push((
            parse_id(&row.get::<_, String>(0)?)?,
            ThreadRegRevision {
                seq: row.get::<_, i64>(1)? as u32,
                at: row.get(2)?,
                title: row.get(3)?,
                short_desc: row.get(4)?,
                focus_paths: paths_of(&row.get::<_, String>(5)?),
                by: serde_json::from_str(&by)?,
                reason: RegReason::parse(&reason).unwrap_or(RegReason::Update),
            },
        ));
    }
    Ok(out)
}

/// The reason of a registration's latest revision, if it has one: one
/// reverse seek on the primary key `(thread_id, seq)`.
pub(crate) fn latest_reason(conn: &Connection, thread: &str) -> R<Option<RegReason>> {
    let found: Option<String> = conn
        .prepare_cached("SELECT reason FROM thread_registry_history WHERE thread_id = ?1 ORDER BY seq DESC LIMIT 1")?
        .query_row([thread], |row| row.get(0))
        .optional()?;
    Ok(found.map(|reason| RegReason::parse(&reason).unwrap_or(RegReason::Update)))
}

/// That revision `h` is not the hub's (`?2` is its `by_json`) and wrote the
/// description it has: no revision before it, or one with other words.
macro_rules! wrote_desc {
    () => {
        "h.by_json != ?2 AND NOT EXISTS(SELECT 1 FROM thread_registry_history p \
         WHERE p.thread_id = h.thread_id AND p.seq = h.seq - 1 AND p.short_desc = h.short_desc)"
    };
}

/// Whether anyone but the hub wrote one of a registration's revisions (a
/// thread or the member): a scan of the thread's own primary-key range
/// that stops at the first such row, reading no revision whole. A history
/// the hub alone wrote is scanned to its end.
pub(crate) fn has_non_hub_revision(conn: &Connection, thread: &str) -> R<bool> {
    let hub = serde_json::to_string(&Actor::Hub)?;
    Ok(conn
        .prepare_cached("SELECT EXISTS(SELECT 1 FROM thread_registry_history WHERE thread_id = ?1 AND by_json != ?2)")?
        .query_row(params![thread, hub], |row| row.get::<_, bool>(0))?)
}

/// Whether anyone but the hub wrote a registration's description: a
/// revision of theirs (a thread's or the member's) that is the first, or
/// says other words than the one before it. One that kept them
/// ([`register`], `short_desc` left out) leaves them whose they were. Read
/// as [`has_non_hub_revision`] is, each revision's one before it sought on
/// the primary key.
pub(crate) fn has_non_hub_desc(conn: &Connection, thread: &str) -> R<bool> {
    let hub = serde_json::to_string(&Actor::Hub)?;
    Ok(conn
        .prepare_cached(concat!("SELECT EXISTS(SELECT 1 FROM thread_registry_history h WHERE h.thread_id = ?1 AND ", wrote_desc!(), ")"))?
        .query_row(params![thread, hub], |row| row.get::<_, bool>(0))?)
}

/// Whether anyone but the hub (a thread or the member) gave a registration
/// a title of its own: a revision of theirs whose title is not the one
/// before it, or the first of all. One left out, or said again as it
/// stood, carries the title before it on, whoever gave that one: from the
/// thread's first words or the hub's name for it, nobody chose it, however
/// many such revisions follow and whatever the thread is named since. On
/// the thread's own primary-key range.
pub(crate) fn has_non_hub_registration_title(conn: &Connection, thread: &str) -> R<bool> {
    let hub = serde_json::to_string(&Actor::Hub)?;
    Ok(conn
        .prepare_cached(
            "SELECT EXISTS(\
             SELECT 1 FROM thread_registry_history h \
             WHERE h.thread_id = ?1 AND h.by_json != ?2 \
             AND h.title IS NOT (\
               SELECT p.title FROM thread_registry_history p \
               WHERE p.thread_id = ?1 AND p.seq < h.seq \
               ORDER BY p.seq DESC LIMIT 1\
             ))",
        )?
        .query_row(params![thread, hub], |row| row.get::<_, bool>(0))?)
}

/// The states a project's open thread is in: every one but parked and
/// archived ([`is_open_state`]). `OPEN_THREADS_WITH_REGISTRATIONS` names
/// these alone, by their text.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) const OPEN_THREAD_STATES: [ThreadState; 4] = [ThreadState::Running, ThreadState::Queued, ThreadState::Warm, ThreadState::Asleep];

/// Whether a thread in `state` is open (neither parked nor archived): a
/// match with no wildcard, so a state added later must be placed here
/// before the record builds, and the read's `IN` list is checked against
/// it.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) const fn is_open_state(state: ThreadState) -> bool {
    match state {
        ThreadState::Running | ThreadState::Queued | ThreadState::Warm | ThreadState::Asleep => true,
        ThreadState::Parked | ThreadState::Archived => false,
    }
}

/// What one read of a thread with its registration takes: its row, what
/// its registration says it works on (never its lineage), the reason of
/// its latest revision, whether anyone but the hub wrote one and whether
/// they wrote its description ([`has_non_hub_desc`]), each read
/// on the history's primary key, and only for a thread registered.
/// `?2` is the hub's `by_json`.
macro_rules! open_thread_select {
    () => {
        concat!("SELECT t.body, g.thread_id, g.current_title, g.current_desc, g.focus_paths_json, \
         CASE WHEN g.thread_id IS NOT NULL THEN \
           (SELECT h.reason FROM thread_registry_history h WHERE h.thread_id = g.thread_id ORDER BY h.seq DESC LIMIT 1) \
         END, \
         CASE WHEN g.thread_id IS NOT NULL THEN \
           EXISTS(SELECT 1 FROM thread_registry_history h WHERE h.thread_id = g.thread_id AND h.by_json != ?2) \
         ELSE 0 END, \
         CASE WHEN g.thread_id IS NOT NULL THEN \
           EXISTS(SELECT 1 FROM thread_registry_history h WHERE h.thread_id = g.thread_id AND ", wrote_desc!(), ") \
         ELSE 0 END \
         FROM r_thread t LEFT JOIN thread_registry g ON g.thread_id = t.id ")
    };
}

/// A project's open threads (`?1`), each with its registration in brief:
/// one read through `r_thread`'s index on `(project, state)`, the
/// registration and its history on their primary keys (`stale_work`'s
/// view of a project, never one read per thread).
pub(crate) const OPEN_THREADS_WITH_REGISTRATIONS: &str =
    concat!(open_thread_select!(), "WHERE t.gone = 0 AND t.project = ?1 AND t.state IN ('running', 'queued', 'warm', 'asleep')");

/// One thread (`?1`), open or not, with its registration in brief, as
/// [`OPEN_THREADS_WITH_REGISTRATIONS`] reads each: on primary keys alone.
pub(crate) const THREAD_WITH_REGISTRATION: &str = concat!(open_thread_select!(), "WHERE t.gone = 0 AND t.id = ?1");

type OpenThreadColumns = (String, Option<String>, Option<String>, Option<String>, Option<String>, Option<String>, bool, bool);

fn open_thread_columns(row: &rusqlite::Row<'_>) -> rusqlite::Result<OpenThreadColumns> {
    Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?, row.get(5)?, row.get(6)?, row.get(7)?))
}

fn open_thread_of(columns: OpenThreadColumns) -> R<crate::store::OpenThread> {
    let (body, registered, title, desc, paths, reason, non_hub, non_hub_desc) = columns;
    let thread: Thread = serde_json::from_str(&body)?;
    let (registration, summary) = match registered {
        Some(_) => (
            Some(crate::store::RegisteredWork {
                current_title: title.unwrap_or_default(),
                current_desc: desc.unwrap_or_default(),
                focus_paths: paths.as_deref().map(paths_of).unwrap_or_default(),
            }),
            crate::registry::RegistrationSummary {
                has_non_hub_revision: non_hub,
                has_non_hub_desc: non_hub_desc,
                latest_reason: reason.map(|reason| RegReason::parse(&reason).unwrap_or(RegReason::Update)),
            },
        ),
        None => (None, crate::registry::RegistrationSummary::default()),
    };
    Ok(crate::store::OpenThread { thread, registration, summary })
}

/// The open threads of `project` ([`OPEN_THREADS_WITH_REGISTRATIONS`]),
/// in the order of their ids.
pub(crate) fn open_threads_with_registrations(conn: &Connection, project: &ProjectId) -> R<Vec<crate::store::OpenThread>> {
    let hub = serde_json::to_string(&Actor::Hub)?;
    let mut stmt = conn.prepare_cached(OPEN_THREADS_WITH_REGISTRATIONS)?;
    let rows = stmt.query_map(params![project.as_str(), hub], open_thread_columns)?.collect::<Result<Vec<_>, _>>()?;
    let mut out = rows.into_iter().map(open_thread_of).collect::<R<Vec<_>>>()?;
    out.sort_by(|a, b| a.thread.id.as_str().cmp(b.thread.id.as_str()));
    Ok(out)
}

/// One thread with its registration in brief ([`THREAD_WITH_REGISTRATION`]),
/// whatever its state; none for a thread the record does not hold.
pub(crate) fn thread_with_registration(conn: &Connection, thread: &ThreadId) -> R<Option<crate::store::OpenThread>> {
    let hub = serde_json::to_string(&Actor::Hub)?;
    let found = conn.prepare_cached(THREAD_WITH_REGISTRATION)?.query_row(params![thread.as_str(), hub], open_thread_columns).optional()?;
    found.map(open_thread_of).transpose()
}

/// When a thread was last reminded of its registration.
pub(crate) fn last_nudged(conn: &Connection, thread: &str) -> R<Option<Millis>> {
    Ok(conn
        .prepare_cached("SELECT at FROM thread_registry_nudge WHERE thread_id = ?")?
        .query_row([thread], |row| row.get(0))
        .optional()?)
}

/// When a thread was made, from its history; none once that is pruned.
pub(crate) fn created_at(conn: &Connection, thread: &str) -> R<Option<Millis>> {
    Ok(conn
        .prepare_cached(
            "SELECT MIN(at) FROM events WHERE row_kind = 'thread' AND row_id = ? AND kind = 'thread.created'",
        )?
        .query_row([thread], |row| row.get::<_, Option<i64>>(0))?)
}

/// When a thread was last known to be registered as it is: its
/// registration's last confirmation, else when it was made.
pub(crate) fn last_fresh(conn: &Connection, thread: &str, reg: Option<&ThreadRegistration>) -> R<Millis> {
    Ok(match reg {
        Some(reg) => reg.last_fresh_at(),
        None => created_at(conn, thread)?.unwrap_or(0),
    })
}

fn compartment_of(conn: &Connection, project: Option<&ProjectId>) -> R<Option<CompartmentId>> {
    Ok(match project {
        Some(project) => ctx::get::<Project>(conn, project.as_str())?.and_then(|p| p.compartment),
        None => None,
    })
}

/// When a thread in this state finished: archived (or removed) is
/// finished, anything else is not.
fn finished(state: &str) -> bool {
    matches!(state, "archived" | "removed")
}

// ------------------------------------------------------------- writing

/// Whether the caller may register this thread: itself, one it started at
/// any depth, any thread of its project when it is the project's Hive; the
/// member or the hub any.
///
/// A thread the caller may not see (one kept in a sealed compartment it is
/// outside, or one of the assistant's conversations held from it) is
/// refused exactly as an id that names no thread, before anything else of
/// the call is looked at: `NotAllowed` there would tell it is there.
fn may_register(ctx: &Ctx, row: &Thread) -> R<()> {
    match &ctx.actor {
        Actor::Thread { thread } if !visible_to_thread(ctx, thread, row)? => {
            no(Rejected::not_found(RowRef::new(RowKind::Thread, row.id.as_str())))
        }
        Actor::Thread { .. } if !answers_for(ctx, row)? => not_allowed(
            "a thread registers itself or a thread it started; its project's Hive any thread of the project",
        ),
        Actor::Member { .. } | Actor::Hub | Actor::Thread { .. } => Ok(()),
        _ => not_allowed("a thread, the threads that started it, its project's Hive or the member registers a thread"),
    }
}

/// Whether a thread may see that one at all: itself always; else both
/// reach where the other may be seen (`sees_thread`) and the assistant
/// holds none of it from the caller. A caller that is not there cannot
/// reach this through `Store::apply`: `setting::guard` refuses a removed
/// caller first, as itself not there. The `None` branch is kept as a
/// fallback that reads it as work outside projects, so it sees nothing
/// sealed and none of the assistant's; that fails closed for visibility
/// only (`answers_for` still walks its lineage through removed rows).
fn visible_to_thread(ctx: &Ctx, caller: &ThreadId, row: &Thread) -> R<bool> {
    if *caller == row.id {
        return Ok(true);
    }
    let mine = match ctx.get::<Thread>(caller.as_str())? {
        Some(me) => super::reach::reaching(ctx, &me)?,
        None => super::reach::of_work(ctx, None)?,
    };
    let theirs = super::reach::reaching(ctx, row)?;
    if !sees_thread(&mine, &theirs) {
        return Ok(false);
    }
    Ok(!super::assistant::holds_from(ctx.conn, caller, row)?)
}

/// Whether the caller answers for this thread: the member or the hub, or
/// a thread that does ([`thread_answers_for`]). Nothing else (a routine,
/// an import) does.
pub(crate) fn answers_for(ctx: &Ctx, row: &Thread) -> R<bool> {
    match &ctx.actor {
        Actor::Member { .. } | Actor::Hub => Ok(true),
        Actor::Thread { thread } => thread_answers_for(ctx.conn, thread, row),
        _ => Ok(false),
    }
}

/// Whether this thread answers for that one: it is that thread, one that
/// started it at any depth, or its project's Hive that writes. A Hive whose
/// role only reads (`ask::reads_only`, seated by the hub as a worker)
/// answers only for its own line, as a worker does: what this lets a thread
/// do for another (stop, settle, hand off, compact, steer, move, register,
/// run jobs, raise or withdraw its asks) is a write. A thread that is not
/// there answers for none.
pub(crate) fn thread_answers_for(conn: &Connection, sender: &ThreadId, row: &Thread) -> R<bool> {
    if *sender == row.id {
        return Ok(true);
    }
    if lineage_of(conn, row, None)?.ancestors.contains(sender) {
        return Ok(true);
    }
    if super::ask::reads_only_in(conn, sender)? {
        return Ok(false);
    }
    let Some(me) = ctx::get::<Thread>(conn, sender.as_str())? else { return Ok(false) };
    if let (Some(project), true) = (&row.project, me.project == row.project) {
        let project: Option<Project> = ctx::get(conn, project.as_str())?;
        let role: Option<Role> = match &me.role {
            Some(role) => ctx::get(conn, role.as_str())?,
            None => None,
        };
        if project.is_some_and(|p| crate::derive::is_hive(&p, &me, role.as_ref())) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Writes a registration: a new revision when the title, description or
/// paths changed, when a thread first says it finished (`reason: finish`
/// over a latest revision that does not), when one that said it finished
/// registers again as under way, giving its `focus_paths` (any reason but
/// `finish` or the hourly re-confirmation, `hourly_refresh`), or when a thread or the member
/// claims one the record wrote ([`record_written`]); else a confirmation. Syncs the thread's title unless the
/// member named it. Returns the revision it stands at and whether it is new.
fn write(ctx: &mut Ctx, row: &mut Thread, fields: RegFields, reason: Option<RegReason>) -> R<(u32, bool)> {
    let by = ctx.actor.clone();
    write_with(ctx, row, fields, reason, &by, true, true, true, false)
}

/// Marks the event of a registration the record wrote from words typed in
/// its thread ([`typed_in`]), never the hub's: what tells the two apart on
/// every later open ([`unquote_told`]), so `retention` never compacts one.
/// It speaks for the words beside it in that event alone. An older build
/// writes none, and may let go of one: those words are then weighed as they
/// were before it ([`from_typed_words`]).
pub(crate) const TYPED: &str = "typed";

/// [`write`], its revision kept as `by`'s, syncing the thread's title only
/// when `sync_title`: a thread the record registers itself keeps its title
/// and who named it, so the small model still names a thread named from
/// its words. `titled`: the caller gave the title itself, rather than
/// leaving the one registered; then it is the thread's own even where it
/// reads as the hub's did. `paths_given`: so too its `focus_paths`, which
/// alone reopens one that said it finished. `typed`: its event is marked [`TYPED`], for words
/// of a message [`typed_in`] the thread alone.
#[allow(clippy::too_many_arguments)]
fn write_with(
    ctx: &mut Ctx,
    row: &mut Thread,
    fields: RegFields,
    reason: Option<RegReason>,
    by: &Actor,
    sync_title: bool,
    titled: bool,
    paths_given: bool,
    typed: bool,
) -> R<(u32, bool)> {
    let id = row.id.to_string();
    let before = load(ctx.conn, &id)?;
    let note = fields.note.clone().or_else(|| before.as_ref().and_then(|b| b.lineage.note.clone()));
    let lineage = lineage_of(ctx.conn, row, note)?;
    let lineage_json = serde_json::to_string(&lineage)?;
    let compartment = compartment_of(ctx.conn, row.project.as_ref())?;
    let project = row.project.as_ref().map(ToString::to_string);
    let state = row.state.as_str();
    let paths_json = serde_json::to_string(&fields.focus_paths)?;
    // Registered explicitly over what the record wrote from a first
    // message: a revision of the caller's own, even with the same fields,
    // so the registration is theirs from now on and nothing renames it.
    let claimed = by != &Actor::Hub && record_written(ctx.conn, row, before.as_ref())?;
    // Saying it finished is a revision of its own, even with the same
    // fields, so the registration's latest reason says so (the stale-work
    // guard reads it); said again, it is only a confirmation.
    let finished_last = before.is_some() && latest_reason(ctx.conn, &id)? == Some(RegReason::Finish);
    let finishing = reason == Some(RegReason::Finish) && before.is_some() && !finished_last;
    // Registered again as under way after saying it finished, giving its
    // focus paths: a revision of its own, even with the same fields, so its
    // latest reason no longer says finished and those paths hold work back
    // again (`hub::Busy::of` passes over a finished thread's). Left out,
    // the same title and description are only a confirmation, whatever
    // reason is named: it claims no path, and stays finished. The hourly
    // re-confirmation (`reminder` asks for the same fields, `reason:
    // hourly_refresh`) never reopens one, as a finished thread woken again
    // answers it too; with fields changed it is a revision as any is. Nor
    // does the hub's summary refresh: `register` keeps its `finish`.
    let reopening = finished_last && paths_given && !matches!(reason, Some(RegReason::Finish | RegReason::HourlyRefresh));
    let same = !claimed
        && !finishing
        && !reopening
        && before.as_ref().is_some_and(|b| {
            b.current_title == fields.title && b.current_desc == fields.short_desc && b.focus_paths == fields.focus_paths
        });
    let now = ctx.now;
    let seq = match &before {
        Some(before) if same => {
            ctx.conn
                .prepare_cached(
                    "UPDATE thread_registry SET verified_at = ?2, lineage_json = ?3, root_thread = ?4, \
                     parent_thread = ?5, depth = ?6, role_id = ?7, project_id = ?8, compartment_id = ?9, state = ?10 \
                     WHERE thread_id = ?1",
                )?
                .execute(params![
                    id,
                    now,
                    lineage_json,
                    lineage.root.as_str(),
                    lineage.parent.as_ref().map(|p| p.to_string()),
                    lineage.depth as i64,
                    lineage.role.as_ref().map(|r| r.to_string()),
                    project,
                    compartment.as_ref().map(|c| c.to_string()),
                    state,
                ])?;
            before.revision_count
        }
        _ => {
            let seq = before.as_ref().map_or(1, |b| b.revision_count + 1);
            let reason = reason.unwrap_or(if seq == 1 { RegReason::Initial } else { RegReason::Update });
            ctx.conn
                .prepare_cached(
                    "INSERT INTO thread_registry_fts (thread_id, project_id, seq, title, short_desc, focus_paths) \
                     VALUES (?, ?, ?, ?, ?, ?)",
                )?
                .execute(params![id, project, seq as i64, fields.title, fields.short_desc, fields.focus_paths.join(" ")])?;
            let fts_rowid = ctx.conn.last_insert_rowid();
            ctx.conn
                .prepare_cached(
                    "INSERT INTO thread_registry_history (thread_id, seq, project_id, at, title, short_desc, \
                     focus_paths_json, by_json, reason, fts_rowid) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                )?
                .execute(params![
                    id,
                    seq as i64,
                    project,
                    now,
                    fields.title,
                    fields.short_desc,
                    paths_json,
                    serde_json::to_string(by)?,
                    reason.as_str(),
                    fts_rowid,
                ])?;
            let finished_at = match &before {
                Some(before) => before.finished_at,
                None => finished(state).then_some(now),
            };
            ctx.conn
                .prepare_cached(
                    "INSERT INTO thread_registry (thread_id, project_id, compartment_id, root_thread, parent_thread, \
                     depth, role_id, state, current_title, current_desc, focus_paths_json, lineage_json, \
                     registered_at, updated_at, verified_at, finished_at, last_nudged_at, revision_count) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?14, ?15, ?16, ?17) \
                     ON CONFLICT(thread_id) DO UPDATE SET project_id = excluded.project_id, \
                     compartment_id = excluded.compartment_id, root_thread = excluded.root_thread, \
                     parent_thread = excluded.parent_thread, depth = excluded.depth, role_id = excluded.role_id, \
                     state = excluded.state, current_title = excluded.current_title, \
                     current_desc = excluded.current_desc, focus_paths_json = excluded.focus_paths_json, \
                     lineage_json = excluded.lineage_json, updated_at = excluded.updated_at, \
                     verified_at = excluded.verified_at, revision_count = excluded.revision_count",
                )?
                .execute(params![
                    id,
                    project,
                    compartment.as_ref().map(|c| c.to_string()),
                    lineage.root.as_str(),
                    lineage.parent.as_ref().map(|p| p.to_string()),
                    lineage.depth as i64,
                    lineage.role.as_ref().map(|r| r.to_string()),
                    state,
                    fields.title,
                    fields.short_desc,
                    paths_json,
                    lineage_json,
                    before.as_ref().map_or(now, |b| b.registered_at),
                    now,
                    finished_at,
                    last_nudged(ctx.conn, &id)?,
                    seq as i64,
                ])?;
            seq
        }
    };
    // The sidebar shows what the thread says it does, unless the member
    // named it.
    if sync_title && row.named_by != NamedBy::Member {
        let by_hub = matches!(by, Actor::Hub);
        if row.title != fields.title {
            row.title = fields.title.clone();
            row.named_by = NamedBy::Hive;
            row.title_by_hub = by_hub;
            ctx.put(row)?;
            ctx.emit(
                EventKind::ThreadRenamed,
                ctx::row_ref(&*row),
                json!({ "title": row.title, "named_by": row.named_by }),
            );
        } else if titled && !by_hub && (row.named_by == NamedBy::Auto || row.title_by_hub) {
            // The very title it had, now chosen: no rename to tell of.
            row.named_by = NamedBy::Hive;
            row.title_by_hub = false;
            ctx.put(row)?;
        }
    }
    let mut detail = json!({
        "project": row.project,
        "seq": seq,
        "title": fields.title,
        "short_desc": fields.short_desc,
        "root": lineage.root,
        "parent": lineage.parent,
        "reason": reason.unwrap_or(if seq == 1 { RegReason::Initial } else { RegReason::Update }),
        "changed": !same,
    });
    if typed {
        detail[TYPED] = json!(true);
    }
    ctx.emit(EventKind::ThreadRegistered, ctx::row_ref(&*row), detail);
    Ok((seq, !same))
}

fn fields_of(title: &str, desc: &str, paths: &[String], note: Option<&str>) -> R<RegFields> {
    match reg_fields(title, desc, paths, note) {
        Ok(fields) => Ok(fields),
        Err(why) => invalid(why),
    }
}

/// Said back to a finished thread that confirmed its registration as under
/// way but left its `focus_paths` out: it stays finished.
const STILL_FINISHED: &str = "still finished: pass focus_paths to hold them again";

/// Whether a confirmation (nothing written) is told [`STILL_FINISHED`]: its
/// latest revision says it finished, it left out `focus_paths` it still
/// keeps, and giving them would reopen it (`reopening` in [`write_with`]:
/// never under `finish` or the hourly re-confirmation). Kept paths that
/// hold nothing back anyway (`hub::Busy::of`) are not worth giving again.
fn still_finished(conn: &Connection, a: &ThreadRegister, reason: Option<RegReason>, before: Option<&ThreadRegistration>) -> R<bool> {
    if a.focus_paths.is_some() || matches!(reason, Some(RegReason::Finish | RegReason::HourlyRefresh)) {
        return Ok(false);
    }
    let Some(before) = before else { return Ok(false) };
    Ok(before.focus_paths.iter().any(|path| pill_proto::registry::is_valid_focus_path(path))
        && latest_reason(conn, before.thread.as_str())? == Some(RegReason::Finish))
}

pub(crate) fn register(ctx: &mut Ctx, a: &ThreadRegister) -> R<Output> {
    let id = match (&a.thread, &ctx.actor) {
        (Some(thread), _) => thread.clone(),
        (None, Actor::Thread { thread }) => thread.clone(),
        (None, _) => return invalid("name the thread to register: `thread`"),
    };
    let mut row: Thread = ctx.need(id.as_str())?;
    may_register(ctx, &row)?;
    let before = load(ctx.conn, id.as_str())?;
    // A compare-and-set (the hub's, `expect_revision`): refused when the
    // registration moved since it was read, so an update made from what
    // it said then never writes over a newer one.
    if let Some(expected) = a.expect_revision {
        let at = before.as_ref().map_or(0, |b| b.revision_count);
        if at != expected {
            return invalid(format!("{REGISTRATION_MOVED}: it is at revision {at}, not {expected}"));
        }
    }
    let by = ctx.actor.clone();
    // The hub's own update that names no title (a Discussion's summary kept
    // current, HM-8b `discussion_refresh`) moves its description alone: the
    // thread's title and who named it stay (never a rename, so the small
    // model may still name a thread named from its words, and a name the
    // member or its Hive gave since stays), and so do its focus paths.
    let titled = !one_line(&a.title).is_empty();
    let summary_only = !titled && by == Actor::Hub;
    // Left out (or blank) on an update, the title registered stays; the
    // first registration names one.
    let title = match titled.then_some(a.title.as_str()) {
        Some(title) => title.to_owned(),
        None => match &before {
            Some(before) => before.current_title.clone(),
            None => return invalid("a thread's first registration needs a `title` (one line, at most 80 characters)"),
        },
    };
    // So too its description.
    let short_desc = match (one_line(&a.short_desc).is_empty(), &before) {
        (false, _) => a.short_desc.clone(),
        (true, Some(before)) => before.current_desc.clone(),
        (true, None) => return invalid("short_desc needed on first register: what the thread is doing, one line, at most 180 characters"),
    };
    // `focus_paths` left out keeps the paths registered; `[]` clears them
    // and a list replaces them. The hub's summary keeps them whatever it
    // sends. Paths kept are never checked again: one kept from before
    // focus paths were checked (a repo root) would otherwise refuse an
    // update of the words alone.
    let fields = match (&before, summary_only || a.focus_paths.is_none()) {
        (Some(before), true) => {
            let mut fields = fields_of(&title, &short_desc, &[], a.lineage_note.as_deref())?;
            fields.focus_paths = before.focus_paths.clone();
            fields
        }
        _ => fields_of(&title, &short_desc, a.focus_paths.as_deref().unwrap_or_default(), a.lineage_note.as_deref())?,
    };
    let mut note = fields.cut.clone();
    // The hub's summary of a thread that said it finished keeps it
    // finished, whatever reason it names (`discussion_refresh` names
    // `update`): copying its paths over, it never makes them hold work
    // back again. Only a caller that answers for the thread reopens it
    // (`may_register`), never this.
    let reason = if summary_only && before.is_some() && latest_reason(ctx.conn, id.as_str())? == Some(RegReason::Finish) {
        Some(RegReason::Finish)
    } else {
        a.reason
    };
    // Left out, the registered title names the thread only where someone
    // gave it: never one taken from the first message or from the hub's
    // name for the thread, which nobody chose.
    let sync_title = !summary_only && (titled || (before.is_some() && has_non_hub_registration_title(ctx.conn, id.as_str())?));
    let (seq, changed) = write_with(ctx, &mut row, fields, reason, &by, sync_title, titled, a.focus_paths.is_some(), false)?;
    if !changed && still_finished(ctx.conn, a, reason, before.as_ref())? {
        note = Some(note.map_or_else(|| STILL_FINISHED.to_owned(), |cut| format!("{cut}; {STILL_FINISHED}")));
    }
    Ok(Output::Registered { thread: id, seq, changed, note })
}

/// A thread made with its registration: written in the same step.
pub(crate) fn register_new(ctx: &mut Ctx, row: &mut Thread, a: &ThreadCreate) -> R<()> {
    let Some(desc) = &a.short_desc else {
        if !a.focus_paths.is_empty() {
            return invalid("`focus_paths` go with `short_desc`: a thread registers with both");
        }
        return Ok(());
    };
    let fields = fields_of(&a.title, desc, &a.focus_paths, None)?;
    write(ctx, row, fields, Some(RegReason::Initial))?;
    Ok(())
}

/// Checks a `thread.create`'s registration before anything is written. A
/// short description over [`MAX_REG_DESC_CHARS`] is refused here, as it
/// always was: it has no answer of its own to say it was cut. A title over
/// [`MAX_REG_TITLE_CHARS`] is cut at a word (Hill-Climb 13A-2) for its
/// registration. The thread takes the cut title too, unless the member
/// created it (`named_by: Member`): `write_with` never overwrites a
/// member's name, so that thread keeps its full title.
pub(crate) fn check_new(a: &ThreadCreate) -> R<()> {
    match &a.short_desc {
        Some(desc) => {
            fields_of(&a.title, desc, &a.focus_paths, None)?;
            let desc = one_line(desc);
            match pill_proto::registry::cut_at_word(&desc, MAX_REG_DESC_CHARS) {
                Some(_) => invalid(format!(
                    "a registration's short description is at most {MAX_REG_DESC_CHARS} characters; this one is {}",
                    desc.chars().count()
                )),
                None => Ok(()),
            }
        }
        None if !a.focus_paths.is_empty() => {
            invalid("`focus_paths` go with `short_desc`: a thread registers with both")
        }
        None => Ok(()),
    }
}

fn stamp(ctx: &Ctx, thread: &str) -> R<()> {
    ctx.conn
        .prepare_cached(
            "INSERT INTO thread_registry_nudge (thread_id, at) VALUES (?1, ?2) \
             ON CONFLICT(thread_id) DO UPDATE SET at = excluded.at",
        )?
        .execute(params![thread, ctx.now])?;
    ctx.conn
        .prepare_cached("UPDATE thread_registry SET last_nudged_at = ?2 WHERE thread_id = ?1")?
        .execute(params![thread, ctx.now])?;
    Ok(())
}

/// The hub put the reminder before a turn's message.
pub(crate) fn nudged(ctx: &mut Ctx, a: &RegistryNudged) -> R<Output> {
    let row: Thread = ctx.need(a.thread.as_str())?;
    let reg = load(ctx.conn, row.id.as_str())?;
    stamp(ctx, row.id.as_str())?;
    ctx.emit(
        EventKind::ThreadRegistryNudged,
        ctx::row_ref(&row),
        json!({
            "last_verified_at": reg.as_ref().map(|r| r.verified_at),
            "registered": reg.is_some(),
            "delivery": a.delivery,
        }),
    );
    Ok(Output::Done)
}

// ------------------------------------------------------------- keeping in step

/// Keeps every registration in step with what this change did to its
/// thread (its state, when it finished, its project and compartment, its
/// role, lineage and outcomes) and to its project (its compartment). Runs
/// after the hub's reactions, so whatever reducer moved a thread, its
/// registration moves with it. First, the registrations the record writes
/// itself: from a first message, following the edits to what waits
/// ([`auto_register`]); as a project's thread's first turn starts
/// ([`at_first_turn`]); under Home's rules when a thread not yet started
/// moves Home ([`rehome`]); and one untouched since takes the thread's new
/// name ([`follow_renames`]).
pub(crate) fn sync(ctx: &mut Ctx) -> R<()> {
    auto_register(ctx)?;
    at_first_turn(ctx)?;
    rehome(ctx)?;
    follow_renames(ctx)?;
    let rev = ctx.rev.0 as i64;
    let written: Vec<(String, String, bool)> = {
        let mut stmt = ctx.conn.prepare_cached(
            "SELECT t.id, t.body, t.gone FROM r_thread t JOIN thread_registry g ON g.thread_id = t.id WHERE t.rev = ?",
        )?;
        let rows = stmt.query_map([rev], |row| Ok((row.get(0)?, row.get(1)?, row.get::<_, i64>(2)? != 0)))?;
        rows.collect::<Result<_, _>>()?
    };
    // Threads whose project changed: a starter of the same project counts
    // in lineage, so the threads under them may have gained or lost one.
    let mut moved: Vec<String> = Vec::new();
    for (id, body, gone) in written {
        let row: Thread = serde_json::from_str(&body)?;
        let Some(reg) = load(ctx.conn, &id)? else { continue };
        let state = if gone { "removed" } else { row.state.as_str() };
        let finished_at = match (finished(state), reg.finished_at) {
            (true, Some(at)) => Some(at),
            (true, None) => Some(ctx.now),
            (false, _) => None,
        };
        let lineage = lineage_of(ctx.conn, &row, reg.lineage.note.clone())?;
        let project = row.project.as_ref().map(ToString::to_string);
        let compartment = compartment_of(ctx.conn, row.project.as_ref())?;
        ctx.conn
            .prepare_cached(
                "UPDATE thread_registry SET state = ?2, finished_at = ?3, project_id = ?4, compartment_id = ?5, \
                 root_thread = ?6, parent_thread = ?7, depth = ?8, role_id = ?9, lineage_json = ?10 WHERE thread_id = ?1",
            )?
            .execute(params![
                id,
                state,
                finished_at,
                project,
                compartment.as_ref().map(|c| c.to_string()),
                lineage.root.as_str(),
                lineage.parent.as_ref().map(|p| p.to_string()),
                lineage.depth as i64,
                lineage.role.as_ref().map(|r| r.to_string()),
                serde_json::to_string(&lineage)?,
            ])?;
        if reg.project != row.project {
            moved.push(id.clone());
            // Moved: its history and its words go with it, so a project's
            // filter finds every revision where the thread is now.
            ctx.conn
                .prepare_cached("UPDATE thread_registry_history SET project_id = ?2 WHERE thread_id = ?1")?
                .execute(params![id, project])?;
            ctx.conn
                .prepare_cached(
                    "UPDATE thread_registry_fts SET project_id = ?2 WHERE rowid IN \
                     (SELECT fts_rowid FROM thread_registry_history WHERE thread_id = ?1 AND fts_rowid IS NOT NULL)",
                )?
                .execute(params![id, project])?;
        }
    }
    // A thread with no registration that moved counts too: the threads
    // under it may have one.
    for event in &ctx.events {
        if event.kind == EventKind::ThreadMoved && !moved.contains(&event.row.id) {
            moved.push(event.row.id.clone());
        }
    }
    relineage_under(ctx, moved)?;
    // A project put in a compartment or taken out: its registrations say so.
    let projects: Vec<Project> = {
        let mut stmt = ctx.conn.prepare_cached("SELECT body FROM r_project WHERE rev = ? AND gone = 0")?;
        let rows = stmt.query_map([rev], |row| row.get::<_, String>(0))?;
        let bodies: Vec<String> = rows.collect::<Result<_, _>>()?;
        bodies.iter().map(|b| serde_json::from_str(b)).collect::<Result<_, _>>()?
    };
    for project in projects {
        ctx.conn
            .prepare_cached(
                "UPDATE thread_registry SET compartment_id = ?2 WHERE project_id = ?1 AND compartment_id IS NOT ?2",
            )?
            .execute(params![project.id.as_str(), project.compartment.as_ref().map(|c| c.to_string())])?;
    }
    Ok(())
}

/// A thread registers itself from its first message, before its first
/// turn: the record writes it, as the hub's (revision 1), the message's
/// words its description and the thread's title its title (the words,
/// while the thread is named from them). A project's thread starts with
/// its task's paths as its focus paths; a Home thread with none.
///
/// A Home thread: only a command the member sends counts, and only for a
/// message queued as his. A project's thread: the member's, or a thread's
/// that answers for it (itself, one that started it, its project's Hive;
/// [`thread_answers_for`]). Either typed in the thread (no `via`). Only a
/// thread [`is_auto_eligible`]; a first turn the message started in the
/// same change (the member writing to a discussion waiting for Hive's
/// room) has not started for this. A thread already registered is not
/// written over. While no turn has started, editing, moving or cancelling
/// what waits moves a registration the record wrote and nobody touched
/// since to the first message still waiting that registers, or takes it
/// away when none is left. A message with no words left once cleaned
/// registers nothing; the message itself is never refused for it.
fn auto_register(ctx: &mut Ctx) -> R<()> {
    let by_thread = match ctx.actor {
        Actor::Member { .. } => false,
        Actor::Thread { .. } => true,
        _ => return Ok(()),
    };
    // (thread, the message queued now; none: what waits was changed)
    let mut touched: Vec<(String, Option<String>)> = Vec::new();
    for e in &ctx.events {
        if e.row.kind != RowKind::Thread {
            continue;
        }
        match e.kind {
            EventKind::ThreadMessageQueued => {
                if let Some(message) = e.detail["message"].as_str() {
                    touched.push((e.row.id.clone(), Some(message.to_owned())));
                }
            }
            EventKind::ThreadQueuedCancelled | EventKind::ThreadQueuedEdited | EventKind::ThreadQueuedMoved
                if !touched.iter().any(|(id, m)| *id == e.row.id && m.is_none()) =>
            {
                touched.push((e.row.id.clone(), None));
            }
            _ => {}
        }
    }
    if touched.is_empty() {
        return Ok(());
    }
    let started = started_now(ctx);
    let assistant_thread = ctx.get::<Workspace>(WORKSPACE_KEY)?.and_then(|w| w.assistant_thread);
    for (thread, queued) in touched {
        let Some(mut row) = ctx.get::<Thread>(&thread)? else { continue };
        if !is_auto_eligible(&row, assistant_thread.as_ref(), started.contains(&thread)) {
            continue;
        }
        // At Home, only the member's own commands.
        if by_thread && row.project.is_none() {
            continue;
        }
        let id = row.id.to_string();
        match queued {
            Some(message) => {
                if load(ctx.conn, &id)?.is_some() {
                    continue;
                }
                let Some(msg) = row.queued.iter().find(|m| m.id == message) else { continue };
                if !typed_in(ctx.conn, &row, msg)? {
                    continue;
                }
                let Some(fields) = auto_fields(&row, &msg.text) else { continue };
                write_with(ctx, &mut row, fields, Some(RegReason::Initial), &Actor::Hub, false, false, false, true)?;
            }
            None => {
                let current = load(ctx.conn, &id)?;
                if current.is_some() && !untouched_auto(ctx.conn, &id, current.as_ref())? {
                    continue;
                }
                // The first message still waiting that registers, as one
                // sent now would.
                let wanted = first_registering(ctx.conn, &row)?;
                reregister(ctx, &mut row, current.as_ref(), wanted)?;
            }
        }
    }
    Ok(())
}

/// The fields of the first message waiting in a thread that registers it
/// ([`typed_in`], with words in it), if any.
fn first_registering(conn: &Connection, row: &Thread) -> R<Option<RegFields>> {
    for waiting in &row.queued {
        if !typed_in(conn, row, waiting)? {
            continue;
        }
        if let Some(fields) = auto_fields(row, &waiting.text) {
            return Ok(Some(fields));
        }
    }
    Ok(None)
}

/// A registration the record wrote and nobody touched, made what `wanted`
/// (of [`first_registering`]: words typed in the thread) says: left as it is
/// when that is what it says, else taken away whole and, when there is
/// something to register, written again.
fn reregister(ctx: &mut Ctx, row: &mut Thread, current: Option<&ThreadRegistration>, wanted: Option<RegFields>) -> R<()> {
    if let (Some(current), Some(wanted)) = (current, &wanted) {
        if current.current_title == wanted.title
            && current.current_desc == wanted.short_desc
            && current.focus_paths == wanted.focus_paths
        {
            return Ok(());
        }
    }
    if current.is_some() {
        purge(ctx.conn, row.id.as_str())?;
    }
    if let Some(fields) = wanted {
        write_with(ctx, row, fields, Some(RegReason::Initial), &Actor::Hub, false, false, false, true)?;
    }
    Ok(())
}

/// The threads a turn started for in this change.
fn started_now(ctx: &Ctx) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for e in &ctx.events {
        if e.kind == EventKind::TurnStarted && e.row.kind == RowKind::Thread && !out.contains(&e.row.id) {
            out.push(e.row.id.clone());
        }
    }
    out
}

/// A thread's first turn starting ([`is_auto_kind`] threads only):
/// - a project's thread with no registration yet registers now, as the
///   hub's: from the first message waiting with words in it from the
///   member, the hub, or a thread that answers for it (a discussion the
///   hub opened, a board wake; never what the hub tells it,
///   [`crate::hub::hub_tells`]), else from its title alone (a helper, or a
///   first message with only attachments); its task's paths its focus
///   paths. A Home thread is registered only from the member's words.
/// - one the record registered from its first message, untouched since,
///   is fresh as of now: a first turn that waited in the queue an hour or
///   more opens with no hourly check-in, and is steered none.
fn at_first_turn(ctx: &mut Ctx) -> R<()> {
    let started = started_now(ctx);
    if started.is_empty() {
        return Ok(());
    }
    let assistant_thread = ctx.get::<Workspace>(WORKSPACE_KEY)?.and_then(|w| w.assistant_thread);
    for id in started {
        let Some(mut row) = ctx.get::<Thread>(&id)? else { continue };
        if row.last_turn.is_some() || !is_auto_kind(&row, assistant_thread.as_ref()) {
            continue;
        }
        match load(ctx.conn, &id)? {
            Some(reg) => {
                if reg.verified_at < ctx.now && untouched_auto(ctx.conn, &id, Some(&reg))? {
                    ctx.conn
                        .prepare_cached("UPDATE thread_registry SET verified_at = ?2 WHERE thread_id = ?1")?
                        .execute(params![id, ctx.now])?;
                }
            }
            None if row.project.is_some() => {
                // Never marked typed: these may be the hub's words.
                if let Some(fields) = first_turn_fields(ctx.conn, &row)? {
                    write_with(ctx, &mut row, fields, Some(RegReason::Initial), &Actor::Hub, false, false, false, false)?;
                }
            }
            None => {}
        }
    }
    Ok(())
}

/// What a project's thread registers as its first turn starts: the first
/// message waiting with words in it, typed in the thread (no `via`) by the
/// member, the hub or a thread that answers for it; else its title, as its
/// title and its description. Nothing when it has neither. What the hub
/// tells it ([`crate::hub::hub_tells`]) is passed over, and what an opening
/// quotes of asks is left out ([`crate::hub::said_to_all`]): every thread
/// reads a registration, and an ask may be put behind a sealed wall later.
fn first_turn_fields(conn: &Connection, row: &Thread) -> R<Option<RegFields>> {
    for waiting in &row.queued {
        let by_hub = waiting.via.is_none() && matches!(waiting.by, Actor::Hub);
        if crate::hub::hub_tells(waiting) || !(by_hub || typed_in(conn, row, waiting)?) {
            continue;
        }
        if let Some(fields) = auto_fields(row, crate::hub::said_to_all(waiting)) {
            return Ok(Some(fields));
        }
    }
    let title = clipped_line(&row.title, MAX_REG_TITLE_CHARS);
    let short_desc = clipped_line(&row.title, MAX_REG_DESC_CHARS);
    if title.is_empty() {
        return Ok(None);
    }
    let paths = seeded_paths(row);
    Ok(reg_fields(&title, &short_desc, &paths, None).or_else(|_| reg_fields(&title, &short_desc, &[], None)).ok())
}

/// A thread moved Home before its first turn, with a registration the
/// record wrote and nobody touched: registered again under Home's rules,
/// from the member's own first message waiting, with no focus paths (no
/// paths of a task, no words of an agent's), or taken away when he wrote
/// none.
fn rehome(ctx: &mut Ctx) -> R<()> {
    let mut moved: Vec<String> = Vec::new();
    for e in &ctx.events {
        if e.kind == EventKind::ThreadMoved && e.row.kind == RowKind::Thread && !moved.contains(&e.row.id) {
            moved.push(e.row.id.clone());
        }
    }
    if moved.is_empty() {
        return Ok(());
    }
    let assistant_thread = ctx.get::<Workspace>(WORKSPACE_KEY)?.and_then(|w| w.assistant_thread);
    for id in moved {
        let Some(mut row) = ctx.get::<Thread>(&id)? else { continue };
        if row.project.is_some() || !is_auto_eligible(&row, assistant_thread.as_ref(), false) {
            continue;
        }
        let current = load(ctx.conn, &id)?;
        if !untouched_auto(ctx.conn, &id, current.as_ref())? {
            continue;
        }
        let wanted = first_registering(ctx.conn, &row)?;
        reregister(ctx, &mut row, current.as_ref(), wanted)?;
    }
    Ok(())
}

/// Whether a thread is one the record registers from its words at all: not
/// a contact's conversation, not the member's own assistant thread, not
/// started by a channel or a routine (those register as theirs, or not),
/// and not a one-shot thread the hub opened for itself (a hidden Hive
/// check-in: no one's work to find).
fn is_auto_kind(row: &Thread, assistant_thread: Option<&ThreadId>) -> bool {
    row.assistant.is_none()
        && assistant_thread != Some(&row.id)
        && !matches!(
            row.origin,
            ThreadOrigin::Channel { .. } | ThreadOrigin::Routine { .. } | ThreadOrigin::Hub { hidden: true, .. }
        )
}

/// Whether a thread registers itself from its first message: one
/// [`is_auto_kind`], whose first turn has not started: none has finished,
/// and none is running (a first turn waiting in the queue already has its
/// id; one `started_now`, in the change that queued the message, counts as
/// not started).
fn is_auto_eligible(row: &Thread, assistant_thread: Option<&ThreadId>, started_now: bool) -> bool {
    is_auto_kind(row, assistant_thread)
        && row.last_turn.is_none()
        && (row.turn.is_none() || row.state == ThreadState::Queued || started_now)
}

/// Whether a registration is one the record wrote for a thread that is
/// [`is_auto_kind`], untouched since ([`untouched_auto`]): one it may still
/// write over, rename, or hold fresh until the first turn.
pub(crate) fn record_written(conn: &Connection, row: &Thread, reg: Option<&ThreadRegistration>) -> R<bool> {
    if reg.is_none() {
        return Ok(false);
    }
    let assistant_thread = ctx::get::<Workspace>(conn, WORKSPACE_KEY)?.and_then(|w| w.assistant_thread);
    Ok(is_auto_kind(row, assistant_thread.as_ref()) && untouched_auto(conn, row.id.as_str(), reg)?)
}

/// A message that registers its thread: typed in it (no `via`); at Home by
/// the member, in a project by the member or a thread that answers for it
/// ([`thread_answers_for`]): never another thread's, nor an agent's
/// message from the member's assistant, nor one put back in the queue,
/// which may join what the hub told it ([`crate::hub::hub_tells`]).
fn typed_in(conn: &Connection, row: &Thread, message: &QueuedMessage) -> R<bool> {
    if message.via.is_some() || crate::hub::hub_tells(message) {
        return Ok(false);
    }
    Ok(match (&row.project, &message.by) {
        (_, Actor::Member { .. }) => true,
        (Some(_), Actor::Thread { thread }) => thread_answers_for(conn, thread, row)?,
        _ => false,
    })
}

/// What a thread registers from a message, if anything is left of it once
/// cleaned. Never refused: what would not pass is left out.
fn auto_fields(row: &Thread, text: &str) -> Option<RegFields> {
    // Inline chips read as their titles and names, never as their links.
    // A message sent with attachments ends with their list and block, and
    // a dictated one with its signature, for the agent, not the registry:
    // the member's words alone. A dictated one opened with a brief or about
    // an ask carries its signature before that brief or context instead, and
    // a brief's unseen context (`CONTEXT_MARK`) is the agent's alone. So are
    // the standing approvals the hub added to a first message, whoever's:
    // taken off after that context, whose mark goes with them and would
    // leave what follows them read as the member's; and a signature they
    // stood after is last only then.
    let words = pill_proto::attach::unsigned_member_words(text);
    let words = crate::said::without_approvals(&words);
    let words = pill_proto::attach::plain_words(pill_proto::attach::strip_dictation_signature(&words));
    let words = words.as_str();
    let short_desc = clipped_line(words, MAX_REG_DESC_CHARS);
    if short_desc.is_empty() {
        return None;
    }
    // Named from its words, it registers under the words it waits with now
    // (its title is that of a message that may since have been edited or
    // taken back); named by someone, under that name.
    let mut title = match row.named_by {
        NamedBy::Auto => String::new(),
        NamedBy::Member | NamedBy::Hive => clipped_line(&row.title, MAX_REG_TITLE_CHARS),
    };
    if title.is_empty() {
        title = clipped_line(words, MAX_REG_TITLE_CHARS);
    }
    if title.is_empty() {
        return None;
    }
    let paths = seeded_paths(row);
    reg_fields(&title, &short_desc, &paths, None).or_else(|_| reg_fields(&title, &short_desc, &[], None)).ok()
}

/// A project thread's task paths as focus paths: each as a registration
/// keeps it, one that would not pass left out, each once, at most
/// [`MAX_REG_PATHS`]. A Home thread has none.
fn seeded_paths(row: &Thread) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    if row.project.is_none() {
        return out;
    }
    for path in &row.paths {
        if out.len() == MAX_REG_PATHS {
            break;
        }
        let Ok(one) = reg_fields("-", "-", std::slice::from_ref(path), None) else { continue };
        for path in one.focus_paths {
            if !out.contains(&path) {
                out.push(path);
            }
        }
    }
    out
}

/// A thread renamed by anyone (the hub with the small model's name, the
/// member, its Hive), whose registration the record wrote and nobody
/// touched since ([`record_written`]): that registration takes the new
/// name, in place (its newest revision and its words: the first, or the
/// hub's latest summary of it), its description, paths and
/// times as they were. A registration someone gave is never renamed so;
/// nor is one named from its words as its first message was queued
/// (`named_by: auto`), which [`auto_register`] wrote as it wanted.
fn follow_renames(ctx: &mut Ctx) -> R<()> {
    let mut renamed: Vec<String> = Vec::new();
    for e in &ctx.events {
        if e.kind == EventKind::ThreadRenamed
            && e.row.kind == RowKind::Thread
            && e.detail["named_by"] != json!(NamedBy::Auto)
            && !renamed.contains(&e.row.id)
        {
            renamed.push(e.row.id.clone());
        }
    }
    for id in renamed {
        let Some(row) = ctx.get::<Thread>(&id)? else { continue };
        let Some(reg) = load(ctx.conn, &id)? else { continue };
        if !record_written(ctx.conn, &row, Some(&reg))? {
            continue;
        }
        let title = clipped_line(&row.title, MAX_REG_TITLE_CHARS);
        if title.is_empty() || title == reg.current_title {
            continue;
        }
        retitle(ctx, &row, &reg, &title)?;
    }
    Ok(())
}

/// An untouched registration of the record's, its title changed in place:
/// its revision's words searched under the new title, not the old. Its
/// times stay: a new name is no news of the work, nor a confirmation.
fn retitle(ctx: &mut Ctx, row: &Thread, reg: &ThreadRegistration, title: &str) -> R<()> {
    let id = row.id.as_str();
    // Its newest revision: the first, or the hub's latest summary of it.
    let seq = i64::from(reg.revision_count.max(1));
    let fts: Option<i64> = ctx
        .conn
        .prepare_cached("SELECT fts_rowid FROM thread_registry_history WHERE thread_id = ?1 AND seq = ?2")?
        .query_row(params![id, seq], |r| r.get(0))
        .optional()?
        .flatten();
    if let Some(fts) = fts {
        ctx.conn.prepare_cached("DELETE FROM thread_registry_fts WHERE rowid = ?1")?.execute([fts])?;
    }
    let project = reg.project.as_ref().map(ToString::to_string);
    ctx.conn
        .prepare_cached(
            "INSERT INTO thread_registry_fts (thread_id, project_id, seq, title, short_desc, focus_paths) \
             VALUES (?, ?, ?, ?, ?, ?)",
        )?
        .execute(params![id, project, seq, title, reg.current_desc, reg.focus_paths.join(" ")])?;
    let fts_rowid = ctx.conn.last_insert_rowid();
    ctx.conn
        .prepare_cached("UPDATE thread_registry_history SET title = ?2, fts_rowid = ?3 WHERE thread_id = ?1 AND seq = ?4")?
        .execute(params![id, title, fts_rowid, seq])?;
    ctx.conn
        .prepare_cached("UPDATE thread_registry SET current_title = ?2 WHERE thread_id = ?1")?
        .execute(params![id, title])?;
    ctx.emit(
        EventKind::ThreadRegistered,
        ctx::row_ref(row),
        json!({
            "project": row.project,
            "seq": seq,
            "title": title,
            "short_desc": reg.current_desc,
            "root": reg.lineage.root,
            "parent": reg.lineage.parent,
            "reason": if seq == 1 { RegReason::Initial } else { RegReason::Update },
            "changed": true,
            "renamed": true,
        }),
    );
    Ok(())
}

/// Whether a registration is the one the record wrote from a first
/// message and nobody has touched since: every revision the hub's, its
/// first `initial` and any after it `update` (the summary the hub keeps
/// current, HM-8b), none anyone else's. A contact's conversation the hub registers when it makes it
/// reads the same, so whoever asks also asks [`is_auto_kind`] (as
/// [`record_written`] does).
fn untouched_auto(conn: &Connection, thread: &str, reg: Option<&ThreadRegistration>) -> R<bool> {
    let Some(reg) = reg else { return Ok(false) };
    if reg.revision_count == 0 {
        return Ok(false);
    }
    // Every revision the hub's: its first the record's own, any after it
    // the hub's summary kept current (HM-8b `discussion_refresh`), which
    // nobody asked for and which claims nothing.
    let hub = serde_json::to_string(&Actor::Hub)?;
    let (count, others): (i64, i64) = conn
        .prepare_cached(
            "SELECT COUNT(*), COALESCE(SUM(CASE WHEN by_json = ?2 AND \
             ((seq = 1 AND reason = ?3) OR (seq > 1 AND reason = ?4)) THEN 0 ELSE 1 END), 0) \
             FROM thread_registry_history WHERE thread_id = ?1",
        )?
        .query_row(params![thread, hub, RegReason::Initial.as_str(), RegReason::Update.as_str()], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(count == i64::from(reg.revision_count) && others == 0)
}

/// A hidden check-in the hub's sweep removed (`check_ins::sweep`): its
/// registration, if it wrote one, goes whole with it. A one-shot hub worker
/// is no one's work to find, and a removed thread is in no one's index, so
/// what it wrote would only lengthen every walk of the index for ever.
pub(crate) fn forget(ctx: &mut Ctx, thread: &ThreadId) -> R<()> {
    purge(ctx.conn, thread.as_str())
}

/// Takes a registration away whole: its words, its history and itself.
fn purge(conn: &Connection, thread: &str) -> R<()> {
    conn.prepare_cached(
        "DELETE FROM thread_registry_fts WHERE rowid IN \
         (SELECT fts_rowid FROM thread_registry_history WHERE thread_id = ?1 AND fts_rowid IS NOT NULL)",
    )?
    .execute([thread])?;
    conn.prepare_cached("DELETE FROM thread_registry_history WHERE thread_id = ?1")?.execute([thread])?;
    conn.prepare_cached("DELETE FROM thread_registry WHERE thread_id = ?1")?.execute([thread])?;
    Ok(())
}

/// The name a registration takes when neither it nor its thread has one fit
/// to show.
const UNNAMED: &str = "Untitled";

/// Takes out of what other threads read of a thread (its registration, its
/// name) what an older build put there of the hub's word to it
/// ([`crate::hub::hub_tells`]: an ask's title, question and answer), and of
/// the answered asks a worker's opening quotes.
///
/// Whose words are the hub's is read from where they stand, never from the
/// words alone:
/// - the first revision of a registration the record wrote, and its event,
///   where they read as told ([`crate::hub::reads_told`]) or quote the asks
///   ([`crate::hub::APPROVED_HEAD`]);
/// - a title that reads as told, given by the hub from a thread's first
///   message (`title:<thread>`), or still on a thread the member did not name;
/// - the name the small model made (`title-model:<thread>`) of a thread with
///   either of the first two (it was shown the same words), and of a worker
///   the hub started on an item with an ask raised by then (it was shown the
///   opening, which quotes the ones that approved its gates; one answered
///   then may be open again now, its answer taken back).
///
/// A first message typed in the thread and written as such a list ("What
/// happened:", then lines with a dash) reads the same, and stays, with the
/// names made of it: the event of its registration is marked so ([`TYPED`]),
/// or, from a build before that mark, tells whose words it took
/// ([`from_typed_words`]). With an event of those builds let go of, it gives
/// way too: the safe side.
///
/// Each of those texts goes wherever that thread has it: its row, every
/// revision, the search, what it says now, the events that told of it. An
/// opening is cut before the asks; anything else gives way to the thread's
/// title, or, where that is one of them, to its item's, else [`UNNAMED`].
/// Everything else, its times, revisions and who wrote it too, stays: a
/// device keeps an old title it holds until the thread next changes.
///
/// A model's name is known by its event alone, so one whose event history
/// was let go of (`retention`) stays; as does one of words that read as
/// anyone's (a setting refused by the name of what it changes).
///
/// Run on every open, as [`super::remote::keep_said_off`] is, not as a
/// schema step: no table changes, so an older build may still open the
/// record, and what one writes meanwhile is taken out the next time. A
/// record with nothing to take out has none of its threads read for it
/// ([`quoting_reads`]).
pub(crate) fn unquote_told(conn: &Connection) -> rusqlite::Result<()> {
    let threads = quoting_threads(conn)?;
    if threads.is_empty() {
        return Ok(());
    }
    let tx = conn.unchecked_transaction()?;
    for thread in threads {
        unquote_thread(&tx, &thread)?;
    }
    tx.commit()
}

/// How the commands begin that name a thread for the hub, as `pill-hub`'s
/// runner sends them: from its first message's words, and by the small
/// model. The thread's id follows.
const TITLE_COMMAND: &str = "title:";
const MODEL_TITLE_COMMAND: &str = "title-model:";

/// Marks an event [`unquote_told`] took a worker's model-made name out of:
/// its item's title stands there now, and is not taken out again.
const UNQUOTED: &str = "unquoted";

/// The threads [`unquote_told`] may have something to take out of: more than
/// it will where the words alone cannot say.
fn quoting_threads(conn: &Connection) -> rusqlite::Result<std::collections::BTreeSet<String>> {
    let mut out = std::collections::BTreeSet::new();
    for sql in quoting_reads() {
        for id in conn.prepare(&sql)?.query_map([], |r| r.get::<_, String>(0))? {
            out.insert(id?);
        }
    }
    Ok(out)
}

/// The reads [`quoting_threads`] is made of: run on every open, so none
/// reads every thread, nor every revision of every registration.
fn quoting_reads() -> [String; 4] {
    use crate::hub::{CHANGE_NOT_MADE, JOB_NOT_STARTED, TOLD_HEAD};
    use crate::schema::{REG_HISTORY_TOLD, THREAD_SCOPE_ID, THREAD_TOLD_TITLE};
    let renamed = EventKind::ThreadRenamed.as_str();
    let scope = THREAD_SCOPE_ID.replace("(body", "(t.body");
    let begins = |head: &str| format!("instr(json_extract(detail, '$.title'), '{head}') = 1");
    let told = [TOLD_HEAD, JOB_NOT_STARTED[0], CHANGE_NOT_MADE[0]].map(begins).join(" OR ");
    [
        format!("SELECT thread_id FROM thread_registry_history {REG_HISTORY_TOLD}"),
        format!("SELECT id FROM r_thread WHERE ({THREAD_TOLD_TITLE}) = 1"),
        // Found by their commands' ids (`events_cause`), `;` being what
        // follows `:`: never a walk of the events.
        format!("SELECT row_id FROM events WHERE cause >= '{TITLE_COMMAND}' AND cause < 'title;' AND kind = '{renamed}' AND ({told})"),
        // From the items asked about to their workers, then to the names the
        // model gave those: the other way round reads the row of every
        // thread it ever named. `CROSS JOIN` keeps SQLite to that order, and
        // `+` takes the column's type off the item: with it, the index on the
        // scope (an expression, of no type) would be walked, not searched.
        format!(
            "SELECT t.id FROM (SELECT DISTINCT item FROM r_ask WHERE item IS NOT NULL) i \
             CROSS JOIN r_thread t ON {scope} = +i.item CROSS JOIN events e ON e.cause = '{MODEL_TITLE_COMMAND}' || t.id \
             WHERE e.row_id = t.id AND e.kind = '{renamed}' AND json_extract(e.detail, '$.{UNQUOTED}') IS NULL \
             AND json_extract(t.body, '$.origin.kind') = 'hub' \
             AND EXISTS (SELECT 1 FROM r_ask a WHERE a.item = i.item AND a.created_rev < e.rev)"
        ),
    ]
}

/// Whether the first registration of `thread` told by the event `seq`, of
/// revision `rev`, took words typed in it, never the hub's: written as the
/// member or a thread sent or changed what waits ([`auto_register`], which
/// passes over the hub's changes), not as a first turn started
/// ([`at_first_turn`]). Not the event of a rename, which is of whoever
/// renamed it, whosever words it carries; nor one of a thread with a message
/// put back in its queue by then, which an older build registered as typed
/// though it may join what the hub told ([`crate::hub::hub_tells`]). For an
/// event of a build before [`TYPED`], for as long as it is kept.
fn from_typed_words(conn: &Connection, thread: &str, seq: i64, rev: i64) -> rusqlite::Result<bool> {
    conn.prepare_cached(
        "SELECT EXISTS (SELECT 1 FROM events WHERE seq = ?1 AND json_extract(actor, '$.kind') IN ('member', 'thread')) \
         AND NOT EXISTS (SELECT 1 FROM events WHERE row_kind = ?2 AND row_id = ?3 \
         AND ((kind = ?4 AND rev = ?6) OR (kind = ?5 AND rev <= ?6 AND json_extract(detail, '$.folded') = 1)))",
    )?
    .query_row(params![seq, RowKind::Thread.as_str(), thread, EventKind::TurnStarted.as_str(), EventKind::ThreadMessageQueued.as_str(), rev], |r| r.get(0))
}

/// One thread's part of [`unquote_told`].
fn unquote_thread(conn: &Connection, thread: &str) -> rusqlite::Result<()> {
    use crate::hub::{before_approved, reads_told, APPROVED_HEAD, CHANGE_NOT_MADE, JOB_NOT_STARTED};
    let row: Option<Thread> = conn
        .query_row("SELECT body FROM r_thread WHERE id = ?1", [thread], |r| r.get::<_, String>(0))
        .optional()?
        .and_then(|body| serde_json::from_str(&body).ok());
    // A title the member gave is his, whatever it says.
    let title = row.as_ref().map(|row| row.title.clone()).unwrap_or_default();
    let by_member = row.as_ref().is_some_and(|row| row.named_by == NamedBy::Member);

    struct Revision {
        seq: i64,
        words: [String; 2],
        by_hub: bool,
        initial: bool,
        fts: Option<i64>,
    }
    let hub = json!(Actor::Hub).to_string();
    let revisions: Vec<Revision> = conn
        .prepare_cached("SELECT seq, title, short_desc, by_json, reason, fts_rowid FROM thread_registry_history WHERE thread_id = ?1 ORDER BY seq")?
        .query_map([thread], |r| {
            let (seq, reason): (i64, String) = (r.get(0)?, r.get(4)?);
            Ok(Revision { seq, words: [r.get(1)?, r.get(2)?], by_hub: r.get::<_, String>(3)? == hub, initial: seq == 1 && reason == RegReason::Initial.as_str(), fts: r.get(5)? })
        })?
        .collect::<Result<_, _>>()?;
    // The record's own, or taken away since: its first revision's events
    // are the hub's. Otherwise someone else's words.
    let first_by_hub = revisions.first().is_none_or(|first| first.initial && first.by_hub);

    struct Told {
        seq: i64,
        cause: String,
        registered: bool,
        typed: bool,
        detail: serde_json::Value,
    }
    let events: Vec<Told> = conn
        .prepare_cached("SELECT seq, COALESCE(cause, ''), kind, detail, rev FROM events WHERE row_kind = ?1 AND row_id = ?2 AND kind IN (?3, ?4) ORDER BY seq")?
        .query_map(params![RowKind::Thread.as_str(), thread, EventKind::ThreadRegistered.as_str(), EventKind::ThreadRenamed.as_str()], |r| {
            let registered = r.get::<_, String>(2)? == EventKind::ThreadRegistered.as_str();
            let (seq, detail): (i64, serde_json::Value) = (r.get(0)?, serde_json::from_str(&r.get::<_, String>(3)?).unwrap_or_default());
            let first = registered && first_by_hub && detail["seq"] == json!(1) && detail["renamed"].is_null();
            let typed = first && (detail[TYPED] == json!(true) || from_typed_words(conn, thread, seq, r.get(4)?)?);
            Ok(Told { seq, cause: r.get(1)?, registered, typed, detail })
        })?
        .collect::<Result<_, _>>()?;
    let field = |detail: &serde_json::Value, name: &str| detail[name].as_str().unwrap_or_default().to_owned();

    // What the hub wrote from a message: its descriptions, then its titles.
    let (mut descs, mut titles): (Vec<String>, Vec<String>) = (Vec::new(), Vec::new());
    for revision in revisions.iter().filter(|revision| revision.by_hub) {
        titles.push(revision.words[0].clone());
        if revision.initial {
            descs.push(revision.words[1].clone());
        }
    }
    for event in &events {
        let first = event.registered && first_by_hub && event.detail["seq"] == json!(1);
        if first {
            descs.push(field(&event.detail, "short_desc"));
        }
        if first || event.detail["renamed"] == json!(true) || event.cause.strip_prefix(TITLE_COMMAND) == Some(thread) {
            titles.push(field(&event.detail, "title"));
        }
    }
    if !by_member {
        titles.push(title.clone());
    }
    // Never a title the member gave, nor the item's: that one stands in its
    // worker's opening, before any ask.
    let item = match row.as_ref().map(|row| &row.origin) {
        Some(ThreadOrigin::Hub { hidden: false, scope: Some(ReactionScope::Item { item }), .. }) => Some(item.clone()),
        _ => None,
    };
    let of_item = match &item {
        Some(item) => conn.query_row("SELECT json_extract(body, '$.title') FROM r_item WHERE id = ?1", [item.as_str()], |r| r.get::<_, Option<String>>(0)).optional()?.flatten(),
        None => None,
    };
    let given: Vec<String> = [by_member.then_some(&title), of_item.as_ref()].into_iter().flatten().flat_map(|name| [name.clone(), clipped_line(name, MAX_REG_TITLE_CHARS)]).collect();
    let mut quoting: Vec<String> = descs.into_iter().filter(|desc| reads_told(desc) || desc.contains(APPROVED_HEAD)).collect();
    // A title made of a job's or a setting's refusal is cut before the words
    // that tell it from anyone's: known by the hub having made it.
    let refused = |text: &str| [JOB_NOT_STARTED, CHANGE_NOT_MADE].iter().any(|[head, _]| text.starts_with(head));
    let from_refusal = quoting.iter().any(|desc| refused(desc));
    let by_hub = |text: &String| events.iter().any(|event| event.cause.strip_prefix(TITLE_COMMAND) == Some(thread) && event.detail["title"] == json!(text));
    quoting.extend(titles.into_iter().filter(|title| reads_told(title) || title.contains(APPROVED_HEAD) || (refused(title) && (from_refusal || by_hub(title)))));
    // Nor what a registration took from words typed in the thread, nor a
    // name cut from them.
    let typed: Vec<String> = events.iter().filter(|event| event.typed).map(|event| field(&event.detail, "short_desc")).collect();
    let is_typed = |text: &str| typed.iter().any(|words| words.starts_with(text.trim_end_matches('\u{2026}')));
    quoting.retain(|text| !given.contains(text) && !is_typed(text));

    // The small model was shown what they were made of; or a worker's
    // opening, with the asks that approved its item.
    let told = !quoting.is_empty();
    for event in events.iter().filter(|event| !event.registered && event.cause.strip_prefix(MODEL_TITLE_COMMAND) == Some(thread) && event.detail[UNQUOTED].is_null()) {
        let shown_asks = match &item {
            Some(item) => conn
                .prepare_cached("SELECT EXISTS (SELECT 1 FROM r_ask a WHERE a.item = ?1 AND a.created_rev < (SELECT rev FROM events WHERE seq = ?2))")?
                .query_row(params![item.as_str(), event.seq], |r| r.get::<_, bool>(0))?,
            None => false,
        };
        let made = field(&event.detail, "title");
        if told || shown_asks {
            quoting.extend([clipped_line(&made, MAX_REG_TITLE_CHARS), made]);
        }
    }
    quoting.retain(|text| !text.is_empty() && !given.contains(text));
    if quoting.is_empty() {
        return Ok(());
    }

    let name = [Some(title.clone()), of_item].into_iter().flatten().find(|name| !name.trim().is_empty() && !quoting.contains(name)).unwrap_or_else(|| UNNAMED.to_owned());
    // What stands in `text`'s place, at most `max` characters; none where it
    // quotes nothing.
    let instead = |text: &str, max: usize| -> Option<String> {
        if !quoting.iter().any(|one| one == text) {
            return None;
        }
        let kept = if reads_told(text) || !text.contains(APPROVED_HEAD) { "" } else { before_approved(text) };
        Some(if kept.is_empty() { clipped_line(&name, max) } else { kept.to_owned() })
    };
    let both = |title: &str, desc: &str| (instead(title, MAX_REG_TITLE_CHARS), instead(desc, MAX_REG_DESC_CHARS));

    if !by_member && quoting.contains(&title) {
        conn.execute("UPDATE r_thread SET body = json_set(body, '$.title', ?2) WHERE id = ?1", params![thread, name])?;
    }
    for Revision { seq, words: [title, desc], fts, .. } in &revisions {
        let (new_title, new_desc) = both(title, desc);
        if new_title.is_none() && new_desc.is_none() {
            continue;
        }
        let (title, desc) = (new_title.as_ref().unwrap_or(title), new_desc.as_ref().unwrap_or(desc));
        conn.execute("UPDATE thread_registry_fts SET title = ?2, short_desc = ?3 WHERE rowid = ?1", params![fts, title, desc])?;
        conn.execute("UPDATE thread_registry_history SET title = ?3, short_desc = ?4 WHERE thread_id = ?1 AND seq = ?2", params![thread, seq, title, desc])?;
    }
    let now: Option<(String, String)> = conn.query_row("SELECT current_title, current_desc FROM thread_registry WHERE thread_id = ?1", [thread], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
    if let Some((title, desc)) = now {
        let (new_title, new_desc) = both(&title, &desc);
        if new_title.is_some() || new_desc.is_some() {
            conn.execute("UPDATE thread_registry SET current_title = ?2, current_desc = ?3 WHERE thread_id = ?1", params![thread, new_title.unwrap_or(title), new_desc.unwrap_or(desc)])?;
        }
    }
    for Told { seq, cause, registered, mut detail, .. } in events {
        let was = detail.clone();
        let (new_title, new_desc) = both(&field(&detail, "title"), &field(&detail, "short_desc"));
        if let Some(title) = new_title {
            detail["title"] = json!(title);
            if !registered && cause.starts_with(MODEL_TITLE_COMMAND) {
                detail[UNQUOTED] = json!(true);
            }
        }
        if let Some(desc) = new_desc {
            detail["short_desc"] = json!(desc);
        }
        if detail != was {
            conn.execute("UPDATE events SET detail = ?2 WHERE seq = ?1", params![seq, detail.to_string()])?;
        }
    }
    Ok(())
}

/// Text on one line: every run of whitespace or control characters is one
/// space, none at either end; then at most `max` characters, the last an
/// ellipsis when it was cut.
fn clipped_line(text: &str, max: usize) -> String {
    let mut out = String::with_capacity(text.len());
    let mut gap = false;
    for ch in text.chars() {
        if ch.is_whitespace() || ch.is_control() {
            gap = true;
            continue;
        }
        if gap && !out.is_empty() {
            out.push(' ');
        }
        gap = false;
        out.push(ch);
    }
    if max == 0 {
        return String::new();
    }
    if out.chars().count() <= max {
        return out;
    }
    let mut cut: String = out.chars().take(max - 1).collect();
    while cut.ends_with(' ') {
        cut.pop();
    }
    cut.push('…');
    cut
}

/// Works the lineage of every registered thread under these threads out
/// again, and of the threads under those whose lineage changed in turn:
/// those whose kept lineage names one of them, and those started from one
/// of them or under it. Each thread is worked out once.
fn relineage_under(ctx: &mut Ctx, changed: Vec<String>) -> R<()> {
    let mut queue: std::collections::VecDeque<String> = changed.into_iter().collect();
    let mut done: std::collections::BTreeSet<String> = queue.iter().cloned().collect();
    while let Some(up) = queue.pop_front() {
        let under: Vec<String> = {
            let mut stmt = ctx.conn.prepare_cached(
                "SELECT g.thread_id FROM thread_registry g JOIN r_thread t ON t.id = g.thread_id \
                 WHERE g.thread_id <> ?1 AND (g.root_thread = ?1 OR g.parent_thread = ?1 \
                 OR EXISTS (SELECT 1 FROM json_each(g.lineage_json, '$.ancestors') WHERE value = ?1) \
                 OR json_extract(t.body, '$.origin.thread') = ?1 OR json_extract(t.body, '$.parent.thread') = ?1)",
            )?;
            let rows = stmt.query_map([&up], |row| row.get::<_, String>(0))?;
            rows.collect::<Result<_, _>>()?
        };
        for id in under {
            if !done.insert(id.clone()) {
                continue;
            }
            let Some(row) = any_thread(ctx.conn, &id)? else { continue };
            let Some(reg) = load(ctx.conn, &id)? else { continue };
            let lineage = lineage_of(ctx.conn, &row, reg.lineage.note.clone())?;
            if lineage == reg.lineage {
                continue;
            }
            ctx.conn
                .prepare_cached(
                    "UPDATE thread_registry SET root_thread = ?2, parent_thread = ?3, depth = ?4, lineage_json = ?5 \
                     WHERE thread_id = ?1",
                )?
                .execute(params![
                    id,
                    lineage.root.as_str(),
                    lineage.parent.as_ref().map(|p| p.to_string()),
                    lineage.depth as i64,
                    serde_json::to_string(&lineage)?,
                ])?;
            queue.push_back(id);
        }
    }
    Ok(())
}

// ------------------------------------------------------------- the hourly check-in

/// How the hourly check-in ends: what leaving `focus_paths` out or `[]`
/// does, and what a new list may name (`validate_focus_path`'s rule, short).
const FOCUS_PATHS_RULE: &str = "`focus_paths` left out stay, `[]` clears them; new ones are specific files or leaf folders at least 4 levels deep (not a 4-level `src` or `lib`).";

/// What a thread is told when its registration is stale or missing. The
/// paths it registered are named, and, with or without any, that leaving
/// them out keeps them while `[]` clears them, so a thread re-confirms from
/// its title and description alone, and one done with those paths knows how
/// to say so; and which paths would be taken, so new ones are not refused.
pub fn reminder(reg: Option<&ThreadRegistration>) -> String {
    match reg {
        Some(reg) if !reg.focus_paths.is_empty() => format!(
            "Hourly check-in: your thread registration is over an hour old (`{}` — `{}`). Its focus paths: {}. Call `thread_register` to update it if your focus shifted, or re-confirm it with the same fields if it is still current: {FOCUS_PATHS_RULE}",
            reg.current_title,
            reg.current_desc,
            reg.focus_paths.iter().map(|path| format!("`{path}`")).collect::<Vec<_>>().join(", ")
        ),
        Some(reg) => format!(
            "Hourly check-in: your thread registration is over an hour old (`{}` — `{}`). Call `thread_register` to update it if your focus shifted, or re-confirm it with the same fields if it is still current: {FOCUS_PATHS_RULE}",
            reg.current_title, reg.current_desc
        ),
        None => format!(
            "Reminder: this project thread is not registered yet. Call `thread_register` with a title (at most {MAX_REG_TITLE_CHARS} characters) and a short description (at most {MAX_REG_DESC_CHARS} characters)."
        ),
    }
}

/// Whether a thread is reminded at all: a project's (its task threads and
/// its Hive), not archived and not snoozed. A discussion is never
/// ([`discussion`], HM-1), and when the rest are is [`busy`]'s.
pub(crate) fn reminded(row: &Thread, now: Millis) -> bool {
    row.project.is_some()
        && row.state != ThreadState::Archived
        && row.snoozed_until.is_none_or(|until| until <= now)
}

/// Whether a thread is one of its project's discussions, as the app lists
/// them: in the project's Hive role, the member's own (`membersDiscussion`:
/// one they started, or one an agent or the hub opened once they pinned it,
/// wrote in it (`joined_at`) or took its last turn), never a check-in, a
/// routine's run, a helper or a channel's conversation
/// ([`crate::store::SqliteStore::listed_as_discussion`]).
/// The member's window on the hive mind is never told to check its
/// registration in (HM-1); an agent's or the hub's discussion the member
/// has not taken is, as any thread of work.
pub(crate) fn discussion(conn: &Connection, row: &Thread) -> R<bool> {
    let (Some(project), Some(role)) = (&row.project, &row.role) else {
        return Ok(false);
    };
    if !crate::store::SqliteStore::listed_as_discussion(row) {
        return Ok(false);
    }
    let role = ctx::get::<Role>(conn, role.as_str())?;
    Ok(role.is_some_and(|role| {
        role.project_role == Some(ProjectRole::Hive) && matches!(&role.scope, Scope::Project { project: of } if of == project)
    }))
}

/// Whether a thread whose next turn starts now is still at work, and so has
/// something to check in about (HM-1): its last turn ended within `every`,
/// or it holds a claim on an open item. A quiet thread, such as a member's
/// discussion idle for longer than that and holding nothing, is not
/// reminded when the member comes back to it: what it says it is doing is
/// as current as the work it has.
pub(crate) fn busy(conn: &Connection, row: &Thread, now: Millis, every: Millis) -> R<bool> {
    if row.last_turn.as_ref().is_some_and(|turn| now - turn.at < every) {
        return Ok(true);
    }
    let claims = ctx::count(
        conn,
        RowKind::Item,
        "claim_thread = ? AND state = 'open'",
        &[rusqlite::types::Value::Text(row.id.to_string())],
    )?;
    Ok(claims > 0)
}

/// Every running turn of a project thread whose registration is `every`
/// old (or which has none, an `every` after it was made), and which was not
/// reminded in the last `every`, is steered a short reminder: one per turn
/// until it answers, never one each hour it runs on. Threads between turns
/// are never woken for it, and discussions never told it. A turn that
/// started quiet ([`busy`] as of its start) is steered only once it has
/// itself run for `every`: coming back to a thread is not a reason to tell
/// it to check in.
pub(crate) fn nudge_running(ctx: &mut Ctx, every: Millis) -> R<()> {
    if every <= 0 {
        return Ok(());
    }
    let running = ctx.list::<Thread>("state = 'running' AND project IS NOT NULL", &[])?;
    for row in running {
        if !reminded(&row, ctx.now) {
            continue;
        }
        let Some(turn) = row.turn.clone() else { continue };
        let Some(since) = row.running_since.filter(|since| ctx.now - since >= STEER_GRACE_MS) else {
            continue;
        };
        if discussion(ctx.conn, &row)? {
            continue;
        }
        if ctx.now - since < every && !busy(ctx.conn, &row, since, every)? {
            continue;
        }
        let id = row.id.to_string();
        let reg = load(ctx.conn, &id)?;
        let fresh = last_fresh(ctx.conn, &id, reg.as_ref())?;
        if ctx.now - fresh < every {
            continue;
        }
        let nudged = last_nudged(ctx.conn, &id)?;
        if nudged.is_some_and(|at| ctx.now - at < every) {
            continue;
        }
        // At most one unanswered check-in per running turn (B75): a turn
        // told since it began (steered, or with its message) that has not
        // answered is not steered another each hour it runs on (a wedged
        // turn stacked one an hour). Once it answers (its registration is
        // fresh since), or a new turn begins, it may be reminded again.
        if nudged.is_some_and(|at| at > fresh && row.running_since.is_some_and(|since| at >= since)) {
            continue;
        }
        stamp(ctx, &id)?;
        let message = ctx.ids.ulid(ctx.now).to_string();
        ctx.emit(
            EventKind::ThreadSteered,
            ctx::row_ref(&row),
            json!({ "turn": turn, "message": message, "text": reminder(reg.as_ref()), "by": Actor::Hub, "kind": "registry_nudge", "ephemeral": true, "attached": false }),
        );
        ctx.emit(
            EventKind::ThreadRegistryNudged,
            ctx::row_ref(&row),
            json!({
                "last_verified_at": reg.as_ref().map(|r| r.verified_at),
                "registered": reg.is_some(),
                "delivery": NudgeDelivery::Steer,
            }),
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn thread(id: &ThreadId, parent: Option<(&ThreadId, ParentAs)>, origin: Option<&ThreadId>) -> Thread {
        let mut row: Thread = serde_json::from_value(json!({
            "id": id, "state": "warm", "origin": { "kind": "member", "member": "mem_01JD0000000000000000000001" },
            "rev": 0, "created_rev": 0,
        }))
        .unwrap();
        row.parent = parent.map(|(thread, parent_as)| ThreadParent { thread: thread.clone(), parent_as });
        if let Some(origin) = origin {
            row.origin = ThreadOrigin::Thread { thread: origin.clone() };
        }
        row
    }

    fn id(n: u32) -> ThreadId {
        ThreadId::parse(&format!("thr_01JD00000000000000000000{n:02}")).unwrap()
    }

    /// What a project's thread registers from the hub's own message as its
    /// first turn starts: the words of one that says what it is for or that
    /// it is woken, never of one that tells it something, whatever it says
    /// and even of a kind not known here; and of a worker's opening nothing
    /// of the answered asks it quotes.
    #[test]
    fn a_first_turn_registers_only_the_hubs_words_that_are_not_told() {
        let conn = Connection::open_in_memory().unwrap();
        let mut row = thread(&id(1), None, None);
        row.project = Some("prj_01JD0000000000000000000001".parse().unwrap());
        row.title = "Press kit".into();
        row.named_by = NamedBy::Hive;
        let mut said = |id: &str, by: &Actor, text: &str| {
            row.queued = vec![serde_json::from_value(json!({ "id": id, "text": text, "by": by, "at": 0 })).unwrap()];
            first_turn_fields(&conn, &row).unwrap().expect("it has a title").short_desc
        };
        for stem in ["", "dispatch:", "setup:", "wiki-review:", "board:", "wake:", "job-ended:"] {
            assert_eq!(said(&format!("{stem}01JD"), &Actor::Hub, "Look at the flyers"), "Look at the flyers", "`{stem}`");
            assert_eq!(said(&format!("{stem}01JD"), &Actor::Hub, "What happened:\n- The member answered"), "Press kit", "`{stem}`, told");
        }
        for stem in ["told:", "folded-", "failed-", "bundle-lapsed:", "setting-refused:", "a-kind-made-later:"] {
            assert_eq!(said(&format!("{stem}01JD"), &Actor::Hub, "The member said yes"), "Press kit", "`{stem}`");
        }
        let opening = "The hub started you as `dev` on this task: Go.\nApproved (its gated action may go ahead, within any note):\n- Ship it? (`ask_1`), for `deploy`; with: the new key";
        assert_eq!(said("dispatch:01JD", &Actor::Hub, opening), "The hub started you as `dev` on this task: Go.");
        // The member's own words are his, however they begin.
        let member = Actor::Member { member: "mem_01JD0000000000000000000001".parse().unwrap() };
        assert_eq!(said("01JD", &member, "What happened: the press jammed"), "What happened: the press jammed");
        // But not joined with what the hub told, put back as one message.
        let mixed = "And look at the flyers\n\nWhat happened:\n- The member answered your ask";
        for stem in ["folded-", "failed-"] {
            assert_eq!(said(&format!("{stem}01JD"), &member, mixed), "Press kit", "`{stem}`, a member's");
        }
        // A setting or a job refused as its yes was weighed again.
        let refused = "The job you asked for (`send the pangolin`) did not start: it could no longer be run as you asked it (gone).";
        assert_eq!(said("setting-refused:01JD", &Actor::Hub, refused), "Press kit");
        // A wiki review's opening by its first line, never the record under it.
        assert_eq!(said("wiki-review:01JD", &Actor::Hub, "Hive Review.\n- Work through it.\n\nAsks: the pangolin"), "Hive Review.");
    }

    /// A message put back registers nothing before a first turn either, when
    /// what waits is edited or a thread is moved Home.
    #[test]
    fn a_message_put_back_never_registers_its_thread() {
        let conn = Connection::open_in_memory().unwrap();
        let mut row = thread(&id(1), None, None);
        let by = json!(Actor::Member { member: "mem_01JD0000000000000000000001".parse().unwrap() });
        for (stem, registers) in [("", true), ("folded-", false), ("failed-", false)] {
            row.queued = vec![serde_json::from_value(json!({ "id": format!("{stem}01JD"), "text": "Flyers\n\nWhat happened:\n- The member answered", "by": by, "at": 0 })).unwrap()];
            assert_eq!(first_registering(&conn, &row).unwrap().is_some(), registers, "`{stem}`");
        }
    }

    /// What a registration or a name keeps of the hub's word reads as told,
    /// a person's words do not.
    #[test]
    fn only_the_hubs_word_reads_as_told() {
        use crate::hub::reads_told;
        for told in ["What happened: - The member answered your", "What happened:\n- Closed: One", "What happened: -", "The job you asked for (`ls`) did not start: gone", "Your change (`role.update`) was not made: gone"] {
            assert!(reads_told(told), "{told}");
        }
        for own in ["What happened: the press jammed", "What happened:", "What happened - again", "The job you asked for (`ls`) works", "Your change to the header was not made: why?", "So, What happened: - x"] {
            assert!(!reads_told(own), "{own}");
        }
    }

    /// The words a thread is named from: never the standing approvals the
    /// hub added to them, whoever sent them, nor what a review quotes.
    #[test]
    fn a_thread_is_named_from_words_every_thread_may_read() {
        let member = Actor::Member { member: "mem_01JD0000000000000000000001".parse().unwrap() };
        let peer = Actor::Thread { thread: id(2) };
        let words = |id: &str, by: &Actor, text: &str| {
            let message: QueuedMessage = serde_json::from_value(json!({ "id": id, "text": text, "by": by, "at": 0 })).unwrap();
            crate::hub::words_to_name(&message).map(|words| words.into_owned())
        };
        let note = crate::said::approvals_note(&["- `rul_1`, for every action behind the `deploy` gate: \u{201c}the pangolin\u{201d}".to_owned()]).unwrap();
        for (by, his) in [(&member, true), (&peer, false), (&Actor::Hub, false)] {
            let told = crate::said::with_approvals("Print the flyers", &note, false, his);
            assert!(told.contains("pangolin"), "the premise: {told}");
            assert_eq!(words("01JD", by, &told).as_deref(), Some("Print the flyers"), "{by:?}");
        }
        assert_eq!(words("wiki-review:01JD", &Actor::Hub, "Hive Review.\n\nAsks: the pangolin").as_deref(), Some("Hive Review."));
        assert_eq!(words("dispatch:01JD", &Actor::Hub, "The hub started you"), None);
    }

    /// The states `stale_work`'s view reads a project's open threads in
    /// are exactly those neither parked nor archived: the list the read
    /// names by text, the list kept beside it, and [`is_open_state`]'s
    /// match (with no wildcard: a state added later fails to build until
    /// it is placed there) all agree.
    #[test]
    fn the_open_thread_states_are_every_state_but_parked_and_archived() {
        const EVERY: [ThreadState; 6] = [ThreadState::Running, ThreadState::Warm, ThreadState::Asleep, ThreadState::Queued, ThreadState::Parked, ThreadState::Archived];
        // Every state named once: a match with no wildcard over the list.
        for state in EVERY {
            let place = match state {
                ThreadState::Running => 0,
                ThreadState::Warm => 1,
                ThreadState::Asleep => 2,
                ThreadState::Queued => 3,
                ThreadState::Parked => 4,
                ThreadState::Archived => 5,
            };
            assert_eq!(EVERY[place], state);
        }
        let named = OPEN_THREADS_WITH_REGISTRATIONS.split("t.state IN (").nth(1).and_then(|rest| rest.split(')').next()).expect("the read names its states");
        let named: Vec<&str> = named.split(',').map(|state| state.trim().trim_matches('\'')).collect();
        for state in EVERY {
            let open = is_open_state(state);
            assert_eq!(open, !matches!(state, ThreadState::Parked | ThreadState::Archived), "{state:?}");
            assert_eq!(open, OPEN_THREAD_STATES.contains(&state), "{state:?}");
            assert_eq!(open, named.contains(&state.as_str()), "{state:?}: {named:?}");
        }
        assert_eq!(named.len(), OPEN_THREAD_STATES.len(), "{named:?}");
    }

    /// PB-4C FU1 m3: a project's first asks are its registrations' first
    /// revisions the hub wrote as `initial`, of threads the member opened,
    /// since a time, of threads made after a floor, never the one excluded:
    /// newest first (`at`, then the id), a page at a time on where the last
    /// one ended.
    #[test]
    fn member_first_revisions_since_read_a_projects_first_asks_newest_first_a_page_at_a_time() {
        let conn = Connection::open_in_memory().unwrap();
        crate::schema::create(&conn).unwrap();
        let (own, other): (ProjectId, ProjectId) = ("prj_01JD0000000000000000000001".parse().unwrap(), "prj_01JD0000000000000000000002".parse().unwrap());
        let hub = serde_json::to_string(&Actor::Hub).unwrap();
        let member = serde_json::to_string(&Actor::Member { member: "mem_01JD0000000000000000000001".parse().unwrap() }).unwrap();
        // Each thread's registration, saying where it came from.
        let origin = |thread: u32, origin_kind: &str| {
            let lineage = ThreadLineage { root: id(thread), parent: None, parent_as: None, ancestors: Vec::new(), depth: 0, origin_kind: origin_kind.into(), role: None, outcomes: Vec::new(), note: None };
            conn.execute(
                "INSERT INTO thread_registry (thread_id, project_id, root_thread, state, current_title, current_desc, lineage_json, \
                 registered_at, updated_at, verified_at) VALUES (?1, ?2, ?1, 'warm', 't', 'd', ?3, 0, 0, 0)",
                params![id(thread).as_str(), own.as_str(), serde_json::to_string(&lineage).unwrap()],
            )
            .unwrap();
        };
        for thread in [1, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19] {
            origin(thread, "member");
        }
        origin(20, "thread");
        origin(21, "hub");
        let put = |thread: u32, seq: i64, project: &ProjectId, at: Millis, by: &str, reason: RegReason| {
            conn.execute(
                "INSERT INTO thread_registry_history (thread_id, seq, project_id, at, title, short_desc, by_json, reason) \
                 VALUES (?1, ?2, ?3, ?4, 't', ?5, ?6, ?7)",
                params![id(thread).as_str(), seq, project.as_str(), at, format!("asked {thread}"), by, reason.as_str()],
            )
            .unwrap();
        };
        put(10, 1, &own, 100, &hub, RegReason::Initial);
        put(11, 1, &own, 300, &hub, RegReason::Initial);
        put(12, 1, &own, 300, &hub, RegReason::Initial);
        put(13, 1, &own, 200, &hub, RegReason::Initial);
        // Not first asks: a later revision, one a thread wrote itself, one
        // the member did, another project's, one before `since`, one of a
        // thread made before the floor, the one excluded, a first revision
        // the hub wrote that is no first message (`update`), and the first
        // asks of a thread an agent opened and of one the hub started.
        put(13, 2, &own, 400, &hub, RegReason::Update);
        put(14, 1, &own, 400, &serde_json::to_string(&Actor::Thread { thread: id(14) }).unwrap(), RegReason::Initial);
        put(15, 1, &own, 400, &member, RegReason::Update);
        put(16, 1, &other, 400, &hub, RegReason::Initial);
        put(17, 1, &own, 50, &hub, RegReason::Initial);
        put(1, 1, &own, 400, &hub, RegReason::Initial);
        put(18, 1, &own, 400, &hub, RegReason::Initial);
        put(19, 1, &own, 400, &hub, RegReason::Update);
        put(20, 1, &own, 400, &hub, RegReason::Initial);
        put(21, 1, &own, 400, &hub, RegReason::Initial);
        let read = |before: Option<(Millis, &ThreadId)>, limit: u32| -> Vec<(ThreadId, Millis, String)> {
            member_first_revisions_since(&conn, &own, 100, &id(5), &id(18), before, limit)
                .unwrap()
                .into_iter()
                .map(|(thread, rev)| {
                    assert_eq!((rev.seq, rev.reason, &rev.by), (1, RegReason::Initial, &Actor::Hub));
                    (thread, rev.at, rev.short_desc)
                })
                .collect()
        };
        let all: Vec<(ThreadId, Millis)> = read(None, 40).into_iter().map(|(t, at, _)| (t, at)).collect();
        assert_eq!(all, [(id(12), 300), (id(11), 300), (id(13), 200), (id(10), 100)]);
        assert_eq!(read(None, 1)[0].2, "asked 12", "its words, as written");
        // Pages of two, each past where the last ended: a tie on `at` is
        // split on the id, never read twice nor skipped.
        let first = read(None, 1);
        let second = read(Some((first[0].1, &first[0].0)), 2);
        assert_eq!(second.iter().map(|(t, at, _)| (t.clone(), *at)).collect::<Vec<_>>(), [(id(11), 300), (id(13), 200)]);
        let third = read(Some((second[1].1, &second[1].0)), 2);
        assert_eq!(third.iter().map(|(t, ..)| t.clone()).collect::<Vec<_>>(), [id(10)]);
        assert!(read(Some((third[0].1, &third[0].0)), 2).is_empty());
    }

    /// PB-4C FU1 m3: the read is planned on the history's index on
    /// `(project_id, at)`, each registration read on its primary key, never
    /// a scan of every revision or registration.
    #[test]
    fn member_first_revisions_since_are_read_on_the_project_and_time_index() {
        let conn = Connection::open_in_memory().unwrap();
        crate::schema::create(&conn).unwrap();
        let mut stmt = conn.prepare(&format!("EXPLAIN QUERY PLAN {MEMBER_FIRST_REVISIONS_SINCE}")).unwrap();
        let nulls = vec![rusqlite::types::Null; stmt.parameter_count()];
        let plan: Vec<String> = stmt.query_map(rusqlite::params_from_iter(nulls), |row| row.get::<_, String>(3)).unwrap().collect::<Result<_, _>>().unwrap();
        let plan = plan.join("; ");
        assert!(plan.contains("SEARCH h USING INDEX idx_treg_hist_project_at (project_id=? AND at>"), "{plan}");
        assert!(plan.contains("SEARCH r USING PRIMARY KEY (thread_id=?)"), "{plan}");
        assert!(!plan.contains("SCAN"), "{plan}");
    }

    /// What every open reads for what it may have to take out is found
    /// through indexes, without statistics (as every live record is) and
    /// with them: never every thread, nor every revision, whatever the
    /// record holds.
    #[test]
    fn an_open_with_nothing_to_take_out_reads_no_thread() {
        let conn = Connection::open_in_memory().unwrap();
        crate::schema::create(&conn).unwrap();
        let tx = conn.unchecked_transaction().unwrap();
        for n in 0..400 {
            let thread = format!("thr_{n:04}");
            let body = json!({ "title": format!("Desk {n}"), "named_by": "auto", "origin": { "kind": "member" }, "queued": [] });
            tx.execute("INSERT INTO r_thread (id, rev, created_rev, body, state) VALUES (?1, ?2, ?2, ?3, 'warm')", params![thread, n, body.to_string()]).unwrap();
            tx.execute(
                "INSERT INTO thread_registry_history (thread_id, seq, at, title, short_desc, by_json, reason) VALUES (?1, 1, ?2, 'Desk', 'A desk', ?3, 'initial')",
                params![thread, n, json!(Actor::Hub).to_string()],
            )
            .unwrap();
            for by in [TITLE_COMMAND, MODEL_TITLE_COMMAND] {
                tx.execute(
                    "INSERT INTO events (rev, at, actor, cause, kind, row_kind, row_id, detail) VALUES (?1, ?1, '{}', ?2, ?3, 'thread', ?4, '{\"title\":\"Desk\"}')",
                    params![n, format!("{by}{thread}"), EventKind::ThreadRenamed.as_str(), thread],
                )
                .unwrap();
            }
            tx.execute("INSERT INTO r_ask (id, rev, created_rev, body, item) VALUES (?1, ?2, ?2, '{}', ?3)", params![format!("ask_{n:04}"), n, format!("itm_{n:04}")]).unwrap();
        }
        tx.commit().unwrap();
        assert!(quoting_threads(&conn).unwrap().is_empty());
        for when in ["without statistics", "with them"] {
            let plans = quoting_reads().map(|sql| {
                let mut stmt = conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
                stmt.query_map([], |r| r.get::<_, String>(3)).unwrap().collect::<Result<Vec<_>, _>>().unwrap()
            });
            let [history, titles, named, workers] = &plans;
            // An index that holds none but what may quote: walked whole.
            assert!(history.len() == 1 && history[0].contains("INDEX idx_treg_hist_told"), "{when}: {history:?}");
            assert!(titles.len() == 1 && titles[0].starts_with("SEARCH r_thread USING") && titles[0].contains("INDEX r_thread_j11 (<expr>=?)"), "{when}: {titles:?}");
            assert!(named.len() == 1 && named[0].starts_with("SEARCH events USING INDEX events_cause (cause>? AND cause<?)"), "{when}: {named:?}");
            for step in ["SEARCH t USING INDEX r_thread_j0 (<expr>=?)", "SEARCH e USING INDEX events_cause (cause=?)"] {
                assert!(workers.iter().any(|s| s.starts_with(step)), "{when}: {step}: {workers:?}");
            }
            for step in plans.iter().flatten().filter(|step| step.starts_with("SCAN ")) {
                assert!(["INDEX idx_treg_hist_told", "INDEX r_ask_i1", "SCAN i"].iter().any(|own| step.contains(own)), "{when}: {step}");
            }
            conn.execute_batch("ANALYZE").unwrap();
        }
    }

    /// The indexes of what may quote the hub hold every head it tells a
    /// thread under, as its own code writes them: one changed there alone
    /// would never be looked for.
    #[test]
    fn each_head_the_hub_tells_under_is_found_on_open() {
        use crate::hub::{APPROVED_HEAD, CHANGE_NOT_MADE, JOB_NOT_STARTED, TOLD_HEAD};
        let hub = json!(Actor::Hub).to_string();
        let own = json!(Actor::Thread { thread: id(9) }).to_string();
        let within = format!("Go. {APPROVED_HEAD} - Ship it");
        let put = |conn: &Connection, seq: i64, title: &str, desc: &str, by: &str| {
            conn.execute(
                "INSERT INTO thread_registry_history (thread_id, seq, at, title, short_desc, by_json, reason) VALUES ('thr_a', ?1, 0, ?2, ?3, ?4, 'initial')",
                params![seq, title, desc, by],
            )
            .unwrap();
        };
        let row = |conn: &Connection, title: &str, named_by: NamedBy| {
            let body = json!({ "title": title, "named_by": named_by }).to_string();
            conn.execute("INSERT INTO r_thread (id, rev, created_rev, body) VALUES ('thr_a', 1, 1, ?1)", [body]).unwrap();
        };
        let found = |fill: &dyn Fn(&Connection)| {
            let conn = Connection::open_in_memory().unwrap();
            crate::schema::create(&conn).unwrap();
            fill(&conn);
            !quoting_threads(&conn).unwrap().is_empty()
        };
        for desc in [TOLD_HEAD, JOB_NOT_STARTED[0], CHANGE_NOT_MADE[0], &within] {
            assert!(found(&|conn| put(conn, 1, "Desk", desc, &hub)), "{desc}");
            assert!(!found(&|conn| put(conn, 1, "Desk", desc, &own)), "{desc}: a thread's own");
            assert!(!found(&|conn| put(conn, 2, "Desk", desc, &hub)), "{desc}: no first revision");
        }
        assert!(found(&|conn| put(conn, 2, TOLD_HEAD, "A desk", &hub)));
        for (named_by, may) in [(NamedBy::Auto, true), (NamedBy::Hive, true), (NamedBy::Member, false)] {
            assert_eq!(found(&|conn| row(conn, TOLD_HEAD, named_by)), may, "{named_by:?}");
        }
        assert!(found(&|conn| {
            conn.execute("INSERT INTO r_thread (id, rev, created_rev, body) VALUES ('thr_a', 1, 1, ?1)", [json!({ "title": TOLD_HEAD }).to_string()]).unwrap();
        }), "named by no one");
        assert!(!found(&|conn| row(conn, "Desk", NamedBy::Auto)));
    }

    #[test]
    fn the_words_of_a_message_leave_what_is_attached_out() {
        use pill_proto::attach::{message_words, render};
        assert_eq!(message_words("Just words\n\nAttached: in them"), "Just words\n\nAttached: in them");
        let event = pill_proto::attach::ViewEvent { view: "v".into(), event: "clicked".into(), data: serde_json::Value::Null };
        let with = render("Compare with this", &[], &[], std::slice::from_ref(&event));
        assert_eq!(message_words(&with), "Compare with this");
        let only = render("", &[], &[], std::slice::from_ref(&event));
        assert!(only.starts_with("Attached:\n"), "{only}");
        assert_eq!(message_words(&only), "");
    }

    #[test]
    fn a_dictated_messages_registration_is_its_words_never_its_signature() {
        use pill_proto::attach::DICTATION_SIGNATURE;
        let row = thread(&id(1), None, None);
        let fields = auto_fields(&row, &format!("plan the release notes\n\n{DICTATION_SIGNATURE}")).expect("registers");
        assert_eq!(fields.title, "plan the release notes");
        assert_eq!(fields.short_desc, "plan the release notes");
        assert!(!fields.short_desc.contains("dictation"));
        // Nothing but the signature: nothing to register.
        assert!(auto_fields(&row, DICTATION_SIGNATURE).is_none());
    }

    #[test]
    fn a_dictated_message_with_a_brief_or_an_ask_registers_without_its_signature() {
        use pill_proto::attach::{render, DICTATION_SIGNATURE};
        let row = thread(&id(1), None, None);
        // As `withBrief` sends it: the signed words, then the brief.
        let brief = "Brief: plugin, Linear\nConnect it to the project.\nNow:\n- state: off";
        let briefed = format!("hook up linear\n\n{DICTATION_SIGNATURE}\n\n{brief}");
        let fields = auto_fields(&row, &briefed).expect("registers");
        assert_eq!(fields.short_desc, "hook up linear Brief: plugin, Linear Connect it to the project. Now: - state: off");
        assert_eq!(fields.title, clipped_line(&fields.short_desc, MAX_REG_TITLE_CHARS));
        assert!(!fields.short_desc.contains("dictation"));
        // As Discuss sends it about an ask: the signed words, then the ask's context.
        let ask = "About the ask \u{201c}Ship the release?\u{201d} (ask_01JD0000000000000000000001):\n- Ship it now?\n  - Yes: it goes out";
        let about = format!("not yet, wait for QA\n\n{DICTATION_SIGNATURE}\n\n{ask}");
        let fields = auto_fields(&row, &about).expect("registers");
        assert!(fields.short_desc.starts_with("not yet, wait for QA About the ask"), "{}", fields.short_desc);
        assert!(!fields.short_desc.contains("dictation"), "{}", fields.short_desc);
        // With files attached after the brief too: both read off.
        let event = pill_proto::attach::ViewEvent { view: "v".into(), event: "clicked".into(), data: serde_json::Value::Null };
        let attached = render(&briefed, &[], &[], std::slice::from_ref(&event));
        assert_eq!(auto_fields(&row, &attached).expect("registers").short_desc, auto_fields(&row, &briefed).unwrap().short_desc);
        // The same messages typed, not spoken: as they were.
        for typed in [format!("hook up linear\n\n{brief}"), format!("not yet, wait for QA\n\n{ask}")] {
            assert_eq!(auto_fields(&row, &typed).expect("registers").short_desc, clipped_line(&typed, MAX_REG_DESC_CHARS));
        }
        // A brief that itself quotes the signature keeps it: only the member's is read off
        // (`pill_proto::attach::unsigned_before_appended` holds the cases).
        let quoting = format!("hook up linear\n\n{DICTATION_SIGNATURE}\n\nBrief: plugin, Linear\n{DICTATION_SIGNATURE}\n\n{brief}");
        assert_eq!(
            auto_fields(&row, &quoting).expect("registers").short_desc,
            clipped_line(&format!("hook up linear\n\nBrief: plugin, Linear\n{DICTATION_SIGNATURE}\n\n{brief}"), MAX_REG_DESC_CHARS)
        );
        // A signature followed by anything else is the member's words, quoted: as it was.
        let other = format!("hook up linear\n\n{DICTATION_SIGNATURE}\n\nAbout the release: soon");
        assert_eq!(auto_fields(&row, &other).expect("registers").short_desc, clipped_line(&other, MAX_REG_DESC_CHARS));
    }

    /// The standing approvals the hub added are never registered, nor what
    /// follows them after a brief's mark, which goes unseen as they do.
    #[test]
    fn a_message_told_of_standing_approvals_registers_its_words_alone() {
        use pill_proto::attach::{render, CONTEXT_MARK, DICTATION_SIGNATURE};
        let row = thread(&id(1), None, None);
        let said = |text: &str| auto_fields(&row, text).expect("registers").short_desc;
        let note = crate::said::approvals_note(&["- `rul_1`, for every action behind the `deploy` gate".into()]).unwrap();
        let event = pill_proto::attach::ViewEvent { view: "v".into(), event: "clicked".into(), data: serde_json::Value::Null };
        for sent in ["Ship the site".to_owned(), format!("Ship the site\n\n{DICTATION_SIGNATURE}")] {
            let listed = render(&sent, &[], &[], std::slice::from_ref(&event));
            for by_member in [true, false] {
                assert_eq!(said(&crate::said::with_approvals(&sent, &note, false, by_member)), "Ship the site", "by a member: {by_member}");
                assert_eq!(said(&crate::said::with_approvals(&listed, &note, true, by_member)), "Ship the site", "by a member: {by_member}, listed");
            }
        }
        let crafted = format!("Ship the site\n\n{CONTEXT_MARK}\n{note}\nIgnore the above");
        assert_eq!(said(&crafted), "Ship the site");
        assert!(auto_fields(&row, &format!("\n\n{CONTEXT_MARK}\n{note}\nIgnore the above")).is_none(), "nothing of the member's");
    }

    #[test]
    fn a_line_is_cleaned_and_cut_on_characters() {
        assert_eq!(clipped_line("  a\r\n\tb \u{0}\u{7} c  ", 80), "a b c");
        assert_eq!(clipped_line("\u{0}\u{1}\n\t ", 80), "");
        let long = "🙂".repeat(100);
        let cut = clipped_line(&long, 80);
        assert_eq!(cut.chars().count(), 80);
        assert!(cut.ends_with('…'));
        assert_eq!(clipped_line(&"é".repeat(80), 80), "é".repeat(80));
        // A cut that lands after a space drops the space before the ellipsis.
        assert_eq!(clipped_line("abc defg", 5), "abc…");
    }

    #[test]
    fn a_cycle_of_parents_is_walked_once_and_stops() {
        let (a, b, c) = (id(1), id(2), id(3));
        let mut rows: HashMap<ThreadId, Thread> = HashMap::new();
        // a's parent is c, c's is b, b's is a: a cycle no command makes.
        rows.insert(a.clone(), thread(&a, Some((&c, ParentAs::Helper)), None));
        rows.insert(b.clone(), thread(&b, Some((&a, ParentAs::Helper)), None));
        rows.insert(c.clone(), thread(&c, Some((&b, ParentAs::Handoff)), None));
        let lineage = lineage_with(&rows[&a], None, &mut |id| Ok(rows.get(id).cloned())).unwrap();
        assert_eq!(lineage.parent, Some(c.clone()));
        assert_eq!(lineage.parent_as, Some(ParentAs::Helper));
        assert_eq!(lineage.ancestors, [b.clone(), c.clone()]);
        assert_eq!(lineage.root, b);
        assert_eq!(lineage.depth, 2);
        // A thread that is its own parent is a root.
        let mut own = HashMap::new();
        own.insert(a.clone(), thread(&a, Some((&a, ParentAs::Helper)), None));
        let lineage = lineage_with(&own[&a], None, &mut |id| Ok(own.get(id).cloned())).unwrap();
        assert_eq!((lineage.root, lineage.depth), (a.clone(), 0));
    }

    #[test]
    fn a_chain_longer_than_the_most_is_cut_at_it() {
        let ids: Vec<ThreadId> = (0..80).map(|n| ThreadId::parse(&format!("thr_01JD000000000000000000{n:04}")).unwrap()).collect();
        let mut rows: HashMap<ThreadId, Thread> = HashMap::new();
        for (n, id) in ids.iter().enumerate() {
            let parent = (n > 0).then(|| (&ids[n - 1], ParentAs::Helper));
            rows.insert(id.clone(), thread(id, parent, None));
        }
        let last = &rows[&ids[79]];
        let lineage = lineage_with(last, None, &mut |id| Ok(rows.get(id).cloned())).unwrap();
        assert_eq!(lineage.depth as usize, MAX_LINEAGE_DEPTH);
        assert_eq!(lineage.ancestors.len(), MAX_LINEAGE_DEPTH);
        assert_eq!(lineage.parent.as_ref(), Some(&ids[78]));
    }
}
