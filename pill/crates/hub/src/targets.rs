//! Where a turn runs when its thread, its project or the workspace names a
//! target (`docs/microvm.md`), and the `places.targets` read.
//!
//! A target picks the node for a thread's first turn; after it, an
//! inherited target's kind (on the machine, or in its Isolated VM) applies
//! on the node the thread lives on, while the thread's own target moves it
//! to another machine or a cloud sandbox, its conversation carried by the
//! hub (Thread Mobility). A turn that cannot run where its target says
//! waits, with the reason, and fails with it if nothing changes in time.

use pill_proto::targets::{effective_for_bound, is_vm_target, machine_reaches, pool_refused, Bound, ExecTarget, Places, VM_CONFINED};
use pill_proto::vm::{effective_network, Isolation, MicroVm, VmNetwork};
use pill_proto::*;
use pill_record::{RecordStore, SqliteStore, StoreError};
use serde_json::{json, Value};

use crate::record::Record;

/// What a turn's target is read from, taken from the record when the turn
/// is dispatched.
#[derive(Clone, Debug)]
pub struct Placing {
    pub thread: ThreadId,
    pub title: String,
    pub target: ExecTarget,
    /// How its VM reaches the network as the thread, else its project,
    /// says. None: the node's default. Only ever narrows the node's.
    pub network: Option<VmNetwork>,
    pub reaching: Reaching,
    pub providers: Vec<SandboxProvider>,
    pub nodes: Vec<Node>,
    pub places: Vec<Place>,
    pub local: Option<NodeId>,
    /// `target` is the thread's own (`thread.set_target`), never one it
    /// inherits nor a contact's pin: where it names another machine or a
    /// sandbox, the thread moves there with what it carries, rather than
    /// stay on the machine it lives on ([`place`]).
    pub own: bool,
    /// Where `target` is set, for a refusal to say where to change it
    /// (fail loudly: a gone target is kept, never moved by itself). None:
    /// none says it (the machine the thread lives on keeps it there).
    pub set_at: Option<SetAt>,
    /// It is a contact's conversation whose contact, as it reads now, runs
    /// only in an isolated VM or sandbox
    /// (`Contact::requires_isolated_runtime`; one gone is held so): never
    /// placed on a machine directly, whatever its pin says.
    pub contact_requires_isolation: bool,
}

/// Why a contact's turn that must be isolated is refused where it would run.
fn not_isolated(p: &Placing) -> Unplaced {
    Unplaced::lasting(pill_record::CONTACT_NOT_ISOLATED).at(p.set_at)
}

/// Whether `row` is a contact's conversation held to an isolated VM or
/// sandbox ([`Placing::contact_requires_isolation`]).
pub fn requires_isolation(store: &SqliteStore, row: &Thread) -> Result<bool, StoreError> {
    let Some(tag) = row.assistant.as_ref().filter(|_| row.contact_conversation()) else { return Ok(false) };
    Ok(store.find::<Contact>(tag.contact_id.as_str())?.is_none_or(|contact| contact.requires_isolated_runtime()))
}

/// Whether `row`'s harness may be up where its contact may run no more: a
/// contact's whose session is not known to have been launched isolated
/// ([`Thread::session_isolated`]), and who runs only isolated, is blocked or
/// is gone. Whatever they are set to run on now.
pub fn session_exposed(store: &SqliteStore, row: &Thread) -> Result<bool, StoreError> {
    let Some(tag) = row.assistant.as_ref().filter(|_| row.contact_conversation() && !row.session_isolated) else { return Ok(false) };
    Ok(store.find::<Contact>(tag.contact_id.as_str())?.is_none_or(|contact| contact.requires_isolated_runtime() || contact.tier() == Tier::Blocked))
}

/// Whether the record's gate refusing a turn lasts, tried again only once
/// where it may run changes: on the machine its thread lives on
/// (`lives_on`), or anywhere at all for a contact's set to run nowhere they
/// may, until that or their access changes. Said by no target
/// ([`placing`] gives none for one set to run nowhere).
pub fn refusal_lasts(gate: &pill_record::PlacementGate, lives_on: bool) -> bool {
    lives_on || gate.not_isolated.is_some()
}

/// Whether a sandbox made by `provider` keeps what runs in it isolated, as
/// the workspace has that provider now.
pub fn sandbox_isolates(providers: &[SandboxProvider], provider: Option<&SandboxProviderId>) -> bool {
    provider.is_some_and(|id| providers.iter().any(|p| &p.id == id && p.supports_isolated_threads()))
}

/// Where the target a turn is placed by is set ([`Placing::set_at`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetAt {
    /// The thread's own (`thread.set_target`), or its task's one-off target
    /// it was started with.
    Thread,
    /// Its role's (`Role::target`).
    Role,
    /// Its project's.
    Project,
    /// Where new runs start (the workspace's default).
    Workspace,
    /// Where its contact is set to run.
    Contact,
}

impl SetAt {
    fn says(self) -> &'static str {
        match self {
            SetAt::Thread => "this thread's own target",
            SetAt::Role => "its role's target",
            SetAt::Project => "its project's target",
            SetAt::Workspace => "where new runs start",
            SetAt::Contact => "where its contact runs",
        }
    }

    /// Which of a thread's targets `target` is read from: its own, else the
    /// first of its role's, its project's and the workspace's that names it.
    fn of(target: &ExecTarget, own: Option<&ExecTarget>, role: Option<&ExecTarget>, project: Option<&ExecTarget>, workspace: Option<&ExecTarget>) -> Option<SetAt> {
        if own.is_some() {
            return (own == Some(target)).then_some(SetAt::Thread);
        }
        [(role, SetAt::Role), (project, SetAt::Project), (workspace, SetAt::Workspace)].into_iter().find(|(set, _)| *set == Some(target)).map(|(_, at)| at)
    }
}

/// Where a thread runs, given its project's target and the workspace's
/// (`Where new runs start`): its own, else its role's (`Role::target`),
/// else its project's, else the workspace's. Read so by placing a turn,
/// consults, file writes and `Jobs::start` (whether a job's order goes out
/// marked isolated), as the record reads it when it takes a job (sandbox
/// listing reads [`effective_named`]).
///
/// A thread that lives on a machine already and names no target of its own
/// stays on that machine when what it inherits is a cloud sandbox it cannot
/// run in (`targets::effective_for_bound`): a role, a project or the
/// workspace moved to a sandbox never strands it. One that lives in a
/// cloud sandbox of its own (`Thread::sandbox_provider`) stays in one when
/// what it inherits moves to a machine or a VM, following any sandbox it
/// inherits instead: only its own target moves it. A contact's conversation
/// is never so: it runs only where its contact is set to run ([`pinned`]).
pub fn effective_of(store: &SqliteStore, row: &Thread, project: Option<&ExecTarget>, workspace: Option<&ExecTarget>) -> Result<Option<ExecTarget>, StoreError> {
    let role = role_target(store, row)?;
    effective_given(store, row, role.as_ref(), project, workspace)
}

/// The target a thread's role names for its threads, if it names one.
fn role_target(store: &SqliteStore, row: &Thread) -> Result<Option<ExecTarget>, StoreError> {
    Ok(match &row.role {
        Some(role) => store.find::<Role>(role.as_str())?.and_then(|role| role.target),
        None => None,
    })
}

/// [`effective_of`] with its role's target read already.
fn effective_given(store: &SqliteStore, row: &Thread, role: Option<&ExecTarget>, project: Option<&ExecTarget>, workspace: Option<&ExecTarget>) -> Result<Option<ExecTarget>, StoreError> {
    let lives = bound_on(row.target.as_ref(), row.node.as_ref(), row.sandbox_provider.as_ref(), row.assistant.as_ref(), row.runs_at.as_ref());
    let node_sandbox = match lives {
        Some(Lives::Node(node)) => store.find::<Node>(node.as_str())?.and_then(|n| n.sandbox),
        _ => None,
    };
    let bound = lives.map(|lives| match lives {
        Lives::Node(node) => Bound::Node { node, sandbox: node_sandbox.as_ref() },
        Lives::Sandbox(provider) => Bound::Sandbox { provider },
    });
    Ok(effective_for_bound(row.target.as_ref(), role, project, workspace, bound))
}

/// What a thread's targets name, read as [`effective_of`] reads them but
/// without the machine it lives on: its own, else its role's, else its
/// project's, else the workspace's. For a read that picks a provider by
/// the work's target (`sandboxes.list`), where the machine a thread stays
/// on names none.
pub fn effective_named(store: &SqliteStore, row: &Thread, project: Option<&ExecTarget>, workspace: Option<&ExecTarget>) -> Result<Option<ExecTarget>, StoreError> {
    let role = match &row.role {
        Some(role) => store.find::<Role>(role.as_str())?.and_then(|role| role.target),
        None => None,
    };
    Ok(pill_proto::targets::effective_for_role(row.target.as_ref(), role.as_ref(), project, workspace))
}

/// A thread's target, if it, its role, its project or the workspace names
/// one.
pub fn placing(store: &SqliteStore, row: &Thread) -> Result<Option<Placing>, StoreError> {
    let workspace = store.find::<Workspace>(WORKSPACE_KEY)?;
    let project = match &row.project {
        Some(p) => store.find::<Project>(p.as_str())?,
        None => None,
    };
    let own = pinned(row).is_none() && row.target.is_some();
    let project_target = project.as_ref().and_then(|p| p.target.as_ref());
    let workspace_target = workspace.as_ref().and_then(|w| w.default_target.as_ref());
    let contact_requires_isolation = requires_isolation(store, row)?;
    // Read once: what it runs at, and where that is set.
    let (target, set_at) = match pinned(row) {
        // A place pin names no target of its own: the record keeps the turn
        // to that place. For a contact that must be isolated the place is
        // the machine it is on, so the turn is refused as one there. A pin
        // that names no machine either is refused by the record's gate
        // (`PlacementGate::not_isolated`).
        Some(None) if contact_requires_isolation => {
            let on = match &row.runs_at {
                Some(RunsAt::Place(place)) => store.find::<Place>(place.as_str())?.and_then(|place| place.node),
                _ => None,
            };
            (on.map(|node| ExecTarget::Node { node }), Some(SetAt::Contact))
        }
        Some(pin) => (pin, Some(SetAt::Contact)),
        None => {
            let role = role_target(store, row)?;
            let target = effective_given(store, row, role.as_ref(), project_target, workspace_target)?;
            let set_at = target.as_ref().and_then(|t| SetAt::of(t, row.target.as_ref(), role.as_ref(), project_target, workspace_target));
            (target, set_at)
        }
    };
    let Some(target) = target else {
        return Ok(None);
    };
    Ok(Some(Placing {
        thread: row.id.clone(),
        title: row.title.clone(),
        target,
        network: effective_network(row.vm_network.as_ref(), project.as_ref().and_then(|p| p.vm_network.as_ref())),
        reaching: crate::reach::reaching(store, row)?,
        providers: workspace.as_ref().map(|w| w.sandbox_providers.clone()).unwrap_or_default(),
        nodes: store.all::<Node>()?,
        places: store.all::<Place>()?,
        local: workspace.and_then(|w| w.local_node),
        own,
        set_at,
        contact_requires_isolation,
    }))
}

/// The machines a thread is never sent to: each the member turned remote
/// commands off on (`Node::remote_commands`), where the thread runs where
/// it does by the word of another that runs elsewhere (in a cloud sandbox,
/// or on another machine): the one that moved it last, or the hub started
/// it for (`Thread::placed_by`), else the one that started it, whoever's it
/// was at first. The record held its start or move to a machine that takes
/// it (`remote::check_move`, `remote::check_start`); this holds the pick to
/// one, and one named to what the member turned off since. A caller gone, or
/// the thread itself, is read as one from elsewhere. None where the member
/// placed it last, or he, the hub or a channel started it for no thread;
/// and never the machine it lives on.
pub fn exec_withheld(store: &SqliteStore, row: &Thread, nodes: &[Node]) -> Result<Vec<NodeId>, StoreError> {
    let by = match (&row.placed_by, &row.origin) {
        (Some(Actor::Thread { thread }), _) | (None, ThreadOrigin::Thread { thread }) => thread,
        _ => return Ok(Vec::new()),
    };
    if !nodes.iter().any(|n| n.is_machine() && !n.remote_commands) {
        return Ok(Vec::new());
    }
    let home = match store.find::<Thread>(by.as_str())?.filter(|by| by.id != row.id) {
        Some(by) => home_of(store, &by)?,
        None => None,
    };
    Ok(nodes.iter().filter(|n| n.is_machine() && !n.remote_commands && Some(&n.id) != home.as_ref() && Some(&n.id) != row.node.as_ref()).map(|n| n.id.clone()).collect())
}

/// The machines a thread is told of and may use through the hub (its files,
/// what it says of itself), by id: each its work reaches as a turn would be
/// placed on it (`targets::machine_reaches`, sealed compartments included),
/// as the record judges one named for a command (`remote::reached`). Of an
/// Agent-Managed server, its own project's work alone; of a provider's
/// sandbox, the thread living in it alone. None at all for a contact's
/// conversation, nor for a thread in an Isolated VM: nothing outside it is
/// its own.
pub fn machines_reached(store: &SqliteStore, row: &Thread) -> Result<std::collections::HashSet<NodeId>, StoreError> {
    if row.contact_conversation() || crate::file_write::runs_in_vm(store, row)? {
        return Ok(Default::default());
    }
    machines_covered(store, row)
}

/// The machines `actor` is told of ([`machines_reached`]): `None` for the
/// member and the hub, every one; none for any other but a thread, or for
/// one that is gone.
pub(crate) async fn machines_told(record: &Record, actor: &Actor) -> Result<Option<std::collections::HashSet<NodeId>>, String> {
    let thread = match actor {
        Actor::Member { .. } | Actor::Hub => return Ok(None),
        Actor::Thread { thread } => thread.clone(),
        _ => return Ok(Some(Default::default())),
    };
    record
        .read(move |store| match store.find::<Thread>(thread.as_str())? {
            Some(row) => machines_reached(store, &row).map(Some),
            None => Ok(Some(Default::default())),
        })
        .await
        .map_err(|err| err.to_string())
}

/// [`machines_reached`] by reach alone, wherever `row` runs: for a View's
/// own scope, which runs nowhere, and a turn not placed yet
/// ([`crate::file_write::opens_in_vm`]).
pub fn machines_covered(store: &SqliteStore, row: &Thread) -> Result<std::collections::HashSet<NodeId>, StoreError> {
    let reaching = crate::reach::reaching(store, row)?;
    let places = store.all::<Place>()?;
    let own_sandbox = |n: &Node| n.sandbox.is_some() && row.node.as_ref() == Some(&n.id);
    Ok(store.all::<Node>()?.into_iter().filter(|n| !n.revoked && (own_sandbox(n) || machine_reaches(&[], &places, &n.id, Some(n), false, &reaching))).map(|n| n.id).collect())
}

/// The machine of the owner's a thread lives on
/// ([`pill_proto::targets::home_machine`]), as the record reads it: none for
/// one in a cloud sandbox.
pub fn home_of(store: &SqliteStore, row: &Thread) -> Result<Option<NodeId>, StoreError> {
    let place = match &row.place {
        Some(place) => store.find::<Place>(place.as_str())?,
        None => None,
    };
    let mut nodes: Vec<Node> = Vec::new();
    for id in row.node.iter().chain(place.iter().filter_map(|place| place.node.as_ref())) {
        nodes.extend(store.find::<Node>(id.as_str())?);
    }
    let machine = |id: &NodeId| nodes.iter().find(|n| &n.id == id).map(|n| n.sandbox.is_none() && n.agent_managed.is_none());
    let target = crate::file_write::placed_at(store, row)?;
    Ok(pill_proto::targets::home_machine(row, target.as_ref(), place.as_ref(), machine))
}

/// Where a thread lives, when what it inherits may leave it there
/// ([`effective_of`]): the machine it lives on, else the provider of the
/// cloud sandbox of its own it lives in. Only one that names no target of
/// its own and is no contact's conversation (those run only where their
/// contact is set to).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lives<'a> {
    Node(&'a NodeId),
    Sandbox(&'a SandboxProviderId),
}

fn bound_on<'a>(own: Option<&ExecTarget>, node: Option<&'a NodeId>, sandbox: Option<&'a SandboxProviderId>, tag: Option<&AssistantSession>, runs_at: Option<&RunsAt>) -> Option<Lives<'a>> {
    if own.is_some() || pin_of(tag, runs_at).is_some() {
        return None;
    }
    node.map(Lives::Node).or(sandbox.map(Lives::Sandbox))
}

/// A contact's conversation (and its helpers and routines) runs only where
/// the contact is set to run, a hard pin: never its own target, its
/// project's or the workspace's. `Some(Some(target))`: that sandbox
/// provider, Isolated VM or node, and nowhere else; `Some(None)`: a place
/// pin (or none yet), which the record keeps it to (`hub::try_start`). The
/// owner's own conversations are placed as any thread.
pub fn pinned(row: &Thread) -> Option<Option<ExecTarget>> {
    pin_of(row.assistant.as_ref(), row.runs_at.as_ref())
}

fn pin_of(tag: Option<&AssistantSession>, runs_at: Option<&RunsAt>) -> Option<Option<ExecTarget>> {
    pill_proto::targets::contact_pin(tag, runs_at)
}

/// How the hub sees the nodes when it places a turn.
pub struct Seen<'a> {
    pub online: &'a dyn Fn(&NodeId) -> bool,
    /// Nodes no thread is sent to now: paused, off, or at a place that is
    /// off or takes no thread.
    pub withheld: &'a [NodeId],
    /// How many turns a node runs now, to pick the least busy sandbox.
    pub load: &'a dyn Fn(&NodeId) -> usize,
    /// Whether a node's present connection gives its VMs the network as
    /// told (the `microvm_network` wire feature).
    pub network: &'a dyn Fn(&NodeId) -> bool,
}

/// Where a turn runs: on a node (in its Isolated VM or not), or in a cloud
/// sandbox made for its thread, reached over a link of its own and never a
/// node of the workspace.
#[derive(Clone, Debug, PartialEq)]
pub enum Placement {
    Node(NodeId, Option<Isolation>),
    /// In a sandbox of its own, made by the first of `candidates` that can
    /// (or kept where it is made already): one provider for
    /// `sandbox:<provider>`, several, in order, for `sandbox:auto` and
    /// `sandbox:<p1>,<p2>,...`. Never empty.
    Sandbox { candidates: Vec<SandboxProvider> },
}

impl Placement {
    /// The provider a sandbox placement names first.
    pub fn first_provider(&self) -> Option<&SandboxProvider> {
        match self {
            Placement::Sandbox { candidates } => candidates.first(),
            Placement::Node(..) => None,
        }
    }
}

/// Where the turn runs, and in which VM, or why it cannot now. A turn whose
/// target is a cloud sandbox is refused: [`place`] says where it runs.
pub fn resolve(p: &Placing, lives_on: Option<&NodeId>, seen: &Seen) -> Result<(NodeId, Option<Isolation>), String> {
    match place(p, lives_on, seen)? {
        Placement::Node(node, isolation) => Ok((node, isolation)),
        Placement::Sandbox { candidates } => Err(format!("this thread runs in a {} sandbox of its own", candidates.first().map(|p| p.name.as_str()).unwrap_or("provider's"))),
    }
}

/// Why a turn cannot run where its target says, and whether that lasts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unplaced {
    pub reason: String,
    /// It lasts until something about where the thread may run changes
    /// (its target, its role's, its project's or the workspace's, a node,
    /// a place, a sandbox provider, or what reaches it): a target that
    /// names a sandbox for a thread that stays on its machine, a node
    /// revoked or removed, a reach that leaves it out. Waiting changes
    /// none of these, so the turn fails at once and is not tried again on
    /// a change of anything else (a model, an account, the routing).
    /// Otherwise it passes: a node offline, paused or off, a sandbox not
    /// connected yet, an Isolated VM not ready.
    pub lasting: bool,
}

impl Unplaced {
    pub fn lasting(reason: impl Into<String>) -> Self {
        Unplaced { reason: reason.into(), lasting: true }
    }

    pub fn passing(reason: impl Into<String>) -> Self {
        Unplaced { reason: reason.into(), lasting: false }
    }

    /// Why `Places::check_classified` refused a target, lasting as it says
    /// (Review 1 P2-1): only an Isolated VM unavailable or switched off
    /// passes.
    fn checked(refused: pill_proto::targets::CheckRefusal) -> Self {
        Unplaced { reason: refused.reason, lasting: refused.lasting }
    }

    /// Said with where the target it was refused for is set, so the member
    /// knows what to change: a target that is gone is kept as it is, never
    /// moved elsewhere by itself.
    fn at(mut self, set_at: Option<SetAt>) -> Self {
        if let Some(at) = set_at {
            self.reason = format!("{} (set as {}: change it there)", self.reason, at.says());
        }
        self
    }
}

/// Where the turn runs, or why it cannot now ([`place_classified`]).
pub fn place(p: &Placing, lives_on: Option<&NodeId>, seen: &Seen) -> Result<Placement, String> {
    place_classified(p, lives_on, seen).map_err(|unplaced| unplaced.reason)
}

/// Where the turn runs, or why it cannot now. A thread that lives on no
/// node, whose target is a provider that runs threads, runs in a sandbox of
/// its own (no node is looked for); a provider for jobs alone takes it only
/// in a sandbox that runs a node (the provider's pool), as before.
///
/// A contact's turn that must be isolated ([`Placing::contact_requires_isolation`])
/// is placed only in a node's Isolated VM or in a sandbox of its own that
/// its provider keeps isolated: anything else is refused, lasting, before
/// anything is looked at and again where it would come to a machine.
pub fn place_classified(p: &Placing, lives_on: Option<&NodeId>, seen: &Seen) -> Result<Placement, Unplaced> {
    if p.contact_requires_isolation {
        let isolated = match &p.target {
            ExecTarget::Vm { .. } => true,
            // One whose provider is gone is refused below, saying so.
            ExecTarget::Sandbox { provider } => p.providers.iter().find(|x| &x.id == provider).is_none_or(|x| x.supports_isolated_threads()),
            // No contact's pin names several, tried in order.
            ExecTarget::Node { .. } | ExecTarget::SandboxAuto | ExecTarget::SandboxChain { .. } => false,
        };
        if !isolated {
            return Err(not_isolated(p));
        }
    }
    // Set by its own target to run elsewhere than the machine it lives on
    // (another machine, its VM, or a cloud sandbox): placed there as a new
    // thread is, its conversation carried by the hub. So is a contact's that
    // must be isolated: moved off a machine by its access or its owner, it
    // never stays on that machine for having lived there, nor in a
    // provider's shared sandbox.
    let lives_on = lives_on.filter(|on| {
        let on_sandbox = p.nodes.iter().find(|n| &n.id == *on).and_then(|n| n.sandbox.as_ref());
        let on_sandbox = on_sandbox.filter(|_| !p.contact_requires_isolation);
        !((p.own || p.contact_requires_isolation) && pill_proto::targets::leaves_node(&p.target, on, on_sandbox))
    });
    let places = Places { providers: &p.providers, nodes: &p.nodes, places: &p.places, local: p.local.as_ref(), hub_running: true, online: seen.online };
    let name = |id: &NodeId| p.nodes.iter().find(|n| &n.id == id).map(|n| n.name.clone()).unwrap_or_else(|| "its node".into());
    if let (None, ExecTarget::Sandbox { provider }) = (lives_on, &p.target) {
        if let Some(provider) = p.providers.iter().find(|x| &x.id == provider).filter(|x| x.supports_threads()) {
            places.check_classified(&p.target, Some(&p.reaching)).map_err(|why| Unplaced::checked(why).at(p.set_at))?;
            return Ok(Placement::Sandbox { candidates: vec![provider.clone()] });
        }
    }
    // Several providers, tried in order: only ever sandboxes of the
    // thread's own, never a node, a provider's pool or the host.
    if let ExecTarget::SandboxAuto | ExecTarget::SandboxChain { .. } = &p.target {
        if let Some(n) = lives_on {
            return Err(Unplaced::lasting(format!("this thread runs on {} and stays there, so it cannot run in a sandbox: set its own target there (`thread_set_target`) to move it, with what it carries", name(n))));
        }
        places.check_classified(&p.target, Some(&p.reaching)).map_err(|why| Unplaced::checked(why).at(p.set_at))?;
        // Only the providers whose reach covers the thread are tried.
        let candidates: Vec<SandboxProvider> = pill_proto::targets::thread_candidates_for(&p.target, &p.providers, false, Some(&p.reaching)).into_iter().cloned().collect();
        if candidates.is_empty() {
            return Err(Unplaced::lasting("none of its sandbox providers runs threads").at(p.set_at));
        }
        return Ok(Placement::Sandbox { candidates });
    }
    let node = match (lives_on, &p.target) {
        // A thread that lives in a provider's sandbox keeps it; one that
        // lives on a machine of its own never falls back to running there
        // directly when its target says a sandbox.
        (Some(n), ExecTarget::Sandbox { provider }) => {
            let in_it = p.nodes.iter().find(|row| &row.id == n).is_some_and(|row| row.sandbox.as_ref() == Some(provider));
            if !in_it {
                let named = p.providers.iter().find(|x| &x.id == provider && pill_proto::targets::provider_covers(Some(&p.reaching), x)).map_or_else(|| "a provider's".to_owned(), |x| format!("a {}", x.name));
                return Err(Unplaced::lasting(format!("this thread runs on {} and stays there, so it cannot run in {named} sandbox: set its own target there (`thread_set_target`) to move it, with what it carries", name(n))));
            }
            n.clone()
        }
        (Some(n), _) => n.clone(),
        (None, ExecTarget::SandboxAuto | ExecTarget::SandboxChain { .. }) => return Err(Unplaced::lasting("none of its sandbox providers runs threads").at(p.set_at)),
        (None, ExecTarget::Node { node } | ExecTarget::Vm { node }) => {
            places.check_classified(&p.target, Some(&p.reaching)).map_err(|why| Unplaced::checked(why).at(p.set_at))?;
            node.clone()
        }
        (None, ExecTarget::Sandbox { provider }) => {
            places.check_classified(&p.target, Some(&p.reaching)).map_err(|why| Unplaced::checked(why).at(p.set_at))?;
            let named = p.providers.iter().find(|x| &x.id == provider).map(|x| x.name.clone()).unwrap_or_default();
            // Sealed work none of its sandboxes reaches, connected or not (one
            // has no place of its own): waiting for another to connect changes
            // nothing, so it is refused saying so, never left waiting for one.
            let reaches = |n: &Node| !n.revoked && n.agent_managed.is_none() && n.sandbox.as_ref() == Some(provider) && machine_reaches(&p.providers, &p.places, &n.id, Some(n), false, &p.reaching);
            if p.reaching.sealed() && !p.nodes.iter().any(reaches) {
                return Err(Unplaced::lasting(pill_record::POOL_SEALED).at(p.set_at));
            }
            places
                .pool(provider)
                .into_iter()
                .filter(|n| !seen.withheld.contains(&n.id) && machine_reaches(&p.providers, &p.places, &n.id, Some(n), false, &p.reaching))
                .min_by_key(|n| ((seen.load)(&n.id), n.id.clone()))
                .map(|n| n.id.clone())
                .ok_or_else(|| Unplaced::passing(format!("no {named} sandbox is connected yet")))?
        }
    };
    // Where the target is set is said only of what that target names: a
    // thread kept on the machine it lives on (A) while it inherits another's
    // (`vm:B`) is refused for A, which no target of its names.
    let set_at = match p.target.node() {
        Some(named) if *named != node => None,
        _ => p.set_at,
    };
    let Some(row) = p.nodes.iter().find(|n| n.id == node) else {
        return Err(Unplaced::lasting("the node it runs on was removed"));
    };
    if row.revoked {
        return Err(Unplaced::lasting(format!("{} was revoked", row.name)));
    }
    // Living in a provider's pool sandbox never outlasts the provider:
    // gone, or its reach narrowed past the thread's work, the turn fails
    // closed regardless of the target that kept it on that node
    // (`pool_refused`, the part of `machine_reaches` that says why).
    if let Some(why) = pool_refused(&p.providers, row, &p.reaching) {
        return Err(Unplaced::lasting(why));
    }
    // An Agent-Managed server has no place: only its own project's thread
    // runs there (`AgentManagedNode::admits`), whatever reaches it. An
    // Isolated VM is reached by its own reach, else its machine's; the
    // machine directly by its place's (`machine_reaches`, as the record
    // judges it).
    if !machine_reaches(&p.providers, &p.places, &node, Some(row), p.target.isolated(), &p.reaching) {
        let own = row.agent_managed.is_none();
        return Err(Unplaced::lasting(if own && row.sandbox.is_some() && p.reaching.sealed() {
            // A pool sandbox reaches no sealed work: said with what would
            // let it run, as the record says it.
            pill_record::POOL_SEALED.to_owned()
        } else if own && p.target.isolated() {
            format!("{}'s Isolated VM does not reach this thread", row.name)
        } else {
            format!("{} does not reach this thread", row.name)
        })
        .at(set_at));
    }
    if !(seen.online)(&node) {
        return Err(Unplaced::passing(format!("{} is offline", row.name)));
    }
    if seen.withheld.contains(&node) {
        return Err(Unplaced::passing(match row.state {
            NodeState::Paused => format!("{} is paused", row.name),
            NodeState::Off => format!("{} is off", row.name),
            NodeState::Running if !row.remote_commands => format!("{} takes no work from other places (its remote commands are off), or its place is off", row.name),
            NodeState::Running => format!("{}'s place is off", row.name),
        }));
    }
    if !p.target.isolated() {
        // A provider's shared sandbox runs its node directly too.
        if p.contact_requires_isolation {
            return Err(not_isolated(p));
        }
        return Ok(Placement::Node(node, None));
    }
    let vm = MicroVm::of(&row.vm, row.microvm.as_ref());
    if !vm.available {
        return Err(Unplaced::passing(format!("{}'s Isolated VM is unavailable: {}", row.name, vm.reason.unwrap_or_else(|| "its machine cannot run one".into()))).at(set_at));
    }
    if !vm.enabled {
        return Err(Unplaced::passing(format!("{}'s Isolated VM is off", row.name)).at(set_at));
    }
    // The node's default, narrowed by the thread's or its project's: a
    // project or a thread never widens it. A node that cannot be told is
    // never sent a turn whose VM must be kept narrower than the default.
    let network = match p.network {
        Some(theirs) => row.vm.network.narrowest(theirs),
        None => row.vm.network,
    };
    let network = if (seen.network)(&node) {
        Some(network)
    } else if network.narrows_default() {
        return Err(Unplaced::passing(format!("{} cannot keep this thread's VM off the network: update it", row.name)));
    } else {
        None
    };
    let isolation = Isolation { key: p.thread.to_string(), compartment: p.reaching.compartment().cloned(), label: p.title.chars().take(120).collect(), network };
    Ok(Placement::Node(node, Some(isolation)))
}

/// `places.targets`: every target, grouped, seen from a thread (the caller
/// itself, or `thread` given) or a project's work, or the whole workspace.
pub async fn read(record: &Record, places: Option<&crate::places::Places>, actor: &Actor, args: Value) -> Result<Value, String> {
    let asked: pill_proto::reads::PlacesTargetsArgs = crate::tool_args::from_args(if args.is_null() { json!({}) } else { args }).map_err(|err| format!("the arguments of `places.targets`: {err}"))?;
    // A thread sees what reaches itself, and nothing wider.
    let caller = match actor {
        Actor::Thread { thread } => Some(thread.clone()),
        _ => None,
    };
    // What the caller is told of sandboxes' servers ([`node_view`]).
    let seen = node_view(actor);
    // Whether the caller is told the work's `reaching` ([`tells_reaching`]).
    let told_reaching = tells_reaching(actor);
    let online: std::collections::HashSet<NodeId> = places.and_then(|p| p.nodes.get()).map(|n| n.online()).unwrap_or_default();
    let (rev, workspace, nodes, places_rows, (reaching, held), (harnesses, accounts)) = record
        .read(move |store| {
            // How the thread asked about (or asking) is held where it runs:
            // only a thread inside an Isolated VM, or a contact's
            // conversation, is. Any other is offered every target that
            // reaches it, to move to or to start work at.
            let mut held = Held::Free;
            let reaching = match (caller.as_ref(), asked.thread.as_ref(), &asked.project) {
                // A thread asking for its project's targets (for new work
                // and moves): every one that reaches the project's work,
                // never wider than its own project.
                (Some(thread), _, Some(project)) => match store.find::<Thread>(thread.as_str())? {
                    Some(row) if row.project.as_ref() == Some(project) => {
                        held = held_of(store, &row)?;
                        if let Held::Contact(_) = held {
                            // A contact's conversation sees what reaches itself.
                            Some(Ok(crate::reach::reaching(store, &row)?))
                        } else {
                            Some(Ok(crate::reach::of_work(store, Some(project))?))
                        }
                    }
                    Some(_) => Some(Err("a thread reads the targets of its own project only: leave `project` out, or name its own")),
                    None => Some(Err("no such thread")),
                },
                (Some(thread), _, None) | (None, Some(thread), _) => match store.find::<Thread>(thread.as_str())? {
                    Some(row) => {
                        held = held_of(store, &row)?;
                        Some(Ok(crate::reach::reaching(store, &row)?))
                    }
                    None => Some(Err("no such thread")),
                },
                (None, None, Some(project)) => Some(Ok(crate::reach::of_work(store, Some(project))?)),
                (None, None, None) => None,
            };
            Ok::<_, StoreError>((store.revision(), store.find::<Workspace>(WORKSPACE_KEY)?, store.all::<Node>()?, store.all::<Place>()?, (reaching, held), (store.all::<Harness>()?, store.all::<Account>()?)))
        })
        .await
        .map_err(|err| err.to_string())?;
    let reaching = match reaching {
        Some(Ok(r)) => Some(r),
        Some(Err(why)) => return Err(why.into()),
        None => None,
    };
    let Some(ws) = workspace else { return Err("no workspace".into()) };
    let is_online = |n: &NodeId| online.contains(n);
    let view = Places {
        providers: &ws.sandbox_providers,
        nodes: &nodes,
        places: &places_rows,
        local: ws.local_node.as_ref(),
        hub_running: ws.hub_state == HubState::Running,
        online: &is_online,
    };
    let mut targets = view.targets(reaching.as_ref(), ws.default_target.as_ref());
    // A machine takes computer use from other places only on a connection
    // that says it does: one that has not upgraded is never shown as taking
    // it while the hub refuses it.
    let remote = places.and_then(|p| p.nodes.get());
    for group in &mut targets.groups {
        for target in group.targets.iter_mut().filter(|t| t.remote_computer_use) {
            if let ExecTarget::Node { node } = &target.target {
                target.remote_computer_use = remote.is_some_and(|nodes| nodes.speaks_remote_cua_now(node));
            }
        }
    }
    match &held {
        Held::Vm => vm_confined(&mut targets),
        Held::Contact(Some(on)) => stays_on(&mut targets, on, &nodes),
        // The owner's own thread moves between machines and cloud sandboxes
        // with what it carries, and starts work anywhere its project
        // reaches: every target that reaches it is offered.
        Held::Free | Held::Contact(None) => {}
    }
    // A provider lately seen paused by its operator runs nothing now: shown
    // so until it answers otherwise or the pause is let go.
    let paused = |id: &SandboxProviderId| places.and_then(|pl| pl.sandboxes.provider_paused_reason(id));
    let runs = |p: &SandboxProvider| runs_unpaused(p, &plugin_runs, &paused);
    sandbox_jobs(&mut targets, &ws.sandbox_providers, &ws.sandbox_jobs, crate::now_ms(), reaching.as_ref(), ws.hub_state == HubState::Running, &runs);
    let mut answer = serde_json::to_value(&targets).map_err(|err| err.to_string())?;
    answer["rev"] = json!(rev);
    if let Some(links) = places.and_then(|p| p.sandbox_links_here()) {
        model_access(&mut answer, &targets, &ws.sandbox_providers, links.model_access());
        sandbox_node(&mut answer, links.node_versions_for(seen));
    }
    // As its turn there is handed out (`Grants::for_turn`): one leased an
    // account from a grant broker runs.
    let grants = places.and_then(|p| p.nodes.get()).and_then(crate::nodes::Nodes::grants);
    sandbox_harnesses(&mut answer, &targets, &ws.sandbox_providers, &harnesses, &ws.routing, &accounts, grants.as_deref());
    if let (true, Some(r)) = (told_reaching, &reaching) {
        answer["reaching"] = reaching_json(r);
    }
    Ok(answer)
}

/// One side of `reaching` as `@pill/sync`'s `ReachCtx` reads it.
fn reach_ctx_json(c: &ReachCtx) -> Value {
    json!({
        "project": c.project.as_ref().map(|p| p.as_str()),
        "compartment": c.compartment.as_ref().map(|p| p.as_str()),
        "sealed": c.sealed,
        "root": c.root.as_ref().map(|t| t.as_str()),
        "line": c.line.as_deref(),
    })
}

/// The work's `reaching` as `@pill/sync`'s `Reaching` reads it: `own`, `root` and `between`.
fn reaching_json(r: &Reaching) -> Value {
    json!({
        "own": reach_ctx_json(&r.own),
        "root": reach_ctx_json(&r.root),
        "between": r.between.iter().map(reach_ctx_json).collect::<Vec<_>>(),
    })
}

/// Whether `places.targets` tells `actor` the work's `reaching`: only the
/// workspace's member, whose screens read it through removed and deep
/// parents their copy never holds. It names the work's root thread (a swept
/// parent's id among them), so no one else is told it: not a thread (its
/// parents' walls are not its to read, nor worth its tokens), a routine's
/// run, an outside caller, a page, nor the hub's own reads. Every kind of
/// actor is named here, so a new one is told it only on purpose.
fn tells_reaching(actor: &Actor) -> bool {
    match actor {
        Actor::Member { .. } => true,
        Actor::Hub | Actor::Thread { .. } | Actor::Routine { .. } | Actor::Outside { .. } | Actor::Page { .. } => false,
    }
}

/// Which sandboxes' links `places.targets` tells `actor` of (each names its
/// thread): every one to the workspace's member and the hub itself; a
/// thread its own link's alone; none to anyone else (a routine's run, an
/// outside caller, a page), whatever its grants reach. Every kind of actor
/// is named here, so a new one is given a view on purpose.
fn node_view(actor: &Actor) -> crate::sandbox_links::NodeView<'_> {
    use crate::sandbox_links::NodeView;
    match actor {
        Actor::Member { .. } | Actor::Hub => NodeView::All,
        Actor::Thread { thread } => NodeView::Own(thread),
        Actor::Routine { .. } | Actor::Outside { .. } | Actor::Page { .. } => NodeView::Nothing,
    }
}

/// Why `harness` cannot run in a cloud sandbox now, where it cannot, by its
/// settings and how it signs in (`routing`, `accounts`), as its turn there
/// is handed out (`Grants::for_turn`) and taken (`pill-node`'s
/// `sandbox_server::sandbox_refusal`):
/// - one that never reaches Pill (none shipped now), or one whose settings never
///   point it at the gateway (no `{address}` nor `{token}`, which a
///   sandbox's tunnel serves) and that has no account kind, cannot;
/// - on an account of the hub's, a sandbox is given its grant: it can;
/// - on an API provider, or pill-router through the gateway, it can where
///   its settings reach the gateway (Antigravity on pill-router is leased an
///   account instead);
/// - on a sign-in kept on a computer, or none yet, an account harness is
///   given none in a sandbox: it cannot until it is signed in under
///   Settings → Harnesses (or put on API);
/// - one whose turns are leased an account from a grant broker
///   (`runs_on_lease`: [`crate::grants::Grants::runs_on_lease`], Antigravity
///   where the hub is told of one) is handed its lease there: it can.
///
/// Said in the words a sandbox server refuses its turn with
/// ([`pill_proto::api::sandbox_unfit_text`]).
pub fn sandbox_unfit(harness: &Harness, routing: &Routing, accounts: &[Account], runs_on_lease: bool) -> Option<String> {
    use pill_proto::api::{sandbox_unfit_text, EffectiveAuth, SandboxUnfitReason};
    if runs_on_lease {
        return None;
    }
    let table = crate::settings::table_of(harness);
    let names_it = |template: &str| !template.starts_with(pill_proto::wire::VERBATIM) && (template.contains("{address}") || template.contains("{token}"));
    let reaches = table.env.values().any(|t| names_it(t)) || table.files.iter().any(|f| names_it(&f.body));
    let id = pill_proto::api::harness_id(&harness.name);
    let account_kind = pill_proto::api::harness_kind(&id).account.is_some();
    let unfit = |needs_account: bool| Some(sandbox_unfit_text(&harness.name, SandboxUnfitReason::of(&harness.name, reaches, needs_account)));
    if pill_proto::api::gateway_unreachable(&id) || (!reaches && !account_kind) {
        return unfit(false);
    }
    let fits = |auth: &EffectiveAuth| match auth {
        EffectiveAuth::Account { account: Some(_) } => None,
        EffectiveAuth::Api { .. } => if reaches { None } else { unfit(false) },
        EffectiveAuth::PillRouter => if reaches || id == "antigravity" { None } else { unfit(false) },
        EffectiveAuth::Account { account: None } | EffectiveAuth::NotSetUp if account_kind => unfit(true),
        EffectiveAuth::Account { account: None } | EffectiveAuth::NotSetUp => if reaches { None } else { unfit(false) },
    };
    // A multi-source harness runs in a sandbox where any of its sources can
    // there; with none, as its first says.
    if pill_proto::api::chosen_sources(&id, routing).is_some() {
        let sources = pill_proto::api::effective_sources(&id, routing, accounts);
        if sources.iter().any(|auth| fits(auth).is_none()) {
            return None;
        }
    }
    fits(&pill_proto::api::harness_auth(&id, routing, accounts))
}

/// Which harnesses the workspace added run in cloud sandboxes, beside the
/// targets (`sandbox_harnesses`: each one, with why where it cannot), and on
/// each target whose threads run in a sandbox, the names of those that
/// cannot (`harnesses_not_here`).
fn sandbox_harnesses(answer: &mut Value, targets: &pill_proto::targets::PlaceTargets, providers: &[SandboxProvider], harnesses: &[Harness], routing: &Routing, accounts: &[Account], grants: Option<&crate::grants::Grants>) {
    let mut said = Vec::new();
    let mut unfit = Vec::new();
    for harness in harnesses.iter().filter(|h| !crate::settings::is_available(h)) {
        let id = pill_proto::api::harness_id(&harness.name);
        let runs_on_lease = grants.is_some_and(|grants| grants.runs_on_lease(&harness.name, routing, accounts));
        match sandbox_unfit(harness, routing, accounts, runs_on_lease) {
            Some(why) => {
                said.push(json!({ "harness": id, "runs": false, "why": why }));
                unfit.push(id);
            }
            None => said.push(json!({ "harness": id, "runs": true })),
        }
    }
    if !unfit.is_empty() {
        let threads_there: std::collections::HashSet<String> = targets
            .all()
            .filter(|t| match &t.target {
                ExecTarget::Sandbox { provider } => providers.iter().any(|p| &p.id == provider && p.supports_threads()),
                ExecTarget::SandboxAuto | ExecTarget::SandboxChain { .. } => true,
                _ => false,
            })
            .map(|t| t.target.to_string())
            .collect();
        for group in answer["groups"].as_array_mut().into_iter().flatten() {
            for t in group["targets"].as_array_mut().into_iter().flatten() {
                if t["target"].as_str().is_some_and(|target| threads_there.contains(target)) {
                    t["harnesses_not_here"] = json!(unfit);
                }
            }
        }
    }
    answer["sandbox_harnesses"] = json!(said);
}

/// What each connected sandbox's server runs against the hub's release
/// (`versions`, as [`crate::sandbox_links::SandboxLinks::node_versions`]
/// says), beside the targets; each sandbox target with a link serving
/// another release says so too (`sandbox_node_mismatch`).
fn sandbox_node(answer: &mut Value, versions: Value) {
    let mut by_target: std::collections::HashMap<String, Vec<String>> = std::collections::HashMap::new();
    for link in versions["links"].as_array().into_iter().flatten() {
        if let (Some(provider), Some(mismatch)) = (link["provider"].as_str(), link["mismatch"].as_str()) {
            by_target.entry(format!("sandbox:{provider}")).or_default().push(mismatch.to_owned());
        }
    }
    for group in answer["groups"].as_array_mut().into_iter().flatten() {
        for t in group["targets"].as_array_mut().into_iter().flatten() {
            if let Some(said) = t["target"].as_str().and_then(|target| by_target.get(target)) {
                let mut said = said.clone();
                said.sort();
                said.dedup();
                t["sandbox_node_mismatch"] = json!(said.join("; "));
            }
        }
    }
    answer["sandbox_node"] = versions;
}

/// Whether cloud sandboxes' threads reach the hub's gateway (`access`, as
/// [`crate::sandbox_links::SandboxLinks::model_access`] says), beside the
/// targets; where they cannot, each sandbox target that takes threads says
/// so too (`model_access_warning`), available or not: a thread sent there
/// would run with no model, or, where the warning says access is restored
/// on demand, brings it back by starting.
fn model_access(answer: &mut Value, targets: &pill_proto::targets::PlaceTargets, providers: &[SandboxProvider], access: Value) {
    if let Some(warning) = access["warning"].as_str().filter(|_| access["ready"] == false).map(str::to_owned) {
        let threads_there: std::collections::HashSet<String> = targets
            .all()
            .filter(|t| match &t.target {
                ExecTarget::Sandbox { provider } => providers.iter().any(|p| &p.id == provider && p.supports_threads()),
                ExecTarget::SandboxAuto | ExecTarget::SandboxChain { .. } => true,
                _ => false,
            })
            .map(|t| t.target.to_string())
            .collect();
        for group in answer["groups"].as_array_mut().into_iter().flatten() {
            for t in group["targets"].as_array_mut().into_iter().flatten() {
                if t["target"].as_str().is_some_and(|target| threads_there.contains(target)) {
                    t["model_access_warning"] = json!(warning);
                }
            }
        }
    }
    answer["sandbox_model_access"] = access;
}

/// Whether a provider's plugin can be run on the hub's machine, or why not.
fn plugin_runs(provider: &SandboxProvider) -> Result<(), String> {
    let program = crate::sandboxes::program_of(provider)?;
    if crate::sandboxes::runnable(&program) {
        Ok(())
    } else {
        Err(format!("its plugin cannot be run on the hub's machine ({})", program.display()))
    }
}

/// Whether a provider runs anything now: its plugin can be run
/// (`runs`), and it was not lately seen paused by its operator (`paused`,
/// [`crate::sandboxes::Sandboxes::provider_paused_reason`]), or why not.
fn runs_unpaused(provider: &SandboxProvider, runs: &dyn Fn(&SandboxProvider) -> Result<(), String>, paused: &dyn Fn(&SandboxProviderId) -> Option<String>) -> Result<(), String> {
    runs(provider)?;
    match paused(&provider.id) {
        Some(why) => Err(format!("{} is paused by its operator ({why})", provider.name)),
        None => Ok(()),
    }
}

/// Each sandbox provider says whether jobs run in sandboxes it makes on
/// demand (`job.start` with `sandbox`), which needs no sandbox connected,
/// and which one takes heavy jobs. Threads, which need a sandbox that runs
/// a node, still wait for one; their reason says jobs need not. One that is
/// pinned-only at `now` by its `limits` says so, and is never that one while
/// another is not.
fn sandbox_jobs(targets: &mut pill_proto::targets::PlaceTargets, providers: &[SandboxProvider], limits: &pill_proto::places::SandboxJobLimits, now: Millis, reaching: Option<&Reaching>, hub_running: bool, runs: &dyn Fn(&SandboxProvider) -> Result<(), String>) {
    // The one a job naming none runs on for this work: the first in its
    // reach (`sandbox_jobs::job_providers_for`) that takes a job that does
    // not name it.
    let pinned_only = |p: &SandboxProvider| p.use_for_heavy_jobs && limits.of(&p.id).is_pinned_only(now);
    let heavy = pill_proto::heavy_job_sandboxes(providers).into_iter().find(|p| pill_proto::targets::provider_covers(reaching, p) && !pinned_only(p)).map(|p| p.id.clone());
    let mut changed = false;
    for t in targets.groups.iter_mut().flat_map(|g| g.targets.iter_mut()) {
        let ExecTarget::Sandbox { provider } = &t.target else { continue };
        let Some(p) = providers.iter().find(|p| &p.id == provider) else { continue };
        let ready = if hub_running { runs(p) } else { Err("the hub is paused".into()) };
        // A provider that runs threads makes their sandboxes through its
        // plugin too: one the hub cannot run takes no thread either.
        if let (true, true, Err(why)) = (p.supports_threads(), t.available, &ready) {
            t.available = false;
            t.reason = Some(why.clone());
            changed = true;
        }
        // Only the words that say no sandbox is connected: any other reason
        // (the thread stays on its machine) is kept as it is.
        let unconnected = format!("no {} sandbox is connected yet", p.name);
        if ready.is_ok() && !t.available && t.reason.as_deref() == Some(unconnected.as_str()) {
            t.reason = Some(format!("no {} sandbox is connected for threads yet; jobs run in one made on demand", p.name));
        }
        let aside = pinned_only(p);
        t.jobs = Some(pill_proto::SandboxJobs { available: ready.is_ok(), reason: ready.err(), heavy: heavy.as_ref() == Some(provider), pinned_only: aside, pinned_until: limits.of(provider).pinned_until.filter(|_| aside) });
    }
    // Several tried in order can take a thread while any of them can.
    for t in targets.groups.iter_mut().flat_map(|g| g.targets.iter_mut()) {
        if !matches!(t.target, ExecTarget::SandboxAuto | ExecTarget::SandboxChain { .. }) || !t.available {
            continue;
        }
        let candidates = pill_proto::targets::thread_candidates_for(&t.target, providers, false, reaching);
        let mut why = Vec::new();
        let ready = hub_running && candidates.iter().any(|p| runs(p).inspect_err(|err| why.push(format!("{}: {err}", p.name))).is_ok());
        if !ready {
            t.available = false;
            t.reason = Some(if hub_running && !why.is_empty() { why.join("; ") } else if hub_running { "none of its sandbox providers runs threads".into() } else { "the hub is paused".into() });
            changed = true;
        }
    }
    if changed {
        targets.safest = pill_proto::targets::safest_of(targets, None);
    }
}

/// How a thread is held where it runs, as `places.targets` shows it.
enum Held {
    /// The owner's own thread, on a machine or in a cloud sandbox: it moves
    /// to, and starts work at, any target that reaches it.
    Free,
    /// Inside an Isolated VM: never out of one ([`vm_confined`]).
    Vm,
    /// A contact's conversation, held where its contact is set to run: on
    /// the node it lives on, if one ([`stays_on`]).
    Contact(Option<NodeId>),
}

/// How `row` is held where it runs ([`Held`]).
fn held_of(store: &SqliteStore, row: &Thread) -> Result<Held, StoreError> {
    if pinned(row).is_some() {
        return Ok(Held::Contact(row.node.clone()));
    }
    Ok(match placing(store, row)? {
        Some(p) if is_vm_target(&p.target) => Held::Vm,
        _ => Held::Free,
    })
}

/// A thread inside an Isolated VM runs, and starts threads and tasks, only
/// in an Isolated VM: every other target is shown it as unavailable, and
/// why.
fn vm_confined(targets: &mut pill_proto::targets::PlaceTargets) {
    let mut changed = false;
    for t in targets.groups.iter_mut().flat_map(|g| g.targets.iter_mut()) {
        if t.available && !is_vm_target(&t.target) {
            t.available = false;
            t.reason = Some(VM_CONFINED.into());
            changed = true;
        }
    }
    if changed {
        targets.safest = pill_proto::targets::safest_of(targets, None);
    }
}

/// A contact's conversation that runs on a node stays there: only that
/// node, directly or in its VM, can take its runs.
fn stays_on(targets: &mut pill_proto::targets::PlaceTargets, on: &NodeId, nodes: &[Node]) {
    let name = nodes.iter().find(|n| &n.id == on).map(|n| n.name.clone()).unwrap_or_else(|| "its node".into());
    for t in targets.groups.iter_mut().flat_map(|g| g.targets.iter_mut()) {
        if t.available && t.target.node() != Some(on) {
            t.available = false;
            t.reason = Some(format!("this thread runs on {name} and stays there"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pill_proto::command::{ContactAdd, NodePair};
    use pill_proto::vm::{VmReport, VmSettings};
    use pill_proto::targets::TargetKind;

    fn node(id: &str, name: &str) -> Node {
        Node {
            vm_reach: None,
            id: NodeId::parse(id).unwrap(),
            name: name.into(),
            public_key: String::new(),
            last_seen: None,
            revoked: false,
            carries: Default::default(),
            skills: vec![],
            mcp_servers: vec![],
            state: NodeState::Running,
            os: String::new(),
            capacity: None,
            vm: VmSettings::default(),
            microvm: Some(VmReport { available: true, ..VmReport::default() }),
            cua: Default::default(),
            computer_use: None,
            sandbox: None,
            placed: false,
            paired_by: None,
            remote_commands: false,
            remote_commands_sent: false,
            folder_access: None,
            retention: Default::default(),
            storage: None,
            spotlight: Default::default(),
            spotlight_status: None,
            agent_managed: None,
            threads_dir: None,
            home: None,
            rev: Revision::ZERO,
            created_rev: Revision::ZERO,
        }
    }

    const A: &str = "nod_01JD0000000000000000000001";
    const B: &str = "nod_01JD0000000000000000000002";

    fn placing(target: &str, nodes: Vec<Node>) -> Placing {
        Placing {
            thread: ThreadId::parse("thr_01JD0000000000000000000009").unwrap(),
            title: "Usage rollups".into(),
            target: target.parse().unwrap(),
            network: None,
            reaching: Reaching::default(),
            providers: vec![],
            nodes,
            places: vec![],
            local: None,
            own: false,
            set_at: None,
            contact_requires_isolation: false,
        }
    }

    fn seen<'a>(online: &'a dyn Fn(&NodeId) -> bool, withheld: &'a [NodeId]) -> Seen<'a> {
        Seen { online, withheld, load: &|_| 0, network: &|_| true }
    }

    fn tag(tier: Tier) -> AssistantSession {
        AssistantSession {
            session_context: SessionContext::MessageAssistant,
            contact_id: ContactId::parse("ctc_01JD0000000000000000000003").unwrap(),
            contact_name: "Noor".into(),
            contact_tier: tier,
            line: "iMessage".into(),
            agent: false,
            stored: false,
            reads: false,
        }
    }

    #[test]
    fn a_contacts_conversation_runs_only_where_they_are_pinned_never_by_a_default() {
        let vm: RunsAt = format!("vm:{A}").parse().unwrap();
        let node: RunsAt = format!("node:{B}").parse().unwrap();
        let place: RunsAt = "place:plc_01JD0000000000000000000004".parse().unwrap();
        // A pin to an Isolated VM or a node is that target, and only it.
        assert_eq!(pin_of(Some(&tag(Tier::Trusted)), Some(&vm)), Some(Some(ExecTarget::Vm { node: NodeId::parse(A).unwrap() })));
        assert_eq!(pin_of(Some(&tag(Tier::ReadOnly)), Some(&node)), Some(Some(ExecTarget::Node { node: NodeId::parse(B).unwrap() })));
        // A place pin, or none yet: no target at all, so no project's or
        // workspace's default places it; the record keeps it to its place.
        assert_eq!(pin_of(Some(&tag(Tier::Custom)), Some(&place)), Some(None));
        assert_eq!(pin_of(Some(&tag(Tier::Trusted)), None), Some(None));
        // The owner's own conversations, and threads of work, are placed as
        // any thread.
        assert_eq!(pin_of(Some(&tag(Tier::Owner)), Some(&vm)), None);
        assert_eq!(pin_of(None, Some(&vm)), None);
    }

    /// A contact's turn that must be isolated is placed only in an Isolated
    /// VM or in a sandbox of its own its provider keeps isolated, wherever it
    /// lived: never on a machine, in a shared sandbox or in one of several.
    /// Every refusal lasts. The same turn of a contact that need not be is
    /// placed as before.
    #[test]
    fn a_contact_that_must_be_isolated_is_never_placed_on_a_machine() {
        let all = |_: &NodeId| true;
        let (a, b) = (NodeId::parse(A).unwrap(), NodeId::parse(B).unwrap());
        let boat = provider("sbx_01JD0000000000000000000003", "boat.dev", false);
        let open = {
            let mut open = provider("sbx_01JD0000000000000000000004", "Open", false);
            open.capabilities = SandboxCapabilities { endpoint: true, resume: true, isolated: false, closed_inbound: None, endpoint_revoke: false, ..Default::default() };
            open
        };
        assert!(boat.supports_isolated_threads() && open.supports_threads() && !open.supports_isolated_threads(), "the premises");
        // B is a node one of boat.dev's shared sandboxes runs.
        let mut pool = node(B, "bt-1");
        pool.sandbox = Some(boat.id.clone());
        let placed = |target: String, lives: Option<&NodeId>, isolated: bool| {
            let mut p = placing(&target, vec![node(A, "MacBook Pro"), pool.clone()]);
            p.providers = vec![boat.clone(), open.clone()];
            p.set_at = Some(SetAt::Contact);
            p.contact_requires_isolation = isolated;
            place_classified(&p, lives, &seen(&all, &[]))
        };
        for lives in [None, Some(&a), Some(&b)] {
            for target in [format!("node:{A}"), format!("sandbox:{}", open.id), "sandbox:auto".into(), format!("sandbox:{},{}", boat.id, open.id)] {
                let why = placed(target.clone(), lives, true).unwrap_err();
                assert!(why.lasting && why.reason.starts_with(pill_record::CONTACT_NOT_ISOLATED), "{target} from {lives:?}: {why:?}");
                assert!(why.reason.ends_with("(set as where its contact runs: change it there)"), "{why:?}");
            }
            let on = placed(format!("vm:{A}"), lives, true).unwrap();
            assert!(matches!(&on, Placement::Node(n, Some(_)) if n == &a), "its VM, from {lives:?}: {on:?}");
            // Moved off the machine it lived on, or a shared sandbox, into
            // one of its own: never held to where it lived.
            assert_eq!(placed(format!("sandbox:{}", boat.id), lives, true).unwrap(), Placement::Sandbox { candidates: vec![boat.clone()] }, "from {lives:?}");
        }
        // A provider that is gone is refused too, never passed over.
        assert!(placed("sandbox:sbx_01JD00000000000000000000ZZ".into(), None, true).unwrap_err().lasting);
        // One that need not be isolated runs where it is set to.
        assert_eq!(placed(format!("node:{A}"), None, false).unwrap(), Placement::Node(a.clone(), None));
        assert_eq!(placed(format!("node:{A}"), Some(&a), false).unwrap(), Placement::Node(a.clone(), None));
    }

    /// Read from the record: a contact's conversation kept pinned to a
    /// machine from before, by its node or by its place, is refused as one
    /// there; pinned to nothing it names no target, and the record's gate
    /// refuses it. So is one whose contact is gone. The owner's own
    /// conversation and a thread of work are held to nothing.
    #[test]
    fn a_kept_pin_to_a_machine_is_refused_for_a_contact_that_must_be_isolated() {
        let mut store = SqliteStore::in_memory().unwrap();
        let member = Actor::Member { member: store.init("Home", "Sam", 1).unwrap() };
        let mut sent = 0;
        let mut make = |store: &mut SqliteStore, command: Command| -> String {
            sent += 1;
            match store.apply(&Envelope::new(format!("c{sent}"), member.clone(), command), 1).unwrap().output {
                Output::Created { row } => row.id,
                other => panic!("{other:?}"),
            }
        };
        let mac = make(&mut store, Command::NodePair(NodePair { id: None, name: "MacBook Pro".into(), public_key: format!("sha256:{}", "ab".repeat(32)) }));
        let place = store.all::<Place>().unwrap().into_iter().find(|p| p.node.as_ref().is_some_and(|n| n.as_str() == mac)).expect("its place").id;
        let contact = make(&mut store, Command::ContactAdd(ContactAdd { id: None, name: "Noor".into(), addresses: vec![], place: None, projects: vec![] }));
        let work = make(&mut store, Command::ThreadCreate(serde_json::from_value(json!({ "title": "Noor" })).unwrap()));
        let work = store.find::<Thread>(&work).unwrap().unwrap();
        assert!(store.find::<Contact>(&contact).unwrap().unwrap().requires_isolated_runtime(), "the premise: no access kept, so read only");
        let pinned_to = |tier: Tier, contact: &str, runs_at: Option<&str>| {
            let mut row = work.clone();
            row.assistant = Some(AssistantSession { contact_id: contact.parse().unwrap(), ..tag(tier) });
            row.runs_at = runs_at.map(|at| at.parse().unwrap());
            row
        };
        let all = |_: &NodeId| true;
        let gone = "ctc_01JD0000000000000000000003";
        for (who, contact) in [("read only", contact.as_str()), ("gone", gone)] {
            for at in [format!("node:{mac}"), format!("place:{place}")] {
                let row = pinned_to(Tier::Trusted, contact, Some(&at));
                let p = super::placing(&store, &row).unwrap().unwrap_or_else(|| panic!("{who} at {at}: placed by a target"));
                assert!(p.contact_requires_isolation);
                let why = place_classified(&p, None, &seen(&all, &[])).unwrap_err();
                assert!(why.lasting && why.reason.starts_with(pill_record::CONTACT_NOT_ISOLATED), "{who} at {at}: {why:?}");
                assert_eq!(store.placement_gate(&row, 1).unwrap().refused(false), Some(pill_record::CONTACT_NOT_ISOLATED), "{who} at {at}: the gate too");
            }
            for at in [None, Some("place:plc_01JD0000000000000000000009")] {
                let row = pinned_to(Tier::Trusted, contact, at);
                assert!(super::placing(&store, &row).unwrap().is_none(), "{who} at {at:?}: no target");
                let gate = store.placement_gate(&row, 1).unwrap();
                assert_eq!(gate.refused(false), Some(pill_record::CONTACT_NOT_ISOLATED), "{who} at {at:?}");
                assert!(super::refusal_lasts(&gate, false), "{who} at {at:?}: no node or account coming back changes it");
            }
            let vm = pinned_to(Tier::Trusted, contact, Some(&format!("vm:{mac}")));
            assert_eq!(super::placing(&store, &vm).unwrap().unwrap().target, ExecTarget::Vm { node: mac.parse().unwrap() });
            assert_eq!(store.placement_gate(&vm, 1).unwrap().not_isolated, None, "{who}: its VM is where it runs");
        }
        // HiveBench's contact thread (no Assistant tag), and the owner's own.
        assert!(super::placing(&store, &work).unwrap().is_none_or(|p| !p.contact_requires_isolation));
        let owners = pinned_to(Tier::Owner, gone, None);
        assert!(super::placing(&store, &owners).unwrap().is_none_or(|p| !p.contact_requires_isolation));
        let gate = store.placement_gate(&owners, 1).unwrap();
        assert_eq!(gate.not_isolated, None);
        assert!(!super::refusal_lasts(&gate, false) && super::refusal_lasts(&gate, true));
    }

    #[test]
    fn a_vm_target_runs_on_its_node_isolated_and_a_node_target_directly() {
        let all = |_: &NodeId| true;
        let p = placing(&format!("vm:{A}"), vec![node(A, "MacBook Pro"), node(B, "Hetzner CPX41")]);
        let (n, iso) = resolve(&p, None, &seen(&all, &[])).unwrap();
        assert_eq!(n.as_str(), A);
        let iso = iso.unwrap();
        assert_eq!((iso.key.as_str(), iso.label.as_str()), ("thr_01JD0000000000000000000009", "Usage rollups"));
        let p = placing(&format!("node:{B}"), vec![node(A, "MacBook Pro"), node(B, "Hetzner CPX41")]);
        assert_eq!(resolve(&p, None, &seen(&all, &[])).unwrap(), (NodeId::parse(B).unwrap(), None));
    }

    #[test]
    fn a_turn_that_cannot_run_where_its_target_says_names_why() {
        let all = |_: &NodeId| true;
        let none = |_: &NodeId| false;
        let mut mac = node(A, "MacBook Pro");
        let p = placing(&format!("vm:{A}"), vec![mac.clone()]);
        assert_eq!(resolve(&p, None, &seen(&none, &[])).unwrap_err(), "MacBook Pro is offline");
        mac.state = NodeState::Paused;
        let p = placing(&format!("vm:{A}"), vec![mac.clone()]);
        assert_eq!(resolve(&p, None, &seen(&all, &[mac.id.clone()])).unwrap_err(), "MacBook Pro is paused");
        mac.state = NodeState::Running;
        mac.vm.enabled = false;
        // Off, the target is refused before the node is chosen; on the node
        // the thread lives on, the turn waits for it.
        let p = placing(&format!("vm:{A}"), vec![mac.clone()]);
        assert!(resolve(&p, None, &seen(&all, &[])).unwrap_err().contains("is off"));
        assert_eq!(resolve(&p, Some(&mac.id), &seen(&all, &[])).unwrap_err(), "MacBook Pro's Isolated VM is off");
        mac.vm.enabled = true;
        mac.microvm = Some(VmReport::unavailable(pill_proto::VmDriverKind::None, "no KVM"));
        let p = placing(&format!("vm:{A}"), vec![mac.clone()]);
        assert!(resolve(&p, Some(&mac.id), &seen(&all, &[])).unwrap_err().ends_with("unavailable: no KVM"));
    }

    /// Fail loudly (ask_01MADF84P7EJ1W4EV8CRV08C9A): a target that is gone
    /// is kept, so its refusal says what is gone and where the target is set,
    /// for the member to change it there. None set: said as before.
    #[test]
    fn a_gone_targets_refusal_says_where_it_is_set() {
        let all = |_: &NodeId| true;
        let mut revoked = node(A, "MacBook Pro");
        revoked.revoked = true;
        for (at, says) in [
            (SetAt::Workspace, "where new runs start"),
            (SetAt::Project, "its project's target"),
            (SetAt::Role, "its role's target"),
            (SetAt::Thread, "this thread's own target"),
            (SetAt::Contact, "where its contact runs"),
        ] {
            let mut p = placing(&format!("vm:{A}"), vec![revoked.clone()]);
            p.set_at = Some(at);
            let why = place_classified(&p, None, &seen(&all, &[])).unwrap_err();
            assert!(why.lasting, "{why:?}");
            assert_eq!(why.reason, format!("MacBook Pro is revoked (set as {says}: change it there)"));
        }
        // Its VM turned off: kept, and said where to change it; it passes.
        let mut off = node(A, "MacBook Pro");
        off.vm.enabled = false;
        let mut p = placing(&format!("vm:{A}"), vec![off.clone()]);
        p.set_at = Some(SetAt::Role);
        let why = place_classified(&p, None, &seen(&all, &[])).unwrap_err();
        assert!(!why.lasting && why.reason.contains("Isolated VM is off") && why.reason.ends_with("(set as its role's target: change it there)"), "{why:?}");
        let why = place_classified(&p, Some(&off.id), &seen(&all, &[])).unwrap_err();
        assert_eq!(why.reason, "MacBook Pro's Isolated VM is off (set as its role's target: change it there)");
        // A provider removed, named alone: kept and refused, said where.
        let mut p = placing("sandbox:sbx_01JD00000000000000000000ZZ", vec![]);
        p.set_at = Some(SetAt::Project);
        let why = place_classified(&p, None, &seen(&all, &[])).unwrap_err();
        assert!(why.lasting && why.reason.starts_with("no such sandbox provider") && why.reason.ends_with("(set as its project's target: change it there)"), "{why:?}");
    }

    /// Review 1 M1: a thread kept on the machine it lives on (A) while its
    /// project names another's VM (`vm:B`) is refused for A's VM without
    /// saying it is its project's target, which names B; one whose target
    /// names A is said so. A sandbox list with none to try says where too.
    #[test]
    fn where_it_is_set_is_said_only_of_what_the_target_names() {
        let all = |_: &NodeId| true;
        let mut a = node(A, "MacBook Pro");
        a.vm.enabled = false;
        let b = node(B, "Mac mini");
        let mut p = placing(&format!("vm:{B}"), vec![a.clone(), b.clone()]);
        p.set_at = Some(SetAt::Project);
        let why = place_classified(&p, Some(&a.id), &seen(&all, &[])).unwrap_err();
        assert_eq!(why.reason, "MacBook Pro's Isolated VM is off", "B's target is not A's");
        let mut p = placing(&format!("vm:{A}"), vec![a.clone(), b]);
        p.set_at = Some(SetAt::Project);
        let why = place_classified(&p, Some(&a.id), &seen(&all, &[])).unwrap_err();
        assert_eq!(why.reason, "MacBook Pro's Isolated VM is off (set as its project's target: change it there)");
        let mut p = placing("sandbox:auto", vec![]);
        p.set_at = Some(SetAt::Workspace);
        let why = place_classified(&p, None, &seen(&all, &[])).unwrap_err();
        assert!(why.reason.ends_with("(set as where new runs start: change it there)"), "{why:?}");
    }

    /// Where a thread's target is read from: its own, else the first of its
    /// role's, its project's and the workspace's that names it; none when
    /// the machine it lives on keeps it there.
    #[test]
    fn where_a_target_is_set_is_read_in_order() {
        let vm: ExecTarget = format!("vm:{A}").parse().unwrap();
        let on: ExecTarget = format!("node:{B}").parse().unwrap();
        assert_eq!(SetAt::of(&vm, Some(&vm), Some(&vm), None, None), Some(SetAt::Thread));
        assert_eq!(SetAt::of(&on, Some(&vm), None, None, Some(&on)), None, "its own names another");
        assert_eq!(SetAt::of(&vm, None, Some(&vm), Some(&vm), Some(&vm)), Some(SetAt::Role));
        assert_eq!(SetAt::of(&vm, None, Some(&on), Some(&vm), Some(&vm)), Some(SetAt::Project));
        assert_eq!(SetAt::of(&vm, None, None, None, Some(&vm)), Some(SetAt::Workspace));
        assert_eq!(SetAt::of(&on, None, None, Some(&vm), Some(&vm)), None, "kept on its machine");
    }

    /// itm_01M9XBNJKDJERC7D0XDQNBXXND: what waiting cannot change lasts (a
    /// sandbox for a thread that stays on its machine, a node revoked or
    /// gone, a reach that leaves it out, a provider that is no more), so
    /// its turn fails at once and is never tried again for an unrelated
    /// change; a node offline, paused or off, a sandbox not connected yet,
    /// or an Isolated VM not ready passes, and is waited out.
    #[test]
    fn why_a_turn_cannot_run_where_its_target_says_lasts_or_passes() {
        let all = |_: &NodeId| true;
        let none = |_: &NodeId| false;
        let a = NodeId::parse(A).unwrap();
        let boat = provider("sbx_01JD0000000000000000000003", "boat.dev", false);
        let lasting = |p: &Placing, lives: Option<&NodeId>, seen: &Seen| {
            let unplaced = place_classified(p, lives, seen).unwrap_err();
            assert_eq!(place(p, lives, seen).unwrap_err(), unplaced.reason, "`place` says the same");
            unplaced
        };
        // The incident: it lives on the Mac, and what it inherits is a sandbox.
        let mut p = placing("sandbox:auto", vec![node(A, "MacBook Pro")]);
        p.providers = vec![boat.clone()];
        let why = lasting(&p, Some(&a), &seen(&all, &[]));
        assert!(why.lasting && why.reason.contains("stays there"), "{why:?}");
        p.target = format!("sandbox:{}", boat.id).parse().unwrap();
        let why = lasting(&p, Some(&a), &seen(&all, &[]));
        assert!(why.lasting && why.reason.contains("cannot run in a boat.dev sandbox"), "{why:?}");
        // Its own target there moves it: no refusal at all.
        p.own = true;
        assert!(place_classified(&p, Some(&a), &seen(&all, &[])).is_ok());
        // A provider gone, a node revoked or gone, a reach that leaves it out.
        p.own = false;
        p.providers.clear();
        assert!(lasting(&p, None, &seen(&all, &[])).lasting, "no such provider");
        let mut revoked = node(A, "MacBook Pro");
        revoked.revoked = true;
        let p = placing(&format!("node:{A}"), vec![revoked.clone()]);
        assert!(lasting(&p, None, &seen(&all, &[])).lasting, "named revoked");
        assert!(lasting(&p, Some(&a), &seen(&all, &[])).lasting, "lives on one revoked");
        let p = placing(&format!("node:{B}"), vec![node(B, "Hetzner CPX41")]);
        let why = lasting(&p, Some(&a), &seen(&all, &[]));
        assert!(why.lasting && why.reason.contains("removed"), "{why:?}");
        // Passing: offline, paused, a VM off or unavailable.
        let mut mac = node(A, "MacBook Pro");
        let p = placing(&format!("node:{A}"), vec![mac.clone()]);
        let why = lasting(&p, None, &seen(&none, &[]));
        assert!(!why.lasting && why.reason == "MacBook Pro is offline", "{why:?}");
        mac.state = NodeState::Paused;
        let p = placing(&format!("node:{A}"), vec![mac.clone()]);
        assert!(!lasting(&p, None, &seen(&all, &[mac.id.clone()])).lasting, "paused");
        mac.state = NodeState::Running;
        mac.vm.enabled = false;
        let p = placing(&format!("vm:{A}"), vec![mac.clone()]);
        assert!(!lasting(&p, None, &seen(&all, &[])).lasting, "its VM off, refused by the check");
        assert!(!lasting(&p, Some(&mac.id), &seen(&all, &[])).lasting, "its VM off, on the node it lives on");
        // An Isolated VM target refused by the check lasts as its failure
        // does, not by its kind (Review 1 P2-1): its node gone or revoked
        // lasts, its VM off or unavailable passes.
        let p = placing(&format!("vm:{B}"), vec![mac.clone()]);
        let why = lasting(&p, None, &seen(&all, &[]));
        assert!(why.lasting && why.reason == "no such node", "{why:?}");
        let mut gone = mac.clone();
        gone.vm.enabled = true;
        gone.revoked = true;
        let p = placing(&format!("vm:{A}"), vec![gone]);
        let why = lasting(&p, None, &seen(&all, &[]));
        assert!(why.lasting && why.reason.contains("revoked"), "{why:?}");
        mac.vm.enabled = true;
        mac.microvm = Some(VmReport::unavailable(pill_proto::VmDriverKind::None, "no KVM"));
        let p = placing(&format!("vm:{A}"), vec![mac.clone()]);
        assert!(!lasting(&p, None, &seen(&all, &[])).lasting, "its VM unavailable");
    }

    #[test]
    fn a_thread_stays_on_its_machine_and_takes_the_targets_kind_there() {
        let all = |_: &NodeId| true;
        let a = NodeId::parse(A).unwrap();
        // Its project now says another node's VM: it stays on A, isolated.
        let p = placing(&format!("vm:{B}"), vec![node(A, "MacBook Pro"), node(B, "Hetzner CPX41")]);
        let (n, iso) = resolve(&p, Some(&a), &seen(&all, &[])).unwrap();
        assert_eq!((n, iso.is_some()), (a.clone(), true));
        let p = placing(&format!("node:{B}"), vec![node(A, "MacBook Pro"), node(B, "Hetzner CPX41")]);
        assert_eq!(resolve(&p, Some(&a), &seen(&all, &[])).unwrap(), (a, None));
    }

    /// Thread Mobility Slice 2: a thread's own target moves it off the
    /// machine it lives on, to another machine, that machine's VM, or a
    /// cloud sandbox of its own; its own machine (directly or in its VM)
    /// keeps it there. An inherited one still never does (above).
    #[test]
    fn a_threads_own_target_moves_it_off_the_machine_it_lives_on() {
        let all = |_: &NodeId| true;
        let (a, b) = (NodeId::parse(A).unwrap(), NodeId::parse(B).unwrap());
        let nodes = || vec![node(A, "MacBook Pro"), node(B, "Hetzner CPX41")];
        let mut p = placing(&format!("node:{B}"), nodes());
        p.own = true;
        assert_eq!(resolve(&p, Some(&a), &seen(&all, &[])).unwrap(), (b.clone(), None), "machine A to machine B");
        p.target = format!("vm:{B}").parse().unwrap();
        let (n, iso) = resolve(&p, Some(&a), &seen(&all, &[])).unwrap();
        assert_eq!((n, iso.is_some()), (b.clone(), true), "machine A to B's Isolated VM");
        p.target = format!("vm:{A}").parse().unwrap();
        let (n, iso) = resolve(&p, Some(&a), &seen(&all, &[])).unwrap();
        assert_eq!((n, iso.is_some()), (a.clone(), true), "its own machine's VM keeps it there");
        // And back from B to A.
        p.target = format!("node:{A}").parse().unwrap();
        assert_eq!(resolve(&p, Some(&b), &seen(&all, &[])).unwrap(), (a.clone(), None), "B back to A");
        // To a cloud sandbox of its own, and to sandboxes tried in order.
        let boat = provider("sbx_01JD0000000000000000000003", "boat.dev", false);
        p.providers = vec![boat.clone()];
        p.target = format!("sandbox:{}", boat.id).parse().unwrap();
        assert_eq!(place(&p, Some(&a), &seen(&all, &[])).unwrap(), Placement::Sandbox { candidates: vec![boat.clone()] });
        p.target = ExecTarget::SandboxAuto;
        assert_eq!(place(&p, Some(&a), &seen(&all, &[])).unwrap(), Placement::Sandbox { candidates: vec![boat] });
        // A machine still has to be up to take it.
        p.target = format!("node:{B}").parse().unwrap();
        let only_a = |n: &NodeId| n == &a;
        assert!(resolve(&p, Some(&a), &seen(&only_a, &[])).unwrap_err().contains("offline"));
    }

    #[test]
    fn a_provider_that_runs_threads_places_a_thread_in_a_sandbox_of_its_own_with_no_node_row() {
        let boat = provider("sbx_01JD0000000000000000000003", "boat.dev", false);
        // No node at all, none connected: the thread runs in its own sandbox.
        let mut p = placing("sandbox:sbx_01JD0000000000000000000003", vec![node(A, "MacBook Pro")]);
        p.providers = vec![boat.clone()];
        let none = |_: &NodeId| false;
        assert_eq!(place(&p, None, &seen(&none, &[])).unwrap(), Placement::Sandbox { candidates: vec![boat.clone()] });
        assert!(resolve(&p, None, &seen(&none, &[])).unwrap_err().contains("a boat.dev sandbox of its own"));
        // A thread that lives on a machine still never runs there for it.
        let all = |_: &NodeId| true;
        assert!(place(&p, Some(&NodeId::parse(A).unwrap()), &seen(&all, &[])).unwrap_err().contains("cannot run in a boat.dev sandbox"));
        // A provider that is gone is no place.
        p.providers.clear();
        assert!(place(&p, None, &seen(&all, &[])).unwrap_err().contains("no such sandbox provider"));
    }

    #[test]
    fn sandboxes_tried_in_order_place_a_thread_in_one_of_its_own_and_never_on_a_machine() {
        let boat = provider("sbx_01JD0000000000000000000003", "boat.dev", false);
        let mut lab = provider("sbx_01JD0000000000000000000004", "Lab Sandbox", false);
        lab.capabilities = pill_proto::SandboxCapabilities { endpoint: true, resume: true, isolated: true, closed_inbound: None, endpoint_revoke: false, ..Default::default() };
        let jobs = provider("sbx_01JD0000000000000000000005", "Jobs", false);
        let none = |_: &NodeId| false;
        let mut p = placing("sandbox:auto", vec![node(A, "MacBook Pro")]);
        p.providers = vec![lab.clone(), jobs.clone(), boat.clone()];
        // In the workspace's order, only those that run threads.
        assert_eq!(place(&p, None, &seen(&none, &[])).unwrap(), Placement::Sandbox { candidates: vec![lab.clone(), boat.clone()] });
        // A list, in its own order.
        p.target = format!("sandbox:{},{}", boat.id, lab.id).parse().unwrap();
        assert_eq!(place(&p, None, &seen(&none, &[])).unwrap(), Placement::Sandbox { candidates: vec![boat.clone(), lab.clone()] });
        assert!(resolve(&p, None, &seen(&none, &[])).is_err(), "never a node");
        // One for jobs alone in the list: refused, never its pool.
        p.target = format!("sandbox:{},{}", jobs.id, lab.id).parse().unwrap();
        assert!(place(&p, None, &seen(&none, &[])).unwrap_err().contains("Jobs runs no thread"));
        // A thread that lives on a machine stays there.
        p.target = ExecTarget::SandboxAuto;
        let all = |_: &NodeId| true;
        assert!(place(&p, Some(&NodeId::parse(A).unwrap()), &seen(&all, &[])).unwrap_err().contains("stays there"));
        // None that runs threads: nowhere.
        p.providers = vec![jobs];
        assert!(place(&p, None, &seen(&all, &[])).is_err());
    }

    #[test]
    fn a_sandbox_target_takes_the_least_busy_connected_sandbox() {
        // A plugin for jobs alone: its threads run only in its sandboxes that run a node.
        let provider = SandboxProvider {
            reach: Default::default(),
            id: SandboxProviderId::parse("sbx_01JD0000000000000000000003").unwrap(),
            name: "boat.dev".into(),
            kind: SandboxKind::Custom,
            plugin: "/opt/pill-sandbox-pool".into(),
            credential: None,
            fields: Default::default(),
            count: None,
            checked_at: None,
            added_at: 0,
            use_for_heavy_jobs: false,
            package: None,
            setup_url: None,
            tier: None,
            capabilities: Default::default(),
            resources: Default::default(),
            sizing: Default::default(),
            default_image: None,
        };
        let mut one = node(A, "bt-1");
        one.sandbox = Some(provider.id.clone());
        let mut two = node(B, "bt-2");
        two.sandbox = Some(provider.id.clone());
        let mut p = placing("sandbox:sbx_01JD0000000000000000000003", vec![one, two]);
        p.providers = vec![provider];
        let all = |_: &NodeId| true;
        let busy_a = |n: &NodeId| usize::from(n.as_str() == A);
        let (n, iso) = resolve(&p, None, &Seen { online: &all, withheld: &[], load: &busy_a, network: &all }).unwrap();
        assert_eq!((n.as_str(), iso), (B, None));
        let none = |_: &NodeId| false;
        assert_eq!(resolve(&p, None, &seen(&none, &[])).unwrap_err(), "no boat.dev sandbox is connected yet");
    }

    #[test]
    fn only_a_thread_of_the_owner_with_no_target_of_its_own_keeps_where_it_lives_against_what_it_inherits() {
        let mac = NodeId::parse(A).unwrap();
        let p = SandboxProviderId::parse("sbx_01JD0000000000000000000003").unwrap();
        let sandbox = ExecTarget::SandboxAuto;
        // The owner's thread (no tag, or the owner's own conversation) on a
        // machine, naming nothing: it may stay there.
        assert_eq!(bound_on(None, Some(&mac), None, None, None), Some(Lives::Node(&mac)));
        assert_eq!(bound_on(None, Some(&mac), None, Some(&tag(Tier::Owner)), None), Some(Lives::Node(&mac)));
        // In a cloud sandbox of its own, naming nothing: it may stay there
        // too. A machine it lives on is said first (the record never holds
        // both).
        assert_eq!(bound_on(None, None, Some(&p), None, None), Some(Lives::Sandbox(&p)));
        assert_eq!(bound_on(None, None, Some(&p), Some(&tag(Tier::Owner)), None), Some(Lives::Sandbox(&p)));
        assert_eq!(bound_on(None, Some(&mac), Some(&p), None, None), Some(Lives::Node(&mac)));
        // A target of its own is never widened; a thread living nowhere yet
        // inherits as before.
        assert_eq!(bound_on(Some(&sandbox), Some(&mac), None, None, None), None);
        assert_eq!(bound_on(Some(&ExecTarget::Node { node: mac.clone() }), None, Some(&p), None, None), None);
        assert_eq!(bound_on(None, None, None, None, None), None);
        // A contact's conversation runs only where its contact is set to.
        for tier in [Tier::Trusted, Tier::ReadOnly, Tier::Custom] {
            assert_eq!(bound_on(None, Some(&mac), None, Some(&tag(tier)), None), None, "{tier:?}");
            assert_eq!(bound_on(None, None, Some(&p), Some(&tag(tier)), None), None, "{tier:?}");
        }
    }

    #[test]
    fn a_thread_on_a_machine_of_its_own_never_runs_there_directly_for_a_sandbox_target() {
        let provider = SandboxProvider {
            reach: Default::default(),
            id: SandboxProviderId::parse("sbx_01JD0000000000000000000003").unwrap(),
            name: "boat.dev".into(),
            kind: SandboxKind::Integrated,
            plugin: "boat.dev".into(),
            credential: None,
            fields: Default::default(),
            count: None,
            checked_at: None,
            added_at: 0,
            use_for_heavy_jobs: false,
            package: None,
            setup_url: None,
            tier: None,
            capabilities: Default::default(),
            resources: Default::default(),
            sizing: Default::default(),
            default_image: None,
        };
        let all = |_: &NodeId| true;
        let mac = node(A, "MacBook Pro");
        let mut sandbox = node(B, "bt-1");
        sandbox.sandbox = Some(provider.id.clone());
        let mut p = placing("sandbox:sbx_01JD0000000000000000000003", vec![mac.clone(), sandbox.clone()]);
        p.providers = vec![provider];
        // Living on the Mac, the turn is refused, never run on the Mac.
        let why = resolve(&p, Some(&mac.id), &seen(&all, &[])).unwrap_err();
        assert!(why.contains("cannot run in a boat.dev sandbox"), "{why}");
        // Living in one of the provider's sandboxes, it runs there.
        assert_eq!(resolve(&p, Some(&sandbox.id), &seen(&all, &[])).unwrap(), (sandbox.id.clone(), None));
        // Another provider's sandbox is no better than a machine.
        p.nodes[1].sandbox = Some(SandboxProviderId::parse("sbx_01JD0000000000000000000004").unwrap());
        assert!(resolve(&p, Some(&sandbox.id), &seen(&all, &[])).is_err());
    }

    /// itm_01MACJR8EMC7388WNGZNVS5GV7 (n1): a thread living in one of a
    /// provider's pool sandboxes runs there only while the provider is
    /// still there and its reach still covers the thread's work; narrowed
    /// or gone, the turn fails closed and lasts, whatever target kept it on
    /// that node: the provider's own (kept or inherited), or an inherited
    /// machine or Isolated VM. A provider that runs threads or one for jobs
    /// alone, the same.
    #[test]
    fn a_thread_in_a_providers_sandbox_runs_there_only_while_the_provider_reaches_it() {
        let all = |_: &NodeId| true;
        let ours = ProjectId::parse("prj_01JD0000000000000000000005").unwrap();
        let theirs = ProjectId::parse("prj_01JD0000000000000000000006").unwrap();
        let only = |project: &ProjectId| Some(pill_proto::Reach { projects: pill_proto::ProjectReach::Only { projects: vec![project.clone()] }, ..pill_proto::Reach::nowhere() });
        let boat = provider("sbx_01JD0000000000000000000003", "boat.dev", false);
        let lab = provider("sbx_01JD0000000000000000000004", "Lab", false);
        assert!(boat.supports_threads() && !lab.supports_threads());
        for pool in [boat, lab] {
            let mut sandbox = node(B, "bt-1");
            sandbox.sandbox = Some(pool.id.clone());
            let lives = sandbox.id.clone();
            // Its provider's own target, kept or inherited; a machine's or
            // its VM's, inherited (a target of its own would move it there).
            let targets = [(format!("sandbox:{}", pool.id), true), (format!("sandbox:{}", pool.id), false), (format!("node:{A}"), false), (format!("vm:{A}"), false)];
            for (target, own) in targets {
                let case = format!("{} / {target} / own={own}", pool.name);
                let mut p = placing(&target, vec![node(A, "MacBook Pro"), sandbox.clone()]);
                p.own = own;
                p.reaching = Reaching::work(pill_proto::ReachCtx { project: Some(ours.clone()), ..Default::default() });
                let with_reach = |p: &mut Placing, reach: Option<pill_proto::Reach>| {
                    let mut pool = pool.clone();
                    pool.reach = reach;
                    p.providers = vec![pool];
                };
                let lasting = |p: &Placing, why: &str| {
                    let unplaced = place_classified(p, Some(&lives), &seen(&all, &[])).unwrap_err();
                    assert!(unplaced.lasting && unplaced.reason.contains(why), "{case}: {unplaced:?}");
                    assert_eq!(place(p, Some(&lives), &seen(&all, &[])).unwrap_err(), unplaced.reason, "{case}: `place` says the same");
                };
                // Reaching everywhere, or naming its project: it runs where it lives.
                with_reach(&mut p, None);
                assert!(matches!(place(&p, Some(&lives), &seen(&all, &[])), Ok(Placement::Node(ref n, _)) if n == &lives), "{case}: no reach set");
                with_reach(&mut p, only(&ours));
                assert!(matches!(place(&p, Some(&lives), &seen(&all, &[])), Ok(Placement::Node(ref n, _)) if n == &lives), "{case}: reach names its project");
                // Narrowed to another project only, or to nowhere: fails closed.
                with_reach(&mut p, only(&theirs));
                lasting(&p, "does not reach");
                with_reach(&mut p, Some(pill_proto::Reach::nowhere()));
                lasting(&p, "does not reach");
                // The provider removed: never its old sandbox, and the
                // way out is its own target, not adding a provider back
                // in Places (itm_01MAD5GE9VH6BZ1K7EQ2DMTSGH, m-a).
                p.providers.clear();
                lasting(&p, "bt-1 runs in a sandbox whose provider was removed");
                let why = place(&p, Some(&lives), &seen(&all, &[])).unwrap_err();
                assert!(why.contains("`thread_set_target`") && !why.contains("Places first"), "{case}: {why}");
            }
        }
    }

    /// boat.dev, integrated, runs threads; any other is a plugin for jobs alone.
    fn provider(id: &str, name: &str, heavy: bool) -> SandboxProvider {
        let boat = name == "boat.dev";
        SandboxProvider {
            reach: Default::default(),
            id: SandboxProviderId::parse(id).unwrap(),
            name: name.into(),
            kind: if boat { SandboxKind::Integrated } else { SandboxKind::Custom },
            plugin: if boat { "boat.dev".into() } else { format!("/opt/{name}") },
            credential: None,
            fields: Default::default(),
            count: None,
            checked_at: None,
            added_at: 0,
            use_for_heavy_jobs: heavy,
            package: None,
            setup_url: None,
            tier: None,
            capabilities: Default::default(),
            resources: Default::default(),
            sizing: Default::default(),
            default_image: None,
        }
    }

    /// Sealed work sent to a provider's pool is refused for good, for want
    /// of any of its sandboxes that reaches it, whether it has one or none:
    /// an Agent-Managed server of the work's own project, which reaches it,
    /// is none of them though its row names that provider ([`Places::pool`]),
    /// so the work never waits for a sandbox to connect.
    #[test]
    fn an_agent_managed_server_is_no_pool_sandbox_that_reaches_sealed_work() {
        let all = |_: &NodeId| true;
        let project = ProjectId::parse("prj_01JD0000000000000000000005").unwrap();
        let pool = provider("sbx_01JD0000000000000000000004", "Lab", false);
        assert!(!pool.supports_threads(), "the premise: a pool, for jobs alone");
        let mut p = placing(&format!("sandbox:{}", pool.id), vec![]);
        let side = pill_proto::ReachCtx { project: Some(project.clone()), sealed: true, root: Some(p.thread.clone()), ..Default::default() };
        p.reaching = Reaching { own: side.clone(), root: side, between: vec![] };
        p.providers = vec![pool.clone()];
        let mut server = node(A, "Staging web");
        server.sandbox = Some(pool.id.clone());
        server.agent_managed = Some(serde_json::from_value(json!({ "integration_id": "hetzner-cloud", "integration_name": "Hetzner Cloud", "profile_id": "ipf_01JD0000000000000000000006", "label": "Staging web", "owner_project": project, "created_at": 0 })).unwrap());
        assert!(machine_reaches(&p.providers, &p.places, &server.id, Some(&server), false, &p.reaching), "the premise: it reaches its project's work");
        let mut sandbox = node(B, "lab-1");
        sandbox.sandbox = Some(pool.id.clone());
        for nodes in [vec![], vec![server.clone()], vec![sandbox.clone()], vec![server, sandbox]] {
            let names: Vec<String> = nodes.iter().map(|n| n.name.clone()).collect();
            p.nodes = nodes;
            assert_eq!(place_classified(&p, None, &seen(&all, &[])).unwrap_err(), Unplaced::lasting(pill_record::POOL_SEALED), "{names:?}");
        }
    }

    /// What a machine a thread lives on says when it does not reach its
    /// work: a pool sandbox what would let sealed work run, whatever kind of
    /// target keeps it there; a machine whether it is itself or its VM.
    #[test]
    fn a_machine_out_of_reach_says_which_it_is() {
        let all = |_: &NodeId| true;
        let pool = provider("sbx_01JD0000000000000000000004", "Lab", false);
        let mut sandbox = node(B, "lab-1");
        sandbox.sandbox = Some(pool.id.clone());
        let (a, b) = (NodeId::parse(A).unwrap(), sandbox.id.clone());
        for (target, on, says) in [
            (format!("sandbox:{}", pool.id), &b, pill_record::POOL_SEALED),
            (format!("node:{B}"), &b, pill_record::POOL_SEALED),
            (format!("vm:{A}"), &a, "MacBook Pro's Isolated VM does not reach this thread"),
            (format!("node:{A}"), &a, "MacBook Pro does not reach this thread"),
        ] {
            let mut p = placing(&target, vec![node(A, "MacBook Pro"), sandbox.clone()]);
            let side = pill_proto::ReachCtx { sealed: true, root: Some(p.thread.clone()), ..Default::default() };
            p.reaching = Reaching { own: side.clone(), root: side, between: vec![] };
            p.providers = vec![pool.clone()];
            let why = place_classified(&p, Some(on), &seen(&all, &[])).unwrap_err();
            assert!(why.lasting && why.reason == says, "{target}: {why:?}");
        }
    }

    /// A provider whose plugin runs on the hub runs jobs in sandboxes it
    /// makes on demand, with none connected; threads still wait for one,
    /// and say so in words that do not claim nothing runs there. One whose
    /// plugin cannot run says why, and so does a paused hub.
    #[test]
    fn a_provider_whose_plugin_runs_takes_jobs_on_demand_with_no_sandbox_connected() {
        let boat = provider("sbx_01JD0000000000000000000003", "boat.dev", true);
        let lab = provider("sbx_01JD0000000000000000000004", "Lab", false);
        let providers = vec![boat.clone(), lab.clone()];
        let nodes = vec![node(A, "MacBook Pro")];
        let all = |_: &NodeId| true;
        let view = Places { providers: &providers, nodes: &nodes, places: &[], local: None, hub_running: true, online: &all };
        let lab_id = lab.id.clone();
        let runs = move |p: &SandboxProvider| if p.id == lab_id { Err("its plugin cannot be run on the hub's machine (/opt/lab)".to_owned()) } else { Ok(()) };
        let mut targets = view.targets(None, None);
        sandbox_jobs(&mut targets, &providers, &Default::default(), 0, None, true, &runs);
        let boat_t = targets.find(&ExecTarget::Sandbox { provider: boat.id.clone() }).unwrap();
        assert!(boat_t.available, "boat.dev makes a thread's sandbox on demand: none needs to be connected");
        assert_eq!(boat_t.jobs, Some(pill_proto::SandboxJobs { available: true, reason: None, heavy: true, pinned_only: false, pinned_until: None }));
        assert_eq!(boat_t.reason, None);
        let lab_t = targets.find(&ExecTarget::Sandbox { provider: lab.id.clone() }).unwrap();
        let jobs = lab_t.jobs.clone().unwrap();
        assert!(!jobs.available && !jobs.heavy && jobs.reason.unwrap().contains("cannot be run"));
        assert_eq!(lab_t.reason.as_deref(), Some("no Lab sandbox is connected yet"), "a provider that cannot run jobs keeps its words");
        // The hub paused: nothing starts, jobs neither.
        let mut paused = view.targets(None, None);
        sandbox_jobs(&mut paused, &providers, &Default::default(), 0, None, false, &runs);
        let jobs = paused.find(&ExecTarget::Sandbox { provider: boat.id.clone() }).unwrap().jobs.clone().unwrap();
        assert_eq!((jobs.available, jobs.reason.as_deref()), (false, Some("the hub is paused")));
        // A provider that runs threads, whose plugin the hub cannot run,
        // takes no thread either, and says why.
        let mut cloud = provider("sbx_01JD0000000000000000000005", "Cloud", false);
        cloud.capabilities = pill_proto::SandboxCapabilities { endpoint: true, resume: true, isolated: true, closed_inbound: None, endpoint_revoke: false, ..Default::default() };
        let with_cloud = vec![boat.clone(), lab.clone(), cloud.clone()];
        let view2 = Places { providers: &with_cloud, nodes: &nodes, places: &[], local: None, hub_running: true, online: &all };
        let cloud_id = cloud.id.clone();
        let broken = move |p: &SandboxProvider| if p.id == cloud_id { Err("its plugin cannot be run on the hub's machine (/opt/Cloud)".to_owned()) } else { Ok(()) };
        let mut t2 = view2.targets(None, None);
        assert!(t2.find(&ExecTarget::Sandbox { provider: cloud.id.clone() }).unwrap().available);
        sandbox_jobs(&mut t2, &with_cloud, &Default::default(), 0, None, true, &broken);
        let cloud_t = t2.find(&ExecTarget::Sandbox { provider: cloud.id.clone() }).unwrap();
        assert!(!cloud_t.available && cloud_t.reason.as_deref().unwrap().contains("cannot be run"), "{cloud_t:?}");
        assert_eq!(t2.safest, Some(ExecTarget::Sandbox { provider: boat.id.clone() }));
        // Machines are not sandbox providers and say nothing of jobs.
        assert!(targets.find(&format!("node:{A}").parse().unwrap()).unwrap().jobs.is_none());
        // A thread that stays on its machine keeps saying so.
        let mut staying = view.targets(None, None);
        stays_on(&mut staying, &NodeId::parse(A).unwrap(), &nodes);
        for t in staying.groups.iter_mut().flat_map(|g| g.targets.iter_mut()).filter(|t| t.kind == TargetKind::Sandbox) {
            t.reason = Some("this thread runs on MacBook Pro and stays there".into());
        }
        sandbox_jobs(&mut staying, &providers, &Default::default(), 0, None, true, &runs);
        let boat_t = staying.find(&ExecTarget::Sandbox { provider: boat.id.clone() }).unwrap();
        assert_eq!(boat_t.reason.as_deref(), Some("this thread runs on MacBook Pro and stays there"));
        assert!(boat_t.jobs.as_ref().unwrap().available);
    }

    /// #48008: a provider lately seen paused by its operator runs neither
    /// threads nor jobs, and says why; several tried in order still take a
    /// thread while another of them is not paused, and the safest target is
    /// never the paused one. With none paused, nothing changes.
    #[test]
    fn a_provider_paused_by_its_operator_is_shown_unavailable_while_auto_stays_available() {
        let threads = pill_proto::SandboxCapabilities { endpoint: true, resume: true, isolated: true, closed_inbound: None, endpoint_revoke: false, ..Default::default() };
        let mut home = provider("sbx_01JD0000000000000000000004", "Home Sandbox", false);
        home.capabilities = threads.clone();
        let mut boat = provider("sbx_01JD0000000000000000000003", "boat.dev", true);
        boat.capabilities = threads;
        let providers = vec![home.clone(), boat.clone()];
        let nodes = vec![node(A, "MacBook Pro")];
        let all = |_: &NodeId| true;
        let view = Places { providers: &providers, nodes: &nodes, places: &[], local: None, hub_running: true, online: &all };
        let plugin_ok = |_: &SandboxProvider| Ok(());
        let home_id = home.id.clone();
        let home_paused = move |id: &SandboxProviderId| (id == &home_id).then(|| "provider_paused: resume: home-sandboxd is paused by operator".to_owned());
        let none_paused = |_: &SandboxProviderId| None;
        let all_paused = |_: &SandboxProviderId| Some("provider is paused".to_owned());

        // None paused: as before.
        let mut fine = view.targets(None, None);
        sandbox_jobs(&mut fine, &providers, &Default::default(), 0, None, true, &|p: &SandboxProvider| runs_unpaused(p, &plugin_ok, &none_paused));
        for id in [&home.id, &boat.id] {
            let t = fine.find(&ExecTarget::Sandbox { provider: id.clone() }).unwrap();
            assert!(t.available && t.jobs.as_ref().unwrap().available, "{t:?}");
        }
        assert!(fine.find(&ExecTarget::SandboxAuto).unwrap().available);
        assert_eq!(fine.safest, Some(ExecTarget::Sandbox { provider: home.id.clone() }), "the first that runs threads, unpaused");

        // Home Sandbox paused: it takes nothing, and says why; auto stays.
        let mut t = view.targets(None, None);
        sandbox_jobs(&mut t, &providers, &Default::default(), 0, None, true, &|p: &SandboxProvider| runs_unpaused(p, &plugin_ok, &home_paused));
        let home_t = t.find(&ExecTarget::Sandbox { provider: home.id.clone() }).unwrap();
        assert!(!home_t.available, "{home_t:?}");
        assert!(home_t.reason.as_deref().unwrap().contains("Home Sandbox is paused by its operator"), "{home_t:?}");
        let jobs = home_t.jobs.clone().unwrap();
        assert!(!jobs.available && jobs.reason.unwrap().contains("paused by operator"));
        let boat_t = t.find(&ExecTarget::Sandbox { provider: boat.id.clone() }).unwrap();
        assert!(boat_t.available && boat_t.jobs.as_ref().unwrap().available, "{boat_t:?}");
        let auto = t.find(&ExecTarget::SandboxAuto).unwrap();
        assert!(auto.available, "boat.dev still takes a thread: {auto:?}");
        let chain = ExecTarget::SandboxChain { providers: vec![home.id.clone(), boat.id.clone()] };
        assert!(pill_proto::targets::thread_candidates_for(&chain, &providers, false, None).iter().any(|p| runs_unpaused(p, &plugin_ok, &home_paused).is_ok()), "a chain through boat.dev still runs");
        assert_eq!(t.safest, Some(ExecTarget::Sandbox { provider: boat.id.clone() }), "never the paused one");

        // Every one paused: auto takes none either, and says why.
        let mut none = view.targets(None, None);
        sandbox_jobs(&mut none, &providers, &Default::default(), 0, None, true, &|p: &SandboxProvider| runs_unpaused(p, &plugin_ok, &all_paused));
        let auto = none.find(&ExecTarget::SandboxAuto).unwrap();
        assert!(!auto.available && auto.reason.as_deref().unwrap().contains("paused by its operator"), "{auto:?}");

        // A plugin that cannot run says so first.
        let broken = |_: &SandboxProvider| Err("its plugin cannot be run on the hub's machine (/opt/x)".to_owned());
        assert_eq!(runs_unpaused(&home, &broken, &home_paused).unwrap_err(), "its plugin cannot be run on the hub's machine (/opt/x)");
    }

    /// Slice 1 P2-2: the heavy-job default a thread is told of is the first
    /// heavy-job provider in its work's reach, as its jobs run
    /// (`sandbox_jobs::job_providers_for`); the member is told the first.
    #[test]
    fn the_heavy_job_default_is_the_first_provider_in_reach() {
        let p1 = pill_proto::ProjectId::parse("prj_01JD0000000000000000000001").unwrap();
        let p2 = pill_proto::ProjectId::parse("prj_01JD0000000000000000000002").unwrap();
        let mut lab = provider("sbx_01JD0000000000000000000004", "Lab", true);
        lab.reach = Some(pill_proto::Reach { projects: pill_proto::ProjectReach::Only { projects: vec![p1.clone()] }, ..pill_proto::Reach::nowhere() });
        let boat = provider("sbx_01JD0000000000000000000003", "boat.dev", true);
        let providers = vec![lab.clone(), boat.clone()];
        let nodes = vec![node(A, "MacBook Pro")];
        let all = |_: &NodeId| true;
        let view = Places { providers: &providers, nodes: &nodes, places: &[], local: None, hub_running: true, online: &all };
        let runs = |_: &SandboxProvider| Ok(());
        let work = |p: &pill_proto::ProjectId| Reaching::work(pill_proto::ReachCtx { project: Some(p.clone()), ..Default::default() });
        let heavy = |reaching: Option<&Reaching>| -> Vec<SandboxProviderId> {
            let mut targets = view.targets(reaching, None);
            sandbox_jobs(&mut targets, &providers, &Default::default(), 0, reaching, true, &runs);
            targets
                .groups
                .iter()
                .flat_map(|g| g.targets.iter())
                .filter(|t| t.jobs.as_ref().is_some_and(|j| j.heavy))
                .filter_map(|t| match &t.target {
                    ExecTarget::Sandbox { provider } => Some(provider.clone()),
                    _ => None,
                })
                .collect()
        };
        let (mine, other) = (work(&p1), work(&p2));
        assert_eq!(heavy(Some(&mine)).as_slice(), std::slice::from_ref(&lab.id));
        assert_eq!(heavy(Some(&other)).as_slice(), std::slice::from_ref(&boat.id), "Lab leaves it out: boat.dev is where its jobs run");
        assert_eq!(heavy(None).as_slice(), std::slice::from_ref(&lab.id), "the member: the first");
    }

    /// A provider that is pinned-only now says so, and until when, and is
    /// not where a job that names none runs while another is; its time up,
    /// or taking no heavy jobs, it says nothing of it.
    #[test]
    fn a_pinned_only_provider_says_so_and_is_no_jobs_default() {
        use pill_proto::places::{ProviderJobLimits, ProviderJobRouting, SandboxJobLimits};
        let lab = provider("sbx_01JD0000000000000000000004", "Lab", true);
        let boat = provider("sbx_01JD0000000000000000000003", "boat.dev", true);
        let nodes = vec![node(A, "MacBook Pro")];
        let all = |_: &NodeId| true;
        let said = |providers: &[SandboxProvider], limits: &SandboxJobLimits, now: Millis| -> Vec<(bool, bool, Option<Millis>)> {
            let view = Places { providers, nodes: &nodes, places: &[], local: None, hub_running: true, online: &all };
            let mut targets = view.targets(None, None);
            sandbox_jobs(&mut targets, providers, limits, now, None, true, &|_: &SandboxProvider| Ok(()));
            providers.iter().map(|p| targets.find(&ExecTarget::Sandbox { provider: p.id.clone() }).unwrap().jobs.clone().unwrap()).map(|j| (j.heavy, j.pinned_only, j.pinned_until)).collect()
        };
        let aside = |until: Option<Millis>| ProviderJobLimits { routing: Some(ProviderJobRouting::PinnedOnly), pinned_until: until, ..Default::default() };
        let mut limits = SandboxJobLimits::default();
        let providers = vec![lab.clone(), boat.clone()];
        assert_eq!(said(&providers, &limits, 5), [(true, false, None), (false, false, None)]);
        limits.providers.insert(lab.id.clone(), aside(None));
        assert_eq!(said(&providers, &limits, 5), [(false, true, None), (true, false, None)]);
        limits.providers.insert(lab.id.clone(), aside(Some(10)));
        assert_eq!(said(&providers, &limits, 9), [(false, true, Some(10)), (true, false, None)]);
        assert_eq!(said(&providers, &limits, 10), [(true, false, None), (false, false, None)], "its time is up");
        limits.providers.insert(boat.id.clone(), aside(None));
        assert_eq!(said(&providers, &limits, 9), [(false, true, Some(10)), (false, true, None)], "neither takes one that names none");
        let idle = SandboxProvider { use_for_heavy_jobs: false, ..lab.clone() };
        assert_eq!(said(&[idle], &limits, 9), [(false, false, None)]);
        let quiet = serde_json::to_value(pill_proto::SandboxJobs { available: true, reason: None, heavy: false, pinned_only: false, pinned_until: None }).unwrap();
        assert_eq!(quiet, json!({ "available": true }), "nothing more is said where there is nothing to say");
    }

    /// With no gateway sandboxes reach, every sandbox target that takes
    /// threads says so, and only those; with one, nothing is added to them.
    #[test]
    fn sandbox_targets_say_when_their_threads_have_no_model_access() {
        let boat = provider("sbx_01JD0000000000000000000003", "boat.dev", true);
        let lab = provider("sbx_01JD0000000000000000000004", "Lab", false);
        let providers = vec![boat.clone(), lab.clone()];
        let nodes = vec![node(A, "MacBook Pro")];
        let all = |_: &NodeId| true;
        let view = Places { providers: &providers, nodes: &nodes, places: &[], local: None, hub_running: true, online: &all };
        let targets = view.targets(None, None);
        let warning = "threads in cloud sandboxes have no model access: the hub's gateway listens on 100.64.0.10:7422 and on no loopback address";
        let mut answer = serde_json::to_value(&targets).unwrap();
        model_access(&mut answer, &targets, &providers, json!({ "ready": false, "warning": warning }));
        assert_eq!(answer["sandbox_model_access"]["ready"], false);
        assert_eq!(answer["sandbox_model_access"]["warning"], warning);
        let find = |answer: &Value, target: String| answer["groups"].as_array().unwrap().iter().flat_map(|g| g["targets"].as_array().unwrap().iter()).find(|t| t["target"] == target).cloned().unwrap();
        assert_eq!(find(&answer, format!("sandbox:{}", boat.id))["model_access_warning"], warning);
        assert!(find(&answer, format!("sandbox:{}", lab.id)).get("model_access_warning").is_none(), "a provider for jobs alone runs no thread");
        assert!(find(&answer, format!("node:{A}")).get("model_access_warning").is_none());
        // Reachable: said beside the targets, and nothing on them.
        let mut fine = serde_json::to_value(&targets).unwrap();
        model_access(&mut fine, &targets, &providers, json!({ "ready": true, "gateway": "http://127.0.0.1:7422" }));
        assert_eq!(fine["sandbox_model_access"]["ready"], true);
        assert!(find(&fine, format!("sandbox:{}", boat.id)).get("model_access_warning").is_none());
    }

    /// A sandbox link serving another release than the hub's is said beside
    /// the targets and on its provider's target; one that matches adds
    /// nothing to it.
    #[test]
    fn sandbox_targets_say_when_a_link_serves_another_release() {
        let boat = provider("sbx_01JD0000000000000000000003", "boat.dev", true);
        let lab = provider("sbx_01JD0000000000000000000004", "Lab", true);
        let providers = vec![boat.clone(), lab.clone()];
        let nodes = vec![node(A, "MacBook Pro")];
        let all = |_: &NodeId| true;
        let view = Places { providers: &providers, nodes: &nodes, places: &[], local: None, hub_running: true, online: &all };
        let targets = view.targets(None, None);
        let mismatch = "pill-node 0.1.1-redpill.10 in this sandbox, not the hub's release 0.1.1-redpill.13";
        let versions = json!({
            "hub_release": "0.1.1-redpill.13",
            "links": [
                { "thread": "thr_a", "provider": boat.id.to_string(), "version": "0.1.1-redpill.10", "matches": false, "mismatch": mismatch },
                { "thread": "thr_b", "provider": lab.id.to_string(), "version": "0.1.1-redpill.13", "matches": true },
            ],
            "mismatched": 1,
        });
        let mut answer = serde_json::to_value(&targets).unwrap();
        sandbox_node(&mut answer, versions);
        assert_eq!(answer["sandbox_node"]["mismatched"], 1);
        assert_eq!(answer["sandbox_node"]["hub_release"], "0.1.1-redpill.13");
        let find = |answer: &Value, target: String| answer["groups"].as_array().unwrap().iter().flat_map(|g| g["targets"].as_array().unwrap().iter()).find(|t| t["target"] == target).cloned().unwrap();
        assert_eq!(find(&answer, format!("sandbox:{}", boat.id))["sandbox_node_mismatch"], mismatch);
        assert!(find(&answer, format!("sandbox:{}", lab.id)).get("sandbox_node_mismatch").is_none());
    }

    /// R5: only the member and the hub see every sandbox's link in
    /// `places.targets`; a thread its own; a routine's run, an outside
    /// caller and a page none, so no other thread's id reaches them.
    #[test]
    fn only_the_member_and_the_hub_see_every_sandboxs_link() {
        use crate::sandbox_links::NodeView;
        let mut ids = pill_proto::IdGen::new();
        let (mine, other): (pill_proto::ThreadId, pill_proto::ThreadId) = (ids.id(1), ids.id(2));
        let member = Actor::Member { member: ids.id(3) };
        assert_eq!(node_view(&member), NodeView::All);
        assert_eq!(node_view(&Actor::Hub), NodeView::All);
        let thread = Actor::Thread { thread: mine.clone() };
        assert_eq!(node_view(&thread), NodeView::Own(&mine));
        assert!(!node_view(&thread).sees(&other));
        for nobody in [Actor::Routine { routine: ids.id(4) }, Actor::Outside { name: "an-outside-tool".into() }, Actor::Page { page: ids.id(5), member: ids.id(6) }] {
            let seen = node_view(&nobody);
            assert_eq!(seen, NodeView::Nothing, "{nobody:?}");
            assert!(!seen.sees(&mine) && !seen.sees(&other), "{nobody:?}");
        }
    }

    /// Only the member is told the work's `reaching` by `places.targets`: it
    /// names the work's root thread, a swept parent's id among them.
    #[test]
    fn only_the_member_is_told_the_reaching() {
        let mut ids = pill_proto::IdGen::new();
        assert!(tells_reaching(&Actor::Member { member: ids.id(1) }));
        for nobody in [
            Actor::Hub,
            Actor::Thread { thread: ids.id(2) },
            Actor::Routine { routine: ids.id(3) },
            Actor::Outside { name: "an-outside-tool".into() },
            Actor::Page { page: ids.id(4), member: ids.id(5) },
        ] {
            assert!(!tells_reaching(&nobody), "{nobody:?}");
        }
    }

    /// Each harness the workspace added says whether it runs in a cloud
    /// sandbox now, by its settings and how it signs in: on an account the
    /// hub holds (a grant reaches the sandbox), through the gateway (API,
    /// pill-router), or Antigravity leased on pill-router, it does; an
    /// account harness signed in only on a computer, Muse Code, or one whose
    /// settings never reach the gateway, does not, saying why in the
    /// member's words; each target whose threads run in a sandbox names
    /// those. A harness only available is not said.
    #[test]
    fn sandbox_targets_name_the_harnesses_that_cannot_run_there() {
        let shipped = |name: &str, settings: &[(&str, &str)], state: HarnessStatus| Harness {
            name: name.into(),
            state,
            icon: None,
            version: "latest".into(),
            from: String::new(),
            settings: settings.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect(),
            retire_failed: None,
            rev: Revision(1),
            created_rev: Revision(1),
        };
        let account = |name: &str, kind: &str, provider: &str| -> Account {
            serde_json::from_value(json!({ "name": name, "kind": kind, "provider": provider, "format": "messages", "address": "https://x", "credential": format!("account:{name}"), "state": "ok", "rev": 1, "created_rev": 1 })).unwrap()
        };
        let harnesses = vec![
            shipped("claude-code", &[("env.ANTHROPIC_BASE_URL", "{address}")], HarnessStatus::Added),
            shipped("codex", &[("env.PILL_MODEL_KEY", "{token}")], HarnessStatus::Added),
            shipped("antigravity", &[("env.AGY_LLM_GATEWAY_URL", "{address}")], HarnessStatus::Added),
            shipped("pi", &[("env.PILL_MODELS_AT", "{address}")], HarnessStatus::Added),
            shipped("muse", &[("env.DO_NOT_TRACK", "1")], HarnessStatus::Added),
            shipped("opencode", &[("file.{home}/x.json", "{\"baseURL\":\"{address}/v1\"}")], HarnessStatus::Added),
            // One added later that names the gateway nowhere and has no account kind.
            shipped("later", &[("file.{home}/c", "{verbatim}{address}")], HarnessStatus::Added),
            shipped("fx", &[], HarnessStatus::Available),
        ];
        // Claude Code signed in at the hub; Codex signed in on a computer
        // only (nothing at the hub); Antigravity on pill-router; Pi and
        // OpenCode on an API provider.
        let accounts = vec![account("Claude Max", "sign_in", "claude"), account("Router", "key", "custom")];
        let mut routing = Routing::default();
        routing.harnesses.insert("antigravity".into(), HarnessAuth { mode: AuthMode::PillRouter, provider: None });
        for api in ["pi", "opencode"] {
            routing.harnesses.insert(api.into(), HarnessAuth { mode: AuthMode::Api, provider: Some("Router".into()) });
        }
        let boat = provider("sbx_01JD0000000000000000000003", "boat.dev", true);
        let providers = vec![boat.clone()];
        let nodes = vec![node(A, "MacBook Pro")];
        let all = |_: &NodeId| true;
        let view = Places { providers: &providers, nodes: &nodes, places: &[], local: None, hub_running: true, online: &all };
        let targets = view.targets(None, None);
        let mut answer = serde_json::to_value(&targets).unwrap();
        sandbox_harnesses(&mut answer, &targets, &providers, &harnesses, &routing, &accounts, None);
        let listed = |answer: &Value| -> Vec<(String, bool, String)> {
            answer["sandbox_harnesses"].as_array().unwrap().iter().map(|h| (h["harness"].as_str().unwrap().to_owned(), h["runs"].as_bool().unwrap(), h["why"].as_str().unwrap_or_default().to_owned())).collect()
        };
        let said = listed(&answer);
        let runs = |name: &str| said.iter().find(|(n, _, _)| n == name).map(|(_, r, _)| *r);
        let why = |name: &str| said.iter().find(|(n, _, _)| n == name).map(|(_, _, w)| w.clone()).unwrap_or_default();
        for name in ["claude-code", "antigravity", "pi", "opencode"] {
            assert_eq!(runs(name), Some(true), "{name}: {said:?}");
        }
        assert_eq!((runs("codex"), runs("muse"), runs("later"), runs("fx")), (Some(false), Some(false), Some(false), None), "{said:?}");
        assert_eq!(why("codex"), "ChatGPT can't run in a cloud sandbox without a Pill sign-in. Sign it in under Settings → Harnesses, connect an API provider or pill-router, or run this thread on a computer where it's signed in.");
        // Muse Code with no sign-in at the hub is told what Codex is: it can be signed in there, or put on an API
        // provider or pill-router (it reaches the gateway now).
        assert_eq!(why("muse"), "Muse can't run in a cloud sandbox without a Pill sign-in. Sign it in under Settings → Harnesses, connect an API provider or pill-router, or run this thread on a computer where it's signed in.");
        // One added later whose settings never route it through Pill: only
        // where it is signed in, never told to connect what cannot help it.
        assert_eq!(why("later"), "later can't run in a cloud sandbox because it uses a sign-in on your computer. Run this thread on a computer where later is signed in.");
        assert!(!why("later").contains("API provider") && !why("later").contains("pill-router"), "{}", why("later"));
        assert!(said.iter().all(|(_, _, w)| !w.contains('`') && !w.contains("gateway")), "no raw names or jargon: {said:?}");
        let find = |answer: &Value, target: String| answer["groups"].as_array().unwrap().iter().flat_map(|g| g["targets"].as_array().unwrap().iter()).find(|t| t["target"] == target).cloned().unwrap();
        assert_eq!(find(&answer, format!("sandbox:{}", boat.id))["harnesses_not_here"], json!(["codex", "muse", "later"]));
        assert!(find(&answer, format!("node:{A}")).get("harnesses_not_here").is_none(), "a computer runs them");

        // Claude Code signed in only on a computer (nothing at the hub): not in a sandbox.
        let mut answer = serde_json::to_value(&targets).unwrap();
        sandbox_harnesses(&mut answer, &targets, &providers, &harnesses, &routing, &accounts[1..], None);
        let said = listed(&answer);
        assert!(said.iter().any(|(n, r, w)| n == "claude-code" && !r && w.starts_with("Claude can't run in a cloud sandbox without a Pill sign-in.")), "{said:?}");
    }

    fn added(name: &str, settings: &[(&str, &str)]) -> Harness {
        Harness {
            name: name.into(),
            state: HarnessStatus::Added,
            icon: None,
            version: "latest".into(),
            from: String::new(),
            settings: settings.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect(),
            retire_failed: None,
            rev: Revision(1),
            created_rev: Revision(1),
        }
    }

    /// Antigravity leased an account from a grant broker (the hub is told
    /// of one: `PILL_HUB_ANTIGRAVITY_GRANT_BROKER_URL`) runs in a sandbox,
    /// on its own account with no sign-in at the hub or with nothing set
    /// up, as `Grants::for_turn` hands its turn there a lease; with no lease
    /// it does not.
    #[test]
    fn a_harness_leased_an_account_runs_in_a_sandbox() {
        let antigravity = added("antigravity", &[("env.AGY_LLM_GATEWAY_URL", "{address}")]);
        let not_set_up = Routing::default();
        let mut on_account = Routing::default();
        on_account.harnesses.insert("antigravity".into(), HarnessAuth { mode: AuthMode::Account, provider: None });
        assert_eq!(pill_proto::api::harness_auth("antigravity", &not_set_up, &[]), pill_proto::api::EffectiveAuth::NotSetUp);
        assert_eq!(pill_proto::api::harness_auth("antigravity", &on_account, &[]), pill_proto::api::EffectiveAuth::Account { account: None });
        for routing in [&not_set_up, &on_account] {
            assert_eq!(sandbox_unfit(&antigravity, routing, &[], true), None, "{routing:?}");
            assert_eq!(
                sandbox_unfit(&antigravity, routing, &[], false).as_deref(),
                Some("Antigravity can't run in a cloud sandbox without a Pill sign-in. Sign it in under Settings → Harnesses, connect an API provider or pill-router, or run this thread on a computer where it's signed in."),
                "{routing:?}"
            );
        }
        // `places.targets` asks the hub's grants: a broker it is told of leases Antigravity.
        let broker = crate::grant_broker::Broker::new(crate::grant_broker::BrokerSettings { url: "http://127.0.0.1:1".into(), key: Some("k".into()) }, None);
        let leased = crate::grants::Grants::with_antigravity_broker(Some(std::sync::Arc::new(broker)));
        let unleased = crate::grants::Grants::new();
        let providers = vec![provider("sbx_01JD0000000000000000000003", "boat.dev", true)];
        let nodes = vec![node(A, "MacBook Pro")];
        let all = |_: &NodeId| true;
        let view = Places { providers: &providers, nodes: &nodes, places: &[], local: None, hub_running: true, online: &all };
        let targets = view.targets(None, None);
        let said = |grants: Option<&crate::grants::Grants>| {
            let mut answer = serde_json::to_value(&targets).unwrap();
            sandbox_harnesses(&mut answer, &targets, &providers, std::slice::from_ref(&antigravity), &not_set_up, &[], grants);
            answer["sandbox_harnesses"][0]["runs"].clone()
        };
        assert_eq!((said(Some(&*leased)), said(Some(&*unleased)), said(None)), (json!(true), json!(false), json!(false)));
    }

    #[test]
    fn a_vms_network_is_the_nodes_default_narrowed_by_the_thread_or_its_project() {
        let all = |_: &NodeId| true;
        let net = |on, lan, tailnet| VmNetwork { on, lan, tailnet };
        let mut mac = node(A, "MacBook Pro");
        // The node's default lets in the tailnet; the thread keeps the LAN out.
        mac.vm.network = net(true, true, true);
        let mut p = placing(&format!("vm:{A}"), vec![mac.clone()]);
        p.network = Some(net(true, false, true));
        let (_, iso) = resolve(&p, None, &seen(&all, &[])).unwrap();
        assert_eq!(iso.unwrap().network, Some(net(true, false, true)));
        // A thread asking for more than the node gives gets the node's.
        mac.vm.network = VmNetwork::default();
        let mut p = placing(&format!("vm:{A}"), vec![mac.clone()]);
        p.network = Some(net(true, true, true));
        let (_, iso) = resolve(&p, None, &seen(&all, &[])).unwrap();
        assert_eq!(iso.unwrap().network, Some(VmNetwork::default()));
        // Off is off, whatever the node's default.
        p.network = Some(VmNetwork::OFF);
        let (_, iso) = resolve(&p, None, &seen(&all, &[])).unwrap();
        assert!(!iso.unwrap().network.unwrap().on);
        // Nothing set: the node's own default, said.
        mac.vm.network = net(true, false, false);
        let p = placing(&format!("vm:{A}"), vec![mac.clone()]);
        let (_, iso) = resolve(&p, None, &seen(&all, &[])).unwrap();
        assert_eq!(iso.unwrap().network, Some(net(true, false, false)));
        // Never on a turn that runs directly on the machine.
        let p = placing(&format!("node:{A}"), vec![mac]);
        assert_eq!(resolve(&p, None, &seen(&all, &[])).unwrap().1, None);
    }

    #[test]
    fn a_node_that_cannot_be_told_gets_no_network_and_no_turn_that_must_be_narrower() {
        let all = |_: &NodeId| true;
        let old = |_: &NodeId| false;
        let unaware = Seen { online: &all, withheld: &[], load: &|_| 0, network: &old };
        let mut mac = node(A, "MacBook Pro");
        // The default, or wider: sent as before, with no network named.
        let mut p = placing(&format!("vm:{A}"), vec![mac.clone()]);
        let (n, iso) = resolve(&p, None, &unaware).unwrap();
        assert_eq!((n.as_str(), iso.unwrap().network), (A, None));
        p.network = Some(VmNetwork { tailnet: true, ..VmNetwork::default() });
        assert_eq!(resolve(&p, None, &unaware).unwrap().1.unwrap().network, None);
        // Narrower than the default: refused, in words, wherever it lives.
        for narrower in [VmNetwork::OFF, VmNetwork { lan: false, ..VmNetwork::default() }] {
            p.network = Some(narrower);
            assert_eq!(resolve(&p, None, &unaware).unwrap_err(), "MacBook Pro cannot keep this thread's VM off the network: update it");
            assert_eq!(resolve(&p, Some(&mac.id), &unaware).unwrap_err(), "MacBook Pro cannot keep this thread's VM off the network: update it");
        }
        // The node's own default narrower is refused there too.
        mac.vm.network = VmNetwork::OFF;
        let p = placing(&format!("vm:{A}"), vec![mac]);
        assert!(resolve(&p, None, &unaware).unwrap_err().contains("cannot keep this thread's VM off the network"));
    }
}

#[cfg(test)]
mod exec_withheld_tests {
    use super::*;
    use pill_proto::command::{Command, NodePair, NodeRemoteCommandsConfigure, SetTarget, ThreadCreate};

    /// A thread nothing names a place for is never sent to a machine turned
    /// off to work from elsewhere, where another thread started it from
    /// elsewhere: turned off since it was started, too. The member's own is.
    #[test]
    fn a_thread_started_elsewhere_is_kept_off_a_machine_turned_off() {
        let mut store = SqliteStore::in_memory().unwrap();
        let now = 1_800_000_000_000;
        let member = Actor::Member { member: store.init("A workspace", "The owner", now).unwrap() };
        let mut n = 0;
        let mut apply = |store: &mut SqliteStore, by: &Actor, command: Command| -> Option<String> {
            n += 1;
            match store.apply(&Envelope::new(format!("c{n}"), by.clone(), command), now).unwrap().output {
                Output::Created { row } => Some(row.id),
                _ => None,
            }
        };
        let mut pair = |store: &mut SqliteStore, name: &str, digit: &str| -> NodeId { apply(store, &member, Command::NodePair(NodePair { id: None, name: name.into(), public_key: format!("sha256:{}", digit.repeat(64)) })).unwrap().parse().unwrap() };
        let (mac, studio) = (pair(&mut store, "Mac", "1"), pair(&mut store, "Studio", "2"));
        let create = |title: &str| Command::ThreadCreate(serde_json::from_value::<ThreadCreate>(json!({ "title": title })).unwrap());
        let starter: ThreadId = apply(&mut store, &member, create("Starter")).unwrap().parse().unwrap();
        let started = apply(&mut store, &Actor::Thread { thread: starter.clone() }, create("Started")).unwrap();
        let withheld = |store: &SqliteStore, thread: &str| {
            let row = store.find::<Thread>(thread).unwrap().unwrap();
            exec_withheld(store, &row, &store.all::<Node>().unwrap()).unwrap()
        };
        assert!(withheld(&store, &started).is_empty(), "every machine is on");
        apply(&mut store, &member, Command::NodeRemoteCommandsConfigure(NodeRemoteCommandsConfigure { node: mac.clone(), enabled: false }));
        assert_eq!(withheld(&store, &started), std::slice::from_ref(&mac));
        assert!(withheld(&store, starter.as_str()).is_empty(), "the member started it");
        let mut on_it = store.find::<Thread>(&started).unwrap().unwrap();
        on_it.node = Some(mac.clone());
        assert!(exec_withheld(&store, &on_it, &store.all::<Node>().unwrap()).unwrap().is_empty(), "it lives there already");
        // Living on another, it is still kept off that one.
        on_it.node = Some(studio.clone());
        assert_eq!(exec_withheld(&store, &on_it, &store.all::<Node>().unwrap()).unwrap(), std::slice::from_ref(&mac));
        // Whatever names where it runs, what the member turned off since holds.
        apply(&mut store, &member, Command::WorkspaceSetTarget(SetTarget { target: Some(ExecTarget::Node { node: studio }) }));
        assert_eq!(withheld(&store, &started), std::slice::from_ref(&mac));
        // Moved by a thread from elsewhere, the member's own (or the hub's,
        // started for a task) is kept off it; moved by the member, none is;
        // by itself, it is from elsewhere.
        let nodes = store.all::<Node>().unwrap();
        for id in [starter.as_str(), started.as_str()] {
            let mut row = store.find::<Thread>(id).unwrap().unwrap();
            row.placed_by = Some(Actor::Thread { thread: started.parse().unwrap() });
            assert_eq!(exec_withheld(&store, &row, &nodes).unwrap(), std::slice::from_ref(&mac), "{id}");
            row.origin = ThreadOrigin::Hub { why: "a task".into(), hidden: false, scope: None };
            assert_eq!(exec_withheld(&store, &row, &nodes).unwrap(), std::slice::from_ref(&mac), "{id}");
            row.placed_by = Some(member.clone());
            assert!(exec_withheld(&store, &row, &nodes).unwrap().is_empty(), "{id}");
        }
    }
}
