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
//! folder, and in that one never what the node itself keeps there for the
//! thread ([`kept_for_thread`]). Its state is held off by any name that
//! reaches it (a bind mount, a layer of an overlay, a Mac's second names for a
//! folder: [`Whereabouts`]), and so is what [`write_path_refused`] names
//! ([`FileWriteState::refused_by_name`]); a thread's own folder is written by
//! its own name alone.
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
use pill_files::Whereabouts;
use pill_files::write::{self as fw, CommitRequest, EditRequest, RestoreRequest, StageStore, WriteError, WriteTarget};
use pill_proto::node_files::{FileDeleteReply, FileEditReply, FileHistoryReply, FileMkdirReply, FileMoveReply, FileStageReply, FileStatReply, NODE_EDIT_MOST, OUTSIDE_ALLOWED};
use pill_proto::wire::{
    folder_move_refused, write_folder_refused, write_path_refused, FileAbortStages, FileCommitOrder, FileCommitResult, FileDeleteOrder, FileDeleteResult, FileEditOrder, FileEditResult, FileHistoryOrder, FileHistoryResult, FileMkdirOrder, FileMkdirResult,
    FileMoveOrder, FileMoveResult, FileRestoreOrder, FileRestoreResult, FileStageOrder, FileStageResult, FileStagesAborted, FileStatOrder, FileStatResult, FileWriteErrorKind, FileWriteFailure, HubFrame, NodeFrame, WriteAuthority,
    WRITE_NEVER_PREFIXES, WRITE_NEVER_ROOTS,
};

use crate::node::Node;
use crate::vm::paths::below;

/// The worktree the node makes for a thread, straight in its own folder.
const WORKTREE: &str = "tree";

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

/// Where Pill's own state is on this machine, as one order finds it: looked up
/// once, with what is mounted, for every place the order is held to.
struct Seen {
    /// Where the threads' own folders are ([`FileWriteState::threads_dir`]).
    threads: Whereabouts,
    /// The node's own data.
    data: PathBuf,
    /// [`FileWriteState::data_roots`].
    roots: Vec<PathBuf>,
    /// [`threads_kept_unread`], once asked for.
    kept_unread: std::cell::OnceCell<bool>,
    /// This machine's own home, resolved, once asked for: none with no home.
    home: std::cell::OnceCell<Option<PathBuf>>,
    /// Each path that leads to a folder of Pill's state, or to the home, and
    /// that folder by its own path, once asked for ([`Seen::known`]).
    names: std::cell::OnceCell<HashMap<PathBuf, PathBuf>>,
    /// [`crate::files::pill_folders`], once asked for.
    pills: std::cell::OnceCell<Vec<PathBuf>>,
    /// [`FileWriteState::keys`], once asked for.
    keys: std::cell::OnceCell<Vec<PathBuf>>,
}

impl Seen {
    /// `path`, looked at beside them.
    fn at(&self, path: &Path) -> Whereabouts {
        self.threads.beside(path)
    }

    fn threads(&self) -> &Path {
        self.threads.path()
    }

    /// Refused where what is mounted could not be looked up for this order: what
    /// other names a place goes by is then not known. Said of `path`, whatever
    /// is there.
    fn looked(&self, path: &str) -> Result<(), WriteError> {
        self.threads.looked(path).map_err(WriteError::Refused)
    }

    /// Every folder of Pill's own state.
    fn all(&self) -> impl Iterator<Item = &Path> {
        self.roots.iter().map(PathBuf::as_path).chain([self.threads()])
    }

    fn threads_kept_unread(&self) -> bool {
        *self.kept_unread.get_or_init(|| threads_kept_unread(&self.threads))
    }

    fn home(&self) -> Option<&Path> {
        self.home.get_or_init(|| std::fs::canonicalize(pill_files::expand("~")).ok()).as_deref()
    }

    /// `path`, when it is in a folder of Pill's state, or in the home, by
    /// another path that leads to that folder, as it is by the folder's own:
    /// where what the folder is on is mounted in itself, a disk mounted in the
    /// folder is known by the first path of the two. None for one that is in it
    /// by its own, and for the folder itself.
    fn known(&self, path: &Path) -> Option<PathBuf> {
        let names = self.names();
        let (named, folder) = path.ancestors().skip(1).find_map(|above| Some((above, names.get(above)?)))?;
        (named != folder).then(|| path.strip_prefix(named).map(|rest| folder.join(rest)).ok()).flatten()
    }

    fn names(&self) -> &HashMap<PathBuf, PathBuf> {
        self.names.get_or_init(|| {
            let folders: Vec<&Path> = self.all().chain(self.home()).collect();
            let mut names = HashMap::new();
            for folder in &folders {
                names.extend(self.at(folder).all_names().map(|name| (name.to_owned(), folder.to_path_buf())));
            }
            names.extend(folders.iter().map(|folder| (folder.to_path_buf(), folder.to_path_buf())));
            names
        })
    }

    /// The folder that says whose `there` is, another path to the thread's own
    /// folder `own`: the one highest up it is found by with `own`
    /// ([`Whereabouts::found_with`]). Or, where `there` is where Pill keeps that
    /// thread's own folder by another path to this node's data, the folder that
    /// data is kept for: the home, by any path to it, or the one a folder of
    /// Pill's lies in ([`KEPT_IN_PILLS`]). The data, kept on another disk or in
    /// another of those, is mounted there to be found; so what is there is that
    /// thread's as it is by its own path. Only where all of the data is: another
    /// node's, with this one's `threads` alone mounted in it, is Pill's.
    fn found_by(&self, there: &Path, own: &Path) -> PathBuf {
        let kept = own.file_name().and_then(|thread| above(there, &Path::new("threads").join(thread))).filter(|data| self.is_data(data)).and_then(|data| {
            let is_home = |folder: &&Path| self.home().is_some_and(|home| *folder == home || self.names().get(*folder).is_some_and(|of| of == home));
            let in_home = KEPT_IN_HOME.iter().find_map(|kept| above(data, Path::new(kept)).filter(is_home));
            in_home.or_else(|| KEPT_IN_PILLS.iter().find_map(|kept| above(data, Path::new(kept)).filter(|pills| self.is_pills(pills))?.parent()))
        });
        kept.map_or_else(|| self.threads.found_with(there, own), Path::to_path_buf)
    }

    /// Whether `folder` is the node's data, by another path.
    fn is_data(&self, folder: &Path) -> bool {
        self.at(folder).below(&self.data).is_some_and(|rest| rest.as_os_str().is_empty())
    }

    /// Whether `folder` is one Pill keeps its own in, by the path it is given
    /// ([`crate::files::pill_folders`]): never one it is only mounted at.
    fn is_pills(&self, folder: &Path) -> bool {
        self.pills.get_or_init(|| crate::files::pill_folders(self.home())).iter().any(|pills| pills == folder)
    }

    /// What is mounted at `on` by another path to a thread's own folder, when
    /// it is mounted in that folder: a project the thread works in. Its path in
    /// there, and the folder that says whose the other path is
    /// ([`Seen::found_by`]).
    fn project(&self, on: &Path) -> Option<(PathBuf, PathBuf)> {
        let known = self.known(on)?;
        let own = self.thread_of(&known)?;
        let found = self.found_by(above(on, known.strip_prefix(&own).ok()?)?, &own);
        Some((known, found))
    }

    /// The thread's own folder that `on`, where something is mounted, lies in by
    /// its path: what is mounted there is that thread's, a project it works in.
    /// None for the own folder itself.
    fn thread_of(&self, on: &Path) -> Option<PathBuf> {
        let mut rest = on.strip_prefix(self.threads()).ok()?.components();
        let own = self.threads().join(rest.next()?);
        (!rest.as_path().as_os_str().is_empty()).then_some(own)
    }
}

/// Why `refused` lets nothing be changed at `name`, by that path alone: as it
/// is, or as `~/...` in the home. In a thread's own folder, by its path in there
/// alone.
fn refused_alone(seen: &Seen, name: &Path, refused: fn(&str) -> Option<&'static str>) -> Option<&'static str> {
    if let Ok(rest) = name.strip_prefix(seen.threads()) {
        let mut rest = rest.components();
        rest.next();
        return said_of_path(refused, &Path::new("/own").join(rest.as_path()).to_string_lossy());
    }
    said_of_path(refused, &name.to_string_lossy()).or_else(|| said_of_path(refused, &in_home(name.strip_prefix(seen.home()?).ok()?)))
}

/// Why `refused` lets nothing be changed at `path`. [`NEVER_THERE`] is asked of
/// as any name there: a path with a control character is none of a thread's own
/// folder ([`pill_proto::node_files::thread_workspace_root`]), and a link in
/// one, in `~/.pill`, would be refused as Pill's state for the name put after it.
fn said_of_path(refused: Refused, path: &str) -> Option<&'static str> {
    match path.strip_suffix(NEVER_THERE) {
        Some(folder) => refused(&format!("{folder}x")),
        None => refused(path),
    }
}

/// A name that is never there, as no drive takes it.
const NEVER_THERE: &str = "\0";

/// Where a home keeps a node's data.
const KEPT_IN_HOME: [&str; 2] = [".pill/node", ".pill/hub/local-node/data"];

/// Where a folder of Pill's keeps a node's data: one of its own, in one that
/// holds a hub's beside it, or a hub's own node's.
const KEPT_IN_PILLS: [&str; 3] = ["node", "hub/local-node/data", "local-node/data"];

/// The folder `path` is `rest` below, when it ends so.
fn above<'a>(path: &'a Path, rest: &Path) -> Option<&'a Path> {
    path.ancestors().nth(rest.components().count()).filter(|folder| path.strip_prefix(folder).is_ok_and(|below| below == rest))
}

/// The system's own folders, each as [`write_path_refused`] reads it
/// ([`WRITE_NEVER_ROOTS`], [`WRITE_NEVER_PREFIXES`]).
fn system_folders() -> &'static [PathBuf] {
    static FOLDERS: OnceLock<Vec<PathBuf>> = OnceLock::new();
    FOLDERS.get_or_init(|| {
        let roots = WRITE_NEVER_ROOTS.iter().map(|root| Path::new("/").join(root)).chain([PathBuf::from("/private/etc")]);
        roots.chain(WRITE_NEVER_PREFIXES.iter().map(|parts| Path::new("/").join(parts.iter().collect::<PathBuf>()))).collect()
    })
}

/// What the node keeps between saves: the saves being staged, its history
/// folder and its budget, and the folders saves were staged in.
pub struct FileWriteState {
    data: PathBuf,
    /// `data` as the node was given it, its links not followed.
    data_named: PathBuf,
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
        let data_named = std::path::absolute(data)?;
        let data = std::fs::canonicalize(data)?;
        let history = data.join(HISTORY_FOLDER);
        private_dir(&history)?;
        let folders = std::fs::read_to_string(history.join(STAGE_FOLDERS))
            .map(|text| text.lines().filter(|line| !line.trim().is_empty()).map(PathBuf::from).filter(|path| path.is_absolute()).collect())
            .unwrap_or_default();
        Ok(FileWriteState {
            data,
            data_named,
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
    /// ([`FileWriteState::walls_for`]), looked at as it is opened. And in a
    /// thread's own folder, whoever saves, never what the node keeps there
    /// ([`FileWriteState::node_keeps`]). Held to all that by where it lies
    /// first ([`FileWriteState::place_refused`]): what is there where it is
    /// refused, or that nothing is, is not said.
    pub fn target_for(&self, authority: &WriteAuthority, path: &str) -> Result<WriteTarget, WriteError> {
        self.target_seen(&self.seen(), authority, path)
    }

    fn target_seen(&self, seen: &Seen, authority: &WriteAuthority, path: &str) -> Result<WriteTarget, WriteError> {
        let no_one = || WriteError::Refused("this save names no one who may write".into());
        // With no look at the disk.
        if *authority == WriteAuthority::None {
            return Err(no_one());
        }
        seen.looked(path)?;
        let path = match authority {
            WriteAuthority::Scoped { thread: Some(thread), .. } => in_folder(path, &self.data.join("threads").join(thread.as_str())),
            _ => as_named(path).to_owned(),
        };
        if pill_files::by_number(&pill_files::expand(&path)) {
            return Err(WriteError::Refused(format!("{path} {NEVER_WRITTEN}")));
        }
        if let Some(why) = write_path_refused(&path) {
            return Err(WriteError::Refused(format!("{path} is never saved: {why}")));
        }
        if let Some(why) = self.place_refused(seen, authority, &path) {
            return Err(WriteError::Refused(why));
        }
        // After that: it looks for a hub's record beside the path.
        if self.names_hub_keys(&path) {
            return Err(WriteError::Refused(format!("{path} is never saved: {HUB_AGENT_KEYS_UNWRITABLE}")));
        }
        let target = match authority {
            WriteAuthority::None => Err(no_one()),
            WriteAuthority::Member => self.member_target(seen, &path),
            WriteAuthority::Agent { allowed_threads, .. } => self.agent_target(seen, allowed_threads, &path),
            WriteAuthority::Scoped { roots, thread } => self.scoped_places(roots, thread.as_ref(), &path).map_err(WriteError::Refused).and_then(|places| {
                fw::target_in(&places, &path).map_err(|err| match err {
                    WriteError::Refused(why) if why.contains("not inside") => WriteError::Refused(format!("{path} is not inside a folder this thread may write")),
                    other => other,
                })
            }),
        };
        // Refused for what was there, if the way to it is still where it was.
        let target = target.map_err(|why| self.place_refused(seen, authority, &path).map_or(why, WriteError::Refused))?;
        // Where it lies as its drive spells it.
        if let Some(why) = self.never_saved(seen, authority, &path, target.path()) {
            return Err(WriteError::Refused(why));
        }
        Ok(self.walled(authority, target))
    }

    /// Why nothing is saved at `path` under `authority` for where it lies
    /// ([`FileWriteState::never_saved`]), its folder as it leads whether or
    /// not it is there, and each place on the way ([`fw::leads_to`]), with no
    /// word of what is there.
    fn place_refused(&self, seen: &Seen, authority: &WriteAuthority, path: &str) -> Option<String> {
        let named = pill_files::expand(path);
        // Refused as it is written, with no look at the disk.
        if !named.is_absolute() {
            return None;
        }
        let (folder, name) = (named.parent()?, named.file_name()?);
        let leads = fw::leads_to(folder);
        let name = name_past(&leads, name);
        leads.steps().find_map(|(step, at)| {
            let place = at.join(name);
            // A link is refused where nothing is saved whoever asks, in the
            // words of any name there; never for lying outside the folders
            // the caller was given.
            if step == fw::Step::Link && (self.never_saved_in(seen, authority, path, &place, false).is_none() || self.leads_to_data(seen, at)) {
                return None;
            }
            self.never_saved(seen, authority, path, &place)
        })
    }

    /// Why nothing is saved at `place` (a name in a resolved folder, or in one
    /// as far as it is there) under `authority`, by its place alone; said of
    /// `path`, as the caller named it.
    fn never_saved(&self, seen: &Seen, authority: &WriteAuthority, path: &str, place: &Path) -> Option<String> {
        self.never_saved_in(seen, authority, path, place, true)
    }

    /// [`FileWriteState::never_saved`]; without `given`, not for a place that
    /// is only outside the folders `authority` was given.
    fn never_saved_in(&self, seen: &Seen, authority: &WriteAuthority, path: &str, place: &Path, given: bool) -> Option<String> {
        let folder = place.parent()?;
        let at = seen.at(place);
        let in_state = folder.starts_with(&self.data) || place.starts_with(seen.threads());
        let in_own = |own: &Path| folder.starts_with(own) && !self.leaves_own(seen, &at, own);
        // The own folder of a thread's it is saved in.
        let own = if in_state {
            match authority {
                // (By its own place: a folder of Pill's data may be what is named.)
                WriteAuthority::Member => self.below_threads(seen, &at).and_then(|rest| Some(seen.threads().join(rest.components().next()?))).filter(|own| place != own && in_own(own)),
                WriteAuthority::Scoped { thread, .. } => thread.as_ref().and_then(|thread| own_folder(&self.data, thread.as_str())).filter(|own| in_own(own)),
                WriteAuthority::Agent { allowed_threads, .. } => self.allowed_own_folders(allowed_threads).into_iter().find(|own| in_own(own)),
                WriteAuthority::None => None,
            }
        } else {
            None
        };
        // Nor in a hub's data kept here, whoever saves, and whatever folder it
        // was given; nor in any of it by another name.
        if own.is_none() && (in_state || self.in_state(seen, &at)) {
            return Some(format!("{path} is in Pill's own state, and is never saved"));
        }
        if given {
            if self.agent_roots(authority).is_some_and(|roots| !roots.hold(place)) {
                return Some(format!("{path} {OUTSIDE_ALLOWED}"));
            }
            if let WriteAuthority::Scoped { roots, thread } = authority {
                if let Err(why) = self.scoped_places(roots, thread.as_ref(), path) {
                    return Some(why);
                }
                if !self.roots_of(roots, thread.as_ref()).hold(folder) {
                    return Some(format!("{path} is not inside a folder this thread may write"));
                }
            }
        }
        self.held(seen, &at, own.as_deref(), true).map(|held| match held {
            Held::Named(why) => format!("{path} is never saved: {why}"),
            Held::Kept => format!("{path} is never saved: {KEPT_FOR_THREAD}"),
            Held::Keys => format!("{path} {NEVER_WRITTEN}"),
            Held::HubKeys => format!("{path} is never saved: {HUB_AGENT_KEYS_UNWRITABLE}"),
        })
    }

    /// Why nothing is changed at the place `at`, not in Pill's own state but
    /// in `own`, the folder of a thread's: for its path
    /// ([`FileWriteState::refused_by_name`]), or for what is kept there
    /// ([`FileWriteState::shut`]); `itself`: it is what is changed
    /// ([`write_path_refused`]), not a folder that lies in
    /// ([`write_folder_refused`]).
    ///
    /// Where what is kept there shuts it, in the words of the highest folder
    /// on the way that is refused, whatever is named below that one. Else a
    /// link at `~/.ssh/<name>` would be told from anything else there, or from
    /// nothing, by a path to `~/.ssh/<name>/.git`: refused where the link lies,
    /// as what holds keys, but with no link there for its `.git`. (A folder
    /// that runs what it holds is itself the highest in a project's
    /// `.git/hooks`, which is said to be one.) But where the path of a folder
    /// on the way refuses nothing, and what is kept there does, in the words of
    /// that: another node's thread's folder in `~/.pill`, and all below it. So
    /// all of a home's `.pill` is refused in those words ([`or_pills`]): a
    /// link at `.pill`, `node` or `threads`, on the way to such a folder, is
    /// refused where it lies.
    ///
    /// Of a path of any length only so many folders are looked at, from the top
    /// ([`HELD_WALK_MOST`]), and past those all is said in the words of the
    /// highest refused, or, where none is, to hold keys. From the top, as a link
    /// is refused by a shorter path than what is named past it: both come by the
    /// same folders to where the link lies, so neither how far the walk goes nor
    /// what it says tells one from the other.
    fn held(&self, seen: &Seen, at: &Whereabouts, own: Option<&Path>, itself: bool) -> Option<Held> {
        // (A thread's own folder may lie in a `.pill` itself.)
        let (path_refused, folder_refused): (Refused, Refused) = if own.is_none() { (path_refused_or_pills, folder_refused_or_pills) } else { (write_path_refused, write_folder_refused) };
        let refused = if itself { path_refused } else { folder_refused };
        let named = |at: &Whereabouts, refused| self.refused_by_name(seen, at, own, refused).map(|why| if why == HOLDS_KEYS { Held::Keys } else { Held::Named(why) });
        // Last of what shuts it: it looks for a hub's record beside the place.
        let Some(shut) = self.shut(seen, at, own, itself).or_else(|| self.in_hub_keys(at.path()).then_some(Held::HubKeys)) else { return named(at, refused) };
        let mut above: Vec<&Path> = at.path().ancestors().skip(1).take_while(|above| own.is_none_or(|own| *above != own && above.starts_with(own))).collect();
        above.reverse();
        let hub_keys: Vec<PathBuf> = seen.roots.iter().map(|root| root.join(HUB_AGENT_DIR)).collect();
        let (mut highest, mut most) = (None, HELD_WALK_MOST);
        for (n, above) in above.iter().enumerate() {
            if n >= most {
                break;
            }
            // Below one refused, one its own path refuses says no more: with no
            // look at the disk.
            if highest.is_some() && write_folder_refused(&above.to_string_lossy()).is_some() {
                continue;
            }
            let folder = seen.at(above);
            match named(&folder, folder_refused) {
                Some(why) if highest.is_none() => {
                    highest = Some(why);
                    most = most.max(n + 1 + HELD_BELOW_MOST);
                }
                Some(_) => {}
                None => {
                    if let Some(shut) = self.shut(seen, &folder, own, false).or_else(|| self.folder_in_hub_keys(&folder, &hub_keys).then_some(Held::HubKeys)) {
                        return Some(shut);
                    }
                }
            }
        }
        if above.len() >= most {
            return highest.or(Some(Held::Keys));
        }
        named(at, refused).map_or(Some(shut), |why| highest.or(Some(why)))
    }

    /// Why nothing is changed at the place `at` for what is kept there, by its
    /// place alone: what the node keeps for a thread
    /// ([`FileWriteState::node_keeps`]), a key of Pill's, or what is never
    /// read, in a thread's own folder `own` or elsewhere. In `own`, by its path in
    /// there as every read takes it, no path from the top of a machine: a project's
    /// `etc/shadow`, or a `home/ana/.pill`, is the thread's as any folder is. As a
    /// drive that folds letters reads it from there too
    /// ([`pill_proto::secret_inside`]), wherever the node's data is.
    fn shut(&self, seen: &Seen, at: &Whereabouts, own: Option<&Path>, itself: bool) -> Option<Held> {
        if self.node_keeps(seen, at, itself) {
            return Some(Held::Kept);
        }
        let unread = || match own {
            // (It may lie where nothing else is ever read.)
            Some(own) => at.path().strip_prefix(own).is_ok_and(|rest| pill_proto::secret_inside(&rest.to_string_lossy().replace('\\', "/"))) || (!seen.threads_kept_unread() && at.denied()),
            None => self.unread(seen, at),
        };
        (self.is_key(seen, at) || unread()).then_some(Held::Keys)
    }

    /// Where the threads' own folders are: `<data>/threads`, or where it leads
    /// when it is a link (to another disk), there or not. It is Pill's own
    /// state wherever it lies, as the node's data is.
    fn threads_dir(&self) -> PathBuf {
        fw::leads_to(&self.data.join("threads")).at().to_path_buf()
    }

    /// Pill's own state, looked up for one order ([`Seen`]).
    fn seen(&self) -> Seen {
        Seen { threads: Whereabouts::of(&self.threads_dir()), data: self.data.clone(), roots: self.data_roots(), pills: Default::default(), kept_unread: Default::default(), home: Default::default(), names: Default::default(), keys: Default::default() }
    }

    /// The files of Pill's keys kept outside its data
    /// ([`crate::files::pill_secret_files`]): each as it is named, where its
    /// folder leads, and where it does itself.
    fn keys<'a>(&self, seen: &'a Seen) -> &'a [PathBuf] {
        seen.keys.get_or_init(|| {
            let named = crate::files::pill_secret_files(self.key_file.get().map(PathBuf::as_path));
            let mut keys: Vec<PathBuf> = named.iter().flat_map(|key| [Some(key.clone()), place_of(key), Some(fw::leads_to(key).at().to_path_buf())]).flatten().collect();
            keys.sort();
            keys.dedup();
            keys
        })
    }

    /// Whether the place `at` is one of Pill's keys kept outside its data, or
    /// below one, by any name: an overlay's layer has the key by a number of its
    /// own, so what it is on disk ([`FileWriteState::walls_for`]) does not say.
    fn is_key(&self, seen: &Seen, at: &Whereabouts) -> bool {
        self.keys(seen).iter().any(|key| at.below(key).is_some())
    }

    /// What of the place `at` is below the threads' folder, if it lies there,
    /// by any name: not where the node's data or a hub's is, when `threads` is
    /// a link to a folder that holds one too (the disk both are on). One only
    /// mounted there as well is no part of it.
    fn below_threads(&self, seen: &Seen, at: &Whereabouts) -> Option<PathBuf> {
        let rest = at.below(seen.threads())?;
        (!seen.roots.iter().any(|root| lies_in(at, root) && seen.at(root).below(seen.threads()).is_some())).then_some(rest)
    }

    /// Whether the place `at` lies in Pill's own state on this machine (the
    /// node's data, its threads' folders, a hub's data), by any name.
    fn in_state(&self, seen: &Seen, at: &Whereabouts) -> bool {
        seen.all().any(|root| lies_in(at, root)) || at.mounted_at(None).iter().any(|on| self.mounted_as_pills(seen, on))
    }

    /// Whether what is mounted at `on` is Pill's own state for being there: in
    /// its data (the harnesses' homes), a thread's folder whole, or what the
    /// node keeps in one. Not what is mounted elsewhere in a thread's own
    /// folder, a project it works in, which is no more Pill's than it was: nor
    /// by another path to that folder, unless that lies in Pill's own itself.
    fn mounted_as_pills(&self, seen: &Seen, on: &Path) -> bool {
        if let Some((project, found)) = seen.project(on) {
            return self.pills_by_path(seen, &project) || self.mounted_as_pills(seen, &found);
        }
        self.pills_by_path(seen, on) || seen.known(on).is_some_and(|on| self.pills_by_path(seen, &on))
    }

    /// [`FileWriteState::mounted_as_pills`], by the path `on` alone.
    fn pills_by_path(&self, seen: &Seen, on: &Path) -> bool {
        let threads = seen.threads();
        let mut roots = seen.roots.iter().filter(|root| on.starts_with(root));
        let Ok(rest) = on.strip_prefix(threads) else { return roots.next().is_some() };
        let mut rest = rest.components();
        rest.next();
        let inside = rest.as_path();
        // (Pill's data may lie in `threads`, the disk both are on.)
        inside.as_os_str().is_empty() || kept_for_thread(inside, false) || is_overlays(inside) || roots.any(|root| root.starts_with(threads))
    }

    /// Whether what is mounted at `on` is never read for being there: in a
    /// login's folder, or another nothing is read in. Not what is mounted in a
    /// thread's own folder, which may lie in `~/.pill`: a project it works in,
    /// by another path to that folder too, unless that one is never read.
    fn mounted_unread(&self, seen: &Seen, on: &Path) -> bool {
        // (What is in a thread's own folder is in no login's for its path.)
        if let Some((_, found)) = seen.project(on) {
            return self.mounted_unread(seen, &found);
        }
        let unread = |on: &Path| seen.thread_of(on).is_none() && pill_files::denied(on);
        unread(on) || seen.known(on).is_some_and(|on| unread(&on))
    }

    /// Whether the place `at` is one nothing is read in, by any name
    /// ([`Whereabouts::denied`]), or is mounted in one: a disk of keys at
    /// `~/.aws/keys` is as shut where it is mounted from.
    fn unread(&self, seen: &Seen, at: &Whereabouts) -> bool {
        at.denied() || at.mounted_at(None).iter().any(|on| self.mounted_unread(seen, on))
    }

    /// Why nothing is changed at the place `at` for what its path is, as
    /// `refused` says it of one ([`write_path_refused`],
    /// [`write_folder_refused`], [`folder_move_refused`]), by any name for it:
    ///
    /// - the path itself;
    /// - in this machine's own home, as `~/...`: one kept or linked elsewhere
    ///   (`/var/home/ana`, `/srv/homes/ana`) is no home by its path;
    /// - in the system's own folders, as the path there ([`system_folders`]);
    /// - each other path that leads there ([`Whereabouts::other_names`]).
    ///
    /// In `own`, the folder of a thread's that `at` is in by its path, only by
    /// what is mounted between, or by where that folder or one in it is mounted
    /// itself ([`Whereabouts::names_past`]): it is the thread's by its own name,
    /// wherever the node keeps it. Where a folder that holds `own` is mounted
    /// elsewhere ([`Whereabouts::carried_from`]), as anything in that folder is.
    fn refused_by_name(&self, seen: &Seen, at: &Whereabouts, own: Option<&Path>, refused: fn(&str) -> Option<&'static str>) -> Option<&'static str> {
        let said = |path: &Path| said_of_path(refused, &path.to_string_lossy());
        if let Some(why) = said(at.path()) {
            return Some(why);
        }
        if let Some(why) = seen.home().and_then(|home| at.every_below(home, own).iter().find_map(|rest| said_of_path(refused, &in_home(rest)))) {
            return Some(why);
        }
        if let Some(why) = system_folders().iter().find_map(|folder| at.every_below(folder, own).iter().find_map(|rest| said(&folder.join(rest)))) {
            return Some(why);
        }
        match own {
            Some(own) => at.names_past(own).find_map(|name| self.refused_as(seen, name, refused)).or_else(|| {
                let rest = at.path().strip_prefix(own).unwrap_or(Path::new(""));
                at.carried_from(own).iter().find_map(|(_, there)| {
                    let found = seen.found_by(there, own);
                    if found == *there {
                        return self.refused_as(seen, &there.join(rest), refused);
                    }
                    // (By no name below it, nor by what it is itself: those are
                    // the names above `own`, `.pill` one of them.)
                    let known = seen.known(&found);
                    [Some(found), known].into_iter().flatten().find_map(|found| refused_alone(seen, &found.join("x"), refused))
                })
            }),
            None => at.other_names().find_map(|name| self.refused_as(seen, name, refused)),
        }
    }

    /// Why `refused` lets nothing be changed at `name`, a path by which
    /// something is mounted ([`refused_alone`]): as it is, and by the home's
    /// other paths too ([`Seen::known`]).
    fn refused_as(&self, seen: &Seen, name: &Path, refused: fn(&str) -> Option<&'static str>) -> Option<&'static str> {
        refused_alone(seen, name, refused).or_else(|| refused_alone(seen, &seen.known(name)?, refused))
    }

    /// Whether the place `at`, in the thread's folder `own` by its path, is
    /// not that thread's: something of Pill's state, or that is never read, is
    /// mounted on the way, or `at` lies in what is mounted where such is, by
    /// itself or with a folder that holds `own`.
    fn leaves_own(&self, seen: &Seen, at: &Whereabouts, own: &Path) -> bool {
        // (Most often nothing is mounted on the way: then nothing of Pill's is
        // looked for.)
        let passes = || seen.all().any(|root| at.leaves_for(own, root)) || at.leaves_for_denied(own);
        let shut = |on: &Path| self.mounted_as_pills(seen, on) || self.mounted_unread(seen, on);
        // The own folder itself, a disk, by another path to where it is: by
        // whose that path is.
        let mounted = |on: &PathBuf| if seen.known(on).is_some_and(|known| known == own) { shut(&seen.found_by(on, own)) } else { shut(on) };
        let carried = |(on, there): &(PathBuf, PathBuf)| {
            let found = seen.found_by(there, own);
            shut(&found) || (found != *on && found.starts_with(on) && shut(on))
        };
        (!at.stays_in(own) && passes()) || at.mounted_at(Some(own)).iter().any(mounted) || at.carried_from(own).iter().any(carried)
    }

    /// Whether the folder `at`, moved, takes something of Pill's state, or that
    /// is never read, from where it is found by way of what is mounted:
    /// mounted in it, or mounted from it, or from a disk mounted in it, where
    /// Pill keeps its own.
    fn takes_mounted(&self, seen: &Seen, at: &Whereabouts) -> bool {
        // In a thread's own folder by its path, a project's mount is its.
        let shut = |on: &PathBuf| {
            let here = seen.at(on);
            match seen.thread_of(on) {
                Some(own) => self.mounted_as_pills(seen, on) || self.leaves_own(seen, &here, &own),
                None => self.in_state(seen, &here) || self.unread(seen, &here),
            }
        };
        let kept = |on: &PathBuf| self.mounted_as_pills(seen, on) || self.mounted_unread(seen, on);
        at.mounts_inside().iter().any(shut) || at.mounts_of().iter().any(kept)
    }

    /// Why the folder `at` is not moved for what is mounted in it, or from it,
    /// where nothing is ever written ([`folder_move_refused`]). Of an overlay's
    /// layer the system goes on saying the path it had: moved, what is saved in
    /// it would land there with nothing to tell.
    fn takes_unwritten(&self, seen: &Seen, at: &Whereabouts) -> Option<&'static str> {
        at.mounts_inside().iter().chain(&at.mounts_of()).find_map(|on| self.refused_as(seen, on, folder_move_refused))
    }

    /// Whether `link` (a link by where it lies) is one the node's own data is
    /// reached by, as it was given or where a home keeps it (`~/.pill` linked
    /// to another drive): it lies where nothing is read, and every path to a
    /// thread's own folder goes by it.
    fn leads_to_data(&self, seen: &Seen, link: &Path) -> bool {
        let names = [self.data_named.clone(), pill_files::expand("~/.pill/node"), pill_files::expand("~/.pill/hub/local-node/data")];
        names.iter().map(|data| fw::leads_to(&data.join("threads"))).any(|leads| leads.at() == seen.threads() && leads.steps().any(|step| step == (fw::Step::Link, link)))
    }

    /// The folders a thread's own save of `path` is held to
    /// ([`WriteAuthority::Scoped`]), or why there are none.
    fn scoped_places(&self, roots: &[String], thread: Option<&pill_proto::ThreadId>, path: &str) -> Result<pill_files::Places, String> {
        let own = thread.and_then(|thread| own_folder(&self.data, thread.as_str()));
        pill_files::Places::in_state(roots, own.as_deref(), Some(&self.data.join("threads"))).map_err(|why| format!("{path} is not inside a folder this thread may write: {why}"))
    }

    /// Whether `path` names one of the hub's Agent-Managed keys, by a hard
    /// link too ([`crate::files::names_hub_agent_keys`]). Never asked of a
    /// link: one is refused as a link wherever it leads, and whether it leads
    /// to a key, or to where a hub keeps its record, is not said. Asked only
    /// where the path may be told of: it looks at the disk. By where the path
    /// leads ([`where_named`]), there or not: as written, a `..` after a link
    /// would name a folder the path does not lead to.
    fn names_hub_keys(&self, path: &str) -> bool {
        !is_link(path) && where_named(path).is_some_and(|at| crate::files::names_hub_agent_keys(&self.data, &at))
    }

    /// Whether `place` (a name in a resolved folder, or in one as far as it is
    /// there) lies in a hub's Agent-Managed folder, by its place alone: what is
    /// there is not looked at, nor is a link there followed.
    fn in_hub_keys(&self, place: &Path) -> bool {
        // A name below it that is never there, as no drive takes it: so the
        // path is read as it is written alone.
        crate::files::names_hub_agent_keys(&self.data, &place.join(NEVER_THERE).join(NEVER_THERE).to_string_lossy())
    }

    /// [`FileWriteState::in_hub_keys`] for `folder`, looked at beside others,
    /// `kept` being that folder in each of Pill's data here. What is mounted is
    /// looked up again only for one that has the folder's name on its way: no
    /// other is in one beside a hub's record.
    fn folder_in_hub_keys(&self, folder: &Whereabouts, kept: &[PathBuf]) -> bool {
        let named = |name: &Path| name.iter().any(|part| part.to_str().is_some_and(|part| part.eq_ignore_ascii_case(HUB_AGENT_DIR)));
        !folder.below_by_any_path(kept).is_empty() || crate::files::in_covered_hub_keys(folder, kept) || ([folder.path()].into_iter().chain(folder.all_names()).any(named) && self.in_hub_keys(folder.path()))
    }

    /// Whether the place `at` (resolved, or a name in a resolved folder) is never changed
    /// for what the node keeps in a thread's own folder, whosever it is
    /// ([`kept_for_thread`]); `itself`: it is what is changed, not a
    /// folder that what is changed lies in.
    fn node_keeps(&self, seen: &Seen, at: &Whereabouts, itself: bool) -> bool {
        let Some(rest) = at.below(seen.threads()) else { return false };
        let mut rest = rest.components();
        // The thread's own folder.
        rest.next().is_some() && kept_for_thread(rest.as_path(), itself)
    }

    /// The file a member names: inside a thread's own folder in the node's
    /// state (`<data>/threads/<thread>/…`) held to that folder, as an
    /// agent's own is (never `threads` itself, the history, the store or
    /// the keys); anywhere else, any file the machine's user may write but
    /// one never read ([`pill_files::denied`], which takes in the whole of
    /// `~/.pill`). The way there is held first
    /// ([`FileWriteState::place_refused`], [`FileWriteState::tells_of`]).
    fn member_target(&self, seen: &Seen, path: &str) -> Result<WriteTarget, WriteError> {
        if let Some(own) = self.thread_folder_of(seen, path) {
            let places = pill_files::Places::in_state(&[], Some(&own), Some(&self.data.join("threads"))).map_err(WriteError::Refused)?;
            return fw::target_in_own(&places, path);
        }
        fw::target_unrestricted_held(path)
    }

    /// The thread's own folder (resolved, one straight inside
    /// `<data>/threads`) that the folder `path` is in lies in, when it does:
    /// by where that folder leads, there or not ([`fw::leads_to`]). By another
    /// name than its own too: what is there is then held to it, and refused
    /// for not lying in it. By a way given up on ([`fw::Leads::cut`]), the one the
    /// link it was left at lies in, with no look at a name past that link: so in
    /// its own folder a thread is told of too many links, as before.
    fn thread_folder_of(&self, seen: &Seen, path: &str) -> Option<PathBuf> {
        let named = pill_files::expand(path);
        if !named.is_absolute() {
            return None;
        }
        let leads = fw::leads_to(named.parent()?);
        // Not for what is, or lies in, the node's data or a hub's there.
        let name = named.file_name().filter(|_| !leads.cut());
        self.below_threads(seen, &seen.at(&name.map_or_else(|| leads.at().to_owned(), |name| leads.at().join(name))))?;
        let rest = seen.at(leads.at()).below(seen.threads())?;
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
    /// whose name says it holds secrets ([`fw::target_agent_unrestricted_held`]).
    fn agent_target(&self, seen: &Seen, allowed: &[String], path: &str) -> Result<WriteTarget, WriteError> {
        if let Some(own) = self.thread_folder_of(seen, path) {
            if !self.allowed_own_folders(allowed).contains(&own) {
                return Err(WriteError::Refused(format!("{path} is in Pill's own state, and is never saved")));
            }
            let places = pill_files::Places::in_state(&[], Some(&own), Some(&self.data.join("threads"))).map_err(WriteError::Refused)?;
            return fw::target_in_own(&places, path);
        }
        fw::target_agent_unrestricted_held(path)
    }

    /// The own folder of a thread of `allowed` that the place `at` is in, by its
    /// path and by what it is; `itself`: never that folder itself.
    fn own_of(&self, seen: &Seen, allowed: &[String], at: &Whereabouts, itself: bool) -> Option<PathBuf> {
        self.allowed_own_folders(allowed).into_iter().find(|own| at.path().starts_with(own) && (at.path() != own || !itself) && !self.leaves_own(seen, at, own))
    }

    /// Why an agent never makes, moves or deletes the place `at` (resolved, or a
    /// folder's name below one resolved), if it does not: the node's own
    /// state (or a folder that holds it) but inside the own folder of a
    /// thread of `allowed` (never that folder itself, nor anything below it
    /// that holds secrets or that the node keeps there,
    /// [`FileWriteState::node_keeps`]), a path no one saves
    /// ([`write_path_refused`]; for a folder what is changed lies in, not
    /// `itself` changed, [`write_folder_refused`]), the hub's Agent-Managed
    /// keys, what is never read ([`pill_files::denied`]), or a file whose name
    /// says it holds secrets. That a folder never moved for its path holds the
    /// node's own state is left to [`FileWriteState::agent_folder_refused`] and
    /// [`FileWriteState::agent_delete_refused`]: here it would be said.
    fn agent_refused(&self, seen: &Seen, allowed: &[String], at: &Whereabouts, itself: bool) -> Option<String> {
        // A folder it lies in may be the own folder; what is changed is never
        // that folder itself. First, and in the same words whatever its name:
        // what is there in another's is not said.
        let path = at.path();
        let own = self.own_of(seen, allowed, at, itself);
        if own.is_none() && self.in_state(seen, at) {
            return Some("it is in Pill's own state".to_owned());
        }
        // A thread's own folder may be the one it lies in; whose it is, was
        // held above.
        if let Some(held) = self.held(seen, at, own.as_deref(), itself) {
            let why = match held {
                Held::Named(why) => why,
                Held::Kept => KEPT_FOR_THREAD,
                Held::Keys => HOLDS_KEYS,
                Held::HubKeys => HUB_AGENT_KEYS_UNWRITABLE,
            };
            return Some(why.to_owned());
        }
        // Never a folder that holds the node's own state, moved or deleted
        // with it; a folder it lies in may well hold it (the home folder).
        // After what its path says: it may only be mounted in there. So not
        // said at all of one not moved for its path
        // ([`FileWriteState::not_moved_by_name`]): that is refused after, as a
        // folder, and nothing else holds any.
        if itself && (at.holds(&self.data) || at.holds(seen.threads())) && self.not_moved_by_name(seen, allowed, at).is_none() {
            return Some("it holds Pill's own state".to_owned());
        }
        // (What its folders are called was held above, in a thread's own folder
        // by its path in there: [`FileWriteState::shut`].)
        if path.file_name().is_some_and(|name| pill_files::recent::secret_name(&name.to_string_lossy())) {
            return Some(if own.is_some() { "it holds keys or logins" } else { HOLDS_KEYS }.to_owned());
        }
        // Last: it looks at what is there, by a hard link too.
        (itself && self.names_hub_keys(&path.to_string_lossy())).then(|| HUB_AGENT_KEYS_UNWRITABLE.to_owned())
    }

    /// Why an agent changes nothing by way of `link`, one on the way that
    /// resolves, by where it lies: where nothing is changed whoever asks
    /// ([`FileWriteState::agent_refused`]), in the words of any name there;
    /// never for lying outside the folders `roots` it is held to.
    fn agent_link_refused(&self, seen: &Seen, allowed: &[String], roots: Option<&AgentRoots>, link: &Path) -> Option<String> {
        let at = seen.at(link);
        let why = self.agent_refused(seen, allowed, &at, false)?;
        (!self.leads_to_data(seen, link)).then(|| AgentRoots::outside(roots, &at, false).unwrap_or(why))
    }

    /// Where Pill keeps its own data on this machine: the node's, and a
    /// hub's ([`crate::drive::pill_data_roots`]).
    fn data_roots(&self) -> Vec<PathBuf> {
        crate::drive::pill_data_roots(&self.data, &self.data)
    }

    /// Why an agent never moves or deletes the place `at` whole, for what it holds:
    /// a folder that is never read at or below it ([`Whereabouts::holds_denied`]),
    /// a key of Pill's kept elsewhere ([`FileWriteState::keys`]), or Pill's own
    /// data (the node's, its threads' folders, a hub's) at or below it, by any
    /// name, or that goes with it by way of what is mounted
    /// ([`FileWriteState::takes_mounted`]), but for the own folders of threads
    /// it may write. Asked after what it is itself
    /// ([`FileWriteState::agent_refused`]): in one refused for that, whether
    /// something is mounted is not said. After what its path makes of what it
    /// holds too, for one moved ([`folder_move_refused`]), but before what is
    /// mounted in it does ([`FileWriteState::takes_unwritten`]). Never asked of a
    /// folder a made folder lies in (`~/.config` for `~/.config/app`).
    fn agent_holds_refused(&self, seen: &Seen, allowed: &[String], at: &Whereabouts) -> Option<String> {
        if at.holds_denied() || self.keys(seen).iter().any(|key| at.holds(key)) {
            return Some(HOLDS_KEYS.to_owned());
        }
        let holds_state = (self.own_of(seen, allowed, at, true).is_none() && self.in_state(seen, at)) || seen.all().any(|root| at.holds(root) || below(root, at.path()).is_some()) || self.takes_mounted(seen, at);
        holds_state.then(|| "it holds Pill's own state".to_owned())
    }

    /// Why a folder at `at` is never moved from or to there, for its path alone
    /// ([`folder_move_refused`]): as `~/...` too where it lies in this machine's
    /// own home, a thread's own folder there as well, and by any name
    /// ([`FileWriteState::refused_by_name`]).
    fn not_moved_by_name(&self, seen: &Seen, allowed: &[String], at: &Whereabouts) -> Option<&'static str> {
        let by_name = || self.refused_by_name(seen, at, self.own_of(seen, allowed, at, true).as_deref(), folder_move_refused);
        under_own_home(at).and_then(|path| folder_move_refused(&path)).or_else(by_name)
    }

    /// [`FileWriteState::agent_refused`] for a file or folder an agent deletes,
    /// which goes with what it holds; for one held to `roots`, never one of those
    /// ([`AgentRoots::outside`]).
    ///
    /// Only an empty folder is ever deleted. So of one that is not, and is never
    /// moved for its path, nothing is said of what it holds: it is left to be
    /// refused as not empty ([`fw::delete_entry`], which asks again of one it finds
    /// empty), as it is with nothing mounted in it. Else `.local/share` would say
    /// whether anything is mounted in the `.local/share/pill` in it. (Not refused
    /// for its path: an empty `.config` or `.claude` of a project's is an agent's
    /// to delete.) One never moved for another name it has alone, as an overlay's
    /// layer mounted at `~/bin`, is refused for that, whatever is in it.
    fn agent_delete_refused(&self, seen: &Seen, allowed: &[String], roots: Option<&AgentRoots>, at: &Whereabouts, itself: bool) -> Option<String> {
        if !itself {
            return AgentRoots::outside(roots, at, false).or_else(|| self.agent_refused(seen, allowed, at, false));
        }
        let by_path = holds_any(at.path()).then(|| self.not_moved_by_name(seen, allowed, at)).flatten();
        let untold = by_path.is_some();
        let holds = || {
            if untold {
                // (By where it lies, whatever is mounted in it.)
                let by_its_own = || refused_alone(seen, at.path(), folder_move_refused).is_some();
                return if at.keeps_denied() { Some(HOLDS_KEYS) } else { by_path.filter(|_| !by_its_own()) }.map(str::to_owned);
            }
            self.agent_holds_refused(seen, allowed, at).or_else(|| self.takes_unwritten(seen, at).map(str::to_owned))
        };
        AgentRoots::outside(roots, at, !untold || AgentRoots::is_one(roots, at)).or_else(|| self.agent_refused(seen, allowed, at, true)).or_else(holds)
    }

    /// [`FileWriteState::agent_refused`] for a folder an agent moves, which
    /// takes what it holds with it ([`FileWriteState::not_moved_by_name`],
    /// [`FileWriteState::agent_holds_refused`]); for one held to `roots`, never
    /// one of those ([`AgentRoots::outside`]). Its path is asked of after what it
    /// is, and before all it holds: the node's own state, one of `roots`, or
    /// anything else. Else `.local/share`, which may not be moved for its path,
    /// would say whether anything is mounted in the `.local/share/pill` in it.
    /// What is mounted in it is asked last.
    fn agent_folder_refused(&self, seen: &Seen, allowed: &[String], roots: Option<&AgentRoots>, at: &Whereabouts, itself: bool) -> Option<String> {
        if !itself {
            return AgentRoots::outside(roots, at, false).or_else(|| self.agent_refused(seen, allowed, at, false));
        }
        let by_path = self.not_moved_by_name(seen, allowed, at);
        AgentRoots::outside(roots, at, by_path.is_none() || AgentRoots::is_one(roots, at))
            .or_else(|| self.agent_refused(seen, allowed, at, true))
            .or_else(|| by_path.map(str::to_owned))
            .or_else(|| self.agent_holds_refused(seen, allowed, at))
            .or_else(|| self.takes_unwritten(seen, at).map(str::to_owned))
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
            named_by_number(&order.args.path)?;
            let seen = self.seen();
            seen.looked(&order.args.path)?;
            // Made in an allowed folder, or one of them there already.
            let refused = fw::ByPlaceOrLink {
                place: |path: &Path, itself: bool| {
                    let at = seen.at(path);
                    AgentRoots::outside(roots.as_ref(), &at, false).or_else(|| self.agent_refused(&seen, allowed, &at, itself))
                },
                link: |link: &Path| self.agent_link_refused(&seen, allowed, roots.as_ref(), link),
            };
            whole_way_refused(&order.args.path, &pill_files::expand(order.args.path.trim().trim_end_matches(['/', '\\'])), &refused)?;
            fw::make_folder(&order.args.path, order.args.parents, &refused)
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
            [&args.from, &args.to].into_iter().try_for_each(|path| named_by_number(path))?;
            let walls = self.walls_for(&order.authority);
            let seen = self.seen();
            [&args.from, &args.to].into_iter().try_for_each(|path| seen.looked(path))?;
            let link = |link: &Path| self.agent_link_refused(&seen, allowed, roots.as_ref(), link);
            // A folder takes what it holds with it: held to more, chosen by
            // what `from` resolved to there ([`fw::MoveRules`]).
            let rules = fw::MoveRules {
                walls: walls.as_ref(),
                // The folder `to` lies in may be an allowed one itself (made
                // or there already); a file moved is never one.
                refused: &fw::ByPlaceOrLink {
                    place: |path: &Path, itself: bool| {
                        let at = seen.at(path);
                        AgentRoots::outside(roots.as_ref(), &at, false).or_else(|| self.agent_refused(&seen, allowed, &at, itself))
                    },
                    link,
                },
                // As named too, both ends, before anything is made or moved.
                folder_refused: &fw::ByPlaceOrLink {
                    place: |path: &Path, itself: bool| {
                        let named = || [&args.from, &args.to].into_iter().find_map(|named| folder_move_refused(named).map(|why| format!("{named}: {why}")));
                        itself.then(named).flatten().or_else(|| self.agent_folder_refused(&seen, allowed, roots.as_ref(), &seen.at(path), itself))
                    },
                    link,
                },
                note_folder: &|folder: &Path| self.note_folder(folder),
            };
            if let (true, Some(folder)) = (args.create_parents, pill_files::expand(args.to.trim().trim_end_matches(['/', '\\'])).parent()) {
                whole_way_refused(&args.to, folder, rules.refused)?;
            }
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
            named_by_number(&args.path)?;
            let seen = self.seen();
            seen.looked(&args.path)?;
            // Deleted whole: never one that holds what is never read or Pill's state.
            let refused = fw::ByPlaceOrLink {
                place: |path: &Path, itself: bool| self.agent_delete_refused(&seen, allowed, roots.as_ref(), &seen.at(path), itself),
                link: |link: &Path| self.agent_link_refused(&seen, allowed, roots.as_ref(), link),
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
    fn read_target(&self, seen: &Seen, authority: &WriteAuthority, path: &str) -> Result<WriteTarget, WriteError> {
        let path = match authority {
            WriteAuthority::Scoped { thread: Some(thread), .. } => in_folder(path, &self.data.join("threads").join(thread.as_str())),
            _ => as_named(path).to_owned(),
        };
        let never = |named: &str| {
            let proof = crate::integrations::names_host_proof(&self.data, named).then_some(crate::integrations::HOST_PROOF_UNREADABLE);
            proof.or_else(|| crate::files::names_hub_agent_keys(&self.data, named).then_some(crate::files::HUB_AGENT_KEYS_UNREADABLE))
        };
        // By where it lies and the way there, before anything of it is looked
        // at; then by what is there, but a link, which is refused as one
        // wherever it leads.
        let named = pill_files::expand(&path);
        let on_the_way = |(folder, name): (&Path, &std::ffi::OsStr)| {
            let leads = fw::leads_to(folder);
            let name = name_past(&leads, name);
            leads.steps().any(|(_, at)| self.in_hub_keys(&at.join(name)))
        };
        if named.is_absolute() && named.parent().zip(named.file_name()).is_some_and(on_the_way) {
            return Err(WriteError::Refused(format!("{path}: {}", crate::files::HUB_AGENT_KEYS_UNREADABLE)));
        }
        if let Some(why) = if is_link(&path) { None } else { where_named(&path).and_then(|at| never(&at)) } {
            return Err(WriteError::Refused(format!("{path}: {why}")));
        }
        let target = self.read_target_in(seen, authority, &path)?;
        if let Some(why) = never(&target.path().to_string_lossy()) {
            return Err(WriteError::Refused(format!("{path}: {why}")));
        }
        match self.agent_roots(authority) {
            Some(roots) if !roots.hold(target.path()) => Err(WriteError::Refused(format!("{path} {OUTSIDE_ALLOWED}"))),
            _ => Ok(self.walled(authority, target)),
        }
    }

    fn read_target_in(&self, seen: &Seen, authority: &WriteAuthority, path: &str) -> Result<WriteTarget, WriteError> {
        let Some(folder) = self.thread_folder_of(seen, path) else {
            if *authority == WriteAuthority::None {
                return Err(WriteError::Refused("this order names no one who may be told of a file".into()));
            }
            let target = self.member_target(seen, path)?;
            let at = seen.at(target.path());
            if self.in_state(seen, &at) {
                return Err(WriteError::Refused(format!("{path} is in Pill's own state")));
            }
            if self.unread(seen, &at) {
                return Err(WriteError::Refused(format!("{path} {TOLD_NOTHING}")));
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
        self.member_target(seen, path)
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
        let seen = self.seen();
        seen.looked(path)?;
        if !self.tells_of(&seen, authority, path) {
            return Err(nothing());
        }
        let told = match self.target_seen(&seen, authority, path) {
            Ok(target) => Ok((target, true)),
            Err(_) => self.read_target(&seen, authority, path).map(|target| (target, false)),
        };
        // Refused for what was there, if the way to it is still where it was.
        told.map_err(|why| if self.tells_of(&seen, authority, path) { why } else { nothing() })
    }

    /// Whether `path` lies where `authority`'s caller is told of files, by its
    /// place alone: never in Pill's data on this machine but a thread's own
    /// folder it may see, nor where keys and logins are, there or elsewhere,
    /// nor one of Pill's keys kept elsewhere; a thread's, or an agent's held to
    /// folders, in those. Told alike of a path there or not, and by each place
    /// on the way there too ([`fw::Leads::steps`]). (The checks of what is there
    /// come after, the same places among them.)
    fn tells_of(&self, seen: &Seen, authority: &WriteAuthority, path: &str) -> bool {
        let path = match authority {
            WriteAuthority::None => return false,
            WriteAuthority::Scoped { thread: Some(thread), .. } => in_folder(path, &self.data.join("threads").join(thread.as_str())),
            _ => as_named(path).to_owned(),
        };
        let named = pill_files::expand(&path);
        // Refused as it is written, with no look at the disk.
        if !named.is_absolute() {
            return true;
        }
        if pill_files::by_number(&named) {
            return false;
        }
        let (Some(folder), Some(name)) = (named.parent(), named.file_name()) else { return false };
        let leads = fw::leads_to(folder);
        let name = name_past(&leads, name);
        leads.steps().all(|(step, at)| match step {
            fw::Step::Link => self.tells_in(seen, authority, &at.join(name), false) || self.leads_to_data(seen, at),
            _ => self.tells_in(seen, authority, &at.join(name), true),
        })
    }

    /// [`FileWriteState::tells_of`], for one place (a name in a resolved
    /// folder, or in one as far as it is there); without `given`, one that is
    /// only outside the folders `authority` was given is told of too.
    fn tells_in(&self, seen: &Seen, authority: &WriteAuthority, place: &Path, given: bool) -> bool {
        // Nor below a key, wherever it is kept: that it is a file is not said.
        let at = seen.at(place);
        if self.is_key(seen, &at) {
            return false;
        }
        if let Some(rest) = self.below_threads(seen, &at) {
            let mut parts = rest.components();
            let (Some(std::path::Component::Normal(of)), inside) = (parts.next(), parts.as_path()) else { return false };
            if inside.as_os_str().is_empty() {
                return false;
            }
            let of = of.to_string_lossy();
            return own_folder(&self.data, &of).is_some_and(|own| place.starts_with(&own) && !self.leaves_own(seen, &at, &own))
                // (As [`FileWriteState::shut`] refuses a change there.)
                && !pill_proto::secret_inside(&inside.to_string_lossy().replace('\\', "/"))
                && (seen.threads_kept_unread() || !at.denied())
                && match authority {
                    WriteAuthority::Member => true,
                    WriteAuthority::Scoped { thread, .. } => thread.as_ref().is_some_and(|thread| thread.as_str() == of),
                    // One held to folders, only where they hold it too.
                    WriteAuthority::Agent { allowed_threads, roots, thread } => {
                        allowed_threads.iter().any(|thread| *thread == of) && (!given || roots.as_ref().is_none_or(|roots| self.roots_of(roots, thread.as_ref()).hold(place)))
                    }
                    WriteAuthority::None => false,
                };
        }
        if self.in_state(seen, &at) || self.unread(seen, &at) {
            return false;
        }
        match authority {
            WriteAuthority::Scoped { roots, thread } | WriteAuthority::Agent { roots: Some(roots), thread, .. } => !given || self.roots_of(roots, thread.as_ref()).hold(place),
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

    /// Whether the place `at` is one of the folders of `held`, by its path.
    fn is_one(held: Option<&AgentRoots>, at: &Whereabouts) -> bool {
        held.is_some_and(|held| held.roots.iter().chain(&held.own).any(|root| root == at.path()))
    }

    /// Why an agent held to `held` never changes the place `at`: outside every
    /// folder it is allowed, or (`itself`: what is moved, replaced or
    /// deleted) one of those folders itself, or one that holds it.
    fn outside(held: Option<&AgentRoots>, at: &Whereabouts, itself: bool) -> Option<String> {
        let held = held?;
        if !held.hold(at.path()) {
            return Some(format!("it {OUTSIDE_ALLOWED}"));
        }
        // (By any name: a folder allowed may be mounted inside another.)
        let is_one = itself && held.roots.iter().chain(&held.own).any(|root| at.holds(root));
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
pub(crate) fn own_folder(data: &Path, thread: &str) -> Option<PathBuf> {
    if thread.is_empty() || thread.contains(['/', '\\']) || thread == "." || thread == ".." {
        return None;
    }
    let threads = std::fs::canonicalize(data.join("threads")).ok()?;
    let own = std::fs::canonicalize(threads.join(thread)).ok()?;
    (own.parent() == Some(threads.as_path()) && own.file_name() == Some(std::ffi::OsStr::new(thread)) && own.is_dir()).then_some(own)
}

/// Whether the threads' own folders (`threads`, resolved) are kept inside a
/// place that is never read ([`Whereabouts::denied`], as in `~/.pill`): so a
/// path in one is not refused for lying there. Not where `threads` is such a
/// place itself or holds one (a link to a home, or to the disk it is on):
/// that one is no thread's. One only mounted in a thread's folder says nothing
/// of the others.
fn threads_kept_unread(threads: &Whereabouts) -> bool {
    threads.denied() && !threads.keeps_denied()
}

/// Refused when `path` names a file by its number ([`pill_files::by_number`]),
/// before anything is looked at: which one it is would say what is there.
fn named_by_number(path: &str) -> Result<(), WriteError> {
    match pill_files::by_number(&pill_files::expand(path.trim())) {
        true => Err(WriteError::Refused(format!("{path} is never changed: {HOLDS_KEYS}"))),
        false => Ok(()),
    }
}

/// Refused when the folder `path` (named `shown`), to be made with those above it, leads where
/// `refused` lets nothing be: asked of the whole way before the first is made,
/// so none is on the way to one refused (a disk away, a Mac's other name for a
/// folder). One with a `..` is refused as it is written ([`fw::make_folder`]).
fn whole_way_refused(shown: &str, path: &Path, refused: &dyn fw::Refusal) -> Result<(), WriteError> {
    if !path.is_absolute() || path.components().any(|part| part == std::path::Component::ParentDir) {
        return Ok(());
    }
    let why = fw::leads_to(path).steps().find_map(|(step, at)| match step {
        fw::Step::Link => refused.link(at),
        _ => refused.place(at, false),
    });
    why.map_or(Ok(()), |why| Err(WriteError::Refused(format!("{shown} is never written: {why}"))))
}

/// Why an agent changes nothing where nothing is ever read.
const HOLDS_KEYS: &str = "it holds keys, logins or Pill's own state";

/// Why nothing is changed at a path, by that path alone.
type Refused = fn(&str) -> Option<&'static str>;

/// [`write_path_refused`], in the words of [`or_pills`].
fn path_refused_or_pills(path: &str) -> Option<&'static str> {
    write_path_refused(path).map(|why| or_pills(path, why))
}

/// [`write_folder_refused`], in the words of [`or_pills`].
fn folder_refused_or_pills(path: &str) -> Option<&'static str> {
    write_folder_refused(path).map(|why| or_pills(path, why))
}

/// Why `path` (absolute, or under `~`), refused for `why`, is: [`HOLDS_KEYS`]
/// where it lies in a home's own `.pill` as it is named
/// ([`pill_proto::node_files::HOME_SECRET_FOLDERS`]).
fn or_pills(path: &str, why: &'static str) -> &'static str {
    use pill_proto::node_files::{under_home, HOME_SECRET_FOLDERS};
    let read = pill_proto::wire::folded(&path.replace('\\', "/")).to_lowercase();
    let parts: Vec<&str> = read.split('/').filter(|part| !part.is_empty() && *part != ".").collect();
    let inside = under_home(&parts, read.starts_with('/')).is_some_and(|rest| HOME_SECRET_FOLDERS.iter().any(|folder| rest.starts_with(folder)));
    if inside { HOLDS_KEYS } else { why }
}

/// Why nothing is saved where nothing is ever read.
const NEVER_WRITTEN: &str = "holds keys, logins or Pill's own state, and is never written";

/// The folder a hub keeps its projects' server keys in, in its data, as
/// [`crate::files::names_hub_agent_keys`] knows it.
const HUB_AGENT_DIR: &str = "agent_managed";

/// The most folders on the way to a place, from the top, that are looked at for
/// the words it is refused in ([`FileWriteState::held`]): each look asks the disk
/// of every folder above that one, and a link may lead a thousand deep.
const HELD_WALK_MOST: usize = 64;

/// How many are looked at below the highest refused, however deep that one is:
/// past where a thread's own folder lies in a `.pill` (`node/threads/<thread>`,
/// or in a hub's own node's data), which that path refuses no more.
const HELD_BELOW_MOST: usize = 8;

/// Why nothing is changed at a place ([`FileWriteState::held`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Held {
    /// For what its path is, by one of its names.
    Named(&'static str),
    /// The node keeps it for the thread ([`KEPT_FOR_THREAD`]).
    Kept,
    /// Nothing is ever read there: keys, logins, or Pill's own.
    Keys,
    /// A hub keeps its projects' server keys there.
    HubKeys,
}

/// Why what [`kept_for_thread`] names is never changed.
const KEPT_FOR_THREAD: &str = "the node keeps it for the thread, as Pill's own state";

/// Whether `rest`, a path in a thread's own folder, is what the node keeps
/// there for the thread: the hub's skills laid out for it
/// ([`crate::harness_tools::HUB_SKILLS_OWN`]), the record of them
/// ([`crate::harness_tools::HUB_RECORD`]) and the note of the git folder its
/// worktree was made from ([`crate::git::worktree_common_pin`]), each with
/// all below it; and the worktree, only where it is `itself` what is made,
/// replaced, moved or deleted: what is in it is the thread's to change. (The
/// harnesses' homes are held as what holds keys is:
/// [`pill_proto::node_files::THREAD_OVERLAYS`].) Matched as a drive that
/// folds case and letters reads a name.
fn kept_for_thread(rest: &Path, itself: bool) -> bool {
    let mut parts = rest.components();
    let Some(std::path::Component::Normal(name)) = parts.next() else { return false };
    let name = pill_proto::wire::folded(&name.to_string_lossy()).to_lowercase();
    if name == WORKTREE {
        return itself && parts.next().is_none();
    }
    let pin = crate::git::worktree_common_pin(Path::new(WORKTREE));
    [Path::new(crate::harness_tools::HUB_SKILLS_OWN), Path::new(crate::harness_tools::HUB_RECORD), &pin].contains(&Path::new(&name))
}

/// Whether `rest`, a path in a thread's own folder, is in its harnesses' homes
/// ([`pill_proto::node_files::THREAD_OVERLAYS`]), as [`kept_for_thread`] reads
/// a name.
fn is_overlays(rest: &Path) -> bool {
    let name = rest.components().next().map(|name| pill_proto::wire::folded(&name.as_os_str().to_string_lossy()).to_lowercase());
    name.as_deref() == Some(pill_proto::node_files::THREAD_OVERLAYS)
}

/// Why a caller is told nothing of a file, whatever is there
/// ([`FileWriteState::told_target`]).
const TOLD_NOTHING: &str = "is not in a folder whose files may be told of here";

/// Where `path` lies: its folder as it really is, links followed, as far as
/// it is there ([`fw::leads_to`]), and its name. None by a way given up on
/// ([`fw::Leads::cut`]): it is not known where that leads, and to look at a name
/// past the link it was left at would say.
fn place_of(path: &Path) -> Option<PathBuf> {
    let leads = fw::leads_to(path.parent()?);
    (!leads.cut()).then_some(leads.at().join(path.file_name()?))
}

/// The name to hold the places on the way `leads` to, for a file `name` in the
/// folder it leads to. By a way given up on ([`fw::Leads::cut`]) one that is
/// never there ([`NEVER_THERE`]): the places are then held to by where they
/// lie, and nothing is looked at past a link not followed.
fn name_past<'a>(leads: &fw::Leads, name: &'a std::ffi::OsStr) -> &'a std::ffi::OsStr {
    if leads.cut() { std::ffi::OsStr::new(NEVER_THERE) } else { name }
}

/// Where the file `path` names (as a request does, `~` too) lies
/// ([`place_of`]), as a path to ask of: one there or not, its `..` taken by where
/// the links before them lead. None for a path that names no file, or that is
/// given up on, which every order refuses. Where that is no text (a link to a
/// folder whose name is none), `path` itself, which the system follows there.
fn where_named(path: &str) -> Option<String> {
    let named = pill_files::expand(path.trim());
    let at = named.is_absolute().then(|| place_of(&named)).flatten()?;
    Some(at.into_os_string().into_string().unwrap_or_else(|_| path.to_owned()))
}

/// Whether `path` is a folder with anything in it, or one that may not be looked
/// into: not one to be deleted ([`fw::delete_entry`]).
fn holds_any(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|is| is.is_dir()) && !std::fs::read_dir(path).is_ok_and(|mut inside| inside.next().is_none())
}

/// Whether what `path` names (as a request does, `~` too) is a link.
fn is_link(path: &str) -> bool {
    pill_files::expand(path.trim()).symlink_metadata().is_ok_and(|is| is.file_type().is_symlink())
}

/// Whether the place `at` is the folder `root` or lies in it, by any name; on
/// Windows in any letter case ([`below`]), as a root may not be made yet.
fn lies_in(at: &Whereabouts, root: &Path) -> bool {
    at.below(root).is_some() || below(at.path(), root).is_some()
}

/// The path a request names: a `file://` address taken as its path, with no
/// space about it, before that or after.
fn as_named(path: &str) -> &str {
    let path = path.trim();
    path.strip_prefix("file://").map_or(path, str::trim)
}

/// `path` as it is when absolute or under the home folder (`~`), else in `folder`.
fn in_folder(path: &str, folder: &Path) -> String {
    let path = as_named(path);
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

/// The resolved place `at` inside this machine's own home, by any name, as `~/...`:
/// none elsewhere, or with no home.
fn under_own_home(at: &Whereabouts) -> Option<String> {
    let home = std::fs::canonicalize(pill_files::expand("~")).ok()?;
    at.below(&home).map(|rest| in_home(&rest))
}

/// `rest`, a path in this machine's own home, as it is named there.
fn in_home(rest: &Path) -> String {
    format!("~/{}", rest.to_string_lossy())
}

/// Why a save into the hub's Agent-Managed folder is refused.
const HUB_AGENT_KEYS_UNWRITABLE: &str = "the hub keeps its projects' server keys there, and they are never written through Pill";

#[cfg(test)]
pub(crate) mod tests {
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

    // What one order asks, asked alone.

    #[cfg(unix)]
    fn thread_folder_of(state: &FileWriteState, path: &str) -> Option<PathBuf> {
        state.thread_folder_of(&state.seen(), path)
    }

    #[cfg(unix)]
    fn place_refused(state: &FileWriteState, authority: &WriteAuthority, path: &str) -> Option<String> {
        state.place_refused(&state.seen(), authority, path)
    }

    #[cfg(unix)]
    fn tells_of(state: &FileWriteState, authority: &WriteAuthority, path: &str) -> bool {
        state.tells_of(&state.seen(), authority, path)
    }

    fn agent_refused(state: &FileWriteState, allowed: &[String], path: &Path, itself: bool) -> Option<String> {
        state.agent_refused(&state.seen(), allowed, &Whereabouts::of(path), itself)
    }

    fn agent_folder_refused(state: &FileWriteState, allowed: &[String], path: &Path, itself: bool) -> Option<String> {
        state.agent_folder_refused(&state.seen(), allowed, None, &Whereabouts::of(path), itself)
    }

    fn agent_holds_refused(state: &FileWriteState, allowed: &[String], path: &Path) -> Option<String> {
        state.agent_holds_refused(&state.seen(), allowed, &Whereabouts::of(path))
    }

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

    /// L7-A Review 1 P1-1: nobody saves, makes, moves or deletes anything in
    /// the folders integrations' temporary files are in, outside the node's
    /// data as they are, nor in one not made yet: what an agent put there a
    /// run nothing confines would use.
    #[cfg(unix)]
    #[test]
    fn nothing_is_changed_in_an_integrations_temporary_files() {
        use pill_proto::node_files::{FileDeleteArgs, FileMkdirArgs, FileMoveArgs};
        let dir = scratch("short-dirs");
        let (data, work) = (dir.join("node"), dir.join("work"));
        for folder in [data.join("threads").join(THREAD), work.clone()] {
            std::fs::create_dir_all(folder).unwrap();
        }
        let state = FileWriteState::with_budget(&data, 1 << 20).unwrap();
        let tmp = crate::integrations::short_tmp_of(&data, "agent-browser");
        let theirs = tmp.join("config.json");
        std::fs::write(&theirs, "theirs").unwrap();
        std::fs::write(work.join("mine.json"), "mine").unwrap();
        let agent = WriteAuthority::Agent { allowed_threads: vec![THREAD.to_owned()], roots: None, thread: None };
        let scoped = WriteAuthority::Scoped { roots: vec![text(tmp.parent().unwrap())], thread: Some(ThreadId::parse(THREAD).unwrap()) };
        let unmade = crate::integrations::short_parents().pop().unwrap();
        assert!(!unmade.exists(), "the last name is not in use: {}", unmade.display());
        for (who, authority) in [("an agent", &agent), ("one given the folder", &scoped), ("the member", &WriteAuthority::Member)] {
            for path in [theirs.clone(), tmp.join("new.json"), unmade.join("new.json")] {
                assert!(state.target_for(authority, &text(&path)).is_err(), "{who}: {}", path.display());
            }
        }
        assert!(state.target_for(&agent, &text(&work.join("new.json"))).is_ok(), "a folder of the person's is still one");
        let made = |path: &Path| state.mkdir(&FileMkdirOrder { id: "m".into(), actor: "thread:t".into(), authority: agent.clone(), args: FileMkdirArgs { path: text(path), parents: true } }).error;
        let moved = |from: &Path, to: &Path| state.move_entry(&FileMoveOrder { id: "v".into(), actor: "thread:t".into(), authority: agent.clone(), args: FileMoveArgs { from: text(from), to: text(to), ..FileMoveArgs::default() } }).error;
        let deleted = |path: &Path| state.delete(&FileDeleteOrder { id: "d".into(), actor: "thread:t".into(), authority: agent.clone(), args: FileDeleteArgs { path: text(path), ..FileDeleteArgs::default() } }).error;
        assert!(made(&tmp.join("planted")).is_some() && made(&unmade.join("planted")).is_some() && made(&unmade).is_some());
        assert!(moved(&theirs, &work.join("taken.json")).is_some() && moved(&work.join("mine.json"), &tmp.join("mine.json")).is_some());
        assert!(deleted(&theirs).is_some());
        assert!(!unmade.exists() && std::fs::read_to_string(&theirs).unwrap() == "theirs" && work.join("mine.json").is_file());
        crate::integrations::drop_short_tmp(&data, "agent-browser");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The folder Windows VMs' sockets are in is Pill's by any letter case, made
    /// yet or not, and whatever case the one it is in has (`install.ps1` makes
    /// `pill`): no one puts anything where it goes, and no agent moves or
    /// deletes it or what holds it.
    #[test]
    fn nothing_is_changed_where_vm_sockets_are_in_any_letter_case() {
        use pill_proto::node_files::{FileDeleteArgs, FileMkdirArgs, FileMoveArgs};
        for (pill, s, made) in [("Pill", "S", false), ("pill", "s", false), ("PILL", "S", false), ("pill", "s", true)] {
            let deep = crate::vm::sockets::testing::Deep::new();
            let local = std::fs::canonicalize(&deep.local).unwrap();
            let (pill, work) = (local.join(pill), local.join("work"));
            let s = pill.join(s);
            for folder in [&pill, &work.join("tree").join("g")] {
                std::fs::create_dir_all(folder).unwrap();
            }
            std::fs::write(work.join("mine.txt"), "mine").unwrap();
            if made {
                std::fs::create_dir(&s).unwrap();
                std::fs::write(s.join("x.s"), "theirs").unwrap();
            }
            let state = FileWriteState::with_budget(&deep.data, 1 << 20).unwrap();
            let agent = WriteAuthority::agent(Vec::new());
            let scoped = WriteAuthority::Scoped { roots: vec![text(&pill)], thread: None };
            for authority in [&agent, &scoped, &WriteAuthority::Member] {
                for path in [s.clone(), s.join("x.s"), s.join("0123456789ab").join("x.s")] {
                    let said = state.target_for(authority, &text(&path)).err().map(|err| failure(&err).message).unwrap_or_default();
                    assert!(said.contains("Pill's own state"), "{authority:?}: {}: {said:?}", path.display());
                }
                assert!(state.target_for(authority, &text(&pill.join("notes.txt"))).is_ok(), "{authority:?}: beside it");
            }
            let mkdir = |path: &Path| state.mkdir(&FileMkdirOrder { id: "m".into(), actor: "thread:t".into(), authority: agent.clone(), args: FileMkdirArgs { path: text(path), parents: true } }).error;
            let moved = |from: &Path, to: &Path| state.move_entry(&FileMoveOrder { id: "v".into(), actor: "thread:t".into(), authority: agent.clone(), args: FileMoveArgs { from: text(from), to: text(to), create_parents: true, ..FileMoveArgs::default() } }).error;
            let deleted = |path: &Path| state.delete(&FileDeleteOrder { id: "d".into(), actor: "thread:t".into(), authority: agent.clone(), args: FileDeleteArgs { path: text(path), ..FileDeleteArgs::default() } }).error;
            let refused = |what: &str, error: Option<FileWriteFailure>| assert!(error.as_ref().is_some_and(|error| error.message.contains("Pill's own state")), "{what}, {} (made: {made}): {error:?}", s.display());
            refused("made", mkdir(&s.join("planted")));
            refused("a file moved there", moved(&work.join("mine.txt"), &s.join("mine.txt")));
            refused("a folder moved there", moved(&work.join("tree"), &s.join("tree")));
            refused("what holds it moved", moved(&pill, &work.join("taken")));
            refused("what holds it deleted", deleted(&pill));
            if made {
                refused("deleted from it", deleted(&s.join("x.s")));
                refused("moved out of it", moved(&s.join("x.s"), &work.join("taken.txt")));
                assert_eq!(std::fs::read(s.join("x.s")).unwrap(), b"theirs");
            } else {
                refused("a file moved in its place", moved(&work.join("mine.txt"), &s));
                refused("a folder moved in its place", moved(&work.join("tree"), &s));
                refused("made itself", mkdir(&s));
                assert!(!s.exists(), "{}", s.display());
            }
            assert_eq!(moved(&work.join("tree"), &pill.join("app")).map(|error| error.message), None, "beside it, as ever");
        }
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
        assert_eq!(agent_refused(&state, &allowed, &work.join("x"), true), None);
        assert_eq!(agent_refused(&state, &allowed, &own.join("x"), true), None, "inside its own folder");
        assert!(agent_refused(&state, &allowed, &own, true).is_some(), "never the own folder itself");
        assert_eq!(agent_refused(&state, &allowed, &own, false), None, "a folder it lies in");
        assert!(agent_refused(&state, &allowed, &threads.join(OTHER).join("x"), true).is_some());
        assert!(agent_refused(&state, &allowed, &own.join(".ssh").join("id"), true).is_some(), "nothing below it that holds keys");
        assert!(agent_refused(&state, &allowed, &data, true).is_some() && agent_refused(&state, &allowed, &dir, true).is_some(), "never a folder holding the node's state");
        assert_eq!(agent_refused(&state, &allowed, &dir, false), None, "a folder it lies in may hold it");
        assert!(agent_folder_refused(&state, &allowed, &work.join(".config"), true).is_some(), "a folder that splits one never written");
        assert_eq!(agent_folder_refused(&state, &allowed, &work.join("src"), true), None);

        // Never a folder holding what is never read (a home's Library's
        // Application Support holds Pill's own), nor a hub's data kept
        // beside the node's, moved whole or written into; a folder made
        // inside such a folder is fine (Seamless writes P1-2).
        let home = pill_files::expand("~");
        let support = home.join("Library").join("Application Support");
        assert!(agent_folder_refused(&state, &allowed, &support, true).is_some(), "~/Library/Application Support holds Pill's own state");
        assert!(agent_holds_refused(&state, &allowed, &support).is_some() && agent_holds_refused(&state, &allowed, &home).is_some());
        assert_eq!(agent_refused(&state, &allowed, &support, false), None, "a folder a made folder lies in");
        assert_eq!(agent_refused(&state, &allowed, &support.join("MyApp"), true), None, "a harmless folder made inside it");
        assert_eq!(agent_refused(&state, &allowed, &home.join(".config").join("myapp"), true), None);
        assert_eq!(agent_holds_refused(&state, &allowed, &work.join("src")), None);
        let hub = dir.join("hub");
        std::fs::create_dir_all(hub.join("data")).unwrap();
        assert!(agent_folder_refused(&state, &allowed, &hub, true).is_some(), "a hub's data kept beside the node's");
        assert!(agent_holds_refused(&state, &allowed, &hub.join("data")).is_some());
        assert!(agent_refused(&state, &allowed, &hub.join("data").join("x"), true).is_some());
        assert!(refused(&hub.join("record.db")), "never written into a hub's data");
        assert!(agent_holds_refused(&state, &allowed, &dir).is_some(), "a folder above the node's and the hub's data");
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

    /// A home folder by its path (`/home/<name>`, `/root`, `/Users/<name>`)
    /// for a test to keep a `.pill` in, as only there it is Pill's own state
    /// ([`pill_proto::path_is_secret`]): never in the temporary folder. A
    /// new one where one may be made, else this user's own while it holds no
    /// `.pill`. Whatever the test made is gone with it.
    #[cfg(unix)]
    struct ShapedHome {
        /// As it resolves.
        home: PathBuf,
        /// Made for the test, not this user's own.
        fresh: bool,
    }

    #[cfg(unix)]
    impl ShapedHome {
        /// What [`own_folder_in_the_real_layout`] makes straight in the
        /// `.pill`, or would were it not refused: left there, the next run
        /// would take it for this user's own Pill, and skip.
        const MADE: [&str; 5] = ["node", "hub", "file.png", "new", "put"];

        /// None where no new home can be made and this user's own is there
        /// with a Pill in it, or is no home by its path (as `/var/home/<name>`
        /// is not, what `/home` may be a link to).
        fn new() -> Option<ShapedHome> {
            let shaped = |home: &Path| pill_proto::path_is_secret(&text(&home.join(".pill")));
            let fresh = PathBuf::from(format!("/home/pill-node-fw-{}", std::process::id()));
            if std::fs::create_dir(&fresh).is_ok() {
                if let Some(home) = std::fs::canonicalize(&fresh).ok().filter(|home| shaped(home)) {
                    let made = ShapedHome { home, fresh: true };
                    std::fs::create_dir(made.home.join(".pill")).unwrap();
                    return Some(made);
                }
                let _ = std::fs::remove_dir(&fresh);
            }
            let home = std::fs::canonicalize(pill_files::expand("~")).ok().filter(|home| shaped(home))?;
            let pill = home.join(".pill");
            match std::fs::create_dir(&pill) {
                Ok(()) => Some(ShapedHome { home, fresh: false }),
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => None,
                Err(err) => panic!("no home to test in: {}: {err}", pill.display()),
            }
        }
    }

    #[cfg(unix)]
    impl Drop for ShapedHome {
        fn drop(&mut self) {
            if self.fresh {
                let _ = std::fs::remove_dir_all(&self.home);
                return;
            }
            // This user's own: what else came to be in its `.pill` meanwhile
            // stays, and the folder with it.
            let pill = self.home.join(".pill");
            for made in Self::MADE.map(|name| pill.join(name)) {
                if std::fs::remove_dir_all(&made).is_err() {
                    let _ = std::fs::remove_file(&made);
                }
            }
            let _ = std::fs::remove_dir(&pill);
        }
    }

    /// Every file (with what it holds) and folder at or below `at`.
    #[cfg(unix)]
    fn tree(at: &Path) -> std::collections::BTreeMap<PathBuf, Option<Vec<u8>>> {
        let mut out = std::collections::BTreeMap::new();
        let mut left = vec![at.to_owned()];
        while let Some(path) = left.pop() {
            let kind = std::fs::symlink_metadata(&path).unwrap().file_type();
            if kind.is_dir() {
                left.extend(std::fs::read_dir(&path).unwrap().map(|entry| entry.unwrap().path()));
            }
            let holds = kind.is_file().then(|| std::fs::read(&path).unwrap());
            out.insert(path, holds);
        }
        out
    }

    /// Where a node keeps its data in the home folder's `.pill`, as one runs
    /// for real, an agent makes, moves and deletes what lies straight inside
    /// the own folder of a thread it sees, as it does deeper in it: never
    /// that folder itself, another thread's, one that holds keys in it, nor
    /// anything else of Pill's state. `HOME` is the whole process's, so this
    /// runs itself again as a child, once for each place a node's data is, and
    /// once with nothing in the environment that names either.
    #[cfg(unix)]
    #[test]
    fn an_agent_changes_what_lies_straight_in_its_own_folder_in_the_real_layout() {
        const HOME: &str = "PILL_TEST_OWN_FOLDER_HOME";
        const NAME: &str = "file_write::tests::an_agent_changes_what_lies_straight_in_its_own_folder_in_the_real_layout";
        if let Some(home) = std::env::var_os(HOME).map(PathBuf::from) {
            let Some(data) = std::env::var_os("PILL_NODE_DATA").map(PathBuf::from) else { return another_nodes_threads_named_by_nothing(&home) };
            own_folder_in_the_real_layout(&home, &data);
            what_the_node_keeps_is_shut_and_its_worktree_open(&data);
            a_folder_made_says_nothing_of_anothers(&data);
            let work = scratch("orders-home");
            no_order_says_what_is_there_where_it_is_refused(&work, &data);
            let _ = std::fs::remove_dir_all(&work);
            return;
        }
        let Some(shaped) = ShapedHome::new() else {
            eprintln!("SKIPPED (no home can be made, and this user's own holds a Pill or is no home by its path)");
            return;
        };
        let pill = shaped.home.join(".pill");
        for (data, hub) in [(Some(pill.join("node")), None), (Some(pill.join("hub").join("local-node").join("data")), Some(pill.join("hub"))), (None, None)] {
            let mut child = std::process::Command::new(std::env::current_exe().unwrap());
            child.args(["--exact", NAME, "--nocapture"]).env(HOME, &shaped.home).env("HOME", &shaped.home).env_remove("PILL_NODE_DATA").env_remove("PILL_HUB_DATA");
            child.envs(data.iter().map(|data| ("PILL_NODE_DATA", data))).envs(hub.iter().map(|hub| ("PILL_HUB_DATA", hub)));
            let out = child.output().unwrap();
            let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
            assert!(out.status.success() && said.contains("1 passed"), "{data:?}: {said}");
        }
    }

    #[cfg(unix)]
    fn own_folder_in_the_real_layout(home: &Path, data: &Path) {
        use pill_proto::node_files::{EntryKind, FileDeleteArgs, FileMkdirArgs, FileMoveArgs};
        const OTHER: &str = "thr_01JD0000000000000000000002";
        let pill = home.join(".pill");
        let threads = data.join("threads");
        let (own, other) = (threads.join(THREAD), threads.join(OTHER));
        for folder in [own.join("empty-dir"), own.join("dir-a"), other.join("empty"), threads.join("not-a-thread")] {
            std::fs::create_dir_all(folder).unwrap();
        }
        let state = FileWriteState::with_budget(data, 1 << 20).unwrap();
        // Or this proves nothing: the folder is one only Pill's own state
        // is, and is what a node here takes it for.
        assert_eq!(std::fs::canonicalize(&own).unwrap(), own, "named as it resolves");
        assert!(pill_proto::path_is_secret(&text(&own)), "{} is no part of a home's `.pill`", own.display());
        assert!(pill_files::denied(&own) && write_path_refused(&text(&own)).is_some());

        let agent = WriteAuthority::agent(vec![THREAD.to_owned()]);
        let actor = format!("thread:{THREAD}");
        let delete_as = |authority: &WriteAuthority, path: &Path, sha: Option<String>| state.delete(&FileDeleteOrder { id: "d".into(), actor: actor.clone(), authority: authority.clone(), args: FileDeleteArgs { path: text(path), expected_sha256: sha, ..FileDeleteArgs::default() } });
        let move_as = |authority: &WriteAuthority, from: &Path, to: &Path, create_parents: bool| state.move_entry(&FileMoveOrder { id: "v".into(), actor: actor.clone(), authority: authority.clone(), args: FileMoveArgs { from: text(from), to: text(to), create_parents, ..FileMoveArgs::default() } });
        let mkdir_as = |authority: &WriteAuthority, path: &Path| state.mkdir(&FileMkdirOrder { id: "m".into(), actor: actor.clone(), authority: authority.clone(), args: FileMkdirArgs { path: text(path), parents: true } });
        let deleted = |path: &Path| delete_as(&agent, path, None);
        let moved = |from: &Path, to: &Path, create_parents: bool| move_as(&agent, from, to, create_parents);
        let made = |path: &Path| mkdir_as(&agent, path);

        // A file straight inside it, deleted while it is the one read, and kept.
        let shot = own.join("instabox-t3os-launch-1600x900.png");
        std::fs::write(&shot, b"a picture").unwrap();
        let seen = state.stat(&FileStatOrder { id: "s".into(), authority: agent.clone(), args: FileStatArgs { path: text(&shot), ..FileStatArgs::default() } }).reply.unwrap();
        assert!(delete_as(&agent, &shot, Some("0".repeat(64))).error.is_some() && shot.exists(), "not the one read");
        let gone = delete_as(&agent, &shot, Some(seen.version.sha256.clone()));
        let gone = gone.reply.unwrap_or_else(|| panic!("{:?}", gone.error));
        assert!(gone.kind == EntryKind::File && !shot.exists());
        let history = state.history(&FileHistoryOrder { id: "h".into(), authority: agent.clone(), args: FileHistoryArgs { path: text(&shot), ..FileHistoryArgs::default() } }).reply.unwrap();
        assert_eq!(history.entries.iter().map(|kept| Some(kept.snapshot_id.clone())).collect::<Vec<_>>(), [gone.snapshot_id], "kept first");
        // An empty folder.
        assert_eq!(deleted(&own.join("empty-dir")).error, None);
        assert!(!own.join("empty-dir").exists());
        // A file and a folder, moved within it.
        std::fs::write(own.join("a.png"), b"a").unwrap();
        for (from, to, create_parents) in [("a.png", "b.png", false), ("b.png", "c.png", true), ("dir-a", "dir-b", false), ("dir-b", "dir-c", true)] {
            assert_eq!(moved(&own.join(from), &own.join(to), create_parents).error, None, "{from} to {to}");
            assert!(!own.join(from).exists() && own.join(to).exists(), "{from} to {to}");
        }
        assert_eq!(std::fs::read(own.join("c.png")).unwrap(), b"a");
        // Folders made in it; it itself, there already, is left as it is.
        for path in [own.join("sub"), own.join("nested").join("child")] {
            let done = made(&path);
            assert!(done.reply.unwrap_or_else(|| panic!("{:?}", done.error)).created && path.is_dir());
        }
        let before = tree(&pill);
        let there = made(&own);
        let there = there.reply.unwrap_or_else(|| panic!("{:?}", there.error));
        assert_eq!((there.path, there.created), (text(&own), false), "as a write with `create_parents` straight inside it asks");
        assert_eq!(tree(&pill), before);

        // What stays shut, there for each to be tried on.
        for folder in [".pill-overlays", ".ssh", ".git/hooks"] {
            std::fs::create_dir_all(own.join(folder).join("empty")).unwrap();
            std::fs::write(own.join(folder).join("x"), b"x").unwrap();
        }
        for name in [".env", "deploy.pem"] {
            std::fs::write(own.join(name), b"x").unwrap();
        }
        for folder in [pill.clone(), data.to_owned(), threads.clone(), threads.join("not-a-thread"), other.clone()] {
            std::fs::write(folder.join("file.png"), b"x").unwrap();
        }
        std::os::unix::fs::symlink(&other, own.join("theirs")).unwrap();
        let before = tree(&pill);
        let refused = |error: Option<FileWriteFailure>, what: &str, path: &Path| {
            let error = error.unwrap_or_else(|| panic!("{what} {}", path.display()));
            assert_eq!(error.kind, FileWriteErrorKind::Refused, "{what} {}: {}", path.display(), error.message);
            assert_eq!(tree(&pill), before, "{what} {}: nothing changed", path.display());
            error.message
        };
        // Never the folder itself.
        refused(deleted(&own).error, "deleted", &own);
        refused(moved(&own, &own.with_file_name("thr_01JD0000000000000000000003"), false).error, "moved", &own);
        refused(moved(&own, &own.join("sub").join("in"), true).error, "moved", &own);
        // Nor in any folder but it, by a link in it neither.
        for folder in [pill.clone(), data.to_owned(), threads.clone(), threads.join("not-a-thread"), other.clone(), own.join("theirs"), own.join(".pill-overlays"), own.join(".ssh"), own.join(".git").join("hooks")] {
            let file = if folder.starts_with(&own) && !folder.ends_with("theirs") { folder.join("x") } else { folder.join("file.png") };
            let mut whys = vec![refused(deleted(&file).error, "deleted", &file)];
            for create_parents in [false, true] {
                whys.push(refused(moved(&file, &own.join("taken"), create_parents).error, "moved", &file));
                whys.push(refused(moved(&own.join("c.png"), &folder.join("put"), create_parents).error, "moved into", &folder));
                whys.push(refused(moved(&own.join("dir-c"), &folder.join("put"), create_parents).error, "moved into", &folder));
            }
            whys.push(refused(made(&folder.join("new")).error, "made in", &folder));
            whys.push(refused(made(&folder.join("new").join("deep")).error, "made in", &folder));
            whys.push(refused(made(&folder).error, "made", &folder));
            if folder == other || folder.ends_with("theirs") {
                assert!(whys.iter().all(|why| why.contains("it is in Pill's own state")), "{whys:?}");
            }
        }
        for folder in [other.join("empty"), own.join(".ssh").join("empty"), own.join(".pill-overlays"), own.join(".ssh"), own.join(".git")] {
            refused(deleted(&folder).error, "deleted", &folder);
            refused(moved(&folder, &own.join("taken"), true).error, "moved", &folder);
        }
        // Nor a file straight inside it whose name says it holds secrets.
        for name in [".env", "deploy.pem"] {
            refused(deleted(&own.join(name)).error, "deleted", &own.join(name));
            refused(moved(&own.join(name), &own.join("taken"), true).error, "moved", &own.join(name));
        }
        for name in [".env.local", "id_rsa", ".bashrc", ".ssh", ".netrc"] {
            refused(moved(&own.join("c.png"), &own.join(name), true).error, "moved to", &own.join(name));
        }
        // A lookalike of Pill's state is no thread's folder.
        let folded = PathBuf::from(text(&own).replace(".pill", ".p\u{200B}ill"));
        assert!(pill_proto::wire::write_folder_refused(&text(&folded)).is_some() && agent_refused(&state, &[THREAD.to_owned()], &folded, false).is_some());

        // Fine-grained: its own folder is its own still, and another's it
        // sees is not one it was given.
        let held = |roots: Vec<String>, thread: &str| WriteAuthority::Agent { allowed_threads: vec![THREAD.to_owned(), OTHER.to_owned()], roots: Some(roots), thread: Some(ThreadId::parse(thread).unwrap()) };
        let mine = held(Vec::new(), THREAD);
        let theirs = held(vec![text(&own.join("sub"))], OTHER);
        for why in [
            refused(delete_as(&mine, &other.join("file.png"), None).error, "deleted", &other),
            refused(move_as(&mine, &own.join("c.png"), &other.join("c.png"), true).error, "moved into", &other),
            refused(mkdir_as(&mine, &other.join("new")).error, "made in", &other),
            refused(delete_as(&theirs, &own.join("c.png"), None).error, "deleted", &own),
            refused(mkdir_as(&theirs, &own.join("new")).error, "made in", &own),
        ] {
            assert!(why.contains(OUTSIDE_ALLOWED), "{why}");
        }
        refused(delete_as(&mine, &own, None).error, "deleted", &own);
        assert!(!mkdir_as(&mine, &own).reply.unwrap().created);
        assert!(mkdir_as(&theirs, &own.join("sub").join("given")).reply.unwrap().created);
        assert_eq!(move_as(&mine, &own.join("c.png"), &own.join("d.png"), true).error, None);
        assert_eq!(delete_as(&mine, &own.join("d.png"), None).error, None);

        // Another node's data is never this one's, the same thread's too.
        let elsewhere = scratch("own-folder-elsewhere");
        std::fs::create_dir_all(elsewhere.join("node").join("threads").join(THREAD)).unwrap();
        std::fs::write(own.join("file.png"), b"x").unwrap();
        let before = tree(&pill);
        let node = FileWriteState::with_budget(&elsewhere.join("node"), 1 << 20).unwrap();
        let file = own.join("file.png");
        for error in [
            node.delete(&FileDeleteOrder { id: "d".into(), actor: actor.clone(), authority: agent.clone(), args: FileDeleteArgs { path: text(&file), ..FileDeleteArgs::default() } }).error,
            node.move_entry(&FileMoveOrder { id: "v".into(), actor: actor.clone(), authority: agent.clone(), args: FileMoveArgs { from: text(&file), to: text(&own.join("e.png")), create_parents: true, ..FileMoveArgs::default() } }).error,
            node.mkdir(&FileMkdirOrder { id: "m".into(), actor: actor.clone(), authority: agent.clone(), args: FileMkdirArgs { path: text(&own.join("new")), parents: true } }).error,
            node.mkdir(&FileMkdirOrder { id: "m".into(), actor: actor.clone(), authority: agent.clone(), args: FileMkdirArgs { path: text(&own), parents: true } }).error,
        ] {
            let error = error.expect("another node's");
            assert!(error.kind == FileWriteErrorKind::Refused && error.message.contains("Pill's own state"), "{}", error.message);
        }
        // In one way, a `.git` there too: a link at a name there, refused where
        // it lies, is not told from anything else. (In a hub's data kept here,
        // that is what it is said to be in.)
        let in_hub = data.starts_with(pill.join("hub"));
        let (refused_as, saved_as) = if in_hub { ("it is in Pill's own state", "PATH is in Pill's own state, and is never saved".to_owned()) } else { (HOLDS_KEYS, format!("PATH {NEVER_WRITTEN}")) };
        for folder in [own.clone(), own.join("name")] {
            for (path, itself) in [(folder.clone(), false), (folder.join(".git"), false), (folder.join(".git"), true), (folder.join(".git/x"), true), (folder.join("x"), true)] {
                assert_eq!(agent_refused(&node, &[THREAD.to_owned()], &path, itself).as_deref(), Some(refused_as), "{}", path.display());
            }
            for rest in ["x", ".git/x", "sub/.git/hooks/x"] {
                let why = node.never_saved_in(&node.seen(), &agent, "PATH", &folder.join(rest), false);
                assert_eq!(why.as_deref(), Some(saved_as.as_str()), "{}: {rest}", folder.display());
            }
        }
        assert_eq!(tree(&pill), before);
        #[cfg(target_os = "linux")]
        an_own_folder_is_read_from_its_top(&state, &own);
        let _ = std::fs::remove_dir_all(&elsewhere);
    }

    /// What an agent's `files_*_on_node` orders come to under one authority:
    /// each one's failure, none when it was done.
    #[cfg(unix)]
    struct Orders<'a> {
        state: &'a FileWriteState,
        authority: WriteAuthority,
    }

    #[cfg(unix)]
    impl Orders<'_> {
        const ACTOR: &'static str = "thread:t";
        const LEASE: u64 = 2;

        fn write(&self, path: &Path) -> Option<FileWriteFailure> {
            match stage(self.state, &self.authority, Self::ACTOR, &text(path), b"one") {
                Ok(token) => {
                    let done = commit(self.state, &self.authority, Self::ACTOR, &text(path), &token, Self::LEASE);
                    assert!(done.error.is_some() || matches!(done.outcome, Some(FileCommitOutcome::Committed { .. })), "{}: {:?}", path.display(), done.outcome);
                    done.error
                }
                Err(error) => Some(error),
            }
        }

        fn edit(&self, path: &Path) -> Option<FileWriteFailure> {
            use pill_proto::node_files::FileEditArgs;
            let args = FileEditArgs { path: text(path), old_text: "one".into(), new_text: "two".into(), ..FileEditArgs::default() };
            self.state.edit(&FileEditOrder { id: "e".into(), actor: Self::ACTOR.into(), authority: self.authority.clone(), lease_epoch: Self::LEASE, args }).error
        }

        fn mkdir(&self, path: &Path) -> Result<bool, FileWriteFailure> {
            use pill_proto::node_files::FileMkdirArgs;
            let done = self.state.mkdir(&FileMkdirOrder { id: "m".into(), actor: Self::ACTOR.into(), authority: self.authority.clone(), args: FileMkdirArgs { path: text(path), parents: true } });
            done.reply.map(|reply| reply.created).ok_or_else(|| done.error.unwrap())
        }

        fn mv(&self, from: &Path, to: &Path, create_parents: bool) -> Option<FileWriteFailure> {
            use pill_proto::node_files::FileMoveArgs;
            let args = FileMoveArgs { from: text(from), to: text(to), overwrite: true, create_parents, note: None };
            self.state.move_entry(&FileMoveOrder { id: "v".into(), actor: Self::ACTOR.into(), authority: self.authority.clone(), args }).error
        }

        fn delete(&self, path: &Path) -> Option<FileWriteFailure> {
            use pill_proto::node_files::FileDeleteArgs;
            self.state.delete(&FileDeleteOrder { id: "d".into(), actor: Self::ACTOR.into(), authority: self.authority.clone(), args: FileDeleteArgs { path: text(path), ..FileDeleteArgs::default() } }).error
        }
    }

    /// What the node keeps straight in a thread's own folder (the hub's
    /// skills and the record of them, the note of its worktree's git folder,
    /// its harnesses' homes) is never written, edited, moved, replaced,
    /// deleted nor made by an agent that sees the thread, held to folders or
    /// not, by any name for it; nor is the worktree itself. What is in the
    /// worktree is the thread's to change.
    #[cfg(unix)]
    #[test]
    fn what_the_node_keeps_in_a_threads_own_folder_is_no_agents_to_change() {
        let dir = scratch("node-kept");
        what_the_node_keeps_is_shut_and_its_worktree_open(&dir.join("custom"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    fn what_the_node_keeps_is_shut_and_its_worktree_open(data: &Path) {
        const KEEPER: &str = "thr_01JD0000000000000000000004";
        const STARTED: &str = "thr_01JD0000000000000000000005";
        let own = data.join("threads").join(KEEPER);
        for folder in [".pill-skills/skill", ".pill-skills/empty", ".tree.git-common", ".pill-overlays/empty", "tree/src", "dir"] {
            std::fs::create_dir_all(own.join(folder)).unwrap();
        }
        std::fs::create_dir_all(data.join("threads").join(STARTED)).unwrap();
        for file in [".pill-skills/skill/SKILL.md", ".pill-hub-skills.json", ".tree.git-common/config", ".pill-overlays/x", "tree/.git", "a.txt"] {
            std::fs::write(own.join(file), b"one").unwrap();
        }
        std::os::unix::fs::symlink(own.join(".pill-skills"), own.join("skills")).unwrap();
        let state = FileWriteState::with_budget(data, 1 << 20).unwrap();
        let held = |roots: Vec<String>, thread: &str| WriteAuthority::Agent { allowed_threads: vec![KEEPER.to_owned(), STARTED.to_owned()], roots: Some(roots), thread: Some(ThreadId::parse(thread).unwrap()) };
        // Held to no folders; to its own alone; and one given all of another's.
        let whole = [WriteAuthority::agent(vec![KEEPER.to_owned()]), held(Vec::new(), KEEPER), held(vec![text(&own)], STARTED)];
        let refused = |error: Option<FileWriteFailure>, before: &std::collections::BTreeMap<PathBuf, Option<Vec<u8>>>, what: &str, path: &Path| {
            let error = error.unwrap_or_else(|| panic!("{what} {}", path.display()));
            assert_eq!(error.kind, FileWriteErrorKind::Refused, "{what} {}: {}", path.display(), error.message);
            assert_eq!(&tree(&own), before, "{what} {}: nothing changed", path.display());
            error.message
        };
        for authority in &whole {
            let agent = Orders { state: &state, authority: authority.clone() };
            let before = tree(&own);
            let kept = [
                ".pill-skills", ".pill-skills/skill", ".pill-skills/skill/SKILL.md", ".pill-skills/empty", ".pill-skills/new", "skills/skill/SKILL.md", "skills/new",
                ".pill-hub-skills.json", ".tree.git-common", ".tree.git-common/config", ".tree.git-common/new", ".pill-overlays", ".pill-overlays/x", ".pill-overlays/empty", ".pill-overlays/new", "tree",
                // As a drive that folds case and letters reads them.
                ".PILL-Skills", ".pill-\u{17F}kills", ".Pill-Hub-Skills.JSON", ".Tree.Git-Common", "Tree",
            ];
            for name in kept {
                let path = own.join(name);
                refused(agent.write(&path), &before, "wrote", &path);
                refused(agent.edit(&path), &before, "edited", &path);
                let mut whys = vec![refused(agent.delete(&path), &before, "deleted", &path)];
                for create_parents in [false, true] {
                    whys.push(refused(agent.mv(&path, &own.join("taken"), create_parents), &before, "moved", &path));
                    whys.push(refused(agent.mv(&own.join("a.txt"), &path, create_parents), &before, "moved a file to", &path));
                    whys.push(refused(agent.mv(&own.join("dir"), &path, create_parents), &before, "moved a folder to", &path));
                }
                // The worktree is there already, for what is made in it: by
                // its name in another case too, on a drive that does not tell
                // case apart (macOS's).
                let made = agent.mkdir(&path);
                if name.eq_ignore_ascii_case("tree") && path.exists() {
                    assert_eq!((made, tree(&own)), (Ok(false), before.clone()), "{name}");
                } else {
                    assert_ne!(name, "tree");
                    whys.push(refused(made.err(), &before, "made", &path));
                }
                let why = if name.starts_with(".pill-overlays") { "keys or logins" } else { KEPT_FOR_THREAD };
                assert!(whys.iter().all(|said| said.contains(why)), "{name}: {whys:?}");
            }
            for folder in [".pill-skills", "skills", ".tree.git-common", ".pill-overlays"] {
                let path = own.join(folder).join("deep").join("er");
                refused(agent.mkdir(&path).err(), &before, "made", &path);
                refused(agent.mv(&own.join("a.txt"), &path, true), &before, "moved to", &path);
            }
            // Git's own in the worktree stays shut.
            for path in [own.join("tree").join(".git"), own.join("tree").join("src").join(".git").join("config")] {
                refused(agent.mv(&own.join("a.txt"), &path, true), &before, "moved to", &path);
                refused(agent.mkdir(&path).err(), &before, "made", &path);
            }
            let git = own.join("tree").join(".git");
            refused(agent.write(&git), &before, "wrote", &git);
            refused(agent.edit(&git), &before, "edited", &git);
            refused(agent.delete(&git), &before, "deleted", &git);
            refused(agent.mv(&git, &own.join("taken"), false), &before, "moved", &git);
        }

        // In the worktree, by each of those and by one given it alone.
        let given = held(vec![text(&own.join("tree"))], STARTED);
        for authority in whole.iter().chain([&given]) {
            let agent = Orders { state: &state, authority: authority.clone() };
            let before = tree(&own);
            let at = |name: &str| own.join("tree").join(name);
            assert_eq!(agent.mkdir(&own.join("tree")), Ok(false), "as a write with `create_parents` straight in it asks");
            assert_eq!(agent.write(&at("src/ok.txt")), None);
            assert_eq!(agent.edit(&at("src/ok.txt")), None);
            assert_eq!(std::fs::read(at("src/ok.txt")).unwrap(), b"two");
            for (from, to) in [("src/ok.txt", "ok.txt"), ("ok.txt", "sub/ok.txt"), ("sub/ok.txt", "sub/deep/ok.txt")] {
                assert_eq!(agent.mv(&at(from), &at(to), true), None, "{from} to {to}");
                assert!(!at(from).exists() && at(to).is_file(), "{from} to {to}");
            }
            assert_eq!(agent.write(&at("top.txt")), None);
            // Those names are the node's only straight in the thread's folder.
            for folder in ["newdir/deep", "tree", ".pill-skills"] {
                assert_eq!(agent.mkdir(&at(folder)), Ok(true), "{folder}");
            }
            assert_eq!(agent.mv(&at("newdir"), &at("moved"), false), None);
            for path in ["sub/deep/ok.txt", "sub/deep", "sub", "top.txt", "moved/deep", "moved", "tree", ".pill-skills"] {
                assert_eq!(agent.delete(&at(path)), None, "{path}");
            }
            refused(agent.delete(&own.join("tree")), &before, "deleted", &own.join("tree"));
            refused(agent.mv(&own.join("tree"), &own.join("tree").join("in"), true), &before, "moved", &own.join("tree"));
        }

        // Nor is it saved over by a member or the thread's own saves; its
        // version is still told, as one not to be written.
        let thread = Some(ThreadId::parse(KEEPER).unwrap());
        for authority in [WriteAuthority::Member, WriteAuthority::Scoped { roots: Vec::new(), thread }] {
            for name in [".pill-skills/skill/SKILL.md", ".pill-hub-skills.json", ".tree.git-common/config"] {
                assert!(matches!(state.target_for(&authority, &text(&own.join(name))), Err(WriteError::Refused(why)) if why.contains(KEPT_FOR_THREAD)), "{name}");
            }
            assert!(state.target_for(&authority, &text(&own.join("tree").join("src").join("ok.txt"))).is_ok());
        }
        let told = state.stat(&FileStatOrder { id: "t".into(), authority: whole[0].clone(), args: FileStatArgs { path: text(&own.join(".pill-hub-skills.json")), ..FileStatArgs::default() } });
        assert!(!told.reply.unwrap().writable);
        // Where none was made, none is put there in its place.
        let started = Orders { state: &state, authority: WriteAuthority::agent(vec![STARTED.to_owned()]) };
        for name in ["tree", "tree/x", ".pill-skills", ".tree.git-common"] {
            let path = data.join("threads").join(STARTED).join(name);
            assert!(started.mkdir(&path).unwrap_err().message.contains(KEPT_FOR_THREAD) && !path.exists(), "{name}");
        }
    }

    /// Asked to make a folder in another thread's own, by a link in one's own
    /// or by its path, an agent is told the same whatever is there: a file,
    /// one of a name never written, a folder, a link that leads nowhere, or
    /// nothing. Of a file in its own, that it is no folder.
    #[cfg(unix)]
    #[test]
    fn a_folder_made_says_nothing_of_what_another_thread_has() {
        let dir = scratch("mkdir-told");
        a_folder_made_says_nothing_of_anothers(&dir.join("custom"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    fn a_folder_made_says_nothing_of_anothers(data: &Path) {
        const MINE: &str = "thr_01JD0000000000000000000006";
        const THEIRS: &str = "thr_01JD0000000000000000000007";
        let (own, other) = (data.join("threads").join(MINE), data.join("threads").join(THEIRS));
        for folder in [own.clone(), other.join("folder"), other.join(".git")] {
            std::fs::create_dir_all(folder).unwrap();
        }
        for file in [other.join("existing_file.txt"), other.join(".bashrc"), other.join(".env"), other.join(".pill-hub-skills.json"), own.join("regular_file.txt")] {
            std::fs::write(file, b"x").unwrap();
        }
        std::os::unix::fs::symlink(other.join("gone"), other.join("dangling")).unwrap();
        std::os::unix::fs::symlink(&other, own.join("theirs")).unwrap();
        let state = FileWriteState::with_budget(data, 1 << 20).unwrap();
        let held = WriteAuthority::Agent { allowed_threads: vec![MINE.to_owned()], roots: Some(Vec::new()), thread: Some(ThreadId::parse(MINE).unwrap()) };
        for (authority, why) in [(WriteAuthority::agent(vec![MINE.to_owned()]), "it is in Pill's own state".to_owned()), (held, format!("it {OUTSIDE_ALLOWED}"))] {
            let agent = Orders { state: &state, authority };
            for folder in [own.join("theirs"), other.clone()] {
                for name in ["existing_file.txt", "existing_file.txt/sub", ".bashrc", ".env", ".git", ".pill-hub-skills.json", "folder", "folder/new", "dangling", "missing_file.txt", "missing/sub"] {
                    let path = folder.join(name);
                    let error = agent.mkdir(&path).unwrap_err();
                    assert_eq!((error.kind, error.message), (FileWriteErrorKind::Refused, format!("{} is never written: {why}", path.display())));
                }
            }
            for name in ["regular_file.txt", "regular_file.txt/sub"] {
                let error = agent.mkdir(&own.join(name)).unwrap_err();
                assert!(error.kind == FileWriteErrorKind::Refused && error.message.contains("is not a folder"), "{name}: {}", error.message);
            }
        }
        assert!(!other.join("missing").exists() && !other.join("folder").join("new").exists());
    }

    /// No order says what is there where it is refused: another thread's
    /// folder, the node's own state, a folder outside those an agent is held
    /// to, or one that holds keys, its own or elsewhere. Each is refused in the same words whatever is
    /// there, by its own path or a link of the caller's own, and changes
    /// nothing. Where the caller may write, what is in the way is said.
    #[cfg(unix)]
    #[test]
    fn a_change_refused_is_refused_alike_whatever_is_there() {
        let dir = scratch("orders-told");
        no_order_says_what_is_there_where_it_is_refused(&dir.join("work"), &dir.join("custom"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    fn no_order_says_what_is_there_where_it_is_refused(work: &Path, data: &Path) {
        use std::collections::BTreeSet;
        use std::os::unix::fs::{symlink, PermissionsExt};
        const MINE: &str = "thr_01JD0000000000000000000008";
        const THEIRS: &str = "thr_01JD0000000000000000000009";
        let shut = |path: &Path, mode: u32| std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
        for folder in [work.to_owned(), data.join("threads").join(MINE), data.join("threads").join(THEIRS), data.join("homes")] {
            std::fs::create_dir_all(folder).unwrap();
        }
        let (work, data) = (&std::fs::canonicalize(work).unwrap(), &std::fs::canonicalize(data).unwrap());
        let (own, other) = (data.join("threads").join(MINE), data.join("threads").join(THEIRS));
        let (given, vault) = (work.join("given"), work.join("vault"));
        for folder in [&own.join("folder"), &given, &vault] {
            std::fs::create_dir_all(folder).unwrap();
        }
        std::fs::write(own.join("mine.txt"), b"one").unwrap();
        // What may be at a name; `shut` may not be looked into (but by root,
        // refused the same), `astray` leads nowhere in its own folder, and no
        // drive takes a name as long as the next. The last three lead to where
        // the caller may write, to the folder they are in, and to all there is.
        let long = "n".repeat(300);
        let names = ["dir", "file", "missing", "dangling", "loop", "a", "shut", "astray", long.as_str(), "out", "dot", "root"];
        let refused_in = [&other, &data.join("homes"), &vault, &own.join(".ssh"), &work.join(".ssh")];
        for place in refused_in.into_iter().chain([&own]) {
            std::fs::create_dir_all(place.join("dir")).unwrap();
            for (name, to) in [("out", own.join("folder")), ("dot", ".".into()), ("root", "/".into())] {
                symlink(to, place.join(name)).unwrap();
            }
            std::fs::create_dir(place.join("shut")).unwrap();
            shut(&place.join("shut"), 0o000);
            std::fs::write(place.join("file"), b"one").unwrap();
            for (from, to) in [("dangling", "gone"), ("loop", "loop"), ("a", "b"), ("b", "a")] {
                symlink(place.join(to), place.join(from)).unwrap();
            }
            symlink(own.join("nowhere"), place.join("astray")).unwrap();
        }
        // The caller's own links: to the folder, straight at each of what is
        // there, and to its own folder by way of it.
        let up = |place: &Path| "../".repeat(place.components().count());
        for (n, place) in refused_in.into_iter().enumerate() {
            symlink(place, own.join(format!("in-{n}"))).unwrap();
            for (m, name) in names.iter().enumerate() {
                symlink(place.join(name), own.join(format!("to-{n}-{m}"))).unwrap();
                symlink(format!("{}/{}{}", place.join(name).display(), up(place), own.join("folder").display()), own.join(format!("by-{n}-{m}"))).unwrap();
            }
        }
        let state = FileWriteState::with_budget(data, 1 << 20).unwrap();
        let thread = || Some(ThreadId::parse(MINE).unwrap());
        let held = |roots: Vec<String>| WriteAuthority::Agent { allowed_threads: vec![MINE.to_owned()], roots: Some(roots), thread: thread() };
        let everything = || {
            let listed = |place: &Path| {
                let mut names: Vec<_> = std::fs::read_dir(place).unwrap().map(|entry| entry.unwrap().file_name()).collect();
                names.sort();
                names
            };
            refused_in.into_iter().chain([&own, &own.join("folder"), &given]).map(|place| (listed(place), std::fs::read(place.join("file")).ok())).collect::<Vec<_>>()
        };
        let before = everything();

        // What each order says of `path`, the path and its folder left out.
        let said = |authority: &WriteAuthority, path: &Path| {
            let agent = Orders { state: &state, authority: authority.clone() };
            let mut said: Vec<(&str, FileWriteFailure)> = vec![("write", agent.write(path).unwrap_or_else(|| panic!("{authority:?} wrote {}", path.display())))];
            let named = FileStatArgs { path: text(path), ..FileStatArgs::default() };
            let stat = state.stat(&FileStatOrder { id: "s".into(), authority: authority.clone(), args: named }).error;
            let history = state.history(&FileHistoryOrder { id: "h".into(), authority: authority.clone(), args: FileHistoryArgs { path: text(path), ..FileHistoryArgs::default() } }).error;
            said.extend([("stat", stat.expect("not told")), ("history", history.expect("not told"))]);
            if matches!(authority, WriteAuthority::Agent { .. }) {
                said.push(("edit", agent.edit(path).expect("not edited")));
                // (A `..` is no part of a path these take.)
                if !text(path).contains("..") {
                    said.push(("delete", agent.delete(path).expect("not deleted")));
                    for parents in [false, true] {
                        use pill_proto::node_files::FileMkdirArgs;
                        let made = state.mkdir(&FileMkdirOrder { id: "m".into(), actor: "thread:t".into(), authority: authority.clone(), args: FileMkdirArgs { path: text(path), parents } });
                        said.push((if parents { "make all" } else { "make" }, made.error.expect("not made")));
                        said.push((if parents { "move from, made" } else { "move from" }, agent.mv(path, &own.join("taken"), parents).expect("not moved")));
                        // (A file and a folder moved may be refused in words
                        // of their own: which it is, is the caller's to know.)
                        for (from, what) in [("mine.txt", ["move to", "move to, made"]), ("folder", ["folder to", "folder to, made"])] {
                            said.push((what[usize::from(parents)], agent.mv(&own.join(from), path, parents).expect("not moved")));
                        }
                    }
                }
            }
            said.into_iter()
                .map(|(what, error)| {
                    assert_eq!(error.kind, FileWriteErrorKind::Refused, "{authority:?}: {what} {}: {}", path.display(), error.message);
                    (what, error.message.replace(&text(path), "PATH").replace(&text(path.parent().unwrap()), "FOLDER"))
                })
                .collect::<Vec<_>>()
        };
        let agent = WriteAuthority::agent(vec![MINE.to_owned()]);
        let alone = held(Vec::new());
        let one = held(vec![text(&given)]);
        let scoped = WriteAuthority::Scoped { roots: vec![text(&given)], thread: thread() };
        for authority in [&agent, &alone, &one, &scoped, &WriteAuthority::Member] {
            for (n, place) in refused_in.into_iter().enumerate() {
                // Another thread's files are the member's to save; and any
                // folder of the person's is one held to none may write in.
                if (*authority == WriteAuthority::Member && n != 1) || (*authority == agent && n == 2) {
                    continue;
                }
                // (In a folder only outside those it was given, a link that
                // leads into one is a way there, as a shortcut is.)
                let names = if n == 2 { &names[..names.len() - 3] } else { &names[..] };
                let mut whys = BTreeSet::new();
                for (m, name) in names.iter().enumerate() {
                    let (to, by) = (own.join(format!("to-{n}-{m}")), own.join(format!("by-{n}-{m}")));
                    let mut paths = vec![place.join(name), place.join(name).join("x"), place.join(name).join("sub").join("x")];
                    paths.extend(["", "x", "sub/x"].map(|rest| own.join(format!("in-{n}")).join(name).join(rest).components().collect()));
                    paths.extend([to.join("x"), to.join("sub").join("x"), by.join("x"), by.join("sub").join("x")]);
                    // Its own folder, named by way of that one.
                    paths.push(PathBuf::from(format!("{}/{}{}/new", place.join(name).display(), up(place), own.join("folder").display())));
                    // (Which way each is named is the caller's own to know.)
                    for (way, path) in paths.into_iter().enumerate() {
                        whys.extend(said(authority, &path).into_iter().map(|(what, why)| (way, what, why)));
                    }
                }
                // One thing said by each order, whatever was there.
                let ways: BTreeSet<(usize, &str)> = whys.iter().map(|(way, what, _)| (*way, *what)).collect();
                assert_eq!(whys.len(), ways.len(), "{authority:?} in {}: {whys:#?}", place.display());
                let orders: BTreeSet<&str> = ways.iter().map(|(_, what)| *what).collect();
                assert_eq!(orders.len(), if matches!(authority, WriteAuthority::Agent { .. }) { 13 } else { 3 });
                assert!(!whys.iter().any(|(_, _, why)| ["not there", "not a folder", "is a link", "not a file", "os error"].iter().any(|tells| why.contains(tells))), "{whys:#?}");
                // A folder made where a link leads, straight at it.
                if matches!(authority, WriteAuthority::Agent { .. }) {
                    let agent = Orders { state: &state, authority: authority.clone() };
                    let mut whys = BTreeSet::new();
                    for (link, m) in ["to", "by"].into_iter().flat_map(|link| (0..names.len()).map(move |m| (link, m))) {
                        let link = own.join(format!("{link}-{n}-{m}"));
                        whys.insert(format!("{:?}", agent.mkdir(&link).map_err(|error| (error.kind, error.message.replace(&text(&link), "PATH")))));
                    }
                    assert!(whys.len() == 1 && whys.first().unwrap().contains("PATH is never written: it "), "{authority:?}: {whys:#?}");
                }
            }
        }
        assert_eq!(everything(), before);

        // In its own folder, or one it is given, an agent is told what is in
        // the way, as before.
        for authority in [&agent, &one] {
            let orders = Orders { state: &state, authority: authority.clone() };
            let (not_there, looped, no_folder) = ("No such file or directory", "ymbolic links", "Not a directory");
            for (name, why, changed) in [("missing/x", not_there, "its folder is not there"), ("dangling/x", not_there, "its folder is not there"), ("loop/x", looped, looped), ("a/x", looped, looped), ("file/sub/x", no_folder, no_folder)] {
                let path = own.join(name);
                for error in [orders.write(&path).unwrap(), orders.edit(&path).unwrap()] {
                    assert!(error.kind == FileWriteErrorKind::Io && error.message.starts_with(&text(&path)) && error.message.contains(why), "{name}: {error:?}");
                }
                for error in [orders.delete(&path).unwrap(), orders.mv(&own.join("mine.txt"), &path, false).unwrap()] {
                    assert!(error.message.contains(changed), "{name}: {error:?}");
                }
            }
            for error in [orders.write(&own.join("file/x")).unwrap(), orders.delete(&own.join("file/x")).unwrap()] {
                assert!(error.message.contains("its folder is not a folder"), "{error:?}");
            }
            for (name, why) in [("dangling", not_there), ("loop", looped)] {
                let error = orders.mkdir(&own.join(name)).unwrap_err();
                assert!(error.kind == FileWriteErrorKind::Io && error.message.contains(why), "{name}: {error:?}");
            }
            // By a link of its own too: one that leads nowhere is said to, and
            // one that leads where it may write is a way there.
            for link in ["to-given", "to-gone"] {
                let _ = std::fs::remove_file(own.join(link));
            }
            symlink(&given, own.join("to-given")).unwrap();
            symlink(given.join("gone"), own.join("to-gone")).unwrap();
            for error in [orders.write(&own.join("to-gone/x")).unwrap(), orders.edit(&own.join("to-gone/x")).unwrap()] {
                assert!(error.kind == FileWriteErrorKind::Io && error.message.contains(not_there), "{error:?}");
            }
            for new in [given.join("new.txt"), own.join("to-given/new.txt")] {
                assert_eq!((orders.write(&new), orders.delete(&new)), (None, None));
            }
        }
        // By way of a folder of the person's, back into its own: as any path.
        let orders = Orders { state: &state, authority: agent.clone() };
        let back = |name: &str| PathBuf::from(format!("{}/{}{}/{name}", given.display(), up(&given), own.display()));
        let error = orders.write(&back("missing/x")).unwrap();
        assert!(error.kind == FileWriteErrorKind::Io && error.message.contains("No such file"), "{error:?}");
        assert_eq!((orders.write(&back("new.txt")), orders.delete(&own.join("new.txt"))), (None, None));
        for place in refused_in.into_iter().chain([&own]) {
            shut(&place.join("shut"), 0o700);
            assert_eq!(std::fs::read_dir(place.join("shut")).unwrap().count(), 0);
        }
    }

    /// A node's `<data>/threads` linked to `away` (by `link`, what the link
    /// says), with the own folder of [`THREAD`], another thread's, and a loose
    /// file in it.
    #[cfg(unix)]
    fn link_threads(data: &Path, link: &Path, away: &Path, work: &Path) -> FileWriteState {
        use std::os::unix::fs::symlink;
        for folder in [data.to_owned(), away.join(THREAD).join("folder"), away.join(ELSE).join("dir"), work.join("folder")] {
            std::fs::create_dir_all(folder).unwrap();
        }
        symlink(link, data.join("threads")).unwrap();
        for file in [away.join(THREAD).join("mine.txt"), away.join(ELSE).join("file"), away.join("loose.txt"), work.join("mine.txt")] {
            std::fs::write(file, b"one").unwrap();
        }
        symlink(work, away.join(ELSE).join("out")).unwrap();
        symlink(away.join(ELSE), away.join(THREAD).join("in")).unwrap();
        FileWriteState::with_budget(data, 1 << 20).unwrap()
    }

    /// Another thread than [`THREAD`], which it does not see.
    #[cfg(unix)]
    const ELSE: &str = "thr_01JD0000000000000000000002";

    /// Where `<data>/threads` is a link (another disk's folder, or one beside
    /// it), the threads' folders are held as they are in the node's data, by
    /// the link and by where it leads: a thread's own is its to change, and
    /// another's, `threads` itself and what holds it are no agent's, refused
    /// in the same words whatever is there.
    #[cfg(unix)]
    #[test]
    fn threads_linked_elsewhere_are_held_as_in_the_nodes_data() {
        for (name, data, away) in [("threads-out", "node", "disk2/threads"), ("threads-beside", "node", "node/away"), ("threads-renamed", "custom", "disk2/kept")] {
            let dir = scratch(name);
            linked_threads_are_held(&dir.join("work"), &dir.join(data), &dir.join(away), &dir.join(away));
            let _ = std::fs::remove_dir_all(&dir);
        }
        // By a link that says where from its own folder.
        let dir = scratch("threads-relative");
        linked_threads_are_held(&dir.join("work"), &dir.join("node"), Path::new("../disk2/elsewhere"), &dir.join("disk2/elsewhere"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// And where the node's data is the home's `~/.pill`: that one linked to
    /// another drive too, or the threads kept elsewhere in it, where nothing
    /// else is ever read. `HOME` is the whole process's, so this runs itself
    /// again as a child for each.
    #[cfg(unix)]
    #[test]
    fn threads_linked_elsewhere_from_a_homes_pill_are_held_alike() {
        const DIR: &str = "PILL_TEST_LINKED_THREADS_DIR";
        const NAME: &str = "file_write::tests::threads_linked_elsewhere_from_a_homes_pill_are_held_alike";
        if let Some(dir) = std::env::var_os(DIR).map(PathBuf::from) {
            let pill = pill_files::expand("~/.pill");
            let away = if pill.is_symlink() { dir.join("disk2/threads") } else { pill.join("ext-threads") };
            assert!(pill_files::denied(&pill.join("ext-threads")), "or this proves nothing");
            linked_threads_are_held(&dir.join("work"), &pill.join("node"), &away, &away);
            return;
        }
        for linked in [true, false] {
            let dir = scratch(if linked { "threads-home-linked" } else { "threads-home" });
            let home = dir.join("homes").join("ana");
            std::fs::create_dir_all(&home).unwrap();
            if linked {
                std::fs::create_dir_all(dir.join("drive")).unwrap();
                std::os::unix::fs::symlink(dir.join("drive"), home.join(".pill")).unwrap();
            }
            let mut child = std::process::Command::new(std::env::current_exe().unwrap());
            child.args(["--exact", NAME, "--nocapture"]).env(DIR, &dir).env("HOME", &home).env_remove("PILL_NODE_DATA").env_remove("PILL_HUB_DATA");
            let out = child.output().unwrap();
            let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
            assert!(out.status.success() && said.contains("1 passed"), "linked {linked}: {said}");
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[cfg(unix)]
    fn linked_threads_are_held(work: &Path, data: &Path, link: &Path, away: &Path) {
        use pill_proto::node_files::FileMkdirArgs;
        use std::collections::BTreeMap;
        let state = link_threads(data, link, away, work);
        let named = data.join("threads");
        assert!(named.is_symlink() && std::fs::canonicalize(&named).unwrap() == away, "linked, or this proves nothing");
        let thread = || Some(ThreadId::parse(THREAD).unwrap());
        let held = |root: &Path| WriteAuthority::Agent { allowed_threads: vec![THREAD.to_owned()], roots: Some(vec![text(root)]), thread: thread() };
        let agent = WriteAuthority::agent(vec![THREAD.to_owned()]);
        // Given the folder that holds them all, or another thread's: no way in.
        let (disk, theirs) = (held(away.parent().unwrap()), held(&away.join(ELSE)));
        let scoped = WriteAuthority::Scoped { roots: vec![text(away.parent().unwrap())], thread: thread() };
        let stat = |authority: &WriteAuthority, path: &str| state.stat(&FileStatOrder { id: "s".into(), authority: authority.clone(), args: FileStatArgs { path: path.into(), ..FileStatArgs::default() } });
        let history = |authority: &WriteAuthority, path: &Path| state.history(&FileHistoryOrder { id: "h".into(), authority: authority.clone(), args: FileHistoryArgs { path: text(path), ..FileHistoryArgs::default() } });
        let before = (tree(away), tree(work));

        // Another thread's: nothing of it is changed, moved out, put there or told.
        for authority in [&agent, &disk, &theirs, &scoped] {
            let orders = Orders { state: &state, authority: authority.clone() };
            for folder in [away.join(ELSE), named.join(ELSE), away.join(THREAD).join("in"), named.join(THREAD).join("in")] {
                for rest in ["", "x", "sub/x"] {
                    let mut said: BTreeMap<String, Vec<String>> = BTreeMap::new();
                    for name in ["file", "dir", "out", "missing"] {
                        let path: PathBuf = folder.join(name).join(rest).components().collect();
                        let mut all = vec![("write".to_owned(), orders.write(&path)), ("stat".into(), stat(authority, &text(&path)).error), ("history".into(), history(authority, &path).error)];
                        if matches!(authority, WriteAuthority::Agent { .. }) {
                            all.extend([("edit".into(), orders.edit(&path)), ("delete".into(), orders.delete(&path))]);
                            for parents in [false, true] {
                                let made = state.mkdir(&FileMkdirOrder { id: "m".into(), actor: Orders::ACTOR.into(), authority: authority.clone(), args: FileMkdirArgs { path: text(&path), parents } });
                                all.push((format!("make {parents}"), made.error));
                                for mine in [away.join(THREAD), named.join(THREAD), work.to_owned()] {
                                    all.push((format!("move out {parents} {}", mine.display()), orders.mv(&path, &mine.join("taken"), parents)));
                                    for what in ["mine.txt", "folder"] {
                                        all.push((format!("move in {parents} {}", mine.join(what).display()), orders.mv(&mine.join(what), &path, parents)));
                                    }
                                }
                            }
                        }
                        for (order, error) in all {
                            let error = error.unwrap_or_else(|| panic!("{authority:?}: {order} {}", path.display()));
                            assert_eq!(error.kind, FileWriteErrorKind::Refused, "{authority:?}: {order} {}: {}", path.display(), error.message);
                            said.entry(order).or_default().push(error.message.replace(&text(&path), "PATH").replace(&text(path.parent().unwrap()), "FOLDER"));
                        }
                    }
                    for (order, whys) in said {
                        assert!(whys.iter().all(|why| *why == whys[0]), "{authority:?}: {order} in {} ({rest}): {whys:#?}", folder.display());
                    }
                }
            }
        }
        assert_eq!((tree(away), tree(work)), before);

        // By no hard link either.
        let hard = work.join("hard");
        std::fs::hard_link(away.join(ELSE).join("file"), &hard).unwrap();
        let orders = Orders { state: &state, authority: agent.clone() };
        for error in [orders.write(&hard), orders.edit(&hard), orders.delete(&hard), orders.mv(&hard, &work.join("taken"), false), stat(&agent, &text(&hard)).error] {
            assert_eq!(error.expect("another thread's file").kind, FileWriteErrorKind::Refused);
        }
        std::fs::remove_file(&hard).unwrap();
        // (A save refused as it is put in place stays staged, its own bytes
        // alone, until its caller drops it.)
        assert_eq!(state.abort_stages(&FileAbortStages { id: "a".into(), actor: Orders::ACTOR.into(), token: None }).error, None);
        assert_eq!((tree(away), tree(work)), before);

        // Nor the folders themselves, what holds them, or what lies loose there.
        for path in [away.join(THREAD), named.join(THREAD), away.to_owned(), named.clone(), away.parent().unwrap().to_owned(), away.join("loose.txt"), named.join("loose.txt")] {
            for error in [orders.delete(&path), orders.mv(&path, &work.join("taken"), true)] {
                let error = error.unwrap_or_else(|| panic!("changed {}", path.display()));
                assert!(error.kind == FileWriteErrorKind::Refused && error.message.contains("Pill's own state"), "{}: {}", path.display(), error.message);
            }
        }
        for folder in [away, &named] {
            for authority in [&agent, &disk, &scoped, &WriteAuthority::Member] {
                for name in ["loose.txt", "new.txt"] {
                    let orders = Orders { state: &state, authority: authority.clone() };
                    assert!(orders.write(&folder.join(name)).unwrap().message.contains("Pill's own state"), "{authority:?}: {name}");
                    assert_eq!(stat(authority, &text(&folder.join(name))).error.unwrap().kind, FileWriteErrorKind::Refused, "{authority:?}: {name}");
                }
                assert!(state.target_for(authority, &text(folder)).is_err() && stat(authority, &text(folder)).error.is_some(), "{authority:?}");
            }
            assert!(orders.mkdir(&folder.join("new")).is_err() && orders.mkdir(&folder.join("thr_01JD0000000000000000000003")).is_err());
        }
        assert_eq!((tree(away), tree(work)), before);

        // Its own is its to change, by either name; but what the node keeps
        // there, and what holds keys. (No folder of it is moved where the
        // threads are kept elsewhere in the home's `~/.pill`: by its path that
        // is Pill's own state, and no thread's folder.)
        const NO_MOVE: &str = "is never moved: it holds keys or logins";
        let stays = under_own_home(&Whereabouts::of(away)).is_some_and(|away| folder_move_refused(&away).is_some());
        assert_eq!(stays, away.ends_with(".pill/ext-threads"), "{}", away.display());
        for own in [away.join(THREAD), named.join(THREAD)] {
            for authority in [&agent, &disk, &theirs] {
                let orders = Orders { state: &state, authority: authority.clone() };
                let (new, made) = (own.join("new.txt"), own.join("made"));
                assert_eq!((orders.write(&new), orders.edit(&new)), (None, None), "{authority:?}: {}", own.display());
                assert!(stat(authority, &text(&new)).reply.unwrap().writable);
                let kept = history(authority, &new).reply.unwrap().entries;
                let args = FileRestoreArgs { path: text(&new), snapshot_id: kept[0].snapshot_id.clone(), ..FileRestoreArgs::default() };
                let back = state.restore(&FileRestoreOrder { id: "r".into(), actor: Orders::ACTOR.into(), authority: authority.clone(), lease_epoch: Orders::LEASE, args });
                assert!(back.error.is_none() && std::fs::read(&new).unwrap() == b"one", "{:?}", back.error);
                assert_eq!(orders.mkdir(&made.join("deep")), Ok(true));
                assert_eq!(orders.mv(&new, &made.join("deep/new.txt"), false), None);
                let moved = orders.mv(&made.join("deep"), &own.join("moved"), false);
                let deep = if stays { made.join("deep") } else { own.join("moved") };
                assert!(if stays { moved.is_some_and(|error| error.message.contains(NO_MOVE)) } else { moved.is_none() }, "{}", own.display());
                assert!(deep.join("new.txt").is_file() && made.join("deep").exists() == stays && own.join("moved").exists() != stays);
                for path in [deep.join("new.txt"), deep, made.clone()] {
                    assert_eq!(orders.delete(&path), None, "{}", path.display());
                }
                for (name, why) in [(pill_proto::node_files::THREAD_OVERLAYS, "keys or logins"), (".ssh", "keys or logins"), (".pill-skills", KEPT_FOR_THREAD), ("tree", KEPT_FOR_THREAD)] {
                    let path = own.join(name);
                    let folder_moved = orders.mv(&own.join("folder"), &path, false);
                    for (error, no_move) in [(orders.mkdir(&path).err(), false), (orders.delete(&path), false), (folder_moved, stays), (orders.mv(&own.join("mine.txt"), &path, false), false)] {
                        let error = error.unwrap_or_else(|| panic!("changed {}", path.display()));
                        assert!(error.message.contains(why) || (no_move && error.message.contains(NO_MOVE)), "{}: {}", path.display(), error.message);
                    }
                }
                let overlay = own.join(pill_proto::node_files::THREAD_OVERLAYS).join("auth.json");
                assert!(orders.write(&overlay).is_some() && stat(authority, &text(&overlay)).error.is_some());
            }
            for authority in [&scoped, &WriteAuthority::Member] {
                let orders = Orders { state: &state, authority: authority.clone() };
                assert_eq!(orders.write(&own.join("mine.txt")), None, "{authority:?}: {}", own.display());
                assert_eq!(stat(authority, &text(&own.join("mine.txt"))).error, None, "{authority:?}");
                assert_eq!(history(authority, &own.join("mine.txt")).error, None, "{authority:?}");
                assert!(state.target_for(authority, &text(&own.join(".pill-skills/x"))).is_err());
            }
        }
        // As a thread's own save names it, in its folder.
        assert_eq!(state.target_for(&scoped, "mine.txt").unwrap().path(), away.join(THREAD).join("mine.txt"));
        assert_eq!(stat(&scoped, "mine.txt").error, None);
        for name in ["file", "missing"] {
            let path = format!("../{ELSE}/{name}");
            assert!(state.target_for(&scoped, &path).unwrap_err().to_string().contains("Pill's own state"));
            assert_eq!(stat(&scoped, &path).error.unwrap().kind, FileWriteErrorKind::Refused);
        }
        // Any thread's is the member's.
        let member = Orders { state: &state, authority: WriteAuthority::Member };
        for path in [away.join(ELSE).join("file"), named.join(ELSE).join("dir/new.txt")] {
            assert_eq!((member.write(&path), stat(&WriteAuthority::Member, &text(&path)).error), (None, None), "{}", path.display());
        }
    }

    /// Where `threads` leads is Pill's own while its disk is away too; and
    /// where it leads to a folder that holds the node's data and a hub's as
    /// well, those are no thread's, for a member either.
    #[cfg(unix)]
    #[test]
    fn threads_linked_to_a_disk_away_or_shared_open_nothing_else() {
        let dir = scratch("threads-disk");
        let (data, work, gone) = (dir.join("node"), dir.join("work"), dir.join("away/threads"));
        for folder in [&data, &work, gone.parent().unwrap()] {
            std::fs::create_dir_all(folder).unwrap();
        }
        std::os::unix::fs::symlink(&gone, data.join("threads")).unwrap();
        std::fs::write(work.join("mine.txt"), b"one").unwrap();
        let state = FileWriteState::with_budget(&data, 1 << 20).unwrap();
        let agent = WriteAuthority::agent(vec![THREAD.to_owned()]);
        let orders = Orders { state: &state, authority: agent.clone() };
        for path in [gone.clone(), gone.join(ELSE), gone.join(ELSE).join("x")] {
            for error in [orders.mkdir(&path).err(), orders.mv(&work.join("mine.txt"), &path, true), orders.write(&path)] {
                assert!(error.unwrap().message.contains("Pill's own state"), "{}", path.display());
            }
        }
        assert!(orders.delete(gone.parent().unwrap()).unwrap().message.contains("holds Pill's own state"));
        assert!(!gone.exists() && work.join("mine.txt").is_file());

        let disk = dir.join("disk");
        let (data, hub) = (disk.join("pill/node"), disk.join("pill/hub"));
        for folder in [&data.join("homes"), &hub, &disk.join(THREAD)] {
            std::fs::create_dir_all(folder).unwrap();
        }
        std::os::unix::fs::symlink(&disk, data.join("threads")).unwrap();
        let state = FileWriteState::with_budget(&data, 1 << 20).unwrap();
        for authority in [&WriteAuthority::Member, &agent] {
            let orders = Orders { state: &state, authority: authority.clone() };
            let told = |path: &Path| state.stat(&FileStatOrder { id: "s".into(), authority: authority.clone(), args: FileStatArgs { path: text(path), ..FileStatArgs::default() } }).reply.is_some();
            for path in [data.join("store.db"), data.join("homes/auth.json"), hub.join("record.db"), hub.join("master.key")] {
                std::fs::write(&path, b"one").unwrap();
                assert!(orders.write(&path).is_some() && !told(&path), "{authority:?}: {}", path.display());
            }
            assert!(orders.write(&disk.join(THREAD).join("a.txt")).is_none() && told(&disk.join(THREAD).join("a.txt")), "{authority:?}");
        }

        // Nor is the data itself, or the hub's beside it not made yet, a file
        // of a thread's, where the folder both are in is not Pill's by name.
        for beside in ["custom", "pill"] {
            let disk = dir.join(format!("disk-{beside}"));
            let (data, hub) = (disk.join(beside).join("node"), disk.join(beside).join("hub"));
            for folder in [&data, &disk.join(THREAD), &disk.join("keys")] {
                std::fs::create_dir_all(folder).unwrap();
            }
            std::os::unix::fs::symlink(&disk, data.join("threads")).unwrap();
            let state = FileWriteState::with_budget(&data, 1 << 20).unwrap();
            let key = disk.join("keys/node.key");
            state.hold_key_file(Some(&key));
            for path in [data.clone(), data.join("store.db"), hub.clone(), hub.join("record.db")] {
                assert_eq!(thread_folder_of(&state, &text(&path)), None, "{}", path.display());
                for authority in [&WriteAuthority::Member, &agent] {
                    let why = state.target_for(authority, &text(&path)).unwrap_err().to_string();
                    assert!(why.contains("Pill's own state"), "{authority:?}: {}: {why}", path.display());
                    assert!(Orders { state: &state, authority: authority.clone() }.write(&path).is_some(), "{authority:?}: {}", path.display());
                    told_nothing(&state, authority, &path);
                }
            }
            assert!(!hub.exists());
            // Nor is it told whether the node's key, kept there too, is there.
            told_nothing(&state, &WriteAuthority::Member, &key);
            std::fs::write(&key, b"one").unwrap();
            told_nothing(&state, &WriteAuthority::Member, &key);
            let own = disk.join(THREAD).join("a.txt");
            assert_eq!(Orders { state: &state, authority: WriteAuthority::Member }.write(&own), None);
            assert_eq!(thread_folder_of(&state, &text(&own)), Some(disk.join(THREAD)));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What an order that is refused says of `path`, its names taken out.
    #[cfg(unix)]
    fn said_of(error: Option<FileWriteFailure>, path: &Path, what: &str) -> String {
        let error = error.unwrap_or_else(|| panic!("{what}: let through at {}", path.display()));
        assert_eq!(error.kind, FileWriteErrorKind::Refused, "{what}: {}: {}", path.display(), error.message);
        error.message.replace(&text(path), "PATH").replace(&text(path.parent().unwrap()), "FOLDER")
    }

    /// What each order `authority` may give at `path` says, all of them
    /// refused: files told of, and all [`changes_refused_at`] gives.
    #[cfg(unix)]
    fn refused_at(state: &FileWriteState, authority: &WriteAuthority, path: &Path, mine: &Path) -> Vec<(String, String)> {
        let named = || text(path);
        let told = [
            ("stat", state.stat(&FileStatOrder { id: "s".into(), authority: authority.clone(), args: FileStatArgs { path: named(), ..FileStatArgs::default() } }).error),
            ("history", state.history(&FileHistoryOrder { id: "h".into(), authority: authority.clone(), args: FileHistoryArgs { path: named(), ..FileHistoryArgs::default() } }).error),
        ];
        let told = told.map(|(order, error)| (order.to_owned(), said_of(error, path, &format!("{authority:?}: {order}"))));
        changes_refused_at(state, authority, path, mine).into_iter().chain(told).collect()
    }

    /// What each order `authority` may give to change something at `path` says,
    /// all of them refused: files saved, edited, put back; folders made; and
    /// both moved from there and to there (`mine`: a folder of the caller's
    /// with `mine.txt` and `folder` in it), and deleted.
    #[cfg(unix)]
    fn changes_refused_at(state: &FileWriteState, authority: &WriteAuthority, path: &Path, mine: &Path) -> Vec<(String, String)> {
        use pill_proto::node_files::FileMkdirArgs;
        let orders = Orders { state, authority: authority.clone() };
        let named = || text(path);
        let args = FileRestoreArgs { path: named(), snapshot_id: "1-0123456789ab".into(), ..FileRestoreArgs::default() };
        let mut all = vec![
            ("write".to_owned(), orders.write(path)),
            ("restore".into(), state.restore(&FileRestoreOrder { id: "r".into(), actor: Orders::ACTOR.into(), authority: authority.clone(), lease_epoch: Orders::LEASE, args }).error),
        ];
        if matches!(authority, WriteAuthority::Agent { .. }) {
            all.extend([("edit".into(), orders.edit(path)), ("delete".into(), orders.delete(path))]);
            for parents in [false, true] {
                let made = state.mkdir(&FileMkdirOrder { id: "m".into(), actor: Orders::ACTOR.into(), authority: authority.clone(), args: FileMkdirArgs { path: named(), parents } });
                all.push((format!("make {parents}"), made.error));
                all.push((format!("move out {parents}"), orders.mv(path, &mine.join("taken"), parents)));
                for what in ["mine.txt", "folder"] {
                    all.push((format!("move in {what} {parents}"), orders.mv(&mine.join(what), path, parents)));
                }
            }
        }
        all.into_iter().map(|(order, error)| (said_of(error, path, &format!("{authority:?}: {order}")), order)).map(|(why, order)| (order, why)).collect()
    }

    /// Every order at a name in `folder`, and below one, is refused in the
    /// same words whatever is there: a file, a folder, a link to where one may
    /// write, or nothing.
    #[cfg(unix)]
    fn shut(state: &FileWriteState, authority: &WriteAuthority, folder: &Path, mine: &Path) {
        alike(authority, folder, &["file", "dir", "out", "missing"], |path| refused_at(state, authority, path, mine));
    }

    /// [`shut`] to every change; that it may be told of what is there is
    /// another's to say. With the names of what is there.
    #[cfg(target_os = "linux")]
    fn never_changed(state: &FileWriteState, authority: &WriteAuthority, folder: &Path, names: &[&str], mine: &Path) {
        alike(authority, folder, names, |path| changes_refused_at(state, authority, path, mine));
    }

    #[cfg(unix)]
    fn alike(authority: &WriteAuthority, folder: &Path, names: &[&str], refused: impl Fn(&Path) -> Vec<(String, String)>) {
        for rest in ["", "x", "sub/x"] {
            let mut first: Option<Vec<(String, String)>> = None;
            for name in names {
                let path: PathBuf = folder.join(name).join(rest).components().collect();
                let said = refused(&path);
                match &first {
                    Some(first) => assert_eq!(said, *first, "{authority:?}: {} says what is there", path.display()),
                    None => first = Some(said),
                }
            }
        }
    }

    /// `authority` may save, and is told of, a file in `folder`, and an agent
    /// edit, make, move and delete there.
    #[cfg(target_os = "linux")]
    fn open_at(state: &FileWriteState, authority: &WriteAuthority, folder: &Path) {
        let orders = Orders { state, authority: authority.clone() };
        let named = format!("{authority:?}: {}", folder.display());
        let mine = folder.join("mine.txt");
        assert_eq!(orders.write(&mine), None, "{named}");
        let stat = state.stat(&FileStatOrder { id: "s".into(), authority: authority.clone(), args: FileStatArgs { path: text(&mine), ..FileStatArgs::default() } });
        assert!(stat.error.is_none() && stat.reply.is_some_and(|reply| reply.writable), "{named}: {:?}", stat.error);
        assert_eq!(state.history(&FileHistoryOrder { id: "h".into(), authority: authority.clone(), args: FileHistoryArgs { path: text(&mine), ..FileHistoryArgs::default() } }).error, None, "{named}");
        if !matches!(authority, WriteAuthority::Agent { .. }) {
            return;
        }
        let (new, made) = (folder.join("new.txt"), folder.join("made"));
        assert_eq!((orders.write(&new), orders.edit(&new)), (None, None), "{named}");
        assert_eq!(orders.mkdir(&made.join("deep")), Ok(true), "{named}");
        assert_eq!(orders.mv(&new, &made.join("deep/new.txt"), false), None, "{named}");
        assert_eq!(orders.mv(&made.join("deep"), &folder.join("moved"), false), None, "{named}");
        for path in [folder.join("moved/new.txt"), folder.join("moved"), made] {
            assert_eq!(orders.delete(&path), None, "{named}: {}", path.display());
        }
    }

    /// Runs the test `name` again as a child, in a mount namespace of its own
    /// where `mounts` (from, to) are bound one on the other, `how` (`--rbind`:
    /// with what is mounted below).
    #[cfg(target_os = "linux")]
    fn again_with_mounts(name: &str, how: &str, mounts: &[(PathBuf, PathBuf)], envs: &[(&str, &Path)]) {
        const BIND: &str = "while [ \"$1\" != -- ]; do mount \"$BIND\" \"$1\" \"$2\"; shift 2; done; shift; exec \"$@\"";
        // (Of its own: many tests may try at once, and one test twice.)
        static PROBES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let probe = scratch(&format!("mount-probe-{}-{}", name.rsplit("::").next().unwrap_or(name), PROBES.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        let args: Vec<&Path> = mounts.iter().flat_map(|(from, to)| [from.as_path(), to.as_path()]).chain([Path::new("--")]).collect();
        again_in_namespace(name, BIND, &[("BIND", Path::new(how))], &[&probe, &probe, Path::new("--")], &args, envs);
        let _ = std::fs::remove_dir_all(&probe);
    }

    /// Runs the test `name` again as a child, in a mount namespace of its own
    /// where the shell's `script`, with `args` before the child's own, makes
    /// what mounts it needs; first tried with `probe` for `args`, and nothing
    /// for a child. Passed over, and said so, where the system lets none be
    /// made; never with `PILL_REQUIRE_MOUNT_TESTS` set.
    #[cfg(target_os = "linux")]
    pub(crate) fn again_in_namespace(name: &str, script: &str, set: &[(&str, &Path)], probe: &[&Path], args: &[&Path], envs: &[(&str, &Path)]) {
        let own = |flags: &str| {
            let mut child = std::process::Command::new("unshare");
            child.args([flags, "--propagation", "private", "sh", "-ec", script, "sh"]).envs(set.iter().copied());
            child
        };
        let mut why = String::new();
        let mut may = |flags: &&str| {
            let out = own(flags).args(probe).arg("true").output();
            why += &out.as_ref().map_or_else(|err| err.to_string(), |out| format!("{flags}: {}", String::from_utf8_lossy(&out.stderr)));
            out.is_ok_and(|out| out.status.success())
        };
        let flags = ["-Urm", "-m"].into_iter().find(&mut may);
        let Some(flags) = flags else {
            assert!(std::env::var_os("PILL_REQUIRE_MOUNT_TESTS").is_none(), "{name}: no mount may be made here: {why}");
            eprintln!("SKIPPED {name}: no mount may be made here: {why}");
            return;
        };
        let mut child = own(flags);
        child.args(args).arg(std::env::current_exe().unwrap()).args(["--exact", name, "--nocapture"]);
        child.env_remove("PILL_NODE_DATA").env_remove("PILL_HUB_DATA").envs(envs.iter().copied());
        let out = child.output().unwrap();
        let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        assert!(out.status.success() && said.contains("1 passed"), "{name}: {said}");
        eprintln!("RAN {name} in a namespace of its own ({flags}): {said}");
    }

    /// Pill's state is held off by any name a mount gives it: the disk that
    /// holds it, the node's data, `threads`, another thread's folder or one
    /// deep in it, a hub's data, the node's key, or what is never read in a
    /// home, each mounted elsewhere, and in a thread's own folder too. Every
    /// caller is refused there, in the same words whatever is there, whatever
    /// folders it was given; a thread's own folder is its by its own name
    /// alone. What is not Pill's on the same disk stays open.
    #[cfg(target_os = "linux")]
    #[test]
    fn pills_state_mounted_elsewhere_is_held_as_where_it_lies() {
        state_is_held_mounted("file_write::tests::pills_state_mounted_elsewhere_is_held_as_where_it_lies", false);
    }

    /// And where `<data>/threads` is a link to another disk, mounted elsewhere
    /// too.
    #[cfg(target_os = "linux")]
    #[test]
    fn linked_threads_mounted_elsewhere_are_held_as_where_they_lie() {
        state_is_held_mounted("file_write::tests::linked_threads_mounted_elsewhere_are_held_as_where_they_lie", true);
    }

    /// A thread whose folder is a disk of its own.
    #[cfg(target_os = "linux")]
    const THIRD: &str = "thr_01JD0000000000000000000003";

    /// Lays a node's data out, `name` run again where it is mounted elsewhere.
    #[cfg(target_os = "linux")]
    fn state_is_held_mounted(name: &str, linked: bool) {
        const DIR: &str = "PILL_TEST_MOUNTED_DIR";
        if let Some(dir) = std::env::var_os(DIR).map(PathBuf::from) {
            return mounted_state_is_held(&dir);
        }
        let dir = scratch(if linked { "mounted-linked" } else { "mounted" });
        let (disk, work, home) = (dir.join("disk"), dir.join("work"), dir.join("homes/ana"));
        let data = disk.join("pill/node");
        let threads = if linked { dir.join("disk2/kept/threads") } else { data.join("threads") };
        let (own, other) = (threads.join(THREAD), threads.join(ELSE));
        let neutral = home.join(".local/share/dev.pill.app");
        let furnished = [threads.clone(), other.clone(), other.join("dir"), data.clone(), data.join("homes"), disk.join("pill/hub"), neutral.clone(), own.join(".pill-skills"), own.join(pill_proto::node_files::THREAD_OVERLAYS), own.join("tree"), own.clone(), dir.join("volumes/kept"), dir.join("volumes/third")];
        for folder in &furnished {
            std::fs::create_dir_all(folder.join("dir")).unwrap();
            std::fs::write(folder.join("file"), b"one").unwrap();
            std::os::unix::fs::symlink(&work, folder.join("out")).unwrap();
        }
        for folder in [&work, &own, &disk.join("free"), &disk.join("free/given")] {
            std::fs::create_dir_all(folder.join("folder")).unwrap();
            std::fs::write(folder.join("mine.txt"), b"one").unwrap();
        }
        std::fs::create_dir_all(home.join(".cargo/bin")).unwrap();
        std::fs::create_dir_all(disk.join("keys")).unwrap();
        std::fs::write(disk.join("keys/node.key"), b"one").unwrap();
        if linked {
            std::os::unix::fs::symlink(&threads, data.join("threads")).unwrap();
        }
        std::os::unix::fs::symlink(&threads, own.join("to-threads")).unwrap();
        std::os::unix::fs::symlink(&other, work.join("to-other")).unwrap();
        let at = dir.join("mnt");
        let mut mounts = vec![
            (disk.clone(), at.join("disk")),
            (data.clone(), at.join("data")),
            (threads.clone(), at.join("threads")),
            (other.clone(), at.join("other")),
            (other.join("dir"), at.join("deep")),
            (data.join("homes"), at.join("homes")),
            (disk.join("pill/hub"), at.join("hub")),
            (neutral.clone(), at.join("neutral")),
            (home.clone(), at.join("home")),
            (own.clone(), at.join("own")),
            (other.clone(), own.join("given")),
            (neutral.clone(), own.join("app")),
            (work.clone(), at.join("work")),
            (work.clone(), own.join("project")),
            (disk.join("free/given"), at.join("given")),
            // Disks of their own, mounted in the state and elsewhere.
            (dir.join("volumes/kept"), data.join("integrations")),
            (dir.join("volumes/kept"), at.join("volume")),
            (dir.join("volumes/third"), threads.join(THIRD)),
            (dir.join("volumes/third"), at.join("third")),
        ];
        if linked {
            mounts.push((dir.join("disk2"), at.join("disk2")));
        }
        for (_, to) in &mounts {
            std::fs::create_dir_all(to).unwrap();
        }
        std::fs::write(at.join("key"), b"").unwrap();
        mounts.push((disk.join("keys/node.key"), at.join("key")));
        again_with_mounts(name, "--bind", &mounts, &[(DIR, &dir), ("HOME", &home)]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(target_os = "linux")]
    fn mounted_state_is_held(dir: &Path) {
        let (disk, work, at) = (dir.join("disk"), dir.join("work"), dir.join("mnt"));
        let data = disk.join("pill/node");
        let threads = std::fs::canonicalize(data.join("threads")).unwrap();
        let linked = threads != data.join("threads");
        let own = threads.join(THREAD);
        assert!(at.join("other/file").is_file() && at.join("disk/pill/node/homes").is_dir(), "mounted, or this proves nothing");
        let state = FileWriteState::with_budget(&data, 1 << 20).unwrap();
        state.hold_key_file(Some(&disk.join("keys/node.key")));
        // (But the history: a save of a file refused for what it is, not for
        // where, has a folder there by then, with nothing kept in it.)
        let kept = data.join(HISTORY_FOLDER);
        let before = || {
            let mut all = [&disk, &work, &threads, &dir.join("homes")].map(|folder| tree(folder));
            all.iter_mut().for_each(|tree| tree.retain(|path, _| !path.starts_with(&kept)));
            all
        };
        let thread = || Some(ThreadId::parse(THREAD).unwrap());
        let held = |roots: &[&Path]| WriteAuthority::Agent { allowed_threads: vec![THREAD.to_owned()], roots: Some(roots.iter().map(|root| text(root)).collect()), thread: thread() };
        let scoped = |roots: &[&Path], thread: Option<ThreadId>| WriteAuthority::Scoped { roots: roots.iter().map(|root| text(root)).collect(), thread };
        let agent = WriteAuthority::agent(vec![THREAD.to_owned()]);

        // By each name of the threads: another's, loose there, this one's own
        // too, and what the node keeps in it.
        let mut shut_in: Vec<(PathBuf, PathBuf)> = Vec::new();
        let mut aliases = vec![at.join("threads"), at.join("data/threads")];
        aliases.push(if linked { at.join("disk2/kept/threads") } else { at.join("disk/pill/node/threads") });
        for alias in aliases.into_iter().filter(|alias| alias.join(ELSE).is_dir()) {
            let given = alias.clone();
            for folder in [alias.clone(), alias.join(ELSE), alias.join(THREAD), alias.join(THREAD).join(".pill-skills"), alias.join(THREAD).join(pill_proto::node_files::THREAD_OVERLAYS), alias.join(THREAD).join("tree")] {
                shut_in.push((folder, given.clone()));
            }
        }
        for folder in ["other", "deep", "data", "data/homes", "homes", "hub", "neutral", "home/.local/share/dev.pill.app", "volume", "third", "own", "own/.pill-skills", "disk/pill/node", "disk/pill/node/homes", "disk/pill/hub"] {
            shut_in.push((at.join(folder), at.join(folder.split('/').next().unwrap())));
        }
        shut_in.extend(["volumes/kept", "volumes/third"].map(|folder| (dir.join(folder), dir.join(folder))));
        // Mounted in its own folder, it is none of its own.
        shut_in.extend([(own.join("given"), own.clone()), (own.join("app"), own.clone())]);
        assert!(shut_in.len() >= 31, "{shut_in:#?}");
        let was = before();
        for (folder, given) in &shut_in {
            for authority in [agent.clone(), held(&[given]), held(&[&work, given]), scoped(&[given], thread()), scoped(&[given], None), WriteAuthority::Member, WriteAuthority::None] {
                shut(&state, &authority, folder, &work);
            }
        }
        // Nor any of those folders whole, one that holds some of it, or the
        // node's key; an allowed one no more than another.
        let mut whole: Vec<PathBuf> = shut_in.iter().map(|(folder, _)| folder.clone()).collect();
        whole.extend([at.join("disk"), at.join("disk/pill"), at.join("key"), at.join("data/threads"), at.join("threads").join(THREAD)]);
        for path in &whole {
            let orders = Orders { state: &state, authority: agent.clone() };
            for (what, error) in [("delete", orders.delete(path)), ("move", orders.mv(path, &work.join("taken"), true)), ("move in", orders.mv(&work.join("mine.txt"), path, true)), ("write", orders.write(path))] {
                let why = said_of(error, path, what);
                // (Saved over, one is no file, or holds keys, as any there.)
                assert!(why.contains("Pill's own state") || (what == "write" && (why.contains("is not a file") || why.contains("keys or logins"))), "{what}: {}: {why}", path.display());
            }
        }
        for authority in [&agent, &WriteAuthority::Member] {
            told_nothing(&state, authority, &at.join("key"));
            told_nothing(&state, authority, &at.join("key/below"));
        }
        // (A save refused as it is put in place stays staged till dropped.)
        assert_eq!(state.abort_stages(&FileAbortStages { id: "a".into(), actor: Orders::ACTOR.into(), token: None }).error, None);
        assert!(before() == was, "something of it was changed");
        assert!(tree(&kept).values().flatten().all(|held| held != b"one"), "a version of it was kept");

        // Nor is the home, or a folder of programs in it.
        let orders = Orders { state: &state, authority: agent.clone() };
        for (path, words) in [(at.join("home"), "Pill's own state"), (at.join("home/.cargo"), "a folder of programs")] {
            let why = said_of(orders.mv(&path, &work.join("taken"), false), &path, "a home");
            assert!(why.contains(words), "{}: {why}", path.display());
        }

        // An allowed folder is not moved or deleted by another name either.
        let given = disk.join("free/given");
        let orders = Orders { state: &state, authority: held(&[&given, &at]) };
        for path in [at.join("given"), at.join("disk/free/given"), at.join("disk/free")] {
            for error in [orders.delete(&path), orders.mv(&path, &at.join("work/taken"), false)] {
                let why = said_of(error, &path, "an allowed folder");
                assert!(why.contains("it is a folder this thread was allowed"), "{}: {why}", path.display());
            }
        }

        // A link is refused as a link, with no word of where it leads.
        let orders = Orders { state: &state, authority: agent.clone() };
        std::os::unix::fs::symlink(dir.join("nowhere"), work.join("to-nowhere")).unwrap();
        for path in [own.join("to-threads"), work.join("to-other"), work.join("to-nowhere"), at.join("work/to-other")] {
            for error in [orders.delete(&path), orders.mv(&path, &work.join("taken"), false), orders.write(&path)] {
                let why = said_of(error, &path, "a link");
                assert!(why.contains("is a link, never") && !why.contains("Pill"), "{}: {why}", path.display());
            }
        }

        // What is not Pill's is as open by one name as by another, and its own
        // folder is a thread's by its own, with what is mounted there of its.
        for folder in [work.clone(), at.join("work"), disk.join("free"), at.join("disk/free"), at.join("given"), own.clone(), data.join("threads").join(THREAD), own.join("project")] {
            for authority in [agent.clone(), held(&[&folder]), scoped(&[&folder], thread()), WriteAuthority::Member] {
                open_at(&state, &authority, &folder);
            }
        }
        for path in [own.clone(), own.join("tree"), own.join(".pill-skills/file")] {
            assert!(orders.delete(&path).unwrap().message.contains("Pill's own state"), "{}", path.display());
        }
    }

    /// A node's data as it lies in `dir` for a test with mounts: a home's own
    /// `~/.pill/node`, where nothing else is ever read, or on a disk of its own.
    #[cfg(target_os = "linux")]
    struct Laid {
        home: PathBuf,
        data: PathBuf,
        threads: PathBuf,
        own: PathBuf,
        other: PathBuf,
        work: PathBuf,
        /// Where things are mounted.
        at: PathBuf,
    }

    #[cfg(target_os = "linux")]
    impl Laid {
        const DIR: &str = "PILL_TEST_LAID_DIR";
        const DATA: &str = "PILL_TEST_LAID_DATA";

        fn at(dir: &Path, data: &Path) -> Laid {
            let threads = data.join("threads");
            Laid { home: dir.join("homes/ana"), data: data.to_owned(), own: threads.join(THREAD), other: threads.join(ELSE), threads, work: dir.join("work"), at: dir.join("mnt") }
        }

        /// In the child: as the parent laid it.
        fn again() -> Option<(PathBuf, Laid)> {
            let dir = std::env::var_os(Laid::DIR).map(PathBuf::from)?;
            let laid = Laid::at(&dir, &PathBuf::from(std::env::var_os(Laid::DATA).unwrap()));
            assert_eq!(pill_files::denied(&laid.threads), laid.data.starts_with(&laid.home), "or this proves nothing");
            Some((dir, laid))
        }

        /// Each way it may lie, made, `mounts` of it bound, and `name` run
        /// again there: both at once, each in folders and a namespace of its
        /// own. Where the whole machine is mounted a few times over, one alone
        /// takes minutes on a busy one.
        fn each(name: &str, called: &str, mounts: impl Fn(&Path, &Laid) -> Vec<(PathBuf, PathBuf)> + Sync) {
            std::thread::scope(|both| {
                for (way, data) in [("home", "homes/ana/.pill/node"), ("disk", "disk/pill/node")] {
                    let mounts = &mounts;
                    both.spawn(move || {
                        let dir = scratch(&format!("{called}-{way}"));
                        let laid = Laid::at(&dir, &dir.join(data));
                        laid.run(name, &dir, &mounts(&dir, &laid));
                        let _ = std::fs::remove_dir_all(&dir);
                    });
                }
            });
        }

        /// Its folders, made.
        fn lay(&self) {
            for folder in [&self.own, &self.other, &self.other.join("dir"), &self.data.join("homes"), &self.home.join(".aws"), &self.home.join(".aws/keys")] {
                self.furnish(folder);
            }
            std::fs::create_dir_all(self.work.join("folder")).unwrap();
            std::fs::write(self.work.join("mine.txt"), b"one").unwrap();
        }

        fn run(&self, name: &str, dir: &Path, mounts: &[(PathBuf, PathBuf)]) {
            self.lay();
            for (from, to) in mounts {
                if !from.starts_with("/etc") && !from.join("file").exists() && from.starts_with(dir) && *from != self.work {
                    self.furnish(from);
                }
                std::fs::create_dir_all(to).unwrap();
            }
            again_with_mounts(name, "--rbind", mounts, &[(Laid::DIR, dir), (Laid::DATA, &self.data), ("HOME", &self.home)]);
        }

        /// A file, a folder and a link to where one may write in `folder`.
        fn furnish(&self, folder: &Path) {
            std::fs::create_dir_all(folder.join("dir")).unwrap();
            std::fs::write(folder.join("file"), b"one").unwrap();
            std::os::unix::fs::symlink(&self.work, folder.join("out")).unwrap();
        }

        fn state(&self) -> FileWriteState {
            FileWriteState::with_budget(&self.data, 1 << 20).unwrap()
        }

        /// Everyone who may save, each held to `folder` where it is to any.
        fn callers(&self, folder: &Path) -> [WriteAuthority; 5] {
            let thread = || Some(ThreadId::parse(THREAD).unwrap());
            let roots = || vec![text(folder)];
            [
                WriteAuthority::agent(vec![THREAD.to_owned()]),
                WriteAuthority::Agent { allowed_threads: vec![THREAD.to_owned()], roots: Some(roots()), thread: thread() },
                WriteAuthority::Scoped { roots: roots(), thread: thread() },
                WriteAuthority::Scoped { roots: roots(), thread: None },
                WriteAuthority::Member,
            ]
        }

        /// `folder` is a thread's: open to all but one that names no thread.
        fn open(&self, state: &FileWriteState, folder: &Path) {
            for authority in self.callers(folder).iter().filter(|authority| !matches!(authority, WriteAuthority::Scoped { thread: None, .. })) {
                open_at(state, authority, folder);
            }
        }
    }

    /// What is mounted in one thread's folder shuts no thread's own: a login's
    /// folder, the system's, the home, the disk the data is on or the whole
    /// machine, in another's or in its own; and in its own, what is never read
    /// or is Pill's stays so.
    #[cfg(target_os = "linux")]
    #[test]
    fn what_is_mounted_in_a_threads_folder_shuts_no_threads_own() {
        const NAME: &str = "file_write::tests::what_is_mounted_in_a_threads_folder_shuts_no_threads_own";
        const WHAT: &str = "given";
        if let Some((_, laid)) = Laid::again() {
            let state = laid.state();
            let what = std::fs::read_link(laid.at.join(WHAT)).unwrap();
            assert!(laid.own.join(WHAT).read_dir().unwrap().next().is_some() || laid.other.join(WHAT).read_dir().unwrap().next().is_some(), "mounted, or this proves nothing");
            laid.open(&state, &laid.own);
            laid.open(&state, &laid.work);
            if laid.own.join(WHAT).read_dir().unwrap().next().is_none() {
                return;
            }
            let never = [laid.home.join(".aws/file"), laid.home.join(".aws/keys/new"), laid.other.join("file"), laid.data.join("homes/file"), laid.data.join("new"), PathBuf::from("/etc/shadow")];
            let shut: Vec<PathBuf> = never.iter().filter_map(|path| Some(laid.own.join(WHAT).join(path.strip_prefix(&what).ok()?))).collect();
            assert!(!shut.is_empty());
            for path in shut {
                for authority in laid.callers(&laid.own) {
                    assert!(state.target_for(&authority, &text(&path)).is_err(), "{authority:?}: {}", path.display());
                }
                for authority in [WriteAuthority::agent(vec![THREAD.to_owned()]), WriteAuthority::Member] {
                    told_nothing(&state, &authority, &path);
                }
            }
            return;
        }
        for (data, what) in [("homes/ana/.pill/node", "homes/ana/.aws"), ("homes/ana/.pill/node", "/etc"), ("homes/ana/.pill/node", "homes/ana"), ("homes/ana/.pill/node", "/"), ("disk/pill/node", "disk"), ("disk/pill/node", "/")] {
            for thread in [ELSE, THREAD] {
                let dir = scratch("mounted-in-thread");
                let laid = Laid::at(&dir, &dir.join(data));
                // (Joined to it, a full path is that path.)
                let what = dir.join(what);
                std::fs::create_dir_all(&laid.at).unwrap();
                std::os::unix::fs::symlink(&what, laid.at.join(WHAT)).unwrap();
                for thread in [&laid.own, &laid.other] {
                    std::fs::create_dir_all(thread.join(WHAT)).unwrap();
                }
                if what.starts_with(&dir) {
                    std::fs::create_dir_all(&what).unwrap();
                }
                laid.run(NAME, &dir, &[(what, laid.threads.join(thread).join(WHAT))]);
                let _ = std::fs::remove_dir_all(&dir);
            }
        }
    }

    /// A disk mounted in another thread's folder is that thread's by any name
    /// the folder is mounted by with it, in this thread's own folder too. A
    /// project mounted in its own, however deep, is as open as it was.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_disk_in_anothers_folder_is_its_by_the_folders_other_names() {
        const NAME: &str = "file_write::tests::a_disk_in_anothers_folder_is_its_by_the_folders_other_names";
        let Some((dir, laid)) = Laid::again() else {
            return Laid::each(NAME, "mounted-in-mounted", |dir, laid| {
                vec![
                    (dir.join("volume"), laid.other.join("vol")),
                    // Another's folder that is a disk, with disks in it.
                    (dir.join("inner"), dir.join("third/w")),
                    (dir.join("inner"), dir.join("third/dir/deep")),
                    (dir.join("third"), laid.threads.join(THIRD)),
                    (dir.join("third"), laid.at.join("third")),
                    (dir.join("third"), laid.own.join("third")),
                    (laid.other.clone(), laid.at.join("other")),
                    (laid.other.clone(), laid.own.join("given")),
                    (laid.work.clone(), laid.own.join("project")),
                    (laid.work.clone(), laid.own.join("deep/project")),
                ]
            });
        };
        let state = laid.state();
        let kept = laid.data.join(HISTORY_FOLDER);
        let all = || tree(&dir).into_iter().filter(|(path, _)| !path.starts_with(&kept)).collect::<Vec<_>>();
        let was = all();
        for folder in [laid.at.join("other"), laid.own.join("given")] {
            assert!(folder.join("vol/file").is_file(), "mounted, or this proves nothing");
            for folder in [folder.join("vol"), folder.join("vol/dir"), folder] {
                for authority in laid.callers(&folder) {
                    shut(&state, &authority, &folder, &laid.work);
                }
            }
        }
        for folder in [dir.join("third"), laid.at.join("third"), laid.own.join("third")] {
            assert!(folder.join("w/file").is_file() && folder.join("dir/deep/file").is_file(), "mounted, or this proves nothing");
            for folder in [folder.join("w"), folder.join("w/dir"), folder.join("dir/deep"), folder] {
                for authority in laid.callers(&folder) {
                    shut(&state, &authority, &folder, &laid.work);
                }
            }
        }
        assert!(all() == was, "something of it was changed");
        for folder in [laid.own.clone(), laid.own.join("deep"), laid.own.join("project"), laid.own.join("deep/project"), laid.work.clone()] {
            laid.open(&state, &folder);
        }
    }

    /// A thread's own folder that is a disk is its by its own name, with the
    /// projects mounted in it, however deep; they, and any other disk, are as
    /// open where they are, and where the whole machine is mounted elsewhere.
    #[cfg(target_os = "linux")]
    #[test]
    fn projects_in_an_own_folder_that_is_a_disk_stay_open() {
        const NAME: &str = "file_write::tests::projects_in_an_own_folder_that_is_a_disk_stay_open";
        let Some((dir, laid)) = Laid::again() else {
            return Laid::each(NAME, "mounted-own", |dir, laid| {
                // (There to be mounted on once the disk is.)
                for on in ["project", "deep/project"] {
                    std::fs::create_dir_all(dir.join("mine").join(on)).unwrap();
                }
                vec![
                    (dir.join("space"), dir.join("work/space")),
                    (dir.join("mine"), laid.own.clone()),
                    (laid.work.clone(), laid.own.join("project")),
                    (laid.work.clone(), laid.own.join("deep/project")),
                    (PathBuf::from("/"), laid.at.join("host")),
                    (PathBuf::from("/"), laid.other.join("host")),
                ]
            });
        };
        let state = laid.state();
        let host = |path: &Path| laid.at.join("host").join(path.strip_prefix("/").unwrap());
        assert!(host(&laid.other).join("file").is_file() && laid.own.join("deep/project/space/file").is_file(), "mounted, or this proves nothing");
        for folder in [laid.own.clone(), laid.own.join("deep"), laid.own.join("project"), laid.own.join("deep/project"), laid.own.join("deep/project/space"), laid.work.clone(), laid.work.join("space"), host(&laid.work), host(&laid.work.join("space"))] {
            laid.open(&state, &folder);
        }
        for folder in [dir.join("mine"), host(&laid.own), host(&laid.other), laid.other.join("host").join(laid.other.strip_prefix("/").unwrap())] {
            // (The last is another's own by its path: the member's.)
            for authority in laid.callers(&folder).iter().filter(|authority| !(folder.starts_with(&laid.other) && **authority == WriteAuthority::Member)) {
                shut(&state, authority, &folder, &laid.work);
            }
        }
    }

    /// A folder is not moved, nor deleted, with some of Pill's state or of what
    /// is never read mounted in it, a folder deep in one too; nor with what is
    /// mounted from it where Pill keeps its own. One that holds a project's
    /// mount, or is where one is mounted from, is moved as any.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_folder_takes_nothing_of_pills_with_it_by_a_mount() {
        const NAME: &str = "file_write::tests::a_folder_takes_nothing_of_pills_with_it_by_a_mount";
        let Some((dir, laid)) = Laid::again() else {
            return Laid::each(NAME, "mounted-moved", |dir, laid| {
                let work = |rest: &str| laid.work.join(rest);
                vec![
                    (laid.other.clone(), work("other/sub")),
                    (laid.other.join("dir"), work("deep/er/sub")),
                    (laid.data.join("homes"), work("homes/sub")),
                    (laid.home.join(".aws/keys"), work("keys/sub")),
                    (laid.home.clone(), work("home/sub")),
                    (dir.join("volumes/kept"), laid.data.join("integrations")),
                    (dir.join("disks/third"), laid.threads.join(THIRD)),
                    (dir.join("skills/of"), laid.own.join(".pill-skills")),
                    (dir.join("vault/keys"), laid.home.join(".ssh/keys")),
                    (dir.join("volumes/kept"), work("volume/sub")),
                    // A project's.
                    (dir.join("projects/a"), work("plain/sub")),
                    (dir.join("projects/b"), laid.own.join("project")),
                    (dir.join("projects/a"), laid.own.join("holds/project")),
                    (work("folder"), work("beside/sub")),
                ]
            });
        };
        let state = laid.state();
        for (folder, holds) in [(laid.work.join("keys"), true), (laid.work.join("home"), true), (laid.work.join("plain"), false), (laid.own.join("holds"), false)] {
            assert_eq!(Whereabouts::of(&folder).holds_denied(), holds, "{}", folder.display());
        }
        let callers = |folder: &Path| laid.callers(folder).into_iter().take(2);
        let (from_work, elsewhere) = (["other", "deep", "homes", "keys", "home", "volume"].map(|name| laid.work.join(name)), ["volumes", "disks", "skills", "vault"].map(|name| dir.join(name)));
        for path in from_work.iter().chain(&elsewhere) {
            for authority in callers(&dir) {
                let orders = Orders { state: &state, authority: authority.clone() };
                for (what, error) in [("move", orders.mv(path, &laid.work.join("taken"), false)), ("move, made", orders.mv(path, &laid.work.join("new/taken"), true)), ("delete", orders.delete(path))] {
                    let why = said_of(error, path, what);
                    // (The home holds the thread's own folder too, one it was given.)
                    assert!(why.contains("Pill's own state") || (path.ends_with("home") && why.contains("it is a folder this thread was allowed")), "{authority:?}: {what} {}: {why}", path.display());
                }
            }
        }
        assert!(laid.work.join("other/sub/file").is_file() && laid.data.join("integrations/file").is_file() && !laid.work.join("taken").exists() && !laid.work.join("new").exists());
        for (path, given) in [(laid.work.join("plain"), &laid.work), (laid.work.join("beside"), &laid.work), (dir.join("projects"), &dir), (laid.own.join("holds"), &laid.own)] {
            for authority in callers(given) {
                let orders = Orders { state: &state, authority: authority.clone() };
                let to = path.with_file_name("moved");
                assert_eq!((orders.mv(&path, &to, false), orders.mv(&to, &path, false)), (None, None), "{authority:?}: {}", path.display());
            }
        }
    }

    /// `path`, a full one, as it is in `base`.
    #[cfg(target_os = "linux")]
    fn within(base: &Path, path: &Path) -> PathBuf {
        base.join(path.strip_prefix("/").unwrap())
    }

    /// Whether a refusal says that it is for what a folder is or holds.
    #[cfg(target_os = "linux")]
    fn for_what_it_is(why: &str) -> bool {
        ["it lies in", "it holds", "it is in Pill's own state"].iter().any(|said| why.contains(said))
    }

    /// Files a caller may not change are told of all the same.
    #[cfg(target_os = "linux")]
    fn told_of(state: &FileWriteState, authority: &WriteAuthority, path: &Path) {
        let stat = state.stat(&FileStatOrder { id: "s".into(), authority: authority.clone(), args: FileStatArgs { path: text(path), ..FileStatArgs::default() } });
        assert!(stat.error.is_none() && stat.reply.is_some_and(|reply| !reply.writable), "{authority:?}: {}: {:?}", path.display(), stat.error);
        let history = state.history(&FileHistoryOrder { id: "h".into(), authority: authority.clone(), args: FileHistoryArgs { path: text(path), ..FileHistoryArgs::default() } });
        assert_eq!(history.error, None, "{authority:?}: {}", path.display());
    }

    /// What is never written is not by any name a mount gives it: the system's
    /// folders and a home's programs mounted elsewhere, or a folder mounted as
    /// one of them, in a thread's own folder too. What is there is told of as it
    /// was, and what is mounted nowhere of the kind is as open.
    #[cfg(target_os = "linux")]
    #[test]
    fn what_is_never_written_is_held_mounted_elsewhere() {
        const NAME: &str = "file_write::tests::what_is_never_written_is_held_mounted_elsewhere";
        const NAMES: [&str; 4] = ["file", "dir", "out", "missing"];
        // (Not every system has each.)
        let system = || [("/etc", "sys"), ("/etc/cron.d", "crond"), ("/usr/local/bin", "local")].into_iter().filter(|(from, _)| Path::new(from).is_dir());
        let Some((dir, laid)) = Laid::again() else {
            return Laid::each(NAME, "mounted-never-written", |dir, laid| {
                for folder in [laid.home.join("docs"), laid.home.join("bin"), laid.own.join("bin"), laid.work.join("repo/src")] {
                    laid.furnish(&folder);
                }
                let mut mounts: Vec<(PathBuf, PathBuf)> = system().map(|(from, to)| (PathBuf::from(from), laid.at.join(to))).collect();
                mounts.extend([
                    (laid.home.join(".cargo/bin"), laid.at.join("cbin")),
                    (laid.home.join(".cargo/bin"), laid.own.join("cbin")),
                    (laid.home.clone(), laid.at.join("home")),
                    (laid.work.join("repo/.git/hooks"), laid.at.join("hooks")),
                    (laid.work.join("repo/.vscode"), laid.at.join("code")),
                    // Mounted as one.
                    (dir.join("tools"), laid.home.join("go/bin")),
                    (dir.join("shared"), laid.work.join("other/.githooks")),
                    (dir.join("given"), laid.own.join("repo/.git/hooks")),
                    (dir.join("plain"), laid.own.join("project")),
                    // The whole machine, where nothing is written.
                    (PathBuf::from("/"), laid.work.join("repo/.git/chroot")),
                    (PathBuf::from("/"), laid.home.join("bin/chroot")),
                    (PathBuf::from("/"), laid.at.join("host")),
                ]);
                mounts
            });
        };
        let state = laid.state();
        assert!(laid.at.join("sys/passwd").is_file() && laid.at.join("home/.cargo/bin/file").is_file() && laid.at.join("host/etc/passwd").is_file(), "mounted, or this proves nothing");
        let mut never: Vec<(PathBuf, &[&str])> = system().map(|(_, to)| (laid.at.join(to), &["passwd", "mtab", "ssl", "missing"][..])).collect();
        never.push((laid.at.join("host/etc"), &["passwd", "missing"]));
        for folder in [
            laid.at.join("home/bin"),
            laid.at.join("home/.cargo/bin"),
            laid.at.join("cbin"),
            laid.own.join("cbin"),
            laid.at.join("hooks"),
            laid.at.join("code"),
            dir.join("tools"),
            laid.at.join("home/go/bin"),
            dir.join("shared"),
            dir.join("given"),
            within(&laid.at.join("host"), &laid.home.join("bin")),
        ] {
            never.push((folder, &NAMES));
        }
        for (folder, names) in &never {
            for authority in laid.callers(folder) {
                never_changed(&state, &authority, folder, names, &laid.work);
            }
            let why = state.target_for(&WriteAuthority::Member, &text(&folder.join("missing"))).unwrap_err().to_string();
            assert!(why.contains("is never saved: it lies in"), "{}: {why}", folder.display());
        }
        let agent = WriteAuthority::agent(vec![THREAD.to_owned()]);
        // Nor is such a folder moved whole, or one that holds it.
        let orders = Orders { state: &state, authority: agent.clone() };
        for path in [laid.at.join("sys"), laid.at.join("cbin"), laid.at.join("home/.cargo"), laid.at.join("home/.cargo/bin"), laid.at.join("hooks"), dir.join("tools"), dir.join("shared")] {
            let why = said_of(orders.mv(&path, &laid.work.join("taken"), false), &path, "moved whole");
            assert!(for_what_it_is(&why), "{}: {why}", path.display());
            assert!(!laid.work.join("taken").exists(), "{}: {why}", path.display());
        }
        for path in [laid.at.join("sys/passwd"), laid.at.join("home/bin/file"), laid.at.join("cbin/file"), dir.join("tools/file")] {
            for authority in [&agent, &WriteAuthority::Member] {
                told_of(&state, authority, &path);
            }
        }
        for folder in [laid.work.clone(), laid.work.join("repo/src"), laid.at.join("home/docs"), laid.own.clone(), laid.own.join("bin"), laid.own.join("project"), dir.join("plain"), within(&laid.at.join("host"), &laid.work)] {
            laid.open(&state, &folder);
        }
    }

    /// A folder refused for what it is says nothing of a folder never written
    /// that is mounted in it: one moved or deleted whole is refused in the same
    /// words with a `.git` mounted there as without.
    #[cfg(target_os = "linux")]
    #[test]
    fn what_is_mounted_in_a_folder_of_keys_is_not_told_of() {
        const NAME: &str = "file_write::tests::what_is_mounted_in_a_folder_of_keys_is_not_told_of";
        // (A hub's keys themselves: of what is in them the folder it lies in is
        // refused first, whatever is asked of it.)
        let keys = |dir: &Path| ["plain", "holds"].map(|hub| dir.join(hub).join("agent_managed"));
        let Some((dir, laid)) = Laid::again() else {
            return Laid::each(NAME, "mounted-in-keys", |dir, laid| {
                for folder in keys(dir) {
                    std::fs::create_dir_all(&folder).unwrap();
                    std::fs::write(folder.with_file_name("record.db"), "a hub's").unwrap();
                }
                std::fs::create_dir_all(laid.work.join("project")).unwrap();
                vec![(dir.join("given"), keys(dir)[1].join(".git")), (dir.join("given"), laid.work.join("project/.git"))]
            });
        };
        assert!(keys(&dir)[1].join(".git/file").is_file() && laid.work.join("project/.git/file").is_file(), "mounted, or this proves nothing");
        let state = laid.state();
        for authority in laid.callers(&dir).into_iter().filter(|authority| matches!(authority, WriteAuthority::Agent { .. })) {
            let orders = Orders { state: &state, authority };
            let to = laid.work.join("taken");
            for folder in keys(&dir) {
                // (Moved, it is held to what refuses a file first; moved to, not.)
                for (order, why) in [("delete", orders.delete(&folder)), ("move", orders.mv(&folder, &to, false)), ("move to", orders.mv(&laid.work.join("folder"), &folder, false))] {
                    let why = why.unwrap().message;
                    assert!(why.contains(HUB_AGENT_KEYS_UNWRITABLE), "{:?}: {order} {}: {why}", orders.authority, folder.display());
                }
            }
            // Where nothing else refuses it, it is for what is mounted there.
            let project = laid.work.join("project");
            for (order, why) in [("delete", orders.delete(&project)), ("move", orders.mv(&project, &to, false))] {
                let why = why.unwrap().message;
                assert!(for_what_it_is(&why), "{:?}: {order}: {why}", orders.authority);
            }
        }
    }

    /// A hub's keys are not changed where they were mounted before something was
    /// mounted over their folder, in the words of that one; nor those of the hub
    /// `install.sh` sets up for a user while the folder that is in is covered, and
    /// its record with it. What is in a folder of that name with no hub's record
    /// beside it is.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_hubs_keys_are_not_changed_while_something_is_mounted_over_them() {
        const NAME: &str = "file_write::tests::a_hubs_keys_are_not_changed_while_something_is_mounted_over_them";
        let Some((dir, laid)) = Laid::again() else {
            return Laid::each(NAME, "covered-keys", |dir, laid| {
                let keys = |hub: &str| dir.join(hub).join(HUB_AGENT_DIR);
                std::fs::create_dir_all(dir.join("hub")).unwrap();
                std::fs::write(dir.join("hub/record.db"), "a hub's").unwrap();
                let share = laid.home.join(".local/share");
                let own = [(share.join("pill-hub").join(HUB_AGENT_DIR).join("p"), laid.work.join("own")), (dir.join("given"), share)];
                ["hub", "docs"].iter().flat_map(|hub| [(keys(hub).join("p"), laid.work.join(hub)), (dir.join("given"), keys(hub))]).chain(own).collect()
            });
        };
        let (keys, own, docs) = (laid.work.join("hub"), laid.work.join("own"), laid.work.join("docs"));
        assert!(own.join("file").is_file() && !laid.home.join(".local/share/pill-hub").exists(), "mounted, or this proves nothing");
        for folder in [&keys, &docs] {
            assert!(folder.join("file").is_file() && !dir.join(folder.file_name().unwrap()).join(HUB_AGENT_DIR).join("p").exists(), "mounted, or this proves nothing");
        }
        let state = laid.state();
        for authority in laid.callers(&dir).into_iter().filter(|authority| matches!(authority, WriteAuthority::Agent { .. })) {
            let orders = Orders { state: &state, authority };
            for keys in [&keys, &own] {
                let (file, folder, to) = (keys.join("file"), keys.join("dir"), laid.work.join("taken"));
                for (order, why) in [
                    ("write", orders.write(&file)),
                    ("edit", orders.edit(&file)),
                    ("make", orders.mkdir(&keys.join("new")).err()),
                    ("delete", orders.delete(&file)),
                    ("delete a folder", orders.delete(&folder)),
                    ("move a folder", orders.mv(&folder, &to, false)),
                    ("move to", orders.mv(&laid.work.join("folder"), &folder, false)),
                ] {
                    let why = why.unwrap_or_else(|| panic!("{:?}: {}: {order}: done", orders.authority, keys.display())).message;
                    assert!(why.contains(HUB_AGENT_KEYS_UNWRITABLE), "{:?}: {}: {order}: {why}", orders.authority, keys.display());
                }
            }
            for (order, why) in [("write", orders.write(&docs.join("file"))), ("edit", orders.edit(&docs.join("file")))] {
                assert!(why.is_none(), "{:?}: {order}: {}", orders.authority, why.unwrap().message);
            }
        }
    }

    /// Nor does one of keys or logins say that anything is mounted in it, Pill's
    /// own data or a project, by the folder it lies in or by a link to that: moved,
    /// moved onto or deleted. A folder above it goes with neither.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_folder_of_logins_says_not_that_something_is_mounted_in_it() {
        const NAME: &str = "file_write::tests::a_folder_of_logins_says_not_that_something_is_mounted_in_it";
        const FOLDERS: [&str; 3] = [".config/gh", ".local/share/pill", ".ssh"];
        const HOW: [&str; 3] = ["plain", "holds", "pills"];
        let Some((dir, laid)) = Laid::again() else {
            return Laid::each(NAME, "mounted-in-logins", |dir, laid| {
                std::fs::create_dir_all(&laid.own).unwrap();
                for how in HOW {
                    for folder in FOLDERS.map(|folder| laid.work.join(how).join(folder)) {
                        std::fs::create_dir_all(&folder).unwrap();
                        let _ = std::os::unix::fs::symlink(folder.parent().unwrap(), laid.own.join(format!("{how}-{}", folder.file_name().unwrap().to_string_lossy())));
                    }
                }
                let on = |how: &str, from: &Path| FOLDERS.map(|folder| (from.to_owned(), laid.work.join(how).join(folder).join("on")));
                on("holds", &dir.join("given")).into_iter().chain(on("pills", &laid.other)).collect()
            });
        };
        let state = laid.state();
        for authority in laid.callers(&dir).into_iter().filter(|authority| matches!(authority, WriteAuthority::Agent { .. })) {
            let orders = Orders { state: &state, authority };
            let (to, folder) = (laid.work.join("taken"), laid.work.join("folder"));
            for of in FOLDERS {
                let name = Path::new(of).file_name().unwrap();
                let said = HOW.map(|how| {
                    let straight = laid.work.join(how).join(of);
                    assert_eq!(straight.join("on/file").is_file(), how != "plain", "mounted, or this proves nothing");
                    let linked = laid.own.join(format!("{how}-{}", name.to_string_lossy())).join(name);
                    [&straight, &linked].map(|path| [orders.delete(path), orders.mv(path, &to, false), orders.mv(&folder, path, true)].map(|why| said_of(why, path, how)))
                });
                assert!(said.iter().all(|one| *one == said[0]), "{:?}: {of}: {said:#?}", orders.authority);
                assert!(said[0][1].iter().all(|why| why.contains("it holds keys or logins")), "{:?}: {of}: {said:#?}", orders.authority);
            }
            for how in &HOW[1..] {
                for why in [orders.delete(&laid.work.join(how)), orders.mv(&laid.work.join(how), &to, false)] {
                    // (Where that data lies in a home's `.pill`, as what holds keys.)
                    let why = why.unwrap().message;
                    assert!(why.contains("it holds") && why.contains("Pill's own state"), "{:?}: {how}: {why}", orders.authority);
                }
            }
        }
    }

    /// Nor does a folder further above, not moved for its path (`.local/share`, for
    /// the `pill` in it): moved or moved onto, by a link to the one it lies in too,
    /// it is refused in one way with nothing mounted in there, with a project or with
    /// another thread's folder.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_folder_not_moved_for_its_path_says_not_that_something_is_mounted_in_it() {
        const NAME: &str = "file_write::tests::a_folder_not_moved_for_its_path_says_not_that_something_is_mounted_in_it";
        const FOLDERS: [(&str, &str, &str); 3] = [(".local", "share", "pill"), ("", ".local", "share/pill"), ("", ".config", "gh")];
        const HOW: [&str; 3] = ["plain", "holds", "pills"];
        let Some((dir, laid)) = Laid::again() else {
            return Laid::each(NAME, "mounted-further-in", |dir, laid| {
                std::fs::create_dir_all(&laid.own).unwrap();
                let mut mounts = Vec::new();
                for how in HOW {
                    for (n, (above, name, keys)) in FOLDERS.iter().enumerate() {
                        let above = laid.work.join(format!("{how}-{n}")).join(above);
                        std::fs::create_dir_all(above.join(name).join(keys)).unwrap();
                        std::os::unix::fs::symlink(&above, laid.own.join(format!("{how}-{n}"))).unwrap();
                        let from = match how {
                            "plain" => continue,
                            "holds" => dir.join("given"),
                            _ => laid.other.clone(),
                        };
                        mounts.push((from, above.join(name).join(keys).join("on")));
                    }
                }
                mounts
            });
        };
        let state = laid.state();
        for authority in laid.callers(&dir).into_iter().filter(|authority| matches!(authority, WriteAuthority::Agent { .. })) {
            let orders = Orders { state: &state, authority };
            for (n, (above, name, keys)) in FOLDERS.iter().enumerate() {
                let said = HOW.map(|how| {
                    let straight = laid.work.join(format!("{how}-{n}")).join(above).join(name);
                    let on = straight.join(keys).join("on");
                    assert_eq!(on.is_dir() && std::fs::read_dir(&on).unwrap().next().is_some(), how != "plain", "mounted, or this proves nothing");
                    let linked = laid.own.join(format!("{how}-{n}")).join(name);
                    [&straight, &linked].map(|path| [orders.mv(path, &laid.work.join("taken"), false), orders.mv(&laid.work.join("folder"), path, true)].map(|why| said_of(why, path, how)))
                });
                assert!(said.iter().all(|one| *one == said[0]), "{:?}: {name}: {said:#?}", orders.authority);
                assert!(said[0].iter().flatten().all(|why| why.contains("it holds, or would hold, a folder that is never written")), "{:?}: {name}: {said:#?}", orders.authority);
            }
        }
    }

    /// Nor does one say so of the node's own state, by its straight path either: its
    /// threads' folders, its data, what holds that or the whole machine, each
    /// mounted there alone (one of them there shuts the thread's own folder, so
    /// the links are elsewhere). Moved, moved onto by a folder or a file, or
    /// deleted, it is refused as one with nothing mounted in it: deleted, as not
    /// empty. A folder above it, not refused for its path, goes with none of them.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_folder_refused_for_its_path_says_not_that_the_nodes_own_is_mounted_in_it() {
        const NAME: &str = "file_write::tests::a_folder_refused_for_its_path_says_not_that_the_nodes_own_is_mounted_in_it";
        const FOLDERS: [(&str, &str, &str); 3] = [(".local", "share", "pill"), ("", ".local", "share/pill"), ("", ".config", "gh")];
        const HOW: [&str; 2] = ["plain", "holds"];
        let Some((dir, laid)) = Laid::again() else {
            for data in ["homes/ana/.pill/node", "disk/pill/node"] {
                for what in ["given", "threads", "data", "above", "machine"] {
                    let dir = scratch("mounted-nodes-own");
                    let laid = Laid::at(&dir, &dir.join(data));
                    let from = match what {
                        "given" => dir.join("given"),
                        "threads" => laid.threads.clone(),
                        "data" => laid.data.clone(),
                        "above" => laid.data.parent().unwrap().parent().unwrap().to_owned(),
                        _ => PathBuf::from("/"),
                    };
                    let mut mounts = Vec::new();
                    for how in HOW {
                        for (n, (above, name, keys)) in FOLDERS.iter().enumerate() {
                            let above = laid.work.join(format!("{how}-{n}")).join(above);
                            std::fs::create_dir_all(above.join(name).join(keys)).unwrap();
                            std::os::unix::fs::symlink(&above, laid.work.join(format!("to-{how}-{n}"))).unwrap();
                            if how == "holds" {
                                mounts.push((from.clone(), above.join(name).join(keys).join("on")));
                            }
                        }
                    }
                    laid.run(NAME, &dir, &mounts);
                    let _ = std::fs::remove_dir_all(&dir);
                }
            }
            return;
        };
        let state = laid.state();
        for authority in laid.callers(&dir).into_iter().filter(|authority| matches!(authority, WriteAuthority::Agent { .. })) {
            let orders = Orders { state: &state, authority };
            let (to, folder, file) = (laid.work.join("taken"), laid.work.join("folder"), laid.work.join("mine.txt"));
            for (n, (above, name, keys)) in FOLDERS.iter().enumerate() {
                let said = HOW.map(|how| {
                    let straight = laid.work.join(format!("{how}-{n}")).join(above).join(name);
                    let on = straight.join(keys).join("on");
                    assert_eq!(on.is_dir() && std::fs::read_dir(&on).unwrap().next().is_some(), how == "holds", "mounted, or this proves nothing");
                    let linked = laid.work.join(format!("to-{how}-{n}")).join(name);
                    [&straight, &linked].map(|path| [orders.delete(path), orders.mv(path, &to, false), orders.mv(&folder, path, true), orders.mv(&file, path, false)].map(|why| said_of(why, path, how)))
                });
                assert_eq!(said[1], said[0], "{:?}: {name}", orders.authority);
                for [delete, out, onto, file] in &said[0] {
                    assert!(delete.ends_with("PATH is not empty: delete its files first"), "{name}: {delete}");
                    assert!([out, onto].iter().all(|why| why.contains("it holds, or would hold, a folder that is never written")), "{name}: {out}; {onto}");
                    assert!(file.contains("is not a file"), "{name}: {file}");
                }
                let whole = laid.work.join(format!("holds-{n}"));
                for why in [orders.delete(&whole), orders.mv(&whole, &to, false)] {
                    let why = said_of(why, &whole, "holds");
                    // (Mounted there, a folder this caller was allowed.)
                    assert!(for_what_it_is(&why) || why.contains("or holds one"), "{:?}: {why}", orders.authority);
                }
            }
            assert!(folder.is_dir() && file.is_file() && !to.exists(), "nothing changed");
        }
    }

    /// One never moved for its path is an agent's to delete once it is empty, as
    /// any folder of a project's; but not where it is mounted as something of
    /// Pill's, as a folder of the home's that is never moved, or as one the caller
    /// was allowed, which would go with it.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_folder_never_moved_for_its_path_is_deleted_empty_unless_it_is_pills() {
        const NAME: &str = "file_write::tests::a_folder_never_moved_for_its_path_is_deleted_empty_unless_it_is_pills";
        let Some((dir, laid)) = Laid::again() else {
            return Laid::each(NAME, "mounted-empty", |_, laid| {
                vec![
                    (laid.work.join("from/.local/share"), laid.data.join("integrations")),
                    (laid.work.join("home/.local/share"), laid.home.join(".config")),
                    (laid.work.join("lent/.config"), laid.work.join("given")),
                ]
            });
        };
        let state = laid.state();
        let [from, home, lent] = ["from/.local/share", "home/.local/share", "lent/.config"].map(|name| laid.work.join(name));
        for (from, on) in [(&from, laid.data.join("integrations")), (&home, laid.home.join(".config")), (&lent, laid.work.join("given"))] {
            assert!(on.join("file").is_file(), "mounted, or this proves nothing");
            std::fs::remove_dir(from.join("dir")).unwrap();
            for name in ["file", "out"] {
                std::fs::remove_file(from.join(name)).unwrap();
            }
        }
        // (One held to where it is mounted, and to the folder it is in.)
        let roots = Some(["lent", "given"].map(|name| text(&laid.work.join(name))).to_vec());
        let held = Orders { state: &state, authority: WriteAuthority::Agent { allowed_threads: vec![THREAD.to_owned()], roots, thread: Some(ThreadId::parse(THREAD).unwrap()) } };
        let why = held.delete(&lent).unwrap().message;
        assert!(why.contains("or holds one") && lent.is_dir(), "{why}");
        for authority in laid.callers(&dir).into_iter().filter(|authority| matches!(authority, WriteAuthority::Agent { .. })) {
            let orders = Orders { state: &state, authority };
            for name in [".local/share", ".local", ".config", ".claude", ".codex"] {
                let folder = laid.work.join("empty").join(name);
                assert!(folder_move_refused(&text(&folder)).is_some(), "{name}");
                std::fs::create_dir_all(folder.join("sub")).unwrap();
                assert!(orders.delete(&folder).unwrap().message.contains("is not empty"), "{name}");
                std::fs::remove_dir(folder.join("sub")).unwrap();
                assert_eq!(orders.delete(&folder), None, "{name}");
                assert!(!folder.exists(), "{name}");
            }
            let why = orders.delete(&from).unwrap().message;
            assert!(why.contains("Pill's own state") && from.is_dir(), "{:?}: {why}", orders.authority);
            let why = orders.delete(&home).expect("not deleted");
            assert!(why.kind == FileWriteErrorKind::Refused && home.is_dir(), "{:?}: {why:?}", orders.authority);
        }
    }

    /// A disk mounted where nothing is read, or in Pill's data, is shut by the
    /// path it is mounted from. A project's in a thread's own folder is not,
    /// where that lies in `~/.pill` either; nor is the whole machine, or what is
    /// on it, by being mounted there: only by the way through there.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_disk_of_keys_is_shut_where_it_is_from_and_the_machine_is_not() {
        const NAME: &str = "file_write::tests::a_disk_of_keys_is_shut_where_it_is_from_and_the_machine_is_not";
        let overlays = |laid: &Laid| laid.other.join(pill_proto::node_files::THREAD_OVERLAYS);
        let Some((dir, laid)) = Laid::again() else {
            return Laid::each(NAME, "mounted-keys", |dir, laid| {
                laid.furnish(&laid.work);
                // (There to be mounted on once the disk is.)
                std::fs::create_dir_all(dir.join("ovl/x")).unwrap();
                vec![
                    (dir.join("vault/keys"), laid.home.join(".aws/keys")),
                    (dir.join("vault/keys"), laid.own.join("lent")),
                    (dir.join("projects/a"), laid.own.join("proj")),
                    (dir.join("volumes/kept"), laid.data.join("integrations")),
                    (dir.join("volumes/third"), laid.threads.join(THIRD)),
                    (dir.join("ovl"), overlays(laid)),
                    (PathBuf::from("/"), laid.data.join("homes/x")),
                    (PathBuf::from("/"), overlays(laid).join("x")),
                    (PathBuf::from("/"), laid.home.join(".aws/x")),
                ]
            });
        };
        let state = laid.state();
        let machines = [laid.data.join("homes/x"), overlays(&laid).join("x"), laid.home.join(".aws/x")];
        assert!(machines.iter().all(|at| within(at, &laid.work).join("mine.txt").is_file()) && laid.home.join(".aws/keys/file").is_file(), "mounted, or this proves nothing");
        for folder in [laid.work.clone(), dir.join("projects/a"), laid.own.clone(), laid.own.join("proj")] {
            laid.open(&state, &folder);
        }
        open_at(&state, &WriteAuthority::Scoped { roots: vec![text(&laid.work)], thread: None }, &laid.work);
        let mut closed: Vec<PathBuf> = ["vault/keys", "vault/keys/dir", "volumes/kept", "volumes/third", "ovl"].map(|folder| dir.join(folder)).to_vec();
        closed.push(laid.own.join("lent"));
        closed.extend(machines.iter().map(|at| within(at, &laid.work)));
        for folder in closed {
            for authority in laid.callers(&folder) {
                shut(&state, &authority, &folder, &laid.work);
            }
        }
        let orders = Orders { state: &state, authority: WriteAuthority::agent(vec![THREAD.to_owned()]) };
        for path in [dir.join("vault"), dir.join("vault/keys"), dir.join("volumes")] {
            for error in [orders.mv(&path, &laid.work.join("taken"), false), orders.delete(&path)] {
                let why = said_of(error, &path, "whole");
                assert!(for_what_it_is(&why), "{}: {why}", path.display());
            }
        }
    }

    /// Makes an overlay of `lowerdir` `$1`, `upperdir` `$2` and `workdir` `$3`
    /// at `$4`: in a user's own namespace what it notes of files is a user's.
    #[cfg(target_os = "linux")]
    pub(crate) const OVERLAY: &str = "ovl() { mkdir -p \"$2\" \"$3\" \"$4\"; o=\"lowerdir=$1,upperdir=$2,workdir=$3\"; mount -t overlay overlay -o \"$o,userxattr\" \"$4\" 2>/dev/null || mount -t overlay overlay -o \"$o\" \"$4\"; }\n";

    /// A folder is not moved with a disk mounted in it some of which is mounted
    /// where Pill keeps its own, or where nothing is read; with one a thread's
    /// project is on, it is.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_folder_above_a_disk_takes_what_is_mounted_from_the_disk() {
        const NAME: &str = "file_write::tests::a_folder_above_a_disk_takes_what_is_mounted_from_the_disk";
        const SCRIPT: &str = "for at in \"$2\" \"$3\" \"$4\"; do shift; \
             n=$((${n:-0} + 1)); vol=\"$D/srv/$n/vol\"; mkdir -p \"$vol\" \"$at\"; mount -t tmpfs tmpfs \"$vol\"; mkdir \"$vol/sub\"; echo one >\"$vol/sub/file\"; mount --bind \"$vol/sub\" \"$at\"; done; \
             shift; exec \"$@\"";
        if let Some((dir, laid)) = Laid::again() {
            let state = laid.state();
            assert!(laid.data.join("integrations/file").is_file() && laid.home.join(".aws/keys/file").is_file() && laid.own.join("project/file").is_file(), "mounted, or this proves nothing");
            for authority in laid.callers(&dir).into_iter().take(2) {
                let orders = Orders { state: &state, authority: authority.clone() };
                for name in ["1", "2"] {
                    let path = dir.join("srv").join(name);
                    for error in [orders.mv(&path, &dir.join("srv/taken"), false), orders.delete(&path)] {
                        let why = said_of(error, &path, "above a disk");
                        assert!(why.contains("Pill's own state"), "{authority:?}: {}: {why}", path.display());
                    }
                    assert!(path.join("vol/sub/file").is_file());
                }
                let (path, to) = (dir.join("srv/3"), dir.join("srv/moved"));
                assert_eq!((orders.mv(&path, &to, false), orders.mv(&to, &path, false)), (None, None), "{authority:?}");
            }
            return;
        }
        for data in ["homes/ana/.pill/node", "disk/pill/node"] {
            let (dir, probe) = (scratch("above-a-disk"), scratch("above-a-disk-probe"));
            let laid = Laid::at(&dir, &dir.join(data));
            laid.lay();
            let script = format!("D=\"$1\"; {SCRIPT}");
            let ons = [laid.data.join("integrations"), laid.home.join(".aws/keys"), laid.own.join("project")];
            let probed = ["a", "b", "c"].map(|on| probe.join(on));
            again_in_namespace(NAME, &script, &[], &[&probe, &probed[0], &probed[1], &probed[2]], &[&dir, &ons[0], &ons[1], &ons[2]], &[(Laid::DIR, &dir), (Laid::DATA, &laid.data), ("HOME", &laid.home)]);
            let _ = (std::fs::remove_dir_all(&dir), std::fs::remove_dir_all(&probe));
        }
    }

    /// A machine whose `/` is an overlay, as a cloud sandbox's is, the disk its
    /// changes are kept on mounted in it: what is Pill's, never read or never
    /// written is no more to be had by the layers' own paths, there yet or not,
    /// by a mount of one, or by moving what holds one. All else there is open.
    #[cfg(target_os = "linux")]
    #[test]
    fn what_is_held_is_held_in_the_layers_of_the_whole_machine() {
        const NAME: &str = "file_write::tests::what_is_held_is_held_in_the_layers_of_the_whole_machine";
        // The system's programs are the machine's own; `/` is made of `low`
        // (and `base`) and `upper`, on a disk mounted at the same path in it.
        const SCRIPT: &str = "D=\"$1\"; EXE=\"$2\"; DATA=\"$3\"; shift 3; M=\"$D/machine\"; RW=\"$D/rw\"\n\
             mkdir -p \"$M\" \"$RW\"; mount -t tmpfs tmpfs \"$RW\"\n\
             mkdir -p \"$RW/low/etc\" \"$RW/low/tmp\" \"$RW/low/var/tmp\" \"$RW/low$D/work\" \"$RW/base/srv\"\n\
             for file in passwd group nsswitch.conf ld.so.cache ld.so.conf; do [ ! -f \"/etc/$file\" ] || cp \"/etc/$file\" \"$RW/low/etc/\"; done; echo one >\"$RW/low/etc/shadow\"\n\
             for top in bin sbin lib lib32 lib64; do [ ! -L \"/$top\" ] || cp -P \"/$top\" \"$RW/low/\"; done\n\
             ovl \"$RW/low:$RW/base\" \"$RW/upper\" \"$RW/kept\" \"$M\"\n\
             for top in /usr /bin /sbin /lib /lib32 /lib64 /proc /dev \"$EXE\"; do if [ -d \"$top\" ] && [ ! -L \"$top\" ]; then mkdir -p \"$M$top\"; mount --rbind \"$top\" \"$M$top\"; fi; done\n\
             mkdir -p \"$M$RW\" \"$M$D/alias\"; mount --rbind \"$RW\" \"$M$RW\"; mount --bind \"$RW/upper\" \"$M$D/alias\"\n\
             mkdir -p \"$M$DATA/homes/x\"; mount --bind \"$RW\" \"$M$DATA/homes/x\"\n\
             exec chroot \"$M\" \"$@\"";
        let Some((dir, laid)) = Laid::again() else {
            for data in ["homes/ana/.pill/node", "disk/pill/node"] {
                let (dir, probe) = (scratch("machine"), scratch("machine-probe"));
                let laid = Laid::at(&dir, &dir.join(data));
                let exe = std::env::current_exe().unwrap().parent().unwrap().to_owned();
                again_in_namespace(NAME, &format!("{OVERLAY}{SCRIPT}"), &[], &[&probe, &exe, &probe.join("data")], &[&dir, &exe, &laid.data], &[(Laid::DIR, &dir), (Laid::DATA, &laid.data), ("HOME", &laid.home)]);
                let _ = (std::fs::remove_dir_all(&dir), std::fs::remove_dir_all(&probe));
            }
            return;
        };
        laid.lay();
        let keys = dir.join("keys/node.key");
        std::fs::create_dir_all(keys.parent().unwrap()).unwrap();
        std::fs::write(&keys, b"one").unwrap();
        for folder in [laid.home.join(".ssh"), laid.home.join("bin"), laid.work.join("repo/.git/hooks")] {
            laid.furnish(&folder);
        }
        let state = laid.state();
        state.hold_key_file(Some(&keys));
        let (upper, alias, low) = (dir.join("rw/upper"), dir.join("alias"), dir.join("rw/low"));
        for base in [&upper, &alias] {
            assert!(within(base, &laid.other).join("file").is_file(), "an overlay with its layers there, or this proves nothing");
        }
        assert!(Path::new("/etc/shadow").is_file() && low.join("etc/shadow").is_file() && laid.data.join("homes/x/upper").is_dir());
        let agent = WriteAuthority::agent(vec![THREAD.to_owned()]);
        let was = tree(&within(&upper, &dir));
        for base in [&upper, &alias, &low] {
            for folder in [laid.other.clone(), laid.data.join("homes"), laid.data.clone(), laid.own.clone(), laid.home.join(".ssh"), laid.home.join(".aws/keys")] {
                let folder = within(base, &folder);
                for authority in laid.callers(&folder) {
                    shut(&state, &authority, &folder, &laid.work);
                }
            }
            for (folder, names) in [(Path::new("/etc"), ["passwd", "missing"]), (laid.home.join("bin").as_path(), ["file", "missing"])] {
                let folder = within(base, folder);
                for authority in laid.callers(&folder) {
                    never_changed(&state, &authority, &folder, &names, &laid.work);
                }
            }
            for authority in [&agent, &WriteAuthority::Member] {
                for path in [Path::new("/etc/shadow"), &keys, &laid.home.join(".ssh/file")] {
                    told_nothing(&state, authority, &within(base, path));
                }
            }
            // Nor any folder that holds some of it.
            let orders = Orders { state: &state, authority: agent.clone() };
            for path in [base.clone(), within(base, &dir), within(base, &laid.home), within(base, &laid.data), base.join("etc")] {
                for error in [orders.mv(&path, &laid.work.join("taken"), false), orders.delete(&path)] {
                    said_of(error, &path, "a layer's folder");
                }
            }
        }
        let orders = Orders { state: &state, authority: agent.clone() };
        for error in [orders.mv(&dir.join("rw"), &laid.work.join("taken"), false), orders.delete(&dir.join("rw"))] {
            assert!(said_of(error, &dir.join("rw"), "the layers' disk").contains("Pill's own state"));
        }
        assert_eq!(state.abort_stages(&FileAbortStages { id: "a".into(), actor: Orders::ACTOR.into(), token: None }).error, None);
        let mut now = tree(&within(&upper, &dir));
        now.retain(|path, _| was.contains_key(path) || !path.starts_with(within(&upper, &laid.data.join(HISTORY_FOLDER))));
        assert!(now == was, "something of it was changed");
        for path in [low.join("etc/passwd"), within(&upper, &laid.home.join("bin/file"))] {
            for authority in [&agent, &WriteAuthority::Member] {
                told_of(&state, authority, &path);
            }
        }
        for folder in [laid.work.clone(), laid.own.clone(), within(&upper, &laid.work), within(&alias, &laid.work), within(&low, &laid.work)] {
            laid.open(&state, &folder);
        }
    }

    /// An overlay with a layer in Pill's state, or where nothing is read or
    /// written, is as shut; and a layer of one mounted there. A project that is
    /// a layer beside one of those is open, and so is an overlay of it in a
    /// thread's own folder.
    #[cfg(target_os = "linux")]
    #[test]
    fn an_overlay_of_what_is_held_is_held() {
        const NAME: &str = "file_write::tests::an_overlay_of_what_is_held_is_held";
        const SCRIPT: &str = "D=\"$1\"; DATA=\"$2\"; H=\"$3\"; OWN=\"$4\"; shift 4; RW=\"$D/rw\"\n\
             mkdir -p \"$RW\" \"$H/.aws/vol\" \"$DATA/homes\" \"$H/.aws/keys\" \"$H/.cargo/bin\" \"$D/project\" \"$D/repo\"\n\
             mount -t tmpfs tmpfs \"$RW\"; mount -t tmpfs tmpfs \"$H/.aws/vol\"\n\
             ovl \"$DATA/homes\" \"$RW/u1\" \"$RW/w1\" \"$D/o/state\"\n\
             ovl \"$H/.aws/keys\" \"$RW/u2\" \"$RW/w2\" \"$D/o/keys\"\n\
             ovl \"$D/project\" \"$H/.aws/vol/up\" \"$H/.aws/vol/w\" \"$D/o/vol\"\n\
             ovl \"$D/project\" \"$RW/u4\" \"$RW/w4\" \"$OWN/project\"\n\
             ovl \"$D/repo\" \"$RW/u5\" \"$RW/w5\" \"$DATA/integrations\"\n\
             ovl \"$H/.cargo/bin\" \"$RW/u6\" \"$RW/w6\" \"$D/o/cbin\"\n\
             exec \"$@\"";
        let Some((dir, laid)) = Laid::again() else {
            for data in ["homes/ana/.pill/node", "disk/pill/node"] {
                let (dir, probe) = (scratch("overlays"), scratch("overlays-probe"));
                let laid = Laid::at(&dir, &dir.join(data));
                laid.lay();
                for folder in [dir.join("project"), dir.join("repo"), laid.home.join(".cargo/bin")] {
                    laid.furnish(&folder);
                }
                let probed = ["data", "home", "own"].map(|name| probe.join(name));
                again_in_namespace(NAME, &format!("{OVERLAY}{SCRIPT}"), &[], &[&probe, &probed[0], &probed[1], &probed[2]], &[&dir, &laid.data, &laid.home, &laid.own], &[(Laid::DIR, &dir), (Laid::DATA, &laid.data), ("HOME", &laid.home)]);
                let _ = (std::fs::remove_dir_all(&dir), std::fs::remove_dir_all(&probe));
            }
            return;
        };
        let state = laid.state();
        for folder in ["o/state", "o/keys", "o/vol", "o/cbin"] {
            assert!(dir.join(folder).join("file").is_file(), "mounted, or this proves nothing");
        }
        for folder in ["o/state", "o/keys", "o/vol", "rw/u5", "repo"].map(|folder| dir.join(folder)) {
            for authority in laid.callers(&folder) {
                shut(&state, &authority, &folder, &laid.work);
            }
        }
        for authority in laid.callers(&dir.join("o/cbin")) {
            never_changed(&state, &authority, &dir.join("o/cbin"), &["file", "dir", "out", "missing"], &laid.work);
        }
        for folder in [dir.join("project"), laid.own.clone(), laid.own.join("project"), dir.join("rw/u4"), laid.work.clone()] {
            laid.open(&state, &folder);
        }
    }

    /// Runs `name` again for each way Pill's data may lie, where `script` has
    /// made its mounts: given the folder, the data, the home and the thread's own.
    #[cfg(target_os = "linux")]
    fn each_with_overlays(name: &str, called: &str, script: &str) {
        let script = format!("{OVERLAY}D=\"$1\"; DATA=\"$2\"; H=\"$3\"; OWN=\"$4\"; shift 4\n{script}\nexec \"$@\"");
        for data in ["homes/ana/.pill/node", "disk/pill/node"] {
            let (dir, probe) = (scratch(called), scratch(&format!("{called}-probe")));
            let laid = Laid::at(&dir, &dir.join(data));
            laid.lay();
            let probed = ["data", "home", "own"].map(|name| probe.join(name));
            again_in_namespace(name, &script, &[], &[&probe, &probed[0], &probed[1], &probed[2]], &[&dir, &laid.data, &laid.home, &laid.own], &[(Laid::DIR, &dir), (Laid::DATA, &laid.data), ("HOME", &laid.home)]);
            let _ = (std::fs::remove_dir_all(&dir), std::fs::remove_dir_all(&probe));
        }
    }

    /// The node's own key, kept outside its data under a name that says nothing
    /// of it, is no one's to change by an overlay's layer either: there it has
    /// another number on disk. Nor is a folder that holds it moved.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_nodes_key_is_held_in_an_overlays_layers() {
        const NAME: &str = "file_write::tests::the_nodes_key_is_held_in_an_overlays_layers";
        let Some((dir, laid)) = Laid::again() else {
            return each_with_overlays(NAME, "key-overlay", "mkdir -p \"$D/rw\" \"$D/low\" \"$D/alias\"; mount -t tmpfs tmpfs \"$D/rw\"; ovl \"$D/low\" \"$D/rw/upper\" \"$D/rw/work\" \"$D/machine\"; mount --bind \"$D/rw/upper\" \"$D/alias\"");
        };
        let key = dir.join("machine/kept/node-key");
        std::fs::create_dir_all(key.parent().unwrap()).unwrap();
        std::fs::create_dir_all(dir.join("machine/plain")).unwrap();
        std::fs::write(&key, b"one").unwrap();
        let state = laid.state();
        state.hold_key_file(Some(&key));
        let bases = ["machine", "rw/upper", "alias"].map(|base| dir.join(base));
        for base in &bases {
            let kept = base.join("kept");
            assert_eq!(std::fs::read(kept.join("node-key")).unwrap(), b"one", "an overlay, or this proves nothing");
            for authority in laid.callers(&kept) {
                for path in [kept.join("node-key"), kept.join("node-key/x")] {
                    refused_at(&state, &authority, &path, &laid.work);
                }
            }
            for authority in laid.callers(&dir).iter().take(2) {
                let orders = Orders { state: &state, authority: authority.clone() };
                for error in [orders.mv(&kept, &base.join("taken"), false), orders.delete(&kept)] {
                    assert!(said_of(error, &kept, "the key's folder").contains(HOLDS_KEYS), "{}", kept.display());
                }
            }
            assert_eq!(std::fs::read(kept.join("node-key")).unwrap(), b"one", "{}", base.display());
        }
        for base in &bases {
            laid.open(&state, &base.join("plain"));
        }
    }

    /// What is saved in an overlay is saved on the disk its changes are kept on:
    /// where that is mounted in Pill's data, or where nothing is read or
    /// written, it is as shut, though the overlay is made over a folder that
    /// holds all of those; and so by another overlay made of the same layer.
    #[cfg(target_os = "linux")]
    #[test]
    fn an_overlay_is_held_as_where_the_disk_of_its_changes_is_mounted() {
        const NAME: &str = "file_write::tests::an_overlay_is_held_as_where_the_disk_of_its_changes_is_mounted";
        const SCRIPT: &str = "vol() { mkdir -p \"$D/vol$1\" \"$2\"; mount -t tmpfs tmpfs \"$D/vol$1\"; mkdir -p \"$D/vol$1/nested/up/kept\"; }\n\
             n=0; for on in \"$DATA/integrations\" \"$H/.aws/keys\" \"$D/work/repo/.git/hooks\"; do n=$((n+1)); vol $n \"$on\"; mount --bind \"$D/vol$n\" \"$on\"; done\n\
             vol 4 \"$DATA/homes/x\"; mkdir -p \"$D/rw\"; mount -t tmpfs tmpfs \"$D/rw\"\n\
             vol 5 \"$D/elsewhere\"\n\
             for n in 1 2 3 4 5; do ovl \"$D\" \"$D/vol$n/nested/up\" \"$D/vol$n/nested/w\" \"$D/ov$n\"; done\n\
             ovl \"$D/vol4/nested/up\" \"$D/rw/up\" \"$D/rw/w\" \"$DATA/homes/x\"";
        let Some((dir, laid)) = Laid::again() else { return each_with_overlays(NAME, "changes-disk", SCRIPT) };
        for n in 1..=5 {
            laid.furnish(&dir.join(format!("vol{n}/nested/up/kept")));
        }
        let ov = |n: usize| dir.join(format!("ov{n}/kept"));
        assert!((1..=5).all(|n| ov(n).join("file").is_file()) && laid.data.join("integrations/nested/up/kept/file").is_file() && laid.data.join("homes/x/kept/file").is_file(), "mounted, or this proves nothing");
        let state = laid.state();
        for n in [1, 2, 4] {
            for folder in [ov(n), dir.join(format!("vol{n}/nested/up/kept"))] {
                for authority in laid.callers(&folder) {
                    shut(&state, &authority, &folder, &laid.work);
                }
            }
        }
        for authority in laid.callers(&ov(3)) {
            never_changed(&state, &authority, &ov(3), &["file", "dir", "out", "missing"], &laid.work);
        }
        for folder in [ov(5), dir.join("vol5/nested/up/kept"), laid.work.clone(), laid.own.clone()] {
            laid.open(&state, &folder);
        }
    }

    /// Nor is a folder moved that holds the layer an overlay keeps its changes
    /// in, where that is mounted in Pill's data, or where nothing is read or
    /// written: made over a folder that holds all of those or not. The system
    /// goes on naming the layer where it was, so nothing would tell of it after.
    /// One of a project's, or of nothing's, is moved.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_folder_that_holds_the_layer_of_what_is_held_is_not_moved() {
        const NAME: &str = "file_write::tests::a_folder_that_holds_the_layer_of_what_is_held_is_not_moved";
        const SCRIPT: &str = "mkdir -p \"$D/srv\"; mount -t tmpfs tmpfs \"$D/srv\"; n=0\n\
             for on in \"$DATA/homes\" \"$H/.aws/keys\" \"$H/bin\" \"$D/work/repo/.git/hooks\" /etc/cron.d \"$OWN/proj\" \"$D/plain\"; do n=$((n+1)); \
             if [ \"$on\" != /etc/cron.d ] || [ -d \"$on\" ]; then ovl \"$D\" \"$D/srv/$n/up\" \"$D/srv/$n/w\" \"$on\"; echo one >\"$D/srv/$n/up/said\"; fi; done";
        let Some((dir, laid)) = Laid::again() else { return each_with_overlays(NAME, "layer-moved", SCRIPT) };
        assert!(laid.data.join("homes/said").is_file() && laid.home.join("bin/said").is_file() && laid.own.join("proj/said").is_file(), "mounted, or this proves nothing");
        let state = laid.state();
        for authority in laid.callers(&dir).into_iter().take(2) {
            let orders = Orders { state: &state, authority: authority.clone() };
            for n in (1..=5).filter(|n| dir.join(format!("srv/{n}")).is_dir()) {
                let path = dir.join(format!("srv/{n}"));
                for path in [&path, &path.join("up")] {
                    for error in [orders.mv(path, &dir.join("srv/taken"), false), orders.delete(path)] {
                        let why = said_of(error, path, "a layer's folder");
                        assert!(for_what_it_is(&why), "{authority:?}: {}: {why}", path.display());
                    }
                }
                assert!(path.join("up/said").is_file());
            }
            for n in [6, 7] {
                let (path, to) = (dir.join(format!("srv/{n}")), dir.join("srv/moved"));
                assert_eq!((orders.mv(&path, &to, false), orders.mv(&to, &path, false)), (None, None), "{authority:?}: {n}");
            }
        }
    }

    /// A folder in a thread's own that is mounted in Pill's data, or where
    /// nothing is read or written, or is a layer of an overlay there, is as shut
    /// by its path in the own folder. That folder is the thread's all the same,
    /// where the home it is in, or itself, is mounted elsewhere.
    #[cfg(target_os = "linux")]
    #[test]
    fn what_is_mounted_from_an_own_folder_is_held_as_where_it_is_mounted() {
        const NAME: &str = "file_write::tests::what_is_mounted_from_an_own_folder_is_held_as_where_it_is_mounted";
        const SCRIPT: &str = "mkdir -p \"$OWN\" \"$D/low\"; mount -t tmpfs tmpfs \"$OWN\"\n\
             lend() { mkdir -p \"$OWN/$1\" \"$2\"; mount --bind \"$OWN/$1\" \"$2\"; }\n\
             lend data \"$DATA/integrations\"; lend other \"$O/.pill-overlays\"; lend keys \"$H/.aws/keys\"; lend deep/bin \"$H/bin\"; lend hooks \"$D/work/repo/.git/hooks\"\n\
             if [ -d /etc/cron.d ]; then lend cron /etc/cron.d; fi\n\
             ovl \"$D/low\" \"$OWN/l1/up\" \"$OWN/l1/w\" \"$DATA/homes\"; ovl \"$D/low\" \"$OWN/l2/up\" \"$OWN/l2/w\" \"$H/.aws/more\"; ovl \"$D/low\" \"$OWN/l3/up\" \"$OWN/l3/w\" \"$H/go/bin\"\n\
             mkdir -p \"$D/mnt/home\" \"$D/mnt/own\"; mount --rbind \"$H\" \"$D/mnt/home\"; mount --bind \"$OWN\" \"$D/mnt/own\"";
        let Some((_, laid)) = Laid::again() else {
            assert_eq!(pill_proto::node_files::THREAD_OVERLAYS, ".pill-overlays");
            return each_with_overlays(NAME, "own-lent", &format!("O=\"$DATA/threads/{ELSE}\"\n{SCRIPT}"));
        };
        let own = |rest: &str| laid.own.join(rest);
        let shut_ones = ["data", "other", "keys", "l1/up", "l2/up"].map(own);
        let never: Vec<PathBuf> = ["deep/bin", "hooks", "l3/up", "cron"].map(own).into_iter().filter(|folder| folder.is_dir()).collect();
        for folder in shut_ones.iter().chain(&never).chain([&own("bin"), &own("repo/src")]) {
            laid.furnish(folder);
        }
        assert!(laid.data.join("integrations/file").is_file() && laid.data.join("homes/file").is_file() && laid.home.join("go/bin/file").is_file() && laid.at.join("own/bin/file").is_file(), "mounted, or this proves nothing");
        let state = laid.state();
        for folder in shut_ones.iter().chain([&own("data/dir")]) {
            for authority in laid.callers(folder) {
                shut(&state, &authority, folder, &laid.work);
            }
        }
        let agent = WriteAuthority::agent(vec![THREAD.to_owned()]);
        for folder in &never {
            for authority in laid.callers(folder) {
                never_changed(&state, &authority, folder, &["file", "dir", "out", "missing"], &laid.work);
            }
            for authority in [&agent, &WriteAuthority::Member] {
                // (Git's hooks are never told of either, wherever they are.)
                let said = if *folder == own("hooks") { told_nothing } else { told_of };
                said(&state, authority, &folder.join("file"));
            }
        }
        let orders = Orders { state: &state, authority: agent };
        for path in [own("deep"), own("deep/bin"), own("l1"), own("l3"), own("hooks")] {
            let why = said_of(orders.mv(&path, &own("taken"), false), &path, "moved whole");
            assert!(for_what_it_is(&why), "{}: {why}", path.display());
        }
        for folder in [laid.own.clone(), own("bin"), own("repo/src"), own("deep"), laid.work.clone()] {
            laid.open(&state, &folder);
        }
    }

    /// A thread's own folder is shut, or never changed, where a folder that
    /// holds it (`threads`, Pill's data or the home) is mounted in Pill's data,
    /// or where nothing is read or written, by itself or as an overlay's layer:
    /// what is saved in it is saved there. So with the own folder a disk itself,
    /// and a project mounted in it. Mounted anywhere else, all are as open.
    #[cfg(target_os = "linux")]
    #[test]
    fn an_own_folder_is_held_as_where_a_folder_that_holds_it_is_mounted() {
        const NAME: &str = "file_write::tests::an_own_folder_is_held_as_where_a_folder_that_holds_it_is_mounted";
        // (`threads` is a disk of its own, and an overlay's changes may be kept there.)
        let Some((dir, laid)) = Laid::again() else {
            return each_with_overlays(NAME, "holder-lent", "mkdir -p \"$D/t\" \"$D/low\"; mount -t tmpfs tmpfs \"$D/t\"; mkdir -p \"$D/t/up\" \"$DATA/threads\"; mount --bind \"$D/t/up\" \"$DATA/threads\"");
        };
        let sh = |script: &str, args: &[&Path]| {
            let out = std::process::Command::new("sh").args(["-ec", &format!("{OVERLAY}{script}"), "sh"]).args(args).output().unwrap();
            assert!(out.status.success(), "{script} {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        };
        for folder in [&laid.own, &laid.other, &dir.join("mine"), &laid.work.join("proj")] {
            laid.furnish(folder);
        }
        let state = laid.state();
        let callers = |folder: &Path| laid.callers(folder).into_iter().filter(|authority| !matches!(authority, WriteAuthority::Scoped { thread: None, .. }));
        let unread = [laid.data.join("integrations"), laid.home.join(".aws/keys"), laid.work.join("repo/.git/hooks")];
        let system: Vec<PathBuf> = ["/etc/cron.d", "/usr/local/bin"].into_iter().map(PathBuf::from).filter(|folder| folder.is_dir()).collect();
        assert!(!system.is_empty());
        let unwritten: Vec<PathBuf> = system.iter().cloned().chain([laid.home.join("bin")]).collect();
        let free = [laid.at.join("free"), laid.other.join("given")];
        let runs = std::cell::Cell::new(0);
        // `from` mounted at `to`, by a layer or not, for as long as `held` looks:
        // `folders` are found there too.
        let lent = |from: &Path, to: &Path, layer: bool, folders: &[&Path], held: &dyn Fn(&Path)| {
            runs.set(runs.get() + 1);
            let work = dir.join(format!("t/w{}", runs.get()));
            if layer {
                sh("ovl \"$1\" \"$2\" \"$3\" \"$4\"", &[&dir.join("low"), &dir.join("t/up"), &work, to]);
            } else {
                sh("mkdir -p \"$2\"; mount --rbind \"$1\" \"$2\"", &[from, to]);
            }
            for folder in folders {
                let there = to.join(folder.strip_prefix(from).unwrap());
                assert!(there.join("file").is_file(), "{} mounted at {}, or this proves nothing", from.display(), to.display());
                eprintln!("{} at {}, layer {layer}: {}", from.display(), to.display(), folder.display());
                held(folder);
            }
            sh("umount -l \"$1\"", &[to]);
        };
        let is_shut = |folder: &Path| callers(folder).for_each(|authority| shut(&state, &authority, folder, &laid.work));
        let is_open = |folder: &Path| laid.open(&state, folder);
        let is_unwritten = |folder: &Path| {
            callers(folder).for_each(|authority| never_changed(&state, &authority, folder, &["file", "dir", "out", "missing"], &laid.work));
            for authority in [WriteAuthority::agent(vec![THREAD.to_owned()]), WriteAuthority::Member] {
                told_of(&state, &authority, &folder.join("file"));
            }
        };

        let own = laid.own.as_path();
        laid.open(&state, own);
        for layer in [false, true] {
            unread.iter().for_each(|to| lent(&laid.threads, to, layer, &[own], &is_shut));
            unwritten.iter().for_each(|to| lent(&laid.threads, to, layer, &[own], &is_unwritten));
            free.iter().for_each(|to| lent(&laid.threads, to, layer, &[own], &is_open));
        }
        // (Pill's data mounted in itself is by its own path all that it was.)
        unread[1..].iter().for_each(|to| lent(&laid.data, to, false, &[own], &is_shut));
        unwritten.iter().for_each(|to| lent(&laid.data, to, false, &[own], &is_unwritten));
        free.iter().for_each(|to| lent(&laid.data, to, false, &[own], &is_open));
        if laid.data.starts_with(&laid.home) {
            lent(&laid.home, &unread[2], false, &[own], &is_shut);
            system.iter().for_each(|to| lent(&laid.home, to, false, &[own], &is_unwritten));
            free.iter().for_each(|to| lent(&laid.home, to, false, &[own], &is_open));
        }

        // The own folder a disk too, and a project mounted in it.
        sh("mount --bind \"$1\" \"$2\"; mkdir -p \"$2/proj\"; mount --bind \"$3\" \"$2/proj\"", &[&dir.join("mine"), own, &laid.work.join("proj")]);
        let (project, there) = (laid.work.join("proj"), own.join("proj"));
        let folders = [own, there.as_path()];
        unread.iter().for_each(|to| {
            lent(&laid.threads, to, false, &folders, &|folder| {
                is_shut(folder);
                is_shut(&project);
            });
        });
        unwritten.iter().for_each(|to| lent(&laid.threads, to, false, &folders, &is_unwritten));
        for from in [&laid.threads, &laid.data, &laid.home].into_iter().filter(|from| own.starts_with(from)) {
            free.iter().for_each(|to| {
                lent(from, to, false, &folders, &|folder| {
                    is_open(folder);
                    is_open(&project);
                });
            });
        }
    }

    /// Where the node's data is on another disk, and mounted where a home keeps
    /// it, a thread's own folder and a project mounted in it are as open; and
    /// the rest of Pill's as shut, by both paths.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_project_stays_open_where_a_home_keeps_the_data_of_another_disk() {
        const NAME: &str = "file_write::tests::a_project_stays_open_where_a_home_keeps_the_data_of_another_disk";
        let Some((dir, laid)) = Laid::again() else {
            for (from, to) in [("disk/pill", ".pill"), ("disk/pill/node", ".pill/node"), ("disk/pill/node", ".pill/hub/local-node/data")] {
                let dir = scratch("kept-in-home");
                let laid = Laid::at(&dir, &dir.join("disk/pill/node"));
                laid.furnish(&dir.join("disk/pill/loose"));
                let kept = laid.home.join(to);
                std::fs::create_dir_all(&laid.at).unwrap();
                std::os::unix::fs::symlink(&kept, laid.at.join("kept")).unwrap();
                laid.run(NAME, &dir, &[(laid.work.join("proj"), laid.own.join("proj")), (dir.join(from), kept)]);
                let _ = std::fs::remove_dir_all(&dir);
            }
            return;
        };
        let kept = std::fs::read_link(laid.at.join("kept")).unwrap();
        let node = if kept.ends_with(".pill") { kept.join("node") } else { kept.clone() };
        assert!(node.join("threads").join(THREAD).join("proj/file").is_file(), "mounted, or this proves nothing");
        let state = laid.state();
        for folder in [laid.own.clone(), laid.own.join("dir"), laid.own.join("proj"), laid.work.join("proj"), laid.work.clone()] {
            laid.open(&state, &folder);
        }
        let mut never = vec![laid.data.join("homes"), node.join("homes")];
        if kept.ends_with(".pill") {
            never.extend([dir.join("disk/pill/loose"), kept.join("loose")]);
        }
        for folder in never {
            for authority in laid.callers(&folder) {
                shut(&state, &authority, &folder, &laid.work);
            }
        }
    }

    /// Where the folder a home keeps the node's data in is mounted from another
    /// of Pill's own (`/var/lib/pill`, say), a thread's own folder and a project
    /// in it are as open; and all else that is Pill's, or never written, as shut,
    /// by both paths.
    #[cfg(target_os = "linux")]
    #[test]
    fn an_own_folder_stays_open_where_a_homes_pill_is_kept_in_another_of_pills() {
        const NAME: &str = "file_write::tests::an_own_folder_stays_open_where_a_homes_pill_is_kept_in_another_of_pills";
        // (`/var/lib` is a disk here, so that anyone may make what is in it.)
        const SCRIPT: &str = "FROM=\"$1\"; TO=\"$2\"; shift 2\n\
             mount -t tmpfs tmpfs /var/lib; mkdir -p \"$FROM\" \"$TO\"; mount --bind \"$FROM\" \"$TO\"; exec \"$@\"";
        const FROM: &str = "PILL_TEST_KEPT_FROM";
        const TO: &str = "PILL_TEST_KEPT_TO";
        let Some((dir, laid)) = Laid::again() else {
            for (from, to, data) in [("/var/lib/pill", ".pill", ".pill/node"), (".local/share/pill", ".pill", ".pill/node"), ("/var/lib/pill/node", ".pill/node", ".pill/node"), ("/var/lib/pill-hub", ".pill/hub", ".pill/hub/local-node/data")] {
                let (dir, probe) = (scratch("kept-in-pills"), scratch("kept-in-pills-probe"));
                let home = dir.join("homes/ana");
                std::fs::create_dir_all(&home).unwrap();
                // (Joined to it, a full path is that path.)
                let (from, to) = (home.join(from), home.join(to));
                again_in_namespace(NAME, SCRIPT, &[], &[&probe.join("from"), &probe.join("to")], &[&from, &to], &[(Laid::DIR, &dir), (Laid::DATA, &home.join(data)), ("HOME", &home), (FROM, &from), (TO, &to)]);
                let _ = (std::fs::remove_dir_all(&dir), std::fs::remove_dir_all(&probe));
            }
            return;
        };
        let [from, to] = [FROM, TO].map(|name| PathBuf::from(std::env::var_os(name).unwrap()));
        laid.lay();
        for folder in [laid.data.join("integrations"), laid.home.join("bin"), laid.work.join("repo/.git/hooks"), laid.own.join("proj"), laid.work.join("proj")] {
            laid.furnish(&folder);
        }
        assert!(std::process::Command::new("mount").arg("--bind").args([laid.work.join("proj"), laid.own.join("proj")]).status().unwrap().success());
        let there = |path: &Path| from.join(path.strip_prefix(&to).unwrap());
        assert!(there(&laid.own).join("file").is_file(), "mounted, or this proves nothing");
        let state = laid.state();
        for folder in [laid.own.clone(), laid.own.join("dir"), laid.own.join("proj"), laid.work.join("proj"), laid.work.clone()] {
            laid.open(&state, &folder);
        }
        let pills = [laid.data.join("integrations"), laid.data.join("homes"), laid.data.clone()];
        for folder in pills.iter().flat_map(|folder| [folder.clone(), there(folder)]).chain([laid.home.join(".aws/keys")]) {
            for authority in laid.callers(&folder) {
                shut(&state, &authority, &folder, &laid.work);
            }
        }
        // (Any thread's own folder is a member's to change, by its own name.)
        let agent = WriteAuthority::agent(vec![THREAD.to_owned()]);
        shut(&state, &agent, &laid.other, &laid.work);
        shut(&state, &agent, &there(&laid.other), &laid.work);
        let cron = PathBuf::from("/etc/cron.d");
        for folder in [laid.home.join("bin"), laid.work.join("repo/.git/hooks")].into_iter().chain(Some(cron).filter(|cron| cron.is_dir())) {
            never_changed(&state, &agent, &folder, &["file", "missing"], &laid.work);
        }
        assert!(dir.join("work/mine.txt").is_file());
    }

    /// On an overlay whose layers are found only as ones that may be, a thread's own
    /// folder is as open as anywhere: the first `/` moved aside and still mounted,
    /// or layers named by way of a link, and the node's data in no home. All else
    /// of Pill's is shut, by the layers' paths too; and so is the own folder where
    /// `threads` is mounted in a login's folder, or in Pill's, whatever folders
    /// were made to look like layers.
    #[cfg(target_os = "linux")]
    #[test]
    fn an_own_folder_stays_open_where_its_overlays_layers_are_not_for_certain() {
        const NAME: &str = "file_write::tests::an_own_folder_stays_open_where_its_overlays_layers_are_not_for_certain";
        const UPPER: &str = "PILL_TEST_UPPER";
        const SCRIPT: &str = "D=\"$1\"; EXE=\"$2\"; WAY=\"$3\"; shift 3\n\
             if [ \"$WAY\" = linked ]; then mkdir -p \"$D/rw\"; mount -t tmpfs tmpfs \"$D/rw\"; mkdir \"$D/rw/low\"; ln -s rw \"$D/link\"; ovl \"$D/link/low\" \"$D/link/upper\" \"$D/link/work\" \"$D/machine\"; exec \"$@\"; fi\n\
             sys() { mkdir -p \"$1/etc\" \"$1/tmp\"; for f in passwd group nsswitch.conf ld.so.cache ld.so.conf; do [ ! -f \"/etc/$f\" ] || [ -e \"$1/etc/$f\" ] || cp \"/etc/$f\" \"$1/etc/\"; done\n\
             for t in /usr /bin /sbin /lib /lib32 /lib64 /proc /dev \"$EXE\"; do if [ -L \"$t\" ]; then [ -e \"$1$t\" ] || cp -P \"$t\" \"$1$t\"; elif [ -d \"$t\" ]; then mkdir -p \"$1$t\"; mount --rbind \"$t\" \"$1$t\"; fi; done; }\n\
             OLD=\"$D/old\"; mkdir -p \"$OLD\"; mount -t tmpfs tmpfs \"$OLD\"; sys \"$OLD\"; mkdir \"$OLD/host\" \"$OLD/overlay\" \"$OLD/rom\" \"$OLD/new\"\n\
             cd \"$OLD\"; pivot_root . host; cd /; umount -l /host; mount -t tmpfs tmpfs /overlay; LOW=/\n\
             [ \"$WAY\" != rom ] || { mount -t tmpfs tmpfs /rom; LOW=/rom; }\n\
             ovl \"$LOW\" /overlay/upper /overlay/work /new; sys /new; mkdir -p /new/oldroot /new/var/tmp; chmod 1777 /new/tmp /new/var/tmp; cd /new; pivot_root . oldroot; cd /\n\
             mkdir -p /dk; mount -t tmpfs tmpfs /dk; mkdir /dk/overlay; mount -t tmpfs tmpfs /dk/overlay; mkdir /dk/overlay/upper; exec \"$@\"";
        let Some((dir, laid)) = Laid::again() else {
            let exe = std::env::current_exe().unwrap().parent().unwrap().to_owned();
            for (way, data) in [("rom", "/srv/node"), ("init", "/var/lib/pill/node"), ("rom", "/var/lib/pill-node"), ("linked", "machine/srv/node")] {
                let (dir, probe) = (scratch("not-for-certain"), scratch("not-for-certain-probe"));
                let (way, moved) = (Path::new(way), way != "linked");
                let at = if moved { PathBuf::from("/t") } else { dir.clone() };
                let (laid, upper) = (Laid::at(&at, &at.join(data)), if moved { PathBuf::from("/oldroot/overlay/upper") } else { dir.join("rw/upper") });
                let envs = [(Laid::DIR, at.as_path()), (Laid::DATA, &laid.data), ("HOME", &laid.home), ("TMPDIR", if moved { Path::new("/tmp") } else { &dir }), (UPPER, &upper)];
                again_in_namespace(NAME, &format!("{OVERLAY}{SCRIPT}"), &[], &[&probe, &exe, way], &[&dir, &exe, way], &envs);
                let _ = (std::fs::remove_dir_all(&dir), std::fs::remove_dir_all(&probe));
            }
            return;
        };
        laid.lay();
        let upper = PathBuf::from(std::env::var_os(UPPER).unwrap());
        let machine = if dir == Path::new("/t") { PathBuf::from("/") } else { dir.join("machine") };
        let in_layer = |path: &Path| upper.join(path.strip_prefix(&machine).unwrap());
        assert!(in_layer(&laid.own).join("file").is_file(), "an overlay with its layers there, or this proves nothing");
        let state = laid.state();
        for folder in [laid.own.clone(), laid.own.join("dir"), laid.work.clone()] {
            laid.open(&state, &folder);
        }
        for folder in [laid.data.join("homes"), in_layer(&laid.data.join("homes")), in_layer(&laid.other), in_layer(&laid.data)] {
            for authority in laid.callers(&folder) {
                shut(&state, &authority, &folder, &laid.work);
            }
        }
        // (Any thread's own folder is a member's to change, by its own name.)
        shut(&state, &WriteAuthority::agent(vec![THREAD.to_owned()]), &laid.other, &laid.work);
        let run = |program: &str, args: &[&Path]| assert!(std::process::Command::new(program).args(args).status().unwrap().success(), "{program} {args:?}");
        for to in [laid.home.join(".aws/node/threads"), laid.data.join("integrations/threads")] {
            std::fs::create_dir_all(&to).unwrap();
            run("mount", &[Path::new("--bind"), &laid.threads, &to]);
            for authority in [WriteAuthority::agent(vec![THREAD.to_owned()]), WriteAuthority::Member] {
                shut(&state, &authority, &laid.own, &laid.work);
            }
            run("umount", &[Path::new("-l"), &to]);
            laid.open(&state, &laid.own);
        }
    }

    /// Where what is mounted cannot be looked up, no order changes anything or
    /// is told of any file, whoever gives it; nor is the host proof told from any
    /// other file. All of it is as it was once it can.
    #[cfg(target_os = "linux")]
    #[test]
    fn nothing_is_changed_while_what_is_mounted_cannot_be_looked_up() {
        const NAME: &str = "file_write::tests::nothing_is_changed_while_what_is_mounted_cannot_be_looked_up";
        let Some((_, laid)) = Laid::again() else {
            return Laid::each(NAME, "no-mountinfo", |_, laid| vec![(laid.data.join("homes"), laid.at.join("homes"))]);
        };
        let state = laid.state();
        let proof = text(&laid.work.join("mine.txt"));
        let named = || (crate::integrations::names_host_proof(&laid.data, &proof), crate::files::names_hub_agent_keys(&laid.data, &proof));
        assert_eq!(named(), (false, false));
        // SAFETY: names in live C strings, and no data.
        assert_eq!(unsafe { libc::mount(c"tmpfs".as_ptr(), c"/proc".as_ptr(), c"tmpfs".as_ptr(), 0, std::ptr::null()) }, 0);
        assert!(std::fs::read("/proc/self/mountinfo").is_err(), "or this proves nothing");
        for folder in [laid.at.join("homes"), laid.data.join("homes"), laid.own.clone(), laid.work.clone()] {
            for authority in laid.callers(&folder) {
                shut(&state, &authority, &folder, &laid.work);
            }
        }
        assert_eq!(named(), (true, true));
        // SAFETY: as above.
        assert_eq!(unsafe { libc::umount2(c"/proc".as_ptr(), libc::MNT_DETACH) }, 0);
        assert_eq!(named(), (false, false));
        laid.open(&state, &laid.own);
        laid.open(&state, &laid.work);
        for authority in laid.callers(&laid.at.join("homes")) {
            shut(&state, &authority, &laid.at.join("homes"), &laid.work);
        }
    }

    /// Two nodes' data in one home, the `threads` of this one alone mounted in
    /// the other's: what is saved in a thread's own folder is saved in the other
    /// node's state, and so is refused. That a home keeps a node's data by that
    /// name says nothing: it is not this node's.
    #[cfg(target_os = "linux")]
    #[test]
    fn an_own_folder_mounted_in_another_nodes_data_is_shut() {
        const NAME: &str = "file_write::tests::an_own_folder_mounted_in_another_nodes_data_is_shut";
        let Some((_, laid)) = Laid::again() else {
            let dir = scratch("two-nodes");
            let laid = Laid::at(&dir, &dir.join("homes/ana/.pill/node"));
            laid.run(NAME, &dir, &[(laid.threads.clone(), laid.home.join(".pill/hub/local-node/data/threads"))]);
            let _ = std::fs::remove_dir_all(&dir);
            return;
        };
        assert!(laid.home.join(".pill/hub/local-node/data/threads").join(THREAD).join("file").is_file(), "mounted, or this proves nothing");
        let state = laid.state();
        for authority in laid.callers(&laid.own) {
            shut(&state, &authority, &laid.own, &laid.work);
        }
        laid.open(&state, &laid.work);
    }

    /// The disk Pill's data is on, mounted in itself, and the data given by the
    /// path through there: a disk mounted in the data is as shut where it is
    /// from, and one mounted as a home's programs; a thread's own folder that is
    /// a disk is as open.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_disk_in_pills_data_is_held_where_the_data_is_named_through_its_own_disk() {
        const NAME: &str = "file_write::tests::a_disk_in_pills_data_is_held_where_the_data_is_named_through_its_own_disk";
        let Some((dir, mut laid)) = Laid::again() else {
            let dir = scratch("data-through-itself");
            let (disk, laid) = (dir.join("disk"), Laid::at(&dir, &dir.join("disk/pill/node")));
            laid.lay();
            for folder in ["volumes/kept", "volumes/tools", "volumes/keys", "disk/free"] {
                laid.furnish(&dir.join(folder));
            }
            let mounts = [
                (dir.join("volumes/kept"), laid.data.join("integrations")),
                (dir.join("volumes/tools"), disk.join("ana/bin")),
                (dir.join("volumes/keys"), disk.join("ana/.config/gcloud")),
                (dir.join("mine"), laid.own.clone()),
                (disk.clone(), disk.join("again")),
            ];
            for (from, to) in &mounts {
                std::fs::create_dir_all(from).unwrap();
                std::fs::create_dir_all(to).unwrap();
            }
            again_with_mounts(NAME, "--rbind", &mounts, &[(Laid::DIR, &dir), (Laid::DATA, &disk.join("again/pill/node")), ("HOME", &disk.join("again/ana"))]);
            let _ = std::fs::remove_dir_all(&dir);
            return;
        };
        laid.home = dir.join("disk/again/ana");
        assert!(laid.data.join("integrations/file").is_file() && laid.home.join("bin/file").is_file(), "mounted, or this proves nothing");
        let state = laid.state();
        for folder in ["volumes/kept", "volumes/kept/dir", "volumes/keys"].map(|folder| dir.join(folder)) {
            for authority in laid.callers(&folder) {
                shut(&state, &authority, &folder, &laid.work);
            }
        }
        let tools = dir.join("volumes/tools");
        for authority in laid.callers(&tools) {
            never_changed(&state, &authority, &tools, &["file", "dir", "out", "missing"], &laid.work);
        }
        for folder in [laid.own.clone(), laid.work.clone(), dir.join("disk/free"), dir.join("disk/again/free")] {
            laid.open(&state, &folder);
        }
    }

    /// What the node keeps in a thread's own folder is no one's to change where
    /// it is a disk of its own either, by where that is mounted from. (And a
    /// folder places are held to may be named by a link.)
    #[cfg(target_os = "linux")]
    #[test]
    fn what_the_node_keeps_on_a_disk_of_its_own_is_held_as_where_it_is() {
        const NAME: &str = "file_write::tests::what_the_node_keeps_on_a_disk_of_its_own_is_held_as_where_it_is";
        let kept = [pill_proto::node_files::THREAD_OVERLAYS, ".pill-skills"];
        let Some((dir, laid)) = Laid::again() else {
            return Laid::each(NAME, "mounted-kept", |dir, laid| {
                let mut mounts = vec![(laid.other.join("dir"), laid.at.join("deep")), (laid.work.clone(), laid.own.join("project"))];
                for (name, thread) in [("own", &laid.own), ("other", &laid.other)] {
                    mounts.extend(kept.map(|kept| (dir.join("disks").join(name).join(&kept[1..]), thread.join(kept))));
                }
                mounts
            });
        };
        let state = laid.state();
        for folder in ["own", "other"].into_iter().flat_map(|name| kept.map(|kept| dir.join("disks").join(name).join(&kept[1..]))) {
            for authority in laid.callers(&folder) {
                shut(&state, &authority, &folder, &laid.work);
            }
        }
        for folder in [&laid.own, &laid.own.join("project"), &laid.work] {
            laid.open(&state, folder);
        }
        let named = dir.join("named");
        std::os::unix::fs::symlink(&laid.threads, &named).unwrap();
        assert_eq!(Whereabouts::of(&laid.at.join("deep/new")).below(&named), Some(Path::new(ELSE).join("dir/new")));
        // Said of the path as it was named.
        if laid.data.starts_with(&laid.home) {
            let path = format!("~/.pill/node/threads/{ELSE}/new/");
            let why = Orders { state: &state, authority: WriteAuthority::agent(vec![THREAD.to_owned()]) }.mkdir(Path::new(&path)).unwrap_err().message;
            assert!(why.starts_with(&format!("{path} is never written: ")), "{why}");
            let why = Orders { state: &state, authority: WriteAuthority::agent(vec![THREAD.to_owned()]) }.mv(&laid.work.join("mine.txt"), Path::new(&path), true).unwrap().message;
            assert!(why.starts_with(&format!("{path} is never written: ")), "{why}");
        }
    }

    /// A Mac's other name for its data volume is no way to Pill's state, nor
    /// is a file's number there (`/.vol/<device>/<inode>`), and which of them
    /// is there is not said. By their names alone, so on any system.
    #[cfg(unix)]
    #[test]
    fn a_macs_second_names_are_no_way_to_pills_state() {
        let dir = scratch("mac-names");
        let (data, work) = (dir.join("node"), dir.join("work"));
        let (threads, hub) = (data.join("threads"), dir.join("hub"));
        for folder in [threads.join(THREAD), threads.join(ELSE).join("dir"), data.join("homes/dir"), hub.join("dir"), work.join("folder")] {
            std::fs::create_dir_all(folder).unwrap();
        }
        for file in [threads.join(ELSE).join("file"), hub.join("file"), data.join("homes/file"), work.join("mine.txt")] {
            std::fs::write(file, b"one").unwrap();
        }
        let state = FileWriteState::with_budget(&data, 1 << 20).unwrap();
        let agent = WriteAuthority::agent(vec![THREAD.to_owned()]);
        let held = WriteAuthority::Agent { allowed_threads: vec![THREAD.to_owned()], roots: Some(vec![text(&work)]), thread: Some(ThreadId::parse(THREAD).unwrap()) };
        let scoped = WriteAuthority::Scoped { roots: vec![text(&work)], thread: Some(ThreadId::parse(THREAD).unwrap()) };
        let was = tree(&dir);
        for volume in ["/System/Volumes/Data", "/system/volumes/data"] {
            let named = |path: &Path| PathBuf::from(format!("{volume}{}", path.display()));
            for folder in [threads.clone(), threads.join(ELSE), threads.join(THREAD), data.clone(), data.join("homes"), hub.clone()] {
                for authority in [&agent, &held, &scoped, &WriteAuthority::Member] {
                    shut(&state, authority, &named(&folder), &work);
                }
                for (_, why) in refused_at(&state, &agent, &named(&folder.join("file")), &work) {
                    // (A Mac's `/System` is the system's own: never saved in.)
                    assert!(["Pill's own state", TOLD_NOTHING, "the system's own folders"].iter().any(|words| why.contains(words)), "{}: {why}", folder.display());
                }
            }
            for path in [&data, &threads, &dir] {
                let why = Orders { state: &state, authority: agent.clone() }.delete(&named(path)).unwrap().message;
                assert!(why.contains("Pill's own state") || why.contains("the system's own folders"), "{}: {why}", path.display());
            }
        }
        // By a number, one that is there and any other alike.
        let inode = std::os::unix::fs::MetadataExt::ino(&std::fs::metadata(threads.join(ELSE)).unwrap());
        for authority in [&agent, &held, &scoped, &WriteAuthority::Member] {
            let mut first: Option<Vec<(String, String)>> = None;
            for path in ["/.vol/16777220/12345".to_owned(), "/.VOL/1/2".into(), "/System/Volumes/Data/.vol/1/2".into(), format!("/.vol/1/{inode}"), format!("/.vol/1/{inode}/file"), "/.vol/1/2/sub/x".into(), "/../.vol/1/2".into(), "/tmp/../.vol/1/2".into(), "/System/Volumes/Data/../.vol/1/2".into(), format!("/.vol/1/{inode}/../..{}/x", work.display())] {
                let said = refused_at(&state, authority, Path::new(&path), &work);
                assert!(said.iter().all(|(_, why)| why.contains("Pill's own state") || why.contains(TOLD_NOTHING) || why.contains(OUTSIDE_ALLOWED)), "{path}: {said:#?}");
                match &first {
                    Some(first) => assert_eq!(said, *first, "{authority:?}: {path}"),
                    None => first = Some(said),
                }
            }
        }
        assert_eq!(tree(&dir), was);
        // What is only named alike is any file, though a save is no more let
        // in `/System` than it was.
        for path in ["/System/Volumes/Data/srv/work/file.txt", "/srv/vol/.vol-notes"] {
            assert!(tells_of(&state, &agent, path), "{path}");
            for why in [place_refused(&state, &agent, path), agent_refused(&state, &[], Path::new(path), true)] {
                assert!(why.as_ref().map_or(!path.starts_with("/System"), |why| path.starts_with("/System") && why.contains("the system's own folders")), "{path}: {why:?}");
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Where the threads' disk is away, they are held by name, in any case
    /// where drives fold it; elsewhere `THREADS` is another folder.
    #[cfg(unix)]
    #[test]
    fn threads_on_a_disk_away_are_held_in_any_case_their_drive_folds() {
        let dir = scratch("threads-case");
        let (data, gone) = (dir.join("node"), dir.join("away/threads"));
        std::fs::create_dir_all(&data).unwrap();
        std::os::unix::fs::symlink(&gone, data.join("threads")).unwrap();
        let state = FileWriteState::with_budget(&data, 1 << 20).unwrap();
        let agent = WriteAuthority::agent(vec![THREAD.to_owned()]);
        let cased = dir.join("away/THREADS").join(ELSE).join("x");
        assert_eq!(place_refused(&state, &agent, &text(&cased)).is_some(), cfg!(target_os = "macos"));
        assert_eq!(agent_refused(&state, &[THREAD.to_owned()], &cased, true).is_some(), cfg!(target_os = "macos"));
        assert_eq!(tells_of(&state, &agent, &text(&cased)), !cfg!(target_os = "macos"));
        let away = gone.join(ELSE).join("x");
        assert!(place_refused(&state, &agent, &text(&away)).is_some());
        // Nor is a folder made on the way to where none may be.
        std::fs::write(dir.join("mine.txt"), b"one").unwrap();
        let orders = Orders { state: &state, authority: agent };
        for error in [orders.mkdir(&away).err(), orders.mv(&dir.join("mine.txt"), &away, true)] {
            assert!(error.unwrap().message.contains("Pill's own state"));
        }
        assert!(!dir.join("away").exists() && dir.join("mine.txt").is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A `file://` address is held as the path it names, a space after it or
    /// not: in Pill's data, with no word of what is there.
    #[cfg(unix)]
    #[test]
    fn an_address_is_held_as_the_path_it_names() {
        let dir = scratch("address");
        let (data, work) = (dir.join("custom"), dir.join("work"));
        for folder in [data.join("threads").join(THREAD), data.join("threads").join(ELSE).join("dir"), data.join("homes/dir"), work.clone()] {
            std::fs::create_dir_all(folder).unwrap();
        }
        std::fs::write(work.join("mine.txt"), b"one").unwrap();
        let state = FileWriteState::with_budget(&data, 1 << 20).unwrap();
        let agent = WriteAuthority::agent(vec![THREAD.to_owned()]);
        // (Said of the path, whichever way it was named.)
        let said = |authority: &WriteAuthority, path: &str, bare: &Path| {
            let words = |why: String| why.replace(path, &text(bare));
            let stat = state.stat(&FileStatOrder { id: "s".into(), authority: authority.clone(), args: FileStatArgs { path: path.into(), ..FileStatArgs::default() } });
            (stat.reply.map(|reply| reply.path), stat.error.map(|error| (error.kind, words(error.message))), state.target_for(authority, path).map(|target| target.path().to_owned()).map_err(|why| words(why.to_string())))
        };
        for authority in [agent, WriteAuthority::Scoped { roots: vec![text(&work)], thread: Some(ThreadId::parse(THREAD).unwrap()) }, WriteAuthority::Member] {
            for path in [data.join("homes/dir/x"), data.join("homes/missing/x"), data.join("threads").join(ELSE).join("missing/x"), PathBuf::from("/.vol/1/2"), work.join("mine.txt")] {
                let plain = said(&authority, &text(&path), &path);
                assert_eq!(plain.2.is_ok(), path.starts_with(&work), "{authority:?}: {plain:?}");
                for named in [format!("file://{}", path.display()), format!("file:// {}", path.display()), format!(" file://\t{} ", path.display())] {
                    assert_eq!(said(&authority, &named, &path), plain, "{authority:?}: {named}");
                }
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `authority`'s caller is told nothing of `path`, nor of what was kept
    /// of it, in the words said of any path whose files are not told of.
    #[cfg(unix)]
    fn told_nothing(state: &FileWriteState, authority: &WriteAuthority, path: &Path) {
        let stat = state.stat(&FileStatOrder { id: "s".into(), authority: authority.clone(), args: FileStatArgs { path: text(path), ..FileStatArgs::default() } }).error;
        let history = state.history(&FileHistoryOrder { id: "h".into(), authority: authority.clone(), args: FileHistoryArgs { path: text(path), ..FileHistoryArgs::default() } }).error;
        for error in [stat, history] {
            let error = error.unwrap_or_else(|| panic!("{authority:?}: told of {}", path.display()));
            assert!(error.kind == FileWriteErrorKind::Refused && error.message.contains(TOLD_NOTHING), "{authority:?}: {}: {}", path.display(), error.message);
        }
    }

    /// Where `threads` leads to a folder that holds the home too, to the home
    /// itself, or to its `~/.pill` with the node's data elsewhere, what is
    /// never read in that home is no thread's: a member neither saves there
    /// nor is told what is there. `HOME` is the whole process's, so this runs
    /// itself again as a child for each.
    #[cfg(unix)]
    #[test]
    fn threads_linked_to_a_folder_that_holds_a_home_open_nothing_of_it() {
        const DIR: &str = "PILL_TEST_THREADS_HOLD_HOME_DIR";
        const LINK: &str = "PILL_TEST_THREADS_HOLD_HOME_LINK";
        const NAME: &str = "file_write::tests::threads_linked_to_a_folder_that_holds_a_home_open_nothing_of_it";
        if let Some(dir) = std::env::var_os(DIR).map(PathBuf::from) {
            let threads = PathBuf::from(std::env::var_os(LINK).unwrap());
            let (home, data) = (pill_files::expand("~"), dir.join("srv/custom"));
            for folder in [data.clone(), threads.join(THREAD), home.join(".pill/hub"), home.join(".local/share/dev.pill.app"), home.join(".ssh")] {
                std::fs::create_dir_all(folder).unwrap();
            }
            std::os::unix::fs::symlink(&threads, data.join("threads")).unwrap();
            let state = FileWriteState::with_budget(&data, 1 << 20).unwrap();
            let member = Orders { state: &state, authority: WriteAuthority::Member };
            let agent = Orders { state: &state, authority: WriteAuthority::agent(vec![THREAD.to_owned()]) };
            for folder in [".pill", ".pill/hub", ".local/share/dev.pill.app", ".ssh"].map(|folder| home.join(folder)) {
                std::fs::write(folder.join("there.txt"), b"one").unwrap();
                let before = tree(&folder);
                for path in [folder.join("there.txt"), folder.join("new.txt")] {
                    for orders in [&member, &agent] {
                        let error = orders.write(&path).unwrap_or_else(|| panic!("{:?}: saved {}", orders.authority, path.display()));
                        assert_eq!(error.kind, FileWriteErrorKind::Refused, "{:?}: {}", orders.authority, path.display());
                        told_nothing(&state, &orders.authority, &path);
                    }
                }
                assert_eq!(tree(&folder), before);
            }
            // A thread's own there is still its, but in `~/.pill` itself,
            // where nothing is.
            let own = threads.join(THREAD).join("a.txt");
            for orders in [&member, &agent] {
                assert_eq!(orders.write(&own).is_some(), threads == home.join(".pill"), "{:?}: {}", orders.authority, own.display());
            }
            return;
        }
        for (name, threads) in [("holds-home", "disk"), ("is-home", "disk/homes/ana"), ("is-pill", "disk/homes/ana/.pill")] {
            let dir = scratch(name);
            let home = dir.join("disk/homes/ana");
            std::fs::create_dir_all(&home).unwrap();
            let mut child = std::process::Command::new(std::env::current_exe().unwrap());
            child.args(["--exact", NAME, "--nocapture"]).env(DIR, &dir).env(LINK, dir.join(threads)).env("HOME", &home).env_remove("PILL_NODE_DATA").env_remove("PILL_HUB_DATA");
            let out = child.output().unwrap();
            let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
            assert!(out.status.success() && said.contains("1 passed"), "{name}: {said}");
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// Whether a folder that is refused holds a hub's record is not said, by
    /// a path that would be a hub's key there, nor by a link to one.
    #[cfg(unix)]
    #[test]
    fn a_refusal_says_not_where_a_hub_keeps_its_record() {
        use std::os::unix::fs::symlink;
        const OTHER: &str = "thr_01JD0000000000000000000002";
        let dir = scratch("record-told");
        let (data, work, vault) = (dir.join("custom"), dir.join("work"), dir.join("vault"));
        let own = data.join("threads").join(THREAD);
        let places = [data.join("threads").join(OTHER), data.join("homes"), own.join(".ssh"), work.join(".ssh"), vault.clone()];
        for (n, place) in places.iter().enumerate() {
            std::fs::create_dir_all(place.join("some/agent_managed")).unwrap();
            std::fs::create_dir_all(&own).unwrap();
            symlink(place, own.join(format!("in-{n}"))).unwrap();
            symlink(place.join("some/agent_managed/x"), own.join(format!("at-{n}"))).unwrap();
        }
        let state = FileWriteState::with_budget(&data, 1 << 20).unwrap();
        let thread = || Some(ThreadId::parse(THREAD).unwrap());
        let agent = WriteAuthority::agent(vec![THREAD.to_owned()]);
        let held = WriteAuthority::Agent { allowed_threads: vec![THREAD.to_owned()], roots: Some(vec![text(&work)]), thread: thread() };
        let scoped = WriteAuthority::Scoped { roots: vec![text(&work)], thread: thread() };
        for authority in [&agent, &held, &scoped, &WriteAuthority::Member] {
            for (n, place) in places.iter().enumerate() {
                let orders = Orders { state: &state, authority: authority.clone() };
                let link = own.join(format!("at-{n}"));
                let mut paths = vec![link.clone()];
                // (Another thread's is the member's to write; and any folder of
                // the person's, one's held to none.)
                if !(n == 0 && *authority == WriteAuthority::Member || n == 4 && [&agent, &WriteAuthority::Member].contains(&authority)) {
                    paths.extend([place.join("some/agent_managed/x"), own.join(format!("in-{n}")).join("some/agent_managed/x")]);
                }
                for path in paths {
                    let said = || {
                        let stat = state.stat(&FileStatOrder { id: "s".into(), authority: authority.clone(), args: FileStatArgs { path: text(&path), ..FileStatArgs::default() } });
                        let made = (path != link).then(|| orders.mkdir(&path).err());
                        [orders.write(&path), orders.edit(&path), orders.delete(&path), orders.mv(&path, &own.join("taken"), false), stat.error, made.flatten()]
                    };
                    let absent = said();
                    std::fs::write(place.join("some/record.db"), "a hub's").unwrap();
                    assert_eq!(said(), absent, "{authority:?}: {}", path.display());
                    std::fs::remove_file(place.join("some/record.db")).unwrap();
                    assert!(absent[..5].iter().all(Option::is_some), "{authority:?}: {}", path.display());
                }
            }
        }
        // Where one may write, a hub's keys are known by its record, by the
        // way there too: passed through and left again, or by a link there.
        let keys = work.join("hub/agent_managed");
        std::fs::create_dir_all(keys.join("prj")).unwrap();
        std::fs::write(work.join("hub/record.db"), "a hub's").unwrap();
        symlink(&work, keys.join("out")).unwrap();
        for name in ["prj/key", "missing/key", "prj/../../../a.txt", "missing/../../../a.txt", "out/a.txt"] {
            for authority in [&agent, &held, &scoped, &WriteAuthority::Member] {
                let path = format!("{}/{name}", keys.display());
                let wrote = state.target_for(authority, &path).unwrap_err().to_string();
                let stat = state.stat(&FileStatOrder { id: "s".into(), authority: authority.clone(), args: FileStatArgs { path: path.clone(), ..FileStatArgs::default() } }).error.unwrap();
                assert!(wrote.contains(HUB_AGENT_KEYS_UNWRITABLE) && stat.message.contains(crate::files::HUB_AGENT_KEYS_UNREADABLE), "{authority:?}: {path}: {wrote}; {}", stat.message);
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What is refused for what it holds (keys, a hub's data or its keys, what
    /// the node keeps for a thread) is refused in the same words by a path to a
    /// `.git` below a name there, or to another folder never written, whatever
    /// is at that name. Elsewhere a `.git` is still said to be one, one that
    /// holds hooks too.
    #[cfg(unix)]
    #[test]
    fn a_folder_that_runs_files_says_nothing_of_what_is_above_it() {
        use std::collections::{BTreeMap, BTreeSet};
        use std::os::unix::fs::symlink;
        let dir = scratch("git-told");
        let (data, hub, work, custom) = (dir.join("pill/node"), dir.join("pill/hub"), dir.join("work"), dir.join("custom"));
        let own = data.join("threads").join(THREAD);
        let mine = own.join("mine");
        for folder in [&mine.join("folder"), &work, &hub, &custom] {
            std::fs::create_dir_all(folder).unwrap();
        }
        std::fs::write(mine.join("mine.txt"), "one").unwrap();
        std::fs::write(custom.join("record.db"), "a hub's").unwrap();
        let state = FileWriteState::with_budget(&data, 1 << 20).unwrap();
        let home = std::fs::canonicalize(pill_files::expand("~")).unwrap();
        // Looked at alone: this user's own is not written to.
        let at_home = [home.join(".ssh"), home.join(".aws")];
        let places = [work.join(".ssh"), work.join("deep/.config/gh"), own.join(".ssh"), hub.clone(), data.join("homes"), custom.join("agent_managed"), own.join(crate::harness_tools::HUB_SKILLS_OWN)];
        let names = ["missing", "file", "dir", "resolves", "near", "dangling", "astray", "loop"];
        let below = [".git", ".git/hooks", "sub/.git", ".husky", ".ssh/.git", ".config/systemd/user", "Library/LaunchAgents"];
        for (n, place) in places.iter().enumerate() {
            std::fs::create_dir_all(place.join("dir")).unwrap();
            std::fs::write(place.join("file"), "x").unwrap();
            for (name, to) in [("resolves", mine.join("folder")), ("near", place.join("dir")), ("dangling", place.join("gone")), ("astray", mine.join("nowhere")), ("loop", place.join("loop"))] {
                symlink(to, place.join(name)).unwrap();
            }
            symlink(place, mine.join(format!("in-{n}"))).unwrap();
            for (m, name) in names.iter().enumerate() {
                for (b, rest) in below.iter().enumerate() {
                    symlink(place.join(name).join(rest), mine.join(format!("to-{n}-{m}-{b}"))).unwrap();
                }
            }
        }
        let thread = || Some(ThreadId::parse(THREAD).unwrap());
        let agent = WriteAuthority::agent(vec![THREAD.to_owned()]);
        let held = WriteAuthority::Agent { allowed_threads: vec![THREAD.to_owned()], roots: Some(vec![text(&dir)]), thread: thread() };
        let scoped = WriteAuthority::Scoped { roots: vec![text(&dir)], thread: thread() };
        let all = [&agent, &held, &scoped, &WriteAuthority::Member];
        let before = (tree(&dir.join("work")), tree(&hub), tree(&custom), tree(&own));
        for (n, place) in places.iter().enumerate() {
            for authority in all {
                // By each way there, what each order says: one thing.
                let mut whys: BTreeMap<(usize, String), BTreeSet<String>> = BTreeMap::new();
                for (m, name) in names.iter().enumerate() {
                    let links: Vec<PathBuf> = (0..below.len()).map(|b| mine.join(format!("to-{n}-{m}-{b}"))).collect();
                    let straight = [(1, links[0].join("sub/x")), (2, mine.join(format!("in-{n}")).join(name).join("x"))];
                    for (way, path) in links.iter().map(|link| (0, link.join("x"))).chain(straight) {
                        for (order, why) in changes_refused_at(&state, authority, &path, &mine) {
                            whys.entry((way, order)).or_default().insert(why);
                        }
                    }
                    // A folder made straight where the link leads.
                    if matches!(authority, WriteAuthority::Agent { .. }) {
                        for link in &links {
                            let why = Orders { state: &state, authority: authority.clone() }.mkdir(link).unwrap_err();
                            whys.entry((3, "make".into())).or_default().insert(why.message.replace(&text(link), "PATH"));
                        }
                    }
                }
                for ((way, order), said) in &whys {
                    assert_eq!(said.len(), 1, "{authority:?}: {order} by {way} in {}: {said:#?}", place.display());
                    assert!(!said.first().unwrap().contains("runs files from"), "{authority:?}: {order} in {}: {said:?}", place.display());
                }
                // Nor is one that is itself moved or deleted, or made.
                let allowed = [THREAD.to_owned()];
                for rest in ["missing/.git", "missing/.config", "missing/x"] {
                    let at = place.join(rest);
                    for why in [agent_refused(&state, &allowed, &at, true), agent_folder_refused(&state, &allowed, &at, true), state.agent_delete_refused(&state.seen(), &allowed, None, &Whereabouts::of(&at), true)] {
                        assert!(why.as_ref().is_some_and(|why| !why.contains("runs files from") && !why.contains("would hold")), "{}: {why:?}", at.display());
                    }
                }
            }
        }
        assert_eq!((tree(&dir.join("work")), tree(&hub), tree(&custom), tree(&own)), before);
        // By the place alone, in the home: a name below its keys, and a `.git` below that.
        for place in &at_home {
            for authority in all {
                let words: BTreeSet<Option<String>> = ["x", "name/x", "name/.git/x", "name/.git/hooks/x", "name/.bashrc"].iter().map(|rest| state.never_saved_in(&state.seen(), authority, "PATH", &place.join(rest), false)).collect();
                assert!(words.len() == 1 && words.first().unwrap().is_some(), "{authority:?}: {words:?}");
            }
        }

        // Outside those, for what it is, as before: hooks, which hold keys by
        // the same rule, and a login's programs too.
        std::fs::create_dir_all(work.join("repo/.git/hooks")).unwrap();
        std::fs::create_dir_all(own.join("repo/.git/hooks")).unwrap();
        const RUNS: &str = "it lies in a folder a system or tool runs files from";
        for folder in [work.join("repo"), own.join("repo")] {
            for rest in [".git/config", ".git/hooks/x", ".git/hooks/.ssh/x", ".git/agent_managed/x", ".config/systemd/user/x", "Library/LaunchAgents/x", ".husky/x"] {
                let path = folder.join(rest);
                for authority in all {
                    let why = state.target_for(authority, &text(&path)).unwrap_err().to_string();
                    assert_eq!(why, format!("{} is never saved: {RUNS}", path.display()), "{authority:?}");
                    assert_eq!(state.never_saved_in(&state.seen(), authority, "PATH", &path, false).unwrap(), format!("PATH is never saved: {RUNS}"));
                }
                let allowed = [THREAD.to_owned()];
                for why in [agent_refused(&state, &allowed, &path, true), agent_refused(&state, &allowed, &path, false), agent_folder_refused(&state, &allowed, &path, true)] {
                    assert_eq!(why.as_deref(), Some(RUNS), "{}", path.display());
                }
            }
            let startup = folder.join(".bashrc");
            assert!(state.target_for(&WriteAuthority::Member, &text(&startup)).unwrap_err().to_string().ends_with("it is a shell's startup file"));
            assert_eq!(agent_folder_refused(&state, &[THREAD.to_owned()], &startup, true).as_deref(), Some("it is a shell's startup file"));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// However deep a path is, by its own names or past a folder refused, what is
    /// there is not told by the words it is refused in: a link is refused by a
    /// shorter path than what is named past it, and that one may be short enough
    /// to be looked at whole where the other is not.
    #[cfg(unix)]
    #[test]
    fn a_refusal_says_nothing_of_what_is_there_however_deep() {
        use std::collections::BTreeSet;
        use std::os::unix::fs::symlink;
        let dir = scratch("deep-told");
        let (data, hub, work) = (dir.join("pill/node"), dir.join("pill/hub"), dir.join("work"));
        let mine = data.join("threads").join(THREAD).join("mine");
        std::fs::create_dir_all(mine.join("folder")).unwrap();
        std::fs::write(mine.join("mine.txt"), "one").unwrap();
        // (A hub's, kept on another disk: in no folder of that name.)
        let moved = dir.join("moved/keys");
        std::fs::create_dir_all(&moved).unwrap();
        std::fs::create_dir_all(&hub).unwrap();
        symlink(&moved, hub.join("agent_managed")).unwrap();
        let state = FileWriteState::with_budget(&data, 1 << 20).unwrap();
        // Each kind of folder refused, with as many above it: few, and about as
        // many as are looked at.
        let above = work.ancestors().count();
        let mut places = vec![moved, work.join(".ssh")];
        for many in HELD_WALK_MOST - 2..=HELD_WALK_MOST + 1 {
            let folder = work.join("a/".repeat(many - above));
            std::fs::create_dir_all(folder.join("agent_managed")).unwrap();
            std::fs::write(folder.join("record.db"), "a hub's").unwrap();
            assert_eq!(folder.join(".ssh").ancestors().skip(1).count(), many);
            places.extend([folder.join(".ssh"), folder.join("agent_managed")]);
            // A hub's too, far below a folder refused for its name alone.
            for (name, below) in [(".profile", HELD_BELOW_MOST + 1), (".claude/settings.json", HELD_BELOW_MOST)] {
                let hub = work.join("a/".repeat(many - above - below - name.split('/').count())).join(name).join("c/".repeat(below));
                std::fs::create_dir_all(hub.join("agent_managed")).unwrap();
                std::fs::write(hub.join("record.db"), "a hub's").unwrap();
                assert_eq!(hub.join("agent_managed").ancestors().skip(1).count(), many);
                places.push(hub.join("agent_managed"));
            }
        }
        let agent = WriteAuthority::agent(vec![THREAD.to_owned()]);
        // (All at once: each order looks at every folder above, a debug build slowly.)
        let told = |n: usize, place: &Path| {
            std::fs::create_dir_all(place.join("dir")).unwrap();
            for (name, to) in [("resolves", mine.join("folder")), ("dangling", place.join("gone"))] {
                symlink(to, place.join(name)).unwrap();
            }
            let mut said: [BTreeSet<String>; 4] = Default::default();
            for (m, name) in ["missing", "dir", "resolves", "dangling"].iter().enumerate() {
                for deep in ["", "sub", ".ssh", ".git", &"b/".repeat(HELD_WALK_MOST + 8), &format!("{}.git", "b/".repeat(HELD_WALK_MOST))] {
                    let link = mine.join(format!("to-{n}-{m}-{}", deep.len()));
                    let _ = std::fs::remove_file(&link);
                    symlink(place.join(name).join(deep), &link).unwrap();
                    let path = link.join("x");
                    let orders = Orders { state: &state, authority: agent.clone() };
                    let whys = [
                        Orders { state: &state, authority: WriteAuthority::Member }.write(&path),
                        orders.write(&path),
                        orders.mkdir(&path).err(),
                        orders.delete(&path),
                    ];
                    for (said, why) in said.iter_mut().zip(whys) {
                        said.insert(said_of(why, &path, &format!("{name}/{deep}")));
                    }
                }
            }
            for said in &said {
                assert_eq!(said.len(), 1, "{} folders above {}: {said:#?}", place.ancestors().count() - 1, place.display());
            }
        };
        std::thread::scope(|all| {
            for (n, place) in places.iter().enumerate() {
                let told = &told;
                all.spawn(move || told(n, place));
            }
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// By a way of more links than are followed nothing is said of what is past the
    /// one it is left at, by any order: not that a hub keeps a project's keys or its
    /// record there, that it is Pill's data or a thread's folder, nor that anything
    /// is. As by one that leads nowhere, wherever that link lies.
    #[cfg(unix)]
    #[test]
    fn a_way_by_too_many_links_says_nothing_of_what_is_past_it() {
        use pill_proto::node_files::FileMkdirArgs;
        use std::os::unix::fs::symlink;
        const FOLLOWED: usize = 40;
        // What every system follows itself (macOS 32, and the way may have others).
        const BY_ANY_SYSTEM: usize = if cfg!(target_os = "linux") { FOLLOWED } else { 30 };
        const PROJECT: &str = "prj_01JD0000000000000000000001";
        for linked in [false, true] {
            let dir = scratch("cut-told");
            // (The threads linked to the disk the data is on too: a place there is a
            // thread's but where it is the node's data or a hub's.)
            let on = if linked { dir.join("disk") } else { dir.clone() };
            let (data, hub, work) = (on.join("pill/node"), on.join("pill/hub"), dir.join("work"));
            if linked {
                std::fs::create_dir_all(&data).unwrap();
                symlink(&on, data.join("threads")).unwrap();
            }
            let own = data.join("threads").join(THREAD);
            let (mine, links) = (own.join("mine"), own.join("links"));
            let (keys, bare) = (dir.join("kept/.ssh"), dir.join("bare/.ssh"));
            for folder in [&links, &mine.join("folder"), &hub.join("agent_managed").join(PROJECT), &data.join("threads").join("thr_01JD0000000000000000000002"), &work.join(".ssh"), &keys.join("agent_managed"), &bare.join("agent_managed")] {
                std::fs::create_dir_all(folder).unwrap();
            }
            for file in [mine.join("mine.txt"), hub.join("record.db"), hub.join("agent_managed").join(PROJECT).join("id_ed25519"), keys.join("record.db"), keys.join("agent_managed/x")] {
                std::fs::write(file, "one").unwrap();
            }
            let state = FileWriteState::with_budget(&data, 1 << 20).unwrap();
            let thread = || Some(ThreadId::parse(THREAD).unwrap());
            let agent = WriteAuthority::agent(vec![THREAD.to_owned()]);
            let held = WriteAuthority::Agent { allowed_threads: vec![THREAD.to_owned()], roots: Some(vec![text(&dir)]), thread: thread() };
            let scoped = WriteAuthority::Scoped { roots: vec![text(&dir)], thread: thread() };
            // Each link and where it leads by its own place: `threads`, a link too, is
            // then none of those counted.
            let real = |path: &Path| path.canonicalize().unwrap();
            // Where the link it is left at leads, with what could be told of there.
            let id = format!("{PROJECT}/id_ed25519");
            let targets: [(PathBuf, &[&str]); 13] = [
                (on.clone(), &["pill/node"]),
                (on.join("pill"), &["x", "node"]),
                (data.clone(), &["x", "threads"]),
                (data.join("threads"), &["x"]),
                (hub.clone(), &["x", "agent_managed", "record.db"]),
                (hub.join("agent_managed"), &["x", PROJECT, &id]),
                (hub.join("agent_managed").join(PROJECT), &["x"]),
                (keys.clone(), &["agent_managed", "agent_managed/x", "record.db"]),
                (keys.join("agent_managed"), &["x", PROJECT]),
                (bare.clone(), &["agent_managed/x"]),
                (bare.join("agent_managed"), &["x"]),
                (mine.clone(), &["x"]),
                (mine.join("mine.txt"), &["x"]),
            ];
            let targets = targets.map(|(target, below)| (real(&target), below));
            let told = |n: usize, lies: &Path, authority: &WriteAuthority| {
                let first = lies.join(format!("first-{n}"));
                let link = |of: usize| if of == 0 { first.clone() } else { work.join(format!("link-{n}-{of}")) };
                for of in 1..=FOLLOWED {
                    symlink(link(of - 1), link(of)).unwrap();
                }
                let last = link(FOLLOWED);
                let orders = Orders { state: &state, authority: authority.clone() };
                let said = |target: &Path, rest: &str| {
                    let _ = std::fs::remove_file(&first);
                    symlink(target, &first).unwrap();
                    assert!(fw::leads_to(&last).cut() && !fw::leads_to(&link(FOLLOWED - 1)).cut(), "or this proves nothing");
                    let (path, named) = (last.join(rest), || text(&last.join(rest)));
                    let mut all = vec![
                        orders.write(&path),
                        state.stat(&FileStatOrder { id: "s".into(), authority: authority.clone(), args: FileStatArgs { path: named(), ..FileStatArgs::default() } }).error,
                        state.history(&FileHistoryOrder { id: "h".into(), authority: authority.clone(), args: FileHistoryArgs { path: named(), ..FileHistoryArgs::default() } }).error,
                    ];
                    if matches!(authority, WriteAuthority::Agent { .. }) {
                        all.extend([orders.edit(&path), orders.delete(&path), orders.mv(&path, &mine.join("taken"), false), orders.mv(&mine.join("mine.txt"), &path, false), orders.mv(&mine.join("folder"), &path, true)]);
                        all.extend([false, true].map(|parents| state.mkdir(&FileMkdirOrder { id: "m".into(), actor: Orders::ACTOR.into(), authority: authority.clone(), args: FileMkdirArgs { path: named(), parents } }).error));
                    }
                    let all = all.into_iter().map(|why| why.unwrap_or_else(|| panic!("{authority:?}: let through at {}", path.display()))).map(|why| (why.kind, why.message)).collect::<Vec<_>>();
                    // (Whose folder it is held to as well, which the words need not say.)
                    (all, thread_folder_of(&state, &named()))
                };
                let mut nowhere = std::collections::BTreeMap::new();
                for (target, below) in &targets {
                    for rest in *below {
                        let nowhere = nowhere.entry(*rest).or_insert_with(|| said(&dir.join("nowhere"), rest));
                        assert_eq!(&said(target, rest), nowhere, "{authority:?}: {rest} past a link in {} to {}", lies.display(), target.display());
                    }
                }
                // By one link fewer it is followed, where the system does too.
                let _ = std::fs::remove_file(&first);
                symlink(real(&mine), &first).unwrap();
                link(BY_ANY_SYSTEM - 1)
            };
            // The link it is left at in the caller's own folder too, where it is told
            // of the links.
            let (shut, links) = (work.join(".ssh"), real(&links));
            let lies = if linked { vec![&links] } else { vec![&work, &shut, &links] };
            let followed = std::thread::scope(|all| {
                let ways = [&agent, &held, &scoped, &WriteAuthority::Member].into_iter().flat_map(|authority| lies.iter().map(move |lies| (authority, *lies)));
                let told: Vec<_> = ways.enumerate().map(|(n, (authority, lies))| all.spawn({ let told = &told; move || told(n, lies, authority) })).collect();
                told.into_iter().map(|told| told.join().unwrap()).next().unwrap()
            });
            assert_eq!(Orders { state: &state, authority: agent.clone() }.write(&followed.join("new.txt")), None);
            assert!(mine.join("mine.txt").is_file() && mine.join("folder").is_dir() && keys.join("agent_managed/x").is_file());
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// An order refused at the end of as long a path as a system takes is
    /// answered soon: one link is enough to lead there, and none is stopped once
    /// it is begun.
    #[cfg(unix)]
    #[test]
    fn a_refusal_a_great_many_folders_deep_is_soon_said() {
        use std::os::unix::fs::symlink;
        const DEEP: usize = 1900;
        let dir = scratch("deep-soon");
        let (data, work) = (dir.join("custom"), dir.join("work"));
        let own = data.join("threads").join(THREAD);
        for folder in [&own, &work] {
            std::fs::create_dir_all(folder).unwrap();
        }
        let state = FileWriteState::with_budget(&data, 1 << 20).unwrap();
        // Refused last, and refused first.
        for (n, to) in [work.join("a/".repeat(DEEP)).join(".ssh"), work.join(".ssh").join("a/".repeat(DEEP))].iter().enumerate() {
            let link = own.join(format!("to-{n}"));
            symlink(to, &link).unwrap();
            let orders = Orders { state: &state, authority: WriteAuthority::agent(vec![THREAD.to_owned()]) };
            for order in ["write", "mkdir", "delete"] {
                let begun = std::time::Instant::now();
                let why = match order {
                    "write" => orders.write(&link.join("x")),
                    "mkdir" => orders.mkdir(&link).err(),
                    _ => orders.delete(&link.join("x")),
                };
                let took = begun.elapsed();
                assert!(why.unwrap().message.contains("holds keys"), "{order} by {n}");
                // (Minutes, were each folder on the way looked at.)
                assert!(took < Duration::from_secs(20), "{order} by {n}: {took:?}");
            }
        }
        assert_eq!(std::fs::read_dir(&work).unwrap().count(), 0, "nothing made");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A hub's record is looked for where a path leads, not where it would as
    /// written with a `..` after a link taken back: one beside a folder the path
    /// does not reach refuses nothing, and is not told of; one beside the folder
    /// it does reach is found, a key there or not yet, for a save and a look
    /// alike.
    #[cfg(unix)]
    #[test]
    fn a_hubs_record_is_looked_for_where_a_path_leads() {
        use std::os::unix::fs::symlink;
        let dir = scratch("record-way");
        let data = dir.join("node");
        let own = data.join("threads").join(THREAD);
        let (open, hubs) = (dir.join("open"), dir.join("hubs"));
        for folder in [&own, &open.join("sub"), &open.join("Q/agent_managed"), &hubs.join("sub"), &hubs.join("Q")] {
            std::fs::create_dir_all(folder).unwrap();
        }
        symlink(open.join("sub"), own.join("to-open")).unwrap();
        symlink(hubs.join("sub"), own.join("to-hubs")).unwrap();
        std::fs::write(hubs.join("Q/record.db"), "a hub's").unwrap();
        let state = FileWriteState::with_budget(&data, 1 << 20).unwrap();
        let thread = || Some(ThreadId::parse(THREAD).unwrap());
        let agent = WriteAuthority::agent(vec![THREAD.to_owned()]);
        let held = WriteAuthority::Agent { allowed_threads: vec![THREAD.to_owned()], roots: Some(vec![text(&dir)]), thread: thread() };
        let scoped = WriteAuthority::Scoped { roots: vec![text(&dir)], thread: thread() };
        let all = [&agent, &held, &scoped, &WriteAuthority::Member];
        let told = |authority: &WriteAuthority, path: &str| {
            let stat = state.stat(&FileStatOrder { id: "s".into(), authority: authority.clone(), args: FileStatArgs { path: path.into(), ..FileStatArgs::default() } });
            let history = state.history(&FileHistoryOrder { id: "h".into(), authority: authority.clone(), args: FileHistoryArgs { path: path.into(), ..FileHistoryArgs::default() } });
            (stat.reply.map(|reply| (reply.path, reply.version.exists, reply.writable)), stat.error, history.error)
        };
        // Away from the decoy: the file is one of the folder it leads to.
        let path = format!("{}/to-open/../Q/agent_managed/x", own.display());
        for exists in [false, true] {
            if exists {
                std::fs::write(open.join("Q/agent_managed/x"), "one").unwrap();
            }
            for authority in all {
                let said = || (state.target_for(authority, &path).map(|target| target.path().to_owned()), state.read_target(&state.seen(), authority, &path).map(|target| target.path().to_owned()), told(authority, &path));
                let absent = said();
                assert_eq!(absent.0, Ok(open.join("Q/agent_managed/x")), "{authority:?}");
                assert_eq!(absent.2, (Some((text(&open.join("Q/agent_managed/x")), exists, true)), None, None), "{authority:?}");
                std::fs::create_dir_all(own.join("Q")).unwrap();
                std::fs::write(own.join("Q/record.db"), "a decoy").unwrap();
                assert_eq!(said(), absent, "{authority:?}: {exists}");
                std::fs::remove_dir_all(own.join("Q")).unwrap();
            }
        }
        // Edited there too, with the decoy.
        std::fs::create_dir_all(own.join("Q")).unwrap();
        std::fs::write(own.join("Q/record.db"), "a decoy").unwrap();
        assert_eq!(Orders { state: &state, authority: agent.clone() }.edit(Path::new(&path)), None);
        assert_eq!(std::fs::read(open.join("Q/agent_managed/x")).unwrap(), b"two");
        std::fs::remove_dir_all(own.join("Q")).unwrap();
        // Into a hub's: none of its folder there, then the folder, then the key.
        let path = format!("{}/to-hubs/../Q/agent_managed/x", own.display());
        for step in 0..3 {
            match step {
                1 => std::fs::create_dir(hubs.join("Q/agent_managed")).unwrap(),
                2 => std::fs::write(hubs.join("Q/agent_managed/x"), "private").unwrap(),
                _ => {}
            }
            assert!(state.names_hub_keys(&path), "{step}");
            for authority in all {
                assert_eq!(state.target_for(authority, &path).map(|_| ()), Err(WriteError::Refused(format!("{path} is never saved: {HUB_AGENT_KEYS_UNWRITABLE}"))), "{authority:?}: {step}");
                assert_eq!(state.read_target(&state.seen(), authority, &path).map(|_| ()), Err(WriteError::Refused(format!("{path}: {}", crate::files::HUB_AGENT_KEYS_UNREADABLE))), "{authority:?}: {step}");
            }
        }
        // By a hard link to one of a hub's keys too, where a `..` leads to it.
        let key = dir.join("hub/agent_managed/prj_01JD0000000000000000000001/id_ed25519");
        std::fs::create_dir_all(key.parent().unwrap()).unwrap();
        std::fs::write(&key, "private").unwrap();
        std::fs::hard_link(&key, open.join("innocent")).unwrap();
        let hard = format!("{}/to-open/../innocent", own.display());
        assert!(state.names_hub_keys(&hard) && all.iter().all(|authority| state.target_for(authority, &hard).is_err() && told(authority, &hard).1.is_some()));
        // One that names no file is refused as that, and looked for nowhere:
        // not where a link leads that nothing is said of.
        std::fs::create_dir_all(dir.join("shut/.ssh/some/agent_managed")).unwrap();
        symlink(dir.join("shut/.ssh"), own.join("keys")).unwrap();
        for authority in all {
            let path = format!("{}/keys/some/agent_managed/x/..", own.display());
            let said = || state.target_for(authority, &path).unwrap_err();
            let absent = said();
            std::fs::write(dir.join("shut/.ssh/some/record.db"), "a hub's").unwrap();
            assert_eq!(said(), absent, "{authority:?}");
            std::fs::remove_file(dir.join("shut/.ssh/some/record.db")).unwrap();
        }
        // One reached by way of a folder whose name is no text is found as named.
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::ffi::OsStrExt;
            let odd = dir.join(std::ffi::OsStr::from_bytes(b"odd-\xff"));
            std::fs::create_dir_all(odd.join("Q/agent_managed")).unwrap();
            std::fs::write(odd.join("Q/record.db"), "a hub's").unwrap();
            symlink(&odd, own.join("to-odd")).unwrap();
            assert!(state.names_hub_keys(&text(&own.join("to-odd/Q/agent_managed/x"))));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A link is refused for where it lies only where nothing is changed or
    /// told of whoever asks: not one of the person's outside the folders a
    /// caller was given, nor one the node's own data is reached by.
    #[cfg(unix)]
    #[test]
    fn a_link_to_where_one_may_write_is_a_way_there() {
        use std::os::unix::fs::symlink;
        let dir = scratch("ways");
        let (work, given) = (dir.join("work"), dir.join("work/given"));
        std::fs::create_dir_all(&given).unwrap();
        std::fs::write(given.join("a.txt"), "a").unwrap();
        symlink(&given, dir.join("shortcut")).unwrap();
        // Where Pill's data is never read, linked to another drive.
        let (kept, drive) = (dir.join(".local/share/pill"), dir.join("drive"));
        std::fs::create_dir_all(kept.parent().unwrap()).unwrap();
        std::fs::create_dir_all(drive.join("node/threads").join(THREAD)).unwrap();
        symlink(&drive, &kept).unwrap();
        assert!(pill_files::denied(&kept));
        let state = FileWriteState::with_budget(&kept.join("node"), 1 << 20).unwrap();
        let thread = || Some(ThreadId::parse(THREAD).unwrap());
        let stat = |authority: &WriteAuthority, path: &Path| state.stat(&FileStatOrder { id: "s".into(), authority: authority.clone(), args: FileStatArgs { path: text(path), ..FileStatArgs::default() } });
        let agent = WriteAuthority::agent(vec![THREAD.to_owned()]);
        let held = WriteAuthority::Agent { allowed_threads: vec![THREAD.to_owned()], roots: Some(vec![text(&given)]), thread: thread() };
        let scoped = WriteAuthority::Scoped { roots: vec![text(&given)], thread: thread() };
        for authority in [&agent, &held, &scoped, &WriteAuthority::Member] {
            assert_eq!(state.target_for(authority, &text(&dir.join("shortcut/new.txt"))).unwrap().path(), given.join("new.txt"), "{authority:?}");
            assert_eq!(stat(authority, &dir.join("shortcut/a.txt")).error, None, "{authority:?}");
        }
        let own = kept.join("node/threads").join(THREAD);
        std::fs::write(own.join("mine.txt"), "mine").unwrap();
        for authority in [&agent, &held] {
            let orders = Orders { state: &state, authority: authority.clone() };
            assert_eq!(orders.mkdir(&dir.join("shortcut/made")).err(), None);
            assert_eq!(orders.delete(&dir.join("shortcut/made")), None);
            assert_eq!(stat(authority, &own.join("mine.txt")).error, None, "{authority:?}");
            assert_eq!(orders.mkdir(&own.join("made")).err(), None, "{authority:?}");
            assert_eq!(orders.delete(&own.join("made")), None, "{authority:?}");
            // Nothing else of Pill's by that same link.
            assert!(orders.mkdir(&kept.join("node/made")).is_err() && stat(authority, &kept.join("node/made")).error.is_some());
        }
        // One that holds keys is refused by a link in it, to anywhere.
        std::fs::create_dir(work.join(".ssh")).unwrap();
        symlink(&given, work.join(".ssh/out")).unwrap();
        symlink(work.join(".ssh"), work.join("keys")).unwrap();
        for authority in [&agent, &held, &scoped, &WriteAuthority::Member] {
            for path in [work.join(".ssh/out/a.txt"), work.join("keys/out/a.txt")] {
                assert!(state.target_for(authority, &text(&path)).is_err() && stat(authority, &path).error.is_some(), "{authority:?}: {}", path.display());
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A save that names no one is refused in one way, whatever it names; and
    /// below the node's own key, whether that key is there is not said.
    #[cfg(unix)]
    #[test]
    fn a_save_by_no_one_and_what_is_below_a_key_say_nothing() {
        let dir = scratch("no-one");
        let (data, work, key) = (dir.join("node"), dir.join("work"), dir.join("node.key"));
        for folder in [&data.join("threads").join(THREAD), &data.join("homes"), &work] {
            std::fs::create_dir_all(folder).unwrap();
        }
        std::os::unix::fs::symlink(data.join("homes"), work.join("in")).unwrap();
        std::os::unix::fs::symlink(dir.join("hub/agent_managed/x"), work.join("key")).unwrap();
        let state = FileWriteState::with_budget(&data, 1 << 20).unwrap();
        state.hold_key_file(Some(&key));
        for path in [work.join("a.txt"), work.join("in/a.txt"), work.join("key"), data.join("homes/a.txt"), work.join(".bashrc"), "a.txt".into()] {
            assert_eq!(state.target_for(&WriteAuthority::None, &text(&path)).unwrap_err(), WriteError::Refused("this save names no one who may write".into()), "{}", path.display());
        }
        for authority in [WriteAuthority::agent(Vec::new()), WriteAuthority::Member] {
            let below = || state.stat(&FileStatOrder { id: "s".into(), authority: authority.clone(), args: FileStatArgs { path: text(&key.join("x")), ..FileStatArgs::default() } }).error.unwrap();
            let absent = below();
            std::fs::write(&key, "key").unwrap();
            assert_eq!(below(), absent);
            std::fs::remove_file(&key).unwrap();
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Whether a hub's key is there is not said by a link of one's own that
    /// would lead to it.
    #[cfg(unix)]
    #[test]
    fn a_link_to_a_hubs_key_says_not_whether_it_is_there() {
        let dir = scratch("key-link");
        let (data, work, keys) = (dir.join("node"), dir.join("work"), dir.join("hub").join("agent_managed").join("prj_01JD0000000000000000000001"));
        for folder in [&data.join("threads").join(THREAD), &data.join("integrations"), &work, &keys] {
            std::fs::create_dir_all(folder).unwrap();
        }
        let state = FileWriteState::with_budget(&data, 1 << 20).unwrap();
        for (name, to) in [("key", keys.join("id_ed25519")), ("proof", data.join("integrations").join("host-proof"))] {
            let link = work.join(name);
            std::os::unix::fs::symlink(&to, &link).unwrap();
            for authority in [WriteAuthority::agent(vec![THREAD.to_owned()]), WriteAuthority::Member] {
                let orders = Orders { state: &state, authority: authority.clone() };
                let said = || {
                    let stat = state.stat(&FileStatOrder { id: "s".into(), authority: authority.clone(), args: FileStatArgs { path: text(&link), ..FileStatArgs::default() } });
                    [orders.write(&link), orders.edit(&link), orders.delete(&link), orders.mv(&link, &work.join("taken"), false), orders.mkdir(&link).err(), stat.error]
                };
                let absent = said();
                std::fs::write(&to, "private").unwrap();
                assert_eq!(said(), absent, "{name}: {authority:?}");
                std::fs::remove_file(&to).unwrap();
                assert!(absent.iter().all(Option::is_some));
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The threads' folders another node keeps in the home's `.pill` are never
    /// this one's to change, the same thread's too, with nothing in the
    /// environment to say that a node or a hub keeps its data there.
    #[cfg(unix)]
    fn another_nodes_threads_named_by_nothing(home: &Path) {
        assert!(std::env::var_os("PILL_NODE_DATA").is_none() && std::env::var_os("PILL_HUB_DATA").is_none());
        let pill = home.join(".pill");
        let elsewhere = scratch("own-folder-unnamed");
        let mine = elsewhere.join("node").join("threads").join(THREAD);
        std::fs::create_dir_all(&mine).unwrap();
        std::fs::write(mine.join("a.txt"), b"one").unwrap();
        let state = FileWriteState::with_budget(&elsewhere.join("node"), 1 << 20).unwrap();
        for data in [pill.join("node"), pill.join("hub").join("local-node").join("data")] {
            let theirs = data.join("threads").join(THREAD);
            std::fs::create_dir_all(theirs.join("empty")).unwrap();
            std::fs::write(theirs.join("file.txt"), b"one").unwrap();
            let before = tree(&pill);
            let held = WriteAuthority::Agent { allowed_threads: vec![THREAD.to_owned()], roots: Some(vec![text(&theirs)]), thread: Some(ThreadId::parse(THREAD).unwrap()) };
            for (authority, why) in [(WriteAuthority::agent(vec![THREAD.to_owned()]), "Pill's own state"), (held, "")] {
                let agent = Orders { state: &state, authority };
                let (file, new) = (theirs.join("file.txt"), theirs.join("new"));
                for (what, error) in [
                    ("write", agent.write(&file)),
                    ("write new", agent.write(&new)),
                    ("edit", agent.edit(&file)),
                    ("delete", agent.delete(&file)),
                    ("delete a folder", agent.delete(&theirs.join("empty"))),
                    ("move out", agent.mv(&file, &mine.join("taken"), true)),
                    ("move in", agent.mv(&mine.join("a.txt"), &new, true)),
                    ("move in it", agent.mv(&file, &new, false)),
                    ("make", agent.mkdir(&new).err()),
                    ("make it", agent.mkdir(&theirs).err()),
                ] {
                    let error = error.unwrap_or_else(|| panic!("{what} in {}", theirs.display()));
                    assert!(error.kind == FileWriteErrorKind::Refused && error.message.contains(why), "{what}: {}", error.message);
                }
            }
            assert_eq!(tree(&pill), before);
        }
        assert!(mine.join("a.txt").is_file() && !mine.join("taken").exists());
        let _ = std::fs::remove_dir_all(&elsewhere);
    }

    /// Whether a link is at `~/.pill`, or at a folder on the way to where another
    /// node there keeps its threads' folders, is not told from anything else
    /// there, or nothing, by what is refused below: all of it in the same words,
    /// this node's data elsewhere. In the home, and in one by its path alone.
    /// `HOME` is the whole process's, so this runs itself again as a child.
    #[cfg(unix)]
    #[test]
    fn another_nodes_folders_say_not_which_of_them_is_a_link() {
        use std::collections::{BTreeMap, BTreeSet};
        use std::os::unix::fs::symlink;
        const DIR: &str = "PILL_TEST_ANOTHER_NODES_DIR";
        const NAME: &str = "file_write::tests::another_nodes_folders_say_not_which_of_them_is_a_link";
        const OTHER: &str = "thr_01JD0000000000000000000002";
        let Some(dir) = std::env::var_os(DIR).map(PathBuf::from) else {
            let dir = scratch("another-nodes");
            let home = dir.join("homes/ana");
            std::fs::create_dir_all(&home).unwrap();
            let mut child = std::process::Command::new(std::env::current_exe().unwrap());
            child.args(["--exact", NAME, "--nocapture"]).env(DIR, &dir).env("HOME", &home).env_remove("PILL_NODE_DATA").env_remove("PILL_HUB_DATA");
            let out = child.output().unwrap();
            let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
            assert!(out.status.success() && said.contains("1 passed"), "{said}");
            let _ = std::fs::remove_dir_all(&dir);
            return;
        };
        let data = dir.join("srv/node");
        let mine = data.join("threads").join(THREAD).join("mine");
        // (`led-to`: what `~/.pill` leads to is Pill's own, so nothing else's.)
        for folder in ["folder", "led-to"] {
            std::fs::create_dir_all(mine.join(folder)).unwrap();
        }
        std::fs::write(mine.join("mine.txt"), "one").unwrap();
        let state = FileWriteState::with_budget(&data, 1 << 20).unwrap();
        let thread = || Some(ThreadId::parse(THREAD).unwrap());
        // (Where one may be made: else the home alone.)
        let shaped = ShapedHome::new().filter(|shaped| shaped.fresh);
        let homes: Vec<PathBuf> = [dir.join("homes/ana")].into_iter().chain(shaped.as_ref().map(|shaped| shaped.home.clone())).collect();
        for (n, home) in homes.iter().enumerate() {
            let pill = home.join(".pill");
            let to_home = mine.join(format!("to-home-{n}"));
            symlink(home, &to_home).unwrap();
            let clear = || {
                let _ = std::fs::remove_file(&pill);
                let _ = std::fs::remove_dir_all(&pill);
            };
            let all = [
                WriteAuthority::agent(vec![THREAD.to_owned()]),
                WriteAuthority::Scoped { roots: vec![text(&dir), text(home)], thread: thread() },
                WriteAuthority::Member,
            ];
            for (level, threads) in [("", "node/threads"), ("node", "node/threads"), ("node/threads", "node/threads"), ("hub/local-node/data/threads", "hub/local-node/data/threads")] {
                let at: PathBuf = pill.join(level).components().collect();
                let mut below: Vec<PathBuf> = ["", "x", "x/.git/x"].iter().map(|rest| at.join(rest).components().collect()).collect();
                below.extend([THREAD, &format!("{THREAD}/x"), &format!("{THREAD}/.git/x"), &format!("{OTHER}/x")].map(|rest| pill.join(threads).join(rest)));
                let mut whys: BTreeMap<(usize, usize, PathBuf, String), BTreeSet<String>> = BTreeMap::new();
                for what in ["missing", "file", "folder", "resolves", "dangling"] {
                    clear();
                    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
                    match what {
                        "missing" => {}
                        "file" => std::fs::write(&at, "x").unwrap(),
                        "folder" => std::fs::create_dir(&at).unwrap(),
                        "resolves" => symlink(mine.join("led-to"), &at).unwrap(),
                        _ => symlink(mine.join("gone"), &at).unwrap(),
                    }
                    let before = (tree(home), tree(&mine));
                    for (a, authority) in all.iter().enumerate() {
                        for path in &below {
                            for (way, path) in [path.clone(), to_home.join(path.strip_prefix(home).unwrap())].iter().enumerate() {
                                for (order, why) in refused_at(&state, authority, path, &mine) {
                                    whys.entry((a, way, path.clone(), order)).or_default().insert(why);
                                }
                            }
                        }
                    }
                    assert_eq!((tree(home), tree(&mine)), before, "{what} at {}: nothing changed", at.display());
                }
                for ((a, way, path, order), said) in &whys {
                    let what = format!("{:?}: {order} {}, by {level:?}", all[*a], path.display());
                    assert_eq!(said.len(), 1, "{what}: {said:#?}");
                    // (Before that a path may be refused as it is written, with no
                    // look at the disk: for a `.git` it names, by the link too.)
                    let told = ["stat", "history"].contains(&order.as_str());
                    let written = write_path_refused(&text(path)).is_some();
                    assert!(*way == 0 || told || written || said.first().unwrap().contains("keys, logins or Pill's own state"), "{what}: {said:?}");
                }
            }
            clear();
        }
        // What else holds keys in a home, and a project's `.pill`, as before.
        let home = &homes[0];
        let allowed = [THREAD.to_owned()];
        assert_eq!(agent_refused(&state, &allowed, &home.join(".ssh/x"), true).as_deref(), Some("it holds keys or logins"));
        assert_eq!(agent_refused(&state, &allowed, &home.join("work/.pill/x"), true), None);
        assert_eq!(state.never_saved_in(&state.seen(), &WriteAuthority::Member, "PATH", &home.join("work/.pill/x"), true), None);
    }

    /// In a thread's own folder, a folder is what it is called in there alone, by
    /// every order: one that would be the system's or a home's at the top of a
    /// machine is the thread's, and what holds keys anywhere, or runs what is in
    /// it, is refused in it as ever.
    #[cfg(target_os = "linux")]
    fn an_own_folder_is_read_from_its_top(state: &FileWriteState, own: &Path) {
        let thread = || Some(ThreadId::parse(THREAD).unwrap());
        let all = [
            WriteAuthority::agent(vec![THREAD.to_owned()]),
            WriteAuthority::Agent { allowed_threads: vec![THREAD.to_owned()], roots: Some(Vec::new()), thread: thread() },
            WriteAuthority::Scoped { roots: Vec::new(), thread: thread() },
            WriteAuthority::Member,
        ];
        let mine = own.join("read-from-top");
        std::fs::create_dir_all(mine.join("folder")).unwrap();
        std::fs::write(mine.join("mine.txt"), b"one").unwrap();
        // (There already: a drive that folds letters reads it as the thread's folder
        // itself, which in a `~/.pill` no one makes. What lies in it is the thread's.)
        let folds_to_own = own.join("\u{200B}");
        std::fs::create_dir_all(&folds_to_own).unwrap();
        for authority in &all {
            let orders = Orders { state, authority: authority.clone() };
            for folder in ["etc/shadow", "etc/sudoers.d", "home/u/.pill", "root/.pill", "\u{200B}/~/notes"].map(|folder| own.join(folder)) {
                if matches!(authority, WriteAuthority::Agent { .. }) {
                    // Made, moved and deleted itself too.
                    assert_eq!(orders.mkdir(&folder), Ok(true), "{}", folder.display());
                    let away = mine.join("away");
                    assert_eq!((orders.mv(&folder, &away, false), orders.mv(&away, &folder, false), orders.delete(&folder)), (None, None, None), "{}", folder.display());
                }
                std::fs::create_dir_all(&folder).unwrap();
                open_at(state, authority, &folder);
                std::fs::remove_dir_all(&folder).unwrap();
                // A `.git` below is said to be one.
                for (order, why) in changes_refused_at(state, authority, &folder.join(".git/x"), &mine) {
                    assert!(why.contains("runs files from"), "{authority:?}: {order} in {}: {why}", folder.display());
                }
            }
            // (As a drive that folds letters reads it too, from there where its
            // first part is nothing to one.) Nor is it told of, there or not.
            for path in [
                ".ssh/id_rsa", "etc/shadow/.ssh/id_rsa", "home/u/.pill/.aws/x", "~/.pill/x", "~/.p\u{200B}ill/x", "~/.p\u{200B}ill/sub/x", ".\u{17F}sh/id_rsa",
                "\u{200B}/~/.pill/x", "\u{200B}/\u{200B}/~/.pill/x", "\u{200B}/.\u{200B}/~/.p\u{200B}ill/sub/x", "\u{200B}/etc/shadow",
            ]
            .map(|path| own.join(path))
            {
                let absent = refused_at(state, authority, &path, &mine);
                for (order, why) in &absent {
                    let told = ["stat", "history"].contains(&order.as_str());
                    assert!(if told { why.contains(TOLD_NOTHING) || why.contains(OUTSIDE_ALLOWED) } else { why.contains("holds keys") }, "{authority:?}: {order} {}: {why}", path.display());
                }
                let made = path.ancestors().take_while(|above| !above.exists()).last().unwrap();
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(&path, b"one").unwrap();
                assert_eq!(refused_at(state, authority, &path, &mine), absent, "{authority:?}: {}", path.display());
                std::fs::remove_dir_all(made).or_else(|_| std::fs::remove_file(made)).unwrap();
            }
        }
        std::fs::remove_dir_all(&mine).unwrap();
        std::fs::remove_dir_all(&folds_to_own).unwrap();
        // At the top of the machine each is what it is called.
        let allowed = [THREAD.to_owned()];
        for path in ["/etc/shadow/x", "/etc/sudoers.d/x", "/home/u/.pill/x", "/root/.pill/x"].map(Path::new) {
            for itself in [false, true] {
                assert!(agent_refused(state, &allowed, path, itself).is_some(), "{}", path.display());
            }
            for authority in &all {
                assert!(state.never_saved_in(&state.seen(), authority, "PATH", path, false).is_some(), "{authority:?}: {}", path.display());
            }
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn an_own_folder_is_read_from_its_top_wherever_it_lies() {
        let dir = scratch("own-top");
        let data = dir.join("custom");
        let own = data.join("threads").join(THREAD);
        std::fs::create_dir_all(&own).unwrap();
        an_own_folder_is_read_from_its_top(&FileWriteState::with_budget(&data, 1 << 20).unwrap(), &own);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What the node keeps in a thread's folder is told by its first name
    /// alone, as a drive may fold it; the worktree only as itself.
    #[test]
    fn what_is_kept_for_a_thread_is_told_by_its_first_name() {
        for name in [".pill-skills", ".pill-skills/a/SKILL.md", ".PILL-Skills/a", ".pill-\u{17F}kills", ".pill-hub-skills.json", ".pill-hub-skills.json/x", ".tree.git-common", ".tree.git-common/config", ".TREE.git-common"] {
            assert!(kept_for_thread(Path::new(name), true) && kept_for_thread(Path::new(name), false), "{name}");
        }
        assert!(kept_for_thread(Path::new("tree"), true) && kept_for_thread(Path::new("Tree"), true) && !kept_for_thread(Path::new("tree"), false));
        for name in ["", "tree/src", "tree/tree", "tree/.pill-skills", "sub/.pill-skills", "sub/tree", ".pill-skills-notes", "trees", ".tree.git-common.md", "notes.md"] {
            assert!(!kept_for_thread(Path::new(name), true) && !kept_for_thread(Path::new(name), false), "{name}");
        }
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
                    assert_ne!(said(&given, &path), nothing(authority, &path), "{path}: in one it is given it is told");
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
            data.join("integrations/left-behind/0123abcd/default/login.json"),
            data.join("integrations/set-aside/acme-0123abcd/default/login.json"),
            data.join("integrations/local/acme/default/cache/deno/mod.ts"),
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
