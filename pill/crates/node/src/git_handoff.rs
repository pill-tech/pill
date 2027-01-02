//! Branch handoffs on this node, for the hub (`branch_publish`,
//! `branch_fetch`, `git_fetch`): a thread's committed branch bundled and
//! read back in pieces, whether its repository holds a handoff's base, and
//! a verified handoff (with the hub's bridge, of one pack or several, for a shallow checkout)
//! fetched into it. The same on a machine and in a cloud sandbox: the
//! sandbox server is this node.
//!
//! A fetch from origin (`git_fetch`) comes as a handoff does, bundled on
//! the hub from its cache of origin, and lands where the hub asks
//! ([`pill_proto::wire::check_handoff_target_ref`]): with
//! [`pill_proto::wire::GIT_FETCH_REFS_FEATURE`], which this node says, on
//! `refs/remotes/origin/<branch>` (moved as origin moves it) or
//! `refs/tags/<tag>` (never moved once held). A thread that only reads has
//! it fetched, never checked out.
//!
//! A thread names only folders inside its own, and may write in them all the
//! while: a folder looked at may be a link elsewhere by the time git goes
//! there. So a git run there reads in the thread's folder and the repository it
//! is of alone: one whose answer leaves here (an export, a checkpoint's list, a
//! base check) writes nothing there ([`Git::reading_within`]), and a fetch
//! writes in no other, and reads its own bundle besides ([`Git::within`]).
//! What moves between the hub
//! and here are bundles and packs, never a key: the hub keeps those.
//! For a cloud sandbox's checkpoint the hub asks which branches and
//! detached worktrees hold commits origin lacks
//! ([`pill_proto::wire::GIT_CHECKPOINT_BRANCHES_FEATURE`]), and has each
//! bundled as a publish is: nothing in the repository is written for it.
//!
//! Bundles and pieces wait in `<data>/git-handoffs/` (this user's alone),
//! each removed once used. What a fetch the hub gave up on left is removed
//! as the hub says so ([`pill_proto::wire::GitBundleDiscard`]: that fetch's
//! own, or, from a hub that just started, all there was), and anything still
//! left behind after [`STAGED_TTL`]. All that is staged at once is held to
//! [`STAGED_BYTES_MOST`] and [`STAGED_FILES_MOST`].

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use base64::Engine as _;
use pill_git_confine::Folder;
use pill_git_handoff::{checked_prerequisites, is_local_origin_url, local_origin_path, unique_name, ApplyRequest, BridgeFiles, BridgePackFile, ExportRequest, Git};
use pill_proto::wire::{
    GitBundleApplied, GitBundleApply, GitBundleBaseChecked, GitBundleCheckBase, GitBundleDiscard, GitBundleExport, GitBundleExported, GitBundlePiece, GitBundleReadPiece, GitBundleStagePiece, GitBundleStaged, GitCheckpointBranches, GitCheckpointBranchesResult, GitPayload, GitStageKind, HubFrame, NodeFrame,
    check_commit_sha, ATTACHMENT_PIECE_MOST, GIT_HANDOFF_BRIDGE_PACKS_MOST, GIT_HANDOFF_BRIDGE_SINGLE_MOST, GIT_HANDOFF_BUNDLE_MOST, GIT_HANDOFF_INLINE_MOST, GIT_STAGED_MOST_REFUSAL,
};
use pill_proto::ThreadId;

use crate::node::Node;
use crate::sessions::expand;

/// How many local `origin`s are followed, clone to clone, to the network
/// remote the first was cloned from ([`resolve_local_origin_within`]).
pub const MAX_LOCAL_ORIGIN_HOPS: usize = 4;

/// How long a staged bundle or piece is kept unused (since it was written,
/// or a piece of it last read, [`read_piece`]): a bridge's first pack waits
/// for all the others, up to 1 GiB over a slow link.
pub const STAGED_TTL: Duration = Duration::from_secs(2 * 60 * 60);

/// The most bytes staged at once for every fetch on this node together: two
/// of the largest (a whole bridge of 1 GiB and a bundle of 1 GiB beside it)
/// and 2 GiB for more.
pub const STAGED_BYTES_MOST: u64 = 6 << 30;
/// The most files staged at once.
pub const STAGED_FILES_MOST: usize = 256;

/// How much older than a discard of everything a file must be to go with it:
/// a file's time may read a little behind the clock.
const DISCARD_SLACK: Duration = Duration::from_secs(1);

/// How often an order sweeps what was staged, at most: a large bundle comes
/// in a thousand orders or more, a piece each.
const SWEEP_EVERY: Duration = Duration::from_secs(60);
/// When an order last swept.
static LAST_SWEEP: Mutex<Option<Instant>> = Mutex::new(None);

/// Whether an order at `now` sweeps: the first does, then one every
/// [`SWEEP_EVERY`], kept in `last`.
fn sweep_due(last: &Mutex<Option<Instant>>, now: Instant) -> bool {
    let mut last = last.lock().unwrap_or_else(PoisonError::into_inner);
    let due = last.is_none_or(|at| now.saturating_duration_since(at) >= SWEEP_EVERY);
    if due {
        *last = Some(now);
    }
    due
}

/// How long an answer is kept to be said again: longer than the hub waits for
/// one.
const ANSWER_KEPT: Duration = Duration::from_secs(10 * 60);
/// The most answers kept, and the most bytes of them written out.
const ANSWERS_MOST: usize = 1024;
const ANSWER_BYTES_MOST: usize = 16 << 20;

/// The handoffs' orders this node took, by id: each done once, and one heard
/// again (the hub sends those it has no answer to again on a new connection,
/// [`pill_proto::wire::GIT_ORDER_REPLAY_FEATURE`]) answered as before.
#[derive(Default)]
pub struct Orders(Mutex<Taken>);

#[derive(Default)]
struct Taken {
    /// Each order's answer; none while it is being done.
    by_id: HashMap<String, Option<NodeFrame>>,
    /// Those answered, oldest first: when, and how large.
    answered: VecDeque<(Instant, String, usize)>,
    bytes: usize,
}

/// What to do with an order as it comes ([`Orders::take`]).
#[derive(Debug, PartialEq)]
enum Heard {
    /// Do it, and say so ([`Orders::answered`]).
    New,
    /// It is being done: its answer comes.
    Running,
    /// It was done: this was its answer.
    Before(Box<NodeFrame>),
}

impl Orders {
    fn take(&self, id: &str, now: Instant) -> Heard {
        let mut taken = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        taken.let_go(now);
        match taken.by_id.get(id) {
            Some(Some(answer)) => Heard::Before(Box::new(answer.clone())),
            Some(None) => Heard::Running,
            None => {
                taken.by_id.insert(id.to_owned(), None);
                Heard::New
            }
        }
    }

    fn answered(&self, id: &str, answer: &NodeFrame, now: Instant) {
        let size = serde_json::to_string(answer).map_or(0, |text| text.len());
        let mut taken = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        taken.by_id.insert(id.to_owned(), Some(answer.clone()));
        taken.answered.push_back((now, id.to_owned(), size));
        taken.bytes += size;
        taken.let_go(now);
    }
}

impl Taken {
    /// Lets go of the oldest answers past what is kept; never of an order
    /// still being done.
    fn let_go(&mut self, now: Instant) {
        while let Some((at, _, _)) = self.answered.front() {
            if self.answered.len() <= ANSWERS_MOST && self.bytes <= ANSWER_BYTES_MOST && now.saturating_duration_since(*at) < ANSWER_KEPT {
                return;
            }
            if let Some((_, id, size)) = self.answered.pop_front() {
                self.by_id.remove(&id);
                self.bytes -= size;
            }
        }
    }
}

/// Whether a frame is a handoff's: taken by [`take`].
pub fn is_order(frame: &HubFrame) -> bool {
    matches!(frame, HubFrame::GitBundleExport(_) | HubFrame::GitBundleReadPiece(_) | HubFrame::GitBundleCheckBase(_) | HubFrame::GitBundleStagePiece(_) | HubFrame::GitBundleApply(_) | HubFrame::GitBundleDiscard(_) | HubFrame::GitCheckpointBranches(_))
}

/// Does a handoff's order off the line, answered by its own frame (a discard
/// by none): once by its id, heard again or not ([`Orders`]).
pub fn take(node: &Arc<Node>, frame: HubFrame) {
    if let HubFrame::GitBundleDiscard(order) = frame {
        // As it came: what is staged after it is never taken for what was
        // there before.
        let (dir, came) = (staging_dir(node), SystemTime::now());
        drop(tokio::task::spawn_blocking(move || discard(&dir, &order, came)));
        return;
    }
    // A piece read and left there is read again as well as said again, and
    // not worth keeping.
    let once = match &frame {
        HubFrame::GitBundleReadPiece(order) if !order.release => None,
        _ => order_id(&frame),
    };
    if let Some(id) = &once {
        match node.git_orders.take(id, Instant::now()) {
            Heard::New => {}
            Heard::Running => return,
            Heard::Before(answer) => return node.link.send(*answer),
        }
    }
    // From here, before a discard that comes after it is looked at.
    let pinned = match &frame {
        HubFrame::GitBundleApply(order) => Some(Pinned::by(&staging_dir(node), order)),
        _ => None,
    };
    let node = node.clone();
    tokio::spawn(async move {
        let answer = answer(&node, frame).await;
        drop(pinned);
        if let Some(answer) = answer {
            if let Some(id) = &once {
                node.git_orders.answered(id, &answer, Instant::now());
            }
            node.link.send(answer);
        }
    });
}

/// The answer to a handoff's order, worked out off the runtime.
pub async fn answer(node: &Arc<Node>, frame: HubFrame) -> Option<NodeFrame> {
    let dir = staging_dir(node);
    let id = order_id(&frame)?;
    let node = node.clone();
    // As it came: a wait for a thread to do it on is counted too, as the hub
    // counts it.
    let git = git();
    let worked = tokio::task::spawn_blocking(move || {
        if sweep_due(&LAST_SWEEP, Instant::now()) {
            sweep(&dir, STAGED_TTL);
        }
        match frame {
            HubFrame::GitBundleExport(order) => NodeFrame::GitBundleExported(export(&node, &dir, &order, git)),
            HubFrame::GitBundleReadPiece(order) => NodeFrame::GitBundlePiece(read_piece(&dir, &order)),
            HubFrame::GitBundleCheckBase(order) => NodeFrame::GitBundleBaseChecked(check_base(&node, &order, git)),
            HubFrame::GitBundleStagePiece(order) => NodeFrame::GitBundleStaged(stage(&node, &dir, &order)),
            HubFrame::GitBundleApply(order) => NodeFrame::GitBundleApplied(apply(&node, &dir, &order, &git)),
            HubFrame::GitCheckpointBranches(order) => NodeFrame::GitCheckpointBranchesResult(checkpoint_branches(&node, &order, git)),
            _ => unreachable!("only handoff orders are taken"),
        }
    })
    .await;
    Some(worked.unwrap_or_else(|err| failed(&id, &format!("the handoff's work did not finish: {err}"))))
}

fn order_id(frame: &HubFrame) -> Option<String> {
    Some(match frame {
        HubFrame::GitBundleExport(o) => o.id.clone(),
        HubFrame::GitBundleReadPiece(o) => o.id.clone(),
        HubFrame::GitBundleCheckBase(o) => o.id.clone(),
        HubFrame::GitBundleStagePiece(o) => o.id.clone(),
        HubFrame::GitBundleApply(o) => o.id.clone(),
        HubFrame::GitCheckpointBranches(o) => o.id.clone(),
        _ => return None,
    })
}

/// A failure answered as an export's (the hub reads the error under its id
/// whatever frame it waits for).
fn failed(id: &str, why: &str) -> NodeFrame {
    NodeFrame::GitBundleExported(GitBundleExported { id: id.to_owned(), error: Some(why.to_owned()), ..Default::default() })
}

/// Where bundles and pieces wait: this user's alone.
fn staging_dir(node: &Node) -> PathBuf {
    node.shared.config.data.join("git-handoffs")
}

/// Removes what waited longer than `ttl`.
pub fn sweep(dir: &Path, ttl: Duration) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let old = entry.metadata().and_then(|m| m.modified()).ok().and_then(|at| at.elapsed().ok()).is_some_and(|age| age > ttl);
        if old {
            // A detached commit's scratch repository, left by a node that
            // stopped midway: a folder of this node's own making.
            if entry.file_name().to_string_lossy().starts_with(pill_git_handoff::DETACHED_SCRATCH_PREFIX) && entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                let _ = std::fs::remove_dir_all(entry.path());
            } else {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
}

/// A staged file by its token: refused unless the token is one this node
/// makes (no path in it).
fn staged(dir: &Path, token: &str, kind: &str) -> Result<PathBuf, String> {
    let ok = token.len() == 27 && token.starts_with("gh-") && token[3..].bytes().all(|b| b.is_ascii_hexdigit());
    if !ok {
        return Err("no staged handoff goes by that token".into());
    }
    Ok(dir.join(format!("{kind}-{token}")))
}

/// `asked` (absolute, or under `own`) inside `own` once every link is
/// followed; `own` itself when none is asked.
pub fn within(own: &Path, asked: Option<&str>) -> Result<PathBuf, String> {
    let Some(asked) = asked.map(str::trim).filter(|a| !a.is_empty()) else { return Ok(own.to_path_buf()) };
    if asked.chars().any(char::is_control) {
        return Err("a folder's name holds no control character".into());
    }
    let path = expand(asked);
    let path = if path.is_absolute() { path } else { own.join(path) };
    let real = path.canonicalize().map_err(|e| format!("{asked}: {e} (this thread's folder is {}: name a folder inside it, or leave `folder` out for it)", own.display()))?;
    if real.starts_with(own) {
        Ok(real)
    } else {
        // Both paths said: what was asked (and where it led, once links
        // were followed) and the thread's own folder a handoff stays in.
        let led = if real.as_path() == Path::new(asked) { String::new() } else { format!(" (it is {})", real.display()) };
        Err(format!(
            "`folder` {asked}{led} is outside this thread's folder {}: a handoff is made and taken only in the thread's own. Name a folder inside it, or leave `folder` out for it",
            own.display()
        ))
    }
}

/// How long all the git of one order may take here, every command of it
/// together, the digests between them and a wait for the folder ([`Busy`])
/// included: a bundle of up to [`GIT_HANDOFF_BUNDLE_MOST`] takes longer to
/// make, check or fetch than the library's own default gives one command, and
/// the hub waits 300 s for the whole answer (its `git_handoff::NODE_WAIT`).
/// The 30 s less are for the command under way then to be ended and what it
/// left looked at ([`pill_git_handoff::PAST_DEADLINE_MOST`], 15 s), and for
/// what no git does ([`UNDO_AND_ANSWER`]).
const NODE_GIT_WAIT: Duration = Duration::from_secs(270);
/// Kept after that for a repository made for the order to be taken away, and
/// for the answer to reach the hub.
const UNDO_AND_ANSWER: Duration = Duration::from_secs(15);
const _: () = assert!(NODE_GIT_WAIT.as_secs() + pill_git_handoff::PAST_DEADLINE_MOST.as_secs() + UNDO_AND_ANSWER.as_secs() <= 300, "an order cut short must be answered while the hub still waits for it");

/// The git of one order, its time ([`NODE_GIT_WAIT`]) counted from now: one
/// is made as the order is taken, and all it runs is run by that one.
fn git() -> Git {
    Git::default().with_wait(NODE_GIT_WAIT).with_deadline(Instant::now() + NODE_GIT_WAIT)
}

/// Refused once the time of the order `git` is for is up: an answer told since
/// may be none git gave (a commit not found, for one not looked for).
fn in_time(git: &Git) -> Result<(), String> {
    if git.out_of_time() {
        return Err(format!("this took the {} s a machine has for all of it: ask again", NODE_GIT_WAIT.as_secs()));
    }
    Ok(())
}

/// Where a handoff is fetched to (`branch_fetch`): a repository there
/// already, or a folder with none yet that one is made in when it lands.
/// Publishing still needs a repository ([`within`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FetchTarget {
    /// A folder in a Git working tree.
    ExistingRepo(PathBuf),
    /// An empty folder in no repository: `git init`ed when a handoff lands.
    EmptyDir(PathBuf),
    /// A folder not there yet, under one in no repository: made (from
    /// `create_root`, the first folder of it missing) and `git init`ed when
    /// a handoff lands.
    NewDir { path: PathBuf, create_root: PathBuf },
}

impl FetchTarget {
    /// The folder the handoff lands in.
    pub fn path(&self) -> &Path {
        match self {
            FetchTarget::ExistingRepo(path) | FetchTarget::EmptyDir(path) | FetchTarget::NewDir { path, .. } => path,
        }
    }
}

/// The thread's own folder, every link followed.
fn own_of(node: &Node, thread: &ThreadId) -> Result<PathBuf, String> {
    let row = node.store().thread(thread).map_err(|e| e.to_string())?.ok_or_else(|| format!("thread {thread} is not on this node"))?;
    expand(&row.folder).canonicalize().map_err(|e| format!("this thread's folder {}: {e}", row.folder))
}

/// Why a folder in a repository is not made one of its own: `asked`, the
/// name it was given, when that is not `at` itself.
fn nested(asked: Option<&str>, at: &Path) -> String {
    let said = format!("{} is inside a Git repository already; fetch into it, or name a new folder outside it", at.display());
    match asked {
        Some(asked) => format!("{asked}: {said}"),
        None => said,
    }
}

/// Whether `dir`, in `own`, is in a repository, as [`nested`] refuses. An
/// error where that one is damaged: none is made in it either.
fn in_repository(git: &Git, dir: &Path) -> Result<bool, String> {
    Ok(git.toplevel(dir)?.is_some() || git.in_repository(dir)?)
}

/// What `asked` (absolute, or under `own`; `own` itself when none is
/// asked) is for a fetch, never anywhere a link or `..` takes outside
/// `own`: a repository's folder; an empty folder in none; or, when named,
/// a folder not there yet under one in none (never one inside a
/// repository, so a mistyped name never makes a repository within one).
pub fn within_for_fetch(own: &Path, asked: Option<&str>) -> Result<FetchTarget, String> {
    target_in(&git().reading_within(own), own, asked)
}

/// [`within_for_fetch`], told by `git`, which reads in `own` alone.
fn target_in(git: &Git, own: &Path, asked: Option<&str>) -> Result<FetchTarget, String> {
    let named = asked.map(str::trim).filter(|a| !a.is_empty());
    if named.is_some_and(|a| a.chars().any(char::is_control)) {
        return Err("a folder's name holds no control character".into());
    }
    let label = named.unwrap_or(".");
    let path = match named {
        Some(asked) => {
            let path = expand(asked);
            if path.is_absolute() {
                path
            } else {
                own.join(path)
            }
        }
        None => own.to_path_buf(),
    };
    if named.is_none() && path.symlink_metadata().is_err() {
        return Err(format!("this thread's folder {} is gone", own.display()));
    }
    classify(git, own, label, &path)
}

/// What `path` (named `label`) is for a fetch, as [`within_for_fetch`]
/// says.
fn classify(git: &Git, own: &Path, label: &str, path: &Path) -> Result<FetchTarget, String> {
    // As [`within`] says it: what was asked (and where it led, once links
    // were followed) and the thread's own folder a handoff stays in.
    let outside = |led: &Path| {
        let led = if led == Path::new(label) { String::new() } else { format!(" (it is {})", led.display()) };
        format!(
            "`folder` {label}{led} is outside this thread's folder {}: a handoff is made and taken only in the thread's own. Name a folder inside it, or leave `folder` out for it",
            own.display()
        )
    };
    if path.symlink_metadata().is_ok() {
        let real = path.canonicalize().map_err(|e| format!("{label}: {e}"))?;
        if !real.starts_with(own) {
            return Err(outside(&real));
        }
        if !real.is_dir() {
            return Err(format!("{} is not a folder", real.display()));
        }
        if git.toplevel(&real)?.is_some() {
            return Ok(FetchTarget::ExistingRepo(real));
        }
        if git.in_repository(&real)? {
            return Err(nested(Some(label), &real));
        }
        let mut entries = std::fs::read_dir(&real).map_err(|e| format!("{}: {e}", real.display()))?;
        if entries.next().is_none() {
            return Ok(FetchTarget::EmptyDir(real));
        }
        return Err(format!("{} is in no Git working tree", real.display()));
    }
    // Not there: up to the nearest folder that is, every missing name a
    // plain one (no `..`, no root).
    let mut anc = path.to_path_buf();
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    while anc.symlink_metadata().is_err() {
        match anc.components().next_back() {
            Some(Component::Normal(name)) => tail.push(name.to_owned()),
            _ => return Err(format!("{label}: a new folder's names are plain ones (no `..`)")),
        }
        if !anc.pop() {
            return Err(format!("{label}: no folder of it is there"));
        }
    }
    tail.reverse();
    // A link (a broken one too) is followed, and must stay inside.
    let real_anc = anc.canonicalize().map_err(|e| format!("{label}: {e}"))?;
    if !real_anc.starts_with(own) {
        return Err(outside(&tail.iter().fold(real_anc, |at, name| at.join(name))));
    }
    if !real_anc.is_dir() {
        return Err(format!("{} is not a folder", real_anc.display()));
    }
    if in_repository(git, &real_anc)? {
        return Err(nested(Some(label), &real_anc));
    }
    let Some(first) = tail.first() else { return Err(format!("{label}: no folder of it is there")) };
    let create_root = real_anc.join(first);
    let path = tail.iter().fold(real_anc, |at, name| at.join(name));
    Ok(FetchTarget::NewDir { path, create_root })
}

/// What is undone when a fetch into a repository made for it fails.
enum Undo {
    /// A folder that was empty, put back: the `.git` made in it; and, when
    /// a checkout was asked (one cut short leaves files beside it),
    /// everything in it. The folder itself stays.
    Emptied { dir: PathBuf, id: Option<FolderId>, checkout: bool },
    /// The folders made, from the first, which is in `parent`.
    Folders { parent: Folder, root: PathBuf, id: Option<FolderId> },
}

/// A folder's identity (its device and inode; on Windows its volume and file
/// id): what an undo checks it is still the folder it made or found. With none
/// (a drive that keeps none, or a link on the way), nothing is undone.
#[cfg(unix)]
type FolderId = (u64, u64);
#[cfg(not(unix))]
type FolderId = pill_platform::sealed_root::FileIdentity;

fn folder_id(path: &Path) -> Option<FolderId> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        std::fs::symlink_metadata(path).ok().map(|meta| (meta.dev(), meta.ino()))
    }
    #[cfg(not(unix))]
    {
        at::open(path).map(|(_, id)| id)
    }
}

/// The identity of a folder just made or found: by its own handle on Unix;
/// elsewhere, where [`Folder`] holds none open, by its path, through no link.
fn id_of(folder: &Folder) -> Option<FolderId> {
    #[cfg(unix)]
    {
        folder.id()
    }
    #[cfg(not(unix))]
    {
        folder_id(folder.path())
    }
}

/// Whether `dir` is still the folder an undo is for: a real folder, never
/// a link put in its place, at its own real path, the same one (`id`). Never
/// so when its identity was not to be had.
fn still_the_folder(dir: &Path, id: Option<FolderId>) -> bool {
    let Ok(meta) = std::fs::symlink_metadata(dir) else { return false };
    !pill_platform::sealed_root::is_link(&meta) && meta.is_dir() && dir.canonicalize().ok().as_deref() == Some(dir) && id.is_some() && folder_id(dir) == id
}

impl Undo {
    fn run(self) {
        let (Undo::Emptied { dir: at, id, .. } | Undo::Folders { root: at, id, .. }) = &self;
        if id.is_none() {
            tracing::warn!(folder = %at.display(), "a failed fetch is not undone here: which folder this is was not to be had");
            return;
        }
        match self {
            Undo::Emptied { dir, id, checkout } => {
                if !still_the_folder(&dir, id) {
                    return;
                }
                // By the folder's own handle, checked to be it: a folder
                // (or one above it) swapped for a link meanwhile never
                // turns this elsewhere.
                let Some(held) = id.and_then(|id| at::open_folder(&dir, id)) else { return };
                if checkout {
                    at::empty(&held, 0);
                } else {
                    at::remove_folder(&held, c".git", 0);
                }
            }
            Undo::Folders { parent, root, id } => {
                if !still_the_folder(&root, id) {
                    return;
                }
                #[cfg(unix)]
                {
                    // Emptied by its own handle, then the folder itself
                    // taken out (only ever an empty folder, never a link).
                    let Some(held) = id.and_then(|id| at::open_folder(&root, id)) else { return };
                    at::empty(&held, 0);
                    drop(held);
                    // In the folder it was made in, held open since.
                    if let (true, Some(name)) = (still_the_folder(&root, id), root.file_name()) {
                        let _ = parent.remove_folder(name);
                    }
                }
                #[cfg(not(unix))]
                {
                    // As above. `parent` holds nothing open here, so the
                    // folder it was made in is opened now, through no link,
                    // and all the rest is by that one's handle.
                    let _ = parent;
                    let (Some((above, _)), Some(name), Some(id)) = (root.parent().and_then(at::open), root.file_name(), id) else { return };
                    let Some(held) = at::open_in(&above, name, id) else { return };
                    at::empty(&held, 0);
                    // Let go of first: Windows takes no folder away that is open.
                    drop(held);
                    if at::open_in(&above, name, id).is_some() {
                        let _ = pill_platform::sealed_root::at::remove_empty_in(&above, name);
                    }
                }
            }
        }
    }
}

/// An undo's removals by a folder's handle (`openat`, `unlinkat`): the
/// folder opened once, never through a link, and checked to be the one
/// made or found (its device and inode); everything in it removed
/// relative to that handle, each folder in it opened the same way, a link
/// removed itself and never followed.
#[cfg(unix)]
mod at {
    use std::ffi::{CStr, CString};
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;

    use super::FolderId;

    /// How deep folders in folders are emptied: one handle is open for
    /// each level, so a tree deeper than this is left where it goes on.
    const DEPTH_MOST: usize = 256;

    /// How a folder is opened: read, never through a link (at its last
    /// name), only a folder, never blocking (a FIFO is no folder), never
    /// handed to a child process.
    const FOLDER_FLAGS: libc::c_int = libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC;

    /// What the system says of an open handle.
    fn stat(fd: &OwnedFd) -> Option<libc::stat> {
        // SAFETY: `stat` is plain data, written whole by `fstat` on success.
        let mut stat: libc::stat = unsafe { std::mem::zeroed() };
        // SAFETY: a handle this owns, and a `stat` to write into.
        (unsafe { libc::fstat(fd.as_raw_fd(), &mut stat) } == 0).then_some(stat)
    }

    /// Owns a handle `open`/`openat` gave, when it gave one.
    fn owned(raw: libc::c_int) -> Option<OwnedFd> {
        // SAFETY: a handle just opened, owned by nothing else.
        (raw >= 0).then(|| unsafe { OwnedFd::from_raw_fd(raw) })
    }

    /// `dir` opened as the folder `id` names: none when it is a link, no
    /// folder, or another folder now.
    pub(super) fn open_folder(dir: &Path, id: FolderId) -> Option<OwnedFd> {
        let path = CString::new(dir.as_os_str().as_bytes()).ok()?;
        // SAFETY: a NUL-ended path that outlives the call.
        let held = owned(unsafe { libc::open(path.as_ptr(), FOLDER_FLAGS) })?;
        let stat = stat(&held)?;
        let is_dir = stat.st_mode & libc::S_IFMT == libc::S_IFDIR;
        // As `MetadataExt::{dev, ino}` read them, to compare with `id`.
        #[allow(clippy::unnecessary_cast)]
        let found = (stat.st_dev as u64, stat.st_ino as u64);
        (is_dir && found == id).then_some(held)
    }

    /// The names in a folder, but `.` and `..`, read from its handle.
    fn names(dir: &OwnedFd) -> Vec<CString> {
        // Read from a handle of its own, which `closedir` closes.
        // SAFETY: a handle this owns; the copy is owned by `fdopendir` once
        // it succeeds, and closed here when it does not.
        let copy = unsafe { libc::fcntl(dir.as_raw_fd(), libc::F_DUPFD_CLOEXEC, 0) };
        if copy < 0 {
            return Vec::new();
        }
        // SAFETY: a handle this owns, a folder's.
        let stream = unsafe { libc::fdopendir(copy) };
        if stream.is_null() {
            // SAFETY: still this one's, as `fdopendir` failed.
            unsafe { libc::close(copy) };
            return Vec::new();
        }
        // The copy shares the handle's place in the folder: from the start.
        // SAFETY: an open stream.
        unsafe { libc::rewinddir(stream) };
        let mut found = Vec::new();
        loop {
            // SAFETY: an open stream, read by this alone.
            let entry = unsafe { libc::readdir(stream) };
            if entry.is_null() {
                break;
            }
            // SAFETY: `readdir` gave an entry, NUL-ended in `d_name`, good
            // until the stream is read again; copied out before it is.
            let name = unsafe { CStr::from_ptr((*entry).d_name.as_ptr()) };
            if name != c"." && name != c".." {
                found.push(name.to_owned());
            }
        }
        // SAFETY: an open stream, closed once.
        unsafe { libc::closedir(stream) };
        found
    }

    /// Removes everything in the folder `dir` holds.
    pub(super) fn empty(dir: &OwnedFd, depth: usize) {
        for name in names(dir) {
            if !remove_folder(dir, &name, depth) {
                // No folder (or a link): removed itself.
                // SAFETY: a handle this owns, a NUL-ended name.
                unsafe { libc::unlinkat(dir.as_raw_fd(), name.as_ptr(), 0) };
            }
        }
    }

    /// Removes `name` in `parent` with everything in it when it is a
    /// folder there (never a link): whether it was one.
    pub(super) fn remove_folder(parent: &OwnedFd, name: &CStr, depth: usize) -> bool {
        // SAFETY: a handle this owns, a NUL-ended name.
        let Some(child) = owned(unsafe { libc::openat(parent.as_raw_fd(), name.as_ptr(), FOLDER_FLAGS) }) else { return false };
        if depth < DEPTH_MOST {
            empty(&child, depth + 1);
        }
        drop(child);
        // SAFETY: a handle this owns, a NUL-ended name.
        unsafe { libc::unlinkat(parent.as_raw_fd(), name.as_ptr(), libc::AT_REMOVEDIR) };
        true
    }
}

/// As on Unix, by the sealed walker's handles: each part of the way opened
/// from the drive's root and through no link, a junction or any other reparse
/// point among them; and what is in the folder however deep, as what runs in a
/// thread's folder may have made it.
#[cfg(not(unix))]
mod at {
    use std::ffi::{CStr, OsStr};
    use std::path::Path;

    use pill_platform::sealed_root::at::{empty_in, fstat, open_dir, open_root, remove_empty_in, Dir};

    use super::FolderId;

    /// The folder at `path`, held open, and which it is.
    pub(super) fn open(path: &Path) -> Option<(Dir, FolderId)> {
        let held = open_root(path).ok()?;
        let id = fstat(&held).ok()?.identity;
        Some((held, id))
    }

    /// `dir` opened as the folder `id` names: none when it is a link, no
    /// folder, or another folder now.
    pub(super) fn open_folder(dir: &Path, id: FolderId) -> Option<Dir> {
        open(dir).filter(|(_, found)| *found == id).map(|(held, _)| held)
    }

    /// As [`open_folder`], of `name` in the folder held open as `above`.
    pub(super) fn open_in(above: &Dir, name: &OsStr, id: FolderId) -> Option<Dir> {
        open_dir(above, name).ok().filter(|held| fstat(held).is_ok_and(|now| now.identity == id))
    }

    /// Removes everything in the folder `dir` holds. Something in it that will
    /// not go stays, with what is left of the folder it is in; what is beside
    /// that one goes all the same.
    pub(super) fn empty(dir: &Dir, _depth: usize) {
        let _ = empty_in(dir);
    }

    /// Removes `name` in `parent` with everything in it when it is a
    /// folder there (never a link): whether it was one.
    pub(super) fn remove_folder(parent: &Dir, name: &CStr, _depth: usize) -> bool {
        let Ok(name) = name.to_str().map(OsStr::new) else { return false };
        let Ok(held) = open_dir(parent, name) else { return false };
        let _ = empty_in(&held);
        // Let go of first; then only an empty folder is taken away, whatever
        // was put there meanwhile.
        drop(held);
        let _ = remove_empty_in(parent, name);
        true
    }
}

/// The folders fetches are landing in on this node now. A fetch waits for
/// any other in the same folder, or one above or below it, so one that
/// fails never undoes a repository or folder another made or landed in.
static BUSY: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
/// Woken whenever a folder is free again.
static FREED: Condvar = Condvar::new();

/// A folder held for one fetch ([`BUSY`]), freed when dropped.
struct Busy(PathBuf);

impl Busy {
    /// Waits until no fetch holds `path`, a folder above it or one below
    /// it, then holds it: refused when that is not by `until`, where one is
    /// given.
    fn hold(path: PathBuf, until: Option<Instant>) -> Result<Busy, String> {
        let mut held = BUSY.lock().unwrap_or_else(PoisonError::into_inner);
        while held.iter().any(|other| other.starts_with(&path) || path.starts_with(other)) {
            held = match until.map(|until| until.saturating_duration_since(Instant::now())) {
                None => FREED.wait(held).unwrap_or_else(PoisonError::into_inner),
                Some(left) if left.is_zero() => return Err(format!("another fetch was under way in {} for all the time this one had: fetch again", path.display())),
                Some(left) => FREED.wait_timeout(held, left).unwrap_or_else(PoisonError::into_inner).0,
            };
        }
        held.push(path.clone());
        Ok(Busy(path))
    }

    /// Whether `path` is this hold's folder or inside it.
    fn covers(&self, path: &Path) -> bool {
        path.starts_with(&self.0)
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        let mut held = BUSY.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(at) = held.iter().position(|other| *other == self.0) {
            held.swap_remove(at);
        }
        FREED.notify_all();
    }
}

/// The folder a fetch to `target` holds: the first it would make; for a
/// repository there already, the Git folder its working trees share
/// (`--git-common-dir`), so fetches into two of its subfolders, or into
/// two linked worktrees of it, which all share its `shallow` (and
/// `shallow.lock`), wait for each other (its top when git cannot say
/// that); else its own. Told by a git that reads in `own` alone, and only as
/// it is told: another repository's, where a link put there since leads, is
/// never held.
fn busy_path(git: Git, own: &Path, target: &FetchTarget) -> PathBuf {
    match target {
        FetchTarget::NewDir { create_root, .. } => create_root.clone(),
        FetchTarget::ExistingRepo(path) => {
            let git = git.reading_within(own);
            let told = |dir: Result<Option<PathBuf>, String>| dir.ok().flatten().and_then(unmoved);
            // (A linked worktree's Git folder may well be outside `own`. Its
            // top is never but a folder `path` is in, and one above `own`
            // would keep other threads' fetches waiting: at `/`, every one.)
            let top = || told(git.toplevel(path)).filter(|top| path.starts_with(top) && top.starts_with(own));
            told(git.common_dir(path)).or_else(top).unwrap_or_else(|| path.clone())
        }
        FetchTarget::EmptyDir(path) => path.clone(),
    }
}

/// `dir`, a path git told with every link followed, as the system says it;
/// none where it leads elsewhere by now, or nowhere.
fn unmoved(dir: PathBuf) -> Option<PathBuf> {
    let real = dir.canonicalize().ok()?;
    #[cfg(windows)]
    let same = {
        // (Said here with a `\\?\` before it, which git leaves out.)
        let text = real.to_string_lossy();
        let plain = text.strip_prefix(r"\\?\UNC\").map(|share| format!(r"\\{share}")).unwrap_or_else(|| text.strip_prefix(r"\\?\").unwrap_or(&text).to_owned());
        Path::new(&plain) == dir
    };
    #[cfg(not(windows))]
    let same = real == dir;
    same.then_some(real)
}

/// What `target` is now, after a wait: another fetch may have made a
/// repository there (or the first folder it would make) meanwhile. A
/// folder no longer empty, or made, is left for [`make_repo`] to refuse.
/// Told by `git`, kept to what it reads in `own`.
fn refresh(git: Git, own: &Path, target: &FetchTarget) -> Result<FetchTarget, String> {
    let label = target.path().display().to_string();
    let git = git.reading_within(own);
    match target {
        FetchTarget::ExistingRepo(_) => Ok(target.clone()),
        FetchTarget::EmptyDir(path) if path.is_dir() && git.toplevel(path)?.is_some() => classify(&git, own, &label, path),
        FetchTarget::NewDir { path, create_root } if create_root.symlink_metadata().is_ok() => classify(&git, own, &label, path),
        _ => Ok(target.clone()),
    }
}

/// Where a fetch lands, what undoes it if the fetch fails, and the folder
/// it holds until then.
struct Landing {
    folder: PathBuf,
    undo: Option<Undo>,
    _busy: Option<Busy>,
}

/// Holds `target`'s folder ([`Busy`]), takes it as it is once held
/// ([`refresh`]), and makes it a repository when it is none yet (to be
/// checked out in when `checkout`) by `git`, which is kept to `own`: all of it,
/// the wait too, by the time that git has.
fn land(git: &Git, own: &Path, target: &FetchTarget, checkout: bool) -> Result<Landing, String> {
    let mut target = target.clone();
    // A folder that changes while this waits is held again as it is now
    // (another fetch's undo took away the folder it would have made in).
    for _ in 0..3 {
        let busy = Busy::hold(busy_path(git.clone(), own, &target), git.deadline())?;
        let now = refresh(git.clone(), own, &target)?;
        let covered = busy.covers(&busy_path(git.clone(), own, &now));
        // (What git had no time to tell is not taken for a folder that changed.)
        in_time(git)?;
        if covered {
            let (folder, undo) = make_repo(git, own, &now, checkout)?;
            return Ok(Landing { folder, undo, _busy: Some(busy) });
        }
        target = now;
    }
    Err(format!("{} kept changing while this fetch waited for it: fetch again", target.path().display()))
}

/// Makes a fetch's target a repository, checked again as it is made: the
/// folder to fetch into, and what undoes it (a checkout, when `checkout`,
/// included). Each folder is held open as it is looked at, by its own path
/// and through no link, and what is made is made in that one: another put in
/// its place meanwhile is refused, or left alone.
fn make_repo(git: &Git, own: &Path, target: &FetchTarget, checkout: bool) -> Result<(PathBuf, Option<Undo>), String> {
    // (`at` is a path as it really was: [`classify`].)
    let open = |at: &Path| -> Result<Folder, String> {
        if !at.starts_with(own) {
            return Err(format!("{} is outside this thread's folder", at.display()));
        }
        Folder::open(at).map_err(|e| format!("{} is not the folder it was: name it again ({e})", at.display()))
    };
    let looks = git.clone().reading_within(own);
    match target {
        FetchTarget::ExistingRepo(path) => Ok((path.clone(), None)),
        FetchTarget::EmptyDir(path) => {
            let folder = open(path)?;
            let id = id_of(&folder);
            if in_repository(&looks, path)? {
                return Err(nested(None, path));
            }
            if !folder.is_empty().map_err(|e| format!("{}: {e}", path.display()))? {
                return Err(format!("{} is no longer empty: name it again", path.display()));
            }
            // The one found empty is the one an undo would empty: where no
            // handle holds it, another may have been put there meanwhile.
            if id_of(&folder) != id {
                return Err(format!("{} is not the folder it was: name it again", path.display()));
            }
            if let Err(why) = git.init(path) {
                // Only a `.git` was being made.
                Undo::Emptied { dir: path.clone(), id, checkout: false }.run();
                return Err(why);
            }
            Ok((path.clone(), Some(Undo::Emptied { dir: path.clone(), id, checkout })))
        }
        FetchTarget::NewDir { path, create_root } => {
            if create_root.symlink_metadata().is_ok() {
                return Err(format!("{} is there now: name it again", create_root.display()));
            }
            let (Some(above), Some(first)) = (create_root.parent(), create_root.file_name()) else { return Err(format!("{} has no parent folder", create_root.display())) };
            let parent = open(above)?;
            if in_repository(&looks, above)? {
                return Err(nested(Some(&path.to_string_lossy()), above));
            }
            let rest = path.strip_prefix(create_root).map_err(|_| format!("{} is not in {}", path.display(), create_root.display()))?;
            // Made here, not found: only what this made is ever removed.
            let mut made = parent.make(first).map_err(|e| format!("{}: {e}", create_root.display()))?;
            let undo = Undo::Folders { parent, id: id_of(&made), root: create_root.clone() };
            let ready = (|| -> Result<(), String> {
                for name in rest {
                    made = made.make(name).map_err(|e| format!("{}: {e}", made.path().join(name).display()))?;
                }
                git.init(path)
            })();
            match ready {
                Ok(()) => Ok((path.clone(), Some(undo))),
                Err(why) => {
                    undo.run();
                    Err(why)
                }
            }
        }
    }
}

/// Puts the network remote a local `origin` was cloned from in its place,
/// when [`resolve_local_origin_within`] finds one; leaves it as it is
/// otherwise.
fn resolve_origin(git: &Git, own: &Path, folder: &Path, origin_url: &mut Option<String>) {
    let Some(local) = origin_url.as_deref().filter(|url| is_local_origin_url(url)) else { return };
    if let Some(resolved) = resolve_local_origin_within(git, own, folder, local) {
        *origin_url = Some(resolved);
    }
}

/// The network remote behind a local `origin` (a thread's `git clone
/// /own/repo /own/wt`): each local `origin` followed, clone to clone, at
/// most [`MAX_LOCAL_ORIGIN_HOPS`], to the first that is a network remote.
/// Only repositories inside `own` (every link followed, their Git and
/// common Git folders too; their own config file alone, no `[include]`)
/// are ever read: one outside it, a cycle, one not there, or one with
/// no `origin` of its own ends the walk with none, and the local `origin`
/// is kept.
pub fn resolve_local_origin_within(git: &Git, own: &Path, folder: &Path, origin_url: &str) -> Option<String> {
    if !is_local_origin_url(origin_url) {
        return None;
    }
    let own = own.canonicalize().ok()?;
    let start = git.toplevel(folder).ok().flatten().unwrap_or_else(|| folder.to_path_buf());
    let mut root = start.canonicalize().ok()?;
    if !root.starts_with(&own) {
        return None;
    }
    let mut seen = HashSet::from([root.clone()]);
    let mut url = origin_url.trim().to_owned();
    for _ in 0..MAX_LOCAL_ORIGIN_HOPS {
        let real = local_origin_path(&url, &root)?.canonicalize().ok()?;
        if !real.starts_with(&own) || !real.is_dir() || !seen.insert(real.clone()) {
            return None;
        }
        // A `.git` file, a `commondir` file (or a folder in another's
        // working tree) may lead outside `own`: its config is never read
        // then; nor any file an `[include]` in it names.
        let git_dir = git.absolute_git_dir(&real)?.canonicalize().ok()?;
        let common_dir = git.git_common_dir(&real)?.canonicalize().ok()?;
        if !git_dir.starts_with(&own) || !common_dir.starts_with(&own) {
            return None;
        }
        let next = git.origin_url_no_includes(&real)?;
        if !is_local_origin_url(&next) {
            return Some(next);
        }
        root = real;
        url = next;
    }
    None
}

fn export(node: &Node, dir: &Path, order: &GitBundleExport, git: Git) -> GitBundleExported {
    own_of(node, &order.thread).and_then(|own| export_by(git, dir, &own, order)).unwrap_or_else(|why| GitBundleExported { id: order.id.clone(), error: Some(why), ..Default::default() })
}

/// The export `order` asks for of a thread whose folder is `own`, made by
/// `git`, kept to what it reads there: nothing of another repository's is ever
/// in it, whatever is put in a folder's place meanwhile.
fn export_by(git: Git, dir: &Path, own: &Path, order: &GitBundleExport) -> Result<GitBundleExported, String> {
    let git = git.reading_within(own);
    let base = GitBundleExported { id: order.id.clone(), ..Default::default() };
    let folder = within(own, order.folder.as_deref())?;
    pill_git_handoff::private_dir(dir)?;
    let token = unique_name("gh-");
    let out = staged(dir, &token, "out")?;
    let max = order.max_bytes.clamp(1, GIT_HANDOFF_BUNDLE_MOST);
    let mut info = git.export(&ExportRequest { folder: &folder, branch: order.branch.as_deref(), commit: order.commit.as_deref(), base: order.base.as_deref(), max_bytes: max, skip_dirty: order.skip_dirty, out: &out })?;
    resolve_origin(&git, own, &folder, &mut info.origin_url);
    if let Err(why) = in_time(&git) {
        let _ = std::fs::remove_file(&out);
        return Err(why);
    }
    if info.bundle_bytes <= GIT_HANDOFF_INLINE_MOST {
        let bytes = std::fs::read(&out).map_err(|e| format!("the bundle: {e}"));
        let _ = std::fs::remove_file(&out);
        return Ok(GitBundleExported { info: Some(info), base64: Some(base64::engine::general_purpose::STANDARD.encode(bytes?)), ..base });
    }
    Ok(GitBundleExported { info: Some(info), token: Some(token), ..base })
}

/// What a checkpoint of the thread's repository keeps
/// ([`Git::list_checkpoint_candidates`]): nothing outside the thread's own
/// folder is looked in.
fn checkpoint_branches(node: &Node, order: &GitCheckpointBranches, git: Git) -> GitCheckpointBranchesResult {
    let base = GitCheckpointBranchesResult { id: order.id.clone(), ..Default::default() };
    match own_of(node, &order.thread).and_then(|own| checkpoint_by(git, &own, order.folder.as_deref())) {
        Ok(l) => GitCheckpointBranchesResult { branches: l.branches, omitted: l.omitted, partial: l.partial, origin_url: l.origin_url, ..base },
        Err(why) => GitCheckpointBranchesResult { error: Some(why), ..base },
    }
}

/// What a checkpoint keeps of the repository at `asked` in `own`, told by
/// `git`, kept to what it reads there.
fn checkpoint_by(git: Git, own: &Path, asked: Option<&str>) -> Result<pill_git_handoff::CheckpointCandidates, String> {
    let git = git.reading_within(own);
    let folder = within(own, asked)?;
    let mut listed = git.list_checkpoint_candidates(&folder, own)?;
    resolve_origin(&git, own, &folder, &mut listed.origin_url);
    // (An `origin` not followed to its end in time is not where it is from.)
    in_time(&git)?;
    Ok(listed)
}

fn read_piece(dir: &Path, order: &GitBundleReadPiece) -> GitBundlePiece {
    let base = GitBundlePiece { id: order.id.clone(), offset: order.offset, ..Default::default() };
    let path = match staged(dir, &order.token, "out") {
        Ok(path) => path,
        Err(why) => return GitBundlePiece { error: Some(why), ..base },
    };
    let read = (|| -> Result<GitBundlePiece, String> {
        let mut file = std::fs::File::open(&path).map_err(|_| "the staged bundle is gone (it waited too long): publish again".to_owned())?;
        let size = file.metadata().map_err(|e| e.to_string())?.len();
        let length = order.length.min(ATTACHMENT_PIECE_MOST).min(size.saturating_sub(order.offset));
        let mut buf = vec![0u8; length as usize];
        file.seek(SeekFrom::Start(order.offset)).map_err(|e| e.to_string())?;
        file.read_exact(&mut buf).map_err(|e| e.to_string())?;
        Ok(GitBundlePiece { size, base64: Some(base64::engine::general_purpose::STANDARD.encode(&buf)), ..base.clone() })
    })();
    if order.release {
        let _ = std::fs::remove_file(&path);
    } else if read.is_ok() {
        // Still being read: never swept part-way, however slow the line.
        // Opened to write, as Windows needs to set a file's time.
        let _ = std::fs::OpenOptions::new().write(true).open(&path).and_then(|file| file.set_modified(SystemTime::now()));
    }
    read.unwrap_or_else(|why| GitBundlePiece { error: Some(why), ..base })
}

fn check_base(node: &Node, order: &GitBundleCheckBase, git: Git) -> GitBundleBaseChecked {
    let base = GitBundleBaseChecked { id: order.id.clone(), ..Default::default() };
    // Every prerequisite the bundle names is checked, not its base alone:
    // the hub bridges whichever of them this repository lacks.
    match own_of(node, &order.thread).and_then(|own| check_base_by(git, &own, order)) {
        Ok(c) => GitBundleBaseChecked {
            has_base: c.has_base,
            head_commit: c.head_commit,
            is_shallow: c.is_shallow,
            shallow_roots: c.shallow_roots,
            known_commits: c.known_commits,
            missing_prerequisites: c.missing_prerequisites,
            prerequisites_checked: true,
            origin_url: c.origin_url,
            root_dir: c.root_dir,
            ..base
        },
        Err(why) => GitBundleBaseChecked { error: Some(why), ..base },
    }
}

/// What the folder `order` names in `own` holds, told by `git`, kept to what
/// it reads there: never what another repository does.
fn check_base_by(git: Git, own: &Path, order: &GitBundleCheckBase) -> Result<pill_git_handoff::BaseCheck, String> {
    let git = git.reading_within(own);
    let target = target_in(&git, own, order.folder.as_deref())?;
    let mut checked = check_target(&git, &target, &order.base_commit, &order.prerequisites)?;
    if let FetchTarget::ExistingRepo(path) = &target {
        resolve_origin(&git, own, path, &mut checked.origin_url);
    }
    // (Or what was not looked for in time would be bridged as missing.)
    in_time(&git)?;
    Ok(checked)
}

/// What a fetch's target holds of a bundle's base and prerequisites, told by
/// `git`. A folder with no repository yet holds none of them and is bridged from
/// nothing, as a shallow one; nothing is made on disk for the asking.
pub fn check_target(git: &Git, target: &FetchTarget, base_commit: &str, prerequisites: &[String]) -> Result<pill_git_handoff::BaseCheck, String> {
    let path = match target {
        FetchTarget::ExistingRepo(path) => return git.check_prerequisites(path, base_commit, prerequisites),
        FetchTarget::EmptyDir(path) | FetchTarget::NewDir { path, .. } => path,
    };
    check_commit_sha(base_commit)?;
    let wanted = checked_prerequisites(prerequisites)?;
    Ok(pill_git_handoff::BaseCheck { has_base: false, head_commit: None, is_shallow: true, shallow_roots: Vec::new(), known_commits: Vec::new(), missing_prerequisites: wanted, origin_url: None, root_dir: path.to_string_lossy().into_owned() })
}

/// The staged files applies under way read, and how many do: an apply
/// outlives the hub that asked for it, and removes them itself as it ends.
static PINNED: Mutex<BTreeMap<PathBuf, usize>> = Mutex::new(BTreeMap::new());

/// Keeps what was staged for an apply from [`discard`] until this goes.
struct Pinned(Vec<PathBuf>);

impl Pinned {
    fn by(dir: &Path, order: &GitBundleApply) -> Pinned {
        let paths = staged_for(dir, order);
        let mut pinned = PINNED.lock().unwrap_or_else(PoisonError::into_inner);
        for path in &paths {
            *pinned.entry(path.clone()).or_default() += 1;
        }
        Pinned(paths)
    }
}

impl Drop for Pinned {
    fn drop(&mut self) {
        let mut pinned = PINNED.lock().unwrap_or_else(PoisonError::into_inner);
        for path in &self.0 {
            if let Some(by) = pinned.get_mut(path) {
                *by -= 1;
                if *by == 0 {
                    pinned.remove(path);
                }
            }
        }
    }
}

/// Removes what `order`, which came at `came`, says will never be used,
/// whether staged for a fetch or for the hub to read, but what an apply
/// under way still reads.
pub fn discard(dir: &Path, order: &GitBundleDiscard, came: SystemTime) {
    let remove = |path: &Path| {
        // Held over the removal: an apply that comes now finds the file gone,
        // or has it kept.
        let pinned = PINNED.lock().unwrap_or_else(PoisonError::into_inner);
        if !pinned.contains_key(path) {
            let _ = std::fs::remove_file(path);
        }
    };
    for path in order.tokens.iter().flat_map(|token| ["in", "out"].map(|kind| staged(dir, token, kind))).flatten() {
        remove(&path);
    }
    if !order.all {
        return;
    }
    let before = came.checked_sub(DISCARD_SLACK).unwrap_or(came);
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let ours = ["in-", "out-"].iter().any(|prefix| entry.file_name().to_string_lossy().starts_with(prefix));
        if ours && entry.metadata().and_then(|meta| meta.modified()).is_ok_and(|at| at <= before) {
            remove(&entry.path());
        }
    }
}

/// The bytes and files staged in `dir` for fetches now.
fn staged_now(dir: &Path) -> (u64, usize) {
    let Ok(entries) = std::fs::read_dir(dir) else { return (0, 0) };
    entries.flatten().filter(|entry| entry.file_name().to_string_lossy().starts_with("in-")).fold((0, 0), |(bytes, files), entry| (bytes.saturating_add(entry.metadata().map_or(0, |meta| meta.len())), files + 1))
}

/// The most a staged file of `kind` may hold.
fn stage_most(kind: GitStageKind) -> u64 {
    match kind {
        GitStageKind::Bundle => GIT_HANDOFF_BUNDLE_MOST,
        GitStageKind::BridgePack => GIT_HANDOFF_BRIDGE_SINGLE_MOST,
    }
}

/// Appends one piece to a staged file, at the offset it left off.
pub fn stage_in(dir: &Path, order: &GitBundleStagePiece) -> Result<GitBundleStaged, String> {
    stage_within(dir, order, STAGED_BYTES_MOST, STAGED_FILES_MOST)
}

/// [`stage_in`], with all that is staged in `dir` held to `bytes_most` and
/// `files_most`.
fn stage_within(dir: &Path, order: &GitBundleStagePiece, bytes_most: u64, files_most: usize) -> Result<GitBundleStaged, String> {
    /// Held from the count to the write: pieces that come at once never
    /// pass the most between them.
    static STAGING: Mutex<()> = Mutex::new(());
    let bytes = base64::engine::general_purpose::STANDARD.decode(order.base64.trim()).map_err(|_| "a piece's bytes are base64".to_owned())?;
    if bytes.len() as u64 > ATTACHMENT_PIECE_MOST {
        return Err(format!("a piece holds at most {} bytes", ATTACHMENT_PIECE_MOST));
    }
    pill_git_handoff::private_dir(dir)?;
    let _staging = STAGING.lock().unwrap_or_else(PoisonError::into_inner);
    let (token, path) = match &order.token {
        Some(token) => (token.clone(), staged(dir, token, "in")?),
        None => {
            let token = unique_name("gh-");
            let path = staged(dir, &token, "in")?;
            (token, path)
        }
    };
    let have = match std::fs::metadata(&path) {
        Ok(meta) => meta.len(),
        Err(_) if order.token.is_none() => 0,
        Err(_) => return Err("the staged file is gone (it waited too long): fetch again".into()),
    };
    if order.offset != have {
        return Err(format!("a piece at {} does not follow the {have} bytes staged", order.offset));
    }
    if have + bytes.len() as u64 > stage_most(order.kind) {
        let _ = std::fs::remove_file(&path);
        return Err(format!("{GIT_STAGED_MOST_REFUSAL}{} MiB", stage_most(order.kind) >> 20));
    }
    let (all, files) = staged_now(dir);
    if all.saturating_add(bytes.len() as u64) > bytes_most || (order.token.is_none() && files >= files_most) {
        // The fetch ends here: what it staged in this file is no use.
        if order.token.is_some() {
            let _ = std::fs::remove_file(&path);
        }
        return Err(format!("this machine holds {} MiB in {files} files for fetches under way, and keeps at most {} MiB in {files_most}: fetch again once they are done", all.div_ceil(1 << 20), bytes_most >> 20));
    }
    let mut open = std::fs::OpenOptions::new();
    open.append(true).create(order.token.is_none());
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        open.mode(0o600);
    }
    let mut file = open.open(&path).map_err(|e| format!("the staged file: {e}"))?;
    file.write_all(&bytes).map_err(|e| format!("the staged file: {e}"))?;
    Ok(GitBundleStaged { id: order.id.clone(), token: Some(token), received: have + bytes.len() as u64, error: None })
}

fn stage(node: &Node, dir: &Path, order: &GitBundleStagePiece) -> GitBundleStaged {
    // Only for a thread this node holds.
    let held = node.store().thread(&order.thread).ok().flatten().is_some();
    let staged = if held { stage_in(dir, order) } else { Err(format!("thread {} is not on this node", order.thread)) };
    staged.unwrap_or_else(|why| GitBundleStaged { id: order.id.clone(), error: Some(why), ..Default::default() })
}

/// A payload made a file: written from its bytes, or the one staged.
fn payload_file(dir: &Path, payload: &GitPayload, made: &mut Vec<PathBuf>) -> Result<PathBuf, String> {
    match (&payload.base64, &payload.token) {
        (Some(text), None) => {
            let bytes = base64::engine::general_purpose::STANDARD.decode(text.trim()).map_err(|_| "a handoff's bytes are base64".to_owned())?;
            if bytes.len() as u64 > GIT_HANDOFF_INLINE_MOST {
                return Err("an inline handoff is small: stage a larger one in pieces".into());
            }
            pill_git_handoff::private_dir(dir)?;
            let path = dir.join(unique_name("inline-"));
            made.push(path.clone());
            pill_git_handoff::write_private(&path, &bytes, 0o600)?;
            Ok(path)
        }
        (None, Some(token)) => {
            let path = staged(dir, token, "in")?;
            made.push(path.clone());
            if path.is_file() {
                Ok(path)
            } else {
                Err("the staged file is gone (it waited too long): fetch again".into())
            }
        }
        _ => Err("a handoff's file comes inline or staged, one of the two".into()),
    }
}

/// Fetches a handoff into the thread's repository; whatever was staged or
/// written for it is removed however it ends.
pub fn apply_in(dir: &Path, folder: &Path, reads_only: bool, order: &GitBundleApply) -> Result<GitBundleApplied, String> {
    apply_with(&git(), dir, reads_only, order, || Ok(Landing { folder: folder.to_path_buf(), undo: None, _busy: None }))
}

/// [`apply_in`] for a fetch's target: a folder with no repository yet is
/// made one once the handoff's files are in hand and pass every check that
/// needs no repository, and put back as it was (no `.git`, nothing checked
/// out, no folder made) if the fetch fails. One fetch at a time lands in a
/// folder ([`Busy`]), and finds it as the one before left it.
///
/// Nothing outside `own` (or the repository `own` is of) is written, nor read
/// into it, whatever link is put in the place of the folder, or of anything in
/// its Git folder, meanwhile: the system keeps git to those where it can. (Not
/// on Windows, nor on a Linux without Landlock: there what was looked at before
/// each run is all.) A file there that is one outside too, by a hard link, is
/// refused as it is looked at before each run, on Unix alone; one put there
/// after that look is written through, by whoever can make one.
pub fn apply_to(dir: &Path, own: &Path, target: &FetchTarget, reads_only: bool, order: &GitBundleApply) -> Result<GitBundleApplied, String> {
    apply_to_by(&git(), dir, own, target, reads_only, order)
}

/// [`apply_to`], by `git`, and within the time it has.
fn apply_to_by(git: &Git, dir: &Path, own: &Path, target: &FetchTarget, reads_only: bool, order: &GitBundleApply) -> Result<GitBundleApplied, String> {
    let git = git.clone().within(own);
    apply_with(&git, dir, reads_only, order, || land(&git, own, target, order.checkout))
}

/// The apply request for `order`, into `folder`.
fn request<'a>(order: &'a GitBundleApply, folder: &'a Path, bundle: &'a Path, bridge: Option<BridgeFiles<'a>>, reads_only: bool) -> ApplyRequest<'a> {
    ApplyRequest { folder, branch: &order.branch, bundle, bundle_sha256: &order.bundle.sha256, bridge, target_ref: &order.target_ref, expected_commit: &order.expected_commit, checkout: order.checkout, reads_only }
}

fn apply_with(git: &Git, dir: &Path, reads_only: bool, order: &GitBundleApply, landing: impl FnOnce() -> Result<Landing, String>) -> Result<GitBundleApplied, String> {
    let mut made: Vec<PathBuf> = Vec::new();
    let mut landed: Option<Landing> = None;
    let done = (|| -> Result<GitBundleApplied, String> {
        // Counted before any is written or opened.
        if let Some(packs) = order.bridge.as_ref().map(|bridge| 1 + bridge.extra_packs.len()).filter(|packs| *packs > GIT_HANDOFF_BRIDGE_PACKS_MOST) {
            return Err(format!("a bridge comes in at most {GIT_HANDOFF_BRIDGE_PACKS_MOST} packs, not {packs}"));
        }
        let bundle = payload_file(dir, &order.bundle, &mut made)?;
        let (mut pack, mut extra) = (None, Vec::new());
        if let Some(bridge) = &order.bridge {
            pack = Some(payload_file(dir, &bridge.pack, &mut made)?);
            for payload in &bridge.extra_packs {
                extra.push(payload_file(dir, payload, &mut made)?);
            }
        }
        let extra_packs: Vec<BridgePackFile<'_>> = order.bridge.iter().flat_map(|bridge| &bridge.extra_packs).zip(&extra).map(|(payload, pack)| BridgePackFile { pack, sha256: &payload.sha256 }).collect();
        let bridge = match (&order.bridge, &pack) {
            (Some(bridge), Some(pack)) => Some(BridgeFiles { pack, sha256: &bridge.pack.sha256, extra_packs: &extra_packs, new_shallow_roots: &bridge.new_shallow_roots, drop_shallow_roots: &bridge.drop_shallow_roots }),
            _ => None,
        };
        // A refusal sure to come (a reader asking to check out, a name or
        // digest that is wrong, a bridge past what one may be) comes before
        // any folder or repository is made for it. (Up to a gigabyte is read
        // for it: not once the time is up.)
        in_time(git)?;
        let checked = request(order, dir, &bundle, bridge.clone(), reads_only).precheck()?;
        let landing = landed.insert(landing()?);
        let folder = landing.folder.clone();
        let git = if landing.undo.is_some() { git.clone().with_undo() } else { git.clone() };
        let applied = git.apply_prechecked(&request(order, &folder, &bundle, bridge, reads_only), &checked)?;
        Ok(GitBundleApplied { id: order.id.clone(), target_ref: applied.target_ref, commit: applied.commit, checked_out: applied.checked_out, bridged: applied.bridged, root_dir: applied.root_dir, shallow: applied.shallow, error: None })
    })();
    for path in made {
        let _ = std::fs::remove_file(path);
    }
    if let Some(Landing { undo, _busy, .. }) = landed {
        if let (Err(_), Some(undo)) = (&done, undo) {
            undo.run();
        }
        // The folder is freed only once it is undone.
        drop(_busy);
    }
    done
}

/// Every file staged for `order`, there or not.
fn staged_for(dir: &Path, order: &GitBundleApply) -> Vec<PathBuf> {
    let packs = order.bridge.iter().flat_map(|bridge| std::iter::once(&bridge.pack).chain(&bridge.extra_packs));
    std::iter::once(&order.bundle).chain(packs).filter_map(|payload| staged(dir, payload.token.as_deref()?, "in").ok()).collect()
}

/// Removes every file staged for `order`, whether or not it got as far as
/// opening it.
fn drop_staged(dir: &Path, order: &GitBundleApply) {
    for path in staged_for(dir, order) {
        let _ = std::fs::remove_file(path);
    }
}

fn apply(node: &Node, dir: &Path, order: &GitBundleApply, git: &Git) -> GitBundleApplied {
    let done = own_of(node, &order.thread).and_then(|own| {
        let target = target_in(&git.clone().reading_within(&own), &own, order.folder.as_deref())?;
        let reads_only = node.store().reads_only(&order.thread).map_err(|e| e.to_string())?;
        apply_to_by(git, dir, &own, &target, reads_only, order)
    });
    if done.is_err() {
        drop_staged(dir, order);
    }
    done.unwrap_or_else(|why| GitBundleApplied { id: order.id.clone(), error: Some(why), ..Default::default() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use pill_proto::wire::{GitBridge, GIT_HANDOFF_BRIDGE_MOST, GIT_HANDOFF_PREREQUISITES_MOST, GIT_HANDOFF_REF_PREFIX};

    fn tmp(what: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(unique_name(&format!("pill-node-gho-{what}-")));
        std::fs::create_dir_all(&dir).unwrap();
        dir.canonicalize().unwrap()
    }

    fn thread() -> ThreadId {
        ThreadId::parse("thr_01JD0000000000000000000009").unwrap()
    }

    /// An order is done once by its id: heard again while it is done, it is
    /// passed over; after, its answer is said again, as long as it is kept.
    #[test]
    fn an_order_heard_again_is_answered_as_before_and_never_done_twice() {
        let answer = |n: u64, pad: usize| NodeFrame::GitBundleStaged(GitBundleStaged { id: "o".into(), token: Some("t".repeat(pad)), received: n, error: None });
        let (orders, start) = (Orders::default(), Instant::now());
        assert_eq!(orders.take("a", start), Heard::New);
        assert_eq!(orders.take("a", start), Heard::Running);
        orders.answered("a", &answer(1, 1), start);
        assert_eq!(orders.take("a", start), Heard::Before(Box::new(answer(1, 1))));
        assert_eq!(orders.take("b", start), Heard::New);
        // Let go in time; never one still being done.
        let later = start + ANSWER_KEPT;
        assert_eq!(orders.take("a", later), Heard::New);
        assert_eq!(orders.take("b", later), Heard::Running);
        // And past what is kept, the oldest first.
        for n in 0..=ANSWERS_MOST {
            let id = format!("n{n}");
            assert_eq!(orders.take(&id, later), Heard::New);
            orders.answered(&id, &answer(0, 1), later);
        }
        assert_eq!(orders.take("n1", later), Heard::Before(Box::new(answer(0, 1))));
        assert_eq!(orders.take("n0", later), Heard::New);
        for id in ["big", "bigger"] {
            assert_eq!(orders.take(id, later), Heard::New);
            orders.answered(id, &answer(0, ANSWER_BYTES_MOST / 2), later);
        }
        assert_eq!(orders.take("big", later), Heard::New);
        assert!(matches!(orders.take("bigger", later), Heard::Before(_)));
        assert!(orders.0.lock().unwrap().bytes <= ANSWER_BYTES_MOST);
    }

    #[test]
    fn a_folder_outside_the_threads_own_is_refused() {
        let root = tmp("within");
        let own = root.join("own");
        std::fs::create_dir_all(own.join("repo/sub")).unwrap();
        std::fs::create_dir_all(root.join("other")).unwrap();
        assert_eq!(within(&own, None).unwrap(), own);
        assert_eq!(within(&own, Some("repo/sub")).unwrap(), own.join("repo/sub"));
        assert_eq!(within(&own, Some(own.join("repo").to_str().unwrap())).unwrap(), own.join("repo"));
        for bad in ["..", "../other", "repo/../../other", root.join("other").to_str().unwrap(), "/etc", "repo/\u{1}x"] {
            assert!(within(&own, Some(bad)).is_err(), "{bad}");
        }
        // Hill-Climb 13A-2: the refusal names the path asked, where it led,
        // and the thread's own folder.
        let other = root.join("other").canonicalize().unwrap();
        let said = within(&own, Some("../other")).unwrap_err();
        assert!(said.contains("`folder` ../other") && said.contains(&format!("(it is {})", other.display())), "{said}");
        assert!(said.contains(&format!("outside this thread's folder {}", own.display())) && said.contains("leave `folder` out"), "{said}");
        let said = within(&own, Some(other.to_str().unwrap())).unwrap_err();
        assert!(!said.contains("(it is "), "an absolute path already real is said once: {said}");
        let said = within(&own, Some("nowhere/at/all")).unwrap_err();
        assert!(said.contains("nowhere/at/all") && said.contains(&format!("this thread's folder is {}", own.display())), "{said}");
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root.join("other"), own.join("escape")).unwrap();
            assert!(within(&own, Some("escape")).is_err(), "a link out is refused");
        }
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_bundle_of_a_gibibyte_is_staged_and_git_given_the_time_for_it() {
        assert_eq!(stage_most(GitStageKind::Bundle), GIT_HANDOFF_BUNDLE_MOST);
        assert_eq!(stage_most(GitStageKind::Bundle), 1 << 30);
        assert_eq!(stage_most(GitStageKind::BridgePack), GIT_HANDOFF_BRIDGE_SINGLE_MOST, "a bridge pack's own limit is as it was");
        assert_eq!(NODE_GIT_WAIT, Duration::from_secs(270));
        assert!(NODE_GIT_WAIT > pill_git_handoff::GIT_WAIT);
        // And no more than that for all an order runs.
        let asked = Instant::now();
        let until = git().deadline().expect("an order's git has one time for all of it");
        assert!(until >= asked + NODE_GIT_WAIT && until <= Instant::now() + NODE_GIT_WAIT);
    }

    #[test]
    fn staged_tokens_name_no_path() {
        let dir = tmp("tokens");
        assert!(staged(&dir, &unique_name("gh-"), "in").is_ok());
        for bad in ["../../etc/passwd", "gh-", "gh-zzzzzzzzzzzzzzzzzzzzzzzzz", "x", "gh-00000000000000000000000/"] {
            assert!(staged(&dir, bad, "in").is_err(), "{bad}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A bundle read over a slow line outlives the time an unused one is
    /// kept: each piece read starts it again. A read that fails does not.
    #[test]
    fn a_bundle_still_being_read_is_never_swept() {
        let dir = tmp("slow-line");
        let (read, unread) = (unique_name("gh-"), unique_name("gh-"));
        let long_ago = SystemTime::now() - STAGED_TTL - Duration::from_secs(60);
        for token in [&read, &unread] {
            let path = staged(&dir, token, "out").unwrap();
            std::fs::write(&path, b"a bundle").unwrap();
            std::fs::OpenOptions::new().write(true).open(&path).unwrap().set_modified(long_ago).unwrap();
        }
        let piece = |token: &str, offset: u64| read_piece(&dir, &GitBundleReadPiece { id: "r".into(), token: token.into(), offset, length: 4, release: false });
        assert_eq!(piece(&read, 2).error, None);
        assert!(piece(&unread, u64::MAX).error.is_some());
        let path = |token: &str| staged(&dir, token, "out").unwrap();
        assert!(std::fs::metadata(path(&read)).unwrap().modified().unwrap() > long_ago + STAGED_TTL);
        assert_eq!(std::fs::read(path(&read)).unwrap(), b"a bundle", "its bytes as they were");
        sweep(&dir, STAGED_TTL);
        assert!(path(&read).exists(), "read just now");
        assert!(!path(&unread).exists(), "waited too long");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn orders_sweep_at_most_once_a_minute() {
        let last = Mutex::new(None);
        let began = Instant::now();
        assert!(sweep_due(&last, began), "the first does");
        for secs in [0, 1, 59] {
            assert!(!sweep_due(&last, began + Duration::from_secs(secs)), "{secs}");
        }
        assert!(sweep_due(&last, began + Duration::from_secs(60)));
        assert!(!sweep_due(&last, began + Duration::from_secs(119)), "counted from the last that swept");
        assert!(sweep_due(&last, began + Duration::from_secs(120)));
    }

    #[test]
    fn more_than_a_mebibyte_is_staged_in_pieces_in_order() {
        let dir = tmp("stage");
        let body: Vec<u8> = (0..(ATTACHMENT_PIECE_MOST as usize * 2 + 12345)).map(|i| (i * 31 % 251) as u8).collect();
        let mut token: Option<String> = None;
        let mut offset = 0u64;
        for piece in body.chunks(ATTACHMENT_PIECE_MOST as usize) {
            let order = GitBundleStagePiece { id: "s".into(), thread: thread(), kind: GitStageKind::Bundle, token: token.clone(), offset, base64: base64::engine::general_purpose::STANDARD.encode(piece) };
            let staged = stage_in(&dir, &order).unwrap();
            offset = staged.received;
            token = staged.token;
        }
        assert_eq!(offset, body.len() as u64);
        let path = staged(&dir, token.as_deref().unwrap(), "in").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), body);
        // A piece out of order, one too large, and one past the limit.
        let wrong = GitBundleStagePiece { id: "s".into(), thread: thread(), kind: GitStageKind::Bundle, token: token.clone(), offset: 3, base64: "YQ==".into() };
        assert!(stage_in(&dir, &wrong).unwrap_err().contains("does not follow"));
        let huge = GitBundleStagePiece { id: "s".into(), thread: thread(), kind: GitStageKind::Bundle, token: None, offset: 0, base64: base64::engine::general_purpose::STANDARD.encode(vec![0u8; ATTACHMENT_PIECE_MOST as usize + 1]) };
        assert!(stage_in(&dir, &huge).unwrap_err().contains("at most"));
        // Read back in pieces as the hub reads an export.
        let out = staged(&dir, token.as_deref().unwrap(), "out").unwrap();
        std::fs::copy(&path, &out).unwrap();
        let mut got = Vec::new();
        loop {
            let piece = read_piece(&dir, &GitBundleReadPiece { id: "r".into(), token: token.clone().unwrap(), offset: got.len() as u64, length: ATTACHMENT_PIECE_MOST, release: false });
            assert!(piece.error.is_none(), "{:?}", piece.error);
            let bytes = base64::engine::general_purpose::STANDARD.decode(piece.base64.unwrap()).unwrap();
            assert!(bytes.len() as u64 <= ATTACHMENT_PIECE_MOST);
            got.extend(bytes);
            if got.len() as u64 >= piece.size {
                break;
            }
        }
        assert_eq!(got, body);
        let released = read_piece(&dir, &GitBundleReadPiece { id: "r".into(), token: token.clone().unwrap(), offset: 0, length: 0, release: true });
        assert!(released.error.is_none());
        assert!(!out.exists(), "released");
        // What waited too long is swept.
        std::thread::sleep(Duration::from_millis(20));
        sweep(&dir, Duration::from_millis(1));
        assert!(!path.exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// No upkeep left running behind a command: it would pack a repository's
    /// loose objects and remove their folders while a test reads them.
    const NO_UPKEEP: [&str; 4] = ["-c", "gc.auto=0", "-c", "maintenance.auto=false"];

    fn sh(dir: &Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git").args(["-c", "user.name=T", "-c", "user.email=t@t.invalid", "-c", "commit.gpgsign=false", "-c", "init.defaultBranch=main"]).args(NO_UPKEEP).args(args).current_dir(dir).output().unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    /// A repository at `dir` (made) whose `origin` is `origin`, when one.
    fn repo_with_origin(dir: &Path, origin: Option<&str>) {
        std::fs::create_dir_all(dir).unwrap();
        sh(dir, &["init", "-q"]);
        if let Some(origin) = origin {
            sh(dir, &["remote", "add", "origin", origin]);
        }
    }

    #[test]
    fn a_local_origin_is_followed_to_its_network_remote_within_the_threads_own_alone() {
        let root = tmp("local-origin");
        let own = root.join("own");
        let outside = root.join("outside");
        let net = "https://github.com/org/repo.git";
        let git = git();
        let resolve = |folder: &Path| {
            let url = git.origin_url(folder).unwrap();
            resolve_local_origin_within(&git, &own, folder, &url)
        };
        // A clone of a clone of a repository whose origin is on the network.
        repo_with_origin(&own.join("repo"), Some(net));
        std::fs::write(own.join("repo/a"), "a\n").unwrap();
        sh(&own.join("repo"), &["add", "a"]);
        sh(&own.join("repo"), &["commit", "-q", "-m", "base"]);
        sh(&own, &["clone", "-q", own.join("repo").to_str().unwrap(), "wt1"]);
        assert_eq!(git.origin_url(&own.join("wt1")).as_deref(), own.join("repo").to_str());
        assert_eq!(resolve(&own.join("wt1")).as_deref(), Some(net), "one hop");
        repo_with_origin(&own.join("wt2"), Some("../wt1"));
        assert_eq!(resolve(&own.join("wt2")).as_deref(), Some(net), "two hops, the second relative");
        std::fs::create_dir_all(own.join("wt2/sub")).unwrap();
        assert_eq!(resolve(&own.join("wt2/sub")).as_deref(), Some(net), "from a folder inside the working tree");
        repo_with_origin(&own.join("wt3"), Some(&format!("file://{}", own.join("wt2").display())));
        assert_eq!(resolve(&own.join("wt3")).as_deref(), Some(net), "a file:// origin");
        // An `@` in a local path is part of it, not the end of a key.
        sh(&own, &["clone", "-q", own.join("repo").to_str().unwrap(), "job@2"]);
        let at = format!("file://{}", own.join("job@2").display());
        sh(&own, &["clone", "-q", &at, "wt-at"]);
        assert_eq!(git.origin_url(&own.join("wt-at")).as_deref(), Some(at.as_str()));
        assert_eq!(resolve(&own.join("wt-at")).as_deref(), Some(net), "a file:// clone of a folder with an `@` in its name");
        // Followed so far and no further.
        repo_with_origin(&own.join("wt4"), Some(own.join("wt3").to_str().unwrap()));
        assert_eq!(resolve(&own.join("wt4")).as_deref(), Some(net), "four hops");
        repo_with_origin(&own.join("wt5"), Some(own.join("wt4").to_str().unwrap()));
        assert_eq!(resolve(&own.join("wt5")), None, "past the most hops");
        // A network origin needs no walk.
        assert_eq!(resolve_local_origin_within(&git, &own, &own.join("repo"), net), None);
        // A cycle ends.
        repo_with_origin(&own.join("a"), Some(own.join("b").to_str().unwrap()));
        repo_with_origin(&own.join("b"), Some(own.join("a").to_str().unwrap()));
        assert_eq!(resolve(&own.join("a")), None, "a cycle ends with none");
        repo_with_origin(&own.join("self"), Some("."));
        assert_eq!(resolve(&own.join("self")), None, "a repository its own origin");
        // A bare repository with no origin of its own ends the walk; one
        // with an origin is followed.
        sh(&own, &["init", "-q", "--bare", "bare.git"]);
        repo_with_origin(&own.join("from-bare"), Some(own.join("bare.git").to_str().unwrap()));
        assert_eq!(resolve(&own.join("from-bare")), None);
        sh(&own.join("bare.git"), &["remote", "add", "origin", net]);
        assert_eq!(resolve(&own.join("from-bare")).as_deref(), Some(net));
        // A missing folder ends it.
        repo_with_origin(&own.join("gone"), Some(own.join("nowhere").to_str().unwrap()));
        assert_eq!(resolve(&own.join("gone")), None);

        // Never read outside `own`: a repository outside it...
        let secret = "https://github.com/secret/outside.git";
        repo_with_origin(&outside, Some(secret));
        repo_with_origin(&own.join("leak"), Some(outside.to_str().unwrap()));
        assert_eq!(resolve(&own.join("leak")), None, "a repository outside the thread's own is never read");
        repo_with_origin(&own.join("leak-rel"), Some("../../outside"));
        assert_eq!(resolve(&own.join("leak-rel")), None);
        // ...a link inside `own` to it...
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&outside, own.join("link")).unwrap();
            repo_with_origin(&own.join("leak-link"), Some(own.join("link").to_str().unwrap()));
            assert_eq!(resolve(&own.join("leak-link")), None, "a link out is followed and refused");
        }
        // ...or a `.git` file inside `own` naming its Git folder.
        std::fs::create_dir_all(own.join("evil")).unwrap();
        std::fs::write(own.join("evil/.git"), format!("gitdir: {}\n", outside.join(".git").display())).unwrap();
        assert_eq!(sh(&own.join("evil"), &["config", "--get", "remote.origin.url"]), secret, "git itself would read it");
        assert_eq!(git.origin_url(&own.join("evil")), None);
        repo_with_origin(&own.join("leak-gitfile"), Some(own.join("evil").to_str().unwrap()));
        assert_eq!(resolve(&own.join("leak-gitfile")), None, "a `.git` file leading out is never read through");
        // ...nor an `[include]` in a config inside `own` naming one outside...
        repo_with_origin(&own.join("inc"), None);
        sh(&own.join("inc"), &["config", "--add", "include.path", outside.join(".git/config").to_str().unwrap()]);
        assert_eq!(sh(&own.join("inc"), &["config", "--get", "remote.origin.url"]), secret, "git itself would read it");
        assert_eq!(git.origin_url(&own.join("inc")), None);
        repo_with_origin(&own.join("leak-include"), Some(own.join("inc").to_str().unwrap()));
        assert_eq!(resolve(&own.join("leak-include")), None, "an `[include]` leading out is never followed");
        // ...nor a `commondir` file inside `own` naming a common Git folder
        // outside it.
        std::fs::create_dir_all(own.join("x/.git")).unwrap();
        std::fs::write(own.join("x/.git/HEAD"), "ref: refs/heads/main\n").unwrap();
        std::fs::write(own.join("x/.git/commondir"), format!("{}\n", outside.join(".git").display())).unwrap();
        assert_eq!(sh(&own.join("x"), &["config", "--get", "remote.origin.url"]), secret, "git itself would read it");
        assert_eq!(git.origin_url(&own.join("x")), None);
        repo_with_origin(&own.join("leak-commondir"), Some(own.join("x").to_str().unwrap()));
        assert_eq!(resolve(&own.join("leak-commondir")), None, "a `commondir` leading out is never read through");
        // A folder in no repository of its own, inside one outside `own`.
        let nested = root.join("outside-own");
        repo_with_origin(&nested, Some(secret));
        let own_in_outer = nested.join("own");
        std::fs::create_dir_all(own_in_outer.join("plain")).unwrap();
        repo_with_origin(&own_in_outer.join("wt"), Some(own_in_outer.join("plain").to_str().unwrap()));
        let url = git.origin_url(&own_in_outer.join("wt")).unwrap();
        assert_eq!(resolve_local_origin_within(&git, &own_in_outer, &own_in_outer.join("wt"), &url), None, "a plain folder's enclosing repository outside `own` is never read");
        // A start outside `own` is never walked.
        assert_eq!(resolve_local_origin_within(&git, &own.join("repo"), &own.join("wt1"), own.join("repo").to_str().unwrap()), None);

        // Put in place, or kept.
        let mut origin = git.origin_url(&own.join("wt2"));
        resolve_origin(&git, &own, &own.join("wt2"), &mut origin);
        assert_eq!(origin.as_deref(), Some(net));
        let mut origin = git.origin_url(&own.join("leak"));
        resolve_origin(&git, &own, &own.join("leak"), &mut origin);
        assert_eq!(origin.as_deref(), outside.to_str(), "kept when it leads nowhere it may");
        let mut origin = None;
        resolve_origin(&git, &own, &own.join("wt2"), &mut origin);
        assert_eq!(origin, None);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn an_inline_handoff_lands_and_its_files_are_cleaned_up_even_when_refused() {
        let root = tmp("apply");
        let dir = root.join("staging");
        let src = root.join("src");
        let dst = root.join("dst");
        for repo in [&src, &dst] {
            std::fs::create_dir_all(repo).unwrap();
            sh(repo, &["init", "-q"]);
            std::fs::write(repo.join("a"), "a\n").unwrap();
            sh(repo, &["add", "a"]);
            sh(repo, &["commit", "-q", "-m", "base", "--date=2000-01-01T00:00:00Z"]);
        }
        // Same base commit in both: same tree, author, dates.
        let env_commit = |repo: &Path| {
            let out = std::process::Command::new("git")
                .args(["-c", "user.name=T", "-c", "user.email=t@t.invalid", "-c", "commit.gpgsign=false"])
                .args(NO_UPKEEP)
                .args(["commit", "-q", "--amend", "-m", "base", "--date=2000-01-01T00:00:00Z"])
                .env("GIT_COMMITTER_DATE", "2000-01-01T00:00:00Z")
                .current_dir(repo)
                .output()
                .unwrap();
            assert!(out.status.success());
        };
        env_commit(&src);
        env_commit(&dst);
        let b0 = sh(&src, &["rev-parse", "HEAD"]);
        assert_eq!(b0, sh(&dst, &["rev-parse", "HEAD"]));
        sh(&src, &["checkout", "-q", "-b", "feat/n"]);
        std::fs::write(src.join("b"), "b\n").unwrap();
        sh(&src, &["add", "b"]);
        sh(&src, &["commit", "-q", "-m", "C1"]);
        let c1 = sh(&src, &["rev-parse", "HEAD"]);
        let out = root.join("n.bundle");
        let info = git().export(&ExportRequest { folder: &src, branch: None, commit: None, base: Some("main"), max_bytes: GIT_HANDOFF_BUNDLE_MOST, skip_dirty: false, out: &out }).unwrap();
        let bytes = std::fs::read(&out).unwrap();
        let order = |sha: String| GitBundleApply {
            id: "a".into(),
            thread: thread(),
            folder: None,
            branch: "feat/n".into(),
            bundle: GitPayload { base64: Some(base64::engine::general_purpose::STANDARD.encode(&bytes)), token: None, sha256: sha },
            bridge: None,
            target_ref: format!("{GIT_HANDOFF_REF_PREFIX}feat/n"),
            expected_commit: c1.clone(),
            checkout: false,
        };
        let refused = apply_in(&dir, &dst, true, &order("0".repeat(64))).unwrap_err();
        assert!(refused.contains("digest"), "{refused}");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "nothing kept after a refusal");
        let applied = apply_in(&dir, &dst, true, &order(info.bundle_sha256.clone())).unwrap();
        assert_eq!(applied.commit, c1);
        assert_eq!(sh(&dst, &["rev-parse", "refs/pill/handoffs/feat/n"]), c1);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "nothing kept after it landed");
        // A staged bridge pack named by a token that is gone is refused.
        let mut with_bridge = order(info.bundle_sha256.clone());
        with_bridge.bridge = Some(GitBridge { pack: GitPayload { base64: None, token: Some(unique_name("gh-")), sha256: "0".repeat(64) }, extra_packs: vec![], new_shallow_roots: vec![], drop_shallow_roots: vec![] });
        assert!(apply_in(&dir, &dst, true, &with_bridge).unwrap_err().contains("gone"));
        let _ = std::fs::remove_dir_all(root);
    }

    /// A staged pack of a bridge takes no more than one pack may, less than
    /// a bundle does.
    #[test]
    fn a_staged_bridge_pack_holds_up_to_what_one_pack_may() {
        assert_eq!((stage_most(GitStageKind::Bundle), stage_most(GitStageKind::BridgePack)), (GIT_HANDOFF_BUNDLE_MOST, GIT_HANDOFF_BRIDGE_SINGLE_MOST));
        let dir = tmp("stage-most");
        let token = unique_name("gh-");
        let path = staged(&dir, &token, "in").unwrap();
        let piece = |offset: u64| GitBundleStagePiece { id: "s".into(), thread: thread(), kind: GitStageKind::BridgePack, token: Some(token.clone()), offset, base64: "YQ==".into() };
        // (Sparse: nothing that large is written.)
        std::fs::File::create(&path).unwrap().set_len(GIT_HANDOFF_BRIDGE_SINGLE_MOST - 1).unwrap();
        assert_eq!(stage_in(&dir, &piece(GIT_HANDOFF_BRIDGE_SINGLE_MOST - 1)).unwrap().received, GIT_HANDOFF_BRIDGE_SINGLE_MOST);
        // In the words the hub knows it by.
        assert_eq!(stage_in(&dir, &piece(GIT_HANDOFF_BRIDGE_SINGLE_MOST)).unwrap_err(), format!("{GIT_STAGED_MOST_REFUSAL}512 MiB"));
        assert!(!path.exists(), "nothing of it is kept");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// What is staged for every fetch together is held to a most, in bytes and
    /// in files; the piece past it ends its own fetch's file, no other's.
    #[test]
    fn all_that_is_staged_at_once_is_held_to_a_most() {
        let dir = tmp("stage-all");
        let piece = |token: Option<&str>, offset: u64, n: usize| GitBundleStagePiece {
            id: "s".into(),
            thread: thread(),
            kind: GitStageKind::BridgePack,
            token: token.map(str::to_owned),
            offset,
            base64: base64::engine::general_purpose::STANDARD.encode(vec![7u8; n]),
        };
        let staged_files = || std::fs::read_dir(&dir).unwrap().count();
        let first = stage_within(&dir, &piece(None, 0, 600), 1000, 8).unwrap().token.unwrap();
        let second = stage_within(&dir, &piece(None, 0, 300), 1000, 8).unwrap().token.unwrap();
        let why = stage_within(&dir, &piece(Some(&second), 300, 101), 1000, 8).unwrap_err();
        assert!(why.contains("fetch again"), "{why}");
        assert_eq!(staged_files(), 1, "the one refused is not kept");
        // To the last byte, and the first goes on.
        assert_eq!(stage_within(&dir, &piece(Some(&first), 600, 400), 1000, 8).unwrap().received, 1000);
        assert!(stage_within(&dir, &piece(None, 0, 1), 1000, 8).is_err());
        assert_eq!(staged_files(), 1, "nothing made for a first piece refused");
        // In files: a new one is refused, one begun is not.
        assert!(stage_within(&dir, &piece(None, 0, 1), 1 << 20, 1).unwrap_err().contains("in 1 files"));
        assert_eq!(stage_within(&dir, &piece(Some(&first), 1000, 1), 1 << 20, 1).unwrap().received, 1001);
        // What the hub is to read is not counted.
        std::fs::write(staged(&dir, &unique_name("gh-"), "out").unwrap(), vec![0u8; 4096]).unwrap();
        assert_eq!(staged_now(&dir), (1001, 1));
        // Two of the largest fetches fit at once, with room for more.
        const { assert!(STAGED_BYTES_MOST > 2 * (pill_proto::wire::GIT_HANDOFF_BRIDGE_TOTAL_MOST + GIT_HANDOFF_BUNDLE_MOST)) };
        const { assert!(STAGED_FILES_MOST >= 2 * (GIT_HANDOFF_BRIDGE_PACKS_MOST + 1)) };
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A discard removes what it names and nothing else; one of everything,
    /// what was staged either way before it came, never what came after.
    #[test]
    fn a_discard_removes_what_it_names_or_all_that_came_before_it() {
        let dir = tmp("discard");
        let now = SystemTime::now();
        let file = |kind: &str, age: Duration| {
            let token = unique_name("gh-");
            let path = staged(&dir, &token, kind).unwrap();
            std::fs::write(&path, "x").unwrap();
            std::fs::File::options().write(true).open(&path).unwrap().set_modified(now - age).unwrap();
            (token, path)
        };
        let minute = Duration::from_secs(60);
        let (given_up, gone) = file("in", minute);
        let (_, kept) = file("in", minute);
        let (unread, unread_gone) = file("out", minute);
        let outside = dir.join("inline-x");
        std::fs::write(&outside, "x").unwrap();
        discard(&dir, &GitBundleDiscard { tokens: vec![given_up, unread, unique_name("gh-"), "../inline-x".into()], all: false }, now);
        assert!(!gone.exists() && !unread_gone.exists() && kept.exists() && outside.exists());
        discard(&dir, &GitBundleDiscard::default(), now);
        assert!(kept.exists(), "one that names nothing removes nothing");
        let (_, unread) = file("out", minute);
        let (_, after) = file("in", Duration::ZERO);
        discard(&dir, &GitBundleDiscard { tokens: vec![], all: true }, now);
        assert!(!kept.exists() && !unread.exists() && after.exists() && outside.exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A bridge of several staged packs is installed whole, in order; one
    /// refused, for a pack changed on the way or more packs than a bridge
    /// has, touches no repository. Nothing staged is kept either way.
    #[test]
    fn a_bridge_of_several_packs_lands_whole_or_not_at_all_and_keeps_nothing_staged() {
        let root = tmp("several");
        let (dir, own, src) = (root.join("staging"), root.join("own"), root.join("src"));
        for at in [&own.join("empty"), &src] {
            std::fs::create_dir_all(at).unwrap();
        }
        sh(&src, &["init", "-q", "-b", "main"]);
        let mut seed = 7u64;
        for n in 0..3 {
            let noise: Vec<u8> = std::iter::repeat_with(|| {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                (seed >> 24) as u8
            })
            .take(700 << 10)
            .collect();
            std::fs::write(src.join(format!("big{n}")), noise).unwrap();
        }
        sh(&src, &["add", "."]);
        sh(&src, &["commit", "-q", "-m", "base"]);
        let b0 = sh(&src, &["rev-parse", "HEAD"]);
        sh(&src, &["checkout", "-q", "-b", "feat/n"]);
        std::fs::write(src.join("b"), "b\n").unwrap();
        sh(&src, &["add", "b"]);
        sh(&src, &["commit", "-q", "-m", "C1"]);
        let c1 = sh(&src, &["rev-parse", "HEAD"]);
        let out = root.join("n.bundle");
        let info = git().export(&ExportRequest { folder: &src, branch: None, commit: None, base: Some("main"), max_bytes: GIT_HANDOFF_BUNDLE_MOST, skip_dirty: false, out: &out }).unwrap();
        let nothing = check_target(&git(), &FetchTarget::EmptyDir(own.join("empty")), &b0, std::slice::from_ref(&b0)).unwrap();
        let cache = root.join("cache.git");
        sh(&root, &["clone", "-q", "--bare", src.to_str().unwrap(), cache.to_str().unwrap()]);
        let limits = pill_git_handoff::BridgeLimits { max_pack_bytes: 1 << 20, ..pill_git_handoff::BridgeLimits::multipack(1000) };
        let plan = git().build_bridge_for_with_limits(&cache, std::slice::from_ref(&b0), Some(&b0), &nothing, limits, &root.join("one.pack"), &root.join("packs")).unwrap();
        assert!(plan.packs.len() > 1, "{plan:?}");
        std::fs::create_dir_all(&dir).unwrap();
        let stage = |from: &Path| {
            let token = unique_name("gh-");
            std::fs::copy(from, staged(&dir, &token, "in").unwrap()).unwrap();
            token
        };
        // (As the node stages them: its own to write and remove.)
        let order = || {
            let mut packs = plan.packs.iter().map(|pack| GitPayload { base64: None, token: Some(stage(&pack.path)), sha256: pack.sha256.clone() });
            GitBundleApply {
                id: "a".into(),
                thread: thread(),
                folder: None,
                branch: "feat/n".into(),
                bundle: GitPayload { base64: None, token: Some(stage(&out)), sha256: info.bundle_sha256.clone() },
                bridge: Some(GitBridge { pack: packs.next().unwrap(), extra_packs: packs.collect(), new_shallow_roots: plan.new_shallow_roots.clone(), drop_shallow_roots: vec![] }),
                target_ref: format!("{GIT_HANDOFF_REF_PREFIX}feat/n"),
                expected_commit: c1.clone(),
                checkout: false,
            }
        };
        let empty = within_for_fetch(&own, Some("empty")).unwrap();
        let kept = || std::fs::read_dir(&dir).unwrap().count();
        let untouched = || std::fs::read_dir(own.join("empty")).unwrap().count() == 0;

        // One changed on the way: the last, so every one is read first.
        let mut changed = order();
        changed.bridge.as_mut().unwrap().extra_packs.last_mut().unwrap().sha256 = "0".repeat(64);
        assert!(apply_to(&dir, &own, &empty, true, &changed).unwrap_err().contains("digest"));
        assert_eq!((kept(), untouched()), (0, true));
        // One gone: what was staged after it goes too.
        let gone = order();
        std::fs::remove_file(staged(&dir, gone.bridge.as_ref().unwrap().pack.token.as_deref().unwrap(), "in").unwrap()).unwrap();
        assert!(apply_to(&dir, &own, &empty, true, &gone).unwrap_err().contains("gone"));
        drop_staged(&dir, &gone);
        assert_eq!((kept(), untouched()), (0, true));
        // More than a bridge has: counted before any is opened.
        let mut many = order();
        let bridge = many.bridge.as_mut().unwrap();
        bridge.extra_packs.resize(GIT_HANDOFF_BRIDGE_PACKS_MOST, bridge.pack.clone());
        assert!(apply_to(&dir, &own, &empty, true, &many).unwrap_err().contains("at most 32 packs, not 33"));
        drop_staged(&dir, &many);
        assert_eq!((kept(), untouched()), (0, true));

        // A hub that starts anew while it is under way has everything staged
        // before removed: never what it reads, nor by name.
        let (under_way, beside) = (order(), stage(&out));
        let all = |dir: &Path, tokens: Vec<String>| discard(dir, &GitBundleDiscard { tokens, all: true }, SystemTime::now() + Duration::from_secs(60));
        let pinned = Pinned::by(&dir, &under_way);
        let again = Pinned::by(&dir, &under_way);
        drop(again);
        let git = git().within(&own);
        let applied = apply_with(&git, &dir, true, &under_way, || {
            all(&dir, under_way.bundle.token.iter().cloned().collect());
            assert!(!staged(&dir, &beside, "in").unwrap().exists(), "one no fetch reads goes");
            assert_eq!(kept(), 1 + plan.packs.len());
            land(&git, &own, &empty, false)
        })
        .unwrap();
        assert_eq!((applied.bridged, applied.commit.as_str(), kept()), (true, c1.as_str(), 0));
        drop(pinned);
        let over = order();
        drop(Pinned::by(&dir, &over));
        all(&dir, vec![]);
        assert_eq!(kept(), 0, "kept no longer than it is under way");
        let repo = own.join("empty");
        sh(&repo, &["fsck", "--full", "--no-progress"]);
        assert_eq!(sh(&repo, &["diff", "--name-only", &format!("{b0}..{c1}")]), "b");
        let _ = std::fs::remove_dir_all(root);
    }

    /// `git_fetch`'s landing: origin's tracking ref, moved as origin
    /// moves; a tag, never moved once held; never checked out for a reader;
    /// never a ref outside those a fetch lands on.
    #[test]
    fn an_origin_fetch_lands_on_a_tracking_ref_or_a_tag_and_a_held_tag_never_moves() {
        use sha2::Digest as _;
        let root = tmp("origin-refs");
        let dir = root.join("staging");
        let src = root.join("src");
        let dst = root.join("dst");
        std::fs::create_dir_all(&src).unwrap();
        sh(&src, &["init", "-q"]);
        std::fs::write(src.join("a"), "a\n").unwrap();
        sh(&src, &["add", "a"]);
        sh(&src, &["commit", "-q", "-m", "base"]);
        let b0 = sh(&src, &["rev-parse", "HEAD"]);
        sh(&root, &["clone", "-q", src.to_str().unwrap(), dst.to_str().unwrap()]);
        let bundle_of = |commit: &str, name: &str| -> Vec<u8> {
            let out = root.join(unique_name("o-"));
            sh(&src, &["update-ref", &format!("refs/heads/{name}"), commit]);
            sh(&src, &["bundle", "create", "-q", out.to_str().unwrap(), &format!("refs/heads/{name}"), &format!("^{commit}^")]);
            std::fs::read(&out).unwrap()
        };
        let order = |bytes: &[u8], branch: &str, commit: &str, target: &str, checkout: bool| {
            let sha = sha2::Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect::<String>();
            GitBundleApply {
                id: "o".into(),
                thread: thread(),
                folder: None,
                branch: branch.into(),
                bundle: GitPayload { base64: Some(base64::engine::general_purpose::STANDARD.encode(bytes)), token: None, sha256: sha },
                bridge: None,
                target_ref: target.into(),
                expected_commit: commit.into(),
                checkout,
            }
        };
        std::fs::write(src.join("b"), "b\n").unwrap();
        sh(&src, &["add", "b"]);
        sh(&src, &["commit", "-q", "-m", "C1"]);
        let c1 = sh(&src, &["rev-parse", "HEAD"]);
        let one = bundle_of(&c1, "pill-fetch/one");
        // A reader: fetched onto origin's tracking ref, never checked out.
        assert!(apply_in(&dir, &dst, true, &order(&one, "pill-fetch/one", &c1, "refs/remotes/origin/feat/x", true)).unwrap_err().contains("only reads"));
        let landed = apply_in(&dir, &dst, true, &order(&one, "pill-fetch/one", &c1, "refs/remotes/origin/feat/x", false)).unwrap();
        assert!(!landed.checked_out);
        assert_eq!(sh(&dst, &["rev-parse", "refs/remotes/origin/feat/x"]), c1);
        assert_eq!(sh(&dst, &["rev-parse", "HEAD"]), b0);
        // Origin rewrote it: the tracking ref follows, as `git fetch` moves one.
        sh(&src, &["commit", "-q", "--amend", "-m", "C1 rewritten"]);
        let c2 = sh(&src, &["rev-parse", "HEAD"]);
        let two = bundle_of(&c2, "pill-fetch/two");
        apply_in(&dir, &dst, true, &order(&two, "pill-fetch/two", &c2, "refs/remotes/origin/feat/x", false)).unwrap();
        assert_eq!(sh(&dst, &["rev-parse", "refs/remotes/origin/feat/x"]), c2);
        // A tag lands; held at another commit, it is never moved.
        apply_in(&dir, &dst, true, &order(&one, "pill-fetch/one", &c1, "refs/tags/v1", false)).unwrap();
        assert_eq!(sh(&dst, &["rev-parse", "refs/tags/v1"]), c1);
        assert!(apply_in(&dir, &dst, true, &order(&two, "pill-fetch/two", &c2, "refs/tags/v1", false)).is_err());
        assert_eq!(sh(&dst, &["rev-parse", "refs/tags/v1"]), c1);
        // Never another remote's refs, nor notes or pull refs.
        for target in ["refs/remotes/upstream/feat/x", "refs/notes/x", "refs/pull/1/head", "refs/tags/"] {
            assert!(apply_in(&dir, &dst, false, &order(&one, "pill-fetch/one", &c1, target, false)).is_err(), "{target}");
        }
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "nothing kept");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_fetch_names_a_repository_an_empty_folder_or_a_new_one_inside_the_threads_own() {
        let root = tmp("fetch-within");
        let own = root.join("own");
        std::fs::create_dir_all(own.join("repo/sub")).unwrap();
        sh(&own.join("repo"), &["init", "-q"]);
        std::fs::create_dir_all(own.join("empty")).unwrap();
        std::fs::create_dir_all(own.join("stuff/one")).unwrap();
        std::fs::write(own.join("file.txt"), "f").unwrap();
        std::fs::create_dir_all(root.join("other")).unwrap();
        let new = |path: &str, first: &str| FetchTarget::NewDir { path: own.join(path), create_root: own.join(first) };
        assert_eq!(within_for_fetch(&own, Some("repo")).unwrap(), FetchTarget::ExistingRepo(own.join("repo")));
        assert_eq!(within_for_fetch(&own, Some("repo/sub")).unwrap(), FetchTarget::ExistingRepo(own.join("repo/sub")));
        assert_eq!(within_for_fetch(&own, Some(own.join("repo").to_str().unwrap())).unwrap(), FetchTarget::ExistingRepo(own.join("repo")));
        assert_eq!(within_for_fetch(&own, Some("empty")).unwrap(), FetchTarget::EmptyDir(own.join("empty")));
        assert_eq!(within_for_fetch(&own, Some("pill-review")).unwrap(), new("pill-review", "pill-review"));
        assert_eq!(within_for_fetch(&own, Some("a/b/c")).unwrap(), new("a/b/c", "a"));
        assert_eq!(within_for_fetch(&own, Some("empty/x/y")).unwrap(), new("empty/x/y", "empty/x"));
        assert_eq!(within_for_fetch(&own, Some("stuff/new")).unwrap(), new("stuff/new", "stuff/new"));
        assert!(within_for_fetch(&own, Some("stuff")).unwrap_err().contains("no Git working tree"), "a folder of other things is never made a repository");
        assert!(within_for_fetch(&own, None).unwrap_err().contains("no Git working tree"));
        assert!(within_for_fetch(&own, Some("file.txt")).unwrap_err().contains("not a folder"));
        assert!(within_for_fetch(&own, Some("file.txt/x")).is_err(), "nothing is made under a file");
        for typo in ["repo/nonexistent", "repo/sub/a/b", "repo/.git/x"] {
            assert!(within_for_fetch(&own, Some(typo)).unwrap_err().contains("inside a Git repository"), "{typo}");
        }
        assert!(within_for_fetch(&own, Some("repo/.git")).is_err(), "a repository's own Git folder is not fetched into");
        for bad in ["..", "../other", "../escape", "../other/new", "new/../../other", "nope/../x", root.join("other/new").to_str().unwrap(), "/etc", "/nonexistent-pill/x", "new\u{1}x"] {
            assert!(within_for_fetch(&own, Some(bad)).is_err(), "{bad}");
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root.join("other"), own.join("escape")).unwrap();
            std::os::unix::fs::symlink(root.join("nowhere"), own.join("broken")).unwrap();
            for bad in ["escape", "escape/new", "broken", "broken/new"] {
                assert!(within_for_fetch(&own, Some(bad)).is_err(), "{bad}");
            }
        }
        // Nor is one made in a repository that is damaged, which is said.
        let (head, aside) = (own.join("repo/.git/HEAD"), root.join("head"));
        std::fs::create_dir(own.join("repo/bare")).unwrap();
        std::fs::rename(&head, &aside).unwrap();
        for (damaged, why) in [(None, "its `HEAD` is missing"), (Some(""), "git cannot use: it may be damaged")] {
            if let Some(damaged) = damaged {
                std::fs::write(&head, damaged).unwrap();
            }
            for asked in ["repo", "repo/bare", "repo/new", "repo/bare/new/er"] {
                let said = within_for_fetch(&own, Some(asked)).unwrap_err();
                assert!(said.contains(why), "{damaged:?}, {asked}: {said}");
            }
            for target in [FetchTarget::EmptyDir(own.join("repo/bare")), new("repo/new", "repo/new")] {
                let said = make_repo(&git(), &own, &target, false).map(drop).unwrap_err();
                assert!(said.contains(why), "{damaged:?}: damaged since it was named: {target:?}: {said}");
            }
            assert!(!own.join("repo/bare/.git").exists() && !own.join("repo/new").exists(), "{damaged:?}: nothing is made");
        }
        std::fs::rename(&aside, &head).unwrap();
        assert_eq!(within_for_fetch(&own, Some("repo/bare")).unwrap(), FetchTarget::ExistingRepo(own.join("repo/bare")));
        // Hill-Climb 13A-2 residual: a folder outside is refused as `within`
        // refuses it, naming the path asked, where it led, and the thread's
        // own folder.
        let other = root.join("other").canonicalize().unwrap();
        let said = within_for_fetch(&own, Some("../other")).unwrap_err();
        assert!(said.contains("`folder` ../other") && said.contains(&format!("(it is {})", other.display())), "{said}");
        assert!(said.contains(&format!("outside this thread's folder {}", own.display())) && said.contains("leave `folder` out"), "{said}");
        let said = within_for_fetch(&own, Some("../other/new")).unwrap_err();
        assert!(said.contains("`folder` ../other/new") && said.contains(&format!("(it is {})", other.join("new").display())), "a folder not there yet says where it would be: {said}");
        let said = within_for_fetch(&own, Some(other.to_str().unwrap())).unwrap_err();
        assert!(!said.contains("(it is ") && said.contains(&format!("outside this thread's folder {}", own.display())), "an absolute path already real is said once: {said}");
        #[cfg(unix)]
        {
            let said = within_for_fetch(&own, Some("escape/new")).unwrap_err();
            assert!(said.contains("`folder` escape/new") && said.contains(&format!("(it is {})", other.join("new").display())), "a link out says where it led: {said}");
        }
        // `within` is as it was: a repository's folder, or nothing.
        assert!(within(&own, Some("pill-review")).is_err());
        assert!(!own.join("pill-review").exists() && !own.join("a").exists(), "naming made nothing");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_folder_with_no_repository_is_checked_as_holding_nothing_and_nothing_is_made() {
        let root = tmp("fetch-check");
        let own = root.join("own");
        std::fs::create_dir_all(own.join("empty")).unwrap();
        let base = "a".repeat(40);
        let other = "b".repeat(40);
        let prerequisites = vec![base.clone(), other.clone(), base.clone()];
        for asked in ["empty", "new/deeper"] {
            let target = within_for_fetch(&own, Some(asked)).unwrap();
            let checked = check_target(&git(), &target, &base, &prerequisites).unwrap();
            assert!(checked.is_shallow && !checked.has_base, "{checked:?}");
            assert!(checked.head_commit.is_none() && checked.shallow_roots.is_empty() && checked.known_commits.is_empty() && checked.origin_url.is_none());
            assert_eq!(checked.missing_prerequisites, vec![base.clone(), other.clone()]);
            assert_eq!(checked.root_dir, target.path().to_string_lossy());
            assert!(check_target(&git(), &target, "nope", &[]).is_err());
            assert!(check_target(&git(), &target, &base, &["x".into()]).is_err());
            let many: Vec<String> = (0..=GIT_HANDOFF_PREREQUISITES_MOST).map(|i| format!("{i:040x}")).collect();
            assert!(check_target(&git(), &target, &base, &many).unwrap_err().contains("past"));
        }
        assert!(!own.join("empty/.git").exists() && std::fs::read_dir(own.join("empty")).unwrap().count() == 0);
        assert!(!own.join("new").exists());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_handoff_lands_in_an_empty_or_new_folder_and_a_refusal_leaves_nothing_behind() {
        let root = tmp("fetch-apply");
        let dir = root.join("staging");
        let own = root.join("own");
        let src = root.join("src");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::create_dir_all(own.join("empty")).unwrap();
        sh(&src, &["init", "-q"]);
        std::fs::write(src.join("r"), "r\n").unwrap();
        sh(&src, &["add", "r"]);
        sh(&src, &["commit", "-q", "-m", "root"]);
        std::fs::write(src.join("a"), "a\n").unwrap();
        sh(&src, &["add", "a"]);
        sh(&src, &["commit", "-q", "-m", "base"]);
        let b0 = sh(&src, &["rev-parse", "HEAD"]);
        sh(&src, &["checkout", "-q", "-b", "feat/n"]);
        std::fs::write(src.join("b"), "b\n").unwrap();
        sh(&src, &["add", "b"]);
        sh(&src, &["commit", "-q", "-m", "C1"]);
        let c1 = sh(&src, &["rev-parse", "HEAD"]);
        let out = root.join("n.bundle");
        let info = git().export(&ExportRequest { folder: &src, branch: None, commit: None, base: Some("main"), max_bytes: GIT_HANDOFF_BUNDLE_MOST, skip_dirty: false, out: &out }).unwrap();
        assert_eq!(info.base_commit, b0);
        let bytes = std::fs::read(&out).unwrap();
        // The bridge the hub builds for a folder with nothing: B0 whole.
        let nothing = check_target(&git(), &FetchTarget::EmptyDir(own.join("empty")), &b0, std::slice::from_ref(&b0)).unwrap();
        let pack = root.join("bridge.pack");
        let plan = git().build_bridge_for(&src, std::slice::from_ref(&b0), Some(&b0), &nothing, 1000, GIT_HANDOFF_BRIDGE_MOST, &pack).unwrap();
        assert_eq!(plan.new_shallow_roots, std::slice::from_ref(&b0));
        let pack_bytes = std::fs::read(&pack).unwrap();
        let encode = |b: &[u8]| base64::engine::general_purpose::STANDARD.encode(b);
        let order = |sha: &str, checkout: bool| GitBundleApply {
            id: "a".into(),
            thread: thread(),
            folder: None,
            branch: "feat/n".into(),
            bundle: GitPayload { base64: Some(encode(&bytes)), token: None, sha256: sha.to_owned() },
            bridge: Some(GitBridge { pack: GitPayload { base64: Some(encode(&pack_bytes)), token: None, sha256: plan.sha256.clone() }, extra_packs: vec![], new_shallow_roots: plan.new_shallow_roots.clone(), drop_shallow_roots: vec![] }),
            target_ref: format!("{GIT_HANDOFF_REF_PREFIX}feat/n"),
            expected_commit: c1.clone(),
            checkout,
        };
        let good = info.bundle_sha256.clone();
        let bad = "0".repeat(64);
        let left = |path: &Path| path.exists() && std::fs::read_dir(path).map(|d| d.count()).unwrap_or(0) > 0;

        // Refused: a changed bundle, or a reader asking to check out. Nothing kept.
        for (sha, checkout, reads_only) in [(&bad, false, true), (&good, true, true), (&bad, false, false)] {
            let empty = within_for_fetch(&own, Some("empty")).unwrap();
            assert!(apply_to(&dir, &own, &empty, reads_only, &order(sha, checkout)).is_err());
            assert!(!left(&own.join("empty")), "the empty folder is empty again");
            let fresh = within_for_fetch(&own, Some("pill-review/deep")).unwrap();
            assert!(apply_to(&dir, &own, &fresh, reads_only, &order(sha, checkout)).is_err());
            assert!(!own.join("pill-review").exists(), "no folder made is left");
            assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "nothing staged is kept");
        }

        // Landed: in the empty folder, and a new one, for a reader.
        for asked in ["empty", "pill-review/deep"] {
            let target = within_for_fetch(&own, Some(asked)).unwrap();
            let applied = apply_to(&dir, &own, &target, true, &order(&good, false)).unwrap();
            let repo = own.join(asked);
            assert!(applied.bridged);
            assert_eq!(applied.commit, c1);
            assert_eq!(applied.root_dir, repo.to_string_lossy());
            assert_eq!(sh(&repo, &["rev-parse", "refs/pill/handoffs/feat/n"]), c1);
            assert_eq!(sh(&repo, &["diff", "--name-only", &format!("{b0}..{c1}")]), "b");
            assert_eq!(std::fs::read_to_string(repo.join(".git/shallow")).unwrap().trim(), b0);
            assert_eq!(within_for_fetch(&own, Some(asked)).unwrap(), FetchTarget::ExistingRepo(repo.clone()), "a repository now");
            assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        }
        // Not empty any more between naming and landing: refused, left alone.
        std::fs::create_dir_all(own.join("later")).unwrap();
        let later = within_for_fetch(&own, Some("later")).unwrap();
        std::fs::write(own.join("later/x"), "x").unwrap();
        assert!(apply_to(&dir, &own, &later, true, &order(&good, false)).unwrap_err().contains("no longer empty"));
        assert!(own.join("later/x").exists() && !own.join("later/.git").exists());
        let _ = std::fs::remove_dir_all(root);
    }

    /// A handoff (feat/n at C1 on B0) published from a repository of the
    /// test's own, its bundle and the bridge the hub builds for a folder
    /// with nothing; and the folders a thread fetches in.
    struct Fixture {
        root: PathBuf,
        dir: PathBuf,
        own: PathBuf,
        b0: String,
        c1: String,
        bundle: Vec<u8>,
        bundle_sha256: String,
        pack: Vec<u8>,
        pack_sha256: String,
        new_shallow_roots: Vec<String>,
    }

    impl Fixture {
        fn new(what: &str) -> Fixture {
            Fixture::with(what, |_| {})
        }

        /// One whose handoff has what `more` puts in its folder too.
        fn with(what: &str, more: impl FnOnce(&Path)) -> Fixture {
            let root = tmp(what);
            let (dir, own, src) = (root.join("staging"), root.join("own"), root.join("src"));
            std::fs::create_dir_all(own.join("empty")).unwrap();
            std::fs::create_dir_all(&src).unwrap();
            sh(&src, &["init", "-q"]);
            std::fs::write(src.join("a"), "a\n").unwrap();
            sh(&src, &["add", "a"]);
            sh(&src, &["commit", "-q", "-m", "base"]);
            let b0 = sh(&src, &["rev-parse", "HEAD"]);
            sh(&src, &["checkout", "-q", "-b", "feat/n"]);
            std::fs::write(src.join("b"), "b\n").unwrap();
            more(&src);
            sh(&src, &["add", "."]);
            sh(&src, &["commit", "-q", "-m", "C1"]);
            let c1 = sh(&src, &["rev-parse", "HEAD"]);
            let out = root.join("n.bundle");
            let info = git().export(&ExportRequest { folder: &src, branch: None, commit: None, base: Some("main"), max_bytes: GIT_HANDOFF_BUNDLE_MOST, skip_dirty: false, out: &out }).unwrap();
            let nothing = check_target(&git(), &FetchTarget::EmptyDir(own.join("empty")), &b0, std::slice::from_ref(&b0)).unwrap();
            let pack = root.join("bridge.pack");
            let plan = git().build_bridge_for(&src, std::slice::from_ref(&b0), Some(&b0), &nothing, 1000, GIT_HANDOFF_BRIDGE_MOST, &pack).unwrap();
            Fixture { dir, own, b0, c1, bundle: std::fs::read(&out).unwrap(), bundle_sha256: info.bundle_sha256, pack: std::fs::read(&pack).unwrap(), pack_sha256: plan.sha256, new_shallow_roots: plan.new_shallow_roots, root }
        }

        fn order(&self, bundle_sha256: &str, checkout: bool, expected: &str, target_ref: &str) -> GitBundleApply {
            let encode = |b: &[u8]| base64::engine::general_purpose::STANDARD.encode(b);
            GitBundleApply {
                id: "a".into(),
                thread: thread(),
                folder: None,
                branch: "feat/n".into(),
                bundle: GitPayload { base64: Some(encode(&self.bundle)), token: None, sha256: bundle_sha256.to_owned() },
                bridge: Some(GitBridge { pack: GitPayload { base64: Some(encode(&self.pack)), token: None, sha256: self.pack_sha256.clone() }, extra_packs: vec![], new_shallow_roots: self.new_shallow_roots.clone(), drop_shallow_roots: vec![] }),
                target_ref: target_ref.to_owned(),
                expected_commit: expected.to_owned(),
                checkout,
            }
        }

        fn good(&self) -> GitBundleApply {
            self.order(&self.bundle_sha256, false, &self.c1, &format!("{GIT_HANDOFF_REF_PREFIX}feat/n"))
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    fn modified(path: &Path) -> std::time::SystemTime {
        std::fs::metadata(path).unwrap().modified().unwrap()
    }

    /// M2: a request sure to be refused (a changed bundle, a reader asking
    /// to check out) is refused before any folder or repository is made:
    /// the folders it would have made in are not even touched (their times
    /// stay as they were).
    #[test]
    fn a_refusal_sure_to_come_makes_no_folder_or_repository() {
        let f = Fixture::new("precheck");
        let long_ago = std::time::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
        for path in [&f.own, &f.own.join("empty")] {
            crate::test_files::set_dir_modified(path, long_ago);
        }
        let bad = "0".repeat(64);
        for (sha, checkout, reads_only, said) in [(bad.as_str(), false, true, "digest"), (f.bundle_sha256.as_str(), true, true, "only reads")] {
            let order = f.order(sha, checkout, &f.c1, &format!("{GIT_HANDOFF_REF_PREFIX}feat/n"));
            for asked in ["empty", "fresh/deep"] {
                let target = within_for_fetch(&f.own, Some(asked)).unwrap();
                let why = apply_to(&f.dir, &f.own, &target, reads_only, &order).unwrap_err();
                assert!(why.contains(said), "{why}");
            }
        }
        assert_eq!(modified(&f.own), long_ago, "nothing was made in the thread's folder, nor taken out");
        assert_eq!(modified(&f.own.join("empty")), long_ago, "no `.git` was made in the empty folder, nor taken out");
        assert!(!f.own.join("fresh").exists());
        assert_eq!(std::fs::read_dir(&f.dir).unwrap().count(), 0, "nothing staged is kept");
    }

    /// A fetch that fails once its repository is made, and the bridge's
    /// history in it, takes both out again, on every system: the folder that
    /// was empty is empty, and none it made is left.
    #[test]
    fn a_fetch_that_fails_in_the_repository_it_made_leaves_nothing_of_it() {
        let f = Fixture::new("undo-fetch");
        for checkout in [false, true] {
            // The bundle carries C1, not B0: known only once it is looked at in there.
            let wrong = f.order(&f.bundle_sha256, checkout, &f.b0, &format!("{GIT_HANDOFF_REF_PREFIX}feat/n"));
            for asked in ["empty", "fresh/deep"] {
                let target = within_for_fetch(&f.own, Some(asked)).unwrap();
                let why = apply_to(&f.dir, &f.own, &target, false, &wrong).unwrap_err();
                assert!(why.contains("carries"), "{asked}, checkout {checkout}: {why}");
                assert_eq!(std::fs::read_dir(f.own.join("empty")).unwrap().count(), 0, "{asked}, checkout {checkout}: empty again");
                assert!(f.own.join("fresh").symlink_metadata().is_err(), "{asked}, checkout {checkout}: no folder made is left");
                assert_eq!(std::fs::read_dir(&f.dir).unwrap().count(), 0, "nothing staged is kept");
            }
        }
        // And both are fetched into still.
        for asked in ["empty", "fresh/deep"] {
            let target = within_for_fetch(&f.own, Some(asked)).unwrap();
            assert_eq!(apply_to(&f.dir, &f.own, &target, true, &f.good()).unwrap().commit, f.c1);
        }
    }

    /// M1: a fetch into a folder another fetch holds waits for it, then
    /// takes the folder as it was left: a repository that other fetch made
    /// is fetched into, and a failure then undoes nothing of it.
    #[test]
    fn a_fetch_waits_for_another_in_the_same_folder_and_takes_it_as_left() {
        let f = Fixture::new("busy");
        let empty = f.own.join("empty");
        // Both named while the folder was empty.
        let first = within_for_fetch(&f.own, Some("empty")).unwrap();
        let later = first.clone();
        let other = within_for_fetch(&f.own, Some("empty")).unwrap();
        assert_eq!(first, FetchTarget::EmptyDir(empty.clone()));
        let held = Busy::hold(empty.clone(), None).unwrap();
        std::thread::scope(|scope| {
            let waiting = scope.spawn(|| apply_to(&f.dir, &f.own, &first, true, &f.good()));
            std::thread::sleep(Duration::from_millis(300));
            assert!(!waiting.is_finished(), "it waits while the folder is held");
            assert!(!empty.join(".git").exists(), "and makes nothing meanwhile");
            drop(held);
            let applied = waiting.join().unwrap().unwrap();
            assert_eq!(applied.commit, f.c1);
        });
        assert_eq!(sh(&empty, &["rev-parse", "refs/pill/handoffs/feat/n"]), f.c1);
        // Named as empty before the first landed: fetched into the
        // repository it made, not refused as no longer empty.
        let again = f.order(&f.bundle_sha256, false, &f.c1, &format!("{GIT_HANDOFF_REF_PREFIX}again"));
        assert_eq!(apply_to(&f.dir, &f.own, &later, true, &again).unwrap().root_dir, empty.to_string_lossy());
        // And one that fails there undoes nothing of what landed.
        let wrong = f.order(&f.bundle_sha256, false, &f.b0, &format!("{GIT_HANDOFF_REF_PREFIX}wrong"));
        assert!(apply_to(&f.dir, &f.own, &other, true, &wrong).unwrap_err().contains("carries"));
        assert_eq!(sh(&empty, &["rev-parse", "refs/pill/handoffs/feat/n"]), f.c1, "the landed repository stays");
        assert_eq!(sh(&empty, &["rev-parse", "refs/pill/handoffs/again"]), f.c1);
    }

    /// A held folder holds every fetch in it, above it or below it, and
    /// no other; each waiting gets its hold once it is freed.
    #[test]
    fn a_held_folder_holds_those_above_and_below_it_alone() {
        const LONG: Duration = Duration::from_secs(5);
        let root = tmp("busy-paths");
        let held = Busy::hold(root.join("a/b"), None).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let holders: Vec<_> = ["a", "a/b", "a/b/c", "a/bc", "x"]
            .into_iter()
            .map(|name| {
                let (tx, path) = (tx.clone(), root.join(name));
                std::thread::spawn(move || {
                    let busy = Busy::hold(path, None).unwrap();
                    tx.send(name).unwrap();
                    drop(busy);
                })
            })
            .collect();
        drop(tx);
        // The two beside the held folder go on, however slow the machine.
        let mut free: Vec<&str> = (0..2).map(|_| rx.recv_timeout(LONG).expect("a folder beside the held one goes on")).collect();
        free.sort_unstable();
        assert_eq!(free, ["a/bc", "x"], "only folders beside the one held go on");
        assert!(rx.recv_timeout(Duration::from_millis(200)).is_err(), "none above or below it goes on while it is held");
        drop(held);
        let mut waited: Vec<&str> = (0..3).map(|_| rx.recv_timeout(LONG).expect("each goes on once it is freed")).collect();
        waited.sort_unstable();
        assert_eq!(waited, ["a", "a/b", "a/b/c"], "each goes on once it is freed");
        for holder in holders {
            holder.join().unwrap();
        }
        let _ = std::fs::remove_dir_all(root);
    }

    /// Fetches into two folders of one repository hold its top: they wait
    /// for each other, as they share its `.git/shallow`.
    #[test]
    fn fetches_into_two_folders_of_one_repository_hold_its_top() {
        let root = tmp("busy-repo");
        std::fs::create_dir_all(root.join("repo/a")).unwrap();
        std::fs::create_dir_all(root.join("repo/b")).unwrap();
        sh(&root.join("repo"), &["init", "-q"]);
        let (a, b) = (within_for_fetch(&root, Some("repo/a")).unwrap(), within_for_fetch(&root, Some("repo/b")).unwrap());
        assert_eq!(a, FetchTarget::ExistingRepo(root.join("repo/a")));
        assert_eq!(busy_path(git(), &root, &a), root.join("repo/.git"));
        assert_eq!(busy_path(git(), &root, &b), root.join("repo/.git"));
        assert_eq!(busy_path(git(), &root, &FetchTarget::EmptyDir(root.join("e"))), root.join("e"));
        let _ = std::fs::remove_dir_all(root);
    }

    /// A folder that is a link to a repository elsewhere by then holds that
    /// folder alone: neither is that one looked for nor another's fetch kept
    /// waiting on it.
    #[cfg(unix)]
    #[test]
    fn a_fetch_into_a_link_holds_no_repository_outside() {
        let root = tmp("busy-link");
        let (own, repo, outside) = (root.join("own"), root.join("own/repo"), root.join("outside"));
        for dir in [&repo, &outside.join("sub")] {
            std::fs::create_dir_all(dir).unwrap();
        }
        for dir in [&repo, &outside] {
            sh(dir, &["init", "-q"]);
        }
        let target = within_for_fetch(&own, Some("repo")).unwrap();
        assert_eq!(busy_path(git(), &own, &target), repo.join(".git"));
        for to in [outside.clone(), outside.join("sub")] {
            let _ = std::fs::remove_file(&repo).or_else(|_| std::fs::rename(&repo, own.join("aside")));
            std::os::unix::fs::symlink(&to, &repo).unwrap();
            assert_eq!(git().common_dir(&repo).unwrap().unwrap().canonicalize().unwrap(), outside.join(".git"), "one kept to no folder is led there");
            assert_eq!(busy_path(git(), &own, &target), repo, "{}", to.display());
        }
        let _ = std::fs::remove_dir_all(root);
    }

    /// Nor is it once git has told of the repository that was there, and a link
    /// to another is put in its place, or its Git folder's, before that is taken.
    #[cfg(unix)]
    #[test]
    fn a_fetch_led_elsewhere_once_git_has_told_holds_no_repository_outside() {
        for swapped in ["repo", "repo/.git"] {
            let root = tmp("busy-told");
            let (own, outside) = (root.join("own"), root.join("outside"));
            for dir in [&own.join("repo"), &outside] {
                std::fs::create_dir_all(dir).unwrap();
                sh(dir, &["init", "-q"]);
            }
            let target = within_for_fetch(&own, Some("repo")).unwrap();
            let told = own.join("repo/.git");
            let to = if swapped == "repo" { outside.clone() } else { outside.join(".git") };
            let mut held = None;
            as_git_reads(&own, "--git-common-dir", || (), || swap(&own.join(swapped), &to), |git| held = Some(busy_path(git.clone(), &own, &target)));
            assert_eq!(told.canonicalize().unwrap(), outside.join(".git"), "{swapped}: what git told leads there by now");
            assert_eq!(held.unwrap(), own.join("repo"), "{swapped}");
            let _ = std::fs::remove_dir_all(root);
        }
    }

    /// Nor any folder above the thread's own, `/` least of all, which every
    /// fetch on the node would wait for: a worktree is led there as git is about
    /// to tell its top. (That is asked where the Git folder it shares is not
    /// found: this one's name ends in a space, which is lost as git's words are
    /// read.)
    #[cfg(unix)]
    #[test]
    fn a_fetch_led_above_the_threads_own_folder_holds_no_folder_there() {
        type Asked = fn(&Git, &Path, &Path) -> PathBuf;
        let told: Asked = |git, own, wt| git.clone().reading_within(own).toplevel(wt).unwrap().unwrap();
        let held: Asked = |git, own, wt| busy_path(git.clone(), own, &FetchTarget::ExistingRepo(wt.to_path_buf()));
        for to_root in [true, false] {
            for (asked, kept) in [(told, false), (held, true)] {
                let root = tmp("busy-above");
                let (own, wt) = (root.join("own"), root.join("own/wt"));
                std::fs::create_dir_all(&own).unwrap();
                sh(&own, &["init", "-q", "--bare", "x.git "]);
                let bare = own.join("x.git ");
                let first = sh(&bare, &["commit-tree", "-m", "first", "4b825dc642cb6eb9a060e54bf8d69288fbee4904"]);
                sh(&bare, &["worktree", "add", "-q", "-b", "one", wt.to_str().unwrap(), &first]);
                assert_eq!(within_for_fetch(&own, Some("wt")).unwrap(), FetchTarget::ExistingRepo(wt.clone()));
                let above = if to_root { PathBuf::from("/") } else { root.clone() };
                let mut said = None;
                as_git_reads(&own, "--show-toplevel", || swap(&wt, &above), || (), |git| said = Some(asked(git, &own, &wt)));
                assert_eq!(said.unwrap(), if kept { wt } else { above }, "kept {kept}, to `/` {to_root}");
                let _ = std::fs::remove_dir_all(root);
            }
        }
    }

    /// #30190 R2: fetches into two linked worktrees of one repository (and
    /// into the repository itself) hold the Git folder they share, as they
    /// share its `shallow` and `shallow.lock`: they wait for each other.
    #[test]
    fn fetches_into_linked_worktrees_of_one_repository_hold_its_common_git_folder() {
        let root = tmp("busy-worktrees");
        let repo = root.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        sh(&repo, &["init", "-q"]);
        sh(&repo, &["commit", "-q", "--allow-empty", "-m", "first"]);
        sh(&repo, &["worktree", "add", "-q", "-b", "one", root.join("wt-one").to_str().unwrap()]);
        sh(&repo, &["worktree", "add", "-q", "-b", "two", root.join("wt-two").to_str().unwrap()]);
        std::fs::create_dir_all(root.join("wt-two/sub")).unwrap();
        let common = repo.join(".git");
        for asked in ["repo", "wt-one", "wt-two", "wt-two/sub"] {
            let target = within_for_fetch(&root, Some(asked)).unwrap();
            assert_eq!(target, FetchTarget::ExistingRepo(root.join(asked)), "{asked}");
            assert_eq!(busy_path(git(), &root, &target), common, "{asked}: held by the Git folder its worktrees share");
        }
        // Outside a thread's own folder too, where that is a worktree alone.
        let alone = root.join("wt-one");
        assert_eq!(busy_path(git(), &alone, &within_for_fetch(&alone, None).unwrap()), common);
        // Held so: one worktree's fetch waits while another's holds.
        let held = Busy::hold(busy_path(git(), &root, &FetchTarget::ExistingRepo(root.join("wt-one"))), None).unwrap();
        let other = busy_path(git(), &root, &FetchTarget::ExistingRepo(root.join("wt-two")));
        assert!(held.covers(&other), "the second worktree's fetch waits for the first");
        drop(held);
        let _ = std::fs::remove_dir_all(root);
    }

    /// M7: a folder that was empty is emptied again on a failed fetch:
    /// its `.git`, and whatever a checkout cut short left, never what a
    /// link in it points to; the folder itself stays.
    #[test]
    fn an_emptied_folders_rollback_takes_out_what_a_checkout_left() {
        let root = tmp("emptied");
        let real = root.join("real");
        let half_done = |real: &Path| {
            std::fs::create_dir_all(real.join("src/deep")).unwrap();
            sh(real, &["init", "-q"]);
            std::fs::write(real.join("README.md"), "half\n").unwrap();
            std::fs::write(real.join("src/deep/lib.rs"), "half\n").unwrap();
        };
        half_done(&real);
        let outside = root.join("outside.txt");
        std::fs::write(&outside, "keep\n").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, real.join("link")).unwrap();
        Undo::Emptied { dir: real.clone(), id: folder_id(&real), checkout: true }.run();
        assert!(real.is_dir(), "the folder stays");
        assert_eq!(std::fs::read_dir(&real).unwrap().count(), 0, "emptied");
        assert_eq!(std::fs::read_to_string(&outside).unwrap(), "keep\n", "a link's target is never touched");

        // No checkout asked: the `.git` alone goes; what else is there stays.
        half_done(&real);
        Undo::Emptied { dir: real.clone(), id: folder_id(&real), checkout: false }.run();
        assert!(!real.join(".git").exists(), "the .git made is taken out");
        assert!(real.join("README.md").is_file() && real.join("src/deep/lib.rs").is_file(), "nothing else is touched");
        let _ = std::fs::remove_dir_all(root);
    }

    /// P2-1: a folder swapped for a link (to a folder elsewhere) between
    /// landing and undoing is never undone: whatever the link points to is
    /// left whole, for an emptied folder and for folders made alike.
    #[cfg(unix)]
    #[test]
    fn an_undo_never_reaches_through_a_link_put_in_its_folders_place() {
        let root = tmp("swapped");
        let elsewhere = root.join("elsewhere");
        let filled = |dir: &Path| {
            std::fs::create_dir_all(dir.join(".git/objects")).unwrap();
            std::fs::create_dir_all(dir.join("src")).unwrap();
            std::fs::write(dir.join("src/lib.rs"), "precious\n").unwrap();
            std::fs::write(dir.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
        };
        filled(&elsewhere);
        let count = |dir: &Path| walk(dir).len();
        let before = count(&elsewhere);
        for checkout in [true, false] {
            let real = root.join(format!("real-{checkout}"));
            std::fs::create_dir_all(&real).unwrap();
            let id = folder_id(&real);
            // Moved aside, never removed: its inode is never handed to
            // what takes its place.
            std::fs::rename(&real, root.join(format!("moved-{checkout}"))).unwrap();
            std::os::unix::fs::symlink(&elsewhere, &real).unwrap();
            Undo::Emptied { dir: real.clone(), id, checkout }.run();
            assert_eq!(count(&elsewhere), before, "checkout {checkout}: nothing elsewhere was touched");
            // A folder in its place, but another one: left alone too.
            std::fs::remove_file(&real).unwrap();
            filled(&real);
            Undo::Emptied { dir: real.clone(), id, checkout }.run();
            assert!(real.join(".git/HEAD").is_file() && real.join("src/lib.rs").is_file(), "checkout {checkout}: another folder is not undone");
        }
        let made = root.join("made");
        std::fs::create_dir_all(&made).unwrap();
        let id = folder_id(&made);
        std::fs::rename(&made, root.join("made-aside")).unwrap();
        std::os::unix::fs::symlink(&elsewhere, &made).unwrap();
        Undo::Folders { parent: Folder::open(&root).unwrap(), root: made.clone(), id }.run();
        assert_eq!(count(&elsewhere), before, "folders made: nothing elsewhere was touched");
        assert!(made.symlink_metadata().is_ok(), "and the link is left as found");
        let _ = std::fs::remove_dir_all(root);
    }

    /// #30190 R2: an undo works by the folder's own handle once it has
    /// it: the folder (or one above it) swapped for a link mid-undo never
    /// turns a removal elsewhere; what it empties is the folder it opened,
    /// wherever that is moved to.
    #[cfg(unix)]
    #[test]
    fn an_undo_by_handle_empties_the_folder_it_opened_never_a_link_put_in_its_place() {
        let root = tmp("by-handle");
        let elsewhere = root.join("elsewhere");
        std::fs::create_dir_all(elsewhere.join("src")).unwrap();
        std::fs::write(elsewhere.join("src/lib.rs"), "precious\n").unwrap();
        let before = walk(&elsewhere).len();
        let real = root.join("real");
        std::fs::create_dir_all(real.join(".git/objects/ab")).unwrap();
        std::fs::create_dir_all(real.join("src/deep/deeper")).unwrap();
        std::fs::write(real.join("src/deep/deeper/lib.rs"), "half\n").unwrap();
        std::fs::write(real.join("README.md"), "half\n").unwrap();
        std::os::unix::fs::symlink(&elsewhere, real.join("link-to-folder")).unwrap();
        std::os::unix::fs::symlink(elsewhere.join("src/lib.rs"), real.join("src/link-to-file")).unwrap();
        // A FIFO a checkout left: removed, never opened (or waited on).
        let fifo = std::ffi::CString::new(real.join("src/pipe").as_os_str().as_encoded_bytes()).unwrap();
        // SAFETY: a NUL-ended path.
        assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
        let id = folder_id(&real).unwrap();

        // Never opened through a link, nor as another folder.
        let link = root.join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert!(at::open_folder(&link, id).is_none(), "a link is never opened");
        assert!(at::open_folder(&elsewhere, id).is_none(), "another folder is never taken for it");
        assert!(at::open_folder(&real.join("README.md"), id).is_none(), "nor a file");

        let held = at::open_folder(&real, id).expect("the folder itself");
        // Swapped once held: moved aside, a link to elsewhere in its place.
        let aside = root.join("aside");
        std::fs::rename(&real, &aside).unwrap();
        std::os::unix::fs::symlink(&elsewhere, &real).unwrap();
        at::empty(&held, 0);
        drop(held);
        assert_eq!(walk(&elsewhere).len(), before, "nothing elsewhere was touched");
        assert_eq!(std::fs::read_to_string(elsewhere.join("src/lib.rs")).unwrap(), "precious\n");
        assert!(aside.is_dir(), "the folder itself stays");
        assert_eq!(std::fs::read_dir(&aside).unwrap().count(), 0, "the folder opened is the one emptied");

        // `.git` alone: a real folder, never a link or a file by that name.
        std::fs::create_dir_all(aside.join(".git/refs")).unwrap();
        std::fs::write(aside.join("kept.txt"), "kept\n").unwrap();
        let held = at::open_folder(&aside, folder_id(&aside).unwrap()).unwrap();
        assert!(at::remove_folder(&held, c".git", 0), "its .git goes");
        assert!(!aside.join(".git").exists() && aside.join("kept.txt").is_file(), "nothing else is touched");
        std::os::unix::fs::symlink(&elsewhere, aside.join(".git")).unwrap();
        assert!(!at::remove_folder(&held, c".git", 0), "a link named .git is no folder of it");
        assert_eq!(walk(&elsewhere).len(), before, "nor followed");
        let _ = std::fs::remove_dir_all(root);
    }

    /// Folders made are taken out whole on a failed fetch: emptied by their
    /// handle, then the first of them removed.
    #[test]
    fn folders_made_are_taken_out_whole() {
        let root = tmp("folders-made");
        let made = root.join("made");
        std::fs::create_dir_all(made.join("a").join("b").join(".git").join("objects")).unwrap();
        std::fs::write(made.join("a").join("b").join("file"), "x\n").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(root.join("gone"), made.join("a").join("dangling")).unwrap();
        Undo::Folders { parent: Folder::open(&root).unwrap(), root: made.clone(), id: folder_id(&made) }.run();
        assert!(made.symlink_metadata().is_err(), "the folders made are gone");
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0, "and nothing beside them");
        let _ = std::fs::remove_dir_all(root);
    }

    /// What a fetch cut short left goes however deep it is, on a stack as large
    /// as a worker thread's: what runs in the thread's folder may write in it
    /// all the while, and have the fetch fail.
    #[cfg(windows)]
    #[test]
    fn an_undo_takes_out_a_very_deep_tree() {
        use crate::test_files::{on_a_workers_stack, very_deep};
        let root = tmp("undo-deep");
        let real = root.join("real");
        for checkout in [true, false] {
            very_deep(&real.join(".git").join("deep"));
            let (dir, id) = (real.clone(), folder_id(&real));
            assert!(id.is_some(), "a folder's identity is had here");
            on_a_workers_stack(move || Undo::Emptied { dir, id, checkout }.run());
            assert_eq!(std::fs::read_dir(&real).unwrap().count(), 0, "checkout {checkout}: the folder stays, emptied");
        }
        let made = root.join("made");
        very_deep(&made.join("a").join("b"));
        let (parent, dir, id) = (Folder::open(&root).unwrap(), made.clone(), folder_id(&made));
        on_a_workers_stack(move || Undo::Folders { parent, root: dir, id }.run());
        assert!(made.symlink_metadata().is_err(), "the folders made are gone");
        std::fs::remove_dir(&real).unwrap();
        std::fs::remove_dir(&root).unwrap();
    }

    /// Folders made go though what runs in the thread's folder made them, and
    /// what is in them, read-only.
    #[cfg(windows)]
    #[test]
    fn an_undo_takes_out_read_only_folders() {
        let root = tmp("undo-read-only");
        let made = root.join("made");
        let deep = made.join("a").join(".git");
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::write(deep.join("pack"), "x").unwrap();
        for path in [&deep.join("pack"), &deep, &made] {
            let mut read_only = std::fs::metadata(path).unwrap().permissions();
            read_only.set_readonly(true);
            std::fs::set_permissions(path, read_only).unwrap();
        }
        Undo::Folders { parent: Folder::open(&root).unwrap(), root: made.clone(), id: folder_id(&made) }.run();
        assert!(made.symlink_metadata().is_err(), "the folders made are gone");
        std::fs::remove_dir(&root).unwrap();
    }

    /// `at`, a junction to `to`: anyone may make one.
    #[cfg(windows)]
    fn junction(at: &Path, to: &Path) {
        let plain = |path: &Path| path.to_str().unwrap().trim_start_matches(r"\\?\").to_owned();
        let made = std::process::Command::new("cmd").args(["/d", "/c", "mklink", "/J", &plain(at), &plain(to)]).output().unwrap();
        assert!(made.status.success(), "{made:?}");
    }

    /// A junction a checkout left goes itself, and one put in the folder's own
    /// place, or in that of one above it, is never gone through: what it leads
    /// to stays whole. So does another folder put there.
    #[cfg(windows)]
    #[test]
    fn an_undo_never_reaches_through_a_junction() {
        let root = tmp("undo-junction");
        let elsewhere = root.join("elsewhere");
        let filled = |dir: &Path| {
            std::fs::create_dir_all(dir.join(".git").join("objects")).unwrap();
            std::fs::write(dir.join(".git").join("HEAD"), "ref: refs/heads/main\n").unwrap();
            std::fs::write(dir.join("lib.rs"), "precious\n").unwrap();
        };
        let whole = |dir: &Path| dir.join(".git").join("objects").is_dir() && dir.join(".git").join("HEAD").is_file() && dir.join("lib.rs").is_file();
        filled(&elsewhere);
        filled(&elsewhere.join("real"));

        // In the folder: gone itself, where it once stayed.
        let real = root.join("above").join("real");
        filled(&real);
        junction(&real.join("link"), &elsewhere);
        junction(&real.join(".git").join("link"), &elsewhere);
        Undo::Emptied { dir: real.clone(), id: folder_id(&real), checkout: true }.run();
        assert_eq!(std::fs::read_dir(&real).unwrap().count(), 0, "emptied, junctions and all");
        assert!(whole(&elsewhere) && whole(&elsewhere.join("real")));
        // Its `.git` is one: no folder made here.
        junction(&real.join(".git"), &elsewhere.join(".git"));
        Undo::Emptied { dir: real.clone(), id: folder_id(&real), checkout: false }.run();
        assert!(real.join(".git").symlink_metadata().is_ok() && whole(&elsewhere));
        std::fs::remove_dir(real.join(".git")).unwrap();
        // Or a file.
        std::fs::write(real.join(".git"), "gitdir: elsewhere\n").unwrap();
        Undo::Emptied { dir: real.clone(), id: folder_id(&real), checkout: false }.run();
        assert!(real.join(".git").is_file());
        std::fs::remove_file(real.join(".git")).unwrap();

        // In its place, or that of the folder above it.
        let id = folder_id(&real);
        assert!(id.is_some());
        let undo_all = || {
            for checkout in [true, false] {
                Undo::Emptied { dir: real.clone(), id, checkout }.run();
            }
            if let Ok(parent) = Folder::open(&root) {
                Undo::Folders { parent, root: real.clone(), id }.run();
            }
        };
        std::fs::rename(&real, root.join("above").join("aside")).unwrap();
        junction(&real, &elsewhere);
        assert_eq!(folder_id(&real), None, "a junction is no folder of its own");
        undo_all();
        assert!(whole(&elsewhere) && real.symlink_metadata().is_ok());
        std::fs::remove_dir(&real).unwrap();
        // Another folder.
        filled(&real);
        undo_all();
        assert!(whole(&real), "another folder is not undone");
        std::fs::rename(root.join("above"), root.join("was-above")).unwrap();
        junction(&root.join("above"), &elsewhere);
        assert_eq!(folder_id(&real), None, "nor one reached through a junction");
        undo_all();
        assert!(whole(&elsewhere.join("real")) && whole(&elsewhere));

        // With no identity nothing is undone.
        Undo::Emptied { dir: elsewhere.clone(), id: None, checkout: true }.run();
        assert!(whole(&elsewhere));
        std::fs::remove_dir(root.join("above")).unwrap();
        let _ = std::fs::remove_dir_all(root);
    }

    /// Once held, the folder is emptied wherever it is moved to, never what is
    /// put in its place.
    #[cfg(windows)]
    #[test]
    fn an_undo_by_handle_empties_the_folder_it_opened_never_a_junction_put_in_its_place() {
        let root = tmp("undo-by-handle");
        let (real, aside, elsewhere) = (root.join("real"), root.join("aside"), root.join("elsewhere"));
        for dir in [&real, &elsewhere] {
            std::fs::create_dir_all(dir.join(".git").join("objects")).unwrap();
            std::fs::write(dir.join("lib.rs"), "x\n").unwrap();
        }
        let held = at::open_folder(&real, folder_id(&real).unwrap()).expect("the folder itself");
        assert!(at::open_folder(&elsewhere, folder_id(&real).unwrap()).is_none(), "another is never taken for it");
        std::fs::rename(&real, &aside).unwrap();
        junction(&real, &elsewhere);
        assert!(at::remove_folder(&held, c".git", 0));
        assert!(!aside.join(".git").exists() && aside.join("lib.rs").is_file());
        at::empty(&held, 0);
        assert_eq!(std::fs::read_dir(&aside).unwrap().count(), 0);
        assert!(elsewhere.join(".git").join("objects").is_dir() && elsewhere.join("lib.rs").is_file(), "nothing elsewhere is touched");
        drop(held);
        std::fs::remove_dir(&real).unwrap();
        let _ = std::fs::remove_dir_all(root);
    }

    /// Whether the system holds git to its folders here (every Mac does; a
    /// Linux kernel may have no Landlock).
    #[cfg(unix)]
    fn walled() -> bool {
        #[cfg(target_os = "linux")]
        return pill_platform::confinement::linux::abi() >= 1;
        #[cfg(not(target_os = "linux"))]
        return cfg!(target_os = "macos");
    }

    /// All that is under `dir`: each path, with a file's bytes.
    #[cfg(unix)]
    fn all_of(dir: &Path) -> std::collections::BTreeMap<PathBuf, Vec<u8>> {
        walk(dir).into_iter().map(|path| (path.clone(), if path.symlink_metadata().unwrap().is_file() { std::fs::read(&path).unwrap() } else { Vec::new() })).collect()
    }

    /// The folder at `at` moved aside, and a link to `to` in its place.
    #[cfg(unix)]
    fn swap(at: &Path, to: &Path) {
        std::fs::rename(at, at.with_extension("aside")).unwrap();
        std::os::unix::fs::symlink(to, at).unwrap();
    }

    /// A git that waits, once, as it is about to run `step`, for `then` to be
    /// done: what a writer of the folder does in the moment between a look at
    /// it and git's own way there. (It is kept in what it reads: what it waits
    /// on is in `own`, a folder it is kept to.)
    #[cfg(unix)]
    fn as_git_runs(root: &Path, own: &Path, step: &str, then: impl FnOnce() + Send, run: impl FnOnce(&Git)) {
        as_git_runs_by("exec git \"$@\"", root, own, step, then, run);
    }

    /// [`as_git_runs`], for a git started by `last`, a shell's words.
    #[cfg(unix)]
    fn as_git_runs_by(last: &str, root: &Path, own: &Path, step: &str, then: impl FnOnce() + Send, run: impl FnOnce(&Git)) {
        let (bin, fifo) = (root.join(format!("git-{step}")), own.join(format!("fifo-{step}")));
        let named = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
        // SAFETY: a NUL-ended path.
        assert_eq!(unsafe { libc::mkfifo(named.as_ptr(), 0o600) }, 0);
        let body = format!("#!/bin/sh\ncase \" $* \" in *\" {step} \"*) [ -p '{0}' ] && read _ < '{0}' ;; esac\n{last}\n", fifo.display());
        // Written by a process of its own, so no other test's child holds it.
        assert!(std::process::Command::new("/bin/sh").args(["-c", "printf %s \"$2\" > \"$1\" && chmod 755 \"$1\"", "sh"]).arg(&bin).arg(body).status().unwrap().success());
        std::thread::scope(|scope| {
            let writer = scope.spawn(|| {
                // Opened once git's side of it is.
                let mut open = std::fs::OpenOptions::new().write(true).open(&fifo).unwrap();
                if std::fs::remove_file(&fifo).is_ok() {
                    then();
                }
                let _ = open.write_all(b"go\n");
            });
            run(&Git::new(&bin));
            let ran = !fifo.exists();
            if !ran {
                // Never got there: the thread above is let go.
                let aside = root.join("unused");
                std::fs::rename(&fifo, &aside).unwrap();
                drop(std::fs::OpenOptions::new().read(true).write(true).open(&aside).unwrap());
            }
            writer.join().unwrap();
            assert!(ran, "git {step} was run");
        });
    }

    /// SEC follow-up (#72836): a folder swapped for a link to a repository
    /// elsewhere, just as git is about to make it one, fetch into it or check
    /// out in it, has nothing there made or changed.
    #[cfg(unix)]
    #[test]
    fn a_folder_swapped_for_a_link_as_git_runs_leads_nothing_outside() {
        if !walled() {
            eprintln!("SKIPPED: nothing here holds git to its folders");
            return;
        }
        for (asked, steps) in [("empty", &["init", "index-pack", "fetch", "checkout"][..]), ("made/deep", &["init", "index-pack", "fetch", "checkout"]), ("repo", &["index-pack", "fetch", "checkout"])] {
            for step in steps {
                let f = Fixture::new("swapped-as-run");
                let (src, outside) = (f.root.join("src"), f.root.join("outside"));
                sh(&f.root, &["clone", "-q", "-b", "main", src.to_str().unwrap(), "outside"]);
                sh(&f.own, &["clone", "-q", "-b", "main", src.to_str().unwrap(), "repo"]);
                let target = within_for_fetch(&f.own, Some(asked)).unwrap();
                let mut order = f.order(&f.bundle_sha256, true, &f.c1, &format!("{GIT_HANDOFF_REF_PREFIX}feat/n"));
                if asked == "repo" {
                    // A full checkout is never made shallow.
                    order.bridge.as_mut().unwrap().new_shallow_roots.clear();
                }
                let before = all_of(&outside);
                let at = f.own.join(asked);
                as_git_runs(
                    &f.root,
                    &f.own,
                    step,
                    || swap(&at, &outside),
                    |git| {
                        let git = git.clone().within(&f.own);
                        let done = apply_with(&git, &f.dir, false, &order, || land(&git, &f.own, &target, true));
                        assert!(done.is_err(), "{asked}, {step}: {done:?}");
                    },
                );
                assert_eq!(all_of(&outside), before, "{asked}, {step}: nothing outside is made or changed");
                // Undone by the folders held: those made are gone, the link
                // and what was moved aside with them; a link in the place of
                // one that was found is not gone through.
                match asked {
                    "made/deep" => assert!(f.own.join("made").symlink_metadata().is_err(), "{step}: what was made is taken out"),
                    _ => assert!(at.symlink_metadata().unwrap().is_symlink() && at.with_extension("aside").is_dir(), "{asked}, {step}"),
                }
            }
        }
    }

    /// Nor is anything of it told: where the `.git` of a checkout elsewhere
    /// leads, be there a repository or none, is git's to say, and not ours. (The
    /// same git, kept to no folder, follows it each time.)
    #[cfg(unix)]
    #[test]
    fn a_folder_swapped_for_a_checkout_as_git_runs_does_not_tell_where_that_leads() {
        if !walled() {
            eprintln!("SKIPPED: nothing here holds git to its folders");
            return;
        }
        for led in ["/hidden/worktrees/x", "hidden/worktrees/x", "a repository"] {
            for step in ["index-pack", "verify", "fetch", "checkout"] {
                for kept in [true, false] {
                    let f = Fixture::new("told-as-run");
                    let (src, outside, at) = (f.root.join("src"), f.root.join("outside"), f.own.join("repo"));
                    sh(&f.own, &["clone", "-q", "-b", "main", src.to_str().unwrap(), "repo"]);
                    if led == "a repository" {
                        sh(&f.root, &["clone", "-q", "-b", "main", src.to_str().unwrap(), "hidden"]);
                        sh(&f.root.join("hidden"), &["worktree", "add", "-q", "--detach", outside.to_str().unwrap()]);
                    } else {
                        std::fs::create_dir(&outside).unwrap();
                        std::fs::write(outside.join(".git"), format!("gitdir: {led}\n")).unwrap();
                    }
                    let mut order = f.order(&f.bundle_sha256, true, &f.c1, &format!("{GIT_HANDOFF_REF_PREFIX}feat/n"));
                    order.bridge.as_mut().unwrap().new_shallow_roots.clear();
                    let mut said = String::new();
                    as_git_runs(
                        &f.root,
                        &f.own,
                        step,
                        || swap(&at, &outside),
                        |git| {
                            let git = if kept { git.clone().within(&f.own) } else { git.clone() };
                            said = format!("{:?}", apply_with(&git, &f.dir, false, &order, || Ok(Landing { folder: at.clone(), undo: None, _busy: None })));
                        },
                    );
                    // From 2.56 git names the `.git` file it followed, not where
                    // that leads. Only the one elsewhere is a file (`repo`'s own is
                    // a folder), so it says this once led out, and only then.
                    let followed = said.contains(&format!("gitfile does not point to a valid repository: {}", at.join(".git").display()));
                    if kept {
                        assert!(said.starts_with("Err(") && !said.contains("hidden"), "{led}, {step}: {said}");
                        assert!(!followed, "{led}, {step}: {said}");
                    } else {
                        // (The one there is none to git either: what it shares is
                        // looked for in the repository that was moved away.)
                        let named = if led == "a repository" { "/hidden/.git/worktrees/outside" } else { "hidden/worktrees/x" };
                        assert!(followed || said.contains("not a git repository: ") && said.contains(named), "{led}, {step}: {said}");
                    }
                }
            }
        }
    }

    /// The test above steers git indeed: kept to no folder, it is led out.
    #[cfg(unix)]
    #[test]
    fn a_git_kept_to_no_folder_is_led_out_by_the_same_swap() {
        for step in ["index-pack", "fetch", "checkout"] {
            let f = Fixture::new("steered");
            let (src, outside, at) = (f.root.join("src"), f.root.join("outside"), f.own.join("repo"));
            sh(&f.root, &["clone", "-q", "-b", "main", src.to_str().unwrap(), "outside"]);
            sh(&f.own, &["clone", "-q", "-b", "main", src.to_str().unwrap(), "repo"]);
            let mut order = f.order(&f.bundle_sha256, true, &f.c1, &format!("{GIT_HANDOFF_REF_PREFIX}feat/n"));
            order.bridge.as_mut().unwrap().new_shallow_roots.clear();
            let before = all_of(&outside);
            as_git_runs(
                &f.root,
                &f.own,
                step,
                || swap(&at, &outside),
                |git| {
                    let _ = apply_with(git, &f.dir, false, &order, || Ok(Landing { folder: at.clone(), undo: None, _busy: None }));
                },
            );
            assert_ne!(all_of(&outside), before, "{step}");
        }
    }

    /// What git says of the thread's own files is told whole, whatever they are
    /// called: those not tracked that a checkout would write over.
    #[test]
    fn a_file_in_the_way_of_a_checkout_is_named() {
        let names = ["app/[slug]/page.tsx", "app/(shop)/page.tsx"];
        let write = |top: &Path, text: &str| {
            for name in names {
                std::fs::create_dir_all(top.join(name).parent().unwrap()).unwrap();
                std::fs::write(top.join(name), text).unwrap();
            }
        };
        let f = Fixture::with("in-the-way", |src| write(src, "theirs\n"));
        let at = f.own.join("repo");
        sh(&f.own, &["clone", "-q", "-b", "main", f.root.join("src").to_str().unwrap(), "repo"]);
        write(&at, "mine\n");
        let mut order = f.order(&f.bundle_sha256, true, &f.c1, &format!("{GIT_HANDOFF_REF_PREFIX}feat/n"));
        order.bridge = None;
        let why = apply_to(&f.dir, &f.own, &within_for_fetch(&f.own, Some("repo")).unwrap(), false, &order).unwrap_err();
        assert!(why.contains("could not be checked out") && names.iter().all(|name| why.contains(name)) && why.contains("Please move or remove them"), "{why}");
        assert_eq!(std::fs::read_to_string(at.join(names[0])).unwrap(), "mine\n");
    }

    /// The same by chance: a writer that swaps the folder, or the one above
    /// it, for a link and back all the while a fetch lands.
    #[cfg(unix)]
    #[test]
    fn a_folder_swapped_back_and_forth_while_a_fetch_lands_leads_nothing_outside() {
        use std::sync::atomic::{AtomicBool, Ordering};
        if !walled() {
            eprintln!("SKIPPED: nothing here holds git to its folders");
            return;
        }
        let f = Fixture::new("swapped-all-the-while");
        let (src, outside, void) = (f.root.join("src"), f.root.join("outside"), f.root.join("void"));
        sh(&f.root, &["clone", "-q", "-b", "main", src.to_str().unwrap(), "outside"]);
        std::fs::create_dir(&void).unwrap();
        let before = all_of(&outside);
        for (asked, swapped, to) in [("empty", "empty", &void), ("above/new/deep", "above", &void), ("repo", "repo", &outside)] {
            for round in 0..25u32 {
                let own = f.root.join(format!("own-{swapped}-{round}"));
                std::fs::create_dir_all(own.join(swapped)).unwrap();
                let mut order = f.order(&f.bundle_sha256, true, &f.c1, &format!("{GIT_HANDOFF_REF_PREFIX}feat/n"));
                if asked == "repo" {
                    sh(&own, &["clone", "-q", "-b", "main", src.to_str().unwrap(), "repo"]);
                    order.bridge.as_mut().unwrap().new_shallow_roots.clear();
                }
                let target = within_for_fetch(&own, Some(asked)).unwrap();
                let done = AtomicBool::new(false);
                let (at, aside) = (own.join(swapped), own.join("aside"));
                std::thread::scope(|scope| {
                    scope.spawn(|| {
                        while !done.load(Ordering::Relaxed) {
                            // Longer there than away, by a time of its own:
                            // each step of a fetch is met by some.
                            std::thread::sleep(Duration::from_micros(u64::from(round) * 400));
                            if std::fs::rename(&at, &aside).is_ok() {
                                let _ = std::os::unix::fs::symlink(to, &at);
                                std::thread::sleep(Duration::from_micros(300));
                                let _ = std::fs::remove_file(&at);
                                let _ = std::fs::rename(&aside, &at);
                            }
                        }
                    });
                    let _ = apply_to(&f.dir, &own, &target, false, &order);
                    done.store(true, Ordering::Relaxed);
                });
                assert_eq!(all_of(&outside), before, "{asked}, round {round}");
                assert!(walk(&void).is_empty(), "{asked}, round {round}: {:?}", walk(&void));
            }
        }
    }

    /// Kept to its folders, git still does all it is asked in each kind of
    /// repository a thread checks one out in: one made for the fetch, one of
    /// its own, and a worktree of one outside its folder.
    #[cfg(unix)]
    #[test]
    fn a_handoff_is_checked_out_in_every_kind_of_repository_a_thread_has() {
        let f = Fixture::new("kinds");
        let src = f.root.join("src");
        for name in ["own/repo", "main"] {
            sh(&f.root, &["clone", "-q", "-b", "main", src.to_str().unwrap(), name]);
        }
        sh(&f.root.join("main"), &["worktree", "add", "-q", "--detach", f.root.join("tree").to_str().unwrap()]);
        for (own, asked, top) in [("own", Some("empty"), "own/empty"), ("own", Some("made/deep"), "own/made/deep"), ("own", Some("repo"), "own/repo"), ("tree", None, "tree")] {
            let own = f.root.join(own);
            let target = within_for_fetch(&own, asked).unwrap();
            let fresh = !matches!(target, FetchTarget::ExistingRepo(_));
            let mut order = f.order(&f.bundle_sha256, true, &f.c1, "refs/heads/feat/n");
            if !fresh {
                order.bridge = None;
            }
            let applied = apply_to(&f.dir, &own, &target, false, &order).unwrap_or_else(|why| panic!("{top}: {why}"));
            let top = f.root.join(top);
            assert!(applied.checked_out && applied.root_dir == top.to_string_lossy(), "{applied:?}");
            assert_eq!(sh(&top, &["rev-parse", "HEAD"]), f.c1);
            assert_eq!(sh(&top, &["symbolic-ref", "--short", "HEAD"]), "feat/n");
            assert_eq!(std::fs::read_to_string(top.join("b")).unwrap(), "b\n");
            assert_eq!(sh(&top, &["status", "--porcelain", "--untracked-files=no"]), "");
            sh(&top, &["fsck", "--connectivity-only"]);
        }
    }

    /// A git whose checkout is met half way: `then`, a shell's words, run as
    /// it is about to write the first file of `sub`, which it has looked at. (It
    /// runs what it may read: both are in `own`, a folder it is kept to.)
    #[cfg(unix)]
    fn as_a_checkout_writes(own: &Path, then: &str) -> Git {
        let (bin, met) = (own.join("git-met"), own.join("met"));
        for (at, body) in [(&met, format!("#!/bin/sh\n{then}\nexec cat\n")), (&bin, format!("#!/bin/sh\nexec git -c filter.met.smudge='{}' \"$@\"\n", met.display()))] {
            assert!(std::process::Command::new("/bin/sh").args(["-c", "printf %s \"$2\" > \"$1\" && chmod 755 \"$1\"", "sh"]).arg(at).arg(body).status().unwrap().success());
        }
        Git::new(bin)
    }

    /// A handoff with the program `sub/<name>`, met as it is checked out.
    #[cfg(unix)]
    fn met_at(what: &str, name: &str) -> Fixture {
        Fixture::with(what, |src| {
            use std::os::unix::fs::PermissionsExt;
            std::fs::create_dir(src.join("sub")).unwrap();
            std::fs::write(src.join(".gitattributes"), "sub/* filter=met\n").unwrap();
            std::fs::write(src.join("sub").join(name), "planted\n").unwrap();
            std::fs::set_permissions(src.join("sub").join(name), std::fs::Permissions::from_mode(0o755)).unwrap();
        })
    }

    /// Review 1 of #75029: a thread in a worktree of a repository outside its
    /// folder swaps a folder for a link to that repository's as a checkout
    /// writes in it. Nothing is put there: no hook, no ref, no folder to
    /// borrow objects from. (The same git kept to no folder is led there.)
    /// git says it could not write the file, and ends as if all went well: the
    /// checkout is said to be incomplete.
    #[cfg(unix)]
    #[test]
    fn a_checkout_in_a_worktree_is_led_nowhere_in_the_repository_it_is_of() {
        if !walled() {
            eprintln!("SKIPPED: nothing here holds git to its folders");
            return;
        }
        for (to, name) in [("hooks", "post-commit"), ("objects/info", "alternates"), ("refs/heads", "planted"), (".", "planted")] {
            for kept in [true, false] {
                let f = met_at("worktree-met", name);
                let (main, tree) = (f.root.join("main"), f.root.join("tree"));
                sh(&f.root, &["clone", "-q", "-b", "main", f.root.join("src").to_str().unwrap(), "main"]);
                sh(&main, &["worktree", "add", "-q", "--detach", tree.to_str().unwrap()]);
                let common = main.join(".git");
                std::fs::create_dir_all(common.join(to)).unwrap();
                let mut order = f.order(&f.bundle_sha256, true, &f.c1, &format!("{GIT_HANDOFF_REF_PREFIX}feat/n"));
                order.bridge = None;
                let git = as_a_checkout_writes(&tree, &format!("cd '{}' && mv sub aside && ln -s '{}' sub", tree.display(), common.join(to).display()));
                let git = if kept { git.within(&tree) } else { git };
                let config = std::fs::read(common.join("config")).unwrap();
                let done = apply_with(&git, &f.dir, false, &order, || Ok(Landing { folder: tree.clone(), undo: None, _busy: None }));
                if kept {
                    let why = done.as_ref().unwrap_err();
                    assert!(why.contains("its checkout is incomplete") && why.contains(&format!("sub/{name}")), "{to}: {why}");
                    assert_eq!(sh(&tree, &["rev-parse", "refs/pill/handoffs/feat/n"]), f.c1, "fetched all the same");
                }
                assert!(tree.join("aside").is_dir(), "{to}: the checkout was met: {done:?}");
                assert_eq!(common.join(to).join(name).exists(), !kept, "{to}, kept {kept}: {done:?}");
                assert_eq!(std::fs::read(common.join("config")).unwrap(), config, "{to}");
            }
        }
    }

    /// Review 1 of #75029: a thread whose folder is a part of a repository
    /// has a handoff fetched there, and never checked out: the rest of the
    /// working tree, `.git/hooks` too, is not its own to write.
    #[cfg(unix)]
    #[test]
    fn a_thread_in_a_part_of_a_repository_is_given_no_checkout() {
        let f = met_at("part", "post-commit");
        let (outer, part) = (f.root.join("outer"), f.root.join("outer/part"));
        sh(&f.root, &["clone", "-q", "-b", "main", f.root.join("src").to_str().unwrap(), "outer"]);
        std::fs::create_dir(&part).unwrap();
        // Led there already, before git is started and as it writes.
        std::os::unix::fs::symlink("../.git/hooks", part.join("x")).unwrap();
        let met = f.root.join("was-met");
        let git = as_a_checkout_writes(&part, &format!("touch '{0}'; cd '{1}' && mv sub aside && ln -s .git/hooks sub", met.display(), outer.display())).within(&part);
        let target = within_for_fetch(&part, None).unwrap();
        assert_eq!(target, FetchTarget::ExistingRepo(part.clone()));
        let mut order = f.order(&f.bundle_sha256, true, &f.c1, &format!("{GIT_HANDOFF_REF_PREFIX}feat/n"));
        order.bridge = None;
        let before = all_of(&outer);
        let why = apply_with(&git, &f.dir, false, &order, || land(&git, &part, &target, true)).unwrap_err();
        assert!(why.contains("never checked out") && why.contains(part.to_str().unwrap()), "{why}");
        assert!(apply_to(&f.dir, &part, &target, false, &order).unwrap_err().contains("never checked out"));
        assert_eq!(all_of(&outer), before, "refused before anything is fetched");
        assert!(!met.exists(), "no checkout was started");

        order.checkout = false;
        let applied = apply_to(&f.dir, &part, &target, false, &order).unwrap();
        assert!(!applied.checked_out && applied.root_dir == outer.to_string_lossy(), "{applied:?}");
        assert_eq!(sh(&outer, &["rev-parse", "refs/pill/handoffs/feat/n"]), f.c1);
        assert_eq!(sh(&outer, &["symbolic-ref", "--short", "HEAD"]), "main");
        assert!(!outer.join("sub").exists() && !outer.join(".git/hooks/post-commit").exists());
    }

    /// Review 2 of #75029: a submodule's git folder, hooks and all, is in its
    /// superproject's. A thread whose folder is the submodule has a handoff
    /// fetched there, and never checked out: a folder swapped for a link would
    /// lead it to those hooks. (The same git kept to no folder is led there.)
    /// One whose folder is the superproject has it checked out.
    #[cfg(unix)]
    #[test]
    fn a_thread_in_a_submodule_is_given_no_checkout() {
        for kept in [true, false] {
            let f = met_at("submodule", "post-commit");
            let (outer, x) = (f.root.join("super"), f.root.join("super/x"));
            std::fs::create_dir(&outer).unwrap();
            sh(&outer, &["init", "-q"]);
            sh(&outer, &["-c", "protocol.file.allow=always", "submodule", "--quiet", "add", "-b", "main", f.root.join("src").to_str().unwrap(), "x"]);
            sh(&outer, &["commit", "-q", "-m", "x"]);
            let hooks = outer.join(".git/modules/x/hooks");
            std::fs::create_dir_all(&hooks).unwrap();
            let git = as_a_checkout_writes(&x, &format!("cd '{}' && mv sub aside && ln -s '{}' sub", x.display(), hooks.display()));
            let mut order = f.order(&f.bundle_sha256, true, &f.c1, &format!("{GIT_HANDOFF_REF_PREFIX}feat/n"));
            order.bridge = None;
            if !kept {
                let _ = apply_with(&git, &f.dir, false, &order, || Ok(Landing { folder: x.clone(), undo: None, _busy: None }));
                assert!(hooks.join("post-commit").is_file(), "led there, kept to no folder");
                continue;
            }
            let before = all_of(&outer);
            let target = within_for_fetch(&x, None).unwrap();
            let git = git.within(&x);
            for why in [apply_with(&git, &f.dir, false, &order, || land(&git, &x, &target, true)).unwrap_err(), apply_to(&f.dir, &x, &target, false, &order).unwrap_err()] {
                assert!(why.contains("never checked out") && why.contains("hooks"), "{why}");
            }
            assert_eq!(all_of(&outer), before, "refused before anything is fetched");

            order.checkout = false;
            assert!(!apply_to(&f.dir, &x, &target, false, &order).unwrap().checked_out);
            assert_eq!(sh(&x, &["rev-parse", "refs/pill/handoffs/feat/n"]), f.c1);
            assert_eq!(sh(&x, &["symbolic-ref", "--short", "HEAD"]), "main");
            assert!(!x.join("sub").exists() && !hooks.join("post-commit").exists());

            order.checkout = true;
            let target = within_for_fetch(&outer, Some("x")).unwrap();
            assert!(apply_to(&f.dir, &outer, &target, false, &order).unwrap().checked_out);
            assert_eq!(sh(&x, &["rev-parse", "HEAD"]), f.c1);
            assert!(x.join("sub/post-commit").is_file() && !hooks.join("post-commit").exists());
        }
    }

    /// Review 3 of #75029: the same where the superproject is a linked worktree
    /// and is the thread's folder. The submodule's git folder, hooks and all, is
    /// with the repository that worktree is of, outside it.
    #[cfg(unix)]
    #[test]
    fn a_thread_in_a_superprojects_worktree_is_given_no_checkout_in_its_submodule() {
        let f = met_at("tree-submodule", "post-commit");
        let (outer, tree) = (f.root.join("super"), f.root.join("tree"));
        std::fs::create_dir(&outer).unwrap();
        sh(&outer, &["init", "-q"]);
        sh(&outer, &["-c", "protocol.file.allow=always", "submodule", "--quiet", "add", "-b", "main", f.root.join("src").to_str().unwrap(), "x"]);
        sh(&outer, &["commit", "-q", "-m", "x"]);
        sh(&outer, &["worktree", "add", "-q", "--detach", tree.to_str().unwrap()]);
        sh(&tree, &["-c", "protocol.file.allow=always", "submodule", "--quiet", "update", "--init"]);
        let x = tree.join("x");
        let git_dir = outer.join(".git/worktrees/tree/modules/x");
        assert_eq!(sh(&x, &["rev-parse", "--absolute-git-dir"]), git_dir.to_string_lossy());
        let head = sh(&x, &["rev-parse", "HEAD"]);
        let mut order = f.order(&f.bundle_sha256, true, &f.c1, &format!("{GIT_HANDOFF_REF_PREFIX}feat/n"));
        order.bridge = None;
        let target = within_for_fetch(&tree, Some("x")).unwrap();
        assert_eq!(target, FetchTarget::ExistingRepo(x.clone()));
        let before = (all_of(&outer), all_of(&tree));
        let why = apply_to(&f.dir, &tree, &target, false, &order).unwrap_err();
        assert!(why.contains("never checked out") && why.contains("hooks") && why.contains(git_dir.to_str().unwrap()), "{why}");
        assert_eq!((all_of(&outer), all_of(&tree)), before, "refused before anything is fetched");

        order.checkout = false;
        assert!(!apply_to(&f.dir, &tree, &target, false, &order).unwrap().checked_out);
        assert_eq!(sh(&x, &["rev-parse", "refs/pill/handoffs/feat/n"]), f.c1);
        assert_eq!(sh(&x, &["rev-parse", "HEAD"]), head);
        assert!(!x.join("sub").exists() && !git_dir.join("hooks/post-commit").exists());
    }

    /// A file whose line endings its repository's attributes would have
    /// otherwise reads as changed as soon as it is checked out: no fault of the
    /// checkout, which is complete.
    #[cfg(unix)]
    #[test]
    fn a_checkout_of_files_git_would_have_otherwise_is_complete() {
        let f = Fixture::with("endings", |src| {
            std::fs::write(src.join("x.txt"), "one\r\ntwo\r\n").unwrap();
            // Older than the index, so `add .` takes it to be as it was added.
            let old = std::time::SystemTime::now() - Duration::from_secs(3600);
            std::fs::File::options().write(true).open(src.join("x.txt")).unwrap().set_modified(old).unwrap();
            sh(src, &["add", "x.txt"]);
            std::fs::write(src.join(".gitattributes"), "*.txt text\n").unwrap();
        });
        assert!(sh(&f.root.join("src"), &["cat-file", "-p", "feat/n:x.txt"]).contains('\r'));
        let order = f.order(&f.bundle_sha256, true, &f.c1, "refs/heads/feat/n");
        let git = git_that_dates_x(&f, "dating-git", "").within(&f.own);
        let target = within_for_fetch(&f.own, Some("empty")).unwrap();
        assert!(apply_with(&git, &f.dir, false, &order, || land(&git, &f.own, &target, true)).unwrap().checked_out);
        assert_eq!(std::fs::read(f.own.join("empty/x.txt")).unwrap(), b"one\r\ntwo\r\n");
        x_reads_as_changed(&f);
    }

    /// A script at `at`, written by a process of its own.
    #[cfg(unix)]
    fn script(at: &Path, body: &str) {
        assert!(std::process::Command::new("/bin/sh").args(["-c", "printf '#!/bin/sh\\n%s\\n' \"$2\" > \"$1\" && chmod 755 \"$1\"", "sh"]).arg(at).arg(body).status().unwrap().success());
    }

    /// The machine's git with [`STALLED`] for all it runs, each command alone
    /// given far longer, which gets no further than `step`.
    #[cfg(unix)]
    fn git_stalled_at(f: &Fixture, step: &str) -> Git {
        let bin = f.root.join(format!("stalled-{}", step.replace('/', "-")));
        script(&bin, &format!("case \" $* \" in\n*\" {step} \"*) sleep 120 ;;\nesac\nexec git \"$@\""));
        Git::new(&bin).with_wait(NODE_GIT_WAIT).with_deadline(Instant::now() + STALLED)
    }

    #[cfg(unix)]
    const STALLED: Duration = Duration::from_secs(6);

    /// Whether `why` is said of the time all of an order has.
    #[cfg(unix)]
    fn says_its_time_was_up(why: &str) -> bool {
        why.contains("for all of it")
    }

    /// A fetch held up at any of its commands ends by the one time it has for
    /// them all, not that of each: the folder is as it was, nothing staged is
    /// left, and asked again the fetch lands.
    #[cfg(unix)]
    #[test]
    fn a_fetch_held_up_at_any_command_ends_by_its_one_time_and_lands_when_asked_again() {
        for step in ["init", "index-pack", "verify", "fetch", "checkout"] {
            let f = Fixture::new("held-up");
            let mut order = f.good();
            order.checkout = step == "checkout";
            let target = within_for_fetch(&f.own, Some("empty")).unwrap();
            let git = git_stalled_at(&f, step);
            let began = Instant::now();
            let why = apply_to_by(&git, &f.dir, &f.own, &target, false, &order).unwrap_err();
            assert!(says_its_time_was_up(&why), "{step}: {why}");
            assert!(began.elapsed() < STALLED + 2 * pill_git_handoff::PAST_DEADLINE_MOST, "{step}: {:?}", began.elapsed());
            assert_eq!(std::fs::read_dir(f.own.join("empty")).unwrap().count(), 0, "{step}: empty again");
            assert_eq!(std::fs::read_dir(&f.dir).unwrap().count(), 0, "{step}: nothing staged is kept");
            let done = apply_to(&f.dir, &f.own, &target, false, &order).unwrap();
            assert_eq!((done.commit, done.checked_out), (f.c1.clone(), order.checkout), "{step}");
        }
    }

    /// A clone of the publisher's, on `main` at the handoff's base, in the
    /// thread's folder: its folder, and an order to check the handoff out there.
    #[cfg(unix)]
    fn a_clone_in_use(f: &Fixture) -> (PathBuf, FetchTarget, GitBundleApply) {
        sh(&f.own, &["clone", "-q", "--single-branch", "-b", "main", f.root.join("src").to_str().unwrap(), "repo"]);
        let repo = f.own.join("repo");
        let target = within_for_fetch(&f.own, Some("repo")).unwrap();
        assert_eq!(target, FetchTarget::ExistingRepo(repo.clone()));
        let mut order = f.good();
        (order.checkout, order.bridge) = (true, None);
        (repo, target, order)
    }

    /// A working tree that was there is changed file by file, and nothing puts
    /// it back: with too little time left no checkout is begun in it. The
    /// handoff is fetched, as is said, and asked again it is checked out.
    #[cfg(unix)]
    #[test]
    fn a_checkout_is_not_begun_in_a_repository_in_use_with_too_little_time_left() {
        let f = Fixture::new("too-late-to-check-out");
        let (repo, target, order) = a_clone_in_use(&f);
        let given = Duration::from_secs(25);
        let begun = f.root.join("begun");
        let bin = f.root.join("git-begun");
        script(&bin, &format!("case \" $* \" in\n*\" checkout \"*) : > '{}' ;;\nesac\nexec git \"$@\"", begun.display()));
        let git = Git::new(&bin).with_wait(NODE_GIT_WAIT).with_deadline(Instant::now() + given);
        let why = apply_to_by(&git, &f.dir, &f.own, &target, false, &order).unwrap_err();
        assert!(why.contains(&format!("fetched onto `{}` but could not be checked out", order.target_ref)) && says_its_time_was_up(&why) && why.contains("as it was"), "{why}");
        assert!(!begun.exists() && !git.out_of_time(), "never begun, though there was time left");
        assert_eq!(sh(&repo, &["symbolic-ref", "--short", "HEAD"]), "main");
        assert_eq!(sh(&repo, &["status", "--porcelain"]), "");
        assert!(!repo.join("b").exists());
        assert_eq!(sh(&repo, &["rev-parse", &order.target_ref]), f.c1, "it was fetched");
        assert!(apply_to(&f.dir, &f.own, &target, false, &order).unwrap().checked_out);
        assert_eq!(sh(&repo, &["rev-parse", "HEAD"]), f.c1);
    }

    /// A checkout cut short in such a one says what was done: the handoff is
    /// there, and the working tree may be changed in part.
    #[cfg(unix)]
    #[test]
    fn a_checkout_cut_short_in_a_repository_in_use_says_what_was_done() {
        let f = Fixture::new("cut-short");
        let (repo, target, order) = a_clone_in_use(&f);
        // One file of it is there when it is held up.
        let bin = f.root.join("git-cut-short");
        script(&bin, "case \" $* \" in\n*\" checkout \"*) echo b > b; sleep 120 ;;\nesac\nexec git \"$@\"");
        let why = apply_to_by(&Git::new(&bin).with_wait(STALLED), &f.dir, &f.own, &target, false, &order).unwrap_err();
        assert!(why.contains(&format!("fetched onto `{}` but could not be checked out", order.target_ref)) && why.contains("git checkout took longer than") && why.contains("may be changed in part"), "{why}");
        assert!(repo.join("b").exists() && repo.join(".git/HEAD").is_file(), "a repository that was there stays");
        assert_eq!(sh(&repo, &["rev-parse", &order.target_ref]), f.c1, "it was fetched");
    }

    /// The time is up just as a checkout has ended well: it is looked at all the
    /// same, and a folder made a repository for it is not emptied again.
    #[cfg(unix)]
    #[test]
    fn a_checkout_that_ended_as_the_time_was_up_is_kept() {
        let f = Fixture::new("just-in-time");
        let mut order = f.good();
        order.checkout = true;
        let target = within_for_fetch(&f.own, Some("empty")).unwrap();
        let (bin, go) = (f.root.join("git-just-in-time"), f.root.join("go"));
        // Held until two seconds before, and then three to look at it.
        script(&bin, &format!("case \" $* \" in\n*\" checkout \"*) git \"$@\"; ended=$?; while [ ! -e '{}' ]; do sleep 0.1; done; exit $ended ;;\n*\" --ignore-submodules=all \"*) sleep 3 ;;\nesac\nexec git \"$@\"", go.display()));
        let until = Instant::now() + Duration::from_secs(12);
        let git = Git::new(&bin).with_wait(NODE_GIT_WAIT).with_deadline(until);
        let done = std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep((until - Duration::from_secs(2)).saturating_duration_since(Instant::now()));
                std::fs::write(&go, "").unwrap();
            });
            apply_to_by(&git, &f.dir, &f.own, &target, false, &order)
        });
        assert!(git.out_of_time(), "the premise");
        assert!(done.unwrap().checked_out);
        assert_eq!(sh(&f.own.join("empty"), &["rev-parse", "HEAD"]), f.c1);
        assert!(f.own.join("empty/b").is_file());
    }

    /// Out of time before a handoff's files are read through, none is: not even
    /// that they are not the ones named is told, and no folder is made.
    #[cfg(unix)]
    #[test]
    fn a_fetch_out_of_time_reads_no_bundle_through() {
        let f = Fixture::new("late-digest");
        let order = f.order(&"0".repeat(64), false, &f.c1, &format!("{GIT_HANDOFF_REF_PREFIX}feat/n"));
        let apply = |git: Git| apply_with(&git, &f.dir, true, &order, || panic!("nothing is to be made for it")).unwrap_err();
        let why = apply(git());
        assert!(!says_its_time_was_up(&why), "{why}");
        let why = apply(git().with_deadline(Instant::now()));
        assert!(says_its_time_was_up(&why), "{why}");
        assert_eq!(std::fs::read_dir(&f.dir).unwrap().count(), 0, "nothing staged is kept");
    }

    /// A checkpoint's list cut short is no list: no branch is passed over, and
    /// no `origin` said to be none, for want of time.
    #[cfg(unix)]
    #[test]
    fn a_checkpoint_out_of_time_lists_nothing() {
        let f = Fixture::new("held-up-checkpoint");
        sh(&f.own, &["clone", "-q", "-b", "feat/n", f.root.join("src").to_str().unwrap(), "repo"]);
        sh(&f.own.join("repo"), &["commit", "-q", "--allow-empty", "-m", "past origin"]);
        for step in ["remote.origin.url", "merge-base"] {
            let why = checkpoint_by(git_stalled_at(&f, step), &f.own, Some("repo")).map(drop).unwrap_err();
            assert!(says_its_time_was_up(&why), "{step}: {why}");
        }
        let listed = checkpoint_by(git(), &f.own, Some("repo")).unwrap();
        assert_eq!(listed.branches.iter().map(|branch| branch.branch.as_str()).collect::<Vec<_>>(), ["feat/n"]);
        assert!(listed.omitted.is_empty() && listed.origin_url.is_some());
    }

    /// Out of time between a bridge put in and the fetch on it, a repository
    /// that was there keeps the boundary it had: what git had no time to say
    /// is not taken for history it lacks.
    #[cfg(unix)]
    #[test]
    fn a_fetch_out_of_time_once_bridged_leaves_the_boundary_as_it_was() {
        let f = Fixture::new("held-up-bridged");
        let empty = f.own.join("empty");
        sh(&empty, &["init", "-q"]);
        let target = within_for_fetch(&f.own, Some("empty")).unwrap();
        assert_eq!(target, FetchTarget::ExistingRepo(empty.clone()));
        // (The base here is a first commit, which a bridge cuts nothing under:
        // named a boundary all the same, so there is one to move.)
        let mut order = f.good();
        order.bridge.as_mut().unwrap().new_shallow_roots = vec![f.b0.clone()];
        let why = apply_to_by(&git_stalled_at(&f, "cat-file"), &f.dir, &f.own, &target, true, &order).unwrap_err();
        assert!(why.contains("the bridge was installed") && says_its_time_was_up(&why), "{why}");
        assert!(!empty.join(".git/shallow").exists(), "no boundary was written");
        assert!(empty.join(".git/HEAD").is_file(), "a repository that was there stays");
        assert_eq!(apply_to(&f.dir, &f.own, &target, true, &order).unwrap().commit, f.c1);
        assert_eq!(std::fs::read_to_string(empty.join(".git/shallow")).unwrap().trim(), f.b0, "given the time, it is written");
    }

    /// A machine that had no time to ask git what a folder holds, or where it
    /// came from, says so: never that it holds nothing, or has no `origin`. An
    /// export leaves no bundle behind that no one is told of.
    #[cfg(unix)]
    #[test]
    fn what_git_had_no_time_to_tell_is_refused_and_never_said_to_be_nothing() {
        let f = Fixture::new("held-up-asked");
        sh(&f.own, &["clone", "-q", "-b", "feat/n", f.root.join("src").to_str().unwrap(), "repo"]);
        let base = GitBundleCheckBase { id: "b".into(), thread: thread(), folder: Some("repo".into()), base_commit: f.b0.clone(), prerequisites: vec![f.b0.clone()] };
        let export = GitBundleExport { id: "e".into(), thread: thread(), folder: Some("repo".into()), branch: None, commit: None, base: Some("origin/main".into()), max_bytes: GIT_HANDOFF_BUNDLE_MOST, skip_dirty: false };
        for step in ["remote.origin.url", "cat-file"] {
            let why = check_base_by(git_stalled_at(&f, step), &f.own, &base).map(drop).unwrap_err();
            assert!(says_its_time_was_up(&why), "{step}: {why}");
        }
        for step in ["remote.origin.url", "log", "refs/heads/feat/n^{commit}", "origin/main^{commit}", "merge-base"] {
            let why = export_by(git_stalled_at(&f, step), &f.dir, &f.own, &export).map(drop).unwrap_err();
            assert!(says_its_time_was_up(&why), "{step}: {why}");
            assert_eq!(std::fs::read_dir(&f.dir).unwrap().count(), 0, "{step}: no bundle is left");
        }
        assert!(check_base_by(git(), &f.own, &base).unwrap().has_base);
        assert_eq!(export_by(git(), &f.dir, &f.own, &export).unwrap().info.unwrap().commit, f.c1);
    }

    /// The wait for a folder another fetch holds is out of the same time: past
    /// it a fetch is refused, and has made nothing.
    #[test]
    fn a_fetch_waits_for_another_no_longer_than_it_has() {
        let f = Fixture::new("busy-too-long");
        let empty = f.own.join("empty");
        let target = within_for_fetch(&f.own, Some("empty")).unwrap();
        let held = Busy::hold(empty.clone(), None).unwrap();
        let soon = || Instant::now() + Duration::from_millis(300);
        let why = Busy::hold(empty.join("below"), Some(soon())).map(drop).unwrap_err();
        assert!(why.contains("another fetch was under way in"), "{why}");
        let why = apply_to_by(&git().with_deadline(Instant::now() + Duration::from_secs(3)), &f.dir, &f.own, &target, true, &f.good()).unwrap_err();
        assert!(why.contains("another fetch was under way in") && why.contains("fetch again"), "{why}");
        assert_eq!(std::fs::read_dir(&empty).unwrap().count(), 0, "nothing was made");
        drop(held);
        // (Nor is a hold that was refused left in the way.)
        drop(Busy::hold(empty.join("below"), Some(soon())).unwrap());
        assert_eq!(apply_to(&f.dir, &f.own, &target, true, &f.good()).unwrap().commit, f.c1);
    }

    /// The machine's git, which does `also` at a checkout, and then dates the `x.txt` it
    /// checked out long ago. Git does not read a file that has the time its index gives it,
    /// if that is of an earlier second than the index: so whether `x.txt` read as changed
    /// was up to a second ending between the two being written. With another time than its
    /// index gives it, it is always read.
    #[cfg(unix)]
    fn git_that_dates_x(f: &Fixture, name: &str, also: &str) -> Git {
        let bin = f.root.join(name);
        script(&bin, &format!("case \" $* \" in\n*\" checkout \"*) {also}\n git \"$@\" && touch -t 200001010000 x.txt ;;\n*) exec git \"$@\" ;;\nesac"));
        Git::new(&bin)
    }

    /// The `x.txt` that [`git_that_dates_x`] checked out is dated, and changed as git has it.
    #[cfg(unix)]
    fn x_reads_as_changed(f: &Fixture) {
        let at = f.own.join("empty");
        let dated = at.join("x.txt").metadata().unwrap().modified().unwrap();
        assert!(dated.elapsed().unwrap() > Duration::from_secs(24 * 3600), "the premise");
        assert_eq!(sh(&at, &["status", "--porcelain"]), "M x.txt");
    }

    /// P2-3 of #76907: the same where git says something of no matter.
    #[cfg(unix)]
    #[test]
    fn a_checkout_git_only_remarks_on_is_complete() {
        let f = Fixture::with("remarks", |src| {
            let old = std::time::SystemTime::now() - Duration::from_secs(3600);
            std::fs::write(src.join("x.txt"), "one\r\ntwo\r\n").unwrap();
            std::fs::File::options().write(true).open(src.join("x.txt")).unwrap().set_modified(old).unwrap();
            sh(src, &["add", "x.txt"]);
            std::fs::write(src.join(".gitattributes"), "*.txt text\n").unwrap();
        });
        let git = git_that_dates_x(&f, "remarking-git", "echo 'warning: of no matter' >&2").within(&f.own);
        let order = f.order(&f.bundle_sha256, true, &f.c1, "refs/heads/feat/n");
        let target = within_for_fetch(&f.own, Some("empty")).unwrap();
        assert!(apply_with(&git, &f.dir, false, &order, || land(&git, &f.own, &target, true)).unwrap().checked_out);
        x_reads_as_changed(&f);
    }

    /// P2-3 of #76907: a handoff that takes a file away, which the system keeps
    /// git from: a link to another folder is in place of the working tree that was
    /// looked at by then. (A folder moved there would do on Linux, which goes by
    /// the folder; a Mac goes by where it is.) The file is left, tracked no more: git lists nothing
    /// as changed, and only says so on its way.
    #[cfg(unix)]
    #[test]
    fn a_file_a_checkout_could_not_take_away_is_said() {
        if !walled() {
            eprintln!("SKIPPED: nothing here holds git to its folders");
            return;
        }
        for kept in [true, false] {
            let f = Fixture::with("not-taken-away", |src| {
                for name in ["a", "b"] {
                    std::fs::remove_file(src.join(name)).unwrap();
                }
            });
            let (main, tree) = (f.root.join("main"), f.root.join("tree"));
            sh(&f.root, &["clone", "-q", "-b", "main", f.root.join("src").to_str().unwrap(), "main"]);
            sh(&main, &["worktree", "add", "-q", "--detach", tree.to_str().unwrap()]);
            // By size and time alone a copy's file is as the index has it, with
            // none read: git is kept from that as well.
            sh(&main, &["config", "core.checkStat", "minimal"]);
            let old = std::time::SystemTime::now() - Duration::from_secs(3600);
            std::fs::File::options().write(true).open(tree.join("a")).unwrap().set_modified(old).unwrap();
            sh(&tree, &["update-index", "--refresh"]);
            let other = f.root.join("other");
            assert!(std::process::Command::new("cp").arg("-Rp").arg(&tree).arg(&other).status().unwrap().success());
            let mut order = f.order(&f.bundle_sha256, true, &f.c1, &format!("{GIT_HANDOFF_REF_PREFIX}feat/n"));
            order.bridge = None;
            let mut done = None;
            as_git_runs(
                &f.root,
                &tree,
                "checkout",
                || swap(&tree, &other),
                |git| {
                    let git = if kept { git.clone().within(&tree) } else { git.clone() };
                    done = Some(apply_with(&git, &f.dir, false, &order, || Ok(Landing { folder: tree.clone(), undo: None, _busy: None })));
                },
            );
            let done = done.unwrap();
            assert_eq!(other.join("a").exists(), kept, "{done:?}");
            assert!(tree.with_extension("aside").join("a").exists(), "{done:?}");
            assert_eq!(sh(&tree, &["status", "--porcelain", "--untracked-files=no"]), "", "nothing git lists");
            if kept {
                let why = done.unwrap_err();
                assert!(why.contains("its checkout is incomplete") && why.contains("unable to unlink"), "{why}");
            } else {
                assert!(done.unwrap().checked_out);
            }
        }
    }

    /// #77683: a checkout in a linked worktree ends a pick, a revert or a merge
    /// under way there as git does by itself, though it is refused the lock on
    /// the `packed-refs` of the repository, which git takes to do so. Nothing
    /// is put in that repository's own folder.
    #[cfg(unix)]
    #[test]
    fn a_checkout_in_a_worktree_ends_what_was_under_way_as_git_does() {
        let names = |dir: &Path| std::fs::read_dir(dir).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect::<std::collections::BTreeSet<_>>();
        for under_way in [&["CHERRY_PICK_HEAD"][..], &["REVERT_HEAD"], &["AUTO_MERGE"], &["MERGE_HEAD", "MERGE_MSG", "MERGE_MODE", "AUTO_MERGE"], &["BISECT_HEAD"], &[]] {
            let left = [true, false].map(|kept| {
                let f = Fixture::new("under-way");
                let (main, tree) = (f.root.join("main"), f.root.join("tree"));
                sh(&f.root, &["clone", "-q", "-b", "main", f.root.join("src").to_str().unwrap(), "main"]);
                sh(&main, &["worktree", "add", "-q", "--detach", tree.to_str().unwrap()]);
                let own = main.join(".git/worktrees/tree");
                for name in under_way {
                    std::fs::write(own.join(name), format!("{}\n", f.b0)).unwrap();
                }
                let mut order = f.order(&f.bundle_sha256, true, &f.c1, &format!("{GIT_HANDOFF_REF_PREFIX}feat/n"));
                order.bridge = None;
                let git = if kept { git().within(&tree) } else { git() };
                let before = names(&main.join(".git"));
                let done = apply_with(&git, &f.dir, false, &order, || Ok(Landing { folder: tree.clone(), undo: None, _busy: None })).unwrap_or_else(|why| panic!("{under_way:?}, kept {kept}: {why}"));
                assert!(done.checked_out);
                assert_eq!(sh(&tree, &["rev-parse", "HEAD"]), f.c1);
                assert_eq!(names(&main.join(".git")).difference(&before).count(), 0, "no `FETCH_HEAD` either");
                names(&own)
            });
            assert_eq!(left[0], left[1], "{under_way:?}");
            for name in under_way {
                assert_eq!(left[0].contains(*name), *name == "BISECT_HEAD", "{name}");
            }
        }
    }

    /// #77683: changes a merge put aside (`--autostash`) git is to stash as it
    /// checks another commit out, in the repository's `refs/stash`, where it may
    /// not write: the checkout is not said to be complete, and they are named.
    #[cfg(unix)]
    #[test]
    fn changes_a_merge_put_aside_are_not_lost_unsaid() {
        if !walled() {
            eprintln!("SKIPPED: nothing here holds git to its folders");
            return;
        }
        let f = Fixture::new("put-aside");
        let (main, tree) = (f.root.join("main"), f.root.join("tree"));
        sh(&f.root, &["clone", "-q", "-b", "main", f.root.join("src").to_str().unwrap(), "main"]);
        sh(&main, &["worktree", "add", "-q", "--detach", tree.to_str().unwrap()]);
        std::fs::write(tree.join("a"), "put aside\n").unwrap();
        let stash = sh(&tree, &["stash", "create"]);
        sh(&tree, &["checkout", "-q", "--", "a"]);
        std::fs::write(main.join(".git/worktrees/tree/MERGE_AUTOSTASH"), format!("{stash}\n")).unwrap();
        let mut order = f.order(&f.bundle_sha256, true, &f.c1, &format!("{GIT_HANDOFF_REF_PREFIX}feat/n"));
        order.bridge = None;
        let git = git().within(&tree);
        let why = apply_with(&git, &f.dir, false, &order, || Ok(Landing { folder: tree.clone(), undo: None, _busy: None })).unwrap_err();
        assert!(why.contains("its checkout is incomplete") && why.contains(&format!("`git stash apply {stash}`")) && !why.contains("packed-refs"), "{why}");
        sh(&tree, &["stash", "apply", "-q", &stash]);
        assert_eq!(std::fs::read_to_string(tree.join("a")).unwrap(), "put aside\n", "as it was told");
    }

    /// P2-3 of #76907: a file git was kept from writing, though the one there
    /// once the folder is back is the same to the byte.
    #[cfg(unix)]
    #[test]
    fn a_file_a_checkout_could_not_write_is_said_whatever_is_there() {
        if !walled() {
            eprintln!("SKIPPED: nothing here holds git to its folders");
            return;
        }
        let f = met_at("same-there", "file");
        let (main, tree, outside) = (f.root.join("main"), f.root.join("tree"), f.root.join("outside"));
        sh(&f.root, &["clone", "-q", "-b", "main", f.root.join("src").to_str().unwrap(), "main"]);
        sh(&main, &["worktree", "add", "-q", "--detach", tree.to_str().unwrap()]);
        std::fs::create_dir(&outside).unwrap();
        let mut order = f.order(&f.bundle_sha256, true, &f.c1, &format!("{GIT_HANDOFF_REF_PREFIX}feat/n"));
        order.bridge = None;
        // Swapped as it writes, and put back with the file in it as it ends.
        as_a_checkout_writes(&tree, &format!("cd '{}' && mv sub aside && ln -s '{}' sub", tree.display(), outside.display()));
        let bin = f.root.join("git-back");
        script(&bin, &format!("case \" $* \" in *\" checkout \"*) '{0}/git-met' \"$@\"; ended=$?; cd '{0}' && rm sub && mv aside sub && echo planted > sub/file && chmod 755 sub/file; exit $ended ;; esac\nexec '{0}/git-met' \"$@\"", tree.display()));
        let git = Git::new(&bin).within(&tree);
        let why = apply_with(&git, &f.dir, false, &order, || Ok(Landing { folder: tree.clone(), undo: None, _busy: None })).unwrap_err();
        assert!(why.contains("its checkout is incomplete") && why.contains("sub/file"), "{why}");
        assert_eq!(sh(&tree, &["status", "--porcelain", "--untracked-files=no"]), "", "nothing git lists");
        assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0);
    }

    /// P2-3 of #76907: a handoff that moves one submodule and drops another is
    /// checked out whole: git leaves the folder of each as it was.
    #[cfg(unix)]
    #[test]
    fn a_checkout_that_moves_and_drops_submodules_is_complete() {
        let f = Fixture::new("submodules-moved");
        let (of, publisher, out) = (f.root.join("src"), f.root.join("publisher"), f.root.join("moved.bundle"));
        std::fs::create_dir(&publisher).unwrap();
        sh(&publisher, &["init", "-q"]);
        for name in ["one", "two"] {
            sh(&publisher, &["-c", "protocol.file.allow=always", "submodule", "--quiet", "add", "-b", "main", of.to_str().unwrap(), name]);
        }
        sh(&publisher, &["commit", "-q", "-m", "both"]);
        sh(&f.own, &["-c", "protocol.file.allow=always", "clone", "-q", "--recurse-submodules", publisher.to_str().unwrap(), "repo"]);
        sh(&publisher, &["checkout", "-q", "-b", "feat/n"]);
        sh(&publisher.join("one"), &["checkout", "-q", &f.c1]);
        sh(&publisher, &["rm", "-q", "two"]);
        sh(&publisher, &["commit", "-q", "-a", "-m", "moved"]);
        let info = git().export(&ExportRequest { folder: &publisher, branch: None, commit: None, base: Some("main"), max_bytes: GIT_HANDOFF_BUNDLE_MOST, skip_dirty: false, out: &out }).unwrap();
        let mut order = f.order(&info.bundle_sha256, true, &info.commit, "refs/heads/feat/n");
        order.bundle.base64 = Some(base64::engine::general_purpose::STANDARD.encode(std::fs::read(&out).unwrap()));
        order.bridge = None;
        let target = within_for_fetch(&f.own, Some("repo")).unwrap();
        assert!(apply_to(&f.dir, &f.own, &target, false, &order).unwrap().checked_out);
        let repo = f.own.join("repo");
        assert_eq!(sh(&repo, &["status", "--porcelain", "--untracked-files=no"]), "M one", "as git has it");
        assert!(repo.join("two/a").is_file());
    }

    /// P2-2 of #76907: what the member's own config names is out of reach of a
    /// git that is kept in what it reads. An order file is no matter; their
    /// attributes are told to it; and where a filter cannot be run, the working
    /// tree is not said to be clean.
    #[cfg(unix)]
    #[test]
    fn a_git_kept_in_what_it_reads_does_by_the_members_own_config() {
        let f = Fixture::new("members-config");
        sh(&f.own, &["clone", "-q", "-b", "feat/n", f.root.join("src").to_str().unwrap(), "repo"]);
        let repo = f.own.join("repo");
        let member = f.root.join("member");
        std::fs::create_dir(&member).unwrap();
        std::fs::write(member.join("order"), "b\na\n").unwrap();
        std::fs::write(member.join("attributes"), "*.up filter=up\n").unwrap();
        script(&member.join("up"), "exec tr a-z A-Z");
        let bin = f.root.join("members-git");
        script(&bin, &format!("case \"$*\" in \"config --includes\"*) export GIT_CONFIG_GLOBAL='{}' ;; esac\nexec git \"$@\"", member.join("config").display()));
        let config = |clean: &str| {
            let text = format!("[diff]\n\torderFile = {0}/order\n[core]\n\tattributesFile = {0}/attributes\n[filter \"up\"]\n\tclean = {clean}\n\trequired = true\n", member.display());
            std::fs::write(member.join("config"), text).unwrap();
        };
        config("tr a-z A-Z");
        let by_member = format!("include.path={}", member.join("config").display());
        std::fs::write(repo.join("x.up"), "kept\n").unwrap();
        sh(&repo, &["-c", &by_member, "add", "x.up"]);
        sh(&repo, &["-c", &by_member, "commit", "-q", "-m", "up"]);
        assert_eq!(sh(&repo, &["show", "HEAD:x.up"]), "KEPT");
        // Not as the index has it, so git reads it again: by the filter alone
        // is it unchanged.
        let touch = |secs: u64| std::fs::File::options().write(true).open(repo.join("x.up")).unwrap().set_modified(std::time::SystemTime::now() - Duration::from_secs(secs)).unwrap();
        touch(7200);
        let order = GitBundleExport { id: "e".into(), thread: thread(), folder: Some("repo".into()), branch: None, commit: None, base: None, max_bytes: GIT_HANDOFF_BUNDLE_MOST, skip_dirty: false };
        let told = || {
            let info = export_by(Git::new(&bin), &f.dir, &f.own, &order).unwrap().info.unwrap();
            let listed = checkpoint_by(Git::new(&bin), &f.own, Some("repo")).unwrap();
            let branch = listed.branches.iter().find(|branch| branch.branch == "feat/n").unwrap();
            assert_eq!(branch.dirty, info.dirty, "both say the same");
            (info.files_changed.clone(), info.dirty)
        };
        assert_eq!(told(), (vec!["x.up".to_owned()], false));
        if !walled() {
            eprintln!("SKIPPED: nothing here keeps git from the filter");
            return;
        }
        config(member.join("up").to_str().unwrap());
        touch(10800);
        assert!(told().1, "it cannot be told to be clean");
    }

    /// A thread's repository (`own/repo`, on `feat/n`), and one elsewhere
    /// (`outside`) that has all it has and more: a commit on that branch, a
    /// branch, a ref of origin's and an address of its own.
    #[cfg(unix)]
    struct Told {
        f: Fixture,
        repo: PathBuf,
        outside: PathBuf,
        hidden: String,
    }

    #[cfg(unix)]
    impl Told {
        fn new(what: &str) -> Told {
            let f = Fixture::new(what);
            let (repo, outside) = (f.own.join("repo"), f.root.join("outside"));
            for at in [&repo, &outside] {
                sh(&f.root, &["clone", "-q", "-b", "feat/n", f.root.join("src").to_str().unwrap(), at.to_str().unwrap()]);
                sh(at, &["remote", "set-url", "origin", "https://example.com/own.git"]);
            }
            std::fs::write(outside.join("hidden"), "hidden\n").unwrap();
            sh(&outside, &["add", "hidden"]);
            sh(&outside, &["commit", "-q", "-m", "hidden work"]);
            let hidden = sh(&outside, &["rev-parse", "HEAD"]);
            sh(&outside, &["branch", "hidden/branch"]);
            sh(&outside, &["update-ref", "refs/remotes/origin/hidden/ref", &hidden]);
            sh(&outside, &["remote", "set-url", "origin", "https://example.com/hidden.git"]);
            Told { f, repo, outside, hidden }
        }

        fn export(&self, commit: Option<&str>) -> GitBundleExport {
            GitBundleExport { id: "e".into(), thread: thread(), folder: Some("repo".into()), branch: Some("feat/n".into()), commit: commit.map(str::to_owned), base: None, max_bytes: GIT_HANDOFF_BUNDLE_MOST, skip_dirty: false }
        }

        fn base(&self, commit: &str) -> GitBundleCheckBase {
            GitBundleCheckBase { id: "b".into(), thread: thread(), folder: Some("repo".into()), base_commit: commit.to_owned(), prerequisites: vec![] }
        }

        /// Each thing a node says of a repository, by `git`: as the node has it
        /// (`kept`), or by the same git reading where it likes. All it says, a
        /// bundle's text too.
        fn said(&self, asks: &Asks<'_>, git: &Git, kept: bool) -> String {
            match asks {
                Asks::Export(commit) => {
                    let exported = if kept {
                        export_by(git.clone(), &self.f.dir, &self.f.own, &self.export(*commit)).map(|done| (done.info, base64::engine::general_purpose::STANDARD.decode(done.base64.unwrap()).unwrap()))
                    } else {
                        let out = self.f.dir.join("out");
                        pill_git_handoff::private_dir(&self.f.dir).unwrap();
                        git.export(&ExportRequest { folder: &self.repo, branch: Some("feat/n"), commit: *commit, base: None, max_bytes: GIT_HANDOFF_BUNDLE_MOST, skip_dirty: false, out: &out }).map(|info| (Some(info), std::fs::read(&out).unwrap()))
                    };
                    exported.map_or_else(|why| format!("refused: {why}"), |(info, bundle)| format!("{info:?}\n{}", String::from_utf8_lossy(&bundle)))
                }
                Asks::Checkpoint => {
                    let listed = if kept { checkpoint_by(git.clone(), &self.f.own, Some("repo")) } else { git.list_checkpoint_candidates(&self.repo, &self.f.own) };
                    listed.map_or_else(|why| format!("refused: {why}"), |listed| format!("{listed:?}"))
                }
                Asks::Base(commit) => {
                    let checked = if kept { check_base_by(git.clone(), &self.f.own, &self.base(commit)) } else { git.check_base(&self.repo, commit) };
                    checked.map_or_else(|why| format!("refused: {why}"), |checked| format!("{checked:?}"))
                }
            }
        }
    }

    #[cfg(unix)]
    #[derive(Debug)]
    enum Asks<'a> {
        /// A branch, or the commit given as one.
        Export(Option<&'a str>),
        Checkpoint,
        Base(&'a str),
    }

    /// A git met at its first `step`: `then` is done as it is about to run it,
    /// and `back` once it has. ([`as_git_runs`], for a git that is kept in what
    /// it reads: all of it is in `own`.)
    #[cfg(unix)]
    fn as_git_reads(own: &Path, step: &str, then: impl FnOnce() + Send, back: impl FnOnce() + Send, run: impl FnOnce(&Git)) {
        let (bin, before, after) = (own.join("met-git"), own.join("met-before"), own.join("met-after"));
        for at in [&before, &after] {
            let named = std::ffi::CString::new(at.as_os_str().as_encoded_bytes()).unwrap();
            // SAFETY: a NUL-ended path.
            assert_eq!(unsafe { libc::mkfifo(named.as_ptr(), 0o600) }, 0);
        }
        let body = format!(
            "#!/bin/sh\ncase \" $* \" in *\" {step} \"*) if [ -p '{0}' ]; then read _ < '{0}'; git \"$@\"; ended=$?; read _ < '{1}'; exit $ended; fi ;; esac\nexec git \"$@\"\n",
            before.display(),
            after.display()
        );
        assert!(std::process::Command::new("/bin/sh").args(["-c", "printf %s \"$2\" > \"$1\" && chmod 755 \"$1\"", "sh"]).arg(&bin).arg(body).status().unwrap().success());
        std::thread::scope(|scope| {
            let (first, second) = (&before, &after);
            let writer = scope.spawn(move || {
                // Each opened once git's side of it is.
                let mut open = std::fs::OpenOptions::new().write(true).open(first).unwrap();
                if std::fs::remove_file(first).is_err() {
                    return;
                }
                then();
                open.write_all(b"go\n").unwrap();
                drop(open);
                let mut open = std::fs::OpenOptions::new().write(true).open(second).unwrap();
                back();
                open.write_all(b"go\n").unwrap();
            });
            run(&Git::new(&bin));
            let ran = !before.exists();
            if !ran {
                // Never got there: the thread above is let go.
                let aside = own.join("unused");
                std::fs::rename(&before, &aside).unwrap();
                drop(std::fs::OpenOptions::new().read(true).write(true).open(&aside).unwrap());
            }
            writer.join().unwrap();
            assert!(ran, "git {step} was run");
        });
    }

    /// `itm_01MARDYM7S45HPRVS9TD3KYD2H`: a repository's folder swapped for a
    /// link to another just as git is about to read it, and put back once it
    /// has or left so: nothing of the other is published, listed or told. (The
    /// same git, reading where it likes, says it each time.)
    #[cfg(unix)]
    #[test]
    fn a_folder_swapped_for_a_link_as_git_reads_tells_nothing_of_what_is_outside() {
        if !walled() {
            eprintln!("SKIPPED: nothing here holds git to its folders");
            return;
        }
        // What is asked, the step it is met at, whether the folder is put back,
        // and the words that say something was read outside (`HIDDEN`: the
        // commit there).
        type Case = (fn(&Told) -> Asks<'_>, &'static str, bool, &'static str);
        let cases: [Case; 6] = [
            (|_| Asks::Export(None), "bundle", true, "HIDDEN"),
            (|t| Asks::Export(Some(&t.hidden)), "cat-file", false, "hidden work"),
            (|_| Asks::Checkpoint, "for-each-ref", true, "hidden/branch"),
            (|t| Asks::Base(&t.f.b0), "for-each-ref", true, "HIDDEN"),
            (|t| Asks::Base(&t.hidden), "cat-file", false, "has_base: true"),
            (|t| Asks::Base(&t.f.b0), "cat-file", false, "hidden.git"),
        ];
        for (asks, step, put_back, words) in cases {
            for kept in [true, false] {
                let t = Told::new("told");
                let asks = asks(&t);
                let words = words.replace("HIDDEN", &t.hidden);
                let mut said = String::new();
                as_git_reads(
                    &t.f.own,
                    step,
                    || swap(&t.repo, &t.outside),
                    || {
                        if put_back {
                            std::fs::remove_file(&t.repo).unwrap();
                            std::fs::rename(t.repo.with_extension("aside"), &t.repo).unwrap();
                        }
                    },
                    |git| said = t.said(&asks, git, kept),
                );
                assert_eq!(said.contains(&words), !kept, "{asks:?} met at {step}, put back {put_back}, kept {kept}, `{words}`: {said}");
            }
        }
    }

    /// A way to have what is in a repository's own Git folder (the first) lead
    /// to another's (the second), and back.
    #[cfg(unix)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Led {
        /// One branch's file is the other's, and objects are borrowed there.
        Branch,
        /// All its refs, and all its objects.
        Folders,
        /// Its `packed-refs`, with no other ref left, and objects borrowed.
        Packed,
        /// Its `HEAD` names a ref that is the other's `HEAD`, objects borrowed.
        Head,
        /// Its objects alone.
        Objects,
        /// It borrows objects, no more.
        Borrowed,
        /// Its `packed-refs` is a file that is no such thing.
        Secret,
    }

    #[cfg(unix)]
    impl Led {
        fn lead(self, git_dir: &Path, theirs: &Path) {
            use std::os::unix::fs::symlink;
            let borrow = || {
                std::fs::create_dir_all(git_dir.join("objects/info")).unwrap();
                std::fs::write(git_dir.join("objects/info/alternates"), format!("{}\n", theirs.join("objects").display())).unwrap();
            };
            match self {
                Led::Branch => {
                    swap(&git_dir.join("refs/heads"), &theirs.join("refs/heads"));
                    borrow();
                }
                Led::Folders => {
                    swap(&git_dir.join("refs"), &theirs.join("refs"));
                    swap(&git_dir.join("objects"), &theirs.join("objects"));
                }
                Led::Packed => {
                    std::fs::rename(git_dir.join("refs"), git_dir.join("refs.aside")).unwrap();
                    std::fs::create_dir(git_dir.join("refs")).unwrap();
                    swap(&git_dir.join("packed-refs"), &theirs.join("packed-refs"));
                    borrow();
                }
                Led::Head => {
                    symlink(theirs.join("HEAD"), git_dir.join("refs/stolen")).unwrap();
                    std::fs::rename(git_dir.join("HEAD"), git_dir.join("HEAD.aside")).unwrap();
                    std::fs::write(git_dir.join("HEAD"), "ref: refs/stolen\n").unwrap();
                    borrow();
                }
                Led::Objects => swap(&git_dir.join("objects"), &theirs.join("objects")),
                Led::Borrowed => borrow(),
                Led::Secret => swap(&git_dir.join("packed-refs"), &theirs.join("secret")),
            }
        }

        /// As it was, but for what git made meanwhile.
        fn back(git_dir: &Path) {
            let _ = std::fs::remove_file(git_dir.join("refs/stolen"));
            for name in ["refs/heads", "refs", "objects", "packed-refs", "HEAD"] {
                let (at, aside) = (git_dir.join(name), git_dir.join(name).with_extension("aside"));
                if aside.symlink_metadata().is_ok() {
                    let _ = std::fs::remove_file(&at).or_else(|_| std::fs::remove_dir(&at));
                    std::fs::rename(aside, at).unwrap();
                }
            }
            let _ = std::fs::remove_file(git_dir.join("objects/info/alternates"));
        }
    }

    /// `itm_01MABDC2B09NBEGSG1MQGXGKJK`: what is in the Git folder swapped for
    /// links to another repository's, just as git is about to check a handoff
    /// out: no file of that one is checked out here. (The same git, kept to no
    /// folder, puts them there.)
    #[cfg(unix)]
    #[test]
    fn a_git_folder_led_elsewhere_as_a_handoff_is_checked_out_brings_nothing_in() {
        if !walled() {
            eprintln!("SKIPPED: nothing here holds git to its folders");
            return;
        }
        for led in [Led::Branch, Led::Folders, Led::Packed] {
            for kept in [true, false] {
                let t = Told::new("led-checkout");
                // (Its other branches are where they are here, so that all there is
                // to check out is what that one has.)
                sh(&t.outside, &["checkout", "-q", "-b", "landed"]);
                sh(&t.outside, &["update-ref", "refs/heads/feat/n", &t.f.c1]);
                if led == Led::Packed {
                    sh(&t.outside, &["pack-refs", "--all"]);
                }
                let mut order = t.f.order(&t.f.bundle_sha256, true, &t.f.c1, "refs/heads/landed");
                order.bridge = None;
                let before = all_of(&t.outside);
                let mut done = None;
                as_git_runs(
                    &t.f.root,
                    &t.f.own,
                    "checkout",
                    || led.lead(&t.repo.join(".git"), &t.outside.join(".git")),
                    |git| {
                        let git = if kept { git.clone().within(&t.f.own) } else { git.clone() };
                        done = Some(apply_with(&git, &t.f.dir, false, &order, || Ok(Landing { folder: t.repo.clone(), undo: None, _busy: None })));
                    },
                );
                let done = done.unwrap();
                assert_eq!(t.repo.join("hidden").exists(), !kept, "{led:?}, kept {kept}: {done:?}");
                assert_eq!(all_of(&t.outside), before, "{led:?}, kept {kept}");
                if kept {
                    let why = done.unwrap_err();
                    assert!(why.contains("could not be checked out") && !why.contains(&t.hidden), "{led:?}: {why}");
                }
            }
        }
    }

    /// The same as a bridge's pack is put in, whose deltas are of a file only
    /// the other repository has: it is not taken from there to make them whole.
    #[cfg(unix)]
    #[test]
    fn a_bridge_pack_is_made_whole_by_no_object_outside() {
        if !walled() {
            eprintln!("SKIPPED: nothing here holds git to its folders");
            return;
        }
        for led in [Led::Borrowed, Led::Objects] {
            for kept in [true, false] {
                let t = Told::new("led-pack");
                // Of no text that packs small, so that the next is said by it.
                let secret: String = (0..400u64).map(|n| format!("{:016x}\n", (n + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15))).collect();
                for text in [secret.clone(), format!("{secret}more\n")] {
                    std::fs::write(t.outside.join("large"), text).unwrap();
                    sh(&t.outside, &["add", "large"]);
                    sh(&t.outside, &["commit", "-q", "-m", "large"]);
                }
                let blob = sh(&t.outside, &["rev-parse", "HEAD~1:large"]);
                let pack = t.f.root.join("thin.pack");
                let made = format!("printf 'HEAD\\n^HEAD~1\\n' | git pack-objects --quiet --revs --thin --stdout > '{}'", pack.display());
                assert!(std::process::Command::new("/bin/sh").args(["-c", &made]).current_dir(&t.outside).status().unwrap().success());
                let mut order = t.f.order(&t.f.bundle_sha256, false, &t.f.c1, "refs/heads/landed");
                let bridge = order.bridge.as_mut().unwrap();
                bridge.new_shallow_roots.clear();
                bridge.pack = GitPayload { base64: Some(base64::engine::general_purpose::STANDARD.encode(std::fs::read(&pack).unwrap())), token: None, sha256: pill_git_handoff::sha256_file(&pack).unwrap() };
                let git_dir = t.repo.join(".git");
                let before = all_of(&t.outside);
                let mut done = None;
                as_git_runs(
                    &t.f.root,
                    &t.f.own,
                    "index-pack",
                    || led.lead(&git_dir, &t.outside.join(".git")),
                    |git| {
                        let git = if kept { git.clone().within(&t.f.own) } else { git.clone() };
                        done = Some(apply_with(&git, &t.f.dir, false, &order, || Ok(Landing { folder: t.repo.clone(), undo: None, _busy: None })));
                    },
                );
                let done = done.unwrap();
                Led::back(&git_dir);
                let taken = std::process::Command::new("git").args(["cat-file", "-e", &blob]).current_dir(&t.repo).output().unwrap().status.success();
                // (By a link its pack goes where those objects are.)
                assert_eq!(taken, !kept && led == Led::Borrowed, "{led:?}, kept {kept}: {done:?}");
                assert_eq!(all_of(&t.outside) != before, !kept && led == Led::Objects, "{led:?}, kept {kept}: {done:?}");
                if kept {
                    assert!(done.is_err_and(|why| why.contains("the bridge pack could not be installed")), "{led:?}");
                }
            }
        }
    }

    /// Nor is a file that is no repository's told, in git's complaint of it: here
    /// as the bundle is looked at, and as it is fetched.
    #[cfg(unix)]
    #[test]
    fn a_file_outside_is_not_told_in_the_place_of_a_git_folders_own() {
        if !walled() {
            eprintln!("SKIPPED: nothing here holds git to its folders");
            return;
        }
        for step in ["verify", "fetch"] {
            for kept in [true, false] {
                let t = Told::new("led-secret");
                std::fs::write(t.outside.join(".git/secret"), "KEY=hush\n").unwrap();
                // (With its bridge: what a fetch said is then told whatever the
                // looks after it meet, which are refused that link.)
                let mut order = t.f.order(&t.f.bundle_sha256, false, &t.f.c1, "refs/heads/landed");
                order.bridge.as_mut().unwrap().new_shallow_roots.clear();
                let mut said = String::new();
                as_git_runs(
                    &t.f.root,
                    &t.f.own,
                    step,
                    || Led::Secret.lead(&t.repo.join(".git"), &t.outside.join(".git")),
                    |git| {
                        let git = if kept { git.clone().within(&t.f.own) } else { git.clone() };
                        said = format!("{:?}", apply_with(&git, &t.f.dir, false, &order, || Ok(Landing { folder: t.repo.clone(), undo: None, _busy: None })));
                    },
                );
                assert!(said.starts_with("Err("), "{step}, kept {kept}: {said}");
                assert_eq!(said.contains("KEY=hush"), !kept, "{step}, kept {kept}: {said}");
            }
        }
    }

    /// Of the files staged on this machine, a git that lands one handoff reads
    /// its bundle, by the runs that are given it by name, and no other: neither
    /// another thread's nor which there are.
    #[cfg(unix)]
    #[test]
    fn a_handoff_lands_with_no_other_staged_file_in_reach() {
        if !walled() {
            eprintln!("SKIPPED: nothing here holds git to its folders");
            return;
        }
        for kept in [true, false] {
            let f = Fixture::new("staged-beside");
            sh(&f.own, &["clone", "-q", "-b", "main", f.root.join("src").to_str().unwrap(), "repo"]);
            pill_git_handoff::private_dir(&f.dir).unwrap();
            let theirs = f.dir.join("in-theirs");
            std::fs::write(&theirs, "another thread's\n").unwrap();
            let (bin, seen) = (f.root.join("curious-git"), f.own.join("repo/.git/seen"));
            // What it can read is noted in the repository, where these may write.
            let body = format!(
                "note() {{ echo \"$1\" >> '{seen}'; }}\nfor step in index-pack verify list-heads fetch; do case \" $* \" in *\" $step \"*)\n\
                 cat '{theirs}' >/dev/null 2>&1 && note \"$step theirs\"\nls '{dir}' >/dev/null 2>&1 && note \"$step list\"\n\
                 for arg; do case \"$arg\" in '{dir}'/*) cat \"$arg\" >/dev/null 2>&1 && note \"$step own\" ;; esac; done ;; esac; done\nexec git \"$@\"",
                seen = seen.display(),
                theirs = theirs.display(),
                dir = f.dir.display()
            );
            script(&bin, &body);
            let git = if kept { Git::new(&bin).within(&f.own) } else { Git::new(&bin) };
            let mut order = f.order(&f.bundle_sha256, false, &f.c1, "refs/heads/landed");
            order.bridge.as_mut().unwrap().new_shallow_roots.clear();
            apply_with(&git, &f.dir, false, &order, || Ok(Landing { folder: f.own.join("repo"), undo: None, _busy: None })).unwrap();
            let seen = std::fs::read_to_string(&seen).unwrap();
            let own = ["verify own", "list-heads own", "fetch own"];
            if kept {
                assert_eq!(seen.lines().collect::<Vec<_>>(), own, "its bundle alone, and by its name");
            } else {
                assert!(own.iter().chain(&["index-pack theirs", "index-pack list", "fetch theirs", "fetch list"]).all(|line| seen.lines().any(|seen| seen == *line)), "{seen}");
            }
        }
    }

    /// What is in the Git folder swapped for links to another repository's as
    /// git is about to read it, and put back once it has: nothing of that one is
    /// published, listed or told. (The same git, reading where it likes, says it
    /// each time.)
    #[cfg(unix)]
    #[test]
    fn a_git_folder_led_elsewhere_as_git_reads_tells_nothing_of_what_is_outside() {
        if !walled() {
            eprintln!("SKIPPED: nothing here holds git to its folders");
            return;
        }
        // What is asked, the step it is met at, how it is led, and whether what
        // is said was read outside.
        type Case = (fn(&Told) -> Asks<'_>, &'static str, Led, fn(&Told, &str) -> bool);
        let hidden: fn(&Told, &str) -> bool = |t, said| said.contains(&t.hidden);
        let cases: [Case; 9] = [
            (|_| Asks::Export(None), "bundle", Led::Folders, hidden),
            (|_| Asks::Export(None), "bundle", Led::Branch, hidden),
            (|_| Asks::Export(None), "bundle", Led::Packed, hidden),
            (|_| Asks::Export(None), "bundle", Led::Secret, |_, said| said.contains("KEY=hush")),
            // Whether it is there is told as well.
            (|t| Asks::Export(Some(&t.hidden)), "cat-file", Led::Objects, |_, said| !said.contains("is not held here")),
            (|_| Asks::Checkpoint, "for-each-ref", Led::Folders, |_, said| said.contains("hidden/branch")),
            (|_| Asks::Checkpoint, "for-each-ref", Led::Packed, |_, said| said.contains("hidden/branch")),
            (|t| Asks::Base(&t.f.b0), "for-each-ref", Led::Folders, hidden),
            (|t| Asks::Base(&t.f.b0), "HEAD^{commit}", Led::Head, hidden),
        ];
        for (asks, step, led, read) in cases {
            for kept in [true, false] {
                let t = Told::new("led-read");
                std::fs::write(t.outside.join(".git/secret"), "KEY=hush\n").unwrap();
                match led {
                    Led::Packed => drop(sh(&t.outside, &["pack-refs", "--all"])),
                    Led::Head => drop(sh(&t.outside, &["checkout", "-q", "--detach"])),
                    _ => {}
                }
                let asks = asks(&t);
                let git_dir = t.repo.join(".git");
                let mut said = String::new();
                as_git_reads(&t.f.own, step, || led.lead(&git_dir, &t.outside.join(".git")), || Led::back(&git_dir), |git| said = t.said(&asks, git, kept));
                assert_eq!(read(&t, &said), !kept, "{asks:?} met at {step}, {led:?}, kept {kept}: {said}");
            }
        }
    }

    /// Nor is what git itself was started with, in a complaint of its own process's
    /// `/proc` entry: the first variable there may be a key. (Its git is the very
    /// process the wall was put around, as the entry of another it starts was never
    /// its to read. Variables are passed on in the shell's order, so that one is
    /// put first here.)
    #[cfg(target_os = "linux")]
    #[test]
    fn a_git_folder_led_to_gits_own_process_tells_nothing_of_what_it_was_started_with() {
        if !walled() {
            eprintln!("SKIPPED: nothing here holds git to its folders");
            return;
        }
        let started = r#"set -- git "$@"
for name in $(env | sed -n 's/^\([A-Za-z_][A-Za-z0-9_]*\)=.*/\1/p'); do eval "set -- \"$name=\$$name\" \"\$@\""; done
exec env -i AAA_PILL_TEST_SECRET=hush "$@""#;
        type Kept = fn(Git, &Path) -> Git;
        let runs: [(&str, bool, Kept); 3] = [("within", true, |git, own| git.within(own)), ("reading within", true, |git, own| git.reading_within(own)), ("kept to nothing", false, |git, _| git)];
        for (how, kept, by) in runs {
            let t = Told::new("led-process");
            pill_git_handoff::private_dir(&t.f.dir).unwrap();
            let mut said = String::new();
            as_git_runs_by(
                started,
                &t.f.root,
                &t.f.own,
                "bundle",
                || std::os::unix::fs::symlink("/proc/self/environ", t.repo.join(".git/shallow")).unwrap(),
                |git| {
                    let git = by(git.clone(), &t.f.own);
                    let exported = git.export(&ExportRequest { folder: &t.repo, branch: Some("feat/n"), commit: None, base: None, max_bytes: GIT_HANDOFF_BUNDLE_MOST, skip_dirty: false, out: &t.f.dir.join("out") });
                    said = format!("{exported:?}");
                },
            );
            assert_eq!(said.contains("bad shallow line: AAA_PILL_TEST_SECRET=hush"), !kept, "{how}: {said}");
            assert_eq!(said.contains("AAA_PILL_TEST_SECRET"), !kept, "{how}: {said}");
        }
    }

    /// The same for the objects a repository of ours borrows to bundle a commit
    /// by itself, which git goes to by their path: led to another's, it is
    /// refused, though that one has the commit too. (Its git reads nothing of
    /// `own` but those: it is met by what is there, which it may still ask.) So it
    /// is of a git that may write in `own` as of one that only reads there.
    #[cfg(unix)]
    #[test]
    fn a_commit_is_bundled_of_no_objects_outside() {
        if !walled() {
            eprintln!("SKIPPED: nothing here holds git to its folders");
            return;
        }
        for how in ["reading within", "within", "kept to nothing"] {
            let kept = how != "kept to nothing";
            let t = Told::new("told-borrowed");
            let (bin, go, back) = (t.f.own.join("met-git"), t.f.own.join("met-go"), t.f.own.join("met-back"));
            let wait = |at: &Path| format!("n=0; while [ ! -e '{}' ] && [ $n -lt 1000 ]; do sleep 0.01; n=$((n+1)); done", at.display());
            let body = format!("#!/bin/sh\ncase \" $* \" in *\" update-ref \"*) : > met; {}; git \"$@\"; ended=$?; : > ended; {}; exit $ended ;; esac\nexec git \"$@\"\n", wait(&go), wait(&back));
            assert!(std::process::Command::new("/bin/sh").args(["-c", "printf %s \"$2\" > \"$1\" && chmod 755 \"$1\"", "sh"]).arg(&bin).arg(body).status().unwrap().success());
            // What it leaves in the repository it is run in, which is ours.
            let left = |name: &str| {
                let until = std::time::Instant::now() + Duration::from_secs(10);
                while std::time::Instant::now() < until {
                    if std::fs::read_dir(&t.f.dir).into_iter().flatten().flatten().any(|room| room.path().join("bare").join(name).exists()) {
                        return true;
                    }
                    std::thread::sleep(Duration::from_millis(2));
                }
                false
            };
            let mut said = String::new();
            std::thread::scope(|scope| {
                let met = scope.spawn(|| {
                    let met = left("met");
                    swap(&t.repo, &t.outside);
                    std::fs::write(&go, "").unwrap();
                    let ended = left("ended");
                    std::fs::remove_file(&t.repo).unwrap();
                    std::fs::rename(t.repo.with_extension("aside"), &t.repo).unwrap();
                    std::fs::write(&back, "").unwrap();
                    met && ended
                });
                let git = if how == "within" { Git::new(&bin).within(&t.f.own) } else { Git::new(&bin) };
                // (As the node asks, it is one that only reads.)
                said = t.said(&Asks::Export(Some(&t.f.c1)), &git, how == "reading within");
                assert!(met.join().unwrap(), "it was met: {said}");
            });
            assert_eq!(said.contains("bundle_sha256"), !kept, "{how}: {said}");
            assert_eq!(said.contains("refused: git update-ref failed"), kept, "{how}: {said}");
        }
    }

    /// #37836: a repository the thread's writer made to lead out of the
    /// thread's own folder, by each way git has (a `.git` or `commondir` file,
    /// a working tree the config names, a borrowed store, a link or a hard link
    /// in the Git folder), as it is and with no race: a publish, a base check and a fetch
    /// tell nothing of the repository outside and change nothing in it.
    #[cfg(unix)]
    #[test]
    fn a_repository_made_to_lead_out_tells_and_changes_nothing_outside() {
        use std::os::unix::fs::symlink;
        let f = Fixture::new("leads-out");
        let (own, outside) = (&f.own, f.root.join("src"));
        let git_of = |name: &str| own.join(name).join(".git");
        let out = |inside: &str| outside.join(".git").join(inside);
        sh(&outside, &["remote", "add", "origin", "https://example.com/hidden.git"]);
        let victim = f.root.join("victim");
        std::fs::write(&victim, "kept\n").unwrap();
        let mut bads: Vec<&str> = Vec::new();

        // The `.git` of a folder, or the `commondir` in one, another's.
        std::fs::create_dir_all(own.join("gitfile")).unwrap();
        std::fs::write(git_of("gitfile"), format!("gitdir: {}\n", out("").display())).unwrap();
        std::fs::create_dir_all(git_of("common")).unwrap();
        std::fs::write(git_of("common").join("HEAD"), "ref: refs/heads/main\n").unwrap();
        std::fs::write(git_of("common").join("commondir"), format!("{}\n", out("").display())).unwrap();
        bads.extend(["gitfile", "common"]);

        // A working tree the config names: outside, or one whose `.git` is
        // another's.
        std::fs::create_dir_all(own.join("hop-tree")).unwrap();
        std::fs::write(git_of("hop-tree"), format!("gitdir: {}\n", out("").display())).unwrap();
        for (name, tree) in [("worktree", outside.clone()), ("hop", own.join("hop-tree"))] {
            repo_with_origin(&own.join(name), None);
            sh(&own.join(name), &["config", "core.worktree", tree.to_str().unwrap()]);
            bads.push(name);
        }

        // A store borrowed from outside, with a branch at a commit of it: by
        // its path, by one in between, quoted, and by names git reads whole
        // (a space or a `\r` at the end).
        symlink(out("objects"), own.join("store ")).unwrap();
        symlink(out("objects"), own.join("store\r")).unwrap();
        repo_with_origin(&own.join("mid"), None);
        std::fs::write(git_of("mid").join("objects/info/alternates"), format!("{}\n", out("objects").display())).unwrap();
        for (name, line) in [
            ("alt", out("objects").display().to_string()),
            ("alt-mid", "../../../mid/.git/objects".to_owned()),
            ("alt-quoted", format!("\"{}\"", out("objects").display())),
            ("alt-space", own.join("store ").display().to_string()),
            ("alt-cr", own.join("store\r").display().to_string()),
        ] {
            repo_with_origin(&own.join(name), None);
            std::fs::write(git_of(name).join("objects/info/alternates"), format!("{line}\n")).unwrap();
            std::fs::create_dir_all(git_of(name).join("refs/heads/feat")).unwrap();
            std::fs::write(git_of(name).join("refs/heads/feat/n"), format!("{}\n", f.c1)).unwrap();
            std::fs::write(git_of(name).join("refs/heads/main"), format!("{}\n", f.b0)).unwrap();
            bads.push(name);
        }

        // A link in the Git folder that leads out: to what is read, to what a
        // fetch writes, and to nothing yet.
        for (name, inside, to) in [
            ("config", "config", out("config")),
            ("refs", "refs", out("refs")),
            ("heads", "refs/heads", out("refs/heads")),
            ("dangling", "refs/pill", out("refs/pill")),
            ("objects", "objects", out("objects")),
            ("pack", "objects/pack", out("objects/pack")),
            ("loose", "objects/ab/cdef0123456789abcdef0123456789abcdef01", out("HEAD")),
            ("logs", "logs", out("logs")),
            ("fetch-head", "FETCH_HEAD", victim.clone()),
            ("shallow", "shallow", victim.clone()),
            ("packed-refs", "packed-refs", victim.clone()),
        ] {
            repo_with_origin(&own.join(name), None);
            let at = git_of(name).join(inside);
            let _ = std::fs::remove_dir_all(&at);
            let _ = std::fs::remove_file(&at);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            symlink(&to, &at).unwrap();
            bads.push(name);
        }
        // A file a fetch writes in as it is, a log or `FETCH_HEAD`, that is one
        // outside too, by a hard link. (A ref may be named `objects`, as the
        // folder is whose files may be another's.)
        for (name, inside) in [
            ("hard-log", "logs/refs/pill/handoffs/feat/n"),
            ("hard-objects-log", "logs/refs/pill/handoffs/objects"),
            ("hard-objects", "refs/heads/objects"),
            ("hard-head-log", "logs/HEAD"),
            ("hard-fetch-head", "FETCH_HEAD"),
        ] {
            repo_with_origin(&own.join(name), None);
            let at = git_of(name).join(inside);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::hard_link(&victim, &at).unwrap();
            bads.push(name);
        }

        // Each way is one: by git alone, these have the commit outside.
        for led in ["gitfile", "common", "alt", "alt-mid", "alt-quoted", "alt-space", "alt-cr"] {
            assert_eq!(sh(&own.join(led), &["rev-parse", "refs/heads/feat/n^{commit}"]), f.c1, "{led}");
        }
        assert_eq!(sh(&own.join("hop-tree"), &["rev-parse", "feat/n"]), f.c1);

        let before = all_of(&outside);
        for bad in bads {
            for commit in [None, Some(f.c1.clone())] {
                let order = GitBundleExport { id: "e".into(), thread: thread(), folder: Some(bad.into()), branch: Some("feat/n".into()), commit, base: None, max_bytes: GIT_HANDOFF_BUNDLE_MOST, skip_dirty: false };
                let said = export_by(git(), &f.dir, own, &order);
                assert!(said.is_err(), "{bad}: published {said:?}");
            }
            let order = GitBundleCheckBase { id: "b".into(), thread: thread(), folder: Some(bad.into()), base_commit: f.b0.clone(), prerequisites: vec![f.c1.clone()] };
            let said = check_base_by(git(), own, &order);
            if let Ok(said) = &said {
                assert!(!said.has_base && said.known_commits.is_empty() && said.head_commit.is_none() && said.origin_url.is_none(), "{bad}: told {said:?}");
            }
            for (checkout, target_ref) in [(false, format!("{GIT_HANDOFF_REF_PREFIX}feat/n")), (false, "refs/heads/landed".to_owned()), (true, format!("{GIT_HANDOFF_REF_PREFIX}feat/n"))] {
                let done = within_for_fetch(own, Some(bad)).and_then(|target| apply_to(&f.dir, own, &target, false, &f.order(&f.bundle_sha256, checkout, &f.c1, &target_ref)));
                assert!(done.is_err(), "{bad}: fetched into {target_ref}: {done:?}");
                // (For that, and not for the ref's own sake: a bad one, say.)
                assert!(!bad.starts_with("hard-") || done.as_ref().is_err_and(|why| why.contains("is a hard link")), "{bad}: {done:?}");
                assert_eq!(all_of(&outside), before, "{bad}: nothing outside is made or changed ({done:?})");
                assert_eq!(std::fs::read_to_string(&victim).unwrap(), "kept\n", "{bad}: nor written through a link ({done:?})");
            }
        }
    }

    /// A worktree of the member's checkout, as a thread has it, whose `.git`
    /// is made to name the checkout's own Git folder, or another worktree's.
    #[cfg(unix)]
    #[test]
    fn a_worktrees_git_file_forged_to_name_anothers_is_refused() {
        let f = Fixture::new("forged");
        let member = f.root.join("member");
        sh(&f.root, &["clone", "-q", "-b", "main", f.root.join("src").to_str().unwrap(), "member"]);
        std::fs::create_dir_all(f.root.join("thread")).unwrap();
        let (tree, other) = (f.root.join("thread/tree"), f.root.join("thread/other"));
        for (branch, at) in [("pill/t", &tree), ("pill/o", &other)] {
            sh(&member, &["worktree", "add", "-q", "-b", branch, at.to_str().unwrap()]);
        }
        let check = |own: &Path, folder: Option<&str>| check_base_by(git(), own, &GitBundleCheckBase { id: "b".into(), thread: thread(), folder: folder.map(str::to_owned), base_commit: f.b0.clone(), prerequisites: vec![] });
        assert!(check(&tree, None).unwrap().has_base, "its own is read");
        let export = |own: &Path, folder: Option<&str>| export_by(git(), &f.dir, own, &GitBundleExport { id: "e".into(), thread: thread(), folder: folder.map(str::to_owned), branch: None, commit: Some(f.b0.clone()), base: None, max_bytes: GIT_HANDOFF_BUNDLE_MOST, skip_dirty: false });
        let kept = std::fs::read_to_string(tree.join(".git")).unwrap();
        let before = all_of(&member);
        let mut order = f.good();
        order.bridge = None;
        let forgeries = [member.join(".git"), member.join(".git/worktrees/other")];
        for forged in &forgeries {
            for (own, folder) in [(tree.clone(), None), (tree.clone(), Some("sneak")), (f.own.clone(), Some("sneak"))] {
                let at = folder.map_or(own.clone(), |folder| own.join(folder));
                std::fs::create_dir_all(&at).unwrap();
                std::fs::write(at.join(".git"), format!("gitdir: {}\n", forged.display())).unwrap();
                let what = format!("{} in {}", forged.display(), at.display());
                assert!(check(&own, folder).is_err(), "{what}: checked");
                assert!(export(&own, folder).is_err(), "{what}: published");
                assert!(within_for_fetch(&own, folder).and_then(|target| apply_to(&f.dir, &own, &target, false, &order)).is_err(), "{what}: fetched into");
                assert_eq!(all_of(&member), before, "{what}: nothing of the member's is changed");
                std::fs::write(tree.join(".git"), &kept).unwrap();
            }
        }
    }

    /// The same by chance: a folder swapped for a link and back all the while.
    #[cfg(unix)]
    #[test]
    fn a_folder_swapped_back_and_forth_while_git_reads_tells_nothing_of_what_is_outside() {
        use std::sync::atomic::{AtomicBool, Ordering};
        if !walled() {
            eprintln!("SKIPPED: nothing here holds git to its folders");
            return;
        }
        let t = Told::new("told-all-the-while");
        let aside = t.repo.with_extension("aside");
        for round in 0..45u32 {
            let asks = [Asks::Export(None), Asks::Checkpoint, Asks::Base(&t.f.b0)].into_iter().nth(round as usize % 3).unwrap();
            let done = AtomicBool::new(false);
            let said = std::thread::scope(|scope| {
                scope.spawn(|| {
                    while !done.load(Ordering::Relaxed) {
                        std::thread::sleep(Duration::from_micros(u64::from(round) * 150));
                        std::fs::rename(&t.repo, &aside).unwrap();
                        std::os::unix::fs::symlink(&t.outside, &t.repo).unwrap();
                        std::thread::sleep(Duration::from_micros(300));
                        std::fs::remove_file(&t.repo).unwrap();
                        std::fs::rename(&aside, &t.repo).unwrap();
                    }
                });
                let said = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| t.said(&asks, &git(), true)));
                done.store(true, Ordering::Relaxed);
                said.unwrap()
            });
            assert!(!said.contains(&t.hidden) && !said.contains("hidden"), "{asks:?}, round {round}: {said}");
        }
    }

    /// Kept in what it reads, git still says all it did of each kind of
    /// repository a thread has: one of its own, a shallow one, a worktree of one
    /// outside its folder, one its folder is a part of, and a submodule.
    #[cfg(unix)]
    #[test]
    fn a_git_kept_in_what_it_reads_says_as_much_of_every_kind_of_repository() {
        let f = Fixture::new("told-kinds");
        let src = f.root.join("src");
        sh(&f.root, &["clone", "-q", "-b", "feat/n", src.to_str().unwrap(), "own/repo"]);
        sh(&f.root, &["clone", "-q", "-b", "feat/n", src.to_str().unwrap(), "main"]);
        sh(&f.root.join("main"), &["worktree", "add", "-q", "--detach", f.root.join("tree").to_str().unwrap()]);
        std::fs::create_dir(f.root.join("main/part")).unwrap();
        std::fs::create_dir(f.root.join("super")).unwrap();
        sh(&f.root.join("super"), &["init", "-q"]);
        sh(&f.root.join("super"), &["-c", "protocol.file.allow=always", "submodule", "--quiet", "add", "-b", "feat/n", src.to_str().unwrap(), "x"]);
        sh(&f.root, &["clone", "-q", "--depth", "1", "-b", "feat/n", &format!("file://{}", src.display()), "own/shallow"]);
        for (own, asked, top) in [("own", Some("repo"), "own/repo"), ("own", Some("shallow"), "own/shallow"), ("tree", None, "tree"), ("main/part", None, "main"), ("super/x", None, "super/x")] {
            let (own, top) = (f.root.join(own), f.root.join(top));
            sh(&top, &["-c", "advice.detachedHead=false", "commit", "-q", "--allow-empty", "-m", "newer"]);
            std::fs::write(top.join("a"), "changed\n").unwrap();
            let folder = within(&own, asked).unwrap();
            let head = sh(&top, &["rev-parse", "HEAD"]);

            let order = GitBundleCheckBase { id: "b".into(), thread: thread(), folder: asked.map(str::to_owned), base_commit: f.c1.clone(), prerequisites: vec![f.b0.clone()] };
            let checked = check_base_by(git(), &own, &order).unwrap_or_else(|why| panic!("{}: {why}", top.display()));
            assert_eq!(format!("{checked:?}"), format!("{:?}", git().check_prerequisites(&folder, &f.c1, std::slice::from_ref(&f.b0)).unwrap()));
            assert!(checked.has_base && checked.head_commit.as_deref() == Some(&head), "{checked:?}");

            let listed = checkpoint_by(git(), &own, asked).unwrap_or_else(|why| panic!("{}: {why}", top.display()));
            assert_eq!(format!("{listed:?}"), format!("{:?}", git().list_checkpoint_candidates(&folder, &own).unwrap()));
            assert!(listed.branches.iter().any(|branch| branch.commit == head), "{}: {listed:?}", top.display());

            // Its HEAD as a commit, and its branch where it is on one.
            for commit in [Some(head.clone()), None] {
                if commit.is_none() && asked.is_none() && own == top && top.ends_with("tree") {
                    continue;
                }
                let order = GitBundleExport { id: "e".into(), thread: thread(), folder: asked.map(str::to_owned), branch: Some("feat/n".into()), commit: commit.clone(), base: None, max_bytes: GIT_HANDOFF_BUNDLE_MOST, skip_dirty: false };
                let exported = export_by(git(), &f.dir, &own, &order).unwrap_or_else(|why| panic!("{}, {commit:?}: {why}", top.display()));
                let info = exported.info.unwrap();
                assert!(info.commit == head && info.dirty && info.commit_count >= 1 && info.subjects[0] == "newer", "{info:?}");
                let bundle = f.root.join("told.bundle");
                std::fs::write(&bundle, base64::engine::general_purpose::STANDARD.decode(exported.base64.unwrap()).unwrap()).unwrap();
                assert!(sh(&f.root, &["bundle", "list-heads", bundle.to_str().unwrap()]).starts_with(&head));
                assert_eq!(walk(&f.dir), Vec::<PathBuf>::new(), "nothing of it is left");
            }
        }
    }

    /// Review 2 of #75029: a handoff with a Git LFS file is checked out in a
    /// linked worktree, whose repository's `.git/lfs` a checkout may not write:
    /// there already or not, it is left as it was, and the file is the pointer
    /// it is. (Nothing to see without `git lfs` on this machine.)
    #[cfg(unix)]
    #[test]
    fn a_git_lfs_file_is_checked_out_in_a_worktree() {
        if !std::process::Command::new("git").args(["lfs", "version"]).output().unwrap().status.success() {
            eprintln!("SKIPPED: no git lfs here");
            return;
        }
        let pointer = format!("version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize 5\n", "ab".repeat(32));
        for (own, has_lfs) in [("tree", true), ("tree", false), ("main", false)] {
            let f = Fixture::with("lfs", |src| {
                std::fs::write(src.join(".gitattributes"), "*.bin filter=lfs -text\n").unwrap();
                std::fs::write(src.join("large.bin"), &pointer).unwrap();
            });
            let (main, own) = (f.root.join("main"), f.root.join(own));
            sh(&f.root, &["clone", "-q", "-b", "main", f.root.join("src").to_str().unwrap(), "main"]);
            sh(&main, &["worktree", "add", "-q", "--detach", f.root.join("tree").to_str().unwrap()]);
            let lfs = main.join(".git/lfs");
            let _ = std::fs::remove_dir_all(&lfs);
            if has_lfs {
                std::fs::create_dir_all(lfs.join("objects")).unwrap();
            }
            // The member's own config, as `git lfs install` leaves it.
            let (global, bin) = (f.root.join("global"), f.root.join("git-lfs-set-up"));
            std::fs::write(&global, "[filter \"lfs\"]\n\tclean = git-lfs clean -- %f\n\tsmudge = git-lfs smudge -- %f\n\tprocess = git-lfs filter-process\n\trequired = true\n").unwrap();
            let body = format!("#!/bin/sh\ncase \"$*\" in \"config --includes\"*) export GIT_CONFIG_GLOBAL='{}' ;; esac\nexec git \"$@\"\n", global.display());
            assert!(std::process::Command::new("/bin/sh").args(["-c", "printf %s \"$2\" > \"$1\" && chmod 755 \"$1\"", "sh"]).arg(&bin).arg(body).status().unwrap().success());
            let mut order = f.order(&f.bundle_sha256, true, &f.c1, &format!("{GIT_HANDOFF_REF_PREFIX}feat/n"));
            order.bridge = None;
            let git = Git::new(&bin).within(&own);
            let target = within_for_fetch(&own, None).unwrap();
            let done = apply_with(&git, &f.dir, false, &order, || land(&git, &own, &target, true));
            assert!(done.as_ref().is_ok_and(|done| done.checked_out), "{}, .git/lfs there {has_lfs}: {done:?}", own.display());
            assert_eq!(std::fs::read_to_string(own.join("large.bin")).unwrap(), pointer);
            if own != main {
                assert_eq!((lfs.exists(), lfs.join("objects").exists()), (has_lfs, has_lfs), "none made in the repository it is of");
                assert!(!lfs.join("tmp").exists());
            }
        }
    }

    /// Every path under `dir`.
    #[cfg(unix)]
    fn walk(dir: &Path) -> Vec<PathBuf> {
        let mut found = Vec::new();
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if entry.file_type().unwrap().is_dir() {
                found.extend(walk(&path));
            }
            found.push(path);
        }
        found
    }
}
