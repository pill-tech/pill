//! Runs git in a folder someone else may write, running nothing it names.
//!
//! A repository's own `.git/config` can name programs git runs by itself:
//! `core.fsmonitor`, `core.hooksPath`, `filter.<any name>.clean`,
//! `diff.<any name>.textconv`, `gpg.program`, whatever an `[include]` brings
//! in, and more with each git release. An Isolated VM's guest writes the
//! thread's folder, `.git` included, and the machine outside it runs git
//! there. Naming the settings to turn off cannot hold: drivers have any name,
//! and the guest may write the file between a look at it and git's run.
//!
//! So git never opens that file. It keeps a repository's config in its
//! *common* folder, and `GIT_COMMON_DIR` says where that is. [`Confined`]
//! makes one of our own, out of the repository's reach: a `config` we write,
//! and links to the repository's `objects`, `refs` and the rest that is only
//! data. `HEAD` and the index are read from `GIT_DIR`, which stays the real
//! one, so what git writes lands in the repository.
//!
//! What still applies is the member's own (global and system) config: a
//! `git lfs install` there works as before. An attribute that names a driver
//! only the repository defines names nothing, and git leaves the file as is.
//! A few settings that say how files are read (line endings, file modes, the
//! object format) are carried over, each checked against the values it may
//! have ([`carried`]).
//!
//! The rest of a repository is checked before each run ([`contained`]): no
//! link in it leads out of it, it borrows no objects at all, its refs are in
//! files ([`refs_elsewhere`]), and a `.git` that leads elsewhere is believed
//! only where that place, which its writer does not write, names this folder
//! back ([`find_repo`]). It is looked through in its folders held open, so that
//! a link put in the place of one, or on the way to it, has no other repository
//! looked at, nor a name in one told. What is checked can still be changed
//! before git reads it; its config alone cannot matter, nor where it says its
//! refs are.
//!
//! That last is of the repository git is run in. The refs of another *in* its
//! working tree (a submodule, or any repository where a tracked file was or
//! `git add` looks) git opens by that one's own word, and no setting keeps it
//! from them. So before a run that may open one, each is looked at
//! ([`Confined::nested`]), those only the commit it goes to tracks too: its
//! folders, links and format, and where its `HEAD` leads. One that leads out,
//! or cannot be told not to, is refused. That is our reading of it, not git's,
//! and a look alone: one changed between it and git's is opened.
//!
//! A caller that keeps to one folder ([`hold_within`]) says so: a repository
//! elsewhere is refused, whatever a link put in the way since the caller looked
//! leads to, and it is told which folders git may write ([`Held::writes`]) and
//! read ([`Held::reads`]), held open, to have the system keep git to them. git
//! goes to its working tree, and to each file of its git folder, by a path,
//! which may lead elsewhere by then; no look at it closes that. Another
//! repository's commits would be checked out here, or passed on as this one's
//! by a run that only reads ([`hold_reading`]). The gits run here to look for
//! other repositories are kept so too, by a caller that says how ([`Wall`]).
//!
//! What that leaves: where the system keeps git to nothing (Windows, a Linux
//! kernel without Landlock) a link put in the way after a look is followed; and
//! a hard link is looked for before the run alone, and on Windows not at all
//! ([`hold_within`]).
//!
//! Submodules: `git status` and `git diff` start another git *in* each one,
//! which reads that one's own config, and so does a `git checkout` that says
//! what is changed. [`hold`] adds the options that keep them from it. A
//! command that has none is refused ([`IN_SUBMODULES`]), but for `git add`:
//! leave no submodule in the index it is given.

use std::ffi::{OsStr, OsString};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

#[cfg(unix)]
mod at;
mod folder;
mod loader;
mod program;
#[cfg(all(unix, any(test, feature = "testing")))]
pub mod testing;

pub use folder::Folder;
use folder::Kind;
pub use loader::{clean_loader_vars, loader_vars};
pub use program::{absolute_only, command, program, resolved, resolved_in, search_path, system_program};

/// The most of a repository's config that is read.
const CONFIG_MOST: u64 = 1 << 20;

/// The most entries of a repository's own folders that are looked at, and how
/// deep: one with more is refused.
const ENTRIES_MOST: usize = 1_000_000;
const DEPTH_MOST: usize = 64;

/// The most folders of a working tree that are held open at a time, as other
/// repositories are looked for in it ([`Walk`]).
const HELD_MOST: usize = 32;

/// The most checkouts, one in another, that are gone up through to tell whose
/// the innermost is ([`Above`]).
const ABOVE_MOST: usize = 16;

/// The most remotes that may each have the branch a `checkout` names: one of
/// more is refused.
const REMOTES_MOST: usize = 256;

/// The most links followed, one to another, to a file of a repository's own.
#[cfg(unix)]
const LINKS_MOST: usize = 8;

/// How many times a repository is looked through where a folder of it goes as
/// it is, and how long is waited before the second (twice that before each
/// after it: 0.62 s in all).
const LOOKS_MOST: u32 = 6;
const LOOK_AGAIN: Duration = Duration::from_millis(20);

/// Written in our config, over the member's own: none of these is wanted in a
/// run made for them in the background, and a relative path in one would be
/// looked for in the repository. (`core.hooksPath` is written beside them.)
///
/// Only what goes over the network is fetched: a remote's address is the
/// repository's word, and a folder's or a helper's (`fd::`, any `<name>::`)
/// would copy another repository of this machine's, or run a program. The
/// three known ones are named too, as the member's own config may allow one
/// by its name. (A caller that fetches a bundle of its own says so, `-c
/// protocol.file.allow=always`.)
///
/// `multiPackIndex`: that file (`objects/pack/multi-pack-index`) names the
/// packs it is of, and git opens each by its name, `../` and all: another
/// repository's of this machine. Unread, git takes the packs that are in the
/// folder, each by its own index. (Said here, not looked for in the file: it
/// may be written after a look at it.)
///
/// `orderFile`: only the order files are listed in, by a file git ends for the
/// want of, where it may not read it ([`hold_within`]).
///
/// `submoduleSummary`, and each `recurse`: the member's own config may ask for
/// a git in every submodule, which runs what that one's config names (its
/// `gpg.program`, its hooks).
///
/// `lfs`: should the member's own Git LFS look for a file all the same
/// ([`Confined::env`] tells it not to), it asks no server `.lfsconfig` names.
const FIXED: &str = "\
[core]
\tfsmonitor = false
\tpager = cat
\tlogAllRefUpdates = false
\tmultiPackIndex = false
[diff]
\tsubmodule = short
\torderFile = /dev/null
[submodule]
\trecurse = false
[status]
\tsubmoduleSummary = false
[fetch]
\trecurseSubmodules = false
[push]
\trecurseSubmodules = no
[protocol]
\tallow = never
[protocol \"file\"]
\tallow = never
[protocol \"ext\"]
\tallow = never
[protocol \"fd\"]
\tallow = never
[protocol \"https\"]
\tallow = always
[protocol \"http\"]
\tallow = always
[protocol \"ssh\"]
\tallow = always
[protocol \"git\"]
\tallow = always
[log]
\tshowSignature = false
[worktree]
\tuseRelativePaths = false
[lfs]
\turl = file:///dev/null/none
\tpushurl = file:///dev/null/none
\tskipDownloadErrors = true
[gc]
\tauto = 0
[maintenance]
\tauto = false
";

/// The remote a partial clone's missing objects are said to be promised by:
/// one that is nowhere.
const NO_REMOTE: &str = "pill-none";

/// Where a repository's parts are, found as git finds them but for
/// `core.worktree`, which is the repository's word and not believed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repo {
    /// `HEAD` and the index (a linked worktree has its own).
    pub git_dir: PathBuf,
    /// Its objects, refs and config.
    pub common_dir: PathBuf,
    /// The folder its `.git` is in; none for a bare one.
    pub work_tree: Option<PathBuf>,
}

/// The repository `dir` is in, if any. Refused when its `.git` leads out of
/// the folder it is in to a repository that does not name that folder back:
/// whoever writes the folder may point it at any repository of this machine.
/// Refused too where all there is is what is left of one ([`lost_of`]): its
/// `.git` has no `HEAD`, say. One further up is found past it, as git finds it.
/// Refused as well where that is not told in 30 s ([`LISTED_WAIT`]): how long it
/// takes is up to whoever wrote the folders and the disk they are on.
pub fn find_repo(dir: &Path) -> Result<Option<Repo>, String> {
    find_repo_in(dir, None)
}

/// [`find_repo`] for a caller that keeps to the folder `within`: where `dir`
/// is by now neither in it nor a folder it is in, nothing there is read.
/// (`within` is a path as it really is, canonical, as `dir` is made here: one
/// by way of a link has nothing in it.) Refused after 30 s, as there.
pub fn find_repo_in(dir: &Path, within: Option<&Path>) -> Result<Option<Repo>, String> {
    found_in(dir, within, Above::until(Instant::now() + LISTED_WAIT))
}

/// How far the repository a checkout is in may still be looked for, which may
/// itself be a checkout in another ([`names_back`]).
#[derive(Clone, Copy)]
struct Above {
    /// Through how many more checkouts.
    left: usize,
    /// Until when.
    until: Instant,
}

impl Above {
    fn until(until: Instant) -> Above {
        Above { left: ABOVE_MOST, until }
    }
}

/// [`find_repo_in`], as far as `above` says.
fn found_in(dir: &Path, within: Option<&Path>, above: Above) -> Result<Option<Repo>, String> {
    let dir = dir.canonicalize().map_err(|e| format!("{}: {e}", dir.display()))?;
    of_within(&dir, within)?;
    // (Each is opened before anything in it is read, and never through a link:
    // one put in its place since leads to no other repository.)
    let open = |at: &Path| Folder::open(at).map_err(|e| not_told(at, &e));
    let mut damaged = None;
    for at in dir.ancestors() {
        in_time(above.until, &dir)?;
        if at.join(".git").symlink_metadata().is_ok() {
            if let Some(repo) = checkout_at(&open(at)?, within, above, &mut damaged)? {
                return Ok(Some(repo));
            }
        }
        if at.join("HEAD").symlink_metadata().is_ok() {
            let held = open(at)?;
            if is_git_dir(&held) {
                let common_dir = common_of(&held)?;
                if !common_dir.starts_with(at) && at.parent() != Some(&common_dir.join("worktrees")) {
                    return Err(format!("{}: its `commondir` leads to a repository it is not of ({})", at.display(), common_dir.display()));
                }
                return Ok(Some(Repo { common_dir, git_dir: at.to_path_buf(), work_tree: None }));
            }
        }
    }
    damaged.map_or(Ok(None), Err)
}

/// The repository the folder `held` is a checkout of, by the `.git` in it.
/// None where there is none, or it is no repository's and no file that says
/// it is: `damaged` then says so of the first that is what is left of one.
fn checkout_at(held: &Folder, within: Option<&Path>, above: Above, damaged: &mut Option<String>) -> Result<Option<Repo>, String> {
    let at = held.path();
    let Some((kind, led)) = dot_git_in(held)? else { return Ok(None) };
    if matches!(kind, Kind::Socket | Kind::Other) {
        return Ok(None);
    }
    let git_dir = match git_folder(held, kind, &led)? {
        Ok(git_dir) => git_dir,
        Err(e) if kind == Kind::File => return Err(format!("{}: {e}", led.display())),
        Err(_) => return Ok(None),
    };
    if !is_git_dir(&git_dir) {
        if kind == Kind::File {
            return Err(format!("not a git repository: {}", git_dir.path().display()));
        }
        if let (None, Some(lost)) = (&damaged, lost_of(&git_dir)) {
            *damaged = Some(format!("not a git repository: {} is damaged (its `{lost}` is missing), so {REFUSED}", git_dir.path().display()));
        }
        return Ok(None);
    }
    let repo = Repo { common_dir: common_of(&git_dir)?, git_dir: git_dir.path().to_path_buf(), work_tree: Some(at.to_path_buf()) };
    if !repo.git_dir.starts_with(at) || !repo.common_dir.starts_with(at) {
        names_back(&repo, held, within, above)?;
    }
    Ok(Some(repo))
}

/// What the `.git` in the folder `at` is, and the path of the git folder it is
/// or leads to, as it says it; none where nothing is there.
fn dot_git_in(at: &Folder) -> Result<Option<(Kind, PathBuf)>, String> {
    let name = OsStr::new(".git");
    let dot_git = at.path().join(name);
    let said = |e: std::io::Error| format!("{}: {e}", dot_git.display());
    let kind = match at.kind(name) {
        Err(e) if is_gone(&e) => return Ok(None),
        kind => kind.map_err(said)?,
    };
    let led = match kind {
        Kind::File => led_by(&dot_git, at.read(name, 64 << 10))?,
        Kind::Link => at.path().join(at.link(name).map_err(said)?),
        _ => dot_git,
    };
    Ok(Some((kind, led)))
}

/// The git folder that the `.git` in `at` is or leads to ([`dot_git_in`]), held
/// open; within, why its path could not be followed. Refused, before anything
/// in it is read, where it is not in `at` and no file says so: none names back
/// a link.
fn git_folder(at: &Folder, kind: Kind, led: &Path) -> Result<std::io::Result<Folder>, String> {
    if kind == Kind::Folder {
        return match at.inner(OsStr::new(".git")) {
            // One this user may not enter, nor git: said as such, for a look
            // further up to pass over it as git does. (A Mac says so here,
            // Linux once something in it is looked for.)
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => Ok(Err(e)),
            opened => opened.map(Ok).map_err(|e| not_told(led, &e)),
        };
    }
    let git_dir = match led.canonicalize() {
        Ok(git_dir) => git_dir,
        Err(e) => return Ok(Err(e)),
    };
    if kind != Kind::File && !git_dir.starts_with(at.path()) {
        return Err(leads_to(at.path(), &git_dir, "through a link or a `commondir`"));
    }
    if kind == Kind::File && !git_dir.is_dir() {
        return Err(format!("not a git repository: {}, so {REFUSED}", git_dir.display()));
    }
    Folder::open(&git_dir).map(Ok).map_err(|e| not_told(&git_dir, &e))
}

fn leads_to(at: &Path, led: &Path, why: &str) -> String {
    format!("{}: its `.git` leads to {}, {why}; {REFUSED}", at.display(), led.display())
}

/// Whether the repository outside `at` that its `.git` leads to is one it is
/// a checkout of, by what is outside it alone: a linked worktree's, whose
/// record there names `at` (and which is the one noted beside `at` as it was
/// made, where the node noted it), or its superproject's own `modules`
/// (whose config must name `at` too: [`hold`] reads it). That one is looked for
/// as [`find_repo_in`] does, by a caller that keeps to `within`, and no further
/// than `above` says.
fn names_back(repo: &Repo, held: &Folder, within: Option<&Path>, above: Above) -> Result<(), String> {
    let at = held.path();
    #[cfg(test)]
    tests::met(at, false);
    let led = if repo.git_dir.starts_with(at) { &repo.common_dir } else { &repo.git_dir };
    let refused = |why: &str| Err(leads_to(at, led, why));
    let dot_git = at.join(".git");
    if !dot_git.symlink_metadata().is_ok_and(|meta| meta.is_file()) {
        return refused("through a link or a `commondir`");
    }
    if repo.git_dir.parent() == Some(&repo.common_dir.join("worktrees")) {
        let back = small_file(&repo.git_dir.join("gitdir"), 64 << 10).ok().and_then(|named| path_in(&named, &repo.git_dir).canonicalize().ok());
        // (Or by another name of that same folder: a Mac's disk takes `Sub` for
        // `sub`, which an index may have it by.)
        let is_it = |back: &Path| {
            let same = || back.ends_with(".git") && back.parent().and_then(|named| Folder::open(named).ok()?.id()).is_some_and(|id| held.id() == Some(id));
            back == dot_git || same()
        };
        if !back.as_deref().is_some_and(is_it) {
            return refused("which does not name it back (a worktree that was moved? `git worktree repair` says so there)");
        }
        let pin = at.file_name().map(|name| {
            let mut pin = OsString::from(".");
            pin.push(name);
            pin.push(".git-common");
            at.with_file_name(pin)
        });
        if let Some(pin) = pin.filter(|pin| pin.symlink_metadata().is_ok()) {
            let noted = small_file(&pin, 64 << 10).ok().and_then(|noted| path_in(&noted, at).canonicalize().ok());
            if noted.as_deref() != Some(&*repo.common_dir) {
                return refused("not the repository its worktree was made from");
            }
        }
        return Ok(());
    }
    if repo.common_dir == repo.git_dir {
        let Some(left) = above.left.checked_sub(1) else {
            return Err(not_told(at, &format!("it is in more than {ABOVE_MOST} checkouts, one in another")));
        };
        let outer = at.parent().map_or(Ok(None), |dir| found_in(dir, within, Above { left, ..above }))?;
        if outer.is_some_and(|outer| [&outer.git_dir, &outer.common_dir].iter().any(|dir| repo.git_dir.starts_with(dir.join("modules")))) {
            return Ok(());
        }
    }
    refused("a repository it is not known to be a checkout of")
}

/// Refuses a repository that is not in the folder `within`, nor one `within`
/// is itself in. (One its `.git` leads out to names it back: [`find_repo`].)
fn kept_within(repo: &Repo, within: Option<&Path>) -> Result<(), String> {
    of_within(repo.work_tree.as_deref().unwrap_or(&repo.git_dir), within)
}

/// Refuses a folder that is neither in `within` nor one `within` is in (the
/// top of a repository it is a part of, say).
fn of_within(at: &Path, within: Option<&Path>) -> Result<(), String> {
    match within {
        Some(within) if !at.starts_with(within) && !within.starts_with(at) => Err(not_told(at, &format!("is outside {}", within.display()))),
        _ => Ok(()),
    }
}

/// Why a checkout in `repo` cannot be kept to `within`: it writes in the
/// working tree and the git folder, and whoever writes `within` could lead it
/// to any of both. So neither may be more than `within`, but for the git
/// folder of a linked worktree, which no hook is run from. (A submodule's is
/// its superproject's to keep, hooks and all: it is only in `within` where
/// that is.)
fn checkout_kept(repo: &Repo, within: &Path) -> Result<(), String> {
    let kept = format!("{}, which a checkout is kept to", within.display());
    match &repo.work_tree {
        Some(work_tree) if !work_tree.starts_with(within) => Err(format!("{} is more than {kept}", work_tree.display())),
        _ if repo.git_dir == repo.common_dir && !repo.git_dir.starts_with(within) => Err(format!("{}, where its hooks are run from, is outside {kept}", repo.git_dir.display())),
        _ => Ok(()),
    }
}

/// Whether [`hold_within`] would let a `checkout` be run in `dir`, for a
/// caller to say so before it does anything there: why not, where not. So it
/// is where the repository is not found in 30 s ([`find_repo`]).
pub fn may_check_out(dir: &Path, within: &Path) -> Result<(), String> {
    find_repo_in(dir, Some(within))?.map_or(Ok(()), |repo| checkout_kept(&repo, within))
}

/// The common folder of the repository `dir` is in, held open: where its
/// `shallow` is, for a caller that writes that itself. As [`hold_within`]
/// where `within` is given. Refused where the repository is not found in 30 s
/// ([`find_repo`]).
pub fn common_folder(dir: &Path, within: Option<&Path>) -> Result<Folder, String> {
    let repo = find_repo_in(dir, within)?.ok_or_else(|| format!("not a git repository: {}", dir.display()))?;
    kept_within(&repo, within)?;
    Folder::open(&repo.common_dir).map_err(|e| not_told(&repo.common_dir, &e))
}

/// As git tells one: a `HEAD`, and `objects` and `refs` in its common folder.
fn is_git_dir(dir: &Folder) -> bool {
    dir.kind(OsStr::new("HEAD")).is_ok() && common_of(dir).is_ok_and(|common| common.join("objects").is_dir() && common.join("refs").is_dir())
}

/// Which one of the three that [`is_git_dir`] tells a git folder by is missing
/// in `dir`, where the other two are there: a repository that was damaged. Any
/// less (an empty `.git`, a stray `HEAD`) is no sign that there was one.
fn lost_of(dir: &Folder) -> Option<&'static str> {
    let common = common_of(dir).ok()?;
    match (dir.kind(OsStr::new("HEAD")), common.join("objects").is_dir(), common.join("refs").is_dir()) {
        (Err(e), true, true) if is_gone(&e) => Some("HEAD"),
        (Ok(_), false, true) => Some("objects"),
        (Ok(_), true, false) => Some("refs"),
        _ => None,
    }
}

/// A small file's bytes: never where a link in its place leads, never a pipe
/// or a device, which would not end; an error for one of more than `most`.
pub fn small_file(path: &Path, most: u64) -> std::io::Result<Vec<u8>> {
    let is = path.symlink_metadata()?;
    if !is.is_file() {
        return Err(std::io::Error::other("not a regular file"));
    }
    let mut open = std::fs::OpenOptions::new();
    open.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        open.custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        open.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = open.open(path)?;
    let opened = file.metadata()?;
    #[cfg(unix)]
    let same = {
        use std::os::unix::fs::MetadataExt;
        (is.dev(), is.ino()) == (opened.dev(), opened.ino())
    };
    #[cfg(not(unix))]
    let same = true;
    if !opened.is_file() || !same {
        return Err(std::io::Error::other("not a regular file"));
    }
    read_all(file, most)
}

/// All of `file`: an error where it is more than `most` bytes.
fn read_all(file: impl Read, most: u64) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    file.take(most.saturating_add(1)).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > most {
        return Err(std::io::Error::other("too large"));
    }
    Ok(bytes)
}

/// Whether git may come upon a repository at `at`, a path with a link on the
/// way: yes where that cannot be told.
fn may_be_one(at: &Path) -> bool {
    match at.symlink_metadata() {
        Err(e) => !is_gone(&e),
        Ok(meta) if meta.is_file() || (cfg!(not(windows)) && meta.is_symlink()) => false,
        Ok(_) => !at.join(".git").metadata().is_err_and(|e| is_gone(&e)),
    }
}

#[cfg(windows)]
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;

/// A path one of git's own small files holds, against the folder `base`.
fn path_in(bytes: &[u8], base: &Path) -> PathBuf {
    let end = bytes.iter().rposition(|b| !matches!(b, b'\n' | b'\r')).map_or(0, |at| at + 1);
    base.join(path_of(&bytes[..end]))
}

/// A path as git says it.
#[cfg(unix)]
fn path_of(bytes: &[u8]) -> PathBuf {
    PathBuf::from(<OsStr as std::os::unix::ffi::OsStrExt>::from_bytes(bytes))
}
#[cfg(not(unix))]
fn path_of(bytes: &[u8]) -> PathBuf {
    PathBuf::from(String::from_utf8_lossy(bytes).into_owned())
}

/// Whether the error says that nothing is there; any other says only that it
/// could not be told.
fn is_gone(e: &std::io::Error) -> bool {
    matches!(e.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory)
}

fn gitfile(file: &Path) -> Result<PathBuf, String> {
    led_by(file, small_file(file, 64 << 10))
}

/// Where `read`, the bytes of the `.git` that is `file`, leads.
fn led_by(file: &Path, read: std::io::Result<Vec<u8>>) -> Result<PathBuf, String> {
    let bytes = read.map_err(|e| format!("{}: {e}", file.display()))?;
    // git reads no further than one: its path is another than ours.
    if bytes.contains(&0) {
        return Err(format!("{}: a NUL in it", file.display()));
    }
    let named = bytes.strip_prefix(b"gitdir: ").ok_or_else(|| format!("not a git repository: {} names none", file.display()))?;
    Ok(path_in(named, file.parent().unwrap_or(Path::new("/"))))
}

/// The common folder of the git folder `git_dir`.
fn common_of(git_dir: &Folder) -> Result<PathBuf, String> {
    let file = git_dir.path().join("commondir");
    match git_dir.read(OsStr::new("commondir"), 64 << 10) {
        Ok(bytes) => path_in(&bytes, git_dir.path()).canonicalize().map_err(|e| format!("{}: {e}", file.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(git_dir.path().to_path_buf()),
        Err(e) => Err(format!("{}: {e}", file.display())),
    }
}

/// In every refusal of a repository for what is in it: its files would have
/// to change first, and git was not run.
pub const REFUSED: &str = "git is not run there";

/// Why git is not run in a repository whose refs are not in files. A
/// `reftable/tables.list` names the files they are in, and git opens each by
/// its name, `../` and all: another repository's of this machine, which it
/// removes once it has made one file of them. No setting has git refuse such
/// a name, and the list may be written after a look at it. So git is never
/// told of a reftable, nor given one ([`DIRS`]): without a word in the config
/// ([`own_config`] has none), it reads refs as files.
///
/// (`git refs migrate` is of git 2.46, and leaves no `reftable` behind. To
/// 2.56 at least it refuses a repository that has linked worktrees.)
fn refs_elsewhere(git_dir: &Path, kept: &str) -> String {
    format!(
        "{} keeps its refs in {kept:?}, not in files, so {REFUSED} (to move them, with git itself: remove its linked worktrees, if any, with `git worktree remove`, then run `git refs migrate --ref-format=files`)",
        git_dir.display()
    )
}

/// Whether the repository of these two folders keeps its refs in files, told
/// from its own files and without running git. Never yes where [`hold`] would
/// refuse it for its refs; no as well where that cannot be told so (a config
/// that cannot be read, or says it in an unusual way).
pub fn refs_in_files(git_dir: &Path, common_dir: &Path) -> bool {
    let has_reftable = |dir: &Path| std::fs::read_dir(dir).map_or(true, |mut all| all.any(|entry| entry.map_or(true, |entry| entry.file_name().eq_ignore_ascii_case("reftable"))));
    let said = match small_file(&common_dir.join("config"), CONFIG_MOST) {
        Ok(bytes) => String::from_utf8_lossy(&bytes).to_ascii_lowercase(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(_) => return false,
    };
    // (A name is whole on its line: git joins none of two.)
    let files = |line: &str| line.split_whitespace().collect::<String>() == "refstorage=files";
    !has_reftable(git_dir) && !has_reftable(common_dir) && said.lines().filter(|line| line.contains("refstorage")).all(files)
}

/// The variables a git that makes a repository is given, by whoever runs it
/// ([`hold`] gives them): its refs are in files, whatever the member's config
/// or the caller's own variables say, so git can be run in it here. One with
/// no value is taken away.
pub const MADE_WITH: [(&str, Option<&str>); 2] = [("GIT_DEFAULT_REF_FORMAT", Some("files")), ("GIT_REFERENCE_BACKEND", None)];

/// Refuses a repository some part of which is not in it: git reads and writes
/// through a link as if what it leads to were there. `common` and `git_dir`
/// are its two folders, held open. Refused as well where that is not told by
/// `until`: how long it takes is up to whoever wrote the links in them.
/// (`alone`: git is to write in no other folder, so no file it may write is
/// another's too, [`Look::through`].)
fn contained(repo: &Repo, common: &Folder, git_dir: &Folder, until: Instant, alone: bool) -> Result<(), String> {
    looked_through(repo, common, git_dir, false, until, alone)?;
    // (git finds none of those other folders in ours: said here all the same.)
    head_in_refs(common, git_dir, until)?;
    borrows_none(common)
}

/// Refuses a repository, by its common folder, that borrows objects: for a
/// caller that has a repository of its own borrow this one's, too.
pub fn borrows_none(common: &Folder) -> Result<(), String> {
    // Objects borrowed from another repository are that one's. None may be
    // borrowed from a folder of its own either: git goes on to what that one
    // borrows, `git fetch` starts a git in it that reads its config, and
    // which folder a line leads to is git's and the disk's to say, not ours.
    // (A line is taken whole, a `\r` at its end too, as git takes it.)
    let info = match common.inner(OsStr::new("objects")).and_then(|objects| objects.inner(OsStr::new("info"))) {
        Ok(info) => info,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(unread(&common.path().join("objects").join("info"), &e)),
    };
    for name in ["alternates", "http-alternates"] {
        let borrowed = match info.read(OsStr::new(name), CONFIG_MOST) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(unread(&info.path().join(name), &e)),
        };
        if borrowed.split(|b| *b == b'\n').any(|line| !line.is_empty() && !line.starts_with(b"#")) {
            return Err(unfit(&info.path().join(name), "borrows objects from another folder"));
        }
    }
    Ok(())
}

fn unread(at: &Path, e: &std::io::Error) -> String {
    format!("{}: {e}", at.display())
}

fn unfit(at: &Path, why: &str) -> String {
    format!("{} {why}, so {REFUSED}", at.display())
}

/// Refuses a repository with a link out of it, a pipe, or a reftable, among
/// the files its refs and the rest are read from, or one that is not looked
/// through by `until`. (`nested`: one in another's working tree, none of whose
/// objects are read.)
///
/// A folder that was listed may be gone as it is opened: git's own upkeep,
/// which 2.54 may leave running after a commit or a fetch, takes away each
/// `objects/xx` it has packed. What was in it is by then somewhere else, maybe
/// where was looked already. So it is never passed over: all of it is looked
/// through anew, in the same folders held open, and is fit only by one look
/// that opened every folder it listed. It is refused where the last of
/// [`LOOKS_MOST`] did not either.
///
/// One gone once it is open was empty, and most systems list it so. That goes
/// for its own folders too, held open all along: a look at one that was taken
/// away meets nothing, whatever was put in its place. So each is to be the one
/// at its path still ([`in_place`]) once a look is done.
fn looked_through(repo: &Repo, common: &Folder, git_dir: &Folder, nested: bool, until: Instant, alone: bool) -> Result<(), String> {
    let mut own = vec![common];
    if repo.git_dir != repo.common_dir {
        own.push(git_dir);
    }
    let (mut looks, mut wait) = (1, LOOK_AGAIN);
    loop {
        let mut look = Look { own: &own, nested, until, looked: 0 };
        match own.iter().try_for_each(|base| look.through(base, 0, false, alone)) {
            Ok(()) => return own.iter().try_for_each(|base| in_place(base)),
            Err(Unlooked::Gone(_)) if looks < LOOKS_MOST => {}
            Err(Unlooked::Gone(why) | Unlooked::Refused(why)) => return Err(why),
        }
        // (No longer than there is: the next look then says it took too long.)
        std::thread::sleep(wait.min(until.saturating_duration_since(Instant::now())));
        looks += 1;
        wait *= 2;
    }
}

/// Refuses a folder held open that is not the one at its path any more: git
/// goes there by the path. (Windows, where none is held and none is told from
/// another: only that one is there. Any look went by the path as well.)
fn in_place(held: &Folder) -> Result<(), String> {
    let now = Folder::open(held.path()).map_err(|e| not_told(held.path(), &e))?;
    let same = match (now.id(), held.id()) {
        (Some(now), Some(held)) => now == held,
        _ => cfg!(not(unix)),
    };
    if same { Ok(()) } else { Err(not_told(held.path(), &"another folder was put in its place as it was looked through")) }
}

/// Said of a file that is another folder's too.
const SHARED: &str = "is a hard link, to a file that may be another folder's too";

/// Whether the file at `at` has another name too, by how many it was told to
/// have (`names`). One gone by now is written by no one; where it cannot be told
/// otherwise, it is refused.
fn is_shared(at: &Path, names: std::io::Result<u64>) -> Result<bool, Unlooked> {
    match names {
        Ok(names) => Ok(names > 1),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(Unlooked::at(at, &e)),
    }
}

/// Why a look did not end well.
#[derive(Debug)]
enum Unlooked {
    /// Something it had listed was gone: another look may end otherwise.
    Gone(String),
    Refused(String),
}

impl From<String> for Unlooked {
    fn from(why: String) -> Unlooked {
        Unlooked::Refused(why)
    }
}

impl Unlooked {
    /// (Only what is gone: a link or a file in a folder's place is refused.)
    fn at(at: &Path, e: &std::io::Error) -> Unlooked {
        let why = unread(at, e);
        if e.kind() == std::io::ErrorKind::NotFound { Unlooked::Gone(why) } else { Unlooked::Refused(why) }
    }
}

/// A look through a repository's own folders ([`looked_through`]).
struct Look<'a> {
    /// Its common folder, and its git folder where that is another.
    own: &'a [&'a Folder],
    nested: bool,
    until: Instant,
    /// How many entries were looked at.
    looked: usize,
}

impl Look<'_> {
    /// Refuses to go on once it has taken too long.
    fn in_time(&self) -> Result<(), String> {
        in_time(self.until, self.own[0].path())
    }

    /// Every folder of it is looked through, whatever its name: git reads more
    /// of them than it is given links to (a rebase's, a merge's), and a disk
    /// that ignores case (a Mac's, Windows's) opens `REFS` as `refs`. Each is
    /// opened in the one it is in, once that one's list is closed: no more are
    /// open at a time than this one is deep.
    ///
    /// `alone`: refused where a file has another name too (a hard link), which
    /// may be in any folder. git adds to a log that is there, whatever its
    /// config says of logs, and writes over a `FETCH_HEAD`: the file itself,
    /// not one put in its place, and the system, which holds git to its folders
    /// by their paths, lets it. (Not so in `objects`, where a local clone has
    /// such files and git writes over none, nor in what Git LFS keeps, nor in
    /// the submodules of a linked worktree, `worktrees/<name>/modules`: each has
    /// `objects` of its own, and is looked through when git is run in it.)
    fn through(&mut self, folder: &Folder, depth: usize, no_links: bool, alone: bool) -> Result<(), Unlooked> {
        #[cfg(test)]
        tests::met(folder.path(), false);
        self.in_time()?;
        let mut folders: Vec<(OsString, bool, bool)> = Vec::new();
        let shared = |folder: &Folder, name: &OsStr| if alone { is_shared(&folder.path().join(name), folder.names(name)) } else { Ok(false) };
        let of_worktree = depth == 2 && folder.path().parent().and_then(Path::file_name).is_some_and(|name| name.eq_ignore_ascii_case("worktrees"));
        // (One more than may be looked at: it is refused for that one.)
        for (name, kind) in folder.entries(ENTRIES_MOST + 1 - self.looked).map_err(|e| Unlooked::at(folder.path(), &e))? {
            // (For each: a link may take long to be followed.)
            self.in_time()?;
            self.looked += 1;
            if self.looked > ENTRIES_MOST || depth > DEPTH_MOST {
                return Err(format!("{} holds too much to be looked through, so {REFUSED}", self.own[0].path().display()).into());
            }
            let named = |known: &str| depth == 0 && name.eq_ignore_ascii_case(known);
            if named("reftable") {
                return Err(refs_elsewhere(folder.path(), "reftable").into());
            }
            // Its hooks are not run; a submodule's own git folder is looked
            // through when git is run in that one. (Nor do a nested one's refs
            // lead into any of these: [`head_in_refs`].)
            if named("hooks") || (named("modules") && kind == Kind::Folder) || (self.nested && named("objects") && kind == Kind::Folder) {
                continue;
            }
            match kind {
                Kind::Folder => {
                    let no_links = no_links || named("logs") || named("worktrees");
                    let alone = alone && !named("objects") && !named("lfs") && !(of_worktree && name.eq_ignore_ascii_case("modules"));
                    folders.push((name, no_links, alone));
                }
                // A link to a file of its own is one git may have made (an old
                // `HEAD`).
                Kind::Link => {
                    let at = folder.path().join(&name);
                    #[cfg(test)]
                    tests::met(&at, false);
                    let Some((in_folder, file)) = own_file(self.own, &at).filter(|_| !no_links) else {
                        return Err(unfit(&at, "is a link that leads out of its repository").into());
                    };
                    if shared(&in_folder, &file)? {
                        return Err(unfit(&at, SHARED).into());
                    }
                }
                Kind::File => {
                    if shared(folder, &name)? {
                        return Err(unfit(&folder.path().join(&name), SHARED).into());
                    }
                }
                // (git's own file watcher leaves a socket there.)
                Kind::Socket => {}
                // (A pipe is waited on for ever.)
                Kind::Other => return Err(unfit(&folder.path().join(&name), "is not a regular file").into()),
            }
        }
        #[cfg(test)]
        tests::met(folder.path(), true);
        for (name, no_links, alone) in folders {
            let inner = folder.inner(&name).map_err(|e| Unlooked::at(&folder.path().join(&name), &e))?;
            self.through(&inner, depth + 1, no_links, alone)?;
        }
        Ok(())
    }
}

/// The file that `at`, a full path in one of the folders `own`, is or leads to
/// by links: the folder it is in, held open, and its name there. None where
/// that is no file in any of `own`, or the way to it goes by a folder that is
/// neither in one of them nor one they are in.
///
/// Each part is looked at in the folder before it, held open, from one of
/// `own` on: no other folder is ever opened. Those they are in are told by
/// name alone, as they were no links when these were opened.
#[cfg(unix)]
fn own_file(own: &[&Folder], at: &Path) -> Option<(Folder, OsString)> {
    // What is still to be gone through, its first part last.
    let parts = |path: &Path| path.components().rev().map(|part| part.as_os_str().to_owned()).collect::<Vec<_>>();
    let mut todo = parts(at);
    let mut here = PathBuf::new();
    // From one of `own` to `here`; empty where `here` is in none.
    let mut held: Vec<Folder> = Vec::new();
    let mut links = 0;
    while let Some(part) = todo.pop() {
        if part == "/" {
            here = PathBuf::from("/");
            held.clear();
        } else if part == ".." {
            here.pop();
            held.pop();
        } else if part != "." {
            here.push(&part);
            let Some(folder) = held.last() else {
                if let Some(base) = own.iter().find(|base| base.path() == here) {
                    held.push(base.try_clone().ok()?);
                } else if !own.iter().any(|base| base.path().starts_with(&here)) {
                    return None;
                }
                continue;
            };
            match folder.kind(&part).ok()? {
                Kind::File if todo.is_empty() => return Some((held.pop()?, part)),
                // (None is deeper that may be looked through.)
                Kind::Folder if held.len() <= DEPTH_MOST => {
                    let inner = folder.inner(&part).ok()?;
                    held.push(inner);
                }
                Kind::Link if links < LINKS_MOST => {
                    links += 1;
                    todo.extend(parts(&folder.link(&part).ok()?));
                    here.pop();
                }
                _ => return None,
            }
        }
    }
    None
}

#[cfg(not(unix))]
fn own_file(own: &[&Folder], at: &Path) -> Option<(Folder, OsString)> {
    let led = at.canonicalize().ok()?;
    if !own.iter().any(|base| led.starts_with(base.path())) || !led.is_file() {
        return None;
    }
    Some((Folder::open(led.parent()?).ok()?, led.file_name()?.to_owned()))
}

/// The names in a listing, each ended by a NUL.
fn names_in(listed: &[u8]) -> impl Iterator<Item = &[u8]> {
    listed.split(|b| *b == 0).filter(|name| !name.is_empty())
}

/// How many names of a listing are gone through between two looks at the time:
/// some milliseconds' worth.
const NAMES_AT_ONCE: usize = 1 << 16;

/// Has `look` look at each name in `listed` that is not in `but`, which is in
/// order. Refuses to go on with what is at `top` after `until`: there may be
/// millions of names, and none of them one to look at.
fn each_but(but: &[&[u8]], listed: &[u8], until: Instant, top: &Path, mut look: impl FnMut(&[u8]) -> Result<(), String>) -> Result<(), String> {
    names_in(listed).enumerate().try_for_each(|(n, name)| {
        if n % NAMES_AT_ONCE == 0 {
            in_time(until, top)?;
        }
        if but.binary_search(&name).is_ok() { Ok(()) } else { look(name) }
    })
}

fn unlisted(top: &Path, e: &dyn std::fmt::Display) -> String {
    format!("the files of {} could not be listed: {e}", top.display())
}

/// The ref that `spec`, a remote's `fetch`, keeps the branch `branch` of it at.
fn kept_at(spec: &str, branch: &str) -> Option<String> {
    let (from, to) = spec.strip_prefix('+').unwrap_or(spec).split_once(':')?;
    match from.split_once('*') {
        Some((before, after)) => branch.strip_prefix(before)?.strip_suffix(after).map(|named| to.replacen('*', named, 1)),
        None => (from == branch).then(|| to.to_owned()),
    }
}

fn not_told(at: &Path, why: &dyn std::fmt::Display) -> String {
    format!("{}: {why}, so {REFUSED}", at.display())
}

/// Refuses to go on with what is at `at` after `until`.
fn in_time(until: Instant, at: &Path) -> Result<(), String> {
    if Instant::now() < until {
        return Ok(());
    }
    Err(not_told(at, &format!("it took more than {} s to look through", LISTED_WAIT.as_secs())))
}

/// A look for other repositories in a working tree, from one path listed there
/// to the next ([`Confined::nested`]).
struct Walk<'a> {
    /// The working tree, held open.
    top: &'a Folder,
    /// Folders on the way to the last path, held open, each in one before it:
    /// the next path, in a listing in order, goes by most of them too. There
    /// are no more than [`HELD_MOST`], however deep a path is, as a process may
    /// only have so many open: the first ones, and the last one gone through.
    ///
    /// (One moved since is still the one looked in, as it is for a path looked
    /// at before it was, until git lists again: [`Walk::beside`]. Windows has
    /// their paths alone, and tells the whole way anew as each folder in one is
    /// opened: not for a path that ends at one of these, which is told no more
    /// than it was as that one was opened.)
    held: Vec<Folder>,
    /// When it is given up: how long a path takes is up to whoever wrote the
    /// folders it is in.
    until: Instant,
}

impl<'a> Walk<'a> {
    fn new(top: &'a Folder, until: Instant) -> Walk<'a> {
        Walk { top, held: Vec::new(), until }
    }

    /// What `listed` gives: git's time to list has an end of its own
    /// ([`Listing`]), and is not taken from what is left to look at what it
    /// lists. Where nothing is left of that, git is not asked. No folder is held
    /// meanwhile: one that git finds there may be in the place of one that was.
    fn beside<T>(&mut self, listed: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
        in_time(self.until, self.top.path())?;
        self.held.clear();
        let from = Instant::now();
        let given = listed();
        self.until += from.elapsed();
        given
    }

    /// Goes back to the last folder held that `path` is in, and gives what is
    /// left of `path` from there.
    fn back_to<'p>(&mut self, path: &'p Path) -> &'p Path {
        while let Some(last) = self.held.last() {
            if let Some(left) = last.path().strip_prefix(self.top.path()).ok().and_then(|way| path.strip_prefix(way).ok()) {
                return left;
            }
            self.held.pop();
        }
        path
    }

    /// The folder that was come to.
    fn at(&self) -> &Folder {
        self.held.last().unwrap_or(self.top)
    }

    /// Goes on into `inner`, a folder in the one that was come to.
    fn go_in(&mut self, inner: Folder) {
        self.held.truncate(HELD_MOST - 1);
        self.held.push(inner);
    }
}

/// The most names git follows from a `HEAD` to a commit.
const SYMREFS_MOST: usize = 5;

/// Refuses a repository whose `HEAD` names, by way of any other ref, one that
/// is not in its `refs`: git opens a name as a file of the git folder,
/// whichever folder of it that is in, and not all are looked through
/// ([`looked_through`], which is asked first: no link in `refs` leads out).
/// (`until`: as there.)
fn head_in_refs(common: &Folder, git_dir: &Folder, until: Instant) -> Result<(), String> {
    let in_refs = |name: &[u8]| name.strip_prefix(b"refs/").is_some_and(|rest| rest.split(|b| *b == b'/').all(|part| !part.is_empty() && part[0] != b'.' && part.iter().all(|b| *b > b' ' && !matches!(b, b'\\' | b':' | 0x7f))));
    let mut names = std::collections::BTreeSet::from([b"HEAD".to_vec()]);
    for _ in 0..=SYMREFS_MOST {
        let mut next = std::collections::BTreeSet::new();
        // (Some are read from the one folder, some from the other: each is
        // looked for in both.)
        for (name, base) in names.iter().flat_map(|name| [git_dir, common].map(|base| (name, base))) {
            let at = base.path().join(path_of(name));
            #[cfg(test)]
            tests::met(&at, false);
            in_time(until, common.path())?;
            let (folder, file) = match ref_in(base, name).map_err(|e| not_told(&at, &e))? {
                None | Some((_, _, Kind::Folder)) => continue,
                // By its text if that is a name, else by what it leads to.
                Some((folder, file, Kind::Link)) => {
                    let led = folder.link(&file).map_err(|e| not_told(&at, &e))?;
                    let led = led.as_os_str().as_encoded_bytes();
                    if led.starts_with(b"refs/") {
                        next.insert(led.to_vec());
                    }
                    own_file(&[common, git_dir], &at).ok_or_else(|| not_told(&at, &"leads to no file of its repository"))?
                }
                Some((folder, file, _)) => (folder, file),
            };
            let bytes = match folder.read(&file, 64 << 10) {
                Ok(bytes) => bytes,
                // (Packed since, by git's own upkeep: what is there then is a
                // commit.)
                Err(e) if is_gone(&e) => continue,
                Err(e) => return Err(not_told(&at, &e)),
            };
            if let Some(name) = bytes.strip_prefix(b"ref:") {
                next.insert(name.trim_ascii().to_vec());
            }
            if !next.iter().all(|name| in_refs(name)) {
                return Err(not_told(&at, &"names a ref that is not in `refs`"));
            }
        }
        if next.is_empty() {
            return Ok(());
        }
        names = next;
    }
    Err(not_told(&git_dir.path().join("HEAD"), &"leads from ref to ref without end"))
}

/// What is at the ref `name` in `base`, with the folder it is in and its name
/// there; none where nothing is. An error where a link is on the way to it:
/// git goes through that one.
fn ref_in(base: &Folder, name: &[u8]) -> std::io::Result<Option<(Folder, OsString, Kind)>> {
    let mut folder = base.try_clone()?;
    let mut parts = name.split(|b| *b == b'/').map(|part| path_of(part).into_os_string()).peekable();
    while let Some(part) = parts.next() {
        let kind = match folder.kind(&part) {
            Err(e) if is_gone(&e) => return Ok(None),
            kind => kind?,
        };
        if parts.peek().is_none() {
            return Ok(Some((folder, part, kind)));
        }
        folder = match kind {
            Kind::Folder => match folder.inner(&part) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
                inner => inner?,
            },
            Kind::Link => return Err(std::io::Error::other("a link is on the way to it")),
            _ => return Ok(None),
        };
    }
    Ok(None)
}

/// A setting carried over from the repository, as it is written in ours;
/// none for any other, or a value it does not have. Each says how to read
/// data. None may ever name a program, a file or an address.
fn carried(key: &str, value: Option<&str>) -> Option<(&'static str, &'static str, String)> {
    // `key` with no `=` is true, as git reads it.
    let value = value.unwrap_or("true").to_ascii_lowercase();
    let flag = match value.as_str() {
        "true" | "yes" | "on" | "1" => Some("true"),
        "" | "false" | "no" | "off" | "0" => Some("false"),
        _ => None,
    };
    let one_of = |all: &[&'static str]| all.iter().copied().find(|v| *v == value);
    let (section, name, value) = match key {
        "core.filemode" => ("core", "filemode", flag),
        "core.symlinks" => ("core", "symlinks", flag),
        "core.ignorecase" => ("core", "ignorecase", flag),
        "core.precomposeunicode" => ("core", "precomposeunicode", flag),
        "core.longpaths" => ("core", "longpaths", flag),
        "core.trustctime" => ("core", "trustctime", flag),
        "core.checkstat" => ("core", "checkstat", one_of(&["default", "minimal"])),
        "core.autocrlf" => ("core", "autocrlf", flag.or(one_of(&["input"]))),
        "core.eol" => ("core", "eol", one_of(&["lf", "crlf", "native"])),
        "core.safecrlf" => ("core", "safecrlf", flag.or(one_of(&["warn"]))),
        "core.sparsecheckout" => ("core", "sparsecheckout", flag),
        "core.sparsecheckoutcone" => ("core", "sparsecheckoutcone", flag),
        "index.sparse" => ("index", "sparse", flag),
        "extensions.objectformat" => ("extensions", "objectformat", one_of(&["sha1", "sha256"])),
        _ => return None,
    };
    value.map(|value| (section, name, value.to_owned()))
}

/// What a repository's config says beside [`carried`], for the commands that
/// ask it. Each is a name or an address git would use only to fetch or push
/// with; none is given to a run that does not. (But for the addresses alone,
/// where the member's own config asks for them: [`told_addresses`].)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Asks<'a> {
    Nothing,
    /// Which remote's branch each branch follows.
    Upstreams,
    /// That, and where each remote is.
    Remotes,
    /// One setting, to say it.
    Key(&'a str),
}

impl Asks<'_> {
    fn of(self, key: &str) -> bool {
        let Some((section, rest)) = key.split_once('.') else { return false };
        // Said in our config, an include would be followed.
        if matches!(section, "include" | "includeif") {
            return false;
        }
        let named = rest.rsplit_once('.');
        let upstream = match (section, named) {
            ("branch", Some((_, name))) => matches!(name, "remote" | "merge" | "pushremote" | "rebase"),
            ("remote", Some((remote, name))) => remote != NO_REMOTE && name == "fetch",
            _ => false,
        };
        match self {
            Asks::Nothing => false,
            Asks::Upstreams => upstream,
            Asks::Remotes => upstream || (section == "remote" && named.is_some_and(|(remote, name)| remote != NO_REMOTE && matches!(name, "url" | "pushurl" | "prune" | "tagopt"))),
            // (Section and name are in lower case as git lists them.)
            Asks::Key(asked) => {
                let lower = |key: &str| match (key.find('.'), key.rfind('.')) {
                    (Some(first), Some(last)) => format!("{}{}{}", key[..first].to_ascii_lowercase(), &key[first..last], key[last..].to_ascii_lowercase()),
                    _ => key.to_owned(),
                };
                lower(asked) == key
            }
        }
    }
}

/// `key = value` as a config file says it; none when it cannot, or with a
/// character in it that no name or address has. git would keep a line break
/// within its quotes, but what git runs reads its config too: Git LFS, to
/// 3.8.0, takes each line of a value for a setting (CVE-2026-105802), and
/// what is in our config for the member's word.
fn written(key: &str, value: &str) -> Option<String> {
    let (section, rest) = key.split_once('.')?;
    let (named, name) = rest.rsplit_once('.').map_or((None, rest), |(named, name)| (Some(named), name));
    let plain = |word: &str| !word.is_empty() && word.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    if !plain(section) || !plain(name) || named.unwrap_or_default().chars().chain(value.chars()).any(char::is_control) {
        return None;
    }
    let escaped = |text: &str| text.replace('\\', "\\\\").replace('"', "\\\"");
    let named = named.map(|named| format!(" \"{}\"", escaped(named))).unwrap_or_default();
    Some(format!("[{section}{named}]\n\t{name} = \"{}\"\n", escaped(value)))
}

/// git's `config` run on one file by itself, from our own folder `at` and in
/// no repository.
fn config_command(git: &Path, at: &Path) -> Command {
    let mut command = Command::new(git);
    quiet(&mut command);
    give(&mut command, &scrubbed());
    command.arg("config").current_dir(at).env("GIT_CEILING_DIRECTORIES", plain(at.parent().unwrap_or(at)));
    command.env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_PAGER", "cat").env("GIT_TERMINAL_PROMPT", "0");
    command
}

type Settings = Vec<(String, Option<String>)>;

/// The settings a config file holds (`key`, `value`), its includes left
/// unread. git parses it, given its bytes: it opens nothing itself.
fn settings(git: &Path, at: &Path, file: &Path) -> Result<Settings, String> {
    settings_of(git, at, file, small_file(file, CONFIG_MOST))
}

/// [`settings`] of the file `name` in a folder held open: never another
/// repository's, where a link put in that folder's place leads.
fn settings_in(git: &Path, at: &Path, folder: &Folder, name: &str) -> Result<Settings, String> {
    settings_of(git, at, &folder.path().join(name), folder.read(OsStr::new(name), CONFIG_MOST))
}

/// The settings in `read`, the bytes of `file`.
fn settings_of(git: &Path, at: &Path, file: &Path, read: std::io::Result<Vec<u8>>) -> Result<Settings, String> {
    let said = |e: &dyn std::fmt::Display| format!("the repository's config could not be read ({}): {e}", file.display());
    let bytes = match read {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(said(&e)),
    };
    let mut command = config_command(git, at);
    command.args(["--file", "-", "--no-includes", "--null", "--list"]);
    let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| said(&e))?;
    let mut stdin = child.stdin.take();
    let writer = std::thread::spawn(move || {
        if let Some(stdin) = stdin.as_mut() {
            let _ = stdin.write_all(&bytes);
        }
    });
    let out = child.wait_with_output().map_err(|e| said(&e))?;
    let _ = writer.join();
    if !out.status.success() {
        return Err(said(&String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(listed_settings(&out.stdout))
}

/// What `git config --null --list` lists.
fn listed_settings(listed: &[u8]) -> Settings {
    let entries = listed.split(|b| *b == 0).filter(|entry| !entry.is_empty());
    entries
        .map(|entry| {
            let entry = String::from_utf8_lossy(entry);
            match entry.split_once('\n') {
                Some((key, value)) => (key.to_owned(), Some(value.to_owned())),
                None => (entry.into_owned(), None),
            }
        })
        .collect()
}

/// The commands that read a repository's objects and refs alone, and are
/// told nothing by the member's own config.
const BY_NO_CONFIG: &[&str] = &["bundle", "cat-file", "for-each-ref", "merge-base", "rev-list", "rev-parse", "symbolic-ref", "worktree"];

/// The settings of the member's own config a run that is kept to a folder is
/// not told: it reaches no network, and any of these may hold a password or a
/// token.
const NOT_TOLD: [&str; 5] = ["http.", "url.", "credential.", "sendemail.", "imap."];

/// The commands that go to a remote, or say which there are. Those that are to
/// know them have them in our config ([`Asks::Remotes`]); none is told of them
/// otherwise ([`told_addresses`]): git takes the only remote there is for the
/// one that is meant, and would go to it unasked.
///
/// One that is missing here is told of them: look at this list again wherever
/// a caller comes to run another command, or a later git has another that goes
/// to a remote. (`pull` and `submodule` are refused before:
/// [`IN_SUBMODULES`].)
const TO_A_REMOTE: &[&str] = &["backfill", "fetch", "fetch-pack", "ls-remote", "maintenance", "push", "remote", "send-pack"];

/// The most remotes whose addresses git is told, and how long those may be in
/// all: a system starts no program with more than so much said to it.
const ADDRESSES_MOST: usize = 500;
const ADDRESSES_LONG: usize = 64 << 10;
/// How long one of them may be: Windows has no variable of more than 32,767
/// UTF-16 units, of which an address has no more than it has bytes.
const ADDRESS_LONG: usize = if cfg!(windows) { 32_000 } else { ADDRESSES_LONG };

/// The variables a setting is told git by, for each of [`ADDRESSES_MOST`].
static TOLD_BY: std::sync::LazyLock<Vec<(String, String)>> = std::sync::LazyLock::new(|| (0..ADDRESSES_MOST).map(|n| (format!("GIT_CONFIG_KEY_{n}"), format!("GIT_CONFIG_VALUE_{n}"))).collect());

/// What the remotes are named that [`told_addresses`] tells of: not as the
/// repository names them.
const TOLD_REMOTE: &str = "remote.pill-told-";

/// Where the remotes of a repository are, by all of its config: each once.
/// One with a line break is left out: what git runs may take each line of a
/// value for a setting ([`written`]). One with any other control character is
/// not, though no file of ours would have it: git goes by it all the same, and
/// what is to be ignored by it would not be.
fn addresses(read: &Settings, of_worktree: &Settings) -> std::collections::BTreeSet<String> {
    let of_remote = |key: &str| key.strip_prefix("remote.").is_some_and(|rest| rest.ends_with(".url"));
    let all = read.iter().chain(of_worktree).filter(|(key, _)| of_remote(key)).filter_map(|(_, value)| value.clone());
    all.filter(|at| !at.is_empty() && !at.contains(['\n', '\r'])).collect()
}

/// The variables that tell git `addresses`, for the member's own config to
/// include a file by them (`includeIf "hasconfig:remote.*.url:…"`): what they
/// have git ignore in the repositories of one remote may be named there alone.
/// Never in a file, as an address may hold a login. No other setting is told
/// so: this process's own are taken away ([`AMBIENT_VARS`]), and the count is
/// of these. Refused where there are too many, or they are too long: what is to
/// be ignored there could not be told.
fn told_addresses(addresses: &std::collections::BTreeSet<String>, common_dir: &Path) -> Result<Vec<(&'static str, Option<OsString>)>, String> {
    if addresses.len() > ADDRESSES_MOST || addresses.iter().map(String::len).sum::<usize>() > ADDRESSES_LONG || addresses.iter().any(|address| address.len() > ADDRESS_LONG) {
        return Err(unfit(common_dir, "has more remotes, or longer addresses, than git can be told of, by which your own git config includes a file"));
    }
    let mut env: Vec<(&'static str, Option<OsString>)> = Vec::new();
    for (n, (address, (key, value))) in addresses.iter().zip(TOLD_BY.iter()).enumerate() {
        env.extend([(key.as_str(), Some(format!("{TOLD_REMOTE}{n}.url").into())), (value.as_str(), Some(address.into()))]);
    }
    if !env.is_empty() {
        env.push(("GIT_CONFIG_COUNT", Some(addresses.len().to_string().into())));
    }
    Ok(env)
}

/// The member's own config (the system's too) in one file's words, for a git
/// that may not read where theirs is, nor what it includes: that may be
/// anywhere. `outer` is ours, `own` the common folder in it, in which there is
/// no config yet.
///
/// git lists it, for the repository whose `git_dir` is held open, as an
/// `[includeIf]` may ask which folder that is (`gitdir:`) or which branch is
/// checked out (`onbranch:`). git goes to `HEAD` for the last by its path,
/// which may lead to another repository's by then. So where any is there, git
/// is asked again in a repository of ours that has this one's `HEAD`, read in
/// the folder held open, and that answer is taken: `gitdir:` is of none then.
/// So it is where the first ended badly, or another folder is in this one's
/// place by the time it has: that answer may be of another repository's folder,
/// and what git said of it is not told.
///
/// Where one asks for a remote's address (`hasconfig:`), git is asked again
/// with those the repository has, `addresses`: what it then includes is told,
/// and not the addresses.
fn member_config(git: &Path, listing: &Listing, git_dir: &Folder, outer: &Path, own: &Path, addresses: &std::collections::BTreeSet<String>, common_dir: &Path) -> Result<String, String> {
    let said = |e: &dyn std::fmt::Display| format!("your own git config could not be read: {e}");
    // (Within: what a git that ended badly said.)
    let list_told = |git_dir: &Path, common: Option<&Path>, told: &[(&'static str, Option<OsString>)]| -> Result<Result<Settings, String>, String> {
        let mut command = Command::new(git);
        quiet(&mut command);
        give(&mut command, &scrubbed());
        command.args(["config", "--includes", "--null", "--list"]).current_dir(outer).env("GIT_DIR", plain(git_dir)).env("GIT_TERMINAL_PROMPT", "0");
        if let Some(common) = common {
            command.env("GIT_COMMON_DIR", plain(common));
        }
        give(&mut command, told);
        // (`HEAD` may be a pipe by now, waited on for ever.)
        let out = listing.ended(&mut command).map_err(|e| said(&e))?;
        if !out.status.success() {
            return Ok(Err(said(&String::from_utf8_lossy(&out.stderr).trim())));
        }
        Ok(Ok(listed_settings(&out.stdout)))
    };
    // (Each is listed whether or not it holds.)
    let asks = |listed: &Settings, condition: &str| listed.iter().any(|(key, _)| key.strip_prefix("includeif.").is_some_and(|asked| asked.starts_with(condition)));
    let by_branch = |listed: &Settings| asks(listed, "onbranch:");
    // `listed`, or what is listed with the addresses where it asks for one.
    let by_remote = |listed: Settings, git_dir: &Path, common: Option<&Path>| {
        if addresses.is_empty() || !asks(&listed, "hasconfig:") {
            return Ok(Ok(listed));
        }
        list_told(git_dir, common, &told_addresses(addresses, common_dir)?)
    };
    let head = match git_dir.read(OsStr::new("HEAD"), 64 << 10) {
        Ok(head) => head,
        // An old `HEAD`, a link to its branch: said to be on none.
        Err(_) if git_dir.kind(OsStr::new("HEAD")).is_ok_and(|kind| kind == Kind::Link) => b"ref: refs/none\n".to_vec(),
        Err(e) => return Err(not_told(&git_dir.path().join("HEAD"), &e)),
    };
    // (What a remote's address includes may itself ask for the branch.)
    let by_path = match list_told(git_dir.path(), Some(own), &[])? {
        Ok(listed) if !by_branch(&listed) => by_remote(listed, git_dir.path(), Some(own))?.ok().filter(|listed| !by_branch(listed)),
        _ => None,
    };
    let listed = if let Some(listed) = by_path.filter(|_| in_place(git_dir).is_ok()) {
        listed
    } else {
        let ours = outer.join("told");
        let made = ["objects", "refs"].iter().try_for_each(|name| std::fs::create_dir_all(ours.join(name))).and_then(|()| std::fs::write(ours.join("HEAD"), head));
        made.map_err(|e| said(&e))?;
        by_remote(list_told(&ours, None, &[])??, &ours, None)??
    };
    let attributes = member_attributes(git, listing, &listed, outer, member_folder())?;
    let told = |key: &str| !key.starts_with("include.") && !key.starts_with("includeif.") && !key.starts_with(TOLD_REMOTE) && key != "core.attributesfile" && !NOT_TOLD.iter().any(|section| key.starts_with(section));
    let mut text: String = listed.iter().filter(|(key, _)| told(key)).filter_map(|(key, value)| written(key, value.as_deref().unwrap_or("true"))).collect();
    // (What is ignored is not asked for, by a run that only reads. A checkout
    // writes over no file for the member's word that it is ignored.)
    for (key, at) in [("core.attributesFile", attributes.to_string_lossy()), ("core.excludesFile", "/dev/null".into())] {
        text.push_str(&written(key, &at).unwrap_or_default());
    }
    Ok(text)
}

/// Where git looks for the member's own files when none is named.
fn member_folder() -> Option<PathBuf> {
    let named = |var: &str| std::env::var_os(var).filter(|at| !at.is_empty()).map(PathBuf::from);
    named("XDG_CONFIG_HOME").or_else(|| named("HOME").map(|home| home.join(".config"))).map(|at| at.join("git"))
}

/// The member's own attributes (which files a filter is for), copied to
/// `outer` for a git that may not read them where they are: the file their
/// config (`listed`) names, else the one in `folder`. Where the copy is;
/// `/dev/null` where there is none. One named by no full path is of the
/// working tree, and left for git to read there.
fn member_attributes(git: &Path, listing: &Listing, listed: &Settings, outer: &Path, folder: Option<PathBuf>) -> Result<PathBuf, String> {
    // git's own limit, past which it reads none.
    const MOST: u64 = 100 << 20;
    let failed = |e: &dyn std::fmt::Display| format!("your own git attributes could not be read: {e}");
    let from = match setting(listed, "core.attributesfile") {
        None => folder.map(|folder| folder.join("attributes")),
        Some(named) => {
            // (`~/`, say, as git takes it.)
            let file = outer.join("attributes-named");
            std::fs::write(&file, written("core.attributesFile", named).unwrap_or_default()).map_err(|e| failed(&e))?;
            let mut command = config_command(git, outer);
            command.arg("--file").arg(plain(&file)).args(["--path", "--get", "core.attributesFile"]);
            let out = listing.ended(&mut command).map_err(|e| failed(&e))?;
            Some(path_in(&out.stdout, Path::new(""))).filter(|at| !at.as_os_str().is_empty())
        }
    };
    if let Some(from) = from {
        if !from.is_absolute() {
            return Ok(from);
        }
        // (Never a pipe, or a device.)
        if std::fs::metadata(&from).is_ok_and(|meta| meta.is_file() && meta.len() <= MOST) {
            if let Ok(bytes) = std::fs::read(&from) {
                let copy = outer.join("attributes");
                std::fs::write(&copy, bytes).map_err(|e| failed(&e))?;
                return Ok(plain(&copy));
            }
        }
    }
    Ok(PathBuf::from("/dev/null"))
}

/// The last value of `key`, as git takes it.
fn setting<'a>(read: &'a [(String, Option<String>)], key: &str) -> Option<&'a str> {
    read.iter().rev().find(|(named, _)| named == key).map(|(_, value)| value.as_deref().unwrap_or("true"))
}

/// Whether a setting is on, as git reads it: by a word, or by any number but
/// zero. (What is neither ends git: on, here.)
fn is_true(value: Option<&str>) -> bool {
    value.is_some_and(|value| !is_off(value) && !is_zero(value))
}

/// Whether `value` is a word (or `0`) that turns a setting off.
fn is_off(value: &str) -> bool {
    matches!(value.to_ascii_lowercase().as_str(), "false" | "no" | "off" | "0" | "")
}

/// Whether `value` is a zero as git reads a number (`00`, `-0`, `0x0`, `0k`):
/// by C's `strtoimax` in whichever base it is written, then a unit. (`0b0` is
/// one by a newer C library; by another git ends at it.)
fn is_zero(value: &str) -> bool {
    let number = value.trim_start_matches([' ', '\t', '\n', '\x0b', '\x0c', '\r']);
    let number = number.strip_prefix(['+', '-']).unwrap_or(number);
    let number = number.strip_suffix(['k', 'K', 'm', 'M', 'g', 'G']).unwrap_or(number);
    let digits = ["0x", "0X", "0b", "0B"].iter().find_map(|base| number.strip_prefix(base)).unwrap_or(number);
    !digits.is_empty() && digits.bytes().all(|b| b == b'0')
}

/// The config git is given in the repository's stead.
fn own_config(read: &[(String, Option<String>)], of_worktree: &[(String, Option<String>)], bare: bool, asks: Asks<'_>, own: &Path) -> String {
    let mut kept: Vec<(&str, &str, String)> = Vec::new();
    let sparse = of_worktree.iter().filter(|(key, _)| key.starts_with("core.sparse") || key == "index.sparse");
    for (key, value) in read.iter().chain(sparse) {
        if let Some(entry) = carried(key, value.as_deref()) {
            // The last one said wins.
            kept.retain(|(section, name, _)| (*section, *name) != (entry.0, entry.1));
            kept.push(entry);
        }
    }
    // A partial clone's missing objects are not a broken repository. Named
    // as one that promised them, though none can be asked: its remote is
    // nowhere.
    let partial = read.iter().any(|(key, _)| key == "extensions.partialclone" || (key.starts_with("remote.") && key.ends_with(".promisor")));
    let version = u8::from(partial || kept.iter().any(|(section, ..)| *section == "extensions"));
    let mut text = format!("[core]\n\trepositoryformatversion = {version}\n\tbare = {bare}\n");
    for (section, name, value) in &kept {
        text.push_str(&format!("[{section}]\n\t{name} = {value}\n"));
    }
    for (key, value) in read.iter().filter(|(key, _)| asks.of(key)) {
        text.push_str(&written(key, value.as_deref().unwrap_or("true")).unwrap_or_default());
    }
    text.push_str(FIXED);
    // A folder that is not there, on any system, nor can be made (what it
    // would be in is a file: Git LFS puts its hooks in one it can make).
    text.push_str(&written("core.hooksPath", &plain(&own.join("config").join("none")).to_string_lossy()).unwrap_or_default());
    if partial {
        text.push_str(&format!("[extensions]\n\tpartialclone = {NO_REMOTE}\n[remote \"{NO_REMOTE}\"]\n\turl = file:///dev/null/none\n\tpromisor = true\n"));
    }
    text
}

/// Variables of this process's own that name a program git runs, or give it a
/// setting over any config file (ours, [`FIXED`], too), or say where its
/// objects are: taken away from every run made here, `init` and `clone` too.
/// (A caller that means one, an askpass of its own say, sets it after
/// [`Held::env`].) Which files the member's own config is in
/// (`GIT_CONFIG_GLOBAL`, `GIT_CONFIG_SYSTEM`) is left: that config applies.
pub const AMBIENT_VARS: &[&str] = &[
    "GIT_SSH",
    "GIT_SSH_COMMAND",
    "GIT_SSH_VARIANT",
    "GIT_PROXY_COMMAND",
    "GIT_ASKPASS",
    "SSH_ASKPASS",
    "SSH_ASKPASS_REQUIRE",
    "GIT_EXTERNAL_DIFF",
    "GIT_EDITOR",
    "GIT_SEQUENCE_EDITOR",
    "GIT_PAGER",
    "GIT_EXEC_PATH",
    "GIT_TEMPLATE_DIR",
    "GIT_CONFIG",
    "GIT_CONFIG_PARAMETERS",
    // (With no count, no `GIT_CONFIG_KEY_<n>` is read.)
    "GIT_CONFIG_COUNT",
    "GIT_ALLOW_PROTOCOL",
    "GIT_PROTOCOL_FROM_USER",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_SHALLOW_FILE",
    "GIT_GRAFT_FILE",
];

/// [`AMBIENT_VARS`] and [`REPOSITORY_VARS`], each taken away, and a `PATH` and
/// loader variables with no empty or relative entry ([`search_path`],
/// [`loader_vars`]).
fn scrubbed() -> Vec<(&'static str, Option<OsString>)> {
    AMBIENT_VARS.iter().chain(REPOSITORY_VARS).map(|var| (*var, None)).chain([("PATH", Some(search_path()))]).chain(loader_vars()).collect()
}

/// Sets each of `env` for `command`, or takes it away where it has no value.
fn give(command: &mut Command, env: &[(&'static str, Option<OsString>)]) {
    for (var, value) in env {
        match value {
            Some(value) => command.env(var, value),
            None => command.env_remove(var),
        };
    }
}

/// What says which repository git is in, and where its refs are: never the
/// caller's own.
const REPOSITORY_VARS: &[&str] = &["GIT_DIR", "GIT_WORK_TREE", "GIT_COMMON_DIR", "GIT_INDEX_FILE", "GIT_NAMESPACE", "GIT_PREFIX", "GIT_REFERENCE_BACKEND"];

#[cfg(windows)]
fn quiet(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    command.creation_flags(0x0800_0000);
}
#[cfg(not(windows))]
fn quiet(_command: &mut Command) {}

/// A path as other programs take it: without the `\\\\?\\` Windows puts before
/// one it resolved, which git does not read.
#[cfg(windows)]
fn plain(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(share) = text.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{share}"));
    }
    text.strip_prefix(r"\\?\").map_or_else(|| path.to_path_buf(), PathBuf::from)
}
#[cfg(not(windows))]
fn plain(path: &Path) -> PathBuf {
    path.to_path_buf()
}

/// A name no one else can tell beforehand.
fn unguessed() -> String {
    use std::hash::{BuildHasher, Hasher};
    let word = || std::collections::hash_map::RandomState::new().build_hasher().finish();
    format!("{:016x}{:016x}", word(), word())
}

/// A folder of our own, gone with its guard.
#[derive(Debug)]
struct Private(PathBuf);

impl Private {
    fn make() -> Result<Private, String> {
        let base = std::env::temp_dir();
        let base = base.canonicalize().map_err(|e| format!("{}: {e}", base.display()))?;
        let at = base.join(format!("pill-git-{}", unguessed()));
        private_folder(&at)?;
        Ok(Private(at))
    }
}

/// Makes the folder `at` anew, never one already there, for this user alone.
fn private_folder(at: &Path) -> Result<(), String> {
    #[cfg(unix)]
    let builder = {
        use std::os::unix::fs::DirBuilderExt;
        let mut builder = std::fs::DirBuilder::new();
        builder.mode(0o700);
        builder
    };
    #[cfg(not(unix))]
    let builder = std::fs::DirBuilder::new();
    builder.create(at).map_err(|e| format!("{}: {e}", at.display()))
}

impl Drop for Private {
    fn drop(&mut self) {
        // The links go, never what they lead to.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The longest git is waited for to list what one run is asked for, however
/// many times it is asked ([`Listing`]): it reads any `.gitignore`, and waits on
/// a pipe by that name for ever. So long, too, a repository may take to be
/// found and looked through, and so long those in its working tree.
const LISTED_WAIT: Duration = Duration::from_secs(if cfg!(test) { 5 } else { 30 });

/// The most a git that lists files may write to be read here: more than the
/// names of [`ENTRIES_MOST`] files.
const LISTED_MOST: u64 = 256 << 20;

/// How long git may still take to list what one run is asked for. How many
/// times it is asked is up to whoever wrote the repository (a commit for each
/// remote that has a branch), so it is given [`LISTED_WAIT`] in all. (No
/// `Cell`: a [`Held`] may be shared between threads.)
#[derive(Debug)]
struct Listing(Mutex<Duration>);

impl Listing {
    fn new() -> Listing {
        Listing(Mutex::new(LISTED_WAIT))
    }

    /// [`ended_within`] what is left, which is then less by what it took. Not
    /// even started where nothing is.
    fn ended(&self, command: &mut Command) -> std::io::Result<Output> {
        let late = || std::io::Error::new(std::io::ErrorKind::TimedOut, format!("git did not end in {} s in all", LISTED_WAIT.as_secs()));
        let mut left = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if left.is_zero() {
            return Err(late());
        }
        let from = Instant::now();
        let ended = ended_within(command, *left, LISTED_MOST);
        *left = left.saturating_sub(from.elapsed());
        ended.map_err(|e| if e.kind() == std::io::ErrorKind::TimedOut { late() } else { e })
    }
}

/// What `command` wrote, once it ended. One that has not within `wait`, or
/// that writes more than `most` bytes to either pipe, is killed, with what it
/// started, and waited on: an error.
fn ended_within(command: &mut Command, wait: Duration, most: u64) -> std::io::Result<Output> {
    let until = Instant::now() + wait;
    // (A group of its own, so that what it started is ended with it.)
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(command, 0);
    let mut child = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    type Reads = (std::sync::mpsc::Receiver<std::io::Result<Vec<u8>>>, std::thread::JoinHandle<()>);
    fn read(pipe: Option<impl Read + Send + 'static>, most: u64) -> Reads {
        let (tx, rx) = std::sync::mpsc::channel();
        let reader = std::thread::spawn(move || {
            let _ = tx.send(pipe.map_or(Ok(Vec::new()), |pipe| read_all(pipe, most)));
        });
        (rx, reader)
    }
    let ((out, out_reader), (err, err_reader)) = (read(child.stdout.take(), most), read(child.stderr.take(), most));
    let left = || until.saturating_duration_since(Instant::now());
    let ended = (|| {
        let late = || std::io::Error::new(std::io::ErrorKind::TimedOut, format!("git did not end in {} s", wait.as_secs()));
        let stdout = out.recv_timeout(left()).map_err(|_| late())??;
        let stderr = err.recv_timeout(left()).map_err(|_| late())??;
        loop {
            if let Some(status) = child.try_wait()? {
                return Ok(Output { status, stdout, stderr });
            }
            if left().is_zero() {
                return Err(late());
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    })();
    if ended.is_err() {
        // (Not waited on yet: its number is no other's.)
        #[cfg(unix)]
        if let Some(group) = i32::try_from(child.id()).ok().filter(|group| *group > 0) {
            // SAFETY: a signal sent by number; no memory of ours is read.
            unsafe { libc::kill(-group, libc::SIGKILL) };
        }
        let _ = child.kill();
        let _ = child.wait();
    }
    // Each reader ends with its pipe. (One that something no longer in the
    // group holds open is left to it: never waited on for long.)
    let until = Instant::now() + Duration::from_secs(1);
    for reader in [out_reader, err_reader] {
        while !reader.is_finished() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(1));
        }
        if reader.is_finished() {
            let _ = reader.join();
        }
    }
    ended
}

/// Folders of a repository's common folder that hold only data.
const DIRS: &[&str] = &["objects", "refs", "logs", "info", "worktrees", "lfs"];
/// Files of it that do, which git may write anew.
const FILES: &[&str] = &["packed-refs", "shallow"];

#[cfg(unix)]
fn link(to: &Path, at: &Path, _dir: bool) -> std::io::Result<()> {
    std::os::unix::fs::symlink(to, at)
}

/// Links need a right most Windows accounts lack: a junction for a folder,
/// a copy for a file ([`Confined::settle`] brings a changed one back).
#[cfg(windows)]
fn link(to: &Path, at: &Path, dir: bool) -> std::io::Result<()> {
    if dir {
        return junction(to, at);
    }
    match small_file(to, COPIED_MOST) {
        Ok(bytes) => std::fs::write(at, bytes),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

/// The most of a file that is copied (a repository's `packed-refs`).
#[cfg(windows)]
const COPIED_MOST: u64 = 256 << 20;

/// A junction at `at` to the folder `to`, made by the system itself: a path is
/// never a word of a command line, whose `&` or `%` would be read.
#[cfg(windows)]
fn junction(to: &Path, at: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    const FSCTL_SET_REPARSE_POINT: u32 = 0x0009_00A4;
    #[link(name = "kernel32")]
    extern "system" {
        fn DeviceIoControl(device: *mut core::ffi::c_void, code: u32, input: *const core::ffi::c_void, input_len: u32, output: *mut core::ffi::c_void, output_len: u32, returned: *mut u32, overlapped: *mut core::ffi::c_void) -> i32;
    }
    let target: Vec<u16> = plain(to).as_os_str().encode_wide().collect();
    let point = mount_point(&target).ok_or_else(|| std::io::Error::other("a junction leads to a folder of this machine's own drives alone"))?;
    std::fs::create_dir(at)?;
    let made = (|| {
        let folder = std::fs::OpenOptions::new().write(true).custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT).open(at)?;
        let mut returned = 0u32;
        // SAFETY: `folder` is open across the call; `point` is read for its
        // own length; nothing is asked back, and the call is not overlapped.
        let done = unsafe { DeviceIoControl(folder.as_raw_handle().cast(), FSCTL_SET_REPARSE_POINT, point.as_ptr().cast(), point.len() as u32, std::ptr::null_mut(), 0, &mut returned, std::ptr::null_mut()) };
        if done == 0 { Err(std::io::Error::last_os_error()) } else { Ok(()) }
    })();
    if made.is_err() {
        let _ = std::fs::remove_dir(at);
    }
    made
}

/// What a junction to `target` (`C:\\…`, in UTF-16) holds: a
/// `REPARSE_DATA_BUFFER` of a mount point. None for any other path, or one
/// too long for it.
#[cfg(any(windows, test))]
fn mount_point(target: &[u16]) -> Option<Vec<u8>> {
    const MOUNT_POINT: u32 = 0xA000_0003;
    let ascii = |at: usize, is: fn(&u8) -> bool| target.get(at).and_then(|unit| u8::try_from(*unit).ok()).is_some_and(|b| is(&b));
    if !(ascii(0, u8::is_ascii_alphabetic) && ascii(1, |b| *b == b':') && ascii(2, |b| *b == b'\\')) || target.contains(&0) {
        return None;
    }
    let real: Vec<u16> = r"\??\".encode_utf16().chain(target.iter().copied()).collect();
    let (real_len, shown_len) = (real.len() * 2, target.len() * 2);
    // The four lengths, then each name and its NUL.
    let data = 8 + real_len + 2 + shown_len + 2;
    // MAXIMUM_REPARSE_DATA_BUFFER_SIZE.
    if 8 + data > 16 * 1024 {
        return None;
    }
    let mut out = MOUNT_POINT.to_le_bytes().to_vec();
    for number in [data, 0, 0, real_len, real_len + 2, shown_len] {
        out.extend((number as u16).to_le_bytes());
    }
    for unit in real.iter().chain(&[0]).chain(target).chain(&[0]) {
        out.extend(unit.to_le_bytes());
    }
    Some(out)
}

/// How a caller has the system keep a git to its folders: the git at a path,
/// to be given its arguments, that reads in the first folders and the second
/// alone, beside what it needs of the system's, and writes in the second. They
/// may be closed before it is started.
pub type Wall<'a> = dyn Fn(&Path, &[&Folder], &[&Folder]) -> Result<Command, String> + 'a;

/// What the gits are run by that look for other repositories in a working tree
/// ([`Confined::asked`]).
struct By<'a> {
    /// The caller's own variables.
    env: &'a [(OsString, OsString)],
    /// Where the run is kept to a folder, and its caller says how: the folders
    /// they read in, those of the run, and ours, the one they write in.
    kept: Option<(&'a Wall<'a>, &'a [Folder], Folder)>,
}

/// One run of git in a repository whose config is not read.
#[derive(Debug)]
struct Confined {
    git: PathBuf,
    repo: Repo,
    /// Gone last. Named so that git tells a main worktree from it: it is the
    /// `.git` of the folder it is in.
    outer: Private,
    own: PathBuf,
    /// The files that are copies, not links (Windows), as they were.
    copied: Vec<(&'static str, Option<Vec<u8>>)>,
    /// Our config as it was given, for what git changed in it.
    config: String,
    /// Where a worktree is to be made.
    adds: Option<PathBuf>,
    /// It only reads.
    reading: bool,
    /// It is kept to a folder: the member's own config is the file `.gitconfig`
    /// in `outer`.
    kept: bool,
    /// Where its remotes are, as git is told it ([`told_addresses`]): empty
    /// where the member's own config does not ask.
    told: Vec<(&'static str, Option<OsString>)>,
    /// What is left of git's time to list, before it is run.
    listing: Listing,
    /// The repository's common folder, held open since it was found: what is
    /// brought there once git has ended goes there, not where a link put in
    /// its place leads.
    common: Folder,
    /// Its git folder, as well.
    git_dir: Folder,
    /// And its working tree, where it has one: what is in it is looked at
    /// there ([`Confined::nested_at`]).
    work_tree: Option<Folder>,
}

impl Confined {
    /// For a run in `dir`, by the git at `git` (which reads the settings
    /// that are carried over). None when it is in no repository.
    fn open(git: &Path, dir: &Path, asks: Asks<'_>, adds: Option<PathBuf>, keep: Option<Keep<'_>>, command: &str) -> Result<Option<Confined>, String> {
        let within = keep.map(|keep| keep.within);
        // (For the look for it and the one through it together.)
        let until = Instant::now() + LISTED_WAIT;
        let Some(repo) = found_in(dir, within, Above::until(until))? else { return Ok(None) };
        kept_within(&repo, within)?;
        let reading = keep.is_some_and(|keep| keep.reading);
        let common = Folder::open(&repo.common_dir).map_err(|e| not_told(&repo.common_dir, &e))?;
        let linked = repo.git_dir != repo.common_dir;
        let git_dir = if linked { Folder::open(&repo.git_dir) } else { common.try_clone() }.map_err(|e| not_told(&repo.git_dir, &e))?;
        let work_tree = repo.work_tree.as_deref().map(|at| Folder::open(at).map_err(|e| not_told(at, &e))).transpose()?;
        contained(&repo, &common, &git_dir, until, keep.is_some() && !reading)?;
        let outer = Private::make()?;
        let own = outer.0.join(".git");
        std::fs::create_dir(&own).map_err(|e| format!("{}: {e}", own.display()))?;
        // Somewhere whoever writes the repository could reach: the config
        // would be theirs again.
        if own.starts_with(repo.work_tree.as_deref().unwrap_or(&repo.git_dir)) || own.starts_with(&repo.common_dir) {
            return Err(format!("git is not run in {}: this machine's temporary folder is inside it", dir.display()));
        }
        // (By the folder held open: what it says, `origin`'s address say, is
        // passed on.)
        let read = settings_in(git, &outer.0, &common, "config")?;
        if let Some(kept) = setting(&read, "extensions.refstorage").filter(|kept| *kept != "files") {
            return Err(refs_elsewhere(&repo.common_dir, kept));
        }
        let of_worktree = if is_true(setting(&read, "extensions.worktreeconfig")) { settings_in(git, &outer.0, &git_dir, "config.worktree")? } else { Vec::new() };
        // Its word on where its working tree is may be any folder of this
        // machine. (A linked worktree's is never asked, by git either.) As git
        // reads them, its worktree's own config is over the common one: git
        // moves it there once a submodule has a sparse checkout.
        if let (Some(work_tree), false) = (&repo.work_tree, linked) {
            let said = setting(&of_worktree, "core.worktree").or_else(|| setting(&read, "core.worktree")).map(|said| repo.git_dir.join(said));
            let is_own = said.as_ref().map(|said| said.canonicalize().is_ok_and(|said| said == *work_tree));
            if is_own == Some(false) || (is_own.is_none() && !repo.git_dir.starts_with(work_tree)) {
                let said = said.map_or_else(|| "nowhere".to_owned(), |said| said.display().to_string());
                return Err(format!("{} says its working tree is elsewhere ({said})", work_tree.display()));
            }
        }
        let failed = |name: &str, e: std::io::Error| format!("git's own folder could not be made ({name}): {e}");
        let bare = repo.work_tree.is_none() || (linked && is_true(setting(&read, "core.bare")));
        let mut config = own_config(&read, &of_worktree, bare, asks, &own);
        // Git LFS makes its folders in the common folder, though it is to
        // leave every file a pointer, and a checkout that is kept to a folder
        // may not write there ([`Confined::writes`]), nor may a `status` (which
        // has it clean files) or any run that only reads. Nothing it keeps in
        // ours is missed: an `add`, whose content it is to keep, is not told so.
        if reading || (keep.is_some() && ["checkout", "status"].contains(&command)) {
            config.push_str(&written("lfs.storage", &plain(&outer.0.join("lfs")).to_string_lossy()).unwrap_or_default());
        }
        if adds.is_some() {
            let worktrees = OsStr::new("worktrees");
            let made = match common.make(worktrees) {
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => common.inner(worktrees),
                made => made,
            };
            made.map_err(|e| failed("worktrees", e))?;
        }
        for name in DIRS {
            if common.kind(OsStr::new(name)).is_ok_and(|kind| kind == Kind::Folder) {
                link(&repo.common_dir.join(name), &own.join(name), true).map_err(|e| failed(name, e))?;
            }
        }
        for name in ["HEAD"].iter().chain(FILES) {
            link(&repo.common_dir.join(name), &own.join(name), false).map_err(|e| failed(name, e))?;
        }
        let addresses = addresses(&read, &of_worktree);
        let listing = Listing::new();
        // (A `worktree add` reads files by the member's config: the others that
        // read objects and refs alone do not.)
        let by_no_config = BY_NO_CONFIG.contains(&command) && (reading || command != "worktree");
        if keep.is_some() {
            let member = if by_no_config { String::new() } else { member_config(git, &listing, &git_dir, &outer.0, &own, &addresses, &repo.common_dir)? };
            std::fs::write(outer.0.join(".gitconfig"), member).map_err(|e| failed(".gitconfig", e))?;
        }
        std::fs::write(own.join("config"), &config).map_err(|e| failed("config", e))?;
        let copied = if cfg!(windows) { FILES.iter().map(|name| (*name, std::fs::read(own.join(name)).ok())).collect() } else { Vec::new() };
        let mut confined = Confined { git: git.to_path_buf(), repo, outer, own, copied, config, adds, reading, kept: keep.is_some(), told: Vec::new(), listing, common, git_dir, work_tree };
        // (A run that is kept to a folder has it in the member's config it is
        // given.)
        let asks_none = confined.kept || TO_A_REMOTE.contains(&command) || by_no_config;
        if !asks_none && !addresses.is_empty() && confined.includes_by_remote()? {
            confined.told = told_addresses(&addresses, &confined.repo.common_dir)?;
        }
        Ok(Some(confined))
    }

    /// Whether the member's own config includes a file by where a repository's
    /// remotes are, whether or not that holds. Asked of git, in this
    /// repository: it may say so in a file that is itself included, by which
    /// folder this is say. Yes as well where git cannot read that config: it
    /// says so itself as it is run.
    fn includes_by_remote(&self) -> Result<bool, String> {
        let mut command = Command::new(&self.git);
        quiet(&mut command);
        give(&mut command, &self.env());
        command.args(["config", "--name-only", "--get-regexp", r"^includeif\.hasconfig:"]).current_dir(&self.outer.0);
        let out = self.listing.ended(&mut command).map_err(|e| format!("your own git config could not be read: {e}"))?;
        // (git ends so where it finds none.)
        Ok(out.status.code() != Some(1))
    }

    /// Refuses a repository in this one's working tree whose refs git may open
    /// as `looks` says, and that is not whole in itself: git goes by that
    /// one's own config, `commondir` and links, and by its `.git` wherever it
    /// leads.
    fn nested(&self, looks: &Looks, by: &By<'_>) -> Result<(), String> {
        let (Some(held), true) = (&self.work_tree, *looks != Looks::Nowhere) else { return Ok(()) };
        let top = held.path();
        let index = self.listed(top, &["ls-files", "-z", "--cached"], by)?;
        let mut tracked: Vec<&[u8]> = names_in(&index).collect();
        tracked.sort_unstable();
        tracked.dedup();
        let mut walk = Walk::new(held, Instant::now() + LISTED_WAIT);
        tracked.iter().try_for_each(|path| self.nested_at(&mut walk, path))?;
        // Of a commit, only what the index does not track is left to look at:
        // little, but where a tree is written to have no end of paths, by
        // folders that are each the same few objects. (One listing is kept at
        // a time, and no path of it on its own.)
        let mut left = ENTRIES_MOST;
        for commit in walk.beside(|| self.commits(top, looks, by))? {
            let listed = walk.beside(|| self.listed(top, &["ls-tree", "-r", "-z", "--full-tree", "--name-only", &commit], by))?;
            #[cfg(test)]
            tests::met(Path::new(&commit), true);
            let until = walk.until;
            // (Told before any is looked at: that takes far longer.)
            each_but(&tracked, &listed, until, top, |_| {
                left = left.checked_sub(1).ok_or_else(|| not_told(top, &format!("what it goes to has more than {ENTRIES_MOST} files that are not in the index")))?;
                Ok(())
            })?;
            each_but(&tracked, &listed, until, top, |path| self.nested_at(&mut walk, path))?;
        }
        let others: &[&str] = match looks {
            Looks::Everywhere { ignored: true } | Looks::Moves { .. } => &["ls-files", "-z", "--others"],
            Looks::Everywhere { ignored: false } => &["ls-files", "-z", "--others", "--exclude-standard"],
            Looks::Named(paths) => {
                // (All in a folder is added with it, unnamed.)
                if let Some(folder) = paths.split(|b| *b == 0).map(|path| top.join(path_of(path))).find(|at| at != top && at.symlink_metadata().is_ok_and(|meta| meta.is_dir())) {
                    return Err(format!("{} is a folder, not a file to be added, so {REFUSED}", folder.display()));
                }
                return names_in(paths).try_for_each(|path| self.nested_at(&mut walk, path));
            }
            Looks::Tracked | Looks::Source(_) | Looks::Nowhere => return Ok(()),
        };
        // (A repository among them is said by its folder, `at/`.)
        let listed = walk.beside(|| self.listed(top, others, by))?;
        let mut others = names_in(&listed).filter(|path| path.ends_with(b"/"));
        others.try_for_each(|path| self.nested_at(&mut walk, path))
    }

    /// The commits whose paths are looked at too, as `looks` says: those a
    /// command may have the working tree go to, or come from. For one that
    /// moves it ([`Looks::Moves`]) `HEAD`'s, and each a word names as git reads
    /// it. One that names none may be a file: git says so itself where it is
    /// neither. (A source, [`Looks::Source`], is never a file.)
    ///
    /// `branches`: as a `checkout` reads it. A branch goes before anything else
    /// of its name (a tag's commit is told first, and is not gone to). Where a
    /// word names nothing, git makes a branch by it of the one that a remote
    /// has, wherever the `fetch` of that remote says it is kept.
    fn commits(&self, top: &Path, looks: &Looks, by: &By<'_>) -> Result<std::collections::BTreeSet<String>, String> {
        let mut all = std::collections::BTreeSet::new();
        let (words, branches, moves) = match looks {
            Looks::Source(words) => (words, true, false),
            Looks::Moves { words, branches } => (words, *branches, true),
            _ => return Ok(all),
        };
        let mut names = |name: &str| -> Result<bool, String> {
            let out = self.asked(top, &["rev-parse", "--verify", "--quiet", name], by)?;
            match out.status.code() {
                Some(0) => Ok({
                    all.insert(String::from_utf8_lossy(&out.stdout).trim().to_owned());
                    true
                }),
                Some(1) => Ok(false),
                _ => Err(not_told(top, &format!("what {name:?} names there could not be told"))),
            }
        };
        if moves {
            names("HEAD")?;
        }
        for word in words {
            let mut named = names(word)?;
            // (The beginning of an id may be that of others too: a `reset`
            // takes the commit among them, or else the tree.)
            named |= names(&format!("{word}^{{commit}}"))? || (!named && names(&format!("{word}^{{tree}}"))?);
            // (No branch's name has any of these.)
            if branches && !word.contains([':', '^', '~', '?', '*', '[', '\\', ' ']) {
                let branch = format!("refs/heads/{word}");
                named |= names(&branch)?;
                if !named && moves {
                    for at in self.kept_by_remotes(top, &branch, by)? {
                        names(&at)?;
                    }
                }
            }
            if !named && !moves {
                return Err(unlisted(top, &format!("{word:?} names nothing there")));
            }
        }
        Ok(all)
    }

    /// Where the branch `branch` of each remote is kept ([`kept_at`]).
    fn kept_by_remotes(&self, top: &Path, branch: &str, by: &By<'_>) -> Result<std::collections::BTreeSet<String>, String> {
        let told = self.asked(top, &["config", "--null", "--get-regexp", r"^remote\..*\.fetch$"], by)?;
        // (git ends with 1 where it finds none.)
        if !matches!(told.status.code(), Some(0 | 1)) {
            return Err(not_told(top, &"where its remotes' branches are kept could not be told"));
        }
        let kept: std::collections::BTreeSet<String> = listed_settings(&told.stdout).iter().filter_map(|(_, spec)| kept_at(spec.as_deref()?, branch)).collect();
        if kept.len() > REMOTES_MOST {
            return Err(not_told(top, &format!("more than {REMOTES_MOST} remotes may have {branch:?}")));
        }
        Ok(kept)
    }

    /// What git lists at the working tree's top, by a command that opens no
    /// other repository's refs.
    /// Where the run is kept to a folder, what git said as it ended badly is
    /// not told: it may be of another repository, whose folder is there by then.
    fn listed(&self, top: &Path, args: &[&str], by: &By<'_>) -> Result<Vec<u8>, String> {
        let failed = |e: &dyn std::fmt::Display| unlisted(top, e);
        let out = self.asked(top, args, by)?;
        if !out.status.success() && self.kept {
            return Err(failed(&format!("git ended with {}", out.status)));
        }
        if !out.status.success() {
            return Err(failed(&String::from_utf8_lossy(&self.named(&out.stderr)).trim()));
        }
        Ok(out.stdout)
    }

    /// What git answers there, in what is left of its time ([`Listing`]). It
    /// goes there by paths, as the run itself will, and is kept to the same
    /// folders ([`By`]).
    fn asked(&self, top: &Path, args: &[&str], by: &By<'_>) -> Result<Output, String> {
        let mut command = match &by.kept {
            Some((wall, reads, writes)) => wall(&self.git, &reads.iter().collect::<Vec<_>>(), &[writes]).map_err(|e| unlisted(top, &e))?,
            None => Command::new(&self.git),
        };
        quiet(&mut command);
        give(&mut command, &self.env());
        command.env("GIT_OPTIONAL_LOCKS", "0").envs(by.env.iter().map(|(var, value)| (var, value)));
        self.listing.ended(command.args(args).current_dir(plain(top))).map_err(|e| unlisted(top, &e))
    }

    /// The repository whose `.git` is in the folder `path` of the working tree
    /// `walk` is in, if there is one. What git takes for one is not asked here
    /// ([`is_git_dir`] asks more than it does, as it finds `refs` and
    /// `objects` in the common folder it was given: ours). So there is none
    /// only where nothing is there ([`is_gone`]): anything else that cannot be
    /// told, git may tell otherwise, and is refused.
    ///
    /// git lists `path` by the working tree's own path, where another
    /// repository's may be by then. So it is gone to a part at a time from the
    /// folder held open, and never told: only what is found there is. Refused
    /// once `walk` has taken too long.
    fn nested_at(&self, walk: &mut Walk<'_>, path: &[u8]) -> Result<(), String> {
        in_time(walk.until, walk.top.path())?;
        let path = path_of(path);
        // (An index may be written with any name in it: git checks none.)
        if !path.components().all(|part| matches!(part, std::path::Component::Normal(_))) {
            return Err(not_told(walk.top.path(), &"a name listed as a file of it is out of it"));
        }
        self.nested_by(walk, &path, false)
    }

    /// [`Confined::nested_at`], by a path of names alone. `followed`: it is
    /// where one with a link on the way led, and is to have none.
    fn nested_by(&self, walk: &mut Walk<'_>, path: &Path, followed: bool) -> Result<(), String> {
        let open = |at: &Path| Folder::open(at).map_err(|e| not_told(at, &e));
        let (top, until) = (walk.top, walk.until);
        let mut parts = walk.back_to(path).iter().peekable();
        let at = loop {
            let at = walk.at();
            #[cfg(test)]
            tests::met(at.path(), false);
            // (For each: a path may be of any number of folders.)
            in_time(until, top.path())?;
            let Some(part) = parts.next() else { break again(at)? };
            match at.kind(part) {
                Ok(Kind::Folder) => {
                    let inner = at.inner(part).map_err(|e| not_told(&at.path().join(part), &e))?;
                    // (Not held: the next path is beside it, not in it.)
                    if parts.peek().is_none() {
                        break inner;
                    }
                    walk.go_in(inner);
                }
                // A link is one to git, whatever it leads to. (Not so on
                // Windows, where git takes a junction for the folder it leads
                // to.)
                Ok(Kind::Link) if cfg!(not(windows)) && parts.peek().is_none() && !followed => return Ok(()),
                // One on the way is gone through by some commands. Where it
                // leads to a folder of this working tree (one that was moved,
                // say), that one is looked at, by its own path from the top.
                Ok(Kind::Link) if followed || may_be_one(&top.path().join(path)) => {
                    let led = top.path().join(path).canonicalize().ok().filter(|_| !followed);
                    return match led.as_deref().and_then(|led| led.strip_prefix(top.path()).ok()) {
                        // (From the top, with none held: else as many again
                        // would be.)
                        Some(led) => {
                            walk.held.clear();
                            self.nested_by(walk, led, true)
                        }
                        None => Err(not_told(&at.path().join(part), &"is the way to a repository a link in the working tree leads to")),
                    };
                }
                Ok(_) => return Ok(()),
                Err(e) if is_gone(&e) => return Ok(()),
                Err(e) => return Err(not_told(at.path(), &e)),
            }
        };
        let Some((kind, led)) = dot_git_in(&at).map_err(|e| format!("{e}, so {REFUSED}"))? else { return Ok(()) };
        let git_dir = match git_folder(&at, kind, &led)? {
            Err(e) if is_gone(&e) => return Ok(()),
            git_dir => git_dir.map_err(|e| not_told(&led, &e))?,
        };
        let (held, at) = (&at, at.path());
        let repo = Repo { common_dir: common_of(&git_dir).map_err(|e| format!("{e}, so {REFUSED}"))?, git_dir: git_dir.path().to_path_buf(), work_tree: Some(at.to_path_buf()) };
        if !repo.git_dir.starts_with(at) || !repo.common_dir.starts_with(at) {
            names_back(&repo, held, Some(top.path()), Above::until(until))?;
        }
        let common = if repo.git_dir == repo.common_dir { again(&git_dir)? } else { open(&repo.common_dir)? };
        looked_through(&repo, &common, &git_dir, true, until, false)?;
        head_in_refs(&common, &git_dir, until)?;
        let config = repo.common_dir.join("config");
        let bytes = match common.read(OsStr::new("config"), CONFIG_MOST) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(format!("{}: {e}, so {REFUSED}", config.display())),
        };
        let usual = |line: &str| matches!(&*line.split_whitespace().collect::<String>(), "repositoryformatversion=0" | "repositoryformatversion=1");
        let text = String::from_utf8_lossy(&bytes).to_ascii_lowercase();
        if !text.contains("extensions") && text.lines().filter(|line| line.contains("repositoryformatversion")).all(usual) {
            return Ok(());
        }
        let read = settings_of(&self.git, &self.outer.0, &config, Ok(bytes)).map_err(|e| format!("{e}, so {REFUSED}"))?;
        if let Some(kept) = setting(&read, "extensions.refstorage").filter(|kept| *kept != "files") {
            return Err(refs_elsewhere(&repo.common_dir, kept));
        }
        // One of a format it does not know git passes over, for the folder in
        // our `modules` that `.gitmodules` names for it: whatever is there.
        // Known are those every git that has reftables knows.
        let version = setting(&read, "core.repositoryformatversion").unwrap_or("0");
        let known = |(key, value): &(String, Option<String>)| match key.strip_prefix("extensions.") {
            None | Some("noop" | "partialclone" | "preciousobjects" | "worktreeconfig") => true,
            Some("noop-v1" | "refstorage") => version == "1",
            Some("objectformat") => version == "1" && matches!(value.as_deref(), Some("sha1" | "sha256")),
            Some(_) => false,
        };
        if !(matches!(version, "0" | "1") && read.iter().all(known)) && !self.git_dir.kind(OsStr::new("modules")).is_err_and(|e| is_gone(&e)) {
            return Err(format!("{} is of a format git may not know, so {REFUSED}", repo.common_dir.display()));
        }
        Ok(())
    }

    fn env(&self) -> Vec<(&'static str, Option<OsString>)> {
        let mut env = scrubbed();
        // In no working tree (a bare one, or a repository's own `.git`), git
        // takes the folder it is run in for one unless told otherwise: it
        // reads `core.bare` in no config a `GIT_COMMON_DIR` is given for.
        if self.repo.work_tree.is_none() {
            env.push(("GIT_IMPLICIT_WORK_TREE", Some("0".into())));
        }
        env.extend([
            ("GIT_DIR", Some(plain(&self.repo.git_dir).into())),
            ("GIT_COMMON_DIR", Some(plain(&self.own).into())),
            ("GIT_WORK_TREE", self.repo.work_tree.as_deref().map(|at| plain(at).into())),
            ("GIT_NO_LAZY_FETCH", Some("1".into())),
            ("GIT_TERMINAL_PROMPT", Some("0".into())),
            ("GIT_EDITOR", Some("true".into())),
            ("GIT_PAGER", Some("cat".into())),
            // The member's own Git LFS leaves every file the pointer it is,
            // those whose content is here too. To look for one that is not, it
            // may run a program `.lfsconfig` names (to 3.8.0, by a key ending
            // in `.access`: CVE-2026-105803).
            ("GIT_LFS_SKIP_SMUDGE", Some("1".into())),
        ]);
        if self.kept {
            env.extend([("GIT_CONFIG_NOSYSTEM", Some("1".into())), ("GIT_CONFIG_SYSTEM", None), ("GIT_CONFIG_GLOBAL", Some(plain(&self.outer.0.join(".gitconfig")).into()))]);
            // A git before 2.32 knows the last by no name: it goes by the home
            // folder. (Every Mac's is later.)
            if cfg!(not(target_os = "macos")) {
                env.extend([("HOME", Some(plain(&self.outer.0).into())), ("XDG_CONFIG_HOME", Some(plain(&self.outer.0.join("none")).into()))]);
            }
        }
        // (After `GIT_CONFIG_COUNT` is taken away: [`AMBIENT_VARS`].)
        env.extend(self.told.iter().cloned());
        env
    }

    /// Once git has ended: what it wrote in place of a link (it removes
    /// `shallow` rather than empty it) is brought to the repository, as are
    /// the branches it changed in the config and the worktree it made. A
    /// file git left as it was is not touched.
    fn settle(&self) -> Result<(), String> {
        for name in FILES {
            let ours = self.own.join(name);
            let now = match ours.symlink_metadata() {
                Ok(meta) if meta.file_type().is_symlink() => continue,
                Ok(_) => Some(std::fs::read(&ours).map_err(|e| format!("{}: {e}", ours.display()))?),
                Err(_) => None,
            };
            if self.copied.iter().any(|(copied, before)| copied == name && *before == now) {
                continue;
            }
            self.replace(name, now.as_deref())?;
        }
        self.settle_branches()?;
        self.adds.as_deref().map_or(Ok(()), |at| self.settle_worktree(at))
    }

    /// The repository's file `name` is `now`, or gone. As git does it: made
    /// anew (never through a link that is there), then put in its place.
    fn replace(&self, name: &str, now: Option<&[u8]>) -> Result<(), String> {
        let failed = |e: std::io::Error| format!("{}: {e}", self.repo.common_dir.join(name).display());
        let name = OsStr::new(name);
        let Some(now) = now else {
            return match self.common.remove(name) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(failed(e)),
                _ => Ok(()),
            };
        };
        let mut lock = name.to_owned();
        lock.push(".lock");
        self.common.put(&lock, name, now).map_err(failed)
    }

    /// The folders git writes for `command`, kept to `within`, each held open.
    ///
    /// A `checkout` writes files of any name, by paths in the working tree
    /// that may be links by then: to anywhere it may write. So it may not in
    /// the common folder a linked worktree shares (hooks are run from there,
    /// and `objects/info/alternates` read), nor needs to: it moves a `HEAD`
    /// and an index, in the worktree's own git folder. (The member's Git LFS
    /// would, and is given a folder of ours: [`Confined::open`].) Where the
    /// two folders are one, that one is in `within`, or the checkout is
    /// refused ([`checkout_kept`]).
    ///
    /// One that only reads, and a `status`, writes in our own folder alone.
    fn writes(&self, command: &str, within: &Path) -> Result<Vec<Folder>, String> {
        let open = |at: &Path| Folder::open(at).map_err(|e| not_told(at, &e));
        if self.reading || command == "status" {
            return Ok(vec![open(&self.outer.0)?]);
        }
        // (Each the one that was looked through, held open since: by its path,
        // another may be there by now.)
        let mut writes = vec![open(&self.outer.0)?, again(&self.git_dir)?];
        if command != "checkout" {
            if self.repo.git_dir != self.repo.common_dir {
                writes.push(again(&self.common)?);
            }
            return Ok(writes);
        }
        checkout_kept(&self.repo, within).map_err(|why| format!("{why}, so {REFUSED}"))?;
        if let Some(work_tree) = &self.work_tree {
            writes.push(again(work_tree)?);
        }
        Ok(writes)
    }

    /// The folders a run kept to `within` may read in, each held open: `within`,
    /// ours, and what is not in `within` of the repository found, as it was
    /// checked to be one `within` is of or a checkout of ([`find_repo`],
    /// [`kept_within`]): those that were looked through, held open since.
    fn reads(&self, within: &Path) -> Result<Vec<Folder>, String> {
        let open = |at: &Path| Folder::open(at).map_err(|e| not_told(at, &e));
        let mut reads = vec![open(within)?, open(&self.outer.0)?];
        if !self.repo.common_dir.starts_with(within) {
            reads.push(again(&self.common)?);
        }
        for held in std::iter::once(&self.git_dir).chain(&self.work_tree) {
            if !held.path().starts_with(within) && held.path() != self.repo.common_dir {
                reads.push(again(held)?);
            }
        }
        Ok(reads)
    }

    /// A branch renamed or removed, or one that follows a remote's: git says
    /// so in the config it was given, which is ours.
    fn settle_branches(&self) -> Result<(), String> {
        let ours = self.own.join("config");
        if std::fs::read(&ours).is_ok_and(|now| now == self.config.as_bytes()) {
            return Ok(());
        }
        let before = self.outer.0.join("before");
        std::fs::write(&before, &self.config).map_err(|e| format!("{}: {e}", before.display()))?;
        let branches = |file: &Path| -> Result<Vec<(String, Settings)>, String> {
            let mut all: Vec<(String, Settings)> = Vec::new();
            for (key, value) in settings(&self.git, &self.outer.0, file)? {
                let Some((branch, _)) = key.strip_prefix("branch.").and_then(|rest| rest.rsplit_once('.')) else { continue };
                match all.iter_mut().find(|(named, _)| named == branch) {
                    Some((_, of)) => of.push((key, value)),
                    None => all.push((branch.to_owned(), vec![(key, value)])),
                }
            }
            Ok(all)
        };
        let (was, is) = (branches(&before)?, branches(&ours)?);
        let gone: Vec<&String> = was.iter().map(|(named, _)| named).filter(|named| !is.iter().any(|(now, _)| now == *named)).collect();
        let changed: Vec<&(String, Settings)> = is.iter().filter(|now| !was.contains(now)).collect();
        if gone.is_empty() && changed.is_empty() {
            return Ok(());
        }
        // On a copy of theirs, put back whole.
        // (By the folder held open, as it is put back: another repository's,
        // where a link leads by now, would be copied into this one, and any
        // key in it with it.)
        let theirs = self.outer.0.join("theirs");
        let bytes = self.common.read(OsStr::new("config"), CONFIG_MOST).map_err(|e| format!("{}: {e}", self.repo.common_dir.join("config").display()))?;
        std::fs::write(&theirs, bytes).map_err(|e| format!("{}: {e}", theirs.display()))?;
        let edit = |args: &[&str]| {
            let _ = config_command(&self.git, &self.outer.0).arg("--file").arg(plain(&theirs)).args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
        };
        // (`--`: what follows is a name or a value, some the repository's own
        // word. git reads no option after the first of them either; said all
        // the same, so none ever is.)
        if let ([gone], [(now, _)]) = (&gone[..], &changed[..]) {
            edit(&["--rename-section", "--", &format!("branch.{gone}"), &format!("branch.{now}")]);
        } else {
            for gone in &gone {
                edit(&["--remove-section", "--", &format!("branch.{gone}")]);
            }
            for (key, value) in changed.iter().flat_map(|(_, of)| of) {
                edit(&["--replace-all", "--", key, value.as_deref().unwrap_or("true")]);
            }
        }
        let edited = std::fs::read(&theirs).map_err(|e| format!("{}: {e}", theirs.display()))?;
        self.replace("config", Some(&edited))
    }

    /// `git worktree add` names the new worktree's git folder, in its `.git`
    /// file, by the way it went there: through ours. Named by its own path:
    /// only that worktree's, and only where its record names it back.
    fn settle_worktree(&self, at: &Path) -> Result<(), String> {
        let Some(at) = at.parent().and_then(|parent| parent.canonicalize().ok()).zip(at.file_name()).map(|(parent, name)| parent.join(name)) else { return Ok(()) };
        let dot_git = at.join(".git");
        if !at.symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
            return Ok(());
        }
        let Ok(led) = gitfile(&dot_git) else { return Ok(()) };
        let Some(name) = led.strip_prefix(self.own.join("worktrees")).or_else(|_| led.strip_prefix(plain(&self.own).join("worktrees"))).ok().filter(|rest| rest.components().count() == 1) else { return Ok(()) };
        let admin = self.repo.common_dir.join("worktrees").join(name);
        let back = small_file(&admin.join("gitdir"), 64 << 10).ok().and_then(|named| path_in(&named, &admin).canonicalize().ok());
        if !admin.symlink_metadata().is_ok_and(|meta| meta.is_dir()) || back != dot_git.canonicalize().ok() {
            return Err(format!("{}: git's record of it is not its own", at.display()));
        }
        let mut line = OsString::from("gitdir: ");
        line.push(plain(&admin));
        line.push("\n");
        put(&at.join(format!(".git.pill-{}", unguessed())), &dot_git, line.as_encoded_bytes()).map_err(|e| format!("{}: {e}", dot_git.display()))
    }

    /// What git wrote, the paths of our folder in it the repository's again.
    fn named(&self, text: &[u8]) -> Vec<u8> {
        let main = match self.repo.common_dir.file_name() {
            Some(name) if name == ".git" => self.repo.common_dir.parent().unwrap_or(&self.repo.common_dir),
            _ => &self.repo.common_dir,
        };
        let mut text = text.to_vec();
        for (ours, theirs) in [(&*self.own, &*self.repo.common_dir), (&*self.outer.0, main)] {
            let (ours, theirs) = (plain(ours), plain(theirs));
            text = replaced(&text, ours.as_os_str().as_encoded_bytes(), theirs.as_os_str().as_encoded_bytes());
            if cfg!(windows) {
                let slashed = |path: &Path| path.to_string_lossy().replace('\\', "/");
                text = replaced(&text, slashed(&ours).as_bytes(), slashed(&theirs).as_bytes());
            }
        }
        text
    }
}

/// The folder `held`, held open once more.
fn again(held: &Folder) -> Result<Folder, String> {
    held.try_clone().map_err(|e| not_told(held.path(), &e))
}

fn replaced(text: &[u8], from: &[u8], to: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.windows(from.len()).position(|window| window == from) {
        out.extend_from_slice(&rest[..at]);
        out.extend_from_slice(to);
        rest = &rest[at + from.len()..];
    }
    out.extend_from_slice(rest);
    out
}

/// `bytes` at `real`, written as `beside` first: made anew, never through a
/// link, and closed before it is moved (Windows moves no open file).
fn put(beside: &Path, real: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(beside)?;
    let written = file.write_all(bytes);
    if let Ok(meta) = real.symlink_metadata() {
        if meta.is_file() {
            let _ = file.set_permissions(meta.permissions());
        }
    }
    drop(file);
    let put = written.and_then(|()| std::fs::rename(beside, real));
    if put.is_err() {
        let _ = std::fs::remove_file(beside);
    }
    put
}

/// Where git's command is in `args`, after git's own options.
pub fn command_at<S: AsRef<OsStr>>(args: &[S]) -> Option<usize> {
    let mut at = 0;
    while let Some(arg) = args.get(at) {
        match arg.as_ref().as_encoded_bytes() {
            b"-c" | b"-C" | b"--git-dir" | b"--work-tree" | b"--namespace" | b"--shallow-file" | b"--config-env" | b"--attr-source" => at += 2,
            [b'-', ..] => at += 1,
            _ => return Some(at),
        }
    }
    None
}

/// Whether a caller may give git `set` (`key=value`) by `-c`, for `command`:
/// it is said over every config file, ours too, so it is held to what is
/// known to name no program, file or address. Some names are taken with the
/// one value that turns them off, as callers say to be sure of it. Any other
/// is refused, new ones of a later git among them (`gc.recentObjectsHook` is
/// a program, for all that the rest of `gc` is numbers).
fn may_set(set: &str, command: &str) -> bool {
    let (key, value) = set.split_once('=').map_or((set, None), |(key, value)| (key, Some(value)));
    // As git reads it: the space around a key is nothing, and a section and
    // a name are the same in any case.
    let key = key.trim();
    let (Some(first), Some(last)) = (key.find('.'), key.rfind('.')) else { return false };
    let (section, name) = (key[..first].to_ascii_lowercase(), key[last + 1..].to_ascii_lowercase());
    // What is between them, if anything: `file` in `protocol.file.allow`.
    let named = key.get(first + 1..last);
    // (Git LFS takes each line of a value for a setting of its own:
    // [`written`].)
    if key.chars().chain(value.unwrap_or_default().chars()).any(char::is_control) {
        return false;
    }
    // (By a word alone: `00` may be a program's name to `core.fsmonitor`.)
    let off = value.is_some_and(is_off);
    let nowhere = matches!(value, Some("/dev/null")) || (cfg!(windows) && matches!(value, Some("NUL")));
    match (section.as_str(), named, name.as_str()) {
        ("user", None, "name" | "email" | "useconfigonly") | ("init", None, "defaultbranch") => true,
        ("advice", None, _) | ("color", _, _) => true,
        ("core", None, "quotepath" | "untrackedcache" | "abbrev") => true,
        ("core", None, "fsmonitor" | "multipackindex") | ("gc" | "maintenance", None, "auto") => off,
        ("core", None, "hookspath" | "attributesfile" | "excludesfile") => nowhere,
        ("gc", None, "autodetach" | "autopacklimit" | "packrefs" | "pruneexpire" | "worktreepruneexpire" | "reflogexpire" | "reflogexpireunreachable") => true,
        ("pack", None, "usebitmaps") => true,
        // How many others each file is compared with for a delta: a number of
        // no more than [`PACK_WINDOW_MOST`], and only for a bundle, which holds
        // the same files either way.
        ("pack", None, "window") => command == "bundle" && value.is_some_and(is_pack_window),
        ("commit" | "tag", None, "gpgsign") | ("log", None, "showsignature") => off,
        // A bundle of the caller's own is a file ([`FIXED`]). Only by a
        // `fetch`, which is given it, and never a helper's (`ext::`).
        ("protocol", Some("file"), "allow") if value == Some("always") => command == "fetch",
        ("protocol", _, "allow") => value == Some("never"),
        // One that is carried over from a repository's own config is no
        // worse said by a caller.
        ("core" | "index", None, _) => carried(&format!("{section}.{name}"), value).is_some(),
        _ => false,
    }
}

/// The most other files a caller may have git compare each with for a delta:
/// git's usual is 10, and its `gc --aggressive` 250. Each one more is time and
/// memory for every file of a bundle.
const PACK_WINDOW_MOST: u32 = 250;

/// Whether `value` is digits and nothing else, of at most [`PACK_WINDOW_MOST`].
fn is_pack_window(value: &str) -> bool {
    value.bytes().all(|b| b.is_ascii_digit()) && value.parse::<u32>().is_ok_and(|window| window <= PACK_WINDOW_MOST)
}

fn not_with(arg: &str) -> String {
    format!("git is not run with {arg} there")
}

/// Refuses git's own options (all before the command, which is at `at`) that
/// say which repository to be in or where its programs are, or set what
/// [`may_set`] does not let a caller set.
fn own_options<S: AsRef<OsStr>>(args: &[S], at: usize) -> Result<(), String> {
    let word = |at: usize| args.get(at).map(|arg| arg.as_ref().to_string_lossy().into_owned());
    // (A command is known by its name, and an option by its own.)
    let odd = |at: usize| args.get(at).is_some_and(|arg| arg.as_ref().to_str().is_none());
    let command = word(at).unwrap_or_default();
    if odd(at) {
        return Err(not_with("a command that is not UTF-8"));
    }
    let mut next = 0;
    while next < at {
        if odd(next) {
            return Err(not_with("an option that is not UTF-8"));
        }
        let arg = word(next).unwrap_or_default();
        let name = arg.split('=').next().unwrap_or_default();
        next += 1;
        match name {
            // An alias is another name for a command, which is then not told
            // by its own. (The member's own config may have some: no caller
            // runs a command it does not name.)
            "-c" if arg == "-c" => {
                let set = word(next).unwrap_or_default();
                next += 1;
                if !may_set(&set, &command) {
                    // Its name alone: a value may be a secret.
                    return Err(not_with(&format!("-c {}", set.split('=').next().unwrap_or_default().trim())));
                }
            }
            // (git takes no `-calias.…` in one word today.)
            _ if arg.starts_with("-c") || arg.starts_with("-C") => return Err(not_with(name)),
            "--git-dir" | "--work-tree" | "--namespace" | "--exec-path" | "--bare" | "--config-env" => return Err(not_with(&arg)),
            // Each with a value of its own.
            "--shallow-file" | "--attr-source" if arg == name => next += 1,
            _ => {}
        }
    }
    Ok(())
}

/// The protocols a repository is cloned by, said over the member's own
/// config, which may allow a helper (`ext::<a command>`) by its name: those
/// [`FIXED`] allows, and a folder of this machine, which a caller names. (A
/// caller's own `-c protocol.<name>.allow=never` is said after, and holds.)
const CLONED_BY: [&str; 9] = [
    "protocol.allow=never",
    "protocol.ext.allow=never",
    "protocol.fd.allow=never",
    "protocol.https.allow=always",
    "protocol.http.allow=always",
    "protocol.ssh.allow=always",
    "protocol.git.allow=always",
    "protocol.file.allow=always",
    // Nothing is watched, nor any hook run, for one made in the background.
    "core.fsmonitor=false",
];

/// The options `init` and `clone` are run with here, each with whether it
/// has a value, in full (git takes any beginning of one that is its alone:
/// another is refused, `--upl` with `--upload-pack`). None names a program
/// (`--upload-pack`), a setting (`--config`), another repository to borrow
/// from (`--reference`, `--shared`) or to follow (`--recurse-submodules`), or
/// a place for the repository that is not where it is made
/// (`--separate-git-dir`).
const MAKES: [(&str, bool); 28] = [
    ("-q", false),
    ("--quiet", false),
    ("-v", false),
    ("--verbose", false),
    ("--progress", false),
    ("--no-progress", false),
    ("--bare", false),
    ("--mirror", false),
    ("-n", false),
    ("--no-checkout", false),
    ("--no-tags", false),
    ("--single-branch", false),
    ("--no-single-branch", false),
    ("--no-local", false),
    ("--no-hardlinks", false),
    ("--no-recurse-submodules", false),
    ("--sparse", false),
    ("-b", true),
    ("--branch", true),
    ("--initial-branch", true),
    ("-o", true),
    ("--origin", true),
    ("--depth", true),
    ("--shallow-since", true),
    ("--filter", true),
    ("--object-format", true),
    ("--ref-format", true),
    // None at all: `--template=`.
    ("--template", true),
];

/// A repository `git init` makes: in a folder of ours, out of reach of
/// whoever writes the one it is asked for, and put there once git has ended
/// ([`Made::settle`]). So git never opens anything that writer put in its way:
/// a `.git` with a config of its own (`init.templateDir`, an `[include]`), or a
/// link in the place of one, by which git would write another repository's
/// config or any file of this user's.
#[derive(Debug)]
struct Made {
    /// The folder of ours, gone with this.
    room: Private,
    /// The repository in it.
    from: PathBuf,
    /// Where it goes: `name` in `folder`, held open since it was looked at.
    to: PathBuf,
    #[cfg(unix)]
    folder: std::os::fd::OwnedFd,
    #[cfg(unix)]
    name: OsString,
    bare: bool,
    /// The folder it is asked for, as it is said.
    into: PathBuf,
}

impl Made {
    /// For a repository in `into`, or (`bare`) that is that folder itself,
    /// made when it is not there. Refused when anything is where it goes, or
    /// (`within`) when `into` is not a folder in that one by its own path.
    fn begin(into: &Path, bare: bool, within: Option<&Path>) -> Result<Made, String> {
        let said = |e: &dyn std::fmt::Display| not_told(into, e);
        if let Some(within) = within {
            if !into.starts_with(within) {
                return Err(said(&format!("is outside {}", within.display())));
            }
            // (Never made, nor by way of a link: so is `folder` opened below.)
            Folder::open(into).map_err(|e| said(&e))?;
        }
        if bare {
            match into.symlink_metadata() {
                Err(e) if is_gone(&e) => {}
                Err(e) => return Err(said(&e)),
                Ok(is) if !is.is_dir() => return Err(said(&"is a link, or no folder")),
                Ok(_) => {
                    if std::fs::read_dir(into).map_err(|e| said(&e))?.next().is_some() {
                        return Err(said(&"is not empty"));
                    }
                }
            }
        }
        let real = if within.is_some() {
            into.to_path_buf()
        } else {
            std::fs::create_dir_all(into).map_err(|e| format!("{}: {e}", into.display()))?;
            into.canonicalize().map_err(|e| said(&e))?
        };
        let to = if bare { real.clone() } else { real.join(".git") };
        if !bare && !to.symlink_metadata().is_err_and(|e| is_gone(&e)) {
            return Err(not_told(&to, &"is there already"));
        }
        let room = Private::make()?;
        // (As in [`Confined::open`].)
        if room.0.starts_with(&real) {
            return Err(format!("git makes no repository in {}: this machine's temporary folder is inside it", into.display()));
        }
        let from = room.0.join(if bare { "bare" } else { ".git" });
        #[cfg(unix)]
        let (folder, name) = {
            let (Some(above), Some(name)) = (to.parent(), to.file_name()) else { return Err(said(&"is no folder in another")) };
            (at::folder(above).map_err(|e| said(&e))?, name.to_owned())
        };
        Ok(Made {
            room,
            from,
            to,
            #[cfg(unix)]
            folder,
            #[cfg(unix)]
            name,
            bare,
            into: into.to_path_buf(),
        })
    }

    /// Where git is told to make it.
    fn at(&self) -> &Path {
        if self.bare { &self.from } else { &self.room.0 }
    }

    /// What git made, put in its place: never over what has come there, nor
    /// where a link there leads. (An empty folder is nothing.)
    fn settle(&self) -> Result<(), String> {
        if !Folder::open(&self.from).is_ok_and(|made| is_git_dir(&made)) {
            return Err(format!("git made no repository in {}", self.into.display()));
        }
        let placed = match self.moved() {
            Err(e) if is_other_disk(&e) => self.copied(),
            moved => moved,
        };
        placed.map_err(|e| format!("{}: {e}", self.to.display()))
    }

    /// Moved whole, on one disk: what git learned of that disk holds.
    #[cfg(unix)]
    fn moved(&self) -> std::io::Result<()> {
        at::move_folder(&self.from, &self.folder, &self.name)
    }

    #[cfg(not(unix))]
    fn moved(&self) -> std::io::Result<()> {
        // (Windows moves no folder onto another, an empty one too.)
        let _ = std::fs::remove_dir(&self.to);
        std::fs::rename(&self.from, &self.to)
    }

    /// Copied to another disk, each file made anew there, its config with what
    /// that disk does ([`Disk`]). `HEAD` last: until it is there, it is no
    /// repository. What was made of one that fails is taken away.
    #[cfg(unix)]
    fn copied(&self) -> std::io::Result<()> {
        use std::rc::Rc;
        let mut made: Vec<(Rc<std::os::fd::OwnedFd>, OsString, bool)> = Vec::new();
        let above = Rc::new(self.folder.try_clone()?);
        let copied = (|| {
            if !self.bare {
                at::make_folder(&above, &self.name)?;
                made.push((above.clone(), self.name.clone(), true));
            }
            // (As git gave each folder of it: a group's, where it is shared.)
            let git_dir = std::fs::File::from(at::inner(&above, &self.name)?);
            let _ = git_dir.set_permissions(self.from.metadata()?.permissions());
            let git_dir = Rc::new(std::os::fd::OwnedFd::from(git_dir));
            let mut folders = vec![(self.from.clone(), git_dir.clone())];
            while let Some((from, to)) = folders.pop() {
                for entry in std::fs::read_dir(&from)? {
                    let entry = entry?;
                    let (name, meta) = (entry.file_name(), entry.metadata()?);
                    if meta.is_dir() {
                        at::make_folder(&to, &name)?;
                        made.push((to.clone(), name.clone(), true));
                        let folder = std::fs::File::from(at::inner(&to, &name)?);
                        let _ = folder.set_permissions(meta.permissions());
                        folders.push((entry.path(), Rc::new(folder.into())));
                    } else if !(from == self.from && (name == "HEAD" || name == "config")) {
                        copy_file(&entry.path(), &to, &name, &mut made)?;
                    }
                }
            }
            let mut config = at::make_file(&git_dir, OsStr::new("config"))?;
            made.push((git_dir.clone(), "config".into(), false));
            let _ = config.set_permissions(self.from.join("config").metadata()?.permissions());
            let said = std::fs::read(self.from.join("config"))?;
            config.write_all(&Disk::of(&git_dir, &config).in_config(&said))?;
            copy_file(&self.from.join("HEAD"), &git_dir, OsStr::new("HEAD"), &mut made)
        })();
        if copied.is_err() {
            for (folder, name, is_folder) in made.iter().rev() {
                let _ = at::remove(folder, name, *is_folder);
            }
        }
        copied
    }

    /// (What git writes of a disk on Windows is of the system, not the disk.)
    #[cfg(not(unix))]
    fn copied(&self) -> std::io::Result<()> {
        if !self.bare || self.to.symlink_metadata().is_err() {
            std::fs::create_dir(&self.to)?;
        }
        let mut folders = vec![(self.from.clone(), self.to.clone())];
        while let Some((from, to)) = folders.pop() {
            for entry in std::fs::read_dir(&from)? {
                let entry = entry?;
                let to = to.join(entry.file_name());
                if entry.file_type()?.is_dir() {
                    std::fs::create_dir(&to)?;
                    folders.push((entry.path(), to));
                } else {
                    let bytes = std::fs::read(entry.path())?;
                    std::fs::OpenOptions::new().write(true).create_new(true).open(&to)?.write_all(&bytes)?;
                }
            }
        }
        Ok(())
    }

    /// What git wrote out, its folder the one it was asked for.
    fn named(&self, text: &[u8]) -> Vec<u8> {
        let (from, room) = (plain(&self.from), plain(&self.room.0));
        let text = replaced(text, from.as_os_str().as_encoded_bytes(), plain(&self.to).as_os_str().as_encoded_bytes());
        replaced(&text, room.as_os_str().as_encoded_bytes(), plain(&self.into).as_os_str().as_encoded_bytes())
    }
}

/// Whether a folder was not moved for being on another disk than where it
/// goes.
fn is_other_disk(e: &std::io::Error) -> bool {
    // (`ERROR_NOT_SAME_DEVICE`.)
    e.kind() == std::io::ErrorKind::CrossesDevices || (cfg!(windows) && e.raw_os_error() == Some(17))
}

/// The file at `from`, one of ours, made anew as `name` in `to`, and noted in
/// `made`.
#[cfg(unix)]
fn copy_file(from: &Path, to: &std::rc::Rc<std::os::fd::OwnedFd>, name: &OsStr, made: &mut Vec<(std::rc::Rc<std::os::fd::OwnedFd>, OsString, bool)>) -> std::io::Result<()> {
    let mut file = at::make_file(to, name)?;
    made.push((to.clone(), name.to_owned(), false));
    let _ = file.set_permissions(from.metadata()?.permissions());
    file.write_all(&std::fs::read(from)?)
}

/// What a disk does, as `git init` asks it for the config of a repository
/// there.
#[cfg(unix)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Disk {
    /// It keeps whether a file is a program.
    filemode: bool,
    symlinks: bool,
    ignorecase: bool,
    /// It takes a letter and its accent for the one letter they make (a Mac
    /// alone is asked).
    precomposes: Option<bool>,
}

#[cfg(unix)]
impl Disk {
    /// Asked in `git_dir`, which holds `config`, held open, and no more names
    /// than git makes.
    fn of(git_dir: &std::os::fd::OwnedFd, config: &std::fs::File) -> Disk {
        use std::os::unix::fs::PermissionsExt;
        let mode = || config.metadata().map(|meta| meta.permissions().mode());
        let filemode = mode().is_ok_and(|before| {
            let set = |mode| config.set_permissions(std::fs::Permissions::from_mode(mode)).is_ok();
            // (One that is a program as it is made: they all are, there.)
            let kept = before & 0o100 == 0 && set(before ^ 0o100) && mode().is_ok_and(|now| now & 0o100 != before & 0o100);
            set(before);
            kept
        });
        let probe = OsString::from(format!("t{}", unguessed()));
        let symlinks = at::make_link(OsStr::new("testing"), git_dir, &probe).is_ok();
        if symlinks {
            let _ = at::remove(git_dir, &probe, false);
        }
        let precomposes = if cfg!(target_vendor = "apple") {
            let (one, two) = (OsStr::new("\u{e4}"), OsStr::new("a\u{308}"));
            at::make_file(git_dir, one).ok().map(|_| {
                let same = at::is_there(git_dir, two);
                let _ = at::remove(git_dir, one, false);
                same
            })
        } else {
            None
        };
        Disk { filemode, symlinks, ignorecase: at::is_there(git_dir, OsStr::new("CoNfIg")), precomposes }
    }

    /// `config`, as git wrote it on another disk, for one on this: each
    /// setting said as git says it, once, and not where git does not.
    fn in_config(self, config: &[u8]) -> Vec<u8> {
        let says = |line: &[u8], name: &str| line.trim_ascii_start().get(..name.len()).is_some_and(|is| is.eq_ignore_ascii_case(name.as_bytes())) && line.trim_ascii_start()[name.len()..].trim_ascii_start().starts_with(b"=");
        let mut own = vec![("filemode", Some(self.filemode)), ("symlinks", (!self.symlinks).then_some(false)), ("ignorecase", self.ignorecase.then_some(true))];
        if self.precomposes.is_some() {
            own.push(("precomposeunicode", self.precomposes));
        }
        let said: Vec<u8> = own.iter().filter_map(|(name, value)| value.map(|value| format!("\t{name} = {value}\n"))).collect::<String>().into_bytes();
        let mut out = Vec::new();
        for line in config.split_inclusive(|b| *b == b'\n') {
            // (git always says the first of them.)
            if says(line, "filemode") {
                out.extend_from_slice(&said);
            } else if !own.iter().any(|(name, _)| says(line, name)) {
                out.extend_from_slice(line);
            }
        }
        out
    }
}

/// `git init` or `git clone` (the command at `at`) in `dir`, held as any
/// other run is: no setting, program or variable of anyone's but the
/// member's own config, by none but the known protocols, and never over a
/// repository that is there already ([`Made`]).
fn making<S: AsRef<OsStr>>(dir: &Path, args: &[S], at: usize, within: Option<&Path>) -> Result<Held, String> {
    own_options(args, at)?;
    let word = |arg: &S| arg.as_ref().to_string_lossy().into_owned();
    let command = word(&args[at]);
    let mut places: Vec<&OsStr> = Vec::new();
    let mut options: Vec<OsString> = Vec::new();
    let mut rest = args[at + 1..].iter();
    while let Some(arg) = rest.next() {
        let text = word(arg);
        if text == "--" {
            places.extend(rest.by_ref().map(|place| place.as_ref()));
        } else if !text.starts_with('-') || text == "-" {
            places.push(arg.as_ref());
        } else {
            let (name, value) = text.split_once('=').map_or((text.as_str(), None), |(name, value)| (name, Some(value)));
            options.push(arg.as_ref().to_owned());
            let Some((name, valued)) = MAKES.iter().find(|(known, _)| *known == name) else { return Err(not_with(&format!("{command} {name}"))) };
            // `--name value` is one word after it, whatever it looks like;
            // `--name=value` is this one.
            let value = match (valued, value) {
                (true, None) => {
                    let value = rest.next().ok_or_else(|| not_with(&format!("{command} {name}, which names nothing,")))?;
                    options.push(value.as_ref().to_owned());
                    Some(word(value))
                }
                (_, value) => value.map(str::to_owned),
            };
            let fine = match *name {
                "--template" => value.as_deref() == Some(""),
                "--ref-format" => value.as_deref() == Some("files"),
                _ => *valued || value.is_none(),
            };
            if !fine {
                return Err(not_with(&text));
            }
        }
    }
    let mut own: Vec<OsString> = CLONED_BY.iter().flat_map(|set| ["-c", set]).map(OsString::from).collect();
    own.extend(["-c", if cfg!(windows) { "core.hooksPath=NUL" } else { "core.hooksPath=/dev/null" }].map(OsString::from));
    let mut made = None;
    if command == "init" {
        let into = match &places[..] {
            [] => dir.to_path_buf(),
            [into] => dir.join(into),
            _ => return Err(not_with("init of more than one folder")),
        };
        let bare = options.iter().any(|option| option == "--bare");
        let begun = Made::begin(&into, bare, within)?;
        // No template, whoever names one: git copies all that is in it.
        own.extend(["-c", "init.templateDir="].map(OsString::from));
        own.extend(args[..=at].iter().map(|arg| arg.as_ref().to_owned()));
        own.extend(options);
        own.extend([OsString::from("--"), plain(begun.at()).into()]);
        made = Some(begun);
    } else {
        if within.is_some() {
            return Err(not_with("clone, kept to a folder,"));
        }
        own.extend(args.iter().map(|arg| arg.as_ref().to_owned()));
    }
    let writes = match (&made, within) {
        (Some(made), Some(_)) => Some(vec![Folder::open(&made.room.0).map_err(|e| not_told(&made.room.0, &e))?]),
        _ => None,
    };
    let mut env = scrubbed();
    env.extend([("GIT_TERMINAL_PROMPT", Some("0".into())), ("GIT_EDITOR", Some("true".into())), ("GIT_PAGER", Some("cat".into()))]);
    // A clone checks its files out: Git LFS leaves each the pointer it is, and
    // runs nothing `.lfsconfig` names ([`Confined::env`]).
    env.push(("GIT_LFS_SKIP_SMUDGE", Some("1".into())));
    env.extend(MADE_WITH.iter().map(|(var, value)| (*var, value.map(OsString::from))));
    Ok(Held { args: own, env, confined: None, made, says_where: false, finished: AtomicBool::new(false), writes, reads: None })
}

/// The commands that start a git in a submodule, which reads its config and
/// runs what that names (a `git status` there, by most), and have no option
/// against it. (`git add` is one: its callers leave no submodule in its index.
/// By its other name, `stage`, it is not known, and is refused. What `submodule`
/// itself runs, `submodule--helper`, may be named as well.)
const IN_SUBMODULES: [&str; 15] = ["am", "bisect", "cherry-pick", "commit", "difftool", "merge", "mergetool", "pull", "rebase", "revert", "rm", "stage", "stash", "submodule", "submodule--helper"];

/// The options `checkout` and `switch` are run with here, in full. Not among
/// them is any that has git look into a submodule (`--merge` and `--conflict`
/// add what is changed there, `--recurse-submodules` and `--patch` start a git)
/// or that takes `--quiet` back.
const SWITCHES: [&str; 32] = [
    "-q",
    "--quiet",
    "-f",
    "--force",
    "--discard-changes",
    "-d",
    "--detach",
    "-b",
    "-B",
    "-c",
    "-C",
    "--create",
    "--force-create",
    "--orphan",
    "-l",
    "-t",
    "--track",
    "--track=direct",
    "--track=inherit",
    "--no-track",
    "--guess",
    "--no-guess",
    "--progress",
    "--no-progress",
    "--ignore-other-worktrees",
    "--overwrite-ignore",
    "--no-overwrite-ignore",
    "--no-recurse-submodules",
    "--overlay",
    "--no-overlay",
    "--ours",
    "--theirs",
];

/// Those of `restore`, in full, beside the ones that name its source. (Its
/// `--patch`, `--merge` and `--conflict` are left out as those are.)
const RESTORES: [&str; 15] = [
    "-S",
    "--staged",
    "-W",
    "--worktree",
    "-q",
    "--quiet",
    "--progress",
    "--no-progress",
    "--overlay",
    "--no-overlay",
    "--ours",
    "--theirs",
    "--ignore-unmerged",
    "--ignore-skip-worktree-bits",
    "--no-recurse-submodules",
];

/// Whether `word` names no commit as only a `checkout`, a `switch` or a
/// `restore` reads it (`@{-1}`, `a...b`): which one that is could not be told
/// ([`Confined::commits`]).
fn named_plainly(word: &str) -> bool {
    word != "@" && !word.contains("..") && !word.contains("@{")
}

/// Refuses what of `rest`, the words after `command` (one that has the working
/// tree go to a commit), could have it go to one that is not looked at
/// ([`Looks::Moves`]), or git go into a submodule.
fn moves(command: &str, rest: &[String]) -> Result<(), String> {
    let switches = ["checkout", "switch"].contains(&command);
    for arg in rest {
        let fine = match arg.as_str() {
            // What is after it is a path, but to these two: a commit as well.
            "--" if ["switch", "read-tree"].contains(&command) => false,
            "--" => break,
            // (After it a commit's name may begin as an option does.)
            "-" | "--end-of-options" => false,
            // Its paths are not where the commit has them.
            option if command == "read-tree" && option.starts_with("--p") => false,
            option if option.starts_with('-') => !switches || SWITCHES.contains(&option),
            word => !switches || named_plainly(word),
        };
        if !fine {
            return Err(not_with(&format!("{command} {arg}")));
        }
    }
    Ok(())
}

/// What `rest`, the words after a `restore`, names as its source: `HEAD` where
/// the index is restored and nothing is named, none where only the working
/// tree is (by the index). Refused where an option is not a known one, or a
/// source is named so that it could not be told ([`named_plainly`]).
fn sources<S: AsRef<OsStr>>(rest: &[S]) -> Result<Vec<String>, String> {
    let (mut named, mut staged) = (Vec::new(), false);
    let mut rest = rest.iter().map(|arg| arg.as_ref().to_str());
    while let Some(arg) = rest.next() {
        let arg = arg.ok_or_else(|| not_with("restore of a name that is not UTF-8, but after `--`,"))?;
        let source = match arg {
            "--" => break,
            // (The word after it, whatever it looks like.)
            "-s" | "--source" => rest.next().flatten().unwrap_or_default(),
            _ => match arg.strip_prefix("--source=").or_else(|| arg.strip_prefix("-s")) {
                Some(source) => source,
                None if arg.starts_with('-') && !RESTORES.contains(&arg) => return Err(not_with(&format!("restore {arg}"))),
                None => {
                    staged |= ["-S", "--staged"].contains(&arg);
                    continue;
                }
            },
        };
        if source.is_empty() || source.starts_with('-') || !named_plainly(source) {
            return Err(not_with(&format!("restore of the source {source:?}")));
        }
        named.push(source.to_owned());
    }
    if named.is_empty() && staged {
        named.push("HEAD".to_owned());
    }
    Ok(named)
}

/// `args` with the options that keep git from what a submodule's config and
/// the member's own diff programs name; refused where they say which
/// repository to be in, or take one of those options back.
fn guarded<S: AsRef<OsStr>>(args: &[S], at: usize) -> Result<Vec<OsString>, String> {
    let word = |arg: &S| arg.as_ref().to_string_lossy().into_owned();
    let refused = |arg: &str| Err(not_with(arg));
    own_options(args, at)?;
    let command = args.get(at).map(word).unwrap_or_default();
    // Its `verify` reads that file whatever `core.multiPackIndex` says
    // ([`FIXED`]).
    if command == "multi-pack-index" {
        return refused(&command);
    }
    if IN_SUBMODULES.contains(&&*command) {
        return refused(&command);
    }
    if ["checkout", "switch", "reset", "read-tree"].contains(&&*command) {
        // (What it names is looked at, [`Looks::Moves`]: by these words.)
        let rest = args[at + 1..].iter().map(|arg| arg.as_ref().to_str().map(str::to_owned)).collect::<Option<Vec<_>>>();
        moves(&command, &rest.ok_or_else(|| not_with(&format!("{command} of a name that is not UTF-8")))?)?;
    }
    if command == "restore" {
        sources(&args[at + 1..])?;
    }
    // Not forced, it starts a `git status` in that worktree that looks into
    // every repository there, by its own config. (`--no-force` takes one back.)
    if command == "worktree" && args.get(at + 1).map(word).as_deref() == Some("remove") {
        let mut options = args[at + 2..].iter().map(word).take_while(|arg| arg != "--").filter(|arg| arg.starts_with('-')).peekable();
        if options.peek().is_none() || !options.all(|arg| arg == "--force" || arg == "-f") {
            return refused("worktree remove, but with --force alone,");
        }
    }
    for arg in args.iter().skip(at + 1).map(word).take_while(|arg| arg != "--") {
        let (name, value) = arg.split_once('=').map_or((arg.as_str(), None), |(name, value)| (name, Some(value)));
        // git takes a long option by any beginning of it that is its alone.
        let short_for = |option: &str, least: usize| name.len() >= least && option.starts_with(name);
        // What to run at the other end, which for a folder of this machine is
        // here.
        let runs = matches!(command.as_str(), "fetch" | "ls-remote") && (short_for("--upload-pack", "--u".len()) || short_for("--exec", "--exe".len()));
        if runs {
            return refused(name);
        }
        // (`--re` is no other option's name, whatever it may be short for.)
        let into = short_for("--recurse-submodules", "--r".len()) && !matches!(value, Some("no" | "false"));
        if into || (command == "describe" && (short_for("--dirty", "--di".len()) || short_for("--broken", "--b".len()))) {
            return refused(&arg);
        }
        let takes_back = short_for("--ext-diff", "--ext".len()) || short_for("--textconv", "--textc".len()) || (short_for("--ignore-submodules", "--ignore-".len()) && !matches!(value, None | Some("all" | "dirty"))) || short_for("--no-ignore-submodules", "--no-ignore-".len()) || (short_for("--submodule", "--sub".len()) && value != Some("short")) || (command == "cat-file" && name.starts_with("--filt"));
        if takes_back {
            return refused(&arg);
        }
    }
    let more: &[&str] = match command.as_str() {
        "diff" | "diff-index" | "diff-files" | "diff-tree" | "show" | "log" | "whatchanged" => &["--no-ext-diff", "--no-textconv", "--ignore-submodules=dirty"],
        "status" => &["--ignore-submodules=dirty"],
        // Else it ends by saying what is changed, as `git diff` would.
        "checkout" | "switch" => &["--quiet"],
        _ => &[],
    };
    let mut out: Vec<OsString> = args.iter().map(|arg| arg.as_ref().to_owned()).collect();
    let after = (at + 1).min(out.len());
    out.splice(after..after, more.iter().map(OsString::from));
    Ok(out)
}

/// Where in a working tree a command may come upon another repository and
/// open its refs, to say which commit it is on: at any path git tracks (a
/// submodule's, or a file's that is a folder now), or at one it does not too.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Looks<'a> {
    Nowhere,
    Tracked,
    /// There, and at any path tracked by the commits these name.
    Source(Vec<String>),
    /// There, and at these paths, each ended by a NUL.
    Named(&'a [u8]),
    /// Everywhere, but in what is ignored where `ignored` is false.
    Everywhere { ignored: bool },
    /// Everywhere, and at any path tracked by `HEAD` or by a commit one of
    /// `words` names: a listing of what is there now does not go into another
    /// repository, in which such a path may be. (`branches`:
    /// [`Confined::commits`].)
    Moves { words: Vec<String>, branches: bool },
}

impl<'a> Looks<'a> {
    /// Those known not to, by name; any other is taken to look everywhere.
    /// `literal`: what it is told on its stdin, if a path there is that path
    /// and no pattern.
    fn of<S: AsRef<OsStr>>(command: &str, rest: &[S], literal: Option<&'a [u8]>) -> Looks<'a> {
        let options = || rest.iter().map(|arg| arg.as_ref().to_string_lossy()).take_while(|arg| arg != "--").filter(|arg| arg.starts_with('-'));
        let has = |all: &[&str]| options().any(|arg| all.contains(&&*arg));
        let only = |all: &[&str]| options().all(|arg| all.contains(&&*arg));
        let moves = |branches: bool| {
            let words = rest.iter().map(|arg| arg.as_ref().to_string_lossy()).take_while(|arg| arg != "--").filter(|arg| !arg.starts_with('-'));
            Looks::Moves { words: words.map(|word| word.into_owned()).collect(), branches }
        };
        match command {
            // (`check-attr` is among them for the one attribute it is asked
            // here, `filter`. Asked for `builtin_objectmode`, a git from 2.44
            // on opens a nested repository's `HEAD`: a caller that asks for any
            // other is to have it looked for.)
            "" | "branch" | "bundle" | "cat-file" | "check-attr" | "check-ignore" | "clean" | "commit-tree" | "config" | "count-objects" | "diff-tree" | "fetch" | "for-each-ref" | "hash-object" | "index-pack" | "log" | "ls-remote" | "ls-tree" | "merge-base" | "pack-objects" | "pack-refs"
            | "remote" | "rev-list" | "rev-parse" | "show" | "show-ref" | "symbolic-ref" | "tag" | "update-ref" | "var" | "verify-pack" | "worktree" | "write-tree" => Looks::Nowhere,
            // `--modified` looks, alone or among short ones (`-cm`).
            "ls-files" if !options().any(|arg| arg.starts_with("--m") || (!arg.starts_with("--") && arg.contains('m'))) => Looks::Nowhere,
            // Its options hold for the paths after them alone.
            "update-index" if only(&["--force-remove", "-z", "--stdin"]) && rest.iter().map(|arg| arg.as_ref()).find(|arg| *arg != "-z" && *arg != "--stdin").is_some_and(|first| first == "--force-remove") => Looks::Nowhere,
            "read-tree" if options().next().is_none() => Looks::Nowhere,
            "status" | "diff" | "diff-files" | "diff-index" | "ls-files" => Looks::Tracked,
            "read-tree" | "reset" => moves(false),
            "checkout" | "switch" => moves(true),
            // What it restores may be tracked by its source alone.
            "restore" => match sources(rest) {
                Ok(named) if named.is_empty() => Looks::Tracked,
                Ok(named) => Looks::Source(named),
                // (Refused before: [`guarded`].)
                Err(_) => Looks::Everywhere { ignored: true },
            },
            "add" if has(&["-u", "--update"]) && only(&["-u", "--update"]) => Looks::Tracked,
            "add" => {
                const NAMED: [&str; 2] = ["--pathspec-from-file=-", "--pathspec-file-nul"];
                let all_named = NAMED.iter().all(|arg| has(&[arg])) && rest.iter().all(|arg| arg.as_ref() == "-f" || NAMED.iter().any(|named| arg.as_ref() == *named));
                match literal {
                    Some(paths) if all_named => Looks::Named(paths),
                    // (Any other option may be a `--force`.)
                    _ => Looks::Everywhere { ignored: !only(&["-A", "--all", "--ignore-errors", NAMED[0], NAMED[1]]) },
                }
            }
            _ => Looks::Everywhere { ignored: true },
        }
    }
}

/// A git command as it is to be run in a folder someone else may write. Kept
/// until git has ended, then [`Held::finish`]ed, whether it succeeded or not
/// (dropped before that, it is finished then, unsaid).
#[derive(Debug)]
pub struct Held {
    pub args: Vec<OsString>,
    /// Set over the caller's own; one with no value is taken away. A
    /// `GIT_INDEX_FILE` or `GIT_OBJECT_DIRECTORY` of the caller's own is set
    /// after them, but no `GIT_CONFIG_COUNT`: it may be here, with what it
    /// counts, and a caller gives git a setting by `-c`.
    pub env: Vec<(&'static str, Option<OsString>)>,
    confined: Option<Confined>,
    /// The repository an `init` makes.
    made: Option<Made>,
    /// Its answer names folders.
    says_where: bool,
    finished: AtomicBool,
    writes: Option<Vec<Folder>>,
    reads: Option<Vec<Folder>>,
}

/// What a run is kept to.
#[derive(Clone, Copy)]
struct Keep<'a> {
    /// The folder, a path as it really is.
    within: &'a Path,
    /// It only reads there, and no more than that.
    reading: bool,
    /// How the system keeps the gits run here to that ([`By`]).
    wall: Option<&'a Wall<'a>>,
}

/// `args` (git's own options, a command and its arguments) for the git at
/// `git`, run in `dir`: without the config of the repository `dir` is in, if
/// any. Refused where that repository is not whole in itself ([`find_repo`],
/// [`contained`]), or another in its working tree the command may open is
/// not ([`Confined::nested`]). Blocking, for a few milliseconds; for a command
/// that looks at the working tree, about as long as a `git status` there. Where
/// folders of a repository go as it is looked through, it is looked through up
/// to [`LOOKS_MOST`] times, with 0.62 s of waiting in all: for each repository
/// that is looked at. Refused where one of three things takes more than
/// [`LISTED_WAIT`] in all: that repository to be found and looked through, those
/// in the working tree to be looked for, and git to list what is asked of it for
/// both.
///
/// `config` is only asked one setting (`--get`), and is answered without the
/// repository's includes.
///
/// `git` is what the caller then starts, [`program`]: by a bare name it would
/// be looked for in `dir` as well, where `PATH` has a relative entry. (So would
/// the programs git starts: [`Held::env`] has a `PATH` without one.)
pub fn hold<S: AsRef<OsStr>>(git: &Path, dir: &Path, args: &[S]) -> Result<Held, String> {
    hold_with(git, dir, args, &[], None)
}

/// [`hold`] for a caller that keeps to the folder `within` (a path as it
/// really is), which `dir` was in when it looked: refused where the repository
/// `dir` is in now is not in `within` (nor `within` in it), or a file git may
/// write there is another folder's too (a hard link), and git is to write in
/// the folders of [`Held::writes`] alone, and to read in those of
/// [`Held::reads`], beside the system's own. An `init` makes nothing but the
/// repository, in `dir` as it is by its own path (and in a folder of ours: what
/// it reads is not held).
///
/// The caller has the system keep git to those: nothing here does. A link put
/// in a folder's place after this looked is then followed out of none of them.
/// A hard link put there after is not seen: it is no way out for one who can
/// make none to a file outside (a VM's guest, a program the system keeps to
/// `within`). On Windows none is seen, before or after: a file is not asked how
/// many names it has there.
///
/// The member's own config and attributes are told to git in files of ours:
/// all but what has to do with a network ([`NOT_TOLD`]), so no remote that asks
/// who it is is reached by such a run, and `gitdir:` conditions where there are
/// `onbranch:` ones ([`member_config`]). What else a setting names is not there
/// for git to read: a filter whose program is in the member's home folder
/// fails, and with it a `status` or a `checkout` that needs it.
pub fn hold_within<S: AsRef<OsStr>>(git: &Path, within: &Path, dir: &Path, args: &[S]) -> Result<Held, String> {
    held_in(git, dir, args, &[], None, Some(Keep { within, reading: false, wall: None }))
}

/// [`hold_within`] for a caller that has the system keep git to its folders by
/// `wall`: so are the gits run here to look for other repositories, between
/// the look through this one and the run itself.
pub fn hold_within_walled<S: AsRef<OsStr>>(git: &Path, within: &Path, dir: &Path, args: &[S], wall: &Wall<'_>) -> Result<Held, String> {
    held_in(git, dir, args, &[], None, Some(Keep { within, reading: false, wall: Some(wall) }))
}

/// [`hold_within`] for a run that only reads, and whose caller passes on what
/// it says: git is to write in none of the repository's folders. (So a file in
/// them that is another folder's too is no matter.)
pub fn hold_reading<S: AsRef<OsStr>>(git: &Path, within: &Path, dir: &Path, args: &[S]) -> Result<Held, String> {
    held_in(git, dir, args, &[], None, Some(Keep { within, reading: true, wall: None }))
}

/// [`hold_reading`], as [`hold_within_walled`] is to [`hold_within`].
pub fn hold_reading_walled<S: AsRef<OsStr>>(git: &Path, within: &Path, dir: &Path, args: &[S], wall: &Wall<'_>) -> Result<Held, String> {
    held_in(git, dir, args, &[], None, Some(Keep { within, reading: true, wall: Some(wall) }))
}

/// [`hold`] for a run the caller gives variables of its own (`env`, set after
/// [`Held::env`]) that say which index or objects git reads: what that index
/// tracks is looked at, not what the repository's own does. `stdin` is all it
/// will be told there, where the caller has it: an `add` of the files named
/// in it, and literally (`GIT_LITERAL_PATHSPECS`), looks at no others.
pub fn hold_with<S: AsRef<OsStr>>(git: &Path, dir: &Path, args: &[S], env: &[(OsString, OsString)], stdin: Option<&[u8]>) -> Result<Held, String> {
    held_in(git, dir, args, env, stdin, None)
}

fn held_in<S: AsRef<OsStr>>(git: &Path, dir: &Path, args: &[S], env: &[(OsString, OsString)], stdin: Option<&[u8]>, keep: Option<Keep<'_>>) -> Result<Held, String> {
    let git = resolved(git);
    let git = git.as_path();
    let word = |at: usize| args.get(at).and_then(|arg| arg.as_ref().to_str());
    let at = command_at(args).unwrap_or(args.len());
    let command = word(at).unwrap_or_default();
    let held = |args: Vec<OsString>, env, confined, writes, reads| Held { writes, reads, args, env, confined, made: None, says_where: ["rev-parse", "worktree"].contains(&command), finished: AtomicBool::new(false) };
    // (These two make a repository, by the member's own config: but one git
    // can then be run in, [`refs_elsewhere`].)
    if ["init", "clone"].contains(&command) {
        if keep.is_some_and(|keep| keep.reading) {
            return Err(not_with(&format!("{command}, where it only reads,")));
        }
        return making(dir, args, at, keep.map(|keep| keep.within));
    }
    let args = &guarded(args, at)?[..];
    let word = |at: usize| args.get(at).and_then(|arg| arg.to_str());
    let asks = match command {
        "remote" | "fetch" => Asks::Remotes,
        "config" => match (at + 1..args.len()).filter(|at| !matches!(word(*at), Some("--no-includes" | "--local"))).collect::<Vec<_>>()[..] {
            [get, key] if word(get) == Some("--get") => Asks::Key(word(key).unwrap_or_default()),
            _ => return Err("git config is only asked one setting there".into()),
        },
        "branch" | "checkout" | "switch" | "worktree" => Asks::Upstreams,
        _ if args.iter().any(|arg| arg.as_encoded_bytes().windows(2).any(|two| two == b"@{")) => Asks::Upstreams,
        _ => Asks::Nothing,
    };
    let adds = (command == "worktree" && word(at + 1) == Some("add")).then(|| {
        let mut rest = args[at + 2..].iter();
        while let Some(arg) = rest.next() {
            match arg.to_str() {
                Some("-b" | "-B" | "--reason") => drop(rest.next()),
                Some("--") => return rest.next().map(|at| dir.join(at)),
                Some(option) if option.starts_with('-') => {}
                _ => return Some(dir.join(arg)),
            }
        }
        None
    });
    // (Of one said twice the last is git's, as `Command::envs` has it.)
    let literal = stdin.filter(|_| env.iter().rev().find(|(var, _)| var == "GIT_LITERAL_PATHSPECS").is_some_and(|(_, value)| value == "1"));
    let looks = Looks::of(command, args.get(at + 1..).unwrap_or_default(), literal);
    Ok(match Confined::open(git, dir, asks, adds.flatten(), keep, command)? {
        Some(confined) => {
            let reads = keep.map(|keep| confined.reads(keep.within)).transpose()?;
            let kept = match (keep.and_then(|keep| keep.wall), &reads) {
                (Some(wall), Some(reads)) => Some((wall, &reads[..], Folder::open(&confined.outer.0).map_err(|e| not_told(&confined.outer.0, &e))?)),
                _ => None,
            };
            confined.nested(&looks, &By { env, kept })?;
            let writes = keep.map(|keep| confined.writes(command, keep.within)).transpose()?;
            held(args.to_vec(), confined.env(), Some(confined), writes, reads)
        }
        // In none: said by git, which finds none made since either.
        None => {
            let mut env = scrubbed();
            env.push(("GIT_DIR", Some("/dev/null/none".into())));
            let mut reads = None;
            if let Some(keep) = keep {
                env.extend([("GIT_CONFIG_NOSYSTEM", Some("1".into())), ("GIT_CONFIG_SYSTEM", None), ("GIT_CONFIG_GLOBAL", Some("/dev/null".into()))]);
                if cfg!(not(target_os = "macos")) {
                    env.extend([("HOME", Some("/dev/null/none".into())), ("XDG_CONFIG_HOME", Some("/dev/null/none".into()))]);
                }
                reads = Some(vec![Folder::open(keep.within).map_err(|e| not_told(keep.within, &e))?]);
            }
            held(args.to_vec(), env, None, keep.map(|_| Vec::new()), reads)
        }
    })
}

impl Held {
    /// Whether a repository was found for git to run in. Where one was, git's
    /// "not a git repository" is of that one, damaged (its `HEAD` says nothing,
    /// say), not that the folder is in none. (Of no `init` or `clone`, which
    /// make theirs.)
    pub fn in_repository(&self) -> bool {
        self.confined.is_some()
    }

    /// The folders this run of git writes in, held open, for the caller to
    /// have the system keep it to them: git goes by paths, any of which may
    /// be a link elsewhere by the time it does. Of [`hold_within`] and
    /// [`hold_reading`] alone.
    pub fn writes(&self) -> Option<&[Folder]> {
        self.writes.as_deref()
    }

    /// The folders this run of git reads in, held open as [`Held::writes`]
    /// are, for the caller to have the system keep it to them, those it writes
    /// in and what it needs of the system's. Of [`hold_within`] and
    /// [`hold_reading`] alone, and of no `init`, which is run in a folder of
    /// ours.
    pub fn reads(&self) -> Option<&[Folder]> {
        self.reads.as_deref()
    }

    /// Gives `command` its arguments and variables.
    pub fn apply(&self, command: &mut Command) {
        give(command.args(&self.args), &self.env);
    }

    /// Once git has ended: what it wrote is put in its place. Its words,
    /// about the repository again.
    ///
    /// An `init`'s repository is there only from now on, or this says why not.
    /// git's own words of it are not passed on, made or not: it is not where
    /// they say.
    pub fn finish(&self, said: &str) -> Result<String, String> {
        if let Some(made) = &self.made {
            if !self.finished.swap(true, Ordering::AcqRel) {
                made.settle()?;
            }
            return Ok(String::new());
        }
        let Some(confined) = &self.confined else { return Ok(said.to_owned()) };
        if !self.finished.swap(true, Ordering::AcqRel) {
            confined.settle()?;
        }
        Ok(String::from_utf8_lossy(&confined.named(said.as_bytes())).into_owned())
    }

    /// What of `said`, git's words as [`Held::finish`] gives them, a caller
    /// that keeps to `within` may pass on; none where that is all of it.
    ///
    /// git goes to the repository by its path, which may be a link elsewhere by
    /// then: to a checkout whose `.git` is a file, say, whose words on where it
    /// leads git repeats. So where a path is in neither the repository, nor
    /// `within`, nor what git was given, only the line that names it is told,
    /// and that up to there.
    ///
    /// For a git run in the C locale (`LC_ALL=C`): what it says of a `.git` that
    /// leads to no repository is known by its words ([`before_elsewhere`]).
    pub fn told(&self, said: &str, within: &Path) -> Option<String> {
        let repo = &self.confined.as_ref()?.repo;
        let text = |path: &Path| slashed(&plain(path).to_string_lossy(), cfg!(windows));
        let main = repo.common_dir.parent().filter(|_| repo.common_dir.ends_with(".git"));
        let own: Vec<String> = [Some(within), repo.work_tree.as_deref(), Some(&repo.git_dir), Some(&repo.common_dir), main].into_iter().flatten().map(text).collect();
        let given: Vec<String> = self.args.iter().map(Path::new).filter(|arg| arg.is_absolute()).map(text).collect();
        said.lines().find_map(|line| before_elsewhere(line, &own, &given, cfg!(windows))).map(|told| format!("{told} (a place that is not this repository's)"))
    }

    /// Its answer, about the repository again where it is asked of a folder.
    pub fn answer(&self, out: Vec<u8>) -> Vec<u8> {
        if let Some(made) = &self.made {
            return made.named(&out);
        }
        match &self.confined {
            Some(confined) if self.says_where => confined.named(&out),
            _ => out,
        }
    }
}

/// A path's text with `/` alone between its parts, as long as it was.
fn slashed(text: &str, windows: bool) -> String {
    if windows { text.replace('\\', "/") } else { text.to_owned() }
}

/// What `line`, of git's words, says before it names a path that is neither in
/// one of the folders `own` nor one of `given` (as [`slashed`] has them); none
/// where it names no such path. `windows`: where a path is by a drive's letter.
///
/// Whatever may be such a path is taken for one, as is any that goes up. So is
/// all that comes after git's word that a `.git` leads to no repository: that
/// file's own, put after the folder it is in where it is not a full path.
fn before_elsewhere<'a>(line: &'a str, own: &[String], given: &[String], windows: bool) -> Option<&'a str> {
    const LEADS_TO: &str = "not a git repository: ";
    let in_name = |c: char| c.is_alphanumeric() || "._-+@~%".contains(c);
    let text = slashed(line, windows);
    let led = text.find(LEADS_TO).map(|at| at + LEADS_TO.len());
    let mut from = 0;
    let named = loop {
        let Some(slash) = text[from..].find('/').map(|at| from + at) else { break None };
        from = slash + 1;
        let before = &text[..slash];
        // The name before it, as far as it is surely one.
        match &before[before.trim_end_matches(in_name).len()..] {
            "" => {}
            ".." => break Some(slash - 2),
            _ => continue,
        }
        // (Else it is in a path: after a name that ends so, `[slug]` or `(a)`.)
        if !before.chars().next_back().is_none_or(|c| c.is_whitespace() || "'\"`:=([{<".contains(c)) {
            continue;
        }
        // (`C:/`, and neither `http:/` nor `\u{e9}:/`.)
        let drive = before.strip_suffix(|c| c == ':').and_then(|rest| rest.strip_suffix(|c: char| c.is_ascii_alphabetic())).filter(|rest| windows && !rest.ends_with(in_name));
        let start = drive.map_or(slash, str::len);
        let quote = text[..start].chars().next_back().filter(|c| matches!(c, '\'' | '"'));
        // A folder is followed by what is in it. (After a space may be more of
        // the name of another one, which git does not quote each time.)
        let is_own = |rest: &str| rest.is_empty() || rest.starts_with('/') || quote.is_some_and(|quote| rest.starts_with(quote));
        let is_given = |rest: &str| is_own(rest) || rest.starts_with([' ', ':']);
        let after = |path: &String| text[start..].strip_prefix(path.as_str());
        let ours = own.iter().filter(|path| after(path).is_some_and(is_own)).chain(given.iter().filter(|path| after(path).is_some_and(is_given))).map(String::len).max();
        match ours.filter(|_| !text[start..].contains("/..")) {
            // (Past what comes after it, which begins no other.)
            Some(len) => from = text.len().min(start + len + 1),
            None => break Some(start),
        }
    };
    // (`text` is as long as `line`, part for part.)
    let end = [led, named].into_iter().flatten().min()?;
    Some(line[..end].trim_end_matches([' ', '\'', '"', ':']))
}

impl Drop for Held {
    fn drop(&mut self) {
        // git was ended, or its caller stopped waiting: a worktree it made
        // must not be left naming a folder that goes now. (A repository half
        // made goes with its folder.)
        if let (Some(confined), false) = (&self.confined, *self.finished.get_mut()) {
            let _ = confined.settle();
        }
    }
}

#[cfg(test)]
mod tests;
