//! Where a run starts (spec 18 rev 6): one of three kinds of target, all
//! read from Places, never a fixed list.
//!
//! 1. A sandbox provider (`sandbox:<provider>`): one of its sandboxes, made
//!    for the thread on demand, takes the run when the provider runs
//!    threads (`SandboxProvider::supports_threads`); else its sandboxes that
//!    run a node. Or several, tried in order until one makes the thread's
//!    sandbox: `sandbox:auto` (every provider that runs threads, in the
//!    workspace's order) or `sandbox:<p1>,<p2>,...` (those, in that order).
//! 2. A node's Isolated VM (`vm:<node>`): the run's commands run in a
//!    microVM on that node.
//! 3. A node, directly (`node:<node>`).
//!
//! A thread names one, else its project does, else the workspace's default
//! does (`Where new runs start`); with none named, a run goes where the
//! places and the queue send it, as before targets. A node's target is
//! offered to work only where the node's place reaches it (R4): a sealed
//! compartment never sees a node that does not name it.

use std::fmt;
use std::str::FromStr;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::ids::*;
use crate::places::{NodeState, SandboxProvider};
use crate::rows::{Node, Place, Reach, Reaching};
use crate::vm::MicroVm;

/// One target, written `sandbox:<id>`, `vm:<node>` or `node:<node>`.
///
/// Sandboxes tried in order are `sandbox:auto` or `sandbox:<id>,<id>,...`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "String", into = "String")]
#[schemars(with = "String")]
pub enum ExecTarget {
    Sandbox { provider: SandboxProviderId },
    /// `sandbox:auto`: every provider that runs threads, in the order the
    /// workspace lists them, the next tried when one cannot make the
    /// thread's sandbox.
    SandboxAuto,
    /// `sandbox:<p1>,<p2>,...`: these providers (two or more, each once),
    /// tried in this order.
    SandboxChain { providers: Vec<SandboxProviderId> },
    Vm { node: NodeId },
    Node { node: NodeId },
}

/// The word `sandbox:auto` is written with.
pub const SANDBOX_AUTO: &str = "auto";
/// The most providers a list of sandboxes to try in order may name.
pub const SANDBOX_CHAIN_MOST: usize = 16;

/// The three kinds, in the order they are offered.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TargetKind {
    Sandbox,
    Vm,
    Node,
}

impl TargetKind {
    pub const ALL: [TargetKind; 3] = [TargetKind::Sandbox, TargetKind::Vm, TargetKind::Node];

    /// The group's name on a screen.
    pub fn group_name(self) -> &'static str {
        match self {
            TargetKind::Sandbox => "Sandbox providers",
            TargetKind::Vm => "Isolated VMs on machines",
            TargetKind::Node => "Machines (direct)",
        }
    }
}

impl ExecTarget {
    pub fn kind(&self) -> TargetKind {
        match self {
            ExecTarget::Sandbox { .. } | ExecTarget::SandboxAuto | ExecTarget::SandboxChain { .. } => TargetKind::Sandbox,
            ExecTarget::Vm { .. } => TargetKind::Vm,
            ExecTarget::Node { .. } => TargetKind::Node,
        }
    }

    /// The node it names, for a VM or a node.
    pub fn node(&self) -> Option<&NodeId> {
        match self {
            ExecTarget::Vm { node } | ExecTarget::Node { node } => Some(node),
            ExecTarget::Sandbox { .. } | ExecTarget::SandboxAuto | ExecTarget::SandboxChain { .. } => None,
        }
    }

    pub fn isolated(&self) -> bool {
        matches!(self, ExecTarget::Vm { .. })
    }

    /// An Isolated VM on a machine that is not known
    /// ([`crate::rows::PlacedVmHost::Unknown`]), among where a turn may have
    /// been tried: a VM of a machine that is none of the record's (an id no
    /// machine is ever given), which is told to no work, as one that is gone
    /// is. Only ever weighed: nothing is set to run there.
    pub fn vm_not_known() -> ExecTarget {
        ExecTarget::Vm { node: NodeId::from_ulid(ulid::Ulid::nil()) }
    }

    /// Whether it is a node's Isolated VM (`vm:<node>`): the one target a
    /// thread inside one is held to ([`is_vm_target`]).
    pub fn is_vm(&self) -> bool {
        is_vm_target(self)
    }

    /// Whether it names `provider`, alone or in a list.
    pub fn names_provider(&self, provider: &SandboxProviderId) -> bool {
        match self {
            ExecTarget::Sandbox { provider: p } => p == provider,
            ExecTarget::SandboxChain { providers } => providers.contains(provider),
            _ => false,
        }
    }

    /// A list of sandboxes once `provider` is gone: the rest of the list
    /// (the fallbacks its member set), one provider alone when one is left.
    /// None for any other target, a list that does not name it, and a list
    /// that would be left empty: that one is kept as it is, so its runs
    /// fail loudly with the reason rather than silently run elsewhere.
    pub fn chain_without(&self, provider: &SandboxProviderId) -> Option<ExecTarget> {
        let ExecTarget::SandboxChain { providers } = self else { return None };
        if !providers.contains(provider) {
            return None;
        }
        let mut left: Vec<SandboxProviderId> = providers.iter().filter(|p| *p != provider).cloned().collect();
        match left.len() {
            0 => None,
            1 => Some(ExecTarget::Sandbox { provider: left.remove(0) }),
            _ => Some(ExecTarget::SandboxChain { providers: left }),
        }
    }
}

/// What a thread inside an Isolated VM is told when it asks to run, or to
/// start a thread or a task, anywhere but an Isolated VM.
pub const VM_CONFINED: &str =
    "a thread inside an Isolated VM cannot move out or start tasks outside an Isolated VM: ask your project's Hive (or the member) to create a task outside the Isolated VM";

/// What a thread that edits the folder it was given itself
/// (`Thread::shares_folder`) is told where it would run in an Isolated VM: its
/// node would share that folder into the VM to be written in, and what is
/// written there (a checkout's Git hooks) the machine's own programs would run.
pub const SHARED_FOLDER_NO_VM: &str =
    "this thread edits its folder itself, with no worktree of its own (`worktree: false`), so it never runs in an Isolated VM: what it wrote there, Git hooks too, could then run on the machine; run it on the machine, or start a thread without `worktree: false`";

/// The most characters a `thread.set_target`'s `continue_with` carries:
/// the message its thread is sent to go on with once it moves.
pub const CONTINUE_WITH_MOST: usize = 16 * 1024;

/// Whether a thread's own `target` takes it off the node it lives on
/// (`on`, whose sandbox provider is `on_sandbox` when it is a provider's
/// pool sandbox): another machine, another machine's Isolated VM, or a
/// cloud sandbox (any provider's sandbox of its own, or a pool it is not
/// in). The same node, directly or in its VM, keeps it there.
pub fn leaves_node(target: &ExecTarget, on: &NodeId, on_sandbox: Option<&SandboxProviderId>) -> bool {
    match target {
        ExecTarget::Node { node } | ExecTarget::Vm { node } => node != on,
        ExecTarget::Sandbox { provider } => on_sandbox != Some(provider),
        ExecTarget::SandboxAuto | ExecTarget::SandboxChain { .. } => true,
    }
}

/// Whether a target is a node's Isolated VM (`vm:<node>`). A thread that
/// runs in one never moves out of it, nor starts a thread or a task that
/// runs anywhere else.
pub fn is_vm_target(target: &ExecTarget) -> bool {
    matches!(target, ExecTarget::Vm { .. })
}

/// The providers a sandbox target runs a thread at, in the order they are
/// tried: the one it names, those its list names (in its order), or for
/// `sandbox:auto` every one in the workspace's order. Only those that run
/// threads, and only those that keep a sandbox isolated when `isolated` is
/// asked (anyone not the owner). Empty for a target that is no sandbox.
pub fn thread_candidates<'a>(target: &ExecTarget, providers: &'a [SandboxProvider], isolated: bool) -> Vec<&'a SandboxProvider> {
    thread_candidates_for(target, providers, isolated, None)
}

/// [`thread_candidates`], kept to the providers whose reach covers the work
/// (`reaching`; none: the whole workspace's), so `sandbox:auto` and a list
/// never make a sandbox where the work is not let run.
pub fn thread_candidates_for<'a>(target: &ExecTarget, providers: &'a [SandboxProvider], isolated: bool, reaching: Option<&Reaching>) -> Vec<&'a SandboxProvider> {
    let fits = |p: &&SandboxProvider| (if isolated { p.supports_isolated_threads() } else { p.supports_threads() }) && provider_covers(reaching, p);
    let named = |id: &SandboxProviderId| providers.iter().find(|p| &p.id == id);
    match target {
        ExecTarget::Sandbox { provider } => named(provider).into_iter().filter(fits).collect(),
        ExecTarget::SandboxChain { providers: listed } => listed.iter().filter_map(named).filter(fits).collect(),
        ExecTarget::SandboxAuto => providers.iter().filter(fits).collect(),
        ExecTarget::Vm { .. } | ExecTarget::Node { .. } => Vec::new(),
    }
}

/// What a turn set to run at `target` is weighed by, as who is told why it
/// ended: for `sandbox:auto` every provider it may have been tried at
/// ([`thread_candidates_for`]), each by itself, since a sandbox that never
/// started says nothing of whose it was, and the provider on its thread's row
/// may be an earlier turn's; `sandbox:auto` still where there is none, which
/// no one can be told of. Any other target as it is.
pub fn weighed_as(target: ExecTarget, providers: &[SandboxProvider], reaching: &Reaching) -> Vec<ExecTarget> {
    if target != ExecTarget::SandboxAuto {
        return vec![target];
    }
    let tried: Vec<ExecTarget> = thread_candidates_for(&target, providers, false, Some(reaching)).into_iter().map(|p| ExecTarget::Sandbox { provider: p.id.clone() }).collect();
    if tried.is_empty() { vec![target] } else { tried }
}

impl fmt::Display for ExecTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ExecTarget::Sandbox { provider } => write!(f, "sandbox:{provider}"),
            ExecTarget::SandboxAuto => write!(f, "sandbox:{SANDBOX_AUTO}"),
            ExecTarget::SandboxChain { providers } => {
                f.write_str("sandbox:")?;
                for (i, p) in providers.iter().enumerate() {
                    if i > 0 {
                        f.write_str(",")?;
                    }
                    write!(f, "{p}")?;
                }
                Ok(())
            }
            ExecTarget::Vm { node } => write!(f, "vm:{node}"),
            ExecTarget::Node { node } => write!(f, "node:{node}"),
        }
    }
}

impl FromStr for ExecTarget {
    type Err = String;
    fn from_str(text: &str) -> Result<Self, String> {
        const SAY: &str = "a target is `sandbox:<provider>`, `sandbox:auto`, `sandbox:<provider>,<provider>,...`, `vm:<node>` or `node:<node>`";
        let Some((kind, id)) = text.trim().split_once(':') else {
            return Err(SAY.into());
        };
        let id = id.trim();
        match kind.trim() {
            "sandbox" if id == SANDBOX_AUTO => Ok(ExecTarget::SandboxAuto),
            "sandbox" if id.contains(',') => {
                let mut providers: Vec<SandboxProviderId> = Vec::new();
                for one in id.split(',').map(str::trim) {
                    let provider = SandboxProviderId::parse(one).map_err(|err| format!("{SAY}: {err}"))?;
                    if providers.contains(&provider) {
                        return Err(format!("{SAY}: `{provider}` is named twice"));
                    }
                    providers.push(provider);
                }
                if providers.len() > SANDBOX_CHAIN_MOST {
                    return Err(format!("{SAY}: a list names at most {SANDBOX_CHAIN_MOST} providers"));
                }
                Ok(ExecTarget::SandboxChain { providers })
            }
            "sandbox" => SandboxProviderId::parse(id).map(|provider| ExecTarget::Sandbox { provider }).map_err(|err| format!("{SAY}: {err}")),
            "vm" => NodeId::parse(id).map(|node| ExecTarget::Vm { node }).map_err(|err| format!("{SAY}: {err}")),
            "node" => NodeId::parse(id).map(|node| ExecTarget::Node { node }).map_err(|err| format!("{SAY}: {err}")),
            _ => Err(SAY.into()),
        }
    }
}

impl TryFrom<String> for ExecTarget {
    type Error = String;
    fn try_from(text: String) -> Result<Self, String> {
        text.parse()
    }
}

impl From<ExecTarget> for String {
    fn from(target: ExecTarget) -> String {
        target.to_string()
    }
}

/// A thread's own target, else its project's, else the workspace's. For a
/// thread in a role, [`effective_for_role`] puts its role's in between.
pub fn effective(thread: Option<&ExecTarget>, project: Option<&ExecTarget>, workspace: Option<&ExecTarget>) -> Option<ExecTarget> {
    effective_for_role(thread, None, project, workspace)
}

/// Where a thread runs: its own target, else its role's (`Role::target`),
/// else its project's, else the workspace's (`Where new runs start`). The
/// one order every reader of a thread's target keeps.
pub fn effective_for_role(thread: Option<&ExecTarget>, role: Option<&ExecTarget>, project: Option<&ExecTarget>, workspace: Option<&ExecTarget>) -> Option<ExecTarget> {
    thread.or(role).or(project).or(workspace).cloned()
}

/// Whether `target`, inherited (from a thread's role, its project or where
/// new runs start) by a thread that lives on a machine, is a cloud sandbox
/// that thread cannot run in: any list of providers (`sandbox:auto` or
/// several in order), or a provider whose sandbox it does not live in
/// (`node_sandbox`: the provider of the sandbox its node is, if one). A
/// thread never moves off the machine it was made on, so such a target
/// never takes it; a machine or a VM is never such a target.
pub fn sandbox_elsewhere(target: &ExecTarget, node_sandbox: Option<&SandboxProviderId>) -> bool {
    match target {
        ExecTarget::SandboxAuto | ExecTarget::SandboxChain { .. } => true,
        ExecTarget::Sandbox { provider } => node_sandbox != Some(provider),
        ExecTarget::Vm { .. } | ExecTarget::Node { .. } => false,
    }
}

/// Where a thread with no target of its own already lives, so what it
/// inherits may leave it there ([`effective_for_bound`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bound<'a> {
    /// On a machine (`Thread::node`), and the provider whose sandbox that
    /// machine is, if one.
    Node { node: &'a NodeId, sandbox: Option<&'a SandboxProviderId> },
    /// In a cloud sandbox of its own (`Thread::sandbox_provider`), on no
    /// machine.
    Sandbox { provider: &'a SandboxProviderId },
}

/// Where a thread runs ([`effective_for_role`]), when it lives somewhere
/// already (`bound`) and names no target of its own, so changing a role's,
/// a project's or the workspace's target never strands the threads that
/// already live somewhere:
///
/// - On a machine of its own ([`Bound::Node`]), an inherited cloud sandbox
///   it cannot run in ([`sandbox_elsewhere`]) is passed over for the next
///   level down that it can run at (its project's VM under its role's
///   sandbox, say); with every level set to such a sandbox, it stays on its
///   machine.
/// - On a machine that is a provider's sandbox, one it cannot run in keeps
///   it in that provider's sandbox: still isolated, never on the machine
///   directly.
/// - In a cloud sandbox of its own ([`Bound::Sandbox`]), the first cloud
///   sandbox it inherits (role, then project, then workspace) is where it
///   runs, so a provider changed or a list of them is followed; with no
///   level naming a cloud sandbox (a machine, a VM, or none at all), it
///   stays in its provider's sandbox, never pulled onto a machine.
///
/// A target of its own is kept as it is, and fails there if it cannot run
/// (never widened): only it moves a thread between a machine and a
/// sandbox. With no `bound` (a new thread, or one whose target is pinned
/// elsewhere) it is [`effective_for_role`].
pub fn effective_for_bound(
    thread: Option<&ExecTarget>,
    role: Option<&ExecTarget>,
    project: Option<&ExecTarget>,
    workspace: Option<&ExecTarget>,
    bound: Option<Bound<'_>>,
) -> Option<ExecTarget> {
    let (None, Some(bound)) = (thread, bound) else {
        return effective_for_role(thread, role, project, workspace);
    };
    let mut set = [role, project, workspace].into_iter().flatten();
    match bound {
        Bound::Sandbox { provider } => Some(
            set.find(|t| t.kind() == TargetKind::Sandbox)
                .cloned()
                .unwrap_or_else(|| ExecTarget::Sandbox { provider: provider.clone() }),
        ),
        Bound::Node { sandbox: Some(provider), .. } => match role.or(project).or(workspace) {
            Some(inherited) if sandbox_elsewhere(inherited, Some(provider)) => Some(ExecTarget::Sandbox { provider: provider.clone() }),
            _ => effective_for_role(None, role, project, workspace),
        },
        Bound::Node { node, sandbox: None } => {
            let set: Vec<&ExecTarget> = set.collect();
            if set.is_empty() {
                return None;
            }
            match set.into_iter().find(|t| !sandbox_elsewhere(t, None)) {
                Some(usable) => Some(usable.clone()),
                None => Some(ExecTarget::Node { node: node.clone() }),
            }
        }
    }
}

/// Where a contact's conversation (and its helpers and routines) is placed,
/// a hard pin that no target of its own, its project's or the workspace's
/// overrides: `Some(Some(target))` that sandbox provider, Isolated VM or
/// node, and nowhere else; `Some(None)` a place pin (or none yet), kept to
/// by the record when it lets the turn in. `None`: no contact's (the
/// owner's own conversations are placed as any thread is). The one reading
/// the hub places a contact's turn by and the record judges it by.
pub fn contact_pin(tag: Option<&crate::assistant::AssistantSession>, runs_at: Option<&crate::assistant::RunsAt>) -> Option<Option<ExecTarget>> {
    use crate::assistant::{RunsAt, Tier};
    tag.filter(|tag| tag.contact_tier != Tier::Owner)?;
    Some(match runs_at {
        Some(RunsAt::Sandbox(provider)) => Some(ExecTarget::Sandbox { provider: provider.clone() }),
        Some(RunsAt::Vm(node)) => Some(ExecTarget::Vm { node: node.clone() }),
        Some(RunsAt::Node(node)) => Some(ExecTarget::Node { node: node.clone() }),
        Some(RunsAt::Place(_)) | None => None,
    })
}

/// One target as a screen and an agent are offered it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PlaceTarget {
    pub target: ExecTarget,
    pub kind: TargetKind,
    /// Its name: the provider's, the node's, or the node's and
    /// `Isolated VM`.
    pub label: String,
    /// A run can start there now.
    pub available: bool,
    /// Why not, when it cannot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// For a sandbox provider: whether a job (`job.start` with `sandbox`)
    /// can run in a sandbox it makes on demand, which needs no sandbox
    /// connected. Only the hub, which runs its plugin, can tell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jobs: Option<SandboxJobs>,
    /// For a machine: threads at other places may drive its desktop through
    /// the hub now (`crate::remote_cua`): it is connected, its computer use
    /// is on and takes calls from other places, and it has the driver.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub remote_computer_use: bool,
    /// For a machine: the member allows threads at other places to run
    /// commands on it (`Node::remote_commands`; `job.start` with `node`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub remote_commands: bool,
}

/// Whether a sandbox provider runs jobs in sandboxes it makes on demand.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SandboxJobs {
    /// A job can be started there now: its plugin can be run on the hub's
    /// machine.
    pub available: bool,
    /// Why not, when it cannot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The provider a job that names none runs on (heavy jobs).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub heavy: bool,
    /// Only a job that names it, or a sandbox of it, runs there now.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pinned_only: bool,
    /// When that ends by itself. None: once it is turned off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned_until: Option<Millis>,
}

/// One of the three groups.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TargetGroup {
    pub kind: TargetKind,
    pub name: String,
    pub targets: Vec<PlaceTarget>,
}

/// Every target, grouped, with the workspace's default and the safest one.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PlaceTargets {
    pub groups: Vec<TargetGroup>,
    /// Where new runs start, as the member set it. None: wherever the
    /// places and the queue send them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<ExecTarget>,
    /// The safest target there is now: a sandbox provider with a sandbox
    /// ready, else a node's Isolated VM, else a node.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub safest: Option<ExecTarget>,
}

impl PlaceTargets {
    pub fn all(&self) -> impl Iterator<Item = &PlaceTarget> {
        self.groups.iter().flat_map(|g| g.targets.iter())
    }

    pub fn find(&self, target: &ExecTarget) -> Option<&PlaceTarget> {
        self.all().find(|t| &t.target == target)
    }
}

/// What targets are read from: the record's rows, and what the hub knows
/// of which nodes are connected now.
pub struct Places<'a> {
    pub providers: &'a [SandboxProvider],
    pub nodes: &'a [Node],
    pub places: &'a [Place],
    /// The node on the hub's own machine, offered first.
    pub local: Option<&'a NodeId>,
    /// The hub is running: paused or off, nothing starts anywhere.
    pub hub_running: bool,
    /// Whether a node is connected now. The record, which knows no
    /// connection, says every node is.
    pub online: &'a dyn Fn(&NodeId) -> bool,
}

/// Who may use a node: its place's reach, or everywhere not sealed off for
/// a node with no place (R4).
pub fn node_reach<'a>(places: &'a [Place], node: &NodeId) -> std::borrow::Cow<'a, Reach> {
    match places.iter().find(|p| p.node.as_ref() == Some(node)) {
        Some(place) => std::borrow::Cow::Borrowed(&place.reach),
        None => std::borrow::Cow::Owned(Reach::everywhere()),
    }
}

/// Who may use a node's Isolated VM (`vm:<node>`): its own reach when the
/// member set one (`Node::vm_reach`), else its machine's ([`node_reach`]).
pub fn vm_reach<'a>(places: &'a [Place], node: &'a Node) -> std::borrow::Cow<'a, Reach> {
    match &node.vm_reach {
        Some(reach) => std::borrow::Cow::Borrowed(reach),
        None => node_reach(places, &node.id),
    }
}

/// Whether a sandbox provider's reach covers the work (`reaching`; none:
/// the whole workspace's, which every provider serves). A provider with no
/// reach of its own serves every work, sealed compartments included.
pub fn provider_covers(reaching: Option<&Reaching>, provider: &SandboxProvider) -> bool {
    match (reaching, &provider.reach) {
        (Some(r), Some(reach)) => r.covers(reach),
        _ => true,
    }
}

/// Why a provider's pool sandbox (`row`, a node that said it runs in
/// `row.sandbox`'s sandbox) runs none of the work (`reaching`), if it does
/// not: its provider is gone from `providers`, or that provider's reach no
/// longer covers the work ([`provider_covers`]). Living in one never
/// outlasts its provider, whatever target or place kept the thread there.
/// None for a node that is no provider's sandbox, and for an Agent-Managed
/// server, judged by its project alone ([`machine_reaches`]).
pub fn pool_refused(providers: &[SandboxProvider], row: &Node, reaching: &Reaching) -> Option<String> {
    let provider = row.sandbox.as_ref().filter(|_| row.agent_managed.is_none())?;
    match providers.iter().find(|p| &p.id == provider) {
        None => Some(pool_provider_gone(&row.name)),
        Some(p) if !provider_covers(Some(reaching), p) => Some(unreached(&p.name)),
        Some(_) => None,
    }
}

/// Why a thread living in pool sandbox `name` runs no more there once its
/// provider was removed: only its own target moves it.
fn pool_provider_gone(name: &str) -> String {
    format!("{name} runs in a sandbox whose provider was removed: set this thread's own target (`thread_set_target`) to move it elsewhere, with what it carries")
}

/// Whether a node's machine reaches work (`reaching`): an Agent-Managed
/// server only its own project's ([`crate::rows::AgentManagedNode::admits`]),
/// a provider's pool sandbox only while that provider is in `providers`
/// and covers the work ([`pool_refused`]), and then by [`node_reach`] as
/// any machine; a turn in the node's Isolated VM (`isolated`) by
/// [`vm_reach`], any other by [`node_reach`]. `row` is the node's row,
/// none when the record does not know it (judged as a machine with no
/// place; its VM by the same). A caller that judges only machines
/// ([`crate::rows::Node::is_machine`]) may pass no `providers`: every
/// pool sandbox then fails closed.
///
/// The rule the hub places a turn on a machine by, through a target
/// (`hub::targets::place`) or the places (the runner's `node_for`, never
/// into a VM), and the record judges the machine named in
/// `hub.turn_started` by. `isolated` is read from where the turn is placed:
/// a contact's conversation by its contact's pin alone ([`contact_pin`]),
/// any other thread by its effective target. `hub.turn_begun` asks it only
/// of a node with no place of its own: a node with one is bound to that
/// place, whose reach is weighed when the turn is let in.
pub fn machine_reaches(providers: &[SandboxProvider], places: &[Place], node: &NodeId, row: Option<&Node>, isolated: bool, reaching: &Reaching) -> bool {
    if let Some(managed) = row.and_then(|n| n.agent_managed.as_ref()) {
        return managed.admits(Some(reaching), "").is_ok();
    }
    if row.is_some_and(|row| pool_refused(providers, row, reaching).is_some()) {
        return false;
    }
    match row {
        Some(row) if isolated => reaching.covers(&vm_reach(places, row)),
        _ => reaching.covers(&node_reach(places, node)),
    }
}

/// The machine of the owner's a thread lives on, which what it does there
/// is not remote to: the node its turns run on, else its place's (`place`,
/// its own). None for one that lives in a cloud sandbox, whatever its place
/// says, for one whose `target` (as the hub places it) puts it in one or in
/// an Isolated VM, its first turn not run yet too, or on no machine yet.
/// `node` reads a node's row: one that is a provider's sandbox, an
/// Agent-Managed server, or not there, is no machine to live on.
/// The one reading the record gates work on another machine by
/// (`remote::check_exec_target`) and the hub asks for files on one by.
pub fn home_machine(thread: &crate::rows::Thread, target: Option<&ExecTarget>, place: Option<&Place>, node: impl Fn(&NodeId) -> Option<bool>) -> Option<NodeId> {
    let machine = |id: &NodeId| node(id).unwrap_or(false).then(|| id.clone());
    if target.is_some_and(is_vm_target) {
        return None;
    }
    if let Some(on) = &thread.node {
        return machine(on);
    }
    if thread.sandbox_provider.is_some() || thread.turn_in_sandbox || target.is_some_and(|target| target.kind() == TargetKind::Sandbox) {
        return None;
    }
    place.and_then(|place| place.node.as_ref()).and_then(machine)
}

impl<'a> Places<'a> {
    /// Nodes that are machines: not revoked, not a provider's sandbox,
    /// not an Agent-Managed server ([`Node::is_machine`]). The hub's own
    /// first, then by name.
    pub fn machines(&self) -> Vec<&'a Node> {
        let mut nodes: Vec<&Node> = self.nodes.iter().filter(|n| n.is_machine()).collect();
        nodes.sort_by(|a, b| (Some(&a.id) != self.local, a.name.to_lowercase(), &a.id).cmp(&(Some(&b.id) != self.local, b.name.to_lowercase(), &b.id)));
        nodes
    }

    /// The connected sandboxes of a provider that run a node and take work.
    /// Never an Agent-Managed server, whatever it said it is.
    pub fn pool(&self, provider: &SandboxProviderId) -> Vec<&'a Node> {
        self.nodes.iter().filter(|n| !n.revoked && n.agent_managed.is_none() && n.sandbox.as_ref() == Some(provider) && n.state.takes_work() && (self.online)(&n.id)).collect()
    }

    fn covers(&self, reaching: Option<&Reaching>, node: &NodeId) -> bool {
        reaching.is_none_or(|r| r.covers(&node_reach(self.places, node)))
    }

    /// Whether a node's Isolated VM reaches the work: by its own reach,
    /// else its machine's ([`vm_reach`]).
    fn covers_vm(&self, reaching: Option<&Reaching>, node: &Node) -> bool {
        reaching.is_none_or(|r| r.covers(&vm_reach(self.places, node)))
    }

    /// Whether threads at other places may drive `n`'s desktop through the
    /// hub now: a machine, connected, not revoked, with its computer use on,
    /// taking calls from other places, and with the driver.
    pub fn remote_computer_use(&self, n: &Node) -> bool {
        n.is_machine() && (self.online)(&n.id) && n.cua.takes_remote() && n.computer_use.as_ref().is_some_and(|status| status.available)
    }

    /// Why a run cannot start on a node now, if it cannot.
    fn node_blocked(&self, n: &Node) -> Option<String> {
        if !self.hub_running {
            return Some("the hub is paused".into());
        }
        if !(self.online)(&n.id) {
            return Some(format!("{} is offline", n.name));
        }
        match n.state {
            NodeState::Running => None,
            NodeState::Paused => Some(format!("{} is paused", n.name)),
            NodeState::Off => Some(format!("{} is off", n.name)),
        }
    }

    /// Every target, grouped. Work given (`reaching`) sees only the
    /// providers whose reach covers it, the machines whose place reaches it,
    /// and the Isolated VMs whose own reach (else their machine's) does. A
    /// node whose Isolated VM is off or cannot run is not offered as one.
    pub fn targets(&self, reaching: Option<&Reaching>, default: Option<&ExecTarget>) -> PlaceTargets {
        let mut sandboxes: Vec<PlaceTarget> = self
            .providers
            .iter()
            .filter(|p| provider_covers(reaching, p))
            .map(|p| {
                // A provider that runs threads makes a sandbox for one when it
                // starts: none needs to be connected first.
                let ready = (p.supports_threads() || !self.pool(&p.id).is_empty()) && self.hub_running;
                PlaceTarget {
                    target: ExecTarget::Sandbox { provider: p.id.clone() },
                    kind: TargetKind::Sandbox,
                    label: p.name.clone(),
                    available: ready,
                    reason: (!ready).then(|| if self.hub_running { format!("no {} sandbox is connected yet", p.name) } else { "the hub is paused".into() }),
                    jobs: None,
                    remote_computer_use: false,
                    remote_commands: false,
                }
            })
            .collect();
        // With two or more that run threads, they can be tried in order: said as
        // that order itself (`Lab → Cloud`), never a sentence.
        let threads: Vec<&SandboxProvider> = self.providers.iter().filter(|p| p.supports_threads() && provider_covers(reaching, p)).collect();
        if threads.len() >= 2 {
            let names: Vec<&str> = threads.iter().map(|p| p.name.as_str()).collect();
            sandboxes.push(PlaceTarget {
                target: ExecTarget::SandboxAuto,
                kind: TargetKind::Sandbox,
                label: names.join(" → "),
                available: self.hub_running,
                reason: (!self.hub_running).then(|| "the hub is paused".into()),
                jobs: None,
                remote_computer_use: false,
                remote_commands: false,
            });
        }
        let all = self.machines();
        let machines: Vec<&Node> = all.iter().copied().filter(|n| self.covers(reaching, &n.id)).collect();
        let vms = all
            .iter()
            .filter(|n| self.covers_vm(reaching, n) && MicroVm::of(&n.vm, n.microvm.as_ref()).usable())
            .map(|n| {
                let blocked = self.node_blocked(n);
                PlaceTarget { target: ExecTarget::Vm { node: n.id.clone() }, kind: TargetKind::Vm, label: format!("{}, Isolated VM", n.name), available: blocked.is_none(), reason: blocked, jobs: None, remote_computer_use: false, remote_commands: false }
            })
            .collect();
        let direct = machines
            .iter()
            .map(|n| {
                let blocked = self.node_blocked(n);
                PlaceTarget { target: ExecTarget::Node { node: n.id.clone() }, kind: TargetKind::Node, label: n.name.clone(), available: blocked.is_none(), reason: blocked, jobs: None, remote_computer_use: self.remote_computer_use(n), remote_commands: n.remote_commands && n.is_machine() }
            })
            .collect();
        let groups: Vec<TargetGroup> = [(TargetKind::Sandbox, sandboxes), (TargetKind::Vm, vms), (TargetKind::Node, direct)]
            .into_iter()
            .map(|(kind, targets)| TargetGroup { kind, name: kind.group_name().into(), targets })
            .collect();
        // Where new runs start, unless that is a machine kept from this work.
        let told = |target: &&ExecTarget| match target {
            ExecTarget::Node { node } => self.covers(reaching, node),
            ExecTarget::Vm { node } => self.nodes.iter().any(|n| &n.id == node && self.covers_vm(reaching, n)),
            _ => true,
        };
        let mut out = PlaceTargets { groups, default: default.filter(told).cloned(), safest: None };
        out.safest = safest_of(&out, None);
        out
    }

    /// Whether `target` may be named for work (`reaching`, or the whole
    /// workspace with none), and if not, why. A target that exists may be
    /// named while its node is offline or paused: runs wait for it. For
    /// work held to a reach, a refusal never names a sandbox provider out
    /// of it, nor tells one from none ([`Places::check_for_member`] does).
    pub fn check(&self, target: &ExecTarget, reaching: Option<&Reaching>) -> Result<(), String> {
        self.check_classified(target, reaching).map_err(|refused| refused.reason)
    }

    /// [`Places::check`] for work the member sets a target for: a refusal
    /// says which provider leaves the work out, as only the member may read.
    pub fn check_for_member(&self, target: &ExecTarget, reaching: Option<&Reaching>) -> Result<(), String> {
        self.check_told(target, reaching, true).map_err(|refused| refused.reason)
    }

    /// [`Places::check`], saying whether its refusal lasts until the target,
    /// a node, a place, a provider or a reach changes (no such provider or
    /// node, revoked, a sandbox named as a node, an Agent-Managed server
    /// named by its VM, a reach that leaves the work out) or passes as the
    /// node reports again (its Isolated VM unavailable or switched off).
    pub fn check_classified(&self, target: &ExecTarget, reaching: Option<&Reaching>) -> Result<(), CheckRefusal> {
        self.check_told(target, reaching, reaching.is_none())
    }

    /// [`Places::check_classified`], its refusals of a sandbox provider in
    /// full (`whole`: read by the member alone), or telling nothing of one
    /// the work does not reach.
    fn check_told(&self, target: &ExecTarget, reaching: Option<&Reaching>, whole: bool) -> Result<(), CheckRefusal> {
        // An id out of the work's reach, or no provider's: the same words.
        let hidden = |id: &SandboxProviderId| !whole && !self.providers.iter().any(|p| &p.id == id && provider_covers(reaching, p));
        let not_in_reach = |id: &SandboxProviderId| Err(CheckRefusal::lasting(crate::sandbox_jobs::provider_not_in_reach(id)));
        match target {
            ExecTarget::Sandbox { provider } if hidden(provider) => not_in_reach(provider),
            ExecTarget::Sandbox { provider } => match self.providers.iter().find(|p| &p.id == provider) {
                Some(p) if !provider_covers(reaching, p) => Err(CheckRefusal::lasting(unreached(&p.name))),
                Some(_) => Ok(()),
                None => Err(CheckRefusal::lasting("no such sandbox provider: add it in Places first")),
            },
            ExecTarget::SandboxAuto => {
                if whole && !self.providers.iter().any(SandboxProvider::supports_threads) {
                    return Err(CheckRefusal::lasting("no sandbox provider runs threads: add one that does in Places first"));
                }
                match self.providers.iter().any(|p| p.supports_threads() && provider_covers(reaching, p)) {
                    true => Ok(()),
                    false => Err(CheckRefusal::lasting("no sandbox provider that runs threads reaches this work: set who may use one in Places first, or choose another")),
                }
            }
            ExecTarget::SandboxChain { providers } => {
                for id in providers {
                    if hidden(id) {
                        return not_in_reach(id);
                    }
                    let Some(p) = self.providers.iter().find(|p| &p.id == id) else {
                        return Err(CheckRefusal::lasting(format!("no such sandbox provider `{id}`: add it in Places first")));
                    };
                    if !p.supports_threads() {
                        return Err(CheckRefusal::lasting(format!("{} runs no thread in its sandboxes, so it cannot be tried in order with others", p.name)));
                    }
                    if !provider_covers(reaching, p) {
                        return Err(CheckRefusal::lasting(unreached(&p.name)));
                    }
                }
                Ok(())
            }
            ExecTarget::Vm { node } | ExecTarget::Node { node } => {
                let Some(n) = self.nodes.iter().find(|n| &n.id == node) else {
                    return Err(CheckRefusal::lasting("no such node"));
                };
                if n.revoked {
                    return Err(CheckRefusal::lasting(format!("{} is revoked", n.name)));
                }
                if n.sandbox.is_some() {
                    return Err(CheckRefusal::lasting(format!("{} is a sandbox: name its provider instead", n.name)));
                }
                // An Agent-Managed server: only its own project's thread,
                // naming it directly, never its VM; no place reaches it.
                if let Some(managed) = &n.agent_managed {
                    if target.isolated() {
                        return Err(CheckRefusal::lasting(format!("{} is an Agent-Managed server: it runs no Isolated VM for Pill, so name `node:{}` instead", n.name, n.id)));
                    }
                    return managed.admits(reaching, &n.name).map_err(CheckRefusal::lasting);
                }
                if target.isolated() {
                    if !self.covers_vm(reaching, n) {
                        return Err(CheckRefusal::lasting(format!("{}'s Isolated VM does not reach this work: set who may use it in Settings → Isolated VMs first, or choose another", n.name)));
                    }
                } else if !self.covers(reaching, node) {
                    return Err(CheckRefusal::lasting(format!("{} does not reach this work: set who may use its place first, or choose another", n.name)));
                }
                if target.isolated() {
                    let vm = MicroVm::of(&n.vm, n.microvm.as_ref());
                    if !vm.available {
                        return Err(CheckRefusal::passing(format!("{}'s Isolated VM is unavailable: {}", n.name, vm.reason.unwrap_or_else(|| "its machine cannot run one".into()))));
                    }
                    if !vm.enabled {
                        return Err(CheckRefusal::passing(format!("{}'s Isolated VM is off: turn it on in Settings → Isolated VMs first", n.name)));
                    }
                }
                Ok(())
            }
        }
    }
}

/// Why [`Places::check_classified`] refused a target, and whether that lasts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckRefusal {
    pub reason: String,
    pub lasting: bool,
}

impl CheckRefusal {
    pub fn lasting(reason: impl Into<String>) -> Self {
        CheckRefusal { reason: reason.into(), lasting: true }
    }

    pub fn passing(reason: impl Into<String>) -> Self {
        CheckRefusal { reason: reason.into(), lasting: false }
    }
}

/// Why a sandbox provider cannot be named for work its reach leaves out.
fn unreached(name: &str) -> String {
    format!("{name} does not reach this work: set who may use it in Places first, or choose another")
}

/// The safest target that can take a run now, leaving out `skip`: a
/// sandbox provider with a sandbox ready, else a node's Isolated VM, else a
/// node. Of each kind, the first offered.
pub fn safest_of(targets: &PlaceTargets, skip: Option<&ExecTarget>) -> Option<ExecTarget> {
    TargetKind::ALL.into_iter().find_map(|kind| targets.all().find(|t| t.kind == kind && t.available && Some(&t.target) != skip).map(|t| t.target.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vm::{VmReport, VmSettings};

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
            microvm: None,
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
            rev: crate::rows::Revision(1),
            created_rev: crate::rows::Revision(1),
        }
    }

    const A: &str = "nod_01JD0000000000000000000001";
    const B: &str = "nod_01JD0000000000000000000002";

    #[test]
    fn a_machine_takes_remote_computer_use_only_when_on_online_and_able() {
        let mut mac = node(A, "Mac");
        mac.computer_use = Some(crate::cua::ComputerUseStatus { available: true, ..Default::default() });
        let mut mini = node(B, "Mini");
        mini.computer_use = Some(crate::cua::ComputerUseStatus { available: true, ..Default::default() });
        mini.cua.remote_enabled = false;
        let nodes = vec![mac.clone(), mini.clone()];
        let online = |_: &NodeId| true;
        let places = Places { providers: &[], nodes: &nodes, places: &[], local: None, hub_running: true, online: &online };
        let targets = places.targets(None, None);
        let remote: Vec<(String, bool)> = targets.all().filter(|t| t.kind == TargetKind::Node).map(|t| (t.label.clone(), t.remote_computer_use)).collect();
        assert_eq!(remote, vec![("Mac".to_owned(), true), ("Mini".to_owned(), false)]);
        let wire = serde_json::to_value(targets.all().find(|t| t.label == "Mini").unwrap()).unwrap();
        assert!(wire.get("remote_computer_use").is_none(), "left out when false");
        let offline = |_: &NodeId| false;
        let away = Places { online: &offline, ..places };
        assert!(!away.remote_computer_use(&mac), "an offline machine takes none");
        let mut off = mac.clone();
        off.cua.enabled = false;
        assert!(!places.remote_computer_use(&off), "computer use off takes none");
        let mut no_driver = mac.clone();
        no_driver.computer_use = Some(crate::cua::ComputerUseStatus { available: false, ..Default::default() });
        assert!(!places.remote_computer_use(&no_driver));
    }

    #[test]
    fn a_target_is_written_with_its_kind_and_read_back() {
        for text in [format!("vm:{A}"), format!("node:{A}"), "sandbox:sbx_01JD0000000000000000000003".to_owned()] {
            let t: ExecTarget = text.parse().unwrap();
            assert_eq!(t.to_string(), text);
            assert_eq!(serde_json::to_value(&t).unwrap(), serde_json::json!(text));
        }
        assert!("vm:".parse::<ExecTarget>().is_err());
        assert!("mac".parse::<ExecTarget>().is_err());
        assert!(format!("box:{A}").parse::<ExecTarget>().is_err());
        assert!(serde_json::from_value::<ExecTarget>(serde_json::json!("node:sbx_01JD0000000000000000000003")).is_err());
    }

    fn threads_provider(id: &str, name: &str, isolated: bool) -> SandboxProvider {
        SandboxProvider {
            reach: Default::default(),
            id: SandboxProviderId::parse(id).unwrap(),
            name: name.into(),
            kind: crate::places::SandboxKind::Custom,
            plugin: format!("/opt/{name}"),
            credential: None,
            fields: Default::default(),
            count: None,
            checked_at: None,
            added_at: 0,
            use_for_heavy_jobs: false,
            package: None,
            setup_url: None,
            tier: None,
            capabilities: crate::places::SandboxCapabilities { endpoint: true, resume: true, isolated, closed_inbound: None, endpoint_revoke: false, ..Default::default() },
            resources: Default::default(),
            sizing: Default::default(),
            default_image: None,
        }
    }

    const P1: &str = "sbx_01JD0000000000000000000011";
    const P2: &str = "sbx_01JD0000000000000000000012";
    const P3: &str = "sbx_01JD0000000000000000000013";

    #[test]
    fn sandboxes_tried_in_order_are_written_auto_or_as_a_list_and_read_back() {
        let auto: ExecTarget = "sandbox:auto".parse().unwrap();
        assert_eq!(auto, ExecTarget::SandboxAuto);
        assert_eq!(auto.to_string(), "sandbox:auto");
        assert_eq!(auto.kind(), TargetKind::Sandbox);
        let text = format!("sandbox:{P1},{P2}");
        let chain: ExecTarget = text.parse().unwrap();
        assert_eq!(chain, ExecTarget::SandboxChain { providers: vec![SandboxProviderId::parse(P1).unwrap(), SandboxProviderId::parse(P2).unwrap()] });
        assert_eq!(chain.to_string(), text);
        assert_eq!(serde_json::to_value(&chain).unwrap(), serde_json::json!(text));
        assert_eq!(serde_json::from_value::<ExecTarget>(serde_json::json!(format!("sandbox: {P1} , {P2} "))).unwrap(), chain);
        assert_eq!(chain.kind(), TargetKind::Sandbox);
        assert!(chain.node().is_none() && !chain.isolated());
        // One provider alone is still the plain target, as before.
        assert_eq!(format!("sandbox:{P1}").parse::<ExecTarget>().unwrap(), ExecTarget::Sandbox { provider: SandboxProviderId::parse(P1).unwrap() });
        // Named twice, empty, or not a provider: refused.
        assert!(format!("sandbox:{P1},{P1}").parse::<ExecTarget>().unwrap_err().contains("named twice"));
        assert!(format!("sandbox:{P1},").parse::<ExecTarget>().is_err());
        assert!(format!("sandbox:{P1},{A}").parse::<ExecTarget>().is_err());
        assert!("sandbox:Auto".parse::<ExecTarget>().is_err());
        let many: Vec<String> = (0..17).map(|i| format!("sbx_01JD00000000000000000001{i:02}")).collect();
        assert!(format!("sandbox:{}", many.join(",")).parse::<ExecTarget>().unwrap_err().contains("at most"));
    }

    #[test]
    fn a_removed_provider_leaves_a_list_shorter_one_alone_or_kept() {
        let (p1, p2, p3) = (SandboxProviderId::parse(P1).unwrap(), SandboxProviderId::parse(P2).unwrap(), SandboxProviderId::parse(P3).unwrap());
        let three = ExecTarget::SandboxChain { providers: vec![p1.clone(), p2.clone(), p3.clone()] };
        assert!(three.names_provider(&p2));
        assert_eq!(three.chain_without(&p2), Some(ExecTarget::SandboxChain { providers: vec![p1.clone(), p3.clone()] }));
        let two = ExecTarget::SandboxChain { providers: vec![p1.clone(), p2.clone()] };
        assert_eq!(two.chain_without(&p1), Some(ExecTarget::Sandbox { provider: p2.clone() }));
        // Left empty: kept as it is (fails loudly), never cleared.
        assert_eq!(ExecTarget::SandboxChain { providers: vec![p1.clone()] }.chain_without(&p1), None);
        assert_eq!(two.chain_without(&p3), None);
        assert_eq!(ExecTarget::Sandbox { provider: p1.clone() }.chain_without(&p1), None);
        assert_eq!(ExecTarget::SandboxAuto.chain_without(&p1), None);
    }

    #[test]
    fn the_providers_a_thread_is_tried_at_are_in_order_and_run_threads() {
        let jobs_only = SandboxProvider { capabilities: Default::default(), ..threads_provider(P3, "Jobs", false) };
        let providers = [threads_provider(P1, "Lab", true), jobs_only, threads_provider(P2, "Cloud", false)];
        let names = |t: &ExecTarget, iso: bool| thread_candidates(t, &providers, iso).iter().map(|p| p.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(&ExecTarget::SandboxAuto, false), ["Lab", "Cloud"]);
        assert_eq!(names(&ExecTarget::SandboxAuto, true), ["Lab"]);
        let chain: ExecTarget = format!("sandbox:{P2},{P3},{P1}").parse().unwrap();
        assert_eq!(names(&chain, false), ["Cloud", "Lab"]);
        assert_eq!(names(&format!("sandbox:{P2}").parse().unwrap(), false), ["Cloud"]);
        assert!(names(&format!("sandbox:{P2}").parse().unwrap(), true).is_empty());
        assert!(names(&format!("node:{A}").parse().unwrap(), false).is_empty());
        // Offered only with two or more that run threads, last of its group.
        let nodes = [node(A, "MacBook Pro")];
        let online = |_: &NodeId| true;
        let p = Places { providers: &providers, nodes: &nodes, places: &[], local: None, hub_running: true, online: &online };
        let t = p.targets(None, None);
        let auto = t.groups[0].targets.last().unwrap();
        assert_eq!((&auto.target, auto.label.as_str(), auto.available), (&ExecTarget::SandboxAuto, "Lab → Cloud", true));
        assert_eq!(t.safest, Some(ExecTarget::Sandbox { provider: SandboxProviderId::parse(P1).unwrap() }));
        assert!(p.check(&ExecTarget::SandboxAuto, None).is_ok());
        assert!(p.check(&chain, None).unwrap_err().contains("Jobs runs no thread"));
        assert!(p.check(&format!("sandbox:{P2},{P1}").parse().unwrap(), None).is_ok());
        assert!(p.check(&format!("sandbox:{P2},sbx_01JD0000000000000000000099").parse().unwrap(), None).unwrap_err().contains("no such sandbox provider"));
        let one = [threads_provider(P1, "Lab", true)];
        let p = Places { providers: &one, nodes: &nodes, places: &[], local: None, hub_running: true, online: &online };
        assert!(p.targets(None, None).find(&ExecTarget::SandboxAuto).is_none());
        let p = Places { providers: &[], nodes: &nodes, places: &[], local: None, hub_running: true, online: &online };
        assert!(p.check(&ExecTarget::SandboxAuto, None).unwrap_err().contains("runs threads"));
    }

    #[test]
    fn the_threads_target_wins_then_its_projects_then_the_workspaces() {
        let (a, b, c): (ExecTarget, ExecTarget, ExecTarget) = (format!("vm:{A}").parse().unwrap(), format!("node:{A}").parse().unwrap(), format!("node:{B}").parse().unwrap());
        assert_eq!(effective(Some(&a), Some(&b), Some(&c)), Some(a.clone()));
        assert_eq!(effective(None, Some(&b), Some(&c)), Some(b));
        assert_eq!(effective(None, None, Some(&c)), Some(c));
        assert_eq!(effective(None, None, None), None);
    }

    #[test]
    fn a_role_target_sits_between_the_thread_and_its_project() {
        let thread: ExecTarget = format!("node:{A}").parse().unwrap();
        let role: ExecTarget = format!("vm:{B}").parse().unwrap();
        let project = ExecTarget::SandboxAuto;
        let workspace: ExecTarget = format!("node:{B}").parse().unwrap();
        assert_eq!(effective_for_role(Some(&thread), Some(&role), Some(&project), Some(&workspace)), Some(thread));
        assert_eq!(effective_for_role(None, Some(&role), Some(&project), Some(&workspace)), Some(role.clone()));
        assert_eq!(effective_for_role(None, None, Some(&project), Some(&workspace)), Some(project.clone()));
        assert_eq!(effective_for_role(None, None, None, Some(&workspace)), Some(workspace.clone()));
        assert_eq!(effective_for_role(None, None, None, None), None);
        assert_eq!(effective(None, Some(&project), Some(&workspace)), effective_for_role(None, None, Some(&project), Some(&workspace)));
    }

    #[test]
    fn a_thread_on_a_machine_keeps_it_when_it_inherits_a_sandbox_it_cannot_run_in() {
        let mac = NodeId::parse(A).unwrap();
        let lab = SandboxProviderId::parse(P1).unwrap();
        let cloud = SandboxProviderId::parse(P2).unwrap();
        let on_mac = Some(ExecTarget::Node { node: mac.clone() });
        let in_lab = ExecTarget::Sandbox { provider: lab.clone() };
        let chain = ExecTarget::SandboxChain { providers: vec![lab.clone(), cloud.clone()] };
        // Any list, or a provider whose sandbox it is not in.
        for inherited in [ExecTarget::SandboxAuto, chain.clone(), in_lab.clone()] {
            assert!(sandbox_elsewhere(&inherited, None), "{inherited}");
            assert_eq!(effective_for_bound(None, Some(&inherited), None, None, Some(Bound::Node { node: &mac, sandbox: None })), on_mac, "role {inherited}");
            assert_eq!(effective_for_bound(None, None, Some(&inherited), None, Some(Bound::Node { node: &mac, sandbox: None })), on_mac, "project {inherited}");
            assert_eq!(effective_for_bound(None, None, None, Some(&inherited), Some(Bound::Node { node: &mac, sandbox: None })), on_mac, "workspace {inherited}");
        }
        assert!(sandbox_elsewhere(&in_lab, Some(&cloud)));
        assert!(sandbox_elsewhere(&ExecTarget::SandboxAuto, Some(&lab)));
        // The provider's own sandbox it lives in: kept, still isolated.
        assert!(!sandbox_elsewhere(&in_lab, Some(&lab)));
        assert_eq!(effective_for_bound(None, None, Some(&in_lab), None, Some(Bound::Node { node: &mac, sandbox: Some(&lab) })), Some(in_lab.clone()));
        // Living in that provider's sandbox, any other sandbox it inherits
        // keeps it in that provider's sandbox: never on the machine.
        for inherited in [ExecTarget::SandboxAuto, chain.clone(), ExecTarget::Sandbox { provider: cloud.clone() }] {
            assert_eq!(effective_for_bound(None, None, Some(&inherited), None, Some(Bound::Node { node: &mac, sandbox: Some(&lab) })), Some(in_lab.clone()), "{inherited}");
        }
        // A machine or a VM is no sandbox: inherited as it is.
        let vm = ExecTarget::Vm { node: mac.clone() };
        assert!(!sandbox_elsewhere(&vm, None));
        assert_eq!(effective_for_bound(None, None, Some(&vm), None, Some(Bound::Node { node: &mac, sandbox: None })), Some(vm.clone()));
        // A sandbox it cannot run in never hides a level below it can: its
        // role's sandbox over its project's VM, its project's over the
        // workspace's VM.
        assert_eq!(effective_for_bound(None, Some(&ExecTarget::SandboxAuto), Some(&vm), None, Some(Bound::Node { node: &mac, sandbox: None })), Some(vm.clone()));
        assert_eq!(effective_for_bound(None, None, Some(&chain), Some(&vm), Some(Bound::Node { node: &mac, sandbox: None })), Some(vm.clone()));
        // Its own target is never widened to the machine.
        assert_eq!(effective_for_bound(Some(&ExecTarget::SandboxAuto), None, None, None, Some(Bound::Node { node: &mac, sandbox: None })), Some(ExecTarget::SandboxAuto));
        // A new thread (no machine yet) inherits the sandbox.
        assert_eq!(effective_for_bound(None, None, Some(&ExecTarget::SandboxAuto), None, None), Some(ExecTarget::SandboxAuto));
        assert_eq!(effective_for_bound(None, None, None, None, Some(Bound::Node { node: &mac, sandbox: None })), None);
    }

    #[test]
    fn a_thread_in_a_cloud_sandbox_stays_in_one_when_what_it_inherits_moves_to_a_machine() {
        let mac = NodeId::parse(A).unwrap();
        let p1 = SandboxProviderId::parse(P1).unwrap();
        let p2 = SandboxProviderId::parse(P2).unwrap();
        let bound = Some(Bound::Sandbox { provider: &p1 });
        let in_p1 = Some(ExecTarget::Sandbox { provider: p1.clone() });
        let node = ExecTarget::Node { node: mac.clone() };
        let vm = ExecTarget::Vm { node: mac.clone() };
        // A machine, a VM, or nothing at all inherited: it stays in its
        // provider's sandbox, at every level.
        for inherited in [node.clone(), vm.clone()] {
            assert_eq!(effective_for_bound(None, Some(&inherited), None, None, bound), in_p1, "role {inherited}");
            assert_eq!(effective_for_bound(None, None, Some(&inherited), None, bound), in_p1, "project {inherited}");
            assert_eq!(effective_for_bound(None, None, None, Some(&inherited), bound), in_p1, "workspace {inherited}");
        }
        assert_eq!(effective_for_bound(None, None, None, None, bound), in_p1);
        // A cloud sandbox inherited is followed: another provider, any of
        // them, or a list.
        let in_p2 = ExecTarget::Sandbox { provider: p2.clone() };
        let chain = ExecTarget::SandboxChain { providers: vec![p2.clone(), p1.clone()] };
        for inherited in [ExecTarget::SandboxAuto, chain.clone(), in_p2.clone(), ExecTarget::Sandbox { provider: p1.clone() }] {
            assert_eq!(effective_for_bound(None, None, Some(&inherited), None, bound), Some(inherited.clone()), "{inherited}");
        }
        // The first level that names a cloud sandbox, passing over a
        // machine or a VM above it.
        assert_eq!(effective_for_bound(None, Some(&node), Some(&ExecTarget::SandboxAuto), Some(&in_p2), bound), Some(ExecTarget::SandboxAuto));
        assert_eq!(effective_for_bound(None, None, Some(&vm), Some(&in_p2), bound), Some(in_p2.clone()));
        assert_eq!(effective_for_bound(None, Some(&chain), Some(&node), None, bound), Some(chain.clone()));
        // Its own target always wins: only it moves the thread to a machine.
        assert_eq!(effective_for_bound(Some(&node), None, Some(&ExecTarget::SandboxAuto), None, bound), Some(node.clone()));
        assert_eq!(effective_for_bound(Some(&vm), None, None, None, bound), Some(vm.clone()));
        // A new thread (living nowhere yet) inherits as it is.
        assert_eq!(effective_for_bound(None, None, Some(&node), None, None), Some(node.clone()));
        assert_eq!(effective_for_bound(None, None, None, None, None), None);
    }

    #[test]
    fn three_groups_are_read_from_places_and_the_safest_is_offered() {
        let mut mac = node(A, "MacBook Pro");
        mac.microvm = Some(VmReport { available: true, ..VmReport::default() });
        let mut vps = node(B, "Hetzner CPX41");
        vps.microvm = Some(VmReport::unavailable(crate::vm::VmDriverKind::None, "no KVM"));
        let nodes = [vps, mac];
        let online = |_: &NodeId| true;
        let p = Places { providers: &[], nodes: &nodes, places: &[], local: None, hub_running: true, online: &online };
        let t = p.targets(None, None);
        let labels: Vec<Vec<&str>> = t.groups.iter().map(|g| g.targets.iter().map(|t| t.label.as_str()).collect()).collect();
        assert_eq!(labels, vec![vec![], vec!["MacBook Pro, Isolated VM"], vec!["Hetzner CPX41", "MacBook Pro"]]);
        assert_eq!(t.safest, Some(format!("vm:{A}").parse().unwrap()));
        assert!(p.check(&format!("vm:{B}").parse().unwrap(), None).unwrap_err().contains("no KVM"));
        // Turned off, it is no longer offered, and the safest is a node.
        let mut nodes = nodes;
        nodes[1].vm.enabled = false;
        let p = Places { providers: &[], nodes: &nodes, places: &[], local: None, hub_running: true, online: &online };
        let t = p.targets(None, None);
        assert!(t.groups[1].targets.is_empty());
        assert_eq!(t.safest, Some(format!("node:{B}").parse().unwrap()));
        assert!(p.check(&format!("vm:{A}").parse().unwrap(), None).unwrap_err().contains("is off"));
        // An Isolated VM unavailable or off passes as its node reports again;
        // a node that is no more, or revoked, lasts (itm_01M9XBNJKDJERC7D0XDQNBXXND).
        assert!(!p.check_classified(&format!("vm:{A}").parse().unwrap(), None).unwrap_err().lasting, "off");
        let unavailable = Places { providers: &[], nodes: &nodes, places: &[], local: None, hub_running: true, online: &online };
        assert!(!unavailable.check_classified(&format!("vm:{B}").parse().unwrap(), None).unwrap_err().lasting, "no KVM");
        let gone = unavailable.check_classified(&"vm:nod_01JD00000000000000000000ZZ".parse().unwrap(), None).unwrap_err();
        assert!(gone.lasting && gone.reason == "no such node", "{gone:?}");
        let mut revoked = nodes.clone();
        revoked[1].revoked = true;
        let p_revoked = Places { providers: &[], nodes: &revoked, places: &[], local: None, hub_running: true, online: &online };
        let why = p_revoked.check_classified(&format!("vm:{A}").parse().unwrap(), None).unwrap_err();
        assert!(why.lasting && why.reason.contains("revoked"), "{why:?}");
        assert_eq!(p_revoked.check(&format!("vm:{A}").parse().unwrap(), None).unwrap_err(), why.reason, "`check` says the same");
        // Offline, a node is offered but cannot take a run now.
        let offline = |n: &NodeId| n.as_str() != B;
        let p = Places { providers: &[], nodes: &nodes, places: &[], local: None, hub_running: true, online: &offline };
        let t = p.targets(None, None);
        assert_eq!(t.find(&format!("node:{B}").parse().unwrap()).unwrap().reason.as_deref(), Some("Hetzner CPX41 is offline"));
        assert_eq!(t.safest, Some(format!("node:{A}").parse().unwrap()));
    }

    #[test]
    fn a_provider_that_runs_threads_is_ready_with_no_sandbox_connected_while_the_hub_runs() {
        let boat = SandboxProvider {
            reach: Default::default(),
            id: SandboxProviderId::parse("sbx_01JD0000000000000000000003").unwrap(),
            name: "boat.dev".into(),
            kind: crate::places::SandboxKind::Integrated,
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
        let nodes = [node(A, "MacBook Pro")];
        let online = |_: &NodeId| true;
        let providers = [boat.clone()];
        let p = Places { providers: &providers, nodes: &nodes, places: &[], local: None, hub_running: true, online: &online };
        let t = p.targets(None, None);
        assert!(t.groups[0].targets[0].available, "no Node row, no connected sandbox, and it is ready");
        assert_eq!(t.safest, Some(ExecTarget::Sandbox { provider: boat.id.clone() }));
        let p = Places { providers: &providers, nodes: &nodes, places: &[], local: None, hub_running: false, online: &online };
        assert_eq!(p.targets(None, None).groups[0].targets[0].reason.as_deref(), Some("the hub is paused"));
    }

    #[test]
    fn a_sandbox_provider_is_safest_only_with_a_sandbox_ready() {
        // A plugin for heavy jobs alone: its threads need a sandbox that runs a node.
        let provider = SandboxProvider {
            reach: Default::default(),
            id: SandboxProviderId::parse("sbx_01JD0000000000000000000003").unwrap(),
            name: "Lab".into(),
            kind: crate::places::SandboxKind::Custom,
            plugin: "/opt/lab".into(),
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
        let mac = node(A, "MacBook Pro");
        let mut sandbox = node(B, "bt-1f2e");
        sandbox.sandbox = Some(provider.id.clone());
        let online = |_: &NodeId| true;
        let providers = [provider.clone()];
        let nodes = [mac.clone()];
        let p = Places { providers: &providers, nodes: &nodes, places: &[], local: None, hub_running: true, online: &online };
        let t = p.targets(None, None);
        assert_eq!(t.groups[0].targets[0].reason.as_deref(), Some("no Lab sandbox is connected yet"));
        assert_eq!(t.safest, Some(format!("node:{A}").parse().unwrap()));
        let nodes = [mac, sandbox];
        let p = Places { providers: &providers, nodes: &nodes, places: &[], local: None, hub_running: true, online: &online };
        let t = p.targets(None, None);
        assert_eq!(t.safest, Some(ExecTarget::Sandbox { provider: provider.id.clone() }));
        // The sandbox is no machine of its own.
        assert_eq!(t.groups[2].targets.len(), 1);
        assert!(p.check(&format!("node:{B}").parse().unwrap(), None).unwrap_err().contains("name its provider"));
    }

    /// An Agent-Managed server is never offered (no machine, no VM, no
    /// pool, no remote computer use), and only its project's thread's own
    /// work may name it: never a project's, the workspace's or another
    /// project's (nor a thread under another project's root).
    #[test]
    fn an_agent_managed_server_is_offered_nowhere_and_named_only_by_its_project() {
        use crate::rows::{AgentManagedNode, AgentManagedTransport, ReachCtx};
        let owner = ProjectId::parse("prj_01JD0000000000000000000001").unwrap();
        let other = ProjectId::parse("prj_01JD0000000000000000000002").unwrap();
        let root = ThreadId::parse("thr_01JD0000000000000000000001").unwrap();
        let mac = node(A, "MacBook Pro");
        let mut vps = node(B, "Staging web");
        vps.cua.enabled = true;
        vps.agent_managed = Some(AgentManagedNode {
            integration_id: "dev.pill.hetzner-cloud".into(),
            integration_name: "Hetzner Cloud".into(),
            profile_id: "ipf_01JD0000000000000000000001".parse().unwrap(),
            external_id: Some("4711".into()),
            label: "Staging web".into(),
            owner_project: Some(owner.clone()),
            owner_thread: Some(root.clone()),
            transport: AgentManagedTransport::SshTunnel,
            persistent: false,
            host_display: Some("203.0.113.7".into()),
            created_at: 1,
        });
        assert!(mac.is_machine() && !vps.is_machine());
        let online = |_: &NodeId| true;
        let nodes = [mac, vps];
        let p = Places { providers: &[], nodes: &nodes, places: &[], local: None, hub_running: true, online: &online };
        let t = p.targets(None, None);
        assert!(t.all().all(|target| target.target.node().map(|n| n.as_str()) != Some(B)), "never offered: {t:?}");
        assert_eq!(p.machines().len(), 1);
        assert!(!p.remote_computer_use(&nodes[1]));
        let side = |project: Option<&ProjectId>, thread: Option<&ThreadId>| ReachCtx { project: project.cloned(), compartment: None, sealed: false, root: thread.cloned(), line: None };
        let thread_of = |own: Option<&ProjectId>, root_project: Option<&ProjectId>| Reaching { own: side(own, Some(&root)), root: side(root_project, Some(&root)), between: Vec::new() };
        let direct: ExecTarget = format!("node:{B}").parse().unwrap();
        // Its project's thread, naming it.
        assert!(p.check(&direct, Some(&thread_of(Some(&owner), Some(&owner)))).is_ok());
        // Never its VM.
        assert!(p.check(&format!("vm:{B}").parse().unwrap(), Some(&thread_of(Some(&owner), Some(&owner)))).unwrap_err().contains("Isolated VM"));
        assert!(p.check_classified(&format!("vm:{B}").parse().unwrap(), Some(&thread_of(Some(&owner), Some(&owner)))).unwrap_err().lasting, "named by its VM, lasting");
        assert!(p.check_classified(&direct, Some(&thread_of(Some(&other), Some(&other)))).unwrap_err().lasting, "another project's, lasting");
        // Another project's thread, a thread of its project under another
        // project's root, the project's own target and the workspace's.
        for (name, reaching) in [
            ("another project", Some(thread_of(Some(&other), Some(&other)))),
            ("under another root", Some(thread_of(Some(&owner), Some(&other)))),
            ("outside projects", Some(thread_of(None, None))),
            ("the project's target", Some(Reaching::work(side(Some(&owner), None)))),
            ("the workspace's", None),
        ] {
            assert!(p.check(&direct, reaching.as_ref()).unwrap_err().contains("Agent-Managed"), "{name}");
        }
        // No owning project: nobody.
        let mut orphan = nodes[1].clone();
        orphan.agent_managed.as_mut().unwrap().owner_project = None;
        let nodes = [orphan];
        let p = Places { providers: &[], nodes: &nodes, places: &[], local: None, hub_running: true, online: &online };
        assert!(p.check(&direct, Some(&thread_of(Some(&owner), Some(&owner)))).is_err());
    }

    /// itm_01MAD5GE9VH6BZ1K7EQ2DMTSGH: a provider's pool sandbox reaches
    /// work only while its provider is there and covers it, by the one
    /// rule every placing reads (`machine_reaches`); `pool_refused` says
    /// which, the removed one pointing to the thread's own target. A
    /// machine, and an Agent-Managed server, are judged as before.
    #[test]
    fn a_pool_sandbox_reaches_work_only_while_its_provider_covers_it() {
        use crate::rows::{ProjectReach, ReachCtx};
        let ours = ProjectId::parse("prj_01JD0000000000000000000005").unwrap();
        let theirs = ProjectId::parse("prj_01JD0000000000000000000006").unwrap();
        let work = Reaching::work(ReachCtx { project: Some(ours.clone()), compartment: None, sealed: false, root: None, line: None });
        let mut pool = threads_provider("sbx_01JD0000000000000000000003", "Pool", false);
        let mut sandbox = node(B, "pool-1");
        sandbox.sandbox = Some(pool.id.clone());
        let mac = node(A, "Mac");
        let judge = |providers: &[SandboxProvider], row: &Node| (machine_reaches(providers, &[], &row.id, Some(row), false, &work), pool_refused(providers, row, &work));

        // Reaching everywhere, or naming the project: reached.
        assert_eq!(judge(std::slice::from_ref(&pool), &sandbox), (true, None));
        pool.reach = Some(Reach { projects: ProjectReach::Only { projects: vec![ours.clone()] }, ..Reach::nowhere() });
        assert_eq!(judge(std::slice::from_ref(&pool), &sandbox), (true, None));
        // Narrowed past the work: out of reach, naming the provider.
        pool.reach = Some(Reach { projects: ProjectReach::Only { projects: vec![theirs.clone()] }, ..Reach::nowhere() });
        let (reaches, why) = judge(std::slice::from_ref(&pool), &sandbox);
        assert!(!reaches && why.as_deref().is_some_and(|w| w.starts_with("Pool does not reach this work")), "{why:?}");
        // Removed (or a machine-only caller passing none): fails closed.
        let (reaches, why) = judge(&[], &sandbox);
        let why = why.expect("refused");
        assert!(!reaches && why.starts_with("pool-1 runs in a sandbox whose provider was removed") && why.contains("`thread_set_target`") && !why.contains("Places first"), "{why}");

        // A machine is no pool sandbox: judged by its place, providers or none.
        assert_eq!(judge(&[], &mac), (true, None));
        assert_eq!(judge(std::slice::from_ref(&pool), &mac), (true, None));
        // An Agent-Managed server is judged by its project alone, whatever
        // provider it said it ran in.
        let mut managed = sandbox.clone();
        managed.agent_managed = Some(crate::rows::AgentManagedNode {
            integration_id: "dev.pill.hetzner-cloud".into(),
            integration_name: "Hetzner Cloud".into(),
            profile_id: "ipf_01JD0000000000000000000001".parse().unwrap(),
            external_id: None,
            label: "Staging web".into(),
            owner_project: Some(theirs.clone()),
            owner_thread: None,
            transport: crate::rows::AgentManagedTransport::SshTunnel,
            persistent: false,
            host_display: None,
            created_at: 1,
        });
        assert_eq!(pool_refused(&[], &managed, &work), None);
        assert!(!machine_reaches(&[], &[], &managed.id, Some(&managed), false, &work), "another project's server");
        // Its own project's: reached with no providers at all, never failed
        // closed as a pool sandbox.
        // A thread of its project (a root thread, as `admits` asks).
        let mut own = managed.clone();
        own.agent_managed.as_mut().unwrap().owner_project = Some(ours.clone());
        let root = ThreadId::parse("thr_01JD0000000000000000000009").unwrap();
        let rooted = Reaching::work(ReachCtx { project: Some(ours.clone()), compartment: None, sealed: false, root: Some(root), line: None });
        assert_eq!(pool_refused(&[], &own, &rooted), None);
        assert!(machine_reaches(&[], &[], &own.id, Some(&own), false, &rooted), "its own project's server");
    }

    #[test]
    fn group_names_say_machine_never_node() {
        assert_eq!(TargetKind::Sandbox.group_name(), "Sandbox providers");
        assert_eq!(TargetKind::Vm.group_name(), "Isolated VMs on machines");
        assert_eq!(TargetKind::Node.group_name(), "Machines (direct)");
        for kind in TargetKind::ALL {
            assert!(!kind.group_name().to_lowercase().contains("node"), "{kind:?}: {}", kind.group_name());
        }
    }
}
