//! Stale work catching itself (Hive Mind v2, Wave HM-9a).
//!
//! Three parts, none of which touches the runner or a reducer:
//!
//! 1. **Watched paths checked on every write** ([`WatchPathTrigger`]): a file
//!    the hub saved or restored on a machine (`crate::file_write`), or a
//!    deliverable given a committed revision
//!    (`crate::deliverables::wake_on_events`), names its path relative to
//!    its project's folders and hands it to the record's own
//!    `wiki.check_watch_paths`, so every wiki page watching it is flagged
//!    for review. One trigger serves both, so a patch and its write-back
//!    are one burst; a write outside any project or under no watched path
//!    commits nothing, and a page already flagged for that path is not
//!    flagged again. Registering a deliverable writes nothing and flags
//!    nothing.
//! 2. **A deterministic stale-work matcher** ([`classify`]): which open
//!    sibling threads a change (a decision, a rule, a wiki page, a
//!    deliverable, a file) bears on, in three tiers, by paths below the
//!    project's folders, deliverables, and rare shared words and values. No
//!    model is asked, and no word of any one kind of work is built in:
//!    weights come from how rare a word is among the project's own threads.
//! 3. **A planner that is safe to act on** ([`StaleWorkPlanner`]): at most
//!    [`MAX_REACTIVE_TARGETS`] threads are steered or woken per change (the
//!    rest are told on their next turn), the same revision is never told
//!    twice to one thread, each thread has a cooldown, and a change made in
//!    a turn a reaction started reacts no further (`no_cascade`), so a wake
//!    can never wake another. Planning reads the [`StaleDispatchGuard`]
//!    alone; what was delivered is recorded once it was
//!    ([`StaleDispatchGuard::record_dispatched`]).
//!
//! Wiring the planner into the runner's event loop is Wave HM-9b's.

use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::hash::Hash;
use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, RwLock};
use std::time::Duration;

use pill_proto::{
    Actor, Command, DecisionAuthor, DecisionRow, DecisionStatus, Deliverable, DeliverableId, DeliverableScope, DeliverableSource, Envelope, Event, EventKind, HowEnded, ItemId, Millis, Project, ProjectId, ProjectState, ReactionScope, Rejected, Revision, RoleId, Rule, RuleState, Scope, Thread, ThreadId, ThreadOrigin, ThreadState, Tier, TouchedPath, WikiCheckWatchPaths, WikiPage,
    WikiReadArgs,
};
use pill_record::SqliteStore;

use crate::record::Record;

// ============================================================ watched paths

/// How long a burst of writes is gathered before its paths are checked:
/// an editor's autosaves, or a patch and its write-back, are one check.
pub const WATCH_PATHS_DEBOUNCE: Duration = Duration::from_millis(1_500);

/// The most writes one burst holds. Past it a write is dropped, said in
/// the hub's log when the burst is checked: the pages its path would flag
/// are flagged by the next save there, not by this one.
pub const WATCH_PENDING_MOST: usize = 1_024;

/// The most project-relative forms of one written path checked.
pub const RELATIVE_PATHS_MOST: usize = 4;

/// The most paths one `wiki.check_watch_paths` names (the reducer refuses
/// more): a larger check is sent in pieces of this many.
pub const WIKI_CHECK_PATHS_MOST: usize = 1_000;

/// One write the hub saw.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Written {
    /// A file saved on a machine, by the path the machine resolved.
    /// `acted_by`: the thread that saved it (none for a member's save);
    /// `context`: the thread whose folder and project it was saved in (a
    /// member may save for a thread), which names its project.
    File { acted_by: Option<ThreadId>, context: Option<ThreadId>, path: String },
    /// A deliverable given a committed revision, and the thread that did
    /// it, if a thread did.
    Deliverable { deliverable: DeliverableId, acted_by: Option<ThreadId> },
}

/// What became of one write handed to the trigger.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Noted {
    /// The first of its kind in this burst: it will be checked.
    Queued,
    /// The same write is already waiting in this burst.
    Debounced,
    /// Nothing to check (no path), or the burst is full.
    Ignored,
}

#[derive(Default)]
struct Burst {
    writes: BTreeSet<Written>,
    armed: bool,
    dropped: usize,
}

/// Gathers writes into debounced bursts and checks each burst's paths
/// against the project's watching wiki pages ([`check_written`]).
pub struct WatchPathTrigger {
    debounce_ms: AtomicU64,
    burst: Mutex<Burst>,
}

impl WatchPathTrigger {
    pub fn new() -> Arc<WatchPathTrigger> {
        WatchPathTrigger::with_debounce(WATCH_PATHS_DEBOUNCE)
    }

    pub fn with_debounce(debounce: Duration) -> Arc<WatchPathTrigger> {
        Arc::new(WatchPathTrigger { debounce_ms: AtomicU64::new(debounce.as_millis() as u64), burst: Mutex::new(Burst::default()) })
    }

    /// How long the next burst waits before it is checked.
    pub fn debounce(&self) -> Duration {
        Duration::from_millis(self.debounce_ms.load(AtomicOrdering::Relaxed))
    }

    /// Changes how long the next burst waits (a burst already waiting
    /// keeps its wait): a test holds bursts open, then checks them itself
    /// ([`WatchPathTrigger::flush_now`]).
    pub fn set_debounce(&self, debounce: Duration) {
        self.debounce_ms.store(debounce.as_millis() as u64, AtomicOrdering::Relaxed);
    }

    /// Takes one write into the burst: whether it is new to it, and whether
    /// the burst was idle (so its check is to be scheduled now). Never
    /// waits on anything but this lock.
    pub fn admit(&self, written: Written) -> (Noted, bool) {
        if let Written::File { path, .. } = &written {
            if path.trim().is_empty() {
                return (Noted::Ignored, false);
            }
        }
        let mut burst = self.burst.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if burst.writes.contains(&written) {
            return (Noted::Debounced, false);
        }
        if burst.writes.len() >= WATCH_PENDING_MOST {
            burst.dropped += 1;
            return (Noted::Ignored, false);
        }
        burst.writes.insert(written);
        let arm = !burst.armed;
        burst.armed = true;
        (Noted::Queued, arm)
    }

    /// Everything gathered so far, and the burst made idle again: the next
    /// write starts a new one. Writes the full burst dropped are said in
    /// the hub's log.
    pub fn take(&self) -> Vec<Written> {
        let mut burst = self.burst.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        burst.armed = false;
        let dropped = std::mem::take(&mut burst.dropped);
        let writes: Vec<Written> = std::mem::take(&mut burst.writes).into_iter().collect();
        drop(burst);
        if dropped > 0 {
            eprintln!("pill-hub: {dropped} write(s) were not checked against the wiki's watched paths: their burst held {WATCH_PENDING_MOST} already");
        }
        writes
    }

    /// How many writes wait in the burst now.
    pub fn pending(&self) -> usize {
        self.burst.lock().unwrap_or_else(std::sync::PoisonError::into_inner).writes.len()
    }

    /// Notes one write; the first of a burst schedules its check, after
    /// [`WatchPathTrigger::debounce`], on a task of its own. The caller
    /// never waits on the check.
    pub fn note(self: &Arc<Self>, record: &Record, written: Written) -> Noted {
        let (noted, arm) = self.admit(written);
        if arm {
            let Ok(runtime) = tokio::runtime::Handle::try_current() else {
                // No runtime to wait on: nothing is checked, and the burst
                // is let go rather than left armed for ever.
                self.take();
                return Noted::Ignored;
            };
            let (trigger, record, wait) = (self.clone(), record.clone(), self.debounce());
            runtime.spawn(async move {
                tokio::time::sleep(wait).await;
                if let Err(why) = trigger.flush_now(&record).await {
                    eprintln!("pill-hub: written paths were not checked against the wiki's watched paths: {why}");
                }
            });
        }
        noted
    }

    /// Checks what the burst holds now, at once.
    pub async fn flush_now(&self, record: &Record) -> Result<Vec<WatchCheck>, String> {
        check_written(record, self.take()).await
    }

    /// The deliverables a batch of committed events gave a committed
    /// revision (an edit, or an accepted proposal): each noted
    /// ([`Written::Deliverable`]). A registration writes nothing: it is
    /// never noted.
    pub fn note_events(self: &Arc<Self>, record: &Record, events: &[Event]) {
        for event in events {
            let Some(deliverable) = watched_deliverable_change(event) else { continue };
            self.note(record, Written::Deliverable { deliverable, acted_by: event.actor.thread().cloned() });
        }
    }
}

/// The deliverable a committed revision changed, for watched paths: none
/// for any other event, and none for the hub's own first revision of a file
/// registered without one, which changes nothing anyone wrote, so no page is
/// flagged for it.
pub fn watched_deliverable_change(event: &Event) -> Option<DeliverableId> {
    if event.kind != EventKind::DeliverableRevisionCommitted || crate::deliverables::is_initial_revision_event(event) {
        return None;
    }
    event.detail["deliverable"].as_str().and_then(|id| id.parse::<DeliverableId>().ok())
}

/// One project's check of a burst: the paths, relative to the project's
/// folders, that some page watches and is not yet flagged for; the pages
/// that would be flagged; the thread it is committed as (none: the hub);
/// and, in a project of several repositories, the one the paths are in,
/// where that is known ([`repo_written_in`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WatchCheck {
    pub project: ProjectId,
    pub thread: Option<ThreadId>,
    pub repo: Option<String>,
    pub paths: Vec<String>,
    pub pages: Vec<String>,
    /// The record took every piece of it.
    pub committed: bool,
}

static CHECKS: AtomicU64 = AtomicU64::new(1);

/// Whether a thread's `wiki.check_watch_paths` the record refused is sent
/// again as the hub's: only when it failed for a reason that is not a
/// refusal (the store failed, it was full, a row moved under it). A
/// refusal (not allowed, a role that may not, a wall, a bad argument) is
/// never got round as the hub.
pub fn falls_back_to_hub(why: &Rejected) -> bool {
    matches!(why, Rejected::Failed { .. } | Rejected::Full { .. } | Rejected::Conflict { .. } | Rejected::Expect { .. })
}

/// Checks a burst of writes: each named relative to its project's folders,
/// grouped by project, by the thread that wrote it and by repository, and
/// handed to
/// `wiki.check_watch_paths` (at most [`WIKI_CHECK_PATHS_MOST`] paths at a
/// time) only when some page of the project watches one of its paths and
/// is not flagged for it already. A write outside any project, or under no
/// watched path, commits nothing. Committed as the thread that wrote, so a
/// Hive Review's own writes never bring the next review forward; as the
/// hub when a member wrote. A piece the record refuses is said in the
/// hub's log.
pub async fn check_written(record: &Record, writes: Vec<Written>) -> Result<Vec<WatchCheck>, String> {
    if writes.is_empty() {
        return Ok(Vec::new());
    }
    let mut checks = record.read(move |store| plan_checks(store, &writes)).await.map_err(|err| err.to_string())?;
    for check in &mut checks {
        let mut committed = true;
        for piece in check.paths.chunks(WIKI_CHECK_PATHS_MOST) {
            let seq = CHECKS.fetch_add(1, AtomicOrdering::Relaxed);
            // The writer rides in the id, so a check the hub commits in its
            // place (`falls_back_to_hub`) is still known as its doing
            // ([`watch_check_writer`], HM-9b).
            let id = match &check.thread {
                Some(thread) => format!("stale-watch:{}:{}:{seq}:{WATCH_WRITER}{thread}", check.project, crate::files::process_nonce()),
                None => format!("stale-watch:{}:{}:{seq}", check.project, crate::files::process_nonce()),
            };
            let command = Command::WikiCheckWatchPaths(WikiCheckWatchPaths { project: Some(check.project.clone()), paths: piece.to_vec(), repo: check.repo.clone(), commit: None });
            let applied = match &check.thread {
                Some(thread) => match record.apply(Envelope::new(id.clone(), Actor::Thread { thread: thread.clone() }, command.clone())).await {
                    Err(why) if falls_back_to_hub(&why) => record.hub(format!("{id}:hub"), command).await,
                    other => other,
                },
                None => record.hub(id, command).await,
            };
            if let Err(why) = applied {
                committed = false;
                eprintln!("pill-hub: the wiki pages of project {} watching {} written path(s) were not flagged for review: {why}", check.project, piece.len());
            }
        }
        check.committed = committed;
    }
    Ok(checks)
}

/// What [`check_written`] would commit, read in one state of the record.
pub fn plan_checks(store: &SqliteStore, writes: &[Written]) -> Result<Vec<WatchCheck>, pill_record::StoreError> {
    let mut roots = ProjectFolders::default();
    let mut groups: BTreeMap<(ProjectId, Option<ThreadId>, Option<String>), BTreeSet<String>> = BTreeMap::new();
    for written in writes {
        let Some(Resolved { project, thread, repo, paths }) = resolve(store, &mut roots, written)? else { continue };
        if let Some((repo, path)) = repo {
            groups.entry((project.clone(), thread.clone(), Some(repo))).or_default().insert(path);
        }
        groups.entry((project, thread, None)).or_default().extend(paths);
    }
    if groups.is_empty() {
        return Ok(Vec::new());
    }
    let projects: BTreeSet<&ProjectId> = groups.keys().map(|(project, ..)| project).collect();
    let pages: Vec<WikiPage> = store.all::<WikiPage>()?.into_iter().filter(|page| !page.archived && !page.watch_paths.is_empty() && page.project.as_ref().is_some_and(|project| projects.contains(project))).collect();
    let mut checks = Vec::new();
    for ((project, thread, repo), paths) in groups {
        // Matched as the record will: in the repository known, said with it;
        // else in the project's only one, if it has one, and said without.
        let only = match roots.repos(store, &project)?.as_slice() {
            [only] => pill_proto::watch_repo_key(only),
            _ => None,
        };
        let touched: Vec<TouchedPath> = paths
            .iter()
            // One the record refuses, with every path beside it.
            .filter(|path| !pill_proto::path_may_be_address(path))
            .filter_map(|path| TouchedPath::at(path, repo.as_deref()))
            .map(|path| path.assumed_in(only.as_deref()))
            .collect();
        let mut flagged_paths: BTreeSet<String> = BTreeSet::new();
        let mut flagged_pages: Vec<String> = Vec::new();
        for page in pages.iter().filter(|page| page.project.as_ref() == Some(&project)) {
            let hit = page.watches(&touched);
            // Flagged already for every one of these: flagging it again
            // would only spend a revision.
            let fresh: Vec<String> = hit.into_iter().filter(|path| !(page.needs_review && page.review_paths.contains(path))).collect();
            if fresh.is_empty() {
                continue;
            }
            flagged_paths.extend(fresh);
            flagged_pages.push(page.slug.clone());
        }
        if flagged_pages.is_empty() {
            continue;
        }
        checks.push(WatchCheck { project, thread, repo, paths: flagged_paths.into_iter().collect(), pages: flagged_pages, committed: false });
    }
    Ok(checks)
}

/// The folders each project says it works in (its sent folders), and its
/// repositories, read once per check.
#[derive(Default)]
struct ProjectFolders {
    by_project: Option<BTreeMap<ProjectId, Vec<String>>>,
    repos: BTreeMap<ProjectId, Vec<String>>,
}

impl ProjectFolders {
    fn all(&mut self, store: &SqliteStore) -> Result<&BTreeMap<ProjectId, Vec<String>>, pill_record::StoreError> {
        if self.by_project.is_none() {
            let mut by: BTreeMap<ProjectId, Vec<String>> = BTreeMap::new();
            for project in store.all::<Project>()? {
                if project.state == ProjectState::Archived {
                    continue;
                }
                let mut folders: Vec<String> = project.settings.sent.folders.iter().map(|f| f.path.clone()).collect();
                folders.sort();
                folders.dedup();
                self.repos.insert(project.id.clone(), project.settings.repos.into_iter().map(|link| link.repo).collect());
                by.insert(project.id, folders);
            }
            self.by_project = Some(by);
        }
        Ok(self.by_project.as_ref().expect("filled above"))
    }

    fn of(&mut self, store: &SqliteStore, project: &ProjectId) -> Result<Vec<String>, pill_record::StoreError> {
        Ok(self.all(store)?.get(project).cloned().unwrap_or_default())
    }

    fn repos(&mut self, store: &SqliteStore, project: &ProjectId) -> Result<Vec<String>, pill_record::StoreError> {
        self.all(store)?;
        Ok(self.repos.get(project).cloned().unwrap_or_default())
    }
}

/// A thread's own folders: the folder it works in and its task's paths.
fn thread_roots(thread: &Thread) -> Vec<String> {
    let mut roots: Vec<String> = thread.paths.clone();
    if let Some(folder) = thread.folder.as_deref().filter(|folder| !folder.trim().is_empty()) {
        roots.push(folder.to_owned());
    }
    roots
}

/// A write's project, the thread it is committed as, the repository it is
/// in and its path there, where known ([`repo_written_in`]), and its other
/// project-relative paths, which are in no repository by those names.
struct Resolved {
    project: ProjectId,
    thread: Option<ThreadId>,
    repo: Option<(String, String)>,
    paths: Vec<String>,
}

impl Resolved {
    fn of(project: ProjectId, thread: Option<ThreadId>, repo: Option<(String, String)>, mut paths: Vec<String>) -> Resolved {
        if let Some((_, inside)) = &repo {
            paths.retain(|path| path != inside);
        }
        Resolved { project, thread, repo, paths }
    }
}

/// Which of a project's several repositories (`repos`) a written `path` is
/// in, by its key (`pill_proto::repo_key`), and its path there: the one a
/// folder holding it is named for (the project's folders, else the writer's
/// `own`, as [`relative_paths`] names it), or the folder just below one named
/// for none (`web` in `/ws`, beside `/ws/api`); and the one the open items its
/// `threads` claim are in, the path then as the closest folder names it (the
/// last of `paths`). Never a guess, which would flag another repository's
/// pages: none when neither says, either says two, or the two disagree; and
/// none for a project of one repository or none, whose paths need no telling
/// apart.
#[allow(clippy::too_many_arguments)]
fn repo_written_in(store: &SqliteStore, project: &ProjectId, repos: &[String], path: &str, folders: &[String], own: &[String], threads: &[Option<&ThreadId>], paths: &[String]) -> Result<Option<(String, String)>, pill_record::StoreError> {
    if repos.len() < 2 {
        return Ok(None);
    }
    let path = plain(path);
    let keys: BTreeSet<String> = repos.iter().filter_map(|repo| pill_proto::watch_repo_key(repo)).collect();
    let named = |folder: &str| -> Vec<&String> {
        let folder = folder.to_lowercase();
        keys.iter().filter(|key| key.rsplit('/').next() == Some(folder.as_str())).collect()
    };
    // Each folder that holds the path, and the path in it.
    let holding = |roots: &[String]| -> Vec<(String, String)> { roots.iter().filter_map(|root| under(&path, root).map(|inside| (plain(root), inside))).collect() };
    let mut held = holding(folders);
    if held.is_empty() {
        held = holding(own);
    }
    // Each repository a folder is named for, and the path in the closest.
    let mut by_folder: BTreeMap<&String, &str> = BTreeMap::new();
    for (root, inside) in &held {
        let mut found: Vec<(&String, &str)> = named(root.rsplit('/').next().unwrap_or_default()).into_iter().map(|key| (key, inside.as_str())).collect();
        if let (true, Some((below, rest))) = (found.is_empty(), inside.split_once('/')) {
            found = named(below).into_iter().map(|key| (key, rest)).collect();
        }
        for (key, inside) in found {
            let closest = by_folder.entry(key).or_insert(inside);
            if inside.len() < closest.len() {
                *closest = inside;
            }
        }
    }
    let mut claimed: BTreeSet<String> = BTreeSet::new();
    for thread in threads.iter().flatten().collect::<BTreeSet<_>>() {
        let items = store.open_items_claimed_by(thread)?;
        claimed.extend(items.iter().filter(|item| item.project.as_ref() == Some(project)).filter_map(|item| item.repo.as_deref()).filter_map(pill_proto::watch_repo_key));
    }
    let closest = held.iter().map(|(_, inside)| inside).min_by_key(|inside| inside.len()).or(paths.last());
    Ok(match (by_folder.len(), by_folder.pop_first()) {
        (1, Some((folder, inside))) if claimed.is_empty() || claimed.contains(folder) => Some((folder.clone(), inside.to_owned())),
        (0, _) if claimed.len() == 1 => claimed.pop_first().zip(closest.cloned()),
        _ => None,
    })
}

/// The thread a check is committed as: `acted_by`, when it is the
/// project's own; else none (the hub).
fn acting_thread(store: &SqliteStore, acted_by: Option<&ThreadId>, project: &ProjectId) -> Result<Option<ThreadId>, pill_record::StoreError> {
    let Some(thread) = acted_by else { return Ok(None) };
    Ok(store.find::<Thread>(thread.as_str())?.filter(|row| row.project.as_ref() == Some(project)).map(|row| row.id))
}

/// One write's project, writer and project-relative paths; none when it is
/// outside every project or names no path.
fn resolve(store: &SqliteStore, roots: &mut ProjectFolders, written: &Written) -> Result<Option<Resolved>, pill_record::StoreError> {
    match written {
        Written::File { acted_by, context, path } => match context.as_ref().or(acted_by.as_ref()) {
            Some(thread) => {
                let Some(row) = store.find::<Thread>(thread.as_str())? else { return Ok(None) };
                let Some(project) = row.project.clone() else { return Ok(None) };
                let project_folders = roots.of(store, &project)?;
                let own = thread_roots(&row);
                let mut paths = relative_paths(path, &project_folders, &own);
                // A project with no folder, written by a thread with none
                // either: no folder bounds what it writes, so an absolute
                // path is named as the wiki names it. Any folder, the
                // project's or the thread's, is the bound, as above.
                if paths.is_empty() && project_folders.is_empty() && own.is_empty() {
                    paths = unrooted(path);
                }
                if paths.is_empty() {
                    return Ok(None);
                }
                let actor = acting_thread(store, acted_by.as_ref(), &project)?;
                let repo = repo_written_in(store, &project, &roots.repos(store, &project)?, path, &project_folders, &own, &[actor.as_ref(), Some(&row.id)], &paths)?;
                Ok(Some(Resolved::of(project, actor, repo, paths)))
            }
            None => {
                // A member's save for no thread: the project whose folder
                // holds it most closely, if any does. Committed as the hub.
                let mut best: Option<(usize, ProjectId, Vec<String>)> = None;
                for (project, folders) in roots.all(store)? {
                    let Some(depth) = deepest_root(path, folders) else { continue };
                    if best.as_ref().is_none_or(|(at, ..)| depth > *at) {
                        best = Some((depth, project.clone(), relative_paths(path, folders, &[])));
                    }
                }
                let Some((_, project, paths)) = best.filter(|(_, _, paths)| !paths.is_empty()) else { return Ok(None) };
                let repo = repo_written_in(store, &project, &roots.repos(store, &project)?, path, &roots.of(store, &project)?, &[], &[], &paths)?;
                Ok(Some(Resolved::of(project, None, repo, paths)))
            }
        },
        Written::Deliverable { deliverable, acted_by } => {
            let Some(row) = store.find::<Deliverable>(deliverable.as_str())? else { return Ok(None) };
            let (Some(project), DeliverableSource::Node { path, .. }) = (row.project.clone(), &row.source) else { return Ok(None) };
            if row.archived {
                return Ok(None);
            }
            let actor = acting_thread(store, acted_by.as_ref(), &project)?;
            // The folders of the deliverable's own thread and of the thread
            // that wrote it, when that is the project's; never another's.
            let mut own: Vec<String> = Vec::new();
            for thread in [row.thread.as_ref(), actor.as_ref()].into_iter().flatten() {
                if let Some(thread) = store.find::<Thread>(thread.as_str())?.filter(|t| t.project.as_ref() == Some(&project)) {
                    own.extend(thread_roots(&thread));
                }
            }
            let project_folders = roots.of(store, &project)?;
            let paths = relative_paths(path, &project_folders, &own);
            if paths.is_empty() {
                return Ok(None);
            }
            let repo = repo_written_in(store, &project, &roots.repos(store, &project)?, path, &project_folders, &own, &[actor.as_ref(), row.thread.as_ref()], &paths)?;
            Ok(Some(Resolved::of(project, actor, repo, paths)))
        }
    }
}

/// An absolute written path with no folder to name it from: as the wiki
/// names paths ([`pill_proto::norm_path`]); none for a relative path or one
/// that climbs out with `..`.
fn unrooted(path: &str) -> Vec<String> {
    let path = plain(path);
    if path.is_empty() || climbs(&path) || !is_absolute(&path) {
        return Vec::new();
    }
    let path = pill_proto::norm_path(&path);
    if path.is_empty() { Vec::new() } else { vec![path] }
}

fn is_absolute(path: &str) -> bool {
    path.starts_with('/') || path.starts_with('\\') || path.as_bytes().get(1) == Some(&b':')
}

fn plain(path: &str) -> String {
    let path = path.trim();
    let path = path.strip_prefix("file://").unwrap_or(path);
    path.replace('\\', "/").trim_end_matches('/').to_owned()
}

/// Whether a path climbs out with `..` anywhere.
fn climbs(path: &str) -> bool {
    path.split(['/', '\\']).any(|part| part == "..")
}

/// `path` (plain, absolute) relative to `root`, when it is under it.
fn under(path: &str, root: &str) -> Option<String> {
    let root = plain(root);
    if root.is_empty() || !is_absolute(&root) || climbs(&root) {
        return None;
    }
    let rest = path.strip_prefix(root.as_str())?.strip_prefix('/')?;
    let rest = pill_proto::norm_path(rest);
    (!rest.is_empty()).then_some(rest)
}

fn deepest_root(path: &str, roots: &[String]) -> Option<usize> {
    let path = plain(path);
    if climbs(&path) {
        return None;
    }
    roots.iter().filter(|root| under(&path, root).is_some()).map(|root| plain(root).len()).max()
}

/// `path` relative to each of `roots` it is under, the outermost root
/// first.
fn relative_to(path: &str, roots: &[String], out: &mut Vec<String>) {
    let mut found: Vec<(usize, String)> = roots.iter().filter_map(|root| under(path, root).map(|rest| (plain(root).len(), rest))).collect();
    found.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    for (_, rest) in found {
        if out.len() >= RELATIVE_PATHS_MOST {
            break;
        }
        if !out.contains(&rest) {
            out.push(rest);
        }
    }
}

/// A written path as the project's wiki names paths: relative to the
/// project's own folders (the outermost first); only when none holds it,
/// relative to the writer's own folders (`own`: its folder and task
/// paths, never another thread's). At most [`RELATIVE_PATHS_MOST`]. A path
/// already relative is kept as it is, normalized; one under no folder
/// names nothing, and one that climbs out with `..` never names anything.
pub fn relative_paths(path: &str, project_folders: &[String], own: &[String]) -> Vec<String> {
    let path = plain(path);
    if path.is_empty() || climbs(&path) {
        return Vec::new();
    }
    if !is_absolute(&path) {
        let path = pill_proto::norm_path(&path);
        return if path.is_empty() { Vec::new() } else { vec![path] };
    }
    let mut out: Vec<String> = Vec::new();
    relative_to(&path, project_folders, &mut out);
    if out.is_empty() {
        relative_to(&path, own, &mut out);
    }
    out
}

// ================================================================== matcher

/// Who made a decision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecidedBy {
    Owner,
    Agent,
}

/// Something that changed and may leave other threads' work stale.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StaleSourceEvent {
    DecisionChanged { id: String, title: String, statement: String, supersedes: Option<String>, decided_by: DecidedBy, source_thread: Option<ThreadId>, rev: u64 },
    RuleChanged { id: String, text: String, source_thread: Option<ThreadId>, rev: u64 },
    /// `watch_triggered`: the hub flagged the page itself, as files it
    /// watches changed (`WikiNeedsReview`); its reason then names those
    /// files, shown in the notice but never read as the page's topic.
    WikiChanged { slug: String, title: String, stale_reason: Option<String>, watch_triggered: bool, watch_paths: Vec<String>, source_thread: Option<ThreadId>, rev: u64 },
    DeliverableChanged { id: String, path: Option<String>, title: String, source_thread: Option<ThreadId>, rev: u64 },
    FileChanged { path: String, source_thread: Option<ThreadId>, rev: u64 },
    /// Work a thread took on now (Wave HM-10): an item it claimed (or filed
    /// claimed), or a registration naming what it does. `id` is the
    /// leading thread's own id, so one thread's drive is one change however
    /// often it claims or registers; `title` is that thread's title.
    WorkClaimed { id: String, title: String, paths: Vec<String>, item_id: Option<String>, source_thread: Option<ThreadId>, claimed_at: Millis, rev: u64 },
}

/// The kind of a change, for dedupe keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum StaleSourceKind {
    Decision,
    Rule,
    Wiki,
    Deliverable,
    File,
    WorkClaim,
}

impl StaleSourceEvent {
    pub fn kind(&self) -> StaleSourceKind {
        match self {
            StaleSourceEvent::DecisionChanged { .. } => StaleSourceKind::Decision,
            StaleSourceEvent::RuleChanged { .. } => StaleSourceKind::Rule,
            StaleSourceEvent::WikiChanged { .. } => StaleSourceKind::Wiki,
            StaleSourceEvent::DeliverableChanged { .. } => StaleSourceKind::Deliverable,
            StaleSourceEvent::FileChanged { .. } => StaleSourceKind::File,
            StaleSourceEvent::WorkClaimed { .. } => StaleSourceKind::WorkClaim,
        }
    }

    /// The changed thing's own id (a wiki page's slug, a file's path).
    pub fn source_id(&self) -> &str {
        match self {
            StaleSourceEvent::DecisionChanged { id, .. } | StaleSourceEvent::RuleChanged { id, .. } | StaleSourceEvent::DeliverableChanged { id, .. } | StaleSourceEvent::WorkClaimed { id, .. } => id,
            StaleSourceEvent::WikiChanged { slug, .. } => slug,
            StaleSourceEvent::FileChanged { path, .. } => path,
        }
    }

    pub fn source_thread(&self) -> Option<&ThreadId> {
        match self {
            StaleSourceEvent::DecisionChanged { source_thread, .. }
            | StaleSourceEvent::RuleChanged { source_thread, .. }
            | StaleSourceEvent::WikiChanged { source_thread, .. }
            | StaleSourceEvent::DeliverableChanged { source_thread, .. }
            | StaleSourceEvent::FileChanged { source_thread, .. }
            | StaleSourceEvent::WorkClaimed { source_thread, .. } => source_thread.as_ref(),
        }
    }

    pub fn rev(&self) -> u64 {
        match self {
            StaleSourceEvent::DecisionChanged { rev, .. }
            | StaleSourceEvent::RuleChanged { rev, .. }
            | StaleSourceEvent::WikiChanged { rev, .. }
            | StaleSourceEvent::DeliverableChanged { rev, .. }
            | StaleSourceEvent::FileChanged { rev, .. }
            | StaleSourceEvent::WorkClaimed { rev, .. } => *rev,
        }
    }

    /// The paths it touched.
    fn paths(&self) -> Vec<&str> {
        match self {
            StaleSourceEvent::WikiChanged { watch_paths, .. } | StaleSourceEvent::WorkClaimed { paths: watch_paths, .. } => watch_paths.iter().map(String::as_str).collect(),
            StaleSourceEvent::DeliverableChanged { path: Some(path), .. } | StaleSourceEvent::FileChanged { path, .. } => vec![path.as_str()],
            _ => Vec::new(),
        }
    }

    /// The words it says, for topic matching.
    fn text(&self) -> String {
        match self {
            StaleSourceEvent::DecisionChanged { title, statement, .. } => format!("{title}\n{statement}"),
            StaleSourceEvent::RuleChanged { text, .. } => text.clone(),
            StaleSourceEvent::WikiChanged { slug, title, watch_triggered: true, .. } => format!("{}\n{title}", slug.replace(['/', '-', '_'], " ")),
            StaleSourceEvent::WikiChanged { slug, title, stale_reason, .. } => format!("{}\n{title}\n{}", slug.replace(['/', '-', '_'], " "), stale_reason.as_deref().unwrap_or("")),
            StaleSourceEvent::DeliverableChanged { title, .. } | StaleSourceEvent::WorkClaimed { title, .. } => title.clone(),
            StaleSourceEvent::FileChanged { .. } => String::new(),
        }
    }

    /// What it is about, in its own words: a decision's title (its
    /// statement when it has none), a rule's text, a wiki page's slug and
    /// title, a deliverable's title. One shared word alone makes a match
    /// high-confidence only when it is one of these.
    fn topic(&self) -> String {
        match self {
            StaleSourceEvent::DecisionChanged { title, statement, .. } => {
                if title.trim().is_empty() {
                    statement.clone()
                } else {
                    title.clone()
                }
            }
            StaleSourceEvent::RuleChanged { text, .. } => text.clone(),
            StaleSourceEvent::WikiChanged { slug, title, .. } => format!("{}\n{title}", slug.replace(['/', '-', '_'], " ")),
            StaleSourceEvent::DeliverableChanged { title, .. } | StaleSourceEvent::WorkClaimed { title, .. } => title.clone(),
            StaleSourceEvent::FileChanged { .. } => String::new(),
        }
    }

    /// Whether a topic match may make it high-confidence: a decision the
    /// owner made or one that replaces another, any rule change, and a
    /// wiki page someone said is out of date (`stale_reason`). A plain
    /// wiki write, a page the hub flagged as files it watches changed
    /// (high by its paths alone), a deliverable's or a file's words are
    /// medium at most.
    fn may_be_high_by_topic(&self) -> bool {
        match self {
            StaleSourceEvent::DecisionChanged { supersedes, decided_by, .. } => supersedes.is_some() || *decided_by == DecidedBy::Owner,
            StaleSourceEvent::RuleChanged { .. } => true,
            StaleSourceEvent::WikiChanged { stale_reason, watch_triggered, .. } => !watch_triggered && stale_reason.as_deref().is_some_and(|reason| !reason.trim().is_empty()),
            StaleSourceEvent::DeliverableChanged { .. } | StaleSourceEvent::FileChanged { .. } | StaleSourceEvent::WorkClaimed { .. } => false,
        }
    }
}

/// An open thread that a change might bear on, as its registry and its
/// recent work describe it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StaleCandidateThread {
    pub thread_id: ThreadId,
    pub project_id: Option<ProjectId>,
    pub title: String,
    pub short_desc: String,
    /// Whether `short_desc` was written by the hub alone, never a member or
    /// a thread: its copy of the thread's opening request
    /// (`registry::auto_register`), or any other registration of the hub's
    /// own (a discussion's summary, a first turn's title as its
    /// description). A thread that registered and kept those words (its
    /// paths or title alone) wrote none of them. Words it says there are mentions, not the topic the
    /// thread owns ([`classify`]).
    pub short_desc_from_prompt: bool,
    /// Whether its latest registration says it finished (`reason: finish`),
    /// or, at rest holding no live claim of its own or through an ancestor,
    /// a claim it held has ended (HM-15a, [`project_view`]): while at rest
    /// it is told of a change on its next turn, never woken for it
    /// ([`classify`]).
    pub is_finished: bool,
    /// Whether it has rested over [`IDLE_WAKE_MAX_AGE_MS`] since its last
    /// turn, holding no live claim of its own or through an ancestor: like
    /// a finished thread, told of a change on its next turn, never woken
    /// for it ([`classify`]). A thread that never had a turn is aged from
    /// its last piece, else from when it was made, the same.
    pub is_long_idle: bool,
    /// Whether, at rest, its last turn failed, or was interrupted, and no
    /// turn ever wrote a piece (its thread or worktree never made, no node
    /// or sandbox to start it, parked to be tried again for its sandbox, a
    /// member's stop or an edit of its message before it began): its
    /// harness never ran, so a wake only queues another doomed start behind
    /// the first. Told of a change on its next turn, never woken for
    /// it ([`classify`], [`turn_end_wake_target`]), whatever its age or
    /// claims.
    pub is_failed_never_started: bool,
    /// Whether, at rest holding no live claim of its own or through an
    /// ancestor, its last turn was the hub's own (HM-15a). Such a thread
    /// the planner woke itself within [`IDLE_WAKE_MAX_AGE_MS`] is never
    /// woken again until another's turn is its own
    /// ([`StaleDispatchGuard::was_stale_woken`]): a stale wake never starts
    /// the next one. Any other turn of the hub's (a job's end, a wake it
    /// set) leaves it wakeable, as the planner never woke it.
    pub last_turn_by_hub: bool,
    /// Whether, at rest holding no live claim with its last turn the hub's
    /// ([`StaleCandidateThread::last_turn_by_hub`]), the newest message it
    /// was queued is a stale-work wake, as the record keeps it
    /// (`SqliteStore::stale_woken_threads`, HM-16): never woken again until
    /// another's turn is its own, across a hub's restart too, where
    /// [`StaleDispatchGuard::was_stale_woken`] forgets.
    pub last_turn_was_stale_wake: bool,
    /// The paths it works on (its registry's, its task's): relative to a
    /// project folder, or absolute under one ([`PlanContext::project_folders`]).
    pub focus_paths: Vec<String>,
    /// The deliverables it made or works on, by id or by path.
    pub linked_deliverables: Vec<String>,
    /// The items it holds a live claim on itself (never through an
    /// ancestor): a change that names one of them is concrete overlap
    /// ([`MatchReason::ClaimedItem`]), as a path it works on is. Their
    /// `touches` paths are in [`StaleCandidateThread::focus_paths`] already.
    pub claimed_items: Vec<ItemId>,
    /// Words and values from its recent turns, each a phrase of its own.
    pub recent_terms: Vec<String>,
    pub is_running: bool,
    pub memory_enabled: bool,
    pub is_archived: bool,
    pub is_hidden_check_in: bool,
    /// Whether the thread may see the change's source at all
    /// (`Viewer::of` its project's walls).
    pub viewer_can_see_source: bool,
}

/// What one change is planned against: its project, the folders the
/// project works in, who made it, where it came from, and when.
#[derive(Clone, Copy, Debug)]
pub struct PlanContext<'a> {
    pub project: &'a ProjectId,
    /// The folders the project works in, absolute: its sent folders and its
    /// threads' own folders (worktrees), as the caller gathers them. Paths
    /// are compared by the folders below these; an absolute path under none
    /// of them is never matched.
    pub project_folders: &'a [String],
    /// Where the change came from, in plain words (a thread's title, "the
    /// owner").
    pub source_label: &'a str,
    pub policy: ReactivePolicy,
    pub now: Millis,
}

/// How sure the matcher is that a change bears on a thread.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MatchTier {
    Ignore,
    Medium,
    High,
}

/// Why a thread is never told about a change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exclusion {
    SelfThread,
    Archived,
    HiddenCheckIn,
    MemoryOff,
    Walled,
    OtherProject,
}

/// Why a change matched a thread (or did not).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MatchReason {
    Excluded(Exclusion),
    /// A path it touched is, holds or is under one the thread works on,
    /// below the project's folders (never a file beside it).
    PathOverlap { path: String },
    /// The thread works on the changed deliverable itself: its id, or
    /// exactly its path.
    SameDeliverable,
    /// The change names an item the thread holds a live claim on
    /// ([`StaleCandidateThread::claimed_items`]).
    ClaimedItem { item: ItemId },
    /// Rare words, and values, both say. `terms` is what may be shown:
    /// never an id.
    SameTopic { terms: Vec<String>, contradiction: bool },
    BelowFloor,
}

impl MatchReason {
    /// In plain words, for a notice.
    pub fn words(&self) -> String {
        match self {
            MatchReason::PathOverlap { path } => format!("it touches files your work covers ({path})"),
            MatchReason::SameDeliverable => "it is a deliverable you work on".to_owned(),
            MatchReason::ClaimedItem { .. } => "it names a task you hold".to_owned(),
            MatchReason::SameTopic { terms, contradiction } => {
                let shown: Vec<&str> = terms.iter().filter(|term| !looks_like_id(term)).take(5).map(String::as_str).collect();
                match (*contradiction, shown.is_empty()) {
                    (true, false) => format!("it changes a value your work mentions: {}", shown.join(", ")),
                    (true, true) => "it changes a value your work mentions".to_owned(),
                    (false, false) => format!("it is about the same topic: {}", shown.join(", ")),
                    (false, true) => "it is about the same topic".to_owned(),
                }
            }
            MatchReason::Excluded(_) | MatchReason::BelowFloor => "no match".to_owned(),
        }
    }

    /// Whether it is concrete overlap with the thread's own work: the same
    /// deliverable, a path it works on (its task's `touches` included), or
    /// an item it holds. Only such a match wakes an idle thread by default;
    /// a topic match alone never cold-wakes one
    /// ([`ReactivePolicy::wake_idle_topic`], [`Downgrade::TopicOnlyIdle`]).
    pub fn is_concrete_overlap(&self) -> bool {
        matches!(self, MatchReason::SameDeliverable | MatchReason::PathOverlap { .. } | MatchReason::ClaimedItem { .. })
    }
}

/// One thread's match against one change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StaleMatch {
    pub thread_id: ThreadId,
    pub tier: MatchTier,
    /// How strong, to rank matches of one tier (higher first).
    pub score: u32,
    /// How many folders below a project folder a path match goes (0 for
    /// none).
    pub specificity: u32,
    pub reason: MatchReason,
    /// Its thread's [`StaleCandidateThread::last_turn_by_hub`].
    pub last_turn_by_hub: bool,
    /// Its thread's [`StaleCandidateThread::last_turn_was_stale_wake`].
    pub last_turn_was_stale_wake: bool,
}

/// A path match at least this many folders below a project folder is
/// high-confidence; one folder only medium; the project folder itself is
/// no match at all (every change in the project is under it).
pub const HIGH_PATH_DEPTH: u32 = 2;
/// The least score two or more shared words give for a high-confidence
/// topic match ([`classify`]).
pub const HIGH_TOPIC_SCORE: u32 = 300;
/// The least score any topic match needs to be medium.
pub const MEDIUM_TOPIC_SCORE: u32 = 250;
/// The least weight a single shared word needs to make a match
/// high-confidence: used by about a third of the project's threads or
/// fewer ([`TermStats`]).
pub const RARE_WORD_WEIGHT: u32 = 200;
/// A word in more than three quarters of the project's open threads is
/// common there, once there are at least this many: it counts for nothing.
pub const COMMON_AFTER_THREADS: usize = 4;
/// A project of at least this many open threads is large (HM-16): a word
/// half of its threads or more say is common there
/// ([`TermStats::is_common`]), and a high topic match needs a rare word or
/// a code identifier among those it shares ([`classify`]). A smaller
/// project is weighed as before.
pub const LARGE_PROJECT_THREADS: usize = 12;

/// Words that say nothing about a topic in any kind of work: English
/// function words and the verbs and nouns every task and its workflow use.
/// Nothing of any one domain.
const STOPWORDS: &[&str] = &[
    "a", "about", "above", "after", "again", "against", "all", "also", "am", "an", "and", "any", "are", "around", "as", "at", "be", "because", "been", "before", "being", "below", "between", "both", "but", "by", "can", "could", "did", "do",
    "does", "doing", "done", "down", "during", "each", "either", "else", "even", "ever", "every", "few", "for", "from", "further", "get", "gets", "got", "had", "has", "have", "having", "he", "her", "here", "hers", "him", "his", "how",
    "however", "if", "in", "into", "is", "it", "its", "itself", "just", "least", "less", "let", "like", "made", "make", "makes", "making", "many", "may", "me", "might", "more", "most", "much", "must", "my", "near", "need", "needs",
    "neither", "never", "next", "no", "nor", "not", "now", "of", "off", "often", "on", "once", "one", "only", "or", "other", "others", "our", "ours", "out", "over", "own", "per", "please", "rather", "same", "see", "seen", "shall",
    "she", "should", "since", "so", "some", "still", "such", "than", "that", "the", "their", "theirs", "them", "then", "there", "these", "they", "thing", "things", "this", "those", "though", "through", "thus", "to", "too",
    "under", "until", "up", "upon", "us", "very", "via", "was", "way", "we", "well", "were", "what", "when", "where", "whether", "which", "while", "who", "whom", "whose", "why", "will", "with", "within", "without", "would", "yes",
    "yet", "you", "your", "yours", "new", "old", "today", "work", "works", "working", "task", "tasks", "item", "items", "thread", "threads", "update", "updated", "updates", "change", "changed", "changes", "fix", "fixed",
    "fixes", "add", "added", "adds", "use", "used", "uses", "using", "check", "checked", "want", "wants", "keep", "kept", "set", "sets", "put", "run", "runs", "running", "start", "started", "stop", "move", "moved", "going",
    "good", "better", "best", "first", "last", "instead", "able", "sure", "really", "thanks", "okay", "ok", "etc", "said", "says", "say", "tell", "told", "ask", "asked", "think", "know", "look", "looks", "looked",
    "current", "currently", "previous", "previously", "decision", "decided", "decide", "rule", "rules", "message", "system", "note", "notes", "stale", "review", "reviewed", "reviewing", "merge", "merged", "merging",
    "test", "tested", "testing", "build", "built", "building", "ship", "shipped", "shipping", "draft", "ready", "finish", "finished", "step", "steps", "follow", "following", "pending", "open", "opened", "close", "closed",
];

/// Words that say nothing of what a change is about (HM-16): English and
/// calendar words, and the nouns and verbs of any gated workflow. Left out
/// of a change's topic match ([`terms_of`]) beside [`STOPWORDS`], never out
/// of a request's words for duplicate work ([`request_words`]), where a
/// paraphrase of one task keeps every word it shares.
const TOPIC_STOPWORDS: &[&str] = &[
    "already", "back", "always", "actually", "ago", "jan", "feb", "mar", "apr", "jun", "jul", "aug", "sep", "sept", "oct", "nov", "dec", "main", "led", "target", "targets", "code", "approve", "approved", "approving",
    "pass", "passed", "passing", "fail", "failed", "failing", "verify", "verified", "verifying", "status", "round", "rounds", "gate", "gates", "issue", "issues", "tool", "tools", "post", "posts", "path", "paths", "surface",
    "surfaces", "spec", "specs", "receipt", "receipts",
];

/// Words for how a piece of work looks or is captured, never what it is
/// about (a [Pill Issue] of 2026-12-21): a theme, a screenshot's file type,
/// a viewport or pointer class, a capture. Left out of a topic match as the
/// [`TOPIC_STOPWORDS`] are: most UI threads say them all, so a screenshot
/// named `Row fix - Desktop (Light).png` shares them with every other.
/// Words that can name a subject (`sheet`, `theme`) stay topic words:
/// `Share sheet - Tablet (Dark).png` still matches the share sheet thread on
/// both of its words, and one shared word alone, without a shared or
/// contradicted value, never makes a topic match. A size in pixels is left
/// out too, as a word (`1440x900`, [`is_dimensions`]), as a value
/// (`Desktop 1440`, `1440×900`, [`pixel_sizes`]) and as a file's name
/// (`desktop-1440.png`, [`names_only_a_size`]).
const PRESENTATION_WORDS: &[&str] = &[
    "dark", "light", "png", "jpg", "jpeg", "webp", "gif", "avif", "heic", "mp4", "mov", "webm", "desktop", "tablet", "phone", "portrait",
    "landscape", "coarse", "fine", "viewport", "screenshot", "shot",
];

/// Whether a word is a size in pixels (`1440x900`, `834x1194px`): a
/// viewport's or an image's, never a topic. A hex literal (`0x1000`) is
/// none.
fn is_dimensions(word: &str) -> bool {
    word.strip_suffix("px").unwrap_or(word).split_once('x').is_some_and(|(w, h)| !w.is_empty() && !h.is_empty() && !w.starts_with('0') && w.chars().all(|c| c.is_ascii_digit()) && h.chars().all(|c| c.is_ascii_digit()))
}

/// Common viewports, width and height in either order: phones, tablets,
/// then desktops.
const VIEWPORTS: &[(&str, &str)] = &[
    ("320", "568"),
    ("360", "640"),
    ("360", "800"),
    ("375", "667"),
    ("375", "812"),
    ("390", "844"),
    ("393", "852"),
    ("402", "874"),
    ("412", "915"),
    ("414", "896"),
    ("430", "932"),
    ("440", "956"),
    ("744", "1133"),
    ("768", "1024"),
    ("810", "1080"),
    ("820", "1180"),
    ("834", "1112"),
    ("834", "1194"),
    ("1024", "1366"),
    ("1280", "720"),
    ("1280", "800"),
    ("1366", "768"),
    ("1440", "900"),
    ("1512", "982"),
    ("1536", "864"),
    ("1728", "1117"),
    ("1920", "1080"),
    ("2560", "1440"),
    ("3840", "2160"),
];

/// Words that make a [`VIEWPORTS`] number right after them a viewport's
/// (`Desktop 1440`, `iPad at 834`). No word for a capture, which is counted:
/// `Screenshots: 900` states an amount.
const BEFORE_VIEWPORT: &[&str] = &["desktop", "tablet", "phone", "mobile", "ipad", "iphone", "viewport", "dark", "light", "portrait", "landscape", "coarse"];

/// Words that make a [`VIEWPORTS`] number right before them a viewport's
/// (`1440 dark`). No noun that can be counted: `900 screenshots` and
/// `844 desktop installs` state an amount.
const AFTER_VIEWPORT: &[&str] = &["viewport", "wide", "dark", "light", "portrait", "landscape", "coarse"];

/// Words that make the `px` right after them a length, never a viewport's,
/// where one ends a phrase ([`pixel_sizes`]): what is measured, a part of a
/// layout with a width of its own, a verb that states it (`Max width
/// 1440px`, `Sidebar 320px`, `Sheet stays 360px`), the end of a class name
/// (`max-w-[1440px]`). Beside the [`STOPWORDS`] (`Sidebar is 320px`, `down
/// to 390px`).
const BEFORE_LENGTH: &[&str] = &[
    "width", "height", "size", "min", "max", "minimum", "maximum", "breakpoint", "padding", "margin", "gap", "radius", "spacing", "sidebar", "panel", "column", "container", "drawer", "rail", "stay", "remain", "become", "equal", "measure", "w", "h",
];

/// A width or height without its `px`.
fn without_px(side: &str) -> &str {
    side.strip_suffix("px").unwrap_or(side)
}

/// Whether a number is a width or a height of the [`VIEWPORTS`].
fn is_viewport_side(number: &str) -> bool {
    VIEWPORTS.iter().any(|(w, h)| number == *w || number == *h)
}

/// Whether a number is a width of the [`VIEWPORTS`], as they are listed:
/// 640, 720, 800 and 900 are only heights.
fn is_viewport_width(number: &str) -> bool {
    VIEWPORTS.iter().any(|(w, _)| number == *w)
}

/// Whether two numbers are one of the [`VIEWPORTS`], in either order.
fn is_viewport(a: &str, b: &str) -> bool {
    VIEWPORTS.iter().any(|(w, h)| (a, b) == (*w, *h) || (a, b) == (*h, *w))
}

/// The first word of a joined chunk (`dark` in `dark-1`).
fn first_word(chunk: &str) -> Option<&str> {
    chunk.split(|c: char| !c.is_alphanumeric()).next()
}

/// The [`VIEWPORTS`] number at `chunks[at]`, if one is there: how many
/// chunks it takes (`1440 px` is two), and whether it is said in `px`.
fn viewport_side(chunks: &[&str], at: usize) -> Option<(usize, bool)> {
    let chunk = chunks.get(at)?;
    if !is_viewport_side(without_px(chunk)) {
        return None;
    }
    let apart = chunks.get(at + 1) == Some(&"px");
    Some((1 + usize::from(apart), apart || chunk.ends_with("px")))
}

/// Which of a phrase's `chunks` are sizes in pixels, never a value two
/// texts share: both sides of `1440 x 900` or `1440 px x 900 px` (three
/// digits or more, so `2 x 1440 workers` is a count), both of a common
/// viewport said side by side (`1440/900`), and a common viewport's width
/// or height beside a word that says it is one (`Desktop 1440`,
/// `390/834 dark`). In `px`, also after `at` (`at 1440px`), and a width
/// alone in its phrase (`1440px, 390px`) or at its end (`Sheet polish
/// 1440px`), unless the word before says it is a length
/// ([`BEFORE_LENGTH`]). The same number anywhere else (a port, a count, a
/// `320px` sidebar, a `640px` dialog) stays a value.
fn pixel_sizes(chunks: &[&str]) -> Vec<bool> {
    let mut sizes = vec![false; chunks.len()];
    for i in 0..chunks.len() {
        // The `px` of the width may stand apart (`1440 px x 900 px`).
        let x = i + 1 + usize::from(chunks.get(i + 1) == Some(&"px"));
        let (Some(&"x"), Some(h)) = (chunks.get(x), chunks.get(x + 1)) else { continue };
        let (w, h) = (without_px(chunks[i]), without_px(h));
        if w.len() >= 3 && h.len() >= 3 && is_dimensions(&format!("{w}x{h}")) {
            (sizes[i], sizes[x + 1]) = (true, true);
        }
    }
    let says = |words: &[&str], word: Option<&str>| word.is_some_and(|word| words.contains(&stem(word).as_str()));
    // Whether the viewport numbers from `at` on end the phrase, or a word
    // that says they are a viewport's follows them. Read once for all of
    // them: where they end, and the answer.
    let mut stretch = (0, false);
    let mut ends_as_viewport = |at: usize| {
        if at >= stretch.0 {
            let mut end = at;
            while let Some((len, _)) = viewport_side(chunks, end) {
                end += len;
            }
            stretch = (end, end == chunks.len() || says(AFTER_VIEWPORT, first_word(chunks[end])));
        }
        stretch.1
    };
    let mut start = 0;
    while start < chunks.len() {
        // A run of viewport numbers is read as one: `Desktop 1440/900`,
        // `at 1440px and 390px`. After one in `px`, a bare number is in it
        // only as the other side of a viewport (`1440px/900`) or where the
        // phrase goes on to say no count (`390px/834 dark`), else it is one
        // (`at 768px (900 rows)`).
        let (mut end, mut in_px, mut sides) = (start, false, Vec::new());
        loop {
            let joined = in_px && matches!(chunks.get(end), Some(&("and" | "or")));
            let at = end + usize::from(joined);
            match viewport_side(chunks, at) {
                Some((len, px)) if px || !in_px || (!joined && sides.last().is_some_and(|last: &usize| is_viewport(without_px(chunks[*last]), chunks[at]))) || ends_as_viewport(at) => {
                    sides.push(at);
                    end = at + len;
                    in_px |= px;
                }
                _ => break,
            }
        }
        if end == start {
            start += 1;
            continue;
        }
        let before = chunks[..start].iter().rev().find(|chunk| **chunk != "at").and_then(|chunk| chunk.rsplit(|c: char| !c.is_alphanumeric()).next());
        let after = chunks.get(end).and_then(|chunk| first_word(chunk));
        let is_length = || before.is_some_and(|word| is_stopword(word) || BEFORE_LENGTH.contains(&stem(word).as_str()));
        let follows_at = in_px && chunks[..start].last() == Some(&"at");
        if follows_at || says(BEFORE_VIEWPORT, before) || says(AFTER_VIEWPORT, after) {
            sizes[start..end].fill(true);
        } else if in_px && end == chunks.len() && !is_length() {
            for &side in sides.iter().filter(|side| is_viewport_width(without_px(chunks[**side]))) {
                sizes[side] = true;
            }
        }
        for pair in sides.windows(2) {
            if is_viewport(without_px(chunks[pair[0]]), without_px(chunks[pair[1]])) {
                (sizes[pair[0]], sizes[pair[1]]) = (true, true);
            }
        }
        start = end;
    }
    sizes
}

/// Whether a joined chunk (`1440x900.png`, `desktop-1440.png`) is a size in
/// pixels and how it was captured, nothing else: no name two texts share.
/// `issue-1440` and `share-sheet-1440.png` still are.
fn names_only_a_size(chunk: &str) -> bool {
    let is_size = |part: &str| is_dimensions(part) || is_viewport_side(without_px(part));
    let is_capture = |part: &str| {
        let part = stem(part);
        PRESENTATION_WORDS.contains(&part.as_str()) || BEFORE_VIEWPORT.contains(&part.as_str()) || AFTER_VIEWPORT.contains(&part.as_str())
    };
    let parts = || chunk.split(|c: char| !c.is_alphanumeric()).filter(|part| !part.is_empty());
    parts().any(is_size) && parts().all(|part| is_size(part) || is_capture(part))
}

fn is_stopword(word: &str) -> bool {
    STOPWORDS.contains(&word)
}

/// [`is_stopword`], or one of the [`TOPIC_STOPWORDS`] or
/// [`PRESENTATION_WORDS`] when `topic`.
fn says_nothing(word: &str, topic: bool) -> bool {
    is_stopword(word) || (topic && (TOPIC_STOPWORDS.contains(&word) || PRESENTATION_WORDS.contains(&word)))
}

/// Whether a term is shaped like an id, never shown in a notice: a
/// prefixed id (`itm_…`, `thr_…`, `dec_…`), a ULID-like run of letters and
/// digits, or a hex commit hash.
pub fn looks_like_id(term: &str) -> bool {
    let term = term.trim();
    if let Some((prefix, rest)) = term.split_once('_') {
        if (2..=6).contains(&prefix.len()) && prefix.chars().all(|c| c.is_ascii_lowercase()) && rest.len() >= 16 && rest.chars().all(|c| c.is_ascii_alphanumeric()) {
            return true;
        }
    }
    if !term.chars().all(|c| c.is_ascii_alphanumeric()) {
        return false;
    }
    let digits = term.chars().filter(char::is_ascii_digit).count();
    let letters = term.len() - digits;
    let hex = term.len() >= 7 && digits >= 1 && letters >= 1 && term.chars().all(|c| c.is_ascii_hexdigit());
    let ulid_like = term.len() >= 16 && digits >= 3 && letters >= 3;
    hex || ulid_like
}

/// A value a text states: a price, a percentage, a version, a date, an
/// amount with a unit, or a number of two or more digits. `kind` is what
/// makes two values comparable (`$`, `%`, `v`, `date`, a unit such as `d`
/// or `gb`; `#` for a bare number, never compared).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct StatedValue {
    pub kind: String,
    pub value: String,
}

impl StatedValue {
    fn shown(&self) -> String {
        match self.kind.as_str() {
            "%" => format!("{}%", self.value),
            "v" => format!("v{}", self.value),
            "#" | "date" => self.value.clone(),
            kind if kind.chars().all(char::is_alphabetic) => format!("{}{kind}", self.value),
            kind => format!("{kind}{}", self.value),
        }
    }

    fn comparable(&self) -> bool {
        self.kind != "#"
    }
}

/// What a text says, as the matcher compares it: content words (lower
/// case, plural `s` dropped), identifiers (`snake_case`, `kebab-case`,
/// dotted, letters with digits, ids), and stated values.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Terms {
    pub words: BTreeSet<String>,
    pub identifiers: BTreeSet<String>,
    pub values: BTreeSet<StatedValue>,
}

impl Terms {
    /// Every distinct word and identifier, once each.
    fn distinct(&self) -> BTreeSet<&str> {
        self.words.iter().chain(self.identifiers.iter()).map(String::as_str).collect()
    }

    /// Whether `word` is one of its words or identifiers.
    fn says(&self, word: &str) -> bool {
        self.words.contains(word) || self.identifiers.contains(word)
    }
}

const CURRENCIES: &[char] = &['$', '€', '£', '¥', '₹', '₩', '₽', '₺', '₪', '฿'];

fn stem(word: &str) -> String {
    let n = word.chars().count();
    if n > 4 && word.ends_with("ies") {
        return format!("{}y", &word[..word.len() - 3]);
    }
    if n > 3 && word.ends_with('s') && !word.ends_with("ss") && !word.ends_with("us") && !word.ends_with("is") {
        return word[..word.len() - 1].to_owned();
    }
    word.to_owned()
}

fn number_end(text: &str) -> usize {
    let mut end = 0;
    let mut seen_digit = false;
    for (i, c) in text.char_indices() {
        if c.is_ascii_digit() {
            seen_digit = true;
            end = i + 1;
        } else if (c == '.' || c == ',') && seen_digit && text[i + 1..].starts_with(|n: char| n.is_ascii_digit()) {
            continue;
        } else {
            break;
        }
    }
    end
}

fn clean_number(number: &str) -> String {
    let number = number.replace(',', "");
    match number.split_once('.') {
        Some((whole, frac)) if frac.chars().all(|c| c == '0') => whole.to_owned(),
        _ => number,
    }
}

fn value_of(chunk: &str) -> Option<StatedValue> {
    // A date: 2026-12-15.
    let bytes = chunk.as_bytes();
    if chunk.len() == 10 && bytes[4] == b'-' && bytes[7] == b'-' && chunk.chars().enumerate().all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit()) {
        return Some(StatedValue { kind: "date".into(), value: chunk.to_owned() });
    }
    // A price: $29, €1,200.50, $39k.
    if let Some(symbol) = chunk.chars().next().filter(|c| CURRENCIES.contains(c)) {
        let rest = &chunk[symbol.len_utf8()..];
        let end = number_end(rest);
        if end == 0 {
            return None;
        }
        let suffix = &rest[end..];
        let value = format!("{}{}", clean_number(&rest[..end]), if suffix.chars().all(char::is_alphabetic) && suffix.len() <= 2 { suffix } else { "" });
        return Some(StatedValue { kind: symbol.to_string(), value });
    }
    // A version: v2, v3.1.
    if let Some(rest) = chunk.strip_prefix('v') {
        if !rest.is_empty() && rest.starts_with(|c: char| c.is_ascii_digit()) && rest.chars().all(|c| c.is_ascii_digit() || c == '.') {
            return Some(StatedValue { kind: "v".into(), value: rest.trim_end_matches('.').to_owned() });
        }
    }
    let end = number_end(chunk);
    if end == 0 {
        return None;
    }
    let (number, suffix) = (clean_number(&chunk[..end]), &chunk[end..]);
    if suffix == "%" {
        return Some(StatedValue { kind: "%".into(), value: number });
    }
    // An amount with a unit: 30d, 14d, 5gb, 24h, 10k, 2x.
    if !suffix.is_empty() && suffix.chars().count() <= 3 && suffix.chars().all(char::is_alphabetic) {
        return Some(StatedValue { kind: suffix.to_owned(), value: number });
    }
    if suffix.is_empty() && number.chars().filter(char::is_ascii_digit).count() >= 2 {
        return Some(StatedValue { kind: "#".into(), value: number });
    }
    None
}

fn is_identifier(chunk: &str) -> bool {
    let letters = chunk.chars().filter(|c| c.is_alphabetic()).count();
    let digits = chunk.chars().filter(char::is_ascii_digit).count();
    let joined = chunk.trim_matches(|c: char| !c.is_alphanumeric()).chars().any(|c| matches!(c, '_' | '-' | '.'));
    chunk.chars().count() >= 4 && letters >= 2 && (joined || digits > 0)
}

/// What `text` says, as [`Terms`], for a change's topic match. An
/// id-shaped chunk is kept whole as an identifier (it links threads that
/// name it) and never split into words.
pub fn terms_of(text: &str) -> Terms {
    terms_with(text, true)
}

/// [`terms_of`]; `topic`: the [`TOPIC_STOPWORDS`], [`PRESENTATION_WORDS`]
/// and [`pixel_sizes`] are left out too.
fn terms_with(text: &str, topic: bool) -> Terms {
    let mut terms = Terms::default();
    let mut lower = text.to_lowercase();
    if topic {
        lower = bracketed_sizes(&ascii_times(&lower));
    }
    let kept = |c: char| c.is_alphanumeric() || CURRENCIES.contains(&c) || matches!(c, '.' | '%' | '_' | '-' | ',');
    // By phrase, so a number is never read beside another one's word or
    // number (`port 1440, 900 tickets`).
    for phrase in lower.split(['\n', ';']).flat_map(|part| part.split(". ")).flat_map(|part| part.split(", ")) {
        let chunks: Vec<&str> = phrase.split(|c: char| !kept(c)).map(|chunk| chunk.trim_matches(|c: char| matches!(c, '.' | ',' | '-' | '_'))).filter(|chunk| !chunk.is_empty()).collect();
        let sizes = if topic { pixel_sizes(&chunks) } else { vec![false; chunks.len()] };
        for (chunk, _) in chunks.into_iter().zip(sizes).filter(|(_, is_size)| !is_size) {
            read_chunk(chunk, topic, &mut terms);
        }
    }
    terms
}

/// `text` with the `×` of a size in pixels written `x`, as it is typed
/// (`1440×900`, `1440 × 900` → `1440x900`): one between two whole numbers,
/// of three digits or more if spaced. Any other parts words (`×1.334`,
/// `30× faster`, `3 × 1440 workers`).
fn ascii_times(text: &str) -> String {
    let blank = |c: char| c.is_whitespace() && c != '\n';
    let digit = |c: char| c.is_ascii_digit();
    let mut parts = text.split('×');
    let mut out = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let (left, right) = (out.trim_end_matches(blank), part.trim_start_matches(blank));
        let (before, after) = (left.trim_end_matches(digit), right.trim_start_matches(digit));
        let (w, h) = (left.len() - before.len(), right.len() - after.len());
        let whole = !before.ends_with(['.', 'x']) && !after.strip_prefix('.').is_some_and(|rest| rest.starts_with(digit));
        let least = if left.len() == out.len() && right.len() == part.len() { 1 } else { 3 };
        if whole && w >= least && h >= least {
            let end = left.len();
            out.truncate(end);
            out.push('x');
            out.push_str(right);
        } else {
            out.push(' ');
            out.push_str(part);
        }
    }
    out
}

/// `text` with one of the [`VIEWPORTS`] in brackets (`(1440, 900)`) written
/// `1440x900`, so its comma never parts it in two phrases.
fn bracketed_sizes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find(['(', '[']) {
        let (head, tail) = rest.split_at(open + 1);
        out.push_str(head);
        rest = tail;
        let Some(close) = tail.find([')', ']']) else { break };
        let Some((w, h)) = tail[..close].split_once(',') else { continue };
        let (w, h) = (without_px(w.trim()).trim_end(), without_px(h.trim()).trim_end());
        if is_viewport(w, h) {
            out.push_str(&format!("{w}x{h}"));
            rest = &tail[close..];
        }
    }
    out.push_str(rest);
    out
}

/// Adds what one chunk of a text says to `terms` ([`terms_with`]).
fn read_chunk(chunk: &str, topic: bool, terms: &mut Terms) {
    if let Some(value) = value_of(chunk) {
        terms.values.insert(value);
        return;
    }
    if looks_like_id(chunk) {
        terms.identifiers.insert(chunk.to_owned());
        return;
    }
    if is_identifier(chunk) && !(topic && (is_dimensions(chunk) || names_only_a_size(chunk))) {
        terms.identifiers.insert(chunk.to_owned());
    }
    for word in chunk.split(|c: char| !c.is_alphanumeric()) {
        if word.chars().count() < 3 || word.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        // A viewport's side in a joined chunk (`desktop-1440px.png`) is no
        // value, as its bare number is none (`desktop-1440.png`).
        if topic && word.strip_suffix("px").is_some_and(is_viewport_side) {
            continue;
        }
        if let Some(value) = value_of(word) {
            terms.values.insert(value);
            continue;
        }
        if says_nothing(word, topic) || looks_like_id(word) || (topic && is_dimensions(word)) {
            continue;
        }
        let stemmed = stem(word);
        if !says_nothing(&stemmed, topic) {
            terms.words.insert(stemmed);
        }
    }
}

/// The phrases a candidate's own words fall into: its title, each clause
/// of its description, each recent term. A value contradicts a change only
/// when a shared word sits in the same phrase. A viewport in brackets is
/// joined first ([`bracketed_sizes`]), so its comma never cuts it in two.
fn clauses(target: &StaleCandidateThread) -> Vec<String> {
    let mut out = Vec::new();
    for text in [target.title.as_str(), target.short_desc.as_str()].into_iter().chain(target.recent_terms.iter().map(String::as_str)) {
        let mut text = bracketed_sizes(&text.to_lowercase());
        for cut in [", ", ". ", ": ", "; ", " — ", " – ", " - ", " / ", " | "] {
            text = text.replace(cut, "\n");
        }
        out.extend(text.split(['\n', ';', '|']).map(str::trim).filter(|clause| !clause.is_empty()).map(str::to_owned));
    }
    out
}

fn candidate_terms(target: &StaleCandidateThread) -> Terms {
    let mut text = format!("{}\n{}", target.title, target.short_desc);
    for term in &target.recent_terms {
        text.push('\n');
        text.push_str(term);
    }
    terms_of(&text)
}

/// How many of a project's candidate threads say each word, each thread
/// counted once: the rarer, the more a shared word says.
#[derive(Clone, Debug, Default)]
pub struct TermStats {
    threads: usize,
    seen_in: HashMap<String, usize>,
    /// Words that count for nothing whoever says them: the project's own
    /// name's ([`project_words`], HM-16).
    ignored: BTreeSet<String>,
}

impl TermStats {
    pub fn of(candidates: &[StaleCandidateThread]) -> TermStats {
        TermStats::of_in(candidates, &BTreeSet::new())
    }

    /// [`TermStats::of`], every word of `ignored` (the project's own name's,
    /// [`project_words`]) common whoever says it (HM-16).
    pub fn of_in(candidates: &[StaleCandidateThread], ignored: &BTreeSet<String>) -> TermStats {
        let said: Vec<Terms> = candidates.iter().map(candidate_terms).collect();
        TermStats::of_terms(said.iter(), ignored)
    }

    /// [`TermStats::of_in`] of threads whose words were read already.
    fn of_terms<'t>(said: impl Iterator<Item = &'t Terms>, ignored: &BTreeSet<String>) -> TermStats {
        let mut stats = TermStats { threads: 0, seen_in: HashMap::new(), ignored: ignored.clone() };
        for terms in said {
            stats.threads += 1;
            for word in terms.distinct() {
                match stats.seen_in.get_mut(word) {
                    Some(seen) => *seen += 1,
                    None => {
                        stats.seen_in.insert(word.to_owned(), 1);
                    }
                }
            }
        }
        stats
    }

    /// How many candidate threads say `word`.
    pub fn seen_in(&self, word: &str) -> usize {
        self.seen_in.get(word).copied().unwrap_or(0)
    }

    /// Whether `word` is said by more than three quarters of the threads
    /// (once there are [`COMMON_AFTER_THREADS`]): project-wide boilerplate
    /// (4 of 4, 4 of 5, 5 of 6, 8 of 10) that then counts for nothing. A
    /// subsystem most threads share but not nearly all (3 of 4, 4 of 6,
    /// 7 of 10) still counts, weighed by its rarity ([`TermStats::weight`]).
    /// In a large project ([`LARGE_PROJECT_THREADS`] or more, HM-16) half
    /// of its threads or more is boilerplate (6 of 12, 20 of 40). A word of
    /// the project's own name ([`TermStats::of_in`]) always is.
    pub fn is_common(&self, word: &str) -> bool {
        self.ignored.contains(word) || common_among(self.seen_in(word), self.threads)
    }

    /// How many threads were weighed.
    pub fn threads(&self) -> usize {
        self.threads
    }

    /// A shared word's weight: 100, plus 100 times the log of how rare it is.
    pub fn weight(&self, word: &str) -> u32 {
        weight_among(self.seen_in(word), self.threads)
    }
}

/// [`TermStats::is_common`], of a word `seen` of `threads` threads say.
fn common_among(seen: usize, threads: usize) -> bool {
    if threads >= LARGE_PROJECT_THREADS {
        return seen * 2 >= threads;
    }
    threads >= COMMON_AFTER_THREADS && seen * 4 > threads * 3
}

/// [`TermStats::weight`], of a word `seen` of `threads` threads say.
fn weight_among(seen: usize, threads: usize) -> u32 {
    let rare = ((threads as f64 + 1.0) / (seen as f64 + 1.0)).ln().max(0.0);
    100 + (rare * 100.0).round() as u32
}

/// How rare each word one change says is among the threads it is weighed
/// against: what [`classify`] asks of [`TermStats`], read once for the
/// change's own words, so the threads a change leaves out are taken off
/// these few counts alone, never off a copy of every word's.
struct Rarity<'a> {
    ignored: &'a BTreeSet<String>,
    threads: usize,
    seen: HashMap<&'a str, usize>,
}

impl<'a> Rarity<'a> {
    fn of(stats: &'a TermStats, said: &'a Terms) -> Rarity<'a> {
        Rarity { ignored: &stats.ignored, threads: stats.threads, seen: said.distinct().into_iter().map(|word| (word, stats.seen_in(word))).collect() }
    }

    /// One thread more is weighed.
    fn add(&mut self, theirs: &Terms) {
        self.threads += 1;
        for (word, seen) in &mut self.seen {
            *seen += usize::from(theirs.says(word));
        }
    }

    /// One thread weighed is left out.
    fn leave_out(&mut self, theirs: &Terms) {
        self.threads -= 1;
        for (word, seen) in &mut self.seen {
            *seen -= usize::from(theirs.says(word));
        }
    }

    fn seen_in(&self, word: &str) -> usize {
        self.seen.get(word).copied().unwrap_or(0)
    }

    fn is_common(&self, word: &str) -> bool {
        self.ignored.contains(word) || common_among(self.seen_in(word), self.threads)
    }

    fn weight(&self, word: &str) -> u32 {
        weight_among(self.seen_in(word), self.threads)
    }
}

/// A path's folders below the project's ([`anchored`]), read once.
type Anchored = Option<Vec<String>>;

/// What one change says, read once for every thread it is held against.
struct SourceTerms<'a> {
    source: &'a StaleSourceEvent,
    said: Terms,
    topic: Terms,
    /// Its paths ([`StaleSourceEvent::paths`]), in order.
    paths: Vec<Anchored>,
    /// The changed deliverable's own path, below a project folder.
    deliverable: Anchored,
    /// Its words and its topic, lower-cased, when they name an item at all
    /// ([`claimed_item_named`]).
    naming: Option<String>,
}

impl<'a> SourceTerms<'a> {
    fn of(source: &'a StaleSourceEvent, project_folders: &[String]) -> SourceTerms<'a> {
        let deliverable = match source {
            StaleSourceEvent::DeliverableChanged { path, .. } => path.as_deref().and_then(|path| anchored(path, project_folders)).filter(|parts| !parts.is_empty()),
            _ => None,
        };
        let (text, topic) = (source.text(), source.topic());
        let naming = Some(format!("{text}\n{topic}").to_ascii_lowercase()).filter(|said| said.contains("itm_"));
        SourceTerms { source, said: terms_of(&text), topic: terms_of(&topic), naming, paths: source.paths().into_iter().map(|path| anchored(path, project_folders)).collect(), deliverable }
    }
}

/// What one candidate thread says and works on, read once for every change
/// it is held against.
struct TargetTerms<'a> {
    target: &'a StaleCandidateThread,
    /// Everything it says ([`candidate_terms`]).
    said: Terms,
    /// What it says of itself: its title, and the description it registered
    /// ([`StaleCandidateThread::short_desc_from_prompt`]).
    declared: Terms,
    focus: Vec<Anchored>,
    linked: Vec<Anchored>,
    /// Each of its phrases ([`clauses`]), read when first a change states a
    /// value beside a word it says.
    phrases: OnceLock<Vec<Terms>>,
}

impl<'a> TargetTerms<'a> {
    fn of(target: &'a StaleCandidateThread, project_folders: &[String]) -> TargetTerms<'a> {
        let mut declared = terms_of(&target.title);
        if !target.short_desc_from_prompt {
            let registered = terms_of(&target.short_desc);
            declared.words.extend(registered.words);
            declared.identifiers.extend(registered.identifiers);
        }
        let below = |paths: &[String]| paths.iter().map(|path| anchored(path, project_folders)).collect();
        TargetTerms { target, said: candidate_terms(target), declared, focus: below(&target.focus_paths), linked: below(&target.linked_deliverables), phrases: OnceLock::new() }
    }

    fn phrases(&self) -> &[Terms] {
        self.phrases.get_or_init(|| clauses(self.target).iter().map(|clause| terms_of(clause)).collect())
    }
}

/// A path's folders below the outermost project folder holding it; a
/// relative path's own folders (relative paths name paths below a project
/// folder). `None` for an absolute path under no project folder, or one
/// that climbs out with `..`.
fn anchored(path: &str, project_folders: &[String]) -> Option<Vec<String>> {
    let path = plain(path);
    if path.is_empty() || climbs(&path) {
        return None;
    }
    let parts = |rest: &str| -> Vec<String> { pill_proto::norm_path(rest).split('/').filter(|part| !part.is_empty() && *part != ".").map(str::to_owned).collect() };
    if !is_absolute(&path) {
        return Some(parts(&path));
    }
    let mut best: Option<(usize, Vec<String>)> = None;
    for root in project_folders {
        let root = plain(root);
        if root.is_empty() || !is_absolute(&root) || climbs(&root) {
            continue;
        }
        let rest = if path == root { Some("") } else { path.strip_prefix(root.as_str()).and_then(|rest| rest.strip_prefix('/')) };
        if let Some(rest) = rest {
            if best.as_ref().is_none_or(|(at, _)| root.len() < *at) {
                best = Some((root.len(), parts(rest)));
            }
        }
    }
    best.map(|(_, parts)| parts)
}

/// How many folders below a project folder two paths overlap, or `None`:
/// only when one is the other or a folder holding it (the shorter one's
/// depth; 0 when it is the project folder itself). Two files side by side
/// in one folder never overlap (`src/a.rs` and `src/b.rs` are other work).
/// Both are first named below `project_folders`
/// ([`PlanContext::project_folders`]); an absolute path under none of them
/// overlaps nothing.
pub fn path_overlap(a: &str, b: &str, project_folders: &[String]) -> Option<u32> {
    overlap_depth(&anchored(a, project_folders)?, &anchored(b, project_folders)?)
}

/// [`path_overlap`] of two paths named below the project's folders.
fn overlap_depth(a: &[String], b: &[String]) -> Option<u32> {
    let shorter = a.len().min(b.len());
    (a[..shorter] == b[..shorter]).then_some(shorter as u32)
}

fn exclusion(project: &ProjectId, source: &StaleSourceEvent, target: &StaleCandidateThread) -> Option<Exclusion> {
    if source.source_thread() == Some(&target.thread_id) {
        return Some(Exclusion::SelfThread);
    }
    standing_exclusion(project, target)
}

/// Why a thread is told of no change at all, whichever it is.
fn standing_exclusion(project: &ProjectId, target: &StaleCandidateThread) -> Option<Exclusion> {
    if target.project_id.as_ref() != Some(project) {
        return Some(Exclusion::OtherProject);
    }
    if target.is_archived {
        return Some(Exclusion::Archived);
    }
    if target.is_hidden_check_in {
        return Some(Exclusion::HiddenCheckIn);
    }
    if !target.memory_enabled {
        return Some(Exclusion::MemoryOff);
    }
    if !target.viewer_can_see_source {
        return Some(Exclusion::Walled);
    }
    None
}

/// The deepest path overlap of a change with a thread (at least one folder
/// below a project folder), and the path, as shown.
fn path_match(source: &SourceTerms<'_>, target: &TargetTerms<'_>) -> Option<(u32, String)> {
    let mut best: Option<(u32, &[String])> = None;
    for changed in source.paths.iter().flatten() {
        for theirs in target.focus.iter().chain(&target.linked).flatten() {
            let Some(depth) = overlap_depth(changed, theirs).filter(|depth| *depth >= 1) else { continue };
            if best.is_none_or(|(at, _)| depth > at) {
                best = Some((depth, changed));
            }
        }
    }
    best.map(|(depth, changed)| (depth, changed.join("/")))
}

/// The first item the thread holds a live claim on that the change names
/// in its words or its topic (an `itm_` id, case-insensitive).
fn claimed_item_named(source: &SourceTerms<'_>, target: &StaleCandidateThread) -> Option<ItemId> {
    let said = source.naming.as_ref()?;
    target.claimed_items.iter().find(|item| said.contains(&item.as_str().to_ascii_lowercase())).cloned()
}

/// Whether the thread works on the changed deliverable itself: by its id,
/// or by exactly its path.
fn same_deliverable(source: &SourceTerms<'_>, target: &TargetTerms<'_>) -> bool {
    let StaleSourceEvent::DeliverableChanged { id, .. } = source.source else { return false };
    target.target.linked_deliverables.iter().any(|linked| linked == id) || (source.deliverable.is_some() && target.linked.contains(&source.deliverable))
}

/// How a change bears on one thread, in three tiers, deterministically.
///
/// - [`MatchTier::Ignore`] always for the thread that made the change, an
///   archived thread, a hidden check-in, a thread with memory off, one that
///   may not see the change, or another project's.
/// - [`MatchTier::High`]: the thread works on the changed deliverable (its
///   id or exact path); a path it touched overlaps one the thread works on
///   at least [`HIGH_PATH_DEPTH`] folders below a project folder
///   ([`path_overlap`]); or, for an owner's or superseding decision, a rule
///   or a wiki page flagged stale, two or more rare shared words scoring
///   [`HIGH_TOPIC_SCORE`], or one word of the change's own topic (or an
///   identifier) used by few threads ([`RARE_WORD_WEIGHT`]) together with a
///   shared value, or a value it contradicts in the same phrase (`$29`
///   against `$39`) — each only for a thread owning the topic: one shared
///   word is in its title, or in a description it registered itself
///   ([`StaleCandidateThread::short_desc_from_prompt`]).
/// - [`MatchTier::Medium`]: a path overlap one folder deep; or a topic
///   match scoring [`MEDIUM_TOPIC_SCORE`] of two shared words, or of one
///   with a shared or contradicted value (so a high topic match of a
///   thread that only mentions the topic).
/// - Else [`MatchTier::Ignore`]: a thread whose path is the project folder
///   itself is no match by path, as every change is under it.
///
/// A finished thread at rest ([`StaleCandidateThread::is_finished`]), one
/// long idle ([`StaleCandidateThread::is_long_idle`]), or one whose only
/// turn failed, or was interrupted, before it began
/// ([`StaleCandidateThread::is_failed_never_started`]), is medium at most,
/// whatever matched: told on its next turn, never woken.
pub fn classify(ctx: &PlanContext<'_>, source: &StaleSourceEvent, target: &StaleCandidateThread, stats: &TermStats) -> StaleMatch {
    let source = SourceTerms::of(source, ctx.project_folders);
    classify_read(ctx.project, &source, &TargetTerms::of(target, ctx.project_folders), &Rarity::of(stats, &source.said))
}

/// [`classify`], of a change and a thread whose words were read already.
fn classify_read(project: &ProjectId, source: &SourceTerms<'_>, target: &TargetTerms<'_>, rarity: &Rarity<'_>) -> StaleMatch {
    let mut found = classify_open(project, source, target, rarity);
    let row = target.target;
    if found.tier == MatchTier::High && !row.is_running && (row.is_finished || row.is_long_idle || row.is_failed_never_started) {
        found.tier = MatchTier::Medium;
    }
    found
}

/// [`classify_read`], as if the thread had neither finished nor long rested.
fn classify_open(project: &ProjectId, source: &SourceTerms<'_>, target: &TargetTerms<'_>, stats: &Rarity<'_>) -> StaleMatch {
    let row = target.target;
    let thread_id = row.thread_id.clone();
    let (last_turn_by_hub, last_turn_was_stale_wake) = (row.last_turn_by_hub, row.last_turn_was_stale_wake);
    let found = |thread_id: ThreadId, tier, score, specificity, reason| StaleMatch { thread_id, tier, score, specificity, reason, last_turn_by_hub, last_turn_was_stale_wake };
    let ignore = |reason| found(thread_id.clone(), MatchTier::Ignore, 0, 0, reason);
    if let Some(why) = exclusion(project, source.source, row) {
        return ignore(MatchReason::Excluded(why));
    }
    if same_deliverable(source, target) {
        return found(thread_id, MatchTier::High, 2_000, 0, MatchReason::SameDeliverable);
    }
    if let Some((depth, path)) = path_match(source, target) {
        let tier = if depth >= HIGH_PATH_DEPTH { MatchTier::High } else { MatchTier::Medium };
        return found(thread_id, tier, 1_000 + 100 * depth, depth, MatchReason::PathOverlap { path });
    }
    if let Some(item) = claimed_item_named(source, row) {
        // Naming a claimed item is concrete overlap, but only a source that
        // may be high by its topic (an owner's or a superseding decision, a
        // rule, a page said to be stale) makes it high: an agent's own
        // decision or a deliverable's title naming the item is medium, told
        // on the thread's next turn, never a cold wake.
        let tier = if source.source.may_be_high_by_topic() { MatchTier::High } else { MatchTier::Medium };
        return found(thread_id, tier, 1_500, 0, MatchReason::ClaimedItem { item });
    }
    let (said, topic, theirs) = (&source.said, &source.topic, &target.said);
    if said.words.is_empty() && said.identifiers.is_empty() {
        return ignore(MatchReason::BelowFloor);
    }
    // A compound both say (`gemini-led`, `native-v1`, `orbix_mobile_app`)
    // counts once (HM-16): the words it is made of are not counted again
    // beside it. Said joined on one side alone, its words still count.
    let shared_idents: BTreeSet<&String> = said.identifiers.intersection(&theirs.identifiers).filter(|word| !stats.is_common(word)).collect();
    let in_compounds: BTreeSet<String> = shared_idents.iter().flat_map(|id| compound_words(id)).collect();
    let mut shared: Vec<String> = said
        .words
        .intersection(&theirs.words)
        .filter(|word| !stats.is_common(word) && !in_compounds.contains(*word))
        .chain(shared_idents.iter().copied())
        .cloned()
        .collect();
    shared.sort();
    shared.dedup();
    // Nothing shared is no match, whatever values both state.
    if shared.is_empty() {
        return ignore(MatchReason::BelowFloor);
    }
    // A code identifier (an id, a file, a snake-case symbol) is worth more
    // than a word, and may match alone; a hyphenated phrase is a word.
    let is_code_ident = |word: &str| said.identifiers.contains(word) && (looks_like_id(word) || is_file_like_identifier(word));
    // One word alone: rare among the threads, long or a code identifier,
    // and what the change is about (its topic) or a code identifier.
    let strong = shared
        .iter()
        .any(|word| stats.weight(word) >= RARE_WORD_WEIGHT && (is_code_ident(word) || word.chars().count() >= 5) && (is_code_ident(word) || topic.words.contains(word) || topic.identifiers.contains(word)));
    let same_values: Vec<&StatedValue> = said.values.intersection(&theirs.values).collect();
    let comparable_kinds: BTreeSet<&str> = said.values.iter().filter(|v| v.comparable()).map(|v| v.kind.as_str()).collect();
    // A different value of a kind the change states, in the same phrase as
    // a word both say.
    let mut contradicted: BTreeSet<StatedValue> = BTreeSet::new();
    if !comparable_kinds.is_empty() {
        for phrase in target.phrases() {
            if !shared.iter().any(|word| phrase.says(word)) {
                continue;
            }
            contradicted.extend(phrase.values.iter().filter(|v| v.comparable() && comparable_kinds.contains(v.kind.as_str()) && !said.values.contains(*v)).cloned());
        }
    }
    let contradiction = !contradicted.is_empty();
    let numeric = !same_values.is_empty() || contradiction;
    let score: u32 = shared.iter().map(|word| stats.weight(word) + if is_code_ident(word) { 100 } else { 0 }).sum::<u32>() + 150 * same_values.len() as u32 + if contradiction { 100 } else { 0 };
    // High by topic only for a thread that owns it: a shared word is in its
    // title or in the description it registered, never only in the words
    // it mentions (its recent turns, or its opening request the hub copied
    // as its description). A thread that only mentions it stays medium.
    let owns_topic = shared.iter().any(|word| target.declared.says(word));
    // In a large project (HM-16), words alone never make a topic match
    // high unless one is rare there or a code identifier.
    let distinctive = stats.threads < LARGE_PROJECT_THREADS || shared.iter().any(|word| stats.weight(word) >= RARE_WORD_WEIGHT || is_code_ident(word));
    let high = source.source.may_be_high_by_topic() && owns_topic && ((shared.len() >= 2 && score >= HIGH_TOPIC_SCORE && distinctive) || (strong && numeric));
    let medium = score >= MEDIUM_TOPIC_SCORE && (shared.len() >= 2 || numeric);
    let tier = if high {
        MatchTier::High
    } else if medium {
        MatchTier::Medium
    } else {
        return ignore(MatchReason::BelowFloor);
    };
    let mut terms: Vec<String> = shared.into_iter().filter(|word| !looks_like_id(word)).collect();
    terms.extend(same_values.iter().map(|value| value.shown()));
    terms.extend(contradicted.iter().map(StatedValue::shown));
    found(thread_id, tier, score, 0, MatchReason::SameTopic { terms, contradiction })
}

/// The words a compound identifier is made of, as [`terms_of`] reads each
/// (`gemini-led` → `gemini`, `led`): what one shared compound would
/// otherwise count again beside itself (HM-16).
fn compound_words(id: &str) -> impl Iterator<Item = String> + '_ {
    id.split(|c: char| !c.is_alphanumeric()).filter(|word| word.chars().count() >= 3).map(stem)
}

/// [`rank`] for a change of the project named `project_name`: the words of
/// its name ([`project_words`]) count for nothing in any match (HM-16), as
/// every thread of it says them.
pub fn rank_in_project(ctx: &PlanContext<'_>, project_name: &str, source: &StaleSourceEvent, candidates: &[StaleCandidateThread]) -> Vec<(StaleMatch, bool)> {
    rank_with(ctx, source, candidates, &project_words(project_name))
}

/// Every candidate's match, ranked: high before medium, a running thread
/// before an idle one, the higher score and deeper path first, then by
/// thread id; ignored ones left out.
pub fn rank(ctx: &PlanContext<'_>, source: &StaleSourceEvent, candidates: &[StaleCandidateThread]) -> Vec<(StaleMatch, bool)> {
    rank_with(ctx, source, candidates, &BTreeSet::new())
}

/// [`rank`], the words of `ignored` counting for nothing.
fn rank_with(ctx: &PlanContext<'_>, source: &StaleSourceEvent, candidates: &[StaleCandidateThread], ignored: &BTreeSet<String>) -> Vec<(StaleMatch, bool)> {
    ProjectRanking::new(ctx.project, ctx.project_folders, candidates, ignored).rank(source, &[], None)
}

/// A project's candidate threads read once ([`TargetTerms`]), to rank
/// every change of a batch against (itm_01MAFXSKHYD5857DZAHBZ40MCM): each
/// ranked exactly as [`rank_in_project`] ranks it alone, its threads' words
/// never read, nor the threads copied, again. A change costs its own words
/// and paths against each thread's.
pub struct ProjectRanking<'a> {
    project: &'a ProjectId,
    folders: &'a [String],
    /// Each candidate, and whether it is weighed ([`standing_exclusion`]).
    candidates: Vec<(TargetTerms<'a>, bool)>,
    /// How many of those weighed say each word.
    stats: TermStats,
}

impl<'a> ProjectRanking<'a> {
    /// The words of `ignored` count for nothing ([`TermStats::of_in`]).
    pub fn new(project: &'a ProjectId, folders: &'a [String], candidates: &'a [StaleCandidateThread], ignored: &BTreeSet<String>) -> ProjectRanking<'a> {
        let candidates: Vec<(TargetTerms<'a>, bool)> = candidates.iter().map(|c| (TargetTerms::of(c, folders), standing_exclusion(project, c).is_none())).collect();
        let stats = TermStats::of_terms(candidates.iter().filter(|(_, weighed)| *weighed).map(|(c, _)| &c.said), ignored);
        ProjectRanking { project, folders, candidates, stats }
    }

    /// [`rank_in_project`] of `source` against the candidates less `skip`
    /// and, given `only`, those it does not hold: neither matched nor
    /// weighed, as if they were not there.
    pub fn rank(&self, source: &StaleSourceEvent, skip: &[ThreadId], only: Option<&dyn Fn(&ThreadId) -> bool>) -> Vec<(StaleMatch, bool)> {
        let read = SourceTerms::of(source, self.folders);
        let asked = |c: &TargetTerms<'_>| !skip.contains(&c.target.thread_id) && only.is_none_or(|only| only(&c.target.thread_id));
        // The thread that made the change is never weighed ([`exclusion`]).
        let own = |c: &TargetTerms<'_>| source.source_thread() == Some(&c.target.thread_id);
        let mut rarity = Rarity::of(&self.stats, &read.said);
        let weighed = self.candidates.iter().filter(|(_, weighed)| *weighed).map(|(c, _)| c);
        if only.is_none() {
            // Nearly every thread is weighed: the few left out come off.
            weighed.filter(|c| own(c) || !asked(c)).for_each(|c| rarity.leave_out(&c.said));
        } else {
            rarity.threads = 0;
            rarity.seen.values_mut().for_each(|seen| *seen = 0);
            weighed.filter(|c| !own(c) && asked(c)).for_each(|c| rarity.add(&c.said));
        }
        let mut found: Vec<(StaleMatch, bool)> =
            self.candidates.iter().filter(|(c, _)| asked(c)).map(|(c, _)| (classify_read(self.project, &read, c, &rarity), c.target.is_running)).filter(|(m, _)| m.tier != MatchTier::Ignore).collect();
        found.sort_by(|(a, a_running), (b, b_running)| {
            b.tier
                .cmp(&a.tier)
                .then_with(|| b_running.cmp(a_running))
                .then_with(|| b.score.cmp(&a.score))
                .then_with(|| b.specificity.cmp(&a.specificity))
                .then_with(|| a.thread_id.as_str().cmp(b.thread_id.as_str()))
        });
        found
    }

    /// The candidates told of a change on their next turn alone, whenever
    /// that is: finished, or long idle, and not running.
    pub fn resting(&self) -> HashSet<&'a ThreadId> {
        self.candidates.iter().map(|(c, _)| c.target).filter(|c| !c.is_running && (c.is_finished || c.is_long_idle)).map(|c| &c.thread_id).collect()
    }
}

/// The most matches of one change that are prepared, those always kept and
/// the changed deliverable's own threads aside ([`hold_change`]): past it,
/// first the threads resting for good ([`ProjectRanking::resting`]) and then
/// the weakest are told nothing. A page of common words matches thousands of
/// threads long at rest, and each told costs the runner's loop.
pub const MAX_PREPARED_MATCHES_PER_CHANGE: usize = 256;
/// The most matches of one change whose walls are read, those always kept
/// aside: more than are prepared, so ones walled off leave room for the next
/// ([`hold_change`], once before the walls are read and once after).
pub const MAX_WALL_READS_PER_CHANGE: usize = 2 * MAX_PREPARED_MATCHES_PER_CHANGE;
/// The most threads one batch of changes, of every project together,
/// prepares a match for, those always kept aside ([`hold_batch`]). All told
/// of a batch are told at one time, so past [`ADVISORY_THREADS_MOST`] threads
/// they would push out the advisories of the running ones told first.
pub const MAX_OTHER_THREADS_PER_BATCH: usize = ADVISORY_THREADS_MOST / 2;

/// How the threads of one project stand, as [`hold_change`] and
/// [`hold_batch`] read it.
#[derive(Clone, Debug)]
pub struct Standing<'a> {
    /// Those about to run ([`ProjectView::queued`]), however long at rest
    /// before.
    pub queued: &'a HashSet<ThreadId>,
    /// Those resting for good ([`ProjectRanking::resting`]).
    pub resting: HashSet<&'a ThreadId>,
}

impl Standing<'_> {
    /// Whether a match is never left out: of a thread running or about to
    /// run, or a high one.
    fn always(&self, (found, running): &(StaleMatch, bool)) -> bool {
        *running || found.tier == MatchTier::High || self.queued.contains(&found.thread_id)
    }
}

/// Holds one change's matches to `most` besides those always kept
/// ([`Standing::always`]) and the threads that work on the changed
/// deliverable itself ([`MatchReason::SameDeliverable`]), however long at
/// rest, which take of its room: as many others as there is room for, those
/// not resting first, all in the order they were ranked. How many it left
/// out.
pub fn hold_change(ranked: &mut Vec<(StaleMatch, bool)>, standing: &Standing<'_>, most: usize) -> usize {
    let mut kept: Vec<bool> = ranked.iter().map(|found| standing.always(found) || found.0.reason == MatchReason::SameDeliverable).collect();
    let mut room = most.saturating_sub(kept.iter().filter(|kept| **kept).count());
    for rests in [false, true] {
        for (kept, (found, _)) in kept.iter_mut().zip(ranked.iter()) {
            if room == 0 {
                break;
            }
            if !*kept && standing.resting.contains(&found.thread_id) == rests {
                *kept = true;
                room -= 1;
            }
        }
    }
    let before = ranked.len();
    let mut kept = kept.into_iter();
    ranked.retain(|_| kept.next().unwrap_or(false));
    before - ranked.len()
}

/// One change of a batch, its matches to be held ([`hold_batch`]).
#[derive(Debug)]
pub struct BatchChange<'a> {
    pub project: &'a ProjectId,
    pub standing: &'a Standing<'a>,
    pub ranked: &'a mut Vec<(StaleMatch, bool)>,
}

/// Holds a batch's matches, their walls read already, to
/// [`MAX_OTHER_THREADS_PER_BATCH`] threads besides those with a match always
/// kept ([`Standing::always`]), and to fewer when with those they would pass
/// [`ADVISORY_THREADS_MOST`]. The room is shared by project: each has as much
/// as it needs up to an even share, and what one leaves the others have, so a
/// large project's burst never takes a small one's. Within a project the
/// threads with the strongest match of any of its changes come first,
/// whichever change came first; of matches alike, those not resting. A
/// thread kept is told of every change it matched. How many matches it left
/// out.
pub fn hold_batch(changes: &mut [BatchChange<'_>]) -> usize {
    let mut always: HashSet<ThreadId> = HashSet::new();
    for change in changes.iter() {
        always.extend(change.ranked.iter().filter(|found| change.standing.always(found)).map(|(found, _)| found.thread_id.clone()));
    }
    // Every other thread, by project, with its strongest match.
    type Strength = (MatchTier, u32, u32, bool);
    let mut others: BTreeMap<ProjectId, HashMap<ThreadId, Strength>> = BTreeMap::new();
    for change in changes.iter() {
        for (found, _) in change.ranked.iter().filter(|(found, _)| !always.contains(&found.thread_id)) {
            let strength = (found.tier, found.score, found.specificity, !change.standing.resting.contains(&found.thread_id));
            let best = others.entry(change.project.clone()).or_default().entry(found.thread_id.clone()).or_insert(strength);
            *best = strength.max(*best);
        }
    }
    let mut room = MAX_OTHER_THREADS_PER_BATCH.min(ADVISORY_THREADS_MOST.saturating_sub(always.len()));
    if others.values().map(HashMap::len).sum::<usize>() <= room {
        return 0;
    }
    // The project that needs least first: what it leaves of its even share
    // goes to those after it.
    let mut others: Vec<HashMap<ThreadId, Strength>> = others.into_values().collect();
    others.sort_by_key(HashMap::len);
    let mut kept = always;
    let projects = others.len();
    for (at, threads) in others.into_iter().enumerate() {
        let share = threads.len().min(room / (projects - at));
        room -= share;
        let mut threads: Vec<(ThreadId, Strength)> = threads.into_iter().collect();
        threads.sort_by(|(a, a_strength), (b, b_strength)| b_strength.cmp(a_strength).then_with(|| a.cmp(b)));
        kept.extend(threads.into_iter().take(share).map(|(thread, _)| thread));
    }
    let mut left_out = 0;
    for change in changes {
        let before = change.ranked.len();
        change.ranked.retain(|(found, _)| kept.contains(&found.thread_id));
        left_out += before - change.ranked.len();
    }
    left_out
}

// ================================================================== planner

/// The most threads one change steers or wakes; the rest are told on their
/// next turn.
pub const MAX_REACTIVE_TARGETS: usize = 8;
/// How long after a thread was woken about one change another may wake it.
pub const IDLE_WAKE_COOLDOWN_MS: Millis = 120_000;
/// How long a thread may rest since its last turn and still be woken for
/// a change: past it, holding no live claim, it is told on its next turn
/// instead ([`StaleCandidateThread::is_long_idle`]).
pub const IDLE_WAKE_MAX_AGE_MS: Millis = 24 * 60 * 60 * 1000;
/// How long after a running thread was steered another change may steer it:
/// as long as an idle thread rests between wakes
/// ([`IDLE_WAKE_COOLDOWN_MS`]), so a sweep of changes never steers one turn
/// again and again.
pub const STEER_COOLDOWN_MS: Millis = 120_000;
/// How long after a running thread was steered a leader's drive may steer
/// it to stand down (HM-14, [`plan_duplicates`]): shorter than
/// [`STEER_COOLDOWN_MS`], so duplicate work is told to stop within the turn
/// doing it. [`StaleDispatchGuard::prune`] keeps a steer for the longer of
/// the two.
pub const DUPLICATE_STEER_COOLDOWN_MS: Millis = 30_000;
/// The sliding window over which one running thread's steers are counted:
/// past [`MAX_STEERS_PER_THREAD_WINDOW`] in it, a match is told on its next
/// turn instead ([`Downgrade::SteerBurst`]).
pub const STEER_BURST_WINDOW_MS: Millis = 10 * 60 * 1000;
/// The most stale-work steers one running thread takes within
/// [`STEER_BURST_WINDOW_MS`], whatever its cooldown allows.
pub const MAX_STEERS_PER_THREAD_WINDOW: usize = 2;
/// The sliding window over which idle wakes are counted (HM-15a): each
/// wake resumes a thread, often a cold cloud sandbox, so a burst of
/// changes never wakes a herd.
pub const IDLE_WAKE_BURST_WINDOW_MS: Millis = 60_000;
/// The most idle threads woken within [`IDLE_WAKE_BURST_WINDOW_MS`],
/// workspace-wide: across every change of every project, as the hub keeps
/// one guard for them all and the sandboxes they resume are shared. Past
/// it, a high idle match is told on its next turn ([`Downgrade::WakeBurst`]).
/// A running thread's steers are capped on their own, per thread
/// ([`MAX_STEERS_PER_THREAD_WINDOW`]).
pub const MAX_IDLE_WAKES_PER_WINDOW: usize = 6;
/// The most idle threads of one project woken within
/// [`IDLE_WAKE_BURST_WINDOW_MS`] (HM-15b): one busy project never spends
/// the whole workspace's [`MAX_IDLE_WAKES_PER_WINDOW`], so its siblings
/// are still woken. Past it, a high idle match of that project is told on
/// its next turn ([`Downgrade::WakeBurst`]).
pub const MAX_PROJECT_IDLE_WAKES_PER_WINDOW: usize = 4;
/// The most wake times the guard keeps for its burst window, whatever its
/// callers record: past it, the oldest go.
const WAKE_WINDOW_MOST: usize = 1_024;
/// The most wakes of one thread within [`IDLE_WAKE_COOLDOWN_MS`] that skip
/// its cooldown for a decision reversing one it was told live
/// ([`StaleDispatchGuard::reverses_told`]): a decision reversed, and
/// reversed again, is followed at once; one that keeps changing waits as
/// any change does, and never spends its project's
/// [`MAX_PROJECT_IDLE_WAKES_PER_WINDOW`] minute after minute.
pub const MAX_REVERSAL_WAKES_PER_COOLDOWN: usize = 2;

/// Whether a wake delivered `at` is within the burst window at `now`: one
/// stamped after `now` (the clock stepped back) never is, so it spends no
/// budget.
fn in_wake_window(at: Millis, now: Millis) -> bool {
    (0..IDLE_WAKE_BURST_WINDOW_MS).contains(&now.saturating_sub(at))
}
/// Whether a wake delivered `at` is within a thread's wake cooldown at
/// `now`: as [`in_wake_window`], one stamped after `now` never is.
fn in_wake_cooldown(at: Millis, now: Millis) -> bool {
    (0..IDLE_WAKE_COOLDOWN_MS).contains(&now.saturating_sub(at))
}
/// Whether a steer delivered `at` is within a thread's steer burst window
/// at `now`: as [`in_wake_window`], one stamped after `now` (the clock
/// stepped back) never is, so it spends no budget.
fn in_steer_window(at: Millis, now: Millis) -> bool {
    (0..STEER_BURST_WINDOW_MS).contains(&now.saturating_sub(at))
}
/// Whether a thread woken for a change `at` is still remembered as woken
/// at `now` ([`IDLE_WAKE_MAX_AGE_MS`]): one stamped after `now` never is.
fn in_woken_window(at: Millis, now: Millis) -> bool {
    (0..IDLE_WAKE_MAX_AGE_MS).contains(&now.saturating_sub(at))
}
/// The most bytes a stale-work notice takes.
pub const STALE_NOTICE_MOST: usize = 600;
/// How long a revision told to a thread is remembered, so it is never told
/// again: a day.
pub const DELIVERED_KEPT_MS: Millis = 24 * 60 * 60 * 1000;
/// The most revisions told that are remembered; past it the oldest go.
pub const DELIVERED_MOST: usize = 10_000;

/// Where the change came from: a turn a reaction started is depth 1 or
/// more, and its changes steer and wake nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReactivePolicy {
    pub source_cascade_depth: u8,
    /// Whether a high topic match alone ([`MatchReason::SameTopic`]) wakes
    /// an idle thread. Off by default: only concrete overlap
    /// ([`MatchReason::is_concrete_overlap`]) cold-wakes a thread at rest; a
    /// topic match is told on its next turn ([`Downgrade::TopicOnlyIdle`]),
    /// taking no place, while a running thread is steered all the same.
    pub wake_idle_topic: bool,
}

/// What to do for one thread.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReactiveAction {
    /// Told in its running turn. Its changes react no further.
    SteerRunning { thread: ThreadId, notice: String, no_cascade: bool, next_depth: u8 },
    /// Woken once for a bounded turn. Its changes react no further.
    WakeIdle { thread: ThreadId, notice: String, no_cascade: bool, next_depth: u8 },
    /// Told once, at the start of its next turn, waking nothing.
    QueueNextTurnAdvisory { thread: ThreadId, notice: String },
}

impl ReactiveAction {
    pub fn thread(&self) -> &ThreadId {
        match self {
            ReactiveAction::SteerRunning { thread, .. } | ReactiveAction::WakeIdle { thread, .. } | ReactiveAction::QueueNextTurnAdvisory { thread, .. } => thread,
        }
    }

    pub fn notice(&self) -> &str {
        match self {
            ReactiveAction::SteerRunning { notice, .. } | ReactiveAction::WakeIdle { notice, .. } | ReactiveAction::QueueNextTurnAdvisory { notice, .. } => notice,
        }
    }

    /// Whether it reaches a thread now (a steer or a wake).
    pub fn is_reactive(&self) -> bool {
        !matches!(self, ReactiveAction::QueueNextTurnAdvisory { .. })
    }
}

/// Why a match was told on the next turn rather than now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Downgrade {
    /// Ranked past [`MAX_REACTIVE_TARGETS`].
    Overflow,
    /// The change came from a turn a reaction started.
    Cascade,
    /// The thread was steered or woken too recently.
    Cooldown,
    /// A medium match never wakes an idle thread.
    MediumIdle,
    /// A high match by topic alone ([`MatchReason::SameTopic`]) never
    /// cold-wakes an idle thread unless [`ReactivePolicy::wake_idle_topic`]
    /// says so: told on its next turn, taking no place nor wake.
    TopicOnlyIdle,
    /// The thread is never woken by this change: it waits in the queue, it
    /// was woken for a change already and has had no turn of its own since,
    /// or the change wakes no one (a plain wiki write, a page flagged as
    /// files it watches changed). Or, running a turn a stale wake started,
    /// it is never steered by a medium match (HM-16). It takes no place.
    NoWake,
    /// [`MAX_IDLE_WAKES_PER_WINDOW`] idle threads were woken within
    /// [`IDLE_WAKE_BURST_WINDOW_MS`] already (HM-15a), or
    /// [`MAX_PROJECT_IDLE_WAKES_PER_WINDOW`] of the change's own project
    /// (HM-15b). It takes no place.
    WakeBurst,
    /// A medium match of a wiki page (a topic word, a folder one deep)
    /// never steers a running turn: told on its next turn, taking no place,
    /// so a sweep of wiki edits never crowds out a real target.
    MediumWiki,
    /// The running thread was steered [`MAX_STEERS_PER_THREAD_WINDOW`]
    /// times within [`STEER_BURST_WINDOW_MS`] already. It takes no place;
    /// a high match still wakes the thread once as its turn ends, as one
    /// held by its steer cooldown does ([`PlannedAction::wakes_on_turn_end`]).
    SteerBurst,
}

/// One planned action and why it is what it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlannedAction {
    pub matched: StaleMatch,
    pub action: ReactiveAction,
    pub downgraded: Option<Downgrade>,
}

impl PlannedAction {
    /// Whether this action, for a thread running as the change was
    /// planned (`running`), wakes it once as its turn completes should its
    /// advisory still wait then (HM-15b, `S04`): a high match steered, or
    /// held back by its steer cooldown ([`Downgrade::Cooldown`]) or its
    /// steer burst cap ([`Downgrade::SteerBurst`]), so it is never stranded
    /// on a thread gone idle. A medium match never is, a wiki page's
    /// ([`Downgrade::MediumWiki`]) included. The caller also weighs whether
    /// the change may wake at all.
    pub fn wakes_on_turn_end(&self, running: bool) -> bool {
        let held_or_steered = matches!(self.downgraded, Some(Downgrade::Cooldown | Downgrade::SteerBurst)) || matches!(self.action, ReactiveAction::SteerRunning { .. });
        running && held_or_steered && self.matched.tier == MatchTier::High
    }
}

/// What one change asks of the project's threads.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StaleWorkPlan {
    pub actions: Vec<PlannedAction>,
    /// Threads that matched but were told of this very revision already.
    pub deduped: Vec<ThreadId>,
}

impl StaleWorkPlan {
    pub fn steered(&self) -> usize {
        self.actions.iter().filter(|a| matches!(a.action, ReactiveAction::SteerRunning { .. })).count()
    }

    pub fn woken(&self) -> usize {
        self.actions.iter().filter(|a| matches!(a.action, ReactiveAction::WakeIdle { .. })).count()
    }

    pub fn advised(&self) -> usize {
        self.actions.iter().filter(|a| matches!(a.action, ReactiveAction::QueueNextTurnAdvisory { .. })).count()
    }

    pub fn for_thread(&self, thread: &ThreadId) -> Option<&PlannedAction> {
        self.actions.iter().find(|a| a.action.thread() == thread)
    }
}

/// One revision of one change told to one thread.
pub type DedupeKey = (StaleSourceKind, String, u64, ThreadId);

/// A map that knows its oldest entry: each entry has an age (when it was
/// told, steered, queued), and past a cap or a time the oldest go first, of
/// one age the one put there first. Putting one in, taking one out and
/// letting the oldest go each cost the log of how many are kept, never a
/// copy or a sort of them all: the runner's loop fills these thousands at a
/// time (itm_01MAFXSKHYD5857DZAHBZ40MCM).
#[derive(Clone, Debug)]
struct AgedMap<K, V> {
    kept: HashMap<K, Aged<V>>,
    /// Every key by its age, then by when it was put there: the same keys
    /// as `kept`, always.
    order: BTreeMap<(Millis, u64), K>,
    next: u64,
}

#[derive(Clone, Debug)]
struct Aged<V> {
    at: Millis,
    seq: u64,
    value: V,
}

impl<K, V> Default for AgedMap<K, V> {
    fn default() -> Self {
        AgedMap { kept: HashMap::new(), order: BTreeMap::new(), next: 0 }
    }
}

impl<K: Clone + Eq + Hash, V> AgedMap<K, V> {
    /// Keeps `value` under `key`, aged `at`, in place of what was there.
    fn insert(&mut self, key: K, value: V, at: Millis) {
        let seq = self.next;
        self.next += 1;
        if let Some(old) = self.kept.insert(key.clone(), Aged { at, seq, value }) {
            self.order.remove(&(old.at, old.seq));
        }
        self.order.insert((at, seq), key);
    }

    fn remove(&mut self, key: &K) -> Option<V> {
        let old = self.kept.remove(key)?;
        self.order.remove(&(old.at, old.seq));
        Some(old.value)
    }

    /// Changes what `key` keeps: `change` says its age after, or None when
    /// nothing is left to keep.
    fn edit(&mut self, key: &K, change: impl FnOnce(&mut V) -> Option<Millis>) {
        let Some(aged) = self.kept.get_mut(key) else { return };
        let was = (aged.at, aged.seq);
        match change(&mut aged.value) {
            Some(at) if at == aged.at => {}
            Some(at) => {
                aged.at = at;
                self.order.remove(&was);
                self.order.insert((at, was.1), key.clone());
            }
            None => {
                self.order.remove(&was);
                self.kept.remove(key);
            }
        }
    }

    fn get(&self, key: &K) -> Option<&V> {
        self.kept.get(key).map(|aged| &aged.value)
    }

    /// What `key` keeps, to change in place, its age as it was.
    fn get_mut(&mut self, key: &K) -> Option<&mut V> {
        self.kept.get_mut(key).map(|aged| &mut aged.value)
    }

    fn at(&self, key: &K) -> Option<Millis> {
        self.kept.get(key).map(|aged| aged.at)
    }

    fn contains_key(&self, key: &K) -> bool {
        self.kept.contains_key(key)
    }

    fn len(&self) -> usize {
        self.kept.len()
    }

    fn iter(&self) -> impl Iterator<Item = (&K, &V)> {
        self.kept.iter().map(|(key, aged)| (key, &aged.value))
    }

    /// Lets the oldest go until at most `most` are kept: those let go.
    fn trim(&mut self, most: usize) -> Vec<K> {
        let mut gone = Vec::new();
        while self.kept.len() > most {
            let Some((_, key)) = self.order.pop_first() else { break };
            self.kept.remove(&key);
            gone.push(key);
        }
        gone
    }

    /// Lets go of every entry whose age is not `live`, which holds for one
    /// unbroken span of time (a time to live, and never past now): read from
    /// both ends inwards, so only what goes is looked at.
    fn expire(&mut self, live: impl Fn(Millis) -> bool) {
        while let Some(oldest) = self.order.first_entry().filter(|entry| !live(entry.key().0)) {
            self.kept.remove(&oldest.remove());
        }
        while let Some(newest) = self.order.last_entry().filter(|entry| !live(entry.key().0)) {
            self.kept.remove(&newest.remove());
        }
    }
}

#[cfg(test)]
impl<K: Clone + Eq + Hash, V> std::ops::Index<&K> for AgedMap<K, V> {
    type Output = V;
    fn index(&self, key: &K) -> &V {
        self.get(key).expect("kept")
    }
}

/// Who stood down for whom, and when: for each follower the leaders it was
/// told of, at most [`DELIVERED_MOST`] pairs, the oldest going first. The
/// guard's and the ledger's alike, so the two keep the same.
#[derive(Clone, Debug, Default)]
struct StoodDown {
    leaders: HashMap<ThreadId, HashMap<ThreadId, Millis>>,
    /// The same pairs (follower, leader), by age.
    pairs: AgedMap<(ThreadId, ThreadId), ()>,
}

impl StoodDown {
    /// `follower` stood down for `leader` at `at`: the pairs let go for it.
    fn record(&mut self, follower: &ThreadId, leader: &ThreadId, at: Millis) -> Vec<(ThreadId, ThreadId)> {
        self.leaders.entry(follower.clone()).or_default().insert(leader.clone(), at);
        self.pairs.insert((follower.clone(), leader.clone()), (), at);
        let gone = self.pairs.trim(DELIVERED_MOST);
        for pair in &gone {
            self.unlink(pair);
        }
        gone
    }

    /// Whether `follower` stood down for `leader`, as far as is remembered.
    fn holds(&self, follower: &ThreadId, leader: &ThreadId) -> bool {
        self.leaders.get(follower).is_some_and(|leaders| leaders.contains_key(leader))
    }

    fn remove(&mut self, pair: &(ThreadId, ThreadId)) {
        self.pairs.remove(pair);
        self.unlink(pair);
    }

    /// Takes a pair out of `leaders`: no empty map is ever kept.
    fn unlink(&mut self, (follower, leader): &(ThreadId, ThreadId)) {
        if let Some(leaders) = self.leaders.get_mut(follower) {
            leaders.remove(leader);
            if leaders.is_empty() {
                self.leaders.remove(follower);
            }
        }
    }

    /// Forgets who stood down longer than [`DELIVERED_KEPT_MS`] ago.
    fn prune(&mut self, now: Millis) {
        while let Some(oldest) = self.pairs.order.first_entry().filter(|entry| now - entry.key().0 >= DELIVERED_KEPT_MS) {
            let pair = oldest.get().clone();
            self.remove(&pair);
        }
    }

    fn forget(&mut self, thread: &ThreadId) {
        let own = self.leaders.get(thread).into_iter().flat_map(|leaders| leaders.keys()).map(|leader| (thread.clone(), leader.clone()));
        let of = self.leaders.iter().filter(|(_, leaders)| leaders.contains_key(thread)).map(|(follower, _)| (follower.clone(), thread.clone()));
        let gone: Vec<(ThreadId, ThreadId)> = own.chain(of).collect();
        for pair in &gone {
            self.remove(pair);
        }
    }
}

/// What has been told to whom, and when each thread was last steered or
/// woken: the same revision is never told twice to one thread, and a
/// thread is not steered or woken again within its cooldown. Bounded:
/// [`StaleDispatchGuard::prune`] forgets what is past its time, and it
/// never remembers more than [`DELIVERED_MOST`] revisions: past it,
/// recording one lets the oldest go ([`AgedMap`]), never pruning them all.
#[derive(Clone, Debug, Default)]
pub struct StaleDispatchGuard {
    delivered: AgedMap<DedupeKey, ()>,
    last_wake: HashMap<ThreadId, Millis>,
    last_steer: HashMap<ThreadId, Millis>,
    /// For each thread told to stand down (HM-10), the leaders whose drives
    /// it was told of, and when: it leads none of that work while it is
    /// remembered, and stays free to lead other work.
    stood_down: StoodDown,
    /// The hub's shared copy of `stood_down` (HM-14), read by
    /// `threads.index`: written with it, pruned as it is.
    ledger: Option<Arc<StoodDownLedger>>,
    /// When each idle wake was delivered, and of which project when known,
    /// oldest first, within [`IDLE_WAKE_BURST_WINDOW_MS`] (HM-15a, its
    /// project HM-15b): at most [`WAKE_WINDOW_MOST`].
    wake_window: VecDeque<(Millis, Option<ProjectId>)>,
    /// The threads it woke for a change, and when, within
    /// [`IDLE_WAKE_MAX_AGE_MS`] (HM-15a): at most [`DELIVERED_MOST`], the
    /// oldest going first ([`StaleDispatchGuard::was_stale_woken`]).
    stale_woken: AgedMap<ThreadId, ()>,
    /// When each running thread was steered, oldest first, within
    /// [`STEER_BURST_WINDOW_MS`]: at most [`MAX_STEERS_PER_THREAD_WINDOW`]
    /// each (all the cap reads), for at most [`DELIVERED_MOST`] threads,
    /// each aged by its latest steer.
    steer_window: AgedMap<ThreadId, VecDeque<Millis>>,
    /// The decisions each thread was told live (a steer, a wake), so that
    /// one replaced since is known to leave it on a reversed one (HiveBench
    /// `S04`, [`StaleDispatchGuard::reverses_told`]): at most
    /// [`ADVISORIES_PER_THREAD_MOST`] each, the one told longest ago first
    /// and the first to go, for at most [`DELIVERED_MOST`] threads, each
    /// aged by its latest.
    told_decisions: AgedMap<ThreadId, Vec<ToldDecision>>,
    /// The decisions each thread's latest turn was told as it started (its
    /// relevance block or pulse delta), when any, and that turn's message:
    /// one of these planned later reverses nothing the thread does not
    /// know. At most [`DELIVERED_MOST`] threads.
    turn_told: AgedMap<ThreadId, (String, BTreeSet<String>)>,
    /// When each thread was woken within its cooldown for a decision that
    /// reverses one it was told live, oldest first, within
    /// [`IDLE_WAKE_COOLDOWN_MS`] ([`MAX_REVERSAL_WAKES_PER_COOLDOWN`]).
    reversal_wakes: HashMap<ThreadId, Vec<Millis>>,
}

/// One decision a thread was told live, and what has replaced it since.
#[derive(Clone, Debug, PartialEq, Eq)]
struct ToldDecision {
    /// The decision it was told.
    told: String,
    /// The newest decision replacing it that the thread was not told live
    /// yet (kept for its next turn); `told` itself while there is none.
    newest: String,
    /// The revision of `newest`: nothing older replaces either.
    rev: u64,
    /// Its title's key ([`decision_topic_key`]), when known: the one it was
    /// told under, never that of a decision only kept.
    topic_key: Option<String>,
    at: Millis,
}

impl ToldDecision {
    /// Whether `decision` is of this one's line, older or newer: this one,
    /// or tied to it directly, through one the thread was never told live,
    /// or by the same title.
    fn same_line(&self, decision: &PendingAdvisory) -> bool {
        let id = decision.source_id.as_str();
        id == self.told || id == self.newest || self.superseded_by(decision) || (self.topic_key.is_some() && self.topic_key == decision.topic_key)
    }

    /// Whether `decision` says it replaces this one.
    fn superseded_by(&self, decision: &PendingAdvisory) -> bool {
        let replaces = decision.supersedes.as_deref();
        replaces == Some(self.told.as_str()) || replaces == Some(self.newest.as_str())
    }

    /// Whether `decision`, of the same line, came before what is known of it
    /// (as [`PendingAdvisory::supersedes_older`] orders two of them): read
    /// late or out of order, it replaces nothing.
    fn outdates(&self, decision: &PendingAdvisory) -> bool {
        self.same_line(decision) && (decision.rev < self.rev || (decision.at < self.at && !self.superseded_by(decision)))
    }

    /// Whether `decision` is this one, or replaces it.
    fn followed_by(&self, decision: &PendingAdvisory) -> bool {
        self.same_line(decision) && !self.outdates(decision)
    }
}

/// Who stood down for whom (HM-14): for each thread told to stand down,
/// the leaders it was told of and when, as [`StaleDispatchGuard`] keeps
/// them, shared with the hub's reads so `threads.index` says which
/// siblings stood down (`stood_down_for`). Bounded as the guard is: past
/// [`DELIVERED_KEPT_MS`] an entry goes, and never more than
/// [`DELIVERED_MOST`] are kept. A thread archived or removed is forgotten,
/// as follower and as leader ([`StoodDownLedger::forget`]).
#[derive(Debug, Default)]
pub struct StoodDownLedger {
    kept: RwLock<StoodDown>,
}

impl StoodDownLedger {
    pub fn new() -> Arc<StoodDownLedger> {
        Arc::default()
    }

    /// `follower` was told to stand down for `leader` at `at`.
    pub fn record(&self, follower: &ThreadId, leader: &ThreadId, at: Millis) {
        self.follow(follower, leader, at, &[]);
    }

    /// [`StoodDownLedger::record`], and lets go of the pairs the guard let
    /// go for it (`gone`): what the guard forgot is never still told.
    fn follow(&self, follower: &ThreadId, leader: &ThreadId, at: Millis, gone: &[(ThreadId, ThreadId)]) {
        let mut kept = self.kept.write().unwrap_or_else(PoisonError::into_inner);
        // Recorded first: with the clock stepped back, the pair the guard let
        // go may be the very one it was given.
        kept.record(follower, leader, at);
        for pair in gone {
            kept.remove(pair);
        }
    }

    /// Takes `stood_down` as it is now (a guard given the ledger).
    fn replace(&self, stood_down: &StoodDown) {
        *self.kept.write().unwrap_or_else(PoisonError::into_inner) = stood_down.clone();
    }

    /// Forgets what is past [`DELIVERED_KEPT_MS`]
    /// ([`StaleDispatchGuard::prune`]); never more than [`DELIVERED_MOST`]
    /// are kept as each is recorded.
    pub fn prune(&self, now: Millis) {
        self.kept.write().unwrap_or_else(PoisonError::into_inner).prune(now);
    }

    /// `thread` is gone: it stood down for no one, and no one stood down
    /// for it.
    pub fn forget(&self, thread: &ThreadId) {
        self.kept.write().unwrap_or_else(PoisonError::into_inner).forget(thread);
    }

    /// The leader `follower` stood down for, as `threads.index` says it at
    /// `now` (within [`DELIVERED_KEPT_MS`]): `me` when it stood down for
    /// the thread reading, else the one it stood down for most recently
    /// that `visible` holds (a thread the reader sees on its page), never
    /// another.
    pub fn leader_for(&self, follower: &ThreadId, me: Option<&ThreadId>, visible: &dyn Fn(&ThreadId) -> bool, now: Millis) -> Option<ThreadId> {
        let kept = self.kept.read().unwrap_or_else(PoisonError::into_inner);
        let leaders = kept.leaders.get(follower)?;
        let live = |at: &Millis| now - *at < DELIVERED_KEPT_MS;
        if let Some(me) = me.filter(|me| *me != follower && leaders.get(*me).is_some_and(live)) {
            return Some(me.clone());
        }
        leaders
            .iter()
            .filter(|(leader, at)| *leader != follower && live(at) && visible(leader))
            .max_by(|(a, a_at), (b, b_at)| a_at.cmp(b_at).then_with(|| b.cmp(a)))
            .map(|(leader, _)| leader.clone())
    }

    /// How many (follower, leader) pairs it keeps: for tests.
    pub fn len(&self) -> usize {
        self.kept.read().unwrap_or_else(PoisonError::into_inner).pairs.len()
    }

    /// Nothing kept.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Forgets the steers past [`STEER_BURST_WINDOW_MS`] (or stamped after
/// `now`), and a thread with none left. A thread is aged by its latest
/// steer, so one aged within the window keeps it; one aged after `now` (the
/// clock stepped back) is read steer by steer. An older steer of a thread
/// kept is let go as it is next steered, and counts for nothing meanwhile
/// ([`StaleDispatchGuard::recent_steers`]).
fn prune_steer_window(steers: &mut AgedMap<ThreadId, VecDeque<Millis>>, now: Millis) {
    let ahead: Vec<ThreadId> = steers.order.range((now.saturating_add(1), 0)..).map(|(_, thread)| thread.clone()).collect();
    for thread in &ahead {
        steers.edit(thread, |at| {
            at.retain(|at| in_steer_window(*at, now));
            at.iter().max().copied()
        });
    }
    steers.expire(|at| in_steer_window(at, now));
}

impl StaleDispatchGuard {
    pub fn new() -> StaleDispatchGuard {
        StaleDispatchGuard::default()
    }

    /// A guard whose stand-downs are shared with `ledger` (HM-14): it takes
    /// what the guard keeps now, and from then on every stand-down the
    /// guard records or prunes.
    pub fn with_stood_down(mut self, ledger: Arc<StoodDownLedger>) -> StaleDispatchGuard {
        ledger.replace(&self.stood_down);
        self.ledger = Some(ledger);
        self
    }

    /// The ledger its stand-downs are shared with, if any.
    pub fn stood_down_ledger(&self) -> Option<&Arc<StoodDownLedger>> {
        self.ledger.as_ref()
    }

    /// A leader's drive ([`StaleSourceEvent::WorkClaimed`]) is keyed by its
    /// thread alone, never its revision: a thread is told of one leader's
    /// duplicate work once, however often that leader claims or registers.
    pub fn key(source: &StaleSourceEvent, thread: &ThreadId) -> DedupeKey {
        let rev = if source.kind() == StaleSourceKind::WorkClaim { 0 } else { source.rev() };
        (source.kind(), source.source_id().to_owned(), rev, thread.clone())
    }

    /// Whether `thread` was told of `source` already, as far as is remembered.
    /// A leader's drive is read from the stand-downs as well, which have a cap
    /// of their own: however many other changes a burst tells, a thread told
    /// to stand down for a leader is not told of it again.
    pub fn delivered(&self, source: &StaleSourceEvent, thread: &ThreadId) -> bool {
        let stood_down = || source.kind() == StaleSourceKind::WorkClaim && source.source_thread().is_some_and(|leader| self.stood_down.holds(thread, leader));
        self.delivered.contains_key(&StaleDispatchGuard::key(source, thread)) || stood_down()
    }

    /// How many revisions told it remembers now.
    pub fn delivered_len(&self) -> usize {
        self.delivered.len()
    }

    /// The leaders `thread` was told to stand down for (a steer, an
    /// advisory or a turn-start block, HM-10), while remembered.
    pub fn stood_down_leaders(&self, thread: &ThreadId) -> impl Iterator<Item = &ThreadId> {
        self.stood_down.leaders.get(thread).into_iter().flat_map(|leaders| leaders.keys())
    }

    /// Whether `thread` is in its cooldown for a wake (`wake`) or a steer.
    /// A steer cools after a steer, and after a wake as well (HM-16): the
    /// turn a wake just started is never steered within
    /// [`STEER_COOLDOWN_MS`] of it.
    pub fn cooling(&self, thread: &ThreadId, wake: bool, now: Millis) -> bool {
        let within = |last: &HashMap<ThreadId, Millis>, cooldown: Millis| last.get(thread).is_some_and(|at| now - at < cooldown);
        if wake {
            within(&self.last_wake, IDLE_WAKE_COOLDOWN_MS)
        } else {
            within(&self.last_steer, STEER_COOLDOWN_MS) || within(&self.last_wake, STEER_COOLDOWN_MS)
        }
    }

    /// Whether running `thread` was steered within
    /// [`DUPLICATE_STEER_COOLDOWN_MS`] before `now`: a leader's drive does
    /// not steer it again yet ([`plan_duplicates`]).
    fn duplicate_cooling(&self, thread: &ThreadId, now: Millis) -> bool {
        self.last_steer.get(thread).is_some_and(|at| now - at < DUPLICATE_STEER_COOLDOWN_MS)
    }

    /// Records one action as done (a steer or wake delivered, an advisory
    /// queued): its revision is never told to that thread again, and a
    /// steer or wake starts the thread's cooldown. Call it once delivery
    /// succeeded, never for one that failed.
    pub fn record_dispatched(&mut self, source: &StaleSourceEvent, action: &ReactiveAction, now: Millis) {
        self.record_dispatched_in(None, source, action, now);
    }

    /// [`StaleDispatchGuard::record_dispatched`] for a change of `project`
    /// (HM-15b): a wake counts against that project's own
    /// [`MAX_PROJECT_IDLE_WAKES_PER_WINDOW`] as well as the workspace's.
    ///
    /// Never prunes the guard ([`StaleDispatchGuard::prune`], once a
    /// [`REACTIVE_PRUNE_EVERY_MS`]): past a cap only the oldest of that kind
    /// goes. A burst of changes records hundreds of thousands of these on
    /// the runner's loop.
    pub fn record_dispatched_in(&mut self, project: Option<&ProjectId>, source: &StaleSourceEvent, action: &ReactiveAction, now: Millis) {
        let thread = action.thread().clone();
        if source.kind() == StaleSourceKind::Decision {
            let decision = PendingAdvisory::of(source, "", now);
            if matches!(action, ReactiveAction::WakeIdle { .. }) && self.reverses_told(&thread, &decision) {
                self.note_reversal_wake(&thread, now);
            }
            self.note_decision(&thread, &decision, action.is_reactive(), now);
        }
        self.delivered.insert(StaleDispatchGuard::key(source, &thread), (), now);
        self.delivered.trim(DELIVERED_MOST);
        if let (StaleSourceKind::WorkClaim, Some(leader)) = (source.kind(), source.source_thread()) {
            let gone = self.stood_down.record(&thread, leader, now);
            if let Some(ledger) = &self.ledger {
                ledger.follow(&thread, leader, now, &gone);
            }
        }
        match action {
            ReactiveAction::SteerRunning { .. } => {
                self.last_steer.insert(thread.clone(), now);
                let mut steers = self.steer_window.remove(&thread).unwrap_or_default();
                steers.retain(|at| in_steer_window(*at, now));
                steers.push_back(now);
                while steers.len() > MAX_STEERS_PER_THREAD_WINDOW {
                    steers.pop_front();
                }
                self.steer_window.insert(thread, steers, now);
                self.steer_window.trim(DELIVERED_MOST);
            }
            ReactiveAction::WakeIdle { .. } => {
                self.last_wake.insert(thread.clone(), now);
                self.wake_window.retain(|(at, _)| in_wake_window(*at, now));
                self.wake_window.push_back((now, project.cloned()));
                while self.wake_window.len() > WAKE_WINDOW_MOST {
                    self.wake_window.pop_front();
                }
                self.stale_woken.insert(thread, (), now);
                self.stale_woken.trim(DELIVERED_MOST);
            }
            ReactiveAction::QueueNextTurnAdvisory { .. } => {}
        }
    }

    /// How many idle wakes were delivered within [`IDLE_WAKE_BURST_WINDOW_MS`]
    /// before `now` (HM-15a), across every change.
    pub fn recent_wakes(&self, now: Millis) -> usize {
        self.wake_window.iter().filter(|(at, _)| in_wake_window(*at, now)).count()
    }

    /// How many of [`StaleDispatchGuard::recent_wakes`] were of `project`
    /// (HM-15b).
    pub fn recent_project_wakes(&self, project: &ProjectId, now: Millis) -> usize {
        self.wake_window.iter().filter(|(at, of)| in_wake_window(*at, now) && of.as_ref() == Some(project)).count()
    }

    /// Whether an idle wake of a thread of `project` would pass a burst
    /// cap now (HM-15b): the workspace's [`MAX_IDLE_WAKES_PER_WINDOW`] or
    /// the project's [`MAX_PROJECT_IDLE_WAKES_PER_WINDOW`].
    pub fn wake_burst_capped(&self, project: &ProjectId, now: Millis) -> bool {
        self.recent_wakes(now) >= MAX_IDLE_WAKES_PER_WINDOW || self.recent_project_wakes(project, now) >= MAX_PROJECT_IDLE_WAKES_PER_WINDOW
    }

    /// How many times `thread` was steered within [`STEER_BURST_WINDOW_MS`]
    /// before `now`, as far as the cap reads (at most
    /// [`MAX_STEERS_PER_THREAD_WINDOW`]).
    pub fn recent_steers(&self, thread: &ThreadId, now: Millis) -> usize {
        self.steer_window.get(thread).map_or(0, |steers| steers.iter().filter(|at| in_steer_window(**at, now)).count())
    }

    /// Whether steering running `thread` now would pass its burst cap:
    /// [`MAX_STEERS_PER_THREAD_WINDOW`] steers within [`STEER_BURST_WINDOW_MS`].
    pub fn steer_burst_capped(&self, thread: &ThreadId, now: Millis) -> bool {
        self.recent_steers(thread, now) >= MAX_STEERS_PER_THREAD_WINDOW
    }

    /// `thread` was told `decision` live (`live`: a steer or a wake), or it
    /// was kept for its next turn: it takes the place of the one it
    /// replaces. One only kept, replacing nothing the thread was told, is
    /// not remembered, nor is one older than what is known of its line.
    /// Anything but a decision is none. Those told longer than
    /// [`DELIVERED_KEPT_MS`] ago are forgotten, one by one.
    pub fn note_decision(&mut self, thread: &ThreadId, decision: &PendingAdvisory, live: bool, now: Millis) {
        if decision.kind != StaleSourceKind::Decision {
            return;
        }
        let mut told = self.told_decisions.remove(thread).unwrap_or_default();
        told.retain(|told| now - told.at < DELIVERED_KEPT_MS);
        if told.iter().any(|told| told.outdates(decision)) {
            // Older than one the thread knows of: nothing goes back to it.
        } else if live {
            // One line now, the last told.
            let mut topic_key = decision.topic_key.clone();
            told.retain(|told| {
                let followed = told.followed_by(decision);
                if followed && topic_key.is_none() {
                    topic_key = told.topic_key.clone();
                }
                !followed
            });
            told.push(ToldDecision { told: decision.source_id.clone(), newest: decision.source_id.clone(), rev: decision.rev, topic_key, at: decision.at });
            if told.len() > ADVISORIES_PER_THREAD_MOST {
                told.remove(0);
            }
        } else {
            for told in told.iter_mut().filter(|told| told.followed_by(decision)) {
                told.newest = decision.source_id.clone();
                told.rev = decision.rev;
                if told.topic_key.is_none() {
                    told.topic_key = decision.topic_key.clone();
                }
            }
        }
        if let Some(at) = told.iter().map(|told| told.at).max() {
            self.told_decisions.insert(thread.clone(), told, at);
            self.told_decisions.trim(DELIVERED_MOST);
        }
    }

    /// What `thread` was told is of no use any more (it is gone, or works
    /// in another project now): no later decision reverses it.
    fn forget_told(&mut self, thread: &ThreadId) {
        self.told_decisions.remove(thread);
        self.turn_told.remove(thread);
    }

    /// `thread` is woken at `now` for a decision reversing one it was told
    /// live: counted when its last wake still cools
    /// ([`MAX_REVERSAL_WAKES_PER_COOLDOWN`]). Before that wake is recorded.
    fn note_reversal_wake(&mut self, thread: &ThreadId, now: Millis) {
        if self.cooling(thread, true, now) {
            let wakes = self.reversal_wakes.entry(thread.clone()).or_default();
            wakes.retain(|at| in_wake_cooldown(*at, now));
            wakes.push(now);
        }
    }

    /// Whether `thread` was woken for reversals as often as its cooldown is
    /// skipped for them ([`MAX_REVERSAL_WAKES_PER_COOLDOWN`]): one more
    /// waits as any other change.
    pub fn reversal_capped(&self, thread: &ThreadId, now: Millis) -> bool {
        self.reversal_wakes.get(thread).is_some_and(|wakes| wakes.iter().filter(|at| in_wake_cooldown(**at, now)).count() >= MAX_REVERSAL_WAKES_PER_COOLDOWN)
    }

    /// The turn of `thread`'s `message` starts, told `ids` (as
    /// `<kind>:<id>`, or bare) in its own context: the decisions among them
    /// take the place of what its last turn was told.
    fn note_turn_told(&mut self, thread: &ThreadId, message: &str, ids: &std::collections::HashSet<String>, now: Millis) {
        let told: BTreeSet<String> = ids.iter().filter_map(|id| id.strip_prefix("decision:").or_else(|| (!id.contains(':')).then_some(id.as_str()))).map(str::to_owned).collect();
        if told.is_empty() {
            self.turn_told.remove(thread);
        } else {
            self.turn_told.insert(thread.clone(), (message.to_owned(), told), now);
            self.turn_told.trim(DELIVERED_MOST);
        }
    }

    /// The turn of `thread`'s `message` was put back unanswered: what its
    /// context told was never read. Only for that message.
    fn unnote_turn_told(&mut self, thread: &ThreadId, message: &str) {
        if self.turn_told.get(thread).is_some_and(|(told_for, _)| told_for == message) {
            self.turn_told.remove(thread);
        }
    }

    /// Whether `decision` replaces one `thread` was told live and is not
    /// itself what it was told last, nor told by its latest turn's own
    /// context: unless told it, the thread is left working to a decision the
    /// hub itself gave it, since reversed.
    pub fn reverses_told(&self, thread: &ThreadId, decision: &PendingAdvisory) -> bool {
        let in_turn = self.turn_told.get(thread).is_some_and(|(_, told)| told.contains(&decision.source_id));
        decision.kind == StaleSourceKind::Decision && !in_turn && self.told_decisions.get(thread).into_iter().flatten().any(|told| told.told != decision.source_id && told.followed_by(decision))
    }

    /// `thread` took a turn of someone else's (a member's or a thread's,
    /// HM-15b): the planner's own wake of it no longer keeps it from being
    /// woken again ([`StaleDispatchGuard::was_stale_woken`]).
    pub fn clear_stale_woken(&mut self, thread: &ThreadId) {
        self.stale_woken.remove(thread);
    }

    /// Whether it woke `thread` for a change within [`IDLE_WAKE_MAX_AGE_MS`]
    /// before `now` (HM-15a): while that thread's last turn is still the
    /// hub's ([`StaleCandidateThread::last_turn_by_hub`]), it is not woken
    /// again.
    pub fn was_stale_woken(&self, thread: &ThreadId, now: Millis) -> bool {
        self.stale_woken.at(thread).is_some_and(|at| in_woken_window(at, now))
    }

    /// Records every action of a plan as done ([`StaleDispatchGuard::record_dispatched`]).
    pub fn record_plan(&mut self, source: &StaleSourceEvent, plan: &StaleWorkPlan, now: Millis) {
        self.record_plan_in(None, source, plan, now);
    }

    /// [`StaleDispatchGuard::record_plan`] for a change of `project`
    /// ([`StaleDispatchGuard::record_dispatched_in`]).
    pub fn record_plan_in(&mut self, project: Option<&ProjectId>, source: &StaleSourceEvent, plan: &StaleWorkPlan, now: Millis) {
        for planned in &plan.actions {
            self.record_dispatched_in(project, source, &planned.action, now);
        }
    }

    /// Forgets cooldowns that have run out and revisions told longer ago
    /// than [`DELIVERED_KEPT_MS`]: of what is capped, only what goes is
    /// read, and never past a cap, as each is held to its own when it is
    /// recorded.
    pub fn prune(&mut self, now: Millis) {
        self.last_wake.retain(|_, at| now - *at < IDLE_WAKE_COOLDOWN_MS);
        self.reversal_wakes.retain(|_, wakes| {
            wakes.retain(|at| in_wake_cooldown(*at, now));
            !wakes.is_empty()
        });
        self.last_steer.retain(|_, at| now - *at < STEER_COOLDOWN_MS.max(DUPLICATE_STEER_COOLDOWN_MS));
        prune_steer_window(&mut self.steer_window, now);
        self.wake_window.retain(|(at, _)| in_wake_window(*at, now));
        self.stale_woken.expire(|at| in_woken_window(at, now));
        self.delivered.expire(|at| now - at < DELIVERED_KEPT_MS);
        self.told_decisions.expire(|at| now - at < DELIVERED_KEPT_MS);
        self.turn_told.expire(|at| now - at < DELIVERED_KEPT_MS);
        self.stood_down.prune(now);
        if let Some(ledger) = &self.ledger {
            ledger.prune(now);
        }
    }
}

/// Plans what a change asks of the project's threads ([`StaleWorkPlanner::plan`]).
pub struct StaleWorkPlanner;

impl StaleWorkPlanner {
    /// Ranks the candidates ([`rank`]) and plans each match, reading
    /// `guard` alone (record what is delivered with
    /// [`StaleDispatchGuard::record_dispatched`]):
    ///
    /// - A revision already told to a thread is told again never.
    /// - Past [`MAX_REACTIVE_TARGETS`], a match is told on the next turn.
    /// - A change from a turn a reaction started (`source_cascade_depth` of
    ///   1 or more) steers and wakes nothing: every match is told on the
    ///   next turn.
    /// - A high match steers a running thread and wakes an idle one when it
    ///   is concrete overlap ([`MatchReason::is_concrete_overlap`]); a high
    ///   topic match alone is told to an idle thread on its next turn
    ///   ([`Downgrade::TopicOnlyIdle`]), taking no place, unless
    ///   [`ReactivePolicy::wake_idle_topic`]; a medium match steers a running thread and is told to an idle one on
    ///   its next turn; a thread in its cooldown is told on its next turn.
    /// - A medium match of a wiki page steers no running thread: told on
    ///   its next turn ([`Downgrade::MediumWiki`]), taking no place.
    /// - A running thread steered [`MAX_STEERS_PER_THREAD_WINDOW`] times
    ///   within [`STEER_BURST_WINDOW_MS`] is told on its next turn
    ///   ([`Downgrade::SteerBurst`]), taking no place.
    /// - A page the hub flagged as files it watches changed
    ///   (`watch_triggered`) steers running threads and wakes no idle one:
    ///   told on its next turn ([`Downgrade::NoWake`]), as a plain wiki
    ///   write is (HM-15a).
    /// - A thread it woke for a change ([`StaleDispatchGuard::was_stale_woken`])
    ///   whose last turn is still the hub's
    ///   ([`StaleMatch::last_turn_by_hub`]) is not woken again: told on its
    ///   next turn ([`Downgrade::NoWake`]), taking no place (HM-15a).
    /// - A decision that reverses one an idle thread was told live
    ///   ([`StaleDispatchGuard::reverses_told`]) wakes it whatever the topic,
    ///   last-wake and cooldown rules above say, within the burst caps, and
    ///   at most [`MAX_REVERSAL_WAKES_PER_COOLDOWN`] times within its
    ///   cooldown: past that those rules hold.
    /// - Past [`MAX_IDLE_WAKES_PER_WINDOW`] idle wakes within
    ///   [`IDLE_WAKE_BURST_WINDOW_MS`] (those the guard recorded and this
    ///   plan's own), or [`MAX_PROJECT_IDLE_WAKES_PER_WINDOW`] of the
    ///   change's own project (HM-15b), an idle high match is told on its next turn
    ///   ([`Downgrade::WakeBurst`]), taking no place; a running thread is
    ///   steered all the same.
    /// - Every steer and wake carries `no_cascade` and depth 1.
    pub fn plan(ctx: &PlanContext<'_>, source: &StaleSourceEvent, candidates: &[StaleCandidateThread], guard: &StaleDispatchGuard) -> StaleWorkPlan {
        StaleWorkPlanner::plan_ranked(ctx, source, rank(ctx, source, candidates), guard, false, &|_| false)
    }

    /// [`StaleWorkPlanner::plan`] over matches already ranked ([`rank`]),
    /// never ranked again: what is left out of them (a match walled off)
    /// changes no other's weight, so no thread that was not a match, and
    /// whose walls were never read, becomes one. `registered`: the change is
    /// a deliverable newly registered, said so. `no_wake`: threads an idle
    /// high match never wakes (one waiting in the queue, a change that
    /// wakes no one): told on their next turn, taking none of the
    /// [`MAX_REACTIVE_TARGETS`] places.
    pub fn plan_ranked(ctx: &PlanContext<'_>, source: &StaleSourceEvent, ranked: Vec<(StaleMatch, bool)>, guard: &StaleDispatchGuard, registered: bool, no_wake: &dyn Fn(&ThreadId) -> bool) -> StaleWorkPlan {
        StaleWorkPlanner::plan_ranked_with(ctx, source, ranked, guard, registered, no_wake, &|_| false)
    }

    /// [`StaleWorkPlanner::plan_ranked`], `wake_running` naming the running
    /// threads whose turn is a stale-work wake of the hub's
    /// ([`ReactiveStaleWork::is_stale_wake_running`], HM-16): a medium match
    /// never steers such a turn, and is told on the thread's next turn
    /// ([`Downgrade::NoWake`]), taking no place. A high one steers it once
    /// its cooldown has passed, as any running thread.
    #[allow(clippy::too_many_arguments)]
    pub fn plan_ranked_with(
        ctx: &PlanContext<'_>,
        source: &StaleSourceEvent,
        ranked: Vec<(StaleMatch, bool)>,
        guard: &StaleDispatchGuard,
        registered: bool,
        no_wake: &dyn Fn(&ThreadId) -> bool,
        wake_running: &dyn Fn(&ThreadId) -> bool,
    ) -> StaleWorkPlan {
        let mut plan = StaleWorkPlan::default();
        let mut placed = 0usize;
        // Idle wakes already spent in the burst window (HM-15a).
        let mut wakes_used = guard.recent_wakes(ctx.now);
        // And this project's own (HM-15b).
        let mut project_wakes_used = guard.recent_project_wakes(ctx.project, ctx.now);
        // A page flagged as files it watches changed wakes no idle thread
        // (HM-15a): a merge touching many watched paths never wakes a herd.
        let source_wakes_nothing = matches!(source, StaleSourceEvent::WikiChanged { watch_triggered: true, .. });
        let wiki = matches!(source, StaleSourceEvent::WikiChanged { .. });
        for (matched, running) in ranked {
            if guard.delivered(source, &matched.thread_id) {
                plan.deduped.push(matched.thread_id.clone());
                continue;
            }
            let notice = format_stale_notice_as(source, ctx.source_label, &matched.reason.words(), registered);
            let thread = matched.thread_id.clone();
            let advisory = |why| (ReactiveAction::QueueNextTurnAdvisory { thread: thread.clone(), notice: notice.clone() }, Some(why));
            let idle_high = !running && matched.tier == MatchTier::High;
            // Its last turn a stale wake: as the record keeps it (HM-16,
            // across a restart), or as this hub remembers waking it.
            let woken_last = matched.last_turn_was_stale_wake || (matched.last_turn_by_hub && guard.was_stale_woken(&thread, ctx.now));
            // A decision that reverses one this thread was told live wakes it
            // at rest too, by its topic alone, right after its own wake and
            // within that wake's cooldown: the hub put it on the reversed one
            // (HiveBench `S04`). What wakes no one still does not, nor one
            // past the burst caps, nor one reversed again and again.
            let reverses = idle_high && !guard.reversal_capped(&thread, ctx.now) && guard.reverses_told(&thread, &PendingAdvisory::of(source, "", ctx.now));
            if idle_high && (source_wakes_nothing || (woken_last && !reverses) || no_wake(&thread)) && placed < MAX_REACTIVE_TARGETS && ctx.policy.source_cascade_depth == 0 {
                let (action, downgraded) = advisory(Downgrade::NoWake);
                plan.actions.push(PlannedAction { matched, action, downgraded });
                continue;
            }
            // A high match by topic alone never cold-wakes an idle thread
            // unless the policy says so: told on its next turn, taking no
            // place nor wake. Concrete overlap (the same deliverable, a path,
            // an item it holds) still wakes it; a running one is steered.
            if idle_high && !reverses && !matched.reason.is_concrete_overlap() && !ctx.policy.wake_idle_topic && placed < MAX_REACTIVE_TARGETS && ctx.policy.source_cascade_depth == 0 {
                let (action, downgraded) = advisory(Downgrade::TopicOnlyIdle);
                plan.actions.push(PlannedAction { matched, action, downgraded });
                continue;
            }
            // A wiki page's medium match never steers a running turn: told
            // on its next turn, taking no place.
            if running && wiki && matched.tier == MatchTier::Medium && placed < MAX_REACTIVE_TARGETS && ctx.policy.source_cascade_depth == 0 {
                let (action, downgraded) = advisory(Downgrade::MediumWiki);
                plan.actions.push(PlannedAction { matched, action, downgraded });
                continue;
            }
            // A medium match never steers a turn a stale wake started
            // (HM-16): told on its next turn, taking no place.
            if running && matched.tier == MatchTier::Medium && wake_running(&thread) {
                let (action, downgraded) = advisory(Downgrade::NoWake);
                plan.actions.push(PlannedAction { matched, action, downgraded });
                continue;
            }
            let (action, downgraded) = if placed >= MAX_REACTIVE_TARGETS {
                advisory(Downgrade::Overflow)
            } else if ctx.policy.source_cascade_depth >= 1 {
                advisory(Downgrade::Cascade)
            } else if running {
                if guard.steer_burst_capped(&thread, ctx.now) {
                    // Steered its most within the window: told on its next
                    // turn, taking no place; a high match still wakes it
                    // once as its turn ends, as one held by its steer
                    // cooldown does ([`PlannedAction::wakes_on_turn_end`]).
                    let (action, downgraded) = advisory(Downgrade::SteerBurst);
                    plan.actions.push(PlannedAction { matched, action, downgraded });
                    continue;
                } else if guard.cooling(&thread, false, ctx.now) {
                    advisory(Downgrade::Cooldown)
                } else {
                    (ReactiveAction::SteerRunning { thread: thread.clone(), notice: notice.clone(), no_cascade: true, next_depth: 1 }, None)
                }
            } else if matched.tier == MatchTier::High {
                if !reverses && guard.cooling(&thread, true, ctx.now) {
                    advisory(Downgrade::Cooldown)
                } else if wakes_used >= MAX_IDLE_WAKES_PER_WINDOW || project_wakes_used >= MAX_PROJECT_IDLE_WAKES_PER_WINDOW {
                    // Burst-capped: told on its next turn, taking no place,
                    // so it never keeps a running thread from its steer.
                    let (action, downgraded) = advisory(Downgrade::WakeBurst);
                    plan.actions.push(PlannedAction { matched, action, downgraded });
                    continue;
                } else {
                    wakes_used += 1;
                    project_wakes_used += 1;
                    // A woken turn updates its own work alone: the hub tells
                    // the others, so it never wakes them in turn (HM-14).
                    let notice = format_stale_notice_with_tail(source, ctx.source_label, &matched.reason.words(), registered, WAKE_NOTICE_TAIL);
                    (ReactiveAction::WakeIdle { thread: thread.clone(), notice, no_cascade: true, next_depth: 1 }, None)
                }
            } else {
                advisory(Downgrade::MediumIdle)
            };
            placed += 1;
            plan.actions.push(PlannedAction { matched, action, downgraded });
        }
        plan
    }
}

// =================================================================== notice

/// `text` cut to at most `most` bytes on a character boundary, with `…`
/// when cut.
fn clip(text: &str, most: usize) -> String {
    let text = text.trim();
    if text.len() <= most {
        return text.to_owned();
    }
    let ellipsis = '…'.len_utf8();
    if most < ellipsis {
        return String::new();
    }
    let mut end = most - ellipsis;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", text[..end].trim_end())
}

/// Whether a character breaks or hides text: white space, line and
/// paragraph separators, control characters, and the invisible marks that
/// reorder or join what is shown (as `registry::breaks`).
fn breaks(c: char) -> bool {
    c.is_whitespace() || c.is_control() || matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}')
}

/// Text someone wrote, safe inside a notice: one line, nothing that hides
/// or reorders it, and nothing that reads as a notice's own edges
/// (`[`, `]`) or its quotes (`'`).
pub fn safe_text(text: &str) -> String {
    text.split(breaks).filter(|word| !word.is_empty()).collect::<Vec<_>>().join(" ").replace('[', "(").replace(']', ")").replace('\'', "’")
}

/// What changed, in plain words, without ids.
fn what_changed(source: &StaleSourceEvent, registered: bool) -> String {
    match source {
        StaleSourceEvent::DecisionChanged { title, statement, supersedes, .. } => {
            let lead = if supersedes.is_some() { "A decision was replaced" } else { "A decision changed" };
            let (title, statement) = (safe_text(title), safe_text(statement));
            if statement.is_empty() || statement == title {
                format!("{lead}: {title}")
            } else if title.is_empty() {
                format!("{lead}: {statement}")
            } else {
                format!("{lead}: {title}: {statement}")
            }
        }
        StaleSourceEvent::RuleChanged { text, .. } => format!("A project rule changed: {}", safe_text(text)),
        StaleSourceEvent::WikiChanged { title, stale_reason, .. } => match stale_reason.as_deref().map(safe_text).filter(|r| !r.is_empty()) {
            Some(reason) => format!("The wiki doc ‘{}’ needs review: {reason}", safe_text(title)),
            None => format!("The wiki doc ‘{}’ changed", safe_text(title)),
        },
        StaleSourceEvent::DeliverableChanged { title, .. } if registered => format!("The deliverable ‘{}’ was registered", safe_text(title)),
        StaleSourceEvent::DeliverableChanged { title, .. } => format!("The deliverable ‘{}’ has a new revision", safe_text(title)),
        StaleSourceEvent::FileChanged { path, .. } => format!("The file {} changed", safe_text(&pill_proto::norm_path(&plain(path)))),
        StaleSourceEvent::WorkClaimed { title, .. } => format!("‘{}’ took on this work", safe_text(title)),
    }
}

const NOTICE_HEAD: &str = "[System message — Stale work detected] ";
const NOTICE_TAIL: &str = ". Check whether your current work needs an update.";
/// A woken idle thread's tail (HM-14): it updates its own work and never
/// messages or wakes another thread, which the hub tells itself.
pub const WAKE_NOTICE_TAIL: &str = ". Check whether your current work needs an update; update only this thread's own work and do not message or wake other threads (the hub notifies them).";
const NOTICE_SOURCE_MOST: usize = 80;
const NOTICE_REASON_MOST: usize = 160;

/// The notice a thread is told: what changed, where it came from and why
/// it bears on the thread, in at most [`STALE_NOTICE_MOST`] bytes, cut on
/// character boundaries, never an id, with everything written by someone
/// made safe ([`safe_text`]).
///
/// `[System message — Stale work detected] <what changed> (from '<source>', <reason>). Check whether your current work needs an update.`
pub fn format_stale_notice(source: &StaleSourceEvent, source_label: &str, reason: &str) -> String {
    format_stale_notice_as(source, source_label, reason, false)
}

/// [`format_stale_notice`], for a deliverable newly registered
/// (`registered`) saying so.
pub fn format_stale_notice_as(source: &StaleSourceEvent, source_label: &str, reason: &str, registered: bool) -> String {
    format_stale_notice_with_tail(source, source_label, reason, registered, NOTICE_TAIL)
}

/// [`format_stale_notice_as`], ending in `tail` (a woken thread's,
/// [`WAKE_NOTICE_TAIL`]): what changed is cut to leave it room, so the
/// whole is still at most [`STALE_NOTICE_MOST`] bytes.
fn format_stale_notice_with_tail(source: &StaleSourceEvent, source_label: &str, reason: &str, registered: bool, tail: &str) -> String {
    let label = clip(&safe_text(source_label), NOTICE_SOURCE_MOST);
    let label = if label.is_empty() { "another thread".to_owned() } else { label };
    let reason = clip(&safe_text(reason), NOTICE_REASON_MOST);
    let from = if reason.is_empty() { format!(" (from '{label}')") } else { format!(" (from '{label}', {reason})") };
    let room = STALE_NOTICE_MOST.saturating_sub(NOTICE_HEAD.len() + from.len() + tail.len());
    let what = clip(&what_changed(source, registered), room);
    let notice = format!("{NOTICE_HEAD}{what}{from}{tail}");
    debug_assert!(notice.len() <= STALE_NOTICE_MOST);
    if notice.len() <= STALE_NOTICE_MOST {
        notice
    } else {
        clip(&notice, STALE_NOTICE_MOST)
    }
}

// ================================================================= reactive

// Wave HM-9b: the runner acts on the planner. What it keeps lives here, in
// memory only (a hub started again has none of it, and tells nothing twice
// that its record would not let it: every steer and wake is committed under
// an id named for the change's revision and the thread).

/// The most bytes the stale-work advisory a turn is told before its message
/// takes, whatever number of changes it tells.
pub const ADVISORY_MOST: usize = STALE_NOTICE_MOST;
/// The most changes kept waiting for one thread's next turn: past it the
/// oldest go.
pub const ADVISORIES_PER_THREAD_MOST: usize = 8;
/// The most threads with advisories kept waiting: past it the threads
/// whose newest advisory is oldest go.
pub const ADVISORY_THREADS_MOST: usize = 4_096;
/// How long after a reacted turn ended its thread's changes still react no
/// further: past HM-9a's debounced watch-path check
/// ([`WATCH_PATHS_DEBOUNCE`]) of what the turn wrote, with room to spare.
pub const REACTIVE_GRACE_MS: Millis = 5_000;
/// How long a reacted turn that ended is remembered, so the same message
/// put back and run again (`failed-`, `again-`) is still a reacted turn.
pub const REACTIVE_MARK_KEPT_MS: Millis = 2 * 60 * 60 * 1000;
/// How long a mark waiting for its wake's message, or one whose turn never
/// ended, is kept at most.
pub const REACTIVE_PENDING_KEPT_MS: Millis = DELIVERED_KEPT_MS;
/// The most stale-work steers remembered, to keep one that missed its turn
/// out of the thread's next message.
pub const STALE_STEERS_MOST: usize = 4_096;
/// How often what is kept is pruned, at most.
pub const REACTIVE_PRUNE_EVERY_MS: Millis = 60_000;
/// The hub process's kill switch for stale-work reactions, read from its
/// environment each time a change is planned: project ids, comma- or
/// space-separated, or `all` (`*`) for every project. Being the process's
/// environment, it is set before the hub starts, and overrides a project's
/// own setting (`check_in_policy.reactive_stale_work`), which the member or
/// its Hive changes on a running hub. [`opt_out`] adds to it from inside
/// the process.
pub const REACTIVE_OPT_OUT_ENV: &str = "PILL_HUB_REACTIVE_STALE_WORK_OFF";

/// What a watch-path check's command id carries of the thread that wrote,
/// so one the hub commits in its place is still known as its doing.
const WATCH_WRITER: &str = "by:";

/// Whether `project` opted out by `value` (the value of
/// [`REACTIVE_OPT_OUT_ENV`]): `all` or `*` for every project, else its id
/// among the ids listed.
pub fn opted_out_in(value: &str, project: &ProjectId) -> bool {
    value.split(|c: char| c == ',' || c.is_whitespace()).map(str::trim).filter(|part| !part.is_empty()).any(|part| part.eq_ignore_ascii_case("all") || part == "*" || part == project.as_str())
}

static OPTED_OUT: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

/// Opts `project` out of stale-work reactions for the rest of this hub
/// process, as [`REACTIVE_OPT_OUT_ENV`] naming it would: thread-safe, and
/// never touching the process's environment.
pub fn opt_out(project: &ProjectId) {
    OPTED_OUT.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(project.to_string());
}

/// Whether a project reacts to stale work: on by default wherever its
/// memory is, unless its policy turns it off
/// (`check_in_policy.reactive_stale_work`, read from the row as each change
/// is planned, so a change takes hold at once with no restart) or the
/// hub's switch ([`REACTIVE_OPT_OUT_ENV`], [`opt_out`]) opts it out, the
/// switch winning over the setting. The setting lives in the policy's JSON:
/// nothing to migrate.
pub fn reactive_enabled(project: &Project) -> bool {
    if project.state == ProjectState::Archived || !project.settings.memory.on || !project.check_in_policy.reactive_stale_work {
        return false;
    }
    if OPTED_OUT.lock().unwrap_or_else(std::sync::PoisonError::into_inner).contains(project.id.as_str()) {
        return false;
    }
    match std::env::var(REACTIVE_OPT_OUT_ENV) {
        Ok(value) => !opted_out_in(&value, &project.id),
        Err(_) => true,
    }
}

/// One change waiting to be told on a thread's next turn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingAdvisory {
    pub kind: StaleSourceKind,
    pub source_id: String,
    pub rev: u64,
    pub notice: String,
    pub at: Millis,
    /// The thread the change came from, if any (HM-15b): its walls are read
    /// again before a turn-end wake tells it ([`PendingAdvisory::source_event`]).
    pub source_thread: Option<ThreadId>,
    /// The decision it replaces, for a decision (HM-15b): an older
    /// advisory of that one is dropped for it ([`PendingAdvisory::supersedes_older`]).
    pub supersedes: Option<String>,
    /// A decision's title, normalized ([`decision_topic_key`]): an older
    /// advisory of a decision of the same non-empty title is dropped for
    /// it (HM-15b). None for anything else, or a decision with no title.
    pub topic_key: Option<String>,
    /// A high match of a running thread told on its next turn because of
    /// its steer cooldown or burst cap ([`Downgrade::Cooldown`],
    /// [`Downgrade::SteerBurst`]), or because its steer was refused (its
    /// turn ended meanwhile): once that running turn completes with it
    /// still waiting, the thread is woken once for it (HM-15b, `S04`).
    /// Consumed when it is told (live, or handed to a turn).
    pub wake_on_turn_end: bool,
}

/// A decision's title as one key (HM-15b): its words, lower-cased, one
/// space apart, nothing else. None for a title with no words.
pub fn decision_topic_key(title: &str) -> Option<String> {
    let words: Vec<String> = title.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()).map(str::to_lowercase).collect();
    (!words.is_empty()).then(|| words.join(" "))
}

impl PendingAdvisory {
    /// One of `kind`'s change `source_id` at `rev`, told as `notice`, with
    /// nothing else known of it.
    pub fn new(kind: StaleSourceKind, source_id: impl Into<String>, rev: u64, notice: impl Into<String>, at: Millis) -> PendingAdvisory {
        PendingAdvisory { kind, source_id: source_id.into(), rev, notice: notice.into(), at, source_thread: None, supersedes: None, topic_key: None, wake_on_turn_end: false }
    }

    /// One of `source`, told as `notice`: its thread, and for a decision
    /// the one it replaces and its title's key (HM-15b).
    pub fn of(source: &StaleSourceEvent, notice: impl Into<String>, at: Millis) -> PendingAdvisory {
        let mut advisory = PendingAdvisory::new(source.kind(), source.source_id(), source.rev(), notice, at);
        advisory.source_thread = source.source_thread().cloned();
        if let StaleSourceEvent::DecisionChanged { title, supersedes, .. } = source {
            advisory.supersedes = supersedes.clone().filter(|id| !id.trim().is_empty());
            advisory.topic_key = decision_topic_key(title);
        }
        advisory
    }

    /// The change it tells of, as much as walls need of it
    /// ([`sees_source`]): its kind, its id, its revision and its thread.
    pub fn source_event(&self) -> StaleSourceEvent {
        let (id, source_thread, rev) = (self.source_id.clone(), self.source_thread.clone(), self.rev);
        match self.kind {
            StaleSourceKind::Decision => StaleSourceEvent::DecisionChanged { id, title: String::new(), statement: String::new(), supersedes: self.supersedes.clone(), decided_by: DecidedBy::Agent, source_thread, rev },
            StaleSourceKind::Rule => StaleSourceEvent::RuleChanged { id, text: String::new(), source_thread, rev },
            StaleSourceKind::Wiki => StaleSourceEvent::WikiChanged { slug: id, title: String::new(), stale_reason: None, watch_triggered: false, watch_paths: Vec::new(), source_thread, rev },
            StaleSourceKind::Deliverable => StaleSourceEvent::DeliverableChanged { id, path: None, title: String::new(), source_thread, rev },
            StaleSourceKind::File => StaleSourceEvent::FileChanged { path: id, source_thread, rev },
            StaleSourceKind::WorkClaim => StaleSourceEvent::WorkClaimed { title: String::new(), paths: Vec::new(), item_id: None, source_thread, claimed_at: 0, rev, id },
        }
    }

    fn same_change(&self, other: &PendingAdvisory) -> bool {
        self.kind == other.kind && self.source_id == other.source_id
    }

    /// Whether this decision replaces `older`, another decision no newer
    /// than it (HM-15b): the one it says it supersedes, or one of the same
    /// non-empty title ([`PendingAdvisory::topic_key`]). Never a change of
    /// another kind, nor one with no title alike.
    fn supersedes_older(&self, older: &PendingAdvisory) -> bool {
        if self.kind != StaleSourceKind::Decision || older.kind != StaleSourceKind::Decision || self.same_change(older) {
            return false;
        }
        if older.at > self.at || older.rev > self.rev {
            return false;
        }
        self.supersedes.as_deref() == Some(older.source_id.as_str()) || self.topic_key.as_deref().is_some_and(|key| !key.is_empty() && older.topic_key.as_deref() == Some(key))
    }

    /// Whether `exclude` names it: by its bare id, or as `<kind>:<id>`
    /// (how a turn's relevance block names what it already told).
    fn excluded_by(&self, exclude: &std::collections::HashSet<String>) -> bool {
        exclude.contains(&self.source_id) || exclude.contains(&format!("{}:{}", self.kind.as_str(), self.source_id))
    }
}

impl StaleSourceKind {
    pub fn as_str(self) -> &'static str {
        match self {
            StaleSourceKind::Decision => "decision",
            StaleSourceKind::Rule => "rule",
            StaleSourceKind::Wiki => "wiki",
            StaleSourceKind::Deliverable => "deliverable",
            StaleSourceKind::File => "file",
            StaleSourceKind::WorkClaim => "work",
        }
    }
}

/// A thread whose work a reaction caused (`no_cascade`): its changes react
/// no further. It follows the cause, not one turn of the record's:
///
/// - a wake waits (`pending`) for the message it queued, and is under way
///   (`active`) once that message is handed to a turn; so is a message a
///   reacted turn sent another thread;
/// - a steered turn is under way at once;
/// - a thread a reacted turn started (a helper, a handoff) is under way
///   from the start (`inherited`), its first message taken as its cause;
/// - the messages that made it active (`messages`) stay its cause: handed
///   again (a frame re-sent, a refused turn retried) or put back and run
///   again (`failed-`, `again-`, `folded-`), it is under way again;
/// - an ended turn's thread still counts until `grace_until`
///   ([`REACTIVE_GRACE_MS`] after the end, by the record's clock), whatever
///   is handed meanwhile, so what is checked after it (HM-9a's debounced
///   watch paths) is its doing;
/// - any other message handed to a turn of it ends it.
///
/// Kept in memory only: a hub started again has no marks, and reacted
/// messages still waiting then run unmarked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReactiveMark {
    pub depth: u8,
    pub pending: BTreeSet<String>,
    pub active: bool,
    pub messages: BTreeSet<String>,
    pub inherited: bool,
    pub grace_until: Option<Millis>,
    pub at: Millis,
    /// Its turn under way was started by reacted work rather than steered
    /// into (HM-16): handed a message [`ReactiveStaleWork::mark_wake`]
    /// waits for (a stale wake's, a turn-end wake's, or one a reacted turn
    /// sent this thread), or the first message of a thread reacted work
    /// started ([`ReactiveStaleWork::mark_inherited`]: a wake done before a
    /// restart, a reacted turn's helper). Never set by a steer into a turn
    /// of its own ([`ReactiveStaleWork::mark_steered`]), which keeps it as it
    /// was; the same message handed again keeps it. Cleared when its turn
    /// ends, or a message not of the reaction is handed; a follow-on run of
    /// a wake's message (`failed-`, `again-`) after its turn ended is not
    /// one. A medium match never steers such a turn: the safe direction.
    pub from_wake: bool,
}

impl ReactiveMark {
    fn idle(&self, now: Millis) -> bool {
        !self.active && self.pending.is_empty() && self.grace_until.is_none_or(|until| now >= until)
    }
}

/// A stale-work steer sent into a running turn, kept until it is taken or
/// pruned: one that misses its turn is told on the next turn instead of
/// being folded into a message that would wake the thread.
#[derive(Clone, Debug)]
struct SentStaleSteer {
    thread: ThreadId,
    advisory: PendingAdvisory,
}

/// A turn-start duplicate block told to one message of a thread (HM-10).
#[derive(Clone, Debug)]
struct ToldDuplicate {
    message: String,
    notice: String,
    leader: ThreadId,
    at: Millis,
}

/// What the hub keeps to act on stale work (in memory only: none of it
/// survives a hub restart, so reacted messages still waiting then run
/// unmarked, and a steer that misses its turn after one is folded as any
/// other): the planner's guard, the
/// advisories waiting for threads' next turns, the advisories each thread's
/// last turn was handed (put back if its message is), the steers sent, and
/// the marks of reacted work. Bounded: [`ReactiveStaleWork::prune`].
#[derive(Debug, Default)]
pub struct ReactiveStaleWork {
    pub guard: StaleDispatchGuard,
    /// Each thread's list aged by its newest advisory, never empty: at most
    /// [`ADVISORY_THREADS_MOST`] threads.
    pending: AgedMap<ThreadId, Vec<PendingAdvisory>>,
    handed: HashMap<ThreadId, (String, Vec<PendingAdvisory>, Millis)>,
    marks: HashMap<ThreadId, ReactiveMark>,
    steers: AgedMap<String, SentStaleSteer>,
    /// The turn-start duplicate block each thread's message was told (HM-10):
    /// told again to that message handed again.
    duplicates: AgedMap<ThreadId, ToldDuplicate>,
    /// The request each thread's running turn started with (HM-15b): this
    /// hub's own, handed to every read of duplicate work.
    pub remembered: Arc<RememberedRequests>,
    last_pruned: Millis,
}

impl ReactiveStaleWork {
    pub fn new() -> ReactiveStaleWork {
        ReactiveStaleWork::default()
    }

    /// One whose guard shares its stand-downs with `ledger`
    /// ([`StaleDispatchGuard::with_stood_down`]), as the hub's runner keeps
    /// it so `threads.index` reads them (HM-14).
    pub fn with_stood_down(ledger: Arc<StoodDownLedger>) -> ReactiveStaleWork {
        ReactiveStaleWork { guard: StaleDispatchGuard::new().with_stood_down(ledger), ..ReactiveStaleWork::default() }
    }

    /// The same, keeping its requests in `remembered` (HM-15b): the hub's
    /// own ledger, shared with its reads.
    pub fn with_remembered(mut self, remembered: Arc<RememberedRequests>) -> ReactiveStaleWork {
        self.remembered = remembered;
        self
    }

    /// Keeps a change for `thread`'s next turn: one newer revision of the
    /// same change takes the place of the older, and past
    /// [`ADVISORIES_PER_THREAD_MOST`] the oldest go.
    pub fn queue_advisory(&mut self, thread: &ThreadId, mut advisory: PendingAdvisory) {
        // A wake told on the next turn instead (its delivery refused) is
        // told as any advisory: that turn may be anyone's to run (HM-14).
        if let Some(said) = advisory.notice.strip_suffix(WAKE_NOTICE_TAIL) {
            advisory.notice = format!("{said}{NOTICE_TAIL}");
        }
        let mut list = self.pending.remove(thread).unwrap_or_default();
        coalesce(&mut list, advisory);
        list.sort_by(|a, b| a.at.cmp(&b.at).then_with(|| a.rev.cmp(&b.rev)));
        if list.len() > ADVISORIES_PER_THREAD_MOST {
            let over = list.len() - ADVISORIES_PER_THREAD_MOST;
            list.drain(..over);
        }
        if let Some(at) = newest_of(&list) {
            self.pending.insert(thread.clone(), list, at);
            self.pending.trim(ADVISORY_THREADS_MOST);
        }
    }

    /// A change was told to `thread` now (steered or woken): an older
    /// advisory of it waiting for its next turn is dropped, so it is told
    /// once.
    pub fn told_now(&mut self, thread: &ThreadId, kind: StaleSourceKind, source_id: &str) {
        self.told_change(thread, &PendingAdvisory::new(kind, source_id, 0, String::new(), Millis::MAX));
    }

    /// [`ReactiveStaleWork::told_now`] of `told` (HM-15b): an advisory of
    /// the same change is dropped, and so is one of an older decision it
    /// replaces ([`PendingAdvisory::supersedes_older`]), so what the thread
    /// was told now is never followed by what it replaced. Nothing left
    /// waiting wakes the thread as its turn ends for what it was told.
    pub fn told_change(&mut self, thread: &ThreadId, told: &PendingAdvisory) {
        self.pending.edit(thread, |list| {
            list.retain(|advisory| !advisory.same_change(told) && !told.supersedes_older(advisory));
            newest_of(list)
        });
        // Nor does what its turn was handed bring back a decision it
        // replaces, should that turn's message be put back (HM-15b).
        if let Some((_, list, _)) = self.handed.get_mut(thread) {
            list.retain(|advisory| !told.supersedes_older(advisory));
            if list.is_empty() {
                self.handed.remove(thread);
            }
        }
    }

    /// Whether something waiting for `thread`'s next turn asks to wake it
    /// once its running turn completes (HM-15b,
    /// [`PendingAdvisory::wake_on_turn_end`]).
    pub fn wakes_on_turn_end(&self, thread: &ThreadId) -> bool {
        self.pending_for(thread).iter().any(|advisory| advisory.wake_on_turn_end)
    }

    /// Whether something that asks to wake `thread` as its turn ends
    /// reverses a decision it was told live
    /// ([`StaleDispatchGuard::reverses_told`]), and it was not woken for
    /// such already as often as its cooldown is skipped for them
    /// ([`StaleDispatchGuard::reversal_capped`]).
    pub fn turn_end_reversal(&self, thread: &ThreadId, now: Millis) -> bool {
        !self.guard.reversal_capped(thread, now) && self.pending_for(thread).iter().any(|advisory| advisory.wake_on_turn_end && self.guard.reverses_told(thread, advisory))
    }

    /// The words of a turn-end wake of `thread` telling `list`, what was
    /// taken for it ([`format_turn_end_wake`]).
    pub fn turn_end_wake(&self, thread: &ThreadId, list: &[PendingAdvisory]) -> Option<TurnEndWake> {
        format_turn_end_wake(list, |advisory| self.guard.reverses_told(thread, advisory))
    }

    /// A turn-end wake of `thread`, of `project`, went out as `wake`: what
    /// it told counts as told live and the wake in the guard as any other.
    /// What it had no room for waits for the thread's next turn (the one it
    /// starts), told to no one yet and waking nothing.
    pub fn turn_end_woken(&mut self, project: &ProjectId, thread: &ThreadId, wake: TurnEndWake, now: Millis) {
        if wake.shown.iter().any(|advisory| advisory.wake_on_turn_end && self.guard.reverses_told(thread, advisory)) {
            self.guard.note_reversal_wake(thread, now);
        }
        for told in &wake.shown {
            self.guard.note_decision(thread, told, true, now);
        }
        if let Some(woke) = wake.woke() {
            let action = ReactiveAction::WakeIdle { thread: thread.clone(), notice: wake.text.clone(), no_cascade: true, next_depth: 1 };
            self.guard.record_dispatched_in(Some(project), &woke.source_event(), &action, now);
        }
        self.restore_pending(thread, wake.left);
    }

    /// No turn-end wake for `thread` (a turn that did not complete, the
    /// project's wake burst cap, a wake refused): what waits is kept for
    /// its next turn, waking nothing.
    pub fn clear_turn_end_wake(&mut self, thread: &ThreadId) {
        for advisory in self.pending.get_mut(thread).into_iter().flatten() {
            advisory.wake_on_turn_end = false;
        }
    }

    /// Drops, of what waits for `thread`, every change `walled` names by
    /// [`StaleDispatchGuard::key`]'s kind and id (HM-15b: what its walls,
    /// read again, keep from it).
    pub fn drop_walled(&mut self, thread: &ThreadId, walled: &[(StaleSourceKind, String)]) {
        self.pending.edit(thread, |list| {
            list.retain(|advisory| !walled.iter().any(|(kind, id)| advisory.kind == *kind && advisory.source_id == *id));
            newest_of(list)
        });
    }

    /// Takes everything waiting for `thread`'s next turn, for a turn-end
    /// wake to tell it (HM-15b): put it back with
    /// [`ReactiveStaleWork::restore_pending`] should the wake not go out.
    pub fn take_pending(&mut self, thread: &ThreadId) -> Vec<PendingAdvisory> {
        self.pending.remove(thread).unwrap_or_default()
    }

    /// What [`ReactiveStaleWork::take_pending`] took waits for `thread`'s
    /// next turn again, waking nothing.
    pub fn restore_pending(&mut self, thread: &ThreadId, list: Vec<PendingAdvisory>) {
        for mut advisory in list {
            advisory.wake_on_turn_end = false;
            self.queue_advisory(thread, advisory);
        }
    }

    /// The changes waiting for `thread`'s next turn, oldest first.
    pub fn pending_for(&self, thread: &ThreadId) -> &[PendingAdvisory] {
        self.pending.get(thread).map(Vec::as_slice).unwrap_or(&[])
    }

    /// Takes what waits for `thread`'s turn of `message`, once: the
    /// advisory its message's context is told ([`format_advisory`], at most
    /// [`ADVISORY_MOST`] bytes), or none. A change `exclude_source_ids`
    /// names (bare, or as `<kind>:<id>`) was told the turn another way and
    /// is left out of it. Every change, those left out too, is kept as
    /// handed to that message, so the same message handed again is told it
    /// again (less what that turn tells), and one put back unanswered has
    /// them all back ([`ReactiveStaleWork::restore_advisory`]).
    pub fn take_pending_advisory(&mut self, thread: &ThreadId, message: &str, exclude_source_ids: &std::collections::HashSet<String>, now: Millis) -> Option<String> {
        self.guard.note_turn_told(thread, message, exclude_source_ids, now);
        let mut list: Vec<PendingAdvisory> = match self.handed.remove(thread) {
            Some((handed_for, handed, _)) if handed_for == message => handed,
            Some(other) => {
                self.handed.insert(thread.clone(), other);
                Vec::new()
            }
            None => Vec::new(),
        };
        for advisory in self.pending.remove(thread).unwrap_or_default() {
            coalesce(&mut list, advisory);
        }
        if list.is_empty() {
            return None;
        }
        // Handed to a turn, nothing of it wakes the thread as that turn
        // ends (HM-15b): put back unanswered, it waits for the next turn.
        for advisory in &mut list {
            advisory.wake_on_turn_end = false;
        }
        list.sort_by(|a, b| a.at.cmp(&b.at).then_with(|| a.rev.cmp(&b.rev)));
        // Every change is kept as handed, those left out too: put back
        // unanswered, they all wait again, and the same message handed
        // again leaves out what its own turn tells.
        let shown: Vec<PendingAdvisory> = list.iter().filter(|advisory| !advisory.excluded_by(exclude_source_ids)).cloned().collect();
        self.handed.insert(thread.clone(), (message.to_owned(), list, now));
        if shown.is_empty() {
            return None;
        }
        format_advisory(&shown)
    }

    /// `thread`'s message `message` was put back unanswered (or its turn
    /// never went out): what its turn was handed waits for the next one
    /// again. Only for that message.
    pub fn restore_advisory(&mut self, thread: &ThreadId, message: &str) {
        self.restore_duplicate(thread, message);
        // Never read, so what that turn's context told is not known to it.
        self.guard.unnote_turn_told(thread, message);
        let Some((handed_for, list, at)) = self.handed.remove(thread) else { return };
        if handed_for != message {
            self.handed.insert(thread.clone(), (handed_for, list, at));
            return;
        }
        for advisory in list {
            self.queue_advisory(thread, advisory);
        }
    }

    /// How deep the work of `thread` runs at `at` (a change's own time, as
    /// the record stamped it): its mark's depth while reacted work is under
    /// way or within its grace, else 0.
    pub fn depth_of_thread(&self, thread: &ThreadId, at: Millis) -> u8 {
        let Some(mark) = self.marks.get(thread) else { return 0 };
        let live = mark.active || mark.grace_until.is_some_and(|until| at < until);
        if live {
            mark.depth
        } else {
            0
        }
    }

    /// How deep the work that made a change by `actor` at `at` runs: 1 for
    /// reacted work ([`ReactiveStaleWork::depth_of_thread`]), else 0. A
    /// wake not yet under way runs nothing: its thread's changes are of
    /// another turn.
    pub fn depth_of(&self, actor: &Actor, at: Millis) -> u8 {
        actor.thread().map_or(0, |thread| self.depth_of_thread(thread, at))
    }

    /// The mark of `thread`, if any.
    pub fn mark_of(&self, thread: &ThreadId) -> Option<ReactiveMark> {
        self.marks.get(thread).cloned()
    }

    /// Whether `thread`'s turn under way is one a stale-work wake started
    /// (HM-16, [`ReactiveMark::from_wake`]): a medium match never steers it
    /// ([`StaleWorkPlanner::plan_ranked_with`]).
    pub fn is_stale_wake_running(&self, thread: &ThreadId) -> bool {
        self.marks.get(thread).is_some_and(|mark| mark.active && mark.from_wake)
    }

    fn mark(&mut self, thread: &ThreadId, depth: u8, now: Millis) -> &mut ReactiveMark {
        let mark = self.marks.entry(thread.clone()).or_insert(ReactiveMark { depth: 1, pending: BTreeSet::new(), active: false, messages: BTreeSet::new(), inherited: false, grace_until: None, at: now, from_wake: false });
        mark.depth = mark.depth.max(depth.max(1));
        mark.at = now;
        mark
    }

    /// A stale-work steer reached `thread`'s running turn (of `message`,
    /// when known): that turn is reacted work until it ends, and its
    /// message stays its cause.
    pub fn mark_steered(&mut self, thread: &ThreadId, depth: u8, message: Option<&str>, now: Millis) {
        let mark = self.mark(thread, depth, now);
        mark.active = true;
        mark.messages.extend(message.map(str::to_owned));
    }

    /// A wake (or a reacted turn's message) queued `message` for `thread`:
    /// the turn that is handed it is reacted work. Each such message waits
    /// on its own.
    pub fn mark_wake(&mut self, thread: &ThreadId, depth: u8, message: &str, now: Millis) {
        let mark = self.mark(thread, depth, now);
        mark.pending.insert(message.to_owned());
    }

    /// `thread` was started by reacted work (a helper, a handoff): it is
    /// reacted work from the start, its first message taken as its cause.
    pub fn mark_inherited(&mut self, thread: &ThreadId, depth: u8, now: Millis) {
        let mark = self.mark(thread, depth, now);
        mark.active = true;
        mark.inherited = true;
    }

    /// A reaction that never reached `thread` leaves no mark (`was`: the
    /// mark before it was made).
    pub fn unmark(&mut self, thread: &ThreadId, was: Option<ReactiveMark>) {
        match was {
            Some(was) => self.marks.insert(thread.clone(), was),
            None => self.marks.remove(thread),
        };
    }

    /// `message` is handed to a turn of `thread` (`follow_on`: it is a
    /// message put back or run again, `failed-`, `again-` or `folded-`):
    /// a wake's message, a message that made it active already (handed
    /// again), its follow-on, or an inherited thread's first message is
    /// reacted work; any other ends it (its grace runs on). Idempotent.
    pub fn handed(&mut self, thread: &ThreadId, message: &str, follow_on: bool, now: Millis) {
        self.handed_mark(thread, message, follow_on, now);
    }

    /// [`ReactiveStaleWork::handed`] of a message `by` wrote (HM-15b): a
    /// member's or a thread's turn is the thread's own again, so the
    /// planner's wake of it no longer keeps it from being woken
    /// ([`StaleDispatchGuard::clear_stale_woken`]). The hub's own (a wake, a
    /// carry-on) leaves that as it is.
    pub fn handed_by(&mut self, thread: &ThreadId, message: &str, by: &Actor, follow_on: bool, now: Millis) {
        if matches!(by, Actor::Member { .. } | Actor::Thread { .. }) {
            self.guard.clear_stale_woken(thread);
        }
        self.handed_mark(thread, message, follow_on, now);
    }

    fn handed_mark(&mut self, thread: &ThreadId, message: &str, follow_on: bool, now: Millis) {
        let Some(mark) = self.marks.get_mut(thread) else { return };
        let woke = mark.pending.remove(message) || mark.inherited;
        let ours = woke || mark.messages.contains(message) || (follow_on && !mark.messages.is_empty());
        if ours {
            // A wake's turn (its message, an inherited first turn), or the
            // same turn handed again: a steered turn of its own stays one.
            mark.from_wake = woke || (mark.from_wake && mark.active);
            mark.active = true;
            mark.inherited = false;
            mark.messages.insert(message.to_owned());
            mark.at = now;
            return;
        }
        mark.active = false;
        mark.inherited = false;
        mark.from_wake = false;
        mark.messages.clear();
        if mark.idle(now) {
            self.marks.remove(thread);
        }
    }

    /// A turn of `thread` started (at `at`): reacted work under way is kept
    /// fresh, however long the turn runs.
    pub fn turn_started(&mut self, thread: &ThreadId, at: Millis) {
        if let Some(mark) = self.marks.get_mut(thread).filter(|mark| mark.active) {
            mark.at = mark.at.max(at);
        }
    }

    /// A turn of `thread` ended at `at` (the record's time): reacted work
    /// under way counts until [`REACTIVE_GRACE_MS`] past it, whatever is
    /// handed next; its messages stay its cause, should one run again.
    pub fn turn_ended(&mut self, thread: &ThreadId, at: Millis) {
        if let Some(mark) = self.marks.get_mut(thread).filter(|mark| mark.active) {
            mark.active = false;
            mark.inherited = false;
            mark.from_wake = false;
            mark.grace_until = Some(mark.grace_until.unwrap_or(0).max(at + REACTIVE_GRACE_MS));
            // Kept from its end, not its start: a turn that ran longer than
            // marks are kept never loses its grace, nor its message's run
            // again, at the next prune.
            mark.at = mark.at.max(at);
        }
    }

    /// `message` of `thread` was cancelled from its queue: a wake waiting
    /// for it waits no more.
    pub fn message_cancelled(&mut self, thread: &ThreadId, message: &str, now: Millis) {
        let Some(mark) = self.marks.get_mut(thread) else { return };
        if mark.pending.remove(message) && mark.idle(now) && mark.messages.is_empty() {
            self.marks.remove(thread);
        }
    }

    /// A stale-work steer was sent into `thread`'s running turn as
    /// `message`: kept, so it never wakes the thread if it misses.
    pub fn steer_sent(&mut self, thread: &ThreadId, message: &str, advisory: PendingAdvisory) {
        let (message, at) = (message.to_owned(), advisory.at);
        if !self.steers.contains_key(&message) {
            self.steers.trim(STALE_STEERS_MOST - 1);
        }
        self.steers.insert(message, SentStaleSteer { thread: thread.clone(), advisory }, at);
    }

    /// Of steers that missed `thread`'s turn (by their message ids), the
    /// stale-work ones are taken out and kept as advisories for its next
    /// turn, waking nothing; whether each id was one, in order.
    pub fn fold_out(&mut self, thread: &ThreadId, ids: &[String]) -> Vec<bool> {
        ids.iter()
            .map(|id| match self.steers.remove(id) {
                Some(sent) if &sent.thread == thread => {
                    self.queue_advisory(thread, sent.advisory);
                    true
                }
                Some(sent) => {
                    let at = sent.advisory.at;
                    self.steers.insert(id.clone(), sent, at);
                    false
                }
                None => false,
            })
            .collect()
    }

    /// The turn-start duplicate block `thread`'s `message` was told, if
    /// any (Wave HM-10).
    pub fn duplicate_told(&self, thread: &ThreadId, message: &str) -> Option<String> {
        self.duplicates.get(thread).filter(|told| told.message == message).map(|told| told.notice.clone())
    }

    /// `thread`'s `message` was told the turn-start duplicate block
    /// `notice` of `leader`'s work: one kept per thread, at most
    /// [`ADVISORY_THREADS_MOST`].
    pub fn told_duplicate(&mut self, thread: &ThreadId, message: &str, notice: &str, leader: &ThreadId, now: Millis) {
        if !self.duplicates.contains_key(thread) {
            self.duplicates.trim(ADVISORY_THREADS_MOST - 1);
        }
        self.duplicates.insert(thread.clone(), ToldDuplicate { message: message.to_owned(), notice: notice.to_owned(), leader: leader.clone(), at: now }, now);
    }

    /// `thread`'s `message` was put back unanswered, or its turn never went
    /// out: the duplicate block it was told waits for its next turn as an
    /// advisory of the leader's work, so the turn that takes it is told it
    /// (the guard already holds it told). Only for that message.
    pub fn restore_duplicate(&mut self, thread: &ThreadId, message: &str) {
        let Some(told) = self.duplicates.remove(thread) else { return };
        if told.message != message {
            let at = told.at;
            self.duplicates.insert(thread.clone(), told, at);
            return;
        }
        let mut advisory = PendingAdvisory::new(StaleSourceKind::WorkClaim, told.leader.to_string(), 0, told.notice, told.at);
        advisory.source_thread = Some(told.leader);
        self.queue_advisory(thread, advisory);
    }

    /// `thread` works in another project now: what it was told of the old
    /// one's decisions is reversed by none of the new one's, whatever their
    /// titles.
    pub fn moved(&mut self, thread: &ThreadId) {
        self.guard.forget_told(thread);
    }

    /// `thread` is gone (archived, removed): nothing is kept for it.
    pub fn forget(&mut self, thread: &ThreadId) {
        self.duplicates.remove(thread);
        self.guard.forget_told(thread);
        self.pending.remove(thread);
        self.handed.remove(thread);
        self.marks.remove(thread);
        let sent: Vec<String> = self.steers.iter().filter(|(_, sent)| &sent.thread == thread).map(|(id, _)| id.clone()).collect();
        for id in &sent {
            self.steers.remove(id);
        }
        self.remembered.forget(thread);
        // What `threads.index` says of it, and of those that stood down
        // for it, goes; the guard keeps deciding as before. On purpose: a
        // thread archived and brought back still stands down as the guard
        // remembers, though the index no longer says so (and the ledger is
        // never re-copied from the guard, which would bring an archived
        // thread back into it).
        if let Some(ledger) = self.guard.stood_down_ledger() {
            ledger.forget(thread);
        }
    }

    /// Prunes the guard, marks past their time, steers and what was handed
    /// or waits longer than [`DELIVERED_KEPT_MS`]; at most once a
    /// [`REACTIVE_PRUNE_EVERY_MS`] unless `force`.
    pub fn prune(&mut self, now: Millis, force: bool) {
        if !force && now - self.last_pruned < REACTIVE_PRUNE_EVERY_MS {
            return;
        }
        self.last_pruned = now;
        self.guard.prune(now);
        self.marks.retain(|_, mark| {
            let kept = if mark.active || !mark.pending.is_empty() { REACTIVE_PENDING_KEPT_MS } else { REACTIVE_MARK_KEPT_MS };
            !(mark.idle(now) && mark.messages.is_empty()) && now - mark.at < kept
        });
        self.handed.retain(|_, (_, _, at)| now - *at < DELIVERED_KEPT_MS);
        self.duplicates.expire(|at| now - at < DELIVERED_KEPT_MS);
        self.steers.expire(|at| now - at < DELIVERED_KEPT_MS);
        // The threads with nothing newer first, then, of those kept, the
        // lists (oldest first) holding something past its time.
        let live = |at: Millis| now - at < DELIVERED_KEPT_MS;
        self.pending.expire(live);
        let part: Vec<ThreadId> = self.pending.iter().filter(|(_, list)| list.iter().any(|advisory| !live(advisory.at))).map(|(thread, _)| thread.clone()).collect();
        for thread in &part {
            self.pending.edit(thread, |list| {
                list.retain(|advisory| live(advisory.at));
                newest_of(list)
            });
        }
    }

    /// How many threads have something waiting, something handed, a mark,
    /// and how many steers are kept: for tests.
    pub fn sizes(&self) -> (usize, usize, usize, usize) {
        (self.pending.len(), self.handed.len(), self.marks.len(), self.steers.len())
    }
}

/// When the newest of a thread's waiting `list` was told: its age in
/// [`ReactiveStaleWork::pending`]. None for an empty one, never kept.
fn newest_of(list: &[PendingAdvisory]) -> Option<Millis> {
    list.iter().map(|advisory| advisory.at).max()
}

/// `advisory` added to a thread's waiting `list` (HM-15b): a newer
/// revision of the same change takes the older's place; a decision drops
/// the older ones it replaces ([`PendingAdvisory::supersedes_older`]) and
/// is itself dropped for a newer one waiting that replaces it. Whether any
/// of them was to wake the thread as its turn ends carries over to what is
/// kept.
fn coalesce(list: &mut Vec<PendingAdvisory>, mut advisory: PendingAdvisory) {
    if list.iter().any(|kept| kept.supersedes_older(&advisory) && !(kept.at == advisory.at && kept.rev == advisory.rev)) {
        if advisory.wake_on_turn_end {
            for kept in list.iter_mut().filter(|kept| kept.supersedes_older(&advisory)) {
                kept.wake_on_turn_end = true;
            }
        }
        return;
    }
    let mut wake = false;
    list.retain(|older| {
        let gone = advisory.supersedes_older(older);
        wake |= gone && older.wake_on_turn_end;
        !gone
    });
    advisory.wake_on_turn_end |= wake;
    match list.iter_mut().find(|kept| kept.same_change(&advisory)) {
        Some(kept) if kept.rev <= advisory.rev => {
            advisory.wake_on_turn_end |= kept.wake_on_turn_end;
            *kept = advisory;
        }
        Some(kept) => kept.wake_on_turn_end |= advisory.wake_on_turn_end,
        None => list.push(advisory),
    }
}

/// A turn-end wake (HM-15b): its words, which of the changes waiting they
/// tell and which they had no room for, each oldest first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TurnEndWake {
    pub text: String,
    pub shown: Vec<PendingAdvisory>,
    pub left: Vec<PendingAdvisory>,
}

impl TurnEndWake {
    /// The newest change it tells that asked to wake the thread: what it was
    /// woken for. Told whenever any that waited asked to.
    pub fn woke(&self) -> Option<&PendingAdvisory> {
        self.shown.iter().filter(|advisory| advisory.wake_on_turn_end).max_by_key(|advisory| (advisory.rev, advisory.at))
    }
}

/// The message a turn-end wake (HM-15b) tells a thread of the changes
/// waiting for it (`list`, oldest first), in the order they came: as many
/// whole notices as fit in [`ADVISORY_MOST`] bytes, its newest ending in
/// [`WAKE_NOTICE_TAIL`] in place of the plain tail, so the turn updates its
/// own work alone, and how many were left out when room is left to say so.
/// Those that ask to wake it and reverse what it was told live
/// (`reverses`) come first, then the others that ask to, then the rest, the
/// newest of each first: what it is woken for is never what is left out.
/// None for none.
pub fn format_turn_end_wake(list: &[PendingAdvisory], reverses: impl Fn(&PendingAdvisory) -> bool) -> Option<TurnEndWake> {
    let words = |at: &[usize]| {
        let (last, before) = at.split_last()?;
        let notice = list[*last].notice.trim();
        let said = notice.strip_suffix(NOTICE_TAIL).or_else(|| notice.strip_suffix(WAKE_NOTICE_TAIL)).unwrap_or_else(|| notice.trim_end_matches('.'));
        let said = clip(said, STALE_NOTICE_MOST.saturating_sub(WAKE_NOTICE_TAIL.len()));
        let mut lines: Vec<&str> = before.iter().map(|at| list[*at].notice.trim()).collect();
        let last = format!("{said}{WAKE_NOTICE_TAIL}");
        lines.push(&last);
        Some(lines.join("\n"))
    };
    let mut order: Vec<usize> = (0..list.len()).rev().filter(|at| !list[*at].notice.trim().is_empty()).collect();
    let told = order.len();
    order.sort_by_key(|at| match &list[*at] {
        advisory if advisory.wake_on_turn_end && reverses(advisory) => 0,
        advisory if advisory.wake_on_turn_end => 1,
        _ => 2,
    });
    let mut chosen: Vec<usize> = Vec::new();
    let mut text = String::new();
    for at in order {
        let mut with = chosen.clone();
        with.push(at);
        with.sort_unstable();
        let more = words(&with)?;
        // One alone is cut to fit.
        if more.len() > ADVISORY_MOST {
            break;
        }
        (chosen, text) = (with, more);
    }
    if chosen.is_empty() {
        return None;
    }
    if let Some(more) = more_left(told - chosen.len()).filter(|more| text.len() + more.len() <= ADVISORY_MOST) {
        text.push_str(&more);
    }
    let (shown, left): (Vec<_>, Vec<_>) = list.iter().cloned().enumerate().partition(|(at, _)| chosen.contains(at));
    let bare = |list: Vec<(usize, PendingAdvisory)>| list.into_iter().map(|(_, advisory)| advisory).collect();
    Some(TurnEndWake { text, shown: bare(shown), left: bare(left) })
}

/// The line saying `left` changes were left out, or none for none.
fn more_left(left: usize) -> Option<String> {
    (left > 0).then(|| format!("\n({left} more change{} may bear on your work.)", if left == 1 { "" } else { "s" }))
}

/// The advisory a turn is told of the changes waiting for it (oldest
/// first): the newest whole notices that fit in [`ADVISORY_MOST`] bytes, in
/// the order they came, and how many more were left out when room is left
/// to say so. None for none.
pub fn format_advisory(list: &[PendingAdvisory]) -> Option<String> {
    let mut chosen: Vec<&str> = Vec::new();
    let mut used = 0usize;
    for advisory in list.iter().rev() {
        let notice = advisory.notice.trim();
        if notice.is_empty() {
            continue;
        }
        let cost = notice.len() + usize::from(!chosen.is_empty());
        if used + cost > ADVISORY_MOST {
            if chosen.is_empty() {
                chosen.push(notice);
            }
            break;
        }
        chosen.push(notice);
        used += cost;
    }
    if chosen.is_empty() {
        return None;
    }
    let left = list.iter().filter(|a| !a.notice.trim().is_empty()).count() - chosen.len();
    chosen.reverse();
    let mut text = chosen.join("\n");
    if let Some(more) = more_left(left).filter(|more| text.len() + more.len() <= ADVISORY_MOST) {
        text.push_str(&more);
    }
    Some(clip(&text, ADVISORY_MOST))
}

/// Whether a committed event is a change stale-work reacts to: a decision
/// recorded or superseded, a rule added or edited, a wiki page written,
/// said to be out of date or flagged by a path it watches, a deliverable
/// registered or given a committed revision; and work a thread took on
/// ([`claims_work`], Wave HM-10).
pub fn reacts_to(kind: EventKind) -> bool {
    matches!(
        kind,
        EventKind::RuleAdded
            | EventKind::RuleEdited
            | EventKind::WikiWritten
            | EventKind::WikiFlaggedStale
            | EventKind::WikiNeedsReview
            | EventKind::DeliverableRegistered
            | EventKind::DeliverableRevisionCommitted
    ) || decision_kind(kind)
        || claims_work(kind)
}

/// The thread whose write a watch-path check is, when its command says
/// (HM-9a's checks name it, even one the hub commits in its place).
pub fn watch_check_writer(event: &Event) -> Option<ThreadId> {
    let pill_proto::Cause::Command { id } = &event.cause else { return None };
    if !id.starts_with("stale-watch:") {
        return None;
    }
    let (_, rest) = id.split_once(&format!(":{WATCH_WRITER}"))?;
    let thread = rest.strip_suffix(":hub").unwrap_or(rest);
    ThreadId::parse(thread).ok()
}

/// One change to react to, as the runner noted it from its event: the
/// event, how deep the work that made it runs, and the runner's stale-work
/// batch it was handed off the loop in (0 until it is).
#[derive(Clone, Debug)]
pub struct NotedChange {
    pub event: Event,
    pub depth: u8,
    pub seq: u64,
}

/// A change read against the record, ready to plan.
#[derive(Clone, Debug)]
pub struct ReadChange {
    pub project: ProjectId,
    pub source: StaleSourceEvent,
    /// Where it came from, in plain words.
    pub label: String,
    /// 1 when it is reacted work or a routine's doing (it steers and wakes
    /// no one), else 0.
    pub depth: u8,
    /// Threads never told of it: a deliverable's own thread, which a
    /// member's revision already woke with its diff.
    pub skip: Vec<ThreadId>,
    /// Only threads of this role are told (a rule of one role).
    pub only_role: Option<RoleId>,
    /// A plain wiki write, a page the hub flagged as files it watches
    /// changed, or work taken on: told to running threads and on next
    /// turns, never waking an idle thread.
    pub wakes_nothing: bool,
    /// A deliverable newly registered, said so.
    pub registered: bool,
    /// The runner's stale-work batch it came in ([`NotedChange::seq`]): a
    /// thread forgotten after it was handed off is never told of it.
    pub seq: u64,
}

/// The open threads of one project, read once for a batch.
#[derive(Clone, Debug, Default)]
pub struct ProjectView {
    pub candidates: Vec<StaleCandidateThread>,
    pub folders: Vec<String>,
    /// Threads waiting in the queue for room: told on their next turn,
    /// never woken behind what they wait with.
    pub queued: std::collections::HashSet<ThreadId>,
    pub roles: HashMap<ThreadId, Option<RoleId>>,
    /// What each open thread works on, for duplicate work (Wave HM-10).
    pub work: HashMap<ThreadId, ActiveWork>,
    /// The project's name: its words say nothing of one thread's work.
    pub name: String,
    /// Its policy wakes an idle thread for a change on the same topic too
    /// (`CheckInPolicy::stale_work_idle_wakes`: `all`).
    pub wake_idle_topic: bool,
}

/// A batch of changes read against the record in one read: each change,
/// and each project's open threads once.
#[derive(Clone, Debug, Default)]
pub struct ReactiveBatch {
    pub changes: Vec<ReadChange>,
    pub projects: HashMap<ProjectId, ProjectView>,
    /// For work taken on (HM-10), each project's narrow view
    /// ([`drive_view`]): never its full one.
    pub work_views: HashMap<ProjectId, ProjectView>,
}

/// Reads a batch of noted changes: each one's source (a change named twice
/// in the batch, as a decision recorded and the one it superseded, read
/// once), whether it is a routine's doing, and each project's open threads,
/// once. Walls are not read here: [`walled_targets`] reads them for the
/// threads a change matches alone.
pub fn read_reactive_batch(store: &SqliteStore, remembered: &RememberedRequests, changes: &[NotedChange], now: Millis) -> Result<ReactiveBatch, pill_record::StoreError> {
    let mut batch = ReactiveBatch::default();
    let mut seen: BTreeSet<(StaleSourceKind, String, u64)> = BTreeSet::new();
    for noted in changes {
        // One change the store cannot read costs that change alone.
        match read_one(store, noted, now, &mut seen, &batch.projects) {
            Ok(Some((change, view))) => {
                if let Some(view) = view {
                    batch.projects.insert(change.project.clone(), view);
                }
                if change.source.kind() == StaleSourceKind::WorkClaim {
                    if let Err(why) = add_drive(store, remembered, &mut batch.work_views, &change, now) {
                        eprintln!("pill-hub: a change (event {}) was not checked for duplicate work: {why}", noted.event.seq);
                        continue;
                    }
                }
                batch.changes.push(change);
            }
            Ok(None) => {}
            Err(why) => eprintln!("pill-hub: a change (event {}) was not checked for stale work: {why}", noted.event.seq),
        }
    }
    Ok(batch)
}

/// One change of [`read_reactive_batch`], with its project's view when the
/// batch has none yet.
fn read_one(
    store: &SqliteStore,
    noted: &NotedChange,
    now: Millis,
    seen: &mut BTreeSet<(StaleSourceKind, String, u64)>,
    projects: &HashMap<ProjectId, ProjectView>,
) -> Result<Option<(ReadChange, Option<ProjectView>)>, pill_record::StoreError> {
    let Some(mut change) = read_change(store, &noted.event)? else { return Ok(None) };
    if !seen.insert((change.source.kind(), change.source.source_id().to_owned(), change.source.rev())) {
        return Ok(None);
    }
    let writer = watch_check_writer(&noted.event);
    change.depth = change.depth.max(noted.depth);
    change.seq = noted.seq;
    if routine_doing(store, &noted.event, writer.as_ref())? {
        change.depth = change.depth.max(1);
    }
    // A routine's thread taking work on (Invariant 9) steers no one.
    if let (StaleSourceKind::WorkClaim, Some(leader)) = (change.source.kind(), change.source.source_thread()) {
        if thread_routine_marked(store, leader)? {
            change.depth = change.depth.max(1);
        }
    }
    // Work taken on reads its own narrow view ([`add_drive`]), never this.
    let view = if change.source.kind() == StaleSourceKind::WorkClaim || projects.contains_key(&change.project) { None } else { Some(project_view(store, &change.project, now)?) };
    Ok(Some((change, view)))
}

/// The narrow view a leader's drive is planned against ([`drive_view`]),
/// read once per project in a batch, with each batch's leader in it.
fn add_drive(store: &SqliteStore, remembered: &RememberedRequests, views: &mut HashMap<ProjectId, ProjectView>, change: &ReadChange, now: Millis) -> Result<(), pill_record::StoreError> {
    let Some(leader) = change.source.source_thread() else { return Ok(()) };
    match views.get_mut(&change.project) {
        None => {
            views.insert(change.project.clone(), drive_view(store, remembered, &change.project, leader, now)?);
        }
        Some(view) if !view.work.contains_key(leader) => add_leader(store, remembered, view, &change.project, leader, now)?,
        Some(_) => {}
    }
    Ok(())
}

/// A leader a batch's view of `project` does not hold yet, added alone: its
/// [`ActiveWork`] (its own claim, or the one it works under, read through
/// the index of claimed items) and the folders it works in. Never the view
/// read again.
fn add_leader(store: &SqliteStore, remembered: &RememberedRequests, view: &mut ProjectView, project: &ProjectId, leader: &ThreadId, now: Millis) -> Result<(), pill_record::StoreError> {
    let Some(thread) = store.find::<Thread>(leader.as_str())? else { return Ok(()) };
    if thread.project.as_ref() != Some(project) || matches!(thread.state, ThreadState::Archived | ThreadState::Parked) || contact_owned(&thread) {
        return Ok(());
    }
    let memory_enabled = store.find::<Project>(project.as_str())?.is_some_and(|row| row.settings.memory.on);
    // Every claim of the project, as `drive_view` reads them: a helper
    // works under its ancestor's.
    let claims = claims_of(store, project, now)?;
    let registration = store.registration(leader)?;
    let work = active_work_of(store, remembered, &thread, registration.as_ref(), &claims, &HashMap::new(), memory_enabled, &mut HiveRoles::new());
    view.folders.extend(thread_roots(&thread).into_iter().filter(|folder| !folder.trim().is_empty()));
    view.folders.sort();
    view.folders.dedup();
    if thread.state == ThreadState::Queued {
        view.queued.insert(leader.clone());
    }
    view.roles.insert(leader.clone(), thread.role.clone());
    view.work.insert(leader.clone(), work);
    Ok(())
}

/// Whether a change is a routine's doing, as the record would mark it
/// (`reduce::routine::routine_mark`): its event says a routine, a routine
/// made it, or the thread that did (or wrote what a check flagged) runs a
/// routine's turn, was begun on one, or descends from a thread a routine
/// opened. Such a change reacts no further than an advisory: a reaction to
/// it would be the hub's own message, which carries no routine's mark.
pub fn routine_doing(store: &SqliteStore, event: &Event, writer: Option<&ThreadId>) -> Result<bool, pill_record::StoreError> {
    if event.detail.get("routine").is_some_and(|routine| !routine.is_null()) {
        return Ok(true);
    }
    if matches!(event.actor, Actor::Routine { .. }) {
        return Ok(true);
    }
    for thread in [event.actor.thread(), writer].into_iter().flatten() {
        if thread_routine_marked(store, thread)? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// `reduce::routine::thread_mark`, as the hub reads it: a thread a routine
/// opened or one it descends from (a helper or handoff, at any depth), one
/// begun on a routine's turn, or one whose own turn took a routine's
/// message.
fn thread_routine_marked(store: &SqliteStore, thread: &ThreadId) -> Result<bool, pill_record::StoreError> {
    let mut at = Some(thread.clone());
    for depth in 0..32 {
        let Some(id) = at else { return Ok(false) };
        // A thread gone from under the lineage may have been a routine's:
        // taken as one, as the record's own lineage does (fail closed).
        let Some(row) = store.find::<Thread>(id.as_str())? else { return Ok(true) };
        if matches!(row.origin, ThreadOrigin::Routine { .. }) || row.from_routine_turn.is_some() || (depth == 0 && row.turn_routine.is_some()) {
            return Ok(true);
        }
        at = match &row.origin {
            ThreadOrigin::Thread { thread } => Some(thread.clone()),
            _ => row.parent.as_ref().map(|parent| parent.thread.clone()),
        };
    }
    Ok(false)
}

/// Where a change came from, in plain words: the thread's title; the owner
/// (in the thread he said it in, when it names one), a decision the hub
/// captured from him included; Pill itself.
pub fn source_label(store: &SqliteStore, actor: &Actor, source_thread: Option<&ThreadId>, owners: bool) -> String {
    let title = |thread: &ThreadId| store.find::<Thread>(thread.as_str()).ok().flatten().and_then(|row| store.title_for(&Actor::Hub, &row).ok()).filter(|title| !title.trim().is_empty());
    let owner = |source_thread: Option<&ThreadId>| match source_thread.and_then(title) {
        Some(title) => format!("the owner, in {title}"),
        None => "the owner".to_owned(),
    };
    match actor {
        Actor::Member { .. } => owner(source_thread),
        Actor::Hub if owners => owner(source_thread),
        Actor::Thread { thread } => title(thread).unwrap_or_else(|| "another thread".to_owned()),
        Actor::Hub => "Pill".to_owned(),
        Actor::Routine { .. } => "a routine".to_owned(),
        Actor::Page { .. } => "a view".to_owned(),
        Actor::Outside { .. } => "an outside caller".to_owned(),
    }
}

/// What a committed event changed, read against the record as it is now:
/// none for an event that is no change stale-work reacts to, one outside a
/// project, one of a project that does not react ([`reactive_enabled`]), a
/// row gone, archived, removed or private.
pub fn read_change(store: &SqliteStore, event: &Event) -> Result<Option<ReadChange>, pill_record::StoreError> {
    let actor_thread = event.actor.thread().cloned();
    let rev = event.rev.0;
    let mut skip = Vec::new();
    let mut only_role = None;
    let mut wakes_nothing = false;
    let mut registered = false;
    let mut owners = false;
    let found = match event.kind {
        EventKind::RuleAdded | EventKind::RuleEdited => {
            let Some(rule) = store.find::<Rule>(&event.row.id)? else { return Ok(None) };
            let Scope::Project { project } = &rule.scope else { return Ok(None) };
            if rule.state != RuleState::Active || rule.private {
                return Ok(None);
            }
            only_role = rule.role.clone();
            // Whoever changed it: a later edit is never the first writer's.
            // Only a rule the hub added for a thread (a standing approval
            // it asked for) is that thread's.
            let source_thread = match (&event.actor, event.kind) {
                (Actor::Hub, EventKind::RuleAdded) => rule.origin.thread.clone(),
                _ => actor_thread,
            };
            Some((project.clone(), StaleSourceEvent::RuleChanged { id: rule.id.to_string(), text: rule.text.clone(), source_thread, rev }))
        }
        EventKind::WikiWritten | EventKind::WikiFlaggedStale | EventKind::WikiNeedsReview => {
            let Some(page) = store.find::<WikiPage>(&event.row.id)? else { return Ok(None) };
            let Some(project) = page.project.clone() else { return Ok(None) };
            if page.archived {
                return Ok(None);
            }
            let (stale_reason, watch_paths, source_thread) = match event.kind {
                EventKind::WikiFlaggedStale => (event.detail["reason"].as_str().map(str::to_owned).or(page.stale_reason.clone()), page.watch_paths.clone(), actor_thread),
                EventKind::WikiNeedsReview => {
                    // Flagged by the hub as files it watches changed: told to
                    // running threads and on next turns, never waking an idle
                    // one (HM-15a): a merge never resumes a herd of sandboxes.
                    wakes_nothing = true;
                    let paths: Vec<String> = event.detail["paths"].as_array().map(|paths| paths.iter().filter_map(|p| p.as_str().map(str::to_owned)).collect()).unwrap_or_default();
                    let reason = if paths.is_empty() { "files it watches changed".to_owned() } else { format!("files it watches changed: {}", paths.join(", ")) };
                    let watch = if paths.is_empty() { page.watch_paths.clone() } else { paths };
                    (Some(reason), watch, actor_thread.or_else(|| watch_check_writer(event)))
                }
                _ => {
                    wakes_nothing = true;
                    (None, page.watch_paths.clone(), actor_thread)
                }
            };
            // Matched against threads' own paths, which name no repository.
            let mut known: Vec<String> = store.find::<Project>(project.as_str())?.map(|row| row.settings.repos.iter().filter_map(|link| pill_proto::watch_repo_key(&link.repo)).collect()).unwrap_or_default();
            known.extend(event.detail["repo"].as_str().map(str::to_owned));
            let watch_paths = watch_paths.iter().flat_map(|path| pill_proto::watch_path_readings(path, &known)).map(str::to_owned).collect();
            let watch_triggered = event.kind == EventKind::WikiNeedsReview;
            Some((project, StaleSourceEvent::WikiChanged { slug: page.slug.clone(), title: page.title.clone(), stale_reason, watch_triggered, watch_paths, source_thread, rev }))
        }
        // The hub's own first revision of a file registered without one (a
        // note or a pin needed one): the bytes registered, nothing new.
        EventKind::DeliverableRevisionCommitted if crate::deliverables::is_initial_revision_event(event) => None,
        // Linking an existing deliverable to an outcome changes no file bytes.
        EventKind::DeliverableRegistered if event.detail["linked"].as_bool() == Some(true) => None,
        EventKind::DeliverableRegistered | EventKind::DeliverableRevisionCommitted => {
            let id = match event.kind {
                EventKind::DeliverableRegistered => {
                    registered = true;
                    event.row.id.clone()
                }
                _ => match event.detail["deliverable"].as_str() {
                    Some(id) => id.to_owned(),
                    None => return Ok(None),
                },
            };
            let Some(row) = store.find::<Deliverable>(&id)? else { return Ok(None) };
            let Some(project) = row.project.clone() else { return Ok(None) };
            if row.archived {
                return Ok(None);
            }
            // A member's revision wakes the deliverable's own thread with its
            // diff already (`deliverables::wake_on_events`).
            if event.kind == EventKind::DeliverableRevisionCommitted && matches!(event.actor, Actor::Member { .. }) {
                skip.extend(row.thread.clone());
            }
            let path = match &row.source {
                DeliverableSource::Node { path, .. } => Some(path.clone()),
                _ => None,
            };
            Some((project, StaleSourceEvent::DeliverableChanged { id: row.id.to_string(), path, title: row.name.clone(), source_thread: actor_thread, rev }))
        }
        kind if claims_work(kind) => {
            // Told to running threads and on queued ones' next turns, never
            // waking an idle one.
            wakes_nothing = true;
            work_claim_source(store, event)?
        }
        kind if decision_kind(kind) => match decision_source(store, event)? {
            Some((project, source, owner)) => {
                owners = owner;
                Some((project, source))
            }
            None => None,
        },
        _ => None,
    };
    let Some((project, source)) = found else { return Ok(None) };
    match store.find::<Project>(project.as_str())? {
        Some(row) if reactive_enabled(&row) => {}
        _ => return Ok(None),
    }
    // A leader's drive is named by the leader itself, whoever's command
    // made it (the member's first message registers the thread).
    let label = match &source {
        StaleSourceEvent::WorkClaimed { id, title, .. } if title.trim().is_empty() => id.clone(),
        StaleSourceEvent::WorkClaimed { title, .. } => title.clone(),
        _ => source_label(store, &event.actor, source.source_thread(), owners),
    };
    Ok(Some(ReadChange { project, source, label, depth: 0, skip, only_role, wakes_nothing, registered, seq: 0 }))
}

/// Whether `target` may see a change at all, as the record's own walls
/// say (`Viewer::of` the target): never when it straddles a sealed wall
/// (`SqliteStore::straddles`: it sees no project's work, its own
/// included, so a member's rule, decision or file with no thread is never
/// told to it); else the thread that made it, and the wiki page or
/// deliverable itself as the target reads it. A target whose row or
/// straddling cannot be read sees nothing (fail closed).
pub fn sees_source(store: &SqliteStore, target: &ThreadId, project: &ProjectId, source: &StaleSourceEvent, now: Millis) -> bool {
    let straddles = match store.find::<Thread>(target.as_str()) {
        Ok(Some(row)) => store.straddles(&row),
        Ok(None) => return false,
        Err(why) => Err(why),
    };
    match straddles {
        Ok(false) => {}
        Ok(true) => return false,
        Err(why) => {
            eprintln!("pill-hub: whether {target} straddles a sealed wall, for stale work, could not be read: {why}");
            return false;
        }
    }
    let actor = Actor::Thread { thread: target.clone() };
    if let Some(from) = source.source_thread().filter(|from| *from != target) {
        match store.sees_thread_ids(&actor, std::slice::from_ref(from)) {
            Ok(seen) if seen.contains(from) => {}
            _ => return false,
        }
    }
    match source {
        StaleSourceEvent::WikiChanged { slug, .. } => store.wiki_read(&actor, &WikiReadArgs { project: Some(project.clone()), slug: slug.clone(), ..WikiReadArgs::default() }, now).is_ok(),
        StaleSourceEvent::DeliverableChanged { id, .. } => store.deliverables_read(&actor, "deliverables.get", serde_json::json!({ "deliverable": id })).is_ok(),
        _ => true,
    }
}

/// Of `targets` (the threads a change matched), those that may not see it
/// ([`sees_source`]): read only for matches, never for every thread.
pub fn walled_targets(store: &SqliteStore, project: &ProjectId, source: &StaleSourceEvent, targets: &[ThreadId], now: Millis) -> std::collections::HashSet<ThreadId> {
    targets.iter().filter(|target| !sees_source(store, target, project, source, now)).cloned().collect()
}

/// One change's matches, to have their walls read ([`walled_batch`]).
#[derive(Clone, Debug)]
pub struct WallAsk {
    pub project: ProjectId,
    pub source: StaleSourceEvent,
    pub targets: Vec<ThreadId>,
}

/// [`walled_targets`] of every one of `asks`, in order, on one state of the
/// record: what a thread's walls say is read once for the thread, and what
/// a page or a deliverable says once for it, never once for each pair.
pub fn walled_batch(store: &SqliteStore, asks: &[WallAsk], now: Millis) -> Vec<HashSet<ThreadId>> {
    let mut sight = BatchSight::new(store, asks, now);
    asks.iter().map(|ask| ask.targets.iter().filter(|target| !sight.sees(target, &ask.project, &ask.source)).cloned().collect()).collect()
}

/// [`sees_source`] for many threads and changes on one state of the
/// record, each answer kept.
///
/// Whether a thread reads a page is two questions that never bear on each
/// other: whether it reads that project's wiki, and whether the page is
/// there. A deliverable is the same: whether the thread reads the
/// deliverables of its project (or, outside projects, of its scope), and
/// whether it is there. So the record's own read is made as the thread once
/// per wiki or place, on a page or deliverable known to be there, and as the
/// hub (which sees all) once per page or deliverable. Every answer is still
/// the record's, and one that fails is kept as not seen: at most stricter
/// than [`sees_source`], never looser.
struct BatchSight<'s> {
    store: &'s SqliteStore,
    now: Millis,
    /// Whether each thread is there and straddles no sealed wall.
    open: HashMap<ThreadId, bool>,
    /// The threads whose changes each thread matched, itself aside: looked
    /// at together, the first time one is asked of.
    writers: HashMap<&'s ThreadId, HashSet<&'s ThreadId>>,
    /// Of those, the ones each thread sees.
    threads: HashMap<ThreadId, HashSet<ThreadId>>,
    /// Whether each thread reads a project's wiki.
    wikis: HashMap<(ThreadId, ProjectId), bool>,
    pages: HashMap<(ProjectId, String), bool>,
    /// Whether each thread reads the deliverables of a place.
    places: HashMap<(ThreadId, DeliverablePlace), bool>,
    /// Each deliverable's place; None when it cannot be read.
    deliverables: HashMap<String, Option<DeliverablePlace>>,
}

/// All of a deliverable that says who sees it: its project, and outside
/// projects its scope.
type DeliverablePlace = (Option<ProjectId>, DeliverableScope);

impl<'s> BatchSight<'s> {
    fn new(store: &'s SqliteStore, asks: &'s [WallAsk], now: Millis) -> BatchSight<'s> {
        let mut writers: HashMap<&ThreadId, HashSet<&ThreadId>> = HashMap::new();
        for ask in asks {
            let Some(from) = ask.source.source_thread() else { continue };
            for target in ask.targets.iter().filter(|target| *target != from) {
                writers.entry(target).or_default().insert(from);
            }
        }
        BatchSight { store, now, open: HashMap::new(), writers, threads: HashMap::new(), wikis: HashMap::new(), pages: HashMap::new(), places: HashMap::new(), deliverables: HashMap::new() }
    }

    /// [`sees_source`].
    fn sees(&mut self, target: &ThreadId, project: &ProjectId, source: &StaleSourceEvent) -> bool {
        if !self.is_open(target) {
            return false;
        }
        if let Some(from) = source.source_thread().filter(|from| *from != target) {
            if !self.sees_thread(target, from) {
                return false;
            }
        }
        match source {
            StaleSourceEvent::WikiChanged { slug, .. } => self.reads_page(target, project, slug),
            StaleSourceEvent::DeliverableChanged { id, .. } => self.reads_deliverable(target, id),
            _ => true,
        }
    }

    fn is_open(&mut self, target: &ThreadId) -> bool {
        if let Some(open) = self.open.get(target) {
            return *open;
        }
        let open = match self.store.find::<Thread>(target.as_str()).and_then(|row| row.map(|row| self.store.straddles(&row)).transpose()) {
            Ok(straddles) => straddles == Some(false),
            Err(why) => {
                eprintln!("pill-hub: whether {target} straddles a sealed wall, for stale work, could not be read: {why}");
                false
            }
        };
        self.open.insert(target.clone(), open);
        open
    }

    /// Every writer `target` is asked of is read at once: who it is is read
    /// once for them all. If one cannot be read, it sees none of them.
    fn sees_thread(&mut self, target: &ThreadId, from: &ThreadId) -> bool {
        if let Some(seen) = self.threads.get(target) {
            return seen.contains(from);
        }
        let froms: Vec<ThreadId> = self.writers.get(target).into_iter().flatten().map(|from| (*from).clone()).collect();
        let seen = self.store.sees_thread_ids(&Actor::Thread { thread: target.clone() }, &froms).unwrap_or_else(|why| {
            eprintln!("pill-hub: which threads {target} sees, for stale work, could not be read: {why}");
            HashSet::new()
        });
        let sees = seen.contains(from);
        self.threads.insert(target.clone(), seen);
        sees
    }

    fn reads_page(&mut self, target: &ThreadId, project: &ProjectId, slug: &str) -> bool {
        let (store, now) = (self.store, self.now);
        let read = |actor: &Actor| store.wiki_read(actor, &WikiReadArgs { project: Some(project.clone()), slug: slug.to_owned(), ..WikiReadArgs::default() }, now).is_ok();
        let there = *self.pages.entry((project.clone(), slug.to_owned())).or_insert_with(|| read(&Actor::Hub));
        there && *self.wikis.entry((target.clone(), project.clone())).or_insert_with(|| read(&Actor::Thread { thread: target.clone() }))
    }

    fn reads_deliverable(&mut self, target: &ThreadId, id: &str) -> bool {
        let store = self.store;
        let read = |actor: &Actor| store.deliverables_read(actor, "deliverables.get", serde_json::json!({ "deliverable": id })).is_ok();
        let place = self.deliverables.entry(id.to_owned()).or_insert_with(|| {
            let row = store.find::<Deliverable>(id).ok().flatten()?;
            read(&Actor::Hub).then_some((row.project, row.scope))
        });
        let Some(place) = place.clone() else { return false };
        *self.places.entry((target.clone(), place)).or_insert_with(|| read(&Actor::Thread { thread: target.clone() }))
    }
}

/// A thread a turn-end wake (HM-15b, `S04`) may wake, as the record has it
/// now ([`turn_end_wake_target`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TurnEndTarget {
    pub project: ProjectId,
    /// Its last turn was the hub's own.
    pub turn_by_hub: bool,
    /// Its last turn was a stale-work wake, as the record keeps it
    /// ([`StaleCandidateThread::last_turn_was_stale_wake`], HM-16).
    pub last_turn_was_stale_wake: bool,
    /// Of the sources asked about, by their place, those it may not see
    /// ([`sees_source`]).
    pub walled: Vec<usize>,
}

/// Whether `thread`, whose turn just completed with a high change held
/// back by its steer cooldown or burst cap still waiting, may be woken for
/// it now (HM-15b), read fresh and
/// failing closed: it exists, is at rest (warm or asleep) with nothing in its queue, is a
/// project's thread neither archived nor parked, nor a contact's
/// conversation nor a hidden check-in; its project reacts
/// ([`reactive_enabled`]); and, as [`project_view`] reads it, it is neither
/// finished, long idle, nor failed or interrupted before it ever began a turn. Each of `sources` is checked against its walls
/// ([`sees_source`]): one it may not see is named in
/// [`TurnEndTarget::walled`]. None when any of this does not hold.
pub fn turn_end_wake_target(store: &SqliteStore, thread: &ThreadId, sources: &[StaleSourceEvent], now: Millis) -> Result<Option<TurnEndTarget>, pill_record::StoreError> {
    // The thread alone, with its registration in brief, on primary keys:
    // never its project's other threads (itm_01MA8M4JMC4979MS45F7F0WWBG).
    let Some(open) = store.thread_with_registration(thread)? else { return Ok(None) };
    let row = &open.thread;
    if !matches!(row.state, ThreadState::Warm | ThreadState::Asleep) || !row.queued.is_empty() || contact_owned(row) || row.origin.is_hidden_hub() {
        return Ok(None);
    }
    let Some(project) = row.project.clone() else { return Ok(None) };
    let Some(project_row) = store.find::<Project>(project.as_str())? else { return Ok(None) };
    if !reactive_enabled(&project_row) {
        return Ok(None);
    }
    // As [`project_view`] classes it ([`classify_rest`]), read for it alone.
    if open.summary.latest_reason == Some(pill_proto::RegReason::Finish) || failed_never_started(row) {
        return Ok(None);
    }
    let rest = classify_rest(store, row, &project, now)?;
    if rest.is_finished || rest.is_long_idle {
        return Ok(None);
    }
    let last_turn_was_stale_wake = rest.last_turn_by_hub && !rested(row, now) && {
        let woken = std::slice::from_ref(&row.id);
        store.stale_woken_threads(woken).unwrap_or_else(|why| {
            eprintln!("pill-hub: thread {thread} was not read for stale wakes: {why}");
            HashSet::new()
        })
        .contains(&row.id)
    };
    let walled = sources.iter().enumerate().filter(|(_, source)| !sees_source(store, thread, &project, source, now)).map(|(at, _)| at).collect();
    Ok(Some(TurnEndTarget { project, turn_by_hub: row.turn_by == Some(Actor::Hub), last_turn_was_stale_wake, walled }))
}

/// How [`project_view`] classes one thread at rest, read for that thread
/// alone ([`turn_end_wake_target`]): whether its claim ended while it holds
/// no live one (finished), it rested over a day holding none (long idle),
/// and its last turn, holding none, was the hub's. One thing differs from
/// the view, on purpose: a thread rested over a day is never read for its
/// ended claims here, so `is_finished` stays false where the view may say
/// it is finished as well as long idle. A turn-end wake refuses either
/// alike, so it decides the same.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct RestClass {
    is_finished: bool,
    is_long_idle: bool,
    last_turn_by_hub: bool,
}

/// [`RestClass`] of `row`, at rest in `project`, as [`project_view`] reads
/// it among its project's threads: the project's live claims (read as the
/// view reads them, there being one at rest), the lineage walked only when
/// the claims may keep it, and its ended claims read from its own start
/// alone, only when it may be finished by one (at rest, not long idle, its
/// last turn not a member's: what the view reads them for, its ended
/// claims those of items changed after the oldest such thread was made,
/// and none before a thread was made names it).
fn classify_rest(store: &SqliteStore, row: &Thread, project: &ProjectId, now: Millis) -> Result<RestClass, pill_record::StoreError> {
    if !resting(row) {
        return Ok(RestClass::default());
    }
    let rested_long = rested(row, now);
    let claim_ended = !member_turn(row) && !rested_long && ended_claims_of(store, project, now, Revision(row.created_rev.0.saturating_sub(1))).contains(&row.id);
    let hub = hub_turn(row);
    if !(rested_long || claim_ended || hub) {
        return Ok(RestClass::default());
    }
    let claims = claims_of(store, project, now)?;
    let has_live_claim = !claims.is_empty() && (claims.contains_key(&row.id) || ancestors_of(store, row, &HashMap::new()).iter().any(|ancestor| claims.contains_key(ancestor)));
    if has_live_claim {
        return Ok(RestClass::default());
    }
    Ok(RestClass { is_finished: claim_ended, is_long_idle: rested_long, last_turn_by_hub: hub })
}

/// Whether a thread is at rest (not running).
fn resting(thread: &Thread) -> bool {
    thread.state != ThreadState::Running
}

/// Whether a thread's last turn was a member's.
fn member_turn(thread: &Thread) -> bool {
    matches!(thread.turn_by, Some(Actor::Member { .. }))
}

/// Whether a thread's last turn was the hub's own.
fn hub_turn(thread: &Thread) -> bool {
    thread.turn_by == Some(Actor::Hub)
}

/// Whether a thread rested over [`IDLE_WAKE_MAX_AGE_MS`] by `now`: from its
/// last turn's end; a thread that never had one, from its last piece, else
/// from when it was made (an id read as made at 0 never ages).
fn rested(thread: &Thread, now: Millis) -> bool {
    match thread.last_turn.as_ref() {
        Some(turn) => now.saturating_sub(turn.at) > IDLE_WAKE_MAX_AGE_MS,
        None => {
            let origin_at = thread.last_at.unwrap_or_else(|| thread.id.made_at());
            origin_at > 0 && now.saturating_sub(origin_at) > IDLE_WAKE_MAX_AGE_MS
        }
    }
}

/// Whether a thread at rest has its only turn failed, or interrupted (cut
/// to be tried again, its sandbox not reached and parked; a member's stop
/// or an edit of its message before it began), before its harness began
/// one (nothing of it written): a wake would only queue another start
/// behind it.
fn failed_never_started(thread: &Thread) -> bool {
    resting(thread) && thread.last_seq == 0 && thread.last_at.is_none() && thread.last_turn.as_ref().is_some_and(|turn| matches!(turn.how, HowEnded::Failed | HowEnded::Interrupted))
}

/// Whether a thread is a contact's conversation (`assistant::is_contact_owned`
/// for a project's thread): tagged for a contact not of the owner's tier,
/// or opened by a channel for one. The owner's internal changes never reach
/// it: what it is told, it may say to them.
pub fn contact_owned(row: &Thread) -> bool {
    row.assistant.as_ref().is_some_and(|tag| tag.contact_tier != Tier::Owner) || matches!(row.origin, ThreadOrigin::Channel { .. })
}

/// The most of a project's deliverables read for its threads' links: the
/// newest changed.
const LINKED_DELIVERABLES_MOST: u32 = 500;

/// The open threads of `project` a change may bear on, as the record has
/// them now, and the folders the project works in: every thread neither
/// archived nor parked, nor a contact's conversation ([`contact_owned`]),
/// each with its registration, its paths and deliverables, its last line,
/// and whether it runs. Every one is taken to see the change here: the
/// walls are read for matches alone ([`walled_targets`]).
pub fn project_view(store: &SqliteStore, project: &ProjectId, now: Millis) -> Result<ProjectView, pill_record::StoreError> {
    let mut view = ProjectView::default();
    let Some(row) = store.find::<Project>(project.as_str())? else { return Ok(view) };
    view.wake_idle_topic = row.check_in_policy.stale_work_idle_wakes == pill_proto::StaleIdleWakeMode::All;
    view.name = row.name.clone();
    let memory_enabled = row.settings.memory.on;
    let mut folders: Vec<String> = row.settings.sent.folders.iter().map(|f| f.path.clone()).collect();
    let mut deliverables: HashMap<ThreadId, Vec<String>> = HashMap::new();
    // One read of the project's own (its open ones, newest first), never
    // the workspace's.
    let listed = store.deliverables_list(&Actor::Hub, &pill_proto::DeliverablesListArgs { project: Some(project.clone()), limit: Some(LINKED_DELIVERABLES_MOST), ..Default::default() }).unwrap_or(serde_json::Value::Null);
    for found in listed["deliverables"].as_array().into_iter().flatten() {
        let Ok(deliverable) = serde_json::from_value::<Deliverable>(found.clone()) else { continue };
        let Some(thread) = deliverable.thread.as_ref() else { continue };
        let linked = deliverables.entry(thread.clone()).or_default();
        linked.push(deliverable.id.to_string());
        if let DeliverableSource::Node { path, .. } = &deliverable.source {
            linked.push(path.clone());
        }
    }
    // One read of the project's open threads, each with its registration
    // in brief (itm_01MA8M4JMC4979MS45F7F0WWBG): never every thread's
    // project, nor a read of each thread and its registration.
    let mut rows: Vec<pill_record::OpenThread> = store.open_threads_with_registrations(project)?;
    rows.retain(|open| !contact_owned(&open.thread));
    // A thread at rest holding no live claim, of its own or through an
    // ancestor, is never woken when it is long idle (over a day since its
    // last turn; one that never turned, since its last piece, else since
    // its id says it was made), nor when a claim it held has ended and its last turn is
    // not a member's (its work done or let go, HM-15a); its last turn the
    // hub's own, it is marked for the planner, which
    // never wakes again one it woke itself (HM-15a). The project's live
    // claims are read once, whenever the project has an open thread (a running
    // one needs its claimed items and `touches` too); its ended
    // ones only when one at rest, not long idle already, last turned by
    // someone other than a member, from the oldest such thread's start (no item last changed
    // before a thread was made names it). A thread's lineage is walked
    // only when one of these may apply and it holds no claim itself.
    let rested_now = |thread: &Thread| rested(thread, now);
    // The same read gives every live claim each thread holds itself: their
    // items (a change naming one is concrete overlap) and their `touches`
    // paths (folded into its focus paths below).
    let (claims, held) = if !rows.is_empty() { claims_and_held_of(store, project, now)? } else { (Claims::new(), Held::new()) };
    let ended = match rows.iter().map(|open| &open.thread).filter(|thread| resting(thread) && !member_turn(thread) && !rested_now(thread)).map(|thread| thread.created_rev).min() {
        Some(from) => ended_claims_of(store, project, now, Revision(from.0.saturating_sub(1))),
        None => HashSet::new(),
    };
    let parents: Lineage = if claims.is_empty() { HashMap::new() } else { rows.iter().map(|open| (open.thread.id.clone(), lineage_link(&open.thread))).collect() };
    let has_live_claim = |thread: &Thread| !claims.is_empty() && (claims.contains_key(&thread.id) || ancestors_of(store, thread, &parents).iter().any(|ancestor| claims.contains_key(ancestor)));
    let claim_ended = |thread: &Thread| !member_turn(thread) && ended.contains(&thread.id);
    // Each at rest holding no live claim, its lineage walked once.
    let rows: Vec<(pill_record::OpenThread, bool)> = rows
        .into_iter()
        .map(|open| {
            let thread = &open.thread;
            let unclaimed_rest = resting(thread) && (rested_now(thread) || claim_ended(thread) || hub_turn(thread)) && !has_live_claim(thread);
            (open, unclaimed_rest)
        })
        .collect();
    // Of those whose last turn is the hub's, the ones it last queued a
    // stale wake (HM-16): one indexed read of each one's newest queued
    // events, only when there is one. A read that fails costs this alone
    // (fail soft: the planner's own memory of its wakes still holds).
    // A long-idle one is never woken anyway: not read.
    let hub_rest: Vec<ThreadId> = rows.iter().filter(|(open, unclaimed_rest)| *unclaimed_rest && hub_turn(&open.thread) && !rested_now(&open.thread)).map(|(open, _)| open.thread.id.clone()).collect();
    let stale_woken = if hub_rest.is_empty() {
        HashSet::new()
    } else {
        store.stale_woken_threads(&hub_rest).unwrap_or_else(|why| {
            eprintln!("pill-hub: the threads of project {project} were not read for stale wakes: {why}");
            HashSet::new()
        })
    };
    for (open, unclaimed_rest) in rows {
        let pill_record::OpenThread { thread, registration, summary } = open;
        folders.extend(thread_roots(&thread));
        // Its registration's revisions in brief, never its history: who
        // wrote them and its description, and whether the latest says it finished (the default
        // for a thread never registered).
        let short_desc_from_prompt = registration.is_some() && !summary.has_non_hub_desc;
        let is_finished = summary.latest_reason == Some(pill_proto::RegReason::Finish) || (unclaimed_rest && claim_ended(&thread));
        let is_long_idle = unclaimed_rest && rested_now(&thread);
        let last_turn_by_hub = unclaimed_rest && hub_turn(&thread);
        let last_turn_was_stale_wake = last_turn_by_hub && stale_woken.contains(&thread.id);
        // Its only turn failed before its harness began one (nothing of it
        // written): a wake would only queue another start behind it.
        let is_failed_never_started = failed_never_started(&thread);
        // A thread that said itself it works on no paths (as `registered_no_paths`)
        // is held to that: the task paths it was started with say nothing.
        let said_no_paths = summary.has_non_hub_revision && registration.as_ref().is_some_and(|reg| reg.focus_paths.is_empty());
        let (title, short_desc) = told_words(store, &thread, registration.as_ref().map(|reg| (reg.current_title.as_str(), reg.current_desc.as_str())));
        let mut focus_paths = registration.map(|reg| reg.focus_paths).unwrap_or_default();
        let own_claims = held.get(&thread.id);
        if !said_no_paths {
            focus_paths.extend(thread.paths.iter().cloned());
            for (_, touches) in own_claims.into_iter().flatten() {
                for path in touches {
                    if !focus_paths.contains(path) {
                        focus_paths.push(path.clone());
                    }
                }
            }
        }
        let claimed_items: Vec<ItemId> = own_claims.into_iter().flatten().map(|(item, _)| item.clone()).collect();
        // Its request (at most `DUPLICATE_PROMPT_MOST` bytes), which says
        // what it works on, and its last line (a thread still in its first
        // turn has none yet), each once.
        let mut recent_terms: Vec<String> = latest_request(&thread).into_iter().collect();
        let line = thread.last_line.trim();
        if !line.is_empty() && !recent_terms.iter().any(|request| request.trim() == line) {
            recent_terms.push(line.to_owned());
        }
        // Waiting in the queue, or at rest with messages queued still (one
        // refused, its start failed): told on its next turn, never woken
        // behind them (the `no_wake` of [`StaleWorkPlanner::plan_ranked`]).
        if thread.state == ThreadState::Queued || (resting(&thread) && !thread.queued.is_empty()) {
            view.queued.insert(thread.id.clone());
        }
        view.roles.insert(thread.id.clone(), thread.role.clone());
        view.candidates.push(StaleCandidateThread {
            project_id: thread.project.clone(),
            title,
            short_desc,
            short_desc_from_prompt,
            is_finished,
            is_long_idle,
            is_failed_never_started,
            last_turn_by_hub,
            last_turn_was_stale_wake,
            focus_paths,
            linked_deliverables: deliverables.remove(&thread.id).unwrap_or_default(),
            claimed_items,
            recent_terms,
            is_running: thread.state == ThreadState::Running,
            memory_enabled,
            is_archived: false,
            is_hidden_check_in: thread.origin.is_hidden_hub(),
            viewer_can_see_source: true,
            thread_id: thread.id,
        });
    }
    folders.retain(|folder| !folder.trim().is_empty());
    folders.sort();
    folders.dedup();
    view.folders = folders;
    Ok(view)
}

/// The ids a reaction's steer and wake are committed under: one per
/// change's revision and thread, so the record does each once however
/// often it is told.
pub fn reaction_id(what: &str, source: &StaleSourceEvent, thread: &ThreadId) -> String {
    format!("stale-{what}:{thread}:{}:{}:{}", source.kind().as_str(), source.source_id(), source.rev())
}

/// Whether an event kind is a decision recorded or superseded (HM-5's
/// ledger).
pub fn decision_kind(kind: EventKind) -> bool {
    matches!(kind, EventKind::DecisionRecorded | EventKind::DecisionSuperseded)
}

/// A decision's change, read against the record (HM-5's ledger): the
/// decision recorded, or, for one superseded, the decision that took its
/// place, and whether it is the owner's. Both name the same change, so it
/// is read once ([`read_reactive_batch`]) and the guard tells it once. Only
/// one still in force reacts: a decision retracted, or itself superseded
/// since, says nothing to act on.
fn decision_source(store: &SqliteStore, event: &Event) -> Result<Option<(ProjectId, StaleSourceEvent, bool)>, pill_record::StoreError> {
    let id = match event.kind {
        EventKind::DecisionSuperseded => match event.detail["superseded_by"].as_str() {
            Some(id) => id.to_owned(),
            None => return Ok(None),
        },
        _ => event.row.id.clone(),
    };
    let Some(decision) = store.find::<DecisionRow>(&id)? else { return Ok(None) };
    if decision.status != DecisionStatus::Active {
        return Ok(None);
    }
    let decided_by = match decision.decided_by {
        DecisionAuthor::Owner => DecidedBy::Owner,
        DecisionAuthor::Agent => DecidedBy::Agent,
    };
    // The revision it was recorded at: a superseded event in the same
    // command names the same change.
    let rev = if decision.created_rev.0 > 0 { decision.created_rev.0 } else { event.rev.0 };
    let source_thread = event.actor.thread().cloned().or_else(|| decision.thread.clone());
    let owners = decided_by == DecidedBy::Owner;
    Ok(Some((
        decision.project.clone(),
        StaleSourceEvent::DecisionChanged {
            id: decision.id.to_string(),
            title: decision.title.clone(),
            statement: decision.statement.clone(),
            supersedes: decision.supersedes.as_ref().map(ToString::to_string),
            decided_by,
            source_thread,
            rev,
        },
        owners,
    )))
}

// ============================================================ duplicate work

// Wave HM-10: the same work asked of many threads at once (or again, a few
// minutes on) collapses to the one that leads it. Nothing here is written to
// the record and no tool is added: what a thread works on is read from its
// registration, the item it holds and the request it is about to run, and
// every notice is told per turn (a steer, or the message's context), never
// in an opening.

/// The most duplicate drives one leader's claim steers at once: past
/// [`MAX_REACTIVE_TARGETS`], so twenty threads asked the same thing are all
/// told in one go.
pub const MAX_DUPLICATE_WORK_TARGETS: usize = 32;
/// The least meaningful words two requests share to be the same work.
pub const DUPLICATE_MIN_SHARED: usize = 3;
/// The least share of the smaller request's words the other says too.
pub const DUPLICATE_OVERLAP_MIN: f64 = 0.60;
/// With [`DUPLICATE_OVERLAP_MIN`], the least share of the larger request's
/// words the smaller says too: a large bag of words (a coordinator, a long
/// discussion) never matches every short request of its domain.
pub const DUPLICATE_LARGER_MIN: f64 = 0.30;
/// The least share of both requests' words together they both say.
pub const DUPLICATE_JACCARD_MIN: f64 = 0.45;
/// The least share of the smaller request's own words (never the shared
/// file's) two threads on one file share to be the same work when both
/// requests name that file ([`same_path_request`]), with
/// [`DUPLICATE_LARGER_MIN`] of the larger's; [`DUPLICATE_OVERLAP_MIN`] when
/// either names it not.
pub const DUPLICATE_SAME_PATH_OVERLAP_MIN: f64 = 0.50;
/// The most bytes of a request read as what a thread works on.
pub const DUPLICATE_PROMPT_MOST: usize = 512;
/// The most bytes a duplicate-work steer takes.
pub const DUPLICATE_NOTICE_MOST: usize = STALE_NOTICE_MOST;
/// The most bytes the turn-start duplicate block takes.
pub const ACTIVE_DUPLICATE_NOTICE_MOST: usize = 350;
/// How deep a thread's lineage is followed, as `thread_routine_marked` does.
pub const LINEAGE_DEPTH_MOST: usize = 32;

/// Whether a thread works now.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum WorkActivity {
    Running,
    Queued,
    Idle,
}

/// An open item a thread holds the live claim of, or works under.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClaimedWork {
    pub item: String,
    pub title: String,
    pub paths: Vec<String>,
    pub claimed_at: Millis,
    /// The thread works under the claim of an ancestor (a helper of the
    /// holder), never holding the item itself: it leads as a claim does and
    /// keeps apart from other items' work, but two threads under one such
    /// item are matched by their own work, never as the same item, and the
    /// item's paths are not its own ([`duplicate_intent_match`]).
    pub inherited: bool,
}

/// What one open thread of a project works on, for duplicate work: who it
/// is, what it says it does (its registration's title and description, and
/// the item it holds), its paths, and where it sits in the leader order
/// ([`outranks`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveWork {
    pub thread_id: ThreadId,
    /// Its title, as shown: its registration's, else its row's.
    pub title: String,
    /// Its words: its title, its description (a thread registered from its
    /// first message: that message) and the title of the item it holds
    /// itself (never one it works under, an ancestor's).
    pub text: String,
    pub focus_paths: Vec<String>,
    /// The item it holds, the earliest claimed when several; a thread
    /// holding none, the item its nearest ancestor holds (a helper works
    /// under its parent's claim).
    pub claimed: Option<ClaimedWork>,
    /// The item the hub started it (or its nearest such ancestor) on
    /// (`ReactionScope::Item`), lower-cased: what it works on even with no
    /// live claim (a check-in re-held the item). Only ever keeps two threads
    /// apart ([`work_item`]); never a claim of the item.
    pub scoped_item: Option<String>,
    /// When it took its work on: its registration, else its turn's start.
    pub started_at: Millis,
    pub activity: WorkActivity,
    /// The threads it descends from (parent first), at most
    /// [`LINEAGE_DEPTH_MOST`] deep.
    pub ancestors: Vec<ThreadId>,
    pub hidden_check_in: bool,
    pub memory_enabled: bool,
    /// It only reads: its role does, or the role of the thread it helps.
    /// Never steered nor blocked as a duplicate, and never a leader, unless
    /// it holds the very item.
    pub read_only: bool,
    /// It registered itself, explicitly, with no focus paths (a reviewer,
    /// an auditor, work with no files). Never steered nor blocked as a
    /// duplicate; it leads only threads with no focus paths of their own.
    /// Two of one role, each with no paths, are matched all the same
    /// ([`same_pathless_role`], HM-16).
    pub registered_no_paths: bool,
    /// Its role (HM-16), only when it is not a project's Hive role
    /// ([`work_role`]): two threads of one such role with no paths (two
    /// reviewers, two auditors) may duplicate each other. A project's
    /// discussions and coordinators, all in its Hive role, have none here,
    /// and are matched as before HM-16.
    pub role: Option<RoleId>,
    /// The thread it helps ([`sibling_parent`]): its parent when it is a
    /// helper (never a handoff nor a fork), else the thread that started
    /// it. Two helpers of one parent are siblings ([`same_sibling_parent`]),
    /// each on its own slice of the parent's work.
    pub sibling_parent: Option<ThreadId>,
    /// The harness, model and effort it runs on, trimmed and lower-cased;
    /// None when unset. Two siblings on different ones are run side by side
    /// on purpose ([`distinct_execution_target`]).
    pub harness: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    /// Its title was given to it (by the member, a thread, or its own
    /// registration), never only taken from its first message nor given by
    /// the hub's Naming model (`Thread::title_by_hub`): only then do two siblings'
    /// titles keep them apart ([`distinct_sibling_titles`]).
    pub explicit_title: bool,
}

impl ActiveWork {
    /// Its place in the leader order: a held item before none, then the
    /// earlier, then the smaller id.
    pub fn leader_key(&self) -> (u8, Millis, &str) {
        match &self.claimed {
            Some(claimed) => (0, claimed.claimed_at, self.thread_id.as_str()),
            None => (1, self.started_at, self.thread_id.as_str()),
        }
    }

    /// Whether it works now: running, waiting in the queue, or holding an
    /// item.
    pub fn is_active(&self) -> bool {
        self.activity != WorkActivity::Idle || self.claimed.is_some()
    }

    /// Its paths and those of the item it holds itself (never one it works
    /// under, an ancestor's: two helpers of one holder share those).
    fn paths(&self) -> impl Iterator<Item = &String> {
        self.focus_paths.iter().chain(self.claimed.iter().filter(|claimed| !claimed.inherited).flat_map(|claimed| claimed.paths.iter()))
    }
}

/// No words left out ([`WorkTerms::bare`]).
static NO_WORDS: BTreeSet<String> = BTreeSet::new();

/// One thread's work with what [`duplicate_intent_match`] reads of its
/// words, each reading made when first asked and then kept: matched against
/// every other thread of a project, its request is read once, never once
/// for each pair (itm_01MAFXSKHYD5857DZAHBZ40MCM).
struct WorkTerms<'a, 'c> {
    work: &'a ActiveWork,
    folders: &'c [String],
    ignored: &'c BTreeSet<String>,
    /// [`request_words`] of its text.
    words: OnceCell<BTreeSet<String>>,
    /// [`request_words`] of its text outside the files it names.
    prose: OnceCell<BTreeSet<String>>,
    /// [`item_ids_in`] its text.
    items: OnceCell<BTreeSet<String>>,
    /// [`named_files`] of its text.
    files: OnceCell<BTreeSet<String>>,
    /// The file-like identifiers of its text ([`titles_keep_apart`]).
    symbols: OnceCell<BTreeSet<String>>,
    /// [`grounded_title_words`].
    grounded: OnceCell<BTreeSet<String>>,
    /// [`title_slice_tokens`] of its title.
    slices: OnceCell<BTreeSet<String>>,
    /// Its paths ([`ActiveWork::paths`]) below the project's folders, those
    /// under none left out.
    paths: OnceCell<Vec<Vec<String>>>,
}

impl<'a, 'c> WorkTerms<'a, 'c> {
    fn of(work: &'a ActiveWork, folders: &'c [String], ignored: &'c BTreeSet<String>) -> WorkTerms<'a, 'c> {
        WorkTerms {
            work,
            folders,
            ignored,
            words: OnceCell::new(),
            prose: OnceCell::new(),
            items: OnceCell::new(),
            files: OnceCell::new(),
            symbols: OnceCell::new(),
            grounded: OnceCell::new(),
            slices: OnceCell::new(),
            paths: OnceCell::new(),
        }
    }

    /// One read for its items alone, which no folder nor project's name bears on.
    fn bare(work: &'a ActiveWork) -> WorkTerms<'a, 'static> {
        WorkTerms::of(work, &[], &NO_WORDS)
    }

    /// Every thread of `work`, none read yet.
    fn all(work: &'a HashMap<ThreadId, ActiveWork>, folders: &'c [String], ignored: &'c BTreeSet<String>) -> HashMap<&'a ThreadId, WorkTerms<'a, 'c>> {
        work.iter().map(|(thread, work)| (thread, WorkTerms::of(work, folders, ignored))).collect()
    }

    fn words(&self) -> &BTreeSet<String> {
        self.words.get_or_init(|| request_words(&self.work.text, self.ignored))
    }

    fn prose(&self) -> &BTreeSet<String> {
        self.prose.get_or_init(|| {
            let kept: Vec<&str> = self.work.text.split_whitespace().filter(|token| file_token(token).is_none()).collect();
            request_words(&kept.join(" "), self.ignored)
        })
    }

    fn items(&self) -> &BTreeSet<String> {
        self.items.get_or_init(|| item_ids_in(&self.work.text))
    }

    fn files(&self) -> &BTreeSet<String> {
        self.files.get_or_init(|| named_files(&self.work.text))
    }

    fn symbols(&self) -> &BTreeSet<String> {
        self.symbols.get_or_init(|| terms_of(&self.work.text).identifiers.into_iter().filter(|id| !looks_like_id(id) && !self.ignored.contains(id) && is_file_like_identifier(id)).collect())
    }

    fn grounded(&self) -> &BTreeSet<String> {
        self.grounded.get_or_init(|| grounded_title_words(self.work, self.ignored))
    }

    fn slices(&self) -> &BTreeSet<String> {
        self.slices.get_or_init(|| title_slice_tokens(&self.work.title, self.ignored))
    }

    fn paths(&self) -> &[Vec<String>] {
        self.paths.get_or_init(|| self.work.paths().filter_map(|path| anchored(path, self.folders)).collect())
    }

    /// The one item id its words name, when they name exactly one.
    fn named_item(&self) -> Option<String> {
        self.items().iter().next().filter(|_| self.items().len() == 1).cloned()
    }

    /// [`subject_item`].
    fn subject_item(&self) -> Option<String> {
        match self.work.claimed.as_ref().filter(|held| !held.inherited) {
            Some(held) => Some(held.item.to_ascii_lowercase()),
            None => self.named_item(),
        }
    }

    /// [`work_item`].
    fn work_item(&self) -> Option<String> {
        match &self.work.claimed {
            Some(held) => Some(held.item.to_ascii_lowercase()),
            None => self.named_item().or_else(|| self.work.scoped_item.clone()),
        }
    }
}

/// Whether `a` leads `b`: an active claimed item strictly before a thread
/// that holds none; within one tier the earlier; then the smaller thread
/// id. A total order: of two threads exactly one leads.
pub fn outranks(a: &ActiveWork, b: &ActiveWork) -> bool {
    a.thread_id != b.thread_id && a.leader_key() < b.leader_key()
}

/// Whether one thread descends from the other (a helper, a handoff, a
/// worker a coordinator started): never duplicates of each other.
pub fn lineage_related(a: &ActiveWork, b: &ActiveWork) -> bool {
    a.ancestors.contains(&b.thread_id) || b.ancestors.contains(&a.thread_id)
}

/// Whether `a` and `b` are of one role and neither works on paths of its
/// own (HM-16): two reviewers, two auditors of one change. Each registered
/// with none or has none at all, and at least one of them said itself it
/// works on no paths ([`ActiveWork::registered_no_paths`]): the threads
/// HM-10 otherwise never matches as duplicates ([`duplicate_intent_match`]).
/// A thread made to do such work, not yet registered, is matched with one
/// already registered so. Never for threads of no role, a project's Hive
/// role reading as none ([`ActiveWork::role`]: its discussions and
/// coordinators are matched as before, by their words, and a resting one
/// holding the task still leads), nor for two that never said so.
pub fn same_pathless_role(a: &ActiveWork, b: &ActiveWork) -> bool {
    let pathless = |work: &ActiveWork| work.registered_no_paths || work.focus_paths.is_empty();
    a.role.is_some() && a.role == b.role && pathless(a) && pathless(b) && (a.registered_no_paths || b.registered_no_paths)
}

/// Whether `a` and `b` are helpers of one parent ([`ActiveWork::sibling_parent`]).
pub fn same_sibling_parent(a: &ActiveWork, b: &ActiveWork) -> bool {
    a.sibling_parent.is_some() && a.sibling_parent == b.sibling_parent
}

/// Whether `a` and `b` run on different harnesses, models or efforts: one
/// of them set on both and unequal, case aside. One unset says nothing.
pub fn distinct_execution_target(a: &ActiveWork, b: &ActiveWork) -> bool {
    let differ = |x: &Option<String>, y: &Option<String>| match (x.as_deref().map(str::trim), y.as_deref().map(str::trim)) {
        (Some(x), Some(y)) if !x.is_empty() && !y.is_empty() => !x.eq_ignore_ascii_case(y),
        _ => false,
    };
    differ(&a.harness, &b.harness) || differ(&a.model, &b.model) || differ(&a.effort, &b.effort)
}

/// Whether `c` joins the words of a compound title chunk (`case-101`,
/// `file_a.rs`, `src/jobs`).
fn is_chunk_joiner(c: char) -> bool {
    matches!(c, '_' | '-' | '.' | '/')
}

/// The tokens that tell one slice of a parent's work from another in a
/// sibling's title ([`distinct_sibling_titles`]), lower-cased:
///
/// - each compound chunk (letters and digits joined by `_`, `-`, `.` or
///   `/`, or letters with digits: `case-101`, `rep185`, `v1`, `file_a.rs`)
///   whole, unless in `ignored`;
/// - each of its parts: a number always (`1`, `101`); a single capital
///   letter (`Track A`, `B: auth`), save an opening `A` or `I` followed by a
///   space (`A fix for checkout`); a longer word stemmed, never a stopword
///   nor a word of `ignored`.
pub fn title_slice_tokens(title: &str, ignored: &BTreeSet<String>) -> BTreeSet<String> {
    let title = title.trim();
    let mut out = BTreeSet::new();
    let mut chunks: Vec<(usize, &str)> = Vec::new();
    let mut start: Option<usize> = None;
    for (at, c) in title.char_indices().chain(std::iter::once((title.len(), ' '))) {
        let part = c.is_alphanumeric() || is_chunk_joiner(c);
        match (part, start) {
            (true, None) => start = Some(at),
            (false, Some(from)) => {
                let raw = &title[from..at];
                let trimmed = raw.trim_start_matches(is_chunk_joiner);
                let offset = from + (raw.len() - trimmed.len());
                let trimmed = trimmed.trim_end_matches(is_chunk_joiner);
                if !trimmed.is_empty() {
                    chunks.push((offset, trimmed));
                }
                start = None;
            }
            _ => {}
        }
    }
    for (offset, chunk) in chunks {
        let joined = chunk.contains(is_chunk_joiner);
        let mixed = chunk.chars().any(char::is_alphabetic) && chunk.chars().any(|c| c.is_ascii_digit());
        if joined || mixed {
            let whole = chunk.to_lowercase();
            if !ignored.contains(&whole) {
                out.insert(whole);
            }
        }
        let mut from = 0;
        for part in chunk.split(|c: char| !c.is_alphanumeric()) {
            let at = offset + from;
            from += part.len() + 1;
            if part.is_empty() {
                continue;
            }
            if part.chars().all(|c| c.is_ascii_digit()) {
                out.insert(part.to_owned());
                continue;
            }
            let mut chars = part.chars();
            if let (Some(letter), None) = (chars.next(), chars.next()) {
                let opening_article = at == 0 && matches!(letter, 'A' | 'I') && title[letter.len_utf8()..].starts_with(char::is_whitespace);
                if letter.is_ascii_uppercase() && !opening_article {
                    out.insert(letter.to_ascii_lowercase().to_string());
                }
                continue;
            }
            let word = part.to_lowercase();
            if is_stopword(&word) || ignored.contains(&word) {
                continue;
            }
            let stemmed = stem(&word);
            if is_stopword(&stemmed) || ignored.contains(&stemmed) {
                continue;
            }
            out.insert(stemmed);
        }
    }
    out
}

/// Whether two siblings' given titles name different slices of their
/// parent's work: each names a token ([`title_slice_tokens`]) the other
/// does not. `Blind Audit: case-101 (sol)` and `Blind Audit: case-102
/// (sol)` do; `Totals tests` and `Totals tests too`, one inside the other,
/// never. Titles taken from a first message, or given by the hub's Naming
/// model, never do ([`ActiveWork::explicit_title`]).
pub fn distinct_sibling_titles(a: &ActiveWork, b: &ActiveWork, ignored: &BTreeSet<String>) -> bool {
    slices_apart(&WorkTerms::of(a, &[], ignored), &WorkTerms::of(b, &[], ignored))
}

/// [`distinct_sibling_titles`], of titles read once.
fn slices_apart(a: &WorkTerms<'_, '_>, b: &WorkTerms<'_, '_>) -> bool {
    a.work.explicit_title && b.work.explicit_title && !a.slices().is_subset(b.slices()) && !b.slices().is_subset(a.slices())
}

/// Whether two helpers of one parent were started side by side on purpose:
/// on different harnesses, models or efforts, or titled for different
/// slices of the work. Never the same work by their words, however alike
/// the template their briefs share.
pub fn distinct_sibling_helpers(a: &ActiveWork, b: &ActiveWork, ignored: &BTreeSet<String>) -> bool {
    helpers_apart(&WorkTerms::of(a, &[], ignored), &WorkTerms::of(b, &[], ignored))
}

/// [`distinct_sibling_helpers`], of titles read once.
fn helpers_apart(a: &WorkTerms<'_, '_>, b: &WorkTerms<'_, '_>) -> bool {
    same_sibling_parent(a.work, b.work) && (distinct_execution_target(a.work, b.work) || slices_apart(a, b))
}

/// The one task a thread works on (HM-16): the item it holds itself, else
/// the one canonical item id (`itm_` and 26 letters and digits) its words
/// name, lower-cased, when they name exactly one. Never one it works under
/// (an ancestor's), nor any when its words name two or more (a batch).
pub fn subject_item(work: &ActiveWork) -> Option<String> {
    WorkTerms::bare(work).subject_item()
}

/// The item a thread works on, to tell two threads on different items
/// apart ([`duplicate_intent_match`]), lower-cased: the item it holds or
/// works under (an ancestor's claim), else the one canonical item id its
/// words name when they name exactly one, else the item the hub started it
/// or its nearest ancestor on ([`ActiveWork::scoped_item`]). Only ever
/// keeps two threads apart: naming an item, or being started on one, is
/// never holding it (only a claim makes [`DuplicateReason::SameItem`]).
/// Unlike [`subject_item`] (HM-16), an inherited claim counts.
pub fn work_item(work: &ActiveWork) -> Option<String> {
    WorkTerms::bare(work).work_item()
}

/// The distinct canonical item ids `text` names, lower-cased: `itm_` (any
/// case) and exactly 26 letters and digits, each a whole word.
fn item_ids_in(text: &str) -> BTreeSet<String> {
    const LEN: usize = 26;
    let lower = text.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let mut out = BTreeSet::new();
    for (at, _) in lower.match_indices("itm_") {
        if at > 0 && (bytes[at - 1].is_ascii_alphanumeric() || bytes[at - 1] == b'_') {
            continue;
        }
        let start = at + 4;
        let run = bytes[start..].iter().take_while(|b| b.is_ascii_alphanumeric()).count();
        if run == LEN && bytes.get(start + LEN).is_none_or(|b| *b != b'_') {
            out.insert(lower[at..start + LEN].to_owned());
        }
    }
    out
}

/// Whether `earlier` is a thread of `later`'s role, with no paths either,
/// running on the very task `later` takes, since before `since` (HM-16): it
/// was at that work first, so `later` is the duplicate, whichever holds
/// the item's claim.
pub fn earlier_pathless_peer(earlier: &ActiveWork, later: &ActiveWork, since: Millis) -> bool {
    was_there_first(&WorkTerms::bare(earlier), &WorkTerms::bare(later), since)
}

/// [`earlier_pathless_peer`], of items read once.
fn was_there_first(earlier: &WorkTerms<'_, '_>, later: &WorkTerms<'_, '_>, since: Millis) -> bool {
    earlier.work.thread_id != later.work.thread_id
        && same_pathless_role(earlier.work, later.work)
        && earlier.work.activity == WorkActivity::Running
        && earlier.work.started_at < since
        && earlier.subject_item().is_some_and(|item| later.subject_item().as_deref() == Some(item.as_str()))
}

/// Why two threads do the same work.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DuplicateReason {
    /// The same item, held by both. Its title is shown only to a thread
    /// holding that item itself, so only to one that sees it.
    SameItem { title: String },
    /// The same file, or a folder at least [`HIGH_PATH_DEPTH`] deep holding
    /// the other's path.
    SamePaths { path: String },
    /// The same request, by most of its words.
    SameRequest { terms: Vec<String> },
}

impl DuplicateReason {
    /// In plain words, for a notice: never an id.
    pub fn words(&self) -> String {
        match self {
            DuplicateReason::SameItem { title } => match safe_text(title) {
                title if title.is_empty() || looks_like_id(&title) => "it holds the same task".to_owned(),
                title => format!("it holds the same task: {title}"),
            },
            DuplicateReason::SamePaths { path } => format!("it works on the same files: {}", safe_text(path)),
            DuplicateReason::SameRequest { terms } => {
                let shown: Vec<&str> = terms.iter().filter(|term| !looks_like_id(term)).take(5).map(String::as_str).collect();
                if shown.is_empty() {
                    "it was asked the same thing".to_owned()
                } else {
                    format!("same request: {}", shown.join(", "))
                }
            }
        }
    }

    /// Its kind, in a word.
    pub fn kind(&self) -> &'static str {
        match self {
            DuplicateReason::SameItem { .. } => "same_item",
            DuplicateReason::SamePaths { .. } => "same_paths",
            DuplicateReason::SameRequest { .. } => "same_request",
        }
    }
}

/// The words of a request that say what it is, for duplicate work: content
/// words and identifiers (never an id, a stopword or a word of `ignored`,
/// the project's own name), each once.
pub fn request_words(text: &str, ignored: &BTreeSet<String>) -> BTreeSet<String> {
    let terms = terms_with(text, false);
    terms.words.into_iter().chain(terms.identifiers.into_iter().filter(|word| !looks_like_id(word))).filter(|word| !ignored.contains(word)).collect()
}

/// The words of a project's own name, said by every thread of it.
pub fn project_words(name: &str) -> BTreeSet<String> {
    // Its words apart, and as written (`pill-router`, `kova-poc`): a thread
    // naming the project joined says its name too (Review 1 P2-2).
    let apart = terms_with(&name.replace(['/', '-', '_'], " "), false);
    let joined = terms_with(name, false);
    apart.words.into_iter().chain(apart.identifiers).chain(joined.words).chain(joined.identifiers).collect()
}

/// Whether two paths name the same work on disk, below the project's
/// folders: the same file, or one a folder at least [`HIGH_PATH_DEPTH`]
/// deep that holds the other (where [`path_overlap`] takes a folder of any
/// depth); the deeper path, as shown. Two files side by side in one folder
/// never do: two workers on `src/jobs.rs` and `src/board.rs` are not doing
/// the same work.
pub fn exact_or_contained_path(a: &str, b: &str, project_folders: &[String]) -> Option<String> {
    same_or_holding(&anchored(a, project_folders)?, &anchored(b, project_folders)?)
}

/// [`exact_or_contained_path`] of two paths named below the project's
/// folders.
fn same_or_holding(a: &[String], b: &[String]) -> Option<String> {
    if a.is_empty() || b.is_empty() {
        return None;
    }
    let (shorter, longer) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    let same = a == b;
    let holds = longer[..shorter.len()] == shorter[..] && shorter.len() as u32 >= HIGH_PATH_DEPTH;
    (same || holds).then(|| longer.join("/"))
}

/// The deepest path two threads both work on ([`exact_or_contained_path`]).
/// Paths in `skip` (the item two threads both work under, which each was
/// started on) are neither's own and never shared.
fn shared_path(a: &WorkTerms<'_, '_>, b: &WorkTerms<'_, '_>, skip: &[String]) -> Option<String> {
    let skip: Vec<Vec<String>> = skip.iter().filter_map(|item| anchored(item, a.folders)).collect();
    let own = |path: &&Vec<String>| !skip.contains(path);
    let mut best: Option<String> = None;
    for mine in a.paths().iter().filter(own) {
        for theirs in b.paths().iter().filter(own) {
            let Some(path) = same_or_holding(mine, theirs) else { continue };
            if best.as_ref().is_none_or(|at| path.matches('/').count() > at.matches('/').count()) {
                best = Some(path);
            }
        }
    }
    best
}

/// Whether `candidate` does the work `leader` does (Wave HM-10), and why,
/// deterministically and apart from the project's word weights (twenty
/// threads asked the same thing never make its words common):
///
/// - never for the same thread, nor one descending from the other;
/// - the same item, held by both;
/// - never a thread that only reads, on either side ([`ActiveWork::read_only`]);
/// - two threads of one role with no paths ([`same_pathless_role`], HM-16)
///   on the one same task ([`subject_item`]): the same item; on two tasks,
///   never the same work, whatever their words;
/// - never a follower registered with no paths, and such a leader leads
///   only followers with none ([`ActiveWork::registered_no_paths`]);
/// - never two threads on different items ([`different_items`]: held or
///   worked under, the item their words name, or the item the hub started
///   them or an ancestor on; a batch's items leaving the other's out), by
///   their files or their words: a file both touch is an overlap
///   (`focus_path_overlap`), not the same work;
/// - the same file, or a folder holding the other's
///   ([`exact_or_contained_path`]), under one item; elsewhere only for
///   requests that say the same thing besides the file's own words
///   ([`same_path_request`], whatever their titles): two unrelated tasks
///   sharing (and naming) a file are not the same work;
/// - or at least [`DUPLICATE_MIN_SHARED`] meaningful words shared
///   ([`request_words`]): at least [`DUPLICATE_OVERLAP_MIN`] of the smaller
///   request's and [`DUPLICATE_LARGER_MIN`] of the larger's, or
///   [`DUPLICATE_JACCARD_MIN`] of both together; and at least
///   [`DUPLICATE_MIN_SHARED`] things said in common ([`shared_own_words`]):
///   their words outside the files they name (and, in a request naming the
///   file both work on, outside that file's own words: its folders' too
///   unless their words outside its path read alike), plus each file or code
///   symbol both name counted once, or one more where the files' words add
///   any and neither names a file of the other's; or the very same words,
///   at least one outside the files they name, and the same files named
///   (`Fix typo in README.md` twice, never `api/v1/README.md` and
///   `api/v2/README.md`); never two threads
///   whose titles each name at least [`GROUNDED_TITLE_MIN`] words their own
///   requests say, none of them shared, and whose requests name no file
///   or identifier in common: two parts of one system that talk of the
///   same interface are not the same work (HM-14, [`titles_keep_apart`]).
pub fn duplicate_intent_match(leader: &ActiveWork, candidate: &ActiveWork, project_folders: &[String], ignored: &BTreeSet<String>) -> Option<DuplicateReason> {
    same_work(&WorkTerms::of(leader, project_folders, ignored), &WorkTerms::of(candidate, project_folders, ignored))
}

/// [`duplicate_intent_match`], of requests read once.
fn same_work(lead: &WorkTerms<'_, '_>, other: &WorkTerms<'_, '_>) -> Option<DuplicateReason> {
    let (leader, candidate, ignored) = (lead.work, other.work, lead.ignored);
    if leader.thread_id == candidate.thread_id || lineage_related(leader, candidate) {
        return None;
    }
    // The same item: held by both is the same work; two threads working
    // under one ancestor's item (siblings, cousins) are matched by their
    // own work below, as threads holding none are.
    let same_item = matches!((&leader.claimed, &candidate.claimed), (Some(held), Some(theirs)) if held.item.eq_ignore_ascii_case(&theirs.item));
    if let (true, Some(held), Some(theirs)) = (same_item, &leader.claimed, &candidate.claimed) {
        if !held.inherited && !theirs.inherited {
            return Some(DuplicateReason::SameItem { title: held.title.clone() });
        }
    }
    if leader.read_only || candidate.read_only {
        return None;
    }
    // Two of one role with no paths (two reviewers of one change, HM-16):
    // on the one same task, the same work, its title never shown (only an
    // item both hold says it, above).
    if same_pathless_role(leader, candidate) {
        // Two helpers of one parent on different models (a dual-model
        // review of one item): asked so on purpose. One model twice still
        // collapses (#31740).
        if same_sibling_parent(leader, candidate) && distinct_execution_target(leader, candidate) {
            return None;
        }
        match (lead.subject_item(), other.subject_item()) {
            (Some(theirs), Some(mine)) if theirs == mine => return Some(DuplicateReason::SameItem { title: String::new() }),
            // Two tasks: never paired by the words of briefs written from
            // one template (Review 1 P1-1).
            (Some(_), Some(_)) => return None,
            _ => {}
        }
    }
    if candidate.registered_no_paths {
        return None;
    }
    if leader.registered_no_paths && !candidate.focus_paths.is_empty() {
        return None;
    }
    // Two different items (held, worked under, named, or started on): never
    // the same work, by their files or their words. A file both touch is an
    // overlap (`focus_path_overlap`), not a duplicate.
    if items_differ(lead, other) {
        return None;
    }
    // Under one inherited item, its own paths (the task paths each was
    // started on) are the holder's work, not theirs.
    let skip: &[String] = match (&leader.claimed, same_item) {
        (Some(held), true) => &held.paths,
        _ => &[],
    };
    let path = shared_path(lead, other, skip);
    if let (true, Some(path)) = (same_item, &path) {
        return Some(DuplicateReason::SamePaths { path: path.clone() });
    }
    // Helpers of one parent started side by side on purpose (other models,
    // or titled for other slices): never the same work by the words of the
    // template their briefs share.
    if helpers_apart(lead, other) {
        return None;
    }
    let (a, b) = (lead.words(), other.words());
    // Elsewhere a shared file is the same work only for requests that say
    // the same thing besides its name ([`same_path_request`]): two unrelated
    // tasks touching (and naming) one file merely overlap.
    if let Some(path) = &path {
        if same_path_request(lead, other, path, ignored) {
            return Some(DuplicateReason::SamePaths { path: path.clone() });
        }
    }
    let shared: Vec<String> = a.intersection(b).cloned().collect();
    let count = shared.len() as f64;
    let smaller = a.len().min(b.len()).max(1) as f64;
    let larger = a.len().max(b.len()).max(1) as f64;
    let union = a.union(b).count().max(1) as f64;
    let alike = shared.len() >= DUPLICATE_MIN_SHARED && ((count / smaller >= DUPLICATE_OVERLAP_MIN && count / larger >= DUPLICATE_LARGER_MIN) || count / union >= DUPLICATE_JACCARD_MIN);
    if !alike {
        return None;
    }
    // A file's name says one thing however many words it splits into: two
    // short asks naming one file (`Dark mode in App.tsx`, `Sidebar
    // shortcuts in App.tsx`) share its words alone (Review 2 m1). Read only
    // once their words already read alike (Review 1 m-2).
    let said = shared_own_words(lead, other, path.as_deref(), ignored, shared.len());
    // The very same words, one of them outside the files (read before a
    // registered file's words are left out, Review 2 R-1a), naming the
    // same files: `api/v1/README.md` is not `api/v2/README.md`, though
    // their words (never a version) are one (R-1b).
    let identical = a == b && said.raw >= 1 && said.same_files;
    if (said.counted < DUPLICATE_MIN_SHARED && !identical) || titles_keep_apart(lead, other) {
        return None;
    }
    Some(DuplicateReason::SameRequest { terms: shared })
}

/// Whether two threads work on different items, to keep them apart
/// ([`duplicate_intent_match`]): the items they work on differ
/// ([`work_item`]); or one works on an item the other's words, naming
/// several (a batch), leave out; or neither works on one item and their
/// words name items, none in common. Only ever keeps two apart: a batch
/// naming the other's item, or a thread naming none, is not kept apart.
///
/// The item a thread holds, works under or was started on comes before the
/// batch its words name (Review 2 m3): a thread the hub started on `A`
/// whose brief names `A` and `B` works on `A`, and stays apart from a
/// thread on `B`; only a batch on no one item (neither held nor started
/// on) is matched by the items it names.
pub fn different_items(a: &ActiveWork, b: &ActiveWork) -> bool {
    items_differ(&WorkTerms::bare(a), &WorkTerms::bare(b))
}

/// [`different_items`], of items read once.
fn items_differ(a: &WorkTerms<'_, '_>, b: &WorkTerms<'_, '_>) -> bool {
    let leaves_out = |named: &BTreeSet<String>, item: &String| !named.is_empty() && !named.contains(item);
    match (a.work_item(), b.work_item()) {
        (Some(x), Some(y)) => x != y,
        (Some(item), None) => leaves_out(b.items(), &item),
        (None, Some(item)) => leaves_out(a.items(), &item),
        (None, None) => !a.items().is_empty() && !b.items().is_empty() && a.items().is_disjoint(b.items()),
    }
}

/// Whether two requests sharing the file `path` say the same thing besides
/// its name: at least [`DUPLICATE_MIN_SHARED`] of their own words shared
/// (never a word of `path` itself, as [`request_words`] reads it), at least
/// [`DUPLICATE_SAME_PATH_OVERLAP_MIN`] of the smaller request's when both
/// requests name the file ([`names_file`]), else
/// [`DUPLICATE_OVERLAP_MIN`], and [`DUPLICATE_LARGER_MIN`] of the larger's.
/// Looser than reading alike where both name the file they work on
/// (HiveBench S06's paraphrases); as strict where it is only registered
/// (templated briefs on item-less threads sharing a file, Review 2 m2);
/// blind to the file's own words: `Add dark mode toggle in App.tsx` and
/// `Fix sidebar keyboard shortcuts in App.tsx` share nothing else. Two
/// requests that fail this fall back to reading alike
/// ([`DuplicateReason::SameRequest`]), where the file's words count once
/// ([`shared_own_words`]).
fn same_path_request(lead: &WorkTerms<'_, '_>, other: &WorkTerms<'_, '_>, path: &str, ignored: &BTreeSet<String>) -> bool {
    let path_words = request_words(path, ignored);
    let own = |words: &BTreeSet<String>| -> BTreeSet<String> { words.difference(&path_words).cloned().collect() };
    let (a, b) = (own(lead.words()), own(other.words()));
    let shared = a.intersection(&b).count();
    if shared < DUPLICATE_MIN_SHARED {
        return false;
    }
    let bar = if names_file(lead.files(), path) && names_file(other.files(), path) { DUPLICATE_SAME_PATH_OVERLAP_MIN } else { DUPLICATE_OVERLAP_MIN };
    let count = shared as f64;
    let smaller = a.len().min(b.len()).max(1) as f64;
    let larger = a.len().max(b.len()).max(1) as f64;
    count / smaller >= bar && count / larger >= DUPLICATE_LARGER_MIN
}

/// The file or code symbol a token of a request names, lower-cased,
/// punctuation at either end and a line anchor ([`without_line_anchor`]:
/// `:10`, `:L10`, `:10:5`, `:L10:5`, `:10-20`, `:L10-20`, `#L10`,
/// `#L10C5`, `#L10-20`, `#L10-L20`, `#L10-20C3`, `#L10C5-L20C3`) left out:
/// an [`is_file_like_identifier`] (`App.tsx`, `src/api.ts`, `rate_limit`),
/// never an id.
fn file_token(token: &str) -> Option<String> {
    let token = token.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
    let file = without_line_anchor(&token);
    (!file.is_empty() && !looks_like_id(file) && is_file_like_identifier(file)).then(|| file.to_owned())
}

/// `file` without a line anchor it ends with (lower-cased; `N`, `M` and
/// `C` digits), Review 1 m-1, Review 2 N1:
///
/// - after its first `:`, a line, `l` before it or not, and a column or a
///   last line: `:N`, `:lN`, `:N:M`, `:lN:M`, `:N-M`, `:lN-M`;
/// - after its last `#`, `l` and a line, a column (`cC`) or not, and a
///   last line, `l` before it or not, with a column or not: `#lN`,
///   `#lNcC`, `#lN-M`, `#lN-lM`, `#lN-McC`, `#lNcC-lMcC`.
fn without_line_anchor(file: &str) -> &str {
    let digits = |part: &str| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit());
    // `N`, or `N` and a column (`NcM`).
    let line = |part: &str| match part.split_once('c') {
        Some((line, column)) => digits(line) && digits(column),
        None => digits(part),
    };
    if let Some((name, anchor)) = file.rsplit_once('#') {
        let parts: Vec<&str> = anchor.split('-').collect();
        let first = parts.first().and_then(|part| part.strip_prefix('l')).is_some_and(line);
        if parts.len() <= 2 && first && parts[1..].iter().all(|part| line(part.strip_prefix('l').unwrap_or(part))) {
            return name;
        }
    }
    if let Some((name, anchor)) = file.split_once(':') {
        let parts: Vec<&str> = anchor.split([':', '-']).collect();
        if parts.len() <= 2 && parts.iter().enumerate().all(|(at, part)| digits(if at == 0 { part.strip_prefix('l').unwrap_or(part) } else { part })) {
            return name;
        }
    }
    file
}

/// The files and code symbols `text` names, as written between white
/// space ([`file_token`]).
fn named_files(text: &str) -> BTreeSet<String> {
    text.split_whitespace().filter_map(file_token).collect()
}

/// A file's last part: its name, whatever folders it is written with.
fn file_name(file: &str) -> &str {
    file.trim_end_matches('/').rsplit('/').next().unwrap_or_default()
}

/// Whether a text naming `files` ([`named_files`]) names the file `path`:
/// one of them is of the same name (its last part), whatever folders
/// either is written with.
fn names_file(files: &BTreeSet<String>, path: &str) -> bool {
    let path = path.to_lowercase();
    let wanted = file_name(without_line_anchor(&path));
    !wanted.is_empty() && files.iter().any(|file| file_name(file) == wanted)
}

/// Whether two files or code symbols two requests name are one: the same,
/// or one written bare (`wire.rs`) and the other with its folders
/// (`src/wire.rs`) of that name. Two paths with folders are one only when
/// the same: `src/a/mod.rs` is not `src/b/mod.rs`.
fn same_named_file(a: &str, b: &str) -> bool {
    a == b || (a.contains('/') != b.contains('/') && file_name(a) == file_name(b))
}

/// What two requests say in common ([`shared_own_words`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SharedSaid {
    /// The words both say outside the files they name ([`named_files`]),
    /// a registered file's words kept.
    raw: usize,
    /// The things both say, a file's words counted once.
    counted: usize,
    /// Whether every file or code symbol either names, the other names too
    /// ([`same_named_file`]).
    same_files: bool,
}

/// What two requests say in common, a file's words counted once
/// (Review 2 m1, Review 1 P2-1):
///
/// - `raw`, the words both say outside the files they name
///   ([`named_files`]);
/// - `counted`: the words both say outside the files they name and, in a
///   request naming the file `path` both work on ([`names_file`]; one that
///   names it not keeps its words: `Theme settings polish` on `Theme.tsx`),
///   outside that file's own name's words (`theme`, `tsx`); its folders'
///   words (`settings` of `…/settings/Theme.tsx`) are left out too unless
///   their words outside its whole path read alike: at least one shared,
///   [`DUPLICATE_OVERLAP_MIN`] of the fewer's (Review 2 R-2, Review 1
///   P2-1). `Theme settings polish in Theme.tsx` and `Theme settings
///   polish` share `polish` and `settings`; `Fix hub runner timeout in
///   mod.rs` and `Add hub runner metrics in mod.rs` on
///   `crates/hub/src/runner/mod.rs` share only its folders, and `Fix
///   settings contrast bug in Theme.tsx` and `Fix settings focus bug in
///   Theme.tsx` only `bug` beside them (one of two): the shared words
///   outside its path alone. Plus each file or code symbol both name counted
///   once ([`same_named_file`]), or one more where the files' words
///   (`shared` in all, [`request_words`]) add any but neither names a file
///   of the other's. Two asks naming `client/app/src/App.tsx` share its
///   folders and its name, one thing; `Bump serde_json in Cargo.toml`
///   twice says three;
/// - `same_files`: each names no file the other names not.
fn shared_own_words(lead: &WorkTerms<'_, '_>, other: &WorkTerms<'_, '_>, path: Option<&str>, ignored: &BTreeSet<String>, shared: usize) -> SharedSaid {
    let path = path.map(str::to_lowercase);
    let (path_words, name_words) = match &path {
        Some(path) => (request_words(path, ignored), request_words(file_name(without_line_anchor(path)), ignored)),
        None => Default::default(),
    };
    // Its words outside the files it names; outside the file's name's
    // words; outside its whole path's.
    let prose = |of: &WorkTerms<'_, '_>| -> [BTreeSet<String>; 3] {
        let words = of.prose().clone();
        match &path {
            Some(path) if names_file(of.files(), path) => {
                let outside = |discount: &BTreeSet<String>| words.difference(discount).cloned().collect::<BTreeSet<String>>();
                [outside(&name_words), outside(&path_words), words.clone()]
            }
            _ => [words.clone(), words.clone(), words],
        }
    };
    let ([named_a, path_a, raw_a], [named_b, path_b, raw_b]) = (prose(lead), prose(other));
    let raw = raw_a.intersection(&raw_b).count();
    // Its folders' words count only beside words outside its whole path
    // that already read alike (Review 1 P2-1): one generic word both say
    // (`bug`, `handling`) never brings `settings` or `runner` back.
    let beyond_path = path_a.intersection(&path_b).count();
    let alike_beyond = beyond_path >= 1 && beyond_path as f64 / path_a.len().min(path_b.len()).max(1) as f64 >= DUPLICATE_OVERLAP_MIN;
    let own = if alike_beyond { named_a.intersection(&named_b).count() } else { beyond_path };
    let (files_a, files_b) = (lead.files(), other.files());
    let matched = |mine: &BTreeSet<String>, theirs: &BTreeSet<String>| mine.iter().filter(|file| theirs.iter().any(|other| same_named_file(file, other))).count();
    let (a_in_b, b_in_a) = (matched(files_a, files_b), matched(files_b, files_a));
    let shared_files = a_in_b.min(b_in_a);
    SharedSaid { raw, counted: own + shared_files.max(usize::from(own < shared)), same_files: a_in_b == files_a.len() && b_in_a == files_b.len() }
}

/// Whether two threads whose requests read alike are still two parts of
/// one system (HM-14): each title names at least [`GROUNDED_TITLE_MIN`]
/// words its own request says ([`grounded_title_words`]), none shared,
/// and the requests name no file in common (two asks naming
/// `launch-fix.md` work on one thing, however differently put). Only a
/// file-like identifier counts ([`is_file_like_identifier`]): a hyphenated
/// word (`client-side`), a wave tag (`hm-21`) or a domain (`boat.dev`)
/// two parts of one system both say never pairs them (HM-15a).
fn titles_keep_apart(lead: &WorkTerms<'_, '_>, other: &WorkTerms<'_, '_>) -> bool {
    if !lead.symbols().is_disjoint(other.symbols()) {
        return false;
    }
    lead.grounded().len() >= GROUNDED_TITLE_MIN && other.grounded().len() >= GROUNDED_TITLE_MIN && lead.grounded().is_disjoint(other.grounded())
}

/// The extensions a name ends with that make it a file
/// ([`is_file_like_identifier`]): never a domain's (`.dev`, `.com`).
const FILE_EXTENSIONS: &[&str] = &[
    "rs", "ts", "tsx", "js", "jsx", "mjs", "cjs", "json", "toml", "md", "mdx", "yaml", "yml", "sql", "css", "scss", "html", "py", "go", "swift", "kt", "java", "c", "h", "cc", "cpp", "hpp", "sh", "bash", "zsh", "txt", "lock", "env", "xml", "svg", "png", "jpg", "wasm", "proto",
    "graphql", "nix", "rb", "php", "ex", "exs", "zig", "lua", "conf", "cfg", "ini", "csv", "log", "pdf", "svelte", "vue", "tf", "tfvars", "dart", "cs", "mod", "gif", "webp", "ipynb", "mts", "cts", "gradle", "scala", "clj", "cmake",
];

/// Products named like files (`node.js`, `docs.rs`): two parts of one
/// system both saying one name no file of theirs ([`is_file_like_identifier`]).
const PRODUCT_NAMES: &[&str] = &["node.js", "next.js", "vue.js", "nuxt.js", "react.js", "express.js", "three.js", "chart.js", "d3.js", "docs.rs", "bun.sh", "alpine.js", "solid.js"];

/// Whether an identifier names a file or a code symbol (HM-15a): a path
/// (`/`), a snake-case name (`rate_limit`, `stale_work.rs`), or a name with
/// a file's extension (`launch-fix.md`, `api.ts`). Never a hyphenated word
/// (`client-side`, `sign-in`), a wave tag (`hm-21`), a version (`v1.2`), a
/// domain (`boat.dev`) or a product named like a file (`node.js`).
pub fn is_file_like_identifier(id: &str) -> bool {
    if PRODUCT_NAMES.iter().any(|name| id.eq_ignore_ascii_case(name)) {
        return false;
    }
    if id.contains('/') || id.contains('_') {
        return true;
    }
    let Some((name, extension)) = id.rsplit_once('.') else { return false };
    !name.is_empty() && FILE_EXTENSIONS.contains(&extension.to_ascii_lowercase().as_str())
}

/// How many words of its own request a title names before two disjoint
/// titles keep two threads apart ([`duplicate_intent_match`]).
pub const GROUNDED_TITLE_MIN: usize = 2;

/// The words of a thread's title that its own request says too (HM-14):
/// its title's meaningful words ([`request_words`]) that are also in what
/// follows the title in its words (its description, its first message,
/// the title of the item it holds). A title naming its work's subject
/// (`Client SDK auth` of a request about the client SDK's auth) has
/// them; a label (`Drive 3`, `Plan lead`) has none, and never keeps two
/// threads apart. Nor does a title taken from its own request's opening
/// words (as a thread registered from its first message, or named by its
/// ask, is titled): it names what was asked, not a subject of its own.
pub fn grounded_title_words(work: &ActiveWork, ignored: &BTreeSet<String>) -> BTreeSet<String> {
    let body = work.text.trim_start().strip_prefix(work.title.trim()).unwrap_or(&work.text);
    if opens_with_title(body, &work.title) {
        return BTreeSet::new();
    }
    let said = request_words(body, ignored);
    request_words(&work.title, ignored).into_iter().filter(|word| said.contains(word)).collect()
}

/// Whether `body` opens with `title`, case and white space aside, a title
/// cut short (`…`, `...`) by its kept part: the title was taken from it.
/// A whole title ends where a word does (HM-15a): `Client SDKs …` does
/// not open with `Client SDK`; one cut short may end mid-word.
fn opens_with_title(body: &str, title: &str) -> bool {
    let flat = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    let whole = title.trim();
    let kept = whole.trim_end_matches('…').trim_end_matches("...");
    let cut = kept.len() < whole.len();
    let title = flat(kept.trim_end());
    let body = flat(body);
    !title.is_empty() && body.strip_prefix(&title).is_some_and(|rest| cut || rest.chars().next().is_none_or(|c| !c.is_alphanumeric()))
}

/// Whether `follower` was told already to stand down for `leader` (its
/// drive, [`leader_drive`]): from then on `follower` never leads `leader`,
/// so two threads are never each told to stand down for the other. Read from
/// the stand-downs alone, which no burst of other changes pushes out.
pub fn stood_down_for(guard: &StaleDispatchGuard, follower: &ThreadId, leader: &ThreadId) -> bool {
    guard.stood_down.holds(follower, leader)
}

/// Whether `thread` stood down for a leader of `target`'s very work: a
/// leader it was told of that is still at work in `work` and does the work
/// `target` does. Then `thread` neither leads nor steers `target`; work of
/// another kind it still leads.
pub fn stood_down_on(guard: &StaleDispatchGuard, thread: &ThreadId, target: &ActiveWork, work: &HashMap<ThreadId, ActiveWork>, project_folders: &[String], ignored: &BTreeSet<String>) -> bool {
    stood_down_in(guard, thread, &WorkTerms::of(target, project_folders, ignored), &WorkTerms::all(work, project_folders, ignored))
}

/// [`stood_down_on`], of requests read once.
fn stood_down_in(guard: &StaleDispatchGuard, thread: &ThreadId, target: &WorkTerms<'_, '_>, work: &HashMap<&ThreadId, WorkTerms<'_, '_>>) -> bool {
    guard.stood_down_leaders(thread).any(|leader| *leader != target.work.thread_id && work.get(leader).is_some_and(|leading| leading.work.is_active() && same_work(leading, target).is_some()))
}

/// Whether `other`, a thread ahead of `target` in the leader order, may lead
/// its work: at work, no hidden check-in, and not told already to stand down
/// for `target` or for another leader of this work.
fn may_lead(guard: &StaleDispatchGuard, other: &WorkTerms<'_, '_>, target: &WorkTerms<'_, '_>, work: &HashMap<&ThreadId, WorkTerms<'_, '_>>) -> bool {
    let row = other.work;
    row.is_active() && !row.hidden_check_in && outranks(row, target.work) && !stood_down_for(guard, &row.thread_id, &target.work.thread_id) && !stood_down_in(guard, &row.thread_id, target, work)
}

/// The thread that leads `target`'s work, if another does: of the project's
/// active threads (never a hidden check-in, nor one told already to stand
/// down for `target` or for another leader of this work, [`stood_down_on`]) that do the same work and lead it ([`outranks`]), the
/// first in the leader order.
pub fn leader_of<'a>(target: &ActiveWork, work: &'a HashMap<ThreadId, ActiveWork>, project_folders: &[String], ignored: &BTreeSet<String>, guard: &StaleDispatchGuard) -> Option<(&'a ActiveWork, DuplicateReason)> {
    let (target, work) = (WorkTerms::of(target, project_folders, ignored), WorkTerms::all(work, project_folders, ignored));
    let mut best: Option<(&'a ActiveWork, DuplicateReason)> = None;
    for other in work.values() {
        if best.as_ref().is_some_and(|(at, _)| at.leader_key() <= other.work.leader_key()) || !may_lead(guard, other, &target, &work) {
            continue;
        }
        if let Some(reason) = same_work(other, &target) {
            best = Some((other.work, reason));
        }
    }
    best
}

/// The threads a leader's drive bears on (Wave HM-10), first in order of
/// running before waiting, then by id: every other running or queued
/// thread of `view` that does the same work, that the leader leads, and
/// whose own leader it is ([`leader_of`]), so a thread is only ever told of
/// the one leading, and never the leader of a lower one. Never a hidden
/// check-in, a thread with memory off, an idle one, the leader's own
/// lineage, or a thread the leader was told already to stand down for
/// ([`stood_down_for`]). Nothing for a leader not at work itself. The walls
/// are read by the caller, for these alone.
///
/// Each request is read once ([`WorkTerms`]), and a target's other leaders
/// are looked for only among the threads ahead of this one: the first
/// thread of a project's leader order looks for none.
pub fn duplicate_targets(leader: &ThreadId, view: &ProjectView, ignored: &BTreeSet<String>, guard: &StaleDispatchGuard) -> Vec<(ThreadId, DuplicateReason, WorkActivity)> {
    let work = WorkTerms::all(&view.work, &view.folders, ignored);
    let Some(leading) = work.get(leader) else { return Vec::new() };
    if leading.work.hidden_check_in || !leading.work.is_active() {
        return Vec::new();
    }
    let ahead: Vec<&WorkTerms<'_, '_>> = work.values().filter(|other| outranks(other.work, leading.work)).collect();
    let mut found: Vec<(ThreadId, DuplicateReason, WorkActivity)> = Vec::new();
    for target in work.values() {
        let row = target.work;
        if row.thread_id == *leader || row.activity == WorkActivity::Idle || row.hidden_check_in || !row.memory_enabled || !outranks(leading.work, row) {
            continue;
        }
        // Told to stand down for it, or for another leader of its work.
        if stood_down_for(guard, leader, &row.thread_id) || stood_down_in(guard, leader, target, &work) {
            continue;
        }
        // A thread of its role already running on the task it takes, with
        // no paths either, was there first (HM-16): never told to stand down
        // for the later one, which its turn-start block tells instead.
        if was_there_first(target, leading, leading.work.started_at) {
            continue;
        }
        let Some(reason) = same_work(leading, target) else { continue };
        // Another leads it before this one ([`leader_of`]): that one tells
        // it, never both.
        if ahead.iter().any(|other| may_lead(guard, other, target, &work) && same_work(other, target).is_some()) {
            continue;
        }
        found.push((row.thread_id.clone(), reason, row.activity));
    }
    found.sort_by(|(a, _, a_at), (b, _, b_at)| a_at.cmp(b_at).then_with(|| a.as_str().cmp(b.as_str())));
    found
}

/// The changes of a batch, each leader's drive once: of several claims and
/// registrations of one leader in one project, the newest alone, where it
/// came, as the threads it leads are told of a leader once whatever it did
/// ([`StaleDispatchGuard::key`]). It steers as the least reacted of them
/// would have (`depth`), so work the member set off is not hushed by what a
/// reacted turn added. Every other change is as it was.
pub fn newest_work_claims(changes: Vec<ReadChange>) -> Vec<ReadChange> {
    let leader_of = |change: &ReadChange| (change.source.kind() == StaleSourceKind::WorkClaim).then(|| (change.project.clone(), change.source.source_id().to_owned()));
    // Each leader's newest claim: its place in the batch, its revision and
    // the least depth of them all.
    let mut newest: HashMap<(ProjectId, String), (usize, u64, u8)> = HashMap::new();
    for (at, change) in changes.iter().enumerate() {
        let Some(leader) = leader_of(change) else { continue };
        let (place, rev, depth) = newest.entry(leader).or_insert((at, change.source.rev(), change.depth));
        if change.source.rev() >= *rev {
            (*place, *rev) = (at, change.source.rev());
        }
        *depth = (*depth).min(change.depth);
    }
    changes
        .into_iter()
        .enumerate()
        .filter_map(|(at, mut change)| {
            if let Some((place, _, depth)) = leader_of(&change).and_then(|leader| newest.get(&leader)) {
                if *place != at {
                    return None;
                }
                change.depth = *depth;
            }
            Some(change)
        })
        .collect()
}

/// What a leader's drive asks of the threads it bears on: a running one is
/// steered (one steered within [`DUPLICATE_STEER_COOLDOWN_MS`], past
/// [`MAX_DUPLICATE_WORK_TARGETS`], or told by reacted work is told on its
/// next turn instead), one waiting in
/// the queue told on its next turn, and none is ever woken. A thread told
/// of this leader already is told no more.
pub fn plan_duplicates(ctx: &PlanContext<'_>, source: &StaleSourceEvent, targets: Vec<(ThreadId, DuplicateReason, WorkActivity)>, guard: &StaleDispatchGuard) -> Vec<ReactiveAction> {
    let mut actions = Vec::new();
    let mut steered = 0usize;
    for (thread, reason, activity) in targets {
        if guard.delivered(source, &thread) {
            continue;
        }
        let notice = format_duplicate_notice(ctx.source_label, &reason.words());
        let steer = activity == WorkActivity::Running && steered < MAX_DUPLICATE_WORK_TARGETS && ctx.policy.source_cascade_depth == 0 && !guard.duplicate_cooling(&thread, ctx.now);
        if steer {
            steered += 1;
            actions.push(ReactiveAction::SteerRunning { thread, notice, no_cascade: true, next_depth: 1 });
        } else {
            actions.push(ReactiveAction::QueueNextTurnAdvisory { thread, notice });
        }
    }
    actions
}

const DUPLICATE_HEAD: &str = "[System message — Duplicate work detected] ";
const DUPLICATE_TAIL: &str = ". Stand down without running tools to check and briefly point the user there unless you are handling a distinct slice.";
const ACTIVE_DUPLICATE_HEAD: &str = "[Active duplicate work] ";
const ACTIVE_DUPLICATE_TAIL: &str = ". Do not start a parallel drive or run tools to verify — briefly tell the user it is underway there unless this asks for a distinct slice.";
const DUPLICATE_LEADER_MOST: usize = 80;
const DUPLICATE_REASON_MOST: usize = 120;

fn duplicate_notice(head: &str, tail: &str, most: usize, leader: &str, reason: &str) -> String {
    let leader = clip(&safe_text(leader), DUPLICATE_LEADER_MOST);
    let leader = if leader.is_empty() { "another thread".to_owned() } else { leader };
    let lead = format!("{head}'{leader}' is already actively working on this");
    let room = most.saturating_sub(lead.len() + tail.len() + 3);
    let reason = clip(&safe_text(reason), room.min(DUPLICATE_REASON_MOST));
    let notice = if reason.is_empty() { format!("{lead}{tail}") } else { format!("{lead} ({reason}){tail}") };
    if notice.len() <= most {
        notice
    } else {
        clip(&notice, most)
    }
}

/// The steer a duplicate drive is told, at most [`DUPLICATE_NOTICE_MOST`]
/// bytes, never an id (`leader` is the leader's title, its id only when it
/// has none). It stands down at once, running no tool to check, while
/// still free to clean up what it started (HM-15a):
///
/// `[System message — Duplicate work detected] '<leader>' is already actively working on this (<reason>). Stand down without running tools to check and briefly point the user there unless you are handling a distinct slice.`
pub fn format_duplicate_notice(leader: &str, reason: &str) -> String {
    duplicate_notice(DUPLICATE_HEAD, DUPLICATE_TAIL, DUPLICATE_NOTICE_MOST, leader, reason)
}

/// The block a turn is told as it starts when its request is already
/// underway elsewhere, at most [`ACTIVE_DUPLICATE_NOTICE_MOST`] bytes. It
/// answers at once, running no tool to verify (HM-15a):
///
/// `[Active duplicate work] '<leader>' is already actively working on this (<reason>). Do not start a parallel drive or run tools to verify — briefly tell the user it is underway there unless this asks for a distinct slice.`
pub fn format_active_duplicate_notice(leader: &str, reason: &str) -> String {
    duplicate_notice(ACTIVE_DUPLICATE_HEAD, ACTIVE_DUPLICATE_TAIL, ACTIVE_DUPLICATE_NOTICE_MOST, leader, reason)
}

/// A leader's title as a notice names it: its id only when it has none.
pub fn leader_label(work: &ActiveWork) -> String {
    if work.title.trim().is_empty() {
        work.thread_id.to_string()
    } else {
        work.title.clone()
    }
}

/// The thread a thread descends from: the one that opened it, else its
/// parent.
fn parent_thread(row: &Thread) -> Option<ThreadId> {
    match &row.origin {
        ThreadOrigin::Thread { thread } => Some(thread.clone()),
        _ => row.parent.as_ref().map(|parent| parent.thread.clone()),
    }
}

/// The item the hub started a thread on (`ReactionScope::Item`),
/// lower-cased.
fn scope_item(row: &Thread) -> Option<String> {
    match row.origin.hub_scope() {
        Some(ReactionScope::Item { item }) => Some(item.as_str().to_ascii_lowercase()),
        _ => None,
    }
}

/// A thread's link in a lineage: the thread it descends from
/// ([`parent_thread`]) and the item the hub started it on ([`scope_item`]).
type Link = (Option<ThreadId>, Option<String>);

/// The links of threads already read, by id ([`lineage_of`]).
type Lineage = HashMap<ThreadId, Link>;

fn lineage_link(row: &Thread) -> Link {
    (parent_thread(row), scope_item(row))
}

/// The threads `row` descends from, parent first, at most
/// [`LINEAGE_DEPTH_MOST`], and the item the hub started it or its nearest
/// such ancestor on ([`ActiveWork::scoped_item`]): from `links` (threads
/// already read), else the record, each ancestor read once either way.
fn lineage_of(store: &SqliteStore, row: &Thread, links: &Lineage) -> (Vec<ThreadId>, Option<String>) {
    let mut out = Vec::new();
    let mut scoped = scope_item(row);
    let mut at = parent_thread(row);
    while let Some(id) = at {
        if out.len() >= LINEAGE_DEPTH_MOST || out.contains(&id) || id == row.id {
            break;
        }
        let (parent, item) = match links.get(&id) {
            Some(link) => link.clone(),
            None => store.find::<Thread>(id.as_str()).ok().flatten().map(|parent| lineage_link(&parent)).unwrap_or_default(),
        };
        if scoped.is_none() {
            scoped = item;
        }
        at = parent;
        out.push(id);
    }
    (out, scoped)
}

/// The threads `row` descends from, parent first, at most
/// [`LINEAGE_DEPTH_MOST`]: from `links` (threads already read), else the
/// record.
fn ancestors_of(store: &SqliteStore, row: &Thread, links: &Lineage) -> Vec<ThreadId> {
    lineage_of(store, row, links).0
}

/// The threads `thread` descends from, parent first, at most
/// [`LINEAGE_DEPTH_MOST`], as the record has them now.
pub fn thread_lineage(store: &SqliteStore, thread: &ThreadId) -> Vec<ThreadId> {
    match store.find::<Thread>(thread.as_str()) {
        Ok(Some(row)) => ancestors_of(store, &row, &HashMap::new()),
        _ => Vec::new(),
    }
}

/// The latest request a thread runs or waits with, as a person or a thread
/// wrote it (never the hub's own), cleaned and cut to
/// [`DUPLICATE_PROMPT_MOST`] bytes.
pub fn latest_request(row: &Thread) -> Option<String> {
    let message = row.queued.iter().find(|message| matches!(message.by, Actor::Member { .. } | Actor::Thread { .. }))?;
    request_of(message)
}

/// A message's words as a request, cleaned and cut to
/// [`DUPLICATE_PROMPT_MOST`] bytes: of messages a turn took together, their
/// senders' words alone, the newest first ([`pill_record::senders_words`]).
fn request_of(message: &pill_proto::QueuedMessage) -> Option<String> {
    request_of_words(&pill_record::senders_words(message))
}

/// [`request_of`], of its senders' words: each part's own signature read
/// off ([`unsigned_request_words`]).
fn request_of_words(said: &[&str]) -> Option<String> {
    let words = said.iter().map(|words| pill_proto::attach::plain_words(&unsigned_request_words(pill_proto::attach::message_words(words)))).collect::<Vec<_>>().join("\n\n");
    let words = clip(&safe_text(&words), DUPLICATE_PROMPT_MOST);
    (!words.is_empty()).then_some(words)
}

/// A message's words ([`pill_proto::attach::message_words`]) as a request
/// for duplicate work reads them: a dictated message's
/// [`pill_proto::attach::DICTATION_SIGNATURE`] read off, at the end of the
/// member's words or right before a brief or an ask's context, as
/// [`pill_proto::attach::unsigned_member_words`] reads it. The signature is
/// the same dozen words on every dictated request, so two unrelated short
/// ones would share enough of them to read as one task (HM-10). Unlike a
/// title, a brief's unseen context
/// ([`pill_proto::attach::CONTEXT_MARK`]) stays: the files and ids it
/// names are what pair two asks about one file (HM-15a).
fn unsigned_request_words(words: &str) -> std::borrow::Cow<'_, str> {
    use pill_proto::attach::{strip_dictation_signature, unsigned_before_appended, without_brief_context};
    let head = without_brief_context(words);
    let context = &words[head.len()..];
    let unsigned = unsigned_before_appended(strip_dictation_signature(head));
    if unsigned.len() == head.len() {
        return words.into();
    }
    if unsigned.is_empty() {
        return context.trim_start().into();
    }
    format!("{unsigned}{context}").into()
}

/// The items held now, by the thread holding each: the one claimed
/// earliest.
type Claims = HashMap<ThreadId, ClaimedWork>;

/// The items of `project` held now ([`Claims`]): read through the record's
/// index of claimed items, never every item the project owes.
fn claims_of(store: &SqliteStore, project: &ProjectId, now: Millis) -> Result<Claims, pill_record::StoreError> {
    claims_and_held_of(store, project, now).map(|(claims, _)| claims)
}

/// Every item each thread holds a live claim on itself, with its
/// `touches` paths, oldest claim first.
type Held = HashMap<ThreadId, Vec<(ItemId, Vec<String>)>>;

/// [`claims_of`], and from the same one read every live claim of each
/// thread ([`Held`]).
fn claims_and_held_of(store: &SqliteStore, project: &ProjectId, now: Millis) -> Result<(Claims, Held), pill_record::StoreError> {
    let mut out: Claims = HashMap::new();
    let mut all: HashMap<ThreadId, Vec<(Millis, ItemId, Vec<String>)>> = HashMap::new();
    for item in store.claimed_open_items()? {
        if item.project.as_ref() != Some(project) {
            continue;
        }
        let Some(claim) = item.claim.as_ref().filter(|claim| claim.lease_until > now) else { continue };
        all.entry(claim.thread.clone()).or_default().push((claim.claimed_at.unwrap_or(now), item.id.clone(), item.touches.clone()));
        let held = ClaimedWork { item: item.id.to_string(), title: item.title.clone(), paths: item.paths.clone(), claimed_at: claim.claimed_at.unwrap_or(now), inherited: false };
        match out.get_mut(&claim.thread) {
            Some(first) if held.claimed_at < first.claimed_at => *first = held,
            Some(_) => {}
            None => {
                out.insert(claim.thread.clone(), held);
            }
        }
    }
    let held: Held = all
        .into_iter()
        .map(|(thread, mut items)| {
            items.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.as_str().cmp(b.1.as_str())));
            (thread, items.into_iter().map(|(_, item, paths)| (item, paths)).collect())
        })
        .collect();
    Ok((out, held))
}

/// The threads of `project` whose claim on an item has ended (HM-15a):
/// those in an item's `past_claims`, open or closed, one whose lease on an
/// open item lapsed by `now`, and one a closed or dropped item still names
/// (a row from before ended claims were kept). Closed and dropped items are
/// read only past `after` (the oldest thread it is asked for was made
/// then). One read of the claims alone (`SqliteStore::ended_claim_threads_of`,
/// HM-15b), never whole items; a read that fails costs this alone, never
/// the view (fail soft: those threads stay wakeable).
fn ended_claims_of(store: &SqliteStore, project: &ProjectId, now: Millis, after: Revision) -> HashSet<ThreadId> {
    store.ended_claim_threads_of(project, now, after).unwrap_or_else(|why| {
        eprintln!("pill-hub: the items of project {project} were not read for ended claims: {why}");
        HashSet::new()
    })
}

/// Whether a thread or the member wrote one of a thread's registration
/// revisions: never only the record's own registration from its first
/// message (`registry::auto_register`).
fn has_explicit_registration(store: &SqliteStore, thread: &ThreadId) -> bool {
    store.registration_summary(thread).is_ok_and(|summary| summary.has_non_hub_revision)
}

/// One thread's [`ActiveWork`], from its row and its registration.
/// Whether each role read is a project's Hive role, once per view.
type HiveRoles = HashMap<RoleId, bool>;

/// The role a thread's [`ActiveWork::role`] carries (HM-16): its own,
/// unless it is a project's Hive role (every discussion and coordinator of
/// a project is in it) or cannot be read (no pathless peers then: matched
/// as before HM-16). Each role is read once per view (`seen`).
fn work_role(store: &SqliteStore, role: Option<&RoleId>, seen: &mut HiveRoles) -> Option<RoleId> {
    let role = role?;
    let hive = match seen.get(role) {
        Some(hive) => *hive,
        None => {
            let hive = match store.find::<pill_proto::Role>(role.as_str()) {
                Ok(Some(row)) => row.project_role == Some(pill_proto::ProjectRole::Hive),
                _ => true,
            };
            seen.insert(role.clone(), hive);
            hive
        }
    };
    (!hive).then(|| role.clone())
}

/// What a thread is called and registered as doing, as the threads its work
/// is weighed beside are told it: a contact's conversation by their name
/// made safe, never their address ([`SqliteStore::contact_words`]), any
/// other as it is kept. `registered`: its registration's title and
/// description, where it has one.
fn told_words(store: &SqliteStore, thread: &Thread, registered: Option<(&str, &str)>) -> (String, String) {
    let (title, desc) = registered.unwrap_or_default();
    let title = if title.trim().is_empty() { thread.title.as_str() } else { title };
    // A project's own work is no contact's: nothing is read for it.
    if thread.project.is_some() && thread.assistant.is_none() && !matches!(thread.origin, ThreadOrigin::Channel { .. }) {
        return (title.to_owned(), desc.to_owned());
    }
    let words = match store.contact_words(&Actor::Hub, [thread]) {
        Ok(mut words) => words.remove(&thread.id),
        Err(_) => Some(pill_proto::ContactWords::unknown()),
    };
    let Some(words) = words else { return (title.to_owned(), desc.to_owned()) };
    let title = if title.trim().is_empty() { title.to_owned() } else { words.title(title) };
    (title, words.text(desc, usize::MAX))
}

#[allow(clippy::too_many_arguments)]
fn active_work_of(
    store: &SqliteStore,
    remembered: &RememberedRequests,
    thread: &Thread,
    registration: Option<&pill_proto::ThreadRegistration>,
    claims: &Claims,
    parents: &Lineage,
    memory_enabled: bool,
    roles: &mut HiveRoles,
) -> ActiveWork {
    let (title, short_desc) = told_words(store, thread, registration.map(|reg| (reg.current_title.as_str(), reg.current_desc.as_str())));
    let (mut focus_paths, registered_at) = registration.map_or((Vec::new(), None), |reg| (reg.focus_paths.clone(), Some(reg.registered_at)));
    focus_paths.extend(thread.paths.iter().cloned());
    let (ancestors, scoped_item) = lineage_of(store, thread, parents);
    // A helper holding no item of its own works under the item its nearest
    // ancestor holds (parent first): its claim keeps it apart from other
    // items' work and leads as a claim does. Only its own item's title is
    // in its words, so a helper keeps its own words.
    let direct_claim = claims.get(&thread.id).cloned();
    let claimed = direct_claim.clone().or_else(|| ancestors.iter().find_map(|ancestor| claims.get(ancestor)).map(|held| ClaimedWork { inherited: true, ..held.clone() }));
    let mut text = format!("{title}\n{short_desc}");
    if let Some(held) = &direct_claim {
        text.push('\n');
        text.push_str(&held.title);
    }
    // Its whole request (at most `DUPLICATE_PROMPT_MOST` bytes): the
    // description its first message registered is cut at 180 characters,
    // and the file it names may come after (HM-15a, HiveBench S06). While
    // it runs, both the request its turn started with
    // ([`RememberedRequests`]) and the one waiting in its queue for its
    // next turn (HM-15b), each once and never one its words hold already.
    // A thread not running is read by what waits in its queue alone: the
    // request of a turn that ended is no longer its work, unless nothing
    // waits (a claim-holder at rest, as before).
    let queued = latest_request(thread);
    let remembered = (thread.state == ThreadState::Running || queued.is_none()).then(|| remembered.get(&thread.id)).flatten();
    for request in [remembered, queued].into_iter().flatten() {
        if short_desc.contains(request.as_str()) || text.contains(request.as_str()) {
            continue;
        }
        text.push('\n');
        text.push_str(&request);
    }
    let activity = match thread.state {
        ThreadState::Running => WorkActivity::Running,
        ThreadState::Queued => WorkActivity::Queued,
        _ => WorkActivity::Idle,
    };
    let started_at = registered_at.or(thread.running_since).or_else(|| thread.queued.first().map(|message| message.at)).unwrap_or(Millis::MAX);
    let read_only = crate::runner::reads_only_of(store, thread).unwrap_or(false);
    // Whether its registration is its own ([`has_explicit_registration`]),
    // read at most once, and only where the answer turns on it.
    let explicit = OnceCell::new();
    let explicitly_registered = || *explicit.get_or_init(|| has_explicit_registration(store, &thread.id));
    // It said itself it works on no paths: its own registration has none.
    // The task paths it inherited from whoever started it say nothing of this.
    let no_paths = registration.is_some_and(|reg| reg.focus_paths.is_empty()) && explicitly_registered();
    // A title taken from its words, or given by the hub's Naming model, is
    // no one's choice: it never tells two siblings apart.
    let title_chosen = match thread.named_by {
        pill_proto::NamedBy::Member => true,
        pill_proto::NamedBy::Hive => !thread.title_by_hub,
        pill_proto::NamedBy::Auto => false,
    };
    // Named by the hub since, a title someone registered is still its own:
    // never one an untitled registration only carried on. Read only for
    // such a thread, and not where its registration is known the hub's alone.
    let reg_title_chosen = || explicit.get() != Some(&false) && store.has_non_hub_registration_title(&thread.id).unwrap_or(false);
    let explicit_title = !title.trim().is_empty()
        && (title_chosen
            || (thread.named_by == pill_proto::NamedBy::Hive
                && thread.title_by_hub
                && registration.is_some_and(|reg| !reg.current_title.trim().is_empty())
                && reg_title_chosen()));
    ActiveWork {
        thread_id: thread.id.clone(),
        title,
        text,
        focus_paths,
        claimed,
        scoped_item,
        started_at,
        activity,
        ancestors,
        hidden_check_in: thread.origin.is_hidden_hub(),
        memory_enabled,
        read_only,
        registered_no_paths: no_paths,
        role: work_role(store, thread.role.as_ref(), roles),
        sibling_parent: sibling_parent(thread),
        harness: execution_value(thread.harness.as_deref()),
        model: execution_value(thread.model.as_deref()),
        effort: execution_value(thread.effort.as_deref()),
        explicit_title,
    }
}

/// The thread a thread helps, its siblings' too ([`ActiveWork::sibling_parent`]):
/// its parent when it is a helper; never for a handoff or a fork; a thread
/// with no parent, the thread that started it.
pub fn sibling_parent(thread: &Thread) -> Option<ThreadId> {
    match &thread.parent {
        Some(parent) => (parent.parent_as == pill_proto::ParentAs::Helper).then(|| parent.thread.clone()),
        None => match &thread.origin {
            ThreadOrigin::Thread { thread } => Some(thread.clone()),
            _ => None,
        },
    }
}

/// A harness, model or effort as [`distinct_execution_target`] compares
/// it: trimmed and lower-cased, None when empty.
fn execution_value(value: Option<&str>) -> Option<String> {
    value.map(str::trim).filter(|value| !value.is_empty()).map(str::to_ascii_lowercase)
}

/// The most turn requests remembered ([`RememberedRequests::remember`]); past it, the
/// oldest go.
const REMEMBERED_REQUESTS_MOST: usize = 4_096;

/// The request each thread's latest turn started with, and when, as
/// [`active_duplicate`] read it at the turn's start (HM-15a): once the node
/// has a turn's message it leaves the thread's queue, and the record keeps
/// only the first 180 characters of a description, so a leader's file
/// named later is read from here. One per hub (HM-15b), as the runner's
/// [`ReactiveStaleWork::remembered`] keeps it and hands it to every read
/// of duplicate work: never shared by two hubs in one process. Bounded
/// ([`REMEMBERED_REQUESTS_MOST`]), a thread archived or removed forgotten
/// ([`ReactiveStaleWork::forget`]), and gone on a restart, when a leader is
/// read by its description alone, as before.
#[derive(Debug, Default)]
pub struct RememberedRequests {
    kept: Mutex<AgedMap<ThreadId, String>>,
}

impl RememberedRequests {
    pub fn new() -> Arc<RememberedRequests> {
        Arc::default()
    }

    /// Remembers `request` as the one `thread`'s turn started with at `at`.
    pub fn remember(&self, thread: &ThreadId, request: &str, at: Millis) {
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        kept.insert(thread.clone(), request.to_owned(), at);
        kept.trim(REMEMBERED_REQUESTS_MOST);
    }

    /// The request `thread`'s latest turn started with, if remembered.
    pub fn get(&self, thread: &ThreadId) -> Option<String> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner).get(thread).cloned()
    }

    /// `thread` is gone (archived, removed): its request is not kept.
    pub fn forget(&self, thread: &ThreadId) {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner).remove(thread);
    }

    /// How many requests it keeps: for tests.
    pub fn len(&self) -> usize {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner).len()
    }

    /// Nothing kept.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// One thread a turn's request is already underway in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DuplicateLeader {
    pub leader: ThreadId,
    pub title: String,
    /// The block the turn is told ([`format_active_duplicate_notice`]).
    pub notice: String,
}

/// A turn's request already underway in other threads (Wave HM-10): the
/// threads leading it, first in the leader order, each the turn may see.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveDuplicate {
    /// The message whose turn it is for.
    pub message: String,
    pub leaders: Vec<DuplicateLeader>,
}

/// Whether `message`, the turn `row` is about to take (from a person or
/// another thread), asks for work other threads of its project already
/// lead, and which, first in the leader order: a thread holding an item,
/// at once; a running thread that leads by registration, once it
/// registered strictly before the message came (requests sent at one
/// instant are told by the leader's claim instead, as its steer). Each leads
/// it ([`outranks`]), does the same work ([`duplicate_intent_match`], the
/// message's own words read with the thread's), and the thread may see it
/// (`Viewer::of`, fail closed). Nothing for a thread outside a project, a
/// contact's conversation, a hidden check-in, an archived thread, a project
/// that does not react ([`reactive_enabled`]), a thread that only reads,
/// holds an item itself or works under an ancestor's claim (a helper of
/// the holder: [`ClaimedWork::inherited`]), or a message of the hub's own.
/// A thread of a role with no paths (HM-16, [`same_pathless_role`]) is
/// checked even holding an item itself (never one it works under): a peer
/// of its role at work on its task leads it, running or queued, as does
/// one already running on it before the message came
/// ([`earlier_pathless_peer`]), whichever holds the claim.
/// The record is only read; the request is kept in `remembered`, for when
/// this thread leads.
pub fn active_duplicate(store: &SqliteStore, remembered: &RememberedRequests, row: &Thread, message: &pill_proto::QueuedMessage, now: Millis) -> Result<Option<ActiveDuplicate>, pill_record::StoreError> {
    let Some(project) = row.project.as_ref() else { return Ok(None) };
    if row.origin.is_hidden_hub() || contact_owned(row) || matches!(row.state, ThreadState::Archived | ThreadState::Parked) {
        return Ok(None);
    }
    if !matches!(message.by, Actor::Member { .. } | Actor::Thread { .. }) || message.id.starts_with(pill_record::FOLDED) || message.id.starts_with(pill_record::FAILED) {
        return Ok(None);
    }
    // Kept for when this thread leads: its queue gives the message up once
    // its node has it ([`RememberedRequests`]).
    let request = request_of(message);
    if let Some(request) = &request {
        remembered.remember(&row.id, request, message.at.max(now));
    }
    let Some(project_row) = store.find::<Project>(project.as_str())? else { return Ok(None) };
    if !reactive_enabled(&project_row) {
        return Ok(None);
    }
    let view = narrow_view(store, remembered, project, std::slice::from_ref(row), false, now)?;
    let Some(me) = view.work.get(&row.id) else { return Ok(None) };
    // A thread of a role with no paths (a reviewer, HM-16) is checked even
    // holding the item itself: a peer of its role may run on it already.
    let pathless_role = me.role.is_some() && (me.registered_no_paths || me.focus_paths.is_empty());
    let skipped = if pathless_role { me.claimed.as_ref().is_some_and(|held| held.inherited) } else { me.claimed.is_some() || me.registered_no_paths };
    if skipped || me.read_only {
        return Ok(None);
    }
    // What it is asked now, read with what it says it does.
    let mut me = me.clone();
    if let Some(request) = request.filter(|request| !me.text.contains(request.as_str())) {
        me.text.push('\n');
        me.text.push_str(&request);
    }
    let ignored = project_words(&project_row.name);
    let mut leaders: Vec<(&ActiveWork, DuplicateReason)> = view
        .work
        .values()
        .filter(|other| !other.hidden_check_in)
        .filter(|other| {
            // A peer of its role with no paths leads it only at work now,
            // never one at rest on a live lease (Review 1 P2-1).
            let at_work = !(pathless_role && same_pathless_role(other, &me)) || other.activity != WorkActivity::Idle;
            let leads = outranks(other, &me) && at_work && (other.claimed.is_some() || (other.activity == WorkActivity::Running && other.started_at < message.at));
            leads || (pathless_role && earlier_pathless_peer(other, &me, message.at))
        })
        .filter_map(|other| duplicate_intent_match(other, &me, &view.folders, &ignored).map(|reason| (other, reason)))
        .collect();
    if leaders.is_empty() {
        return Ok(None);
    }
    leaders.sort_by(|(a, _), (b, _)| a.leader_key().cmp(&b.leader_key()));
    let named: Vec<ThreadId> = leaders.iter().map(|(leader, _)| leader.thread_id.clone()).collect();
    // Fail closed: walls that cannot be read see nothing.
    let seen = store.sees_thread_ids(&Actor::Thread { thread: row.id.clone() }, &named).unwrap_or_default();
    let leaders: Vec<DuplicateLeader> = leaders
        .into_iter()
        .filter(|(leader, _)| seen.contains(&leader.thread_id))
        .map(|(leader, reason)| {
            let title = leader_label(leader);
            DuplicateLeader { leader: leader.thread_id.clone(), notice: format_active_duplicate_notice(&title, &reason.words()), title }
        })
        .collect();
    if leaders.is_empty() {
        return Ok(None);
    }
    Ok(Some(ActiveDuplicate { message: message.id.clone(), leaders }))
}

/// Which of a turn's leaders ([`ActiveDuplicate::leaders`], first in the
/// leader order) its turn-start block names, if any: the first neither told
/// to stand down for this thread `me` nor for another of these leaders (the
/// same work); none once `me` was told of that one already.
pub fn pick_leader<'a>(guard: &StaleDispatchGuard, me: &ThreadId, leaders: &'a [DuplicateLeader]) -> Option<&'a DuplicateLeader> {
    for leader in leaders {
        if stood_down_for(guard, &leader.leader, me) || guard.stood_down_leaders(&leader.leader).any(|theirs| leaders.iter().any(|other| other.leader == *theirs)) {
            continue;
        }
        if guard.delivered(&leader_drive(&leader.leader, &leader.title), me) {
            return None;
        }
        return Some(leader);
    }
    None
}

/// The source a turn-start duplicate block is kept under in the guard: the
/// leader's drive, as its claim's steer would be, so a thread is told of
/// one leader once, either way.
pub fn leader_drive(leader: &ThreadId, title: &str) -> StaleSourceEvent {
    StaleSourceEvent::WorkClaimed { id: leader.to_string(), title: title.to_owned(), paths: Vec::new(), item_id: None, source_thread: Some(leader.clone()), claimed_at: 0, rev: 0 }
}

/// What may lead, or be led, in duplicate work of `project`, as the
/// record's indexes find it ([`ActiveWork`]): its threads running now,
/// those waiting in the queue (`queued`), those holding an item, and
/// `also` (the thread asking, a leader), with the folders they work in.
/// Never every thread of the project, nor its deliverables; never an
/// archived or parked thread, nor a contact's conversation.
pub fn narrow_view(store: &SqliteStore, remembered: &RememberedRequests, project: &ProjectId, also: &[Thread], queued: bool, now: Millis) -> Result<ProjectView, pill_record::StoreError> {
    let mut view = ProjectView::default();
    let Some(row) = store.find::<Project>(project.as_str())? else { return Ok(view) };
    view.name = row.name.clone();
    let memory_enabled = row.settings.memory.on;
    let mut folders: Vec<String> = row.settings.sent.folders.iter().map(|f| f.path.clone()).collect();
    let claims = claims_of(store, project, now)?;
    let mut rows: Vec<Thread> = also.to_vec();
    fn keep(thread: Thread, rows: &mut Vec<Thread>) {
        if !rows.iter().any(|kept| kept.id == thread.id) {
            rows.push(thread);
        }
    }
    for running in store.running_threads_of(project)? {
        keep(running, &mut rows);
    }
    if queued {
        for waiting in store.queued_threads_of(project)? {
            keep(waiting, &mut rows);
        }
    }
    for holder in claims.keys() {
        if rows.iter().any(|kept| kept.id == *holder) {
            continue;
        }
        if let Some(thread) = store.find::<Thread>(holder.as_str())? {
            keep(thread, &mut rows);
        }
    }
    rows.retain(|thread| thread.project.as_ref() == Some(project) && !matches!(thread.state, ThreadState::Archived | ThreadState::Parked) && !contact_owned(thread));
    let parents: Lineage = rows.iter().map(|thread| (thread.id.clone(), lineage_link(thread))).collect();
    let mut roles = HiveRoles::new();
    for thread in &rows {
        folders.extend(thread_roots(thread));
        let registration = store.registration(&thread.id)?;
        let work = active_work_of(store, remembered, thread, registration.as_ref(), &claims, &parents, memory_enabled, &mut roles);
        if thread.state == ThreadState::Queued {
            view.queued.insert(thread.id.clone());
        }
        view.roles.insert(thread.id.clone(), thread.role.clone());
        view.work.insert(thread.id.clone(), work);
    }
    folders.retain(|folder| !folder.trim().is_empty());
    folders.sort();
    folders.dedup();
    view.folders = folders;
    Ok(view)
}

/// [`narrow_view`] for a leader's drive: the project's running, queued and
/// claim-holding threads, and the leader itself.
pub fn drive_view(store: &SqliteStore, remembered: &RememberedRequests, project: &ProjectId, leader: &ThreadId, now: Millis) -> Result<ProjectView, pill_record::StoreError> {
    let also: Vec<Thread> = store.find::<Thread>(leader.as_str())?.into_iter().collect();
    narrow_view(store, remembered, project, &also, true, now)
}

/// A leader's claim or registration, read against the record (Wave HM-10):
/// an item claimed (or filed claimed) by a thread, or a thread registering
/// what it does in words or paths. None for an item filed unclaimed, a
/// registration only confirmed or renamed, the hub's own summary of a
/// discussion, an hourly refresh or a finish, a thread outside a project,
/// a contact's conversation or a hidden check-in.
fn work_claim_source(store: &SqliteStore, event: &Event) -> Result<Option<(ProjectId, StaleSourceEvent)>, pill_record::StoreError> {
    let rev = event.rev.0;
    let (leader, item) = match event.kind {
        EventKind::ItemClaimed | EventKind::ItemFiled => {
            let Some(item) = store.find::<pill_proto::Item>(&event.row.id)? else { return Ok(None) };
            if !item.state.owed() {
                return Ok(None);
            }
            let Some(claim) = item.claim.clone() else { return Ok(None) };
            if event.kind == EventKind::ItemClaimed && event.detail["thread"].as_str().is_some_and(|thread| thread != claim.thread.as_str()) {
                return Ok(None);
            }
            (claim.thread.clone(), Some((item, claim)))
        }
        EventKind::ThreadRegistered => {
            if event.detail["changed"] == serde_json::json!(false) || event.detail["renamed"] == serde_json::json!(true) {
                return Ok(None);
            }
            let reason = event.detail["reason"].as_str().unwrap_or("update");
            if !matches!(reason, "initial" | "update") || (reason == "update" && matches!(event.actor, Actor::Hub)) {
                return Ok(None);
            }
            let Ok(thread) = ThreadId::parse(&event.row.id) else { return Ok(None) };
            (thread, None)
        }
        _ => return Ok(None),
    };
    let Some(thread) = store.find::<Thread>(leader.as_str())? else { return Ok(None) };
    if thread.origin.is_hidden_hub() || contact_owned(&thread) || matches!(thread.state, ThreadState::Archived | ThreadState::Parked) {
        return Ok(None);
    }
    let registration = store.registration(&thread.id)?;
    let (title, _) = told_words(store, &thread, registration.as_ref().map(|reg| (reg.current_title.as_str(), reg.current_desc.as_str())));
    let (project, paths, item_id, claimed_at) = match item {
        Some((item, claim)) => {
            let Some(project) = item.project.clone() else { return Ok(None) };
            let mut paths = item.paths.clone();
            paths.extend(registration.iter().flat_map(|reg| reg.focus_paths.iter().cloned()));
            (project, paths, Some(item.id.to_string()), claim.claimed_at.unwrap_or(event.at))
        }
        None => {
            let Some(project) = thread.project.clone() else { return Ok(None) };
            let Some(reg) = registration.as_ref() else { return Ok(None) };
            if reg.current_desc.trim().is_empty() && reg.focus_paths.is_empty() {
                return Ok(None);
            }
            (project, reg.focus_paths.clone(), None, reg.registered_at)
        }
    };
    Ok(Some((project, StaleSourceEvent::WorkClaimed { id: leader.to_string(), title, paths, item_id, source_thread: Some(leader), claimed_at, rev })))
}

/// Whether a committed event is work a thread took on now (Wave HM-10):
/// an item claimed or filed, or a registration.
pub fn claims_work(kind: EventKind) -> bool {
    matches!(kind, EventKind::ItemClaimed | EventKind::ItemFiled | EventKind::ThreadRegistered)
}

#[cfg(test)]
mod steer_dampening_tests {
    use super::*;

    const T0: Millis = 1_800_000_000_000;
    const PROJECT: &str = "prj_01JD0000000000000000000001";

    fn thread(n: u32) -> ThreadId {
        ThreadId::parse(&format!("thr_01JD00000000000000000000{n:02}")).unwrap()
    }
    fn matched(thread: ThreadId, tier: MatchTier) -> StaleMatch {
        StaleMatch { thread_id: thread, tier, score: 300, specificity: 0, reason: MatchReason::SameTopic { terms: vec!["fable".into()], contradiction: false }, last_turn_by_hub: false, last_turn_was_stale_wake: false }
    }
    fn wiki(rev: u64) -> StaleSourceEvent {
        StaleSourceEvent::WikiChanged { slug: "models/fable".into(), title: "Fable 5.2".into(), stale_reason: None, watch_triggered: false, watch_paths: Vec::new(), source_thread: None, rev }
    }
    fn rule(rev: u64) -> StaleSourceEvent {
        StaleSourceEvent::RuleChanged { id: "rul_1".into(), text: "Fable 5.2 ships behind the flag".into(), source_thread: None, rev }
    }
    fn deliverable(rev: u64) -> StaleSourceEvent {
        StaleSourceEvent::DeliverableChanged { id: "dlv_1".into(), path: None, title: "Fable 5.2 deck".into(), source_thread: None, rev }
    }
    /// A decision made and read at `at`, its revision in step with it.
    fn decision(id: &str, title: &str, supersedes: Option<&str>, at: Millis) -> PendingAdvisory {
        PendingAdvisory::of(&StaleSourceEvent::DecisionChanged { id: id.into(), title: title.into(), statement: String::new(), supersedes: supersedes.map(str::to_owned), decided_by: DecidedBy::Owner, source_thread: None, rev: at as u64 }, "", at)
    }
    /// Plans `source` at `now` for `ranked` (match, running).
    fn plan(source: &StaleSourceEvent, ranked: Vec<(StaleMatch, bool)>, guard: &StaleDispatchGuard, now: Millis) -> StaleWorkPlan {
        let project = ProjectId::parse(PROJECT).unwrap();
        // These test the steer and wake caps: a topic match wakes an idle
        // thread here, as it did before only concrete overlap did.
        let ctx = PlanContext { project: &project, project_folders: &[], source_label: "the owner", policy: ReactivePolicy { wake_idle_topic: true, ..ReactivePolicy::default() }, now };
        StaleWorkPlanner::plan_ranked(&ctx, source, ranked, guard, false, &|_| false)
    }

    #[test]
    fn the_steer_cooldown_is_two_minutes_and_the_burst_two_steers_in_ten() {
        assert_eq!(STEER_COOLDOWN_MS, 120_000);
        assert_eq!(STEER_COOLDOWN_MS, IDLE_WAKE_COOLDOWN_MS);
        assert_eq!((STEER_BURST_WINDOW_MS, MAX_STEERS_PER_THREAD_WINDOW), (600_000, 2));
    }

    /// A wiki page's medium match is told to a running thread on its next
    /// turn, taking no place: the high matches after it are all still
    /// steered. A high wiki match, and medium matches of other changes,
    /// still steer.
    #[test]
    fn a_wiki_pages_medium_match_never_steers_a_running_turn_nor_takes_a_place() {
        let guard = StaleDispatchGuard::new();
        // More medium wiki matches than places, then high ones.
        let mut ranked: Vec<(StaleMatch, bool)> = (1..=MAX_REACTIVE_TARGETS as u32 + 2).map(|n| (matched(thread(n), MatchTier::Medium), true)).collect();
        let highs: Vec<ThreadId> = (40..40 + MAX_REACTIVE_TARGETS as u32).map(thread).collect();
        ranked.extend(highs.iter().map(|t| (matched(t.clone(), MatchTier::High), true)));
        let planned = plan(&wiki(1), ranked, &guard, T0);
        for n in 1..=MAX_REACTIVE_TARGETS as u32 + 2 {
            let a = planned.for_thread(&thread(n)).unwrap();
            assert!(matches!(a.action, ReactiveAction::QueueNextTurnAdvisory { .. }), "{a:?}");
            assert_eq!(a.downgraded, Some(Downgrade::MediumWiki), "{a:?}");
        }
        for t in &highs {
            assert!(matches!(planned.for_thread(t).unwrap().action, ReactiveAction::SteerRunning { .. }), "a high wiki match still steers: {planned:?}");
        }
        assert_eq!(planned.steered(), MAX_REACTIVE_TARGETS, "the medium ones took no place");
        // An idle thread's medium wiki match is told as it always was.
        let idle = plan(&wiki(2), vec![(matched(thread(1), MatchTier::Medium), false)], &guard, T0);
        assert_eq!(idle.actions[0].downgraded, Some(Downgrade::MediumIdle));
        // Medium matches of anything but a wiki page still steer.
        for source in [rule(1), deliverable(1)] {
            let steered = plan(&source, vec![(matched(thread(1), MatchTier::Medium), true)], &guard, T0);
            assert!(matches!(steered.actions[0].action, ReactiveAction::SteerRunning { .. }), "{source:?}: {steered:?}");
            assert_eq!(steered.actions[0].downgraded, None);
        }
    }

    /// Two steers to one running thread are two minutes apart at least.
    #[test]
    fn a_running_thread_is_steered_again_only_after_two_minutes() {
        let mut guard = StaleDispatchGuard::new();
        let t = thread(1);
        let first = plan(&rule(1), vec![(matched(t.clone(), MatchTier::High), true)], &guard, T0);
        assert_eq!(first.steered(), 1);
        guard.record_plan(&rule(1), &first, T0);
        for at in [T0 + 30_001, T0 + STEER_COOLDOWN_MS - 1] {
            let soon = plan(&rule(2), vec![(matched(t.clone(), MatchTier::High), true)], &guard, at);
            assert_eq!(soon.actions[0].downgraded, Some(Downgrade::Cooldown), "{at}: {soon:?}");
        }
        let later = plan(&rule(2), vec![(matched(t.clone(), MatchTier::High), true)], &guard, T0 + STEER_COOLDOWN_MS);
        assert_eq!(later.steered(), 1, "{later:?}");
        // Pruned, the cooldown is still kept while it runs.
        guard.prune(T0 + STEER_COOLDOWN_MS - 1);
        assert_eq!(plan(&rule(3), vec![(matched(t, MatchTier::High), true)], &guard, T0 + STEER_COOLDOWN_MS - 1).actions[0].downgraded, Some(Downgrade::Cooldown));
    }

    /// A third steer within ten minutes, past the cooldown, is told on the
    /// next turn instead, taking no place; the window passing, it steers
    /// again. Another thread is capped on its own.
    #[test]
    fn a_running_thread_takes_two_steers_in_ten_minutes_at_most() {
        let mut guard = StaleDispatchGuard::new();
        let (t, other) = (thread(1), thread(2));
        let step = |guard: &mut StaleDispatchGuard, rev: u64, thread: &ThreadId, at: Millis| -> PlannedAction {
            let planned = plan(&rule(rev), vec![(matched(thread.clone(), MatchTier::High), true)], guard, at);
            guard.record_plan(&rule(rev), &planned, at);
            planned.actions[0].clone()
        };
        let first = step(&mut guard, 1, &t, T0);
        let second = step(&mut guard, 2, &t, T0 + STEER_COOLDOWN_MS);
        assert!(matches!(first.action, ReactiveAction::SteerRunning { .. }) && matches!(second.action, ReactiveAction::SteerRunning { .. }));
        assert_eq!(guard.recent_steers(&t, T0 + STEER_COOLDOWN_MS), 2);
        let third = step(&mut guard, 3, &t, T0 + 2 * STEER_COOLDOWN_MS + 1);
        assert!(matches!(third.action, ReactiveAction::QueueNextTurnAdvisory { .. }), "{third:?}");
        assert_eq!(third.downgraded, Some(Downgrade::SteerBurst));
        // Capped, it takes no place: eight others are still steered.
        let mut ranked = vec![(matched(t.clone(), MatchTier::High), true)];
        ranked.extend((10..10 + MAX_REACTIVE_TARGETS as u32).map(|n| (matched(thread(n), MatchTier::High), true)));
        let wide = plan(&rule(4), ranked, &guard, T0 + 2 * STEER_COOLDOWN_MS + 2);
        assert_eq!((wide.steered(), wide.for_thread(&t).unwrap().downgraded), (MAX_REACTIVE_TARGETS, Some(Downgrade::SteerBurst)), "{wide:?}");
        // Another thread has its own window.
        assert!(matches!(step(&mut guard, 5, &other, T0 + 2 * STEER_COOLDOWN_MS + 3).action, ReactiveAction::SteerRunning { .. }));
        // The first steer out of the window: one more is let through.
        let past_first = T0 + STEER_BURST_WINDOW_MS;
        assert_eq!(guard.recent_steers(&t, past_first), 1);
        let fourth = step(&mut guard, 6, &t, past_first);
        assert!(matches!(fourth.action, ReactiveAction::SteerRunning { .. }), "{fourth:?}");
        // Both out: steered again, and the guard forgets them once pruned.
        let all_past = past_first + STEER_BURST_WINDOW_MS;
        guard.prune(all_past);
        assert_eq!(guard.recent_steers(&t, all_past), 0);
        assert!(!guard.steer_window.contains_key(&t), "nothing kept past the window");
    }

    /// HiveBench `S04`: a decision reverses what a thread was told live
    /// when it replaces it, directly, through one the thread was only kept
    /// for its next turn, or under the same title; once told the newest,
    /// nothing does until the next. A decision of its own never told live,
    /// and any other kind of change, reverse nothing.
    #[test]
    fn a_decision_reverses_only_one_the_thread_was_told_live() {
        let (t, other) = (thread(1), thread(2));
        let mut guard = StaleDispatchGuard::new();
        let d1 = decision("d1", "Session cache", None, T0);
        let d2 = decision("d2", "", Some("d1"), T0 + 1);
        let d3 = decision("d3", "", Some("d2"), T0 + 2);

        // Only kept for its next turn: not told live, so reversed by none.
        guard.note_decision(&t, &d1, false, T0 + 3);
        assert!(!guard.reverses_told(&t, &d2));
        // Told live: the one that replaces it does, for that thread alone.
        guard.note_decision(&t, &d1, true, T0 + 3);
        assert!(!guard.reverses_told(&t, &d1) && guard.reverses_told(&t, &d2) && !guard.reverses_told(&other, &d2));
        // Through one it was only kept, whatever their titles.
        assert!(!guard.reverses_told(&t, &d3), "nothing links it to the one told yet");
        guard.note_decision(&t, &d2, false, T0 + 3);
        assert!(guard.reverses_told(&t, &d2) && guard.reverses_told(&t, &d3));
        // Told the newest: it is on it.
        guard.note_decision(&t, &d3, true, T0 + 3);
        assert!(!guard.reverses_told(&t, &d3));
        assert_eq!(guard.told_decisions.get(&t).map(Vec::len), Some(1), "one line of decisions, one entry");
        // The same title, replacing nothing by id; another title, or a rule.
        let retitled = decision("e1", "Hosting region", None, T0 + 3);
        guard.note_decision(&t, &retitled, true, T0 + 3);
        assert!(guard.reverses_told(&t, &decision("e2", "hosting  Region", None, T0 + 4)));
        assert!(!guard.reverses_told(&t, &decision("f1", "Public API style", None, T0 + 4)));
        assert!(!guard.reverses_told(&t, &PendingAdvisory::new(StaleSourceKind::Rule, "d3", 9, "", T0 + 4)));

        // Told by its latest turn's own context, one reverses nothing the
        // thread does not know; the next turn, told nothing, or that turn
        // put back unanswered, and it does again.
        let mut stale = ReactiveStaleWork::new();
        stale.guard.note_decision(&t, &d1, true, T0 + 3);
        let ids = |ids: &[&str]| ids.iter().map(|id| (*id).to_owned()).collect::<std::collections::HashSet<String>>();
        assert_eq!(stale.take_pending_advisory(&t, "m1", &ids(&["decision:d2", "rule:d3"]), T0 + 3), None);
        assert!(!stale.guard.reverses_told(&t, &d2));
        // Another turn's message put back says nothing of this one.
        stale.restore_advisory(&t, "m0");
        assert!(!stale.guard.reverses_told(&t, &d2));
        stale.restore_advisory(&t, "m1");
        assert!(stale.guard.reverses_told(&t, &d2));
        stale.take_pending_advisory(&t, "m2", &ids(&["d2"]), T0 + 4);
        assert!(!stale.guard.reverses_told(&t, &d2));
        stale.take_pending_advisory(&t, "m3", &ids(&[]), T0 + 5);
        assert!(stale.guard.reverses_told(&t, &d2));
        stale.forget(&t);
        assert!(!stale.guard.reverses_told(&t, &d2), "forgotten with the thread");

        // Bounded per thread, and forgotten past its time.
        for n in 0..3 * ADVISORIES_PER_THREAD_MOST {
            guard.note_decision(&t, &decision(&format!("g{n}"), &format!("Topic {n}"), None, T0 + 5), true, T0 + 5);
        }
        assert_eq!(guard.told_decisions.get(&t).map(Vec::len), Some(ADVISORIES_PER_THREAD_MOST));
        guard.prune(T0 + 5 + DELIVERED_KEPT_MS);
        assert!(!guard.told_decisions.contains_key(&t));
    }

    /// Past its cap a thread forgets the decision it was told longest ago,
    /// never one told again since, however early that one was first told;
    /// each is forgotten a day after it was told, though the thread is told
    /// others meanwhile.
    #[test]
    fn the_decision_told_longest_ago_is_the_first_forgotten() {
        let t = thread(1);
        let most = ADVISORIES_PER_THREAD_MOST as Millis;
        let topic = |n: Millis, id: &str, at: Millis| decision(id, &format!("Topic {n}"), None, at);
        let mut guard = StaleDispatchGuard::new();
        for n in 0..most {
            guard.note_decision(&t, &topic(n, &format!("a{n}"), T0 + n), true, T0 + n);
        }
        // The first is told again, then one more than there is room for.
        guard.note_decision(&t, &topic(0, "b0", T0 + 100), true, T0 + 100);
        guard.note_decision(&t, &topic(most, "a-last", T0 + 101), true, T0 + 101);
        let next = |n: Millis| topic(n, "next", T0 + 200);
        assert!(guard.reverses_told(&t, &next(0)), "told again since: kept");
        assert!(!guard.reverses_told(&t, &next(1)), "told longest ago: forgotten");
        assert!((2..=most).all(|n| guard.reverses_told(&t, &next(n))), "the others kept: {:?}", guard.told_decisions.get(&t));
        assert_eq!(guard.told_decisions.get(&t).map(Vec::len), Some(ADVISORIES_PER_THREAD_MOST));

        // A day after most were told, the thread told another: those go.
        let day = T0 + 100 + DELIVERED_KEPT_MS;
        guard.note_decision(&t, &topic(50, "c", day), true, day);
        let kept: Vec<&str> = guard.told_decisions.get(&t).unwrap().iter().map(|told| told.told.as_str()).collect();
        assert_eq!(kept, ["a-last", "c"]);
    }

    /// An older decision of the same line, read late, reverses nothing, and
    /// told or kept it never puts the thread back on what it replaced; one
    /// that names the decision it replaces is not held to the clock.
    #[test]
    fn an_older_decision_never_reverses_a_newer_one_told() {
        let t = thread(1);
        let mut guard = StaleDispatchGuard::new();
        guard.note_decision(&t, &decision("d5", "Session cache", None, T0 + 5), true, T0 + 5);
        let before = guard.told_decisions.get(&t).cloned();
        // By its revision, though it was read later.
        let mut late = decision("d4", "Session cache", None, T0 + 4);
        late.at = T0 + 9;
        // By its time alone.
        let mut early = decision("d6", "Session cache", None, T0 + 6);
        early.at = T0 + 1;
        for older in [&late, &early] {
            assert!(!guard.reverses_told(&t, older), "{older:?}");
            for live in [false, true] {
                guard.note_decision(&t, older, live, T0 + 9);
                assert_eq!(guard.told_decisions.get(&t).cloned(), before, "{older:?}, live: {live}");
            }
        }
        // The clock stepped back, but it says what it replaces.
        early.supersedes = Some("d5".into());
        assert!(guard.reverses_told(&t, &early));
        assert!(guard.reverses_told(&t, &decision("d7", "Session cache", None, T0 + 7)));

        // Older than one only kept, newer than the one told: neither.
        guard.note_decision(&t, &decision("d8", "Session cache", None, T0 + 8), false, T0 + 8);
        assert!(!guard.reverses_told(&t, &decision("d7", "Session cache", None, T0 + 7)));
        assert!(guard.reverses_told(&t, &decision("d8", "Session cache", None, T0 + 8)));
    }

    /// A decision only kept, under another title, leaves the title the
    /// thread was told: one of that title still reverses it. It is taken
    /// only where none was known.
    #[test]
    fn a_decision_only_kept_never_changes_the_title_a_thread_was_told() {
        let t = thread(1);
        let mut guard = StaleDispatchGuard::new();
        guard.note_decision(&t, &decision("d1", "Session cache", None, T0 + 1), true, T0 + 1);
        guard.note_decision(&t, &decision("d2", "Where sessions live", Some("d1"), T0 + 2), false, T0 + 2);
        assert!(guard.reverses_told(&t, &decision("d3", "Session cache", None, T0 + 3)));
        guard.note_decision(&t, &decision("e1", "", None, T0 + 4), true, T0 + 4);
        guard.note_decision(&t, &decision("e2", "Hosting region", Some("e1"), T0 + 5), false, T0 + 5);
        assert!(guard.reverses_told(&t, &decision("e3", "Hosting region", None, T0 + 6)));
    }

    /// Moved to another project, a thread is on none of the old one's
    /// decisions: one of the same title there reverses nothing.
    #[test]
    fn a_thread_moved_is_reversed_by_nothing_it_was_told_before() {
        let (t, other) = (thread(1), thread(2));
        let mut stale = ReactiveStaleWork::new();
        for thread in [&t, &other] {
            stale.guard.note_decision(thread, &decision("d1", "Pricing", None, T0), true, T0);
            stale.take_pending_advisory(thread, "m1", &std::collections::HashSet::from(["decision:d0".to_owned()]), T0);
        }
        stale.moved(&t);
        let there = decision("x1", "Pricing", None, T0 + 1);
        assert!(!stale.guard.reverses_told(&t, &there) && stale.guard.reverses_told(&other, &there));
        assert!(!stale.guard.turn_told.contains_key(&t) && stale.guard.turn_told.contains_key(&other));
    }

    /// One decision reversed again and again wakes its thread within its
    /// cooldown [`MAX_REVERSAL_WAKES_PER_COOLDOWN`] times, then waits as any
    /// change does, spending none of its project's wakes; once the cooldown
    /// has passed it is followed at once again.
    #[test]
    fn a_decision_reversed_again_and_again_wakes_within_the_cooldown_only_so_often() {
        let project = ProjectId::parse(PROJECT).unwrap();
        let t = thread(1);
        let change = |n: u64| StaleSourceEvent::DecisionChanged { id: format!("d{n}"), title: "Session cache".into(), statement: String::new(), supersedes: Some(format!("d{}", n - 1)), decided_by: DecidedBy::Owner, source_thread: None, rev: n };
        // As the hub runs by default, a topic alone waking no idle thread.
        let react = |guard: &mut StaleDispatchGuard, n: u64, now: Millis, woken_last: bool| {
            let ctx = PlanContext { project: &project, project_folders: &[], source_label: "the owner", policy: ReactivePolicy::default(), now };
            let resting = StaleMatch { last_turn_by_hub: woken_last, last_turn_was_stale_wake: woken_last, ..matched(t.clone(), MatchTier::High) };
            let source = change(n);
            let plan = StaleWorkPlanner::plan_ranked(&ctx, &source, vec![(resting, false)], guard, false, &|_| false);
            guard.record_plan_in(Some(&project), &source, &plan, now);
            let planned = &plan.actions[0];
            (matches!(planned.action, ReactiveAction::WakeIdle { .. }), planned.downgraded)
        };
        let wake = ReactiveAction::WakeIdle { thread: t.clone(), notice: String::new(), no_cascade: true, next_depth: 1 };
        // Spread past the burst window, so that no burst cap says no.
        let step = IDLE_WAKE_BURST_WINDOW_MS / 2;
        for (woken_last, held) in [(true, Downgrade::NoWake), (false, Downgrade::TopicOnlyIdle)] {
            let mut guard = StaleDispatchGuard::new();
            guard.record_dispatched_in(Some(&project), &change(2), &wake, T0);
            assert_eq!(react(&mut guard, 3, T0 + step, woken_last), (true, None), "D2 to D3");
            assert_eq!(react(&mut guard, 4, T0 + 2 * step, woken_last), (true, None), "and D3 to D4");
            assert!(guard.reversal_capped(&t, T0 + 2 * step) && !guard.wake_burst_capped(&project, T0 + 3 * step));
            let spent = guard.recent_project_wakes(&project, T0 + 3 * step);
            assert_eq!(react(&mut guard, 5, T0 + 3 * step, woken_last), (false, Some(held)), "D5 waits");
            assert_eq!(guard.recent_project_wakes(&project, T0 + 3 * step), spent, "no wake of the project's spent");
            // The cooldown of those wakes over: followed again.
            let later = T0 + 2 * step + IDLE_WAKE_COOLDOWN_MS;
            assert!(!guard.reversal_capped(&t, later));
            assert_eq!(react(&mut guard, 6, later, woken_last), (true, None));
            guard.prune(later + IDLE_WAKE_COOLDOWN_MS);
            assert!(guard.reversal_wakes.is_empty(), "nothing kept past the cooldown");
        }
    }

    /// The same cap holds a turn-end wake's exception, and counts it.
    #[test]
    fn a_turn_end_reversal_is_capped_with_the_idle_ones() {
        let project = ProjectId::parse(PROJECT).unwrap();
        let t = thread(1);
        let mut stale = ReactiveStaleWork::new();
        let wake = ReactiveAction::WakeIdle { thread: t.clone(), notice: String::new(), no_cascade: true, next_depth: 1 };
        stale.guard.record_dispatched_in(Some(&project), &decision("d2", "Session cache", None, T0).source_event(), &wake, T0);
        for n in 3..=5 {
            let now = T0 + n;
            let mut next = decision(&format!("d{n}"), "Session cache", Some(&format!("d{}", n - 1)), now);
            next.notice = format!("The cache is number {n}{NOTICE_TAIL}");
            next.wake_on_turn_end = true;
            stale.queue_advisory(&t, next);
            assert_eq!(stale.turn_end_reversal(&t, now), n < 5, "d{n}");
            if n < 5 {
                let list = stale.take_pending(&t);
                let wake = stale.turn_end_wake(&t, &list).unwrap();
                stale.turn_end_woken(&project, &t, wake, now);
            }
        }
        assert!(stale.turn_end_reversal(&t, T0 + 5 + IDLE_WAKE_COOLDOWN_MS));
    }

    /// Two changes too long for one turn-end wake, the reversal it is made
    /// for the older: that one is told, and counts as told live. The other
    /// waits for the thread's next turn, waking nothing and not told yet,
    /// so a decision replacing it reverses nothing.
    #[test]
    fn a_turn_end_wake_tells_the_reversal_it_is_for_and_keeps_what_it_left_out() {
        let project = ProjectId::parse(PROJECT).unwrap();
        let t = thread(1);
        let notice = |what: &str, most: usize| {
            let said = format!("{NOTICE_HEAD}{what} ");
            format!("{said}{}{NOTICE_TAIL}", "x".repeat(most - said.len() - NOTICE_TAIL.len()))
        };
        let mut stale = ReactiveStaleWork::new();
        stale.guard.note_decision(&t, &decision("d3", "Pro tier price", None, T0), true, T0);
        let mut reversal = decision("d4", "Pro tier price", Some("d3"), T0 + 1);
        reversal.notice = notice("$59", 260);
        reversal.wake_on_turn_end = true;
        // One that would wake it too, reversing nothing it was told.
        let mut newer = decision("n1", "Table copy", None, T0 + 2);
        newer.notice = notice("the copy", 250);
        newer.wake_on_turn_end = true;
        stale.queue_advisory(&t, reversal);
        stale.queue_advisory(&t, newer);

        let list = stale.take_pending(&t);
        let wake = stale.turn_end_wake(&t, &list).unwrap();
        assert!(wake.text.contains("$59") && wake.text.contains(WAKE_NOTICE_TAIL) && !wake.text.contains("the copy"), "{}", wake.text);
        assert!(wake.text.ends_with("(1 more change may bear on your work.)") && wake.text.len() <= ADVISORY_MOST, "{}", wake.text);
        let ids = |list: &[PendingAdvisory]| list.iter().map(|advisory| advisory.source_id.clone()).collect::<Vec<_>>();
        assert_eq!((ids(&wake.shown), ids(&wake.left)), (vec!["d4".to_owned()], vec!["n1".to_owned()]));
        assert_eq!(wake.woke().map(|woke| woke.source_id.as_str()), Some("d4"));

        stale.turn_end_woken(&project, &t, wake, T0 + 3);
        assert_eq!(ids(stale.pending_for(&t)), ["n1"], "what was left out still waits");
        assert!(!stale.wakes_on_turn_end(&t), "waking nothing");
        assert!(stale.guard.reverses_told(&t, &decision("d5", "Pro tier price", Some("d4"), T0 + 4)), "told D4");
        assert!(!stale.guard.reverses_told(&t, &decision("n2", "Table copy", Some("n1"), T0 + 4)), "never told the other");

        // The same two, neither reversing what it was told: the newest.
        let fresh = ReactiveStaleWork::new();
        let wake = fresh.turn_end_wake(&t, &list).unwrap();
        assert_eq!((ids(&wake.shown), ids(&wake.left)), (vec!["n1".to_owned()], vec!["d4".to_owned()]));
        // What asks to wake it goes before a newer change that does not.
        let mut list = list;
        list[1].wake_on_turn_end = false;
        assert_eq!(ids(&fresh.turn_end_wake(&t, &list).unwrap().shown), ["d4"]);
    }

    /// A high match held back by the steer burst cap still wakes its thread
    /// once as its turn ends (as one held by its cooldown, or steered,
    /// does); a medium one never does, a wiki page's included, nor does any
    /// for a thread that was not running.
    #[test]
    fn a_burst_capped_high_match_still_wakes_at_turn_end_and_a_medium_wiki_one_never() {
        let mut guard = StaleDispatchGuard::new();
        let t = thread(1);
        let high = |guard: &StaleDispatchGuard, rev: u64, at: Millis| plan(&rule(rev), vec![(matched(t.clone(), MatchTier::High), true)], guard, at).actions[0].clone();
        let steered = high(&guard, 1, T0);
        assert!(matches!(steered.action, ReactiveAction::SteerRunning { .. }) && steered.wakes_on_turn_end(true));
        guard.record_dispatched(&rule(1), &steered.action, T0);
        let cooled = high(&guard, 2, T0 + 1);
        assert_eq!(cooled.downgraded, Some(Downgrade::Cooldown));
        assert!(cooled.wakes_on_turn_end(true));
        let second = high(&guard, 3, T0 + STEER_COOLDOWN_MS);
        guard.record_dispatched(&rule(3), &second.action, T0 + STEER_COOLDOWN_MS);
        let capped = high(&guard, 4, T0 + 2 * STEER_COOLDOWN_MS);
        assert_eq!(capped.downgraded, Some(Downgrade::SteerBurst), "{capped:?}");
        assert!(capped.wakes_on_turn_end(true), "never stranded on a thread gone idle");
        assert!(!capped.wakes_on_turn_end(false), "a thread not running: no turn to end");
        // Medium: a wiki page's held back, any other steered: neither wakes.
        let medium_wiki = plan(&wiki(1), vec![(matched(thread(2), MatchTier::Medium), true)], &guard, T0).actions[0].clone();
        assert_eq!(medium_wiki.downgraded, Some(Downgrade::MediumWiki));
        assert!(!medium_wiki.wakes_on_turn_end(true));
        let medium_rule = plan(&rule(9), vec![(matched(thread(3), MatchTier::Medium), true)], &guard, T0).actions[0].clone();
        assert!(matches!(medium_rule.action, ReactiveAction::SteerRunning { .. }) && !medium_rule.wakes_on_turn_end(true));
    }

    /// A leader's drive steers a running duplicate to stand down 30 seconds
    /// after its last steer, while a stale-work change waits the whole two
    /// minutes; pruning keeps the steer for the longer of the two.
    #[test]
    fn a_duplicate_stand_down_steers_after_thirty_seconds_and_stale_work_after_two_minutes() {
        assert_eq!(DUPLICATE_STEER_COOLDOWN_MS, 30_000);
        let mut guard = StaleDispatchGuard::new();
        let t = thread(1);
        let stale = ReactiveAction::SteerRunning { thread: t.clone(), notice: String::new(), no_cascade: true, next_depth: 1 };
        guard.record_dispatched(&rule(1), &stale, T0);
        let project = ProjectId::parse(PROJECT).unwrap();
        let drive = StaleSourceEvent::WorkClaimed { id: thread(9).to_string(), title: "Leader".into(), paths: Vec::new(), item_id: None, source_thread: Some(thread(9)), claimed_at: T0, rev: 1 };
        let duplicates = |guard: &StaleDispatchGuard, now: Millis| {
            let ctx = PlanContext { project: &project, project_folders: &[], source_label: "Leader", policy: ReactivePolicy::default(), now };
            plan_duplicates(&ctx, &drive, vec![(t.clone(), DuplicateReason::SamePaths { path: "src/a.rs".into() }, WorkActivity::Running)], guard)
        };
        assert!(matches!(duplicates(&guard, T0 + DUPLICATE_STEER_COOLDOWN_MS - 1)[0], ReactiveAction::QueueNextTurnAdvisory { .. }));
        guard.prune(T0 + DUPLICATE_STEER_COOLDOWN_MS);
        assert!(matches!(duplicates(&guard, T0 + DUPLICATE_STEER_COOLDOWN_MS)[0], ReactiveAction::SteerRunning { .. }), "stood down within the turn");
        let later = plan(&rule(2), vec![(matched(t.clone(), MatchTier::High), true)], &guard, T0 + DUPLICATE_STEER_COOLDOWN_MS);
        assert_eq!(later.actions[0].downgraded, Some(Downgrade::Cooldown), "stale work still waits two minutes");
        assert_eq!(plan(&rule(2), vec![(matched(t, MatchTier::High), true)], &guard, T0 + STEER_COOLDOWN_MS).steered(), 1);
    }

    /// A steer stamped after now (the clock stepped back) spends no budget,
    /// and the guard keeps a bounded number of steers per thread.
    #[test]
    fn the_steer_window_is_bounded_and_safe_from_a_clock_stepping_back() {
        let mut guard = StaleDispatchGuard::new();
        let t = thread(1);
        let steer = ReactiveAction::SteerRunning { thread: t.clone(), notice: String::new(), no_cascade: true, next_depth: 1 };
        for n in 0..10 {
            guard.record_dispatched(&rule(n), &steer, T0 + n as Millis * 1_000);
        }
        assert_eq!(guard.steer_window[&t].len(), MAX_STEERS_PER_THREAD_WINDOW, "only what the cap reads is kept");
        assert!(guard.steer_burst_capped(&t, T0 + 10_000));
        // The clock steps back before them all: none counts.
        assert_eq!(guard.recent_steers(&t, T0 - 1), 0);
        assert!(!guard.steer_burst_capped(&t, T0 - 1));
        guard.prune(T0 - 1);
        assert!(!guard.steer_window.contains_key(&t), "stamped after now: forgotten");
        // An advisory or a wake is no steer.
        guard.record_dispatched(&rule(20), &ReactiveAction::QueueNextTurnAdvisory { thread: t.clone(), notice: String::new() }, T0);
        guard.record_dispatched(&rule(21), &ReactiveAction::WakeIdle { thread: t.clone(), notice: String::new(), no_cascade: true, next_depth: 1 }, T0);
        assert_eq!(guard.recent_steers(&t, T0), 0);
    }

    /// Review 1 m-1: a file named at a line (`:N`, `:N:M`, `:N-M`, `#lN`,
    /// `#lN-lM`) is that file; anything else after it is not an anchor.
    #[test]
    fn a_line_anchor_never_hides_the_file_named() {
        let names = |text: &str, path: &str| names_file(&named_files(text), path);
        assert!(names("Fix the guard at crates/hub/src/stale_work.rs:4181", "pill/crates/hub/src/stale_work.rs"));
        assert!(names("See App.tsx#L10-L20.", "client/app/src/App.tsx"));
        for text in ["App.tsx:10", "App.tsx:10:4", "App.tsx:10-20", "App.tsx#L10", "(app.tsx#l10-l20)"] {
            assert!(names(text, "client/app/src/App.tsx"), "{text}");
            assert_eq!(named_files(text), BTreeSet::from(["app.tsx".to_owned()]), "{text}");
        }
        // Review 2 N1: GitHub's other anchors, and a line written `L10`.
        for text in ["App.tsx#L10-20", "App.tsx:L10", "App.tsx#L10C5-L12C8", "App.tsx#L10C5"] {
            assert!(names(text, "client/app/src/App.tsx"), "{text}");
            assert_eq!(named_files(text), BTreeSet::from(["app.tsx".to_owned()]), "{text}");
        }
        for kept in ["app.tsx#10", "app.tsx#l10c", "app.tsx#lc5", "app.tsx#l10-l20-l30", "app.tsx:10:l4"] {
            assert_eq!(without_line_anchor(kept), kept);
        }
        assert_eq!(without_line_anchor("app.tsx:abc"), "app.tsx:abc");
        assert_eq!(without_line_anchor("app.tsx#top"), "app.tsx#top");
        assert_eq!(without_line_anchor("app.tsx:1:2:3"), "app.tsx:1:2:3");
        assert!(!names("Dark mode in Main.tsx:10", "client/app/src/App.tsx"));
        assert!(same_named_file("src/wire.rs", "wire.rs") && same_named_file("wire.rs", "wire.rs"));
        assert!(!same_named_file("src/a/mod.rs", "src/b/mod.rs"));
    }
}

#[cfg(test)]
mod linked_deliverable_tests {
    use super::*;
    use pill_proto::command::{OutcomeCreate, ProjectCreate};
    use pill_proto::{DeliverableRegister, Output};
    use pill_record::RecordStore;

    /// A deliverable registered is a change stale work reads; one there
    /// already linked to an outcome (`linked`) changed no bytes: none.
    #[test]
    fn a_registration_is_read_and_a_link_to_an_outcome_is_not() {
        let now: Millis = 1_800_000_000_000;
        let mut store = SqliteStore::in_memory().unwrap();
        let member = store.init("A workspace", "The owner", now).unwrap();
        let me = Actor::Member { member };
        let mut n = 0;
        let mut apply = |store: &mut SqliteStore, command: Command| {
            n += 1;
            store.apply(&Envelope::new(format!("c{n}"), me.clone(), command), now).unwrap()
        };
        let created = |applied: &pill_proto::Applied| match &applied.output {
            Output::Created { row } => row.id.clone(),
            other => panic!("{other:?}"),
        };
        let project = created(&apply(&mut store, Command::ProjectCreate(ProjectCreate { id: None, name: "Docs".into(), icon: None, description: None, metadata: None, setup_thread: None, rank: None, hive: None, workhorse: None })));
        let project = ProjectId::parse(&project).unwrap();
        let outcome = created(&apply(&mut store, Command::OutcomeCreate(OutcomeCreate { id: None, project: project.clone(), parent: None, title: "Ship the plan".into(), rank: None })));
        let source = DeliverableSource::Artifact { attachment: pill_proto::AttachmentId::parse("att_01JD0000000000000000000001").unwrap() };
        let registered = apply(
            &mut store,
            Command::DeliverableRegister(DeliverableRegister { project: Some(project.clone()), name: Some("plan.md".into()), media_type: Some("text/markdown".into()), source: Some(source), ..Default::default() }),
        );
        let event = registered.events.iter().find(|e| e.kind == EventKind::DeliverableRegistered).expect("registered");
        let read = read_change(&store, event).unwrap().expect("a registration is read");
        assert_eq!(read.project, project);
        let id = event.row.id.clone();
        let linked = apply(&mut store, Command::DeliverableRegister(DeliverableRegister { deliverable: Some(id.parse().unwrap()), outcome: Some(outcome.parse().unwrap()), ..Default::default() }));
        let event = linked.events.iter().find(|e| e.kind == EventKind::DeliverableRegistered).expect("the link is told");
        assert_eq!(event.detail["linked"], serde_json::json!(true));
        assert!(read_change(&store, event).unwrap().is_none(), "a link changes no bytes");
    }
}

#[cfg(test)]
mod watch_glob_tests {
    use super::*;
    use pill_proto::command::{ProjectCreate, ThreadCreate};
    use pill_proto::{Output, WikiWrite};
    use pill_record::RecordStore;

    /// A write under a folder a page watches by a glob is checked for that
    /// page, and one in a folder whose name only starts so for none.
    #[test]
    fn a_write_a_watched_glob_matches_is_checked_for_its_page() {
        let now: Millis = 1_800_000_000_000;
        let mut store = SqliteStore::in_memory().unwrap();
        let member = store.init("A workspace", "The owner", now).unwrap();
        let mut n = 0;
        let mut apply = |store: &mut SqliteStore, command: Command| {
            n += 1;
            store.apply(&Envelope::new(format!("c{n}"), Actor::Member { member: member.clone() }, command), now).unwrap()
        };
        let created = |applied: &pill_proto::Applied| match &applied.output {
            Output::Created { row } => row.id.clone(),
            other => panic!("{other:?}"),
        };
        let project = created(&apply(&mut store, Command::ProjectCreate(ProjectCreate { id: None, name: "Brand".into(), icon: None, description: None, metadata: None, setup_thread: None, rank: None, hive: None, workhorse: None })));
        let project = ProjectId::parse(&project).unwrap();
        for (slug, watched) in [("social", "graphics/github-social/**"), ("notes", "docs/*.md")] {
            let page = serde_json::from_value::<WikiWrite>(serde_json::json!({ "project": project, "slug": slug, "title": slug, "summary": "As drawn", "body": "As built.", "watch_paths": [watched] })).unwrap();
            apply(&mut store, Command::WikiWrite(page));
        }
        let thread = serde_json::from_value::<ThreadCreate>(serde_json::json!({ "project": project, "title": "Cards" })).unwrap();
        let thread = ThreadId::parse(&created(&apply(&mut store, Command::ThreadCreate(thread)))).unwrap();
        let wrote = |path: &str| Written::File { acted_by: Some(thread.clone()), context: Some(thread.clone()), path: path.into() };

        let checks = plan_checks(&store, &[wrote("graphics/github-social/README.md"), wrote("graphics/github-social-v2/README.md"), wrote("docs/old/a.md")]).unwrap();
        assert_eq!(checks, [WatchCheck { project, thread: Some(thread.clone()), repo: None, paths: vec!["graphics/github-social/README.md".into()], pages: vec!["social".into()], committed: false }]);
        assert!(plan_checks(&store, &[wrote("graphics/github-social-v2/README.md"), wrote("docs/old/a.md")]).unwrap().is_empty());
    }

    /// A project of the repositories `repos` with a page watching `src` in
    /// `acme/api`, one in `acme/web` and one in none, whose sent folders are
    /// `folders`, and two threads.
    struct Repos {
        store: SqliteStore,
        member: pill_proto::MemberId,
        n: u32,
        now: Millis,
        project: ProjectId,
        threads: Vec<ThreadId>,
    }

    impl Repos {
        fn new(repos: &[&str], folders: &[&str]) -> Repos {
            let now: Millis = 1_800_000_000_000;
            let mut store = SqliteStore::in_memory().unwrap();
            let member = store.init("A workspace", "The owner", now).unwrap();
            let project = pill_proto::IdGen::new().id(now);
            let mut w = Repos { store, member, n: 0, now, project, threads: Vec::new() };
            w.project = w.made("project.create", serde_json::json!({ "name": "Exchange" })).parse().unwrap();
            let project = w.project.clone();
            let account = w.made("git_account.add", serde_json::json!({ "forge": "github", "host": "github.com", "login": "docs-bot", "sign_in": { "kind": "app", "secret_ref": "git:docs-bot", "how": "token" } }));
            w.done("project.set_repos", serde_json::json!({ "project": project, "repos": repos.iter().map(|repo| serde_json::json!({ "repo": repo, "git_account": account })).collect::<Vec<_>>() }));
            w.done("project.set_sent", serde_json::json!({ "project": project, "sent": { "folders": folders } }));
            for (slug, watched) in [("api", "acme/api:src"), ("web", "acme/web:src"), ("any", "src")] {
                w.done("wiki.write", serde_json::json!({ "project": project, "slug": slug, "title": slug, "summary": "As built", "body": "As built.", "watch_paths": [watched] }));
            }
            for title in ["Builder", "Helper"] {
                let thread = w.made("thread.create", serde_json::json!({ "project": project, "title": title }));
                w.threads.push(thread.parse().unwrap());
            }
            w
        }

        fn done(&mut self, name: &str, args: serde_json::Value) -> pill_proto::Applied {
            let command: Command = serde_json::from_value(serde_json::json!({ "name": name, "args": args })).unwrap_or_else(|why| panic!("{name}: {why}"));
            self.n += 1;
            self.store.apply(&Envelope::new(format!("r{}", self.n), Actor::Member { member: self.member.clone() }, command), self.now).unwrap_or_else(|why| panic!("{name}: {why}"))
        }

        fn made(&mut self, name: &str, args: serde_json::Value) -> String {
            match self.done(name, args).output {
                Output::Created { row } => row.id,
                Output::Filed { item, .. } => item.to_string(),
                other => panic!("{name}: {other:?}"),
            }
        }

        /// An open item in `repo`, claimed by the thread `at`.
        fn claims(&mut self, at: usize, repo: &str) {
            let item = self.made("item.file", serde_json::json!({ "project": self.project, "title": format!("Work in {repo}"), "repo": repo, "body": "Do it." }));
            self.done("item.claim", serde_json::json!({ "item": item, "thread": self.threads[at] }));
        }

        /// Each check of a write of `path`: its repository, paths and pages.
        fn checks(&self, by: Option<usize>, path: &str) -> Vec<(Option<String>, Vec<String>, Vec<String>)> {
            let thread = by.map(|at| self.threads[at].clone());
            let mut checks = plan_checks(&self.store, &[Written::File { acted_by: thread.clone(), context: thread, path: path.into() }]).unwrap();
            checks.iter_mut().for_each(|check| check.pages.sort());
            checks.into_iter().map(|check| (check.repo, check.paths, check.pages)).collect()
        }
    }

    fn check(repo: Option<&str>, path: &str, pages: &[&str]) -> Vec<(Option<String>, Vec<String>, Vec<String>)> {
        vec![(repo.map(str::to_owned), vec![path.to_owned()], pages.iter().map(|page| (*page).to_owned()).collect())]
    }

    /// In a project of several repositories a write is checked in the one
    /// its folder is named for, or its thread's claimed item names, and in
    /// none where that is a guess: it then flags no repository's own page.
    #[test]
    fn a_write_in_one_of_several_repositories_never_flags_anothers_page() {
        let mut w = Repos::new(&["acme/api", "https://github.com/Acme/Web.git"], &["/ws/API", "/ws/web", "/ws/tree"]);
        let (api, web) = ("acme/api:src/a.rs", "acme/web:src/a.rs");
        // By the folder's name, whoever wrote.
        assert_eq!(w.checks(Some(0), "/ws/API/src/a.rs"), check(Some("acme/api"), api, &["any", "api"]));
        assert_eq!(w.checks(None, "/ws/web/src/a.rs"), check(Some("acme/web"), web, &["any", "web"]));
        // Neither a folder nor an item says: the pages of any repository.
        assert_eq!(w.checks(Some(0), "/ws/tree/src/a.rs"), check(None, "src/a.rs", &["any"]));
        // By the item its thread claims, and no other thread's.
        w.claims(0, "acme/api");
        assert_eq!(w.checks(Some(0), "/ws/tree/src/a.rs"), check(Some("acme/api"), api, &["any", "api"]));
        assert_eq!(w.checks(Some(1), "/ws/tree/src/a.rs"), check(None, "src/a.rs", &["any"]));
        assert_eq!(w.checks(Some(0), "/ws/API/src/a.rs"), check(Some("acme/api"), api, &["any", "api"]));
        // The folder says one and the item another: no guess.
        assert_eq!(w.checks(Some(0), "/ws/web/src/a.rs"), check(None, "src/a.rs", &["any"]));
        // Items in two: the folder alone says.
        w.claims(0, "https://github.com/Acme/Web.git");
        assert_eq!(w.checks(Some(0), "/ws/tree/src/a.rs"), check(None, "src/a.rs", &["any"]));
        assert_eq!(w.checks(Some(0), "/ws/web/src/a.rs"), check(Some("acme/web"), web, &["any", "web"]));
    }

    /// A folder that holds several checkouts: a write is in the one its
    /// folder just below is named for, whatever item its thread claims, and
    /// only its path there is said with the repository.
    #[test]
    fn a_checkout_beside_the_claimed_one_is_its_own() {
        let mut w = Repos::new(&["acme/api", "acme/web"], &["/ws"]);
        assert_eq!(w.checks(Some(0), "/ws/web/src/a.rs"), check(Some("acme/web"), "acme/web:src/a.rs", &["any", "web"]));
        w.claims(0, "acme/api");
        assert_eq!(w.checks(Some(0), "/ws/api/src/a.rs"), check(Some("acme/api"), "acme/api:src/a.rs", &["any", "api"]));
        assert!(w.checks(Some(0), "/ws/web/src/a.rs").is_empty(), "the item says one and the folder another: `web/src/a.rs`, in none");
        // Named from both folders, it is in the repository from the closest.
        let project = w.project.clone();
        w.done("wiki.write", serde_json::json!({ "project": project, "slug": "tree", "title": "tree", "summary": "As built", "body": "As built.", "watch_paths": ["api/src"] }));
        let checks = [check(None, "api/src/a.rs", &["tree"]), check(Some("acme/api"), "acme/api:src/a.rs", &["any", "api"])].concat();
        assert_eq!(w.checks(Some(0), "/ws/api/src/a.rs"), checks);
        w.done("project.set_sent", serde_json::json!({ "project": project, "sent": { "folders": ["/ws", "/ws/api"] } }));
        assert_eq!(w.checks(Some(0), "/ws/api/src/a.rs"), checks);
    }

    /// A file with a `:` in its name flags what watches it, in one
    /// repository or several, as the record then flags it.
    #[test]
    fn a_written_file_with_a_colon_in_its_name_is_checked_whole() {
        for (repos, repo) in [(vec!["acme/api"], None), (vec!["acme/api", "acme/web"], Some("acme/api"))] {
            let mut w = Repos::new(&repos, &["/ws/api"]);
            let project = w.project.clone();
            for file in ["logs/2026-12-30T10:00:00Z.json", "spec/cassettes/Foo::Bar/list.yml"] {
                let slug = &file[..4];
                w.done("wiki.write", serde_json::json!({ "project": project, "slug": slug, "title": slug, "summary": "As built", "body": "As built.", "watch_paths": [format!("{}/**", file.split('/').next().unwrap())] }));
                let said = repo.map_or(file.to_owned(), |repo| format!("{repo}:{file}"));
                assert_eq!(w.checks(Some(0), &format!("/ws/api/{file}")), check(repo, &said, &[slug]));
                w.done("wiki.check_watch_paths", serde_json::json!({ "project": project, "repo": repo, "paths": [said] }));
                assert!(w.checks(Some(0), &format!("/ws/api/{file}")).is_empty(), "flagged for it already");
            }
            // A path the record would refuse is left out, not all beside it.
            w.done("wiki.write", serde_json::json!({ "project": project, "slug": "all", "title": "all", "summary": "As built", "body": "As built.", "watch_paths": ["**"] }));
            assert!(w.checks(Some(0), "/ws/api/pack@2x/a.png").is_empty());
            assert_eq!(w.checks(Some(0), "/ws/api/b.md").len(), 1);
        }
    }

    /// Two repositories of one name: the folder's says neither.
    #[test]
    fn a_folder_named_as_two_repositories_names_neither() {
        let w = Repos::new(&["acme/api", "other/api"], &["/ws/api"]);
        assert_eq!(w.checks(Some(0), "/ws/api/src/a.rs"), check(None, "src/a.rs", &["any"]));
    }

    /// In a project of one repository paths are said as before, and a page
    /// watching them in that repository is checked too.
    #[test]
    fn a_projects_only_repository_is_the_one_written_in() {
        let w = Repos::new(&["acme/api"], &["/ws/api"]);
        assert_eq!(w.checks(Some(0), "/ws/api/src/a.rs"), check(None, "src/a.rs", &["any", "api"]));
        let none = Repos::new(&[], &["/ws/api"]);
        assert_eq!(none.checks(Some(0), "/ws/api/src/a.rs"), check(None, "src/a.rs", &["any"]));
    }

    /// A page flagged in a repository is matched to threads by its paths
    /// alone, its reason still naming the repository.
    #[test]
    fn a_change_flagged_in_a_repository_meets_threads_by_its_path() {
        let mut w = Repos::new(&["acme/api", "acme/web"], &["/ws/api"]);
        let project = w.project.clone();
        let flagged = w.done("wiki.check_watch_paths", serde_json::json!({ "project": project, "repo": "acme/api", "paths": ["src/a.rs"] }));
        let event = flagged.events.iter().find(|event| event.kind == EventKind::WikiNeedsReview && event.detail["slug"] == "api").expect("flagged");
        let change = read_change(&w.store, event).unwrap().expect("a change to react to");
        let StaleSourceEvent::WikiChanged { watch_paths, stale_reason, .. } = change.source else { panic!("{:?}", change.source) };
        assert_eq!(watch_paths, ["src/a.rs"]);
        assert_eq!(stale_reason.as_deref(), Some("files it watches changed: acme/api:src/a.rs"));
    }
}

#[cfg(test)]
mod dictated_request_tests {
    use super::*;
    use pill_proto::attach::{CONTEXT_MARK, DICTATION_SIGNATURE};

    const T0: Millis = 1_800_000_000_000;
    const BRIEF: &str = "Brief: plugin, Linear\nConnect it.\nNow:\n- Status: draft";

    fn thread(n: u32) -> ThreadId {
        ThreadId::parse(&format!("thr_01JD00000000000000000000{n:02}")).unwrap()
    }

    /// A thread titled from its own request's opening words (as one
    /// registered from its first message is): its title never keeps it
    /// apart from another ([`titles_keep_apart`]).
    fn asked(n: u32, title: &str, request: &str) -> ActiveWork {
        ActiveWork {
            thread_id: thread(n),
            title: title.into(),
            text: format!("{title}\n{request}"),
            focus_paths: Vec::new(),
            claimed: None,
            scoped_item: None,
            started_at: T0 + Millis::from(n),
            activity: WorkActivity::Running,
            ancestors: Vec::new(),
            hidden_check_in: false,
            memory_enabled: true,
            read_only: false,
            registered_no_paths: false,
            role: None,
            sibling_parent: None,
            harness: None,
            model: None,
            effort: None,
            explicit_title: false,
        }
    }

    fn signed(words: &str) -> String {
        format!("{words}\n\n{DICTATION_SIGNATURE}")
    }

    fn request_of_text(text: &str) -> Option<String> {
        request_of_words(&[text])
    }

    fn words(request: &Option<String>) -> BTreeSet<String> {
        request_words(request.as_deref().unwrap_or_default(), &BTreeSet::new())
    }

    /// A dictated request reads as the same request typed: its signature
    /// read off at the end of the member's words, before a brief or an
    /// ask's context, and with what is attached after it.
    #[test]
    fn a_dictated_requests_signature_is_read_off_wherever_the_composer_puts_it() {
        let ask = "About the ask \u{201c}Ship it?\u{201d} (ask_01JD0000000000000000000001):\n- Ship it now?";
        let attached = format!("\n\nAttached:\n- Payments (thread)\n\n```{}\n{{\"v\":1}}\n```", pill_proto::attach::ATTACHED_FENCE);
        let cases = [
            ("rename the billing tab".to_owned(), signed("rename the billing tab")),
            (format!("hook up linear\n\n{BRIEF}"), format!("{}\n\n{BRIEF}", signed("hook up linear"))),
            (format!("not yet, wait for QA\n\n{ask}"), format!("{}\n\n{ask}", signed("not yet, wait for QA"))),
            (format!("rename the billing tab{attached}"), format!("{}{attached}", signed("rename the billing tab"))),
        ];
        for (typed, dictated) in cases {
            let (typed, dictated) = (request_of_text(&typed), request_of_text(&dictated));
            assert_eq!(dictated, typed, "a dictated request reads as typed");
            assert!(!dictated.as_deref().unwrap_or_default().contains("speech-to-text"), "{dictated:?}");
        }
        assert_eq!(request_of_text("rename the billing tab").as_deref(), Some("rename the billing tab"));
        // Only a signature: no request at all.
        assert_eq!(request_of_text(DICTATION_SIGNATURE), None);
        // Words that merely quote it, or run on after it, stay the member's.
        let quoted = format!("why does it say {DICTATION_SIGNATURE} on my messages");
        assert_eq!(request_of_text(&quoted), Some(safe_text(&quoted)));
    }

    /// A briefed dictated request keeps its brief's unseen context: the
    /// files and ids it names pair two asks about one file (HM-15a); only
    /// the signature goes.
    #[test]
    fn a_briefed_dictated_request_keeps_its_unseen_context() {
        let context = "- Path: /Volumes/ExternalSSD/pill/launch-fix.md\n- Plugin spec: {\"id\":\"plg_01JD0000000000000000000001\"}";
        let typed = format!("hook up linear\n\n{BRIEF}\n\n{CONTEXT_MARK}\n{context}");
        let dictated = format!("{}\n\n{BRIEF}\n\n{CONTEXT_MARK}\n{context}", signed("hook up linear"));
        let request = request_of_text(&dictated);
        assert_eq!(request, request_of_text(&typed));
        let request = request.unwrap();
        assert!(request.contains("/Volumes/ExternalSSD/pill/launch-fix.md") && request.contains(CONTEXT_MARK), "{request}");
        assert!(!request.contains("speech-to-text"), "{request}");
        assert!(words(&Some(request)).contains("launch-fix.md"));
        // A briefed request with no brief head (its context alone) is read the same way.
        let bare = format!("{}\n\n{CONTEXT_MARK}\n{context}", signed("hook up linear"));
        assert_eq!(request_of_text(&bare), request_of_text(&format!("hook up linear\n\n{CONTEXT_MARK}\n{context}")));
        // Only a signature before the context: the context alone.
        let only = format!("{DICTATION_SIGNATURE}\n\n{CONTEXT_MARK}\n{context}");
        assert_eq!(request_of_text(&only), Some(safe_text(&format!("{CONTEXT_MARK}\n{context}"))));
        // A context quoting the signature keeps it: it is the agent's, as sent.
        let quoting = format!("{}\n\n{CONTEXT_MARK}\n{DICTATION_SIGNATURE}", signed("hook up linear"));
        assert!(request_of_text(&quoting).unwrap().starts_with("hook up linear "));
    }

    /// Messages a turn took together: each part's signature goes, not only
    /// the last one's.
    #[test]
    fn every_part_of_a_combined_request_is_read_unsigned() {
        let (newer, older) = (signed("rename the billing tab"), signed("plan the team offsite"));
        assert_eq!(request_of_words(&[&newer, &older]), request_of_words(&["rename the billing tab", "plan the team offsite"]));
        assert_eq!(request_of_words(&[&newer, DICTATION_SIGNATURE]).as_deref(), Some("rename the billing tab"));
    }

    /// Two short unrelated dictated requests share the signature's dozen
    /// words and nothing else: read raw they look like one task, read as
    /// requests they are two (no HM-10 stand-down).
    #[test]
    fn two_short_unrelated_dictated_requests_are_never_the_same_request() {
        let pairs = [
            (("Rename the billing tab", "Rename the billing tab to Payments"), ("Plan the team offsite", "Plan the team offsite agenda for March")),
            (("Book a dentist visit", "Book a dentist visit next Tuesday"), ("Draft the hiring post", "Draft the hiring post for a designer")),
        ];
        for ((lead_title, lead_ask), (their_title, their_ask)) in pairs {
            let (lead, theirs) = (signed(lead_ask), signed(their_ask));
            // The bug: the signature alone, read raw, made them one request.
            let raw = duplicate_intent_match(&asked(1, lead_title, &safe_text(&lead)), &asked(2, their_title, &safe_text(&theirs)), &[], &BTreeSet::new());
            assert!(matches!(raw, Some(DuplicateReason::SameRequest { .. })), "the signature alone reads as one task: {raw:?}");
            let (lead, theirs) = (request_of_text(&lead).unwrap(), request_of_text(&theirs).unwrap());
            assert_eq!(duplicate_intent_match(&asked(1, lead_title, &lead), &asked(2, their_title, &theirs), &[], &BTreeSet::new()), None, "{lead} / {theirs}");
            assert!(words(&Some(lead)).is_disjoint(&words(&Some(theirs))));
        }
        // HiveBench S13's own pair (`pill/bench/hive/scenarios.mjs`): tagged, titled with labels, in its project.
        let ignored = project_words("S13-unrelated-dictated-pair");
        let (d1, d2) = (signed("HB-S13-D1: What is seventeen times three? Answer in digits."), signed("HB-S13-D2: Spell lantern backwards, letters only."));
        let raw = duplicate_intent_match(&asked(1, "Errand 1", &safe_text(&d1)), &asked(2, "Chore 2", &safe_text(&d2)), &[], &ignored);
        assert!(matches!(raw, Some(DuplicateReason::SameRequest { .. })), "S13 reads as one task with the signature: {raw:?}");
        let (d1, d2) = (request_of_text(&d1).unwrap(), request_of_text(&d2).unwrap());
        assert_eq!(duplicate_intent_match(&asked(1, "Errand 1", &d1), &asked(2, "Chore 2", &d2), &[], &ignored), None, "{d1} / {d2}");
        // One task dictated twice is still the same request.
        let (a, b) = (request_of_text(&signed("Rename the billing tab to Payments in settings")).unwrap(), request_of_text(&signed("Rename the billing tab to Payments everywhere in settings")).unwrap());
        let same = duplicate_intent_match(&asked(1, "Billing rename", &a), &asked(2, "Payments rename", &b), &[], &BTreeSet::new());
        assert!(matches!(same, Some(DuplicateReason::SameRequest { .. })), "{same:?}");
    }
}
