//! Who may use a resource (R4): one `Reach` on accounts, places,
//! connections, Git accounts and lines, and compartments that keep a
//! client's or a company's projects apart.
//!
//! A thread is read as itself and as its root thread (`Reaching`): a
//! resource serves it only when it covers both, so a helper or a handoff
//! never reaches past the thread it came from. A project in a sealed
//! compartment is reached only by what names its compartment or the project
//! itself.
//!
//! Narrowing a reach, sealing a compartment or moving a project between
//! compartments never strands work silently. Owed work and routines that
//! wait on the resource, a project's repositories through a Git account, a
//! project's places for threads, and threads running at a place are never
//! left out: the change is refused, naming them; so is one that would leave
//! a routine newly reading through a connection kept for sealed work
//! outside its scope (`reads_across_walls`). Threads only bound to the
//! resource (an account, a place they last ran at or are pinned to, a
//! choice among integrations) refuse a `reach.set` too, unless it is forced;
//! sealing and moving a project unbind them. Each unbound thread gets an
//! entry (`thread.reach_moved`) and is placed again by its next turn.
//!
//! The owner's assistant thread (live) is never put behind a sealed wall:
//! sealing a compartment, or moving a project into a sealed one, that would
//! leave it (or a parent, or its root) there is refused, naming it, until
//! it is moved out or archived; `thread.move` refuses the same.

use std::collections::{BTreeSet, HashMap};

use pill_proto::command::*;
use pill_proto::*;
use serde_json::json;

use super::sight::{Sight, Viewer};
use super::{created, named};
use crate::ctx::{self, conflict, invalid, no, Ctx, R};

// ------------------------------------------------------------- reading

/// A parent is read removed or not (`registry::any_thread`): lineage stays
/// whole when a thread in the middle of it, or its root, is removed, so a
/// helper that outlives a swept hidden worker keeps that worker's wall.
impl ReachLookup for Ctx<'_> {
    type Error = ctx::Stop;
    fn thread(&self, id: &ThreadId) -> R<Option<Thread>> {
        super::registry::any_thread(self.conn, id.as_str())
    }
    fn project(&self, id: &ProjectId) -> R<Option<Project>> {
        self.get(id.as_str())
    }
    fn compartment(&self, id: &CompartmentId) -> R<Option<Compartment>> {
        self.get(id.as_str())
    }
}

/// A thread as a reach sees it: as itself and as its root.
pub(crate) fn reaching(ctx: &Ctx, thread: &Thread) -> R<Reaching> {
    reaching_of(thread, ctx)
}

/// Whether a thread straddles a sealed wall (`setting::straddles`): it then
/// sees no project's work, its own included.
///
/// A thread with no parent is its own root, every side of it its own
/// project's, so it never straddles: that is answered with no lookup, as
/// most threads are roots and the hub asks this of every open ask's thread
/// after nearly every command (`hub::keep_asks` → `derive::ask_place`).
pub(crate) fn straddles_at<L: ReachLookup<Error = ctx::Stop>>(thread: &Thread, look: &L) -> R<bool> {
    if thread.parent.is_none() {
        return Ok(false);
    }
    Ok(super::setting::straddles(&reaching_of(thread, look)?))
}

/// Work of a project (none: outside projects), with no thread.
pub(crate) fn of_work(ctx: &Ctx, project: Option<&ProjectId>) -> R<Reaching> {
    Ok(Reaching::work(reach_ctx_of(project, ctx)?))
}

/// Where work is, in words: its compartment, else its project.
pub(crate) fn where_words(ctx: &Ctx, at: &ReachCtx) -> R<String> {
    if let Some(compartment) = &at.compartment {
        let name = ctx
            .get::<Compartment>(compartment.as_str())?
            .map_or_else(|| compartment.to_string(), |c| c.name);
        return Ok(name);
    }
    Ok(match &at.project {
        Some(project) => ctx
            .get::<Project>(project.as_str())?
            .map_or_else(|| project.to_string(), |p| p.name),
        None => "work outside projects".to_owned(),
    })
}

/// A resource's name and reach.
pub(crate) fn reach_of(ctx: &Ctx, target: &ReachTarget) -> R<(String, Reach)> {
    Ok(match target {
        ReachTarget::Account { account } => {
            let row: Account = ctx.need(account)?;
            (row.name, row.reach)
        }
        ReachTarget::Place { place } => {
            let row: Place = ctx.need(place.as_str())?;
            (row.name, row.reach)
        }
        ReachTarget::Connection { connection } => {
            let row: Connection = ctx.need(connection.as_str())?;
            (row.name, row.reach)
        }
        ReachTarget::GitAccount { git_account } => {
            let row: GitAccount = ctx.need(git_account.as_str())?;
            (format!("{}@{}", row.login, row.host), row.reach)
        }
        ReachTarget::Channel { channel } => {
            let row: Channel = ctx.need(channel)?;
            (row.name, row.reach)
        }
        ReachTarget::Resource { resource } => {
            let row: Resource = ctx.need(resource.as_str())?;
            (row.name, row.reach)
        }
        ReachTarget::NodeVm { node } => {
            let row = vm_node(ctx, node)?;
            let places = ctx.list::<Place>("1", &[])?;
            let reach = pill_proto::targets::vm_reach(&places, &row).into_owned();
            (format!("{}'s Isolated VM", row.name), reach)
        }
        ReachTarget::SandboxProvider { provider } => {
            let ws: Workspace = ctx.need(WORKSPACE_KEY)?;
            match ws.sandbox_providers.into_iter().find(|p| &p.id == provider) {
                Some(p) => (p.name, p.reach.unwrap_or_else(Reach::everywhere)),
                None => return no_provider(ctx, target),
            }
        }
    })
}

/// The refusal of a sandbox provider that is not there. To a thread, as one
/// kept from it is refused (`setting::reach_seen`), so neither tells the
/// other apart.
fn no_provider<T>(ctx: &Ctx, target: &ReachTarget) -> R<T> {
    if matches!(ctx.actor, Actor::Thread { .. }) {
        return no(Rejected::NotFound { row: target.row() });
    }
    invalid("no such sandbox provider")
}

/// A machine whose Isolated VM a reach is set on: never revoked, never a
/// provider's sandbox (which has no VM of its own). To a thread, one whose
/// VM it is not told of (`plain::machine_seen`) is not there: said before
/// anything else of it, as what is refused below names it.
/// `setting::machines_seen` refuses a thread's command so first; this holds
/// whatever reads a VM's reach for one.
fn vm_node(ctx: &Ctx, node: &NodeId) -> R<Node> {
    if matches!(ctx.actor, Actor::Thread { .. }) && super::plain::machine_seen(ctx, node.as_str(), true, super::plain::sight_of(ctx)?.as_ref())?.is_none() {
        return no(Rejected::NotFound { row: RowRef::new(RowKind::Node, node.as_str()) });
    }
    let row: Node = ctx.need(node.as_str())?;
    if row.revoked {
        return invalid(format!("{} is revoked", row.name));
    }
    if row.sandbox.is_some() {
        return invalid(format!("{} is a provider's sandbox: it has no Isolated VM of its own", row.name));
    }
    if row.agent_managed.is_some() {
        return invalid(format!("{} is an Agent-Managed server: it runs no Isolated VM for Pill", row.name));
    }
    Ok(row)
}

/// Whether a target names the Isolated VM or the sandbox provider a reach
/// is set on: the one target, or a list of providers naming it.
fn target_names(on: &ReachTarget, target: &pill_proto::targets::ExecTarget) -> bool {
    match on {
        ReachTarget::NodeVm { node } => matches!(target, pill_proto::targets::ExecTarget::Vm { node: n } if n == node),
        ReachTarget::SandboxProvider { provider } => target.names_provider(provider),
        _ => false,
    }
}

/// What stands in the way of a change, in words, for whoever reads its
/// refusal: a thread is told by name only of what it sees (`sight::Viewer`).
/// The rest is said once, last, as that alone: neither what it is nor how
/// much of it there is.
pub(super) struct InTheWay {
    sight: Sight,
    names: Vec<String>,
    unseen: bool,
}

impl InTheWay {
    /// By the sight of the thread the refusal answers
    /// (`routine::reading_thread`), whoever the command is applied as: one
    /// that is gone sees nothing. The member, answered directly, sees all.
    pub(super) fn new(ctx: &Ctx) -> R<InTheWay> {
        Ok(InTheWay { sight: super::routine::reading_sight(ctx)?, names: Vec::new(), unseen: false })
    }

    /// Whether the reader sees what `seen` asks of its viewer.
    fn sees(&self, seen: impl FnOnce(&Viewer) -> R<bool>) -> R<bool> {
        match &self.sight {
            Sight::All => Ok(true),
            Sight::None => Ok(false),
            Sight::Only(viewer) => seen(viewer),
        }
    }

    fn add(&mut self, seen: bool, words: String) {
        if seen {
            self.names.push(words);
        } else {
            self.unseen = true;
        }
    }

    fn project(&mut self, ctx: &Ctx, project: &Project, words: String) -> R<()> {
        let seen = self.sees(|viewer| viewer.sees_project(ctx, &project.id))?;
        self.add(seen, words);
        Ok(())
    }

    fn item(&mut self, ctx: &Ctx, item: &Item, words: String) -> R<()> {
        let seen = self.sight.sees_item(ctx, item)?;
        self.add(seen, words);
        Ok(())
    }

    fn routine(&mut self, ctx: &Ctx, routine: &Routine) -> R<()> {
        let seen = self.sees(|viewer| viewer.sees_routine(ctx, routine))?;
        self.add(seen, format!("the routine {} ({})", routine.name, routine.id));
        Ok(())
    }

    pub(super) fn thread(&mut self, ctx: &Ctx, thread: &Thread, words: String) -> R<()> {
        let seen = self.sight.sees_thread_row(ctx, thread)?;
        self.add(seen, words);
        Ok(())
    }

    /// Whether the reader is told of what a reach is kept on: a machine by
    /// its Isolated VM and a sandbox provider as a target naming either says
    /// it (`plain::machine_seen`, `plain::sandbox_provider_name`), anything
    /// else as a reach names it to a thread ([`Viewer::sees_target`]).
    fn told(&self, ctx: &Ctx, target: &ReachTarget) -> R<bool> {
        self.sees(|viewer| {
            let sight = super::plain::Sight::of_viewer(viewer);
            Ok(match (target, &sight) {
                (ReachTarget::NodeVm { .. } | ReachTarget::SandboxProvider { .. }, None) => false,
                (ReachTarget::NodeVm { node }, sight) => super::plain::machine_seen(ctx, node.as_str(), true, sight.as_ref())?.is_some(),
                (ReachTarget::SandboxProvider { provider }, sight) => super::plain::sandbox_provider_name(ctx, provider.as_str(), sight.as_ref())?.is_some(),
                _ => viewer.sees_target(ctx, target)?,
            })
        })
    }

    /// The name of what a reach is kept on, where the reader is told of it
    /// ([`InTheWay::told`]), else `untold`.
    fn name_of(&self, ctx: &Ctx, target: &ReachTarget, name: String, untold: &str) -> R<String> {
        Ok(if self.told(ctx, target)? { name } else { untold.to_owned() })
    }

    /// Each by name, then the rest unnamed; empty when nothing is in the way.
    pub(super) fn words(self) -> Vec<String> {
        self.words_of("work")
    }

    /// [`InTheWay::words`], those unnamed said as `what` they are.
    fn words_of(mut self, what: &str) -> Vec<String> {
        if self.unseen {
            let other = if self.names.is_empty() { "" } else { "other " };
            self.names.push(format!("{other}{what} this thread is not told of"));
        }
        self.names
    }
}

/// What can never be left out of an Isolated VM's or a sandbox provider's
/// reach: a project's target (for its threads or its discussions), a
/// project role's target, or an open task's one-off target that names it,
/// for work the new reach would leave out. Each is moved or cleared first.
fn target_uses(ctx: &Ctx, on: &ReachTarget, reach: &Reach) -> R<Vec<String>> {
    let mut uses = InTheWay::new(ctx)?;
    for project in ctx.list::<Project>("1", &[])? {
        if project.state == ProjectState::Archived {
            continue;
        }
        let tasks = project.target.as_ref().is_some_and(|t| target_names(on, t));
        let discussions = project.discussion_target.as_ref().is_some_and(|t| target_names(on, t));
        if (tasks || discussions) && !of_work(ctx, Some(&project.id))?.covers(reach) {
            if tasks {
                uses.project(ctx, &project, format!("where the project {}'s threads run", project.name))?;
            }
            if discussions {
                uses.project(ctx, &project, format!("where the project {}'s discussions run", project.name))?;
            }
        }
    }
    for role in ctx.list::<Role>("1", &[])? {
        let (Some(target), Scope::Project { project }) = (&role.target, &role.scope) else { continue };
        if target_names(on, target) && !of_work(ctx, Some(project))?.covers(reach) {
            let seen = uses.sees(|viewer| viewer.sees_role(ctx, &role))?;
            uses.add(seen, format!("where the role {}'s threads run", role.name));
        }
    }
    for item in ctx.list::<Item>("1", &[])? {
        let Some(target) = &item.target else { continue };
        if item.state.owed() && target_names(on, target) && !of_work(ctx, item.project.as_ref())?.covers(reach) {
            uses.item(ctx, &item, format!("where {} ({}) runs", item.title, item.id))?;
        }
    }
    Ok(uses.words())
}

/// Threads whose own target names the Isolated VM or the sandbox provider a
/// reach is narrowed on, and that the new reach leaves out: refused unless
/// forced, then each one's target is cleared (it runs where its role's, its
/// project's or the workspace's says from its next turn) and said so.
/// Fail closed (`targets::own_target_kept`): one that clearing would take
/// out of its Isolated VM or its isolation, or right back onto what was
/// narrowed, keeps its target rather than run anywhere less isolated;
/// whether its next start there is refused is the hub's placement to say.
/// One kept that the reach before (`before`) left out already is passed
/// over: forcing would change nothing for it, so it never holds up a
/// later change. The kept ones. `told` is what was narrowed, as whoever reads
/// the refusal may be told it.
fn thread_targets_left_out(ctx: &mut Ctx, on: &ReachTarget, reach: &Reach, before: Option<&Reach>, force: bool, told: &str) -> R<Vec<ThreadId>> {
    let mut left = Vec::new();
    for thread in ctx.list::<Thread>("1", &[])? {
        let Some(was) = thread.target.clone().filter(|t| target_names(on, t)) else { continue };
        if thread.state == ThreadState::Archived {
            continue;
        }
        let at = reaching(ctx, &thread)?;
        if at.covers(reach) {
            continue;
        }
        let keep = super::targets::own_target_kept(ctx, &thread, &was, |f| target_names(on, f))?;
        if keep && before.is_some_and(|prev| !at.covers(prev)) {
            continue;
        }
        left.push((thread, keep));
    }
    if left.is_empty() {
        return Ok(Vec::new());
    }
    if !force {
        let mut named = InTheWay::new(ctx)?;
        for (thread, _) in &left {
            // Eight by name at most; whether any is unseen is read of all.
            if named.names.len() < 8 || !named.sight.sees_thread_row(ctx, thread)? {
                named.thread(ctx, thread, format!("{} ({})", super::assistant::title_for(ctx.conn, &ctx.actor, thread)?, thread.id))?;
            }
        }
        let forced = match left.iter().filter(|(_, keep)| *keep).count() {
            // How those unseen would fare is not said either.
            _ if named.unseen => "force it to clear what can move and keep the rest blocked there",
            0 => "force it to clear where they run",
            n if n == left.len() => "force it to keep them blocked there",
            _ => "force it to clear what can move and keep the rest blocked there",
        };
        return conflict(format!("That reach of {told} leaves out threads set to run there: {}; {forced}", named.words().join(", ")));
    }
    let mut kept = Vec::new();
    for (mut thread, keep) in left {
        if keep {
            kept.push(thread.id);
            continue;
        }
        let was = thread.target.take();
        ctx.put(&mut thread)?;
        ctx.emit(EventKind::ThreadTargetSet, ctx::row_ref(&thread), json!({ "target": null, "was": was, "why": format!("{told} no longer reaches it") }));
    }
    Ok(kept)
}

/// A resource's reach, if it is still there.
pub(crate) fn reach_if_there(ctx: &Ctx, target: &ReachTarget) -> R<Option<Reach>> {
    Ok(match target {
        ReachTarget::Account { account } => ctx.get::<Account>(account)?.map(|r| r.reach),
        ReachTarget::Place { place } => ctx.get::<Place>(place.as_str())?.map(|r| r.reach),
        ReachTarget::Connection { connection } => ctx.get::<Connection>(connection.as_str())?.map(|r| r.reach),
        ReachTarget::GitAccount { git_account } => ctx.get::<GitAccount>(git_account.as_str())?.map(|r| r.reach),
        ReachTarget::Channel { channel } => ctx.get::<Channel>(channel)?.map(|r| r.reach),
        ReachTarget::Resource { resource } => ctx.get::<Resource>(resource.as_str())?.map(|r| r.reach),
        ReachTarget::NodeVm { node } => match ctx.get::<Node>(node.as_str())? {
            Some(row) => {
                let places = ctx.list::<Place>("1", &[])?;
                Some(pill_proto::targets::vm_reach(&places, &row).into_owned())
            }
            None => None,
        },
        ReachTarget::SandboxProvider { provider } => ctx.get::<Workspace>(WORKSPACE_KEY)?.and_then(|ws| ws.sandbox_providers.into_iter().find(|p| &p.id == provider)).map(|p| p.reach.unwrap_or_else(Reach::everywhere)),
    })
}

fn put_reach(ctx: &mut Ctx, target: &ReachTarget, reach: &Reach) -> R<RowRef> {
    Ok(match target {
        ReachTarget::Account { account } => {
            let mut row: Account = ctx.need(account)?;
            row.reach = reach.clone();
            ctx.put(&mut row)?;
            ctx::row_ref(&row)
        }
        ReachTarget::Place { place } => {
            let mut row: Place = ctx.need(place.as_str())?;
            row.reach = reach.clone();
            ctx.put(&mut row)?;
            ctx::row_ref(&row)
        }
        ReachTarget::Connection { connection } => {
            let mut row: Connection = ctx.need(connection.as_str())?;
            row.reach = reach.clone();
            ctx.put(&mut row)?;
            ctx::row_ref(&row)
        }
        ReachTarget::GitAccount { git_account } => {
            let mut row: GitAccount = ctx.need(git_account.as_str())?;
            row.reach = reach.clone();
            ctx.put(&mut row)?;
            ctx::row_ref(&row)
        }
        ReachTarget::Channel { channel } => {
            let mut row: Channel = ctx.need(channel)?;
            row.reach = reach.clone();
            ctx.put(&mut row)?;
            ctx::row_ref(&row)
        }
        ReachTarget::Resource { resource } => {
            let mut row: Resource = ctx.need(resource.as_str())?;
            row.reach = reach.clone();
            ctx.put(&mut row)?;
            ctx::row_ref(&row)
        }
        ReachTarget::NodeVm { node } => put_own_reach(ctx, &ReachTarget::NodeVm { node: node.clone() }, Some(reach.clone()))?,
        ReachTarget::SandboxProvider { provider } => {
            let mut ws: Workspace = ctx.need(WORKSPACE_KEY)?;
            let Some(p) = ws.sandbox_providers.iter_mut().find(|p| &p.id == provider) else {
                return invalid("no such sandbox provider");
            };
            p.reach = Some(reach.clone());
            ctx.put(&mut ws)?;
            ctx::row_ref(&ws)
        }
    })
}

/// The reach an Isolated VM or a sandbox provider keeps of its own: None
/// when it follows its machine's (a VM) or serves every work (a provider).
fn own_reach(ctx: &Ctx, target: &ReachTarget) -> R<Option<Reach>> {
    Ok(match target {
        ReachTarget::NodeVm { node } => vm_node(ctx, node)?.vm_reach,
        ReachTarget::SandboxProvider { provider } => {
            let ws: Workspace = ctx.need(WORKSPACE_KEY)?;
            match ws.sandbox_providers.into_iter().find(|p| &p.id == provider) {
                Some(p) => p.reach,
                None => return no_provider(ctx, target),
            }
        }
        _ => None,
    })
}

/// Sets (or, None, clears: `inherit`) the reach an Isolated VM or a
/// sandbox provider keeps of its own.
fn put_own_reach(ctx: &mut Ctx, target: &ReachTarget, reach: Option<Reach>) -> R<RowRef> {
    match target {
        ReachTarget::NodeVm { node } => {
            let mut row = vm_node(ctx, node)?;
            row.vm_reach = reach;
            ctx.put(&mut row)?;
            Ok(ctx::row_ref(&row))
        }
        ReachTarget::SandboxProvider { provider } => {
            let mut ws: Workspace = ctx.need(WORKSPACE_KEY)?;
            let Some(p) = ws.sandbox_providers.iter_mut().find(|p| &p.id == provider) else {
                return no_provider(ctx, target);
            };
            p.reach = reach;
            ctx.put(&mut ws)?;
            Ok(ctx::row_ref(&ws))
        }
        _ => invalid("only a machine's Isolated VM or a sandbox provider keeps a reach of its own"),
    }
}

/// What a resource's reach bounds now: None for a sandbox provider with no
/// reach of its own (it serves every work, sealed compartments included);
/// an Isolated VM that follows its machine's reach, the machine's.
fn bounding_reach(ctx: &Ctx, target: &ReachTarget) -> R<Option<Reach>> {
    match target {
        ReachTarget::SandboxProvider { .. } => own_reach(ctx, target),
        _ => Ok(Some(reach_of(ctx, target)?.1)),
    }
}

/// The places that take threads and whose reach covers the work, in id
/// order, switched on or off.
pub(crate) fn places_covering(ctx: &Ctx, reaching: &Reaching) -> R<Vec<Place>> {
    let mut places: Vec<Place> = ctx
        .list::<Place>("1", &[])?
        .into_iter()
        .filter(|p| p.kind.takes_threads() && reaching.covers(&p.reach))
        .collect();
    places.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(places)
}

/// What a thread waits on when nothing of a kind reaches it.
pub(crate) fn waits_for(needs: ReachNeeds, reaching: &Reaching) -> Capacity {
    let at = reaching.blocker();
    Capacity::Reach {
        needs,
        project: at.project.clone(),
        compartment: at.compartment.clone(),
    }
}

/// A resource out of the work's reach, as a refusal says it: by its name,
/// but a place the hub starts work at by none. Its refusal is told to that
/// work's Hive, which is told of no machine its work does not reach. So is
/// one a routine's run starts work at: its refusal is kept on the run, which
/// every thread that sees the routine reads.
fn said_as(ctx: &Ctx, target: &ReachTarget, name: String) -> String {
    match (&ctx.actor, target) {
        (Actor::Hub | Actor::Routine { .. }, ReachTarget::Place { .. }) => "the place it must run at".to_owned(),
        _ => name,
    }
}

/// A resource used by work of a project (none: outside projects): refused
/// unless its reach covers it.
pub(crate) fn used_in(ctx: &Ctx, target: &ReachTarget, project: Option<&ProjectId>) -> R<()> {
    let (name, reach) = reach_of(ctx, target)?;
    let work = of_work(ctx, project)?;
    if work.covers(&reach) {
        return Ok(());
    }
    let name = said_as(ctx, target, name);
    invalid(format!(
        "{name} does not reach {}: set who may use it first, or use one that does",
        where_words(ctx, &work.own)?
    ))
}

/// A thread's use of a resource: refused unless its reach covers the
/// thread, as itself and as its root.
pub(crate) fn used_by(ctx: &Ctx, target: &ReachTarget, thread: &Thread) -> R<String> {
    let (name, reach) = reach_of(ctx, target)?;
    let reaching = reaching(ctx, thread)?;
    if reaching.covers(&reach) {
        return Ok(name);
    }
    // Named to a calling thread only where its own work is reached.
    if let ReachTarget::Place { place } = target {
        super::remote::place_reached(ctx, place)?;
    }
    let name = said_as(ctx, target, name);
    invalid(format!(
        "{name} does not reach this thread ({})",
        where_words(ctx, reaching.blocker())?
    ))
}

// ------------------------------------------------------- what stands on it

/// One thread bound to something its reach no longer covers.
struct Strand {
    thread: Thread,
    account: bool,
    place: bool,
    /// Running on the hub's own node, at no place (a workspace with no
    /// place for threads), while it is sealed: that machine names no
    /// compartment. Every running sealed thread at no place whose turn the
    /// hub has not said it placed in a cloud sandbox (`turn_in_sandbox`)
    /// counts as one, so a turn not yet placed fails closed.
    hub: bool,
    /// Running in a cloud sandbox of its own (`turn_in_sandbox`), at no
    /// place, while its work straddles a sealed wall or its lineage is
    /// unseen up to its root: what `start_in_sandbox` would never start.
    sandbox: bool,
    pinned: bool,
    choices: Vec<String>,
}

impl Strand {
    /// What is bound, as who asked for the change is told it.
    fn words(&self, ctx: &Ctx) -> R<String> {
        let title = if self.thread.title.is_empty() {
            self.thread.id.to_string()
        } else {
            format!("{} ({})", super::assistant::title_for(ctx.conn, &ctx.actor, &self.thread)?, self.thread.id)
        };
        let mut on = Vec::new();
        if self.account {
            on.push("its account");
        }
        if self.place || self.pinned {
            on.push("its place");
        }
        if self.hub {
            on.push("the hub's own machine");
        }
        if self.sandbox {
            on.push("its cloud sandbox, across a sealed wall");
        }
        if !self.choices.is_empty() {
            on.push("its integration");
        }
        Ok(format!("the thread {title} through {}", on.join(" and ")))
    }

    /// Running at a place, or on an account, out of reach: it cannot be
    /// moved under itself.
    fn fixed(&self) -> bool {
        (self.place || self.account || self.hub || self.sandbox) && self.thread.state == ThreadState::Running
    }
}

/// Which threads a change may strand.
#[derive(Clone, Copy)]
pub(crate) enum Among<'a> {
    /// Every thread.
    All,
    /// The threads of a project: those in it, and those with a parent in it
    /// anywhere up to their root (a helper made before a move, or one whose
    /// parent is in another project, is never missed).
    Project(&'a ProjectId),
    /// A thread and every thread under it.
    Under(&'a ThreadId),
}

/// A thread's parents, nearest first, up to its root (at most
/// `ROOT_DEPTH`).
fn parents(ctx: &Ctx, thread: &Thread) -> R<Vec<Thread>> {
    let mut out: Vec<Thread> = Vec::new();
    let mut at = thread.parent.as_ref().map(|p| p.thread.clone());
    while let Some(id) = at {
        if out.len() >= ROOT_DEPTH || id == thread.id || out.iter().any(|t| t.id == id) {
            break;
        }
        let Some(up) = super::registry::any_thread(ctx.conn, id.as_str())? else {
            break;
        };
        at = up.parent.as_ref().map(|p| p.thread.clone());
        out.push(up);
    }
    Ok(out)
}

fn among(ctx: &Ctx, thread: &Thread, which: Among) -> R<bool> {
    Ok(match which {
        Among::All => true,
        Among::Project(project) => {
            thread.project.as_ref() == Some(project)
                || parents(ctx, thread)?.iter().any(|t| t.project.as_ref() == Some(project))
        }
        Among::Under(id) => &thread.id == id || parents(ctx, thread)?.iter().any(|t| &t.id == id),
    })
}

/// A thread and every thread under it, archived or not, by id.
/// Read by each one's parent alone ([`parents_of_all`]), walked as [`parents`]
/// walks them.
pub(crate) fn threads_under(ctx: &Ctx, thread: &ThreadId) -> R<BTreeSet<ThreadId>> {
    let line = parents_of_all(ctx)?;
    let under = |id: &ThreadId| {
        let mut seen = vec![id];
        let mut at = id;
        while at != thread {
            match line.get(at).and_then(|(parent, _)| parent.as_ref()) {
                Some(up) if seen.len() <= ROOT_DEPTH && !seen.contains(&up) && line.contains_key(up) => {
                    seen.push(up);
                    at = up;
                }
                _ => return false,
            }
        }
        true
    };
    Ok(line.iter().filter(|(id, (_, there))| *there && under(id)).map(|(id, _)| id.clone()).collect())
}

/// Every thread's parent, archived or removed ones too, and whether it is
/// there still: what [`parents`] and [`threads_under`] walk, read once for
/// many threads.
pub(crate) fn parents_of_all(ctx: &Ctx) -> R<HashMap<ThreadId, (Option<ThreadId>, bool)>> {
    let mut stmt = ctx.conn.prepare_cached(&format!("SELECT id, json_extract(body, '$.parent.thread'), gone FROM {}", crate::schema::table(RowKind::Thread)))?;
    let mut rows = stmt.query([])?;
    let mut out = HashMap::new();
    while let Some(row) = rows.next()? {
        let (id, parent, gone): (String, Option<String>, bool) = (row.get(0)?, row.get(1)?, row.get(2)?);
        // No row holds an id that does not parse.
        let Ok(id) = id.parse::<ThreadId>() else { continue };
        out.insert(id, (parent.and_then(|parent| parent.parse().ok()), !gone));
    }
    Ok(out)
}

/// The threads not archived bound to something whose reach no longer
/// covers them, as the record stands now. Of those under one that moved,
/// one the hub settled by itself too (`run::settled_by_hub`): it may come
/// back with no word of the member's, and its next turn passes over a place
/// that does not reach it, so it lets go of that now, while who moved it is
/// known (`remote::Helpers`). With `check_no_place`, a running
/// thread at no place too, once its work is sealed: on the hub's own
/// machine, or in a cloud sandbox across a wall. A change of a resource's
/// reach alone (`reach.set`) moves no thread's work across a wall, so it
/// leaves those out; a seal or a move does not.
fn strands(ctx: &Ctx, which: Among, check_no_place: bool) -> R<Vec<Strand>> {
    let mut out = Vec::new();
    let threads = match which {
        Among::Under(id) => {
            let mut under = Vec::new();
            for id in threads_under(ctx, id)? {
                under.extend(ctx.get::<Thread>(id.as_str())?);
            }
            under
        }
        Among::All | Among::Project(_) => ctx.list::<Thread>("state != 'archived'", &[])?,
    };
    for thread in threads {
        if !matches!(which, Among::Under(_)) && !among(ctx, &thread, which)? {
            continue;
        }
        if thread.state == ThreadState::Archived && !super::run::settled_by_hub(ctx, &thread.id)? {
            continue;
        }
        let reaching = reaching(ctx, &thread)?;
        let out_of = |reach: &Reach| !reaching.covers(reach);
        let account = match &thread.account {
            Some(bound) => ctx
                .get::<Account>(&bound.name)?
                .is_some_and(|a| out_of(&a.reach)),
            None => false,
        };
        let place = match &thread.place {
            Some(place) => ctx
                .get::<Place>(place.as_str())?
                .is_some_and(|p| out_of(&p.reach)),
            None => false,
        };
        // The hub's own node runs a thread at no place only while it is
        // not sealed: sealed now, it runs where nothing reaches it. A turn
        // the hub placed in a cloud sandbox of its own runs on no machine
        // of the workspace: it strands only once its work straddles a wall
        // (or its lineage is unseen), as it would never have started so.
        let (hub, sandbox) = if check_no_place
            && thread.state == ThreadState::Running
            && thread.place.is_none()
            && reaching.sealed()
        {
            // Not a turn still to be placed, though what its harness left
            // working keeps the last one's sandbox on the row.
            if thread.turn_in_sandbox && !thread.turn_unsaid && thread.node.is_none() {
                (false, !crate::hub::sandbox_wall_ok(ctx, &thread, &reaching)?)
            } else {
                (true, false)
            }
        } else {
            (false, false)
        };
        let pinned = match &thread.pinned_place {
            Some(place) => ctx
                .get::<Place>(place.as_str())?
                .is_some_and(|p| out_of(&p.reach)),
            None => false,
        };
        let mut choices = Vec::new();
        for choice in &thread.integration_choices {
            // A choice of one since removed binds nothing (a record from
            // before removals dropped them may still hold one).
            let reach = match &choice.chosen {
                Some(chosen) => reach_if_there(ctx, &ReachTarget::from(chosen))?,
                None => None,
            };
            if reach.is_some_and(|reach| out_of(&reach)) {
                choices.push(choice.kind.clone());
            }
        }
        if account || place || hub || sandbox || pinned || !choices.is_empty() {
            out.push(Strand {
                thread,
                account,
                place,
                hub,
                sandbox,
                pinned,
                choices,
            });
        }
    }
    Ok(out)
}

/// What can never be left out of a resource's reach, as the record stands
/// now: owed work and routines waiting on it, a project's repositories
/// through it, a project's places for threads and for jobs.
fn fixed_uses(ctx: &Ctx, target: &ReachTarget) -> R<Vec<String>> {
    let (_, reach) = reach_of(ctx, target)?;
    let needs = match target {
        ReachTarget::Account { account } => Needs::Account {
            account: account.clone(),
        },
        ReachTarget::Place { place } => Needs::Place {
            place: place.clone(),
        },
        ReachTarget::Connection { connection } => Needs::Connection {
            connection: connection.clone(),
        },
        ReachTarget::GitAccount { git_account } => Needs::GitAccount {
            git_account: git_account.clone(),
        },
        ReachTarget::Channel { channel } => Needs::Channel {
            channel: channel.clone(),
        },
        // A resource is waited on as room, not as a need.
        ReachTarget::Resource { resource } => return resource_uses(ctx, resource, &reach),
        // An Isolated VM or a sandbox provider is named as a target, never
        // waited on.
        ReachTarget::NodeVm { .. } | ReachTarget::SandboxProvider { .. } => return target_uses(ctx, target, &reach),
    };
    // A place's or an account's room is waited on too.
    let room = match target {
        ReachTarget::Place { place } => Some(WaitOn::Capacity { of: Capacity::Place { place: place.clone() } }),
        ReachTarget::Account { account } => Some(WaitOn::Capacity { of: Capacity::Account { account: account.clone() } }),
        _ => None,
    };
    let need = WaitOn::Needs { of: needs };
    let on_it = |on: &WaitOn| *on == need || room.as_ref() == Some(on);
    let mut uses = InTheWay::new(ctx)?;
    for item in ctx.list::<Item>("1", &[])? {
        if item.state.owed()
            && item.waits_on.iter().any(|w| on_it(&w.on))
            && !of_work(ctx, item.project.as_ref())?.covers(&reach)
        {
            uses.item(ctx, &item, format!("{} ({})", item.title, item.id))?;
        }
    }
    for routine in ctx.list::<Routine>("1", &[])? {
        let project = match &routine.scope {
            Scope::Project { project } => Some(project),
            _ => None,
        };
        if routine.waits_on.iter().any(|w| on_it(&w.on)) && !of_work(ctx, project)?.covers(&reach) {
            uses.routine(ctx, &routine)?;
        }
    }
    for project in ctx.list::<Project>("1", &[])? {
        if project.state == ProjectState::Archived {
            continue;
        }
        let covers = of_work(ctx, Some(&project.id))?.covers(&reach);
        if covers {
            continue;
        }
        match target {
            ReachTarget::GitAccount { git_account }
                if project
                    .settings
                    .repos
                    .iter()
                    .any(|repo| repo.git_account.as_ref() == Some(git_account)) =>
            {
                uses.project(ctx, &project, format!("the project {}'s repositories", project.name))?;
            }
            ReachTarget::Place { place } => {
                if project.settings.task_places.iter().any(|s| &s.place == place) {
                    uses.project(ctx, &project, format!("the project {}'s places for threads", project.name))?;
                }
                if project.settings.job_places.iter().any(|s| &s.place == place) {
                    uses.project(ctx, &project, format!("the project {}'s places for jobs", project.name))?;
                }
            }
            _ => {}
        }
    }
    Ok(uses.words())
}

/// What can never be left out of a resource's reach: owed work and
/// routines waiting on it, and the threads and jobs that hold it or wait
/// for it in the queue. A narrowed reach never strands a holder or a
/// waiter across a wall.
fn resource_uses(ctx: &Ctx, resource: &ResourceId, reach: &Reach) -> R<Vec<String>> {
    let on = WaitOn::Capacity {
        of: Capacity::Resource { resource: resource.clone() },
    };
    let mut uses = InTheWay::new(ctx)?;
    for item in ctx.list::<Item>("1", &[])? {
        if item.state.owed()
            && item.waits_on.iter().any(|w| w.on == on)
            && !of_work(ctx, item.project.as_ref())?.covers(reach)
        {
            uses.item(ctx, &item, format!("{} ({})", item.title, item.id))?;
        }
    }
    for routine in ctx.list::<Routine>("1", &[])? {
        let project = match &routine.scope {
            Scope::Project { project } => Some(project),
            _ => None,
        };
        if routine.waits_on.iter().any(|w| w.on == on) && !of_work(ctx, project)?.covers(reach) {
            uses.routine(ctx, &routine)?;
        }
    }
    for runner in resource_runners(ctx, resource)? {
        if let Some((words, thread, reaching)) = runner_reaching(ctx, &runner)? {
            if !reaching.covers(reach) {
                uses.thread(ctx, &thread, words)?;
            }
        }
    }
    Ok(uses.words())
}

/// The threads and jobs that hold a resource, then those waiting for it in
/// the queue.
fn resource_runners(ctx: &Ctx, resource: &ResourceId) -> R<Vec<Runner>> {
    let mut out: Vec<Runner> = match ctx.get::<Resource>(resource.as_str())? {
        Some(row) => row.holders.into_iter().map(|h| h.by).collect(),
        None => Vec::new(),
    };
    let waits_for = Capacity::Resource { resource: resource.clone() };
    for entry in ctx.list::<QueueEntry>("1", &[])? {
        if entry.waits_for == waits_for && !out.contains(&entry.who) {
            out.push(entry.who);
        }
    }
    Ok(out)
}

/// A thread or a job as a reach sees it (a job by its thread), with its
/// words and its thread; none for one whose row, or whose job's thread, is
/// gone.
fn runner_reaching(ctx: &Ctx, runner: &Runner) -> R<Option<(String, Thread, Reaching)>> {
    let (thread, words) = match runner {
        Runner::Thread { thread } => (thread.clone(), None),
        Runner::Job { job } => match ctx.get::<Job>(job.as_str())? {
            Some(row) => (row.thread, Some(format!("the job {job}"))),
            None => return Ok(None),
        },
    };
    let Some(row) = ctx.get::<Thread>(thread.as_str())? else {
        return Ok(None);
    };
    let words = match words {
        Some(words) => words,
        None if row.title.is_empty() => format!("the thread {}", row.id),
        None => format!("the thread {} ({})", super::assistant::title_for(ctx.conn, &ctx.actor, &row)?, row.id),
    };
    let reaching = reaching(ctx, &row)?;
    Ok(Some((words, row, reaching)))
}

/// Whether a resource's reach covers a thread or a job (by its thread):
/// never one whose row, or whose job's thread, is gone.
pub(crate) fn runner_covered(ctx: &Ctx, reach: &Reach, runner: &Runner) -> R<bool> {
    Ok(runner_reaching(ctx, runner)?.is_some_and(|(_, _, reaching)| reaching.covers(reach)))
}

/// A taker of a resource (a thread, or a job by its thread): refused
/// unless the resource's reach covers it.
pub(crate) fn resource_used_by(ctx: &Ctx, resource: &ResourceId, runner: &Runner) -> R<()> {
    let thread: Thread = match runner {
        Runner::Thread { thread } => ctx.need(thread.as_str())?,
        Runner::Job { job } => {
            let job: Job = ctx.need(job.as_str())?;
            ctx.need(job.thread.as_str())?
        }
    };
    used_by(ctx, &ReachTarget::Resource { resource: resource.clone() }, &thread)?;
    Ok(())
}

/// Every project's places for threads still reach it: what a reach or a
/// compartment change would leave listed but out of reach. A thread the
/// refusal answers is named only the projects it sees ([`InTheWay`]), and
/// only a place it is told of.
fn listed_out_of_reach(ctx: &Ctx, only: Option<&ProjectId>) -> R<Vec<String>> {
    let mut left = InTheWay::new(ctx)?;
    let named = |left: &InTheWay, place: Place| left.name_of(ctx, &ReachTarget::Place { place: place.id }, place.name, "a place this thread is not told of");
    for project in ctx.list::<Project>("1", &[])? {
        if project.state == ProjectState::Archived || only.is_some_and(|p| p != &project.id) {
            continue;
        }
        let work = of_work(ctx, Some(&project.id))?;
        for switch in &project.settings.task_places {
            if let Some(place) = ctx.get::<Place>(switch.place.as_str())? {
                if !work.covers(&place.reach) {
                    let place = named(&left, place)?;
                    left.project(ctx, &project, format!("{place} in the project {}'s places for threads", project.name))?;
                }
            }
        }
        for switch in &project.settings.job_places {
            if let Some(place) = ctx.get::<Place>(switch.place.as_str())? {
                if place.kind.takes_threads() && !work.covers(&place.reach) {
                    let place = named(&left, place)?;
                    left.project(ctx, &project, format!("{place} in the project {}'s places for jobs", project.name))?;
                }
            }
        }
    }
    Ok(left.words())
}

/// Unbinds a stranded thread from what no longer reaches it, and says so
/// in the thread. Its next turn is placed and served afresh.
/// `stopped`: its turn is being stopped (a project's untouched setup
/// discussion, [`super::project::stop_untouched_setup`]), so it is unbound
/// from its place too, as the next turn must be placed afresh.
fn unbind(ctx: &mut Ctx, strand: Strand, why: &str, stopped: bool) -> R<()> {
    let mut row = strand.thread;
    if strand.account {
        row.account = None;
    }
    if strand.place && (row.state != ThreadState::Running || stopped) {
        row.place = None;
    }
    if strand.pinned {
        row.pinned_place = None;
    }
    for kind in &strand.choices {
        row.integration_choices.retain(|c| &c.kind != kind);
    }
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::ThreadReachMoved,
        ctx::row_ref(&row),
        json!({
            "why": why,
            "account": strand.account,
            "place": strand.place || strand.pinned,
            "integrations": strand.choices,
        }),
    );
    Ok(())
}

/// After a change, the threads it strands: refused, naming them, when
/// `refuse` holds or one cannot be moved; otherwise each is unbound. A
/// thread the refusal answers is named only those it sees ([`InTheWay`]).
/// `check_no_place` as `strands` takes it.
pub(crate) fn settle_strands(ctx: &mut Ctx, which: Among, check_no_place: bool, refuse: bool, why: &str, what: &str) -> R<()> {
    settle_strands_but(ctx, which, check_no_place, refuse, why, what, None)
}

/// [`settle_strands`], but `stopped`, a thread whose turn is being stopped,
/// never holds the change up: it is unbound, its place too.
#[allow(clippy::too_many_arguments)]
fn settle_strands_but(ctx: &mut Ctx, which: Among, check_no_place: bool, refuse: bool, why: &str, what: &str, stopped: Option<&ThreadId>) -> R<()> {
    let found = strands(ctx, which, check_no_place)?;
    let is_stopped = |s: &Strand| stopped == Some(&s.thread.id);
    let mut fixed = InTheWay::new(ctx)?;
    for strand in found.iter().filter(|s| s.fixed() && !is_stopped(s)) {
        fixed.thread(ctx, &strand.thread, strand.words(ctx)?)?;
    }
    let fixed = fixed.words();
    if !fixed.is_empty() {
        return conflict(format!(
            "{what} would leave out {}, running there now: let it finish or move it first",
            fixed.join(", ")
        ));
    }
    if refuse && !found.is_empty() {
        let mut named = InTheWay::new(ctx)?;
        let mut threads = Vec::new();
        for strand in &found {
            if named.sight.sees_thread_row(ctx, &strand.thread)? {
                threads.push(strand.thread.id.clone());
            }
            named.thread(ctx, &strand.thread, strand.words(ctx)?)?;
        }
        return ctx::no(Rejected::Stranded {
            reason: format!("{what} would leave out {}: move them first, or force it to unbind them", named.words().join(", ")),
            threads,
        });
    }
    for strand in found {
        let stopped = is_stopped(&strand);
        unbind(ctx, strand, why, stopped)?;
    }
    Ok(())
}

// ------------------------------------------------------------- commands

pub(crate) fn check_reach(ctx: &Ctx, reach: &Reach) -> R<()> {
    match &reach.projects {
        ProjectReach::Only { projects } => {
            if projects.is_empty() {
                return invalid("name a project, or reach no project");
            }
            for project in projects {
                ctx.need::<Project>(project.as_str())?;
            }
        }
        ProjectReach::Compartments { compartments } => {
            if compartments.is_empty() {
                return invalid("name a compartment, or reach no project");
            }
            for compartment in compartments {
                ctx.need::<Compartment>(compartment.as_str())?;
            }
        }
        ProjectReach::None | ProjectReach::All => {}
    }
    if let ThreadReach::Only { threads } = &reach.threads {
        if threads.is_empty() {
            return invalid("name a thread, or reach no thread outside projects");
        }
        for thread in threads {
            ctx.need::<Thread>(thread.as_str())?;
        }
    }
    for line in &reach.lines {
        ctx.need::<Channel>(line)?;
    }
    for project in &reach.except {
        ctx.need::<Project>(project.as_str())?;
    }
    Ok(())
}

/// The Isolated VM that follows the reach of the place `target` names, with
/// its name as whoever reads a refusal may be told it: a
/// thread may be told of a place and not of the machine it is on
/// (`plain::machine_seen`). None for any other target, a place on no machine,
/// and one whose machine is revoked, is a provider's sandbox, or keeps a VM
/// reach of its own.
fn following_vm(ctx: &Ctx, target: &ReachTarget) -> R<Option<(ReachTarget, String)>> {
    let ReachTarget::Place { place } = target else { return Ok(None) };
    let at: Place = ctx.need(place.as_str())?;
    let Some(node) = &at.node else { return Ok(None) };
    let Some(row) = ctx.get::<Node>(node.as_str())?.filter(|n| !n.revoked && n.sandbox.is_none() && n.vm_reach.is_none()) else {
        return Ok(None);
    };
    let name = format!("{}'s Isolated VM", row.name);
    let told = match super::routine::reading_thread(ctx) {
        None => name,
        Some(thread) => {
            let seen = match ctx.get::<Thread>(thread.as_str())? {
                Some(reader) => super::plain::machine_seen(ctx, node.as_str(), true, Some(&super::plain::Sight::of_thread(ctx, &reader)?))?.is_some(),
                None => false,
            };
            if seen { name } else { "its machine's Isolated VM".to_owned() }
        }
    };
    Ok(Some((ReachTarget::NodeVm { node: row.id }, told)))
}

pub(crate) fn reach_set(ctx: &mut Ctx, a: &ReachSet) -> R<Output> {
    // An Isolated VM and a sandbox provider keep a reach of their own, or
    // none (`inherit`): the machine's for a VM, every work for a provider.
    let own = matches!(a.target, ReachTarget::NodeVm { .. } | ReachTarget::SandboxProvider { .. });
    if a.inherit && !own {
        return invalid("`inherit` is for a machine's Isolated VM (`node_vm`) or a sandbox provider (`sandbox_provider`) alone");
    }
    let (name, before) = reach_of(ctx, &a.target)?;
    // A reach left out never widens it to everywhere: only `inherit` goes
    // without one.
    let asked = match (&a.reach, a.inherit) {
        (Some(reach), false) => reach.clone(),
        (_, true) => Reach::everywhere(),
        (None, false) => return invalid("name `reach` (who may use it), or pass `inherit`"),
    };
    if !a.inherit {
        check_reach(ctx, &asked)?;
    }
    if let ReachTarget::Place { place } = &a.target {
        let row: Place = ctx.need(place.as_str())?;
        if !row.kind.takes_threads() && !asked.is_everywhere() {
            return invalid(format!("{} {}", row.name, row.kind.takes_no_threads()));
        }
    }
    // What it reached before this change: a thread kept, failing closed,
    // that it left out already holds up nothing now.
    let before_bound = bounding_reach(ctx, &a.target)?;
    // A machine's place narrowed narrows its Isolated VM too, while the VM
    // follows the machine's reach. Named as it may be told before the change,
    // which may itself leave out the thread told.
    let follows = following_vm(ctx, &a.target)?;
    // Only a connection's reach, or a line's (a connection kept for a line
    // follows its channel's), moves what a routine reads through.
    let reading = match &a.target {
        ReachTarget::Connection { .. } | ReachTarget::Channel { .. } => Some(reads_across_walls(ctx)?),
        _ => None,
    };
    let reach = asked.tidy();
    let row = if own {
        // One set equal to what it would have anyway is still its own from
        // then on.
        let after = (!a.inherit).then(|| reach.clone());
        if own_reach(ctx, &a.target)? == after {
            return Ok(Output::Skipped {
                reason: if a.inherit { "it keeps no reach of its own already".into() } else { "it reaches that already".into() },
            });
        }
        put_own_reach(ctx, &a.target, after)?
    } else {
        if reach == before {
            return Ok(Output::Skipped {
                reason: "it reaches that already".into(),
            });
        }
        put_reach(ctx, &a.target, &reach)?
    };
    // What it reaches now (none: a provider serving every work, which
    // leaves nothing out).
    let bound = bounding_reach(ctx, &a.target)?;
    // Threads forced past that kept their own target, failing closed.
    let mut kept = Vec::new();
    if let Some(reach) = &bound {
        let fixed = fixed_uses(ctx, &a.target)?;
        if !fixed.is_empty() {
            return conflict(format!(
                "{name} is used by {}, which that reach leaves out: move or clear them first",
                fixed.join(", ")
            ));
        }
        // A thread set to run in an Isolated VM or a sandbox provider the
        // reach now leaves out is refused, or (forced) runs where it would
        // with no target of its own, unless that takes it out of isolation.
        if own {
            kept.extend(thread_targets_left_out(ctx, &a.target, reach, before_bound.as_ref(), a.force, &name)?);
        }
        if let Some((vm, told)) = &follows {
            let uses = target_uses(ctx, vm, reach)?;
            if !uses.is_empty() {
                return conflict(format!("{told} is used by {}, which that reach leaves out: move or clear them first", uses.join(", ")));
            }
            kept.extend(thread_targets_left_out(ctx, vm, reach, before_bound.as_ref(), a.force, told)?);
        }
    }
    if let Some(reading) = &reading {
        let left = newly_across(ctx, reading)?;
        if !left.is_empty() {
            return conflict(format!(
                "That reach of {name} would leave {} reading through a connection kept for sealed work outside theirs: change or clear them first",
                left.join(", ")
            ));
        }
    }
    // A reach alone moves no work across a wall: a thread at no place is
    // stranded by none (#12793 L1).
    settle_strands(ctx, Among::All, false, !a.force, &format!("{name} no longer reaches it"), &format!("That reach of {name}"))?;
    ctx.emit(
        EventKind::ReachSet,
        row,
        json!({ "target": a.target, "reach": bound, "force": a.force, "inherit": a.inherit, "kept": kept }),
    );
    // A resource an open ask's setting names (the place of a job it asks
    // for), narrowed into a sealed compartment, may leave the Hive it was
    // raised to seeing no ask: the member's then.
    super::ask::reroute_unseen(ctx)?;
    Ok(Output::Done)
}

pub(crate) fn compartment_create(ctx: &mut Ctx, a: &CompartmentCreate) -> R<Output> {
    named(&a.name, "a compartment's name")?;
    let name = a.name.trim();
    if ctx
        .list::<Compartment>("1", &[])?
        .iter()
        .any(|c| c.name.eq_ignore_ascii_case(name))
    {
        return conflict(format!("there is a compartment named {name} already"));
    }
    let id = ctx.new_id(RowKind::Compartment, &a.id)?;
    let mut row = Compartment {
        id,
        name: name.to_owned(),
        sealed: a.sealed,
        rev: Revision::ZERO,
        created_rev: Revision::ZERO,
    };
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::CompartmentCreated,
        ctx::row_ref(&row),
        json!({ "name": row.name, "sealed": row.sealed }),
    );
    Ok(created(&row))
}

pub(crate) fn compartment_update(ctx: &mut Ctx, a: &CompartmentUpdate) -> R<Output> {
    let mut row: Compartment = ctx.need(a.compartment.as_str())?;
    let before = row.clone();
    if let Some(name) = &a.name {
        named(name, "a compartment's name")?;
        let name = name.trim();
        if ctx
            .list::<Compartment>("1", &[])?
            .iter()
            .any(|c| c.id != row.id && c.name.eq_ignore_ascii_case(name))
        {
            return conflict(format!("there is a compartment named {name} already"));
        }
        row.name = name.to_owned();
    }
    if let Some(sealed) = a.sealed {
        row.sealed = sealed;
    }
    if row.name == before.name && row.sealed == before.sealed {
        return Ok(Output::Skipped {
            reason: "it is that already".into(),
        });
    }
    // Only sealing may leave a routine newly reading across a wall:
    // unsealing names less as sealed, and a rename moves no wall.
    let sealing = row.sealed && !before.sealed;
    let reading = if sealing { Some(reads_across_walls(ctx)?) } else { None };
    ctx.put(&mut row)?;
    if let Some(reading) = &reading {
        let left = newly_across(ctx, reading)?;
        if !left.is_empty() {
            return conflict(format!(
                "Sealing {} would leave {} reading through a connection kept for sealed work outside theirs: change or clear them first",
                row.name,
                left.join(", ")
            ));
        }
    }
    if row.sealed && !before.sealed {
        let what = format!("Sealing {}", row.name);
        let why = format!("{} was sealed", row.name);
        // Archived projects are not settled below, yet their threads stay
        // live: the assistant in one would be sealed in all the same.
        assistant_kept_out_of(ctx, &row, &what)?;
        for project in in_compartment(ctx, &row.id)? {
            settle_project(ctx, &project, &what, &why)?;
        }
        // An open ask raised to a Hive thread now outside the sealed wall
        // it is behind is the member's now.
        super::ask::reroute_unseen(ctx)?;
    }
    if row.sealed != before.sealed {
        // Its projects' items moved to another wall: each link follows.
        super::item::rewall_links(ctx, super::item::Rewall::All)?;
    }
    ctx.emit(
        EventKind::CompartmentUpdated,
        ctx::row_ref(&row),
        json!({ "name": row.name, "sealed": row.sealed }),
    );
    Ok(Output::Done)
}

fn in_compartment(ctx: &Ctx, compartment: &CompartmentId) -> R<Vec<Project>> {
    Ok(ctx
        .list::<Project>("1", &[])?
        .into_iter()
        .filter(|p| p.compartment.as_ref() == Some(compartment) && p.state != ProjectState::Archived)
        .collect())
}

/// After what reaches a project's work changed (it moved between
/// compartments, or its compartment was sealed), with the change already
/// put: refused, naming them, when it leaves out the project's places for
/// threads, its repositories through a Git account, owed work or a routine
/// of it waiting on a resource, or a thread of it running on what no longer
/// reaches it; otherwise each thread of it bound to such a thing is unbound
/// and told. A thread the refusal answers is named only what it sees
/// ([`InTheWay`]), the project itself among it.
pub(crate) fn settle_project(ctx: &mut Ctx, project: &Project, what: &str, why: &str) -> R<()> {
    assistant_kept_unsealed(ctx, project, what)?;
    let out = listed_out_of_reach(ctx, Some(&project.id))?;
    if !out.is_empty() {
        return conflict(format!(
            "{what} would leave {} out of reach: take them out first, or set their reach to name it",
            out.join(", ")
        ));
    }
    let fixed = fixed_of_project(ctx, project)?;
    if !fixed.is_empty() {
        let seen = InTheWay::new(ctx)?.sees(|viewer| viewer.sees_project(ctx, &project.id))?;
        let whose = if seen { format!("the project {}'s ", project.name) } else { String::new() };
        return conflict(format!("{what} would leave out {whose}{}: move or clear them first", fixed.join(", ")));
    }
    // Its setup discussion's first turn, no person in it yet, never holds
    // up sealing or moving a project just made: it is stopped, and its next
    // turn placed afresh within the new walls.
    let stopped = super::project::stop_untouched_setup(ctx, project)?;
    settle_strands_but(ctx, Among::Project(&project.id), true, false, why, what, stopped.as_ref())
}

/// Refused, naming it, when the change put the owner's assistant thread
/// (live) behind a sealed wall through this project: it sits in it, or a
/// parent or its root does. One archived holds nothing back; one already
/// sealed elsewhere (a record from before this was refused) is not this
/// change's.
fn assistant_kept_unsealed(ctx: &Ctx, project: &Project, what: &str) -> R<()> {
    let Some(assistant) = super::assistant::sealed_live_assistant(ctx)? else {
        return Ok(());
    };
    let through_it = reaching(ctx, &assistant)?
        .sides()
        .any(|side| side.sealed && side.project.as_ref() == Some(&project.id));
    if through_it {
        return kept_out_of(ctx, Some(project), what);
    }
    Ok(())
}

/// Refused, naming its project, when sealing this compartment (already put)
/// put the owner's assistant thread (live) behind it through any of its
/// projects, an archived one included: `project.archive` leaves threads
/// live, so `in_compartment` alone would let it through.
fn assistant_kept_out_of(ctx: &Ctx, compartment: &Compartment, what: &str) -> R<()> {
    let Some(assistant) = super::assistant::sealed_live_assistant(ctx)? else {
        return Ok(());
    };
    let reach = reaching(ctx, &assistant)?;
    let Some(side) = reach
        .sides()
        .find(|side| side.sealed && side.compartment.as_ref() == Some(&compartment.id))
    else {
        return Ok(());
    };
    let project = match &side.project {
        Some(project) => ctx.get::<Project>(project.as_str())?,
        None => None,
    };
    kept_out_of(ctx, project.as_ref(), what)
}

/// The refusal both give, naming the project the owner's assistant thread
/// is to be moved out of only to a reader who sees it ([`InTheWay`]).
fn kept_out_of(ctx: &Ctx, project: Option<&Project>, what: &str) -> R<()> {
    let seen = match project {
        Some(project) => InTheWay::new(ctx)?.sees(|viewer| viewer.sees_project(ctx, &project.id))?,
        None => false,
    };
    let of = project.filter(|_| seen).map_or("its project", |project| project.name.as_str());
    conflict(format!("{what} would leave the owner's assistant thread in a sealed compartment: move it out of {of} first"))
}

/// The resources whose reach names a compartment, by name, as whoever reads
/// the refusal may be told each ([`InTheWay::told`]).
fn naming(ctx: &Ctx, compartment: &CompartmentId) -> R<Vec<String>> {
    let names_it = |reach: &Reach| matches!(&reach.projects, ProjectReach::Compartments { compartments } if compartments.contains(compartment));
    let mut found: Vec<(String, ReachTarget)> = Vec::new();
    found.extend(ctx.list::<Account>("1", &[])?.into_iter().filter(|r| names_it(&r.reach)).map(|r| (r.name.clone(), ReachTarget::Account { account: r.name })));
    found.extend(ctx.list::<Place>("1", &[])?.into_iter().filter(|r| names_it(&r.reach)).map(|r| (r.name, ReachTarget::Place { place: r.id })));
    found.extend(ctx.list::<Connection>("1", &[])?.into_iter().filter(|r| names_it(&r.reach)).map(|r| (r.name, ReachTarget::Connection { connection: r.id })));
    found.extend(
        ctx.list::<GitAccount>("1", &[])?
            .into_iter()
            .filter(|r| names_it(&r.reach))
            .map(|r| (format!("{}@{}", r.login, r.host), ReachTarget::GitAccount { git_account: r.id })),
    );
    found.extend(ctx.list::<Channel>("1", &[])?.into_iter().filter(|r| names_it(&r.reach)).map(|r| (r.name.clone(), ReachTarget::Channel { channel: r.name })));
    found.extend(ctx.list::<Resource>("1", &[])?.into_iter().filter(|r| names_it(&r.reach)).map(|r| (r.name, ReachTarget::Resource { resource: r.id })));
    found.extend(ctx.list::<Node>("1", &[])?.into_iter().filter(|n| n.vm_reach.as_ref().is_some_and(names_it)).map(|n| (format!("{}'s Isolated VM", n.name), ReachTarget::NodeVm { node: n.id })));
    if let Some(ws) = ctx.get::<Workspace>(WORKSPACE_KEY)? {
        found.extend(ws.sandbox_providers.into_iter().filter(|p| p.reach.as_ref().is_some_and(names_it)).map(|p| (p.name, ReachTarget::SandboxProvider { provider: p.id })));
    }
    found.sort_by(|(a, _), (b, _)| a.cmp(b));
    let mut named = InTheWay::new(ctx)?;
    for (name, target) in found {
        let told = named.told(ctx, &target)?;
        named.add(told, name);
    }
    Ok(named.words_of("resources"))
}

pub(crate) fn compartment_remove(ctx: &mut Ctx, a: &OnCompartment) -> R<Output> {
    let row: Compartment = ctx.need(a.compartment.as_str())?;
    let mut held: Vec<Project> = ctx.list::<Project>("1", &[])?.into_iter().filter(|p| p.compartment.as_ref() == Some(&row.id)).collect();
    held.sort_by(|a, b| a.name.cmp(&b.name));
    let mut projects = InTheWay::new(ctx)?;
    for project in &held {
        projects.project(ctx, project, project.name.clone())?;
    }
    let projects = projects.words_of("projects");
    if !projects.is_empty() {
        return conflict(format!(
            "{} holds {}: move them out first",
            row.name,
            projects.join(", ")
        ));
    }
    let named_by = naming(ctx, &row.id)?;
    if !named_by.is_empty() {
        return conflict(format!(
            "the reach of {} names {}: change it first",
            named_by.join(", "),
            row.name
        ));
    }
    ctx.remove(RowKind::Compartment, row.id.as_str())?;
    // A thing left on its wall (its items moved out before a rewall ran)
    // follows its items.
    super::item::rewall_links(ctx, super::item::Rewall::All)?;
    ctx.emit(
        EventKind::CompartmentRemoved,
        ctx::row_ref(&row),
        json!({ "name": row.name }),
    );
    Ok(Output::Done)
}

pub(crate) fn project_set_compartment(ctx: &mut Ctx, a: &ProjectSetCompartment) -> R<Output> {
    let mut row: Project = ctx.need(a.project.as_str())?;
    if let Some(compartment) = &a.compartment {
        ctx.need::<Compartment>(compartment.as_str())?;
    }
    if row.compartment == a.compartment {
        return Ok(Output::Skipped {
            reason: "it is there already".into(),
        });
    }
    let reading = reads_across_walls(ctx)?;
    row.compartment = a.compartment.clone();
    ctx.put(&mut row)?;
    // Memory's curated documents of it are behind the same wall at once.
    crate::curated::set_project_compartment(ctx.conn, &row.id, row.compartment.as_ref())?;
    let words = match &a.compartment {
        Some(c) => ctx.need::<Compartment>(c.as_str())?.name,
        None => "no compartment".to_owned(),
    };
    let what = format!("Moving {} to {words}", row.name);
    let left = newly_across(ctx, &reading)?;
    if !left.is_empty() {
        return conflict(format!(
            "{what} would leave {} reading through a connection kept for sealed work outside theirs: change or clear them first",
            left.join(", ")
        ));
    }
    settle_project(ctx, &row, &what, &format!("its project moved to {words}"))?;
    // An open ask raised to a Hive thread that no longer sees it (its
    // project, or the asker's, moved behind a sealed wall) is the member's
    // now.
    super::ask::reroute_unseen(ctx)?;
    // Its items may be on another wall now: each link follows.
    super::item::rewall_links(ctx, super::item::Rewall::All)?;
    ctx.emit(
        EventKind::ProjectCompartmentSet,
        ctx::row_ref(&row),
        json!({ "compartment": a.compartment }),
    );
    Ok(Output::Done)
}

/// The routines reading through a connection kept for sealed work their
/// own scope's work is not covered by (`routine::reads_cross_wall`), as
/// the record stands now (#12146 P2-2). A proposal is left out. Weighed
/// before and after a connection's or a line's reach is set, a compartment
/// sealed, or a project moved: a change
/// that would leave a routine newly reading across a wall is refused,
/// naming it ([`newly_across`]), as one leaving out what waits on a
/// resource is. One already across a wall before (the member's own,
/// made so) holds back no other change; its runs are refused all the same
/// (`routine::run_started`).
fn reads_across_walls(ctx: &Ctx) -> R<BTreeSet<RoutineId>> {
    let mut across = BTreeSet::new();
    for routine in ctx.list::<Routine>("1", &[])? {
        // A proposal is weighed against the walls as they are when it is
        // answered (`routine::proposal_answered`), never held to them now.
        if routine.state == RoutineState::Proposed {
            continue;
        }
        let Some(reads) = &routine.reads else { continue };
        let Some(connection) = ctx.get::<Connection>(reads.connection.as_str())? else {
            continue;
        };
        let project = match &routine.scope {
            Scope::Project { project } => Some(project),
            Scope::Workspace => None,
        };
        if super::routine::reads_cross_wall(ctx, &of_work(ctx, project)?, &connection.reach)? {
            across.insert(routine.id);
        }
    }
    Ok(across)
}

/// The routines reading across a wall now that were not (`before`), in
/// words: each by name to whoever is told of it ([`InTheWay`]).
fn newly_across(ctx: &Ctx, before: &BTreeSet<RoutineId>) -> R<Vec<String>> {
    let mut left = InTheWay::new(ctx)?;
    for id in reads_across_walls(ctx)?.difference(before) {
        if let Some(routine) = ctx.get::<Routine>(id.as_str())? {
            left.routine(ctx, &routine)?;
        }
    }
    Ok(left.words_of("routines"))
}

/// What a project's work waits on, or reaches its repositories through,
/// that no longer covers it: its repositories through a Git account, owed
/// work and routines of it waiting on a resource, and its threads' holds
/// and queue entries on a resource ([`resource_strands`]). A thread the
/// refusal answers is named only what it sees ([`InTheWay`]).
fn fixed_of_project(ctx: &Ctx, project: &Project) -> R<Vec<String>> {
    let work = of_work(ctx, Some(&project.id))?;
    let mut left = InTheWay::new(ctx)?;
    let mut accounts = BTreeSet::new();
    for repo in &project.settings.repos {
        let Some(id) = &repo.git_account else { continue };
        if let Some(account) = ctx.get::<GitAccount>(id.as_str())? {
            if !work.covers(&account.reach) && accounts.insert(id.clone()) {
                let target = ReachTarget::GitAccount { git_account: id.clone() };
                let account = left.name_of(ctx, &target, format!("{}@{}", account.login, account.host), "a Git account this thread is not told of")?;
                left.project(ctx, project, format!("repositories through {account}"))?;
            }
        }
    }
    let items = ctx.list::<Item>(
        "project = ?",
        &[rusqlite::types::Value::Text(project.id.to_string())],
    )?;
    for item in items.into_iter().filter(|i| i.state.owed()) {
        if let Some(name) = first_out_of_reach(ctx, &work, item.waits_on.iter().map(|w| &w.on))? {
            let name = name_told(ctx, &left, name)?;
            left.item(ctx, &item, format!("{} ({}) waiting on {name}", item.title, item.id))?;
        }
        if let Some(target) = &item.target {
            if !super::targets::target_reaches(ctx, Some(&project.id), target)? {
                left.item(ctx, &item, format!("target for {} ({})", item.title, item.id))?;
            }
        }
    }
    // Where its threads and its roles' threads run: an Isolated VM or a
    // sandbox provider whose reach no longer covers it. (Its discussion
    // target is passed over when it cannot take a thread, and cleared when
    // it is gone: `targets::discussion_target`.)
    let off = |t: &Option<pill_proto::targets::ExecTarget>| -> R<bool> {
        match t {
            Some(t) => Ok(!super::targets::target_reaches(ctx, Some(&project.id), t)?),
            None => Ok(false),
        }
    };
    if off(&project.target)? {
        left.project(ctx, project, "target for its threads".to_owned())?;
    }
    for role in ctx.list::<Role>("1", &[])? {
        if matches!(&role.scope, Scope::Project { project: p } if p == &project.id) && off(&role.target)? {
            let seen = left.sees(|viewer| viewer.sees_role(ctx, &role))?;
            left.add(seen, format!("role {}'s target", role.name));
        }
    }
    for routine in ctx.list::<Routine>("1", &[])? {
        if !matches!(&routine.scope, Scope::Project { project: p } if p == &project.id) {
            continue;
        }
        if let Some(name) = first_out_of_reach(ctx, &work, routine.waits_on.iter().map(|w| &w.on))? {
            let name = name_told(ctx, &left, name)?;
            let seen = left.sees(|viewer| viewer.sees_routine(ctx, &routine))?;
            left.add(seen, format!("the routine {} ({}) waiting on {name}", routine.name, routine.id));
        }
    }
    // The project's threads and their jobs holding a resource, or waiting
    // for one in the queue, that no longer reaches them.
    strand_resources(ctx, Among::Project(&project.id), &mut left)?;
    Ok(left.words())
}

/// The name of a resource waited on, out of the work's reach
/// ([`first_out_of_reach`]), as the reader is told it.
fn name_told(ctx: &Ctx, left: &InTheWay, (target, name): (ReachTarget, String)) -> R<String> {
    left.name_of(ctx, &target, name, RESOURCE_UNTOLD)
}

/// A resource, to a thread not told of it.
const RESOURCE_UNTOLD: &str = "a resource this thread is not told of";

/// The threads (and their jobs) among `which` holding a resource, or
/// waiting for one in the queue, that no longer reaches them, as the record
/// stands now, in words. A change that would leave any is refused, never
/// left to strand a hold or a wait across a wall. A thread the refusal
/// answers is named only those it sees ([`InTheWay`]), and only a resource
/// it is told of.
pub(crate) fn resource_strands(ctx: &Ctx, which: Among) -> R<Vec<String>> {
    let mut left = InTheWay::new(ctx)?;
    strand_resources(ctx, which, &mut left)?;
    Ok(left.words())
}

/// [`resource_strands`], each added to what else stands in the way.
fn strand_resources(ctx: &Ctx, which: Among, left: &mut InTheWay) -> R<()> {
    for resource in ctx.list::<Resource>("1", &[])? {
        for runner in resource_runners(ctx, &resource.id)? {
            let Some((words, thread, reaching)) = runner_reaching(ctx, &runner)? else {
                continue;
            };
            if !runner_among(ctx, &runner, which)? || reaching.covers(&resource.reach) {
                continue;
            }
            let holds = resource.holders.iter().any(|h| h.by == runner);
            let what = left.name_of(ctx, &ReachTarget::Resource { resource: resource.id.clone() }, resource.name.clone(), RESOURCE_UNTOLD)?;
            left.thread(ctx, &thread, format!("{words} {} {what}", if holds { "holding" } else { "waiting for" }))?;
        }
    }
    Ok(())
}

/// Whether a thread or a job (by its thread) is among `which`.
fn runner_among(ctx: &Ctx, runner: &Runner, which: Among) -> R<bool> {
    let thread = match runner {
        Runner::Thread { thread } => thread.clone(),
        Runner::Job { job } => match ctx.get::<Job>(job.as_str())? {
            Some(row) => row.thread,
            None => return Ok(false),
        },
    };
    match ctx.get::<Thread>(thread.as_str())? {
        Some(row) => among(ctx, &row, which),
        None => Ok(false),
    }
}

/// The first resource waited on that no longer covers the work, and its name.
/// A wait on one since removed holds nothing in or out of reach (a record
/// from before removals took such waits off may still hold one).
fn first_out_of_reach<'a>(ctx: &Ctx, work: &Reaching, waits: impl Iterator<Item = &'a WaitOn>) -> R<Option<(ReachTarget, String)>> {
    for on in waits {
        let target = match on {
            WaitOn::Needs { of } => target_of(of),
            WaitOn::Capacity { of: Capacity::Resource { resource } } => Some(ReachTarget::Resource { resource: resource.clone() }),
            WaitOn::Capacity { of: Capacity::Place { place } } => Some(ReachTarget::Place { place: place.clone() }),
            WaitOn::Capacity { of: Capacity::Account { account } } => Some(ReachTarget::Account { account: account.clone() }),
            _ => None,
        };
        if let Some(target) = target {
            let Some(reach) = reach_if_there(ctx, &target)? else {
                continue;
            };
            if !work.covers(&reach) {
                let (name, _) = reach_of(ctx, &target)?;
                return Ok(Some((target, name)));
            }
        }
    }
    Ok(None)
}

/// The resource a wait needs, where it has a reach.
pub(crate) fn target_of(needs: &Needs) -> Option<ReachTarget> {
    match needs {
        Needs::Account { account } => Some(ReachTarget::Account {
            account: account.clone(),
        }),
        Needs::Place { place } => Some(ReachTarget::Place {
            place: place.clone(),
        }),
        Needs::Connection { connection } => Some(ReachTarget::Connection {
            connection: connection.clone(),
        }),
        Needs::GitAccount { git_account } => Some(ReachTarget::GitAccount {
            git_account: git_account.clone(),
        }),
        Needs::Channel { channel } => Some(ReachTarget::Channel {
            channel: channel.clone(),
        }),
        Needs::Provider { .. } => None,
    }
}

/// A project's places for threads, or for jobs: each must reach the
/// project. The hub has no reach of its own (it takes no
/// thread), so only a node is held to it.
pub(crate) fn places_reach(ctx: &Ctx, project: &ProjectId, places: &[PlaceSwitch]) -> R<()> {
    let work = of_work(ctx, Some(project))?;
    for switch in places {
        let place: Place = ctx.need(switch.place.as_str())?;
        if place.kind.takes_threads() && !work.covers(&place.reach) {
            return invalid(format!(
                "{} does not reach {}: set who may use it first",
                place.name,
                where_words(ctx, &work.own)?
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::plain::fleet::{self, Fleet, MISSING};
    use super::*;
    use crate::ctx::Stop;

    fn refused<T>(out: R<T>) -> Option<Rejected> {
        match out {
            Ok(_) => None,
            Err(Stop::No(why)) => Some(why),
            Err(_) => panic!("the store reads"),
        }
    }

    /// The reach of an Isolated VM is read, by itself and with no check in
    /// front of it, only for a thread told of the VM: every other machine
    /// (revoked, a provider's sandbox, another project's Agent-Managed
    /// server, one kept for other work) is refused as one that is not there,
    /// by its id alone. The member, the hub and a thread told of it are told
    /// why.
    #[test]
    fn an_isolated_vms_reach_is_refused_by_name_only_to_whoever_is_told_of_it() {
        let Fleet { mut store, member, askers, machines, blank, .. } = Fleet::new();
        store
            .in_test_ctx(Actor::Hub, |ctx| {
                fleet::dress(ctx, &askers, &machines, &blank)?;
                let why = |name: &str| match name {
                    "Retired" => Some("Retired is revoked"),
                    "Cloud link" => Some("Cloud link is a provider's sandbox: it has no Isolated VM of its own"),
                    "Rented server" => Some("Rented server is an Agent-Managed server: it runs no Isolated VM for Pill"),
                    _ => None,
                };
                let everyone = askers.iter().map(|a| (a.name, &a.actor)).chain([("the member", &member), ("the hub", &Actor::Hub)]);
                for (who, actor) in everyone {
                    ctx.actor = actor.clone();
                    for (name, id) in machines.iter().map(|m| (m.name, m.id.as_str())).chain([("one not there", MISSING)]) {
                        let target = ReachTarget::NodeVm { node: id.parse().unwrap() };
                        let there = id != MISSING;
                        let told = there && (!matches!(actor, Actor::Thread { .. }) || machines.iter().any(|m| m.name == name && m.told(true, who)));
                        let expected = if told { why(name).map(|why| Rejected::Invalid { reason: why.into() }) } else { Some(Rejected::NotFound { row: RowRef::new(RowKind::Node, id) }) };
                        assert_eq!(refused(reach_of(ctx, &target)), expected, "{who}: {name}, read");
                        assert_eq!(refused(own_reach(ctx, &target)), expected, "{who}: {name}, its own");
                        let kept = ctx.get::<Node>(id)?.and_then(|node| node.vm_reach);
                        assert_eq!(refused(put_own_reach(ctx, &target, kept)), expected, "{who}: {name}, set");
                    }
                }
                // Office alone is told why of its own server.
                assert!(machines.iter().any(|m| m.name == "Rented server" && m.told(true, "Office")), "the premise");
                Ok(())
            })
            .unwrap();
    }

    /// A sandbox provider that is not there and one kept from the thread are
    /// refused alike; the member is told there is none.
    #[test]
    fn a_sandbox_provider_kept_from_a_thread_is_refused_as_one_that_is_not_there() {
        let mut fleet = Fleet::new();
        fleet.member_sends("sandbox_provider.add", json!({ "kind": "custom", "plugin": "/opt/kept", "name": "Client lab", "fields": {} }));
        let kept = fleet.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers[0].id.clone();
        let only = |name: &str| Reach { projects: ProjectReach::Only { projects: vec![fleet.project(name)] }, ..Reach::nowhere() };
        let (reach, wanted) = (only("Client A"), only("Launch"));
        let set = |id: &str, reach: &Reach| json!({ "target": { "kind": "sandbox_provider", "provider": id }, "reach": reach, "force": true });
        fleet.member_sends("reach.set", set(kept.as_str(), &reach));
        let gone = "sbx_01JD0000000000000000000099";
        let (launch, member) = (fleet.asker("Launch"), fleet.member.clone());
        for on_his_word in [false, true] {
            if on_his_word {
                fleet.his_turn(&launch, "Sort the providers out");
            }
            for id in [kept.as_str(), gone] {
                let why = fleet.send(&launch, "reach.set", set(id, &wanted)).unwrap_err();
                assert_eq!(why, Rejected::NotFound { row: RowRef::new(RowKind::Workspace, WORKSPACE_KEY) }, "{id}, on his word {on_his_word}");
            }
        }
        let none = Rejected::Invalid { reason: "no such sandbox provider".into() };
        assert_eq!(fleet.send(&member, "reach.set", set(gone, &wanted)).unwrap_err(), none);
        // By itself too, with no check in front of it.
        fleet
            .store
            .in_test_ctx(Actor::Hub, |ctx| {
                let target = ReachTarget::SandboxProvider { provider: gone.parse().unwrap() };
                for (actor, why) in [(&launch, Rejected::NotFound { row: target.row() }), (&member, none.clone())] {
                    ctx.actor = actor.clone();
                    assert_eq!(refused(reach_of(ctx, &target)), Some(why.clone()), "{actor:?}, read");
                    assert_eq!(refused(own_reach(ctx, &target)), Some(why.clone()), "{actor:?}, its own");
                    assert_eq!(refused(put_own_reach(ctx, &target, None)), Some(why), "{actor:?}, set");
                }
                Ok(())
            })
            .unwrap();
    }

    /// Puts `target` to use for `who`'s work, as `how` says, each use named so
    /// that what is said of it holds `who`.
    fn put_to_use(fleet: &mut Fleet, target: &ReachTarget, how: &str, who: &str) {
        let (project, thread) = (fleet.project(who), fleet.asker(who).thread().unwrap().clone());
        let at = match target {
            ReachTarget::SandboxProvider { provider } => format!("sandbox:{provider}"),
            ReachTarget::Place { .. } => format!("vm:{}", fleet.machine("Studio")),
            _ => String::new(),
        };
        let needs = match target {
            ReachTarget::Place { place } => json!({ "kind": "needs", "of": { "kind": "place", "place": place } }),
            ReachTarget::Resource { resource } => json!({ "kind": "capacity", "of": { "kind": "resource", "resource": resource } }),
            _ => json!(null),
        };
        let switched = |place: &ReachTarget| match place {
            ReachTarget::Place { place } => json!([{ "place": place, "on": true }]),
            other => panic!("{other:?}"),
        };
        match how {
            "its threads" => drop(fleet.member_sends("project.set_target", json!({ "project": project, "target": at }))),
            "its discussions" => drop(fleet.member_sends("project.set_discussion_target", json!({ "project": project, "target": at }))),
            "a role" => drop(fleet.made("role.create", json!({ "scope": { "kind": "project", "project": project }, "name": format!("{who} builder"), "target": at }))),
            "a task there" => drop(fleet.member_sends("item.file", json!({ "project": project, "title": format!("{who} figures"), "target": at }))),
            "a thread there" => {
                fleet.member_sends("thread.rename", json!({ "thread": thread, "title": format!("{who} talks") }));
                fleet.member_sends("thread.set_target", json!({ "thread": thread, "target": at }));
            }
            "a task waiting" => drop(fleet.member_sends("item.file", json!({ "project": project, "title": format!("{who} figures"), "waits_on": [{ "on": needs }] }))),
            "a routine waiting" => {
                let does = json!({ "kind": "script", "script": { "kind": "argv", "program": "sweep" } });
                let id = fleet.made("routine.create", json!({ "scope": { "kind": "project", "project": project }, "name": format!("{who} sweep"), "when": { "kind": "manual" }, "does": does }));
                fleet.member_sends("wait.add", json!({ "waiter": { "kind": "routine", "routine": id }, "on": needs }));
            }
            "its places" => drop(fleet.member_sends("project.set_places", json!({ "project": project, "threads": switched(target) }))),
            "its jobs' places" => drop(fleet.member_sends("project.set_places", json!({ "project": project, "jobs": switched(target) }))),
            "a thread pinned" => {
                let ReachTarget::Place { place } = target else { panic!("{target:?}") };
                fleet.member_sends("thread.rename", json!({ "thread": thread, "title": format!("{who} talks") }));
                fleet.member_sends("thread.pin_place", json!({ "thread": thread, "place": place }));
            }
            "a thread holding" => {
                let ReachTarget::Resource { resource } = target else { panic!("{target:?}") };
                fleet.member_sends("thread.rename", json!({ "thread": thread, "title": format!("{who} talks") }));
                fleet.member_sends("resource.take", json!({ "resource": resource, "by": { "kind": "thread", "thread": thread } }));
            }
            other => panic!("{other}"),
        }
    }

    /// A provider that serves every work, Studio's place (its machine's
    /// Isolated VM on, following it) or a resource, the last two kept for
    /// every project here by name.
    fn shared(fleet: &mut Fleet, kind: &str) -> ReachTarget {
        let everyone = Reach { projects: ProjectReach::Only { projects: ["Launch", "Office", "Client A", "Client B"].map(|name| fleet.project(name)).into() }, ..Reach::nowhere() };
        match kind {
            "provider" => {
                fleet.member_sends("sandbox_provider.add", json!({ "kind": "custom", "plugin": "/opt/shared", "name": "Shared lab", "fields": {} }));
                let provider = fleet.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers[0].id.clone();
                ReachTarget::SandboxProvider { provider }
            }
            "place" => {
                let studio = fleet.machine("Studio");
                fleet.send(&Actor::Hub, "hub.node_vm_reported", json!({ "node": studio, "report": { "available": true } })).unwrap();
                fleet.member_sends("node.vm_configure", json!({ "node": studio, "enabled": true }));
                fleet.keep(&studio, &everyone);
                ReachTarget::Place { place: fleet.store.all::<Place>().unwrap().into_iter().find(|p| p.node.as_ref() == Some(&studio)).unwrap().id }
            }
            "resource" => {
                let id = fleet.made("resource.add", json!({ "name": "Label printer", "at_once": 8, "reach": everyone }));
                ReachTarget::Resource { resource: id.parse().unwrap() }
            }
            other => panic!("{other}"),
        }
    }

    /// A narrower reach refused for the work it would leave out, sent by a
    /// thread: on the member's direct word, on the turn they started, or
    /// reaching the reducer as the thread, it is told of the uses it sees by
    /// name, and of any other only that there are some: not what they are,
    /// nor how many, nor by an id. The member is told of each.
    #[test]
    fn a_reach_refused_names_to_a_thread_only_the_uses_it_sees() {
        const UNSEEN: &str = "work this thread is not told of";
        let cases = [
            ("provider", ["its threads", "its discussions", "a role", "a task there", "a thread there"].as_slice()),
            ("place", &["its threads", "its discussions", "a role", "a task there", "a thread there", "a task waiting", "a routine waiting", "its places", "its jobs' places", "a thread pinned"]),
            ("resource", &["a task waiting", "a thread holding"]),
        ];
        for (kind, hows) in cases {
            for how in hows {
                // What `users`' uses are refused with: to the thread, the
                // same each way it is sent, and to the member.
                let refusals = |users: &[&str]| -> (Rejected, Rejected) {
                    let at = format!("{kind}, {how}, by {users:?}");
                    let mut fleet = Fleet::new();
                    let target = shared(&mut fleet, kind);
                    for who in users {
                        put_to_use(&mut fleet, &target, how, who);
                    }
                    let launch = fleet.asker("Launch");
                    let thread = launch.thread().unwrap().clone();
                    let reach = Reach { projects: ProjectReach::Only { projects: vec![fleet.project("Launch")] }, ..Reach::nowhere() };
                    let set = ReachSet { inherit: false, target, reach: Some(reach), force: false };
                    let mut to_thread = Vec::new();
                    for (actor, in_turn) in [(launch.clone(), false), (fleet.member.clone(), true)] {
                        fleet
                            .store
                            .in_test_ctx(actor, |ctx| {
                                ctx.in_turn = in_turn.then(|| thread.clone());
                                to_thread.push(refused(reach_set(ctx, &set)).unwrap_or_else(|| panic!("{at}: narrowed")));
                                Ok(())
                            })
                            .unwrap();
                    }
                    let args = serde_json::to_value(&set).unwrap();
                    fleet.his_turn(&launch, "Keep it for us");
                    let on_his_word = fleet.send(&launch, "reach.set", args.clone()).expect_err(&at);
                    assert!(to_thread.iter().all(|why| *why == on_his_word), "{at}: {on_his_word:?}, and {to_thread:?}");
                    let member = fleet.member.clone();
                    (on_his_word, fleet.send(&member, "reach.set", args).expect_err(&at))
                };
                let at = format!("{kind}, {how}");
                let (sealed, whole) = refusals(&["Client A"]);
                let said = serde_json::to_string(&sealed).unwrap();
                assert!(said.contains(UNSEEN) && !said.contains("Client A"), "{at}: {said}");
                assert!(["prj_", "rol_", "itm_", "rtn_", "thr_"].iter().all(|id| !said.contains(id)), "{at}: {said}");
                assert!(whole.to_string().contains("Client A") && !whole.to_string().contains(UNSEEN), "{at}, to the member: {whole}");
                // How many there are is not told.
                assert_eq!(refusals(&["Client A", "Client B"]).0, sealed, "{at}");

                let (mixed, whole) = refusals(&["Client A", "Office"]);
                let said = serde_json::to_string(&mixed).unwrap();
                assert!(said.contains("Office") && said.contains(&format!("other {UNSEEN}")) && !said.contains("Client A"), "{at}: {said}");
                assert!(["Office", "Client A"].iter().all(|who| whole.to_string().contains(who)), "{at}, to the member: {whole}");
                if let Rejected::Stranded { threads, .. } = &mixed {
                    assert_eq!(threads.len(), 1, "{at}: {mixed:?}");
                }
                // All of it seen, it is told whole.
                let (seen, whole) = refusals(&["Office"]);
                assert!(seen == whole && seen.to_string().contains("Office"), "{at}: {seen:?}, and {whole:?}");
            }
        }
    }

    /// A narrower reach refused for the routine it would leave reading across
    /// a wall (#12146 P2-2): another sealed project's is said to a thread
    /// only as one it is not told of, whether the command is its own or the
    /// member's on its turn; the member, answered directly, is told which.
    #[test]
    fn a_reading_routine_left_across_a_wall_is_named_only_to_whoever_sees_it() {
        let mut fleet = Fleet::new();
        let (a, b) = (fleet.project("Client A"), fleet.project("Client B"));
        let only = |projects: Vec<ProjectId>| Reach { projects: ProjectReach::Only { projects }, ..Reach::nowhere() };
        let reader = json!({ "name": "Shared inbox", "runs_on": { "on": "kind", "kind": "any" }, "reader": "print(1)", "declares": { "reads": [{ "what": "inbox" }] }, "reach": only(vec![a.clone(), b.clone()]) });
        let connection = fleet.made("connection.make", reader);
        let routine = fleet.made(
            "routine.create",
            json!({ "scope": { "kind": "project", "project": b }, "name": "Client B sweep", "reads": { "connection": connection, "what": "inbox" }, "when": { "kind": "manual" }, "does": { "kind": "file" } }),
        );
        let set = ReachSet { inherit: false, target: ReachTarget::Connection { connection: connection.parse().unwrap() }, reach: Some(only(vec![a])), force: true };
        let (client_a, member) = (fleet.asker("Client A"), fleet.member.clone());
        let thread = client_a.thread().unwrap().clone();
        for (actor, in_turn, told) in [(client_a, None, false), (member.clone(), Some(thread), false), (member, None, true)] {
            fleet
                .store
                .in_test_ctx(actor.clone(), |ctx| {
                    ctx.in_turn = in_turn.clone();
                    let why = refused(reach_set(ctx, &set)).unwrap_or_else(|| panic!("{actor:?}, {in_turn:?}: narrowed")).to_string();
                    assert_eq!(why.contains("Client B sweep") && why.contains(&routine), told, "{actor:?}, {in_turn:?}: {why}");
                    assert_eq!(why.contains("Client B") || why.contains("rtn_"), told, "{actor:?}, {in_turn:?}: {why}");
                    assert_eq!(why.contains("routines this thread is not told of"), !told, "{actor:?}, {in_turn:?}: {why}");
                    Ok(())
                })
                .unwrap();
        }
    }

    /// The machine a place is on is named to a thread only where it is told
    /// of the machine, though it is told of the place: another open project's
    /// place names its machine's Isolated VM to that project's own thread
    /// alone, and to the member.
    #[test]
    fn a_place_refused_a_reach_names_its_machine_only_to_whoever_is_told_of_it() {
        for (who, told) in [("Launch", false), ("Office", true)] {
            let mut fleet = Fleet::new();
            let target = shared(&mut fleet, "place");
            let studio = fleet.machine("Studio");
            fleet.member_sends("node.rename", json!({ "node": studio, "name": "SECRET box" }));
            let ReachTarget::Place { place } = &target else { panic!("{target:?}") };
            fleet.member_sends("place.update", json!({ "place": place, "name": "Studio" }));
            fleet.keep(&studio, &Reach { projects: ProjectReach::Only { projects: vec![fleet.project("Office")] }, ..Reach::nowhere() });
            put_to_use(&mut fleet, &target, "a task there", "Office");
            let args = json!({ "target": target, "reach": Reach::nowhere(), "force": true });
            let asker = fleet.asker(who);
            fleet.his_turn(&asker, "Keep it for nobody");
            let why = fleet.send(&asker, "reach.set", args.clone()).unwrap_err().to_string();
            assert_eq!(why.contains("SECRET box's Isolated VM is used by"), told, "{who}: {why}");
            assert_eq!(why.contains("its machine's Isolated VM is used by where Office figures"), !told, "{who}: {why}");
            let member = fleet.member.clone();
            let why = fleet.send(&member, "reach.set", args).unwrap_err().to_string();
            assert!(why.contains("SECRET box's Isolated VM is used by"), "{why}");
        }
    }

    /// A thread moved off a machine's Isolated VM by a reach another forced is
    /// said why, in the history, by no name the one who forced it is not told.
    #[test]
    fn a_reach_forced_past_a_thread_says_why_by_no_name_the_sender_is_not_told() {
        let mut fleet = Fleet::new();
        let target = shared(&mut fleet, "place");
        let studio = fleet.machine("Studio");
        fleet.member_sends("node.rename", json!({ "node": studio, "name": "SECRET box" }));
        fleet.keep(&studio, &Reach { projects: ProjectReach::Only { projects: vec![fleet.project("Office")] }, ..Reach::nowhere() });
        // Cleared, it is kept as strictly: in the Isolated VM its project runs in.
        let mac = fleet.machine("Office mac");
        fleet.send(&Actor::Hub, "hub.node_vm_reported", json!({ "node": mac, "report": { "available": true } })).unwrap();
        fleet.member_sends("node.vm_configure", json!({ "node": mac, "enabled": true }));
        fleet.member_sends("project.set_target", json!({ "project": fleet.project("Office"), "target": format!("vm:{mac}") }));
        put_to_use(&mut fleet, &target, "a thread there", "Office");
        let (launch, member) = (fleet.asker("Launch").thread().unwrap().clone(), fleet.member.clone());
        let set = ReachSet { inherit: false, target, reach: Some(Reach::nowhere()), force: true };
        for (in_turn, told) in [(Some(launch), false), (None, true)] {
            fleet
                .store
                .in_test_ctx(member.clone(), |ctx| {
                    ctx.in_turn = in_turn;
                    reach_set(ctx, &set)?;
                    let why: Vec<&str> = ctx.events.iter().filter(|e| e.kind == EventKind::ThreadTargetSet).filter_map(|e| e.detail["why"].as_str()).collect();
                    assert!(!why.is_empty() && why.iter().all(|why| why.contains("SECRET box") == told), "told {told}: {why:?}");
                    Ok(())
                })
                .unwrap();
        }
    }

    /// What keeps a thread from moving, held by a thread under it, is named to
    /// whoever reads the refusal by its sight: the resource too.
    #[test]
    fn a_hold_across_a_wall_is_named_only_to_whoever_sees_it() {
        let mut fleet = Fleet::new();
        let kept = Reach { projects: ProjectReach::Only { projects: vec![fleet.project("Client A")] }, ..Reach::nowhere() };
        let id = fleet.made("resource.add", json!({ "name": "SECRET press", "at_once": 1, "reach": Reach::everywhere() }));
        let (office, launch) = (fleet.asker("Office"), fleet.asker("Launch"));
        fleet.member_sends("resource.take", json!({ "resource": id, "by": { "kind": "thread", "thread": office.thread().unwrap() } }));
        let (client_a, member) = (fleet.asker("Client A"), fleet.member.clone());
        fleet
            .store
            .in_test_ctx(Actor::Hub, |ctx| {
                let mut row: Resource = ctx.need(&id)?;
                row.reach = kept.clone();
                ctx.put(&mut row)?;
                for (actor, thread, press) in [(&member, true, true), (&launch, true, false), (&client_a, false, true)] {
                    ctx.actor = actor.clone();
                    let left = resource_strands(ctx, Among::All)?.join(", ");
                    assert_eq!(left.contains(office.thread().unwrap().as_str()), thread, "{actor:?}: {left}");
                    assert_eq!(left.contains("SECRET press"), thread && press, "{actor:?}: {left}");
                    assert_eq!(left == "work this thread is not told of", !thread, "{actor:?}: {left}");
                }
                Ok(())
            })
            .unwrap();
    }
}
