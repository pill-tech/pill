//! Reading the thread work registry: the index other threads read
//! (`threads.index`), Memory's search over every revision (`recall.search`)
//! and a thread's work history as Memory gives it.
//!
//! Who sees what is decided from the live rows every time, never from the
//! copy of the compartment the registry keeps: a thread in a sealed
//! compartment sees only threads in it, and no thread outside it sees a
//! thread in it (`pill_proto::sees_thread`). Memory reads only threads of
//! projects whose memory is on, and only revisions from when it was.

use std::collections::{BTreeSet, HashMap, HashSet};

use pill_proto::reads::*;
use pill_proto::*;
use rusqlite::types::Value as Sql;
use rusqlite::{params_from_iter, Connection};

use crate::ctx::{self, invalid, not_allowed, Stop, R};
use crate::reduce::registry::{any_thread, has_non_hub_desc, has_non_hub_revision, last_fresh, last_nudged, latest_reason, lineage_of, load, record_written, reminded, revisions};

pub(crate) struct Look<'a>(pub(crate) &'a Connection);

impl ReachLookup for Look<'_> {
    type Error = Stop;
    /// Removed or not: a removed parent's wall still holds its helpers.
    fn thread(&self, id: &ThreadId) -> Result<Option<Thread>, Stop> {
        any_thread(self.0, id.as_str())
    }
    fn project(&self, id: &ProjectId) -> Result<Option<Project>, Stop> {
        ctx::get::<Project>(self.0, id.as_str())
    }
    fn compartment(&self, id: &CompartmentId) -> Result<Option<Compartment>, Stop> {
        ctx::get::<Compartment>(self.0, id.as_str())
    }
}

/// Who is reading: a thread sees through its reach; the member, the hub
/// and an outside caller with the hub's key see every thread.
pub(crate) struct Viewer {
    thread: Option<Thread>,
    reach: Option<Reaching>,
    seen: HashMap<ThreadId, Option<Reaching>>,
    /// Whether the assistant holds each thread asked of by id from the
    /// calling thread ([`Viewer::sees_id`]), kept as it is told.
    held: HashMap<ThreadId, bool>,
    /// The calling thread's read filter (its circle), read once as first
    /// needed ([`crate::reduce::assistant::reading_filter`]).
    reading: Option<RecallFilter>,
}

impl Viewer {
    pub(crate) fn of(conn: &Connection, actor: &Actor) -> R<Viewer> {
        match actor {
            Actor::Thread { thread } => {
                let row: Thread = ctx::need(conn, thread.as_str())?;
                let reach = reaching_of(&row, &Look(conn))?;
                Ok(Viewer { thread: Some(row), reach: Some(reach), seen: HashMap::new(), held: HashMap::new(), reading: None })
            }
            Actor::Member { .. } | Actor::Hub | Actor::Outside { .. } => {
                Ok(Viewer { thread: None, reach: None, seen: HashMap::new(), held: HashMap::new(), reading: None })
            }
            Actor::Routine { .. } => not_allowed("a routine's run reads no thread's registration"),
            Actor::Page { .. } => not_allowed("a page reads threads' registrations as the member viewing it"),
        }
    }

    fn id(&self) -> Option<&ThreadId> {
        self.thread.as_ref().map(|t| &t.id)
    }

    /// Whether it may see this thread, as the rows are now.
    pub(crate) fn sees(&mut self, conn: &Connection, row: &Thread) -> R<bool> {
        let Some(mine) = &self.reach else { return Ok(true) };
        if self.thread.as_ref().is_some_and(|t| t.id == row.id) {
            return Ok(true);
        }
        let theirs = match self.seen.get(&row.id) {
            Some(known) => known.clone(),
            None => {
                let reach = Some(reaching_of(row, &Look(conn))?);
                self.seen.insert(row.id.clone(), reach.clone());
                reach
            }
        };
        Ok(theirs.is_some_and(|theirs| sees_thread(mine, &theirs)))
    }

    /// Whether it may see the thread of this id, removed or not: not one
    /// across a sealed compartment (`Viewer::sees`), nor one the assistant
    /// holds from the calling thread (`assistant::holds_from`: a contact's
    /// conversation, the owner's assistant thread and the rest of his own),
    /// the rule `recalled_thread` and `peer_sees` hold to. A removed one is
    /// told whose it was through its parents removed or not
    /// (`assistant::holds_removed_from`), so a removed assistant thread is
    /// held as a live one is. A thread with no row is seen by no one: a
    /// missing id and one it may not see read the same. A live one the
    /// member let an open Home thread read by attaching it
    /// (`Thread::granted_threads`) is seen by it: a read, never a write.
    pub(crate) fn sees_id(&mut self, conn: &Connection, id: &ThreadId) -> R<bool> {
        if !self.reaches_id(conn, id)? {
            return Ok(false);
        }
        let Some(reader) = self.id().cloned() else { return Ok(true) };
        if &reader == id {
            return Ok(true);
        }
        if let Some(held) = self.held.get(id) {
            return Ok(!*held);
        }
        let held = match ctx::get::<Thread>(conn, id.as_str())? {
            // A live one the member let the reader read by attaching it is
            // not held from it (`assistant::holds_from_for_read_with`).
            Some(row) => {
                let filter = match self.reading.take() {
                    Some(filter) => filter,
                    None => crate::reduce::assistant::reading_filter(conn, &reader)?,
                };
                let held = crate::reduce::assistant::holds_from_for_read_with(conn, &reader, &filter, &row, false)?;
                self.reading = Some(filter);
                held
            }
            None => match any_thread(conn, id.as_str())? {
                Some(row) => crate::reduce::assistant::holds_removed_from(conn, &reader, &row)?,
                None => true,
            },
        };
        self.held.insert(id.clone(), held);
        Ok(!held)
    }

    /// Whether the thread of this id, removed or not, is in the caller's
    /// reach: compartments alone (`Viewer::sees`), never whose it is. Used
    /// by [`Viewer::sees_id`] before the held-conversation check and by
    /// cross-project board pulse (`pulse::newest_board_thread`, where the
    /// owner's own threads read project boards). Project-local `pulse::board`
    /// uses [`Viewer::sees_id`] + `Held::holds`. Every other read by id is
    /// [`Viewer::sees_id`]. A thread with no row is in no one's reach.
    pub(crate) fn reaches_id(&mut self, conn: &Connection, id: &ThreadId) -> R<bool> {
        if self.reach.is_none() || self.id() == Some(id) {
            return Ok(true);
        }
        match any_thread(conn, id.as_str())? {
            Some(row) => self.sees(conn, &row),
            None => Ok(false),
        }
    }

    /// A lineage as this caller may read it: every thread of it the caller
    /// may not see ([`Viewer::sees_id`]) left out, so neither a sealed
    /// thread's id nor one the assistant holds from the caller (the owner's
    /// assistant thread, a contact's conversation) ever shows in the
    /// lineage of one it may see. Its root is then the top-most thread
    /// left (the thread `own` itself when none is), its parent none when
    /// the parent is left out, and its depth the threads left.
    fn lineage(&mut self, conn: &Connection, lineage: &ThreadLineage, own: &ThreadId) -> R<ThreadLineage> {
        if self.reach.is_none() {
            return Ok(lineage.clone());
        }
        let mut ancestors = Vec::with_capacity(lineage.ancestors.len());
        for id in &lineage.ancestors {
            if self.sees_id(conn, id)? {
                ancestors.push(id.clone());
            }
        }
        let parent_seen = match &lineage.parent {
            Some(parent) => self.sees_id(conn, parent)?,
            None => false,
        };
        let mut out = lineage.clone();
        if !parent_seen {
            out.parent = None;
            out.parent_as = None;
        }
        out.root = ancestors.first().cloned().unwrap_or_else(|| own.clone());
        out.depth = ancestors.len() as u16;
        out.ancestors = ancestors;
        Ok(out)
    }
}

fn status_of(state: &str) -> IndexStatusFilter {
    match state {
        "running" | "queued" => IndexStatusFilter::Working,
        "archived" | "removed" => IndexStatusFilter::Finished,
        _ => IndexStatusFilter::Idle,
    }
}

fn time(arg: &Option<TimestampArg>, what: &str) -> R<Option<Millis>> {
    match arg {
        Some(arg) => match arg.millis() {
            Ok(ms) => Ok(Some(ms)),
            Err(why) => invalid(format!("`{what}`: {why}")),
        },
        None => Ok(None),
    }
}

/// Words as an FTS5 query: each word quoted, all of them wanted, the last
/// one also as the start of a word, unless it is short or a number
/// ([`crate::wiki::prefixes`]): `"1"*` would read every word that starts
/// with a 1.
pub(crate) fn fts_query(words: &str) -> Option<String> {
    let words: Vec<&str> = words.split(|c: char| !c.is_alphanumeric() && c != '_').filter(|w| !w.is_empty()).collect();
    let last = words.last()?;
    let mut query = words.iter().map(|w| format!("\"{w}\"")).collect::<Vec<_>>().join(" ");
    if crate::wiki::prefixes(last) {
        query.push('*');
    }
    Some(query)
}

/// The threads any of whose revisions hold the words.
fn matching(conn: &Connection, words: &str) -> R<BTreeSet<String>> {
    let Some(query) = fts_query(words) else {
        return invalid("`query` has no words to look for");
    };
    let mut stmt = conn.prepare_cached("SELECT DISTINCT thread_id FROM thread_registry_fts WHERE thread_registry_fts MATCH ?")?;
    let rows = stmt.query_map([query], |row| row.get::<_, String>(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn overlap(a: &str, b: &str) -> bool {
    let (a, b) = (a.trim().to_lowercase(), b.trim().to_lowercase());
    !a.is_empty() && !b.is_empty() && (a.contains(&b) || b.contains(&a))
}

/// Every focus path a thread has named, now or before.
fn every_path(conn: &Connection, thread: &str) -> R<Vec<String>> {
    let mut stmt = conn.prepare_cached("SELECT focus_paths_json FROM thread_registry_history WHERE thread_id = ?")?;
    let rows = stmt.query_map([thread], |row| row.get::<_, String>(0))?;
    let mut out = Vec::new();
    for json in rows {
        let paths: Vec<String> = serde_json::from_str(&json?).unwrap_or_default();
        out.extend(paths);
    }
    Ok(out)
}

fn revision(rev: &ThreadRegRevision) -> IndexRevision {
    IndexRevision {
        seq: rev.seq,
        at: rev.at,
        title: rev.title.clone(),
        short_desc: rev.short_desc.clone(),
        focus_paths: rev.focus_paths.clone(),
        reason: rev.reason,
    }
}

/// The `cursor` that reads on after a thread of the index: its
/// registration's `updated_at` and its id, as the index orders them.
pub fn cursor_of(updated_at: Millis, thread: &str) -> String {
    format!("{updated_at}:{thread}")
}

fn parse_cursor(text: &str) -> R<(Millis, String)> {
    match text.split_once(':').and_then(|(at, id)| Some((at.parse::<i64>().ok()?, id.to_owned()))) {
        Some(found) => Ok(found),
        None => invalid("`cursor` is not one this read gave"),
    }
}

/// The roles a filter names: one by its id, else every role by that name.
fn roles_named(conn: &Connection, role: &str) -> R<Vec<String>> {
    if let Ok(id) = RoleId::parse(role.trim()) {
        if ctx::get::<Role>(conn, id.as_str())?.is_some() {
            return Ok(vec![id.to_string()]);
        }
    }
    let wanted = role.trim().to_lowercase();
    Ok(ctx::list::<Role>(conn, "1", &[])?
        .into_iter()
        .filter(|r| {
            r.name.to_lowercase() == wanted
                || matches!(
                    (&r.project_role, wanted.as_str()),
                    (Some(ProjectRole::Hive), "hive") | (Some(ProjectRole::Workhorse), "workhorse")
                )
        })
        .map(|r| r.id.to_string())
        .collect())
}

fn role_ref(conn: &Connection, cache: &mut RowCache, role: &Option<RoleId>) -> R<Option<RoleRef>> {
    let Some(role) = role else { return Ok(None) };
    Ok(cache.role(conn, role)?.map(|r| RoleRef { id: role.clone(), name: r.name.clone() }))
}

/// The project and role rows one read of the registry looks up, each
/// once: the project and role names it lists and the Hive checks of
/// [`peer_refusal`] share them.
#[derive(Default)]
pub(crate) struct RowCache {
    projects: HashMap<ProjectId, Option<Project>>,
    roles: HashMap<RoleId, Option<Role>>,
}

impl RowCache {
    fn project(&mut self, conn: &Connection, id: &ProjectId) -> R<Option<&Project>> {
        if !self.projects.contains_key(id) {
            self.projects.insert(id.clone(), ctx::get::<Project>(conn, id.as_str())?);
        }
        Ok(self.projects[id].as_ref())
    }

    /// `assistant::project_name`, its project read once.
    fn project_name(&mut self, conn: &Connection, id: Option<&ProjectId>) -> R<Option<String>> {
        let Some(id) = id else { return Ok(None) };
        Ok(self.project(conn, id)?.map(|p| p.name.clone()))
    }

    fn role(&mut self, conn: &Connection, id: &RoleId) -> R<Option<&Role>> {
        if !self.roles.contains_key(id) {
            self.roles.insert(id.clone(), ctx::get::<Role>(conn, id.as_str())?);
        }
        Ok(self.roles[id].as_ref())
    }
}

/// The registry's index, as one caller may read it.
pub(crate) fn index(conn: &Connection, actor: &Actor, args: &ThreadsIndexArgs, now: Millis, every: Millis) -> R<ThreadsIndex> {
    let mut viewer = Viewer::of(conn, actor)?;
    // A contact's conversation sees its own contact's threads alone.
    let held = crate::reduce::assistant::held_filter(conn, actor, &args.assistant)?;
    // Whose each thread is, told with what is read once.
    let mut owners = crate::reduce::assistant::Owners::of(conn)?;
    // Each contact's circle, read once for every row asked of.
    let mut circles = crate::reduce::assistant::Circles::default();
    // The assistant's conversations the member let the reader read by
    // attaching them, while it is an open Home thread: read once.
    let granted: HashSet<ThreadId> = match &viewer.thread {
        Some(me) if !me.granted_threads.is_empty() && crate::reduce::assistant::is_open_home_thread(conn, me)? => me.granted_threads.iter().cloned().collect(),
        _ => HashSet::new(),
    };
    // What the reducer refuses of the calling thread's peer questions, read
    // once for every row; the member, the hub and an outside caller ask none.
    let mut cache = RowCache::default();
    let asker = match &viewer.thread {
        Some(me) => Some(PeerAsker::of(conn, &mut cache, me)?),
        None => None,
    };
    let limit = args.limit.clamp(1, 200) as usize;
    let history_limit = args.history_limit.min(50);
    let lineage_asked = args.root_thread.is_some()
        || args.parent_thread.is_some()
        || args.descendant_of.is_some()
        || args.ancestor_of.is_some()
        || args.relation.is_some();
    // Scope: the projects named (`project`, `exclude_projects`), every
    // project, or the caller's own. A project's memory filters are
    // Memory's defaults, never the index's.
    let named = crate::reduce::assistant::explicit_scope(conn, &args.assistant)?;
    let project = match (&args.assistant.project, args.all_projects, &viewer.thread) {
        (Some(_), _, _) => match &named.only {
            Some(only) if only.projects.len() == 1 && !only.projectless => only.projects.iter().next().cloned(),
            _ => None,
        },
        (None, true, _) => None,
        (None, false, Some(me)) if !lineage_asked => me.project.clone(),
        _ => None,
    };
    // Named, but no project has the name: nothing.
    if named.only.as_ref().is_some_and(|only| only.projects.is_empty() && !only.projectless) {
        return Ok(ThreadsIndex { threads: Vec::new(), next_cursor: None });
    }
    let mut cond: Vec<String> = Vec::new();
    let mut values: Vec<Sql> = Vec::new();
    let mut put = |c: &str, v: Sql, cond: &mut Vec<String>| {
        cond.push(c.to_owned());
        values.push(v);
    };
    if let Some(project) = &project {
        put("project_id = ?", Sql::Text(project.to_string()), &mut cond);
    }
    match args.status.unwrap_or(IndexStatusFilter::All) {
        IndexStatusFilter::Working => cond.push("state IN ('running', 'queued')".into()),
        IndexStatusFilter::Idle => cond.push("state NOT IN ('running', 'queued', 'archived', 'removed')".into()),
        IndexStatusFilter::Finished => cond.push("finished_at IS NOT NULL".into()),
        IndexStatusFilter::All => {}
    }
    for (arg, what, sql) in [
        (&args.finished_after, "finished_after", "finished_at >= ?"),
        (&args.finished_before, "finished_before", "finished_at < ?"),
        (&args.updated_after, "updated_after", "updated_at >= ?"),
        (&args.updated_before, "updated_before", "updated_at < ?"),
        (&args.started_after, "started_after", "registered_at >= ?"),
        (&args.started_before, "started_before", "registered_at < ?"),
    ] {
        if let Some(at) = time(arg, what)? {
            put(sql, Sql::Integer(at), &mut cond);
        }
    }
    // A lineage filter naming a thread the caller may not see (across a
    // sealed compartment, or held from it by the assistant) finds what one
    // naming no thread finds: nothing, so no filter tells whether a thread
    // it may not see is there.
    let empty = || ThreadsIndex { threads: Vec::new(), next_cursor: None };
    for named in [&args.root_thread, &args.parent_thread, &args.descendant_of, &args.ancestor_of].into_iter().flatten() {
        if !viewer.sees_id(conn, named)? {
            return Ok(empty());
        }
    }
    if let Some(root) = &args.root_thread {
        put("root_thread = ?", Sql::Text(root.to_string()), &mut cond);
    }
    if let Some(parent) = &args.parent_thread {
        put("parent_thread = ?", Sql::Text(parent.to_string()), &mut cond);
    }
    // Relative to the caller.
    let mine = match (&args.relation, &viewer.thread) {
        (Some(_), None) => return invalid("`relation` is relative to the calling thread: a thread reads it"),
        (Some(_), Some(me)) => {
            let me = me.clone();
            let lineage = lineage_of(conn, &me, None)?;
            Some(viewer.lineage(conn, &lineage, &me.id)?)
        }
        (None, _) => None,
    };
    let mut only: Option<BTreeSet<String>> = None;
    match (&args.relation, &mine) {
        (Some(LineageRelation::Siblings), Some(mine)) => match &mine.parent {
            Some(parent) => put("parent_thread = ?", Sql::Text(parent.to_string()), &mut cond),
            // A root's siblings are the other roots of its project.
            None => {
                cond.push("parent_thread IS NULL".into());
                match &viewer.thread.as_ref().and_then(|t| t.project.clone()) {
                    Some(p) => put("project_id = ?", Sql::Text(p.to_string()), &mut cond),
                    None => cond.push("project_id IS NULL".into()),
                }
            }
        },
        (Some(LineageRelation::Children), Some(_)) => {
            let me = viewer.id().expect("a thread asks").to_string();
            put("parent_thread = ?", Sql::Text(me), &mut cond);
        }
        (Some(LineageRelation::Ancestors), Some(mine)) => {
            only = Some(mine.ancestors.iter().map(ToString::to_string).collect());
        }
        (Some(LineageRelation::Tree), Some(mine)) => {
            put("root_thread = ?", Sql::Text(mine.root.to_string()), &mut cond);
        }
        _ => {}
    }
    if let Some(of) = &args.ancestor_of {
        // A missing thread and one the caller may not see (refused above)
        // both have no ancestors: the same empty page.
        let Some(row) = any_thread(conn, of.as_str())? else { return Ok(empty()) };
        let lineage = lineage_of(conn, &row, None)?;
        let ancestors: BTreeSet<String> =
            viewer.lineage(conn, &lineage, &row.id)?.ancestors.iter().map(ToString::to_string).collect();
        only = Some(match only {
            Some(only) => only.intersection(&ancestors).cloned().collect(),
            None => ancestors,
        });
    }
    if let Some(words) = &args.query {
        let found = matching(conn, words)?;
        only = Some(match only {
            Some(only) => only.intersection(&found).cloned().collect(),
            None => found,
        });
    }
    if let Some(only) = &only {
        if only.is_empty() {
            return Ok(ThreadsIndex { threads: Vec::new(), next_cursor: None });
        }
        cond.push(format!("thread_id IN ({})", vec!["?"; only.len()].join(", ")));
        values.extend(only.iter().map(|id| Sql::Text(id.clone())));
    }
    if let Some(role) = &args.role {
        let ids = roles_named(conn, role)?;
        if ids.is_empty() {
            return Ok(ThreadsIndex { threads: Vec::new(), next_cursor: None });
        }
        cond.push(format!("role_id IN ({})", vec!["?"; ids.len()].join(", ")));
        values.extend(ids.into_iter().map(Sql::Text));
    }
    if let Some(cursor) = &args.cursor {
        let (at, id) = parse_cursor(cursor)?;
        cond.push("(updated_at < ? OR (updated_at = ? AND thread_id < ?))".into());
        values.extend([Sql::Integer(at), Sql::Integer(at), Sql::Text(id)]);
    }
    if !args.include_self {
        if let Some(me) = viewer.id() {
            cond.push("thread_id <> ?".into());
            values.push(Sql::Text(me.to_string()));
        }
    }
    let wanted_paths: Vec<String> = args.paths.iter().map(|p| p.trim().to_owned()).filter(|p| !p.is_empty()).collect();
    let sql = format!(
        "SELECT thread_id, updated_at FROM thread_registry {} ORDER BY updated_at DESC, thread_id DESC",
        if cond.is_empty() { String::new() } else { format!("WHERE {}", cond.join(" AND ")) }
    );
    let mut stmt = conn.prepare(&sql)?;
    let mut rows = stmt.query(params_from_iter(values.iter()))?;
    let mut out: Vec<(IndexEntry, Millis)> = Vec::new();
    let mut more = false;
    while let Some(found) = rows.next()? {
        let id: String = found.get(0)?;
        let updated: Millis = found.get(1)?;
        let Some(reg) = load(conn, &id)? else { continue };
        // A removed thread is in no one's index: nothing reaches it.
        let Some(row) = ctx::get::<Thread>(conn, &id)? else { continue };
        if let Some(of) = &args.descendant_of {
            if !reg.lineage.ancestors.contains(of) {
                continue;
            }
        }
        if let Some(outcome) = &args.outcome {
            if !row.outcomes.contains(outcome) {
                continue;
            }
        }
        let stale = reg.finished_at.is_none()
            && reminded(&row, now)
            && every > 0
            && now - last_fresh(conn, &id, Some(&reg))? >= every;
        if args.stale_only && !stale {
            continue;
        }
        if !wanted_paths.is_empty() {
            let had = every_path(conn, &id)?;
            if !had.iter().any(|path| wanted_paths.iter().any(|w| overlap(path, w))) {
                continue;
            }
        }
        if !viewer.sees(conn, &row)? {
            continue;
        }
        if !named.passes(row.project.as_ref()) {
            continue;
        }
        // One of the assistant's conversations the member let an open Home
        // reader read by attaching it is listed for it still, as far as
        // what it asked for (`args.assistant`) lets it.
        let mut passed_via_grant = false;
        if !owners.passes(&held, &row)? {
            if !granted.contains(&row.id) || !owners.passes(&args.assistant, &row)? {
                continue;
            }
            passed_via_grant = true;
        }
        if out.len() == limit {
            more = true;
            break;
        }
        let current = revisions(conn, &id, None, 1)?;
        let current = current.last().map(revision).unwrap_or(IndexRevision {
            seq: reg.revision_count,
            at: reg.updated_at,
            title: reg.current_title.clone(),
            short_desc: reg.current_desc.clone(),
            focus_paths: reg.focus_paths.clone(),
            reason: RegReason::Update,
        });
        let mut history: Vec<IndexRevision> = if args.include_history && history_limit > 0 {
            revisions(conn, &id, Some(current.seq), history_limit)?.iter().map(revision).collect()
        } else {
            Vec::new()
        };
        history.reverse();
        let mut current = current;
        if let Some(words) = owners.words(actor, &row)? {
            tell(&mut current, &words);
            history.iter_mut().for_each(|r| tell(r, &words));
        }
        // One listed by a grant alone is read, never asked (`peer_sees`);
        // the rest as `thread_ask_peer` takes them ([`peer_refusal`]).
        let can_ask_peer = !passed_via_grant
            && viewer.id() != Some(&row.id)
            && peer_refusal(conn, &mut cache, asker.as_ref(), &row, || match &viewer.thread {
                Some(me) => crate::reduce::assistant::hive_peers_in(conn, &mut owners, &mut circles, me, &row),
                None => Ok(false),
            })?
            .is_none();
        out.push((
            IndexEntry {
                thread: row.id.clone(),
                project: row.project.clone(),
                project_name: cache.project_name(conn, row.project.as_ref())?,
                role: role_ref(conn, &mut cache, &row.role)?,
                status: status_of(&reg.state),
                state: reg.state.clone(),
                hidden_check_in: row.origin.is_hidden_hub(),
                can_ask_peer,
                stale,
                registered_at: reg.registered_at,
                updated_at: reg.updated_at,
                verified_at: reg.verified_at,
                finished_at: reg.finished_at,
                stood_down_for: None,
                lineage: viewer.lineage(conn, &reg.lineage, &row.id)?,
                current,
                history,
                history_total: reg.revision_count,
                source: owners.attribution(actor, &row)?,
            },
            updated,
        ));
    }
    let next_cursor = match (more, out.last()) {
        (true, Some((entry, updated))) => Some(cursor_of(*updated, entry.thread.as_str())),
        _ => None,
    };
    Ok(ThreadsIndex { threads: out.into_iter().map(|(entry, _)| entry).collect(), next_cursor })
}

/// The thread that asks, as [`peer_refusal`] judges it: read once, for one
/// question or for every row of an index.
pub(crate) struct PeerAsker {
    project: Option<ProjectId>,
    /// It is its own project's Hive.
    hive: bool,
    /// It is a contact's conversation.
    contact: bool,
    /// It may ask a project's Hive at all: not a contact's conversation,
    /// nor a thread that only reads.
    writes: bool,
    /// Itself, where it is a workspace routine's run or a thread under one:
    /// it asks the owner's assistant thread, and what works for it, nothing.
    routine: Option<Box<Thread>>,
}

impl PeerAsker {
    pub(crate) fn of(conn: &Connection, cache: &mut RowCache, me: &Thread) -> R<PeerAsker> {
        let contact = me.contact_conversation();
        Ok(PeerAsker {
            project: me.project.clone(),
            hive: is_hive(conn, cache, me)?,
            contact,
            writes: !contact && !crate::reduce::ask::reads_only_in(conn, &me.id)?,
            routine: crate::reduce::assistant::is_workspace_routine_thread(conn, me)?.then(|| Box::new(me.clone())),
        })
    }

    /// Whether it is a workspace routine's run (or under one) and `row` the
    /// owner's assistant thread, or a thread that works for it
    /// (`run::routine_kept_from_assistant`).
    fn kept_from_assistant(&self, conn: &Connection, row: &Thread) -> R<bool> {
        match &self.routine {
            Some(me) => crate::reduce::assistant::is_assistants_beside(conn, me, row),
            None => Ok(false),
        }
    }
}

/// Why `thread_ask_peer` (`reduce::run`) refuses a question to `row`, if it
/// does: the one judge of who asks whom, for the reducer and for the
/// index's `can_ask_peer` alike, so the index offers only what the reducer
/// takes. Asked only of a thread the asker sees (`run::peer_sees`) that is
/// not itself: it tells what `row` is. Never of the moment: an asked thread
/// held by a blocking ask of its own answers once that ask closes, and a
/// blocking question needs a running turn of the asker's.
///
/// With no `asker` (the member, the hub: they ask none), what `row` alone
/// refuses of anyone. `shares` says whether the asker and `row` share a
/// live hive mind, each seeing the other (`assistant::hive_peers`), read
/// only when one of them is a contact's conversation.
pub(crate) fn peer_refusal(
    conn: &Connection,
    cache: &mut RowCache,
    asker: Option<&PeerAsker>,
    row: &Thread,
    shares: impl FnOnce() -> R<bool>,
) -> R<Option<Rejected>> {
    let refused = |why: &str| Ok(Some(Rejected::not_allowed(why)));
    // A workspace routine's run that sees the owner's assistant thread (a
    // run of his own routine) asks it nothing, nor a thread that works for
    // it: it hands over what it found.
    if let Some(asker) = asker {
        if asker.kept_from_assistant(conn, row)? {
            return refused(crate::reduce::run::WORKSPACE_ROUTINE_A2A_ONLY);
        }
    }
    // As `run::takes_turns` has it.
    if row.state == ThreadState::Archived {
        return Ok(Some(Rejected::conflict(crate::reduce::run::THREAD_ARCHIVED)));
    }
    // Any thread of the workspace, in any project. A project's threads that
    // are not its Hive ask its Hive with an ask; a peer Hive thread of the
    // same project, another project's thread that writes (its Hive or a
    // worker), or the owner's thread outside projects, asks it directly
    // (internal coordination, never through the owner's assistant or Inbox).
    if let Some(id) = &row.project {
        match cache.project(conn, id)? {
            None => return Ok(Some(Rejected::not_found(RowRef::new(RowKind::Project, id.as_str())))),
            Some(project) if project.state == ProjectState::Archived => {
                return Ok(Some(Rejected::conflict(crate::reduce::run::ITS_PROJECT_ARCHIVED)));
            }
            Some(_) => {}
        }
        if is_hive(conn, cache, row)? {
            if asker.is_some_and(|asker| asker.project.as_ref() == Some(id) && !asker.hive) {
                return refused("a question for Hive is an ask: use ask.raise");
            }
            if row.origin.is_hidden_hub() {
                return refused("a check-in thread does not answer peer questions; ask a discussion thread or open one with discussion_create");
            }
            // Any thread of another project it sees (its Hive or a
            // worker, HM-10), or the owner's thread outside projects; never
            // a contact's conversation, nor a thread that only reads
            // (wherever it is, as `discussion_create` has it), which flags
            // what it found to its own Hive.
            if asker.is_some_and(|asker| !asker.writes) {
                return refused(
                    "only another project's thread that writes, or the owner's thread outside projects, asks a project's Hive directly; ask your own Hive with ask.raise",
                );
            }
        }
    }
    // A contact's conversation answers its contact: it asks and is asked
    // only by a thread of the live hive mind it shares, each seeing the
    // other (Assistant Hive Mind S2: the owner's own thread, or another
    // contact's conversation in its circle), never by work.
    if (row.contact_conversation() || asker.is_some_and(|asker| asker.contact)) && !shares()? {
        return refused(if row.contact_conversation() {
            "a contact's conversation answers peer questions only from the threads of the hive mind it shares"
        } else {
            "a contact's conversation asks peer questions only of the threads of the hive mind it shares"
        });
    }
    Ok(None)
}

/// Whether `row` is its project's Hive (`may::hive`), its project and role
/// read once each per index.
fn is_hive(conn: &Connection, cache: &mut RowCache, row: &Thread) -> R<bool> {
    let (Some(project), Some(role)) = (&row.project, &row.role) else { return Ok(false) };
    cache.project(conn, project)?;
    cache.role(conn, role)?;
    Ok(match (&cache.projects[project], &cache.roles[role]) {
        (Some(project), Some(role)) => crate::derive::is_hive(project, row, Some(role)),
        _ => false,
    })
}

// ------------------------------------------------------------------ Memory

/// From when a thread's work is remembered: `None` when its project's
/// memory is off, else the time its memory came on (0: from the start).
pub(crate) fn remembered_from(conn: &Connection, row: &Thread) -> R<Option<Millis>> {
    let Some(project) = &row.project else { return Ok(Some(0)) };
    Ok(match ctx::get::<Project>(conn, project.as_str())? {
        Some(p) => p.settings.memory.remembered_from(),
        None => Some(0),
    })
}

/// A Memory question from a thread whose own project's memory is off is
/// refused: its threads have no memory.
fn may_recall(conn: &Connection, viewer: &Viewer) -> R<()> {
    if let Some(me) = &viewer.thread {
        if remembered_from(conn, me)?.is_none() {
            return invalid("memory is off for the thread's project: its threads have no memory");
        }
    }
    Ok(())
}

/// Memory's filter as it holds for `actor`: see `SqliteStore::recall_held`.
pub(crate) fn recall_held(conn: &Connection, actor: &Actor, filter: &RecallFilter) -> R<RecallFilter> {
    let viewer = Viewer::of(conn, actor)?;
    may_recall(conn, &viewer)?;
    crate::reduce::assistant::held_filter(conn, actor, filter)
}

/// The most revisions of a thread its work history gives, the newest.
const HISTORY_MOST: u32 = 1_000;

fn history_from(conn: &Connection, reg: &ThreadRegistration, since: Millis) -> R<WorkHistory> {
    let history: Vec<IndexRevision> =
        revisions(conn, reg.thread.as_str(), None, HISTORY_MOST)?.iter().filter(|r| r.at >= since).map(revision).collect();
    Ok(WorkHistory {
        current: WorkNow {
            title: reg.current_title.clone(),
            short_desc: reg.current_desc.clone(),
            focus_paths: reg.focus_paths.clone(),
            updated_at: reg.updated_at,
            finished_at: reg.finished_at,
        },
        lineage: reg.lineage.clone(),
        history,
    })
}

/// A revision of a contact's conversation, its words as a thread is told
/// them ([`pill_proto::ContactWords`]).
fn tell(revision: &mut IndexRevision, words: &pill_proto::ContactWords) {
    revision.title = words.title(&revision.title);
    revision.short_desc = words.text(&revision.short_desc, pill_proto::MAX_REG_DESC_CHARS);
}

/// [`tell`] for all of a work history.
fn tell_history(history: &mut WorkHistory, words: &pill_proto::ContactWords) {
    history.current.title = words.title(&history.current.title);
    history.current.short_desc = words.text(&history.current.short_desc, pill_proto::MAX_REG_DESC_CHARS);
    history.history.iter_mut().for_each(|r| tell(r, words));
}

/// The thread Memory is asked to read by name, as this caller may know of
/// it. One it may not see reads exactly as an id that names nothing: one
/// across a sealed compartment (`Viewer::sees`), and one the assistant
/// holds from a thread (`assistant::holds_from`: a contact's conversation,
/// the owner's own), each refused `NotFound(Thread)`, word for word what a
/// missing id is: [`Viewer::sees_id`], the rule a lineage and the index's
/// lineage filters are held to and `peer_sees` holds a thread's asks of
/// another to, so neither of these reads tells a hidden thread from a
/// missing one. A removed thread is no thread here.
fn recalled_thread(conn: &Connection, viewer: &mut Viewer, thread: &ThreadId) -> R<Thread> {
    let missing = || Rejected::not_found(RowRef::new(RowKind::Thread, thread.to_string()));
    let Some(row) = ctx::get::<Thread>(conn, thread.as_str())? else { return ctx::no(missing()) };
    if !viewer.sees_id(conn, &row.id)? {
        return ctx::no(missing());
    }
    Ok(row)
}

/// A thread's work history as Memory gives it to this caller: `None` when
/// it has no registration, or none Memory may read (its project's memory
/// off, or every revision from before it came on). Refused as no thread
/// at all when the caller may not see it (`recalled_thread`).
pub(crate) fn work_history(conn: &Connection, actor: &Actor, thread: &ThreadId) -> R<Option<WorkHistory>> {
    let mut viewer = Viewer::of(conn, actor)?;
    may_recall(conn, &viewer)?;
    let row = recalled_thread(conn, &mut viewer, thread)?;
    let Some(since) = remembered_from(conn, &row)? else { return Ok(None) };
    let Some(reg) = load(conn, thread.as_str())? else { return Ok(None) };
    let mut history = history_from(conn, &reg, since)?;
    history.lineage = viewer.lineage(conn, &history.lineage, &row.id)?;
    if let Some(words) = crate::reduce::assistant::Owners::of(conn)?.words(actor, &row)? {
        tell_history(&mut history, &words);
    }
    Ok((!history.history.is_empty()).then_some(history))
}

/// Whether Memory may read this thread for this caller, its transcript
/// included: the caller's own project remembers, the caller sees the
/// thread, and the thread's project's memory is on. Gives the time its
/// memory came on from (0: from the start). A thread the caller may not
/// see is refused as no thread at all (`recalled_thread`); a hidden
/// check-in the hub has swept, to a caller that may read what it left, as
/// what it was ([`swept_check_in`]).
pub(crate) fn recall_gate(conn: &Connection, actor: &Actor, thread: &ThreadId) -> R<Millis> {
    let mut viewer = Viewer::of(conn, actor)?;
    may_recall(conn, &viewer)?;
    let swept = swept_check_in(conn, &viewer, thread)?;
    let row = match &swept {
        Some(gone) => gone.clone(),
        None => recalled_thread(conn, &mut viewer, thread)?,
    };
    match remembered_from(conn, &row)? {
        Some(_) if swept.is_some() => invalid(format!(
            "thread {thread} was an archived hidden check-in worker whose transcript was removed after aging out; its asks, pages, notices, and decisions can still be read directly"
        )),
        Some(since) => Ok(since),
        None => invalid(format!("memory is off for the project of {thread}: its sessions are not found")),
    }
}

/// The kept row of a project's hidden check-in the hub has swept, where the
/// caller may read what it left (`swept::sees_swept_hidden_worker`): a
/// thread as that has it, the member, the hub and an outside caller any.
/// None for every other thread, so one the caller may not see still reads
/// as one that is not there.
fn swept_check_in(conn: &Connection, viewer: &Viewer, thread: &ThreadId) -> R<Option<Thread>> {
    if ctx::get::<Thread>(conn, thread.as_str())?.is_some() {
        return Ok(None);
    }
    let Some(row) = any_thread(conn, thread.as_str())?.filter(|row| row.origin.is_hidden_hub() && row.project.is_some()) else { return Ok(None) };
    let seen = match (&viewer.thread, &viewer.reach) {
        (Some(me), Some(mine)) => crate::reduce::swept::sees_swept_hidden_worker(conn, Some(&me.id), mine, thread)?.is_some(),
        (None, None) => true,
        _ => false,
    };
    Ok(seen.then_some(row))
}

/// Which of these thread ids this caller may see, by the rule a lineage
/// and `recall_gate` hold to ([`Viewer::sees_id`]): a thread across a
/// sealed compartment, one the assistant holds from the caller (live or
/// removed) and an id with no row are left out; its own id is kept. One
/// viewer for the whole batch, and each id looked at once however often it
/// is given. The member, the hub and an outside caller see every id given;
/// a routine's run is refused, as it is by [`Viewer::of`].
pub(crate) fn sees_thread_ids(conn: &Connection, actor: &Actor, ids: &[ThreadId]) -> R<HashSet<ThreadId>> {
    let mut viewer = Viewer::of(conn, actor)?;
    let mut checked: HashSet<&ThreadId> = HashSet::new();
    let mut seen = HashSet::new();
    for id in ids {
        if checked.insert(id) && viewer.sees_id(conn, id)? {
            seen.insert(id.clone());
        }
    }
    Ok(seen)
}

/// When a thread's revisions went on, as [`search`] holds each to a range:
/// their numbers and times alone, never their words.
struct Spans {
    /// From when the thread is remembered ([`remembered_from`]).
    since: Millis,
    /// Each revision [`history_from`] gives, oldest first: its number and
    /// when it was written.
    revisions: Vec<(i64, Millis)>,
    /// When the last of them was last known current.
    last: Millis,
}

impl Spans {
    /// The spans of a thread [`search`] found a revision of: none where no
    /// revision of it is ever found for this caller (it is gone or outside
    /// `scope`, its project's memory is off, the caller may not see it, or
    /// it has no registration).
    fn of(conn: &Connection, viewer: &mut Viewer, scope: &ProjectScope, id: &str) -> R<Option<Spans>> {
        let Some(row) = ctx::get::<Thread>(conn, id)? else { return Ok(None) };
        if !scope.passes(row.project.as_ref()) {
            return Ok(None);
        }
        let Some(since) = remembered_from(conn, &row)? else { return Ok(None) };
        if !viewer.sees(conn, &row)? {
            return Ok(None);
        }
        let Some(reg) = load(conn, id)? else { return Ok(None) };
        let mut stmt = conn.prepare_cached("SELECT seq, at FROM thread_registry_history WHERE thread_id = ?1 ORDER BY seq DESC LIMIT ?2")?;
        let mut revisions: Vec<(i64, Millis)> = stmt.query_map(rusqlite::params![id, HISTORY_MOST], |row| Ok((row.get(0)?, row.get(1)?)))?.collect::<Result<_, _>>()?;
        revisions.retain(|(_, at)| *at >= since);
        revisions.reverse();
        Ok(Some(Spans { since, revisions, last: reg.last_fresh_at().max(reg.finished_at.unwrap_or(0)) }))
    }

    /// Whether the revision `seq` went on in `range`: from when it was
    /// written to when the next took its place, the last to when the
    /// registration was last known current. Never one from before its
    /// project's memory came on.
    fn within(&self, seq: i64, range: &TimeRange) -> bool {
        let Ok(at) = self.revisions.binary_search_by_key(&seq, |(seq, _)| *seq) else { return false };
        let from = self.revisions[at].1;
        let until = self.revisions.get(at + 1).map_or(self.last, |(_, next)| *next);
        range.overlaps(from, until.max(from))
    }
}

/// Memory's search of every revision of every registration, best first,
/// one hit a thread (its best revision that went on in `range`: from when
/// it was written to when the next took its place, the last to when the
/// registration was last known current).
pub(crate) fn search(conn: &Connection, actor: &Actor, words: &str, filter: &RecallFilter, range: &TimeRange, limit: u32) -> R<Vec<RegistryHit>> {
    let mut viewer = Viewer::of(conn, actor)?;
    may_recall(conn, &viewer)?;
    // Where it looks by project: what is named, else the soft defaults.
    let scope = crate::reduce::assistant::recall_scope(conn, actor, filter)?;
    // A contact's assistant reads only its own contact's memories.
    let held = crate::reduce::assistant::held_filter(conn, actor, filter)?;
    let filter = &held;
    let mut owners = crate::reduce::assistant::Owners::of(conn)?;
    let mut cache = RowCache::default();
    let Some(query) = fts_query(words) else {
        return invalid("`query` has no words to look for");
    };
    let limit = limit.clamp(1, 100) as usize;
    let mut stmt = conn.prepare_cached(
        "SELECT thread_id, seq, snippet(thread_registry_fts, -1, '[', ']', '…', 16) FROM thread_registry_fts \
         WHERE thread_registry_fts MATCH ? ORDER BY rank",
    )?;
    let mut rows = stmt.query([query])?;
    let mut hits: Vec<RegistryHit> = Vec::new();
    // The threads with nothing more to give: found already, or never
    // found by any of their revisions.
    let mut done: BTreeSet<String> = BTreeSet::new();
    // Each thread that may still be found, looked at once however many of
    // its revisions match: a range leaves out many of a busy thread's, each
    // a match of its own, so its history is read only once one is in it.
    let mut spans: HashMap<String, Spans> = HashMap::new();
    while let Some(found) = rows.next()? {
        let id: String = found.get(0)?;
        if done.contains(&id) {
            continue;
        }
        if !spans.contains_key(&id) {
            let Some(span) = Spans::of(conn, &mut viewer, &scope, &id)? else {
                done.insert(id);
                continue;
            };
            spans.insert(id.clone(), span);
        }
        let seq: i64 = found.get(1)?;
        // Another revision of the thread may still match.
        let Some(since) = spans.get(&id).filter(|span| span.within(seq, range)).map(|span| span.since) else {
            continue;
        };
        let (Some(row), Some(reg)) = (ctx::get::<Thread>(conn, &id)?, load(conn, &id)?) else { continue };
        let mut history = history_from(conn, &reg, since)?;
        let Some(mut matched) = history.history.iter().find(|r| i64::from(r.seq) == seq).cloned() else {
            continue;
        };
        let mut snippet: String = found.get(2)?;
        history.lineage = viewer.lineage(conn, &history.lineage, &row.id)?;
        done.insert(id);
        if !owners.passes(filter, &row)? {
            continue;
        }
        if let Some(words) = owners.words(actor, &row)? {
            let kept = matched.clone();
            tell(&mut matched, &words);
            // The marks of what matched may fall inside a name or an address,
            // where neither is found to be made safe: told whole instead.
            if (&matched.title, &matched.short_desc) != (&kept.title, &kept.short_desc) {
                snippet = format!("{}: {}", matched.title, matched.short_desc);
            }
            tell_history(&mut history, &words);
        }
        let source = owners.attribution(actor, &row)?;
        hits.push(RegistryHit {
            thread: row.id.clone(),
            project: row.project.clone(),
            project_name: cache.project_name(conn, row.project.as_ref())?,
            snippet: source.prefix(&snippet),
            matched,
            timeline: history.history.clone(),
            registration: history,
            source,
        });
        if hits.len() >= limit {
            break;
        }
    }
    Ok(hits)
}

/// The threads that went on from past sessions ([`from_sessions`]; one
/// parameter: their origins, a JSON list): each session looked up on
/// `schema::THREAD_IMPORTED_FROM`, written exactly so, then that thread's
/// registration by its key. `CROSS JOIN` holds SQLite to that order: on a
/// record without statistics (every live one) it may otherwise start from
/// every registration there is.
pub(crate) const FROM_SESSIONS: &str = "SELECT t.body FROM (SELECT DISTINCT value FROM json_each(?)) o CROSS JOIN r_thread t CROSS JOIN thread_registry g \
     WHERE CASE WHEN json_extract(t.body, '$.origin.kind') = 'import' THEN json_extract(t.body, '$.origin.from') END = o.value \
     AND t.gone = 0 AND g.thread_id = t.id";

/// The threads that went on from these past sessions (by their origin,
/// `pill_hub::past::origin_of`), each with its work history, for the
/// member, who sees every thread: their lineage is whole. Every live
/// thread is given, so a session is always placed by its thread's project:
/// one whose project's memory is off comes with none of its revisions (and
/// its session is then held back by that project's memory, never taken as
/// one of its folder's); Memory shows such a thread to no caller.
pub(crate) fn from_sessions(conn: &Connection, origins: &[String]) -> R<Vec<(String, ThreadId, WorkHistory)>> {
    if origins.is_empty() {
        return Ok(Vec::new());
    }
    let wanted = serde_json::to_string(origins)?;
    let mut stmt = conn.prepare_cached(FROM_SESSIONS)?;
    let bodies: Vec<String> = stmt.query_map([wanted], |row| row.get(0))?.collect::<Result<_, _>>()?;
    let mut out = Vec::new();
    for body in bodies {
        let row: Thread = serde_json::from_str(&body)?;
        let ThreadOrigin::Import { from } = &row.origin else { continue };
        let Some(reg) = load(conn, row.id.as_str())? else { continue };
        // Memory off: none of its revisions. Its thread is only there to
        // place the session; Memory shows it to no caller (`recall_gate`).
        let since = remembered_from(conn, &row)?.unwrap_or(Millis::MAX);
        let history = history_from(conn, &reg, since)?;
        out.push((from.clone(), row.id.clone(), history));
    }
    Ok(out)
}

/// What the hub puts before the message of a turn that starts, about its
/// registration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preamble {
    pub text: String,
    /// It is the hourly reminder: stamp it with `hub.registry_nudged`.
    pub stamp: bool,
}

/// The note before a project or Hive thread's turn: the hourly reminder
/// when it was last known registered as it is `every` ago (made that long
/// ago with no registration: the reminder to register), and it was not
/// reminded in the last `every`, as `nudge_running` steers a running turn.
/// Nothing to register first: a thread is registered from its first
/// message (or as a project's thread's first turn starts), and
/// `thread_register` is there to say more. Nor before its first turn while
/// its registration is the one the record wrote, untouched: however long it
/// waited in the queue, it has done nothing to check in about yet. Nor for
/// a quiet thread (HM-1): one whose last turn ended over `every` ago and
/// that holds no claim on an open item ([`crate::reduce::registry::busy`]).
/// Never for a discussion ([`crate::reduce::registry::discussion`]).
pub(crate) fn preamble(conn: &Connection, thread: &ThreadId, now: Millis, every: Millis) -> R<Option<Preamble>> {
    let Some(row) = ctx::get::<Thread>(conn, thread.as_str())? else { return Ok(None) };
    if !reminded(&row, now) || every <= 0 || crate::reduce::registry::discussion(conn, &row)? {
        return Ok(None);
    }
    let reg = load(conn, thread.as_str())?;
    if row.last_turn.is_none() && record_written(conn, &row, reg.as_ref())? {
        return Ok(None);
    }
    if now - last_fresh(conn, thread.as_str(), reg.as_ref())? < every {
        return Ok(None);
    }
    if last_nudged(conn, thread.as_str())?.is_some_and(|at| now - at < every) {
        return Ok(None);
    }
    if !crate::reduce::registry::busy(conn, &row, now, every)? {
        return Ok(None);
    }
    Ok(Some(Preamble { text: crate::reduce::registry::reminder(reg.as_ref()), stamp: true }))
}

/// A registration as it stands, for whoever may read every row.
pub(crate) fn registration(conn: &Connection, thread: &ThreadId) -> R<Option<ThreadRegistration>> {
    load(conn, thread.as_str())
}

/// Every revision of a registration, oldest first.
pub(crate) fn history(conn: &Connection, thread: &ThreadId) -> R<Vec<ThreadRegRevision>> {
    revisions(conn, thread.as_str(), None, 1_000)
}

/// What a registration's revisions say in brief, read without its history
/// ([`summary`]): whether a thread or the member wrote one of them (never
/// only the hub's own), whether one of those wrote a description of its
/// own, and the latest one's reason.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RegistrationSummary {
    pub has_non_hub_revision: bool,
    /// A revision that kept the description the one before it had (a
    /// `thread_register` of paths alone) wrote none: the hub's words stay
    /// the hub's.
    pub has_non_hub_desc: bool,
    pub latest_reason: Option<RegReason>,
}

/// A registration's [`RegistrationSummary`], read on the primary key
/// `(thread_id, seq)` without reading any revision whole: one reverse seek
/// for the latest reason, and two scans of the thread's range, one that
/// stops at the first revision not the hub's and one at the first such that
/// wrote its description (each to its end only where there is none). A thread never registered has the default.
pub(crate) fn summary(conn: &Connection, thread: &ThreadId) -> R<RegistrationSummary> {
    Ok(RegistrationSummary {
        has_non_hub_revision: has_non_hub_revision(conn, thread.as_str())?,
        has_non_hub_desc: has_non_hub_desc(conn, thread.as_str())?,
        latest_reason: latest_reason(conn, thread.as_str())?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_become_a_quoted_query() {
        assert_eq!(fts_query("gateway pick.rs").as_deref(), Some("\"gateway\" \"pick\" \"rs\""));
        assert_eq!(fts_query("  ;; "), None);
        assert_eq!(fts_query("say \"hi\"").as_deref(), Some("\"say\" \"hi\""));
    }

    #[test]
    fn a_short_last_word_or_a_number_is_never_the_start_of_a_word() {
        for whole in ["1", "42", "2026", "a", "go", "step_1", "部", "11Ⓐ", "Ⓐ"] {
            assert_eq!(fts_query(&format!("phase {whole}")), Some(format!("\"phase\" \"{whole}\"")));
        }
        for start in ["queued", "api", "q3x", "job_start", "部署", "배포"] {
            assert_eq!(fts_query(&format!("1 {start}")), Some(format!("\"1\" \"{start}\"*")));
        }
    }

    #[test]
    fn paths_overlap_when_one_holds_the_other() {
        assert!(overlap("crates/hub/src/gateway.rs", "crates/hub"));
        assert!(overlap("crates/hub", "Crates/Hub/src/gateway.rs"));
        assert!(!overlap("crates/hub", "crates/record"));
        assert!(!overlap("", "x"));
    }
}
