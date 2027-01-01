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
/// it runs on that very machine, or its place is there
/// ([`crate::file_write::machine_of`]; `in_sandbox`: it helps in another
/// thread's cloud sandbox, whatever machine its row names), and was given it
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
    if !in_sandbox && crate::file_write::machine_of(store, &row)?.as_ref() == Some(node) && crate::file_write::isolated_kind(store, &row)? != Some(TargetKind::Sandbox) {
        for folder in crate::file_write::writable_roots(store, &row)? {
            if !roots.contains(&folder) {
                roots.push(folder);
            }
        }
    }
    Ok(Some(roots))
}

/// A thread's call on a machine where it is held to folders, or a View's,
/// which always is.
#[derive(Clone, Debug)]
pub(crate) struct Held {
    /// The thread; none for a View, which has no folder of its own in
    /// Pill's state.
    pub(crate) thread: Option<ThreadId>,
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
        let Some(thread) = &self.thread else { return rooted && self.in_folders(&bare) };
        if !rooted || crate::files::thread_dir_ids(&bare).iter().any(|id| id == thread.as_str()) {
            return !bare.split('/').any(|part| part == "..");
        }
        self.in_folders(&bare)
    }

    /// Whether a file a machine says it found may be named: in one of the
    /// folders, or in the thread's own there, which is the one the machine
    /// says it lies in (`thread`), never one that only looks it.
    pub(crate) fn found(&self, path: &str, thread: Option<&str>) -> bool {
        (thread.is_some() && thread == self.thread.as_ref().map(ThreadId::as_str)) || self.in_folders(path)
    }

    /// Why nothing outside the folders is asked of a machine from before it
    /// could hold a call to them.
    pub(crate) fn needs_update(&self) -> String {
        if self.thread.is_none() {
            return VIEW_NEEDS_UPDATE.into();
        }
        crate::files::needs_update(&self.machine, "fine-grained folder access")
    }

    /// Whether `path` (full, or under `~`) lies in one of the folders, as
    /// both are written, the machine's home put in for `~` where it is known.
    pub(crate) fn in_folders(&self, path: &str) -> bool {
        self.folders_over(path).next().is_some()
    }

    /// Those of the folders `path` lies in, as [`Held::in_folders`] weighs
    /// it.
    fn folders_over<'a>(&'a self, path: &str) -> impl Iterator<Item = &'a String> + 'a {
        let bare = path.replace('\\', "/");
        let full = |path: &str| match (&self.home, path.strip_prefix('~')) {
            (Some(home), Some(rest)) if rest.is_empty() || rest.starts_with('/') => format!("{home}{rest}"),
            _ => path.to_owned(),
        };
        let at_home = full(&bare);
        self.roots.iter().filter(move |root| path_within(&bare, std::slice::from_ref(*root)) || path_within(&at_home, &[full(root)]))
    }

    /// Why a call names `path` in vain, and what to do about it.
    pub(crate) fn refusal(&self, path: &str) -> String {
        if self.thread.is_none() {
            return view_refusal(path);
        }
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

/// Why a View's read outside its folders is refused, and how it asks for
/// more: naming no machine, and none of the folders it may read.
fn view_refusal(path: &str) -> String {
    format!("{path} is not in this View's project folders, nor one it was let read there. Ask for it with `sidebar_page.allow_paths` (`node`, `paths`, `why`): that machine's owner answers")
}

/// Why a machine from before folder access is asked nothing for a View.
const VIEW_NEEDS_UPDATE: &str = "that machine's Pill is too old to hold a View's reads to its folders: update it";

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
        if let Actor::Page { page, .. } = actor {
            return self.view_held(record, page, node).await.map(Some);
        }
        let Actor::Thread { thread } = actor else { return Ok(None) };
        self.held_as(record, thread, node, false).await
    }

    /// What holds a View's reads on `node`, whatever folder access is set to
    /// there: the folders its project sends with its work on that machine,
    /// and those the machine's owner let it read there. None at all for a
    /// Home View let read nothing, and for a View that is gone. Read from
    /// the record on each call, so one taken back holds the next read.
    async fn view_held(&self, record: &Record, page: &pill_proto::SidebarPageId, node: &NodeId) -> Result<Held, String> {
        let (id, on) = (page.clone(), node.clone());
        let roots = record
            .read(move |store| {
                let Some(page) = store.find::<pill_proto::SidebarPage>(id.as_str())?.filter(|page| !page.is_pin()) else { return Ok(Vec::new()) };
                let mut roots = match &page.project {
                    Some(project) => store.find::<Project>(project.as_str())?.map(|project| pill_proto::sent_folder_paths_on_node(&project.settings.sent.folders, Some(&on))).unwrap_or_default(),
                    None => Vec::new(),
                };
                // Put right again here, so one an older record kept that
                // may not be named now is never read.
                roots.extend(pill_proto::task_paths_kept(&page.granted_on(&on)));
                Ok(roots)
            })
            .await
            .map_err(|err| err.to_string())?;
        let home = self.home_of(node).await;
        Ok(Held { thread: None, roots, home, machine: String::new(), for_project: false })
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
        Ok(Some(Held { thread: Some(thread.clone()), roots, home, machine: self.name_of(node), for_project }))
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
        // A View lists nothing outside its folders, not even folders' names.
        if let Some(held) = held.as_ref().filter(|held| held.thread.is_none()) {
            if !held.holds(path) {
                return Err(held.refusal(path));
            }
            if !self.takes_folder_policy(node) {
                return Err(held.needs_update());
            }
        }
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
                if held.in_folders(&folder) || held.thread.as_ref().is_some_and(|thread| pill_proto::own_thread_workspace_path(&folder, thread.as_str())) {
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
            let order = ListFolder { id: id.clone(), path: folder.clone(), within: held.roots.clone(), limit: Some(1), unrestricted: true, folders_only: true, thread: held.thread.clone(), ..ListFolder::default() };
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

    /// Whether what `job`, a sandbox one, brings back may land on `node`, as
    /// far as folder access goes where its thread is held to folders there:
    /// in `lands_in`, the folder named, else the one its thread works in.
    /// Weighed as things stand now, whatever they were as the job was
    /// started. Only inside the folders its thread is allowed there, in its
    /// own, or in the very folder a member let it land in himself
    /// ([`Job::folder_in`]). Given `roots`, those its thread may write, it
    /// says which of them still count: the machine lands nothing by way of a
    /// link but inside one of those
    /// ([`pill_proto::sandbox_jobs::pull_unpack_line`]). With no folder
    /// named, the machine weighs the one it runs in by them too, so what
    /// lets its thread work there is among them: that folder itself where it
    /// is held to none, else the allowed ones it lies in. One only a member
    /// let it land in is not: that is for the very folder he was asked about,
    /// never where a link in its place leads.
    pub async fn pull_held(&self, record: &Record, node: &NodeId, job: &Job, lands_in: Option<&str>, roots: &[String]) -> Result<Vec<String>, String> {
        let held = self.held_as(record, &job.thread, node, false).await?;
        let (id, on) = (job.thread.clone(), node.clone());
        let (works_in, threads_dir) = record
            .read(move |store| {
                let works_in = store.find::<Thread>(id.as_str())?.and_then(|row| row.folder);
                Ok((works_in, store.find::<Node>(on.as_str())?.filter(|node| !node.revoked).and_then(|node| node.threads_dir)))
            })
            .await
            .map_err(|err| err.to_string())?;
        let works_in = works_in.filter(|folder| !folder.trim().is_empty());
        let and = |mut roots: Vec<String>, more: Vec<String>| {
            for root in more {
                if !roots.contains(&root) {
                    roots.push(root);
                }
            }
            roots
        };
        let Some(held) = held else {
            return Ok(and(roots.to_vec(), if lands_in.is_none() { works_in.into_iter().collect() } else { Vec::new() }));
        };
        let still: Vec<String> = roots.iter().filter(|root| held.in_folders(root)).cloned().collect();
        // None: its thread's own in Pill's state, which the machine knows.
        let Some(folder) = lands_in.map(str::to_owned).or(works_in) else { return Ok(still) };
        if lands_in.is_none() && held.in_folders(&folder) {
            return Ok(and(still, held.folders_over(&folder).cloned().collect()));
        }
        if held.in_folders(&folder)
            || pill_proto::own_thread_workspace_path_under(&folder, job.thread.as_str(), threads_dir.as_deref())
            || job.folder_in.as_deref().is_some_and(|said| said.trim() == folder.trim())
        {
            return Ok(still);
        }
        // Its home may not have been told: weighed again once back.
        if !self.line_open(node) {
            return Err(crate::files::MACHINE_WENT_AWAY.into());
        }
        Err(format!("{folder} on {} is not in the folders this thread is allowed there now: start the job again, and the owner is asked", self.name_of(node)))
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

    /// A thread kept at a place, on no node of its own yet, works on that
    /// place's machine: the folder it was given there is among those it may
    /// use on it, as the record weighs it, and on no other.
    #[test]
    fn a_folder_given_a_thread_at_a_place_counts_on_that_places_machine() {
        let mut home = Home::new("allowed-at-place", true);
        let (studio, laptop) = (home.machine("Studio", 1), home.machine("Laptop", 2));
        let thread = home.member(json!({ "name": "thread.create", "args": { "title": "Cut", "folder": "/srv/cut" } }));
        let place = home.member(json!({ "name": "place.add", "args": { "name": "the studio", "where": "away", "at_once": 1, "when_full": { "then": "queue" } } }));
        home.set("r_place", &place, "node", json!(studio));
        home.set("r_thread", &thread, "place", json!(place));
        home.set("r_thread", &thread, "node", json!(null));
        home.member(json!({ "name": "workspace.set_folder_access", "args": { "mode": "fine_grained" } }));
        let (id, studio, laptop): (ThreadId, NodeId, NodeId) = (thread.parse().unwrap(), studio.parse().unwrap(), laptop.parse().unwrap());
        let row = home.store.find::<Thread>(thread.as_str()).unwrap().unwrap();
        assert!(row.node.is_none() && row.place.is_some(), "the premise");
        let allowed = |node: &NodeId, in_sandbox: bool| allowed_on(&home.store, &id, node, in_sandbox, false).unwrap();
        assert_eq!(allowed(&studio, false), Some(vec!["/srv/cut".to_owned()]));
        assert_eq!(allowed(&laptop, false), Some(Vec::new()), "another machine");
        assert_eq!(allowed(&studio, true), Some(Vec::new()), "in a cloud sandbox");
    }
}
