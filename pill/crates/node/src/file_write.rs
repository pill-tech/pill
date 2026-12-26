//! Files saved back on this machine for the hub, crash-safe
//! (`pill_files::write`): a file's version ([`HubFrame::FileStat`]), a save
//! staged beside it a chunk at a time ([`HubFrame::FileStage`]), committed
//! only if the file is still the version the saver saw and no newer lease
//! wrote it ([`HubFrame::FileCommit`]), the versions it replaced
//! ([`HubFrame::FileHistory`]) and one put back ([`HubFrame::FileRestore`]).
//! Each is done off the line of orders, on a blocking thread, and answered
//! under its own id; the node's store is never touched.
//!
//! Who saves and where they may is the hub's to say, never the arguments':
//! the caller (`actor`), what it may write ([`WriteAuthority`], apart from
//! what it may read) and the lease a commit is fenced by. On top of that the
//! node itself never writes a path [`write_path_refused`] names, nor one in
//! its own state (its store, its keys, the history below) but a thread's own
//! folder.
//!
//! What a save replaces is kept in the node's own history folder
//! (`<data>/file-history`, only the node's user may enter it), outside every
//! place a thread may read or write, the whole of it held to a budget
//! ([`HISTORY_BUDGET`], `PILL_FILE_HISTORY_BYTES`), trimmed after a commit
//! or restore is answered, one trim at a time ([`FileWriteState::trim_soon`]).
//! The budget is the node's as a whole, oldest version first across every
//! file: a trim may drop a version a save named a moment ago
//! (`Committed.snapshot_id`), or one a deliverable's revision points to.
//! A snapshot that is gone reads as [`FileWriteErrorKind::NoSnapshot`]:
//! DL-1C and DL-2A take that as history pruned, never as an error of the
//! file's. Saves given up are dropped: idle ones every few minutes, one
//! upload given up alone ([`FileAbortStages::token`]), a caller's all at
//! once when its session ends ([`HubFrame::FileAbortStages`]), and those a
//! node from before left beside their files when it starts again.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use base64::Engine as _;
use pill_files::write::{self as fw, CommitRequest, EditRequest, RestoreRequest, StageStore, WriteError, WriteTarget};
use pill_proto::node_files::{FileDeleteReply, FileEditReply, FileHistoryReply, FileMkdirReply, FileMoveReply, FileStageReply, FileStatReply, NODE_EDIT_MOST, OUTSIDE_ALLOWED};
use pill_proto::wire::{
    folder_move_refused, write_path_refused, FileAbortStages, FileCommitOrder, FileCommitResult, FileDeleteOrder, FileDeleteResult, FileEditOrder, FileEditResult, FileHistoryOrder, FileHistoryResult, FileMkdirOrder, FileMkdirResult,
    FileMoveOrder, FileMoveResult, FileRestoreOrder, FileRestoreResult, FileStageOrder, FileStageResult, FileStagesAborted, FileStatOrder, FileStatResult, FileWriteErrorKind, FileWriteFailure, HubFrame, NodeFrame, WriteAuthority,
};

use crate::node::Node;

/// The node's history folder, in its data folder.
pub const HISTORY_FOLDER: &str = "file-history";
/// The bytes of earlier versions kept on the node in all, unless
/// `PILL_FILE_HISTORY_BYTES` says otherwise: the oldest go first past it.
pub const HISTORY_BUDGET: u64 = 4 << 30;
/// How long a save sits idle before it is taken as given up and dropped.
pub const STAGE_IDLE: Duration = Duration::from_secs(30 * 60);
/// How often idle saves are looked for.
const PRUNE_EVERY: Duration = Duration::from_secs(5 * 60);
/// How old a staged file left beside its target must be, when the node
/// starts, before it is taken as one a node from before gave up: a younger
/// one may be another node's on this machine, still going.
pub const ORPHAN_GRACE: Duration = Duration::from_secs(10 * 60);
/// The file, in the history folder, that names the folders saves were
/// staged in, for the sweep when the node starts again.
const STAGE_FOLDERS: &str = "stage-folders";
/// The most folders it names (the newest).
const STAGE_FOLDERS_MOST: usize = 512;

/// What the node keeps between saves: the saves being staged, its history
/// folder and its budget, and the folders saves were staged in.
pub struct FileWriteState {
    data: PathBuf,
    history: PathBuf,
    budget: u64,
    stages: StageStore,
    /// Newest last.
    folders: Mutex<Vec<PathBuf>>,
    /// The node's own key file, wherever it lies
    /// ([`crate::node::Config::key_file`]): never changed by any name.
    key_file: OnceLock<PathBuf>,
    started: AtomicBool,
    /// A trim of the history is running, and one more is wanted after it.
    trim_running: AtomicBool,
    trim_pending: AtomicBool,
}

impl FileWriteState {
    /// The state for the node whose data folder is `data`, its history
    /// folder made (only the node's user may enter it), with the history
    /// budget `PILL_FILE_HISTORY_BYTES` names, else [`HISTORY_BUDGET`].
    pub fn open(data: &Path) -> std::io::Result<FileWriteState> {
        let budget = std::env::var("PILL_FILE_HISTORY_BYTES").ok().and_then(|bytes| bytes.trim().parse().ok()).unwrap_or(HISTORY_BUDGET);
        FileWriteState::with_budget(data, budget)
    }

    pub fn with_budget(data: &Path, budget: u64) -> std::io::Result<FileWriteState> {
        std::fs::create_dir_all(data)?;
        let data = std::fs::canonicalize(data)?;
        let history = data.join(HISTORY_FOLDER);
        private_dir(&history)?;
        let folders = std::fs::read_to_string(history.join(STAGE_FOLDERS))
            .map(|text| text.lines().filter(|line| !line.trim().is_empty()).map(PathBuf::from).filter(|path| path.is_absolute()).collect())
            .unwrap_or_default();
        Ok(FileWriteState {
            data,
            history,
            budget,
            stages: StageStore::default(),
            folders: Mutex::new(folders),
            key_file: OnceLock::new(),
            started: AtomicBool::new(false),
            trim_running: AtomicBool::new(false),
            trim_pending: AtomicBool::new(false),
        })
    }

    /// This state, told where the node's own key file is, once.
    pub fn hold_key_file(&self, key_file: Option<&Path>) {
        if let Some(key_file) = key_file {
            let _ = self.key_file.set(key_file.to_path_buf());
        }
    }

    /// What a change under `authority`, or what is said of a file, is held to
    /// by what the file really is ([`crate::files::change_walls`]), so a hard
    /// link in a folder it may write is no way to a file it may not.
    fn walls_for(&self, authority: &WriteAuthority) -> Option<Arc<pill_files::Walls>> {
        let allowed = match authority {
            WriteAuthority::Member => None,
            WriteAuthority::Agent { allowed_threads, .. } => Some(allowed_threads.clone()),
            WriteAuthority::Scoped { thread, .. } => Some(thread.iter().map(ToString::to_string).collect()),
            WriteAuthority::None => Some(Vec::new()),
        };
        crate::files::change_walls(&self.data, self.key_file.get().map(PathBuf::as_path), allowed.as_deref()).map(Arc::new)
    }

    /// `target`, held to [`FileWriteState::walls_for`].
    fn walled(&self, authority: &WriteAuthority, target: WriteTarget) -> WriteTarget {
        match self.walls_for(authority) {
            Some(walls) => target.walled(walls),
            None => target,
        }
    }

    /// The history folder: `<data>/file-history`, resolved.
    pub fn history_dir(&self) -> &Path {
        &self.history
    }

    /// How many saves are being staged.
    pub fn staged(&self) -> usize {
        self.stages.len()
    }

    /// Drops the saves idle for `idle` or more: how many.
    pub fn prune_idle(&self, idle: Duration) -> usize {
        self.stages.prune_stale(idle)
    }

    /// Removes the staged files left in the folders saves were staged in
    /// that are older than `grace` (`.pill-stage-<token>.tmp`, plain files,
    /// never anything else): how many. Done when the node starts, when no
    /// save of its own is staged yet. The folders still holding a staged
    /// file are kept named; the rest are forgotten.
    pub fn sweep_orphans(&self, grace: Duration) -> usize {
        let folders = self.folders.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let mut removed = 0;
        let mut still = Vec::new();
        for folder in folders {
            removed += fw::prune_stale_stages_in(&folder, grace).unwrap_or(0);
            let holds = std::fs::read_dir(&folder).map(|entries| entries.flatten().any(|entry| fw::is_stage_name(&entry.file_name().to_string_lossy()))).unwrap_or(false);
            if holds {
                still.push(folder);
            }
        }
        // Those staged meanwhile stay named.
        let mut named = self.folders.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        for folder in self.stages.folders() {
            if !still.contains(&folder) {
                still.push(folder);
            }
        }
        *named = still;
        let _ = self.save_folders(&named);
        removed
    }

    /// Names a folder a save is staged in, kept on disk for the sweep.
    fn note_folder(&self, folder: &Path) {
        let mut named = self.folders.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if named.last().is_some_and(|last| last == folder) {
            return;
        }
        named.retain(|known| known != folder);
        named.push(folder.to_path_buf());
        if named.len() > STAGE_FOLDERS_MOST {
            let over = named.len() - STAGE_FOLDERS_MOST;
            named.drain(..over);
        }
        if let Err(err) = self.save_folders(&named) {
            tracing::warn!(error = %err, "the folders saves are staged in could not be noted");
        }
    }

    /// Writes the folders' list whole: aside, then renamed over the last.
    fn save_folders(&self, folders: &[PathBuf]) -> std::io::Result<()> {
        use std::io::Write as _;
        let aside = self.history.join(format!(".{STAGE_FOLDERS}.tmp"));
        let _ = std::fs::remove_file(&aside);
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
        }
        let mut file = options.open(&aside)?;
        let text: String = folders.iter().filter_map(|folder| folder.to_str()).filter(|folder| !folder.contains('\n')).map(|folder| format!("{folder}\n")).collect();
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        std::fs::rename(&aside, self.history.join(STAGE_FOLDERS))
    }

    /// The file a save names, held to what its caller may write: never a
    /// path [`write_path_refused`] names, nor one in a hub's Agent-Managed
    /// folder ([`crate::files::names_hub_agent_keys`], as a read is not),
    /// never one in Pill's own state on this machine, the node's or a hub's,
    /// but a thread's own folder, and for an agent only inside its roots or
    /// the folder this node gave its thread. A path that is not absolute
    /// (nor under the home folder) is in that folder. Whatever its path, it
    /// is never one of those files under another name
    /// ([`FileWriteState::walls_for`]), looked at as it is opened.
    pub fn target_for(&self, authority: &WriteAuthority, path: &str) -> Result<WriteTarget, WriteError> {
        let own = match authority {
            WriteAuthority::Scoped { thread: Some(thread), .. } => own_folder(&self.data, thread.as_str()),
            _ => None,
        };
        let path = match authority {
            WriteAuthority::Scoped { thread: Some(thread), .. } => in_folder(path, &self.data.join("threads").join(thread.as_str())),
            _ => path.trim().strip_prefix("file://").unwrap_or(path.trim()).to_owned(),
        };
        if let Some(why) = write_path_refused(&path) {
            return Err(WriteError::Refused(format!("{path} is never saved: {why}")));
        }
        if crate::files::names_hub_agent_keys(&self.data, &path) {
            return Err(WriteError::Refused(format!("{path} is never saved: {HUB_AGENT_KEYS_UNWRITABLE}")));
        }
        let target = match authority {
            WriteAuthority::None => return Err(WriteError::Refused("this save names no one who may write".into())),
            WriteAuthority::Member => self.member_target(&path)?,
            WriteAuthority::Agent { allowed_threads, .. } => {
                let target = self.agent_target(allowed_threads, &path)?;
                if let Some(roots) = self.agent_roots(authority)
                    && !roots.hold(target.path())
                {
                    return Err(WriteError::Refused(format!("{path} {OUTSIDE_ALLOWED}")));
                }
                target
            }
            WriteAuthority::Scoped { roots, .. } => {
                let places = pill_files::Places::in_state(roots, own.as_deref(), Some(&self.data.join("threads"))).map_err(|why| WriteError::Refused(format!("{path} is not inside a folder this thread may write: {why}")))?;
                fw::target_in(&places, &path).map_err(|err| match err {
                    WriteError::Refused(why) if why.contains("not inside") => WriteError::Refused(format!("{path} is not inside a folder this thread may write")),
                    other => other,
                })?
            }
        };
        if let Some(why) = write_path_refused(&target.path().to_string_lossy()) {
            return Err(WriteError::Refused(format!("{path} is never saved: {why}")));
        }
        if crate::files::names_hub_agent_keys(&self.data, &target.path().to_string_lossy()) {
            return Err(WriteError::Refused(format!("{path} is never saved: {HUB_AGENT_KEYS_UNWRITABLE}")));
        }
        if target.parent().starts_with(&self.data) {
            let threads = self.data.join("threads");
            let allowed = match authority {
                WriteAuthority::Member => target.parent().starts_with(&threads) && target.parent() != threads,
                WriteAuthority::Scoped { .. } => own.as_deref().is_some_and(|own| target.parent().starts_with(own)),
                WriteAuthority::Agent { allowed_threads, .. } => self.allowed_own_folders(allowed_threads).iter().any(|own| target.parent().starts_with(own)),
                WriteAuthority::None => false,
            };
            if !allowed {
                return Err(WriteError::Refused(format!("{path} is in Pill's own state, and is never saved")));
            }
        } else if self.data_roots().iter().any(|root| target.path().starts_with(root)) {
            // Nor in a hub's data kept here, whoever saves, and whatever
            // folder it was given.
            return Err(WriteError::Refused(format!("{path} is in Pill's own state, and is never saved")));
        }
        Ok(self.walled(authority, target))
    }

    /// The file a member names: inside a thread's own folder in the node's
    /// state (`<data>/threads/<thread>/…`) held to that folder, as an
    /// agent's own is (never `threads` itself, the history, the store or
    /// the keys); anywhere else, any file the machine's user may write but
    /// one never read ([`pill_files::denied`], which takes in the whole of
    /// `~/.pill`).
    fn member_target(&self, path: &str) -> Result<WriteTarget, WriteError> {
        if let Some(own) = self.thread_folder_of(path) {
            let places = pill_files::Places::in_state(&[], Some(&own), Some(&self.data.join("threads"))).map_err(WriteError::Refused)?;
            return fw::target_in(&places, path);
        }
        fw::target_unrestricted(path)
    }

    /// The thread's own folder (resolved, one straight inside
    /// `<data>/threads`) that the folder `path` is in lies in, when it does.
    fn thread_folder_of(&self, path: &str) -> Option<PathBuf> {
        let named = path.trim();
        let named = pill_files::expand(named.strip_prefix("file://").unwrap_or(named));
        let parent = std::fs::canonicalize(named.parent()?).ok()?;
        let threads = std::fs::canonicalize(self.data.join("threads")).ok()?;
        let rest = parent.strip_prefix(&threads).ok()?;
        let Some(std::path::Component::Normal(thread)) = rest.components().next() else { return None };
        own_folder(&self.data, thread.to_str()?)
    }

    /// The own folders of the threads an agent's write may reach inside the
    /// node's state (those its caller sees), resolved: each one straight
    /// inside `<data>/threads`, never a link to another's.
    fn allowed_own_folders(&self, allowed: &[String]) -> Vec<PathBuf> {
        allowed.iter().filter_map(|thread| own_folder(&self.data, thread)).collect()
    }

    /// The folders an agent's change is held to here, when the hub named
    /// them ([`WriteAuthority::Agent`]'s `roots`, fine-grained folder
    /// access): each resolved, one not there, that holds secrets or that
    /// links to a far wider folder left out ([`pill_files::allowed_root`]),
    /// and the folder this node gave the thread itself.
    fn agent_roots(&self, authority: &WriteAuthority) -> Option<AgentRoots> {
        let WriteAuthority::Agent { roots: Some(roots), thread, .. } = authority else { return None };
        Some(self.roots_of(roots, thread.as_ref()))
    }

    /// `roots`, resolved ([`FileWriteState::agent_roots`]), and the folder this
    /// node gave `thread`.
    fn roots_of(&self, roots: &[String], thread: Option<&pill_proto::ThreadId>) -> AgentRoots {
        // A thread's own folder lies in Pill's state, and is one all the
        // same, only as the folder this node gave that thread: what of it
        // may be written is held to the threads seen.
        let resolve = |root: &String| {
            let root = root.trim();
            let Some(of) = pill_proto::normal_path(&root.replace('\\', "/")).and_then(|named| pill_proto::thread_workspace_of(&named)) else {
                return pill_files::allowed_root(root);
            };
            let own = own_folder(&self.data, &of)?;
            std::fs::canonicalize(pill_files::expand(root)).ok().filter(|resolved| resolved.starts_with(&own))
        };
        let resolved = roots.iter().filter_map(resolve).collect();
        AgentRoots { roots: resolved, own: thread.and_then(|thread| own_folder(&self.data, thread.as_str())) }
    }

    /// A file an agent writes anywhere on this machine
    /// ([`WriteAuthority::Agent`]): inside a thread's own folder in the
    /// node's state held to that folder, and only one of `allowed`; anywhere
    /// else any file the machine's user may write but one never read or
    /// whose name says it holds secrets ([`fw::target_agent_unrestricted`]).
    fn agent_target(&self, allowed: &[String], path: &str) -> Result<WriteTarget, WriteError> {
        if let Some(own) = self.thread_folder_of(path) {
            if !self.allowed_own_folders(allowed).contains(&own) {
                return Err(WriteError::Refused(format!("{path} is in Pill's own state, and is never saved")));
            }
            let places = pill_files::Places::in_state(&[], Some(&own), Some(&self.data.join("threads"))).map_err(WriteError::Refused)?;
            return fw::target_in(&places, path);
        }
        fw::target_agent_unrestricted(path)
    }

    /// Why an agent never makes, moves or deletes `path` (resolved, or a
    /// folder's name below one resolved), if it does not: a path no one
    /// saves ([`write_path_refused`]), the hub's Agent-Managed keys, the
    /// node's own state (or a folder that holds it) but inside the own
    /// folder of a thread of `allowed` (never that folder itself, nor
    /// anything below it that holds secrets), what is never read
    /// ([`pill_files::denied`]), or a file whose name says it holds secrets.
    fn agent_refused(&self, allowed: &[String], path: &Path, itself: bool) -> Option<String> {
        let shown = path.to_string_lossy();
        if let Some(why) = write_path_refused(&shown) {
            return Some(why.to_owned());
        }
        if crate::files::names_hub_agent_keys(&self.data, &shown) {
            return Some(HUB_AGENT_KEYS_UNWRITABLE.to_owned());
        }
        // Never a folder that holds the node's own state, moved or deleted
        // with it; a folder it lies in may well hold it (the home folder).
        if itself && self.data.starts_with(path) {
            return Some("it holds Pill's own state".to_owned());
        }
        let secret_name = |path: &Path| path.file_name().is_some_and(|name| pill_files::recent::secret_name(&name.to_string_lossy()));
        if path.starts_with(&self.data) {
            // A folder it lies in may be the own folder; what is changed is
            // never that folder itself.
            let inside = self.allowed_own_folders(allowed).into_iter().find(|own| path.starts_with(own) && (path != own || !itself));
            let Some(own) = inside else { return Some("it is in Pill's own state".to_owned()) };
            let rest = path.strip_prefix(&own).map(|rest| format!("/{}", rest.to_string_lossy().replace('\\', "/"))).unwrap_or_default();
            if pill_proto::path_is_secret(&rest) || secret_name(path) {
                return Some("it holds keys or logins".to_owned());
            }
            return None;
        }
        // A hub's data kept on this machine (beside the node's, or where
        // `PILL_HUB_DATA` and the system's places say).
        if self.data_roots().iter().any(|root| path.starts_with(root)) {
            return Some("it is in Pill's own state".to_owned());
        }
        if pill_files::denied(path) || secret_name(path) {
            return Some("it holds keys, logins or Pill's own state".to_owned());
        }
        None
    }

    /// Where Pill keeps its own data on this machine: the node's, and a
    /// hub's ([`crate::drive::pill_data_roots`]).
    fn data_roots(&self) -> Vec<PathBuf> {
        crate::drive::pill_data_roots(&self.data, &self.data)
    }

    /// Why an agent never moves or deletes `path` whole, for what it holds:
    /// a folder that is never read at or below it ([`pill_files::holds_denied`]),
    /// or Pill's own data (the node's, a hub's) at or below it, but for the
    /// own folders of threads it may write. Never asked of a folder a made
    /// folder lies in (`~/.config` for `~/.config/app`).
    fn agent_holds_refused(&self, allowed: &[String], path: &Path) -> Option<String> {
        if pill_files::holds_denied(path) {
            return Some("it holds keys, logins or Pill's own state".to_owned());
        }
        let own = self.allowed_own_folders(allowed);
        let holds_state = self.data_roots().iter().any(|root| root.starts_with(path) || (path.starts_with(root) && !own.iter().any(|own| path.starts_with(own) && path != own)));
        holds_state.then(|| "it holds Pill's own state".to_owned())
    }

    /// [`FileWriteState::agent_refused`] for a folder an agent moves, which
    /// takes what it holds with it ([`folder_move_refused`],
    /// [`FileWriteState::agent_holds_refused`]). Held to it as `~/...` too
    /// where it lies in this machine's own home: one kept or linked
    /// elsewhere (`/var/home/ana`, `/srv/homes/ana`) is no home by its path.
    fn agent_folder_refused(&self, allowed: &[String], path: &Path, itself: bool) -> Option<String> {
        if itself {
            if let Some(why) = folder_move_refused(&path.to_string_lossy()).or_else(|| under_own_home(path).and_then(|path| folder_move_refused(&path))) {
                return Some(why.to_owned());
            }
            if let Some(why) = self.agent_holds_refused(allowed, path) {
                return Some(why);
            }
        }
        self.agent_refused(allowed, path, itself)
    }

    /// The agent's authority an order names, or why it writes nothing: an
    /// agent's writes come under [`WriteAuthority::Agent`] alone. The
    /// threads whose own folders it may reach, and the folders it is held
    /// to when the hub named them ([`FileWriteState::agent_roots`]).
    fn agent_of<'a>(&self, authority: &'a WriteAuthority) -> Result<(&'a [String], Option<AgentRoots>), WriteError> {
        match authority {
            WriteAuthority::Agent { allowed_threads, .. } => Ok((allowed_threads.as_slice(), self.agent_roots(authority))),
            _ => Err(WriteError::Refused("this change names no one who may make it".into())),
        }
    }

    /// `file.edit`: an exact text replaced in a UTF-8 file, read, changed,
    /// staged and committed here in one go under the hub's lease, what it
    /// replaces kept first.
    pub fn edit(&self, order: &FileEditOrder) -> FileEditResult {
        let id = order.id.clone();
        match self.edit_done(order) {
            Ok(reply) => FileEditResult { id, reply: Some(reply), error: None },
            Err(err) => FileEditResult { id, reply: None, error: Some(failure(&err)) },
        }
    }

    fn edit_done(&self, order: &FileEditOrder) -> Result<FileEditReply, WriteError> {
        let args = &order.args;
        self.agent_of(&order.authority)?;
        args.check().map_err(WriteError::Refused)?;
        let target = self.target_for(&order.authority, &args.path)?;
        self.note_folder(target.parent());
        let done = fw::edit_file(
            &self.stages,
            EditRequest {
                target: target.clone(),
                old_text: args.old_text.clone(),
                new_text: args.new_text.clone(),
                replace_all: args.replace_all,
                expected_sha256: args.expected_sha256.clone(),
                lease_epoch: order.lease_epoch,
                actor: order.actor.clone(),
                note: args.note.clone(),
                history_dir: self.history.clone(),
                max_bytes: NODE_EDIT_MOST,
            },
        )?;
        match done.outcome {
            fw::CommitOutcome::Committed { new_version, snapshot_id, lease_epoch } => Ok(FileEditReply { path: target.path().to_string_lossy().into_owned(), replacements: done.replacements, version: new_version, snapshot_id, lease_epoch }),
            fw::CommitOutcome::Conflict { .. } => Err(WriteError::Refused(format!("{} changed while it was edited: read it again", args.path))),
            fw::CommitOutcome::StaleLease { .. } => Err(WriteError::Refused(format!("{} was written by a newer save meanwhile: read it again", args.path))),
        }
    }

    /// `file.mkdir`: a folder made for an agent.
    pub fn mkdir(&self, order: &FileMkdirOrder) -> FileMkdirResult {
        let id = order.id.clone();
        let done = self.agent_of(&order.authority).and_then(|(allowed, roots)| {
            if order.args.path.trim().is_empty() {
                return Err(WriteError::Refused("name the folder's `path`".into()));
            }
            // Made in an allowed folder, or one of them there already.
            fw::make_folder(&order.args.path, order.args.parents, &|path: &Path, itself: bool| AgentRoots::outside(roots.as_ref(), path, false).or_else(|| self.agent_refused(allowed, path, itself)))
        });
        match done {
            Ok(done) => FileMkdirResult { id, reply: Some(FileMkdirReply { path: done.path.to_string_lossy().into_owned(), created: done.created }), error: None },
            Err(err) => FileMkdirResult { id, reply: None, error: Some(failure(&err)) },
        }
    }

    /// `file.move`: a file or folder moved for an agent, a file it replaces
    /// kept first.
    pub fn move_entry(&self, order: &FileMoveOrder) -> FileMoveResult {
        let id = order.id.clone();
        let args = &order.args;
        let done = self.agent_of(&order.authority).and_then(|(allowed, roots)| {
            args.check().map_err(WriteError::Refused)?;
            let walls = self.walls_for(&order.authority);
            // A folder takes what it holds with it: held to more, chosen by
            // what `from` resolved to there ([`fw::MoveRules`]).
            let rules = fw::MoveRules {
                walls: walls.as_ref(),
                // The folder `to` lies in may be an allowed one itself (made
                // or there already); a file moved is never one.
                refused: &|path: &Path, itself: bool| AgentRoots::outside(roots.as_ref(), path, false).or_else(|| self.agent_refused(allowed, path, itself)),
                // As named too, both ends, before anything is made or moved.
                folder_refused: &|path: &Path, itself: bool| {
                    let named = || [&args.from, &args.to].into_iter().find_map(|named| folder_move_refused(named).map(|why| format!("{named}: {why}")));
                    itself.then(named).flatten().or_else(|| AgentRoots::outside(roots.as_ref(), path, itself)).or_else(|| self.agent_folder_refused(allowed, path, itself))
                },
                note_folder: &|folder: &Path| self.note_folder(folder),
            };
            fw::move_entry(&args.from, &args.to, args.overwrite, args.create_parents, &self.history, &order.actor, args.note.as_deref(), &rules)
        });
        match done {
            Ok(done) => FileMoveResult {
                id,
                reply: Some(FileMoveReply { from: done.from.map(|from| from.to_string_lossy().into_owned()).unwrap_or_default(), to: done.path.to_string_lossy().into_owned(), kind: done.kind, snapshot_id: done.snapshot_id }),
                error: None,
            },
            Err(err) => FileMoveResult { id, reply: None, error: Some(failure(&err)) },
        }
    }

    /// `file.delete`: a file (kept first) or an empty folder deleted for an
    /// agent.
    pub fn delete(&self, order: &FileDeleteOrder) -> FileDeleteResult {
        let id = order.id.clone();
        let args = &order.args;
        let done = self.agent_of(&order.authority).and_then(|(allowed, roots)| {
            args.check().map_err(WriteError::Refused)?;
            // Deleted whole: never one that holds what is never read or Pill's state.
            let refused = |path: &Path, itself: bool| {
                AgentRoots::outside(roots.as_ref(), path, itself).or_else(|| itself.then(|| self.agent_holds_refused(allowed, path)).flatten()).or_else(|| self.agent_refused(allowed, path, itself))
            };
            fw::delete_entry(&args.path, &self.history, &order.actor, args.note.as_deref(), args.expected_sha256.as_deref(), self.walls_for(&order.authority).as_ref(), &refused)
        });
        match done {
            Ok(done) => FileDeleteResult { id, reply: Some(FileDeleteReply { path: done.path.to_string_lossy().into_owned(), kind: done.kind, snapshot_id: done.snapshot_id }), error: None },
            Err(err) => FileDeleteResult { id, reply: None, error: Some(failure(&err)) },
        }
    }

    /// A file `authority`'s caller is told of (its version, its history) that
    /// it may not write ([`FileWriteState::target_for`]): what it may not
    /// only for its name (a `.env`, a shell's startup file), where it
    /// may write else. Never one no one reads through Pill (the host proof,
    /// the hub's keys for its projects' servers), nor one in Pill's own data
    /// on this machine, the node's or a hub's, by its path or by what it is
    /// ([`FileWriteState::walls_for`]): that one is there, how large it is and
    /// what it hashes to are not said either. In a thread's own folder in the
    /// node's state, the member's, or that thread's own. A thread's held to
    /// its roots is told of no file outside them, nor is an agent's held to
    /// folders ([`FileWriteState::agent_roots`]); an order that names no one
    /// is told of none.
    fn read_target(&self, authority: &WriteAuthority, path: &str) -> Result<WriteTarget, WriteError> {
        let path = match authority {
            WriteAuthority::Scoped { thread: Some(thread), .. } => in_folder(path, &self.data.join("threads").join(thread.as_str())),
            _ => path.trim().strip_prefix("file://").unwrap_or(path.trim()).to_owned(),
        };
        let never = |named: &str| {
            let proof = crate::integrations::names_host_proof(&self.data, named).then_some(crate::integrations::HOST_PROOF_UNREADABLE);
            proof.or_else(|| crate::files::names_hub_agent_keys(&self.data, named).then_some(crate::files::HUB_AGENT_KEYS_UNREADABLE))
        };
        // As named, before anything of it is looked at.
        if let Some(why) = never(&path) {
            return Err(WriteError::Refused(format!("{path}: {why}")));
        }
        let target = self.read_target_in(authority, &path)?;
        if let Some(why) = never(&target.path().to_string_lossy()) {
            return Err(WriteError::Refused(format!("{path}: {why}")));
        }
        match self.agent_roots(authority) {
            Some(roots) if !roots.hold(target.path()) => Err(WriteError::Refused(format!("{path} {OUTSIDE_ALLOWED}"))),
            _ => Ok(self.walled(authority, target)),
        }
    }

    fn read_target_in(&self, authority: &WriteAuthority, path: &str) -> Result<WriteTarget, WriteError> {
        let Some(folder) = self.thread_folder_of(path) else {
            if *authority == WriteAuthority::None {
                return Err(WriteError::Refused("this order names no one who may be told of a file".into()));
            }
            let target = self.member_target(path)?;
            if self.data_roots().iter().any(|root| target.path().starts_with(root)) {
                return Err(WriteError::Refused(format!("{path} is in Pill's own state")));
            }
            if let WriteAuthority::Scoped { roots, .. } = authority {
                let outside = || WriteError::Refused(format!("{path} is not inside a folder this thread works in"));
                let places = pill_files::Places::in_state(roots, None, Some(&self.data.join("threads"))).map_err(|_| outside())?;
                places.inside(&target.parent().to_string_lossy()).map_err(|_| outside())?;
            }
            return Ok(target);
        };
        let theirs = match authority {
            WriteAuthority::Member => true,
            WriteAuthority::Scoped { thread: Some(thread), .. } => own_folder(&self.data, thread.as_str()).as_deref() == Some(folder.as_path()),
            WriteAuthority::Agent { allowed_threads, .. } => self.allowed_own_folders(allowed_threads).contains(&folder),
            _ => false,
        };
        if !theirs {
            return Err(WriteError::Refused(format!("{path} is in Pill's own state")));
        }
        self.member_target(path)
    }

    /// The file a caller is told of: one it may write, or one it may be told
    /// of all the same ([`FileWriteState::read_target`]); and whether it may
    /// write it. One that lies where it is told of nothing
    /// ([`FileWriteState::tells_of`]) is refused in the same words whatever is
    /// there, or not: a folder, a link or nothing at all is not said either.
    fn told_target(&self, authority: &WriteAuthority, path: &str) -> Result<(WriteTarget, bool), WriteError> {
        // (An agent held to folders in the hub's own words for it, which say
        // how to ask for one more.)
        let held = matches!(authority, WriteAuthority::Agent { roots: Some(_), .. });
        let nothing = || WriteError::Refused(format!("{path} {}", if held { OUTSIDE_ALLOWED } else { TOLD_NOTHING }));
        if !self.tells_of(authority, path) {
            return Err(nothing());
        }
        let told = match self.target_for(authority, path) {
            Ok(target) => Ok((target, true)),
            Err(_) => self.read_target(authority, path).map(|target| (target, false)),
        };
        // Refused for what was there, if the way to it is still where it was.
        told.map_err(|why| if self.tells_of(authority, path) { why } else { nothing() })
    }

    /// Whether `path` lies where `authority`'s caller is told of files, by its
    /// place alone: never in Pill's data on this machine but a thread's own
    /// folder it may see, nor one of Pill's keys kept elsewhere; a thread's,
    /// or an agent's held to folders, in those. Told alike of a path there or
    /// not. (The checks of what is there come after, the same places among
    /// them.)
    fn tells_of(&self, authority: &WriteAuthority, path: &str) -> bool {
        let path = match authority {
            WriteAuthority::None => return false,
            WriteAuthority::Scoped { thread: Some(thread), .. } => in_folder(path, &self.data.join("threads").join(thread.as_str())),
            _ => path.trim().strip_prefix("file://").unwrap_or(path.trim()).to_owned(),
        };
        let named = pill_files::expand(&path);
        // Refused as it is written, with no look at the disk.
        if !named.is_absolute() {
            return true;
        }
        let Some(place) = place_of(&named) else { return false };
        if let Ok(rest) = place.strip_prefix(self.data.join("threads")) {
            let mut parts = rest.components();
            let (Some(std::path::Component::Normal(of)), Some(_)) = (parts.next(), parts.next()) else { return false };
            let of = of.to_string_lossy();
            return own_folder(&self.data, &of).is_some()
                && match authority {
                    WriteAuthority::Member => true,
                    WriteAuthority::Scoped { thread, .. } => thread.as_ref().is_some_and(|thread| thread.as_str() == of),
                    // One held to folders, only where they hold it too.
                    WriteAuthority::Agent { allowed_threads, roots, thread } => {
                        allowed_threads.iter().any(|thread| *thread == of) && roots.as_ref().is_none_or(|roots| self.roots_of(roots, thread.as_ref()).hold(&place))
                    }
                    WriteAuthority::None => false,
                };
        }
        let keys = crate::files::pill_secret_files(self.key_file.get().map(PathBuf::as_path));
        if place.starts_with(&self.data) || self.data_roots().iter().any(|root| place.starts_with(root)) || keys.iter().any(|key| place == *key || place_of(key).is_some_and(|key| place == key)) {
            return false;
        }
        match authority {
            WriteAuthority::Scoped { roots, thread } => self.roots_of(roots, thread.as_ref()).hold(&place),
            WriteAuthority::Agent { roots: Some(roots), thread, .. } => self.roots_of(roots, thread.as_ref()).hold(&place),
            _ => true,
        }
    }

    /// `file.stat`: the version of a file this caller may be told of
    /// ([`FileWriteState::told_target`]), whether it may write it, and its
    /// newest lease.
    pub fn stat(&self, order: &FileStatOrder) -> FileStatResult {
        let id = order.id.clone();
        let done = self.stat_done(order);
        match done {
            Ok(reply) => FileStatResult { id, reply: Some(reply), error: None },
            Err(err) => FileStatResult { id, reply: None, error: Some(failure(&err)) },
        }
    }

    /// `file.stage`: one chunk, for the hub's caller; the first begins the
    /// save, the last syncs it (and checks its hash, when one is named).
    pub fn stage(&self, order: &FileStageOrder) -> FileStageResult {
        let id = order.id.clone();
        let done = self.stage_done(order);
        match done {
            Ok(reply) => FileStageResult { id, reply: Some(reply), error: None },
            Err(err) => FileStageResult { id, reply: None, error: Some(failure(&err)) },
        }
    }

    /// `file.commit`: the hub's caller's staged save, fenced by the hub's
    /// lease (never the one the arguments say). The history is held to its
    /// budget once it is answered ([`FileWriteState::trim_soon`]).
    pub fn commit(&self, order: &FileCommitOrder) -> FileCommitResult {
        let id = order.id.clone();
        let done = self.commit_done(order);
        match done {
            Ok(outcome) => FileCommitResult { id, outcome: Some(outcome), error: None },
            Err(err) => FileCommitResult { id, outcome: None, error: Some(failure(&err)) },
        }
    }

    /// `file.history`: the versions kept of a file, newest first.
    pub fn history(&self, order: &FileHistoryOrder) -> FileHistoryResult {
        let id = order.id.clone();
        let done = self.history_done(order);
        match done {
            Ok(reply) => FileHistoryResult { id, reply: Some(reply), error: None },
            Err(err) => FileHistoryResult { id, reply: None, error: Some(failure(&err)) },
        }
    }

    /// `file.restore`: an earlier version put back as a save of the hub's
    /// caller, fenced by the hub's lease.
    pub fn restore(&self, order: &FileRestoreOrder) -> FileRestoreResult {
        let id = order.id.clone();
        let done = self.restore_done(order);
        match done {
            Ok(outcome) => FileRestoreResult { id, outcome: Some(outcome), error: None },
            Err(err) => FileRestoreResult { id, outcome: None, error: Some(failure(&err)) },
        }
    }

    fn stat_done(&self, order: &FileStatOrder) -> Result<FileStatReply, WriteError> {
        if order.args.path.trim().is_empty() {
            return Err(WriteError::Refused("name the file's `path`".into()));
        }
        let (target, writable) = self.told_target(&order.authority, &order.args.path)?;
        let info = fw::stat_target(&target)?;
        let lease_epoch = fw::lease_epoch_of(&target, &self.history)?;
        Ok(FileStatReply { path: info.path.to_string_lossy().into_owned(), version: info.version, writable: info.writable && writable, media_type: info.media_type, lease_epoch: Some(lease_epoch) })
    }

    fn stage_done(&self, order: &FileStageOrder) -> Result<FileStageReply, WriteError> {
        let args = &order.args;
        args.check().map_err(WriteError::Refused)?;
        let target = self.target_for(&order.authority, &args.path)?;
        let bytes = base64::engine::general_purpose::STANDARD.decode(args.base64.trim()).map_err(|_| WriteError::Refused("a chunk's bytes are base64".into()))?;
        let (token, began) = match &args.token {
            Some(token) => (token.clone(), false),
            None => {
                // Named first, so a crash right after leaves no staged file
                // the sweep does not know of.
                self.note_folder(target.parent());
                (self.stages.begin(&target, &order.actor)?, true)
            }
        };
        let staged = (|| -> Result<FileStageReply, WriteError> {
            let mut received = args.offset;
            if !bytes.is_empty() || args.token.is_some() {
                received = self.stages.chunk(&token, &order.actor, args.offset, &bytes)?;
            }
            let sha256 = if args.last { self.stages.finish(&token, &order.actor, args.sha256.as_deref())?.sha256 } else { None };
            Ok(FileStageReply { token: token.clone(), received, sha256 })
        })();
        // A save begun by this chunk whose chunk failed: its token never
        // reaches the hub, so it is dropped now, never left to count
        // against its caller until it sits idle.
        if began && staged.is_err() {
            let _ = self.stages.abort(&token, &order.actor);
        }
        staged
    }

    fn commit_done(&self, order: &FileCommitOrder) -> Result<pill_proto::node_files::FileCommitOutcome, WriteError> {
        let args = &order.args;
        args.check().map_err(WriteError::Refused)?;
        let target = self.target_for(&order.authority, &args.path)?;
        let request = CommitRequest {
            expected_version: args.expected_version.clone(),
            lease_epoch: order.lease_epoch,
            note: args.note.clone(),
            without_snapshot: args.without_snapshot,
            ..CommitRequest::new(target, args.token.clone(), order.actor.clone(), self.history.clone())
        };
        fw::commit_staged(&self.stages, request)
    }

    fn history_done(&self, order: &FileHistoryOrder) -> Result<FileHistoryReply, WriteError> {
        if order.args.path.trim().is_empty() {
            return Err(WriteError::Refused("name the file's `path`".into()));
        }
        let (target, _) = self.told_target(&order.authority, &order.args.path)?;
        target.check_walls()?;
        let mut entries = fw::list_history(&target, &self.history)?;
        entries.truncate(order.args.limit());
        let lease_epoch = fw::lease_epoch_of(&target, &self.history)?;
        Ok(FileHistoryReply { path: target.path().to_string_lossy().into_owned(), entries, lease_epoch })
    }

    fn restore_done(&self, order: &FileRestoreOrder) -> Result<pill_proto::node_files::FileCommitOutcome, WriteError> {
        let args = &order.args;
        args.check().map_err(WriteError::Refused)?;
        let target = self.target_for(&order.authority, &args.path)?;
        self.note_folder(target.parent());
        let request = RestoreRequest {
            expected_version: args.expected_version.clone(),
            lease_epoch: order.lease_epoch,
            note: args.note.clone(),
            ..RestoreRequest::new(target, args.snapshot_id.clone(), order.actor.clone(), self.history.clone())
        };
        fw::restore_snapshot(&self.stages, request)
    }

    /// Every save a caller is staging dropped, and their files; with a
    /// token, that one save of the caller's alone (never another caller's,
    /// never its siblings).
    pub fn abort_stages(&self, order: &FileAbortStages) -> FileStagesAborted {
        if order.actor.trim().is_empty() {
            return FileStagesAborted { id: order.id.clone(), aborted: 0, error: Some(failure(&WriteError::Refused("name whose saves to drop".into()))) };
        }
        let aborted = match &order.token {
            Some(token) => u64::from(self.stages.abort(token, &order.actor).is_ok()),
            None => self.stages.abort_actor(&order.actor) as u64,
        };
        FileStagesAborted { id: order.id.clone(), aborted, error: None }
    }

    /// The history held to the node's budget, off the line of answers and
    /// one trim at a time: a trim wanted while one runs is done once more
    /// after it, however many were wanted meanwhile.
    pub fn trim_soon(self: &Arc<Self>) {
        self.trim_pending.store(true, Ordering::SeqCst);
        if self.trim_running.swap(true, Ordering::SeqCst) {
            return;
        }
        let state = self.clone();
        let spawned = std::thread::Builder::new().name("pill-file-trim".into()).spawn(move || loop {
            while state.trim_pending.swap(false, Ordering::SeqCst) {
                state.trim_now();
            }
            state.trim_running.store(false, Ordering::SeqCst);
            // One wanted after the last look, while this still ran: it
            // found this running and left it to this.
            if !state.trim_pending.load(Ordering::SeqCst) || state.trim_running.swap(true, Ordering::SeqCst) {
                return;
            }
        });
        if let Err(err) = spawned {
            self.trim_running.store(false, Ordering::SeqCst);
            tracing::warn!(error = %err, "the node's history of saved files could not be trimmed");
        }
    }

    /// Whether a trim is running or wanted.
    pub fn trimming(&self) -> bool {
        self.trim_running.load(Ordering::SeqCst) || self.trim_pending.load(Ordering::SeqCst)
    }

    /// The history held to the node's budget now; a failure only said.
    pub fn trim_now(&self) {
        match fw::trim_history_to(&self.history, self.budget) {
            Ok(trim) if trim.dropped > 0 => tracing::info!(before = trim.before, after = trim.after, dropped = trim.dropped, "earlier versions of saved files were dropped to keep the node's history to its budget"),
            Ok(_) => {}
            Err(err) => tracing::warn!(error = %err, "the node's history of saved files could not be kept to its budget"),
        }
    }

    /// The answer to a save's order; none for any other frame. Blocking.
    pub fn answer(&self, frame: &HubFrame) -> Option<NodeFrame> {
        Some(match frame {
            HubFrame::FileStat(order) => NodeFrame::FileStatResult(self.stat(order)),
            HubFrame::FileStage(order) => NodeFrame::FileStageResult(self.stage(order)),
            HubFrame::FileCommit(order) => NodeFrame::FileCommitResult(self.commit(order)),
            HubFrame::FileHistory(order) => NodeFrame::FileHistoryResult(self.history(order)),
            HubFrame::FileRestore(order) => NodeFrame::FileRestoreResult(self.restore(order)),
            HubFrame::FileAbortStages(order) => NodeFrame::FileStagesAborted(self.abort_stages(order)),
            HubFrame::FileEdit(order) => NodeFrame::FileEditResult(self.edit(order)),
            HubFrame::FileMkdir(order) => NodeFrame::FileMkdirResult(self.mkdir(order)),
            HubFrame::FileMove(order) => NodeFrame::FileMoveResult(self.move_entry(order)),
            HubFrame::FileDelete(order) => NodeFrame::FileDeleteResult(self.delete(order)),
            _ => return None,
        })
    }
}

/// A failure as the hub passes it on.
/// The folders an agent's change is held to under fine-grained folder
/// access, resolved ([`FileWriteState::agent_roots`]).
struct AgentRoots {
    roots: Vec<PathBuf>,
    /// The folder this node gave the thread itself.
    own: Option<PathBuf>,
}

impl AgentRoots {
    /// Whether `path` (resolved, or a name in a resolved folder) is one of
    /// the folders or lies inside one.
    fn hold(&self, path: &Path) -> bool {
        self.roots.iter().chain(&self.own).any(|root| path.starts_with(root))
    }

    /// Why an agent held to `held` never changes `path`: outside every
    /// folder it is allowed, or (`itself`: what is moved, replaced or
    /// deleted) one of those folders itself, or one that holds it.
    fn outside(held: Option<&AgentRoots>, path: &Path, itself: bool) -> Option<String> {
        let held = held?;
        if !held.hold(path) {
            return Some(format!("it {OUTSIDE_ALLOWED}"));
        }
        let is_one = itself && held.roots.iter().chain(&held.own).any(|root| root == path || root.starts_with(path));
        is_one.then(|| "it is a folder this thread was allowed, or holds one: only what is inside is moved or deleted".to_owned())
    }
}

fn failure(err: &WriteError) -> FileWriteFailure {
    let (kind, expected_offset, most) = match err {
        WriteError::Refused(_) => (FileWriteErrorKind::Refused, None, None),
        WriteError::NoStage => (FileWriteErrorKind::NoStage, None, None),
        WriteError::BadOffset { expected } => (FileWriteErrorKind::BadOffset, Some(*expected), None),
        WriteError::TooLarge { most } => (FileWriteErrorKind::TooLarge, None, Some(*most)),
        WriteError::TooManyStages { most } => (FileWriteErrorKind::TooManyStages, None, Some(*most as u64)),
        WriteError::SnapshotTooLarge { most, .. } => (FileWriteErrorKind::SnapshotTooLarge, None, Some(*most)),
        WriteError::StageChanged => (FileWriteErrorKind::StageChanged, None, None),
        WriteError::HashMismatch { .. } => (FileWriteErrorKind::HashMismatch, None, None),
        WriteError::NoSnapshot(_) => (FileWriteErrorKind::NoSnapshot, None, None),
        WriteError::Io(_) => (FileWriteErrorKind::Io, None, None),
    };
    FileWriteFailure { kind, message: err.to_string(), expected_offset, most }
}

/// Makes a folder only the node's user may enter, or makes one there so.
fn private_dir(path: &Path) -> std::io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let meta = std::fs::symlink_metadata(path)?;
        if !meta.is_dir() {
            return Err(std::io::Error::other(format!("{} is not a folder", path.display())));
        }
        if meta.permissions().mode() & 0o777 != 0o700 {
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))?;
        }
    }
    Ok(())
}

/// The folder a thread was given of its own, resolved, when it is there and
/// is one folder straight inside the node's `threads` (never a link to
/// another thread's).
fn own_folder(data: &Path, thread: &str) -> Option<PathBuf> {
    if thread.is_empty() || thread.contains(['/', '\\']) || thread == "." || thread == ".." {
        return None;
    }
    let threads = std::fs::canonicalize(data.join("threads")).ok()?;
    let own = std::fs::canonicalize(threads.join(thread)).ok()?;
    (own.parent() == Some(threads.as_path()) && own.file_name() == Some(std::ffi::OsStr::new(thread)) && own.is_dir()).then_some(own)
}

/// Why a caller is told nothing of a file, whatever is there
/// ([`FileWriteState::told_target`]).
const TOLD_NOTHING: &str = "is not in a folder whose files may be told of here";

/// Where `path` lies: its folder as it really is, links followed, as far as
/// it is there, and the rest as named. None where that is not known: a link
/// on the way that leads nowhere (what it names is not there, which is not
/// said), or a `..` past what is there.
fn place_of(path: &Path) -> Option<PathBuf> {
    let name = path.file_name()?;
    let mut at = path.parent()?;
    let mut rest = vec![name];
    loop {
        if let Ok(real) = std::fs::canonicalize(at) {
            return Some(rest.iter().rev().fold(real, |path, part| path.join(part)));
        }
        if at.symlink_metadata().is_ok_and(|is| is.file_type().is_symlink()) {
            return None;
        }
        // (None for a `..`.)
        rest.push(at.file_name()?);
        at = at.parent()?;
    }
}

/// `path` as it is when absolute or under the home folder (`~`), else in `folder`.
fn in_folder(path: &str, folder: &Path) -> String {
    let path = path.trim();
    let path = path.strip_prefix("file://").unwrap_or(path);
    if path.starts_with('/') || path.starts_with('~') || path.starts_with('\\') || path.as_bytes().get(1) == Some(&b':') {
        return path.to_owned();
    }
    folder.join(path.strip_prefix("./").unwrap_or(path)).to_string_lossy().into_owned()
}

/// The state for the node whose data folder is `data`, made the first time
/// it is wanted. `None` when its history folder cannot be made.
pub fn state_of(data: &Path) -> Option<Arc<FileWriteState>> {
    static STATES: OnceLock<Mutex<HashMap<PathBuf, Arc<FileWriteState>>>> = OnceLock::new();
    let mut states = STATES.get_or_init(Default::default).lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(state) = states.get(data) {
        return Some(state.clone());
    }
    match FileWriteState::open(data) {
        Ok(state) => {
            let state = Arc::new(state);
            states.insert(data.to_path_buf(), state.clone());
            Some(state)
        }
        Err(err) => {
            tracing::warn!(error = %err, "the node's history of saved files could not be made: saves are refused");
            None
        }
    }
}

/// When the node starts: the saves a node from before left beside their
/// files are swept, then idle saves are dropped every few minutes, on a
/// thread of their own (never on the line of orders).
pub fn start(data: &Path) {
    let data = data.to_path_buf();
    let spawned = std::thread::Builder::new().name("pill-file-write".into()).spawn(move || {
        let Some(state) = state_of(&data) else { return };
        if state.started.swap(true, Ordering::AcqRel) {
            return;
        }
        let swept = state.sweep_orphans(ORPHAN_GRACE);
        if swept > 0 {
            tracing::info!(swept, "saves a node from before left beside their files were removed");
        }
        loop {
            std::thread::sleep(PRUNE_EVERY);
            let pruned = state.prune_idle(STAGE_IDLE);
            if pruned > 0 {
                tracing::info!(pruned, "saves left idle were dropped");
            }
        }
    });
    if let Err(err) = spawned {
        tracing::warn!(error = %err, "the sweep of saves given up could not start");
    }
}

/// Take a frame that saves a file; any other comes back.
pub fn take(node: &Arc<Node>, frame: HubFrame) -> Option<HubFrame> {
    let id = match &frame {
        HubFrame::FileStat(order) => Some(order.id.clone()),
        HubFrame::FileStage(order) => Some(order.id.clone()),
        HubFrame::FileCommit(order) => Some(order.id.clone()),
        HubFrame::FileHistory(order) => Some(order.id.clone()),
        HubFrame::FileRestore(order) => Some(order.id.clone()),
        HubFrame::FileAbortStages(order) => Some(order.id.clone()),
        HubFrame::FileEdit(order) => Some(order.id.clone()),
        HubFrame::FileMkdir(order) => Some(order.id.clone()),
        HubFrame::FileMove(order) => Some(order.id.clone()),
        HubFrame::FileDelete(order) => Some(order.id.clone()),
        _ => None,
    };
    let Some(id) = id else { return Some(frame) };
    // Held to the sealed-folder ceiling as Files' reads are: on Windows no
    // save until the NTFS walker has passed live (W1c).
    if let Err(why) = crate::files::sealed_ceiling() {
        node.link.send(refusal_because(&frame, &id, FileWriteFailure { kind: FileWriteErrorKind::Refused, message: why, ..FileWriteFailure::default() }));
        return None;
    }
    let node = node.clone();
    tokio::spawn(async move {
        let data = node.shared.config.data.clone();
        let key_file = node.shared.config.key_file.clone();
        let refused = refusal(&frame, &id);
        let answered = tokio::task::spawn_blocking(move || {
            let state = state_of(&data)?;
            state.hold_key_file(key_file.as_deref());
            state.answer(&frame).map(|answer| (answer, state))
        })
        .await;
        let (answer, state) = match answered {
            Ok(Some((answer, state))) => (answer, Some(state)),
            _ => (refused, None),
        };
        // A version put aside: the history is held to its budget once the
        // save is answered, never before.
        let wrote = matches!(
            &answer,
            NodeFrame::FileCommitResult(FileCommitResult { outcome: Some(_), .. })
                | NodeFrame::FileRestoreResult(FileRestoreResult { outcome: Some(_), .. })
                | NodeFrame::FileEditResult(FileEditResult { reply: Some(_), .. })
                | NodeFrame::FileMoveResult(FileMoveResult { reply: Some(FileMoveReply { snapshot_id: Some(_), .. }), .. })
                | NodeFrame::FileDeleteResult(FileDeleteResult { reply: Some(FileDeleteReply { snapshot_id: Some(_), .. }), .. })
        );
        node.link.send(answer);
        if let (true, Some(state)) = (wrote, state) {
            state.trim_soon();
        }
    });
    None
}

/// The answer to an order the node could not do at all.
fn refusal(frame: &HubFrame, id: &str) -> NodeFrame {
    refusal_because(frame, id, FileWriteFailure { kind: FileWriteErrorKind::Io, message: "this machine could not save the file: its history folder could not be made".into(), ..FileWriteFailure::default() })
}

/// The answer to an order refused for `failure`.
fn refusal_because(frame: &HubFrame, id: &str, failure: FileWriteFailure) -> NodeFrame {
    let error = Some(failure);
    let id = id.to_owned();
    match frame {
        HubFrame::FileStat(_) => NodeFrame::FileStatResult(FileStatResult { id, reply: None, error }),
        HubFrame::FileStage(_) => NodeFrame::FileStageResult(FileStageResult { id, reply: None, error }),
        HubFrame::FileCommit(_) => NodeFrame::FileCommitResult(FileCommitResult { id, outcome: None, error }),
        HubFrame::FileHistory(_) => NodeFrame::FileHistoryResult(FileHistoryResult { id, reply: None, error }),
        HubFrame::FileRestore(_) => NodeFrame::FileRestoreResult(FileRestoreResult { id, outcome: None, error }),
        HubFrame::FileEdit(_) => NodeFrame::FileEditResult(FileEditResult { id, reply: None, error }),
        HubFrame::FileMkdir(_) => NodeFrame::FileMkdirResult(FileMkdirResult { id, reply: None, error }),
        HubFrame::FileMove(_) => NodeFrame::FileMoveResult(FileMoveResult { id, reply: None, error }),
        HubFrame::FileDelete(_) => NodeFrame::FileDeleteResult(FileDeleteResult { id, reply: None, error }),
        _ => NodeFrame::FileStagesAborted(FileStagesAborted { id, aborted: 0, error }),
    }
}

/// A resolved `path` inside this machine's own home, as `~/...`: none
/// elsewhere, or with no home.
fn under_own_home(path: &Path) -> Option<String> {
    let home = std::fs::canonicalize(pill_files::expand("~")).ok()?;
    let rest = path.strip_prefix(home).ok()?;
    Some(format!("~/{}", rest.to_string_lossy()))
}

/// Why a save into the hub's Agent-Managed folder is refused.
const HUB_AGENT_KEYS_UNWRITABLE: &str = "the hub keeps its projects' server keys there, and they are never written through Pill";

#[cfg(test)]
mod tests {
    use super::*;
    use pill_proto::node_files::{FileCommitArgs, FileCommitOutcome, FileHistoryArgs, FileRestoreArgs, FileStageArgs, FileStatArgs};
    use pill_proto::ThreadId;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pill-node-fw-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::canonicalize(dir).unwrap()
    }

    fn text(path: &Path) -> String {
        path.to_string_lossy().into_owned()
    }

    fn b64(bytes: &[u8]) -> String {
        base64::engine::general_purpose::STANDARD.encode(bytes)
    }

    const THREAD: &str = "thr_01JD0000000000000000000001";

    /// Stages `body` in one chunk as `actor` under `authority`: its token.
    fn stage(state: &FileWriteState, authority: &WriteAuthority, actor: &str, path: &str, body: &[u8]) -> Result<String, FileWriteFailure> {
        let order = FileStageOrder { id: "s".into(), actor: actor.into(), authority: authority.clone(), args: FileStageArgs { path: path.into(), base64: b64(body), last: true, ..FileStageArgs::default() } };
        let result = state.stage(&order);
        match (result.reply, result.error) {
            (Some(reply), None) => Ok(reply.token),
            (_, Some(err)) => Err(err),
            _ => panic!("neither"),
        }
    }

    fn commit(state: &FileWriteState, authority: &WriteAuthority, actor: &str, path: &str, token: &str, lease: u64) -> FileCommitResult {
        state.commit(&FileCommitOrder { id: "c".into(), actor: actor.into(), authority: authority.clone(), lease_epoch: lease, args: FileCommitArgs { path: path.into(), token: token.into(), lease_epoch: u64::MAX, ..FileCommitArgs::default() } })
    }

    /// The history folder is the node's own (0700), outside every place;
    /// a member saves anywhere its user may but the node's own state and
    /// the paths never saved; an agent only inside its roots and its own
    /// folder.
    #[test]
    fn who_may_save_where() {
        let dir = scratch("authority");
        let data = dir.join("node");
        let work = dir.join("work");
        let other = dir.join("other");
        for folder in [data.join("threads").join(THREAD), work.clone(), other.clone(), work.join(".git").join("hooks")] {
            std::fs::create_dir_all(folder).unwrap();
        }
        let state = FileWriteState::with_budget(&data, 1 << 20).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(state.history_dir()).unwrap().permissions().mode() & 0o777, 0o700);
        }
        assert_eq!(state.history_dir(), data.join(HISTORY_FOLDER));
        let thread = ThreadId::parse(THREAD).unwrap();
        let agent = WriteAuthority::Scoped { roots: vec![text(&work)], thread: Some(thread) };
        let refused = |authority: &WriteAuthority, path: &Path| matches!(state.target_for(authority, &text(path)), Err(WriteError::Refused(_)));

        assert!(!refused(&WriteAuthority::Member, &other.join("a.xlsx")), "a member's own save");
        assert!(!refused(&agent, &work.join("a.xlsx")), "inside its roots");
        assert!(refused(&agent, &other.join("a.xlsx")), "readable, but not its to write");
        assert!(!refused(&agent, &data.join("threads").join(THREAD).join("out.docx")), "its own folder");
        assert_eq!(state.target_for(&agent, "out.docx").unwrap().path(), data.join("threads").join(THREAD).join("out.docx"));
        assert!(refused(&WriteAuthority::None, &work.join("a.xlsx")), "no authority writes nowhere");
        for authority in [&WriteAuthority::Member, &agent] {
            assert!(refused(authority, &work.join(".git").join("hooks").join("pre-commit")), "hooks");
            assert!(refused(authority, &work.join(".zshrc")), "a startup file");
            assert!(refused(authority, &work.join(".env")) || matches!(authority, WriteAuthority::Member), "a secret's name, for an agent");
            assert!(refused(authority, &state.history_dir().join("x")), "the history");
            assert!(refused(authority, &data.join("store.db")), "the node's state");
        }
        assert!(refused(&WriteAuthority::Member, &data.join("threads").join("x.txt")), "the threads folder itself");
        assert!(!refused(&WriteAuthority::Member, &data.join("threads").join(THREAD).join("x.txt")), "a member saves a thread's file");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An agent's write (`WriteAuthority::Agent`) goes anywhere the
    /// machine's user may, never through what no one saves, a secret's name,
    /// the node's state (its store, its history, `threads` itself) or an
    /// own folder of a thread it does not see; inside the own folder of one
    /// it sees, as that thread's own write would.
    #[test]
    fn an_agent_writes_anywhere_but_secrets_and_pills_own_state() {
        let dir = scratch("agent-authority");
        let data = dir.join("node");
        let work = dir.join("work");
        const OTHER: &str = "thr_01JD0000000000000000000002";
        for folder in [data.join("threads").join(THREAD), data.join("threads").join(OTHER), work.join(".git").join("hooks")] {
            std::fs::create_dir_all(folder).unwrap();
        }
        let state = FileWriteState::with_budget(&data, 1 << 20).unwrap();
        let agent = WriteAuthority::agent(vec![THREAD.to_owned()]);
        let refused = |path: &Path| matches!(state.target_for(&agent, &text(path)), Err(WriteError::Refused(_)));
        assert!(!refused(&work.join("anything.md")), "anywhere the user may");
        assert!(!refused(&data.join("threads").join(THREAD).join("out.md")), "the own folder of a thread it sees");
        assert!(refused(&data.join("threads").join(OTHER).join("out.md")), "never one it does not see");
        assert!(refused(&data.join("threads").join("x.md")), "never `threads` itself");
        assert!(refused(&data.join("store.db")), "never the node's store");
        assert!(refused(&state.history_dir().join("x")), "never the history");
        assert!(refused(&work.join(".git").join("hooks").join("pre-commit")), "never a hook");
        assert!(refused(&work.join(".zshrc")), "never a startup file");
        assert!(refused(&work.join(".env")) && refused(&work.join("deploy.pem")), "never a secret's name");
        assert!(!refused(&work.join(".env.example")), "a template is fine");
        assert!(matches!(state.target_for(&agent, "relative.md"), Err(WriteError::Refused(_))), "a full path, never a thread's folder");

        // Made, moved and deleted the same way.
        let allowed = vec![THREAD.to_owned()];
        let own = std::fs::canonicalize(data.join("threads").join(THREAD)).unwrap();
        let threads = std::fs::canonicalize(data.join("threads")).unwrap();
        assert_eq!(state.agent_refused(&allowed, &work.join("x"), true), None);
        assert_eq!(state.agent_refused(&allowed, &own.join("x"), true), None, "inside its own folder");
        assert!(state.agent_refused(&allowed, &own, true).is_some(), "never the own folder itself");
        assert_eq!(state.agent_refused(&allowed, &own, false), None, "a folder it lies in");
        assert!(state.agent_refused(&allowed, &threads.join(OTHER).join("x"), true).is_some());
        assert!(state.agent_refused(&allowed, &own.join(".ssh").join("id"), true).is_some(), "nothing below it that holds keys");
        assert!(state.agent_refused(&allowed, &data, true).is_some() && state.agent_refused(&allowed, &dir, true).is_some(), "never a folder holding the node's state");
        assert_eq!(state.agent_refused(&allowed, &dir, false), None, "a folder it lies in may hold it");
        assert!(state.agent_folder_refused(&allowed, &work.join(".config"), true).is_some(), "a folder that splits one never written");
        assert_eq!(state.agent_folder_refused(&allowed, &work.join("src"), true), None);

        // Never a folder holding what is never read (a home's Library's
        // Application Support holds Pill's own), nor a hub's data kept
        // beside the node's, moved whole or written into; a folder made
        // inside such a folder is fine (Seamless writes P1-2).
        let home = pill_files::expand("~");
        let support = home.join("Library").join("Application Support");
        assert!(state.agent_folder_refused(&allowed, &support, true).is_some(), "~/Library/Application Support holds Pill's own state");
        assert!(state.agent_holds_refused(&allowed, &support).is_some() && state.agent_holds_refused(&allowed, &home).is_some());
        assert_eq!(state.agent_refused(&allowed, &support, false), None, "a folder a made folder lies in");
        assert_eq!(state.agent_refused(&allowed, &support.join("MyApp"), true), None, "a harmless folder made inside it");
        assert_eq!(state.agent_refused(&allowed, &home.join(".config").join("myapp"), true), None);
        assert_eq!(state.agent_holds_refused(&allowed, &work.join("src")), None);
        let hub = dir.join("hub");
        std::fs::create_dir_all(hub.join("data")).unwrap();
        assert!(state.agent_folder_refused(&allowed, &hub, true).is_some(), "a hub's data kept beside the node's");
        assert!(state.agent_holds_refused(&allowed, &hub.join("data")).is_some());
        assert!(state.agent_refused(&allowed, &hub.join("data").join("x"), true).is_some());
        assert!(refused(&hub.join("record.db")), "never written into a hub's data");
        assert!(state.agent_holds_refused(&allowed, &dir).is_some(), "a folder above the node's and the hub's data");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The homes a node keeps for a thread's harnesses in its own folder
    /// (`.pill-overlays`, a sign-in linked in them) are never moved or
    /// deleted by an agent that sees the thread, whole or in part, nor
    /// written into, by any name for them: another case, or on Windows the
    /// 8.3 one (`PILL-O~1`).
    #[test]
    fn a_threads_harnesses_homes_are_never_moved_or_deleted_by_an_agent() {
        use pill_proto::node_files::{FileDeleteArgs, FileMoveArgs};
        let dir = scratch("overlays-orders");
        let data = dir.join("node");
        let own = data.join("threads").join(THREAD);
        let overlays = own.join(crate::harness_tools::HUB_OVERLAYS);
        let token = Path::new("gemini-home").join("acp_token.json");
        std::fs::create_dir_all(overlays.join("gemini-home")).unwrap();
        std::fs::create_dir_all(overlays.join("empty")).unwrap();
        std::fs::write(overlays.join(&token), "a made-up sign-in").unwrap();
        std::fs::write(own.join("notes.md"), "notes").unwrap();
        let state = FileWriteState::with_budget(&data, 1 << 20).unwrap();
        let agent = WriteAuthority::agent(vec![THREAD.to_owned()]);
        let moved = |from: &Path, to: &Path| state.move_entry(&FileMoveOrder { id: "v".into(), actor: "thread:t".into(), authority: agent.clone(), args: FileMoveArgs { from: text(from), to: text(to), ..FileMoveArgs::default() } });
        let deleted = |path: &Path| state.delete(&FileDeleteOrder { id: "d".into(), actor: "thread:t".into(), authority: agent.clone(), args: FileDeleteArgs { path: text(path), ..FileDeleteArgs::default() } });
        let short = short_name(&overlays);
        if cfg!(windows) && short.is_none() {
            eprintln!("SKIPPED (no 8.3 names on this drive): {}", overlays.display());
        }
        // Another case is another folder, not there, where names keep theirs.
        let shouted = Some(own.join(".PILL-Overlays")).filter(|shouted| shouted.exists());
        for homes in [Some(overlays.clone()), shouted, short].into_iter().flatten() {
            for (from, to) in [(homes.clone(), own.join("mine")), (homes.join(&token), own.join("mine.json")), (homes.join("empty"), own.join("mine")), (own.join("notes.md"), homes.join("notes.md"))] {
                let error = moved(&from, &to).error.unwrap_or_else(|| panic!("moved {} to {}", from.display(), to.display()));
                assert!(error.kind == FileWriteErrorKind::Refused && error.message.contains("keys or logins"), "{}: {}", from.display(), error.message);
            }
            for path in [homes.clone(), homes.join(&token), homes.join("empty")] {
                let error = deleted(&path).error.unwrap_or_else(|| panic!("deleted {}", path.display()));
                assert!(error.kind == FileWriteErrorKind::Refused && error.message.contains("keys or logins"), "{}: {}", path.display(), error.message);
            }
        }
        assert_eq!(std::fs::read_to_string(overlays.join(&token)).unwrap(), "a made-up sign-in");
        assert!(overlays.join("empty").is_dir() && !own.join("mine").exists() && !own.join("mine.json").exists() && !overlays.join("notes.md").exists());
        // The rest of the thread's folder is the agent's as before.
        assert!(moved(&own.join("notes.md"), &own.join("renamed.md")).reply.is_some());
        assert!(deleted(&own.join("renamed.md")).reply.is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `path` with its last part's 8.3 name, where the drive keeps them:
    /// Windows' alone.
    #[cfg(not(windows))]
    fn short_name(_path: &Path) -> Option<PathBuf> {
        None
    }

    #[cfg(windows)]
    fn short_name(path: &Path) -> Option<PathBuf> {
        use std::os::windows::ffi::{OsStrExt, OsStringExt};
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetShortPathNameW(long: *const u16, short: *mut u16, room: u32) -> u32;
        }
        let long: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        let mut short = vec![0u16; 1024];
        // SAFETY: a NUL-ended path, and a buffer of the length said.
        let len = unsafe { GetShortPathNameW(long.as_ptr(), short.as_mut_ptr(), short.len() as u32) } as usize;
        assert!(len > 0 && len < short.len(), "{}: {}", path.display(), std::io::Error::last_os_error());
        let short = PathBuf::from(std::ffi::OsString::from_wide(&short[..len]));
        let name = short.file_name().unwrap();
        (!name.eq_ignore_ascii_case(path.file_name().unwrap())).then(|| path.with_file_name(name))
    }

    /// Edit, mkdir, move and delete answer under their ids, held to the
    /// agent's authority alone: an order naming any other writes nothing.
    #[test]
    fn edits_folders_moves_and_deletes_are_an_agents_alone_and_keep_what_they_replace() {
        use pill_proto::node_files::{EntryKind, FileDeleteArgs, FileEditArgs, FileMkdirArgs, FileMoveArgs};
        let dir = scratch("agent-orders");
        let data = dir.join("node");
        let work = dir.join("work");
        std::fs::create_dir_all(&work).unwrap();
        let work = std::fs::canonicalize(work).unwrap();
        let state = FileWriteState::with_budget(&data, 1 << 20).unwrap();
        let agent = WriteAuthority::agent(Vec::new());
        let actor = "thread:t";
        let file = work.join("notes.md");
        std::fs::write(&file, "draft\n").unwrap();

        let edit = |authority: &WriteAuthority, old: &str, new: &str| state.edit(&FileEditOrder { id: "e".into(), actor: actor.into(), authority: authority.clone(), lease_epoch: 3, args: FileEditArgs { path: text(&file), old_text: old.into(), new_text: new.into(), ..FileEditArgs::default() } });
        let refused = edit(&WriteAuthority::Member, "draft", "final");
        assert_eq!(refused.error.map(|e| e.kind), Some(FileWriteErrorKind::Refused), "a member's authority is no agent's");
        let done = edit(&agent, "draft", "final").reply.expect("edited");
        assert_eq!((done.replacements, done.lease_epoch), (1, 3));
        assert!(done.snapshot_id.is_some());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "final\n");

        let made = state.mkdir(&FileMkdirOrder { id: "m".into(), actor: actor.into(), authority: agent.clone(), args: FileMkdirArgs { path: text(&work.join("a").join("b")), parents: true } });
        assert!(made.reply.expect("made").created);
        let moved = state.move_entry(&FileMoveOrder { id: "v".into(), actor: actor.into(), authority: agent.clone(), args: FileMoveArgs { from: text(&file), to: text(&work.join("a").join("b").join("notes.md")), ..FileMoveArgs::default() } });
        let moved = moved.reply.expect("moved");
        assert_eq!(moved.kind, EntryKind::File);
        let gone = state.delete(&FileDeleteOrder { id: "d".into(), actor: actor.into(), authority: agent.clone(), args: FileDeleteArgs { path: moved.to.clone(), ..FileDeleteArgs::default() } });
        let gone = gone.reply.expect("deleted");
        assert!(gone.snapshot_id.is_some() && !Path::new(&moved.to).exists());
        let not_empty = state.delete(&FileDeleteOrder { id: "d2".into(), actor: actor.into(), authority: agent.clone(), args: FileDeleteArgs { path: text(&work.join("a")), ..FileDeleteArgs::default() } });
        assert!(not_empty.error.expect("refused").message.contains("not empty"));
        let none = state.mkdir(&FileMkdirOrder { id: "m2".into(), actor: actor.into(), authority: WriteAuthority::None, args: FileMkdirArgs { path: text(&work.join("c")), parents: true } });
        assert!(none.error.is_some() && !work.join("c").exists());
        // The node's own state, by any of them.
        let state_dir = state.mkdir(&FileMkdirOrder { id: "m3".into(), actor: actor.into(), authority: agent.clone(), args: FileMkdirArgs { path: text(&data.join("threads").join("x")), parents: true } });
        assert!(state_dir.error.is_some());
        // Each answers under its own id through `answer`.
        let answered = state.answer(&HubFrame::FileMkdir(FileMkdirOrder { id: "m4".into(), actor: actor.into(), authority: agent.clone(), args: FileMkdirArgs { path: text(&work.join("d")), parents: true } }));
        assert!(matches!(answered, Some(NodeFrame::FileMkdirResult(FileMkdirResult { ref id, reply: Some(_), .. })) if id == "m4"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A home's toolchain folder is never moved, from or to, where the home
    /// is none by its path (`/srv/homes/ana`): named under `~`, by its full
    /// path, or through a link to the home. `HOME` is the whole process's,
    /// so this runs itself again as a child with its own.
    #[cfg(unix)]
    #[test]
    fn a_homes_toolchain_folder_never_moves_wherever_the_home_is() {
        use pill_proto::node_files::FileMoveArgs;
        const DIR: &str = "PILL_TEST_FOLDER_MOVE_DIR";
        const NAME: &str = "file_write::tests::a_homes_toolchain_folder_never_moves_wherever_the_home_is";
        let Some(dir) = std::env::var_os(DIR).map(PathBuf::from) else {
            let dir = scratch("home-elsewhere");
            let home = dir.join("homes").join("ana");
            std::fs::create_dir_all(&home).unwrap();
            // `HOME` names the home through a link, as `/home` is one to `/var/home`.
            std::os::unix::fs::symlink(dir.join("homes"), dir.join("linked")).unwrap();
            let out = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", NAME, "--nocapture"])
                .env(DIR, &dir)
                .env("HOME", dir.join("linked").join("ana"))
                .output()
                .unwrap();
            let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
            assert!(out.status.success() && said.contains("1 passed"), "{said}");
            let _ = std::fs::remove_dir_all(&dir);
            return;
        };
        let home = dir.join("homes").join("ana");
        let state = FileWriteState::with_budget(&dir.join("node"), 1 << 20).unwrap();
        let mv = |from: &str, to: &str| {
            state.move_entry(&FileMoveOrder {
                id: "v".into(),
                actor: "thread:t".into(),
                authority: WriteAuthority::agent(Vec::new()),
                args: FileMoveArgs { from: from.into(), to: to.into(), create_parents: true, ..FileMoveArgs::default() },
            })
        };
        std::fs::create_dir_all(home.join("c2").join("bin")).unwrap();
        for folder in [".cargo", "go", ".bun", ".deno", ".volta", ".pyenv"] {
            let real = home.join(folder);
            std::fs::create_dir_all(real.join("bin")).unwrap();
            assert_eq!(folder_move_refused(&text(&real)), None, "no home by its path, or this proves nothing");
            for named in [format!("~/{folder}"), text(&real), text(&dir.join("linked").join("ana").join(folder))] {
                let why = mv(&named, "~/made/away").error.expect("moved away").message;
                assert!(why.contains("PATH"), "{named}: {why}");
                assert!(real.join("bin").is_dir() && !home.join("made").exists(), "{named}: nothing made or moved");
            }
            std::fs::remove_dir_all(&real).unwrap();
            for named in [format!("~/{folder}"), text(&real), text(&dir.join("linked").join("ana").join(folder))] {
                let why = mv("~/c2", &named).error.expect("moved there").message;
                assert!(why.contains("PATH"), "{named}: {why}");
                assert!(home.join("c2").join("bin").is_dir() && !real.exists(), "{named}: nothing moved");
            }
        }
        // A project's own is its own, and so is a folder of another name.
        std::fs::create_dir_all(home.join("app").join("go")).unwrap();
        assert!(mv("~/app/go", "~/app/go2").reply.is_some());
        assert!(mv("~/c2", "~/c3").reply.is_some());
    }

    /// The hub's Agent-Managed folder is never saved into, by a member or
    /// an agent whose roots hold it: a hub kept anywhere (as a custom
    /// `PILL_HUB_DATA` is, known by its record), its public key too, by
    /// path, by a link, and its folder named in another case.
    #[test]
    fn what_no_one_reads_is_not_told_of_either() {
        let dir = scratch("told");
        let (data, hub, work, other) = (dir.join("pill").join("node"), dir.join("pill").join("hub"), dir.join("work"), dir.join("other"));
        const OTHER: &str = "thr_01JD0000000000000000000002";
        let project = hub.join("agent_managed").join("prj_01JD0000000000000000000001");
        for folder in [&data.join("threads").join(THREAD), &data.join("threads").join(OTHER), &data.join("integrations"), &data.join("homes").join("codex"), &project, &work.join(".git").join("hooks"), &other] {
            std::fs::create_dir_all(folder).unwrap();
        }
        let state = FileWriteState::with_budget(&data, 1 << 20).unwrap();
        let node_key = dir.join("node.key");
        state.hold_key_file(Some(&node_key));
        let walled = [
            data.join("store.db"),
            data.join("homes").join("codex").join("auth.json"),
            data.join("threads").join("loose.txt"),
            data.join("integrations").join("host-proof"),
            hub.join("record.db"),
            hub.join("master.key"),
            project.join("id_ed25519"),
        ];
        for path in walled.iter().chain([&node_key, &work.join("a.txt"), &work.join(".env"), &work.join(".git/hooks/pre-commit"), &work.join(".zshrc"), &other.join("b.txt"), &data.join("threads").join(OTHER).join("x.md"), &data.join("threads").join(THREAD).join("mine.md")]) {
            std::fs::write(path, "kept").unwrap();
        }
        let agent = WriteAuthority::agent(vec![THREAD.to_owned()]);
        let scoped = WriteAuthority::Scoped { roots: vec![text(&work)], thread: Some(ThreadId::parse(THREAD).unwrap()) };
        let told = |authority: &WriteAuthority, path: &str| {
            let stat = state.stat(&FileStatOrder { id: "s".into(), authority: authority.clone(), args: FileStatArgs { path: path.into(), ..FileStatArgs::default() } });
            let history = state.history(&FileHistoryOrder { id: "h".into(), authority: authority.clone(), args: FileHistoryArgs { path: path.into(), ..FileHistoryArgs::default() } });
            assert_eq!(stat.reply.is_some(), history.reply.is_some(), "{path}: {stat:?} {history:?}");
            if stat.reply.is_none() {
                // Refused alike, there or not: never what the system says.
                assert_eq!(stat.error.map(|err| err.kind), Some(FileWriteErrorKind::Refused), "{path}");
            }
            stat.reply.map(|reply| reply.writable)
        };
        for authority in [&WriteAuthority::Member, &agent, &scoped, &WriteAuthority::None] {
            for path in &walled {
                for named in [text(path), format!("file://{}", path.display()), format!(" {} ", path.display())] {
                    assert_eq!(told(authority, &named), None, "{authority:?}: {named}");
                }
            }
            assert_eq!(told(authority, &text(&hub.join("not-there"))), None, "{authority:?}: not even that it is not there");
        }
        // As before, what each may be told of: the member's any other file,
        // an agent's too; a thread's where it works alone, and there what it
        // may not write for its name.
        assert_eq!(told(&WriteAuthority::Member, &text(&other.join("b.txt"))), Some(true));
        assert_eq!(told(&agent, &text(&other.join("b.txt"))), Some(true));
        assert_eq!(told(&agent, &text(&work.join(".env"))), Some(false));
        assert_eq!(told(&agent, &text(&data.join("threads").join(OTHER).join("x.md"))), None);
        assert_eq!(told(&scoped, &text(&work.join("a.txt"))), Some(true));
        assert_eq!(told(&scoped, &text(&work.join("not-yet.txt"))), Some(true));
        assert_eq!(told(&scoped, "mine.md"), Some(true));
        assert_eq!(told(&scoped, &text(&work.join(".env"))), Some(false));
        assert_eq!(told(&scoped, &text(&work.join(".zshrc"))), Some(false));
        assert_eq!(told(&scoped, &text(&work.join(".git/hooks/pre-commit"))), None, "never read by this way, as before");
        assert_eq!(told(&scoped, &text(&other.join("b.txt"))), None, "outside its roots");
        assert_eq!(told(&WriteAuthority::None, &text(&work.join("a.txt"))), None, "no one asks");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Where a caller is told of no file, it is told nothing: the same words
    /// for a file, a folder, a link or nothing there, in a folder that is
    /// there or not, by its own path or by a link of the caller's own.
    #[cfg(unix)]
    #[test]
    fn a_refusal_says_nothing_of_what_is_there() {
        use std::os::unix::fs::symlink;
        let dir = scratch("oracle");
        let (data, hub, work, other) = (dir.join("pill").join("node"), dir.join("pill").join("hub"), dir.join("work"), dir.join("other"));
        for folder in [&data.join("threads").join(THREAD), &data.join("homes"), &hub.join("files").join("deep"), &work.join("sub"), &other.join("deep")] {
            std::fs::create_dir_all(folder).unwrap();
        }
        let state = FileWriteState::with_budget(&data, 1 << 20).unwrap();
        let node_key = dir.join("keys").join("node.key");
        std::fs::create_dir_all(node_key.parent().unwrap()).unwrap();
        state.hold_key_file(Some(&node_key));
        for place in [&hub, &hub.join("files"), &data, &data.join("homes"), &other, &work] {
            std::fs::write(place.join("file.txt"), "there").unwrap();
            symlink(place.join("file.txt"), place.join("link")).unwrap();
            symlink(place.join("gone"), place.join("dangling")).unwrap();
        }
        // The caller's own links to what it is told nothing of.
        for (name, to) in [("to-hub", hub.join("files")), ("to-other", other.clone()), ("to-gone-hub", hub.join("gone")), ("to-gone-other", other.join("gone"))] {
            symlink(to, work.join(name)).unwrap();
        }
        // Another thread's folder, which it sees.
        const SEEN: &str = "thr_01JD0000000000000000000002";
        let seen = data.join("threads").join(SEEN);
        std::fs::create_dir_all(seen.join("deep")).unwrap();
        std::fs::create_dir_all(seen.join("given").join("deep")).unwrap();
        for place in [&seen, &seen.join("given")] {
            std::fs::write(place.join("file.txt"), "there").unwrap();
            symlink(place.join("file.txt"), place.join("link")).unwrap();
            symlink(place.join("gone"), place.join("dangling")).unwrap();
        }
        let agent = WriteAuthority::agent(vec![THREAD.to_owned()]);
        let to = |root: &Path| WriteAuthority::Agent { allowed_threads: vec![THREAD.to_owned(), SEEN.to_owned()], roots: Some(vec![text(root)]), thread: Some(ThreadId::parse(THREAD).unwrap()) };
        let (held, given) = (to(&work), to(&seen.join("given")));
        let scoped = WriteAuthority::Scoped { roots: vec![text(&work)], thread: Some(ThreadId::parse(THREAD).unwrap()) };
        let said = |authority: &WriteAuthority, path: &str| {
            let stat = state.stat(&FileStatOrder { id: "s".into(), authority: authority.clone(), args: FileStatArgs { path: path.into(), ..FileStatArgs::default() } });
            let history = state.history(&FileHistoryOrder { id: "h".into(), authority: authority.clone(), args: FileHistoryArgs { path: path.into(), ..FileHistoryArgs::default() } });
            let (stat, history) = (stat.error.map(|err| (err.kind, err.message)), history.error.map(|err| (err.kind, err.message)));
            assert_eq!(stat, history, "{path}");
            stat
        };
        let nothing = |authority: &WriteAuthority, path: &str| Some((FileWriteErrorKind::Refused, format!("{path} {}", if *authority == held { OUTSIDE_ALLOWED } else { TOLD_NOTHING })));
        let shapes = ["file.txt", "link", "dangling", "gone", "deep", "deep/gone", "gone/gone", "file.txt/x", "link/x", "dangling/x", "gone/../file.txt"];
        for authority in [&WriteAuthority::Member, &agent, &held, &scoped, &WriteAuthority::None] {
            for place in [&hub, &hub.join("files"), &data, &data.join("homes"), &data.join("threads")] {
                for shape in shapes {
                    let path = format!("{}/{shape}", place.display());
                    assert_eq!(said(authority, &path), nothing(authority, &path), "{authority:?}");
                }
            }
            for there in [false, true] {
                if there {
                    std::fs::write(&node_key, "key").unwrap();
                } else {
                    let _ = std::fs::remove_file(&node_key);
                }
                assert_eq!(said(authority, &text(&node_key)), nothing(authority, &text(&node_key)), "{authority:?}: {there}");
            }
        }
        for authority in [&held, &scoped] {
            for shape in shapes {
                let path = format!("{}/{shape}", other.display());
                assert_eq!(said(authority, &path), nothing(authority, &path), "{authority:?}");
            }
            for by in ["to-hub", "to-other", "to-gone-hub", "to-gone-other"] {
                for shape in shapes {
                    let path = format!("{}/{by}/{shape}", work.display());
                    assert_eq!(said(authority, &path), nothing(authority, &path), "{authority:?}");
                }
            }
            // In the folder of another thread it sees, but is not given: alike.
            if *authority == held {
                for shape in shapes {
                    let path = format!("{}/{shape}", data.join("threads").join(SEEN).display());
                    assert_eq!(said(authority, &path), nothing(authority, &path));
                    let path = format!("{}/{shape}", data.join("threads").join(SEEN).join("given").display());
                    assert_eq!(said(&given, &path) == nothing(authority, &path), shape.contains("..") || shape == "dangling/x", "{path}: in one it is given it is told");
                }
            }
            // In its own folder it is told what is there, and what is not.
            assert_eq!(said(authority, &text(&work.join("file.txt"))), None);
            assert_eq!(said(authority, &text(&work.join("sub").join("new.txt"))), None);
            for (shape, says) in [("link", "is a link"), ("sub", "is not a file"), ("gone/x", "No such file")] {
                assert!(said(authority, &text(&work.join(shape))).is_some_and(|(_, why)| why.contains(says)), "{shape}");
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// No one saves in a hub's data on this machine: not a member, nor a
    /// thread or an agent given a folder in it.
    #[test]
    fn nothing_is_saved_in_a_hubs_data() {
        let dir = scratch("hub-data");
        let (data, hub) = (dir.join("pill").join("node"), dir.join("pill").join("hub"));
        let given = hub.join("given");
        for folder in [&data.join("threads").join(THREAD), &given] {
            std::fs::create_dir_all(folder).unwrap();
        }
        std::fs::write(given.join("a.txt"), "a").unwrap();
        let state = FileWriteState::with_budget(&data, 1 << 20).unwrap();
        let thread = ThreadId::parse(THREAD).unwrap();
        let scoped = WriteAuthority::Scoped { roots: vec![text(&given)], thread: Some(thread.clone()) };
        let held = WriteAuthority::Agent { allowed_threads: vec![THREAD.to_owned()], roots: Some(vec![text(&given)]), thread: Some(thread) };
        for authority in [&WriteAuthority::Member, &scoped, &held, &WriteAuthority::agent(Vec::new())] {
            for path in [given.join("a.txt"), given.join("new.txt"), hub.join("config.toml")] {
                assert!(matches!(state.target_for(authority, &text(&path)), Err(WriteError::Refused(_))), "{authority:?}: {}", path.display());
            }
        }
        // The thread's own folder is its own all the same.
        for authority in [&WriteAuthority::Member, &scoped, &held] {
            assert!(state.target_for(authority, &text(&data.join("threads").join(THREAD).join("a.txt"))).is_ok(), "{authority:?}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A hard link to a file deeper in Pill's data is no way to it: a kept
    /// secret, a harness's sign-in, a version kept, another thread's file, a
    /// sign-in in a thread's own harness's home. What a package store or a
    /// clone links two projects to is an ordinary file.
    #[cfg(unix)]
    #[test]
    fn a_hard_link_is_no_way_to_a_file_deeper_in_pills_data() {
        use pill_proto::node_files::FileDeleteArgs;
        const OTHER: &str = "thr_01JD0000000000000000000002";
        let dir = scratch("nested-links");
        let (data, work) = (dir.join("node"), dir.join("work"));
        std::fs::create_dir_all(&work).unwrap();
        let state = FileWriteState::with_budget(&data, 1 << 20).unwrap();
        let threads = data.join("threads");
        let made = |path: PathBuf| {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, format!("of {}", path.display())).unwrap();
            path
        };
        let pills = [
            data.join("integrations/secrets/acme/default.json"),
            data.join("integrations/profiles/acme/default/login.json"),
            data.join("homes/codex/auth.json"),
            state.history_dir().join("k").join("snapshots").join("1.bin"),
            threads.join(THREAD).join(pill_proto::node_files::THREAD_OVERLAYS).join("codex/auth.json"),
            threads.join(OTHER).join(pill_proto::node_files::THREAD_OVERLAYS).join("codex/auth.json"),
            data.join("codex-overlays").join(THREAD).join("codex-account/auth.json"),
            data.join("codex-overlays").join(OTHER).join("codex-account/auth.json"),
            data.join("muse-overlays").join(THREAD).join("muse/auth.json"),
            data.join("muse-overlays").join(OTHER).join("muse/auth.json"),
        ]
        .map(made);
        let others = made(threads.join(OTHER).join("notes/plan.md"));
        let shared = [threads.join(OTHER).join("node_modules/dep/index.js"), threads.join(OTHER).join("repo/.git/objects/ab/cdef"), threads.join(OTHER).join("target/debug/out"), dir.join("elsewhere/store.js"), threads.join(THREAD).join("mine.md")].map(made);
        let member = WriteAuthority::Member;
        let agent = WriteAuthority::agent(vec![THREAD.to_owned()]);
        let scoped = WriteAuthority::Scoped { roots: vec![text(&work)], thread: Some(ThreadId::parse(THREAD).unwrap()) };
        let mut n = 0;
        let mut told = |authority: &WriteAuthority, file: &Path| {
            n += 1;
            let link = work.join(format!("link-{n}"));
            std::fs::hard_link(file, &link).unwrap();
            let stat = state.stat(&FileStatOrder { id: "s".into(), authority: authority.clone(), args: FileStatArgs { path: text(&link), ..FileStatArgs::default() } }).reply.is_some();
            let saved = stage(&state, authority, "thread:t", &text(&link), b"mine").and_then(|token| commit(&state, authority, "thread:t", &text(&link), &token, 1).error.map_or(Ok(()), Err)).is_ok();
            state.abort_stages(&FileAbortStages { id: "a".into(), actor: "thread:t".into(), token: None });
            assert_eq!(stat, saved, "{authority:?}: {}", file.display());
            if !stat && matches!(authority, WriteAuthority::Agent { .. }) {
                let deleted = state.delete(&FileDeleteOrder { id: "d".into(), actor: "thread:t".into(), authority: authority.clone(), args: FileDeleteArgs { path: text(&link), ..FileDeleteArgs::default() } });
                assert!(deleted.reply.is_none() && link.exists(), "{}", file.display());
            }
            stat
        };
        for authority in [&member, &agent, &scoped] {
            for file in &pills {
                assert!(!told(authority, file), "{authority:?}: {}", file.display());
            }
            for file in &shared {
                assert!(told(authority, file), "{authority:?}: {}", file.display());
            }
            // A thread's file is another's to no thread, and the member's own.
            assert_eq!(told(authority, &others), *authority == member, "{authority:?}");
        }
        for file in pills.iter().chain(&shared).chain([&others]) {
            assert_eq!(std::fs::read_to_string(file).unwrap(), format!("of {}", file.display()));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A hard link in a folder that may be written is another name for the
    /// file, not another file: Pill's records and keys are not told of,
    /// changed, moved nor deleted by it, for anyone. An ordinary file with
    /// two names (a package store's) is as any other.
    #[cfg(unix)]
    #[test]
    fn a_hard_link_is_no_way_to_a_file_of_pills() {
        use pill_proto::node_files::{FileDeleteArgs, FileEditArgs, FileMoveArgs};
        let dir = scratch("hard-links");
        let (data, hub, work) = (dir.join("pill").join("node"), dir.join("pill").join("hub"), dir.join("work"));
        let project = hub.join("agent_managed").join("prj_01JD0000000000000000000001");
        for folder in [&data.join("integrations"), &project, &work] {
            std::fs::create_dir_all(folder).unwrap();
        }
        let state = FileWriteState::with_budget(&data, 1 << 20).unwrap();
        let node_key = dir.join("node.key");
        let secrets = [hub.join("record.db"), hub.join("master.key"), hub.join("local.key"), data.join("integrations").join("host-proof"), project.join("id_ed25519"), node_key.clone()];
        for (n, secret) in secrets.iter().enumerate() {
            std::fs::write(secret, format!("secret {n}")).unwrap();
        }
        state.hold_key_file(Some(&node_key));
        let member = WriteAuthority::Member;
        let agent = WriteAuthority::agent(Vec::new());
        for (n, secret) in secrets.iter().enumerate() {
            let link = work.join(format!("notes-{n}.txt"));
            std::fs::hard_link(secret, &link).unwrap();
            let (named, shown) = (text(&link), secret.display());
            for authority in [&member, &agent] {
                let stat = state.stat(&FileStatOrder { id: "s".into(), authority: authority.clone(), args: FileStatArgs { path: named.clone(), ..FileStatArgs::default() } });
                assert_eq!(stat.error.map(|err| err.kind), Some(FileWriteErrorKind::Refused), "{shown}: {:?}", stat.reply);
                let history = state.history(&FileHistoryOrder { id: "h".into(), authority: authority.clone(), args: FileHistoryArgs { path: named.clone(), ..FileHistoryArgs::default() } });
                assert_eq!(history.error.map(|err| err.kind), Some(FileWriteErrorKind::Refused), "{shown}");
                // (The hub's keys by their own check, before a byte is staged.)
                let saved = stage(&state, authority, "thread:t", &named, b"mine").and_then(|token| commit(&state, authority, "thread:t", &named, &token, 1).error.map_or(Ok(()), Err));
                assert_eq!(saved.map_err(|err| err.kind), Err(FileWriteErrorKind::Refused), "{shown}");
                state.abort_stages(&FileAbortStages { id: "a".into(), actor: "thread:t".into(), token: None });
            }
            let edited = state.edit(&FileEditOrder { id: "e".into(), actor: "thread:t".into(), authority: agent.clone(), lease_epoch: 1, args: FileEditArgs { path: named.clone(), old_text: "secret".into(), new_text: "x".into(), ..FileEditArgs::default() } });
            assert!(edited.reply.is_none(), "{shown}: {edited:?}");
            let deleted = state.delete(&FileDeleteOrder { id: "d".into(), actor: "thread:t".into(), authority: agent.clone(), args: FileDeleteArgs { path: named.clone(), ..FileDeleteArgs::default() } });
            assert!(deleted.reply.is_none(), "{shown}: {deleted:?}");
            let moved = |from: &Path, to: &Path| state.move_entry(&FileMoveOrder { id: "m".into(), actor: "thread:t".into(), authority: agent.clone(), args: FileMoveArgs { from: text(from), to: text(to), overwrite: true, ..FileMoveArgs::default() } });
            let plain = work.join("plain.txt");
            std::fs::write(&plain, "plain").unwrap();
            assert!(moved(&link, &work.join("elsewhere.txt")).reply.is_none(), "{shown}");
            assert!(moved(&plain, &link).reply.is_none(), "{shown}");
            assert_eq!((std::fs::read_to_string(secret).unwrap(), std::fs::read_to_string(&link).unwrap()), (format!("secret {n}"), format!("secret {n}")));
        }
        // Nothing of any was kept in the history to be put back from.
        let kept = |dir: &Path| std::fs::read_dir(dir).into_iter().flatten().flatten().flat_map(|file| std::fs::read_dir(file.path().join("snapshots")).into_iter().flatten().flatten()).count();
        assert_eq!(kept(state.history_dir()), 0);

        let (one, two) = (work.join("one.js"), work.join("two.js"));
        std::fs::write(&one, "let a").unwrap();
        std::fs::hard_link(&one, &two).unwrap();
        let edited = state.edit(&FileEditOrder { id: "e".into(), actor: "thread:t".into(), authority: agent.clone(), lease_epoch: 1, args: FileEditArgs { path: text(&one), old_text: "a".into(), new_text: "b".into(), ..FileEditArgs::default() } });
        assert!(edited.reply.is_some(), "{edited:?}");
        assert_eq!((std::fs::read_to_string(&one).unwrap().as_str(), std::fs::read_to_string(&two).unwrap().as_str()), ("let b", "let a"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_hubs_agent_managed_keys_are_never_saved() {
        let dir = scratch("hub-agent-keys");
        let data = dir.join("node");
        let hub = dir.join("srv").join("hub-data");
        let keys = hub.join("agent_managed").join("prj_01JD0000000000000000000001");
        std::fs::create_dir_all(data.join("threads").join(THREAD)).unwrap();
        std::fs::create_dir_all(&keys).unwrap();
        std::fs::write(hub.join("record.db"), "").unwrap();
        std::fs::write(keys.join("id_ed25519.pub"), "ssh-ed25519 AAAA").unwrap();
        let state = FileWriteState::with_budget(&data, 1 << 20).unwrap();
        let agent = WriteAuthority::Scoped { roots: vec![text(&dir)], thread: Some(ThreadId::parse(THREAD).unwrap()) };
        let refused = |authority: &WriteAuthority, path: &str| matches!(state.target_for(authority, path), Err(WriteError::Refused(why)) if why.contains("server keys"));
        for authority in [&WriteAuthority::Member, &agent] {
            assert!(refused(authority, &text(&keys.join("id_ed25519.pub"))), "its public key");
            assert!(refused(authority, &text(&keys.join("id_ed25519"))), "its private key");
            assert!(refused(authority, &format!("file://{}", text(&keys.join("id_ed25519.pub")))), "as a file:// address");
            assert!(refused(authority, &text(&hub.join("Agent_Managed").join("tunnels.json"))), "its folder named in another case");
            assert!(!refused(authority, &text(&hub.join("notes.txt"))), "beside it");
        }
        #[cfg(unix)]
        {
            let link = dir.join("srv").join("keys-link");
            std::os::unix::fs::symlink(&keys, &link).unwrap();
            assert!(refused(&agent, &text(&link.join("id_ed25519.pub"))), "through a linked folder");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A save end to end through the node's handlers: staged, committed
    /// under the hub's lease (never the arguments'), its history listed, a
    /// version put back; a lower lease is stale; a stat says the newest.
    #[test]
    fn a_save_is_staged_committed_listed_and_restored_under_the_hubs_lease() {
        let dir = scratch("save");
        let data = dir.join("node");
        let work = dir.join("work");
        std::fs::create_dir_all(&work).unwrap();
        let path = text(&work.join("plan.txt"));
        std::fs::write(&path, b"one").unwrap();
        let state = FileWriteState::with_budget(&data, 1 << 20).unwrap();
        let member = WriteAuthority::Member;

        let stat = state.stat(&FileStatOrder { id: "st".into(), authority: member.clone(), args: FileStatArgs { path: path.clone(), ..FileStatArgs::default() } });
        let seen = stat.reply.unwrap();
        assert!(seen.writable && seen.lease_epoch == Some(0) && seen.version.size == 3);

        let token = stage(&state, &member, "member:ana", &path, b"two").unwrap();
        let done = commit(&state, &member, "member:ana", &path, &token, 5);
        let Some(FileCommitOutcome::Committed { lease_epoch, snapshot_id: Some(first), .. }) = done.outcome else { panic!("{done:?}") };
        assert_eq!(lease_epoch, 5, "the hub's lease, not the u64::MAX the arguments named");
        assert_eq!(std::fs::read(&path).unwrap(), b"two");

        let token = stage(&state, &member, "member:ana", &path, b"old").unwrap();
        let stale = commit(&state, &member, "member:ana", &path, &token, 4);
        assert_eq!(stale.outcome, Some(FileCommitOutcome::StaleLease { current_epoch: 5 }));

        // Another caller's stage is not its to commit.
        let token = stage(&state, &member, "member:ana", &path, b"three").unwrap();
        let theirs = commit(&state, &member, "thread:x", &path, &token, 6);
        assert_eq!(theirs.error.map(|e| e.kind), Some(FileWriteErrorKind::NoStage));

        let history = state.history(&FileHistoryOrder { id: "h".into(), authority: member.clone(), args: FileHistoryArgs { path: path.clone(), ..FileHistoryArgs::default() } }).reply.unwrap();
        assert_eq!((history.entries.len(), history.lease_epoch), (1, 5));
        let restored = state.restore(&FileRestoreOrder { id: "r".into(), actor: "member:ana".into(), authority: member.clone(), lease_epoch: 6, args: FileRestoreArgs { path: path.clone(), snapshot_id: first, lease_epoch: 0, ..FileRestoreArgs::default() } });
        assert!(matches!(restored.outcome, Some(FileCommitOutcome::Committed { lease_epoch: 6, .. })), "{restored:?}");
        assert_eq!(std::fs::read(&path).unwrap(), b"one");
        let stat = state.stat(&FileStatOrder { id: "st".into(), authority: member.clone(), args: FileStatArgs { path: path.clone(), ..FileStatArgs::default() } });
        assert_eq!(stat.reply.unwrap().lease_epoch, Some(6));

        // A chunk out of place says where the next starts.
        let order = FileStageOrder { id: "s".into(), actor: "member:ana".into(), authority: member.clone(), args: FileStageArgs { path: path.clone(), base64: b64(b"ab"), ..FileStageArgs::default() } };
        let first = state.stage(&order).reply.unwrap();
        let wrong = state.stage(&FileStageOrder { args: FileStageArgs { token: Some(first.token.clone()), offset: 9, ..order.args.clone() }, ..order.clone() });
        let failure = wrong.error.unwrap();
        assert_eq!((failure.kind, failure.expected_offset), (FileWriteErrorKind::BadOffset, Some(2)));

        // The caller's session ends: its saves go.
        let aborted = state.abort_stages(&FileAbortStages { id: "a".into(), actor: "member:ana".into(), token: None });
        assert!(aborted.aborted >= 2, "{aborted:?}");
        assert_eq!(state.staged(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The node's history is held to its budget across files.
    #[test]
    fn the_history_is_held_to_the_nodes_budget() {
        let dir = scratch("budget");
        let data = dir.join("node");
        let work = dir.join("work");
        std::fs::create_dir_all(&work).unwrap();
        let state = FileWriteState::with_budget(&data, 25).unwrap();
        for name in ["a.txt", "b.txt", "c.txt"] {
            let path = text(&work.join(name));
            std::fs::write(&path, b"0123456789").unwrap();
            let token = stage(&state, &WriteAuthority::Member, "member:ana", &path, b"new").unwrap();
            assert!(matches!(commit(&state, &WriteAuthority::Member, "member:ana", &path, &token, 1).outcome, Some(FileCommitOutcome::Committed { .. })));
        }
        assert!(fw::history_bytes(state.history_dir()) > 25, "a commit answers before it trims");
        state.trim_now();
        assert!(fw::history_bytes(state.history_dir()) <= 25);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// P2-7: the history is trimmed off the line of answers, one trim at a
    /// time, however many are wanted meanwhile; it ends held to its budget.
    #[test]
    fn the_history_is_trimmed_after_answers_one_trim_at_a_time() {
        let dir = scratch("trim-soon");
        let data = dir.join("node");
        let work = dir.join("work");
        std::fs::create_dir_all(&work).unwrap();
        let state = Arc::new(FileWriteState::with_budget(&data, 25).unwrap());
        for name in ["a.txt", "b.txt", "c.txt", "d.txt"] {
            let path = text(&work.join(name));
            std::fs::write(&path, b"0123456789").unwrap();
            let token = stage(&state, &WriteAuthority::Member, "member:ana", &path, b"new").unwrap();
            assert!(matches!(commit(&state, &WriteAuthority::Member, "member:ana", &path, &token, 1).outcome, Some(FileCommitOutcome::Committed { .. })));
            state.trim_soon();
            state.trim_soon();
        }
        let began = std::time::Instant::now();
        while state.trimming() {
            assert!(began.elapsed() < Duration::from_secs(30), "the trim ends");
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(fw::history_bytes(state.history_dir()) <= 25);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// P2-3: one upload given up drops that save alone, never the same
    /// caller's other saves (another document's, another file's); a
    /// session's own key (`member:<id>#<session>`) keeps its saves apart.
    #[test]
    fn one_save_given_up_drops_it_alone() {
        let dir = scratch("abort-one");
        let data = dir.join("node");
        let work = dir.join("work");
        std::fs::create_dir_all(&work).unwrap();
        let state = FileWriteState::with_budget(&data, 1 << 20).unwrap();
        let member = WriteAuthority::Member;
        let (a, b) = (text(&work.join("a.docx")), text(&work.join("b.docx")));
        let order = |path: &str, actor: &str| FileStageOrder { id: "s".into(), actor: actor.into(), authority: member.clone(), args: FileStageArgs { path: path.into(), base64: b64(b"half"), ..FileStageArgs::default() } };
        let doc_a = state.stage(&order(&a, "member:ana")).reply.unwrap().token;
        let doc_b = state.stage(&order(&b, "member:ana")).reply.unwrap().token;
        let tab = state.stage(&order(&b, "member:ana#tab-2")).reply.unwrap().token;
        let dropped = state.abort_stages(&FileAbortStages { id: "x".into(), actor: "member:ana".into(), token: Some(doc_a.clone()) });
        assert_eq!((dropped.aborted, state.staged()), (1, 2));
        // Another caller's token is not this one's to drop.
        let theirs = state.abort_stages(&FileAbortStages { id: "x".into(), actor: "member:ana".into(), token: Some(tab.clone()) });
        assert_eq!((theirs.aborted, state.staged()), (0, 2));
        let more = state.stage(&FileStageOrder { args: FileStageArgs { token: Some(doc_b.clone()), offset: 4, ..order(&b, "member:ana").args }, ..order(&b, "member:ana") });
        assert!(more.error.is_none(), "the sibling save goes on: {more:?}");
        // The member's whole session's end leaves another session's saves.
        let ended = state.abort_stages(&FileAbortStages { id: "x".into(), actor: "member:ana".into(), token: None });
        assert_eq!((ended.aborted, state.staged()), (1, 1));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// M2, M3: a save whose first chunk fails is dropped at once (its
    /// token never reaches the hub); its folder is named for the sweep
    /// before anything is staged there.
    #[test]
    fn a_save_whose_first_chunk_fails_leaves_nothing_staged() {
        let dir = scratch("first-chunk");
        let data = dir.join("node");
        let work = dir.join("work");
        std::fs::create_dir_all(&work).unwrap();
        let state = FileWriteState::with_budget(&data, 1 << 20).unwrap();
        let path = text(&work.join("a.bin"));
        let big = vec![7u8; pill_proto::node_files::STAGE_CHUNK_MOST as usize + 1];
        let order = FileStageOrder { id: "s".into(), actor: "member:ana".into(), authority: WriteAuthority::Member, args: FileStageArgs { path: path.clone(), base64: b64(&big), ..FileStageArgs::default() } };
        assert!(state.stage(&order).error.is_some());
        let order = FileStageOrder { args: FileStageArgs { base64: b64(b"abc"), last: true, sha256: Some("0".repeat(64)), ..order.args.clone() }, ..order };
        assert_eq!(state.stage(&order).error.map(|e| e.kind), Some(FileWriteErrorKind::HashMismatch));
        assert_eq!(state.staged(), 0, "nothing left counting against its caller");
        let staged_files = std::fs::read_dir(&work).unwrap().flatten().filter(|e| fw::is_stage_name(&e.file_name().to_string_lossy())).count();
        assert_eq!(staged_files, 0);
        let named = std::fs::read_to_string(state.history_dir().join(STAGE_FOLDERS)).unwrap();
        assert!(named.lines().any(|line| Path::new(line) == work), "{named}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Fine-grained folder access: an agent's change is held to the folders
    /// the hub names and its own, by where a path truly leads; every wall
    /// holds inside them; a move is held at both ends, and never takes nor
    /// replaces an allowed folder itself. With none named, its own alone.
    #[cfg(unix)]
    #[test]
    fn an_agent_held_to_folders_changes_nothing_outside_them() {
        use pill_proto::node_files::{FileDeleteArgs, FileMkdirArgs, FileMoveArgs};
        let dir = std::fs::canonicalize({
            let dir = scratch("folder-policy");
            std::fs::create_dir_all(&dir).unwrap();
            dir
        })
        .unwrap();
        let data = dir.join("node");
        const OTHER: &str = "thr_01JD0000000000000000000002";
        let (work, other) = (dir.join("work"), dir.join("other"));
        for folder in [data.join("threads").join(THREAD), data.join("threads").join(OTHER).join("tree"), work.join("sub"), work.join(".git").join("hooks"), other.clone()] {
            std::fs::create_dir_all(folder).unwrap();
        }
        std::os::unix::fs::symlink(&other, work.join("out")).unwrap();
        std::fs::write(work.join("a.txt"), "one two").unwrap();
        std::fs::write(other.join("b.txt"), "private").unwrap();
        let state = FileWriteState::with_budget(&data, 1 << 20).unwrap();
        let held = |roots: &[&Path], threads: &[&str]| WriteAuthority::Agent { allowed_threads: threads.iter().map(|t| (*t).to_owned()).collect(), roots: Some(roots.iter().map(|r| text(r)).collect()), thread: Some(ThreadId::parse(THREAD).unwrap()) };
        let agent = held(&[&work], &[THREAD, OTHER]);
        let may = |authority: &WriteAuthority, path: &Path| state.target_for(authority, &text(path)).is_ok();
        assert!(may(&agent, &work.join("new.txt")) && may(&agent, &work.join("sub").join("new.txt")));
        assert!(may(&agent, &data.join("threads").join(THREAD).join("mine.txt")), "its own folder");
        for outside in [other.join("b.txt"), work.join("out").join("b.txt"), dir.join("beside.txt"), data.join("threads").join(OTHER).join("tree").join("x.txt")] {
            let Err(WriteError::Refused(why)) = state.target_for(&agent, &text(&outside)) else { panic!("{} may be written", outside.display()) };
            assert!(why.contains(OUTSIDE_ALLOWED), "{why}");
        }
        for walled in [work.join(".git").join("hooks").join("pre-commit"), work.join(".zshrc"), work.join(".env"), data.join("store.db")] {
            assert!(!may(&agent, &walled), "{}: a wall holds in an allowed folder", walled.display());
        }
        assert!(!may(&held(&[&dir], &[THREAD]), &data.join("store.db")), "a folder allowed that holds the node's state opens none of it");
        assert!(may(&held(&[&data.join("threads").join(OTHER).join("tree")], &[THREAD, OTHER]), &data.join("threads").join(OTHER).join("tree").join("x.txt")), "a folder its starter gave it");
        assert!(may(&held(&[], &[THREAD]), &data.join("threads").join(THREAD).join("x")) && !may(&held(&[], &[THREAD]), &work.join("a.txt")), "none named: its own alone");
        assert!(may(&WriteAuthority::agent(vec![THREAD.into()]), &other.join("b.txt")), "held to none, anywhere, as before");

        // Its version is a read: nothing said of a file outside.
        let stat = |path: &Path| state.stat(&FileStatOrder { id: "t".into(), authority: agent.clone(), args: FileStatArgs { path: text(path), ..FileStatArgs::default() } });
        assert!(stat(&work.join("a.txt")).reply.unwrap().writable);
        assert!(stat(&other.join("b.txt")).reply.is_none() && stat(&work.join("out").join("b.txt")).reply.is_none());

        let mkdir = |path: &Path| state.mkdir(&FileMkdirOrder { id: "m".into(), actor: "thread:t".into(), authority: agent.clone(), args: FileMkdirArgs { path: text(path), parents: true } });
        assert!(mkdir(&work.join("x").join("y")).reply.unwrap().created);
        assert!(!mkdir(&work).reply.unwrap().created, "there already");
        for outside in [other.join("x"), work.join("out").join("x"), dir.join("new")] {
            assert!(mkdir(&outside).error.unwrap().message.contains(OUTSIDE_ALLOWED), "{}", outside.display());
        }

        let moved = |from: &Path, to: &Path, overwrite: bool| state.move_entry(&FileMoveOrder { id: "v".into(), actor: "thread:t".into(), authority: agent.clone(), args: FileMoveArgs { from: text(from), to: text(to), overwrite, create_parents: true, note: None } });
        assert!(moved(&work.join("a.txt"), &other.join("a.txt"), false).error.is_some(), "out of an allowed folder");
        assert!(moved(&other.join("b.txt"), &work.join("b.txt"), false).error.is_some(), "into one, from outside");
        assert!(moved(&work.join("a.txt"), &work.join("out").join("a.txt"), false).error.is_some(), "out by a link");
        assert_eq!(moved(&work.join("a.txt"), &work.join("sub").join("a.txt"), false).error, None);
        assert_eq!(moved(&work.join("sub").join("a.txt"), &work.join("a.txt"), false).error, None, "back, straight into the allowed folder");
        let both = held(&[&work, &work.join("sub")], &[THREAD]);
        let order = FileMoveOrder { id: "v".into(), actor: "thread:t".into(), authority: both, args: FileMoveArgs { from: text(&work.join("sub")), to: text(&work.join("gone")), overwrite: false, create_parents: false, note: None } };
        assert!(state.move_entry(&order).error.is_some(), "an allowed folder itself, though it lies in another");

        let deleted = |path: &Path| state.delete(&FileDeleteOrder { id: "d".into(), actor: "thread:t".into(), authority: agent.clone(), args: FileDeleteArgs { path: text(path), ..FileDeleteArgs::default() } });
        assert!(deleted(&other.join("b.txt")).error.is_some() && deleted(&work).error.is_some() && deleted(&dir).error.is_some());
        assert_eq!(deleted(&work.join("a.txt")).error, None);
        assert_eq!((std::fs::read_to_string(other.join("b.txt")).unwrap().as_str(), std::fs::read_dir(&other).unwrap().count()), ("private", 1), "nothing outside changed");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Nor is an allowed folder that links to a far wider one (the whole
    /// machine) any folder at all, nor another thread's folder reached by a
    /// link named as if it were in one's own.
    #[cfg(unix)]
    #[test]
    fn an_allowed_folder_that_links_to_the_whole_machine_opens_nothing() {
        let dir = scratch("folder-wide");
        let data = dir.join("node");
        let other = dir.join("other");
        for folder in [data.join("threads").join(THREAD), other.clone()] {
            std::fs::create_dir_all(folder).unwrap();
        }
        std::os::unix::fs::symlink("/", dir.join("wide")).unwrap();
        std::os::unix::fs::symlink(&other, dir.join("like")).unwrap();
        let state = FileWriteState::with_budget(&data, 1 << 20).unwrap();
        let may = |root: &Path| {
            let agent = WriteAuthority::Agent { allowed_threads: vec![THREAD.into()], roots: Some(vec![text(root)]), thread: Some(ThreadId::parse(THREAD).unwrap()) };
            state.target_for(&agent, &text(&other.join("x.txt"))).is_ok()
        };
        assert!(may(&dir.join("like")) && !may(&dir.join("wide")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// M11: an agent's save through a link in its folder that leads out
    /// of its roots is refused, at the node, on the path resolved.
    #[cfg(unix)]
    #[test]
    fn a_link_out_of_an_agents_roots_is_refused() {
        let dir = scratch("link-out");
        let data = dir.join("node");
        let work = dir.join("work");
        let other = dir.join("other");
        for folder in [work.clone(), other.clone(), data.join("threads").join(THREAD)] {
            std::fs::create_dir_all(folder).unwrap();
        }
        std::os::unix::fs::symlink(&other, work.join("out")).unwrap();
        std::os::unix::fs::symlink(&other, data.join("threads").join(THREAD).join("out")).unwrap();
        let state = FileWriteState::with_budget(&data, 1 << 20).unwrap();
        let agent = WriteAuthority::Scoped { roots: vec![text(&work)], thread: Some(ThreadId::parse(THREAD).unwrap()) };
        for path in [text(&work.join("out").join("a.txt")), "out/a.txt".to_owned()] {
            let refused = stage(&state, &agent, "thread:t", &path, b"x").unwrap_err();
            assert_eq!(refused.kind, FileWriteErrorKind::Refused, "{path}");
        }
        assert!(stage(&state, &agent, "thread:t", &text(&work.join("in.txt")), b"x").is_ok());
        assert_eq!(std::fs::read_dir(&other).unwrap().count(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// When the node starts again, staged files a node from before left in
    /// the folders it staged in are removed once old enough; nothing else.
    #[test]
    fn saves_a_node_from_before_left_are_swept_and_nothing_else() {
        let dir = scratch("sweep");
        let data = dir.join("node");
        let work = dir.join("work");
        std::fs::create_dir_all(&work).unwrap();
        let path = text(&work.join("a.txt"));
        {
            let state = FileWriteState::with_budget(&data, 1 << 20).unwrap();
            stage(&state, &WriteAuthority::Member, "member:ana", &path, b"left").unwrap();
        }
        std::fs::write(work.join("keep.txt"), b"x").unwrap();
        std::fs::write(work.join(".pill-stage-not-a-token.tmp"), b"x").unwrap();
        let stages = |dir: &Path| std::fs::read_dir(dir).unwrap().flatten().filter(|e| fw::is_stage_name(&e.file_name().to_string_lossy())).count();
        assert_eq!(stages(&work), 1);
        let again = FileWriteState::with_budget(&data, 1 << 20).unwrap();
        assert_eq!(again.sweep_orphans(ORPHAN_GRACE), 0, "too young yet");
        assert_eq!(again.sweep_orphans(Duration::ZERO), 1);
        assert_eq!(stages(&work), 0);
        assert!(work.join("keep.txt").exists() && work.join(".pill-stage-not-a-token.tmp").exists());
        assert_eq!(std::fs::read_to_string(again.history_dir().join(STAGE_FOLDERS)).unwrap(), "", "nothing left to sweep there");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
