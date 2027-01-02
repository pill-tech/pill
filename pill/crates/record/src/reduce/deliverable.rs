//! `deliverable.*`: deliverables registered, their revisions committed,
//! proposed and resolved, notes anchored on them, sent in batches and
//! resolved, and what notices and asks pin; and the `deliverables.*` reads.
//!
//! Who may touch which deliverable, the same for every command and read:
//!
//! - A contact's conversation, a routine's run or an outside caller:
//!   nothing.
//! - A project's thread: its own project's alone, while its whole reach
//!   sees its project (a straddler sees none). Another project named is
//!   refused before it is looked up.
//! - A thread outside projects: only the owner's own (his assistant, his
//!   routines' runs, their helpers: `board::owners_outside_projects`)
//!   reaches projects' deliverables from outside, each open project its
//!   whole reach sees, as a project's board is read
//!   (`board::owners_board`). Any other thread outside projects reaches no
//!   project's deliverable at all. Of the deliverables outside projects,
//!   the owner's own threads see every one; any other sees those work
//!   registered alone (`DeliverableScope`), as outward actions split them.
//! - The member and the hub: every one.
//!
//! A deliverable the caller may not see reads exactly as one that is not
//! there, and so do its revisions and notes. A draft note is its author's
//! alone until it is sent.
//!
//! An agent never writes through a person's work: what it changes while a
//! person edits is `proposed`, the head stays where it is, and a thread
//! never accepts its own proposal.
//!
//! What a deliverable's bytes are, the same for everyone: a thread
//! registers a file on a machine only inside the folders it may read there
//! (`thread_reads_on`), never one that holds secrets, and never on another
//! project's Agent-Managed server (`node_reached`); and a revision kept
//! as a machine's snapshot is of the deliverable's own file alone, never
//! another machine's or another path's. A kept file has no row here (the
//! hub keeps it, and whose it is and where it was carried): the hub holds
//! a thread's read of one to the files it may read, so an id a thread
//! names reads nothing it could not read already.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use pill_proto::command::{AskWithdraw, NoticeDismiss};
use pill_proto::*;
use rusqlite::types::Value as Sql;
use rusqlite::{Connection, OptionalExtension};
use serde_json::{json, Value};

use crate::ctx::{self, conflict, invalid, no, not_allowed, Ctx, Stop, Stored, R};

// ------------------------------------------------------------------ rows

impl Stored for Deliverable {
    const KIND: RowKind = RowKind::Deliverable;
    fn key(&self) -> String {
        self.id.to_string()
    }
    fn revs(&mut self) -> (&mut Revision, &mut Revision) {
        (&mut self.rev, &mut self.created_rev)
    }
    fn cols(&self) -> Vec<Sql> {
        vec![
            ctx::text(self.project.as_ref()),
            ctx::text(self.thread.as_ref()),
            ctx::text(self.outcome.as_ref()),
            Sql::Text(source_key(self.project.as_ref(), self.scope, &self.source)),
            Sql::Integer(self.archived as i64),
            Sql::Integer(self.updated_at),
            Sql::Text(self.scope.as_str().to_owned()),
        ]
    }
}

impl Stored for DeliverableRevision {
    const KIND: RowKind = RowKind::DeliverableRevision;
    fn key(&self) -> String {
        self.id.to_string()
    }
    fn revs(&mut self) -> (&mut Revision, &mut Revision) {
        (&mut self.rev, &mut self.created_rev)
    }
    fn cols(&self) -> Vec<Sql> {
        vec![Sql::Text(self.deliverable.to_string()), Sql::Integer(self.seq as i64), Sql::Text(self.state.as_str().to_owned())]
    }
}

impl Stored for DeliverableNote {
    const KIND: RowKind = RowKind::DeliverableNote;
    fn key(&self) -> String {
        self.id.to_string()
    }
    fn revs(&mut self) -> (&mut Revision, &mut Revision) {
        (&mut self.rev, &mut self.created_rev)
    }
    fn cols(&self) -> Vec<Sql> {
        vec![
            Sql::Text(self.deliverable.to_string()),
            Sql::Text(self.revision.to_string()),
            Sql::Text(self.status.as_str().to_owned()),
            Sql::Text(self.batch_state.as_str().to_owned()),
            Sql::Text(actor_key(&self.author)),
        ]
    }
}

impl Stored for DeliverablePin {
    const KIND: RowKind = RowKind::DeliverablePin;
    fn key(&self) -> String {
        self.subject.key()
    }
    fn revs(&mut self) -> (&mut Revision, &mut Revision) {
        (&mut self.rev, &mut self.created_rev)
    }
    fn cols(&self) -> Vec<Sql> {
        vec![ctx::text(self.project.as_ref())]
    }
}

/// What a deliverable is found by within its project: the same source in
/// the same project is the same deliverable. Outside projects, the
/// owner's and work's are each their own, so registering one never
/// answers with the other's.
fn source_key(project: Option<&ProjectId>, scope: DeliverableScope, source: &DeliverableSource) -> String {
    match project {
        Some(project) => format!("{project}|{}", source.key()),
        None => format!("|{}|{}", scope.as_str(), source.key()),
    }
}

/// An actor as the `author` column keeps it.
fn actor_key(actor: &Actor) -> String {
    serde_json::to_string(actor).unwrap_or_default()
}

// ------------------------------------------------------------- who sees

/// Who is asking, as deliverables tell callers apart.
pub(crate) enum Who {
    /// The member or the hub.
    Member,
    /// A thread of a project: its own project alone.
    Project { own: ProjectId, row: Box<Thread> },
    /// A thread outside projects, not a contact's; `owners`: the owner's
    /// own (`board::owners_outside_projects`).
    Outside { row: Box<Thread>, owners: bool },
}

impl Who {
    /// Whether it may see the work of `project` (none: work outside
    /// projects, of `scope`).
    fn sees(&self, conn: &Connection, project: Option<&ProjectId>, scope: DeliverableScope) -> R<bool> {
        Ok(match self {
            Who::Member => true,
            Who::Project { own, row } => project == Some(own) && crate::outward::sees_project(conn, row, own)?,
            Who::Outside { row, owners } => match project {
                // As a project's board: the owner's own threads alone.
                Some(project) => *owners && crate::outward::outside_sees(conn, row, project)?.is_some(),
                None => crate::outward::sees_projectless(conn, row)? && (*owners || scope == DeliverableScope::Work),
            },
        })
    }

    /// Whose a deliverable it registers outside projects is.
    fn scope(&self) -> DeliverableScope {
        match self {
            Who::Member | Who::Outside { owners: true, .. } => DeliverableScope::Owner,
            Who::Project { .. } | Who::Outside { owners: false, .. } => DeliverableScope::Work,
        }
    }

    fn thread(&self) -> Option<&ThreadId> {
        match self {
            Who::Member => None,
            Who::Project { row, .. } | Who::Outside { row, .. } => Some(&row.id),
        }
    }

    fn row(&self) -> Option<&Thread> {
        match self {
            Who::Member => None,
            Who::Project { row, .. } | Who::Outside { row, .. } => Some(row),
        }
    }
}

/// Whether the caller sees `other` across no sealed wall, either way, as
/// a notice's thread is checked (`setting::notice_thread_seen`).
fn thread_seen(ctx: &Ctx, who: &Who, other: &Thread) -> R<bool> {
    let Some(mine) = who.row() else { return Ok(true) };
    if mine.id == other.id {
        return Ok(true);
    }
    Ok(sees_thread(&super::reach::reaching(ctx, mine)?, &super::reach::reaching(ctx, other)?))
}

/// A thread a deliverable or its notes name: of its project, seen by the
/// caller across no sealed wall, and outside projects the caller itself
/// unless the member names it. Any other reads as not there.
fn thread_named(ctx: &Ctx, who: &Who, project: Option<&ProjectId>, thread: &ThreadId) -> R<ThreadId> {
    let fits = match ctx.get::<Thread>(thread.as_str())? {
        Some(row) => row.project.as_ref() == project && (matches!(who, Who::Member) || project.is_some() || who.thread() == Some(thread)) && thread_seen(ctx, who, &row)?,
        None => false,
    };
    if !fits {
        return not_found(RowKind::Thread, thread.as_str());
    }
    Ok(thread.clone())
}

/// The caller, or why it may not touch deliverables at all.
pub(crate) fn who(conn: &Connection, actor: &Actor) -> R<Who> {
    match actor {
        Actor::Member { .. } | Actor::Hub => Ok(Who::Member),
        Actor::Thread { thread } => {
            let row: Thread = ctx::need(conn, thread.as_str())?;
            if crate::outward::contacts(conn, &row)? {
                return not_allowed("a contact's conversation works on no deliverables");
            }
            Ok(match row.project.clone() {
                Some(own) => Who::Project { own, row: Box::new(row) },
                None => {
                    let owners = crate::board::owners_outside_projects(conn, &row)?;
                    Who::Outside { row: Box::new(row), owners }
                }
            })
        }
        Actor::Routine { .. } => not_allowed("a routine's run works on deliverables from its thread"),
        Actor::Outside { .. } => not_allowed("deliverables are the workspace's"),
        Actor::Page { .. } => not_allowed("a view works on no deliverables"),
    }
}

fn not_found<T>(kind: RowKind, id: &str) -> R<T> {
    no(Rejected::not_found(RowRef::new(kind, id)))
}

/// A deliverable the caller sees; one it may not see reads as not there.
fn seen(conn: &Connection, who: &Who, id: &DeliverableId) -> R<Deliverable> {
    match ctx::get::<Deliverable>(conn, id.as_str())? {
        Some(found) if who.sees(conn, found.project.as_ref(), found.scope)? => Ok(found),
        _ => not_found(RowKind::Deliverable, id.as_str()),
    }
}

/// A deliverable `actor` sees, by the rule every deliverable command and
/// read holds (`who` and `seen`); one it may not see reads as not there.
pub(crate) fn visible_to(conn: &Connection, actor: &Actor, id: &DeliverableId) -> R<Deliverable> {
    seen(conn, &who(conn, actor)?, id)
}

/// Whether `actor` sees a deliverable, by the same rule: an actor that
/// works on no deliverables at all sees none.
pub(crate) fn actor_sees(conn: &Connection, actor: &Actor, deliverable: &Deliverable) -> R<bool> {
    match who_of(conn, actor)? {
        Some(who) => who_sees(conn, &who, deliverable),
        None => Ok(false),
    }
}

/// Who `actor` is as deliverables tell callers apart, or none when it may
/// work on no deliverables: looked up once to ask [`who_sees`] of many.
pub(crate) fn who_of(conn: &Connection, actor: &Actor) -> R<Option<Who>> {
    match who(conn, actor) {
        Ok(who) => Ok(Some(who)),
        Err(Stop::No(_)) => Ok(None),
        Err(other) => Err(other),
    }
}

/// Whether `who` (from [`who_of`]) sees `deliverable`.
pub(crate) fn who_sees(conn: &Connection, who: &Who, deliverable: &Deliverable) -> R<bool> {
    who.sees(conn, deliverable.project.as_ref(), deliverable.scope)
}

/// A revision of `deliverable`; any other (of another deliverable, or not
/// there) reads as not there.
pub(crate) fn revision_of(conn: &Connection, deliverable: &DeliverableId, id: &DeliverableRevisionId) -> R<DeliverableRevision> {
    match ctx::get::<DeliverableRevision>(conn, id.as_str())? {
        Some(found) if &found.deliverable == deliverable => Ok(found),
        _ => not_found(RowKind::DeliverableRevision, id.as_str()),
    }
}

/// A note the caller sees: of a deliverable it sees, and sent or its own.
fn note_seen(conn: &Connection, who: &Who, actor: &Actor, id: &DeliverableNoteId) -> R<(DeliverableNote, Deliverable)> {
    let missing = || not_found(RowKind::DeliverableNote, id.as_str());
    let Some(note) = ctx::get::<DeliverableNote>(conn, id.as_str())? else { return missing() };
    if note.batch_state == NoteBatchState::Draft && &note.author != actor {
        return missing();
    }
    match seen(conn, who, &note.deliverable) {
        Ok(deliverable) => Ok((note, deliverable)),
        Err(Stop::No(Rejected::NotFound { .. })) => missing(),
        Err(other) => Err(other),
    }
}

/// Whether the record's guard, run as the caller, lets it name what
/// `naming` names: a notice or an ask across a sealed wall, or held from
/// it, reads as not there.
fn guard_sees(ctx: &Ctx, naming: &Command) -> R<()> {
    match super::setting::guard(ctx, naming) {
        Err(Stop::No(Rejected::NotFound { row })) => no(Rejected::NotFound { row }),
        // Any other refusal is not of the row being out of its sight.
        Ok(()) | Err(Stop::No(_)) => Ok(()),
        Err(other) => Err(other),
    }
}

/// Rows of one kind that match `cond`, then `tail` (an order and a limit).
fn rows<T: Stored>(conn: &Connection, cond: &str, tail: &str, params: &[Sql]) -> R<Vec<T>> {
    let sql = format!("SELECT body FROM {} WHERE gone = 0 AND ({cond}) {tail}", crate::schema::table(T::KIND));
    let mut stmt = conn.prepare_cached(&sql)?;
    let mut found = stmt.query(rusqlite::params_from_iter(params.iter()))?;
    let mut out = Vec::new();
    while let Some(row) = found.next()? {
        let body: String = row.get(0)?;
        out.push(serde_json::from_str(&body)?);
    }
    Ok(out)
}

fn refused_archived<T>() -> R<T> {
    invalid("the deliverable is archived: bring it back first (`deliverable.archive` with `archived: false`)")
}

/// The thread told of notes on `deliverable`: `given`, or the
/// deliverable's own. One named must be of the deliverable's project; a
/// projectless one, the caller itself unless the member names it.
fn thread_told(ctx: &Ctx, who: &Who, deliverable: &Deliverable, given: Option<&ThreadId>) -> R<Option<ThreadId>> {
    let Some(thread) = given else {
        // Its own thread, while it is there.
        return Ok(match &deliverable.thread {
            Some(own) if ctx.exists(RowKind::Thread, own.as_str())? => Some(own.clone()),
            _ => None,
        });
    };
    Ok(Some(thread_named(ctx, who, deliverable.project.as_ref(), thread)?))
}

/// Whether the caller may name `place`: one it is told of across no
/// sealed wall, either way (`setting::reach_seen`): one whose reach covers
/// it, or, for work with no side in a sealed compartment, one that names
/// nothing sealed. Sealed work and a straddler are told of no open place
/// they do not cover, so such a place reads as one not there.
fn place_reached(ctx: &Ctx, who: &Who, place: &Place) -> R<bool> {
    let Some(mine) = who.row() else { return Ok(true) };
    let reaching = super::reach::reaching(ctx, mine)?;
    super::setting::reach_seen(ctx, &reaching, &place.reach)
}

/// Whether the caller may name `node`: one paired; and, for a thread, an
/// Agent-Managed server only where it admits the thread's work
/// ([`super::run::server_refuses`]). One it may not reads exactly as one
/// not there. The member and the hub name any.
fn node_reached(ctx: &Ctx, who: &Who, node: &NodeId) -> R<()> {
    let reached = ctx.exists(RowKind::Node, node.as_str())?
        && match who.row() {
            Some(row) => !super::run::server_refuses(ctx, row, &super::reach::reaching(ctx, row)?, node)?,
            None => true,
        };
    if reached {
        Ok(())
    } else {
        not_found(RowKind::Node, node.as_str())
    }
}

/// The folders `row` may read on `node`, as the hub holds its reads
/// there: its own task's paths and what the member let it read on that
/// node, the paths of the open items it holds a claim on, what its project
/// sends with its work, and the folder it works in when that is a folder
/// of `node` (the machine it runs on, else its place's: a folder of the
/// same name on another machine is not its). Each one a task may still
/// name (an older record's `~` or keys folder is left out); the folder it
/// works in may be one in Pill's state of a thread of its line
/// ([`super::item::workspace_lineage`]: a helper working in its
/// starter's `<W>/tree`), as `thread.create` let it be named, and that
/// folder alone: the rest of a line thread's own folder is read only
/// through the paths it was passed. Held to the folders it was allowed
/// (`FolderAccessMode::FineGrained`), only those
/// ([`super::folder_access::allowed_there`]): never a path it named for
/// itself or an item's, nor a folder a thread named past its own.
fn thread_reads_on(ctx: &Ctx, row: &Thread, node: &NodeId) -> R<Vec<String>> {
    if super::folder_access::held(ctx, row, Some(node))? {
        return super::folder_access::allowed_there(ctx, row, node);
    }
    let mut within = super::item::held_paths(ctx, row)?;
    let mut add = |paths: Vec<String>| {
        for path in paths {
            if !within.contains(&path) {
                within.push(path);
            }
        }
    };
    for grant in row.node_paths.iter().filter(|grant| &grant.node == node) {
        add(task_paths_ok(std::slice::from_ref(&grant.path)).unwrap_or_default());
    }
    for item in ctx.list::<Item>("claim_thread = ?", &[Sql::Text(row.id.to_string())])? {
        if item.state.owed() && item.claim.as_ref().is_some_and(|claim| claim.thread == row.id) {
            add(task_paths_kept(&item.paths));
        }
    }
    if let Some(project) = &row.project {
        if let Some(project) = ctx.get::<Project>(project.as_str())? {
            // A folder bound to another machine is not read on this one.
            add(pill_proto::sent_folder_paths_on_node(&project.settings.sent.folders, Some(node)));
        }
    }
    let runs_on = super::item::runs_on(ctx, row)?;
    if let Some(folder) = row.folder.as_deref().filter(|f| !f.trim().is_empty() && runs_on.as_ref() == Some(node)) {
        let line = super::item::workspace_lineage(ctx, row)?;
        let line: Vec<&str> = line.iter().map(String::as_str).collect();
        add(task_paths_ok_of(&[folder.to_owned()], &line).unwrap_or_default());
    }
    Ok(within)
}

/// Why a thread may not name `path` on a machine where it may read
/// `within`, if it may not: a path that climbs out with `..`, one not
/// named in full (from `/`, a drive, a share or `~`), one that holds
/// secrets, or one outside every folder it may read. A path in its `own`
/// folder in Pill's state (`~/.pill/node/threads/<own>`) is its to name,
/// as the machine reads it for it, and so is its folder where the machine
/// it runs on said it keeps them (`threads_dir`,
/// [`own_thread_workspace_path_under`], which never names one with a key or
/// a login inside it); another thread's,
/// even one it comes from, only inside the folders it may read (one it
/// works in, or was passed). A Windows `\` is read as `/`.
fn path_refused(path: &str, within: &[String], own: &str, threads_dir: Option<&str>) -> Option<String> {
    let bare = path.trim();
    let bare = bare.strip_prefix("file://").unwrap_or(bare);
    if bare.split(['/', '\\']).any(|part| part == "..") {
        return Some("a path may not climb out with `..`".into());
    }
    let b = bare.as_bytes();
    let full = bare.starts_with('/')
        || bare.starts_with("\\\\")
        || bare == "~"
        || bare.starts_with("~/")
        || bare.starts_with("~\\")
        || (b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/'));
    if !full {
        return Some(format!("{bare} is not a full path on its machine"));
    }
    let folded = bare.replace('\\', "/");
    if own_thread_workspace_path_under(&folded, own, threads_dir) {
        return None;
    }
    if normal_path(&folded).is_some_and(|normal| secret_as_read(&normal) && thread_workspace_of(&normal).is_none()) {
        return Some(format!("{bare} holds secrets, which are never read"));
    }
    let within: Vec<String> = within.iter().map(|folder| folder.replace('\\', "/")).collect();
    if !path_within(&folded, &within) {
        return Some(format!("{bare} is outside the folders this thread may read: name one inside them, or ask the member to register it"));
    }
    None
}

// ---------------------------------------------------------------- register

/// How many live deliverables a project has, and how many the work outside
/// projects has. Neither asks for `gone = 0`: a deliverable is archived,
/// never removed (`Ctx::remove` refuses one), and without it SQLite answers
/// both from the index `r_deliverable_i0` alone, reading no row.
pub(crate) const ACTIVE_DELIVERABLES_IN_PROJECT: &str = "SELECT COUNT(*) FROM r_deliverable WHERE project = ? AND archived = 0";
pub(crate) const ACTIVE_DELIVERABLES_OUTSIDE_PROJECTS: &str = "SELECT COUNT(*) FROM r_deliverable WHERE project IS NULL AND archived = 0";

fn active_deliverable_count(conn: &Connection, project: Option<&ProjectId>) -> R<i64> {
    Ok(match project {
        Some(pid) => conn.prepare_cached(ACTIVE_DELIVERABLES_IN_PROJECT)?.query_row([pid.as_str()], |row| row.get(0))?,
        None => conn.prepare_cached(ACTIVE_DELIVERABLES_OUTSIDE_PROJECTS)?.query_row([], |row| row.get(0))?,
    })
}

/// Room for one more live deliverable in `project` (or outside projects),
/// which keeps at most `cap`: refused when there is none, saying what to do
/// `instead`; else the warning it gets, from the `warn_at`th on.
fn room_for_one(conn: &Connection, project: Option<&ProjectId>, cap: i64, warn_at: i64, instead: &str) -> R<Option<String>> {
    let count = active_deliverable_count(conn, project)?;
    let whose = if project.is_some() { "project" } else { "workspace" };
    if count >= cap {
        return invalid(format!("{whose} is at {count}/{cap} active deliverables: archive older deliverables with `deliverable_archive`{instead}"));
    }
    let after = count + 1;
    Ok((after >= warn_at)
        .then(|| format!("{whose} is at {after}/{cap} active deliverables: archive older deliverables with `deliverable_archive` or reuse existing ones before hitting the cap")))
}

pub(crate) fn register(ctx: &mut Ctx, a: &DeliverableRegister) -> R<Output> {
    register_with_cap(ctx, a, DELIVERABLES_MOST, DELIVERABLES_WARN_AT)
}

/// [`register`], with at most `cap` live deliverables in one project (or
/// outside projects), each new one from the `warn_at`th on said to be near
/// it.
fn register_with_cap(ctx: &mut Ctx, a: &DeliverableRegister, cap: i64, warn_at: i64) -> R<Output> {
    let who = who(ctx.conn, &ctx.actor)?;
    if let Some(id) = &a.deliverable {
        let mut found = seen(ctx.conn, &who, id)?;
        link_existing_outcome(ctx, &mut found, a.outcome.as_ref(), true)?;
        return Ok(out(DeliverableOut::Registered { deliverable: found.id, created: false, head_revision: found.head_revision, outcome: found.outcome, warning: None }));
    }
    let project = match &who {
        Who::Member => match &a.project {
            Some(pid) => match ctx.get::<Project>(pid.as_str())? {
                Some(found) if found.state != ProjectState::Archived => Some(found.id),
                _ => return not_found(RowKind::Project, pid.as_str()),
            },
            None => None,
        },
        Who::Project { own, row } => {
            // Never looked up: another project, open, sealed or not there,
            // reads as no project (`setting::guard` leaves it to here).
            if let Some(other) = a.project.as_ref().filter(|pid| *pid != own) {
                return crate::outward::no_project(other);
            }
            if !crate::outward::sees_project(ctx.conn, row, own)? {
                return not_found(RowKind::Project, own.as_str());
            }
            Some(own.clone())
        }
        Who::Outside { row, owners } => match &a.project {
            // A project's deliverables are reached from outside by the
            // owner's own threads alone; for any other, no project is there.
            Some(pid) if !*owners => return crate::outward::no_project(pid),
            Some(pid) => match crate::outward::outside_sees(ctx.conn, row, pid)? {
                Some(found) => Some(found.id),
                None => return crate::outward::no_project(pid),
            },
            None if crate::outward::sees_projectless(ctx.conn, row)? => None,
            None => return not_allowed("this thread registers deliverables of the projects it works on: name `project`"),
        },
    };
    let new_says = "a new deliverable says its `name`, `media_type` and `source`";
    // The source first, checked and held to what the caller may read
    // before it is looked up, so no path is probed by asking for it.
    let Some(source) = &a.source else {
        return invalid(new_says);
    };
    source.check().or_else(invalid)?;
    let source = match source {
        DeliverableSource::Node { node, place, path } => {
            // A machine's files are the owner's: another member who named one
            // here would read it, and write over it, through the deliverable.
            if matches!(ctx.actor, Actor::Member { .. }) {
                ctx.owner("deliverable.register", "registers a file on a machine")?;
            }
            // A thread held to an Isolated VM (its running turn's or its
            // last's, whatever it is set to since, or that of the thread it
            // helps: `targets::caller_in_vm`) names no file on a machine: not
            // read for it, and never told whether one is registered there.
            if let Some(row) = who.row() {
                if super::targets::caller_in_vm(ctx, row)? {
                    return not_allowed("a thread inside an Isolated VM registers no file on a machine: send its content with `deliverable_commit`, kept as a file of the hub's");
                }
            }
            // Before its place and path, so neither says anything of a node
            // the caller may not name.
            node_reached(ctx, &who, node)?;
            if let Some(place) = place {
                // The node's own place, and one the caller may name.
                let reached = match ctx.get::<Place>(place.as_str())? {
                    Some(found) => found.node.as_ref() == Some(node) && place_reached(ctx, &who, &found)?,
                    None => false,
                };
                if !reached {
                    return not_found(RowKind::Place, place.as_str());
                }
            }
            // A thread's: only a file it may read there.
            if let Some(row) = who.row() {
                // Where its own folder is, on the machine it runs on alone.
                let threads_dir = if super::item::runs_on(ctx, row)?.as_ref() == Some(node) { super::item::threads_dir_of(ctx, row)? } else { None };
                if let Some(why) = path_refused(path, &thread_reads_on(ctx, row, node)?, row.id.as_str(), threads_dir.as_deref()) {
                    return not_allowed(why);
                }
            }
            DeliverableSource::Node { node: node.clone(), place: place.clone(), path: path.trim().to_owned() }
        }
        DeliverableSource::Provider { provider, external_id, url } => DeliverableSource::Provider {
            provider: provider.trim().to_owned(),
            external_id: external_id.trim().to_owned(),
            url: url.as_deref().map(str::trim).filter(|u| !u.is_empty()).map(str::to_owned),
        },
        other => other.clone(),
    };
    let external_version = a.external_version.as_deref().map(deliverable_external_version).transpose().or_else(invalid)?;
    let name = a.name.as_deref().map(deliverable_name).transpose().or_else(invalid)?;
    let media_type = a.media_type.as_deref().map(deliverable_media_type).transpose().or_else(invalid)?;
    // The same source in the same project: the one there already, fetched
    // by its source alone.
    let scope = who.scope();
    let key = source_key(project.as_ref(), scope, &source);
    if let Some(mut found) = ctx.list::<Deliverable>("source_key = ?", &[Sql::Text(key)])?.into_iter().next() {
        link_existing_outcome(ctx, &mut found, a.outcome.as_ref(), false)?;
        return Ok(out(DeliverableOut::Registered { deliverable: found.id, created: false, head_revision: found.head_revision, outcome: found.outcome, warning: None }));
    }
    // A machine's file unnamed goes by its file name.
    let name = match (name, &source) {
        (Some(name), _) => Some(name),
        (None, DeliverableSource::Node { path, .. }) => {
            path.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().filter(|base| !base.is_empty()).map(deliverable_name).transpose().or_else(invalid)?
        }
        (None, _) => None,
    };
    let (Some(name), Some(media_type)) = (name, media_type) else {
        return invalid(new_says);
    };
    let thread = match &a.thread {
        Some(thread) => Some(thread_named(ctx, &who, project.as_ref(), thread)?),
        // Its own thread, where it is of the deliverable's project.
        None => match &who {
            Who::Project { row, .. } | Who::Outside { row, .. } if row.project == project => Some(row.id.clone()),
            _ => None,
        },
    };
    if let Some(outcome) = &a.outcome {
        check_outcome(ctx, project.as_ref(), outcome)?;
    }
    // A working asset's parent: one the caller sees, of the same project
    // (fails closed: one across a wall reads as not there).
    let parent_deliverable = match &a.parent_deliverable {
        Some(parent) => {
            let found = seen(ctx.conn, &who, parent)?;
            if found.project != project || (project.is_none() && found.scope != who.scope()) {
                return not_found(RowKind::Deliverable, parent.as_str());
            }
            Some(found.id)
        }
        None => None,
    };
    let render_job_id = a.render_job_id.as_deref().map(render_job_id).transpose().or_else(invalid)?;
    let role = a.role.unwrap_or_default();
    // Archived ones free their room.
    let warning = room_for_one(ctx.conn, project.as_ref(), cap, warn_at, ", or commit a new revision to an existing deliverable instead of registering another")?;
    let mut deliverable = Deliverable {
        id: ctx.id(),
        project,
        scope,
        thread,
        outcome: a.outcome.clone(),
        name,
        media_type,
        source,
        head_revision: None,
        revision_count: 0,
        external_version,
        archived: false,
        edits_returned_through: None,
        role,
        parent_deliverable,
        render_job_id,
        created_at: ctx.now,
        updated_at: ctx.now,
        created_by: ctx.actor.clone(),
        rev: Revision::ZERO,
        created_rev: Revision::ZERO,
    };
    ctx.put(&mut deliverable)?;
    ctx.emit(
        EventKind::DeliverableRegistered,
        ctx::row_ref(&deliverable),
        json!({ "deliverable": deliverable.id, "project": deliverable.project, "thread": deliverable.thread, "source": deliverable.source.kind(), "media_type": deliverable.media_type, "role": deliverable.role, "parent_deliverable": deliverable.parent_deliverable, "by": ctx.actor }),
    );
    Ok(out(DeliverableOut::Registered { deliverable: deliverable.id, created: true, head_revision: None, outcome: deliverable.outcome, warning }))
}

/// An outcome of the deliverable's own project; any other, and any for a
/// deliverable outside projects, reads as not there.
fn check_outcome(ctx: &Ctx, project: Option<&ProjectId>, outcome: &OutcomeId) -> R<()> {
    match ctx.get::<Outcome>(outcome.as_str())? {
        Some(found) if Some(&found.project) == project => Ok(()),
        _ => not_found(RowKind::Outcome, outcome.as_str()),
    }
}

/// Links a deliverable there already to `outcome`: none asked, or the one
/// it has, writes nothing. One linked elsewhere moves only when named
/// (`allow_relink`), never by its source; an archived one never moves.
/// A link is told as a registration `linked` (the record's revision moves
/// with events alone, so clients read it at once), which stale work skips:
/// no bytes changed. `updated_at` stays, so it keeps its place among its
/// thread's turns.
fn link_existing_outcome(ctx: &mut Ctx, found: &mut Deliverable, outcome: Option<&OutcomeId>, allow_relink: bool) -> R<()> {
    let Some(outcome) = outcome else {
        return Ok(());
    };
    check_outcome(ctx, found.project.as_ref(), outcome)?;
    if found.outcome.as_ref() == Some(outcome) {
        return Ok(());
    }
    if found.archived {
        return refused_archived();
    }
    if let (false, Some(existing)) = (allow_relink, &found.outcome) {
        return conflict(format!("deliverable {} is already linked to outcome {existing}: leave `outcome` out to fetch it, or call `deliverable_register` with `deliverable` to move it to {outcome}", found.id));
    }
    found.outcome = Some(outcome.clone());
    ctx.put(found)?;
    ctx.emit(
        EventKind::DeliverableRegistered,
        ctx::row_ref(found),
        json!({ "deliverable": found.id, "project": found.project, "outcome": found.outcome, "linked": true, "by": ctx.actor }),
    );
    Ok(())
}

fn out(deliverable: DeliverableOut) -> Output {
    Output::Deliverable { deliverable }
}

// ---------------------------------------------------------------- revision

pub(crate) fn commit_revision(ctx: &mut Ctx, a: &DeliverableCommitRevision) -> R<Output> {
    let who = who(ctx.conn, &ctx.actor)?;
    let mut deliverable = seen(ctx.conn, &who, &a.deliverable)?;
    if deliverable.archived {
        return refused_archived();
    }
    let state = a.state.unwrap_or_default();
    if !matches!(state, RevisionState::Committed | RevisionState::Proposed) {
        return invalid("a new revision is `committed` or `proposed`");
    }
    if let Some(expect) = &a.expect_head {
        if deliverable.head_revision.as_ref() != Some(expect) {
            return conflict(format!(
                "the head is {}, not {expect}: read it again and name the head you build on",
                deliverable.head_revision.as_ref().map_or("not set yet".to_owned(), ToString::to_string)
            ));
        }
    }
    // Once there is a head, a commit says which head it built on: one
    // that names none would take whatever head is there when it lands, over
    // a change it never saw.
    if state == RevisionState::Committed && a.expect_head.is_none() && a.parents.is_none() {
        if let Some(head) = &deliverable.head_revision {
            return conflict(format!("the head is {head}: read it and name the head you built on in `expect_head` (or `parents`), or propose this revision"));
        }
    }
    if a.byte_size > JS_MAX_SAFE_INT {
        return invalid(format!("`byte_size` is at most {JS_MAX_SAFE_INT}"));
    }
    let given = a.parents.clone().unwrap_or_else(|| deliverable.head_revision.iter().cloned().collect());
    let mut parents: Vec<DeliverableRevisionId> = Vec::new();
    for parent in given {
        if !parents.contains(&parent) {
            parents.push(parent);
        }
    }
    if parents.len() > REVISION_PARENTS_MOST {
        return invalid(format!("a revision names at most {REVISION_PARENTS_MOST} parents"));
    }
    for parent in &parents {
        revision_of(ctx.conn, &deliverable.id, parent)?;
    }
    // A committed revision moves the head on from where it is: never past
    // a head it did not build on.
    if state == RevisionState::Committed {
        if let Some(head) = &deliverable.head_revision {
            if !parents.contains(head) {
                return conflict(format!("the head moved to {head}: name it among `parents` to commit, or propose this revision"));
            }
        }
    }
    a.content_ref.check().or_else(invalid)?;
    if let RevisionContentRef::NodeSnapshot { node, path, .. } = &a.content_ref {
        // It names what a machine's file holds now, which a thread that sees
        // the deliverable then reads on the member's word: the owner's to say.
        if matches!(ctx.actor, Actor::Member { .. }) {
            ctx.owner("deliverable.commit_revision", "commits a file as it is on a machine")?;
        }
        node_reached(ctx, &who, node)?;
        // The deliverable's own file alone: never another machine's, nor
        // another path, whoever commits it.
        let own = matches!(&deliverable.source, DeliverableSource::Node { node: at, path: named, .. } if at == node && named.trim() == path.trim());
        if !own {
            return invalid("a revision kept as a machine's snapshot names the deliverable's own file: its `node` and `path` as the deliverable's source says them");
        }
    }
    let sha256 = a.sha256.trim().to_ascii_lowercase();
    if !is_sha256(&sha256) {
        return invalid("`sha256` is the bytes' SHA-256, 64 hex characters");
    }
    let summary = revision_summary(&a.summary).or_else(invalid)?;
    if let Some(change_set) = &a.change_set_summary {
        change_set.check().or_else(invalid)?;
    }
    let external_version = a.external_version.as_deref().map(deliverable_external_version).transpose().or_else(invalid)?;
    // A person's save kept for their next send: the thread hears of it then,
    // with their notes, in one wake (`note_send_batch` with `edits_from`).
    let held = a.hold_wake && state == RevisionState::Committed && matches!(ctx.actor, Actor::Member { .. });
    // An autosave over their own autosave just before it replaces it
    // (`squash_target`): no new slot, so the cap counts slots alone.
    // Never a patch: it is a change against the revision it replaces, so moved onto that one's parents it would replay
    // against the wrong base.
    let plain = held && a.change_set_summary.is_none() && external_version.is_none() && !matches!(a.content_ref, RevisionContentRef::InlinePatch { .. });
    let squashed = if plain { squash_target(ctx.conn, &deliverable, &parents, &summary, &ctx.actor)? } else { None };
    if squashed.is_none() && deliverable.revision_count >= REVISIONS_MOST {
        return invalid(format!("a deliverable keeps at most {REVISIONS_MOST} revisions"));
    }
    let (seq, parents) = match &squashed {
        // A fresh id in the slot it held, on the parents it built on: a
        // stale client still naming it as its head is refused (`expect_head`),
        // and bytes kept by revision id never change under it.
        Some(prev) => {
            ctx.remove(RowKind::DeliverableRevision, prev.id.as_str())?;
            (prev.seq, prev.parents.clone())
        }
        None => (deliverable.revision_count + 1, parents),
    };
    let mut revision = DeliverableRevision {
        id: ctx.id(),
        deliverable: deliverable.id.clone(),
        seq,
        parents,
        state,
        content_ref: a.content_ref.clone(),
        sha256,
        byte_size: a.byte_size,
        actor: ctx.actor.clone(),
        summary,
        change_set_summary: a.change_set_summary.clone(),
        created_at: ctx.now,
        resolved_at: None,
        resolved_by: None,
        superseded_by: None,
        held,
        rev: Revision::ZERO,
        created_rev: Revision::ZERO,
    };
    ctx.put(&mut revision)?;
    deliverable.revision_count = seq;
    if state == RevisionState::Committed {
        deliverable.head_revision = Some(revision.id.clone());
        if external_version.is_some() {
            deliverable.external_version = external_version;
        }
    }
    deliverable.updated_at = ctx.now;
    ctx.put(&mut deliverable)?;
    let kind = match state {
        RevisionState::Committed => EventKind::DeliverableRevisionCommitted,
        _ => EventKind::DeliverableRevisionProposed,
    };
    let mut detail = json!({ "deliverable": deliverable.id, "project": deliverable.project, "revision": revision.id, "seq": seq, "parents": revision.parents, "by": ctx.actor });
    if held {
        detail["held"] = json!(true);
    }
    if let Some(prev) = &squashed {
        detail["squashed"] = json!(prev.id);
        // The replaced save's own file, for the hub to let go of once
        // nothing else keeps it (`attachment_referenced_by_deliverables`).
        if let RevisionContentRef::Attachment { attachment } = &prev.content_ref {
            if prev.content_ref != revision.content_ref {
                detail["squashed_attachment"] = json!(attachment);
            }
        }
    }
    ctx.emit(kind, ctx::row_ref(&revision), detail);
    Ok(out(DeliverableOut::Revision { deliverable: deliverable.id, revision: revision.id, seq, state, head_revision: deliverable.head_revision }))
}

/// What a revision's summary says of a person's file uploaded over the
/// deliverable: a save of its own, never folded into an autosave.
const UPLOADED_REVISED_FILE: &str = "Uploaded revised file";

/// The head a person's held autosave replaces rather than follows, if it
/// may: their own held save of the same summary just before it, on one
/// parent, in the newest slot, not the deliverable's first revision, not
/// returned to its thread yet, and named by nothing else live in the record
/// (a note, a revision, a pin, an ask). Anything else keeps its own slot. The
/// caller has checked the commit itself is a held one with no change set
/// and no external version.
fn squash_target(conn: &Connection, deliverable: &Deliverable, parents: &[DeliverableRevisionId], summary: &str, actor: &Actor) -> R<Option<DeliverableRevision>> {
    if summary == UPLOADED_REVISED_FILE {
        return Ok(None);
    }
    let Some(head) = &deliverable.head_revision else { return Ok(None) };
    if parents != std::slice::from_ref(head) {
        return Ok(None);
    }
    let prev = revision_of(conn, &deliverable.id, head)?;
    let squashable = prev.state == RevisionState::Committed
        && prev.held
        && &prev.actor == actor
        && prev.seq == deliverable.revision_count
        && !prev.parents.is_empty()
        && prev.summary == summary
        && prev.change_set_summary.is_none()
        && deliverable.edits_returned_through.as_ref() != Some(&prev.id);
    if !squashable || revision_is_referenced(conn, deliverable, &prev)? {
        return Ok(None);
    }
    Ok(Some(prev))
}

/// Whether anything live names `revision` besides its deliverable's head:
/// a note anchored on it or carried onto it, another revision built on or
/// superseded by it, a notice's or an ask's pin showing, comparing
/// against or answering with it, or an ask naming it or its kept file
/// itself (a pre-flight approval's document, an outward draft's
/// attachment). Each match looks for the id in the row's text first
/// (`instr`), so a row that never names it is not parsed as JSON.
fn revision_is_referenced(conn: &Connection, deliverable: &Deliverable, revision: &DeliverableRevision) -> R<bool> {
    let (of, rev) = (Sql::Text(deliverable.id.to_string()), Sql::Text(revision.id.to_string()));
    let notes = ctx::count(conn, RowKind::DeliverableNote, "deliverable = ?1 AND (revision = ?2 OR (instr(body, ?2) > 0 AND json_extract(body, '$.remapped_revision') = ?2))", &[of.clone(), rev.clone()])?;
    if notes > 0 {
        return Ok(true);
    }
    let revisions = ctx::count(
        conn,
        RowKind::DeliverableRevision,
        "deliverable = ?1 AND id != ?2 AND instr(body, ?2) > 0 AND (EXISTS (SELECT 1 FROM json_each(body, '$.parents') p WHERE p.value = ?2) OR json_extract(body, '$.superseded_by') = ?2)",
        &[of, rev.clone()],
    )?;
    if revisions > 0 {
        return Ok(true);
    }
    let pinned = "instr(body, ?1) > 0 AND (EXISTS (SELECT 1 FROM json_each(body, '$.deliverables') d WHERE json_extract(d.value, '$.revision') = ?1 OR json_extract(d.value, '$.compare_from') = ?1) \
                  OR json_extract(body, '$.answer.edited_revision') = ?1)";
    let pins = match &deliverable.project {
        Some(project) => ctx::count(conn, RowKind::DeliverablePin, &format!("project = ?2 AND {pinned}"), &[rev.clone(), Sql::Text(project.to_string())])?,
        None => ctx::count(conn, RowKind::DeliverablePin, &format!("project IS NULL AND {pinned}"), std::slice::from_ref(&rev))?,
    };
    if pins > 0 {
        return Ok(true);
    }
    // An ask names a revision only once it is there, so only the asks
    // written since are read (by their `rev` index), never every ask. Any
    // mention keeps it, whichever part or field it is in.
    let since = Sql::Integer(i64::try_from(revision.created_rev.0).unwrap_or(0));
    let file = match &revision.content_ref {
        RevisionContentRef::Attachment { attachment } => Sql::Text(attachment.to_string()),
        _ => Sql::Null,
    };
    let asks = ctx::count(conn, RowKind::Ask, "rev >= ?1 AND (instr(body, ?2) > 0 OR instr(body, ?3) > 0)", &[since, rev, file])?;
    Ok(asks > 0)
}

pub(crate) fn resolve_proposal(ctx: &mut Ctx, a: &DeliverableResolveProposal) -> R<Output> {
    let who = who(ctx.conn, &ctx.actor)?;
    let missing = || not_found(RowKind::DeliverableRevision, a.revision.as_str());
    let Some(mut revision) = ctx.get::<DeliverableRevision>(a.revision.as_str())? else { return missing() };
    let mut deliverable = match seen(ctx.conn, &who, &revision.deliverable) {
        Ok(found) => found,
        Err(Stop::No(Rejected::NotFound { .. })) => return missing(),
        Err(other) => return Err(other),
    };
    if deliverable.archived {
        return refused_archived();
    }
    if revision.state != RevisionState::Proposed {
        return conflict(format!("the revision is {} already: only a proposed one is resolved", revision.state.as_str()));
    }
    if a.decision != ProposalDecision::Supersede && a.superseded_by.is_some() {
        return invalid("`superseded_by` goes with `supersede` alone");
    }
    // A person (or another thread reviewing it) accepts a proposal: never
    // the thread that proposed it. It may take it back, or supersede it by
    // a merge of it.
    if a.decision == ProposalDecision::Accept && matches!(ctx.actor, Actor::Thread { .. }) && revision.actor == ctx.actor {
        return not_allowed("a thread never accepts its own proposal: a person, or another thread reviewing it, does");
    }
    match a.decision {
        ProposalDecision::Accept => {
            if let Some(head) = &deliverable.head_revision {
                if !revision.parents.contains(head) {
                    return conflict(format!("the head moved to {head} since it was proposed: commit a merge naming both, then supersede it"));
                }
            }
            revision.state = RevisionState::Committed;
            deliverable.head_revision = Some(revision.id.clone());
            deliverable.updated_at = ctx.now;
        }
        ProposalDecision::Reject => revision.state = RevisionState::Rejected,
        ProposalDecision::Supersede => {
            let Some(by) = &a.superseded_by else {
                return invalid("`supersede` names the committed revision that replaces it (`superseded_by`)");
            };
            let replacing = revision_of(ctx.conn, &deliverable.id, by)?;
            if replacing.state != RevisionState::Committed || replacing.seq <= revision.seq {
                return invalid("a proposal is superseded by a later committed revision");
            }
            // A merge of it, by anyone who may resolve it; or a person's
            // "Keep mine": their own later revision kept over it, unmerged.
            // A thread never sets a proposal aside without merging it.
            let merged = replacing.parents.contains(&revision.id);
            if !merged && !matches!(ctx.actor, Actor::Member { .. }) {
                return invalid("a thread supersedes a proposal only by a later committed revision that names it among its `parents` (a merge of it)");
            }
            revision.state = RevisionState::Superseded;
            revision.superseded_by = Some(by.clone());
        }
    }
    revision.resolved_at = Some(ctx.now);
    revision.resolved_by = Some(ctx.actor.clone());
    ctx.put(&mut revision)?;
    if a.decision == ProposalDecision::Accept {
        ctx.put(&mut deliverable)?;
        // The head moved: told as any commit is.
        ctx.emit(
            EventKind::DeliverableRevisionCommitted,
            ctx::row_ref(&revision),
            json!({ "deliverable": deliverable.id, "project": deliverable.project, "revision": revision.id, "seq": revision.seq, "parents": revision.parents, "accepted": true, "by": ctx.actor }),
        );
    }
    ctx.emit(
        EventKind::DeliverableProposalResolved,
        ctx::row_ref(&revision),
        json!({ "deliverable": deliverable.id, "project": deliverable.project, "revision": revision.id, "state": revision.state, "superseded_by": revision.superseded_by, "head_revision": deliverable.head_revision, "by": ctx.actor }),
    );
    Ok(out(DeliverableOut::Revision { deliverable: deliverable.id, revision: revision.id, seq: revision.seq, state: revision.state, head_revision: deliverable.head_revision }))
}

pub(crate) fn archive(ctx: &mut Ctx, a: &DeliverableArchive) -> R<Output> {
    archive_with_cap(ctx, a, DELIVERABLES_MOST, DELIVERABLES_WARN_AT)
}

/// [`archive`], where one unarchived takes room as a new one does
/// ([`register_with_cap`]). Archiving one, or leaving one as it is, takes
/// none: never refused for it, nor warned.
fn archive_with_cap(ctx: &mut Ctx, a: &DeliverableArchive, cap: i64, warn_at: i64) -> R<Output> {
    let who = who(ctx.conn, &ctx.actor)?;
    let mut deliverable = seen(ctx.conn, &who, &a.deliverable)?;
    let mut warning = None;
    if deliverable.archived != a.archived {
        if !a.archived {
            warning = room_for_one(ctx.conn, deliverable.project.as_ref(), cap, warn_at, " before unarchiving this one")?;
        }
        deliverable.archived = a.archived;
        deliverable.updated_at = ctx.now;
        ctx.put(&mut deliverable)?;
        ctx.emit(
            EventKind::DeliverableArchived,
            ctx::row_ref(&deliverable),
            json!({ "deliverable": deliverable.id, "project": deliverable.project, "archived": deliverable.archived, "by": ctx.actor }),
        );
    }
    Ok(out(DeliverableOut::Archived { deliverable: deliverable.id, archived: deliverable.archived, warning }))
}

/// `deliverable.promote`: a working asset made a final deliverable, by
/// anyone who sees it and may change it (never an archived one). Promoting
/// a final deliverable with no new name changes nothing and emits nothing.
pub(crate) fn promote(ctx: &mut Ctx, a: &DeliverablePromote) -> R<Output> {
    let who = who(ctx.conn, &ctx.actor)?;
    let mut deliverable = seen(ctx.conn, &who, &a.deliverable)?;
    if deliverable.archived {
        return refused_archived();
    }
    let name = a.name.as_deref().map(deliverable_name).transpose().or_else(invalid)?;
    let renamed = name.as_ref().is_some_and(|name| *name != deliverable.name);
    let promoted = !deliverable.role.is_final();
    if promoted || renamed {
        deliverable.role = DeliverableRole::FinalDeliverable;
        if let Some(name) = name {
            deliverable.name = name;
        }
        deliverable.updated_at = ctx.now;
        ctx.put(&mut deliverable)?;
        ctx.emit(
            EventKind::DeliverablePromoted,
            ctx::row_ref(&deliverable),
            json!({ "deliverable": deliverable.id, "project": deliverable.project, "role": deliverable.role, "name": deliverable.name, "promoted": promoted, "by": ctx.actor }),
        );
    }
    Ok(out(DeliverableOut::Promoted { deliverable: deliverable.id, role: deliverable.role, name: deliverable.name, changed: promoted || renamed }))
}

// -------------------------------------------------------------------- notes

fn note_out(note: &DeliverableNote) -> Output {
    out(DeliverableOut::Note { note: note.id.clone(), deliverable: note.deliverable.clone(), status: note.status, batch_state: note.batch_state, remap_state: note.remap_state })
}

/// Why `voice` from a thread or the hub is refused: words are dictated by
/// a person into the app's mic, never by an agent.
const SPOKEN_BY_A_PERSON: &str = "only a person marks a note or reply as dictated (`voice`)";

/// The files attached to a note or a reply, as the hub kept them, in the
/// order named: at most [`pill_proto::ask::FILE_PART_MOST`], none twice,
/// each kept on the hub, and nothing the hub did not give (`way_in` fills
/// `stored`, never a caller).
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
        return invalid("the hub's files are named in `files`, never sent as `stored`");
    }
    Ok(kept)
}

/// The references attached to a note or a reply, each resolved to what the
/// thread told of it (else the work of the deliverable's project) and the
/// caller may see (`attach::resolve_noted`): at most
/// [`pill_proto::attach::REFS_MOST`], none twice. One across a sealed
/// compartment is refused as one that is not there.
fn noted_refs(ctx: &Ctx, thread: Option<&ThreadId>, project: Option<&ProjectId>, refs: &[pill_proto::attach::Reference]) -> R<Vec<pill_proto::attach::Resolved>> {
    use pill_proto::attach::REFS_MOST;
    if refs.len() > REFS_MOST {
        return invalid(format!("a note takes at most {REFS_MOST} references"));
    }
    let mut seen = BTreeSet::new();
    let mut resolved = Vec::with_capacity(refs.len());
    for r in refs {
        if r.id.trim().is_empty() {
            return invalid("a reference names what it points at by its id");
        }
        if !seen.insert((r.kind, r.kind.canonical(&r.id))) {
            return invalid(format!("`{}` is attached to the note twice", r.id));
        }
        resolved.push(super::attach::resolve_noted(ctx, thread, project, r)?);
    }
    Ok(resolved)
}

pub(crate) fn note_add(ctx: &mut Ctx, a: &DeliverableNoteAdd) -> R<Output> {
    let who = who(ctx.conn, &ctx.actor)?;
    let deliverable = seen(ctx.conn, &who, &a.deliverable)?;
    if deliverable.archived {
        return refused_archived();
    }
    let revision = match (&a.revision, &deliverable.head_revision) {
        (Some(given), _) => revision_of(ctx.conn, &deliverable.id, given)?.id,
        (None, Some(head)) => head.clone(),
        (None, None) => return invalid("the deliverable has no revision yet: commit one first, or name `revision`"),
    };
    a.selector.check().or_else(invalid)?;
    // A note of attachments alone, with no words, is one.
    let body = note_words(&a.body, !a.files.is_empty() || !a.refs.is_empty()).or_else(invalid)?;
    if a.voice && !matches!(ctx.actor, Actor::Member { .. }) {
        return not_allowed(SPOKEN_BY_A_PERSON);
    }
    if !a.send && a.thread.is_some() {
        return invalid("a draft names the thread it is sent to when it is sent (`deliverable.note_send_batch`)");
    }
    if ctx.count(RowKind::DeliverableNote, "deliverable = ?", &[Sql::Text(deliverable.id.to_string())])? >= NOTES_MOST {
        return invalid(format!("a deliverable keeps at most {NOTES_MOST} notes"));
    }
    if !a.send {
        let mine = [Sql::Text(deliverable.id.to_string()), Sql::Text(actor_key(&ctx.actor))];
        if ctx.count(RowKind::DeliverableNote, "deliverable = ? AND author = ? AND batch_state = 'draft'", &mine)? >= DRAFTS_PER_AUTHOR_MOST {
            return invalid(format!("at most {DRAFTS_PER_AUTHOR_MOST} drafts of yours wait on one deliverable: send or discard some (`deliverable.note_send_batch`, `deliverable.note_discard`)"));
        }
    }
    let (batch_state, thread, sent_at) = if a.send {
        (NoteBatchState::Sent, thread_told(ctx, &who, &deliverable, a.thread.as_ref())?, Some(ctx.now))
    } else {
        (NoteBatchState::Draft, None, None)
    };
    let stored = noted_files(&a.files, &a.stored)?;
    // As the thread told of it may see them: the one it goes to, else the
    // deliverable's own (where a draft goes by default).
    let refs = noted_refs(ctx, thread.as_ref().or(deliverable.thread.as_ref()), deliverable.project.as_ref(), &a.refs)?;
    let mut note = DeliverableNote {
        id: ctx.id(),
        deliverable: deliverable.id.clone(),
        revision,
        selector: a.selector.clone(),
        // Only words are dictated: a note of attachments alone is not.
        voice: a.voice && !body.is_empty(),
        body,
        author: ctx.actor.clone(),
        status: NoteStatus::Open,
        batch_state,
        remap_state: AnchorRemapState::Exact,
        remapped_revision: None,
        remapped_selector: None,
        thread,
        sent_at,
        replies: Vec::new(),
        files: a.files.clone(),
        stored,
        refs,
        created_at: ctx.now,
        updated_at: ctx.now,
        resolved_at: None,
        resolved_by: None,
        rev: Revision::ZERO,
        created_rev: Revision::ZERO,
    };
    ctx.put(&mut note)?;
    ctx.emit(
        EventKind::DeliverableNoteAdded,
        ctx::row_ref(&note),
        json!({ "deliverable": deliverable.id, "project": deliverable.project, "note": note.id, "revision": note.revision, "selector": note.selector.kind(), "batch_state": note.batch_state, "thread": note.thread, "files": note.files.len(), "refs": note.refs.len(), "by": ctx.actor }),
    );
    // Sent at once: told as a batch of one, as the tray's batches are.
    if note.batch_state == NoteBatchState::Sent {
        ctx.emit(
            EventKind::DeliverableNotesSent,
            ctx::row_ref(&deliverable),
            json!({ "deliverable": deliverable.id, "project": deliverable.project, "thread": note.thread, "notes": [note.id], "head_revision": deliverable.head_revision, "by": ctx.actor }),
        );
    }
    Ok(note_out(&note))
}

/// `deliverable.note_discard`: one of the caller's own drafts, gone. A
/// sent note, or anyone else's draft, is not the caller's to discard.
pub(crate) fn note_discard(ctx: &mut Ctx, a: &DeliverableNoteDiscard) -> R<Output> {
    let who = who(ctx.conn, &ctx.actor)?;
    let (note, deliverable) = note_seen(ctx.conn, &who, &ctx.actor, &a.note)?;
    if note.batch_state != NoteBatchState::Draft || note.author != ctx.actor {
        return invalid("only your own drafts are discarded: a sent note is resolved instead");
    }
    ctx.remove(RowKind::DeliverableNote, note.id.as_str())?;
    ctx.emit(
        EventKind::DeliverableNoteDiscarded,
        RowRef::new(RowKind::DeliverableNote, note.id.as_str()),
        json!({ "deliverable": deliverable.id, "project": deliverable.project, "note": note.id, "by": ctx.actor }),
    );
    Ok(out(DeliverableOut::Discarded { note: note.id, deliverable: deliverable.id }))
}

pub(crate) fn note_update(ctx: &mut Ctx, a: &DeliverableNoteUpdate) -> R<Output> {
    let who = who(ctx.conn, &ctx.actor)?;
    let (mut note, deliverable) = note_seen(ctx.conn, &who, &ctx.actor, &a.note)?;
    if deliverable.archived {
        return refused_archived();
    }
    let attaching = a.files.is_some() || a.refs.is_some();
    if a.body.is_none() && a.status.is_none() && a.remap.is_none() && a.reply.is_none() && !attaching {
        return invalid("say what changes: `body`, `status`, `remap`, `reply`, `files` or `refs`");
    }
    if a.voice && a.body.is_none() && a.reply.is_none() {
        return invalid("`voice` marks a `body` or a `reply` as dictated: give one");
    }
    if a.voice && a.body.is_some() && a.reply.is_some() {
        return invalid("`voice` marks one `body` or one `reply` as dictated: send them apart");
    }
    // Files and references go with the reply, or are the draft's own: never
    // both in one step, which could not say which.
    if attaching && a.body.is_some() && a.reply.is_some() {
        return invalid("`files` and `refs` go with one `body` or one `reply`: send them apart");
    }
    if a.files.is_none() && !a.stored.is_empty() {
        return invalid("the hub's files are named in `files`, never sent as `stored`");
    }
    if a.voice && !matches!(ctx.actor, Actor::Member { .. }) {
        return not_allowed(SPOKEN_BY_A_PERSON);
    }
    let before = note.clone();
    // A draft's own attachments, the whole list of each given replacing
    // what it had (none given: kept as they are).
    if a.reply.is_none() && attaching {
        if note.author != ctx.actor {
            return not_allowed("a note's attachments are its author's to change");
        }
        if note.batch_state != NoteBatchState::Draft {
            return invalid("only a draft's attachments can be changed: attach files to a reply instead");
        }
        if let Some(files) = &a.files {
            note.stored = noted_files(files, &a.stored)?;
            note.files = files.clone();
        }
        if let Some(refs) = &a.refs {
            note.refs = noted_refs(ctx, note.thread.as_ref().or(deliverable.thread.as_ref()), deliverable.project.as_ref(), refs)?;
        }
    }
    if let Some(body) = &a.body {
        if note.author != ctx.actor {
            return not_allowed("a note's body is its author's to change");
        }
        note.body = note_words(body, note.attached()).or_else(invalid)?;
        // The words now there are the ones marked: rewritten by hand, they go unmarked.
        note.voice = a.voice && !note.body.is_empty();
    }
    // A note is never left with nothing at all: no words, no files, no references.
    if note.body.is_empty() && !note.attached() {
        return invalid("a note keeps its words, a file or a reference: discard it instead (`deliverable.note_discard`)");
    }
    if let Some(status) = a.status {
        if note.batch_state == NoteBatchState::Draft {
            return invalid("a draft is sent before it is resolved");
        }
        if status != note.status {
            note.status = status;
            (note.resolved_at, note.resolved_by) = match status {
                NoteStatus::Resolved => (Some(ctx.now), Some(ctx.actor.clone())),
                NoteStatus::Open => (None, None),
            };
        }
    }
    if let Some(remap) = &a.remap {
        let anchored = revision_of(ctx.conn, &deliverable.id, &note.revision)?;
        let onto = match &remap.revision {
            Some(onto) => {
                let found = revision_of(ctx.conn, &deliverable.id, onto)?;
                if found.seq <= anchored.seq {
                    return invalid("a note's anchor is carried onto a later revision than its own");
                }
                Some(found.id)
            }
            None if remap.state == AnchorRemapState::Exact => None,
            None => return invalid("a remapped anchor names the later `revision` it was carried onto"),
        };
        match (&remap.state, &remap.selector) {
            (AnchorRemapState::Mapped, None) => return invalid("a `mapped` anchor says where it is now (`selector`)"),
            (AnchorRemapState::Exact | AnchorRemapState::Orphaned, Some(_)) => {
                return invalid("an `exact` or `orphaned` anchor gives no new `selector`")
            }
            (_, Some(selector)) => selector.check().or_else(invalid)?,
            _ => {}
        }
        note.remap_state = remap.state;
        note.remapped_revision = onto;
        note.remapped_selector = remap.selector.clone();
    }
    if let Some(reply) = &a.reply {
        if note.batch_state == NoteBatchState::Draft {
            return invalid("a draft is sent before it is replied to");
        }
        if note.replies.len() >= NOTE_REPLIES_MOST {
            return invalid(format!("a note keeps at most {NOTE_REPLIES_MOST} replies"));
        }
        let files = a.files.clone().unwrap_or_default();
        let stored = noted_files(&files, &a.stored)?;
        let refs = noted_refs(ctx, note.thread.as_ref().or(deliverable.thread.as_ref()), deliverable.project.as_ref(), a.refs.as_deref().unwrap_or_default())?;
        // A reply of attachments alone, with no words, is one.
        let body = note_words(reply, !files.is_empty() || !refs.is_empty()).or_else(invalid)?;
        let voice = a.voice && !body.is_empty();
        note.replies.push(DeliverableNoteReply { author: ctx.actor.clone(), body, at: ctx.now, voice, files, stored, refs });
    }
    // Nothing new: nothing written, and nobody told again.
    if note == before {
        return Ok(note_out(&note));
    }
    note.updated_at = ctx.now;
    ctx.put(&mut note)?;
    ctx.emit(
        EventKind::DeliverableNoteUpdated,
        ctx::row_ref(&note),
        json!({
            "deliverable": deliverable.id,
            "project": deliverable.project,
            "note": note.id,
            "status": note.status,
            "previous_status": before.status,
            "remap_state": note.remap_state,
            "replied": a.reply.is_some(),
            "attached": attaching,
            "reply_index": a.reply.as_ref().map(|_| note.replies.len().saturating_sub(1)),
            "reopened": before.status == NoteStatus::Resolved && note.status == NoteStatus::Open,
            "resolved": before.status == NoteStatus::Open && note.status == NoteStatus::Resolved,
            "by": ctx.actor,
        }),
    );
    Ok(note_out(&note))
}

/// A reply checked to go with a send, not yet written.
struct CheckedReply {
    note: DeliverableNoteId,
    deliverable: DeliverableId,
    body: String,
    voice: bool,
    reopen: bool,
    files: Vec<AttachmentId>,
    stored: Vec<StoredFile>,
    refs: Vec<pill_proto::attach::Resolved>,
}

/// A reply that went with a send, as written: where it sits in its note's
/// thread, and whether it opened the note again.
struct Replied {
    note: DeliverableNoteId,
    reply_index: usize,
    reopened: bool,
}

/// The replies a send carries (`note_send_batch`, `answer_review`),
/// checked before anything is written: each on a sent note the caller
/// sees, of a deliverable `on` allows, its words a note's at most. What
/// each carries is checked as a reply's own (`note_update`): the files
/// the hub kept, the references the replied note's thread may see; its
/// words may be blank only then. `told`: the thread a deliverable's wake
/// goes to (none named: its own), whose sight the references are resolved
/// against, as a sent draft's are (`send_drafts`): one across a sealed wall
/// from it is refused as one that is not there.
fn replies_checked(ctx: &Ctx, who: &Who, replies: &[NoteBatchReply], on: impl Fn(&DeliverableId) -> bool, told: impl Fn(&Deliverable) -> R<Option<ThreadId>>) -> R<Vec<CheckedReply>> {
    if replies.len() > NOTE_BATCH_MOST {
        return invalid(format!("at most {NOTE_BATCH_MOST} replies go with one send"));
    }
    let mut checked = Vec::with_capacity(replies.len());
    for reply in replies {
        if reply.voice && !matches!(ctx.actor, Actor::Member { .. }) {
            return not_allowed(SPOKEN_BY_A_PERSON);
        }
        let (note, deliverable) = note_seen(ctx.conn, who, &ctx.actor, &reply.note)?;
        if !on(&deliverable.id) {
            return not_found(RowKind::DeliverableNote, reply.note.as_str());
        }
        if note.batch_state == NoteBatchState::Draft {
            return invalid(format!("{} is a draft: a draft is sent before it is replied to", reply.note));
        }
        let stored = noted_files(&reply.files, &reply.stored)?;
        let woken = if reply.refs.is_empty() { None } else { told(&deliverable)? };
        let refs = noted_refs(ctx, woken.as_ref().or(deliverable.thread.as_ref()), deliverable.project.as_ref(), &reply.refs)?;
        let body = note_words(&reply.body, !reply.files.is_empty() || !refs.is_empty()).or_else(invalid)?;
        let voice = reply.voice && !body.is_empty();
        checked.push(CheckedReply { note: note.id, deliverable: deliverable.id, body, voice, reopen: reply.reopen, files: reply.files.clone(), stored, refs });
    }
    Ok(checked)
}

/// Writes replies that go with a send on `deliverable`, in order: each
/// appended to its note's thread, and the note opened again when asked and
/// resolved. Each is said (`deliverable.note_updated`, `batch`), but the
/// send's one `deliverable.notes_sent` is what wakes its thread.
fn write_replies(ctx: &mut Ctx, deliverable: &Deliverable, replies: Vec<CheckedReply>) -> R<Vec<Replied>> {
    let mut written = Vec::with_capacity(replies.len());
    for reply in replies {
        let mut note: DeliverableNote = ctx.need(reply.note.as_str())?;
        if note.replies.len() >= NOTE_REPLIES_MOST {
            return invalid(format!("a note keeps at most {NOTE_REPLIES_MOST} replies ({} has them)", note.id));
        }
        let previous = note.status;
        let attached = !reply.files.is_empty() || !reply.refs.is_empty();
        note.replies.push(DeliverableNoteReply { author: ctx.actor.clone(), body: reply.body, at: ctx.now, voice: reply.voice, files: reply.files, stored: reply.stored, refs: reply.refs });
        let reopened = reply.reopen && previous == NoteStatus::Resolved;
        if reopened {
            note.status = NoteStatus::Open;
            note.resolved_at = None;
            note.resolved_by = None;
        }
        note.updated_at = ctx.now;
        ctx.put(&mut note)?;
        let reply_index = note.replies.len() - 1;
        ctx.emit(
            EventKind::DeliverableNoteUpdated,
            ctx::row_ref(&note),
            json!({
                "deliverable": deliverable.id,
                "project": deliverable.project,
                "note": note.id,
                "status": note.status,
                "previous_status": previous,
                "remap_state": note.remap_state,
                "replied": true,
                "attached": attached,
                "reply_index": reply_index,
                "reopened": reopened,
                "resolved": false,
                "batch": true,
                "by": ctx.actor,
            }),
        );
        written.push(Replied { note: note.id, reply_index, reopened });
    }
    Ok(written)
}

/// How far back a person's held edits are looked for, newest first.
const HELD_EDITS_WALK_MOST: i64 = 500;

/// The held edits `person` still has to return on `deliverable`: their own
/// held, committed revisions, from the newest of theirs at or under the head
/// (a commit of anyone else's that landed after it is passed over, never
/// told of as theirs), back to the first revision that is not one of them
/// (someone else's, a save that woke its thread already such as a provider
/// pull, or the last one returned). None for anyone but a person, or when
/// they hold none.
///
/// Read lazily (`#22245` n7), newest first along `(deliverable, state,
/// seq)`: one row at a time, stopping at the boundary or the last returned
/// revision, and no revision body is loaded: the walk reads ids, seqs and,
/// for a held one, its author. The 15 s `deliverables.get` poll stops at
/// `edits_returned_through` once anything was returned.
///
/// Invariants (`#22245` n6), kept on purpose:
/// - One run at a time: only the newest contiguous run is offered. A range
///   told to a thread is `rev from → rev to` with no one else's commit in
///   it, so older held saves cut off from it by another's commit are not
///   joined to it; they are not offered once a newer run is.
/// - `edits_returned_through` is one marker per deliverable: the newest
///   revision returned by anyone. A person's walk stops there, so another
///   person's held saves under it are not offered. Keeping one marker per
///   person needs a new stored field on the deliverable row, which older
///   builds would drop when they rewrite it (`upgrade_rollback_live_state`);
///   a deliverable is reviewed by one person at a time in practice.
pub(crate) fn held_edits(conn: &Connection, deliverable: &Deliverable, person: &Actor) -> R<Option<HeldEdits>> {
    if !matches!(person, Actor::Member { .. }) || deliverable.head_revision.is_none() {
        return Ok(None);
    }
    // Only a held revision's author is read out of its body; nothing else is
    // deserialized, and the cursor steps one row at a time.
    let sql = format!(
        "SELECT id, seq, CASE WHEN json_extract(body, '$.held') THEN json_extract(body, '$.actor') END FROM {} \
         WHERE gone = 0 AND deliverable = ? AND state = 'committed' ORDER BY seq DESC LIMIT ?",
        crate::schema::table(RowKind::DeliverableRevision)
    );
    let mut stmt = conn.prepare_cached(&sql)?;
    let mut found = stmt.query(rusqlite::params![deliverable.id.as_str(), HELD_EDITS_WALK_MOST])?;
    let returned = deliverable.edits_returned_through.as_ref().map(DeliverableRevisionId::as_str);
    // Newest first: (id, seq).
    let mut run: Vec<(String, u64)> = Vec::new();
    let mut from: Option<(String, u64)> = None;
    while let Some(row) = found.next()? {
        let id: String = row.get(0)?;
        let seq: i64 = row.get(1)?;
        let held_by: Option<String> = row.get(2)?;
        let revision = (id, u64::try_from(seq).unwrap_or(0));
        if Some(revision.0.as_str()) == returned {
            from = Some(revision);
            break;
        }
        let theirs = match held_by {
            Some(actor) => &serde_json::from_str::<Actor>(&actor)? == person,
            None => false,
        };
        if theirs {
            run.push(revision);
            continue;
        }
        // Above the person's newest held save: passed over. Under it: where
        // their edits start.
        if run.is_empty() {
            continue;
        }
        from = Some(revision);
        break;
    }
    if run.is_empty() {
        return Ok(None);
    }
    // Every revision walked was theirs: the oldest is where they start.
    let from = match from {
        Some(from) => from,
        None => match run.pop() {
            Some(oldest) if !run.is_empty() => oldest,
            _ => return Ok(None),
        },
    };
    let id = |text: String| -> R<DeliverableRevisionId> { Ok(serde_json::from_value(Value::String(text))?) };
    let (to, to_seq) = run[0].clone();
    let mut revisions = Vec::with_capacity(run.len());
    for (revision, _) in run.into_iter().rev() {
        revisions.push(id(revision)?);
    }
    Ok(Some(HeldEdits { from: id(from.0)?, from_seq: from.1, to: id(to)?, to_seq, revisions }))
}

/// A send's summary: `3 notes`, `1 reply`, or `2 notes · 1 reply`.
fn batch_summary(notes: usize, replies: usize) -> String {
    let replies_said = if replies == 1 { "1 reply".to_owned() } else { format!("{replies} replies") };
    match (notes, replies) {
        (_, 0) => notes_summary(notes),
        (0, _) => replies_said,
        _ => format!("{} · {replies_said}", notes_summary(notes)),
    }
}

/// A reference as it was resolved, named again as it is sent: the kind's
/// wire word (`task` is an item, `discussion` a thread), and its id.
fn reference_of(r: &pill_proto::attach::Resolved) -> Option<pill_proto::attach::Reference> {
    let word = match r.kind.as_str() {
        "task" => "item",
        "discussion" => "thread",
        other => other,
    };
    pill_proto::attach::RefKind::of_word(word).map(|kind| pill_proto::attach::Reference { kind, id: r.id.clone() })
}

/// Marks drafts sent to `thread`, in order, and says so once: with the
/// person's held edits, when they go with them.
fn send_drafts(ctx: &mut Ctx, deliverable: &Deliverable, mut drafts: Vec<DeliverableNote>, thread: Option<ThreadId>, edits: Option<HeldEdits>, text: Option<String>, replied: Vec<Replied>) -> R<NoteBatch> {
    // A draft's references were resolved for the deliverable's own thread;
    // sent to another, each is resolved again as that thread may see it,
    // before anything is written: one it may not (across a sealed wall,
    // or gone since) refuses the whole send as one that is not there.
    let told = thread.as_ref().or(deliverable.thread.as_ref());
    for note in drafts.iter_mut().filter(|note| !note.refs.is_empty()) {
        let mut refs = Vec::with_capacity(note.refs.len());
        for r in &note.refs {
            match reference_of(r) {
                Some(reference) => refs.push(reference),
                None => return no(Rejected::NotFound { row: RowRef::new(RowKind::Thread, r.id.as_str()) }),
            }
        }
        note.refs = noted_refs(ctx, told, deliverable.project.as_ref(), &refs)?;
    }
    let mut by_kind: BTreeMap<String, u32> = BTreeMap::new();
    let mut ids = Vec::with_capacity(drafts.len());
    for mut note in drafts {
        *by_kind.entry(note.selector.kind().to_owned()).or_default() += 1;
        note.batch_state = NoteBatchState::Sent;
        note.thread = thread.clone();
        note.sent_at = Some(ctx.now);
        note.updated_at = ctx.now;
        ctx.put(&mut note)?;
        ids.push(note.id);
    }
    let batch = NoteBatch {
        deliverable: deliverable.id.clone(),
        thread,
        head_revision: deliverable.head_revision.clone(),
        summary: batch_summary(ids.len(), replied.len()),
        notes: ids,
        by_kind,
        edits_from: edits.as_ref().map(|e| e.from.clone()),
        edits_to: edits.as_ref().map(|e| e.to.clone()),
        replied_notes: replied.iter().map(|r| r.note.clone()).collect(),
    };
    let mut detail = json!({ "deliverable": batch.deliverable, "project": deliverable.project, "thread": batch.thread, "notes": batch.notes, "head_revision": batch.head_revision, "by": ctx.actor });
    // Replies with the send: told in its one wake, each by where it sits.
    if !replied.is_empty() {
        detail["replies"] = Value::Array(replied.iter().map(|r| json!({ "note": r.note, "reply_index": r.reply_index, "reopened": r.reopened })).collect());
    }
    if let Some(edits) = &edits {
        // The exact range told of: the sender's own held revisions, never
        // a commit of anyone else's that landed meanwhile.
        detail["edits_from"] = json!(edits.from);
        detail["edits_to"] = json!(edits.to);
        detail["edits"] = json!(edits.revisions);
        // Returned: the next held edits start after these.
        let mut row: Deliverable = ctx.need(deliverable.id.as_str())?;
        row.edits_returned_through = Some(edits.to.clone());
        row.updated_at = ctx.now;
        ctx.put(&mut row)?;
    }
    // The sender's own words go with the batch: one wake, never two.
    if let Some(text) = text {
        detail["text"] = json!(text);
    }
    ctx.emit(EventKind::DeliverableNotesSent, ctx::row_ref(deliverable), detail);
    Ok(batch)
}

pub(crate) fn note_send_batch(ctx: &mut Ctx, a: &DeliverableNoteSendBatch) -> R<Output> {
    let who = who(ctx.conn, &ctx.actor)?;
    let deliverable = seen(ctx.conn, &who, &a.deliverable)?;
    if deliverable.archived {
        return refused_archived();
    }
    // Blank words read as none; words of any length are kept whole.
    let text = a.text.as_deref().map(str::trim).filter(|t| !t.is_empty()).map(str::to_owned);
    // The person's held edits go with the batch when asked (`edits_from`):
    // a person's own only, worked out here (`held_edits`), so no commit of
    // anyone else's is ever told of as theirs.
    let edits = match &a.edits_from {
        Some(from) => {
            if !matches!(ctx.actor, Actor::Member { .. }) {
                return not_allowed("only a person sends their own edits (`edits_from`)");
            }
            let found = revision_of(ctx.conn, &deliverable.id, from)?;
            if found.state != RevisionState::Committed {
                return invalid(format!("edits are sent from a committed revision; {from} is {}", found.state.as_str()));
            }
            held_edits(ctx.conn, &deliverable, &ctx.actor)?
        }
        None => None,
    };
    let mut drafts: Vec<DeliverableNote> = match &a.notes {
        Some(named) => {
            if named.is_empty() && a.edits_from.is_none() && a.replies.is_empty() {
                return invalid("name the drafts to send, or leave `notes` out for all of yours");
            }
            let mut picked: Vec<DeliverableNote> = Vec::new();
            for id in named {
                if picked.iter().any(|note| &note.id == id) {
                    continue;
                }
                let (note, _) = note_seen(ctx.conn, &who, &ctx.actor, id)?;
                if note.deliverable != deliverable.id {
                    return not_found(RowKind::DeliverableNote, id.as_str());
                }
                if note.batch_state == NoteBatchState::Sent {
                    return invalid(format!("{id} was sent already"));
                }
                picked.push(note);
            }
            picked
        }
        None => ctx.list::<DeliverableNote>(
            "deliverable = ? AND batch_state = 'draft' AND author = ?",
            &[Sql::Text(deliverable.id.to_string()), Sql::Text(actor_key(&ctx.actor))],
        )?,
    };
    // The thread told first: the replies' references are resolved as it may see them.
    let thread = thread_told(ctx, &who, &deliverable, a.thread.as_ref())?;
    let replies = replies_checked(ctx, &who, &a.replies, |on| on == &deliverable.id, |_| Ok(thread.clone()))?;
    if drafts.is_empty() && edits.is_none() && replies.is_empty() {
        return invalid(if a.edits_from.is_some() { "nothing to send: no edits since that revision, and no draft notes" } else { "you have no draft notes on this deliverable to send" });
    }
    if drafts.len() > NOTE_BATCH_MOST {
        return invalid(format!("at most {NOTE_BATCH_MOST} notes are sent in one batch"));
    }
    drafts.sort_by(|a, b| a.id.cmp(&b.id));
    // A person's batch to a settled thread brings it back first, as their
    // message would: its notes and words are never told to a thread that
    // will not wake.
    if let Some(thread) = &thread {
        super::run::restore_for_member_batch(ctx, thread)?;
    }
    let replied = write_replies(ctx, &deliverable, replies)?;
    let batch = send_drafts(ctx, &deliverable, drafts, thread, edits, text, replied)?;
    Ok(out(DeliverableOut::Batch(batch)))
}

// --------------------------------------------------------------------- pins

/// A notice or an ask the caller sees, with the project its pins are of.
fn subject_of(ctx: &Ctx, who: &Who, notice: Option<&NoticeId>, ask: Option<&AskId>) -> R<(PinSubject, Option<ProjectId>, Option<Box<Ask>>)> {
    match (notice, ask) {
        (Some(notice), None) => {
            guard_sees(ctx, &Command::NoticeDismiss(NoticeDismiss { notice: notice.clone() }))?;
            let found: Notice = ctx.need(notice.as_str())?;
            if !matches!(who, Who::Member) && found.from != ctx.actor {
                return not_allowed("a notice's deliverables are pinned by whoever posted it, or a member");
            }
            let project = notice_project(ctx, found.project.as_ref(), found.thread.as_ref())?;
            Ok((PinSubject::Notice { notice: found.id }, project, None))
        }
        (None, Some(ask)) => {
            guard_sees(ctx, &Command::AskWithdraw(AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Default::default(), ask: ask.clone(), note: String::new() }))?;
            let found: Ask = ctx.need(ask.as_str())?;
            let project = found.project.clone();
            Ok((PinSubject::Ask { ask: found.id.clone() }, project, Some(Box::new(found))))
        }
        _ => invalid("name one `notice` or one `ask`"),
    }
}

/// The project a notice's pins are of: its own (as posted with none named,
/// its poster's: `ask::notice_post`), or that of the thread it is about;
/// never the caller's.
///
/// Not the project the notice is listed in, on purpose. Inbox and
/// `record.rows` file one that names no project by its poster first, and by
/// the thread it is about only where no thread posted it. This one says
/// which files may be pinned on it ([`resolve_pins`]) and who is shown them,
/// so it goes with who sees the notice, which for one in no project is
/// decided first by the thread it is about (its poster can only narrow it:
/// `setting::notice_sealed` here, `Seer::poster_held` in the hub's reads).
/// The two differ only for a row with no project, in two cases:
/// - a thread outside projects posting about a project's thread: listed
///   outside projects, its pins of that project;
/// - an older row, from before a notice took its poster's project, posted
///   from one project about another's thread: listed in the poster's, its
///   pins of the other.
///
/// The hub asks the same before it makes a file's first revision
/// (`initial_revisions_wanted`): change both or neither.
pub(crate) fn notice_project(ctx: &Ctx, project: Option<&ProjectId>, thread: Option<&ThreadId>) -> R<Option<ProjectId>> {
    Ok(match (project, thread) {
        (Some(project), _) => Some(project.clone()),
        (None, Some(thread)) => ctx.get::<Thread>(thread.as_str())?.and_then(|t| t.project),
        (None, None) => None,
    })
}

/// In a `notice.posted` event's detail: the notice's project was not named,
/// it is the one over its poster, a helper outside projects.
pub(crate) const PROJECT_FROM_PARENT: &str = "project_from_parent";

/// Whether pinning `files` on `notice` as `actor` takes the notice out of
/// its project, into none: a helper outside projects pins its own files on
/// the plain notice it posted, which went to the project over it only for
/// want of files (`ask::notice_post`). It ends as it would had the notice
/// brought them: in no project, as they are. Never when the project was
/// named, when the notice is about a project's thread or one that is gone,
/// when a file of a project is among them, nor in one step over a pin
/// already there (the member's, of that project's files): its poster may
/// still take that off first, as it may any pin on its notice. It widens
/// nothing the caller sees: `resolve_pins` still holds each file to `who`.
/// The hub asks the same before it makes a file's first revision
/// (`initial_revisions_wanted`).
pub(crate) fn leaves_project(conn: &Connection, actor: &Actor, notice: &Notice, files: &[DeliverableRefBlock]) -> R<bool> {
    let Actor::Thread { thread: poster } = actor else { return Ok(false) };
    if files.is_empty() || notice.project.is_none() || &notice.from != actor {
        return Ok(false);
    }
    // One that is gone counts as of a project: a swept check-in was, and a
    // removed thread's work is no longer known.
    let of_a_project = |thread: &ThreadId| -> R<bool> { Ok(ctx::get::<Thread>(conn, thread.as_str())?.is_none_or(|t| t.project.is_some())) };
    if of_a_project(poster)? || notice.thread.as_ref().map(of_a_project).transpose()?.unwrap_or(false) {
        return Ok(false);
    }
    for file in files {
        if !ctx::get::<Deliverable>(conn, file.deliverable.as_str())?.is_some_and(|d| d.project.is_none()) {
            return Ok(false);
        }
    }
    let subject = PinSubject::Notice { notice: notice.id.clone() };
    if ctx::get::<DeliverablePin>(conn, &subject.key())?.is_some_and(|pin| !pin.deliverables.is_empty()) {
        return Ok(false);
    }
    let posted: Option<String> = conn
        .prepare_cached("SELECT detail FROM events WHERE row_kind = ?1 AND row_id = ?2 AND kind = ?3 ORDER BY seq LIMIT 1")?
        .query_row(rusqlite::params![RowKind::Notice.as_str(), notice.id.as_str(), EventKind::NoticePosted.as_str()], |row| row.get(0))
        .optional()?;
    Ok(posted.and_then(|detail| serde_json::from_str::<Value>(&detail).ok()).is_some_and(|detail| detail[PROJECT_FROM_PARENT] == json!(true)))
}

pub(crate) fn pin(ctx: &mut Ctx, a: &DeliverablePinRefs) -> R<Output> {
    let who = who(ctx.conn, &ctx.actor)?;
    let (subject, mut project, ask) = subject_of(ctx, &who, a.notice.as_ref(), a.ask.as_ref())?;
    let mut leaves = false;
    if let PinSubject::Notice { notice } = &subject {
        leaves = leaves_project(ctx.conn, &ctx.actor, &ctx.need::<Notice>(notice.as_str())?, &a.deliverables)?;
        if leaves {
            project = None;
        }
    }
    if let Some(ask) = &ask {
        let asker = ask.raised.by == ctx.actor || (ask.thread.is_some() && ask.thread.as_ref() == who.thread());
        if !matches!(who, Who::Member) && !asker {
            return not_allowed("an ask's deliverables are pinned by whoever raised it, or a member");
        }
        if ask.state != AskState::Open {
            return invalid("deliverables are pinned on an ask while it is open");
        }
    }
    let pinned = resolve_pins(ctx, &who, &project, &a.deliverables)?;
    let (count, pinned_count) = (pinned.len(), pins_count(&pinned));
    write_pin(ctx, subject.clone(), project, pinned)?;
    // The ask or notice says how many it pins and when that last moved
    // (`pinned_deliverables_count`, `pins_rev`), written with the pin: sync
    // pushes the row to every client that has it open, which draws the
    // files' place at once and reads the pins again, a pin made again (V2
    // over V1, a proposal) too, never only on its next timed read. An ask's
    // answer is never refused for it: `expect_rev` reads each part's
    // `updated_rev`.
    match &subject {
        PinSubject::Ask { .. } => {
            if let Some(mut ask) = ask {
                ask.pinned_deliverables_count = pinned_count;
                ask.pins_rev = ctx.rev;
                ctx.put(ask.as_mut())?;
            }
        }
        PinSubject::Notice { notice } => {
            if let Some(mut notice) = ctx.get::<Notice>(notice.as_str())? {
                if leaves {
                    notice.project = None;
                }
                notice.pinned_deliverables_count = pinned_count;
                notice.pins_rev = ctx.rev;
                ctx.put(&mut notice)?;
            }
        }
    }
    Ok(out(DeliverableOut::Pinned { subject, deliverables: count }))
}

/// How many deliverables are pinned, as an ask's or a notice's row says it
/// (`pinned_deliverables_count`).
pub(crate) fn pins_count(pinned: &[DeliverableRefBlock]) -> u32 {
    u32::try_from(pinned.len()).unwrap_or(u32::MAX)
}

/// How many deliverables of another project a refused pin names.
const ELSEWHERE_NAMED: usize = 5;

/// What a notice or an ask of `project` pins, each at an exact revision, as
/// `who` may pin it: at most [`DELIVERABLE_REFS_MOST`], each once, each a
/// deliverable of that project `who` sees. Those of another project are
/// named together, the first [`ELSEWHERE_NAMED`] of them, by the ids sent
/// alone (never whose they are), and only once each one sent is known to be
/// seen: one `who` does not see reads as not there, whatever is beside it.
/// One rule for `deliverable.pin` and for the `deliverables` an `ask.raise` or a `notice.post` brings,
/// which read it before anything of theirs is written or told. Writes
/// nothing.
pub(crate) fn resolve_pins(ctx: &Ctx, who: &Who, project: &Option<ProjectId>, raw: &[DeliverableRefBlock]) -> R<Vec<DeliverableRefBlock>> {
    if raw.len() > DELIVERABLE_REFS_MOST {
        return invalid(format!("a notice or an ask pins at most {DELIVERABLE_REFS_MOST} deliverables"));
    }
    let mut named: Vec<(DeliverableRefBlock, Deliverable)> = Vec::new();
    for block in raw.iter().map(trimmed_ref) {
        block.check().or_else(invalid)?;
        if named.iter().any(|(p, _)| p.deliverable == block.deliverable) {
            return invalid(format!("{} is pinned once", block.deliverable));
        }
        let deliverable = seen(ctx.conn, who, &block.deliverable)?;
        named.push((block, deliverable));
    }
    let elsewhere: Vec<&str> = named.iter().filter(|(_, d)| &d.project != project).map(|(_, d)| d.id.as_str()).collect();
    if !elsewhere.is_empty() {
        let more = match elsewhere.len().saturating_sub(ELSEWHERE_NAMED) {
            0 => String::new(),
            more => format!(" +{more} more"),
        };
        let ids = elsewhere[..elsewhere.len().min(ELSEWHERE_NAMED)].join(", ");
        return invalid(format!("{ids}{more}: a notice or an ask pins deliverables of its own project alone"));
    }
    let mut pinned: Vec<DeliverableRefBlock> = Vec::new();
    for (block, deliverable) in named {
        let revision = match (&block.revision, &deliverable.head_revision) {
            (Some(given), _) => Some(revision_of(ctx.conn, &deliverable.id, given)?.id),
            (None, Some(head)) => Some(head.clone()),
            // No head yet: the newest proposal, so its reader sees what
            // waits on them rather than nothing at all.
            (None, None) => rows::<DeliverableRevision>(ctx.conn, "deliverable = ? AND state = 'proposed'", "ORDER BY seq DESC LIMIT 1", &[Sql::Text(deliverable.id.to_string())])?.into_iter().next().map(|r| r.id),
        };
        if let Some(from) = &block.compare_from {
            revision_of(ctx.conn, &deliverable.id, from)?;
            if Some(from) == revision.as_ref() {
                return invalid("a comparison is between two revisions: `compare_from` is not the revision shown");
            }
        }
        pinned.push(DeliverableRefBlock { revision, ..block });
    }
    Ok(pinned)
}

/// Keeps what `subject` pins (from [`resolve_pins`]), the whole list, in
/// this step, and says so (`deliverable.pinned`). Its ask or notice carries
/// the count and the revision (`pinned_deliverables_count`, `pins_rev`),
/// which the caller writes in the same step.
pub(crate) fn write_pin(ctx: &mut Ctx, subject: PinSubject, project: Option<ProjectId>, pinned: Vec<DeliverableRefBlock>) -> R<DeliverablePin> {
    let mut row = match ctx.get::<DeliverablePin>(&subject.key())? {
        Some(mut row) => {
            row.deliverables = pinned;
            row.project = project;
            row.pinned_by = ctx.actor.clone();
            row.updated_at = ctx.now;
            row
        }
        None => DeliverablePin {
            subject,
            project,
            deliverables: pinned,
            answer: None,
            pinned_by: ctx.actor.clone(),
            created_at: ctx.now,
            updated_at: ctx.now,
            rev: Revision::ZERO,
            created_rev: Revision::ZERO,
        },
    };
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::DeliverablePinned,
        ctx::row_ref(&row),
        json!({ "subject": row.subject, "project": row.project, "deliverables": row.deliverables.iter().map(|d| &d.deliverable).collect::<Vec<_>>(), "by": ctx.actor }),
    );
    Ok(row)
}

pub(crate) fn answer_review(ctx: &mut Ctx, a: &DeliverableAnswerReview) -> R<Output> {
    let who = who(ctx.conn, &ctx.actor)?;
    let (subject, _, ask) = subject_of(ctx, &who, None, Some(&a.ask))?;
    let ask = ask.expect("an ask's subject carries its ask");
    // Who says its review: a member, on any ask; or, on an ask raised to
    // Hive (`for_hive`), the Hive thread it was raised to or any other Hive
    // thread of the ask's project, as on the Hive arm of `ask.answer` and
    // `ask.escalate`. Never a worker, another project's Hive, or a Hive
    // thread on an ask that is the member's.
    let answers = matches!(who, Who::Member)
        || match (&ask.for_hive, who.thread()) {
            (Some(hive), Some(thread)) => thread == hive || super::ask::hive_of_asks_project(ctx, &ask, thread)?,
            _ => false,
        };
    if !answers {
        return not_allowed("an answer's review is said by whoever answers the ask: a member, or for an ask raised to Hive, a Hive thread of its project");
    }
    if ask.state == AskState::Withdrawn {
        return invalid("the ask was withdrawn");
    }
    if let Some(part) = &a.part {
        if !ask.parts.iter().any(|p| &p.id == part) {
            return invalid(format!("the ask has no part `{part}`"));
        }
    }
    let Some(mut row) = ctx.get::<DeliverablePin>(&subject.key())? else {
        return invalid("the ask shows no deliverables: pin them first (`deliverable.pin`)");
    };
    let pinned: BTreeSet<&DeliverableId> = row.deliverables.iter().map(|d| &d.deliverable).collect();
    if let Some(edited) = &a.edited_revision {
        let missing = || not_found(RowKind::DeliverableRevision, edited.as_str());
        let Some(found) = ctx.get::<DeliverableRevision>(edited.as_str())? else { return missing() };
        if !pinned.contains(&found.deliverable) {
            return missing();
        }
        if !matches!(found.state, RevisionState::Committed | RevisionState::Proposed) {
            return invalid(format!("the edited revision is {}: name a committed or proposed one", found.state.as_str()));
        }
    }
    if a.attached_note_ids.len() > REVIEW_NOTES_MOST {
        return invalid(format!("an answer attaches at most {REVIEW_NOTES_MOST} notes"));
    }
    let mut attached: Vec<DeliverableNoteId> = Vec::new();
    let mut drafts: HashMap<DeliverableId, Vec<DeliverableNote>> = HashMap::new();
    for id in &a.attached_note_ids {
        if attached.contains(id) {
            continue;
        }
        let (note, _) = note_seen(ctx.conn, &who, &ctx.actor, id)?;
        if !pinned.contains(&note.deliverable) {
            return not_found(RowKind::DeliverableNote, id.as_str());
        }
        if note.batch_state == NoteBatchState::Draft {
            drafts.entry(note.deliverable.clone()).or_default().push(note);
        }
        attached.push(id.clone());
    }
    // The caller's drafts among them go to the ask's thread, with the
    // answer: one batch per deliverable, and with it (`return_edits`) the
    // person's held edits on it, so the thread hears of both in one wake.
    if a.return_edits && !matches!(ctx.actor, Actor::Member { .. }) {
        return not_allowed("only a person returns their own edits (`return_edits`)");
    }
    // Replies on the pinned deliverables' sent notes go with the answer,
    // in the same one wake as that deliverable's drafts and edits.
    let mut replies: BTreeMap<DeliverableId, Vec<CheckedReply>> = BTreeMap::new();
    // Each deliverable's replies are told to the ask's thread where it is of
    // that deliverable's project (as its drafts are, below): their
    // references are resolved as that thread may see them.
    let told = |d: &Deliverable| -> R<Option<ThreadId>> {
        match &ask.thread {
            Some(thread) => Ok(ctx.get::<Thread>(thread.as_str())?.filter(|t| t.project == d.project).map(|t| t.id)),
            None => Ok(None),
        }
    };
    for reply in replies_checked(ctx, &who, &a.replies, |on| pinned.contains(on), told)? {
        replies.entry(reply.deliverable.clone()).or_default().push(reply);
    }
    let mut sent = Vec::new();
    let mut groups: BTreeMap<DeliverableId, Vec<DeliverableNote>> = drafts.into_iter().collect();
    if a.return_edits {
        for pinned in &pinned {
            groups.entry((*pinned).clone()).or_default();
        }
    }
    for replied_on in replies.keys() {
        groups.entry(replied_on.clone()).or_default();
    }
    for (deliverable, mut notes) in groups {
        let deliverable: Deliverable = ctx.need(deliverable.as_str())?;
        let replies = replies.remove(&deliverable.id).unwrap_or_default();
        if deliverable.archived {
            // Notes attached (or replies) on an archived file are refused,
            // as ever. Held edits alone on one stay held (`#22245` n2): the
            // rest of the answer still goes.
            if notes.is_empty() && replies.is_empty() {
                continue;
            }
            return refused_archived();
        }
        let edits = if a.return_edits { held_edits(ctx.conn, &deliverable, &ctx.actor)? } else { None };
        if notes.is_empty() && edits.is_none() && replies.is_empty() {
            continue;
        }
        notes.sort_by(|a, b| a.id.cmp(&b.id));
        let thread = match &ask.thread {
            Some(thread) => ctx.get::<Thread>(thread.as_str())?.filter(|t| t.project == deliverable.project).map(|t| t.id),
            None => None,
        };
        let replied = write_replies(ctx, &deliverable, replies)?;
        sent.extend(send_drafts(ctx, &deliverable, notes, thread, edits, None, replied)?.notes);
    }
    row.answer = Some(DeliverableReviewAnswer { part: a.part.clone(), edited_revision: a.edited_revision.clone(), attached_note_ids: attached.clone(), by: ctx.actor.clone(), at: ctx.now });
    row.updated_at = ctx.now;
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::DeliverableReviewAnswered,
        ctx::row_ref(&row),
        json!({ "ask": ask.id, "project": row.project, "edited_revision": a.edited_revision, "attached_note_ids": attached, "by": ctx.actor }),
    );
    Ok(out(DeliverableOut::Reviewed { ask: ask.id.clone(), edited_revision: a.edited_revision.clone(), attached_note_ids: attached, sent }))
}

// -------------------------------------------------------------------- reads
//
// Every read is held in SQL to what the caller sees and to its page, and
// takes the caller's view of the record (`Ctx`, as the guard reads it).

/// A page's size: 50 when not told, at most `most`.
fn limit_of(limit: Option<u32>, most: u32) -> i64 {
    i64::from(limit.unwrap_or(DELIVERABLE_LIST_DEFAULT).clamp(1, most))
}

/// What the caller sees of deliverables, as SQL over `r_deliverable`:
/// every one for the member; its own project for a project's thread; for
/// a thread outside projects, the open projects the owner's own see and
/// work outside projects of the scope it sees. None: nothing at all.
fn visible_sql(ctx: &Ctx, who: &Who) -> R<Option<(String, Vec<Sql>)>> {
    Ok(match who {
        Who::Member => Some(("1 = 1".to_owned(), Vec::new())),
        Who::Project { own, row } => crate::outward::sees_project(ctx.conn, row, own)?.then(|| ("project = ?".to_owned(), vec![Sql::Text(own.to_string())])),
        Who::Outside { row, owners } => {
            let mut parts = Vec::new();
            let mut params = Vec::new();
            if *owners {
                let mut seen = Vec::new();
                for found in ctx.list::<Project>("1 = 1", &[])? {
                    if crate::outward::outside_sees(ctx.conn, row, &found.id)?.is_some() {
                        seen.push(Sql::Text(found.id.to_string()));
                    }
                }
                if !seen.is_empty() {
                    parts.push(format!("project IN ({})", vec!["?"; seen.len()].join(", ")));
                    params.extend(seen);
                }
            }
            if crate::outward::sees_projectless(ctx.conn, row)? {
                parts.push(if *owners { "project IS NULL".to_owned() } else { "(project IS NULL AND scope = 'work')".to_owned() });
            }
            (!parts.is_empty()).then(|| (format!("({})", parts.join(" OR ")), params))
        }
    })
}

/// `deliverables.list`: newest change first, a page at a time (`more`:
/// there are others, after `next_cursor`); with `include_pages`, the pages
/// the caller sees too, in the same order.
pub(crate) fn list(ctx: &Ctx, args: &DeliverablesListArgs) -> R<Value> {
    if args.query.as_deref().is_some_and(|query| query.trim().chars().count() > DELIVERABLES_QUERY_MAX) {
        return invalid(format!("`query` is {DELIVERABLES_QUERY_MAX} characters at most"));
    }
    let who = who(ctx.conn, &ctx.actor)?;
    if let Some(project) = &args.project {
        // Another project than its own reads as none to a project's thread;
        // one it may not see reads as none to anyone.
        if !who.sees(ctx.conn, Some(project), DeliverableScope::Owner)? || ctx.get::<Project>(project.as_str())?.is_none() {
            return crate::outward::no_project(project);
        }
    }
    let Some((seen, mut params)) = visible_sql(ctx, &who)? else {
        // A thread-scoped answer always says what the thread wrote, even of nothing.
        let mut empty = json!({ "deliverables": [], "count": 0, "more": false });
        if args.thread.is_some() {
            empty["thread_revisions"] = json!({});
        }
        if args.include_pages {
            empty["pages"] = json!([]);
        }
        return Ok(empty);
    };
    let mut conds = vec![seen];
    if let Some(project) = &args.project {
        conds.push("project = ?".into());
        params.push(Sql::Text(project.to_string()));
    }
    if let Some(thread) = &args.thread {
        // The thread's own, and those it wrote a revision of: a file another
        // thread made, published onto from this one, is this thread's too.
        conds.push(THREADS_DELIVERABLES.into());
        params.push(Sql::Text(thread.to_string()));
        params.push(Sql::Text(thread.to_string()));
    }
    if let Some(outcome) = &args.outcome {
        conds.push("outcome = ?".into());
        params.push(Sql::Text(outcome.to_string()));
    }
    if !args.include_archived {
        conds.push("archived = 0".into());
    }
    // A machine's file: its source key ends `|node:<node>:<path>`.
    let file = match (&args.node, &args.path) {
        (Some(node), Some(path)) => {
            let path = path.trim();
            let suffix = format!("|{}", DeliverableSource::Node { node: node.clone(), place: None, path: path.to_owned() }.key());
            conds.push("substr(source_key, -?) = ?".into());
            params.push(Sql::Integer(suffix.chars().count() as i64));
            params.push(Sql::Text(suffix));
            Some((node.clone(), Some(path.to_owned())))
        }
        (Some(node), None) => {
            conds.push("instr(source_key, ?) > 0".into());
            params.push(Sql::Text(format!("|node:{node}:")));
            Some((node.clone(), None))
        }
        (None, Some(_)) => return invalid("`path` names a machine's file: name its `node` too"),
        (None, None) => None,
    };
    // Working assets are left out unless asked for (kept in the body
    // alone: no column, no schema change).
    if let Some(role) = args.role {
        conds.push("COALESCE(json_extract(body, '$.role'), 'final_deliverable') = ?".into());
        params.push(Sql::Text(role.as_str().to_owned()));
    } else if args.finals_only() {
        conds.push(FINALS_ONLY.into());
    }
    if let Some(parent) = &args.parent_deliverable {
        conds.push("json_extract(body, '$.parent_deliverable') = ?".into());
        params.push(Sql::Text(parent.to_string()));
    }
    let after = match args.cursor.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
        Some(cursor) => match parse_deliverables_cursor(cursor) {
            Some(after) => Some(after),
            None => return invalid(format!("`{cursor}` is not a cursor `deliverables.list` gave")),
        },
        None => None,
    };
    if let Some((at, id)) = &after {
        conds.push("(updated_at, id) < (?, ?)".into());
        params.push(Sql::Integer(*at));
        params.push(Sql::Text(id.clone()));
    }
    let words = words_of(args.query.as_deref());
    let most = limit_of(args.limit, DELIVERABLE_LIST_MOST) as usize;
    // One past the page of each, so `more` counts only what was asked for.
    // Where SQL holds every filter it holds the page too, so a list no index
    // orders is never sorted whole.
    let cut = file.is_none() && args.kind.is_none() && words.is_empty();
    let mut found: Vec<Deliverable> = newest(ctx.conn, &conds.join(" AND "), "updated_at", params, most + 1, cut, |d: &Deliverable| {
        // Exactly that machine's file, never a key that merely ends alike.
        let of_file = file.as_ref().is_none_or(|(node, path)| matches!(&d.source, DeliverableSource::Node { node: n, path: p, .. } if n == node && path.as_deref().is_none_or(|want| p.trim() == want)));
        Ok(of_file && args.kind.is_none_or(|kind| DeliveredKind::of(&d.name, &d.media_type) == kind) && holds_words(&d.name, &words))
    })?;
    // A page is of a project or a thread: never of an outcome or a machine,
    // no working asset, and under no other deliverable.
    let paged = args.include_pages && args.outcome.is_none() && file.is_none() && args.parent_deliverable.is_none() && args.role.is_none_or(|role| role.is_final());
    let mut pages = if paged { newest_pages(ctx, &who, args, after.as_ref(), &words, most + 1)? } else { Vec::new() };
    // One order for both, cut at the page: what is past it is the next's.
    let mut order: Vec<(Millis, String)> = found.iter().map(|d| (d.updated_at, d.id.to_string())).chain(pages.iter().map(|p| (page_at(p), p.id.to_string()))).collect();
    order.sort_unstable_by(|a, b| b.cmp(a));
    let more = order.len() > most;
    order.truncate(most);
    if let (true, Some(last)) = (more, order.last()) {
        found.retain(|d| (d.updated_at, d.id.as_str()) >= (last.0, last.1.as_str()));
        pages.retain(|p| (page_at(p), p.id.as_str()) >= (last.0, last.1.as_str()));
    }
    let mut answer = json!({ "deliverables": found, "count": found.len(), "more": more });
    if let (true, Some((at, id))) = (more, order.last()) {
        answer["next_cursor"] = json!(deliverables_cursor(*at, id));
    }
    if args.include_pages {
        answer["pages"] = pages.iter().map(page_view).collect();
    }
    if let Some(thread) = &args.thread {
        let mut by_thread = serde_json::Map::new();
        for d in &found {
            if let Some(entry) = thread_revision(ctx.conn, &d.id, thread)? {
                by_thread.insert(d.id.to_string(), entry);
            }
        }
        answer["thread_revisions"] = by_thread.into();
    }
    Ok(answer)
}

/// Final deliverables alone, as SQL over `r_deliverable`: what a list holds
/// unless it asks for working assets. A final one's body names no role.
pub(crate) const FINALS_ONLY: &str = "COALESCE(json_extract(body, '$.role'), 'final_deliverable') = 'final_deliverable'";

/// The words a search asks for, lower case: a name must hold each.
fn words_of(query: Option<&str>) -> Vec<String> {
    query.unwrap_or_default().split_whitespace().map(str::to_lowercase).take(SEARCH_WORDS_MOST).collect()
}

/// The most words one search is held to.
const SEARCH_WORDS_MOST: usize = 16;

fn holds_words(name: &str, words: &[String]) -> bool {
    if words.is_empty() {
        return true;
    }
    let name = name.to_lowercase();
    words.iter().all(|word| name.contains(word.as_str()))
}

/// The newest `most` live rows of a kind that `cond` and `keep` hold, by
/// `at` (a column or an indexed expression) then id: read one at a time
/// along the index and no further than the last one kept. `cut`: `cond`
/// alone decides, so SQL stops at `most` itself.
fn newest<T: Stored>(conn: &Connection, cond: &str, at: &str, mut params: Vec<Sql>, most: usize, cut: bool, mut keep: impl FnMut(&T) -> R<bool>) -> R<Vec<T>> {
    let sql = format!("SELECT body FROM {} WHERE gone = 0 AND ({cond}) ORDER BY {at} DESC, id DESC LIMIT ?", crate::schema::table(T::KIND));
    params.push(Sql::Integer(if cut { most as i64 } else { -1 }));
    let mut stmt = conn.prepare_cached(&sql)?;
    let mut read = stmt.query(rusqlite::params_from_iter(params.iter()))?;
    let mut out = Vec::new();
    while out.len() < most {
        let Some(row) = read.next()? else { break };
        let row: T = serde_json::from_str(row.get_ref(0)?.as_str().map_err(rusqlite::Error::from)?)?;
        if keep(&row)? {
            out.push(row);
        }
    }
    Ok(out)
}

/// When a page last changed: its newest version's time.
fn page_at(page: &Page) -> Millis {
    page.versions.last().map_or(0, |v| v.at)
}

/// The newest `most` pages the caller sees (`page::sees_page`, as
/// `page.read` decides) that the list's filters hold.
fn newest_pages(ctx: &Ctx, who: &Who, args: &DeliverablesListArgs, after: Option<&(Millis, String)>, words: &[String], most: usize) -> R<Vec<Page>> {
    let changed = crate::schema::PAGE_CHANGED_AT;
    // A page with no version has nothing to read, and no time to stand at.
    let mut conds = vec![format!("{changed} IS NOT NULL")];
    let mut params = Vec::new();
    // A project's thread lists its own project's alone, as its deliverables:
    // the one it names, if any, is its own (`list` refused any other).
    let own = if let Who::Project { own, .. } = who { Some(own) } else { None };
    if let Some(project) = own.or(args.project.as_ref()) {
        conds.push("json_extract(body, '$.project') = ?".into());
        params.push(Sql::Text(project.to_string()));
    }
    if let Some(thread) = &args.thread {
        conds.push("json_extract(body, '$.thread') = ?".into());
        params.push(Sql::Text(thread.to_string()));
    }
    if let Some((at, id)) = after {
        conds.push(crate::schema::PAGE_CHANGED_BEFORE.into());
        params.push(Sql::Integer(*at));
        params.push(Sql::Integer(*at));
        params.push(Sql::Text(id.clone()));
    }
    // Pages of one thread and project are seen alike: each pair asked once.
    let mut seen: HashMap<(Option<ThreadId>, Option<ProjectId>), bool> = HashMap::new();
    newest(ctx.conn, &conds.join(" AND "), changed, params, most, false, |page: &Page| {
        if args.kind.is_some_and(|kind| DeliveredKind::of_page(&page.kind) != kind) || !holds_words(&page.title, words) {
            return Ok(false);
        }
        let place = (page.thread.clone(), page.project.clone());
        if let Some(sees) = seen.get(&place) {
            return Ok(*sees);
        }
        let sees = super::page::sees_page(ctx, page)?;
        seen.insert(place, sees);
        Ok(sees)
    })
}

/// A page as the list says it: what a row draws, never its versions.
fn page_view(page: &Page) -> Value {
    json!({
        "id": page.id,
        "title": page.title,
        "kind": page.kind,
        "project": page.project,
        "thread": page.thread,
        "version": page.versions.last().map(|v| v.number),
        "updated_at": page_at(page),
    })
}

/// A thread's deliverables, as a filter of `r_deliverable` (two parameters,
/// the thread both times): those it made, and those it wrote a revision of
/// (through `schema::DELIVERABLE_REVISION_ACTOR_THREAD`, never every
/// revision). `deliverable.thread` stays the thread that made it.
pub(crate) const THREADS_DELIVERABLES: &str = "id IN (SELECT id FROM r_deliverable WHERE gone = 0 AND thread = ? \
     UNION SELECT deliverable FROM r_deliverable_revision WHERE json_extract(body, '$.actor.thread') = ? AND gone = 0)";

/// Of what a thread wrote of one deliverable (parameters: the thread, the
/// deliverable): its first and last revision and how many, then the first
/// and last of those still standing (`committed` or `proposed`: a rejected
/// or superseded one never moves its card), read from
/// `schema::DELIVERABLE_REVISION_ACTOR_THREAD` alone.
pub(crate) const THREAD_REVISIONS: &str = "SELECT MIN(seq), MAX(seq), COUNT(*), \
     MIN(CASE WHEN state IN ('committed', 'proposed') THEN seq END), \
     MAX(CASE WHEN state IN ('committed', 'proposed') THEN seq END) FROM r_deliverable_revision \
     WHERE json_extract(body, '$.actor.thread') = ? AND gone = 0 AND deliverable = ?";

/// The first standing revision another thread wrote of a deliverable after
/// a seq (parameters: the deliverable, the seq, the thread), read from
/// `schema::DELIVERABLE_REVISION_DELIVERABLE_SEQ_THREAD` alone. A person's,
/// a routine's or the hub's own (no `actor.thread`) never counts: a member's
/// edit moves the file on in every thread, as it always has; nor does a
/// rejected or superseded proposal, which never became the file.
pub(crate) const NEXT_OTHER_THREAD: &str = "SELECT MIN(seq) FROM r_deliverable_revision \
     WHERE deliverable = ? AND gone = 0 AND seq > ? AND state IN ('committed', 'proposed') \
     AND json_extract(body, '$.actor.thread') IS NOT NULL AND json_extract(body, '$.actor.thread') != ?";

/// A thread's window of a deliverable with no other thread after it
/// (parameters: the deliverable, its first standing seq, the thread): the
/// newest standing revision it or a person wrote from there, and how many,
/// read from `schema::DELIVERABLE_REVISION_DELIVERABLE_SEQ_THREAD` alone.
pub(crate) const THREAD_WINDOW_OPEN: &str = "SELECT MAX(seq), COUNT(*) FROM r_deliverable_revision \
     WHERE deliverable = ? AND gone = 0 AND seq >= ? AND state IN ('committed', 'proposed') \
     AND (json_extract(body, '$.actor.thread') IS NULL OR json_extract(body, '$.actor.thread') = ?)";

/// As `THREAD_WINDOW_OPEN`, up to (not including) the first standing
/// revision another thread wrote (parameters: the deliverable, the first
/// seq, that thread's seq, the thread). Its own statement, so SQLite takes
/// both bounds on the index.
pub(crate) const THREAD_WINDOW_BOUNDED: &str = "SELECT MAX(seq), COUNT(*) FROM r_deliverable_revision \
     WHERE deliverable = ? AND gone = 0 AND seq >= ? AND seq < ? AND state IN ('committed', 'proposed') \
     AND (json_extract(body, '$.actor.thread') IS NULL OR json_extract(body, '$.actor.thread') = ?)";

/// One live revision of a deliverable by its seq (parameters: the
/// deliverable, the seq), its body as stored.
const REVISION_AT: &str = "SELECT body FROM r_deliverable_revision WHERE gone = 0 AND deliverable = ? AND seq = ? LIMIT 1";

/// What `thread` wrote of `deliverable`, as `deliverables.list` says it
/// beside the row (`thread_revisions`): the revision its card shows
/// (`latest`), when the first of them was made (`earliest_at`), how many
/// (`count`), and whether another thread wrote one after (`other_thread_later`:
/// that thread's card stays on its own revision).
///
/// From the thread's first standing revision up to another thread's next,
/// the card follows the file: the thread's own and a person's edits alike,
/// so a member's edit is never rolled back once another thread takes over.
/// A thread whose every revision was rejected or superseded keeps its last
/// (the client pins on its state), never another's head.
///
/// None when it wrote none, or when a revision it needs cannot be read
/// (one bad body never blanks the thread's other cards).
fn thread_revision(conn: &Connection, deliverable: &DeliverableId, thread: &ThreadId) -> R<Option<Value>> {
    type Window = (Option<i64>, Option<i64>, i64, Option<i64>, Option<i64>);
    let (all_first, all_last, all_count, active_first, active_last): Window = conn
        .prepare_cached(THREAD_REVISIONS)?
        .query_row([thread.as_str(), deliverable.as_str()], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)))?;
    let (Some(all_first), Some(all_last)) = (all_first, all_last) else { return Ok(None) };
    let (first, last, count, later) = match (active_first, active_last) {
        (Some(active_first), Some(active_last)) => {
            let next_other: Option<i64> = conn
                .prepare_cached(NEXT_OTHER_THREAD)?
                .query_row(rusqlite::params![deliverable.as_str(), active_last, thread.as_str()], |row| row.get(0))?;
            let (last, count): (Option<i64>, i64) = match next_other {
                Some(bound) => conn
                    .prepare_cached(THREAD_WINDOW_BOUNDED)?
                    .query_row(rusqlite::params![deliverable.as_str(), active_first, bound, thread.as_str()], |row| Ok((row.get(0)?, row.get(1)?)))?,
                None => conn
                    .prepare_cached(THREAD_WINDOW_OPEN)?
                    .query_row(rusqlite::params![deliverable.as_str(), active_first, thread.as_str()], |row| Ok((row.get(0)?, row.get(1)?)))?,
            };
            // The window holds the thread's own `active_last` at least.
            (active_first, last.unwrap_or(active_last), count.max(1), next_other.is_some())
        }
        _ => (all_first, all_last, all_count, false),
    };
    let at = |seq: i64| -> R<Option<DeliverableRevision>> {
        let body: Option<String> = conn
            .prepare_cached(REVISION_AT)?
            .query_row(rusqlite::params![deliverable.as_str(), seq], |row| row.get(0))
            .optional()?;
        // A body that is not a revision reads as none, never an error.
        Ok(body.and_then(|body| serde_json::from_str(&body).ok()))
    };
    let Some(latest) = at(last)? else { return Ok(None) };
    let earliest_at = if first == last { latest.created_at } else { at(first)?.map_or(latest.created_at, |r| r.created_at) };
    let mut view = json!({
        "id": latest.id,
        "seq": latest.seq,
        "state": latest.state.as_str(),
        "created_at": latest.created_at,
        "summary": latest.summary,
    });
    if let Some(headline) = latest.change_set_summary.as_ref().map(|c| c.headline.as_str()).filter(|h| !h.is_empty()) {
        view["headline"] = json!(headline);
    }
    if !latest.parents.is_empty() {
        view["parents"] = json!(latest.parents);
    }
    if let Some(resolved_at) = latest.resolved_at {
        view["resolved_at"] = json!(resolved_at);
    }
    if let Some(by) = &latest.superseded_by {
        view["superseded_by"] = json!(by);
    }
    Ok(Some(json!({ "latest": view, "earliest_at": earliest_at, "count": count, "other_thread_later": later })))
}

/// A revision as a list shows it: its inline patch and its change set's
/// selectors left out (said as `has_inline_patch` and `selector_count`)
/// unless `whole`.
fn revision_view(revision: &DeliverableRevision, whole: bool) -> R<Value> {
    let mut view = serde_json::to_value(revision)?;
    if whole {
        return Ok(view);
    }
    let inline = matches!(revision.content_ref, RevisionContentRef::InlinePatch { .. });
    if inline {
        view["content_ref"] = json!({ "kind": "inline_patch" });
    }
    view["has_inline_patch"] = json!(inline);
    if let Some(change_set) = view.get_mut("change_set_summary").and_then(Value::as_object_mut) {
        let selectors = change_set.remove("selectors").and_then(|s| s.as_array().map(Vec::len)).unwrap_or(0);
        change_set.insert("selector_count".into(), json!(selectors));
    }
    Ok(view)
}

/// `deliverables.get`.
pub(crate) fn get(ctx: &Ctx, args: &DeliverableGetArgs) -> R<Value> {
    let who = who(ctx.conn, &ctx.actor)?;
    let deliverable = seen(ctx.conn, &who, &args.deliverable)?;
    let head = match &deliverable.head_revision {
        Some(head) => ctx.get::<DeliverableRevision>(head.as_str())?.map(|r| revision_view(&r, false)).transpose()?,
        None => None,
    };
    let id = Sql::Text(deliverable.id.to_string());
    let waiting = "deliverable = ? AND state = 'proposed'";
    let proposed_count = ctx.count(RowKind::DeliverableRevision, waiting, std::slice::from_ref(&id))?;
    let proposed = rows::<DeliverableRevision>(ctx.conn, waiting, "ORDER BY seq DESC LIMIT ?", &[id.clone(), Sql::Integer(PROPOSED_SHOWN_MOST as i64)])?
        .iter()
        .map(|r| revision_view(r, false))
        .collect::<R<Vec<_>>>()?;
    let count = |cond: &str, extra: Option<Sql>| -> R<i64> {
        let mut params = vec![id.clone()];
        params.extend(extra);
        ctx.count(RowKind::DeliverableNote, cond, &params)
    };
    let open = count("deliverable = ? AND batch_state = 'sent' AND status = 'open'", None)?;
    let resolved = count("deliverable = ? AND batch_state = 'sent' AND status = 'resolved'", None)?;
    let drafts = count("deliverable = ? AND batch_state = 'draft' AND author = ?", Some(Sql::Text(actor_key(&ctx.actor))))?;
    // The reader's own held edits still to be returned (a person's alone).
    let held = held_edits(ctx.conn, &deliverable, &ctx.actor)?;
    Ok(json!({
        "deliverable": deliverable,
        "head": head,
        "held_edits": held,
        "proposed": proposed,
        "proposed_count": proposed_count,
        "notes": { "open": open, "resolved": resolved, "drafts": drafts },
        "selector_fields": SELECTOR_FIELDS,
    }))
}

/// `deliverables.revisions`: the newest `limit` in lineage order; whole
/// rows only with `include_inline_patch` and 10 or fewer.
pub(crate) fn revisions(ctx: &Ctx, args: &DeliverableRevisionsArgs) -> R<Value> {
    let who = who(ctx.conn, &ctx.actor)?;
    let deliverable = seen(ctx.conn, &who, &args.deliverable)?;
    let limit = limit_of(args.limit, DELIVERABLE_PAGE_MOST);
    if args.include_inline_patch && limit > i64::from(DELIVERABLE_WHOLE_MOST) {
        return invalid(format!("whole revisions come {DELIVERABLE_WHOLE_MOST} at a time: set `limit` to {DELIVERABLE_WHOLE_MOST} or fewer"));
    }
    let mut params = vec![Sql::Text(deliverable.id.to_string())];
    let mut cond = "deliverable = ?".to_owned();
    if let Some(state) = args.state {
        cond.push_str(" AND state = ?");
        params.push(Sql::Text(state.as_str().to_owned()));
    }
    params.push(Sql::Integer(limit));
    let mut found = rows::<DeliverableRevision>(ctx.conn, &cond, "ORDER BY seq DESC LIMIT ?", &params)?;
    found.reverse();
    let shown = found.iter().map(|r| revision_view(r, args.include_inline_patch)).collect::<R<Vec<_>>>()?;
    Ok(json!({ "deliverable": deliverable.id, "head_revision": deliverable.head_revision, "revisions": shown }))
}

/// `deliverables.notes`: oldest first, a page at a time (`more`, read on
/// `after` its `next_after`); drafts are their author's alone.
/// Replies come with 10 or fewer notes, with `include_replies` (pages of at
/// most 50) or with the one `note` named; else how many there are.
pub(crate) fn notes(ctx: &Ctx, args: &DeliverableNotesArgs) -> R<Value> {
    let who = who(ctx.conn, &ctx.actor)?;
    let deliverable = seen(ctx.conn, &who, &args.deliverable)?;
    let mut cond = "deliverable = ? AND (batch_state = 'sent' OR author = ?)".to_owned();
    let mut params = vec![Sql::Text(deliverable.id.to_string()), Sql::Text(actor_key(&ctx.actor))];
    if let Some(revision) = &args.revision {
        cond.push_str(" AND revision = ?");
        params.push(Sql::Text(revision.to_string()));
    }
    if let Some(status) = args.status {
        cond.push_str(" AND status = ?");
        params.push(Sql::Text(status.as_str().to_owned()));
    }
    if let Some(batch_state) = args.batch_state {
        cond.push_str(" AND batch_state = ?");
        params.push(Sql::Text(batch_state.as_str().to_owned()));
    }
    if let Some(after) = &args.after {
        cond.push_str(" AND id > ?");
        params.push(Sql::Text(after.to_string()));
    }
    if let Some(note) = &args.note {
        cond.push_str(" AND id = ?");
        params.push(Sql::Text(note.to_string()));
    }
    // Whole threads: a page of at most 50 (`include_replies`), or the one
    // note named.
    let limit = if args.include_replies { limit_of(args.limit, DELIVERABLE_NOTES_WITH_REPLIES_MOST) } else { limit_of(args.limit, DELIVERABLE_PAGE_MOST) };
    params.push(Sql::Integer(limit + 1));
    let mut found = rows::<DeliverableNote>(ctx.conn, &cond, "ORDER BY id LIMIT ?", &params)?;
    let more = found.len() as i64 > limit;
    found.truncate(limit as usize);
    let next_after = if more { found.last().map(|note| note.id.clone()) } else { None };
    let whole = args.include_replies || args.note.is_some() || limit <= i64::from(DELIVERABLE_WHOLE_MOST);
    let mut shown = Vec::with_capacity(found.len());
    for note in &found {
        let mut view = serde_json::to_value(note)?;
        if !whole {
            if let Some(fields) = view.as_object_mut() {
                fields.remove("replies");
            }
        }
        view["reply_count"] = json!(note.replies.len());
        shown.push(view);
    }
    let mut page = json!({ "deliverable": deliverable.id, "notes": shown, "more": more });
    if let Some(next) = next_after {
        page["next_after"] = json!(next);
    }
    // Said back when honoured: an older hub ignores the field (no
    // `deny_unknown_fields` on reads), so a client tells it was read whole
    // only from this, never from a refusal that never comes.
    if args.include_replies {
        page["include_replies"] = json!(true);
    }
    Ok(page)
}

/// One notice's or ask's pins as the caller reads them: nothing pinned,
/// not there, and kept from the caller (across a sealed wall, held from
/// it, or of a project it does not reach) read alike.
fn pins_of(ctx: &Ctx, who: &Who, subject: PinSubject) -> R<Value> {
    let empty = json!({ "subject": subject, "deliverables": [], "stale": false });
    let naming = match &subject {
        PinSubject::Notice { notice } => Command::NoticeDismiss(NoticeDismiss { notice: notice.clone() }),
        PinSubject::Ask { ask } => Command::AskWithdraw(AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Default::default(), ask: ask.clone(), note: String::new() }),
    };
    match guard_sees(ctx, &naming) {
        Ok(()) => {}
        Err(Stop::No(Rejected::NotFound { .. })) => return Ok(empty),
        Err(other) => return Err(other),
    }
    let Some(row) = ctx.get::<DeliverablePin>(&subject.key())? else { return Ok(empty) };
    if !who.sees(ctx.conn, row.project.as_ref(), DeliverableScope::Owner)? {
        return Ok(empty);
    }
    let mut shown = Vec::new();
    for block in &row.deliverables {
        // One gone, or no longer of the pin's project, is left out.
        let Some(deliverable) = ctx.get::<Deliverable>(block.deliverable.as_str())?.filter(|d| d.project == row.project) else { continue };
        let head = match &deliverable.head_revision {
            Some(head) => ctx.get::<DeliverableRevision>(head.as_str())?,
            None => None,
        };
        let pinned = match &block.revision {
            Some(pinned) => ctx.get::<DeliverableRevision>(pinned.as_str())?,
            None => None,
        };
        let is_stale = match &pinned {
            Some(pinned) if pinned.state == RevisionState::Proposed => proposal_is_stale(&pinned.parents, deliverable.head_revision.as_ref()),
            _ => is_stale(block.revision.as_ref(), deliverable.head_revision.as_ref()),
        };
        shown.push(PinnedDeliverable {
            is_stale,
            moved_by: head.map(|h| h.actor),
            pinned_state: pinned.map(|p| p.state),
            head_revision: deliverable.head_revision,
            name: deliverable.name,
            media_type: deliverable.media_type,
            pinned: block.clone(),
        });
    }
    let stale = shown.iter().any(|p| p.is_stale);
    let focus = match &row.subject {
        PinSubject::Notice { notice } => ctx.get::<Notice>(notice.as_str())?.map(|n| notice_opens_focus(&n.text, shown.len())),
        PinSubject::Ask { .. } => None,
    };
    Ok(json!({
        "subject": row.subject,
        "project": row.project,
        "deliverables": shown,
        "stale": stale,
        "answer": row.answer,
        "opens_focus": focus,
        "pinned_by": row.pinned_by,
        "updated_at": row.updated_at,
    }))
}

/// `deliverables.pins`: what a notice or an ask shows, each against the
/// head as it is now. One subject (`notice` or `ask`) is answered flat;
/// many (`notices`, `asks`, at most 50 together) as `pins`, in the order
/// named.
pub(crate) fn pins(ctx: &Ctx, args: &DeliverablePinsArgs) -> R<Value> {
    let who = who(ctx.conn, &ctx.actor)?;
    let mut subjects: Vec<PinSubject> = Vec::new();
    subjects.extend(args.notice.iter().map(|notice| PinSubject::Notice { notice: notice.clone() }));
    subjects.extend(args.ask.iter().map(|ask| PinSubject::Ask { ask: ask.clone() }));
    let single = subjects.len() == 1 && args.notices.is_empty() && args.asks.is_empty();
    subjects.extend(args.notices.iter().map(|notice| PinSubject::Notice { notice: notice.clone() }));
    subjects.extend(args.asks.iter().map(|ask| PinSubject::Ask { ask: ask.clone() }));
    if subjects.is_empty() {
        return invalid("name a `notice` or an `ask`, or several in `notices` and `asks`");
    }
    if subjects.len() > PINS_READ_MOST {
        return invalid(format!("at most {PINS_READ_MOST} notices and asks are read at once"));
    }
    if single {
        return pins_of(ctx, &who, subjects.remove(0));
    }
    let mut pins = Vec::with_capacity(subjects.len());
    for subject in subjects {
        pins.push(pins_of(ctx, &who, subject)?);
    }
    Ok(json!({ "pins": pins }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{RecordStore as _, SqliteStore};

    const CAP: i64 = 5;
    const WARN_AT: i64 = 4;

    /// The `n`th file, registered in `project` (none: outside projects).
    fn nth(project: Option<&ProjectId>, n: u64) -> DeliverableRegister {
        DeliverableRegister {
            project: project.cloned(),
            name: Some(format!("report-{n}.md")),
            media_type: Some("text/markdown".into()),
            source: Some(DeliverableSource::Artifact { attachment: AttachmentId::from_ulid(ulid::Ulid::from_parts(n, 1)) }),
            ..Default::default()
        }
    }

    /// Registers under the small cap: its id, whether it is new, and the
    /// warning, which the answer's JSON names only when there is one.
    fn registered(ctx: &mut Ctx, a: &DeliverableRegister) -> R<(DeliverableId, bool, Option<String>)> {
        let output = register_with_cap(ctx, a, CAP, WARN_AT)?;
        let Output::Deliverable { deliverable: said } = output else { panic!("not a deliverable's answer: {output:?}") };
        let json = serde_json::to_value(&said)?;
        let DeliverableOut::Registered { deliverable, created, warning, .. } = said else { panic!("not a registration: {said:?}") };
        assert_eq!(json.get("warning").and_then(Value::as_str), warning.as_deref(), "{json}");
        assert_eq!(json.as_object().unwrap().contains_key("warning"), warning.is_some(), "{json}");
        Ok((deliverable, created, warning))
    }

    fn refusal(ctx: &mut Ctx, a: &DeliverableRegister) -> String {
        match registered(ctx, a) {
            Err(Stop::No(Rejected::Invalid { reason })) => reason,
            other => panic!("not refused as invalid: {other:?}"),
        }
    }

    /// Fills `project` to the cap, holding each answer to what it should
    /// warn, and gives back the ids.
    fn fill(ctx: &mut Ctx, project: Option<&ProjectId>, whose: &str) -> R<Vec<DeliverableId>> {
        let mut ids = Vec::new();
        for n in 1..=CAP {
            let (id, created, warning) = registered(ctx, &nth(project, n as u64))?;
            assert!(created, "{n}");
            if n < WARN_AT {
                assert_eq!(warning, None, "{n}");
            } else {
                let warning = warning.unwrap_or_else(|| panic!("the {n}th warns"));
                assert!(warning.starts_with(&format!("{whose} is at {n}/{CAP} active deliverables")) && warning.contains("`deliverable_archive`"), "{warning}");
            }
            ids.push(id);
        }
        Ok(ids)
    }

    #[test]
    fn a_registration_warns_near_the_cap_and_is_refused_at_it_until_one_is_archived() {
        let mut store = SqliteStore::in_memory().unwrap();
        let member = Actor::Member { member: store.init("A workspace", "Its owner", 1_000).unwrap() };
        let made = store.apply(&Envelope::new("a-project", member.clone(), Command::ProjectCreate(serde_json::from_value(json!({ "name": "Docs" })).unwrap())), 1_000).unwrap();
        let Output::Created { row } = made.output else { panic!("{:?}", made.output) };
        let project = ProjectId::parse(&row.id).unwrap();
        store
            .with_ctx(member, 2_000, |ctx| {
                let ids = fill(ctx, Some(&project), "project")?;

                // The same source again is the one there: no room taken,
                // nothing warned, even at the cap.
                assert_eq!(registered(ctx, &nth(Some(&project), 5))?, (ids[4].clone(), false, None));
                // And so is one named by its id.
                let named = DeliverableRegister { deliverable: Some(ids[0].clone()), ..Default::default() };
                assert_eq!(registered(ctx, &named)?, (ids[0].clone(), false, None));

                let refused = refusal(ctx, &nth(Some(&project), 6));
                assert!(refused.starts_with("project is at 5/5 active deliverables") && refused.contains("`deliverable_archive`") && refused.contains("new revision"), "{refused}");

                // Outside projects: its own count, in its own words.
                fill(ctx, None, "workspace")?;
                let refused = refusal(ctx, &nth(None, 6));
                assert!(refused.starts_with("workspace is at 5/5 active deliverables"), "{refused}");

                // One archived frees its room, and only its project's.
                archive(ctx, &DeliverableArchive { deliverable: ids[0].clone(), archived: true })?;
                refusal(ctx, &nth(None, 6));
                let (_, created, warning) = registered(ctx, &nth(Some(&project), 6))?;
                assert!(created && warning.as_deref().is_some_and(|said| said.contains("5/5")), "{warning:?}");
                refusal(ctx, &nth(Some(&project), 7));
                Ok(())
            })
            .unwrap();
    }

    /// Archives or unarchives one under the small cap: the warning, which
    /// the answer's JSON names only when there is one.
    fn set_archived(ctx: &mut Ctx, id: &DeliverableId, archived: bool) -> R<Option<String>> {
        let output = archive_with_cap(ctx, &DeliverableArchive { deliverable: id.clone(), archived }, CAP, WARN_AT)?;
        let Output::Deliverable { deliverable: said } = output else { panic!("not a deliverable's answer: {output:?}") };
        let json = serde_json::to_value(&said)?;
        let DeliverableOut::Archived { deliverable, archived: now, warning } = said else { panic!("not an archiving: {said:?}") };
        assert_eq!((&deliverable, now), (id, archived));
        assert_eq!(json.get("warning").and_then(Value::as_str), warning.as_deref(), "{json}");
        assert_eq!(json.as_object().unwrap().contains_key("warning"), warning.is_some(), "{json}");
        Ok(warning)
    }

    fn archivings(ctx: &Ctx) -> usize {
        ctx.events.iter().filter(|event| event.kind == EventKind::DeliverableArchived).count()
    }

    /// In a project and outside projects, each by its own count and in its
    /// own words.
    #[test]
    fn an_unarchiving_warns_near_the_cap_and_is_refused_at_it_while_archiving_never_is() {
        let mut store = SqliteStore::in_memory().unwrap();
        let member = Actor::Member { member: store.init("A workspace", "Its owner", 1_000).unwrap() };
        let made = store.apply(&Envelope::new("a-project", member.clone(), Command::ProjectCreate(serde_json::from_value(json!({ "name": "Docs" })).unwrap())), 1_000).unwrap();
        let Output::Created { row } = made.output else { panic!("{:?}", made.output) };
        let project = ProjectId::parse(&row.id).unwrap();
        store
            .with_ctx(member, 2_000, |ctx| {
                // The project stays full while the work outside projects
                // goes through every step, then the other way round.
                fill(ctx, Some(&project), "project")?;
                let outside = fill(ctx, None, "workspace")?;
                steps(ctx, None, "workspace", outside)?;
                let inside = ctx.list::<Deliverable>("project = ? AND archived = 0", &[Sql::Text(project.to_string())])?.into_iter().map(|d| d.id).collect();
                steps(ctx, Some(&project), "project", inside)
            })
            .unwrap();
    }

    /// From full (`ids`), every way one is archived and unarchived; full
    /// again after.
    fn steps(ctx: &mut Ctx, project: Option<&ProjectId>, whose: &str, ids: Vec<DeliverableId>) -> R<()> {
        assert_eq!((ids.len() as i64, active_deliverable_count(ctx.conn, project)?), (CAP, CAP));
        let near = |after: i64| Some(format!("{whose} is at {after}/{CAP} active deliverables: archive older deliverables with `deliverable_archive` or reuse existing ones before hitting the cap"));

        // Active already, at the cap: nothing to do, nothing said.
        let before = archivings(ctx);
        assert_eq!(set_archived(ctx, &ids[0], false)?, None);
        assert_eq!(archivings(ctx), before);

        // Archived, from the cap down: never warned; nor again.
        for id in &ids[..3] {
            assert_eq!(set_archived(ctx, id, true)?, None);
        }
        assert_eq!(set_archived(ctx, &ids[0], true)?, None);
        assert_eq!((archivings(ctx), active_deliverable_count(ctx.conn, project)?), (before + 3, 2));

        // Back to 3, below where it warns; then 4 and 5, each warned.
        for (id, warning) in ids[..3].iter().zip([None, near(4), near(5)]) {
            assert_eq!(set_archived(ctx, id, false)?, warning);
        }

        // Its room taken by a new one: refused, still archived, no event.
        set_archived(ctx, &ids[0], true)?;
        let (taker, _, _) = registered(ctx, &nth(project, 6))?;
        let before = archivings(ctx);
        match set_archived(ctx, &ids[0], false) {
            Err(Stop::No(Rejected::Invalid { reason })) => {
                assert_eq!(reason, format!("{whose} is at 5/5 active deliverables: archive older deliverables with `deliverable_archive` before unarchiving this one"));
            }
            other => panic!("not refused as invalid: {other:?}"),
        }
        assert!(ctx.need::<Deliverable>(ids[0].as_str())?.archived, "still archived");
        assert_eq!((archivings(ctx), active_deliverable_count(ctx.conn, project)?), (before, CAP));

        // Until one is archived.
        assert_eq!(set_archived(ctx, &taker, true)?, None);
        assert_eq!(set_archived(ctx, &ids[0], false)?, near(5));
        Ok(())
    }
}
