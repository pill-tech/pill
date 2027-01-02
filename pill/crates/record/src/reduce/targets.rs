//! A node's Isolated VM, and where runs start (spec 18 rev 6,
//! `docs/microvm.md`).
//!
//! The member sets a node's VM on its row; the node says what its machine
//! can do and which VMs it has, through the hub. A target is set on the
//! workspace (where new runs start), a project or a thread, and is checked
//! against Places: it must exist, a node's must reach the work it is set
//! for (R4), and a node's Isolated VM must be one its machine runs and the
//! member has on. A target that stops being usable is never moved nor
//! cleared by itself: it is kept, and what would run there is refused with
//! the reason until the member chooses again (only a list of sandboxes
//! tried in order falls back, onto the rest of its own list).

use pill_proto::command::*;
use pill_proto::targets::{is_vm_target, Bound, ExecTarget, Places};
use pill_proto::vm::{ActiveVm, VmNetwork, VmReport};
use pill_proto::*;
use rusqlite::types::Value as Sql;
use serde_json::json;

use super::reach;
use crate::ctx::{self, conflict, invalid, no, not_allowed, Ctx, R};

fn skipped(reason: &str) -> R<Output> {
    Ok(Output::Skipped { reason: reason.into() })
}

/// Everything a target is read from, as the record holds it. The record
/// knows no connection: every node counts as connected.
struct Held {
    workspace: Workspace,
    nodes: Vec<Node>,
    places: Vec<Place>,
}

fn held(ctx: &Ctx) -> R<Held> {
    Ok(Held { workspace: ctx.need(WORKSPACE_KEY)?, nodes: ctx.list::<Node>("1", &[])?, places: ctx.list::<Place>("1", &[])? })
}

fn always(_: &NodeId) -> bool {
    true
}

impl Held {
    fn places(&self) -> Places<'_> {
        Places {
            providers: &self.workspace.sandbox_providers,
            nodes: &self.nodes,
            places: &self.places,
            local: self.workspace.local_node.as_ref(),
            hub_running: true,
            online: &always,
        }
    }
}

/// Said in place of a machine, by whoever is told why work cannot run where
/// it is set to, when that work may not be told of the machine ([`untold`]).
const NONE_REACHED: &str = "no machine this work reaches is set there";
/// The same of one revoked: whom its place was kept for went with the place,
/// so no work is told which machine it was.
const REVOKED: &str = "the machine set there is revoked";

/// What `work` is told in place of the machine `target` names, where it may
/// not be told of it: neither its name nor its id. None: it may be told (its
/// machine, or that machine's Isolated VM, reaches it), or no machine is
/// named. One that is not there is told to no work: nothing says whom it was
/// kept for. A provider's sandbox is no machine a target names, so no work is
/// told of one, as `remote::told_of` has it. For what is said on the hub's
/// behalf, which may itself be told of any (`remote::told_of`): a start it
/// refuses is told to the project's Hive and kept on the task; one a
/// routine's run refuses, on the run.
fn untold(ctx: &Ctx, target: &ExecTarget, work: &Reaching) -> R<Option<&'static str>> {
    let Some(node) = target.node() else { return Ok(None) };
    let Some(row) = ctx.get::<Node>(node.as_str())? else { return Ok(Some(NONE_REACHED)) };
    if row.revoked {
        return Ok(Some(REVOKED));
    }
    if row.sandbox.is_some() {
        return Ok(Some(NONE_REACHED));
    }
    let h = held(ctx)?;
    let reaches = |isolated: bool| pill_proto::targets::machine_reaches(&h.workspace.sandbox_providers, &h.places, node, Some(&row), isolated, work);
    Ok((!reaches(false) && !(target.isolated() && reaches(true))).then_some(NONE_REACHED))
}

/// Said in place of a sandbox provider, by whoever is told why work cannot
/// run where it is set to, when that work may not be told of the provider:
/// the same of one that is not there, so neither is told from the other.
const NO_PROVIDER_REACHED: &str = "no such sandbox provider reaches this work: add one, or set who may use it, in Places first";

/// Whether what is refused is kept where any thread of the work reads it: a
/// start of the hub's (told to the project's Hive, kept on the task), and a
/// routine's run (kept on the run).
fn kept_for_work(ctx: &Ctx) -> bool {
    matches!(ctx.actor, Actor::Hub | Actor::Routine { .. })
}

/// The first sandbox provider `target` names that is not there or does not
/// cover `reader`'s work (none: a reader told of no provider), in the order
/// it names them. The two are never told apart, so nor is what comes after.
fn provider_unseen<'t>(ctx: &Ctx, target: &'t ExecTarget, reader: Option<&Reaching>) -> R<Option<&'t SandboxProviderId>> {
    let named = match target {
        ExecTarget::Sandbox { provider } => std::slice::from_ref(provider),
        ExecTarget::SandboxChain { providers } => providers.as_slice(),
        _ => return Ok(None),
    };
    let ws: Workspace = ctx.need(WORKSPACE_KEY)?;
    let seen = |id: &SandboxProviderId| reader.is_some_and(|mine| ws.sandbox_providers.iter().any(|p| &p.id == id && pill_proto::targets::provider_covers(Some(mine), p)));
    Ok(named.iter().find(|id| !seen(id)))
}

/// Whether `reader`'s work (none: a reader told of no provider) is told of
/// every sandbox provider `target` names.
pub(super) fn providers_told(ctx: &Ctx, target: &ExecTarget, reader: Option<&Reaching>) -> R<bool> {
    Ok(provider_unseen(ctx, target, reader)?.is_none())
}

/// Whose work `thread` is told of sandbox providers by
/// (`plain::sandbox_provider_name`): its own; none for a contact's
/// conversation, or a thread that is gone.
fn told_providers_by(ctx: &Ctx, thread: &ThreadId) -> R<Option<Reaching>> {
    ctx.get::<Thread>(thread.as_str())?.filter(|row| !row.contact_conversation()).map(|row| reach::reaching(ctx, &row)).transpose()
}

/// What [`Places::check_classified`] says of a provider that is not there.
fn no_such_provider(target: &ExecTarget, id: &SandboxProviderId) -> String {
    match target {
        ExecTarget::SandboxChain { .. } => format!("no such sandbox provider `{id}`: add it in Places first"),
        _ => "no such sandbox provider: add it in Places first".to_owned(),
    }
}

/// What is said in place of the sandbox provider `target` names, where whoever
/// reads the refusal is not told of it (`plain::sandbox_provider_name`). To a
/// thread, its command applied as the member too, one that does not cover its
/// work reads as one that is not there, in the words
/// [`Places::check_classified`] has for that; of what the hub or a routine's
/// run starts ([`kept_for_work`]), read by every thread of the `work` whoever
/// set it off, one that does not cover that work. Asked before the target is
/// checked, so that one a thread is not told of is refused though it covers
/// the work it is named for. None: each may be told, or none is named.
fn provider_untold(ctx: &Ctx, target: &ExecTarget, work: Option<&Reaching>) -> R<Option<String>> {
    if kept_for_work(ctx) {
        // Checked for the whole workspace, which every provider serves.
        let Some(work) = work else { return Ok(None) };
        return Ok(provider_unseen(ctx, target, Some(work))?.map(|_| NO_PROVIDER_REACHED.to_owned()));
    }
    let Some(thread) = super::routine::answered_thread(ctx) else { return Ok(None) };
    let mine = told_providers_by(ctx, thread)?;
    Ok(provider_unseen(ctx, target, mine.as_ref())?.map(|id| no_such_provider(target, id)))
}

/// Why a target the member may name was refused (`why`), as whoever reads it
/// is told: the owner's assistant thread, whose answer named it as the member
/// ([`Ctx::read_by`]), by no machine nor provider that thread is not told of.
/// The target is weighed as the member's all the same.
fn as_read(ctx: &Ctx, target: &ExecTarget, why: String) -> R<String> {
    let Some(thread) = &ctx.read_by else { return Ok(why) };
    let mine = told_providers_by(ctx, thread)?;
    if let Some(id) = provider_unseen(ctx, target, mine.as_ref())? {
        return Ok(no_such_provider(target, id));
    }
    if target.node().is_none() {
        return Ok(why);
    }
    Ok(match mine {
        Some(mine) => untold(ctx, target, &mine)?.map_or(why, str::to_owned),
        None => NONE_REACHED.to_owned(),
    })
}

/// What is kept in place of why `thread`'s turn failed, where every thread of
/// its work reads it (a routine's run): the hub's own words name the machine
/// or the sandbox provider it would have run at, which the work may not be
/// told of (narrowed since, revoked, gone). Of each it runs at
/// ([`runs_at`]); any sandbox, where no provider reaches the work now, is
/// what it is not told of too. None: the work is told of each.
pub(crate) fn turn_untold(ctx: &Ctx, thread: &Thread) -> R<Option<&'static str>> {
    let work = reach::reaching(ctx, thread)?;
    for target in runs_at(ctx, thread)? {
        if let Some(why) = untold(ctx, &target, &work)? {
            return Ok(Some(why));
        }
        if target == ExecTarget::SandboxAuto || provider_unseen(ctx, &target, Some(&work))?.is_some() {
            return Ok(Some(NO_PROVIDER_REACHED));
        }
    }
    Ok(None)
}

/// Where a thread's turns run, as who is told why its last one ended is
/// weighed by: where they run now ([`current_runs_at`]), and where that one
/// ran, or may have been tried, as it ended (`TurnOver::tried`). Its words
/// stay those of where it was then, though the thread, its role, its project
/// or the workspace is set to run elsewhere since; and a provider removed
/// since is one nobody is told of. Each once.
pub(super) fn runs_at(ctx: &Ctx, thread: &Thread) -> R<Vec<ExecTarget>> {
    let mut at = current_runs_at(ctx, thread)?;
    also(&mut at, thread.last_turn.iter().flat_map(|last| last.tried.iter().cloned()));
    Ok(at)
}

/// Where the turn a thread runs is tried, for what is kept of it as it ends
/// (`TurnOver::tried`): where it may have been as it started
/// (`Thread::turn_tried`), and where the thread runs now
/// ([`current_runs_at`]). The sandbox a turn waits for is started where it was
/// set to run then: moved, or its provider removed, before the hub says where
/// it is, its row says nothing else of that one, though its words are of it.
/// Read before the row is written with no turn running, which takes the first
/// and the provider the turn was in off it. Each once.
pub(super) fn turn_tried_at(ctx: &Ctx, thread: &Thread) -> R<Vec<ExecTarget>> {
    let mut at = thread.turn_tried.clone();
    also(&mut at, current_runs_at(ctx, thread)?);
    Ok(at)
}

/// [`runs_at`] of the thread with this id, and where the turn it runs may have
/// been tried (`Thread::turn_tried`, nowhere with none running); nowhere for one
/// that is gone. What is kept beside words of it that outlive where it runs now
/// (`Fenced::tried`): said while that turn goes on, they may be of it, though its
/// thread is set to run elsewhere since.
pub(crate) fn thread_runs_at(ctx: &Ctx, thread: &ThreadId) -> R<Vec<ExecTarget>> {
    let Some(thread) = ctx.get::<Thread>(thread.as_str())? else { return Ok(Vec::new()) };
    let mut at = runs_at(ctx, &thread)?;
    also(&mut at, thread.turn_tried);
    Ok(at)
}

/// The provider whose sandbox the machine `node` is, as where a turn is tried
/// says it; none for a machine that is no provider's.
fn sandbox_of(ctx: &Ctx, node: &NodeId) -> R<Option<ExecTarget>> {
    Ok(ctx.get::<Node>(node.as_str())?.and_then(|row| row.sandbox).map(|provider| ExecTarget::Sandbox { provider }))
}

/// The Isolated VM on `host`, as where a turn is tried says it: by that machine,
/// a provider's sandbox by its provider, and where it is not known which, as one
/// told to no work ([`ExecTarget::vm_not_known`]).
pub(super) fn in_vm_of(ctx: &Ctx, host: &PlacedVmHost) -> R<ExecTarget> {
    Ok(match host {
        PlacedVmHost::On(host) => sandbox_of(ctx, host)?.unwrap_or_else(|| ExecTarget::Vm { node: host.clone() }),
        PlacedVmHost::Unknown => ExecTarget::vm_not_known(),
    })
}

/// Adds each of `more` that `at` does not hold yet.
pub(super) fn also(at: &mut Vec<ExecTarget>, more: impl IntoIterator<Item = ExecTarget>) {
    for target in more {
        if !at.contains(&target) {
            at.push(target);
        }
    }
}

/// Where a thread's turns run now, which is what a turn keeps as it starts
/// (`Thread::turn_tried`) and as it ends ([`turn_tried_at`]), never with what
/// an earlier one kept ([`runs_at`]), nor with what the one running now did,
/// which says nothing of why the last one ended: where it is set to run,
/// whoever set it (itself, its role, its project, the workspace; a contact's
/// pin); the machine it lives on, a provider's sandbox by its provider, which is all of it that is not its own to be told of;
/// the machine whose Isolated VM it is in, where that is another than the one
/// it lives on (`Thread::turn_vm_host`), and where it is not known which, one
/// told to no work ([`ExecTarget::vm_not_known`]); and
/// the provider it runs in a cloud sandbox of, or lives in one of, which a
/// list of them does not say. Set to run in any sandbox (`sandbox:auto`), by
/// every one its work may use now ([`any_sandbox`]) beside that provider,
/// which is kept as a turn ends: a later turn that never started may have
/// been tried at another. Each once.
pub(crate) fn current_runs_at(ctx: &Ctx, thread: &Thread) -> R<Vec<ExecTarget>> {
    let mut at = match placed_target(ctx, thread)? {
        Some(target) => any_sandbox(ctx, target, || reach::reaching(ctx, thread))?,
        None => Vec::new(),
    };
    let lives_on = match &thread.node {
        Some(node) => Some(sandbox_of(ctx, node)?.unwrap_or_else(|| ExecTarget::Node { node: node.clone() })),
        None => None,
    };
    let in_vm = thread.turn_vm_host.as_ref().map(|host| in_vm_of(ctx, host)).transpose()?;
    also(&mut at, lives_on.into_iter().chain(in_vm).chain(thread.sandbox_providers().map(|provider| ExecTarget::Sandbox { provider: provider.clone() })));
    Ok(at)
}

/// `target`, or for any sandbox each provider the work `reaching` says may
/// use ([`pill_proto::targets::weighed_as`]).
fn any_sandbox(ctx: &Ctx, target: ExecTarget, reaching: impl FnOnce() -> R<Reaching>) -> R<Vec<ExecTarget>> {
    if target != ExecTarget::SandboxAuto {
        return Ok(vec![target]);
    }
    let ws: Workspace = ctx.need(WORKSPACE_KEY)?;
    Ok(pill_proto::targets::weighed_as(target, &ws.sandbox_providers, &reaching()?))
}

/// Where the turns of `routine` run, as the hub's reads have it
/// (`pill_hub::reads`, `Machines::read`): where the thread its last turn was
/// in runs, else what the next would run at: its own target, else its role's
/// (the one it names, or its project's Hive's), else its project's, else
/// where new runs start; any sandbox by every provider its work may use
/// ([`any_sandbox`]).
pub(super) fn routine_runs_at(ctx: &Ctx, routine: &Routine) -> R<Vec<ExecTarget>> {
    if let Some(named) = routine.does.named_thread().or_else(|| routine.last_thread.clone()) {
        if let Some(thread) = ctx.get::<Thread>(named.as_str())? {
            return runs_at(ctx, &thread);
        }
    }
    let project = match &routine.scope {
        Scope::Project { project } => Some(project),
        Scope::Workspace => None,
    };
    let role = match (&routine.does, project) {
        (RoutineDoes::Turn { role: Some(role), .. }, _) => Some(role.clone()),
        (_, Some(project)) => crate::may::project_role(ctx, project, ProjectRole::Hive)?.map(|hive| hive.id),
        (_, None) => None,
    };
    match effective_with(ctx, project, role.as_ref(), routine.settings.target.as_ref(), None)? {
        Some(target) => any_sandbox(ctx, target, || reach::of_work(ctx, project)),
        None => Ok(Vec::new()),
    }
}

/// Why `target` cannot be named for the work, if it cannot
/// ([`Places::check_for_member`]): which sandbox provider leaves the work out
/// is told to the member himself. Anyone else named it only once told of it
/// ([`provider_untold`], [`as_read`]), and is told the same. Of any sandbox
/// (`sandbox:auto`), which names none, only the member is told whether the
/// workspace has a provider at all; a caller that is none of these, nothing
/// of one out of reach ([`Places::check`]).
fn refusal(ctx: &Ctx, target: &ExecTarget, reaching: Option<&Reaching>) -> R<Option<String>> {
    let himself = matches!(ctx.actor, Actor::Member { .. }) && super::routine::reading_thread(ctx).is_none();
    let whole = himself || !(matches!(ctx.actor, Actor::Outside { .. } | Actor::Page { .. }) || *target == ExecTarget::SandboxAuto);
    let held = held(ctx)?;
    let places = held.places();
    Ok(if whole { places.check_for_member(target, reaching) } else { places.check(target, reaching) }.err())
}

/// Checks a target for work (`reaching`), or for the whole workspace.
/// A machine the calling thread's work does not reach reads as one that is
/// not there, before anything else is said of it, and so does a sandbox
/// provider ([`provider_untold`]); of what the hub or a routine's run
/// starts, the work's own reach decides what is said ([`untold`]).
fn check(ctx: &Ctx, target: &ExecTarget, reaching: Option<&Reaching>) -> R<()> {
    if let Some(node) = target.node() {
        if !super::remote::told_of(ctx, target)? {
            return no(Rejected::NotFound { row: RowRef::new(RowKind::Node, node.as_str()) });
        }
    }
    if let (true, Some(work)) = (kept_for_work(ctx), reaching) {
        if let Some(why) = untold(ctx, target, work)? {
            return invalid(why);
        }
    }
    if let Some(why) = provider_untold(ctx, target, reaching)? {
        return invalid(why);
    }
    match refusal(ctx, target, reaching)? {
        None => Ok(()),
        Some(why) => invalid(as_read(ctx, target, why)?),
    }
}

/// A sandbox provider was removed. A list of sandboxes to try in order
/// that named it, wherever one is set (where new runs start, a project's
/// runs or discussions, a role's threads, a thread, an open task), keeps
/// the rest: the fallbacks its member set, one provider alone when one is
/// left. Nothing else moves: a target that named it alone, or a list it
/// would leave empty, is kept as it is (see "Targets gone" below), so its
/// runs fail loudly with the reason until the member chooses again.
pub(crate) fn sandbox_provider_gone(ctx: &mut Ctx, provider: &SandboxProviderId, why: &str) -> R<()> {
    let mut ws: Workspace = ctx.need(WORKSPACE_KEY)?;
    if let Some(next) = ws.default_target.as_ref().and_then(|t| t.chain_without(provider)) {
        let was = ws.default_target.replace(next.clone());
        ctx.put(&mut ws)?;
        ctx.emit(EventKind::WorkspaceTargetSet, ctx::row_ref(&ws), json!({ "target": next, "was": was, "why": why }));
    }
    for mut project in ctx.list::<Project>("1", &[])? {
        let target = project.target.as_ref().and_then(|t| t.chain_without(provider));
        let discussion = project.discussion_target.as_ref().and_then(|t| t.chain_without(provider));
        if target.is_none() && discussion.is_none() {
            continue;
        }
        if let Some(next) = target.clone() {
            project.target = Some(next);
        }
        if let Some(next) = discussion.clone() {
            project.discussion_target = Some(next);
        }
        ctx.put(&mut project)?;
        if let Some(next) = target {
            ctx.emit(EventKind::ProjectTargetSet, ctx::row_ref(&project), json!({ "target": next, "why": why }));
        }
        if let Some(next) = discussion {
            ctx.emit(EventKind::ProjectDiscussionTargetSet, ctx::row_ref(&project), json!({ "target": next, "why": why }));
        }
    }
    for mut role in ctx.list::<Role>("1", &[])? {
        let Some(next) = role.target.as_ref().and_then(|t| t.chain_without(provider)) else { continue };
        let was = role.target.replace(next.clone());
        ctx.put(&mut role)?;
        ctx.emit(EventKind::RoleUpdated, ctx::row_ref(&role), json!({ "target": next, "was_target": was, "why": why }));
    }
    for mut thread in ctx.list::<Thread>("1", &[])? {
        let Some(next) = thread.target.as_ref().and_then(|t| t.chain_without(provider)) else { continue };
        thread.target = Some(next.clone());
        ctx.put(&mut thread)?;
        ctx.emit(EventKind::ThreadTargetSet, ctx::row_ref(&thread), json!({ "target": next, "why": why }));
    }
    for mut item in open_items(ctx)? {
        let Some(next) = item.target.as_ref().and_then(|t| t.chain_without(provider)) else { continue };
        let was = item.target.replace(next.clone());
        ctx.put_item(&mut item)?;
        ctx.emit(EventKind::ItemTargetSet, ctx::row_ref(&item), json!({ "target": next, "was": was, "why": why }));
    }
    Ok(())
}

// Targets gone (owner directive ask_01MADF84P7EJ1W4EV8CRV08C9A: "Don't
// fallback. Fail loudly."). A target that can no longer take a run (its
// node revoked, its Isolated VM turned off, its sandbox provider removed)
// is never moved nor cleared, wherever it is set: where new runs start, a
// project's runs or discussions, a role's threads, a thread, an open task.
// Each is kept as the member chose it, so what would run there is refused
// with the reason and where the target is set (`Places::check_classified`,
// the hub's `targets::place_classified`, [`discussion_target`], a task's
// start) until the member, or Hive, chooses again. Only a list of sandboxes
// the member set to try in order falls back, onto the rest of its own list
// ([`sandbox_provider_gone`]).

/// The items not yet done, whose one-off target may still be read.
fn open_items(ctx: &Ctx) -> R<Vec<Item>> {
    Ok(ctx.list::<Item>("1", &[])?.into_iter().filter(|item| item.state.owed() && item.target.is_some()).collect())
}

// ------------------------------------------------------- a node's VM

fn machine(ctx: &Ctx, node: &NodeId) -> R<Node> {
    let row: Node = ctx.need(node.as_str())?;
    if row.revoked {
        return invalid(format!("{} is revoked", row.name));
    }
    if row.sandbox.is_some() {
        return invalid(format!("{} is a provider's sandbox: it has no Isolated VM of its own", row.name));
    }
    Ok(row)
}

pub(crate) fn node_vm_configure(ctx: &mut Ctx, a: &NodeVmConfigure) -> R<Output> {
    ctx.member("node.vm_configure")?;
    let mut row = machine(ctx, &a.node)?;
    let mut want = a.applied_to(row.vm);
    // Caps left at their defaults (not set now, nor changed before) are
    // brought down to what a small machine can give, so turning the VM on
    // or changing one cap is not refused for defaults no one chose.
    if let Some(host) = row.capacity.as_ref() {
        let keep_max_vms = a.max_vms.is_some() || row.vm.max_vms != pill_proto::vm::VM_MAX_VMS;
        let keep_memory = a.memory_mb.is_some() || row.vm.memory_mb != pill_proto::vm::VM_MEMORY_MB;
        let keep_cpus = a.cpus.is_some() || row.vm.cpus != pill_proto::vm::VM_CPUS;
        want = want.fitted_to(host, keep_max_vms, keep_memory, keep_cpus);
    }
    if let Err(why) = want.check() {
        return invalid(why);
    }
    // Held to its machine: never more than it can give with room left for
    // itself. Checked when a cap is set or it is turned on, so a change of
    // its idle time alone is never refused for caps set before.
    let caps_set = a.memory_mb.is_some() || a.max_vms.is_some() || a.cpus.is_some() || (a.enabled == Some(true) && !row.vm.enabled);
    if want.enabled && caps_set {
        if let Err(why) = want.fits(row.capacity.as_ref()) {
            return invalid(format!("{}'s Isolated VM cannot be set so: {why}", row.name));
        }
    }
    if a.enabled == Some(true) && !row.vm.enabled {
        if let Some(report) = row.microvm.as_ref().filter(|r| !r.available) {
            let why = report.reason.clone().unwrap_or_else(|| "its machine cannot run one".into());
            return invalid(format!("{}'s Isolated VM is unavailable: {why}", row.name));
        }
    }
    if want == row.vm {
        return skipped("it is set that way already");
    }
    let turned_off = row.vm.enabled && !want.enabled;
    row.vm = want;
    ctx.put(&mut row)?;
    // Turned off, every VM it has stops: the node is told by its settings.
    let stopping: Vec<String> = if turned_off { row.microvm.iter().flat_map(|r| r.active.iter().map(|vm| vm.id.clone())).collect() } else { Vec::new() };
    ctx.emit(
        EventKind::NodeVmSet,
        ctx::row_ref(&row),
        json!({ "enabled": want.enabled, "idle_sleep_ms": want.idle_sleep_ms, "memory_mb": want.memory_mb, "max_vms": want.max_vms, "cpus": want.cpus, "network": want.network, "stopping": stopping }),
    );
    // Turned off, every target that names it is kept as it is: what runs
    // there waits with the reason until it is turned on again or the
    // member chooses another (never moved elsewhere by itself).
    Ok(Output::Done)
}

pub(crate) fn node_vm_stop(ctx: &mut Ctx, a: &NodeVmStop) -> R<Output> {
    ctx.member("node.vm_stop")?;
    let row = machine(ctx, &a.node)?;
    let vm = a.vm.trim();
    let Some(found) = row.microvm.iter().flat_map(|r| r.active.iter()).find(|v| v.id == vm) else {
        return invalid(format!("{} has no VM by that id: it may have stopped already", row.name));
    };
    ctx.emit(EventKind::NodeVmStopAsked, ctx::row_ref(&row), json!({ "vm": found.id, "thread": found.thread, "label": found.label }));
    Ok(Output::Done)
}

/// The most VMs one report may list.
const VMS_MOST: usize = 500;

fn short(text: &str, most: usize) -> String {
    text.trim().chars().filter(|c| !c.is_control()).take(most).collect()
}

/// What the node said, kept to what a row may hold.
fn kept(report: &VmReport) -> VmReport {
    let active = report
        .active
        .iter()
        .take(VMS_MOST)
        .map(|vm| ActiveVm { id: short(&vm.id, 80), label: short(&vm.label, 120), ..vm.clone() })
        .filter(|vm| !vm.id.is_empty())
        .collect();
    VmReport {
        available: report.available,
        reason: report.reason.as_deref().map(|r| short(r, 200)).filter(|r| !r.is_empty()).or_else(|| (!report.available).then(|| "its machine cannot run one".into())),
        driver: report.driver,
        settings: report.settings,
        active,
    }
}

pub(crate) fn node_vm_reported(ctx: &mut Ctx, a: &NodeVmReported) -> R<Output> {
    let mut row: Node = ctx.need(a.node.as_str())?;
    if row.revoked {
        return skipped("it is revoked");
    }
    let report = kept(&a.report);
    if row.microvm.as_ref() == Some(&report) {
        return skipped("it said that already");
    }
    let awake = report.awake().count();
    let (available, total) = (report.available, report.active.len());
    row.microvm = Some(report);
    ctx.put(&mut row)?;
    ctx.emit(EventKind::NodeVmReported, ctx::row_ref(&row), json!({ "available": available, "vms": total, "awake": awake }));
    Ok(Output::Done)
}

// ------------------------------------------------------- targets

pub(crate) fn workspace_set_target(ctx: &mut Ctx, a: &SetTarget) -> R<Output> {
    ctx.member("workspace.set_target")?;
    if let Some(target) = &a.target {
        check(ctx, target, None)?;
    }
    let mut ws: Workspace = ctx.need(WORKSPACE_KEY)?;
    if ws.default_target == a.target {
        return skipped("new runs start there already");
    }
    // Any thread may run where the workspace says.
    let held = super::direct::held_where(ctx, "state != 'archived'", &[])?;
    ws.default_target = a.target.clone();
    ctx.put(&mut ws)?;
    super::direct::retargeted(ctx, held)?;
    ctx.emit(EventKind::WorkspaceTargetSet, ctx::row_ref(&ws), json!({ "target": a.target }));
    Ok(Output::Done)
}

pub(crate) fn project_set_target(ctx: &mut Ctx, a: &ProjectSetTarget) -> R<Output> {
    ctx.member("project.set_target")?;
    let mut project: Project = ctx.need(a.project.as_str())?;
    if let Some(target) = &a.target {
        let work = reach::of_work(ctx, Some(&project.id))?;
        check(ctx, target, Some(&work))?;
    }
    if project.target == a.target {
        return skipped("its threads run there already");
    }
    let held = super::direct::held_where(ctx, "project = ? AND state != 'archived'", &[Sql::Text(project.id.to_string())])?;
    project.target = a.target.clone();
    ctx.put(&mut project)?;
    super::direct::retargeted(ctx, held)?;
    ctx.emit(EventKind::ProjectTargetSet, ctx::row_ref(&project), json!({ "target": a.target }));
    Ok(Output::Done)
}

/// Where a project's new discussions with Hive run, unless their starter
/// names another target: checked as a project's own target is.
pub(crate) fn project_set_discussion_target(ctx: &mut Ctx, a: &ProjectSetDiscussionTarget) -> R<Output> {
    ctx.member("project.set_discussion_target")?;
    let mut project: Project = ctx.need(a.project.as_str())?;
    if let Some(target) = &a.target {
        let work = reach::of_work(ctx, Some(&project.id))?;
        check(ctx, target, Some(&work))?;
    }
    if project.discussion_target == a.target {
        return skipped("its new discussions run there already");
    }
    project.discussion_target = a.target.clone();
    ctx.put(&mut project)?;
    ctx.emit(EventKind::ProjectDiscussionTargetSet, ctx::row_ref(&project), json!({ "target": a.target }));
    Ok(Output::Done)
}

/// A target named for a role's threads: one that exists and, for a
/// project's role, reaches that project's work (R4), as the project's own
/// target is checked. A workspace role's is checked for the workspace.
pub(crate) fn check_role_target(ctx: &Ctx, scope: &Scope, target: &ExecTarget) -> R<()> {
    match scope {
        Scope::Project { project } => {
            let work = reach::of_work(ctx, Some(project))?;
            check(ctx, target, Some(&work))
        }
        Scope::Workspace => check(ctx, target, None),
    }
}

/// The target a role names for its threads, if it names one.
fn role_target(ctx: &Ctx, role: Option<&RoleId>) -> R<Option<ExecTarget>> {
    match role {
        Some(role) => Ok(ctx.get::<Role>(role.as_str())?.and_then(|r| r.target)),
        None => Ok(None),
    }
}

/// The target a new discussion with Hive in `project` takes from it, when
/// its starter names none: the project's discussion target. One that can no
/// longer take this thread (its node revoked, its Isolated VM off, its
/// provider removed, or it no longer reaches the work) refuses the
/// discussion with the reason and where it is set: it never starts where
/// the project's tasks run instead (fail loudly, never a silent fallback).
/// A starter that runs isolated is never given one that is not isolating:
/// it runs where [`for_started`] puts it instead. None: where the project's
/// tasks run.
pub(crate) fn discussion_target(ctx: &Ctx, project: &Project, thread: &Thread, starter: Option<&Thread>) -> R<Option<ExecTarget>> {
    let Some(target) = &project.discussion_target else {
        return Ok(None);
    };
    // A starter kept isolated never takes it: whether it can run now is not
    // this discussion's to say.
    if let Some(starter) = starter {
        if super::assistant::is_contact_thread(starter) {
            if !isolating(target) && caller_isolated(ctx, starter)? {
                return Ok(None);
            }
        } else if !is_vm_target(target) && caller_in_vm(ctx, starter)? {
            return Ok(None);
        }
    }
    if let Some(why) = refusal_for_thread(ctx, target, thread)? {
        return invalid(format!(
            "{}'s new discussions are set to run where they cannot now: {why}. Choose another place for its discussions, or clear it so they run where its tasks do",
            project.name
        ));
    }
    Ok(Some(target.clone()))
}

/// Whether `thread` is `by` or a thread under it.
fn under(ctx: &Ctx, thread: &Thread, by: &ThreadId) -> R<bool> {
    let mut at = thread.clone();
    for _ in 0..=ROOT_DEPTH {
        if &at.id == by {
            return Ok(true);
        }
        let Some(parent) = at.parent.as_ref().map(|p| p.thread.clone()) else {
            return Ok(false);
        };
        match ctx.get::<Thread>(parent.as_str())? {
            Some(row) => at = row,
            None => return Ok(false),
        }
    }
    Ok(false)
}

/// Whether `by` is the writing Hive of `thread`'s project, whichever of
/// its Hive threads it is (one rotated since, or one that started none of
/// them): it moves any of its project's threads it sees, off a provider
/// that is paused, say. Never a thread of another project, nor one in
/// none, nor a Hive whose role only reads (`ask::reads_only`: held as a
/// worker, never let move another thread, as `run::writing_hive` has it).
fn project_hive_for(ctx: &Ctx, by: &ThreadId, thread: &Thread) -> R<bool> {
    if thread.project.is_none() {
        return Ok(false);
    }
    match ctx.get::<Thread>(by.as_str())? {
        Some(caller) if caller.project == thread.project => Ok(super::job::is_hive(ctx, &caller)? && !super::ask::reads_only(ctx, by)?),
        _ => Ok(false),
    }
}

/// A target named for a thread: one that exists and reaches it.
pub(crate) fn check_for_thread(ctx: &Ctx, target: &ExecTarget, thread: &Thread) -> R<()> {
    let reaching = reach::reaching(ctx, thread)?;
    check(ctx, target, Some(&reaching))
}

/// Why `target` cannot be named for `thread` ([`check_for_thread`]), if it
/// cannot: for a refusal that says where the target is set. Names no
/// machine the calling thread's work does not reach, nor, for a start of
/// the hub's or a routine's run's, one `thread`'s own does not; and no
/// sandbox provider whoever reads it is not told of ([`provider_untold`]),
/// which is refused before it is weighed, as such a machine is.
pub(crate) fn refusal_for_thread(ctx: &Ctx, target: &ExecTarget, thread: &Thread) -> R<Option<String>> {
    if !super::remote::told_of(ctx, target)? {
        return Ok(Some(NONE_REACHED.to_owned()));
    }
    let reaching = reach::reaching(ctx, thread)?;
    if kept_for_work(ctx) {
        if let Some(why) = untold(ctx, target, &reaching)? {
            return Ok(Some(why.to_owned()));
        }
    }
    if let Some(why) = provider_untold(ctx, target, Some(&reaching))? {
        return Ok(Some(why));
    }
    refusal(ctx, target, Some(&reaching))?.map(|why| as_read(ctx, target, why)).transpose()
}

/// Where a thread lives, when what it inherits may leave it there
/// (`targets::effective_for_bound`): the machine it lives on, and the
/// provider whose sandbox that machine is (if one); else the provider of
/// the cloud sandbox of its own it lives in. Never a contact's
/// conversation, which runs only where its contact is set to run.
enum Lives {
    Node(NodeId, Option<SandboxProviderId>),
    Sandbox(SandboxProviderId),
}

impl Lives {
    fn bound(&self) -> Bound<'_> {
        match self {
            Lives::Node(node, sandbox) => Bound::Node { node, sandbox: sandbox.as_ref() },
            Lives::Sandbox(provider) => Bound::Sandbox { provider },
        }
    }
}

fn bound_of(ctx: &Ctx, thread: &Thread) -> R<Option<Lives>> {
    if thread.assistant.as_ref().is_some_and(|tag| tag.contact_tier != Tier::Owner) {
        return Ok(None);
    }
    if let Some(node) = &thread.node {
        return Ok(Some(Lives::Node(node.clone(), ctx.get::<Node>(node.as_str())?.and_then(|n| n.sandbox))));
    }
    Ok(thread.sandbox_provider.clone().map(Lives::Sandbox))
}

/// Where a thread in `role` runs with `own` as its target: it, else its
/// role's, else its project's, else where new runs start. For a thread
/// that lives on a machine already (`on`), with no target of its own, an
/// inherited cloud sandbox it cannot run in leaves it on that machine, as
/// the hub places it (`targets::effective_for_bound`).
fn effective_with(ctx: &Ctx, project: Option<&ProjectId>, role: Option<&RoleId>, own: Option<&ExecTarget>, on: Option<&Thread>) -> R<Option<ExecTarget>> {
    let project = match project {
        Some(p) => ctx.get::<Project>(p.as_str())?,
        None => None,
    };
    let role = role_target(ctx, role)?;
    let ws: Workspace = ctx.need(WORKSPACE_KEY)?;
    let bound = match on {
        Some(thread) => bound_of(ctx, thread)?,
        None => None,
    };
    Ok(pill_proto::targets::effective_for_bound(
        own,
        role.as_ref(),
        project.as_ref().and_then(|p| p.target.as_ref()),
        ws.default_target.as_ref(),
        bound.as_ref().map(Lives::bound),
    ))
}

/// Where a thread runs now: its own target, else its role's, else its
/// project's, else where new runs start; one that lives on a machine stays
/// there rather than inherit a sandbox it cannot run in.
pub(crate) fn effective_target(ctx: &Ctx, thread: &Thread) -> R<Option<ExecTarget>> {
    effective_with(ctx, thread.project.as_ref(), thread.role.as_ref(), thread.target.as_ref(), Some(thread))
}

/// Where a thread would run once moved to `project` (none: out of any),
/// with the role it would have there: a project's Hive becomes the Hive of
/// the project it comes to (none outside one); any other role it keeps.
pub(crate) fn effective_moved(ctx: &Ctx, thread: &Thread, project: Option<&ProjectId>) -> R<Option<ExecTarget>> {
    // A contact's conversation runs where its contact is set to wherever it
    // is moved.
    if let Some(pin) = pill_proto::targets::contact_pin(thread.assistant.as_ref(), thread.runs_at.as_ref()) {
        return Ok(pin);
    }
    let role = match &thread.role {
        Some(role) => match ctx.get::<Role>(role.as_str())? {
            Some(row) if row.project_role == Some(ProjectRole::Hive) => match project {
                Some(project) => crate::may::project_role(ctx, project, ProjectRole::Hive)?.map(|hive| hive.id),
                None => None,
            },
            _ => Some(role.clone()),
        },
        None => match project {
            Some(project) => crate::may::project_role(ctx, project, ProjectRole::Hive)?.map(|hive| hive.id),
            None => None,
        },
    };
    effective_with(ctx, project, role.as_ref(), thread.target.as_ref(), Some(thread))
}

/// A target that keeps a run off the machine itself: a node's Isolated VM
/// or a provider's sandbox.
pub(crate) fn isolating(target: &ExecTarget) -> bool {
    matches!(target.kind(), pill_proto::targets::TargetKind::Vm | pill_proto::targets::TargetKind::Sandbox)
}

/// Whether a thread's own target `was` stays when a forced reach narrows
/// it out (`reach::thread_targets_left_out`): kept, failing closed, when
/// clearing it would let the thread run where it was kept from. That is
/// anywhere it is kept off the bare machine less strictly
/// (`containment::target_kept`): out of an Isolated VM or an Agent-Managed
/// server onto anything but either, out of a sandbox onto a bare machine or
/// nowhere; or back onto what was narrowed (`still_on`: a provider it lives in the sandbox
/// of, or where new runs start naming it). Read as the hub places it with
/// no target of its own (`effective_for_bound`).
pub(crate) fn own_target_kept(ctx: &Ctx, thread: &Thread, was: &ExecTarget, still_on: impl Fn(&ExecTarget) -> bool) -> R<bool> {
    let fallback = effective_with(ctx, thread.project.as_ref(), thread.role.as_ref(), None, Some(thread))?;
    let then = match &fallback {
        Some(target) => super::containment::target_kept(ctx, target)?,
        None => None,
    };
    Ok(then < super::containment::target_kept(ctx, was)? || fallback.as_ref().is_some_and(still_on))
}

/// Where a thread runs isolated now, if it does: the Isolated VM it is in
/// ([`vm_of`]), else where it is set to run, else the cloud sandbox its turn
/// is in though it was set to run on a machine since ([`turn_sandbox_target`]).
pub(crate) fn isolated_target(ctx: &Ctx, thread: &Thread) -> R<Option<ExecTarget>> {
    Ok(isolated_next(ctx, thread)?.or_else(|| turn_sandbox_target(thread)))
}

/// Where the later turns of a helper `thread`'s harness starts run isolated,
/// if they do: as [`isolated_target`], but for a turn in a cloud sandbox whose
/// thread was set to run on a machine since. What it starts runs beside it
/// now, held as it is (`containment::kept_with_helped`), and goes to that
/// machine with it: never pinned to a sandbox its thread is leaving.
pub(crate) fn isolated_next(ctx: &Ctx, thread: &Thread) -> R<Option<ExecTarget>> {
    match vm_of(ctx, thread)? {
        Some(vm) => Ok(Some(vm)),
        None => Ok(placed_target(ctx, thread)?.filter(isolating)),
    }
}

/// The cloud sandbox a thread's turn is in, as the hub said it placed it
/// (`Thread::turn_in_sandbox`, `containment::runs_off_machines`), whatever the
/// thread was set to run on since, as a target: the provider kept with that
/// turn, else the one the thread lives in, else, none being known, any the
/// workspace has. None for a turn that is in none.
pub(crate) fn turn_sandbox_target(thread: &Thread) -> Option<ExecTarget> {
    if !thread.turn_in_sandbox && !super::containment::runs_off_machines(thread) {
        return None;
    }
    let provider = thread.turn_sandbox_provider.as_ref().or(thread.sandbox_provider.as_ref());
    Some(provider.map_or(ExecTarget::SandboxAuto, |provider| ExecTarget::Sandbox { provider: provider.clone() }))
}

/// The Isolated VM a thread is in, as the target that names it: the one the
/// turn running now was placed in (`Thread::turn_in_vm`), on the machine it
/// runs on, whatever the thread was set to run on since; else the one it is
/// set to run in. In step with [`in_isolated_vm`]: a turn in a VM whose
/// machine is not known is refused, never read as outside one.
fn vm_of(ctx: &Ctx, thread: &Thread) -> R<Option<ExecTarget>> {
    let set = placed_target(ctx, thread)?.filter(is_vm_target);
    match &thread.node {
        _ if !thread.turn_in_vm => Ok(set),
        Some(node) => Ok(Some(ExecTarget::Vm { node: node.clone() })),
        None if set.is_some() => Ok(set),
        None => not_allowed(VM_CONFINED),
    }
}

/// What a thread inside an Isolated VM is told when it asks to run, or
/// start a thread or a task, anywhere else.
pub(crate) use pill_proto::targets::VM_CONFINED;

/// Whether a thread runs in a node's Isolated VM now: the turn running now
/// was placed in one (`Thread::turn_in_vm`, to that turn's end, whatever its
/// target became since), or it is set to (its own target, else its role's,
/// its project's or the workspace's, `vm:<node>`): it never moves out of it,
/// nor starts a thread or a task that runs anywhere else. The latter read as
/// the hub places it ([`placed_in_vm`]): a contact's conversation by its
/// contact's pin alone.
pub(crate) fn in_isolated_vm(ctx: &Ctx, thread: &Thread) -> R<bool> {
    Ok(thread.turn_in_vm || placed_in_vm(ctx, thread)?)
}

/// Whether a project's threads in `role` run in a node's Isolated VM (the
/// role's target, else the project's or the workspace's, `vm:<node>`),
/// whatever one thread's own target says.
pub(crate) fn role_in_isolated_vm(ctx: &Ctx, project: &ProjectId, role: &RoleId) -> R<bool> {
    Ok(effective_with(ctx, Some(project), Some(role), None, None)?.is_some_and(|t| is_vm_target(&t)))
}

/// Where the hub places a thread's turn by target, as its
/// `hub::targets::placing` reads it: a contact's conversation by its
/// contact's pin alone ([`pill_proto::targets::contact_pin`]; a place pin,
/// or none, names no target), any other thread by its effective target.
/// None: no target places it, so the places do.
pub(crate) fn placed_target(ctx: &Ctx, thread: &Thread) -> R<Option<ExecTarget>> {
    match pill_proto::targets::contact_pin(thread.assistant.as_ref(), thread.runs_at.as_ref()) {
        Some(pin) => Ok(pin),
        None => effective_target(ctx, thread),
    }
}

/// Whether the hub places a thread's turn in a node's Isolated VM
/// ([`placed_target`] is `vm:<node>`): a contact's conversation only when
/// its contact is pinned to one, whatever the workspace's default target.
pub(crate) fn placed_in_vm(ctx: &Ctx, thread: &Thread) -> R<bool> {
    Ok(placed_target(ctx, thread)?.is_some_and(|t| is_vm_target(&t)))
}

/// Whether `by` is held to an Isolated VM in where it puts work, as the
/// thread calling: in one now ([`in_isolated_vm`]), or left in one by its last
/// turn (`containment::left_in_vm`), whatever it was set to run on since. What
/// may be left of that turn still calls the hub as it, and would get out of
/// the VM by a thread or a task it starts outside one. So too a helper whose
/// parent's harness runs it in that parent's VM, whatever machine its own row
/// names (`containment::helps_in_vm`).
///
/// Of the caller alone, never of a thread it moves: one left in a VM is moved
/// out by the member, or by a thread outside, so that its next turn is placed
/// there and lets go of it.
pub(crate) fn caller_in_vm(ctx: &Ctx, by: &Thread) -> R<bool> {
    Ok(super::containment::left_in_vm(by) || in_isolated_vm(ctx, by)? || helps_in_vm(ctx, by)?)
}

/// Whether a thread `row` helps holds it in an Isolated VM, or may
/// (`containment::helps_in_vm`), whatever its own row says.
pub(crate) fn helps_in_vm(ctx: &Ctx, row: &Thread) -> R<bool> {
    Ok(super::containment::helps_in_vm_by(ctx, row)? != super::containment::HelpsInVm::No)
}

/// The Isolated VM [`caller_in_vm`] says of, as the target that names it: the
/// one its turn, or its last, is in, on its own machine or the one its row says
/// it is (`Thread::placed_vm_host`); else that of the thread it helps; else the
/// one it is set to run in. In step with it: in one on no machine known, it is
/// refused, never read as outside one. One in a VM, left in one or helping in
/// one is in that one, whatever it is set to run in since, as
/// `integrations::runtime_of` has it.
pub(crate) fn caller_vm_of(ctx: &Ctx, by: &Thread) -> R<Option<ExecTarget>> {
    use super::containment::HelpsInVm;
    let set = super::integrations::vm_host(ctx, by)?;
    let on = if by.turn_in_vm || super::containment::left_in_vm(by) {
        by.placed_vm_host(set)
    } else {
        match super::containment::helps_in_vm_by(ctx, by)? {
            HelpsInVm::No if set.is_none() => return Ok(None),
            HelpsInVm::No => set,
            HelpsInVm::On(node) => Some(node),
            HelpsInVm::Unknown => None,
        }
    };
    match on {
        Some(node) => Ok(Some(ExecTarget::Vm { node })),
        None => not_allowed(VM_CONFINED),
    }
}

/// Whether `by`, starting a thread, is kept isolated: where it runs
/// ([`isolated_target`]), or held to an Isolated VM ([`caller_in_vm`]).
pub(crate) fn caller_isolated(ctx: &Ctx, by: &Thread) -> R<bool> {
    Ok(caller_in_vm(ctx, by)? || isolated_target(ctx, by)?.is_some())
}

/// Whether the caller is a thread held to an Isolated VM ([`caller_in_vm`]).
/// A calling thread the record does not have is refused as not there, never
/// taken for one outside a VM.
pub(crate) fn actor_in_isolated_vm(ctx: &Ctx) -> R<bool> {
    Ok(actor_vm(ctx)?.is_some())
}

/// The Isolated VM the caller is held to ([`caller_vm_of`]), when it is a
/// thread in one, or left in one: the work it files, hands on, dispatches or
/// moves is held to an Isolated VM ([`confine_work`], [`work_held_to_vm`]). A
/// calling thread the record does not have is refused as not there.
pub(crate) fn actor_vm(ctx: &Ctx) -> R<Option<ExecTarget>> {
    let Actor::Thread { thread } = &ctx.actor else { return Ok(None) };
    let by: Thread = ctx.need(thread.as_str())?;
    caller_vm_of(ctx, &by)
}

/// Whether a task's one-off `target`, moved with it into `project`, still
/// reaches that project's work, by reach alone: a sandbox provider's (or
/// the providers') reach as [`target_reaches`] reads it, a machine's by
/// its place (an Agent-Managed server by its own project), an Isolated
/// VM's by its own reach, else its machine's
/// ([`pill_proto::targets::machine_reaches`]). A target that is gone (no
/// such node or provider, a node revoked) is not the move's to clear: it is
/// kept, so the task's start fails loudly with the reason and where it is
/// set ("Targets gone"). Only a live one whose reach leaves the work out
/// goes. A live node's Isolated VM turned off or unavailable is judged by
/// reach alone, never by whether it can run now: kept when its VM's reach
/// covers the project it moves to, dropped (or the move refused, where that
/// would run the task less isolated) when it leaves that project out.
pub(crate) fn moved_target_reaches(ctx: &Ctx, project: Option<&ProjectId>, target: &ExecTarget) -> R<bool> {
    let (ExecTarget::Vm { node } | ExecTarget::Node { node }) = target else {
        return target_reaches(ctx, project, target);
    };
    let h = held(ctx)?;
    let Some(row) = h.nodes.iter().find(|n| &n.id == node && !n.revoked) else {
        return Ok(true);
    };
    let work = reach::of_work(ctx, project)?;
    Ok(pill_proto::targets::machine_reaches(&h.workspace.sandbox_providers, &h.places, node, Some(row), target.isolated(), &work))
}

/// Why a worker started on `project`'s work in `role`, with no target
/// named for it (by a dispatch, its task, or a place it must run at),
/// can never run where it would inherit one: its role's target, else its
/// project's, else where new runs start, checked as a named target is
/// ([`Places::check_classified`]). Only a lasting refusal
/// ([`pill_proto::targets::CheckRefusal::lasting`]: no such node or
/// sandbox provider, a node revoked, a sandbox or an Agent-Managed server
/// named wrongly, a provider that runs no thread in a list, a reach that
/// leaves the work out) refuses the start, said with where that target is
/// set, before any thread or claim is made, never leaving a worker that
/// dies at placement. A passing one (its Isolated VM turned off or
/// unavailable for now) and a node offline or paused let the worker start
/// and wait at placement until it can run, so the hub never turns the
/// task's `auto_dispatch` off for it. None: nothing inherited, or one it
/// may start at. A machine or a sandbox provider the project's work (or the
/// calling thread's) may not be told of is not named, nor its id said,
/// whoever asks: the words are kept on the task and told to the project's
/// Hive ([`untold`], [`provider_unseen`]).
pub(crate) fn inherited_refusal(ctx: &Ctx, project: &ProjectId, role: &Role) -> R<Option<String>> {
    let role_target = role_target(ctx, Some(&role.id))?;
    let project_target = ctx.get::<Project>(project.as_str())?.and_then(|p| p.target);
    let ws: Workspace = ctx.need(WORKSPACE_KEY)?;
    let set = [
        (role_target.as_ref(), format!("its role {}'s target", role.name)),
        (project_target.as_ref(), "its project's target".to_owned()),
        (ws.default_target.as_ref(), "where new runs start (the workspace's default target)".to_owned()),
    ];
    let Some((target, at)) = set.into_iter().find_map(|(target, at)| target.map(|t| (t, at))) else {
        return Ok(None);
    };
    let work = reach::of_work(ctx, Some(project))?;
    let refused = held(ctx)?.places().check_classified(target, Some(&work)).err().filter(|refused| refused.lasting);
    let Some(refused) = refused else { return Ok(None) };
    let reader = super::routine::reading_thread(ctx);
    let mut unnamed = untold(ctx, target, &work)?.map(|why| ("a machine", why));
    if let (None, Some(thread)) = (unnamed, reader) {
        let by: Thread = ctx.need(thread.as_str())?;
        unnamed = untold(ctx, target, &reach::reaching(ctx, &by)?)?.map(|why| ("a machine", why));
    }
    if unnamed.is_none() {
        let unseen = provider_unseen(ctx, target, Some(&work))?.is_some()
            || match reader {
                Some(thread) => provider_unseen(ctx, target, told_providers_by(ctx, thread)?.as_ref())?.is_some(),
                None => false,
            };
        unnamed = unseen.then_some(("a sandbox provider", NO_PROVIDER_REACHED));
    }
    let (target, why) = match unnamed {
        Some((what, why)) => (what.to_owned(), why.to_owned()),
        None => (target.to_string(), refused.reason),
    };
    Ok(Some(format!("it would run at {target}, set as {at}, where it cannot run now: {why}. Change or clear that target, or name one for the task, then start it again")))
}

/// Whether the reach of the Isolated VM or the sandbox providers a target
/// names covers `project`'s work (a machine's own target, or one that is
/// gone, is not this one's to say). Reach alone: a VM turned off still
/// reaches.
pub(crate) fn target_reaches(ctx: &Ctx, project: Option<&ProjectId>, target: &ExecTarget) -> R<bool> {
    let work = reach::of_work(ctx, project)?;
    let h = held(ctx)?;
    let covers = |p: &SandboxProvider| pill_proto::targets::provider_covers(Some(&work), p);
    Ok(match target {
        ExecTarget::Vm { node } => h.nodes.iter().find(|n| &n.id == node).is_none_or(|n| work.covers(&pill_proto::targets::vm_reach(&h.places, n))),
        ExecTarget::Node { .. } => true,
        ExecTarget::Sandbox { provider } => h.workspace.sandbox_providers.iter().find(|p| &p.id == provider).is_none_or(covers),
        ExecTarget::SandboxChain { providers } => providers.iter().all(|id| h.workspace.sandbox_providers.iter().find(|p| &p.id == id).is_none_or(covers)),
        ExecTarget::SandboxAuto => {
            let threads: Vec<&SandboxProvider> = h.workspace.sandbox_providers.iter().filter(|p| p.supports_threads()).collect();
            threads.is_empty() || threads.into_iter().any(covers)
        }
    })
}

/// The role a task held so is started in, when it names one.
pub(crate) fn role_of_holder(holder: &Holder) -> Option<&RoleId> {
    match holder {
        Holder::Agent { role } => role.as_ref(),
        _ => None,
    }
}

/// Where a worker started on a task in `project` for `role` runs, with
/// `own` as the task's (or a dispatch's) target: it, else the role's, else
/// the project's, else the workspace's. A new thread: never bound.
pub(crate) fn work_target(ctx: &Ctx, project: Option<&ProjectId>, role: Option<&RoleId>, own: Option<&ExecTarget>) -> R<Option<ExecTarget>> {
    effective_with(ctx, project, role, own, None)
}

/// Where a worker in `role` started on work that must run at `place` runs,
/// with `explicit` as the task's (or a dispatch's) own target: that one
/// when named. Else, for a place that takes threads on a paired machine,
/// that machine directly (`node:<node>`) when what it would inherit is a
/// cloud sandbox or another machine, where the place could never be
/// reached. Anything else (nothing inherited, that same machine, an
/// Isolated VM) is left as it is: none.
pub(crate) fn place_target(
    ctx: &Ctx,
    project: Option<&ProjectId>,
    role: Option<&RoleId>,
    place: Option<&PlaceId>,
    explicit: Option<&ExecTarget>,
) -> R<Option<ExecTarget>> {
    if let Some(target) = explicit {
        return Ok(Some(target.clone()));
    }
    let Some(place) = place else { return Ok(None) };
    let Some(found) = ctx.get::<Place>(place.as_str())? else { return Ok(None) };
    let (true, Some(node)) = (found.kind.takes_threads(), found.node) else {
        return Ok(None);
    };
    Ok(match work_target(ctx, project, role, None)? {
        Some(ExecTarget::SandboxAuto | ExecTarget::Sandbox { .. } | ExecTarget::SandboxChain { .. }) => Some(ExecTarget::Node { node }),
        Some(ExecTarget::Node { node: other }) if other != node => Some(ExecTarget::Node { node }),
        _ => None,
    })
}

/// A thread pinned to `place` (`thread.pin_place`, `thread.handoff` with a
/// place, or claiming a task that must run at one) runs there, as a thread
/// started at a place does ([`place_target`]): when where it runs now is a
/// cloud sandbox of its own or another machine, where the hub never weighs
/// a pin (`hub::try_start`), its own target becomes the place's machine
/// (`node:<node>`); when it is an Isolated VM on another machine, it
/// becomes the Isolated VM on the place's machine (`vm:<node>`), so it
/// stays isolated. Either is checked as any target named for it is
/// ([`check_for_thread`]: a machine with no Isolated VM to take it, or one
/// that does not reach it, refuses the pin) and said (`thread.target_set`).
/// Its next turn runs there; the one running now, if any, ends where it
/// began. Left as it is, and none returned, when the pin takes effect
/// already (that same machine, an Isolated VM on it, nothing inherited),
/// for a place on no paired machine or one that takes no thread, and for a
/// contact's conversation, which runs only where its contact is set to. A
/// thread inside an Isolated VM never moves another out of one so
/// ([`VM_CONFINED`]). Its callers check the place itself first (seen by the
/// caller, reaching the thread), so a place walled off still reads as one
/// not there.
pub(crate) fn follow_pin(ctx: &mut Ctx, thread: &mut Thread, place: &PlaceId) -> R<Option<ExecTarget>> {
    if super::assistant::is_contact_thread(thread) {
        return Ok(None);
    }
    let Some(node) = machine_of_place(ctx, place)? else { return Ok(None) };
    let to = match effective_target(ctx, thread)? {
        Some(ExecTarget::SandboxAuto | ExecTarget::Sandbox { .. } | ExecTarget::SandboxChain { .. }) => ExecTarget::Node { node },
        Some(ExecTarget::Node { node: other }) if other != node => ExecTarget::Node { node },
        Some(ExecTarget::Vm { node: other }) if other != node => ExecTarget::Vm { node },
        _ => return Ok(None),
    };
    if !is_vm_target(&to) && actor_in_isolated_vm(ctx)? {
        return not_allowed(VM_CONFINED);
    }
    retarget_for_pin(ctx, thread, to).map(Some)
}

/// Why a thread may not claim for itself a task whose place is on a
/// machine and whose own target isolates it somewhere that place never is.
pub(crate) const TASK_PLACE_AND_TARGET_APART: &str = "the task must run at a place on a machine and in an isolated target that is not on that machine: its place and its target disagree, so whoever filed it files it again with one of them";

/// [`follow_pin`] for a thread claiming for itself a task that must run at
/// `place` and names an isolating target of its own (`task`: an Isolated
/// VM, as every task filed from inside one is (`confine_work`), or a cloud
/// sandbox): never followed onto the bare machine, out of isolation. The
/// Isolated VM on the place's machine is taken as the thread's own target,
/// checked and said as [`follow_pin`]'s is (none, when it runs there
/// already); any other (another machine's VM, a sandbox) is refused
/// ([`TASK_PLACE_AND_TARGET_APART`]), never claimed under a pin it would
/// run past. A place on no paired machine, or one that takes no thread, and
/// a contact's conversation: left as they are.
pub(crate) fn follow_isolated_task_pin(ctx: &mut Ctx, thread: &mut Thread, place: &PlaceId, task: &ExecTarget) -> R<Option<ExecTarget>> {
    if super::assistant::is_contact_thread(thread) {
        return Ok(None);
    }
    let Some(node) = machine_of_place(ctx, place)? else { return Ok(None) };
    match task {
        ExecTarget::Vm { node: vm } if *vm == node => {
            if effective_target(ctx, thread)?.as_ref() == Some(task) {
                return Ok(None);
            }
            retarget_for_pin(ctx, thread, task.clone()).map(Some)
        }
        _ => conflict(TASK_PLACE_AND_TARGET_APART),
    }
}

/// The paired machine of a place that takes threads, if it is one.
fn machine_of_place(ctx: &Ctx, place: &PlaceId) -> R<Option<NodeId>> {
    let Some(found) = ctx.get::<Place>(place.as_str())? else { return Ok(None) };
    Ok(match (found.kind.takes_threads(), found.node) {
        (true, Some(node)) => Some(node),
        _ => None,
    })
}

/// The thread's own target set to `to` for its pin, checked as a target
/// named for it and said.
fn retarget_for_pin(ctx: &mut Ctx, thread: &mut Thread, to: ExecTarget) -> R<ExecTarget> {
    check_for_thread(ctx, &to, thread)?;
    let was = thread.target.replace(to.clone());
    ctx.emit(EventKind::ThreadTargetSet, ctx::row_ref(thread), json!({ "target": to, "was": was, "why": "pinned to a place on that machine" }));
    Ok(to)
}

/// The one-off target a task filed by the caller takes. A thread inside an
/// Isolated VM never files work that runs outside one: a target it names
/// must be an Isolated VM, and with none named the task is pinned to an
/// Isolated VM, written on it: the one its role's worker would run in, else
/// the caller's. Anyone else: the target named, as it is.
pub(crate) fn confine_work(ctx: &Ctx, project: Option<&ProjectId>, role: Option<&RoleId>, named: Option<&ExecTarget>) -> R<Option<ExecTarget>> {
    let Some(vm) = actor_vm(ctx)? else { return Ok(named.cloned()) };
    match named {
        Some(target) if !is_vm_target(target) => not_allowed(VM_CONFINED),
        Some(target) => Ok(Some(target.clone())),
        // Always written on the task: the VM its role's worker would run in,
        // else the filer's. A role re-targeted, or its VM gone (its target
        // then cleared to a sandbox), never releases the task.
        None => match work_target(ctx, project, role, None)? {
            Some(theirs) if role.is_some() && is_vm_target(&theirs) => Ok(Some(theirs)),
            _ => Ok(Some(vm)),
        },
    }
}

/// Refused to a thread inside an Isolated VM when the work it hands on,
/// dispatches, joins or moves would run outside one (`own`: the task's or
/// the dispatch's target; `role`: the role its worker runs in, if known).
/// Anyone else: nothing to check.
pub(crate) fn work_held_to_vm(ctx: &Ctx, project: Option<&ProjectId>, role: Option<&RoleId>, own: Option<&ExecTarget>) -> R<()> {
    if actor_vm(ctx)?.is_none() {
        return Ok(());
    }
    match work_target(ctx, project, role, own)? {
        Some(t) if is_vm_target(&t) => Ok(()),
        _ => not_allowed(VM_CONFINED),
    }
}

/// A one-off target named for a task (`item.file`, `item.hold`, an
/// `item.batch` dispatch) in `project`: one that exists and reaches the
/// project's work (R4). A thread inside an Isolated VM names only another
/// Isolated VM; a contact's conversation names none.
pub(crate) fn check_task_target(ctx: &Ctx, project: Option<&ProjectId>, target: &ExecTarget) -> R<()> {
    if let Actor::Thread { thread } = &ctx.actor {
        if let Some(by) = ctx.get::<Thread>(thread.as_str())? {
            if super::assistant::is_contact_thread(&by) {
                return not_allowed("a contact's conversation names no target for a task: it runs where the contact is set to run");
            }
            if !is_vm_target(target) && caller_in_vm(ctx, &by)? {
                return not_allowed(VM_CONFINED);
            }
            if let ExecTarget::Node { node } = target {
                let work = reach::of_work(ctx, project)?;
                check(ctx, target, Some(&work))?;
                return super::remote::check_task_machine(ctx, &by, node);
            }
        }
    }
    let work = reach::of_work(ctx, project)?;
    check(ctx, target, Some(&work))
}

/// A task a thread hands on to be started by a worker in `role`: the machine
/// its target names, and each place it must run at, held to where that thread
/// may put work, as one it names itself is (`remote::check_task_machine`,
/// `remote::check_task_place`).
pub(crate) fn task_places_ok(ctx: &Ctx, item: &Item, role: Option<&RoleId>, target: Option<&ExecTarget>) -> R<()> {
    let Actor::Thread { thread } = &ctx.actor else { return Ok(()) };
    let Some(by) = ctx.get::<Thread>(thread.as_str())? else { return Ok(()) };
    if let Some(ExecTarget::Node { node }) = target {
        super::remote::check_task_machine(ctx, &by, node)?;
    }
    let needed = item.waits_on.iter().filter_map(|wait| match &wait.on {
        WaitOn::Needs { of: Needs::Place { place } } => Some(place),
        _ => None,
    });
    for place in needed.chain(&item.place) {
        super::remote::check_task_place(ctx, item, role, place, target)?;
    }
    Ok(())
}

/// Where a thread a thread starts runs.
///
/// - A contact's conversation never starts one that runs less isolated than
///   it does: a target it names must keep the run off the machine too, and
///   with none named the new thread runs where the starter does, unless its
///   role, its own project or the workspace already isolates it. Where it
///   does is the VM its last turn was left in, though its contact is pinned
///   to a sandbox since.
/// - A thread inside an Isolated VM starts threads only in an Isolated VM
///   ([`VM_CONFINED`]): one it names must be `vm:<node>` (checked against
///   the reach by the caller), and with none named the new thread runs in
///   the starter's VM unless its role, its project or the workspace already
///   puts it in one. One its last turn left in a VM is held the same
///   ([`caller_in_vm`]), a contact's conversation too.
/// - Any other thread (the owner's own, on a machine or in a cloud
///   sandbox) starts one wherever it names that reaches the work, or, with
///   none named, where the new thread's role, project or the workspace says.
///
/// What is inherited is checked when its turn is placed, and a run that
/// cannot start there fails with the reason, never runs elsewhere instead.
pub(crate) fn for_started(ctx: &Ctx, starter: &Thread, project: Option<&ProjectId>, role: Option<&Role>, named: Option<&ExecTarget>) -> R<Option<ExecTarget>> {
    if super::assistant::is_contact_thread(starter) {
        let theirs = match caller_vm_of(ctx, starter)? {
            Some(vm) => Some(vm),
            None => isolated_target(ctx, starter)?,
        };
        let Some(theirs) = theirs else {
            return Ok(named.cloned());
        };
        return match named {
            Some(target) if !isolating(target) => not_allowed(
                "a thread that runs isolated never starts one that runs directly on a machine: name its Isolated VM or a sandbox, or ask the member",
            ),
            Some(target) => Ok(Some(target.clone())),
            None => match role.and_then(|r| r.target.as_ref()) {
                Some(pinned) if isolating(pinned) => Ok(None),
                Some(_) => Ok(Some(theirs)),
                None if effective_with(ctx, project, None, None, None)?.is_some_and(|t| isolating(&t)) => Ok(None),
                None => Ok(Some(theirs)),
            },
        };
    }
    let Some(theirs) = caller_vm_of(ctx, starter)? else {
        return Ok(named.cloned());
    };
    match named {
        Some(target) if !is_vm_target(target) => not_allowed(VM_CONFINED),
        Some(target) => Ok(Some(target.clone())),
        None => match role.and_then(|r| r.target.as_ref()) {
            Some(pinned) if is_vm_target(pinned) => Ok(None),
            Some(_) => Ok(Some(theirs)),
            None if effective_with(ctx, project, None, None, None)?.is_some_and(|t| is_vm_target(&t)) => Ok(None),
            None => Ok(Some(theirs)),
        },
    }
}

pub(crate) fn thread_set_target(ctx: &mut Ctx, a: &ThreadSetTarget) -> R<Output> {
    super::run::by_member_hub_or_thread(ctx, "thread.set_target")?;
    let mut thread: Thread = ctx.need(a.thread.as_str())?;
    // A thread the caller may not see is not there, before anything (whose
    // conversation it is, whether it is under the caller) tells it apart.
    super::run::thread_seen_by_actor(ctx, &thread)?;
    // A contact's conversation runs only where their access says, a hard
    // pin: it is moved by changing where the contact runs, never here.
    if let Some(tag) = thread.assistant.as_ref().filter(|tag| tag.contact_tier != Tier::Owner) {
        return not_allowed(format!("{}'s conversations run where {} is set to run: change it on their contact", tag.contact_name, tag.contact_name));
    }
    match ctx.actor.clone() {
        Actor::Member { .. } | Actor::Hub => {}
        Actor::Thread { thread: by } => {
            if !under(ctx, &thread, &by)? && !project_hive_for(ctx, &by, &thread)? {
                return not_allowed("a thread sets where it runs for itself and the threads under it, or, as its project's Hive, for its project's threads");
            }
        }
        _ => return not_allowed("a member or a thread sets where a thread runs"),
    }
    // A thread inside an Isolated VM never takes itself, or a thread under
    // it, out of one (to a machine or a cloud sandbox, or by clearing its
    // own target to one that is not a VM): that is the member's to do. Nor
    // does a thread inside one, or left in one by its last turn, move a thread
    // under it out of one.
    let now = effective_target(ctx, &thread)?;
    let then = effective_with(ctx, thread.project.as_ref(), thread.role.as_ref(), a.target.as_ref(), Some(&thread))?;
    let vm_now = now.as_ref().is_some_and(is_vm_target);
    if let Actor::Thread { thread: by } = &ctx.actor {
        let by_in_vm = match ctx.get::<Thread>(by.as_str())? {
            Some(row) => caller_in_vm(ctx, &row)?,
            None => false,
        };
        if (vm_now || by_in_vm) && !then.as_ref().is_some_and(is_vm_target) {
            return not_allowed(VM_CONFINED);
        }
    }
    // Any machine, Isolated VM or cloud sandbox that reaches it: a thread
    // moves between them with what it carries (the hub hands its next
    // turn the conversation so far wherever it lands).
    if let Some(target) = &a.target {
        check_for_thread(ctx, target, &thread)?;
    }
    // One that edits its folder itself never goes into an Isolated VM, by its
    // own target or by clearing it, whoever asks.
    if then.as_ref().is_some_and(is_vm_target) && edits_folder_itself(ctx, &thread)? {
        return not_allowed(pill_proto::targets::SHARED_FOLDER_NO_VM);
    }
    // What it goes on with once it moves, checked before anything is
    // written: never queued for a move that is refused.
    let continue_with = continue_with_of(ctx, &thread, a.continue_with.as_deref())?;
    if thread.target == a.target {
        // There already: what it asked to go on with is still queued, never
        // dropped unsaid.
        return match continue_with {
            Some(text) => {
                go_on_with(ctx, &thread.id, text)?;
                Ok(Output::Done)
            }
            None => skipped("it runs there already"),
        };
    }
    let held = super::direct::held(ctx, &thread)?;
    let was = thread.clone();
    thread.target = a.target.clone();
    super::run::placed_by_caller(ctx, &mut thread);
    // Onto another machine, named or by clearing what kept it off one: held
    // to the gate every such move meets.
    super::remote::check_move(ctx, Some(&was), &thread)?;
    super::direct::moved(ctx, held, &mut thread)?;
    let id = thread.id.clone();
    let target = a.target.clone();
    ctx.put(&mut thread)?;
    ctx.emit(EventKind::ThreadTargetSet, ctx::row_ref(&thread), json!({ "target": target }));
    if let Some(text) = continue_with {
        go_on_with(ctx, &id, text)?;
    }
    Ok(Output::Done)
}

/// Whether a thread edits the folder it was given itself, with no worktree of
/// its own ([`Thread::shares_folder`]): never one that only reads. The hub
/// refuses its turn in an Isolated VM too (`runner::dispatch`), wherever the
/// target that sends it there is set.
pub(crate) fn edits_folder_itself(ctx: &Ctx, thread: &Thread) -> R<bool> {
    Ok(thread.shares_folder && thread.folder.is_some() && !super::ask::reads_only(ctx, &thread.id)?)
}

/// A `thread.set_target`'s `continue_with`, trimmed: none when it says
/// nothing. Only a thread moving itself says what it goes on with there
/// (anyone else sends it a message), and never more than
/// [`pill_proto::targets::CONTINUE_WITH_MOST`] characters.
fn continue_with_of(ctx: &Ctx, thread: &Thread, said: Option<&str>) -> R<Option<String>> {
    let Some(text) = said.map(str::trim).filter(|text| !text.is_empty()) else {
        return Ok(None);
    };
    if !matches!(&ctx.actor, Actor::Thread { thread: by } if by == &thread.id) {
        return not_allowed("only a thread moving itself says what it goes on with there: send the thread a message instead");
    }
    if text.chars().count() > pill_proto::targets::CONTINUE_WITH_MOST {
        return invalid(format!("what it goes on with is at most {} characters", pill_proto::targets::CONTINUE_WITH_MOST));
    }
    Ok(Some(text.to_owned()))
}

/// Queues `text` on the thread, from itself, as `thread.send` does: the
/// turn running now ends where it began, and the next one takes it where
/// the thread moved, with the conversation so far.
fn go_on_with(ctx: &mut Ctx, thread: &ThreadId, text: String) -> R<()> {
    super::run::thread_send(ctx, &ThreadText { thread: thread.clone(), text, mentions: Vec::new(), execution_target: None, draft: None })?;
    Ok(())
}

/// Whether a thread's own target is taking it off the machine it lives on
/// ([`pill_proto::targets::leaves_node`]): another machine, another
/// machine's Isolated VM, or a cloud sandbox. Its next turn is admitted
/// and placed where the target says, as a new thread's is (Thread
/// Mobility), never at the place of the machine it leaves. The record
/// keeps `node` and `place` as they are until the hub places that turn
/// (`run::turn_started`), as the hub keeps the machine it last ran on until
/// then: a target cleared or set back before it leaves it where it was.
/// Never a contact's conversation, which runs only where its contact is
/// set to.
pub(crate) fn moving_off(ctx: &Ctx, thread: &Thread) -> R<bool> {
    if super::assistant::is_contact_thread(thread) {
        return Ok(false);
    }
    let (Some(target), Some(on)) = (&thread.target, &thread.node) else {
        return Ok(false);
    };
    let on_sandbox = ctx.get::<Node>(on.as_str())?.and_then(|n| n.sandbox);
    Ok(pill_proto::targets::leaves_node(target, on, on_sandbox.as_ref()))
}

/// The place the hub made for `node` that takes threads, if it has one: a
/// thread that moves onto that machine runs, and is counted, there.
pub(crate) fn place_on(ctx: &Ctx, node: &NodeId) -> R<Option<PlaceId>> {
    Ok(ctx.list::<Place>("1", &[])?.into_iter().find(|p| p.node.as_ref() == Some(node) && p.kind.takes_threads()).map(|p| p.id))
}

// ------------------------------------------------------- a VM's network

/// What a VM may reach when nothing narrows it: whatever the node's default
/// gives. The hub always narrows a thread's setting by the node's default,
/// so a setting can only take away, never add.
const ANY_NETWORK: VmNetwork = VmNetwork { on: true, lan: true, tailnet: true };

/// A thread's VM network with `own` as its own setting: it, else its
/// project's. None: the node's default.
fn network_with(ctx: &Ctx, project: Option<&ProjectId>, own: Option<&VmNetwork>) -> R<Option<VmNetwork>> {
    let project = match project {
        Some(p) => ctx.get::<Project>(p.as_str())?,
        None => None,
    };
    Ok(pill_proto::vm::effective_network(own, project.as_ref().and_then(|p| p.vm_network.as_ref())))
}

/// A thread's VM network now: its own, else its project's. None: the
/// node's default.
pub(crate) fn effective_network(ctx: &Ctx, thread: &Thread) -> R<Option<VmNetwork>> {
    network_with(ctx, thread.project.as_ref(), thread.vm_network.as_ref())
}

/// The network a thread a thread starts (or its helper) takes as its own:
/// none where what it would have anyway (its project's, else the node's
/// default) is within the starter's; else the narrowest of the two, so a
/// thread kept off the network never starts one that is on it.
pub(crate) fn network_for_started(ctx: &Ctx, starter: &Thread, project: Option<&ProjectId>) -> R<Option<VmNetwork>> {
    let Some(theirs) = effective_network(ctx, starter)? else {
        return Ok(None);
    };
    let would = network_with(ctx, project, None)?;
    if would.unwrap_or(ANY_NETWORK).within(&theirs) {
        return Ok(None);
    }
    Ok(Some(would.map_or(theirs, |w| w.narrowest(theirs))))
}

pub(crate) fn project_set_vm_network(ctx: &mut Ctx, a: &ProjectSetVmNetwork) -> R<Output> {
    ctx.member("project.set_vm_network")?;
    let mut project: Project = ctx.need(a.project.as_str())?;
    if project.vm_network == a.network {
        return skipped("its threads' VMs reach the network so already");
    }
    project.vm_network = a.network;
    ctx.put(&mut project)?;
    ctx.emit(EventKind::ProjectVmNetworkSet, ctx::row_ref(&project), json!({ "network": a.network }));
    Ok(Output::Done)
}

pub(crate) fn thread_set_vm_network(ctx: &mut Ctx, a: &ThreadSetVmNetwork) -> R<Output> {
    super::run::by_member_hub_or_thread(ctx, "thread.set_vm_network")?;
    let mut thread: Thread = ctx.need(a.thread.as_str())?;
    super::run::thread_seen_by_actor(ctx, &thread)?;
    // A contact's conversation runs only as their access says: it is
    // changed on the contact, never here.
    if let Some(tag) = thread.assistant.as_ref().filter(|tag| tag.contact_tier != Tier::Owner) {
        return not_allowed(format!("{}'s conversations are set on their contact, never one by one", tag.contact_name));
    }
    match ctx.actor.clone() {
        Actor::Member { .. } | Actor::Hub => {}
        Actor::Thread { thread: by } => {
            if !under(ctx, &thread, &by)? {
                return not_allowed("a thread sets its VM's network for itself and the threads under it");
            }
            // Only narrower, or the same: turning the network back on,
            // letting in the LAN or the tailnet, or clearing its own
            // setting to a wider one is the member's.
            let now = effective_network(ctx, &thread)?.unwrap_or(ANY_NETWORK);
            let then = network_with(ctx, thread.project.as_ref(), a.network.as_ref())?.unwrap_or(ANY_NETWORK);
            if !then.within(&now) {
                return not_allowed("a thread never widens its VM's network: ask the member");
            }
        }
        _ => return not_allowed("a member or a thread sets a thread's VM network"),
    }
    if thread.vm_network == a.network {
        return skipped("its VM reaches the network so already");
    }
    thread.vm_network = a.network;
    ctx.put(&mut thread)?;
    ctx.emit(EventKind::ThreadVmNetworkSet, ctx::row_ref(&thread), json!({ "network": a.network }));
    Ok(Output::Done)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{RecordStore, SqliteStore};

    /// A contact's conversation whose last turn was left in its machine's
    /// Isolated VM, its contact pinned elsewhere since. What it starts naming
    /// no target runs in that VM, though its pin is a sandbox now
    /// ([`for_started`]); one it names must keep it off the machine still; and
    /// it never takes a project's discussion target on a machine
    /// ([`discussion_target`]). On its own row alone, with nothing left there,
    /// each is as its pin has it. No conversation of a contact's opens a
    /// discussion by a command (`run::thread_create`), so both are asked here.
    #[test]
    fn a_contacts_conversation_left_in_a_vm_starts_nothing_less_isolated() {
        let mut store = SqliteStore::in_memory().unwrap();
        let member = Actor::Member { member: store.init("A workspace", "The owner", 1_000).unwrap() };
        let mut n = 0;
        let mut send = |by: &Actor, name: &str, args: serde_json::Value| -> Option<String> {
            n += 1;
            let command: Command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}"));
            match store.apply(&Envelope::new(format!("t{n}"), by.clone(), command), 1_000).unwrap_or_else(|why| panic!("{name}: {why:?}")).output {
                Output::Created { row } => Some(row.id),
                _ => None,
            }
        };
        let mac: NodeId = send(&member, "node.pair", json!({ "name": "MacBook Pro", "public_key": format!("sha256:{}", "01".repeat(32)) })).unwrap().parse().unwrap();
        let report = pill_proto::vm::VmReport { available: true, ..Default::default() };
        send(&Actor::Hub, "hub.node_vm_reported", json!({ "node": mac, "report": report }));
        let web: ProjectId = send(&member, "project.create", json!({ "name": "Web" })).unwrap().parse().unwrap();
        send(&member, "project.set_discussion_target", json!({ "project": web, "target": format!("node:{mac}") }));
        let talks: ThreadId = send(&member, "thread.create", json!({ "title": "Vera" })).unwrap().parse().unwrap();

        let provider: SandboxProviderId = "sbx_01JD0000000000000000000001".parse().unwrap();
        let (vm, boxed, on) = (ExecTarget::Vm { node: mac.clone() }, ExecTarget::Sandbox { provider: provider.clone() }, ExecTarget::Node { node: mac.clone() });
        store
            .with_ctx(Actor::Hub, 2_000, |ctx| {
                let project: Project = ctx.need(web.as_str())?;
                let row: Thread = ctx.need(talks.as_str())?;
                let tag = AssistantSession {
                    session_context: SessionContext::MessageAssistant,
                    contact_id: "ctc_01JD0000000000000000000001".parse().unwrap(),
                    contact_name: "Vera".into(),
                    contact_tier: Tier::Trusted,
                    line: "iMessage".into(),
                    agent: false,
                    stored: false,
                    reads: false,
                };
                let conversation = |left: bool, runs_at: RunsAt| Thread {
                    assistant: Some(tag.clone()),
                    runs_at: Some(runs_at),
                    node: Some(mac.clone()),
                    turn_placed_in_vm: left.then(|| TurnId::from_ulid(Default::default())),
                    ..row.clone()
                };
                let pins = [(RunsAt::Sandbox(provider.clone()), Some(&boxed)), (RunsAt::Node(mac.clone()), None)];
                for (pin, else_in) in pins {
                    for left in [true, false] {
                        let by = conversation(left, pin.clone());
                        let theirs = if left { Some(&vm) } else { else_in };
                        assert_eq!(for_started(ctx, &by, None, None, None)?.as_ref(), theirs, "named none, left {left}, {pin:?}");
                        assert_eq!(for_started(ctx, &by, None, None, Some(&boxed))?.as_ref(), Some(&boxed), "a sandbox, left {left}, {pin:?}");
                        let named = for_started(ctx, &by, None, None, Some(&on));
                        assert_eq!(named.is_err(), theirs.is_some(), "the machine, left {left}, {pin:?}: {:?}", named.is_ok());
                        let discussion = discussion_target(ctx, &project, &row, Some(&by))?;
                        assert_eq!(discussion.is_none(), theirs.is_some(), "a discussion, left {left}, {pin:?}: {discussion:?}");
                        assert_eq!(caller_in_vm(ctx, &by)?, left, "{pin:?}");
                    }
                }
                // Left in one on no machine known: refused, never read as out.
                let nowhere = Thread { node: None, ..conversation(true, RunsAt::Sandbox(provider.clone())) };
                assert!(for_started(ctx, &nowhere, None, None, None).is_err());
                // The owner's own thread left there takes none either.
                let owners = Thread { node: Some(mac.clone()), turn_placed_in_vm: Some(TurnId::from_ulid(Default::default())), ..row.clone() };
                assert_eq!(discussion_target(ctx, &project, &row, Some(&owners))?, None);
                assert_eq!(for_started(ctx, &owners, None, None, None)?, Some(vm.clone()));
                Ok(())
            })
            .unwrap();
    }

    /// A routine set to run in any sandbox that has had no thread yet: by
    /// every provider its project's work may use, never one kept from it; by
    /// `sandbox:auto` still where there is none, which its Hive is not told
    /// of.
    #[test]
    fn a_routine_with_no_thread_yet_runs_at_every_provider_its_work_may_use() {
        let mut store = SqliteStore::in_memory().unwrap();
        let member = Actor::Member { member: store.init("A workspace", "The owner", 1_000).unwrap() };
        let mut n = 0;
        let mut send = |store: &mut SqliteStore, name: &str, args: serde_json::Value| -> Option<String> {
            n += 1;
            let command: Command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}"));
            match store.apply(&Envelope::new(format!("t{n}"), member.clone(), command), 1_000).unwrap_or_else(|why| panic!("{name}: {why:?}")).output {
                Output::Created { row } => Some(row.id),
                _ => None,
            }
        };
        let [office, launch] = ["Office", "Launch"].map(|name| send(&mut store, "project.create", json!({ "name": name })).unwrap());
        for (plugin, name) in [("/opt/lab", "Lab"), ("/opt/open", "Open")] {
            send(&mut store, "sandbox_provider.add", json!({ "kind": "custom", "plugin": plugin, "name": name, "fields": {}, "capabilities": { "endpoint": true, "resume": true, "isolated": true } }));
        }
        send(&mut store, "project.set_target", json!({ "project": office, "target": "sandbox:auto" }));
        let id = send(&mut store, "routine.create", json!({ "scope": { "kind": "project", "project": office }, "name": "Digest", "when": { "kind": "manual" }, "does": { "kind": "turn", "text": "Look." } })).unwrap();
        let ids: Vec<SandboxProviderId> = store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers.into_iter().map(|p| p.id).collect();
        let [lab, open] = [0, 1].map(|n| ExecTarget::Sandbox { provider: ids[n].clone() });
        for (kept_from, expected) in [(None, vec![lab, open.clone()]), (Some(0), vec![open]), (Some(1), vec![ExecTarget::SandboxAuto])] {
            if let Some(provider) = kept_from {
                send(&mut store, "reach.set", json!({ "target": { "kind": "sandbox_provider", "provider": ids[provider] }, "reach": { "projects": { "kind": "only", "projects": [launch] }, "threads": { "kind": "none" } }, "force": true }));
            }
            store
                .with_ctx(Actor::Hub, 2_000, |ctx| {
                    let routine: Routine = ctx.need(&id)?;
                    assert!(routine.last_thread.is_none() && routine.does.named_thread().is_none(), "the premise: no thread");
                    assert_eq!(routine_runs_at(ctx, &routine)?, expected, "kept from its project: {kept_from:?}");
                    Ok(())
                })
                .unwrap();
        }
    }
}
