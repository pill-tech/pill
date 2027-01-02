//! A thread's per-turn file checkpoints: hidden git commits of its folder's
//! whole working tree, taken just before a prompt reaches the harness
//! (`pre`) and once the turn ends (`post`), kept under
//! `refs/pill/checkpoints/<thread>/<turn>/{pre,post}`, beside each turn's
//! last transcript piece (`<turn>/end/<seq>`) and, for a turn another
//! thread ran beside in the same checkout, `<turn>/overlap`.
//!
//! What they are for: what one turn changed, read again after later turns
//! touched the same files; and a thread's rewind, putting back only the
//! files the thread touched since a message, with a safety snapshot first.
//!
//! What they never do: touch `HEAD`, the real index, the branch checked
//! out, the stash or any file in the working tree while a checkpoint is
//! taken. Each is staged in a scratch index of its own (a copy of the real
//! one), written as a tree and a parentless commit, and named by a ref no
//! branch or tag shows (`git log --all` and graph views do list it).
//! `.gitignore` is honoured; an untracked file over [`LARGE_UNTRACKED`] is
//! left out and named, and a submodule is left out.
//!
//! Git is run without the repository's own config ([`pill_git_confine`]):
//! whoever else writes the folder (an Isolated VM's guest, in a checkout
//! this thread shares) may name programs there. So Git LFS brings no file's
//! content back, and a file it keeps is never put back as its pointer: a
//! restore that would is refused. And a file whose `filter` attribute names
//! a driver only that config has (`git-crypt`, say) is left out and named:
//! with no filter run, a checkpoint would hold the text it keeps out of git,
//! and a restore write what git holds over the file. Each checkpoint notes
//! those it left out, so a restore never takes one for a file not there.
//!
//! What a checkpoint can tell: the whole checkout's state at each end of a
//! turn. What changed between them is the turn's, unless another thread
//! ran in the same checkout meanwhile (then every path of that turn is
//! called a conflict, put back only when confirmed) or someone edited a
//! file by hand during the turn (that cannot be told apart).
//!
//! A folder in no git checkout (or no folder at all) has no checkpoints:
//! nothing here runs git there, says an error or warns. A checkpoint that
//! takes longer than [`CHECKPOINT_WAIT`] is given up (its git processes
//! ended, all of them) and the turn goes on without it.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use pill_proto::wire::{ReadRewind, RewindFile, RewindFrame, RewindOrder, RewindUndo};
use pill_proto::{ThreadId, ThreadVersion};
use tokio::io::AsyncWriteExt as _;

use crate::connections::Ends;
use crate::entries::MergeState;
use crate::fs_probe::{normalize, ProbeTimedOut, Probes, MAX_HELD};
use crate::git::{find, in_checkout, last_words, split_patch, C_LOCALE};
use crate::node::Node;
use crate::sessions::expand;
use crate::store::{DeferredSweep, Store, ThreadLine, ThreadRow};
use crate::vm::driver::aside;

/// How long a checkpoint may take, all its git commands together (and a
/// turn's `pre`, waiting for the last turn's `post` included).
pub const CHECKPOINT_WAIT: Duration = Duration::from_secs(3);
/// How long a read of checkpoints (a turn's diff, a rewind's preview) may take.
pub const READ_WAIT: Duration = Duration::from_secs(15);
/// How long a whole rewind may take on the node: inside the hub's wait for
/// its answer (`REWIND_ANSWER`, 120 s), its rollback's time kept aside.
pub const REWIND_BUDGET: Duration = Duration::from_secs(90);
/// What of [`REWIND_BUDGET`] is kept for a rollback.
pub const ROLLBACK_RESERVE: Duration = Duration::from_secs(25);
/// The most a rewind waits for the thread's turn to stop.
const REWIND_STOP_WAIT: Duration = Duration::from_secs(20);
/// How long a rewind of the conversation alone waits for the thread's turn
/// to stop: the hub waits only a few seconds for it, then goes on without.
const CHAT_ONLY_STOP_WAIT: Duration = Duration::from_secs(5);
/// How long what is held for a thread waits for the hub to settle a
/// rewind that put files back: the hub's own wait for its answer (120 s),
/// and a margin. Past it, nothing is held for the rewind any more.
pub const PENDING_FILES: Duration = Duration::from_secs(150);
/// [`PENDING_FILES`], for a rewind of the conversation alone: the hub
/// waits a few seconds for it, then settles it whatever the node did.
pub const PENDING_CHAT_ONLY: Duration = Duration::from_secs(20);
/// An untracked file bigger than this is left out of a checkpoint.
pub const LARGE_UNTRACKED: u64 = 20 * 1024 * 1024;
/// How many turns' checkpoints a thread keeps, newest first.
pub const KEEP_TURNS: usize = 50;
/// How many safety snapshots of rewinds a thread keeps, newest first.
pub const KEEP_SAFETY: usize = 5;
/// Where every thread's checkpoints are named.
pub const REF_ROOT: &str = "refs/pill/checkpoints";
/// The most of a turn's patch kept, in bytes.
const PATCH_MOST: usize = 2 * 1024 * 1024;
/// The most files a folder written over by a file may hold for the check
/// that they are all put back too.
const FOLDER_WALK_MOST: usize = 10_000;

/// Which end of a turn a checkpoint is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Just before the prompt reached the harness.
    Pre,
    /// Once the turn ended.
    Post,
}

impl Phase {
    fn word(self) -> &'static str {
        match self {
            Phase::Pre => "pre",
            Phase::Post => "post",
        }
    }
}

/// How taking a checkpoint went.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Taken {
    /// No git checkout here (or no folder, or no git): nothing ran.
    NotGit,
    /// Taken, under this ref.
    Done(Checkpoint),
    /// Given up at [`CHECKPOINT_WAIT`]; nothing kept.
    TimedOut,
    /// Git failed; nothing kept.
    Failed(String),
}

/// One checkpoint kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checkpoint {
    pub reference: String,
    pub commit: String,
    pub tree: String,
    /// Files left out, relative to the repository: untracked ones over
    /// [`LARGE_UNTRACKED`], and any a filter not run here writes.
    pub skipped_large_files: Vec<String>,
}

/// One file in a diff between two trees.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TreeFile {
    pub path: String,
    /// `added`, `modified`, `deleted`, `type_changed`, or `unchanged` (touched, put back as it was).
    pub status: String,
    pub additions: u32,
    pub deletions: u32,
    pub binary: bool,
    pub patch: String,
}

/// A diff between two trees.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TreeDiff {
    pub files: Vec<TreeFile>,
    pub additions: u32,
    pub deletions: u32,
    pub truncated: bool,
}

/// One file a rewind would put back.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AffectedFile {
    pub path: String,
    /// What putting it back does to it, from where the thread left it:
    /// `added` (put back where the thread deleted it), `deleted` (the
    /// thread made it), `modified`, `type_changed`, or `unchanged`.
    pub status: String,
    pub additions: u32,
    pub deletions: u32,
    /// Someone else (a person, a tool, another thread) changed it since
    /// this thread last did, another thread ran in the same checkout while
    /// one of the turns that touched it did, or one of those turns has no
    /// `post`, so who changed it last cannot be told.
    pub external_conflict: bool,
}

/// What a rewind to a turn would do to the files.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RewindPlan {
    pub has_git_checkpoints: bool,
    pub affected_files: Vec<AffectedFile>,
    pub skipped_large_files: Vec<String>,
    /// The tree the files are put back to: the rewound turn's `pre`.
    target_tree: Option<String>,
    /// The turns from the rewound one on that have checkpoints.
    turns: Vec<u64>,
    /// The turns from the rewound one on whose files an earlier rewind put
    /// back (in no plan): how many.
    pub undone_after: u32,
    /// The conversation at the message rests on a turn an earlier rewind
    /// put back ([`RewindFrame::rests_on_undone`]).
    pub rests_on_undone: bool,
}

impl RewindPlan {
    /// The paths someone else changed since the thread did.
    pub fn conflicts(&self) -> Vec<String> {
        self.affected_files.iter().filter(|file| file.external_conflict).map(|file| file.path.clone()).collect()
    }

    /// The turn the files go back to just before, if any.
    pub fn from_turn(&self) -> Option<u64> {
        self.turns.first().copied().filter(|_| self.has_git_checkpoints)
    }

    /// How many of the thread's turns with checkpoints it sets aside.
    pub fn checkpoint_turns(&self) -> u32 {
        self.turns.len() as u32
    }
}

/// What a rewind's restore did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Restored {
    /// The paths put back (written or removed).
    pub restored: Vec<String>,
    /// The ref of the snapshot taken first.
    pub safety_ref: Option<String>,
    /// The turns whose files were put back, marked undone (an undo of the
    /// rewind clears the marks).
    pub undone: Vec<u64>,
}

/// Why a rewind's restore did not happen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RestoreError {
    /// Someone else changed these since the thread did; asked again with
    /// `confirm_conflicts`, they are put back anyway.
    Conflicts(Vec<String>),
    /// Putting these back would reach past the checkout (through a folder
    /// that is now a link, or a file where a folder was), remove files no
    /// checkpoint holds, or write a file without the filter it is kept
    /// through (a Git LFS pointer in its place, say): refused, nothing
    /// touched, whatever is confirmed.
    Unsafe(Vec<String>),
    /// It failed; with `rolled_back`, every file is as it was before.
    Failed { why: String, rolled_back: bool },
}

impl std::fmt::Display for RestoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RestoreError::Conflicts(paths) => write!(f, "changed outside this thread since its last turn: {}", paths.join(", ")),
            RestoreError::Unsafe(paths) => write!(f, "these cannot be put back safely (a folder on their way is a link or a file now, a folder to be written over holds files no checkpoint has, or git keeps them through Git LFS or a filter not run here), so nothing was: {}", paths.join(", ")),
            RestoreError::Failed { why, rolled_back: true } => write!(f, "the files could not be put back, and are as they were: {why}"),
            RestoreError::Failed { why, rolled_back: false } => write!(f, "the files could not be put back, nor all put back as they were: {why}"),
        }
    }
}

/// The ref of a thread's turn's checkpoint.
pub fn ref_name(thread: &str, turn_seq: u64, phase: Phase) -> String {
    format!("{REF_ROOT}/{thread}/{turn_seq}/{}", phase.word())
}

/// The ref naming a turn's last transcript piece.
fn end_ref(thread: &str, turn_seq: u64, end: u64) -> String {
    format!("{REF_ROOT}/{thread}/{turn_seq}/end/{end}")
}

/// The ref saying another thread ran in the same checkout during a turn.
fn overlap_ref(thread: &str, turn_seq: u64) -> String {
    format!("{REF_ROOT}/{thread}/{turn_seq}/overlap")
}

/// The ref saying a rewind put a turn's files back: its edits are no
/// longer on disk, so no later plan counts them.
fn undone_ref(thread: &str, turn_seq: u64) -> String {
    format!("{REF_ROOT}/{thread}/{turn_seq}/undone")
}

/// Whether `reference` is one of the thread's own safety snapshots, as
/// [`restore_in`] names them (`safety-<milliseconds>`): never another
/// ref, nor a pattern, that an undo would put files back from.
fn is_safety_ref(thread: &str, reference: &str) -> bool {
    fit_id(thread) && reference.strip_prefix(&format!("{REF_ROOT}/{thread}/safety-")).is_some_and(|at| !at.is_empty() && at.bytes().all(|byte| byte.is_ascii_digit()))
}

/// Which files a restore leaves where they are though the tree it follows
/// has them not: those too large for the snapshot that tree was taken in.
#[derive(Clone, Copy, Debug)]
enum KeepLarge<'a> {
    /// None: the tree is what the files go back to.
    None,
    /// These alone, the ones the snapshot named as left out: a large file
    /// it did not (one tracked, put back by the restore undone here) goes.
    Exact(&'a BTreeSet<String>),
    /// Any over [`LARGE_UNTRACKED`]: what the snapshot left out is not known.
    AnyOverLimit,
}

impl KeepLarge<'_> {
    fn keeps(self, path: &str, meta: &std::fs::Metadata) -> bool {
        match self {
            KeepLarge::None => false,
            KeepLarge::Exact(left_out) => left_out.contains(path),
            KeepLarge::AnyOverLimit => meta.is_file() && meta.len() > LARGE_UNTRACKED,
        }
    }
}

/// Whether a thread's id is fit to be part of a ref: what ids are made of.
fn fit_id(thread: &str) -> bool {
    !thread.is_empty() && thread.len() <= 128 && thread.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
}

/// Which of a thread's turns its version shows: a turn of a version set
/// aside (by an edit or a rewind) is never read again for a rewind of the
/// version that runs, though its checkpoints stay for its own diffs.
#[derive(Clone, Debug, Default)]
pub struct Shown {
    versions: Vec<ThreadVersion>,
    version: u32,
}

impl Shown {
    /// Every turn: a thread never edited or rewound.
    pub fn all() -> Shown {
        Shown::default()
    }

    /// The turns `version` (left out: the newest) shows.
    pub fn of(versions: Vec<ThreadVersion>, version: Option<u32>) -> Shown {
        let version = version.unwrap_or_else(|| ThreadVersion::current(&versions));
        Shown { versions, version }
    }

    /// Whether it shows the turn keyed `turn` (the last piece before it):
    /// its first piece, the one after.
    fn turn(&self, turn: u64) -> bool {
        self.versions.is_empty() || ThreadVersion::shows(&self.versions, self.version, turn.saturating_add(1))
    }
}

/// A repository a thread's folder is in, and the git to run in it.
#[derive(Clone, Debug)]
pub struct Repo {
    git: PathBuf,
    top: PathBuf,
    git_dir: PathBuf,
}

/// What a folder is, for checkpoints.
#[derive(Debug)]
pub enum Opened {
    /// In no git checkout (or not there, or no git on this machine).
    NotGit,
    Repo(Repo),
    /// Git could not say (it failed, or took too long).
    Failed(String),
}

/// Why a git command did not give what was asked.
#[derive(Debug)]
enum GitError {
    TimedOut,
    Failed(String),
}

impl From<GitError> for String {
    fn from(err: GitError) -> String {
        match err {
            GitError::TimedOut => "git did not answer in time".to_owned(),
            GitError::Failed(why) => why,
        }
    }
}

/// The time left before `deadline`, or that it is past.
fn left(deadline: Instant) -> Result<Duration, GitError> {
    deadline.checked_duration_since(Instant::now()).filter(|left| !left.is_zero()).ok_or(GitError::TimedOut)
}

impl Repo {
    /// The repository `folder` is in, if it is in a git checkout: `None`,
    /// quietly, for a folder in none, a folder not there, no git, or git
    /// failing.
    pub async fn open(folder: &Path) -> Option<Repo> {
        match Self::probe(folder).await {
            Opened::Repo(repo) => Some(repo),
            Opened::NotGit | Opened::Failed(_) => None,
        }
    }

    /// What `folder` is: in no checkout, in one, or git could not say.
    pub async fn probe(folder: &Path) -> Opened {
        match find("git", &[]) {
            Some(git) => Self::probe_with(git, folder).await,
            None => Opened::NotGit,
        }
    }

    /// [`Repo::open`] with this git.
    pub async fn open_with(git: PathBuf, folder: &Path) -> Option<Repo> {
        match Self::probe_with(git, folder).await {
            Opened::Repo(repo) => Some(repo),
            Opened::NotGit | Opened::Failed(_) => None,
        }
    }

    /// [`Repo::probe`] with this git.
    pub async fn probe_with(git: PathBuf, folder: &Path) -> Opened {
        // A folder not there has nothing to check out: no git is run.
        if !folder.is_dir() {
            return Opened::NotGit;
        }
        match in_checkout(folder).await {
            Ok(true) => {}
            Ok(false) => return Opened::NotGit,
            Err(why) => return Opened::Failed(why),
        }
        let probe = Repo { git, top: folder.to_path_buf(), git_dir: PathBuf::new() };
        let deadline = Instant::now() + CHECKPOINT_WAIT;
        let said = match probe.run(&["rev-parse", "--show-toplevel", "--absolute-git-dir"], &[], None, deadline).await {
            Ok(said) => said,
            Err(err) => return Opened::Failed(err.into()),
        };
        let mut lines = said.lines();
        let (Some(top), Some(git_dir)) = (lines.next(), lines.next()) else { return Opened::Failed("git named no checkout".into()) };
        let (top, git_dir) = (PathBuf::from(top.trim()), PathBuf::from(git_dir.trim()));
        if top.is_dir() && git_dir.is_dir() {
            Opened::Repo(Repo { git: probe.git, top, git_dir })
        } else {
            Opened::Failed(format!("git named {} as the checkout, which is no folder", top.display()))
        }
    }

    /// The checkout's top folder.
    pub fn top(&self) -> &Path {
        &self.top
    }

    /// Runs git at the checkout's top, without the repository's own config
    /// ([`pill_git_confine`]), in the C locale and touching no optional
    /// lock, with `input` on its stdin, by `deadline`: what it wrote out.
    async fn run(&self, args: &[&str], env: &[(&str, &str)], input: Option<&[u8]>, deadline: Instant) -> Result<String, GitError> {
        let bytes = self.run_bytes(args, env, input, deadline).await?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    async fn run_bytes(&self, args: &[&str], env: &[(&str, &str)], input: Option<&[u8]>, deadline: Instant) -> Result<Vec<u8>, GitError> {
        // Nothing the repository names runs, nothing waits on a lock, nothing
        // is maintained behind the checkpoint's back.
        let told: Vec<String> = ["-c", "core.quotePath=false", "-c", "core.fsmonitor=false", "-c", "gc.auto=0", "-c", "maintenance.auto=false", "-c", "core.hooksPath=/dev/null"].iter().chain(args).map(|arg| (*arg).to_owned()).collect();
        let (git, top) = (self.git.clone(), self.top.clone());
        let given: Vec<(std::ffi::OsString, std::ffi::OsString)> = env.iter().map(|(var, value)| (var.into(), value.into())).collect();
        let stdin = input.map(<[u8]>::to_vec);
        // Kept until git has ended: dropped after the child, below.
        let held = match tokio::time::timeout(left(deadline)?, tokio::task::spawn_blocking(move || pill_git_confine::hold_with(&git, &top, &told, &given, stdin.as_deref()))).await {
            Ok(Ok(held)) => held.map_err(GitError::Failed)?,
            Ok(Err(err)) => return Err(GitError::Failed(format!("git: {err}"))),
            Err(_) => return Err(GitError::TimedOut),
        };
        let wait = left(deadline)?;
        let mut command = tokio::process::Command::new(&self.git);
        held.apply(command.as_std_mut());
        command
            .current_dir(&self.top)
            .stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .env("GIT_OPTIONAL_LOCKS", "0")
            .env("GIT_TERMINAL_PROMPT", "0")
            .envs(C_LOCALE.iter().copied())
            .envs(env.iter().copied());
        #[cfg(unix)]
        command.process_group(0);
        let mut child = crate::process::with_spawn_lock(|| command.spawn()).map_err(|err| GitError::Failed(format!("{}: {err}", self.git.display())))?;
        let pid = child.id();
        let stdin = child.stdin.take();
        let work = async move {
            // Told and read at once: git answers some of its input before it
            // has read it all, and would wait on a full pipe as this did.
            let tell = async move {
                match (stdin, input) {
                    (Some(mut stdin), Some(input)) => {
                        let told = stdin.write_all(input).await;
                        // The end of it, which git waits for.
                        drop(stdin);
                        told
                    }
                    _ => Ok(()),
                }
            };
            let (told, output) = tokio::join!(tell, child.wait_with_output());
            output.map(|output| (told, output)).map_err(|err| format!("git: {err}"))
        };
        let mut work = std::pin::pin!(work);
        // Ended however this ends, unless git answered. Held after the
        // child (in `work`), so a caller that stops waiting drops it first:
        // its group is killed while its leader is not reaped yet (its id no
        // one else's).
        let mut group = Ends::new(pid);
        let (told, output) = match tokio::time::timeout(wait, work.as_mut()).await {
            Ok(Ok(output)) => output,
            Ok(Err(why)) => return Err(GitError::Failed(why)),
            Err(_) => {
                // Its group first, while its leader is held unreaped.
                group.fire();
                return Err(GitError::TimedOut);
            }
        };
        group.let_go();
        let (ok, err) = (output.status.success(), String::from_utf8_lossy(&output.stderr).into_owned());
        let out = held.answer(output.stdout);
        // What it wrote is put in its place, whether or not it succeeded.
        let err = tokio::task::spawn_blocking(move || held.finish(&err)).await.map_err(|err| GitError::Failed(format!("git: {err}")))?.map_err(GitError::Failed)?;
        if !ok {
            return Err(GitError::Failed(format!("git {}: {}", args.first().copied().unwrap_or_default(), last_words(&err, &String::from_utf8_lossy(&out)))));
        }
        told.map_err(|err| GitError::Failed(format!("git's input: {err}")))?;
        Ok(out)
    }

    /// A scratch index of its own, in the repository's git folder, a copy
    /// of the real one (or empty): gone, with its lock, when dropped.
    fn scratch_index(&self) -> Result<Scratch, GitError> {
        let path = self.git_dir.join(format!("pill-checkpoint-{}.index", uuid::Uuid::new_v4().simple()));
        let scratch = Scratch(path);
        let real = self.git_dir.join("index");
        if real.is_file() {
            std::fs::copy(&real, &scratch.0).map_err(|err| GitError::Failed(format!("the index could not be copied: {err}")))?;
        }
        Ok(scratch)
    }

    /// Which of `paths` (each ended by a NUL) have a `filter` attribute that
    /// names a driver git does not have here ([`pill_git_confine`]): git
    /// would take each as it is on disk, and write it as git holds it.
    async fn filtered(&self, paths: &[u8], env: &[(&str, &str)], deadline: Instant) -> Result<HashSet<Vec<u8>>, GitError> {
        if paths.is_empty() {
            return Ok(HashSet::new());
        }
        let said = self.run_bytes(&["check-attr", "-z", "--stdin", "filter"], env, Some(paths), deadline).await?;
        // Each: the path, `filter`, its value, a NUL after every one.
        let fields: Vec<&[u8]> = said.split(|byte| *byte == 0).collect();
        if fields.len() != 3 * paths.iter().filter(|byte| **byte == 0).count() + 1 {
            return Err(GitError::Failed("git's word on which files are filtered could not be read".into()));
        }
        // (`set` is said both of a `filter` that names none and of one that
        // names a driver called so: taken for the latter.)
        let named: Vec<(&[u8], &[u8])> = fields.as_chunks::<3>().0.iter().map(|[path, _, driver]| (*path, *driver)).filter(|(_, driver)| !matches!(*driver, b"unspecified" | b"unset")).collect();
        if named.is_empty() {
            return Ok(HashSet::new());
        }
        let here = drivers(&self.run(&["var", "-l"], &[], None, deadline).await?);
        Ok(named.into_iter().filter(|(_, driver)| !here.contains(&*String::from_utf8_lossy(driver))).map(|(path, _)| path.to_vec()).collect())
    }

    /// The working tree as it is now, staged in a scratch index and
    /// written as a tree, with what it left out. Nothing but git's object
    /// store is written.
    async fn snapshot(&self, deadline: Instant) -> Result<Snapshot, GitError> {
        let scratch = self.scratch_index()?;
        let index = scratch.0.to_string_lossy().into_owned();
        let env = [("GIT_INDEX_FILE", index.as_str())];
        // No submodule: `add` starts a git in each one the index names,
        // which reads that one's own config.
        let staged = self.run_bytes(&["ls-files", "-s", "-z"], &env, None, deadline).await?;
        let mut gone = Vec::new();
        let mut tracked = Vec::new();
        for entry in staged.split(|byte| *byte == 0) {
            if let Some(tab) = entry.iter().position(|byte| *byte == b'\t') {
                let to = if entry.starts_with(b"160000 ") { &mut gone } else { &mut tracked };
                to.extend_from_slice(&entry[tab + 1..]);
                to.push(0);
            }
        }
        // Nor a file a filter not run here writes, tracked or not.
        let mut filtered = BTreeSet::new();
        for path in self.filtered(&tracked, &env, deadline).await? {
            gone.extend_from_slice(&path);
            gone.push(0);
            filtered.insert(String::from_utf8_lossy(&path).into_owned());
        }
        if !gone.is_empty() {
            self.run(&["update-index", "--force-remove", "-z", "--stdin"], &env, Some(&gone), deadline).await?;
        }
        // Every tracked file as it is now, deletions too. No path is named
        // (all of them, then): newer gits fail on one that matches nothing
        // tracked, `.` too, where no file is or each was left out above.
        self.run(&["add", "-u"], &env, None, deadline).await?;
        // Every untracked file `.gitignore` lets in, the large left out.
        let others = self.run_bytes(&["ls-files", "-z", "--others", "--exclude-standard", "--", "."], &env, None, deadline).await?;
        let by_filter = self.filtered(&others, &env, deadline).await?;
        let mut small = Vec::new();
        let mut skipped = Vec::new();
        for path in others.split(|byte| *byte == 0).filter(|path| !path.is_empty()) {
            let left_out = by_filter.contains(path);
            let path = String::from_utf8_lossy(path).into_owned();
            // A repository of its own inside this one: never made a gitlink.
            if path.ends_with('/') {
                continue;
            }
            if left_out {
                filtered.insert(path);
                continue;
            }
            match std::fs::symlink_metadata(self.top.join(&path)) {
                Ok(meta) if meta.is_file() && meta.len() > LARGE_UNTRACKED => skipped.push(path),
                Ok(_) => {
                    small.extend_from_slice(path.as_bytes());
                    small.push(0);
                }
                Err(_) => {}
            }
        }
        if !small.is_empty() {
            // Literal paths, each as named: no `*` or `:(...)` read in them.
            let literal = [("GIT_INDEX_FILE", index.as_str()), ("GIT_LITERAL_PATHSPECS", "1")];
            self.run(&["add", "-f", "--pathspec-from-file=-", "--pathspec-file-nul"], &literal, Some(&small), deadline).await?;
        }
        let tree = self.run(&["write-tree"], &env, None, deadline).await?.trim().to_owned();
        drop(scratch);
        skipped.extend(filtered.iter().cloned());
        Ok(Snapshot { tree, skipped, filtered })
    }

    /// A parentless commit of `tree`, kept under `reference`, `subject` its
    /// first line and what a filter left out of it noted under that
    /// ([`Repo::noted`]).
    async fn keep(&self, tree: &str, reference: &str, subject: &str, filtered: &BTreeSet<String>, deadline: Instant) -> Result<String, GitError> {
        let who = [
            ("GIT_AUTHOR_NAME", "Pill Checkpoint"),
            ("GIT_AUTHOR_EMAIL", "checkpoints@pill.invalid"),
            ("GIT_COMMITTER_NAME", "Pill Checkpoint"),
            ("GIT_COMMITTER_EMAIL", "checkpoints@pill.invalid"),
        ];
        // Each path on a line of its own, quoted: one may hold a line break.
        let noted: String = filtered.iter().map(|path| format!("{}\n", serde_json::Value::from(path.as_str()))).collect();
        let message = if noted.is_empty() { format!("{subject}\n") } else { format!("{subject}\n\n{noted}") };
        let commit = self.run(&["commit-tree", "--no-gpg-sign", tree, "-F", "-"], &who, Some(message.as_bytes()), deadline).await?.trim().to_owned();
        self.run(&["update-ref", "--no-deref", reference, &commit], &[], None, deadline).await?;
        Ok(commit)
    }

    /// Names `target` (an object already kept) under each of `refs`.
    async fn mark(&self, refs: &[String], target: &str, deadline: Instant) -> Result<(), GitError> {
        if refs.is_empty() {
            return Ok(());
        }
        let script: String = refs.iter().map(|reference| format!("update {reference} {target}\n")).collect();
        self.run(&["update-ref", "--no-deref", "--stdin"], &[], Some(script.as_bytes()), deadline).await?;
        Ok(())
    }

    /// The commit a ref names, if it is there.
    async fn commit_of(&self, reference: &str, deadline: Instant) -> Result<Option<String>, GitError> {
        let found = self.run(&["for-each-ref", "--format=%(objectname)", "--", reference], &[], None, deadline).await?;
        Ok(found.lines().next().map(str::trim).filter(|commit| !commit.is_empty()).map(str::to_owned))
    }

    /// The tree a ref names, if it is there.
    async fn tree_of(&self, reference: &str, deadline: Instant) -> Result<Option<String>, GitError> {
        if self.commit_of(reference, deadline).await?.is_none() {
            return Ok(None);
        }
        let found = self.run(&["rev-parse", "--verify", "--quiet", &format!("{reference}^{{tree}}")], &[], None, deadline).await?;
        Ok(Some(found.trim().to_owned()).filter(|tree| !tree.is_empty()))
    }

    /// The files a checkpoint notes a filter left out of it
    /// ([`Repo::keep`]): not in its tree, though they may have been there.
    async fn noted(&self, reference: &str, deadline: Instant) -> Result<BTreeSet<String>, GitError> {
        let body = self.run(&["for-each-ref", "--format=%(contents:body)", "--", reference], &[], None, deadline).await?;
        let read = |line: &str| serde_json::from_str(line).map_err(|err| GitError::Failed(format!("what a checkpoint left out could not be read: {err}")));
        body.lines().map(str::trim).filter(|line| !line.is_empty()).map(read).collect()
    }

    /// Every checkpoint ref a thread has.
    async fn refs_of(&self, thread: &str, deadline: Instant) -> Result<Vec<String>, GitError> {
        let listed = self.run(&["for-each-ref", "--format=%(refname)", "--", &format!("{REF_ROOT}/{thread}/")], &[], None, deadline).await?;
        Ok(listed.lines().map(str::trim).filter(|line| !line.is_empty()).map(str::to_owned).collect())
    }

    /// The turns a thread has checkpoints of, oldest first.
    pub async fn turns(&self, thread: &str) -> Vec<u64> {
        let deadline = Instant::now() + READ_WAIT;
        self.marks(thread, deadline).await.map(|marks| marks.turns).unwrap_or_default()
    }

    /// What a thread's refs say of its turns, read at once.
    async fn marks(&self, thread: &str, deadline: Instant) -> Result<Marks, GitError> {
        Ok(Marks::read(thread, &self.refs_of(thread, deadline).await?))
    }

    /// Removes refs, each as named.
    async fn drop_refs(&self, refs: &[String], deadline: Instant) -> Result<(), GitError> {
        if refs.is_empty() {
            return Ok(());
        }
        let script: String = refs.iter().map(|reference| format!("delete {reference}\n")).collect();
        self.run(&["update-ref", "--no-deref", "--stdin"], &[], Some(script.as_bytes()), deadline).await?;
        Ok(())
    }

    /// The files two trees differ in, with what changed in each; the
    /// patch too when `patch`.
    async fn diff(&self, from: &str, to: &str, patch: bool, deadline: Instant) -> Result<TreeDiff, GitError> {
        let mut diff = TreeDiff::default();
        if from == to {
            return Ok(diff);
        }
        let statuses = self.run_bytes(&["diff-tree", "-r", "-z", "--no-renames", "--name-status", from, to], &[], None, deadline).await?;
        let mut fields = statuses.split(|byte| *byte == 0).filter(|field| !field.is_empty());
        let mut by_path: BTreeMap<String, TreeFile> = BTreeMap::new();
        while let (Some(status), Some(path)) = (fields.next(), fields.next()) {
            let path = String::from_utf8_lossy(path).into_owned();
            let status = match status.first() {
                Some(b'A') => "added",
                Some(b'D') => "deleted",
                Some(b'T') => "type_changed",
                _ => "modified",
            };
            by_path.insert(path.clone(), TreeFile { path, status: status.to_owned(), ..TreeFile::default() });
        }
        let numstat = self.run_bytes(&["diff-tree", "-r", "-z", "--no-renames", "--numstat", from, to], &[], None, deadline).await?;
        for record in numstat.split(|byte| *byte == 0).filter(|record| !record.is_empty()) {
            let record = String::from_utf8_lossy(record);
            let mut parts = record.splitn(3, '\t');
            let (Some(added), Some(deleted), Some(path)) = (parts.next(), parts.next(), parts.next()) else { continue };
            if let Some(file) = by_path.get_mut(path) {
                file.binary = added == "-";
                file.additions = added.parse().unwrap_or(0);
                file.deletions = deleted.parse().unwrap_or(0);
            }
        }
        if patch {
            let mut text = self.run(&["diff-tree", "-r", "-p", "--no-renames", "--no-color", "--no-ext-diff", from, to], &[], None, deadline).await?;
            if text.len() > PATCH_MOST {
                let mut cut = PATCH_MOST;
                while !text.is_char_boundary(cut) {
                    cut -= 1;
                }
                text.truncate(cut);
                diff.truncated = true;
            }
            let mut patches = split_patch(&text);
            for file in by_path.values_mut() {
                file.patch = patches.remove(&file.path).unwrap_or_default();
            }
        }
        diff.additions = by_path.values().map(|file| file.additions).sum();
        diff.deletions = by_path.values().map(|file| file.deletions).sum();
        diff.files = by_path.into_values().collect();
        Ok(diff)
    }

    /// The paths of every file in a tree.
    async fn files_in(&self, tree: &str, deadline: Instant) -> Result<BTreeSet<String>, GitError> {
        let listed = self.run_bytes(&["ls-tree", "-r", "-z", "--name-only", "--full-tree", tree], &[], None, deadline).await?;
        Ok(listed.split(|byte| *byte == 0).filter(|path| !path.is_empty()).map(|path| String::from_utf8_lossy(path).into_owned()).collect())
    }

    /// The paths of `paths` a tree has as Git LFS pointers: their content
    /// is Git LFS's, which a restore never asks ([`pill_git_confine`]).
    async fn lfs_pointers(&self, tree: &str, paths: &[String], deadline: Instant) -> Result<BTreeSet<String>, GitError> {
        // A pointer is under 1,024 bytes, as Git LFS has it.
        const POINTER_MOST: u64 = 1024;
        let wanted: HashSet<&str> = paths.iter().map(String::as_str).collect();
        let listed = self.run_bytes(&["ls-tree", "-r", "-z", "-l", "--full-tree", tree], &[], None, deadline).await?;
        let mut small: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for entry in listed.split(|byte| *byte == 0) {
            let entry = String::from_utf8_lossy(entry);
            let Some((what, path)) = entry.split_once('\t') else { continue };
            let fields: Vec<&str> = what.split_whitespace().collect();
            if let [_, "blob", id, size] = fields[..]
                && size.parse::<u64>().is_ok_and(|size| size < POINTER_MOST)
                && wanted.contains(path)
            {
                small.entry(id.to_owned()).or_default().push(path.to_owned());
            }
        }
        let mut found = BTreeSet::new();
        if small.is_empty() {
            return Ok(found);
        }
        let ids: String = small.keys().map(|id| format!("{id}\n")).collect();
        let said = self.run_bytes(&["cat-file", "--batch"], &[], Some(ids.as_bytes()), deadline).await?;
        // Each: `<id> <type> <size>`, a line break, its bytes, a line break.
        let unread = || GitError::Failed("git's word on the files to put back could not be read".into());
        let mut rest = &said[..];
        while !rest.is_empty() {
            let end = rest.iter().position(|byte| *byte == b'\n').ok_or_else(unread)?;
            let head = String::from_utf8_lossy(&rest[..end]).into_owned();
            let mut head = head.split(' ');
            let (Some(id), Some(_), Some(Ok(size))) = (head.next(), head.next(), head.next().map(str::parse::<usize>)) else { return Err(unread()) };
            let body = rest.get(end + 1..end + 1 + size).ok_or_else(unread)?;
            if body.starts_with(b"version http") && String::from_utf8_lossy(body).contains("\noid sha256:") {
                found.extend(small.get(id).into_iter().flatten().cloned());
            }
            rest = rest.get(end + 2 + size..).unwrap_or_default();
        }
        Ok(found)
    }

    /// The paths of `paths` that cannot be put back safely as `tree` has
    /// them: one with a folder on its way (under the checkout's top) that
    /// is a link or not a folder now, and one `tree` has as a file where a
    /// folder is now that holds anything not among `paths` (an untracked or
    /// ignored file `checkout-index` would remove with it).
    fn unsafe_paths(&self, present: &BTreeSet<String>, paths: &[String]) -> Vec<String> {
        let all: HashSet<&str> = paths.iter().map(String::as_str).collect();
        // What the plan removes goes first: a file there now on the way to
        // a folder the plan writes into (a folder made a file) is no wall.
        let removed: HashSet<&str> = paths.iter().filter(|path| !present.contains(*path)).map(String::as_str).collect();
        let mut refused = Vec::new();
        for path in paths {
            let Ok(full) = self.inside(path) else {
                refused.push(path.clone());
                continue;
            };
            if !self.parents_safe(path, &removed) {
                refused.push(path.clone());
                continue;
            }
            if present.contains(path)
                && let Ok(meta) = std::fs::symlink_metadata(&full)
                && meta.is_dir()
                && !self.only_these_under(path, &all)
            {
                refused.push(path.clone());
            }
        }
        refused
    }

    /// Whether every folder on `path`'s way, from the checkout's top down,
    /// is a real folder (or not there yet): never a link, never a file,
    /// unless the plan removes that very file first (`removed`).
    fn parents_safe(&self, path: &str, removed: &HashSet<&str>) -> bool {
        let mut at = self.top.clone();
        let parts: Vec<&str> = path.split('/').collect();
        for depth in 0..parts.len().saturating_sub(1) {
            at.push(parts[depth]);
            let ancestor = parts[..=depth].join("/");
            match std::fs::symlink_metadata(&at) {
                Ok(meta) if !meta.file_type().is_symlink() && !meta.is_dir() && removed.contains(ancestor.as_str()) => return true,
                Ok(meta) if meta.file_type().is_symlink() || !meta.is_dir() => return false,
                Ok(_) => {}
                Err(_) => return true,
            }
        }
        true
    }

    /// Whether the folder at `path` holds nothing but files among `all`
    /// (links counted as files, never followed).
    fn only_these_under(&self, path: &str, all: &HashSet<&str>) -> bool {
        let mut stack = vec![(self.top.join(path), path.to_owned())];
        let mut seen = 0usize;
        while let Some((dir, rel)) = stack.pop() {
            let Ok(entries) = std::fs::read_dir(&dir) else { return false };
            for entry in entries {
                let Ok(entry) = entry else { return false };
                seen += 1;
                if seen > FOLDER_WALK_MOST {
                    return false;
                }
                let name = entry.file_name().to_string_lossy().into_owned();
                let child = format!("{rel}/{name}");
                match entry.file_type() {
                    Ok(kind) if kind.is_dir() => stack.push((entry.path(), child)),
                    Ok(_) if all.contains(child.as_str()) => {}
                    _ => return false,
                }
            }
        }
        true
    }

    /// Puts `paths` back as `tree` has them: written from it where it has
    /// them, removed where it has not (and each folder that leaves empty
    /// and `tree` has not either). No other file is touched, nor the real
    /// index; a path not safe to put back ([`Repo::unsafe_paths`]) refuses
    /// all of it. What `keep_large` names is never removed (a rollback's
    /// snapshot left it out, so nothing could bring it back).
    /// `fail_at` fails it before the path of that number (tests).
    async fn put_back(&self, tree: &str, paths: &[String], keep_large: KeepLarge<'_>, fail_at: Option<usize>, deadline: Instant) -> Result<(), GitError> {
        let present = self.files_in(tree, deadline).await?;
        let refused = self.unsafe_paths(&present, paths);
        if !refused.is_empty() {
            return Err(GitError::Failed(RestoreError::Unsafe(refused).to_string()));
        }
        let folders: BTreeSet<String> = present.iter().flat_map(|path| parents(path)).collect();
        let (write, remove): (Vec<&String>, Vec<&String>) = paths.iter().partition(|path| present.contains(*path));
        let mut done = 0usize;
        let failing = |done: usize| fail_at.is_some_and(|at| done >= at);
        for path in &remove {
            if failing(done) {
                return Err(GitError::Failed("a restore failed (as the test asked)".into()));
            }
            let full = self.inside(path)?;
            match std::fs::symlink_metadata(&full) {
                Ok(meta) if meta.is_dir() => {}
                Ok(meta) if keep_large.keeps(path, &meta) => {}
                Ok(_) => std::fs::remove_file(&full).map_err(|err| GitError::Failed(format!("{path} could not be removed: {err}")))?,
                Err(_) => {}
            }
            for parent in parents(path) {
                if folders.contains(&parent) {
                    break;
                }
                // Only an empty one: `remove_dir` refuses any other.
                if std::fs::remove_dir(self.top.join(&parent)).is_err() {
                    break;
                }
            }
            done += 1;
        }
        if write.is_empty() {
            return Ok(());
        }
        if failing(done) {
            return Err(GitError::Failed("a restore failed (as the test asked)".into()));
        }
        // Written from a scratch index read from `tree`: the real one is
        // never read into or written.
        let scratch = Scratch(self.git_dir.join(format!("pill-restore-{}.index", uuid::Uuid::new_v4().simple())));
        let index = scratch.0.to_string_lossy().into_owned();
        let env = [("GIT_INDEX_FILE", index.as_str())];
        self.run(&["read-tree", tree], &env, None, deadline).await?;
        let mut names = Vec::new();
        for path in &write {
            self.inside(path)?;
            names.extend_from_slice(path.as_bytes());
            names.push(0);
        }
        self.run(&["checkout-index", "-f", "-z", "--stdin"], &env, Some(&names), deadline).await?;
        drop(scratch);
        Ok(())
    }

    /// A path in the checkout, refused if it would lead out of it.
    fn inside(&self, path: &str) -> Result<PathBuf, GitError> {
        let relative = Path::new(path);
        if path.is_empty() || relative.is_absolute() || relative.components().any(|part| !matches!(part, std::path::Component::Normal(_))) {
            return Err(GitError::Failed(format!("{path} is not a path in the checkout")));
        }
        Ok(self.top.join(relative))
    }
}

/// The working tree as [`Repo::snapshot`] took it.
#[derive(Clone, Debug)]
struct Snapshot {
    tree: String,
    /// Every file left out: the large untracked ones, and `filtered`.
    skipped: Vec<String>,
    /// Those a filter not run here writes ([`Repo::filtered`]).
    filtered: BTreeSet<String>,
}

/// The filter drivers a git config has whole, of its settings as `git var
/// -l` lists them: one that both takes a file in and writes it out.
fn drivers(listed: &str) -> HashSet<String> {
    let mut found: HashMap<&str, [bool; 3]> = HashMap::new();
    for line in listed.lines() {
        let Some((key, value)) = line.split_once('=') else { continue };
        let Some((name, does)) = key.strip_prefix("filter.").and_then(|key| key.rsplit_once('.')) else { continue };
        let Some(at) = ["clean", "smudge", "process"].iter().position(|known| *known == does) else { continue };
        // The last one said wins, an empty one being none.
        found.entry(name).or_default()[at] = !value.is_empty();
    }
    found.into_iter().filter(|(_, [clean, smudge, process])| *process || (*clean && *smudge)).map(|(name, _)| name.to_owned()).collect()
}

/// What a thread's checkpoint refs say: its turns, each turn's last piece
/// and the turns another thread ran beside.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Marks {
    turns: Vec<u64>,
    ends: BTreeMap<u64, u64>,
    overlaps: BTreeSet<u64>,
    /// Turns whose files a rewind put back: no longer on disk.
    undone: BTreeSet<u64>,
}

impl Marks {
    fn read(thread: &str, refs: &[String]) -> Marks {
        let prefix = format!("{REF_ROOT}/{thread}/");
        let mut marks = Marks::default();
        let mut turns = BTreeSet::new();
        for reference in refs {
            let Some(rest) = reference.strip_prefix(&prefix) else { continue };
            let mut parts = rest.split('/');
            let Some(Ok(turn)) = parts.next().map(str::parse::<u64>) else { continue };
            match (parts.next(), parts.next()) {
                (Some("pre" | "post"), None) => {
                    turns.insert(turn);
                }
                (Some("end"), Some(end)) => {
                    if let Ok(end) = end.parse() {
                        marks.ends.insert(turn, end);
                    }
                }
                (Some("overlap"), None) => {
                    marks.overlaps.insert(turn);
                }
                (Some("undone"), None) => {
                    marks.undone.insert(turn);
                }
                _ => {}
            }
        }
        marks.turns = turns.into_iter().collect();
        marks
    }
}

/// The turn transcript piece `seq` is in, of the turns `shown`: the last
/// whose checkpoint was taken before it (a turn's key is the last piece
/// before it began). None where that turn ended before `seq` (a later turn
/// with no checkpoint holds it), or where its end is not known and it is
/// not the turn running now (`open`): its `post` was lost, so where it
/// ended cannot be told.
pub fn turn_of(turns: &[u64], ends: &BTreeMap<u64, u64>, seq: u64, open: Option<u64>) -> Option<u64> {
    let turn = turns.iter().copied().filter(|turn| *turn < seq).max()?;
    match ends.get(&turn) {
        Some(end) if *end < seq => None,
        Some(_) => Some(turn),
        None if open == Some(turn) => Some(turn),
        None => None,
    }
}

/// Each folder a path is in, nearest first: `a/b/c` → `a/b`, `a`.
fn parents(path: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut rest = path;
    while let Some((parent, _)) = rest.rsplit_once('/') {
        found.push(parent.to_owned());
        rest = parent;
    }
    found
}

/// A scratch index file, gone (with its lock) when dropped.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
        let mut lock = self.0.clone().into_os_string();
        lock.push(".lock");
        let _ = std::fs::remove_file(PathBuf::from(lock));
    }
}

/// Takes a thread's turn's checkpoint of `folder`, in at most
/// [`CHECKPOINT_WAIT`]. Quietly nothing where there is no checkout. A
/// `post` names `end_seq`, the turn's last transcript piece: what tells a
/// message of a later turn (one with no checkpoint of its own) from one
/// of this turn.
pub async fn take(folder: &Path, thread: &str, turn_seq: u64, phase: Phase, end_seq: Option<u64>) -> Taken {
    match find("git", &[]) {
        Some(git) => take_with(git, folder, thread, turn_seq, phase, end_seq, CHECKPOINT_WAIT).await,
        None => Taken::NotGit,
    }
}

/// [`take`], with this git and this long to take it in.
pub async fn take_with(git: PathBuf, folder: &Path, thread: &str, turn_seq: u64, phase: Phase, end_seq: Option<u64>, wait: Duration) -> Taken {
    if !fit_id(thread) {
        return Taken::Failed(format!("{thread} cannot name a checkpoint"));
    }
    let deadline = Instant::now() + wait;
    let work = async {
        let Some(repo) = Repo::open_with(git, folder).await else { return Taken::NotGit };
        let taken = take_in(&repo, thread, turn_seq, phase, deadline).await;
        if phase == Phase::Post {
            close_marks(&repo, thread, turn_seq, &taken, end_seq, false).await;
        }
        taken
    };
    // The whole of it within the wait, opening the repository too: its git
    // processes are ended (each a group of its own) when given up.
    match tokio::time::timeout(wait, work).await {
        Ok(taken) => taken,
        Err(_) => Taken::TimedOut,
    }
}

/// A checkpoint of an opened repository, by `deadline`.
async fn take_in(repo: &Repo, thread: &str, turn_seq: u64, phase: Phase, deadline: Instant) -> Taken {
    if !fit_id(thread) {
        return Taken::Failed(format!("{thread} cannot name a checkpoint"));
    }
    let reference = ref_name(thread, turn_seq, phase);
    let message = format!("pill checkpoint {thread} turn {turn_seq} {}{}", phase.word(), node_tag());
    let kept = async {
        let Snapshot { tree, skipped, filtered } = repo.snapshot(deadline).await?;
        let commit = repo.keep(&tree, &reference, &message, &filtered, deadline).await?;
        Ok::<_, GitError>(Checkpoint { reference: reference.clone(), commit, tree, skipped_large_files: skipped })
    };
    match kept.await {
        Ok(checkpoint) => Taken::Done(checkpoint),
        Err(GitError::TimedOut) => Taken::TimedOut,
        Err(GitError::Failed(why)) => Taken::Failed(why),
    }
}

/// What a turn's end leaves beside its `post`, whether or not that was
/// taken: its last piece (`end_seq`) and, when another thread ran in the
/// same checkout meanwhile, that it did. Named at its `post`, else at its
/// `pre`; given time of its own, short. The oldest turns' checkpoints go
/// then, never this turn's.
async fn close_marks(repo: &Repo, thread: &str, turn_seq: u64, taken: &Taken, end_seq: Option<u64>, overlap: bool) {
    let deadline = Instant::now() + CHECKPOINT_WAIT;
    let target = match taken {
        Taken::Done(checkpoint) => Some(checkpoint.commit.clone()),
        _ => repo.commit_of(&ref_name(thread, turn_seq, Phase::Pre), deadline).await.ok().flatten(),
    };
    let Some(target) = target else { return };
    let mut refs: Vec<String> = end_seq.map(|end| end_ref(thread, turn_seq, end)).into_iter().collect();
    if overlap {
        refs.push(overlap_ref(thread, turn_seq));
    }
    let _ = repo.mark(&refs, &target, deadline).await;
    if matches!(taken, Taken::Done(_)) {
        let _ = prune_in(repo, thread, KEEP_TURNS, deadline).await;
    }
}

/// Keeps a thread's newest `keep` turns' checkpoints and its newest
/// [`KEEP_SAFETY`] safety snapshots; removes the rest.
async fn prune_in(repo: &Repo, thread: &str, keep: usize, deadline: Instant) -> Result<(), GitError> {
    let prefix = format!("{REF_ROOT}/{thread}/");
    let refs = repo.refs_of(thread, deadline).await?;
    let turn_of_ref = |reference: &String| reference.strip_prefix(&prefix).and_then(|rest| rest.split('/').next()?.parse::<u64>().ok());
    let turns: BTreeSet<u64> = refs.iter().filter_map(turn_of_ref).collect();
    let kept: BTreeSet<u64> = turns.iter().rev().take(keep).copied().collect();
    let mut safety: Vec<&String> = refs.iter().filter(|reference| reference.strip_prefix(&prefix).is_some_and(|rest| rest.starts_with("safety-"))).collect();
    safety.sort_by_key(|reference| reference.rsplit('-').next().and_then(|at| at.parse::<u128>().ok()).unwrap_or(0));
    let stale_safety = safety.len().saturating_sub(KEEP_SAFETY);
    let mut gone: Vec<String> = safety.into_iter().take(stale_safety).cloned().collect();
    gone.extend(refs.iter().filter(|reference| turn_of_ref(reference).is_some_and(|turn| !kept.contains(&turn))).cloned());
    repo.drop_refs(&gone, deadline).await
}

/// Removes every checkpoint a thread has in `folder`'s repository.
pub async fn forget_thread(folder: &Path, thread: &str) {
    if !fit_id(thread) {
        return;
    }
    let Some(repo) = Repo::open(folder).await else { return };
    let deadline = Instant::now() + CHECKPOINT_WAIT;
    if let Ok(refs) = repo.refs_of(thread, deadline).await {
        let _ = repo.drop_refs(&refs, deadline).await;
    }
}

/// What the thread's turn that transcript piece `seq` is in changed,
/// between its two checkpoints ([`turn_of`]); `None` where it has none (no
/// checkout, or that turn's are not kept). A turn with no `post` yet
/// (still running) is read against the files as they are now; one cut off
/// before its `post`, against the next turn's `pre`.
pub async fn turn_diff(folder: &Path, thread: &str, seq: u64) -> Option<Result<TreeDiff, String>> {
    if !fit_id(thread) {
        return None;
    }
    let repo = Repo::open(folder).await?;
    let deadline = Instant::now() + READ_WAIT;
    let open = open_key(thread);
    let read = async {
        let marks = repo.marks(thread, deadline).await?;
        let Some(turn) = turn_of(&marks.turns, &marks.ends, seq, open) else { return Ok(None) };
        let Some(pre) = repo.tree_of(&ref_name(thread, turn, Phase::Pre), deadline).await? else { return Ok(None) };
        let post = match repo.tree_of(&ref_name(thread, turn, Phase::Post), deadline).await? {
            Some(post) => post,
            None => match marks.turns.iter().find(|later| **later > turn) {
                Some(next) => match repo.tree_of(&ref_name(thread, *next, Phase::Pre), deadline).await? {
                    Some(next) => next,
                    None => repo.snapshot(deadline).await?.tree,
                },
                None => repo.snapshot(deadline).await?.tree,
            },
        };
        repo.diff(&pre, &post, true, deadline).await.map(Some)
    };
    match read.await {
        Ok(Some(diff)) => Some(Ok(diff)),
        Ok(None) => None,
        Err(err) => Some(Err(err.into())),
    }
}

/// What rewinding a thread to just before `from_turn` would do to its
/// files: each path one of its turns (those `shown`) from then on touched,
/// how putting it back changes it, and whether someone else changed it
/// since. No checkpoints (no checkout, or none of `from_turn`):
/// `has_git_checkpoints` false and nothing affected.
pub async fn preview(folder: Option<&Path>, thread: &str, from_turn: Option<u64>) -> Result<RewindPlan, String> {
    let (Some(folder), Some(from_turn)) = (folder, from_turn) else { return Ok(RewindPlan::default()) };
    if !fit_id(thread) {
        return Ok(RewindPlan::default());
    }
    let Some(repo) = Repo::open(folder).await else { return Ok(RewindPlan::default()) };
    plan_in(&repo, thread, from_turn, Instant::now() + READ_WAIT).await.map_err(String::from)
}

/// [`preview`] of a rewind to the message at transcript piece
/// `message_seq`: from the turn it is in ([`turn_of`]), of those `shown`.
/// A folder git cannot read is an error, never "no checkpoints".
pub async fn preview_at(folder: Option<&Path>, thread: &str, message_seq: u64, shown: &Shown) -> Result<RewindPlan, String> {
    let Some(folder) = folder else { return Ok(RewindPlan::default()) };
    if !fit_id(thread) {
        return Ok(RewindPlan::default());
    }
    let repo = match Repo::probe(folder).await {
        Opened::NotGit => return Ok(RewindPlan::default()),
        Opened::Failed(why) => return Err(why),
        Opened::Repo(repo) => repo,
    };
    let deadline = Instant::now() + READ_WAIT;
    let read = async {
        match turn_in(&repo, thread, message_seq, shown, deadline).await? {
            Some(at) => plan_in(&repo, thread, at.turn, deadline).await.map(|plan| RewindPlan { rests_on_undone: at.rests_on_undone, ..plan }),
            None => Ok(RewindPlan::default()),
        }
    };
    read.await.map_err(String::from)
}

/// [`turn_of`] in a repository, of the turns `shown`.
async fn turn_in(repo: &Repo, thread: &str, seq: u64, shown: &Shown, deadline: Instant) -> Result<Option<TurnAt>, GitError> {
    let marks = repo.marks(thread, deadline).await?;
    let turns: Vec<u64> = marks.turns.iter().copied().filter(|turn| shown.turn(*turn)).collect();
    let Some(turn) = turn_of(&turns, &marks.ends, seq, open_key(thread)) else { return Ok(None) };
    // The conversation up to the message holds the turns the version shows
    // up to it: one whose files a rewind put back is no longer on disk.
    let rests_on_undone = turns.iter().any(|shown| *shown <= turn && marks.undone.contains(shown));
    Ok(Some(TurnAt { turn, rests_on_undone }))
}

/// The turn a message is in ([`turn_in`]), and whether the conversation up
/// to it rests on a turn an earlier rewind put back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TurnAt {
    turn: u64,
    rests_on_undone: bool,
}

/// The plan follows the files, not the conversation: every turn from
/// `from_turn` on whose edits are still on disk (none a rewind put back),
/// whichever version of the thread shows it. An edit or a chat-only rewind
/// sets turns aside without touching their files, so a later restore past
/// it puts those back too.
async fn plan_in(repo: &Repo, thread: &str, from_turn: u64, deadline: Instant) -> Result<RewindPlan, GitError> {
    let Some(target) = repo.tree_of(&ref_name(thread, from_turn, Phase::Pre), deadline).await? else { return Ok(RewindPlan::default()) };
    let marks = repo.marks(thread, deadline).await?;
    let turns: Vec<u64> = marks.turns.iter().copied().filter(|turn| *turn >= from_turn && !marks.undone.contains(turn)).collect();
    let undone_after = marks.undone.iter().filter(|turn| **turn >= from_turn).count() as u32;
    let Snapshot { tree: now, skipped, .. } = repo.snapshot(deadline).await?;
    let large: BTreeSet<&String> = skipped.iter().collect();
    let mut touched = BTreeSet::new();
    let mut overlapped = BTreeSet::new();
    let mut latest = target.clone();
    for (at, turn) in turns.iter().enumerate() {
        let Some(pre) = repo.tree_of(&ref_name(thread, *turn, Phase::Pre), deadline).await? else { continue };
        let post = repo.tree_of(&ref_name(thread, *turn, Phase::Post), deadline).await?;
        let ended_unseen = post.is_none();
        let post = match post {
            Some(post) => post,
            // A turn with no `post` (cut off by a restart, say): what it
            // did ends where the next began, or, the last, is what is there now.
            None => match turns.get(at + 1) {
                Some(next) => repo.tree_of(&ref_name(thread, *next, Phase::Pre), deadline).await?.unwrap_or_else(|| now.clone()),
                None => now.clone(),
            },
        };
        let paths: Vec<String> = repo.diff(&pre, &post, false, deadline).await?.files.into_iter().map(|file| file.path).collect();
        // Another thread ran in the same checkout during this turn: what
        // changed may be its, so none of it is put back unconfirmed. Nor
        // is what changed in a turn with no `post`: whatever anyone did
        // since it ended reads as its own.
        if ended_unseen || marks.overlaps.contains(turn) {
            overlapped.extend(paths.iter().cloned());
        }
        touched.extend(paths);
        latest = post;
    }
    // How putting each back changes it, from where the thread left it.
    let back: BTreeMap<String, TreeFile> = repo.diff(&latest, &target, false, deadline).await?.files.into_iter().map(|file| (file.path.clone(), file)).collect();
    // Who else changed what since: the thread's last checkpoint against now.
    let outside: BTreeSet<String> = repo.diff(&latest, &now, false, deadline).await?.files.into_iter().map(|file| file.path).collect();
    let affected_files = touched
        .into_iter()
        .map(|path| {
            // An untracked file too large for a snapshot there now: no
            // safety snapshot could bring it back, so it waits for a yes.
            let external_conflict = outside.contains(&path) || overlapped.contains(&path) || large.contains(&path);
            match back.get(&path) {
                Some(file) => AffectedFile { status: file.status.clone(), additions: file.additions, deletions: file.deletions, external_conflict, path },
                None => AffectedFile { status: "unchanged".into(), additions: 0, deletions: 0, external_conflict, path },
            }
        })
        .collect();
    Ok(RewindPlan { has_git_checkpoints: true, affected_files, skipped_large_files: skipped, target_tree: Some(target), turns, undone_after, rests_on_undone: false })
}

/// Which of `paths` git keeps through Git LFS or a filter not run here: a
/// Git LFS pointer in one of `trees`, filtered as the folder is now, or left
/// out for its filter of the checkpoint `reference` they would go back to.
async fn kept_through(repo: &Repo, reference: &str, trees: [&String; 2], paths: &[String], deadline: Instant) -> Result<BTreeSet<String>, GitError> {
    let mut found = BTreeSet::new();
    for tree in trees {
        found.extend(repo.lfs_pointers(tree, paths, deadline).await?);
    }
    let named: Vec<u8> = paths.iter().flat_map(|path| path.bytes().chain([0])).collect();
    found.extend(repo.filtered(&named, &[], deadline).await?.iter().map(|path| String::from_utf8_lossy(path).into_owned()));
    let noted = repo.noted(reference, deadline).await?;
    found.extend(paths.iter().filter(|path| noted.contains(*path)).cloned());
    Ok(found)
}

/// Puts back the files a thread touched from `from_turn` on, as they were
/// just before it, and nothing else: a safety snapshot of the working tree
/// first, put back in full on any failure. Refused, touching nothing, where
/// someone else changed one since unless `confirm_conflicts`.
pub async fn restore(folder: &Path, thread: &str, from_turn: u64, confirm_conflicts: bool) -> Result<Restored, RestoreError> {
    restore_with(folder, thread, from_turn, confirm_conflicts, None).await
}

/// [`restore`], failing before the path of number `fail_at` (tests).
pub async fn restore_with(folder: &Path, thread: &str, from_turn: u64, confirm_conflicts: bool, fail_at: Option<usize>) -> Result<Restored, RestoreError> {
    if !fit_id(thread) {
        return Ok(Restored::default());
    }
    let Some(repo) = Repo::open(folder).await else { return Ok(Restored::default()) };
    let deadline = Instant::now() + REWIND_BUDGET;
    restore_in(&repo, thread, from_turn, confirm_conflicts, fail_at, deadline - ROLLBACK_RESERVE, deadline).await.1
}

/// [`restore_with`] in an opened repository, the restore by `deadline`
/// and its rollback by `rollback_by`: the plan it followed too.
#[allow(clippy::too_many_arguments)]
async fn restore_in(repo: &Repo, thread: &str, from_turn: u64, confirm_conflicts: bool, fail_at: Option<usize>, deadline: Instant, rollback_by: Instant) -> (RewindPlan, Result<Restored, RestoreError>) {
    let failed = |why: String| RestoreError::Failed { why, rolled_back: true };
    let plan = match plan_in(repo, thread, from_turn, deadline).await {
        Ok(plan) => plan,
        Err(err) => return (RewindPlan::default(), Err(failed(err.into()))),
    };
    let Some(target) = plan.target_tree.clone().filter(|_| plan.has_git_checkpoints) else { return (plan, Ok(Restored::default())) };
    let conflicts = plan.conflicts();
    if !conflicts.is_empty() && !confirm_conflicts {
        return (plan, Err(RestoreError::Conflicts(conflicts)));
    }
    let paths: Vec<String> = plan.affected_files.iter().map(|file| file.path.clone()).collect();
    if paths.is_empty() {
        return (plan, Ok(Restored::default()));
    }
    // What could not be put back safely refuses it all, before anything.
    let present = match repo.files_in(&target, deadline).await {
        Ok(present) => present,
        Err(err) => return (plan, Err(failed(err.into()))),
    };
    let refused = repo.unsafe_paths(&present, &paths);
    if !refused.is_empty() {
        return (plan, Err(RestoreError::Unsafe(refused)));
    }
    // The safety snapshot: the working tree as it is, before anything.
    let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|at| at.as_millis()).unwrap_or_default();
    let safety_ref = format!("{REF_ROOT}/{thread}/safety-{at}");
    let (safety_tree, left_out, filtered): (String, BTreeSet<String>, BTreeSet<String>) = match repo.snapshot(deadline).await {
        Ok(taken) => (taken.tree, taken.skipped.into_iter().collect(), taken.filtered),
        Err(err) => return (plan, Err(failed(err.into()))),
    };
    // Nor is a file git keeps through a filter written or removed, by the
    // restore or by its rollback: only what the filter made of it could be,
    // and one the checkpoint left out is no file that was not there.
    match kept_through(repo, &ref_name(thread, from_turn, Phase::Pre), [&target, &safety_tree], &paths, deadline).await {
        Ok(refused) if refused.is_empty() => {}
        Ok(refused) => return (plan, Err(RestoreError::Unsafe(refused.into_iter().collect()))),
        Err(err) => return (plan, Err(failed(err.into()))),
    }
    let safety_commit = match repo.keep(&safety_tree, &safety_ref, &format!("pill rewind safety {thread} before turn {from_turn}{}", node_tag()), &filtered, deadline).await {
        Ok(commit) => commit,
        Err(err) => return (plan, Err(failed(err.into()))),
    };
    if let Err(err) = repo.put_back(&target, &paths, KeepLarge::None, fail_at, deadline).await {
        let why = String::from(err);
        // Rolled back from the snapshot, by its own time; a large file the
        // snapshot left out stays.
        let rolled_back = repo.put_back(&safety_tree, &paths, KeepLarge::Exact(&left_out), None, rollback_by).await.is_ok();
        return (plan, Err(RestoreError::Failed { why, rolled_back }));
    }
    // Their edits are off the disk now: no later plan counts these turns.
    let undone: Vec<u64> = plan.turns.clone();
    let marks: Vec<String> = undone.iter().map(|turn| undone_ref(thread, *turn)).collect();
    if let Err(err) = repo.mark(&marks, &safety_commit, deadline).await {
        let why = String::from(err);
        let rolled_back = repo.put_back(&safety_tree, &paths, KeepLarge::Exact(&left_out), None, rollback_by).await.is_ok();
        return (plan, Err(RestoreError::Failed { why, rolled_back }));
    }
    let _ = prune_in(repo, thread, KEEP_TURNS, Instant::now() + CHECKPOINT_WAIT).await;
    (plan, Ok(Restored { restored: paths, safety_ref: Some(safety_ref), undone }))
}

/// Puts `paths` back as the safety snapshot `safety_ref` has them: a
/// rewind's files undone (the record refused it after the node put them
/// back). A large untracked file the snapshot left out stays.
async fn undo_in(repo: &Repo, thread: &str, safety_ref: &str, paths: &[String], turns: &[u64], deadline: Instant) -> Result<(), String> {
    if !is_safety_ref(thread, safety_ref) {
        return Err(format!("{safety_ref:?} is no safety snapshot of this thread"));
    }
    let Some(tree) = repo.tree_of(safety_ref, deadline).await? else { return Err(format!("no safety snapshot {safety_ref} is kept")) };
    repo.put_back(&tree, paths, KeepLarge::AnyOverLimit, None, deadline).await.map_err(String::from)?;
    // Back on disk: those turns count again.
    let marks: Vec<String> = turns.iter().map(|turn| undone_ref(thread, *turn)).collect();
    repo.drop_refs(&marks, deadline).await.map_err(String::from)
}

// --- the node's side ---------------------------------------------------------

/// A turn whose `pre` checkpoint was taken, until its end marks are kept: a
/// turn that began with no `pre` (its message kept by the node and given
/// later) has none here, so its end is never taken as another turn's.
#[derive(Clone, Debug)]
struct OpenTurn {
    key: u64,
    /// Another thread's turn ran in the same checkout during this one
    /// (checkouts told apart by their top, [`ACTIVE`]).
    overlap: bool,
}

/// Each thread's open turn.
static OPEN: LazyLock<Mutex<HashMap<String, OpenTurn>>> = LazyLock::new(Default::default);
/// Each thread with a turn running now, by its checkout's top: whether or
/// not its `pre` was taken, whoever began it (the hub, the node from what
/// it held, the harness by itself). What tells overlapping turns apart.
static ACTIVE: LazyLock<Mutex<Active>> = LazyLock::new(Default::default);

/// [`ACTIVE`]: each thread's checkout while a turn of it runs, and how many
/// of its turns have ended, so a look begun before an end never marks the
/// ended turn active after it ([`turn_began`]).
#[derive(Default)]
struct Active {
    at: HashMap<String, PathBuf>,
    ends: HashMap<String, u64>,
}
/// One checkpoint of a thread at a time: a turn's `post` (taken off the
/// follow loop) is done before the next turn's `pre`, or a rewind's restore.
static LOCKS: LazyLock<Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>> = LazyLock::new(Default::default);
/// The threads a rewind holds now: no turn of theirs starts, and nothing
/// held for them is given, until it ends.
static REWINDING: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(Default::default);
/// Threads a rewind finished on this node and the hub has not settled yet:
/// what is held for them stays held, until the turn that begins the
/// rewound version (a fork, which drops it), an undo (which lets it go),
/// the hub's next welcome, or its deadline, whichever comes first.
static PENDING: LazyLock<Mutex<HashMap<String, Pending>>> = LazyLock::new(Default::default);
/// Tells one [`Pending`] from the one that replaced it.
static PENDING_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// A rewind the hub has yet to settle ([`PENDING`]).
#[derive(Clone, Debug)]
struct Pending {
    /// Past it, nothing waits on the rewind: the hub's answer was lost, or
    /// it never settled it.
    until: Instant,
    generation: u64,
    /// What it put back, for an undo that names none (the hub never had
    /// the answer): its safety snapshot, paths and undone turns.
    undo: Option<RewindUndo>,
    /// The ids of what was held for the thread when the rewind began: all a
    /// fork drops of it. What came since is kept, for the new version.
    held_before: HashSet<String>,
}
/// How many of each thread's turn starts are past their last look at a
/// rewind and not yet given: a rewind waits for them.
static STARTING: LazyLock<Mutex<HashMap<String, usize>>> = LazyLock::new(Default::default);
/// This node's word in its checkpoints' messages: whose they are, so a
/// sweep never takes another node's.
static NODE_TAG: std::sync::OnceLock<String> = std::sync::OnceLock::new();

fn guard<T>(lock: &'static LazyLock<Mutex<T>>) -> std::sync::MutexGuard<'static, T> {
    lock.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn open_turns() -> std::sync::MutexGuard<'static, HashMap<String, OpenTurn>> {
    guard(&OPEN)
}

/// ` node=<id>`, once the node said who it is; nothing in tests.
fn node_tag() -> String {
    NODE_TAG.get().map(|node| format!(" node={node}")).unwrap_or_default()
}

fn tag_node(node: &Node) {
    let _ = NODE_TAG.set(node.shared.node.to_string());
}

/// The key of a thread's open turn, if one is.
fn open_key(thread: &str) -> Option<u64> {
    open_turns().get(thread).map(|open| open.key)
}

fn lock_of(thread: &str) -> Arc<tokio::sync::Mutex<()>> {
    let mut locks = LOCKS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    locks.entry(thread.to_owned()).or_default().clone()
}

/// The thread's lock, held by a test: its last turn's end being kept.
#[cfg(test)]
pub(crate) async fn hold_for_test(thread: &ThreadId) -> tokio::sync::OwnedMutexGuard<()> {
    lock_of(thread.as_str()).lock_owned().await
}

/// A thread's turn runs in the checkout at `top` from now: every other
/// thread's turn running there, and this one's, ran beside another.
fn activate(thread: &str, top: &Path) {
    activate_unless_ended(thread, top, None);
}

/// [`activate`], unless a turn of the thread ended since `ends` were
/// counted (`Some`): its look at the checkout came too late.
fn activate_unless_ended(thread: &str, top: &Path, ends: Option<u64>) {
    let mut active = guard(&ACTIVE);
    if ends.is_some_and(|ends| active.ends.get(thread).copied().unwrap_or(0) != ends) {
        return;
    }
    let others: Vec<String> = active.at.iter().filter(|(other, at)| other.as_str() != thread && at.as_path() == top).map(|(other, _)| other.clone()).collect();
    active.at.insert(thread.to_owned(), top.to_path_buf());
    drop(active);
    if others.is_empty() {
        return;
    }
    let mut open = open_turns();
    for other in others.iter().map(String::as_str).chain(std::iter::once(thread)) {
        if let Some(turn) = open.get_mut(other) {
            turn.overlap = true;
        }
    }
}

/// The thread's turn no longer runs: its checkout is not active for it,
/// and a look at it begun before now never marks it so again.
fn deactivate(thread: &str) {
    let mut active = guard(&ACTIVE);
    active.at.remove(thread);
    *active.ends.entry(thread.to_owned()).or_default() += 1;
}

/// How many of the thread's turns have ended ([`Active::ends`]).
fn ends_of(thread: &str) -> u64 {
    guard(&ACTIVE).ends.get(thread).copied().unwrap_or(0)
}

/// Whether another thread's turn runs in the checkout at `top` now.
fn others_active(thread: &str, top: &Path) -> bool {
    guard(&ACTIVE).at.iter().any(|(other, at)| other.as_str() != thread && at.as_path() == top)
}

/// The thread's turn that `pre_turn` looked at was never given: its
/// checkout is not active for it ([`turn_not_given`] lets its checkpoint go
/// too, where one was taken).
pub fn turn_not_begun(row: &ThreadRow) {
    deactivate(row.thread.as_str());
}

/// Whether a rewind holds the thread now.
pub fn rewinding(thread: &ThreadId) -> bool {
    guard(&REWINDING).contains(thread.as_str())
}

/// Whether what is held for the thread waits for the hub to settle a
/// rewind ([`PENDING`]): one past its deadline is let go here.
pub fn rewind_pending(thread: &ThreadId) -> bool {
    let mut pending = guard(&PENDING);
    let live = pending.get(thread.as_str()).map(|entry| entry.until > Instant::now());
    if live == Some(false) {
        pending.remove(thread.as_str());
    }
    live == Some(true)
}

/// The turn that begins the rewound version started (a fork): what was
/// held is dropped there, and the thread is no longer waited on.
pub fn rewind_settled(thread: &ThreadId) {
    guard(&PENDING).remove(thread.as_str());
}

/// What was held for the thread when the rewind the hub has yet to settle
/// began: all of what is held a fork drops. None with no rewind pending
/// (an edit's fork drops all of it).
pub fn held_before_rewind(thread: &ThreadId) -> Option<HashSet<String>> {
    if !rewind_pending(thread) {
        return None;
    }
    guard(&PENDING).get(thread.as_str()).map(|entry| entry.held_before.clone())
}

/// A rewind finished: what is held for the thread waits for the hub to
/// settle it, at most `wait`, then is looked at again.
fn set_pending(node: &Arc<Node>, thread: &ThreadId, wait: Duration, undo: Option<RewindUndo>, held_before: HashSet<String>) {
    let generation = PENDING_GEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
    guard(&PENDING).insert(thread.as_str().to_owned(), Pending { until: Instant::now() + wait, generation, undo, held_before });
    let (node, thread) = (node.clone(), thread.clone());
    tokio::spawn(async move {
        tokio::time::sleep(wait).await;
        let mut pending = guard(&PENDING);
        if pending.get(thread.as_str()).is_some_and(|entry| entry.generation == generation) {
            pending.remove(thread.as_str());
            drop(pending);
            tracing::info!(%thread, "the hub never settled a rewind: what was held for it goes on");
            crate::threads::note(&node, &thread, crate::threads::Note::Look);
        }
    });
}

/// What a pending rewind put back, for an undo that names none.
fn pending_undo(thread: &str) -> Option<RewindUndo> {
    guard(&PENDING).get(thread).and_then(|entry| entry.undo.clone())
}

/// The hub welcomed this node (again): any rewind it had yet to settle is
/// settled now (it lost track of it, or restarted), and what was held for
/// it is looked at again.
pub fn hub_welcomed(node: &Arc<Node>) {
    let gone: Vec<String> = guard(&PENDING).drain().map(|(thread, _)| thread).collect();
    for thread in gone {
        if let Ok(thread) = thread.parse::<ThreadId>() {
            crate::threads::note(node, &thread, crate::threads::Note::Look);
        }
    }
}

/// Whether a turn start of the thread waits now: a rewind holds it, or,
/// for any start but the one that begins the rewound version (`fork`), the
/// hub has yet to settle one (that start is of the version set aside).
pub fn holds_start(thread: &ThreadId, fork: bool) -> bool {
    rewinding(thread) || (!fork && rewind_pending(thread))
}

/// A turn start of the thread past its last look at a rewind, until given
/// (dropped): a rewind waits for it ([`crate::drive::stop_for_rewind`]).
pub struct Starting(String);

impl Starting {
    pub fn enter(thread: &ThreadId) -> Starting {
        *guard(&STARTING).entry(thread.as_str().to_owned()).or_default() += 1;
        Starting(thread.as_str().to_owned())
    }
}

impl Drop for Starting {
    fn drop(&mut self) {
        let mut starting = guard(&STARTING);
        if let Some(count) = starting.get_mut(&self.0) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                starting.remove(&self.0);
            }
        }
    }
}

/// Whether a turn start of the thread is under way now ([`Starting`]).
pub fn starting(thread: &ThreadId) -> bool {
    guard(&STARTING).contains_key(thread.as_str())
}

/// Waits while a rewind holds the thread's start ([`holds_start`]), at
/// most `limit`, or until `stopped` says the wait is over: whether the
/// thread is free.
pub async fn wait_while_rewinding(thread: &ThreadId, fork: bool, limit: Duration, stopped: &mut crate::staging::Stopped) -> bool {
    let until = tokio::time::Instant::now() + limit;
    while holds_start(thread, fork) {
        if tokio::time::Instant::now() >= until || stopped.is_stopped() {
            return false;
        }
        tokio::select! {
            () = tokio::time::sleep(Duration::from_millis(50)) => {}
            () = stopped.wait() => {}
        }
    }
    true
}

/// A rewind's hold on a thread, let go (and what waited told to look
/// again) when dropped.
struct RewindHold {
    node: Arc<Node>,
    thread: ThreadId,
}

impl RewindHold {
    /// The thread held, unless another rewind holds it already.
    fn take(node: &Arc<Node>, thread: &ThreadId) -> Option<RewindHold> {
        guard(&REWINDING).insert(thread.as_str().to_owned()).then(|| RewindHold { node: node.clone(), thread: thread.clone() })
    }
}

impl Drop for RewindHold {
    fn drop(&mut self) {
        guard(&REWINDING).remove(self.thread.as_str());
        crate::threads::note(&self.node, &self.thread, crate::threads::Note::Look);
    }
}

/// A thread's folder on this machine: none for a thread with none.
fn folder_of(row: &ThreadRow) -> Option<PathBuf> {
    let folder = row.folder.trim();
    (!folder.is_empty()).then(|| expand(folder))
}

/// The thread's folder where its files are checkpointed and put back: none
/// for a thread that runs in an Isolated VM or under one that does, or where
/// that cannot be told ([`crate::node::Shared::isolated_or_under_isolated`]).
/// The VM writes the folder, whose `.git/config` and attributes name programs
/// git starts (a filter, as files are added), and this git would run them
/// outside the VM. Such a thread is as one in no checkout: its conversation
/// alone is rewound.
///
/// What is above it is asked of the store, off the runtime ([`aside`]): a
/// thread's follower asks as a turn begins.
fn checkpoint_folder(shared: &crate::node::Shared, row: &ThreadRow) -> Option<PathBuf> {
    folder_of(row).filter(|_| !aside(|| shared.isolated_or_under_isolated(&row.thread)).unwrap_or(true))
}

/// How long [`left_to_vm`] waits: as a rewind does, for a turn's end is an
/// opened repository, its `post` and its end marks, which together may take
/// longer than the one [`CHECKPOINT_WAIT`] each is bounded by.
pub const LEFT_TO_VM_WAIT: Duration = CHECKPOINT_WAIT.saturating_mul(2);

/// A thread's folder is a VM's to write from now: what this machine's git
/// still does there for a turn of it (its end being kept, its checkout looked
/// for) is waited for, at most [`LEFT_TO_VM_WAIT`], and no end is kept later.
/// False where git was still at it after that.
pub async fn left_to_vm(thread: &ThreadId) -> bool {
    left_to_vm_within(thread, LEFT_TO_VM_WAIT).await
}

/// [`left_to_vm`], waiting at most `wait`.
pub(crate) async fn left_to_vm_within(thread: &ThreadId, wait: Duration) -> bool {
    let lock = lock_of(thread.as_str());
    let one = tokio::time::timeout(wait, lock.lock()).await;
    open_turns().remove(thread.as_str());
    one.is_ok()
}

/// The last transcript piece the node gave the thread, as its merge keeps it.
fn last_seq(node: &Node, thread: &ThreadId) -> u64 {
    aside(|| node.store().thread(thread)).ok().flatten().and_then(|row| serde_json::from_str::<MergeState>(&row.merge).ok()).map_or(0, |state| state.seq)
}

/// The turn's `pre` checkpoint, just before its prompt reaches the harness,
/// keyed by the last transcript piece before it: whether one was taken.
/// Its checkout is marked active (for overlaps) whether or not it was.
/// Nothing (and no word of git) where the thread has no folder, its folder
/// is in no checkout or it runs in an Isolated VM; given up quietly past [`CHECKPOINT_WAIT`],
/// waiting for the last turn's end marks included.
pub async fn pre_turn(node: &Arc<Node>, row: &ThreadRow) -> bool {
    tag_node(node);
    let thread = row.thread.as_str().to_owned();
    let lock = lock_of(&thread);
    let Some(folder) = checkpoint_folder(&node.shared, row) else {
        // Its last turn may have run on the machine.
        let _ = left_to_vm_within(&row.thread, CHECKPOINT_WAIT).await;
        return false;
    };
    let key = last_seq(node, &row.thread);
    let deadline = Instant::now() + CHECKPOINT_WAIT;
    let work = async {
        // The last turn's end marks, should they still be being kept, first.
        let _one = lock.lock().await;
        // Come under an Isolated VM since ([`left_to_vm`]).
        if checkpoint_folder(&node.shared, row).is_none() {
            return Taken::NotGit;
        }
        let Some(repo) = Repo::open(&folder).await else { return Taken::NotGit };
        activate(&thread, &repo.top);
        let taken = take_in(&repo, &thread, key, Phase::Pre, deadline).await;
        if matches!(taken, Taken::Done(_)) {
            let overlap = others_active(&thread, &repo.top);
            open_turns().insert(thread.clone(), OpenTurn { key, overlap });
        }
        taken
    };
    let taken = tokio::time::timeout(CHECKPOINT_WAIT, work).await.unwrap_or(Taken::TimedOut);
    match taken {
        Taken::Done(checkpoint) => {
            if !checkpoint.skipped_large_files.is_empty() {
                tracing::debug!(thread = %row.thread, skipped = ?checkpoint.skipped_large_files, "files too large for a checkpoint, or written by a filter not run for one, were left out");
            }
            true
        }
        Taken::NotGit => false,
        Taken::TimedOut => {
            tracing::debug!(thread = %row.thread, timed_out = true, "a turn's checkpoint took too long: the turn goes on without one");
            false
        }
        Taken::Failed(why) => {
            tracing::debug!(thread = %row.thread, %why, "a turn's checkpoint could not be taken: the turn goes on without one");
            false
        }
    }
}

/// A turn began that `pre_turn` never saw (the node gave what it held, or
/// the harness woke by itself): its checkout is marked active, so a turn of
/// another thread there is told it ran beside it. Nothing (and no word of
/// git) where [`checkpoint_folder`] gives no folder, looked at again under the
/// thread's lock: [`left_to_vm`] waits for a look under way.
pub fn turn_began(node: &Arc<Node>, row: &ThreadRow) {
    let thread = row.thread.as_str().to_owned();
    if guard(&ACTIVE).at.contains_key(&thread) {
        return;
    }
    if checkpoint_folder(&node.shared, row).is_none() {
        return;
    }
    // A turn that ends before its checkout is found is never marked active.
    let ends = ends_of(&thread);
    let lock = lock_of(&thread);
    let (shared, row) = (node.shared.clone(), row.clone());
    tokio::spawn(async move {
        let _one = lock.lock_owned().await;
        // Come under an Isolated VM since ([`left_to_vm`]).
        let Some(folder) = checkpoint_folder(&shared, &row) else { return };
        let Ok(Some(repo)) = tokio::time::timeout(CHECKPOINT_WAIT, Repo::open(&folder)).await else { return };
        activate_unless_ended(&thread, &repo.top, Some(ends));
    });
}

/// The turn whose `pre` was just taken never began (stopped, or the engine
/// had it already): its checkpoint is let go, unless a turn taken again
/// meanwhile has the same key. Kept, with no word of git, where
/// [`checkpoint_folder`] gives no folder, then or once it is its turn.
pub fn turn_not_given(node: &Arc<Node>, row: &ThreadRow) {
    let thread = row.thread.as_str().to_owned();
    deactivate(&thread);
    let Some(open) = open_turns().remove(&thread) else { return };
    if checkpoint_folder(&node.shared, row).is_none() {
        return;
    }
    let lock = lock_of(&thread);
    let (shared, row) = (node.shared.clone(), row.clone());
    tokio::spawn(async move {
        let _one = lock.lock_owned().await;
        if open_key(&thread) == Some(open.key) {
            return;
        }
        // Come under an Isolated VM since ([`left_to_vm`]).
        let Some(folder) = checkpoint_folder(&shared, &row) else { return };
        let Some(repo) = Repo::open(&folder).await else { return };
        let deadline = Instant::now() + CHECKPOINT_WAIT;
        let prefix = format!("{REF_ROOT}/{thread}/{}/", open.key);
        if let Ok(refs) = repo.refs_of(&thread, deadline).await {
            let gone: Vec<String> = refs.into_iter().filter(|reference| reference.starts_with(&prefix)).collect();
            let _ = repo.drop_refs(&gone, deadline).await;
        }
    });
}

/// The open turn's `post` checkpoint and end marks, in an opened
/// repository, by [`CHECKPOINT_WAIT`] (the caller holds the thread's lock).
async fn close_turn(repo: &Repo, thread: &str, open: &OpenTurn, end_seq: u64) -> Taken {
    let deadline = Instant::now() + CHECKPOINT_WAIT;
    let taken = take_in(repo, thread, open.key, Phase::Post, deadline).await;
    close_marks(repo, thread, open.key, &taken, Some(end_seq), open.overlap).await;
    taken
}

/// The open turn is no longer open: once its end marks are kept, and only
/// if it is still the same turn.
fn close_open(thread: &str, key: u64) {
    let mut open = open_turns();
    if open.get(thread).is_some_and(|turn| turn.key == key) {
        open.remove(thread);
    }
}

/// The turn ended at transcript piece `end_seq`: its `post` checkpoint and
/// end marks, taken off the caller's loop (the next turn's `pre` waits for
/// them). It stays open until its end is kept, so a read meanwhile still
/// finds it.
pub fn post_turn(row: &ThreadRow, end_seq: u64) {
    let thread = row.thread.as_str().to_owned();
    deactivate(&thread);
    let Some(open) = open_turns().get(&thread).cloned() else { return };
    let Some(folder) = folder_of(row) else {
        close_open(&thread, open.key);
        return;
    };
    let lock = lock_of(&thread);
    // Held from now, so no `pre` of a turn after this one comes first.
    let held = lock.clone().try_lock_owned().ok();
    tokio::spawn(async move {
        let _one = match held {
            Some(held) => held,
            None => lock.lock_owned().await,
        };
        // Overlaps found since it opened ride along. Closed meanwhile (a
        // rewind took its end under the lock, or the thread was removed):
        // never closed again. Replaced by a newer turn: closed, unless its
        // end is kept already.
        let (open, replaced) = match open_turns().get(&thread).cloned() {
            Some(now) if now.key == open.key => (now, false),
            Some(now) if now.key > open.key => (open, true),
            _ => return,
        };
        if let Some(repo) = Repo::open(&folder).await {
            if replaced {
                let kept = match repo.marks(&thread, Instant::now() + CHECKPOINT_WAIT).await {
                    Ok(marks) => marks.ends.contains_key(&open.key),
                    Err(_) => true,
                };
                if kept {
                    return;
                }
            }
            match close_turn(&repo, &thread, &open, end_seq).await {
                Taken::Done(_) | Taken::NotGit => {}
                Taken::TimedOut => tracing::debug!(%thread, timed_out = true, "a turn's end checkpoint took too long: its end is kept"),
                Taken::Failed(why) => tracing::debug!(%thread, %why, "a turn's end checkpoint could not be taken: its end is kept"),
            }
        }
        close_open(&thread, open.key);
    });
}

/// A frame for a rewind order, with nothing in it yet.
fn rewind_frame(id: &str, thread: &ThreadId) -> RewindFrame {
    RewindFrame::to(id, thread.clone())
}

/// What a plan says of the files, on a frame.
fn with_plan(frame: RewindFrame, plan: &RewindPlan) -> RewindFrame {
    RewindFrame {
        has_git_checkpoints: plan.has_git_checkpoints,
        affected_files: plan
            .affected_files
            .iter()
            .map(|file| RewindFile { path: file.path.clone(), status: file.status.clone(), additions: file.additions, deletions: file.deletions, external_conflict: file.external_conflict })
            .collect(),
        skipped_large_files: plan.skipped_large_files.clone(),
        checkpoint_turns: plan.checkpoint_turns(),
        undone_after: plan.undone_after,
        rests_on_undone: plan.rests_on_undone,
        ..frame
    }
}

/// What rewinding a thread to its message would do to its files. A thread
/// with no folder, one in no checkout or one in an Isolated VM says it has
/// no checkpoints; one whose folder git cannot read says why.
pub async fn read_rewind(node: &Arc<Node>, order: &ReadRewind) -> RewindFrame {
    let base = rewind_frame(&order.id, &order.thread);
    let row = match aside(|| node.store().thread(&order.thread)) {
        Ok(Some(row)) => row,
        Ok(None) => return RewindFrame { error: Some(format!("thread {} is not on this node", order.thread)), ..base },
        Err(err) => return RewindFrame { error: Some(err.to_string()), ..base },
    };
    let shown = Shown::of(order.versions.clone(), order.version);
    match preview_at(checkpoint_folder(&node.shared, &row).as_deref(), row.thread.as_str(), order.message_seq, &shown).await {
        Ok(plan) => with_plan(base, &plan),
        Err(why) => RewindFrame { error: Some(why), ..base },
    }
}

/// A thread rewound to its message, all of it within [`REWIND_BUDGET`]:
/// held first (no turn of it starts, nothing held for it is given), its
/// turn stopped and waited for (and any start of one under way), that
/// turn's end checkpoint taken, then, with `restore_files`, the files its
/// turns touched since put back (a safety snapshot first, rolled back from
/// on failure) and those turns marked undone. Refused, nothing put back,
/// where someone else changed a file since (unless `confirm_conflicts`),
/// where one could not be put back safely, or where git cannot read the
/// folder. Done, what is held for the thread stays held until the hub
/// settles the rewind: the turn beginning the rewound version drops it, an
/// undo (the record refused) lets it go. The harness session is left to
/// the hub: the next turn starts it afresh with the rewound conversation
/// (a fork), in whichever harness. An `undo` order puts a refused rewind's
/// files back from its safety snapshot and clears its undone marks.
pub async fn rewind(node: &Arc<Node>, order: &RewindOrder) -> RewindFrame {
    tag_node(node);
    let started = Instant::now();
    let deadline = started + REWIND_BUDGET;
    let base = rewind_frame(&order.id, &order.thread);
    let refuse = |why: String| RewindFrame { error: Some(why), rolled_back: true, ..rewind_frame(&order.id, &order.thread) };
    let row = match aside(|| node.store().thread(&order.thread)) {
        Ok(Some(row)) => row,
        Ok(None) => return refuse(format!("thread {} is not on this node", order.thread)),
        Err(err) => return refuse(err.to_string()),
    };
    let thread = row.thread.as_str().to_owned();
    if let Some(undo) = &order.undo {
        return undo_rewind(node, &row, undo, base, deadline).await;
    }
    let Some(_hold) = RewindHold::take(node, &row.thread) else { return refuse("a rewind of this thread is already under way".into()) };
    // What is held for the thread now goes with the version set aside;
    // whatever comes from here on is kept for the rewound one.
    let held_before = crate::threads::held_ids(node, &row.thread).await;
    // The conversation alone: its turn stopped, what is held for it kept
    // from being given until the hub settles the rewind, and nothing of
    // the files read or touched. Quick: the hub waits a few seconds for it.
    if !order.restore_files {
        if !crate::drive::stop_for_rewind(node, &row.thread, CHAT_ONLY_STOP_WAIT).await {
            return refuse("the thread's turn did not stop in time".into());
        }
        set_pending(node, &row.thread, PENDING_CHAT_ONLY, None, held_before);
        return base;
    }
    if !crate::drive::stop_for_rewind(node, &row.thread, REWIND_STOP_WAIT).await {
        return refuse("the thread's turn did not stop in time: nothing was put back".into());
    }
    let lock = lock_of(&thread);
    let Ok(_one) = tokio::time::timeout(CHECKPOINT_WAIT * 2, lock.lock_owned()).await else { return refuse("the thread's last checkpoint is still being taken: nothing was put back".into()) };
    let open = open_turns().get(&thread).cloned();
    // Whatever the files, what is held for the old version waits for the
    // hub to settle the rewind; what was put back is kept with it, for an
    // undo that names none (the hub never had this answer).
    let done = |frame: RewindFrame| {
        let undo = frame.safety_ref.clone().map(|safety_ref| RewindUndo { safety_ref: Some(safety_ref), paths: frame.restored.clone(), turns: frame.undone_turns.clone() });
        set_pending(node, &row.thread, PENDING_FILES, undo, held_before.clone());
        frame
    };
    let Some(folder) = checkpoint_folder(&node.shared, &row) else { return done(base) };
    if !fit_id(&thread) {
        return done(base);
    }
    let repo = match Repo::probe(&folder).await {
        Opened::NotGit => return done(base),
        Opened::Failed(why) => return refuse(format!("git could not read the thread's folder, so its files were not put back: {why}")),
        Opened::Repo(repo) => repo,
    };
    // The stopped turn's end: its `post`, so what it did is known.
    if let Some(open) = &open {
        close_turn(&repo, &thread, open, last_seq(node, &row.thread)).await;
        close_open(&thread, open.key);
    }
    let shown = Shown::of(order.versions.clone(), order.version);
    let at = match turn_in(&repo, &thread, order.message_seq, &shown, Instant::now() + READ_WAIT).await {
        Ok(Some(at)) => at,
        Ok(None) => return done(base),
        Err(err) => return refuse(format!("the thread's checkpoints could not be read, so its files were not put back: {}", String::from(err))),
    };
    // The conversation there rests on turns whose files an earlier rewind
    // put back: no restore matches it, so none is made.
    if at.rests_on_undone {
        return RewindFrame { rests_on_undone: true, ..refuse(UNDONE_LINEAGE.into()) };
    }
    let restore_by = deadline.checked_sub(ROLLBACK_RESERVE).unwrap_or(deadline).max(Instant::now());
    let (plan, restored) = restore_in(&repo, &thread, at.turn, order.confirm_conflicts, None, restore_by, deadline).await;
    let frame = with_plan(base, &plan);
    match restored {
        Ok(restored) => done(RewindFrame { restored: restored.restored, safety_ref: restored.safety_ref, undone_turns: restored.undone, ..frame }),
        Err(RestoreError::Conflicts(paths)) => RewindFrame { conflicts: paths, ..frame },
        Err(err @ RestoreError::Unsafe(_)) => RewindFrame { error: Some(err.to_string()), rolled_back: true, ..frame },
        Err(RestoreError::Failed { why, rolled_back }) => RewindFrame { error: Some(why), rolled_back, ..frame },
    }
}

/// Why a rewind that would put files back is refused where the
/// conversation at its message rests on turns an earlier rewind put back.
pub const UNDONE_LINEAGE: &str = "the conversation at this message rests on turns whose files an earlier rewind already put back, so its files cannot be put back to match it: nothing was put back. Rewind with `restore_files` false to rewind the conversation alone";

/// A rewind the record refused: its files put back from its safety
/// snapshot (where it put any back), its undone marks cleared, and what is
/// held for the thread let go. An undo that names nothing (the hub lost the
/// rewind's answer) undoes what the rewind pending here put back, once it
/// is done. Where [`checkpoint_folder`] gives no folder, before the thread's
/// lock is waited for or once it is had, what is held is let go and no file
/// is put back.
async fn undo_rewind(node: &Arc<Node>, row: &ThreadRow, undo: &RewindUndo, base: RewindFrame, deadline: Instant) -> RewindFrame {
    let released = |frame: RewindFrame| {
        guard(&PENDING).remove(row.thread.as_str());
        crate::threads::note(node, &row.thread, crate::threads::Note::Look);
        frame
    };
    let names_nothing = undo.safety_ref.is_none() && undo.paths.is_empty() && undo.turns.is_empty();
    let undo = if names_nothing {
        // A rewind still under way here is let finish first.
        while rewinding(&row.thread) && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        pending_undo(row.thread.as_str()).unwrap_or_else(|| undo.clone())
    } else {
        undo.clone()
    };
    let Some(safety_ref) = undo.safety_ref.as_deref().filter(|_| !undo.paths.is_empty() || !undo.turns.is_empty()) else { return released(RewindFrame { rolled_back: true, ..base }) };
    if checkpoint_folder(&node.shared, row).is_none() {
        return released(base);
    }
    let lock = lock_of(row.thread.as_str());
    let wait = deadline.checked_duration_since(Instant::now()).unwrap_or_default();
    let Ok(_one) = tokio::time::timeout(wait, lock.lock_owned()).await else {
        return released(RewindFrame { error: Some("the thread's checkpoints stayed busy: its files were not put back".into()), safety_ref: Some(safety_ref.to_owned()), ..base });
    };
    // Come under an Isolated VM since ([`left_to_vm`]).
    let Some(folder) = checkpoint_folder(&node.shared, row) else { return released(base) };
    let repo = match Repo::probe(&folder).await {
        Opened::Repo(repo) => repo,
        Opened::NotGit => return released(RewindFrame { error: Some("the thread's folder is in no checkout now".into()), ..base }),
        Opened::Failed(why) => return released(RewindFrame { error: Some(why), ..base }),
    };
    match undo_in(&repo, row.thread.as_str(), safety_ref, &undo.paths, &undo.turns, deadline).await {
        Ok(()) => released(RewindFrame { restored: undo.paths.clone(), safety_ref: Some(safety_ref.to_owned()), rolled_back: true, ..base }),
        Err(why) => released(RewindFrame { error: Some(why), safety_ref: Some(safety_ref.to_owned()), ..base }),
    }
}

/// A thread about to be removed: its checkpoints let go, from its folder's
/// repository and, for a thread with a worktree of its own, from the
/// repository that worktree is of (refs are the repository's, all its
/// worktrees'), before the worktree goes. Taken under the thread's lock
/// (no end marks of its last turn come after), bounded; quietly nothing
/// where neither is a checkout. No git runs for a thread that is in an
/// Isolated VM or under one, or comes to be while this waits for its lock,
/// nor for any thread where a VM writes ([`a_vm_writes`]). Where its refs were
/// not let go, for that or for want of time, the place is kept for
/// [`sweep_orphans`], which takes them once no VM writes there; not one found
/// to be gone, which holds none.
pub async fn forget_for_removal(node: &Arc<Node>, thread: &ThreadId, row: Option<&ThreadRow>) {
    deactivate(thread.as_str());
    guard(&PENDING).remove(thread.as_str());
    if !fit_id(thread.as_str()) {
        open_turns().remove(thread.as_str());
        return;
    }
    let mut places: Vec<PathBuf> = row.and_then(folder_of).into_iter().collect();
    match aside(|| node.store().worktree(thread)) {
        Ok(Some(worktree)) => places.push(expand(&worktree.repo_root)),
        Ok(None) => {}
        Err(err) => tracing::warn!(%thread, error = %err, "where a removed thread's worktree was made from could not be read: its file checkpoints may stay there"),
    }
    if in_a_vm(node, thread) {
        open_turns().remove(thread.as_str());
        defer_sweeps(node, thread, &places);
        return;
    }
    let lock = lock_of(thread.as_str());
    // Those its refs are in still.
    let mut left = places.clone();
    let work = async {
        let _one = lock.lock().await;
        open_turns().remove(thread.as_str());
        // Come under an Isolated VM since ([`left_to_vm`]).
        if in_a_vm(node, thread) {
            return;
        }
        let mut looks = VmLooks::default();
        for place in places {
            let gone = match looks.reach(node, &place).await {
                // Another thread's VM may write where this one worked.
                Reach::Protected => continue,
                Reach::Missing => true,
                Reach::Safe => match Repo::probe(&place).await {
                    Opened::NotGit => true,
                    Opened::Failed(_) => false,
                    Opened::Repo(repo) => {
                        let deadline = Instant::now() + CHECKPOINT_WAIT;
                        match repo.refs_of(thread.as_str(), deadline).await {
                            Ok(refs) => repo.drop_refs(&refs, deadline).await.is_ok(),
                            Err(_) => false,
                        }
                    }
                },
            };
            if gone {
                left.retain(|other| *other != place);
            }
        }
    };
    if tokio::time::timeout(CHECKPOINT_WAIT * 4, work).await.is_err() {
        open_turns().remove(thread.as_str());
    }
    defer_sweeps(node, thread, &left);
}

/// `places`, where the checkpoints of `thread`, being removed, are still, kept
/// for [`sweep_orphans`]. Nothing of them is read.
fn defer_sweeps(node: &Node, thread: &ThreadId, places: &[PathBuf]) {
    let named: Vec<String> = places.iter().filter_map(|place| deferred_as(place)).collect();
    if named.is_empty() {
        return;
    }
    if let Err(err) = aside(|| node.store().defer_sweeps(thread, &named)) {
        tracing::warn!(places = ?named, error = %err, "where a removed thread's file checkpoints are could not be kept: they may stay there");
    }
}

/// The name `place` is kept under for a later sweep: one for each way to write
/// it with a `.` or a last `/`.
fn deferred_as(place: &Path) -> Option<String> {
    place.components().collect::<PathBuf>().to_str().map(str::to_owned)
}

/// Whether `thread`, being removed, runs in an Isolated VM or under one that
/// does, or a VM it had is here still ([`crate::vm::VmManager::left_keys`]), or
/// any of that cannot be told: no git of this machine's runs for it. Its row
/// may be gone by now, and then [`VmLooks`], which goes by the threads there
/// are, says nothing of its own VM: this does. It reads the disk, off the
/// runtime ([`aside`]).
pub(crate) fn in_a_vm(node: &Node, thread: &ThreadId) -> bool {
    aside(|| node.shared.isolated_or_under_isolated(thread).unwrap_or(true) || node.shared.vm.left_keys().is_none_or(|keys| keys.contains(thread.as_str())))
}

/// How long one look at the disk of [`VmLooks`] is waited on.
const VM_LOOK_WAIT: Duration = Duration::from_secs(3);

/// The looks at the disk of [`VmLooks`], bounded as every read macOS may
/// hold is ([`crate::fs_probe`]). Apart from the node's own: one held here
/// for the repository a folder leads to says nothing of whether the folder
/// itself reads, which a thread's start asks under the same key, and takes
/// no thread from those.
fn vm_looks() -> &'static Probes {
    static LOOKS: LazyLock<Probes> = LazyLock::new(|| Probes::new(MAX_HELD));
    &LOOKS
}

/// Whether an Isolated VM writes `place` or the repository it is in, as the
/// threads stand now ([`VmLooks::reach`]), or it is not there to be told of:
/// it may be back by the time git is run in it.
pub(crate) async fn a_vm_writes(node: &Node, place: &Path) -> bool {
    VmLooks::default().reach(node, place).await != Reach::Safe
}

/// Whether an Isolated VM writes `place`, or the repository it is in where it
/// is there, as the threads stand now ([`VmLooks::reach`]). For what runs no
/// git in it.
pub(crate) async fn a_vm_writes_if_there(node: &Node, place: &Path) -> bool {
    VmLooks::default().reach(node, place).await == Reach::Protected
}

/// Whether an Isolated VM writes in the folder `place` itself, whatever
/// repository its `.git` names ([`overlaps`]), as the threads stand now. For what
/// runs no git in it.
pub(crate) async fn a_vm_writes_in(node: &Node, place: &Path) -> bool {
    let mut looks = VmLooks::default();
    !looks.look(node, place).await || looks.told(node, place, overlaps).await == Reach::Protected
}

/// [`a_vm_writes_in`], of the Isolated VMs of other threads than `excluding`:
/// for one whose own is known to be ended. One above it counts as any other.
pub(crate) async fn a_vm_writes_in_other(node: &Node, place: &Path, excluding: &ThreadId) -> bool {
    let mut looks = VmLooks::default();
    if !looks.look(node, place).await {
        return true;
    }
    looks.kept.remove(excluding);
    looks.told(node, place, overlaps).await == Reach::Protected
}

/// How a place stands to the folders Isolated VMs write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reach {
    /// None writes it, or the repository it is in.
    Safe,
    /// One does, or that cannot be told: no git runs there.
    Protected,
    /// It is not there, and none writes where it was: there is nothing in it to
    /// let go, and no git runs there.
    Missing,
}

/// Where the Isolated VMs write, looked at anew for each place git is to run
/// in: a thread may come to run in one between two. What has not changed since
/// the last look is not read again, so one of these serves a whole sweep: a
/// task's ([`VmLooks::reach`]), or, off Tokio, the retention sweep's
/// ([`VmLooks::look_sync`]).
#[derive(Default)]
pub(crate) struct VmLooks {
    /// The threads as last read, and the store's version then
    /// ([`crate::store::Store::walks_version`]).
    threads: Arc<Vec<ThreadLine>>,
    version: Option<i64>,
    /// Their ids.
    here: Arc<HashSet<String>>,
    /// Those [`in_a_vm`] at the last look.
    kept: HashSet<ThreadId>,
    /// The ids of all that run in an Isolated VM themselves, here or not, at the
    /// last look: none where that was not [`VmLooks::look_sync`]'s, or failed.
    direct: Option<HashSet<String>>,
    /// The folders of those, as named, and where they really are, where all of
    /// them were there: one that was not may be made since, elsewhere by a link.
    really: Option<(BTreeSet<PathBuf>, Arc<Vec<PathBuf>>)>,
    /// What was warned of already.
    warned: HashSet<Untold>,
}

/// Why it cannot be told where the Isolated VMs write.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Untold {
    /// The threads could not be read.
    Threads,
    /// Which of them are kept in one.
    Kept,
    /// Where the folder of a thread in one really is.
    Folder,
    /// A look at the disk was held, refused or lost.
    Held,
}

impl VmLooks {
    /// How `place` stands to the Isolated VMs, as the threads stand now:
    /// protected where it or the repository it is in is in the folder of a thread
    /// [`in_a_vm`], or that folder is in the repository's git folder. Links are
    /// followed. The disk is read off Tokio and waited on at most
    /// [`VM_LOOK_WAIT`] a look, and not at all where no thread is in a VM: any
    /// place is safe then, there or not. Protected, and warned of, where any of
    /// it cannot be told: the threads cannot be read, or a look is held, refused
    /// or fails. No git is run.
    async fn reach(&mut self, node: &Node, place: &Path) -> Reach {
        if self.look(node, place).await { self.told(node, place, leads_into).await } else { Reach::Protected }
    }

    /// Looks at the threads, and at which of them are [`in_a_vm`], as they stand
    /// now, for `place`. False where the store does not say, or which are kept in
    /// one does not read.
    async fn look(&mut self, node: &Node, place: &Path) -> bool {
        let (shared, before) = (node.shared.clone(), (self.version, self.threads.clone()));
        let looked = tokio::task::spawn_blocking(move || {
            let (version, threads) = threads_now(&shared.store, before)?;
            let kept = shared.isolated_among(&threads).map_err(kept_untold)?;
            Ok((version, threads, kept))
        });
        let looked = looked.await.unwrap_or_else(|err| Err((Untold::Threads, format!("the threads could not be read: {err}"))));
        self.looked(place, looked.map(|(version, threads, kept)| (version, threads, kept, None)))
    }

    /// [`VmLooks::look`] off Tokio, and with no node running: of the threads in
    /// `store`, those kept in an Isolated VM on the node whose folder is `data`,
    /// but for those whose VM `is_over` says will write no more, and those of
    /// `live_vms`, which have one now, and of `left_vms`, one of which may not have
    /// ended: asked after `is_over`, for a VM that ended no sooner than that. Where
    /// it cannot tell of each (an error, with those it can), no VM is over: one let
    /// out is kept in no more, and only those it tells of say that.
    pub(crate) fn look_sync(&mut self, data: &Path, store: &Store, live_vms: &HashSet<String>, is_over: impl Fn(&str) -> bool, left_vms: impl FnOnce() -> Result<HashSet<String>, HashSet<String>>, place: &Path) -> bool {
        let looked = threads_now(store, (self.version, self.threads.clone())).and_then(|(version, threads)| {
            let (over, mut direct): (HashSet<String>, HashSet<String>) = crate::vm::isolated_keys_at(data).map_err(kept_untold)?.into_iter().partition(|key| is_over(key));
            direct.extend(live_vms.iter().cloned());
            direct.extend(left_vms().unwrap_or_else(|mut told| {
                told.extend(over);
                told
            }));
            let kept = crate::node::isolated_among_with(&threads, &direct);
            Ok((version, threads, kept, Some(direct)))
        });
        self.looked(place, looked)
    }

    /// Keeps what a look at the threads found; whether it told.
    fn looked(&mut self, place: &Path, looked: Result<Looked, (Untold, String)>) -> bool {
        self.direct = None;
        let (version, threads, kept, direct) = match looked {
            Ok(looked) => looked,
            Err((what, why)) => {
                self.untold(what, place, &why);
                return false;
            }
        };
        if !Arc::ptr_eq(&threads, &self.threads) {
            self.here = Arc::new(threads.iter().map(|line| line.thread.as_str().to_owned()).collect());
        }
        (self.version, self.threads, self.kept, self.direct) = (version, threads, kept, direct);
        true
    }

    /// Whether `thread`, here or gone from here, was [`in_a_vm`] at the last
    /// [`VmLooks::look_sync`]; it was where that did not tell.
    pub(crate) fn thread_in_a_vm(&self, thread: &ThreadId) -> bool {
        self.direct.as_ref().is_none_or(|direct| direct.contains(thread.as_str())) || self.kept.contains(thread)
    }

    /// Whether `thread` is here and not [`in_a_vm`], at the last look.
    fn outside(&self, thread: &ThreadId) -> bool {
        self.here.contains(thread.as_str()) && !self.kept.contains(thread)
    }

    /// What `tell` ([`leads_into`], [`overlaps`]) says of `place` and where the
    /// threads [`in_a_vm`] at the last look write.
    async fn told(&mut self, node: &Node, place: &Path, tell: fn(&Path, &[PathBuf]) -> Reach) -> Reach {
        let named = self.named();
        if named.is_empty() {
            return Reach::Safe;
        }
        let folders = match self.really_known(&named) {
            Some(folders) => folders,
            None => {
                let at: Vec<PathBuf> = named.iter().cloned().collect();
                let found = vm_looks().probe_async(&node.shared.config.data, VM_LOOK_WAIT, move || really_at(&at)).await;
                let Some(folders) = self.really_found(place, named, found) else { return Reach::Protected };
                folders
            }
        };
        let at = place.to_path_buf();
        let found = vm_looks().probe_async(place, VM_LOOK_WAIT, move || tell(&at, &folders)).await;
        self.reached(place, found)
    }

    /// [`VmLooks::told`] off Tokio, for the node whose folder is `data`: every
    /// place is a VM's where the last [`VmLooks::look_sync`] did not tell.
    fn told_sync(&mut self, data: &Path, place: &Path, tell: fn(&Path, &[PathBuf]) -> Reach) -> Reach {
        if self.direct.is_none() {
            return Reach::Protected;
        }
        let named = self.named();
        if named.is_empty() {
            return Reach::Safe;
        }
        let folders = match self.really_known(&named) {
            Some(folders) => folders,
            None => {
                let at: Vec<PathBuf> = named.iter().cloned().collect();
                let found = vm_looks().probe(data, VM_LOOK_WAIT, move || really_at(&at));
                let Some(folders) = self.really_found(place, named, found) else { return Reach::Protected };
                folders
            }
        };
        let at = place.to_path_buf();
        let found = vm_looks().probe(place, VM_LOOK_WAIT, move || tell(&at, &folders));
        self.reached(place, found)
    }

    /// How `place`, or the repository it is in, stands to the Isolated VMs
    /// ([`leads_into`]), as the threads stood at the last [`VmLooks::look_sync`].
    pub(crate) fn reach_sync(&mut self, data: &Path, place: &Path) -> Reach {
        self.told_sync(data, place, leads_into)
    }

    /// How the folder `place` itself stands to them ([`overlaps`]), likewise.
    pub(crate) fn overlaps_sync(&mut self, data: &Path, place: &Path) -> Reach {
        self.told_sync(data, place, overlaps)
    }

    /// The folders of the threads [`in_a_vm`] at the last look, as named.
    fn named(&self) -> BTreeSet<PathBuf> {
        self.threads.iter().filter(|line| !line.folder.trim().is_empty() && self.kept.contains(&line.thread)).map(|line| expand(&line.folder)).collect()
    }

    /// Where `named` really are, where a look before found all of them there.
    fn really_known(&self, named: &BTreeSet<PathBuf>) -> Option<Arc<Vec<PathBuf>>> {
        self.really.as_ref().filter(|(of, _)| of == named).map(|(_, really)| really.clone())
    }

    /// Where `named` really are, as one look for all of them `found`; none where
    /// it cannot be told. (Looked at under the node's own folder: where one is
    /// held, the next place finds it given up on and waits no more.)
    fn really_found(&mut self, place: &Path, named: BTreeSet<PathBuf>, found: Result<ReallyAt, ProbeTimedOut>) -> Option<Arc<Vec<PathBuf>>> {
        match found {
            Ok(Ok((really, all_there))) => {
                let really = Arc::new(really);
                self.really = all_there.then(|| (named, really.clone()));
                Some(really)
            }
            Ok(Err((folder, err))) => {
                self.untold(Untold::Folder, place, &format!("where the folder {} that one writes really is: {err}", folder.display()));
                None
            }
            Err(held) => {
                self.untold(Untold::Held, place, &held.to_string());
                None
            }
        }
    }

    /// How `place` stands to them, as a look at it `found`.
    fn reached(&mut self, place: &Path, found: Result<Reach, ProbeTimedOut>) -> Reach {
        found.unwrap_or_else(|held| {
            self.untold(Untold::Held, place, &held.to_string());
            Reach::Protected
        })
    }

    /// Says why it cannot be told whether one writes `place`: warned of once for
    /// each kind, so a sweep of many places does not say it for each.
    fn untold(&mut self, what: Untold, place: &Path, why: &str) {
        if self.warned.insert(what) {
            tracing::warn!(place = %place.display(), why, "whether an Isolated VM writes there cannot be told: no git is run in it, and what removed threads left there stays for now");
        } else {
            tracing::debug!(place = %place.display(), why, "whether an Isolated VM writes there cannot be told either");
        }
    }
}

/// What a look at the threads found: the store's version, the threads, those of
/// them [`in_a_vm`], and [`VmLooks::direct`].
type Looked = (Option<i64>, Arc<Vec<ThreadLine>>, HashSet<ThreadId>, Option<HashSet<String>>);

/// The store's version ([`crate::store::Store::walks_version`]), and the threads
/// as read then.
type ThreadsRead = (Option<i64>, Arc<Vec<ThreadLine>>);

/// The threads in `store` now, and its version: those of `before` where nothing
/// was written since.
fn threads_now(store: &Store, before: ThreadsRead) -> Result<ThreadsRead, (Untold, String)> {
    let (version, threads) = before;
    let read = || -> anyhow::Result<_> {
        // Before the threads are: one written between is read again next time.
        let now = store.walks_version()?;
        let threads = if now.is_some() && now == version { threads } else { Arc::new(store.thread_folders_and_parents()?) };
        Ok((now, threads))
    };
    read().map_err(|err| (Untold::Threads, format!("the threads could not be read: {err:#}")))
}

/// Why which threads are kept in an Isolated VM cannot be told.
fn kept_untold(err: std::io::Error) -> (Untold, String) {
    (Untold::Kept, format!("which threads are kept in one could not be read: {err}"))
}

/// What [`really_at`] says.
type ReallyAt = Result<(Vec<PathBuf>, bool), (PathBuf, std::io::Error)>;

/// Where each of `folders` really is, links followed; one that is not there,
/// as it is named; and whether all of them were there. Where one cannot be
/// told, that one and why.
fn really_at(folders: &[PathBuf]) -> ReallyAt {
    let mut all_there = true;
    let really = |folder: &PathBuf| match pill_files::canonical(folder) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            all_there = false;
            Ok(normalize(folder))
        }
        found => found.map_err(|err| (folder.clone(), err)),
    };
    let really = folders.iter().map(really).collect::<Result<_, _>>()?;
    Ok((really, all_there))
}

/// `place` really, links followed, or how it stands to `folders`
/// ([`really_at`]) where that is all there is to tell: it is in one of them,
/// or is not there. One not there is where the last folder above it that is
/// there leads; a link to nothing, there or above it, cannot be told.
fn placed(place: &Path, folders: &[PathBuf]) -> Result<PathBuf, Reach> {
    let is_gone = |err: &std::io::Error| err.kind() == std::io::ErrorKind::NotFound;
    let inside = |at: &Path| folders.iter().any(|folder| at.starts_with(folder));
    match pill_files::canonical(place) {
        Ok(at) if inside(&at) => return Err(Reach::Protected),
        Ok(at) => return Ok(at),
        Err(err) if !is_gone(&err) => return Err(Reach::Protected),
        Err(_) => {}
    }
    let named = normalize(place);
    for above in named.ancestors() {
        match above.symlink_metadata() {
            Err(err) if is_gone(&err) => {}
            Err(_) => break,
            Ok(_) if above == named => break,
            Ok(_) => {
                let (Ok(above), Ok(rest)) = (pill_files::canonical(above), named.strip_prefix(above)) else { break };
                return Err(if inside(&named) || inside(&above.join(rest)) { Reach::Protected } else { Reach::Missing });
            }
        }
    }
    Err(Reach::Protected)
}

/// How `place` stands to `folders` ([`really_at`]): protected where it, or the
/// repository git would find from it, is in one of them, or one of them is in
/// that repository's git folder; or where that cannot be told, or its `.git`
/// is not to be believed ([`pill_git_confine::find_repo`]).
fn leads_into(place: &Path, folders: &[PathBuf]) -> Reach {
    let place = match placed(place, folders) {
        Ok(place) => place,
        Err(reach) => return reach,
    };
    let repo = match pill_git_confine::find_repo(&place) {
        Ok(Some(repo)) => repo,
        Ok(None) => return Reach::Safe,
        Err(_) => return Reach::Protected,
    };
    let kept = [repo.git_dir, repo.common_dir].map(pill_files::shown_path);
    let work_tree = repo.work_tree.map(pill_files::shown_path);
    let written = folders.iter().any(|folder| kept.iter().chain(&work_tree).any(|at| at.starts_with(folder)) || kept.iter().any(|at| folder.starts_with(at)));
    if written { Reach::Protected } else { Reach::Safe }
}

/// How the folder `place` itself stands to `folders` ([`really_at`]),
/// whatever its `.git` names: protected where it is in one of them or one of
/// them is in it, or that cannot be told.
fn overlaps(place: &Path, folders: &[PathBuf]) -> Reach {
    match placed(place, folders) {
        Ok(place) if folders.iter().any(|folder| folder.starts_with(&place)) => Reach::Protected,
        Ok(_) => Reach::Safe,
        Err(reach) => reach,
    }
}

/// The checkpoints of threads no longer on this node, let go: those a
/// removal could not reach (its worktree gone first, the node down). Only
/// refs this node made ([`NODE_TAG`]) go, never another node's or hub's in
/// a shared checkout. Each repository a thread here works in is read, and
/// each a removal left some in ([`defer_sweeps`]), one of each by turns, all of
/// it bounded, but for one only threads in an Isolated VM (or under one) work in, or that a VM
/// writes ([`VmLooks::reach`]): looked at just before git is run in each. One
/// that is gone is owed none.
pub async fn sweep_orphans(node: &Arc<Node>) -> usize {
    /// Of those threads work in, and as many again of those left by removals,
    /// in the one time for both: what that leaves out waits for a sweep after,
    /// each of which begins one further on in both ([`by_turns`]).
    const REPOS_MOST: usize = 64;
    const SWEEP_MOST: Duration = Duration::from_secs(30);
    tag_node(node);
    // This node's own id: never a word another node in the same process
    // (tests) set first.
    let tag = format!("node={}", node.shared.node);
    let rows = match node.store().thread_folders() {
        Ok(rows) => rows,
        Err(err) => {
            tracing::warn!(error = %err, "the threads could not be read: removed threads' file checkpoints are left for the next sweep");
            return 0;
        }
    };
    // Each place, with the threads it is looked in for.
    let mut places: BTreeMap<PathBuf, Vec<&ThreadId>> = BTreeMap::new();
    for (thread, folder) in &rows {
        if !folder.trim().is_empty() {
            places.entry(expand(folder)).or_default().push(thread);
        }
        if let Ok(Some(worktree)) = node.store().worktree(thread) {
            places.entry(expand(&worktree.repo_root)).or_default().push(thread);
        }
    }
    let deferred = node.store().deferred_sweeps().unwrap_or_else(|err| {
        tracing::warn!(error = %err, "where removed threads' file checkpoints were left could not be read");
        Vec::new()
    });
    let deferred: Vec<(PathBuf, DeferredSweep)> = deferred.into_iter().map(|left| (PathBuf::from(&left.folder), left)).collect();
    let turn = SWEEP_TURN.fetch_add(1, Ordering::Relaxed);
    let in_turn = by_turns(places.keys().collect(), deferred.iter().map(|(place, _)| place).collect(), turn);
    let mut dropped = 0;
    let work = async {
        let mut looks = VmLooks::default();
        // The checkouts looked at, each with the threads that were here as all of
        // the others' was let go; none where not all of it went.
        let mut tops: HashMap<PathBuf, Option<Arc<HashSet<String>>>> = HashMap::new();
        let mut tried = HashSet::new();
        let mut looked = [0; 2];
        for (place, left) in in_turn {
            let looked = &mut looked[usize::from(left)];
            if *looked == REPOS_MOST || !tried.insert(place) {
                continue;
            }
            if !looks.look(node, place).await {
                continue;
            }
            let walled = places.get(place).is_some_and(|threads| !threads.iter().any(|thread| looks.outside(thread)));
            if walled {
                continue;
            }
            let opened = match looks.told(node, place, leads_into).await {
                Reach::Protected => continue,
                // No git is run for it: it takes no other's turn.
                Reach::Missing => Opened::NotGit,
                Reach::Safe => {
                    *looked += 1;
                    Repo::probe(place).await
                }
            };
            let swept_by = match opened {
                Opened::NotGit => Some(looks.here.clone()),
                Opened::Failed(_) => None,
                Opened::Repo(repo) => match tops.get(&repo.top) {
                    Some(swept_by) => swept_by.clone(),
                    None => {
                        // Those in an Isolated VM too: what was kept of one
                        // before it came to be is its own still, in a repository
                        // another thread works in.
                        let gone = sweep_repo(&repo, &tag, &looks.here).await;
                        dropped += gone.unwrap_or(0);
                        let swept_by = gone.map(|_| looks.here.clone());
                        tops.insert(repo.top, swept_by.clone());
                        swept_by
                    }
                },
            };
            // One a thread of which was here still as it was swept waits on for
            // that one: its checkpoints were not taken for a gone thread's.
            if let Some(here) = swept_by
                && let Some((_, left)) = deferred.iter().find(|(at, _)| at == place)
            {
                let gone: Vec<ThreadId> = left.threads.iter().filter(|thread| !here.contains(thread.as_str())).cloned().collect();
                if !gone.is_empty()
                    && let Err(err) = node.store().settle_deferred_sweep(&left.folder, &gone)
                {
                    tracing::warn!(place = %place.display(), error = %err, "that a place was swept of removed threads' file checkpoints could not be kept: it is swept again");
                }
            }
        }
    };
    let _ = tokio::time::timeout(SWEEP_MOST, work).await;
    dropped
}

/// How many times [`sweep_orphans`] ran.
static SWEEP_TURN: AtomicUsize = AtomicUsize::new(0);

/// The places of a sweep in the order it looks at them, each with whether it is
/// one a removal `left`: one that threads work in (`active`), then one left,
/// and so on, then the rest of the longer; each beginning `turn` places on, and
/// one left first at every other turn. So no slow or failing few, nor one alone,
/// come first in every sweep and keep it from the rest.
fn by_turns<'a>(mut active: Vec<&'a PathBuf>, mut left: Vec<&'a PathBuf>, turn: usize) -> Vec<(&'a PathBuf, bool)> {
    for places in [&mut active, &mut left] {
        if !places.is_empty() {
            let by = turn % places.len();
            places.rotate_left(by);
        }
    }
    let mut order = Vec::with_capacity(active.len() + left.len());
    let (mut active, mut left) = (active.into_iter(), left.into_iter());
    loop {
        let mut next = [active.next().map(|place| (place, false)), left.next().map(|place| (place, true))];
        if turn % 2 == 1 {
            next.reverse();
        }
        if next == [None, None] {
            return order;
        }
        order.extend(next.into_iter().flatten());
    }
}

/// The checkpoints in `repo` that this node (`tag`) made of threads not
/// `here`, let go: how many. None where git could not say, or let them go.
async fn sweep_repo(repo: &Repo, tag: &str, here: &HashSet<String>) -> Option<usize> {
    let deadline = Instant::now() + CHECKPOINT_WAIT;
    let root = format!("{REF_ROOT}/");
    let listed = repo.run(&["for-each-ref", "--format=%(refname)%09%(contents:subject)", &root], &[], None, deadline).await.ok()?;
    let gone = orphan_refs(&listed, &root, tag, here);
    repo.drop_refs(&gone, deadline).await.ok()?;
    Some(gone.len())
}

/// Of the checkpoint refs `listed` (each `<ref>\t<its subject>`, under
/// `root`), those of threads not `here` that this node made: each ref whose
/// own subject carries `tag`, never another of the same thread's.
fn orphan_refs(listed: &str, root: &str, tag: &str, here: &HashSet<String>) -> Vec<String> {
    listed
        .lines()
        .filter_map(|line| {
            let (reference, subject) = line.split_once('\t').unwrap_or((line, ""));
            let reference = reference.trim();
            let owner = reference.strip_prefix(root)?.split('/').next()?;
            (!here.contains(owner) && subject.split_whitespace().any(|word| word == tag)).then(|| reference.to_owned())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of its own under the temp folder, gone when dropped.
    struct Dir(PathBuf);

    impl Dir {
        fn new(name: &str) -> Dir {
            let path = std::env::temp_dir().join(format!("pill-checkpoints-{name}-{}", uuid::Uuid::new_v4().simple()));
            std::fs::create_dir_all(&path).unwrap();
            Dir(path)
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// No upkeep left running behind a command: it would pack a repository's
    /// loose objects and remove their folders while a test reads them.
    const NO_UPKEEP: [&str; 4] = ["-c", "gc.auto=0", "-c", "maintenance.auto=false"];

    fn git_in(dir: &Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git")
            .args(["-c", "user.name=Someone", "-c", "user.email=someone@forge.invalid", "-c", "commit.gpgsign=false"])
            .args(NO_UPKEEP)
            .args(args)
            .current_dir(dir)
            .output()
            .expect("git");
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    fn write(dir: &Path, path: &str, body: &str) {
        let full = dir.join(path);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(full, body).unwrap();
    }

    fn read(dir: &Path, path: &str) -> Option<String> {
        std::fs::read_to_string(dir.join(path)).ok()
    }

    /// A repository with one commit, a staged change, a stash and an
    /// ignored folder: what a checkpoint must leave as it is.
    fn repo() -> Dir {
        let dir = Dir::new("repo");
        git_in(&dir.0, &["init", "-q", "-b", "work"]);
        write(&dir.0, ".gitignore", "ignored/\n");
        write(&dir.0, "a.txt", "one\n");
        write(&dir.0, "keep.txt", "keep\n");
        git_in(&dir.0, &["add", "."]);
        git_in(&dir.0, &["commit", "-q", "-m", "first"]);
        write(&dir.0, "stashed.txt", "stash me\n");
        git_in(&dir.0, &["add", "stashed.txt"]);
        git_in(&dir.0, &["stash", "-q"]);
        write(&dir.0, "keep.txt", "keep, staged\n");
        git_in(&dir.0, &["add", "keep.txt"]);
        dir
    }

    /// What a checkpoint must leave untouched: HEAD, the branch, the real
    /// index, the stash.
    fn state(dir: &Path) -> (String, String, Vec<u8>, String, String) {
        (
            git_in(dir, &["rev-parse", "HEAD"]),
            git_in(dir, &["symbolic-ref", "HEAD"]),
            std::fs::read(dir.join(".git/index")).unwrap(),
            git_in(dir, &["stash", "list"]),
            // Read with no optional lock: `status` refreshes no index here.
            String::from_utf8_lossy(&std::process::Command::new("git").args(["status", "--porcelain"]).env("GIT_OPTIONAL_LOCKS", "0").current_dir(dir).output().unwrap().stdout).into_owned(),
        )
    }

    fn has_git() -> bool {
        find("git", &[]).is_some()
    }

    fn done(taken: Taken) -> Checkpoint {
        match taken {
            Taken::Done(checkpoint) => checkpoint,
            other => panic!("no checkpoint: {other:?}"),
        }
    }

    /// A thread kept in an Isolated VM, and one under it, has no folder this
    /// git runs in, until it is let out onto its machine; nor has one whose
    /// line does not read. Another thread keeps its own.
    #[test]
    fn a_thread_in_an_isolated_vm_has_no_folder_to_checkpoint() {
        let place = crate::node::test_node::Place::new("checkpoint-vm");
        let shared = place.shared();
        let inside = place.thread(&shared.store, "inside", None);
        let helper = place.thread(&shared.store, "helper", Some(&inside));
        let beside = place.thread(&shared.store, "beside", None);
        let folder = |row: &ThreadRow| checkpoint_folder(&shared, row);
        for row in [&inside, &helper, &beside] {
            assert_eq!(folder(row), Some(place.work()), "{}", row.title);
        }
        shared.vm.keep_in(inside.thread.as_str()).unwrap();
        assert_eq!(folder(&inside), None);
        assert_eq!(folder(&helper), None, "a helper under it works in the folder its VM writes");
        assert_eq!(folder(&beside), Some(place.work()));
        shared.vm.let_out(inside.thread.as_str()).unwrap();
        assert_eq!(folder(&inside), Some(place.work()));
        assert_eq!(folder(&helper), Some(place.work()));
        shared.store.hold_db_for_test().execute("UPDATE threads SET parent = 'no thread' WHERE thread = ?1", [helper.thread.as_str()]).unwrap();
        assert_eq!(folder(&helper), None, "what is above it cannot be told");
    }

    #[tokio::test]
    async fn a_folder_in_no_checkout_has_no_checkpoints_and_no_error() {
        if !has_git() {
            return;
        }
        let dir = Dir::new("plain");
        let (inside, _) = {
            let out = std::process::Command::new("git").args(["rev-parse", "--is-inside-work-tree"]).current_dir(&dir.0).output().unwrap();
            (out.status.success(), ())
        };
        if inside {
            return;
        }
        write(&dir.0, "notes.md", "hello\n");
        assert_eq!(take(&dir.0, "thr_plain", 1, Phase::Pre, None).await, Taken::NotGit);
        assert_eq!(take(&dir.0.join("gone"), "thr_plain", 1, Phase::Pre, None).await, Taken::NotGit, "a folder not there is quietly nothing too");
        assert!(turn_diff(&dir.0, "thr_plain", 1).await.is_none());
        let plan = preview(Some(&dir.0), "thr_plain", Some(1)).await.unwrap();
        assert!(!plan.has_git_checkpoints && plan.affected_files.is_empty());
        assert_eq!(preview(None, "thr_home", Some(1)).await.unwrap(), RewindPlan::default(), "a thread with no folder");
        assert_eq!(restore(&dir.0, "thr_plain", 1, false).await, Ok(Restored::default()));
        assert!(!dir.0.join(".git").exists(), "no repository was made");
        assert_eq!(read(&dir.0, "notes.md").as_deref(), Some("hello\n"));
    }

    #[tokio::test]
    async fn checkpoints_are_hidden_refs_that_touch_nothing_else() {
        if !has_git() {
            return;
        }
        let dir = repo();
        write(&dir.0, "new.txt", "untracked\n");
        write(&dir.0, "ignored/cache.bin", "ignored\n");
        let big = std::fs::File::create(dir.0.join("big.bin")).unwrap();
        big.set_len(LARGE_UNTRACKED + 1).unwrap();
        let before = state(&dir.0);
        let pre = done(take(&dir.0, "thr_one", 3, Phase::Pre, None).await);
        assert_eq!(pre.reference, "refs/pill/checkpoints/thr_one/3/pre");
        assert_eq!(pre.skipped_large_files, vec!["big.bin".to_owned()]);
        assert_eq!(state(&dir.0), before, "HEAD, the branch, the index, the stash and the status are as they were");
        let files = git_in(&dir.0, &["ls-tree", "-r", "--name-only", &pre.tree]);
        let files: Vec<&str> = files.lines().collect();
        assert_eq!(files, vec![".gitignore", "a.txt", "keep.txt", "new.txt"], "untracked in, ignored and large out");
        assert_eq!(git_in(&dir.0, &["show", &format!("{}:keep.txt", pre.tree)]), "keep, staged\n");
        assert!(git_in(&dir.0, &["branch", "--list"]).lines().count() == 1, "no branch made");
        assert!(!git_in(&dir.0, &["log", "--oneline", "work"]).contains("pill checkpoint"), "the branch's history is as it was");
        let leftovers: Vec<_> = std::fs::read_dir(dir.0.join(".git")).unwrap().filter_map(Result::ok).filter(|entry| entry.file_name().to_string_lossy().starts_with("pill-")).collect();
        assert!(leftovers.is_empty(), "the scratch index is gone");

        write(&dir.0, "a.txt", "one\ntwo\n");
        std::fs::remove_file(dir.0.join("new.txt")).unwrap();
        done(take(&dir.0, "thr_one", 3, Phase::Post, Some(9)).await);
        let diff = turn_diff(&dir.0, "thr_one", 4).await.unwrap().unwrap();
        let paths: Vec<&str> = diff.files.iter().map(|file| file.path.as_str()).collect();
        assert_eq!(paths, vec!["a.txt", "new.txt"]);
        assert_eq!((diff.additions, diff.deletions), (1, 1));
        assert!(git_in(&dir.0, &["for-each-ref", "--format=%(refname)", "refs/pill/checkpoints/thr_one/3/end/"]).contains("/3/end/9"), "the end is kept beside the post");
    }

    /// A repository of its own in the checkout is left out, and what is in
    /// its git folder is no matter: git is refused where it would open one
    /// with a link out ([`pill_git_confine`]), and a checkpoint opens none.
    #[cfg(unix)]
    #[tokio::test]
    async fn an_unfit_repository_beside_the_files_does_not_stop_a_checkpoint() {
        if !has_git() {
            return;
        }
        let dir = repo();
        git_in(&dir.0, &["init", "-q", "other"]);
        std::os::unix::fs::symlink("/", dir.0.join("other/.git/refs/out")).unwrap();
        write(&dir.0, "a.txt", "before\n");
        write(&dir.0, "beside.txt", "before\n");
        done(take(&dir.0, "thr_beside", 1, Phase::Pre, None).await);
        write(&dir.0, "a.txt", "after\n");
        write(&dir.0, "beside.txt", "after\n");
        done(take(&dir.0, "thr_beside", 1, Phase::Post, Some(5)).await);
        let diff = turn_diff(&dir.0, "thr_beside", 2).await.unwrap().unwrap();
        assert_eq!(diff.files.iter().map(|file| file.path.as_str()).collect::<Vec<_>>(), ["a.txt", "beside.txt"]);
        assert_eq!((diff.additions, diff.deletions), (2, 2), "one that git does not track too");
    }

    /// A checkout someone else writes too names programs everywhere git
    /// would run one, a submodule's own config among them: a turn's two
    /// checkpoints, its diff, a rewind and its undo run none.
    #[cfg(unix)]
    #[tokio::test]
    async fn nothing_a_hostile_checkouts_config_names_is_run() {
        use pill_git_confine::testing::Hostile;
        if !has_git() {
            return;
        }
        for own_hooks in [false, true] {
            let dir = Dir::new("hostile");
            let hostile = Hostile::make(&dir.0, own_hooks);
            let index = dir.0.join("plain.index");
            std::fs::copy(hostile.root.join(".git/index"), &index).unwrap();
            hostile.plain(&["add", "-u", "--", "."]);
            assert!(hostile.ran().contains("clean") && hostile.ran().contains("nested-clean"), "plain git runs them: {:?}", hostile.ran());
            std::fs::copy(&index, hostile.root.join(".git/index")).unwrap();
            hostile.forget();
            hostile.change_process();

            let pre = done(take(&hostile.root, "thr_host", 1, Phase::Pre, None).await);
            assert_eq!(pre.skipped_large_files, ["a.txt", "c.proc", "d.inc", "new.txt"], "each filtered by a driver its config names");
            write(&hostile.root, "plain.md", "by the turn\n");
            write(&hostile.root, "made.md", "by the turn\n");
            done(take(&hostile.root, "thr_host", 1, Phase::Post, Some(5)).await);
            let diff = turn_diff(&hostile.root, "thr_host", 2).await.unwrap().unwrap();
            assert_eq!(diff.files.iter().map(|file| file.path.as_str()).collect::<Vec<_>>(), ["made.md", "plain.md"]);
            let restored = restore(&hostile.root, "thr_host", 1, false).await.unwrap();
            assert_eq!((read(&hostile.root, "plain.md").as_deref(), read(&hostile.root, "made.md")), (Some("one\n"), None));
            let repo = Repo::open(&hostile.root).await.unwrap();
            undo_in(&repo, "thr_host", restored.safety_ref.as_deref().unwrap(), &restored.restored, &restored.undone, Instant::now() + READ_WAIT).await.unwrap();
            assert_eq!(read(&hostile.root, "plain.md").as_deref(), Some("by the turn\n"));
            assert_eq!(read(&hostile.root, "a.txt").as_deref(), Some("two\n"));
            assert!(hostile.ran().is_empty(), "ran {:?}", hostile.ran());
        }
    }

    /// A file Git LFS keeps is in git as its pointer: a restore that would
    /// write one over the file is refused whole, the file left as it is.
    #[tokio::test]
    async fn a_file_git_lfs_keeps_is_never_put_back_as_its_pointer() {
        if !has_git() {
            return;
        }
        let dir = repo();
        let pointer = format!("version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize 12\n", "ab".repeat(32));
        write(&dir.0, "art.psd", &pointer);
        git_in(&dir.0, &["add", "art.psd"]);
        done(take(&dir.0, "thr_lfs", 1, Phase::Pre, None).await);
        write(&dir.0, "art.psd", "the art, changed\n");
        write(&dir.0, "a.txt", "changed\n");
        done(take(&dir.0, "thr_lfs", 1, Phase::Post, Some(5)).await);
        let refused = restore(&dir.0, "thr_lfs", 1, true).await.unwrap_err();
        assert_eq!(refused, RestoreError::Unsafe(vec!["art.psd".to_owned()]));
        assert_eq!(read(&dir.0, "art.psd").as_deref(), Some("the art, changed\n"));
        assert_eq!(read(&dir.0, "a.txt").as_deref(), Some("changed\n"), "nothing is put back");
    }

    /// A checkout with nothing tracked (just made, or its last file no
    /// longer tracked) has checkpoints too, and is put back from them.
    #[tokio::test]
    async fn a_checkout_with_nothing_tracked_is_kept_and_put_back() {
        if !has_git() {
            return;
        }
        for committed in [false, true] {
            let dir = Dir::new("untracked");
            git_in(&dir.0, &["init", "-q", "-b", "work"]);
            write(&dir.0, "a.txt", "one\n");
            if committed {
                git_in(&dir.0, &["add", "a.txt"]);
                git_in(&dir.0, &["commit", "-q", "-m", "first"]);
                git_in(&dir.0, &["rm", "-q", "--cached", "a.txt"]);
            }
            assert_eq!(git_in(&dir.0, &["ls-files"]), "", "the premise: nothing is tracked");
            done(take(&dir.0, "thr_bare", 1, Phase::Pre, None).await);
            write(&dir.0, "a.txt", "changed\n");
            done(take(&dir.0, "thr_bare", 1, Phase::Post, Some(5)).await);
            let restored = restore(&dir.0, "thr_bare", 1, false).await.unwrap();
            assert_eq!(restored.restored, ["a.txt"], "committed: {committed}");
            assert_eq!(read(&dir.0, "a.txt").as_deref(), Some("one\n"));
            assert_eq!(git_in(&dir.0, &["ls-files"]), "", "still nothing is tracked");
        }
    }

    /// [`repo`], its own config naming a filter that turns text into other
    /// text and back (as `git-crypt unlock` leaves one) for every `*.env`
    /// where `attributes` says so, and `note.env` committed.
    #[cfg(unix)]
    fn repo_with_a_filter(attributes: &str) -> Dir {
        let dir = repo();
        for does in ["clean", "smudge"] {
            git_in(&dir.0, &["config", &format!("filter.rot.{does}"), "tr a-z n-za-m"]);
        }
        write(&dir.0, ".gitattributes", attributes);
        write(&dir.0, "note.env", "password=hunter\n");
        git_in(&dir.0, &["add", ".gitattributes", "note.env"]);
        git_in(&dir.0, &["commit", "-q", "-m", "a note"]);
        dir
    }

    /// Whether git holds these very bytes, whatever names them.
    #[cfg(unix)]
    fn holds(dir: &Path, body: &str) -> bool {
        write(dir, ".git/body", body);
        let id = git_in(dir, &["hash-object", "--no-filters", ".git/body"]);
        std::process::Command::new("git").args(["cat-file", "-e", id.trim()]).current_dir(dir).stderr(Stdio::null()).status().unwrap().success()
    }

    /// Rebase r4 review P1: a file a filter of the repository's own config
    /// writes is in no checkpoint, tracked or not, its text never in git's
    /// store; it is named, and a restore of the rest leaves it as it is.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_file_a_filter_not_run_here_writes_is_left_out_and_never_written_over() {
        if !has_git() {
            return;
        }
        let dir = repo_with_a_filter("*.env filter=rot\n");
        assert_eq!(git_in(&dir.0, &["cat-file", "blob", "HEAD:note.env"]), "cnffjbeq=uhagre\n", "the premise: git holds what the filter made");
        let pre = done(take(&dir.0, "thr_rot", 1, Phase::Pre, None).await);
        assert_eq!(pre.skipped_large_files, ["note.env"]);
        write(&dir.0, "note.env", "password=changed\n");
        write(&dir.0, "made.env", "password=another\n");
        write(&dir.0, "a.txt", "changed\n");
        let post = done(take(&dir.0, "thr_rot", 1, Phase::Post, Some(5)).await);
        assert_eq!(post.skipped_large_files, ["made.env", "note.env"]);
        let plan = preview(Some(&dir.0), "thr_rot", Some(1)).await.unwrap();
        assert_eq!(plan.skipped_large_files, ["made.env", "note.env"], "said before anything is put back");

        let restored = restore(&dir.0, "thr_rot", 1, false).await.unwrap();
        assert_eq!(restored.restored, ["a.txt"]);
        assert_eq!(read(&dir.0, "a.txt").as_deref(), Some("one\n"));
        assert_eq!(read(&dir.0, "note.env").as_deref(), Some("password=changed\n"));
        assert_eq!(read(&dir.0, "made.env").as_deref(), Some("password=another\n"));
        for body in ["password=hunter\n", "password=changed\n", "password=another\n"] {
            assert!(!holds(&dir.0, body), "git holds {body:?}");
        }
        assert!(holds(&dir.0, "changed\n"), "what is not filtered is held");
    }

    /// A file filtered at only one end of a turn is in one checkpoint and
    /// not the other: neither written over nor taken for one the turn made
    /// (and removed), whatever is confirmed.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_file_filtered_at_one_end_of_a_turn_alone_refuses_a_restore() {
        if !has_git() {
            return;
        }
        for (before, after) in [("# none\n", "*.env filter=rot\n"), ("*.env filter=rot\n", "# none\n")] {
            let dir = repo_with_a_filter(before);
            done(take(&dir.0, "thr_turned", 1, Phase::Pre, None).await);
            write(&dir.0, ".gitattributes", after);
            write(&dir.0, "note.env", "password=changed\n");
            done(take(&dir.0, "thr_turned", 1, Phase::Post, Some(5)).await);
            let refused = restore(&dir.0, "thr_turned", 1, true).await.unwrap_err();
            assert_eq!(refused, RestoreError::Unsafe(vec!["note.env".to_owned()]), "from {before:?} to {after:?}");
            assert_eq!(read(&dir.0, "note.env").as_deref(), Some("password=changed\n"));
            assert_eq!(read(&dir.0, ".gitattributes").as_deref(), Some(after), "nothing is put back");
        }
    }

    /// A driver counts as had only where it both takes a file in and writes
    /// it out, as the last word on each says.
    #[test]
    fn a_filter_is_had_only_whole() {
        let listed = "core.bare=false\nfilter.both.clean=a = b\nfilter.both.smudge=c\nfilter.half.clean=a\nfilter.lfs.process=git-lfs filter-process\nfilter.lfs.required=true\n\
                      filter.a.b.clean=x\nfilter.a.b.smudge=y\nfilter.off.process=x\nfilter.off.process=\nfilter.bare.clean\nGIT_EDITOR=vi\n";
        assert_eq!(drivers(listed), HashSet::from(["both".to_owned(), "lfs".to_owned(), "a.b".to_owned()]));
    }

    /// Rebase r4 review P2: git answers as it is told, so thousands of small
    /// files to look through never leave each waiting on the other's pipe.
    #[tokio::test]
    async fn thousands_of_small_files_are_put_back() {
        if !has_git() {
            return;
        }
        const FILES: usize = 3_000;
        let dir = repo();
        let git = find("git", &[]).unwrap();
        let body = |at: usize, word: &str| format!("{at} {word}\n{}\n", "x".repeat(400));
        let all = |word: &str| (0..FILES).for_each(|at| write(&dir.0, &format!("many/{at}.txt"), &body(at, word)));
        all("before");
        done(take_with(git.clone(), &dir.0, "thr_many", 1, Phase::Pre, None, REWIND_BUDGET).await);
        all("after");
        done(take_with(git, &dir.0, "thr_many", 1, Phase::Post, Some(5), REWIND_BUDGET).await);
        let restored = restore(&dir.0, "thr_many", 1, false).await.unwrap();
        assert_eq!(restored.restored.len(), FILES);
        for at in [0, FILES / 2, FILES - 1] {
            assert_eq!(read(&dir.0, &format!("many/{at}.txt")), Some(body(at, "before")));
        }
    }

    #[tokio::test]
    async fn a_checkpoint_that_takes_too_long_is_given_up() {
        if !has_git() {
            return;
        }
        let dir = repo();
        let real = find("git", &[]).unwrap();
        // Opening the repository is quick; writing a tree never answers, and
        // leaves `reached` to say that it was asked.
        let reached = dir.0.join(".git").join("slow-reached");
        #[cfg(unix)]
        let (slow, says) = (
            dir.0.join(".git").join("slow-git"),
            format!("#!/bin/sh\nfor arg in \"$@\"; do [ \"$arg\" = write-tree ] && : >'{}' && exec sleep 30; done\nexec '{}' \"$@\"\n", reached.display(), real.display()),
        );
        #[cfg(unix)]
        crate::test_files::write_executable(&slow, says);
        // Windows runs a batch file where Unix runs a script. It waits itself,
        // reading a pipe this test holds and never writes to: a program it
        // started to wait would outlive it, holding git's output open, and the
        // test could not end before that did.
        #[cfg(windows)]
        let never = format!(r"\\.\pipe\pill-slow-git-{}", uuid::Uuid::new_v4().simple());
        #[cfg(windows)]
        let _unanswered = tokio::net::windows::named_pipe::ServerOptions::new().first_pipe_instance(true).create(&never).unwrap();
        #[cfg(windows)]
        let slow = dir.0.join(".git").join("slow-git.cmd");
        #[cfg(windows)]
        std::fs::write(
            &slow,
            format!("@echo off\r\nfor %%a in (%*) do if \"%%~a\"==\"write-tree\" goto slow\r\n\"{}\" %*\r\nexit /b %errorlevel%\r\n:slow\r\ntype nul >\"{}\"\r\ncd /d \"%SystemRoot%\"\r\nset /p answer=<\"{never}\"\r\n", real.display(), reached.display()),
        )
        .unwrap();
        // A machine too busy to get as far as the tree in time has shown
        // nothing: it is given longer, if never as long as the tree takes.
        for wait in [1500, 6000, 15_000].map(Duration::from_millis) {
            let started = Instant::now();
            let taken = take_with(slow.clone(), &dir.0, "thr_slow", 1, Phase::Pre, None, wait).await;
            assert_eq!(taken, Taken::TimedOut);
            assert!(started.elapsed() < wait + Duration::from_millis(8500));
            if reached.exists() {
                break;
            }
        }
        assert!(reached.exists(), "given up before the tree was written");
        assert!(git_in(&dir.0, &["for-each-ref", "refs/pill/"]).trim().is_empty(), "nothing kept");
    }

    #[tokio::test]
    async fn an_old_turn_reads_as_it_was_after_later_turns_change_the_same_file() {
        if !has_git() {
            return;
        }
        let dir = repo();
        // Turns keyed 10, 20 and 30 (the last piece before each began), each
        // ending 5 pieces on.
        for (turn, body) in [(10u64, "one\nturn one\n"), (20, "one\nturn one\nturn two\n"), (30, "rewritten\n")] {
            done(take(&dir.0, "thr_hist", turn, Phase::Pre, None).await);
            write(&dir.0, "a.txt", body);
            done(take(&dir.0, "thr_hist", turn, Phase::Post, Some(turn + 5)).await);
        }
        // The first turn's message (piece 11), and its end (piece 15).
        let first = turn_diff(&dir.0, "thr_hist", 11).await.unwrap().unwrap();
        assert_eq!(turn_diff(&dir.0, "thr_hist", 15).await.unwrap().unwrap(), first);
        assert_eq!(first.files.len(), 1);
        assert_eq!((first.additions, first.deletions), (1, 0));
        assert!(first.files[0].patch.contains("+turn one"), "{}", first.files[0].patch);
        assert!(!first.files[0].patch.contains("turn two"));
        let second = turn_diff(&dir.0, "thr_hist", 21).await.unwrap().unwrap();
        assert!(second.files[0].patch.contains("+turn two"));
        assert!(turn_diff(&dir.0, "thr_hist", 9).await.is_none(), "before every checkpoint");
        assert!(turn_diff(&dir.0, "thr_hist", 17).await.is_none(), "after a turn ended, in one with no checkpoints");
    }

    #[tokio::test]
    async fn a_rewind_puts_back_only_what_the_thread_touched() {
        if !has_git() {
            return;
        }
        let dir = repo();
        write(&dir.0, "mine-dirty.txt", "the member's, not committed\n");
        done(take(&dir.0, "thr_rw", 1, Phase::Pre, None).await);
        write(&dir.0, "a.txt", "changed by the thread\n");
        write(&dir.0, "made/deep/new.txt", "made by the thread\n");
        done(take(&dir.0, "thr_rw", 1, Phase::Post, Some(1)).await);
        done(take(&dir.0, "thr_rw", 2, Phase::Pre, None).await);
        write(&dir.0, "a.txt", "changed again\n");
        done(take(&dir.0, "thr_rw", 2, Phase::Post, Some(2)).await);
        // Someone else, after: an unrelated file, untracked.
        write(&dir.0, "unrelated.txt", "someone else's\n");
        let index = std::fs::read(dir.0.join(".git/index")).unwrap();

        let plan = preview(Some(&dir.0), "thr_rw", Some(1)).await.unwrap();
        assert!(plan.has_git_checkpoints);
        assert_eq!(plan.checkpoint_turns(), 2);
        assert!(!preview_at(Some(&dir.0), "thr_rw", 1, &Shown::all()).await.unwrap().has_git_checkpoints, "before every checkpoint: the conversation alone");
        // Turn 1 (key 1) ended at piece 1 in this test's numbering: a
        // message at 2 is in turn 2 (key 2 is the last piece before it).
        assert!(!preview_at(Some(&dir.0), "thr_rw", 2, &Shown::all()).await.unwrap().has_git_checkpoints, "piece 2 is past turn 1's end and is no turn 2's");
        // Only the turns the version shows: one whose first piece it does
        // not (set aside by a rewind to piece 2) is never read.
        let aside = vec![
            ThreadVersion { n: 1, parent: 0, edited: None, from: Some(0), until: Some(9), message: None, text: String::new(), by: None, at: 0 },
            ThreadVersion { n: 2, parent: 1, edited: Some(2), from: Some(10), until: None, message: None, text: String::new(), by: None, at: 0 },
        ];
        let shown = preview_at(Some(&dir.0), "thr_rw", 1 + 1, &Shown::of(aside, Some(2))).await.unwrap();
        assert!(!shown.has_git_checkpoints, "{shown:?}");
        let paths: Vec<(&str, &str, bool)> = plan.affected_files.iter().map(|file| (file.path.as_str(), file.status.as_str(), file.external_conflict)).collect();
        assert_eq!(paths, vec![("a.txt", "modified", false), ("made/deep/new.txt", "deleted", false)]);

        let restored = restore(&dir.0, "thr_rw", 1, false).await.unwrap();
        assert_eq!(restored.restored, vec!["a.txt".to_owned(), "made/deep/new.txt".to_owned()]);
        assert!(restored.safety_ref.as_deref().is_some_and(|reference| reference.starts_with("refs/pill/checkpoints/thr_rw/safety-")));
        assert_eq!(read(&dir.0, "a.txt").as_deref(), Some("one\n"));
        assert!(!dir.0.join("made").exists(), "the folders it made, empty now, are gone");
        assert_eq!(read(&dir.0, "mine-dirty.txt").as_deref(), Some("the member's, not committed\n"));
        assert_eq!(read(&dir.0, "unrelated.txt").as_deref(), Some("someone else's\n"));
        assert_eq!(read(&dir.0, "keep.txt").as_deref(), Some("keep, staged\n"));
        assert_eq!(std::fs::read(dir.0.join(".git/index")).unwrap(), index, "the real index is never written");
    }

    #[tokio::test]
    async fn a_file_changed_outside_the_thread_is_a_conflict_until_confirmed() {
        if !has_git() {
            return;
        }
        let dir = repo();
        done(take(&dir.0, "thr_cf", 1, Phase::Pre, None).await);
        write(&dir.0, "a.txt", "the thread's\n");
        done(take(&dir.0, "thr_cf", 1, Phase::Post, None).await);
        write(&dir.0, "a.txt", "the member's, since\n");
        let plan = preview(Some(&dir.0), "thr_cf", Some(1)).await.unwrap();
        assert_eq!(plan.conflicts(), vec!["a.txt".to_owned()]);
        assert_eq!(restore(&dir.0, "thr_cf", 1, false).await, Err(RestoreError::Conflicts(vec!["a.txt".to_owned()])));
        assert_eq!(read(&dir.0, "a.txt").as_deref(), Some("the member's, since\n"), "refused, nothing touched");
        restore(&dir.0, "thr_cf", 1, true).await.unwrap();
        assert_eq!(read(&dir.0, "a.txt").as_deref(), Some("one\n"));
    }

    #[tokio::test]
    async fn a_failed_restore_is_rolled_back_from_the_safety_snapshot() {
        if !has_git() {
            return;
        }
        let dir = repo();
        done(take(&dir.0, "thr_fail", 1, Phase::Pre, None).await);
        write(&dir.0, "a.txt", "the thread's\n");
        write(&dir.0, "b-new.txt", "made\n");
        done(take(&dir.0, "thr_fail", 1, Phase::Post, None).await);
        // The removal of `b-new.txt` happens, then the write of `a.txt` fails.
        let err = restore_with(&dir.0, "thr_fail", 1, false, Some(1)).await.unwrap_err();
        assert!(matches!(err, RestoreError::Failed { rolled_back: true, .. }), "{err:?}");
        assert_eq!(read(&dir.0, "a.txt").as_deref(), Some("the thread's\n"));
        assert_eq!(read(&dir.0, "b-new.txt").as_deref(), Some("made\n"), "put back from the snapshot");
    }

    #[tokio::test]
    async fn old_turns_are_pruned_and_a_deleted_thread_leaves_no_refs() {
        if !has_git() {
            return;
        }
        let dir = repo();
        let repo = Repo::open(&dir.0).await.unwrap();
        for turn in 1..=4u64 {
            done(take(&dir.0, "thr_prune", turn, Phase::Pre, None).await);
            done(take(&dir.0, "thr_prune", turn, Phase::Post, None).await);
        }
        done(take(&dir.0, "thr_other", 1, Phase::Pre, None).await);
        prune_in(&repo, "thr_prune", 2, Instant::now() + READ_WAIT).await.unwrap();
        assert_eq!(repo.turns("thr_prune").await, vec![3, 4]);
        forget_thread(&dir.0, "thr_prune").await;
        assert!(repo.turns("thr_prune").await.is_empty());
        assert_eq!(repo.turns("thr_other").await, vec![1], "another thread's are kept");
    }

    #[test]
    fn a_seq_is_in_the_last_turn_that_began_before_it_unless_that_turn_ended() {
        let turns = [10, 20, 30];
        let ends = BTreeMap::from([(10, 15), (20, 28)]);
        assert_eq!(turn_of(&turns, &ends, 10, None), None, "the key itself is before the turn");
        assert_eq!(turn_of(&turns, &ends, 11, None), Some(10));
        assert_eq!(turn_of(&turns, &ends, 15, None), Some(10), "its last piece");
        assert_eq!(turn_of(&turns, &ends, 16, None), None, "between turns, in one with no checkpoint");
        assert_eq!(turn_of(&turns, &ends, 21, None), Some(20));
        assert_eq!(turn_of(&turns, &ends, 99, Some(30)), Some(30), "the turn running now, not ended yet");
        assert_eq!(turn_of(&turns, &ends, 99, None), None, "a turn whose end was lost (a restart): not told apart from a later one");
        assert_eq!(turn_of(&[], &ends, 5, None), None);
    }

    #[tokio::test]
    async fn a_failed_post_still_keeps_its_end_and_an_overlap_flags_every_path() {
        if !has_git() {
            return;
        }
        let dir = repo();
        let repo = Repo::open(&dir.0).await.unwrap();
        done(take(&dir.0, "thr_end", 10, Phase::Pre, None).await);
        write(&dir.0, "a.txt", "the thread's\n");
        // The post could not be taken: its end is still named, at the pre.
        let open = OpenTurn { key: 10, overlap: true };
        close_marks(&repo, "thr_end", 10, &Taken::TimedOut, Some(14), open.overlap).await;
        let marks = repo.marks("thr_end", Instant::now() + READ_WAIT).await.unwrap();
        assert_eq!(marks.ends.get(&10), Some(&14));
        assert!(marks.overlaps.contains(&10));
        assert_eq!(turn_of(&marks.turns, &marks.ends, 12, None), Some(10));
        assert_eq!(turn_of(&marks.turns, &marks.ends, 15, None), None);
        // Another thread ran beside it: the path it changed is a conflict.
        let plan = preview_at(Some(&dir.0), "thr_end", 11, &Shown::all()).await.unwrap();
        assert_eq!(plan.conflicts(), vec!["a.txt".to_owned()], "{plan:?}");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_restore_never_follows_a_link_out_nor_removes_an_ignored_file() {
        if !has_git() {
            return;
        }
        // A folder the thread made, a link to elsewhere now.
        let dir = repo();
        let elsewhere = Dir::new("elsewhere");
        write(&elsewhere.0, "made/new.txt", "not the checkout's\n");
        done(take(&dir.0, "thr_link", 1, Phase::Pre, None).await);
        write(&dir.0, "made/new.txt", "made by the thread\n");
        done(take(&dir.0, "thr_link", 1, Phase::Post, Some(5)).await);
        std::fs::remove_dir_all(dir.0.join("made")).unwrap();
        std::os::unix::fs::symlink(elsewhere.0.join("made"), dir.0.join("made")).unwrap();
        let refused = restore(&dir.0, "thr_link", 1, true).await.unwrap_err();
        assert!(matches!(&refused, RestoreError::Unsafe(paths) if paths == &vec!["made/new.txt".to_owned()]), "{refused:?}");
        assert_eq!(read(&elsewhere.0, "made/new.txt").as_deref(), Some("not the checkout's\n"), "nothing outside the checkout is touched");

        // A file the thread turned into a folder, now holding an ignored file.
        let dir = repo();
        write(&dir.0, ".gitignore", "ignored/\n*.log\n");
        done(take(&dir.0, "thr_dir", 1, Phase::Pre, None).await);
        std::fs::remove_file(dir.0.join("a.txt")).unwrap();
        write(&dir.0, "a.txt/inner.txt", "the thread's\n");
        done(take(&dir.0, "thr_dir", 1, Phase::Post, Some(5)).await);
        write(&dir.0, "a.txt/debug.log", "ignored, in no checkpoint\n");
        let refused = restore(&dir.0, "thr_dir", 1, true).await.unwrap_err();
        assert!(matches!(&refused, RestoreError::Unsafe(paths) if paths.contains(&"a.txt".to_owned())), "{refused:?}");
        assert_eq!(read(&dir.0, "a.txt/debug.log").as_deref(), Some("ignored, in no checkpoint\n"));
    }

    #[tokio::test]
    async fn a_rollback_keeps_a_large_file_its_snapshot_left_out() {
        if !has_git() {
            return;
        }
        let dir = repo();
        done(take(&dir.0, "thr_big", 1, Phase::Pre, None).await);
        write(&dir.0, "big.bin", "small at first\n");
        write(&dir.0, "a.txt", "the thread's\n");
        done(take(&dir.0, "thr_big", 1, Phase::Post, Some(5)).await);
        // Grown past what a snapshot keeps since, then a restore that fails.
        std::fs::File::options().write(true).open(dir.0.join("big.bin")).unwrap().set_len(LARGE_UNTRACKED + 1).unwrap();
        let err = restore_with(&dir.0, "thr_big", 1, true, Some(0)).await.unwrap_err();
        assert!(matches!(err, RestoreError::Failed { rolled_back: true, .. }), "{err:?}");
        assert_eq!(std::fs::metadata(dir.0.join("big.bin")).unwrap().len(), LARGE_UNTRACKED + 1, "the large file stays");
    }

    /// GA-P2-2: a rollback leaves the large files its own snapshot left
    /// out, and those alone: a tracked one past the limit the restore wrote
    /// is in no such list, and goes.
    #[tokio::test]
    async fn a_rollback_keeps_only_the_large_files_its_snapshot_named() {
        if !has_git() {
            return;
        }
        let large = |dir: &Path, path: &str| std::fs::File::create(dir.join(path)).unwrap().set_len(LARGE_UNTRACKED + 1).unwrap();
        let dir = repo();
        let repo = Repo::open(&dir.0).await.unwrap();
        large(&dir.0, "left-out.bin");
        let Snapshot { tree, skipped, .. } = repo.snapshot(Instant::now() + READ_WAIT).await.unwrap();
        let left_out: BTreeSet<String> = skipped.into_iter().collect();
        assert_eq!(left_out, BTreeSet::from(["left-out.bin".to_owned()]));
        // The restore being undone wrote this one: the snapshot never saw it.
        large(&dir.0, "tracked.bin");
        let paths = ["left-out.bin".to_owned(), "tracked.bin".to_owned()];
        repo.put_back(&tree, &paths, KeepLarge::Exact(&left_out), None, Instant::now() + READ_WAIT).await.unwrap();
        assert!(!dir.0.join("tracked.bin").exists(), "not in the snapshot, nor left out of it: gone");
        assert_eq!(std::fs::metadata(dir.0.join("left-out.bin")).unwrap().len(), LARGE_UNTRACKED + 1, "what no snapshot could bring back stays");
        // An undo is not told what was left out: any over the limit stays.
        large(&dir.0, "tracked.bin");
        repo.put_back(&tree, &paths, KeepLarge::AnyOverLimit, None, Instant::now() + READ_WAIT).await.unwrap();
        assert!(dir.0.join("tracked.bin").exists() && dir.0.join("left-out.bin").exists());
    }

    /// GA-P2-3: a turn whose `post` was never taken (timed out, or cut off
    /// by a crash) is read as ending where the next began, or now: an edit
    /// made by hand since reads as the turn's own, so every path of it is
    /// a conflict, put back only once confirmed.
    #[tokio::test]
    async fn a_turn_with_no_post_is_a_conflict_until_confirmed() {
        if !has_git() {
            return;
        }
        // The last turn: read against the files as they are now.
        let dir = repo();
        done(take(&dir.0, "thr_nopost", 1, Phase::Pre, None).await);
        write(&dir.0, "a.txt", "the thread's\n");
        write(&dir.0, "a.txt", "the member's, since\n");
        let plan = preview(Some(&dir.0), "thr_nopost", Some(1)).await.unwrap();
        assert_eq!(plan.conflicts(), vec!["a.txt".to_owned()], "{plan:?}");
        assert_eq!(restore(&dir.0, "thr_nopost", 1, false).await, Err(RestoreError::Conflicts(vec!["a.txt".to_owned()])));
        assert_eq!(read(&dir.0, "a.txt").as_deref(), Some("the member's, since\n"), "refused, nothing touched");
        restore(&dir.0, "thr_nopost", 1, true).await.unwrap();
        assert_eq!(read(&dir.0, "a.txt").as_deref(), Some("one\n"));

        // An earlier one: read against the next turn's `pre`, which holds
        // the member's edit between them. The next turn's own file, its
        // `post` taken, is no conflict.
        let dir = repo();
        done(take(&dir.0, "thr_midpost", 1, Phase::Pre, None).await);
        write(&dir.0, "a.txt", "the member's, between turns\n");
        done(take(&dir.0, "thr_midpost", 2, Phase::Pre, None).await);
        write(&dir.0, "b.txt", "the thread's\n");
        done(take(&dir.0, "thr_midpost", 2, Phase::Post, Some(5)).await);
        let plan = preview(Some(&dir.0), "thr_midpost", Some(1)).await.unwrap();
        assert_eq!(plan.affected_files.len(), 2, "{plan:?}");
        assert_eq!(plan.conflicts(), vec!["a.txt".to_owned()], "{plan:?}");
    }

    /// An undo puts files back from the thread's own safety snapshots
    /// alone, never from another ref or a pattern it is handed.
    #[tokio::test]
    async fn an_undo_takes_only_a_safety_snapshot_of_its_own_thread() {
        assert!(is_safety_ref("thr_a", "refs/pill/checkpoints/thr_a/safety-1797985203588"));
        for other in [
            "refs/heads/work",
            "HEAD",
            "--format=%(refname)",
            "refs/pill/checkpoints/thr_b/safety-1",
            "refs/pill/checkpoints/thr_a/1/pre",
            "refs/pill/checkpoints/thr_a/safety-",
            "refs/pill/checkpoints/thr_a/safety-*",
            "refs/pill/checkpoints/thr_a/safety-1/../../thr_b/safety-1",
            "refs/pill/checkpoints/thr_a/safety-1\n",
        ] {
            assert!(!is_safety_ref("thr_a", other), "{other:?}");
        }
        if !has_git() {
            return;
        }
        let dir = repo();
        let repo = Repo::open(&dir.0).await.unwrap();
        write(&dir.0, "a.txt", "as it is\n");
        let refused = undo_in(&repo, "thr_a", "refs/heads/work", &["a.txt".to_owned()], &[], Instant::now() + READ_WAIT).await.unwrap_err();
        assert!(refused.contains("no safety snapshot"), "{refused}");
        assert_eq!(read(&dir.0, "a.txt").as_deref(), Some("as it is\n"), "nothing put back");
    }

    /// R2-P1-1: a restore follows the files, not the conversation. Turns an
    /// edit set aside still left their edits on disk, so a restore past the
    /// edit puts theirs back too; a restoring rewind marks its turns undone,
    /// so a rewind further back right after finds no false conflict; and an
    /// undo of it makes them count again.
    #[tokio::test]
    async fn a_restore_follows_the_files_not_the_conversation() {
        if !has_git() {
            return;
        }
        let dir = repo();
        for (turn, path) in [(10u64, "a.txt"), (20, "b.txt"), (30, "c.txt")] {
            done(take(&dir.0, "thr_line", turn, Phase::Pre, None).await);
            write(&dir.0, path, &format!("turn {turn}\n"));
            done(take(&dir.0, "thr_line", turn, Phase::Post, Some(turn + 5)).await);
        }
        // Version 2: an edit of the message at 21 (turn 20's), running from 31.
        let edited = vec![
            ThreadVersion { n: 1, parent: 0, edited: None, from: Some(0), until: Some(30), message: None, text: String::new(), by: None, at: 0 },
            ThreadVersion { n: 2, parent: 1, edited: Some(21), from: Some(31), until: None, message: Some("msg".into()), text: String::new(), by: None, at: 0 },
        ];
        let plan = preview_at(Some(&dir.0), "thr_line", 11, &Shown::of(edited, Some(2))).await.unwrap();
        let paths: Vec<&str> = plan.affected_files.iter().map(|file| file.path.as_str()).collect();
        assert_eq!(paths, vec!["a.txt", "b.txt", "c.txt"], "the edited-away turn's file too: {plan:?}");
        assert!(plan.conflicts().is_empty(), "{plan:?}");

        // A restoring rewind to turn 20, then one further back before sending.
        let restored = restore(&dir.0, "thr_line", 20, false).await.unwrap();
        assert_eq!(restored.undone, vec![20, 30]);
        let back = preview(Some(&dir.0), "thr_line", Some(10)).await.unwrap();
        let paths: Vec<&str> = back.affected_files.iter().map(|file| file.path.as_str()).collect();
        assert_eq!(paths, vec!["a.txt"], "the undone turns no longer count: {back:?}");
        assert!(back.conflicts().is_empty(), "no false conflict: {back:?}");

        // Undone (the record refused): the files back, the turns counted again.
        let repo = Repo::open(&dir.0).await.unwrap();
        undo_in(&repo, "thr_line", restored.safety_ref.as_deref().unwrap(), &restored.restored, &restored.undone, Instant::now() + READ_WAIT).await.unwrap();
        assert!(repo.marks("thr_line", Instant::now() + READ_WAIT).await.unwrap().undone.is_empty());
        assert_eq!(read(&dir.0, "c.txt").as_deref(), Some("turn 30\n"));
        let again = preview(Some(&dir.0), "thr_line", Some(10)).await.unwrap();
        assert_eq!(again.affected_files.len(), 3, "{again:?}");
    }

    /// Review 3 R3-P2-5 / R3-P2-6: a restore to a point whose conversation
    /// rests on turns an earlier rewind put back is told apart (forward into
    /// the parent's tail, or an older version after new turns ran); one
    /// further back is not, and its counts follow the one lineage of the
    /// files (with checkpoints, put back already).
    #[tokio::test]
    async fn a_restore_resting_on_undone_turns_is_told_apart_and_counts_follow_one_lineage() {
        if !has_git() {
            return;
        }
        let dir = repo();
        let t = "thr_lineage";
        for (turn, path) in [(10u64, "a.txt"), (20, "b.txt"), (30, "c.txt")] {
            done(take(&dir.0, t, turn, Phase::Pre, None).await);
            write(&dir.0, path, &format!("turn {turn}\n"));
            done(take(&dir.0, t, turn, Phase::Post, Some(turn + 5)).await);
        }
        // A restoring rewind to turn 20's message (21): turns 20 and 30 undone.
        let restored = restore(&dir.0, t, 20, false).await.unwrap();
        assert_eq!(restored.undone, vec![20, 30]);
        // Before sending (the new version waits, read as its parent): further
        // back to turn 10's message is fine, and counted on one lineage.
        let back = preview_at(Some(&dir.0), t, 11, &Shown::all()).await.unwrap();
        assert!(!back.rests_on_undone, "{back:?}");
        assert_eq!((back.checkpoint_turns(), back.undone_after), (1, 2), "one turn with checkpoints, two put back already: {back:?}");
        // Forward into the parent's tail: the messages of turns put back.
        for seq in [21, 31] {
            let forward = preview_at(Some(&dir.0), t, seq, &Shown::all()).await.unwrap();
            assert!(forward.rests_on_undone, "piece {seq}: {forward:?}");
        }
        // The new version runs turn 40; version 1, named, still shows 20 and 30.
        done(take(&dir.0, t, 40, Phase::Pre, None).await);
        write(&dir.0, "d.txt", "turn 40\n");
        done(take(&dir.0, t, 40, Phase::Post, Some(45)).await);
        let versions = vec![
            ThreadVersion { n: 1, parent: 0, edited: None, from: Some(0), until: Some(39), message: None, text: String::new(), by: None, at: 0 },
            ThreadVersion { n: 2, parent: 1, edited: Some(21), from: Some(40), until: None, message: Some("msg".into()), text: String::new(), by: None, at: 0 },
        ];
        let older = preview_at(Some(&dir.0), t, 31, &Shown::of(versions.clone(), Some(1))).await.unwrap();
        assert!(older.rests_on_undone, "an older version after new turns: {older:?}");
        let newest = preview_at(Some(&dir.0), t, 41, &Shown::of(versions.clone(), Some(2))).await.unwrap();
        assert!(!newest.rests_on_undone, "{newest:?}");
        assert_eq!((newest.checkpoint_turns(), newest.undone_after), (1, 0), "{newest:?}");
        let root = preview_at(Some(&dir.0), t, 11, &Shown::of(versions, Some(2))).await.unwrap();
        assert!(!root.rests_on_undone, "turn 10 is on disk: {root:?}");
        assert_eq!((root.checkpoint_turns(), root.undone_after), (2, 2), "turns 10 and 40 with checkpoints, 20 and 30 put back: {root:?}");
    }

    fn thread_row(thread: &ThreadId, folder: &Path) -> ThreadRow {
        ThreadRow {
            thread: thread.clone(),
            chat: format!("chat-{}", thread.as_str()),
            title: "t".into(),
            harness: "mock".into(),
            model: None,
            folder: folder.to_string_lossy().into_owned(),
            parent: None,
            token: None,
            merge: "{}".into(),
            quiet_after_ms: None,
            created_at: 1,
            ask_before: pill_proto::wire::AskBefore::default(),
            effort: None,
            run_auth: None,
        }
    }

    /// Review 3 R3-P2-3: a turn's end that a rewind took under the thread's
    /// lock is never taken again by the `post` that waited behind it: its
    /// `post` is not written over with the restored files, and it has one
    /// end mark.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_turns_end_a_rewind_took_is_never_taken_again_by_its_late_post() {
        if !has_git() {
            return;
        }
        let dir = repo();
        let thread: ThreadId = "thr_01ARZ3NDEKTSV4RRFFQ69G5FB3".parse().unwrap();
        let t = thread.as_str();
        done(take(&dir.0, t, 10, Phase::Pre, None).await);
        open_turns().insert(t.to_owned(), OpenTurn { key: 10, overlap: false });
        write(&dir.0, "a.txt", "turn 10\n");
        // The rewind holds the lock; the follow loop's `post` waits behind it.
        let lock = lock_of(t);
        let held = lock.clone().lock_owned().await;
        post_turn(&thread_row(&thread, &dir.0), 15);
        let repo = Repo::open(&dir.0).await.unwrap();
        close_turn(&repo, t, &OpenTurn { key: 10, overlap: false }, 12).await;
        close_open(t, 10);
        let post = git_in(&dir.0, &["rev-parse", &ref_name(t, 10, Phase::Post)]);
        write(&dir.0, "a.txt", "restored\n");
        drop(held);
        tokio::time::sleep(Duration::from_millis(500)).await;
        let _after = lock.lock().await;
        assert_eq!(git_in(&dir.0, &["rev-parse", &ref_name(t, 10, Phase::Post)]), post, "its post is the rewind's, not written over");
        let ends: Vec<String> = repo.refs_of(t, Instant::now() + READ_WAIT).await.unwrap().into_iter().filter(|reference| reference.contains("/end/")).collect();
        assert_eq!(ends, vec![end_ref(t, 10, 12)], "one end mark");
    }

    /// A node whose threads work in a checkout of one committed file.
    async fn node_in_a_checkout(name: &str) -> (crate::node::test_node::Place, Arc<Node>) {
        let place = crate::node::test_node::Place::new(name);
        checkout_at(&place.work());
        let node = place.node().await;
        (place, node)
    }

    /// A checkout of one committed file, made at `dir`.
    fn checkout_at(dir: &Path) {
        std::fs::create_dir_all(dir).unwrap();
        git_in(dir, &["init", "-q", "-b", "work"]);
        write(dir, "a.txt", "one\n");
        git_in(dir, &["add", "."]);
        git_in(dir, &["commit", "-q", "-m", "first"]);
    }

    /// Waits until `count` hold a thread's lock or are about to wait for it:
    /// the table and the test's own `lock` are two of them.
    async fn held_by(lock: &Arc<tokio::sync::Mutex<()>>, count: usize) {
        let until = Instant::now() + Duration::from_secs(20);
        while Arc::strong_count(lock) != count {
            assert!(Instant::now() < until, "{} hold the lock, not {count}", Arc::strong_count(lock));
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    fn refs_of_thread(folder: &Path, row: &ThreadRow) -> Vec<String> {
        git_in(folder, &["for-each-ref", "--format=%(refname) %(objectname)"]).lines().filter(|line| line.contains(row.thread.as_str())).map(str::to_owned).collect()
    }

    /// A turn's end that takes longer than one checkpoint may is still waited
    /// for as the folder is left to a VM; one that takes longer than two is
    /// not, and is said to be still kept.
    #[tokio::test(start_paused = true)]
    async fn a_folder_left_to_a_vm_waits_for_a_slow_end_and_no_longer() {
        let thread: ThreadId = "thr_01ARZ3NDEKTSV4RRFFQ69G5FC1".parse().unwrap();
        let held = hold_for_test(&thread).await;
        tokio::spawn(async move {
            tokio::time::sleep(CHECKPOINT_WAIT + CHECKPOINT_WAIT / 2).await;
            drop(held);
        });
        assert!(left_to_vm(&thread).await, "a slow end was not waited for");
        let _held = hold_for_test(&thread).await;
        open_turns().insert(thread.as_str().to_owned(), OpenTurn { key: 1, overlap: false });
        let began = tokio::time::Instant::now();
        assert!(!left_to_vm(&thread).await, "it is still being kept");
        assert_eq!(began.elapsed().as_secs(), (CHECKPOINT_WAIT * 2).as_secs());
        assert_eq!(open_key(thread.as_str()), None, "its end is kept later");
    }

    /// A turn the node or the harness began is looked for in no checkout, and
    /// marked active in none, where its thread runs in an Isolated VM or under
    /// one, or comes to while the look waits for the thread's lock.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_turn_that_began_is_not_looked_for_where_a_vm_writes() {
        if !has_git() {
            return;
        }
        let (place, node) = node_in_a_checkout("began-vm").await;
        let alone = place.thread(node.store(), "alone", None);
        let parent = place.thread(node.store(), "parent", None);
        let helper = place.thread(node.store(), "helper", Some(&parent));
        let beside = place.thread(node.store(), "beside", None);
        let active = |row: &ThreadRow| guard(&ACTIVE).at.contains_key(row.thread.as_str());

        let lock = lock_of(beside.thread.as_str());
        turn_began(&node, &beside);
        held_by(&lock, 2).await;
        assert!(active(&beside), "outside any VM it is marked");

        for (row, isolated) in [(&alone, &alone), (&helper, &parent)] {
            let lock = lock_of(row.thread.as_str());
            let held = lock.clone().lock_owned().await;
            turn_began(&node, row);
            assert_eq!(Arc::strong_count(&lock), 4, "{}: its look waits for the lock", row.title);
            node.shared.vm.keep_in(isolated.thread.as_str()).unwrap();
            drop(held);
            held_by(&lock, 2).await;
            assert!(!active(row), "{}: looked for once a VM writes there", row.title);
            // Isolated already: nothing is even begun.
            turn_began(&node, row);
            assert_eq!(Arc::strong_count(&lock), 2, "{}: a look was begun", row.title);
            assert!(!active(row), "{}", row.title);
        }
        deactivate(beside.thread.as_str());
        node.engine.shutdown().await;
    }

    /// A turn that began is looked up in the store twice, by the thread's
    /// follower and once more under the thread's lock. With the store held by
    /// another at either, the rest of the runtime goes on, here on its one
    /// worker.
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn a_turn_that_began_looks_at_a_held_store_off_the_runtime() {
        use crate::held_store::{next_at, stalled, stalls, steps, ticking};
        if !has_git() {
            return;
        }
        let (place, node) = node_in_a_checkout("began-held").await;
        let row = place.thread(node.store(), "began", None);
        let ticks = ticking();
        let lock = lock_of(row.thread.as_str());
        let held = lock.clone().lock_owned().await;

        let (on, of) = (node.clone(), row.clone());
        let ((), looks) = steps(&node, &ticks, async move { turn_began(&on, &of) }).await;
        assert_eq!(looks.len(), 1, "{looks:?}");
        assert!(looks[0].0.starts_with("store::Store::thread_parent_lookup < node::Shared::isolated_ancestor"), "{looks:?}");
        assert!(stalled(&looks).is_empty(), "{looks:?}");

        let next = next_at(&node, "store::Store::thread_parent_lookup < node::Shared::isolated_ancestor");
        drop(held);
        let look = next.held(&node);
        let stood_still = stalls(&ticks);
        assert!(look.waits(), "its look under the lock waits for the store still");
        drop(look);
        assert!(!stood_still, "its look under the lock");

        held_by(&lock, 2).await;
        assert!(guard(&ACTIVE).at.contains_key(row.thread.as_str()), "marked once the store is let go");
        deactivate(row.thread.as_str());
        node.engine.shutdown().await;
    }

    /// As [`a_turn_that_began_looks_at_a_held_store_off_the_runtime`], for a
    /// turn's checkpoint before it, a rewind and a thread's removal.
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn what_a_checkpoint_and_a_rewind_ask_of_a_held_store_stalls_nothing_else() {
        use crate::held_store::{stalled, steps, ticking};
        if !has_git() {
            return;
        }
        let (place, node) = node_in_a_checkout("rewind-held").await;
        let row = place.thread(node.store(), "rewinds", None);
        crate::node::test_node::chat_in_engine(&node, &row.chat, Path::new(&row.folder)).await;
        let ticks = ticking();
        let asked = |what: &str, looks: &[(String, bool)], expected: &[&str]| {
            for at in expected {
                assert!(looks.iter().any(|(from, _)| from.starts_with(at)), "{what}: {at}: {looks:?}");
            }
            assert!(stalled(looks).is_empty(), "{what}: {looks:?}");
        };

        let (on, of) = (node.clone(), row.clone());
        let (_, looks) = steps(&node, &ticks, async move { pre_turn(&on, &of).await }).await;
        asked("before a turn", &looks, &["store::Store::thread < checkpoints::last_seq < checkpoints::pre_turn"]);
        assert!(open_turns().contains_key(row.thread.as_str()), "the premise: the rewind closes its turn");

        let order: ReadRewind = serde_json::from_value(serde_json::json!({ "id": "r1", "thread": row.thread, "message_seq": 1 })).unwrap();
        let on = node.clone();
        let (_, looks) = steps(&node, &ticks, async move { read_rewind(&on, &order).await }).await;
        asked("a rewind read", &looks, &["store::Store::thread < checkpoints::read_rewind"]);

        let order: RewindOrder = serde_json::from_value(serde_json::json!({ "id": "r2", "thread": row.thread, "message_seq": 1, "restore_files": true })).unwrap();
        let on = node.clone();
        let (_, looks) = steps(&node, &ticks, async move { rewind(&on, &order).await }).await;
        asked("a rewind", &looks, &["store::Store::thread < checkpoints::rewind", "store::Store::thread < checkpoints::last_seq < checkpoints::rewind"]);

        let (on, of) = (node.clone(), row.clone());
        let ((), looks) = steps(&node, &ticks, async move { forget_for_removal(&on, &of.thread, Some(&of)).await }).await;
        asked("a thread's removal", &looks, &["store::Store::worktree < checkpoints::forget_for_removal"]);
        let (on, of, at) = (node.clone(), row.thread.clone(), place.work());
        let ((), looks) = steps(&node, &ticks, async move { defer_sweeps(&on, &of, &[at]) }).await;
        asked("a sweep kept for later", &looks, &["store::Store::defer_sweeps < checkpoints::defer_sweeps"]);
        node.engine.shutdown().await;
    }

    /// The checkpoint of a turn never given is let go, but where its thread
    /// runs in an Isolated VM or under one, or comes to while that waits for
    /// the thread's lock: no git runs there, so its refs stay.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_turn_not_given_runs_no_git_where_a_vm_writes() {
        if !has_git() {
            return;
        }
        let (place, node) = node_in_a_checkout("not-given-vm").await;
        let alone = place.thread(node.store(), "alone", None);
        let parent = place.thread(node.store(), "parent", None);
        let helper = place.thread(node.store(), "helper", Some(&parent));
        let beside = place.thread(node.store(), "beside", None);
        let open = |row: &ThreadRow| open_turns().insert(row.thread.as_str().to_owned(), OpenTurn { key: 10, overlap: false });
        for row in [&alone, &helper, &beside] {
            done(take(&place.work(), row.thread.as_str(), 10, Phase::Pre, None).await);
            assert_eq!(refs_of_thread(&place.work(), row).len(), 1, "{}", row.title);
            open(row);
        }

        let lock = lock_of(beside.thread.as_str());
        turn_not_given(&node, &beside);
        held_by(&lock, 2).await;
        assert!(refs_of_thread(&place.work(), &beside).is_empty(), "outside any VM it is let go");

        for (row, isolated) in [(&alone, &alone), (&helper, &parent)] {
            let kept = refs_of_thread(&place.work(), row);
            let lock = lock_of(row.thread.as_str());
            let held = lock.clone().lock_owned().await;
            turn_not_given(&node, row);
            assert_eq!(Arc::strong_count(&lock), 4, "{}: it waits for the lock", row.title);
            node.shared.vm.keep_in(isolated.thread.as_str()).unwrap();
            drop(held);
            held_by(&lock, 2).await;
            assert_eq!(refs_of_thread(&place.work(), row), kept, "{}: git ran once a VM writes there", row.title);
            // Isolated already: nothing is even begun, and it is open no more.
            open(row);
            turn_not_given(&node, row);
            assert_eq!(Arc::strong_count(&lock), 2, "{}: git was to run", row.title);
            assert_eq!(open_key(row.thread.as_str()), None, "{}", row.title);
            assert_eq!(refs_of_thread(&place.work(), row), kept, "{}", row.title);
        }
        node.engine.shutdown().await;
    }

    /// An undo of a refused rewind puts the files back, but where its thread
    /// comes to run in an Isolated VM, or under one, while the undo waits for
    /// the thread's lock: it lets go of what is held and touches no file.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_undo_puts_no_file_back_where_a_vm_came_to_write() {
        if !has_git() {
            return;
        }
        let (place, node) = node_in_a_checkout("undo-vm").await;
        let work = place.work();
        let alone = place.thread(node.store(), "alone", None);
        let parent = place.thread(node.store(), "parent", None);
        let helper = place.thread(node.store(), "helper", Some(&parent));
        let beside = place.thread(node.store(), "beside", None);
        for (row, isolated) in [(&beside, None), (&alone, Some(&alone)), (&helper, Some(&parent))] {
            // A turn changed the file, and a rewind put it back.
            let t = row.thread.as_str();
            write(&work, "a.txt", "one\n");
            done(take(&work, t, 1, Phase::Pre, None).await);
            write(&work, "a.txt", "the turn's\n");
            done(take(&work, t, 1, Phase::Post, Some(5)).await);
            let put_back = restore(&work, t, 1, true).await.unwrap();
            assert_eq!(read(&work, "a.txt").as_deref(), Some("one\n"));
            let undo = RewindUndo { safety_ref: put_back.safety_ref, paths: put_back.restored, turns: put_back.undone };
            let pending = || Pending { until: Instant::now() + Duration::from_secs(60), generation: 0, undo: None, held_before: HashSet::new() };
            guard(&PENDING).insert(t.to_owned(), pending());
            let refs = refs_of_thread(&work, row);

            let lock = lock_of(t);
            let held = lock.clone().lock_owned().await;
            let undoing = {
                let (node, row, undo) = (node.clone(), row.clone(), undo.clone());
                tokio::spawn(async move { undo_rewind(&node, &row, &undo, rewind_frame("undo", &row.thread), Instant::now() + Duration::from_secs(30)).await })
            };
            // Past its first look at where the thread runs.
            held_by(&lock, 4).await;
            if let Some(isolated) = isolated {
                node.shared.vm.keep_in(isolated.thread.as_str()).unwrap();
            }
            drop(held);
            let said = undoing.await.unwrap();
            assert!(!rewind_pending(&row.thread), "{}: what is held for it still waits", row.title);
            assert_eq!(said.error, None, "{}", row.title);
            if isolated.is_none() {
                assert_eq!((said.restored, said.rolled_back), (vec!["a.txt".to_owned()], true));
                assert_eq!(read(&work, "a.txt").as_deref(), Some("the turn's\n"), "outside any VM it is undone");
                continue;
            }
            assert_eq!(said, rewind_frame("undo", &row.thread), "{}", row.title);
            assert_eq!(read(&work, "a.txt").as_deref(), Some("one\n"), "{}: a file was put back where a VM writes", row.title);
            assert_eq!(refs_of_thread(&work, row), refs, "{}: git ran where a VM writes", row.title);

            // Isolated already: the lock is not even waited for.
            let _held = lock.clone().lock_owned().await;
            guard(&PENDING).insert(t.to_owned(), pending());
            let at_once = undo_rewind(&node, row, &undo, rewind_frame("undo", &row.thread), Instant::now() + Duration::from_secs(30));
            let said = tokio::time::timeout(Duration::from_secs(5), at_once).await.expect("it waited for the lock");
            assert_eq!(said, rewind_frame("undo", &row.thread), "{}", row.title);
            assert!(!rewind_pending(&row.thread), "{}", row.title);
        }
        node.engine.shutdown().await;
    }

    /// A removed thread's checkpoints are let go, from its folder's repository
    /// and its worktree's, but where it runs in an Isolated VM or under one, or
    /// comes to while that waits for the thread's lock: no git runs in either.
    /// Nor does it where another thread's VM writes, for a thread outside any.
    /// What the node holds in memory of it goes whichever it is.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_removed_threads_checkpoints_are_left_where_a_vm_writes() {
        if !has_git() {
            return;
        }
        let (place, node) = node_in_a_checkout("removed-vm").await;
        let root = Dir::new("removed-root");
        checkout_at(&root.0);
        let alone = place.thread(node.store(), "alone", None);
        let parent = place.thread(node.store(), "parent", None);
        let helper = place.thread(node.store(), "helper", Some(&parent));
        let beside = place.thread(node.store(), "beside", None);
        let refs = |row: &ThreadRow| [refs_of_thread(&place.work(), row), refs_of_thread(&root.0, row)];
        let hold = |row: &ThreadRow| {
            let t = row.thread.as_str().to_owned();
            open_turns().insert(t.clone(), OpenTurn { key: 10, overlap: false });
            guard(&ACTIVE).at.insert(t.clone(), place.work());
            guard(&PENDING).insert(t, Pending { until: Instant::now() + Duration::from_secs(60), generation: 0, undo: None, held_before: HashSet::new() });
        };
        let held_in_memory = |row: &ThreadRow| {
            let t = row.thread.as_str();
            open_turns().contains_key(t) || guard(&ACTIVE).at.contains_key(t) || guard(&PENDING).contains_key(t)
        };
        for (row, isolated) in [(&beside, None), (&alone, Some(&alone)), (&helper, Some(&parent))] {
            let worktree = crate::store::ThreadWorktree { source: String::new(), repo_root: root.0.to_string_lossy().into_owned(), branch: None };
            node.store().set_worktree(&row.thread, &worktree).unwrap();
            for repo in [&place.work(), &root.0] {
                done(take(repo, row.thread.as_str(), 10, Phase::Pre, None).await);
            }
            let kept = refs(row);
            assert_eq!(kept.each_ref().map(Vec::len), [1, 1], "{}", row.title);
            hold(row);

            let lock = lock_of(row.thread.as_str());
            let held = lock.clone().lock_owned().await;
            let removing = {
                let (node, row) = (node.clone(), row.clone());
                tokio::spawn(async move { forget_for_removal(&node, &row.thread, Some(&row)).await })
            };
            // Past its first look at where the thread runs.
            held_by(&lock, 4).await;
            if let Some(isolated) = isolated {
                node.shared.vm.keep_in(isolated.thread.as_str()).unwrap();
            }
            drop(held);
            removing.await.unwrap();
            assert!(!held_in_memory(row), "{}: it is held in memory still", row.title);
            if isolated.is_none() {
                assert_eq!(refs(row), [Vec::<String>::new(), Vec::new()], "outside any VM they are let go");
                continue;
            }
            assert_eq!(refs(row), kept, "{}: git ran once a VM writes there", row.title);

            // Isolated already: the lock is not even waited for.
            hold(row);
            let _held = lock.clone().lock_owned().await;
            tokio::time::timeout(Duration::from_secs(5), forget_for_removal(&node, &row.thread, Some(row))).await.expect("it waited for the lock");
            assert!(!held_in_memory(row), "{}: it is held in memory still", row.title);
            assert_eq!(refs(row), kept, "{}: git ran where a VM writes", row.title);
        }

        // Outside any VM, in the repository those write or a folder of a
        // worktree of it: left there, and let go where no VM writes.
        let linked = Dir::new("removed-linked");
        git_in(&place.work(), &["worktree", "add", "-q", "-b", "linked", &linked.0.join("tree").to_string_lossy()]);
        std::fs::create_dir_all(linked.0.join("tree/sub")).unwrap();
        for (name, folder) in [("sibling", place.work()), ("in a worktree", linked.0.join("tree/sub"))] {
            let row = ThreadRow { folder: folder.to_string_lossy().into_owned(), ..place.thread(node.store(), name, None) };
            let worktree = crate::store::ThreadWorktree { source: String::new(), repo_root: root.0.to_string_lossy().into_owned(), branch: None };
            node.store().set_worktree(&row.thread, &worktree).unwrap();
            for repo in [&place.work(), &root.0] {
                done(take(repo, row.thread.as_str(), 10, Phase::Pre, None).await);
            }
            let [here, there] = refs(&row);
            assert_eq!([here.len(), there.len()], [1, 1], "{name}");
            hold(&row);
            forget_for_removal(&node, &row.thread, Some(&row)).await;
            assert!(!held_in_memory(&row), "{name}: it is held in memory still");
            assert_eq!(refs(&row), [here, Vec::new()], "{name}: git ran where another thread's VM writes, or not where none does");
        }
        node.engine.shutdown().await;
    }

    /// A sweep runs no git where an Isolated VM writes, whichever thread names
    /// the place and however (a folder in it, a link to it, a worktree of it, a
    /// folder in that; the checkout whose git folder it writes in), nor for a thread in one, under one, or whose line does not read. In a
    /// repository another thread works in, it takes what threads gone left and
    /// keeps what an isolated thread here has. Let out, all is swept.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_sweep_runs_no_git_where_a_vm_writes() {
        if !has_git() {
            return;
        }
        let place = crate::node::test_node::Place::new("sweep-vm");
        let node = place.node().await;
        let dir = Dir::new("sweep");
        let at = |name: &str| dir.0.join(name);
        for name in ["shared", "walled", "helpers", "rooted", "unread", "gitted"] {
            checkout_at(&at(name));
        }
        std::fs::create_dir_all(at("walled/sub")).unwrap();
        git_in(&at("walled"), &["worktree", "add", "-q", "-b", "linked", &at("linked").to_string_lossy()]);
        std::fs::create_dir_all(at("linked/sub")).unwrap();
        std::fs::create_dir_all(at("gitted/.git/inner")).unwrap();
        let template = place.thread(node.store(), "elsewhere", None);
        let thread = |name: &str, parent: Option<&ThreadRow>| {
            let row = ThreadRow { thread: node.new_id(), chat: format!("chat-{name}"), title: name.into(), folder: at(name).to_string_lossy().into_owned(), parent: parent.map(|row| row.thread.clone()), ..template.clone() };
            node.store().add_thread(&row).unwrap();
            row
        };
        let noted = |row: &ThreadRow, root: &str| {
            let worktree = crate::store::ThreadWorktree { source: String::new(), repo_root: at(root).to_string_lossy().into_owned(), branch: None };
            node.store().set_worktree(&row.thread, &worktree).unwrap();
        };
        // In a VM, a worktree of a repository no other thread works in noted;
        // under it, in a folder of its own; and in a VM, a worktree of the
        // shared repository noted.
        let inside = thread("walled", None);
        noted(&inside, "rooted");
        thread("helpers", Some(&inside));
        let sharing = thread("not-there", None);
        noted(&sharing, "shared");
        let unread = thread("unread", None);
        node.store().hold_db_for_test().execute("UPDATE threads SET parent = 'no thread' WHERE thread = ?1", [unread.thread.as_str()]).unwrap();
        let within = thread("gitted/.git/inner", None);
        // Outside any, all but the first where a VM writes.
        let beside = thread("shared", None);
        thread("walled/sub", None);
        thread("linked", None);
        thread("linked/sub", None);
        thread("gitted", None);
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(at("walled"), at("link")).unwrap();
            thread("link", None);
        }
        for row in [&inside, &sharing, &within] {
            node.shared.vm.keep_in(row.thread.as_str()).unwrap();
        }

        // As this node keeps one, its word said here: another test's node may
        // have said its own first.
        let gone = node.new_id();
        let keep = |repo: &str, thread: &ThreadId| {
            let subject = format!("pill checkpoint {thread} turn 10 pre node={}", node.shared.node);
            let commit = git_in(&at(repo), &["commit-tree", "HEAD^{tree}", "-m", &subject]);
            git_in(&at(repo), &["update-ref", &ref_name(thread.as_str(), 10, Phase::Pre), commit.trim()]);
        };
        let kept = |repo: &str, thread: &ThreadId| !git_in(&at(repo), &["for-each-ref", &format!("{REF_ROOT}/{thread}/")]).is_empty();
        for repo in ["shared", "walled", "helpers", "rooted", "unread", "gitted"] {
            keep(repo, &gone);
        }
        for row in [&beside, &sharing, &inside] {
            keep("shared", &row.thread);
        }

        assert_eq!(sweep_orphans(&node).await, 1);
        assert!(!kept("shared", &gone), "a thread gone left its checkpoint where another works");
        for repo in ["walled", "helpers", "rooted", "unread", "gitted"] {
            assert!(kept(repo, &gone), "{repo}: git ran where a VM writes");
        }
        for row in [&beside, &sharing, &inside] {
            assert!(kept("shared", &row.thread), "{}: a thread here lost its checkpoint", row.title);
        }

        node.shared.vm.let_out(inside.thread.as_str()).unwrap();
        assert_eq!(sweep_orphans(&node).await, 3, "let out, its places are swept");
        for (repo, left) in [("walled", false), ("helpers", false), ("rooted", false), ("unread", true), ("gitted", true)] {
            assert_eq!(kept(repo, &gone), left, "{repo}");
        }
        node.engine.shutdown().await;
    }

    /// The warnings logged on this thread.
    #[cfg(unix)]
    #[derive(Clone, Default)]
    struct Heard(Arc<Mutex<Vec<String>>>);

    #[cfg(unix)]
    impl Heard {
        fn take(&self) -> Vec<String> {
            std::mem::take(&mut *self.0.lock().unwrap())
        }
    }

    #[cfg(unix)]
    impl tracing::Subscriber for Heard {
        fn enabled(&self, of: &tracing::Metadata<'_>) -> bool {
            *of.level() <= tracing::Level::WARN
        }
        fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }
        fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
        fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
        fn event(&self, event: &tracing::Event<'_>) {
            struct Line(String);
            impl tracing::field::Visit for Line {
                fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
                    self.0.push_str(&format!("{field}={value:?} "));
                }
            }
            let mut line = Line(String::new());
            event.record(&mut line);
            self.0.lock().unwrap().push(line.0);
        }
        fn enter(&self, _: &tracing::span::Id) {}
        fn exit(&self, _: &tracing::span::Id) {}
    }

    /// Where a folder really is: a link followed, one not there as it is named,
    /// and where one cannot be told, that one and why.
    #[cfg(unix)]
    #[test]
    fn where_a_folder_really_is_or_why_it_cannot_be_told() {
        let dir = Dir::new("really");
        let real = dir.0.canonicalize().unwrap();
        std::fs::create_dir(real.join("there")).unwrap();
        std::os::unix::fs::symlink(real.join("there"), real.join("link")).unwrap();
        std::fs::write(real.join("file"), "").unwrap();
        let gone = real.join("gone/../gone/./inner");
        assert_eq!(really_at(&[real.join("link"), gone]).unwrap(), (vec![real.join("there"), real.join("gone/inner")], false));
        assert_eq!(really_at(&[real.join("link")]).unwrap(), (vec![real.join("there")], true));
        // A folder in what is a file.
        let (folder, err) = really_at(&[real.join("there"), real.join("file/child"), real.join("link")]).unwrap_err();
        assert_eq!(folder, real.join("file/child"));
        assert_eq!(err.kind(), std::io::ErrorKind::NotADirectory);
    }

    /// A place whose `.git` is not to be believed is taken for one a VM writes,
    /// though none of the VMs' folders is near it.
    #[test]
    fn a_place_whose_repository_cannot_be_told_is_taken_for_a_vms() {
        let (dir, vms) = (Dir::new("malformed"), Dir::new("unrelated"));
        let unrelated = [vms.0.canonicalize().unwrap()];
        assert_eq!(leads_into(&dir.0, &unrelated), Reach::Safe, "with no `.git` it is no VM's");
        std::fs::write(dir.0.join(".git"), "no word of a git folder\n").unwrap();
        assert!(pill_git_confine::find_repo(&dir.0).is_err());
        assert_eq!(leads_into(&dir.0, &unrelated), Reach::Protected);
    }

    /// A place not there is told from one that cannot be told, and from one that
    /// was where a VM writes, by its name or where a link above it leads.
    #[cfg(unix)]
    #[test]
    fn a_place_gone_is_told_from_one_that_cannot_be_told() {
        let dir = Dir::new("missing");
        let real = dir.0.canonicalize().unwrap();
        for name in ["vm", "plain/sub"] {
            std::fs::create_dir_all(real.join(name)).unwrap();
        }
        std::fs::write(real.join("file"), "").unwrap();
        std::os::unix::fs::symlink(real.join("vm"), real.join("to-vm")).unwrap();
        std::os::unix::fs::symlink(real.join("nowhere"), real.join("to-nothing")).unwrap();
        let folders = [real.join("vm"), real.join("vm-gone")];
        for (name, reach) in [
            ("plain", Reach::Safe),
            ("gone", Reach::Missing),
            ("plain/gone/inner", Reach::Missing),
            ("vm/gone", Reach::Protected),
            ("to-vm/gone/inner", Reach::Protected),
            ("vm-gone", Reach::Protected),
            ("vm-gone/inner", Reach::Protected),
            ("to-nothing", Reach::Protected),
            ("to-nothing/inner", Reach::Protected),
            ("file/child", Reach::Protected),
        ] {
            assert_eq!(leads_into(&real.join(name), &folders), reach, "{name}");
            assert_eq!(overlaps(&real.join(name), &folders), reach, "{name}");
        }
        // One of them in it: git there is none of that VM's, its folder is.
        assert_eq!(leads_into(&real, &folders), Reach::Safe);
        assert_eq!(overlaps(&real, &folders), Reach::Protected);
    }

    /// One [`VmLooks`] tells, at each look, a thread that has come to run in a
    /// VM since the last, and one made since under such a thread; the threads are
    /// read again only once something was written.
    #[tokio::test]
    async fn a_look_tells_a_vm_that_came_since_the_last() {
        let place = crate::node::test_node::Place::new("looks-anew");
        let node = place.node().await;
        let dir = Dir::new("looks-anew");
        let at = |name: &str| dir.0.join(name);
        for name in ["one", "two"] {
            std::fs::create_dir(at(name)).unwrap();
        }
        let template = place.thread(node.store(), "elsewhere", None);
        let thread = |name: &str, parent: Option<&ThreadRow>| {
            let row = ThreadRow { thread: node.new_id(), chat: format!("chat-{name}"), title: name.into(), folder: at(name).to_string_lossy().into_owned(), parent: parent.map(|row| row.thread.clone()), ..template.clone() };
            node.store().add_thread(&row).unwrap();
            row
        };
        let one = thread("one", None);
        let mut looks = VmLooks::default();
        assert_eq!([looks.reach(&node, &at("one")).await, looks.reach(&node, &at("two")).await], [Reach::Safe; 2]);
        assert!(looks.outside(&one.thread));

        // Nothing is written to the store of it.
        let read = looks.threads.clone();
        node.shared.vm.keep_in(one.thread.as_str()).unwrap();
        assert_eq!(looks.reach(&node, &at("one")).await, Reach::Protected, "a VM that came since the last look was missed");
        assert!(Arc::ptr_eq(&read, &looks.threads), "the threads were read again with nothing written");
        assert!(!looks.outside(&one.thread));
        assert_eq!(looks.reach(&node, &at("two")).await, Reach::Safe);
        assert!(looks.really.is_some(), "where the VM's folder is was not kept");

        let helper = thread("two", Some(&one));
        assert_eq!(looks.reach(&node, &at("two")).await, Reach::Protected, "a thread made since the last look was missed");
        assert!(!Arc::ptr_eq(&read, &looks.threads));

        node.shared.vm.let_out(one.thread.as_str()).unwrap();
        assert_eq!([looks.reach(&node, &at("one")).await, looks.reach(&node, &at("two")).await], [Reach::Safe; 2]);
        assert!(looks.outside(&helper.thread));

        // Its folder not there at one look, and there by a link at the next.
        #[cfg(unix)]
        {
            let late = thread("late", None);
            node.shared.vm.keep_in(late.thread.as_str()).unwrap();
            assert_eq!(looks.reach(&node, &at("two")).await, Reach::Safe);
            std::os::unix::fs::symlink(at("two"), at("late")).unwrap();
            assert_eq!(looks.reach(&node, &at("two")).await, Reach::Protected, "where a folder not there was to be was kept");
            node.shared.vm.let_out(late.thread.as_str()).unwrap();
        }
        node.store().forget_thread(&helper.thread).unwrap();
        assert!(looks.look(&node, &at("two")).await);
        assert!(!looks.outside(&helper.thread), "a thread gone");
        node.engine.shutdown().await;
    }

    /// Off Tokio, with no node asked: the threads in a VM are told by what the
    /// node's folder keeps and the VMs named, one gone from here too, and so is
    /// where they write. Before a look, or after one that did not tell, every
    /// thread is taken to be in one.
    #[test]
    fn a_look_off_tokio_tells_the_threads_in_vms_and_where_they_write() {
        let place = crate::node::test_node::Place::new("looks-sync");
        let store = Store::open(&place.data().join("node.sqlite3")).unwrap();
        let at = |name: &str| place.work().join(name);
        for name in ["one/sub", "two", "three"] {
            std::fs::create_dir_all(at(name)).unwrap();
        }
        let thread = |name: &str, parent: Option<&ThreadRow>| {
            let row = ThreadRow { thread: pill_proto::IdGen::new().id(1), chat: format!("chat-{name}"), folder: at(name).to_string_lossy().into_owned(), parent: parent.map(|row| row.thread.clone()), ..place.thread(&store, "template", None) };
            store.add_thread(&row).unwrap();
            row
        };
        let one = thread("one", None);
        let two = thread("two", Some(&one));
        let three = thread("three", None);
        let gone: ThreadId = pill_proto::IdGen::new().id(2);
        let kept = place.data().join("vm").join("isolated");
        std::fs::create_dir_all(&kept).unwrap();
        let (data, none) = (place.data(), HashSet::new());

        let never = |_: &str| false;
        let none_left = || Ok(HashSet::new());

        let mut looks = VmLooks::default();
        assert!(looks.thread_in_a_vm(&three.thread), "nothing was looked at yet");
        assert_eq!([looks.reach_sync(&data, &at("three")), looks.overlaps_sync(&data, &at("three"))], [Reach::Protected; 2], "nothing was looked at yet");
        assert!(looks.look_sync(&data, &store, &none, never, none_left, &at("one")));
        assert!([&one.thread, &two.thread, &three.thread, &gone].iter().all(|thread| !looks.thread_in_a_vm(thread)));
        assert_eq!([looks.reach_sync(&data, &at("one")), looks.overlaps_sync(&data, &at("gone"))], [Reach::Safe; 2], "no VM: any place is safe");

        let read = looks.threads.clone();
        for thread in [&one.thread, &gone] {
            std::fs::write(kept.join(thread.as_str()), "").unwrap();
        }
        assert!(looks.look_sync(&data, &store, &none, never, none_left, &at("one")));
        assert!(Arc::ptr_eq(&read, &looks.threads), "the threads were read again with nothing written");
        assert!([&one.thread, &two.thread, &gone].iter().all(|thread| looks.thread_in_a_vm(thread)) && !looks.thread_in_a_vm(&three.thread));
        for (name, reach, overlap) in [("one/sub", Reach::Protected, Reach::Protected), ("two", Reach::Protected, Reach::Protected), ("three", Reach::Safe, Reach::Safe), ("gone", Reach::Missing, Reach::Missing), ("", Reach::Safe, Reach::Protected)] {
            assert_eq!((looks.reach_sync(&data, &at(name)), looks.overlaps_sync(&data, &at(name))), (reach, overlap), "{name:?}");
        }

        // One whose VM is over is in none, nor is one under it; but for a VM it
        // has now.
        let one_over = |key: &str| key == one.thread.as_str();
        assert!(looks.look_sync(&data, &store, &none, one_over, none_left, &at("one")));
        assert!(looks.thread_in_a_vm(&gone) && ![&one.thread, &two.thread].iter().any(|thread| looks.thread_in_a_vm(thread)));
        assert_eq!(looks.reach_sync(&data, &at("one")), Reach::Safe);
        assert!(looks.look_sync(&data, &store, &HashSet::from([one.thread.as_str().to_owned()]), one_over, none_left, &at("one")));
        assert!(looks.thread_in_a_vm(&one.thread) && looks.thread_in_a_vm(&two.thread));

        // Nor one of which a VM is still here, or may be: none is over then.
        for left in [Ok(HashSet::from([one.thread.as_str().to_owned()])), Err(HashSet::new())] {
            assert!(looks.look_sync(&data, &store, &none, one_over, || left, &at("one")));
            assert!([&one.thread, &two.thread, &gone].iter().all(|thread| looks.thread_in_a_vm(thread)) && !looks.thread_in_a_vm(&three.thread));
            assert_eq!(looks.reach_sync(&data, &at("one")), Reach::Protected);
        }

        // Nor is one that was let out, of which a VM is known to be here still, for what
        // cannot be told of another's.
        assert!(looks.look_sync(&data, &store, &none, one_over, || Err(HashSet::from([three.thread.as_str().to_owned()])), &at("three")));
        assert!([&one.thread, &two.thread, &three.thread, &gone].iter().all(|thread| looks.thread_in_a_vm(thread)));
        assert_eq!([looks.reach_sync(&data, &at("one")), looks.reach_sync(&data, &at("three"))], [Reach::Protected; 2]);

        // By the VM it has alone.
        assert!(looks.look_sync(&data, &store, &HashSet::from([three.thread.as_str().to_owned()]), never, none_left, &at("three")));
        assert!(looks.thread_in_a_vm(&three.thread));
        assert_eq!(looks.reach_sync(&data, &at("three")), Reach::Protected);

        std::fs::remove_dir_all(&kept).unwrap();
        std::fs::write(&kept, "").unwrap();
        #[cfg(unix)]
        let heard = Heard::default();
        #[cfg(unix)]
        let _here = crate::test_log::listen(heard.clone());
        for name in ["one", "two", "three"] {
            assert!(!looks.look_sync(&data, &store, &none, never, none_left, &at(name)), "which are kept in one does not read");
            assert!(looks.thread_in_a_vm(&gone) && looks.thread_in_a_vm(&three.thread));
            assert_eq!([looks.reach_sync(&data, &at(name)), looks.overlaps_sync(&data, &at(name))], [Reach::Protected; 2]);
        }
        #[cfg(unix)]
        {
            let said: Vec<_> = heard.take().into_iter().filter(|line| line.contains("whether an Isolated VM writes there")).collect();
            assert!(said.len() == 1 && said[0].contains("which threads are kept in one"), "{said:?}");
        }
    }

    /// Where which threads are kept in a VM does not read, a place is taken for
    /// one a VM writes, and the log says why, once.
    #[tokio::test]
    async fn a_place_is_a_vms_where_which_threads_are_in_one_does_not_read() {
        let place = crate::node::test_node::Place::new("looks-unread");
        let node = place.node().await;
        let kept = place.data().join("vm").join("isolated");
        assert!(!a_vm_writes(&node, &place.work()).await);
        let _ = std::fs::remove_dir_all(&kept);
        std::fs::create_dir_all(place.data().join("vm")).unwrap();
        std::fs::write(&kept, "").unwrap();
        #[cfg(unix)]
        let heard = Heard::default();
        #[cfg(unix)]
        let _here = crate::test_log::listen(heard.clone());
        let mut looks = VmLooks::default();
        for _ in 0..3 {
            assert_eq!(looks.reach(&node, &place.work()).await, Reach::Protected);
        }
        #[cfg(unix)]
        {
            let said: Vec<_> = heard.take().into_iter().filter(|line| line.contains("whether an Isolated VM writes there")).collect();
            assert!(said.len() == 1 && said[0].contains("which threads are kept in one"), "{said:?}");
        }
        assert!(a_vm_writes_in_other(&node, &place.work(), &node.new_id()).await);
        node.engine.shutdown().await;
    }

    /// Whether another thread's VM writes in a folder leaves out one thread's own
    /// and no other's: not one above it, nor one under it.
    #[tokio::test]
    async fn a_threads_own_vm_is_left_out_and_no_other() {
        let place = crate::node::test_node::Place::new("other-vms");
        let node = place.node().await;
        let at = |name: &str| place.work().join(name);
        for name in ["own/sub", "apart"] {
            std::fs::create_dir_all(at(name)).unwrap();
        }
        let thread = |name: &str, folder: &str, parent: Option<&ThreadRow>| {
            let row = ThreadRow { thread: node.new_id(), chat: format!("chat-{name}"), folder: at(folder).to_string_lossy().into_owned(), parent: parent.map(|row| row.thread.clone()), ..place.thread(node.store(), "template", None) };
            node.store().add_thread(&row).unwrap();
            row
        };
        let above = thread("above", "own", None);
        let own = thread("own", "own", Some(&above));
        node.shared.vm.keep_in(own.thread.as_str()).unwrap();
        assert!(a_vm_writes_in(&node, &at("own")).await);
        assert!(!a_vm_writes_in_other(&node, &at("own"), &own.thread).await, "its own counts");
        node.shared.vm.keep_in(above.thread.as_str()).unwrap();
        assert!(a_vm_writes_in_other(&node, &at("own"), &own.thread).await, "one above it was left out");
        node.shared.vm.let_out(above.thread.as_str()).unwrap();
        thread("under", "apart", Some(&own));
        assert!(!a_vm_writes_in_other(&node, &at("own"), &own.thread).await);
        thread("under-in", "own/sub", Some(&own));
        assert!(a_vm_writes_in_other(&node, &at("own"), &own.thread).await, "one under it was left out");
        node.engine.shutdown().await;
    }

    /// A sweep's places: one threads work in and one left by a removal by turns,
    /// each sweep beginning one further on in both, so each comes first in time.
    #[test]
    fn places_worked_in_and_left_are_swept_by_turns() {
        let paths = |names: &[&str]| names.iter().map(PathBuf::from).collect::<Vec<_>>();
        let (active, left) = (paths(&["a", "b", "c", "d"]), paths(&["x", "y"]));
        let order = |active: &[PathBuf], left: &[PathBuf], turn: usize| by_turns(active.iter().collect(), left.iter().collect(), turn).into_iter().map(|(place, left)| format!("{}{}", place.display(), if left { "!" } else { "" })).collect::<Vec<_>>().join(" ");
        assert_eq!(order(&active, &left, 0), "a x! b y! c d");
        assert_eq!(order(&active, &left, 1), "y! b x! c d a");
        assert_eq!(order(&active, &left, 2), "c x! d y! a b");
        assert_eq!(order(&active, &left, usize::MAX), "y! d x! a b c");
        assert_eq!(order(&left, &active, 0), "x a! y b! c! d!");
        // One alone that takes all of a sweep's time does not in the next.
        assert_eq!([0, 1, 2].map(|turn| order(&active[..1], &left, turn)), ["a x! y!", "y! a x!", "a x! y!"]);
        assert_eq!((order(&active, &[], 5), order(&[], &left, 5), order(&[], &[], 5)), ("b c d a".into(), "y! x!".into(), String::new()));
    }

    /// Where it cannot be told where a VM writes, no place is swept and the log
    /// says why: which folder, or that the threads do not read. Once a sweep, not
    /// for each place.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_sweep_that_cannot_tell_where_a_vm_writes_says_why_once() {
        if !has_git() {
            return;
        }
        let place = crate::node::test_node::Place::new("sweep-untold");
        let node = place.node().await;
        let dir = Dir::new("sweep-untold");
        let at = |name: &str| dir.0.join(name);
        let template = place.thread(node.store(), "elsewhere", None);
        let thread = |name: &str| {
            let row = ThreadRow { thread: node.new_id(), chat: format!("chat-{name}"), title: name.into(), folder: at(name).to_string_lossy().into_owned(), ..template.clone() };
            node.store().add_thread(&row).unwrap();
            row
        };
        let gone: ThreadId = node.new_id();
        for name in ["one", "two", "three"] {
            checkout_at(&at(name));
            keep_for_test(&node, &at(name), &gone);
            thread(name);
        }
        std::fs::write(at("file"), "").unwrap();
        let walled = thread("file/child");
        node.shared.vm.keep_in(walled.thread.as_str()).unwrap();

        let heard = Heard::default();
        let _here = crate::test_log::listen(heard.clone());
        let told = || heard.take().into_iter().filter(|line| line.contains("whether an Isolated VM writes there")).collect::<Vec<_>>();
        assert_eq!(sweep_orphans(&node).await, 0);
        let said = told();
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(said[0].contains(&*at("file/child").to_string_lossy()), "it names the folder: {said:?}");

        // A thread whose id does not read: none of the threads do.
        node.store().hold_db_for_test().execute("UPDATE threads SET thread = 'no thread' WHERE thread = ?1", [template.thread.as_str()]).unwrap();
        assert!(a_vm_writes(&node, &at("one")).await);
        let said = told();
        assert!(said.len() == 1 && said[0].contains("the threads could not be read"), "{said:?}");
        for name in ["one", "two", "three"] {
            assert!(kept_for_test(&at(name), &gone), "{name}: git ran where it could not be told");
        }
        node.engine.shutdown().await;
    }

    /// A checkpoint of `thread`'s in `repo`, as `node` keeps one, its word said
    /// here: another test's node may have said its own first.
    fn keep_for_test(node: &Node, repo: &Path, thread: &ThreadId) {
        let subject = format!("pill checkpoint {thread} turn 10 pre node={}", node.shared.node);
        let commit = git_in(repo, &["commit-tree", "HEAD^{tree}", "-m", &subject]);
        git_in(repo, &["update-ref", &ref_name(thread.as_str(), 10, Phase::Pre), commit.trim()]);
    }

    fn kept_for_test(repo: &Path, thread: &ThreadId) -> bool {
        !git_in(repo, &["for-each-ref", &format!("{REF_ROOT}/{thread}/")]).is_empty()
    }

    /// What a removal leaves for a VM's sake, in a repository no other thread
    /// works in, is swept once no VM writes there: the thread's own VM, or
    /// another's. Until then the place is kept, and no git runs in it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn what_a_removal_left_is_swept_once_no_vm_writes_there() {
        if !has_git() {
            return;
        }
        let place = crate::node::test_node::Place::new("left-behind");
        let node = place.node().await;
        let dir = Dir::new("left-behind");
        let at = |name: &str| dir.0.join(name);
        for name in ["own", "root", "shared"] {
            checkout_at(&at(name));
        }
        let template = place.thread(node.store(), "elsewhere", None);
        let thread = |name: &str| {
            let row = ThreadRow { thread: node.new_id(), chat: format!("chat-{}", uuid::Uuid::new_v4()), title: name.into(), folder: at(name).to_string_lossy().into_owned(), ..template.clone() };
            node.store().add_thread(&row).unwrap();
            row
        };
        let waiting = || node.store().deferred_sweeps().unwrap().into_iter().map(|left| left.folder).collect::<Vec<_>>();
        let named = |names: &[&str]| names.iter().map(|name| at(name).to_string_lossy().into_owned()).collect::<Vec<_>>();

        // In a VM itself: its folder's, and that its worktree is of.
        let own = thread("own");
        let worktree = crate::store::ThreadWorktree { source: String::new(), repo_root: at("root").to_string_lossy().into_owned(), branch: None };
        node.store().set_worktree(&own.thread, &worktree).unwrap();
        for repo in ["own", "root"] {
            keep_for_test(&node, &at(repo), &own.thread);
        }
        node.shared.vm.keep_in(own.thread.as_str()).unwrap();
        forget_for_removal(&node, &own.thread, Some(&own)).await;
        assert_eq!(waiting(), named(&["own", "root"]));
        assert_eq!(sweep_orphans(&node).await, 0);
        assert!(kept_for_test(&at("own"), &own.thread) && kept_for_test(&at("root"), &own.thread), "git ran while its VM was there");
        assert_eq!(waiting(), named(&["own", "root"]), "they wait still");
        // Its VM gone and its row not yet: they are its own still.
        node.shared.vm.let_out(own.thread.as_str()).unwrap();
        assert_eq!(sweep_orphans(&node).await, 0);
        assert_eq!(waiting(), named(&["own", "root"]), "a place was let go with its checkpoints there");
        node.store().forget_thread(&own.thread).unwrap();
        assert_eq!(sweep_orphans(&node).await, 2);
        assert!(!kept_for_test(&at("own"), &own.thread) && !kept_for_test(&at("root"), &own.thread));
        assert!(node.store().deferred_sweeps().unwrap().is_empty(), "swept, they wait no more");

        // Outside any, where another thread's VM writes.
        let [beside, walled] = [(); 2].map(|()| thread("shared"));
        keep_for_test(&node, &at("shared"), &beside.thread);
        node.shared.vm.keep_in(walled.thread.as_str()).unwrap();
        forget_for_removal(&node, &beside.thread, Some(&beside)).await;
        node.store().forget_thread(&beside.thread).unwrap();
        assert_eq!(sweep_orphans(&node).await, 0);
        assert!(kept_for_test(&at("shared"), &beside.thread), "git ran where another thread's VM writes");
        assert_eq!(waiting(), named(&["shared"]));
        node.store().forget_thread(&walled.thread).unwrap();
        node.shared.vm.let_out(walled.thread.as_str()).unwrap();
        assert_eq!(sweep_orphans(&node).await, 1);
        assert!(!kept_for_test(&at("shared"), &beside.thread));
        assert!(node.store().deferred_sweeps().unwrap().is_empty());

        // Where no VM writes, nothing waits.
        let plain = thread("own");
        keep_for_test(&node, &at("own"), &plain.thread);
        forget_for_removal(&node, &plain.thread, Some(&plain)).await;
        assert!(!kept_for_test(&at("own"), &plain.thread));
        assert!(node.store().deferred_sweeps().unwrap().is_empty());
        node.engine.shutdown().await;
    }

    /// A place left by a removal that is not there any more, or is no checkout,
    /// waits for no sweep; and those past the most a sweep looks at in one go
    /// wait for the next, never dropped unlooked at.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_place_gone_waits_for_no_sweep_and_one_not_looked_at_for_the_next() {
        if !has_git() {
            return;
        }
        let place = crate::node::test_node::Place::new("left-gone");
        let node = place.node().await;
        let dir = Dir::new("left-gone");
        std::fs::create_dir(dir.0.join("plain")).unwrap();
        let gone: ThreadId = node.new_id();
        let waiting = || node.store().deferred_sweeps().unwrap().into_iter().map(|left| left.folder).collect::<Vec<_>>();
        defer_sweeps(&node, &gone, &[dir.0.join("gone"), dir.0.join("plain/."), dir.0.join("plain")]);
        assert_eq!(node.store().deferred_sweeps().unwrap().len(), 2, "one place is kept once");
        assert_eq!(sweep_orphans(&node).await, 0);
        assert!(node.store().deferred_sweeps().unwrap().is_empty());

        let last = dir.0.join("last");
        checkout_at(&last);
        keep_for_test(&node, &last, &gone);
        let mut places: Vec<PathBuf> = (0..64).map(|n| dir.0.join(format!("gone-{n}"))).collect();
        places.push(last.clone());
        defer_sweeps(&node, &gone, &places);
        // (Which one is left out is by the sweep's turn: `by_turns`.)
        let first = sweep_orphans(&node).await;
        assert_eq!(waiting().len(), 1, "one was not looked at");
        assert_eq!(first == 0, waiting() == [last.to_string_lossy().into_owned()]);
        assert_eq!(first + sweep_orphans(&node).await, 1);
        assert!(!kept_for_test(&last, &gone));
        assert!(node.store().deferred_sweeps().unwrap().is_empty());
        node.engine.shutdown().await;
    }

    /// With another thread in a VM elsewhere too: a place gone waits for no sweep
    /// once the thread that left it is gone, and one gone already as a thread is
    /// removed is not kept at all.
    #[tokio::test]
    async fn a_place_gone_waits_for_no_sweep_though_a_vm_is_elsewhere() {
        let place = crate::node::test_node::Place::new("gone-vm");
        let node = place.node().await;
        let dir = Dir::new("gone-vm");
        let at = |name: &str| dir.0.join(name);
        std::fs::create_dir(at("vm")).unwrap();
        let template = place.thread(node.store(), "elsewhere", None);
        let thread = |name: &str| {
            let row = ThreadRow { thread: node.new_id(), chat: format!("chat-{name}"), title: name.into(), folder: at(name).to_string_lossy().into_owned(), ..template.clone() };
            node.store().add_thread(&row).unwrap();
            row
        };
        let walled = thread("vm");
        node.shared.vm.keep_in(walled.thread.as_str()).unwrap();
        let waiting = || node.store().deferred_sweeps().unwrap().len();

        let left = thread("left");
        defer_sweeps(&node, &left.thread, &[at("left"), at("vm/gone")]);
        assert_eq!(sweep_orphans(&node).await, 0);
        assert_eq!(waiting(), 2, "its thread is here still");
        node.store().forget_thread(&left.thread).unwrap();
        assert_eq!(sweep_orphans(&node).await, 0);
        let kept = node.store().deferred_sweeps().unwrap();
        assert_eq!(kept.iter().map(|left| Path::new(&left.folder)).collect::<Vec<_>>(), [at("vm/gone")], "one gone waits still, or one a VM writes does not");
        node.store().settle_deferred_sweep(&kept[0].folder, &kept[0].threads).unwrap();

        let plain = thread("never-there");
        let worktree = crate::store::ThreadWorktree { source: String::new(), repo_root: at("no-repository").to_string_lossy().into_owned(), branch: None };
        node.store().set_worktree(&plain.thread, &worktree).unwrap();
        forget_for_removal(&node, &plain.thread, Some(&plain)).await;
        assert_eq!(waiting(), 0, "a place gone was kept to be swept");
        node.engine.shutdown().await;
    }

    /// Two threads removed that left some in one repository: swept while the
    /// first is here still, it waits for that one, and what the first left goes
    /// once it is gone too.
    #[tokio::test]
    async fn a_place_two_removals_left_waits_until_both_are_gone() {
        if !has_git() {
            return;
        }
        let place = crate::node::test_node::Place::new("left-by-two");
        let node = place.node().await;
        let dir = Dir::new("left-by-two");
        checkout_at(&dir.0);
        let template = place.thread(node.store(), "elsewhere", None);
        let [first, second, walled] = ["first", "second", "walled"].map(|name| {
            let row = ThreadRow { thread: node.new_id(), chat: format!("chat-{name}"), title: name.into(), folder: dir.0.to_string_lossy().into_owned(), ..template.clone() };
            node.store().add_thread(&row).unwrap();
            row
        });
        node.shared.vm.keep_in(walled.thread.as_str()).unwrap();
        for row in [&first, &second] {
            keep_for_test(&node, &dir.0, &row.thread);
            forget_for_removal(&node, &row.thread, Some(row)).await;
        }
        node.store().forget_thread(&walled.thread).unwrap();
        node.shared.vm.let_out(walled.thread.as_str()).unwrap();
        let waits_for = || node.store().deferred_sweeps().unwrap().into_iter().map(|left| left.threads).collect::<Vec<_>>();
        assert_eq!(waits_for(), [[first.thread.clone(), second.thread.clone()]]);

        node.store().forget_thread(&second.thread).unwrap();
        assert_eq!(sweep_orphans(&node).await, 1);
        assert!(kept_for_test(&dir.0, &first.thread) && !kept_for_test(&dir.0, &second.thread));
        assert_eq!(waits_for(), [[first.thread.clone()]], "it waits for the first still");
        node.store().forget_thread(&first.thread).unwrap();
        assert_eq!(sweep_orphans(&node).await, 1);
        assert!(!kept_for_test(&dir.0, &first.thread), "what the first left stays");
        assert!(waits_for().is_empty());
        node.engine.shutdown().await;
    }

    /// A look at the disk that is held (macOS waits on its privacy prompt)
    /// has a sweep leave that place out, waited on once and not for long, and
    /// go on to the next; one held at the folders VMs write leaves all out.
    /// Let through, all is swept. Where no thread is in a VM nothing is looked
    /// at, so nothing is held.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_sweep_leaves_out_a_place_whose_look_is_held() {
        if !has_git() {
            return;
        }
        let place = crate::node::test_node::Place::new("sweep-held");
        let node = place.node().await;
        let dir = Dir::new("sweep-held");
        let at = |name: &str| dir.0.join(name);
        for name in ["a-held", "b-read", "walled"] {
            checkout_at(&at(name));
        }
        let template = place.thread(node.store(), "elsewhere", None);
        let thread = |name: &str| {
            let row = ThreadRow { thread: node.new_id(), chat: format!("chat-{name}"), title: name.into(), folder: at(name).to_string_lossy().into_owned(), ..template.clone() };
            node.store().add_thread(&row).unwrap();
            row
        };
        thread("a-held");
        thread("b-read");
        let gone: ThreadId = node.new_id();
        let keep = |repo: &str| {
            let subject = format!("pill checkpoint {gone} turn 10 pre node={}", node.shared.node);
            let commit = git_in(&at(repo), &["commit-tree", "HEAD^{tree}", "-m", &subject]);
            git_in(&at(repo), &["update-ref", &ref_name(gone.as_str(), 10, Phase::Pre), commit.trim()]);
        };
        let kept = |repo: &str| !git_in(&at(repo), &["for-each-ref", &format!("{REF_ROOT}/{gone}/")]).is_empty();
        // A look held under `key` until what is given back is dropped, and the
        // task that waits on it, which has not given up on it.
        let hold = async |key: PathBuf| {
            let (open, opened) = std::sync::mpsc::channel::<()>();
            let (begin, begun) = tokio::sync::oneshot::channel();
            let look = tokio::spawn(async move {
                let held = move || {
                    let _ = begin.send(());
                    let _ = opened.recv();
                };
                vm_looks().probe_async(&key, Duration::from_secs(120), held).await.is_ok()
            });
            begun.await.unwrap();
            (open, look)
        };
        // Its key is let go a moment after its answer.
        let let_through = async |open: std::sync::mpsc::Sender<()>, look: tokio::task::JoinHandle<bool>, key: &Path| {
            drop(open);
            assert!(look.await.unwrap());
            while vm_looks().is_held(key) {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        let swept = async || {
            let began = Instant::now();
            let dropped = tokio::time::timeout(VM_LOOK_WAIT * 4, sweep_orphans(&node)).await.expect("the sweep hung on a held look");
            (dropped, began.elapsed())
        };

        let (open, look) = hold(at("a-held")).await;
        keep("a-held");
        keep("b-read");
        assert_eq!(swept().await.0, 2, "no thread is in a VM: nothing is looked at");

        let walled = thread("walled");
        node.shared.vm.keep_in(walled.thread.as_str()).unwrap();
        keep("a-held");
        keep("b-read");
        assert_eq!(swept().await.0, 1);
        assert!(kept("a-held"), "git ran where a look was held");
        assert!(!kept("b-read"), "a held look kept the sweep from the next place");
        let (dropped, took) = swept().await;
        assert_eq!(dropped, 0);
        assert!(took < VM_LOOK_WAIT, "a look given up on was waited out again: {took:?}");
        let_through(open, look, &at("a-held")).await;
        assert_eq!(swept().await.0, 1, "let through, it is swept");

        let (open, look) = hold(node.shared.config.data.clone()).await;
        keep("a-held");
        keep("b-read");
        assert_eq!(swept().await.0, 0);
        assert!(kept("a-held") && kept("b-read"), "git ran where the folders VMs write could not be told");
        let_through(open, look, &node.shared.config.data).await;
        assert_eq!(swept().await.0, 2, "let through, all is swept");
        node.engine.shutdown().await;
    }

    /// Review 3 R3-P2-1 / R3-P2-2: a rewind the hub has yet to settle holds
    /// every start but the fork's, and what was held when it began, until
    /// settled; past its deadline it holds nothing and is cleared.
    #[test]
    fn a_pending_rewind_holds_old_starts_until_settled_or_past_its_deadline() {
        let thread: ThreadId = "thr_01ARZ3NDEKTSV4RRFFQ69G5FB1".parse().unwrap();
        let pending = |until: Instant| Pending { until, generation: 0, undo: None, held_before: HashSet::from(["held-1".to_owned()]) };
        guard(&PENDING).insert(thread.as_str().to_owned(), pending(Instant::now() + Duration::from_secs(60)));
        assert!(rewind_pending(&thread) && holds_start(&thread, false), "an old version's start waits");
        assert!(!holds_start(&thread, true), "the fork never waits");
        assert_eq!(held_before_rewind(&thread), Some(HashSet::from(["held-1".to_owned()])));
        rewind_settled(&thread);
        assert!(!rewind_pending(&thread) && !holds_start(&thread, false) && held_before_rewind(&thread).is_none());
        let past = Instant::now().checked_sub(Duration::from_millis(1)).unwrap_or_else(Instant::now);
        guard(&PENDING).insert(thread.as_str().to_owned(), pending(past));
        assert!(!rewind_pending(&thread) && !holds_start(&thread, false), "past its deadline, nothing waits");
        assert!(held_before_rewind(&thread).is_none(), "an edit's fork drops all again");
        assert!(!guard(&PENDING).contains_key(thread.as_str()), "and it is cleared");
        // What a pending rewind put back is kept for an undo that names none.
        let undo = RewindUndo { safety_ref: Some("refs/pill/checkpoints/x/safety-1".into()), paths: vec!["a.txt".into()], turns: vec![10] };
        guard(&PENDING).insert(thread.as_str().to_owned(), Pending { undo: Some(undo.clone()), ..pending(Instant::now() + Duration::from_secs(60)) });
        assert_eq!(pending_undo(thread.as_str()), Some(undo));
        rewind_settled(&thread);
    }

    /// Review 3 Minor 1: a turn that ended before its checkout was found is
    /// never marked active after its end.
    #[test]
    fn a_turn_that_ended_before_its_checkout_was_found_is_never_marked_active() {
        let (thread, top) = ("thr_active_late", Path::new("/pill-test/late"));
        let ends = ends_of(thread);
        deactivate(thread);
        activate_unless_ended(thread, top, Some(ends));
        assert!(!guard(&ACTIVE).at.contains_key(thread), "its look came after its end");
        activate_unless_ended(thread, top, Some(ends_of(thread)));
        assert!(guard(&ACTIVE).at.contains_key(thread));
        deactivate(thread);
        assert!(!guard(&ACTIVE).at.contains_key(thread));
    }

    /// Review 3 Minor 3: a sweep takes, of a thread no longer here, each ref
    /// this node made and no other, whoever made the thread's other refs.
    #[test]
    fn a_sweep_takes_only_this_nodes_refs_of_threads_gone() {
        let listed = [
            "refs/pill/checkpoints/thr_gone/10/pre\tpill checkpoint thr_gone turn 10 pre node=nod_me",
            "refs/pill/checkpoints/thr_gone/20/pre\tpill checkpoint thr_gone turn 20 pre node=nod_other",
            "refs/pill/checkpoints/thr_gone/safety-1\tpill rewind safety thr_gone before turn 10",
            "refs/pill/checkpoints/thr_here/10/pre\tpill checkpoint thr_here turn 10 pre node=nod_me",
        ]
        .join("\n");
        let here = HashSet::from(["thr_here".to_owned()]);
        assert_eq!(orphan_refs(&listed, &format!("{REF_ROOT}/"), "node=nod_me", &here), vec!["refs/pill/checkpoints/thr_gone/10/pre".to_owned()]);
    }

    /// M3: a folder the thread made a file is put back as the folder it was.
    #[tokio::test]
    async fn a_file_where_a_folder_was_is_put_back_as_the_folder() {
        if !has_git() {
            return;
        }
        let dir = repo();
        write(&dir.0, "x/inner.txt", "inner\n");
        done(take(&dir.0, "thr_x", 1, Phase::Pre, None).await);
        std::fs::remove_dir_all(dir.0.join("x")).unwrap();
        write(&dir.0, "x", "a file now\n");
        done(take(&dir.0, "thr_x", 1, Phase::Post, Some(5)).await);
        restore(&dir.0, "thr_x", 1, false).await.unwrap();
        assert_eq!(read(&dir.0, "x/inner.txt").as_deref(), Some("inner\n"));
    }

    #[test]
    fn a_thread_id_that_could_not_name_a_ref_is_refused() {
        assert!(fit_id("thr_01MACWH7F50SVDMKM06W7XDM4E"));
        assert!(!fit_id("../evil"));
        assert!(!fit_id("a b"));
        assert!(!fit_id(""));
        assert_eq!(parents("a/b/c.txt"), vec!["a/b".to_owned(), "a".to_owned()]);
    }
}
