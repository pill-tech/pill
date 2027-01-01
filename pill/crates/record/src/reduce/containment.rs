//! What a member's direct word may do from a thread kept off the bare
//! machine: one in a node's Isolated VM, or in a cloud sandbox.
//!
//! His word applies a setting at once from a thread on his own machine. A
//! thread put in a VM or a sandbox was put there so what it runs stays
//! there, so its turn never turns his word into something run, or set up,
//! on a machine it could not act on itself:
//!
//! - **In an Isolated VM** nothing that touches a machine, widens who may
//!   do what, or reaches past its own project is applied: he is asked. On an
//!   Agent-Managed server too: it is no machine of his, and is held as
//!   strictly.
//! - **In a cloud sandbox** what touches a machine ([`touched`]) is applied
//!   only when the thread itself reaches every machine it touches, and each
//!   takes remote commands (`Node::remote_commands`): what `job.start` with
//!   `node` would need. A scope never lends reach: a routine of another
//!   project, or the workspace's, is weighed by the machines it would run
//!   on, as this thread reaches them.
//!
//! Both fail closed: a machine not known, or none at all where one is
//! needed, is asked. Read by `setting::directed_allows` (so by `by_thread`
//! and `would_apply_directly` alike) and `setting::routes_through`.

use pill_proto::command::*;
use pill_proto::skills_mcp::{AccessPolicy, AudienceScope};
use pill_proto::*;

use super::integrations::FindRow;
use crate::ctx::{Ctx, R};

/// How a thread is kept off the bare machine, the least strictly first (and
/// `None`, on the machine itself, before either).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kept {
    /// In a cloud sandbox.
    Sandbox,
    /// In a node's Isolated VM, or on an Agent-Managed server.
    Vm,
}

/// How a thread on `node` is kept: an Agent-Managed server as an Isolated VM
/// is, a provider's sandbox as a cloud sandbox is; a machine of the
/// workspace's not at all.
fn node_kept(ctx: &Ctx, node: &NodeId) -> R<Option<Kept>> {
    Ok(ctx.get::<Node>(node.as_str())?.and_then(|n| match (&n.agent_managed, &n.sandbox) {
        (Some(_), _) => Some(Kept::Vm),
        (None, Some(_)) => Some(Kept::Sandbox),
        (None, None) => None,
    }))
}

/// The Agent-Managed server `row` runs on, if it does: the one it lives on,
/// else the one its next turn runs on. What it starts beside it runs there.
pub(crate) fn server_of(ctx: &Ctx, row: &Thread) -> R<Option<NodeId>> {
    let next = match super::targets::placed_target(ctx, row)? {
        Some(ExecTarget::Node { node }) => Some(node),
        _ => None,
    };
    for node in row.node.iter().chain(&next) {
        if ctx.get::<Node>(node.as_str())?.is_some_and(|n| n.agent_managed.is_some()) {
            return Ok(Some(node.clone()));
        }
    }
    Ok(None)
}

/// How a thread that runs at `target` is kept off the bare machine.
pub(crate) fn target_kept(ctx: &Ctx, target: &ExecTarget) -> R<Option<Kept>> {
    match target {
        ExecTarget::Vm { .. } => Ok(Some(Kept::Vm)),
        ExecTarget::Node { node } => node_kept(ctx, node),
        ExecTarget::Sandbox { .. } | ExecTarget::SandboxChain { .. } | ExecTarget::SandboxAuto => Ok(Some(Kept::Sandbox)),
    }
}

/// [`kept`], and in an Isolated VM where it helps a thread in one, or may
/// ([`helps_in_vm`]), though its own row says nothing of it: one given its task
/// before that was marked on its row ([`left_in_vm`]), or whose line is not
/// known. For what the thread itself does or is told, never for where it is
/// moved to ([`placed`]).
pub(crate) fn kept_for_caller(ctx: &Ctx, row: &Thread) -> R<Option<Kept>> {
    match kept(ctx, row)? {
        Some(Kept::Vm) => Ok(Some(Kept::Vm)),
        own => Ok(own.max((helps_in_vm_by(ctx, row)? != HelpsInVm::No).then_some(Kept::Vm))),
    }
}

/// How `row` is kept off the bare machine now, if it is, by its own row alone
/// ([`kept_for_caller`] reads whom it helps too): the most strictly of where
/// its next turn runs ([`placed`]), where the turn running now was placed, and
/// where it still lives, when what named those changed since.
/// Any one of what a row says of a sandbox is enough: a row written before
/// `Thread::sandbox_provider` was kept says only that its turn is in one. One
/// last placed in an Isolated VM is kept in it until its next turn is placed
/// ([`left_in_vm`]): what may be left of it there acts on no word of the
/// member's as from the machine. Where that next turn runs alone is [`placed`],
/// so a move out of the VM is weighed by where it leads.
pub(crate) fn kept(ctx: &Ctx, row: &Thread) -> R<Option<Kept>> {
    Ok(placed(ctx, row)?.max(kept_now(ctx, row)?))
}

/// [`kept`], but for where the next turn runs: by where the turn running now
/// was placed and where the thread still lives alone, so one only set to run
/// elsewhere since is where it was.
pub(crate) fn kept_now(ctx: &Ctx, row: &Thread) -> R<Option<Kept>> {
    let in_vm = (row.turn_in_vm || left_in_vm(row)).then_some(Kept::Vm);
    let lives_in = match &row.node {
        Some(node) => node_kept(ctx, node)?,
        None => None,
    };
    let in_sandbox = row.turn_in_sandbox || row.sandbox_provider.is_some() || row.turn_sandbox_provider.is_some() || runs_off_machines(row);
    Ok(in_vm.max(lives_in).max(in_sandbox.then_some(Kept::Sandbox)))
}

/// Whether the hub said `row`'s turn runs on no machine
/// (`Thread::turn_off_machines`), and that turn is still at work
/// ([`at_work`]). So it is in a cloud sandbox, whatever machine or place the
/// row names or its target became since. Only what the hub said: a turn it
/// has said nothing of (its message handed on already, or a helper's its
/// harness runs beside its parent) names no node either, and may be on a
/// machine. The hub's reads and writes of files, and what it gives a turn
/// after a restart, are held to it too.
pub fn runs_off_machines(row: &Thread) -> bool {
    row.turn_off_machines.as_ref().is_some_and(|said| at_work(row, said))
}

/// [`runs_off_machines`], or what is left of `row` where the hub last placed
/// a turn of it, off every machine: held there until the next is placed, as
/// each placing writes `Thread::turn_off_machines` anew. Till then what was
/// started there may still call the hub as it, whatever became of it since: a
/// turn wanted, or one that ended, with no word of where; no work said of
/// (`Thread::holds_work`); its target, or whom it helps, on a machine by now.
/// Let go of besides only as its parent's harness runs it on a machine
/// (`run::helper_again`).
pub(crate) fn left_off_machines(row: &Thread) -> bool {
    row.turn_off_machines.is_some()
}

/// [`left_off_machines`], for an Isolated VM: whether the hub last placed a
/// turn of `row` in its node's (`Thread::turn_placed_in_vm`), written anew as
/// each is placed and let go of the same way besides. Past that turn, with no
/// work said of, `Thread::turn_in_vm` is gone, and a target set to a machine
/// since says nothing of the VM either.
///
/// Or whether its parent, held to one, started it, or last gave it a task
/// (`run::helper_wanted`, `run::helper_again`): that parent's harness runs it
/// there, and goes on though the parent's next turn is placed elsewhere
/// meanwhile. Marked with the parent's turn as it is made, with its own as its
/// first run ends or once a later task gives it one (but one a turn before left
/// there keeps that turn's mark, its parent only set to run in one), with each its own harness
/// begins by itself (`run::run_begun`), and with any other as it ends, where the
/// hub said nowhere it placed it (`run::unplaced_vm_turn_over`).
///
/// Or whether it was held by a turn of its parent's in one ([`runs_in_vm_of`])
/// that says so no more while it runs on: that parent is marked with another
/// turn, by any of those or as the hub places its next there, or with none, its
/// next placed or begun outside the VM, or a task given it, idle, by its own
/// parent on the machine (`run::marked_anew`, `run::helper_again`); or gives it
/// another task from a turn after that one; or waits on it by name
/// (`run::thread_wait_helpers`); or, placed by the hub on the VM's host and so in
/// it by whom it helps alone, is over itself: ended, archived or parked as its
/// project is stopped (`run::unmarked_running_in_vm`). That parent is not marked:
/// it is on the machine from there.
///
/// So a helper started from a VM is in it to the end of its own turn at least,
/// wherever its parent goes meanwhile, onto that same machine too: a parent
/// leaving takes no running helper out with it. What lets go of one is its own
/// next turn, placed outside, or, idle, a task from a parent on the machine.
pub fn left_in_vm(row: &Thread) -> bool {
    row.turn_placed_in_vm.is_some()
}

/// Whose Isolated VM a helper runs in though its own row names none
/// ([`helps_in_vm`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HelpsInVm {
    /// Nobody's: it helps no one, or no one in a VM, or runs on its own.
    No,
    /// One on this machine.
    On(NodeId),
    /// One may hold it, and which is not known: a thread it helps is not
    /// there, there are more of them than [`ROOT_DEPTH`] (a cycle), or the VM
    /// of one is on no machine known. Held as in one.
    Unknown,
}

/// Whether `row`, by whom it helps, runs in an Isolated VM: its parent's
/// harness runs a task it is given (`run::helper_again`) where that harness
/// is, whatever machine `row` names from a turn before. Its own row is not
/// looked at. The threads it helps are walked as [`kept_with_helped`] walks
/// them, up to one the hub placed itself, on its node
/// ([`placed_on_its_node`]) or, unlike there, in a cloud sandbox of its own
/// ([`runs_off_machines`]); each is in a VM by its running turn, by its last
/// ([`left_in_vm`]) or by where it is set to run. As far up as threads may
/// nest ([`ROOT_DEPTH`]): this holds what a thread may start at all, so a line
/// that is only long is looked through, never taken for one in a VM.
///
/// On the machine of the nearest one that is in a VM. Where one is only set to
/// run is its next turn's, so it is read last, of the furthest up: whoever is
/// between runs where that one's harness does, as this one does, whatever VM it
/// is set to run in itself.
///
/// An Isolated VM alone, never an Agent-Managed server, which
/// [`kept_with_helped`] holds as strictly: what runs on one still runs
/// commands there.
pub fn helps_in_vm(store: &crate::SqliteStore, row: &Thread) -> Result<HelpsInVm, crate::StoreError> {
    helps_in_vm_by(store, row)
}

/// [`helps_in_vm`], over any [`FindRow`].
pub(crate) fn helps_in_vm_by<L: FindRow>(look: &L, row: &Thread) -> Result<HelpsInVm, L::Error> {
    line_in_vm(look, row, true)
}

/// [`helps_in_vm_by`], but by where the threads it helps are alone: never by
/// where one is only set to run, which says nothing of where it is now. Not
/// known where they are not all there, as there.
pub(crate) fn helps_one_in_vm_by<L: FindRow>(look: &L, row: &Thread) -> Result<HelpsInVm, L::Error> {
    line_in_vm(look, row, false)
}

/// Both of those: where one is only set to run counts where `sets`.
fn line_in_vm<L: FindRow>(look: &L, row: &Thread, sets: bool) -> Result<HelpsInVm, L::Error> {
    if helped(row).is_none() {
        return Ok(HelpsInVm::No);
    }
    let (line, whole) = helped_line(look, row, ROOT_DEPTH, |at| placed_on_its_node(at) || runs_off_machines(at))?;
    let mut last_set = None;
    for up in &line[1..] {
        // Off every machine, where it is set to run is its next turn's.
        let set = if runs_off_machines(up) { None } else { super::integrations::vm_host(look, up)? };
        if up.turn_in_vm || left_in_vm(up) {
            return Ok(up.placed_vm_host(set).map_or(HelpsInVm::Unknown, HelpsInVm::On));
        }
        last_set = set.filter(|_| sets).or(last_set);
    }
    if !whole {
        return Ok(HelpsInVm::Unknown);
    }
    Ok(last_set.map_or(HelpsInVm::No, HelpsInVm::On))
}

/// Whether the caller is a thread [`left_in_vm`]. One the record does not
/// have is refused as not there, as `targets::actor_vm` does.
pub(crate) fn actor_left_in_vm(ctx: &Ctx) -> R<bool> {
    let Actor::Thread { thread } = &ctx.actor else { return Ok(false) };
    Ok(left_in_vm(&ctx.need::<Thread>(thread.as_str())?))
}

/// Whether `turn` of `row` is the one running now, or the one just over whose
/// harness still works where it ran (`Thread::holds_work`), as `ctx.rs` keeps
/// where a turn was placed.
fn at_work(row: &Thread, turn: &TurnId) -> bool {
    let works_on = row.holds_work && !matches!(row.state, ThreadState::Archived | ThreadState::Asleep);
    row.turn.as_ref() == Some(turn) || (works_on && row.last_turn.as_ref().is_some_and(|last| &last.turn == turn))
}

/// Whether the hub itself placed `row`'s turn on the node its row names
/// (`Thread::turn_node`). Else a helper's is wherever its parent's harness
/// runs it, and `Thread::node` may be from a turn before, or a machine it is
/// in an Isolated VM of.
pub(crate) fn placed_on_its_node(row: &Thread) -> bool {
    row.node.is_some() && row.turn_node == row.node
}

/// [`kept`], and for a helper, at least as strictly as the threads it helps,
/// up to one the hub placed on its own node ([`placed_on_its_node`]): any
/// other runs where its parent's harness does, whatever its row or its
/// role's target says. Nor is the hub's word enough while the very turn a
/// helper was asked for in (`helper_of_turn`) is at work ([`at_work`]) in an
/// Isolated VM ([`runs_in_vm_of`]), its own or that of one it helps in turn:
/// its row then names only that VM's host.
/// And one last placed in a cloud sandbox, or in an Isolated VM, is held there
/// until its next turn is placed ([`left_off_machines`], [`left_in_vm`]).
///
/// For what a kept thread may never do on a machine outside: run or check a
/// View's action, or approve one it publishes (`sidebar_page::publisher_owns`).
/// What the member's word does from a helper is weighed by its own row and
/// its job's machine ([`touched`]). Fails closed, as the strictest: a thread
/// helped that is not there, or more of them than [`HELPER_WALK_LIMIT`] (a
/// cycle), the last looked at placed on its own node or not: whether it runs
/// in the VM of the one it helps was not looked at.
pub(crate) fn kept_with_helped(ctx: &Ctx, row: &Thread) -> R<Option<Kept>> {
    most_with_helped(ctx, row, |row| Ok(kept(ctx, row)?.max(left_off_machines(row).then_some(Kept::Sandbox))))
}

/// Whether what `row`'s harness starts beside it now starts off the bare
/// machine, or may: `row`, or a thread it helps as [`kept_with_helped`] walks
/// them, is in an Isolated VM or a cloud sandbox, may have left something in
/// one, or lives on a provider's pool sandbox or an Agent-Managed server. By
/// where they are, never by a cloud sandbox one is only set to run in next:
/// what a parent still on its machine starts is on that machine. An Isolated
/// VM one is set to run in next counts as one it is in, though its turn is on
/// the machine still (`targets::in_isolated_vm`, by `targets::placed_in_vm`):
/// that fails closed.
pub(crate) fn starts_off_machines(ctx: &Ctx, row: &Thread) -> R<bool> {
    let at = |row: &Thread| -> R<Option<Kept>> {
        let in_vm = left_in_vm(row) || super::targets::in_isolated_vm(ctx, row)?;
        let lives_in = match &row.node {
            Some(node) => node_kept(ctx, node)?,
            None => None,
        };
        let in_sandbox = row.turn_in_sandbox || left_off_machines(row);
        Ok(in_vm.then_some(Kept::Vm).max(lives_in).max(in_sandbox.then_some(Kept::Sandbox)))
    };
    Ok(most_with_helped(ctx, row, at)?.is_some())
}

/// The strictest `held` says of `row` and of the threads it helps, walked as
/// [`kept_with_helped`] says.
fn most_with_helped(ctx: &Ctx, row: &Thread, held: impl Fn(&Thread) -> R<Option<Kept>>) -> R<Option<Kept>> {
    let (line, whole) = helped_line(ctx, row, HELPER_WALK_LIMIT, placed_on_its_node)?;
    let mut most = None;
    for at in &line {
        most = most.max(held(at)?);
    }
    Ok(if whole { most } else { Some(Kept::Vm) })
}

/// `row`, then the threads it helps, nearest first, up to one `placed` says
/// the hub placed itself, unless that one runs in the VM of the next
/// ([`runs_in_vm_of`]), or of one further up. And whether they are all of
/// them: not where one that may run `row` is not there, or there are more than
/// `limit`. One the hub placed, asked for in a turn (`helper_of_turn`) of a
/// thread not there, may be in that turn's VM: whether it was cannot be read,
/// and matters not to one in a cloud sandbox.
///
/// Further up: the thread that asked for a placed one, at work on that very
/// turn ([`at_work`]), may say nothing of a VM itself and be in one by whom it
/// helps. So it is looked past, and the line still ends at the placed one
/// (`cut`) unless one above proves to be in a VM: the next, by
/// [`runs_in_vm_of`], where the hub placed the one below it, else by its own
/// row or where it is set to run, as `helps_in_vm_by` reads it. Never past one
/// in a cloud sandbox of its own ([`runs_off_machines`]) that `placed` says so
/// of, or that is looked past: neither it nor what it asked for is in a VM
/// above it.
pub(crate) fn helped_line<L: FindRow>(look: &L, row: &Thread, limit: usize, placed: impl Fn(&Thread) -> bool) -> Result<(Vec<Thread>, bool), L::Error> {
    // Not known whole, it is left as long as it was looked at.
    let ends = |mut line: Vec<Thread>, whole: bool, cut: Option<usize>| {
        if let Some(cut) = cut.filter(|_| whole) {
            line.truncate(cut);
        }
        Ok((line, whole))
    };
    let mut line = Vec::new();
    let mut cut = None;
    let mut at = row.clone();
    for _ in 0..limit {
        let off_machines = runs_off_machines(&at);
        if cut.is_some() && off_machines {
            return ends(line, true, cut);
        }
        let on_its_own = placed(&at);
        let up = match helped(&at) {
            Some(up) => look.find_row::<Thread>(up.as_str())?,
            None => {
                line.push(at);
                return ends(line, true, cut);
            }
        };
        let Some(up) = up else {
            let whole = on_its_own && (off_machines || at.helper_of_turn.is_none());
            line.push(at);
            return ends(line, whole, cut);
        };
        if on_its_own {
            let in_vm = !off_machines && !runs_off_machines(&up) && runs_in_vm_of(&at, &up);
            let past = !off_machines && at.helper_of_turn.as_ref().is_some_and(|turn| at_work(&up, turn));
            line.push(at);
            if in_vm {
                cut = None;
            } else if past {
                cut.get_or_insert(line.len());
            } else {
                return ends(line, true, cut);
            }
        } else {
            line.push(at);
            if cut.is_some() && (up.turn_in_vm || left_in_vm(&up) || (!runs_off_machines(&up) && super::integrations::vm_host(look, &up)?.is_some())) {
                cut = None;
            }
        }
        at = up;
    }
    let whole = helped(&at).is_none();
    line.push(at);
    ends(line, whole, cut)
}

/// Whether the very turn of `up` that helper `at` was asked for in
/// (`helper_of_turn`, which alone says which) is at work in an Isolated VM, or
/// was the last placed in one ([`left_in_vm`]): `at` runs in it, though the
/// hub said it placed it on that VM's host. At work in one by either word of
/// it: `up`, a helper itself, may be marked with a turn of its parent's. A
/// helper names that turn only until its own ends, which may be after it.
fn runs_in_vm_of(at: &Thread, up: &Thread) -> bool {
    at.helper_of_turn.as_ref().is_some_and(|turn| ((up.turn_in_vm || left_in_vm(up)) && at_work(up, turn)) || up.turn_placed_in_vm.as_ref() == Some(turn))
}

/// How `row` is kept by where its next turn runs alone
/// (`targets::placed_target`), wherever it still lives.
pub(crate) fn placed(ctx: &Ctx, row: &Thread) -> R<Option<Kept>> {
    match super::targets::placed_target(ctx, row)? {
        Some(target) => target_kept(ctx, &target),
        None => Ok(None),
    }
}

/// Whether `row`'s `command` may be applied on the member's word as far as
/// where the thread is kept goes: always from a bare machine.
pub(crate) fn allows(ctx: &Ctx, row: &Thread, command: &Command) -> R<bool> {
    match kept_for_caller(ctx, row)? {
        None => Ok(true),
        Some(Kept::Vm) => vm_allows(ctx, row, command),
        // A page of another project's wiki, or a contact's, pinned or
        // unpinned touches no machine, but is an agreed decision that is not
        // its own project's (`direct::of_caller`).
        Some(Kept::Sandbox) if matches!(command, Command::WikiPin(pin) if pin.project.is_none() || pin.project != row.project) => Ok(false),
        Some(Kept::Sandbox) => reaches_all(ctx, row, &touched(ctx, row, command)?),
    }
}

/// [`allows`], for the thread acting now: always for anyone else.
pub(crate) fn allows_caller(ctx: &Ctx, command: &Command) -> R<bool> {
    let Actor::Thread { thread } = &ctx.actor else { return Ok(true) };
    match ctx.get::<Thread>(thread.as_str())? {
        Some(row) => allows(ctx, &row, command),
        None => Ok(false),
    }
}

/// Whether the Hive of `project`, by where its discussions run (`role`, its
/// role), may say yes to a job that packs or unpacks on `thread`'s machine:
/// not one in an Isolated VM or on an Agent-Managed server, nor one in a
/// cloud sandbox, for a machine closed to it. Asked before an
/// ask is raised to it, so the job goes to the member and never to a Hive
/// whose yes could not start it (`setting::hive_may_start`).
pub(crate) fn hive_acts_for(ctx: &Ctx, project: &ProjectId, role: &RoleId, thread: &ThreadId) -> R<bool> {
    let target = match ctx.get::<Project>(project.as_str())?.and_then(|p| p.discussion_target) {
        Some(target) => Some(target),
        None => runs_unnamed(ctx, Some(project), Some(role))?,
    };
    match target.map(|target| target_kept(ctx, &target)).transpose()?.flatten() {
        None => Ok(true),
        Some(Kept::Vm) => Ok(false),
        Some(Kept::Sandbox) => work_reaches_all(ctx, &super::reach::of_work(ctx, Some(project))?, &in_thread(ctx, thread)?),
    }
}

/// Whether the thread acting now is kept in an Isolated VM, or as strictly.
pub(crate) fn caller_in_vm(ctx: &Ctx) -> R<bool> {
    let Actor::Thread { thread } = &ctx.actor else { return Ok(false) };
    match ctx.get::<Thread>(thread.as_str())? {
        Some(row) => Ok(kept_for_caller(ctx, &row)? == Some(Kept::Vm)),
        None => Ok(false),
    }
}

/// Whether a command anyone may send, which a kept thread would otherwise
/// apply itself, is the member's to say from where it is kept: a project's
/// places changed or a place removed, a role made or changed, a project
/// made ([`allows`] says no).
pub(crate) fn asks_for_kept(ctx: &Ctx, row: &Thread, command: &Command) -> R<bool> {
    let weighed = matches!(command, Command::ProjectSetPlaces(_) | Command::PlaceRemove(_) | Command::RoleCreate(_) | Command::RoleUpdate(_) | Command::ProjectCreate(_));
    Ok(weighed && !allows(ctx, row, command)?)
}

/// From an Isolated VM, or an Agent-Managed server: its own project's
/// settings, and what is only the thread's own or the member's screens', and
/// of those none that touches a machine or says who may do what. A job is
/// weighed as any of them: its own thread's, or one in a sandbox that packs
/// and unpacks nothing, touches none ([`job`]). `job::checked` refuses an
/// Isolated VM's on any machine besides, but not a server's.
fn vm_allows(ctx: &Ctx, row: &Thread, command: &Command) -> R<bool> {
    use Command as C;
    let widens = matches!(
        command,
        // What runs on its own later, where no VM holds it.
        C::RoutineCreate(_)
            | C::RoutineUpdate(_)
            | C::RoutineTurnOn(_)
            | C::RoutineRunNow(_)
            | C::RoutineTest(_)
            | C::ConnectionMake(_)
            | C::ConnectionUpdate(_)
            | C::ConnectionTest(_)
            // What may be done, by whom, and with what asked first.
            | C::RoleCreate(_)
            | C::RoleUpdate(_)
            | C::ProjectCreate(_)
            | C::ProjectSetGates(_)
            | C::ProjectSetPlaces(_)
            | C::ProjectSetSent(_)
            | C::ThreadAllowPaths(_)
            | C::SidebarPageAllowPaths(_)
            | C::ReachSet(_)
            // An agreed decision made or unmade (`direct::of_caller`).
            | C::WikiPin(_)
            | C::CardSetPublicLinks(_)
            | C::BoardGrantSet(_)
            | C::ChannelRuleSet(_)
            | C::IntegrationSetAccess(_)
            | C::IntegrationUpdate(_)
            | C::SkillCreate(_)
            | C::SkillUpdate(_)
            | C::SkillPutFiles(_)
            | C::SkillSetAccess(_)
            | C::SkillDelete(_)
            // Where a thread runs, and what its VM reaches.
            | C::ProjectSetTarget(_)
            | C::ProjectSetDiscussionTarget(_)
            | C::ProjectSetVmNetwork(_)
            | C::ThreadSetTarget(_)
            | C::ThreadSetVmNetwork(_)
    );
    if widens || !touched(ctx, row, command)?.is_empty() {
        return Ok(false);
    }
    if let Some(project) = super::setting::project_in(ctx, command)? {
        return Ok(row.project.as_ref() == Some(&project));
    }
    Ok(match command {
        // The member's own read marks and the order of his threads.
        C::MemberSeen(_) | C::MemberWhatsNewSeen(_) | C::ThreadSeen(_) | C::ThreadReorder(_) => true,
        // One of its own project's threads, or itself.
        _ => match super::setting::thread_of(command) {
            Some(thread) if thread == row.id => true,
            Some(thread) => row.project.is_some() && ctx.get::<Thread>(thread.as_str())?.is_some_and(|t| t.project == row.project),
            // The workspace's.
            None => false,
        },
    })
}

/// The machines one part of a command touches.
#[derive(Clone, Debug, PartialEq)]
enum Machines {
    /// This one.
    One(NodeId),
    /// Every machine that serves this work: any may be picked.
    Serving(Box<Reaching>),
    /// Every machine of the workspace.
    Every,
    /// One not known (a place no machine has joined, a row not there).
    Unknown,
}

/// Whether `row`'s thread itself reaches every machine named, and each
/// takes remote commands. Where any of several may be picked, there must
/// be one at least.
fn reaches_all(ctx: &Ctx, row: &Thread, touched: &[Machines]) -> R<bool> {
    work_reaches_all(ctx, &super::reach::reaching(ctx, row)?, touched)
}

/// [`reaches_all`], for work reaching as `mine`.
fn work_reaches_all(ctx: &Ctx, mine: &Reaching, touched: &[Machines]) -> R<bool> {
    if touched.is_empty() {
        return Ok(true);
    }
    let places = ctx.list::<Place>("1", &[])?;
    let machines: Vec<Node> = ctx.list::<Node>("1", &[])?.into_iter().filter(Node::is_machine).collect();
    let open = |node: &Node| node.remote_commands && pill_proto::targets::machine_reaches(&[], &places, &node.id, Some(node), false, mine);
    // As a routine's program is placed (`routine::runs_on_serves`): by any
    // place of the machine's; with none, by the machine's own reach.
    let serves = |node: &Node, work: &Reaching| {
        work.covers(&pill_proto::targets::node_reach(&places, &node.id)) || places.iter().any(|p| p.node.as_ref() == Some(&node.id) && work.covers(&p.reach))
    };
    let all_open = |of: Vec<&Node>| !of.is_empty() && of.into_iter().all(open);
    Ok(touched.iter().all(|touches| match touches {
        Machines::One(id) => machines.iter().find(|n| &n.id == id).is_some_and(open),
        Machines::Serving(work) => all_open(machines.iter().filter(|n| serves(n, work)).collect()),
        Machines::Every => all_open(machines.iter().collect()),
        Machines::Unknown => false,
    }))
}

/// The machines `command` runs something on, sets up, or opens to more
/// work, as it would once applied: none for one that touches none. A
/// setting that starts running code, or changes what a machine runs or who
/// may use it, belongs here; `every_setting_says_whether_it_touches_a_machine`
/// holds each to being weighed when it is added.
fn touched(ctx: &Ctx, row: &Thread, command: &Command) -> R<Vec<Machines>> {
    use Command as C;
    Ok(match command {
        // ---- Programs and turns that run on their own.
        C::RoutineCreate(a) => routine(
            ctx,
            &Runs { scope: &a.scope, reads: a.reads.as_ref(), when: &a.when, does: &a.does, settings: &a.settings, gate: a.gate.as_ref(), last_thread: None, last_item: None },
        )?,
        C::RoutineUpdate(a) => match ctx.get::<Routine>(a.routine.as_str())? {
            // As it would be once changed.
            Some(was) => {
                let gate = match &a.gate {
                    Some(gate) => gate.as_ref(),
                    None => was.gate.as_ref(),
                };
                routine(
                    ctx,
                    &Runs {
                        reads: a.reads.as_ref().or(was.reads.as_ref()),
                        when: a.when.as_ref().unwrap_or(&was.when),
                        does: a.does.as_ref().unwrap_or(&was.does),
                        settings: a.settings.as_ref().unwrap_or(&was.settings),
                        gate,
                        ..Runs::of(&was)
                    },
                )?
            }
            None => vec![Machines::Unknown],
        },
        C::RoutineTurnOn(a) | C::RoutineRunNow(a) | C::RoutineTest(a) => match ctx.get::<Routine>(a.routine.as_str())? {
            Some(was) => routine(ctx, &Runs::of(&was))?,
            None => vec![Machines::Unknown],
        },
        C::ConnectionMake(a) => {
            let own = super::reach::reaching(ctx, row)?.own.project;
            match &a.reach {
                Some(reach) => connection(ctx, &a.runs_on, reach)?,
                None => connection(ctx, &a.runs_on, &own.map_or_else(Reach::everywhere, only))?,
            }
        }
        C::ConnectionUpdate(a) => match ctx.get::<Connection>(a.connection.as_str())? {
            Some(was) => {
                let mut on = connection(ctx, &was.reader.runs_on, &was.reach)?;
                if let Some(runs_on) = &a.runs_on {
                    on.extend(connection(ctx, runs_on, &was.reach)?);
                }
                on
            }
            None => vec![Machines::Unknown],
        },
        C::ConnectionSignIn(a) | C::ConnectionTest(a) => match ctx.get::<Connection>(a.connection.as_str())? {
            Some(was) => connection(ctx, &was.reader.runs_on, &was.reach)?,
            None => vec![Machines::Unknown],
        },
        C::JobStart(a) => job(ctx, row, a)?,
        // ---- A machine's own settings, and what runs or stops on it.
        C::NodeSetSkills(NodeSetSkills { node, place, .. }) | C::NodeSetMcpServers(NodeSetMcpServers { node, place, .. }) => match (node, place) {
            (Some(node), _) => vec![Machines::One(node.clone())],
            (None, Some(place)) => vec![at_place(ctx, place)?],
            (None, None) => vec![Machines::Unknown],
        },
        // One that is not there yet.
        C::NodePair(_) => vec![Machines::Unknown],
        C::NodeRename(a) => vec![Machines::One(a.node.clone())],
        C::NodePause(a)
        | C::NodeResume(a)
        | C::NodeTurnOff(a)
        | C::NodeRevoke(a)
        | C::NodeCuaRestart(a)
        | C::NodeCuaReleaseLease(a)
        | C::NodeCuaRefresh(a)
        | C::NodeStorageRefresh(a)
        | C::NodeSpotlightRefresh(a) => vec![Machines::One(a.node.clone())],
        C::NodeCuaPermissionOpen(a) | C::NodeCuaPermissionRequest(a) => vec![Machines::One(a.node.clone())],
        C::NodeVmConfigure(a) => vec![Machines::One(a.node.clone())],
        C::NodeVmStop(a) => vec![Machines::One(a.node.clone())],
        C::NodeCuaConfigure(a) => vec![Machines::One(a.node.clone())],
        C::NodeRemoteCommandsConfigure(a) => vec![Machines::One(a.node.clone())],
        C::NodeRetentionConfigure(a) => vec![Machines::One(a.node.clone())],
        C::NodeSpotlightConfigure(a) => vec![Machines::One(a.node.clone())],
        C::NodeGcRun(a) => vec![Machines::One(a.node.clone())],
        C::HarnessSignIn(a) => vec![Machines::One(a.node.clone())],
        C::HarnessUpdate(a) => vec![Machines::One(a.node.clone())],
        // A sign-in a CLI keeps on a machine, lent to the work it serves;
        // as is changing who that is (`ReachSet`, below).
        C::GitAccountAdd(GitAccountAdd { sign_in: GitSignIn::Cli { node, .. }, .. }) | C::GitAccountUpdate(GitAccountUpdate { sign_in: Some(GitSignIn::Cli { node, .. }), .. }) => {
            vec![Machines::One(node.clone())]
        }
        C::SourceAdd(a) => vec![Machines::One(a.node.clone())],
        C::SourceRescan(a) => vec![Machines::One(a.node.clone())],
        // ---- What every machine runs, or how the hub itself does.
        C::PluginInstall(_)
        | C::PluginAttach(_)
        | C::PluginUpdate(_)
        | C::PluginRemove(_)
        | C::HarnessAdd(_)
        | C::HarnessSet(_)
        | C::HarnessSetVersion(_)
        | C::HarnessSetAuth(_)
        | C::HarnessSetSources(_)
        | C::HarnessSetModel(_)
        | C::HarnessSetModels(_)
        | C::HarnessRemove(_)
        | C::McpServerAdd(_)
        | C::McpServerUpdate(_)
        | C::McpServerSetAccess(_)
        | C::McpServerRemove(_)
        | C::McpServerTest(_)
        | C::FleetUpdateStart(_)
        | C::FleetUpdateResume(_)
        | C::WorkspaceSetAutoUpdate(_)
        | C::WorkspaceSetReleaseChannel(_)
        | C::WorkspaceSetHubNode(_)
        | C::WorkspacePauseHub(_)
        | C::WorkspaceResumeHub(_)
        | C::WorkspaceTurnOffHub(_)
        | C::WorkspaceSetConnection(_)
        | C::WorkspaceSetFolderAccess(_)
        | C::NodeEnableOnHub(_)
        | C::NodeDisableOnHub(_)
        | C::DictationLocalModelDownload(_)
        | C::DictationLocalModelRemove(_)
        | C::TtsLocalModelDownload(_)
        | C::TtsLocalModelRemove(_)
        | C::IntegrationPluginApprove(_)
        | C::IntegrationPluginRemove(_) => vec![Machines::Every],
        // A skill is laid out wherever the threads it is for run.
        C::SkillCreate(a) => given_to(ctx, a.access.as_ref().unwrap_or(&AccessPolicy::open()))?,
        C::SkillUpdate(a) => skill(ctx, &a.id, a.access.as_ref())?,
        C::SkillPutFiles(a) => skill(ctx, &a.id, None)?,
        C::SkillSetAccess(a) => skill(ctx, &a.id, Some(&a.access))?,
        C::SkillDelete(a) => skill(ctx, &a.id, None)?,
        // ---- Integrations: the machine each is kept on.
        C::IntegrationPluginAdd(a) => vec![Machines::One(a.node.clone())],
        C::IntegrationInstall(a) => vec![Machines::One(a.node_id.clone())],
        C::IntegrationConnect(a) => a.default_node.iter().cloned().map(Machines::One).collect(),
        C::IntegrationUpdate(a) => {
            let mut on = match ctx.get::<IntegrationConnectionRow>(a.connection.as_str())? {
                Some(was) => integration(ctx, &was.integration_id)?,
                None => vec![Machines::Unknown],
            };
            on.extend(a.default_node.iter().cloned().map(Machines::One));
            on
        }
        C::IntegrationDisconnect(a) => match ctx.get::<IntegrationConnectionRow>(a.connection.as_str())? {
            Some(was) => integration(ctx, &was.integration_id)?,
            None => vec![Machines::Unknown],
        },
        C::IntegrationSetAccess(a) => integration(ctx, &a.integration_id)?,
        C::IntegrationProfileAdd(a) => match &a.node {
            Some(node) => vec![Machines::One(node.clone())],
            None => integration(ctx, &a.integration_id)?,
        },
        C::IntegrationProfileUpdate(a) => {
            let mut on = match ctx.get::<IntegrationProfileRow>(a.profile.as_str())? {
                Some(was) => integration(ctx, &was.integration_id)?,
                None => vec![Machines::Unknown],
            };
            on.extend(a.node.iter().cloned().map(Machines::One));
            on
        }
        C::IntegrationProfileRemove(a) => match ctx.get::<IntegrationProfileRow>(a.profile.as_str())? {
            Some(was) => integration(ctx, &was.integration_id)?,
            None => vec![Machines::Unknown],
        },
        // The machine it was pinned to as a thread asked, where it was.
        C::IntegrationProfileSecretSet(IntegrationProfileSecretSet { integration_id, node_id, .. }) | C::IntegrationProfileSecretClear(IntegrationProfileSecretClear { integration_id, node_id, .. }) => match node_id {
            Some(node) => vec![Machines::One(node.clone())],
            None => integration(ctx, integration_id)?,
        },
        // ---- Who may use a machine, and what of it.
        // One removed leaves its machine to every work (`node_reach`).
        C::PlaceUpdate(PlaceUpdate { place, .. }) | C::PlaceRemove(OnPlace { place }) => vec![at_place(ctx, place)?],
        // A new one is on the hub's machine, or on one yet to join it.
        C::PlaceAdd(_) => vec![Machines::Unknown],
        C::ReachSet(a) => match &a.target {
            ReachTarget::Place { place } => vec![at_place(ctx, place)?],
            ReachTarget::NodeVm { node } => vec![Machines::One(node.clone())],
            ReachTarget::Connection { connection: id } => match ctx.get::<Connection>(id.as_str())? {
                Some(was) => {
                    let mut on = connection(ctx, &was.reader.runs_on, &was.reach)?;
                    on.extend(connection(ctx, &was.reader.runs_on, a.reach.as_ref().unwrap_or(&Reach::everywhere()))?);
                    on
                }
                None => vec![Machines::Unknown],
            },
            ReachTarget::GitAccount { git_account } => match ctx.get::<GitAccount>(git_account.as_str())? {
                Some(GitAccount { sign_in: GitSignIn::Cli { node, .. }, .. }) => vec![Machines::One(node)],
                Some(_) => Vec::new(),
                None => vec![Machines::Unknown],
            },
            ReachTarget::Account { .. } | ReachTarget::Channel { .. } | ReachTarget::Resource { .. } | ReachTarget::SandboxProvider { .. } => Vec::new(),
        },
        C::ProjectSetPlaces(a) => project_places(ctx, a)?,
        // Folders of a machine's its project's work then carries anywhere.
        C::ProjectSetSent(a) => sent_folders(ctx, a)?,
        // Which folders of a machine threads read and write there.
        C::NodeSetFolderAccess(a) => vec![Machines::One(a.node.clone())],
        C::ProjectSetFolderAccess(a) => vec![match &a.node {
            Some(node) => Machines::One(node.clone()),
            None => work(ctx, Some(&a.project))?,
        }],
        C::ThreadAllowPaths(a) => match (&a.node, ctx.get::<Thread>(a.thread.as_ref().unwrap_or(&row.id).as_str())?) {
            (Some(node), _) => vec![Machines::One(node.clone())],
            (None, Some(thread)) => vec![Machines::Serving(Box::new(super::reach::reaching(ctx, &thread)?))],
            (None, None) => vec![Machines::Unknown],
        },
        C::SidebarPageAllowPaths(a) => vec![Machines::One(a.node.clone())],
        // ---- Where a role's threads run.
        C::RoleCreate(a) => {
            let mut on: Vec<Machines> = a.target.iter().filter_map(on_target).collect();
            for place in &a.may_use.places {
                on.push(at_place(ctx, place)?);
            }
            // Naming no target, its threads run where the project's new ones do.
            if a.target.is_none() {
                let project = match &a.scope {
                    Scope::Project { project } => Some(project),
                    Scope::Workspace => None,
                };
                on.extend(lands_on(ctx, project, runs_unnamed(ctx, project, None)?)?);
            }
            on
        }
        C::RoleUpdate(a) => role(ctx, a)?,
        _ => Vec::new(),
    })
}

/// Whether `command` touches a machine at all, for the guard that holds
/// every setting to saying so.
#[cfg(test)]
pub(crate) fn touches_a_machine(ctx: &Ctx, row: &Thread, command: &Command) -> R<bool> {
    Ok(!touched(ctx, row, command)?.is_empty())
}

/// A reach of one project alone.
fn only(project: ProjectId) -> Reach {
    Reach { projects: ProjectReach::Only { projects: vec![project] }, threads: ThreadReach::None, ..Reach::nowhere() }
}

/// Every machine that serves a project's work (none: outside projects).
fn work(ctx: &Ctx, project: Option<&ProjectId>) -> R<Machines> {
    Ok(Machines::Serving(Box::new(super::reach::of_work(ctx, project)?)))
}

/// The machine at a place.
fn at_place(ctx: &Ctx, place: &PlaceId) -> R<Machines> {
    Ok(ctx.get::<Place>(place.as_str())?.and_then(|p| p.node).map_or(Machines::Unknown, Machines::One))
}

/// The machine a target names: a node, or the one its Isolated VM is on.
/// None for a sandbox.
fn on_target(target: &ExecTarget) -> Option<Machines> {
    target.node().cloned().map(Machines::One)
}

/// Every machine that serves any work `reach` covers: each project's it
/// names alone, or, for any wider one, every machine.
fn reached_by(ctx: &Ctx, reach: &Reach) -> R<Vec<Machines>> {
    match (&reach.projects, &reach.threads) {
        (ProjectReach::Only { projects }, ThreadReach::None) if reach.lines.is_empty() && !projects.is_empty() => projects.iter().map(|p| work(ctx, Some(p))).collect(),
        _ => Ok(vec![Machines::Every]),
    }
}

/// Where a connection's program runs for the work it serves.
fn connection(ctx: &Ctx, runs_on: &RunsOn, reach: &Reach) -> R<Vec<Machines>> {
    match runs_on {
        RunsOn::Node { node } => Ok(vec![Machines::One(node.clone())]),
        RunsOn::Kind { .. } => reached_by(ctx, reach),
    }
}

/// Where a skill is laid out: wherever the threads given it run.
fn given_to(ctx: &Ctx, access: &AccessPolicy) -> R<Vec<Machines>> {
    match &access.audience {
        AudienceScope::Scoped { projects, assistant } if *assistant || !projects.is_empty() => {
            let mut on = projects.iter().map(|p| work(ctx, Some(p))).collect::<R<Vec<_>>>()?;
            if *assistant {
                on.push(work(ctx, None)?);
            }
            Ok(on)
        }
        _ => Ok(vec![Machines::Every]),
    }
}

/// Where a skill the hub keeps is laid out, and would be (`then`).
fn skill(ctx: &Ctx, id: &SkillId, then: Option<&AccessPolicy>) -> R<Vec<Machines>> {
    let Some(was) = ctx.get::<SkillRow>(id.as_str())? else { return Ok(vec![Machines::Unknown]) };
    let mut on = given_to(ctx, &was.access)?;
    if let Some(then) = then {
        on.extend(given_to(ctx, then)?);
    }
    Ok(on)
}

/// The machines an integration is kept on: its connection's, and each
/// profile's own. None for one kept on no machine.
fn integration(ctx: &Ctx, id: &str) -> R<Vec<Machines>> {
    let id = id.trim();
    let connections = ctx.list::<IntegrationConnectionRow>("1", &[])?.into_iter().filter(|c| c.integration_id == id).filter_map(|c| c.default_node_id);
    let profiles = ctx.list::<IntegrationProfileRow>("1", &[])?.into_iter().filter(|p| p.integration_id == id).filter_map(|p| p.node_id);
    let mut nodes: Vec<NodeId> = connections.chain(profiles).collect();
    nodes.sort();
    nodes.dedup();
    Ok(nodes.into_iter().map(Machines::One).collect())
}

/// The machines a project's change of places opens to its work: each place
/// switched on that was not, or, with none left on (any place then
/// serves), every one that serves the project.
fn project_places(ctx: &Ctx, a: &ProjectSetPlaces) -> R<Vec<Machines>> {
    let Some(project) = ctx.get::<Project>(a.project.as_str())? else { return Ok(vec![Machines::Unknown]) };
    let mut on = Vec::new();
    for (then, was) in [(&a.threads, &project.settings.task_places), (&a.jobs, &project.settings.job_places)] {
        let Some(then) = then else { continue };
        let was_on = |place: &PlaceId| was.iter().any(|s| s.on && &s.place == place);
        for switch in then.iter().filter(|s| s.on && !was_on(&s.place)) {
            on.push(at_place(ctx, &switch.place)?);
        }
        if !then.iter().any(|s| s.on) && was.iter().any(|s| s.on) {
            on.push(work(ctx, Some(&a.project))?);
        }
    }
    Ok(on)
}

/// The machines a project's change of sent folders opens to its work: the
/// one each folder it did not send is bound to, or, for a folder on any,
/// every one that serves the project. Folders dropped open none.
fn sent_folders(ctx: &Ctx, a: &ProjectSetSent) -> R<Vec<Machines>> {
    let Some(project) = ctx.get::<Project>(a.project.as_str())? else { return Ok(vec![Machines::Unknown]) };
    let had = pill_proto::sent_folders_kept(&project.settings.sent.folders);
    super::setting::widened_folders(&had, &a.sent.folders)
        .into_iter()
        .map(|folder| match &folder.node {
            Some(node) => Ok(Machines::One(node.clone())),
            None => work(ctx, Some(&a.project)),
        })
        .collect()
}

/// The machines a role's change sends its threads to, or lets them use.
fn role(ctx: &Ctx, a: &RoleUpdate) -> R<Vec<Machines>> {
    let mut on: Vec<Machines> = a.target.iter().filter_map(on_target).collect();
    let clears_target = a.clear.contains(&RoleField::Target);
    let frees_places = a.clear.contains(&RoleField::MayUse) || a.may_use.is_some();
    if !clears_target && !frees_places {
        return Ok(on);
    }
    let Some(was) = ctx.get::<Role>(a.role.as_str())? else { return Ok(vec![Machines::Unknown]) };
    let project = match &was.scope {
        Scope::Project { project } => Some(project),
        Scope::Workspace => None,
    };
    if clears_target && was.target.is_some() {
        on.extend(lands_on(ctx, project, runs_unnamed(ctx, project, None)?)?);
    }
    if frees_places {
        let then = a.may_use.as_ref().map(|m| m.places.as_slice()).unwrap_or_default();
        for place in then.iter().filter(|p| !was.may_use.places.contains(p)) {
            on.push(at_place(ctx, place)?);
        }
        // Naming none, a role may use every place.
        if then.is_empty() && !was.may_use.places.is_empty() {
            on.push(work(ctx, project)?);
        }
    }
    Ok(on)
}

/// Where a new thread of `project` in `role` runs when it names no target
/// of its own: its role's, else its project's, else where new runs start
/// (`targets::effective_target`, for a thread not made yet).
fn runs_unnamed(ctx: &Ctx, project: Option<&ProjectId>, role: Option<&RoleId>) -> R<Option<ExecTarget>> {
    let role = match role {
        Some(role) => ctx.get::<Role>(role.as_str())?.and_then(|r| r.target),
        None => None,
    };
    let project = match project {
        Some(project) => ctx.get::<Project>(project.as_str())?.and_then(|p| p.target),
        None => None,
    };
    let workspace: Workspace = ctx.need(WORKSPACE_KEY)?;
    Ok(pill_proto::targets::effective_for_role(None, role.as_ref(), project.as_ref(), workspace.default_target.as_ref()))
}

/// Where new work of `project` runs when `target` is where it goes: on the
/// machine it names, in no machine for a sandbox, or, with none, on any
/// that serves it.
fn lands_on(ctx: &Ctx, project: Option<&ProjectId>, target: Option<ExecTarget>) -> R<Vec<Machines>> {
    Ok(match target {
        Some(target) => on_target(&target).into_iter().collect(),
        None => vec![work(ctx, project)?],
    })
}

/// What of a routine says where it runs, as it is or would be once changed.
#[derive(Clone, Copy)]
struct Runs<'a> {
    scope: &'a Scope,
    reads: Option<&'a Reads>,
    when: &'a RoutineWhen,
    does: &'a RoutineDoes,
    settings: &'a RoutineSettings,
    gate: Option<&'a RoutineGate>,
    /// The thread and the task its last run went to, gone on with by one
    /// that keeps to the same.
    last_thread: Option<&'a ThreadId>,
    last_item: Option<&'a ItemId>,
}

impl<'a> Runs<'a> {
    fn of(row: &'a Routine) -> Runs<'a> {
        Runs {
            scope: &row.scope,
            reads: row.reads.as_ref(),
            when: &row.when,
            does: &row.does,
            settings: &row.settings,
            gate: row.gate.as_ref(),
            last_thread: row.last_thread.as_ref(),
            last_item: row.last_item.as_ref(),
        }
    }
}

/// Where a routine's programs run, and the turns it starts.
fn routine(ctx: &Ctx, runs: &Runs) -> R<Vec<Machines>> {
    let Runs { reads, when, does, settings, gate, .. } = *runs;
    let project = match runs.scope {
        Scope::Project { project } => Some(project),
        Scope::Workspace => None,
    };
    let program = |runs_on: &RoutineRunsOn| -> R<Machines> {
        match runs_on {
            RoutineRunsOn::Node { node } => Ok(Machines::One(node.clone())),
            RoutineRunsOn::Place { place } => at_place(ctx, place),
            // Any machine that serves its work may be picked.
            RoutineRunsOn::ProjectDefault | RoutineRunsOn::Kind { .. } => work(ctx, project),
        }
    };
    let mut on = Vec::new();
    if let Some(reads) = reads {
        match ctx.get::<Connection>(reads.connection.as_str())? {
            Some(row) => match &row.reader.runs_on {
                RunsOn::Node { node } => on.push(Machines::One(node.clone())),
                RunsOn::Kind { .. } => on.push(work(ctx, project)?),
            },
            None => on.push(Machines::Unknown),
        }
    }
    match when {
        RoutineWhen::Watch(watch) => on.push(program(&watch.runs_on)?),
        // Run where the integration is kept, on a machine that serves it.
        RoutineWhen::IntegrationTrigger(trigger) => {
            on.push(work(ctx, project)?);
            on.extend(integration(ctx, &trigger.integration_id)?);
        }
        _ => {}
    }
    if let Some(gate) = gate {
        on.push(program(&gate.runs_on)?);
        if let Some(poll) = &gate.integration_poll {
            on.extend(integration(ctx, &poll.integration_id)?);
        }
    }
    match does {
        RoutineDoes::Script { runs_on, on_error, .. } => {
            on.push(program(runs_on)?);
            if let Some(wake) = on_error {
                on.extend(match &wake.thread {
                    Some(thread) => in_thread(ctx, thread)?,
                    None => opened(ctx, project, wake.role.as_ref(), settings)?,
                });
            }
        }
        RoutineDoes::Turn { role, .. } => match does.target().unwrap_or_default() {
            RoutineTarget::Thread { thread } => on.extend(in_thread(ctx, &thread)?),
            RoutineTarget::NewThread => on.extend(opened(ctx, project, role.as_ref(), settings)?),
            // The one its last run went to, and a new one once that is gone.
            RoutineTarget::SameThread => {
                if let Some(last) = runs.last_thread {
                    on.extend(in_thread(ctx, last)?);
                }
                on.extend(opened(ctx, project, role.as_ref(), settings)?);
            }
            RoutineTarget::NewTask { .. } => on.extend(by_roles(ctx, project, None)?),
            RoutineTarget::SameTask { .. } => {
                if let Some(last) = runs.last_item {
                    on.extend(in_task(ctx, last)?);
                }
                on.extend(by_roles(ctx, project, None)?);
            }
            RoutineTarget::Task { item } => {
                on.extend(in_task(ctx, &item)?);
                on.extend(by_roles(ctx, project, None)?);
            }
        },
        RoutineDoes::File { .. } | RoutineDoes::Check { .. } => {}
    }
    Ok(on)
}

/// Where a turn in a thread that is there runs: where that thread is.
fn in_thread(ctx: &Ctx, thread: &ThreadId) -> R<Vec<Machines>> {
    match ctx.get::<Thread>(thread.as_str())? {
        Some(row) => home(ctx, &row),
        None => Ok(vec![Machines::Unknown]),
    }
}

/// Where a thread a routine opens for its turn runs, as `routine::dispatch`
/// opens it: at the target the routine names, which is ahead of its role's,
/// its project's and the workspace's; else wherever those send it. A place
/// it names is weighed beside either.
fn opened(ctx: &Ctx, project: Option<&ProjectId>, role: Option<&RoleId>, settings: &RoutineSettings) -> R<Vec<Machines>> {
    let mut on = Vec::new();
    if let Some(place) = &settings.place {
        on.push(at_place(ctx, place)?);
    }
    match &settings.target {
        Some(target) => on.extend(on_target(target)),
        None => on.extend(by_roles(ctx, project, role)?),
    }
    Ok(on)
}

/// Where the thread that takes a task again runs: at the task's own target
/// and place, and wherever its holder's role sends its threads.
fn in_task(ctx: &Ctx, item: &ItemId) -> R<Vec<Machines>> {
    let Some(row) = ctx.get::<Item>(item.as_str())? else { return Ok(vec![Machines::Unknown]) };
    let mut on: Vec<Machines> = row.target.iter().filter_map(on_target).collect();
    if let Some(place) = &row.place {
        on.push(at_place(ctx, place)?);
    }
    if let Holder::Agent { role } = &row.holder {
        on.extend(lands_on(ctx, row.project.as_ref(), runs_unnamed(ctx, row.project.as_ref(), role.as_ref())?)?);
    }
    Ok(on)
}

/// Where new work of `project` that names no place of its own runs: by its
/// discussions, its Hive, its workhorse or `role`.
fn by_roles(ctx: &Ctx, project: Option<&ProjectId>, role: Option<&RoleId>) -> R<Vec<Machines>> {
    let mut roles: Vec<Option<RoleId>> = vec![None];
    roles.extend(role.cloned().map(Some));
    let mut on = Vec::new();
    if let Some(project) = project {
        for kind in [ProjectRole::Hive, ProjectRole::Workhorse] {
            roles.extend(crate::may::project_role(ctx, project, kind)?.map(|r| Some(r.id)));
        }
        let discussions = ctx.get::<Project>(project.as_str())?.and_then(|p| p.discussion_target);
        on.extend(discussions.iter().filter_map(on_target));
    }
    for role in roles {
        on.extend(lands_on(ctx, project, runs_unnamed(ctx, project, role.as_ref())?)?);
    }
    on.dedup();
    Ok(on)
}

/// The machines a thread works on: the ones it may be on now ([`now_on`]),
/// and the one its next turn runs on where it is set to run on another, a
/// thread still in a sandbox too. One set to run in a sandbox next is still
/// on the machine it last ran on.
fn home(ctx: &Ctx, row: &Thread) -> R<Vec<Machines>> {
    let next = match super::targets::effective_target(ctx, row)? {
        Some(target) if super::targets::isolating(&target) => None,
        Some(target) => on_target(&target),
        None => match &row.pinned_place {
            Some(place) => Some(at_place(ctx, place)?),
            None => None,
        },
    };
    let mut on = now_on(ctx, row, next.is_some())?;
    on.extend(next);
    Ok(on)
}

/// The machines `row`'s thread may be on now, by where it last ran and never
/// by where it is set to run next: a target moved to a sandbox leaves it on
/// its machine until a turn runs in that sandbox, and the hub runs its
/// commands and packs its folders there till then (`ThreadView::runner`).
/// None for one in a sandbox or an Isolated VM, whose jobs that touch a
/// machine are refused whole (`job::checked`), and for one that never ran
/// and is `placed_next`.
///
/// The node it lives on says it first (a provider's pool sandbox is one, but
/// no machine), then a sandbox the hub said it runs in, itself: a parent
/// placed in one since, on the very turn it helps, may have left it behind
/// on its machine. A row that names neither says nothing of one that ran, or
/// of a helper its parent's harness may run: that one runs beside its
/// parent, and the hub alone knows on which machine where the parent is at
/// no place (`run::helper_wanted`). It may be on any machine there is: one
/// kept from its work since it started there runs it still.
///
/// Nor is the node a helper's row names enough, unless the hub placed its
/// turn there ([`placed_on_its_node`]): it may be from a turn before, and
/// the task it was given since runs beside its parent. So it is on that one
/// or on its parent's.
fn now_on(ctx: &Ctx, row: &Thread, placed_next: bool) -> R<Vec<Machines>> {
    // By where it is set to run alone. A turn still in a VM its thread was
    // moved out of (`Thread::turn_in_vm`), whose jobs that touch a machine
    // `job::checked` refuses too (`targets::in_isolated_vm`), is weighed here
    // by the machine its row names, never taken to touch none.
    if super::targets::placed_in_vm(ctx, row)? {
        return Ok(Vec::new());
    }
    if let Some(node) = &row.node {
        let mut on: Vec<Machines> = machine(ctx, node)?.into_iter().collect();
        if helped(row).is_some() && !placed_on_its_node(row) {
            let beside = beside_parent(ctx, row)?;
            if matches!(beside.top, Top::Unsaid) {
                on.push(Machines::Every);
            }
            on.extend(beside.on.into_iter().filter(|up| up != node).map(Machines::One));
        }
        return Ok(on);
    }
    if super::job::said_in_cloud_sandbox(row) {
        return Ok(Vec::new());
    }
    let place = row.place.as_ref().map(|place| at_place(ctx, place)).transpose()?;
    let ran = row.state == ThreadState::Running || row.last_turn.is_some();
    let beside = match helped(row) {
        Some(_) => Some(beside_parent(ctx, row)?),
        None => None,
    };
    let unsaid = match &beside {
        // Started to help from a sandbox (`thread.create`) and not run yet:
        // the hub places it, as any new thread. One its parent's harness
        // started waits to run too, and only `helper_of_turn` tells it from
        // that one: the hub has said nothing of either (`turn_node`).
        Some(Beside { top: Top::Sandbox, on }) if on.is_empty() => ran || row.helper_of_turn.is_some(),
        Some(_) => true,
        None => ran && place.is_none(),
    };
    if unsaid {
        let mut on: Vec<Machines> = place.into_iter().collect();
        on.push(Machines::Every);
        // Its parent's too, where that is none of the workspace's machines.
        on.extend(beside.into_iter().flat_map(|beside| beside.on).map(Machines::One));
        return Ok(on);
    }
    if let Some(place) = place {
        return Ok(vec![place]);
    }
    // Never run: only where it is set to run says where it will be.
    if placed_next || super::targets::isolated_target(ctx, row)?.is_some() {
        return Ok(Vec::new());
    }
    Ok(vec![Machines::Serving(Box::new(super::reach::reaching(ctx, row)?))])
}

/// `node`, where it is a machine or one not known: none for a provider's
/// pool sandbox.
fn machine(ctx: &Ctx, node: &NodeId) -> R<Option<Machines>> {
    let sandbox = ctx.get::<Node>(node.as_str())?.is_some_and(|n| n.sandbox.is_some());
    Ok((!sandbox).then(|| Machines::One(node.clone())))
}

/// The thread `row` helps, if it helps one.
fn helped(row: &Thread) -> Option<&ThreadId> {
    row.parent.as_ref().filter(|p| p.parent_as == ParentAs::Helper).map(|p| &p.thread)
}

/// Where the thread a helper helps is now, as the record says it: the
/// machines it may be on, and what the nearest one whose word holds says.
struct Beside {
    on: Vec<NodeId>,
    top: Top,
}

enum Top {
    Machine,
    Sandbox,
    Unsaid,
}

/// Where the nearest thread above helper `row` whose row says where it is
/// is, looked up at most [`HELPER_WALK_LIMIT`] parents. One that helps too
/// and names a node the hub did not place it on ([`placed_on_its_node`]) may
/// be there or beside its own parent: its machine is kept, and the look goes
/// on.
fn beside_parent(ctx: &Ctx, row: &Thread) -> R<Beside> {
    let mut on = Vec::new();
    let mut at = row.clone();
    for _ in 0..HELPER_WALK_LIMIT {
        let Some(up) = helped(&at).map(|up| ctx.get::<Thread>(up.as_str())).transpose()?.flatten() else { break };
        if let Some(node) = &up.node {
            let on_machine = machine(ctx, node)?.is_some();
            if on_machine && !on.contains(node) {
                on.push(node.clone());
            }
            if helped(&up).is_none() || placed_on_its_node(&up) {
                return Ok(Beside { on, top: if on_machine { Top::Machine } else { Top::Sandbox } });
            }
        } else if super::job::said_in_cloud_sandbox(&up) {
            return Ok(Beside { on, top: Top::Sandbox });
        }
        at = up;
    }
    Ok(Beside { on, top: Top::Unsaid })
}

/// Whether a run of helper `row` that its parent's harness has may be off
/// `machine`, by where that harness is: its parent's row names another machine
/// or none, or says it is in an Isolated VM or a cloud sandbox, or was left in
/// one. A parent whose own harness another runs in turn is looked past to that
/// one ([`placed_on_its_node`]), at most [`HELPER_WALK_LIMIT`] of them.
///
/// Its parent's row says where the run is only while it is of the very turn
/// the helper was asked for in (`Thread::helper_of_turn`, where it names one):
/// the run goes on though its parent's next turn is placed elsewhere. Fails
/// closed: off where that is another turn, or a parent is not there. So a run
/// that outlasts its parent's turn is read as beside it still while that turn
/// is its last, and as off any machine once its next one is placed, even on
/// one that parent never left: the record keeps no machine of a turn before
/// the last.
pub(crate) fn beside_parent_off(ctx: &Ctx, row: &Thread, machine: &NodeId) -> R<bool> {
    let mut at = row.clone();
    for _ in 0..HELPER_WALK_LIMIT {
        let Some(up) = helped(&at).map(|up| ctx.get::<Thread>(up.as_str())).transpose()?.flatten() else { return Ok(true) };
        let own = helped(&up).is_none() || placed_on_its_node(&up);
        // The turn its row says the place of: the hub says nothing of one its
        // own parent's harness runs, and of any other once it placed it.
        let of = match up.state == ThreadState::Running && !(own && up.turn_unsaid) {
            true => up.turn.as_ref(),
            false => up.last_turn.as_ref().filter(|_| own).map(|last| &last.turn),
        };
        if at.helper_of_turn.is_some() && at.helper_of_turn.as_ref() != of {
            return Ok(true);
        }
        let elsewhere = match &up.node {
            Some(node) => node != machine,
            None => own,
        };
        if elsewhere || kept_now(ctx, &up)?.is_some() || left_off_machines(&up) {
            return Ok(true);
        }
        if own {
            return Ok(false);
        }
        at = up;
    }
    Ok(true)
}

/// Where a job runs, or takes files from: the machine it names, else its
/// thread's. A job in a sandbox that sends and brings back nothing touches
/// none, nor does the caller's own, which runs where it does.
fn job(ctx: &Ctx, row: &Thread, a: &JobStart) -> R<Vec<Machines>> {
    if let Some(node) = &a.node {
        return Ok(vec![Machines::One(node.clone())]);
    }
    if a.thread == row.id || a.sandbox.as_ref().is_some_and(|sandbox| !sandbox.on_machine()) {
        return Ok(Vec::new());
    }
    match ctx.get::<Thread>(a.thread.as_str())? {
        Some(thread) => home(ctx, &thread),
        None => Ok(vec![Machines::Unknown]),
    }
}
