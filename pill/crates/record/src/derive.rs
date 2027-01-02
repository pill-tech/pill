//! Values that are derived by query and never stored by a caller: an item's
//! status and what waits behind it, an outcome's counts, the queue's order,
//! what needs a member, and what changed since they last looked.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use pill_proto::*;
use rusqlite::types::Value as Sql;
use rusqlite::Connection;

use crate::ctx::{self, R};
use crate::reduce::sight::Sight;

// ------------------------------------------------------- paused and stopped

/// A paused or stopped project starts nothing that is not kept.
pub(crate) fn held(project: &Project) -> bool {
    matches!(project.state, ProjectState::Paused | ProjectState::Stopped)
}

/// Whether a thread's project is archived: for good, so it takes no turn,
/// waits in no queue and is told nothing more, whatever its own state. Not
/// [`held`], which a resume or a start lifts and what is kept goes through.
pub(crate) fn project_archived(conn: &Connection, thread: &Thread) -> R<bool> {
    match &thread.project {
        Some(project) => Ok(ctx::get::<Project>(conn, project.as_str())?.is_some_and(|p| p.state == ProjectState::Archived)),
        None => Ok(false),
    }
}

/// Whether a thread's project keeps it from being asked for a turn: it is
/// archived, or it is stopped and does not keep the thread going.
pub(crate) fn project_shut(conn: &Connection, thread: &Thread) -> R<bool> {
    let Some(id) = &thread.project else { return Ok(false) };
    let Some(project) = ctx::get::<Project>(conn, id.as_str())? else { return Ok(false) };
    Ok(match project.state {
        ProjectState::Archived => true,
        ProjectState::Stopped => !kept_thread(conn, &project, thread)?,
        ProjectState::Active | ProjectState::Paused => false,
    })
}

fn kept_outcome(conn: &Connection, keep: &Keep, outcome: Option<&OutcomeId>) -> R<bool> {
    if keep.outcomes.is_empty() {
        return Ok(false);
    }
    let mut next = outcome.cloned();
    let mut steps = 0;
    while let Some(id) = next {
        if keep.outcomes.contains(&id) {
            return Ok(true);
        }
        steps += 1;
        if steps > 64 {
            break;
        }
        next = ctx::get::<Outcome>(conn, id.as_str())?.and_then(|o| o.parent);
    }
    Ok(false)
}

pub(crate) fn kept_item(conn: &Connection, project: &Project, item: &Item) -> R<bool> {
    let Some(pause) = &project.pause else {
        return Ok(false);
    };
    if pause.keep.items.contains(&item.id) {
        return Ok(true);
    }
    kept_outcome(conn, &pause.keep, item.outcome.as_ref())
}

/// Whether an item under `outcome` would be kept through the project's
/// pause or stop: the outcome is kept, or is under one that is.
pub(crate) fn kept_under(conn: &Connection, project: &Project, outcome: Option<&OutcomeId>) -> R<bool> {
    let Some(pause) = &project.pause else {
        return Ok(false);
    };
    kept_outcome(conn, &pause.keep, outcome)
}

pub(crate) fn kept_thread(conn: &Connection, project: &Project, thread: &Thread) -> R<bool> {
    let Some(pause) = &project.pause else {
        return Ok(false);
    };
    for outcome in &thread.outcomes {
        if kept_outcome(conn, &pause.keep, Some(outcome))? {
            return Ok(true);
        }
    }
    let claimed = ctx::list::<Item>(
        conn,
        "claim_thread = ? AND state = 'open'",
        &[Sql::Text(thread.id.to_string())],
    )?;
    for item in &claimed {
        if kept_item(conn, project, item)? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The project that holds an item back: it is paused or stopped and the
/// item is not kept.
pub(crate) fn holding_back(conn: &Connection, item: &Item) -> R<Option<Project>> {
    let Some(id) = &item.project else {
        return Ok(None);
    };
    let Some(project) = ctx::get::<Project>(conn, id.as_str())? else {
        return Ok(None);
    };
    if held(&project) && !kept_item(conn, &project, item)? {
        Ok(Some(project))
    } else {
        Ok(None)
    }
}

// ------------------------------------------------------------------- status

/// What an item's status is read from.
#[derive(Clone, Debug)]
pub struct ItemFacts {
    pub state: ItemState,
    pub holder: HolderKind,
    pub lease_until: Option<Millis>,
    pub waits_open: u32,
    /// The earliest time a wait is past its `stuck_after`.
    pub stuck_at: Option<Millis>,
    /// The earliest time a pending wake is due.
    pub wake_due: Option<Millis>,
    pub round: u32,
    /// The most looks in a row that failed on one wait.
    pub failed_looks: u32,
    /// Said to be stuck: by its holder or the project's Hive, or by the
    /// hub when the thread that held it stayed quiet.
    pub said: Option<StuckFor>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HolderKind {
    Member,
    Outside,
    Agent,
    System,
    Time,
    None,
}

impl HolderKind {
    fn parse(text: &str) -> HolderKind {
        match text {
            "member" => HolderKind::Member,
            "outside" => HolderKind::Outside,
            "agent" => HolderKind::Agent,
            "system" => HolderKind::System,
            "time" => HolderKind::Time,
            _ => HolderKind::None,
        }
    }
}

fn item_state(text: &str) -> ItemState {
    match text {
        "open" => ItemState::Open,
        "later" => ItemState::Later,
        "closed" => ItemState::Closed,
        _ => ItemState::Dropped,
    }
}

impl ItemFacts {
    pub fn of(item: &Item) -> ItemFacts {
        ItemFacts {
            state: item.state,
            holder: HolderKind::parse(item.holder.kind()),
            lease_until: item.claim.as_ref().map(|c| c.lease_until),
            waits_open: item.open_waits().count() as u32,
            stuck_at: item.open_waits().filter_map(|w| w.stuck_after).min(),
            wake_due: item.wake_due,
            round: item.round,
            failed_looks: item.open_waits().map(|w| w.failed_looks).max().unwrap_or(0),
            said: item.stuck.as_ref().map(|said| {
                if said.by == Actor::Hub {
                    StuckFor::Quiet
                } else {
                    StuckFor::Said
                }
            }),
        }
    }
}

/// An item's status, from its facts. `None` for an item that is not open.
///
/// Stuck comes first: no holder, a lapsed lease, held for an agent with no
/// thread on it and nothing to wait for, an overdue wake (unless
/// the project holds its wakes), or a wait past `stuck_after`. Before all
/// of them, its holder or the project's Hive said so. Then waiting, if anything it waits on is
/// unresolved. Then by holder: a member is `you`, an agent with a live
/// claim is `moving`, anyone else is `waiting`.
pub fn status_of(facts: &ItemFacts, wakes_held: bool, now: Millis) -> Option<ItemStatus> {
    if facts.state != ItemState::Open {
        return None;
    }
    let cannot_check = facts.failed_looks >= 3;
    let stuck_for = if facts.said.is_some() {
        facts.said
    } else if facts.holder == HolderKind::None {
        Some(StuckFor::NoHolder)
    } else if facts.lease_until.is_some_and(|until| until <= now) {
        Some(StuckFor::LapsedLease)
    } else if facts.holder == HolderKind::Agent
        && facts.lease_until.is_none()
        && facts.waits_open == 0
    {
        Some(StuckFor::Unclaimed)
    } else if !wakes_held && facts.wake_due.is_some_and(|due| due <= now) {
        Some(StuckFor::OverdueWake)
    } else if facts.stuck_at.is_some_and(|at| at <= now) {
        Some(StuckFor::WaitTooLong)
    } else {
        None
    };
    let status = if stuck_for.is_some() {
        Status::Stuck
    } else if facts.waits_open > 0 {
        Status::Waiting
    } else {
        match facts.holder {
            HolderKind::Member => Status::You,
            HolderKind::Agent => Status::Moving,
            _ => Status::Waiting,
        }
    };
    Some(ItemStatus {
        status,
        stuck_for,
        cannot_check,
    })
}

pub(crate) fn item_status(conn: &Connection, item: &ItemId, now: Millis) -> R<Option<ItemStatus>> {
    let Some(item) = ctx::get::<Item>(conn, item.as_str())? else {
        return Ok(None);
    };
    let project = match &item.project {
        Some(id) => ctx::get::<Project>(conn, id.as_str())?,
        None => None,
    };
    let wakes_held = match &project {
        Some(project) => held(project) && !kept_item(conn, project, &item)?,
        None => false,
    };
    Ok(status_of(&ItemFacts::of(&item), wakes_held, now))
}

// ------------------------------------------------- gates and standing rules

/// Whether a thread is one of its project's Hive discussions: a thread of
/// the project in the project's `hive` role. `role` is the thread's role
/// row, if it has one. The member picks no role: a thread he starts in a
/// project is a discussion with Hive, and any number may run at once.
pub fn is_hive(project: &Project, thread: &Thread, role: Option<&Role>) -> bool {
    if thread.project.as_ref() != Some(&project.id) {
        return false;
    }
    role.is_some_and(|role| {
        thread.role.as_ref() == Some(&role.id)
            && role.project_role == Some(ProjectRole::Hive)
            && matches!(&role.scope, Scope::Project { project: of } if *of == project.id)
    })
}

/// Who decides when a thread is about to take an action of a gated kind.
#[derive(Clone, Debug, PartialEq)]
pub struct GateDecision {
    /// What the thread's project says for this gate. Empty when the
    /// project has no gate of this name, or the thread is outside any.
    pub decides: Option<Decides>,
    /// The thread may go ahead alone: its project hands the gate to its
    /// role, or to Hive and it is Hive, and its role's
    /// `may_decide` holds the gate.
    pub alone: bool,
}

/// A standing rule that covers an action now, within its limits.
#[derive(Clone, Debug, PartialEq)]
pub struct Covered {
    pub rule: Rule,
    /// The use would fall inside the rule's minimum gap: it needs a
    /// written reason.
    pub inside_gap: bool,
}

pub(crate) fn gate_decision(conn: &Connection, thread: &ThreadId, gate: &str) -> R<GateDecision> {
    let nobody = GateDecision {
        decides: None,
        alone: false,
    };
    let Some(thread) = ctx::get::<Thread>(conn, thread.as_str())? else {
        return Ok(nobody);
    };
    // Across a sealed wall no project's gate hands the thread anything.
    if thread_rule_scope(conn, &thread)? == ThreadRuleScope::Straddles {
        return Ok(nobody);
    }
    let project = match &thread.project {
        Some(project) => ctx::get::<Project>(conn, project.as_str())?,
        None => None,
    };
    let Some(project) = project else {
        return Ok(nobody);
    };
    let Some(decides) = project
        .settings
        .gates
        .iter()
        .find(|one| one.name == gate)
        .map(|one| one.decides.clone())
    else {
        return Ok(nobody);
    };
    let role = match &thread.role {
        Some(role) => ctx::get::<Role>(conn, role.as_str())?,
        None => None,
    };
    let handed = match &decides {
        Decides::Role { role } => thread.role.as_ref() == Some(role),
        Decides::Hive => is_hive(&project, &thread, role.as_ref()),
        Decides::Ask { .. } | Decides::Standing => false,
    };
    let may = handed
        && role
            .as_ref()
            .is_some_and(|role| role.may_decide.iter().any(|may| may == gate));
    Ok(GateDecision {
        decides: Some(decides),
        alone: handed && may,
    })
}

// ------------------------------------------------- a thread's reach, by rule

/// The record's rows, read for a reach straight off the connection. A
/// parent is read removed or not (`any_thread`): a helper kept alive when
/// the hidden worker it came from is swept is still that worker's
/// project's work, behind its wall, never Home's.
struct ConnReach<'a>(&'a Connection);

impl ReachLookup for ConnReach<'_> {
    type Error = ctx::Stop;
    fn thread(&self, id: &ThreadId) -> R<Option<Thread>> {
        crate::reduce::registry::any_thread(self.0, id.as_str())
    }
    fn project(&self, id: &ProjectId) -> R<Option<Project>> {
        ctx::get(self.0, id.as_str())
    }
    fn compartment(&self, id: &CompartmentId) -> R<Option<Compartment>> {
        ctx::get(self.0, id.as_str())
    }
}

/// A thread as a reach sees it: as itself, its parents and its root.
pub(crate) fn reaching(conn: &Connection, thread: &Thread) -> R<Reaching> {
    reaching_of(thread, &ConnReach(conn))
}

/// The distinct projects of a reach's sealed sides (None for a sealed side
/// outside projects).
fn sealed_projects(reach: &Reaching) -> Vec<Option<&ProjectId>> {
    let mut found: Vec<Option<&ProjectId>> = Vec::new();
    for side in reach.sides().filter(|side| side.sealed) {
        let project = side.project.as_ref();
        if !found.contains(&project) {
            found.push(project);
        }
    }
    found
}

/// The one project all of a reach's sealed sides are in, when `asker` is
/// that project and no sealed side is in another (another sealed project,
/// or a sealed side outside projects).
///
/// Only work wholly inside one sealed compartment ([`wall_of`] is
/// `Wall::Sealed`) has one: an open project's side anywhere in its chain
/// (an open root above a sealed thread, or an open parent between two
/// sealed ones), a side in another sealed compartment, or a parent that
/// could not be found straddles the wall, whatever its sealed sides say.
fn one_sealed_project(reach: &Reaching, asker: Option<&ProjectId>) -> Option<ProjectId> {
    if !matches!(wall_of(reach), Wall::Sealed(_)) {
        return None;
    }
    match sealed_projects(reach).as_slice() {
        [Some(project)] if asker == Some(*project) => Some((*project).clone()),
        _ => None,
    }
}

/// Where a thread's rules are read ([`thread_rule_scope`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ThreadRuleScope {
    /// Outside every project, and outside every sealed compartment: the
    /// workspace's rules hold, no project's.
    Workspace,
    /// In this project: its rules and the workspace's hold.
    Project(ProjectId),
    /// Across a sealed compartment's wall in a way no one project keeps:
    /// no project's rule holds, nor the workspace's.
    Straddles,
}

/// Where a thread's rules are read: its own project; for a thread outside
/// projects, the project it works for, its nearest parent's in one
/// (`reach.own`), as a reach reads it; else the workspace. Behind a sealed
/// wall that is only the one project whose sealed sides are all in it, the
/// thread wholly inside its compartment. A thread straddling the wall,
/// with a project of its own or not (an open project's thread under a
/// sealed parent, a sealed project's thread under an open root, two sealed
/// projects in its chain, a parent that could not be found), straddles:
/// no project's rule holds for it, nor the workspace's. A Home thread, and
/// a helper of one, stay in the workspace.
pub(crate) fn thread_rule_scope(conn: &Connection, thread: &Thread) -> R<ThreadRuleScope> {
    let reach = reaching(conn, thread)?;
    let own = thread.project.as_ref().or(reach.own.project.as_ref());
    if reach.sealed() {
        return Ok(match one_sealed_project(&reach, own) {
            Some(project) => ThreadRuleScope::Project(project),
            None => ThreadRuleScope::Straddles,
        });
    }
    Ok(match own {
        Some(project) => ThreadRuleScope::Project(project.clone()),
        None => ThreadRuleScope::Workspace,
    })
}

/// Whether `project` (an item's, named by a thread's action) keeps the
/// thread's reach: always, for a reach that is not sealed; behind a sealed
/// wall, only the one project whose sealed sides are all in it. An open
/// project's item named from behind the wall straddles it.
pub(crate) fn sealed_reach_keeps(conn: &Connection, thread: &Thread, project: &ProjectId) -> R<bool> {
    let reach = reaching(conn, thread)?;
    Ok(!reach.sealed() || one_sealed_project(&reach, Some(project)).as_ref() == Some(project))
}

/// Where an `always` answer's standing approval would hold, or why none
/// may be made.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ResolvedAlwaysScope {
    Scope(Scope),
    /// The thread that asked has been removed: its reach is no longer read.
    ThreadGone,
    /// The thread that asked reaches across a sealed compartment's wall in
    /// a way no one project's scope keeps.
    Straddles,
}

/// Where an `always` answer's standing approval holds: the asker's project
/// (the ask's item's, else its thread's, else the project the thread works
/// for, its nearest parent's in one), else the workspace. A thread whose
/// reach is sealed is never given the workspace: only the one project
/// whose sealed sides are all in it, when the asker's project is that one;
/// anything else straddles the wall. An ask whose thread has been
/// removed takes none, whatever project its item is in. An ask with no
/// thread is its item's project's, else the workspace's. The one place
/// this is decided: `rule::always` makes the rule by it, and the hub keeps
/// it on the ask ([`ask_always_scope`]).
pub(crate) fn resolve_always_scope(conn: &Connection, ask: &Ask) -> R<ResolvedAlwaysScope> {
    let of_item = match &ask.item {
        Some(item) => ctx::get::<Item>(conn, item.as_str())?.and_then(|i| i.project),
        None => None,
    };
    let Some(thread) = &ask.thread else {
        return Ok(ResolvedAlwaysScope::Scope(match of_item {
            Some(project) => Scope::Project { project },
            None => Scope::Workspace,
        }));
    };
    let Some(row) = ctx::get::<Thread>(conn, thread.as_str())? else {
        return Ok(ResolvedAlwaysScope::ThreadGone);
    };
    let reach = reaching(conn, &row)?;
    // A project-less asker works for its nearest parent in a project.
    let asker = of_item.or_else(|| row.project.clone()).or_else(|| reach.own.project.clone());
    if !reach.sealed() {
        return Ok(ResolvedAlwaysScope::Scope(match asker {
            Some(project) => Scope::Project { project },
            None => Scope::Workspace,
        }));
    }
    Ok(match one_sealed_project(&reach, asker.as_ref()) {
        Some(project) => ResolvedAlwaysScope::Scope(Scope::Project { project }),
        None => ResolvedAlwaysScope::Straddles,
    })
}

/// What the hub keeps on an ask for a client: where `always` would hold
/// ([`resolve_always_scope`]), or that it is refused. None for an ask that
/// names no gate, where `always` is never offered. Refused for one that is
/// for several: a standing approval is for one gate (`rule::always`).
pub(crate) fn ask_always_scope(conn: &Connection, ask: &Ask) -> R<Option<AlwaysScope>> {
    if !ask.has_gate() {
        return Ok(None);
    }
    if ask.all_gates().len() > 1 {
        return Ok(Some(AlwaysScope::Refused));
    }
    Ok(Some(match resolve_always_scope(conn, ask)? {
        ResolvedAlwaysScope::Scope(Scope::Workspace) => AlwaysScope::Workspace,
        ResolvedAlwaysScope::Scope(Scope::Project { project }) => AlwaysScope::Project { project },
        ResolvedAlwaysScope::ThreadGone | ResolvedAlwaysScope::Straddles => AlwaysScope::Refused,
    }))
}

/// Whether a rule holds for a thread: in its project, and for its role.
pub(crate) fn rule_in_scope(
    rule: &Rule,
    role: Option<&RoleId>,
    project: Option<&ProjectId>,
) -> bool {
    if rule.role.as_ref().is_some_and(|only| Some(only) != role) {
        return false;
    }
    match &rule.scope {
        Scope::Workspace => true,
        Scope::Project { project: of } => Some(of) == project,
    }
}

/// Whether a standing approval covers a use now.
pub(crate) enum Covers {
    /// It does. Inside its minimum gap a use needs a written reason;
    /// `last` is when it was last used.
    Yes {
        inside_gap: bool,
        last: Option<Millis>,
    },
    /// It does not, and why.
    No(String),
    /// The use cannot be judged as it was asked, and why.
    Unclear(String),
}

/// Whether a standing approval's `never` list takes in `thing`. A row
/// listed stands for its key: a thing has a row per compartment wall, and
/// the member who lists one (and sees every wall) means the thing, so the
/// row of the same key on another wall (made when walls split one) is
/// never covered either. Only the member writes `never`, so nothing of
/// another wall is told by it.
pub(crate) fn never_covers(conn: &Connection, never: &[ThingId], thing: &ThingId) -> R<bool> {
    if never.is_empty() {
        return Ok(false);
    }
    if never.contains(thing) {
        return Ok(true);
    }
    let Some(row) = ctx::get::<Thing>(conn, thing.as_str())? else {
        return Ok(false);
    };
    for listed in never {
        if ctx::get::<Thing>(conn, listed.as_str())?.is_some_and(|listed| listed.key == row.key) {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(crate) fn standing_covers(
    conn: &Connection,
    rule: &Rule,
    standing: &Standing,
    thing: Option<&ThingId>,
    now: Millis,
) -> R<Covers> {
    let limits = &standing.limits;
    if limits.ends_at.is_some_and(|end| now > end) {
        return Ok(Covers::No("the approval has ended".into()));
    }
    if !limits.days.is_empty() {
        // Its days are the workspace's days, not UTC's.
        let zone = ctx::get::<Workspace>(conn, WORKSPACE_KEY)?
            .map_or_else(|| UTC.to_owned(), |workspace| workspace.timezone);
        let today = crate::zone::weekday(&zone, now);
        if !limits.days.contains(&today) {
            let zone = pill_proto::settings::resolved_timezone(&zone);
            return Ok(Covers::No(format!(
                "the approval does not cover today ({today:?} in {zone})"
            )));
        }
    }
    if let Some(thing) = thing {
        if never_covers(conn, &standing.never, thing)? {
            return Ok(Covers::No("the approval never covers this thing".into()));
        }
    }
    if standing.per_thing && thing.is_none() {
        return Ok(Covers::Unclear(
            "this approval is counted per thing; say which `thing` is acted on".into(),
        ));
    }
    // Counted per thing when the rule says so, so that two projects acting
    // on one shared thing share one limit.
    let (cond, mut params): (&str, Vec<Sql>) = match (thing, standing.per_thing) {
        (Some(thing), true) => (
            "rule = ? AND thing = ?",
            vec![Sql::Text(rule.id.to_string()), Sql::Text(thing.to_string())],
        ),
        _ => ("rule = ?", vec![Sql::Text(rule.id.to_string())]),
    };
    let mut inside_gap = false;
    let mut last = None;
    if let Some(gap) = limits.min_gap {
        let sql = format!("SELECT MAX(\"at\") FROM r_rule_use WHERE gone = 0 AND {cond}");
        last = conn
            .prepare_cached(&sql)?
            .query_row(rusqlite::params_from_iter(params.iter()), |row| row.get(0))?;
        inside_gap = last.is_some_and(|last: Millis| now - last < gap);
    }
    if let Some(most) = &limits.at_most {
        let sql =
            format!("SELECT COUNT(*) FROM r_rule_use WHERE gone = 0 AND {cond} AND \"at\" > ?");
        params.push(Sql::Integer(now - most.period));
        let count: i64 = conn
            .prepare_cached(&sql)?
            .query_row(rusqlite::params_from_iter(params.iter()), |row| row.get(0))?;
        if count >= most.count as i64 {
            return Ok(Covers::No(format!(
                "it has been used {count} times in the period; the limit is {}",
                most.count
            )));
        }
    }
    Ok(Covers::Yes { inside_gap, last })
}

/// The standing rules that cover an action of a thread now: for this
/// gate, in the thread's project or the workspace, for its role, and
/// within their limits. A project's rules come first.
pub(crate) fn standing_for(
    conn: &Connection,
    thread: &ThreadId,
    gate: &str,
    thing: Option<&ThingId>,
    now: Millis,
) -> R<Vec<Covered>> {
    let mut covered = Vec::new();
    for rule in standing_in_scope(conn, thread, gate)? {
        let Some(standing) = rule.standing() else {
            continue;
        };
        if let Covers::Yes { inside_gap, .. } = standing_covers(conn, &rule, standing, thing, now)?
        {
            covered.push(Covered { rule, inside_gap });
        }
    }
    covered.sort_by(|a, b| {
        let workspace = |c: &Covered| c.rule.scope == Scope::Workspace;
        workspace(a)
            .cmp(&workspace(b))
            .then_with(|| a.rule.id.cmp(&b.rule.id))
    });
    Ok(covered)
}

/// The active standing rules a thread's action under this gate is read by
/// ([`standing_for`]), whether or not their limits let one more run now.
pub(crate) fn standing_in_scope(conn: &Connection, thread: &ThreadId, gate: &str) -> R<Vec<Rule>> {
    let Some(thread) = ctx::get::<Thread>(conn, thread.as_str())? else {
        return Ok(Vec::new());
    };
    // A project-less helper reads as the project it works for
    // ([`thread_rule_scope`]), so a sealed project's standing approval
    // covers its helpers. A thread across the wall is covered by none, the
    // workspace's included.
    let project = match thread_rule_scope(conn, &thread)? {
        ThreadRuleScope::Straddles => return Ok(Vec::new()),
        ThreadRuleScope::Project(project) => Some(project),
        ThreadRuleScope::Workspace => None,
    };
    let mut rules = ctx::list::<Rule>(conn, "state = 'active'", &[])?;
    rules.retain(|rule| rule.standing().is_some_and(|standing| standing.gate == gate) && rule_in_scope(rule, thread.role.as_ref(), project.as_ref()));
    Ok(rules)
}

// ------------------------------------------------------------------- behind

/// The chain waiting on an item.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Behind {
    /// How many open items wait on it, directly or through others.
    pub count: u32,
    /// Those items, nearest first.
    pub items: Vec<ItemId>,
}

fn column(conn: &Connection, sql: &str, param: &str) -> R<Vec<String>> {
    let mut stmt = conn.prepare_cached(sql)?;
    let mut rows = stmt.query([param])?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        out.push(row.get(0)?);
    }
    Ok(out)
}

/// The open items that wait on this one: directly, behind a hold this item
/// releases, or through others that do.
pub(crate) fn behind(conn: &Connection, item: &ItemId) -> R<Behind> {
    let mut seen: HashSet<String> = HashSet::new();
    seen.insert(item.to_string());
    let mut order: Vec<String> = Vec::new();
    let mut frontier: VecDeque<String> = VecDeque::new();
    frontier.push_back(item.to_string());
    while let Some(current) = frontier.pop_front() {
        let mut next = column(
            conn,
            "SELECT item FROM wait_edge WHERE on_kind = 'item' AND on_id = ?",
            &current,
        )?;
        let holds = column(
            conn,
            "SELECT id FROM r_hold WHERE gone = 0 AND state = 'active' AND release_item = ?",
            &current,
        )?;
        for hold in holds {
            next.extend(column(
                conn,
                "SELECT item FROM wait_edge WHERE on_kind = 'hold' AND on_id = ?",
                &hold,
            )?);
        }
        for waiter in next {
            if seen.insert(waiter.clone()) {
                order.push(waiter.clone());
                frontier.push_back(waiter);
            }
        }
    }
    let items: Vec<ItemId> = order
        .iter()
        .filter_map(|id| ItemId::parse(id).ok())
        .collect();
    Ok(Behind {
        count: items.len() as u32,
        items,
    })
}

/// Every open wait between items, in memory: what waits behind each item
/// (directly, or behind an active hold it releases), and the reverse. The
/// hub counts `behind` from it, the same count as [`behind`].
pub(crate) struct WaitGraph {
    waiters: HashMap<String, Vec<String>>,
    ons: HashMap<String, Vec<String>>,
}

impl WaitGraph {
    pub(crate) fn load(conn: &Connection) -> R<WaitGraph> {
        let mut graph = WaitGraph {
            waiters: HashMap::new(),
            ons: HashMap::new(),
        };
        let mut edge = |waiter: String, on: String| {
            graph
                .waiters
                .entry(on.clone())
                .or_default()
                .push(waiter.clone());
            graph.ons.entry(waiter).or_default().push(on);
        };
        let mut stmt = conn.prepare_cached(
            "SELECT item, on_id FROM wait_edge WHERE on_kind = 'item' \
             UNION ALL \
             SELECT e.item, h.release_item FROM wait_edge e JOIN r_hold h ON h.id = e.on_id \
             WHERE e.on_kind = 'hold' AND h.gone = 0 AND h.state = 'active' AND h.release_item IS NOT NULL",
        )?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            edge(row.get(0)?, row.get(1)?);
        }
        Ok(graph)
    }

    /// The items these wait on, directly or through others, and these.
    pub(crate) fn upstream<'s>(&self, from: impl IntoIterator<Item = &'s String>) -> Vec<String> {
        let mut seen: HashSet<String> = HashSet::new();
        let mut frontier: VecDeque<String> = VecDeque::new();
        for id in from {
            if seen.insert(id.clone()) {
                frontier.push_back(id.clone());
            }
        }
        while let Some(current) = frontier.pop_front() {
            for on in self.ons.get(&current).into_iter().flatten() {
                if seen.insert(on.clone()) {
                    frontier.push_back(on.clone());
                }
            }
        }
        let mut out: Vec<String> = seen.into_iter().collect();
        out.sort();
        out
    }

    /// How many items wait behind this one, directly or through others.
    pub(crate) fn behind(&self, item: &str) -> u32 {
        let mut seen: HashSet<&str> = HashSet::new();
        seen.insert(item);
        let mut frontier: VecDeque<&str> = VecDeque::new();
        frontier.push_back(item);
        let mut count = 0;
        while let Some(current) = frontier.pop_front() {
            for waiter in self.waiters.get(current).into_iter().flatten() {
                if seen.insert(waiter.as_str()) {
                    count += 1;
                    frontier.push_back(waiter.as_str());
                }
            }
        }
        count
    }
}

/// Whether making `item` wait on `on` would make a ring of items each
/// waiting on the next.
pub(crate) fn would_ring(conn: &Connection, item: &ItemId, on: &ItemId) -> R<bool> {
    if item == on {
        return Ok(true);
    }
    Ok(behind(conn, item)?.items.contains(on))
}

/// Whether making `item` wait on `on` would make a ring, as `sight` sees
/// the waits: [`would_ring`] for a caller who sees every wall (the member,
/// the hub), and for a thread or a routine a walk of what waits behind
/// `item` that goes only through the items and holds it sees, as the
/// record counts `behind` for it (the hub's `Seer::behind_of`). A hold is
/// walked only when it is seen whole (`Viewer::sees_hold`); a waiter not
/// seen, or no longer owed, is neither matched nor walked through. So a
/// ring closed only through work behind a sealed compartment's wall, or in
/// one of the assistant's conversations held from the caller, is not
/// refused: the refusal would tell the caller that work is there. A ring
/// it sees is refused whatever else is hidden: walking past a hidden item
/// marks nothing walked, so a seen way round (a diamond) is still found.
/// An item on itself is always a ring: the caller named both.
pub(crate) fn would_ring_seen(ctx: &ctx::Ctx, sight: &Sight, item: &ItemId, on: &ItemId) -> R<bool> {
    if item == on {
        return Ok(true);
    }
    match sight {
        Sight::All => return would_ring(ctx.conn, item, on),
        Sight::None => return Ok(false),
        Sight::Only(_) => {}
    }
    // Each hold and each waiter worked out once a call: a hidden waiter is
    // reached by as many edges as wait on it.
    let mut holds_seen: HashMap<String, bool> = HashMap::new();
    let mut items_seen: HashMap<String, bool> = HashMap::new();
    let mut seen: HashSet<String> = HashSet::from([item.to_string()]);
    let mut frontier: VecDeque<String> = VecDeque::from([item.to_string()]);
    while let Some(current) = frontier.pop_front() {
        let mut next = column(ctx.conn, "SELECT item FROM wait_edge WHERE on_kind = 'item' AND on_id = ?", &current)?;
        for hold in column(ctx.conn, "SELECT id FROM r_hold WHERE gone = 0 AND state = 'active' AND release_item = ?", &current)? {
            let walked = match holds_seen.get(&hold) {
                Some(walked) => *walked,
                None => {
                    let walked = match ctx::get::<Hold>(ctx.conn, &hold)? {
                        Some(row) => sight.sees_hold(ctx, &row)?,
                        None => false,
                    };
                    holds_seen.insert(hold.clone(), walked);
                    walked
                }
            };
            if walked {
                next.extend(column(ctx.conn, "SELECT item FROM wait_edge WHERE on_kind = 'hold' AND on_id = ?", &hold)?);
            }
        }
        for waiter in next {
            if seen.contains(&waiter) {
                continue;
            }
            let shown = match items_seen.get(&waiter) {
                Some(shown) => *shown,
                None => {
                    let shown = match ctx::get::<Item>(ctx.conn, &waiter)? {
                        Some(row) => row.state.owed() && sight.sees_item(ctx, &row)?,
                        None => false,
                    };
                    items_seen.insert(waiter.clone(), shown);
                    shown
                }
            };
            if !shown {
                continue;
            }
            if waiter == on.as_str() {
                return Ok(true);
            }
            seen.insert(waiter.clone());
            frontier.push_back(waiter);
        }
    }
    Ok(false)
}

// ------------------------------------------------------------------- counts

/// An outcome (`?1`) and its parts at any depth, as `sub`. What is read of
/// the items under it is written `FROM sub CROSS JOIN r_item i ON i.outcome =
/// sub.id`: `CROSS JOIN` keeps `sub` the outer loop, so each outcome's items
/// are found by the index on `outcome`. As a plain `JOIN`, with no
/// statistics (as every live record is), SQLite reads every item of the
/// workspace instead and looks each one's outcome up in `sub`, once a read:
/// what a digest asking this of every open outcome took seconds over.
const SUBTREE: &str = "WITH RECURSIVE sub(id) AS (\
    SELECT ?1 UNION ALL \
    SELECT o.id FROM r_outcome o JOIN sub ON o.parent = sub.id WHERE o.gone = 0)";

/// Whether anything is still owed under an outcome, at any depth.
pub(crate) fn owed_under(conn: &Connection, outcome: &OutcomeId) -> R<bool> {
    let sql = format!(
        "{SUBTREE} SELECT EXISTS(SELECT 1 FROM sub CROSS JOIN r_item i ON i.outcome = sub.id \
         WHERE i.gone = 0 AND i.state IN ('open', 'later'))"
    );
    let found: i64 = conn
        .prepare_cached(&sql)?
        .query_row([outcome.as_str()], |row| row.get(0))?;
    Ok(found != 0)
}

/// The items under an outcome, at any depth, in one state, by id.
pub(crate) fn items_under(conn: &Connection, outcome: &OutcomeId, state: ItemState) -> R<Vec<String>> {
    let sql = format!("{SUBTREE} SELECT i.id FROM sub CROSS JOIN r_item i ON i.outcome = sub.id WHERE i.gone = 0 AND i.state = ?2 ORDER BY i.id");
    let mut stmt = conn.prepare_cached(&sql)?;
    let ids = stmt.query_map([outcome.as_str(), state.as_str()], |row| row.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
    Ok(ids)
}

/// Where an item is, by its columns alone: its project, and the thread that
/// owes it.
pub(crate) struct Place {
    pub(crate) project: Option<String>,
    pub(crate) thread: Option<String>,
}

/// The items under an outcome, at any depth, in one state, each with where
/// it is, in no order: read by their columns, no row's body decoded.
pub(crate) fn item_places_under(conn: &Connection, outcome: &OutcomeId, state: ItemState) -> R<Vec<(String, Place)>> {
    let sql = format!("{SUBTREE} SELECT i.id, i.project, i.thread FROM sub CROSS JOIN r_item i ON i.outcome = sub.id WHERE i.gone = 0 AND i.state = ?2");
    let mut stmt = conn.prepare_cached(&sql)?;
    let items = stmt
        .query_map([outcome.as_str(), state.as_str()], |row| Ok((row.get(0)?, Place { project: row.get(1)?, thread: row.get(2)? })))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(items)
}

/// The items under an outcome, at any depth, that are settled: how many
/// closed, how many dropped, and the newest revision any of them was
/// written at (a drop writes no outcome row, so this is how it is seen).
pub(crate) fn settled_under(conn: &Connection, outcome: &OutcomeId) -> R<(usize, usize, Option<Revision>)> {
    let sql = format!(
        "{SUBTREE} SELECT IFNULL(SUM(i.state = 'closed'), 0), IFNULL(SUM(i.state = 'dropped'), 0), \
         MAX(CASE WHEN i.state IN ('closed', 'dropped') THEN i.rev END) \
         FROM sub CROSS JOIN r_item i ON i.outcome = sub.id WHERE i.gone = 0"
    );
    let (closed, dropped, newest): (i64, i64, Option<i64>) = conn
        .prepare_cached(&sql)?
        .query_row([outcome.as_str()], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
    let newest = newest.and_then(|rev| u64::try_from(rev).ok()).map(Revision);
    Ok((closed.max(0) as usize, dropped.max(0) as usize, newest))
}

/// The settled items under an outcome, at any depth, that a thread owes, in
/// no order. None but in a record from before: an item filed under an outcome is
/// its project's own, owed by no thread. What a digest weighs by sight
/// before it counts what [`settled_under`] counts.
pub(crate) fn settled_owed_under(conn: &Connection, outcome: &OutcomeId) -> R<Vec<String>> {
    column(
        conn,
        &format!("{SUBTREE} SELECT i.id FROM sub CROSS JOIN r_item i ON i.outcome = sub.id WHERE i.gone = 0 AND i.state IN ('closed', 'dropped') AND i.thread IS NOT NULL"),
        outcome.as_str(),
    )
}

/// The ids of an outcome and of its parts at any depth.
pub(crate) fn subtree(conn: &Connection, outcome: &OutcomeId) -> R<Vec<String>> {
    column(
        conn,
        &format!("{SUBTREE} SELECT id FROM sub"),
        outcome.as_str(),
    )
}

pub(crate) fn outcome_counts(conn: &Connection, outcome: &OutcomeId, now: Millis) -> R<Counts> {
    let mut counts = Counts::default();
    let Some(row) = ctx::get::<Outcome>(conn, outcome.as_str())? else {
        return Ok(counts);
    };
    let project = ctx::get::<Project>(conn, row.project.as_str())?;
    // While the project is paused or stopped its wakes are held, except for
    // what is kept.
    let mut kept_items: HashSet<String> = HashSet::new();
    let mut kept_outcomes: HashSet<String> = HashSet::new();
    let is_held = project.as_ref().is_some_and(held);
    if let (true, Some(pause)) = (is_held, project.as_ref().and_then(|p| p.pause.as_ref())) {
        kept_items.extend(pause.keep.items.iter().map(|i| i.to_string()));
        for kept in &pause.keep.outcomes {
            kept_outcomes.extend(subtree(conn, kept)?);
        }
    }
    let sql = format!(
        "{SUBTREE} SELECT i.id, i.outcome, i.state, i.holder_kind, i.lease_until, i.waits_open, \
         i.stuck_at, i.wake_due, i.round, i.failed_looks, i.said_stuck \
         FROM sub CROSS JOIN r_item i ON i.outcome = sub.id WHERE i.gone = 0"
    );
    let mut stmt = conn.prepare_cached(&sql)?;
    let mut rows = stmt.query([outcome.as_str()])?;
    while let Some(row) = rows.next()? {
        let state: String = row.get(2)?;
        let holder: String = row.get(3)?;
        let facts = ItemFacts {
            state: item_state(&state),
            holder: HolderKind::parse(&holder),
            lease_until: row.get(4)?,
            waits_open: row.get::<_, i64>(5)? as u32,
            stuck_at: row.get(6)?,
            wake_due: row.get(7)?,
            round: row.get::<_, i64>(8)? as u32,
            failed_looks: row.get::<_, i64>(9)? as u32,
            said: match row.get::<_, i64>(10)? {
                0 => None,
                2 => Some(StuckFor::Quiet),
                _ => Some(StuckFor::Said),
            },
        };
        match facts.state {
            ItemState::Closed => counts.closed += 1,
            ItemState::Dropped => counts.dropped += 1,
            ItemState::Later => counts.later += 1,
            ItemState::Open => {
                counts.open += 1;
                let wakes_held = is_held && {
                    let id: String = row.get(0)?;
                    let of: Option<String> = row.get(1)?;
                    !(kept_items.contains(&id) || of.is_some_and(|o| kept_outcomes.contains(&o)))
                };
                match status_of(&facts, wakes_held, now).map(|s| s.status) {
                    Some(Status::You) => counts.you += 1,
                    Some(Status::Moving) => counts.moving += 1,
                    Some(Status::Waiting) => counts.waiting += 1,
                    Some(Status::Stuck) => counts.stuck += 1,
                    None => {}
                }
            }
        }
    }
    Ok(counts)
}

// -------------------------------------------------------------------- queue

/// The order the queue is admitted in. A function of the rows alone, so two
/// hubs given the same rows produce the same order.
///
/// What someone said to run next goes first, the latest word first. Then
/// what a person is waiting on. Within each of those two, and then for the
/// rest:
///
/// - work waiting for a place is one queue across every project, first
///   come, first served: a place's room goes to whoever has waited longest
///   (admission passes over one whose model is not available, which keeps
///   its place in line);
/// - other work is fair across projects (every project's first before any
///   project's second), and within a project goes by what it is for (a Hive
///   thread's maintenance before agents calling on it), then by the rank of
///   its outcome, then by age.
pub fn order_queue(entries: Vec<QueueEntry>) -> Vec<QueueEntry> {
    // Within each tier, a parent coming back from its helper goes ahead
    // of new work, so started items finish before new ones begin.
    fn tier(entry: &QueueEntry) -> u8 {
        let kind = if entry.run_next.is_some() {
            0
        } else if entry.person_waiting {
            1
        } else {
            2
        };
        kind * 2 + u8::from(!entry.resuming)
    }
    fn for_place(entry: &QueueEntry) -> bool {
        matches!(entry.waits_for, Capacity::Place { .. })
    }
    // Its tier, whether it waits for a place, and its project: work for a
    // place is one group, whatever its project.
    type Group = (u8, bool, Option<ProjectId>);
    type Within = (u8, bool, Option<Rank>, Millis, String);
    // Within a project: by what it is for, by outcome rank (none last),
    // then age, then name. For a place: by age, then name.
    fn within(entry: &QueueEntry) -> Within {
        if for_place(entry) {
            return (0, false, None, entry.entered_at, entry.who.key());
        }
        (
            entry.priority.unwrap_or(1),
            entry.outcome_rank.is_none(),
            entry.outcome_rank.clone(),
            entry.entered_at,
            entry.who.key(),
        )
    }
    let mut groups: HashMap<Group, Vec<(Within, QueueEntry)>> = HashMap::new();
    for entry in entries {
        let place = for_place(&entry);
        let project = if place { None } else { entry.project.clone() };
        groups
            .entry((tier(&entry), place, project))
            .or_default()
            .push((within(&entry), entry));
    }
    let mut keyed: Vec<((u8, i64, usize), Within, QueueEntry)> = Vec::new();
    for ((tier, _, _), mut group) in groups {
        group.sort_by(|a, b| a.0.cmp(&b.0));
        for (turn, (within, entry)) in group.into_iter().enumerate() {
            // The latest "run next" goes first.
            let said = -entry.run_next.unwrap_or(0);
            let turn = if tier == 0 { 0 } else { turn };
            keyed.push(((tier, said, turn), within, entry));
        }
    }
    keyed.sort_by(|a, b| (&a.0, &a.1).cmp(&(&b.0, &b.1)));
    keyed.into_iter().map(|(_, _, entry)| entry).collect()
}

pub(crate) fn queue_order(conn: &Connection) -> R<Vec<QueueEntry>> {
    Ok(order_queue(ctx::list::<QueueEntry>(conn, "1", &[])?))
}

// -------------------------------------------------------------------- needs

/// What a Hive thread sees of another Hive thread of its project.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct HiveThread {
    pub thread: ThreadId,
    /// Its subject: the discussion's title.
    pub title: String,
    pub state: ThreadState,
    /// The threads it started, directly or through others.
    pub helpers: Vec<ThreadId>,
    /// The items it, or a thread under it, has claimed.
    pub holds: Vec<ItemId>,
    /// A hidden check-in of the hub's: it keeps no outcome, and
    /// `outcome.hand_over` to it is refused. Said only when so.
    #[serde(default, skip_serializing_if = "is_false")]
    pub hidden_check_in: bool,
}

fn is_false(v: &bool) -> bool {
    !*v
}

/// A project's Hive threads, each with the threads under it and what they
/// hold, so one Hive thread hands work another holds to it rather than
/// starting it again. Archived ones are left out.
pub(crate) fn hive_threads(conn: &Connection, project: &ProjectId) -> R<Vec<HiveThread>> {
    let Some(row) = ctx::get::<Project>(conn, project.as_str())? else {
        return Ok(Vec::new());
    };
    let threads = ctx::list::<Thread>(conn, "project = ?", &[Sql::Text(project.to_string())])?;
    let roles = ctx::list::<Role>(conn, "1", &[])?;
    let role_of = |t: &Thread| {
        t.role
            .as_ref()
            .and_then(|r| roles.iter().find(|role| &role.id == r))
    };
    let starter = |t: &Thread| match (&t.parent, &t.origin) {
        (Some(parent), _) => Some(parent.thread.clone()),
        (None, ThreadOrigin::Thread { thread }) => Some(thread.clone()),
        _ => None,
    };
    let mut out = Vec::new();
    let mut heads: Vec<&Thread> = threads
        .iter()
        .filter(|t| t.state != ThreadState::Archived && is_hive(&row, t, role_of(t)))
        .collect();
    heads.sort_by_key(|t| t.created_rev);
    for head in heads {
        // Every thread whose starters lead up to this one.
        let mut helpers = Vec::new();
        for t in &threads {
            let mut at = starter(t);
            for _ in 0..16 {
                let Some(id) = at.take() else { break };
                if id == head.id {
                    helpers.push(t.id.clone());
                    break;
                }
                at = threads.iter().find(|up| up.id == id).and_then(starter);
            }
        }
        let mut holds = Vec::new();
        for holder in std::iter::once(&head.id).chain(helpers.iter()) {
            for item in
                ctx::list::<Item>(conn, "claim_thread = ?", &[Sql::Text(holder.to_string())])?
            {
                if item.state.owed() {
                    holds.push(item.id);
                }
            }
        }
        // A hidden check-in is the hub's, one-shot: seen only while it
        // holds work or has threads under it.
        if head.origin.is_hidden_hub() && helpers.is_empty() && holds.is_empty() {
            continue;
        }
        out.push(HiveThread {
            thread: head.id.clone(),
            title: head.title.clone(),
            state: head.state,
            helpers,
            holds,
            hidden_check_in: head.origin.is_hidden_hub(),
        });
    }
    Ok(out)
}

/// What the hub keeps on an ask so a client can place it alone: the
/// project it is in (its item's, also when a thread of another project
/// asks it; else its thread's; with neither, the one the record raised it
/// in) and how many open items wait behind the item it is about.
///
/// A thread that straddles a sealed wall (`setting::straddles`) puts no ask
/// in its project: its work is no project's, its own included, so a new
/// ask of it stays outside projects. One it raised before it straddled
/// stays where it was (the hub places every open ask again after each
/// change: `hub::keep_asks`), still kept from it as its project's.
pub(crate) fn ask_place(conn: &Connection, ask: &Ask) -> R<(Option<ProjectId>, u32)> {
    let mut project = match &ask.thread {
        // Where the ask already is its thread's project, both readings
        // agree: the straddle is only asked (a walk up its parents) when
        // they would differ.
        Some(thread) => match ctx::get::<Thread>(conn, thread.as_str())? {
            Some(t) if t.project == ask.project => t.project,
            Some(t) if crate::reduce::reach::straddles_at(&t, &crate::registry::Look(conn))? => ask.project.clone(),
            Some(t) => t.project,
            None => None,
        },
        // Neither a thread nor an item to read it from: the project the
        // record raised it in (a sealed project's routine held too long,
        // `wait::held_too_long`), kept as it was. Re-read to none, it would
        // be the workspace's, shown to every open thread and every open
        // `ask.raised` routine across the wall.
        None if ask.item.is_none() => ask.project.clone(),
        None => None,
    };
    let mut waiting = 0;
    if let Some(item) = &ask.item {
        if let Some(row) = ctx::get::<Item>(conn, item.as_str())? {
            // An ask about an item is shown in the item's project, also
            // when a thread of another project asks it.
            if row.project.is_some() {
                project = row.project;
            }
            // The item's own count, kept by the hub: the one a screen shows on the item.
            waiting = row.behind;
        }
    }
    // An ask a View raised naming neither an item nor a thread that
    // resolves a project is its View's project's: a project's View never
    // raises one of no project, so it is never shown outside that
    // project's walls (a sealed compartment's above all).
    if project.is_none() {
        project = page_asks_project(conn, ask)?;
    }
    Ok((project, waiting))
}

/// The project of the View (`Actor::Page`) that raised an ask, read once,
/// as it is raised: from then on the ask keeps where it was raised
/// (`ask.project`), wherever its View moves or if it is deleted, so an ask
/// raised behind a sealed wall never leaves it. None for an ask a View did
/// not raise, and for a Home View's.
fn page_asks_project(conn: &Connection, ask: &Ask) -> R<Option<ProjectId>> {
    let Actor::Page { page, .. } = &ask.raised.by else {
        return Ok(None);
    };
    if ask.created_rev != Revision::ZERO {
        return Ok(ask.project.clone());
    }
    Ok(ctx::get::<SidebarPage>(conn, page.as_str())?.and_then(|view| view.project))
}

/// An open ask that needs a member.
#[derive(Clone, Debug, PartialEq)]
pub struct Need {
    pub ask: Ask,
    /// How many open items wait behind the item the ask is about.
    pub behind: u32,
    pub project: Option<ProjectId>,
}

pub(crate) fn needs(conn: &Connection, member: &MemberId) -> R<Vec<Need>> {
    let asks = ctx::list::<Ask>(
        conn,
        "state = 'open' AND (to_member IS NULL OR to_member = ?)",
        &[Sql::Text(member.to_string())],
    )?;
    let mut needs = Vec::with_capacity(asks.len());
    // An ask raised to a Hive thread is not the member's. One an earlier
    // hub asked on a channel (`on_channel`) is his like any other now.
    for ask in asks.into_iter().filter(|ask| ask.for_hive.is_none()) {
        let (waiting, mut project) = match &ask.item {
            Some(item) => match ctx::get::<Item>(conn, item.as_str())? {
                Some(row) => (row.behind, row.project),
                None => (0, None),
            },
            None => (0, None),
        };
        // Else where the ask was placed as it was raised (a View's ask of no
        // item in its View's project above all): never shown as of no
        // project when it has one.
        if project.is_none() {
            project = ask.project.clone();
        }
        needs.push(Need {
            ask,
            behind: waiting,
            project,
        });
    }
    needs.sort_by_cached_key(need_order);
    Ok(needs)
}

/// Where an ask lands in the record's own order of what needs a member
/// (`store.needs()`, `derive::needs`): not the order Inbox shows, which is
/// newest first by when each ask reached the member (`Ask::surfaced_at`,
/// falling back to `raised.at`, then `created_rev`). First the asks with
/// something waiting behind them, most first, by the hub's own count. The
/// rest are grouped by what they need: an option to take that the asker
/// recommended, a draft to send, a sign-off, anything else; oldest first
/// within a group. A recommendation lets a member answer many at once; it
/// never puts an ask above one that holds up work.
fn need_order(need: &Need) -> (bool, std::cmp::Reverse<u32>, u8, Millis, AskId) {
    let holds_up_work = need.behind > 0;
    let needs = |kind: PartKind| need.ask.parts.iter().any(|p| p.spec.kind() == kind);
    let group = if holds_up_work || need.ask.parts.iter().any(|p| p.recommended.is_some()) {
        0
    } else if needs(PartKind::Draft) {
        1
    } else if needs(PartKind::SignOff) {
        2
    } else {
        3
    };
    (
        !holds_up_work,
        std::cmp::Reverse(need.behind),
        group,
        need.ask.raised.at,
        need.ask.id.clone(),
    )
}

// -------------------------------------------------------------------- since

pub(crate) fn since(conn: &Connection, member: &MemberId, rev: Revision) -> R<Vec<Event>> {
    let seen: HashMap<RowRef, Revision> =
        ctx::list::<Seen>(conn, "member = ?", &[Sql::Text(member.to_string())])?
            .into_iter()
            .map(|s| (s.row, s.seen_rev))
            .collect();
    let events = crate::store::read_events_since(conn, rev)?;
    Ok(events
        .into_iter()
        .filter(|event| event.actor.member() != Some(member))
        .filter(|event| {
            seen.get(&event.row)
                .is_none_or(|seen_rev| *seen_rev < event.rev)
        })
        .collect())
}

/// The accounts as they are now, with how many threads are bound to each.
/// An archived thread is bound to nothing.
pub(crate) fn accounts(conn: &Connection) -> R<Vec<AccountView>> {
    let sql = format!(
        "SELECT json_extract(body, '$.account.name'), COUNT(*) FROM {} \
         WHERE gone = 0 AND state != 'archived' \
         AND json_extract(body, '$.account.name') IS NOT NULL GROUP BY 1",
        crate::schema::table(RowKind::Thread)
    );
    let mut bound: std::collections::HashMap<String, u32> = std::collections::HashMap::new();
    let mut stmt = conn.prepare_cached(&sql)?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        bound.insert(row.get(0)?, row.get(1)?);
    }
    // An account that serves only the member's own turns is held by its
    // node's harness: the gateway never picks it.
    let workspace = ctx::get::<Workspace>(conn, WORKSPACE_KEY)?;
    let pill_router = workspace.as_ref().and_then(|w| w.pill_router.clone());
    let routing = workspace.map(|workspace| workspace.routing).unwrap_or_default();
    let rows: Vec<Account> = ctx::list::<Account>(conn, "1", &[])?.into_iter().filter(|account| !account.serves.own_turns()).collect();
    // Every harness the workspace has added ([`active_harnesses`]: never
    // one only available, such as Codex Security before a member adds it,
    // nor one removed): an API provider serves exactly the ones whose auth
    // it is, and a sign-in serves none through the gateway (its harness
    // runs straight against its provider on a grant) but is told the
    // harnesses that run on it; one told none is kept up by nothing
    // ([`AccountView::sign_in_in_use`]).
    let harnesses = active_harnesses(&ctx::list::<Harness>(conn, "1", &[])?, &routing);
    let models = ctx::list::<Model>(conn, "1", &[])?;
    let mut views: Vec<AccountView> = rows
        .iter()
        .map(|account| {
            let mut view = account.view(bound.get(&account.name).copied().unwrap_or(0));
            match account.kind {
                // Of what it serves, each of those harnesses is sent only
                // what it may run: never another maker's model in a
                // maker's harness, as its turns are told.
                AccountKind::Key => {
                    view.harnesses = pill_proto::api::served_by(&account.name, &harnesses, &routing, &rows);
                    for harness in &view.harnesses {
                        // The harness's own list, where it bounds what it
                        // runs here, worked out once for all the provider's
                        // models.
                        let on_it = pill_proto::api::EffectiveAuth::Api { provider: Some(account.name.clone()) };
                        let native = pill_proto::api::native_bound_applies(harness, &on_it).then(|| pill_proto::api::harness_native_models(harness, &models, &rows)).flatten();
                        let listed = |model: &str, id: &str| native.as_ref().is_none_or(|native| pill_proto::api::native_allows_in(harness, native, model, Some(id), models.iter().find(|row| row.name == model)));
                        let withheld: Vec<String> = account
                            .models
                            .iter()
                            .filter(|(model, id)| {
                                !(pill_proto::api::provider_model_fits(harness, model, id, &models, &rows) && listed(model, id))
                                    || !pill_proto::api::harness_model_enabled(harness, &pill_proto::api::api_source_key(&account.name), model, &routing, &rows, pill_router.as_ref())
                            })
                            .map(|(model, _)| model.clone())
                            .collect();
                        if !withheld.is_empty() {
                            view.withheld.insert(harness.clone(), withheld);
                        }
                    }
                }
                // The harnesses that run on this sign-in: the gateway still
                // sends none of their requests to it, but its models are up
                // only while one of them does.
                AccountKind::SignIn => view.harnesses = sign_in_harnesses(account, &harnesses, &routing, &rows),
            }
            view.only_harnesses = true;
            view
        })
        .collect();
    // The workspace's pill-router, while it is connected and on: the
    // gateway's views of it, one for each wire it serves models in, serving
    // the harnesses put on it, and one of its grant broker while Antigravity
    // is on it (Antigravity runs on an account leased from it, never through
    // the gateway, but the models it leases are up while it does). A model
    // row that is off and that pill-router would not bring back up now
    // ([`pill_router_raises`]: out for now, turned off by a member, or run
    // by no harness on it) is
    // left out of them all, so the gateway never turns it up behind the
    // record's back; one that is up stays in, whether or not pill-router can
    // serve it this minute.
    if let Some(pr) = pill_router.as_ref().filter(|pr| pr.enabled) {
        let on_pr = pill_router_harnesses(&harnesses, &routing, &rows);
        let rows_of: HashMap<&str, &Model> = models.iter().map(|row| (row.name.as_str(), row)).collect();
        let mut shown = pr.clone();
        shown.models.retain(|id, _| rows_of.get(id.as_str()).is_none_or(|row| row.state != ModelState::Off || pill_router_raises(row, Some(pr), &on_pr, &routing)));
        let on_it: Vec<String> = on_pr.iter().filter(|id| id.as_str() != "antigravity").cloned().collect();
        // An AI lab's harness on pill-router is sent only what the harness
        // itself lists ([`pill_proto::api::harness_native_models`]), where
        // that bounds it there.
        let natives: BTreeMap<String, std::collections::BTreeSet<String>> = on_it
            .iter()
            .filter(|h| pill_proto::api::native_bound_applies(h, &pill_proto::api::EffectiveAuth::PillRouter))
            .filter_map(|h| pill_proto::api::harness_native_models(h, &models, &rows).map(|set| (h.clone(), set)))
            .collect();
        views.extend(pill_router_views_bounded(&shown, pr, &on_it, &routing, &natives, &rows_of, |name| bound.get(name).copied().unwrap_or(0)));
        if on_pr.iter().any(|id| id == "antigravity") {
            views.extend(pill_router_antigravity_view(&shown, &routing, |name| bound.get(name).copied().unwrap_or(0)));
        }
    }
    views.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(views)
}

/// The harnesses that run in the workspace, by name as written, that the
/// accounts are worked out for: each added one ([`HarnessStatus::Added`]),
/// never one only available (shipped and not added: Codex Security until a
/// member adds it) or removed. A record with no harness rows at all (one
/// no hub seeded) has every harness with an account of its own but Codex
/// Security, which is never added by default, and any its routing names.
pub(crate) fn active_harnesses(harnesses: &[Harness], routing: &Routing) -> Vec<String> {
    if !harnesses.is_empty() {
        return harnesses.iter().filter(|h| h.state == HarnessStatus::Added).map(|h| h.name.clone()).collect();
    }
    let mut out: Vec<String> = pill_proto::api::ACCOUNT_HARNESSES
        .iter()
        .map(|k| k.harness)
        .filter(|h| *h != pill_proto::api::CODEX_SECURITY)
        .map(str::to_owned)
        .collect();
    for harness in routing.harnesses.keys() {
        if !out.iter().any(|h| pill_proto::api::harness_id(h) == pill_proto::api::harness_id(harness)) {
            out.push(harness.clone());
        }
    }
    out
}

/// The harnesses among `harnesses` ([`active_harnesses`]) that run on the
/// sign-in `account`, by id, sorted, each once: those whose auth is it
/// ([`pill_proto::api::harness_auth`]), or one of whose several sources it
/// is ([`pill_proto::api::effective_sources`]: OpenCode on its account
/// beside pill-router and API providers). `accounts` are those the gateway
/// is told of (none serving the member's own turns alone).
pub(crate) fn sign_in_harnesses(account: &Account, harnesses: &[String], routing: &Routing, accounts: &[Account]) -> Vec<String> {
    let mut runs: Vec<String> = harnesses
        .iter()
        .filter(|h| pill_proto::api::effective_sources(h, routing, accounts).iter().any(|auth| auth.account() == Some(account.name.as_str())))
        .map(|h| pill_proto::api::harness_id(h))
        .collect();
    runs.sort();
    runs.dedup();
    runs
}

/// What tells whether the hub keeps a direct sign-in up (renews it, reads
/// its limits, asks to sign it in again), as the gateway's view of it says
/// ([`AccountView::sign_in_in_use`]): an added harness runs on it. Worked
/// out once from the record's harness rows, routing and accounts, then
/// asked of each account.
pub(crate) struct SignInUse {
    /// [`active_harnesses`].
    active: Vec<String>,
    routing: Routing,
    /// The accounts the gateway is told of: none serving the member's own
    /// turns alone, as [`accounts`] leaves them out.
    told: Vec<Account>,
}

impl SignInUse {
    pub(crate) fn new(harnesses: &[Harness], routing: Routing, accounts: &[Account]) -> SignInUse {
        let active = active_harnesses(harnesses, &routing);
        let told = accounts.iter().filter(|a| !a.serves.own_turns()).cloned().collect();
        SignInUse { active, routing, told }
    }

    /// Whether `account` is kept up: an added harness runs on it. Any
    /// account but a direct sign-in of a provider pill ships a harness of
    /// (an API key, one leased, one of another provider, one serving the
    /// member's own turns alone, which the gateway is never told of) is
    /// kept up as ever.
    pub(crate) fn in_use(&self, account: &Account) -> bool {
        if account.kind != AccountKind::SignIn || account.leased || account.serves.own_turns() || !pill_proto::api::has_account_harness(&account.provider) {
            return true;
        }
        !sign_in_harnesses(account, &self.active, &self.routing, &self.told).is_empty()
    }
}

/// The harnesses among `harnesses` put on pill-router, by id, sorted, each
/// once: Antigravity among them (on an account leased from it), never one
/// that cannot reach it ([`pill_proto::api::pill_router_unreachable`]).
pub(crate) fn pill_router_harnesses(harnesses: &[String], routing: &Routing, accounts: &[Account]) -> Vec<String> {
    let mut on_it: Vec<String> = harnesses
        .iter()
        .filter(|h| pill_proto::api::effective_sources(h, routing, accounts).contains(&pill_proto::api::EffectiveAuth::PillRouter))
        .map(|h| pill_proto::api::harness_id(h))
        .filter(|id| pill_proto::api::pill_router_unreachable(id).is_none())
        .collect();
    on_it.sort();
    on_it.dedup();
    on_it
}

/// Whether pill-router carries the model row `row`, as it is configured:
/// it is connected and on, routes the model, and the member left it on
/// there. A row a member turned off (`member_off`: its accounts emptied by
/// hand) never; a row pill-router made (`from_pill_router`, no account)
/// always, it being pill-router's to follow; any other (one an account
/// serves, a member named or changed, or one its last account stopped
/// serving) where a harness on pill-router (`on_pr`,
/// [`pill_router_harnesses`]) runs it there
/// ([`pill_proto::api::pill_router_serves_for`]), and is one the row's names
/// leave it to, where it has any (a row named for Claude Code alone is
/// never carried by OpenCode on pill-router).
///
/// Whether pill-router answers as it should this minute (`status`) or says
/// it can serve the model now (`available`) is not asked: a row that is up
/// and that pill-router carries stays up when its last account stops
/// serving it, though pill-router is out for a while (a model out for a
/// while is still the role's). Bringing a row that is off back up asks
/// that too ([`pill_router_raises`]).
///
/// "Left on" is the member's switch of it on pill-router, or a harness on
/// pill-router turning it on for itself alone ([`pill_router_wanted`]),
/// and a harness runs it there only where it has it on
/// ([`pill_proto::api::pill_router_serves_for`]).
pub(crate) fn pill_router_carries(row: &Model, pr: Option<&PillRouter>, on_pr: &[String], routing: &Routing) -> bool {
    if row.member_off {
        return false;
    }
    let Some(pr) = pr.filter(|pr| pr.enabled) else { return false };
    let Some(m) = pill_proto::api::pill_router_model(pr, &row.name) else { return false };
    if !pill_router_wanted(m, on_pr, routing) {
        return false;
    }
    if row.accounts.is_empty() && row.from_pill_router {
        return true;
    }
    let named = |harness: &str| row.names.harnesses.is_empty() || row.names.harnesses.iter().any(|n| pill_proto::api::harness_id(&n.harness) == harness);
    on_pr.iter().any(|harness| named(harness) && pill_proto::api::pill_router_serves_for(Some(pr), &row.name, harness, routing))
}

/// Whether a model pill-router routes is on for any of `on_pr` (harnesses
/// on pill-router, by id): the member left it on there, or one of them
/// turned it on for itself alone ([`Routing::harness_models`]).
pub(crate) fn pill_router_wanted(m: &PillRouterModel, on_pr: &[String], routing: &Routing) -> bool {
    m.enabled || on_pr.iter().any(|harness| pill_proto::api::harness_model_override(routing, harness, pill_proto::api::SOURCE_PILL_ROUTER, &m.id) == Some(true))
}

/// Whether `harness` on the pill-router `pr` (all it routes) has `m` on: its
/// own word, else what is on for it there by default
/// ([`pill_proto::api::pill_router_model_default_for`]).
fn pill_router_on_for(pr: &PillRouter, m: &PillRouterModel, harness: &str, routing: &Routing) -> bool {
    pill_proto::api::harness_model_override(routing, harness, pill_proto::api::SOURCE_PILL_ROUTER, &m.id).unwrap_or_else(|| pill_proto::api::pill_router_model_default_for(pr, harness, m))
}

/// Whether pill-router brings the model row `row` back up, were it off: it
/// carries it ([`pill_router_carries`]), answers as it should (`status`)
/// and says it can serve it now (`available`). `available` only ever lifts
/// a model: one that is up is never put off or limited for it, so this is
/// asked of a row that is off alone.
pub(crate) fn pill_router_raises(row: &Model, pr: Option<&PillRouter>, on_pr: &[String], routing: &Routing) -> bool {
    if !pill_router_carries(row, pr, on_pr, routing) {
        return false;
    }
    let Some(pr) = pr else { return false };
    pr.status.as_ref().is_none_or(|status| status.ok) && pill_proto::api::pill_router_model(pr, &row.name).is_some_and(|m| m.available)
}

/// The gateway's view of pill-router's Antigravity grant broker
/// ([`pill_proto::api::PILL_ROUTER_GATEWAY_ANTIGRAVITY`]), for Antigravity
/// put on pill-router: the models the broker leases that the member left on
/// (`AntigravityGrant`). A sign-in, `leased`, with no credential, running
/// Antigravity alone: the gateway sends it no request (Antigravity runs on
/// the lease itself, never over HTTP), but the models it lists are up while
/// it does, as a sign-in's are while a harness runs on it. None where the
/// broker leases nothing.
///
/// Antigravity's own choice of pill-router's models
/// ([`Routing::harness_models`]) decides which are on for it.
pub fn pill_router_antigravity_view(pr: &PillRouter, routing: &Routing, threads: impl Fn(&str) -> u32) -> Option<AccountView> {
    use pill_proto::api::{PILL_ROUTER_GATEWAY_ANTIGRAVITY, PILL_ROUTER_PROVIDER};
    if !pr.enabled {
        return None;
    }
    let models: BTreeMap<String, String> = pr.models.values().filter(|m| pill_router_on_for(pr, m, "antigravity", routing) && m.wires.contains(&PillRouterWire::AntigravityGrant)).map(|m| (m.id.clone(), m.id.clone())).collect();
    if models.is_empty() {
        return None;
    }
    Some(AccountView {
        name: PILL_ROUTER_GATEWAY_ANTIGRAVITY.to_owned(),
        provider: PILL_ROUTER_PROVIDER.to_owned(),
        kind: AccountKind::SignIn,
        format: "gemini".to_owned(),
        address: pr.url.clone(),
        credential: String::new(),
        key_in: None,
        models,
        state: AccountState::Ok,
        cause: None,
        until: None,
        locks: Vec::new(),
        windows: Vec::new(),
        billed_by_use: false,
        threads: threads(PILL_ROUTER_GATEWAY_ANTIGRAVITY),
        created_rev: Revision::ZERO,
        renew_lead_ms: None,
        harnesses: vec!["antigravity".to_owned()],
        only_harnesses: true,
        withheld: BTreeMap::new(),
        leased: true,
        model_caps: BTreeMap::new(),
    })
}

/// One of pill-router's views: its name, its format, how a key is put on
/// it where the hub holds one, and which models it serves.
type ViewOf = (&'static str, &'static str, KeyIn, fn(&PillRouterModel) -> bool);

/// The gateway's views of the workspace's pill-router `pr` for the
/// harnesses on it (`on_it`, by id): no account row of the record's, so
/// nothing a member adds or removes. One in each wire pill-router serves
/// models in, of the models the member left on:
/// [`pill_proto::api::PILL_ROUTER_GATEWAY_ANTHROPIC`] (Anthropic's Messages
/// API), [`pill_proto::api::PILL_ROUTER_GATEWAY_OPENAI_RESPONSES`] (OpenAI's
/// Responses API, which serves chat completions besides), and
/// [`pill_proto::api::PILL_ROUTER_GATEWAY_OPENAI_CHAT`] for the models
/// served in chat completions and not the Responses API, so no request in
/// chat completions finds two views of one model. A view with no model is
/// left out, and none is made for no harness. Each harness is sent only
/// what it may run there and can send in its wire (`withheld`), and told
/// what each model can do (`model_caps`). Its key is the one the hub keeps
/// (`pill-router:key`); with none, pill-router's model endpoints are open
/// and nothing is sent (`KeyIn::None`).
///
/// A model is in a view where the member left it on or a harness on it
/// turned it on for itself alone ([`Routing::harness_models`]); each
/// harness that has it off is kept from it (`withheld`).
pub fn pill_router_views(pr: &PillRouter, on_it: &[String], routing: &Routing, threads: impl Fn(&str) -> u32) -> Vec<AccountView> {
    pill_router_views_bounded(pr, pr, on_it, routing, &BTreeMap::new(), &HashMap::new(), threads)
}

/// [`pill_router_views`], each AI lab's harness among `on_it` withheld every
/// model its own list (`natives`, by harness id:
/// [`pill_proto::api::harness_native_models`]) leaves out. `rows` are the
/// model rows by name, for the harness's own names of each. `whole` is
/// pill-router with every model it routes, where `pr` leaves some out: what
/// is on for a harness by default is read across them all
/// ([`pill_proto::api::pill_router_model_default_for`]).
pub fn pill_router_views_bounded(pr: &PillRouter, whole: &PillRouter, on_it: &[String], routing: &Routing, natives: &BTreeMap<String, std::collections::BTreeSet<String>>, rows: &HashMap<&str, &Model>, threads: impl Fn(&str) -> u32) -> Vec<AccountView> {
    use pill_proto::api::{PILL_ROUTER_GATEWAY_ANTHROPIC, PILL_ROUTER_GATEWAY_OPENAI_CHAT, PILL_ROUTER_GATEWAY_OPENAI_RESPONSES, PILL_ROUTER_PROVIDER, PILL_ROUTER_SECRET_NAME};
    if !pr.enabled || on_it.is_empty() {
        return Vec::new();
    }
    let wires: [ViewOf; 3] = [
        (PILL_ROUTER_GATEWAY_ANTHROPIC, "messages", KeyIn::Header("x-api-key".into()), |m| m.wires.contains(&PillRouterWire::Anthropic)),
        (PILL_ROUTER_GATEWAY_OPENAI_RESPONSES, "responses", KeyIn::Bearer, |m| m.wires.contains(&PillRouterWire::OpenaiResponses)),
        (PILL_ROUTER_GATEWAY_OPENAI_CHAT, "chat", KeyIn::Bearer, |m| m.wires.contains(&PillRouterWire::OpenaiChat) && !m.wires.contains(&PillRouterWire::OpenaiResponses)),
    ];
    let mut views = Vec::new();
    for (name, format, keyed, serves) in wires {
        let served: Vec<&PillRouterModel> = pr.models.values().filter(|m| pill_router_wanted(m, on_it, routing) && serves(m)).collect();
        if served.is_empty() {
            continue;
        }
        let models: BTreeMap<String, String> = served.iter().map(|m| (m.id.clone(), m.id.clone())).collect();
        // What each can do, as a harness asks the gateway's `/v1/models`:
        // its limits as its id says them, whether it takes tools over HTTP
        // as pill-router says, and its input as pill-router says
        // (`input`, deny by default), else pictures as its id suggests.
        let model_caps: BTreeMap<String, pill_proto::catalog::GatewayModelCaps> = served
            .iter()
            .map(|m| {
                let (caps, _) = pill_proto::catalog::default_caps(format, &m.id);
                let takes = |modality: &str| m.input.as_ref().map(|input| input.takes(modality));
                let said = pill_proto::catalog::GatewayModelCaps {
                    context_window: caps.context_window,
                    max_output_tokens: caps.max_output_tokens,
                    supports_reasoning: caps.supports_reasoning.then_some(true),
                    supports_vision: takes("image").or(caps.supports_vision.then_some(true)),
                    supports_tools: Some(m.http_tools_supported),
                    supports_pdf: takes("pdf"),
                    supports_audio: takes("audio"),
                    supports_video: takes("video"),
                };
                (m.id.clone(), said)
            })
            .collect();
        let mut withheld: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let empty = std::collections::BTreeSet::new();
        let native_of = |harness: &str| natives.get(harness).unwrap_or(&empty);
        for harness in on_it {
            let not: Vec<String> = served
                .iter()
                .filter(|m| {
                    let named = |name: &str| pill_proto::api::native_allows_in(harness, native_of(harness), name, None, rows.get(name).copied());
                    let off_list = natives.contains_key(harness) && !(named(&m.id) || m.aliases.iter().any(|alias| named(alias)));
                    !pill_proto::api::pill_router_model_runs_in(harness, m) || !m.speaks_with(harness) || !pill_router_on_for(whole, m, harness, routing) || off_list
                })
                .map(|m| m.id.clone())
                .collect();
            if !not.is_empty() {
                withheld.insert(harness.clone(), not);
            }
        }
        views.push(AccountView {
            name: name.to_owned(),
            provider: PILL_ROUTER_PROVIDER.to_owned(),
            kind: AccountKind::Key,
            format: format.to_owned(),
            address: pr.url.clone(),
            credential: if pr.has_key { PILL_ROUTER_SECRET_NAME.to_owned() } else { String::new() },
            key_in: Some(if pr.has_key { keyed } else { KeyIn::None }),
            models,
            state: AccountState::Ok,
            cause: None,
            until: None,
            locks: Vec::new(),
            windows: Vec::new(),
            billed_by_use: false,
            threads: threads(name),
            created_rev: Revision::ZERO,
            renew_lead_ms: None,
            harnesses: on_it.to_vec(),
            only_harnesses: true,
            withheld,
            leased: false,
            model_caps,
        });
    }
    views
}
