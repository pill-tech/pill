//! What threads' file tools reach on the workspace's machines
//! ([`FolderAccessMode`]): the workspace's word, a machine's own, a
//! project's own and a project's on one machine
//! ([`pill_proto::effective_folder_access`]). Each is the member's: a
//! thread's call asks him whatever the turn
//! (`pill_proto::hard_floor_always_asked`), and no one answers for him
//! (`pill_proto::members_own_change`).

use pill_proto::command::{JobStart, NodeSetFolderAccess, ProjectSetFolderAccess, SetFolderAccess};
use pill_proto::sandbox_jobs::JobSandbox;
use pill_proto::targets::{ExecTarget, TargetKind};
use pill_proto::{effective_folder_access, path_within, Command, EventKind, FolderAccessMode, Node, NodeId, Output, Project, ProjectId, ProjectMachineFolderAccess, ProjectSettings, Place, Rejected, RowKind, RowRef, SidebarPageAllowPaths, Thread, ThreadAllowPaths, ThreadId, ThreadOrigin, Workspace, WORKSPACE_KEY};
use serde_json::json;

use crate::ctx::{self, invalid, no, not_allowed, Ctx, Stop, R};

fn already() -> R<Output> {
    Ok(Output::Skipped { reason: "it is set that way already".into() })
}

/// `workspace.set_folder_access`.
pub(crate) fn set_workspace(ctx: &mut Ctx, a: &SetFolderAccess) -> R<Output> {
    ctx.owner("workspace.set_folder_access", "says which folders threads reach on the machines")?;
    let mut row: Workspace = ctx.need(WORKSPACE_KEY)?;
    if row.folder_access == a.mode {
        return already();
    }
    row.folder_access = a.mode;
    ctx.put(&mut row)?;
    ctx.emit(EventKind::WorkspaceFolderAccessSet, ctx::row_ref(&row), json!({ "mode": a.mode }));
    Ok(Output::Done)
}

/// `node.set_folder_access`: only a machine of the workspace's has one, as
/// remote commands do. A cloud sandbox and an Agent-Managed server are the
/// agents' own.
pub(crate) fn set_node(ctx: &mut Ctx, a: &NodeSetFolderAccess) -> R<Output> {
    ctx.owner("node.set_folder_access", "says which folders threads reach on a machine")?;
    let mut row: Node = ctx.need(a.node.as_str())?;
    if row.revoked {
        return invalid(format!("{} is revoked", row.name));
    }
    if !row.is_machine() {
        return invalid(format!("{} is not a machine of the workspace: folder access is set only on its machines", row.name));
    }
    if row.folder_access == a.mode {
        return already();
    }
    row.folder_access = a.mode;
    ctx.put(&mut row)?;
    ctx.emit(EventKind::NodeFolderAccessSet, ctx::row_ref(&row), json!({ "mode": a.mode }));
    Ok(Output::Done)
}

/// `project.set_folder_access`: the project's own, or with `node` its own
/// on that machine, kept by machine, each once.
pub(crate) fn set_project(ctx: &mut Ctx, a: &ProjectSetFolderAccess) -> R<Output> {
    ctx.member("project.set_folder_access")?;
    let mut row: Project = ctx.need(a.project.as_str())?;
    match &a.node {
        None => {
            if row.settings.folder_access == a.mode {
                return already();
            }
            row.settings.folder_access = a.mode;
        }
        Some(node) => {
            let had = row.settings.folder_access_machines.clone();
            machine_ok(ctx, &had, node, None)?;
            let mut now: Vec<ProjectMachineFolderAccess> = had.iter().filter(|own| &own.node != node).cloned().collect();
            now.extend(a.mode.map(|mode| ProjectMachineFolderAccess { node: node.clone(), mode }));
            now.sort_by(|a, b| a.node.as_str().cmp(b.node.as_str()));
            if now == had {
                return already();
            }
            row.settings.folder_access_machines = now;
        }
    }
    ctx.put(&mut row)?;
    ctx.emit(EventKind::ProjectFolderAccessSet, ctx::row_ref(&row), json!({ "node": a.node, "mode": a.mode }));
    Ok(Output::Done)
}

/// Whether a project's folder access may name `node`: one of the
/// workspace's machines, or one it is told apart on already (so one revoked
/// since may be cleared), as `project::sent_folder_machines_ok` holds a
/// folder's. For a thread's call (`asker`) also one its work reaches,
/// whatever the project holds: one it does not reach, sealed off, revoked
/// or not there is refused in the same words, so no thread learns of a
/// machine it may not see.
fn machine_ok(ctx: &Ctx, had: &[ProjectMachineFolderAccess], node: &NodeId, asker: Option<&Thread>) -> R<()> {
    let refused = || invalid("that machine is not one of the workspace's: name another, or none for every machine");
    let machine = ctx.get::<Node>(node.as_str())?.is_some_and(|node| node.is_machine());
    let Some(row) = asker else {
        return if machine || had.iter().any(|own| &own.node == node) { Ok(()) } else { refused() };
    };
    if !machine {
        return refused();
    }
    match super::targets::check_for_thread(ctx, &ExecTarget::Node { node: node.clone() }, row) {
        Ok(()) => Ok(()),
        Err(Stop::No(_)) => refused(),
        Err(other) => Err(other),
    }
}

/// What a thread's folder access change, or its asking for more folders
/// (`thread.allow_paths`), must be, before the member is asked and again on
/// his yes: never one held to an Isolated VM (`targets::caller_in_vm`), nor a
/// change of a contact's conversation's, and naming only a machine its work
/// reaches (checked before anything is asked, in the words of one not there).
/// Any other command: nothing to check.
pub(crate) fn seen(ctx: &Ctx, row: &Thread, command: &Command) -> R<()> {
    let grant = matches!(command, Command::ThreadAllowPaths(_) | Command::SidebarPageAllowPaths(_));
    if !grant && !matches!(command, Command::WorkspaceSetFolderAccess(_) | Command::NodeSetFolderAccess(_) | Command::ProjectSetFolderAccess(_)) {
        return Ok(());
    }
    if !grant && row.contact_conversation() {
        return not_allowed("A contact's conversation does not ask for folder access");
    }
    if super::targets::caller_in_vm(ctx, row)? {
        return not_allowed("This thread runs in an Isolated VM: it asks for nothing on the machine outside it");
    }
    let not_there = |node: &NodeId, checked: R<()>| match checked {
        Err(Stop::No(_)) => no(Rejected::NotFound { row: RowRef::new(RowKind::Node, node.as_str()) }),
        other => other,
    };
    match command {
        Command::NodeSetFolderAccess(a) => not_there(&a.node, machine_ok(ctx, &[], &a.node, Some(row))),
        // Any machine its work reaches, its project's own Agent-Managed
        // server among them.
        Command::ThreadAllowPaths(ThreadAllowPaths { node: Some(node), .. }) => {
            not_there(node, super::targets::check_for_thread(ctx, &ExecTarget::Node { node: node.clone() }, row))
        }
        Command::SidebarPageAllowPaths(SidebarPageAllowPaths { node, .. }) => {
            not_there(node, super::targets::check_for_thread(ctx, &ExecTarget::Node { node: node.clone() }, row))
        }
        Command::ProjectSetFolderAccess(ProjectSetFolderAccess { node: Some(node), .. }) => machine_ok(ctx, &[], node, Some(row)),
        _ => Ok(()),
    }
}

fn mode_words(mode: Option<FolderAccessMode>) -> String {
    mode.map_or("Inherited", FolderAccessMode::words).to_owned()
}

/// The ask for a folder access change in plain words: its title, and what
/// it is now and would be. A machine by its name, never its id.
pub(crate) fn words(ctx: &Ctx, command: &Command) -> R<Option<(String, String, String)>> {
    let named = |name: Option<String>, else_said: &str| name.map(|name| name.trim().to_owned()).filter(|name| !name.is_empty()).unwrap_or_else(|| else_said.to_owned());
    let (whose, had, wanted) = match command {
        Command::WorkspaceSetFolderAccess(a) => {
            let had = ctx.get::<Workspace>(WORKSPACE_KEY)?.map(|row| row.folder_access).unwrap_or_default();
            ("folder access on every machine".to_owned(), Some(had), Some(a.mode))
        }
        Command::NodeSetFolderAccess(a) => {
            let row = ctx.get::<Node>(a.node.as_str())?;
            let had = row.as_ref().and_then(|row| row.folder_access);
            (format!("folder access on {}", named(row.map(|row| row.name), "a machine")), had, a.mode)
        }
        Command::ProjectSetFolderAccess(a) => {
            let row = ctx.get::<Project>(a.project.as_str())?;
            let settings = row.as_ref().map(|row| &row.settings);
            let had = match &a.node {
                Some(node) => settings.and_then(|own| own.folder_access_on(node)),
                None => settings.and_then(|own| own.folder_access),
            };
            let on = match &a.node {
                Some(node) => format!(" on {}", super::project::machine_name(ctx, node)?),
                None => String::new(),
            };
            (format!("{}'s folder access{on}", named(row.map(|row| row.name), "a project")), had, a.mode)
        }
        _ => return Ok(None),
    };
    let (had, wanted) = (mode_words(had), mode_words(wanted));
    Ok(Some((format!("Change {whose} to {wanted}"), had, wanted)))
}

/// Whether `thread`, moved to project `to` (none: outside every project),
/// would reach folders on a machine of the workspace's that it is held from
/// where it is: every folder there, or one its new project sends there that
/// it was not allowed already.
pub(crate) fn widened_by_move(ctx: &Ctx, thread: &Thread, to: Option<&ProjectId>) -> R<bool> {
    let to = match to {
        Some(project) => ctx.get::<Project>(project.as_str())?.map(|project| project.settings),
        None => None,
    };
    for node in ctx.list::<Node>("1", &[])?.iter().filter(|node| node.is_machine()) {
        if !held(ctx, thread, Some(&node.id))? {
            continue;
        }
        if !held_in(ctx, to.as_ref(), Some(&node.id))? {
            return Ok(true);
        }
        let sent = to.as_ref().map(|to| pill_proto::sent_folder_paths_on_node(&to.sent.folders, Some(&node.id))).unwrap_or_default();
        if sent.is_empty() {
            continue;
        }
        let has = allowed_there(ctx, thread, &node.id)?;
        if sent.iter().any(|path| !path_within(path, &has)) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The folders `thread` may use on `node` where it is held to them: those
/// the member gave it there ([`pill_proto::folders_granted_on`]), and the
/// folder it works in where it runs on that very machine and was given it
/// ([`trusted_folder`]). The record's side of `hub::folder_access::allowed_on`,
/// by the same rules.
pub(crate) fn allowed_there(ctx: &Ctx, thread: &Thread, node: &NodeId) -> R<Vec<String>> {
    let project = match &thread.project {
        Some(project) => ctx.get::<Project>(project.as_str())?,
        None => None,
    };
    let line = seen_lineage(ctx, thread)?;
    let line: Vec<&str> = line.iter().map(String::as_str).collect();
    let mut out = pill_proto::folders_granted_on(thread, project.as_ref().map(|project| &project.settings), node, &line);
    if !in_cloud(ctx, thread)? && machine_of(ctx, thread)?.as_ref() == Some(node) {
        if let Some(folder) = trusted_folder(ctx, thread)?.filter(|folder| !out.contains(folder)) {
            out.push(folder);
        }
    }
    Ok(out)
}

/// The machine `thread` runs on, else the one its place is on: none yet for
/// one that runs anywhere.
fn machine_of(ctx: &Ctx, thread: &Thread) -> R<Option<NodeId>> {
    Ok(match (&thread.node, &thread.place) {
        (Some(node), _) => Some(node.clone()),
        (None, Some(place)) => ctx.get::<Place>(place.as_str())?.and_then(|place| place.node),
        (None, None) => None,
    })
}

/// Whether the hub places `thread` in a cloud sandbox, whatever machine its
/// row still names from before; or its turn is in one, though it was set to
/// run on a machine since ([`super::targets::turn_sandbox_target`]).
fn in_cloud(ctx: &Ctx, thread: &Thread) -> R<bool> {
    Ok(super::targets::turn_sandbox_target(thread).is_some() || super::targets::placed_target(ctx, thread)?.is_some_and(|target| target.kind() == TargetKind::Sandbox))
}

/// The threads whose folders in Pill's state `thread` may have been given
/// ([`super::item::workspace_lineage`]), but any it no longer sees across a
/// sealed wall.
fn seen_lineage(ctx: &Ctx, thread: &Thread) -> R<Vec<String>> {
    let mine = super::reach::reaching(ctx, thread)?;
    let mut seen = Vec::new();
    for id in super::item::workspace_lineage(ctx, thread)? {
        let sees = id == thread.id.as_str()
            || match ctx.get::<Thread>(&id)? {
                Some(other) => pill_proto::sees_thread(&mine, &super::reach::reaching(ctx, &other)?),
                None => false,
            };
        if sees {
            seen.push(id);
        }
    }
    Ok(seen)
}

/// The folder `thread` works in, when the member, the hub, its project's
/// Hive or, outside projects, the owner's assistant ([`assistant_gave`])
/// gave it, or it lies in one the thread that started it was given: never
/// one any other thread named past its own. As `hub::file_write::trusted_folder`
/// reads it, a helper's in its starter's own folder in Pill's state too. What
/// a sandbox job may bring files back into, and what a thread held to folders
/// uses beside those it was allowed.
pub(crate) fn trusted_folder(ctx: &Ctx, thread: &Thread) -> R<Option<String>> {
    trusted_from(ctx, thread, 0, Some(thread))
}

/// [`trusted_folder`], `depth` starters up. `at_home`: the thread the walk
/// began at, while every one since, it included, is outside projects and no
/// contact's conversation. The owner's assistant gives a folder only there
/// ([`assistant_gave`]), so nothing it gave a Home thread crosses into a
/// project by a discussion or a helper that thread started in one.
fn trusted_from(ctx: &Ctx, thread: &Thread, depth: usize, at_home: Option<&Thread>) -> R<Option<String>> {
    let at_home = at_home.filter(|_| thread.project.is_none() && !thread.contact_conversation());
    let Some(folder) = thread.folder.as_deref().filter(|folder| !folder.trim().is_empty()) else { return Ok(None) };
    let line = seen_lineage(ctx, thread)?;
    let line: Vec<&str> = line.iter().map(String::as_str).collect();
    let Some(folder) = pill_proto::task_paths_ok_of(&[folder.to_owned()], &line).ok().and_then(|mut paths| paths.pop()) else { return Ok(None) };
    if depth >= pill_proto::rows::HELPER_WALK_LIMIT {
        return Ok(None);
    }
    let trusted = match &thread.origin {
        ThreadOrigin::Member { .. } | ThreadOrigin::Hub { .. } => true,
        ThreadOrigin::Thread { thread: starter } => match ctx.get::<Thread>(starter.as_str())? {
            None => false,
            Some(starter) if !pill_proto::sees_thread(&super::reach::reaching(ctx, thread)?, &super::reach::reaching(ctx, &starter)?) => false,
            Some(starter) if starter.project.is_some() && starter.project == thread.project && super::job::is_hive(ctx, &starter)? => true,
            Some(starter) if gave_at_home(ctx, at_home, thread, &starter)? => true,
            Some(starter) => {
                trusted_from(ctx, &starter, depth + 1, at_home)?.is_some_and(|theirs| path_within(&folder, &[theirs]))
                    || (pill_proto::own_thread_workspace_path(&folder, starter.id.as_str()) && !super::ask::reads_only(ctx, &starter.id)?)
            }
        },
        _ => false,
    };
    Ok(trusted.then_some(folder))
}

/// Whether `starter` gave `thread` its folder as the owner's assistant
/// ([`assistant_gave`]), for the thread the walk began at (`at_home`, none
/// once it left Home): never where either is held to folders
/// ([`fine_held_for_home`]), as only the member gives one there.
fn gave_at_home(ctx: &Ctx, at_home: Option<&Thread>, thread: &Thread, starter: &Thread) -> R<bool> {
    let Some(root) = at_home else { return Ok(false) };
    Ok(assistant_gave(ctx, thread, starter)? && !fine_held_for_home(ctx, root)? && !fine_held_for_home(ctx, thread)?)
}

/// Whether `thread`, outside every project, is or may come to be held to
/// folders ([`FolderAccessMode::FineGrained`]) where it runs: on its
/// machine, else its place's; on none yet, where the workspace or any
/// machine of it is. A machine the record has no row for is as the
/// workspace says. The record's side of `hub::file_write::fine_held_for_home`,
/// by the same rules.
fn fine_held_for_home(ctx: &Ctx, thread: &Thread) -> R<bool> {
    let workspace = ctx.get::<Workspace>(WORKSPACE_KEY)?.map(|row| row.folder_access).unwrap_or_default();
    let fine = |node: &Node| effective_folder_access(workspace, node, None) == FolderAccessMode::FineGrained;
    Ok(match machine_of(ctx, thread)? {
        Some(node) => ctx.get::<Node>(node.as_str())?.map_or(workspace == FolderAccessMode::FineGrained, |node| fine(&node)),
        None => workspace == FolderAccessMode::FineGrained || ctx.list::<Node>("1", &[])?.iter().any(|node| node.is_machine() && fine(node)),
    })
}

/// Whether `starter`, which started `thread`, is the owner's assistant
/// giving a thread of its own its folder, as a project's Hive gives its
/// workers theirs: both outside every project, neither a contact's
/// conversation, `starter` the one the workspace names now, with no side in
/// a sealed compartment, and not one that only reads. The record's side of
/// `hub::file_write::assistant_gave`, by the same rules.
fn assistant_gave(ctx: &Ctx, thread: &Thread, starter: &Thread) -> R<bool> {
    if thread.project.is_some() || starter.project.is_some() || thread.contact_conversation() || starter.contact_conversation() {
        return Ok(false);
    }
    Ok(crate::hub::owners_assistant_in(ctx.conn)?.as_ref() == Some(&starter.id)
        && super::assistant::open_thread(ctx, starter)?
        && !super::ask::reads_only(ctx, &starter.id)?)
}

/// Whether a job of `target`'s that `caller` starts may take `folder` off
/// the machine it is packed on without asking, as far as folder access
/// goes: where either is held to folders there, only one either was allowed
/// ([`allowed_there`]), or either's own in Pill's state. A thread whose
/// folders are a cloud sandbox's
/// ([`super::job::thread_in_cloud_sandbox`]) takes it off no machine; on no
/// machine yet, it is held to every one it may come to run on. As written:
/// where its links lead is the machine's to say (`hub::folder_access`'s
/// `upload_held`), before it is packed.
pub(crate) fn leaves_unasked(ctx: &Ctx, caller: &Thread, target: &Thread, folder: &str) -> R<bool> {
    if [caller, target].iter().any(|thread| pill_proto::own_thread_workspace_path(folder, thread.id.as_str())) {
        return Ok(true);
    }
    // Where its folders are, never where it is set to run next: one just
    // moved to a sandbox is packed on the machine it ran on until it runs
    // there.
    if super::job::thread_in_cloud_sandbox(ctx, target)? {
        return Ok(true);
    }
    let machines = match machine_of(ctx, target)? {
        Some(node) => vec![node],
        None => ctx.list::<Node>("1", &[])?.into_iter().filter(|node| node.is_machine()).map(|node| node.id).collect(),
    };
    for node in machines {
        if !held(ctx, caller, Some(&node))? && !held(ctx, target, Some(&node))? {
            continue;
        }
        if !path_within(folder, &allowed_there(ctx, caller, &node)?) && !path_within(folder, &allowed_there(ctx, target, &node)?) {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Whether what a job of `target`'s brings back lands, as far as folder
/// access goes, in a folder `target` was allowed where it is held to
/// folders: weighed as a folder it sends is ([`leaves_unasked`]), by its own
/// folders alone, its own in Pill's state wherever its machine said it keeps
/// them.
pub(crate) fn lands_allowed(ctx: &Ctx, target: &Thread, sandbox: &JobSandbox) -> R<bool> {
    let Some(folder) = super::job::folder_landed_in(target, sandbox) else { return Ok(true) };
    Ok(pill_proto::own_thread_workspace_path_under(folder, target.id.as_str(), super::item::threads_dir_of(ctx, target)?.as_deref())
        || leaves_unasked(ctx, target, target, folder)?)
}

/// Whether `command`, asked for by `asker`, is a job that would take a
/// folder off a machine past those folder access allows
/// ([`leaves_unasked`]), or bring files back into one past them
/// ([`lands_allowed`]): the member's alone to let out, or in. The hub takes
/// no other word for it as the job runs (`hub::folder_access`'s
/// `upload_held` and `pull_held`).
pub(crate) fn passes_folder_access(ctx: &Ctx, asker: Option<&ThreadId>, command: &Command) -> R<bool> {
    let Command::JobStart(JobStart { thread, sandbox: Some(sandbox), .. }) = command else { return Ok(false) };
    let Some(target) = ctx.get::<Thread>(thread.as_str())? else { return Ok(false) };
    if !lands_allowed(ctx, &target, sandbox)? {
        return Ok(true);
    }
    let Some(folder) = super::job::folder_sent(&target, sandbox) else { return Ok(false) };
    let asker = asker.map(|asker| ctx.get::<Thread>(asker.as_str())).transpose()?.flatten();
    Ok(!leaves_unasked(ctx, asker.as_ref().unwrap_or(&target), &target, folder)?)
}

/// Whether `thread` is held to the folders it was allowed
/// ([`FolderAccessMode::FineGrained`]) on `node`, or with none on any
/// machine of the workspace's.
pub(crate) fn held(ctx: &Ctx, thread: &Thread, node: Option<&NodeId>) -> R<bool> {
    let project = match &thread.project {
        Some(project) => ctx.get::<Project>(project.as_str())?,
        None => None,
    };
    held_in(ctx, project.as_ref().map(|project| &project.settings), node)
}

/// [`held`], for the threads of a project (none: outside every project).
pub(crate) fn held_in(ctx: &Ctx, settings: Option<&ProjectSettings>, node: Option<&NodeId>) -> R<bool> {
    let workspace = ctx.get::<Workspace>(WORKSPACE_KEY)?.map(|row| row.folder_access).unwrap_or_default();
    let fine = |node: &Node| node.is_machine() && effective_folder_access(workspace, node, settings) == FolderAccessMode::FineGrained;
    Ok(match node {
        Some(node) => ctx.get::<Node>(node.as_str())?.as_ref().is_some_and(fine),
        None => ctx.list::<Node>("1", &[])?.iter().any(fine),
    })
}

#[cfg(test)]
mod tests {
    //! What [`trusted_folder`] says of a Home thread the owner's assistant
    //! started, on rows no command makes (its assistant reading only, or
    //! under sealed work): each fails closed on its own.

    use pill_proto::command::{Command, CompartmentCreate, ProjectCreate, ProjectSetCompartment, RoleCreate, ThreadCreate};
    use pill_proto::*;
    use serde_json::{json, Value};

    use super::{allowed_there, trusted_folder};
    use crate::ctx::Ctx;
    use crate::reduce::job::{pull_lands_unasked, sandbox_unasked_reason};
    use crate::{RecordStore, SqliteStore};

    const FOLDER: &str = "/srv/guide";

    fn read<T: serde::de::DeserializeOwned>(value: Value) -> T {
        serde_json::from_value(value).unwrap()
    }

    fn done(store: &mut SqliteStore, n: &str, by: &Actor, command: Command) -> String {
        match store.apply(&Envelope::new(n, by.clone(), command), 1_000).unwrap_or_else(|why| panic!("{n}: {why:?}")).output {
            Output::Created { row } => row.id,
            _ => String::new(),
        }
    }

    fn contact(tier: Tier) -> AssistantSession {
        AssistantSession { session_context: SessionContext::MessageAssistant, contact_id: IdGen::new().id(1), contact_name: "Noor".into(), contact_tier: tier, line: "iMessage".into(), agent: false, stored: false, reads: false }
    }

    #[test]
    fn the_owners_assistant_gives_a_home_thread_its_folder_and_fails_closed() {
        let mut store = SqliteStore::in_memory().unwrap();
        let me = Actor::Member { member: store.init("A workspace", "The owner", 1_000).unwrap() };
        let assistant = done(&mut store, "assistant", &me, Command::ThreadCreate(read::<ThreadCreate>(json!({ "title": "Assistant" }))));
        let by = Actor::Thread { thread: assistant.parse().unwrap() };
        let thread = done(&mut store, "thread", &by, Command::ThreadCreate(read::<ThreadCreate>(json!({ "title": "Guide", "folder": FOLDER }))));
        let vault = done(&mut store, "vault", &me, Command::ProjectCreate(read::<ProjectCreate>(json!({ "name": "Vault" }))));
        let wall = done(&mut store, "wall", &me, Command::CompartmentCreate(read::<CompartmentCreate>(json!({ "name": "A", "sealed": true }))));
        done(&mut store, "sealed", &me, Command::ProjectSetCompartment(read::<ProjectSetCompartment>(json!({ "project": vault, "compartment": wall }))));
        let sealed_work = done(&mut store, "work", &me, Command::ThreadCreate(read::<ThreadCreate>(json!({ "title": "Sealed work", "project": vault }))));
        let reader = done(&mut store, "reader", &me, Command::RoleCreate(read::<RoleCreate>(json!({ "scope": { "kind": "project", "project": vault }, "name": "reader", "reads_only": true }))));

        store
            .in_test_ctx(by, |ctx| {
                let started: Thread = ctx.need(&thread)?;
                let starter: Thread = ctx.need(&assistant)?;
                let starter_row = starter.clone();
                let names = |ctx: &mut Ctx, id: Option<&str>| {
                    let mut workspace: Workspace = ctx.need(WORKSPACE_KEY).unwrap();
                    workspace.assistant_thread = id.map(|id| id.parse().unwrap());
                    ctx.put(&mut workspace).unwrap();
                };
                // Each row as changed, then put back.
                let trusts = |ctx: &mut Ctx, thread: &Thread, starter: &Thread| -> bool {
                    for row in [thread, starter] {
                        ctx.put(&mut row.clone()).unwrap();
                    }
                    let found = trusted_folder(ctx, thread).unwrap();
                    assert!(found.is_none() || found.as_deref() == thread.folder.as_deref(), "{found:?}");
                    for row in [&started, &starter_row] {
                        ctx.put(&mut row.clone()).unwrap();
                    }
                    found.is_some()
                };

                assert!(!trusts(ctx, &started, &starter), "a Home thread that is not the assistant");
                names(ctx, Some(&thread));
                assert!(!trusts(ctx, &started, &starter), "another thread is the assistant");
                names(ctx, Some(&assistant));
                assert!(trusts(ctx, &started, &starter));
                assert!(trusts(ctx, &started, &Thread { assistant: Some(contact(Tier::Owner)), ..starter.clone() }), "tagged with the owner's own contact");

                assert!(!trusts(ctx, &Thread { folder: None, ..started.clone() }, &starter), "no folder");
                assert!(!trusts(ctx, &Thread { assistant: Some(contact(Tier::Trusted)), ..started.clone() }, &starter), "a contact's conversation");
                assert!(!trusts(ctx, &started, &Thread { assistant: Some(contact(Tier::Trusted)), ..starter.clone() }), "started by one");
                assert!(!trusts(ctx, &started, &Thread { role: Some(reader.parse().unwrap()), ..starter.clone() }), "a starter that only reads");
                let project: Option<ProjectId> = Some(vault.parse().unwrap());
                assert!(!trusts(ctx, &started, &Thread { project: project.clone(), ..starter.clone() }), "the assistant in a sealed project");
                assert!(!trusts(ctx, &Thread { project, ..started.clone() }, &starter), "a thread in a project");
                // Both under the same sealed work, so they see each other:
                // the assistant is not open, and gives nothing from there.
                let under = Some(rows::ThreadParent { thread: sealed_work.parse().unwrap(), parent_as: ParentAs::Helper });
                let (inside, behind) = (Thread { parent: under.clone(), ..started.clone() }, Thread { parent: under, ..starter.clone() });
                for row in [&inside, &behind] {
                    ctx.put(&mut row.clone())?;
                }
                assert!(sees_thread(&super::super::reach::reaching(ctx, &inside)?, &super::super::reach::reaching(ctx, &behind)?), "the premise: on one side of the wall");
                assert!(!trusts(ctx, &inside, &behind), "the assistant under sealed work");
                assert!(trusts(ctx, &started, &starter), "put back");
                Ok(())
            })
            .unwrap();
    }

    /// The folder a thread works in is not among those it may use on the
    /// machine its row names while its turn is in a cloud sandbox, though it
    /// was set to run on that machine since: said as in one, or only as on no
    /// machine. As `hub::folder_access::allowed_on` holds it.
    #[test]
    fn a_sandbox_turn_set_to_a_machine_since_has_no_folder_on_it() {
        let mut store = SqliteStore::in_memory().unwrap();
        let me = Actor::Member { member: store.init("A workspace", "The owner", 1_000).unwrap() };
        let id = done(&mut store, "thread", &me, Command::ThreadCreate(read::<ThreadCreate>(json!({ "title": "Guide", "folder": FOLDER }))));
        let node: NodeId = done(&mut store, "studio", &me, read(json!({ "name": "node.pair", "args": { "name": "Studio", "public_key": format!("sha256:{}", "01".repeat(32)) } }))).parse().unwrap();
        store
            .in_test_ctx(me, |ctx| {
                let turn: TurnId = IdGen::new().id(7);
                let target = Some(pill_proto::targets::ExecTarget::Node { node: node.clone() });
                let on = Thread { node: Some(node.clone()), target, state: ThreadState::Running, turn: Some(turn.clone()), ..ctx.need(&id)? };
                let has = |ctx: &Ctx, row: &Thread| allowed_there(ctx, row, &node).unwrap().contains(&FOLDER.to_owned());
                assert!(has(ctx, &on), "the premise: its turn is on the machine");
                assert!(!has(ctx, &Thread { turn_in_sandbox: true, ..on.clone() }), "said to be in a sandbox");
                assert!(!has(ctx, &Thread { turn_off_machines: Some(turn), ..on.clone() }), "said to be on no machine");
                assert!(has(ctx, &Thread { turn_off_machines: Some(IdGen::new().id(8)), ..on }), "a turn before was");
                Ok(())
            })
            .unwrap();
    }

    /// Fine-grained folder access stays the member's to open: a folder the
    /// owner's assistant alone gave is neither trusted nor among those
    /// allowed where the thread, or the one it had it from, is or may come
    /// to be held to folders. As `hub::file_write`'s test of the same cases.
    #[test]
    fn the_owners_assistant_gives_no_folder_where_a_thread_is_held_to_folders() {
        use FolderAccessMode::{AllFolders, FineGrained};
        let mut store = SqliteStore::in_memory().unwrap();
        let me = Actor::Member { member: store.init("A workspace", "The owner", 1_000).unwrap() };
        let assistant = done(&mut store, "assistant", &me, Command::ThreadCreate(read::<ThreadCreate>(json!({ "title": "Assistant" }))));
        let by = Actor::Thread { thread: assistant.parse().unwrap() };
        let given = done(&mut store, "given", &by, Command::ThreadCreate(read::<ThreadCreate>(json!({ "title": "Guide", "folder": FOLDER }))));
        let child = done(&mut store, "child", &Actor::Thread { thread: given.parse().unwrap() }, Command::ThreadCreate(read::<ThreadCreate>(json!({ "title": "Child" }))));
        let mut pair = |name: &str, key: &str| -> NodeId { done(&mut store, name, &me, read(json!({ "name": "node.pair", "args": { "name": name, "public_key": format!("sha256:{}", key.repeat(32)) } }))).parse().unwrap() };
        let (studio, laptop) = (pair("Studio", "01"), pair("Laptop", "02"));
        let unknown: NodeId = IdGen::new().id(99);
        store
            .in_test_ctx(by, |ctx| {
                let mut workspace: Workspace = ctx.need(WORKSPACE_KEY)?;
                workspace.assistant_thread = Some(assistant.parse().unwrap());
                ctx.put(&mut workspace)?;
                let at_studio = ctx.list::<Place>("1", &[])?.into_iter().find(|place| place.node.as_ref() == Some(&studio)).expect("its place").id;
                let (nowhere, on) = ((None, None), |node: &NodeId| (Some(node.clone()), None));
                // The workspace's word, the studio's own, where each thread
                // is, and whether each is given the folder.
                for (what, mode, own, given_at, child_at, given_trusted, child_trusted) in [
                    ("every folder, everywhere", AllFolders, None, nowhere.clone(), nowhere.clone(), true, true),
                    ("on no machine yet, one of them fine-grained", AllFolders, Some(FineGrained), nowhere.clone(), nowhere.clone(), false, false),
                    ("on no machine yet, the workspace fine-grained", FineGrained, Some(AllFolders), nowhere.clone(), nowhere.clone(), false, false),
                    ("on the fine-grained one", AllFolders, Some(FineGrained), on(&studio), on(&studio), false, false),
                    ("its place on the fine-grained one", AllFolders, Some(FineGrained), (None, Some(at_studio.clone())), (None, Some(at_studio)), false, false),
                    ("on the other one", AllFolders, Some(FineGrained), on(&laptop), on(&laptop), true, true),
                    ("only the child on the fine-grained one", AllFolders, Some(FineGrained), on(&laptop), on(&studio), true, false),
                    ("only its starter on the fine-grained one", AllFolders, Some(FineGrained), on(&studio), on(&laptop), false, false),
                    ("on one opened in a fine-grained workspace", FineGrained, Some(AllFolders), on(&studio), on(&studio), true, true),
                    ("on one with no row", AllFolders, None, on(&unknown), on(&unknown), true, true),
                    ("on one with no row, the workspace fine-grained", FineGrained, None, on(&unknown), on(&unknown), false, false),
                ] {
                    let mut workspace: Workspace = ctx.need(WORKSPACE_KEY)?;
                    workspace.folder_access = mode;
                    ctx.put(&mut workspace)?;
                    let mut node: Node = ctx.need(studio.as_str())?;
                    node.folder_access = own;
                    ctx.put(&mut node)?;
                    for (id, (node, place)) in [(&given, given_at), (&child, child_at)] {
                        let mut row: Thread = ctx.need(id)?;
                        (row.node, row.place) = (node, place);
                        ctx.put(&mut row)?;
                    }
                    for (id, trusted) in [(&given, given_trusted), (&child, child_trusted)] {
                        let row: Thread = ctx.need(id)?;
                        assert_eq!(trusted_folder(ctx, &row)?.is_some(), trusted, "{what}: {}", row.title);
                        if let Some(node) = super::machine_of(ctx, &row)? {
                            assert_eq!(allowed_there(ctx, &row, &node)?.contains(&FOLDER.to_owned()), trusted, "{what}: {}", row.title);
                        }
                    }
                }
                Ok(())
            })
            .unwrap();
    }

    /// What holds a contact's conversation's job (refused before any
    /// reducer, so weighed straight), and what is kept of a path that would
    /// hide or break the line it is said on.
    #[test]
    fn a_contacts_job_and_an_odd_path_are_said_plainly() {
        let mut store = SqliteStore::in_memory().unwrap();
        let me = Actor::Member { member: store.init("A workspace", "The owner", 1_000).unwrap() };
        let id = done(&mut store, "thread", &me, Command::ThreadCreate(read::<ThreadCreate>(json!({ "title": "Guide", "folder": FOLDER }))));
        let job: pill_proto::command::JobStart = read(json!({ "thread": id, "command": "make", "sandbox": { "upload": false, "pull": { "paths": ["out"], "to": "/srv/`other`\n\u{202E}x" } } }));
        let sandbox = job.sandbox.clone().unwrap();
        store
            .in_test_ctx(Actor::Thread { thread: id.parse().unwrap() }, |ctx| {
                let row: Thread = ctx.need(&id)?;
                assert!(!pull_lands_unasked(ctx, &row, &sandbox)?);
                let said = sandbox_unasked_reason(ctx, &row, &job, &sandbox)?.expect("asked");
                assert!(said.starts_with("pull destination `/srv/'other'x` is outside") && !said.contains(char::is_control), "{said:?}");
                let hers = Thread { assistant: Some(contact(Tier::Trusted)), ..row };
                let said = sandbox_unasked_reason(ctx, &hers, &job, &sandbox)?;
                assert_eq!(said.as_deref(), Some("contact conversations require approval for sandbox jobs"), "none of her paths");
                Ok(())
            })
            .unwrap();
    }
}
