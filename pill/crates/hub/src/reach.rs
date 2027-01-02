//! What the gateway is told of a thread's reach: its root thread, the
//! compartment its spend is kept under, and the accounts whose reach covers
//! it. The record decides who may use what (`Reach`); the hub works it out
//! for each token from the record's rows, again whenever a thread, an
//! account, a project or a compartment changes, so the gateway picks,
//! moves and fails over among those accounts alone.

use std::collections::{HashMap, HashSet};

use pill_proto::{
    reaching_of, Account, Ask, Compartment, CompartmentId, Event, EventKind, HubState, PillRouter, Project, ProjectId, ProjectState, ReachLookup,
    Reaching, RowKind, Thread, ThreadId, ThreadState, Workspace, WORKSPACE_KEY,
};
use pill_record::{SqliteStore, StoreError};

use crate::tokens::Tokens;

/// A thread's reach, as a token's seat carries it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SeatReach {
    pub root: Option<ThreadId>,
    pub compartment: Option<CompartmentId>,
    /// The accounts that may serve it, by name, sorted.
    pub eligible: Vec<String>,
    /// The accounts it is put on first where several serve its model, in
    /// order ([`pill_gateway::pick::Ask::prefer`]): a multi-source harness's
    /// sources in the order its turns try them. Empty for any other.
    pub prefer: Vec<String>,
    /// It may start no new work now ([`Holds`]): only a turn the record
    /// runs is served, never work its node says it holds of itself.
    pub held: bool,
}

/// What holds threads from new work, read once for many threads: the hub
/// is paused or off, or an open ask a thread raised as blocking waits. A
/// thread's paused or stopped project holds it too, unless the pause keeps
/// it (`kept_through_pause`). As the record has it for a turn wanted
/// (`hub::try_start`, `blocked_by`): what may not start a turn may not
/// spend through work its node began of itself either.
pub struct Holds {
    hub_off: bool,
    blocked: HashSet<ThreadId>,
    /// Each project a thread held was found in, read once for the batch
    /// (B50 R6): a full reseat of many threads in one project reads it once.
    projects: std::cell::RefCell<HashMap<ProjectId, Option<Project>>>,
}

impl Holds {
    pub fn read(store: &SqliteStore) -> Result<Holds, StoreError> {
        let hub_off = hub_is_off(store)?;
        let blocked = store.open_asks()?.into_iter().filter(|ask| ask.blocking).filter_map(|ask| ask.thread).collect();
        Ok(Holds { hub_off, blocked, projects: Default::default() })
    }

    /// Whether `row` may start no new work now.
    pub fn held(&self, store: &SqliteStore, row: &Thread) -> Result<bool, StoreError> {
        if self.hub_off || self.blocked.contains(&row.id) {
            return Ok(true);
        }
        let Some(id) = &row.project else { return Ok(false) };
        let cached = self.projects.borrow().get(id).cloned();
        let project = match cached {
            Some(project) => project,
            None => {
                let project = store.find::<Project>(id.as_str())?;
                self.projects.borrow_mut().insert(id.clone(), project.clone());
                project
            }
        };
        project_holds(store, project.as_ref(), row)
    }

    /// Whether one thread may start no new work now, as [`Holds::held`]
    /// says of it, without reading every open ask of the workspace: only
    /// that thread's own open asks are read (the index on an ask's thread
    /// and state), so a call between turns costs the same however many
    /// asks wait elsewhere.
    pub fn held_thread(store: &SqliteStore, row: &Thread) -> Result<bool, StoreError> {
        Ok(paused(store, row)? || store.open_asks_of_thread(&row.id)?.into_iter().any(|ask| ask.blocking))
    }
}

/// Whether the hub or `row`'s project is paused, stopped or off, so that
/// nothing at all is begun for it, a compaction of the hub's own included.
/// Not for a blocking ask of its own, which holds only its own work.
pub(crate) fn paused(store: &SqliteStore, row: &Thread) -> Result<bool, StoreError> {
    Ok(hub_is_off(store)? || held_by_project(store, row)?)
}

/// The hub is paused or off: every thread is held.
fn hub_is_off(store: &SqliteStore) -> Result<bool, StoreError> {
    Ok(store.find::<Workspace>(WORKSPACE_KEY)?.is_some_and(|w| w.hub_state != HubState::Running))
}

/// `row`'s project holds it: paused or stopped and not keeping it, or
/// archived. A thread outside projects, or of a project the record no
/// longer has, is held by none.
fn held_by_project(store: &SqliteStore, row: &Thread) -> Result<bool, StoreError> {
    let Some(id) = &row.project else { return Ok(false) };
    project_holds(store, store.find::<Project>(id.as_str())?.as_ref(), row)
}

/// Whether the thread's project, as read, holds it.
fn project_holds(store: &SqliteStore, project: Option<&Project>, row: &Thread) -> Result<bool, StoreError> {
    let Some(project) = project else { return Ok(false) };
    Ok(match project.state {
        ProjectState::Active => false,
        // Only this thread's own outcomes and claims are read
        // (`open_items_claimed_by`), never every item of the workspace.
        ProjectState::Paused | ProjectState::Stopped => !crate::runner::kept_through_pause(store, project, row)?,
        ProjectState::Archived => true,
    })
}

pub(crate) struct Look<'a>(pub(crate) &'a SqliteStore);

impl ReachLookup for Look<'_> {
    type Error = StoreError;
    /// A parent is read removed or not ([`SqliteStore::find_any_thread`]):
    /// a helper kept alive when the hidden worker it came from is swept is
    /// still behind that worker's wall.
    fn thread(&self, id: &ThreadId) -> Result<Option<Thread>, StoreError> {
        self.0.find_any_thread(id.as_str())
    }
    fn project(&self, id: &ProjectId) -> Result<Option<Project>, StoreError> {
        self.0.find::<Project>(id.as_str())
    }
    fn compartment(&self, id: &CompartmentId) -> Result<Option<Compartment>, StoreError> {
        self.0.find::<Compartment>(id.as_str())
    }
}

/// [`Look`], with a thread read removed or not
/// ([`SqliteStore::find_any_thread`]): a removed thread's lineage is kept
/// whole, so its reach is what it was.
pub(crate) struct LookAny<'a>(pub(crate) &'a SqliteStore);

impl ReachLookup for LookAny<'_> {
    type Error = StoreError;
    fn thread(&self, id: &ThreadId) -> Result<Option<Thread>, StoreError> {
        self.0.find_any_thread(id.as_str())
    }
    fn project(&self, id: &ProjectId) -> Result<Option<Project>, StoreError> {
        self.0.find::<Project>(id.as_str())
    }
    fn compartment(&self, id: &CompartmentId) -> Result<Option<Compartment>, StoreError> {
        self.0.find::<Compartment>(id.as_str())
    }
}

/// A thread's reach, removed or not, its parents read removed or not
/// ([`LookAny`]): a removed thread's work is still its own project's, its
/// parents' and its root's, sealed or not, as it was before it went.
pub fn reaching_any(store: &SqliteStore, row: &Thread) -> Result<Reaching, StoreError> {
    reaching_of(row, &LookAny(store))
}

/// A project's work (none: outside projects), with no thread.
pub fn of_work(store: &SqliteStore, project: Option<&ProjectId>) -> Result<Reaching, StoreError> {
    Ok(Reaching::work(pill_proto::reach_ctx_of(project, &Look(store))?))
}

/// A thread as a reach sees it, read from the store.
pub fn reaching(store: &SqliteStore, row: &Thread) -> Result<Reaching, StoreError> {
    reaching_of(row, &Look(store))
}

/// A thread's reach, for its `harness` (as its row names it): a Codex
/// Security thread's never takes an Antigravity, Google or Gemini account,
/// nor any of pill-router's views but its Responses API one
/// ([`crate::codex_security::eligible_for`]: the owner's anti-ban rule).
fn of(reaching: &Reaching, harness: Option<&str>, accounts: &[Account], pill_router: Option<&PillRouter>) -> SeatReach {
    let mut eligible: Vec<String> = accounts.iter().filter(|a| reaching.covers(&a.reach)).map(|a| a.name.clone()).collect();
    eligible.extend(pill_router_reaches(std::slice::from_ref(reaching), pill_router));
    eligible.sort();
    eligible.dedup();
    let eligible = crate::codex_security::eligible_for(harness, eligible, accounts);
    SeatReach { root: reaching.own.root.clone(), compartment: reaching.compartment().cloned(), eligible, held: false, prefer: Vec::new() }
}

/// The gateway's views of the workspace's pill-router that reach work of
/// `required`, by name: every one while it is connected and on and none of
/// the work is in a sealed compartment, which pill-router never reaches.
pub fn pill_router_reaches(required: &[Reaching], pill_router: Option<&PillRouter>) -> Vec<String> {
    match pill_router {
        Some(pr) if pr.enabled && !required.iter().any(Reaching::sealed) => pill_proto::api::PILL_ROUTER_GATEWAY_ACCOUNTS.iter().map(|name| (*name).to_owned()).collect(),
        _ => Vec::new(),
    }
}

/// The workspace's pill-router, as the record has it now.
fn pill_router_of(store: &SqliteStore) -> Result<Option<PillRouter>, StoreError> {
    Ok(store.find::<Workspace>(WORKSPACE_KEY)?.and_then(|ws| ws.pill_router))
}

/// One thread's reach.
pub fn seat_reach(store: &SqliteStore, row: &Thread) -> Result<SeatReach, StoreError> {
    let accounts = store.all::<Account>()?;
    let pill_router = pill_router_of(store)?;
    seat_reach_with(store, row, &accounts, pill_router.as_ref())
}

/// One thread's reach, the accounts and the pill-router already read: a
/// batch that seats several threads reads them once ([`reseat`]).
fn seat_reach_with(store: &SqliteStore, row: &Thread, accounts: &[Account], pill_router: Option<&PillRouter>) -> Result<SeatReach, StoreError> {
    seat_reach_pinned(store, row, accounts, pill_router, &mut Pins::new(store))
}

/// [`seat_reach_with`], the routing and roles' sources read once for a
/// batch ([`Pins`]).
fn seat_reach_pinned(store: &SqliteStore, row: &Thread, accounts: &[Account], pill_router: Option<&PillRouter>, pins: &mut Pins<'_>) -> Result<SeatReach, StoreError> {
    let held = Holds::held_thread(store, row)?;
    let reach = SeatReach { held, ..of(&reaching(store, row)?, row.harness.as_deref(), accounts, pill_router) };
    pins.apply(row, accounts, pill_router, reach)
}

/// What seats a thread of a multi-source harness (OpenCode, Pi) on its
/// sources ([`Pins::apply`]): the workspace's routing and each role read
/// once each, and only once a thread of such a harness is seated. A batch
/// that seats many threads keeps one ([`seats`]).
struct Pins<'a> {
    store: &'a SqliteStore,
    routing: Option<pill_proto::Routing>,
    roles: HashMap<pill_proto::RoleId, Option<pill_proto::Role>>,
}

impl<'a> Pins<'a> {
    fn new(store: &'a SqliteStore) -> Pins<'a> {
        Pins { store, routing: None, roles: HashMap::new() }
    }

    fn routing(&mut self) -> Result<&pill_proto::Routing, StoreError> {
        if self.routing.is_none() {
            self.routing = Some(self.store.find::<Workspace>(WORKSPACE_KEY)?.map(|ws| ws.routing).unwrap_or_default());
        }
        Ok(self.routing.as_ref().expect("read above"))
    }

    fn role(&mut self, role: &pill_proto::RoleId) -> Result<Option<pill_proto::Role>, StoreError> {
        if let Some(row) = self.roles.get(role) {
            return Ok(row.clone());
        }
        let row = self.store.find::<pill_proto::Role>(role.as_str())?;
        self.roles.insert(role.clone(), row.clone());
        Ok(row)
    }

    /// `reach` for `row`: a thread of a multi-source harness on several
    /// sources pinned to one for its model ([`pill_proto::api::pinned_source`],
    /// as its turns are: its own source, else its role's while it runs its
    /// role's model, never a fallback's) that runs that model there
    /// ([`pill_proto::api::source_runs_model`]) keeps none of the harness's
    /// other sources, so the gateway sends its requests to that one alone,
    /// never to another that serves the same model. Any other (none chosen,
    /// a fallback's model, or a pin that cannot run it) keeps them all (its
    /// harness's side requests go wherever serves them), put on them in the
    /// order its turns try them ([`SeatReach::prefer`]:
    /// [`pill_proto::api::resolve_turn_auth`]'s order).
    fn apply(&mut self, row: &Thread, accounts: &[Account], pill_router: Option<&PillRouter>, mut reach: SeatReach) -> Result<SeatReach, StoreError> {
        let Some(harness) = row.harness.as_deref().filter(|h| pill_proto::api::is_multi_source_harness(h)) else { return Ok(reach) };
        if pill_proto::api::chosen_sources(harness, self.routing()?).is_none() {
            return Ok(reach);
        }
        let role = match (&row.role, row.chosen) {
            (Some(role), false) => self.role(role)?,
            _ => None,
        };
        let pin = pill_proto::api::pinned_source(row, role.as_ref(), row.model.as_deref());
        let routing = self.routing()?;
        let runs = |source: &str| row.model.as_deref().is_none_or(|model| pill_proto::api::source_runs_model(harness, source, model, routing, accounts, pill_router));
        match pin.filter(|source| runs(source)).and_then(|source| narrowed_to_source(&reach.eligible, harness, &source, routing)) {
            Some(narrowed) => reach.eligible = narrowed,
            None => reach.prefer = source_order(harness, routing),
        }
        Ok(reach)
    }
}

/// The gateway's accounts of `harness`'s several sources, in the order its
/// turns try them ([`pill_proto::api::MultiHarnessSources::source_keys`]):
/// pill-router's views, then each API provider; its own account is no
/// gateway account.
pub fn source_order(harness: &str, routing: &pill_proto::Routing) -> Vec<String> {
    let Some(sources) = pill_proto::api::chosen_sources(harness, routing) else { return Vec::new() };
    let mut out = Vec::new();
    for key in sources.source_keys() {
        if key == pill_proto::api::SOURCE_PILL_ROUTER {
            out.extend(pill_proto::api::PILL_ROUTER_GATEWAY_ACCOUNTS.iter().map(|name| (*name).to_owned()));
        } else if let Some(provider) = pill_proto::api::api_source_provider(&key) {
            out.push(provider.to_owned());
        }
    }
    out
}

/// `eligible` without `harness`'s sources other than `source`
/// ([`pill_proto::api::chosen_sources`]): its other API providers, and
/// pill-router's views where `source` is not pill-router. None where the
/// harness has no several sources, or `source` is none of them.
pub fn narrowed_to_source(eligible: &[String], harness: &str, source: &str, routing: &pill_proto::Routing) -> Option<Vec<String>> {
    let sources = pill_proto::api::chosen_sources(harness, routing)?;
    if !sources.source_keys().iter().any(|key| key == source) {
        return None;
    }
    let mut eligible = eligible.to_vec();
    let mut others: Vec<String> = sources.providers.iter().filter(|p| pill_proto::api::api_source_key(p) != source).cloned().collect();
    if sources.pill_router && source != pill_proto::api::SOURCE_PILL_ROUTER {
        others.extend(pill_proto::api::PILL_ROUTER_GATEWAY_ACCOUNTS.iter().map(|name| (*name).to_owned()));
    }
    eligible.retain(|name| !others.contains(name));
    Some(eligible)
}

/// What a batch of events moved for threads beside those it names: whose
/// seats are read again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Moved {
    Nothing,
    /// These projects were paused, stopped, resumed, started or archived:
    /// whether each of their own threads is held ([`Holds`]) may differ. A
    /// project's state is no part of any thread's reach, so no thread
    /// outside them is seated otherwise for it.
    Projects(Vec<ProjectId>),
    /// What reaches threads, or what holds every one of them.
    Everyone,
}

impl Moved {
    /// What events moved. An account added or removed, a reach set, a
    /// project moved between compartments, a compartment sealed or opened,
    /// a thread moved (the threads under it move with it), or the
    /// workspace's pill-router connected, switched on or off, or
    /// disconnected may reach any thread; so may an API provider changed
    /// (`AccountUpdated` with its `api`). The hub paused, turned off or on
    /// holds every thread or frees it ([`Holds`]). What an account learned,
    /// read or spent moves nothing.
    pub fn of(events: &[Event]) -> Moved {
        let mut projects = Vec::new();
        for event in events {
            match Moved::by(event) {
                Moved::Nothing => {}
                Moved::Projects(of) => projects.extend(of),
                Moved::Everyone => return Moved::Everyone,
            }
        }
        Moved::Nothing.with(Moved::Projects(projects))
    }

    fn by(event: &Event) -> Moved {
        let everyone = match event.kind {
            // One whose row's id cannot be read seats every thread, rather
            // than leave its own unseated.
            EventKind::ProjectPaused | EventKind::ProjectResumed | EventKind::ProjectStopped | EventKind::ProjectStarted | EventKind::ProjectArchived => {
                return ProjectId::parse(&event.row.id).map_or(Moved::Everyone, |project| Moved::Projects(vec![project]));
            }
            EventKind::AccountAdded
            | EventKind::AccountRemoved
            | EventKind::ReachSet
            | EventKind::ProjectCompartmentSet
            | EventKind::CompartmentUpdated
            | EventKind::ThreadMoved
            | EventKind::HubStateSet
            | EventKind::PillRouterSet => true,
            // An API provider changed (its address, wire or harnesses): a
            // Codex Security thread's seat is judged by them
            // ([`crate::codex_security::eligible_for`]).
            EventKind::AccountUpdated => event.detail.get("api").is_some(),
            EventKind::RoleUpdated => event.detail.get("source").is_some(),
            // A harness's auth or sources changed: a thread of a
            // multi-source harness is seated on its sources again (a choice
            // of models alone moves no seat).
            EventKind::WorkspaceRoutingSet => event.detail.get("models_only") != Some(&serde_json::Value::Bool(true)),
            _ => false,
        };
        if everyone { Moved::Everyone } else { Moved::Nothing }
    }

    /// Both, each project once.
    pub fn with(self, other: Moved) -> Moved {
        match (self, other) {
            (Moved::Everyone, _) | (_, Moved::Everyone) => Moved::Everyone,
            (Moved::Nothing, Moved::Nothing) => Moved::Nothing,
            (one, two) => {
                let mut all: Vec<ProjectId> = Vec::new();
                for project in [one, two].into_iter().flat_map(|moved| if let Moved::Projects(of) = moved { of } else { Vec::new() }) {
                    if !all.contains(&project) {
                        all.push(project);
                    }
                }
                if all.is_empty() { Moved::Nothing } else { Moved::Projects(all) }
            }
        }
    }
}

/// Whether events change the seat of some thread other than by its own row
/// ([`Moved`]).
pub fn moved(events: &[Event]) -> bool {
    Moved::of(events) != Moved::Nothing
}

/// Whether a batch of events seats any thread again ([`reseat`]): what
/// reaches others moved ([`moved`]), or the batch changed a thread's row
/// or an ask's (an ask may hold its thread, or free it). A batch of board
/// posts, items, wiki pages and the like seats nothing, so the record is
/// not read for it at all.
pub fn needs_reseat(events: &[Event]) -> bool {
    moved(events) || events.iter().any(|event| matches!(event.row.kind, RowKind::Thread | RowKind::Ask))
}

/// Every thread not archived with its reach, the accounts read once. An
/// archived thread has no seat: its token is nobody's.
pub fn seats(store: &SqliteStore) -> Result<Vec<(Thread, SeatReach)>, StoreError> {
    seats_moved(store, &Moved::Everyone)
}

/// The seats of the threads `moved` may have moved, as [`seats`] reads
/// them: a project's own threads alone, by their index, where only
/// projects' states did, never every thread of the workspace.
pub fn seats_moved(store: &SqliteStore, moved: &Moved) -> Result<Vec<(Thread, SeatReach)>, StoreError> {
    let threads: Vec<Thread> = match moved {
        Moved::Nothing => return Ok(Vec::new()),
        Moved::Projects(projects) => {
            let mut threads = Vec::new();
            for project in projects {
                threads.extend(store.open_threads_of(project)?);
            }
            threads
        }
        Moved::Everyone => store.all::<Thread>()?.into_iter().filter(|t| t.state != ThreadState::Archived).collect(),
    };
    // A project with no thread open: nothing more is read.
    if threads.is_empty() {
        return Ok(Vec::new());
    }
    let accounts = store.all::<Account>()?;
    let pill_router = pill_router_of(store)?;
    let holds = Holds::read(store)?;
    // The routing and each role's chosen source, read once for all.
    let mut pins = Pins::new(store);
    let mut out = Vec::with_capacity(threads.len());
    for row in threads {
        let held = holds.held(store, &row)?;
        let reach = of(&reaching(store, &row)?, row.harness.as_deref(), &accounts, pill_router.as_ref());
        let reach = pins.apply(&row, &accounts, pill_router.as_ref(), SeatReach { held, ..reach })?;
        out.push((row, reach));
    }
    Ok(out)
}

/// The threads whose rows a batch of events changed, each once, in order.
fn named(events: &[Event]) -> Vec<ThreadId> {
    let mut threads: Vec<ThreadId> = Vec::new();
    for event in events {
        if event.row.kind == RowKind::Thread {
            if let Ok(thread) = ThreadId::parse(&event.row.id) {
                if !threads.contains(&thread) {
                    threads.push(thread);
                }
            }
        }
    }
    threads
}

/// The threads of the asks a batch of events changed: a blocking ask
/// holds its thread from new work while it is open ([`Holds`]).
fn asked(store: &SqliteStore, events: &[Event]) -> Result<Vec<ThreadId>, StoreError> {
    let mut threads: Vec<ThreadId> = Vec::new();
    for event in events.iter().filter(|event| event.row.kind == RowKind::Ask) {
        if let Some(thread) = store.find::<Ask>(&event.row.id)?.and_then(|ask| ask.thread) {
            if !threads.contains(&thread) {
                threads.push(thread);
            }
        }
    }
    Ok(threads)
}

/// What a batch of events seats again.
#[derive(Debug, Default)]
pub struct Reseat {
    /// Every live thread whose seat the batch may have moved though it did
    /// not name it ([`Moved`]).
    pub every: Vec<(Thread, SeatReach)>,
    /// Each thread whose row, or an ask of whose, the batch changed and
    /// `every` left out: all of them when nothing moved, those outside the
    /// projects that did where only projects' states moved, and always
    /// those archived in the batch.
    pub each: Vec<(Thread, SeatReach)>,
}

/// Reads what a batch of events seats again. A thread archived in a batch
/// that also moved what reaches others has no seat in the full reseat, so
/// it is seated on its own, and its token ends.
pub fn reseat(store: &SqliteStore, events: &[Event]) -> Result<Reseat, StoreError> {
    reseat_with(store, events, &Moved::of(events))
}

/// [`reseat`] of only the threads whose rows (or asks) the batch changed,
/// read by their keys, never every thread: what the runner seats on its
/// loop, the whole seating of a batch that [`moved`] being done beside it
/// ([`seat_unless_newer`]).
pub fn reseat_named(store: &SqliteStore, events: &[Event]) -> Result<Reseat, StoreError> {
    reseat_with(store, events, &Moved::Nothing)
}

fn reseat_with(store: &SqliteStore, events: &[Event], moved: &Moved) -> Result<Reseat, StoreError> {
    let every = seats_moved(store, moved)?;
    let mut each = Vec::new();
    let mut threads = named(events);
    // An ask raised, answered or withdrawn may block its thread or free it.
    for thread in asked(store, events)? {
        if !threads.contains(&thread) {
            threads.push(thread);
        }
    }
    // The accounts and the pill-router, read once for every thread the
    // batch seats, and not at all when it seats none. What holds each is
    // read by its own keys ([`Holds::held_thread`]): a batch that moved
    // nothing is read on the fast readers, kept for keyed look-ups, never
    // a scan of every open ask (B50 R6).
    let mut shared: Option<(Vec<Account>, Option<PillRouter>)> = None;
    let mut pins = Pins::new(store);
    for thread in threads {
        if every.iter().any(|(row, _)| row.id == thread) {
            continue;
        }
        if let Some(row) = store.find::<Thread>(thread.as_str())? {
            if shared.is_none() {
                shared = Some((store.all::<Account>()?, pill_router_of(store)?));
            }
            let Some((accounts, pill_router)) = &shared else { continue };
            let reach = seat_reach_pinned(store, &row, accounts, pill_router.as_ref(), &mut pins)?;
            each.push((row, reach));
        }
    }
    Ok(Reseat { every, each })
}

/// Each thread's seat (of [`seats_moved`], read after `generation` was taken,
/// [`Tokens::seat_generation`]) kept where no newer one was since; what the
/// gateway is told, as [`seat`] says it.
pub fn seat_unless_newer(tokens: &Tokens, every: Vec<(Thread, SeatReach)>, generation: u64) -> Vec<Thread> {
    every.into_iter().filter_map(|(row, reach)| tokens.seat_unless_newer(&row, reach, generation).filter(|told| *told).map(|_| row)).collect()
}

/// Seats what a batch seats again, and says which threads the gateway is
/// told of, with whether a model request is answered differently: of the
/// full reseat only those whose seat changed, and each thread of the batch
/// always.
pub fn seat(tokens: &Tokens, reseat: Reseat) -> Vec<(Thread, bool)> {
    let mut tell = Vec::new();
    for (row, reach) in reseat.every {
        if tokens.seat(&row, reach) {
            tell.push((row, true));
        }
    }
    for (row, reach) in reseat.each {
        let asks = tokens.seat(&row, reach);
        tell.push((row, asks));
    }
    tell
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::keys::Keys;
    use pill_gateway::hub::Whose;
    use pill_proto::{Actor, Cause, IdGen, Millis, NamedBy, Revision, RowRef, ThreadOrigin};
    use std::sync::Arc;

    fn event(kind: EventKind, row: RowKind) -> Event {
        Event {
            seq: 1,
            rev: Revision(1),
            at: Millis::default(),
            actor: Actor::Hub,
            cause: Cause::Tick,
            kind,
            row: RowRef::new(row, "a row"),
            detail: serde_json::Value::Null,
        }
    }

    #[test]
    fn only_a_change_of_reach_seats_every_thread_again() {
        // What an account read, learned or spent, or a switch or an order of
        // it, never changes who it reaches: no thread is seated again.
        for kind in [EventKind::AccountRead, EventKind::AccountStateSet, EventKind::AccountUpdated, EventKind::AccountResetSpent] {
            assert!(!moved(&[event(kind, RowKind::Account)]), "{kind:?}");
        }
        assert!(!moved(&[event(EventKind::CompartmentCreated, RowKind::Compartment), event(EventKind::CompartmentRemoved, RowKind::Compartment)]));
        // Who it reaches, or where a thread is, does.
        for (kind, row) in [
            (EventKind::AccountAdded, RowKind::Account),
            (EventKind::AccountRemoved, RowKind::Account),
            (EventKind::ReachSet, RowKind::Place),
            (EventKind::ProjectCompartmentSet, RowKind::Project),
            (EventKind::CompartmentUpdated, RowKind::Compartment),
            (EventKind::ThreadMoved, RowKind::Thread),
            (EventKind::PillRouterSet, RowKind::Workspace),
        ] {
            assert!(moved(&[event(EventKind::AccountRead, RowKind::Account), event(kind, row)]), "{kind:?}");
        }
        // An API provider changed (`api_provider.update`): a Codex Security
        // seat is judged by its address and wire.
        let mut provider = event(EventKind::AccountUpdated, RowKind::Account);
        provider.detail = serde_json::json!({ "api": { "wire": "openai_compatible" } });
        assert!(moved(&[provider]));
        let mut tested = event(EventKind::AccountUpdated, RowKind::Account);
        tested.detail = serde_json::json!({ "tested": null });
        assert!(!moved(&[tested]), "a test of its key moves nothing");
    }
    /// A thread's row in `state`, with nothing else set.
    pub(crate) fn row(id: &ThreadId, state: ThreadState) -> Thread {
        Thread {
            target: None,
            source: None,
            id: id.clone(),
            project: None,
            handle: String::new(),
            hue: 0,
            title: "t".into(),
            named_by: NamedBy::Hive,
            title_by_hub: false,
            ask: None,
            role: None,
            model: None,
            harness: None,
            chosen: false,
            follows_assistant: None,
            handoff: None,
            effort: None,
            place: None,
            node: None,
            state,
            account: None,
            origin: ThreadOrigin::Import { from: "a test".into() },
            parent: None,
            outcomes: Vec::new(),
            queued: Vec::new(),
            sent_with: Default::default(),
            context: None,
            pinned: false,
            rank: None,
            bumped_rev: None,
            snoozed_until: None,
            last_seq: 0,
            last_line: String::new(),
            last_at: None,
            holds_work: false,
            holds_work_drains: false,
            rotation: Default::default(),
            settle_after_at: None,
            no_auto_settle: false,
            prompt_cache_ttl: None,
            pinned_place: None,
            paths: Vec::new(),
            turn: None,
            turn_by: None,
            joined_at: None,
            last_member_at: None,
            granted_models: Vec::new(),
            cut_for: None,
            last_turn: None,
            wait_cancelled_at: None,
            quiet: None,
            peer_questions: Vec::new(),
            running_since: None,
            turn_message: None,
            turn_unsaid: false,
            versions: Vec::new(),
            folder: None,
            shares_folder: false,
            waiting_on: None,
            node_paths: Vec::new(),
            granted_paths: Vec::new(),
            waits_on_helpers: Vec::new(),
            helper_wait_mode: pill_proto::HelperWaitMode::Each,
            helper_wait_indefinite: false,
            helper_wait_armed: false,
            forked_from_seq: None,
            helper_answers_pending: Vec::new(),
            helper_answers_pending_directed: Vec::new(),
            helper_wake_on_blocked: false,
            helper_wait_until: None,
            settlement: None,
            helper_turns_told: Vec::new(),
            helper_blocks_told: Vec::new(),
            project_setup: false,
            helper_of_turn: None,
            sandbox_status: None,
            lease_wait: None,
            turn_in_sandbox: false,
            placed_by: None,
            sandbox_provider: None,
            sandbox_image: None,
            turn_sandbox_provider: None,
            turn_sandbox_workspace: None,
            turn_in_vm: false,
            turn_off_machines: None,
            turn_placed_in_vm: None,
            turn_vm_host: None,
            turn_vm_marked: false,
            turn_node: None,
            turn_tried: Vec::new(),
            turn_isolated: false,
            session_isolated: false,
            turn_routine: None,
            turn_routine_run: None,
            routine_runs: Default::default(),
            from_routine_turn: None,
            routine_hold: None,
            granted_threads: Vec::new(),
            let_go_turn: None,
            local_key: false,
            reply_on: None,
            turn_reply_on: None,
            peer_turn: false,
            heard: Vec::new(),
            sent: Vec::new(),
            reply_sent: None,
            wrote_to: Vec::new(),
            integration_choices: Vec::new(),
            suggestions_dismissed: Vec::new(),
            vm_network: None,
            rev: Revision::ZERO,
            created_rev: Revision::ZERO,
            assistant: None,
            runs_at: None,
            directed_by: None,
            speed: None,
        }
    }

    /// pill-router's views reach work while it is connected and on, and
    /// never work in a sealed compartment; a model it syncs moves no seat.
    #[test]
    fn pill_router_reaches_open_work_alone() {
        use pill_proto::{ReachCtx, Reaching};
        let open = Reaching::work(ReachCtx::default());
        let sealed = Reaching::work(ReachCtx { compartment: Some(pill_proto::CompartmentId::parse("cmp_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap()), sealed: true, ..ReachCtx::default() });
        assert!(sealed.sealed() && !open.sealed());
        let mut pr = PillRouter { url: "http://127.0.0.1:8317".into(), enabled: true, has_key: false, status: None, models: Default::default() };
        let all: Vec<String> = pill_proto::api::PILL_ROUTER_GATEWAY_ACCOUNTS.iter().map(|n| (*n).to_owned()).collect();
        assert_eq!(pill_router_reaches(std::slice::from_ref(&open), Some(&pr)), all);
        assert!(pill_router_reaches(&[open.clone(), sealed.clone()], Some(&pr)).is_empty());
        assert!(pill_router_reaches(std::slice::from_ref(&sealed), Some(&pr)).is_empty());
        let mut sorted = all.clone();
        sorted.sort();
        assert_eq!(of(&open, None, &[], Some(&pr)).eligible, sorted, "seated sorted");
        assert!(of(&sealed, None, &[], Some(&pr)).eligible.is_empty());
        // Codex Security's seat: pill-router's Responses API view alone,
        // and never an Antigravity, Google or Gemini account.
        let account = |name: &str, provider: &str, kind: &str| -> Account {
            serde_json::from_value(serde_json::json!({ "name": name, "provider": provider, "kind": kind, "format": "openai", "address": "https://x", "credential": "", "state": "ok", "rev": 1, "created_rev": 1 })).unwrap()
        };
        let accounts = vec![account("ChatGPT", "codex", "sign_in"), account("Antigravity", "google-antigravity", "sign_in"), account("Google", "google", "key")];
        assert_eq!(of(&open, Some("codex-security"), &accounts, Some(&pr)).eligible, ["ChatGPT", pill_proto::api::PILL_ROUTER_GATEWAY_OPENAI_RESPONSES]);
        assert_eq!(of(&open, Some("codex"), &accounts, Some(&pr)).eligible.len(), 3 + all.len(), "Codex is not narrowed");
        pr.enabled = false;
        assert!(pill_router_reaches(std::slice::from_ref(&open), Some(&pr)).is_empty());
        assert!(pill_router_reaches(&[open], None).is_empty());
        for kind in [EventKind::PillRouterSynced, EventKind::PillRouterModelSet, EventKind::PillRouterSyncWanted] {
            assert!(!moved(&[event(kind, RowKind::Workspace)]), "{kind:?}");
        }
    }

    /// A batch seats a thread again only when it moved what reaches others,
    /// or changed a thread's row or an ask's: board posts, items and wiki
    /// pages alone read nothing ([`needs_reseat`]).
    #[test]
    fn only_threads_asks_or_a_change_of_reach_need_a_reseat() {
        let nothing = [
            event(EventKind::BoardPosted, RowKind::BoardPost),
            event(EventKind::ItemFiled, RowKind::Item),
            event(EventKind::ItemClaimed, RowKind::Item),
            event(EventKind::WikiWritten, RowKind::WikiPage),
            event(EventKind::AccountRead, RowKind::Account),
        ];
        for one in &nothing {
            assert!(!needs_reseat(std::slice::from_ref(one)), "{:?}", one.kind);
        }
        assert!(!needs_reseat(&nothing), "a batch of them");
        assert!(!needs_reseat(&[]));
        // A thread's row or an ask's: its own threads alone, by key.
        for one in [event(EventKind::ThreadRenamed, RowKind::Thread), event(EventKind::ThreadArchived, RowKind::Thread), event(EventKind::AskRaised, RowKind::Ask), event(EventKind::AskAnswered, RowKind::Ask)] {
            assert!(needs_reseat(&[nothing[0].clone(), one.clone()]), "{:?}", one.kind);
            assert!(!moved(std::slice::from_ref(&one)), "{:?} moves nothing: read by key", one.kind);
        }
        // What reaches others: every live thread, though no thread's row
        // changed.
        for (kind, row) in [(EventKind::AccountAdded, RowKind::Account), (EventKind::ReachSet, RowKind::Place), (EventKind::ProjectPaused, RowKind::Project), (EventKind::PillRouterSet, RowKind::Workspace)] {
            let batch = [nothing[1].clone(), event(kind, row)];
            assert!(moved(&batch) && needs_reseat(&batch), "{kind:?}");
        }
    }

    /// A batch that changed one thread's row seats that thread alone, read
    /// by its key ([`reseat`] where nothing moved): no other thread is read.
    #[test]
    fn a_batch_of_one_threads_row_reseats_it_alone() {
        let mut w = HoldWorld::new();
        let (mine, other) = (w.thread(None, Vec::new()), w.thread(None, Vec::new()));
        let batch = [on(EventKind::ThreadRenamed, &mine), event(EventKind::BoardPosted, RowKind::BoardPost)];
        assert!(needs_reseat(&batch) && !moved(&batch));
        let reseat = reseat(&w.store, &batch).unwrap();
        assert!(reseat.every.is_empty(), "no full reseat");
        assert_eq!(reseat.each.iter().map(|(row, _)| row.id.clone()).collect::<Vec<_>>(), vec![mine.clone()]);
        assert!(!reseat.each.iter().any(|(row, _)| row.id == other));
    }

    fn on(kind: EventKind, thread: &ThreadId) -> Event {
        Event { row: RowRef::new(RowKind::Thread, thread.as_str()), ..event(kind, RowKind::Thread) }
    }

    #[test]
    fn a_thread_archived_beside_a_change_of_reach_is_ended() {
        let dir = std::env::temp_dir().join(format!("pill-hub-reseat-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let keys = Arc::new(Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap());
        let tokens = Tokens::load(keys).unwrap();
        let mut ids = IdGen::new();
        let (archived, live): (ThreadId, ThreadId) = (ids.id(1), ids.id(1));
        let token = tokens.for_thread(&archived, Millis::default()).unwrap();
        for thread in [&archived, &live] {
            tokens.seat(&row(thread, ThreadState::Asleep), SeatReach::default());
        }
        assert!(matches!(tokens.whose_now(&token), Whose::Thread(_)));

        // One batch archives a thread and sets a reach: the full reseat
        // leaves the archived thread out, and it is seated on its own.
        let batch = [on(EventKind::ThreadArchived, &archived), event(EventKind::ReachSet, RowKind::Place), on(EventKind::ThreadRenamed, &live)];
        assert!(moved(&batch));
        assert_eq!(named(&batch), vec![archived.clone(), live.clone()]);
        let reseat = Reseat {
            every: vec![(row(&live, ThreadState::Asleep), SeatReach { eligible: vec!["personal".into()], ..SeatReach::default() })],
            each: vec![(row(&archived, ThreadState::Archived), SeatReach::default())],
        };
        let told = seat(&tokens, reseat);
        assert!(matches!(tokens.whose_now(&token), Whose::Ended(t) if t == archived));
        let told: Vec<(ThreadId, bool)> = told.into_iter().map(|(row, asks)| (row.id, asks)).collect();
        assert_eq!(told, vec![(live.clone(), true), (archived.clone(), true)]);

        // Seated again as it is, the live thread is not told of twice.
        let again = seat(&tokens, Reseat { every: vec![(row(&live, ThreadState::Asleep), SeatReach { eligible: vec!["personal".into()], ..SeatReach::default() })], each: Vec::new() });
        assert!(again.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A record written through its own commands, to read holds from.
    struct HoldWorld {
        store: SqliteStore,
        me: Actor,
        now: Millis,
        n: u32,
    }

    impl HoldWorld {
        fn new() -> HoldWorld {
            let mut store = SqliteStore::in_memory().unwrap();
            let now: Millis = 1_800_000_000_000;
            let member = store.init("A workspace", "The owner", now).unwrap();
            HoldWorld { store, me: Actor::Member { member }, now, n: 0 }
        }

        fn send(&mut self, by: Actor, command: pill_proto::Command) -> pill_proto::Output {
            use pill_record::RecordStore;
            self.n += 1;
            let name = command.name();
            match self.store.apply(&pill_proto::Envelope::new(format!("h{}", self.n), by, command), self.now) {
                Ok(applied) => applied.output,
                Err(rejected) => panic!("`{name}` was refused: {rejected} ({rejected:?})"),
            }
        }

        fn by_member(&mut self, command: pill_proto::Command) -> pill_proto::Output {
            let me = self.me.clone();
            self.send(me, command)
        }

        /// The id of the row a command made.
        fn made(output: pill_proto::Output) -> String {
            use pill_proto::Output;
            match output {
                Output::Created { row } => row.id,
                Output::Audited { row: Some(row), .. } => row.id,
                Output::Raised { ask } => ask.id.as_str().to_owned(),
                Output::Filed { item, .. } => item.as_str().to_owned(),
                other => panic!("the command made no row: {other:?}"),
            }
        }

        fn project(&mut self) -> ProjectId {
            use pill_proto::command::ProjectCreate;
            let made = self.by_member(pill_proto::Command::ProjectCreate(ProjectCreate { id: None, name: "Launch".into(), icon: None, description: None, metadata: None, setup_thread: None, rank: None, hive: None, workhorse: None }));
            HoldWorld::made(made).parse().unwrap()
        }

        fn outcome(&mut self, project: &ProjectId) -> pill_proto::OutcomeId {
            let command = pill_proto::Command::OutcomeCreate(serde_json::from_value(serde_json::json!({ "project": project, "title": "Ship it" })).unwrap());
            HoldWorld::made(self.by_member(command)).parse().unwrap()
        }

        /// A thread outside projects the member starts, or one its
        /// project's Hive starts in the workhorse role, working on
        /// `outcomes`.
        fn thread(&mut self, project: Option<&ProjectId>, outcomes: Vec<pill_proto::OutcomeId>) -> ThreadId {
            use pill_proto::command::{DiscussionCreate, ThreadCreate};
            use pill_proto::{ProjectRole, Role, Scope};
            let mut create = ThreadCreate {
                id: None,
                project: None,
                title: "A thread".into(),
                ask: None,
                role: None,
                model: None,
                harness: None,
                place: None,
                origin: None,
                parent: None,
                outcomes,
                short_desc: None,
                focus_paths: Vec::new(),
                target: None,
                anywhere: false,
                paths: Vec::new(),
                folder: None,
                effort: None,
                claim_item: None,
                worktree: None,
                claim_lease_ms: None,
                expected_holder_role: None,
                sandbox_image: None,
                first_message: None,
                speed: None,
                source: None,
                handoff: None,
                handoff_post: None,
            };
            let Some(project) = project else {
                return HoldWorld::made(self.by_member(pill_proto::Command::ThreadCreate(create))).parse().unwrap();
            };
            let workhorse = self.store.all::<Role>().unwrap().into_iter().find(|r| r.project_role == Some(ProjectRole::Workhorse) && matches!(&r.scope, Scope::Project { project: of } if of == project)).unwrap().id;
            let talk = DiscussionCreate { project: project.clone(), title: "Hive".into(), first_message: "Plan it".into(), mentions: vec![], from_thread: None };
            let hive: ThreadId = HoldWorld::made(self.by_member(pill_proto::Command::DiscussionCreate(talk))).parse().unwrap();
            create.project = Some(project.clone());
            create.role = Some(workhorse);
            HoldWorld::made(self.send(Actor::Thread { thread: hive }, pill_proto::Command::ThreadCreate(create))).parse().unwrap()
        }

        /// An open ask the member raises for `thread` (none: for no thread).
        fn ask(&mut self, thread: Option<&ThreadId>, blocking: bool, title: &str) -> pill_proto::AskId {
            let mut ask = serde_json::json!({
                "title": title,
                "context": "The release notes are written; publishing them puts them on the site.",
                "blocking": blocking,
                "parts": [{ "kind": "approve", "action": "Publish the notes", "does": "Puts them live.", "where": "The site", "undo": "Take them down." }],
            });
            if let Some(thread) = thread {
                ask["thread"] = serde_json::json!(thread);
            }
            let made = self.by_member(pill_proto::Command::AskRaise(serde_json::from_value(ask).unwrap()));
            HoldWorld::made(made).parse().unwrap()
        }

        fn pause(&mut self, project: &ProjectId, keep: pill_proto::Keep) {
            use pill_proto::command::ProjectPause;
            self.by_member(pill_proto::Command::ProjectPause(ProjectPause { project: project.clone(), reason: "A break".into(), keep }));
            assert_eq!(self.store.find::<Project>(project.as_str()).unwrap().unwrap().state, ProjectState::Paused);
        }

        fn stop(&mut self, project: &ProjectId, keep: pill_proto::Keep) {
            use pill_proto::command::ProjectPause;
            self.by_member(pill_proto::Command::ProjectStop(ProjectPause { project: project.clone(), reason: "Done for now".into(), keep }));
            assert_eq!(self.store.find::<Project>(project.as_str()).unwrap().unwrap().state, ProjectState::Stopped);
        }

        fn row(&self, thread: &ThreadId) -> Thread {
            self.store.find::<Thread>(thread.as_str()).unwrap().unwrap()
        }

        /// Whether `thread` is held, read one thread at a time
        /// ([`Holds::held_thread`]) and from every open ask at once
        /// ([`Holds::read`]): the two always agree.
        fn held(&self, thread: &ThreadId) -> bool {
            let row = self.row(thread);
            let one = Holds::held_thread(&self.store, &row).unwrap();
            let all = Holds::read(&self.store).unwrap().held(&self.store, &row).unwrap();
            assert_eq!(one, all, "held_thread and Holds::read disagree on {thread}");
            one
        }
    }

    /// B50 R6: a batch naming many threads, and a full reseat of every
    /// live thread (what holds them read once: every open ask, the hub's
    /// state, each project once), seat each just as a thread read on its
    /// own is seated: a blocking ask's thread, a paused project's threads,
    /// ones kept through the pause (by their outcome, by an item claimed)
    /// and one outside projects alike.
    #[test]
    fn a_batch_of_many_threads_is_seated_as_each_is_alone() {
        use pill_proto::command::ItemClaim;
        let mut w = HoldWorld::new();
        let home = w.thread(None, Vec::new());
        let asking = w.thread(None, Vec::new());
        w.ask(Some(&asking), true, "Publish the site?");
        let project = w.project();
        let kept_outcome = w.outcome(&project);
        let kept_item_outcome = w.outcome(&project);
        let first = w.thread(Some(&project), Vec::new());
        let second = w.thread(Some(&project), Vec::new());
        let on_outcome = w.thread(Some(&project), vec![kept_outcome.clone()]);
        let claimer = w.thread(Some(&project), Vec::new());
        let filed = pill_proto::Command::ItemFile(serde_json::from_value(serde_json::json!({ "outcome": kept_item_outcome, "title": "Write the post" })).unwrap());
        let item: pill_proto::ItemId = HoldWorld::made(w.by_member(filed)).parse().unwrap();
        w.send(Actor::Thread { thread: claimer.clone() }, pill_proto::Command::ItemClaim(ItemClaim { item: item.clone(), thread: None, lease: 3_600_000 }));
        w.pause(&project, pill_proto::Keep { outcomes: vec![kept_outcome], items: vec![item], routines: Vec::new() });
        let threads = [&home, &asking, &first, &second, &on_outcome, &claimer];
        let events: Vec<Event> = threads
            .iter()
            .map(|thread| {
                let mut e = event(EventKind::ThreadRenamed, RowKind::Thread);
                e.row = RowRef::new(RowKind::Thread, thread.as_str());
                e
            })
            .collect();
        let batch = reseat(&w.store, &events).unwrap();
        assert!(batch.every.is_empty(), "nothing moved what reaches others");
        assert_eq!(batch.each.len(), threads.len());
        for (row, reach) in &batch.each {
            assert_eq!(reach, &seat_reach(&w.store, row).unwrap(), "{} seated as alone", row.id);
        }
        let held: Vec<bool> = batch.each.iter().map(|(_, reach)| reach.held).collect();
        assert_eq!(held, [false, true, true, true, false, false], "the ask's thread and the paused project's are held, its kept ones not");

        // One thread alone: the same.
        let one = reseat(&w.store, &events[..1]).unwrap();
        assert_eq!(one.each.len(), 1);
        assert_eq!(one.each[0].1, seat_reach(&w.store, &one.each[0].0).unwrap());

        // The full reseat, its project read once for all of them: the same.
        let every = seats(&w.store).unwrap();
        for (row, reach) in &every {
            assert_eq!(reach, &seat_reach(&w.store, row).unwrap(), "{} seated in the full reseat as alone", row.id);
        }
        for (thread, kept) in [(&on_outcome, true), (&claimer, true), (&first, false)] {
            let (_, reach) = every.iter().find(|(row, _)| &row.id == thread).unwrap();
            assert_eq!(reach.held, !kept, "{thread}: kept through the pause in the full reseat");
        }
    }

    /// What a project's state moved is its own threads' seats alone: two
    /// projects paused, resumed, stopped and archived, each time only
    /// theirs are read, and every other thread's seat stands as a full
    /// reseat would leave it.
    #[test]
    fn a_projects_state_seats_its_own_threads_alone() {
        let mut w = HoldWorld::new();
        let (one, two) = (w.project(), w.project());
        let kept = w.outcome(&one);
        w.thread(None, Vec::new());
        w.thread(Some(&one), Vec::new());
        w.thread(Some(&one), vec![kept.clone()]);
        w.thread(Some(&two), Vec::new());
        let archived = w.thread(Some(&one), Vec::new());
        w.by_member(pill_proto::Command::ThreadArchive(serde_json::from_value(serde_json::json!({ "thread": archived })).unwrap()));
        let all = |w: &HoldWorld| -> HashMap<ThreadId, SeatReach> { seats(&w.store).unwrap().into_iter().map(|(row, reach)| (row.id, reach)).collect() };
        let mut known = all(&w);
        for (kind, project, command) in [
            (EventKind::ProjectPaused, &one, serde_json::json!({ "name": "project.pause", "args": { "project": one, "reason": "A break", "keep": { "outcomes": [kept] } } })),
            (EventKind::ProjectResumed, &one, serde_json::json!({ "name": "project.resume", "args": { "project": one } })),
            (EventKind::ProjectStopped, &two, serde_json::json!({ "name": "project.stop", "args": { "project": two, "reason": "Done for now" } })),
            (EventKind::ProjectStarted, &two, serde_json::json!({ "name": "project.start", "args": { "project": two } })),
            (EventKind::ProjectPaused, &two, serde_json::json!({ "name": "project.pause", "args": { "project": two, "reason": "A break" } })),
        ] {
            w.by_member(serde_json::from_value(command).unwrap());
            let batch = [Event { row: RowRef::new(RowKind::Project, project.as_str()), ..event(kind, RowKind::Project) }];
            assert_eq!(Moved::of(&batch), Moved::Projects(vec![project.clone()]), "{kind:?}");
            let read = reseat(&w.store, &batch).unwrap();
            assert!(read.each.is_empty() && !read.every.is_empty(), "{kind:?}");
            for (row, reach) in read.every {
                assert_eq!(row.project.as_ref(), Some(project), "{kind:?}: another project's thread was read");
                assert_ne!(row.id, archived, "{kind:?}: an archived thread has no seat");
                known.insert(row.id, reach);
            }
            assert_eq!(known, all(&w), "{kind:?}: seated as a full reseat would");
        }
    }

    /// Batches taken up together seat all they moved: each project once,
    /// and every thread once any of them moved what reaches others.
    #[test]
    fn what_several_batches_moved_is_seated_together() {
        let of = |id: &str| ProjectId::parse(id).unwrap();
        let (one, two) = (of("prj_01ARZ3NDEKTSV4RRFFQ69G5FAV"), of("prj_01ARZ3NDEKTSV4RRFFQ69G5FAW"));
        let paused = |project: &ProjectId| Event { row: RowRef::new(RowKind::Project, project.as_str()), ..event(EventKind::ProjectPaused, RowKind::Project) };
        assert_eq!(Moved::of(&[paused(&one), paused(&two), paused(&one)]), Moved::Projects(vec![one.clone(), two.clone()]));
        assert_eq!(Moved::Projects(vec![one.clone()]).with(Moved::Projects(vec![two.clone(), one.clone()])), Moved::Projects(vec![one.clone(), two.clone()]));
        assert_eq!(Moved::Nothing.with(Moved::Projects(vec![one.clone()])), Moved::Projects(vec![one.clone()]));
        assert_eq!(Moved::Projects(vec![one.clone()]).with(Moved::Nothing), Moved::Projects(vec![one.clone()]));
        assert_eq!(Moved::Projects(vec![one.clone()]).with(Moved::Everyone), Moved::Everyone);
        assert_eq!(Moved::of(&[paused(&one), event(EventKind::ReachSet, RowKind::Place)]), Moved::Everyone);
        assert_eq!(Moved::of(&[event(EventKind::HubStateSet, RowKind::Workspace)]), Moved::Everyone);
        assert_eq!(Moved::of(&[event(EventKind::ProjectPaused, RowKind::Project)]), Moved::Everyone, "a row's id that cannot be read");
        assert_eq!(Moved::of(&[event(EventKind::ProjectRenamed, RowKind::Project)]), Moved::Nothing);
    }

    /// A thread outside projects, with the hub running and no ask of its
    /// own, is not held.
    #[test]
    fn a_thread_with_nothing_holding_it_is_not_held() {
        let mut w = HoldWorld::new();
        let home = w.thread(None, Vec::new());
        let project = w.project();
        let task = w.thread(Some(&project), Vec::new());
        assert!(!w.held(&home));
        assert!(!w.held(&task), "an active project holds none of its threads");
    }

    /// The hub paused or off holds every thread, whatever else is so; the
    /// hub running again frees them.
    #[test]
    fn the_hub_not_running_holds_every_thread() {
        use pill_proto::command::NoArgs;
        for state in [HubState::Paused, HubState::Off] {
            let mut w = HoldWorld::new();
            let home = w.thread(None, Vec::new());
            let project = w.project();
            let task = w.thread(Some(&project), Vec::new());
            let off = match state {
                HubState::Running => unreachable!("only a hub not running is read here"),
                HubState::Paused => pill_proto::Command::WorkspacePauseHub(NoArgs {}),
                HubState::Off => pill_proto::Command::WorkspaceTurnOffHub(NoArgs {}),
            };
            w.by_member(off);
            assert_eq!(w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().hub_state, state);
            assert!(w.held(&home), "{state:?}: a thread outside projects");
            assert!(w.held(&task), "{state:?}: a thread of an active project");
            if state == HubState::Paused {
                w.by_member(pill_proto::Command::WorkspaceResumeHub(NoArgs {}));
                assert!(!w.held(&home) && !w.held(&task), "resumed, the hub holds none");
            }
        }
    }

    /// A thread's own open blocking ask holds it; one not blocking never
    /// does, however many there are.
    #[test]
    fn only_a_threads_own_open_blocking_ask_holds_it() {
        let mut w = HoldWorld::new();
        let asking = w.thread(None, Vec::new());
        w.ask(Some(&asking), false, "Publish the notes?");
        assert!(!w.held(&asking), "one ask not blocking");
        w.ask(Some(&asking), false, "Publish the changelog?");
        assert_eq!(w.store.open_asks_of_thread(&asking).unwrap().len(), 2);
        assert!(!w.held(&asking), "several asks, none blocking");
        w.ask(Some(&asking), true, "Publish the site?");
        assert_eq!(w.store.open_asks_of_thread(&asking).unwrap().len(), 3);
        assert!(w.held(&asking), "a blocking ask among ones that do not block");

        let blocked = w.thread(None, Vec::new());
        w.ask(Some(&blocked), true, "Publish the notes?");
        assert!(w.held(&blocked), "a blocking ask alone");
    }

    /// A blocking ask of another thread, or of no thread, holds none but
    /// its own.
    #[test]
    fn a_blocking_ask_holds_its_own_thread_alone() {
        let mut w = HoldWorld::new();
        let free = w.thread(None, Vec::new());
        let other = w.thread(None, Vec::new());
        w.ask(Some(&other), true, "Publish the notes?");
        w.ask(None, true, "Publish the site?");
        assert!(w.store.open_asks().unwrap().iter().any(|ask| ask.blocking && ask.thread.is_none()), "a blocking ask of no thread");
        assert!(!w.held(&free));
        assert!(w.held(&other));
    }

    /// A blocking ask answered or withdrawn holds its thread no longer.
    #[test]
    fn a_blocking_ask_no_longer_open_holds_nothing() {
        use pill_proto::command::{AskAnswer, AskWithdraw};
        let mut w = HoldWorld::new();
        let answered = w.thread(None, Vec::new());
        let ask = w.ask(Some(&answered), true, "Publish the notes?");
        assert!(w.held(&answered));
        let part = w.store.find::<Ask>(ask.as_str()).unwrap().unwrap().parts[0].id.clone();
        w.by_member(pill_proto::Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.clone(), part, value: pill_proto::AnswerValue::No, note: String::new(), through: "the app".into(), expect_rev: None }));
        assert_eq!(w.store.find::<Ask>(ask.as_str()).unwrap().unwrap().state, pill_proto::AskState::Answered);
        assert!(!w.held(&answered), "answered");

        let withdrawn = w.thread(None, Vec::new());
        let ask = w.ask(Some(&withdrawn), true, "Publish the site?");
        assert!(w.held(&withdrawn));
        w.by_member(pill_proto::Command::AskWithdraw(AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Default::default(), ask: ask.clone(), note: "No longer needed.".into() }));
        assert_eq!(w.store.find::<Ask>(ask.as_str()).unwrap().unwrap().state, pill_proto::AskState::Withdrawn);
        assert!(!w.held(&withdrawn), "withdrawn");
    }

    /// A paused or stopped project holds its threads unless the pause
    /// keeps them, by an outcome they work on or an item they claimed; an
    /// archived one holds them all. A blocking ask holds a kept thread
    /// still.
    #[test]
    fn a_projects_state_holds_its_threads_unless_kept() {
        use pill_proto::command::{ItemClaim, OnProject};
        use pill_proto::Keep;
        for stopped in [false, true] {
            let mut w = HoldWorld::new();
            let project = w.project();
            let kept_outcome = w.outcome(&project);
            let kept_item_outcome = w.outcome(&project);
            let plain = w.thread(Some(&project), Vec::new());
            let on_outcome = w.thread(Some(&project), vec![kept_outcome.clone()]);
            let claimer = w.thread(Some(&project), Vec::new());
            let asking = w.thread(Some(&project), vec![kept_outcome.clone()]);
            let filed = pill_proto::Command::ItemFile(serde_json::from_value(serde_json::json!({ "outcome": kept_item_outcome, "title": "Write the post" })).unwrap());
            let item: pill_proto::ItemId = HoldWorld::made(w.by_member(filed)).parse().unwrap();
            w.send(Actor::Thread { thread: claimer.clone() }, pill_proto::Command::ItemClaim(ItemClaim { item: item.clone(), thread: None, lease: 3_600_000 }));
            w.ask(Some(&asking), true, "Publish the notes?");
            for thread in [&plain, &on_outcome, &claimer] {
                assert!(!w.held(thread), "active");
            }
            assert!(w.held(&asking), "active, with its own blocking ask");

            let keep = Keep { outcomes: vec![kept_outcome.clone()], items: vec![item.clone()], routines: Vec::new() };
            let how = if stopped { "stopped" } else { "paused" };
            if stopped {
                w.stop(&project, keep);
            } else {
                w.pause(&project, keep);
            }
            assert!(w.held(&plain), "{how}, not kept");
            assert!(!w.held(&on_outcome), "{how}, kept by its outcome");
            assert!(!w.held(&claimer), "{how}, kept by the item it claimed");
            assert!(w.held(&asking), "{how} and kept, with its own blocking ask");

            // A pause that keeps nothing holds every thread of it.
            let mut w = HoldWorld::new();
            let project = w.project();
            let outcome = w.outcome(&project);
            let task = w.thread(Some(&project), vec![outcome]);
            if stopped {
                w.stop(&project, Keep::default());
            } else {
                w.pause(&project, Keep::default());
            }
            assert!(w.held(&task), "{how}, keeping nothing");
        }

        let mut w = HoldWorld::new();
        let project = w.project();
        let task = w.thread(Some(&project), Vec::new());
        w.by_member(pill_proto::Command::ProjectArchive(OnProject { project: project.clone() }));
        assert_eq!(w.store.find::<Project>(project.as_str()).unwrap().unwrap().state, ProjectState::Archived);
        assert!(w.held(&task), "archived");
    }

    /// The items a pause keeps a thread by are only its own open claims
    /// (`SqliteStore::open_items_claimed_by`, by the `claim_thread` index):
    /// the same set as filtering every item, an item kept by its outcome
    /// keeps the thread that claims it, and another thread's claim, or one
    /// released or closed, keeps nobody.
    #[test]
    fn a_pause_keeps_a_thread_by_its_own_open_claims_alone() {
        use pill_proto::command::{ItemClaim, ItemRelease};
        use pill_proto::{Item, ItemId, ItemState, Keep};
        fn parity(w: &HoldWorld, thread: &ThreadId) {
            let mut indexed: Vec<ItemId> = w.store.open_items_claimed_by(thread).unwrap().into_iter().map(|i| i.id).collect();
            let mut scanned: Vec<ItemId> = w
                .store
                .all::<Item>()
                .unwrap()
                .into_iter()
                .filter(|i| i.state == ItemState::Open && i.claim.as_ref().is_some_and(|c| &c.thread == thread))
                .map(|i| i.id)
                .collect();
            indexed.sort();
            scanned.sort();
            assert_eq!(indexed, scanned, "the index and a scan of every item disagree on {thread}");
            // Its owed claims (`owed_items_claimed_by`, what
            // `files::thread_folders` reads by): the same set as `owed()`
            // over every item.
            let mut owed: Vec<ItemId> = w.store.owed_items_claimed_by(thread).unwrap().into_iter().map(|i| i.id).collect();
            let mut owed_scanned: Vec<ItemId> = w
                .store
                .all::<Item>()
                .unwrap()
                .into_iter()
                .filter(|i| i.state.owed() && i.claim.as_ref().is_some_and(|c| &c.thread == thread))
                .map(|i| i.id)
                .collect();
            owed.sort();
            owed_scanned.sort();
            assert_eq!(owed, owed_scanned, "the index and a scan of every item disagree on {thread}'s owed claims");
            // Every open claimed item (`claimed_open_items`, what the
            // runner's limit and retry drains read by): the same set as the
            // scan they once filtered.
            let mut open: Vec<ItemId> = w.store.claimed_open_items().unwrap().into_iter().map(|i| i.id).collect();
            let mut open_scanned: Vec<ItemId> = w.store.all::<Item>().unwrap().into_iter().filter(|i| i.state == ItemState::Open && i.claim.is_some()).map(|i| i.id).collect();
            open.sort();
            open_scanned.sort();
            assert_eq!(open, open_scanned, "the index and a scan of every item disagree on the open claims");
        }
        for stopped in [false, true] {
            let how = if stopped { "stopped" } else { "paused" };
            let mut w = HoldWorld::new();
            let project = w.project();
            let kept_outcome = w.outcome(&project);
            let other_outcome = w.outcome(&project);
            let file = |w: &mut HoldWorld, outcome: &pill_proto::OutcomeId, title: &str| -> ItemId {
                let filed = pill_proto::Command::ItemFile(serde_json::from_value(serde_json::json!({ "outcome": outcome, "title": title })).unwrap());
                HoldWorld::made(w.by_member(filed)).parse().unwrap()
            };
            let claim = |w: &mut HoldWorld, thread: &ThreadId, item: &ItemId| {
                w.send(Actor::Thread { thread: thread.clone() }, pill_proto::Command::ItemClaim(ItemClaim { item: item.clone(), thread: None, lease: 3_600_000 }));
                assert_eq!(w.store.find::<Item>(item.as_str()).unwrap().unwrap().claim.map(|c| c.thread).as_ref(), Some(thread), "{item} claimed");
            };
            // Kept by its item's outcome, not by any outcome of its own.
            let by_outcome = w.thread(Some(&project), Vec::new());
            let in_kept = file(&mut w, &kept_outcome, "Write the post");
            claim(&mut w, &by_outcome, &in_kept);
            // Kept by the item named in the pause, under an outcome not kept.
            let by_item = w.thread(Some(&project), Vec::new());
            let named = file(&mut w, &other_outcome, "Draft the email");
            claim(&mut w, &by_item, &named);
            // Claims an item not kept, beside a kept one another thread claims.
            let unkept = w.thread(Some(&project), Vec::new());
            let plain = file(&mut w, &other_outcome, "Tidy the notes");
            claim(&mut w, &unkept, &plain);
            // Claimed a kept item, then let it go.
            let released = w.thread(Some(&project), Vec::new());
            let let_go = file(&mut w, &kept_outcome, "Check the links");
            claim(&mut w, &released, &let_go);
            w.send(Actor::Thread { thread: released.clone() }, pill_proto::Command::ItemRelease(ItemRelease { item: let_go.clone(), note: None }));
            // Claimed a kept item, then closed it.
            let closer = w.thread(Some(&project), Vec::new());
            let done = file(&mut w, &kept_outcome, "Send the invite");
            claim(&mut w, &closer, &done);
            let close = serde_json::from_value(serde_json::json!({ "item": done, "proof": { "kind": "manual", "note": "Sent." } })).unwrap();
            w.send(Actor::Thread { thread: closer.clone() }, pill_proto::Command::ItemClose(close));
            assert_ne!(w.store.find::<Item>(done.as_str()).unwrap().unwrap().state, ItemState::Open, "{done} closed");
            // Noise: 20 more open, unclaimed items under another outcome.
            for n in 0..20 {
                file(&mut w, &other_outcome, &format!("Other work {n}"));
            }

            let keep = Keep { outcomes: vec![kept_outcome.clone()], items: vec![named.clone()], routines: Vec::new() };
            if stopped {
                w.stop(&project, keep);
            } else {
                w.pause(&project, keep);
            }
            for thread in [&by_outcome, &by_item, &unkept, &released, &closer] {
                parity(&w, thread);
            }
            assert_eq!(w.store.open_items_claimed_by(&by_item).unwrap().len(), 1);
            assert!(w.store.open_items_claimed_by(&released).unwrap().is_empty(), "{how}: a released claim is no claim");
            assert!(w.store.open_items_claimed_by(&closer).unwrap().is_empty(), "{how}: a closed item is no open claim");
            assert!(!w.held(&by_outcome), "{how}, kept by its item's outcome");
            assert!(!w.held(&by_item), "{how}, kept by the item named");
            assert!(w.held(&unkept), "{how}, its item kept by nothing");
            assert!(w.held(&released), "{how}, its kept item released");
            assert!(w.held(&closer), "{how}, its kept item closed");
        }
    }

    /// A thread whose project the record no longer has is held by none.
    #[test]
    fn a_thread_of_a_project_the_record_lacks_is_not_held() {
        let mut w = HoldWorld::new();
        let home = w.thread(None, Vec::new());
        let mut row = w.row(&home);
        row.project = Some(ProjectId::parse("prj_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap());
        assert!(w.store.find::<Project>(row.project.as_ref().unwrap().as_str()).unwrap().is_none());
        let one = Holds::held_thread(&w.store, &row).unwrap();
        let all = Holds::read(&w.store).unwrap().held(&w.store, &row).unwrap();
        assert!(!one && !all);
    }

    /// Many blocking asks waiting on other threads hold none but theirs:
    /// one thread's hold is read from its own asks alone.
    #[test]
    fn many_blocking_asks_elsewhere_hold_only_their_threads() {
        let mut w = HoldWorld::new();
        let free = w.thread(None, Vec::new());
        let blocked = w.thread(None, Vec::new());
        let others: Vec<ThreadId> = (0..5).map(|_| w.thread(None, Vec::new())).collect();
        for n in 0..50 {
            w.ask(Some(&others[n % others.len()]), true, &format!("Publish part {n}?"));
        }
        w.ask(Some(&blocked), true, "Publish the notes?");
        assert!(w.store.open_asks().unwrap().iter().filter(|ask| ask.blocking).count() >= 51);
        assert!(w.store.open_asks_of_thread(&free).unwrap().is_empty());
        assert!(!w.held(&free));
        assert!(w.held(&blocked));
        for other in &others {
            assert!(w.held(other));
        }
    }

    /// A thread of OpenCode that chose one of its sources is seated on it
    /// alone: none of its other providers, and pill-router's views only
    /// where it chose pill-router. Every other account stays.
    #[test]
    fn a_thread_that_chose_a_source_is_seated_on_it_alone() {
        let mut routing = pill_proto::Routing::default();
        routing.harness_sources.insert("opencode".into(), pill_proto::api::MultiHarnessSources { account: true, pill_router: true, providers: vec!["Router".into(), "Moon".into()] });
        let mut all: Vec<String> = ["Router", "Moon", "Elsewhere", "OpenCode"].iter().map(|s| (*s).to_owned()).collect();
        all.extend(pill_proto::api::PILL_ROUTER_GATEWAY_ACCOUNTS.iter().map(|s| (*s).to_owned()));
        let on = |source: &str| narrowed_to_source(&all, "opencode", source, &routing).unwrap_or_else(|| all.clone());
        assert_eq!(on("api:Router"), ["Router", "Elsewhere", "OpenCode"]);
        let routed = on("pill_router");
        assert!(!routed.contains(&"Router".to_owned()) && !routed.contains(&"Moon".to_owned()));
        assert!(pill_proto::api::PILL_ROUTER_GATEWAY_ACCOUNTS.iter().all(|v| routed.contains(&(*v).to_owned())));
        assert_eq!(on("account"), ["Elsewhere", "OpenCode"]);
        assert_eq!(on("api:Gone"), all, "a source it does not run on narrows nothing");
        assert_eq!(narrowed_to_source(&all, "codex", "api:Router", &routing), None, "a single-source harness is never narrowed");
        assert_eq!(source_order("opencode", &routing)[..], [pill_proto::api::PILL_ROUTER_GATEWAY_ACCOUNTS.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>(), vec!["Router".to_owned(), "Moon".to_owned()]].concat()[..], "pill-router first, then each provider in order");
    }

    /// P1-1: the full reseat ([`seats`]), the batch reseat and a single
    /// thread's seat agree for OpenCode on several sources: a thread that
    /// chose a source, one whose role chose it, and one that chose none
    /// (seated on them all, in the order its turns try them).
    #[test]
    fn a_full_reseat_keeps_threads_on_the_source_they_or_their_role_chose() {
        use pill_proto::api::{ApiPreset, ApiWire};
        use pill_proto::command::{ApiProviderAdd, HarnessAdd, HarnessSetSources, ThreadCreate};
        use pill_proto::{ProjectRole, Role, Scope};
        let mut w = HoldWorld::new();
        w.by_member(pill_proto::Command::HarnessAdd(HarnessAdd { name: "opencode".into(), icon: None, version: "1".into(), from: String::new(), settings: Default::default(), available: false }));
        for name in ["Router", "Moon"] {
            w.by_member(pill_proto::Command::ApiProviderAdd(ApiProviderAdd {
                name: name.into(),
                preset: ApiPreset::Custom,
                label: None,
                base_url: Some(format!("https://{}.example", name.to_ascii_lowercase())),
                wire: Some(ApiWire::OpenaiCompatible),
                models: [("glm-5.3".to_owned(), String::new())].into_iter().collect(),
                caps: Default::default(),
                harnesses: Some(Vec::new()),
                verify: false,
                credential: format!("keys/{name}"),
                key: None,
                secret_ref: None,
            }));
        }
        w.by_member(pill_proto::Command::HarnessSetSources(HarnessSetSources { harness: "opencode".into(), account: false, pill_router: false, providers: vec!["Router".into(), "Moon".into()] }));
        let on = |w: &mut HoldWorld, source: Option<&str>| -> ThreadId {
            let create: ThreadCreate = serde_json::from_value(serde_json::json!({ "title": "On OpenCode", "model": "glm-5.3", "harness": "opencode", "source": source })).unwrap();
            HoldWorld::made(w.by_member(pill_proto::Command::ThreadCreate(create))).parse().unwrap()
        };
        let pinned = on(&mut w, Some("api:Moon"));
        let free = on(&mut w, None);
        // A project's workhorse role that chose Router: its thread is on it.
        let project = w.project();
        let workhorse = w.store.all::<Role>().unwrap().into_iter().find(|r| r.project_role == Some(ProjectRole::Workhorse) && matches!(&r.scope, Scope::Project { project: of } if *of == project)).unwrap().id;
        w.by_member(pill_proto::Command::RoleUpdate(serde_json::from_value(serde_json::json!({ "role": workhorse, "model": "glm-5.3", "harness": "opencode", "source": "api:Router" })).unwrap()));
        let by_role = w.thread(Some(&project), Vec::new());
        let every = seats(&w.store).unwrap();
        let seat = |thread: &ThreadId| every.iter().find(|(row, _)| &row.id == thread).map(|(_, reach)| reach.clone()).unwrap();
        for (row, reach) in &every {
            assert_eq!(reach, &seat_reach(&w.store, row).unwrap(), "{} seated in the full reseat as alone", row.id);
        }
        let (pinned_seat, free_seat, role_seat) = (seat(&pinned), seat(&free), seat(&by_role));
        assert!(pinned_seat.eligible.contains(&"Moon".to_owned()) && !pinned_seat.eligible.contains(&"Router".to_owned()), "{pinned_seat:?}");
        assert!(pinned_seat.prefer.is_empty());
        assert!(role_seat.eligible.contains(&"Router".to_owned()) && !role_seat.eligible.contains(&"Moon".to_owned()), "{role_seat:?}");
        assert!(free_seat.eligible.contains(&"Router".to_owned()) && free_seat.eligible.contains(&"Moon".to_owned()));
        assert_eq!(free_seat.prefer, ["Router", "Moon"], "in the order its turns try them");
        // The batch reseat of those rows: the same.
        let events: Vec<Event> = [&pinned, &free, &by_role]
            .iter()
            .map(|thread| Event { row: RowRef::new(RowKind::Thread, thread.as_str()), ..event(EventKind::ThreadRenamed, RowKind::Thread) })
            .collect();
        for (row, reach) in reseat(&w.store, &events).unwrap().each {
            assert_eq!(reach, seat(&row.id), "{} seated in a batch as in the full reseat", row.id);
        }
        // R2-2: the role's source no longer runs its model (turned off on
        // Router for OpenCode): its thread is narrowed away from nothing, but
        // put on its sources in order, as its turn goes to whichever serves
        // it; the thread pinned to Moon stays on Moon.
        w.by_member(pill_proto::Command::HarnessSetModel(pill_proto::command::HarnessSetModel { harness: "opencode".into(), source: Some("api:Router".into()), model: "glm-5.3".into(), enabled: Some(false) }));
        let every = seats(&w.store).unwrap();
        let seat = |thread: &ThreadId| every.iter().find(|(row, _)| &row.id == thread).map(|(_, reach)| reach.clone()).unwrap();
        let role_seat = seat(&by_role);
        assert!(role_seat.eligible.contains(&"Router".to_owned()) && role_seat.eligible.contains(&"Moon".to_owned()), "{role_seat:?}");
        assert_eq!(role_seat.prefer, ["Router", "Moon"]);
        assert_eq!(role_seat, seat_reach(&w.store, &w.row(&by_role)).unwrap());
        assert!(!seat(&pinned).eligible.contains(&"Router".to_owned()), "Moon's pin still runs it");
        // A choice of models alone moves no seat; a change of sources does.
        let routing_set = |detail: serde_json::Value| Event { detail, ..event(EventKind::WorkspaceRoutingSet, RowKind::Workspace) };
        assert!(!moved(&[routing_set(serde_json::json!({ "harness_models": {}, "models_only": true }))]));
        assert!(moved(&[routing_set(serde_json::json!({ "harness_sources": {} }))]));
    }
}
