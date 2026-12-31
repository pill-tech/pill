//! A file on a node saved back crash-safe: its version read
//! ([`stat_file`]), a save staged beside it a chunk at a time
//! ([`StageStore`]), and committed ([`commit_staged`]) only if the file is
//! still the version the saver last saw (`expected_version`) and no newer
//! editing lease has written it since (`lease_epoch`). What a save replaces
//! is kept first ([`list_history`]), and putting it back ([`restore_snapshot`])
//! is a save of its own, so it can be undone the same way.
//!
//! How a save stays whole whatever stops it:
//!
//! - It is staged in the file's own folder (`.pill-stage-<random>.tmp`, only
//!   the node's user may read it, named apart from the stage's token), so it
//!   is put in place by a rename on the same drive: at once and whole, never
//!   a copy cut short. Its bytes are synced to disk before it is committed,
//!   and the folder after. A stage belongs to the caller that began it, and
//!   no descriptor is held open between its chunks; each time it is opened
//!   it must still be the same file, holding what was staged.
//! - Each file has a folder of its own in the node's history folder (by the
//!   SHA-256 of its path as the drive spells it), holding a journal (the
//!   newest lease that wrote it, what was kept, and a commit under way)
//!   replaced whole each time (written aside, synced, renamed), and the
//!   versions kept. A commit is journaled before the file is replaced; the
//!   rename is the commit point. One a crash cut off is settled the next
//!   time the file's history is opened: kept if the file holds it or its
//!   staged save is gone (the rename happened), undone only while the
//!   staged save is still there. A version kept is never dropped on a guess.
//! - Just before the rename the file is looked at once more (its drive,
//!   inode, size and last change, as captured): one another program saved
//!   meanwhile is a conflict, never overwritten.
//! - One commit at a time for each file, on this node: a lock in this
//!   process, and on Unix an advisory lock (`flock`) on the file's history
//!   folder for every process.
//! - Bounded: saves staged at once ([`StageLimits`]), the size of a version
//!   kept and the bytes kept per file, and the size of a file a stat hashes.
//!
//! A file is reached by its name in its folder held open ([`Within`]), the
//! very folder that was checked: a link put on the way to it meanwhile leads
//! nothing here elsewhere. And it is told by what it is as well as by its
//! path: one of Pill's own records or keys under another name (a hard link)
//! is neither read, kept, changed nor moved ([`WriteTarget::walled`]).
//!
//! What may be written is what may be read ([`Places`]), and less: never a
//! path that holds keys, logins or Pill's own state ([`crate::denied`]),
//! never through a link (the file itself a link is refused; its folder is
//! resolved and checked again just before the commit), never a folder, a
//! pipe or a device, never a name that could be a staged save's (in any
//! case), and, for an agent's write, never a file whose name says it holds
//! secrets (`.env`, `*.pem`, `id_ed25519`, ...). A member's own write
//! ([`target_unrestricted`]) is held to the same folders never read.

use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use sha2::{Digest, Sha256};

use pill_proto::node_files::{
    snapshot_id_ok, stage_token_ok, write_text_ok, WRITE_ACTOR_CHARS_MOST, WRITE_NOTE_CHARS_MOST,
};
pub use pill_proto::node_files::{
    FileCommitOutcome as CommitOutcome, FileVersion, SnapshotEntry, HISTORY_BYTES_PER_FILE,
    SNAPSHOTS_PER_FILE, SNAPSHOTS_PER_FILE_MOST, SNAPSHOT_BYTES_MOST, STAGES_MOST,
    STAGES_PER_ACTOR, STAGES_PER_TARGET, STAGE_CHUNK_MOST, STAGE_SIZE_MOST, STAT_HASH_MOST,
};

use crate::{denied, expand, now_millis, Kept, Places, Walls};

mod within;

use within::{Kind, Within};

/// A staged save's name: this, a random name, then [`STAGE_SUFFIX`].
pub const STAGE_PREFIX: &str = ".pill-stage-";
pub const STAGE_SUFFIX: &str = ".tmp";
/// How old a staged save left in a folder is before it is taken as given
/// up and removed ([`prune_stale_stages_in`]).
pub const STALE_STAGE_AGE: Duration = Duration::from_secs(24 * 60 * 60);
/// How long a stage sits untouched before another caller's begin may drop
/// it to make room on a full node ([`StageStore::begin`]).
pub const STAGE_IDLE_EVICT: Duration = Duration::from_secs(10 * 60);
/// How long a caller's save of a file sits untouched before its own new
/// save of the same file may take its place ([`StageLimits::give_way_idle`]).
pub const STAGE_GIVE_WAY_IDLE: Duration = Duration::from_secs(30);
/// How much of a file is read at once to hash or copy it.
const CHUNK: usize = 64 << 10;
/// How much of a file's start its type is sniffed from.
const SNIFF_HEAD: usize = 64 << 10;
/// The journal's first line: its format.
const JOURNAL_HEAD: &str = "pill-write-journal 1";
const JOURNAL: &str = "journal";
const SNAPSHOTS: &str = "snapshots";

// --- errors -----------------------------------------------------------------------

/// Why a write did not happen. A conflict or a stale lease is no error: it
/// is a [`CommitOutcome`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WriteError {
    /// Pill refuses it: outside the places, a secret, a link, not a file.
    Refused(String),
    /// No save is staged under that token for that caller (never, dropped
    /// since, or another caller's).
    NoStage,
    /// A chunk that does not start where the save staged so far ends.
    BadOffset { expected: u64 },
    /// More than a staged save may hold.
    TooLarge { most: u64 },
    /// As many saves are staged as may be at once (on the node, by the
    /// caller, or for the file).
    TooManyStages { most: usize },
    /// The file a commit would replace is larger than a version kept may be,
    /// and the saver did not say to replace it without one.
    SnapshotTooLarge { size: u64, most: u64 },
    /// The staged file is no longer what was staged (replaced, grown, cut
    /// or gone): the save is dropped.
    StageChanged,
    /// The staged bytes are not the hash the saver named.
    HashMismatch { staged: String },
    /// No such version is kept of the file.
    NoSnapshot(String),
    /// What the system said.
    Io(String),
}

impl std::fmt::Display for WriteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            WriteError::Refused(why) | WriteError::Io(why) => f.write_str(why),
            WriteError::NoStage => f.write_str("no save is staged under that token"),
            WriteError::BadOffset { expected } => {
                write!(f, "the next chunk starts at byte {expected}")
            }
            WriteError::TooLarge { most } => write!(f, "a save holds at most {most} bytes"),
            WriteError::TooManyStages { most } => write!(
                f,
                "{most} saves are staged already: finish or drop one first"
            ),
            WriteError::SnapshotTooLarge { size, most } => {
                write!(f, "the file is {size} bytes, more than the {most} kept of a version: save without a snapshot to replace it anyway")
            }
            WriteError::StageChanged => {
                f.write_str("the staged save was changed by something else, and is dropped")
            }
            WriteError::HashMismatch { staged } => {
                write!(f, "the staged bytes hash to {staged}, not the hash named")
            }
            WriteError::NoSnapshot(id) => write!(f, "no version {id} is kept of that file"),
        }
    }
}

impl std::error::Error for WriteError {}

fn io(shown: impl std::fmt::Display, err: std::io::Error) -> WriteError {
    WriteError::Io(format!("{shown}: {err}"))
}

// --- what may be written -----------------------------------------------------------

/// A file a save may be written to: its folder resolved (links followed)
/// and held to what the request may write, its own name never a link, and,
/// when it is there, spelled as its drive spells it (so `Report.xlsx` and
/// `report.xlsx` on a drive that does not tell case apart are one file, with
/// one lock, one lease and one history).
#[derive(Clone, Debug)]
pub struct WriteTarget {
    path: PathBuf,
    parent: PathBuf,
    shown: String,
    /// What it is held to by what the file really is ([`WriteTarget::walled`]).
    walls: Option<Arc<Walls>>,
}

/// The same file, named the same way: the walls it is held to are its
/// caller's, not its own.
impl PartialEq for WriteTarget {
    fn eq(&self, other: &WriteTarget) -> bool {
        (&self.path, &self.parent, &self.shown) == (&other.path, &other.parent, &other.shown)
    }
}

impl Eq for WriteTarget {}

impl WriteTarget {
    /// This target, held to `walls` by what the file there really is, each
    /// time it is opened: one they keep ([`Walls::keeps`]) under another name
    /// is refused, whatever its path.
    #[must_use]
    pub fn walled(mut self, walls: Arc<Walls>) -> WriteTarget {
        self.walls = Some(walls);
        self
    }

    /// Refused when the file there now is one its walls keep. For what is
    /// said of a file without opening it (its history).
    pub fn check_walls(&self) -> Result<(), WriteError> {
        let Some(walls) = &self.walls else { return Ok(()) };
        let within = self.folder()?;
        match within.kept(self.name(), walls) {
            Ok(None) => Ok(()),
            Ok(Some(kept)) => Err(kept_off(&self.shown, kept)),
            Err(err) => Err(io(&self.shown, err)),
        }
    }

    /// Its name in its folder.
    fn name(&self) -> &OsStr {
        self.path.file_name().unwrap_or_default()
    }

    /// Its folder, held open.
    fn folder(&self) -> Result<Within, WriteError> {
        open_folder(&self.parent, &self.shown)
    }

    /// The file, in its folder held open, opened to read: none when nothing
    /// is there; refused when it is no plain file, or one its walls keep.
    fn open(&self, within: &Within) -> Result<Option<File>, WriteError> {
        let file = match within.read(self.name()) {
            Ok(file) => file,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(io(&self.shown, err)),
        };
        if !file.metadata().map_err(|err| io(&self.shown, err))?.is_file() {
            return Err(WriteError::Refused(format!("{} is not a file", self.shown)));
        }
        if let Some(kept) = self.walls.as_ref().and_then(|walls| walls.keeps(&file)) {
            return Err(kept_off(&self.shown, kept));
        }
        Ok(Some(file))
    }

    /// The file, in its resolved folder.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Its folder, resolved.
    pub fn parent(&self) -> &Path {
        &self.parent
    }

    /// The path as the request named it, the only one said back.
    pub fn shown(&self) -> &str {
        &self.shown
    }
}

/// The most links followed on the way to a path ([`leads_to`]): no fewer
/// than any system follows itself (Linux 40, macOS 32), so what a system
/// would reach is always known here.
const LINKS_MOST: usize = 40;

/// The most places a path may pass through and leave again by a `..`
/// ([`leads_to`]): each is held to what may be told of, with looks at the disk,
/// and links made for it could name tens of thousands.
const LEFT_MOST: usize = 256;

/// What a place on the way to a path is to it ([`Leads::steps`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Passed through, and left again by a `..`.
    Left,
    /// A link followed, by where it lies itself. Not where the path lies: one
    /// may lead into an allowed folder from outside it (a Mac's `/tmp`, a
    /// person's shortcut), so it is held only to what is closed to all.
    Link,
    /// A link that leads nowhere, or in a circle: that it is one is told by
    /// why the path could not be resolved.
    Astray,
    /// Where the path leads: the last.
    At,
}

/// Where a path leads ([`leads_to`]), whether or not anything is there.
#[derive(Debug)]
pub struct Leads {
    at: PathBuf,
    by: Vec<(Step, PathBuf)>,
    /// Why it could not be resolved, when it could not.
    failed: Option<std::io::Error>,
    /// Given up on before its end ([`Leads::cut`]).
    cut: bool,
}

impl Leads {
    /// Every place to hold to what may be told of or written, before anything
    /// is said of what is there, in the order the way comes to them. The first
    /// one refused is then the same whatever is there, and so is what is said.
    pub fn steps(&self) -> impl Iterator<Item = (Step, &Path)> {
        self.by.iter().map(|(step, at)| (*step, at.as_path())).chain([(Step::At, self.at.as_path())])
    }

    /// Where it leads: resolved, or as far as it is there, the rest as named.
    pub fn at(&self) -> &Path {
        &self.at
    }

    /// Whether the way was given up on, for too many links or places on it
    /// ([`LINKS_MOST`], [`LEFT_MOST`]): it is then not resolved, and
    /// [`Leads::at`] is where it was left, which may be a link not followed.
    /// Nothing is looked at by a name put after that one, nor after any of its
    /// [`Leads::steps`]: the system would follow the link, and say what is past
    /// it.
    pub fn cut(&self) -> bool {
        self.cut
    }

    /// Where it leads, there and resolved, else what the system said. Only
    /// once its [`Leads::steps`] are none of them refused.
    fn found(self) -> std::io::Result<PathBuf> {
        match self.failed {
            None => Ok(self.at),
            Some(err) => Err(err),
        }
    }
}

/// Where `path` (a full path) leads, every link followed: resolved when it is
/// there, and when it is not (nothing there, a file on the way, a link that
/// leads nowhere, links that lead in a circle, a folder that may not be
/// looked into), as far as it is, the rest as named. So a path is held to
/// where it lies the same way whatever is there, or not, and why it could not
/// be resolved is said only where that may be known.
///
/// Beside it, the places the way there says something of too ([`Step`]): a
/// folder named and left again by a `..` (`<theirs>/<name>/../../mine` leads to
/// `mine` only while `<name>` is a folder), and every link followed.
pub fn leads_to(path: &Path) -> Leads {
    leads_within(path, LINKS_MOST)
}

/// [`leads_to`], following no more than `most` links.
fn leads_within(path: &Path, most: usize) -> Leads {
    let as_it_is = |at: PathBuf| std::fs::canonicalize(&at).unwrap_or(at);
    let (mut at, mut failed) = (PathBuf::new(), None);
    // Each place once, in the order the way comes to them.
    let mut by: Vec<(Step, PathBuf)> = Vec::new();
    let mut left = std::collections::HashSet::new();
    let mut links = 0usize;
    // How many names deep `at` is since the path, or the last link, began.
    let mut named = 0usize;
    let mut rest = path.to_path_buf();
    // Given up on, for too much on the way: `by` does not have all of it, so
    // nothing past there is looked at, nor the system asked, which may follow
    // more (Windows 63 links, an `absent\..` before them dropped as written).
    let mut cut = false;
    loop {
        let mut parts = rest.components();
        let Some(part) = parts.next() else { break };
        let mut after = parts.as_path().to_path_buf();
        match part {
            Component::Prefix(_) | Component::RootDir => at.push(part.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                if failed.is_none() && !at.is_dir() {
                    failed = Some(std::io::Error::from(std::io::ErrorKind::NotADirectory));
                }
                if named > 0 {
                    if left.insert(at.clone()) {
                        if left.len() > LEFT_MOST {
                            // (Where it stops is held to as where it leads.)
                            at = as_it_is(at);
                            failed.get_or_insert_with(too_many_links);
                            cut = true;
                            break;
                        }
                        let place = (Step::Left, as_it_is(at.clone()));
                        if !by.contains(&place) {
                            by.push(place);
                        }
                    }
                    named -= 1;
                }
                at.pop();
            }
            Component::Normal(name) => {
                let next = at.join(name);
                let link = std::fs::symlink_metadata(&next).and_then(|is| match is.is_symlink() {
                    true => std::fs::read_link(&next).map(Some),
                    false => Ok(None),
                });
                let err = match link {
                    Ok(None) => {
                        // (Past what is not there, a `..` may lead back to
                        // what is.)
                        at = if failed.is_some() { as_it_is(next) } else { next };
                        named += 1;
                        None
                    }
                    Ok(Some(to)) => {
                        if links == most {
                            // (Where it stops is held to as where it leads: by
                            // that link, not by what it leads to.)
                            at = as_it_is(at).join(name);
                            failed.get_or_insert_with(too_many_links);
                            cut = true;
                            break;
                        }
                        links += 1;
                        let link = (Step::Link, as_it_is(at.clone()).join(name));
                        if !by.contains(&link) {
                            by.push(link);
                        }
                        after = to.join(after);
                        named = 0;
                        None
                    }
                    Err(err) => Some(err),
                };
                if let Some(err) = err {
                    if failed.is_none() {
                        at = as_it_is(at);
                        failed = Some(err);
                    }
                    at.push(name);
                    named += 1;
                }
            }
        }
        rest = after;
    }
    if !cut {
        match std::fs::canonicalize(path) {
            // Resolved by the system when it is there, as its drive spells it.
            Ok(real) => return Leads { at: real, by, failed: None, cut },
            // In the system's own words, which may differ from what stopped the
            // walk: a `..` out of a file, or (as some systems say it) out of a
            // folder shut before what is missing.
            Err(err) => failed = Some(err),
        }
    }
    // (Given up on, each link leads nowhere here: whether the system gets
    // somewhere by one would say what is past where the way was left.)
    for (step, place) in &mut by {
        if *step == Step::Link && (cut || std::fs::canonicalize(place).is_err()) {
            *step = Step::Astray;
        }
    }
    Leads { at, by, failed, cut }
}

/// What the system says of links that lead in a circle.
fn too_many_links() -> std::io::Error {
    #[cfg(unix)]
    {
        std::io::Error::from_raw_os_error(libc::ELOOP)
    }
    #[cfg(not(unix))]
    {
        std::io::Error::other("too many links on the way")
    }
}

/// Why the folder `at` (resolved, or as far as it is there), named `shown`,
/// is not one of `places`: in the words of [`Places::inside`], which says so
/// only of one that is there.
fn not_inside(places: &Places, shown: &str, at: &Path) -> Option<String> {
    match places.in_own(at) {
        Some(true) => Some(format!("{shown} holds keys or logins, and is never read")),
        Some(false) => None,
        None if !places.roots.iter().any(|root| at.starts_with(root)) => Some(format!("{shown} is not inside a place this request may read")),
        None if denied(at) => Some(format!("{shown} holds keys, logins or Pill's own state, and is never read")),
        None => None,
    }
}

/// `path` as an agent's (or a thread's) write: its folder inside one of
/// `places`, and neither it nor its folder one that is never read, nor a
/// file whose name says it holds secrets. It need not be there yet. A folder
/// outside them is refused in the same words whatever is there, or not; a link
/// that lies outside them and leads into one is followed ([`Step::Link`]), and
/// is the caller's to hold.
pub fn target_in(places: &Places, path: &str) -> Result<WriteTarget, WriteError> {
    target_held(places, path, true, |folder, err| WriteError::Refused(format!("{folder}: {err}")))
}

/// As [`target_in`], for a caller not held to `places` alone: that the file's
/// folder is not there is said as [`target_unrestricted`] says it, and only
/// where the path leads is held to `places`. What it passes on the way there
/// ([`Leads::steps`]) is the caller's to hold first.
pub fn target_in_own(places: &Places, path: &str) -> Result<WriteTarget, WriteError> {
    target_held(places, path, false, |_, err| io(path, err))
}

/// [`target_in`]; `whole_way`: what the path passes is held to `places` too,
/// not only where it leads; `unfound` says why a folder that lies inside
/// `places` could not be resolved.
fn target_held(places: &Places, path: &str, whole_way: bool, unfound: impl Fn(&str, std::io::Error) -> WriteError) -> Result<WriteTarget, WriteError> {
    let (folder, name) = split_target(path)?;
    let leads = leads_to(&folder);
    let shown = folder.to_string_lossy();
    let held = |step: Step| match step {
        Step::At => true,
        Step::Left | Step::Astray => whole_way,
        Step::Link => false,
    };
    if let Some(why) = leads.steps().filter(|(step, _)| held(*step)).find_map(|(_, at)| not_inside(places, &shown, at)) {
        return Err(WriteError::Refused(why));
    }
    let parent = leads.found().map_err(|err| unfound(&shown, err))?;
    let refused = |target: &Path| {
        let secret = match places.in_own(target) {
            Some(secret) => secret,
            None => denied(target),
        };
        secret
            || target
                .file_name()
                .is_some_and(|name| crate::recent::secret_name(&name.to_string_lossy()))
    };
    finish_target(parent, &name, path, refused)
}

/// `path` as a member's own write: any folder the node's user may write,
/// but never one that is never read ([`crate::denied`]), as an agent's.
pub fn target_unrestricted(path: &str) -> Result<WriteTarget, WriteError> {
    let (folder, name) = split_target(path)?;
    finish_target(folder_not_denied(&folder, path, Astray::Refused)?, &name, path, denied)
}

/// As [`target_unrestricted`], for a caller that has held every place on the
/// way there ([`Leads::steps`]) to what it lets be told of: that a link there
/// leads nowhere, or in a circle, is said wherever that link lies. A node's: a
/// thread's own folder may lie in Pill's state, where [`denied`] says nothing
/// is read, and a link in it is that thread's.
pub fn target_unrestricted_held(path: &str) -> Result<WriteTarget, WriteError> {
    let (folder, name) = split_target(path)?;
    finish_target(folder_not_denied(&folder, path, Astray::Held)?, &name, path, denied)
}

/// Whose it is to hold a link on the way that leads nowhere ([`Step::Astray`]).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Astray {
    /// Refused here, where it lies in a place never read.
    Refused,
    /// The caller's, who has.
    Held,
}

/// `folder`, resolved, for the file `shown`: refused where it is never read,
/// there or not, before anything is said of what is there: a link there that
/// leads nowhere or in a circle too, as why it could not be resolved would say
/// that it is one. (A link that resolves is the caller's to hold: one may lead
/// out of a place never read into one that may be written.)
fn folder_not_denied(folder: &Path, shown: &str, astray: Astray) -> Result<PathBuf, WriteError> {
    let leads = leads_to(folder);
    let held = |step: Step| match step {
        Step::Left | Step::At => true,
        Step::Astray => astray == Astray::Refused,
        Step::Link => false,
    };
    if leads.steps().any(|(step, at)| held(step) && denied(at)) {
        return Err(never_written(shown));
    }
    leads.found().map_err(|err| io(shown, err))
}

/// The folder `folder` (resolved) held open, for the file `shown`: refused
/// when a link has been put on the way to it since.
fn open_folder(folder: &Path, shown: &str) -> Result<Within, WriteError> {
    Within::open(folder).map_err(|err| match pill_platform::sealed_root::is_link_or_not_dir(&err) {
        true => WriteError::Refused(format!("{shown}: its folder now leads elsewhere")),
        false => io(shown, err),
    })
}

fn never_written(path: &str) -> WriteError {
    WriteError::Refused(format!(
        "{path} holds keys, logins or Pill's own state, and is never written"
    ))
}

/// Why the file `path` is not touched, for what it really is.
fn kept_off(path: &str, kept: Kept) -> WriteError {
    match kept {
        Kept::Known => never_written(path),
        Kept::Unsure => WriteError::Refused(format!(
            "{path} has another name (a hard link), and there are too many keys and logins on this machine to tell that it is none of them: replace it with a copy of its own, then try again"
        )),
    }
}

/// `path`'s folder (as named, `~` put in) and its last part: a name, never
/// `..`, `.`, a folder (`/` at the end) or one that could be a staged save's.
fn split_target(path: &str) -> Result<(PathBuf, OsString), WriteError> {
    // On Windows a trailing space is part of a name Windows drops: refused
    // as written, never trimmed away first.
    #[cfg(windows)]
    if path.trim_start().len() != path.trim().len() {
        return Err(WriteError::Refused(format!("{path}: never written (a name with a trailing space)")));
    }
    let named = path.trim();
    if named.is_empty() {
        return Err(WriteError::Refused("name the file's path".into()));
    }
    if named.ends_with(['/', '\\']) {
        return Err(WriteError::Refused(format!(
            "{path} names a folder, not a file"
        )));
    }
    let expanded = expand(named);
    if !expanded.is_absolute() {
        return Err(WriteError::Refused(format!(
            "{path}: name a full path, or one under ~"
        )));
    }
    // On Windows, held to what Windows opens as written: never a stream
    // (`f.txt:x`), a DOS device, a trailing dot or space, a share or a device.
    #[cfg(windows)]
    if let Err(err) = pill_platform::sealed_root::check_windows_input(&expanded) {
        return Err(WriteError::Refused(format!("{path}: never written ({err})")));
    }
    let Some(Component::Normal(name)) = expanded.components().next_back() else {
        return Err(WriteError::Refused(format!("{path} names no file")));
    };
    if looks_like_stage(&name.to_string_lossy()) {
        return Err(WriteError::Refused(format!(
            "{path} could be a staged save, and is never written over"
        )));
    }
    let name = name.to_os_string();
    let folder = expanded
        .parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| WriteError::Refused(format!("{path} names no folder")))?;
    Ok((folder, name))
}

/// The target in its resolved folder: what is there a plain file or
/// nothing, and a file there named as its drive names it (its case and
/// form), checked again by `refused` under that name.
fn finish_target(
    parent: PathBuf,
    name: &OsString,
    shown: &str,
    refused: impl Fn(&Path) -> bool,
) -> Result<WriteTarget, WriteError> {
    if !parent.is_dir() {
        return Err(WriteError::Refused(format!(
            "{shown}: its folder is not a folder"
        )));
    }
    let named = parent.join(name);
    if refused(&named) {
        return Err(never_written(shown));
    }
    let mut target = WriteTarget {
        path: named,
        parent,
        shown: shown.to_owned(),
        walls: None,
    };
    let within = target.folder()?;
    if check_existing(&target, &within)? {
        // There, and no link: resolving it gives the drive's own spelling.
        let spelled = std::fs::canonicalize(&target.path).map_err(|err| io(shown, err))?;
        if spelled.parent() != Some(target.parent.as_path()) {
            return Err(WriteError::Refused(format!(
                "{shown}: its name leads elsewhere"
            )));
        }
        if spelled
            .file_name()
            .is_some_and(|name| looks_like_stage(&name.to_string_lossy()))
            || refused(&spelled)
        {
            return Err(never_written(shown));
        }
        target.path = spelled;
        check_existing(&target, &within)?;
    }
    Ok(target)
}

/// What is at the target now is a plain file (true), or nothing: never a
/// link (written through), a folder, a pipe or a device.
fn check_existing(target: &WriteTarget, within: &Within) -> Result<bool, WriteError> {
    match within.look(target.name()).map(|now| now.kind) {
        Ok(Kind::Link) => Err(WriteError::Refused(format!(
            "{} is a link, never written through",
            target.shown
        ))),
        Ok(Kind::Entry(EntryKind::File)) => Ok(true),
        Ok(_) => Err(WriteError::Refused(format!(
            "{} is not a file",
            target.shown
        ))),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(io(&target.shown, err)),
    }
}

/// The target looked at again, before bytes are put there: its folder still
/// resolves where it did (no link swapped in along the way), and what is
/// there is still a plain file or nothing. Its folder is given held open:
/// what is done next is done in that one, wherever its path leads by then.
fn recheck(target: &WriteTarget) -> Result<Within, WriteError> {
    still_there(&target.parent, &target.shown)?;
    let within = target.folder()?;
    check_existing(target, &within)?;
    Ok(within)
}

/// Whether `parent`, a folder as it resolved, still resolves there.
fn still_there(parent: &Path, shown: &str) -> Result<(), WriteError> {
    match std::fs::canonicalize(parent) {
        Ok(now) if now == parent => Ok(()),
        Ok(_) => Err(WriteError::Refused(format!(
            "{shown}: its folder now leads elsewhere"
        ))),
        Err(err) => Err(io(shown, err)),
    }
}

/// Whether `name` is a staged save's own, as this node makes them:
/// [`STAGE_PREFIX`], 32 lowercase hex, [`STAGE_SUFFIX`].
pub fn is_stage_name(name: &str) -> bool {
    name.strip_prefix(STAGE_PREFIX)
        .and_then(|rest| rest.strip_suffix(STAGE_SUFFIX))
        .is_some_and(stage_token_ok)
}

/// Whether `name` could be a staged save's on some drive: it starts with
/// [`STAGE_PREFIX`] in any case. Never written to as a target.
pub fn looks_like_stage(name: &str) -> bool {
    name.get(..STAGE_PREFIX.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(STAGE_PREFIX))
}

// --- a file's version --------------------------------------------------------------

/// What [`stat_file`] says of a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileStatInfo {
    pub path: PathBuf,
    /// Its version; its `sha256` is empty for a file larger than the stat
    /// hashes ([`STAT_HASH_MOST`]).
    pub version: FileVersion,
    /// Whether the node's user may replace it (or make it).
    pub writable: bool,
    /// Sniffed from its first bytes ([`crate::sniff`]); none when absent.
    pub media_type: Option<String>,
}

/// A file's version, as an agent's read: [`target_in`].
pub fn stat_file(places: &Places, path: &str) -> Result<FileStatInfo, WriteError> {
    stat_target(&target_in(places, path)?)
}

/// A file's version, as a member's own read: [`target_unrestricted`].
pub fn stat_unrestricted(path: &str) -> Result<FileStatInfo, WriteError> {
    stat_target(&target_unrestricted(path)?)
}

/// A target's version, hashed as it is read (64 KiB at a time, so a large
/// file never fills memory), up to [`STAT_HASH_MOST`] bytes.
pub fn stat_target(target: &WriteTarget) -> Result<FileStatInfo, WriteError> {
    stat_target_with(target, STAT_HASH_MOST)
}

/// As [`stat_target`], hashing a file of at most `max_hash_bytes`: a larger
/// one names its size and last change alone.
pub fn stat_target_with(
    target: &WriteTarget,
    max_hash_bytes: u64,
) -> Result<FileStatInfo, WriteError> {
    let read = read_version(target, max_hash_bytes)?;
    let media_type = read.as_ref().map(|(_, head)| {
        crate::sniff::sniff(head, target.path.file_name().and_then(|name| name.to_str())).to_owned()
    });
    let version = read
        .map(|(version, _)| version)
        .unwrap_or_else(FileVersion::absent);
    let writable = may_write(&target.parent) && (!version.exists || may_write(&target.path));
    Ok(FileStatInfo {
        path: target.path.clone(),
        version,
        writable,
        media_type,
    })
}

/// The target's version and its first bytes, or none when nothing is there;
/// hashed only when it holds at most `max_hash_bytes`.
fn read_version(
    target: &WriteTarget,
    max_hash_bytes: u64,
) -> Result<Option<(FileVersion, Vec<u8>)>, WriteError> {
    let shown = target.shown.as_str();
    let Some(file) = target.open(&target.folder()?)? else {
        return Ok(None);
    };
    let meta = file.metadata().map_err(|err| io(shown, err))?;
    let mut head = Vec::new();
    if meta.len() > max_hash_bytes {
        file.take(SNIFF_HEAD as u64)
            .read_to_end(&mut head)
            .map_err(|err| io(shown, err))?;
        return Ok(Some((
            FileVersion {
                sha256: String::new(),
                size: meta.len(),
                mtime_ns: mtime_ns(&meta),
                exists: true,
            },
            head,
        )));
    }
    // Never read past the cap, however the file grows meanwhile: one that
    // grew past it while it was read is as one too large to hash.
    let (sha256, size) = copy_hashed((&file).take(max_hash_bytes.saturating_add(1)), None, Some(&mut head))
        .map_err(|err| io(shown, err))?;
    if size > max_hash_bytes {
        let now = file.metadata().map_err(|err| io(shown, err))?;
        return Ok(Some((
            FileVersion {
                sha256: String::new(),
                size: now.len(),
                mtime_ns: mtime_ns(&now),
                exists: true,
            },
            head,
        )));
    }
    Ok(Some((
        FileVersion {
            sha256,
            size,
            mtime_ns: mtime_ns(&meta),
            exists: true,
        },
        head,
    )))
}

/// Reads all of `from`, hashing it, writing it to `to` when given and
/// keeping its first [`SNIFF_HEAD`] bytes in `head` when given: its SHA-256
/// (lowercase hex) and how many bytes it held.
fn copy_hashed(
    mut from: impl Read,
    mut to: Option<&mut File>,
    mut head: Option<&mut Vec<u8>>,
) -> std::io::Result<(String, u64)> {
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; CHUNK];
    let mut size = 0u64;
    loop {
        let n = match from.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(err),
        };
        hasher.update(&buf[..n]);
        if let Some(to) = to.as_deref_mut() {
            to.write_all(&buf[..n])?;
        }
        if let Some(head) = head.as_deref_mut() {
            let room = SNIFF_HEAD.saturating_sub(head.len()).min(n);
            head.extend_from_slice(&buf[..room]);
        }
        size += n as u64;
    }
    Ok((hex(&hasher.finalize()), size))
}

/// Opens a file by its path to read it (a version the node keeps; a file
/// saved is opened in its folder, [`WriteTarget::open`]), never through a
/// link (on Windows any reparse point) and never waiting (a pipe put in its
/// place opens at once, and is refused as no file).
fn open_read(path: &Path) -> std::io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC);
    }
    #[cfg(not(unix))]
    return pill_platform::sealed_root::open_no_follow(&mut options, path, false);
    #[cfg(unix)]
    options.open(path)
}

/// Makes a file that was not there, only the node's user may read it,
/// never through a link.
fn create_private(path: &Path) -> std::io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC);
    }
    #[cfg(not(unix))]
    return pill_platform::sealed_root::open_no_follow(&mut options, path, false);
    #[cfg(unix)]
    options.open(path)
}

/// Makes a folder (and those above it) only the node's user may enter.
fn create_private_dir(path: &Path) -> std::io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(path)
}

/// Syncs a folder, so a name made, renamed or removed in it outlives a
/// crash ([`pill_platform::sealed_root::sync_dir`]: on Windows the folder's
/// buffers flushed where it may be opened to write).
fn sync_dir(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        File::open(path)?.sync_all()
    }
    #[cfg(not(unix))]
    {
        pill_platform::sealed_root::sync_dir(path)
    }
}

fn mtime_ns(meta: &std::fs::Metadata) -> i64 {
    meta.modified().map_or(0, time_ns)
}

fn time_ns(at: SystemTime) -> i64 {
    match at.duration_since(SystemTime::UNIX_EPOCH) {
        Ok(since) => i64::try_from(since.as_nanos()).unwrap_or(i64::MAX),
        Err(before) => i64::try_from(before.duration().as_nanos()).map_or(i64::MIN, |ns| -ns),
    }
}

/// Which file a name holds: its drive and inode on Unix; on Windows its
/// volume's serial number and its 128-bit file id (`FileIdInfo`), read
/// from the handle held open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Ident {
    volume: u64,
    file: u128,
}

impl Ident {
    /// The file held open as `file`, whose metadata is `meta`.
    fn of(file: &File, meta: &std::fs::Metadata) -> std::io::Result<Ident> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let _ = file;
            Ok(Ident {
                volume: meta.dev(),
                file: u128::from(meta.ino()),
            })
        }
        #[cfg(not(unix))]
        {
            let _ = meta;
            let id = pill_platform::sealed_root::FileIdentity::of(file)?;
            Ok(Ident {
                volume: id.volume,
                file: id.file,
            })
        }
    }
}

/// A file as it was seen: which file, its size and its last change. Any of
/// them moved is another save.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Fingerprint {
    ident: Ident,
    len: u64,
    mtime_ns: i64,
}

impl Fingerprint {
    fn of(file: &File, meta: &std::fs::Metadata) -> std::io::Result<Fingerprint> {
        Ok(Fingerprint {
            ident: Ident::of(file, meta)?,
            len: meta.len(),
            mtime_ns: mtime_ns(meta),
        })
    }

    /// The file looked at in its folder held open ([`Within::seen`]).
    #[cfg(unix)]
    fn of_stat(now: &pill_platform::sealed_root::at::Stat) -> Fingerprint {
        Fingerprint {
            ident: Ident {
                volume: now.identity.volume,
                file: now.identity.file,
            },
            len: now.len,
            mtime_ns: now.modified.map_or(0, time_ns),
        }
    }

    /// What is at `path` now, never through a reparse point: a plain
    /// file's, or none. Opened to read its attributes alone (so a file
    /// another program holds is still seen), its identity from the handle.
    #[cfg(windows)]
    fn at(path: &Path) -> Option<Fingerprint> {
        use std::os::windows::fs::OpenOptionsExt;
        let mut options = OpenOptions::new();
        options.access_mode(0x80);
        let file = pill_platform::sealed_root::open_no_follow(&mut options, path, false).ok()?;
        let meta = file.metadata().ok().filter(|meta| meta.file_type().is_file())?;
        Fingerprint::of(&file, &meta).ok()
    }

    /// Nowhere else is a file told apart: never the one seen.
    #[cfg(not(any(unix, windows)))]
    fn at(_path: &Path) -> Option<Fingerprint> {
        None
    }
}

/// Whether the node's user may write `path`.
#[cfg(unix)]
fn may_write(path: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(name) = std::ffi::CString::new(path.as_os_str().as_bytes()) else {
        return false;
    };
    // SAFETY: a path in a live C string.
    unsafe { libc::access(name.as_ptr(), libc::W_OK) == 0 }
}

/// Elsewhere as the platform asks it: on Windows the file or folder opened
/// for that right alone (its access list, not only its read-only bit).
#[cfg(not(unix))]
fn may_write(path: &Path) -> bool {
    pill_platform::sealed_root::may_write(path)
}

/// The permissions a file this node makes gets, as any program's would:
/// `0o666` less the process's umask. Learnt once, from an empty file made
/// and removed in the temporary folder (never by setting the umask, which
/// every thread shares).
#[cfg(unix)]
fn new_file_mode() -> u32 {
    static MODE: OnceLock<u32> = OnceLock::new();
    *MODE.get_or_init(|| {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let probe = std::env::temp_dir().join(format!(".pill-umask-{}", new_token()));
        let made = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o666)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(&probe);
        let mode = made
            .and_then(|file| file.metadata())
            .map(|meta| meta.permissions().mode() & 0o777);
        let _ = std::fs::remove_file(&probe);
        mode.unwrap_or(0o644)
    })
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut out, b| {
            let _ = write!(out, "{b:02x}");
            out
        })
}

/// 128 bits from the system's randomness (and, mixed in, the time, the
/// process and a count), in lowercase hex: a stage's token, or a name.
fn new_token() -> String {
    use std::hash::{BuildHasher, Hasher};
    static COUNT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let mut seed = Sha256::new();
    #[cfg(unix)]
    if let Ok(mut random) = File::open("/dev/urandom") {
        let mut bytes = [0u8; 32];
        if random.read_exact(&mut bytes).is_ok() {
            seed.update(bytes);
        }
    }
    for _ in 0..2 {
        let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
        hasher.write_u64(COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
        seed.update(hasher.finish().to_le_bytes());
    }
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    seed.update(now.to_le_bytes());
    seed.update(std::process::id().to_le_bytes());
    hex(&seed.finalize()[..16])
}

fn check_actor(actor: &str) -> Result<(), WriteError> {
    if actor.trim().is_empty() || !write_text_ok(actor, WRITE_ACTOR_CHARS_MOST) {
        return Err(WriteError::Refused(format!(
            "name who saves, in a line of at most {WRITE_ACTOR_CHARS_MOST} characters"
        )));
    }
    Ok(())
}

// --- a save staged ------------------------------------------------------------------

/// A save being staged. Its file is opened for each chunk and closed after,
/// never held.
struct Stage {
    target: WriteTarget,
    path: PathBuf,
    /// The staged file, as it was made: it must still be that one.
    ident: Ident,
    hasher: Sha256,
    received: u64,
    /// Its SHA-256 once it is all staged and synced.
    finished: Option<String>,
}

impl Stage {
    /// Its file's name, in its target's folder.
    fn name(&self) -> &OsStr {
        self.path.file_name().unwrap_or_default()
    }
}

/// A stage, as the store lists it: whose it is and for which file, read
/// without waiting on the stage itself.
struct Held {
    owner: String,
    target: PathBuf,
    /// When it was begun, or last added to, finished or committed: a stage
    /// is given up by how long it sat idle, never by how long ago it began,
    /// so a slow upload still going is never dropped.
    last: Instant,
    stage: Arc<Mutex<Stage>>,
}

/// How far a save is staged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Staged {
    pub token: String,
    pub received: u64,
    /// Its SHA-256, once it is all staged ([`StageStore::finish`]).
    pub sha256: Option<String>,
}

/// What a [`StageStore`] holds at most.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StageLimits {
    /// Bytes in one staged save.
    pub stage_bytes: u64,
    /// Saves staged at once: on the node, by one caller, for one file.
    pub total: usize,
    pub per_actor: usize,
    pub per_target: usize,
    /// How long a save sits untouched before a new one on a full node may
    /// drop it ([`STAGE_IDLE_EVICT`]).
    pub idle_evict: Duration,
    /// How long a caller's save of a file sits untouched before the same
    /// caller's new save of that file may take its place
    /// ([`STAGE_GIVE_WAY_IDLE`]): one still being uploaded never gives way.
    pub give_way_idle: Duration,
}

impl Default for StageLimits {
    fn default() -> StageLimits {
        StageLimits {
            stage_bytes: STAGE_SIZE_MOST,
            total: STAGES_MOST,
            per_actor: STAGES_PER_ACTOR,
            per_target: STAGES_PER_TARGET,
            idle_evict: STAGE_IDLE_EVICT,
            give_way_idle: STAGE_GIVE_WAY_IDLE,
        }
    }
}

/// The saves this node is staging, by token, each bound to the caller that
/// began it. Each is a file beside its target, so a commit is a rename on
/// the same drive.
pub struct StageStore {
    stages: Mutex<HashMap<String, Held>>,
    limits: StageLimits,
}

impl Default for StageStore {
    fn default() -> StageStore {
        StageStore::with_limits(StageLimits::default())
    }
}

fn locked<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl StageStore {
    /// A store whose saves hold at most `most` bytes each, the other limits
    /// as [`StageLimits::default`].
    pub fn new(most: u64) -> StageStore {
        StageStore::with_limits(StageLimits {
            stage_bytes: most,
            ..StageLimits::default()
        })
    }

    pub fn with_limits(limits: StageLimits) -> StageStore {
        StageStore {
            stages: Mutex::default(),
            limits,
        }
    }

    /// How many saves are being staged.
    pub fn len(&self) -> usize {
        locked(&self.stages).len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The stage under `token`, if it is `actor`'s: another caller's is as
    /// if there were none. Its last activity is now.
    fn get(&self, token: &str, actor: &str) -> Result<Arc<Mutex<Stage>>, WriteError> {
        if !stage_token_ok(token) {
            return Err(WriteError::NoStage);
        }
        locked(&self.stages)
            .get_mut(token)
            .filter(|held| held.owner == actor)
            .map(|held| {
                held.last = Instant::now();
                held.stage.clone()
            })
            .ok_or(WriteError::NoStage)
    }

    /// A stage was just added to: its last activity is now.
    fn touch(&self, token: &str) {
        if let Some(held) = locked(&self.stages).get_mut(token) {
            held.last = Instant::now();
        }
    }

    /// The tokens of the stages `wanted` picks that no call holds right
    /// now, oldest activity first.
    fn idle_of(
        stages: &HashMap<String, Held>,
        wanted: impl Fn(&Held) -> bool,
    ) -> Vec<String> {
        let mut idle: Vec<(&String, Instant)> = stages
            .iter()
            .filter(|(_, held)| wanted(held) && held.stage.try_lock().is_ok())
            .map(|(token, held)| (token, held.last))
            .collect();
        idle.sort_by_key(|(_, last)| *last);
        idle.into_iter().map(|(token, _)| token.clone()).collect()
    }

    /// Removes a stage already taken out of the map: its file, only while it
    /// is still the one made for it.
    fn remove_file_of(held: Held) {
        let stage = locked(&held.stage);
        let Ok(within) = Within::open(&stage.target.parent) else { return };
        if within.seen(stage.name()).is_some_and(|now| now.ident == stage.ident) {
            let _ = within.remove_file(stage.name());
        }
    }

    /// Drops a stage, and its file.
    fn drop_stage(&self, token: &str) {
        let removed = locked(&self.stages).remove(token);
        if let Some(held) = removed {
            // Only the file it made: one put in its place is not Pill's to remove.
            StageStore::remove_file_of(held);
        }
    }

    /// Begins a save for `target`, `actor`'s alone: a new, empty file beside
    /// it, only the node's user may read it, named apart from the token it
    /// gives. Saves given up in that folder long ago are removed first
    /// ([`prune_stale_stages_in`]).
    ///
    /// Bounded per caller, so one caller's abandoned saves never keep
    /// another's out: a caller holding as many saves of this file as one
    /// may ([`StageLimits::per_target`]) gives up its own oldest idle one
    /// (untouched for [`StageLimits::give_way_idle`], never one still being
    /// uploaded) for the new one; one holding as many saves as one may in all is
    /// refused; and on a full node, saves idle past
    /// [`StageLimits::idle_evict`] (anyone's) are dropped before the new one
    /// is refused.
    pub fn begin(&self, target: &WriteTarget, actor: &str) -> Result<String, WriteError> {
        check_actor(actor)?;
        let within = recheck(target)?;
        let _ = prune_stale_stages_in(&target.parent, STALE_STAGE_AGE);
        let mut stages = locked(&self.stages);
        let limits = self.limits;
        let per_target = limits.per_target.max(1);
        let here = stages
            .values()
            .filter(|held| held.owner == actor && held.target == target.path)
            .count();
        // The caller's own oldest idle saves of this file that give way.
        let give_way: Vec<String> = if here >= per_target {
            StageStore::idle_of(&stages, |held| {
                held.owner == actor
                    && held.target == target.path
                    && held.last.elapsed() >= limits.give_way_idle
            })
            .into_iter()
            .take(here + 1 - per_target)
            .collect()
        } else {
            Vec::new()
        };
        if here - give_way.len() >= per_target {
            return Err(WriteError::TooManyStages {
                most: limits.per_target,
            });
        }
        let mine = stages.values().filter(|held| held.owner == actor).count();
        if mine - give_way.len() >= limits.per_actor {
            return Err(WriteError::TooManyStages {
                most: limits.per_actor,
            });
        }
        let mut gone: Vec<Held> = give_way
            .iter()
            .filter_map(|token| stages.remove(token))
            .collect();
        if stages.len() >= limits.total {
            let idle = StageStore::idle_of(&stages, |held| held.last.elapsed() >= limits.idle_evict);
            for token in idle.iter().take(stages.len() + 1 - limits.total) {
                gone.extend(stages.remove(token));
            }
        }
        if stages.len() >= limits.total {
            drop(stages);
            gone.into_iter().for_each(StageStore::remove_file_of);
            return Err(WriteError::TooManyStages { most: limits.total });
        }
        let made = StageStore::make_stage(&mut stages, target, &within, actor);
        drop(stages);
        gone.into_iter().for_each(StageStore::remove_file_of);
        made
    }

    /// A new stage's file and token, put in `stages`.
    fn make_stage(
        stages: &mut HashMap<String, Held>,
        target: &WriteTarget,
        within: &Within,
        actor: &str,
    ) -> Result<String, WriteError> {
        for _ in 0..8 {
            let token = new_token();
            if stages.contains_key(&token) {
                continue;
            }
            let name = OsString::from(format!("{STAGE_PREFIX}{}{STAGE_SUFFIX}", new_token()));
            let path = target.parent.join(&name);
            match within.create_private(&name).and_then(|file| {
                let meta = file.metadata()?;
                Ident::of(&file, &meta)
            }) {
                Ok(ident) => {
                    let stage = Stage {
                        target: target.clone(),
                        path,
                        ident,
                        hasher: Sha256::new(),
                        received: 0,
                        finished: None,
                    };
                    let held = Held {
                        owner: actor.to_owned(),
                        target: target.path.clone(),
                        last: Instant::now(),
                        stage: Arc::new(Mutex::new(stage)),
                    };
                    stages.insert(token.clone(), held);
                    return Ok(token);
                }
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(err) => return Err(io(&target.shown, err)),
            }
        }
        Err(WriteError::Io(format!(
            "{}: no new name for a staged save",
            target.shown
        )))
    }

    /// Writes one chunk of at most [`STAGE_CHUNK_MOST`] bytes, starting
    /// where the save staged so far ends: how much is staged now. A save
    /// that would grow past its cap, whose file was changed, or whose chunk
    /// cannot be written, is dropped whole.
    pub fn chunk(
        &self,
        token: &str,
        actor: &str,
        offset: u64,
        bytes: &[u8],
    ) -> Result<u64, WriteError> {
        let stage = self.get(token, actor)?;
        let mut stage = locked(&stage);
        if stage.finished.is_some() {
            return Err(WriteError::Refused(
                "that save is staged whole already: commit it".into(),
            ));
        }
        if offset != stage.received {
            return Err(WriteError::BadOffset {
                expected: stage.received,
            });
        }
        if bytes.len() as u64 > STAGE_CHUNK_MOST {
            return Err(WriteError::Refused(format!(
                "a chunk holds at most {STAGE_CHUNK_MOST} bytes"
            )));
        }
        let received = stage.received.saturating_add(bytes.len() as u64);
        let written = if received > self.limits.stage_bytes {
            Err(WriteError::TooLarge {
                most: self.limits.stage_bytes,
            })
        } else {
            open_stage(&stage).and_then(|mut file| {
                file.seek(SeekFrom::Start(stage.received))
                    .and_then(|_| file.write_all(bytes))
                    .map_err(|err| io(&stage.target.shown, err))
            })
        };
        if let Err(err) = written {
            drop(stage);
            self.drop_stage(token);
            return Err(err);
        }
        stage.hasher.update(bytes);
        stage.received = received;
        drop(stage);
        self.touch(token);
        Ok(received)
    }

    /// Ends a save's staging: its bytes synced to disk, and its hash, held
    /// to `expect_sha256` when one is named (a save that is not that is
    /// dropped). Saying it again says the same.
    pub fn finish(
        &self,
        token: &str,
        actor: &str,
        expect_sha256: Option<&str>,
    ) -> Result<Staged, WriteError> {
        let stage = self.get(token, actor)?;
        let mut stage = locked(&stage);
        let sha = match finish_stage(&mut stage) {
            Ok(sha) => sha,
            Err(err) => {
                drop(stage);
                self.drop_stage(token);
                return Err(err);
            }
        };
        if expect_sha256.is_some_and(|expect| !expect.eq_ignore_ascii_case(&sha)) {
            drop(stage);
            self.drop_stage(token);
            return Err(WriteError::HashMismatch { staged: sha });
        }
        Ok(Staged {
            token: token.to_owned(),
            received: stage.received,
            sha256: Some(sha),
        })
    }

    /// Drops a save being staged, and its file.
    pub fn abort(&self, token: &str, actor: &str) -> Result<(), WriteError> {
        self.get(token, actor)?;
        self.drop_stage(token);
        Ok(())
    }

    /// Drops every save idle for `max_age` or more (not begun, added to,
    /// finished or committed since), and their files: how many. One being
    /// written or committed right now is left to finish.
    pub fn prune_stale(&self, max_age: Duration) -> usize {
        let stale: Vec<String> = locked(&self.stages)
            .iter()
            .filter(|(_, held)| held.last.elapsed() >= max_age && held.stage.try_lock().is_ok())
            .map(|(token, _)| token.clone())
            .collect();
        for token in &stale {
            self.drop_stage(token);
        }
        stale.len()
    }

    /// Drops every save `actor` is staging, and their files (its editing
    /// session ended, or its connection went): how many. One being written
    /// or committed right now is left to finish.
    pub fn abort_actor(&self, actor: &str) -> usize {
        let theirs: Vec<String> = locked(&self.stages)
            .iter()
            .filter(|(_, held)| held.owner == actor && held.stage.try_lock().is_ok())
            .map(|(token, _)| token.clone())
            .collect();
        for token in &theirs {
            self.drop_stage(token);
        }
        theirs.len()
    }

    /// The folders saves are staged in now (each target's, resolved).
    pub fn folders(&self) -> Vec<PathBuf> {
        let mut folders: Vec<PathBuf> = locked(&self.stages)
            .values()
            .filter_map(|held| held.target.parent().map(Path::to_path_buf))
            .collect();
        folders.sort();
        folders.dedup();
        folders
    }
}

/// A stage's file opened to write, never through a link: only while it is
/// still the file made for it, holding what was staged.
fn open_stage(stage: &Stage) -> Result<File, WriteError> {
    let file = Within::open(&stage.target.parent)
        .and_then(|within| within.write(stage.name()))
        .map_err(|_| WriteError::StageChanged)?;
    let meta = file.metadata().map_err(|_| WriteError::StageChanged)?;
    if !meta.is_file() || Ident::of(&file, &meta).ok() != Some(stage.ident) || meta.len() != stage.received {
        return Err(WriteError::StageChanged);
    }
    Ok(file)
}

/// Whether a stage's file is still the one made for it, holding what was
/// staged, looked at by its name (never through a link).
fn stage_intact(within: &Within, staged: &StagedFile) -> bool {
    within
        .seen(staged.name())
        .is_some_and(|now| now.ident == staged.ident && now.len == staged.received)
}

/// A stage's bytes synced, once: its SHA-256.
fn finish_stage(stage: &mut Stage) -> Result<String, WriteError> {
    if let Some(sha) = &stage.finished {
        return Ok(sha.clone());
    }
    open_stage(stage)?
        .sync_all()
        .map_err(|err| io(&stage.target.shown, err))?;
    let sha = hex(&stage.hasher.clone().finalize());
    stage.finished = Some(sha.clone());
    Ok(sha)
}

/// Removes the saves left in `dir` (`.pill-stage-<name>.tmp`, plain files,
/// never a link) last changed more than `max_age` ago: how many.
pub fn prune_stale_stages_in(dir: &Path, max_age: Duration) -> std::io::Result<usize> {
    let mut removed = 0;
    for entry in std::fs::read_dir(dir)?.flatten() {
        if !is_stage_name(&entry.file_name().to_string_lossy()) {
            continue;
        }
        let Ok(meta) = entry.path().symlink_metadata() else {
            continue;
        };
        if !meta.file_type().is_file() {
            continue;
        }
        let old = meta
            .modified()
            .ok()
            .and_then(|at| at.elapsed().ok())
            .is_some_and(|age| age >= max_age);
        if old && std::fs::remove_file(entry.path()).is_ok() {
            removed += 1;
        }
    }
    Ok(removed)
}

// --- the journal ------------------------------------------------------------------

/// A commit under way: journaled before the file is replaced, cleared once
/// it is.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Pending {
    /// The staged save's name in the target's folder.
    stage: String,
    /// What the file holds once it is replaced.
    sha256: String,
    /// The version kept for it, if one was.
    snapshot: Option<String>,
}

/// One file's history: the newest lease that wrote it, the versions kept
/// (oldest first), and a commit under way.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Journal {
    target: String,
    epoch: u64,
    snapshots: Vec<SnapshotEntry>,
    pending: Option<Pending>,
}

/// A field as the journal keeps it: `%`, tabs, line ends and other control
/// characters escaped, so a field is never split.
fn enc(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if c == '%' || c.is_control() {
            let mut buf = [0u8; 4];
            for b in c.encode_utf8(&mut buf).bytes() {
                out.push_str(&format!("%{b:02X}"));
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn dec(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let pair = text.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(pair, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn opt_enc(text: Option<&str>) -> String {
    text.map_or_else(|| "-".to_owned(), |text| format!("={}", enc(text)))
}

fn opt_dec(text: &str) -> Option<Option<String>> {
    if text == "-" {
        return Some(None);
    }
    let rest = text.strip_prefix('=')?;
    dec(rest).map(Some)
}

impl Journal {
    fn render(&self) -> String {
        let mut out = format!(
            "{JOURNAL_HEAD}\ntarget\t{}\nepoch\t{}\n",
            enc(&self.target),
            self.epoch
        );
        for snap in &self.snapshots {
            out.push_str(&format!(
                "snap\t{}\t{}\t{}\t{}\t{}\t{}\n",
                snap.snapshot_id,
                snap.sha256,
                snap.size,
                snap.captured_at_ms,
                enc(&snap.actor),
                opt_enc(snap.note.as_deref())
            ));
        }
        if let Some(pending) = &self.pending {
            out.push_str(&format!(
                "pending\t{}\t{}\t{}\n",
                enc(&pending.stage),
                pending.sha256,
                opt_enc(pending.snapshot.as_deref())
            ));
        }
        out
    }

    fn parse(text: &str) -> Option<Journal> {
        let mut lines = text.lines();
        if lines.next()? != JOURNAL_HEAD {
            return None;
        }
        let mut journal = Journal::default();
        for line in lines.filter(|line| !line.is_empty()) {
            let fields: Vec<&str> = line.split('\t').collect();
            match fields.as_slice() {
                ["target", target] => journal.target = dec(target)?,
                ["epoch", epoch] => journal.epoch = epoch.parse().ok()?,
                ["snap", id, sha, size, at, actor, note]
                    if snapshot_id_ok(id) && pill_proto::node_files::sha256_hex_ok(sha) =>
                {
                    journal.snapshots.push(SnapshotEntry {
                        snapshot_id: (*id).to_owned(),
                        sha256: (*sha).to_owned(),
                        size: size.parse().ok()?,
                        captured_at_ms: at.parse().ok()?,
                        actor: dec(actor)?,
                        note: opt_dec(note)?,
                    })
                }
                ["pending", stage, sha, snapshot] => {
                    journal.pending = Some(Pending {
                        stage: dec(stage)?,
                        sha256: (*sha).to_owned(),
                        snapshot: opt_dec(snapshot)?,
                    })
                }
                _ => return None,
            }
        }
        Some(journal)
    }

    /// The journal in `dir`, for `target`; an empty one when there is none.
    /// One that cannot be read, or is another file's, is refused: no write
    /// goes on unfenced.
    fn load(dir: &Path, target: &Path) -> Result<Journal, WriteError> {
        let named = target.to_string_lossy().into_owned();
        let text = match std::fs::read_to_string(dir.join(JOURNAL)) {
            Ok(text) => text,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Journal {
                    target: named,
                    ..Journal::default()
                })
            }
            Err(err) => return Err(io(dir.join(JOURNAL).display(), err)),
        };
        let journal = Journal::parse(&text).ok_or_else(|| {
            WriteError::Io(format!(
                "the history of {named} is damaged ({})",
                dir.join(JOURNAL).display()
            ))
        })?;
        if journal.target != named {
            return Err(WriteError::Io(format!(
                "the history kept for {named} is another file's"
            )));
        }
        Ok(journal)
    }

    /// Replaces the journal whole: written aside, synced, renamed, and the
    /// folder synced.
    fn save(&self, dir: &Path) -> Result<(), WriteError> {
        #[cfg(test)]
        if hooks::FAIL_SAVE.with(std::cell::Cell::get) {
            return Err(WriteError::Io(
                "the journal could not be written (test)".into(),
            ));
        }
        let aside = dir.join(format!(".{JOURNAL}.tmp"));
        let _ = std::fs::remove_file(&aside);
        let wrote = create_private(&aside).and_then(|mut file| {
            file.write_all(self.render().as_bytes())?;
            file.sync_all()
        });
        wrote
            .and_then(|()| std::fs::rename(&aside, dir.join(JOURNAL)))
            .and_then(|()| sync_dir(dir))
            .map_err(|err| {
                let _ = std::fs::remove_file(&aside);
                io(dir.join(JOURNAL).display(), err)
            })
    }

    /// Drops the oldest versions kept past `most` of them or past `bytes`
    /// of them (always keeping the newest).
    fn prune(&mut self, most: usize, bytes: u64) {
        let total = |snaps: &[SnapshotEntry]| {
            snaps
                .iter()
                .map(|snap| snap.size)
                .fold(0u64, u64::saturating_add)
        };
        while self.snapshots.len() > most
            || (self.snapshots.len() > 1 && total(&self.snapshots) > bytes)
        {
            self.snapshots.remove(0);
        }
    }
}

// --- one commit at a time for each file -----------------------------------------------

/// The files being committed in this process, by their history key.
fn held() -> &'static (Mutex<HashSet<String>>, Condvar) {
    static HELD: OnceLock<(Mutex<HashSet<String>>, Condvar)> = OnceLock::new();
    HELD.get_or_init(Default::default)
}

/// One file's history held: no other commit (in this process, or on Unix
/// any process) touches that file until it is let go.
struct FileLock {
    key: String,
    _file: File,
}

impl FileLock {
    fn take(dir: &Path, key: &str) -> Result<FileLock, WriteError> {
        {
            let (keys, freed) = held();
            let mut keys = locked(keys);
            while keys.contains(key) {
                keys = freed
                    .wait(keys)
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
            }
            keys.insert(key.to_owned());
        }
        let release = || {
            let (keys, freed) = held();
            locked(keys).remove(key);
            freed.notify_all();
        };
        let path = dir.join("lock");
        let mut options = OpenOptions::new();
        options.read(true).write(true).create(true).truncate(false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options
                .mode(0o600)
                .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC);
        }
        #[cfg(unix)]
        let opened = options.open(&path);
        #[cfg(not(unix))]
        let opened = pill_platform::sealed_root::open_no_follow(&mut options, &path, false);
        let file = match opened {
            Ok(file) => file,
            Err(err) => {
                release();
                return Err(io(path.display(), err));
            }
        };
        #[cfg(unix)]
        {
            use std::os::fd::AsRawFd;
            loop {
                // SAFETY: flock on a descriptor this function owns.
                if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) } == 0 {
                    break;
                }
                let err = std::io::Error::last_os_error();
                if err.kind() != std::io::ErrorKind::Interrupted {
                    release();
                    return Err(io(path.display(), err));
                }
            }
        }
        // Elsewhere the system's own file lock (`LockFileEx` on Windows):
        // another node process sharing the folder waits as on Unix.
        #[cfg(not(unix))]
        if let Err(err) = file.lock() {
            release();
            return Err(io(path.display(), err));
        }
        Ok(FileLock {
            key: key.to_owned(),
            _file: file,
        })
    }
}

impl Drop for FileLock {
    fn drop(&mut self) {
        // The advisory lock goes with the file, closed after this.
        let (keys, freed) = held();
        locked(keys).remove(&self.key);
        freed.notify_all();
    }
}

/// A file's history folder's name: the SHA-256 of its path, spelled as its
/// drive spells it ([`WriteTarget`]).
fn history_key(target: &Path) -> String {
    hex(&Sha256::digest(target.as_os_str().as_encoded_bytes()))
}

/// A file's history opened: its folder made, held, and a commit a crash cut
/// off settled.
struct Opened {
    dir: PathBuf,
    journal: Journal,
    _lock: FileLock,
}

fn open_history(history_dir: &Path, target: &WriteTarget) -> Result<Opened, WriteError> {
    if !history_dir.is_absolute() {
        return Err(WriteError::Refused(
            "the history folder must be a full path".into(),
        ));
    }
    let key = history_key(&target.path);
    let dir = history_dir.join(&key);
    let fresh = !dir.is_dir();
    create_private_dir(&dir.join(SNAPSHOTS)).map_err(|err| io(dir.display(), err))?;
    if fresh {
        // The new folders' names outlive a crash, so the first commit's
        // journal (and its lease) does too.
        let _ = sync_dir(history_dir);
        let _ = sync_dir(&dir);
    }
    let lock = FileLock::take(&dir, &key)?;
    let mut journal = Journal::load(&dir, &target.path)?;
    if journal.pending.is_some() {
        settle(&mut journal, &dir, target)?;
    }
    Ok(Opened {
        dir,
        journal,
        _lock: lock,
    })
}

/// A commit a crash cut off, settled, the staged save its witness:
///
/// - the file holds what the commit put there: kept;
/// - its staged save is still there, a plain file: the rename never
///   happened, so it is undone (the version kept for it dropped, the staged
///   save removed);
/// - else the rename happened (the file was changed or removed since): kept.
///
/// A version kept is only ever dropped when the commit surely did not
/// happen, and a file that cannot be read now never keeps its history shut.
/// A lease the commit raised stays raised: fencing only ever goes up.
fn settle(journal: &mut Journal, dir: &Path, target: &WriteTarget) -> Result<(), WriteError> {
    let Some(pending) = journal.pending.take() else {
        return Ok(());
    };
    let holds_it = read_version(target, STAT_HASH_MOST)
        .ok()
        .flatten()
        .is_some_and(|(version, _)| version.sha256 == pending.sha256);
    let stage = is_stage_name(&pending.stage)
        .then(|| Within::open(&target.parent).ok())
        .flatten()
        .map(|within| (within, OsString::from(&pending.stage)));
    let staged_still = stage
        .as_ref()
        .is_some_and(|(within, stage)| within.seen(stage).is_some());
    if !holds_it && staged_still {
        if let Some(id) = &pending.snapshot {
            journal.snapshots.retain(|snap| &snap.snapshot_id != id);
        }
        if let Some((within, stage)) = &stage {
            let _ = within.remove_file(stage);
        }
    }
    journal.save(dir)?;
    sweep(journal, dir);
    Ok(())
}

/// Removes from a file's snapshots folder what its journal does not keep:
/// versions pruned or undone, and copies a crash cut off.
fn sweep(journal: &Journal, dir: &Path) {
    let snapshots = dir.join(SNAPSHOTS);
    let Ok(entries) = std::fs::read_dir(&snapshots) else {
        return;
    };
    let kept: HashSet<String> = journal
        .snapshots
        .iter()
        .map(|snap| format!("{}.bin", snap.snapshot_id))
        .collect();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !kept.contains(&name) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

// --- commit -------------------------------------------------------------------------

/// A staged save to commit.
#[derive(Clone, Debug)]
pub struct CommitRequest {
    pub target: WriteTarget,
    pub stage_token: String,
    /// The version the saver last saw: absent makes the file only if it is
    /// not there. None: whatever is there (still fenced by the lease).
    pub expected_version: Option<FileVersion>,
    pub lease_epoch: u64,
    /// Who saves (a member, a thread): the caller that began the stage, kept
    /// with what it replaces.
    pub actor: String,
    pub note: Option<String>,
    /// The node's history folder, outside every place: each file's under it
    /// by its path's hash.
    pub history_dir: PathBuf,
    /// The versions kept of the file, oldest dropped first.
    pub max_snapshots_per_file: usize,
    /// The largest file kept as a version before it is replaced.
    pub max_snapshot_bytes: u64,
    /// The bytes of versions kept of the file, oldest dropped first.
    pub max_history_bytes: u64,
    /// Replace a file larger than `max_snapshot_bytes` without keeping it.
    pub without_snapshot: bool,
}

impl CommitRequest {
    /// A commit of `stage_token` by `actor`, of whatever is there, at lease
    /// 0, with the default bounds.
    pub fn new(
        target: WriteTarget,
        stage_token: impl Into<String>,
        actor: impl Into<String>,
        history_dir: impl Into<PathBuf>,
    ) -> CommitRequest {
        CommitRequest {
            target,
            stage_token: stage_token.into(),
            expected_version: None,
            lease_epoch: 0,
            actor: actor.into(),
            note: None,
            history_dir: history_dir.into(),
            max_snapshots_per_file: SNAPSHOTS_PER_FILE,
            max_snapshot_bytes: SNAPSHOT_BYTES_MOST,
            max_history_bytes: HISTORY_BYTES_PER_FILE,
            without_snapshot: false,
        }
    }
}

/// A staged save as a commit takes it.
struct StagedFile {
    path: PathBuf,
    ident: Ident,
    received: u64,
    sha256: String,
}

impl StagedFile {
    /// Its name, in its target's folder.
    fn name(&self) -> &OsStr {
        self.path.file_name().unwrap_or_default()
    }
}

/// The file as it was when a commit read it: its version, the copy kept of
/// it (none when it is replaced without one) and its fingerprint from the
/// read itself.
struct Captured {
    version: FileVersion,
    aside: Option<PathBuf>,
    seen: Fingerprint,
}

#[cfg(test)]
mod hooks {
    use std::cell::{Cell, RefCell};

    thread_local! {
        /// Run just before the file is replaced: another program's save.
        pub static BEFORE_REPLACE: RefCell<Option<Box<dyn FnOnce()>>> = RefCell::new(None);
        /// Every journal write fails while set.
        pub static FAIL_SAVE: Cell<bool> = const { Cell::new(false) };
        /// Journal writes fail once the file is replaced.
        pub static FAIL_SAVE_AFTER_REPLACE: Cell<bool> = const { Cell::new(false) };
    }
}

/// Commits a staged save ([`CommitRequest`]), as the module says: fenced by
/// lease, checked against the version the saver saw, what it replaces kept,
/// journaled, then put in place by a rename and the folder synced. Only the
/// caller that began the stage commits it. A conflict keeps the staged save
/// to commit again; a stale lease, or a staged file changed by something
/// else, drops it.
pub fn commit_staged(
    store: &StageStore,
    request: CommitRequest,
) -> Result<CommitOutcome, WriteError> {
    check_actor(&request.actor)?;
    if request
        .note
        .as_deref()
        .is_some_and(|note| !write_text_ok(note, WRITE_NOTE_CHARS_MOST))
    {
        return Err(WriteError::Refused(format!(
            "a note is one line of at most {WRITE_NOTE_CHARS_MOST} characters"
        )));
    }
    let token = request.stage_token.clone();
    let stage = store.get(&token, &request.actor)?;
    let mut stage = locked(&stage);
    if stage.target.path != request.target.path {
        return Err(WriteError::Refused(
            "that save was staged for another file".into(),
        ));
    }
    let sha256 = match finish_stage(&mut stage) {
        Ok(sha) => sha,
        Err(err) => {
            drop(stage);
            store.drop_stage(&token);
            return Err(err);
        }
    };
    let staged = StagedFile {
        path: stage.path.clone(),
        ident: stage.ident,
        received: stage.received,
        sha256,
    };
    let done = commit_locked(&request, &staged);
    drop(stage);
    // Put in place (its file is the target now), fenced off, or changed by
    // something else: the stage is done with. A conflict keeps it, to
    // commit again.
    if matches!(
        done,
        Ok(CommitOutcome::Committed { .. } | CommitOutcome::StaleLease { .. })
            | Err(WriteError::StageChanged)
    ) {
        store.drop_stage(&token);
    }
    done
}

fn commit_locked(
    request: &CommitRequest,
    staged: &StagedFile,
) -> Result<CommitOutcome, WriteError> {
    let target = &request.target;
    let mut opened = open_history(&request.history_dir, target)?;
    if request.lease_epoch < opened.journal.epoch {
        return Ok(CommitOutcome::StaleLease {
            current_epoch: opened.journal.epoch,
        });
    }
    // Held open to the end of the commit: what is checked here is in the
    // folder the save is put in.
    let within = recheck(target)?;
    if !stage_intact(&within, staged) {
        return Err(WriteError::StageChanged);
    }
    // What is there now, without reading it, against what the saver saw: a
    // file come or gone, or another size, is a conflict at once.
    let quick = match within.look(target.name()) {
        Ok(now) => Some(now),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
        Err(err) => return Err(io(&target.shown, err)),
    };
    if let Some(expected) = &request.expected_version {
        let differs = match &quick {
            None => expected.exists,
            Some(now) => !expected.exists || expected.size != now.len,
        };
        if differs {
            return Ok(CommitOutcome::Conflict {
                current: current_version(target)?,
            });
        }
    }
    if let Some(now) = &quick {
        if now.readonly || !may_write(&target.path) {
            return Err(WriteError::Refused(format!(
                "{} is read-only",
                target.shown
            )));
        }
        if !request.without_snapshot && now.len > request.max_snapshot_bytes {
            return Err(WriteError::SnapshotTooLarge {
                size: now.len,
                most: request.max_snapshot_bytes,
            });
        }
    }
    // What is there, read once: hashed (and copied aside) as it is read, so
    // the version checked is the one kept. Only a file too large to keep is
    // replaced without a copy, and only when the saver said so: a small one
    // is always kept, `without_snapshot` or not.
    let captured = match &quick {
        Some(now) => {
            let keep = !(request.without_snapshot && now.len > request.max_snapshot_bytes);
            Some(capture(&opened.dir, target, &within, keep, request.max_snapshot_bytes)?)
        }
        None => None,
    };
    let drop_aside = || {
        if let Some(aside) = captured
            .as_ref()
            .and_then(|captured| captured.aside.as_ref())
        {
            let _ = std::fs::remove_file(aside);
        }
    };
    let current = captured
        .as_ref()
        .map_or_else(FileVersion::absent, |captured| captured.version.clone());
    if let Some(expected) = &request.expected_version {
        if !expected.same_content(&current) {
            drop_aside();
            return Ok(CommitOutcome::Conflict { current });
        }
    }
    // Changed since it was read (another program saved it): a conflict,
    // nothing kept or written.
    if captured
        .as_ref()
        .is_some_and(|captured| within.seen(target.name()) != Some(captured.seen))
    {
        drop_aside();
        return Ok(CommitOutcome::Conflict {
            current: current_version(target)?,
        });
    }
    // The copy kept for good, under its own id.
    let now = now_millis();
    let snapshot = match &captured {
        Some(Captured {
            aside: Some(aside),
            version,
            ..
        }) => Some(keep_snapshot(&opened, aside, version, now)?),
        _ => None,
    };
    let snapshot_file = |id: &str| opened.dir.join(SNAPSHOTS).join(format!("{id}.bin"));
    // Journaled before the file is replaced: the lease, what was kept, and
    // the commit under way. Nothing older is dropped until the file is.
    let before = opened.journal.clone();
    let epoch = opened.journal.epoch.max(request.lease_epoch);
    opened.journal.epoch = epoch;
    if let (Some(id), Some(captured)) = (&snapshot, &captured) {
        opened.journal.snapshots.push(SnapshotEntry {
            snapshot_id: id.clone(),
            sha256: captured.version.sha256.clone(),
            size: captured.version.size,
            captured_at_ms: now,
            actor: request.actor.clone(),
            note: request.note.clone(),
        });
    }
    let stage_name = staged.name().to_string_lossy().into_owned();
    opened.journal.pending = Some(Pending {
        stage: stage_name,
        sha256: staged.sha256.clone(),
        snapshot: snapshot.clone(),
    });
    if let Err(err) = opened.journal.save(&opened.dir) {
        if let Some(id) = &snapshot {
            let _ = std::fs::remove_file(snapshot_file(id));
        }
        return Err(err);
    }
    #[cfg(test)]
    if let Some(hook) = hooks::BEFORE_REPLACE.with(|hook| hook.borrow_mut().take()) {
        hook();
    }
    // In place: the commit point.
    let replaced = replace(
        &within,
        staged,
        target,
        captured.as_ref().map(|captured| captured.seen),
    );
    if !matches!(replaced, Ok(true)) {
        // Undone: the journal as it was (the lease raised all the same), and
        // the version kept for it dropped.
        let mut undone = before;
        undone.epoch = epoch;
        if undone.save(&opened.dir).is_ok() {
            sweep(&undone, &opened.dir);
        }
        return match replaced {
            Err(err) if err.kind() == std::io::ErrorKind::InvalidData => {
                Err(WriteError::StageChanged)
            }
            Err(err) => Err(io(&target.shown, err)),
            _ => Ok(CommitOutcome::Conflict {
                current: current_version(target)?,
            }),
        };
    }
    // Committed. What follows only tidies: a failure is settled the next
    // time the history is opened, never said as a failed save.
    let _ = sync_dir(&target.parent);
    let mtime = within.seen(target.name()).map_or(0, |now| now.mtime_ns);
    let new_version = FileVersion {
        sha256: staged.sha256.clone(),
        size: staged.received,
        mtime_ns: mtime,
        exists: true,
    };
    opened.journal.pending = None;
    opened.journal.prune(
        request
            .max_snapshots_per_file
            .clamp(1, SNAPSHOTS_PER_FILE_MOST),
        request.max_history_bytes,
    );
    #[cfg(test)]
    let skip = hooks::FAIL_SAVE_AFTER_REPLACE.with(std::cell::Cell::get);
    #[cfg(not(test))]
    let skip = false;
    // Pruned copies go only once the journal no longer names them.
    if !skip && opened.journal.save(&opened.dir).is_ok() {
        sweep(&opened.journal, &opened.dir);
    }
    Ok(CommitOutcome::Committed {
        new_version,
        snapshot_id: snapshot,
        lease_epoch: epoch,
    })
}

/// What is at the target now, read whole (up to [`STAT_HASH_MOST`]).
fn current_version(target: &WriteTarget) -> Result<FileVersion, WriteError> {
    Ok(read_version(target, STAT_HASH_MOST)?
        .map_or_else(FileVersion::absent, |(version, _)| version))
}

/// Reads the target as it is now, hashing it, and copying it aside into
/// `dir`'s snapshots folder when `keep` (the copy synced), with its
/// fingerprint as it was opened. Never read past a cap, however the file
/// grows meanwhile: a copy kept holds at most `max_snapshot_bytes` (past it,
/// [`WriteError::SnapshotTooLarge`]); a file not kept is hashed only up to
/// [`STAT_HASH_MOST`] (past it, it names its size and last change, as a stat
/// does, and a file that grew while it was read is a conflict by its
/// fingerprint).
fn capture(
    dir: &Path,
    target: &WriteTarget,
    within: &Within,
    keep: bool,
    max_snapshot_bytes: u64,
) -> Result<Captured, WriteError> {
    let file = target
        .open(within)?
        .ok_or_else(|| io(&target.shown, std::io::Error::from(std::io::ErrorKind::NotFound)))?;
    let meta = file.metadata().map_err(|err| io(&target.shown, err))?;
    let seen = Fingerprint::of(&file, &meta).map_err(|err| io(&target.shown, err))?;
    if !keep {
        let unhashed = || Captured {
            version: FileVersion {
                sha256: String::new(),
                size: seen.len,
                mtime_ns: seen.mtime_ns,
                exists: true,
            },
            aside: None,
            seen,
        };
        if seen.len > STAT_HASH_MOST {
            return Ok(unhashed());
        }
        let (sha256, size) = copy_hashed(file.take(STAT_HASH_MOST + 1), None, None)
            .map_err(|err| io(&target.shown, err))?;
        if size > STAT_HASH_MOST {
            return Ok(unhashed());
        }
        return Ok(Captured {
            version: FileVersion {
                sha256,
                size,
                mtime_ns: seen.mtime_ns,
                exists: true,
            },
            aside: None,
            seen,
        });
    }
    if seen.len > max_snapshot_bytes {
        return Err(WriteError::SnapshotTooLarge {
            size: seen.len,
            most: max_snapshot_bytes,
        });
    }
    let aside = dir
        .join(SNAPSHOTS)
        .join(format!(".capture-{}.tmp", new_token()));
    let mut copy = create_private(&aside).map_err(|err| io(aside.display(), err))?;
    let copied = copy_hashed(
        file.take(max_snapshot_bytes.saturating_add(1)),
        Some(&mut copy),
        None,
    )
    .and_then(|done| copy.sync_all().map(|()| done));
    let (sha256, size) = copied.map_err(|err| {
        let _ = std::fs::remove_file(&aside);
        io(&target.shown, err)
    })?;
    if size > max_snapshot_bytes {
        // It grew past what is kept while it was read.
        let _ = std::fs::remove_file(&aside);
        return Err(WriteError::SnapshotTooLarge {
            size,
            most: max_snapshot_bytes,
        });
    }
    Ok(Captured {
        version: FileVersion {
            sha256,
            size,
            mtime_ns: seen.mtime_ns,
            exists: true,
        },
        aside: Some(aside),
        seen,
    })
}

/// A captured copy kept under its id (`<ms>-<12 hex>`, `-<n>` when one of
/// that name is kept already): renamed into place, the folder synced.
fn keep_snapshot(
    opened: &Opened,
    aside: &Path,
    version: &FileVersion,
    now: i64,
) -> Result<String, WriteError> {
    let snapshots = opened.dir.join(SNAPSHOTS);
    let base = format!("{now}-{}", &version.sha256[..12]);
    let taken = |id: &str| {
        opened
            .journal
            .snapshots
            .iter()
            .any(|snap| snap.snapshot_id == id)
            || snapshots.join(format!("{id}.bin")).exists()
    };
    let mut id = base.clone();
    let mut n = 1;
    while taken(&id) {
        n += 1;
        id = format!("{base}-{n}");
    }
    let kept = std::fs::rename(aside, snapshots.join(format!("{id}.bin")))
        .and_then(|()| sync_dir(&snapshots));
    kept.map_err(|err| {
        let _ = std::fs::remove_file(aside);
        io(snapshots.display(), err)
    })?;
    Ok(id)
}

/// Whether a hard link failed because the drive makes none (FAT, exFAT,
/// some shares), not for any other reason.
fn no_links_here(err: &std::io::Error) -> bool {
    if err.kind() == std::io::ErrorKind::Unsupported {
        return true;
    }
    #[cfg(unix)]
    {
        matches!(err.raw_os_error(), Some(code) if code == libc::ENOTSUP || code == libc::EOPNOTSUPP || code == libc::EPERM || code == libc::EXDEV || code == libc::EMLINK)
    }
    #[cfg(not(unix))]
    {
        // ERROR_INVALID_FUNCTION, ERROR_NOT_SUPPORTED.
        matches!(err.raw_os_error(), Some(1) | Some(50))
    }
}

/// Sets the permissions of the file `name` in `within`, a staged one held
/// open as `file`: on Unix through that alone. On Windows only what it has of
/// them: the read-only attribute, through a handle opened never through a
/// reparse point ([`pill_platform::sealed_root::set_mode`]); who else may
/// read it is its folder's access list.
fn set_mode(within: &Within, name: &OsStr, file: Option<&File>, mode: u32) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        match file {
            Some(file) => pill_platform::sealed_root::at::chmod(file, mode),
            None => pill_platform::sealed_root::at::chmod(&within.write(name)?, mode),
        }
    }
    #[cfg(not(unix))]
    {
        let _ = file;
        let file = within.read(name)?;
        pill_platform::sealed_root::set_mode(&file, mode)
    }
}

/// Puts the staged save in the target's place, both in the folder held open
/// as `within`. Over the file there (its permissions kept) by a rename, only
/// while it is still the file the commit read (`replacing`: its drive, inode,
/// size and last change), looked at last thing before the rename. Where none
/// was, only if none came since: a hard link, which never replaces (a rename,
/// after a look, only where the drive makes no links). False when another
/// file is there; a staged save that stays is kept private. An `InvalidData`
/// error: the staged file is not the one staged.
fn replace(
    within: &Within,
    staged: &StagedFile,
    target: &WriteTarget,
    replacing: Option<Fingerprint>,
) -> std::io::Result<bool> {
    let refused = |err: WriteError| std::io::Error::other(err.to_string());
    still_there(&target.parent, &target.shown).map_err(refused)?;
    check_existing(target, within).map_err(refused)?;
    let changed = || std::io::Error::new(std::io::ErrorKind::InvalidData, "the staged save was changed");
    let (stage, name) = (staged.name(), target.name());
    if !stage_intact(within, staged) {
        return Err(changed());
    }
    // Held open, the very file staged: its permissions are set by that, and
    // once they are another's it may not be opened again. (Windows has none
    // of those, and a file held open there may not be moved.)
    #[cfg(unix)]
    let held = {
        let held = within.write(stage).map_err(|_| changed())?;
        let ident = held.metadata().and_then(|meta| Ident::of(&held, &meta))?;
        if ident != staged.ident {
            return Err(changed());
        }
        Some(held)
    };
    #[cfg(not(unix))]
    let held: Option<File> = None;
    let private = || {
        let _ = set_mode(within, stage, held.as_ref(), 0o600);
    };
    match replacing {
        Some(seen) => {
            #[cfg(unix)]
            if let Ok(now) = within.look(name) {
                set_mode(within, stage, held.as_ref(), now.mode)?;
            }
            if within.seen(name) != Some(seen) {
                private();
                return Ok(false);
            }
            if let Err(err) = within.rename(stage, within, name) {
                private();
                return Err(err);
            }
            Ok(true)
        }
        None => {
            #[cfg(unix)]
            set_mode(within, stage, held.as_ref(), new_file_mode())?;
            match within.link(stage, within, name) {
                Ok(()) => {
                    let _ = within.remove_file(stage);
                    Ok(true)
                }
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                    private();
                    Ok(false)
                }
                Err(err) if no_links_here(&err) => {
                    if within.look(name).is_ok() {
                        private();
                        return Ok(false);
                    }
                    within.rename(stage, within, name).inspect_err(|_| private())?;
                    Ok(true)
                }
                Err(err) => {
                    private();
                    Err(err)
                }
            }
        }
    }
}

// --- history and restore -------------------------------------------------------------

/// The versions kept of a file, newest first.
pub fn list_history(
    target: &WriteTarget,
    history_dir: &Path,
) -> Result<Vec<SnapshotEntry>, WriteError> {
    Ok(history_of(target, history_dir)?.0)
}

/// The newest editing lease that has written a file (0 when none has).
pub fn lease_epoch_of(target: &WriteTarget, history_dir: &Path) -> Result<u64, WriteError> {
    Ok(history_of(target, history_dir)?.1)
}

fn history_of(
    target: &WriteTarget,
    history_dir: &Path,
) -> Result<(Vec<SnapshotEntry>, u64), WriteError> {
    if !history_dir.join(history_key(&target.path)).is_dir() {
        return Ok((Vec::new(), 0));
    }
    let opened = open_history(history_dir, target)?;
    let mut entries = opened.journal.snapshots.clone();
    entries.reverse();
    Ok((entries, opened.journal.epoch))
}

/// An earlier version to put back.
#[derive(Clone, Debug)]
pub struct RestoreRequest {
    pub target: WriteTarget,
    pub snapshot_id: String,
    pub expected_version: Option<FileVersion>,
    pub lease_epoch: u64,
    pub actor: String,
    pub note: Option<String>,
    pub history_dir: PathBuf,
    pub max_snapshots_per_file: usize,
    pub max_snapshot_bytes: u64,
    pub max_history_bytes: u64,
}

impl RestoreRequest {
    /// A restore of `snapshot_id` by `actor`, over whatever is there, at
    /// lease 0, with the default bounds.
    pub fn new(
        target: WriteTarget,
        snapshot_id: impl Into<String>,
        actor: impl Into<String>,
        history_dir: impl Into<PathBuf>,
    ) -> RestoreRequest {
        RestoreRequest {
            target,
            snapshot_id: snapshot_id.into(),
            expected_version: None,
            lease_epoch: 0,
            actor: actor.into(),
            note: None,
            history_dir: history_dir.into(),
            max_snapshots_per_file: SNAPSHOTS_PER_FILE,
            max_snapshot_bytes: SNAPSHOT_BYTES_MOST,
            max_history_bytes: HISTORY_BYTES_PER_FILE,
        }
    }
}

/// Puts an earlier version back as a save of its own: its bytes staged
/// beside the file (checked against the hash kept with them), then
/// committed as [`commit_staged`] commits, so the version it replaces is
/// kept too and the restore can be undone. A conflict or a stale lease
/// drops what was staged.
pub fn restore_snapshot(
    store: &StageStore,
    request: RestoreRequest,
) -> Result<CommitOutcome, WriteError> {
    if !snapshot_id_ok(&request.snapshot_id) {
        return Err(WriteError::NoSnapshot(request.snapshot_id));
    }
    let entry = list_history(&request.target, &request.history_dir)?
        .into_iter()
        .find(|snap| snap.snapshot_id == request.snapshot_id)
        .ok_or_else(|| WriteError::NoSnapshot(request.snapshot_id.clone()))?;
    let kept = request
        .history_dir
        .join(history_key(&request.target.path))
        .join(SNAPSHOTS)
        .join(format!("{}.bin", entry.snapshot_id));
    let actor = request.actor.clone();
    let token = store.begin(&request.target, &actor)?;
    let staged = stage_from(store, &token, &actor, &kept)
        .and_then(|()| store.finish(&token, &actor, Some(&entry.sha256)));
    if let Err(err) = staged {
        let _ = store.abort(&token, &actor);
        return Err(match err {
            WriteError::HashMismatch { .. } => WriteError::Io(format!(
                "the version {} kept of {} is damaged",
                entry.snapshot_id, request.target.shown
            )),
            other => other,
        });
    }
    let note = request
        .note
        .clone()
        .or_else(|| Some(format!("restored {}", entry.snapshot_id)));
    let done = commit_staged(
        store,
        CommitRequest {
            target: request.target,
            stage_token: token.clone(),
            expected_version: request.expected_version,
            lease_epoch: request.lease_epoch,
            actor: request.actor,
            note,
            history_dir: request.history_dir,
            max_snapshots_per_file: request.max_snapshots_per_file,
            max_snapshot_bytes: request.max_snapshot_bytes,
            max_history_bytes: request.max_history_bytes,
            without_snapshot: false,
        },
    );
    if !matches!(done, Ok(CommitOutcome::Committed { .. })) {
        let _ = store.abort(&token, &actor);
    }
    done
}

/// What [`trim_history_to`] found and did: the bytes of versions kept on
/// the node before and after, and how many versions it dropped.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HistoryTrim {
    pub before: u64,
    pub after: u64,
    pub dropped: usize,
}

/// Every file's history folder under `history_dir` and its journal, read
/// without its lock (only to learn what is kept): a folder that is not a
/// history's, or whose journal cannot be read, is passed over.
fn histories(history_dir: &Path) -> Vec<(PathBuf, String, Journal)> {
    let Ok(entries) = std::fs::read_dir(history_dir) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for entry in entries.flatten() {
        let key = entry.file_name().to_string_lossy().into_owned();
        if !pill_proto::node_files::sha256_hex_ok(&key)
            || !entry.file_type().is_ok_and(|kind| kind.is_dir())
        {
            continue;
        }
        let dir = entry.path();
        let Ok(text) = std::fs::read_to_string(dir.join(JOURNAL)) else {
            continue;
        };
        if let Some(journal) = Journal::parse(&text) {
            found.push((dir, key, journal));
        }
    }
    found
}

/// The bytes of every version kept under `history_dir`, as the journals say.
pub fn history_bytes(history_dir: &Path) -> u64 {
    histories(history_dir)
        .iter()
        .flat_map(|(_, _, journal)| journal.snapshots.iter().map(|snap| snap.size))
        .fold(0u64, u64::saturating_add)
}

/// Holds the versions kept on the whole node under `budget` bytes: the
/// oldest dropped first across every file, each file's newest only once no
/// older one is left to drop. Each file's history is changed under its
/// lock, its journal written before its copies go; a file with a commit
/// under way is left for the next trim.
pub fn trim_history_to(history_dir: &Path, budget: u64) -> Result<HistoryTrim, WriteError> {
    let found = histories(history_dir);
    let before = found
        .iter()
        .flat_map(|(_, _, journal)| journal.snapshots.iter().map(|snap| snap.size))
        .fold(0u64, u64::saturating_add);
    if before <= budget {
        return Ok(HistoryTrim {
            before,
            after: before,
            dropped: 0,
        });
    }
    // Every version kept: its file's newest last, then oldest first.
    let mut kept: Vec<(bool, i64, usize, &str, u64)> = Vec::new();
    for (n, (_, _, journal)) in found.iter().enumerate() {
        let newest = journal.snapshots.len().saturating_sub(1);
        for (i, snap) in journal.snapshots.iter().enumerate() {
            kept.push((i == newest, snap.captured_at_ms, n, &snap.snapshot_id, snap.size));
        }
    }
    kept.sort_by_key(|a| (a.0, a.1));
    let mut total = before;
    let mut victims: HashMap<usize, HashSet<String>> = HashMap::new();
    for (_, _, n, id, size) in kept {
        if total <= budget {
            break;
        }
        victims.entry(n).or_default().insert(id.to_owned());
        total = total.saturating_sub(size);
    }
    let mut dropped = 0;
    let mut after = before;
    for (n, ids) in victims {
        let (dir, key, read) = &found[n];
        let _lock = FileLock::take(dir, key)?;
        let Ok(mut journal) = Journal::load(dir, Path::new(&read.target)) else {
            continue;
        };
        if journal.pending.is_some() {
            continue;
        }
        let gone: u64 = journal
            .snapshots
            .iter()
            .filter(|snap| ids.contains(&snap.snapshot_id))
            .map(|snap| snap.size)
            .fold(0u64, u64::saturating_add);
        let count = journal.snapshots.len();
        journal
            .snapshots
            .retain(|snap| !ids.contains(&snap.snapshot_id));
        if journal.snapshots.len() == count {
            continue;
        }
        journal.save(dir)?;
        sweep(&journal, dir);
        dropped += count - journal.snapshots.len();
        after = after.saturating_sub(gone);
    }
    Ok(HistoryTrim {
        before,
        after,
        dropped,
    })
}

/// Stages all of the file at `from` under `token`, a chunk at a time.
fn stage_from(store: &StageStore, token: &str, actor: &str, from: &Path) -> Result<(), WriteError> {
    let mut file = open_read(from).map_err(|err| io(from.display(), err))?;
    let mut buf = vec![0u8; STAGE_CHUNK_MOST as usize];
    let mut offset = 0u64;
    loop {
        let n = match file.read(&mut buf) {
            Ok(0) => return Ok(()),
            Ok(n) => n,
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(io(from.display(), err)),
        };
        offset = store.chunk(token, actor, offset, &buf[..n])?;
    }
}

// --- an agent's writes anywhere on its machine (`files_*_on_node`) ---------------
//
// A file written or edited, a folder made, a file or folder moved, a file or
// empty folder deleted, for an agent of the owner's: anywhere the machine's
// user may, but never what is never read ([`crate::denied`]), never a file
// whose name says it holds secrets, never through a link, and never a
// staged save's name. What a node adds to that (its own state, the hub's
// keys, the paths no one writes) it says through `refused`, told whether
// the path is the one changed itself or a folder it lies in. Whatever is
// replaced or deleted is kept first in the node's history, as a save's is,
// and put back with [`restore_snapshot`]. A folder is never deleted with
// what it holds.

pub use pill_proto::node_files::EntryKind;

/// What a node refuses of a change ([`make_folder`], [`delete_entry`],
/// [`move_entry`]), and why. A closure of [`Refusal::place`]'s holds a link on
/// the way as it holds any place; [`ByPlaceOrLink`] says apart what it does
/// with one.
pub trait Refusal {
    /// Why nothing is changed at `path` (resolved, or as far as it is there):
    /// `itself`, what is changed; else a folder what is changed lies in, or
    /// one the way there passes.
    fn place(&self, path: &Path, itself: bool) -> Option<String>;

    /// Why nothing is changed by way of `link`, one that resolves
    /// ([`Step::Link`]).
    fn link(&self, link: &Path) -> Option<String> {
        self.place(link, false)
    }
}

impl<F: Fn(&Path, bool) -> Option<String>> Refusal for F {
    fn place(&self, path: &Path, itself: bool) -> Option<String> {
        self(path, itself)
    }
}

/// A [`Refusal`] of two closures: of a place, and of a link on the way.
pub struct ByPlaceOrLink<P, L> {
    pub place: P,
    pub link: L,
}

impl<P: Fn(&Path, bool) -> Option<String>, L: Fn(&Path) -> Option<String>> Refusal for ByPlaceOrLink<P, L> {
    fn place(&self, path: &Path, itself: bool) -> Option<String> {
        (self.place)(path, itself)
    }

    fn link(&self, link: &Path) -> Option<String> {
        (self.link)(link)
    }
}

/// Why nothing is changed below where `leads` leads, by the way there.
fn refused_on_the_way(leads: &Leads, refused: &dyn Refusal) -> Option<String> {
    leads.steps().find_map(|(step, at)| match step {
        Step::Link => refused.link(at),
        Step::Left | Step::Astray | Step::At => refused.place(at, false),
    })
}

/// Whether an agent never writes `target`: what is never read, or a file
/// whose name says it holds secrets.
fn agent_refused(target: &Path) -> bool {
    denied(target)
        || target
            .file_name()
            .is_some_and(|name| crate::recent::secret_name(&name.to_string_lossy()))
}

/// `path` as an agent's write anywhere its machine's user may write
/// (`files_write_on_node`): neither it nor its folder one that is never
/// read, nor a file whose name says it holds secrets. It need not be there
/// yet. A full path, or one under `~`.
pub fn target_agent_unrestricted(path: &str) -> Result<WriteTarget, WriteError> {
    let (folder, name) = split_target(path)?;
    finish_target(folder_not_denied(&folder, path, Astray::Refused)?, &name, path, agent_refused)
}

/// As [`target_agent_unrestricted`], for a caller that has held the way there
/// ([`target_unrestricted_held`]).
pub fn target_agent_unrestricted_held(path: &str) -> Result<WriteTarget, WriteError> {
    let (folder, name) = split_target(path)?;
    finish_target(folder_not_denied(&folder, path, Astray::Held)?, &name, path, agent_refused)
}

/// An exact text replaced in a UTF-8 file ([`edit_file`]).
#[derive(Clone, Debug)]
pub struct EditRequest {
    pub target: WriteTarget,
    pub old_text: String,
    pub new_text: String,
    /// Every match, else exactly one.
    pub replace_all: bool,
    /// Edit only if the file is still this content.
    pub expected_sha256: Option<String>,
    pub lease_epoch: u64,
    pub actor: String,
    pub note: Option<String>,
    pub history_dir: PathBuf,
    /// The largest file edited, and the largest it may grow to.
    pub max_bytes: u64,
}

/// What [`edit_file`] did: how many matches it replaced, and its commit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditDone {
    pub replacements: u64,
    pub outcome: CommitOutcome,
}

/// Replaces `old_text` in the file with `new_text` (once, or every time
/// with `replace_all`): the file read whole (never through a link, at most
/// `max_bytes`), held to `expected_sha256` when named, refused when it is
/// not UTF-8 text, when the text is not in it, or when it is in it more
/// than once and `replace_all` is not said; then staged beside it and
/// committed as [`commit_staged`] commits, over the very version it read
/// (another save meanwhile is a conflict, nothing written), what it
/// replaces kept first, fenced by `lease_epoch`.
pub fn edit_file(store: &StageStore, request: EditRequest) -> Result<EditDone, WriteError> {
    check_actor(&request.actor)?;
    if request.old_text.is_empty() {
        return Err(WriteError::Refused("`old_text` names the text to replace".into()));
    }
    let target = &request.target;
    let shown = target.shown.clone();
    let Some(file) = target.open(&target.folder()?)? else {
        return Err(WriteError::Refused(format!("{shown} is not there: write it whole first")));
    };
    let meta = file.metadata().map_err(|err| io(&shown, err))?;
    if meta.len() > request.max_bytes {
        return Err(WriteError::TooLarge { most: request.max_bytes });
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    file.take(request.max_bytes.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|err| io(&shown, err))?;
    if bytes.len() as u64 > request.max_bytes {
        return Err(WriteError::TooLarge { most: request.max_bytes });
    }
    let sha256 = hex(&Sha256::digest(&bytes));
    if let Some(expected) = &request.expected_sha256 {
        if !expected.eq_ignore_ascii_case(&sha256) {
            return Err(WriteError::Refused(format!(
                "{shown} is no longer that content (it is {sha256} now): read it again"
            )));
        }
    }
    let text = std::str::from_utf8(&bytes).map_err(|_| {
        WriteError::Refused(format!("{shown} is not UTF-8 text: write it whole instead"))
    })?;
    let found = text.matches(request.old_text.as_str()).count() as u64;
    if found == 0 {
        return Err(WriteError::Refused(format!("`old_text` is not in {shown}")));
    }
    if found > 1 && !request.replace_all {
        return Err(WriteError::Refused(format!(
            "`old_text` is in {shown} {found} times: name more of it, or say `replace_all`"
        )));
    }
    // What it would grow to, worked out before any of it is made: a match
    // replaced many times over never builds more than the cap allows.
    let replaced = if request.replace_all { u128::from(found) } else { 1 };
    let projected = (bytes.len() as u128 + replaced * request.new_text.len() as u128).saturating_sub(replaced * request.old_text.len() as u128);
    if projected > u128::from(request.max_bytes) {
        return Err(WriteError::TooLarge { most: request.max_bytes });
    }
    let edited = if request.replace_all {
        text.replace(request.old_text.as_str(), &request.new_text)
    } else {
        text.replacen(request.old_text.as_str(), &request.new_text, 1)
    };
    if edited.len() as u64 > request.max_bytes {
        return Err(WriteError::TooLarge { most: request.max_bytes });
    }
    let read = FileVersion {
        sha256,
        size: bytes.len() as u64,
        mtime_ns: mtime_ns(&meta),
        exists: true,
    };
    let actor = request.actor.clone();
    let token = store.begin(target, &actor)?;
    let staged = (|| -> Result<(), WriteError> {
        let mut offset = 0u64;
        for piece in edited.as_bytes().chunks(STAGE_CHUNK_MOST as usize) {
            offset = store.chunk(&token, &actor, offset, piece)?;
        }
        store.finish(&token, &actor, None).map(|_| ())
    })();
    if let Err(err) = staged {
        let _ = store.abort(&token, &actor);
        return Err(err);
    }
    let done = commit_staged(
        store,
        CommitRequest {
            expected_version: Some(read),
            lease_epoch: request.lease_epoch,
            note: request.note.clone(),
            ..CommitRequest::new(target.clone(), token.clone(), actor.clone(), request.history_dir.clone())
        },
    );
    if !matches!(done, Ok(CommitOutcome::Committed { .. })) {
        let _ = store.abort(&token, &actor);
    }
    Ok(EditDone {
        replacements: if request.replace_all { found } else { 1 },
        outcome: done?,
    })
}

/// A path an agent names to make, move or delete: its folder resolved
/// (links followed), its own name never a link.
#[derive(Clone, Debug)]
struct Entry {
    path: PathBuf,
    parent: PathBuf,
    shown: String,
    /// What is there now: none when nothing is.
    kind: Option<EntryKind>,
    /// What it is held to by what it really is ([`WriteTarget::walled`]).
    walls: Option<Arc<Walls>>,
}

/// Whether `path` is a whole machine, volume, home or system folder.
fn whole(path: &Path) -> bool {
    let text = path.to_string_lossy().replace('\\', "/");
    pill_proto::node_files::too_broad(&text) || pill_proto::node_files::whole_volume(&text)
}

/// `path` (a full path, or one under `~`), its folder resolved and held to
/// `refused` with it, and what is there: never a link, never a name that
/// could be a staged save's, never a whole machine, volume, home or system
/// folder. Held to `refused` by where it leads ([`leads_to`]) before anything
/// is said of what is there: its folder missing, a file, a link that leads
/// nowhere or in a circle, or one that may not be looked into, is told only
/// where `refused` lets it be.
fn entry_at(path: &str, walls: Option<&Arc<Walls>>, refused: &dyn Refusal) -> Result<Entry, WriteError> {
    let named = path.trim();
    let bare = named.trim_end_matches(['/', '\\']);
    if bare.is_empty() {
        return Err(WriteError::Refused(format!("{path} is a whole machine, never changed")));
    }
    // As named too (`~/Library`), before `~` is put in.
    if pill_proto::node_files::too_broad(bare) {
        return Err(WriteError::Refused(format!(
            "{path} is a whole machine, volume, home or system folder: never moved or deleted"
        )));
    }
    let expanded = expand(bare);
    if !expanded.is_absolute() {
        return Err(WriteError::Refused(format!("{path}: name a full path, or one under ~")));
    }
    #[cfg(windows)]
    if let Err(err) = pill_platform::sealed_root::check_windows_input(&expanded) {
        return Err(WriteError::Refused(format!("{path}: never written ({err})")));
    }
    if expanded.components().any(|part| matches!(part, Component::ParentDir)) {
        return Err(WriteError::Refused(format!("{path} may not climb out with `..`")));
    }
    let Some(Component::Normal(name)) = expanded.components().next_back() else {
        return Err(WriteError::Refused(format!("{path} names no file or folder")));
    };
    if looks_like_stage(&name.to_string_lossy()) {
        return Err(WriteError::Refused(format!("{path} could be a staged save, and is never changed")));
    }
    let folder = expanded
        .parent()
        .ok_or_else(|| WriteError::Refused(format!("{path} names no folder")))?;
    let leads = leads_to(folder);
    let full = leads.at.join(name);
    let too_much = || WriteError::Refused(format!("{path} is a whole machine, volume, home or system folder: never moved or deleted"));
    let never = |why: String| WriteError::Refused(format!("{path} is never changed: {why}"));
    if whole(&expanded) {
        return Err(too_much());
    }
    // (Before it is said to lead to a whole folder: that a link there does.)
    if let Some(why) = refused_on_the_way(&leads, refused) {
        return Err(never(why));
    }
    // (Of a name past a link not followed nothing is asked: [`Leads::cut`].)
    if leads.cut {
        return Err(io(path, leads.found().err().unwrap_or_else(too_many_links)));
    }
    if whole(&full) {
        return Err(too_much());
    }
    if let Some(why) = refused.place(&full, true) {
        return Err(never(why));
    }
    let parent = leads.found().map_err(|err| match err.kind() {
        std::io::ErrorKind::NotFound => WriteError::Refused(format!("{path}: its folder is not there")),
        _ => io(path, err),
    })?;
    if !parent.is_dir() {
        return Err(WriteError::Refused(format!("{path}: its folder is not a folder")));
    }
    let mut entry = Entry { path: full, parent, shown: path.to_owned(), kind: None, walls: walls.cloned() };
    entry.kind = entry.look(&open_folder(&entry.parent, path)?, "is a link, never changed through")?;
    // There: named as its drive names it, checked again under that name.
    if entry.kind.is_some() {
        let spelled = std::fs::canonicalize(&entry.path).map_err(|err| io(path, err))?;
        if spelled.parent() != Some(entry.parent.as_path()) {
            return Err(WriteError::Refused(format!("{path}: its name leads elsewhere")));
        }
        if let Some(why) = refused.place(&spelled, true) {
            return Err(WriteError::Refused(format!("{path} is never changed: {why}")));
        }
        entry.path = spelled;
    }
    Ok(entry)
}

impl Entry {
    /// As a file's write target, for its history.
    fn as_target(&self) -> WriteTarget {
        WriteTarget { path: self.path.clone(), parent: self.parent.clone(), shown: self.shown.clone(), walls: self.walls.clone() }
    }

    /// Its name in its folder.
    fn name(&self) -> &OsStr {
        self.path.file_name().unwrap_or_default()
    }

    /// What is there now, in its folder held open: refused, `linked` said of
    /// it, when it is a link, when it is neither a file nor a folder, or when
    /// it is a file its walls keep.
    fn look(&self, within: &Within, linked: &str) -> Result<Option<EntryKind>, WriteError> {
        let kind = match within.look(self.name()).map(|now| now.kind) {
            Ok(Kind::Entry(kind)) => kind,
            Ok(Kind::Link) => return Err(WriteError::Refused(format!("{} {linked}", self.shown))),
            Ok(Kind::Other) => return Err(WriteError::Refused(format!("{} is not a file or folder", self.shown))),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(io(&self.shown, err)),
        };
        if let (EntryKind::File, Some(walls)) = (kind, &self.walls) {
            if let Some(kept) = within.kept(self.name(), walls).map_err(|err| io(&self.shown, err))? {
                return Err(kept_off(&self.shown, kept));
            }
        }
        Ok(Some(kind))
    }

    /// Still where it was resolved: its folder no link swapped in, and the
    /// same kind of thing there. Its folder is given held open, for what is
    /// done next.
    fn recheck(&self) -> Result<Within, WriteError> {
        still_there(&self.parent, &self.shown)?;
        let within = open_folder(&self.parent, &self.shown)?;
        self.recheck_in(&within)?;
        Ok(within)
    }

    /// [`Entry::recheck`], in its folder held open already.
    fn recheck_in(&self, within: &Within) -> Result<(), WriteError> {
        if self.look(within, "is a link now, never changed through")? != self.kind {
            return Err(WriteError::Refused(format!("{} changed meanwhile: look again", self.shown)));
        }
        Ok(())
    }
}

/// A file kept in its history before an agent removes or replaces it
/// ([`delete_entry`], [`move_entry`]): its history held until this is
/// dropped, so no commit touches the file meanwhile.
struct KeptBefore {
    _opened: Opened,
    seen: Fingerprint,
    snapshot_id: String,
}

/// Keeps the file at `target` in its history: read once and copied aside
/// (at most [`SNAPSHOT_BYTES_MOST`]: a larger one is refused, never
/// removed unkept), held to `expected_sha256` when named, then kept for
/// good under its own id with the journal saved, its history held.
fn keep_before_removing(
    history_dir: &Path,
    target: &WriteTarget,
    within: &Within,
    actor: &str,
    note: Option<&str>,
    expected_sha256: Option<&str>,
) -> Result<KeptBefore, WriteError> {
    let mut opened = open_history(history_dir, target)?;
    let captured = capture(&opened.dir, target, within, true, SNAPSHOT_BYTES_MOST)?;
    let Some(aside) = captured.aside.clone() else {
        return Err(WriteError::Io(format!("{} could not be kept", target.shown)));
    };
    if let Some(expected) = expected_sha256 {
        if !expected.eq_ignore_ascii_case(&captured.version.sha256) {
            let _ = std::fs::remove_file(&aside);
            return Err(WriteError::Refused(format!(
                "{} is no longer that content (it is {} now): read it again",
                target.shown, captured.version.sha256
            )));
        }
    }
    let now = now_millis();
    let id = keep_snapshot(&opened, &aside, &captured.version, now)?;
    opened.journal.snapshots.push(SnapshotEntry {
        snapshot_id: id.clone(),
        sha256: captured.version.sha256.clone(),
        size: captured.version.size,
        captured_at_ms: now,
        actor: actor.to_owned(),
        note: note.map(str::to_owned),
    });
    opened.journal.prune(SNAPSHOTS_PER_FILE, HISTORY_BYTES_PER_FILE);
    if let Err(err) = opened.journal.save(&opened.dir) {
        let _ = std::fs::remove_file(opened.dir.join(SNAPSHOTS).join(format!("{id}.bin")));
        return Err(err);
    }
    sweep(&opened.journal, &opened.dir);
    Ok(KeptBefore { _opened: opened, seen: captured.seen, snapshot_id: id })
}

fn check_note_of(note: Option<&str>) -> Result<(), WriteError> {
    if note.is_some_and(|note| !write_text_ok(note, WRITE_NOTE_CHARS_MOST)) {
        return Err(WriteError::Refused(format!(
            "a note is one line of at most {WRITE_NOTE_CHARS_MOST} characters"
        )));
    }
    Ok(())
}

/// What [`make_folder`], [`move_entry`] or [`delete_entry`] did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntryDone {
    /// The path it did it to (for a move, where it went), resolved.
    pub path: PathBuf,
    /// For a move, where it came from, resolved.
    pub from: Option<PathBuf>,
    pub kind: EntryKind,
    /// A folder made now (false: it was there already).
    pub created: bool,
    /// The version kept of a file deleted, or replaced by a move.
    pub snapshot_id: Option<String>,
}

/// Makes the folder `path` (with the folders above it when `parents`):
/// the nearest folder there already resolved and held to `refused` as one
/// that is not changed itself (`false`), never through a link, each one
/// made a plain folder of the node's user, held to `refused` as itself
/// (`true`) before and again once made (one refused then is taken back).
/// One there already is no error (`created: false`); a file there is, and so
/// is a link that leads nowhere or in a circle, or a folder that may not be
/// looked into, each said only where `refused` lets it be: the path is held
/// to it by where it leads, and the way there ([`leads_to`]), first, so in a
/// place refused it is refused in the same words whatever is there, or
/// nothing, by its own path or by a link straight at it. A link on the way
/// that resolves is held to [`Refusal::link`]: where that lets one be, it is
/// followed.
pub fn make_folder(path: &str, parents: bool, refused: &dyn Refusal) -> Result<EntryDone, WriteError> {
    let named = path.trim();
    let bare = named.trim_end_matches(['/', '\\']);
    let expanded = expand(bare);
    if bare.is_empty() || !expanded.is_absolute() {
        return Err(WriteError::Refused(format!("{path}: name a full path, or one under ~")));
    }
    #[cfg(windows)]
    if let Err(err) = pill_platform::sealed_root::check_windows_input(&expanded) {
        return Err(WriteError::Refused(format!("{path}: never written ({err})")));
    }
    if expanded.components().any(|part| matches!(part, Component::ParentDir | Component::CurDir)) {
        return Err(WriteError::Refused(format!("{path} may not climb out with `..`")));
    }
    // The nearest folder there, and the names to make below it.
    let mut base = expanded.clone();
    let mut missing: Vec<OsString> = Vec::new();
    loop {
        match std::fs::symlink_metadata(&base) {
            Ok(_) => break,
            // (Nor is anything there below a file: the file is what is told
            // of, once it is known to be one that may be.)
            Err(err) if matches!(err.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory) => {
                let Some(Component::Normal(name)) = base.components().next_back() else {
                    return Err(WriteError::Refused(format!("{path}: no folder of it is there")));
                };
                missing.push(name.to_os_string());
                base = match base.parent() {
                    Some(parent) => parent.to_path_buf(),
                    None => return Err(WriteError::Refused(format!("{path}: no folder of it is there"))),
                };
            }
            // Not to be looked at (links in a circle, a folder shut): why is
            // said below, once it is known to lie where that may be.
            Err(_) => break,
        }
    }
    missing.reverse();
    let never = |why: String| WriteError::Refused(format!("{path} is never written: {why}"));
    // There already, so never made, moved or deleted here: a folder things
    // lie in, even when it is the one asked for. Each one made below is
    // held to `refused` as itself. Asked before anything is said of what is
    // there, by where it leads.
    let leads = leads_to(&base);
    if let Some(why) = refused_on_the_way(&leads, refused) {
        return Err(never(why));
    }
    let resolved = leads.found().map_err(|err| io(path, err))?;
    if !resolved.is_dir() {
        return Err(WriteError::Refused(format!("{}: is not a folder", base.display())));
    }
    if missing.is_empty() {
        return Ok(EntryDone { path: resolved, from: None, kind: EntryKind::Folder, created: false, snapshot_id: None });
    }
    if missing.len() > 1 && !parents {
        // Refused as one there is: that it is not is said only elsewhere.
        let mut next = resolved;
        for name in &missing {
            next.push(name);
            if let Some(why) = refused.place(&next, true) {
                return Err(never(why));
            }
        }
        return Err(WriteError::Refused(format!("{path}: its folder is not there; say `parents` to make it too")));
    }
    let mut at = resolved;
    let mut within = open_folder(&at, path)?;
    for name in &missing {
        if looks_like_stage(&name.to_string_lossy()) {
            return Err(WriteError::Refused(format!("{path} could be a staged save, and is never made")));
        }
        let next = at.join(name);
        if let Some(why) = refused.place(&next, true) {
            return Err(never(why));
        }
        match within.make_dir(name) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(err) => return Err(io(path, err)),
        }
        // Made, or made meanwhile: a plain folder, where it was asked.
        let made = within.look(name).map_err(|err| io(path, err))?;
        if made.kind != Kind::Entry(EntryKind::Folder) {
            return Err(WriteError::Refused(format!("{}: is not a folder", next.display())));
        }
        let spelled = std::fs::canonicalize(&next).map_err(|err| io(path, err))?;
        if spelled.parent() != Some(at.as_path()) {
            return Err(WriteError::Refused(format!("{path}: its name leads elsewhere")));
        }
        if let Some(why) = refused.place(&spelled, true) {
            let _ = within.remove_dir(name);
            return Err(never(why));
        }
        // Refused when it is a link by now.
        within = open_folder(&spelled, path)?;
        at = spelled;
    }
    let _ = sync_dir(at.parent().unwrap_or(&at));
    Ok(EntryDone { path: at, from: None, kind: EntryKind::Folder, created: true, snapshot_id: None })
}

/// Deletes a file (kept first in the node's history, held to
/// `expected_sha256` when named, and only while it is still the file kept)
/// or an empty folder. Never a folder that holds anything, never a link,
/// never a whole machine, volume, home or system folder, nothing `refused`
/// names, nor a file `walls` keep, by any name ([`WriteTarget::walled`]).
#[allow(clippy::too_many_arguments)]
pub fn delete_entry(
    path: &str,
    history_dir: &Path,
    actor: &str,
    note: Option<&str>,
    expected_sha256: Option<&str>,
    walls: Option<&Arc<Walls>>,
    refused: &dyn Refusal,
) -> Result<EntryDone, WriteError> {
    check_actor(actor)?;
    check_note_of(note)?;
    let entry = entry_at(path, walls, refused)?;
    match entry.kind {
        None => Err(WriteError::Refused(format!("{path} is not there"))),
        Some(EntryKind::Folder) => {
            if expected_sha256.is_some() {
                return Err(WriteError::Refused(format!("{path} is a folder: `expected_sha256` is a file's")));
            }
            let holds = std::fs::read_dir(&entry.path).map_err(|err| io(path, err))?.next().is_some();
            if holds {
                return Err(WriteError::Refused(format!("{path} is not empty: delete its files first")));
            }
            // Asked again now it is known to be empty: of one that was not,
            // `refused` may have left that to be said here.
            if let Some(why) = refused.place(&entry.path, true) {
                return Err(WriteError::Refused(format!("{path} is never changed: {why}")));
            }
            entry.recheck()?.remove_dir(entry.name()).map_err(|err| io(path, err))?;
            let _ = sync_dir(&entry.parent);
            Ok(EntryDone { path: entry.path, from: None, kind: EntryKind::Folder, created: false, snapshot_id: None })
        }
        Some(EntryKind::File) => {
            let target = entry.as_target();
            // One folder, held open, for the copy kept and what is removed.
            let within = entry.recheck()?;
            let kept = keep_before_removing(history_dir, &target, &within, actor, note, expected_sha256)?;
            still_there(&entry.parent, path)?;
            entry.recheck_in(&within)?;
            if within.seen(entry.name()) != Some(kept.seen) {
                return Err(WriteError::Refused(format!("{path} changed while it was kept: read it again")));
            }
            within.remove_file(entry.name()).map_err(|err| io(path, err))?;
            let _ = sync_dir(&entry.parent);
            Ok(EntryDone { path: entry.path, from: None, kind: EntryKind::File, created: false, snapshot_id: Some(kept.snapshot_id) })
        }
    }
}

/// What a node holds a move to ([`move_entry`]), beside this module's
/// own rules: what it never writes (`refused`, as [`make_folder`] and
/// [`delete_entry`] take it), what it never moves as a folder, which takes
/// what it holds with it (`folder_refused`), where a copy across
/// drives is staged, named first so a sweep finds one a crash left
/// (`note_folder`), and the files never moved nor replaced by any name
/// (`walls`, [`WriteTarget::walled`]).
pub struct MoveRules<'a> {
    pub walls: Option<&'a Arc<Walls>>,
    pub refused: &'a dyn Refusal,
    pub folder_refused: &'a dyn Refusal,
    pub note_folder: &'a dyn Fn(&Path),
}

/// A file or folder moved or renamed (`from` to `to`, each a full path or
/// one under `~`): both held to `refused` (a folder, by what it resolved
/// to, to `folder_refused` too), neither a link, nor a whole
/// machine, volume, home or system folder, a folder never into itself.
/// Where something is at `to` already, refused unless `overwrite`, and
/// then only a file over a file (the one replaced kept first in the
/// node's history) or a folder over an empty folder. With
/// `create_parents`, the folders above `to` are made first. Across
/// drives a file is copied beside `to`, synced, put in place and then
/// removed from `from`; a folder is not moved across drives.
#[allow(clippy::too_many_arguments)]
pub fn move_entry(
    from: &str,
    to: &str,
    overwrite: bool,
    create_parents: bool,
    history_dir: &Path,
    actor: &str,
    note: Option<&str>,
    rules: &MoveRules<'_>,
) -> Result<EntryDone, WriteError> {
    check_actor(actor)?;
    check_note_of(note)?;
    let source = entry_at(from, rules.walls, rules.refused)?;
    let Some(kind) = source.kind else {
        return Err(WriteError::Refused(format!("{from} is not there")));
    };
    // A folder, as it resolved: held to the rules of what it takes with it.
    let refused = if kind == EntryKind::Folder { rules.folder_refused } else { rules.refused };
    if kind == EntryKind::Folder {
        if let Some(why) = refused.place(&source.path, true) {
            return Err(WriteError::Refused(format!("{from} is never moved: {why}")));
        }
    }
    if create_parents {
        let bare = to.trim().trim_end_matches(['/', '\\']);
        if let Some(folder) = expand(bare).parent() {
            make_folder(&folder.to_string_lossy(), true, rules.refused)?;
        }
    }
    let dest = entry_at(to, rules.walls, refused)?;
    if dest.path == source.path {
        return Err(WriteError::Refused(format!("{from} and {to} are the same")));
    }
    if kind == EntryKind::Folder && (dest.parent.starts_with(&source.path) || dest.path.starts_with(&source.path)) {
        return Err(WriteError::Refused(format!("{from} cannot move into itself")));
    }
    // Each folder held open to the end: what is checked is what is moved.
    let (from_in, to_in) = (source.recheck()?, dest.recheck()?);
    let mut kept: Option<KeptBefore> = None;
    match (dest.kind, kind) {
        (None, _) => {}
        (Some(_), _) if !overwrite => {
            return Err(WriteError::Refused(format!("{to} is there already: say `overwrite` to replace it")))
        }
        (Some(EntryKind::File), EntryKind::File) => {
            kept = Some(keep_before_removing(history_dir, &dest.as_target(), &to_in, actor, note, None)?);
        }
        (Some(EntryKind::Folder), EntryKind::Folder) => {
            let holds = std::fs::read_dir(&dest.path).map_err(|err| io(to, err))?.next().is_some();
            if holds {
                return Err(WriteError::Refused(format!("{to} is a folder that is not empty: never replaced")));
            }
        }
        (Some(_), _) => return Err(WriteError::Refused(format!("{to} is not a {}: never replaced by one", if kind == EntryKind::File { "file" } else { "folder" }))),
    }
    for (entry, within) in [(&source, &from_in), (&dest, &to_in)] {
        still_there(&entry.parent, &entry.shown)?;
        entry.recheck_in(within)?;
    }
    let (from_name, to_name) = (source.name(), dest.name());
    if let Some(kept) = &kept {
        if to_in.seen(to_name) != Some(kept.seen) {
            return Err(WriteError::Refused(format!("{to} changed while it was kept: look again")));
        }
    }
    let moved = match (kind, dest.kind) {
        // Nothing there: put in place only while nothing is (a hard link
        // never replaces), else, where the drive makes no links, renamed
        // after a look.
        (EntryKind::File, None) => match from_in.link(from_name, &to_in, to_name) {
            Ok(()) => from_in.remove_file(from_name),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                return Err(WriteError::Refused(format!("{to} is there already: say `overwrite` to replace it")))
            }
            Err(err) if is_cross_device(&err) => copy_across(&source, &from_in, &dest, &to_in, false, rules.note_folder),
            Err(err) if no_links_here(&err) => match rename_no_replace(&from_in, from_name, &to_in, to_name) {
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                    return Err(WriteError::Refused(format!("{to} is there already: say `overwrite` to replace it")))
                }
                other => other,
            },
            Err(err) => Err(err),
        },
        (EntryKind::File, Some(_)) => match from_in.rename(from_name, &to_in, to_name) {
            Err(err) if is_cross_device(&err) => copy_across(&source, &from_in, &dest, &to_in, true, rules.note_folder),
            other => other,
        },
        (EntryKind::Folder, _) => {
            // Nothing there: put in place only while nothing is.
            let renamed = if dest.kind.is_none() { rename_no_replace(&from_in, from_name, &to_in, to_name) } else { from_in.rename(from_name, &to_in, to_name) };
            match renamed {
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                    return Err(WriteError::Refused(format!("{to} is there already: say `overwrite` to replace it")))
                }
                Err(err) if is_cross_device(&err) => {
                    return Err(WriteError::Refused(format!("{from} is a folder on another drive than {to}: never copied across")))
                }
                other => other,
            }
        }
    };
    moved.map_err(|err| io(from, err))?;
    let _ = sync_dir(&dest.parent);
    if dest.parent != source.parent {
        let _ = sync_dir(&source.parent);
    }
    Ok(EntryDone {
        path: dest.path,
        from: Some(source.path),
        kind,
        created: false,
        snapshot_id: kept.map(|kept| kept.snapshot_id),
    })
}

/// Renames `from` in `from_in` to `to` in `to_in` only while nothing is there,
/// at once: Linux's `renameat2(RENAME_NOREPLACE)`, macOS's
/// `renameatx_np(RENAME_EXCL)`. Where the drive or system has neither, a look
/// and then a rename. Something there is [`std::io::ErrorKind::AlreadyExists`].
fn rename_no_replace(from_in: &Within, from: &OsStr, to_in: &Within, to: &OsStr) -> std::io::Result<()> {
    match from_in.rename_new(from, to_in, to) {
        Some(Err(err)) if unsupported_rename(&err) => {}
        Some(done) => return done,
        None => {}
    }
    if to_in.look(to).is_ok() {
        return Err(std::io::Error::from(std::io::ErrorKind::AlreadyExists));
    }
    from_in.rename(from, to_in, to)
}

/// Whether an atomic no-replace rename is not had here (the system, or
/// the drive), as against refused for something there.
fn unsupported_rename(err: &std::io::Error) -> bool {
    #[cfg(unix)]
    {
        matches!(err.raw_os_error(), Some(code) if code == libc::ENOSYS || code == libc::ENOTSUP || code == libc::EOPNOTSUPP || code == libc::EINVAL)
    }
    #[cfg(not(unix))]
    {
        let _ = err;
        true
    }
}

/// Whether a link or rename failed for crossing drives.
fn is_cross_device(err: &std::io::Error) -> bool {
    if err.kind() == std::io::ErrorKind::CrossesDevices {
        return true;
    }
    #[cfg(unix)]
    {
        err.raw_os_error() == Some(libc::EXDEV)
    }
    #[cfg(not(unix))]
    {
        // ERROR_NOT_SAME_DEVICE.
        err.raw_os_error() == Some(17)
    }
}

/// A file moved across drives: copied beside `dest` (only the node's
/// user may read the copy), synced, its permissions kept, put in place
/// (over what is there only when `replace`, else only while nothing is),
/// then removed from where it was.
fn copy_across(source: &Entry, from_in: &Within, dest: &Entry, to_in: &Within, replace: bool, note_folder: &dyn Fn(&Path)) -> std::io::Result<()> {
    // Named first, so a crash mid-copy leaves no staged file the sweep
    // does not know of.
    note_folder(&dest.parent);
    let aside = OsString::from(format!("{STAGE_PREFIX}{}{STAGE_SUFFIX}", new_token()));
    let copied = (|| -> std::io::Result<()> {
        // (One its walls keep, put there since it was looked at, is not
        // copied out.)
        let from = source.as_target().open(from_in).map_err(|err| std::io::Error::other(err.to_string()))?;
        let from = from.ok_or_else(|| std::io::Error::from(std::io::ErrorKind::NotFound))?;
        let meta = from.metadata()?;
        let mut copy = to_in.create_private(&aside)?;
        copy_hashed(from, Some(&mut copy), None)?;
        copy.sync_all()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            set_mode(to_in, &aside, Some(&copy), meta.permissions().mode() & 0o777)?;
        }
        #[cfg(not(unix))]
        let _ = meta;
        drop(copy);
        if replace {
            to_in.rename(&aside, to_in, dest.name())
        } else {
            match to_in.link(&aside, to_in, dest.name()) {
                Ok(()) => to_in.remove_file(&aside),
                Err(err) if no_links_here(&err) => rename_no_replace(to_in, &aside, to_in, dest.name()),
                Err(err) => Err(err),
            }
        }
    })();
    if let Err(err) = copied {
        let _ = to_in.remove_file(&aside);
        return Err(err);
    }
    from_in.remove_file(source.name())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of its own for each test (resolved), with a `work` place
    /// in it and a `history` folder beside it.
    fn scratch(name: &str) -> (PathBuf, PathBuf, PathBuf) {
        let root = std::env::temp_dir().join(format!("pill-write-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("work")).unwrap();
        let root = std::fs::canonicalize(root).unwrap();
        (root.clone(), root.join("work"), root.join("history"))
    }

    fn text(path: &Path) -> String {
        path.to_string_lossy().into_owned()
    }

    /// Who saves, in these tests.
    const ACTOR: &str = "member:ana";

    fn sha_of(bytes: &[u8]) -> String {
        hex(&Sha256::digest(bytes))
    }

    fn places(work: &Path) -> Places {
        Places::of(&[text(work)]).unwrap()
    }

    /// Stages `body` for `target` in chunks of `chunk` bytes: its token.
    fn staged(store: &StageStore, target: &WriteTarget, body: &[u8], chunk: usize) -> String {
        let token = store.begin(target, ACTOR).unwrap();
        let mut offset = 0;
        for piece in body.chunks(chunk.max(1)) {
            offset = store.chunk(&token, ACTOR, offset, piece).unwrap();
        }
        assert_eq!(offset, body.len() as u64);
        token
    }

    fn request(
        target: &WriteTarget,
        token: &str,
        expected: Option<FileVersion>,
        epoch: u64,
        history: &Path,
    ) -> CommitRequest {
        CommitRequest {
            expected_version: expected,
            lease_epoch: epoch,
            ..CommitRequest::new(target.clone(), token, ACTOR, history)
        }
    }

    /// Saves `body` over `target` as one commit: its outcome.
    fn save(
        store: &StageStore,
        target: &WriteTarget,
        body: &[u8],
        expected: Option<FileVersion>,
        epoch: u64,
        history: &Path,
    ) -> CommitOutcome {
        let token = staged(store, target, body, 7);
        commit_staged(store, request(target, &token, expected, epoch, history)).unwrap()
    }

    fn committed(outcome: CommitOutcome) -> (FileVersion, Option<String>) {
        match outcome {
            CommitOutcome::Committed {
                new_version,
                snapshot_id,
                ..
            } => (new_version, snapshot_id),
            other => panic!("not committed: {other:?}"),
        }
    }

    fn stage_files(dir: &Path) -> Vec<String> {
        std::fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|name| name.starts_with(STAGE_PREFIX))
            .collect()
    }

    #[test]
    fn a_files_version_is_its_contents_hash_size_and_type_and_absent_when_not_there() {
        let (root, work, _) = scratch("stat");
        let body = b"%PDF-1.7\nhello".repeat(10_000);
        std::fs::write(work.join("report.pdf"), &body).unwrap();
        let info = stat_file(&places(&work), &text(&work.join("report.pdf"))).unwrap();
        assert_eq!(
            info.version.sha256,
            sha_of(&body),
            "hashed across 64 KiB pieces"
        );
        assert_eq!(
            (info.version.size, info.version.exists),
            (body.len() as u64, true)
        );
        assert!(info.version.mtime_ns > 0);
        assert_eq!(info.media_type.as_deref(), Some("application/pdf"));
        assert!(info.writable);
        assert_eq!(
            stat_unrestricted(&text(&work.join("report.pdf")))
                .unwrap()
                .version,
            info.version
        );

        let absent = stat_file(&places(&work), &text(&work.join("new.xlsx"))).unwrap();
        assert_eq!(absent.version, FileVersion::absent());
        assert_eq!(absent.media_type, None);
        assert!(absent.writable, "its folder may be written");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn nothing_outside_the_places_a_secret_a_link_or_a_staged_save_is_ever_written() {
        let (root, work, _) = scratch("refuse");
        std::fs::create_dir_all(root.join("elsewhere")).unwrap();
        std::fs::write(root.join("elsewhere").join("a.txt"), b"x").unwrap();
        std::fs::create_dir_all(work.join(".ssh")).unwrap();
        std::fs::create_dir_all(work.join("folder")).unwrap();
        let places = places(&work);
        let refused =
            |path: &Path| matches!(target_in(&places, &text(path)), Err(WriteError::Refused(_)));
        assert!(
            refused(&root.join("elsewhere").join("a.txt")),
            "outside the places"
        );
        assert!(
            refused(&work.join(".ssh").join("authorized_keys")),
            "inside a keys folder"
        );
        assert!(
            matches!(
                target_unrestricted(&text(&work.join(".ssh").join("authorized_keys"))),
                Err(WriteError::Refused(_))
            ),
            "a member's own write too"
        );
        for secret in [".env", "server.pem", "id_ed25519", "deploy.key"] {
            assert!(
                refused(&work.join(secret)),
                "{secret}: a name that holds secrets"
            );
        }
        assert!(refused(&work.join("folder")), "a folder");
        assert!(
            refused(&work.join(format!("{STAGE_PREFIX}{}{STAGE_SUFFIX}", "a".repeat(32)))),
            "a staged save"
        );
        for like in [
            format!(".pill-stage-{}.tmp", "A".repeat(32)),
            ".PILL-STAGE-x.tmp".into(),
            ".Pill-Stage-".into(),
            ".pill-stage-anything".into(),
        ] {
            assert!(
                refused(&work.join(&like)),
                "{like}: could be a staged save on a drive that does not tell case apart"
            );
        }
        assert!(
            matches!(
                target_in(&places, &format!("{}/", text(&work.join("x")))),
                Err(WriteError::Refused(_))
            ),
            "a path ending in /"
        );
        assert!(matches!(
            target_in(&places, "relative.txt"),
            Err(WriteError::Refused(_))
        ));
        assert!(matches!(
            target_in(&places, &format!("{}/..", text(&work))),
            Err(WriteError::Refused(_))
        ));
        #[cfg(unix)]
        {
            // The file itself a link (even to a file inside): never written through.
            std::fs::write(work.join("real.txt"), b"r").unwrap();
            std::os::unix::fs::symlink(work.join("real.txt"), work.join("alias.txt")).unwrap();
            assert!(refused(&work.join("alias.txt")));
            // A folder that is a link out of the places: resolved, and refused.
            std::os::unix::fs::symlink(root.join("elsewhere"), work.join("out")).unwrap();
            assert!(refused(&work.join("out").join("a.txt")));
            assert!(refused(&work.join("out").join("new.txt")));
            assert_eq!(
                std::fs::read(root.join("elsewhere").join("a.txt")).unwrap(),
                b"x"
            );
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_save_staged_in_chunks_is_committed_whole_and_its_stage_goes() {
        let (root, work, history) = scratch("commit");
        let path = work.join("book.xlsx");
        std::fs::write(&path, b"old").unwrap();
        let target = target_in(&places(&work), &text(&path)).unwrap();
        let store = StageStore::default();
        let body: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
        let token = staged(&store, &target, &body, 65_536);
        let staged_files = stage_files(&work);
        assert_eq!(staged_files.len(), 1, "beside its file");
        assert!(
            is_stage_name(&staged_files[0]) && !staged_files[0].contains(&token),
            "named apart from its token: {staged_files:?}"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(work.join(&staged_files[0]))
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600, "only the node's user reads a staged save");
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o640)).unwrap();
        }
        assert_eq!(
            store.chunk(&token, ACTOR, 5, b"x"),
            Err(WriteError::BadOffset {
                expected: body.len() as u64
            })
        );
        let done = store
            .finish(&token, ACTOR, Some(&sha_of(&body).to_uppercase()))
            .unwrap();
        assert_eq!(done.sha256.as_deref(), Some(sha_of(&body).as_str()));
        assert!(
            store.chunk(&token, ACTOR, body.len() as u64, b"x").is_err(),
            "nothing after it is finished"
        );
        let before = stat_target(&target).unwrap().version;
        let (version, snapshot) = committed(
            commit_staged(&store, request(&target, &token, Some(before), 1, &history)).unwrap(),
        );
        assert_eq!(std::fs::read(&path).unwrap(), body);
        assert_eq!(
            (version.sha256.as_str(), version.size, version.exists),
            (sha_of(&body).as_str(), body.len() as u64, true)
        );
        assert_eq!(
            version,
            stat_target(&target).unwrap().version,
            "the version it says is the file's"
        );
        assert!(snapshot.is_some(), "what it replaced is kept");
        assert!(
            stage_files(&work).is_empty() && store.is_empty(),
            "the stage is gone"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o640,
                "the file's permissions kept"
            );
        }
        assert_eq!(
            commit_staged(&store, request(&target, &token, None, 1, &history)),
            Err(WriteError::NoStage),
            "committed once"
        );

        // A new file: made only if it is not there.
        let fresh = target_in(&places(&work), &text(&work.join("new.docx"))).unwrap();
        let (version, snapshot) = committed(save(
            &store,
            &fresh,
            b"docx",
            Some(FileVersion::absent()),
            1,
            &history,
        ));
        assert_eq!(
            (std::fs::read(work.join("new.docx")).unwrap(), snapshot),
            (b"docx".to_vec(), None)
        );
        assert_eq!(version.sha256, sha_of(b"docx"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(work.join("new.docx"))
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                new_file_mode(),
                "as any program makes a file: 0o666 less the umask"
            );
        }
        assert!(stage_files(&work).is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_save_past_its_cap_or_not_the_hash_named_is_dropped_whole() {
        let (root, work, _) = scratch("caps");
        let target = target_in(&places(&work), &text(&work.join("a.bin"))).unwrap();
        let store = StageStore::new(10);
        let token = store.begin(&target, ACTOR).unwrap();
        assert_eq!(store.chunk(&token, ACTOR, 0, b"012345"), Ok(6));
        assert_eq!(
            store.chunk(&token, ACTOR, 6, b"6789A"),
            Err(WriteError::TooLarge { most: 10 })
        );
        assert_eq!(
            store.chunk(&token, ACTOR, 6, b"6"),
            Err(WriteError::NoStage),
            "dropped whole"
        );
        assert!(stage_files(&work).is_empty());
        let token = store.begin(&target, ACTOR).unwrap();
        store.chunk(&token, ACTOR, 0, b"abc").unwrap();
        assert!(matches!(
            store.finish(&token, ACTOR, Some(&sha_of(b"abd"))),
            Err(WriteError::HashMismatch { .. })
        ));
        assert!(stage_files(&work).is_empty() && store.is_empty());
        let token = store.begin(&target, ACTOR).unwrap();
        store.abort(&token, ACTOR).unwrap();
        assert!(stage_files(&work).is_empty() && store.is_empty());
        assert_eq!(
            store.chunk("../../etc/passwd", ACTOR, 0, b"x"),
            Err(WriteError::NoStage)
        );
        let big = vec![0u8; STAGE_CHUNK_MOST as usize + 1];
        let roomy = StageStore::default();
        let token = roomy.begin(&target, ACTOR).unwrap();
        assert!(
            matches!(
                roomy.chunk(&token, ACTOR, 0, &big),
                Err(WriteError::Refused(_))
            ),
            "a chunk past 1 MiB"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_conflict_leaves_the_file_as_it_is_and_keeps_the_save_to_commit_again() {
        let (root, work, history) = scratch("conflict");
        let path = work.join("plan.docx");
        std::fs::write(&path, b"first").unwrap();
        let target = target_in(&places(&work), &text(&path)).unwrap();
        let store = StageStore::default();
        let seen = stat_target(&target).unwrap().version;
        // Someone else saves meanwhile, the same size and another.
        std::fs::write(&path, b"other").unwrap();
        let token = staged(&store, &target, b"mine!", 2);
        let outcome = commit_staged(
            &store,
            request(&target, &token, Some(seen.clone()), 1, &history),
        )
        .unwrap();
        let CommitOutcome::Conflict { current } = outcome else {
            panic!("{outcome:?}")
        };
        assert_eq!(current.sha256, sha_of(b"other"));
        assert_eq!(std::fs::read(&path).unwrap(), b"other", "left as it is");
        assert_eq!(store.len(), 1, "the save is kept");
        assert!(
            list_history(&target, &history).unwrap().is_empty(),
            "nothing kept for a save that did not happen"
        );
        assert!(
            std::fs::read_dir(history.join(history_key(&target.path)).join(SNAPSHOTS))
                .unwrap()
                .next()
                .is_none(),
            "no copy left behind"
        );
        std::fs::write(&path, b"longer than it was").unwrap();
        assert!(
            matches!(
                commit_staged(&store, request(&target, &token, Some(seen), 1, &history)).unwrap(),
                CommitOutcome::Conflict { .. }
            ),
            "another size: a conflict at once"
        );
        // Reconciled: committed against what is there now.
        committed(
            commit_staged(
                &store,
                request(
                    &target,
                    &token,
                    Some(current_version(&target).unwrap()),
                    1,
                    &history,
                ),
            )
            .unwrap(),
        );
        assert_eq!(std::fs::read(&path).unwrap(), b"mine!");
        // Made only if not there, and it is.
        let outcome = save(
            &store,
            &target,
            b"x",
            Some(FileVersion::absent()),
            1,
            &history,
        );
        assert!(
            matches!(outcome, CommitOutcome::Conflict { ref current } if current.sha256 == sha_of(b"mine!")),
            "{outcome:?}"
        );
        assert_eq!(std::fs::read(&path).unwrap(), b"mine!");
        // Expected there, and it is gone.
        std::fs::remove_file(&path).unwrap();
        let outcome = save(
            &store,
            &target,
            b"y",
            Some(FileVersion {
                sha256: sha_of(b"mine!"),
                size: 5,
                mtime_ns: 0,
                exists: true,
            }),
            1,
            &history,
        );
        assert_eq!(
            outcome,
            CommitOutcome::Conflict {
                current: FileVersion::absent()
            }
        );
        assert!(!path.exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn an_older_lease_never_writes_even_with_the_right_version() {
        let (root, work, history) = scratch("lease");
        let path = work.join("deck.pptx");
        std::fs::write(&path, b"v0").unwrap();
        let target = target_in(&places(&work), &text(&path)).unwrap();
        let store = StageStore::default();
        let outcome = save(&store, &target, b"v1", None, 5, &history);
        assert!(
            matches!(outcome, CommitOutcome::Committed { lease_epoch: 5, .. }),
            "{outcome:?}"
        );
        assert_eq!(lease_epoch_of(&target, &history).unwrap(), 5);
        let seen = stat_target(&target).unwrap().version;
        let token = staged(&store, &target, b"stale", 3);
        let outcome = commit_staged(
            &store,
            request(&target, &token, Some(seen.clone()), 4, &history),
        )
        .unwrap();
        assert_eq!(outcome, CommitOutcome::StaleLease { current_epoch: 5 });
        assert_eq!(std::fs::read(&path).unwrap(), b"v1");
        assert!(
            store.is_empty() && stage_files(&work).is_empty(),
            "a fenced save is dropped"
        );
        // The same lease again, and a newer one: written.
        committed(save(&store, &target, b"v2", Some(seen), 5, &history));
        let outcome = save(&store, &target, b"v3", None, 9, &history);
        assert!(
            matches!(outcome, CommitOutcome::Committed { lease_epoch: 9, .. }),
            "{outcome:?}"
        );
        assert_eq!(lease_epoch_of(&target, &history).unwrap(), 9);
        assert_eq!(
            save(&store, &target, b"v4", None, 5, &history),
            CommitOutcome::StaleLease { current_epoch: 9 }
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn what_a_save_replaces_is_kept_pruned_oldest_first_and_a_restore_is_undone_the_same_way() {
        let (root, work, history) = scratch("history");
        let path = work.join("notes.md");
        std::fs::write(&path, b"v0").unwrap();
        let target = target_in(&places(&work), &text(&path)).unwrap();
        let store = StageStore::default();
        for n in 1..=5 {
            let token = staged(&store, &target, format!("v{n}").as_bytes(), 1);
            let mut asked = request(&target, &token, None, 1, &history);
            asked.max_snapshots_per_file = 3;
            asked.note = Some(format!("save {n}"));
            committed(commit_staged(&store, asked).unwrap());
        }
        let kept = list_history(&target, &history).unwrap();
        assert_eq!(kept.len(), 3, "the oldest dropped past the bound");
        let shas: Vec<&str> = kept.iter().map(|snap| snap.sha256.as_str()).collect();
        assert_eq!(
            shas,
            [sha_of(b"v4"), sha_of(b"v3"), sha_of(b"v2")]
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            "newest first"
        );
        assert_eq!(
            (
                kept[0].note.as_deref(),
                kept[0].actor.as_str(),
                kept[0].size
            ),
            (Some("save 5"), "member:ana", 2)
        );
        let snapshots = history.join(history_key(&target.path)).join(SNAPSHOTS);
        assert_eq!(
            std::fs::read_dir(&snapshots).unwrap().count(),
            3,
            "and their copies with them"
        );

        // Restored: the oldest kept back, and what it replaced kept in turn.
        let oldest = kept[2].snapshot_id.clone();
        let restore = |id: &str, expected: Option<FileVersion>, epoch: u64| {
            restore_snapshot(
                &store,
                RestoreRequest {
                    expected_version: expected,
                    lease_epoch: epoch,
                    max_snapshots_per_file: 3,
                    ..RestoreRequest::new(target.clone(), id, "thread:t1", &history)
                },
            )
        };
        let (version, replaced) =
            committed(restore(&oldest, Some(stat_target(&target).unwrap().version), 1).unwrap());
        assert_eq!(std::fs::read(&path).unwrap(), b"v2");
        assert_eq!(version.sha256, sha_of(b"v2"));
        let after = list_history(&target, &history).unwrap();
        assert_eq!(after[0].snapshot_id, replaced.clone().unwrap());
        assert_eq!(
            (after[0].sha256.as_str(), after[0].note.clone()),
            (sha_of(b"v5").as_str(), Some(format!("restored {oldest}")))
        );
        // And undone: what the restore replaced put back.
        committed(restore(&replaced.unwrap(), None, 1).unwrap());
        assert_eq!(std::fs::read(&path).unwrap(), b"v5");
        assert!(store.is_empty() && stage_files(&work).is_empty());

        // An id never kept, or not an id: no such version, nothing staged.
        assert!(matches!(
            restore("1-0123456789ab", None, 1),
            Err(WriteError::NoSnapshot(_))
        ));
        assert!(matches!(
            restore("../../etc/passwd", None, 1),
            Err(WriteError::NoSnapshot(_))
        ));
        // A restore is fenced and checked as a save is, and stages nothing then.
        let id = list_history(&target, &history).unwrap()[0]
            .snapshot_id
            .clone();
        assert_eq!(
            restore(&id, None, 0).unwrap(),
            CommitOutcome::StaleLease { current_epoch: 1 }
        );
        assert!(matches!(
            restore(&id, Some(FileVersion::absent()), 1).unwrap(),
            CommitOutcome::Conflict { .. }
        ));
        assert_eq!(std::fs::read(&path).unwrap(), b"v5");
        assert!(store.is_empty() && stage_files(&work).is_empty());
        // A damaged copy is never put back.
        std::fs::write(snapshots.join(format!("{id}.bin")), b"tampered").unwrap();
        assert!(matches!(restore(&id, None, 1), Err(WriteError::Io(_))));
        assert_eq!(std::fs::read(&path).unwrap(), b"v5");
        assert!(store.is_empty() && stage_files(&work).is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_commit_a_crash_cut_off_is_settled_kept_when_done_and_undone_when_not() {
        let (root, work, history) = scratch("crash");
        let path = work.join("sheet.csv");
        std::fs::write(&path, b"a,b").unwrap();
        let target = target_in(&places(&work), &text(&path)).unwrap();
        let store = StageStore::default();
        committed(save(&store, &target, b"a,b,c", None, 2, &history));
        let dir = history.join(history_key(&target.path));
        let clean = Journal::load(&dir, &target.path).unwrap();
        assert_eq!(
            (clean.epoch, clean.snapshots.len(), clean.pending.clone()),
            (2, 1, None)
        );

        // Cut off before the rename: a copy kept and journaled, a stage left,
        // the file as it was. Undone.
        let stage_name = format!("{STAGE_PREFIX}{}{STAGE_SUFFIX}", "c".repeat(32));
        std::fs::write(work.join(&stage_name), b"never").unwrap();
        std::fs::write(dir.join(SNAPSHOTS).join("7-0123456789ab.bin"), b"a,b,c").unwrap();
        std::fs::write(dir.join(SNAPSHOTS).join(".capture-x.tmp"), b"half").unwrap();
        let mut cut = clean.clone();
        cut.epoch = 3;
        cut.snapshots.push(SnapshotEntry {
            snapshot_id: "7-0123456789ab".into(),
            sha256: sha_of(b"a,b,c"),
            size: 5,
            captured_at_ms: 7,
            actor: "x".into(),
            note: None,
        });
        cut.pending = Some(Pending {
            stage: stage_name.clone(),
            sha256: sha_of(b"never"),
            snapshot: Some("7-0123456789ab".into()),
        });
        cut.save(&dir).unwrap();
        assert_eq!(
            list_history(&target, &history).unwrap().len(),
            1,
            "the cut-off commit's copy dropped"
        );
        let settled = Journal::load(&dir, &target.path).unwrap();
        assert_eq!(
            (settled.epoch, settled.pending.clone()),
            (3, None),
            "the lease it raised stays raised"
        );
        assert!(
            !work.join(&stage_name).exists()
                && !dir.join(SNAPSHOTS).join("7-0123456789ab.bin").exists()
                && !dir.join(SNAPSHOTS).join(".capture-x.tmp").exists()
        );
        assert_eq!(std::fs::read(&path).unwrap(), b"a,b,c");

        // Cut off after the rename, before the journal was cleared: kept.
        std::fs::write(dir.join(SNAPSHOTS).join("8-0123456789ab.bin"), b"a,b,c").unwrap();
        let mut done = settled.clone();
        done.snapshots.push(SnapshotEntry {
            snapshot_id: "8-0123456789ab".into(),
            sha256: sha_of(b"a,b,c"),
            size: 5,
            captured_at_ms: 8,
            actor: "x".into(),
            note: Some("tab\there".into()),
        });
        std::fs::write(&path, b"new").unwrap();
        done.pending = Some(Pending {
            stage: stage_name,
            sha256: sha_of(b"new"),
            snapshot: Some("8-0123456789ab".into()),
        });
        done.save(&dir).unwrap();
        let kept = list_history(&target, &history).unwrap();
        assert_eq!(kept.len(), 2);
        assert_eq!(
            kept[0].note.as_deref(),
            Some("tab\there"),
            "a note's tab is kept, never a field split"
        );
        assert_eq!(Journal::load(&dir, &target.path).unwrap().pending, None);

        // A journal that cannot be read: no write goes on unfenced.
        std::fs::write(dir.join(JOURNAL), b"garbage").unwrap();
        let token = staged(&store, &target, b"z", 1);
        assert!(matches!(
            commit_staged(&store, request(&target, &token, None, 9, &history)),
            Err(WriteError::Io(_))
        ));
        assert_eq!(std::fs::read(&path).unwrap(), b"new");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_journal_reads_back_what_it_wrote_whatever_a_field_holds() {
        let journal = Journal {
            target: "/a/b\tc%d\ne.txt".into(),
            epoch: u64::MAX,
            snapshots: vec![SnapshotEntry {
                snapshot_id: "1-0123456789ab-2".into(),
                sha256: "e".repeat(64),
                size: 3,
                captured_at_ms: -1,
                actor: "thread:t%1 é".into(),
                note: Some(String::new()),
            }],
            pending: Some(Pending {
                stage: format!("{STAGE_PREFIX}{}{STAGE_SUFFIX}", "d".repeat(32)),
                sha256: "f".repeat(64),
                snapshot: None,
            }),
        };
        assert_eq!(Journal::parse(&journal.render()), Some(journal.clone()));
        assert_eq!(
            journal.render().lines().count(),
            5,
            "every field on its own line"
        );
        for bad in [
            "",
            "pill-write-journal 2\n",
            "pill-write-journal 1\nepoch\tx\n",
            "pill-write-journal 1\nsnap\t../x\taa\t1\t1\ta\t-\n",
            "pill-write-journal 1\nwhat\n",
            "pill-write-journal 1\ntarget\t%zz\n",
        ] {
            assert_eq!(Journal::parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn saves_given_up_are_pruned_and_nothing_else() {
        let (root, work, _) = scratch("prune");
        let old = work.join(format!("{STAGE_PREFIX}{}{STAGE_SUFFIX}", "1".repeat(32)));
        let young = work.join(format!("{STAGE_PREFIX}{}{STAGE_SUFFIX}", "2".repeat(32)));
        let other = work.join(".pill-stage-not-a-token.tmp");
        let mine = work.join("keep.txt");
        for path in [&old, &young, &other, &mine] {
            std::fs::write(path, b"x").unwrap();
        }
        let long_ago = SystemTime::now() - Duration::from_secs(3 * 24 * 60 * 60);
        for path in [&old, &other, &mine] {
            File::options()
                .write(true)
                .open(path)
                .unwrap()
                .set_modified(long_ago)
                .unwrap();
        }
        #[cfg(unix)]
        let link = {
            let link = work.join(format!("{STAGE_PREFIX}{}{STAGE_SUFFIX}", "3".repeat(32)));
            std::os::unix::fs::symlink(&mine, &link).unwrap();
            link
        };
        assert_eq!(prune_stale_stages_in(&work, STALE_STAGE_AGE).unwrap(), 1);
        assert!(!old.exists() && young.exists() && other.exists() && mine.exists());
        #[cfg(unix)]
        assert!(
            link.symlink_metadata().is_ok(),
            "a link is never a staged save"
        );

        // Saves this store began, given up: dropped with their files.
        let target = target_in(&places(&work), &text(&work.join("a.txt"))).unwrap();
        let store = StageStore::default();
        let before = stage_files(&work).len();
        store.begin(&target, ACTOR).unwrap();
        assert_eq!(stage_files(&work).len(), before + 1);
        assert_eq!(store.prune_stale(Duration::from_secs(3600)), 0);
        assert_eq!(store.prune_stale(Duration::ZERO), 1);
        assert!(
            store.is_empty() && stage_files(&work).len() == before,
            "its file gone with it"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_save_for_one_file_never_commits_to_another_and_who_saves_is_named() {
        let (root, work, history) = scratch("mismatch");
        let store = StageStore::default();
        let a = target_in(&places(&work), &text(&work.join("a.txt"))).unwrap();
        let b = target_in(&places(&work), &text(&work.join("b.txt"))).unwrap();
        let token = staged(&store, &a, b"for a", 2);
        assert!(matches!(
            commit_staged(&store, request(&b, &token, None, 1, &history)),
            Err(WriteError::Refused(_))
        ));
        let mut nameless = request(&a, &token, None, 1, &history);
        nameless.actor = " ".into();
        assert!(matches!(
            commit_staged(&store, nameless),
            Err(WriteError::Refused(_))
        ));
        let mut noisy = request(&a, &token, None, 1, &history);
        noisy.note = Some("two\nlines".into());
        assert!(matches!(
            commit_staged(&store, noisy),
            Err(WriteError::Refused(_))
        ));
        assert!(!work.join("b.txt").exists() && !work.join("a.txt").exists());
        committed(commit_staged(&store, request(&a, &token, None, 1, &history)).unwrap());
        assert_eq!(std::fs::read(work.join("a.txt")).unwrap(), b"for a");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn commits_to_one_file_from_many_threads_each_land_whole_one_at_a_time() {
        let (root, work, history) = scratch("race");
        let path = work.join("shared.txt");
        std::fs::write(&path, b"start").unwrap();
        let target = target_in(&places(&work), &text(&path)).unwrap();
        let store = Arc::new(StageStore::with_limits(StageLimits {
            per_target: 16,
            ..StageLimits::default()
        }));
        let seen = stat_target(&target).unwrap().version;
        let wins: usize = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..8)
                .map(|n| {
                    let (store, target, history, seen) =
                        (store.clone(), target.clone(), history.clone(), seen.clone());
                    scope.spawn(move || {
                        let body = format!("writer {n} ").repeat(1000);
                        let token = staged(&store, &target, body.as_bytes(), 4096);
                        matches!(
                            commit_staged(
                                &store,
                                request(&target, &token, Some(seen), 1, &history)
                            )
                            .unwrap(),
                            CommitOutcome::Committed { .. }
                        )
                    })
                })
                .collect();
            handles
                .into_iter()
                .map(|h| h.join().unwrap())
                .filter(|won| *won)
                .count()
        });
        assert_eq!(
            wins, 1,
            "every save expected the same version: one wins, the rest conflict"
        );
        let now = std::fs::read_to_string(&path).unwrap();
        assert!(
            now.starts_with("writer ") && now.len() == "writer 0 ".len() * 1000,
            "one writer's bytes, whole"
        );
        assert_eq!(
            store.len(),
            7,
            "the conflicting saves are kept to reconcile"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    fn history_dir_of(history: &Path, target: &WriteTarget) -> PathBuf {
        history.join(history_key(target.path()))
    }

    /// P2-1, P2-2: the rename is the commit point. A commit whose journal
    /// cannot be cleared after it is still committed; reopened after the
    /// file moved on (or became a folder), what it replaced is kept.
    #[test]
    fn the_rename_is_the_commit_point_and_what_it_replaced_is_never_lost_after_it() {
        let (root, work, history) = scratch("commit-point");
        let path = work.join("plan.md");
        std::fs::write(&path, b"v1").unwrap();
        let target = target_in(&places(&work), &text(&path)).unwrap();
        let store = StageStore::default();
        hooks::FAIL_SAVE_AFTER_REPLACE.with(|fail| fail.set(true));
        let outcome = save(
            &store,
            &target,
            b"v2",
            Some(stat_target(&target).unwrap().version),
            1,
            &history,
        );
        hooks::FAIL_SAVE_AFTER_REPLACE.with(|fail| fail.set(false));
        let (version, snapshot) = committed(outcome);
        assert_eq!(
            (std::fs::read(&path).unwrap(), version.sha256),
            (b"v2".to_vec(), sha_of(b"v2")),
            "committed, though its journal was not cleared"
        );
        assert!(store.is_empty() && stage_files(&work).is_empty());
        let dir = history_dir_of(&history, &target);
        assert!(
            Journal::load(&dir, target.path())
                .unwrap()
                .pending
                .is_some(),
            "left as a crash after the rename leaves it"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(dir.join("lock"))
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o600,
                "the lock file is the node's alone"
            );
        }

        // Another program saves before the history is opened again: the
        // commit still happened (its staged save is gone), so v1 is kept.
        std::fs::write(&path, b"v3 from another program").unwrap();
        let kept = list_history(&target, &history).unwrap();
        assert_eq!(kept.len(), 1, "{kept:?}");
        assert_eq!(
            (kept[0].snapshot_id.clone(), kept[0].sha256.clone()),
            (snapshot.clone().unwrap(), sha_of(b"v1"))
        );
        assert!(dir
            .join(SNAPSHOTS)
            .join(format!("{}.bin", kept[0].snapshot_id))
            .exists());
        assert_eq!(
            Journal::load(&dir, target.path()).unwrap().pending,
            None,
            "settled"
        );

        // Cut off the same way, then the file made a folder: the history
        // still opens, and keeps both versions.
        hooks::FAIL_SAVE_AFTER_REPLACE.with(|fail| fail.set(true));
        committed(save(&store, &target, b"v4", None, 1, &history));
        hooks::FAIL_SAVE_AFTER_REPLACE.with(|fail| fail.set(false));
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        let kept = list_history(&target, &history).unwrap();
        assert_eq!(
            kept.iter()
                .map(|snap| snap.sha256.clone())
                .collect::<Vec<_>>(),
            vec![sha_of(b"v3 from another program"), sha_of(b"v1")]
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// P2-3: a save another program makes between the journal and the
    /// rename (the same size, its last change kept, a new file in place) is
    /// a conflict, never overwritten; the staged save stays private, and no
    /// version kept before is dropped for a commit that did not land.
    #[test]
    fn a_save_another_program_makes_just_before_the_rename_is_never_overwritten() {
        let (root, work, history) = scratch("late-save");
        let path = work.join("budget.xlsx");
        std::fs::write(&path, b"aaaa").unwrap();
        let target = target_in(&places(&work), &text(&path)).unwrap();
        let store = StageStore::default();
        committed(save(&store, &target, b"bbbb", None, 1, &history));
        let seen = stat_target(&target).unwrap().version;
        let token = staged(&store, &target, b"mine", 2);
        let mtime = std::fs::metadata(&path).unwrap().modified().unwrap();
        let theirs = path.clone();
        hooks::BEFORE_REPLACE.with(|hook| {
            *hook.borrow_mut() = Some(Box::new(move || {
                let aside = theirs.with_extension("their-save");
                std::fs::write(&aside, b"cccc").unwrap();
                File::options()
                    .write(true)
                    .open(&aside)
                    .unwrap()
                    .set_modified(mtime)
                    .unwrap();
                std::fs::rename(&aside, &theirs).unwrap();
            }));
        });
        let mut asked = request(&target, &token, Some(seen), 1, &history);
        asked.max_snapshots_per_file = 1;
        let outcome = commit_staged(&store, asked).unwrap();
        assert!(
            matches!(outcome, CommitOutcome::Conflict { ref current } if current.sha256 == sha_of(b"cccc")),
            "{outcome:?}"
        );
        assert_eq!(std::fs::read(&path).unwrap(), b"cccc", "their save stands");
        assert_eq!(store.len(), 1, "the save is kept to reconcile");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let stage = work.join(&stage_files(&work)[0]);
            assert_eq!(
                std::fs::metadata(stage).unwrap().permissions().mode() & 0o777,
                0o600,
                "a staged save that stays is private"
            );
        }
        let kept = list_history(&target, &history).unwrap();
        assert_eq!(
            kept.iter()
                .map(|snap| snap.sha256.clone())
                .collect::<Vec<_>>(),
            vec![sha_of(b"aaaa")],
            "nothing pruned, nothing added"
        );
        assert_eq!(
            std::fs::read_dir(history_dir_of(&history, &target).join(SNAPSHOTS))
                .unwrap()
                .count(),
            1
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// P2-4: a file is one file however its name is cased on a drive that
    /// does not tell case apart; a staged save must still be the file made
    /// for it, or it is dropped (and what was put there left alone).
    #[test]
    fn a_file_is_one_file_however_its_name_is_cased_and_a_stage_must_stay_its_own_file() {
        let (root, work, history) = scratch("case");
        std::fs::write(work.join("Case.txt"), b"x").unwrap();
        let typed = target_in(&places(&work), &text(&work.join("case.txt"))).unwrap();
        if work.join("case.txt").exists() {
            assert_eq!(
                typed.path().file_name().unwrap(),
                "Case.txt",
                "the drive's own spelling"
            );
            assert_eq!(
                history_key(typed.path()),
                history_key(&work.join("Case.txt")),
                "one lock, one lease, one history"
            );
        } else {
            assert_eq!(
                typed.path().file_name().unwrap(),
                "case.txt",
                "two files where case tells them apart"
            );
        }
        let target = target_in(&places(&work), &text(&work.join("Case.txt"))).unwrap();
        let store = StageStore::default();

        // Swapped for another file under its name: dropped, theirs left.
        let token = staged(&store, &target, b"mine", 2);
        let stage = work.join(&stage_files(&work)[0]);
        std::fs::write(work.join("swap"), b"evil").unwrap();
        std::fs::rename(work.join("swap"), &stage).unwrap();
        assert_eq!(
            store.chunk(&token, ACTOR, 4, b"!"),
            Err(WriteError::StageChanged)
        );
        assert!(store.is_empty(), "dropped");
        assert_eq!(
            std::fs::read(&stage).unwrap(),
            b"evil",
            "what was put there is not Pill's to remove"
        );
        std::fs::remove_file(&stage).unwrap();

        // Grown after it was finished: never committed.
        let token = staged(&store, &target, b"mine", 2);
        store.finish(&token, ACTOR, None).unwrap();
        let stage = work.join(&stage_files(&work)[0]);
        OpenOptions::new()
            .append(true)
            .open(&stage)
            .unwrap()
            .write_all(b"+more")
            .unwrap();
        assert_eq!(
            commit_staged(&store, request(&target, &token, None, 1, &history)),
            Err(WriteError::StageChanged)
        );
        assert_eq!(std::fs::read(work.join("Case.txt")).unwrap(), b"x");
        assert!(store.is_empty() && stage_files(&work).is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// P2-5: a stage is its caller's alone: another caller holding its
    /// token can neither add to it, finish it, drop it nor commit it.
    #[test]
    fn a_stage_is_the_callers_that_began_it_alone() {
        let (root, work, history) = scratch("owner");
        let target = target_in(&places(&work), &text(&work.join("a.txt"))).unwrap();
        let store = StageStore::default();
        let token = staged(&store, &target, b"mine", 2);
        let other = "thread:t9";
        assert_eq!(
            store.chunk(&token, other, 4, b"x"),
            Err(WriteError::NoStage)
        );
        assert_eq!(store.finish(&token, other, None), Err(WriteError::NoStage));
        assert_eq!(store.abort(&token, other), Err(WriteError::NoStage));
        let mut theirs = request(&target, &token, None, 1, &history);
        theirs.actor = other.into();
        assert_eq!(commit_staged(&store, theirs), Err(WriteError::NoStage));
        assert!(!work.join("a.txt").exists());
        assert_eq!(store.chunk(&token, ACTOR, 4, b"!"), Ok(5));
        committed(commit_staged(&store, request(&target, &token, None, 1, &history)).unwrap());
        assert_eq!(std::fs::read(work.join("a.txt")).unwrap(), b"mine!");
        assert!(
            matches!(store.begin(&target, " "), Err(WriteError::Refused(_))),
            "a stage names whose it is"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// P2-6, R1: saves staged at once are bounded on the node, by caller and
    /// by file, each caller's per file alone: one caller's saves never keep
    /// another out of a file, and a caller's new save of a file it holds as
    /// many saves of as it may gives up its own oldest idle one.
    #[test]
    fn saves_staged_at_once_are_bounded() {
        let (root, work, _) = scratch("limits");
        let store = StageStore::with_limits(StageLimits {
            total: 3,
            per_actor: 2,
            per_target: 1,
            give_way_idle: Duration::ZERO,
            ..StageLimits::default()
        });
        let at = |name: &str| target_in(&places(&work), &text(&work.join(name))).unwrap();
        let first = store.begin(&at("a"), "x").unwrap();
        let again = store.begin(&at("a"), "x").unwrap();
        assert_eq!(
            store.chunk(&first, "x", 0, b"late"),
            Err(WriteError::NoStage),
            "per file and caller: its own oldest save of it given up"
        );
        assert_eq!(store.len(), 1);
        store.begin(&at("a"), "y").unwrap();
        assert_eq!(store.len(), 2, "another caller's save of the same file is its own");
        store.begin(&at("b"), "x").unwrap();
        assert_eq!(
            store.begin(&at("c"), "x"),
            Err(WriteError::TooManyStages { most: 2 }),
            "per caller"
        );
        assert_eq!(
            store.begin(&at("d"), "z"),
            Err(WriteError::TooManyStages { most: 3 }),
            "on the node, with none idle long"
        );
        assert_eq!(
            (store.len(), stage_files(&work).len()),
            (3, 3),
            "nothing made for a refused one"
        );
        assert!(store.chunk(&again, "x", 0, b"ok").is_ok());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// M10: a caller's new save of a file gives way only its own saves of
    /// it left idle, never one still being uploaded (a chunk just in).
    #[test]
    fn a_save_still_being_uploaded_never_gives_way_to_its_callers_next() {
        let (root, work, _) = scratch("give-way");
        let at = |name: &str| target_in(&places(&work), &text(&work.join(name))).unwrap();
        let store = StageStore::with_limits(StageLimits {
            per_target: 1,
            give_way_idle: Duration::from_secs(30),
            ..StageLimits::default()
        });
        let uploading = store.begin(&at("a"), "x").unwrap();
        store.chunk(&uploading, "x", 0, b"half").unwrap();
        assert_eq!(
            store.begin(&at("a"), "x"),
            Err(WriteError::TooManyStages { most: 1 }),
            "one still being uploaded is kept"
        );
        assert_eq!(store.chunk(&uploading, "x", 4, b" more"), Ok(9));
        // Left idle long enough: it gives way.
        let ago = Instant::now()
            .checked_sub(Duration::from_secs(31))
            .expect("a moment long enough ago");
        locked(&store.stages).get_mut(&uploading).unwrap().last = ago;
        let next = store.begin(&at("a"), "x").unwrap();
        assert_eq!(store.chunk(&uploading, "x", 9, b"late"), Err(WriteError::NoStage));
        assert!(store.chunk(&next, "x", 0, b"ok").is_ok());
        assert_eq!(stage_files(&work).len(), 1);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// R1: a stage is given up by how long it sat idle, not by when it
    /// began: one still being added to is kept; one idle long on a full
    /// node makes room for another caller's; a caller's own are dropped
    /// together when its session ends.
    #[test]
    fn stages_are_pruned_by_idleness_and_dropped_with_their_callers_session() {
        let (root, work, _) = scratch("idle");
        let at = |name: &str| target_in(&places(&work), &text(&work.join(name))).unwrap();
        let store = StageStore::with_limits(StageLimits {
            total: 2,
            idle_evict: Duration::from_secs(2),
            ..StageLimits::default()
        });
        let slow = store.begin(&at("slow.bin"), "x").unwrap();
        let idle = store.begin(&at("idle.bin"), "y").unwrap();
        let backdate = |token: &str, by: Duration| {
            let at = Instant::now().checked_sub(by).expect("a moment long enough ago");
            locked(&store.stages).get_mut(token).unwrap().last = at;
        };
        // Both began a while ago; the slow one was just added to.
        backdate(&slow, Duration::from_secs(5));
        backdate(&idle, Duration::from_secs(5));
        assert_eq!(store.chunk(&slow, "x", 0, b"more"), Ok(4));
        assert_eq!(store.prune_stale(Duration::from_secs(4)), 1);
        assert!(store.chunk(&slow, "x", 4, b"!").is_ok(), "kept: it is still going");
        assert_eq!(store.chunk(&idle, "y", 0, b"x"), Err(WriteError::NoStage));

        // A full node: a stage idle past the eviction gives way to a new one.
        let other = store.begin(&at("other.bin"), "z").unwrap();
        assert_eq!(
            store.begin(&at("third.bin"), "w"),
            Err(WriteError::TooManyStages { most: 2 })
        );
        backdate(&other, Duration::from_secs(3));
        store.begin(&at("third.bin"), "w").unwrap();
        assert_eq!(store.chunk(&other, "z", 0, b"x"), Err(WriteError::NoStage));
        assert!(store.chunk(&slow, "x", 5, b"?").is_ok(), "the active one stays");

        // A caller's session ends: its own stages and files go, no one else's.
        let store = StageStore::default();
        let before = stage_files(&work).len();
        store.begin(&at("p.txt"), "member:ana").unwrap();
        store.begin(&at("q.txt"), "member:ana").unwrap();
        let theirs = store.begin(&at("p.txt"), "thread:t1").unwrap();
        assert_eq!(store.abort_actor("member:ana"), 2);
        assert_eq!(store.len(), 1);
        assert_eq!(stage_files(&work).len(), before + 1);
        assert!(store.chunk(&theirs, "thread:t1", 0, b"x").is_ok());
        assert_eq!(store.folders(), vec![work.clone()]);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// P2-7: a file too large to keep is replaced only when the saver says
    /// so; history is held to its bytes; a stat hashes at most so much, and
    /// a version it did not hash is still committed against.
    #[test]
    fn what_is_read_and_kept_of_a_file_is_bounded() {
        let (root, work, history) = scratch("bounds");
        let path = work.join("big.bin");
        std::fs::write(&path, vec![7u8; 100]).unwrap();
        let target = target_in(&places(&work), &text(&path)).unwrap();
        let store = StageStore::default();
        let token = staged(&store, &target, b"small", 2);
        let mut asked = request(&target, &token, None, 1, &history);
        asked.max_snapshot_bytes = 10;
        assert_eq!(
            commit_staged(&store, asked.clone()),
            Err(WriteError::SnapshotTooLarge {
                size: 100,
                most: 10
            })
        );
        assert_eq!(std::fs::read(&path).unwrap().len(), 100, "left as it is");
        assert_eq!(store.len(), 1, "kept, to commit another way");
        asked.without_snapshot = true;
        let (version, snapshot) = committed(commit_staged(&store, asked).unwrap());
        assert_eq!(
            (std::fs::read(&path).unwrap(), snapshot, version.sha256),
            (b"small".to_vec(), None, sha_of(b"small"))
        );
        assert!(
            list_history(&target, &history).unwrap().is_empty(),
            "replaced without a version kept"
        );

        // Versions of 5 bytes, at most 12 bytes kept: the two newest.
        for n in 0..4 {
            let token = staged(&store, &target, format!("ver{n}!").as_bytes(), 3);
            let mut asked = request(&target, &token, None, 1, &history);
            asked.max_history_bytes = 12;
            committed(commit_staged(&store, asked).unwrap());
        }
        let kept = list_history(&target, &history).unwrap();
        assert_eq!(
            kept.iter()
                .map(|snap| snap.sha256.clone())
                .collect::<Vec<_>>(),
            vec![sha_of(b"ver2!"), sha_of(b"ver1!")]
        );
        assert_eq!(
            std::fs::read_dir(history_dir_of(&history, &target).join(SNAPSHOTS))
                .unwrap()
                .count(),
            2,
            "their copies with them"
        );

        // Too large for a stat to hash: its size and last change alone.
        let info = stat_target_with(&target, 2).unwrap();
        assert!(
            info.version.sha256.is_empty() && info.version.exists && info.version.size == 5,
            "{:?}",
            info.version
        );
        assert_eq!(
            info.media_type.as_deref(),
            Some(crate::sniff::sniff(b"ver3!", Some("big.bin"))),
            "still sniffed"
        );
        committed(save(
            &store,
            &target,
            b"after",
            Some(info.version.clone()),
            1,
            &history,
        ));
        // Touched since (another last change): a conflict.
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(SystemTime::now() - Duration::from_secs(60))
            .unwrap();
        let outcome = save(
            &store,
            &target,
            b"later",
            Some(FileVersion {
                sha256: String::new(),
                ..stat_target(&target).unwrap().version
            }),
            1,
            &history,
        );
        assert!(
            matches!(outcome, CommitOutcome::Committed { .. }),
            "the same size and last change as now: {outcome:?}"
        );
        let outcome = save(&store, &target, b"stale", Some(info.version), 1, &history);
        assert!(
            matches!(outcome, CommitOutcome::Conflict { .. }),
            "{outcome:?}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// R2: `without_snapshot` is honoured only for a file larger than is
    /// kept: a small file's version is always kept, so the save can be
    /// undone.
    #[test]
    fn a_small_file_is_kept_even_when_the_saver_asks_for_no_snapshot() {
        let (root, work, history) = scratch("r2");
        let path = work.join("small.txt");
        std::fs::write(&path, b"before").unwrap();
        let target = target_in(&places(&work), &text(&path)).unwrap();
        let store = StageStore::default();
        let token = staged(&store, &target, b"after", 3);
        let mut asked = request(&target, &token, None, 1, &history);
        asked.without_snapshot = true;
        let (_, snapshot) = committed(commit_staged(&store, asked).unwrap());
        let snapshot = snapshot.expect("a small file's version is kept all the same");
        let kept = list_history(&target, &history).unwrap();
        assert_eq!(kept.len(), 1);
        assert_eq!(
            (kept[0].snapshot_id.as_str(), kept[0].sha256.as_str()),
            (snapshot.as_str(), sha_of(b"before").as_str())
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// R3: reads are capped: a version read hashes no more than its cap
    /// (one past it names its size and last change); a copy kept is never
    /// more than a version may be, a file grown past it while it is read
    /// refused, its partial copy gone.
    #[test]
    fn reads_of_a_file_stop_at_their_cap() {
        let (root, work, history) = scratch("r3");
        let path = work.join("grow.bin");
        std::fs::write(&path, vec![1u8; 64]).unwrap();
        let target = target_in(&places(&work), &text(&path)).unwrap();
        let read = read_version(&target, 63).unwrap().unwrap().0;
        assert!(read.sha256.is_empty() && read.size == 64, "{read:?}");
        let read = read_version(&target, 64).unwrap().unwrap().0;
        assert_eq!(read.sha256, sha_of(&[1u8; 64]));

        let within = target.folder().unwrap();
        let dir = history.join("cap");
        std::fs::create_dir_all(dir.join(SNAPSHOTS)).unwrap();
        assert_eq!(
            capture(&dir, &target, &within, true, 63).err(),
            Some(WriteError::SnapshotTooLarge { size: 64, most: 63 })
        );
        let kept = capture(&dir, &target, &within, true, 64).unwrap();
        assert_eq!(kept.version.sha256, sha_of(&[1u8; 64]));
        assert_eq!(std::fs::metadata(kept.aside.as_ref().unwrap()).unwrap().len(), 64);
        let unkept = capture(&dir, &target, &within, false, 1).unwrap();
        assert!(unkept.aside.is_none() && unkept.version.sha256 == sha_of(&[1u8; 64]));
        assert_eq!(
            std::fs::read_dir(dir.join(SNAPSHOTS))
                .unwrap()
                .flatten()
                .filter(|e| e.file_name().to_string_lossy().starts_with(".capture-"))
                .count(),
            1,
            "only the copy kept; the refused one is gone"
        );

        // A file past what is kept, without the saver's word: refused, as before.
        std::fs::write(&path, vec![3u8; 32]).unwrap();
        let store = StageStore::default();
        let token = staged(&store, &target, b"new", 1);
        let mut asked = request(&target, &token, None, 1, &history);
        asked.max_snapshot_bytes = 16;
        assert_eq!(
            commit_staged(&store, asked).err(),
            Some(WriteError::SnapshotTooLarge { size: 32, most: 16 })
        );
        assert_eq!(std::fs::read(&path).unwrap(), vec![3u8; 32], "left as it is");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The node's history as a whole is held to a budget: the oldest
    /// versions of any file go first, a file's newest last.
    #[test]
    fn the_nodes_history_is_held_to_its_budget_oldest_first() {
        let (root, work, history) = scratch("budget");
        let store = StageStore::default();
        let mut targets = Vec::new();
        for name in ["a.txt", "b.txt"] {
            let path = work.join(name);
            std::fs::write(&path, b"0000000000").unwrap();
            let target = target_in(&places(&work), &text(&path)).unwrap();
            targets.push(target);
        }
        // Three saves of each, alternating: six versions of 10 bytes kept.
        for round in 0..3 {
            for target in &targets {
                std::thread::sleep(Duration::from_millis(3));
                committed(save(&store, target, format!("{round}{round}{round}{round}{round}{round}{round}{round}{round}{round}").as_bytes(), None, 1, &history));
            }
        }
        assert_eq!(history_bytes(&history), 60);
        let untouched = trim_history_to(&history, 100).unwrap();
        assert_eq!((untouched.before, untouched.after, untouched.dropped), (60, 60, 0));
        let trimmed = trim_history_to(&history, 25).unwrap();
        assert_eq!((trimmed.before, trimmed.after, trimmed.dropped), (60, 20, 4));
        for target in &targets {
            let kept = list_history(target, &history).unwrap();
            assert_eq!(kept.len(), 1, "each file keeps its newest");
            assert_eq!(kept[0].sha256, sha_of(b"1111111111"));
            assert_eq!(
                std::fs::read_dir(history_dir_of(&history, target).join(SNAPSHOTS))
                    .unwrap()
                    .count(),
                1,
                "the copies dropped with them"
            );
        }
        // Past every file's newest: those go too, oldest first.
        let trimmed = trim_history_to(&history, 10).unwrap();
        assert_eq!((trimmed.after, trimmed.dropped), (10, 1));
        assert_eq!(history_bytes(&history), 10);
        let _ = std::fs::remove_dir_all(&root);
    }

    // --- an agent's writes anywhere (`files_*_on_node`) ----------------------------

    /// Nothing more refused than this module's own rules.
    fn none(_: &Path, _: bool) -> Option<String> {
        None
    }

    fn noted(_: &Path) {}

    /// A move held to nothing more than this module's own rules.
    fn rules() -> MoveRules<'static> {
        MoveRules { walls: None, refused: &none, folder_refused: &none, note_folder: &noted }
    }

    fn edit_request(target: &WriteTarget, old: &str, new: &str, all: bool, history: &Path) -> EditRequest {
        EditRequest {
            target: target.clone(),
            old_text: old.into(),
            new_text: new.into(),
            replace_all: all,
            expected_sha256: None,
            lease_epoch: 1,
            actor: ACTOR.into(),
            note: None,
            history_dir: history.to_path_buf(),
            max_bytes: 1 << 20,
        }
    }

    /// A folder on the way swapped for a link to another, after a file in it
    /// was checked: nothing is read, staged, put, removed or moved in the
    /// folder the link leads to.
    #[cfg(unix)]
    #[test]
    fn a_link_put_on_the_way_leads_no_change_elsewhere() {
        use std::os::unix::fs::symlink;
        let (root, work, history) = scratch("swapped");
        let (dir, moved, vault) = (work.join("a").join("dir"), work.join("moved"), root.join("vault"));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::create_dir_all(vault.join("dir")).unwrap();
        for name in ["f.txt", "gone.txt"] {
            std::fs::write(dir.join(name), "mine").unwrap();
            std::fs::write(vault.join("dir").join(name), "secret").unwrap();
        }
        let swap = {
            let (a, moved, vault) = (work.join("a"), moved.clone(), vault.clone());
            move || {
                std::fs::rename(&a, &moved).unwrap();
                symlink(&vault, &a).unwrap();
            }
        };
        let back = || {
            std::fs::remove_file(work.join("a")).unwrap();
            std::fs::rename(&moved, work.join("a")).unwrap();
        };
        let listed = |dir: &Path| {
            let mut all: Vec<(String, String)> = std::fs::read_dir(dir).unwrap().flatten().map(|entry| (entry.file_name().to_string_lossy().into_owned(), std::fs::read_to_string(entry.path()).unwrap())).collect();
            all.sort();
            all
        };
        let vaulted = listed(&vault.join("dir"));
        let store = StageStore::default();
        let target = target_in(&places(&work), &text(&dir.join("f.txt"))).unwrap();
        let entry = entry_at(&text(&dir.join("gone.txt")), None, &none).unwrap();
        let token = staged(&store, &target, b"new", 3);

        // Swapped before each is done.
        swap();
        assert!(matches!(stat_target(&target), Err(WriteError::Refused(_))));
        assert!(matches!(store.begin(&target, ACTOR), Err(WriteError::Refused(_))));
        assert_eq!(store.chunk(&token, ACTOR, 3, b"more").err(), Some(WriteError::StageChanged));
        assert!(edit_file(&store, edit_request(&target, "secret", "x", false, &history)).is_err());
        assert!(entry.recheck().is_err());
        assert_eq!(listed(&vault.join("dir")), vaulted);
        back();

        // Swapped just before a commit puts its save in place.
        let token = staged(&store, &target, b"new", 3);
        hooks::BEFORE_REPLACE.with(|hook| *hook.borrow_mut() = Some(Box::new(swap.clone())));
        assert!(commit_staged(&store, request(&target, &token, None, 1, &history)).is_err());
        assert_eq!(listed(&vault.join("dir")), vaulted);
        assert_eq!(std::fs::read_to_string(moved.join("dir").join("f.txt")).unwrap(), "mine");
        back();

        // Swapped after the last look: what is done is done in the folder
        // that was looked at, wherever that is now.
        let within = recheck(&target).unwrap();
        swap();
        within.create_private(OsStr::new("made.txt")).unwrap();
        within.link(OsStr::new("f.txt"), &within, OsStr::new("linked.txt")).unwrap();
        within.rename(OsStr::new("linked.txt"), &within, OsStr::new("named.txt")).unwrap();
        within.remove_file(OsStr::new("gone.txt")).unwrap();
        within.make_dir(OsStr::new("sub")).unwrap();
        within.remove_dir(OsStr::new("sub")).unwrap();
        assert_eq!(within.look(OsStr::new("f.txt")).unwrap().len, 4);
        assert_eq!(listed(&vault.join("dir")), vaulted);
        assert!(moved.join("dir").join("made.txt").exists() && moved.join("dir").join("named.txt").exists() && !moved.join("dir").join("gone.txt").exists());
        // One name of that folder, never a path.
        for name in ["../f.txt", "..", ".", "", "a/b", "/etc/passwd"] {
            assert!(within.read(OsStr::new(name)).is_err() && within.remove_file(OsStr::new(name)).is_err(), "{name:?}");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A folder that may be passed through but not listed is saved in, as
    /// any program's file is there.
    #[cfg(unix)]
    #[test]
    fn a_file_in_a_folder_not_to_be_listed_is_saved_all_the_same() {
        use std::os::unix::fs::PermissionsExt;
        let (root, work, history) = scratch("unlisted");
        let dir = work.join("drop");
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("f.txt"), "one").unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o300)).unwrap();
        let target = target_in(&places(&work), &text(&dir.join("f.txt"))).unwrap();
        let store = StageStore::default();
        assert_eq!(stat_target(&target).unwrap().version.size, 3);
        committed(save(&store, &target, b"two", None, 1, &history));
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("f.txt")).unwrap(), "two");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// An agent writes anywhere its user may, but never a file whose name
    /// says it holds secrets, nor through a link, nor a staged save's name.
    #[test]
    fn an_agents_write_goes_anywhere_but_secrets_links_and_stages() {
        let (root, work, _) = scratch("agent-target");
        let target = target_agent_unrestricted(&text(&work.join("notes.md"))).unwrap();
        assert_eq!(target.path(), work.join("notes.md"));
        for secret in [".env", "id_ed25519", "server.pem", "credentials.json", ".env.local"] {
            let why = target_agent_unrestricted(&text(&work.join(secret))).unwrap_err();
            assert!(matches!(why, WriteError::Refused(_)), "{secret}: {why:?}");
        }
        for fine in [".env.example", ".env.sample", ".env.template"] {
            assert!(target_agent_unrestricted(&text(&work.join(fine))).is_ok(), "{fine}");
        }
        #[cfg(unix)]
        {
            std::fs::write(root.join("real.txt"), b"x").unwrap();
            std::os::unix::fs::symlink(root.join("real.txt"), work.join("link.txt")).unwrap();
            assert!(matches!(target_agent_unrestricted(&text(&work.join("link.txt"))), Err(WriteError::Refused(_))));
        }
        assert!(matches!(target_agent_unrestricted(&text(&work.join(".pill-stage-0123.tmp"))), Err(WriteError::Refused(_))));
        assert!(matches!(target_agent_unrestricted("relative/a.txt"), Err(WriteError::Refused(_))));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// An edit replaces exactly one match (or every one, when asked), keeps
    /// what it replaced, and refuses none, many, a stale hash and bytes
    /// that are not UTF-8.
    #[test]
    fn an_edit_replaces_one_match_keeps_the_old_and_refuses_the_rest() {
        let (root, work, history) = scratch("agent-edit");
        let store = StageStore::default();
        let file = work.join("app.toml");
        std::fs::write(&file, "name = \"a\"\nport = 1\nport = 1\n").unwrap();
        let target = target_agent_unrestricted(&text(&file)).unwrap();

        let none_there = edit_file(&store, edit_request(&target, "missing", "x", false, &history)).unwrap_err();
        assert!(format!("{none_there}").contains("not in"), "{none_there}");
        let many = edit_file(&store, edit_request(&target, "port = 1", "port = 2", false, &history)).unwrap_err();
        assert!(format!("{many}").contains("2 times"), "{many}");
        let mut stale = edit_request(&target, "name = \"a\"", "name = \"b\"", false, &history);
        stale.expected_sha256 = Some("0".repeat(64));
        assert!(format!("{}", edit_file(&store, stale).unwrap_err()).contains("no longer"));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "name = \"a\"\nport = 1\nport = 1\n", "nothing written yet");

        let mut one = edit_request(&target, "name = \"a\"", "name = \"b\"", false, &history);
        one.expected_sha256 = Some(sha_of(b"name = \"a\"\nport = 1\nport = 1\n"));
        let done = edit_file(&store, one).unwrap();
        assert_eq!(done.replacements, 1);
        let (version, snapshot) = committed(done.outcome);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "name = \"b\"\nport = 1\nport = 1\n");
        assert_eq!(version.sha256, sha_of(b"name = \"b\"\nport = 1\nport = 1\n"));
        let snapshot = snapshot.expect("the old content kept");
        assert!(list_history(&target, &history).unwrap().iter().any(|kept| kept.snapshot_id == snapshot));

        let all = edit_file(&store, edit_request(&target, "port = 1", "port = 3", true, &history)).unwrap();
        assert_eq!(all.replacements, 2);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "name = \"b\"\nport = 3\nport = 3\n");
        assert_eq!(store.len(), 0, "nothing left staged");

        let binary = work.join("blob.bin");
        std::fs::write(&binary, [0xff, 0xfe, b'a']).unwrap();
        let binary = target_agent_unrestricted(&text(&binary)).unwrap();
        assert!(format!("{}", edit_file(&store, edit_request(&binary, "a", "b", false, &history)).unwrap_err()).contains("UTF-8"));
        let absent = target_agent_unrestricted(&text(&work.join("nope.txt"))).unwrap();
        assert!(format!("{}", edit_file(&store, edit_request(&absent, "a", "b", false, &history)).unwrap_err()).contains("not there"));
        let mut small = edit_request(&target, "b", "b".repeat(64).as_str(), false, &history);
        small.max_bytes = 8;
        assert!(matches!(edit_file(&store, small), Err(WriteError::TooLarge { .. })));
        // What it would grow to is worked out before anything is built: a
        // small file of many lines, each line end made 1 MiB, would be
        // gigabytes, and is refused at once.
        let lines = work.join("lines.txt");
        std::fs::write(&lines, "\n".repeat(4_096)).unwrap();
        let lines = target_agent_unrestricted(&text(&lines)).unwrap();
        let huge = "x".repeat(1 << 20);
        let mut blowup = edit_request(&lines, "\n", &huge, true, &history);
        blowup.max_bytes = 16 << 20;
        let started = Instant::now();
        assert!(matches!(edit_file(&store, blowup), Err(WriteError::TooLarge { most }) if most == 16 << 20));
        assert!(started.elapsed() < Duration::from_secs(5), "refused before it is built");
        assert_eq!(std::fs::read(lines.path()).unwrap().len(), 4_096, "nothing written");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A folder is made with those above it (or only when they are there,
    /// without `parents`); one there already is no error; one refused, a
    /// file in its place or one through a link is never made.
    #[test]
    fn a_folder_is_made_nested_and_never_where_refused() {
        let (root, work, _) = scratch("agent-mkdir");
        let deep = work.join("a").join("b").join("c");
        let refused_parents = make_folder(&text(&deep), false, &none).unwrap_err();
        assert!(format!("{refused_parents}").contains("parents"), "{refused_parents}");
        let made = make_folder(&text(&deep), true, &none).unwrap();
        assert!(made.created && deep.is_dir() && made.path == deep);
        let again = make_folder(&text(&deep), true, &none).unwrap();
        assert!(!again.created);
        // One there already is asked of as a folder things lie in, each one
        // made as itself, before and after it is made.
        let asked = std::cell::RefCell::new(Vec::new());
        let asks = |path: &Path, itself: bool| {
            asked.borrow_mut().push((path.to_owned(), itself));
            None
        };
        assert!(!make_folder(&text(&work), true, &asks).unwrap().created);
        assert_eq!(asked.take(), [(work.clone(), false)]);
        let (one, two) = (work.join("one"), work.join("one").join("two"));
        assert!(make_folder(&text(&two), true, &asks).unwrap().created);
        assert_eq!(asked.take(), [(work.clone(), false), (one.clone(), true), (one, true), (two.clone(), true), (two, true)]);
        let never = |path: &Path, _: bool| (path == work).then(|| "it is Pill's own".to_owned());
        for path in [work.clone(), work.join("new")] {
            assert!(make_folder(&text(&path), true, &never).is_err(), "one there that is refused as such, itself or below it");
        }
        assert!(!work.join("new").exists());
        std::fs::write(work.join("file"), b"x").unwrap();
        for path in [work.join("file"), work.join("file").join("sub"), work.join("file").join("sub").join("deep")] {
            let why = format!("{}", make_folder(&text(&path), true, &none).unwrap_err());
            assert!(why.contains("file: is not a folder"), "{why}");
        }
        let secret = |path: &Path, _: bool| path.file_name().is_some_and(|name| name == ".ssh").then(|| "it holds keys".to_owned());
        assert!(format!("{}", make_folder(&text(&work.join(".ssh").join("x")), true, &secret).unwrap_err()).contains("holds keys"));
        assert!(!work.join(".ssh").exists(), "nothing made where refused");
        #[cfg(unix)]
        {
            std::fs::create_dir_all(root.join("elsewhere")).unwrap();
            std::os::unix::fs::symlink(root.join("elsewhere"), work.join("jump")).unwrap();
            let below_link = |path: &Path, _: bool| path.starts_with(root.join("elsewhere")).then(|| "outside".to_owned());
            assert!(make_folder(&text(&work.join("jump").join("x")), true, &below_link).is_err(), "a link is followed, then held to what it leads to");
            assert!(!root.join("elsewhere").join("x").exists());
            // Nothing is said of what is there where it is refused: a file,
            // what would lie below one, a link that leads nowhere, or nothing.
            std::fs::write(root.join("elsewhere").join("file"), b"x").unwrap();
            std::os::unix::fs::symlink(root.join("gone"), root.join("elsewhere").join("dangling")).unwrap();
            for name in ["file", "file/sub", "dangling", "missing", "missing/sub"] {
                let path = text(&work.join("jump").join(name));
                assert_eq!(format!("{}", make_folder(&path, true, &below_link).unwrap_err()), format!("{path} is never written: outside"));
            }
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Everything that can be at a name in `dir`, but a folder shut to all:
    /// a folder, a file, nothing, a link that leads nowhere, links in a circle
    /// (of one, and of two), and a name no drive takes. Each is made there,
    /// and its name given.
    #[cfg(unix)]
    fn shapes(dir: &Path) -> Vec<String> {
        use std::os::unix::fs::symlink;
        std::fs::create_dir_all(dir.join("dir")).unwrap();
        std::fs::write(dir.join("file"), b"x").unwrap();
        symlink(dir.join("gone"), dir.join("dangling")).unwrap();
        for (from, to) in [("loop", "loop"), ("a", "b"), ("b", "a")] {
            symlink(dir.join(to), dir.join(from)).unwrap();
        }
        let long = "n".repeat(300);
        ["dir", "file", "missing", "dangling", "loop", "a", &long].map(str::to_owned).to_vec()
    }

    /// A path leads to one place whether or not it is there, links followed no
    /// further than a system follows them, a circle of them too.
    #[cfg(unix)]
    #[test]
    fn where_a_path_leads_is_known_there_or_not() {
        use std::os::unix::fs::symlink;
        let (root, work, _) = scratch("leads");
        let other = root.join("other");
        shapes(&other);
        symlink(&other, work.join("theirs")).unwrap();
        symlink(other.join("missing"), work.join("to-missing")).unwrap();
        symlink("../other/missing", work.join("near")).unwrap();
        let at = |path: &Path| leads_to(path).at;
        assert_eq!(at(&work.join("theirs").join("dir")), other.join("dir"));
        assert!(leads_to(&work.join("theirs").join("dir")).failed.is_none());
        for (path, leads, kind) in [
            (work.join("theirs/missing/x"), other.join("missing/x"), std::io::ErrorKind::NotFound),
            (work.join("theirs/file/x"), other.join("file/x"), std::io::ErrorKind::NotADirectory),
            (work.join("theirs/dangling/x"), other.join("gone/x"), std::io::ErrorKind::NotFound),
            (work.join("to-missing/x"), other.join("missing/x"), std::io::ErrorKind::NotFound),
            (work.join("near"), other.join("missing"), std::io::ErrorKind::NotFound),
            (work.join("file/../x"), work.join("x"), std::io::ErrorKind::NotFound),
        ] {
            let led = leads_to(&path);
            assert_eq!(led.at, leads, "{}", path.display());
            assert_eq!(led.failed.map(|err| err.kind()), Some(kind), "{}", path.display());
        }
        // A circle ends, wherever it is come at, and names every link of it.
        symlink(other.join("back"), work.join("round")).unwrap();
        symlink(work.join("round"), other.join("back")).unwrap();
        for path in [work.join("round"), other.join("back"), work.join("theirs/back/x")] {
            let led = leads_to(&path);
            assert_eq!(led.failed.as_ref().and_then(std::io::Error::raw_os_error), Some(libc::ELOOP), "{}", path.display());
            assert!([work.join("round"), other.join("back")].iter().all(|link| led.by.contains(&(Step::Astray, link.clone()))), "{}: {:?}", path.display(), led.by);
        }
        // As many links as the system follows are followed, and one more is
        // not: by the system's own word, whatever its most is.
        for most in [LINKS_MOST, LINKS_MOST + 1] {
            let link = |n: usize| work.join(format!("step-{most}-{n}"));
            symlink(other.join("missing"), link(0)).unwrap();
            for n in 1..most {
                symlink(link(n - 1), link(n)).unwrap();
            }
            assert_eq!(at(&link(most - 1)) == other.join("missing"), most == LINKS_MOST);
        }
        // Nor by a system that follows more, to what is there: a link not
        // followed is not among those held to.
        symlink(other.join("dir"), work.join("hop-0")).unwrap();
        for n in 1..5 {
            symlink(work.join(format!("hop-{}", n - 1)), work.join(format!("hop-{n}"))).unwrap();
        }
        let last = work.join("hop-4");
        assert_eq!(std::fs::canonicalize(&last).unwrap(), other.join("dir"), "or this proves nothing");
        let led = leads_within(&last, 5);
        assert_eq!((led.at.as_path(), led.by.len(), led.failed.is_none()), (other.join("dir").as_path(), 5, true));
        let led = leads_within(&last, 4);
        assert_eq!((led.at.as_path(), led.by.len()), (work.join("hop-0").as_path(), 4));
        assert_eq!(led.failed.and_then(|err| err.raw_os_error()), Some(libc::ELOOP));
        // What stopped the way before that is said as the system says it.
        assert_eq!(leads_within(&work.join("absent/../hop-4"), 4).failed.map(|err| err.kind()), Some(std::io::ErrorKind::NotFound));
        // And where a system drops that as written, not by that link all the same.
        assert!(leads_within(&other.join("file/../../work/hop-4"), 4).failed.is_some());
        // A link that leads nowhere is told from one that only leads to where
        // something is missing.
        let theirs = || (Step::Link, work.join("theirs"));
        symlink(work.join("nowhere"), other.join("astray")).unwrap();
        let led = leads_to(&work.join("theirs/astray/x"));
        assert_eq!((led.at.as_path(), led.by.as_slice()), (work.join("nowhere/x").as_path(), [theirs(), (Step::Astray, other.join("astray"))].as_slice()));
        assert_eq!(leads_to(&work.join("theirs/missing/x")).by, [theirs()]);
        assert_eq!(leads_to(&work.join("theirs/dir")).by, [theirs()]);
        // Before what is passed through past it, as the way comes to them.
        let led = leads_to(&work.join("theirs/astray/../../work/x"));
        assert_eq!((led.at.as_path(), led.by.as_slice()), (work.join("x").as_path(), [theirs(), (Step::Astray, other.join("astray")), (Step::Left, work.join("nowhere")), (Step::Left, work.clone())].as_slice()));
        // What is passed through and left again is told of too, there or not.
        for name in ["dir", "missing", "file"] {
            let led = leads_to(&other.join(name).join("..").join("..").join("work"));
            assert_eq!((led.at.as_path(), led.by.as_slice()), (work.as_path(), [(Step::Left, other.join(name)), (Step::Left, other.clone())].as_slice()), "{name}");
        }
        // By a link to the folder itself too, which the `..` after it leaves.
        symlink(".", other.join("dot")).unwrap();
        assert_eq!(leads_to(&other.join("dot/../work")).by, [(Step::Link, other.join("dot"))]);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A link at `at` to the folder `to`, there or not. On Windows a junction
    /// where this user may make no symbolic link: either is one here.
    fn link_to(to: &Path, at: &Path) {
        #[cfg(unix)]
        std::os::unix::fs::symlink(to, at).unwrap();
        #[cfg(windows)]
        if std::os::windows::fs::symlink_dir(to, at).is_err() {
            let plain = |path: &Path| crate::shown_path(path.to_path_buf());
            let made = std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(plain(at)).arg(plain(to)).output().unwrap();
            assert!(made.status.success(), "mklink /J {} {}: {made:?}", at.display(), to.display());
        }
    }

    /// Of a way by more links than are followed, only what is held to is looked at:
    /// where the last leads, there or not, is told by none of it, whatever came
    /// before that link or after, and however many more a system follows itself
    /// (Windows 63).
    #[test]
    fn a_way_by_too_many_links_says_nothing_of_where_it_leads() {
        let (root, work, _) = scratch("leads-cut");
        let theirs = root.join("theirs");
        std::fs::create_dir(&theirs).unwrap();
        std::fs::write(work.join("file"), b"x").unwrap();
        // (Named as one is on Windows, with no `\\?\`: a `..` joined to a path
        // with that is taken back as it is.)
        let named = crate::shown_path(work.clone());
        let too_many = too_many_links();
        // (`few`: as many as every system follows, as Windows does 41.)
        for (name, most) in [("few", 4), ("many", LINKS_MOST)] {
            link_to(&theirs.join(name), &work.join(format!("{name}-0")));
            for n in 1..=most {
                link_to(&work.join(format!("{name}-{}", n - 1)), &work.join(format!("{name}-{n}")));
            }
            let last = format!("{name}-{most}");
            let said = |way: &str| {
                let led = leads_within(&named.join(way), most);
                assert!(led.cut(), "{way}");
                let why = led.failed.expect(way);
                (led.at, led.by, why.kind(), why.raw_os_error())
            };
            let ways = ["LAST", "LAST/..", "LAST/in", "LAST/in/..", "LAST/../x", "LAST/in/../../x", "absent/../LAST", "absent/../LAST/in", "absent/../LAST/..", "file/../LAST", "file/../LAST/in"].map(|way| way.replace("LAST", &last));
            let missing = ways.each_ref().map(|way| said(way));
            for there in ["file", "folder", "link"] {
                let to = theirs.join(name);
                match there {
                    "file" => std::fs::write(&to, b"x").unwrap(),
                    "folder" => std::fs::create_dir_all(to.join("in")).unwrap(),
                    _ => link_to(&work, &to),
                }
                if cfg!(windows) && there == "folder" {
                    assert!(std::fs::canonicalize(work.join(&last)).is_ok(), "followed by the system, or this proves less");
                }
                for (way, missing) in ways.iter().zip(&missing) {
                    assert_eq!(said(way), *missing, "{way}: {there}");
                }
                // (A link to a folder is one to `remove_dir` on Windows: never
                // left to be emptied.)
                let _ = std::fs::remove_file(&to).or_else(|_| std::fs::remove_dir(&to)).or_else(|_| std::fs::remove_dir_all(&to));
                assert!(to.symlink_metadata().is_err() && work.join("file").is_file(), "{there} taken away alone");
            }
            for (way, (at, by, kind, os)) in ways.iter().zip(&missing) {
                assert_eq!(*at, work.join(format!("{name}-0")), "{way}: where it stops");
                assert!(by.iter().all(|(step, place)| *step != Step::Link && !place.starts_with(&theirs)), "{way}: {by:?}");
                assert_eq!(by.iter().filter(|(step, _)| *step == Step::Astray).count(), most, "{way}");
                // What stopped the way first is why.
                match way.split('/').next().unwrap() {
                    "absent" => assert_eq!(*kind, std::io::ErrorKind::NotFound, "{way}"),
                    "file" => assert_eq!(*kind, std::io::ErrorKind::NotADirectory, "{way}"),
                    _ => assert_eq!((*kind, *os), (too_many.kind(), too_many.raw_os_error()), "{way}"),
                }
            }
            // One link fewer is followed to its end.
            let led = leads_within(&named.join(format!("{name}-{}", most - 1)), most);
            assert_eq!((led.at.as_path(), led.cut()), (theirs.join(name).as_path(), false));
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// However many times links lead through a place and back, it is one place to
    /// hold; and a way through more than is ever wanted is not followed.
    #[cfg(unix)]
    #[test]
    fn a_way_through_a_great_many_places_is_bounded() {
        use std::os::unix::fs::symlink;
        let (root, work, _) = scratch("leads-many");
        std::fs::create_dir(work.join("d")).unwrap();
        std::fs::write(work.join("end"), b"x").unwrap();
        symlink("end", work.join("l0")).unwrap();
        for n in 1..38 {
            symlink(format!("{}l{}", "d/../".repeat(800), n - 1), work.join(format!("l{n}"))).unwrap();
        }
        let led = leads_to(&work.join("l37"));
        assert_eq!((led.at.as_path(), led.failed.is_none()), (work.join("end").as_path(), true));
        assert_eq!(led.by.len(), 38 + 1, "each link, and `d` once");
        // As many as are followed, and one more: said as the system says it of
        // too many links, and held to where it stops.
        for most in [LEFT_MOST, LEFT_MOST + 1] {
            let mut path = work.clone();
            for n in 0..most {
                let _ = std::fs::create_dir(work.join(format!("p{n}")));
                path.extend([format!("p{n}"), "..".to_owned()]);
            }
            let led = leads_to(&path.join("end"));
            assert_eq!(led.by.len(), LEFT_MOST);
            match led.failed {
                None => assert_eq!((most, led.at), (LEFT_MOST, work.join("end"))),
                Some(err) => assert_eq!((most, led.at, err.raw_os_error()), (LEFT_MOST + 1, work.join(format!("p{LEFT_MOST}")), Some(libc::ELOOP))),
            }
        }
        // What the system says is kept where the way itself says nothing: a
        // folder that may not be looked into, but by root.
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(work.join("d"), std::fs::Permissions::from_mode(0o000)).unwrap();
        let system = std::fs::canonicalize(work.join("d/../end")).err().and_then(|err| err.raw_os_error());
        assert_eq!(leads_to(&work.join("d/../end")).failed.and_then(|err| err.raw_os_error()), system);
        std::fs::set_permissions(work.join("d"), std::fs::Permissions::from_mode(0o700)).unwrap();
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Why a path could not be resolved is said in the system's own words, where
    /// the way there would say less or something else: a `..` out of a file, or
    /// what is missing past a folder shut.
    #[cfg(unix)]
    #[test]
    fn why_a_path_is_not_resolved_is_the_systems_word() {
        use std::os::unix::fs::{symlink, PermissionsExt};
        let (root, work, history) = scratch("leads-why");
        std::fs::write(work.join("file"), b"x").unwrap();
        std::fs::create_dir_all(work.join("shut/sub")).unwrap();
        symlink("file/../x", work.join("by-file")).unwrap();
        symlink("shut/sub/../missing", work.join("by-shut")).unwrap();
        let within = places(&work);
        let why = |code: i32| std::io::Error::from_raw_os_error(code).to_string();
        let told = |way: &str, code: i32| {
            let folder = work.join(way);
            let failed = leads_to(&folder).failed.unwrap_or_else(|| panic!("{way} resolved"));
            assert_eq!((failed.raw_os_error(), failed.to_string()), (Some(code), why(code)), "{way}");
            let path = text(&folder.join("a.txt"));
            let io = WriteError::Io(format!("{path}: {}", why(code)));
            assert_eq!(target_unrestricted(&path).unwrap_err(), io);
            assert_eq!(target_agent_unrestricted(&path).unwrap_err(), io);
            assert_eq!(target_in_own(&within, &path).unwrap_err(), io);
            assert_eq!(target_in(&within, &path).unwrap_err(), WriteError::Refused(format!("{}: {}", folder.display(), why(code))));
        };
        // (A Mac takes the `..` back with no look at what it leaves.)
        for way in ["file/../x", "by-file"] {
            let system = std::fs::canonicalize(work.join(way)).unwrap_err().raw_os_error().unwrap();
            #[cfg(target_os = "linux")]
            assert_eq!(system, libc::ENOTDIR, "{way}");
            told(way, system);
        }
        told("missing/../x", libc::ENOENT);
        std::fs::set_permissions(work.join("shut"), std::fs::Permissions::from_mode(0o000)).unwrap();
        // (Root looks into it all the same.)
        if std::fs::read_dir(work.join("shut")).is_err() {
            for way in ["shut/sub/../x", "shut/sub/x", "by-shut"] {
                told(way, libc::EACCES);
            }
            // Whether a `..` straight out of it asks to look into it is the
            // system's to say (one C library does, another does not).
            let system = std::fs::canonicalize(work.join("shut/../missing")).unwrap_err().raw_os_error().unwrap();
            assert!([libc::EACCES, libc::ENOENT].contains(&system), "{system}");
            told("shut/../missing", system);
            // Not said to be missing, by way of a link there.
            let path = text(&work.join("by-shut/a.txt"));
            let error = delete_entry(&path, &history, ACTOR, None, None, None, &none).unwrap_err();
            assert_eq!(error, WriteError::Io(format!("{path}: {}", why(libc::EACCES))));
        } else {
            told("shut/sub/../x", libc::ENOENT);
            told("shut/../missing", libc::ENOENT);
        }
        std::fs::set_permissions(work.join("shut"), std::fs::Permissions::from_mode(0o700)).unwrap();
        // Where it is refused, nothing of that is said.
        let other = root.join("other");
        std::fs::create_dir_all(other.join("shut/sub")).unwrap();
        std::fs::write(other.join("file"), b"x").unwrap();
        std::fs::set_permissions(other.join("shut"), std::fs::Permissions::from_mode(0o000)).unwrap();
        for way in ["file/../x", "shut/sub/../x", "shut/../missing", "missing/../x"] {
            let folder = other.join(way);
            assert_eq!(target_in(&within, &text(&folder.join("a.txt"))).unwrap_err(), WriteError::Refused(format!("{} is not inside a place this request may read", folder.display())));
        }
        std::fs::set_permissions(other.join("shut"), std::fs::Permissions::from_mode(0o700)).unwrap();
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A link in a folder never read that leads nowhere, out of that folder or
    /// not, or in a circle, is not told from nothing there: but to a caller that
    /// holds the way itself.
    #[cfg(unix)]
    #[test]
    fn a_link_that_leads_nowhere_in_a_folder_never_read_is_not_told_of() {
        use std::os::unix::fs::symlink;
        let (root, work, _) = scratch("astray-told");
        let keys = work.join(".ssh");
        shapes(&keys);
        for (name, to) in [("astray", work.join("nowhere")), ("far", root.join("gone/deep")), ("round", work.join("back"))] {
            symlink(to, keys.join(name)).unwrap();
        }
        symlink(keys.join("round"), work.join("back")).unwrap();
        symlink(&keys, work.join("keys")).unwrap();
        for name in ["missing", "astray", "far", "round", "loop", "a", "dangling", "file"] {
            for folder in [keys.join(name), work.join("keys").join(name), keys.join(name).join("sub")] {
                let path = text(&folder.join("x"));
                assert_eq!(target_unrestricted(&path).unwrap_err(), never_written(&path), "{name}");
                assert_eq!(target_agent_unrestricted(&path).unwrap_err(), never_written(&path), "{name}");
                assert_eq!(stat_unrestricted(&path).unwrap_err(), never_written(&path), "{name}");
            }
        }
        // One who has held the way there is told, but not where it leads to one.
        for (name, code) in [("astray", libc::ENOENT), ("round", libc::ELOOP)] {
            let path = text(&keys.join(name).join("x"));
            let why = WriteError::Io(format!("{path}: {}", std::io::Error::from_raw_os_error(code)));
            if name == "astray" {
                assert_eq!((target_unrestricted_held(&path).unwrap_err(), target_agent_unrestricted_held(&path).unwrap_err()), (why.clone(), why));
            } else {
                // (A circle ends at a link of it, here one in the folder.)
                assert!([why, never_written(&path)].contains(&target_unrestricted_held(&path).unwrap_err()));
            }
        }
        let missing = text(&keys.join("missing/x"));
        assert_eq!(target_unrestricted_held(&missing).unwrap_err(), never_written(&missing));
        // One elsewhere that leads nowhere is said to, as before.
        symlink(work.join("nowhere"), work.join("astray")).unwrap();
        let path = text(&work.join("astray/x"));
        assert_eq!(target_unrestricted(&path).unwrap_err(), WriteError::Io(format!("{path}: {}", std::io::Error::from_raw_os_error(libc::ENOENT))));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Where a path is refused, each change of it is refused in the same words
    /// whatever is there: by its own path, by a link to the folder it is in, by
    /// a link straight at it, or by a link that only passes through it.
    #[cfg(unix)]
    #[test]
    fn a_change_refused_says_nothing_of_what_is_there() {
        use std::os::unix::fs::{symlink, PermissionsExt};
        let (root, work, history) = scratch("told-nothing");
        let other = root.join("other");
        let mut names = shapes(&other);
        // (Root looks into it all the same, and is refused the same.)
        std::fs::create_dir(other.join("shut")).unwrap();
        std::fs::set_permissions(other.join("shut"), std::fs::Permissions::from_mode(0o000)).unwrap();
        names.push("shut".into());
        // One that leads nowhere, but to where that may be told.
        symlink(work.join("nowhere"), other.join("astray")).unwrap();
        names.push("astray".into());
        // And ones that lead there, to the folder they are in, and to all.
        for (name, to) in [("out", work.join("folder")), ("dot", ".".into()), ("root", "/".into())] {
            symlink(to, other.join(name)).unwrap();
            names.push(name.into());
        }
        symlink(&other, work.join("theirs")).unwrap();
        std::fs::write(work.join("mine.txt"), b"mine").unwrap();
        std::fs::create_dir(work.join("folder")).unwrap();
        for name in &names {
            let short = &name[..name.len().min(8)];
            symlink(other.join(name), work.join(format!("to-{short}"))).unwrap();
            symlink(other.join(name).join("../../work/folder"), work.join(format!("by-{short}"))).unwrap();
        }
        let refused = |path: &Path, _: bool| path.starts_with(&other).then(|| "it is another's".to_owned());
        let held = MoveRules { walls: None, refused: &refused, folder_refused: &refused, note_folder: &noted };
        let mine = work.join("mine.txt");
        let same = |what: &str, path: &Path, folder_made: bool, done: Result<EntryDone, WriteError>| {
            let why = format!("{} is never {}: it is another's", if folder_made { path.parent().unwrap() } else { path }.display(), what);
            assert_eq!(done.unwrap_err(), WriteError::Refused(why), "{}", path.display());
        };
        let each = |path: &Path| {
            same("changed", path, false, delete_entry(&text(path), &history, ACTOR, None, None, None, &refused));
            for create_parents in [false, true] {
                same("changed", path, false, move_entry(&text(path), &text(&work.join("taken")), true, create_parents, &history, ACTOR, None, &held));
                for from in [&mine, &work.join("folder")] {
                    same(if create_parents { "written" } else { "changed" }, path, create_parents, move_entry(&text(from), &text(path), true, create_parents, &history, ACTOR, None, &held));
                }
            }
        };
        let made = |path: &Path| {
            for parents in [false, true] {
                same("written", path, false, make_folder(&text(path), parents, &refused));
            }
        };
        for name in &names {
            let short = &name[..name.len().min(8)];
            for folder in [other.clone(), work.join("theirs")] {
                for path in [folder.join(name), folder.join(name).join("x"), folder.join(name).join("sub").join("x")] {
                    each(&path);
                    made(&path);
                }
            }
            for link in [format!("to-{short}"), format!("by-{short}")] {
                let link = work.join(link);
                for path in [link.join("x"), link.join("sub").join("x")] {
                    each(&path);
                    made(&path);
                }
                made(&link);
                // Itself a link, in a folder that is not refused: said of all.
                for error in [delete_entry(&text(&link), &history, ACTOR, None, None, None, &refused), move_entry(&text(&mine), &text(&link), true, false, &history, ACTOR, None, &held)] {
                    assert_eq!(error.unwrap_err(), WriteError::Refused(format!("{} is a link, never changed through", link.display())));
                }
            }
        }
        assert!(mine.is_file() && work.join("folder").is_dir() && !work.join("taken").exists() && !work.join("nowhere").exists() && !other.join("missing").exists() && !other.join("gone").exists());
        std::fs::set_permissions(other.join("shut"), std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(std::fs::read_dir(other.join("shut")).unwrap().chain(std::fs::read_dir(other.join("dir")).unwrap()).next().is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Where a path is not refused, why nothing is done there is said as it
    /// was: no folder, no folder but a file, or what the system says.
    #[cfg(unix)]
    #[test]
    fn a_change_that_may_be_made_says_what_is_in_its_way() {
        let (root, work, history) = scratch("told-why");
        shapes(&work);
        let looped = format!("{}", std::io::Error::from_raw_os_error(libc::ELOOP));
        let not_there = format!("{}", std::io::Error::from_raw_os_error(libc::ENOENT));
        let no_folder = format!("{}", std::io::Error::from_raw_os_error(libc::ENOTDIR));
        let refuses = |why: &str| WriteError::Refused(why.to_owned());
        let says = |why: &str| WriteError::Io(why.to_owned());
        let deleted = |name: &str| delete_entry(&text(&work.join(name)), &history, ACTOR, None, None, None, &none).unwrap_err();
        std::fs::write(work.join("mine.txt"), b"mine").unwrap();
        let moved = |name: &str| move_entry(&text(&work.join("mine.txt")), &text(&work.join(name)), false, false, &history, ACTOR, None, &rules()).unwrap_err();
        for (name, why) in [
            ("missing/x", refuses("its folder is not there")),
            ("dangling/x", refuses("its folder is not there")),
            ("file/x", refuses("its folder is not a folder")),
            ("file/sub/x", says(&no_folder)),
            ("loop/x", says(&looped)),
            ("a/x", says(&looped)),
        ] {
            let path = text(&work.join(name));
            let why = match why {
                WriteError::Refused(why) => refuses(&format!("{path}: {why}")),
                other => says(&format!("{path}: {other}")),
            };
            assert_eq!((deleted(name), moved(name)), (why.clone(), why), "{name}");
        }
        let making = |name: &str, parents: bool| make_folder(&text(&work.join(name)), parents, &none);
        for parents in [false, true] {
            for (name, why) in [("dangling", &not_there), ("dangling/x", &not_there), ("loop", &looped), ("loop/x", &looped), ("b", &looped)] {
                assert_eq!(making(name, parents).unwrap_err(), says(&format!("{}: {why}", text(&work.join(name)))), "{name}");
            }
            for name in ["file", "file/sub", "file/sub/deep"] {
                assert_eq!(making(name, parents).unwrap_err(), refuses(&format!("{}: is not a folder", text(&work.join("file")))), "{name}");
            }
            assert!(!making("dir", parents).unwrap().created);
        }
        assert_eq!(making("missing/x", false).unwrap_err(), refuses(&format!("{}: its folder is not there; say `parents` to make it too", text(&work.join("missing/x")))));
        // Nor is a folder never written said to be missing.
        let secret = |path: &Path, _: bool| path.components().any(|part| part.as_os_str() == ".ssh").then(|| "it holds keys".to_owned());
        let asked = |parents: bool| make_folder(&text(&work.join(".ssh/a/b")), parents, &secret).unwrap_err();
        let absent = (asked(false), asked(true));
        std::fs::create_dir(work.join(".ssh")).unwrap();
        assert_eq!((asked(false), asked(true)), absent);
        assert!(format!("{}", absent.0).contains("it holds keys"));

        // A save's: the system's word, or for one held to places as they say it.
        let within = places(&work);
        for (name, why) in [("missing/x", &not_there), ("dangling/x", &not_there), ("loop/x", &looped), ("file/sub/x", &no_folder)] {
            let path = text(&work.join(name));
            let io = says(&format!("{path}: {why}"));
            assert_eq!(target_unrestricted(&path).unwrap_err(), io, "{name}");
            assert_eq!(target_agent_unrestricted(&path).unwrap_err(), io, "{name}");
            assert_eq!(target_in_own(&within, &path).unwrap_err(), io, "{name}");
            assert_eq!(target_in(&within, &path).unwrap_err(), refuses(&format!("{}: {why}", work.join(name).parent().unwrap().display())), "{name}");
        }
        assert_eq!(target_in(&within, &text(&work.join("file/x"))).unwrap_err(), refuses(&format!("{}: its folder is not a folder", text(&work.join("file/x")))));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A save outside the places it is held to, or where nothing is ever read,
    /// is refused in the same words whatever its folder is, as
    /// [`Places::inside`] refuses one that is there.
    #[cfg(unix)]
    #[test]
    fn a_save_refused_says_nothing_of_what_is_there() {
        use std::os::unix::fs::symlink;
        let (root, work, _) = scratch("save-told-nothing");
        let (other, own) = (root.join("other"), root.join("own"));
        std::fs::create_dir_all(work.join(".ssh")).unwrap();
        std::fs::create_dir_all(own.join(".ssh")).unwrap();
        let names = shapes(&other);
        for keys in [work.join(".ssh"), own.join(".ssh")] {
            assert_eq!(shapes(&keys), names);
        }
        let within = Places::with_own(&[text(&work)], Some(&own)).unwrap();
        for (n, name) in names.iter().enumerate() {
            symlink(other.join(name), work.join(format!("to-{n}"))).unwrap();
            symlink(work.join(".ssh").join(name), work.join(format!("keys-{n}"))).unwrap();
            for folder in [other.join(name), work.join(format!("to-{n}")), other.join(name).join("../../work")] {
                let shown = text(&folder);
                let why = WriteError::Refused(format!("{shown} is not inside a place this request may read"));
                assert_eq!(target_in(&within, &format!("{shown}/x")), Err(why.clone()), "{name}");
                // (What is only passed is its caller's to hold.)
                if !shown.contains("..") {
                    assert_eq!(target_in_own(&within, &format!("{shown}/x")), Err(why), "{name}");
                }
            }
            for folder in [work.join(".ssh").join(name), work.join(format!("keys-{n}"))] {
                let shown = text(&folder);
                let path = format!("{shown}/x");
                assert_eq!(target_in(&within, &path), Err(WriteError::Refused(format!("{shown} holds keys, logins or Pill's own state, and is never read"))));
                assert_eq!((target_unrestricted(&path), target_agent_unrestricted(&path)), (Err(never_written(&path)), Err(never_written(&path))));
            }
            let shown = text(&own.join(".ssh").join(name));
            assert_eq!(target_in(&within, &format!("{shown}/x")), Err(WriteError::Refused(format!("{shown} holds keys or logins, and is never read"))));
        }
        // In those words of one there.
        for folder in [other.join("dir"), work.join(".ssh/dir"), own.join(".ssh/dir")] {
            let shown = text(&folder);
            assert_eq!(not_inside(&within, &shown, &folder), within.inside(&shown).err(), "{shown}");
            assert!(within.inside(&shown).is_err());
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A folder that is emptied as it is asked of is asked of again before it goes:
    /// of one that was not empty, whoever holds it may have said nothing.
    #[test]
    fn a_folder_found_empty_is_asked_of_again_before_it_is_deleted() {
        let (root, work, history) = scratch("asked-again");
        let folder = work.join("folder");
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(folder.join("file"), b"x").unwrap();
        let asked = std::cell::Cell::new(0);
        let refused = |path: &Path, itself: bool| -> Option<String> {
            if !itself || path != folder {
                return None;
            }
            asked.set(asked.get() + 1);
            // (As it is named, then as its drive names it: someone else empties it
            // once it was let through by both.)
            if asked.get() == 2 {
                std::fs::remove_file(folder.join("file")).unwrap();
            }
            (asked.get() > 2).then(|| "it is held".to_owned())
        };
        let why = delete_entry(&text(&folder), &history, ACTOR, None, None, None, &refused).unwrap_err().to_string();
        assert!(why.ends_with("is never changed: it is held") && folder.is_dir() && asked.get() == 3, "{why}");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A file deleted is kept first (and held to its hash when named); an
    /// empty folder goes; one that holds anything, a link, a whole machine
    /// or home folder, or one refused never does.
    #[test]
    fn a_delete_keeps_a_file_first_and_never_empties_a_folder() {
        let (root, work, history) = scratch("agent-delete");
        let file = work.join("old.log");
        std::fs::write(&file, b"logged").unwrap();
        let stale = delete_entry(&text(&file), &history, ACTOR, None, Some("0".repeat(64).as_str()), None, &none).unwrap_err();
        assert!(format!("{stale}").contains("no longer"), "{stale}");
        assert!(file.exists());
        let done = delete_entry(&text(&file), &history, ACTOR, Some("tidy"), Some(sha_of(b"logged").as_str()), None, &none).unwrap();
        assert_eq!((done.kind, done.path.clone()), (EntryKind::File, file.clone()));
        assert!(!file.exists());
        let kept = list_history(&target_agent_unrestricted(&text(&file)).unwrap(), &history).unwrap();
        assert_eq!(kept.len(), 1);
        assert_eq!((Some(kept[0].snapshot_id.clone()), kept[0].note.as_deref(), kept[0].sha256.clone()), (done.snapshot_id, Some("tidy"), sha_of(b"logged")));

        let full = work.join("full");
        std::fs::create_dir_all(&full).unwrap();
        std::fs::write(full.join("a"), b"a").unwrap();
        assert!(format!("{}", delete_entry(&text(&full), &history, ACTOR, None, None, None, &none).unwrap_err()).contains("not empty"));
        assert!(full.join("a").exists());
        let empty = work.join("empty");
        std::fs::create_dir_all(&empty).unwrap();
        assert_eq!(delete_entry(&text(&empty), &history, ACTOR, None, None, None, &none).unwrap().kind, EntryKind::Folder);
        assert!(!empty.exists());
        assert!(delete_entry(&text(&work.join("gone")), &history, ACTOR, None, None, None, &none).is_err());
        // Refused by the name alone, before anything on disk is looked at:
        // no home's `Library`, this machine's included, is made or touched.
        for named in ["/", "~", "/Users/ana", "/home/ana", "~/Library", "/Users/ana/Library", "/home/ana/Library", "/root/Library"] {
            let why = delete_entry(named, &history, ACTOR, None, None, None, &none).unwrap_err();
            assert!(format!("{why}").contains("whole"), "{named}: {why}");
            let why = move_entry(named, &text(&work.join("L2")), false, false, &history, ACTOR, None, &rules()).unwrap_err();
            assert!(format!("{why}").contains("whole"), "{named}: {why}");
        }
        assert!(!work.join("L2").exists());
        #[cfg(unix)]
        {
            std::fs::write(root.join("target.txt"), b"t").unwrap();
            std::os::unix::fs::symlink(root.join("target.txt"), work.join("link")).unwrap();
            assert!(format!("{}", delete_entry(&text(&work.join("link")), &history, ACTOR, None, None, None, &none).unwrap_err()).contains("link"));
            assert!(root.join("target.txt").exists() && work.join("link").exists());
        }
        std::fs::write(work.join("kept.txt"), b"k").unwrap();
        let refuse = |path: &Path, itself: bool| (itself && path.ends_with("kept.txt")).then(|| "no".to_owned());
        assert!(delete_entry(&text(&work.join("kept.txt")), &history, ACTOR, None, None, None, &refuse).is_err());
        assert!(work.join("kept.txt").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A move renames a file or folder; something at `to` is replaced only
    /// with `overwrite` (a file kept first, a folder only when empty); a
    /// folder never into itself; a link or a refused path never moves.
    #[test]
    fn a_move_renames_overwrites_only_when_asked_and_keeps_what_it_replaces() {
        let (root, work, history) = scratch("agent-move");
        let a = work.join("a.txt");
        let b = work.join("b.txt");
        std::fs::write(&a, b"first").unwrap();
        let done = move_entry(&text(&a), &text(&b), false, false, &history, ACTOR, None, &rules()).unwrap();
        assert_eq!((done.kind, done.from.as_deref(), done.snapshot_id.as_deref()), (EntryKind::File, Some(a.as_path()), None));
        assert!(!a.exists() && std::fs::read(&b).unwrap() == b"first");

        std::fs::write(&a, b"second").unwrap();
        let there = move_entry(&text(&a), &text(&b), false, false, &history, ACTOR, None, &rules()).unwrap_err();
        assert!(format!("{there}").contains("overwrite"), "{there}");
        let replaced = move_entry(&text(&a), &text(&b), true, false, &history, ACTOR, None, &rules()).unwrap();
        assert!(!a.exists() && std::fs::read(&b).unwrap() == b"second");
        let kept = list_history(&target_agent_unrestricted(&text(&b)).unwrap(), &history).unwrap();
        assert_eq!((Some(kept[0].snapshot_id.clone()), kept[0].sha256.clone()), (replaced.snapshot_id, sha_of(b"first")), "the file replaced is kept");

        // Into a folder not there yet, made with `create_parents`.
        let deep = work.join("x").join("y").join("b.txt");
        assert!(move_entry(&text(&b), &text(&deep), false, false, &history, ACTOR, None, &rules()).is_err());
        move_entry(&text(&b), &text(&deep), false, true, &history, ACTOR, None, &rules()).unwrap();
        assert!(deep.is_file());

        // Folders: renamed, over an empty one alone, never into themselves.
        let src = work.join("src");
        std::fs::create_dir_all(src.join("inner")).unwrap();
        assert!(format!("{}", move_entry(&text(&src), &text(&src.join("inner").join("src")), false, false, &history, ACTOR, None, &rules()).unwrap_err()).contains("into itself"));
        let full = work.join("full");
        std::fs::create_dir_all(&full).unwrap();
        std::fs::write(full.join("f"), b"f").unwrap();
        assert!(move_entry(&text(&src), &text(&full), true, false, &history, ACTOR, None, &rules()).is_err());
        let empty = work.join("empty");
        std::fs::create_dir_all(&empty).unwrap();
        assert_eq!(move_entry(&text(&src), &text(&empty), true, false, &history, ACTOR, None, &rules()).unwrap().kind, EntryKind::Folder);
        assert!(empty.join("inner").is_dir() && !src.exists());
        // A file never over a folder.
        std::fs::write(&a, b"third").unwrap();
        assert!(move_entry(&text(&a), &text(&full), true, false, &history, ACTOR, None, &rules()).is_err());
        assert!(move_entry("/", &text(&work.join("root")), false, false, &history, ACTOR, None, &rules()).is_err());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&a, work.join("link")).unwrap();
            assert!(move_entry(&text(&work.join("link")), &text(&work.join("moved")), false, false, &history, ACTOR, None, &rules()).is_err());
        }
        let refuse = |path: &Path, _: bool| path.ends_with("secret").then(|| "no".to_owned());
        assert!(move_entry(&text(&a), &text(&work.join("secret")), false, false, &history, ACTOR, None, &MoveRules { walls: None, refused: &refuse, folder_refused: &refuse, note_folder: &noted }).is_err());
        assert!(a.exists());
        let _ = std::fs::remove_dir_all(&root);
    }
}
