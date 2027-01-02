//! Auto-settle: quiet discussions and threads the hub settles by itself,
//! once the member turned it on (`workspace.set_auto_settle`, off by
//! default) and a thread has been inactive that long with nothing of its own
//! open or waiting. Swept by the record's tick on its sweep cadence; the
//! settling itself is `run::archive_auto_settled`, which lets go of what
//! the thread holds (claims, its queue place, resource leases) exactly as a
//! manual settle does.
//!
//! A sweep reads the candidates once, with what rules a thread out pushed
//! into SQL, and every guard's table once, into sets of thread ids: never a
//! query per candidate per guard inside the tick's write. Each settle runs
//! under a savepoint, so a thread that cannot be settled leaves nothing
//! half done and takes nothing else of the tick with it; why it could not
//! is logged, once a thread.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Mutex;

use pill_proto::command::*;
use pill_proto::*;
use rusqlite::types::Value as Sql;
use serde_json::json;

use crate::ctx::{self, Ctx, Stop, R};
use crate::schema::table;

use super::run;

/// The open tasks reserved for a thread, each of which holds it: read
/// along the index on a task's reservation
/// (`schema::BOARD_TASK_FOR_THREAD`), the few reserved, never the whole
/// board. A reservation is a thread's id, text: `>= ''` is every text
/// value, and a post that names none (absent or null) held nothing before
/// either. Its caller writes `gone` beside it.
pub(crate) const TASKS_FOR_A_THREAD: &str =
    "json_extract(body, '$.task.for_thread') >= '' AND task_state IN ('waiting', 'ready', 'claimed', 'blocked')";

/// The helpers not archived, of any parent: read along the index on a
/// thread's parent (`schema::THREAD_PARENT`), never every thread.
pub(crate) const HELPERS_NOT_ARCHIVED: &str =
    "json_extract(body, '$.parent.thread') >= '' AND json_extract(body, '$.parent.as') = 'helper' AND state != 'archived'";

/// The most threads one sweep settles, so a large workspace never stalls a
/// tick: the rest are settled by the sweeps after it.
pub(crate) const SETTLED_MOST_PER_SWEEP: usize = 50;

/// What the record's columns and the row's own fields rule out before a
/// thread is read: only warm or asleep threads, not pinned nor kept out by
/// the member (`no_auto_settle`), with nothing queued, no background work, no blocking wait, no helpers waited on (nor
/// an indefinite wait on them) and no
/// question put to it; never a routine's, a channel's, a hidden check-in, a
/// helper, one of the Assistant's or the member's assistant thread (`?2`);
/// in a project, only one with no role or a listed role (`?3`, Hive's and
/// the workspace's); and nothing (its last piece, its fresh window, its
/// snooze, past or to come) newer than the inactivity (`?1`). One with no
/// `last_at` is read and judged by when it was made.
macro_rules! listed_idle {
    () => {
        "state IN ('warm', 'asleep') \
         AND COALESCE(json_extract(body, '$.pinned'), 0) = 0 \
         AND COALESCE(json_extract(body, '$.no_auto_settle'), 0) = 0 \
         AND COALESCE(json_extract(body, '$.holds_work'), 0) = 0 \
         AND json_extract(body, '$.waiting_on') IS NULL \
         AND COALESCE(json_array_length(body, '$.queued'), 0) = 0 \
         AND COALESCE(json_array_length(body, '$.waits_on_helpers'), 0) = 0 \
         AND COALESCE(json_extract(body, '$.helper_wait_indefinite'), 0) = 0 \
         AND COALESCE(json_array_length(body, '$.peer_questions'), 0) = 0 \
         AND COALESCE(json_extract(body, '$.origin.kind'), '') NOT IN ('routine', 'channel') \
         AND COALESCE(json_extract(body, '$.origin.hidden'), 0) = 0 \
         AND COALESCE(json_extract(body, '$.parent.as'), '') != 'helper' \
         AND json_extract(body, '$.assistant') IS NULL \
         AND id != ?2 \
         AND (project IS NULL OR role IS NULL OR role IN (SELECT value FROM json_each(?3)))"
    };
}

/// Auto-settle's sweep: [`listed_idle`], quiet for the inactivity (`?1`).
pub(crate) const CANDIDATES: &str = concat!(
    listed_idle!(),
    " AND MAX(COALESCE(json_extract(body, '$.last_at'), 0), \
     COALESCE(json_extract(body, '$.settle_after_at'), 0), \
     COALESCE(json_extract(body, '$.snoozed_until'), 0)) <= ?1"
);

/// [`CANDIDATES`] without the inactivity, for `threads.settle_idle`: every
/// listed thread not snoozed now (`?1`), however recently it spoke. Its
/// caller adds where (Home, or one project).
pub(crate) const IDLE_NOW: &str = concat!(listed_idle!(), " AND COALESCE(json_extract(body, '$.snoozed_until'), 0) <= ?1");

/// Gives a thread a whole auto-settle window from `now` (brought back,
/// unpinned, let auto-settle again, woken early, moved, its background work ended), never moving
/// `last_at`, which lists show.
pub(crate) fn fresh_window(row: &mut Thread, now: Millis) {
    row.settle_after_at = Some(row.settle_after_at.map_or(now, |before| before.max(now)));
}

/// The hub's sweep: settles every quiet, listed thread with nothing open,
/// at most [`SETTLED_MOST_PER_SWEEP`] at a time, each with its idle helpers.
/// Nothing but the workspace is read while auto-settle is off.
pub(crate) fn sweep(ctx: &mut Ctx) -> R<()> {
    let Some(workspace) = ctx.get::<Workspace>(WORKSPACE_KEY)? else {
        return Ok(());
    };
    let Some(after) = workspace.auto_settle_after_ms else {
        return Ok(());
    };
    let roles = Roles::read(ctx)?;
    let quiet_since = ctx.now.saturating_sub(after);
    let assistant = workspace.assistant_thread.as_ref().map(|t| t.to_string()).unwrap_or_default();
    let listed_roles = serde_json::to_string(&roles.listed()).map_err(Stop::Json)?;
    // Ids only: each is read whole once, just before it is judged.
    let ids = ctx.keys(RowKind::Thread, CANDIDATES, &[Sql::Integer(quiet_since), Sql::Text(assistant), Sql::Text(listed_roles)])?;
    if ids.is_empty() {
        return Ok(());
    }
    let guards = Guards::read(ctx)?;
    let mut settled = 0;
    for id in ids {
        if settled >= SETTLED_MOST_PER_SWEEP {
            break;
        }
        // Read again: settling one thread can change another (a question
        // it asked going back to its asker).
        let Some(row) = ctx.get::<Thread>(&id)? else { continue };
        if !settles(&workspace, &roles, &guards, &row, ctx.now, after) {
            continue;
        }
        let helpers = guards.idle_helpers_under(&id);
        let done = savepoint(ctx, |ctx| {
            run::archive_auto_settled(ctx, row, run::AUTO_SETTLED)?;
            // Its idle helpers, and theirs, go with it: none is ever settled
            // by itself.
            for helper in helpers {
                if let Some(helper) = ctx.get::<Thread>(helper.as_str())? {
                    if matches!(helper.state, ThreadState::Warm | ThreadState::Asleep) {
                        run::archive_auto_settled(ctx, helper, run::AUTO_SETTLED_WITH_PARENT)?;
                    }
                }
            }
            Ok(())
        })?;
        match done {
            Ok(()) => {
                settled += 1;
                failed_before(&id, false);
            }
            // Tried again on the next sweep; said once, not every 5 s.
            Err(stop) => {
                if !failed_before(&id, true) {
                    eprintln!("pill-record: auto-settle could not settle thread {id}, and tries again on each sweep: {}", stop.into_rejected());
                }
            }
        }
    }
    Ok(())
}

/// `threads.settle_idle`: the member's Settle idle threads, now. Every
/// idle, listed thread of one place (Home, or one live project's
/// discussions) that none of auto-settle's guards hold is settled, whatever
/// the workspace's auto-settle says and however recently it spoke, but
/// never one the member named to leave out (`exclude`: the thread open and
/// those with a draft not sent). Each is settled as `thread.archive`
/// settles one, by the member (so it never comes back by itself), under a
/// savepoint of its own; its idle helpers go with it as auto-settle's do
/// ([`run::AUTO_SETTLED_WITH_PARENT`]), so Restore brings them back with
/// it. In a project, a Hive discussion (or one with no role yet) is
/// settled only once it is the member's ([`Thread::members_discussion`],
/// as the app lists Discussions): an agent's discussion the member never
/// joined stays under Agent Activity, untouched. A thread whose idle
/// helper is left out stays too, with that helper. Gives the threads it
/// settled, and each one's title.
pub(crate) fn settle_idle(ctx: &mut Ctx, a: &ThreadsSettleIdle) -> R<Output> {
    ctx.member("threads.settle_idle")?;
    if let Some(project) = &a.project {
        let project: Project = ctx.need(project.as_str())?;
        if project.state == ProjectState::Archived {
            return ctx::conflict("its project is archived");
        }
    }
    let assistant_thread = ctx.get::<Workspace>(WORKSPACE_KEY)?.and_then(|w| w.assistant_thread);
    let roles = Roles::read(ctx)?;
    let assistant = assistant_thread.as_ref().map(|t| t.to_string()).unwrap_or_default();
    let listed_roles = serde_json::to_string(&roles.listed()).map_err(Stop::Json)?;
    let mut params = vec![Sql::Integer(ctx.now), Sql::Text(assistant), Sql::Text(listed_roles)];
    let place = match &a.project {
        Some(project) => {
            params.push(Sql::Text(project.to_string()));
            " AND project = ?4"
        }
        None => " AND project IS NULL",
    };
    let ids = ctx.keys(RowKind::Thread, &format!("{IDLE_NOW}{place}"), &params)?;
    let mut settled = Vec::new();
    let mut titles = BTreeMap::new();
    if ids.is_empty() {
        return Ok(Output::ThreadsSettled { threads: settled, titles });
    }
    let exclude: HashSet<&str> = a.exclude.iter().map(ThreadId::as_str).collect();
    let guards = Guards::read(ctx)?;
    for id in ids {
        if exclude.contains(id.as_str()) {
            continue;
        }
        // Read again: settling one thread can change another.
        let Some(row) = ctx.get::<Thread>(&id)? else { continue };
        if row.project != a.project || !idle(&row, ctx.now) || !listed(assistant_thread.as_ref(), &roles, &row) || guards.hold(&row, ctx.now) {
            continue;
        }
        // A project's Hive discussion an agent opened and the member never
        // joined is the agents' (Agent Activity), not one the member lists.
        if row.project.is_some() && row.role.as_ref().is_none_or(|role| roles.hive.contains(role)) && !row.members_discussion() {
            continue;
        }
        let helpers = guards.idle_helpers_under(&id);
        // A helper left out (open, or with a draft) keeps its parent too:
        // it would go with it otherwise.
        if helpers.iter().any(|helper| exclude.contains(helper.as_str())) {
            continue;
        }
        let thread = row.id.clone();
        let title = row.title.clone();
        let done = savepoint(ctx, |ctx| {
            if matches!(run::thread_archive(ctx, &OnThread { thread: thread.clone() })?, Output::Skipped { .. }) {
                return ctx::conflict("already settled");
            }
            for helper in helpers {
                if let Some(helper) = ctx.get::<Thread>(helper.as_str())? {
                    if matches!(helper.state, ThreadState::Warm | ThreadState::Asleep) {
                        run::archive_auto_settled(ctx, helper, run::AUTO_SETTLED_WITH_PARENT)?;
                    }
                }
            }
            Ok(())
        })?;
        match done {
            Ok(()) => {
                if !title.trim().is_empty() {
                    titles.insert(thread.clone(), title);
                }
                settled.push(thread);
            }
            Err(stop) => eprintln!("pill-record: settle idle threads left thread {id} as it was: {}", stop.into_rejected()),
        }
    }
    Ok(Output::ThreadsSettled { threads: settled, titles })
}

/// The threads whose settle failed, already logged: a thread that cannot
/// be settled is said once, not on every sweep. Thread ids are unique, so
/// one set serves every record the process opens.
static FAILED: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

/// Notes whether `thread`'s settle just `failed` (or worked, which forgets
/// it), and says whether it had failed before.
fn failed_before(thread: &str, failed: bool) -> bool {
    let mut seen = FAILED.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if failed {
        !seen.insert(thread.to_owned())
    } else {
        seen.remove(thread)
    }
}

/// Runs `f` under a savepoint: what it wrote is kept when it works, and
/// undone (with the events it appended) when it fails, so one thread that
/// cannot be settled takes nothing else of the tick with it. Why it failed,
/// when it did; only the savepoint's own failure stops the tick.
fn savepoint(ctx: &mut Ctx, f: impl FnOnce(&mut Ctx) -> R<()>) -> R<Result<(), Stop>> {
    ctx.conn.execute_batch("SAVEPOINT auto_settle")?;
    let (events, seq, room, room_in) = (ctx.events.len(), ctx.next_seq, ctx.room, ctx.room_in.clone());
    let moved: Vec<String> = ctx.behind_moves.keys().cloned().collect();
    match f(ctx) {
        Ok(()) => {
            ctx.conn.execute_batch("RELEASE auto_settle")?;
            Ok(Ok(()))
        }
        Err(stop) => {
            ctx.conn.execute_batch("ROLLBACK TO auto_settle; RELEASE auto_settle")?;
            ctx.pass.undone();
            ctx.events.truncate(events);
            ctx.next_seq = seq;
            (ctx.room, ctx.room_in) = (room, room_in);
            ctx.behind_moves.retain(|key, _| moved.contains(key));
            Ok(Err(stop))
        }
    }
}

/// Whether `row` is settled now: idle, listed, quiet for `after`, and held
/// by none of the guards.
fn settles(workspace: &Workspace, roles: &Roles, guards: &Guards, row: &Thread, now: Millis, after: Millis) -> bool {
    idle(row, now) && listed(workspace.assistant_thread.as_ref(), roles, row) && quiet_for(row, now) >= after && !guards.hold(row, now)
}

/// Warm or asleep, with nothing queued, not pinned, not kept out by the
/// member's `Don't auto settle` and not snoozed now.
/// Running, queued, parked and archived threads are never settled.
fn idle(row: &Thread, now: Millis) -> bool {
    matches!(row.state, ThreadState::Warm | ThreadState::Asleep)
        && row.queued.is_empty()
        && !row.pinned
        && !row.no_auto_settle
        && !row.snoozed_until.is_some_and(|until| until > now)
}

/// The roles a list tells discussions by, read once a sweep.
struct Roles {
    hive: HashSet<RoleId>,
    workspace: HashSet<RoleId>,
}

impl Roles {
    fn read(ctx: &Ctx) -> R<Roles> {
        let mut roles = Roles { hive: HashSet::new(), workspace: HashSet::new() };
        for role in ctx.list::<Role>("1", &[])? {
            if role.project_role == Some(ProjectRole::Hive) {
                roles.hive.insert(role.id.clone());
            }
            if role.scope == Scope::Workspace {
                roles.workspace.insert(role.id);
            }
        }
        Ok(roles)
    }

    /// Every role a project thread may have and still be listed.
    fn listed(&self) -> Vec<&RoleId> {
        self.hive.iter().chain(&self.workspace).collect()
    }
}

/// Whether a thread is one a member lists and talks in: a Home thread, or a
/// project's discussion. Mirrors `listedThread` in
/// `client/app/src/thread/messageable.ts` (keep the two alike): never a
/// routine's thread, a hidden check-in or a helper; outside a project, never
/// one of the Assistant's (a contact's conversation on a channel, one tagged
/// for a contact, or the member's assistant thread); in a project, only a
/// thread with no role yet, one in a Hive role, or a member's own thread
/// moved in from Home in a workspace role with no outcomes. A project's task
/// threads, in its other roles, are never settled. Assistant threads are
/// left out in a project too. `CANDIDATES` rules most of this out in SQL
/// first; this is the whole of it.
fn listed(assistant_thread: Option<&ThreadId>, roles: &Roles, row: &Thread) -> bool {
    if matches!(row.origin, ThreadOrigin::Routine { .. } | ThreadOrigin::Channel { .. }) || row.origin.is_hidden_hub() {
        return false;
    }
    if row.parent.as_ref().is_some_and(|parent| parent.parent_as == ParentAs::Helper) {
        return false;
    }
    if row.assistant.is_some() || assistant_thread == Some(&row.id) {
        return false;
    }
    if row.project.is_none() {
        return true;
    }
    // A project thread with no role is a discussion the hub has not named
    // Hive's yet.
    let Some(role) = &row.role else {
        return true;
    };
    if roles.hive.contains(role) {
        return true;
    }
    roles.workspace.contains(role) && matches!(row.origin, ThreadOrigin::Member { .. }) && row.outcomes.is_empty()
}

/// How long it has been quiet: since its last piece (or, with none, since
/// it was made), its fresh window ([`fresh_window`]) or a snooze that ended,
/// whichever is latest.
pub(crate) fn quiet_for(row: &Thread, now: Millis) -> Millis {
    let mut last = row.last_at.unwrap_or_else(|| row.id.made_at());
    if let Some(floor) = row.settle_after_at {
        last = last.max(floor);
    }
    if let Some(until) = row.snoozed_until.filter(|until| *until <= now) {
        last = last.max(until);
    }
    now.saturating_sub(last)
}

/// Whether it waits for someone's answer on a channel it wrote to: within
/// [`REPLY_WINDOW`] of naming them, their reply comes to it
/// (`reduce::channel`), so it is not settled before.
fn awaits_reply(row: &Thread, now: Millis) -> bool {
    row.wrote_to.iter().any(|wrote| wrote.awaiting.is_some_and(|since| now.saturating_sub(since) <= REPLY_WINDOW))
}

/// What the row says itself keeps it: its harness's background work, a
/// blocking wait, helpers it waits on (or an indefinite wait on them),
/// questions put to it, or a reply it waits for on a channel.
fn holds_itself(row: &Thread, now: Millis) -> bool {
    row.holds_work || row.waiting_on.is_some() || !row.waits_on_helpers.is_empty() || row.helper_wait_indefinite || !row.peer_questions.is_empty() || awaits_reply(row, now)
}

/// Every guard, read once a sweep, by the threads it holds.
///
/// (A) an open ask: on it, put to it to answer (`for_hive`), or the one it
/// was opened to discuss. (B) background work: its harness's (`holds_work`),
/// a blocking wait, a job queued or running of its own or whose end would
/// wake it (`notify_thread`). (C) other threads and work: an
/// active helper of its own (running, queued or parked, or itself held: a
/// finished, idle helper holds nothing and is settled with its parent),
/// helpers it waits on, questions put to it or by it, an open item it
/// claims or that is its own (`thread`), a board task it claims or that is
/// reserved for it and not done, a reply it waits for on a channel, an
/// agent-to-agent message it sent not yet looked at, or taken to the owner
/// within `REPLY_WINDOW` and not answered since. (D) what would wake
/// it: a board watch or live schedule, a pending wake, a subscription on it
/// or by it, a routine on (or in test) that last ran in it or names it. (E)
/// a member's draft in it not sent yet, on whichever of his screens.
struct Guards {
    /// Threads a row elsewhere holds.
    held: HashSet<String>,
    /// The open asks, by id: a thread opened to discuss one is held.
    open_asks: HashSet<String>,
    /// Threads with an active helper of their own.
    active_helper_parents: HashSet<String>,
    /// Each thread's idle, unarchived helpers: settled with it.
    idle_helpers: HashMap<String, Vec<ThreadId>>,
}

impl Guards {
    fn read(ctx: &Ctx) -> R<Guards> {
        // An agent-to-agent message it sent: not yet looked at; or taken to
        // the owner (`escalated`, which is final) within `REPLY_WINDOW` and
        // not yet answered. The owner's answer comes later as a new message
        // from the owner's assistant to it (`a2a_send`, with no `reply_to`;
        // its `kind` is the caller's to choose, so it is not read); one
        // that comes past the window brings the settled thread back to land
        // (`run::revive_auto_settled`). Past the window, or
        // once such a message came to it since, it holds nothing; a reply
        // (`a2a_reply`, which always names `reply_to`) to some other message
        // of its own does not end it.
        let a2a = table(RowKind::A2aMessage);
        let mut held: HashSet<String> = texts(
            ctx,
            &format!(
                "SELECT json_extract(m.body, '$.from.thread') FROM {a2a} m \
                 WHERE m.gone = 0 AND json_extract(m.body, '$.from.kind') = 'thread' \
                 AND (m.state = 'new' OR (m.state = 'escalated' AND m.at >= ?1 AND NOT EXISTS ( \
                     SELECT 1 FROM {a2a} r WHERE r.gone = 0 AND r.at >= m.at \
                     AND json_extract(r.body, '$.from.kind') = 'owner' \
                     AND json_extract(r.body, '$.to.kind') = 'thread' \
                     AND json_extract(r.body, '$.to.thread') = json_extract(m.body, '$.from.thread') \
                     AND json_extract(r.body, '$.reply_to') IS NULL)))"
            ),
            &[Sql::Integer(ctx.now.saturating_sub(REPLY_WINDOW))],
        )?;
        let ask = table(RowKind::Ask);
        // (A) the open asks, read once: on it, put to it, and by id.
        let mut open_asks = HashSet::new();
        {
            let mut stmt = ctx.conn.prepare_cached(&format!("SELECT id, thread, json_extract(body, '$.for_hive') FROM {ask} WHERE gone = 0 AND state = 'open'"))?;
            let mut rows = stmt.query([])?;
            while let Some(row) = rows.next()? {
                open_asks.insert(row.get::<_, String>(0)?);
                held.extend(row.get::<_, Option<String>>(1)?);
                held.extend(row.get::<_, Option<String>>(2)?);
            }
        }
        // (C) an open item it claims or that is its own, each read once,
        // only the open items (`schema::ITEM_OPEN_LIVE`).
        {
            let mut stmt = ctx.conn.prepare_cached(&open_items_held_sql())?;
            let mut rows = stmt.query([])?;
            while let Some(row) = rows.next()? {
                held.extend(row.get::<_, Option<String>>(0)?);
                held.extend(row.get::<_, Option<String>>(1)?);
            }
        }
        // (B) a job queued or running: its own thread, and the thread its
        // end would wake (`notify_thread`), one read. Settled, that thread
        // is never told of the end, and a job of a thread gone stops before
        // its sandbox is made unless the thread it wakes still waits.
        {
            let mut stmt = ctx.conn.prepare_cached(&active_jobs_held_sql())?;
            let mut rows = stmt.query([])?;
            while let Some(row) = rows.next()? {
                held.extend(row.get::<_, Option<String>>(0)?);
                held.extend(row.get::<_, Option<String>>(1)?);
            }
        }
        let mut read = |sql: String| -> R<()> {
            held.extend(texts(ctx, &sql, &[])?);
            Ok(())
        };
        read(format!("SELECT holder FROM {} WHERE gone = 0 AND state = 'live'", table(RowKind::BoardClaim)))?;
        // Only a task reserved for a thread is opened up.
        read(format!("SELECT json_extract(body, '$.task.for_thread') FROM {} WHERE gone = 0 AND ({TASKS_FOR_A_THREAD})", table(RowKind::BoardPost)))?;
        // Only a thread with a question put to it is walked.
        read(run::peer_askers_sql())?;
        // (D)
        read(format!("SELECT thread FROM {} WHERE gone = 0", table(RowKind::BoardWatch)))?;
        read(format!("SELECT \"by\" FROM {} WHERE gone = 0 AND state = 'live'", table(RowKind::BoardSchedule)))?;
        // (E), along `idx_composer_draft_thread`: only the drafts in threads.
        read(DRAFTED_THREADS.to_owned())?;
        read(format!("SELECT target_id FROM {} WHERE gone = 0 AND target_kind = 'thread' AND state = 'pending'", table(RowKind::Wake)))?;
        // A subscription on it or by it, each row read once.
        {
            let subscription = table(RowKind::Subscription);
            let mut stmt = ctx.conn.prepare_cached(&format!(
                "SELECT CASE WHEN json_extract(body, '$.target.kind') = 'thread' THEN json_extract(body, '$.target.thread') END, \
                        CASE WHEN json_extract(body, '$.by.kind') = 'thread' THEN json_extract(body, '$.by.thread') END \
                 FROM {subscription} WHERE gone = 0 AND COALESCE(json_extract(body, '$.on'), 1) = 1"
            ))?;
            let mut rows = stmt.query([])?;
            while let Some(row) = rows.next()? {
                held.extend(row.get::<_, Option<String>>(0)?);
                held.extend(row.get::<_, Option<String>>(1)?);
            }
        }
        for routine in ctx.list::<Routine>("json_extract(body, '$.state') IN ('on', 'test')", &[])? {
            held.extend(routine.last_thread.iter().chain(routine.does.named_thread().as_ref()).map(|t| t.to_string()));
        }
        let mut guards = Guards { held, open_asks, active_helper_parents: HashSet::new(), idle_helpers: HashMap::new() };
        guards.read_helpers(ctx)?;
        Ok(guards)
    }

    /// Which helpers are active, and so hold their parents: running, queued
    /// or parked, held themselves, or with an active helper of their own.
    /// The others, warm or asleep, are settled with their parent.
    fn read_helpers(&mut self, ctx: &Ctx) -> R<()> {
        let helpers = ctx.list::<Thread>(HELPERS_NOT_ARCHIVED, &[])?;
        let parent_of = |t: &Thread| t.parent.as_ref().map(|p| p.thread.to_string()).unwrap_or_default();
        let mut active: HashSet<String> = helpers
            .iter()
            .filter(|t| matches!(t.state, ThreadState::Running | ThreadState::Queued | ThreadState::Parked) || !t.queued.is_empty() || self.hold(t, ctx.now))
            .map(|t| t.id.to_string())
            .collect();
        // A helper's own active helper keeps it, and so its parent too.
        loop {
            let parents: HashSet<String> = helpers.iter().filter(|t| active.contains(t.id.as_str())).map(parent_of).collect();
            let before = active.len();
            active.extend(helpers.iter().filter(|t| parents.contains(t.id.as_str())).map(|t| t.id.to_string()));
            if active.len() == before {
                break;
            }
        }
        for helper in &helpers {
            if active.contains(helper.id.as_str()) {
                self.active_helper_parents.insert(parent_of(helper));
            } else if matches!(helper.state, ThreadState::Warm | ThreadState::Asleep) {
                self.idle_helpers.entry(parent_of(helper)).or_default().push(helper.id.clone());
            }
        }
        Ok(())
    }

    /// Every idle helper under `parent`, all the way down (a helper's own
    /// idle helpers too), parents before their helpers. An idle helper's
    /// helpers are never active: an active one would make it active.
    fn idle_helpers_under(&self, parent: &str) -> Vec<ThreadId> {
        let mut out = Vec::new();
        let mut seen: HashSet<&str> = HashSet::from([parent]);
        let mut next = vec![parent];
        while let Some(at) = next.pop() {
            for helper in self.idle_helpers.get(at).into_iter().flatten() {
                if seen.insert(helper.as_str()) {
                    out.push(helper.clone());
                    next.push(helper.as_str());
                }
            }
        }
        out
    }

    fn hold(&self, row: &Thread, now: Millis) -> bool {
        let id = row.id.as_str();
        holds_itself(row, now)
            || self.held.contains(id)
            || self.active_helper_parents.contains(id)
            || row.ask.as_ref().is_some_and(|ask| self.open_asks.contains(ask.as_str()))
    }
}

/// Every thread a member has a draft in, not sent yet: read along the index
/// on a draft's thread alone, whose terms it says.
pub(crate) const DRAFTED_THREADS: &str = "SELECT DISTINCT thread FROM r_composer_draft WHERE gone = 0 AND thread IS NOT NULL";

/// Every open item's claim and own thread: found through the item index
/// on [`crate::schema::ITEM_OPEN_LIVE`], the open items alone, never the
/// closed ones.
pub(crate) fn open_items_held_sql() -> String {
    format!("SELECT claim_thread, thread FROM {} WHERE ({}) = 1", table(RowKind::Item), crate::schema::ITEM_OPEN_LIVE)
}

/// Every queued or running job's thread and the thread its end wakes:
/// found through the job index on [`crate::schema::JOB_ACTIVE`], never by
/// reading every job.
pub(crate) fn active_jobs_held_sql() -> String {
    format!(
        "SELECT json_extract(body, '$.thread'), json_extract(body, '$.notify_thread') FROM {} WHERE ({}) = 1",
        table(RowKind::Job),
        crate::schema::JOB_ACTIVE
    )
}

/// Whether an idle thread not settled waits on background work, read
/// with auto-settle's own fields and job predicate (the same
/// [`crate::schema::JOB_ACTIVE`] SQL), for this one thread: a job queued
/// or running of its own or whose end would wake it (`thread` or
/// `notify_thread`, `job_start` on a sandbox or node included), an active
/// direct helper of its own (a child whose `parent.thread` is it: running,
/// queued or parked, with words queued, or holding work itself), helpers
/// it waits on (or an indefinite wait on them), a blocking wait, a
/// question it put to a peer or one put to it, or a pending wake for it.
/// Only its direct helpers are read: a grandchild or a helper started on
/// its behalf by another thread counts only through what its own helper
/// shows (its state, its queue, its `holds_work`), not as auto-settle's
/// `Guards::read_helpers` walks them.
/// Read for the one thread, by its id: never a sweep. Its harness's own
/// live background process (`holds_work`) is not counted: a thread that
/// holds one is never compacted, so it is no reason to.
/// What pre-expiry idle compaction's `waiting` mode admits
/// (`runner::compaction`).
pub(crate) fn waiting_on_background_work(conn: &rusqlite::Connection, row: &Thread) -> R<bool> {
    if row.waiting_on.is_some() || !row.waits_on_helpers.is_empty() || row.helper_wait_indefinite || !row.peer_questions.is_empty() {
        return Ok(true);
    }
    let id = row.id.as_str();
    let some = |sql: &str| -> R<bool> {
        let mut stmt = conn.prepare_cached(sql)?;
        Ok(stmt.exists([id])?)
    };
    let jobs = format!(
        "SELECT 1 FROM {} WHERE ({}) = 1 AND (json_extract(body, '$.thread') = ?1 OR json_extract(body, '$.notify_thread') = ?1) LIMIT 1",
        table(RowKind::Job),
        crate::schema::JOB_ACTIVE
    );
    if some(&jobs)? {
        return Ok(true);
    }
    let helpers = format!(
        "SELECT 1 FROM {} WHERE gone = 0 AND {HELPERS_NOT_ARCHIVED} AND json_extract(body, '$.parent.thread') = ?1 \
         AND (state IN ('running', 'queued', 'parked') OR COALESCE(json_array_length(body, '$.queued'), 0) > 0 \
         OR COALESCE(json_extract(body, '$.holds_work'), 0) = 1) LIMIT 1",
        table(RowKind::Thread)
    );
    if some(&helpers)? {
        return Ok(true);
    }
    let wakes = format!("SELECT 1 FROM {} WHERE gone = 0 AND target_kind = 'thread' AND state = 'pending' AND target_id = ?1 LIMIT 1", table(RowKind::Wake));
    if some(&wakes)? {
        return Ok(true);
    }
    // As [`run::peer_askers_sql`] finds askers, for this one asker.
    let asks = format!(
        "SELECT 1 FROM {} t, json_each(t.body, '$.peer_questions') q \
         WHERE t.gone = 0 AND t.state != 'archived' AND json_array_length(t.body, '$.peer_questions') > 0 \
         AND json_extract(q.value, '$.from') = ?1 LIMIT 1",
        table(RowKind::Thread)
    );
    some(&asks)
}

/// The first column of every row `sql` reads (with `params`), where it is
/// text.
fn texts(ctx: &Ctx, sql: &str, params: &[Sql]) -> R<HashSet<String>> {
    let mut stmt = ctx.conn.prepare_cached(sql)?;
    let mut rows = stmt.query(rusqlite::params_from_iter(params.iter()))?;
    let mut out = HashSet::new();
    while let Some(row) = rows.next()? {
        if let Some(text) = row.get::<_, Option<String>>(0)? {
            out.insert(text);
        }
    }
    Ok(out)
}

/// Where the background work of a thread the record knows no place for runs,
/// as the hub names the sandbox its word came from: its turn's end came
/// before that word did, and took the sandbox with it. Judged as a turn
/// placed there is ([`run::sandbox_placed`]), and none unless the provider
/// named stands: never for a thread on a machine or at a place, nor one
/// asleep or archived, whose sandbox holds nothing.
fn works_in_sandbox(ctx: &Ctx, row: &Thread, a: &ThreadHoldsWork) -> R<Option<run::SandboxPlaced>> {
    let known = row.turn_in_sandbox && row.turn_sandbox_provider.is_some();
    let elsewhere = row.node.is_some() || row.place.is_some() || matches!(row.state, ThreadState::Archived | ThreadState::Asleep);
    if !a.holds_work || known || elsewhere || a.sandbox_provider.is_none() {
        return Ok(None);
    }
    let placed = run::sandbox_placed(ctx, row, None, false, true, a.sandbox_provider.as_ref(), a.sandbox_workspace.as_deref())?;
    Ok(placed.ok().filter(|placed| placed.provider.is_some()))
}

/// Whether a thread's harness holds background work now, as its node said
/// (`hub.thread_holds_work`). When its work ends, its auto-settle window
/// starts again from now: a thread whose work ran for hours is not settled
/// the moment it ends. Its end is also activity on each claim the thread
/// holds (`check_in_ops::claim_activity`): each open claim it still sees,
/// not nudged yet, is active from now, its stalled count cleared, so the
/// check-in's idle clock (its nudge and idle reclaim) starts again from
/// the work's end, not from before it began, in the seconds before the
/// turn it ends in starts. (No watchdog lets go a live claim of a thread
/// that ran: only its lease lapsing, its own release or close, or a
/// check-in's reclaim ends it.) A nudged claim is left as it was (only
/// its own word clears a nudge), as is a claim of one of the assistant's
/// conversations or one across a sealed wall. Work starting, or only its draining changing,
/// is no such activity. Unlike a turn's end, it counts even when the last
/// turn failed: background work is live work (a failed turn's reclaim,
/// `failed_reclaim_mins`, still counts from the failure, not from this,
/// but waits out a short hand-off grace after the fresh window this
/// starts: `check_in_ops::FAILED_SETTLE_GRACE_MS`, at most that policy's
/// own time).
pub(crate) fn holds_work(ctx: &mut Ctx, a: &ThreadHoldsWork) -> R<Output> {
    let Some(mut row) = ctx.get::<Thread>(a.thread.as_str())? else {
        return Ok(Output::Skipped { reason: "no such thread".into() });
    };
    let drains = a.holds_work && a.drains;
    let changed = row.holds_work != a.holds_work || row.holds_work_drains != drains;
    let placed = works_in_sandbox(ctx, &row, a)?;
    if !changed && placed.is_none() {
        return Ok(Output::Skipped { reason: "it is already so".into() });
    }
    if row.state == ThreadState::Archived && a.holds_work {
        return Ok(Output::Skipped { reason: "the thread is settled".into() });
    }
    if let Some(placed) = placed {
        row.turn_in_sandbox = true;
        // It lives there too, as a turn placed there does
        // (`SandboxPlaced::write`), once that work is over.
        row.sandbox_provider = row.sandbox_provider.take().or_else(|| placed.provider.clone());
        row.turn_sandbox_provider = placed.provider;
        row.turn_sandbox_workspace = placed.workspace;
    }
    // Told before, only where it runs was not known.
    if !changed {
        ctx.put(&mut row)?;
        return Ok(Output::Done);
    }
    let was_holding = row.holds_work;
    row.holds_work = a.holds_work;
    row.holds_work_drains = drains;
    if !a.holds_work && row.state != ThreadState::Archived {
        fresh_window(&mut row, ctx.now);
    }
    ctx.put(&mut row)?;
    if was_holding && !a.holds_work && row.state != ThreadState::Archived {
        crate::check_in_ops::claim_activity(ctx, a.thread.as_str())?;
    }
    ctx.emit(EventKind::ThreadHoldsWorkSet, ctx::row_ref(&row), json!({ "holds_work": row.holds_work }));
    // Its work done, a turn that waited for it (a head moving it to another
    // harness, `run::HeadMove::Held`) is weighed again now.
    if !a.holds_work && row.state == ThreadState::Queued {
        ctx.room = true;
    }
    Ok(Output::Done)
}

#[cfg(test)]
mod tests {
    use super::failed_before;

    /// A settle that keeps failing is said once; once it works, a later
    /// failure is said again.
    #[test]
    fn a_failing_settle_is_said_once_until_it_works() {
        let thread = "thr_01JD0000000000000000FAILED";
        assert!(!failed_before(thread, true), "the first failure is said");
        assert!(failed_before(thread, true), "the next is not");
        assert!(failed_before(thread, true));
        assert!(failed_before(thread, false), "it worked: forgotten");
        assert!(!failed_before(thread, false));
        assert!(!failed_before(thread, true), "a new failure is said again");
        failed_before(thread, false);
    }
}
