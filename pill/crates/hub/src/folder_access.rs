//! What a thread's file tools reach on one of the owner's machines
//! ([`pill_proto::FolderAccessMode`]): every folder (the default, as before
//! there was a choice), or only the folders it was allowed there.
//!
//! The mode is read from the record on each call, never kept: turned
//! narrower, it holds the next read, the next piece of one going on and the
//! commit of a write already staged. It holds threads alone, and only on
//! the workspace's machines (`Node::is_machine`): a cloud sandbox's disk
//! and an Agent-Managed server are the agents' own.
//!
//! The hub refuses a path outside the folders at once, in words that say
//! how to ask for it, and sends the machine the folders too: the machine
//! holds the call to them by where a path truly leads.

use std::sync::PoisonError;

use pill_proto::node_files::OUTSIDE_ALLOWED;
use pill_proto::targets::TargetKind;
use pill_proto::wire::{HubFrame, ListFolder, ListVolumes, NodeFrame};
use pill_proto::{effective_folder_access, path_within, Actor, FolderAccessMode, Job, Node, NodeId, Project, Thread, ThreadId, Workspace, WORKSPACE_KEY};
use pill_record::{SqliteStore, StoreError};

use crate::files::Files;
use crate::record::Record;

/// The most allowed folders a refusal names.
const FOLDERS_SAID: usize = 5;

/// The mode a thread of `project` is held to on `node`, by the record. A
/// machine the record has no row for says nothing of its own.
fn mode_on(store: &SqliteStore, project: Option<&Project>, node: &NodeId) -> Result<FolderAccessMode, StoreError> {
    let workspace = store.find::<Workspace>(WORKSPACE_KEY)?.map(|workspace| workspace.folder_access).unwrap_or_default();
    let settings = project.map(|project| &project.settings);
    Ok(match store.find::<Node>(node.as_str())? {
        Some(at) if at.sandbox.is_some() || at.agent_managed.is_some() => FolderAccessMode::AllFolders,
        Some(at) => effective_folder_access(workspace, &at, settings),
        None => settings.and_then(|own| own.folder_access_on(node).or(own.folder_access)).unwrap_or(workspace),
    })
}

/// Whether a thread of `project` is held to folders on `node`.
pub(crate) fn fine_on(store: &SqliteStore, project: Option<&Project>, node: &NodeId) -> Result<bool, StoreError> {
    Ok(mode_on(store, project, node)? == FolderAccessMode::FineGrained)
}

/// The folders `thread` may use on `node`, or `None` where it is held to
/// none ([`FolderAccessMode::AllFolders`]). Those the member gave it
/// ([`pill_proto::folders_granted_on`]), and the folder it works in where
/// it runs on that very machine (`in_sandbox`: it helps in another thread's
/// cloud sandbox, whatever machine its row names) and was given it
/// ([`crate::file_write::writable_roots`]: a thread names a folder for one
/// it starts, which is no word of the member's). A cloud sandbox's
/// `/workspace` is never a machine's. With `given`, the same folders where
/// it is held to none too.
pub(crate) fn allowed_on(store: &SqliteStore, thread: &ThreadId, node: &NodeId, in_sandbox: bool, given: bool) -> Result<Option<Vec<String>>, StoreError> {
    let Some(row) = store.find::<Thread>(thread.as_str())? else { return Ok(Some(Vec::new())) };
    let project = match &row.project {
        Some(project) => store.find::<Project>(project.as_str())?,
        None => None,
    };
    if !given && !fine_on(store, project.as_ref(), node)? {
        return Ok(None);
    }
    let line = crate::files::seen_workspace_lineage(store, &row)?;
    let line: Vec<&str> = line.iter().map(String::as_str).collect();
    let mut roots = pill_proto::folders_granted_on(&row, project.as_ref().map(|project| &project.settings), node, &line);
    if row.node.as_ref() == Some(node) && !in_sandbox && crate::file_write::isolated_kind(store, &row)? != Some(TargetKind::Sandbox) {
        for folder in crate::file_write::writable_roots(store, &row)? {
            if !roots.contains(&folder) {
                roots.push(folder);
            }
        }
    }
    Ok(Some(roots))
}

/// A thread's call on a machine where it is held to folders.
#[derive(Clone, Debug)]
pub(crate) struct Held {
    pub(crate) thread: ThreadId,
    /// The folders it may use there, as the record names them.
    pub(crate) roots: Vec<String>,
    /// The machine's home folder, where a folder or a path needs it told.
    home: Option<String>,
    machine: String,
    /// Whether it is its project's Hive ([`crate::tools::hive_seat`], as its
    /// tools are given), which may ask for a folder for the whole project
    /// (`project_set_sent`, no worker's tool).
    for_project: bool,
}

impl Held {
    /// Whether a call naming `path` may be sent to the machine, which holds
    /// it to the folders again by where the path leads: one in the folders,
    /// as both are written, or one that by its shape may be in the thread's
    /// own folder in Pill's state (only the machine knows the one it gave
    /// that thread). A path not absolute is in that folder; a `file://` one
    /// that names another machine is in none. Never what a machine's answer
    /// is held to ([`Held::found`]).
    pub(crate) fn holds(&self, path: &str) -> bool {
        let bare = crate::files::bare_path(path).replace('\\', "/");
        let rooted = bare.starts_with('/') || bare.starts_with('~') || bare.as_bytes().get(1) == Some(&b':');
        if !rooted && path.trim().starts_with("file://") {
            return false;
        }
        if !rooted || crate::files::thread_dir_ids(&bare).iter().any(|id| id == self.thread.as_str()) {
            return !bare.split('/').any(|part| part == "..");
        }
        self.in_folders(&bare)
    }

    /// Whether a file a machine says it found may be named: in one of the
    /// folders, or in the thread's own there, which is the one the machine
    /// says it lies in (`thread`), never one that only looks it.
    pub(crate) fn found(&self, path: &str, thread: Option<&str>) -> bool {
        thread == Some(self.thread.as_str()) || self.in_folders(path)
    }

    /// Why nothing outside the folders is asked of a machine from before it
    /// could hold a call to them.
    pub(crate) fn needs_update(&self) -> String {
        crate::files::needs_update(&self.machine, "fine-grained folder access")
    }

    /// Whether `path` (full, or under `~`) lies in one of the folders, as
    /// both are written, the machine's home put in for `~` where it is known.
    pub(crate) fn in_folders(&self, path: &str) -> bool {
        let bare = path.replace('\\', "/");
        if path_within(&bare, &self.roots) {
            return true;
        }
        let Some(home) = &self.home else { return false };
        let full = |path: &str| match path.strip_prefix('~') {
            Some(rest) if rest.is_empty() || rest.starts_with('/') => format!("{home}{rest}"),
            _ => path.to_owned(),
        };
        let roots: Vec<String> = self.roots.iter().map(|root| full(root)).collect();
        path_within(&full(&bare), &roots)
    }

    /// Why a call names `path` in vain, and what to do about it.
    pub(crate) fn refusal(&self, path: &str) -> String {
        let allowed = match self.roots.as_slice() {
            [] => "none yet".to_owned(),
            some => {
                let named = some.iter().take(FOLDERS_SAID).cloned().collect::<Vec<_>>().join(", ");
                if some.len() > FOLDERS_SAID { format!("{named} and {} more", some.len() - FOLDERS_SAID) } else { named }
            }
        };
        format!("{path} on {} {OUTSIDE_ALLOWED} there ({allowed}). {}", self.machine, how_to_ask(self.for_project))
    }

    /// What the machine said, with what to do where it is that a path leads
    /// outside the folders.
    pub(crate) fn said(&self, path: &str, why: String) -> String {
        if is_outside(&why) { self.refusal(path) } else { why }
    }
}

/// Whether a machine's words say a path is outside the folders a call is
/// held to: a write's ([`OUTSIDE_ALLOWED`]), a read's or a search's
/// (`pill_files::Places`).
fn is_outside(why: &str) -> bool {
    why.contains(OUTSIDE_ALLOWED) || why.contains("is not inside a place this request may read") || why.contains("names no place it may read") || why.contains("none of the places it may read is on this machine")
}

/// A write's refusal as its thread is told it: how to ask for the folder
/// added where the machine said the path leads outside those allowed.
pub(crate) fn with_how_to_ask(why: String) -> String {
    if why.contains(OUTSIDE_ALLOWED) && !why.contains(FIND_IT) {
        format!("{}. {FIND_IT}, then ask for it: `thread_allow_paths` with `node`.", why.trim_end_matches('.'))
    } else {
        why
    }
}

const FIND_IT: &str = "Find the folder with `files_list_on_node` (it lists folders anywhere)";

/// How a thread finds a folder and asks the member for it.
fn how_to_ask(for_project: bool) -> String {
    let project = if for_project { " for this thread, or `project_set_sent` for the whole project" } else { "" };
    format!("{FIND_IT}, then ask for it: `thread_allow_paths` with `node`{project}.")
}

impl Files {
    /// What holds `actor`'s call on `node` to folders, if anything does:
    /// only a thread's, on one of the owner's machines, under
    /// [`FolderAccessMode::FineGrained`] ([`allowed_on`]).
    pub(crate) async fn held_on(&self, record: &Record, actor: &Actor, node: &NodeId) -> Result<Option<Held>, String> {
        let Actor::Thread { thread } = actor else { return Ok(None) };
        self.held_as(record, thread, node, false).await
    }

    /// [`Files::held_on`], for `thread`: with `given`, by the folders it was
    /// given there where it is held to none too.
    async fn held_as(&self, record: &Record, thread: &ThreadId, node: &NodeId, given: bool) -> Result<Option<Held>, String> {
        if self.is_sandbox_link(node) {
            return Ok(None);
        }
        let (id, on, in_sandbox) = (thread.clone(), node.clone(), self.helps_in_sandbox(thread));
        let (roots, for_project) = record
            .read(move |store| {
                let hive = match store.find::<Thread>(id.as_str())? {
                    Some(row) => crate::tools::hive_seat(store, &row)?,
                    None => false,
                };
                Ok((allowed_on(store, &id, &on, in_sandbox, given)?, hive))
            })
            .await
            .map_err(|err| err.to_string())?;
        let Some(roots) = roots else { return Ok(None) };
        let home = self.home_of(node).await;
        Ok(Some(Held { thread: thread.clone(), roots, home, machine: self.name_of(node), for_project }))
    }

    /// [`Files::held_on`], for a read or a change of `paths` there: refused
    /// here when one lies outside the folders, and on a machine that would
    /// not hold the call to them.
    pub(crate) async fn held_to(&self, record: &Record, actor: &Actor, node: &NodeId, paths: &[&str]) -> Result<Option<Held>, String> {
        let Some(held) = self.held_on(record, actor, node).await? else { return Ok(None) };
        if let Some(path) = paths.iter().find(|path| !held.holds(path)) {
            return Err(held.refusal(path));
        }
        if !self.takes_folder_policy(node) {
            return Err(held.needs_update());
        }
        Ok(Some(held))
    }

    /// [`Files::held_on`], for a listing of `path` there: a folder is listed
    /// anywhere, its folders alone outside those allowed. One from before
    /// cannot leave the files out, and says one's name as where its next
    /// page goes on from, so it is asked for nothing outside them.
    pub(crate) async fn held_to_list(&self, record: &Record, actor: &Actor, node: &NodeId, path: &str) -> Result<Option<Held>, String> {
        let held = self.held_on(record, actor, node).await?;
        match &held {
            Some(held) if !self.takes_folder_policy(node) && !held.in_folders(crate::files::bare_path(path)) => Err(held.needs_update()),
            _ => Ok(held),
        }
    }

    /// Whether `job`, a sandbox one, may pack its folder (the one it names,
    /// else the one its thread works in) on `node`, as far as folder access
    /// goes where its thread or the one that asked for it is held to folders
    /// there. Weighed as things stand now, whatever they were as the job
    /// was started: a thread moved, or folder access made narrower, since is
    /// held to that. One named inside the folders either is allowed there, or
    /// its own, must truly lie in them: the machine says so, links followed,
    /// before anything is packed. Any other only where a member let that very
    /// folder out himself ([`pill_proto::FolderOut`]).
    pub async fn upload_held(&self, record: &Record, node: &NodeId, job: &Job) -> Result<(), String> {
        if self.is_sandbox_link(node) {
            return Ok(());
        }
        let id = job.thread.clone();
        let works_in = record.read(move |store| Ok(store.find::<Thread>(id.as_str())?.and_then(|row| row.folder))).await.map_err(|err| err.to_string())?;
        let Some(folder) = job.sandbox.as_ref().and_then(|sandbox| sandbox.folder.clone()).or(works_in).filter(|folder| !folder.trim().is_empty()) else { return Ok(()) };
        // On a row from before it was kept: whoever started it.
        let asker = match (&job.folder_out, &job.by) {
            (Some(out), _) => out.asker.as_ref(),
            (None, Some(Actor::Thread { thread })) => Some(thread),
            _ => None,
        };
        let whose: Vec<&ThreadId> = std::iter::once(&job.thread).chain(asker.filter(|asker| **asker != job.thread)).collect();
        let mut anyone = false;
        for thread in &whose {
            anyone |= self.held_as(record, thread, node, false).await?.is_some();
        }
        if !anyone {
            return Ok(());
        }
        // Each by the folders it was given, held to them itself or not, as
        // the record weighed them (`record::reduce::folder_access::leaves_unasked`).
        let mut named = Vec::new();
        for thread in &whose {
            if let Some(held) = self.held_as(record, thread, node, true).await? {
                if held.in_folders(&folder) || pill_proto::own_thread_workspace_path(&folder, held.thread.as_str()) {
                    named.push(held);
                }
            }
        }
        let Some(first) = named.first() else {
            return match &job.folder_out {
                Some(out) if out.asker.is_none() && out.folder.trim() == folder.trim() => Ok(()),
                // Its home may not have been told: weighed again once back.
                _ if !self.line_open(node) => Err(crate::files::MACHINE_WENT_AWAY.into()),
                _ => Err(format!("{folder} on {} is not in the folders this thread is allowed there now: start the job again, and the owner is asked", self.name_of(node))),
            };
        };
        if !self.takes_folder_policy(node) {
            return Err(first.needs_update());
        }
        for held in &named {
            let id = self.order_id("files");
            let order = ListFolder { id: id.clone(), path: folder.clone(), within: held.roots.clone(), limit: Some(1), unrestricted: true, folders_only: true, thread: Some(held.thread.clone()), ..ListFolder::default() };
            let NodeFrame::FolderPage(page) = self.ask(node, id, HubFrame::ListFolder(order)).await? else { return Err("the machine answered something else".into()) };
            match (page.error, page.folders_only) {
                (Some(why), _) => return Err(why),
                // Listed whole: it lies in one of them.
                (None, Some(false)) => return Ok(()),
                (None, _) => {}
            }
        }
        Err(format!("{folder} on {} leads to a folder outside those this thread is allowed there: name the folder it leads to instead, and the owner is asked", first.machine))
    }

    /// The home folder of `node`'s user, as the machine last said it since
    /// its welcome: asked once, never for one that does not say its volumes.
    async fn home_of(&self, node: &NodeId) -> Option<String> {
        if let Some(home) = self.homes.lock().unwrap_or_else(PoisonError::into_inner).get(node) {
            return Some(home.clone());
        }
        if !self.says_volumes(node) {
            return None;
        }
        let id = self.order_id("files");
        let NodeFrame::VolumesPage(page) = self.ask(node, id.clone(), HubFrame::ListVolumes(ListVolumes { id, fresh: false })).await.ok()? else { return None };
        let home = page.home.replace('\\', "/").trim_end_matches('/').to_owned();
        if home.is_empty() {
            return None;
        }
        self.homes.lock().unwrap_or_else(PoisonError::into_inner).insert(node.clone(), home.clone());
        Some(home)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file_write::Home;
    use serde_json::json;

    /// Held to folders on its machine, a Home thread uses none the owner's
    /// assistant alone gave it: only the member's yes opens one. With every
    /// folder allowed it is among those given it, as a job's folder is
    /// weighed (`given`).
    #[test]
    fn a_folder_the_owners_assistant_gave_opens_nothing_on_a_fine_grained_machine() {
        let mut home = Home::new("allowed-on", true);
        let given = home.given.clone();
        let studio = home.machine("Studio", 1);
        home.set("r_thread", &given, "node", json!(studio));
        let (id, node): (ThreadId, NodeId) = (given.parse().unwrap(), studio.parse().unwrap());
        let allowed = |home: &Home, given: bool| allowed_on(&home.store, &id, &node, false, given).unwrap();
        assert_eq!(allowed(&home, false), None, "every folder allowed");
        assert_eq!(allowed(&home, true), Some(vec![Home::FOLDER.to_owned()]));

        home.member(json!({ "name": "node.set_folder_access", "args": { "node": studio, "mode": "fine_grained" } }));
        for as_given in [false, true] {
            assert_eq!(allowed(&home, as_given), Some(Vec::new()), "held to folders, given none");
        }
        home.member(json!({ "name": "thread.allow_paths", "args": { "thread": given, "paths": [Home::FOLDER], "node": studio } }));
        assert_eq!(allowed(&home, false), Some(vec![Home::FOLDER.to_owned()]), "the member's to give");
    }
}
