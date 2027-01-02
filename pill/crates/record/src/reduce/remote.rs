//! Work on another machine: a thread at one place (a cloud sandbox, another
//! machine) runs a command on a machine of the workspace that is not its
//! own (`job.start` with `node`), or starts a thread there, or moves one
//! onto it (`thread.create`, `thread.set_target`, `thread.pin_place`,
//! `thread.handoff`, a task claimed that must run there: [`check_move`]).
//! A `place` never moves a job to another machine (#38916,
//! `job::check_place`): only `node` makes a remote command.
//!
//! Every wall fails closed, in this order, the same for all of them
//! ([`check_exec_target`]), checked before the member is asked and again
//! when it is done (`job::check` for a job):
//!
//! 1. A thread that runs in an Isolated VM runs nothing on a machine
//!    (`job::ISOLATED`, checked first by `job::check`), nor does a caller
//!    in one start a remote command for a thread it answers for. One whose
//!    last turn ran in one is held the same until its next is placed outside
//!    (`containment::left_in_vm`), but for being moved by another; so is a
//!    helper whose parent's harness runs it in one
//!    (`containment::helps_in_vm`).
//! 2. A contact's conversation, and a thread that only reads, run no
//!    command on another machine, and start and move no thread there; one
//!    that only reads is still started there, or moved, by another.
//! 3. The machine must be one the thread's work reaches
//!    (`pill_proto::targets::machine_reaches`, sealed compartments
//!    included): a machine it does not reach, one revoked, a provider's
//!    sandbox or an Agent-Managed server reads as one that is not there.
//! 4. The member has not turned remote commands off for that machine
//!    (`Node::remote_commands`, on by default, [`configure`]); off, the
//!    thread is told how to ask for it. A machine paused or off takes none
//!    either.
//!
//! A command that passes is still asked of the member
//! (`setting::by_thread`), unless the member's direct instruction carries
//! it, or a standing approval for that machine covers the thread's project
//! ([`key_for_thread`], [`cover_check`]): never for a routine's run nor a job
//! given secrets. A thread started or moved is not asked. A thread whose
//! approvals ask everything first ([`asks_everything`]) is asked for each,
//! before anything is done, whatever its turn acts on
//! (`setting::exec_by_thread`).
//!
//! A thread moved into another project takes the threads under it with it in
//! what reaches them, and may free one from the server or the place it was
//! bound to: each that may then run where it could not is held to the same
//! walls, and asked about the same ([`Helpers`]).
//!
//! A worker the hub starts on a task is work of whoever filed it, handed it
//! on or dispatched it ([`Item::placed_by`]): started only where that
//! caller may put work ([`check_start`]), and never asked of the member, so
//! one of a caller whose approvals ask everything is not started on another
//! machine at all.

use std::collections::BTreeSet;

use pill_proto::command::{JobStart, NodeRemoteCommandsConfigure};
use pill_proto::*;
use serde_json::json;

use crate::ctx::{self, invalid, no, not_allowed, Ctx, R};
use crate::derive;

/// What a standing approval for remote commands names as its gate, before
/// its machine and where it holds ([`key`]).
pub(crate) const REMOTE_COMMAND_ACTION: &str = "job.remote";

/// What a remote command's key names in place of a project for a thread
/// across a sealed wall that no one project keeps: no standing approval
/// covers it, and `always` on its ask is refused.
pub(crate) const SEALED_SEGMENT: &str = "sealed";

/// The most characters of a job's `folder`.
pub(crate) const FOLDER_MOST: usize = 1024;

/// A remote command's standing-approval key: the action, the machine and
/// the project its threads are in (`-` outside projects). Matched whole,
/// so one made for Home threads never covers a project's, nor one
/// project's another's.
pub(crate) fn key(node: &NodeId, project: Option<&ProjectId>) -> String {
    format!("{REMOTE_COMMAND_ACTION}:{node}:{}", project.map_or_else(|| "-".to_owned(), ToString::to_string))
}

/// A thread's remote command's key ([`key`]): from the project its rules
/// are read in (`derive::thread_rule_scope`), or [`SEALED_SEGMENT`] for a
/// thread straddling a sealed wall.
pub(crate) fn key_for_thread(ctx: &Ctx, node: &NodeId, thread: &Thread) -> R<String> {
    Ok(match derive::thread_rule_scope(ctx.conn, thread)? {
        derive::ThreadRuleScope::Straddles => format!("{REMOTE_COMMAND_ACTION}:{node}:{SEALED_SEGMENT}"),
        derive::ThreadRuleScope::Project(project) => key(node, Some(&project)),
        derive::ThreadRuleScope::Workspace => key(node, None),
    })
}

/// Whether a gate's name is kept for the keys the record makes itself (a
/// remote command's, `job.remote:`; a send's, `channel.send:`): never a
/// project's own gate, nor one an ask not raised by the record names, so
/// no `always` on such an ask makes one of those standing approvals.
pub(crate) fn reserved_gate(gate: &str) -> bool {
    let gate = gate.trim();
    is_key(gate) || super::channel::is_send_key(gate)
}

/// Whether an approval's gate is a remote command's key.
pub(crate) fn is_key(gate: &str) -> bool {
    gate.strip_prefix(REMOTE_COMMAND_ACTION).is_some_and(|rest| rest.starts_with(':'))
}

/// A remote command's key as its machine and where it holds (a project's
/// id, `-`, or [`SEALED_SEGMENT`]); none for any other gate.
pub(crate) fn key_parts(gate: &str) -> Option<(&str, &str)> {
    let rest = gate.strip_prefix(REMOTE_COMMAND_ACTION)?.strip_prefix(':')?;
    let (node, segment) = rest.split_once(':')?;
    (!node.is_empty() && !segment.is_empty() && !segment.contains(':')).then_some((node, segment))
}

/// A standing approval for remote commands holds only where its key says:
/// a machine of the workspace, and the scope its key names (a project's
/// for that project, the workspace's for `-`); never a sealed straddler's.
/// Any other gate passes.
pub(crate) fn rule_fits(ctx: &Ctx, gate: &str, scope: &Scope) -> R<()> {
    if !is_key(gate) {
        return Ok(());
    }
    let Some((node, segment)) = key_parts(gate) else {
        return invalid(format!("`{gate}` is not a remote command's key: `{REMOTE_COMMAND_ACTION}:<node>:<project or ->`"));
    };
    let machine = match NodeId::parse(node) {
        Ok(id) => ctx.get::<Node>(id.as_str())?,
        Err(_) => None,
    };
    if !machine.is_some_and(|n| n.is_machine()) {
        return no(Rejected::NotFound { row: RowRef::new(RowKind::Node, node) });
    }
    let fits = match (segment, scope) {
        ("-", Scope::Workspace) => true,
        (project, Scope::Project { project: own }) => project == own.as_str(),
        _ => false,
    };
    if !fits {
        return invalid("a standing approval for remote commands holds where its key says: a project's for that project, `-` for the workspace");
    }
    Ok(())
}

/// Why a remote command is refused while its machine takes none, with
/// what would let it.
pub(crate) fn off_refusal(node: &Node) -> String {
    format!(
        "Remote commands are off on {name}. Call node_remote_commands_configure(node: \"{id}\", enabled: true) to ask the member to turn them on, or turn it on in Places \u{2192} {name}.",
        name = node.name,
        id = node.id
    )
}

/// Whether a character would hide or reorder what the member reads of a
/// folder: a control character (a new line, an escape), a bidi format
/// character, a line or paragraph separator, or an invisible one (a
/// zero-width space or joiner, a word joiner or other invisible format
/// character, an interlinear annotation mark, a variation selector, a
/// Hangul or Khmer filler, a byte order mark, a soft hyphen, a tag).
pub fn odd_char(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{202A}'..='\u{202E}'
                | '\u{2066}'..='\u{2069}'
                | '\u{200E}'
                | '\u{200F}'
                | '\u{061C}'
                | '\u{200B}'..='\u{200D}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{180E}'
                | '\u{2060}'..='\u{206F}'
                | '\u{FFF9}'..='\u{FFFB}'
                | '\u{034F}'
                | '\u{FE00}'..='\u{FE0F}'
                | '\u{115F}'
                | '\u{1160}'
                | '\u{3164}'
                | '\u{FFA0}'
                | '\u{17B4}'
                | '\u{17B5}'
                | '\u{FEFF}'
                | '\u{00AD}'
                | '\u{E0000}'..='\u{E0FFF}'
        )
}

/// `text` as the member reads it: a character that would hide, reorder or
/// break up what he reads ([`odd_char`]) said by its code.
pub fn plainly(text: &str) -> String {
    text.chars().fold(String::with_capacity(text.len()), |mut said, c| {
        match odd_char(c) {
            true => said.push_str(&format!("\u{27E8}U+{:04X}\u{27E9}", c as u32)),
            false => said.push(c),
        }
        said
    })
}

/// Whether a job's `folder` is one a command may be run in: some words,
/// not too long, no NUL nor any other control, bidi format or invisible
/// character (so it never adds a line to, reorders or hides any of what
/// the member reads),
/// absolute or under the home folder (`~`).
pub(crate) fn folder_ok(folder: &str) -> Result<(), String> {
    let folder = folder.trim();
    if folder.is_empty() {
        return Err("`folder` names no folder: give one, or leave it out".into());
    }
    if folder.chars().count() > FOLDER_MOST {
        return Err(format!("`folder` is at most {FOLDER_MOST} characters"));
    }
    if folder.contains('\0') {
        return Err("`folder` can't hold a NUL character".into());
    }
    if folder.chars().any(odd_char) {
        return Err("`folder` can't hold a control character (a new line, a tab, an escape) or an invisible or bidi format character (a zero-width space, a soft hyphen, a direction mark)".into());
    }
    if !(folder.starts_with('/') || folder == "~" || folder.starts_with("~/")) {
        return Err("`folder` is absolute (`/...`) or under the home folder (`~/...`)".into());
    }
    Ok(())
}

/// The machine of the owner's `thread` lives on
/// ([`pill_proto::targets::home_machine`]): none for one in a cloud
/// sandbox, whatever its place says.
pub(crate) fn home_node(ctx: &Ctx, thread: &Thread) -> R<Option<NodeId>> {
    let place = match &thread.place {
        Some(place) => ctx.get::<Place>(place.as_str())?,
        None => None,
    };
    let mut nodes: Vec<Node> = Vec::new();
    for id in thread.node.iter().chain(place.iter().filter_map(|place| place.node.as_ref())) {
        nodes.extend(ctx.get::<Node>(id.as_str())?);
    }
    let machine = |id: &NodeId| nodes.iter().find(|n| &n.id == id).map(|n| n.sandbox.is_none() && n.agent_managed.is_none());
    let target = super::targets::placed_target(ctx, thread)?;
    Ok(pill_proto::targets::home_machine(thread, target.as_ref(), place.as_ref(), machine))
}

/// The machine `node` as `thread` may be told of it: a machine of the
/// workspace (not revoked, no provider's sandbox, no Agent-Managed
/// server) whose place reaches the thread's work. Any other, there or not,
/// reads as not there.
fn reached(ctx: &Ctx, thread: &Thread, node: &NodeId) -> R<Node> {
    let missing = || no(Rejected::NotFound { row: RowRef::new(RowKind::Node, node.as_str()) });
    let Some(row) = ctx.get::<Node>(node.as_str())? else {
        return missing();
    };
    if !row.is_machine() {
        return missing();
    }
    let places = ctx.list::<Place>("1", &[])?;
    let reaching = super::reach::reaching(ctx, thread)?;
    if !pill_proto::targets::machine_reaches(&[], &places, node, Some(&row), false, &reaching) {
        return missing();
    }
    Ok(row)
}

/// The caller's own thread, when a thread calls.
fn caller_row(ctx: &Ctx) -> R<Option<Thread>> {
    match &ctx.actor {
        Actor::Thread { thread } => ctx.get::<Thread>(thread.as_str()),
        _ => Ok(None),
    }
}

/// What is done on another machine, for a refusal's words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Exec {
    /// A command run there (`job.start` with `node`).
    Command,
    /// A thread started there, or moved onto it.
    Thread,
}

impl Exec {
    fn refused(self, who: &str) -> String {
        match self {
            Exec::Command => format!("{who} runs no commands on other machines"),
            Exec::Thread => format!("{who} starts and moves no threads on other machines"),
        }
    }
}

/// The walls between `caller` and work on `dest`, for `target` (the thread
/// it is for, or the one moved; none for one being made), and what lets it
/// there now: the one gate every way onto another machine meets, in the
/// order the module says. The machine, or the first refusal.
pub(crate) fn check_exec_target(ctx: &Ctx, caller: &Thread, target: Option<&Thread>, dest: &NodeId, exec: Exec) -> R<Node> {
    let row = exec_walls(ctx, caller, target, dest, exec)?;
    takes_exec(&row)?;
    Ok(row)
}

/// Why a thread whose last turn ran in its Isolated VM puts no thread on a
/// machine, the VM's own included, though it is set to run elsewhere since:
/// what may be left of that turn still calls the hub as it
/// (`containment::left_in_vm`).
const LEFT_MOVES_NOTHING: &str = "This thread's last turn ran in its Isolated VM: until its next turn starts outside that VM, it starts and moves no threads on any machine outside it";

/// The walls of [`check_exec_target`] that no machine's name tells apart: an
/// Isolated VM, a contact's conversation or a thread that only reads. The
/// same for a machine named and for whichever the hub picks.
///
/// A thread left in a VM (`containment::left_in_vm`) runs no command and moves
/// no thread, itself included, and none is run for it. Another on the bare
/// machine may still move it: only a turn placed outside lets go of it, and
/// that is where such a move leads. A helper in the VM of the thread it helps
/// (`containment::helps_in_vm`) is held the same.
fn caller_walls(ctx: &Ctx, caller: &Thread, target: Option<&Thread>, exec: Exec) -> R<()> {
    let target = target.filter(|t| t.id != caller.id);
    for row in std::iter::once(caller).chain(target) {
        if super::targets::in_isolated_vm(ctx, row)? {
            return not_allowed(if exec == Exec::Command { super::job::ISOLATED } else { super::targets::VM_CONFINED });
        }
    }
    for row in std::iter::once(caller).chain(target.filter(|_| exec == Exec::Command)) {
        if super::targets::helps_in_vm(ctx, row)? {
            return not_allowed(if exec == Exec::Command { super::job::HELPS_IN_VM } else { super::targets::VM_CONFINED });
        }
        if super::containment::left_in_vm(row) {
            return not_allowed(if exec == Exec::Command { super::job::LEFT_IN_VM } else { LEFT_MOVES_NOTHING });
        }
    }
    for row in std::iter::once(caller).chain(target) {
        if row.contact_conversation() {
            return not_allowed(exec.refused("A contact's conversation"));
        }
    }
    // A thread that only reads puts no work elsewhere itself. Another may
    // start or move one there; a command is run for none.
    for row in std::iter::once(caller).chain(target.filter(|_| exec == Exec::Command)) {
        if super::ask::reads_only(ctx, &row.id)? {
            return not_allowed(exec.refused("A thread that only reads"));
        }
    }
    Ok(())
}

/// The walls of [`check_exec_target`] alone: [`caller_walls`], and the
/// machine's reach.
fn exec_walls(ctx: &Ctx, caller: &Thread, target: Option<&Thread>, dest: &NodeId, exec: Exec) -> R<Node> {
    caller_walls(ctx, caller, target, exec)?;
    // Reached by the caller, and by the thread it is for: any other
    // machine, there or not, is not told of.
    if let Some(target) = target.filter(|t| t.id != caller.id) {
        reached(ctx, target, dest)?;
    }
    reached(ctx, caller, dest)
}

/// Whether a machine takes work from other places now: the member has not
/// turned it off there, and it is neither paused nor off (a command would
/// only wait, or be sent where nothing runs it).
fn takes_exec(row: &Node) -> R<()> {
    if !row.remote_commands {
        return not_allowed(off_refusal(row));
    }
    if !row.state.takes_work() {
        return not_allowed(format!("{} is paused or off: it takes no commands until it is running again", row.name));
    }
    Ok(())
}

/// The machine a job runs on when it is a remote command, checked: none
/// for a job in a sandbox, or on its thread's own machine. Its fields are
/// checked first (`folder`, and neither with `sandbox`); then the walls in
/// the order the module says, after `job::check` refused a thread in an
/// Isolated VM. A `node` and a `place` on another machine both named is
/// refused once the machine is found reachable. A `place` alone never
/// makes a remote command (#38916): the job runs on its thread's machine.
pub(crate) fn target(ctx: &Ctx, a: &JobStart, thread: &Thread) -> R<Option<Node>> {
    if a.sandbox.is_some() {
        return Ok(None);
    }
    let named_place = match &a.place {
        Some(place) => ctx.get::<Place>(place.as_str())?.and_then(|p| p.node),
        None => None,
    };
    let Some(node) = a.node.clone() else {
        return Ok(None);
    };
    // The node its turns run on by name (a server its project manages, a
    // provider's sandbox it lives in, too), else the machine it lives on.
    if thread.node.as_ref() == Some(&node) || home_node(ctx, thread)?.as_ref() == Some(&node) {
        if a.place.is_some() && named_place.as_ref() != Some(&node) {
            return invalid("`place` is on another machine than `node`: name one of them");
        }
        return Ok(None);
    }
    // The caller is held to the walls as much as the thread the command is
    // for: a caller in an Isolated VM starts nothing on a machine, not even
    // for a thread outside it that it answers for. With none (the member,
    // the hub), the thread it is for alone.
    let caller = caller_row(ctx)?;
    let row = exec_walls(ctx, caller.as_ref().unwrap_or(thread), Some(thread), &node, Exec::Command)?;
    if a.place.is_some() && named_place.as_ref() != Some(&node) {
        return invalid("`place` is on another machine than `node`: name one of them");
    }
    takes_exec(&row)?;
    Ok(Some(row))
}

/// Where a thread's next turn runs, as far as the record can say.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Lands {
    /// On this machine, directly.
    Machine(NodeId),
    /// On whichever machine the hub sends it to: nothing names one.
    Pool,
    /// Off every machine of the owner's: in a cloud sandbox, or isolated in
    /// a machine's VM.
    Away,
}

/// Where `thread` lands ([`Lands`]), as the hub places it: by its target,
/// its own or one it inherits, but one it inherits never moves it off the
/// machine it lives on; else by the place it is pinned to, or the one it was
/// let in at where the hub keeps it there. One it may leave while that place's
/// machine is away (`fallback::may_leave`) names no machine: the hub runs the
/// thread at another.
fn lands(ctx: &Ctx, thread: &Thread) -> R<Lands> {
    use pill_proto::targets::ExecTarget;
    let on = |node: &NodeId| -> R<Lands> { Ok(if ctx.get::<Node>(node.as_str())?.is_some_and(|n| n.sandbox.is_some() || n.agent_managed.is_some()) { Lands::Away } else { Lands::Machine(node.clone()) }) };
    let target = super::targets::placed_target(ctx, thread)?;
    if target.as_ref().is_some_and(super::targets::isolating) {
        return Ok(Lands::Away);
    }
    let pinned = pill_proto::targets::contact_pin(thread.assistant.as_ref(), thread.runs_at.as_ref()).is_some();
    if let (Some(node), None, false) = (&thread.node, &thread.target, pinned) {
        return on(node);
    }
    if let Some(ExecTarget::Node { node }) = &target {
        return on(node);
    }
    if let Some(node) = &thread.node {
        return on(node);
    }
    if let Some(place) = thread.pinned_place.as_ref().or(thread.place.as_ref()) {
        if let Some(place) = ctx.get::<Place>(place.as_str())?.filter(|p| p.kind.takes_threads()) {
            if let Some(node) = place.node.as_ref().filter(|_| !crate::fallback::may_leave(thread, &place)) {
                return on(node);
            }
        }
    }
    Ok(Lands::Pool)
}

/// Whether `thread` runs in a cloud sandbox of its own now.
pub(crate) fn in_sandbox(thread: &Thread) -> bool {
    thread.node.is_none() && (thread.sandbox_provider.is_some() || thread.turn_in_sandbox)
}

/// A thread `caller` starts (`before` none) or moves onto another machine
/// than its own, or one brought onto it from elsewhere.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Onto {
    Machine(NodeId),
    /// Any of the machines that reach it, one of them another than its
    /// starter's.
    Any,
    /// None yet: let go of where it was while no machine reaches it
    /// ([`let_loose`]), it waits for one.
    Waits,
}

/// What `caller` would put on another machine by making or moving a thread
/// that was `before` and is `after`, if anything: none for one that lands
/// where its caller runs and was not elsewhere ([`was_off`]): on another
/// machine, in a cloud sandbox, on an Agent-Managed server or in an Isolated
/// VM.
///
/// One moved to wait for a machine while none reaches it crosses as it leaves
/// where it was ([`let_loose`]): once there, nothing of its row says it came
/// from elsewhere, and whichever machine comes to reach it takes it. One
/// started so does not: it came from nowhere, and a machine reaches it later
/// only by the member's word or a move weighed then ([`stays`]). Either waits
/// on its caller's word ([`Thread::placed_by`]), so no machine that takes no
/// work from other places is sent it.
pub(crate) fn crossing(ctx: &Ctx, caller: &Thread, before: Option<&Thread>, after: &Thread) -> R<Option<Onto>> {
    // A contact's conversation's helper is held to its contact's own pin.
    if super::assistant::is_contact_thread(caller) && caller.runs_at == after.runs_at {
        return Ok(None);
    }
    let home = home_node(ctx, caller)?;
    match lands(ctx, after)? {
        Lands::Away => Ok(None),
        Lands::Machine(dest) => {
            let crosses = home.as_ref() != Some(&dest) || before.map(|before| was_off(ctx, before, &dest)).transpose()?.unwrap_or(false);
            Ok(crosses.then_some(Onto::Machine(dest)))
        }
        Lands::Pool => {
            let machines = machines_for(ctx, after)?;
            if machines.is_empty() {
                // No machine may take it yet.
                let loose = before.map(|before| let_loose(ctx, before, home.as_ref())).transpose()?.unwrap_or(false);
                return Ok(loose.then_some(Onto::Waits));
            }
            let crosses = match (&home, before) {
                // The caller's own machine alone may take it.
                (Some(home), Some(before)) if machines.iter().all(|m| m.id == *home) => was_off(ctx, before, home)?,
                (home, _) => machines.iter().any(|m| Some(&m.id) != home.as_ref()),
            };
            Ok(crosses.then_some(Onto::Any))
        }
    }
}

/// Whether a thread that stood as `before` was somewhere else than directly
/// on `machine`: in a cloud sandbox, on an Agent-Managed server or in an
/// Isolated VM ([`super::containment::kept`]), or on another machine, by where
/// it lives or by what says where it runs, a place it is pinned to too
/// ([`lands`]). Not so for one nothing named a machine for.
///
/// One that lives on `machine` ([`home_node`]) is there until a turn of it is
/// placed elsewhere, though it is set to run on another machine or in a cloud
/// sandbox next: such a move taken back brings nothing there. Only what says
/// its turn is off that machine, or was left off it, counts then
/// ([`super::containment::kept_now`], `containment::left_off_machines`), or a
/// turn let in that the hub has not said it placed ([`unsaid_off`]), whatever
/// machine its row names from the turn before. One set to run in an Isolated VM
/// next lives on none.
///
/// Its row must name `machine` itself (`Thread::node`): one with no more than a
/// place there may have run on a server it was let go of since, so it is read
/// by where it lands.
///
/// A turn its parent's harness ran on another machine leaves nothing on its row
/// once it is over, which names the machine of the last turn the hub placed: it
/// is taken to be there. Telling the two apart takes the machine of each turn,
/// which the record does not keep.
fn was_off(ctx: &Ctx, before: &Thread, machine: &NodeId) -> R<bool> {
    use super::containment;
    let home = home_node(ctx, before)?;
    let there = home.as_ref() == Some(machine);
    let lands_off = || -> R<bool> {
        Ok(match lands(ctx, before)? {
            Lands::Away => true,
            Lands::Machine(was) => was != *machine,
            Lands::Pool => false,
        })
    };
    if there && before.node.is_some() {
        return Ok(containment::kept_now(ctx, before)?.is_some() || containment::left_off_machines(before) || unsaid_off(ctx, before, machine, lands_off)?);
    }
    if (home.is_some() && !there) || in_sandbox(before) || containment::kept(ctx, before)?.is_some() {
        return Ok(true);
    }
    lands_off()
}

/// Whether a turn of `before` let in, that the hub has not said it placed
/// ([`Thread::turn_unsaid`]), may be off `machine`.
///
/// One the hub sends runs, or is about to, where the thread is set to
/// (`lands_off`). One its parent's harness runs is where that parent is
/// (`containment::beside_parent_off`), wherever the thread is set to run next,
/// and the hub may say nothing of it as long as it runs: so a parent takes back
/// a move of the helper beside it that no turn made yet.
///
/// A helper names the turn of its parent's it was asked for in
/// (`Thread::helper_of_turn`), but for one its parent waits on by name since,
/// and a message that waits may be what the hub is sending it. Where the two
/// leave open whose turn it is, it is off where either would be. With no turn
/// named and a message waiting, one let in for a message (`Thread::turn_by`
/// says whose) is the hub's, and one let in with none waiting, which came
/// since, may be either's.
///
/// Waited on by name, it is read as beside its parent where that one is now:
/// nothing is left to say that the parent has had another turn since, on
/// another machine. And one its parent asked for while a message waited already
/// is read as the hub's once it is waited on by name.
fn unsaid_off(ctx: &Ctx, before: &Thread, machine: &NodeId, lands_off: impl Fn() -> R<bool>) -> R<bool> {
    if !before.turn_unsaid {
        return Ok(false);
    }
    let helps = before.parent.as_ref().is_some_and(|p| p.parent_as == ParentAs::Helper);
    let (asked, waits) = (helps && before.helper_of_turn.is_some(), !before.queued.is_empty());
    let hubs = !asked || waits;
    let parents = asked || (helps && (!waits || before.turn_by.is_none()));
    Ok((hubs && lands_off()?) || (parents && super::containment::beside_parent_off(ctx, before, machine)?))
}

/// Whether a thread that stood as `before`, let go to wait for a machine while
/// none reaches it, was somewhere its caller, on `home`, could not have put it
/// unweighed: off that machine ([`was_off`]); or, for a caller on none,
/// anywhere at all, on a machine of the owner's (by its row, its target or the
/// place it is pinned to) as much as off every one: such a caller puts nothing
/// on any machine unweighed, and once the thread waits, whoever moves it next
/// is told nothing of where it was. One that waited already was nowhere.
///
/// So two threads on two machines may take one from the first to the second
/// unweighed, the one letting it go and the other taking it up. Accepted, as a
/// thread started there is ([`crossing`]): weighing it as it is taken up would
/// weigh every thread started to wait for a machine too.
fn let_loose(ctx: &Ctx, before: &Thread, home: Option<&NodeId>) -> R<bool> {
    match home {
        Some(home) => was_off(ctx, before, home),
        None => Ok(home_node(ctx, before)?.is_some() || in_sandbox(before) || super::containment::kept(ctx, before)?.is_some() || lands(ctx, before)? != Lands::Pool),
    }
}

/// Every place and machine of the workspace, read once for many threads.
struct Fleet {
    places: Vec<Place>,
    nodes: Vec<Node>,
}

impl Fleet {
    fn read(ctx: &Ctx) -> R<Fleet> {
        Ok(Fleet { places: ctx.list::<Place>("1", &[])?, nodes: ctx.list::<Node>("1", &[])? })
    }

    /// The machines that reach `thread`'s work.
    fn reaching(&self, ctx: &Ctx, thread: &Thread) -> R<impl Iterator<Item = &Node>> {
        let reaching = super::reach::reaching(ctx, thread)?;
        Ok(self.nodes.iter().filter(move |n| n.is_machine() && pill_proto::targets::machine_reaches(&[], &self.places, &n.id, Some(n), false, &reaching)))
    }

    /// [`machines_for`], of this fleet: those of the places the hub would pick
    /// from (`fallback::offered`), and of the thread's own, the one it is pinned
    /// to or was let in at, where that reaches its work and its role may use it
    /// still: the hub keeps it there while it can, whatever its project offers.
    /// Where one of these is on no machine of the record's, any that reaches its
    /// work: the hub lets it in there, and the runner sends it to the machine of
    /// that place's name, else to whichever is connected
    /// (`pill_hub::runner::dispatch`). Not so for one let in at a machine's place
    /// that it may still use: it is kept there, and leaves it only for another
    /// machine's (`fallback::fallbacks`), never for a place on none that its
    /// project offers too. Any that reaches its work as well where no place takes
    /// threads at all and its role names none: the hub's own node runs it then.
    fn may_take(&self, ctx: &Ctx, thread: &Thread) -> R<Vec<&Node>> {
        let role = thread.role.as_ref().map(|id| ctx.get::<Role>(id.as_str())).transpose()?.flatten();
        let confined = crate::may::confined_to(role.as_ref());
        if confined.is_none() && !self.places.iter().any(|p| p.kind.takes_threads()) {
            return Ok(self.reaching(ctx, thread)?.collect());
        }
        let project = thread.project.as_ref().map(|id| ctx.get::<Project>(id.as_str())).transpose()?.flatten();
        let reaching = super::reach::reaching(ctx, thread)?;
        let mut places = crate::fallback::offered(&self.places, &reaching, project.as_ref(), role.as_ref());
        let own = self.places.iter().filter(|p| p.kind.takes_threads() && p.node.is_none() && [&thread.pinned_place, &thread.place].into_iter().flatten().any(|id| *id == p.id));
        let usable = |p: &&Place| reaching.covers(&p.reach) && confined.is_none_or(|only| only.contains(&p.id));
        // One whose machine was revoked keeps it no longer (`hub::try_start_in`).
        let at = self.may_leave(thread).filter(usable).filter(|p| self.nodes.iter().any(|n| n.is_machine() && p.node.as_ref() == Some(&n.id)));
        places.extend(at.into_iter().chain(own.filter(usable)));
        if at.is_none() && places.iter().any(|p| p.node.is_none()) {
            return Ok(self.reaching(ctx, thread)?.collect());
        }
        Ok(self.nodes.iter().filter(|n| n.is_machine() && places.iter().any(|p| p.node.as_ref() == Some(&n.id))).collect())
    }

    /// The place `thread` was let in at, where the hub may run it at another
    /// (`fallback::may_leave`).
    fn may_leave(&self, thread: &Thread) -> Option<&Place> {
        let at = thread.place.as_ref()?;
        self.places.iter().find(|p| p.id == *at && p.kind.takes_threads() && crate::fallback::may_leave(thread, p))
    }
}

/// The machines `thread` may be sent to when nothing names one: each of a place
/// that reaches its work, that its project offers (where it offers any that
/// does) and that its role may use, or any that reaches its work where such a
/// place is on no machine and it is kept at no machine's ([`Fleet::may_take`]).
/// One the member paused or turned off counts: the thread may be placed there
/// once he resumes it, and no wall is weighed again then
/// (`pill_hub::targets::exec_withheld` looks only at its remote commands).
fn machines_for(ctx: &Ctx, thread: &Thread) -> R<Vec<Node>> {
    Ok(Fleet::read(ctx)?.may_take(ctx, thread)?.into_iter().cloned().collect())
}

/// Holds a thread the calling thread starts (`before` none) or moves to the
/// gate of its new machine ([`check_exec_target`]), as the thread would be
/// after: refused before anything of it stands (the step is undone whole).
/// Nothing to hold for the member, the hub, a routine, or a thread that
/// lands where its caller is. One with nothing to name its machine is
/// refused when every machine it could be sent to is another's with its
/// remote commands off; else the hub sends it only to one that takes it
/// (`pill_hub::targets::exec_withheld`), and it waits while that one is
/// paused or off. A caller held to an Isolated VM puts one on no machine at
/// all ([`held_in_vm`]).
pub(crate) fn check_move(ctx: &Ctx, before: Option<&Thread>, after: &Thread) -> R<()> {
    let Some(caller) = caller_row(ctx)? else { return Ok(()) };
    held_in_vm(ctx, &caller, after)?;
    match crossing(ctx, &caller, before, after)? {
        None => Ok(()),
        Some(Onto::Machine(dest)) => check_exec_target(ctx, &caller, before, &dest, Exec::Thread).map(|_| ()),
        Some(Onto::Any | Onto::Waits) => {
            caller_walls(ctx, &caller, before, Exec::Thread)?;
            some_machine_on(ctx, Some(&caller), after)
        }
    }
}

/// Refused where `caller` is held to an Isolated VM (`targets::caller_in_vm`)
/// and `after` would land on a machine, or wherever the hub sends it: the VM's
/// own machine too, which is the caller's own by its row, so no crossing says
/// so, and with no machine reaching `after` yet. One only left there by its
/// last turn (`containment::left_in_vm`) is told that; any other, that it is in
/// one.
fn held_in_vm(ctx: &Ctx, caller: &Thread, after: &Thread) -> R<()> {
    if !super::targets::caller_in_vm(ctx, caller)? || lands(ctx, after)? == Lands::Away {
        return Ok(());
    }
    let only_left = super::containment::left_in_vm(caller) && !super::targets::in_isolated_vm(ctx, caller)? && !super::targets::helps_in_vm(ctx, caller)?;
    not_allowed(if only_left { LEFT_MOVES_NOTHING } else { super::targets::VM_CONFINED })
}

/// Where a thread may run from now on: where it lands, and the machines that
/// may take it there (none where it lands off every one of the owner's, or on
/// one that does not reach its work). One paused or off counts: it may take
/// the thread later. `at` is the machine of the place it was let in at, where
/// the hub may run it at another: it is there until that one is away or no
/// longer may take it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Stands {
    lands: Lands,
    on: BTreeSet<NodeId>,
    at: Option<NodeId>,
}

impl Stands {
    fn of(ctx: &Ctx, fleet: &Fleet, thread: &Thread) -> R<Stands> {
        let lands = lands(ctx, thread)?;
        let on = match &lands {
            Lands::Away => BTreeSet::new(),
            Lands::Machine(node) => fleet.reaching(ctx, thread)?.filter(|n| n.id == *node).map(|n| n.id.clone()).collect(),
            Lands::Pool => fleet.may_take(ctx, thread)?.into_iter().map(|n| n.id.clone()).collect(),
        };
        let at = match &lands {
            Lands::Pool => fleet.may_leave(thread).and_then(|p| p.node.clone()).filter(|node| on.contains(node)),
            _ => None,
        };
        Ok(Stands { lands, on, at })
    }

    /// Whether one that stood so and stands as `now` goes on where it was: it
    /// lands the same, no machine may take it that might not before, and the one
    /// it was at still may: else it goes from there to another.
    fn holds(&self, now: &Stands) -> bool {
        self.lands == now.lands && now.on.is_subset(&self.on) && self.at.as_ref().is_none_or(|at| now.on.contains(at))
    }
}

/// Whether a thread moved between projects goes on where it was: what it
/// inherits there names the same machine, or none as before, no machine may
/// take it there that might not before, and the one of the place it was let in
/// at still may ([`Stands`]). Such a move puts nothing on another machine.
pub(crate) fn stays(ctx: &Ctx, before: &Thread, after: &Thread) -> R<bool> {
    let fleet = Fleet::read(ctx)?;
    Ok(Stands::of(ctx, &fleet, before)?.holds(&Stands::of(ctx, &fleet, after)?))
}

/// Whether a thread unpinned (`before`, and `after` with no pin) goes on where
/// it was: it had no pin, or the machine it lives on, its target, or the place
/// it was let in at, where that is one the hub never leaves, says where it runs
/// all the same ([`stays`]). Not one let in at the place made for a machine as
/// it was paired: with that machine away, the hub runs an unpinned one at
/// another ([`lands`]). Nor one pinned to a place on no machine of the
/// record's: its pin alone kept it there, though it lands on none that could be
/// named before or after.
///
/// One that stays is no move, so nothing of it is asked of the member
/// (`setting::exec_by_thread`), and it is there on the word it was before. It
/// is held to the walls of the machine it stays on all the same
/// (`run::thread_pin_place`).
pub(crate) fn stays_unpinned(ctx: &Ctx, before: &Thread, after: &Thread) -> R<bool> {
    Ok(before.pinned_place.is_none() || (lands(ctx, before)? != Lands::Pool && stays(ctx, before, after)?))
}

/// Holds a thread the calling thread moves into another project, where that
/// puts it on another machine than the caller's, to the walls every such
/// move meets ([`caller_walls`]: a thread that only reads moves none there),
/// then to the machine it inherits there taking work from other places, as a
/// task's worker is ([`check_start`]): the project's own setting, so nothing
/// of it is told to a caller whose work it does not reach. Nothing to hold
/// for the member, the hub, or one that goes on where it was ([`stays`]).
/// Weighed again once the move is done, where it let go of what the thread
/// was bound to (`run::thread_move`); the threads under it are weighed then
/// too ([`Helpers::check`]).
pub(crate) fn check_project_move(ctx: &Ctx, before: &Thread, after: &Thread) -> R<()> {
    let Some(caller) = caller_row(ctx)? else { return Ok(()) };
    if stays(ctx, before, after)? {
        return Ok(());
    }
    weigh_moved(ctx, &caller, before, after)
}

/// The walls [`check_project_move`] holds one that does not stay to: a caller
/// held to an Isolated VM moves none out of one ([`held_in_vm`]), and one
/// brought onto the caller's own machine from elsewhere ([`crossing`]) meets
/// them as one put on another does.
fn weigh_moved(ctx: &Ctx, caller: &Thread, before: &Thread, after: &Thread) -> R<()> {
    held_in_vm(ctx, caller, after)?;
    if elsewhere(ctx, Some(caller), after)? || crossing(ctx, caller, Some(before), after)?.is_some() {
        caller_walls(ctx, caller, Some(before), Exec::Thread)?;
    }
    takes_it_there(ctx, Some(caller), after).map(|_| ())
}

/// The threads under one the calling thread moves into another project, each as
/// it stood before the move. They keep their own project, but every parent's
/// narrows what reaches a thread, so the move may bring one a machine it could
/// not run on, and it frees one at rest from an Agent-Managed server or a place
/// that no longer takes its work.
///
/// One archived by hand is not among them: only the member brings it back. One
/// the hub settled by itself is (`run::settled_by_hub`): a message or a new
/// task brings it back with no wall weighed, by when nothing says who moved it.
///
/// Read before the moved thread's row is written: after, a helper's reach is
/// read through its parent's new project whichever row of its own is asked
/// about, and it would always seem to stay.
pub(crate) struct Helpers {
    /// The caller, as it was then: it may be the one moved, or under it.
    by: Option<Thread>,
    each: Vec<(Thread, Stands)>,
}

impl Helpers {
    /// Those under `moved`; none where no thread calls: the member and the
    /// hub are held to nothing here.
    pub(crate) fn under(ctx: &Ctx, moved: &ThreadId) -> R<Helpers> {
        let Some(by) = caller_row(ctx)? else { return Ok(Helpers { by: None, each: Vec::new() }) };
        let fleet = Fleet::read(ctx)?;
        let mut each = Vec::new();
        for id in super::reach::threads_under(ctx, moved)? {
            if id == *moved {
                continue;
            }
            let Some(row) = ctx.get::<Thread>(id.as_str())? else { continue };
            if row.state == ThreadState::Archived && !super::run::settled_by_hub(ctx, &id)? {
                continue;
            }
            let stood = Stands::of(ctx, &fleet, &row)?;
            each.push((row, stood));
        }
        Ok(Helpers { by: Some(by), each })
    }

    /// The move done, all it let go of let go: holds each that may run now
    /// where it could not to the walls the moved thread is held to
    /// ([`check_project_move`]), the whole move refused where one does not
    /// pass. Each of those, and each freed from what it was bound to, is
    /// where it is on the caller's word from now ([`Thread::placed_by`]), so
    /// no machine that takes no work from other places is sent it later
    /// (`pill_hub::targets::exec_withheld`). One archived by hand, or that
    /// goes on where it was, is left as it is.
    pub(crate) fn check(&self, ctx: &mut Ctx) -> R<()> {
        let Some(by) = &self.by else { return Ok(()) };
        if self.each.is_empty() {
            return Ok(());
        }
        let fleet = Fleet::read(ctx)?;
        for (before, stood) in &self.each {
            let Some(mut now) = ctx.get::<Thread>(before.id.as_str())? else { continue };
            let stays = stood.holds(&Stands::of(ctx, &fleet, &now)?);
            if stays && bound_to(before) == bound_to(&now) {
                continue;
            }
            if !stays {
                weigh_moved(ctx, by, before, &now)?;
            }
            super::run::placed_by_caller(ctx, &mut now);
            ctx.put(&mut now)?;
        }
        Ok(())
    }

    /// Those the move done would put on another machine ([`crossing`]), each
    /// as it was before, and where: what is asked of the member first where
    /// the caller's approvals ask everything (`setting::exec_by_thread`).
    pub(crate) fn crossing(&self, ctx: &Ctx) -> R<Vec<(Thread, Onto)>> {
        let mut out = Vec::new();
        let Some(by) = &self.by else { return Ok(out) };
        if self.each.is_empty() {
            return Ok(out);
        }
        let fleet = Fleet::read(ctx)?;
        for (before, stood) in &self.each {
            let Some(now) = ctx.get::<Thread>(before.id.as_str())? else { continue };
            if stood.holds(&Stands::of(ctx, &fleet, &now)?) {
                continue;
            }
            if let Some(onto) = crossing(ctx, by, Some(before), &now)? {
                out.push((before.clone(), onto));
            }
        }
        Ok(out)
    }
}

/// What says where a thread runs that a move may let go of: the machine it
/// lives on, its own target, its place and the one it is pinned to.
pub(crate) fn bound_to(row: &Thread) -> (&Option<NodeId>, &Option<pill_proto::targets::ExecTarget>, &Option<PlaceId>, &Option<PlaceId>) {
    (&row.node, &row.target, &row.place, &row.pinned_place)
}

/// Whether `after` lands on another machine than `caller`'s (none: a caller
/// gone, from elsewhere), or may be sent to one.
fn elsewhere(ctx: &Ctx, caller: Option<&Thread>, after: &Thread) -> R<bool> {
    let home = caller.map(|caller| home_node(ctx, caller)).transpose()?.flatten();
    Ok(match lands(ctx, after)? {
        Lands::Away => false,
        Lands::Machine(dest) => home.as_ref() != Some(&dest),
        Lands::Pool => machines_for(ctx, after)?.iter().any(|m| Some(&m.id) != home.as_ref()),
    })
}

/// Refused where `after` lands on another machine than `caller`'s
/// ([`elsewhere`]) that takes no work from other places. Whether it lands on
/// another machine at all.
fn takes_it_there(ctx: &Ctx, caller: Option<&Thread>, after: &Thread) -> R<bool> {
    if !elsewhere(ctx, caller, after)? {
        return Ok(false);
    }
    match lands(ctx, after)? {
        Lands::Away => Ok(false),
        Lands::Machine(dest) => match ctx.get::<Node>(dest.as_str())?.is_some_and(|row| !row.remote_commands) {
            true => not_allowed(off_words(ctx, caller, &[dest])),
            false => Ok(true),
        },
        Lands::Pool => some_machine_on(ctx, caller, after).map(|()| true),
    }
}

/// Refused where every machine `after` could be sent to is another's than
/// `caller`'s (none: a caller gone, from elsewhere) and takes no work from
/// other places. One that takes it, but is paused or off now, does not
/// refuse it: the thread waits for it. So it does where no machine reaches it
/// yet.
fn some_machine_on(ctx: &Ctx, caller: Option<&Thread>, after: &Thread) -> R<()> {
    let home = caller.map(|caller| home_node(ctx, caller)).transpose()?.flatten();
    let machines = machines_for(ctx, after)?;
    if machines.is_empty() || machines.iter().any(|m| m.remote_commands || Some(&m.id) == home.as_ref()) {
        return Ok(());
    }
    not_allowed(off_words(ctx, caller, &machines.into_iter().map(|m| m.id).collect::<Vec<_>>()))
}

/// Why nothing is started on `machines`, each turned off to work from other
/// places: naming the first the caller's work reaches, else none.
fn off_words(ctx: &Ctx, caller: Option<&Thread>, machines: &[NodeId]) -> String {
    let named = caller.and_then(|caller| machines.iter().find_map(|id| reached(ctx, caller, id).ok()));
    named.as_ref().map_or_else(|| ALL_OFF.to_owned(), off_refusal)
}

/// Why a thread is not started where every machine it could run on takes no
/// work from other places, said naming none.
const ALL_OFF: &str = "Remote commands are off on every machine it could run on: ask the member to turn them on, in Places";

/// [`check_move`] for a discussion a thread opens with a project's Hive:
/// a message to it, whose Hive runs where its project says, not work of the
/// caller's own (one opened from an Isolated VM too, `docs/microvm.md`).
/// Held only to the machine taking work from other places, named only to a
/// caller whose work it reaches.
pub(crate) fn check_discussion(ctx: &Ctx, after: &Thread) -> R<()> {
    let Some(caller) = caller_row(ctx)? else { return Ok(()) };
    match crossing(ctx, &caller, None, after)? {
        Some(Onto::Machine(dest)) => match ctx.get::<Node>(dest.as_str())? {
            Some(row) if !row.remote_commands => not_allowed(off_words(ctx, Some(&caller), &[dest])),
            _ => Ok(()),
        },
        Some(Onto::Any | Onto::Waits) => some_machine_on(ctx, Some(&caller), after),
        None => Ok(()),
    }
}

/// A machine a thread names for a task it files or dispatches
/// (`node:<machine>`), held to the same gate when it is not its own: the
/// worker the hub starts there is work it puts there. A task asks nothing of
/// the member, so a thread whose approvals ask everything names none. Nor does
/// one held to an Isolated VM (`targets::caller_in_vm`), its own machine
/// neither.
pub(crate) fn check_task_machine(ctx: &Ctx, by: &Thread, dest: &NodeId) -> R<()> {
    if super::targets::caller_in_vm(ctx, by)? {
        return not_allowed(super::targets::VM_CONFINED);
    }
    if home_node(ctx, by)?.as_ref() == Some(dest) {
        return Ok(());
    }
    check_exec_target(ctx, by, None, dest, Exec::Thread)?;
    if asks_everything(ctx, by)? {
        return not_allowed(TASK_ASKS);
    }
    Ok(())
}

/// Why a task's worker is not started on a machine while the thread whose word
/// it is is held to an Isolated VM ([`check_start`]): in one, set to run in one,
/// or left in one.
const LEFT_TASK: &str = "the thread that placed this task is held to an Isolated VM: until a turn of it starts outside one, no task it placed starts directly on a machine";

/// What a thread whose approvals ask everything is told when a task it
/// files, hands on or dispatches would run on another machine.
const TASK_ASKS: &str = "this task would run on another machine, and approvals here ask the member before that: start its worker with `thread_create` (with `claim_item`), which asks him, or leave the machine out";

/// [`TASK_ASKS`], where nothing keeps the task's worker on one machine: a place
/// the task only needs does not (`fallback::may_leave`), though it may be on the
/// filer's own.
const TASK_MAY_LEAVE: &str = "this task could run on another machine, and approvals here ask the member before that: start its worker with `thread_create` (with `claim_item`), which asks him, or, for one that can run on your own machine, name that machine's place as its `place`";

/// A place a thread names for a task (its `place`, or one it `needs`): one
/// its work reaches, any other reading as not there; and, where the task's
/// worker would run on that place's machine (`target`: the task's own, which
/// wins over a place's), that machine held to [`check_task_machine`].
/// Nothing to hold for the member or the hub.
fn check_named_place(ctx: &Ctx, place: &PlaceId, target: Option<&pill_proto::targets::ExecTarget>) -> R<()> {
    place_reached(ctx, place)?;
    let Some(by) = caller_row(ctx)? else { return Ok(()) };
    if target.is_some() {
        return Ok(());
    }
    match machine_at(ctx, place)? {
        Some(node) => check_task_machine(ctx, &by, &node),
        None => Ok(()),
    }
}

/// The machine a task that must run at `place` could run on, if it is one's.
fn machine_at(ctx: &Ctx, place: &PlaceId) -> R<Option<NodeId>> {
    let Some(node) = ctx.get::<Place>(place.as_str())?.filter(|p| p.kind.takes_threads()).and_then(|p| p.node) else { return Ok(None) };
    Ok(ctx.get::<Node>(node.as_str())?.is_some_and(|row| row.is_machine()).then_some(node))
}

/// [`check_named_place`], for a task filed already: a place added to `item`, or
/// one it is handed on with, for a worker in `role`. Nothing written then pins
/// it to a VM, as filing it would: a thread in an Isolated VM names a machine's
/// place only where that worker runs in an Isolated VM all the same
/// (`targets::work_held_to_vm`), by `target`, the role's, the project's or the
/// workspace's. One only left in a VM, or that helps a thread in one, names no
/// machine's, whatever `target` is.
pub(crate) fn check_task_place(ctx: &Ctx, item: &Item, role: Option<&RoleId>, place: &PlaceId, target: Option<&pill_proto::targets::ExecTarget>) -> R<()> {
    if let Some(by) = caller_row(ctx)? {
        if super::targets::caller_in_vm(ctx, &by)? {
            place_reached(ctx, place)?;
            if machine_at(ctx, place)?.is_none() {
                return Ok(());
            }
            if !super::targets::in_isolated_vm(ctx, &by)? {
                return not_allowed(super::targets::VM_CONFINED);
            }
            let runs = super::targets::place_target(ctx, item.project.as_ref(), role, Some(place), target)?;
            return super::targets::work_held_to_vm(ctx, item.project.as_ref(), role, runs.as_ref());
        }
    }
    check_named_place(ctx, place, target)
}

/// [`check_named_place`], for a task being filed (`item.file`): one a thread in
/// an Isolated VM files is pinned to a VM as it is written, wherever the place
/// is (`targets::confine_work`), so any place its work reaches may be named.
/// One only left in a VM, or that helps a thread in one, names no machine's.
pub(crate) fn check_filed_place(ctx: &Ctx, place: &PlaceId, target: Option<&pill_proto::targets::ExecTarget>) -> R<()> {
    if let Some(by) = caller_row(ctx)? {
        if super::targets::in_isolated_vm(ctx, &by)? {
            return place_reached(ctx, place);
        }
    }
    check_named_place(ctx, place, target)
}

/// Refuses a calling thread a place on a machine its work does not reach, as
/// one that is not there: before anything says its name, its state or what
/// it takes. A place on no machine is left to `setting::reach_seen`.
pub(crate) fn place_reached(ctx: &Ctx, place: &PlaceId) -> R<()> {
    let Actor::Thread { thread } = &ctx.actor else { return Ok(()) };
    let missing = || no(Rejected::NotFound { row: RowRef::new(RowKind::Place, place.as_str()) });
    let (Some(by), Some(found)) = (ctx.get::<Thread>(thread.as_str())?, ctx.get::<Place>(place.as_str())?) else { return missing() };
    if found.node.is_some() && !super::reach::reaching(ctx, &by)?.covers(&found.reach) {
        return missing();
    }
    Ok(())
}

/// Whether the caller may be told of the machine `target` names (or its
/// Isolated VM): the member and the hub of any, a thread of one its work
/// reaches, or that it runs on. One it may not reads as one that is not
/// there, whatever else is wrong with it.
pub(crate) fn told_of(ctx: &Ctx, target: &pill_proto::targets::ExecTarget) -> R<bool> {
    let (Actor::Thread { thread }, Some(node)) = (&ctx.actor, target.node()) else { return Ok(true) };
    let (Some(by), Some(row)) = (ctx.get::<Thread>(thread.as_str())?, ctx.get::<Node>(node.as_str())?) else { return Ok(false) };
    if by.node.as_ref() == Some(node) {
        return Ok(true);
    }
    if row.revoked || row.sandbox.is_some() {
        return Ok(false);
    }
    let places = ctx.list::<Place>("1", &[])?;
    Ok(pill_proto::targets::machine_reaches(&[], &places, node, Some(&row), target.isolated(), &super::reach::reaching(ctx, &by)?))
}

/// Holds a worker the hub started on a task to where the thread `by` may put
/// work: whoever filed the task, handed it on or dispatched it
/// (`Item::placed_by`). Refused, the start undone whole, where it lands on
/// another machine than that thread's that takes no work from other places,
/// or on any other machine where that thread's approvals ask everything
/// first: a start asks nothing of the member. A thread that is gone is read
/// as one from elsewhere. One held to an Isolated VM (`targets::caller_in_vm`)
/// starts none on any machine, however the task came to be its word
/// (reclaimed, or given a place it needs, as well as filed or handed on). What
/// it names was held to its reach as it was named ([`check_task_machine`],
/// [`check_task_place`]); what the project sets is the member's.
pub(crate) fn check_start(ctx: &Ctx, by: &ThreadId, worker: &Thread) -> R<()> {
    let from = ctx.get::<Thread>(by.as_str())?;
    if let Some(from) = &from {
        if super::targets::caller_in_vm(ctx, from)? && lands(ctx, worker)? != Lands::Away {
            return not_allowed(LEFT_TASK);
        }
    }
    if !takes_it_there(ctx, from.as_ref(), worker)? {
        return Ok(());
    }
    let asks = match &from {
        Some(from) => asks_everything(ctx, from)?,
        None => ctx.get::<Workspace>(WORKSPACE_KEY)?.is_some_and(|w| w.asks_first == AsksFirst::Everything),
    };
    if asks {
        return not_allowed(if lands(ctx, worker)? == Lands::Pool { TASK_MAY_LEAVE } else { TASK_ASKS });
    }
    Ok(())
}

/// Whether `thread`'s approvals (its role's, else System > Approvals) ask
/// before everything: work on another machine is then asked of the member
/// each time, before it is done.
pub(crate) fn asks_everything(ctx: &Ctx, thread: &Thread) -> R<bool> {
    Ok(super::direct::asks_first(ctx, thread)? == AsksFirst::Everything)
}

/// Whether a command may put a thread on another machine: what a thread
/// whose approvals ask everything is asked for first, where it would
/// (`setting::exec_by_thread`). One unpinned too: it goes wherever the hub
/// sends it from then, unless it stays where it is ([`stays_unpinned`]).
pub(crate) fn moves_threads(command: &Command) -> bool {
    match command {
        Command::ThreadCreate(_) | Command::ThreadSetTarget(_) | Command::DiscussionCreate(_) | Command::ThreadMove(_) | Command::ThreadPinPlace(_) => true,
        Command::ThreadHandoff(a) => a.place.is_some(),
        _ => false,
    }
}

/// The thread a command of [`moves_threads`] moves: none for one it makes.
pub(crate) fn moved_thread(command: &Command) -> Option<&ThreadId> {
    match command {
        Command::ThreadSetTarget(a) => Some(&a.thread),
        Command::ThreadPinPlace(a) => Some(&a.thread),
        Command::ThreadHandoff(a) => Some(&a.thread),
        Command::ThreadMove(a) => Some(&a.thread),
        _ => None,
    }
}

/// Keeps a machine the member turned remote commands off on as off, on a
/// record written before that was always said: such a row says nothing,
/// which reads as on now, while its last `node.remote_commands_set` says he
/// turned it off. One whose history was let go of since it was made
/// (`retention`), with no such event left, may have been turned off: it is
/// kept off, for the member to turn on. Every other row is left as it was
/// written, and reads as on: how it was paired, and each time it was turned
/// on or off, are never let go of from here on ([`crate::HISTORY_KEPT`]), so
/// this changes nothing after the first time.
pub(crate) fn keep_said_off(conn: &rusqlite::Connection) -> rusqlite::Result<()> {
    let table = crate::schema::table(RowKind::Node);
    conn.execute(
        &format!(
            "UPDATE {table} SET body = json_set(body, '$.remote_commands', json('false')) \
             WHERE gone = 0 AND json_extract(body, '$.remote_commands') IS NULL \
             AND COALESCE(\
               (SELECT json_extract(e.detail, '$.enabled') FROM events e WHERE e.row_kind = ?1 AND e.row_id = {table}.id AND e.kind = ?2 ORDER BY e.seq DESC LIMIT 1), \
               EXISTS (SELECT 1 FROM events e WHERE e.row_kind = ?1 AND e.row_id = {table}.id AND e.rev <= json_extract(body, '$.created_rev'))\
             ) = 0"
        ),
        rusqlite::params![RowKind::Node.as_str(), EventKind::NodeRemoteCommandsSet.as_str()],
    )?;
    Ok(())
}

/// Sends each machine's row from before `remote_commands` was always
/// written to devices again, once, at a revision of its own. A device's
/// copy from then leaves it out, which the device reads as off, and neither
/// the default turned on nor [`keep_said_off`] moved the row's revision: a
/// device catching up was told nothing, and showed off for a machine open
/// to work. The row itself says it was sent (`Node::remote_commands_sent`),
/// so this writes nothing the next time the record opens; a build from
/// before that writes the row again drops that, and it is sent again after.
pub(crate) fn resend_said(ctx: &mut Ctx) -> R<()> {
    let unsent = ctx.list::<Node>("json_extract(body, '$.remote_commands_sent') IS NULL", &[])?;
    for mut row in unsent.into_iter().filter(Node::is_machine) {
        row.remote_commands_sent = true;
        ctx.put(&mut row)?;
        ctx.emit(EventKind::NodeRemoteCommandsResent, ctx::row_ref(&row), json!({ "enabled": row.remote_commands }));
    }
    Ok(())
}

/// Why no standing approval lets a remote command run unasked
/// ([`cover_check`]), as its ask and the thread that asked are told it:
/// fixed words, naming no routine, project, machine or compartment, so none
/// the thread may not see is ever told of by them.
pub(crate) const UNCOVERED_SECRETS: &str = "this command is given secrets, so each run requires approval";
pub(crate) const UNCOVERED_ROUTINE: &str = "this turn is running on behalf of a routine, so standing approvals for remote commands do not apply";
pub(crate) const UNCOVERED_THREAD: &str = "this thread cannot run remote commands under a standing approval";
pub(crate) const UNCOVERED_ACROSS: &str = "this thread straddles a sealed compartment or targets another project's thread, so standing approvals do not apply";
pub(crate) const UNCOVERED_LIMITS: &str = "the standing approval for remote commands on this machine is currently within its rate limit or outside its allowed window";
pub(crate) const UNCOVERED_NONE: &str = "no active standing approval covers remote commands on this machine for this scope (the member answering Always allows future commands)";

/// The standing approval that lets `caller`'s remote command on `node`
/// for `target` run unasked, or why none does: never a routine's run's, a
/// job given secrets, a contact's conversation's or one only reading, nor a
/// thread across a sealed wall; the caller and the thread it runs for read
/// their rules in the same place (one key), and an active standing
/// approval for that key holds for them now (`derive::standing_for`,
/// within its limits). The one test of it: what is said of a command asked
/// is always what held it.
pub(crate) fn cover_check(ctx: &Ctx, caller: &Thread, target: &Thread, a: &JobStart, node: &NodeId) -> R<Result<Rule, &'static str>> {
    if !a.secrets.is_empty() {
        return Ok(Err(UNCOVERED_SECRETS));
    }
    if super::routine::routine_mark(ctx, &Actor::Thread { thread: caller.id.clone() })?.is_some() {
        return Ok(Err(UNCOVERED_ROUTINE));
    }
    for row in [caller, target] {
        if row.contact_conversation() || super::ask::reads_only(ctx, &row.id)? {
            return Ok(Err(UNCOVERED_THREAD));
        }
    }
    let key = key_for_thread(ctx, node, caller)?;
    if key_parts(&key).is_some_and(|(_, segment)| segment == SEALED_SEGMENT) || key_for_thread(ctx, node, target)? != key {
        return Ok(Err(UNCOVERED_ACROSS));
    }
    let covered = derive::standing_for(ctx.conn, &caller.id, &key, None, ctx.now)?;
    if let Some(covered) = covered.into_iter().find(|c| !c.inside_gap) {
        return Ok(Ok(covered.rule));
    }
    // One of its own scope that its limits hold back now (too soon after
    // the last, or used as often as it allows), else none at all.
    Ok(Err(match derive::standing_in_scope(ctx.conn, &caller.id, &key)?.is_empty() {
        false => UNCOVERED_LIMITS,
        true => UNCOVERED_NONE,
    }))
}

/// The key an ask for `caller`'s remote command names as its gate, so
/// `always` on it makes the standing approval: none for a routine's run's
/// command, nor one given secrets (each such is asked every time).
pub(crate) fn ask_gate(ctx: &Ctx, caller: &Thread, a: &JobStart, node: &NodeId) -> R<Option<String>> {
    if !a.secrets.is_empty() || super::routine::routine_mark(ctx, &Actor::Thread { thread: caller.id.clone() })?.is_some() {
        return Ok(None);
    }
    Ok(Some(key_for_thread(ctx, node, caller)?))
}

/// Whether an ask part is a remote command asked of the member under a
/// remote command's key, on an ask the record raised: `always` on it
/// starts the command and adds the standing approval.
pub(crate) fn always_part(ask: &Ask, spec: &PartSpec) -> bool {
    ask.record_raised
        && ask.gates.is_empty()
        && ask.gate.as_deref().is_some_and(is_key)
        && matches!(spec, PartSpec::Change { of: Some(ChangeOf::Setting { command }), .. } if matches!(&**command, Command::JobStart(JobStart { sandbox: None, node: Some(_), .. })))
}

/// `node.remote_commands_configure`: the member turns a machine's remote
/// commands on or off. Only a machine of the workspace takes them; one set
/// that way already is skipped. The hub sends the node its settings again
/// on the event, so a node refuses a remote job the moment they are off.
pub(crate) fn configure(ctx: &mut Ctx, a: &NodeRemoteCommandsConfigure) -> R<Output> {
    ctx.owner("node.remote_commands_configure", "turns a machine's remote commands on or off")?;
    let mut row: Node = ctx.need(a.node.as_str())?;
    if row.revoked {
        return invalid(format!("{} is revoked", row.name));
    }
    if !row.is_machine() {
        return invalid(format!("{} is not a machine of the workspace: remote commands run only on its machines", row.name));
    }
    if row.remote_commands == a.enabled {
        return Ok(Output::Skipped { reason: "it is set that way already".into() });
    }
    row.remote_commands = a.enabled;
    ctx.put(&mut row)?;
    ctx.emit(EventKind::NodeRemoteCommandsSet, ctx::row_ref(&row), json!({ "enabled": a.enabled }));
    Ok(Output::Done)
}

/// What a thread's `node.remote_commands_configure` must be, before the
/// member is asked and again on his yes: the machine one the thread's work
/// reaches (checked first, so one it does not reach, sealed off, revoked
/// or not there reads alike as not there); never from a thread held to an
/// Isolated VM (`targets::caller_in_vm`), a contact's conversation or a thread
/// that only reads.
pub(crate) fn configure_seen(ctx: &Ctx, row: &Thread, a: &NodeRemoteCommandsConfigure) -> R<()> {
    reached(ctx, row, &a.node)?;
    // An Isolated VM's thread only: a cloud sandbox's asks, as it is the
    // one remote commands are for.
    if super::targets::caller_in_vm(ctx, row)? {
        return not_allowed("This thread runs in an Isolated VM: it asks for nothing on the machine outside it");
    }
    if row.contact_conversation() {
        return not_allowed("A contact's conversation does not ask for remote commands");
    }
    if super::ask::reads_only(ctx, &row.id)? {
        return not_allowed("A thread that only reads does not ask for remote commands");
    }
    Ok(())
}

/// The ask for a machine's remote commands, in plain words: its title,
/// which names the threads it lets start there or move there too, and what
/// it is now and would be.
pub(crate) fn configure_words(ctx: &Ctx, a: &NodeRemoteCommandsConfigure) -> R<(String, String, String)> {
    let row = ctx.get::<Node>(a.node.as_str())?;
    let name = row.as_ref().map(|n| n.name.clone()).filter(|n| !n.trim().is_empty()).unwrap_or_else(|| "a machine".into());
    let had = row.is_some_and(|n| n.remote_commands);
    let title = if a.enabled { format!("Allow remote commands and threads on {name}") } else { format!("Turn off remote commands and threads on {name}") };
    let words = |on: bool| if on { "On".to_owned() } else { "Off".to_owned() };
    Ok((title, words(had), words(a.enabled)))
}

/// A remote command's standing approval in plain words: what it covers
/// and where, never a raw id.
pub(crate) fn rule_words(ctx: &Ctx, gate: &str) -> R<Option<(String, String)>> {
    let Some((node, segment)) = key_parts(gate) else {
        return Ok(None);
    };
    let name = match NodeId::parse(node) {
        Ok(id) => ctx.get::<Node>(id.as_str())?.map(|n| n.name).filter(|n| !n.trim().is_empty()),
        Err(_) => None,
    };
    let covers = format!("running commands on {}", name.as_deref().unwrap_or("one machine"));
    let place = match segment {
        "-" => "from threads outside a project".to_owned(),
        SEALED_SEGMENT => "from no thread (it straddles a sealed wall)".to_owned(),
        project => match ctx.get::<Project>(project)?.map(|p| p.name).filter(|n| !n.trim().is_empty()) {
            Some(name) => format!("from threads in the project \u{201c}{}\u{201d}", name.trim()),
            None => "from threads in one project".to_owned(),
        },
    };
    Ok(Some((covers, place)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_says_its_machine_and_where_it_holds_and_nothing_else_reads_as_one() {
        let node = NodeId::parse("nod_01JD0000000000000000000001").unwrap();
        let project = ProjectId::parse("prj_01JD0000000000000000000002").unwrap();
        let home = key(&node, None);
        let theirs = key(&node, Some(&project));
        assert_eq!(home, format!("job.remote:{node}:-"));
        assert_eq!(key_parts(&home), Some((node.as_str(), "-")));
        assert_eq!(key_parts(&theirs), Some((node.as_str(), project.as_str())));
        assert!(is_key(&home) && is_key(&theirs));
        for other in ["outside", "job.remoteX:a:b", "job.remote", "channel.send:x:y:-"] {
            assert!(!is_key(other) || key_parts(other).is_none(), "{other}");
        }
        assert_eq!(key_parts("job.remote::-"), None);
        assert_eq!(key_parts("job.remote:nod:a:b"), None);
    }

    #[test]
    fn a_folder_is_absolute_or_under_home_and_never_odd() {
        for fine in ["/srv/app", "~", "~/code/pill", "/"] {
            assert!(folder_ok(fine).is_ok(), "{fine}");
        }
        for wrong in ["", "  ", "code/pill", "./x", "~other/x", "/a\0b", "/srv\nrm -rf ~", "/srv/\u{1b}[2Jx", "/a\tb", "/srv/\u{202E}gpj.exe", "/srv/\u{2066}x", "/srv/\u{200F}x"] {
            assert!(folder_ok(wrong).is_err(), "{wrong:?}");
        }
        for invisible in ['\u{061C}', '\u{200B}', '\u{200C}', '\u{200D}', '\u{2060}', '\u{2061}', '\u{2064}', '\u{FEFF}', '\u{00AD}', '\u{2028}', '\u{2029}', '\u{180E}', '\u{206F}', '\u{FFF9}', '\u{034F}', '\u{FE0F}', '\u{115F}', '\u{1160}', '\u{3164}', '\u{FFA0}', '\u{17B4}', '\u{17B5}', '\u{E0000}', '\u{E0041}', '\u{E0FFF}'] {
            let folder = format!("/srv/a{invisible}b");
            let why = folder_ok(&folder).expect_err(&format!("{invisible:?}"));
            assert!(why.contains("invisible"), "{why}");
        }
        // Visible non-ASCII letters stay fine.
        assert!(folder_ok("/srv/caf\u{e9}/\u{0645}\u{0634}\u{0631}\u{0648}\u{0639}").is_ok());
        assert!(folder_ok(&format!("/{}", "a".repeat(FOLDER_MOST))).is_err());
    }
}
